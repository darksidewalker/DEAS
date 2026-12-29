//! Optional naming of upscale products at the shared saver boundary.
use serde_json::{json, Value};

const MODES: &[&str] = &[
    "spatial",
    "latent",
    "regenerate",
    "model",
    "resize",
    "relay",
    "rtx",
];

/// Derive tags from the submitted stages, never from free text or checkbox order.
fn labels(i: &Value, modes: &[Value]) -> Vec<&'static str> {
    let mut labels = Vec::new();
    let mut add = |key: &str, label, active| {
        if active && modes.iter().any(|v| v == key) {
            labels.push(label);
        }
    };
    let u = &i["latentUpscale"];
    let post = &i["videoPost"];
    let refine = &i["refine"];
    let regen = &u["regenerate"];
    add(
        "spatial",
        "Spatial_Upscale",
        i["ltx"]["passes"].as_u64().unwrap_or(1) > 1,
    );
    add("latent", "Latent_Upscale", u.is_object() && regen.is_null());
    add(
        "regenerate",
        "Hi_Res_Regenerate",
        regen.is_object() && regen["target"] != "Original",
    );
    let model = post["upscaleModel"].is_string()
        || refine["upscaleModel"].is_string()
        || i["upscaleModel"].is_string();
    add("model", "Model_Upscale", model);
    add(
        "resize",
        "Lanczos_Upscale",
        !model
            && (["width", "height"]
                .iter()
                .any(|&axis| refine[axis].as_u64().unwrap_or(0) > i[axis].as_u64().unwrap_or(0))
                || (i.get("denoise").is_some() && i["inputResize"].is_object())),
    );
    add("relay", "RelayVSR", post["relayVsr"].is_object());
    add(
        "rtx",
        "RTX_Upscale",
        post["rtx"]["upscale"].is_object() || i["rtxPost"]["upscale"].is_object(),
    );
    labels
}

pub(super) fn compile(i: &Value) -> Result<Value, String> {
    let modes = i["nameStages"]
        .as_array()
        .filter(|v| {
            !v.is_empty()
                && v.len() <= MODES.len()
                && v.iter()
                    .all(|x| x.as_str().is_some_and(|s| MODES.contains(&s)))
        })
        .ok_or("Invalid upscale naming options")?;
    if !matches!(
        i["recipeId"].as_str(),
        Some(
            "video-generation"
                | "h3-clip-refine"
                | "video-enhance"
                | "checkpoint-text-to-image-diagnostic"
        )
    ) {
        return Err("Upscale naming requires an image or video".into());
    }
    let mut recipe = i.clone();
    recipe.as_object_mut().unwrap().remove("nameStages");
    let mut graph = super::compile(&recipe)?;
    let names = labels(i, modes);
    if !names.is_empty() {
        let base = graph["7"]["inputs"]["filename_prefix"]
            .as_str()
            .ok_or("Missing output filename")?
            .to_owned();
        let name = format!("{base}_UPSCALE_{}", names.join("_"));
        if !super::safe_output_prefix(&name) {
            return Err("Output name is too long with upscale labels".into());
        }
        graph["7"]["inputs"]["filename_prefix"] = json!(name);
        if graph["B7"]["inputs"]["filename_prefix"].as_str() == Some(&format!("{base}_original")) {
            graph["B7"]["inputs"]["filename_prefix"] = json!(format!("{base}_NATIVE"));
        }
    }
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_follow_processing_order() {
        let i = json!({"latentUpscale":{"regenerate":{"target":"2K"}},"videoPost":{"upscaleModel":"x","rtx":{"upscale":{}}}});
        let opts = json!(["rtx", "latent", "model", "regenerate"]);
        assert_eq!(
            labels(&i, opts.as_array().unwrap()),
            ["Hi_Res_Regenerate", "Model_Upscale", "RTX_Upscale"]
        );
        assert!(labels(
            &json!({"latentUpscale":{"regenerate":{"target":"Original"}}}),
            opts.as_array().unwrap()
        )
        .is_empty());
        assert_eq!(
            labels(
                &json!({"latentUpscale":{"scale":2}}),
                opts.as_array().unwrap()
            ),
            ["Latent_Upscale"]
        );
        assert!(compile(&json!({"nameStages":["../x"]})).is_err());
    }
}
