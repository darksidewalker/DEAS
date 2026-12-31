//! Model-family detection driven by the data-only family plugin `src/families/builtin.json`
//! (shared with the frontend, which reads loaders, pipelines and defaults from it). Like SwarmUI's
//! class sorter it reads only the safetensors header: `modelspec.architecture` first, then key
//! signatures; the cached CivitAI base model is the fallback for other formats. For LoRAs the law
//! is stricter (LORA FAMILY ROUTING): kohya's `ss_base_model_version`/`ss_network_module` tokens
//! and positive tensor signatures outrank an architecture claim a family cannot confirm by
//! signature — upload tooling stamps `modelspec.architecture` wrong constantly.
use serde::{Deserialize, Serialize};

mod ace_music_flash;
mod ace_step;

/// Automatic ACE identity provenance, independent of a user's family declaration.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FamilyEvidence {
    Header,
    Filename,
    Unresolved,
    Conflict,
}
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::OnceLock;

/// Headers of large quantized checkpoints stay well below this; anything bigger is not trusted.
const MAX_HEADER: u64 = 64 << 20;
const MAX_STRING: u64 = 1 << 24;
const MAX_VALUES: u64 = 1 << 20;
const MAX_GGUF_DIMS: u32 = 8;

#[derive(Deserialize)]
struct ForgeVariant {
    dialect: String,
    #[serde(default)]
    bases: Vec<String>,
}

#[derive(Deserialize)]
struct Family {
    id: String,
    loader: String,
    #[serde(default)]
    components: std::collections::HashMap<String, Vec<String>>,
    #[serde(default)]
    forge: Option<String>,
    /// Further Prompt Forge dialects this family is written for (SDXL: Pony), each reached by its
    /// own name or by the model bases it lists, ahead of the family's main dialect.
    #[serde(default, rename = "forgeVariants")]
    forge_variants: Vec<ForgeVariant>,
    #[serde(default, rename = "clipType")]
    clip_type: Option<String>,
    /// Feature width the DiT's text projection takes (MiniMax H3: `condition_proj.weight`
    /// [5376, 5120], measured on every local H3 checkpoint 2026-12-17). A text encoder of another
    /// width fails only at sampling with a raw `mat1 and mat2` error, so it is refused up front.
    #[serde(default, rename = "textEncoderWidth")]
    text_encoder_width: Option<u64>,
    #[serde(default, rename = "skipLayerCount")]
    skip_layer_count: Option<u64>,
    #[serde(default)]
    multiple: Option<u64>,
    #[serde(default, rename = "temporalLatent")]
    temporal_latent: bool,
    /// Image families the Dial Rack steers (docs/DIALS.md): the pack's own family name, which a dial
    /// file records as `model_family`. MiniMax H3 is not declared here; its rack has its own arms.
    #[serde(default)]
    dials: Option<String>,
    architectures: Vec<String>,
    bases: Vec<String>,
    model: Vec<Vec<String>>,
    lora: Vec<Vec<String>>,
    /// Lowercase file-name substrings for variants that share a header with their base
    /// (Qwen Image 2.1 Turbo declares the same architecture as the base model).
    #[serde(default, rename = "fileMatch")]
    file_match: Vec<String>,
    /// Latent node the family's image recipe creates; `EmptyLatentImage` when absent.
    #[serde(default)]
    latent: Option<String>,
    /// `"zero"` replaces the encoded negative with `ConditioningZeroOut` (cfg-1 distilled models).
    #[serde(default)]
    negative: Option<String>,
    /// Model-sampling patch the family's recipe chains after the model (e.g. `ModelSamplingAuraFlow`).
    #[serde(default)]
    patch: Option<Patch>,
    /// Header tensor shapes that must match, because architectures share a key set (Z-Image 3840 vs Lumina2 2304).
    #[serde(default, rename = "modelShapes")]
    model_shapes: Vec<ShapeRule>,
    /// Scheduler node that derives the sigmas from steps/canvas (Flux2Scheduler), replacing KSampler.
    #[serde(default, rename = "sigmaNode")]
    sigma_node: Option<String>,
    /// Conditioning node that also carries the latent (Mage-Flow's TextEncodeMageFlowEdit: outputs positive/negative/latent).
    #[serde(default, rename = "encodeNode")]
    encode_node: Option<String>,
    /// Conditioning node that carries prompt+canvas and the image latent as an extra output
    /// (MiniMax H3 Image's MiniMaxH3ImageConditioning: outputs positive/latent; the negative stays
    /// a separate `ConditioningZeroOut` via `negative: "zero"`). `latent` is the 0-based output index.
    #[serde(default, rename = "condNode")]
    cond_node: Option<CondNode>,
    /// Image/video pipeline ids this family's native recipes implement.
    #[serde(default)]
    pipelines: Vec<String>,
    /// GGUF loader node a variant needs instead of `UnetLoaderGGUF` (HyperFlow GGUFs carry no `general.architecture`).
    #[serde(default, rename = "ggufLoader")]
    gguf_loader: Option<String>,
    /// Safetensors loader node a variant needs instead of `UNETLoader` (HyperFlow safetensors carry the two-time tensors the stock loader ignores).
    #[serde(default, rename = "safetensorsLoader")]
    safetensors_loader: Option<String>,
    /// Sigma node a video recipe emits instead of the sigma-shift + `BasicScheduler` chain.
    #[serde(default, rename = "videoSigmaNode")]
    video_sigma_node: Option<String>,
    /// Sampler the distilled model must run with; anything else fails validation.
    #[serde(default, rename = "fixedSampler")]
    fixed_sampler: Option<String>,
    /// Allowed step counts when the model only samples fixed schedules.
    #[serde(default, rename = "stepChoices")]
    step_choices: Vec<u64>,
    /// Video recipe points: the model-slot layout of a multi-file checkpoint family.
    #[serde(default)]
    video: VideoPoints,
    /// A checkpoint family that also runs from separate diffusion / text encoder / VAE files.
    #[serde(default)]
    split: Option<Split>,
}

/// The separate-files form of a checkpoint family: how its bare diffusion model is recognized in
/// `diffusion_models`/`unet`, and which companion architectures fit. Loader and picker fields of
/// the same object (`clipType`, `clip`, `textEncoders`, `vaes`) are read by the frontend.
#[derive(Deserialize)]
struct Split {
    #[serde(default)]
    components: std::collections::HashMap<String, Vec<String>>,
    model: Vec<Vec<String>>,
    #[serde(default, rename = "modelShapes")]
    model_shapes: Vec<ShapeRule>,
}

/// One file of a checkpoint that ships as several files (Wan 2.2 HIGH/LOW noise pair).
/// The first declared slot is the PRIMARY chain the intent's `model` loads; every LoRA
/// `target` names one of these slot ids, and an untargeted LoRA rides every chain.
#[derive(Deserialize, Default)]
struct ModelSlot {
    id: String,
    #[serde(default)]
    primary: bool,
}

/// A conditioning node that emits the image latent beside the positive conditioning.
#[derive(Deserialize)]
struct CondNode {
    node: String,
    latent: u64,
}

#[derive(Deserialize, Default)]
struct VideoPoints {
    #[serde(default, rename = "modelSlots")]
    model_slots: Vec<ModelSlot>,
    /// Intent/graph family a catalog family runs as when it differs from its own id
    /// (LTX 2.5 runs as `ltx-2`: the compiler differs only in encoder loading).
    #[serde(default, rename = "intentFamily")]
    intent_family: Option<String>,
}

/// True when a header-detected family may back an intent for `expected`: identical ids, or
/// the detected family declares `expected` as its `intentFamily` (a native LTX 2.5 checkpoint
/// detected as `ltx-2.5` is exactly what an `ltx-2` intent loads). The converse does not hold:
/// an `ltx-2` intent naming a 2.3 file is fine, but a `ltx-2.5` intent must not accept 2.3.
pub(crate) fn family_matches_intent(expected: &str, detected: &str) -> bool {
    expected == detected
        || families()
            .iter()
            .find(|f| f.id == detected)
            .is_some_and(|f| f.video.intent_family.as_deref() == Some(expected))
}

/// Slot ids a family declares for a multi-file checkpoint, the primary slot first
/// (Wan 2.2: `["high", "low"]`). Empty means the family loads one checkpoint file,
/// so a LoRA `target` is rejected for it. Future split-checkpoint families bring
/// their own ids here and the gates follow the data.
pub(crate) fn model_slots(family_id: &str) -> Vec<&'static str> {
    let Some(family) = families().iter().find(|f| f.id == family_id) else {
        return Vec::new();
    };
    let mut slots: Vec<&'static str> = family
        .video
        .model_slots
        .iter()
        .filter(|s| s.primary)
        .map(|s| s.id.as_str())
        .collect();
    slots.extend(
        family
            .video
            .model_slots
            .iter()
            .filter(|s| !s.primary)
            .map(|s| s.id.as_str()),
    );
    slots
}

#[derive(Deserialize, Default)]
struct ShapeRule {
    key: String,
    /// Tensor shape prefix; an empty list matches any shape.
    #[serde(default)]
    shape: Vec<u64>,
}

#[derive(Deserialize, Default)]
struct Patch {
    node: String,
    #[serde(default)]
    shift: Option<f64>,
}

/// Image-recipe points a family declares instead of a compiler branch; the defaults are the
/// plain checkpoint graph every unknown architecture keeps.
#[derive(Default)]
pub(crate) struct ImageRecipe {
    pub(crate) skip_layer_count: Option<u64>,
    pub(crate) latent: Option<&'static str>,
    pub(crate) temporal_latent: bool,
    pub(crate) zero_negative: bool,
    pub(crate) patch: Option<(&'static str, f64)>,
    pub(crate) sigma_node: Option<&'static str>,
    pub(crate) encode_node: Option<&'static str>,
    /// (node, latent-output index) of a prompt+canvas conditioning node (MiniMax H3 Image).
    pub(crate) cond_node: Option<(&'static str, u64)>,
}

pub(crate) fn image_recipe(clip_type: &str) -> ImageRecipe {
    families()
        .iter()
        .find(|f| f.clip_type.as_deref() == Some(clip_type))
        .map(recipe_of)
        .unwrap_or_default()
}

/// Recipe by explicit family id: families that share a CLIP type (Chroma / Chroma Radiance) differ in latent.
pub(crate) fn image_recipe_by_id(id: &str) -> Option<ImageRecipe> {
    families().iter().find(|f| f.id == id).map(recipe_of)
}

/// True for an image family whose text path the pinned Dial Rack knows (MOSS-Image, Krea 2).
/// Explicit family id only, like `canvas_grid`: a CLIP type does not name a model.
pub(crate) fn image_dials(family_id: Option<&str>) -> bool {
    family_id
        .and_then(|id| families().iter().find(|f| f.id == id))
        .is_some_and(|f| f.dials.is_some())
}

/// The canvas grid a family's pictures sit on: its `multiple` in the bundled family
/// plugin (PLAN D-15). Every picture- and video-facing family declares one — 8 (sd15,
/// pixart, hunyuan-dit), 16 (anima and 22 more), 32 (MiniMax H3, LTX-2), 64 (SDXL) —
/// and only the music/SAM families, which have no picture canvas at all, declare none.
///
/// Resolved from the EXPLICIT family id only, never from a CLIP type: families share
/// CLIP types while their grids differ, and an invented constraint is worse than none.
/// No family named, unknown family, or a family declaring no grid all answer the plain
/// latent-grid floor, which is the generic wall's own law and never an extra demand.
pub(crate) fn canvas_grid(family_id: Option<&str>) -> u64 {
    family_id
        .and_then(|id| families().iter().find(|f| f.id == id))
        .and_then(|f| f.multiple)
        .unwrap_or(crate::jobs::LATENT_GRID)
}

fn recipe_of(f: &'static Family) -> ImageRecipe {
    ImageRecipe {
        skip_layer_count: f.skip_layer_count,
        latent: f.latent.as_deref(),
        temporal_latent: f.temporal_latent,
        zero_negative: f.negative.as_deref() == Some("zero"),
        patch: f
            .patch
            .as_ref()
            .map(|p| (p.node.as_str(), p.shift.unwrap_or(1.0))),
        sigma_node: f.sigma_node.as_deref(),
        encode_node: f.encode_node.as_deref(),
        cond_node: f.cond_node.as_ref().map(|c| (c.node.as_str(), c.latent)),
    }
}

/// Recipe points the video compiler varies per family: loader node for GGUF variants that
/// ComfyUI-GGUF cannot open on its own, the sigma node replacing the shift/scheduler chain,
/// the sampler the distilled checkpoint must run with and its allowed step counts.
pub(crate) struct VideoRecipe {
    pub(crate) gguf_loader: &'static str,
    pub(crate) safetensors_loader: &'static str,
    pub(crate) sigma_node: Option<&'static str>,
    pub(crate) fixed_sampler: Option<&'static str>,
    pub(crate) step_choices: &'static [u64],
}

pub(crate) fn video_recipe(id: &str) -> VideoRecipe {
    let family = families().iter().find(|f| f.id == id);
    VideoRecipe {
        gguf_loader: family
            .and_then(|f| f.gguf_loader.as_deref())
            .unwrap_or("UnetLoaderGGUF"),
        safetensors_loader: family
            .and_then(|f| f.safetensors_loader.as_deref())
            .unwrap_or("UNETLoader"),
        sigma_node: family.and_then(|f| f.video_sigma_node.as_deref()),
        fixed_sampler: family.and_then(|f| f.fixed_sampler.as_deref()),
        step_choices: family.map(|f| f.step_choices.as_slice()).unwrap_or(&[]),
    }
}

/// True for families that declare pipelines but none of them image ones: they exist only as
/// video recipes and must fail closed in the image compiler.
pub(crate) fn video_only(id: &str) -> bool {
    families().iter().any(|f| {
        f.id == id
            && !f.pipelines.is_empty()
            && !f
                .pipelines
                .iter()
                .any(|p| matches!(p.as_str(), "t2i" | "i2i" | "inpaint" | "edit"))
    })
}

/// The bundled family rules (signatures, components, defaults) that `detect()` reads.
pub(crate) const BUILTIN_FAMILIES: &str = include_str!("../../src/families/builtin.json");

fn families() -> &'static [Family] {
    static FAMILIES: OnceLock<Vec<Family>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        serde_json::from_str(BUILTIN_FAMILIES).expect("bundled family plugin is valid")
    })
}

pub(crate) fn component_matches(id: &str, slot: &str, component: &str) -> Option<bool> {
    let family = families().iter().find(|f| f.id == id)?;
    let components = family
        .components
        .get(slot)
        .or_else(|| family.split.as_ref()?.components.get(slot))?;
    Some(components.iter().any(|id| id == component))
}

/// The text-encoder feature width a family's DiT requires (`textEncoderWidth`), if declared.
pub(crate) fn required_text_encoder_width(id: &str) -> Option<u64> {
    families().iter().find(|f| f.id == id)?.text_encoder_width
}

/// Output feature width of a text-encoder file, read from its token embedding
/// (`*embed_tokens.weight` [vocab, hidden], T5 `shared.weight`). Quantized exports keep that
/// tensor unpacked (int8 / fp8 / bf16 measured on the local H3, Qwen3.5 and Qwen3-VL files);
/// `U8` storage may be bit-packed (nvfp4/int4) and is not judged. `None` = no claim (GGUF,
/// unreadable header, no embedding, packed or disagreeing embeddings).
pub(crate) fn text_encoder_width(path: &Path) -> Option<u64> {
    if !safetensors(path) {
        return None;
    }
    let (head, _) = read_header(path)?;
    let mut widths = [
        "model.embed_tokens.weight",
        "model.language_model.embed_tokens.weight",
        "language_model.model.embed_tokens.weight",
        "shared.weight",
    ]
    .iter()
    .filter_map(|key| head.get(*key))
    .map(|tensor| {
        let dtype = tensor.get("dtype")?.as_str()?;
        let shape = tensor.get("shape")?.as_array()?;
        if dtype == "U8" || shape.len() != 2 {
            return None;
        }
        shape[1].as_u64()
    });
    let first = widths.next()??;
    widths.all(|w| w == Some(first)).then_some(first)
}

