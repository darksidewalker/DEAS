//! Multi-pass sampling: `multiPass` re-samples the finished first generation in latent space, `passes - 1`
//! times, with the same model, prompts, guides and masks but a short low-noise tail of the schedule. The
//! first generation stays the saved Original (`B7`); the last pass feeds everything after the sampler.
use serde_json::{json, Value};

/// Total passes including the first generation.
pub(crate) const MAX_PASSES: u64 = 6;
/// Ids of the follow-up samplers are `MP2`, `MP3`, …
const PREFIX: &str = "MP";
const SEED_RANGE: u64 = 9_007_199_254_740_992;

/// `sigmas` travels exactly when the first pass has its own fixed schedule, as on `refine`.
pub(crate) fn valid(m: &Value, first_sigmas: bool) -> bool {
    m.as_object().is_some_and(|o| {
        o.keys()
            .all(|k| ["passes", "steps", "denoise", "sigmas"].contains(&k.as_str()))
            && o.contains_key("sigmas") == first_sigmas
    }) && m["passes"]
        .as_u64()
        .is_some_and(|n| (2..=MAX_PASSES).contains(&n))
        && m["steps"].as_u64().is_some_and(|n| (1..=150).contains(&n))
        && m["denoise"]
            .as_f64()
            .is_some_and(|d| (0.05..=0.95).contains(&d))
        && m.get("sigmas")
            .is_none_or(|s| crate::jobs::valid_sigmas(s, m["steps"].as_f64()))
}

pub(crate) const LAW: &str = "Invalid multiPass: {passes 2..=6 including the first, steps 1..=150, denoise 0.05..=0.95} and sigmas (steps + 1 values) exactly when the first pass has them";

/// Steps left of a stored schedule at this denoise; never none of them, never all.
pub(crate) fn tail_steps(steps: u64, denoise: f64) -> u64 {
    ((steps as f64 * denoise).round() as u64).clamp(1, steps.saturating_sub(1).max(1))
}

/// Video combinations without a follow-up pass, each with its reason. Images have none.
pub(crate) fn validate_video(i: &Value, family: &str) -> Result<(), String> {
    let Some(m) = i.get("multiPass") else {
        return Ok(());
    };
    if crate::jobs_video::is_ltx(family) {
        return Err("multiPass: LTX samples in its own passes; set ltx.passes instead".into());
    }
    if !valid(m, false) {
        return Err(LAW.into());
    }
    let steps = i["steps"].as_u64().unwrap_or(1);
    let denoise = m["denoise"].as_f64().unwrap_or_default();
    if crate::jobs_video::is_wan(family) {
        let high = i["wan"]["refinerStep"].as_u64().unwrap_or(0);
        if denoise > 1.0 - high as f64 / steps as f64 + 1e-9 {
            return Err(format!("multiPass.denoise: Wan 2.2 follow-up passes run on the low-noise model, which samples the last {} of {steps} steps here; use at most {:.2}", steps.saturating_sub(high), 1.0 - high as f64 / steps as f64));
        }
        if crate::jobs_video::stream_decode(i) {
            return Err("multiPass: the Wan stream saver writes one result only, so the first generation could not be kept; turn Stream off".into());
        }
    }
    if crate::jobs_video::is_h3(family) {
        let c = &i["h3"]["continuity"];
        if i["h3"].get("transition").is_some() {
            return Err("multiPass: an H3 transition bridge has no follow-up passes".into());
        }
        if c["capture"] == true || c["sourceId"].as_str().is_some_and(|s| !s.is_empty()) {
            return Err("multiPass: H3 Continuity stores the take straight from the Director's sampler; the node pack refuses a second sampler behind it. Turn Continuity or Multi-pass off".into());
        }
        if crate::model_families::video_recipe(family)
            .sigma_node
            .is_some()
            && m["steps"].as_u64() != Some(tail_steps(steps, denoise))
        {
            return Err(format!("multiPass.steps: {family} samples its stored {steps}-step schedule; denoise {denoise} leaves {} of them", tail_steps(steps, denoise)));
        }
    }
    let prefix = format!(
        "{}_original",
        crate::jobs_video::effective_output_prefix(i)
            .as_str()
            .unwrap_or_default()
    );
    if !crate::jobs::safe_output_prefix(&prefix) {
        return Err("multiPass original output prefix exceeds limits".into());
    }
    Ok(())
}

