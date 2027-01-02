//! Read-only core object_info diagnosis, not model-load or generation proof.

use serde_json::{json, Value};
use std::time::Duration;

const REQUIRED_NODES: [&str; 6] = [
    "CheckpointLoaderSimple",
    "CLIPTextEncode",
    "EmptyLatentImage",
    "KSampler",
    "VAEDecode",
    "SaveImage",
];
/// Image-to-image (`LoadImage`, `VAEEncode`), split diffusion-model loading and the DaSiWa
/// Civitai-metadata saver; their absence blocks only the recipe variant that needs them.
const OPTIONAL_NODES: [&str; 58] = [
    crate::overdrive::CACHE_NODE,
    crate::overdrive::SPARSE_NODE,
    crate::overdrive::GROW_NODE,
    "DisableNoise",
    crate::exact_size::NODE,
    crate::exact_size::SOURCE_NODE,
    "PreviewImage",
    // DEAS adapter (deas_ram_reserve.py): pre-stage RAM reserve; prepare inserts it only when listed.
    crate::ram_reserve::NODE,
    crate::ram_reserve::DECODE_NODE,
    crate::jobs::ANIMA_LORA_NODE,
    "DEAS_LyingSigmaSampler",
    "DEAS_ImagePostprocessGate",
    "DEAS_VideoPostprocessGate",
    "TextEncodeQwenImage21",
    crate::jobs::QWEN21_CACHE_NODE,
    "DEAS_ImagePromptEncode",
    "EmptyFlux2LatentImage",
    "SplitSigmas",
    "EmptySD3LatentImage",
    "ModelSamplingAuraFlow",
    "ConditioningZeroOut",
    "SkipLayerGuidanceDiTSimple",
    "LoraLoader",
    "CLIPVisionLoader",
    "CLIPVisionEncode",
    "unCLIPConditioning",
    crate::wildcard::NODE,
    "ImageScale",
    "ImagePadForOutpaint",
    "ImageCrop",
    "CropMask",
    "MaskToImage",
    "ImageToMask",
    "ImageBlur",
    // Inpaint mask and image layers.
    "LoadImageMask",
    "SetLatentNoiseMask",
    "ImageCompositeMasked",
    "LoadImage",
    "VAEEncode",
    // Model upscale (image-to-image source and refine pass).
    "UpscaleModelLoader",
    "ImageUpscaleWithModel",
    "UNETLoader",
    "UnetLoaderGGUF",
    "CLIPLoaderGGUF",
    "DualCLIPLoaderGGUF",
    "CLIPLoader",
    "VAELoader",
    "DaSiWa_MetadataImageSaver",
    "DaSiWa_MetadataConfig",
    "TextEncodeMageFlowEdit",
    "MiniMaxH3ImageConditioning",
    // PR13 stage 1 — regional prompting: the stock conditioning nodes the regions arm
    // emits (SetAreaPercentage for area locators, SetMask for mask locators, and
    // ConditioningCombine — GENUINELY emitted since the additive-law re-shape: the
    // fold that joins the untouched base entry with every region entry).
    "ConditioningSetAreaPercentage",
    "ConditioningSetMask",
    "ConditioningCombine",
    // An area locator on a temporal-latent family (3-D latent).
    "ConditioningSetAreaPercentageVideo",
    // PR13 stage 2 leg B — the invoke-style regions arm: the DaSiWa pack's per-family nodes
    // that port InvokeAI's boolean cross-attention mask onto each family's DiT (anima,
    // krea-2, sdxl). A backend without the 0.5.78+ pack simply does not list them, and the
    // emitted-node wall refuses the row there.
    "DaSiWaRegionalAnimaPrompting",
    "DaSiWaRegionalKrea2Prompting",
    "DaSiWaRegionalSdxlPrompting",
];
/// Model-fixed sigma schedules (Qwen Image 2.1 Turbo, Flux.2): `ManualSigmas`/`Flux2Scheduler` → `SamplerCustomAdvanced` instead of `KSampler`.
pub(crate) const SIGMA_NODES: [&str; 7] = [
    "BasicScheduler",
    "RandomNoise",
    "CFGGuider",
    "KSamplerSelect",
    "ManualSigmas",
    "Flux2Scheduler",
    "SamplerCustomAdvanced",
];
/// Workbench Options patches (attention, step caches, compile, tiled VAE);
/// each one is offered only when the backend lists it.
pub(crate) const OPTION_NODES: [&str; 9] = [
    "ModelAttentionBackend",
    "DaSiWaTiledDiffusion",
    "PathchSageAttentionKJ",
    "EasyCache",
    "LazyCache",
    "TorchCompileModel",
    "VAEDecodeTiled",
    "VAEEncodeTiled",
    "SpectrumApplyMiniMaxH3",
];
/// File-name combos, checked with the compiler's model-name grammar (no traversal, URLs, control characters).
const FILE_FIELDS: [&str; 8] = [
    "ckpt_name",
    "lora_name",
    "image",
    "unet_name",
    "clip_name",
    "clip_name1",
    "clip_name2",
    "vae_name",
];

/// Names outside the grammar and repeats are dropped, not fatal: custom nodes add samplers and
/// schedulers to the core lists, and one odd entry must not block the whole backend.
fn combo(nodes: &Value, node: &str, field: &str) -> Result<Vec<String>, String> {
    if nodes.get(node).is_none() {
        return Ok(Vec::new());
    }
    let schema = nodes[node]["input"]["required"][field]
        .as_array()
        .filter(|schema| {
            (1..=2).contains(&schema.len()) && schema.get(1).is_none_or(Value::is_object)
        })
        .ok_or_else(|| format!("object_info {node}.{field} has malformed combo schema"))?;
    let choices = schema[0]
        .as_array()
        .ok_or_else(|| format!("object_info {node}.{field} must be a combo array"))?;
    let mut seen = std::collections::HashSet::new();
    choices
        .iter()
        .map(|value| {
            let identifier = value.as_str().ok_or_else(|| {
                format!("object_info {node}.{field} contains a non-string choice")
            })?;
            // Files use the compiler's model-name grammar; enum choices stay short safe ASCII.
            let safe = if field == "image" {
                crate::jobs::model_name(identifier)
            } else if FILE_FIELDS.contains(&field) {
                crate::jobs::comfy_model_name(identifier)
            } else {
                crate::jobs::safe_choice(identifier)
            };
            Ok((safe && seen.insert(identifier)).then(|| identifier.to_owned()))
        })
        .filter_map(Result::transpose)
        .collect()
}

/// Combo in either object_info form (v1 `[[...], {}]`, v3 `["COMBO", {"options": [...]}]`).
/// Values `keep` rejects are dropped: an odd custom-node choice must not block generation.
fn options(nodes: &Value, node: &str, field: &str, keep: fn(&str) -> bool) -> Vec<String> {
    let schema = &nodes[node]["input"]["required"][field];
    let list = if schema[0] == "COMBO" {
        &schema[1]["options"]
    } else {
        &schema[0]
    };
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| keep(s))
        .map(str::to_owned)
        .collect()
}

fn option(s: &str) -> bool {
    crate::jobs::safe_option(s) && s != "disabled"
}

// Advertise the gate only with the effective saver's post-save socket and our lazy ABI.
fn gate_abi(gate: &Value) -> bool {
    gate["output"] == json!(["IMAGE", "AUDIO"])
        && gate["input"]["required"]
            == json!({"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]})
        && gate["input"]["optional"] == json!({"audio":["AUDIO",{"lazy":true}]})
}

// Seamless loop only from node packs whose loop also maps the audio (DaSiWa nodes 0.5.41+).
fn seamless_loop_ready(nodes: &Value) -> bool {
    let node = &nodes["DaSiWa_SeamlessLoop"];
    let input = |f: &str| {
        node["input"]["required"]
            .get(f)
            .unwrap_or(&node["input"]["optional"][f])
    };
    let modes = input("audio_loop");
    let modes = if modes[0] == "COMBO" {
        &modes[1]["options"]
    } else {
        &modes[0]
    };
    node["output"][1] == "AUDIO"
        && input("audio")[0] == "AUDIO"
        && input("frame_rate")[0] == "FLOAT"
        && crate::jobs_video_post::LOOP_AUDIO
            .iter()
            .all(|(_, m)| modes.as_array().is_some_and(|a| a.contains(&json!(m))))
}

fn derope_keep_background_ready(nodes: &Value) -> bool {
    let node = &nodes["DaSiWaH3DeropeRecover"];
    let input = |field: &str| {
        node["input"]["required"]
            .get(field)
            .unwrap_or(&node["input"]["optional"][field])
    };
    node["output"][0] == "IMAGE"
        && input("baseline")[0] == "IMAGE"
        && input("keep_background")[0] == "BOOLEAN"
}

/// Node pack >= 0.5.47: 2D latent-upscaler sharpness tier (optional INT 1-6, `nodes_minimax_h3_tiled_upscale.py`).
fn h3_latent_sharpness_ready(nodes: &Value) -> bool {
    let spec = &nodes["DaSiWaH3TiledUpscale"]["input"]["optional"]["upscale_sharpness"];
    spec[0] == "INT" && spec[1]["min"] == 1 && spec[1]["max"] == 6
}

/// Node pack >= 0.5.62: low-VRAM tiling inputs (temporal join, tile references, memory estimate, weight residency) on Enhanced Upscale.
fn h3_low_vram_tiling_ready(nodes: &Value) -> bool {
    let optional = &nodes["DaSiWaH3TiledUpscale"]["input"]["optional"];
    optional["temporal_join"][0] == json!(["crossfade", "prefix"])
        && optional["tile_references"][0] == json!(["full", "crop_video", "crop_all"])
        && optional["tile_memory_estimate"][0] == "BOOLEAN"
        && optional["weight_residency"][0] == json!(["auto", "keep", "stream"])
        && optional["max_resident_gb"][0] == "FLOAT"
}

/// Node pack >= 0.5.55: independent Hi-Res refinement denoise and 2D upscaler sharpness.
fn h3_regenerate_tuning_ready(nodes: &Value) -> bool {
    let optional = &nodes["DaSiWaH3HiResRegenerate"]["input"]["optional"];
    [
        ("denoise", "FLOAT", 0.0, 1.0),
        ("upscale_sharpness", "INT", 1.0, 6.0),
    ]
    .iter()
    .all(|(field, kind, min, max)| {
        let spec = &optional[*field];
        spec.as_array().is_some_and(|s| s.len() == 2)
            && spec[0] == *kind
            && spec[1]["min"].as_f64() == Some(*min)
            && spec[1]["max"].as_f64() == Some(*max)
    })
}

/// Hi-Res Regenerate can refine the whole video in one temporal window (optional BOOLEAN `temporal_chunking`).
/// Node pack >= 0.5.68: Hi-Res Regenerate `refine_start` (two steps from a start noise level, 0..=0.909375).
fn h3_regenerate_start_ready(nodes: &Value) -> bool {
    let spec = &nodes["DaSiWaH3HiResRegenerate"]["input"]["optional"]["refine_start"];
    spec[0] == "FLOAT"
        && spec[1]["min"].as_f64() == Some(0.0)
        && spec[1]["max"].as_f64() == Some(crate::jobs_video::REGENERATE_FULL_START)
}

/// DaSiWa node pack 0.5.71 (issue #86): the RTX Upscaler & Refiner's `disk_output` tier input.
fn rtx_disk_output_ready(nodes: &Value) -> bool {
    let spec = &nodes["DaSiWa_RTX_UpscalerRefiner"]["input"]["optional"]["disk_output"];
    let list = if spec[0] == "COMBO" {
        &spec[1]["options"]
    } else {
        &spec[0]
    };
    crate::jobs_video_post::DISK_OUTPUT_MODES
        .iter()
        .all(|mode| {
            list.as_array()
                .is_some_and(|values| values.iter().any(|value| value == mode))
        })
}

fn h3_regenerate_temporal_ready(nodes: &Value) -> bool {
    nodes["DaSiWaH3HiResRegenerate"]["input"]["optional"]["temporal_chunking"][0] == "BOOLEAN"
}

fn anima_lora_ready(nodes: &Value) -> bool {
    let node = &nodes[crate::jobs::ANIMA_LORA_NODE];
    let required = &node["input"]["required"];
    node["output"] == json!(["MODEL", "CLIP"])
        && required["lora_name"][0].is_array()
        && [
            ("model", "MODEL"),
            ("clip", "CLIP"),
            ("strength_model", "FLOAT"),
            ("strength_clip", "FLOAT"),
        ]
        .iter()
        .all(|(field, kind)| required[*field][0] == *kind)
}

fn lying_sigma_ready(nodes: &Value) -> bool {
    let node = &nodes["DEAS_LyingSigmaSampler"];
    node["output"][0] == "SAMPLER"
        && [
            ("sampler", "SAMPLER"),
            ("dishonesty_factor", "FLOAT"),
            ("start_percent", "FLOAT"),
            ("end_percent", "FLOAT"),
        ]
        .iter()
        .all(|(name, kind)| {
            let input = &node["input"];
            input["required"]
                .get(*name)
                .unwrap_or(&input["optional"][*name])[0]
                == *kind
        })
}

fn image_postprocess_ready(nodes: &Value) -> bool {
    let metadata = nodes.get("DaSiWa_MetadataImageSaver").is_some()
        && nodes.get("DaSiWa_MetadataConfig").is_some();
    let (saver, output) = if metadata {
        ("DaSiWa_MetadataImageSaver", "STRING")
    } else {
        ("SaveImage", "IMAGE")
    };
    gate_abi(&nodes["DEAS_ImagePostprocessGate"]) && nodes[saver]["output"][0] == output
}

// The fused saver owns the lazy baseline barrier; a same-named eager wrapper is not bounded.
fn stream_saver_ready(nodes: &Value, name: &str) -> bool {
    // The Wan saver is video-only: no audio slot, and no baseline product in stream scope.
    let video_only = name == "DEAS_WanStreamVideoSave";
    let node = &nodes[name];
    let required = &node["input"]["required"];
    let optional = &node["input"]["optional"];
    let eager = |spec: &Value| spec[1].get("lazy").is_none_or(|lazy| lazy == false);
    let primitives: Vec<(&str, &str)> = if video_only {
        vec![
            ("vae", "VAE"),
            ("frame_rate", "FLOAT"),
            ("quality", "INT"),
            ("filename_prefix", "STRING"),
            ("save_metadata", "BOOLEAN"),
            ("save_output", "BOOLEAN"),
            ("crop_to_audio", "BOOLEAN"),
            ("save_first_frame", "BOOLEAN"),
            ("save_last_frame", "BOOLEAN"),
        ]
    } else {
        vec![
            ("vae", "VAE"),
            ("audio_vae", "VAE"),
            ("frame_rate", "FLOAT"),
            ("quality", "INT"),
            ("filename_prefix", "STRING"),
            ("save_metadata", "BOOLEAN"),
            ("save_output", "BOOLEAN"),
            ("crop_to_audio", "BOOLEAN"),
            ("save_first_frame", "BOOLEAN"),
            ("save_last_frame", "BOOLEAN"),
        ]
    };
    let combos: [(&str, &[&str]); 6] = [
        ("codec", &crate::jobs_video::CODECS),
        ("container", &crate::jobs_video::CONTAINERS),
        ("bit_depth", &crate::jobs_video::BIT_DEPTHS),
        ("audio_codec", &crate::jobs_video::AUDIO_CODECS),
        ("audio_bitrate", &crate::jobs_video::AUDIO_BITRATES),
        ("log_level", &["Standard"]),
    ];
    node["output_node"] == true
        && node["output"] == json!(["IMAGE", "STRING"])
        && required
            .as_object()
            .is_some_and(|fields| fields.len() == primitives.len() + combos.len() + 1)
        && required["samples"][0] == "LATENT"
        && required["samples"][1]["lazy"] == true
        && (video_only
            || (optional["baseline"][0] == "STRING"
                && eager(&optional["baseline"])
                && optional["baseline"][1]["default"] == ""))
        && optional["seed"][0] == "INT"
        && eager(&optional["seed"])
        && primitives
            .iter()
            .all(|(key, kind)| required[*key][0] == *kind && eager(&required[*key]))
        && combos.iter().all(|(key, choices)| {
            required[*key][0]
                .as_array()
                .is_some_and(|values| choices.iter().all(|choice| values.contains(&json!(choice))))
                && eager(&required[*key])
        })
}

// The video baseline saver B7 feeds the gate through its `filename` STRING socket.
fn video_postprocess_ready(nodes: &Value) -> bool {
    gate_abi(&nodes["DEAS_VideoPostprocessGate"])
        && nodes["DaSiWa_EnhancedVideoCombine"]["output"][1] == "STRING"
}

fn preview_input<'a>(nodes: &'a Value, field: &str) -> &'a Value {
    let input = &nodes["ModelPreviewOverrideKJ"]["input"];
    input["required"]
        .get(field)
        .unwrap_or(&input["optional"][field])
}