/// Structural agreement does not make two variants' execution recipes interchangeable.
pub(crate) fn structurally_compatible(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    if left.starts_with("ace-step") && right.starts_with("ace-step") {
        return ace_step::architecture(left) != 0
            && ace_step::architecture(left) == ace_step::architecture(right);
    }
    let find = |id: &str| families().iter().find(|f| f.id == id);
    find(left)
        .zip(find(right))
        .is_some_and(|(l, r)| l.architectures.iter().any(|a| r.architectures.contains(a)))
}

pub(crate) fn from_base(category: &str, base: &str) -> Option<String> {
    if !["checkpoints", "diffusion_models", "unet", "loras"].contains(&category) {
        return None;
    }
    families()
        .iter()
        .find(|f| f.file_match.is_empty() && f.bases.iter().any(|b| b.eq_ignore_ascii_case(base)))
        .map(|f| f.id.clone())
}

/// Declarations select existing recipe families, never companion architectures or new loaders.
pub(crate) fn validate_override(category: &str, id: &str) -> Result<(), String> {
    let family = families()
        .iter()
        .find(|f| f.id == id)
        .ok_or("Unknown model family")?;
    if !["checkpoint", "diffusion"].contains(&family.loader.as_str())
        || match category {
            "loras" => family.lora.is_empty(),
            "checkpoints" | "diffusion_models" | "unet" => false,
            _ => true,
        }
    {
        return Err("Model category does not support this family declaration".into());
    }
    Ok(())
}

pub(crate) fn prompt_forge_target(name: &str) -> Option<&'static str> {
    let name = name.trim();
    let variant = families().iter().flat_map(|f| &f.forge_variants).find(|v| {
        v.dialect.eq_ignore_ascii_case(name) || v.bases.iter().any(|b| b.eq_ignore_ascii_case(name))
    });
    if let Some(variant) = variant {
        return Some(variant.dialect.as_str());
    }
    families()
        .iter()
        .find(|f| {
            f.id.eq_ignore_ascii_case(name)
                || f.forge
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(name))
                || f.bases.iter().any(|v| v.eq_ignore_ascii_case(name))
        })?
        .forge
        .as_deref()
}

pub(crate) fn image_multiple(clip_type: &str) -> Option<u64> {
    families()
        .iter()
        .find(|f| f.clip_type.as_deref() == Some(clip_type))?
        .multiple
}

fn read_header(path: &Path) -> Option<(serde_json::Map<String, Value>, u64)> {
    let mut file = crate::downloads::models::open_model_file(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let mut len = [0u8; 8];
    file.read_exact(&mut len).ok()?;
    let len = u64::from_le_bytes(len);
    if len > MAX_HEADER || len > meta.len().checked_sub(8)? {
        return None;
    }
    let mut buf = vec![0; len as usize];
    file.read_exact(&mut buf).ok()?;
    Some((serde_json::from_slice(&buf).ok()?, meta.len() - 8 - len))
}

/// A checkpoint loader needs embedded VAE and text encoders, not a bare DiT in that folder.
/// The inspected official ACE and YuE2 AIO exports use the first pair of core checkpoint
/// namespaces, SDXL checkpoints the second.
pub(crate) fn checkpoint_has_companions(path: &Path) -> bool {
    read_header(path).is_some_and(|(head, _)| {
        [
            ("vae.", "text_encoders."),
            ("first_stage_model.", "conditioner."),
        ]
        .iter()
        .any(|(vae, encoder)| {
            head.keys().any(|key| key.starts_with(vae))
                && head.keys().any(|key| key.starts_with(encoder))
        })
    })
}

/// True for families that run from one checkpoint or from separate files, so an all-in-one file
/// outside `checkpoints/` is a placement mistake rather than a diffusion model.
pub(crate) fn runs_whole_or_split(id: &str) -> bool {
    id.starts_with("ace-step") || families().iter().any(|f| f.id == id && f.split.is_some())
}

const DIFFUSION_PREFIX: &str = "model.diffusion_model.";

/// Transformer blocks of a YuE2 diffusion model or text encoder, and whether they keep the
/// `model.diffusion_model.` prefix (header only). ComfyUI samples only when both files hold the
/// same number of blocks. `None` when the header names no blocks.
pub(crate) fn yue2_layers(path: &Path) -> Option<(u64, bool)> {
    let (head, _) = read_header(path)?;
    head.keys()
        .filter_map(|key| {
            let (before, rest) = key.split_once("model.layers.")?;
            let prefixed = before == DIFFUSION_PREFIX;
            (prefixed || before.is_empty()).then_some(())?;
            Some((rest.split('.').next()?.parse::<u64>().ok()? + 1, prefixed))
        })
        .max()
}

/// Folded tensor name → shape, read once per file.
type TensorShapes = Vec<(String, Vec<u64>)>;

/// Header keys joined with `_` folded to `.`, preserving the existing main-family policy; tensor shapes are folded the same way.
/// The fourth element carries kohya's training metadata (`ss_base_model_version`,
/// `ss_network_module`, lowercased, empty values dropped): the trainer's own words about
/// which base the network was built against.
fn header(path: &Path) -> Option<(String, String, TensorShapes, Vec<String>)> {
    let (head, _) = read_header(path)?;
    let meta = head.get("__metadata__").and_then(Value::as_object);
    let meta_text = |key: &str| {
        meta.and_then(|m| m.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    let mut arch = meta_text("modelspec.architecture");
    // Files without a modelspec claim but with the LTX AV transformer config (`config` JSON) and a `model_version`
    // (2.3.0, 2.5.0) are named after both, so a family can list `meta:avtransformer:model_version=2.5`.
    if arch.is_empty() && meta_text("config").contains("avtransformer3dmodel") {
        let version = meta_text("model_version");
        if !version.is_empty() {
            arch = format!("meta:avtransformer:model_version={version}");
        }
    }
    let ss_values = ["ss_base_model_version", "ss_network_module"]
        .into_iter()
        .map(meta_text)
        .filter(|value| !value.is_empty())
        .collect::<Vec<String>>();
    let shapes = head
        .iter()
        .filter(|(k, _)| k.as_str() != "__metadata__")
        .map(|(k, tensor)| {
            (
                k.replace('_', "."),
                tensor
                    .get("shape")
                    .and_then(Value::as_array)
                    .map(|s| s.iter().filter_map(Value::as_u64).collect::<Vec<u64>>())
                    .unwrap_or_default(),
            )
        })
        .collect::<Vec<(String, Vec<u64>)>>();
    Some((
        head.keys()
            .map(|k| k.replace('_', "."))
            .collect::<Vec<_>>()
            .join("\n"),
        arch,
        shapes,
        ss_values,
    ))
}

/// Exact family-id tokens inside kohya's `ss_base_model_version` / `ss_network_module`
/// values (`"anima"`, `"networks.lora_anima"`, `"sdxl_base_v1-0"`): the value splits on
/// non-alphanumeric characters and whole tokens match builtin family ids. Token matching
/// keeps `"flux2"` from claiming `flux` and `"networks.lora"` from claiming anything.
fn family_named_by_metadata<'a>(values: &[String], all: &[&'a Family]) -> Option<&'a Family> {
    values.iter().find_map(|value| {
        value
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .find_map(|token| all.iter().copied().find(|family| family.id == token))
    })
}

/// `modelShapes` rules narrow a key-set match: every rule's tensor must exist with the declared shape prefix.
fn shapes_match(rules: &[ShapeRule], shapes: &TensorShapes) -> bool {
    rules.iter().all(|rule| {
        let key = rule.key.replace('_', ".");
        shapes.iter().any(|(name, shape)| {
            name.ends_with(&key)
                && shape.len() >= rule.shape.len()
                && shape[..rule.shape.len()] == rule.shape[..]
        })
    })
}

/// Validate tensor descriptors and payload bounds without reading any weight bytes.
fn valid_tensors(head: &serde_json::Map<String, Value>, payload: u64) -> Option<()> {
    tensor_defect(head, payload).is_none().then_some(())
}

/// One tensor descriptor's byte range; `None` when dtype, shape or offsets are not well-formed.
fn tensor_range(tensor: &Value) -> Option<(u64, u64)> {
    let width = match tensor.get("dtype")?.as_str()? {
        "BOOL" | "U8" | "I8" | "F8_E4M3" | "F8_E5M2" | "F8_E4M3FN" => 1,
        "BF16" | "F16" | "I16" | "U16" => 2,
        "F32" | "I32" | "U32" => 4,
        "F64" | "I64" | "U64" => 8,
        _ => return None,
    };
    let shape = tensor.get("shape")?.as_array()?;
    if shape.len() > 8 {
        return None;
    }
    let bytes = shape
        .iter()
        .try_fold(width, |n: u64, d| n.checked_mul(d.as_u64()?))?;
    let offsets = tensor.get("data_offsets")?.as_array()?;
    if offsets.len() != 2 {
        return None;
    }
    let (start, end) = (offsets[0].as_u64()?, offsets[1].as_u64()?);
    (end.checked_sub(start)? == bytes).then_some((start, end))
}

/// Why a safetensors payload is not exactly covered by its tensors, or `None` when it is:
/// `truncated` (a tensor reaches past the file end), `trailingData` (complete and contiguous,
/// with bytes after the last tensor - an appended marker crashed the Windows dynamic-VRAM
/// loader natively, PLAN P-06) or `malformed` (bad descriptor, unknown dtype, gap or overlap).
fn tensor_defect(head: &serde_json::Map<String, Value>, payload: u64) -> Option<&'static str> {
    let mut ranges = Vec::new();
    for (key, tensor) in head {
        if key == "__metadata__" {
            if !tensor
                .as_object()
                .is_some_and(|m| m.values().all(Value::is_string))
            {
                return Some("malformed");
            }
            continue;
        }
        let Some((start, end)) = tensor_range(tensor) else {
            return Some("malformed");
        };
        if end > payload {
            return Some("truncated");
        }
        ranges.push((start, end));
    }
    ranges.sort_unstable();
    let mut end = 0;
    for (start, next) in ranges {
        if start != end {
            return Some("malformed");
        }
        end = next;
    }
    (end != payload).then_some("trailingData")
}

/// The integrity defect of a safetensors file: `None` for other formats, `Some(None)` when intact,
/// `Some(Some(code))` with a [`tensor_defect`] code; an unreadable header counts as `truncated`.
pub fn integrity_defect(path: &Path) -> Option<Option<&'static str>> {
    if !safetensors(path) {
        return None;
    }
    Some(match read_header(path) {
        Some((head, payload)) => tensor_defect(&head, payload),
        None => Some("truncated"),
    })
}

/// safetensors payload completeness: header parses and the tensors cover the payload exactly.
/// `None` for other formats; `Some(false)` for a truncated, padded or malformed safetensors.
pub fn intact(path: &Path) -> Option<bool> {
    integrity_defect(path).map(|defect| defect.is_none())
}

fn safetensors(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["safetensors", "sft"].contains(&e.to_ascii_lowercase().as_str()))
}

fn gguf_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
}

struct GgufReader<R> {
    inner: R,
    position: u64,
    end: u64,
}

impl<R: Read + Seek> GgufReader<R> {
    fn checked_end(&self, bytes: u64) -> Option<u64> {
        let end = self.position.checked_add(bytes)?;
        (end <= self.end).then_some(end)
    }

    fn read<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.checked_end(N as u64)?;
        let mut bytes = [0; N];
        self.inner.read_exact(&mut bytes).ok()?;
        self.position = end;
        Some(bytes)
    }

    fn u32v(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.read()?))
    }

    fn u64v(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.read()?))
    }

    fn skip(&mut self, bytes: u64) -> Option<()> {
        let end = self.checked_end(bytes)?;
        self.inner.seek(SeekFrom::Start(end)).ok()?;
        self.position = end;
        Some(())
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u64v()?;
        if len > MAX_STRING {
            return None;
        }
        let end = self.checked_end(len)?;
        let mut bytes = vec![0; usize::try_from(len).ok()?];
        self.inner.read_exact(&mut bytes).ok()?;
        self.position = end;
        String::from_utf8(bytes).ok()
    }
}