/// Adds the follow-up samplers behind sampler `first` and returns the last one's latent. A pass reads the
/// previous pass's latent output, which carries the inpaint mask, and draws its own noise (seed + 1, + 2, …):
/// the same noise again would push the same pattern in twice.
pub(crate) fn follow_ups(g: &mut Value, first: &str, m: &Value, seed: &Value) -> Value {
    let base = g[first].clone();
    let steps = m["steps"].as_u64().unwrap_or(1);
    let denoise = m["denoise"].as_f64().unwrap_or(1.0);
    let sigmas = (base["class_type"] == "SamplerCustomAdvanced").then(|| tail(g, m));
    let seed = seed.as_f64().unwrap_or_default() as u64;
    let mut last = json!([first, 0]);
    for n in 2..=m["passes"].as_u64().unwrap_or(1) {
        let (id, noise) = (format!("{PREFIX}{n}"), json!((seed + n - 1) % SEED_RANGE));
        let mut node = base.clone();
        let inputs = &mut node["inputs"];
        inputs["latent_image"] = last;
        if let Some(sigmas) = &sigmas {
            let rn = format!("{PREFIX}N{n}");
            inputs["noise"] = json!([rn, 0]);
            inputs["sigmas"] = sigmas.clone();
            g[&rn] = json!({"class_type":"RandomNoise","inputs":{"noise_seed":noise}});
        } else if base["class_type"] == "KSamplerAdvanced" {
            // The schedule tail KSampler's own `denoise` would take: `steps` of floor(steps / denoise).
            let total = (steps as f64 / denoise).floor() as u64;
            inputs["add_noise"] = json!("enable");
            inputs["noise_seed"] = noise;
            inputs["steps"] = json!(total);
            inputs["start_at_step"] = json!(total - steps);
            inputs["end_at_step"] = json!(10000);
            inputs["return_with_leftover_noise"] = json!("disable");
        } else {
            inputs["seed"] = noise;
            inputs["steps"] = m["steps"].clone();
            inputs["denoise"] = m["denoise"].clone();
        }
        g[&id] = node;
        last = json!([id, 0]);
    }
    last
}

/// The follow-up schedule, built the way the first pass built its own (`Z`).
fn tail(g: &mut Value, m: &Value) -> Value {
    let steps = m["steps"].as_u64().unwrap_or(1);
    let mut z = g["Z"].clone();
    let split = |g: &mut Value, from: &str, step: u64| {
        g["MPS"] = json!({"class_type":"SplitSigmas","inputs":{"sigmas":[from,0],"step":step}});
        json!(["MPS", 1])
    };
    match z["class_type"].as_str().unwrap_or_default() {
        "BasicScheduler" => {
            z["inputs"]["steps"] = m["steps"].clone();
            z["inputs"]["denoise"] = m["denoise"].clone();
            g["MPZ"] = z;
            json!(["MPZ", 0])
        }
        "ManualSigmas" => {
            z["inputs"]["sigmas"] = json!(crate::jobs::sigma_text(&m["sigmas"]));
            g["MPZ"] = z;
            json!(["MPZ", 0])
        }
        "HyperFlowSigmas" => {
            let first = z["inputs"]["steps"].as_u64().unwrap_or(steps);
            split(g, "Z", first.saturating_sub(steps))
        }
        // A family scheduler without a denoise input (Flux2Scheduler): split its longer schedule.
        _ => {
            let total = (steps as f64 / m["denoise"].as_f64().unwrap_or(1.0)).floor() as u64;
            z["inputs"]["steps"] = json!(total);
            g["MPZ"] = z;
            split(g, "MPZ", total - steps)
        }
    }
}

/// Repeats the picture path from the first pass's own latent for the Original saver `B7`; `decode` lists the
/// nodes between sampler and saver, the first of which reads the latent. The main path keeps its ids and now
/// starts at the last pass, so refine, upscale and face refinement work on the finished passes.
pub(crate) fn keep_original(
    g: &mut Value,
    decode: &[&str],
    first: Value,
    last: Value,
    latent_input: &str,
    prefix: &Value,
) {
    let present: Vec<&str> = decode
        .iter()
        .copied()
        .filter(|id| g.get(*id).is_some())
        .collect();
    let original = |v: &mut Value| {
        if let Some(id) = v
            .as_array()
            .filter(|a| a.len() == 2)
            .and_then(|a| a[0].as_str())
            .filter(|id| present.contains(id))
        {
            *v = json!([format!("MO{id}"), v[1]]);
        }
    };
    for id in &present {
        let mut node = g[*id].clone();
        for v in node["inputs"].as_object_mut().unwrap().values_mut() {
            original(v);
        }
        if *id == present[0] {
            node["inputs"][latent_input] = first.clone();
        }
        g[&format!("MO{id}")] = node;
    }
    g["B7"] = g["7"].clone();
    original(&mut g["B7"]["inputs"]["images"]);
    g["B7"]["inputs"]["filename_prefix"] =
        json!(format!("{}_original", prefix.as_str().unwrap_or_default()));
    g[present[0]]["inputs"][latent_input] = last;
}

/// Which sampling pass a running node is, of how many: `None` outside a multi-pass chain.
pub(crate) fn pass_of(graph: &Value, id: &str) -> Option<(u64, u64)> {
    let nodes = graph.as_object()?;
    let of = (2..=MAX_PASSES)
        .take_while(|n| nodes.contains_key(&format!("{PREFIX}{n}")))
        .last()?;
    let n = match id {
        "5" | "KH" | "KL" => 1,
        _ => id.strip_prefix(PREFIX)?.parse().ok()?,
    };
    (n <= of).then_some((n, of))
}

#[cfg(test)]
#[path = "jobs_multi_pass_tests.rs"]
mod tests;