fn preview_choices(nodes: &Value) -> Vec<String> {
    let schema = preview_input(nodes, "tiny_vae");
    let choices = if schema[0] == "COMBO" {
        &schema[1]["options"]
    } else {
        &schema[0]
    };
    choices
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| *name == "none" || crate::jobs::comfy_model_name(name))
        .map(str::to_owned)
        .collect()
}

// An older/same-named wrapper must not advertise support for fields it cannot execute.
fn video_preview_ready(nodes: &Value) -> bool {
    let node = &nodes["ModelPreviewOverrideKJ"];
    if node["output"] != json!(["MODEL"])
        || preview_input(nodes, "model")[0] != "MODEL"
        || preview_input(nodes, "suppress_default_preview")[0] != "BOOLEAN"
        || preview_input(nodes, "vae")[0] != "VAE"
        || node["input"]["required"].get("vae").is_some()
        || !preview_choices(nodes).iter().any(|c| c == "none")
    {
        return false;
    }
    let required = [
        "model",
        "max_resolution",
        "jpeg_quality",
        "suppress_default_preview",
        "preview_frames",
        "preview_fps",
        "tiny_vae",
        "vae",
    ];
    if node["input"]["required"]
        .as_object()
        .is_none_or(|r| r.keys().any(|k| !required.contains(&k.as_str())))
    {
        return false;
    }
    [
        ("max_resolution", 512),
        ("jpeg_quality", 80),
        ("preview_frames", 120),
        ("preview_fps", 8),
    ]
    .iter()
    .all(|(field, value)| {
        let schema = preview_input(nodes, field);
        schema[0] == "INT"
            && schema[1]["min"].as_i64().is_some_and(|min| min <= *value)
            && schema[1]["max"].as_i64().is_some_and(|max| max >= *value)
    })
}

fn video_previews(nodes: &Value) -> Value {
    let mut previews = json!({});
    if !video_preview_ready(nodes) {
        return previews;
    }
    let tiny = preview_choices(nodes);
    let vaes = options(
        nodes,
        "VAELoader",
        "vae_name",
        crate::jobs::comfy_model_name,
    );
    for family in crate::jobs_video::FAMILIES {
        for (decoder, models) in [("tiny", &tiny), ("vae", &vaes)] {
            if let Some(model) = models
                .iter()
                .find(|model| crate::jobs_video::preview_model_compatible(family, decoder, model))
            {
                previews[family] = json!({"decoder":decoder,"model":model});
                break;
            }
        }
    }
    previews
}

fn sam3_shot_mask_ready(nodes: &Value) -> bool {
    let node = &nodes["DEAS_SAM3ShotMask"];
    let required = &node["input"]["required"];
    node["output"] == json!(["MASK"])
        && required.as_object().is_some_and(|r| r.len() == 7)
        && [
            ("images", "IMAGE"),
            ("model", "MODEL"),
            ("conditioning", "CONDITIONING"),
            ("detection_threshold", "FLOAT"),
            ("max_objects", "INT"),
            ("detect_interval", "INT"),
            ("scene_threshold", "FLOAT"),
        ]
        .iter()
        .all(|(field, kind)| required[*field][0] == *kind)
        && required["max_objects"][1]["min"] == 1
        && required["max_objects"][1]["max"] == 64
        && required["detect_interval"][1]["min"] == 1
        && required["detect_interval"][1]["max"] == 2_147_483_647
        && required["scene_threshold"][1]["min"]
            .as_f64()
            .is_some_and(|n| n == f64::from_bits(1))
        && required["scene_threshold"][1]["max"] == 1.0
        && required["detection_threshold"][1]["min"] == 0.0
        && required["detection_threshold"][1]["max"] == 1.0
}

fn sam3_video_window_ready(nodes: &Value) -> bool {
    let node = &nodes["DEAS_SAM3VideoWindow"];
    let required = &node["input"]["required"];
    node["output"] == json!(["VIDEO"])
        && [
            ("video", "VIDEO"),
            ("model", "MODEL"),
            ("start_seconds", "FLOAT"),
            ("duration_seconds", "FLOAT"),
            ("max_objects", "INT"),
        ]
        .iter()
        .all(|(field, kind)| required[*field][0] == *kind)
        && required.as_object().is_some_and(|r| r.len() == 5)
        && required["max_objects"][1]["min"] == 1
        && required["max_objects"][1]["max"] == 64
}

/// The refine adapter ships with the audio-aware window; an older deployed copy would drop sound.
pub(crate) fn face_refine_ready(nodes: &Value) -> bool {
    let node = &nodes["DEAS_H3FaceRefine"];
    let (required, optional) = (&node["input"]["required"], &node["input"]["optional"]);
    node["output"] == json!(["IMAGE"])
        && required.as_object().is_some_and(|r| r.len() == 15)
        && [
            ("images", "IMAGE"),
            ("fps", "FLOAT"),
            ("sam_model", "MODEL"),
            ("sam_conditioning", "CONDITIONING"),
            ("noise", "NOISE"),
            ("guider", "GUIDER"),
            ("sampler", "SAMPLER"),
            ("sigmas", "SIGMAS"),
            ("vae", "VAE"),
            ("crop_factor", "FLOAT"),
            ("feather", "INT"),
        ]
        .iter()
        .all(|(field, kind)| required[*field][0] == *kind)
        && optional["audio"][0] == "AUDIO"
        && optional["audio_vae"][0] == "VAE"
        && refine_strength_ready(optional)
        && nodes["DEAS_SAM3VideoWindow"]["input"]["optional"]["include_audio"][0] == "BOOLEAN"
}

/// Chunked standalone face refinement: both savers with the house saver schema, the source
/// window, lazy refine models behind the baseline filename, and a filename output.
/// The installed DEAS stream saver takes RelayVSR (0.3.89 adapter: MODEL/VAE/FLOAT relay inputs).
/// An older copy ignores unknown inputs, so a streamed RelayVSR job must require it explicitly.
pub(crate) fn relay_vsr_stream_ready(nodes: &Value) -> bool {
    let optional = &nodes[crate::jobs_video_post::STREAM_SAVER]["input"]["optional"];
    optional["relay_model"][0] == "MODEL"
        && optional["relay_vae"][0] == "VAE"
        && optional["relay_detail"][0] == "FLOAT"
}

/// The generation post stream saver (PLAN P-02d): house saver fields, a lazy IMAGE batch, an
/// eager baseline filename, and lazy audio/models — an older install without the lazy gate must
/// never run the chain ahead of the Original.
pub(crate) fn post_stream_ready(nodes: &Value) -> bool {
    let node = &nodes[crate::jobs_video_post::POST_STREAM_SAVER];
    let required = &node["input"]["required"];
    let optional = &node["input"]["optional"];
    let lazy = |spec: &Value, kind: &str| spec[0] == kind && spec[1]["lazy"] == true;
    let eager = |spec: &Value, kind: &str| {
        spec[0] == kind && spec[1].get("lazy").is_none_or(|lazy| lazy == false)
    };
    node["output_node"] == true
        && node["output"] == json!(["IMAGE", "STRING"])
        && lazy(&required["images"], "IMAGE")
        && eager(&required["baseline"], "STRING")
        && [
            ("frame_rate", "FLOAT"),
            ("quality", "INT"),
            ("filename_prefix", "STRING"),
            ("save_output", "BOOLEAN"),
        ]
        .iter()
        .all(|(key, kind)| eager(&required[*key], kind))
        && [
            ("audio", "AUDIO"),
            ("upscale_model", "UPSCALE_MODEL"),
            ("interp_model", "INTERP_MODEL"),
            ("relay_model", "MODEL"),
            ("relay_vae", "VAE"),
        ]
        .iter()
        .all(|(key, kind)| lazy(&optional[*key], kind))
        && [
            ("multiplier", "INT"),
            ("relay_detail", "FLOAT"),
            ("relay_memory_saver", "BOOLEAN"),
        ]
        .iter()
        .all(|(key, kind)| eager(&optional[*key], kind))
}

