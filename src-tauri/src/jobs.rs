//! Native-owned classic diagnostic execution; never accepts a frontend graph.
use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

#[path = "jobs_audio_post.rs"]
pub(crate) mod audio_post; // `pub(crate)` since LEG M15 (visibility only): the agent door validates `audioEnhance` through `settings` at its own wall.
#[path = "jobs_auto_refine.rs"]
mod auto_refine;
#[path = "jobs_lying_sigma.rs"]
mod lying_sigma;
pub use auto_refine::native_auto_refine;
#[path = "jobs_outputs.rs"]
mod job_outputs;
pub(crate) use job_outputs::validate_envelope as validate_png_envelope;
pub use job_outputs::{native_job_export, native_job_output, OutputPreview};
#[path = "jobs_cancel.rs"]
mod cancel;
#[path = "jobs_dial_info.rs"]
mod dial_info;
pub use dial_info::native_dial_catalog;
#[path = "jobs_dial_presets.rs"]
mod dial_presets;
pub use dial_presets::{native_dial_preset_load, native_dial_preset_save, native_dial_presets};
#[path = "jobs_history.rs"]
mod history;
#[path = "jobs_observer.rs"]
mod observer;
#[path = "jobs_preview.rs"]
pub(crate) mod preview;
#[path = "jobs_refmod.rs"]
pub(crate) mod refmod;
pub(crate) use refmod::with_idle_media_edit;
#[path = "jobs_dial_make.rs"]
pub mod dial_make;
pub use dial_make::{native_dial_make_models, native_dial_make_status, native_dial_make_submit};
#[path = "jobs_stages.rs"]
mod stages;
#[path = "jobs_stop.rs"]
mod stop;
pub use refmod::{
    native_h3_refmod_cancel, native_h3_refmod_contents, native_h3_refmod_decode,
    native_h3_refmod_decode_status, native_h3_refmod_keep, native_h3_refmod_status,
    native_h3_refmod_submit, native_mimic_check, native_mimic_figures, native_mimic_marks,
    native_mimic_save, refmod_submit_inner,
};
#[path = "jobs_workbench.rs"]
mod workbench;
pub use cancel::{native_workbench_cancel_pending, native_workbench_interrupt_running};
pub use history::{native_jobs_history, native_jobs_history_outputs, native_logs_history_error};
use observer::watch;
pub use stop::{native_workbench_stop, native_workbench_withdraw};
#[cfg(test)]
pub(crate) use workbench::validate_compile_triton;
pub use workbench::{native_workbench_current, native_workbench_poll, native_workbench_run};

const RESPONSE_LIMIT: usize = 1024 * 1024;
/// ComfyUI's queue answer repeats the whole graph of every waiting run, also those from the Comfy tab.
const QUEUE_RESPONSE_LIMIT: usize = 64 * 1024 * 1024;
/// Ceilings of the native reference upload (`upload_input`). ComfyUI's aiohttp application refuses any
/// request body above its `--max-upload-size` (100 MB by default) with `413 Payload Too Large` before
/// `/upload/image` runs, so the owned backend is started with a ceiling above the video limit
/// (`backend.rs`) and every backend's real cap is asked before an oversized reference is read into RAM
/// (issue #92: re-enhancing a previous TVE output failed with a bare HTTP 413).
pub(crate) const UPLOAD_IMAGE_LIMIT_MIB: u64 = 64;
pub(crate) const UPLOAD_VIDEO_LIMIT_MIB: u64 = 512;
/// MiB the owned backend accepts per request body: the video ceiling plus multipart framing headroom.
pub(crate) const BACKEND_UPLOAD_CEILING_MIB: u64 = UPLOAD_VIDEO_LIMIT_MIB + 16;
const _: () = assert!(BACKEND_UPLOAD_CEILING_MIB > UPLOAD_VIDEO_LIMIT_MIB);
/// MiniMax H3 image edit (the Director's "Image Inpaint" mode, built from the native node it calls).
pub(crate) const H3_EDIT_NODES: [&str; 9] = [
    "MiniMaxH3ImageToVideo",
    "MiniMaxH3ReferenceToVideo",
    "LatentCut",
    "MiniMaxH3SigmaShift",
    "BasicScheduler",
    "BasicGuider",
    "SamplerCustomAdvanced",
    "LTXVSeparateAVLatent",
    "ImageFromBatch",
];
#[derive(Clone, Default)]
pub struct Jobs(
    Arc<Mutex<Session>>,
    Arc<tokio::sync::Mutex<()>>,
    Arc<tokio::sync::Mutex<()>>,
    history::History,
    crate::resources::Compute,
);

/// True once the owned process that took a job has ended, so it can never answer for it again.
pub(crate) type BackendEnded = Arc<dyn Fn() -> bool + Send + Sync>;
pub(crate) type OwnedRun = Arc<dyn Fn(&reqwest::Url) -> Option<BackendEnded> + Send + Sync>;

#[derive(Default)]
struct Session {
    auto_refine: bool,
    // Job IDs submitted by the in-flight Auto Refine chain, plus its protected source row.
    // Foreign terminal history stays evictable exactly like a plain Run ([issue #77]).
    auto_refine_passes: Vec<String>,
    auto_refine_source: Option<String>,
    audio_post: Option<Arc<std::sync::atomic::AtomicBool>>,
    studio: bool,
    workbench: Vec<Arc<Jobs>>,
    admission_epoch: u64,
    stop: Option<tokio::sync::watch::Receiver<Option<Result<Value, String>>>>,
    stop_requested: bool,
    /// Names a Studio Run for its caller until it has a job (`native_workbench_withdraw`).
    ticket: Option<String>,
    cancel_attempted: bool,
    interrupt_attempted: bool,
    preparing: Option<String>,
    plan: Option<Plan>,
    job: Option<Job>,
    // The approved environment's root, stamped by the submit paths that hold an
    // engine (`native_job_submit`, `workbench_run_inner`): the Job copies it at
    // construction so the reload-after-render leg can read the LLM settings from it.
    llm_root: Option<String>,
    /// Stamped with it; `backend_ended` is the answer for the job this session holds.
    owned_run: Option<OwnedRun>,
    backend_ended: Option<BackendEnded>,
    output: Option<std::sync::Arc<job_outputs::CachedOutput>>,
    completed: std::collections::VecDeque<job_outputs::CompletedOutputs>,
}

#[derive(Clone)]
struct Plan {
    id: String,
    base: reqwest::Url,
    intent: Value,
    graph: Value,
    consumed: bool,
    media_root: Option<job_outputs::MediaRoot>,
    local_models: LocalModels,
}

#[derive(Clone, Default)]
struct LocalModels {
    roots: Vec<std::path::PathBuf>,
    selected: Vec<(String, String)>,
    context: Value,
}

/// Sparse RelayVSR header file (release shapes) of `scale` under `root/category/file`.
#[cfg(test)]
pub(crate) fn relay_vsr_fixture(root: &std::path::Path, category: &str, file: &str, scale: u8) {
    let dir = root.join(category);
    std::fs::create_dir_all(&dir).unwrap();
    let (tensors, meta): (Vec<(&str, Vec<u64>)>, Option<String>) = if category == "vae" {
        (
            vec![
                ("lr_encoder.layers.0.weight", vec![64, 3, 3, 3]),
                ("condition_encoder.projection.weight", vec![512, 48, 1, 1]),
                ("residual_projection.weight", vec![768, 1024]),
            ],
            Some(format!(r#"{{"upscale_factor": {scale}}}"#)),
        )
    } else {
        let conv = 3 * (4 * u64::from(scale)).pow(2);
        (
            vec![
                ("patch_embedding.weight", vec![3072, 48, 1, 2, 2]),
                ("positive_conditioning", vec![512, 4096]),
                ("lq_proj_in.conv1.weight", vec![768, conv, 1, 1]),
            ],
            None,
        )
    };
    let mut head = serde_json::Map::new();
    if let Some(meta) = meta {
        head.insert("__metadata__".into(), json!({"config": meta}));
    }
    let mut end = 0u64;
    for (key, shape) in tensors {
        let start = end;
        end += shape.iter().product::<u64>() * 2;
        head.insert(
            key.into(),
            json!({"dtype":"BF16","shape":shape,"data_offsets":[start,end]}),
        );
    }
    let text = Value::Object(head).to_string();
    let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
    bytes.extend(text.as_bytes());
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let f = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    f.set_len(f.metadata().unwrap().len() + end).unwrap();
}

#[cfg(test)]
#[test]
fn relay_vsr_selection_must_match_the_intent_scale_by_header() {
    let root = tempfile::tempdir().unwrap();
    relay_vsr_fixture(root.path(), "diffusion_models", "relay_x2.safetensors", 2);
    relay_vsr_fixture(root.path(), "diffusion_models", "relay_x4.safetensors", 4);
    relay_vsr_fixture(root.path(), "vae", "flash_x2.safetensors", 2);
    relay_vsr_fixture(root.path(), "vae", "flash_x4.safetensors", 4);
    let models = |model: &str, vae: &str, scale: u8| LocalModels {
        roots: vec![root.path().into()],
        selected: vec![
            ("relayVsrModels".into(), model.into()),
            ("relayVsrVaes".into(), vae.into()),
        ],
        context: json!({"family":"minimax-h3","videoPost":{"relayVsr":{"scale":scale,"model":model,"vae":vae}}}),
    };
    models("relay_x2.safetensors", "flash_x2.safetensors", 2)
        .validate()
        .unwrap();
    models("relay_x4.safetensors", "flash_x4.safetensors", 4)
        .validate()
        .unwrap();
    let mixed = models("relay_x2.safetensors", "flash_x4.safetensors", 2)
        .validate()
        .unwrap_err();
    assert!(
        mixed.contains("MODEL_COMPONENT_MISMATCH") && mixed.contains("x4"),
        "{mixed}"
    );
    let wrong_scale = models("relay_x4.safetensors", "flash_x4.safetensors", 2)
        .validate()
        .unwrap_err();
    assert!(
        wrong_scale.contains("MODEL_COMPONENT_MISMATCH"),
        "{wrong_scale}"
    );
    // A decoder picked as the model (or any non-RelayVSR file) fails the header check.
    std::fs::copy(
        root.path().join("vae/flash_x2.safetensors"),
        root.path()
            .join("diffusion_models/flash_as_model.safetensors"),
    )
    .unwrap();
    let not_relay = models("flash_as_model.safetensors", "flash_x2.safetensors", 2)
        .validate()
        .unwrap_err();
    assert!(not_relay.contains("not a RelayVSR model"), "{not_relay}");
    // Files the backend serves from elsewhere stay backend authority.
    models("elsewhere.safetensors", "flash_x2.safetensors", 2)
        .validate()
        .unwrap();
}

#[cfg(test)]
#[test]
fn model_check_job_revalidates_image_family_from_immutable_context() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("diffusion_models");
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("model.safetensors");
    let header = br#"{"__metadata__":{"modelspec.architecture":"stable-diffusion-xl"}}"#;
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend(header);
    std::fs::write(&path, bytes).unwrap();
    let models = LocalModels {
        roots: vec![root.path().into()],
        selected: vec![("diffusionModels".into(), "model.safetensors".into())],
        context: json!({"diffusion":{"family":"anima"}}),
    };
    assert!(models
        .validate()
        .unwrap_err()
        .contains("MODEL_FAMILY_MISMATCH"));
    let loras = root.path().join("loras");
    std::fs::create_dir(&loras).unwrap();
    std::fs::copy(path, loras.join("style.safetensors")).unwrap();
    let mut lora_models = models;
    lora_models.selected = vec![("loras".into(), "style.safetensors".into())];
    lora_models.validate().unwrap();
    std::fs::write(loras.join("style.safetensors"), b"partial").unwrap();
    assert!(lora_models
        .validate()
        .unwrap_err()
        .contains("MODEL_INTEGRITY_INVALID"));
    assert_eq!(lora_models.context, json!({"diffusion":{"family":"anima"}}));
}

#[cfg(test)]
#[test]
fn model_check_explicit_component_overrides_are_bounded_and_graph_neutral() {
    let original = tests::intent();
    let graph = compile(&original).unwrap();
    let mut draft = original;
    draft["componentOverrides"] =
        json!({"textEncoders":true,"vaes":false,"audioVaes":false,"textProjections":false});
    assert_eq!(compile(&draft).unwrap(), graph);
    for invalid in [
        json!(true),
        json!({"vaes":true}),
        json!({"textEncoders":true,"vaes":"true","audioVaes":false,"textProjections":false}),
    ] {
        draft["componentOverrides"] = invalid;
        assert!(compile(&draft).unwrap_err().contains("componentOverrides"));
    }
}

pub(crate) fn is_gguf(name: &str) -> bool {
    name.rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
}

pub(crate) fn validate_lora_format(name: &str) -> Result<(), String> {
    // LoRA on quantized bases needs an execution-proven loader; not advertised yet.
    if !name
        .rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("safetensors"))
    {
        return Err(
            "MODEL_FORMAT_UNSUPPORTED: LoRA files must be safetensors; GGUF LoRA is unsupported"
                .into(),
        );
    }
    Ok(())
}

pub(crate) fn clip_loader(name: &Value, kind: &Value) -> Value {
    json!({"class_type":if is_gguf(name.as_str().unwrap_or_default()) {"CLIPLoaderGGUF"} else {"CLIPLoader"},"inputs":{"clip_name":name,"type":kind}})
}

pub(crate) fn dual_clip_loader(first: &Value, second: &Value, kind: &str) -> Value {
    let gguf = [first, second]
        .iter()
        .any(|name| is_gguf(name.as_str().unwrap_or_default()));
    json!({"class_type":if gguf {"DualCLIPLoaderGGUF"} else {"DualCLIPLoader"},"inputs":{"clip_name1":first,"clip_name2":second,"type":kind}})
}

impl LocalModels {
    fn owned(engine: &crate::install::Engine, base: &str) -> Vec<std::path::PathBuf> {
        let status = engine.backend.status();
        if status.state == "running"
            && status
                .endpoint
                .as_deref()
                .and_then(|u| crate::validate_base_url(u).ok())
                == crate::validate_base_url(base).ok()
        {
            status.model_roots
        } else {
            vec![]
        }
    }

    fn validate(&self) -> Result<(), String> {
        if !self.roots.is_empty() {
            for (field, name) in &self.selected {
                let family = self.context["diffusion"]["family"]
                    .as_str()
                    .or_else(|| self.context["family"].as_str())
                    .filter(|_| {
                        field != "checkpoints"
                            || self.context["faceRefine"]["samCheckpoint"].as_str() != Some(name)
                            || self.context["checkpoint"].as_str() == Some(name)
                            || self.context["model"].as_str() == Some(name)
                    });
                // Component role key at the top level (standalone `h3-face-refine`) or
                // one level down (`diffusion`/`ltx` blocks of generation intents).
                let nested_name = |key: &str| {
                    self.context[key].as_str() == Some(name)
                        || self
                            .context
                            .as_object()
                            .is_some_and(|i| i.values().any(|v| v[key].as_str() == Some(name)))
                };
                let slot = match field.as_str() {
                    "vaes" if nested_name("audioVae") => Some("audioVaes"),
                    "vaes" => Some("vaes"),
                    "textEncoders"
                    | "dualTextEncoders"
                    | "ggufTextEncoders"
                    | "ggufDualTextEncoders"
                        if nested_name("textProjection") =>
                    {
                        Some("textProjections")
                    }
                    "textEncoders"
                    | "dualTextEncoders"
                    | "ggufTextEncoders"
                    | "ggufDualTextEncoders" => Some("textEncoders"),
                    _ => None,
                };
                let component_override =
                    slot.is_some_and(|slot| self.context["componentOverrides"][slot] == true);
                crate::downloads::models::validate_selected_context(
                    &self.roots,
                    field,
                    name,
                    family,
                    slot,
                    component_override,
                )?;
            }
            self.validate_relay_vsr()?;
            self.validate_ltx_text_projection()?;
            self.validate_text_encoder_width()?;
            self.validate_yue2_pair()?;
        }
        Ok(())
    }

    /// Split YuE2: ComfyUI's UNETLoader cannot recognize a diffusion file without its
    /// `model.diffusion_model.` prefix, and the text encoder hands every one of its layers to the
    /// diffusion model, so a pair of different depths loads and fails at the first sampling step.
    fn validate_yue2_pair(&self) -> Result<(), String> {
        let (Some("yue2"), Some(model), Some(encoder)) = (
            self.context["family"].as_str(),
            self.context["checkpoint"].as_str(),
            self.context["diffusion"]["textEncoder"].as_str(),
        ) else {
            return Ok(());
        };
        let layers =
            |field, name| crate::downloads::models::yue2_layers_selected(&self.roots, field, name);
        match (layers("diffusionModels", model), layers("textEncoders", encoder)) {
            (Some((_, false)), _) => Err(format!(
                "MODEL_FAMILY_MISMATCH: {model}: ComfyUI only loads a separate YuE2 diffusion model whose tensors keep the model.diffusion_model. prefix (header check); use the all-in-one checkpoint in checkpoints instead"
            )),
            (Some((m, _)), Some((e, _))) if m != e => Err(format!(
                "MODEL_COMPONENT_MISMATCH: {encoder}: this YuE2 text encoder has {e} layers, {model} has {m} (header check); use the encoder and diffusion model of the same YuE2 checkpoint"
            )),
            _ => Ok(()),
        }
    }

    /// The selected text encoder must produce the feature width the family's DiT projects
    /// (`textEncoderWidth`), even when the user overrode automatic component matching: a
    /// 4096-wide encoder (Qwen3.5-9B, Qwen3-VL-8B, UMT5) under MiniMax H3 (5120) loads fine and
    /// only fails at sampling with `mat1 and mat2 shapes cannot be multiplied (…x4096 and 5120x5376)`.
    fn validate_text_encoder_width(&self) -> Result<(), String> {
        let (family, name) = match self.context["diffusion"]["family"].as_str() {
            Some(family) => (
                Some(family),
                self.context["diffusion"]["textEncoder"].as_str(),
            ),
            None => (
                self.context["family"].as_str(),
                self.context["textEncoder"].as_str(),
            ),
        };
        let (Some(family), Some(name)) = (family, name) else {
            return Ok(());
        };
        let Some(required) = crate::model_families::required_text_encoder_width(family) else {
            return Ok(());
        };
        match crate::downloads::models::text_encoder_width_selected(&self.roots, name) {
            Some(width) if width != required => Err(format!(
                "MODEL_COMPONENT_MISMATCH: {name}: this text encoder outputs {width}-wide features, {family} needs {required} (header check); pick the family's own text encoder in Model files → Text encoder"
            )),
            _ => Ok(()),
        }
    }

    /// The LTX text-projection slot must hold projection weights even when the user overrode
    /// automatic component matching: a plain text encoder there loads an empty projection and
    /// ComfyUI fails at text encode with `'NoneType' object has no attribute 'device'`.
    fn validate_ltx_text_projection(&self) -> Result<(), String> {
        let family = self.context["diffusion"]["family"]
            .as_str()
            .or_else(|| self.context["family"].as_str());
        if family != Some("ltx-2") {
            return Ok(());
        }
        let Some(name) = self.context["ltx"]["textProjection"].as_str() else {
            return Ok(());
        };
        if crate::downloads::models::ltx_text_projection_selected(&self.roots, name) == Some(false)
        {
            return Err(format!("MODEL_COMPONENT_MISMATCH: {name}: not an LTX text projection (no text_embedding_projection weights, header check); pick a text projection file in the Text projection slot"));
        }
        Ok(())
    }

    /// The selected RelayVSR model and Flash decoder must both be RelayVSR files of the intent's
    /// scale: the x2/x4 decoders share every tensor shape and only fail after the keyframe pass.
    fn validate_relay_vsr(&self) -> Result<(), String> {
        let relay = &self.context["videoPost"]["relayVsr"];
        let Some(scale) = relay["scale"].as_u64() else {
            return Ok(());
        };
        for (field, key) in [("relayVsrModels", "model"), ("relayVsrVaes", "vae")] {
            let Some(name) = relay[key].as_str() else {
                continue;
            };
            match crate::downloads::models::relay_vsr_selected_scale(&self.roots, field, name) {
                Some(Some(found)) if u64::from(found) == scale => {}
                Some(Some(found)) => {
                    return Err(format!("MODEL_COMPONENT_MISMATCH: {name}: RelayVSR x{found} file, the run uses x{scale}; pick the x{scale} model and Flash decoder"));
                }
                Some(None) => {
                    return Err(format!(
                        "MODEL_COMPONENT_MISMATCH: {name}: not a RelayVSR {} (header check)",
                        if key == "model" {
                            "model"
                        } else {
                            "Flash decoder"
                        }
                    ));
                }
                None => {}
            }
        }
        Ok(())
    }
}

impl Plan {
    fn snapshot(&self) -> Value {
        json!({"id":self.id,"baseUrl":self.base.as_str(),"intent":self.intent,"graph":self.graph,"generationReady":false})
    }
}

#[derive(Clone)]
struct Job {
    id: String,
    plan: Plan,
    client_id: String,
    prompt_id: Option<String>,
    state: &'static str,
    outputs: Vec<Value>,
    // Historical partial products are display metadata, never output-fetch/export authority.
    history_outputs: Vec<Value>,
    error: Option<String>,
    submitting: bool,
    polling: bool,
    metadata: Option<Value>,
    // H3 transition bridge (`h3_transitions/<name>.mp4` in input), only for DaSiWaH3TransitionRender jobs.
    transition: Option<String>,
    // The approved environment's root (the engine's approved plan's storage path),
    // stamped at submit: the reload-after-render leg reads the LLM settings from it.
    // `None` when no engine was available at submit — the reload leg then says one
    // honest miss line instead of firing silently.
    llm_root: Option<String>,
    live: Arc<Mutex<Live>>,
}

/// Display-only sampler progress and latest preview pushed over the job's own websocket.
#[derive(Default)]
struct Live {
    stages: stages::Stages,
    value: u64,
    max: u64,
    /// Which phase the displayed `value`/`max` belong to: `backend` (the default, the backend's own
    /// execution) or `audio` (the native audio stage that follows it, issue #92). The backend counter is
    /// already finished when that stage starts, so leaving it on screen made a still-running job read as
    /// a stuck 100 % bar.
    phase: Option<&'static str>,
    /// Unit of `value`/`max`: `steps` for the backend's sampler/frames counter, `milliseconds` of the
    /// processed media for the native stage. `None` keeps the backend law.
    unit: Option<&'static str>,
    /// What the running native post stage is (`{kind, mode, profile, device}`), so the UI can name it.
    post: Option<Value>,
    preview: Option<String>,
    temporal: Option<preview::Preview>,
    // The UI opens an MP4 by revision after reading its snapshot. Keep the
    // last advertised clip available across newer sampler updates.
    advertised_preview_video: Option<(u64, Arc<tempfile::NamedTempFile>)>,
    preview_nodes: Vec<String>,
    preview_job: String,
    preview_revision: u64,
    // All Job clones share this owner; the observer task holds only a weak Live reference.
    observer: observer::Observer,
}

impl Live {
    fn clear_temporal_preview(&mut self) {
        self.temporal = None;
        self.advertised_preview_video = None;
    }

    /// One progress report of the native post stage; ignored once the job left that phase.
    fn report_post(&mut self, value: u64, max: u64) {
        if self.phase != Some("audio") {
            return;
        }
        self.value = value.min(max);
        self.max = max;
    }
}

impl Job {
    fn terminal(&self) -> bool {
        matches!(self.state, "succeeded" | "failed" | "cancelled")
    }
    fn stop_observer(&self) {
        // Cleanup does not consume display data, including after an optional view failure.
        let mut live = self.live.lock().unwrap_or_else(|error| error.into_inner());
        if self.terminal() {
            live.stages.finish(self.state);
        }
        live.observer.cancel();
        live.clear_temporal_preview();
    }
    fn stop_observer_if_terminal(&self) {
        if self.terminal() {
            self.stop_observer();
        }
    }

    /// The backend phase has completed and the native audio stage takes over (issue #92): the queue and
    /// the TVE panel must show the stage, not the finished backend counter. The stale counter is dropped
    /// immediately; the stage publishes real progress as its windows finish.
    fn enter_post_stage(&self, stage: Value) {
        let mut live = self.live.lock().unwrap_or_else(|error| error.into_inner());
        live.phase = Some("audio");
        live.unit = Some("milliseconds");
        live.post = Some(stage);
        live.value = 0;
        live.max = 0;
    }

    /// One progress report of the native post stage (elapsed/total milliseconds of the whole media).
    fn report_post_progress(&self, value: u64, max: u64) {
        let mut live = self.live.lock().unwrap_or_else(|error| error.into_inner());
        live.report_post(value, max);
    }
    fn snapshot(&self) -> Value {
        let mut value = json!({"id":self.id,"baseUrl":self.plan.base.as_str(),"promptId":self.prompt_id,"state":self.state,"outputs":self.outputs,"error":self.error,"generationReady":false,"intent":self.plan.intent,"metadata":self.metadata,"appVersion":env!("CARGO_PKG_VERSION")});
        if let Some(root) = self
            .plan
            .media_root
            .as_ref()
            .and_then(|root| root.current_path())
        {
            value["outputRoot"] = json!(root);
        }
        if let Some(bridge) = &self.transition {
            value["transition"] = json!(bridge);
        }
        if matches!(self.state, "queued" | "running") {
            if let Ok(mut live) = self.live.lock() {
                value["phase"] = json!(live.phase.unwrap_or("backend"));
                if let Some(post) = &live.post {
                    value["postStage"] = post.clone();
                }
                if live.max > 0 {
                    value["progress"] = json!({"value":live.value,"max":live.max});
                    if let Some(unit) = live.unit {
                        value["progressUnit"] = json!(unit);
                    } else if let Some((pass, of)) = live.stages.pass {
                        value["samplingPass"] = json!({"pass":pass,"of":of});
                    }
                }
                if let Some(temporal) = &live.temporal {
                    value["temporalPreview"] = temporal.data.clone();
                    live.advertised_preview_video = temporal
                        .video
                        .as_ref()
                        .map(|file| (temporal.revision, Arc::clone(file)));
                }
                if let Some(preview) = &live.preview {
                    value["preview"] = json!(preview);
                }
            }
        }
        value
    }
    fn unknown(&mut self, error: String) {
        self.state = "unknown";
        self.outputs.clear();
        self.error = Some(bounded(&error));
    }
}

fn bounded(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(800).collect()
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .build()
        .map_err(|_| "Could not create diagnostic HTTP client".into())
}

async fn request(
    client: &reqwest::Client,
    base: &reqwest::Url,
    path: &str,
    body: Option<Value>,
) -> Result<(reqwest::StatusCode, Value), String> {
    let url = base
        .join(&crate::api_path(path))
        .map_err(|_| "Invalid native job endpoint")?;
    let request = if let Some(mut body) = body {
        if path == "prompt" {
            crate::split_models::respell(&mut body);
        }
        client.post(url).json(&body)
    } else {
        client.get(url)
    };
    // Do not echo URLs/transport internals into the frontend.
    let mut response = request
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| "Native job request failed; execution may be unknown")?;
    let status = response.status();
    if status.is_redirection() {
        return Err(format!(
            "Native job endpoint returned HTTP {status}; redirects forbidden"
        ));
    }
    // The tunnel answers for a paired machine that is off or out of reach.
    if status == reqwest::StatusCode::BAD_GATEWAY && crate::split_tunnel::epoch(base).is_some() {
        return Err("The other machine cannot be reached right now. A started job goes on there; DEAS fetches the result when it is back".into());
    }
    let limit = if path == "queue" {
        QUEUE_RESPONSE_LIMIT
    } else {
        RESPONSE_LIMIT
    };
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err("Native job response size limit exceeded".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Native job response interrupted")?
    {
        if chunk.len() > limit - bytes.len() {
            return Err("Native job response size limit exceeded".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let value = serde_json::from_slice(&bytes)
        .map_err(|_| format!("Native job endpoint returned invalid JSON (HTTP {status})"))?;
    Ok((status, value))
}

async fn get(client: &reqwest::Client, base: &reqwest::Url, path: &str) -> Result<Value, String> {
    let (status, value) = request(client, base, path, None).await?;
    if !status.is_success() {
        return Err(format!("Native job endpoint returned HTTP {status}"));
    }
    Ok(value)
}

/* ---------------- in-app VRAM free (owner toggle: freeOnRenderComplete) ----------------

The owner-requested toggle's in-app arm: free the owned backend after a STUDIO render
completes, not only at API queue end (`freeOnQueueEnd` lives in the cycle's door-driven
path; in-app renders never reach it). The wire is the cycle free leg's own — POST
`/free` with `{"unload_models": true, "free_memory": true}`, ack HTTP 200 + empty body
(resources.rs: the endpoint only ACKNOWLEDGES; the backend's idle worker does the
actual reset later, so a free that lands while other backend work is queued is safe
by backend design). The posture is the cycle's opposite, though: this arm is
fire-and-forget — a miss is one honest log line, never a retry, never a fault, never
a block on the job's completion path. The word itself ships OFF and lives in the
operator guard file; this module has no app-data access, so the settings bridge
mirrors the file's word into the process-wide flag below at every landed guard write,
and `agent_api::init_free_on_render` mirrors it at boot. */

/// The process-wide runtime word of the `freeOnRenderComplete` guard toggle.
/// `false` is the shipped posture: nothing frees until the operator flips it on.
pub(crate) static FREE_ON_RENDER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The process-wide runtime word of the `llmCycleUnload` guard toggle: the chat LLM
/// is unloaded off this PC's card before every in-app render. `false` is the shipped
/// posture: nothing is unloaded until the operator flips it on.
pub(crate) static LLM_CYCLE_UNLOAD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The process-wide runtime word of the `llmCycleReload` guard toggle: the chat LLM
/// is loaded back on its server after every in-app render completes. `false` is the
/// shipped posture: the model stays unloaded and the next chat answer reloads it
/// lazily. Non-functional while [`LLM_CYCLE_UNLOAD`] is off (the UI greys the word
/// out; the runtime ignores it too).
pub(crate) static LLM_CYCLE_RELOAD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The in-app completion hook: called at EVERY `job.state = "succeeded"` site so
/// every in-app completion path frees, each render's own base (the backend the job
/// ran on) included. Synchronous and silent while the word is off.
fn maybe_free_after_render(base: &reqwest::Url) {
    if !FREE_ON_RENDER.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    // The card-owner law (E14, resources.rs): while an agent-API cycle owns the
    // card, the cycle's own end legs free it — an in-app free here would race the
    // handoff and could violate an operator's `freeOnQueueEnd: false`. One honest
    // line, then silence: the cycle's legs are the card's authority right now.
    if crate::resources::fence_held() {
        crate::logs::push(
            crate::logs::Source::Deas,
            "INFO: free-after-render skipped: an agent-API cycle owns the card; the cycle's own end legs free it",
        );
        return;
    }
    // Fire-and-forget: the render is DONE, so the free may never block or fail the
    // completion path. The word is checked ONCE here — a spawned task that
    // re-checked it could see a concurrent settings write flip it mid-flight. And
    // `try_current` keeps the never-panic law structural: with no tokio runtime
    // there is nothing to spawn on, and the line says so instead of panicking.
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            let base = base.clone();
            handle.spawn(async move {
                if let Err(problem) = free_render_backend(base).await {
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!("INFO: free-after-render: {problem}"),
                    );
                }
            });
        }
        Err(_) => crate::logs::push(
            crate::logs::Source::Deas,
            "INFO: free-after-render skipped: no async runtime to run it on",
        ),
    }
}

/// One fire-and-forget free attempt on the cycle free leg's exact wire. The
/// dedicated shape exists because [`request`] parses the answer as JSON and the
/// stock ack is an EMPTY body: this arm rides [`client`] and checks the status and
/// emptiness itself, mirroring the cycle door's ack law (`cycle.rs` `free`).
pub(crate) async fn free_render_backend(base: reqwest::Url) -> Result<(), String> {
    let client = client()?;
    let url = base
        .join("api/free")
        .map_err(|_| "Invalid native job endpoint".to_owned())?;
    let response = client
        .post(url)
        .json(&json!({ "unload_models": true, "free_memory": true }))
        .send()
        .await
        .map_err(|_| "free request failed".to_owned())?;
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "free answer unreadable".to_owned())?;
    if status != reqwest::StatusCode::OK || !bytes.is_empty() {
        return Err(format!(
            "backend did not acknowledge the release (status {status}, {} body bytes)",
            bytes.len()
        ));
    }
    Ok(())
}

/* ---------------- in-app LLM cycle (owner toggles: llmCycleUnload + llmCycleReload) ----------------

The owner-requested toggle's enforcement arm: when the UNLOAD word is ON, the chat
LLM is unloaded off THIS PC's card before every in-app (studio/diagnostic/workbench)
generation, so the picture gets the VRAM; when the RELOAD word is ON (and the UNLOAD
word is ON with it — reload is non-functional without unload), the LLM is loaded
back on its server after the render completes. `free_llm` arms the `UNLOADED`
one-shot the chat seam already reads, so no new success-site call is needed for the
unload leg. The seam is the chat render's own (`gpu_swap::free_llm`), reused verbatim:
remote servers, the local runner and an absent model all answer `Freed{skipped}`, so
the enforcement never errors and never blocks a render. Enforced at the COMMAND layer
— awaited before the job is submitted in every in-app generation command (`native_job_submit`,
`native_workbench_run`, `native_auto_refine`, `native_h3_refmod_submit`,
`native_dial_make_submit`) — because
`submit`/`submit_inner` carry ~30 test call sites and threading `env_root` through
them would be churn for one word.

The reload leg is the completion seam's mirror: `maybe_reload_llm_after_render` is
fire-and-forget at the two succeeded sites inside `poll_present`, rides the Job's own
`llm_root` (stamped at submit from the engine's approved plan) to read the LLM
settings, and calls `gpu_swap::reload_llm` — POST `/load`, then poll `/v1/models`
until the model reports loaded. Like the free word above, this module has no
app-data access: the settings bridge mirrors the file's words into
[`LLM_CYCLE_UNLOAD`] / [`LLM_CYCLE_RELOAD`] at every landed guard write, and
`agent_api::init_free_on_render` mirrors them at boot. */

