//! ACE Music V1 Flash, official ComfyUI support (Comfy-Org/ComfyUI PR 18379, Dec 2026):
//! one AIO safetensors carrying the looped Qwen3.5 LM under `text_encoders.`, the DiT
//! under `model.diffusion_model.` and the convolutional decoder under `vae.`. The
//! classifier mirrors the core's own detection signature (comfy/model_detection.py):
//! both keys below must be present. The dropped node-pack wrapper's bundle layout
//! (`lm.`/`dit.`/`decoder.` prefixes) is not the official format and never classifies.
/// `header()` folds `_` to `.` in every key before detection, so the core's raw tensor
/// names (`model.diffusion_model.embeddings.hk_music_token_pair_proj.weight`,
/// `model.diffusion_model.layers.23.refiner_key`) arrive in their dot-folded form.
pub fn classify(keys: &str) -> Option<&'static str> {
    let has = |key: &str| keys.lines().any(|k| k == key);
    (has("model.diffusion.model.embeddings.hk.music.token.pair.proj.weight")
        && has("model.diffusion.model.layers.23.refiner.key"))
    .then_some("ace-music-flash")
}