pub(crate) fn face_refine_stream_ready(nodes: &Value) -> bool {
    let window = |node: &Value| {
        let required = &node["input"]["required"];
        node["output"] == json!(["IMAGE", "STRING"])
            && node["output_node"] == true
            && [
                ("video", "VIDEO"),
                ("start_seconds", "FLOAT"),
                ("duration_seconds", "FLOAT"),
                ("max_objects", "INT"),
                ("quality", "INT"),
                ("filename_prefix", "STRING"),
                ("save_output", "BOOLEAN"),
            ]
            .iter()
            .all(|(field, kind)| required[*field][0] == *kind)
            && required.get("images").is_none()
            && required.get("frame_rate").is_none()
    };
    let source = &nodes["DEAS_SourceVideoStreamSave"];
    let refine = &nodes["DEAS_H3FaceRefineStreamSave"];
    let (required, optional) = (&refine["input"]["required"], &refine["input"]["optional"]);
    let lazy = |spec: &Value| spec[1]["lazy"] == true;
    window(source)
        && window(refine)
        && [
            ("sam_model", "MODEL"),
            ("sam_conditioning", "CONDITIONING"),
            ("noise", "NOISE"),
            ("guider", "GUIDER"),
            ("sampler", "SAMPLER"),
            ("sigmas", "SIGMAS"),
            ("vae", "VAE"),
        ]
        .iter()
        .all(|(field, kind)| required[*field][0] == *kind && lazy(&required[*field]))
        && optional["audio_vae"][0] == "VAE"
        && lazy(&optional["audio_vae"])
        && optional["baseline"][0] == "STRING"
        && refine_strength_ready(optional)
}

/// The in-memory refine saver must take everything behind the baseline lazily, or a face model would
/// load before the Original is written.
pub(crate) fn face_refine_saver_ready(nodes: &Value) -> bool {
    let node = &nodes[crate::jobs_face_refine::REFINE_SAVER];
    let (required, optional) = (&node["input"]["required"], &node["input"]["optional"]);
    let lazy = |spec: &Value, kind: &str| spec[0] == kind && spec[1]["lazy"] == true;
    node["output"] == json!(["IMAGE", "STRING"])
        && node["output_node"] == true
        && required["baseline"][0] == "STRING"
        && required["frame_rate"][0] == "FLOAT"
        && [
            ("images", "IMAGE"),
            ("sam_model", "MODEL"),
            ("sam_conditioning", "CONDITIONING"),
            ("noise", "NOISE"),
            ("guider", "GUIDER"),
            ("sampler", "SAMPLER"),
            ("sigmas", "SIGMAS"),
            ("vae", "VAE"),
        ]
        .iter()
        .all(|(field, kind)| lazy(&required[*field], kind))
        && lazy(&optional["audio"], "AUDIO")
        && lazy(&optional["audio_vae"], "VAE")
        && refine_strength_ready(optional)
}

/// The adapter builds each face's own schedule (strength/steps/scheduler) and colour-matches the
/// face; an older deployed copy ignores these inputs and would sample the full generation
/// schedule, so both refine nodes must declare them (a backend restart reinstalls the adapter).
fn refine_strength_ready(optional: &Value) -> bool {
    optional["strength"][0] == "FLOAT"
        && optional["steps"][0] == "INT"
        && optional["scheduler"][0] == "STRING"
        && optional["colour_match"][0] == "FLOAT"
}

fn parse(base: &reqwest::Url, nodes: &Value) -> Result<Value, String> {
    let definitions = nodes
        .as_object()
        .ok_or("object_info must be a JSON object")?;
    if definitions.values().any(|node| !node.is_object()) {
        return Err("object_info contains malformed node definitions".into());
    }
    let mut evidence = json!({
        "baseUrl":base.as_str(), "recipeId":"checkpoint-text-to-image-diagnostic", "version":1,
        "allowlist":{
            "nodes":REQUIRED_NODES.iter().chain(OPTIONAL_NODES.iter()).chain(SIGMA_NODES.iter()).chain(OPTION_NODES.iter()).chain(crate::jobs_sam3::NODES.iter()).chain(crate::jobs_sam3_video::NODES.iter()).chain(crate::jobs_face_refine::ALLOW_NODES.iter()).chain(crate::jobs::H3_EDIT_NODES.iter()).chain(crate::jobs_video::VIDEO_NODES.iter()).chain(crate::jobs_video::H3_CONTINUITY_NODES.iter()).chain(crate::jobs_video::LTX_CONTINUITY_NODES.iter()).chain(crate::jobs_video::LTX_DIRECTOR_NODES.iter()).chain(crate::jobs_video::DIAL_NODES.iter()).chain(crate::jobs_video::SOUNDTRACK_NODES.iter()).chain(crate::jobs_video_post::POST_NODES.iter()).chain(crate::jobs_music::MUSIC_NODES.iter()).chain(crate::jobs_music::ace::NODES.iter()).filter(|name| definitions.contains_key(**name) && (**name != "DEAS_LyingSigmaSampler" || lying_sigma_ready(nodes)) && (**name != crate::jobs::ANIMA_LORA_NODE || anima_lora_ready(nodes)) && (**name != "DEAS_SAM3ShotMask" || sam3_shot_mask_ready(nodes)) && (**name != "DEAS_SAM3VideoWindow" || sam3_video_window_ready(nodes)) && (**name != "DEAS_H3FaceRefine" || face_refine_ready(nodes)) && (!crate::jobs_face_refine::STREAM_NODES.contains(*name) || face_refine_stream_ready(nodes)) && (**name != crate::jobs_face_refine::REFINE_SAVER || face_refine_saver_ready(nodes)) && (**name != "DEAS_ImagePostprocessGate" || image_postprocess_ready(nodes)) && (**name != "DEAS_VideoPostprocessGate" || video_postprocess_ready(nodes)) && ((**name != "DEAS_H3StreamVideoSave" && **name != "DEAS_LTXStreamVideoSave" && **name != "DEAS_WanStreamVideoSave") || stream_saver_ready(nodes, name)) && (**name != "ModelPreviewOverrideKJ" || video_preview_ready(nodes)) && (**name != "DaSiWa_SeamlessLoop" || seamless_loop_ready(nodes)) && (**name != crate::jobs_video_post::POST_STREAM_SAVER || post_stream_ready(nodes))).collect::<Vec<_>>(),
            "checkpoints":combo(nodes, "CheckpointLoaderSimple", "ckpt_name")?,
            "videos":options(nodes, "LoadVideo", "file", crate::jobs::model_name),
            "loras":combo(nodes, "LoraLoader", "lora_name")?,
            "images":combo(nodes, "LoadImage", "image")?,
            "samplers":combo(nodes, "KSampler", "sampler_name")?,
            "schedulers":combo(nodes, "KSampler", "scheduler")?,
            "diffusionModels":combo(nodes, "UNETLoader", "unet_name")?,
            "ggufDiffusionModels":combo(nodes, "UnetLoaderGGUF", "unet_name")?,
            "textEncoders":combo(nodes, "CLIPLoader", "clip_name")?,
            "dualTextEncoders":combo(nodes, "DualCLIPLoader", "clip_name1")?,
            "dualClipTypes":combo(nodes, "DualCLIPLoader", "type")?,
            "ggufTextEncoders":combo(nodes, "CLIPLoaderGGUF", "clip_name")?,
            "ggufClipTypes":combo(nodes, "CLIPLoaderGGUF", "type")?,
            "ggufDualTextEncoders":combo(nodes, "DualCLIPLoaderGGUF", "clip_name1")?,
            "ggufDualClipTypes":combo(nodes, "DualCLIPLoaderGGUF", "type")?,
            "clipTypes":combo(nodes, "CLIPLoader", "type")?,
            "vaes":combo(nodes, "VAELoader", "vae_name")?,
            "videoPreviews":video_previews(nodes),
            "deropeKeepBackground":derope_keep_background_ready(nodes),
            "faceRefineStill":face_refine_ready(nodes) && nodes["DEAS_H3FaceRefine"]["input"]["optional"]["still_image"][0] == "BOOLEAN",
            "h3LatentSharpness":h3_latent_sharpness_ready(nodes),
            "h3LowVramTiling":h3_low_vram_tiling_ready(nodes),
            "h3RegenerateOriginal":!options(nodes, "DaSiWaH3HiResRegenerate", "target", |s| s == "Original").is_empty(),
            "h3RegenerateTuning":h3_regenerate_tuning_ready(nodes),
            "h3RegenerateTemporal":h3_regenerate_temporal_ready(nodes),
            "h3RegenerateStart":h3_regenerate_start_ready(nodes),
            "visionModels":combo(nodes, "CLIPVisionLoader", "clip_name")?,
            "attention":options(nodes, "ModelAttentionBackend", "attention", option),
            "sage":options(nodes, "PathchSageAttentionKJ", "sage_attention", option),
            "compile":options(nodes, "TorchCompileModel", "backend", option),
            // Core v3 node: its file combo uses the v3 form.
            "upscaleModels":options(nodes, "UpscaleModelLoader", "model_name", crate::jobs::comfy_model_name),
            "latentUpscaleModels":options(nodes, "LatentUpscaleModelLoader", "model_name", crate::jobs::comfy_model_name),
            "h3LatentUpscaleModels":options(nodes, "DaSiWaH3TiledUpscale", "upscale_model", crate::jobs_video::h3_latent_model),
            "frameInterpolationModels":options(nodes, "FrameInterpolationModelLoader", "model_name", crate::jobs::comfy_model_name),
            // TVE RTX upscale modes the installed node pack offers (streaming presets are SDK-dependent).
            "rtxUpscaleModes":options(nodes, "DaSiWa_RTX_UpscalerRefiner", "upscale", option),
            "audioEncoders":options(nodes, "AudioEncoderLoader", "audio_encoder_name", crate::jobs::comfy_model_name)
        }, "missingNodes":REQUIRED_NODES.iter().filter(|name| !definitions.contains_key(**name)).collect::<Vec<_>>(), "generationReady":false
    });
    // Outside the literal above: it sits at serde_json's macro recursion limit.
    evidence["allowlist"]["relayVsrStream"] = json!(relay_vsr_stream_ready(nodes));
    evidence["allowlist"]["rtxDiskOutput"] = json!(rtx_disk_output_ready(nodes));
    Ok(evidence)
}