/// Enforced in-app LLM unload: when the word is ON, free the chat LLM off this PC's
/// card before a generation so the picture gets the VRAM. Never errors — `free_llm`
/// answers `Freed{skipped}` for remote/local/absent. Awaits the settle.
pub(crate) async fn free_llm_for_render(engine: Option<&crate::install::Engine>) {
    if !LLM_CYCLE_UNLOAD.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    // The environment root is the approved plan's storage path: the same fact the
    // chat door's `env_root` reads. No approved environment means no LLM settings to
    // read, so nothing is freed and nothing is said.
    let Some(root) = engine
        .and_then(|e| e.approved_plan())
        .map(|p| std::path::PathBuf::from(p.request.storage_path))
    else {
        return;
    };
    let config = match crate::llm::read(&root) {
        Ok(config) => config,
        Err(problem) => {
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("INFO: llm-cycle: LLM settings unreadable: {problem}"),
            );
            return;
        }
    };
    let freed = crate::forge::gpu_swap::free_llm(&config).await;
    // One honest line either way: what went, or why nothing did.
    match freed.skipped.as_deref() {
        Some(why) => crate::logs::push(
            crate::logs::Source::Deas,
            &format!("INFO: llm-cycle: LLM not unloaded before the render: {why}"),
        ),
        None => crate::logs::push(
            crate::logs::Source::Deas,
            &format!(
                "INFO: llm-cycle: unloaded the LLM before the render ({}); it loads again with the next answer",
                freed.unloaded.join(", ")
            ),
        ),
    }
}

/// The one gate every in-app generation command rides before its render: the word ON,
/// the submit confirmed, and no agent-API cycle owning the card (a cycle-managed submit
/// never unloads for nothing — the cycle's own legs own the VRAM then). One home so the
/// generation commands cannot drift on the gate's shape.
pub(crate) async fn gate_llm_cycle_for_submit(
    confirmed: bool,
    engine: Option<&crate::install::Engine>,
) {
    if confirmed && !crate::resources::fence_held() {
        free_llm_for_render(engine).await;
    }
}

/// The same gate for generation commands that carry no confirm flag (RefMod create,
/// dial make): the word ON and no cycle fence owning the card is the whole law.
pub(crate) async fn gate_llm_cycle(engine: Option<&crate::install::Engine>) {
    if !crate::resources::fence_held() {
        free_llm_for_render(engine).await;
    }
}

/// Stamps the approved environment's root on the session so the Job built at submit
/// carries it: the reload leg reads the LLM settings from this root after the render
/// (`Jobs` holds no Engine, and Engine is not Clone-cheap — the root string rides the
/// Job instead). Called at the two submit paths that hold an engine
/// (`native_job_submit`, `workbench_run_inner`).
pub(crate) fn note_llm_root(jobs: &Jobs, engine: Option<&crate::install::Engine>) {
    let root = engine
        .and_then(|e| e.approved_plan())
        .map(|p| p.request.storage_path);
    if let Ok(mut session) = jobs.lock() {
        session.llm_root = root;
        session.owned_run = engine.map(|e| e.backend.run_watch());
    }
}

/// The completion seam's reload arm: when the RELOAD word is ON (and the UNLOAD word
/// is ON with it — reload is non-functional without unload), load the chat LLM back
/// on its server after the render. Fire-and-forget like [`maybe_free_after_render`]:
/// a miss is one honest log line from [`crate::forge::gpu_swap::reload_llm`], never
/// a retry, never a fault, never a block on the completion path. The Job's own
/// `llm_root` says where the LLM settings live; a missing root is one honest miss
/// line. A second call for the same render (the audio stage re-enters the success
/// branch) is harmless: the unloaded model is remembered once and taken once.
fn maybe_reload_llm_after_render(job: &Job) {
    if !LLM_CYCLE_RELOAD.load(std::sync::atomic::Ordering::Relaxed)
        || !LLM_CYCLE_UNLOAD.load(std::sync::atomic::Ordering::Relaxed)
    {
        return;
    }
    // The card-owner law (E14, resources.rs): while an agent-API cycle owns the
    // card, the cycle's own legs own the VRAM — an in-app reload here would race
    // the handoff. One honest line, then silence.
    if crate::resources::fence_held() {
        crate::logs::push(
            crate::logs::Source::Deas,
            "INFO: llm-cycle: reload-after-render skipped: an agent-API cycle owns the card",
        );
        return;
    }
    // A missed stamp is invisible unless it says so: one honest line, then silence.
    let Some(root) = job.llm_root.clone() else {
        crate::logs::push(
            crate::logs::Source::Deas,
            "INFO: llm-cycle: reload-after-render skipped: no LLM root stamped on the job",
        );
        return;
    };
    // Fire-and-forget: the render is DONE, so the reload may never block or fail the
    // completion path. `try_current` keeps the never-panic law structural: with no
    // tokio runtime there is nothing to spawn on, and the line says so instead.
    let backend = job.plan.base.clone();
    match tokio::runtime::Handle::try_current() {
        Ok(handle) => {
            handle.spawn(async move {
                let config = match crate::llm::read(std::path::Path::new(&root)) {
                    Ok(config) => config,
                    Err(problem) => {
                        crate::logs::push(
                            crate::logs::Source::Deas,
                            &format!("INFO: llm-cycle: LLM settings unreadable: {problem}"),
                        );
                        return;
                    }
                };
                crate::forge::gpu_swap::reload_llm(&config, &backend).await;
            });
        }
        Err(_) => crate::logs::push(
            crate::logs::Source::Deas,
            "INFO: llm-cycle: reload-after-render skipped: no async runtime to run it on",
        ),
    }
}

/* -------- test gate for the process-wide free seam (the FENCE_TEST_GATE idiom) -------- */

