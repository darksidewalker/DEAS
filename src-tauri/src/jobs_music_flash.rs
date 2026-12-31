//! ACE Music V1 Flash text-to-music on the official ComfyUI core nodes (Comfy-Org/ComfyUI
//! PR 18379, Dec 2026). One AIO checkpoint (Comfy-Org int8_convrot) loads through
//! CheckpointLoaderSimple; the core's own nodes run the song: TextEncodeAceMusicFlash
//! turns caption and lyrics into conditioning plus the real length, an optional
//! AceMusicFlashGenerateABC writes the score and plan, EmptyAceMusicFlashLatentAudio
//! sizes the latent from the returned seconds, then KSampler and VAEDecodeAudio finish.
//! The shared music saver keeps ID `7`. The official graph has no streaming, retake or
//! repaint; those live in the standalone app, so DEAS does not expose them.
use super::{range, text};
use crate::jobs::{comfy_model_name, safe_output_prefix};
use serde::Deserialize;
use serde_json::{json, Value};

/// The duration widget's exact bounds and grid: min 0.08 s, max 600 s, step 0.04 s —
/// one 25 fps frame. The encoder may finish the song earlier; the value is a ceiling.
pub(crate) const MIN_DURATION: f64 = 0.08;
pub(crate) const MAX_DURATION: f64 = 600.0;
pub(crate) const DURATION_STEP: f64 = 0.04;

/// The official template's sampling defaults (inspected from
/// workflow_templates/audio_ace_music_flash.json): ab3, 15 steps, CFG 1, simple, denoise 1.
const STEPS: u64 = 15;
const CFG: f64 = 1.0;
const SAMPLER: &str = "ab3";
const SCHEDULER: &str = "simple";
const DENOISE: f64 = 1.0;

/// The core formats the prompt as `# Caption\n{style}\n\n# Lyric\n{normalized}\n` and truncates
/// it at 4096 characters (comfy/text_encoders/ace_music_flash.py); DEAS refuses instead of
/// letting the core truncate silently. `normalized` mirrors the core: every lyrics line
/// trimmed, or `[Instrumental]` when only section tags remain. Rust `lines()`+`trim()` match
/// Python `splitlines()`+`strip()` for \n and \r\n; exotic Unicode line separators are not
/// split by Rust and could differ by a character.
///
/// Shared law (M-03): the agent-API flash door (`agent_api/fill_plane.rs`) calls
/// this same function, so the 4096 refusal has one home.
pub(crate) fn prompt_length(style: &str, lyrics: &str) -> usize {
    let joined: String = lyrics
        .lines()
        .map(|l| l.trim())
        .collect::<Vec<_>>()
        .join("\n");
    let mut stripped = String::new();
    let mut in_tag = false;
    for ch in joined.chars() {
        if ch == '[' {
            in_tag = true;
        } else if ch == ']' {
            in_tag = false;
        } else if !in_tag {
            stripped.push(ch);
        }
    }
    let normalized: &str = if stripped.trim().is_empty() {
        "[Instrumental]"
    } else {
        joined.as_str()
    };
    format!("# Caption\n{}\n\n# Lyric\n{}\n", style.trim(), normalized)
        .chars()
        .count()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Intent {
    recipe_id: String,
    version: u64,
    family: String,
    mode: String,
    style: String,
    lyrics: String,
    seed: u64,
    max_duration: f64,
    /// Wire the score node (the official template's default: best structure) or run
    /// without a score (fastest). Empty lyrics means instrumental either way.
    abc: bool,
    checkpoint: String,
    output_prefix: String,
    audio_format: Option<super::AudioFormat>,
}

fn validate(i: &Value) -> Result<Intent, String> {
    let m: Intent =
        serde_json::from_value(i.clone()).map_err(|e| format!("Invalid music intent: {e}"))?;
    if m.recipe_id != "music-generation" || m.version != 1 || m.family != "ace-music-flash" {
        return Err("Unsupported music recipe".into());
    }
    if m.mode != "t2m" {
        return Err("Invalid mode".into());
    }
    text("style", &m.style)?;
    if m.style.trim().is_empty() {
        return Err("Style must not be blank".into());
    }
    text("lyrics", &m.lyrics)?;
    if prompt_length(&m.style, &m.lyrics) > 4096 {
        return Err("Invalid style+lyrics: the formatted prompt exceeds 4096 characters and the core would truncate it".into());
    }
    if !comfy_model_name(&m.checkpoint) {
        return Err("Unsafe checkpoint".into());
    }
    if !safe_output_prefix(&m.output_prefix) {
        return Err("Unsafe outputPrefix".into());
    }
    range("seed", m.seed as f64, 0.0, 9007199254740991.0)?;
    range("maxDuration", m.max_duration, MIN_DURATION, MAX_DURATION)?;
    // The node's 0.04 s step: ComfyUI validation rounds silently, DEAS does not.
    let scaled = m.max_duration / DURATION_STEP;
    if (scaled - scaled.round()).abs() > 1e-7 {
        return Err("Invalid maxDuration: multiple of 0.04 seconds".into());
    }
    if let Some(f) = &m.audio_format {
        super::valid_audio_format(f)?;
    }
    Ok(m)
}

pub(super) fn compile(i: &Value) -> Result<Value, String> {
    let m = validate(i)?;
    let mut g = json!({
        "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":m.checkpoint}},
        "M":{"class_type":"TextEncodeAceMusicFlash","inputs":{
            "clip":["1",1],"caption":m.style,"lyrics":m.lyrics,
            "duration":m.max_duration,"seed":m.seed,"use_abc":false}},
        "L":{"class_type":"EmptyAceMusicFlashLatentAudio","inputs":{"seconds":["M",1],"batch_size":1}},
        "Z":{"class_type":"ConditioningZeroOut","inputs":{"conditioning":["M",0]}},
        "S":{"class_type":"KSampler","inputs":{
            "model":["1",0],"positive":["M",0],"negative":["Z",0],"latent_image":["L",0],
            "seed":m.seed,"steps":STEPS,"cfg":CFG,"sampler_name":SAMPLER,"scheduler":SCHEDULER,"denoise":DENOISE}},
        "D":{"class_type":"VAEDecodeAudio","inputs":{"samples":["S",0],"vae":["1",2]}},
        "7": {"class_type":"SaveAudioAdvanced","inputs":super::audio_saver_inputs(json!(["D",0]), &m.output_prefix, m.audio_format.as_ref())}
    });
    if m.abc {
        // The official template's default route: the score node writes ABC + plan and
        // Generate Music consumes both ("use supplied plan" keeps them in sync).
        // max_abc_tokens carries the node default explicitly: the core's API validation
        // requires every non-optional input even when it has a default (owner-reported).
        g["A"] = json!({"class_type":"AceMusicFlashGenerateABC","inputs":{
            "clip":["1",1],"caption":m.style,"lyrics":m.lyrics,
            "duration":m.max_duration,"seed":m.seed,"max_abc_tokens":8192}});
        g["M"]["inputs"]["abc"] = json!(["A", 0]);
        g["M"]["inputs"]["plan_mode"] = json!("use supplied plan");
        g["M"]["inputs"]["plan"] = json!(["A", 1]);
    }
    Ok(g)
}

#[cfg(test)]
#[path = "jobs_music_flash_tests.rs"]
pub(crate) mod tests;