/// Explicit core probe only; does not negotiate v2 or follow upstream metadata.
#[tauri::command]
pub async fn native_recipe_prerequisites(
    base_url: String,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<Value, String> {
    let triton = engine.owned_triton(&base_url);
    let unsafe_attention = engine.owned_compile_unsafe_attention(&base_url);
    let rtx = engine.owned_rtx(&base_url);
    let roots = owned_model_roots(&engine, &base_url);
    let mut evidence = recipe_prerequisites(base_url, triton).await?;
    apply_owned_compile_claims(&mut evidence, triton, unsafe_attention);
    if let Some(rtx) = rtx {
        evidence["allowlist"]["rtxHardware"] = Value::Bool(rtx);
    }
    if !roots.is_empty() {
        let allow = evidence["allowlist"].clone();
        let inventory =
            tauri::async_runtime::spawn_blocking(move || relay_vsr_inventory(&allow, &roots))
                .await
                .map_err(|e| format!("RelayVSR inventory: {e}"))?;
        evidence["allowlist"]["relayVsr"] = inventory;
    }
    Ok(evidence)
}

/// The owned backend's model roots while it serves this endpoint; empty for any other backend,
/// whose files DEAS cannot inspect.
fn owned_model_roots(engine: &crate::install::Engine, base: &str) -> Vec<std::path::PathBuf> {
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

/// RelayVSR models/Flash decoders among the backend-listed `diffusionModels`/`vaes`, identified by
/// safetensors header (never by name) with their x2/x4 scale. Absent on non-owned backends.
pub(crate) fn relay_vsr_inventory(allow: &Value, roots: &[std::path::PathBuf]) -> Value {
    let scan = |list: &str, field: &str| {
        allow[list]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|name| {
                let lower = name.to_ascii_lowercase();
                lower.ends_with(".safetensors") || lower.ends_with(".sft")
            })
            .filter_map(|name| {
                crate::downloads::models::relay_vsr_selected_scale(roots, field, name)
                    .flatten()
                    .map(|scale| json!({"name":name,"scale":scale}))
            })
            .collect::<Vec<_>>()
    };
    json!({"models":scan("diffusionModels", "relayVsrModels"),"vaes":scan("vaes", "relayVsrVaes")})
}
/// What the owned environment (and only it) claims about Torch Compile: whether Triton is there, and
/// whether its own startup selects an attention kernel Dynamo cannot trace. A non-owned endpoint has
/// neither claim, so both fields stay absent and the Studio card does not speak for it.
fn apply_owned_compile_claims(evidence: &mut Value, triton: Option<bool>, unsafe_attention: bool) {
    let Some(triton) = triton else { return };
    evidence["allowlist"]["triton"] = Value::Bool(triton);
    evidence["allowlist"]["attentionCompileUnsafe"] = Value::Bool(unsafe_attention);
}
/// Read-only discovery; `triton` is the owned GPU environment's Triton state, `None` elsewhere.
pub async fn recipe_prerequisites(base_url: String, triton: Option<bool>) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(crate::classic_discovery_timeout(&base))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|error| format!("Could not create prerequisite client: {error}"))?;
    let nodes = crate::get_object_info(&client, &base).await?;
    // A reachable backend whose object_info is rejected would otherwise keep Run disabled silently.
    let mut evidence = parse(&base, &nodes).inspect_err(|error| {
        crate::warn_backend_limited("object_info:PREREQUISITES", || {
            format!(
                "WARN: backend prerequisites rejected: {error} (repeats limited to once per minute)"
            )
        })
    })?;
    // Only the owned GPU environment can be inspected for Triton; elsewhere the field stays absent.
    if let Some(triton) = triton {
        evidence["allowlist"]["triton"] = Value::Bool(triton);
    }
    Ok(evidence)
}

#[cfg(test)]
mod owned_compile_claim_tests {
    use super::apply_owned_compile_claims;
    use serde_json::json;

    #[test]
    fn the_owned_environment_names_both_compile_claims_and_a_foreign_endpoint_names_neither() {
        let mut evidence = json!({"allowlist": {}});
        apply_owned_compile_claims(&mut evidence, Some(true), true);
        assert_eq!(evidence["allowlist"]["triton"], json!(true));
        assert_eq!(evidence["allowlist"]["attentionCompileUnsafe"], json!(true));
        apply_owned_compile_claims(&mut evidence, Some(false), false);
        assert_eq!(
            evidence["allowlist"]["attentionCompileUnsafe"],
            json!(false)
        );
        // A remote or stopped backend makes no claim, so the card keeps its generic hint.
        let mut foreign = json!({"allowlist": {}});
        apply_owned_compile_claims(&mut foreign, None, true);
        assert!(foreign["allowlist"]["triton"].is_null());
        assert!(foreign["allowlist"]["attentionCompileUnsafe"].is_null());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn post_stream_saver_needs_lazy_frames_models_and_an_eager_baseline() {
        let saver = crate::jobs_video_post::POST_STREAM_SAVER;
        let lazy = |kind: &str| json!([kind, {"lazy": true}]);
        let mut info = json!({});
        info[saver] = json!({"output":["IMAGE","STRING"],"output_node":true,"input":{
            "required":{"images":lazy("IMAGE"),"frame_rate":["FLOAT",{"default":24.0}],
                "baseline":["STRING",{"forceInput":true}],"quality":["INT"],"filename_prefix":["STRING"],
                "save_output":["BOOLEAN"]},
            "optional":{"audio":lazy("AUDIO"),"upscale_model":lazy("UPSCALE_MODEL"),
                "interp_model":lazy("INTERP_MODEL"),"relay_model":lazy("MODEL"),"relay_vae":lazy("VAE"),
                "multiplier":["INT"],"relay_detail":["FLOAT"],"relay_memory_saver":["BOOLEAN"]}}});
        assert!(post_stream_ready(&info));
        // Eager frames or models would run the chain ahead of the Original.
        for (group, key) in [
            ("required", "images"),
            ("optional", "relay_model"),
            ("optional", "audio"),
        ] {
            let mut eager = info.clone();
            eager[saver]["input"][group][key][1] = json!({});
            assert!(!post_stream_ready(&eager), "{key}");
        }
        let mut lazy_baseline = info.clone();
        lazy_baseline[saver]["input"]["required"]["baseline"] = lazy("STRING");
        assert!(!post_stream_ready(&lazy_baseline));
        let mut no_saver_output = info.clone();
        no_saver_output[saver]["output_node"] = json!(false);
        assert!(!post_stream_ready(&no_saver_output));
        assert!(!post_stream_ready(&json!({})));
    }

    #[test]
    fn relay_vsr_stream_needs_the_updated_saver_inputs() {
        let saver = crate::jobs_video_post::STREAM_SAVER;
        let mut info = json!({});
        assert!(!relay_vsr_stream_ready(&info));
        info[saver] = json!({"input":{"required":{"video":["VIDEO"]},"optional":{"upscale_model":["UPSCALE_MODEL"]}}});
        assert!(!relay_vsr_stream_ready(&info));
        info[saver]["input"]["optional"]["relay_model"] = json!(["MODEL"]);
        info[saver]["input"]["optional"]["relay_vae"] = json!(["VAE"]);
        assert!(!relay_vsr_stream_ready(&info));
        info[saver]["input"]["optional"]["relay_detail"] = json!(["FLOAT", {"default":1.0}]);
        assert!(relay_vsr_stream_ready(&info));
    }

    #[test]
    fn relay_vsr_inventory_lists_backend_files_by_header_scale() {
        let root = tempfile::tempdir().unwrap();
        crate::jobs::relay_vsr_fixture(
            root.path(),
            "diffusion_models",
            "RelayVSR/any_name.safetensors",
            2,
        );
        crate::jobs::relay_vsr_fixture(root.path(), "diffusion_models", "big.safetensors", 4);
        crate::jobs::relay_vsr_fixture(root.path(), "vae", "flash.safetensors", 4);
        // A decoder in diffusion_models and an unknown file are not offered.
        crate::jobs::relay_vsr_fixture(
            root.path(),
            "diffusion_models",
            "flash_misplaced.safetensors",
            2,
        );
        std::fs::rename(
            root.path()
                .join("diffusion_models/flash_misplaced.safetensors"),
            root.path().join("tmp.sft"),
        )
        .unwrap();
        crate::jobs::relay_vsr_fixture(root.path(), "vae", "flash_misplaced.safetensors", 2);
        std::fs::rename(
            root.path().join("vae/flash_misplaced.safetensors"),
            root.path()
                .join("diffusion_models/flash_misplaced.safetensors"),
        )
        .unwrap();
        let allow = json!({
            "diffusionModels":["RelayVSR/any_name.safetensors","big.safetensors","flash_misplaced.safetensors","wan.safetensors","missing.gguf"],
            "vaes":["flash.safetensors","wan_vae.safetensors"]});
        assert_eq!(
            relay_vsr_inventory(&allow, &[root.path().into()]),
            json!({"models":[{"name":"RelayVSR/any_name.safetensors","scale":2},{"name":"big.safetensors","scale":4}],
                   "vaes":[{"name":"flash.safetensors","scale":4}]})
        );
    }

    #[test]
    fn h3_face_still_discovery_is_additive_and_requires_optional_boolean() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        info.as_object_mut().unwrap().extend(
            crate::jobs_face_refine::tests::live_object_info()
                .as_object()
                .unwrap()
                .clone(),
        );
        for schema in [
            json!(null),
            json!(["INT"]),
            json!(["BOOLEAN",{"default":false}]),
        ] {
            info["DEAS_H3FaceRefine"]["input"]["optional"]["still_image"] = schema.clone();
            let allow = parse(&base, &info).unwrap()["allowlist"].clone();
            assert_eq!(allow["faceRefineStill"], schema[0] == "BOOLEAN");
            assert!(allow["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("DEAS_H3FaceRefine")));
        }
        info["DEAS_H3FaceRefine"]["input"]["required"]["sigmas"] = json!(["FLOAT"]);
        assert_eq!(
            parse(&base, &info).unwrap()["allowlist"]["faceRefineStill"],
            false
        );
    }

    #[test]
    fn anima_lora_discovery_requires_the_consumed_loader_abi() {
        let mut info = json!({"DEAS_AnimaLoraLoader":{"input":{"required":{
            "model":["MODEL"],"clip":["CLIP"],"lora_name":[["fixture.safetensors"]],
            "strength_model":["FLOAT"],"strength_clip":["FLOAT"]
        }},"output":["MODEL","CLIP"]}});
        assert!(anima_lora_ready(&info));
        info["DEAS_AnimaLoraLoader"]["output"] = json!(["CLIP", "MODEL"]);
        assert!(!anima_lora_ready(&info));
        assert!(!anima_lora_ready(&json!({})));
    }

    #[test]
    fn lying_sigma_discovery_requires_the_consumed_sampler_abi() {
        let mut info = json!({"DEAS_LyingSigmaSampler":{"input":{"required":{"sampler":["SAMPLER"],"dishonesty_factor":["FLOAT",{}]},"optional":{"start_percent":["FLOAT",{}],"end_percent":["FLOAT",{}]}},"output":["SAMPLER"]}});
        assert!(lying_sigma_ready(&info));
        info["DEAS_LyingSigmaSampler"]["input"]["optional"]["end_percent"][0] = json!("INT");
        assert!(!lying_sigma_ready(&info));
        assert!(!lying_sigma_ready(&json!({})));
    }

    #[test]
    fn h3_regenerate_original_requires_backend_target_choice() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        for schema in [
            json!([["1080P", "2K", "4K"]]),
            json!([["1080P", "2K", "4K", "Original"]]),
            json!(["COMBO",{"options":["Original"]}]),
        ] {
            info["DaSiWaH3HiResRegenerate"]["input"]["required"]["target"] = schema.clone();
            let expected = schema.to_string().contains("Original");
            assert_eq!(
                parse(&base, &info).unwrap()["allowlist"]["h3RegenerateOriginal"],
                json!(expected)
            );
        }
    }

    #[test]
    fn video_preview_discovery_uses_only_compatible_backend_listed_decoders() {
        let mut info = nodes();
        info["ModelPreviewOverrideKJ"] = preview_schema();
        info["VAELoader"]["input"]["required"]["vae_name"] = json!([[
            "LTX2/taeltx2_3.safetensors",
            "Wan/lighttaew2_1.safetensors",
            "MiniMaxH3/taeh3.safetensors"
        ]]);
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let allow = parse(&base, &info).unwrap()["allowlist"].clone();
        assert_eq!(
            allow["videoPreviews"],
            json!({
                "minimax-h3":{"decoder":"tiny","model":"H3/taeh3.safetensors"},
                "minimax-h3-hyperflow":{"decoder":"tiny","model":"H3/taeh3.safetensors"},
                "ltx-2":{"decoder":"vae","model":"LTX2/taeltx2_3.safetensors"},
                "wan":{"decoder":"tiny","model":"Wan/taew2_1.safetensors"}
            })
        );
        info["ModelPreviewOverrideKJ"]["input"]["optional"]["tiny_vae"] = json!(["COMBO",{"options":["none","taew2_2.safetensors","../taeh3.safetensors","unknown.safetensors"]}]);
        assert_eq!(
            video_previews(&info),
            json!({"ltx-2":{"decoder":"vae","model":"LTX2/taeltx2_3.safetensors"}})
        );
        info["VAELoader"]["input"]["required"]["vae_name"] = json!([[
            "taeltx.safetensors",
            "full-ltx-vae.safetensors",
            "taeltx2_3-copy.safetensors"
        ]]);
        assert_eq!(video_previews(&info), json!({}));
        info["ModelPreviewOverrideKJ"]["input"]["optional"]["tiny_vae"] =
            json!([["none", "Wan\\lighttaew2_1.safetensors"]]);
        assert_eq!(
            video_previews(&info)["wan"],
            json!({"decoder":"tiny","model":"Wan\\lighttaew2_1.safetensors"})
        );
    }

    #[test]
    fn video_preview_discovery_preserves_registered_nested_tiny_vae_identifiers() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        info["ModelPreviewOverrideKJ"] = preview_schema();
        info["ModelPreviewOverrideKJ"]["input"]["optional"]["tiny_vae"] = json!(["COMBO", {"options":[
            "none", "Wan/taew2_2.safetensors", "MiniMaxH3/taeh3-copy.safetensors",
            "MiniMaxH3/taeh3.safetensors", "Wan/taew2_1.safetensors"
        ]}]);
        let previews = parse(&base, &info).unwrap()["allowlist"]["videoPreviews"].clone();
        for family in ["minimax-h3", "minimax-h3-hyperflow"] {
            assert_eq!(
                previews[family],
                json!({"decoder":"tiny","model":"MiniMaxH3/taeh3.safetensors"})
            );
        }
        assert_eq!(
            previews["wan"],
            json!({"decoder":"tiny","model":"Wan/taew2_1.safetensors"})
        );
        info.as_object_mut()
            .unwrap()
            .remove("ModelPreviewOverrideKJ");
        info["VAELoader"]["input"]["required"]["vae_name"] =
            json!([["MiniMaxH3/taeh3.safetensors", "Wan/taew2_1.safetensors"]]);
        assert_eq!(
            parse(&base, &info).unwrap()["allowlist"]["videoPreviews"],
            json!({})
        );
    }