/// `FREE_ON_RENDER`, `LLM_CYCLE_UNLOAD` and `LLM_CYCLE_RELOAD` are one static per test
/// binary, so every test that flips them — the settings-bridge seam tests and the
/// free/reload-after-render tests — races every other such test under cargo's default
/// multi-threaded runner, exactly like [`crate::resources::FENCE_TEST_GATE`] does for
/// the cycle fence. The serialized gate is the house answer: take the ticket for the
/// whole flip-test-release span. The lock payload is a unit and the atomics carry
/// nothing worth halting a binary over, so a poisoned lock carries nothing worth a
/// stop either: take the inner value and let the run continue.
#[cfg(test)]
pub(crate) static FREE_ON_RENDER_TEST_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The ticket [`free_on_render_test_gate`] hands out; it holds the gate for the
/// caller's whole span and drops it with the ticket.
#[cfg(test)]
pub(crate) struct FreeOnRenderTicket(Option<std::sync::MutexGuard<'static, ()>>);

#[cfg(test)]
impl Drop for FreeOnRenderTicket {
    fn drop(&mut self) {
        let _ = self.0.take();
    }
}

/// Takes [`FREE_ON_RENDER_TEST_GATE`], poison-tolerant. Bind the returned ticket
/// for the whole flag-touching span: `let _gate = free_on_render_test_gate();`.
#[cfg(test)]
pub(crate) fn free_on_render_test_gate() -> FreeOnRenderTicket {
    FreeOnRenderTicket(Some(
        FREE_ON_RENDER_TEST_GATE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    ))
}

/// Protocol sanity bound on a LoRA list, not a product limit: every model chains as many LoRAs as the user selects.
pub(crate) const MAX_RUN_LORAS: usize = 1024;
/// PR13 stage 1: the closed cap on one row's `regions` entries (the row grammar's 1..8 law).
pub(crate) const MAX_REGIONS: usize = 8;
/// PR13 stage 2 leg B: the MEASURED invoke weight cap. The invoke arm rides the LLM
/// adapter's output scaling (t5xxl_weights); above it the scaled region conditioning
/// pushes the model's fp16 activations past the overflow ceiling mid-denoise — NaN
/// enters the residual stream, propagates, and the VAE decodes BLACK (measured: 2.5
/// black at step 2, 3.0 black at two seeds; 1.0/1.5/2.0 clean at BOTH 512x512/8 steps
/// and the 1536x1024/30-step house canvas). The stock style has no such limit
/// (output-blend semantics, measured fine at 3.0; the 0..=10 range law stands).
pub(crate) const INVOKE_WEIGHT_CAP: f64 = 2.0;
pub(crate) const ANIMA_LORA_NODE: &str = "DEAS_AnimaLoraLoader";

/// Does this row engage the Director-based H3 still arm? ONE predicate for the whole box — the compiler,
/// the Agent API door and its denoise pin: the switch is `h3Edit.ref2img: true`; absent or `false` is the
/// stock picture-edit arm (owner ruling 2026-12-06).
pub(crate) fn h3_ref2img_engaged(h3: Option<&Value>) -> bool {
    h3.and_then(|h| h.get("ref2img"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// The compile-side mirror of the door's `ref2img` law, in named declarations so the door's source-lift
/// pin (`fill_plane::tests::the_ref2img_refusal_words_are_lifted_from_the_production_source`) can prove
/// the words live here, and a row is never told two different stories.
pub(crate) const H3_REF2IMG_ROWS_LAW: &str = "Invalid h3Edit.refmods: RefMod latents are loaded only by MiniMaxH3Director and the stock picture-edit node has no reference lane, so h3Edit.ref2img must be true to carry them";
pub(crate) const H3_REF2IMG_AUDIO_LAW: &str = "Invalid h3Edit.audioVae: a listed ComfyUI model name for the Director guide's audio VAE - it travels with h3Edit.ref2img";
pub(crate) const H3_REF2IMG_AUDIO_ORPHAN_LAW: &str = "Invalid h3Edit.audioVae: it travels with h3Edit.ref2img, because it is the Director's component and the stock picture-edit arm has no audio VAE to load";
pub(crate) const H3_REF2IMG_ROWS_SHAPE_LAW: &str = "Invalid h3Edit.refmods: is an array of {slot, name, strength, description?} rows, or absent entirely";

#[path = "jobs_output_names.rs"]
mod output_names;

const MOVIE_APPROVAL_ERROR: &str = "The prepared Movie Maker Director prompt or reference order changed. Prepare the scene again.";

fn validate_movie_graph(intent: &Value, graph: &Value) -> Result<(), String> {
    let Some(approval) = intent.get("movieApproval") else {
        return Ok(());
    };
    let expected = approval["prompt"].as_str().ok_or(MOVIE_APPROVAL_ERROR)?;
    let inputs = &graph["D"]["inputs"];
    if graph["D"]["class_type"] != "MiniMaxH3Director"
        || inputs["mode"] != "REF2VA"
        || inputs["builder_state"] != ""
        || inputs["prompt"].as_str() != Some(expected)
    {
        return Err(MOVIE_APPROVAL_ERROR.into());
    }
    let timeline: Value = serde_json::from_str(inputs["timeline_data"].as_str().unwrap_or(""))
        .map_err(|_| MOVIE_APPROVAL_ERROR)?;
    let media = approval["media"].as_array().ok_or(MOVIE_APPROVAL_ERROR)?;
    let rows = timeline["items"].as_array().ok_or(MOVIE_APPROVAL_ERROR)?;
    let mods = approval["refmods"].as_array().ok_or(MOVIE_APPROVAL_ERROR)?;
    let actual_mods = timeline["refmods"].as_array();
    let expected_mods: Vec<_> = mods.iter().map(|row| {
        json!({"slot":row["slot"], "name":crate::jobs_video::refmod_bundle_name(row["name"].as_str().unwrap_or_default()),
            "enabled":true, "strength":row["strength"], "description":row.get("description").cloned().unwrap_or(json!(""))})
    }).collect();
    if rows.len() != media.len()
        || timeline["prompt_blocks"] != json!([])
        || (if expected_mods.is_empty() { actual_mods.is_some() } else { actual_mods != Some(&expected_mods) })
        || rows.iter().zip(media).enumerate().any(|(order, (row, item))| {
            row["type"] != item["type"]
                || row["value"] != item["file"]
                || row["slot"] != item["slot"]
                || row["order"] != order
                || row["enabled"] != true
                || row["media_mode"] != item["mediaMode"]
                || row["trim_start"] != item["trimStart"]
                || row["trim_end"] != item["trimEnd"]
        })
        || (intent["h3"]["continuity"]["sourceId"].as_str().is_some_and(|id| !id.is_empty())
            && timeline["continuity"]["continuation_prompt"].as_str() != Some(expected))
    {
        return Err(MOVIE_APPROVAL_ERROR.into());
    }
    Ok(())
}

const MOVIE_REFMOD_ERROR: &str = "The Movie Maker RefMod entries do not match the approved visual references. Refresh the RefMod library and prepare the scene again.";

fn approved_refmod_entries(approval: &Value) -> Result<Option<Vec<(String, &Value)>>, String> {
    let Some(kinds) = approval.get("refmodKinds") else {
        if approval["refmods"].as_array().is_some_and(|rows| !rows.is_empty()) {
            return Err(MOVIE_REFMOD_ERROR.into());
        }
        return Ok(None);
    };
    let kinds = kinds.as_array().ok_or(MOVIE_REFMOD_ERROR)?;
    let rows = approval["refmods"].as_array().ok_or(MOVIE_REFMOD_ERROR)?;
    if kinds.len() != rows.len() {
        return Err(MOVIE_REFMOD_ERROR.into());
    }
    let (mut latent_images, mut latent_videos) = (0, 0);
    let mut entries = Vec::with_capacity(rows.len());
    for (row, kinds) in rows.iter().zip(kinds) {
        let name = row["name"].as_str().ok_or(MOVIE_REFMOD_ERROR)?;
        let members = kinds.as_array().ok_or(MOVIE_REFMOD_ERROR)?;
        if members.is_empty() {
            return Err(MOVIE_REFMOD_ERROR.into());
        }
        for kind in members {
            match kind.as_str() {
                Some("image") => latent_images += 1,
                Some("video") => latent_videos += 1,
                _ => return Err(MOVIE_REFMOD_ERROR.into()),
            }
        }
        entries.push((crate::jobs_video::refmod_bundle_name(name), kinds));
    }
    let media = approval["media"].as_array().ok_or(MOVIE_REFMOD_ERROR)?;
    let images = media.iter().filter(|row| row["type"] == "image").count();
    let videos = media.iter().filter(|row| row["type"] == "video").count();
    // Count each encoded member in its native lane. Raw-file trim limits stay in validate_h3_media.
    if images + latent_images > 9
        || videos + latent_videos > 3
        || media.len() + latent_images + latent_videos > 12
    {
        return Err(MOVIE_REFMOD_ERROR.into());
    }
    Ok(Some(entries))
}

/// Compare the ordered member list with DaSiWa's read-only library before prepare and dispatch.
async fn check_movie_refmod_library(
    client: &reqwest::Client,
    base: &reqwest::Url,
    approval: &Value,
) -> Result<(), String> {
    let Some(entries) = approved_refmod_entries(approval)? else {
        return Ok(());
    };
    if entries.is_empty() {
        return Ok(());
    }
    let library = get(client, base, "dasiwa/refmods").await.map_err(|_| MOVIE_REFMOD_ERROR)?;
    let rows = library.as_array().ok_or(MOVIE_REFMOD_ERROR)?;
    for (name, kinds) in entries {
        let mut matches = rows.iter().filter(|row| row["name"].as_str() == Some(name.as_str()));
        if !matches.next().is_some_and(|row| &row["kinds"] == kinds) || matches.next().is_some() {
            return Err(MOVIE_REFMOD_ERROR.into());
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn native_movie_refmod_thumbnails(
    app: tauri::AppHandle,
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: Option<String>,
    names: Vec<String>,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    if names.len() > 128 {
        return Err("Too many RefMod thumbnail names".into());
    }
    if base_url
        .as_deref()
        .is_some_and(|base| LocalModels::owned(&engine, base).is_empty())
    {
        return Ok(BTreeMap::new());
    }
    let Ok(root) = engine.environment_root() else {
        return Ok(BTreeMap::new());
    };
    let mut roots = vec![root.join("ComfyUI/models")];
    roots.extend(crate::settings::read(&root)?.models.map(PathBuf::from));
    let thumbnails = tauri::async_runtime::spawn_blocking(move || {
        let roots: Vec<_> = roots
            .iter()
            .filter_map(|root| {
                let root = dunce::canonicalize(root).ok()?;
                let refmods = dunce::canonicalize(root.join("refmods")).ok()?;
                (refmods.starts_with(root) && refmods.is_dir()).then_some(refmods)
            })
            .collect();
        names
            .into_iter()
            .filter_map(|name| {
                let path = refmod_sidecar(&roots, &name)?;
                Some((name, path.to_str()?.to_owned()))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    })
    .await
    .map_err(|_| "RefMod thumbnail lookup stopped")?;
    Ok(only_shown(&app, thumbnails))
}

/// Drops pictures the window may not load, so the page gets no broken ones.
#[cfg(feature = "desktop")]
fn only_shown(
    app: &tauri::AppHandle,
    mut found: std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    use tauri::Manager;
    let scope = app.asset_protocol_scope();
    found.retain(|_, path| scope.is_allowed(path));
    found
}
/// The server checks the folder when the browser asks for the picture (`server/files.rs`).
#[cfg(not(feature = "desktop"))]
fn only_shown(
    _: &tauri::AppHandle,
    found: std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    found
}

fn refmod_sidecar(roots: &[std::path::PathBuf], name: &str) -> Option<std::path::PathBuf> {
    if !model_name(name) {
        return None;
    }
    let stem = crate::jobs_video::refmod_bundle_name(name);
    if stem.is_empty() {
        return None;
    }
    for root in roots {
        let bundle = root.join(format!("{stem}.safetensors"));
        let Ok(bundle) = dunce::canonicalize(bundle) else {
            continue;
        };
        if !bundle.starts_with(root) || !bundle.is_file() {
            continue;
        }
        // The first local bundle by this name wins, even without an image.
        for extension in ["png", "jpg", "jpeg", "webp", "PNG", "JPG", "JPEG", "WEBP"] {
            let candidate = root.join(format!("{stem}.{extension}"));
            let Ok(path) = dunce::canonicalize(candidate) else {
                continue;
            };
            if path.parent() == bundle.parent() && path.starts_with(root) && path.is_file() {
                return Some(path);
            }
        }
        return None;
    }
    None
}

pub(crate) fn compile(i: &Value) -> Result<Value, String> {
    if let Some(approval) = i.get("movieApproval") {
        let prompt = approval["prompt"].as_str().ok_or(MOVIE_APPROVAL_ERROR)?;
        if i["recipeId"] != "video-generation"
            || i["family"] != "minimax-h3"
            || i["h3"]["mode"] != "REF2VA"
            || i["positivePrompt"] != prompt
            || !prompt.starts_with("subject_definitions:\n")
            || prompt.chars().count() > 7000
            || !approval["media"].is_array()
            || approval["media"] != i["h3"]["media"]
            || !approval["refmods"].is_array()
            || i["h3"].get("refmods").cloned().unwrap_or(json!([])) != approval["refmods"]
        {
            return Err(MOVIE_APPROVAL_ERROR.into());
        }
        approved_refmod_entries(approval)?;
        let mut recipe = i.clone();
        recipe.as_object_mut().unwrap().remove("movieApproval");
        let graph = compile(&recipe)?;
        validate_movie_graph(i, &graph)?;
        return Ok(graph);
    }
    if i.get("nameStages").is_some() {
        return output_names::compile(i);
    }
    if i.get("exactSize").is_some() {
        // The savers get it in `prepare`; every stage before them works on the whole canvas.
        crate::exact_size::validate(i)?;
        let mut recipe = i.clone();
        recipe.as_object_mut().unwrap().remove("exactSize");
        return compile(&recipe);
    }
    if let Some(overrides) = i.get("componentOverrides") {
        let slots = ["textEncoders", "vaes", "audioVaes", "textProjections"];
        if overrides.as_object().is_none_or(|o| o.len() != slots.len())
            || slots.iter().any(|slot| !overrides[*slot].is_boolean())
        {
            return Err("Invalid componentOverrides: four explicit slot booleans required".into());
        }
        let mut recipe = i.clone();
        recipe.as_object_mut().unwrap().remove("componentOverrides");
        return compile(&recipe);
    }
    if audio_post::settings(i)?.is_some() {
        let mut recipe = i.clone();
        recipe.as_object_mut().unwrap().remove("audioEnhance");
        return compile(&recipe);
    }
    if crate::jobs_sam3_video::is_video_mask(i) {
        return crate::jobs_sam3_video::compile(i);
    }
    if crate::jobs_sam3::is_sam3(i) {
        return crate::jobs_sam3::compile(i);
    }
    if crate::jobs_music::is_music(i) {
        return crate::jobs_music::compile(i);
    }
    if crate::jobs_video::is_video(i) {
        return crate::jobs_video::compile(i);
    }
    const FIELDS: [&str; 13] = [
        "recipeId",
        "version",
        "positivePrompt",
        "negativePrompt",
        "checkpoint",
        "seed",
        "width",
        "height",
        "steps",
        "cfg",
        "sampler",
        "scheduler",
        "outputPrefix",
    ];
    let fields = &FIELDS;
    let object = i.as_object().ok_or("Expected a diagnostic intent object")?;
    // An absent or empty LoRA list compiles the plain graph.
    let loras = object
        .get("loras")
        .map(|v| v.as_array().ok_or("Invalid loras"))
        .transpose()?;
    // `inputImage` + `denoise` switch the recipe to image-to-image (LoadImage → VAEEncode instead of an empty latent).
    let image = object.get("inputImage");
    let resize = object.get("inputResize");
    if image.is_some() != object.contains_key("denoise") {
        return Err("inputImage and denoise must be given together".into());
    }
    // `inputMask` (inpaint) is a mask this app uploaded via `native_mask_upload`, painted at the source's own size.
    let mask = object.get("inputMask");
    if mask
        .is_some_and(|m| image.is_none() || resize.is_some() || !m.as_str().is_some_and(mask_name))
    {
        return Err("Invalid inputMask: an uploaded mask for an unresized inputImage".into());
    }
    let blur = object.get("maskBlur");
    if blur.is_some_and(|b| {
        mask.is_none()
            || b.as_u64().is_none_or(|n| {
                n > 31
                    || n >= i["width"]
                        .as_u64()
                        .unwrap_or(0)
                        .min(i["height"].as_u64().unwrap_or(0))
            })
    }) {
        return Err(
            "Invalid maskBlur: integer 0..31 smaller than source edges, with inputMask".into(),
        );
    }
    let crop = object.get("inpaintCrop");
    if crop.is_some_and(|c| {
        mask.is_none()
            || c.as_object().is_none_or(|o| o.len() != 6)
            || ["x", "y", "width", "height", "targetWidth", "targetHeight"]
                .iter()
                .any(|k| {
                    c[*k]
                        .as_u64()
                        .is_none_or(|n| n > 8192 || (n == 0 && !["x", "y"].contains(k)))
                })
            || c["x"].as_u64().unwrap_or(8193) + c["width"].as_u64().unwrap_or(8193)
                > i["width"].as_u64().unwrap_or(0)
            || c["y"].as_u64().unwrap_or(8193) + c["height"].as_u64().unwrap_or(8193)
                > i["height"].as_u64().unwrap_or(0)
            || ["targetWidth", "targetHeight"]
                .iter()
                .any(|k| c[*k].as_u64().is_none_or(|n| n < CANVAS_MIN || n % 8 != 0))
            || c["targetWidth"].as_u64().unwrap_or(8193)
                * c["targetHeight"].as_u64().unwrap_or(8193)
                > 16_777_216
    }) {
        return Err("Invalid inpaintCrop: bounded source rectangle and model-aligned target dimensions with inputMask".into());
    }
    let (canvas_w, canvas_h) = conditioning_canvas(i);
    // `inputLayers` paste up to 4 extra images (input or `[output]` files) onto the source, in source pixels, before encoding.
    let layers = object.get("inputLayers");
    if layers.is_some_and(|l| {
        image.is_none()
            || l.as_array().is_none_or(|a| {
                a.is_empty()
                    || a.len() > 4
                    || a.iter().any(|layer| {
                        layer.as_object().is_none_or(|o| o.len() != 5)
                            || !layer["image"].as_str().is_some_and(model_name)
                            || ["x", "y", "width", "height"].iter().any(|k| {
                                !layer[*k]
                                    .as_u64()
                                    .is_some_and(|n| n <= 8192 && (n > 0 || ["x", "y"].contains(k)))
                            })
                    })
            })
    }) {
        return Err(
            "Invalid inputLayers: 1-4 {image, x, y, width, height} on an inputImage".into(),
        );
    }
    // PR13 stage 1 — REGIONAL PROMPTING: `regions` applies up to 8 per-region prompts inside
    // masks/areas of the SAME image. The global positivePrompt owns the BACKGROUND only and the
    // negativePrompt stays image-wide (the design §5(b) background-vs-whole-frame law). The row
    // grammar is closed: each entry carries EXACTLY one locator (`mask` placement OR `area`
    // rectangle), a non-empty `prompt`, and the optional `weight` (0..=10, the stock nodes'
    // strength) and `order` (integer >= 0, a DEAS-defined tie-break — stock ComfyUI and Invoke
    // carry no order field, so this compiler defines the semantics: entries apply in ascending
    // `order`, stable on ties in row order). NaN guard: an empty array refuses by the 1..8 law,
    // and the compile can never fully block a row — the base entry covers the whole image and
    // each region is an ADDITIONAL conditioning entry joined by ConditioningCombine (the stock
    // sampler weighs every entry per pixel: at strength s a region blends with the base as
    // (base·1 + region·s)/(1+s), 50/50 at s=1; where no region covers, base only), so no
    // attention row is ever empty.
    let regions = object.get("regions");
    if regions.is_some_and(|r| r.as_array().is_none()) {
        return Err("Invalid regions: expected an array of 1..8 entries".into());
    }
    if let Some(entries) = regions.and_then(Value::as_array) {
        if entries.is_empty() || entries.len() > MAX_REGIONS {
            return Err(format!(
                "Invalid regions: expected 1..{MAX_REGIONS} entries"
            ));
        }
        // Red-team C1 — the invoke weight cap is ROW-LEVEL: the row mechanism below
        // routes EVERY entry through the invoke arm when ANY entry says "invoke", so
        // the fp16-overflow cap binds EVERY entry's weight, not just the
        // invoke-styled one. Computed once, before the loop.
        let row_has_invoke = entries
            .iter()
            .any(|entry| entry.get("style").and_then(Value::as_str) == Some("invoke"));
        for (index, entry) in entries.iter().enumerate() {
            let entry_object = entry
                .as_object()
                .ok_or_else(|| format!("Invalid regions[{index}]: expected an entry object"))?;
            if !entry_object.keys().all(|key| {
                ["mask", "area", "prompt", "weight", "order", "style"].contains(&key.as_str())
            }) {
                return Err(format!(
                    "Invalid regions[{index}]: unknown entry key; the closed set is mask|area (exactly one), prompt, weight?, order?, style?"
                ));
            }
            let has_mask = entry_object.contains_key("mask");
            let has_area = entry_object.contains_key("area");
            if has_mask == has_area {
                return Err(format!(
                    "Invalid regions[{index}]: exactly one locator is required - mask or area, never both and never neither"
                ));
            }
            if has_mask && !entry_object["mask"].as_str().is_some_and(mask_name) {
                return Err(format!(
                    "Invalid regions[{index}].mask: an uploaded mask placement (deas-masks/...)"
                ));
            }
            if let Some(area) = entry_object.get("area") {
                let rectangle = area.as_object().ok_or_else(|| {
                    format!("Invalid regions[{index}].area: expected {{x,y,width,height}}")
                })?;
                if rectangle.len() != 4
                    || !["x", "y", "width", "height"]
                        .iter()
                        .all(|key| rectangle.contains_key(*key))
                {
                    return Err(format!(
                        "Invalid regions[{index}].area: exactly {{x,y,width,height}} as fractions 0..1"
                    ));
                }
                // Validate every edge first, THEN the bounds — a sum read before the
                // opposite edge was checked would read a non-number.
                let mut edges: Vec<(&str, f64)> = Vec::with_capacity(4);
                for key in ["x", "y", "width", "height"] {
                    match rectangle[key]
                        .as_f64()
                        .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
                    {
                        Some(value) => edges.push((key, value)),
                        None => {
                            return Err(format!(
                                "Invalid regions[{index}].area.{key}: a finite fraction 0..1"
                            ));
                        }
                    }
                }
                for (key, value) in &edges {
                    if ["width", "height"].contains(key) && *value <= 0.0 {
                        return Err(format!(
                            "Invalid regions[{index}].area.{key}: greater than 0"
                        ));
                    }
                }
                if edges[0].1 + edges[2].1 > 1.0 || edges[1].1 + edges[3].1 > 1.0 {
                    return Err(format!(
                        "Invalid regions[{index}].area: x + width and y + height stay within 1"
                    ));
                }
            }
            match entry_object.get("prompt") {
                Some(prompt)
                    if prompt.as_str().is_some_and(|text| {
                        !text.is_empty()
                            && text.encode_utf16().count() <= 16384
                            && !text.contains('\0')
                    }) => {}
                _ => {
                    return Err(format!(
                        "Invalid regions[{index}].prompt: a non-empty string of at most 16384 UTF-16 units without NUL"
                    ));
                }
            }
            if let Some(weight) = entry_object.get("weight") {
                if !weight
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && (0.0..=10.0).contains(&n))
                {
                    return Err(format!(
                        "Invalid regions[{index}].weight: a finite number 0..=10"
                    ));
                }
            }
            if let Some(order) = entry_object.get("order") {
                if order.as_u64().is_none() {
                    return Err(format!(
                        "Invalid regions[{index}].order: an integer >= 0 (a tie-break only)"
                    ));
                }
            }
            // PR13 stage 2 leg A — the per-entry `style`: the closed vocabulary and the
            // mask-shaped law. "stock" (the default) compiles the stage-1 ConditioningSet*
            // chain; "invoke" compiles the DaSiWa pack's per-family invoke node (anima →
            // DaSiWaRegionalAnimaPrompting, krea-2 → DaSiWaRegionalKrea2Prompting, sdxl →
            // DaSiWaRegionalSdxlPrompting — the ported InvokeAI cross-attention mask). The
            // invoke mechanism is mask-shaped: an area locator beside it refuses HERE, under
            // both styles' walls, before the temporal wall ever reads the row.
            if let Some(style) = entry_object.get("style") {
                match style.as_str() {
                    Some("stock") | Some("invoke") => {}
                    _ => {
                        return Err(format!(
                            "Invalid regions[{index}].style: \"stock\" or \"invoke\""
                        ))
                    }
                }
                if style.as_str() == Some("invoke") && has_area {
                    return Err(format!(
                        "Invalid regions[{index}]: style \"invoke\" is mask-shaped - area locators stay stock-only"
                    ));
                }
            }
            // PR13 stage 2 leg B — the MEASURED invoke weight cap (INVOKE_WEIGHT_CAP),
            // ROW-LEVEL (red-team C1): the row is ONE mechanism — when ANY entry names
            // style "invoke", EVERY entry rides the invoke arm (the law below), so the
            // fp16-overflow cap binds EVERY entry's weight. An unstyled {weight: 5}
            // beside an invoke entry used to slip past the per-entry wall and render
            // BLACK. Refuse BY NAME, never silently clamp. The range law above already
            // refused anything outside 0..=10, so a weight reaching here is finite and
            // in range.
            if row_has_invoke {
                if let Some(weight) = entry_object.get("weight") {
                    if weight.as_f64().is_some_and(|n| n > INVOKE_WEIGHT_CAP) {
                        let own_invoke =
                            entry_object.get("style").and_then(Value::as_str) == Some("invoke");
                        return Err(format!(
                            "Invalid regions[{index}].weight: style \"invoke\" caps weight at {:.1} - above it the model's fp16 activations overflow and the row renders black (measured){}",
                            INVOKE_WEIGHT_CAP,
                            if own_invoke {
                                "; use style \"stock\" for stronger regional blending (weight up to 10)"
                            } else {
                                "; the row's invoke arm routes EVERY entry through the invoke node, so this cap binds it too - the whole row must go stock to carry a heavier weight"
                            }
                        ));
                    }
                }
            }
        }
        // PR13 stage 2 leg A — the row is ONE mechanism: when any entry names style
        // "invoke", every entry rides the invoke arm (stock-or-absent); an explicit
        // "stock" beside an "invoke" refuses. The design names one arm per row — the stock
        // Set chain and the pack node never share a conditioning head, and a mixed row has
        // no defined merge (which arm owns the base entry?). Leg B may revisit per entry.
        let has_invoke = row_has_invoke;
        let has_explicit_stock = entries
            .iter()
            .any(|entry| entry.get("style").and_then(Value::as_str) == Some("stock"));
        if has_invoke && has_explicit_stock {
            return Err(
                "Invalid regions: style is per-row in this build - an explicit \"stock\" entry beside an \"invoke\" entry refuses; give the whole row one style".into(),
            );
        }
    }
    // `family` names a checkpoint-loader family whose recipe points differ (Lumina2 latent/patch); optional.
    let family = object.get("family");
    if family.is_some_and(|f| !f.as_str().is_some_and(safe_choice)) {
        return Err("Invalid family: a safe bundled family id".into());
    }
    // `diffusion` loads `checkpoint` as a diffusion model with a separate text encoder and VAE.
    let skip_layers = object.get("skipLayers");
    let diffusion = object.get("diffusion");
    let anima_lora_remap = object
        .get("animaLoraRemap")
        .map(|value| {
            value
                .as_bool()
                .ok_or("Invalid animaLoraRemap: expected a boolean")
        })
        .transpose()?
        .unwrap_or(false);
    if anima_lora_remap
        && diffusion.is_none_or(|d| {
            d["clipType"] != "stable_diffusion"
                || family.or_else(|| d.get("family")).and_then(Value::as_str) != Some("anima")
                || d.get("family").is_some_and(|name| name != "anima")
        })
    {
        return Err("Anima LoRA compatibility requires an Anima image model".into());
    }
    if diffusion.is_some_and(|d| {
        d.as_object().is_none_or(|o| {
            !(3..=5).contains(&o.len())
                || o.keys().any(|k| {
                    !["textEncoder", "textEncoder2", "clipType", "vae", "family"]
                        .contains(&k.as_str())
                })
        }) || !["textEncoder", "vae"]
            .iter()
            .all(|k| d[*k].as_str().is_some_and(comfy_model_name))
            || !d["clipType"].as_str().is_some_and(safe_choice)
            || d.get("family")
                .is_some_and(|v| !v.as_str().is_some_and(safe_choice))
            || d.get("textEncoder2").is_some_and(|v| {
                !v.as_str().is_some_and(comfy_model_name) || v == &d["textEncoder"]
            })
    }) {
        return Err(
            "Invalid diffusion: expected {textEncoder, clipType, vae} and an optional textEncoder2"
                .into(),
        );
    }
    if diffusion.is_some_and(|d| d["clipType"] == "moss_image") {
        let multiple =
            crate::model_families::image_multiple("moss_image").expect("MOSS canvas grid");
        if [&canvas_w, &canvas_h]
            .iter()
            .any(|n| n.as_u64().is_none_or(|n| n % multiple != 0))
        {
            return Err(format!(
                "MOSS-Image dimensions must be multiples of {multiple}"
            ));
        }
        // The refine pass re-encodes through the Flux2 VAE, so its target rides the same /16 grid.
        if let Some(r) = object.get("refine").and_then(Value::as_object) {
            for k in ["width", "height"] {
                if let Some(n) = r.get(k).and_then(Value::as_u64) {
                    if n % multiple != 0 {
                        return Err(format!(
                            "MOSS-Image refine dimensions must be multiples of {multiple}"
                        ));
                    }
                }
            }
        }
        if ["inputLayers", "sigmas"]
            .iter()
            .any(|k| object.contains_key(*k))
            || object
                .get("options")
                .is_some_and(|o| o.as_object().is_none_or(|o| !o.is_empty()))
            || resize.is_some_and(|r| r.get("pad").is_some())
        {
            return Err("MOSS-Image supports plain text-to-image, VAE image-to-image, masked inpaint, LoRAs and the refine/upscale post pass; layers, custom sigmas, padding and model options are unverified".into());
        }
    }
    // Skip Layer Guidance (MOSS only): comma-separated layer numbers; empty means the unchanged graph.
    if let Some(sl) = skip_layers {
        let s = sl
            .as_str()
            .ok_or("Invalid skipLayers: use a comma-separated layer list or an empty string")?;
        if diffusion.is_none_or(|d| d["clipType"] != "moss_image") {
            return Err("skipLayers is only supported on MOSS-Image".into());
        }
        let layer_count = crate::model_families::image_recipe("moss_image")
            .skip_layer_count
            .unwrap_or(0);
        if !s.is_empty()
            && !s.split(',').all(|p| {
                let p = p.trim();
                !p.is_empty()
                    && p.len() <= 3
                    && p.bytes().all(|b| b.is_ascii_digit())
                    && p.parse::<u64>()
                        .ok()
                        .is_some_and(|index| index < layer_count)
            })
        {
            return Err(format!("Invalid skipLayers: comma-separated layer indices below {layer_count}; empty disables Skip Layer Guidance"));
        }
    }
    // `h3Edit` (MiniMax H3 sigma shifts) marks the H3 image edit; it belongs exactly to the `minimax` text encoder.
    let h3 = object.get("h3Edit");
    // SDXL ReVision: a reference picture encoded by core CLIP-vision nodes and applied to the positive conditioning.
    let reference = object.get("imageReference");
    let native_reference = object.get("nativeImageReference");
    let h3_family = diffusion.is_some_and(|d| d["clipType"] == "minimax")
        // Families whose recipe replaces the encode nodes with a conditioning node (MiniMax H3
        // Image) have no h3Edit arm: the `minimax` clip type alone no longer implies the video still.
        && image_recipe_of(family.and_then(Value::as_str), diffusion).cond_node.is_none();
    // The Director-based still arm is an EXPLICIT, NAMED opt-in: `h3Edit.ref2img: true` (owner ruling
    // 2026-12-06). Stock DEAS picture-edit behaviour — `MiniMaxH3ReferenceToVideo`, canvas matched to the
    // input picture — stays the DEFAULT and compiles exactly as it always did. The switch buys the RefMod
    // lane (which only `MiniMaxH3Director` loads) AND a free canvas at the requested width/height, and it
    // is legal with NO `refmods` at all. The rows are the SAME rows as the video arm's `h3.refmods`, so the
    // SAME law answers them, in one home: `jobs_video::validate_refmods`. The Agent API door mirrors every
    // wall below (`agent_api::fill_plane::check_pairing_laws`) so a bot row answers with these words at the
    // door instead of as a failed job in the drain.
    if h3_family != h3.is_some()
        || h3.is_some_and(|h| {
            h.as_object().is_none_or(|o| {
                !o.keys().all(|k| {
                    ["shiftVideo", "shiftAudio", "audioVae", "refmods", "ref2img"].contains(&k.as_str())
                }) || !["shiftVideo", "shiftAudio"]
                    .iter()
                    .all(|k| {
                        h[*k]
                            .as_f64()
                            .is_some_and(|n| n.is_finite() && (0.01..=100.0).contains(&n))
                    })
                    // `ref2img` is a JSON boolean: a stray value would otherwise read silently as "not
                    // engaged", which is the shape law's job to refuse, not the compiler's to interpret.
                    || o.get("ref2img").is_some_and(|switch| !switch.is_boolean())
            })
        })
    {
        return Err(
            "Invalid h3Edit: {shiftVideo, shiftAudio} for the MiniMax H3 encoder, plus {ref2img, audioVae, refmods} for a Director still"
                .into(),
        );
    }
    let h3_ref2img = h3_ref2img_engaged(h3);
    // PR13 stage 1 — the H3 law: regions ride the image conditioning legs (KSampler/CFGGuider);
    // the H3 arms route conditioning through their own nodes, where a region mask is a plausible
    // SILENT NO-OP (the design §5(b) H3 trap — assert visible effect, never node presence).
    // Refused by name here, before any graph is built, so the H3 dispatch never sees a row with
    // regions; the door mirrors the pair in `check_pairing_laws` so the row never spends a cycle.
    if regions.is_some() && h3.is_some() {
        return Err(
            "Invalid regions: the MiniMax H3 arms route conditioning through their own nodes, where a region mask is a silent no-op; regions ride the image families only"
                .into(),
        );
    }
    let h3_refmods = h3.and_then(|h| h.get("refmods").filter(|rows| rows.is_array()));
    // Shape first: a `refmods` that is not an array would read as no rows at all. Then the SWITCH law: rows
    // ask for the Director and only `ref2img: true` engages it. Then the pairing: `audioVae` is the
    // Director's component, so it travels with the SWITCH rather than with the rows (the arm is legal with
    // no rows and still loads the guide), and a still that never engages the arm has no audio VAE to load.
    // Refusing beats dropping, in every direction.
    if h3.is_some_and(|h| h.get("refmods").is_some_and(|rows| !rows.is_array())) {
        return Err(H3_REF2IMG_ROWS_SHAPE_LAW.into());
    }
    if h3.is_some_and(|h| h.get("refmods").is_some()) && !h3_ref2img {
        return Err(H3_REF2IMG_ROWS_LAW.into());
    }
    if h3_ref2img != h3.is_some_and(|h| h.get("audioVae").is_some()) {
        return Err(if h3_ref2img {
            H3_REF2IMG_AUDIO_LAW
        } else {
            H3_REF2IMG_AUDIO_ORPHAN_LAW
        }
        .into());
    }
    if h3_ref2img {
        if !h3
            .and_then(|h| h.get("audioVae"))
            .and_then(Value::as_str)
            .is_some_and(comfy_model_name)
        {
            return Err(H3_REF2IMG_AUDIO_LAW.into());
        }
        if let Some(rows) = h3_refmods {
            crate::jobs_video::validate_refmods(rows)?;
        }
        // `denoise` is not a choice on this path: the Director's scheduler is built at denoise 1
        // (`jobs_video::h3_schedule`), so the door and the studio WRITE that value and name the law that
        // wrote it, instead of refusing a row the engine can serve. Nothing on the path reads the row's
        // value, so a request for a partial denoise cannot smuggle a second strength in.
        //
        // What genuinely has no leg here stays refused rather than silently dropped: the Director
        // encodes the references of this still itself (no second reference mechanism beside its own
        // timeline) and a still composed this way has no masked-edit form. `inputResize` belongs to
        // that list too: the plain still arm applies it with an ImageScale node, but the Director
        // arm composes no such node - the timeline's own `input_scaling` scales the source into the
        // row's canvas - so an `inputResize` here would validate, ride the queue and be silently
        // ignored, the exact class this arm refuses by name. Post-processing is NOT in that list -
        // the latent upscale and the face refiner ride the Director's prepared latent exactly as the
        // video arm rides them (`h3_refmod_still` below).
        if ["inputMask", "imageReference", "inputResize"]
            .iter()
            .any(|k| object.contains_key(*k))
        {
            return Err(
                "Invalid h3Edit.ref2img: the Director encodes this still's own references and has no masked-edit form; inputMask, imageReference and inputResize are not composed on the path (the Director's own input_scaling places the picture on the row's canvas)"
                    .into(),
            );
        }
    }
    // The H3 Dial Rack rides the still arm too: the ARRAY `dials` wire word — the
    // ladder OBJECT shape never reaches compile (the Agent door lifts it as the
    // ladder tier, and the stock UI's ladder rides its own block). The family
    // wall, the cap and the row grammar keep their ONE homes in `jobs_video`
    // (`validate_still_dials`); the still correction is the clip clock — a still
    // has no clip for a `time` curve to sample against. The rack rides the
    // Director arm only: a still that does not engage it refuses by name rather
    // than dropping the rows silently. MOSS-Image and Krea 2 have no arm to engage:
    // the rack sits on their own model chain, after the LoRAs, in every image mode.
    let dials = object.get("dials");
    if dials.is_some()
        && !h3_ref2img
        && !crate::model_families::image_dials(crate::jobs_video::still_dial_family(i))
    {
        return Err(
            "Invalid dials: the Dial Rack rides MiniMax H3 video rows or the h3Edit.ref2img Director still arm, and the MOSS-Image and Krea 2 image families; this still intent engages none of them"
                .into(),
        );
    }
    crate::jobs_video::validate_still_dials(i)?;
    if h3.is_some()
        && (image.is_none() || object.contains_key("sigmas") || object.contains_key("refine"))
    {
        return Err(
            "MiniMax H3 edits an inputImage; custom sigmas and the refine pass are not supported"
                .into(),
        );
    }
    let face_refine = object.get("faceRefine");
    if let Some(f) = face_refine {
        if h3.is_none()
            || [
                object.get("family"),
                diffusion.and_then(|d| d.get("family")),
            ]
            .into_iter()
            .flatten()
            .any(|f| f != "minimax-h3")
        {
            return Err("faceRefine on images needs a MiniMax H3 edit".into());
        }
        crate::jobs_face_refine::validate(f)?;
    }
    // `rtxPost`: the NVIDIA RTX refine/upscale stage on an image row — the same
    // `DaSiWa_RTX_UpscalerRefiner` node the video arm reaches through `videoPost.rtx`, spliced
    // after the decode. Owner ruling 2026-12-13: legal for ALL image families; it consumes
    // IMAGE and returns IMAGE, so it sits downstream of every conditioning leg and cannot
    // touch it. The stage law is the video arm's own (`validate_rtx`, one home, the refusal
    // word names the key the caller sent); the NVIDIA vendor truth is gated at the agent door
    // (`jobs_video_post::validate_rtx_hardware_still`), where the installed plan is readable,
    // before any card is spent.
    // The leg law (R1, owner-approved, one home `jobs_video_post::rtx_post_leg_refusal`): a row
    // carrying a leg whose output canvas the stage cannot yet measure — `refine`,
    // `inputResize`, `inpaintCrop`, `latentUpscale` with a reshaping scale — refuses by name;
    // a plain t2i/i2i row keeps `rtxPost`. The RESULT canvas law runs AFTER the field/integer
    // laws below (R7): the source extent is the row's own validated width/height pair, because
    // the canvas-reshaping legs are refused by name by then. Posture, honestly stated (R8): the
    // stage operates on the DECODED image and is never re-encoded; the node's `Scale` path
    // multiplies the canvas and aligns each edge to 8 (the node's own `divisible_by`), so the
    // RESULT canvas obeys the stock canvas law on its own terms — NOT the same posture as the
    // latent-upscale law, which bounds a latent canvas before any decode.
    let rtx_post = object.get("rtxPost");
    if let Some(rtx_post) = rtx_post {
        crate::jobs_video_post::validate_rtx(rtx_post, "rtxPost")?;
        if let Some(refusal) = crate::jobs_video_post::rtx_post_leg_refusal(object) {
            return Err(refusal);
        }
    }
    // `latentUpscale` (H3 edits only): DaSiWaH3TiledUpscale after the sampler, the same settings as H3 video.
    // The node rejects masked source latents, so a mask (and with it Inpaint only masked) is refused here.
    let latent_upscale = object.get("latentUpscale");
    if latent_upscale.is_some() {
        if h3.is_none() || mask.is_some() || i["family"] != "minimax-h3" {
            return Err("latentUpscale on images needs an unmasked MiniMax H3 edit".into());
        }
        crate::jobs_video::validate_latent_upscale(i, "minimax-h3")?;
    }
    // Workbench Options: model patches and tiled VAE; absent or empty compiles the plain graph.
    let options = object.get("options");
    let wildcard = object.get("wildcard");
    if let Some(rules) = wildcard {
        crate::wildcard::validate(rules)?;
    }
    // `wildcardSeed`: the seed Studio used to expand imported wildcard lists and inline {a|b} choices into the
    // submitted prompts. It is not a graph input; it keeps the recorded prompt reproducible next to its text.
    let wildcard_seed = object.get("wildcardSeed");
    if wildcard_seed.is_some()
        && !wildcard_seed.is_some_and(|v| v.as_u64().is_some_and(|s| s <= u32::MAX as u64))
    {
        return Err("Invalid wildcardSeed: expected a 32-bit expansion seed".into());
    }
    if options.is_some_and(|o| !valid_options(o)) {
        return Err("Invalid options".into());
    }
    lying_sigma::validate(object.get("lyingSigma"))?;
    // `sigmas` is a model-fixed schedule (steps + 1 values, descending to 0): ManualSigmas → SamplerCustomAdvanced replaces KSampler.
    let sigmas = object.get("sigmas");
    if sigmas.is_some_and(|s| !valid_sigmas(s, i["steps"].as_f64())) {
        return Err(
            "Invalid sigmas: expected steps + 1 finite values, strictly descending, ending at 0"
                .into(),
        );
    }
    let upscale = object.get("upscaleModel");
    if upscale.is_some_and(|u| resize.is_none() || !u.as_str().is_some_and(comfy_model_name)) {
        return Err("Invalid upscaleModel: a listed upscale model with inputResize".into());
    }
    // `refine` is a second pass after the first decode (SwarmUI refiner/upscale).
    let refine = object.get("refine");
    if refine.is_some_and(|r| !valid_refine(r, sigmas.is_some())) {
        return Err("Invalid refine: aligned size, denoise in (0, 1], optional listed upscale model, sigmas exactly with the first pass, tiled {tileWidth, tileHeight, overlap} aligned to 8 with overlap below the tile".into());
    }
    // `multiPass` samples the finished first generation again in latent space, before `refine`.
    let multi_pass = object.get("multiPass");
    if multi_pass.is_some_and(|m| !crate::jobs_multi_pass::valid(m, sigmas.is_some())) {
        return Err(crate::jobs_multi_pass::LAW.into());
    }
    // Options → Output: DaSiWa saver format/compression (used only when that saver is present).
    let format = object.get("imageFormat");
    let compression = object.get("imageCompression");
    if format.is_some_and(|f| !f.as_str().is_some_and(|f| ["png", "webp"].contains(&f)))
        || compression.is_some_and(|c| !c.as_u64().is_some_and(|c| c <= 100))
    {
        return Err("Invalid imageFormat (png|webp) or imageCompression (0..=100)".into());
    }
    // Options → Preview only: results stay in ComfyUI's temp folder instead of the output folder.
    let preview = object.get("previewOnly");
    if preview.is_some_and(|v| *v != json!(true)) {
        return Err("Invalid previewOnly: expected true".into());
    }
    if object.len()
        != fields.len()
            + usize::from(preview.is_some())
            + usize::from(upscale.is_some())
            + usize::from(refine.is_some())
            + usize::from(multi_pass.is_some())
            + usize::from(face_refine.is_some())
            + usize::from(format.is_some())
            + usize::from(compression.is_some())
            + usize::from(options.is_some())
            + usize::from(wildcard.is_some())
            + usize::from(wildcard_seed.is_some())
            + usize::from(loras.is_some())
            + 2 * usize::from(image.is_some())
            + usize::from(diffusion.is_some())
            + usize::from(h3.is_some())
            + usize::from(dials.is_some())
            + usize::from(reference.is_some())
            + usize::from(native_reference.is_some())
            + usize::from(resize.is_some())
            + usize::from(object.contains_key("lyingSigma"))
            + usize::from(object.contains_key("animaLoraRemap"))
            + usize::from(sigmas.is_some())
            + usize::from(mask.is_some())
            + usize::from(blur.is_some())
            + usize::from(crop.is_some())
            + usize::from(layers.is_some())
            + usize::from(family.is_some())
            + usize::from(latent_upscale.is_some())
            + usize::from(rtx_post.is_some())
            + usize::from(skip_layers.is_some())
            + usize::from(regions.is_some())
        || fields.iter().any(|key| !object.contains_key(*key))
    {
        return Err("Missing or unknown diagnostic intent fields".into());
    }
    if i["recipeId"] != "checkpoint-text-to-image-diagnostic" || i["version"].as_f64() != Some(1.0)
    {
        return Err("Unsupported diagnostic recipe or version".into());
    }
    for field in ["positivePrompt", "negativePrompt"] {
        if !i[field]
            .as_str()
            .is_some_and(|s| s.encode_utf16().count() <= 16384 && !s.contains('\0'))
        {
            return Err(format!(
                "Invalid {field}: maximum 16384 UTF-16 units, no NUL"
            ));
        }
    }
    if !i["checkpoint"].as_str().is_some_and(comfy_model_name) {
        return Err("Unsafe checkpoint identifier".into());
    }
    if is_gguf(i["checkpoint"].as_str().unwrap()) && diffusion.is_none() {
        return Err("MODEL_FORMAT_UNSUPPORTED: GGUF requires a diffusion recipe with separate text encoder and VAE, not a self-contained checkpoint".into());
    }
    if diffusion.is_some_and(|d| is_gguf(d["vae"].as_str().unwrap_or_default())) {
        return Err("MODEL_FORMAT_UNSUPPORTED: GGUF VAE is unsupported".into());
    }
    if let Some(image) = image {
        if !image.as_str().is_some_and(model_name) {
            return Err("Unsafe input image identifier".into());
        }
        if !i["denoise"]
            .as_f64()
            .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
        {
            return Err("Invalid denoise: expected 0..=1".into());
        }
    }
    let loras = loras.map(Vec::as_slice).unwrap_or_default();
    if loras.len() > MAX_RUN_LORAS
        || loras.iter().any(|l| {
            l.as_object().is_none_or(|o| o.len() != 2)
                || !l["name"].as_str().is_some_and(comfy_model_name)
                || !l["strength"]
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && (-10.0..=10.0).contains(&n))
        })
    {
        return Err(format!(
            "Invalid loras: at most {MAX_RUN_LORAS} of {{name, strength in [-10, 10]}}"
        ));
    }
    for lora in loras {
        validate_lora_format(lora["name"].as_str().unwrap())?;
    }
    // LoRA on a quantized base needs execution proof per pipeline; not advertised yet.
    if !loras.is_empty() && is_gguf(i["checkpoint"].as_str().unwrap()) {
        return Err("MODEL_FORMAT_UNSUPPORTED: LoRA on a GGUF base is not proven".into());
    }
    if reference.is_some_and(|r| {
        diffusion.is_some()
            || r.as_object().is_none_or(|o| o.len() != 2)
            || !r["visionModel"].as_str().is_some_and(comfy_model_name)
            || !r["images"].as_array().is_some_and(|v| {
                !v.is_empty()
                    && v.len() <= 4
                    && v.iter().all(|e| {
                        e.as_object().is_some_and(|o| o.len() == 2)
                            && e["image"].as_str().is_some_and(model_name)
                            && e["strength"]
                                .as_f64()
                                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
                    })
            })
    }) {
        return Err(
            "Invalid imageReference: supply {visionModel, images: [{image, strength in [0, 1]}] x 1..4} on a checkpoint (SDXL) family; split-loader families use their native image paths (input image, video references)"
                .into(),
        );
    }
    if native_reference.is_some_and(|r| {
        reference.is_some()
            || !matches!(
                (
                    r["method"].as_str(),
                    diffusion.and_then(|d| d["clipType"].as_str())
                ),
                (Some("qwen-image-2.1"), Some("qwen_image"))
                    | (Some("krea-2"), Some("krea2"))
                    | (Some("moss-image"), Some("moss_image"))
                    | (Some("minimax-h3"), Some("minimax"))
            )
            // MD-12: the bag additionally admits `resolution` (integer 0..4096, the core node's
            // own min/max) on qwen-image-2.1 rows - the knob's home is the TextEncodeQwenImage21
            // node, so no other method's bag may carry it.
            || !r.as_object().is_some_and(|o| {
                o.len() == 2
                    || (o.len() == 3
                        && o.contains_key("resolution")
                        && r["method"] == "qwen-image-2.1"
                        && r["resolution"].as_u64().is_some_and(|n| n <= 4096))
            })
            || !r["images"].as_array().is_some_and(|v| {
                // H3: 9 core reference slots, the edited picture always takes <Picture 1>.
                // Qwen 2.1: the core TextEncodeQwenImage21 autogrow names image_1..image_16.
                !v.is_empty()
                    && v.len()
                        <= match r["method"].as_str() {
                            Some("minimax-h3") => 8,
                            Some("qwen-image-2.1") => 16,
                            _ => 4,
                        }
                    && v.iter().all(|e| e.as_str().is_some_and(model_name))
            })
            || (r["method"] == "qwen-image-2.1"
                && [&canvas_w, &canvas_h]
                    .iter()
                    .any(|n| n.as_u64().is_none_or(|n| n % 32 != 0)))
    }) {
        return Err("Invalid nativeImageReference: ordered 1..4 safe image names (1..16 for qwen-image-2.1, 1..8 for minimax-h3), method matching qwen-image-2.1/qwen_image, krea-2/krea2, moss-image/moss_image or minimax-h3/minimax; Qwen dimensions aligned to 32; optional integer resolution 0..4096 only on qwen-image-2.1 rows".into());
    }
    // Beside a crop, width and height only name the source picture; the model works on the crop's target.
    let edge_step = if crop.is_some() { 1.0 } else { 8.0 };
    for (field, min, max, integer, alignment) in [
        ("seed", 0.0, 9_007_199_254_740_991.0, true, 1.0),
        ("width", 8.0, 8192.0, true, edge_step),
        ("height", 8.0, 8192.0, true, edge_step),
        ("steps", 1.0, 150.0, true, 1.0),
        ("cfg", 0.0, 30.0, false, 1.0),
    ] {
        if !i[field].as_f64().is_some_and(|n| {
            n.is_finite() && n >= min && n <= max && (!integer || n % alignment == 0.0)
        }) {
            return Err(format!("Invalid diagnostic {field}"));
        }
    }
    if i["width"].as_f64().unwrap() * i["height"].as_f64().unwrap() > 16_777_216.0 {
        return Err("Diagnostic pixel limit exceeded".into());
    }
    // The rtxPost canvas law (R7: AFTER the field/integer laws above — a malformed
    // width/height answers with its own field sentence, not a canvas one). The source
    // extent is the row's own validated pair; the canvas-reshaping legs are already
    // refused by name (R1). One shared sentence with the door mirror
    // (`jobs_video_post::rtx_post_canvas_law`).
    if let Some(rtx_post) = object.get("rtxPost") {
        let scale = rtx_post["upscale"]["scale"].as_f64().unwrap_or(1.0);
        crate::jobs_video_post::rtx_post_canvas_law(
            i["width"].as_u64().unwrap_or(0),
            i["height"].as_u64().unwrap_or(0),
            scale,
        )?;
    }
    if let Some(r) = resize {
        let aligned = |v: &Value, min: f64| {
            v.as_f64()
                .is_some_and(|n| n.is_finite() && n >= min && n <= 8192.0 && n % 8.0 == 0.0)
        };
        if image.is_none()
            || r.as_object().is_none_or(|o| {
                !(3..=4).contains(&o.len())
                    || o.keys()
                        .any(|k| !["width", "height", "crop", "pad"].contains(&k.as_str()))
            })
            || !aligned(&r["width"], 8.0)
            || !aligned(&r["height"], 8.0)
            || !r["crop"]
                .as_str()
                .is_some_and(|c| ["disabled", "center"].contains(&c))
        {
            return Err("Invalid inputResize: requires image, aligned dimensions and crop".into());
        }
        let pad = r.get("pad");
        if pad.is_some_and(|p| {
            p.as_object().is_none_or(|o| o.len() != 4)
                || !["left", "right", "top", "bottom"]
                    .iter()
                    .all(|k| aligned(&p[*k], 0.0))
        }) {
            return Err("Invalid inputResize padding".into());
        }
        let padding = |key: &str| pad.map_or(0.0, |p| p[key].as_f64().unwrap());
        if r["width"].as_f64().unwrap() + padding("left") + padding("right")
            != i["width"].as_f64().unwrap()
            || r["height"].as_f64().unwrap() + padding("top") + padding("bottom")
                != i["height"].as_f64().unwrap()
        {
            return Err("inputResize plus padding must match output dimensions".into());
        }
    }
    // Any sampler/scheduler the backend lists is allowed; preparation checks them against object_info.
    if !["sampler", "scheduler"]
        .iter()
        .all(|f| i[*f].as_str().is_some_and(safe_choice))
    {
        return Err("Unsafe sampler or scheduler".into());
    }
    if !i["outputPrefix"].as_str().is_some_and(|prefix| {
        safe_output_prefix(prefix)
            && ((refine.is_none() && face_refine.is_none() && multi_pass.is_none())
                || safe_output_prefix(&format!("{prefix}_original")))
    }) {
        return Err("Unsafe output prefix".into());
    }
    let gguf = is_gguf(i["checkpoint"].as_str().unwrap());
    // Video-only families (HyperFlow Flash GGUFs) have no image recipe; fail closed instead of
    // silently compiling them on the plain checkpoint graph.
    for declared in [
        object.get("family").and_then(Value::as_str),
        diffusion
            .and_then(|d| d.get("family"))
            .and_then(Value::as_str),
    ]
    .into_iter()
    .flatten()
    {
        if crate::model_families::video_only(declared) {
            return Err(format!("Family {declared} is video-only; no image recipe"));
        }
    }
    // The family declares latent/negative/sampling patch; unknown architectures keep the plain graph.
    let recipe = image_recipe_of(object.get("family").and_then(Value::as_str), diffusion);
    // PR13 stage 2 leg A red-team — the invoke arm's tiled wall, the temporal wall's sibling,
    // and BEFORE it on purpose (the door answers the same order): style:"invoke" regional
    // masking is FULL-FRAME (the ported mechanism masks the image token grid as one picture),
    // while refine.tiled slices the frame into overlapping latent tiles — every tile forward
    // would receive the full-image mask resized into tile-local tokens, whole-layout
    // corruption. Today anima (the leg-A invoke family) IS temporal-latent, so the temporal
    // wall below would shadow this one — true, but not the law the row's own style choice
    // violated; the invoke sentence answers first.
    let invoke_regions = regions.is_some_and(|rows| {
        rows.as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.get("style").and_then(Value::as_str) == Some("invoke"))
        })
    });
    if invoke_regions && refine.is_some_and(|r| r.get("tiled").is_some()) {
        return Err(
            "Invalid regions: style \"invoke\" regional masking is full-frame - refine.tiled slices the frame"
                .into(),
        );
    }
    if recipe.temporal_latent && refine.is_some_and(|r| r.get("tiled").is_some()) {
        return Err(
            "Invalid refine.tiled: tiled diffusion does not support temporal latent families"
                .into(),
        );
    }
    // The family half of the canvas law (PLAN D-15): the generic numeric table already
    // aligned every edge to one latent cell, but the family plugin names the grid THAT
    // model's latents sit on. Without this arm an anima (16-grid) 24x24 row compiles and
    // the model pads/rounds it internally — the failure class DEAS names instead of
    // shipping. Unnamed family, unknown family or a family declaring no grid: the generic
    // 8-cell law stays the whole law (no invented constraint).
    let named_family = family.and_then(Value::as_str).or_else(|| {
        diffusion
            .and_then(|d| d.get("family"))
            .and_then(Value::as_str)
    });
    // PR13 stage 2 leg B — the invoke-style wall, widened: style:"invoke" regions compile
    // to the DaSiWa pack's per-family invoke node (anima -> DaSiWaRegionalAnimaPrompting,
    // krea-2 -> DaSiWaRegionalKrea2Prompting, sdxl -> DaSiWaRegionalSdxlPrompting), each
    // porting InvokeAI's boolean cross-attention mask onto its own DiT. The three ported
    // families are admitted; every other family refuses. The mechanism is family-specific,
    // so the wall keys off the row's OWN family id — the explicit `family` or the
    // `diffusion.family` seat; the clipType fallback cannot prove a family (`stable_diffusion`
    // is shared with sd15 and friends), so a row that names no family refuses too, with
    // the law named.
    if invoke_regions && !matches!(named_family, Some("anima") | Some("krea-2") | Some("sdxl")) {
        return Err(format!(
            "Invalid regions: style \"invoke\" is admitted on the anima, krea-2 and sdxl families only (each family compiles to its own ported InvokeAI cross-attention node); this row names {}",
            named_family.unwrap_or("no family")
        ));
    }
    // PR13 stage 2 leg A red-team — the invoke arm's aspect wall (the door's twin): the ported
    // token grid derives from the mask's aspect, and the refine clone rebuilds the mask at the
    // refine canvas's OWN token count — a refine whose width/height aspect differs from the row
    // canvas can pick the TRANSPOSED factor pair and misalign every region silently. Row facts
    // only: the mask's OWN aspect wall is client-side (the companion script's geometry wall —
    // the mask ledger stores placements, byte counts and hashes, never pixel resolutions, so
    // the door cannot stat mask bytes cheaply), and the node's aspect fallback stays documented
    // best-effort for standalone use.
    if invoke_regions {
        if let Some(block) = refine {
            if let (Some(rw), Some(rh)) = (
                block.get("width").and_then(Value::as_u64),
                block.get("height").and_then(Value::as_u64),
            ) {
                if let (Some(cw), Some(ch)) = (i["width"].as_u64(), i["height"].as_u64()) {
                    if rw * ch != cw * rh {
                        return Err(format!(
                            "Invalid regions: style \"invoke\" needs the refine pass to keep the row canvas aspect - this row's canvas is {cw}x{ch} and its refine names {rw}x{rh}"
                        ));
                    }
                }
            }
        }
    }
    let grid = crate::model_families::canvas_grid(named_family);
    if grid > LATENT_GRID {
        let family_word = named_family.unwrap_or("this family");
        for (field, edge) in canvas_fields(i) {
            if let Some(problem) =
                edge.and_then(|edge| family_grid_refusal(field, edge, grid, family_word))
            {
                return Err(problem);
            }
        }
    }
    let mut graph = json!({
        "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":i["checkpoint"]}},
        "2":{"class_type":"CLIPTextEncode","inputs":{"text":i["positivePrompt"],"clip":["1",1]}},
        "3":{"class_type":"CLIPTextEncode","inputs":{"text":i["negativePrompt"],"clip":["1",1]}},
        "4":{"class_type":recipe.latent.unwrap_or("EmptyLatentImage"),"inputs":{"width":canvas_w,"height":canvas_h,"batch_size":1}},
        "5":{"class_type":"KSampler","inputs":{"model":["1",0],"positive":["2",0],"negative":["3",0],"latent_image":["4",0],"seed":i["seed"],"steps":i["steps"],"cfg":i["cfg"],"sampler_name":i["sampler"],"scheduler":i["scheduler"],"denoise":1}},
        "6":{"class_type":"VAEDecode","inputs":{"samples":["5",0],"vae":["1",2]}},
        "7":{"class_type":"SaveImage","inputs":{"images":["6",0],"filename_prefix":i["outputPrefix"]}}
    });
    // Mage-Flow encodes prompt, negative and latent in one node (outputs positive/negative/latent).
    if let Some(enc) = recipe.encode_node {
        graph["2"] = json!({"class_type":enc,"inputs":{"clip":["1",1],"prompt":i["positivePrompt"],"negative_prompt":i["negativePrompt"],"width":canvas_w,"height":canvas_h,"batch_size":1}});
        if let Some(object) = graph.as_object_mut() {
            object.remove("3");
            object.remove("4");
        }
        graph["5"]["inputs"]["negative"] = json!(["2", 1]);
        graph["5"]["inputs"]["latent_image"] = json!(["2", 2]);
    }
    // MiniMax H3 Image: one conditioning node carries prompt + canvas and emits the image latent
    // beside the positive (outputs positive/latent); node 4 is dropped and the negative stays the
    // family-declared ConditioningZeroOut (node 3, `negative: "zero"`).
    if let Some((node, latent_out)) = recipe.cond_node {
        graph["2"] = json!({"class_type":node,"inputs":{"clip":["1",1],"prompt":i["positivePrompt"],"width":canvas_w,"height":canvas_h}});
        if let Some(object) = graph.as_object_mut() {
            object.remove("4");
        }
        graph["5"]["inputs"]["latent_image"] = json!(["2", latent_out]);
    }
    let latent = graph["5"]["inputs"]["latent_image"].clone();
    let (mut model, mut clip, mut vae) = (json!(["1", 0]), json!(["1", 1]), json!(["1", 2]));
    if let Some(rules) = wildcard {
        let mut inputs = rules.clone();
        inputs["selection_state"] = json!(rules["selection_state"].to_string());
        inputs["positive_input"] = i["positivePrompt"].clone();
        inputs["negative_input"] = i["negativePrompt"].clone();
        graph["WP"] = json!({"class_type":crate::wildcard::NODE,"inputs":inputs});
        if recipe.encode_node.is_none() && recipe.cond_node.is_none() {
            graph["2"]["inputs"]["text"] = json!(["WP", 0]);
        }
        if !recipe.zero_negative && recipe.encode_node.is_none() && recipe.cond_node.is_none() {
            graph["3"]["inputs"]["text"] = json!(["WP", 1]);
        }
    }
    if let Some(d) = diffusion {
        graph["1"] = if gguf {
            json!({"class_type":"UnetLoaderGGUF","inputs":{"unet_name":i["checkpoint"]}})
        } else {
            json!({"class_type":"UNETLoader","inputs":{"unet_name":i["checkpoint"],"weight_dtype":"default"}})
        };
        graph["C"] = match d.get("textEncoder2") {
            Some(second) => dual_clip_loader(
                &d["textEncoder"],
                second,
                d["clipType"].as_str().unwrap_or_default(),
            ),
            None => clip_loader(&d["textEncoder"], &d["clipType"]),
        };
        graph["V"] = json!({"class_type":"VAELoader","inputs":{"vae_name":d["vae"]}});
        (clip, vae) = (json!(["C", 0]), json!(["V", 0]));
    }
    // Chain LoraLoaders after the loaders; the last one feeds the sampler and both encoders.
    let lora_loader = if anima_lora_remap {
        ANIMA_LORA_NODE
    } else {
        "LoraLoader"
    };
    for (n, lora) in loras.iter().enumerate() {
        let id = format!("L{}", n + 1);
        graph[&id] = json!({"class_type":lora_loader,"inputs":{"model":model,"clip":clip,"lora_name":lora["name"],"strength_model":lora["strength"],"strength_clip":lora["strength"]}});
        (model, clip) = (json!([id, 0]), json!([id, 1]));
    }
    // MOSS-Image and Krea 2: the Dial Rack takes the model after the last LoRA, as on H3 video. The
    // H3 Director still places its own rack (`h3_refmod_still`).
    if h3.is_none() {
        if let Some(rack) = crate::jobs_video::still_dial_rack(i) {
            graph["DR"] = json!({"class_type":"MAIDialRack","inputs":{"model":model,"rack":rack}});
            model = json!(["DR", 0]);
        }
    }
    let o = options.cloned().unwrap_or_default();
    // Patches chain after the LoRAs; compile last so it sees every other patch.
    let mut patch = |id: &str, node: &str, mut inputs: Value| {
        inputs["model"] = model.clone();
        graph[id] = json!({"class_type":node,"inputs":inputs});
        model = json!([id, 0]);
    };
    if let Some(a) = o["attention"].as_str() {
        patch("A", "ModelAttentionBackend", json!({"attention":a}));
    }
    if let Some(s) = o["sage"].as_str() {
        patch("K", "PathchSageAttentionKJ", json!({"sage_attention":s}));
    }
    if let Some(c) = o.get("cache") {
        // start/end are the nodes' own defaults.
        patch(
            "E",
            c["node"].as_str().unwrap(),
            json!({"reuse_threshold":c["threshold"],"start_percent":0.15,"end_percent":0.95,"verbose":false}),
        );
    }
    if let Some(b) = o["compile"].as_str() {
        patch("T", "TorchCompileModel", json!({"backend":b}));
    }
    // Family-declared sampling patch chains after every model patch, so it sees the final model.
    if let Some((node, shift)) = recipe.patch {
        graph["M"] = json!({"class_type":node,"inputs":{"model":model.clone(),"shift":shift}});
        model = json!(["M", 0]);
    }
    // MOSS Skip Layer Guidance: core Simple SLG patches only the uncond branch (the ComfyUI form of uncond_skip_layers);
    // chained after the sampling patch so the sigma-based thresholds share the same shift (official MOSS ComfyUI README).
    // The id must stay clear of the i2i resize chain's "S" (ImageScale): a shared key let the
    // resize overwrite the SLG entry and leave the sampler's model link on an IMAGE node.
    if let Some(s) = i["skipLayers"].as_str().filter(|s| !s.is_empty()) {
        graph["SLG"] = json!({"class_type":"SkipLayerGuidanceDiTSimple","inputs":{"model":model,"double_layers":"","single_layers":s,"start_percent":0.0,"end_percent":1.0}});
        model = json!(["SLG", 0]);
    }
    graph["2"]["inputs"]["clip"] = clip.clone();
    if recipe.cond_node.is_some() {
        // The conditioning node anchors reference latents through the VAE (optional input, wired
        // per the official Comfy-Org H3-Image templates even for text-to-image).
        graph["2"]["inputs"]["vae"] = vae.clone();
        // MD-10 edit slice A: the family's native reference pictures ride the node's autogrow
        // inputs - image_1 is the picture to edit, the rest are <Picture n> references under the
        // node's own prompt labelling. The video H3 edit graph (h3_edit) keeps its own lanes.
        if let Some(images) = i["nativeImageReference"]["images"].as_array() {
            for (n, image) in images.iter().enumerate() {
                let id = format!("RI{n}");
                graph[&id] = json!({"class_type":"LoadImage","inputs":{"image":image}});
                let key = format!("image_{}", n + 1);
                graph["2"]["inputs"][&key] = json!([id, 0]);
            }
        }
    }
    if recipe.encode_node.is_none() {
        if recipe.zero_negative {
            graph["3"] =
                json!({"class_type":"ConditioningZeroOut","inputs":{"conditioning":["2",0]}});
        } else {
            graph["3"]["inputs"]["clip"] = clip;
        }
    }
    graph["5"]["inputs"]["model"] = model;
    graph["6"]["inputs"]["vae"] = vae.clone();
    if let Some(s) = sigmas {
        let schedule = json!({"class_type":"ManualSigmas","inputs":{"sigmas":sigma_text(s)}});
        graph["N"] = json!({"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}});
        graph["G"] = json!({"class_type":"CFGGuider","inputs":{"model":graph["5"]["inputs"]["model"],"positive":["2",0],"negative":["3",0],"cfg":i["cfg"]}});
        graph["Q"] = json!({"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}});
        graph["Z"] = schedule;
        graph["5"] = json!({"class_type":"SamplerCustomAdvanced","inputs":{"noise":["N",0],"guider":["G",0],"sampler":["Q",0],"sigmas":["Z",0],"latent_image":latent.clone()}});
    } else if let Some(node) = recipe.sigma_node {
        // Family-declared scheduler (Flux2Scheduler): it derives the sigmas from steps and canvas.
        graph["N"] = json!({"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}});
        graph["G"] = json!({"class_type":"CFGGuider","inputs":{"model":graph["5"]["inputs"]["model"],"positive":["2",0],"negative":["3",0],"cfg":i["cfg"]}});
        graph["Q"] = json!({"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}});
        let steps = i["steps"].as_f64().unwrap() as u64;
        let denoise = i["denoise"].as_f64().unwrap_or(1.0);
        let total = if image.is_some() && denoise > 0.0 && denoise < 1.0 {
            (steps as f64 / denoise).floor() as u64
        } else {
            steps
        };
        if total > 10000 {
            return Err(
                "Derived scheduler steps exceed 10000; increase denoise or reduce steps".into(),
            );
        }
        let (sw, sh) = if let Some(c) = crop {
            (c["targetWidth"].clone(), c["targetHeight"].clone())
        } else if let Some(r) = resize {
            (r["width"].clone(), r["height"].clone())
        } else {
            (i["width"].clone(), i["height"].clone())
        };
        graph["Z"] = json!({"class_type":node,"inputs":{"steps":total,"width":sw,"height":sh}});
        graph["5"] = json!({"class_type":"SamplerCustomAdvanced","inputs":{"noise":["N",0],"guider":["G",0],"sampler":["Q",0],"sigmas":["Z",0],"latent_image":latent.clone()}});
        if image.is_some() && denoise < 1.0 {
            graph["ZD"] = json!({"class_type":"SplitSigmas","inputs":{"sigmas":["Z",0],"step":if denoise == 0.0 { steps } else { total-steps }}});
            graph["5"]["inputs"]["sigmas"] = json!(["ZD", 1]);
        }
    }
    if let Some(image) = image {
        graph["8"] = json!({"class_type":"LoadImage","inputs":{"image":image}});
        // Layers are pasted in source pixels, so they come before any resize and stay under an inpaint composite.
        // shortcut: pasted opaque (alpha ignored); feed LoadImage's inverted mask when cut-outs matter.
        let mut base = json!(["8", 0]);
        for (n, layer) in layers
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let (load, scale, paste) = (format!("I{n}"), format!("R{n}"), format!("B{n}"));
            graph[&load] = json!({"class_type":"LoadImage","inputs":{"image":layer["image"]}});
            graph[&scale] = json!({"class_type":"ImageScale","inputs":{"image":[load,0],"upscale_method":"lanczos","width":layer["width"],"height":layer["height"],"crop":"disabled"}});
            graph[&paste] = json!({"class_type":"ImageCompositeMasked","inputs":{"destination":base,"source":[scale,0],"x":layer["x"],"y":layer["y"],"resize_source":false}});
            base = json!([paste, 0]);
        }
        graph["9"] = json!({"class_type":"VAEEncode","inputs":{"pixels":base,"vae":vae}});
        if let Some(r) = resize {
            let mut scaled = base.clone();
            if let Some(u) = upscale {
                graph["UL"] = json!({"class_type":"UpscaleModelLoader","inputs":{"model_name":u}});
                graph["UM"] = json!({"class_type":"ImageUpscaleWithModel","inputs":{"upscale_model":["UL",0],"image":base}});
                scaled = json!(["UM", 0]);
            }
            graph["S"] = json!({"class_type":"ImageScale","inputs":{"image":scaled,"upscale_method":"lanczos","width":r["width"],"height":r["height"],"crop":r["crop"]}});
            if let Some(p) = r.get("pad") {
                graph["P"] = json!({"class_type":"ImagePadForOutpaint","inputs":{"image":["S",0],"left":p["left"],"right":p["right"],"top":p["top"],"bottom":p["bottom"],"feathering":0}});
            }
            graph["9"]["inputs"]["pixels"] =
                json!([if r.get("pad").is_some() { "P" } else { "S" }, 0]);
        }
        graph["5"]["inputs"]["latent_image"] = json!(["9", 0]);
        if let Some(m) = mask {
            // Only the painted area is resampled, then composited onto the untouched source pixels.
            graph["W"] = json!({"class_type":"LoadImageMask","inputs":{"image":m,"channel":"red"}});
            let mut mask_link = json!(["W", 0]);
            if blur.and_then(Value::as_u64).unwrap_or(0) > 0 {
                graph["MI"] = json!({"class_type":"MaskToImage","inputs":{"mask":mask_link}});
                graph["MB"] = json!({"class_type":"ImageBlur","inputs":{"image":["MI",0],"blur_radius":i["maskBlur"],"sigma":1}});
                graph["BM"] =
                    json!({"class_type":"ImageToMask","inputs":{"image":["MB",0],"channel":"red"}});
                mask_link = json!(["BM", 0]);
            }
            let mut noise_mask = mask_link.clone();
            let mut decoded = json!(["6", 0]);
            if let Some(c) = crop {
                graph["IC"] = json!({"class_type":"ImageCrop","inputs":{"image":base,"x":c["x"],"y":c["y"],"width":c["width"],"height":c["height"]}});
                graph["IS"] = json!({"class_type":"ImageScale","inputs":{"image":["IC",0],"upscale_method":"lanczos","width":c["targetWidth"],"height":c["targetHeight"],"crop":"disabled"}});
                graph["9"]["inputs"]["pixels"] = json!(["IS", 0]);
                graph["MC"] = json!({"class_type":"CropMask","inputs":{"mask":mask_link,"x":c["x"],"y":c["y"],"width":c["width"],"height":c["height"]}});
                graph["CI"] = json!({"class_type":"MaskToImage","inputs":{"mask":["MC",0]}});
                graph["MS"] = json!({"class_type":"ImageScale","inputs":{"image":["CI",0],"upscale_method":"bilinear","width":c["targetWidth"],"height":c["targetHeight"],"crop":"disabled"}});
                graph["NM"] =
                    json!({"class_type":"ImageToMask","inputs":{"image":["MS",0],"channel":"red"}});
                graph["IR"] = json!({"class_type":"ImageScale","inputs":{"image":["6",0],"upscale_method":"lanczos","width":c["width"],"height":c["height"],"crop":"disabled"}});
                noise_mask = json!(["NM", 0]);
                mask_link = json!(["MC", 0]);
                decoded = json!(["IR", 0]);
            }
            graph["X"] = json!({"class_type":"SetLatentNoiseMask","inputs":{"samples":["9",0],"mask":noise_mask}});
            graph["Y"] = json!({"class_type":"ImageCompositeMasked","inputs":{"destination":base,"source":decoded,"x":crop.map_or(json!(0),|c|c["x"].clone()),"y":crop.map_or(json!(0),|c|c["y"].clone()),"resize_source":false,"mask":mask_link}});
            graph["5"]["inputs"]["latent_image"] = json!(["X", 0]);
            graph["7"]["inputs"]["images"] = json!(["Y", 0]);
        }
        if sigmas.is_none() {
            graph["5"]["inputs"]["denoise"] = i["denoise"].clone();
        }
        graph.as_object_mut().unwrap().remove("4");
    }
    if let Some(r) = reference {
        // Core ReVision chain: each reference picture's CLIP-vision feature blended into the positive
        // conditioning at its `strength` (unCLIPConditioning, the core SDXL ReVision consumer); every
        // positive link follows the last blend.
        graph["CV"] =
            json!({"class_type":"CLIPVisionLoader","inputs":{"clip_name":r["visionModel"]}});
        let mut cond = json!(["2", 0]);
        for (i, e) in r["images"].as_array().unwrap().iter().enumerate() {
            let (ri, ce, uc) = (format!("RI{i}"), format!("CE{i}"), format!("UC{i}"));
            graph[&ri] = json!({"class_type":"LoadImage","inputs":{"image":e["image"]}});
            graph[&ce] = json!({"class_type":"CLIPVisionEncode","inputs":{"clip_vision":["CV",0],"image":[&ri,0]}});
            // noise_augmentation is the stock integer 0 for BYTE parity: a JS number
            // cannot carry 0.0 distinctly from 0 (JSON.stringify(0.0) === "0"), so the
            // mirror emits the int and this compiler must too — the node's FLOAT seat
            // coerces it (ComfyUI validate_inputs). The f64 form would diverge the two
            // graphs' serializations (the parity harness pins the walk).
            graph[&uc] = json!({"class_type":"unCLIPConditioning","inputs":{"conditioning":cond,"clip_vision_output":[&ce,0],"strength":e["strength"],"noise_augmentation":0}});
            cond = json!([&uc, 0]);
        }
        for node in graph.as_object_mut().unwrap().values_mut() {
            if node["inputs"].get("positive") == Some(&json!(["2", 0])) {
                node["inputs"]["positive"] = cond.clone();
            }
        }
    }
    // PR13 stage 1 — REGIONAL PROMPTING, THE ADDITIVE LAW (red-team blocker fix):
    // the stock Set nodes COPY every entry, OVERWRITE the area/mask/strength keys and
    // PRESERVE list length (node_helpers.conditioning_set_values WITHOUT append=True),
    // so a SERIAL chain would leave ONE entry per row — the last region wins per
    // locator kind and the base entry is transformed in place (pixels outside the
    // surviving mask then accumulate zero weight, and the sampler's positive
    // prediction there floors to zero: samplers.py _calc_cond_batch out_counts).
    // This arm therefore builds the ADDITIVE shape the documented law names: the
    // BASE entry (the row's current positive anchor) stays UNTOUCHED, every region
    // gets its OWN CLIPTextEncode (the same clip source the base encode uses) into
    // its OWN Set node, and ConditioningCombine — list CONCATENATION (nodes.py
    // `conditioning_1 + conditioning_2`) — joins them folding left. The sampler then
    // weighs every entry per pixel: at strength s a region blends with the base as
    // (base·1 + region·s)/(1+s) — 50/50 at s=1 — and where no region covers, base
    // only. That law is TRUE only for the additive shape.
    //
    // THE ORIGIN LAW (orchestrator ruling, encode + pin test): the arm runs AFTER
    // the ReVision walk and BEFORE the refine clone, which is what keeps every
    // existing walk honest:
    //   1. the ReVision walk (:1636) already ran — it saw the untouched ["2",0]
    //      positive links and left the row's anchor where its own chain put it; the
    //      base entry here IS that anchor: node "2"'s output on every row that
    //      carries no ReVision blend, the unCLIP head where `imageReference` did —
    //      the regions then blend onto the reference blend instead of orphaning
    //      either leg (refusing beats dropping, in every direction);
    //   2. the refine clone (:1669) inherits the combined head — `RG` (and `R5`,
    //      the clone of node "5") keep sampling the regions, so the second pass
    //      applies them like the first;
    //   3. the nativeImageReference walk (:1735, AFTER this arm) still sees the
    //      base entry's own ["2",0] CONDITIONING input — this arm's re-home walk
    //      touches `positive` links ONLY — and re-homes it to ["QI",0], so a
    //      native-reference row keeps its QI anchor AND gets the regions (the
    //      pinned ORIGIN LAW test). The region encodes carry the row's clip chain
    //      directly and the QI walk never touches them.
    // Regions never touch negativePrompt, the zero-negative family or the H3 arms:
    // an H3 row is refused by name in the validation section, before any graph is
    // built. Node ids live in an unused namespace — `RG` alone is the refine
    // clone's; `RX0..RX7` (region encodes), `RY0..RY7` (combines), `RG0..RG7`
    // (set nodes), `RM0..RM7` (mask loaders) and `RB0..RB7`/`RW0..RW7` (a rectangle drawn
    // as a mask on a temporal family) collide with nothing the graph
    // emits (numbers 1-9; A/B/C/E/G/I/K/M/N/P/Q/S/T/U/V/W/X/Y/Z; L1..L1024;
    // I0-3/R0-3/B0-3; CE/UC/RI{n}; UL/UM/IC/IS/MC/CI/MS/NM/ZD/B7/R5/R6/RE/RT/
    // RG/RZ/QI/QR/WP; the video-post SV/PM/PU/LP/RVS/PF family; the video arm's
    // RC/CP/CR/GU/SEP/CAT ids; refine/lying-sigma ids).
    if let Some(entries) = regions.and_then(Value::as_array) {
        // The order-stable sequence (DEAS-defined semantics — no Invoke precedent): entries apply
        // in ascending `order`, stable on ties in row order. `sort_by_key` is stable, and the row
        // index is the tie-break key, so the sequence is deterministic in both compilers.
        let mut ordered: Vec<(usize, &Value)> = entries.iter().enumerate().collect();
        ordered.sort_by_key(|(index, entry)| {
            (
                entry.get("order").and_then(Value::as_u64).unwrap_or(0),
                *index,
            )
        });
        // The anchor the conditioning legs left: the CFGGuider on a sigma-schedule row, the
        // KSampler otherwise — both still carry the row's positive link at this point.
        let anchor = if sigmas.is_some() || recipe.sigma_node.is_some() {
            graph["G"]["inputs"]["positive"].clone()
        } else {
            graph["5"]["inputs"]["positive"].clone()
        };
        // The region encodes follow the SAME clip source the base encode uses: node "2"'s
        // clip input IS the row's final text-encoder chain (the checkpoint seat's CLIP
        // output, the split-loader/LoRA chain, or the encode-node family's own seat) —
        // the wildcard leg re-homes node "2"'s TEXT only, never its clip.
        let clip = graph["2"]["inputs"]["clip"].clone();
        // PR13 stage 2 leg A — the arm is ONE mechanism per row: when any entry names
        // style "invoke" (the mixed row already refused in validation), the pack node
        // replaces the ConditioningSet* chain entirely.
        let invoke = entries
            .iter()
            .any(|entry| entry.get("style").and_then(Value::as_str) == Some("invoke"));
        if invoke {
            // THE INVOKE ARM (leg B): the row's regions compile to the DaSiWa pack's
            // per-family invoke node (anima → DaSiWaRegionalAnimaPrompting, krea-2 →
            // DaSiWaRegionalKrea2Prompting, sdxl → DaSiWaRegionalSdxlPrompting) — each the
            // ported InvokeAI boolean cross-attn mask for its own DiT. The wall above has
            // already guaranteed the family is one of the three and the invoke input surface
            // is identical across the three nodes, so ONLY the class_type branches (the TS
            // mirror branches identically; the differential test pins the byte-parity). The
            // node merges the base entry + every region entry into ONE
            // conditioning (the model's cond_cat path samples each entry as its own batch
            // row; the Invoke mechanism needs one concatenated context), patches the model
            // clone's even-block cross-attention, and emits (MODEL, CONDITIONING). The
            // re-home law is the stage-1 one, widened: every `positive` link still at the
            // anchor follows the node's CONDITIONING output, and every `model` link still
            // at the anchor follows the node's MODEL output — the refine clone (created
            // AFTER this arm) inherits the patched model and the merged head, so the second
            // pass samples them like the first. The walk runs BEFORE the node is inserted
            // (the node's own model input is the anchor link; walking first keeps it from
            // re-homing onto itself), and it touches `positive`/`model` links ONLY — the
            // nativeImageReference walk (AFTER this arm) still re-homes the base entry's
            // own ["2",0] conditioning input to ["QI",0], so a QI row keeps its anchor AND
            // its regions. Node id `RN0` is new and collides with nothing the graph emits
            // (the stage-1 namespaces RX/RY/RG/RM stay the stock arm's).
            let anchor_model = if sigmas.is_some() || recipe.sigma_node.is_some() {
                graph["G"]["inputs"]["model"].clone()
            } else {
                graph["5"]["inputs"]["model"].clone()
            };
            for node in graph.as_object_mut().unwrap().values_mut() {
                if node["inputs"].get("positive") == Some(&anchor) {
                    node["inputs"]["positive"] = json!(["RN0", 1]);
                }
                if node["inputs"].get("model") == Some(&anchor_model) {
                    node["inputs"]["model"] = json!(["RN0", 0]);
                }
            }
            let mut inputs = json!({"model": anchor_model, "conditioning": anchor});
            for (position, (_, entry)) in ordered.iter().enumerate() {
                // The region's own encode: its prompt text on the row's clip chain.
                let encode = format!("RX{position}");
                graph[&encode] = json!({"class_type":"CLIPTextEncode","inputs":{"text":entry["prompt"],"clip":clip.clone()}});
                // The region mask rides the inpaint mask law: red channel, `deas-masks/`
                // placement (the slot form resolved at the queue door, e16). The invoke
                // mechanism is mask-shaped: an area locator refused in validation.
                let load = format!("RM{position}");
                graph[&load] = json!({"class_type":"LoadImageMask","inputs":{"image":entry["mask"],"channel":"red"}});
                // The weight rides the row's OWN number representation (the same convention
                // the stock arm's strength rides): an absent weight is the stock integer 1.
                let slot = position + 1;
                inputs[format!("conditioning_{slot}")] = json!([encode, 0]);
                inputs[format!("mask_{slot}")] = json!([load, 0]);
                inputs[format!("strength_{slot}")] =
                    entry.get("weight").cloned().unwrap_or_else(|| json!(1));
            }
            // Leg B — the emitted node is the family's OWN port: the wall above has
            // already guaranteed the family is one of anima, krea-2 or sdxl, and the
            // invoke input surface is identical across the three nodes (model,
            // conditioning, conditioning_{n}/mask_{n}/strength_{n}); only class_type
            // branches. The TS mirror (compileRecipe's invoke arm) branches identically —
            // the differential test pins the byte-parity.
            let rn_class = match named_family {
                Some("krea-2") => "DaSiWaRegionalKrea2Prompting",
                Some("sdxl") => "DaSiWaRegionalSdxlPrompting",
                _ => "DaSiWaRegionalAnimaPrompting",
            };
            graph["RN0"] = json!({"class_type":rn_class,"inputs":inputs});
        } else {
            // The base entry stays UNTOUCHED: the fold starts from the anchor itself.
            let mut head = anchor.clone();
            for (position, (_, entry)) in ordered.iter().enumerate() {
                // The region's own encode: its prompt text on the row's clip chain.
                let encode = format!("RX{position}");
                graph[&encode] = json!({"class_type":"CLIPTextEncode","inputs":{"text":entry["prompt"],"clip":clip.clone()}});
                let id = format!("RG{position}");
                // The weight rides the row's OWN number representation (the cfg/strength convention):
                // an absent weight is the stock integer 1, and serde_json's Number equality is
                // representation-strict, so the default must match the TS mirror's `?? 1` byte for
                // byte (the differential test pins it). Byte-parity of the weight holds for the
                // default and for integer-valued weights; an explicit float rides the row's own
                // representation through both compilers (semantic parity only — 1.0 stays 1.0 in
                // the JSON the Rust compiler emits, while JS numbers render 1.0 as 1).
                let weight = entry.get("weight").cloned().unwrap_or_else(|| json!(1));
                if let Some(mask) = entry.get("mask").and_then(Value::as_str) {
                    // The region mask rides the inpaint mask law: red channel, `deas-masks/`
                    // placement (the slot form resolved at the queue door, e16).
                    let load = format!("RM{position}");
                    graph[&load] = json!({"class_type":"LoadImageMask","inputs":{"image":mask,"channel":"red"}});
                    graph[&id] = json!({"class_type":"ConditioningSetMask","inputs":{"conditioning":[&encode,0],"mask":[&load,0],"strength":weight,"set_cond_area":"default"}});
                } else if recipe.temporal_latent {
                    // The stock area node keeps four fractions, which a temporal family's 3-D latent
                    // cannot index (the sampler died with `tuple index out of range`); its video twin
                    // keeps six. A mask of the same box is no replacement: the model then draws the
                    // region's prompt over the whole canvas and the box only cuts a piece out of it.
                    let area = &entry["area"];
                    graph[&id] = json!({"class_type":"ConditioningSetAreaPercentageVideo","inputs":{"conditioning":[&encode,0],"width":area["width"],"height":area["height"],"temporal":1,"x":area["x"],"y":area["y"],"z":0,"strength":weight}});
                } else {
                    let area = &entry["area"];
                    graph[&id] = json!({"class_type":"ConditioningSetAreaPercentage","inputs":{"conditioning":[&encode,0],"width":area["width"],"height":area["height"],"x":area["x"],"y":area["y"],"strength":weight}});
                }
                // The join: list concatenation, folded left — combine(base, r0), then that with
                // r1, and so on. Every region is an ADDITIONAL entry beside the base.
                let join = format!("RY{position}");
                graph[&join] = json!({"class_type":"ConditioningCombine","inputs":{"conditioning_1":head,"conditioning_2":[&id,0]}});
                head = json!([&join, 0]);
            }
            // The ReVision-walk pattern: every `positive` link still at the anchor follows the
            // combined head. It applies for a single region too — one region is still a re-home.
            for node in graph.as_object_mut().unwrap().values_mut() {
                if node["inputs"].get("positive") == Some(&anchor) {
                    node["inputs"]["positive"] = head.clone();
                }
            }
        }
    }
    // The H3 arms add their passes to their own sampler.
    if let (Some(m), None) = (multi_pass, h3) {
        let last = crate::jobs_multi_pass::follow_ups(&mut graph, "5", m, &i["seed"]);
        crate::jobs_multi_pass::keep_original(
            &mut graph,
            &["6", "IR", "Y"],
            json!(["5", 0]),
            last,
            "samples",
            &i["outputPrefix"],
        );
        if refine.is_none() {
            image_gate(&mut graph);
        }
    }
    if let Some(r) = refine {
        let mut image = graph["7"]["inputs"]["images"].clone();
        image_baseline(&mut graph, i);
        if let Some(u) = r.get("upscaleModel") {
            graph["RL"] = json!({"class_type":"UpscaleModelLoader","inputs":{"model_name":u}});
            graph["RU"] = json!({"class_type":"ImageUpscaleWithModel","inputs":{"upscale_model":["RL",0],"image":image}});
            image = json!(["RU", 0]);
        }
        // The first pass always ends at width×height; a same-size lanczos pass would only resample.
        if r.get("upscaleModel").is_some() || r["width"] != i["width"] || r["height"] != i["height"]
        {
            graph["RS"] = json!({"class_type":"ImageScale","inputs":{"image":image,"upscale_method":"lanczos","width":r["width"],"height":r["height"],"crop":"disabled"}});
            image = json!(["RS", 0]);
        }
        graph["RE"] = json!({"class_type":"VAEEncode","inputs":{"pixels":image,"vae":vae}});
        // A guided first pass (custom sigmas, or a family scheduler such as Flux2Scheduler) has no `model`
        // or `denoise` input: its refine pass needs a guider and a schedule of its own.
        let guided = r.get("sigmas").is_some() || recipe.sigma_node.is_some();
        // Tiled: the refine sampler gets the model through the tiling patch (its own guider on the sigmas path); the first pass keeps the plain model.
        let mut guider = json!(["G", 0]);
        let mut model = if guided {
            graph["G"]["inputs"]["model"].clone()
        } else {
            graph["5"]["inputs"]["model"].clone()
        };
        if let Some(t) = r.get("tiled") {
            graph["RT"] = json!({"class_type":"DaSiWaTiledDiffusion","inputs":{"model":model,"tile_width":t["tileWidth"],"tile_height":t["tileHeight"],"overlap":t["overlap"]}});
            model = json!(["RT", 0]);
            if guided {
                graph["RG"] = graph["G"].clone();
                graph["RG"]["inputs"]["model"] = model.clone();
                guider = json!(["RG", 0]);
            }
        }
        if guided {
            let schedule = if let Some(s) = r.get("sigmas") {
                graph["RZ"] =
                    json!({"class_type":"ManualSigmas","inputs":{"sigmas":sigma_text(s)}});
                json!(["RZ", 0])
            } else {
                // The schedule tail KSampler's own `denoise` would take: `steps` of floor(steps / denoise),
                // for the refined size (the family scheduler derives its shift from the canvas).
                let steps = i["steps"].as_f64().unwrap_or(1.0) as u64;
                let denoise = r["denoise"].as_f64().unwrap_or(1.0);
                let total = (steps as f64 / denoise).floor() as u64;
                if total > 10000 {
                    return Err(
                        "Derived refine steps exceed 10000; increase its denoise or reduce steps"
                            .into(),
                    );
                }
                graph["RZ"] = json!({"class_type":recipe.sigma_node,"inputs":{"steps":total,"width":r["width"],"height":r["height"]}});
                graph["RZD"] = json!({"class_type":"SplitSigmas","inputs":{"sigmas":["RZ",0],"step":total - steps}});
                json!(["RZD", 1])
            };
            graph["R5"] = json!({"class_type":"SamplerCustomAdvanced","inputs":{"noise":["N",0],"guider":guider,"sampler":["Q",0],"sigmas":schedule,"latent_image":["RE",0]}});
        } else {
            graph["R5"] = graph["5"].clone();
            graph["R5"]["inputs"]["model"] = model;
            graph["R5"]["inputs"]["latent_image"] = json!(["RE", 0]);
            graph["R5"]["inputs"]["denoise"] = r["denoise"].clone();
        }
        graph["R6"] = json!({"class_type":"VAEDecode","inputs":{"samples":["R5",0],"vae":vae}});
        graph["PG"] = json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":["R6",0]}});
        graph["7"]["inputs"]["images"] = json!(["PG", 0]);
    }
    if let Some(h) = h3 {
        // The SWITCH decides the arm, never the presence of a bag: `ref2img: true` composes the Director
        // with or without RefMod rows, and a row that does not name it keeps the stock still arm.
        if h3_ref2img {
            h3_refmod_still(&mut graph, i, h)?;
        } else {
            h3_edit(&mut graph, i, h)?;
        }
    }
    if h3.is_none() {
        // The non-H3 image tail: `rtxPost` on any family and any image mode (owner ruling
        // 2026-12-13 — the stage law is family-wide). The H3 arms splice their own copy inside
        // `h3_edit`/`h3_refmod_still`, so this guard keeps the two from double-splicing. Every
        // post leg re-homes its images input on the way (inpaint `Y`, refine `PG`, upscaleModel),
        // so the chain lands on whatever link is current and composes with them in any order;
        // the chain emitter owns the node shape (one table, the video arm's).
        if let Some(rtx) = i.get("rtxPost") {
            let source = graph["7"]["inputs"]["images"].take();
            graph["7"]["inputs"]["images"] =
                crate::jobs_video_post::chain(&mut graph, source, &json!({"rtx": rtx}));
        }
    }
    if let Some(tile) = o.get("vaeTile") {
        // Spatial tiles; the temporal values are the node defaults (used by video VAEs only).
        let tiles = json!({"tile_size":tile,"overlap":64,"temporal_size":64,"temporal_overlap":8});
        for (id, node) in [
            ("6", "VAEDecodeTiled"),
            ("MO6", "VAEDecodeTiled"),
            ("U6", "VAEDecodeTiled"),
            ("9", "VAEEncodeTiled"),
            ("R6", "VAEDecodeTiled"),
            ("RE", "VAEEncodeTiled"),
        ] {
            if let Some(n) = graph.get_mut(id) {
                n["class_type"] = json!(node);
                n["inputs"]
                    .as_object_mut()
                    .unwrap()
                    .extend(tiles.as_object().unwrap().clone());
            }
        }
    }
    // H3 references are built inside `h3_edit` (MiniMaxH3ReferenceToVideo).
    if let Some(r) = native_reference.filter(|r| r["method"] != "minimax-h3") {
        let qwen = r["method"] == "qwen-image-2.1";
        let mut inputs = json!({"clip":graph["2"]["inputs"]["clip"],
            "prompt":graph["2"]["inputs"]["text"],"negative_prompt":graph["3"]["inputs"]["text"]});
        // MD-12: the resolution knob rides the intent when set - the node's native law then owns
        // geometry (every reference resized to about that area preserving its own aspect, the
        // latent follows the first reference). Unset keeps the 0.1.48 law verbatim: resolution 0
        // (each reference at its own size) and the QR scale pinning the first reference to the canvas.
        let qwen_res = if qwen {
            r["resolution"].as_u64().unwrap_or(0)
        } else {
            0
        };
        if qwen {
            inputs["vae"] = vae.clone();
            inputs["resolution"] = json!(qwen_res);
        }
        for (n, image) in r["images"].as_array().unwrap().iter().enumerate() {
            let id = format!("RI{n}");
            graph[&id] = json!({"class_type":"LoadImage","inputs":{"image":image}});
            inputs[format!("{}image_{}", if qwen { "images." } else { "" }, n + 1)] = json!([
                if qwen && n == 0 && qwen_res == 0 {
                    "QR"
                } else {
                    &id
                },
                0
            ]);
        }
        // The first Qwen reference fixes output geometry; remaining references use the node's native /32 rounding.
        if qwen && qwen_res == 0 {
            graph["QR"] = json!({"class_type":"ImageScale","inputs":{"image":["RI0",0],"upscale_method":"lanczos","width":canvas_w,"height":canvas_h,"crop":"center"}});
        }
        graph["QI"] = json!({"class_type":if qwen {"TextEncodeQwenImage21"} else {"DEAS_ImagePromptEncode"},"inputs":inputs});
        let g = graph.as_object_mut().unwrap();
        for id in ["2", "3"] {
            g.remove(id);
        }
        if qwen {
            g.remove("4");
        }
        for node in g.values_mut() {
            for value in node["inputs"].as_object_mut().unwrap().values_mut() {
                for (old, output) in [("2", 0), ("3", 1), ("4", 2)] {
                    if (old != "4" || qwen) && *value == json!([old, 0]) {
                        *value = json!(["QI", output]);
                    }
                }
            }
        }
    }
    lying_sigma::apply(&mut graph, object.get("lyingSigma"))?;
    Ok(graph)
}

/// The Original of a picture with stages after its generation. Multi-pass already kept the first pass's own.
fn image_baseline(graph: &mut Value, i: &Value) {
    if graph.get("B7").is_none() {
        graph["B7"] = graph["7"].clone();
        graph["B7"]["inputs"]["filename_prefix"] =
            json!(format!("{}_original", i["outputPrefix"].as_str().unwrap()));
    }
}

/// Saver 7 behind the lazy gate: the Original is written before any later stage starts.
fn image_gate(graph: &mut Value) {
    let image = graph["7"]["inputs"]["images"].take();
    graph["PG"] = json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":image}});
    graph["7"]["inputs"]["images"] = json!(["PG", 0]);
}

/// MiniMax H3 has no image latent: like the DaSiWa Director's "Image Inpaint" mode, the picture that would be
/// encoded becomes the first frame of a native 5-frame pass (prompt encoded by `MiniMaxH3ImageToVideo`, no negative),
/// sampled with the H3 sigma shift, and frame 0 of the decode replaces the image decode. Mask, crop, layers and
/// the composite stay as built, so only the painted area changes.
///
/// With references or a denoise below 1 it takes the still path instead: the picture is `<Picture 1>` of
/// `MiniMaxH3ReferenceToVideo` (user references follow), and its H3 VAE encode (with the inpaint noise mask)
/// joins the still audio latent (t=2, the core p-h3-image convention) as a 1-frame AV latent, so the intent
/// denoise applies.
fn h3_edit(graph: &mut Value, i: &Value, h: &Value) -> Result<(), String> {
    let pixels = graph["9"]["inputs"]["pixels"].clone();
    let c = &i["inpaintCrop"];
    let (w, hgt) = if c.is_object() {
        (c["targetWidth"].clone(), c["targetHeight"].clone())
    } else {
        (i["width"].clone(), i["height"].clone())
    };
    if [&w, &hgt]
        .iter()
        .any(|n| n.as_u64().is_none_or(|n| n % 32 != 0))
    {
        return Err("MiniMax H3 edits need a canvas on its 32 px grid".into());
    }
    let model = graph["5"]["inputs"]["model"].clone();
    let clip = graph["2"]["inputs"]["clip"].clone();
    let vae = graph["6"]["inputs"]["vae"].clone();
    let text = graph["2"]["inputs"]["text"].clone();
    let refs = i["nativeImageReference"]["images"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let denoise = i["denoise"].as_f64().unwrap_or(1.0);
    let still = !refs.is_empty() || denoise < 1.0;
    let g = graph.as_object_mut().unwrap();
    for id in if still {
        &["2", "3"][..]
    } else {
        &["2", "3", "9", "X"]
    } {
        g.remove(*id);
    }
    // The decode feeds every former consumer of node 6 (saver, crop rescale, composite) through frame 0.
    for node in g.values_mut() {
        for v in node["inputs"].as_object_mut().unwrap().values_mut() {
            if *v == json!(["6", 0]) {
                *v = json!(["F", 0]);
            }
        }
    }
    let (cond, latent) = if still {
        let mut inputs = json!({"clip":clip,"vae":vae,"prompt":text,"width":w,"height":hgt,"length":5,"ref_image_size":"match","ref_images.ref_image_0":pixels});
        for (n, image) in refs.iter().enumerate() {
            let id = format!("RI{n}");
            g.insert(
                id.clone(),
                json!({"class_type":"LoadImage","inputs":{"image":image}}),
            );
            inputs[format!("ref_images.ref_image_{}", n + 1)] = json!([id, 0]);
        }
        g.insert(
            "HR".into(),
            json!({"class_type":"MiniMaxH3ReferenceToVideo","inputs":inputs}),
        );
        g.insert(
            "AS".into(),
            json!({"class_type":"LTXVSeparateAVLatent","inputs":{"av_latent":["HR",1]}}),
        );
        g.insert("AC".into(), json!({"class_type":"LatentCut","inputs":{"samples":["AS",1],"dim":"x","index":0,"amount":2}}));
        let video = if g.contains_key("X") { "X" } else { "9" };
        g.insert("CA".into(), json!({"class_type":"LTXVConcatAVLatent","inputs":{"video_latent":[video,0],"audio_latent":["AC",0]}}));
        (json!(["HR", 0]), json!(["CA", 0]))
    } else {
        g.insert("HE".into(), json!({"class_type":"MiniMaxH3ImageToVideo","inputs":{"clip":clip,"vae":vae,"prompt":text,"width":w,"height":hgt,"length":5,"first_frame":pixels}}));
        (json!(["HE", 0]), json!(["HE", 1]))
    };
    g.insert("SS".into(), json!({"class_type":"MiniMaxH3SigmaShift","inputs":{"model":model,"shift_video":h["shiftVideo"],"shift_audio":h["shiftAudio"]}}));
    g.insert(
        "N".into(),
        json!({"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}}),
    );
    g.insert(
        "Q".into(),
        json!({"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}}),
    );
    g.insert("Z".into(), json!({"class_type":"BasicScheduler","inputs":{"model":["SS",0],"scheduler":i["scheduler"],"steps":i["steps"],"denoise":if still { json!(denoise) } else { json!(1.0) }}}));
    g.insert(
        "B".into(),
        json!({"class_type":"BasicGuider","inputs":{"model":["SS",0],"conditioning":cond.clone()}}),
    );
    g.insert("5".into(), json!({"class_type":"SamplerCustomAdvanced","inputs":{"noise":["N",0],"guider":["B",0],"sampler":["Q",0],"sigmas":["Z",0],"latent_image":latent}}));
    g.insert(
        "SEP".into(),
        json!({"class_type":"LTXVSeparateAVLatent","inputs":{"av_latent":["5",0]}}),
    );
    let sampled = match i.get("multiPass") {
        Some(m) => crate::jobs_multi_pass::follow_ups(graph, "5", m, &i["seed"]),
        None => json!(["5", 0]),
    };
    // The upscale leg. Hi-Res Regenerate replaces the tiled upscale exactly as the video arm does
    // (`jobs_video`), and it builds its refiner model chain into the graph, so it takes the graph
    // itself: the object borrow above ends here and the rest of this arm works on `graph`.
    if i.get("latentUpscale").is_some() {
        let upscale = if i["latentUpscale"].get("regenerate").is_some() {
            crate::jobs_video::h3_regenerate_node(graph, i, cond, sampled.clone())
        } else {
            crate::jobs_video::h3_upscale_node(i, cond, sampled.clone())
        };
        graph["U"] = upscale;
        // Face refinement keeps the base separator; its re-encode reuses the untouched audio latent.
        if i.get("faceRefine").is_none() {
            graph["SEP"]["inputs"]["av_latent"] = json!(["U", 0]);
        }
    }
    graph["6"]["inputs"]["samples"] = json!(["SEP", 0]);
    graph["F"] = json!({"class_type":"ImageFromBatch","inputs":{"image":["6",0],"batch_index":0,"length":1}});
    if i.get("multiPass").is_some() {
        // The face pass decodes its own picture from `U6`; without it the upscale already feeds `SEP`.
        let last = if i.get("latentUpscale").is_some() && i.get("faceRefine").is_none() {
            json!(["U", 0])
        } else {
            sampled
        };
        crate::jobs_multi_pass::keep_original(
            graph,
            &["SEP", "6", "F", "IR", "Y"],
            json!(["5", 0]),
            last,
            "av_latent",
            &i["outputPrefix"],
        );
    }
    if let Some(f) = i.get("faceRefine") {
        let images = graph["7"]["inputs"]["images"].clone();
        image_baseline(graph, i);
        let refined = crate::jobs_face_refine::insert(
            graph,
            images,
            None,
            json!(24),
            json!(["SS", 0]),
            f,
            (clip, vae.clone()),
            &[],
        );
        graph["FR"]["inputs"]["still_image"] = json!(true);
        let final_image = if i.get("latentUpscale").is_some() {
            graph["RE"] = json!({"class_type":"VAEEncode","inputs":{"pixels":refined,"vae":vae}});
            graph["RC"] = json!({"class_type":"LTXVConcatAVLatent","inputs":{"video_latent":["RE",0],"audio_latent":["SEP",1]}});
            graph["U"]["inputs"]["latent"] = json!(["RC", 0]);
            graph["USEP"] =
                json!({"class_type":"LTXVSeparateAVLatent","inputs":{"av_latent":["U",0]}});
            graph["U6"] = graph["6"].clone();
            graph["U6"]["inputs"]["samples"] = json!(["USEP", 0]);
            graph["UF"] = json!({"class_type":"ImageFromBatch","inputs":{"image":["U6",0],"batch_index":0,"length":1}});
            json!(["UF", 0])
        } else {
            refined
        };
        graph["PG"] = json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":final_image}});
        graph["7"]["inputs"]["images"] = json!(["PG", 0]);
    }
    if graph.get("B7").is_some() && graph.get("PG").is_none() {
        image_gate(graph);
    }
    if let Some(rtx) = i.get("rtxPost") {
        // The RTX stage is the video arm's `PR` node, fed the still's block under `rtx` so
        // `jobs_video_post::chain` owns the node shape (the Off/VSR upscale, the tier words,
        // chunkFrames) — no second table. It lands AFTER the decode/frame-0 extraction: the
        // Director's bag, the reference lanes and the sampler chain are upstream and stay
        // byte-identical. Where a baseline leaf already exists (`faceRefine` writes `B7` and
        // the gate), the leg goes between the final image and the gate, so the saver — and the
        // channel-facing output — is the RTX product and the `_original` leaf stays the
        // pre-post frame, exactly the precedent the refine pass sets.
        let gated = graph.get("PG").is_some();
        let source = if gated {
            graph["PG"]["inputs"]["image"].take()
        } else {
            graph["7"]["inputs"]["images"].take()
        };
        let processed = crate::jobs_video_post::chain(graph, source, &json!({"rtx": rtx}));
        if gated {
            graph["PG"]["inputs"]["image"] = processed;
        } else {
            graph["7"]["inputs"]["images"] = processed;
        }
    }
    Ok(())
}

/// The RefMod still. Refmod latents are loaded inside `MiniMaxH3Director`, and REF2VA is the only
/// Director mode that loads them, so an H3 image edit that carries refmods runs the Director at five
/// frames. That is the same latent the plain still arm hand-builds: five frames align to five frames
/// and their video latent is t=2, which is the `LatentCut amount:2` result the plain arm cuts to. The
/// picture being edited leads the Director's timeline and its references follow, laid out exactly as a
/// `ref2v` row lays them out; the Director's own decode pair (a plain decode, capture off) supplies
/// the frames, and frame 0 becomes the saved picture. The plain still arm above is untouched.
fn h3_refmod_still(graph: &mut Value, i: &Value, h: &Value) -> Result<(), String> {
    let (w, hgt) = (
        i["width"].as_u64().unwrap_or(0),
        i["height"].as_u64().unwrap_or(0),
    );
    if w % 32 != 0 || hgt % 32 != 0 {
        return Err("MiniMax H3 edits need a canvas on its 32 px grid".into());
    }
    let source = i["inputImage"].as_str().unwrap_or_default();
    if source.contains(" [output]") || source.ends_with(TEMP_SUFFIX) {
        return Err(
            "A RefMod still edits an uploaded picture: the Director's timeline names input-relative files"
                .into(),
        );
    }
    // The Director's item contract (as `h3()` lays it out for REF2VA): value is the input-relative
    // file, `order` is the sequence the prompt's <Picture N> follows, `slot` the reference lane slot.
    let mut items =
        vec![json!({"id":"src","type":"image","value":source,"slot":0,"order":0,"enabled":true})];
    for (n, image) in i["nativeImageReference"]["images"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        items.push(json!({"id":format!("ref{}", n + 1),"type":"image","value":image,"slot":n + 1,"order":n + 1,"enabled":true}));
    }
    let timeline = json!({
        "version": 1,
        "items": items,
        "prompt_blocks": [],
        "resolution": {"input_scaling": "Fill and crop"},
        "continuity": {"version": 3, "session": "deas", "capture": false, "output_mode": "full"},
        // The Director resolves the BARE library name inside `<models root>/refmods`, so the
        // row's name passes the one normalization home (`jobs_video::refmod_bundle_name`): a
        // row written as a file name reaches the same Director lane as one written bare.
        "refmods": h["refmods"].as_array().into_iter().flatten().map(|r| json!({"slot":r["slot"],"name":crate::jobs_video::refmod_bundle_name(r["name"].as_str().unwrap_or_default()),"enabled":true,"strength":r["strength"],"description":r.get("description").cloned().unwrap_or(json!(""))})).collect::<Vec<_>>(),
    });
    let model = graph["5"]["inputs"]["model"].clone();
    let clip = graph["2"]["inputs"]["clip"].clone();
    let vae = graph["6"]["inputs"]["vae"].clone();
    graph["AV"] = json!({"class_type":"VAELoader","inputs":{"vae_name":h["audioVae"]}});
    // The Dial Rack rides the still arm's model chain exactly where the video arm rides
    // it: between the model load and the Director (the rack steers the model the
    // Director loads its references onto). Active rows only — a still row cannot carry
    // a time curve (`jobs_video::validate_still_dials` refuses them; there is no clip
    // clock), so the emitted rows are `{dial, strength}` and the curve machinery never
    // fires. A row without active rack rows compiles byte-identical to before the leg.
    let model = if let Some(rack) = crate::jobs_video::still_dial_rack(i) {
        graph["DR"] = json!({"class_type":"MAIDialRack","inputs":{"model":model,"rack":rack}});
        json!(["DR", 0])
    } else {
        model
    };
    // The Director encodes its own references and the picture arrives as a timeline file, so the text
    // encoders, the source encode and the plain still chain all leave the graph.
    for id in ["2", "3", "6", "8", "9", "X", "IS", "Y"] {
        graph.as_object_mut().unwrap().remove(id);
    }
    graph["D"] = json!({"class_type":"MiniMaxH3Director","inputs":{"mode":"REF2VA","prompt":i["positivePrompt"],"width":w,"height":hgt,
        "duration":5.0 / 24.0,"ref_image_size":"match","timeline_data":timeline.to_string(),"builder_state":"","frame_rate":24,"ref2va_model":model}});
    graph["DG"] = json!({"class_type":"MiniMaxH3DirectorGuide","inputs":{"clip":clip,"vae":vae,"guide":["D",0],"audio_vae":["AV",0]}});
    // The Director supplies its own patched model at socket 5; the shift pair rides the row and the
    // scheduler pins denoise at 1, which is why the row's `denoise` is written rather than honoured.
    let sampling = crate::jobs_video::h3_schedule(
        graph,
        json!(["D", 5]),
        i["family"].as_str().unwrap_or_default(),
        i,
        &h["shiftVideo"],
        &h["shiftAudio"],
    );
    graph["N"] = json!({"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}});
    graph["Q"] = json!({"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}});
    graph["B"] =
        json!({"class_type":"BasicGuider","inputs":{"model":sampling,"conditioning":["DG",0]}});
    graph["5"] = json!({"class_type":"SamplerCustomAdvanced","inputs":{"noise":["N",0],"guider":["B",0],"sampler":["Q",0],"sigmas":["Z",0],"latent_image":["DG",1]}});
    let sampled = match i.get("multiPass") {
        Some(m) => crate::jobs_multi_pass::follow_ups(graph, "5", m, &i["seed"]),
        None => json!(["5", 0]),
    };
    graph["SP"] = json!({"class_type":"DaSiWaH3ContinuitySegmentPrepare","inputs":{"sampled":sampled,"context":["DG",2]}});
    graph["SD"] = json!({"class_type":"DaSiWaH3ContinuitySegmentDecode","inputs":{"latent":["SP",0],"vae":vae,"audio_vae":["AV",0],"context":["SP",1]}});
    // Frame 0 of that decode is the picture; every former consumer of the image decode follows it,
    // exactly as the plain still arm re-homes its own decode.
    for node in graph.as_object_mut().unwrap().values_mut() {
        for v in node["inputs"].as_object_mut().unwrap().values_mut() {
            if *v == json!(["6", 0]) {
                *v = json!(["F", 0]);
            }
        }
    }
    graph["F"] = json!({"class_type":"ImageFromBatch","inputs":{"image":["SD",0],"batch_index":0,"length":1}});
    if i.get("multiPass").is_some() {
        crate::jobs_multi_pass::keep_original(
            graph,
            &["SD", "F"],
            json!(["5", 0]),
            json!(["SP", 0]),
            "latent",
            &i["outputPrefix"],
        );
        // Not through Segment Prepare: its context would pull the last pass ahead of the Original.
        graph["MOSD"]["inputs"]["context"] = json!(["DG", 2]);
    }
    // Post-processing rides the Director as the video arm rides it (`jobs_video`): the upscale leg takes
    // the PREPARED latent and is handed the continuity context, the guide and the vae, and the Director's
    // own decode then decodes the upscaled latent. With a face refiner the order matters, so the refiner
    // reads the Director's own frame first (that unrefined frame is the baseline the gate reports), the
    // refined picture is re-encoded into the upscale's latent, and the upscaled latent gets its own
    // decode: pushing `U` through `SD` in that shape would close a cycle through the refiner.
    let refined = i.get("faceRefine").map(|f| {
        let images = graph["7"]["inputs"]["images"].clone();
        image_baseline(graph, i);
        let refined = crate::jobs_face_refine::insert(
            graph,
            images,
            None,
            json!(24),
            sampling.clone(),
            f,
            (clip.clone(), vae.clone()),
            &[],
        );
        graph["FR"]["inputs"]["still_image"] = json!(true);
        refined
    });
    if i.get("latentUpscale").is_some() {
        let latent = match &refined {
            Some(picture) => {
                // The refined picture re-enters the AV latent the upscale reads, keeping the Director's
                // own audio track beside it.
                graph["RS"] =
                    json!({"class_type":"LTXVSeparateAVLatent","inputs":{"av_latent":["SP",0]}});
                graph["RE"] = json!({"class_type":"VAEEncode","inputs":{"pixels":picture.clone(),"vae":vae.clone()}});
                graph["RC"] = json!({"class_type":"LTXVConcatAVLatent","inputs":{"video_latent":["RE",0],"audio_latent":["RS",1]}});
                json!(["RC", 0])
            }
            None => json!(["SP", 0]),
        };
        graph["U"] = if i["latentUpscale"].get("regenerate").is_some() {
            crate::jobs_video::h3_regenerate_node(graph, i, json!(["DG", 0]), latent)
        } else {
            crate::jobs_video::h3_upscale_node(i, json!(["DG", 0]), latent)
        };
        for (input, link) in [
            ("continuity_context", json!(["SP", 1])),
            ("director_guide", json!(["D", 0])),
            ("vae", vae.clone()),
        ] {
            graph["U"]["inputs"][input] = link;
        }
        match &refined {
            Some(_) => {
                graph["USEP"] =
                    json!({"class_type":"LTXVSeparateAVLatent","inputs":{"av_latent":["U",0]}});
                graph["U6"] = json!({"class_type":"VAEDecode","inputs":{"samples":["USEP",0],"vae":vae.clone()}});
                graph["UF"] = json!({"class_type":"ImageFromBatch","inputs":{"image":["U6",0],"batch_index":0,"length":1}});
                graph["PG"] = json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":["UF",0]}});
                graph["7"]["inputs"]["images"] = json!(["PG", 0]);
            }
            None => {
                graph["SD"]["inputs"]["latent"] = json!(["U", 0]);
            }
        }
    } else if let Some(picture) = refined {
        graph["PG"] = json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":picture}});
        graph["7"]["inputs"]["images"] = json!(["PG", 0]);
    }
    if graph.get("B7").is_some() && graph.get("PG").is_none() {
        image_gate(graph);
    }
    if let Some(rtx) = i.get("rtxPost") {
        // The same stage law as the plain still arm: the video arm's `PR` node through
        // `jobs_video_post::chain`, downstream of the Director's own decode (the reference
        // lanes, the timeline and the guide are upstream and stay byte-identical). Where the
        // face/refine passes wrote the gate, the leg goes between the final image and the
        // gate, so the saver is the RTX product and the `_original` leaf stays pre-post.
        let gated = graph.get("PG").is_some();
        let source = if gated {
            graph["PG"]["inputs"]["image"].take()
        } else {
            graph["7"]["inputs"]["images"].take()
        };
        let processed = crate::jobs_video_post::chain(graph, source, &json!({"rtx": rtx}));
        if gated {
            graph["PG"]["inputs"]["image"] = processed;
        } else {
            graph["7"]["inputs"]["images"] = processed;
        }
    }
    Ok(())
}

/// The image recipe an intent resolves to: the chain (intent `family` → `diffusion.family` →
/// `diffusion.clipType`) that decides `temporal_latent`, negative/sampling patches and the encode
/// node. Split out of the image validator so the Agent API door can answer the laws that read this
/// recipe (tiled refine on a temporal-latent family) at the QUEUE, where the caller can still fix
/// the row, instead of at PREPARE - after the cycle's VRAM handoff had already bought the card.
pub(crate) fn image_recipe_of(
    family: Option<&str>,
    diffusion: Option<&Value>,
) -> crate::model_families::ImageRecipe {
    family
        .and_then(crate::model_families::image_recipe_by_id)
        .or_else(|| {
            diffusion.and_then(|d| {
                d.get("family")
                    .and_then(Value::as_str)
                    .and_then(crate::model_families::image_recipe_by_id)
                    .or_else(|| {
                        d["clipType"]
                            .as_str()
                            .map(crate::model_families::image_recipe)
                    })
            })
        })
        .unwrap_or_default()
}

pub(crate) fn valid_refine(r: &Value, first_sigmas: bool) -> bool {
    let edge = |k: &str| {
        r[k].as_u64()
            .is_some_and(|n| (CANVAS_MIN..=MAX_CANVAS_EDGE).contains(&n) && n % 8 == 0)
    };
    r.as_object().is_some_and(|o| {
        o.keys().all(|k| {
            [
                "width",
                "height",
                "denoise",
                "upscaleModel",
                "sigmas",
                "tiled",
            ]
            .contains(&k.as_str())
        }) && o.contains_key("sigmas") == first_sigmas
    }) && edge("width")
        && r.get("tiled").is_none_or(|t| {
            let px = |k: &str| {
                t[k].as_u64()
                    .filter(|n| (CANVAS_MIN..=MAX_CANVAS_EDGE).contains(n) && n % 8 == 0)
            };
            t.as_object().is_some_and(|o| o.len() == 3)
                && px("tileWidth")
                    .zip(px("tileHeight"))
                    .zip(t["overlap"].as_u64())
                    .is_some_and(|((w, h), ov)| ov % 8 == 0 && ov < w.min(h))
        })
        && edge("height")
        && r["width"].as_u64().unwrap() * r["height"].as_u64().unwrap() <= 16_777_216
        && r["denoise"].as_f64().is_some_and(|d| d > 0.0 && d <= 1.0)
        && r.get("upscaleModel")
            .is_none_or(|u| u.as_str().is_some_and(comfy_model_name))
        && r.get("sigmas").is_none_or(|s| valid_sigmas(s, None))
}

/// `ManualSigmas` text. f64 Display matches JS number formatting, so both compilers emit the same string.
pub(crate) fn sigma_text(s: &Value) -> String {
    s.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `steps` = `None` checks only the schedule shape (2–151 values).
pub(crate) fn valid_sigmas(s: &Value, steps: Option<f64>) -> bool {
    let Some(list) = s.as_array() else {
        return false;
    };
    let values: Vec<f64> = list.iter().filter_map(Value::as_f64).collect();
    values.len() == list.len()
        && (2..=151).contains(&list.len())
        && steps.is_none_or(|n| n == list.len() as f64 - 1.0)
        && values
            .iter()
            .all(|v| v.is_finite() && (0.0..=1000.0).contains(v))
        && values.windows(2).all(|w| w[0] > w[1])
        && values.last() == Some(&0.0)
}

/// Output prefix folders/stem: bounded, ASCII, no traversal, no Windows device names.
pub(crate) fn safe_output_prefix(s: &str) -> bool {
    s.len() <= 512
        && s.rsplit_once('/')
            .is_none_or(|(folder, _)| folder.len() <= 255)
        && s.split('/').all(|p| {
            let stem = p.split('.').next().unwrap_or("").to_ascii_lowercase();
            !p.is_empty()
                && p.len() <= 180
                && p != "."
                && p != ".."
                && !p.ends_with('.')
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                && !matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
                && !(stem.len() == 4
                    && (stem.starts_with("com") || stem.starts_with("lpt"))
                    && stem.as_bytes()[3].is_ascii_digit())
        })
}

pub(crate) fn valid_options(o: &Value) -> bool {
    let Some(map) = o.as_object() else {
        return false;
    };
    let choice = |k: &str| o.get(k).is_none_or(|v| v.as_str().is_some_and(safe_option));
    map.keys().all(|k| {
        ["attention", "sage", "cache", "compile", "vaeTile", "speed"].contains(&k.as_str())
    }) && crate::overdrive::valid(o)
        && choice("attention")
        && choice("sage")
        && choice("compile")
        // Two attention patches would silently override each other.
        && !(map.contains_key("attention") && map.contains_key("sage"))
        && o.get("cache").is_none_or(|c| {
            c.as_object().is_some_and(|m| m.len() == 2)
                && c["node"]
                    .as_str()
                    .is_some_and(|n| ["EasyCache", "LazyCache"].contains(&n))
                && c["threshold"]
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && (0.0..=3.0).contains(&n))
        })
        && o.get("vaeTile").is_none_or(|v| {
            v.as_u64()
                .is_some_and(|n| (256..=4096).contains(&n) && n % 64 == 0)
        })
}

/// Image run whose results are a temporary preview (`previewOnly`), not files in the output folder.
pub(crate) fn preview_only(intent: &Value) -> bool {
    intent["previewOnly"] == json!(true)
}

/// A compiled graph whose image saver writes to ComfyUI's temp folder (`PreviewImage`, or the
/// DaSiWa saver with `save_output` off), so history lists its files as type `temp`.
pub(crate) fn graph_is_preview(graph: &Value) -> bool {
    ["7", "B7"].iter().any(|id| {
        graph.get(*id).is_some_and(|node| {
            node["class_type"] == "PreviewImage"
                || (node["class_type"] == "DaSiWa_MetadataImageSaver"
                    && node["inputs"]["save_output"] == json!(false))
        })
    })
}

/// Preview-only: the final image savers write to ComfyUI's temp folder. The DaSiWa saver keeps its
/// metadata and post-save output with `save_output` off; plain `SaveImage` becomes `PreviewImage`,
/// which has no output for the post-processing gate, so refine/face refine need the DaSiWa saver.
fn preview_saver(graph: &mut Value, intent: &Value) -> Result<(), String> {
    if !preview_only(intent) {
        return Ok(());
    }
    for id in ["7", "B7"] {
        let Some(node) = graph.get(id) else { continue };
        if node["class_type"] == "DaSiWa_MetadataImageSaver" {
            graph[id]["inputs"]["save_output"] = json!(false);
        } else if node["class_type"] == "SaveImage" {
            if ["refine", "faceRefine", "multiPass"]
                .iter()
                .any(|k| intent.get(*k).is_some())
            {
                return Err("Preview only with Refine, Refine faces or Multi-pass needs the DaSiWa image saver (Output package); update the backend packs or turn Preview only off".into());
            }
            graph[id] =
                json!({"class_type":"PreviewImage","inputs":{"images":node["inputs"]["images"]}});
        }
    }
    Ok(())
}

/// ComfyUI lists Preview-only files as type `temp`; DEAS reads them from the run's media root
/// (the temp folder) like any output, so the history entry is rewritten to type `output` first.
fn as_listed_outputs<'a>(entry: &'a Value, graph: &Value) -> std::borrow::Cow<'a, Value> {
    if !graph_is_preview(graph) {
        return std::borrow::Cow::Borrowed(entry);
    }
    let mut entry = entry.clone();
    if let Some(nodes) = entry["outputs"].as_object_mut() {
        for node in nodes.values_mut() {
            for image in node["images"].as_array_mut().into_iter().flatten() {
                if image["type"] == "temp" {
                    image["type"] = json!("output");
                }
            }
        }
    }
    std::borrow::Cow::Owned(entry)
}

/// Civitai links resources only by hash from an A1111 `parameters` chunk, which core
/// `SaveImage` cannot write; the DaSiWa saver (Output package) adds it beside `prompt`/`workflow`.
/// Core node that picks where Qwen Image 2.1 keeps its text/reference prefix cache.
pub(crate) const QWEN21_CACHE_NODE: &str = "QwenImage21Cache";

/// Switches an LTX 2.5 job to the streamed decode when the clip does not fit on the card
/// (`host_memory::ltx25_vram_bounded`). A backend without the saver keeps the normal decode.
fn stream_ltx25_on_small_cards(
    intent: &mut Value,
    graph: &mut Value,
    nodes: &Value,
    vram_total: Option<u64>,
) {
    let Some(message) = crate::host_memory::ltx25_vram_bounded(intent, vram_total) else {
        return;
    };
    let mut streamed = intent.clone();
    streamed["streamDecode"] = json!(true);
    let line = match compile(&streamed) {
        Ok(compiled)
            if nodes
                .as_array()
                .is_some_and(|n| n.contains(&compiled["7"]["class_type"])) =>
        {
            *intent = streamed;
            *graph = compiled;
            message
        }
        Ok(_) => "WARN: GPU_MEMORY: this LTX 2.5 clip may not fit on the graphics card when it is decoded, and the backend lacks the streaming saver yet; restart the backend once to install it".into(),
        Err(error) => format!("GPU_MEMORY: the streamed LTX 2.5 decode was refused by compile ({error}); the normal decode stays"),
    };
    crate::logs::push(crate::logs::Source::Deas, &line);
}

/// Keep Qwen Image 2.1 off Core's automatic prefix cache (issue #119).
///
/// Since ComfyUI 0.48.x the default (`auto`) cache goes through dynamic-VRAM writable weights and
/// silently corrupts pictures above about 1 MP on some 16 GB cards (Comfy-Org/ComfyUI#18469, open);
/// an explicit device takes the older path, which the reports there call clean. Either device recomputes
/// the prefix when it does not fit. A 2K reference needs about 16 GB, so a smaller card (`small_card`)
/// keeps it in RAM: 120 s instead of 183 s on 16 GB. The result is bit-identical where `auto` works
/// (measured, docs/VERIFICATION.md). Remove once upstream is fixed.
fn qwen21_cache(graph: &mut Value, nodes: &Value, intent: &Value, small_card: bool) {
    // `qwen_image` is the encoder type of the two Qwen Image 2.1 families only.
    if intent["diffusion"]["clipType"] != "qwen_image"
        || !nodes
            .as_array()
            .is_some_and(|n| n.contains(&json!(QWEN21_CACHE_NODE)))
        || !matches!(
            graph["1"]["class_type"].as_str(),
            Some("UNETLoader" | "UnetLoaderGGUF")
        )
    {
        return;
    }
    let Some(graph) = graph.as_object_mut() else {
        return;
    };
    let loader = json!(["1", 0]);
    for node in graph.values_mut() {
        if let Some(inputs) = node["inputs"].as_object_mut() {
            for value in inputs.values_mut().filter(|value| **value == loader) {
                *value = json!(["QC", 0]);
            }
        }
    }
    graph.insert(
        "QC".into(),
        json!({"class_type":QWEN21_CACHE_NODE,"inputs":{"model":loader,"device":if small_card {"cpu"} else {"gpu"},"dtype":"default"}}),
    );
}

fn civitai_saver(graph: &mut Value, nodes: &Value, intent: &Value) {
    let has = |n: &str| nodes.as_array().is_some_and(|a| a.iter().any(|v| v == n));
    if !(has("DaSiWa_MetadataImageSaver") && has("DaSiWa_MetadataConfig")) {
        return;
    }
    graph["M"] = json!({"class_type":"DaSiWa_MetadataConfig","inputs":{"save_workflow":true,"model_hash":"","node_positive":["2",0],"node_negative":["3",0],"node_model":["1",0],"node_latent":["5",0]}});
    if let Some((id, h3)) = ["HE", "HR"]
        .into_iter()
        .find_map(|id| graph.get(id).map(|n| (id, n.clone())))
    {
        // The H3 edit removed both text encoders; the prompt is encoded by the I2V/reference node, and there is no negative.
        let prompt = h3["inputs"]["prompt"].clone();
        graph["M"]["inputs"]["node_positive"] = json!([id, 0]);
        graph["M"]["inputs"]["text_positive"] = prompt;
        graph["M"]["inputs"]
            .as_object_mut()
            .unwrap()
            .remove("node_negative");
    }
    if graph.get("D").is_some() && graph.get("DG").is_some() {
        // The RefMod still removed both text encoders too: the Director carries this run's prompt and
        // its guide's first socket is the conditioning. There is no negative, as in the plain still.
        graph["M"]["inputs"]["node_positive"] = json!(["DG", 0]);
        graph["M"]["inputs"]["text_positive"] = graph["D"]["inputs"]["prompt"].clone();
        graph["M"]["inputs"]
            .as_object_mut()
            .unwrap()
            .remove("node_negative");
    }
    if let Some(qwen) = graph.get("QI") {
        let (positive, negative) = (
            qwen["inputs"]["prompt"].clone(),
            qwen["inputs"]["negative_prompt"].clone(),
        );
        graph["M"]["inputs"]["node_positive"] = json!(["QI", 0]);
        graph["M"]["inputs"]["node_negative"] = json!(["QI", 1]);
        graph["M"]["inputs"]["text_positive"] = positive;
        graph["M"]["inputs"]["text_negative"] = negative;
    }
    if graph.get("WP").is_some() {
        // Graph tracing cannot resolve random text; use this execution's actual strings.
        graph["M"]["inputs"]["text_positive"] = json!(["WP", 0]);
        graph["M"]["inputs"]["text_negative"] = json!(["WP", 1]);
    }
    // compression 44 = PNG level 4 (the saver maps 0–100 onto PNG levels / WebP quality).
    let format = intent.get("imageFormat").cloned().unwrap_or(json!("png"));
    let compression = intent.get("imageCompression").cloned().unwrap_or(json!(44));
    for id in ["7", "B7"] {
        if graph.get(id).is_some() {
            graph[id] = json!({"class_type":"DaSiWa_MetadataImageSaver","inputs":{"images":graph[id]["inputs"]["images"],"filename_prefix":graph[id]["inputs"]["filename_prefix"],"file_format":format,"compression":compression,"save_output":true,"metadata_config":["M",0]}});
        }
    }
}

/// Model ID as listed by either a Linux or Windows ComfyUI backend.
pub(crate) fn comfy_model_name(s: &str) -> bool {
    // ComfyUI folder_paths lists native separators; validate both but forward the exact ID.
    model_name(&s.replace('\\', "/"))
}

/// Portable input identifier: traversal, backslashes, host paths and URLs are forbidden.
pub(crate) fn model_name(s: &str) -> bool {
    s.len() <= 255
        && s.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment.trim() == segment
                && !segment
                    .chars()
                    .any(|c| c.is_control() || "\\:%".contains(c))
        })
}

/// Prerequisite membership: Windows model trees show `Folder\file` while ComfyUI combos list
/// `Folder/file`; compare separators-normalized (the loaders accept both, per `comfy_model_name`).
fn listed(available: &[serde_json::Value], field: &str, name: &str) -> bool {
    (field == "images" && name.starts_with("deas-inputs/"))
        || available.iter().any(|v| {
            v.as_str()
                .is_some_and(|a| a.replace('\\', "/") == name.replace('\\', "/"))
        })
}

const MASK_FOLDER: &str = "deas-masks";

/// ComfyUI's annotation for a file in its temp folder (`folder_paths.annotated_filepath`).
pub(crate) const TEMP_SUFFIX: &str = " [temp]";

/// Legal mask placements, both minted flat into `deas-masks/`: the stock
/// `native_mask_upload` uuid form `<uuid>.png` (inpaint masks and flattened painted
/// layers, and the Studio's per-run masks / editor composites which carry the
/// ` [temp]` suffix) and the content-addressed form `<sha256>.png` PR12 decision 1
/// adopts — the image rule's own law (`content_addressed_name` mints the lowercase-hex
/// digest), so ten jobs reusing three masks are three files. This predicate IS the
/// grammar: the compile wall, the queue door and the filter callers all consult it,
/// and PR12 widened it here once so every wall widens in lockstep.
pub(crate) fn mask_name(s: &str) -> bool {
    s.strip_suffix(TEMP_SUFFIX)
        .unwrap_or(s)
        .strip_prefix("deas-masks/")
        .and_then(|n| n.strip_suffix(".png"))
        .is_some_and(|id| (id.len() == 36 && uuid::Uuid::parse_str(id).is_ok()) || sha256_hex(id))
}

/// True when `s` is 64 LOWERCASE hex digits: the sha256 law the content-addressed
/// placement mints (`content_addressed_name`'s `{:x}` digest is lowercase, so the
/// wall accepts only the minted form — uppercase and 63/65-digit stems refuse) and
/// the one the mask ledger's `sha256` field is held to at the write.
pub(crate) fn sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Option-node enum choice as listed (`pytorch attention`, `sageattn_qk_int8_pv_fp8_cuda++`).
pub(crate) fn safe_option(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.trim() == s
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" _.+-".contains(&b))
}

/// Backend enum choice (sampler, scheduler, CLIP type): short safe ASCII, never a path.
pub(crate) fn safe_choice(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn safe_path(s: &str, empty: bool) -> bool {
    (empty && s.is_empty())
        || s.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        })
}

impl Session {
    fn snapshot(&self) -> Value {
        let mut value = self.job.as_ref().map(Job::snapshot).unwrap_or(Value::Null);
        if self.cancel_attempted && !value.is_null() {
            value["pendingCancellationAttempted"] = json!(true);
        }
        if self.interrupt_attempted && !value.is_null() {
            value["interruptCancellationAttempted"] = json!(true);
        }
        value
    }
}

struct StatusPolling<'a> {
    jobs: &'a Jobs,
    id: &'a str,
    armed: bool,
}
impl Drop for StatusPolling<'_> {
    fn drop(&mut self) {
        if self.armed {
            if let Ok(mut session) = self.jobs.lock() {
                if let Some(job) = session.job.as_mut().filter(|job| job.id == self.id) {
                    job.polling = false;
                }
            }
        }
    }
}

impl Jobs {
    pub(crate) fn preview_video(
        &self,
        id: &str,
        revision: u64,
    ) -> Result<Arc<tempfile::NamedTempFile>, String> {
        if !canonical_uuid(id) {
            return Err("Invalid preview job".into());
        }
        let child = self.workbench_job(id)?;
        let held = child.as_deref().unwrap_or(self);
        let session = held.lock()?;
        let job = session
            .job
            .as_ref()
            .filter(|j| j.id == id && matches!(j.state, "queued" | "running"))
            .ok_or("Preview job is no longer active")?;
        let live = job.live.lock().map_err(|_| "Preview owner unavailable")?;
        live.temporal
            .as_ref()
            .filter(|p| p.revision == revision)
            .and_then(|p| p.video.clone())
            .or_else(|| {
                live.advertised_preview_video
                    .as_ref()
                    .filter(|(advertised, _)| *advertised == revision)
                    .map(|(_, file)| Arc::clone(file))
            })
            .ok_or_else(|| "Preview revision is no longer held".into())
    }

    /// Bind optional persistence once to the app's own data directory (never an environment/project).
    pub fn initialize_history(&self, path: &std::path::Path) {
        self.3.initialize(path);
    }
    pub fn initialize_history_unavailable(&self) {
        self.3.unavailable();
    }
    pub fn flush_history(&self) {
        self.3.flush();
    }

    fn current(&self) -> Result<Value, String> {
        Ok(self.lock()?.snapshot())
    }

    fn lock(&self) -> Result<MutexGuard<'_, Session>, String> {
        self.0
            .lock()
            .map_err(|_| "Native job state unavailable".into())
    }

    /// Ids of every held job that is still queued or running, across nested workbenches.
    pub fn active_job_ids(&self) -> Vec<String> {
        let Ok(session) = self.lock() else {
            return vec![];
        };
        let mut ids: Vec<String> = session
            .job
            .iter()
            .filter(|job| matches!(job.state, "queued" | "running"))
            .map(|job| job.id.clone())
            .collect();
        for nested in &session.workbench {
            ids.extend(nested.active_job_ids());
        }
        ids
    }

    #[cfg(test)]
    async fn prepare(&self, base_url: String, intent: Value) -> Result<Value, String> {
        self.prepare_with_models(base_url, intent, vec![], None)
            .await
    }

    async fn prepare_with_models(
        &self,
        base_url: String,
        mut intent: Value,
        roots: Vec<std::path::PathBuf>,
        input_root: Option<&std::path::Path>,
    ) -> Result<Value, String> {
        let base = crate::validate_base_url(&base_url)?;
        if let Some(settings) = audio_post::settings(&intent)? {
            tokio::task::spawn_blocking(move || crate::audio_enhance::validate_settings(&settings))
                .await
                .map_err(|_| "AUDIO_SETTINGS: Runtime validation failed")??;
        }
        // The segment-capture graph needs the pinned clip's frame count for its crop plan: read it
        // from the read-only session list before compiling; missing counts fail closed in compile.
        // An intent with a dial time curve may carry the count Studio drew the curve against: a
        // different or unreadable count is refused there, never replaced in silence.
        if crate::jobs_video::needs_source_frames(&intent) {
            let mut found = None;
            if let Some(session) = intent["h3"]["continuity"]["session"].as_str() {
                if let Ok(list) = native_h3_session(base.to_string(), session.to_string()).await {
                    found = crate::jobs_video::source_frames(&list, &intent);
                }
            }
            crate::jobs_video::confirm_source_frames(&mut intent, found)?;
        }
        // The i2i canvas law at the prepare wall: an unresized inputImage renders at
        // its own dims, so the dial canvas law alone cannot keep an oversized placed
        // input off the card (the door mirrors this in `fill_plane::check_pairing_laws`).
        crate::jobs::check_input_canvas(input_root, &intent)?;
        let mut graph = compile(&intent)?;
        if intent["movieApproval"]["refmods"].as_array().is_some_and(|rows| !rows.is_empty()) {
            if let Err(error) = check_movie_refmod_library(&client()?, &base, &intent["movieApproval"]).await {
                crate::logs::push(crate::logs::Source::Deas, "WARN: Movie Maker Director refused changed or unreadable RefMod entries during prepare");
                return Err(error);
            }
        }
        // The full-path intent/graph an automatic activation replaced (restored below when the
        // backend lacks the streamed post saver, which a backend restart installs).
        let mut auto_full: Option<(Value, Value)> = None;
        // P-02a automatic streaming-path activation (owner decision 2026-12-15): when the
        // full-path host-memory estimate exceeds the RAM the OS currently reports as
        // available, this job's bounded decode-to-encoder path activates itself. The
        // explicit Stream H3 decode/export control and the DEAS_HOST_MEMORY_ADMISSION
        // diagnostics stay; the decision and its numbers go to central Logs.
        if let Some(message) = crate::host_memory::auto_bounded(
            &graph,
            &intent,
            &roots,
            crate::host_memory::headroom(),
        ) {
            let mut bounded_intent = intent.clone();
            bounded_intent["streamDecode"] = json!(true);
            match compile(&bounded_intent) {
                Ok(bounded_graph) => {
                    auto_full = Some((
                        std::mem::replace(&mut intent, bounded_intent),
                        std::mem::replace(&mut graph, bounded_graph),
                    ));
                    crate::logs::push(crate::logs::Source::Deas, &message);
                }
                Err(error) => {
                    // The candidate rules mirror the streamDecode validation, so this should
                    // not happen; keep the full path and log the reason instead of running
                    // a different graph than the estimate was made for.
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!(
                            "HOST_MEMORY: bounded auto-enable was refused by compile ({error}); the full path stays"
                        ),
                    );
                }
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        {
            let mut session = self.lock()?;
            if session.workbench_busy()? {
                return Err("Workbench jobs are in flight or unknown".into());
            }
            if session.job.as_ref().is_some_and(|j| !j.terminal()) {
                return Err("An in-flight or unknown native job must not be replaced".into());
            }
            if session.stop_requested {
                return Err("Workbench preparation discarded by Stop".into());
            }
            session.plan = None;
            session.preparing = Some(id.clone());
        }
        let result = async {
            let prerequisites =
                crate::recipe_prerequisites::recipe_prerequisites(base.to_string(), None).await?;
            let allow = &prerequisites["allowlist"];
            if let Some((full_intent, full_graph)) = auto_full.take() {
                let saver = graph["7"]["class_type"].clone();
                if !allow["nodes"]
                    .as_array()
                    .is_some_and(|n| n.contains(&saver))
                {
                    intent = full_intent;
                    graph = full_graph;
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!("HOST_MEMORY: the streaming saver {saver} is not installed on this backend yet (a backend restart installs it); this job keeps the full path"),
                    );
                }
            }
            if crate::jobs_video::is_ltx_25(&intent) && intent.get("streamDecode").is_none() {
                let gpus = crate::monitoring::sample(None).await.gpus;
                let total = gpus.first().and_then(|gpu| gpu.memory_total);
                stream_ltx25_on_small_cards(&mut intent, &mut graph, &allow["nodes"], total);
            }
            if intent["videoPost"]["derope"]["keepBackground"] == true
                && allow["deropeKeepBackground"] != true
            {
                return Err("De-rope Keep static background requires compatible Recover baseline IMAGE and keep_background BOOLEAN inputs with IMAGE output. Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            if intent["latentUpscale"]["advanced"].get("sharpness").is_some()
                && allow["h3LatentSharpness"] != true
            {
                return Err("H3 latent upscale sharpness needs DaSiWa node pack 0.5.47 or newer (upscale_sharpness input). Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            let advanced = &intent["latentUpscale"]["advanced"];
            if ["temporalJoin", "tileReferences", "weightResidency", "maxResidentGb"]
                .iter()
                .any(|k| advanced.get(*k).is_some())
                && allow["h3LowVramTiling"] != true
            {
                return Err("H3 latent upscale Temporal join, Tile references and Weight residency need DaSiWa node pack 0.5.62 or newer (temporal_join, tile_references and weight_residency inputs). Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            if intent["latentUpscale"].get("regenerate").is_some()
                && !allow["nodes"].as_array().is_some_and(|n| n.contains(&json!("DaSiWaH3HiResRegenerate")))
            {
                return Err("H3 Hi-Res Regenerate needs DaSiWa node pack 0.5.50 or newer (DaSiWaH3HiResRegenerate). Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            if crate::jobs_video::regenerate_only(&intent) && allow["h3RegenerateOriginal"] != true {
                return Err("H3 regenerate only at input resolution needs DaSiWa node pack 0.5.52 or newer (Original target). Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            if (intent["latentUpscale"]["regenerate"].get("denoise").is_some()
                || intent["latentUpscale"]["regenerate"].get("sharpness").is_some())
                && allow["h3RegenerateTuning"] != true
            {
                return Err("H3 Hi-Res Regenerate refinement denoise and 2D sharpness need DaSiWa node pack 0.5.55 or newer (denoise and upscale_sharpness inputs). Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            if intent["latentUpscale"]["regenerate"].get("start").is_some()
                && allow["h3RegenerateStart"] != true
            {
                return Err("H3 Hi-Res Regenerate refine strength (start noise) needs DaSiWa node pack 0.5.68 or newer (refine_start input on DaSiWaH3HiResRegenerate). Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            if allow["rtxDiskOutput"] != true {
                crate::jobs_video_post::legacy_disk_output(&mut graph);
            }
            if intent["latentUpscale"]["regenerate"].get("temporalChunking").is_some()
                && allow["h3RegenerateTemporal"] != true
            {
                return Err("H3 Hi-Res Regenerate single temporal window needs a newer DaSiWa node pack (temporal_chunking input on DaSiWaH3HiResRegenerate). Use Backend → Upgrade → ComfyUI and node packs, then restart the backend".into());
            }
            let diffusion = &intent["diffusion"];
            let split = diffusion.is_object();
            let video = crate::jobs_video::is_video(&intent);
            if video { crate::jobs_video::validate_preview_capability(&intent, allow)?; }
            if video
                && intent["streamDecode"] != true
                && !crate::jobs_video_post::is_enhance(&intent)
                && !crate::jobs_clip_refine::streams(&intent)
                && ["videoPost", "faceRefine", "latentUpscale", "multiPass"].iter().any(|k| intent.get(*k).is_some())
                && !allow["nodes"].as_array().is_some_and(|n| n.contains(&json!("DEAS_VideoPostprocessGate")))
            {
                return Err("Video post-processing requires the DEAS baseline-first lazy gate and a video saver with a filename output. Update/reopen the owned backend or disable post-processing; unsupported external backends cannot run it".into());
            }
            if video
                && intent["videoPost"].get("loop").is_some()
                && !allow["nodes"].as_array().is_some_and(|n| n.contains(&json!("DaSiWa_SeamlessLoop")))
            {
                return Err("Seamless loop requires DaSiWa_SeamlessLoop with audio, frame_rate and audio_loop inputs (DaSiWa node pack 0.5.41 or newer). Update ComfyUI and the node packs via Backend, or turn Seamless loop off".into());
            }
            if video && intent["videoPost"].get("relayVsr").is_some() {
                let listed = |n: &str| allow["nodes"].as_array().is_some_and(|l| l.contains(&json!(n)));
                if !listed("RelayVSRConditioning") || !listed("VSRDecode") {
                    return Err("RelayVSR needs the core RelayVSRConditioning and VSRDecode nodes. Use Backend → Upgrade → ComfyUI, or turn RelayVSR off".into());
                }
                let streamed = graph["7"]["class_type"] == crate::jobs_video_post::STREAM_SAVER;
                if streamed && allow["relayVsrStream"] != true {
                    return Err("The streamed TVE RelayVSR path needs the updated DEAS stream saver (relay_model input). Restart the backend once to install it".into());
                }
                // Node pack < 0.5.73: no memory saver node; the graph keeps the native chunking.
                if !listed("DaSiWa_RelayVSRMemorySaver") {
                    crate::jobs_video_post::drop_relay_memory_saver(&mut graph);
                }
            }
            if video {
                let listed = |n: &str| allow["nodes"].as_array().is_some_and(|l| l.contains(&json!(n)));
                if intent.get("skip").is_some() && !listed(crate::jobs_face_refine::PREVIEW_NODE) {
                    return Err("Leaving out faces needs the updated DEAS face adapter. Restart the backend once to install it".into());
                }
                if listed(crate::jobs_face_refine::REFINE_SAVER) {
                    crate::jobs_face_refine::save_without_copy(&mut graph);
                }
            }
            if video {
                let dropped = crate::jobs_video::without_ltx_helpers(&mut graph, |n| {
                    allow["nodes"].as_array().is_some_and(|l| l.contains(&json!(n)))
                })?;
                if !dropped.is_empty() {
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!("WARN: this backend has no DEAS LTX helper nodes yet; running without: {} (a backend restart installs them)", dropped.join(", ")),
                    );
                }
            }
            // Pre-stage RAM reserve before whole-video allocations, only on backends with the adapter.
            if video
                && allow["nodes"]
                    .as_array()
                    .is_some_and(|n| n.contains(&json!(crate::ram_reserve::NODE)))
            {
                let decode_reserve = allow["nodes"]
                    .as_array()
                    .is_some_and(|n| n.contains(&json!(crate::ram_reserve::DECODE_NODE)));
                crate::ram_reserve::apply(&mut graph, &intent, decode_reserve);
            }
            let music = crate::jobs_music::is_music(&intent);
            let sam3_video = crate::jobs_sam3_video::is_video_mask(&intent);
            let sam3 = crate::jobs_sam3::is_sam3(&intent) || sam3_video;
            if !video && !music && !sam3 {
                // Before the saver: its metadata node must keep pointing at the loader itself.
                if intent["diffusion"]["clipType"] == "qwen_image" {
                    let gpus = crate::monitoring::sample(None).await.gpus;
                    let small = gpus
                        .first()
                        .and_then(|gpu| gpu.memory_total)
                        .is_some_and(|total| total < 24 << 30);
                    qwen21_cache(&mut graph, &allow["nodes"], &intent, small);
                }
                civitai_saver(&mut graph, &allow["nodes"], &intent);
                preview_saver(&mut graph, &intent)?;
                if intent.get("faceRefine").is_some() && allow["faceRefineStill"] != true {
                    return Err("H3 image face refinement requires the still_image BOOLEAN adapter input. Update/reopen the owned backend or disable face refinement".into());
                }
                if ["refine", "faceRefine", "multiPass"].iter().any(|k| intent.get(*k).is_some())
                    && !allow["nodes"].as_array().is_some_and(|n| n.contains(&json!("DEAS_ImagePostprocessGate")))
                {
                    return Err("Refine and Multi-pass require the DEAS baseline-first lazy gate and a compatible post-save saver output. Update/reopen the owned backend or disable post-processing; unsupported external backends cannot run it".into());
                }
            }
            if intent.get("exactSize").is_some() {
                crate::exact_size::apply(&mut graph, &intent);
                let listed = |node: &str| allow["nodes"].as_array().is_some_and(|n| n.contains(&json!(node)));
                let pads = graph.get("XS9").is_some();
                if !listed(crate::exact_size::NODE) || pads && !listed(crate::exact_size::SOURCE_NODE) {
                    return Err("Exact output size needs the updated DEAS savers. Restart the backend once to install them, or turn Exact size off".into());
                }
            }
            // Video recipes name their models/encoders/VAEs/images per family; image recipes below.
            let mut required: Vec<(&str, Vec<&str>)> = if sam3_video {
                crate::jobs_sam3_video::requirements(&intent)
            } else if sam3 {
                crate::jobs_sam3::requirements(&intent)
            } else if music {
                crate::jobs_music::requirements(&intent)
            } else if video {
                crate::jobs_video::requirements(&intent)
            } else {
                let gguf = is_gguf(intent["checkpoint"].as_str().unwrap());
                vec![
                    (
                        if split {
                            if gguf {
                                "ggufDiffusionModels"
                            } else {
                                "diffusionModels"
                            }
                        } else {
                            "checkpoints"
                        },
                        vec![intent["checkpoint"].as_str().unwrap()],
                    ),
                    (
                        match diffusion["textEncoder2"].as_str() {
                            Some(second) => {
                                if is_gguf(diffusion["textEncoder"].as_str().unwrap_or_default())
                                    || is_gguf(second)
                                {
                                    "ggufDualTextEncoders"
                                } else {
                                    "dualTextEncoders"
                                }
                            }
                            None if is_gguf(diffusion["textEncoder"].as_str().unwrap_or_default()) => {
                                "ggufTextEncoders"
                            }
                            None => "textEncoders",
                        },
                        diffusion["textEncoder"]
                            .as_str()
                            .into_iter()
                            .chain(diffusion["textEncoder2"].as_str())
                            .collect(),
                    ),
                    (
                        match diffusion["textEncoder2"].as_str() {
                            Some(second) => {
                                if is_gguf(diffusion["textEncoder"].as_str().unwrap_or_default())
                                    || is_gguf(second)
                                {
                                    "ggufDualClipTypes"
                                } else {
                                    "dualClipTypes"
                                }
                            }
                            None if is_gguf(diffusion["textEncoder"].as_str().unwrap_or_default()) => {
                                "ggufClipTypes"
                            }
                            None => "clipTypes",
                        },
                        diffusion["clipType"].as_str().into_iter().collect(),
                    ),
                    ("vaes", diffusion["vae"].as_str().into_iter().collect()),
                    (
                        "images",
                        // object_info lists only the input folder; ComfyUI resolves an `[output]` file itself (containment + existence in LoadImage).
                        intent["inputImage"]
                            .as_str()
                            .into_iter()
                            .chain(
                                intent["inputLayers"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|l| l["image"].as_str()),
                            )
                            .chain(
                                intent["imageReference"]["images"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|e| e["image"].as_str()),
                            )
                            .chain(
                                intent["nativeImageReference"]["images"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(Value::as_str),
                            )
                            .filter(|s| !s.ends_with(" [output]") && !mask_name(s))
                            .collect(),
                    ),
                ]
            };
            if !video && !music && !sam3 {
                if let Some(sam) = intent["faceRefine"]["samCheckpoint"].as_str() {
                    required.push(("checkpoints", vec![sam]));
                }
                // A RefMod still adds the Director guide's audio VAE; a still that regenerates adds
                // the refiner's model and LoRA. The same names the video arm requires, so the same
                // "not available on this backend" diagnostic answers before the graph runs.
                if let Some(audio) = intent["h3Edit"]["audioVae"].as_str() {
                    required.push(("vaes", vec![audio]));
                }
                let regenerate = &intent["latentUpscale"]["regenerate"];
                for (field, key) in [("loras", "lora"), ("diffusionModels", "model")] {
                    if let Some(name) = regenerate[key].as_str() {
                        required.push((field, vec![name]));
                    }
                }
                let dials = crate::jobs_video::dial_files(&intent);
                if !dials.is_empty() {
                    required.push(("loras", dials));
                }
            }
            required.extend([
                (
                    "nodes",
                    graph
                        .as_object()
                        .unwrap()
                        .values()
                        .filter_map(|n| n["class_type"].as_str())
                        .collect(),
                ),
                (
                    "loras",
                    intent["loras"]
                        .as_array()
                        .map(|l| l.iter().filter_map(|x| x["name"].as_str()).collect())
                        .unwrap_or_default(),
                ),
                // video-enhance has no sampler.
                ("samplers", intent["sampler"].as_str().into_iter().collect()),
                (
                    "attention",
                    intent["options"]["attention"]
                        .as_str()
                        .into_iter()
                        .collect(),
                ),
                (
                    "sage",
                    intent["options"]["sage"].as_str().into_iter().collect(),
                ),
                (
                    "compile",
                    intent["options"]["compile"].as_str().into_iter().collect(),
                ),
                (
                    "schedulers",
                    [&intent["scheduler"], &intent["latentUpscale"]["advanced"]["scheduler"]]
                        .into_iter()
                        .filter_map(Value::as_str)
                        .collect(),
                ),
                (
                    "visionModels",
                    intent["imageReference"]["visionModel"]
                        .as_str()
                        .into_iter()
                        .collect(),
                ),
                (
                    "upscaleModels",
                    [&intent["upscaleModel"], &intent["refine"]["upscaleModel"], &intent["videoPost"]["upscaleModel"]]
                        .into_iter()
                        .filter_map(Value::as_str)
                        .collect(),
                ),
            ]);
            if let Some(model) = intent["latentUpscale"]["model"].as_str()
                .filter(|_| !crate::jobs_video::regenerate_only(&intent)) {
                let field = if intent["family"] == "minimax-h3" {
                    "h3LatentUpscaleModels"
                } else {
                    "latentUpscaleModels"
                };
                let available = allow[field].as_array().ok_or("Malformed native prerequisites")?;
                if !available.iter().any(|name| name.as_str() == Some(model)) {
                    return Err(format!("Diagnostic {field} are not available on this backend: {model}"));
                }
                if !video {
                    required.push((field, vec![model]));
                }
            }
            let mut local_models = LocalModels { roots, selected: vec![], context: intent.clone() };
            for (field, required) in required {
                if !crate::model_check::categories(field).is_empty() {
                    local_models.selected.extend(required.iter().map(|name| (field.to_owned(), (*name).to_owned())));
                }
                // RelayVSR files are listed by the core loaders; their own fields only select the header checks.
                let list = match field {
                    "relayVsrModels" => "diffusionModels",
                    "relayVsrVaes" => "vaes",
                    other => other,
                };
                let available = allow[list]
                    .as_array()
                    .ok_or("Malformed native prerequisites")?;
                if let Some(missing) = required
                    .iter()
                    // LoadImage lists only top-level files; the backend loader/Director validates DEAS-uploaded references.
                    .find(|name| !listed(available, field, name))
                {
                    let folders = match field {
                        "checkpoints" => Some((
                            "diffusionModels",
                            "models/checkpoints",
                            "models/diffusion_models",
                        )),
                        "diffusionModels" | "ggufDiffusionModels" => Some((
                            "checkpoints",
                            "models/diffusion_models",
                            "models/checkpoints",
                        )),
                        _ => None,
                    };
                    if let Some((other, expected, wrong)) = folders {
                        if allow[other]
                            .as_array()
                            .is_some_and(|available| listed(available, other, missing))
                        {
                            return Err(format!(
                                "MODEL_WRONG_FOLDER: {missing}: expected {expected}, but listed in {wrong}. Move the model to {expected} and refresh backend models before running."
                            ));
                        }
                    }
                    return Err(format!(
                        "Diagnostic {field} are not available on this backend: {missing}"
                    ));
                }
            }
            local_models.validate()?;
            if graph.get("DRL").is_some() && !local_models.roots.is_empty() {
                // The compiler compared names; the files say whether a renamed copy is the same LoRA.
                let (roots, loras) = (local_models.roots.clone(), intent["loras"].clone());
                graph = tokio::task::spawn_blocking(move || {
                    crate::jobs_video::settle_derope_lora(&mut graph, &loras, |a, b| {
                        crate::jobs_video::same_lora_name(a, b)
                            || crate::downloads::models::same_selected_file(&roots, "loras", a, b)
                    })
                    .map(|()| graph)
                })
                .await
                .map_err(|_| "De-rope LoRA comparison stopped")??;
            }
            preview::bind_nodes(&mut graph, &id);
            let plan = Plan {
                id: id.clone(),
                base,
                intent,
                graph,
                consumed: false,
                media_root: None,
                local_models,
            };
            let mut session = self.lock()?;
            if session.preparing.as_deref() != Some(id.as_str()) {
                return Err("Diagnostic preparation was superseded".into());
            }
            session.preparing = None;
            let snapshot = plan.snapshot();
            session.plan = Some(plan);
            Ok(snapshot)
        }
        .await;
        if result.is_err() {
            let mut session = self.lock()?;
            if session.preparing.as_deref() == Some(id.as_str()) {
                session.preparing = None;
            }
        }
        result
    }

    async fn submit(&self, plan_id: String, confirmed: bool) -> Result<Value, String> {
        let jobs = self.clone();
        // Native submission and its history commits outlive any diagnostic/Studio IPC waiter.
        tokio::spawn(async move {
            let result = jobs.submit_inner(plan_id, confirmed).await;
            if result.is_ok()
                && jobs
                    .lock()?
                    .job
                    .as_ref()
                    .is_some_and(|job| job.plan.intent.get("audioEnhance").is_some())
            {
                jobs.start_audio_observer();
            }
            result
        })
        .await
        .map_err(|_| "Native submission task failed")?
    }

    async fn submit_inner(&self, plan_id: String, confirmed: bool) -> Result<Value, String> {
        // §14.6/E14: a stock UI submit must not land on a cycle-owned card. The cycle's own
        // drain rides the fence through `resources::fence_owner_pass` (agent_api/cycle.rs),
        // so this entry gate refuses stock submitters and leaves the plan untouched.
        if let Some(refusal) = crate::resources::fence_wait_for_submit("native submission") {
            return Err(refusal);
        }
        if !confirmed {
            return Err("Explicit diagnostic submission confirmation is required".into());
        }
        let audio_settings = {
            let session = self.lock()?;
            let plan = session
                .plan
                .as_ref()
                .filter(|plan| plan.id == plan_id)
                .ok_or("Unknown or stale native plan")?;
            audio_post::settings(&plan.intent)?
        };
        if let Some(settings) = audio_settings {
            tokio::task::spawn_blocking(move || crate::audio_enhance::validate_settings(&settings))
                .await
                .map_err(|_| "AUDIO_SETTINGS: Runtime validation failed")??;
        }
        // Shared compute gate: submission holds it until the backend has accepted the prompt,
        // so an audio admission decision cannot be invalidated by an interleaved start. Stop and
        // cancel never take it. A Studio Run waits its turn (another Run being sent, or an audio
        // stage at work); everything else is told to come back.
        let studio = self.lock()?.studio;
        let _compute = if studio {
            let stopped = || self.lock().map_or(true, |session| session.stop_requested);
            self.4
                .turn(stopped)
                .await
                .ok_or("Workbench preparation discarded by Stop")?
        } else {
            self.4
                .reserve()
                .map_err(|_| "Workbench jobs are in flight or unknown".to_string())?
        };
        // An agent-API cycle can have taken the card during that wait.
        if let Some(refusal) = crate::resources::fence_wait_for_submit("native submission") {
            return Err(refusal);
        }
        // P-02 host RAM admission (docs/PLAN.md P-02, "RAM admission" bullet): refuse before the
        // plan is consumed, so the job can be retried after the user frees memory. Resolving the
        // graph's model files and reading RAM stays off the async runtime and never holds the
        // session lock, so Stop and the Workbench stay responsive.
        let probe = {
            let session = self.lock()?;
            let plan = session
                .plan
                .as_ref()
                .filter(|plan| plan.id == plan_id)
                .ok_or("Unknown or stale native plan")?;
            (
                plan.graph.clone(),
                plan.intent.clone(),
                plan.local_models.roots.clone(),
            )
        };
        let decision = tokio::task::spawn_blocking(move || {
            crate::host_memory::admission(&probe.0, &probe.1, &probe.2)
        })
        .await
        .map_err(|_| "Native memory admission task failed")?;
        if let Some(line) = crate::host_memory::log_line(&decision) {
            crate::logs::push(crate::logs::Source::Deas, line);
        }
        if let crate::host_memory::Decision::Refused(message) = decision {
            return Err(message);
        }
        let client = client()?;
        // Consume before the first submission await: a lost response must never authorize a retry.
        let mut job = {
            let mut session = self.lock()?;
            if session.stop_requested {
                return Err("Workbench preparation discarded by Stop".into());
            }
            if session.workbench_busy()? {
                return Err("Workbench jobs are in flight or unknown".into());
            }
            if session.job.as_ref().is_some_and(|j| !j.terminal()) {
                return Err("A native job is already in flight or unknown".into());
            }
            let plan = session
                .plan
                .as_mut()
                .filter(|p| p.id == plan_id)
                .ok_or("Unknown or stale native plan")?;
            if plan.intent.get("audioEnhance").is_some()
                && plan
                    .media_root
                    .as_ref()
                    .and_then(job_outputs::MediaRoot::current_path)
                    .is_none()
            {
                return Err(
                    "AUDIO_SOURCE: Automatic audio stage requires an unchanged owned output root"
                        .into(),
                );
            }
            if plan.consumed {
                return Err("This native plan was already submitted; retries are forbidden".into());
            }
            if let Err(error) = validate_movie_graph(&plan.intent, &plan.graph) {
                crate::logs::push(crate::logs::Source::Deas, &format!("WARN: Movie Maker Director validation refused plan {plan_id}"));
                return Err(error);
            }
            plan.local_models.validate()?;
            plan.consumed = true;
            let job = Job {
                id: uuid::Uuid::new_v4().to_string(),
                plan: plan.clone(),
                client_id: uuid::Uuid::new_v4().to_string(),
                prompt_id: None,
                state: "unknown",
                outputs: vec![],
                history_outputs: vec![],
                transition: None,
                llm_root: session.llm_root.clone(),
                error: Some("Submission in progress; do not retry".into()),
                submitting: true,
                polling: false,
                metadata: None,
                live: Arc::default(),
            };
            session.output = None;
            session.backend_ended = session
                .owned_run
                .as_ref()
                .and_then(|run| run(&job.plan.base));
            session.job = Some(job.clone());
            self.3.admit(
                &job,
                if session.studio {
                    "studio"
                } else {
                    "diagnostic"
                },
            );
            job
        };
        {
            let mut live = job.live.lock().unwrap_or_else(|e| e.into_inner());
            live.preview_nodes = preview::nodes(&job.plan.graph);
            live.preview_job = job.id.clone();
            live.stages = stages::Stages::new(&job.id, &job.plan.graph);
        }
        // Connect before POST so this client's progress/preview frames are not missed.
        watch(&job.plan.base, &job.client_id, job.live.clone()).await;
        // The observer connection yields: never submit a declaration invalidated during that gap.
        if let Err(error) = job.plan.local_models.validate() {
            job.state = "failed";
            job.error = Some(error.clone());
            job.submitting = false;
            job.stop_observer_if_terminal();
            self.3.observe(&job);
            self.lock()?.job = Some(job);
            return Err(error);
        }
        let result = request(
            &client,
            &job.plan.base,
            "prompt",
            Some(json!({"prompt":job.plan.graph,"client_id":job.client_id,"extra_data":{"preview_method":"auto","extra_pnginfo":{"deas_output_naming":true}}})),
        )
        .await;
        match result {
            Ok((status, value)) => {
                let rejected = value.get("error").is_some_and(|e| !e.is_null())
                    || value["node_errors"]
                        .as_object()
                        .is_some_and(|e| !e.is_empty());
                if (status.is_success() || status == reqwest::StatusCode::BAD_REQUEST) && rejected {
                    {
                        let mut live = job.live.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(errors) = value["node_errors"].as_object() {
                            for node in errors
                                .keys()
                                .filter(|node| job.plan.graph.get(*node).is_some())
                            {
                                live.stages
                                    .event("submission_rejected", &json!({"node_id":node}));
                            }
                        }
                    }
                    job.state = "failed";
                    job.error = Some(bounded(&format!(
                        "Backend rejected diagnostic: error={}, node_errors={}",
                        value["error"], value["node_errors"]
                    )));
                } else if status.is_success()
                    && value["node_errors"]
                        .as_object()
                        .is_some_and(|e| e.is_empty())
                    && value["number"]
                        .as_f64()
                        .is_some_and(|n| n.is_finite() && n >= 0.0)
                    && value["prompt_id"].as_str().is_some_and(canonical_uuid)
                {
                    job.prompt_id = value["prompt_id"].as_str().map(str::to_owned);
                    job.state = "queued";
                    job.error = None;
                } else {
                    job.unknown(format!(
                        "Unrecognized submission reply (HTTP {status}); do not retry"
                    ));
                }
            }
            Err(error) => job.unknown(error),
        }
        job.submitting = false;
        let result = job.snapshot();
        let mut session = self.lock()?;
        job.stop_observer_if_terminal();
        self.3.observe(&job);
        session.job = Some(job);
        Ok(result)
    }

    async fn status(&self, job_id: String) -> Result<Value, String> {
        self.status_inner(job_id, false).await
    }

    /// A job whose owned backend process has ended is over: nothing can report on it any more, and
    /// an open job keeps media edits, updates and the app restart waiting. The audio stage runs in
    /// DEAS itself and goes on.
    fn end_with_backend(&self) -> Result<(), String> {
        let mut session = self.lock()?;
        let session = &mut *session;
        let (Some(job), Some(ended), None) = (
            session.job.as_mut(),
            session.backend_ended.as_ref(),
            session.audio_post.as_ref(),
        ) else {
            return Ok(());
        };
        if job.terminal() || job.submitting || job.polling || !ended() {
            return Ok(());
        }
        job.state = "failed";
        job.error = Some("The backend stopped or was restarted before this job's result was confirmed. If it was already finished, the file is in the output folder; otherwise run it again.".into());
        job.stop_observer();
        self.3.observe(job);
        Ok(())
    }

    async fn status_inner(&self, job_id: String, stopping: bool) -> Result<Value, String> {
        self.end_with_backend()?;
        let mut job = {
            let mut session = self.lock()?;
            if session.audio_post.is_some() || (session.stop_requested && !stopping) {
                return Ok(session.snapshot());
            }
            let job = session
                .job
                .as_mut()
                .filter(|j| j.id == job_id)
                .ok_or("Unknown native job")?;
            if job.terminal() || job.submitting || job.polling || job.prompt_id.is_none() {
                return Ok(session.snapshot());
            }
            job.polling = true;
            job.clone()
        };
        let mut polling = StatusPolling {
            jobs: self,
            id: &job_id,
            armed: true,
        };
        let previous_outputs = if stopping {
            job.outputs.clone()
        } else {
            vec![]
        };
        let result = tokio::time::timeout(Duration::from_secs(15), poll(&mut job)).await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => job.unknown(error),
            Err(_) => job.unknown("Native job status deadline exceeded".into()),
        }
        if stopping && job.outputs.is_empty() {
            job.outputs = previous_outputs;
        }
        job.polling = false;
        let mut session = self.lock()?;
        let current = session
            .job
            .as_mut()
            .filter(|j| j.id == job_id)
            .ok_or("Native job changed during status request")?;
        let audio_stage = job.state == "succeeded" && job.plan.intent.get("audioEnhance").is_some();
        let stage_job = audio_stage.then(|| job.clone());
        if audio_stage {
            for output in &mut job.outputs {
                output["role"] = json!("original");
            }
            job.state = "running";
            job.stop_observer();
            // From here the native stage is what is still running: name it and clear the finished
            // backend counter instead of leaving it at 100 % (issue #92).
            let enhance = &job.plan.intent["audioEnhance"];
            job.enter_post_stage(json!({
                "kind": "audio",
                "mode": enhance["mode"],
                "profile": enhance["profile"],
                "device": enhance["device"],
            }));
        }
        job.stop_observer_if_terminal();
        self.3.observe(&job);
        *current = job;
        // Disarm under the same lock: Drop must never clear a subsequent operation's flag.
        polling.armed = false;
        session.retain_completed();
        if let Some(job) = stage_job {
            let cancel = Arc::new(std::sync::atomic::AtomicBool::new(session.stop_requested));
            session.audio_post = Some(cancel.clone());
            self.start_audio_post(job, cancel);
        }
        Ok(session.snapshot())
    }
}

fn canonical_uuid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}

/// Graph equality as ComfyUI stores it. The backend speaks our numbers back in its own precision:
/// its validator rewrites FLOAT inputs (`1` → `1.0`), and a node that recomputes one — the Director
/// hands back `duration` as frames over frame rate — returns it a unit in the last place away. Both
/// are the same fault class, and exact digits refuse a job of our own: the row parks at `unknown`,
/// and one `unknown` row blocks every later submit in the session. The tolerance is therefore
/// relative, not absolute — a seed, a step count or a canvas that really moved is still refused,
/// which is what this check exists to catch.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        // The tolerance exists for ONE measured drift: a float the backend re-serialises by value
        // (`duration = 5/24` echoed `0.20833333333333337` where the plane sent `...34`). It must
        // never soften an integer-to-integer comparison: seeds, steps and canvas edges are integers
        // on both sides, and a relative epsilon would let e.g. two seeds a step apart at magnitude
        // ~1e9 read as equal. Integers answer exactly (serde's own `==`); the epsilon path opens
        // only when at least one side is already a float, which is where representation drift lives.
        (Value::Number(x), Value::Number(y)) => {
            x == y
                || (x.is_f64() || y.is_f64())
                    && matches!((x.as_f64(), y.as_f64()), (Some(x), Some(y))
                    if (x - y).abs() <= x.abs().max(y.abs()).max(1.0) * 1e-9)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// A value short enough for one journal line. A long string keeps both ends, because the ends are
/// what tell a re-serialised value from a truncated one (a timeline that only changed in its middle
/// still has to read as changed).
fn brief_value(value: &Value) -> String {
    const EDGE: usize = 40;
    let text = value.to_string();
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= EDGE * 2 + 1 {
        return text;
    }
    let head: String = chars[..EDGE].iter().collect();
    let tail: String = chars[chars.len() - EDGE..].iter().collect();
    format!("{head}…{} chars…{tail}", chars.len() - EDGE * 2)
}

/// The first place two graphs part company, as a path plus a short look at each side. `same` is a
/// bare bool, and it is the one correlation check a graph can fail while the render itself succeeds
/// — a row that parks at `unknown` on this check alone blocks every later submit in the session and
/// leaves nothing behind but a refusal. Names the key sets before the values: "the backend has a key
/// we never sent" and "a value moved" are different faults with different fixes.
fn graph_diff(ours: &Value, theirs: &Value, path: &str) -> Option<String> {
    match (ours, theirs) {
        (Value::Object(x), Value::Object(y)) => {
            if let Some(k) = x.keys().find(|k| !y.contains_key(k.as_str())) {
                return Some(format!(
                    "{path}.{k}: this plane sent {}, the backend has no such key",
                    brief_value(&x[k])
                ));
            }
            if let Some(k) = y.keys().find(|k| !x.contains_key(k.as_str())) {
                return Some(format!(
                    "{path}.{k}: the backend has {}, this plane sent no such key",
                    brief_value(&y[k])
                ));
            }
            x.iter()
                .find_map(|(k, v)| graph_diff(v, &y[k], &format!("{path}.{k}")))
        }
        (Value::Array(x), Value::Array(y)) if x.len() != y.len() => Some(format!(
            "{path}: this plane sent {} items, the backend has {}",
            x.len(),
            y.len()
        )),
        (Value::Array(x), Value::Array(y)) => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(n, (u, v))| graph_diff(u, v, &format!("{path}[{n}]"))),
        _ if same(ours, theirs) => None,
        _ => Some(format!(
            "{path}: this plane sent {}, the backend has {}",
            brief_value(ours),
            brief_value(theirs)
        )),
    }
}

/// True the first time a job's mismatch is seen and false afterwards. Status polls re-read the same
/// history every cycle, so an unguarded warning would shout for as long as the row is polled.
fn correlation_warned(job_id: &str) -> bool {
    static SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    let seen = SEEN.get_or_init(std::sync::Mutex::default);
    let mut seen = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if seen.len() > 128 {
        seen.clear();
    }
    seen.insert(job_id.to_owned())
}

/// Decode one ComfyUI binary preview frame (`u32 event=1`, `u32 format`, image) into a data URL.
fn preview_frame(frame: &[u8]) -> Option<String> {
    use base64::Engine;
    let (head, image) = (frame.get(..8)?, &frame[8..]);
    let mime = match (&head[..4], &head[4..]) {
        ([0, 0, 0, 1], [0, 0, 0, 1]) if image.starts_with(&[0xFF, 0xD8, 0xFF]) => "jpeg",
        ([0, 0, 0, 1], [0, 0, 0, 2]) if image.starts_with(b"\x89PNG\r\n\x1a\n") => "png",
        _ => return None,
    };
    Some(format!(
        "data:image/{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(image)
    ))
}

/// The checks that prove a history entry or queue row belongs to this plane's job. The wording is
/// one refusal with one reason appended: a foreign job is refused, and a mismatch of our own making
/// says where it hurts, because both otherwise read identically from the outside.
fn correlate(tuple: &Value, job: &Job) -> Result<(), String> {
    const REFUSAL: &str = "Backend prompt/client/graph correlation failed; foreign job refused";
    let tuple = tuple
        .as_array()
        .filter(|t| (5..=6).contains(&t.len()))
        .ok_or("Malformed backend prompt tuple")?;
    if !tuple[0].as_f64().is_some_and(|n| n.is_finite() && n >= 0.0) {
        return Err(format!(
            "{REFUSAL}: the history number is not a finite non-negative count"
        ));
    }
    if tuple[1].as_str() != job.prompt_id.as_deref() {
        return Err(format!(
            "{REFUSAL}: the entry's prompt id {} is not this job's {}",
            brief_value(&tuple[1]),
            job.prompt_id.as_deref().unwrap_or("(none)")
        ));
    }
    if let Some(diff) = graph_diff(&job.plan.graph, &tuple[2], "graph") {
        if correlation_warned(&job.id) {
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!(
                    "WARN: job correlation: job={} the backend's graph echo is not the graph this plane submitted — {diff}",
                    job.id
                ),
            );
        }
        return Err(format!("{REFUSAL}: {diff}"));
    }
    if tuple[3]["client_id"].as_str() != Some(job.client_id.as_str()) {
        return Err(format!(
            "{REFUSAL}: the entry's client id {} is not this job's {}",
            brief_value(&tuple[3]["client_id"]),
            job.client_id
        ));
    }
    if !tuple[4]
        .as_array()
        .is_some_and(|v| v.iter().all(Value::is_string))
    {
        return Err(format!(
            "{REFUSAL}: the output node list is not a list of node ids"
        ));
    }
    Ok(())
}

fn outputs(entry: &Value) -> Result<Vec<Value>, String> {
    let all = entry["outputs"]
        .as_object()
        .ok_or("Malformed history outputs")?;
    let Some(node) = all.get("7") else {
        return Ok(vec![]);
    };
    // Image savers list `images`; the DaSiWa video combine lists the video under `gifs` (plus frame PNGs under `images`);
    // `SaveAudioAdvanced` lists FLAC files under `audio`.
    let images: Vec<&Value> = ["images", "gifs", "audio"]
        .iter()
        .filter_map(|k| node.get(*k))
        .map(|v| v.as_array().ok_or("Malformed diagnostic image outputs"))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();
    if images.len() > 64 {
        return Err("Too many diagnostic image outputs".into());
    }
    images
        .iter()
        .map(|image| {
            let filename = image["filename"]
                .as_str()
                .ok_or("Missing output filename")?;
            let subfolder = image["subfolder"]
                .as_str()
                .ok_or("Missing output subfolder")?;
            // ComfyUI on Windows reports `sub\dir`; history and the relocation repair store `/`.
            let subfolder = subfolder.replace('\\', "/");
            if filename.len() > 255
                || filename.contains('/')
                || !safe_path(filename, false)
                || subfolder.len() > 255
                || !safe_path(&subfolder, true)
                || image["type"] != "output"
            {
                return Err("Unsafe diagnostic output reference".into());
            }
            let mut out = json!({"filename":filename,"subfolder":subfolder,"type":"output"});
            // MIME type the combine reports (`video/webm`), so the UI can pick a player.
            if let Some(format) = image["format"].as_str().filter(|f| {
                f.len() <= 64
                    && f.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"/.+-".contains(&b))
            }) {
                out["format"] = json!(format);
            }
            Ok(out)
        })
        .collect()
}

/// Bridge written by DaSiWaH3TransitionRender (`TR`): `h3_transitions/<name>.mp4`, relative to the input root.
pub(crate) fn transition_output(entry: &Value) -> Result<String, String> {
    entry["outputs"]["TR"]["h3_transition"]
        .get(0)
        .and_then(|t| t["filename"].as_str())
        .filter(|f| {
            f.strip_prefix("h3_transitions/").is_some_and(|name| {
                name.len() <= 255
                    && !name.contains('/')
                    && name.ends_with(".mp4")
                    && safe_path(name, false)
            })
        })
        .map(str::to_string)
        .ok_or_else(|| "Completed transition history has no bridge file".to_string())
}

// Roles come only from the held compiler graph, never filenames or backend-supplied labels.
pub(crate) fn job_outputs(entry: &Value, graph: &Value) -> Result<Vec<Value>, String> {
    let entry = &*as_listed_outputs(entry, graph);
    let mut final_outputs = outputs(entry)?;
    // Face refinement windows its source too, but publishes paired B7/7 products.
    if graph["W"]["class_type"] == "DEAS_SAM3VideoWindow" && graph.get("FR").is_none() {
        if final_outputs.len() > 1
            || final_outputs
                .iter()
                .any(|o| !o["filename"].as_str().is_some_and(|s| s.ends_with(".mp4")))
        {
            return Err("SAM3 mask preview must be one encoded MP4 output".into());
        }
        for output in &mut final_outputs {
            output["format"] = json!("video/mp4");
            output["role"] = json!("mask-preview");
        }
        return Ok(final_outputs);
    }
    if graph.get("B7").is_none() {
        return Ok(final_outputs);
    }
    let all = entry["outputs"]
        .as_object()
        .ok_or("Malformed history outputs")?;
    let baseline = all.get("B7").cloned().unwrap_or(json!({"images":[]}));
    let mut originals = outputs(&json!({"outputs":{"7":baseline}}))?;
    if final_outputs.len() + originals.len() > 64 {
        return Err("Too many diagnostic image outputs".into());
    }
    for output in &mut final_outputs {
        output["role"] = json!("processed");
    }
    for output in &mut originals {
        output["role"] = json!("original");
    }
    if matches!(
        graph["7"]["class_type"].as_str(),
        Some(
            "DaSiWa_EnhancedVideoCombine"
                | "DEAS_H3StreamVideoSave"
                | "DEAS_LTXStreamVideoSave"
                | "DEAS_LTX25StreamVideoSave"
                | "DEAS_WanStreamVideoSave"
                | "DEAS_H3FaceRefineStreamSave"
                | "DEAS_H3FaceRefineSave"
                | "DEAS_VideoPostStreamSave"
        )
    ) {
        for outputs in [&mut final_outputs, &mut originals] {
            outputs.sort_by_key(|o| {
                !o["format"]
                    .as_str()
                    .is_some_and(|f| f.starts_with("video/"))
            });
        }
    }
    final_outputs.extend(originals);
    Ok(final_outputs)
}

#[cfg(test)]
#[test]
fn transition_bridge_is_read_only_from_the_render_node_inside_h3_transitions() {
    let entry = |name: &str| json!({"outputs":{"TR":{"h3_transition":[{"filename":name,"frames":29,"seconds":1.2}]}}});
    assert_eq!(
        transition_output(&entry("h3_transitions/H3_Transition_ab.mp4")).unwrap(),
        "h3_transitions/H3_Transition_ab.mp4"
    );
    for bad in [
        "H3_Transition_ab.mp4",
        "h3_transitions/../x.mp4",
        "h3_transitions/a/b.mp4",
        "h3_transitions/a.mkv",
        "other/a.mp4",
    ] {
        assert!(transition_output(&entry(bad)).is_err(), "{bad}");
    }
    assert!(transition_output(&json!({"outputs":{"7":{}}})).is_err());
}

#[cfg(test)]
#[test]
fn metadata_uses_only_matching_monotonic_execution_events() {
    let messages = vec![
        json!(["execution_start", {"prompt_id":"foreign","timestamp":1}]),
        json!(["execution_start", {"prompt_id":"p","timestamp":1000}]),
        json!(["execution_success", {"prompt_id":"p","timestamp":14310}]),
    ];
    assert_eq!(
        execution_metadata(&messages, "p"),
        Some(json!({"startedAt":1000,"generationMs":13310}))
    );
    assert_eq!(execution_metadata(&[], "p"), None);
    assert_eq!(
        execution_metadata(&[messages[1].clone()], "p").unwrap()["generationMs"],
        Value::Null
    );
    let reversed = vec![
        messages[1].clone(),
        json!(["execution_success", {"prompt_id":"p","timestamp":999}]),
    ];
    assert_eq!(
        execution_metadata(&reversed, "p").unwrap()["generationMs"],
        Value::Null
    );
}

// Only correlated backend event timestamps describe execution; queue/poll latency is not generation time.
fn execution_metadata(messages: &[Value], prompt_id: &str) -> Option<Value> {
    let timestamp = |kind: &str| {
        messages.iter().find_map(|m| {
            (m[0] == kind && m[1]["prompt_id"].as_str() == Some(prompt_id))
                .then(|| m[1]["timestamp"].as_u64())
                .flatten()
        })
    };
    let start = timestamp("execution_start")?;
    let duration = timestamp("execution_success").and_then(|end| end.checked_sub(start));
    Some(json!({"startedAt":start,"generationMs":duration}))
}

async fn poll(job: &mut Job) -> Result<(), String> {
    if poll_present(job).await? {
        return Ok(());
    }
    // History is read before the queue: a prompt that finishes between the two reads is in
    // neither. Read once more before calling it unknown (issue #84; cancellation does the same).
    if poll_present(job).await? {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!(
                "INFO: job status: job={} finished between the history and queue reads; re-read resolved state={}",
                job.id, job.state
            ),
        );
        Ok(())
    } else {
        Err("Correlated prompt absent from history and queue; execution unknown".into())
    }
}

async fn poll_present(job: &mut Job) -> Result<bool, String> {
    let client = client()?;
    let prompt_id = job.prompt_id.as_deref().ok_or("No correlated prompt ID")?;
    let history = get(&client, &job.plan.base, &format!("history/{prompt_id}")).await?;
    let entries = history.as_object().ok_or("Malformed backend history")?;
    if entries.keys().any(|id| id != prompt_id) {
        return Err("Foreign prompt in backend history".into());
    }
    if let Some(entry) = entries.get(prompt_id) {
        correlate(&entry["prompt"], job)?;
        let status = &entry["status"];
        let completed = status["completed"]
            .as_bool()
            .ok_or("Missing history completion flag")?;
        let messages = status["messages"]
            .as_array()
            .ok_or("Malformed history status messages")?;
        job.metadata = execution_metadata(messages, prompt_id);
        {
            let mut live = job.live.lock().unwrap_or_else(|error| error.into_inner());
            for message in messages {
                if message[1]["prompt_id"].as_str() == Some(prompt_id) {
                    live.stages
                        .event(message[0].as_str().unwrap_or_default(), &message[1]);
                }
            }
        }
        if let Ok(partial) = outputs(&as_listed_outputs(entry, &job.plan.graph)) {
            if !partial.is_empty() {
                job.history_outputs = partial;
            }
        }
        match status["status_str"].as_str() {
            Some("error") => {
                let interrupted: Vec<_> = messages
                    .iter()
                    .filter(|m| m[0] == "execution_interrupted")
                    .collect();
                if !interrupted.is_empty() {
                    if interrupted.len() != 1
                        || interrupted[0][1]["prompt_id"].as_str() != Some(prompt_id)
                        || messages.iter().any(|m| m[0] == "execution_error")
                    {
                        return Err("Uncorrelated or conflicting interruption history".into());
                    }
                    job.outputs = job_outputs(entry, &job.plan.graph)?;
                    job.state = "cancelled";
                    job.error = None;
                    return Ok(true);
                }
                job.outputs = job_outputs(entry, &job.plan.graph)?;
                job.state = "failed";
                let diagnostic = messages
                    .iter()
                    .find(|m| m[0] == "execution_error")
                    .map(|m| {
                        let node = m[1]["node_id"].as_str().unwrap_or("unknown");
                        let node_type = m[1]["node_type"].as_str().unwrap_or("unknown");
                        // Loader failures only name the node type; the compiled graph knows the model file.
                        let loader = [
                            "CLIPLoader",
                            "DualCLIPLoader",
                            "UNETLoader",
                            "UnetLoaderGGUF",
                            "VAELoader",
                            "CheckpointLoaderSimple",
                            "UpscaleModelLoader",
                            "FrameInterpolationModelLoader",
                        ]
                        .contains(&node_type);
                        let inputs: Vec<&str> = loader
                            .then(|| job.plan.graph.get(node))
                            .flatten()
                            .and_then(|n| n["inputs"].as_object())
                            .map(|i| i.values().filter_map(Value::as_str).take(3).collect())
                            .unwrap_or_default();
                        format!(
                            "node {} ({}): {}: {}{}",
                            node,
                            node_type,
                            m[1]["exception_type"].as_str().unwrap_or("Error"),
                            m[1]["exception_message"]
                                .as_str()
                                .unwrap_or("Backend execution failed"),
                            if inputs.is_empty() {
                                String::new()
                            } else {
                                format!(" [{}]", inputs.join(", "))
                            }
                        )
                    })
                    .unwrap_or_else(|| "Backend reported diagnostic execution error".into());
                job.error = Some(
                    bounded(&diagnostic.replace(['\r', '\n'], " "))
                        .trim()
                        .to_owned(),
                );
                return Ok(true);
            }
            Some("success") if completed => {
                if job.plan.graph.get("TR").is_some() {
                    job.transition = Some(transition_output(entry)?);
                    job.state = "succeeded";
                    job.error = None;
                    maybe_free_after_render(&job.plan.base);
                    maybe_reload_llm_after_render(job);
                    return Ok(true);
                }
                let images = job_outputs(entry, &job.plan.graph)?;
                if images.is_empty() {
                    return Err("Completed history has no diagnostic image output".into());
                }
                if job.plan.graph.get("B7").is_some()
                    && !["original", "processed"].iter().all(|role| {
                        images.iter().any(|o| {
                            o["role"] == *role
                                && (!matches!(
                                    job.plan.graph["7"]["class_type"].as_str(),
                                    Some(
                                        "DaSiWa_EnhancedVideoCombine"
                                            | "DEAS_H3StreamVideoSave"
                                            | "DEAS_LTXStreamVideoSave"
                                            | "DEAS_LTX25StreamVideoSave"
                                            | "DEAS_WanStreamVideoSave"
                                            | "DEAS_H3FaceRefineStreamSave"
                                            | "DEAS_H3FaceRefineSave"
                                            | "DEAS_VideoPostStreamSave"
                                    )
                                ) || o["format"]
                                    .as_str()
                                    .is_some_and(|f| f.starts_with("video/")))
                        })
                    })
                {
                    job.outputs = images;
                    job.state = "failed";
                    job.error = Some("Completed history is missing a paired image output".into());
                    return Ok(true);
                }
                job.outputs = images;
                job.state = "succeeded";
                job.error = None;
                maybe_free_after_render(&job.plan.base);
                maybe_reload_llm_after_render(job);
                return Ok(true);
            }
            Some("success") => {}
            _ => return Err("Malformed history execution status".into()),
        }
    }
    let queue = get(&client, &job.plan.base, "queue").await?;
    let mut found = None;
    for (field, state) in [("queue_running", "running"), ("queue_pending", "queued")] {
        let entries = queue[field].as_array().ok_or("Malformed backend queue")?;
        for tuple in entries {
            if tuple.get(1).and_then(Value::as_str) == job.prompt_id.as_deref() {
                correlate(tuple, job)?;
                if found.is_some() {
                    return Err("Duplicate prompt ID in backend queue".into());
                }
                found = Some(state);
            }
        }
    }
    let Some(state) = found else { return Ok(false) };
    job.state = state;
    job.error = None;
    job.outputs.clear();
    Ok(true)
}

#[tauri::command]
pub async fn native_job_prepare(
    state: tauri::State<'_, Jobs>,
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    intent: Value,
) -> Result<Value, String> {
    let roots = LocalModels::owned(&engine, &base_url);
    let input_root = engine.backend.status().input_root;
    state
        .prepare_with_models(base_url, intent, roots, input_root.as_deref())
        .await
}
#[tauri::command]
pub async fn native_job_submit(
    state: tauri::State<'_, Jobs>,
    engine: tauri::State<'_, crate::install::Engine>,
    plan_id: String,
    confirmed: bool,
) -> Result<Value, String> {
    {
        let mut session = state.lock()?;
        if let Some(plan) = session
            .plan
            .as_mut()
            .filter(|p| p.id == plan_id && !p.consumed)
        {
            plan.media_root =
                job_outputs::MediaRoot::for_intent(&engine, plan.base.as_str(), &plan.intent);
        }
    }
    // The in-app LLM cycle word's enforcement: with the word ON the chat LLM is
    // unloaded off this PC's card BEFORE the render lands, so the picture gets the
    // VRAM. Awaited, never erroring: `free_llm` answers `Freed{skipped}` for
    // remote/local/absent, and the word OFF is a silent no-op. Gated on `confirmed`
    // and the cycle fence so a refused or cycle-owned submit never unloads for nothing.
    crate::jobs::gate_llm_cycle_for_submit(confirmed, Some(&engine)).await;
    // The reload leg's root: stamp the approved environment's root on the session so
    // the Job built at submit carries it (the reload-after-render seam reads it).
    crate::jobs::note_llm_root(&state, Some(&engine));
    state.submit(plan_id, confirmed).await
}
#[tauri::command]
pub async fn native_job_status(
    state: tauri::State<'_, Jobs>,
    job_id: String,
) -> Result<Value, String> {
    state.status_for(job_id).await
}

/// Read the last native session job without contacting or adopting a backend.
#[tauri::command]
pub fn native_job_current(state: tauri::State<'_, Jobs>) -> Result<Value, String> {
    state.current()
}

/// Store a per-run PNG the app produced (inpaint mask, flattened painted layer, edited composite, an
/// Auto Refine pass source) in the backend's TEMP folder under a fresh name and answer
/// `deas-masks/<uuid>.png [temp]`. Only user-picked files belong in the input folder (as in ComfyUI,
/// where generated scratch goes to temp); ComfyUI clears its temp folder when it starts. `input: true`
/// keeps the input-folder placement for a reader that resolves input-relative names only (the H3
/// Director's timeline in a RefMod still).
#[tauri::command]
pub async fn native_mask_upload(
    base_url: String,
    png: Vec<u8>,
    input: Option<bool>,
) -> Result<String, String> {
    if input == Some(true) {
        return input_mask_upload(base_url, png).await;
    }
    check_mask_png(&png)?;
    upload(&base_url, "temp", MASK_FOLDER, "", "png", png)
        .await
        .map(|name| format!("{name}{TEMP_SUFFIX}"))
}

/// The Agent API's explicit mask upload: an uploaded file the caller names later, so it stays in
/// the input plane (`deas-masks/<uuid>.png`) where the agent inventory lists it.
pub(crate) async fn input_mask_upload(base_url: String, png: Vec<u8>) -> Result<String, String> {
    check_mask_png(&png)?;
    upload(&base_url, "input", MASK_FOLDER, "", "png", png).await
}

fn check_mask_png(png: &[u8]) -> Result<(), String> {
    if png.len() > 64 << 20 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Mask must be a PNG of at most 64 MiB".into());
    }
    Ok(())
}

const INPUT_FOLDER: &str = "deas-inputs";

/// One latent-grid cell: `VAEEncode`/`EmptyLatentImage` divide pixels by 8, so nothing
/// below 8 can exist on the grid. The generic floor and the fallback when no family
/// names its own grid (PLAN D-15).
pub(crate) const LATENT_GRID: u64 = 8;
/// The canvas floor both arms enforce: 8 is the true floor — one latent-grid cell
/// (`VAEEncode`/`EmptyLatentImage` divide pixels by 8, so a 1x1 canvas cannot exist
/// on the grid). Raised from the historical 64 by the resolution-sanity ruling: the
/// 64 floor was habit, not a law, and every wall (door, compile, refine, crop target,
/// upload) now carries 8 while the %8 alignment, the 8192 edge and the 16.7M product
/// stay exactly where they were.
pub(crate) const CANVAS_MIN: u64 = LATENT_GRID;
/// The canvas edge ceiling (both arms, both walls): 8192 px.
pub(crate) const MAX_CANVAS_EDGE: u64 = 8192;
/// The canvas pixel-product ceiling (both arms, both walls): 16,777,216 px.
pub(crate) const MAX_CANVAS_PIXELS: u64 = 16_777_216;

/// The canvas edge law as one predicate: an integer edge in 8..=8192 aligned to 8.
pub(crate) fn canvas_edge_ok(edge: u64) -> bool {
    (CANVAS_MIN..=MAX_CANVAS_EDGE).contains(&edge) && edge.is_multiple_of(8)
}

/// The canvas product law as one predicate.
pub(crate) fn canvas_pixels_ok(width: u64, height: u64) -> bool {
    width.saturating_mul(height) <= MAX_CANVAS_PIXELS
}

/// The family half of the canvas law (PLAN D-15). The generic wall refuses an edge that
/// is not aligned to one latent cell; the FAMILY plugin (`multiple`) names the grid that
/// model's latents actually sit on — 16 for anima and 22 more, 32 for MiniMax H3 and
/// LTX-2, 64 for SDXL. An anima canvas of 24x24 passes the generic 8-alignment and the
/// model then pads/rounds it internally, which is the class DEAS refuses instead of
/// shipping. `grid` comes from [`crate::model_families::canvas_grid`], so an unnamed or
/// grid-less family answers [`LATENT_GRID`] and this predicate is inert for it — no
/// invented constraint, ever.
///
/// Answers the refusal word naming the field, the offending value and the family grid;
/// `None` when the edge sits on the grid.
pub(crate) fn family_grid_refusal(
    field: &str,
    edge: u64,
    grid: u64,
    family: &str,
) -> Option<String> {
    (grid > LATENT_GRID && !edge.is_multiple_of(grid)).then(|| {
        format!(
            "Invalid {field} {edge}: {family} pictures sit on a {grid}-pixel canvas grid, so {field} must be a multiple of {grid}"
        )
    })
}

/// The canvas named to the model's conditioning nodes: the row's own size, or beside an
/// `inpaintCrop` the source size rounded up to the grid (the source itself may be any size).
fn conditioning_canvas(i: &Value) -> (Value, Value) {
    if i.get("inpaintCrop").is_none() {
        return (i["width"].clone(), i["height"].clone());
    }
    let family = i["family"]
        .as_str()
        .or_else(|| i["diffusion"]["family"].as_str());
    let mut grid = crate::model_families::canvas_grid(family);
    if i["diffusion"]["clipType"] == "moss_image" {
        grid = grid.max(crate::model_families::image_multiple("moss_image").unwrap_or(LATENT_GRID));
    }
    if i["nativeImageReference"]["method"] == "qwen-image-2.1" {
        grid = grid.max(32);
    }
    let up = |key: &str| {
        i[key]
            .as_u64()
            .filter(|n| *n <= MAX_CANVAS_EDGE)
            .map_or_else(|| i[key].clone(), |n| json!(n.next_multiple_of(grid)))
    };
    (up("width"), up("height"))
}

/// Every value an intent turns into a picture canvas, so both walls walk the SAME set:
/// the latent itself, the refine pass's own canvas, an explicit input resize (the dims
/// `VAEEncode` will encode), and an inpaint crop target. Beside a crop, `width`/`height` are the
/// source picture's own size: nothing is rendered at them, so they are no canvas.
pub(crate) fn canvas_fields(object: &Value) -> [(&'static str, Option<u64>); 8] {
    let edge = |key: &str| {
        object
            .get("inpaintCrop")
            .is_none()
            .then(|| object[key].as_u64())
            .flatten()
    };
    [
        ("width", edge("width")),
        ("height", edge("height")),
        (
            "refine.width",
            object.get("refine").and_then(|r| r["width"].as_u64()),
        ),
        (
            "refine.height",
            object.get("refine").and_then(|r| r["height"].as_u64()),
        ),
        (
            "inputResize.width",
            object.get("inputResize").and_then(|r| r["width"].as_u64()),
        ),
        (
            "inputResize.height",
            object.get("inputResize").and_then(|r| r["height"].as_u64()),
        ),
        (
            "inpaintCrop.targetWidth",
            object
                .get("inpaintCrop")
                .and_then(|c| c["targetWidth"].as_u64()),
        ),
        (
            "inpaintCrop.targetHeight",
            object
                .get("inpaintCrop")
                .and_then(|c| c["targetHeight"].as_u64()),
        ),
    ]
}

/// The header dims of a PNG or WebP, read from a small head window (no decode):
/// PNG from the IHDR length prefix + `IHDR` tag (4-byte BE width/height follow the
/// tag); WebP per its variant — VP8 (lossy) past the 10-byte frame tag, VP8L
/// (lossless) as the 14-bit minus-1 codes right after the `0x2f` signature, and
/// VP8X (extended) as the documented 24-bit LE minus-1 canvas codes at the chunk-body
/// offsets 4..7 and 7..10 (file offsets 24/27 with the standard 12-byte RIFF header
/// and 16-byte VP8X chunk). JPEG/GIF carry no cheap shared parse and the sniffer
/// never classes them, so they answer `None` (silently out of the pixel law).
pub(crate) fn image_header_dims(head: &[u8]) -> Option<(u64, u64)> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        let ihdr = head.get(12..16)? == b"IHDR";
        if !ihdr {
            return None;
        }
        let width = u32::from_be_bytes(head.get(16..20)?.try_into().ok()?) as u64;
        let height = u32::from_be_bytes(head.get(20..24)?.try_into().ok()?) as u64;
        return Some((width, height));
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP") {
        let fourcc = head.get(12..16)?;
        if fourcc == b"VP8X" {
            let code = |range: std::ops::Range<usize>| {
                let b = head.get(range)?;
                Some(u32::from_le_bytes([b[0], b[1], b[2], 0]) as u64 + 1)
            };
            return Some((code(24..27)?, code(27..30)?));
        }
        if fourcc == b"VP8 " {
            // The 10-byte VP8 bitstream header sits at body offset 6 (4-byte fourcc
            // + 4-byte chunk length) plus the variable frame tag; the sync triplet
            // `9d 01 2a` anchors the 16-bit LE dims right after it.
            let window = head.get(16..head.len().min(64))?;
            let at = window.windows(3).position(|w| w == [0x9d, 0x01, 0x2a])?;
            let dims = window.get(at + 3..at + 7)?;
            let width = u16::from_le_bytes([dims[0], dims[1]]) as u64 & 0x3fff;
            let height = u16::from_le_bytes([dims[2], dims[3]]) as u64 & 0x3fff;
            return Some((width, height));
        }
        if fourcc == b"VP8L" && head.get(20) == Some(&0x2f) {
            // Simple format: 14-bit (width-1) then 14-bit (height-1), little-endian
            // bit-packed right after the 1-byte signature.
            let b = head.get(21..26)?;
            let bits = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], 0, 0, 0]);
            let width = (bits & 0x3fff) + 1;
            let height = ((bits >> 14) & 0x3fff) + 1;
            return Some((width, height));
        }
        return None;
    }
    None
}

/// Read only the head window of a file (the header-dims law never decodes a body).
fn read_head(path: &std::path::Path, limit: usize) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).ok()?;
    let mut buffer = vec![0u8; limit];
    let read = file.read(&mut buffer).ok()?;
    buffer.truncate(read);
    Some(buffer)
}

/// The i2i canvas law at the compile wall (the door's mirror rides `fill_plane`):
/// an image intent that encodes an `inputImage` WITHOUT `inputResize` or
/// `inpaintCrop` renders at the INPUT's own dims, so legal dials are not enough —
/// the placed file's header dims must obey the canvas law. The check is inert (Ok)
/// when no input root is derivable, the name is a bracketed stock source
/// (`[output]`/`[temp]`, whose files sit outside the input root), or the file or
/// its header is unreadable — the stock existence laws refuse those paths, and a
/// headerless format carries no cheap dims. `Err` shapes match the compile-side
/// refusals ("Invalid ..." / "... pixel limit exceeded").
pub(crate) fn check_input_canvas(
    input_root: Option<&std::path::Path>,
    intent: &Value,
) -> Result<(), String> {
    let Some(name) = intent["inputImage"].as_str() else {
        return Ok(());
    };
    if name.contains('[')
        || intent.get("inputResize").is_some()
        || intent.get("inpaintCrop").is_some()
    {
        return Ok(());
    }
    if !model_name(name) {
        return Ok(()); // the name grammar is compile's own law, refused there
    }
    let Some(root) = input_root else {
        return Ok(());
    };
    let head = match read_head(&root.join(name), 64) {
        Some(head) => head,
        None => return Ok(()), // absent/unreadable: the stock existence law owns it
    };
    let Some((width, height)) = image_header_dims(&head) else {
        return Ok(());
    };
    for (field, edge) in [("width", width), ("height", height)] {
        // ComfyUI crops a picture to the grid of the VAE before it encodes it, and the intent already names that
        // size. So only the rounded edge has to fit: most photos are not divisible by 8.
        if !canvas_edge_ok(edge - edge % 8) {
            return Err(format!(
                "Invalid inputImage canvas {field}: the placed input reads {width}x{height} and both sides must be 8 to 8192 pixels (i2i renders at the input's own dims)"
            ));
        }
    }
    crate::exact_size::source_fits(intent, (width, height))?;
    if !canvas_pixels_ok(width, height) {
        return Err(format!(
            "Input pixel limit exceeded: the placed input reads {width}x{height} against the 16.7M canvas law (the stock pixel limit)"
        ));
    }
    Ok(())
}

// NOTE: the compile-side input root is threaded into `prepare_with_models` from the
// running owned backend's snapshotted `--input-directory` argv (exactly what
// `LoadImage` resolves input names against); `None` (no owned backend, test seams)
// leaves the i2i canvas wall inert.

/// Kind and extension of a reference file by its magic bytes: images (PNG/JPEG/WebP), videos (MP4/MOV, WebM/MKV)
/// and audio (WAV, MP3, FLAC, Ogg, M4A). Anything else is refused.
pub(crate) fn sniff_media(head: &[u8]) -> Option<(&'static str, &'static str)> {
    let at = |i: usize, m: &[u8]| head.get(i..i + m.len()) == Some(m);
    Some(if at(0, b"\x89PNG\r\n\x1a\n") {
        ("image", "png")
    } else if at(0, b"\xff\xd8\xff") {
        ("image", "jpg")
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        ("image", "webp")
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        ("audio", "wav")
    } else if at(4, b"ftyp") {
        match head.get(8..12) {
            Some(b"M4A ") => ("audio", "m4a"),
            Some(b"qt  ") => ("video", "mov"),
            _ => ("video", "mp4"),
        }
    } else if at(0, b"\x1a\x45\xdf\xa3") {
        // EBML: the DocType string sits in the first header bytes.
        if head.windows(4).any(|w| w == b"webm") {
            ("video", "webm")
        } else {
            ("video", "mkv")
        }
    } else if at(0, b"ID3") || (head.len() > 1 && head[0] == 0xff && head[1] & 0xe0 == 0xe0) {
        ("audio", "mp3")
    } else if at(0, b"fLaC") {
        ("audio", "flac")
    } else if at(0, b"OggS") {
        ("audio", "ogg")
    } else {
        return None;
    })
}

/// Copy a reference file the user picked in the media dock into the backend's input folder (the H3 Director
/// and core `LoadVideo` resolve input-folder names only). Images/audio go to `deas-inputs/` under their content
/// hash (#89: the same file re-picked for the next run reuses the one backend copy instead of minting a UUID per
/// generation attempt); videos to the input root as `deas-input-<uuid>.<ext>`, because core `LoadVideo` lists
/// top-level input files only and the root plane keeps its own naming law (LEG M17a: sibling over refactor).
#[tauri::command]
pub async fn native_input_upload(base_url: String, path: String) -> Result<String, String> {
    upload_input(&base_url, &path, false)
        .await
        .inspect_err(|_| h3_session_failure("", H3SessionFailure::InputUpload))
}

/// Explicit OS selection authorizes upload only, never video preparation or generation.
#[tauri::command]
pub async fn native_h3_video_upload(base_url: String) -> Result<Option<String>, String> {
    crate::validate_base_url(&base_url)
        .inspect_err(|_| h3_session_failure("", H3SessionFailure::InputUpload))?;
    let selected = rfd::AsyncFileDialog::new()
        .set_title("DEAS — Upload local video")
        .add_filter("Video", &["mp4", "mov", "webm", "mkv"])
        .pick_file()
        .await;
    selected_video_upload(&base_url, selected.map(|file| file.path().to_owned())).await
}

async fn selected_video_upload(
    base_url: &str,
    path: Option<std::path::PathBuf>,
) -> Result<Option<String>, String> {
    let Some(path) = path else { return Ok(None) };
    let result = async {
        let path = path.to_str().ok_or("Video path must be UTF-8")?;
        upload_input(base_url, path, true).await.map(Some)
    }
    .await;
    result.inspect_err(|_| h3_session_failure("", H3SessionFailure::InputUpload))
}

pub(crate) async fn upload_input(
    base_url: &str,
    path: &str,
    video_only: bool,
) -> Result<String, String> {
    crate::validate_base_url(base_url)?;
    let mut file = std::fs::File::open(path).map_err(|_| "Reference file unreadable")?;
    let meta = file.metadata().map_err(|_| "Reference file not found")?;
    if !meta.is_file() {
        return Err("Reference must be a regular file".into());
    }
    let mut head = [0u8; 64];
    let n = std::io::Read::read(&mut file, &mut head).map_err(|_| "Reference file unreadable")?;
    let (kind, ext) = sniff_media(&head[..n])
        .ok_or("Reference must be a PNG, JPEG or WebP image, an MP4/MOV/WebM/MKV video or WAV/MP3/FLAC/Ogg/M4A audio")?;
    if video_only && kind != "video" {
        return Err("Reference must be an MP4/MOV/WebM/MKV video".into());
    }
    // shortcut: the whole file is held in memory for the multipart body; stream it if larger references are needed.
    let limit: u64 = if kind == "image" {
        UPLOAD_IMAGE_LIMIT_MIB << 20
    } else {
        UPLOAD_VIDEO_LIMIT_MIB << 20
    };
    if meta.len() > limit {
        return Err(format!(
            "Reference must be a file of at most {} MiB",
            limit >> 20
        ));
    }
    // Issue #92: ComfyUI answers any body above its own `--max-upload-size` with a bare HTTP 413. A
    // reference that cannot fit the stock 100 MB law asks the backend its real ceiling first, so the
    // refusal names both sizes instead of uploading a body that is already doomed; endpoints without
    // `/features` keep the ComfyUI default.
    if meta.len() > BACKEND_DEFAULT_UPLOAD_MIB << 20 {
        let ceiling = upload_cap(base_url)
            .await
            .unwrap_or(BACKEND_DEFAULT_UPLOAD_MIB << 20);
        if meta.len().saturating_add(UPLOAD_FRAMING_BYTES) > ceiling {
            return Err(too_large_error(meta.len(), Some(ceiling)));
        }
    }
    use std::io::{Read, Seek};
    file.rewind().map_err(|_| "Reference file unreadable")?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Reference file unreadable")?;
    if bytes.len() as u64 > limit {
        return Err("Reference exceeds upload size limit".into());
    }
    if kind == "video" {
        upload(base_url, "input", "", "deas-input-", ext, bytes).await
    } else {
        let name = content_addressed_name(&bytes, ext);
        let (name, folder) = upload_scoped(base_url, bytes, ext, INPUT_FOLDER, &name).await?;
        Ok(format!("{folder}/{name}"))
    }
}

/// ComfyUI's stock `--max-upload-size` (MiB, `comfy/cli_args.py`); aiohttp rejects larger request bodies
/// with 413 before `/upload/image` runs. Measured against the owned backend's aiohttp: a 150 MiB multipart
/// body answers `413 Maximum request body size 104857600 exceeded`.
const BACKEND_DEFAULT_UPLOAD_MIB: u64 = 100;
/// Multipart boundaries and form fields around the file bytes.
const UPLOAD_FRAMING_BYTES: u64 = 4096;

/// The backend's real request-body ceiling in bytes: `GET /features` publishes `max_upload_size`
/// (`ComfyUI/server.py`, `comfy_api/feature_flags.py`). `None` when the endpoint is old or unreachable.
async fn upload_cap(base_url: &str) -> Option<u64> {
    let base = crate::validate_base_url(base_url).ok()?;
    let client = client().ok()?;
    let value = get(&client, &base, "features").await.ok()?;
    published_upload_cap(&value)
}

/// `max_upload_size` arrives as a JSON number in either form: the flag is `type=float` in ComfyUI's
/// parser, so the owned backend started with `--max-upload-size 528` answers `553648128.0`, while an
/// untouched backend answers the integer `104857600` (both measured with the owned environment's own
/// `server.py` + `feature_flags`). Reading only the integer form would have thrown a working backend's
/// real ceiling away and refused a reference it accepts.
fn published_upload_cap(features: &Value) -> Option<u64> {
    let bytes = features["max_upload_size"].as_f64()?;
    (bytes.is_finite() && bytes >= 1.0).then_some(bytes as u64)
}

/// The honest refusal for an oversized reference: the two sizes and what the user can do about them.
/// A 413 that arrived without a readable `max_upload_size` names only the file and the knob.
fn too_large_error(size: u64, cap: Option<u64>) -> String {
    let ceiling = cap.map_or_else(
        || "its declared limit".to_owned(),
        |cap| format!("{} MiB", cap >> 20),
    );
    format!(
        "UPLOAD_TOO_LARGE: this file is {} MiB but the backend accepts request bodies of at most {ceiling} (ComfyUI --max-upload-size). A clip that already lives in the backend's own folders is placed without uploading; otherwise trim the clip or raise --max-upload-size.",
        size >> 20
    )
}
/// The `deas-inputs/` name of a reference is the hash of its bytes (#89). ComfyUI's upload law keeps an
/// existing file whose content hash matches, so uploading the same picture again returns the same file; and
/// because a hash name cannot be produced by different bytes, the backend's ` (N)` rename loop is never
/// entered. UUID-per-call naming left one copy of every reference behind per generation attempt.
fn content_addressed_name(bytes: &[u8], ext: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}.{ext}", Sha256::digest(bytes))
}

async fn upload(
    base_url: &str,
    kind: &str,
    folder: &str,
    prefix: &str,
    ext: &str,
    bytes: Vec<u8>,
) -> Result<String, String> {
    let base = crate::validate_base_url(base_url)?;
    let name = format!("{prefix}{}.{ext}", uuid::Uuid::new_v4());
    let boundary = format!("deas-{}", uuid::Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(bytes.len() + 512);
    for (field, value) in [
        ("subfolder", folder),
        ("type", kind),
        ("overwrite", "false"),
    ] {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend(&bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    let url = base
        .join("api/upload/image")
        .map_err(|_| "Invalid native job endpoint")?;
    let request_bytes = body.len() as u64;
    let mut response = client()?
        .post(url)
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .map_err(|_| "Upload failed")?;
    let status = response.status();
    if response
        .content_length()
        .is_some_and(|n| n > RESPONSE_LIMIT as u64)
    {
        return Err("Upload response size limit exceeded".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Upload response interrupted")?
    {
        if chunk.len() > RESPONSE_LIMIT - bytes.len() {
            return Err("Upload response size limit exceeded".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    if !status.is_success()
        || value["name"] != name.as_str()
        || value["subfolder"] != folder
        || value["type"]
            .as_str()
            .is_some_and(|answered| answered != kind)
    {
        // A cap the pre-flight could not see (an endpoint that hides or changed --max-upload-size, #92).
        if status == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
            return Err(too_large_error(request_bytes, None));
        }
        return Err(format!("Upload rejected (HTTP {status})"));
    }
    Ok(if folder.is_empty() {
        name
    } else {
        format!("{folder}/{name}")
    })
}

/// LEG M17a fence (owner ruling E22, API-DESIGN.md): place an EXPLICIT name inside a
/// subfolder of the input plane through the same multipart law as `upload`
/// (`type=input`, `overwrite=false` kept). `subfolder` is backend-relative - the agent
/// plane composes the `deas-inputs/...` prefix - and the backend creates missing
/// folders on demand behind its normpath/commonpath containment (server.py
/// `/upload/image`). Collision law (same server): an identical hash keeps the existing
/// file, different bytes walk the ` (N)` rename loop, so the answer is the BACKEND's
/// final `(name, subfolder)` pair, not necessarily the requested one. Root uploads keep
/// `upload`'s uuid-mint law untouched; this sibling duplicates the machinery
/// deliberately so the stock fn is never edited (LEG M17a ruling: sibling over refactor).
pub(crate) async fn upload_scoped(
    base_url: &str,
    bytes: Vec<u8>,
    ext: &str,
    subfolder: &str,
    name: &str,
) -> Result<(String, String), String> {
    let base = crate::validate_base_url(base_url)?;
    if !model_name(&format!("{subfolder}/{name}")) {
        return Err("Scoped upload placement is not a portable input identifier".into());
    }
    let boundary = format!("deas-{}", uuid::Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(bytes.len() + 512);
    for (field, value) in [
        ("subfolder", subfolder),
        ("type", "input"),
        ("overwrite", "false"),
    ] {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{value}\r\n").as_bytes());
    }
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend(&bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    let url = base
        .join("api/upload/image")
        .map_err(|_| "Invalid native job endpoint")?;
    let request_bytes = body.len() as u64;
    let mut response = client()?
        .post(url)
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .map_err(|_| "Upload failed")?;
    let status = response.status();
    if response
        .content_length()
        .is_some_and(|n| n > RESPONSE_LIMIT as u64)
    {
        return Err("Upload response size limit exceeded".into());
    }
    let mut response_bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Upload response interrupted")?
    {
        if chunk.len() > RESPONSE_LIMIT - response_bytes.len() {
            return Err("Upload response size limit exceeded".into());
        }
        response_bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&response_bytes).unwrap_or_default();
    if !status.is_success() || value["subfolder"] != subfolder {
        if status == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
            return Err(too_large_error(request_bytes, None));
        }
        return Err(format!("Upload rejected (HTTP {status})"));
    }
    let final_name = value["name"].as_str().unwrap_or_default();
    if final_name != name && !collision_variant(final_name, name, ext) {
        return Err("Upload response placement is inconsistent".into());
    }
    Ok((final_name.to_owned(), subfolder.to_owned()))
}

/// True when `final_name` is exactly the backend's ` (N)` rename-loop variant of
/// `name` (server.py collision loop mints `{stem} ({i}){extension}`): the only form
/// a scoped upload answer may take when it is not the requested name verbatim.
fn collision_variant(final_name: &str, name: &str, ext: &str) -> bool {
    let suffix = format!(".{ext}");
    let stem = name.strip_suffix(suffix.as_str()).unwrap_or(name);
    let looped = final_name
        .strip_prefix(stem)
        .and_then(|rest| rest.strip_suffix(suffix.as_str()))
        .unwrap_or_default();
    let digits = looped
        .strip_prefix(" (")
        .and_then(|rest| rest.strip_suffix(')'));
    digits.is_some_and(|digits| {
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Probe/hash an existing input-relative video; backend owns source identity and later VAE import.
#[tauri::command]
pub async fn native_h3_video_prepare(base_url: String, filename: String) -> Result<Value, String> {
    let result = async {
        if filename.is_empty()
            || filename.len() > 4096
            || filename
                .chars()
                .any(|c| c.is_control() || "\\:".contains(c))
            || filename
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
            || ["[output]", "[temp]"]
                .iter()
                .any(|s| filename.trim_end().ends_with(s))
        {
            return Err("Invalid input-relative video filename".into());
        }
        let base = crate::validate_base_url(&base_url)?;
        // Hashing twice plus a bounded PyAV probe can exceed the normal diagnostic deadline.
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(180))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .build()
            .map_err(|_| "Could not create video preparation HTTP client")?;
        let (status, v) = request(
            &client,
            &base,
            "df_h3_continuity/video",
            Some(json!({"filename":filename})),
        )
        .await?;
        if !status.is_success() {
            return Err(format!("Video preparation endpoint returned HTTP {status}"));
        }
        if v["filename"] != filename
            || v["kind"] != "video"
            || !["clip_id", "sha256"]
                .iter()
                .all(|k| v[*k].as_str().is_some_and(h3_source_id))
            || !["width", "height"].iter().all(|k| h3_video_edge(&v[*k]))
            || !["fps", "seconds"]
                .iter()
                .all(|k| v[*k].as_f64().is_some_and(|n| n.is_finite() && n > 0.0))
            || !v["has_audio"].is_boolean()
        {
            return Err("Malformed video preparation response".into());
        }
        Ok(
            json!({"sourceId":v["clip_id"],"filename":filename,"sha256":v["sha256"],
            "width":v["width"],"height":v["height"],"fps":v["fps"].as_f64(),
            "seconds":v["seconds"].as_f64(),"hasAudio":v["has_audio"]}),
        )
    }
    .await;
    result.inspect_err(|_| h3_session_failure("", H3SessionFailure::VideoPrepare))
}

fn h3_source_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn h3_video_edge(v: &Value) -> bool {
    v.as_u64().is_some_and(|n| (1..=65536).contains(&n))
}

#[derive(Clone, Copy)]
enum H3SessionFailure {
    InvalidSession,
    InvalidEndpoint,
    Request,
    Shape,
    VideoPrepare,
    InputUpload,
}

fn h3_session_failure(session: &str, cause: H3SessionFailure) {
    // One fixed slot per cause, not per untrusted session or endpoint.
    static LAST: Mutex<[(Option<std::time::Instant>, u64); 6]> = Mutex::new([(None, 0); 6]);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (at, repeats) = &mut last[cause as usize];
    let recurring = at.is_some_and(|at| at.elapsed() < Duration::from_secs(60));
    if recurring {
        *repeats = repeats.saturating_add(1);
        if *repeats != 1 {
            return;
        }
    } else {
        *at = Some(std::time::Instant::now());
    }
    let diagnostic = match cause {
        H3SessionFailure::InvalidSession => "WARN: H3 continuity session-list: invalid session",
        H3SessionFailure::InvalidEndpoint => {
            "WARN: H3 continuity session-list: invalid backend endpoint"
        }
        H3SessionFailure::Request => "ERROR: H3 continuity session-list: backend request failed",
        H3SessionFailure::Shape => "ERROR: H3 continuity session-list: malformed response",
        H3SessionFailure::VideoPrepare => "ERROR: H3 continuity video-prepare: preparation failed",
        H3SessionFailure::InputUpload => "ERROR: Native input-upload: validation or upload failed",
    };
    let correlation = if crate::jobs_video::continuity_id(session) {
        format!("; session={session}")
    } else {
        String::new()
    };
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "{diagnostic}{correlation}; repeated={repeats} (further repeats limited to once per minute)"
        ),
    );
    if !recurring {
        *repeats = 0;
    }
}

/// Read-only list of the DaSiWa H3 continuity clips of one session (`clip_id`, `parent`, `frames`, `export`),
/// so the continuity planner can pin the clip a finished step produced.
#[tauri::command]
pub async fn native_h3_session(base_url: String, session: String) -> Result<Value, String> {
    read_continuity_session(base_url, session, "df_h3_continuity").await
}

/// The LTX counterpart of `native_h3_session` (`df_ltx_continuity`, same listing shape; no imported-video sources).
#[tauri::command]
pub async fn native_ltx_session(base_url: String, session: String) -> Result<Value, String> {
    read_continuity_session(base_url, session, "df_ltx_continuity").await
}

async fn read_continuity_session(
    base_url: String,
    session: String,
    route: &str,
) -> Result<Value, String> {
    if !crate::jobs_video::continuity_id(&session) {
        h3_session_failure(&session, H3SessionFailure::InvalidSession);
        return Err("Invalid continuity session".into());
    }
    let base = crate::validate_base_url(&base_url)
        .inspect_err(|_| h3_session_failure(&session, H3SessionFailure::InvalidEndpoint))?;
    let value = get(
        &client().inspect_err(|_| h3_session_failure(&session, H3SessionFailure::Request))?,
        &base,
        &format!("{route}/session/{session}"),
    )
    .await
    .inspect_err(|_| h3_session_failure(&session, H3SessionFailure::Request))?;
    let clips = value["clips"]
        .as_array()
        .ok_or("Malformed continuity session")
        .inspect_err(|_| h3_session_failure(&session, H3SessionFailure::Shape))?
        .iter()
        .take(200)
        .filter(|c| c["clip_id"].as_str().is_some_and(crate::jobs_video::continuity_id))
        .map(|c| {
            let mut clip = json!({"clipId":c["clip_id"],"parent":c["parent_id"].as_str().filter(|p| crate::jobs_video::continuity_id(p)),
                "frames":c["frames"].as_u64(),"completed":c["completed_ns"].as_u64().unwrap_or(0),
                "export":c["export"].as_object().filter(|e| e["filename"].as_str().is_some_and(|f| safe_path(f, false))).map(|e| {
                    let mut file = json!({"filename":e["filename"],"subfolder":e["subfolder"].as_str().unwrap_or(""),"type":e["type"]});
                    // Which frames of the timeline the file holds, for joining the exports of a chain.
                    if let (Some("full" | "segment"), Some(start), Some(count)) = (e.get("kind").and_then(Value::as_str), e.get("start_frame").and_then(Value::as_u64), e.get("frames").and_then(Value::as_u64)) {
                        file["startFrame"] = json!(start);
                        file["frames"] = json!(count);
                    }
                    file
                })});
            // The checkpoint's own continuity family: a chain continues inside it and cannot switch (issue #87). Kept
            // out of the row when the pack did not report one, so older listings keep the shape the UI already knows.
            if let Some(family) = c["mode_family"].as_str().filter(|m| ["fl2va", "ref2va"].contains(m)) {
                clip["modeFamily"] = json!(family);
            }
            // What *Refine a saved clip* needs to name the clip and rebuild its text.
            if ["width", "height"].iter().all(|k| h3_video_edge(&c[*k])) {
                clip["width"] = c["width"].clone();
                clip["height"] = c["height"].clone();
            }
            if let Some(prompt) = c["prompt"].as_str().filter(|p| p.encode_utf16().count() <= 16384) {
                clip["prompt"] = json!(prompt);
            }
            if let Some(bytes) = c["latent_bytes"].as_u64() {
                clip["bytes"] = json!(bytes);
            }
            // ClipStore lists provenance at the clip root; its clip_id is the backend's VAE cache identity.
            let provenance = &c["provenance"];
            if provenance["kind"] == "imported_video"
                && provenance["source_video_id"].as_str().is_some_and(h3_source_id)
                && ["width", "height"].iter().all(|k| h3_video_edge(&c[*k]))
                && c["mode_family"].as_str().is_some_and(|m| ["fl2va", "ref2va"].contains(&m))
            {
                clip["importedVideo"] = json!({"sourceId":provenance["source_video_id"],
                    "width":c["width"],"height":c["height"],"modeFamily":c["mode_family"]});
            }
            clip
        })
        .collect::<Vec<_>>();
    Ok(
        json!({"latestId":value["latest_id"].as_str().filter(|l| crate::jobs_video::continuity_id(l)),"clips":clips}),
    )
}

/// Read-only DaSiWa RefMod library (`GET /dasiwa/refmods`, files in `models/refmods`): names, member kinds and
/// descriptions only, so the References tab can offer them; the Director loads the files itself at run time.
#[tauri::command]
pub async fn native_h3_refmods(base_url: String) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    Ok(refmod_entries(
        &get(&client()?, &base, "api/dasiwa/refmods").await?,
    ))
}

fn refmod_entries(v: &Value) -> Value {
    let kinds = ["image", "video", "audio"];
    v.as_array()
        .into_iter()
        .flatten()
        .take(500)
        .filter(|e| e["name"].as_str().is_some_and(model_name))
        .filter_map(|e| {
            let members: Vec<&str> = e["kinds"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .collect();
            (!members.is_empty()
                && members.len() <= 256
                && members.iter().all(|k| kinds.contains(k)))
            .then(|| {
                let description: String = e["description"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(2000)
                    .collect();
                let concept = e["concept"].as_str().filter(|c| refmod::CONCEPTS.contains(c));
                json!({"name":e["name"],"kinds":members,"description":description,"concept":concept.unwrap_or("generic")})
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
// Visibility widening only (same one-home move as `mod refmod` in this file, LEG M11):
// the agent plane's intent-truth harness reads the image arm's OWN fixtures
// (`h3_still_intent`) instead of re-typing them, so the stock fixture stays the single
// source of truth. No stock behaviour touched; the module is `cfg(test)`.
pub(crate) mod tests;