fn gguf_scalar_width(vtype: u32) -> Option<u64> {
    match vtype {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn skip_gguf_value<R: Read + Seek>(r: &mut GgufReader<R>, vtype: u32) -> Option<()> {
    if let Some(width) = gguf_scalar_width(vtype) {
        r.skip(width)
    } else if vtype == 8 {
        r.string().map(|_| ())
    } else if vtype == 9 {
        let elem = r.u32v()?;
        let count = r.u64v()?;
        if count > MAX_VALUES {
            return None;
        }
        if let Some(width) = gguf_scalar_width(elem) {
            r.skip(count.checked_mul(width)?)
        } else if elem == 8 {
            r.checked_end(count.checked_mul(8)?)?;
            for _ in 0..count {
                r.string()?;
            }
            Some(())
        } else {
            // GGUF arrays cannot contain arrays, even when empty.
            None
        }
    } else {
        None
    }
}

/// KV metadata and tensor names of a GGUF, weight bytes never read. Quantizers preserve the
/// source tensor names, so detection reuses the safetensors key policy; `general.architecture`
/// is the quantizer's free-form label. Unreadable metadata stays unknown, never a filename guess.
fn gguf_metadata(path: &Path) -> Option<(String, String)> {
    let file = crate::downloads::models::open_model_file(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    // No buffered read-ahead: the last descriptor must not pull in tensor payload bytes.
    let mut r = GgufReader {
        inner: file,
        position: 0,
        end: meta.len().min(MAX_HEADER),
    };
    if &r.read::<4>()? != b"GGUF" || !matches!(r.u32v()?, 2 | 3) {
        return None;
    }
    let tensors = r.u64v()?;
    let kv = r.u64v()?;
    if tensors > MAX_VALUES || kv > MAX_VALUES {
        return None;
    }
    let mut arch = String::new();
    for _ in 0..kv {
        let key = r.string()?;
        let vtype = r.u32v()?;
        if key == "general.architecture" && vtype == 8 {
            arch = r.string()?.to_ascii_lowercase();
        } else {
            skip_gguf_value(&mut r, vtype)?;
        }
    }
    let mut keys = String::new();
    for index in 0..tensors {
        let key = r.string()?;
        let separator = usize::from(index != 0);
        if keys.len().checked_add(separator)?.checked_add(key.len())? > MAX_HEADER as usize {
            return None;
        }
        if separator != 0 {
            keys.push('\n');
        }
        keys.push_str(&key.replace('_', "."));
        let dims = r.u32v()?;
        // ggml itself stops at 4 dims, but ComfyUI-GGUF reads any count and Wan 2.x quantizers
        // (e.g. DaSiWa Quant Station) store the Conv3d `patch_embedding.weight` as 5-D.
        if !(1..=MAX_GGUF_DIMS).contains(&dims) {
            return None;
        }
        // shortcut: descriptor bytes only; validate types/offsets/payload before claiming load readiness.
        r.skip(u64::from(dims) * 8 + 12)?;
    }
    Some((keys, arch))
}

#[cfg(test)]
mod gguf_parser_tests {
    use super::*;

    // Independent spec-v3.gguf from the GGUF audit, not write_gguf's encoding.
    const SPEC: &[u8] = &[
        71, 71, 85, 70, 3, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0,
        0, 0, 0, 103, 101, 110, 101, 114, 97, 108, 46, 97, 114, 99, 104, 105, 116, 101, 99, 116,
        117, 114, 101, 8, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 119, 97, 110, 28, 0, 0, 0, 0, 0, 0, 0,
        98, 108, 111, 99, 107, 115, 46, 48, 46, 99, 114, 111, 115, 115, 95, 97, 116, 116, 110, 46,
        107, 46, 119, 101, 105, 103, 104, 116, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63,
    ];

    fn parse(bytes: &[u8]) -> Option<(String, String)> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::var_os("TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = dir.join(format!(
            "deas-gguf-{}-{}.gguf",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::write(&path, bytes).unwrap();
        let result = gguf_metadata(&path);
        std::fs::remove_file(path).unwrap();
        result
    }

    fn string(bytes: &mut Vec<u8>, value: &str) {
        bytes.extend((value.len() as u64).to_le_bytes());
        bytes.extend(value.as_bytes());
    }

    fn metadata(value_type: u32, value: &[u8]) -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(0u64.to_le_bytes());
        bytes.extend(2u64.to_le_bytes());
        string(&mut bytes, "ignored");
        bytes.extend(value_type.to_le_bytes());
        bytes.extend(value);
        string(&mut bytes, "general.architecture");
        bytes.extend(8u32.to_le_bytes());
        string(&mut bytes, "WAN");
        bytes
    }

    #[test]
    fn gguf_scalar_widths_and_flat_arrays() {
        for (tag, width) in [
            (0u32, 1),
            (1, 1),
            (2, 2),
            (3, 2),
            (4, 4),
            (5, 4),
            (6, 4),
            (7, 1),
            (10, 8),
            (11, 8),
            (12, 8),
        ] {
            assert_eq!(
                parse(&metadata(tag, &vec![0; width])),
                Some((String::new(), "wan".into())),
                "scalar {tag}"
            );
            let mut array = tag.to_le_bytes().to_vec();
            array.extend(3u64.to_le_bytes());
            array.extend(vec![0; width * 3]);
            assert_eq!(
                parse(&metadata(9, &array)),
                Some((String::new(), "wan".into())),
                "array {tag}"
            );
        }
        let mut value = Vec::new();
        string(&mut value, "abc");
        assert!(parse(&metadata(8, &value)).is_some());
        let mut array = 8u32.to_le_bytes().to_vec();
        array.extend(2u64.to_le_bytes());
        string(&mut array, "one");
        string(&mut array, "two");
        assert!(parse(&metadata(9, &array)).is_some());
    }

    #[test]
    fn gguf_rejects_every_truncated_header_prefix() {
        // This fixture has one alignment byte plus four tensor data bytes after its descriptors.
        let header_end = SPEC.len() - 5;
        for end in 0..header_end {
            assert_eq!(parse(&SPEC[..end]), None, "prefix {end}");
        }
        assert!(parse(&SPEC[..header_end]).is_some());
    }

    #[test]
    fn gguf_rejects_unsupported_versions_counts_and_value_types() {
        for version in [0u32, 1, 4, u32::MAX] {
            let mut bytes = b"GGUF".to_vec();
            bytes.extend(version.to_le_bytes());
            bytes.extend([0u8; 16]);
            assert_eq!(parse(&bytes), None, "version {version}");
        }
        for dims in [0u32, MAX_GGUF_DIMS + 1, u32::MAX] {
            let mut bytes = SPEC.to_vec();
            bytes[103..107].copy_from_slice(&dims.to_le_bytes());
            assert_eq!(parse(&bytes), None, "dims {dims}");
        }
        for offset in [8, 16] {
            for count in [2u64, MAX_VALUES + 1, u64::MAX] {
                let mut bytes = SPEC.to_vec();
                bytes[offset..offset + 8].copy_from_slice(&count.to_le_bytes());
                assert_eq!(parse(&bytes), None, "count {offset}/{count}");
            }
        }
        for tag in [13u32, u32::MAX] {
            assert_eq!(parse(&metadata(tag, &[])), None);
        }
        for elem in [9u32, 13, u32::MAX] {
            let mut array = elem.to_le_bytes().to_vec();
            array.extend(0u64.to_le_bytes());
            assert_eq!(parse(&metadata(9, &array)), None);
        }
        for elem in [0u32, 8, 12] {
            for count in [MAX_VALUES + 1, u64::MAX] {
                let mut array = elem.to_le_bytes().to_vec();
                array.extend(count.to_le_bytes());
                assert_eq!(parse(&metadata(9, &array)), None);
            }
        }
        for length in [MAX_STRING + 1, u64::MAX] {
            assert_eq!(parse(&metadata(8, &length.to_le_bytes())), None);
        }
        let mut invalid_utf8 = 1u64.to_le_bytes().to_vec();
        invalid_utf8.push(0xff);
        assert_eq!(parse(&metadata(8, &invalid_utf8)), None);
    }

    #[test]
    fn gguf_rejects_cumulative_header_budget() {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(0u64.to_le_bytes());
        bytes.extend(4u64.to_le_bytes());
        for key in ["a", "b", "c", "general.architecture"] {
            string(&mut bytes, key);
            bytes.extend(8u32.to_le_bytes());
            bytes.extend(MAX_STRING.to_le_bytes());
            bytes.resize(bytes.len() + MAX_STRING as usize, b'x');
        }
        assert!(bytes.len() as u64 > MAX_HEADER);
        assert!(parse(&bytes).is_none());
    }

    #[test]
    fn gguf_reader_checks_bounds_before_io() {
        let mut r = GgufReader {
            inner: std::io::Cursor::new(vec![0u8; 16]),
            position: 0,
            end: 3,
        };
        assert_eq!(r.u32v(), None);
        assert_eq!(r.inner.position(), 0);
        assert_eq!(r.skip(4), None);
        assert_eq!(r.inner.position(), 0);
        assert_eq!(r.skip(3), Some(()));
        assert_eq!(r.read::<1>(), None);
        assert_eq!(r.inner.position(), 3);
        r.position = u64::MAX;
        r.end = u64::MAX;
        assert_eq!(r.checked_end(1), None);

        let mut bytes = 8u64.to_le_bytes().to_vec();
        bytes.extend([0u8; 8]);
        let mut r = GgufReader {
            inner: std::io::Cursor::new(bytes),
            position: 0,
            end: 15,
        };
        assert_eq!(r.string(), None);
        assert_eq!(r.inner.position(), 8);
    }

    #[test]
    fn gguf_rejects_nonregular_files() {
        let dir = std::env::var_os("TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        assert_eq!(gguf_metadata(&dir), None);
        #[cfg(target_os = "linux")]
        {
            let fifo = dir.join(format!("deas-gguf-fifo-{}", std::process::id()));
            assert!(std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success());
            assert_eq!(gguf_metadata(&fifo), None);
            std::fs::remove_file(fifo).unwrap();
            assert_eq!(gguf_metadata(Path::new("/dev/null")), None);
        }
    }

    #[test]
    fn gguf_independent_v2_v3_fixture() {
        for version in [2u32, 3] {
            let mut bytes = SPEC.to_vec();
            bytes[4..8].copy_from_slice(&version.to_le_bytes());
            assert_eq!(
                parse(&bytes),
                Some(("blocks.0.cross.attn.k.weight".into(), "wan".into()))
            );
        }
    }
}

/// Whether a file picked for the LTX text-projection slot carries the projection ComfyUI's
/// `ltxv` text-encoder loader needs (`comfy/text_encoders/lt.py`): `Some(false)` for a readable
/// safetensors without it (for example a plain Gemma text encoder, which loads with an empty
/// projection and fails at text encode), `None` when the header cannot tell (GGUF, unreadable).
pub(crate) fn ltx_text_projection_present(path: &Path) -> Option<bool> {
    if !safetensors(path) {
        return None;
    }
    let (head, _) = read_header(path)?;
    Some(head.keys().any(|key| {
        [
            "text_embedding_projection.weight",
            "text_embedding_projection.aggregate_embed.weight",
            "text_embedding_projection.video_aggregate_embed.weight",
        ]
        .iter()
        .any(|suffix| key.ends_with(suffix))
    }))
}

/// RelayVSR video super-resolution files (ComfyUI `comfy/ldm/wan/model_vsr.py`, detection in
/// `comfy/model_detection.py` / `comfy/sd.py`): the one-step Wan keyframe model in `diffusion_models`
/// and its Flash decoder in `vae`. Measured on the Comfy-Org/RelayVSR release headers (2026-12-06):
/// the model's `lq_proj_in.conv1` takes `3 * (4 * factor)^2` pixel-unshuffled channels (192 = x2,
/// 768 = x4); the x2 and x4 decoders share every shape, so only their `config.upscale_factor`
/// metadata tells them apart (ComfyUI refuses a decoder without it).
pub(crate) fn relay_vsr_scale(category: &str, path: &Path) -> Option<u8> {
    if !safetensors(path) {
        return None;
    }
    let diffusion = ["diffusion_models", "unet"].contains(&category);
    if !diffusion && category != "vae" {
        return None;
    }
    let (head, payload) = read_header(path)?;
    valid_tensors(&head, payload)?;
    let shape = |key: &str| -> Option<Vec<u64>> {
        head.get(key)?
            .get("shape")?
            .as_array()?
            .iter()
            .map(Value::as_u64)
            .collect()
    };
    if diffusion {
        if shape("patch_embedding.weight")? != [3072, 48, 1, 2, 2]
            || shape("positive_conditioning")?.len() != 2
        {
            return None;
        }
        return match shape("lq_proj_in.conv1.weight")?.as_slice() {
            [768, 192, 1, 1] => Some(2),
            [768, 768, 1, 1] => Some(4),
            _ => None,
        };
    }
    if shape("lr_encoder.layers.0.weight")? != [64, 3, 3, 3]
        || shape("condition_encoder.projection.weight")? != [512, 48, 1, 1]
        || shape("residual_projection.weight")? != [768, 1024]
    {
        return None;
    }
    let config: Value =
        serde_json::from_str(head.get("__metadata__")?.get("config")?.as_str()?).ok()?;
    match config.get("upscale_factor")?.as_u64()? {
        2 => Some(2),
        4 => Some(4),
        _ => None,
    }
}

fn relay_vsr_component(category: &str, path: &Path) -> Option<&'static str> {
    let vae = category == "vae";
    match (relay_vsr_scale(category, path)?, vae) {
        (2, false) => Some("relayvsr-x2"),
        (4, false) => Some("relayvsr-x4"),
        (2, true) => Some("relayvsr-flash-x2"),
        _ => Some("relayvsr-flash-x4"),
    }
}

/// Stable companion architecture ID, not a model-family or inference-readiness claim.
/// Evidence: ComfyUI b1a247c9 comfy/sd.py, text_encoders/{llama,qwen3vl,lt}.py,
/// umt5_config_xxl.json, ldm/wan/{vae,vae2_2}.py and lightricks/vae/audio_vae.py;
/// local headers corroborate shapes.
/// shortcut: packed weights/other architectures stay unknown; add signatures only with evidence.
pub fn detect_component(category: &str, path: &Path) -> Option<&'static str> {
    if let Some(id) = relay_vsr_component(category, path) {
        return Some(id);
    }
    if !["text_encoders", "clip", "vae"].contains(&category) || !safetensors(path) {
        return None;
    }
    let (head, payload) = read_header(path)?;
    valid_tensors(&head, payload)?;
    let shape = |key: &str, expected: &[u64]| {
        head.get(key)
            .and_then(|v| v.get("shape"))
            .and_then(Value::as_array)
            .is_some_and(|s| {
                s.len() == expected.len()
                    && s.iter().zip(expected).all(|(v, d)| v.as_u64() == Some(*d))
            })
    };
    if category == "vae" {
        // Flux2 packs a 32-channel spatial VAE into 128-channel /16 latents (comfy/sd.py).
        if shape("encoder.conv_in.weight", &[128, 3, 3, 3])
            && shape("decoder.conv_in.weight", &[512, 32, 3, 3])
            && shape("decoder.conv_out.weight", &[3, 128, 3, 3])
            && shape("encoder.quant_conv.weight", &[64, 64, 1, 1])
            && shape("bn.running_mean", &[128])
            && shape("bn.running_var", &[128])
        {
            return Some("flux2-vae");
        }
        // Wan 2.1 and original Qwen Image share this architecture; do not invent separate IDs.
        if shape("conv2.weight", &[16, 16, 1, 1, 1])
            && shape("encoder.conv1.weight", &[96, 3, 3, 3, 3])
            && shape("decoder.conv1.weight", &[384, 16, 3, 3, 3])
            && shape("decoder.middle.0.residual.0.gamma", &[384, 1, 1, 1])
            && shape("decoder.head.2.weight", &[3, 96, 3, 3, 3])
            && !head.contains_key("decoder.upsamples.0.upsamples.0.residual.2.weight")
        {
            return Some("wan-2.1-vae");
        }
        if shape("conv2.weight", &[64, 64, 1, 1, 1])
            && shape("encoder.conv1.weight", &[96, 4, 1, 3, 3])
            && shape("decoder.conv1.weight", &[1152, 64, 1, 3, 3])
            && shape("decoder.middle.0.residual.0.gamma", &[1152, 1, 1, 1])
            && shape("decoder.head.2.weight", &[4, 144, 1, 3, 3])
            && head.contains_key("decoder.upsamples.0.upsamples.0.residual.2.weight")
        {
            return Some("qwen-image-2.1-vae");
        }
        for prefix in ["audio_vae.", "autoencoder."] {
            if shape(
                &format!("{prefix}encoder.conv_in.conv.weight"),
                &[128, 2, 3, 3],
            ) && shape(
                &format!("{prefix}decoder.conv_in.conv.weight"),
                &[512, 8, 3, 3],
            ) && shape(
                &format!("{prefix}decoder.conv_out.conv.weight"),
                &[2, 128, 3, 3],
            ) && shape(
                &format!("{prefix}per_channel_statistics.mean-of-means"),
                &[128],
            ) && (shape(
                "vocoder.vocoder.resblocks.0.convs1.0.weight",
                &[768, 768, 3],
            ) || shape("vocoder.resblocks.0.convs1.0.weight", &[768, 768, 3]))
            {
                return Some("ltx-2.3-audio-vae");
            }
        }
        // LTX 2.5 video VAE (`CausalDiffusionVAE`: a diffusion decoder, not 2.3's conv decoder; measured 2026-12-04 on
        // vae/LTX2/LTX25_video_vae.safetensors). The 2.3 VAE keeps no id, so the 2.5 one never ranks into LTX 2.3's list.
        if shape("encoder.conv_in.conv.weight", &[128, 48, 3, 3, 3])
            && shape("decoder.conv_in.weight", &[2048, 128])
            && shape("decoder.conv_in_x_t.weight", &[256, 48])
            && shape("decoder.conv_out.weight", &[48, 256])
            && shape("per_channel_statistics.mean-of-means", &[128])
        {
            return Some("ltx-2.5-video-vae");
        }
        // H3 video VAE int8 ConvRot: same architecture as the fp16 one, but the quantized blocks
        // carry comfy_quant/weight_scale tensors (measured on minimax_h3_video_vae_int8_convrot.
        // safetensors 2026-12-07). Owner decision 2026-12-07: the seam-free default pick - the Sol
        // decoder leaves faint seams on its 128-px attention-window grid on smooth skin
        // (Comfy-Org/ComfyUI#17429); the video VAE shows none at either precision.
        if head
            .get("decoder.transformer_blocks.0.ff.w1.comfy_quant")
            .is_some()
            && head
                .get("decoder.transformer_blocks.0.attn.to_qkv.weight_scale")
                .is_some()
            && shape("encoder.conv_in.weight", &[128, 3, 3, 3, 3])
            && shape("encoder.conv_out.weight", &[48, 1024, 3, 3, 3])
            && shape("decoder.transformer_blocks.0.ff.w1.weight", &[16384, 2048])
        {
            return Some("h3_video_vae_int8");
        }
        // H3 video VAE: measured from the MiniMax H3 Comfy package 2026-11-22, file
        // vae/Minimax/minimax_h3_video_vae_fp16.safetensors; id = builtin family vaes list, never invented.
        if shape("encoder.conv_in.weight", &[128, 3, 3, 3, 3])
            && shape("encoder.conv_out.weight", &[48, 1024, 3, 3, 3])
            && shape("decoder.transformer_blocks.0.ff.w1.weight", &[16384, 2048])
        {
            return Some("h3_video_vae");
        }
        // YuE2 audio VAE (Oobleck, 48 kHz): the keys core tells it apart by in comfy/sd.py, in the weight-norm form
        // of the Comfy-Org checkpoint and in torch's parametrization form; shapes from yue2_3b_int8_convrot (2026-12-24).
        if head.contains_key("decoder.layers.1.layers.0.beta")
            && ["weight_v", "parametrizations.weight.original1"]
                .iter()
                .any(|v| {
                    shape(&format!("decoder.layers.0.{v}"), &[2048, 64, 7])
                        && head.contains_key(&format!("decoder.layers.6.layers.1.{v}"))
                })
        {
            return Some("yue2-vae");
        }
        // H3 audio VAE: measured from the MiniMax H3 Comfy package 2026-11-22, file
        // vae/Minimax/minimax_h3_audio_vae_fp32.safetensors; id = builtin family audioVaes list.
        if shape("latents_mean", &[32])
            && shape("latents_std", &[32])
            && shape("dec_in_proj.weight", &[2048, 32, 1])
        {
            return Some("h3_audio_vae");
        }
        return None;
    }
    // ConvRot W4A8 packs two weights per byte and stores per-channel quantization tensors.
    let qwen_projection = |prefix: &str, rows: u64, width: u64| {
        shape(&format!("{prefix}.weight"), &[rows, width])
            && (width == 4096
                || (shape(&format!("{prefix}.weight_codebook"), &[16])
                    && shape(&format!("{prefix}.weight_s_channel"), &[rows])
                    && shape(&format!("{prefix}.weight_s_rel"), &[rows, 256])))
    };
    // Qwen3.5-9B hybrid linear/full attention, as selected by MOSS_IMAGE in comfy/sd.py.
    if shape("model.language_model.embed_tokens.weight", &[248320, 4096])
        && shape(
            "model.language_model.layers.0.input_layernorm.weight",
            &[4096],
        )
        && shape("model.language_model.layers.0.linear_attn.A_log", &[32])
        && [4096, 2048].into_iter().any(|width| {
            qwen_projection(
                "model.language_model.layers.0.linear_attn.in_proj_qkv",
                8192,
                width,
            ) && qwen_projection(
                "model.language_model.layers.31.self_attn.q_proj",
                8192,
                width,
            ) && qwen_projection("model.language_model.layers.31.mlp.up_proj", 12288, width)
        })
    {
        return Some("qwen3.5-9b");
    }
    // YuE2 text encoder: `CLIPLoader` type yue2 reads the tokenizer from the file itself, so a file without it cannot run.
    if head.contains_key("yue2_tokenizer_json")
        && shape("model.embed_tokens.weight", &[184704, 2048])
        && shape("model.layers.0.self_attn.qkv_proj.weight", &[4096, 2048])
        && (head.contains_key("model.lm_head.weight") || head.contains_key("lm_head.weight"))
    {
        return Some("yue2-text-encoder");
    }
    // Both raw HF and ComfyUI's flattened Qwen3-VL text prefixes occur in local exports.
    for prefix in ["model.", "model.language_model."] {
        let at = |key: &str, dims: &[u64]| shape(&format!("{prefix}{key}"), dims);
        for (id, hidden, q, intermediate, visual) in [
            ("qwen3-0.6b", 1024, 2048, 3072, None),
            ("qwen3-vl-4b", 2560, 4096, 9728, Some(4096)),
            ("qwen3-vl-8b", 4096, 4096, 12288, Some(4608)),
        ] {
            let last = if visual.is_some() { 35 } else { 27 };
            if !at("embed_tokens.weight", &[151936, hidden])
                || !at("layers.0.post_attention_layernorm.weight", &[hidden])
                || !at("layers.0.self_attn.q_norm.weight", &[128])
                || !at("layers.0.self_attn.q_proj.weight", &[q, hidden])
                || !at(
                    &format!("layers.{last}.mlp.up_proj.weight"),
                    &[intermediate, hidden],
                )
            {
                continue;
            }
            if let Some(visual) = visual {
                if !shape(
                    "model.visual.deepstack_merger_list.0.norm.weight",
                    &[visual],
                ) || !shape("model.visual.merger.linear_fc2.weight", &[hidden, visual])
                {
                    continue;
                }
            } else if head
                .keys()
                .any(|k| k.contains("visual.") || k.starts_with("model.layers.28."))
            {
                continue;
            }
            return Some(id);
        }
    }
    // MiniMax H3 text encoder: measured from the MiniMax H3 Comfy package 2026-11-22, file
    // clip/MiniMax/qwen3vl_32b_minimax_h3_bf16.safetensors; id = builtin family textEncoders list.
    // The layers.50 guard pins the 50-layer depth; a deeper 5120-hidden derivative is not this model.
    if shape("model.embed_tokens.weight", &[151936, 5120])
        && shape("model.layers.0.self_attn.q_norm.weight", &[128])
        && shape("model.layers.0.self_attn.q_proj.weight", &[8192, 5120])
        && shape("model.layers.49.mlp.up_proj.weight", &[25600, 5120])
        && !head.contains_key("model.layers.50.self_attn.q_proj.weight")
    {
        return Some("minimax_h3");
    }
    if shape("shared.weight", &[256384, 4096])
        && shape(
            "encoder.block.0.layer.0.SelfAttention.k.weight",
            &[4096, 4096],
        )
        && shape(
            "encoder.block.23.layer.1.DenseReluDense.wi_1.weight",
            &[10240, 4096],
        )
    {
        return Some("umt5-xxl");
    }
    let ltx_projection = shape(
        "text_embedding_projection.audio_aggregate_embed.weight",
        &[2048, 188160],
    ) && shape(
        "text_embedding_projection.audio_aggregate_embed.bias",
        &[2048],
    ) && shape(
        "text_embedding_projection.video_aggregate_embed.weight",
        &[4096, 188160],
    ) && shape(
        "text_embedding_projection.video_aggregate_embed.bias",
        &[4096],
    );
    // LTX 2.5 text encoder: Gemma 4 with the LTX projection baked into the same file (measured 2026-12-04 on
    // text_encoders/gemma4_12b_ltx25-int8.safetensors). It carries the projection tensors too, so it is told apart first:
    // a projection-only file has no language model.
    if ltx_projection
        && shape("model.embed_tokens.weight", &[262144, 3840])
        && shape("model.layers.0.self_attn.q_proj.weight", &[4096, 3840])
        && shape("model.layers.47.self_attn.q_proj.weight", &[8192, 3840])
    {
        return Some("ltx-2.5-gemma-4");
    }
    if ltx_projection && !head.contains_key("model.embed_tokens.weight") {
        return Some("ltx-2.3-text-projection");
    }
    None
}

/// Family ID of a model (`checkpoints`, `diffusion_models`, `unet`) or LoRA file; `None` = unknown.
pub fn detect(category: &str, path: &Path, base: Option<&str>) -> Option<String> {
    detect_with_evidence(category, path, base).0
}

pub fn detect_with_evidence(
    category: &str,
    path: &Path,
    base: Option<&str>,
) -> (Option<String>, Option<FamilyEvidence>) {
    let lora = category == "loras";
    if !lora && !["checkpoints", "diffusion_models", "unet"].contains(&category) {
        return (None, None);
    }
    let file = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // File-name variants never claim LoRAs: those stay with the base family they were trained on.
    let all: Vec<&Family> = families()
        .iter()
        .filter(|f| {
            !f.id.starts_with("ace-step")
                && (f.file_match.is_empty()
                    || (!lora && f.file_match.iter().any(|s| file.contains(s))))
        })
        .collect();
    let parsed = if safetensors(path) {
        header(path)
    } else if gguf_file(path) {
        gguf_metadata(path).map(|(keys, arch)| (keys, arch, Vec::new(), Vec::new()))
    } else {
        None
    };
    if !lora {
        if let Some((keys, arch, shapes, _)) = &parsed {
            // RelayVSR's keyframe model carries Wan tensors but is a post-processing upscaler, never
            // a Wan generation model (it would otherwise be offered in the Wan model pickers).
            if keys.lines().any(|k| k == "lq.proj.in.conv1.weight") {
                return (None, None);
            }
            if let Some((family, evidence)) = ace_step::classify(keys, arch, shapes, &file) {
                return (Some(family), Some(evidence));
            }
            if let Some(family) = ace_music_flash::classify(keys) {
                return (Some(family.into()), Some(FamilyEvidence::Header));
            }
        }
    }
    if lora {
        if let Some(id) = parsed
            .as_ref()
            .and_then(|(_, _, shapes, _)| ace_step::classify_lora(shapes))
        {
            return (Some(id.into()), Some(FamilyEvidence::Header));
        }
    }
    let by_header = parsed.and_then(|(keys, arch, shapes, ss_values)| {
        let by_arch = || {
            let declared = !arch.is_empty();
            all.iter()
                .copied()
                .find(|f| declared && f.architectures.iter().any(|a| arch.starts_with(a.as_str())))
        };
        let signed = |signatures: &[Vec<String>]| {
            signatures.iter().any(|signature| {
                !signature.is_empty()
                    && signature
                        .iter()
                        .all(|s| keys.contains(&s.replace('_', ".")))
            })
        };
        let by_signature = || {
            all.iter().copied().find(|f| {
                (shapes_match(&f.model_shapes, &shapes)
                    && signed(if lora { &f.lora } else { &f.model }))
                    || (["diffusion_models", "unet"].contains(&category)
                        && f.split.as_ref().is_some_and(|split| {
                            shapes_match(&split.model_shapes, &shapes) && signed(&split.model)
                        }))
            })
        };
        if lora {
            // Two LoRA arms outrank a bare `modelspec.architecture` claim:
            // (1) The trainer's own metadata: an exact family-id token in
            //     `ss_base_model_version` / `ss_network_module` beats a
            //     contradicting arch string (real corpus: anima LoRAs stamped
            //     "stable-diffusion-v1/lora" by upload tooling).
            // (2) An arch claim from a family whose builtin `lora` list is EMPTY
            //     cannot be confirmed from tensors; a positive tensor-signature
            //     match naming another family outranks that unverifiable claim.
            if let Some(trainer_word) = family_named_by_metadata(&ss_values, &all) {
                return Some(trainer_word);
            }
            if let Some(claim) = by_arch().filter(|f| f.lora.is_empty()) {
                if let Some(matched) = by_signature().filter(|f| f.id != claim.id) {
                    return Some(matched);
                }
            }
        }
        by_arch().or_else(by_signature)
    });
    (
        by_header
            .or_else(|| {
                base.and_then(|b| {
                    all.iter()
                        .copied()
                        .find(|f| f.bases.iter().any(|x| x.eq_ignore_ascii_case(b)))
                })
            })
            .map(|f| f.id.clone()),
        None,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn intent_family_alias_accepts_only_the_declaring_family() {
        assert!(family_matches_intent("ltx-2", "ltx-2"));
        // Native LTX 2.5 checkpoints detect as ltx-2.5 but run as ltx-2 intents.
        assert!(family_matches_intent("ltx-2", "ltx-2.5"));
        assert!(family_matches_intent("ltx-2.5", "ltx-2.5"));
        // Not symmetric: an ltx-2.5 intent must not accept a 2.3 file, nor any other family.
        assert!(!family_matches_intent("ltx-2.5", "ltx-2"));
        assert!(!family_matches_intent("wan", "ltx-2.5"));
        assert!(!family_matches_intent("ltx-2", "wan"));
    }

    #[test]
    fn split_checkpoint_slots_are_family_data() {
        // Multi-file checkpoints are family data, not a compiler branch: the primary slot first.
        assert_eq!(model_slots("wan"), vec!["high", "low"]);
        // Single-file families declare none, so a LoRA `target` is refused for them.
        assert!(model_slots("minimax-h3").is_empty());
        assert!(model_slots("ltx-2").is_empty());
    }

    fn write(dir: &Path, name: &str, header: Value) -> std::path::PathBuf {
        let text = header.to_string();
        let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
        bytes.extend(text.as_bytes());
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn compatibility_projections_keep_second_encoders_and_architecture_boundaries() {
        assert_eq!(
            component_matches("flux", "textEncoders", "clip-l"),
            Some(true)
        );
        assert_eq!(
            component_matches("flux", "textEncoders", "t5xxl"),
            Some(true)
        );
        assert_eq!(
            component_matches("hidream", "textEncoders", "t5xxl"),
            Some(true)
        );
        assert_eq!(
            component_matches("ltx-2", "textProjections", "ltx-2.3-text-projection"),
            Some(true)
        );
        // LTX 2.5's Gemma 4 encoder and diffusion-decoder VAE belong to 2.5 only; the audio VAE is shared.
        assert_eq!(
            component_matches("ltx-2.5", "textEncoders", "ltx-2.5-gemma-4"),
            Some(true)
        );
        assert_eq!(
            component_matches("ltx-2.5", "vaes", "ltx-2.5-video-vae"),
            Some(true)
        );
        assert_eq!(
            component_matches("ltx-2.5", "audioVaes", "ltx-2.3-audio-vae"),
            Some(true)
        );
        assert_eq!(
            component_matches("ltx-2", "textProjections", "ltx-2.5-gemma-4"),
            Some(false)
        );
        assert_eq!(
            component_matches("ltx-2", "vaes", "ltx-2.5-video-vae"),
            None
        );
        assert_eq!(
            component_matches("anima", "textEncoders", "qwen3-vl-8b"),
            Some(false)
        );
        assert!(structurally_compatible(
            "qwen-image-2.1-turbo",
            "qwen-image-2.1"
        ));
        assert!(!structurally_compatible("flux", "flux2"));
        assert!(!structurally_compatible("chroma", "chroma-radiance"));
        assert!(structurally_compatible(
            "ace-step-1-5",
            "ace-step-1-5-turbo"
        ));
        assert!(!structurally_compatible(
            "ace-step-1-5",
            "ace-step-1-5-xl-turbo"
        ));
    }

    #[test]
    fn intact_flags_a_truncated_payload_and_accepts_complete_files() {
        let dir = tempfile::tempdir().unwrap();
        let header = serde_json::json!({"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}});
        let text = header.to_string();
        let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
        bytes.extend(text.as_bytes());
        let truncated = dir.path().join("t.safetensors");
        std::fs::write(&truncated, &bytes).unwrap();
        assert_eq!(intact(&truncated), Some(false));
        let mut full = bytes.clone();
        full.extend([0u8; 8]);
        let complete = dir.path().join("c.safetensors");
        std::fs::write(&complete, &full).unwrap();
        assert_eq!(intact(&complete), Some(true));
        assert_eq!(intact(&dir.path().join("x.pt")), None);
    }

    #[test]
    fn integrity_defect_names_truncation_trailing_data_and_malformed_tables() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, header: serde_json::Value, payload: &[u8]| {
            let text = header.to_string();
            let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
            bytes.extend(text.as_bytes());
            bytes.extend(payload);
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let w = serde_json::json!({"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}});
        assert_eq!(
            integrity_defect(&write("ok.safetensors", w.clone(), &[0; 8])),
            Some(None)
        );
        assert_eq!(
            integrity_defect(&write("short.safetensors", w.clone(), &[0; 4])),
            Some(Some("truncated"))
        );
        // The P-06 file: complete, contiguous tensors plus an appended text marker.
        let mut marked = vec![0u8; 8];
        marked.extend(b"\nL2P_bypass_example.safetensors_1785759870\n");
        let trailing = write("marked.safetensors", w.clone(), &marked);
        assert_eq!(integrity_defect(&trailing), Some(Some("trailingData")));
        assert_eq!(intact(&trailing), Some(false));
        let gap = serde_json::json!({"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]},
            "b":{"dtype":"F32","shape":[1],"data_offsets":[8,12]}});
        assert_eq!(
            integrity_defect(&write("gap.safetensors", gap, &[0; 12])),
            Some(Some("malformed"))
        );
        let dtype = serde_json::json!({"w":{"dtype":"Q4","shape":[2],"data_offsets":[0,8]}});
        assert_eq!(
            integrity_defect(&write("dtype.safetensors", dtype, &[0; 8])),
            Some(Some("malformed"))
        );
        let short_header = dir.path().join("header.safetensors");
        std::fs::write(&short_header, [200u8, 0, 0, 0, 0, 0, 0, 0, b'{']).unwrap();
        assert_eq!(integrity_defect(&short_header), Some(Some("truncated")));
        assert_eq!(integrity_defect(&dir.path().join("x.gguf")), None);
    }

    #[test]
    fn pixeldit_signature_uses_the_pixel_latent() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let path = write(
            dir.path(),
            "pixeldit_t2i.safetensors",
            serde_json::json!({
                "model.diffusion_model.core.pixel_embedder.proj.weight": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &path, None).as_deref(),
            Some("pixeldit")
        );
        assert_eq!(
            image_recipe("pixeldit").latent,
            Some("EmptyChromaRadianceLatentImage")
        );
    }

    /// Reduced headers of the Comfy-Org YuE2 checkpoint: `(diffusion, text encoder, VAE)` as separate files.
    pub(crate) fn yue2_parts(layers: u64) -> (Value, Value, Value) {
        let empty = |shape: Value| serde_json::json!({"dtype":"BF16","shape":shape});
        let mut diffusion = serde_json::json!({
            "model.diffusion_model.vae2llm.weight": empty(serde_json::json!([2048, 64])),
            "model.diffusion_model.llm2vae.weight": empty(serde_json::json!([64, 2048])),
            "model.diffusion_model.latent_pos_embed.pe": empty(serde_json::json!([24576, 2048])),
            "model.diffusion_model.time_embedder.mlp.0.weight": empty(serde_json::json!([2048, 256])),
        });
        let mut encoder = serde_json::json!({
            "yue2_tokenizer_json": {"dtype":"U8","shape":[16]},
            "model.embed_tokens.weight": empty(serde_json::json!([184704, 2048])),
            "model.lm_head.weight": empty(serde_json::json!([184704, 2048])),
        });
        for n in 0..layers {
            let qkv = empty(serde_json::json!([4096, 2048]));
            diffusion
                [format!("model.diffusion_model.model.layers.{n}.self_attn.qkv_proj.weight")] =
                qkv.clone();
            encoder[format!("model.layers.{n}.self_attn.qkv_proj.weight")] = qkv;
        }
        let vae = serde_json::json!({
            "decoder.layers.1.layers.0.beta": empty(serde_json::json!([2048])),
            "decoder.layers.0.weight_v": empty(serde_json::json!([2048, 64, 7])),
            "decoder.layers.6.layers.1.weight_v": empty(serde_json::json!([128, 64, 4])),
        });
        (diffusion, encoder, vae)
    }

    /// Writes a header with contiguous offsets and a sparse payload of the declared size.
    pub(crate) fn write_sparse(path: &Path, mut header: Value) {
        let mut end = 0u64;
        for tensor in header.as_object_mut().unwrap().values_mut() {
            let width = if tensor["dtype"] == "U8" { 1 } else { 2 };
            let size = tensor["shape"]
                .as_array()
                .unwrap()
                .iter()
                .fold(width, |n, d| n * d.as_u64().unwrap());
            tensor["data_offsets"] = serde_json::json!([end, end + size]);
            end += size;
        }
        let text = header.to_string();
        let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
        bytes.extend(text.as_bytes());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &bytes).unwrap();
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(bytes.len() as u64 + end)
            .unwrap();
    }

    #[test]
    fn separate_yue2_files_are_recognized_only_in_the_form_core_loads() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let (diffusion, encoder, vae) = yue2_parts(2);
        write_sparse(&at("dit.safetensors"), diffusion.clone());
        write_sparse(&at("te.safetensors"), encoder.clone());
        write_sparse(&at("vae.safetensors"), vae.clone());
        for category in ["diffusion_models", "unet"] {
            assert_eq!(
                detect(category, &at("dit.safetensors"), None).as_deref(),
                Some("yue2")
            );
        }
        // A bare diffusion model is no checkpoint, and it does not become a LoRA family.
        assert_eq!(detect("checkpoints", &at("dit.safetensors"), None), None);
        assert_eq!(detect("loras", &at("dit.safetensors"), None), None);
        assert_eq!(
            yue2_layers(&at("dit.safetensors")).zip(yue2_layers(&at("te.safetensors"))),
            Some(((2, true), (2, false)))
        );
        // Without the prefix ComfyUI cannot recognize the file, so it is not offered either.
        let bare: serde_json::Map<String, Value> = diffusion
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.replace("model.diffusion_model.", ""), v.clone()))
            .collect();
        write_sparse(&at("bare.safetensors"), Value::Object(bare));
        assert_eq!(
            detect("diffusion_models", &at("bare.safetensors"), None),
            None
        );
        assert_eq!(yue2_layers(&at("bare.safetensors")), Some((2, false)));

        let component = |category: &str, name: &str| detect_component(category, &at(name));
        assert_eq!(
            component("text_encoders", "te.safetensors"),
            Some("yue2-text-encoder")
        );
        assert_eq!(component("vae", "vae.safetensors"), Some("yue2-vae"));
        let mut torch = vae.clone();
        for key in ["decoder.layers.0", "decoder.layers.6.layers.1"] {
            let v = torch
                .as_object_mut()
                .unwrap()
                .remove(&format!("{key}.weight_v"))
                .unwrap();
            torch[format!("{key}.parametrizations.weight.original1")] = v;
        }
        write_sparse(&at("torch.safetensors"), torch);
        assert_eq!(component("vae", "torch.safetensors"), Some("yue2-vae"));
        // The tokenizer rides in the encoder file; without it `CLIPLoader` type yue2 cannot run.
        let mut silent = encoder;
        silent
            .as_object_mut()
            .unwrap()
            .remove("yue2_tokenizer_json");
        write_sparse(&at("silent.safetensors"), silent);
        assert_eq!(component("text_encoders", "silent.safetensors"), None);
        assert_eq!(
            component_matches("yue2", "textEncoders", "yue2-text-encoder"),
            Some(true)
        );
        assert_eq!(component_matches("yue2", "vaes", "flux2-vae"), Some(false));
        assert!(runs_whole_or_split("yue2") && !runs_whole_or_split("sd15"));
    }

    #[test]
    fn a_separate_sdxl_unet_is_told_from_the_refiner_and_the_inpaint_model() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, label: u64, input: u64| {
            let tensor = |shape: Value| serde_json::json!({"dtype":"F16","shape":shape,"data_offsets":[0,0]});
            let mut head = serde_json::Map::new();
            for (key, shape) in [
                (
                    "input_blocks.0.0.weight",
                    serde_json::json!([320, input, 3, 3]),
                ),
                ("label_emb.0.0.weight", serde_json::json!([1280, label])),
                (
                    "output_blocks.0.0.in_layers.0.weight",
                    serde_json::json!([2560]),
                ),
            ] {
                head.insert(key.into(), tensor(shape));
            }
            write(dir.path(), name, Value::Object(head))
        };
        let unet = file("a.safetensors", 2816, 4);
        assert_eq!(detect("unet", &unet, None).as_deref(), Some("sdxl"));
        assert_eq!(detect("checkpoints", &unet, None), None);
        assert_eq!(detect("unet", &file("b.safetensors", 2560, 4), None), None);
        assert_eq!(detect("unet", &file("c.safetensors", 2816, 9), None), None);
    }

    #[test]
    fn ace_music_flash_official_aio_classifies_by_the_core_signature() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        // The official Comfy-Org int8_convrot AIO header: DiT keys under
        // model.diffusion_model., the looped LM under text_encoders., decoder under vae.
        let path = write(
            dir.path(),
            "ace_music_v1_flash_int8_convrot.safetensors",
            serde_json::json!({
                "model.diffusion_model.embeddings.hk_music_token_pair_proj.weight": t,
                "model.diffusion_model.layers.23.refiner_key": t,
                "model.diffusion_model.layers.0.self_attn.qkv.weight": t,
                "text_encoders.lm.layers.0.self_attn.q_proj.weight": t,
                "vae.bottleneck_block.act.alpha": t,
            }),
        );
        let (family, evidence) = detect_with_evidence("checkpoints", &path, None);
        assert_eq!(family.as_deref(), Some("ace-music-flash"));
        assert_eq!(evidence, Some(FamilyEvidence::Header));
        // The dropped node-pack wrapper bundle layout is not the official format.
        let wrapper = write(
            dir.path(),
            "ace_music_v1_flash.safetensors",
            serde_json::json!({
                "lm.model.language_model.embed_tokens.weight": t,
                "dit.lyrics_encoder.embed_tokens.weight": t,
                "decoder.bottleneck_block.act.alpha": t,
            }),
        );
        assert_eq!(detect("checkpoints", &wrapper, None), None);
    }

    #[test]
    fn flux2_and_flux3_signatures_use_the_flux2_scheduler() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let flux2 = write(
            dir.path(),
            "flux-2-klein-base-4b-fp8.safetensors",
            serde_json::json!({
                "model.diffusion_model.double_stream_modulation_img.lin.weight": t.clone(),
                "model.diffusion_model.img_in.weight": t.clone(),
            }),
        );
        assert_eq!(
            detect("diffusion_models", &flux2, None).as_deref(),
            Some("flux2")
        );
        let flux3 = write(
            dir.path(),
            "flux3.safetensors",
            serde_json::json!({
                "model.diffusion_model.content_mode_blocks.image.0.attn_out.weight": t.clone(),
                "model.diffusion_model.single_stream_modulations.txt.lin.weight": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &flux3, None).as_deref(),
            Some("flux3")
        );
        for id in ["flux2", "flux3"] {
            let recipe = image_recipe_by_id(id).unwrap();
            assert_eq!(recipe.latent, Some("EmptyFlux2LatentImage"));
            assert_eq!(recipe.sigma_node, Some("Flux2Scheduler"));
        }
    }

    #[test]
    fn fibo2_and_ernie_signatures_use_the_flux2_latent() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let fibo = write(
            dir.path(),
            "fibo2.safetensors",
            serde_json::json!({
                "model.diffusion_model.perceiver.latent_queries": t.clone(),
                "model.diffusion_model.layers.0.attention.qkv.weight": t.clone(),
            }),
        );
        assert_eq!(
            detect("diffusion_models", &fibo, None).as_deref(),
            Some("fibo2")
        );
        let ernie = write(
            dir.path(),
            "ernie_image.safetensors",
            serde_json::json!({
                "model.diffusion_model.layers.0.mlp.linear_fc2.weight": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &ernie, None).as_deref(),
            Some("ernie")
        );
        for id in ["fibo2", "ernie"] {
            assert_eq!(
                image_recipe_by_id(id).unwrap().latent,
                Some("EmptyFlux2LatentImage")
            );
        }
    }

    #[test]
    fn omnigen2_signature_is_kept_apart_from_boogu() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let path = write(
            dir.path(),
            "omnigen2.safetensors",
            serde_json::json!({
                "model.diffusion_model.time_caption_embed.timestep_embedder.linear_1.bias": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &path, None).as_deref(),
            Some("omnigen2")
        );
        assert_eq!(
            image_recipe_by_id("omnigen2").unwrap().latent,
            Some("EmptySD3LatentImage")
        );
    }

    #[test]
    fn ideogram4_and_boogu_signatures_keep_the_plain_recipe() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let ideogram = write(
            dir.path(),
            "ideogram4.safetensors",
            serde_json::json!({
                "model.diffusion_model.embed_image_indicator.weight": t.clone(),
                "model.diffusion_model.input_proj.weight": t.clone(),
            }),
        );
        assert_eq!(
            detect("diffusion_models", &ideogram, None).as_deref(),
            Some("ideogram4")
        );
        let boogu = write(
            dir.path(),
            "boogu_image.safetensors",
            serde_json::json!({
                "model.diffusion_model.double_stream_layers.0.img_instruct_attn.processor.img_to_q.weight": t.clone(),
                "model.diffusion_model.x_embedder.weight": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &boogu, None).as_deref(),
            Some("boogu")
        );
        assert_eq!(
            image_recipe_by_id("ideogram4").unwrap().latent,
            Some("EmptyFlux2LatentImage")
        );
        assert_eq!(
            image_recipe_by_id("boogu").unwrap().latent,
            Some("EmptySD3LatentImage")
        );
    }

    #[test]
    fn kandinsky5_image_signature_keeps_the_plain_recipe() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let path = write(
            dir.path(),
            "kandinsky5-image-lite.safetensors",
            serde_json::json!({
                "model.diffusion_model.visual_embeddings.in_layer.bias": t.clone(),
                "model.diffusion_model.text_transformer_blocks.0.feed_forward.in_layer.weight": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &path, None).as_deref(),
            Some("kandinsky5-image")
        );
        let recipe = image_recipe("kandinsky5_image");
        assert_eq!(recipe.latent, Some("EmptySD3LatentImage"));
        assert_eq!((recipe.zero_negative, recipe.patch), (false, None));
    }

    #[test]
    fn sd15_signature_is_kept_below_sdxl() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let sd15 = write(
            dir.path(),
            "v1-5-pruned.safetensors",
            serde_json::json!({
                "model.diffusion_model.conditioner.embedders.0.transformer.text_model.embeddings.token_embedding.weight": t.clone(),
            }),
        );
        assert_eq!(detect("checkpoints", &sd15, None).as_deref(), Some("sd15"));
        // SDXL keeps its two-embedder signature, so the CLIP-L-only rule never wins there.
        let sdxl = write(
            dir.path(),
            "sd_xl_base_1.0.safetensors",
            serde_json::json!({
                "model.diffusion_model.conditioner.embedders.0.transformer.text_model.embeddings.token_embedding.weight": t.clone(),
                "model.diffusion_model.conditioner.embedders.1.transformer.text_model.embeddings.token_embedding.weight": t,
            }),
        );
        assert_eq!(detect("checkpoints", &sdxl, None).as_deref(), Some("sdxl"));
    }

    #[test]
    fn pixart_and_hunyuan_dit_signatures_keep_the_plain_recipe() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let pixart = write(
            dir.path(),
            "pixart_sigma.safetensors",
            serde_json::json!({
                "model.diffusion_model.y_embedder.y_embedding": t.clone(),
                "model.diffusion_model.adaln_single.linear.weight": t.clone(),
            }),
        );
        assert_eq!(
            detect("diffusion_models", &pixart, None).as_deref(),
            Some("pixart")
        );
        let hydit = write(
            dir.path(),
            "hunyuan_dit_1.5.safetensors",
            serde_json::json!({
                "model.diffusion_model.mlp_t5.0.weight": t.clone(),
                "model.diffusion_model.x_embedder.proj.weight": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &hydit, None).as_deref(),
            Some("hunyuan-dit")
        );
        for id in ["pixart", "hunyuan-dit"] {
            let recipe = image_recipe_by_id(id).unwrap();
            assert_eq!(
                (recipe.latent, recipe.zero_negative, recipe.patch),
                (None, false, None)
            );
        }
    }

    #[test]
    fn hidream_signature_selects_the_family_without_a_sampling_patch() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let path = write(
            dir.path(),
            "hidream_i1_full.safetensors",
            serde_json::json!({
                "model.diffusion_model.caption_projection.0.linear.weight": t,
            }),
        );
        assert_eq!(
            detect("diffusion_models", &path, None).as_deref(),
            Some("hidream")
        );
        let recipe = image_recipe("hidream");
        assert_eq!(recipe.latent, Some("EmptySD3LatentImage"));
        assert_eq!((recipe.zero_negative, recipe.patch), (false, None));
    }

    #[test]
    fn z_image_signature_declares_its_recipe_points() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let dim = |n: u64| serde_json::json!({"dtype":"BF16","shape":[n,16],"data_offsets":[0,2]});
        let path = write(
            dir.path(),
            "z_image_turbo_bf16.safetensors",
            serde_json::json!({
                "model.diffusion_model.cap_embedder.1.weight": dim(3840),
                "model.diffusion_model.noise_refiner.0.attention.k_norm.weight": t.clone(),
            }),
        );
        assert_eq!(
            detect("diffusion_models", &path, None).as_deref(),
            Some("z-image")
        );
        // Lumina2 shares the key set; the 2304 shape selects it, not Z-Image.
        let lumina = write(
            dir.path(),
            "NetaYumev35_pretrained_all_in_one.safetensors",
            serde_json::json!({
                "model.diffusion_model.cap_embedder.1.weight": dim(2304),
                "model.diffusion_model.noise_refiner.0.attention.k_norm.weight": t.clone(),
            }),
        );
        assert_eq!(
            detect("checkpoints", &lumina, None).as_deref(),
            Some("lumina2")
        );
        let recipe = image_recipe("lumina2");
        assert_eq!(recipe.latent, Some("EmptySD3LatentImage"));
        assert!(recipe.zero_negative);
        assert_eq!(recipe.patch, Some(("ModelSamplingAuraFlow", 3.0)));
        // Unknown clip types keep the plain graph.
        let plain = image_recipe("unknown_type");
        assert_eq!(
            (plain.latent, plain.zero_negative, plain.patch),
            (None, false, None)
        );
    }

    /// `DEAS_FILE=<model> cargo test --lib detect_real_file -- --ignored --nocapture` prints the detected family.
    #[test]
    #[ignore]
    fn detect_real_file() {
        let path = std::path::PathBuf::from(std::env::var("DEAS_FILE").unwrap());
        println!("FAMILY={:?}", detect("diffusion_models", &path, None));
    }

    /// `DEAS_FILE=<file> DEAS_CATEGORY=<text_encoders|vae> cargo test --lib detect_real_component -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn detect_real_component() {
        let path = std::path::PathBuf::from(std::env::var("DEAS_FILE").unwrap());
        let category = std::env::var("DEAS_CATEGORY").unwrap();
        println!("COMPONENT={:?}", detect_component(&category, &path));
    }

    #[test]
    fn ltx_25_is_told_from_ltx_23_by_architecture_or_model_version_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let keys = serde_json::json!({"audio_to_video_attn.to_q.weight":t});
        let with = |name: &str, meta: Value| {
            let mut head = keys.clone();
            head["__metadata__"] = meta;
            write(dir.path(), name, head)
        };
        let cfg =
            serde_json::json!({"transformer":{"_class_name":"AVTransformer3DModel"}}).to_string();
        // The community FP8 transformer: no modelspec claim, only config + model_version.
        let v25 = with(
            "a.safetensors",
            serde_json::json!({"config":cfg,"model_version":"2.5.0"}),
        );
        assert_eq!(
            detect("diffusion_models", &v25, None).as_deref(),
            Some("ltx-2.5")
        );
        let v23 = with(
            "b.safetensors",
            serde_json::json!({"config":cfg,"model_version":"2.3.0"}),
        );
        assert_eq!(
            detect("diffusion_models", &v23, None).as_deref(),
            Some("ltx-2")
        );
        // A model_version on a non-LTX config never claims LTX 2.5.
        let other = with(
            "c.safetensors",
            serde_json::json!({"config":"{}","model_version":"2.5.0"}),
        );
        assert_eq!(
            detect("diffusion_models", &other, None).as_deref(),
            Some("ltx-2")
        );
        // The modelspec architecture of each generation.
        let a25 = with(
            "d.safetensors",
            serde_json::json!({"modelspec.architecture":"lightricks-ltx-video-2-5"}),
        );
        assert_eq!(
            detect("diffusion_models", &a25, None).as_deref(),
            Some("ltx-2.5")
        );
        let a23 = with(
            "e.safetensors",
            serde_json::json!({"modelspec.architecture":"lightricks-ltx-video-2-3"}),
        );
        assert_eq!(
            detect("diffusion_models", &a23, None).as_deref(),
            Some("ltx-2")
        );
        // Base-model fallback of other formats; LoRAs stay with the LTX 2 family.
        let plain = write(dir.path(), "f.bin", serde_json::json!({}));
        assert_eq!(
            detect("diffusion_models", &plain, Some("LTX 2.5")).as_deref(),
            Some("ltx-2.5")
        );
        assert_eq!(model_slots("ltx-2.5"), Vec::<&str>::new());
    }

    #[test]
    fn detects_by_architecture_signature_and_base() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let krea = write(
            dir.path(),
            "k.safetensors",
            serde_json::json!({"model.diffusion_model.txtfusion.projector.weight":t,"model.diffusion_model.blocks.0.attn.gate.weight":t}),
        );
        assert_eq!(
            detect("diffusion_models", &krea, None).as_deref(),
            Some("krea-2")
        );
        // Kohya spelling (`_` instead of `.`) of an Anima LoRA.
        let anima = write(
            dir.path(),
            "a.safetensors",
            serde_json::json!({"lora_unet_blocks_27_cross_attn_output_proj.lora_up.weight":t}),
        );
        assert_eq!(detect("loras", &anima, None).as_deref(), Some("anima"));
        // MOSS-Image LoRAs in every real-corpus spelling: ai-toolkit split q/k/v, fused qkv,
        // kohya `lora_unet_*`, PEFT `.default`, and attention-only (no FFN) adapters.
        for (name, keys) in [
            (
                "m1",
                vec!["diffusion_model.layers.0.proj.ffn_up_gate.lora_A.weight"],
            ),
            (
                "m2",
                vec!["lora_unet_layers_0_proj_ffn_up_gate.lora_down.weight"],
            ),
            (
                "m3",
                vec!["layers.0.proj.ffn_up_gate.lora_A.default.weight"],
            ),
            (
                "m4",
                vec![
                    "diffusion_model.layers.0.proj.o.lora_A.weight",
                    "diffusion_model.layers.0.proj.qkv.lora_A.weight",
                ],
            ),
            (
                "m5",
                vec![
                    "lora_unet_layers_0_proj_o.lora_down.weight",
                    "lora_unet_layers_0_proj_q.lora_down.weight",
                ],
            ),
        ] {
            let head: serde_json::Map<String, serde_json::Value> = keys
                .into_iter()
                .map(|k| (k.to_string(), t.clone()))
                .collect();
            let path = write(dir.path(), &format!("{name}.safetensors"), head.into());
            assert_eq!(
                detect("loras", &path, None).as_deref(),
                Some("moss-image"),
                "{name}"
            );
        }
        let declared = write(
            dir.path(),
            "d.safetensors",
            serde_json::json!({"__metadata__":{"modelspec.architecture":"MiniMax-H3/lora"},"x":t}),
        );
        assert_eq!(
            detect("loras", &declared, None).as_deref(),
            Some("minimax-h3")
        );
        // Turbo shares the base header; only the file name tells them apart, and LoRAs stay with the base.
        let q =
            serde_json::json!({"__metadata__":{"modelspec.architecture":"qwen-image-2.1"},"x":t});
        let turbo = write(
            dir.path(),
            "qwen21TurboOfficial_bf16.safetensors",
            q.clone(),
        );
        assert_eq!(
            detect("diffusion_models", &turbo, None).as_deref(),
            Some("qwen-image-2.1-turbo")
        );
        let base = write(dir.path(), "qwen_image_2.1_int8.safetensors", q.clone());
        assert_eq!(
            detect("diffusion_models", &base, None).as_deref(),
            Some("qwen-image-2.1")
        );
        let lora = write(dir.path(), "turbo-style.safetensors", q);
        assert_eq!(
            detect("loras", &lora, None).as_deref(),
            Some("qwen-image-2.1")
        );
        let unknown = write(dir.path(), "u.safetensors", serde_json::json!({"x":t}));
        // "turbo" alone never makes a Qwen Turbo: the header (or CivitAI base) must match too.
        let sdxl_turbo = write(
            dir.path(),
            "sdxl_turbo.safetensors",
            serde_json::json!({"conditioner.embedders.1.model.ln_final.weight":t}),
        );
        assert_eq!(
            detect("checkpoints", &sdxl_turbo, None).as_deref(),
            Some("sdxl")
        );
        let odd_turbo = write(dir.path(), "turbo.safetensors", serde_json::json!({"x":t}));
        assert_eq!(
            detect("checkpoints", &odd_turbo, Some("SDXL Turbo")).as_deref(),
            Some("sdxl")
        );
        assert_eq!(detect("checkpoints", &odd_turbo, None), None);
        assert_eq!(detect("checkpoints", &unknown, None), None);
        assert_eq!(
            detect("checkpoints", &unknown, Some("illustrious")).as_deref(),
            Some("sdxl")
        );
        assert_eq!(detect("vae", &krea, None), None);
        let huge = dir.path().join("h.safetensors");
        std::fs::write(&huge, (MAX_HEADER + 1).to_le_bytes()).unwrap();
        assert_eq!(detect("checkpoints", &huge, None), None);
    }

    /// LORA FAMILY ROUTING (1): the live failure shape — a `stable-diffusion-v1/lora`
    /// arch stamp over anima adaln tensors. sd15's builtin `lora` list is empty, so the
    /// arch claim is structurally unverifiable; the positive tensor-signature match
    /// (anima, any block number) outranks it. Real corpus: eight `loras/Anima/` files.
    #[test]
    fn a_lying_sd15_arch_claim_loses_to_anima_tensor_signatures() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let path = write(
            dir.path(),
            "MeMaAni_clone.safetensors",
            serde_json::json!({
                "__metadata__": {"modelspec.architecture": "stable-diffusion-v1/lora"},
                "lora_unet_blocks_0_adaln_modulation_cross_attn_1.lora_down.weight": t,
                "lora_unet_blocks_0_adaln_modulation_cross_attn_2.lora_up.weight": t,
                "lora_unet_blocks_27_adaln_modulation_mlp_1.lora_down.weight": t,
            }),
        );
        assert_eq!(detect("loras", &path, None).as_deref(), Some("anima"));
    }

    /// LORA FAMILY ROUTING (2): the guard on the fix — an HONEST sd15-era LoRA (no
    /// adaln tensors, no kohya base-model word) keeps its arch claim. The demotion arm
    /// only fires when a tensor signature positively names ANOTHER family; sd15's own
    /// topology has no competing signature here.
    #[test]
    fn an_honest_sd15_lora_keeps_its_arch_claim() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let mut head = serde_json::Map::new();
        head.insert(
            "__metadata__".to_owned(),
            serde_json::json!({"modelspec.architecture": "stable-diffusion-v1/lora"}),
        );
        for key in [
            "lora_unet_input_blocks_1_0",
            "lora_unet_down_blocks_0_attentions_0_transformer_blocks_0_attn_to_q",
            "lora_unet_down_blocks_2_attentions_1_transformer_blocks_0_attn_to_v",
            "lora_unet_mid_block_attentions_0_transformer_blocks_0_attn_to_k",
            "lora_unet_up_blocks_1_attentions_0_transformer_blocks_0_attn_to_k",
            "lora_unet_output_blocks_2_0",
            "lora_te_text_model_encoder_layers_0_mlp_fc1",
        ] {
            for tail in ["alpha", "lora_down.weight", "lora_up.weight"] {
                head.insert(format!("{key}.{tail}"), t.clone());
            }
        }
        let path = write(dir.path(), "detailfix_v3.safetensors", Value::Object(head));
        assert_eq!(detect("loras", &path, None).as_deref(), Some("sd15"));
    }

    /// LORA FAMILY ROUTING (3): the trainer's own metadata beats a contradicting
    /// arch claim even with no distinguishing tensors — `ss_base_model_version:
    /// "anima"` / `ss_network_module: "networks.lora_anima"` carry the exact family id.
    #[test]
    fn kohya_base_model_metadata_beats_a_contradicting_arch_claim() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let path = write(
            dir.path(),
            "character_sheet.safetensors",
            serde_json::json!({
                "__metadata__": {
                    "modelspec.architecture": "stable-diffusion-v1/lora",
                    "ss_base_model_version": "anima",
                    "ss_network_module": "networks.lora_anima",
                },
                "x": t,
            }),
        );
        assert_eq!(detect("loras", &path, None).as_deref(), Some("anima"));
    }

    /// LORA FAMILY ROUTING (4): the widened signatures are BLOCK-AGNOSTIC. A
    /// BallsDeep-style file trains only blocks 13..16 — the old `blocks.27.…` signature
    /// could never see it; the `lora.unet.blocks` + adaln token-pair signatures can.
    #[test]
    fn ballsdeep_style_block_range_adaln_keys_classify_anima() {
        let dir = tempfile::tempdir().unwrap();
        let t = serde_json::json!({"dtype":"BF16","shape":[1],"data_offsets":[0,2]});
        let mut head = serde_json::Map::new();
        head.insert(
            "__metadata__".to_owned(),
            serde_json::json!({"modelspec.architecture": "stable-diffusion-v1/lora"}),
        );
        for block in [13, 14, 15, 16] {
            for key in [
                format!("lora_unet_blocks_{block}_adaln_modulation_cross_attn_1"),
                format!("lora_unet_blocks_{block}_adaln_modulation_mlp_2"),
            ] {
                for tail in ["alpha", "lora_down.weight", "lora_up.weight"] {
                    head.insert(format!("{key}.{tail}"), t.clone());
                }
            }
        }
        let path = write(
            dir.path(),
            "BallsDeep_Anima_V1F_clone.safetensors",
            Value::Object(head),
        );
        assert_eq!(detect("loras", &path, None).as_deref(), Some("anima"));
    }

    /// Minimal GGUF v3 writer: a few KV pairs then tensor names, so detection sees preserved keys.
    fn write_gguf(dir: &Path, name: &str, arch: &str, keys: &[&str]) -> std::path::PathBuf {
        fn s(bytes: &mut Vec<u8>, v: &str) {
            bytes.extend((v.len() as u64).to_le_bytes());
            bytes.extend(v.as_bytes());
        }
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3u32.to_le_bytes()); // version
        bytes.extend((keys.len() as u64).to_le_bytes()); // tensor count
        bytes.extend((1u64).to_le_bytes()); // KV count
        s(&mut bytes, "general.architecture");
        bytes.extend(8u32.to_le_bytes()); // STRING
        s(&mut bytes, arch);
        for key in keys {
            s(&mut bytes, key);
            bytes.extend(2u32.to_le_bytes()); // n_dims
            bytes.extend([2u64, 4].map(|d| d.to_le_bytes()).concat()); // dims
            bytes.extend(0u32.to_le_bytes()); // GGML F32
            bytes.extend(0u64.to_le_bytes()); // offset
        }
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn detects_gguf_by_preserved_tensor_names_and_arch() {
        let dir = tempfile::tempdir().unwrap();
        let krea = write_gguf(
            dir.path(),
            "k.gguf",
            "krea",
            &[
                "model.diffusion_model.txtfusion.projector.weight",
                "model.diffusion_model.blocks.0.attn.gate.weight",
            ],
        );
        assert_eq!(
            detect("diffusion_models", &krea, None).as_deref(),
            Some("krea-2")
        );
        // A GGUF whose tensor names match nothing stays unknown, never a filename guess.
        let odd = write_gguf(dir.path(), "flux.gguf", "weird", &["a.b.weight"]);
        assert_eq!(detect("diffusion_models", &odd, None), None);
        // Non-safetensors companion architectures stay unknown for GGUF inputs.
        assert_eq!(detect("vae", &krea, None), None);
    }

    /// Wan 2.2 GGUFs from DaSiWa Quant Station (e.g. SnatchKiss) keep the Conv3d patch embedding
    /// 5-D; rejecting that descriptor hid every such model from the video pipeline.
    #[test]
    fn wan_gguf_with_a_5d_patch_embedding_is_detected() {
        fn s(bytes: &mut Vec<u8>, v: &str) {
            bytes.extend((v.len() as u64).to_le_bytes());
            bytes.extend(v.as_bytes());
        }
        let tensors: [(&str, &[u64]); 3] = [
            ("patch_embedding.weight", &[2, 2, 1, 36, 5120]),
            ("blocks.0.cross_attn.k.weight", &[5120, 5120]),
            ("blocks.0.cross_attn.k.bias", &[5120]),
        ];
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend((tensors.len() as u64).to_le_bytes());
        bytes.extend(1u64.to_le_bytes());
        s(&mut bytes, "general.architecture");
        bytes.extend(8u32.to_le_bytes());
        s(&mut bytes, "wan");
        for (name, dims) in tensors {
            s(&mut bytes, name);
            bytes.extend((dims.len() as u32).to_le_bytes());
            for d in dims {
                bytes.extend(d.to_le_bytes());
            }
            bytes.extend(10u32.to_le_bytes()); // GGML Q2_K
            bytes.extend(0u64.to_le_bytes());
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("DaSiWa_Wan22_I2V_14B_HIGH_v11_Q2_K.gguf");
        std::fs::write(&path, bytes).unwrap();
        for category in ["diffusion_models", "unet"] {
            assert_eq!(
                detect(category, &path, None).as_deref(),
                Some("wan"),
                "{category}"
            );
        }
    }

    #[test]
    fn hyperflow_gguf_variant_wins_over_the_plain_minimax_signature() {
        let dir = tempfile::tempdir().unwrap();
        // Real HyperFlow GGUFs carry no general.architecture; write_gguf with "" mirrors that.
        let h3 = [
            "model.diffusion_model.video.patch.proj.weight",
            "model.diffusion_model.audio.patch.proj.weight",
            "model.diffusion_model.blocks.0.attn.qkv_proj.weight",
        ];
        let plain = write_gguf(dir.path(), "minimax.gguf", "", &h3);
        assert_eq!(
            detect("diffusion_models", &plain, None).as_deref(),
            Some("minimax-h3")
        );
        let mut keys = h3.to_vec();
        keys.extend([
            "model.diffusion_model.hyperflow_gate",
            "model.diffusion_model.hyperflow_sigmas",
            "model.diffusion_model.endpoint_time_embedder.proj_in.weight",
        ]);
        let hf = write_gguf(
            dir.path(),
            "minimax_h3_fl2va_hyperflow_flash_14b-Q4_K_M.gguf",
            "",
            &keys,
        );
        assert_eq!(
            detect("diffusion_models", &hf, None).as_deref(),
            Some("minimax-h3-hyperflow")
        );
    }

    #[test]
    fn minimax_h3_image_signature_splits_from_the_video_families() {
        let dir = tempfile::tempdir().unwrap();
        // Real Comfy-Org H3-Image keys (bounded header read 2026-12-09): video + condition projections,
        // NO audio stream — the same discriminator core uses (comfy/model_detection.py).
        let image = [
            "model.diffusion_model.video.patch.proj.weight",
            "model.diffusion_model.condition.proj.weight",
            "model.diffusion_model.blocks.0.attn.qkv_proj.weight",
        ];
        let p = write_gguf(dir.path(), "minimax_h3_image_pruned.gguf", "", &image);
        assert_eq!(
            detect("diffusion_models", &p, None).as_deref(),
            Some("minimax-h3-image")
        );
        // A video checkpoint carries the audio stream and must stay with the video family:
        // the image family's single-key signature is listed after it and never wins first.
        let mut video = image.to_vec();
        video.push("model.diffusion_model.audio.patch.proj.weight");
        let v = write_gguf(dir.path(), "minimax_h3_video.gguf", "", &video);
        assert_eq!(
            detect("diffusion_models", &v, None).as_deref(),
            Some("minimax-h3")
        );
        // Component identities: the image family offers its own VAE and the shared H3 encoder,
        // while the video family never offers the image VAE.
        assert_eq!(
            component_matches("minimax-h3-image", "vaes", "minimax_h3_image_vae"),
            Some(true)
        );
        assert_eq!(
            component_matches("minimax-h3", "vaes", "minimax_h3_image_vae"),
            Some(false)
        );
        assert_eq!(
            component_matches("minimax-h3-image", "textEncoders", "minimax_h3"),
            Some(true)
        );
        // Recipe points the compilers read.
        let recipe = image_recipe_by_id("minimax-h3-image").unwrap();
        assert_eq!(recipe.cond_node, Some(("MiniMaxH3ImageConditioning", 1)));
        assert!(recipe.zero_negative && recipe.encode_node.is_none());
        assert_eq!(canvas_grid(Some("minimax-h3-image")), 16);
    }

    #[test]
    fn hyperflow_video_recipe_points_and_image_guard() {
        let vr = video_recipe("minimax-h3-hyperflow");
        assert_eq!(vr.gguf_loader, "HyperFlowGGUFLoader");
        assert_eq!(vr.safetensors_loader, "HyperFlowLoader");
        assert_eq!(vr.sigma_node, Some("HyperFlowSigmas"));
        assert_eq!(vr.fixed_sampler, Some("euler"));
        assert_eq!(vr.step_choices, [4, 6, 8]);
        let plain = video_recipe("minimax-h3");
        assert_eq!(plain.gguf_loader, "UnetLoaderGGUF");
        assert!(plain.sigma_node.is_none() && plain.step_choices.is_empty());
        assert!(video_only("minimax-h3-hyperflow"));
        assert!(!video_only("minimax-h3"));
        assert!(!video_only("sdxl"));
    }

    #[test]
    fn moss_identity_requires_both_model_signature_keys() {
        let dir = tempfile::tempdir().unwrap();
        let keys = [
            "shared_block_modulation.weight",
            "layers.0.proj.ffn_up_gate.weight",
        ];
        let both = serde_json::json!({keys[0]:{}, keys[1]:{}});
        let path = write(dir.path(), "renamed.safetensors", both.clone());
        assert_eq!(
            detect("diffusion_models", &path, None).as_deref(),
            Some("moss-image")
        );
        assert_eq!(detect("loras", &path, None), None);
        for key in keys {
            let mut partial = both.clone();
            partial.as_object_mut().unwrap().remove(key);
            let path = write(dir.path(), "mossImage_sft_bf16.safetensors", partial);
            assert_eq!(detect("diffusion_models", &path, None), None);
        }
    }

    type Signature<'a> = &'a [(&'a str, &'a [u64])];

    #[test]
    fn yue2_checkpoint_identity_requires_both_header_keys() {
        // Keys and shapes as inspected header-only on a real YuE2 3B checkpoint; no payload is read.
        let dir = tempfile::tempdir().unwrap();
        let keys = [
            "model.diffusion_model.llm2vae.weight",
            "text_encoders.model.embed_tokens.weight",
        ];
        let both = serde_json::json!({keys[0]:{"dtype":"BF16","shape":[64,2048]}, keys[1]:{"dtype":"BF16","shape":[184704,2048]}});
        let path = write(dir.path(), "renamed.safetensors", both.clone());
        assert_eq!(detect("checkpoints", &path, None).as_deref(), Some("yue2"));
        assert_eq!(detect("loras", &path, None), None);
        for key in keys {
            let mut partial = both.clone();
            partial.as_object_mut().unwrap().remove(key);
            let path = write(dir.path(), "yue2_3b.safetensors", partial);
            assert_ne!(detect("checkpoints", &path, None).as_deref(), Some("yue2"));
        }
    }

    // Sparse payloads exercise real header/offset validation without allocating model weights.
    fn component_file(dir: &Path, name: &str, tensors: Signature<'_>) -> std::path::PathBuf {
        let mut head = serde_json::Map::new();
        let mut end = 0;
        for (key, shape) in tensors {
            let start = end;
            end += shape.iter().product::<u64>() * 2;
            head.insert(
                (*key).into(),
                serde_json::json!({"dtype":"BF16", "shape":shape, "data_offsets":[start,end]}),
            );
        }
        let path = write(dir, name, Value::Object(head));
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() + end).unwrap();
        path
    }

    /// RelayVSR header fixture: real release shapes (Comfy-Org/RelayVSR, 2026-12-06), sparse payload.
    fn relay_file(
        dir: &Path,
        name: &str,
        tensors: Signature<'_>,
        config: Option<&str>,
    ) -> std::path::PathBuf {
        let mut head = serde_json::Map::new();
        if let Some(config) = config {
            head.insert("__metadata__".into(), serde_json::json!({"config": config}));
        }
        let mut end = 0;
        for (key, shape) in tensors {
            let start = end;
            end += shape.iter().product::<u64>() * 2;
            head.insert(
                (*key).into(),
                serde_json::json!({"dtype":"BF16", "shape":shape, "data_offsets":[start,end]}),
            );
        }
        let path = write(dir, name, Value::Object(head));
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() + end).unwrap();
        path
    }

    #[test]
    fn relay_vsr_files_are_told_apart_by_header_and_never_claim_wan() {
        let dir = tempfile::tempdir().unwrap();
        let model = |conv: u64| -> Vec<(&'static str, Vec<u64>)> {
            vec![
                ("patch_embedding.weight", vec![3072, 48, 1, 2, 2]),
                ("positive_conditioning", vec![512, 4096]),
                ("lq_proj_in.conv1.weight", vec![768, conv, 1, 1]),
                ("blocks.0.cross_attn.k.weight", vec![3072, 3072]),
                ("blocks.0.self_attn.q.weight", vec![3072, 3072]),
                ("head.head.weight", vec![192, 3072]),
            ]
        };
        for (conv, scale, id) in [(192, 2, "relayvsr-x2"), (768, 4, "relayvsr-x4")] {
            let tensors = model(conv);
            let borrowed: Vec<(&str, &[u64])> =
                tensors.iter().map(|(k, v)| (*k, v.as_slice())).collect();
            let path = relay_file(
                dir.path(),
                &format!("renamed_{scale}.safetensors"),
                &borrowed,
                None,
            );
            assert_eq!(relay_vsr_scale("diffusion_models", &path), Some(scale));
            assert_eq!(detect_component("diffusion_models", &path), Some(id));
            assert_eq!(detect_component("unet", &path), Some(id));
            assert_eq!(
                detect("diffusion_models", &path, None),
                None,
                "RelayVSR is not a Wan model"
            );
            // The keyframe model is not a VAE.
            assert_eq!(relay_vsr_scale("vae", &path), None);
        }
        let other = model(384);
        let borrowed: Vec<(&str, &[u64])> = other.iter().map(|(k, v)| (*k, v.as_slice())).collect();
        let path = relay_file(dir.path(), "odd.safetensors", &borrowed, None);
        assert_eq!(relay_vsr_scale("diffusion_models", &path), None);

        let flash: Signature<'_> = &[
            ("lr_encoder.layers.0.weight", &[64, 3, 3, 3]),
            ("condition_encoder.projection.weight", &[512, 48, 1, 1]),
            ("residual_projection.weight", &[768, 1024]),
        ];
        for (scale, id) in [(2, "relayvsr-flash-x2"), (4, "relayvsr-flash-x4")] {
            let config = format!(r#"{{"upscale_factor": {scale}, "variant": "S"}}"#);
            let path = relay_file(
                dir.path(),
                &format!("flash_{scale}.safetensors"),
                flash,
                Some(&config),
            );
            assert_eq!(relay_vsr_scale("vae", &path), Some(scale));
            assert_eq!(detect_component("vae", &path), Some(id));
            assert_eq!(relay_vsr_scale("diffusion_models", &path), None);
        }
        // Without the factor metadata ComfyUI refuses the decoder, so it is not identified.
        let path = relay_file(dir.path(), "flash_bare.safetensors", flash, Some("{}"));
        assert_eq!(relay_vsr_scale("vae", &path), None);
        let path = relay_file(dir.path(), "flash_nometa.safetensors", flash, None);
        assert_eq!(detect_component("vae", &path), None);
        // Truncated payload is never identified.
        let path = relay_file(
            dir.path(),
            "flash_cut.safetensors",
            flash,
            Some(r#"{"upscale_factor": 2}"#),
        );
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() - 1).unwrap();
        assert_eq!(relay_vsr_scale("vae", &path), None);
    }

    #[test]
    fn moss_companions_identify_unpacked_architectures_not_packed_weights() {
        let dir = tempfile::tempdir().unwrap();
        let qwen: Signature<'_> = &[
            ("model.language_model.embed_tokens.weight", &[248320, 4096]),
            (
                "model.language_model.layers.0.input_layernorm.weight",
                &[4096],
            ),
            ("model.language_model.layers.0.linear_attn.A_log", &[32]),
            (
                "model.language_model.layers.0.linear_attn.in_proj_qkv.weight",
                &[8192, 4096],
            ),
            (
                "model.language_model.layers.31.self_attn.q_proj.weight",
                &[8192, 4096],
            ),
            (
                "model.language_model.layers.31.mlp.up_proj.weight",
                &[12288, 4096],
            ),
        ];
        let vae: Signature<'_> = &[
            ("encoder.conv_in.weight", &[128, 3, 3, 3]),
            ("decoder.conv_in.weight", &[512, 32, 3, 3]),
            ("decoder.conv_out.weight", &[3, 128, 3, 3]),
            ("encoder.quant_conv.weight", &[64, 64, 1, 1]),
            ("bn.running_mean", &[128]),
            ("bn.running_var", &[128]),
        ];
        for (category, id, signature) in [("clip", "qwen3.5-9b", qwen), ("vae", "flux2-vae", vae)] {
            let path = component_file(dir.path(), "renamed.safetensors", signature);
            assert_eq!(detect_component(category, &path), Some(id));
            for n in 0..signature.len() {
                let mut wrong = signature.to_vec();
                wrong[n].1 = &[1];
                let path = component_file(dir.path(), "mossImage_sft_txt_int4.safetensors", &wrong);
                assert_eq!(
                    detect_component(category, &path),
                    None,
                    "{}",
                    signature[n].0
                );
            }
        }
        let mut packed = qwen.to_vec();
        packed[3].1 = &[8192, 2048];
        packed[4].1 = &[8192, 2048];
        packed[5].1 = &[12288, 2048];
        let path = component_file(dir.path(), "qwen3.5_9b.safetensors", &packed);
        assert_eq!(detect_component("text_encoders", &path), None);
    }

    #[test]
    fn packed_qwen_projection_with_codebook_is_recognized() {
        let dir = tempfile::tempdir().unwrap();
        let packed: Signature<'_> = &[
            ("model.language_model.embed_tokens.weight", &[248320, 4096]),
            (
                "model.language_model.layers.0.input_layernorm.weight",
                &[4096],
            ),
            ("model.language_model.layers.0.linear_attn.A_log", &[32]),
            (
                "model.language_model.layers.0.linear_attn.in_proj_qkv.weight",
                &[8192, 2048],
            ),
            (
                "model.language_model.layers.0.linear_attn.in_proj_qkv.weight_codebook",
                &[16],
            ),
            (
                "model.language_model.layers.0.linear_attn.in_proj_qkv.weight_s_channel",
                &[8192],
            ),
            (
                "model.language_model.layers.0.linear_attn.in_proj_qkv.weight_s_rel",
                &[8192, 256],
            ),
            (
                "model.language_model.layers.31.self_attn.q_proj.weight",
                &[8192, 2048],
            ),
            (
                "model.language_model.layers.31.self_attn.q_proj.weight_codebook",
                &[16],
            ),
            (
                "model.language_model.layers.31.self_attn.q_proj.weight_s_channel",
                &[8192],
            ),
            (
                "model.language_model.layers.31.self_attn.q_proj.weight_s_rel",
                &[8192, 256],
            ),
            (
                "model.language_model.layers.31.mlp.up_proj.weight",
                &[12288, 2048],
            ),
            (
                "model.language_model.layers.31.mlp.up_proj.weight_codebook",
                &[16],
            ),
            (
                "model.language_model.layers.31.mlp.up_proj.weight_s_channel",
                &[12288],
            ),
            (
                "model.language_model.layers.31.mlp.up_proj.weight_s_rel",
                &[12288, 256],
            ),
        ];
        let path = component_file(dir.path(), "qwen3.5_9b_packed.safetensors", packed);
        assert_eq!(detect_component("text_encoders", &path), Some("qwen3.5-9b"));
    }

    const QWEN_06: &[(&str, &[u64])] = &[
        ("model.embed_tokens.weight", &[151936, 1024]),
        ("model.layers.0.post_attention_layernorm.weight", &[1024]),
        ("model.layers.0.self_attn.q_norm.weight", &[128]),
        ("model.layers.0.self_attn.q_proj.weight", &[2048, 1024]),
        ("model.layers.27.mlp.up_proj.weight", &[3072, 1024]),
    ];

    #[test]
    fn companion_detection_ignores_renaming_and_category_aliases() {
        let dir = tempfile::tempdir().unwrap();
        let path = component_file(dir.path(), "qwen_3_600m.safetensors", QWEN_06);
        assert_eq!(detect_component("text_encoders", &path), Some("qwen3-0.6b"));
        let renamed = dir
            .path()
            .join("dasiwaAnima_luminousLabyrinthV1_txt.safetensors");
        std::fs::rename(path, &renamed).unwrap();
        assert_eq!(detect_component("clip", &renamed), Some("qwen3-0.6b"));
        assert_eq!(detect_component("vae", &renamed), None);
        assert_eq!(detect_component("loras", &renamed), None);
        assert_eq!(detect("text_encoders", &renamed, Some("Anima")), None);
        let wrong_format = renamed.with_extension("pt");
        std::fs::rename(renamed, &wrong_format).unwrap();
        assert_eq!(detect_component("clip", &wrong_format), None);
    }

    #[test]
    fn companion_detection_rejects_wrong_shapes_unknown_and_malformed_headers() {
        let dir = tempfile::tempdir().unwrap();
        for (key, _) in QWEN_06 {
            let mut tensors = QWEN_06.to_vec();
            tensors.iter_mut().find(|(k, _)| k == key).unwrap().1 = &[1];
            let path = component_file(dir.path(), "qwen_3_600m.safetensors", &tensors);
            assert_eq!(detect_component("text_encoders", &path), None, "{key}");
        }
        let path = component_file(dir.path(), "unknown.sft", &[("random.weight", &[1024])]);
        assert_eq!(detect_component("text_encoders", &path), None);
        let path = component_file(dir.path(), "truncated.safetensors", QWEN_06);
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(file.metadata().unwrap().len() - 1).unwrap();
        assert_eq!(detect_component("text_encoders", &path), None);
        for head in [
            serde_json::json!({"x":{"shape":[1],"dtype":"BF16","data_offsets":[2,0]}}),
            serde_json::json!({"x":{"shape":[u64::MAX,2],"dtype":"BF16","data_offsets":[0,0]}}),
            serde_json::json!({"x":{"shape":[-1],"dtype":"BF16","data_offsets":[0,0]}}),
            serde_json::json!({"x":{"shape":[1],"dtype":"BAD","data_offsets":[0,2]}}),
            serde_json::json!({"model.layers.0.self_attn.q_norm.weight":{}}),
        ] {
            let path = write(dir.path(), "bad.safetensors", head);
            assert_eq!(detect_component("text_encoders", &path), None);
        }
        for bytes in [
            vec![],
            vec![0; 7],
            (MAX_HEADER + 1).to_le_bytes().to_vec(),
            [8u64.to_le_bytes().as_slice(), b"{"].concat(),
        ] {
            let path = dir.path().join("bad.sft");
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(detect_component("clip", &path), None);
        }
    }

    #[test]
    fn companion_tensor_validation_rejects_bad_descriptors_and_overlaps() {
        let tensor = serde_json::json!({"dtype":"BF16","shape":[2],"data_offsets":[0,4]});
        let valid = serde_json::json!({"a":tensor});
        assert_eq!(valid_tensors(valid.as_object().unwrap(), 4), Some(()));
        for (field, bad) in [
            ("shape", serde_json::json!([-1])),
            ("shape", serde_json::json!([u64::MAX, 2])),
            ("shape", serde_json::json!([1, 1, 1, 1, 1, 1, 1, 1, 1])),
            ("dtype", serde_json::json!("unknown")),
            ("data_offsets", serde_json::json!([4, 0])),
            ("data_offsets", serde_json::json!([0, 2])),
            ("data_offsets", serde_json::json!([0, 4, 4])),
            ("data_offsets", serde_json::json!([4, 8])),
        ] {
            let mut head = valid.clone();
            head["a"][field] = bad;
            assert_eq!(valid_tensors(head.as_object().unwrap(), 4), None, "{field}");
        }
        for bad in [serde_json::json!(0), serde_json::json!({"config":7})] {
            let mut head = valid.clone();
            head["__metadata__"] = bad;
            assert_eq!(valid_tensors(head.as_object().unwrap(), 4), None);
        }
        let overlap = serde_json::json!({"a":tensor,"b":tensor});
        assert_eq!(valid_tensors(overlap.as_object().unwrap(), 4), None);
        assert_eq!(valid_tensors(valid.as_object().unwrap(), 5), None);
    }

    #[test]
    fn companion_signatures_discriminate_architectures_and_export_prefixes() {
        let dir = tempfile::tempdir().unwrap();
        for prefix in ["model.", "model.language_model."] {
            for (id, hidden, mlp, visual) in [
                ("qwen3-vl-4b", 2560, 9728, 4096),
                ("qwen3-vl-8b", 4096, 12288, 4608),
            ] {
                let keys = [
                    "embed_tokens.weight",
                    "layers.0.post_attention_layernorm.weight",
                    "layers.0.self_attn.q_norm.weight",
                    "layers.0.self_attn.q_proj.weight",
                    "layers.35.mlp.up_proj.weight",
                ]
                .map(|k| format!("{prefix}{k}"));
                let dims = [
                    vec![151936, hidden],
                    vec![hidden],
                    vec![128],
                    vec![4096, hidden],
                    vec![mlp, hidden],
                ];
                let mut tensors: Vec<_> = keys
                    .iter()
                    .zip(&dims)
                    .map(|(k, s)| (k.as_str(), s.as_slice()))
                    .collect();
                let norm = [visual];
                let merger = [hidden, visual];
                tensors.push(("model.visual.deepstack_merger_list.0.norm.weight", &norm));
                tensors.push(("model.visual.merger.linear_fc2.weight", &merger));
                let path = component_file(dir.path(), "renamed.sft", &tensors);
                assert_eq!(detect_component("text_encoders", &path), Some(id));
                tensors.pop();
                let path = component_file(dir.path(), "qwen3vl_4b.safetensors", &tensors);
                assert_eq!(detect_component("text_encoders", &path), None);
            }
        }
        let cases: &[(&str, &str, Signature<'_>)] = &[
            (
                "vae",
                "wan-2.1-vae",
                &[
                    ("conv2.weight", &[16, 16, 1, 1, 1]),
                    ("encoder.conv1.weight", &[96, 3, 3, 3, 3]),
                    ("decoder.conv1.weight", &[384, 16, 3, 3, 3]),
                    ("decoder.middle.0.residual.0.gamma", &[384, 1, 1, 1]),
                    ("decoder.head.2.weight", &[3, 96, 3, 3, 3]),
                ],
            ),
            (
                "vae",
                "qwen-image-2.1-vae",
                &[
                    ("conv2.weight", &[64, 64, 1, 1, 1]),
                    ("encoder.conv1.weight", &[96, 4, 1, 3, 3]),
                    ("decoder.conv1.weight", &[1152, 64, 1, 3, 3]),
                    ("decoder.middle.0.residual.0.gamma", &[1152, 1, 1, 1]),
                    ("decoder.head.2.weight", &[4, 144, 1, 3, 3]),
                    ("decoder.upsamples.0.upsamples.0.residual.2.weight", &[1]),
                ],
            ),
            (
                "text_encoders",
                "umt5-xxl",
                &[
                    ("shared.weight", &[256384, 4096]),
                    (
                        "encoder.block.0.layer.0.SelfAttention.k.weight",
                        &[4096, 4096],
                    ),
                    (
                        "encoder.block.23.layer.1.DenseReluDense.wi_1.weight",
                        &[10240, 4096],
                    ),
                ],
            ),
            (
                "vae",
                "ltx-2.3-audio-vae",
                &[
                    ("audio_vae.encoder.conv_in.conv.weight", &[128, 2, 3, 3]),
                    ("audio_vae.decoder.conv_in.conv.weight", &[512, 8, 3, 3]),
                    ("audio_vae.decoder.conv_out.conv.weight", &[2, 128, 3, 3]),
                    ("audio_vae.per_channel_statistics.mean-of-means", &[128]),
                    (
                        "vocoder.vocoder.resblocks.0.convs1.0.weight",
                        &[768, 768, 3],
                    ),
                ],
            ),
            (
                "text_encoders",
                "ltx-2.3-text-projection",
                &[
                    (
                        "text_embedding_projection.audio_aggregate_embed.weight",
                        &[2048, 188160],
                    ),
                    (
                        "text_embedding_projection.audio_aggregate_embed.bias",
                        &[2048],
                    ),
                    (
                        "text_embedding_projection.video_aggregate_embed.weight",
                        &[4096, 188160],
                    ),
                    (
                        "text_embedding_projection.video_aggregate_embed.bias",
                        &[4096],
                    ),
                ],
            ),
            (
                "text_encoders",
                "ltx-2.5-gemma-4",
                &[
                    (
                        "text_embedding_projection.audio_aggregate_embed.weight",
                        &[2048, 188160],
                    ),
                    (
                        "text_embedding_projection.audio_aggregate_embed.bias",
                        &[2048],
                    ),
                    (
                        "text_embedding_projection.video_aggregate_embed.weight",
                        &[4096, 188160],
                    ),
                    (
                        "text_embedding_projection.video_aggregate_embed.bias",
                        &[4096],
                    ),
                    ("model.embed_tokens.weight", &[262144, 3840]),
                    ("model.layers.0.self_attn.q_proj.weight", &[4096, 3840]),
                    ("model.layers.47.self_attn.q_proj.weight", &[8192, 3840]),
                ],
            ),
            (
                "vae",
                "ltx-2.5-video-vae",
                &[
                    ("encoder.conv_in.conv.weight", &[128, 48, 3, 3, 3]),
                    ("decoder.conv_in.weight", &[2048, 128]),
                    ("decoder.conv_in_x_t.weight", &[256, 48]),
                    ("decoder.conv_out.weight", &[48, 256]),
                    ("per_channel_statistics.mean-of-means", &[128]),
                ],
            ),
        ];
        for (category, id, tensors) in cases {
            let path = component_file(dir.path(), "unrelated-name.safetensors", tensors);
            assert_eq!(detect_component(category, &path), Some(*id));
            assert_eq!(
                detect_component(if *category == "vae" { "clip" } else { "vae" }, &path),
                None
            );
            for i in 0..tensors.len() {
                let mut wrong = tensors.to_vec();
                wrong[i].1 = &[2];
                let path = component_file(dir.path(), "familiar-name.safetensors", &wrong);
                // The Wan 2.2 layout marker is a presence guard, not a learned weight signature.
                if !wrong[i].0.contains("upsamples.0.upsamples") {
                    assert_eq!(
                        detect_component(category, &path),
                        None,
                        "{id}: {}",
                        wrong[i].0
                    );
                }
            }
        }
    }

    #[test]
    fn h3_component_signatures_match_measured_package_files() {
        // Tensors and shapes as measured from the MiniMax H3 Comfy package 2026-11-22;
        // ids come from the builtin.json family model-level lists, never invented.
        let dir = tempfile::tempdir().unwrap();
        let video: Signature<'_> = &[
            ("encoder.conv_in.weight", &[128, 3, 3, 3, 3]),
            ("encoder.conv_out.weight", &[48, 1024, 3, 3, 3]),
            ("decoder.transformer_blocks.0.ff.w1.weight", &[16384, 2048]),
        ];
        let audio: Signature<'_> = &[
            ("latents_mean", &[32]),
            ("latents_std", &[32]),
            ("dec_in_proj.weight", &[2048, 32, 1]),
        ];
        for (id, tensors) in [("h3_video_vae", video), ("h3_audio_vae", audio)] {
            let path = component_file(dir.path(), "unrelated-name.safetensors", tensors);
            assert_eq!(detect_component("vae", &path), Some(id));
            assert_eq!(detect_component("clip", &path), None);
            for i in 0..tensors.len() {
                let mut wrong = tensors.to_vec();
                wrong[i].1 = &[1];
                let path =
                    component_file(dir.path(), "minimax_h3_video_vae_fp16.safetensors", &wrong);
                assert_eq!(
                    detect_component("vae", &path),
                    None,
                    "{id}: {}",
                    tensors[i].0
                );
            }
        }
        // The int8 ConvRot variant is told apart by its quantization tensors, not by shapes alone.
        let int8: Signature<'_> = &[
            ("encoder.conv_in.weight", &[128, 3, 3, 3, 3]),
            ("encoder.conv_out.weight", &[48, 1024, 3, 3, 3]),
            ("decoder.transformer_blocks.0.ff.w1.weight", &[16384, 2048]),
            (
                "decoder.transformer_blocks.0.ff.w1.comfy_quant",
                &[16384, 2048],
            ),
            (
                "decoder.transformer_blocks.0.attn.to_qkv.weight_scale",
                &[16384, 2048],
            ),
        ];
        let path = component_file(
            dir.path(),
            "minimax_h3_video_vae_int8_convrot.safetensors",
            int8,
        );
        assert_eq!(detect_component("vae", &path), Some("h3_video_vae_int8"));
        // Without the quantization tensors the same shapes stay the fp16 id.
        let path = component_file(dir.path(), "minimax_h3_video_vae_fp16.safetensors", video);
        assert_eq!(detect_component("vae", &path), Some("h3_video_vae"));
        // Near-miss: 16-channel latent statistics are not the H3 audio VAE.
        let mut narrow = audio.to_vec();
        narrow[0].1 = &[16];
        let path = component_file(dir.path(), "minimax_h3_audio_vae_fp32.safetensors", &narrow);
        assert_eq!(detect_component("vae", &path), None);
    }

    #[test]
    fn h3_text_encoder_signature_requires_fifty_layers_and_qwen3_norms() {
        // Tensors and shapes as measured from the MiniMax H3 Comfy package 2026-11-22
        // (clip/MiniMax/qwen3vl_32b_minimax_h3_bf16.safetensors).
        let dir = tempfile::tempdir().unwrap();
        let encoder: Signature<'_> = &[
            ("model.embed_tokens.weight", &[151936, 5120]),
            ("model.layers.0.self_attn.q_norm.weight", &[128]),
            ("model.layers.0.self_attn.q_proj.weight", &[8192, 5120]),
            ("model.layers.49.mlp.up_proj.weight", &[25600, 5120]),
        ];
        let path = component_file(dir.path(), "unrelated-name.safetensors", encoder);
        assert_eq!(detect_component("text_encoders", &path), Some("minimax_h3"));
        assert_eq!(detect_component("vae", &path), None);
        for i in 0..encoder.len() {
            let mut wrong = encoder.to_vec();
            wrong[i].1 = &[1];
            let path = component_file(
                dir.path(),
                "qwen3vl_32b_minimax_h3_bf16.safetensors",
                &wrong,
            );
            assert_eq!(
                detect_component("text_encoders", &path),
                None,
                "{}",
                encoder[i].0
            );
        }
        // The layers.50 guard rejects deeper 5120-hidden Qwen3-VL derivatives.
        let mut deeper = encoder.to_vec();
        deeper.push(("model.layers.50.self_attn.q_proj.weight", &[8192, 5120]));
        let path = component_file(
            dir.path(),
            "qwen3vl_32b_minimax_h3_bf16.safetensors",
            &deeper,
        );
        assert_eq!(detect_component("text_encoders", &path), None);
    }

    #[test]
    fn builtin_minimax_h3_families_declare_the_component_trio() {
        for family in ["minimax-h3", "minimax-h3-hyperflow"] {
            assert_eq!(
                component_matches(family, "textEncoders", "minimax_h3"),
                Some(true)
            );
            assert_eq!(
                component_matches(family, "vaes", "h3_video_vae"),
                Some(true)
            );
            assert_eq!(component_matches(family, "vaes", "h3_sol_vae"), Some(true));
            assert_eq!(
                component_matches(family, "audioVaes", "h3_audio_vae"),
                Some(true)
            );
            assert_eq!(
                component_matches(family, "textEncoders", "h3_audio_vae"),
                Some(false)
            );
        }
    }

    /// `DEAS_LIVE_MODELS=<models root> cargo test --lib live_family_scan -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_family_scan() {
        let root = std::env::var("DEAS_LIVE_MODELS").expect("DEAS_LIVE_MODELS");
        let started = std::time::Instant::now();
        let models = crate::downloads::models::scan(Path::new(&root)).unwrap();
        for m in models.iter().filter(|m| {
            [
                "checkpoints",
                "diffusion_models",
                "unet",
                "loras",
                "text_encoders",
                "clip",
                "vae",
            ]
            .contains(&m.category.as_str())
        }) {
            println!(
                "{:<17} {:<28} {}",
                m.category,
                m.component
                    .as_deref()
                    .or(m.family.as_deref())
                    .unwrap_or("-"),
                m.name
            );
        }
        println!("{} files in {:?}", models.len(), started.elapsed());
    }
}