    fn preview_schema() -> Value {
        json!({"input":{"required":{
            "model":["MODEL"],"max_resolution":["INT",{"min":0,"max":8192}],
            "jpeg_quality":["INT",{"min":30,"max":100}],"suppress_default_preview":["BOOLEAN"],
            "preview_frames":["INT",{"min":1,"max":1024}],"preview_fps":["INT",{"min":1,"max":60}]
        },"optional":{"vae":["VAE"],"tiny_vae":[["none","H3/taeh3.safetensors","Wan/taew2_1.safetensors","taew2_2.safetensors"]]}},"output":["MODEL"]})
    }

    #[test]
    fn video_preview_discovery_rejects_missing_or_incompatible_wrapper_without_blocking_probe() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        assert_eq!(
            parse(&base, &info).unwrap()["allowlist"]["videoPreviews"],
            json!({})
        );
        for field in [
            "model",
            "preview_frames",
            "preview_fps",
            "suppress_default_preview",
        ] {
            info["ModelPreviewOverrideKJ"] = preview_schema();
            info["ModelPreviewOverrideKJ"]["input"]["required"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            let allow = parse(&base, &info).unwrap()["allowlist"].clone();
            assert_eq!(allow["videoPreviews"], json!({}));
            assert!(!allow["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("ModelPreviewOverrideKJ")));
        }
        info["ModelPreviewOverrideKJ"] = preview_schema();
        info["ModelPreviewOverrideKJ"]["input"]["required"]["preview_frames"][1]["max"] =
            json!(119);
        assert_eq!(video_previews(&info), json!({}));
        info["ModelPreviewOverrideKJ"] = preview_schema();
        info["ModelPreviewOverrideKJ"]["input"]["required"]["unknown"] = json!(["STRING"]);
        assert_eq!(video_previews(&info), json!({}));
    }

    #[test]
    fn image_postprocess_gate_requires_lazy_abi_and_effective_post_save_socket() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let gate = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
        info["DEAS_ImagePostprocessGate"] = gate.clone();
        let listed = |info: &Value| {
            parse(&base, info).unwrap()["allowlist"]["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("DEAS_ImagePostprocessGate"))
        };
        assert!(!listed(&info)); // Legacy SaveImage has no post-save output.
        info["SaveImage"]["output"] = json!(["IMAGE"]);
        assert!(listed(&info));
        for (field, value) in [
            ("image", json!(["IMAGE"])),
            ("image", json!(["IMAGE",{"lazy":false}])),
            ("baseline", json!(["IMAGE,STRING",{"lazy":true}])),
            ("baseline", json!(["IMAGE"])),
            ("extra", json!(["STRING"])),
        ] {
            info["DEAS_ImagePostprocessGate"]["input"]["required"][field] = value;
            assert!(!listed(&info));
            info["DEAS_ImagePostprocessGate"] = gate.clone();
        }
        info["DEAS_ImagePostprocessGate"]["output"] = json!(["STRING"]);
        assert!(!listed(&info));
        info["DEAS_ImagePostprocessGate"]["output"] = json!(["IMAGE"]);
        assert!(!listed(&info)); // Pre-audio adapter: video loops could not pass the gate.
        info["DEAS_ImagePostprocessGate"] = gate.clone();
        info["DEAS_ImagePostprocessGate"]["input"]["optional"]["audio"] = json!(["AUDIO"]);
        assert!(!listed(&info));
        info["DEAS_ImagePostprocessGate"] = gate;
        info["DaSiWa_MetadataImageSaver"] = json!({"output":[]});
        assert!(listed(&info)); // Incomplete metadata pair still selects core.
        info["DaSiWa_MetadataConfig"] = json!({});
        assert!(!listed(&info)); // Selection must not invalidate the baseline proof.
        info["DaSiWa_MetadataImageSaver"]["output"] = json!(["STRING"]);
        assert!(listed(&info));
        info["SaveImage"]["output"] = json!([]);
        assert!(listed(&info)); // Effective metadata saver needs no core socket.
        info.as_object_mut()
            .unwrap()
            .remove("DEAS_ImagePostprocessGate");
        assert!(!listed(&info));
        assert!(parse(&base, &info).is_ok()); // Plain generation stays available.
    }

    #[test]
    #[ignore = "read-only actual streaming adapter schema replay; set DEAS_H3_STREAM_SCHEMA"]
    fn h3_stream_saver_actual_schema_replay() {
        let path =
            std::env::var("DEAS_H3_STREAM_SCHEMA").expect("actual adapter object_info entry");
        let node: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let mut info = nodes();
        info["DEAS_H3StreamVideoSave"] = node;
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        assert!(parse(&base, &info).unwrap()["allowlist"]["nodes"]
            .as_array()
            .unwrap()
            .contains(&json!("DEAS_H3StreamVideoSave")));
    }

    #[test]
    fn h3_stream_saver_discovery_requires_lazy_samples_eager_baseline_and_encoding_contract() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let mut required = json!({"samples":["LATENT",{"lazy":true}],"vae":["VAE"],"audio_vae":["VAE"],"frame_rate":["FLOAT"],"quality":["INT"],"filename_prefix":["STRING"]});
        for key in [
            "save_metadata",
            "save_output",
            "crop_to_audio",
            "save_first_frame",
            "save_last_frame",
        ] {
            required[key] = json!(["BOOLEAN"]);
        }
        for (key, choices) in [
            ("codec", json!(crate::jobs_video::CODECS)),
            ("container", json!(crate::jobs_video::CONTAINERS)),
            ("bit_depth", json!(crate::jobs_video::BIT_DEPTHS)),
            ("audio_codec", json!(crate::jobs_video::AUDIO_CODECS)),
            ("audio_bitrate", json!(crate::jobs_video::AUDIO_BITRATES)),
            ("log_level", json!(["Standard", "Verbose"])),
        ] {
            required[key] = json!([choices]);
        }
        let saver = json!({"input":{"required":required,"optional":{"baseline":["STRING",{"default":""}],"seed":["INT"]}},"output":["IMAGE","STRING"],"output_node":true});
        let listed = |info: &Value| {
            parse(&base, info).unwrap()["allowlist"]["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("DEAS_H3StreamVideoSave"))
        };
        assert!(!listed(&info));
        info["DEAS_H3StreamVideoSave"] = saver.clone();
        assert!(listed(&info));
        for (section, key, spec) in [
            ("required", "samples", json!(["LATENT"])),
            ("required", "samples", json!(["LATENT",{"lazy":false}])),
            ("required", "audio_vae", json!(["AUDIO"])),
            ("required", "frame_rate", json!(["INT"])),
            ("required", "foreign", json!(["STRING"])),
            ("required", "codec", json!([["H.264"]])),
            ("optional", "seed", json!(["STRING"])),
            ("optional", "baseline", json!(["STRING",{"lazy":true}])),
            ("optional", "baseline", json!(["STRING",{"lazy":"false"}])),
            ("optional", "baseline", json!(["IMAGE"])),
        ] {
            info["DEAS_H3StreamVideoSave"]["input"][section][key] = spec;
            assert!(!listed(&info), "accepted {section}.{key}");
            info["DEAS_H3StreamVideoSave"] = saver.clone();
        }
        info["DEAS_H3StreamVideoSave"]["output"] = json!(["STRING"]);
        assert!(!listed(&info));
        info["DEAS_H3StreamVideoSave"] = saver;
        info["DEAS_H3StreamVideoSave"]["output_node"] = json!(false);
        assert!(!listed(&info));
    }

    #[test]
    fn the_wan_stream_saver_readiness_knows_the_video_only_schema() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let mut required = json!({"samples":["LATENT",{"lazy":true}],"vae":["VAE"],"frame_rate":["FLOAT"],"quality":["INT"],"filename_prefix":["STRING"]});
        for key in [
            "save_metadata",
            "save_output",
            "crop_to_audio",
            "save_first_frame",
            "save_last_frame",
        ] {
            required[key] = json!(["BOOLEAN"]);
        }
        for (key, choices) in [
            ("codec", json!(crate::jobs_video::CODECS)),
            ("container", json!(crate::jobs_video::CONTAINERS)),
            ("bit_depth", json!(crate::jobs_video::BIT_DEPTHS)),
            ("audio_codec", json!(crate::jobs_video::AUDIO_CODECS)),
            ("audio_bitrate", json!(crate::jobs_video::AUDIO_BITRATES)),
            ("log_level", json!(["Standard", "Verbose"])),
        ] {
            required[key] = json!([choices]);
        }
        // Video-only: no audio_vae slot, and no baseline product in stream scope.
        let saver = json!({"input":{"required":required,"optional":{"seed":["INT"]}},"output":["IMAGE","STRING"],"output_node":true});
        let listed = |info: &Value| {
            parse(&base, info).unwrap()["allowlist"]["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("DEAS_WanStreamVideoSave"))
        };
        assert!(!listed(&info));
        info["DEAS_WanStreamVideoSave"] = saver.clone();
        assert!(listed(&info));
        // The schemas do not cross: the H3 shape (audio_vae + baseline) is not the Wan law and
        // vice versa - a drifted or mislabelled saver never rides the allowlist.
        let mut h3_required = required.clone();
        h3_required["audio_vae"] = json!(["VAE"]);
        info["DEAS_WanStreamVideoSave"] = json!({"input":{"required":h3_required,"optional":{"baseline":["STRING",{"default":""}],"seed":["INT"]}},"output":["IMAGE","STRING"],"output_node":true});
        assert!(!listed(&info));
        info["DEAS_H3StreamVideoSave"] = json!({"input":{"required":required.clone(),"optional":{"seed":["INT"]}},"output":["IMAGE","STRING"],"output_node":true});
        // The H3 name with the video-only shape fails its own law (audio_vae + baseline required).
        let h3_listed = |info: &Value| {
            parse(&base, info).unwrap()["allowlist"]["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("DEAS_H3StreamVideoSave"))
        };
        assert!(!h3_listed(&info));
    }

    #[test]
    fn video_postprocess_gate_requires_lazy_abi_and_video_saver_filename_socket() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let gate = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
        info["DEAS_VideoPostprocessGate"] = gate.clone();
        let listed = |info: &Value| {
            parse(&base, info).unwrap()["allowlist"]["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("DEAS_VideoPostprocessGate"))
        };
        assert!(!listed(&info)); // No video saver.
        info["DaSiWa_EnhancedVideoCombine"] = json!({"output":["IMAGE"]});
        assert!(!listed(&info)); // Saver without the post-save filename.
        info["DaSiWa_EnhancedVideoCombine"]["output"] = json!(["IMAGE", "STRING"]);
        assert!(listed(&info));
        info["DEAS_VideoPostprocessGate"]["input"]["required"]["image"] = json!(["IMAGE"]);
        assert!(!listed(&info)); // Lazy ABI is mandatory.
        info["DEAS_VideoPostprocessGate"] = gate.clone();
        info["DEAS_VideoPostprocessGate"]["input"]
            .as_object_mut()
            .unwrap()
            .remove("optional");
        assert!(!listed(&info)); // Audio lazy input is part of the ABI.
        info["DEAS_VideoPostprocessGate"] = gate;
        info["DEAS_VideoPostprocessGate"]["output"] = json!(["STRING"]);
        assert!(!listed(&info));
    }

    #[test]
    fn dial_nodes_are_listed_only_when_the_optional_pack_registers_them() {
        let base = crate::validate_base_url("http://127.0.0.1:8188").unwrap();
        let listed = |info: &Value| -> Vec<String> {
            parse(&base, info).unwrap()["allowlist"]["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|n| n.as_str())
                .filter(|n| n.starts_with("MAIDial"))
                .map(String::from)
                .collect()
        };
        let mut info = nodes();
        assert!(listed(&info).is_empty());
        info["MAIDialRack"] = json!({});
        assert_eq!(listed(&info), ["MAIDialRack"]);
        info["MAIDialHoldMap"] = json!({});
        assert_eq!(listed(&info), ["MAIDialRack", "MAIDialHoldMap"]);
        // Other nodes of the pack are not part of any recipe.
        info["MAIMakeDial"] = json!({});
        assert_eq!(listed(&info).len(), 2);
    }

    #[test]
    fn derope_keep_background_discovery_requires_the_actual_recover_abi() {
        let base = crate::validate_base_url("http://127.0.0.1:8188").unwrap();
        let mut info = nodes();
        assert_eq!(
            parse(&base, &info).unwrap()["allowlist"]["deropeKeepBackground"],
            false
        );
        info["DaSiWaH3DeropeRecover"] = json!({});
        assert_eq!(
            parse(&base, &info).unwrap()["allowlist"]["deropeKeepBackground"],
            false
        );
        for group in ["required", "optional"] {
            info["DaSiWaH3DeropeRecover"] = json!({"input":{group:{"baseline":["IMAGE"],"keep_background":["BOOLEAN",{"default":false}]}},"output":["IMAGE"]});
            assert_eq!(
                parse(&base, &info).unwrap()["allowlist"]["deropeKeepBackground"],
                true
            );
            for field in ["baseline", "keep_background"] {
                let mut bad = info.clone();
                bad["DaSiWaH3DeropeRecover"]["input"][group][field] = json!(["STRING"]);
                assert_eq!(
                    parse(&base, &bad).unwrap()["allowlist"]["deropeKeepBackground"],
                    false
                );
                bad["DaSiWaH3DeropeRecover"]["input"][group]
                    .as_object_mut()
                    .unwrap()
                    .remove(field);
                assert_eq!(
                    parse(&base, &bad).unwrap()["allowlist"]["deropeKeepBackground"],
                    false
                );
            }
            info["DaSiWaH3DeropeRecover"]["output"] = json!(["MASK"]);
            assert_eq!(
                parse(&base, &info).unwrap()["allowlist"]["deropeKeepBackground"],
                false
            );
        }
    }

    #[test]
    fn h3_latent_sharpness_requires_the_tier_input() {
        let base = crate::validate_base_url("http://127.0.0.1:8188").unwrap();
        let mut info = nodes();
        let ready =
            |info: &Value| parse(&base, info).unwrap()["allowlist"]["h3LatentSharpness"] == true;
        assert!(!ready(&info));
        info["DaSiWaH3TiledUpscale"] = json!({"input":{"optional":{"upscale_sharpness":["INT",{"default":1,"min":1,"max":6}]}}});
        assert!(ready(&info));
        info["DaSiWaH3TiledUpscale"]["input"]["optional"]["upscale_sharpness"][1]["max"] = json!(4);
        assert!(!ready(&info));
    }

    #[test]
    fn h3_low_vram_tiling_requires_the_0_5_62_inputs() {
        let base = crate::validate_base_url("http://127.0.0.1:8188").unwrap();
        let mut info = nodes();
        let ready =
            |info: &Value| parse(&base, info).unwrap()["allowlist"]["h3LowVramTiling"] == true;
        assert!(!ready(&info));
        // DaSiWa node pack 0.5.62: nodes_minimax_h3_tiled_upscale.py::LOW_VRAM_INPUTS.
        info["DaSiWaH3TiledUpscale"] = json!({"input":{"optional":{
            "temporal_join":[["crossfade","prefix"],{"default":"crossfade"}],
            "tile_references":[["full","crop_video","crop_all"],{"default":"full"}],
            "tile_memory_estimate":["BOOLEAN",{"default":true}],
            "weight_residency":[["auto","keep","stream"],{"default":"auto"}],
            "max_resident_gb":["FLOAT",{"default":0.0}]
        }}});
        assert!(ready(&info));
        for field in [
            "temporal_join",
            "tile_references",
            "tile_memory_estimate",
            "weight_residency",
            "max_resident_gb",
        ] {
            let mut bad = info.clone();
            bad["DaSiWaH3TiledUpscale"]["input"]["optional"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert!(!ready(&bad), "{field}");
        }
        info["DaSiWaH3TiledUpscale"]["input"]["optional"]["temporal_join"][0] =
            json!(["crossfade"]);
        assert!(!ready(&info));
    }

    #[test]
    fn rtx_disk_output_requires_the_0_5_71_disk_output_combo() {
        let base = crate::validate_base_url("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let ready =
            |info: &Value| parse(&base, info).unwrap()["allowlist"]["rtxDiskOutput"].clone();
        assert_eq!(ready(&info), false);
        // DaSiWa node pack 0.5.71: nodes/nodes_rtx_upscaler_refiner.py::INPUT_TYPES.
        info["DaSiWa_RTX_UpscalerRefiner"]["input"]["optional"]["disk_output"] =
            json!([["off", "auto", "always"], {"default": "off"}]);
        assert_eq!(ready(&info), true);
        for bad in [
            // A mode list without "auto" cannot answer the Automatic choice.
            json!([["off", "always"], {}]),
            json!(["BOOLEAN", {"default": false}]),
            Value::Null,
        ] {
            let mut missing = info.clone();
            missing["DaSiWa_RTX_UpscalerRefiner"]["input"]["optional"]["disk_output"] = bad;
            assert_eq!(ready(&missing), false);
        }
    }

    #[test]
    fn h3_regenerate_start_requires_the_0_5_68_refine_start_schema() {
        let base = crate::validate_base_url("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let start =
            |info: &Value| parse(&base, info).unwrap()["allowlist"]["h3RegenerateStart"].clone();
        assert_eq!(start(&info), false);
        // DaSiWa node pack 0.5.68: nodes/nodes_minimax_h3_regenerate.py::INPUT_TYPES.
        info["DaSiWaH3HiResRegenerate"] = json!({"input":{"optional":{
            "refine_start":["FLOAT",{"default":0.6,"min":0.0,"max":0.909375,"step":0.01}]
        }}});
        assert_eq!(start(&info), true);
        for bad in [
            json!(["INT",{"min":0,"max":1}]),
            json!(["FLOAT",{"min":0.0,"max":1.0}]),
            Value::Null,
        ] {
            info["DaSiWaH3HiResRegenerate"]["input"]["optional"]["refine_start"] = bad;
            assert_eq!(start(&info), false);
        }
    }

    #[test]
    fn h3_regenerate_tuning_requires_both_optional_numeric_input_schemas() {
        let base = crate::validate_base_url("http://127.0.0.1:8188").unwrap();
        let mut info = nodes();
        let tuning =
            |info: &Value| parse(&base, info).unwrap()["allowlist"]["h3RegenerateTuning"].clone();
        assert_eq!(tuning(&info), false);
        // DaSiWa node pack 0.5.55: nodes/nodes_minimax_h3_regenerate.py::INPUT_TYPES.
        let schema = json!({"input":{"optional":{
            "denoise":["FLOAT",{"default":1.0,"min":0.0,"max":1.0,"step":0.01}],
            "upscale_sharpness":["INT",{"default":1,"min":1,"max":6,"step":1}]
        }}});
        info["DaSiWaH3HiResRegenerate"] = schema.clone();
        assert_eq!(tuning(&info), true);
        for field in ["denoise", "upscale_sharpness"] {
            for bad in [
                Value::Null,
                json!({"0":"FLOAT","1":{"min":0,"max":1}}),
                json!([]),
                json!(["FLOAT"]),
                json!(["INT"]),
                json!(["FLOAT", null]),
                json!(["INT",{"min":1,"max":6},{}]),
                json!(["STRING",{"min":0,"max":1}]),
            ] {
                info["DaSiWaH3HiResRegenerate"] = schema.clone();
                info["DaSiWaH3HiResRegenerate"]["input"]["optional"][field] = bad.clone();
                assert_eq!(tuning(&info), false, "{field}: {bad}");
            }
            for (bound, valid) in [
                ("min", if field == "denoise" { 0 } else { 1 }),
                ("max", if field == "denoise" { 1 } else { 6 }),
            ] {
                for bad in [json!("1"), json!(true), Value::Null, json!(valid + 1)] {
                    info["DaSiWaH3HiResRegenerate"] = schema.clone();
                    info["DaSiWaH3HiResRegenerate"]["input"]["optional"][field][1][bound] =
                        bad.clone();
                    assert_eq!(tuning(&info), false, "{field}.{bound}: {bad}");
                }
            }
            info["DaSiWaH3HiResRegenerate"] = schema.clone();
            info["DaSiWaH3HiResRegenerate"]["input"]["optional"][field][0] =
                json!(if field == "denoise" { "INT" } else { "FLOAT" });
            assert_eq!(tuning(&info), false, "wrong type: {field}");
            info["DaSiWaH3HiResRegenerate"] = schema.clone();
            let spec = info["DaSiWaH3HiResRegenerate"]["input"]["optional"]
                .as_object_mut()
                .unwrap()
                .remove(field)
                .unwrap();
            assert_eq!(tuning(&info), false, "missing: {field}");
            info["DaSiWaH3HiResRegenerate"]["input"]["required"][field] = spec;
            assert_eq!(
                tuning(&info),
                false,
                "required instead of optional: {field}"
            );
        }
        for malformed in [json!({}), json!({"input":{"optional":[]}})] {
            info["DaSiWaH3HiResRegenerate"] = malformed;
            assert_eq!(tuning(&info), false);
        }
        info["DaSiWaH3HiResRegenerate"] = schema;
        info["DaSiWaH3HiResRegenerate"]["input"]["optional"]["denoise"][1]["min"] = json!(0);
        info["DaSiWaH3HiResRegenerate"]["input"]["optional"]["denoise"][1]["max"] = json!(1);
        assert_eq!(tuning(&info), true);
    }

    #[test]
    fn seamless_loop_is_listed_only_with_its_audio_inputs() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let listed = |info: &Value| {
            parse(&base, info).unwrap()["allowlist"]["nodes"]
                .as_array()
                .unwrap()
                .contains(&json!("DaSiWa_SeamlessLoop"))
        };
        // Installed 0.5.40 pack: IMAGE in/out only.
        info["DaSiWa_SeamlessLoop"] =
            json!({"input":{"required":{"images":["IMAGE"]}},"output":["IMAGE"]});
        assert!(!listed(&info));
        let new = json!({"input":{"required":{"images":["IMAGE"]},"optional":{
            "model_name":[["rife_v4.26.safetensors"]],"exact_endpoint":["BOOLEAN",{"default":false}],
            "interpolation_backend":[["RIFE / FILM","RTX Frame Generation"]],
            "audio":["AUDIO"],"frame_rate":["FLOAT",{"default":0.0}],
            "audio_loop":[["Crossfade","Beat-aware"],{"default":"Crossfade"}]}},"output":["IMAGE","AUDIO"]});
        info["DaSiWa_SeamlessLoop"] = new.clone();
        assert!(listed(&info));
        info["DaSiWa_SeamlessLoop"]["input"]["optional"]["audio_loop"] =
            json!(["COMBO",{"options":["Crossfade","Beat-aware"]}]);
        assert!(listed(&info)); // V3 combo form.
        for (field, value) in [
            ("audio_loop", json!([["Crossfade"]])),
            ("frame_rate", json!(["INT"])),
            ("audio", json!(["IMAGE"])),
        ] {
            info["DaSiWa_SeamlessLoop"] = new.clone();
            info["DaSiWa_SeamlessLoop"]["input"]["optional"][field] = value;
            assert!(!listed(&info), "{field}");
        }
        info["DaSiWa_SeamlessLoop"] = new;
        info["DaSiWa_SeamlessLoop"]["output"] = json!(["IMAGE"]);
        assert!(!listed(&info));
    }

    #[test]
    fn latent_post_upscale_catalogs_use_own_safe_model_choices() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        info["DaSiWaH3TiledUpscale"] = json!({"input":{"required":{"upscale_model":[[
            "interpolation", "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
            "H3/minimax_h3_latent_upscaler_3d_conv_v1_fp16.sft",
            r"H3\minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
            "../minimax_h3_latent_upscaler.safetensors", "other.safetensors",
            "minimax_h3_latent_upscaler.pt", "ltx-spatial-upscaler.safetensors"
        ]]}}});
        // Retain the legacy multipass core catalog; only new post-upscale selection is family-strict.
        info["LatentUpscaleModelLoader"] = json!({"input":{"required":{"model_name":["COMBO",{"options":["old.safetensors","ltx-2.3-spatial-upscaler-x2-1.1.safetensors"]}]}}});
        let result = parse(&base, &info).unwrap();
        assert_eq!(
            result["allowlist"]["h3LatentUpscaleModels"],
            json!([
                "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
                "H3/minimax_h3_latent_upscaler_3d_conv_v1_fp16.sft",
                r"H3\minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors"
            ])
        );
        assert_eq!(
            result["allowlist"]["latentUpscaleModels"],
            json!([
                "old.safetensors",
                "ltx-2.3-spatial-upscaler-x2-1.1.safetensors"
            ])
        );
        assert!(result["allowlist"]["nodes"]
            .as_array()
            .unwrap()
            .contains(&json!("DaSiWaH3TiledUpscale")));
    }

    fn nodes() -> Value {
        json!({
            "CheckpointLoaderSimple": {"input":{"required":{"ckpt_name":[["sd/model.safetensors"], {}]}}},
            "CLIPTextEncode": {}, "EmptyLatentImage": {},
            "KSampler": {"input":{"required":{"sampler_name":[["euler", "dpmpp_2m"]],"scheduler":[["normal", "karras"]]}}},
            "VAEDecode": {}, "SaveImage": {}, "UnrelatedNode": {},
            "LoraLoader": {"input":{"required":{"lora_name":[["style/detail.safetensors"], {}]}}},
            "CLIPVisionLoader": {"input":{"required":{"clip_name":[["clip-vit.safetensors"], {}]}}},
            "CLIPVisionEncode": {}, "unCLIPConditioning": {}
        })
    }

    #[test]
    fn music_nodes_and_audio_encoders_are_optional_and_scoped() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let without = parse(&base, &info).unwrap();
        assert_eq!(without["allowlist"]["audioEncoders"], json!([]));
        assert!(!without["allowlist"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "YuE2GenerateMusic"));
        assert_eq!(without["missingNodes"], json!([]));
        for n in crate::jobs_music::MUSIC_NODES {
            if info.get(n).is_none() {
                info[n] = json!({});
            }
        }
        // Core V3 combo shape as captured from the installed backend; unsafe names are dropped silently.
        info["AudioEncoderLoader"] = json!({"input":{"required":{"audio_encoder_name":["COMBO",{"multiselect":false,"options":["sheetsage2_bf16.safetensors","sub/other.safetensors","../escape.safetensors"]}]}}});
        let with = parse(&base, &info).unwrap();
        assert_eq!(
            with["allowlist"]["audioEncoders"],
            json!(["sheetsage2_bf16.safetensors", "sub/other.safetensors"])
        );
        let listed = with["allowlist"]["nodes"].as_array().unwrap();
        assert!([
            "YuE2GenerateMusic",
            "SheetSage2AudioToABC",
            "SaveAudioAdvanced"
        ]
        .iter()
        .all(|n| listed.iter().any(|l| l == n)));
        assert_eq!(with["missingNodes"], without["missingNodes"]);
        info["AudioEncoderLoader"] =
            json!({"input":{"required":{"audio_encoder_name":["COMBO",{"options":"broken"}]}}});
        assert_eq!(
            parse(&base, &info).unwrap()["allowlist"]["audioEncoders"],
            json!([])
        );
    }

    #[test]
    fn qwen_native_encoder_is_optional_and_discovered_only_when_present() {
        let base = reqwest::Url::parse("http://127.0.0.1:8188/").unwrap();
        let mut info = nodes();
        let without = parse(&base, &info).unwrap();
        assert!(!without["allowlist"]["nodes"]
            .as_array()
            .unwrap()
            .contains(&json!("TextEncodeQwenImage21")));
        info["TextEncodeQwenImage21"] = json!({});
        info["DEAS_ImagePromptEncode"] = json!({});
        let with = parse(&base, &info).unwrap();
        assert!(with["allowlist"]["nodes"]
            .as_array()
            .unwrap()
            .contains(&json!("TextEncodeQwenImage21")));
        assert!(with["allowlist"]["nodes"]
            .as_array()
            .unwrap()
            .contains(&json!("DEAS_ImagePromptEncode")));
        assert_eq!(with["missingNodes"], without["missingNodes"]);
    }

    async fn fixture(body: String) -> (String, tokio::task::JoinHandle<String>) {
        fixture_response(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()), Duration::ZERO).await
    }

    async fn fixture_response(
        response: String,
        delay: Duration,
    ) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            loop {
                let mut buffer = [0; 1024];
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                request.extend_from_slice(&buffer[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            tokio::time::sleep(delay).await;
            // Oversize/timeout probes may close before the fixture finishes writing.
            let _ = socket.write_all(response.as_bytes()).await;
            String::from_utf8(request).unwrap()
        });
        (format!("http://{address}/comfy"), task)
    }

    #[tokio::test]
    async fn missing_nodes_are_diagnostics_with_empty_dependent_choices() {
        for absent in [
            vec!["CheckpointLoaderSimple"],
            vec!["KSampler"],
            REQUIRED_NODES.to_vec(),
        ] {
            let mut info = nodes();
            for name in &absent {
                info.as_object_mut().unwrap().remove(*name);
            }
            let (base, request) = fixture(info.to_string()).await;
            let result = recipe_prerequisites(base, None).await.unwrap();
            assert_eq!(result["missingNodes"], json!(absent));
            assert_eq!(
                result["allowlist"]["nodes"],
                json!(REQUIRED_NODES
                    .iter()
                    .copied()
                    .filter(|n| !absent.contains(n))
                    .chain([
                        "LoraLoader",
                        "CLIPVisionLoader",
                        "CLIPVisionEncode",
                        "unCLIPConditioning"
                    ])
                    .collect::<Vec<_>>())
            );
            if absent.contains(&"CheckpointLoaderSimple") {
                assert_eq!(result["allowlist"]["checkpoints"], json!([]));
            }
            if absent.contains(&"KSampler") {
                assert_eq!(result["allowlist"]["samplers"], json!([]));
                assert_eq!(result["allowlist"]["schedulers"], json!([]));
            }
            assert_eq!(result["generationReady"], false);
            request.await.unwrap();
        }
    }

    #[tokio::test]
    async fn drops_unsafe_or_duplicate_enum_choices_without_normalizing() {
        // A custom node may register `beta57` twice or use a name with spaces or brackets.
        for (field, key, good) in [
            ("sampler_name", "samplers", "euler"),
            ("scheduler", "schedulers", "beta57"),
        ] {
            let mut info = nodes();
            info["KSampler"]["input"]["required"][field][0] = json!([
                "",
                " normal",
                "normal\u{0000}",
                "AYS (30+)",
                "../normal",
                "n".repeat(65),
                good,
                "simple",
                good
            ]);
            let (base, request) = fixture(info.to_string()).await;
            let result = recipe_prerequisites(base, None).await.unwrap();
            assert_eq!(result["allowlist"][key], json!([good, "simple"]));
            request.await.unwrap();
        }
    }

    #[tokio::test]
    async fn rejects_non_string_enum_choices() {
        for (field, choices) in [("scheduler", json!([null])), ("sampler_name", json!([42]))] {
            let mut info = nodes();
            info["KSampler"]["input"]["required"][field][0] = choices.clone();
            let (base, request) = fixture(info.to_string()).await;
            assert!(
                recipe_prerequisites(base, None).await.is_err(),
                "accepted KSampler.{field}: {choices}"
            );
            request.await.unwrap();
        }
    }

    /// One oddly named file (spaces, umlauts, traversal) must not block every other model.
    #[tokio::test]
    async fn drops_unsafe_or_duplicate_model_files_without_normalizing() {
        for name in [
            "../model.safetensors",
            "/model.safetensors",
            "dir\\..\\model.safetensors",
            "https://host/model",
            " model.safetensors",
            "dir//model",
            "dir/./model",
            "dir/model.safetensors ",
            "C:/model.safetensors",
        ] {
            let mut info = nodes();
            info["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"][0] =
                json!([name, "ok.safetensors", "ok.safetensors"]);
            let (base, request) = fixture(info.to_string()).await;
            let result = recipe_prerequisites(base, None).await.unwrap();
            assert_eq!(
                result["allowlist"]["checkpoints"],
                json!(["ok.safetensors"]),
                "kept {name:?}"
            );
            request.await.unwrap();
        }
        let mut info = nodes();
        info["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"][0] =
            json!(["m".repeat(256)]);
        // GGUF dual text encoders are file combos too: one odd name must not reject the backend.
        info["DualCLIPLoaderGGUF"] = json!({"input":{"required":{"clip_name1":[[" odd.gguf", "ok.gguf", "ok.gguf"]],"type":[["flux"]]}}});
        let (base, request) = fixture(info.to_string()).await;
        let result = recipe_prerequisites(base, None).await.unwrap();
        assert_eq!(result["allowlist"]["checkpoints"], json!([]));
        assert_eq!(
            result["allowlist"]["ggufDualTextEncoders"],
            json!(["ok.gguf"])
        );
        request.await.unwrap();
        // ComfyUI lists user files with spaces and non-ASCII letters as they are; they stay usable.
        let mut info = nodes();
        info["LoraLoader"]["input"]["required"]["lora_name"][0] = json!([
            "MiniMaxH3/MM-H3 - Ahegao Face.safetensors",
            "Größe/模型 v2.safetensors",
            r"Größe\模型 v2.safetensors"
        ]);
        let (base, request) = fixture(info.to_string()).await;
        let result = recipe_prerequisites(base, None).await.unwrap();
        assert_eq!(
            result["allowlist"]["loras"],
            json!([
                "MiniMaxH3/MM-H3 - Ahegao Face.safetensors",
                "Größe/模型 v2.safetensors",
                r"Größe\模型 v2.safetensors"
            ])
        );
        request.await.unwrap();
    }

    #[tokio::test]
    async fn rejected_object_info_is_logged_for_the_user() {
        crate::reset_backend_probe_diagnostics();
        let mut info = nodes();
        info["KSampler"]["input"]["required"]["scheduler"][0] = json!([null]);
        let (base, request) = fixture(info.to_string()).await;
        assert!(recipe_prerequisites(base, None).await.is_err());
        request.await.unwrap();
        // Sibling rejection tests share the once-per-minute limiter; only presence is stable.
        assert!(crate::logs::after(0)
            .iter()
            .any(|e| e.text.contains("prerequisites rejected: object_info ")));
    }

    #[tokio::test]
    async fn malformed_present_combo_schema_fails_closed() {
        for schema in [
            json!([["model"], null]),
            json!([["model"], {}, {}]),
            json!({"0":["model"]}),
            json!([]),
            json!("CHECKPOINT"),
            json!(["CHECKPOINT"]),
            json!([null]),
        ] {
            for (node, field) in [
                ("CheckpointLoaderSimple", "ckpt_name"),
                ("KSampler", "sampler_name"),
                ("KSampler", "scheduler"),
            ] {
                let mut info = nodes();
                info[node]["input"]["required"][field] = schema.clone();
                let (base, request) = fixture(info.to_string()).await;
                assert!(
                    recipe_prerequisites(base, None).await.is_err(),
                    "accepted {node}.{field}: {schema}"
                );
                request.await.unwrap();
            }
        }
    }

    #[tokio::test]
    async fn empty_model_inventory_is_not_generation_readiness() {
        let mut info = nodes();
        info["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"] = json!([[]]);
        let (base, request) = fixture(info.to_string()).await;
        let result = recipe_prerequisites(base, None).await.unwrap();
        assert_eq!(result["allowlist"]["checkpoints"], json!([]));
        assert_eq!(result["missingNodes"], json!([]));
        assert_eq!(result["generationReady"], false);
        request.await.unwrap();
    }

    #[tokio::test]
    async fn rejects_invalid_object_info_or_missing_present_node_fields() {
        let mut cases = vec![json!([]), json!(null), json!({"KSampler":null})];
        for node in ["CheckpointLoaderSimple", "KSampler"] {
            let mut info = nodes();
            info[node] = json!({});
            cases.push(info);
        }
        for info in cases {
            let (base, request) = fixture(info.to_string()).await;
            assert!(recipe_prerequisites(base, None).await.is_err());
            request.await.unwrap();
        }
    }

    #[tokio::test]
    async fn http_errors_do_not_become_missing_node_diagnostics() {
        for status in [401, 403, 404, 500] {
            let response = format!(
                "HTTP/1.1 {status} Error\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            );
            let (base, request) = fixture_response(response, Duration::ZERO).await;
            let error = recipe_prerequisites(base, None).await.unwrap_err();
            assert!(error.contains(&format!("HTTP {status}")), "{error}");
            request.await.unwrap();
        }
    }

    #[tokio::test]
    async fn rejects_html_and_invalid_json() {
        for body in ["<html>Not ComfyUI</html>", "{broken"] {
            let (base, request) = fixture(body.into()).await;
            assert!(recipe_prerequisites(base, None)
                .await
                .unwrap_err()
                .contains("invalid JSON"));
            request.await.unwrap();
        }
    }

    #[tokio::test]
    async fn redirects_never_contact_the_destination() {
        let destination = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let response = format!(
            "HTTP/1.1 302 Found\r\nLocation: http://{}/object_info\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            destination.local_addr().unwrap()
        );
        let (base, request) = fixture_response(response, Duration::ZERO).await;
        assert!(recipe_prerequisites(base, None)
            .await
            .unwrap_err()
            .contains("HTTP 302"));
        request.await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(100), destination.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn bounds_declared_object_info_response_bytes() {
        // `/object_info` alone carries the 128 MiB bound (0.3.76, large LoRA libraries); a
        // declared Content-Length past it is rejected before the body is read, so the wall
        // is cheap to prove. The shared 16 MiB bound for every other endpoint - declared
        // and chunked - is pinned in the lib tests.
        let size = crate::MAX_OBJECT_INFO_BYTES + 1;
        let declared =
            format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n");
        let (base, request) = fixture_response(declared, Duration::ZERO).await;
        assert!(recipe_prerequisites(base, None)
            .await
            .unwrap_err()
            .contains("response size limit"));
        request.await.unwrap();
    }

    #[test]
    fn only_loopback_discovery_gets_the_longer_request_budget() {
        for (base, seconds) in [
            ("http://127.0.0.1:8188", 45),
            ("http://[::1]:8188", 45),
            ("http://localhost:8188", 45),
            ("http://192.0.2.1:8188", 10),
            ("https://backend.example/comfy", 10),
        ] {
            let base = crate::validate_base_url(base).unwrap();
            assert_eq!(
                crate::classic_discovery_timeout(&base),
                Duration::from_secs(seconds)
            );
        }
    }

    #[tokio::test]
    async fn rejects_unsafe_base_urls_before_network_access() {
        for base in [
            "file:///etc/passwd",
            "http://@localhost:8188",
            "http://user:secret@localhost:8188",
            "http://localhost:8188/?token=x",
            "http://localhost:8188/#fragment",
            "not a url",
        ] {
            assert!(recipe_prerequisites(base.into(), None).await.is_err());
        }
    }

    #[test]
    fn command_is_registered_with_local_read_only_permission() {
        assert!(include_str!("main.rs").contains("deas::native_recipe_prerequisites,"));
        let permissions: toml::Value =
            toml::from_str(include_str!("../permissions/api.toml")).unwrap();
        let permission = permissions["permission"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["identifier"].as_str() == Some("allow-native-recipe-prerequisites"))
            .expect("dedicated read-only permission missing");
        assert_eq!(
            permission["commands"]["allow"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["native_recipe_prerequisites"]
        );
        let capability: Value =
            serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
        assert_eq!(capability["local"], true);
        assert!(capability.get("remote").is_none());
        assert_eq!(capability["windows"], json!(["main"]));
        assert!(capability["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("allow-native-recipe-prerequisites")));
    }

    #[test]
    fn gguf_encoder_catalogs_are_independent_and_optional() {
        let base = crate::validate_base_url("http://127.0.0.1:8199").unwrap();
        let mut info = nodes();
        let empty = parse(&base, &info).unwrap();
        assert_eq!(empty["allowlist"]["ggufTextEncoders"], json!([]));
        info["CLIPLoaderGGUF"] = json!({"input":{"required":{"clip_name":[["encoder.gguf","plain.safetensors"]],"type":[["wan"]]}}});
        info["DualCLIPLoaderGGUF"] = json!({"input":{"required":{"clip_name1":[["gemma.gguf","projection.safetensors"]],"clip_name2":[["gemma.gguf","projection.safetensors"]],"type":[["ltxv"]]}}});
        let allow = parse(&base, &info).unwrap()["allowlist"].clone();
        assert_eq!(
            allow["ggufTextEncoders"],
            json!(["encoder.gguf", "plain.safetensors"])
        );
        assert_eq!(
            allow["ggufDualTextEncoders"],
            json!(["gemma.gguf", "projection.safetensors"])
        );
        assert_eq!(allow["ggufClipTypes"], json!(["wan"]));
        assert_eq!(allow["ggufDualClipTypes"], json!(["ltxv"]));
        assert!(allow["nodes"]
            .as_array()
            .unwrap()
            .contains(&json!("CLIPLoaderGGUF")));
        assert!(allow["nodes"]
            .as_array()
            .unwrap()
            .contains(&json!("DualCLIPLoaderGGUF")));
    }

    #[test]
    #[ignore = "read-only actual KJ schema replay; set DEAS_KJ_PREVIEW_SCHEMA to exported object_info entry"]
    fn video_preview_actual_kj_schema_replay() {
        let path = std::env::var_os("DEAS_KJ_PREVIEW_SCHEMA").unwrap();
        let actual: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let mut info = nodes();
        info["ModelPreviewOverrideKJ"] = actual;
        info["VAELoader"] =
            json!({"input":{"required":{"vae_name":[["LTX2/taeltx2_3.safetensors"]]}}});
        let result = video_previews(&info);
        assert_eq!(
            result["minimax-h3"],
            json!({"decoder":"tiny","model":"MiniMaxH3/taeh3.safetensors"})
        );
        assert_eq!(
            result["ltx-2"],
            json!({"decoder":"vae","model":"LTX2/taeltx2_3.safetensors"})
        );
        println!("Actual KJ preview discovery: {result}");
    }

    /// Real object_info shapes: core v3 combo (with spaces), KJNodes v1 combo (with `++`, `disabled`).
    #[tokio::test]
    async fn lists_option_nodes_and_choices_in_both_combo_forms() {
        let mut info = nodes();
        info["ModelAttentionBackend"] = json!({"input":{"required":{"model":["MODEL"],"attention":["COMBO",{"default":"pytorch attention","options":["pytorch attention","comfy kitchen attention"]}]}}});
        info["PathchSageAttentionKJ"] = json!({"input":{"required":{"model":["MODEL"],"sage_attention":[["disabled","auto","sageattn_qk_int8_pv_fp8_cuda++","bad\u{0000}"],{"default":false}]}}});
        info["VAEDecodeTiled"] = json!({});
        let (base, request) = fixture(info.to_string()).await;
        let result = recipe_prerequisites(base, None).await.unwrap();
        let allow = &result["allowlist"];
        assert_eq!(
            allow["attention"],
            json!(["pytorch attention", "comfy kitchen attention"])
        );
        assert_eq!(
            allow["sage"],
            json!(["auto", "sageattn_qk_int8_pv_fp8_cuda++"])
        );
        assert_eq!(allow["compile"], json!([]));
        let listed = allow["nodes"].as_array().unwrap();
        for node in [
            "ModelAttentionBackend",
            "PathchSageAttentionKJ",
            "VAEDecodeTiled",
        ] {
            assert!(listed.contains(&json!(node)), "{node}");
        }
        assert!(!listed.contains(&json!("EasyCache")));
        request.await.unwrap();
    }

    /// `DEAS_LIVE_COMFY=http://127.0.0.1:8199 cargo test --lib live_option_choices -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live_option_choices() {
        let result = recipe_prerequisites(std::env::var("DEAS_LIVE_COMFY").unwrap(), None)
            .await
            .unwrap();
        let allow = &result["allowlist"];
        println!(
            "nodes {}\nattention {}\nsage {}\ncompile {}",
            allow["nodes"], allow["attention"], allow["sage"], allow["compile"]
        );
        assert!(allow["attention"]
            .as_array()
            .unwrap()
            .contains(&json!("pytorch attention")));
    }

    #[tokio::test]
    async fn discovers_exact_core_choices_with_prefixed_get() {
        let (base, request) = fixture(nodes().to_string()).await;
        let mut result = recipe_prerequisites(base.clone(), None).await.unwrap();
        // One key more than the json! literal below can expand (macro recursion limit).
        assert_eq!(
            result["allowlist"]
                .as_object_mut()
                .unwrap()
                .remove("h3RegenerateStart"),
            Some(json!(false))
        );
        assert_eq!(
            result["allowlist"]
                .as_object_mut()
                .unwrap()
                .remove("relayVsrStream"),
            Some(json!(false))
        );
        // Also outside the literal above: the exact-equality fixture predates the newer capability flags.
        assert_eq!(
            result["allowlist"]
                .as_object_mut()
                .unwrap()
                .remove("rtxDiskOutput"),
            Some(json!(false))
        );
        assert_eq!(
            result,
            json!({
                "baseUrl": format!("{base}/"), "recipeId":"checkpoint-text-to-image-diagnostic", "version":1,
                "allowlist":{
                    "nodes":["CheckpointLoaderSimple","CLIPTextEncode","EmptyLatentImage","KSampler","VAEDecode","SaveImage","LoraLoader","CLIPVisionLoader","CLIPVisionEncode","unCLIPConditioning"],
                    "checkpoints":["sd/model.safetensors"], "loras":["style/detail.safetensors"], "images":[], "videos":[], "samplers":["euler","dpmpp_2m"], "schedulers":["normal","karras"],
                    "diffusionModels":[], "ggufDiffusionModels":[], "ggufTextEncoders":[], "ggufClipTypes":[], "ggufDualTextEncoders":[], "ggufDualClipTypes":[], "textEncoders":[], "dualTextEncoders":[], "dualClipTypes":[], "clipTypes":[], "vaes":[], "visionModels":["clip-vit.safetensors"], "attention":[], "sage":[], "compile":[], "upscaleModels":[], "latentUpscaleModels":[], "h3LatentUpscaleModels":[], "frameInterpolationModels":[], "rtxUpscaleModes":[], "audioEncoders":[], "videoPreviews":{}, "faceRefineStill":false, "deropeKeepBackground":false, "h3LatentSharpness":false, "h3LowVramTiling":false, "h3RegenerateOriginal":false, "h3RegenerateTuning":false, "h3RegenerateTemporal":false
                }, "missingNodes":[], "generationReady":false
            })
        );
        assert!(request
            .await
            .unwrap()
            .starts_with("GET /comfy/api/object_info HTTP/1.1\r\n"));
    }
}
