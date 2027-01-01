//! The FILL PLANE (API-DESIGN §9b, §SR14.1, ruling E12): a bare request becomes the
//! complete versioned intent that `jobs::compile` demands.
//!
//! Stock already owns the compiler: [`crate::jobs::compile`] is a pure
//! `intent JSON -> graph JSON` function in this crate, and M4 wires it. What the agent
//! plane must add is the plane in front of it — the §6 defaults ladder plus the mode and
//! pairing laws that expand `{family, mode, prompt, model}` into ONE FLAT intent object
//! obeying compile's exact key law: 13 required fields, plus at most one of each optional
//! key it counts; any other key is "Missing or unknown diagnostic intent fields".
//!
//! One plan, two outputs:
//!
//! * [`IntentPlan::envelope`] — the OURS-side versioned record: every resolved field with
//!   its winning ladder tier, the values the mode laws dropped, and the slots still open.
//! * [`IntentPlan::complete_or_refuse`] — the compile-ready flat intent, produced only
//!   when every resolver-owned slot landed; otherwise it names every open slot.
//!
//! Honest gaps: `checkpoint`, `positivePrompt`, `outputPrefix`, and `diffusion` for
//! `loader: "diffusion"` families, are model-resolution territory (M3b). This plane never
//! invents a checkpoint, a prompt or an output prefix.
//!
//! Scope of this leg: no route, no `ROUTE_INDEX` row, no `jobs::compile` call (M3b/M4).
//! Validation here covers compile's *shape and pairing* laws only — value ranges and the
//! live backend model allowlists stay with `compile` and `runnable::check`, so there is
//! never a second authority to disagree with. Where a stock validator is already
//! `pub(crate)` (`comfy_model_name`, `model_name`, `mask_name`, `safe_choice`,
//! `safe_output_prefix`, `valid_options`, `is_gguf`, `validate_lora_format`) this plane
//! calls that function instead of restating its rules.

// The plane is consumed by the queue door (M3b enqueue, M4 generate). Until that leg
// lands, only this module's own tests call it, so the lint is silenced deliberately and
// documented rather than accidentally: nothing below is unreachable by design.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

use super::defaults::{self, DefaultsSheet, Dials, ResolvedField, Tier, DIAL_NAMES, MODES};
use super::errors::{ApiError, ErrorKind};

/// The OURS-side envelope schema version — distinct from the intent's own recipe
/// `version`, which is the stock compiler's and stays `1`.
pub(crate) const ENVELOPE_VERSION: u32 = 1;

/// Recipe identity of `jobs::compile`'s image arm; the compiler is stock (§SR14.1).
const IMAGE_RECIPE_ID: &str = "checkpoint-text-to-image-diagnostic";
/// The only recipe version that arm accepts (`i["version"].as_f64() == Some(1.0)`).
const IMAGE_RECIPE_VERSION: u8 = 1;

/// Recipe identity of `jobs_video::compile`'s video arm (LEG M9c; the compiler is
/// stock). `pub(crate)` so the spool's row reconstruction reads the same home.
pub(crate) const VIDEO_RECIPE_ID: &str = "video-generation";
/// The video arm's recipe version law (`i["version"].as_f64() == Some(1.0)`).
const VIDEO_RECIPE_VERSION: u8 = 1;

/// `jobs_video::validate`'s 17 required flat-intent fields, verbatim. A law-named
/// test pins this list against the mirror in the module's tests.
pub(crate) const VIDEO_REQUIRED_FIELDS: [&str; 17] = [
    "recipeId",
    "version",
    "family",
    "positivePrompt",
    "negativePrompt",
    "model",
    "textEncoder",
    "vae",
    "seed",
    "width",
    "height",
    "frames",
    "frameRate",
    "steps",
    "cfg",
    "sampler",
    "scheduler",
];

/// The video arm's optional keys this plane passes through. The stock `dials`
/// optional — the H3 Dial Rack — rides here since LEG M12: the stock UI attaches
/// the rack to the video intent as top-level `dials` (`Workbench.tsx:1226`
/// `withDials`; `jobs_video.rs` OPTIONAL:1), and the queue door tells the two uses
/// of the wire word apart by JSON shape — the ladder block is an OBJECT of dial
/// names, the rack an ARRAY of rows. The rows are gated by
/// `check_video_passthrough_shape`, which calls the stock `validate_dial_row`.
/// The H3 audio wrapper `audioEnhance` rides here since LEG M15: 13 grew to 14.
/// It is NOT one of `jobs_video::OPTIONAL` — it is the wrapper `jobs::compile`
/// validates through `audio_post::settings` (jobs.rs:448-451) and then STRIPS
/// before dispatch, while the enhancement itself is a native post-render stage
/// off the job machinery (jobs_audio_post.rs; jobs.rs:2387): the compiled graph
/// never carries it. The door arm calls the stock `settings` validator itself.
static VIDEO_PASSTHROUGH_KEYS: [&str; 16] = [
    "multiPass",
    "dials",
    "streamDecode",
    "faceRefine",
    "enhancedPreview",
    "latentUpscale",
    "videoPost",
    "sourceVideo",
    "output",
    "loras",
    "options",
    "firstFrame",
    "lastFrame",
    "chunks",
    "audioEnhance",
    "exactSize",
];

/// The pinned H3 mode vocabulary for the `video` mode arm (REF2VA belongs to the
/// `ref2va` mode). Mirrors `jobs_video::H3_MODES` minus REF2VA; a law-named test
/// pins both halves.
static VIDEO_H3_MODES: [&str; 4] = ["T2VA", "I2VA", "L2VA", "FL2VA"];

/// Recipe identity of `jobs_music::compile`'s music arm (LEG M9e; the compiler is
/// stock). `pub(crate)` so the spool's row reconstruction reads the same home.
pub(crate) const MUSIC_RECIPE_ID: &str = "music-generation";
/// The music arm's recipe version law (`i["version"].as_f64() == Some(1.0)`).
const MUSIC_RECIPE_VERSION: u8 = 1;

/// Recipe identity of a DRAINABLE RefMod export row (LEG AF2-M24b, owner law
/// E28: "REFMOD = DRAINABLE ROW for consistency"). A PLANE-side routing word
/// only: the stock export compiler (`jobs_refmod::compile`) takes NO `recipeId`
/// at all, so this word selects the spool/cycle arm and never reaches the
/// request. LEG AF2-M24c landed the queue-door grammar: `MODE_SPECS` carries
/// `refmod` as `ModeTarget::RefmodExport`, the fill dispatcher arms it to
/// `fill_refmod` (the closed request grammar), and the queue door mints the row
/// through `spool::Spool::append_refmod_row` — never the render plan path.
pub(crate) const REFMOD_RECIPE_ID: &str = "refmod-export";

/// The one family the mode-`refmod` row runs (LEG AF2-M24c, manager ruling 5):
/// the RefMod export verbs are the stock MiniMax H3 natives
/// (`jobs_refmod`/`native_h3_*`), so any other family word is an honest
/// `modeUnsupported` until data proves otherwise — `minimax-h3-hyperflow`
/// included (no stock export arm is proven for the HyperFlow GGUF row).
/// An OMITTED family means this family (the creation door requires none).
pub(crate) const REFMOD_FAMILY: &str = "minimax-h3";

/// Recipe identity of a DRAINABLE dial-creation row (owner ruling 2026-12-10
/// 21:55: "dial creates MUST go through the queue -> generate API call method").
/// A PLANE-side routing word only: the stock maker node takes no `recipeId`, so
/// this word selects the spool/cycle arm and never reaches the request. The
/// queue door validates the row with the ONE stock validator and mints it
/// through `spool::Spool::append_dial_make_row`; the drain's dialmake arm posts
/// the compiled maker graph INSIDE the cycle — never at queue time, never
/// outside one (the H3 text encoder's load killed this box's engine once).
pub(crate) const DIALMAKE_RECIPE_ID: &str = "dial-make";

/// The one family the mode-`dialmake` row runs: the H3-only ruling, the same
/// word and shape as [`REFMOD_FAMILY`] (the maker rides the H3 stack's diffusion
/// models and text encoder; no other family has the arm). An OMITTED family
/// means this family (the creation door requires none).
pub(crate) const DIALMAKE_FAMILY: &str = REFMOD_FAMILY;

/// The closed request map `jobs_refmod::compile` accepts — its `known` array,
/// verbatim (a law-named test pins the two homes; the same seven the creation
/// door validates via `results::REFMOD_FIELDS`). The ONLY keys a refmod row's
/// flat intent may carry: stock compile refuses any unknown request key, so
/// every plane-only envelope word (recipeId, family, seed, version) is stripped
/// at reconstruction.
pub(crate) const REFMOD_EXPORT_KEYS: [&str; 7] = [
    "name",
    "description",
    "conceptType",
    "media",
    "refmods",
    "vae",
    "audioVae",
];

/// `jobs_music::validate`'s 16 required flat-intent fields — every non-`Option` field
/// of the stock YuE2 `Intent` struct (jobs_music.rs :47-69). A law-named test pins the
/// list against the stock field names.
pub(crate) const MUSIC_REQUIRED_FIELDS: [&str; 16] = [
    "recipeId",
    "version",
    "family",
    "mode",
    "planning",
    "checkpoint",
    "style",
    "lyrics",
    "seed",
    "maxDuration",
    "steps",
    "cfg",
    "sampler",
    "scheduler",
    "generation",
    "outputPrefix",
];

/// The music arm's optional intent keys: the whole `Option` half of the stock struct
/// (`abc`, `sourceAudio`, `audioEncoder`, `diffusion`, `audioFormat`). The arm's deny
/// law is absolute — the stock derive is `deny_unknown_fields` — so the emitted key set
/// is exactly `MUSIC_REQUIRED_FIELDS` plus the members of this list the request carried.
/// No LoRA bag, no `options` bag, no image key can ride a music intent, and the
/// whitelist test says so. `audioFormat` is shared by all three arms (each stock Intent
/// counts it as an Option field), so it rides every music door.
static MUSIC_PASSTHROUGH_KEYS: [&str; 5] = [
    "abc",
    "sourceAudio",
    "audioEncoder",
    "diffusion",
    "audioFormat",
];

/// The music arm's YuE2 family. Stock dispatch is one test
/// (`jobs_music::compile`: `if i["family"] != "yue2" { return ace::compile(i) }`);
/// the door mirrors that split exactly (LEG M14b): this family runs the YuE2 key
/// law, every music family with a `builtin.json` `music` profile runs the ACE-Step
/// arm ([`is_ace_music_family`]), and the two arms share only the recipe identity.
const MUSIC_YUE2_FAMILY: &str = "yue2";

/// The ACE Music Flash family (M-03): the official ComfyUI core nodes' whole-song
/// text-to-music family — its stock compile arm is `jobs_music_flash::compile`, and
/// the door mirrors that dispatch as the music recipe's third arm.
pub(crate) const MUSIC_FLASH_FAMILY: &str = "ace-music-flash";

/// True for the ACE-Step music families: the rows whose stock compile arm is
/// `jobs_music_ace::compile` — read as data, a `builtin.json` `music` profile. The
/// family words are the sheet ids verbatim (`ace-step-1-0`, the six
/// `ace-step-1-5-*` rows); stock knows no shorter alias and the door invents none.
pub(crate) fn is_ace_music_family(family: &str) -> bool {
    defaults::builtin_music_profile(family).is_some()
}

/// `jobs_music_ace::validate`'s 16 required flat-intent fields — every non-`Option`
/// field of the stock ACE-Step `Intent` struct (jobs_music_ace.rs :38-57): the YuE2
/// list with the required `ace{}` settings block in place of `generation`, and the
/// struct's one `Option` field (`diffusion`, the 1.5 split triple) owned by the
/// resolver-slot law instead of a passthrough. A law-named test pins the list
/// against the stock field names.
pub(crate) const MUSIC_ACE_REQUIRED_FIELDS: [&str; 16] = [
    "recipeId",
    "version",
    "family",
    "mode",
    "planning",
    "checkpoint",
    "style",
    "lyrics",
    "seed",
    "maxDuration",
    "steps",
    "cfg",
    "sampler",
    "scheduler",
    "outputPrefix",
    "ace",
];

/// The ACE Music Flash stock `Intent`'s own 11 flat-intent fields (jobs_music_flash.rs,
/// `deny_unknown_fields`, camelCase): the recipe identity, the stock t2m mode word,
/// the two text keys, the seed, the grid duration, the ABC bool and the two slots.
/// The sampling constants (ab3, 15 steps, CFG 1, simple, denoise 1) are compiler
/// homes, not intent fields — and unlike the ACE struct the flash struct counts no
/// `planning` word, no `ace` block and no optional field at all.
pub(crate) const MUSIC_FLASH_REQUIRED_FIELDS: [&str; 11] = [
    "recipeId",
    "version",
    "family",
    "mode",
    "style",
    "lyrics",
    "seed",
    "maxDuration",
    "abc",
    "checkpoint",
    "outputPrefix",
];

/// The flash door's stock-home floors — exactly what the Studio sends for a bare run
/// (`defaultAceMusicFlash` in src/lib/musicIntent.ts: duration 60, ABC on — the
/// official template's default route): the duration seed sits on the family's 0.04 s
/// grid (60 / 0.04 = 1500 frames), so the stock gate admits it untouched.
const MUSIC_FLASH_DURATION_SEED: f64 = 60.0;
const MUSIC_FLASH_ABC_DEFAULT: bool = true;

/// The stock gate's bounds and step (jobs_music_flash::validate): 0.08–600 s on the
/// node's 0.04 s frame grid — ComfyUI validation rounds off-grid values silently and
/// DEAS refuses them, at the door and in the compiler alike (M-03 law).
const MUSIC_FLASH_MIN_DURATION: f64 = 0.08;
const MUSIC_FLASH_MAX_DURATION: f64 = 600.0;
const MUSIC_FLASH_DURATION_STEP: f64 = 0.04;

/// The core's formatted-prompt truncation budget (comfy/text_encoders/ace_music_flash.py,
/// mirrored by jobs_music_flash::prompt_length — shared with this door): DEAS refuses
/// the over-length prompt at the fill plane instead of letting the core truncate.
const MUSIC_FLASH_PROMPT_CHARS: usize = 4096;

/// `src/lib/aceStepData.json` embedded once — the same data-only plugin the stock
/// `jobs_music_ace::settings` gate reads for its bounds and vocabularies. One home:
/// the door's `ace{}` gate can never drift from the compiler's.
static ACE_STEP_DATA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../src/lib/aceStepData.json"))
        .expect("the bundled aceStepData plugin is valid")
});

/// The four free-vocabulary members the stock `ace` block counts beside its bounded
/// keys (`jobs_music_ace::settings` :60-66): `timeSignature`/`language`/`keyScale`
/// ride closed vocabularies in the same plugin, `generateAudioCodes` is a boolean.
static ACE_VOCAB_KEYS: [&str; 4] = [
    "timeSignature",
    "language",
    "keyScale",
    "generateAudioCodes",
];

/// The stock Workbench's seed for the whole `ace{}` block
/// (`src/lib/musicIntent.ts:7 defaultAceSettings`), with the family `music` profile's
/// `shift` overriding it — the pairing the stock `Workbench.part5.test.tsx:1444`
/// pins (`ace:{...defaultAceSettings,shift}`). A mirror of stock homes, exactly like
/// [`MUSIC_GENERATION_DEFAULTS`] is, not a value this plane invented.
fn ace_floor_block(shift: f64) -> Value {
    let mut block = json!({
        "shift": shift,
        "lyricsStrength": 1,
        "bpm": 120,
        "timeSignature": "4",
        "language": "en",
        "keyScale": "C major",
        "generateAudioCodes": true,
        "lmCfg": 2,
        "temperature": 0.85,
        "topP": 0.9,
        "topK": 0,
        "minP": 0
    });
    integralize_ace_block(&mut block);
    block
}

/// The duration the stock Workbench seeds t2m with (`musicIntent.ts:52
/// musicMaxDuration.t2m` = 120 s), SNAPPED to the family's latent grid exactly as the
/// stock UI snaps before submitting (`musicIntent.ts:27 normalizeAceDuration`, the
/// clamp + epsilon branch mirrored verbatim): the 1.0 grid (4096 samples per
/// 44100 Hz frame) cannot answer 120.0 s, and the stock compiler refuses an off-grid
/// duration rather than truncating a frame — the door answers the UI's own value.
fn ace_duration_seed(profile: &defaults::MusicProfile) -> f64 {
    let seconds = 120.0;
    let frames = (seconds * profile.sample_rate / profile.samples_per_latent)
        .round()
        .max((profile.sample_rate / profile.samples_per_latent).ceil())
        .min((1000.0 * profile.sample_rate / profile.samples_per_latent).floor());
    let mut duration = frames * profile.samples_per_latent / profile.sample_rate;
    // The original core truncates, so the seed sits one epsilon above a
    // roundoff-short boundary (the stock UI's own fix, mirrored verbatim).
    if profile.version == "1.0" && (duration * profile.sample_rate / 512.0 / 8.0).floor() != frames
    {
        duration += f64::EPSILON * duration;
    }
    duration
}

/// The music arm's closed `planning` vocabulary (the words stock `validate`'s
/// combination match accepts).
static MUSIC_PLANNING: [&str; 3] = ["off", "full", "melody"];

/// The stock `generation{}` bounds, mirrored from `jobs_music::validate` :156-171.
/// The compiler demands the block unconditionally, so the arm completes it from
/// [`MUSIC_GENERATION_DEFAULTS`] and refuses a request block outside these ranges.
static MUSIC_GENERATION_BOUNDS: [(&str, f64, f64); 5] = [
    ("temperature", 0.0, 5.0),
    ("topP", 0.01, 1.0),
    ("topK", 1.0, 32768.0),
    ("repetitionPenalty", 0.01, 10.0),
    ("cfgScale", 0.0, 100.0),
];

/// The `generation{}` seed values the stock Workbench writes for the same block
/// (`src/lib/musicIntent.ts` `defaultMusicGeneration`): the same defaults the operator
/// sees in the Generate tab, so a queued row matches an interactive run of the same
/// model. This is a mirror of a stock home, not a value this plane invented; a
/// law-named test pins the five numbers against the stock bounds they must sit in.
static MUSIC_GENERATION_DEFAULTS: [(&str, f64); 5] = [
    ("temperature", 1.0),
    ("topP", 0.95),
    ("topK", 100.0),
    ("repetitionPenalty", 1.2),
    ("cfgScale", 1.0),
];

/// The stock `abc{}` bounds, mirrored from `jobs_music::abc_settings` :90-98. The arm
/// never seeds this block — ABC planning is a request decision — so a `full`/`melody`
/// plan without it is a refusal naming the key.
static MUSIC_ABC_BOUNDS: [(&str, f64, f64); 6] = [
    ("maxTokens", 1.0, 20000.0),
    ("temperature", 0.0, 5.0),
    ("topP", 0.01, 1.0),
    ("topK", 1.0, 32768.0),
    ("repetitionPenalty", 0.01, 10.0),
    ("penaltyWindow", 1.0, 20000.0),
];

/// The members of the two sub-blocks whose stock field is a `u64`: serde refuses a
/// fraction with a parse sentence, so the door refuses it by the cause instead.
static MUSIC_INTEGRAL_KEYS: [&str; 3] = ["topK", "maxTokens", "penaltyWindow"];

/// Emits one music sub-block with every [`MUSIC_INTEGRAL_KEYS`] member as a JSON
/// INTEGER. The stock `generation`/`abc` structs are `deny_unknown_fields` `u64`
/// fields, and serde refuses a float even when the value is integral
/// (`invalid type: floating point 100.0, expected u64`) — so any value entering an
/// integral key (the floor's stock-tier defaults AND a request block that
/// [`check_music_block`], proven integral) must be emitted integral. One home;
/// callers run `check_music_block` first, which bounds the value and proves the
/// fraction is zero.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn integralize_music_block(value: &Value) -> Value {
    let mut block = value.clone();
    if let Some(object) = block.as_object_mut() {
        for key in MUSIC_INTEGRAL_KEYS {
            if let Some(number) = object.get(key).and_then(Value::as_f64) {
                object.insert(key.to_owned(), json!(number.round() as u64));
            }
        }
    }
    block
}

/// The YuE2 latent clock (the node's 0.04 s step — stock `validate` refuses anything
/// off the grid) and the duration the stock Workbench seeds text-to-music with
/// (`src/lib/musicIntent.ts` `musicMaxDuration.t2m`, carried by `Workbench.tsx`'s
/// `usePref` seed), inside the stock `0.04..=900` range.
const MUSIC_DURATION_STEP: f64 = 0.04;
const MUSIC_DURATION_FLOOR: f64 = 120.0;
const MUSIC_DURATION_LIMIT: f64 = 900.0;

/// The stock `text()` cap on `style` and `lyrics` (jobs_music.rs :80-86): at most
/// 16384 characters, 65536 bytes, no NUL.
const MUSIC_TEXT_CHARS: usize = 16_384;
const MUSIC_TEXT_BYTES: usize = 65_536;

/// One music cover takes exactly one audio reference: the stock `sourceAudio` field is
/// a single `Option<String>`, so a second audio is refused naming the cap.
const MUSIC_MAX_AUDIO: usize = 1;

/// compile's 13 required flat-intent fields, verbatim from its image arm.
///
/// `pub(crate)` so the spool's row reconstruction ([`super::spool::flat_intent`])
/// iterates the same single home instead of restating the key law.
pub(crate) const REQUIRED_FIELDS: [&str; 13] = [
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

/// compile's optional intent keys that this plane passes through for compile to validate.
static PASSTHROUGH_KEYS: [&str; 23] = [
    "multiPass",
    "inputImage",
    "inputMask",
    "maskBlur",
    "inpaintCrop",
    "inputLayers",
    "inputResize",
    "upscaleModel",
    "refine",
    "faceRefine",
    "imageReference",
    "nativeImageReference",
    "loras",
    "h3Edit",
    "lyingSigma",
    "sigmas",
    "skipLayers",
    "latentUpscale",
    "wildcard",
    "rtxPost",
    "componentOverrides",
    "regions",
    "exactSize",
];

/// Resolver-owned slots: left open here, named by [`IntentPlan::missing_slots`].
static SLOT_KEYS: [&str; 4] = ["checkpoint", "positivePrompt", "outputPrefix", "diffusion"];

/// Non-dial request keys this plane interprets itself.
static CONTROL_KEYS: [&str; 2] = ["seed", "imageCompression"];

/// Which stock key law the flat intent obeys: one value per recipe, so the required
/// list and the emission law can never disagree the way a stale boolean would.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyLaw {
    /// The image arm: 13 required fields plus the image-only optional keys.
    Image,
    /// The video arm (LEG M9c): 17 required fields, the family block, no image keys.
    Video,
    /// The YuE2 half of the music recipe (LEG M9e): 16 required fields,
    /// `deny_unknown_fields` strict — nothing outside the stock `Intent` struct's own
    /// field list may ride.
    Music,
    /// The ACE-Step half of the music recipe (LEG M14b): 16 required fields with the
    /// required `ace{}` block in place of `generation`, and the 1.5 split triple as
    /// the struct's one optional field — a resolver slot, not a passthrough.
    MusicAce,
    /// The ACE Music Flash half of the music recipe (M-03): the stock Intent's own
    /// 11 fields — no `planning` word, no `ace` block, no sampling keys and no
    /// optional field at all; `abc` is the bool toggle, not a block, and the family
    /// is the official all-in-one checkpoint (a stray `diffusion` slot stays
    /// unemitted, exactly as in the YuE2 arm).
    MusicFlash,
}

/// Where a mode's job runs in the stock compiler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModeTarget {
    /// The image arm of `jobs::compile` (checkpoint and split-loader image recipes).
    Image,
    /// `jobs_video::compile` (recipeId `video-generation`): `ref2va` is the
    /// reference-matrix form (`h3.media` built from the E16 arrays), `video` is the
    /// t2v/i2v/v2v form on ltx-2/wan/minimax-h3/hyperflow (LEG M9c).
    Video,
    /// `jobs_music::compile` (recipeId `music-generation`): text-to-music on the
    /// YuE2 arm (the E16 `audio[]` reference becoming the stock cover row, LEG M9e)
    /// and on the ACE-Step arm (mode t2m only, the required `ace{}` block, LEG M14b).
    Music,
    /// The RefMod export row (E28, queue grammar LEG AF2-M24c): NOT a stock compile
    /// arm — the row's submission is the stock RefMod export (`jobs_refmod::compile`
    /// over the backend's native verbs), reached through the drain's refmod arm.
    /// The fill plane validates the closed request grammar and returns the export
    /// map; no render ladder, no slots, no dials, no recipe key law.
    RefmodExport,
    /// The dial-creation row (owner ruling 2026-12-10 21:55): NOT a stock compile
    /// arm — the row's submission is the `MAIDialMake` maker graph posted to the
    /// owned backend DURING the cycle drain, because the maker's text-encoder load
    /// must never run outside a VRAM cycle. The fill plane validates the closed
    /// request grammar with the ONE stock validator and returns the request map;
    /// no render ladder, no slots, no dials, no recipe key law.
    DialMakeExport,
    /// In the closed mode vocabulary, no leg built yet: the plane refuses with
    /// `modeUnsupported` and names the leg that will build it.
    Deferred { leg: &'static str },
}

/// One row of the mode table: what the mode demands of the family, of the request and of
/// the ladder. Data, not control flow — the closed mode vocabulary stays in
/// [`defaults::MODES`]; this table gives every one of those words a compile-side meaning.
struct ModeSpec {
    mode: &'static str,
    target: ModeTarget,
    /// `builtin.json` `pipelines` words a family must declare for this mode (any-of);
    /// empty means the mode is not pipeline-gated yet.
    pipelines: &'static [&'static str],
    /// Intent keys the mode cannot run without (beyond the 13 required fields).
    requires: &'static [&'static str],
    /// Intent keys the mode refuses: the pairing laws that would otherwise trip compile.
    forbids: &'static [&'static str],
    /// Dials the mode floors when no ladder tier supplied them. `upscale` runs the stock
    /// upscale-only leg — resize plus model upscale, no diffusion pass — so denoise 0 is
    /// the mode's own law, not a fabricated value.
    floors: &'static [(&'static str, f64)],
}

/// Image modes run through the image arm; the rest are honest refusals for now (§SR14.5).
/// One row per [`defaults::MODES`] word — the arrays must stay the same length and
/// carry the same words (a law test pins it).
///
/// Design ruling (LEG M12, manager-ruled; owner confirmation pending): `sam3` and
/// `sam3_video` are DESIGN-EXCLUDED from v1, not merely unbuilt. The stock compile
/// arms for them EXIST and run ahead of the video and music arms (`jobs.rs:453-457`:
/// `jobs_sam3_video::is_video_mask` then `jobs_sam3::is_sam3`), but the closed
/// 13-word mode vocabulary [`defaults::MODES`] excludes them BY RULING. The door
/// therefore refuses a `sam3` mode word one wall earlier than the `Deferred` row
/// class: `bodyInvalid` naming the closed vocabulary (pinned by
/// `the_sam3_mode_words_are_design_excluded_and_name_the_closed_vocabulary`), a different
/// class from the `modeUnsupported` refusals below — those words are IN the
/// vocabulary and await a leg; these words are not in the vocabulary at all.
static MODE_SPECS: [ModeSpec; 14] = [
    ModeSpec {
        mode: "t2i",
        target: ModeTarget::Image,
        pipelines: &["t2i"],
        requires: &[],
        // An `inputImage` without its paired `denoise`, or a mask/refine leg, is a
        // different job: refusing here keeps the emitted intent shape-valid for compile.
        forbids: &[
            "inputImage",
            "inputMask",
            "maskBlur",
            "inpaintCrop",
            "inputLayers",
            "inputResize",
            "upscaleModel",
            "refine",
            "latentUpscale",
            "h3Edit",
            "faceRefine",
        ],
        floors: &[],
    },
    ModeSpec {
        mode: "i2i",
        target: ModeTarget::Image,
        pipelines: &["i2i"],
        // `denoise` is a ladder dial; the mode requires it because compile demands it
        // exactly when `inputImage` is present.
        requires: &["inputImage", "denoise"],
        forbids: &[
            "inputMask",
            "maskBlur",
            "inpaintCrop",
            "upscaleModel",
            "refine",
            // LEG M14a: `latentUpscale` is NOT a mode-level forbid. Stock accepts it on
            // an i2i job — `jobs.rs:687` demands exactly "an unmasked MiniMax H3 edit",
            // i.e. the `h3Edit` pairing plus the `minimax-h3` family with no mask, which
            // the pairing law at `check_image_pairing` (below) already enforces on both
            // walls. Leaving it mode-forbidden refused a shape the stock compiler builds
            // (`jobs_tests.rs:3045 h3_still_intent()` + the block at :3071): a capability
            // hole, pinned closed by
            // `intent_truth::h3_still_latent_upscale_lands_the_latent_pass_not_the_model_upscale_shape`.
        ],
        floors: &[],
    },
    ModeSpec {
        mode: "inpaint",
        target: ModeTarget::Image,
        // No family declares an `inpaint` pipeline at v0.3.14: inpaint is an i2i leg with
        // a mask, so the i2i pipeline is the honest gate (§SR14.5 gap note).
        pipelines: &["i2i"],
        requires: &["inputImage", "denoise", "inputMask"],
        // compile: an `inputMask` is "an uploaded mask for an UNRESIZED inputImage".
        // PR13 stage 3 (owner direction 2026-12-15): `regions` is ADMITTED here. The
        // inpaint leg and the regions chain are ORTHOGONAL in the compile — the noise-mask
        // chain (W/X/Y) preserves the unmasked source while the regions chain re-homes only
        // the positive/model links — so ONE inpaint row preserves the rest of the image and
        // pushes multiple regional prompts into the edited sections at once (the
        // single-render inpaint×regional combination, Invoke's model). The compiler already
        // composes them; pinned by
        // `regions_compose_with_the_inpaint_legs_after_the_input_image_arm`.
        forbids: &["inputResize", "upscaleModel", "refine", "latentUpscale"],
        floors: &[],
    },
    ModeSpec {
        mode: "refine",
        target: ModeTarget::Image,
        // The refine pass rides a t2i or an i2i first pass, exactly as stock's `post` leg.
        pipelines: &["t2i", "i2i"],
        requires: &["refine"],
        forbids: &[
            "inputMask",
            "maskBlur",
            "inpaintCrop",
            "upscaleModel",
            "latentUpscale",
        ],
        floors: &[],
    },
    ModeSpec {
        mode: "upscale",
        target: ModeTarget::Image,
        // Stock's upscale-only leg is an i2i job: `inputImage`, `inputResize` and the
        // top-level `upscaleModel` (compile demands `inputResize` beside it).
        pipelines: &["i2i"],
        requires: &["inputImage", "denoise", "inputResize", "upscaleModel"],
        // PR13 stage 1 (N9, orchestrator ruling): `regions` is refused HERE too — at the
        // upscale mode's denoise-0 floor a region conditioning can never be visible, so the
        // key would be a silent no-op on this mode; the same forbids-before-unknown-key wall
        // answers `modeUnsupported` naming it (the inpaint row's refusal above is the idiom).
        // `multiPass` likewise: there is no generation to sample again.
        forbids: &[
            "refine",
            "inputMask",
            "maskBlur",
            "inpaintCrop",
            "latentUpscale",
            "regions",
            "multiPass",
        ],
        floors: &[("denoise", 0.0)],
    },
    ModeSpec {
        mode: "refmod",
        // E28 (queue grammar landed, LEG AF2-M24c): a drainable RefMod export
        // ROW, not a render mode. No pipeline gate (the export is not a
        // Workbench recipe), no ladder requires/forbids/floors — the grammar
        // walls are `fill_refmod`'s closed request set and the family law is
        // the H3-only ruling (`REFMOD_FAMILY`), both one-home.
        target: ModeTarget::RefmodExport,
        pipelines: &[],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    ModeSpec {
        mode: "ref2va",
        target: ModeTarget::Video,
        pipelines: &["ref2v"],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    ModeSpec {
        mode: "video",
        target: ModeTarget::Video,
        pipelines: &["t2v", "i2v", "v2v"],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    ModeSpec {
        mode: "music",
        target: ModeTarget::Music,
        pipelines: &["t2m"],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    // The three video-recipe words (LEG M9c vocab growth, manager-approved): each
    // gates exactly one stock pipeline word; the generic `video` word above gates
    // any of the three. The arm is `fill_video`'s non-ref2va shape either way —
    // the concrete words let the surface and the queue name the job the family
    // actually declares (wan answers `i2v`, never `t2v`).
    ModeSpec {
        mode: "t2v",
        target: ModeTarget::Video,
        pipelines: &["t2v"],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    ModeSpec {
        mode: "i2v",
        target: ModeTarget::Video,
        pipelines: &["i2v"],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    ModeSpec {
        mode: "v2v",
        target: ModeTarget::Video,
        pipelines: &["v2v"],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    // The music-recipe word (LEG M9e vocab growth, manager-approved): the generic
    // `music` word above and this concrete one both gate the single stock pipeline
    // word `t2m`, and `t2m` is the word the music intent itself carries in its `mode`
    // field. `cover` stays out of the closed vocabulary — it is the stock intent's
    // second `mode` word, reached by sending an audio reference, not a door word.
    ModeSpec {
        mode: "t2m",
        target: ModeTarget::Music,
        pipelines: &["t2m"],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
    // OWNER RULING 2026-12-10 21:55: `dialmake` is the dial-creation ROW —
    // a drainable `MAIDialMake` submission, not a render mode. No pipeline gate
    // (the maker is not a Workbench recipe), no ladder requires/forbids/floors —
    // the grammar walls are the stock validator (`fill_dialmake`) and the family
    // law is the H3-only ruling (`DIALMAKE_FAMILY`), both one-home: exactly the
    // `refmod` row's shape.
    ModeSpec {
        mode: "dialmake",
        target: ModeTarget::DialMakeExport,
        pipelines: &[],
        requires: &[],
        forbids: &[],
        floors: &[],
    },
];

/// The mode table's pipeline gate as data (LEG M13): the `pipelines` words one
/// [`MODE_SPECS`] row demands, for surfaces that must enumerate which families a mode
/// can run (the settings-truth harness builds its combo matrix from this single home,
/// so the matrix can never drift from the mode table). `None` for a mode word outside
/// the closed vocabulary; an empty slice means the mode is not pipeline-gated.
pub(crate) fn mode_pipeline_gate(mode: &str) -> Option<&'static [&'static str]> {
    MODE_SPECS
        .iter()
        .find(|spec| spec.mode == mode)
        .map(|spec| spec.pipelines)
}

/// Intent keys a family's stock image path refuses; the plane refuses them at the door
/// instead of letting compile discover them (P7: verify at the door, never surprise at
/// runtime). Extras refuse; ladder-supplied dials are dropped and recorded.
static FAMILY_KEY_REFUSALS: [(&str, &[&str], &str); 1] = [(
    "moss-image",
    &["sigmas", "inputLayers", "options"],
    "unverified on MOSS-Image stock-side (plain t2i, VAE i2i, masked inpaint, LoRAs and the refine/upscale post pass only)",
)];

/// A filled intent plan: the ladder output, the validated request-side keys and the
/// resolver-owned slots. Cheap to keep in memory; the flat intent is derived on demand.
#[derive(Clone, Debug)]
pub(crate) struct IntentPlan {
    family: String,
    mode: &'static str,
    /// The §6 ladder output (dial fields + floors) in preview order, adjusted by mode
    /// floors (added), mode laws (cleared to `none`, recorded in `dropped`) and the
    /// receipt echo of the row-owned content key `inputMask` (appended when the row
    /// carries it — PR12 F1).
    fields: Vec<ResolvedField>,
    seed: Value,
    seed_mode: String,
    seed_mode_source: &'static str,
    seed_value_source: &'static str,
    /// Validated request-side keys, passed through to the flat intent verbatim.
    extras: Map<String, Value>,
    slots: Slots,
    dropped: Vec<DroppedField>,
    /// The recipe identity the flat intent carries (`compile`'s arm selected by the mode).
    recipe_id: &'static str,
    recipe_version: u8,
    /// Which stock key law the flat intent obeys (image / video / music). One value
    /// per recipe, so the required list and the emission law cannot disagree.
    key_law: KeyLaw,
}

/// The slots the queue door (M3b) resolves: model identity, prompt text, output naming and
/// the split-loader component recipe. `Option`, never a placeholder value.
///
/// `Serialize`/`Deserialize` so the durable spool can store and reload the four slot
/// values verbatim (API-DESIGN §5: the row must make the flat intent reconstructable).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub(crate) struct Slots {
    pub(crate) checkpoint: Option<String>,
    pub(crate) positive_prompt: Option<String>,
    pub(crate) output_prefix: Option<String>,
    pub(crate) diffusion: Option<Value>,
}

/// One ladder value the mode or family law removed from the emitted intent.
#[derive(Clone, Debug, Serialize)]
struct DroppedField {
    field: &'static str,
    reason: &'static str,
}

/// (a) The versioned OURS-side record of one fill. Serializes in declaration order, so
/// the same fill always produces the same bytes.
#[derive(Serialize)]
pub(crate) struct Envelope<'a> {
    #[serde(rename = "apiVersion")]
    api_version: u32,
    family: &'a str,
    mode: &'a str,
    recipe: RecipeRef,
    fields: &'a [ResolvedField],
    seed: SeedRecord<'a>,
    /// Intent keys taken verbatim from the request side.
    extras: Vec<&'a str>,
    dropped: &'a [DroppedField],
    #[serde(rename = "missingSlots")]
    missing_slots: Vec<&'static str>,
}

/// The stock compiler identity the flat intent carries.
#[derive(Serialize)]
struct RecipeRef {
    #[serde(rename = "recipeId")]
    recipe_id: &'static str,
    version: u8,
}

/// The seed as this plane resolved it: the `seedMode` tier, the value, and which tier the
/// value itself came from. Reproducibility (§6) needs the drawn value, not just the mode.
#[derive(Serialize)]
struct SeedRecord<'a> {
    mode: &'a str,
    #[serde(rename = "modeSource")]
    mode_source: &'static str,
    value: &'a Value,
    #[serde(rename = "valueSource")]
    value_source: &'static str,
}

impl IntentPlan {
    /// The versioned envelope for this fill (output (a)).
    pub(crate) fn envelope(&self) -> Envelope<'_> {
        Envelope {
            api_version: ENVELOPE_VERSION,
            family: &self.family,
            mode: self.mode,
            recipe: RecipeRef {
                recipe_id: self.recipe_id,
                version: self.recipe_version,
            },
            fields: &self.fields,
            seed: SeedRecord {
                mode: &self.seed_mode,
                mode_source: self.seed_mode_source,
                value: &self.seed,
                value_source: self.seed_value_source,
            },
            extras: self.extras.keys().map(String::as_str).collect(),
            dropped: &self.dropped,
            missing_slots: self.missing_slots(),
        }
    }

    /// The family word this plan filled.
    pub(crate) fn family(&self) -> &str {
        &self.family
    }

    /// The resolver slot values the request carried. The spool stores them so a row
    /// reconstructs its flat intent without the live plan (API-DESIGN §5).
    pub(crate) fn slots(&self) -> &Slots {
        &self.slots
    }

    /// The validated request-side passthrough keys and their values. The envelope
    /// records only the key names, so the spool stores this map to keep the row
    /// reconstruction complete.
    pub(crate) fn extras(&self) -> &Map<String, Value> {
        &self.extras
    }

    /// Every field the flat intent still lacks, named as the intent spells it (sorted).
    /// Includes the gated `diffusion` slot for `loader: "diffusion"` families.
    pub(crate) fn missing_slots(&self) -> Vec<&'static str> {
        let mut missing = self.intent_values().1;
        missing.sort_unstable();
        missing.dedup();
        missing
    }

    /// (b) The compile-ready flat intent, or every still-open field named (sorted).
    ///
    /// The emitted key set is exactly compile's law: the 13 required fields plus the
    /// optional keys present, and nothing the mode table forbids.
    pub(crate) fn complete_or_refuse(&self) -> Result<Value, Vec<&'static str>> {
        let (mut values, mut missing) = self.intent_values();
        if !missing.is_empty() {
            missing.sort_unstable();
            missing.dedup();
            return Err(missing);
        }
        for (key, value) in &self.extras {
            values.insert(key.clone(), value.clone());
        }
        // The family word selects compile's internal image-recipe patch; the fill plane
        // owns it, so the request never carries a `family` key of its own.
        values.insert("family".to_string(), json!(self.family));
        Ok(Value::Object(values))
    }

    /// Resolves the 13 required fields, returning the values found and the names missing.
    fn intent_values(&self) -> (Map<String, Value>, Vec<&'static str>) {
        let mut values = Map::new();
        let mut missing = Vec::new();
        let required: &[&'static str] = match self.key_law {
            KeyLaw::Image => &REQUIRED_FIELDS,
            KeyLaw::Video => &VIDEO_REQUIRED_FIELDS,
            KeyLaw::Music => &MUSIC_REQUIRED_FIELDS,
            KeyLaw::MusicAce => &MUSIC_ACE_REQUIRED_FIELDS,
            KeyLaw::MusicFlash => &MUSIC_FLASH_REQUIRED_FIELDS,
        };
        for &field in required {
            let value = match field {
                "recipeId" => Some(json!(self.recipe_id)),
                "version" => Some(json!(self.recipe_version)),
                "seed" => Some(self.seed.clone()),
                // The video arm counts `family` in its required fields; the image
                // arm writes the same key through `complete_or_refuse`.
                "family" => Some(json!(self.family)),
                // The video model identity rides the resolver slots: the checkpoint
                // slot names the model file, the split-loader component recipe
                // carries the text encoder and the VAE the recipe demands.
                "model" => self.slots.checkpoint.clone().map(Value::String),
                "textEncoder" => self
                    .slots
                    .diffusion
                    .as_ref()
                    .and_then(|diffusion| diffusion.get("textEncoder"))
                    .cloned(),
                "vae" => self
                    .slots
                    .diffusion
                    .as_ref()
                    .and_then(|diffusion| diffusion.get("vae"))
                    .cloned(),
                "positivePrompt" => self.slots.positive_prompt.clone().map(Value::String),
                "checkpoint" => self.slots.checkpoint.clone().map(Value::String),
                "outputPrefix" => self.slots.output_prefix.clone().map(Value::String),
                // §6.5: no tier and no floor supplies a negative prompt. compile accepts
                // an empty one, and an unconditional empty is the honest floor for a mode
                // that names no negative conditioning (a family with a stock negative gets
                // that value from the ladder instead).
                "negativePrompt" => Some(self.dial("negativePrompt").unwrap_or_else(|| json!(""))),
                _ => self.dial(field),
            };
            match value {
                Some(value) => {
                    values.insert(field.to_string(), value);
                }
                None => missing.push(field),
            }
        }
        // Split-loader families (`loader: "diffusion"`) cannot load through
        // CheckpointLoaderSimple: the component recipe is a slot M3b resolves.
        if self.needs_diffusion() && self.slots.diffusion.is_none() {
            missing.push("diffusion");
        }
        // The split-loader component recipe is a resolver-owned compile key — for
        // the image arm only: the video recipe counts no `diffusion` key, its
        // components land as the required `textEncoder`/`vae` fields above, and the
        // YuE2 pair rides the passthrough extras (`fill_music_yue2`). The ACE struct
        // counts one as a slot: the 1.5 split triple (M14b).
        match self.key_law {
            KeyLaw::Image => {
                if let Some(diffusion) = &self.slots.diffusion {
                    values.insert("diffusion".to_string(), diffusion.clone());
                }
            }
            KeyLaw::Video => {
                // `outputPrefix` is optional in the video key law but a resolver slot:
                // a supplied one must land in the flat intent.
                if let Some(prefix) = &self.slots.output_prefix {
                    values.insert("outputPrefix".to_string(), json!(prefix));
                }
            }
            // The YuE2 arm's `outputPrefix` is a required field, already resolved
            // above; its optional keys are the passthrough extras.
            // The flash struct is the same story (M-03): the all-in-one checkpoint
            // recipe counts no component field, so its stray slot stays unemitted.
            KeyLaw::Music | KeyLaw::MusicFlash => {}
            KeyLaw::MusicAce => {
                // The stock ACE struct's one optional field: the 1.5 split triple,
                // a required slot by the loader law (the fill arm refused the 1.0
                // pairing by the stock cause, so a present slot here is always legal).
                if let Some(diffusion) = &self.slots.diffusion {
                    values.insert("diffusion".to_string(), diffusion.clone());
                }
            }
        }
        // Ladder-supplied optional keys that compile counts in its key law. The
        // video whitelist carries none of the image-only trio; the music struct
        // counts no ladder-supplied optional key whatsoever.
        let ladder_optionals: &[&str] = match self.key_law {
            KeyLaw::Image => &["denoise", "imageFormat", "imageCompression", "options"],
            KeyLaw::Video => &["options"],
            KeyLaw::Music | KeyLaw::MusicAce | KeyLaw::MusicFlash => &[],
        };
        for name in ladder_optionals {
            if let Some(value) = self.dial(name) {
                values.insert(name.to_string(), value);
            }
        }
        (values, missing)
    }

    /// True when the family's stock loader is the split one, so `diffusion` is required.
    fn needs_diffusion(&self) -> bool {
        defaults::builtin_loader(&self.family) == Some("diffusion")
    }

    /// The effective emitted value of one ladder field (`None` when cleared or unsupplied).
    fn dial(&self, name: &str) -> Option<Value> {
        self.fields
            .iter()
            .find(|field| field.field == name && !field.value.is_null())
            .map(|field| field.value.clone())
    }
}

/// The value one sheet knob carries at fill time: a non-null resolved field whose name is
/// a [`defaults::SHEET_EXTRA_NAMES`] key. Sheet knobs never have a floor, so a present
/// value always came from a sheet tier (combo/family/global) — the request tier already ran
/// in the row loop, which is why a row's own key is never reached here.
fn sheet_extra_value(fields: &[ResolvedField], key: &str) -> Option<Value> {
    fields
        .iter()
        .find(|field| field.field == key && !field.value.is_null())
        .map(|field| field.value.clone())
}

/// The compiler's own sentence for a refine block whose VALUES break its law
/// (`jobs.rs:973`); the door quotes it rather than restating the arithmetic.
const REFINE_VALUE_LAW: &str = "Invalid refine: aligned size, denoise in (0, 1], optional listed upscale model, sigmas exactly with the first pass, tiled {tileWidth, tileHeight, overlap} aligned to 8 with overlap below the tile";

/// The keys the defaults sheet may store as KNOBS for an image combo, in injection order.
const IMAGE_SHEET_KNOBS: [&str; 3] = ["refine", "upscaleModel", "latentUpscale"];

/// The knob an image row cannot run without its partner key: `latentUpscale` is the H3
/// still's latent pass and compile demands the unmasked `h3Edit` beside it (`jobs.rs:687`,
/// mirrored by the pairing law below), which only the ROW can supply — content keys stay
/// per-row by ruling, so a stored latent pass rides the rows that ask for its partner and
/// is honestly dropped from the ones that do not.
fn latent_upscale_partner_present(extras: &Map<String, Value>, family: &str) -> bool {
    family == "minimax-h3" && extras.contains_key("h3Edit") && !extras.contains_key("inputMask")
}

/// The compiler's own sentence for a latent pass that is not a family recipe
/// (`jobs_video::validate_latent_upscale`); the door quotes the recipe half of it so a row or a
/// stored block that could only ever die at PREPARE is refused where the writer can still fix it.
const LATENT_RECIPE_LAW: &str = "latentUpscale: the stock compiler owns this key's recipe per family - minimax-h3 runs either {model, regenerate{...}} (Hi-Res Regenerate) or {model, scale, steps, denoise}, ltx-2 runs {model, scale} at exactly 2";

/// The latent pass's RECIPE law, one call to the predicate compile applies at PREPARE
/// (`jobs_video::latent_upscale_settings_valid`). Before this the door checked only "an object
/// with a scale in range", so `{model, scale}` on an H3 still queued, bought the VRAM card and
/// then died with the compiler's own words. The scale-range sentences below stay where they are
/// (they name the narrower fault); this closes the shape hole behind them.
///
/// # Errors
///
/// `bodyInvalid` naming the key and the family's recipe, or `modeUnsupported` for a family that
/// has no latent pass at all.
fn check_latent_pass_shape(family: &str, value: &Value) -> Result<(), ApiError> {
    // A family with no latent pass at all is the pairing wall's business, not this one's: the
    // stock sentence "needs an unmasked MiniMax H3 edit on the minimax-h3 family" (mirrored at
    // `jobs.rs:4315`) is the one the differential truth test holds the door to, so this helper
    // stays silent and lets that stronger wall answer.
    if !matches!(family, "ltx-2" | "minimax-h3") {
        return Ok(());
    }
    if !value.is_object() {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("latentUpscale must be an object".to_owned()));
    }
    if !crate::jobs_video::latent_upscale_settings_valid(value, family) {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(LATENT_RECIPE_LAW.to_owned()));
    }
    Ok(())
}

/// Whether a latent pass is stored in a form the family's compiler accepts. The write gate runs
/// [`sheet_key_refusal`] with this law, so the only way an unfinished block reaches the injection
/// loop is a sheet written by an earlier build; such a value is dropped with its reason named
/// rather than turned into a row that dies after the card is bought.
fn stored_latent_pass_is_legal(family: &str, value: &Value) -> bool {
    matches!(family, "ltx-2" | "minimax-h3")
        && value.is_object()
        && crate::jobs_video::latent_upscale_settings_valid(value, family)
}

/// The sheet's share of the mode and family laws, run at the WRITE (the canvas-law ruling:
/// a stored value becomes the shape of every dial-free row of its scope, so the door
/// validates with the same predicates a row is held to, and refuses by naming the key).
///
/// # Errors
///
/// Names the stored key with the reason an operator can act on.
pub(crate) fn sheet_key_refusal(
    family: &str,
    mode: &str,
    dials: &Dials,
    roots: Option<&[std::path::PathBuf]>,
) -> Result<(), String> {
    let spec = MODE_SPECS
        .iter()
        .find(|spec| spec.mode == mode)
        .ok_or_else(|| format!("mode '{mode}' has no fill-plane law"))?;
    let video_arm = spec.target == ModeTarget::Video;
    for name in defaults::SHEET_EXTRA_NAMES {
        let Some(value) = SHEET_ACCESSORS
            .iter()
            .find(|(key, _)| *key == name)
            .and_then(|(_, get)| get(dials))
        else {
            continue;
        };
        let key_is_video = name == "videoCompression" || (name == "latentUpscale" && video_arm);
        if key_is_video != video_arm {
            return Err(format!(
                "dials.{name} is {}-arm vocabulary; '{family}:{mode}' runs the {}-arm recipe, so the key has no meaning in this combo",
                if key_is_video { "video" } else { "image" },
                if video_arm { "video" } else { "image" }
            ));
        }
        if spec.forbids.contains(&name) {
            return Err(format!(
                "dials.{name} cannot be stored for '{family}:{mode}': mode '{mode}' does not run key '{name}'; it would trip the stock compiler's pairing laws"
            ));
        }
        let shape = if video_arm && name == "latentUpscale" {
            check_video_passthrough_shape(name, family, &value)
        } else if matches!(name, "refine" | "upscaleModel" | "latentUpscale") {
            check_passthrough_shape(name, &value).and_then(|()| {
                if name == "latentUpscale" {
                    check_latent_pass_shape(family, &value)
                } else {
                    Ok(())
                }
            })
        } else {
            Ok(())
        };
        if let Err(problem) = shape {
            return Err(format!(
                "dials.{name} cannot be stored for '{family}:{mode}': {}",
                problem
                    .hint()
                    .unwrap_or("the value breaks the key's own shape law")
            ));
        }
    }
    // The shelf law, last: the mode/shape walls above are cheaper to answer and name a narrower
    // fault, so a block that breaks both keeps the narrower sentence. A stored model name the library
    // does not have is refused HERE, where it is typed, rather than at the first row that pays for it.
    check_stored_model_names(dials, roots)
}

/// Accessors for the sheet knobs, one table for the ladder and for the write gate so the
/// two can never disagree about what a stored block carries.
const SHEET_ACCESSORS: [(&str, defaults::DialAccessor); 5] = [
    ("imageCompression", |d| {
        d.image_compression.map(|value| json!(value))
    }),
    ("videoCompression", |d| {
        d.video_compression.map(|value| json!(value))
    }),
    ("refine", |d| d.refine.clone()),
    ("upscaleModel", |d| {
        d.upscale_model.clone().map(Value::String)
    }),
    ("latentUpscale", |d| d.latent_upscale.clone()),
];

/// The fill dispatcher's verdict (LEG AF2-M24c, manager ruling 2): a mode word with
/// a render arm fills an [`IntentPlan`]; the mode-`refmod` word fills a RefMod
/// EXPORT MAP instead — the closed `jobs_refmod::compile`-shaped request the queue
/// door mints through `spool::Spool::append_refmod_row`, never through
/// [`QueueRow::from_plan`]. Keeping the two outcomes one enum return (not a stringly
/// probe at the door) means the mode table's `target` — not the caller's memory —
/// decides which arm ran, so the queue door can never route a render body into the
/// export helper or vice versa.
#[derive(Debug)]
// Size-difference lint declined on purpose (manager ruling, LEG AF2-M24c): boxing
// the plan variant would chase a ~300-byte stack margin across every render caller
// while this enum is a one-hop routing seam, never a hot collection. The arm is
// chosen by the mode table, not by size pressure.
#[allow(clippy::large_enum_variant)]
pub(crate) enum FillOutcome {
    /// A render-recipe plan (image / video / music arms).
    Plan(IntentPlan),
    /// The validated RefMod export request (the closed seven keys, `media` and
    /// `refmods` built door-side).
    Export(Value),
    /// The validated dial-make request (the closed `DIAL_MAKE_KEYS` grammar the
    /// stock validator holds, owner ruling 2026-12-10 21:55). Same routing law as
    /// [`FillOutcome::Export`]: the mode table's `target` — not the caller's
    /// memory — decides which arm ran.
    DialMake(Value),
}

impl FillOutcome {
    /// The render plan, asserting the mode table's arm was a render arm (test and
    /// door plumbing; the queue branch matches the enum instead).
    pub(crate) fn plan(self) -> IntentPlan {
        match self {
            FillOutcome::Plan(plan) => plan,
            other => panic!("a render arm never returns an export map: {other:?}"),
        }
    }

    /// The export map, asserting the arm was `RefmodExport`.
    pub(crate) fn expect_export(self) -> Value {
        match self {
            FillOutcome::Export(export) => export,
            other => panic!("the export arm never fills a render plan: {other:?}"),
        }
    }

    /// The dial-make request map, asserting the arm was `DialMakeExport`.
    pub(crate) fn expect_dial_make(self) -> Value {
        match self {
            FillOutcome::DialMake(request) => request,
            other => panic!("the dial-make arm never fills anything else: {other:?}"),
        }
    }
}

/// Expands one request into a [`FillOutcome`]: a render arm fills an [`IntentPlan`].
///
/// * `family` / `mode` are validated against the closed vocabularies (`builtin.json` ids,
///   [`defaults::MODES`]) — an unknown word is `bodyInvalid` naming it.
/// * `request_dials` is the ladder's tier-1 block (the request's dial overrides).
/// * `sheet` is the operator defaults sheet; the §6 ladder runs inside this plane, so a
///   caller cannot skip it and hand compile a half-filled intent.
/// * `request_extras` carries the non-dial request keys: the resolver slots
///   (`checkpoint`, `positivePrompt`, `outputPrefix`, `diffusion`), `seed`,
///   `imageCompression` and compile's optional keys.
///
/// The mode table's `target` decides the outcome ([`FillOutcome`], LEG AF2-M24c):
/// a render arm fills a plan; the `refmod` word fills the closed RefMod export
/// map ([`fill_refmod`]) without ever touching the ladder.
///
/// # Errors
///
/// [`ApiError`] using only the closed §11 taxonomy: `bodyInvalid` for vocabulary and
/// shape problems (the offending key named), `modeUnsupported` for a mode with no leg, a
/// family that cannot run the mode, or a key the mode or family refuses.
pub(crate) fn fill(
    family: &str,
    mode: &str,
    request_dials: Option<&Dials>,
    sheet: &DefaultsSheet,
    request_extras: Option<&Map<String, Value>>,
) -> Result<FillOutcome, ApiError> {
    fill_at(
        family,
        mode,
        request_dials,
        sheet,
        request_extras,
        None,
        None,
    )
}

/// [`fill`] with the engine's INPUT root threaded in: the i2i canvas law (the P3
/// door wall) reads the PLACED `inputImage` file's header dims, and only the queue
/// door (which owns the plane state) can name that root. `None` keeps every other
/// law identical and leaves only the input-header read inert — the compile-side
/// mirror (`jobs::check_input_canvas`, fed by the backend's snapshotted input
/// folder) still refuses an oversized placed input before `VAEEncode`.
/// [`fill`] with the engine's INPUT root and the installed plan's BACKEND threaded in: the i2i
/// canvas law (the P3 door wall) reads the PLACED `inputImage` file's header dims, and the
/// `rtxPost` vendor gate answers on the installed plan's GPU vendor — the NGX SDK is NVIDIA-only.
/// Only the queue door owns the plane state, so only it can name either fact. `None` keeps every
/// other law identical: the input-header read goes inert, and for the RTX gate `None` is the
/// honest no-proof posture — the leg refuses rather than spending a card on a vendor claim the
/// plane cannot read.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fill_at(
    family: &str,
    mode: &str,
    request_dials: Option<&Dials>,
    sheet: &DefaultsSheet,
    request_extras: Option<&Map<String, Value>>,
    input_root: Option<&std::path::Path>,
    plan_backend: Option<crate::install::Backend>,
) -> Result<FillOutcome, ApiError> {
    let spec = MODE_SPECS
        .iter()
        .find(|spec| spec.mode == mode)
        .ok_or_else(|| {
            ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "mode '{mode}' is outside the closed vocabulary {}",
                MODES.join("|")
            ))
        })?;
    // E28 (LEG AF2-M24c, manager ruling 5): the RefMod export row has no render
    // family — an OMITTED family is legal (the creation door requires none) and
    // `fill_refmod` owns the H3-only wall, so the generic family-vocabulary check
    // is skipped for this arm (an unknown non-empty family word still meets a
    // `modeUnsupported` naming the export's one family; the queue door's
    // family-required wall is render-only by the same ruling).
    if matches!(spec.target, ModeTarget::RefmodExport) {
        return fill_refmod(family, request_extras).map(FillOutcome::Export);
    }
    // OWNER RULING 2026-12-10 21:55: the same skip for the dial-creation row —
    // its family law lives in `fill_dialmake` (H3-only, one home), so the
    // generic family-vocabulary check is skipped for this arm too (an unknown
    // non-empty family word still meets a `modeUnsupported` naming the row's
    // one family).
    if matches!(spec.target, ModeTarget::DialMakeExport) {
        return fill_dialmake(family, request_extras).map(FillOutcome::DialMake);
    }
    if !defaults::is_known_family(family) {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "family '{family}' is not a builtin.json family id; GET /v1/families lists them"
        )));
    }
    match spec.target {
        ModeTarget::Image => check_family_supports(family, spec)?,
        ModeTarget::Video => {
            check_video_family(family, spec)?;
            return fill_video(spec, family, request_dials, sheet, request_extras)
                .map(FillOutcome::Plan);
        }
        ModeTarget::Music => {
            check_music_family(family, spec)?;
            return fill_music(spec, family, request_dials, sheet, request_extras)
                .map(FillOutcome::Plan);
        }
        ModeTarget::RefmodExport => {
            // Unreachable: the arm returned above, before the family-vocabulary
            // check it must skip (an omitted family is legal there).
            unreachable!("the RefmodExport target arms before the render ladder")
        }
        ModeTarget::DialMakeExport => {
            // Unreachable: the arm returned above, by the same law.
            unreachable!("the DialMakeExport target arms before the render ladder")
        }
        ModeTarget::Deferred { leg } => {
            let mut hint = format!("mode '{mode}' has no leg in this build; planned: {leg}");
            if !spec.pipelines.is_empty() {
                hint.push_str(&format!(
                    " (stock pipeline words: {})",
                    spec.pipelines.join("|")
                ));
            }
            return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(hint));
        }
    }

    let mut fields = defaults::resolve(Some(family), Some(mode), request_dials, sheet);
    let mut dropped: Vec<DroppedField> = Vec::new();

    // Mode floors first: they sit under the request tier but over the compile law, which
    // needs a `denoise` value whenever an `inputImage` is present.
    for (field, value) in spec.floors {
        if dial_value(&fields, field).is_none() {
            set_dial(&mut fields, field, json!(value), Tier::Floor.word());
        }
    }

    let mut extras = Map::new();
    let mut slots = Slots::default();
    let mut seed_request: Option<&Value> = None;
    let refusals = family_key_refusals(family);

    for (key, value) in request_extras.into_iter().flatten() {
        if DIAL_NAMES.contains(&key.as_str()) {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "'{key}' is a dial; send it in the dials block, not beside it"
            )));
        }
        if key == "family" {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                "the family is the request's family field; the fill plane writes the intent's family key",
            ));
        }
        if let Some(reason) = refusals
            .iter()
            .find(|refusal| refusal.0 == key.as_str())
            .map(|refusal| refusal.1)
        {
            return Err(ApiError::new(ErrorKind::ModeUnsupported)
                .with_hint(format!("family '{family}' key '{key}': {reason}")));
        }
        if spec.forbids.contains(&key.as_str()) {
            return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
                "mode '{mode}' does not run key '{key}'; it would trip the stock compiler's pairing laws"
            )));
        }
        if SLOT_KEYS.contains(&key.as_str()) {
            read_slot(key, value, &mut slots)?;
            continue;
        }
        if CONTROL_KEYS.contains(&key.as_str()) {
            match key.as_str() {
                "seed" => seed_request = Some(value),
                "imageCompression" => {
                    let compression = value.as_u64().ok_or_else(|| {
                        ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("imageCompression must be an integer 0..=100")
                    })?;
                    if compression > 100 {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("imageCompression must be an integer 0..=100"));
                    }
                    set_dial(
                        &mut fields,
                        "imageCompression",
                        json!(compression),
                        Tier::Request.word(),
                    );
                }
                other => unreachable!("CONTROL_KEYS holds only seed and imageCompression: {other}"),
            }
            continue;
        }
        if key == "dials" {
            // LEG: the H3 Dial Rack on the STILL arm. The wire word is overloaded by
            // JSON shape — the queue door (`routes.rs`) lifts the ladder OBJECT as the
            // tier before the fill plane, so only the ARRAY (rack rows) reaches here.
            // The walls mirror the video arm's `check_video_passthrough_shape("dials")`
            // from the same constant homes; the arm-ENGAGEMENT pairing (`h3Edit.ref2img`
            // must be true) rides `check_pairing_laws`, which reads the whole row.
            check_still_dial_rack(family, value)?;
            extras.insert(key.clone(), value.clone());
            continue;
        }
        if !PASSTHROUGH_KEYS.contains(&key.as_str()) {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "'{key}' is not an intent key this plane accepts; the closed set is the stock compiler's optional keys, the slots {SLOT_KEYS:?} and the control keys {CONTROL_KEYS:?}"
            )));
        }
        check_passthrough_shape(key, value)?;
        if key == "latentUpscale" {
            check_latent_pass_shape(family, value)?;
        }
        extras.insert(key.clone(), value.clone());
    }

    // The sheet knobs an operator reuses every job (owner ruling 2026-12-06): the refine
    // pass, the `upscale` leg's model and the H3 latent pass may be STORED on the defaults
    // sheet, so enabling an post-leg is one write instead of a stamp on every row. A row's
    // own key always wins (the request tier ran in the loop above), `null` on the sheet
    // means the key is absent, and a stored key this mode or family cannot run is DROPPED
    // with a named reason rather than poisoning a row the engine could otherwise serve —
    // the sheet outlives the row that made it. Shape is the door's own predicate, so a
    // stored block is held to exactly the law a row's block answers.
    let mut resize_from_sheet = false;
    for key in IMAGE_SHEET_KNOBS {
        if extras.contains_key(key) {
            continue;
        }
        let Some(value) = sheet_extra_value(&fields, key) else {
            continue;
        };
        if spec.forbids.contains(&key) {
            dropped.push(DroppedField {
                field: key,
                reason: "the defaults sheet stores this key for the scope, but the mode does not run it",
            });
            continue;
        }
        if key == "latentUpscale" && !latent_upscale_partner_present(&extras, family) {
            dropped.push(DroppedField {
                field: key,
                reason: "the sheet stores the H3 latent pass, but this row carries no h3Edit to pair it with (the stock compiler demands an unmasked minimax-h3 edit)",
            });
            continue;
        }
        if key == "latentUpscale" && !stored_latent_pass_is_legal(family, &value) {
            dropped.push(DroppedField {
                field: key,
                reason: "the stored latent pass is not a recipe this family's compiler admits (minimax-h3 runs {model, regenerate{...}} or {model, scale, steps, denoise}); it was stored before the door learned to check it at the write",
            });
            continue;
        }
        check_passthrough_shape(key, &value)?;
        resize_from_sheet |= key == "upscaleModel";
        extras.insert(key.to_owned(), value);
    }
    // PR13 stage 2 leg A red-team — the invoke arm's tiled wall, the temporal wall's sibling,
    // and BEFORE it on purpose: style:"invoke" regional masking is FULL-FRAME (the ported
    // mechanism masks the image token grid as one picture), while refine.tiled slices the frame
    // into overlapping latent tiles — every tile forward would receive the full-image mask
    // resized into tile-local tokens, whole-layout corruption. The wall fires before the temporal
    // one so an invoke row that carries tiled refine gets the MECHANISM-specific sentence: today
    // anima (the leg-A invoke family) IS temporal-latent, and the temporal wall would otherwise
    // answer first with the family fact — true, but not the law this row's own style choice
    // violated. The row refuses HERE, before the cycle buys a card.
    if extras.get("regions").is_some_and(|rows| {
        rows.as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.get("style").and_then(Value::as_str) == Some("invoke"))
        })
    }) && extras
        .get("refine")
        .is_some_and(|block| block.get("tiled").is_some())
    {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(
            "Invalid regions: style \"invoke\" regional masking is full-frame - refine.tiled slices the frame into tiles and the regional mask cannot follow them; drop refine.tiled (the refine pass runs untiled) or use style \"stock\"".to_owned(),
        ));
    }
    // A temporal-latent image recipe has no tiled refine: the stock compiler refuses it at PREPARE
    // (`jobs.rs:1224`), which is after the cycle has already bought the VRAM card. The recipe is
    // what the row's own `family` / `diffusion` resolve to, so the door asks the compiler's OWN
    // chain (`jobs::image_recipe_of`) the moment both sides are known, and answers with the
    // compiler's sentence. A `refine` stored on the defaults sheet is therefore caught by the first
    // row that resolves to such a recipe - with the fix named - instead of poisoning every row of
    // that scope (owner ruling 2026-12-06: check it at the queue, before generate).
    if extras
        .get("refine")
        .is_some_and(|block| block.get("tiled").is_some())
        && crate::jobs::image_recipe_of(Some(family), extras.get("diffusion")).temporal_latent
    {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(
            "Invalid refine.tiled: tiled diffusion does not support temporal latent families - this row resolves to a temporal-latent image recipe; drop refine.tiled (the refine pass runs untiled) or pick a family whose image recipe is not temporal".to_owned(),
        ));
    }
    // compile demands `inputResize` beside `upscaleModel`, and its dimensions plus padding
    // must equal the intent's canvas (`jobs.rs:1141-1172`). The door owns the canvas, so a
    // model that came from the SHEET gets the only value the law admits: the resolved canvas
    // itself, unpadded, crop disabled. A row that named its own model still answers its own
    // missing resize, exactly as before this leg.
    if resize_from_sheet && !extras.contains_key("inputResize") {
        if let (Some(width), Some(height)) =
            (dial_value(&fields, "width"), dial_value(&fields, "height"))
        {
            extras.insert(
                "inputResize".to_owned(),
                json!({ "width": width, "height": height, "crop": "disabled" }),
            );
        }
    }

    // The receipt must say what the ROW will actually do. These three keys are compiler intent keys as
    // well as sheet knobs, and the ladder only carries the DIAL side, so the seat's ladder entry can
    // disagree with the row: a row that supplied its own `upscaleModel` / `refine` / `latentUpscale` at
    // intent level used to echo `none null` (measured live on 0.3.97), and with a value stored on the
    // sheet for the same combo it echoed the SHEET's value while the row ran its own (measured live on
    // the build that first fixed the first case - the worse lie). So the rule is the row's own value:
    // keep the tier word only when that tier's value IS what the row will run; otherwise echo the row's
    // value under the request tier's word. A default that actually rides in keeps `combo`, which is how
    // the operator sees a stored knob at work.
    for key in IMAGE_SHEET_KNOBS {
        let Some(value) = extras.get(key) else {
            continue;
        };
        let carried = fields
            .iter()
            .find(|field| field.field == key)
            .is_some_and(|field| field.source != Tier::Unsupplied.word() && field.value == *value);
        if !carried {
            set_dial(&mut fields, key, value.clone(), Tier::Request.word());
        }
    }

    // THE RECEIPT ECHO FOR MASKS (PR12 F1, design §2): `inputMask` is content — it has
    // no ladder entry (it is not a dial, and it never becomes a sheet knob: masks are
    // not defaultable), so the envelope's `extras` could only ever NAME the key. The
    // row's own value rides the fields array under the request tier's word instead —
    // the same law the sheet knobs carry above: for a slot-form row this is the
    // RESOLVED placement (the queue door resolved it before fill ran), for a
    // placement-form row the placement as given. The echo reads the ROW's extras —
    // never the mode word, never a sheet — and a row without the key carries no
    // entry (nothing is invented). The key law closes the carriers at the door: the
    // image modes other than `inpaint` forbid the key and the video/music passthrough
    // sets do not hold it, so only inpaint rows can reach this echo — by grammar,
    // not by a mode gate here.
    if let Some(value) = extras.get("inputMask") {
        fields.push(ResolvedField {
            field: "inputMask",
            source: Tier::Request.word(),
            value: value.clone(),
        });
    }

    // THE RECEIPT ECHO FOR REGIONS (PR13 stage 1): `regions` is content too — per-region
    // prompts and mask/area locators have no ladder entry and are never a sheet knob
    // (regions are not defaultable), so the envelope's `extras` could only ever NAME the
    // key. The row's own value rides the fields array under the request tier's word,
    // exactly as `inputMask` does; a row without the key carries no entry (nothing is
    // invented). Which modes may carry it is the mode table's law (the inpaint row
    // ADMITS the key; the video/music arms' passthrough sets do not hold it).
    if let Some(value) = extras.get("regions") {
        fields.push(ResolvedField {
            field: "regions",
            source: Tier::Request.word(),
            value: value.clone(),
        });
    }

    // The Director still arm (`h3Edit.ref2img: true`) has no strength dial to honour: its scheduler is
    // built at denoise 1 (`jobs_video::h3_schedule`), so the door WRITES the value the graph will use and
    // names the law that wrote it — for the whole ARM, whether or not the row carries RefMod rows.
    // Refusing a row the engine can serve would be the worse answer, and promising a strength the graph
    // ignores would be the worst one: the preview says `pinned`.
    if crate::jobs::h3_ref2img_engaged(extras.get("h3Edit")) {
        set_dial(&mut fields, "denoise", json!(1.0), Tier::Pinned.word());
    }

    // Dials the mode or family law cannot emit: cleared to `none` and recorded, never
    // silently carried into an intent compile would refuse.
    for (field, reason) in mode_dial_drops(spec, &refusals) {
        if dial_value(&fields, field).is_some() {
            set_dial(&mut fields, field, Value::Null, Tier::Unsupplied.word());
            dropped.push(DroppedField { field, reason });
        }
    }

    // Mode requirements: a mode cannot run without these keys, so the door refuses and
    // names the one missing (P7: verify at the door, never surprise compile later).
    for key in spec.requires {
        let present = if *key == "denoise" {
            dial_value(&fields, "denoise").is_some()
        } else {
            extras.contains_key(*key)
        };
        if !present {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "mode '{}' cannot run without '{key}'; supply it in the request (denoise may come from the defaults sheet)",
                spec.mode
            )));
        }
    }

    // §12.1 dials/prereqs, BOTH generation arms: a torch.compile path is Triton-gated
    // stock-side (`recipe_prerequisites:518` builds `allowlist.compile` from the graph's
    // `TorchCompileModel` nodes; the prepare stage refuses a backend the owned
    // environment does not admit, jobs.rs:1820), and this staged door cannot read the
    // owned environment's Triton fact — so it answers by the cause, never later on the
    // card. LEG M14a: the gate used to exist in `fill_video` only.
    check_triton_gated_compile(spec, &fields)?;

    let (seed, seed_mode, seed_mode_source, seed_value_source) =
        resolve_seed(&fields, seed_request)?;

    let plan = IntentPlan {
        family: family.to_owned(),
        mode: spec.mode,
        fields,
        seed,
        seed_mode,
        seed_mode_source,
        seed_value_source,
        extras,
        slots,
        dropped,
        recipe_id: IMAGE_RECIPE_ID,
        recipe_version: IMAGE_RECIPE_VERSION,
        key_law: KeyLaw::Image,
    };
    check_image_canvas(&plan)?;
    check_exact_size(&plan.fields, &plan.extras)?;
    check_pairing_laws(&plan, input_root)?;
    // PR13 stage 2 leg B — the invoke-style wall at the door, widened (the compile mirror is
    // `jobs::compile`'s own check): style:"invoke" regions compile to the DaSiWa pack's
    // per-family invoke node (anima -> DaSiWaRegionalAnimaPrompting, krea-2 ->
    // DaSiWaRegionalKrea2Prompting, sdxl -> DaSiWaRegionalSdxlPrompting), each porting
    // InvokeAI's boolean cross-attention mask onto its own DiT. The three ported families
    // are admitted; every other family refuses. The mechanism is family-specific, so the
    // wall keys off the row's OWN family id (the explicit `family` or the `diffusion.family`
    // seat — the same chain `image_recipe_of` reads first); the clipType fallback cannot
    // prove a family (`stable_diffusion` is shared), so an unnamed family refuses too. The
    // row refuses HERE, before the cycle buys a card.
    if plan.extras.contains_key("regions")
        && plan.extras["regions"].as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.get("style").and_then(Value::as_str) == Some("invoke"))
        })
    {
        let named = plan.family.as_str().to_owned();
        if !matches!(named.as_str(), "anima" | "krea-2" | "sdxl") {
            return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
                "Invalid regions: style \"invoke\" is admitted on the anima, krea-2 and sdxl families only (each family compiles to its own ported InvokeAI cross-attention node); this row names {named}"
            )));
        }
        // PR13 stage 2 leg A red-team — the invoke arm's aspect wall: the ported token grid is
        // derived from the mask's aspect, and the refine clone rebuilds the mask at the refine
        // canvas's OWN token count — a refine whose width/height aspect differs from the row
        // canvas can pick the TRANSPOSED factor pair and misalign every region silently. The
        // wall reads ROW FACTS ONLY (the merged dials' canvas, the refine block): the mask's own
        // aspect wall is client-side (the companion script's geometry wall refuses a wrong-aspect
        // mask before the row queues — the door cannot stat mask bytes cheaply: the mask ledger
        // stores placements, byte counts and hashes, never pixel resolutions), and the node's
        // aspect fallback stays documented best-effort for standalone use. Same aspect = the
        // fallback's pair class holds; a different aspect = refuse.
        if let Some(refine) = plan.extras.get("refine") {
            let canvas = (
                plan.dial("width").and_then(|value| value.as_u64()),
                plan.dial("height").and_then(|value| value.as_u64()),
            );
            let shaped = (
                refine.get("width").and_then(Value::as_u64),
                refine.get("height").and_then(Value::as_u64),
            );
            if let ((Some(cw), Some(ch)), (Some(rw), Some(rh))) = (canvas, shaped) {
                if rw * ch != cw * rh {
                    return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
                        "Invalid regions: style \"invoke\" derives the token grid from the mask's aspect - a refine whose aspect differs from the row canvas misaligns every region silently; this row's canvas is {cw}x{ch} and its refine names {rw}x{rh}; use a refine that keeps the canvas aspect or use style \"stock\""
                    )));
                }
            }
        }
    }
    // The NVIDIA vendor wall for `rtxPost`: the stage drives the NVIDIA NGX SDK, and the node
    // pack registers `DaSiWa_RTX_UpscalerRefiner` even where nvvfx is absent, so the installed
    // plan's backend is the only reliable vendor truth at admission. The Workbench path gates
    // `videoPost` the same way (`jobs_workbench.rs` → `validate_rtx_hardware`); this is the still
    // arm's half of that same predicate, answered at the door so the row refuses before a card
    // is spent, and an unreadable plan is no proof — it refuses too.
    if plan.extras.contains_key("rtxPost") {
        crate::jobs_video_post::validate_rtx_hardware_still(plan_backend.as_ref())
            .map_err(|problem| ApiError::new(ErrorKind::BodyInvalid).with_hint(problem))?;
    }
    Ok(FillOutcome::Plan(plan))
}

/// The seed law shared by both recipe arms: the `seedMode` tier word must be in the
/// closed vocabulary, a `fixed` mode demands a request-side seed, and `random`
/// draws one in the stock domain. Answers the seed value, the mode word, and the
/// tier words that supplied the mode and the value.
fn resolve_seed(
    fields: &[ResolvedField],
    seed_request: Option<&Value>,
) -> Result<(Value, String, &'static str, &'static str), ApiError> {
    let seed_mode = dial_value(fields, "seedMode")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| Tier::Floor.word().to_owned());
    if !matches!(seed_mode.as_str(), "random" | "fixed") {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "seedMode '{seed_mode}' is outside the closed vocabulary random|fixed"
        )));
    }
    let seed_mode_source = dial_source(fields, "seedMode");
    let (seed, seed_value_source) = match seed_request {
        Some(value) => {
            let seed = value
                .as_u64()
                .filter(|seed| *seed <= MAX_SEED)
                .ok_or_else(|| {
                    ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                        "seed must be an integer 0..={MAX_SEED} (the stock compiler's JSON-safe range)"
                    ))
                })?;
            (json!(seed), Tier::Request.word())
        }
        None if seed_mode == "fixed" => {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                "seedMode is fixed but no seed was supplied; send \"seed\" in the request or set seedMode random",
            ));
        }
        None => (json!(draw_seed()), Tier::Floor.word()),
    };
    Ok((seed, seed_mode, seed_mode_source, seed_value_source))
}

/// A family-key refusal: the key and the stock-side reason carried in the hint.
struct FamilyRefusal(&'static str, &'static str);

/// The keys this family refuses, as (key, reason) pairs.
fn family_key_refusals(family: &str) -> Vec<FamilyRefusal> {
    FAMILY_KEY_REFUSALS
        .iter()
        .filter(|(declared, _, _)| *declared == family)
        .flat_map(|(_, keys, reason)| keys.iter().map(move |key| FamilyRefusal(key, reason)))
        .collect()
}

/// Ladder dials a mode or family law removes from the emitted intent, as (field, reason).
fn mode_dial_drops(
    spec: &ModeSpec,
    refusals: &[FamilyRefusal],
) -> Vec<(&'static str, &'static str)> {
    let mut drops: Vec<(&'static str, &'static str)> = Vec::new();
    // compile demands `inputImage` and `denoise` together: a mode that forbids the input
    // image can never carry the dial, whatever tier supplied it.
    if spec.forbids.contains(&"inputImage") {
        drops.push((
            "denoise",
            "the mode has no inputImage, and the stock compiler pairs denoise with inputImage",
        ));
    }
    drops.extend(
        refusals
            .iter()
            .filter(|refusal| DIAL_NAMES.contains(&refusal.0))
            .map(|refusal| (refusal.0, refusal.1)),
    );
    drops
}

/// The modes this build can actually run for `family` — the same law the door enforces in
/// [`check_family_supports`], read as data for `GET /v1/families` (API-DESIGN §12 resolved-5:
/// the closed mode vocabulary is served per family, no alias layer). Deferred modes
/// (no leg built) are excluded: a family's list answers what `POST /v1/queue` accepts now.
pub(crate) fn runnable_modes(family: &str) -> Vec<&'static str> {
    if !defaults::is_known_family(family) {
        return Vec::new();
    }
    let declared = defaults::builtin_pipelines(family);
    let video_family = crate::jobs_video::FAMILIES.contains(&family);
    MODE_SPECS
        .iter()
        .filter(|spec| match spec.target {
            ModeTarget::Image => {
                !crate::model_families::video_only(family) && pipeline_gate(spec, declared)
            }
            ModeTarget::Video => video_family && pipeline_gate(spec, declared),
            // LEG M14b opened the ACE-Step half of the music arm: a family is
            // served when it passes the t2m gate AND has a compile arm — the YuE2
            // row or a `music`-profile row. The surface still cannot promise a mode
            // the queue door would refuse.
            ModeTarget::Music => {
                pipeline_gate(spec, declared)
                    && (family == MUSIC_YUE2_FAMILY || is_ace_music_family(family))
            }
            // E28 (LEG AF2-M24c): the RefMod export row is runnable exactly for
            // its one family — the same H3-only law `fill_refmod` enforces, read
            // as data here so `GET /v1/families` never promises a mode the queue
            // door would refuse (and never omits one it accepts).
            ModeTarget::RefmodExport => family == REFMOD_FAMILY,
            // OWNER RULING 2026-12-10 21:55: the dial-creation row is runnable
            // exactly for its one family — the same H3-only law `fill_dialmake`
            // enforces, read as data here so `GET /v1/families` never promises a
            // mode the queue door would refuse.
            ModeTarget::DialMakeExport => family == DIALMAKE_FAMILY,
            ModeTarget::Deferred { .. } => false,
        })
        .map(|spec| spec.mode)
        .collect()
}

/// The mode's pipeline-word gate over the family's declared pipelines.
fn pipeline_gate(spec: &ModeSpec, declared: &[String]) -> bool {
    spec.pipelines.is_empty()
        || spec
            .pipelines
            .iter()
            .any(|word| declared.iter().any(|have| have == word))
}

/// The family-side gates for an image mode: video-only families fail closed, families that
/// declare none of the mode's pipeline words cannot run it.
fn check_family_supports(family: &str, spec: &ModeSpec) -> Result<(), ApiError> {
    if crate::model_families::video_only(family) {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "family '{family}' declares no image pipeline ({}); it exists only as a video recipe",
            defaults::builtin_pipelines(family).join("|")
        )));
    }
    if spec.pipelines.is_empty() {
        return Ok(());
    }
    let declared = defaults::builtin_pipelines(family);
    if !spec
        .pipelines
        .iter()
        .any(|word| declared.iter().any(|have| have == word))
    {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "family '{family}' declares pipelines [{}]; mode '{}' needs one of {}",
            declared.join(","),
            spec.mode,
            spec.pipelines.join("|")
        )));
    }
    Ok(())
}

/// The family-side gates for a video-mode arm (`ref2va` / `video`, LEG M9c): the
/// family must be one of the four video-recipe families and must declare one of the
/// mode's pipeline words. Families outside the video plugin answer `modeUnsupported`
/// naming the closed four.
fn check_video_family(family: &str, spec: &ModeSpec) -> Result<(), ApiError> {
    if !crate::jobs_video::FAMILIES.contains(&family) {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "mode '{}' compiles through the video recipe (recipeId '{VIDEO_RECIPE_ID}'); its families are {}, '{family}' is not one",
            spec.mode,
            crate::jobs_video::FAMILIES.join("|")
        )));
    }
    let declared = defaults::builtin_pipelines(family);
    if !pipeline_gate(spec, declared) {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "family '{family}' declares pipelines [{}]; mode '{}' needs one of {}",
            declared.join(","),
            spec.mode,
            spec.pipelines.join("|")
        )));
    }
    Ok(())
}

/// The E16 reference arrays a video-mode request carries (folded canonical arrays,
/// already path-placed by the door's uploads seam).
#[derive(Default)]
struct ReferenceArrays {
    images: Vec<String>,
    videos: Vec<RefEntry>,
    audio: Vec<RefEntry>,
}

/// One reference-lane entry as the video door reads it: a placement name, optionally
/// decorated with the stock `h3.media` trim pair (`trimStart`/`trimEnd`, seconds,
/// finite `0..=3600`, `trimStart < trimEnd` — the `validate_h3_media` law mirrored at
/// the door; the 2–15 s clip-duration wall deliberately stays stock-side at prepare,
/// where it counts the TRIMMED span). Plain reference strings ride the same lane
/// undecorated; the music and refmod arms keep `read_reference_array` (string-only).
#[derive(Clone)]
pub(crate) struct RefEntry {
    file: String,
    trim_start: Option<f64>,
    trim_end: Option<f64>,
}

/// A plain (undecorated) reference entry — the shape the string-only lanes and
/// the refmod door hand to [`lane_media_items`].
pub(crate) fn plain_entry(file: String) -> RefEntry {
    RefEntry {
        file,
        trim_start: None,
        trim_end: None,
    }
}

/// The stock compiler's private `grid(family)` law mirrored as data: canvas
/// multiple, frame step, frame offset — EmptyLTXVLatentVideo /32 and 8k+1, Wan /16
/// and 4k+1, H3 /32 and 17k+5. The door mirrors the table rather than widening the
/// stock fn (no stock edits); a law-named test pins the three rows.
static VIDEO_GRIDS: [(&str, u64, u64, u64); 3] =
    [("ltx-2", 32, 8, 1), ("wan", 16, 4, 1), ("h3", 32, 17, 5)];

fn video_grid(family: &str) -> (u64, u64, u64) {
    let word = if crate::jobs_video::is_h3(family) {
        "h3"
    } else {
        family
    };
    VIDEO_GRIDS
        .iter()
        .find(|(name, ..)| *name == word)
        .map_or((32, 8, 1), |(_, multiple, step, offset)| {
            (*multiple, *step, *offset)
        })
}

/// One `video` block number from the bundled family plugin (`fps`, `seconds`): the
/// honest completion floor for `frameRate` and `frames`, same plugin the ladder's
/// stock tier reads.
fn builtin_video_number(family: &str, key: &str) -> Option<f64> {
    defaults::builtin_view()
        .as_array()?
        .iter()
        .find(|entry| entry["id"] == family)?
        .get("video")?
        .get(key)?
        .as_f64()
}

/// Expands a `ref2va` or `video` request into a video-recipe plan: the §6 ladder
/// over the family, the E16 reference arrays built into the stock media/reference
/// shapes, the family block, and the door-side gates the stock compiler would
/// otherwise discover later (canvas grid, steps and step choices, sampler identity,
/// file grammars, the Triton prereq).
/// §12.1 dials/prereqs for every arm. A `torch.compile` path is Triton-gated stock-side:
/// `recipe_prerequisites:518` builds `allowlist.compile` from the compiled graph's
/// `TorchCompileModel` nodes, and the prepare stage refuses a backend the owned
/// environment does not admit (`jobs.rs:1820` reads that allowlist). This staged door
/// cannot read the owned environment's Triton fact, so it answers honestly by the cause
/// BEFORE the intent reaches the card. `options` is a ladder dial, so the gate reads the
/// RESOLVED field: whichever tier supplied `compile` — request dials, sheet combo,
/// family or global — the answer is the same.
///
/// LEG M14a hoisted this out of `fill_video`, which was the only arm enforcing it: an
/// image intent carrying `options.compile` passed the door and met the allowlist wall at
/// prepare — the invisible-refusal class LEG M11 exists to close. Pinned by
/// `intent_truth::the_options_bag_rides_its_tier_to_the_stock_option_nodes_with_stock_value_classes`
/// and `fill_plane::tests::triton_gated_compile_option_answers_the_prereq_cause`.
fn check_triton_gated_compile(spec: &ModeSpec, fields: &[ResolvedField]) -> Result<(), ApiError> {
    if dial_value(fields, "options").is_some_and(|options| options.get("compile").is_some()) {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "mode '{}': options.compile is a torch.compile path gated by the owned environment's Triton prerequisite (stock recipe_prerequisites / allowlist.triton); this door cannot prove Triton, so it refuses by the cause; drop options.compile to queue the recipe",
            spec.mode
        )));
    }
    Ok(())
}

fn fill_video(
    spec: &ModeSpec,
    family: &str,
    request_dials: Option<&Dials>,
    sheet: &DefaultsSheet,
    request_extras: Option<&Map<String, Value>>,
) -> Result<IntentPlan, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let ref2va = spec.mode == "ref2va";
    let mut fields = defaults::resolve(Some(family), Some(spec.mode), request_dials, sheet);
    let mut extras = Map::new();
    let mut slots = Slots::default();
    let mut seed_request: Option<&Value> = None;
    let mut references = ReferenceArrays::default();
    let mut request_block: Option<Map<String, Value>> = None;
    let mut request_refmods: Option<Value> = None;
    let mut dropped: Vec<DroppedField> = Vec::new();
    let block_key = crate::jobs_video::block(family);

    for (key, value) in request_extras.into_iter().flatten() {
        if DIAL_NAMES.contains(&key.as_str()) {
            return Err(invalid(format!(
                "'{key}' is a dial; send it in the dials block, not beside it"
            )));
        }
        if key == "family" {
            return Err(invalid(
                "the family is the request's family field; the fill plane writes the intent's family key"
                    .to_owned(),
            ));
        }
        match key.as_str() {
            "checkpoint" | "positivePrompt" | "outputPrefix" | "diffusion" => {
                read_slot(key, value, &mut slots)?;
            }
            "seed" => seed_request = Some(value),
            "images" => references.images = read_reference_array(key, value)?,
            "videos" => references.videos = read_reference_entries(key, value)?,
            "audio" => references.audio = read_reference_entries(key, value)?,
            "refmods" => request_refmods = Some(value.clone()),
            "frames" => push_integer_field(&mut fields, "frames", value, Tier::Request.word())?,
            "frameRate" => {
                push_number_field(&mut fields, "frameRate", value, Tier::Request.word())?;
            }
            other if other == block_key => {
                request_block = Some(value.as_object().cloned().ok_or_else(|| {
                    invalid(format!(
                        "'{block_key}' must be an object: the {family} recipe block"
                    ))
                })?);
            }
            other if ["ltx", "wan", "h3"].contains(&other) => {
                return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
                    "'{other}' is another family's recipe block; family '{family}' carries '{block_key}'"
                )));
            }
            other if VIDEO_PASSTHROUGH_KEYS.contains(&other) => {
                check_video_passthrough_shape(other, family, value)?;
                extras.insert(key.clone(), value.clone());
            }
            other => {
                return Err(invalid(format!(
                    "'{other}' is not an intent key the '{}' door accepts; the closed set is the video recipe's optional keys {}, the slots {SLOT_KEYS:?}, the control keys seed/frames/frameRate, the reference arrays images/videos/audio, the 'refmods' bag and the '{block_key}' block",
                    spec.mode,
                    VIDEO_PASSTHROUGH_KEYS.join(", ")
                )));
            }
        }
    }

    // D14 (named refusal), WIDENED to every family/mode the probe resolved to the
    // silent-drop class (PRF2-B W2): the `videos`/`audio` lanes are consumed ONLY by the
    // ref2va arm on the MiniMax H3 families - the stock compiler builds them into the
    // REF2VA media bag (`build_media`), and nothing else in this arm reads them. Every
    // other H3 video mode (`video`/`t2v`/`i2v`/`v2v`, the arm's own vocabulary) reads
    // only `images` into `h3.references`; the ltx-2/wan recipes consume NO reference lane
    // at all (their inputs ride firstFrame/lastFrame/sourceVideo and the family block —
    // the compiler's ltx/wan arms never read the arrays, including ltx-2's ref2va row,
    // whose block has no media leg). A row carrying the lanes where no recipe reads them
    // would have them SILENTLY DROPPED, so it refuses by name instead: use the arm that
    // reads the lane, or remove the lane. `minimax-h3-hyperflow` ref2va rides the gate
    // through to `build_media`, which carries its own image-only refusal. The mode kind
    // follows the lane-law neighbours (the `refmods`-on-plain-video refusal and the
    // HyperFlow lane refusal).
    if (!references.videos.is_empty() || !references.audio.is_empty())
        && !(crate::jobs_video::is_h3(family) && ref2va)
    {
        let lanes: Vec<&str> = [
            (!references.videos.is_empty()).then_some("videos"),
            (!references.audio.is_empty()).then_some("audio"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let word = if lanes.len() == 1 { "lane" } else { "lanes" };
        let verb = if lanes.len() == 1 {
            "belongs"
        } else {
            "belong"
        };
        if crate::jobs_video::is_h3(family) {
            return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
                "the '{}' {word} {verb} to mode ref2va only on the MiniMax H3 families (stock: the REF2VA media bag is their only reader); mode '{}' drops them - use mode ref2va or remove the {word}",
                lanes.join("', '"),
                spec.mode
            )));
        }
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "the '{}' {word} dropped by this recipe: the stock video compiler reads them only into the MiniMax H3 families' REF2VA media bag, and family '{family}' mode '{}' consumes neither lane - remove the {word} or run the row on a MiniMax H3 family in mode ref2va",
            lanes.join("', '"),
            spec.mode
        )));
    }

    // The film arm's sheet knobs (one ruling, both arms): `latentUpscale` enables the latent
    // pass, `videoCompression` writes the encode quality. A row's own key won in the loop
    // above; a stored key the family cannot run is dropped with the reason rather than
    // refusing a render the engine serves.
    if !extras.contains_key("latentUpscale") {
        if let Some(value) = sheet_extra_value(&fields, "latentUpscale") {
            match check_video_passthrough_shape("latentUpscale", family, &value) {
                Ok(()) => {
                    extras.insert("latentUpscale".to_owned(), value);
                }
                Err(_) => dropped.push(DroppedField {
                    field: "latentUpscale",
                    reason: "the defaults sheet stores the latent pass, but this family's law refuses the stored block; the same key on the row answers the family's own sentence",
                }),
            }
        }
    }
    if !extras.contains_key("output") {
        if let Some(quality) = sheet_extra_value(&fields, "videoCompression") {
            // The stock combine block is all-keys-or-absent, so the door writes the
            // complete default block (`jobs_video::output_defaults`, the same home
            // `effective_output` fills) with the operator's quality in it — never a partial
            // block, which stock refuses.
            let mut block = crate::jobs_video::output_defaults();
            block["quality"] = quality;
            extras.insert("output".to_owned(), block);
        }
    }

    // §12.1 dials/prereqs: one home for every arm (LEG M14a hoisted the gate out of
    // this arm, where it was the only copy).
    check_triton_gated_compile(spec, &fields)?;

    // Required-field completion the ladder cannot supply: `frameRate` and `frames`
    // floor from the bundled plugin's `video` block (fps, seconds), rounded up to
    // the family's latent grid — the plugin is the same stock tier the ladder reads.
    if dial_value(&fields, "frameRate").is_none() {
        if let Some(fps) = builtin_video_number(family, "fps") {
            fields.push(ResolvedField {
                field: "frameRate",
                source: Tier::Stock.word(),
                value: json!(fps),
            });
        }
    }
    if dial_value(&fields, "frames").is_none() {
        if let (Some(fps), Some(seconds)) = (
            builtin_video_number(family, "fps"),
            builtin_video_number(family, "seconds"),
        ) {
            let (_, step, offset) = video_grid(family);
            let target = (fps * seconds) as u64;
            let frames = target.saturating_sub(offset).div_ceil(step) * step + offset;
            fields.push(ResolvedField {
                field: "frames",
                source: Tier::Stock.word(),
                value: json!(frames),
            });
        }
    }
    check_video_ranges(family, &fields)?;
    check_exact_size(&fields, &extras)?;
    check_latent_upscale_canvas(family, &fields, &extras)?;

    // The family block: ltx/wan ride the request verbatim (their value laws are the
    // stock compiler's); h3 gets the door-built mode, media and reference legs.
    let block = if crate::jobs_video::is_h3(family) {
        build_h3_block(
            family,
            ref2va,
            request_block,
            &references,
            request_refmods.as_ref(),
        )?
    } else {
        let Some(block) = request_block else {
            return Err(invalid(format!(
                "'{block_key}' is required: {}",
                block_shape_hint(family)
            )));
        };
        Value::Object(block)
    };
    extras.insert(block_key.to_owned(), block);
    if extras.contains_key("multiPass") {
        // The combination laws read the family block and the merged steps, so they are asked here.
        let mut row = extras.clone();
        if let Some(steps) = dial_value(&fields, "steps") {
            row.insert("steps".to_owned(), steps.clone());
        }
        crate::jobs_multi_pass::validate_video(&Value::Object(row), family)
            .map_err(|law| ApiError::new(ErrorKind::ModeUnsupported).with_hint(law))?;
    }

    let (seed, seed_mode, seed_mode_source, seed_value_source) =
        resolve_seed(&fields, seed_request)?;
    let plan = IntentPlan {
        family: family.to_owned(),
        mode: spec.mode,
        fields,
        seed,
        seed_mode,
        seed_mode_source,
        seed_value_source,
        extras,
        slots,
        dropped,
        recipe_id: VIDEO_RECIPE_ID,
        recipe_version: VIDEO_RECIPE_VERSION,
        key_law: KeyLaw::Video,
    };
    Ok(plan)
}

/// The block shape the stock compiler's own refusal text names, quoted in the door
/// hint so the request can fix it without a compile round-trip.
fn block_shape_hint(family: &str) -> &'static str {
    match family {
        "ltx-2" => "ltx: {textProjection, audioVae, passes 1-3, spatialUpscaler exactly when passes > 1, keyframes?, sourceStrength?, keepSourceAudio?}",
        "wan" => "wan: {lowModel, shiftHigh, shiftLow, refinerStep below steps}",
        _ => "h3: {mode, audioVae, shiftVideo, shiftAudio, inputScaling?, continuity?, transition?, audioOnly?}",
    }
}

fn read_reference_array(key: &str, value: &Value) -> Result<Vec<String>, ApiError> {
    // String-only lanes (images everywhere, all three arrays on the music
    // recipes): an entry OBJECT is refused here, whatever it carries — the
    // object shape decorates only the video recipe's videos/audio lanes.
    if let Some(items) = value.as_array() {
        if let Some(obj) = items.iter().find(|item| !item.is_string()) {
            let decorated = obj.get("trimStart").is_some() || obj.get("trimEnd").is_some();
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(if decorated {
                format!(
                    "'{key}' references are plain placement names; trimStart/trimEnd decorate only the video recipe's videos/audio lanes"
                )
            } else {
                format!(
                    "'{key}' references are plain placement names; {{file, trimStart?, trimEnd?}} entry objects decorate only the video recipe's videos/audio lanes"
                )
            }));
        }
    }
    read_reference_entries(key, value)?
        .into_iter()
        .map(|entry| Ok(entry.file))
        .collect()
}

/// The video-lane reader: entries are a placement name OR the decorated object
/// `{file, trimStart?, trimEnd?}`; every file passes the same placement grammar as a
/// plain string. Trim numbers mirror the stock `validate_h3_media` wall verbatim
/// (finite, `0..=3600`, `trimStart < trimEnd`); the mediaMode word stays UI-only.
fn read_reference_entries(key: &str, value: &Value) -> Result<Vec<RefEntry>, ApiError> {
    let items = value.as_array().ok_or_else(|| {
        ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("'{key}' must be an array of reference strings or {{file, trimStart?, trimEnd?}} objects"))
    })?;
    items
        .iter()
        .map(|item| {
            if let Some(text) = item.as_str() {
                if text.trim().is_empty() {
                    return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                        "every '{key}' entry must be a non-empty reference string or {{file, trimStart?, trimEnd?}} object"
                    )));
                }
                return Ok(RefEntry {
                    file: text.to_owned(),
                    trim_start: None,
                    trim_end: None,
                });
            }
            let obj = item.as_object().ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                    "every '{key}' entry must be a non-empty reference string or {{file, trimStart?, trimEnd?}} object"
                ))
            })?;
            let unknown = obj
                .keys()
                .find(|k| !["file", "trimStart", "trimEnd"].contains(&k.as_str()))
                .cloned();
            if let Some(k) = unknown {
                return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                    "'{k}' is not a reference-entry key; the closed set is file, trimStart?, trimEnd? (seconds, 0..=3600, trimStart < trimEnd - the stock trim law)"
                )));
            }
            let file = obj
                .get("file")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty())
                .ok_or_else(|| {
                    ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                        "a '{key}' entry object needs a non-empty \"file\" placement name"
                    ))
                })?;
            let trim = |name: &str| -> Result<Option<f64>, ApiError> {
                match obj.get(name) {
                    None | Some(Value::Null) => Ok(None),
                    Some(v) => v
                        .as_f64()
                        .filter(|n| n.is_finite() && (0.0..=3600.0).contains(n))
                        .map(Some)
                        .ok_or_else(|| {
                            ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                                "'{name}' must be a finite number of seconds in 0..=3600 (the stock trim law)"
                            ))
                        }),
                }
            };
            let trim_start = trim("trimStart")?;
            let trim_end = trim("trimEnd")?;
            if let (Some(a), Some(b)) = (trim_start, trim_end) {
                if a >= b {
                    return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                        "trimStart must come before trimEnd (the stock trim law)".to_owned(),
                    ));
                }
            }
            Ok(RefEntry {
                file: file.to_owned(),
                trim_start,
                trim_end,
            })
        })
        .collect()
}

fn push_number_field(
    fields: &mut Vec<ResolvedField>,
    name: &'static str,
    value: &Value,
    source: &'static str,
) -> Result<(), ApiError> {
    let number = value
        .as_f64()
        .filter(|value| finite(*value))
        .ok_or_else(|| {
            ApiError::new(ErrorKind::BodyInvalid)
                .with_hint(format!("{name} must be a finite number"))
        })?;
    fields.push(ResolvedField {
        field: name,
        source,
        value: json!(number),
    });
    Ok(())
}

/// Like [`push_number_field`] for keys the video recipe types `u64`: stock reads them
/// through `as_u64()` (`int` closure, jobs_video.rs:1430), which answers `None` for a
/// float even when the value is integral — so an integral value must EMIT as a JSON
/// integer (M11b: a request `frames:124` landed `124.0` through the f64 path and the
/// stock compiler refused its own accepted number). A fractional value is refused
/// here by the cause; the frame-grid gate refuses it too.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn push_integer_field(
    fields: &mut Vec<ResolvedField>,
    name: &'static str,
    value: &Value,
    source: &'static str,
) -> Result<(), ApiError> {
    let number = value
        .as_f64()
        .filter(|value| finite(*value) && value.fract() == 0.0 && *value >= 0.0)
        .ok_or_else(|| {
            ApiError::new(ErrorKind::BodyInvalid)
                .with_hint(format!("{name} must be a non-negative integer"))
        })?;
    fields.push(ResolvedField {
        field: name,
        source,
        value: json!(number as u64),
    });
    Ok(())
}

/// The door's video pixel-frame budget: `width * height * frames` in
/// pixels-frames, 4,294,967,296 (4.3e9 — a 1024x1024 x 4096-frame film, or a
/// 4096x4096 x 256-frame film). Chosen CONSERVATIVE, and deliberately below what
/// the per-frame laws already admit: edges 8..=8192, product 16.7M and frames
/// 1..=3600 together allow e.g. 4096x4096 x 3600 frames, whose decoded float32
/// RGB batches (`host_memory::pixel_batches`, 12 bytes per pixel-frame plus the
/// post-upscale decode) would ask for ~800 GiB of host RAM — a full-frame decode
/// of that size is the host-OOM class the drain estimator already refuses, so the
/// door refuses the request up front instead of queueing a doomed row.
pub(crate) const MAX_VIDEO_PIXEL_FRAMES: u64 = 4_294_967_296;

/// The door-side value gates the stock video validator runs before its family
/// block: canvas grid, frame grid, frameRate/cfg ranges, the 1..=150 steps gate,
/// the per-family step choices and pinned sampler (`model_families::video_recipe`,
/// read-only), and the sampler/scheduler grammar (free strings, empty refused).
fn check_video_ranges(family: &str, fields: &[ResolvedField]) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let (multiple, step, offset) = video_grid(family);
    let number = |field: &str| dial_value(fields, field).and_then(|value| value.as_f64());
    let integer = |field: &str| {
        number(field)
            .filter(|value| value.fract() == 0.0)
            .map(|value| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let as_int = value as u64;
                as_int
            })
    };
    for field in ["width", "height"] {
        let Some(edge) = integer(field).filter(|edge| (8..=8192).contains(edge)) else {
            return Err(invalid(format!(
                "{field} must be an integer 8..=8192 for the video recipe; supply it in the dials block or the sheet"
            )));
        };
        if edge % multiple != 0 {
            return Err(invalid(format!(
                "{field} {edge} must be a multiple of {multiple} for family '{family}'"
            )));
        }
    }
    let width = integer("width").expect("gated above");
    let height = integer("height").expect("gated above");
    if width * height > 16_777_216 {
        return Err(invalid(
            "the video canvas exceeds the 16.7M pixel ceiling".to_owned(),
        ));
    }
    let Some(frames) = integer("frames").filter(|frames| (offset.max(1)..=3600).contains(frames))
    else {
        return Err(invalid(format!(
            "frames must be an integer {}..=3600; supply it in the request",
            offset.max(1)
        )));
    };
    if (frames - offset) % step != 0 {
        return Err(invalid(format!(
            "frames {frames} must be {step}k+{offset} for family '{family}' (the latent grid law)"
        )));
    }
    // The frames-x-pixels budget (the per-frame laws bound each factor; only their
    // product bounds the decode): see [`MAX_VIDEO_PIXEL_FRAMES`] for the choice.
    let pixel_frames = width.saturating_mul(height).saturating_mul(frames);
    if pixel_frames > MAX_VIDEO_PIXEL_FRAMES {
        return Err(invalid(format!(
            "the film exceeds the {} pixels-frames budget ({width}x{height} x {frames} frames = {pixel_frames}); lower frames or the canvas (the decode would cross host memory — see the host-memory budget law)",
            MAX_VIDEO_PIXEL_FRAMES
        )));
    }
    if !number("frameRate").is_some_and(|value| (1.0..=120.0).contains(&value)) {
        return Err(invalid("frameRate must be a number 1..=120".to_owned()));
    }
    if !number("cfg").is_some_and(|value| (0.0..=30.0).contains(&value)) {
        return Err(invalid("cfg must be a number 0..=30".to_owned()));
    }
    let Some(steps) = integer("steps").filter(|steps| (1..=150).contains(steps)) else {
        return Err(invalid("steps must be an integer 1..=150".to_owned()));
    };
    let recipe = crate::model_families::video_recipe(family);
    if !recipe.step_choices.is_empty() && !recipe.step_choices.contains(&steps) {
        let allowed = recipe
            .step_choices
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join("/");
        return Err(invalid(format!(
            "Invalid steps: {family} only samples {allowed}"
        )));
    }
    if let Some(fixed) = recipe.fixed_sampler {
        if dial_value(fields, "sampler")
            .and_then(|value| value.as_str().map(str::to_owned))
            .as_deref()
            != Some(fixed)
        {
            return Err(invalid(format!(
                "Invalid sampler: {family} runs {fixed} only"
            )));
        }
    }
    for field in ["sampler", "scheduler"] {
        if !dial_value(fields, field)
            .is_some_and(|value| value.as_str().is_some_and(crate::jobs::safe_choice))
        {
            return Err(invalid(format!(
                "{field} must be a non-empty safe choice word (alphanumerics and _. -)"
            )));
        }
    }
    Ok(())
}

/// The H3 Dial Rack on the STILL arm — the sibling of the video arm's
/// `check_video_passthrough_shape("dials")`. The family wall is the same H3 wall,
/// arm-aware (video rows OR the `h3Edit.ref2img` Director still arm); the cap is
/// the same `DIAL_ROWS`; every row answers the stock `validate_dial_row` — one
/// home, no restated row rules. The still correction is the clip clock: a `time`
/// curve is sampled against a clip's clock, and a still has no clip, so a row
/// carrying it refuses here by name (the compile mirror is
/// `jobs_video::validate_still_dials`). The arm-engagement pairing
/// (`h3Edit.ref2img: true`) rides `check_pairing_laws`, which sees the whole row. MOSS-Image and
/// Krea 2 take the rack without an arm (`model_families::image_dials`).
fn check_still_dial_rack(family: &str, value: &Value) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let mode_unsupported = |hint: String| ApiError::new(ErrorKind::ModeUnsupported).with_hint(hint);
    if !crate::jobs_video::is_h3(family) && !crate::model_families::image_dials(Some(family)) {
        return Err(mode_unsupported(format!(
            "'dials' is the experimental Dial Rack; it rides MiniMax H3 video rows or the MiniMax H3 still-image Director arm (h3Edit.ref2img), and MOSS-Image and Krea 2 image rows; family '{family}' has no rack"
        )));
    }
    let rows = value.as_array().ok_or_else(|| {
        invalid("dials must be a list of rack rows {dial, strength, on?, time?}".to_owned())
    })?;
    if rows.len() > crate::jobs_video::DIAL_ROWS {
        return Err(invalid(format!(
            "dials: a list of at most {} rows",
            crate::jobs_video::DIAL_ROWS
        )));
    }
    for row in rows {
        crate::jobs_video::validate_dial_row(row).map_err(invalid)?;
        if row.get("time").is_some() {
            return Err(mode_unsupported(
                "Invalid dials: time curves need a video clip clock; the still-image arm has no clip to sample them against - drop the time curves, or run the rack on a MiniMax H3 video row".to_owned(),
            ));
        }
    }
    Ok(())
}

/// The per-key grammars for the video passthrough bag: cheap identifier and shape
/// checks whose refusals read better than the compiler's, plus the family gates the
/// stock validator pins (sourceVideo is LTX; latentUpscale runs ltx-2 and
/// minimax-h3; faceRefine runs on H3). The value vocabularies stay the compiler's.
fn check_video_passthrough_shape(key: &str, family: &str, value: &Value) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let mode_unsupported = |hint: String| ApiError::new(ErrorKind::ModeUnsupported).with_hint(hint);
    match key {
        "dials" => {
            // The H3 Dial Rack (LEG M12). Stock-side, `validate_dials` gates the
            // family and the row count, and `validate_dial_row` each row; the
            // family/count walls are private to jobs_video, so this arm mirrors
            // them from the same constant homes and calls the stock row validator
            // directly — no restated row rules.
            if !crate::jobs_video::is_h3(family) {
                return Err(mode_unsupported(format!(
                    "'dials' is the experimental Dial Rack; it rides MiniMax H3 video rows or the MiniMax H3 still-image Director arm (h3Edit.ref2img); family '{family}' has no rack"
                )));
            }
            let rows = value.as_array().ok_or_else(|| {
                invalid("dials must be a list of rack rows {dial, strength, on?, time?}".to_owned())
            })?;
            if rows.len() > crate::jobs_video::DIAL_ROWS {
                return Err(invalid(format!(
                    "dials: a list of at most {} rows",
                    crate::jobs_video::DIAL_ROWS
                )));
            }
            for row in rows {
                crate::jobs_video::validate_dial_row(row).map_err(invalid)?;
            }
        }
        "sourceVideo" => {
            if family != "ltx-2" {
                return Err(mode_unsupported(format!(
                    "'sourceVideo' is a top-level LTX input; family '{family}' has no source-video leg"
                )));
            }
            if !value
                .as_str()
                .is_some_and(|name| crate::jobs::model_name(name) && !name.contains('/'))
            {
                return Err(invalid(
                    "sourceVideo must name a top-level input video (no directory)".to_owned(),
                ));
            }
        }
        "firstFrame" | "lastFrame" => {
            if !value.as_str().is_some_and(crate::jobs::model_name) {
                return Err(invalid(format!("{key} must name an uploaded input image")));
            }
        }
        "streamDecode" => {
            if value != &json!(true) {
                return Err(invalid("streamDecode must be true or omitted".to_owned()));
            }
            if !crate::jobs_video::is_h3(family)
                && !crate::jobs_video::is_ltx(family)
                && !crate::jobs_video::is_wan(family)
            {
                return Err(mode_unsupported(format!(
                    "'streamDecode' requires a MiniMax H3, LTX or Wan video row; family '{family}' has no stream leg"
                )));
            }
        }
        "latentUpscale" => {
            if !matches!(family, "ltx-2" | "minimax-h3") {
                return Err(mode_unsupported(format!(
                    "'latentUpscale' runs on ltx-2 and minimax-h3; the stock compiler refuses it for '{family}'"
                )));
            }
            if !value.is_object() {
                return Err(invalid("latentUpscale must be an object".to_owned()));
            }
            // The scale range law mirrored from `jobs_video::validate_latent_upscale`
            // (ltx-2 pins scale exactly 2; minimax-h3 admits a finite 1..=8 unless
            // Hi-Res Regenerate replaces the settings). The RESULT-canvas law rides
            // `check_latent_upscale_canvas` after the ladder, where the merged dials
            // are known.
            let upscale = value.as_object().expect("gated above");
            if upscale.get("regenerate").is_some() {
                // The regenerate recipe is the compiler's own (`valid_regenerate`); the door now
                // answers for it instead of leaving a malformed block to die at PREPARE.
                if !crate::jobs_video::latent_upscale_settings_valid(value, family) {
                    return Err(invalid(LATENT_RECIPE_LAW.to_owned()));
                }
                return Ok(());
            }
            let scale = upscale["scale"].as_f64();
            if family == "ltx-2" {
                if scale != Some(2.0) {
                    return Err(invalid(
                        "latentUpscale.scale: ltx-2 upscales by exactly 2 (the stock law)"
                            .to_owned(),
                    ));
                }
            } else if !scale.is_some_and(|scale| scale.is_finite() && (1.0..=8.0).contains(&scale))
            {
                return Err(invalid(
                    "latentUpscale.scale must be a finite number 1..=8 (the stock minimax-h3 law)"
                        .to_owned(),
                ));
            }
            // Behind the scale sentences sits the recipe law: `{model, scale}` alone is not a
            // minimax-h3 latent pass, and the compiler says so at PREPARE.
            if !crate::jobs_video::latent_upscale_settings_valid(value, family) {
                return Err(invalid(LATENT_RECIPE_LAW.to_owned()));
            }
        }
        "multiPass" => {
            if !crate::jobs_multi_pass::valid(value, false) && !crate::jobs_video::is_ltx(family) {
                return Err(invalid(crate::jobs_multi_pass::LAW.to_owned()));
            }
        }
        "faceRefine" => {
            if !crate::jobs_video::is_h3(family) {
                return Err(mode_unsupported(format!(
                    "'faceRefine' runs on MiniMax H3; family '{family}' has no face pass"
                )));
            }
            if !value.is_object() {
                return Err(invalid("faceRefine must be an object".to_owned()));
            }
        }
        "videoPost" => {
            if !value.is_object() {
                return Err(invalid("videoPost must be an object".to_owned()));
            }
            // The TVE stage law is stock's own (`jobs_video_post::validate`, called by
            // the video arm's `validate`), so the door CALLS the stock predicate rather
            // than mirroring its tables — the direct-law pattern the `output` block and
            // the dial rack use. Without it a malformed stage (an empty block, a
            // misspelled one) passes the door and lands as a prepare-time stock refusal
            // on the owned card: the M11 invisible-refusal class.
            if let Err(problem) = crate::jobs_video_post::validate(value) {
                return Err(invalid(problem));
            }
        }
        "enhancedPreview" => {
            if !value.is_object() {
                return Err(invalid("enhancedPreview must be an object".to_owned()));
            }
        }
        "output" => {
            // The combine block (LEG M13): stock validates it through `valid_output`
            // (jobs_video.rs:209) inside `validate`, which `compile` calls (jobs_video
            // .rs:1477) — so the law is compile-side, and the door now mirrors it by
            // CALLING THE STOCK PREDICATE, the same direct-law pattern the dial rack
            // uses with `validate_dial_row`. The block is all-keys or absent: a partial
            // `output` fails stock too, and the absent case rides the `effective_
            // output` defaults (codec/container/bitDepth/audioCodec Auto, quality 20,
            // audioBitrate 192k, both frame saves false) into node 7.
            if !value.is_object() {
                return Err(invalid("output must be an object".to_owned()));
            }
            if !crate::jobs_video::valid_output(value) {
                return Err(invalid(format!(
                    "output follows the stock combine law verbatim: codec {} container {} bitDepth {} quality 0..=51 audioCodec {} audioBitrate {} saveFirstFrame/saveLastFrame booleans; imageFormat png|webp and imageCompression 0..=100 optional — every required key present",
                    crate::jobs_video::CODECS.join("|"),
                    crate::jobs_video::CONTAINERS.join("|"),
                    crate::jobs_video::BIT_DEPTHS.join("|"),
                    crate::jobs_video::AUDIO_CODECS.join("|"),
                    crate::jobs_video::AUDIO_BITRATES.join("|"),
                )));
            }
        }
        "chunks" => {
            if !value.as_u64().is_some_and(|n| (2..=16).contains(&n)) {
                return Err(invalid("chunks must be an integer 2..=16".to_owned()));
            }
        }
        "audioEnhance" => {
            // The stock audio wrapper (LEG M15): the door calls the stock shape
            // law itself — `audio_post::settings` (jobs_audio_post.rs:13-32,
            // widened pub(crate) visibility-only, the M11 refmod-mod precedent)
            // is the single home for {mode: clean|deep|stems, profile: mix|
            // speech} plus the deep-is-speech-only law, and its strings ride
            // the refusal verbatim. The recipeId gate ("AUDIO_INTENT" — video
            // or music only) can never fire on this arm: the video recipe is
            // inside the stock allowed set. The stage itself is NOT graph
            // side: compile strips the key (jobs.rs:448-451), the native
            // post-render chain consumes it off the plan intent
            // (jobs.rs:2131/2218/2387) and labels its product `processed`
            // (jobs_outputs.rs:431) — a word the M9g output descriptors
            // already surface, so the enhanced artifact stays discoverable
            // through /v1/outputs. The music recipe is stock-legal for the
            // wrapper but stays closed door-side: the music arms run their
            // own strict extras law (the ACE pin refuses this key), opening
            // it would re-forge that extras set — a music-leg ruling, not
            // this arm's.
            let probe = json!({"recipeId": VIDEO_RECIPE_ID, "audioEnhance": value});
            crate::jobs::audio_post::settings(&probe).map_err(invalid)?;
        }
        "loras" => check_passthrough_shape("loras", value)?,
        "options" => {
            if !crate::jobs::valid_options(value) {
                return Err(invalid(
                    "options: attention|sage|cache|compile|vaeTile, one attention patch only"
                        .to_owned(),
                ));
            }
        }
        // Its law needs the row's canvas: `check_exact_size`.
        "exactSize" => {}
        other => unreachable!("VIDEO_PASSTHROUGH_KEYS holds only gated keys: {other}"),
    }
    Ok(())
}

/// Builds the `h3` block: the door writes `mode`, `media` (ref2va) or
/// `references` (video modes), and `refmods`; the request carries the rest
/// (`audioVae`, `shiftVideo`, `shiftAudio`, `inputScaling?`, `continuity?`,
/// `transition?`, `audioOnly?`). The stock `validate_h3` law is the model, mirrored exactly for
/// the parts the door builds.
fn build_h3_block(
    family: &str,
    ref2va: bool,
    request_block: Option<Map<String, Value>>,
    references: &ReferenceArrays,
    request_refmods: Option<&Value>,
) -> Result<Value, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let mut h3 = request_block.unwrap_or_default();
    // AF2-M30: the stock closed h3 key set at the door — the M25a/M15 single-home
    // pattern, not a restatement. The law has ONE home,
    // `crate::jobs_video::H3_KEYS` (the words `validate_h3`'s `keys_in` arm
    // gates on); this wall only widens stock visibility. The live gap: row
    // `cb46b38f-cf7e-471d-ad05-2f90e3646706` carried `durationSeconds` at h3 top
    // level (it belongs inside `h3.continuity`, and only when continuity is
    // present); the door queued it, stock prepare refused it as prepareRefused and
    // burned the poison-row guard (three submit-side failures abort the whole
    // drain). Offenders are collected deterministically (sorted by name) and the
    // whole block is refused in one answer naming every offender and the closed
    // set verbatim. This wall runs FIRST, before the media/references built-by-
    // door refusals below: `media` and `references` are members of the closed set,
    // so they can never trip it and their shipped strings stay untouched.
    let mut unknown: Vec<&str> = h3
        .keys()
        .filter(|key| !crate::jobs_video::H3_KEYS.contains(&key.as_str()))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        unknown.sort_unstable();
        let mut hint = format!(
            "h3 top-level keys {} are outside the closed set {}",
            unknown
                .iter()
                .map(|key| format!("'h3.{key}'"))
                .collect::<Vec<_>>()
                .join(", "),
            crate::jobs_video::H3_KEYS.join("|")
        );
        if unknown.contains(&"durationSeconds") {
            hint +=
                "; durationSeconds belongs inside h3.continuity (only when continuity is present)";
        }
        return Err(invalid(hint));
    }
    for owned in ["media", "references"] {
        if h3.contains_key(owned) {
            return Err(invalid(format!(
                "'h3.{owned}' is built by the door from the reference arrays (images/videos/audio, pictureN/videoN/audioN); do not send it"
            )));
        }
    }
    let mode = if ref2va {
        if h3.contains_key("mode") {
            return Err(invalid(
                "'h3.mode': mode ref2va always runs REF2VA; the door writes it".to_owned(),
            ));
        }
        "REF2VA".to_owned()
    } else {
        let mode = h3
            .remove("mode")
            .and_then(|value| value.as_str().map(str::to_owned))
            .ok_or_else(|| {
                invalid(
                    "'h3.mode' is required for this family: T2VA|I2VA|L2VA|FL2VA (REF2VA runs under mode ref2va)"
                        .to_owned(),
                )
            })?;
        if mode == "REF2VA" {
            return Err(invalid(
                "'h3.mode' REF2VA belongs to mode ref2va; send mode ref2va".to_owned(),
            ));
        }
        if !VIDEO_H3_MODES.contains(&mode.as_str()) {
            return Err(invalid(format!(
                "'h3.mode' '{mode}' is outside the pinned vocabulary {}",
                VIDEO_H3_MODES.join("|")
            )));
        }
        mode
    };
    h3.insert("mode".to_owned(), json!(mode));
    // The stock h3 fields the door cannot fabricate: model identity and the shift
    // pair, exact ranges mirrored from `validate_h3`.
    if !h3
        .get("audioVae")
        .is_some_and(|value| value.as_str().is_some_and(crate::jobs::comfy_model_name))
    {
        return Err(invalid(
            "'h3.audioVae' is required: a listed ComfyUI model name".to_owned(),
        ));
    }
    for key in ["shiftVideo", "shiftAudio"] {
        if !h3
            .get(key)
            .is_some_and(|value| value.as_f64().is_some_and(|n| (0.01..=100.0).contains(&n)))
        {
            return Err(invalid(format!(
                "'h3.{key}' is required: a number 0.01..=100"
            )));
        }
    }
    // AF2-M25a: the stock continuity law at the door - the M15 `validate_refmods`
    // pattern below, not a restatement. The row law has ONE home,
    // `crate::jobs_video::validate_continuity` (extracted verbatim from
    // `validate_h3`'s `cont_ok` arm); this wall only widens stock visibility. A
    // grammar-bad `h3.continuity` that rides through the door dies at stock
    // prepare as prepareRefused and burns the poison-row guard (three
    // submit-side failures abort the whole drain): the door refuses it here as
    // bodyInvalid, the single home's answer strings riding the hint verbatim.
    // The mirror covers the per-object facts; the durationSeconds mode/c_source
    // interlock stays stock-side authority - the door may not know the whole
    // intent, only this request block - and `mode` is already resolved into
    // `h3` at this point, so the door's verdict is exactly what stock prepare
    // would reach for the same row. Stock's own answer words never change.
    if h3.get("audioOnly").is_some_and(|v| v != &json!(true)) {
        return Err(invalid("h3.audioOnly must be true or omitted".to_owned()));
    }
    if h3.contains_key("continuity") {
        crate::jobs_video::validate_continuity(&Value::Object(h3.clone())).map_err(invalid)?;
    }
    if ref2va {
        let media = build_media(family, references, request_refmods.is_some())?;
        h3.insert("media".to_owned(), media);
    } else {
        if let Some(built) = build_h3_references(&mode, &references.images)? {
            h3.insert("references".to_owned(), built);
        }
    }
    if let Some(rows) = request_refmods {
        if !ref2va {
            return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(
                "'refmods' belongs to mode ref2va on the MiniMax H3 families (stock: h3.refmods belong to REF2VA)",
            ));
        }
        // LEG M15: stock law at the door, the M13 `valid_output` pattern. The row
        // law lives in ONE home — `validate_refmods` (jobs_video.rs:1035, called
        // by `validate_h3` at :926-927): 1-8 rows, unique slots 1-8, a library
        // name that is not None/(none), strength (0, 1], description <= 2000
        // chars, closed row keys. The fn was private like its parent; widened
        // pub(crate) visibility-only (the M11 refmod-mod precedent). The door's
        // own mirror is retired: it added no wall stock lacks (the caps are
        // identical, read stock-side), and a drifted second copy is exactly the
        // class the intent-truth harness was built to catch. Stock refusal
        // strings ride the hint verbatim.
        crate::jobs_video::validate_refmods(rows).map_err(invalid)?;
        h3.insert("refmods".to_owned(), rows.clone());
    }
    Ok(Value::Object(h3))
}

/// REFMOD BUNDLE EXISTENCE LAW (owner ruling 2026-12-06, the silent-skip bug). A row that
/// named a RefMod the engine does not have used to RENDER: the backend logged
/// `RefMod '…' not found in refmods folders`, the Director logged
/// `RefMod 1 '…' skipped`, and the job finished GREEN with the identity/pose lane simply
/// absent — a warning where the caller paid for a reference. The door refuses that row
/// instead, the sibling of the queue door's input-reference EXISTENCE LAW (LEG MEDIA-1, owner
/// ruling E21): nothing enters the spool while a resource the body NAMES is absent on disk.
///
/// The bundle home is the stock one, spelled by the RefMod export's own placement word
/// (`cycle.rs`: `{filename:"<name>.safetensors", subfolder:"refmods"}`): a file at
/// `<configured models root>/refmods/<name>.safetensors`, the roots being the configured model
/// folders the library index already walks ([`PlaneState::models_roots`] — `boot`'s honest
/// settings read, never a guessed path, and no new global). BOTH spellings satisfy the law and
/// BOTH stay legal in the row: [`crate::jobs_video::refmod_bundle_name`] strips the extension
/// at compose, so this wall never newly refuses the file-name form a caller already sends.
///
/// Empty/absent `roots` is the honest "no approved environment readable": the door cannot
/// PROVE the bundle exists, so it refuses rather than admitting a row that would render blind —
/// the same posture the input law takes when no input root is derivable. The hint stays inside
/// the E26 privacy law: it names the `refmods` FOLDER and both spellings, never a root path.
pub(crate) fn check_refmod_bundles(
    plan: &IntentPlan,
    roots: Option<&[std::path::PathBuf]>,
) -> Result<(), ApiError> {
    // The two arms that carry the rows: the video arm's family block (`h3.refmods`) and the
    // still arm's edit block (`h3Edit.refmods`). The row grammar has ONE home
    // (`jobs_video::validate_refmods`) and ran before this; what is left to prove is that the
    // bundle the name points at is on disk.
    let mut arms: Vec<(&str, Vec<String>)> = Vec::new();
    for key in [crate::jobs_video::block(plan.family()), "h3Edit"] {
        let Some(rows) = plan
            .extras()
            .get(key)
            .and_then(|block| block.get("refmods"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        let missing: Vec<String> = rows
            .iter()
            .filter_map(|row| row["name"].as_str())
            .filter(|name| !refmod_bundle_resolves(roots.unwrap_or(&[]), name))
            .map(str::to_owned)
            .collect();
        if !missing.is_empty() {
            arms.push((key, missing));
        }
    }
    if arms.is_empty() {
        return Ok(());
    }
    let listed = arms
        .iter()
        .map(|(key, names)| format!("{key}.refmods: {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ");
    if roots.is_none_or(|roots| roots.is_empty()) {
        return Err(ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
            "{listed}: no configured models folder is readable, so the door cannot stat the engine's `refmods` folder (`<models root>/refmods`) — open the owned DEAS environment, or drop the `refmods` rows rather than queue a render that would skip them"
        )));
    }
    let example = arms[0].1.first().map(String::as_str).unwrap_or("bundle");
    let bare = crate::jobs_video::refmod_bundle_name(example);
    Err(ApiError::new(ErrorKind::RefmodMissing).with_hint(format!(
        "{listed}: no such bundle in the engine's `refmods` folder. The file must sit at `<models root>/refmods/<name>.safetensors` and the row may name it EITHER bare (\"{bare}\") OR with the file extension (\"{bare}.safetensors\"); the Workbench's Read RefMod library lists the names that resolve, and POST /v1/refmods builds a missing one from pictures"
    )))
}

/// One bundle's honest stat: the name normalized at the compose home
/// (`jobs_video::refmod_bundle_name`), joined INSIDE `<root>/refmods` with the extension the
/// export placement word carries. A name that would leave that folder — empty, absolute, or a
/// `.`/`..` component — never resolves: `validate_refmods`' `model_name` law already refuses
/// those, this is the defense in depth the stat itself needs.
fn refmod_bundle_resolves(roots: &[std::path::PathBuf], name: &str) -> bool {
    let bare = crate::jobs_video::refmod_bundle_name(name);
    let contained = bare
        .split(['/', '\\'])
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..");
    let within = format!("refmods/{bare}.safetensors").replace('/', std::path::MAIN_SEPARATOR_STR);
    contained && roots.iter().any(|root| root.join(&within).is_file())
}

/// The seats that name a model FILE in the engine's models library, each with the folder it
/// resolves against. Measured on this box: the backend takes a bare file name and looks inside the
/// category folder, so `2x-AnimeSharpV4_RCAN.safetensors` is `upscale_models/<name>`.
const MODEL_FILE_SEATS: [(&str, &str); 4] = [
    ("upscaleModel", "upscale_models"),
    ("refine.upscaleModel", "upscale_models"),
    ("latentUpscale.model", "latent_upscale_models"),
    // Owner ruling 2026-12-17 (use-pass slice 3 F5): the face pass's SAM checkpoint is a
    // model FILE seat like the other three — it resolves against `checkpoints/` (the
    // CheckpointLoaderSimple seat) and a name the shelf does not have used to buy a cycle
    // and die at PREPARE.
    ("faceRefine.samCheckpoint", "checkpoints"),
];

/// The seats that name a model FILE, read from whatever carries them (a row's intent extras, or a
/// stored sheet block). Order kept as `(seat, name, folder)`; `interpolation` never appears, because
/// a regenerate-only take pins the interpolation kernel instead of loading a file
/// (`validate_latent_upscale`), so there is nothing on the shelf to stat.
fn named_model_files(
    top_model: Option<&str>,
    refine: Option<&Value>,
    latent: Option<&Value>,
    face: Option<&Value>,
) -> Vec<(&'static str, String, &'static str)> {
    [
        ("upscaleModel", top_model.map(str::to_owned)),
        (
            "refine.upscaleModel",
            refine
                .and_then(|block| block.get("upscaleModel"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        ),
        (
            "latentUpscale.model",
            latent
                .and_then(|block| block.get("model"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        ),
        (
            "faceRefine.samCheckpoint",
            face.and_then(|block| block.get("samCheckpoint"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        ),
    ]
    .into_iter()
    .filter_map(|(seat, name)| {
        let name = name?;
        if name == "interpolation" {
            return None;
        }
        let folder = MODEL_FILE_SEATS
            .into_iter()
            .find(|(here, _)| *here == seat)
            .map(|(_, folder)| folder)
            .unwrap_or("upscale_models");
        Some((seat, name, folder))
    })
    .collect()
}

/// The shelf law, in one sentence, so the queue wall and the sheet-write wall cannot drift apart.
const MODEL_SHELF_LAW: &str = "An upscale model must sit at `<models root>/upscale_models/<name>`, a latent upscaler at `<models root>/latent_upscale_models/<name>`, a face-refine SAM checkpoint at `<models root>/checkpoints/<name>`, and `interpolation` is the only legal non-file model value (a regenerate-only take). Read the names that resolve from the Workbench's model library; ";

/// The words the backend uses when the file is not there - quoted, never restated, so the door's
/// hint and the failure it prevents are visibly the same fault.
const BACKEND_MISSING_MODEL: &str =
    "Diagnostic upscaleModels are not available on this backend: <name>";

/// The same law one step EARLIER, at the sheet WRITE (owner ruling 2026-12-06): a stored default is
/// the shape of every dial-free row of its scope, so a name the library does not have is caught where
/// it is typed. Deliberately softer than the queue wall in exactly one way: when no models root is
/// readable the write is accepted, because the settings surface must not depend on the owned
/// environment being open - the queue wall stays strict, proves nothing, and refuses the row with the
/// remedy named.
pub(crate) fn check_stored_model_names(
    dials: &defaults::Dials,
    roots: Option<&[std::path::PathBuf]>,
) -> Result<(), String> {
    let named = named_model_files(
        dials.upscale_model.as_deref(),
        dials.refine.as_ref(),
        dials.latent_upscale.as_ref(),
        None,
    );
    if named.is_empty() {
        return Ok(());
    }
    let Some(roots) = roots.filter(|roots| !roots.is_empty()) else {
        return Ok(());
    };
    let missing = named
        .iter()
        .filter(|(_, name, folder)| !model_file_resolves(roots, folder, name))
        .map(|(seat, name, folder)| {
            format!("dials.{seat}: {name} (looked in `<models root>/{folder}/`)")
        })
        .collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(());
    }
    let seats = named
        .iter()
        .map(|(seat, name, _)| format!("dials.{seat}: {name}"))
        .collect::<Vec<_>>()
        .join("; ");
    Err(format!(
        "{seats}: none of these files is in the engine's models library - {}. {MODEL_SHELF_LAW}the sheet stores this key, so every dial-free row of this combo would reach the backend and fail there ('{BACKEND_MISSING_MODEL}') before the door could answer. Fix the stored name, or clear the key with null",
        missing.join("; ")
    ))
}

/// The model-file seat check at the queue door (owner ruling 2026-12-06: the agent must be able to
/// fix this before it calls generate). A row - or a value stored on the defaults sheet, which
/// becomes the shape of every dial-free row of its scope - naming an upscale model the engine does
/// not have used to queue cleanly, buy the VRAM card in the cycle's handoff, and only then reach the
/// backend: `Diagnostic upscaleModels are not available on this backend: <name>`, a failed row and a
/// spent cycle. Same posture as [`check_refmod_bundles`]: the door stats the folder and refuses by
/// naming the seat and the name; when no models root is readable it refuses too, because it cannot
/// PROVE the file is there. The hint stays inside the E26 privacy law: it names the FOLDER, never a
/// root path.
pub(crate) fn check_upscale_model_files(
    plan: &IntentPlan,
    roots: Option<&[std::path::PathBuf]>,
) -> Result<(), ApiError> {
    let named = named_model_files(
        plan.extras().get("upscaleModel").and_then(Value::as_str),
        plan.extras().get("refine"),
        plan.extras().get("latentUpscale"),
        plan.extras().get("faceRefine"),
    );
    if named.is_empty() {
        return Ok(());
    }
    let seats = named
        .iter()
        .map(|(seat, name, _)| format!("{seat}: {name}"))
        .collect::<Vec<_>>()
        .join("; ");
    if roots.is_none_or(|roots| roots.is_empty()) {
        return Err(ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
            "{seats}: no configured models folder is readable, so the door cannot stat the engine's model folders (`<models root>/upscale_models`, `<models root>/latent_upscale_models`, `<models root>/checkpoints`) - open the owned DEAS environment, or drop the key rather than queue a render the backend would refuse"
        )));
    }
    let missing = named
        .into_iter()
        .filter(|(_, name, folder)| !model_file_resolves(roots.unwrap_or(&[]), folder, name))
        .map(|(seat, name, folder)| format!("{seat}: {name} (looked in `<models root>/{folder}/`)"))
        .collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::new(ErrorKind::ModelMissing).with_hint(format!(
        "{seats}: none of these files is in the engine's models library - {}. {MODEL_SHELF_LAW}this row would otherwise have reached the backend and failed there ('{BACKEND_MISSING_MODEL}') after the cycle had already bought the card",
        missing.join("; ")
    )))
}

/// The dial files' seat folder: the rack's files ride the LoRA library - the backend lists them
/// with the LoRAs (`jobs_video::requirements` stats them on the `loras` sheet) - so a dial named
/// `<dial>` resolves at `<models root>/loras/<dial>`, and every rack file sits at
/// `<models root>/loras/dials/<file>`.
const DIALS_SEAT_FOLDER: &str = "loras";
/// The same seat the way the hint words it: the folder the dial FILES themselves live in.
const DIALS_FILES_FOLDER: &str = "loras/dials";

/// The dial-file existence law at the queue door (owner ruling 2026-12-10: catch bad API requests
/// before they trigger the unload cycle). A rack row naming a dial file the models library does
/// not have used to queue cleanly, ride the cycle's handoff to PREPARE - which runs AFTER the
/// cycle freed the model - and die there on the `loras` stat
/// (`jobs_video::requirements`): a spent cycle and a failed row. Same posture as
/// [`check_upscale_model_files`]: the door stats the shelf and refuses by naming the row and the
/// file; when no models root is readable it refuses too, because it cannot PROVE the file is
/// there. Only ACTIVE rows are stat-ed - an off or zero-strength row never loads its file
/// (`dial_row_active`, the rack's own activity law), so it can never fail at PREPARE either, and
/// refusing it would be a NEW refusal the law does not own. Both rack arms ride this wall: the
/// video passthrough and the `h3Edit.ref2img` still both carry the ARRAY into the plan's extras
/// under the same `dials` key. The hint stays inside the E26 privacy law: it names the FOLDER,
/// never a root path.
pub(crate) fn check_dial_rack_files(
    plan: &IntentPlan,
    roots: Option<&[std::path::PathBuf]>,
) -> Result<(), ApiError> {
    let Some(rows) = plan.extras().get("dials").and_then(Value::as_array) else {
        return Ok(());
    };
    let active: Vec<(usize, &Value)> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| crate::jobs_video::dial_row_active(row))
        .collect();
    if active.is_empty() {
        return Ok(());
    }
    let name_of = |row: &Value| row["dial"].as_str().unwrap_or_default().to_owned();
    let seats = active
        .iter()
        .map(|(index, row)| format!("dials[{index}]: {}", name_of(row)))
        .collect::<Vec<_>>()
        .join("; ");
    if roots.is_none_or(|roots| roots.is_empty()) {
        return Err(ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
            "{seats}: no configured models folder is readable, so the door cannot stat the engine's dial folder (`<models root>/{DIALS_FILES_FOLDER}`) - open the owned DEAS environment, or drop the rack rows rather than queue a render the backend would refuse"
        )));
    }
    let missing = active
        .iter()
        .filter(|(_, row)| {
            !model_file_resolves(roots.unwrap_or(&[]), DIALS_SEAT_FOLDER, &name_of(row))
        })
        .map(|(index, row)| {
            format!(
                "dials[{index}]: {} (looked in `<models root>/{DIALS_FILES_FOLDER}/`)",
                name_of(row)
            )
        })
        .collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(());
    }
    Err(ApiError::new(ErrorKind::ModelMissing).with_hint(format!(
        "{seats}: none of these files is in the engine's models library - {}. Dial files ride the LoRA library: each row's `dial` resolves at `<models root>/loras/<dial>`, so a rack file sits at `<models root>/{DIALS_FILES_FOLDER}/<file>`. Read the names that resolve from the Workbench's model library; this row would otherwise have reached PREPARE after the cycle had already bought the card, and the cycle would be spent on a row that can never render",
        missing.join("; ")
    )))
}

/// One model file's honest stat: tried as `<folder>/<name>` (the seat's own folder, which is how the
/// backend resolves a bare name) and as `<name>` verbatim ONLY when the name already carries that
/// same folder as its first component (a row that spells the category itself). The verbatim form
/// never admits a file that lives in a DIFFERENT category folder: a `latentUpscale.model` spelled
/// `upscale_models/x` exists under the root but the backend's latent loader looks inside
/// `latent_upscale_models/`, so admitting it would let the wall miss exactly the backend failure it
/// exists to prevent. A name with an empty, `.` or `..` component never resolves -
/// `comfy_model_name` refuses those at the shape wall, this is the defense in depth the stat itself
/// needs.
fn model_file_resolves(roots: &[std::path::PathBuf], folder: &str, name: &str) -> bool {
    let contained = |relative: &str| {
        relative
            .split(['/', '\\'])
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
    };
    let stat = |relative: &str| {
        contained(relative)
            && roots.iter().any(|root| {
                root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR))
                    .is_file()
            })
    };
    stat(&format!("{folder}/{name}"))
        || (name.contains(['/', '\\'])
            && name.split(['/', '\\']).next() == Some(folder)
            && stat(name))
}

/// m2 (PRF2-A): the dialmake terminal honesty stat — the dial file the maker
/// claims must sit under `<models root>/loras/dials/`, the seat the rack law reads
/// (`check_dial_rack_files`' own resolution, one home). `None`-answerable: an empty
/// name never claims a file, and an unreadable/empty root list cannot prove one.
pub(crate) fn dial_file_resolves(roots: &[std::path::PathBuf], name: &str) -> bool {
    let Some(reference) = crate::jobs::dial_make::saved_dial_reference(name) else {
        return false;
    };
    model_file_resolves(roots, DIALS_SEAT_FOLDER, &reference)
}

/// REF2VA media items from the reference arrays: lane order images, then videos,
/// then audio; slot is the item's position in its own lane (0-based, exactly the
/// stock `slot < lane max` law). File names must already be placed inputs — the
/// door's uploads seam turns absolute paths into those names; anything else is
/// refused naming the reference.
fn build_media(
    family: &str,
    references: &ReferenceArrays,
    has_refmods: bool,
) -> Result<Value, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    if family == "minimax-h3-hyperflow"
        && (!references.videos.is_empty() || !references.audio.is_empty())
    {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(
            "family 'minimax-h3-hyperflow': HyperFlow Flash GGUF accepts image references only (the stock compiler's law); the request carries video or audio references"
                .to_owned(),
        ));
    }
    if references.images.is_empty()
        && references.videos.is_empty()
        && references.audio.is_empty()
        && !has_refmods
    {
        return Err(invalid(
            "mode ref2va needs at least one reference (images/videos/audio, or pictureN/videoN/audioN aliases) or a refmods bag".to_owned(),
        ));
    }
    lane_media_items(&references.images, &references.videos, &references.audio)
}

/// The Director media rows the E16 reference arrays become — one home for both the
/// REF2VA arm and the `POST /v1/refmods` creation door (LEG M9e): lane order images,
/// then videos, then audio, and `slot` is the item's position in its own lane — the
/// stock `validate_h3_media` law. Every file must already be a placed input name.
pub(crate) fn lane_media_items(
    images: &[String],
    videos: &[RefEntry],
    audio: &[RefEntry],
) -> Result<Value, ApiError> {
    let mut items = Vec::new();
    for (slot, file) in images.iter().enumerate() {
        reference_file_grammar("image", file)?;
        #[allow(clippy::cast_possible_truncation)]
        items.push(json!({"type": "image", "file": file, "slot": slot as u64}));
    }
    for (lane, entries) in [("video", videos), ("audio", audio)] {
        for (slot, entry) in entries.iter().enumerate() {
            reference_file_grammar(lane, &entry.file)?;
            #[allow(clippy::cast_possible_truncation)]
            let mut item = json!({"type": lane, "file": entry.file, "slot": slot as u64});
            if let (Some(a), Some(b)) = (entry.trim_start, entry.trim_end) {
                item["trimStart"] = json!(a);
                item["trimEnd"] = json!(b);
            } else if let Some(a) = entry.trim_start {
                item["trimStart"] = json!(a);
            } else if let Some(b) = entry.trim_end {
                item["trimEnd"] = json!(b);
            }
            items.push(item);
        }
    }
    Ok(Value::Array(items))
}

/// The stock `h3.references` grammar: `{slot, image}` with the image under
/// `deas-inputs/`, and the Director slot law pinned by `validate_h3`: I2VA =
/// slot 0, L2VA = slot 1, FL2VA = {0,1} ascending, T2VA = none.
fn build_h3_references(mode: &str, images: &[String]) -> Result<Option<Value>, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let slots: &[u64] = match mode {
        "T2VA" => &[],
        "I2VA" => &[0],
        "L2VA" => &[1],
        _ => &[0, 1],
    };
    if images.is_empty() && slots.is_empty() {
        return Ok(None);
    }
    if slots.is_empty() {
        return Err(invalid(
            "T2VA carries no image references; drop images/pictureN or run I2VA/L2VA/FL2VA"
                .to_owned(),
        ));
    }
    if images.len() > slots.len() {
        return Err(invalid(format!(
            "mode {mode} carries at most {} image reference(s) (the Director slot law)",
            slots.len()
        )));
    }
    let items: Vec<Value> = images
        .iter()
        .zip(slots)
        .map(|(file, slot)| {
            if !(file.starts_with("deas-inputs/") && crate::jobs::model_name(file)) {
                return Err(invalid(format!(
                    "image reference '{file}' must be a placed input under deas-inputs/ (absolute paths are placed by the uploads seam at the door)"
                )));
            }
            Ok(json!({"slot": slot, "image": file}))
        })
        .collect::<Result<_, _>>()?;
    Ok(Some(Value::Array(items)))
}

/// Placed-input grammar for a media file (mirrors `validate_h3_media`'s file arm:
/// `deas-inputs/` or the root `deas-input-` form, passing `model_name`).
fn reference_file_grammar(lane: &str, file: &str) -> Result<(), ApiError> {
    if (file.starts_with("deas-inputs/") || file.starts_with("deas-input-"))
        && crate::jobs::model_name(file)
    {
        Ok(())
    } else {
        Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "{lane} reference '{file}' is not a placed input name; the stock compiler counts names under deas-inputs/ or the root deas-input-<uuid> form (absolute paths are placed by the uploads seam at the door)"
        )))
    }
}

/// THE QUEUE-DOOR REFMOD ROW ARM (E28, owner law "REFMOD = DRAINABLE ROW for
/// consistency"; grammar LEG AF2-M24c, manager rulings 2-5). Validates the closed
/// mode-`refmod` REQUEST grammar and returns the export map — the exact
/// `jobs_refmod::compile`-shaped map [`super::spool::Spool::append_refmod_row`]
/// mints and [`super::spool::flat_intent`] rebuilds byte-equal (pinned door-to-wire
/// by the spool's chain test). This arm deliberately does NOT touch the render
/// ladder: no required-field list, no slots, no dials, no seed, no family block —
/// the same "different shape" posture [`fill_music`]'s arm documented when it
/// landed, taken further: an export is not a render at all.
///
/// The closed request set (ruling 3): the five optional scalars
/// (`name`/`description`/`conceptType`/`vae`/`audioVae` — members of
/// [`REFMOD_EXPORT_KEYS`] a client may send), the E16 reference arrays
/// `images`/`videos`/`audio` (aliases already folded by the door's `e16::fold`),
/// and the `refmods` bag. `media` is REFUSED as a request key: it is door-built
/// from the reference arrays by [`lane_media_items`] (the one media-row home),
/// never client-supplied. Everything else — `model`, the slots, `seed`, `frames`,
/// `dials`, the recipe blocks, any stray key — is refused `bodyInvalid` NAMING the
/// closed set (`fill_video`'s refusal style). The ladder-block word `dials` is
/// also refused here so the grammar has one home even when a caller skips the
/// queue door's parse stage.
///
/// The family law (ruling 5): H3-only. An OMITTED family (`family == ""` at the
/// door — the creation door requires none) means [`REFMOD_FAMILY`]; any other
/// family word, `minimax-h3-hyperflow` included, is `modeUnsupported` naming the
/// reason honestly.
///
/// The value walls are the creation door's, shared not restated (SINGLE-HOME LAW):
/// [`super::results::check_refmod_word_walls`] (conceptType vocabulary,
/// description cap), the saved-bag fold and caps
/// ([`super::results::fold_saved_refmods`]), and the whole map build incl. the
/// at-least-one wall ([`super::results::build_refmod_export`]) over
/// [`lane_media_items`]. The mid-cycle wall deliberately does NOT sit here: an
/// export ROW queues beside a live cycle (that is E28's whole point — the row
/// waits in the spool and drains inside a cycle through `run_refmod_row`'s
/// gate), unlike the one-shot `POST /v1/refmods` door, which keeps its
/// `cycleInFlight` wall untouched.
///
/// # Errors
///
/// `bodyInvalid` for grammar/shape refusals (the offending key named); a
/// `modeUnsupported` refusal naming the H3-only family law. Never a plan.
fn fill_refmod(
    family: &str,
    request_extras: Option<&Map<String, Value>>,
) -> Result<Value, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    // The family law (ruling 5) writes nothing into the export map — the closed
    // compile request carries no family word — so this is a wall, not a rebind.
    if !family.is_empty() && family != REFMOD_FAMILY {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "mode 'refmod' is the MiniMax H3 RefMod export row: family '{family}' cannot run it (the stock export verbs are the minimax-h3 natives; no export arm is proven for any other family — hyperflow included)",
        )));
    }
    let empty = Map::new();
    let extras = request_extras.unwrap_or(&empty);
    // Ruling 3's closed set, named in full by every refusal. `mode`/`family` are
    // the door's envelope words (removed before the fill) — a caller that left
    // them in meets this wall too, which is the honest answer either way.
    for (key, _) in request_extras.into_iter().flatten() {
        match key.as_str() {
            "name" | "description" | "conceptType" | "vae" | "audioVae" | "images" | "videos"
            | "audio" | "refmods" => {}
            "media" => {
                return Err(invalid(
                    "'media' is not a request key the mode 'refmod' door takes: the Director rows are built door-side from the reference arrays images/videos/audio (pictureN/videoN/audioN aliases ride those arrays)".to_owned(),
                ));
            }
            other => {
                return Err(invalid(format!(
                    "'{other}' is not an intent key the 'refmod' door accepts; the closed set is the export scalars name/description/conceptType/vae/audioVae, the reference arrays images/videos/audio and the 'refmods' bag — this mode runs no render ladder, so model, the slots {SLOT_KEYS:?}, seed, frames, dials and the family blocks are all refused",
                )));
            }
        }
    }
    super::results::check_refmod_word_walls(extras)?;
    super::results::build_refmod_export(extras)
}

/// The dial-creation row arm of the fill dispatcher (owner ruling 2026-12-10
/// 21:55): the same shape as [`fill_refmod`] — a family wall plus the ONE stock
/// validator over the closed request grammar — and never a plan. The validator
/// (`jobs_dial_make::validate_dial_make_request`) IS the grammar: unknown keys
/// (the door's envelope words `mode`/`family` included, when a caller that
/// skipped the door's parse leaves them), the pairs law, the name law, the
/// inject vocabulary, the nuisance_dims range and the folder shape all refuse
/// here with the stock sentences, catch-before-cycle. Nothing POSTs at fill
/// time: the maker graph rides the drain.
///
/// The family law (the H3-only ruling, the same word and shape as `refmod`):
/// an OMITTED family (`family == ""` at the door — the creation door requires
/// none) means [`DIALMAKE_FAMILY`]; any other family word is `modeUnsupported`
/// naming the reason honestly.
///
/// # Errors
///
/// `bodyInvalid` for grammar/shape refusals (the stock validator's sentences,
/// the offending key named); a `modeUnsupported` refusal naming the H3-only
/// family law. Never a plan.
fn fill_dialmake(
    family: &str,
    request_extras: Option<&Map<String, Value>>,
) -> Result<Value, ApiError> {
    if !family.is_empty() && family != DIALMAKE_FAMILY {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "mode 'dialmake' is the MiniMax H3 dial-creation row: family '{family}' cannot run it (the MAIDialMake maker rides the H3 stack's diffusion models and text encoder; no other family has the arm)",
        )));
    }
    let empty = Map::new();
    let extras = request_extras.unwrap_or(&empty);
    let request = Value::Object(extras.clone());
    crate::jobs::dial_make::validate_dial_make_request(&request)
        .map_err(|problem| ApiError::new(ErrorKind::BodyInvalid).with_hint(problem))?;
    Ok(request)
}

/// The family-side gates for the music arm (`music` / `t2m`): the family must
/// declare the stock `t2m` pipeline word, and it must have a music compile arm —
/// the YuE2 row, an ACE-Step row or the ACE Music Flash family (LEG M14b: the door
/// mirrors stock `jobs_music::compile`'s dispatch completely, so the M9e-era honest
/// refusal of the ACE arm is retired; M-03 opened the flash arm the same way — the
/// stock dispatch carries it since the official-core landing).
fn check_music_family(family: &str, spec: &ModeSpec) -> Result<(), ApiError> {
    let declared = defaults::builtin_pipelines(family);
    if !pipeline_gate(spec, declared) {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "family '{family}' declares pipelines [{}]; mode '{}' needs one of {}",
            declared.join(","),
            spec.mode,
            spec.pipelines.join("|")
        )));
    }
    if family != MUSIC_YUE2_FAMILY && family != MUSIC_FLASH_FAMILY && !is_ace_music_family(family) {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
            "family '{family}' declares the stock t2m pipeline but carries no music compile arm: the door runs the {MUSIC_YUE2_FAMILY} arm, the ACE-Step arm (a builtin.json 'music' profile — the seven ace-step rows) and the ACE Music Flash arm (the official-core family); this family has none of them"
        )));
    }
    Ok(())
}

/// Dispatches a `music` or `t2m` request into the stock music-recipe intent,
/// mirroring stock `jobs_music::compile`'s family split (LEG M14b, M-03): the YuE2
/// family runs the YuE2 key law ([`fill_music_yue2`], byte-stable from M9e/M11b/
/// M13), the ACE Music Flash family runs the flash key law ([`fill_music_flash`])
/// and any other ACE-Step family runs the ACE-Step key law ([`fill_music_ace`]).
/// The arms share only the recipe identity; the choice is the family word and
/// nothing else, exactly as the stock compiler dispatches.
fn fill_music(
    spec: &ModeSpec,
    family: &str,
    request_dials: Option<&Dials>,
    sheet: &DefaultsSheet,
    request_extras: Option<&Map<String, Value>>,
) -> Result<IntentPlan, ApiError> {
    if family == MUSIC_YUE2_FAMILY {
        return fill_music_yue2(spec, family, request_dials, sheet, request_extras);
    }
    if family == MUSIC_FLASH_FAMILY {
        return fill_music_flash(spec, family, request_dials, sheet, request_extras);
    }
    fill_music_ace(spec, family, request_dials, sheet, request_extras)
}

/// Expands a YuE2 `music` or `t2m` request into the stock music-recipe intent
/// (LEG M9e): the §6 ladder over the family (YuE2's `defaults` block is the stock
/// tier for steps/cfg/sampler/scheduler), the required keys the ladder cannot name
/// (`style`, `lyrics`, `maxDuration`, `planning`, `mode`, the `generation{}`
/// sub-dials), and the stock combination law read at the door.
///
/// The three combinations `jobs_music::validate` accepts (:105-115) are the whole
/// design surface this arm emits:
///
/// 1. `(t2m, off)` — no `abc`, no `sourceAudio`, no `audioEncoder`;
/// 2. `(t2m, full|melody)` — with an `abc` block, never seeded here (ABC planning is a
///    request decision, so a plan without it is a refusal naming it);
/// 3. `(cover, melody)` — one E16 `audio[]`/`audioN` reference placed by the uploads
///    seam becomes `sourceAudio`, beside an `audioEncoder` model name.
///
/// Anything outside those rows is refused naming the row. The emitted key set is
/// `MUSIC_REQUIRED_FIELDS` plus the [`MUSIC_PASSTHROUGH_KEYS`] the request carried:
/// the stock derive is `deny_unknown_fields`, so `--lora` on a music mode has nothing
/// to fold into and is refused by the cause.
fn fill_music_yue2(
    spec: &ModeSpec,
    family: &str,
    request_dials: Option<&Dials>,
    sheet: &DefaultsSheet,
    request_extras: Option<&Map<String, Value>>,
) -> Result<IntentPlan, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let mut fields = defaults::resolve(Some(family), Some(spec.mode), request_dials, sheet);
    let mut extras = Map::new();
    let mut slots = Slots::default();
    let mut seed_request: Option<&Value> = None;
    // The music arms keep STRING-only references (`read_reference_array` refuses
    // trim-decorated entries with its own hint): the trim objects ride only the
    // video recipe's lanes, so these ride locals, never `ReferenceArrays`.
    let mut music_images: Vec<String> = Vec::new();
    let mut music_videos: Vec<String> = Vec::new();
    let mut music_audio: Vec<String> = Vec::new();
    let mut request_planning: Option<String> = None;

    for (key, value) in request_extras.into_iter().flatten() {
        if DIAL_NAMES.contains(&key.as_str()) {
            return Err(invalid(format!(
                "'{key}' is a dial; send it in the dials block, not beside it"
            )));
        }
        if key == "family" {
            return Err(invalid(
                "the family is the request's family field; the fill plane writes the intent's family key"
                    .to_owned(),
            ));
        }
        match key.as_str() {
            // `diffusion` is no slot here: the YuE2 struct names its own two files
            // (`jobs_music::Diffusion`), so it rides the passthrough law below.
            "checkpoint" | "positivePrompt" | "outputPrefix" => {
                read_slot(key, value, &mut slots)?;
            }
            "seed" => seed_request = Some(value),
            "images" => music_images = read_reference_array(key, value)?,
            "videos" => music_videos = read_reference_array(key, value)?,
            "audio" => music_audio = read_reference_array(key, value)?,
            "style" => push_text_field(&mut fields, "style", value, Tier::Request.word())?,
            "lyrics" => push_text_field(&mut fields, "lyrics", value, Tier::Request.word())?,
            "planning" => {
                let word = value
                    .as_str()
                    .filter(|word| MUSIC_PLANNING.contains(word))
                    .ok_or_else(|| {
                        invalid(format!(
                            "'planning' must be one of {}",
                            MUSIC_PLANNING.join("|")
                        ))
                    })?;
                request_planning = Some(word.to_owned());
            }
            "maxDuration" => {
                push_number_field(&mut fields, "maxDuration", value, Tier::Request.word())?;
            }
            "generation" => {
                check_music_block("generation", value, &MUSIC_GENERATION_BOUNDS)?;
                fields.push(ResolvedField {
                    field: "generation",
                    source: Tier::Request.word(),
                    value: integralize_music_block(value),
                });
            }
            "loras" => {
                return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
                    "family '{family}' carries no LoRAs on a music recipe: the stock music Intent is deny_unknown_fields with no loras field, so --lora has nothing to fold into"
                )));
            }
            other if MUSIC_PASSTHROUGH_KEYS.contains(&other) => {
                check_music_passthrough_shape(other, value)?;
                // `abc` carries integral-key members the stock arm serde-types as u64;
                // the same one-home integralization the `generation` push obeys.
                let emitted = if other == "abc" {
                    integralize_music_block(value)
                } else {
                    value.clone()
                };
                extras.insert(key.clone(), emitted);
            }
            other => {
                return Err(invalid(format!(
                    "'{other}' is not an intent key the '{}' door accepts; the closed set is the music recipe's optional keys {}, the slots {SLOT_KEYS:?}, the control keys seed/style/lyrics/planning/maxDuration/generation and the reference arrays images/videos/audio",
                    spec.mode,
                    MUSIC_PASSTHROUGH_KEYS.join(", ")
                )));
            }
        }
    }

    // The music recipe has no image or video lane; only sound becomes an intent field
    // (the cover row's `sourceAudio`), so a stray reference is refused by the cause.
    if !music_images.is_empty() || !music_videos.is_empty() {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(
            "the music recipe has no image or video lane: only an audio reference (audio[]/audioN) reaches an intent field, as the cover row's sourceAudio".to_owned(),
        ));
    }
    if music_audio.len() > MUSIC_MAX_AUDIO {
        return Err(invalid(format!(
            "a music cover carries at most {MUSIC_MAX_AUDIO} audio reference (the stock sourceAudio field is one file); the request carries {}",
            music_audio.len()
        )));
    }

    // The combination law, read the way stock `validate` reads it: one of three rows,
    // each named in its own refusal.
    let cover = !music_audio.is_empty();
    let planning = match request_planning.as_deref() {
        Some(word) if cover && word != "melody" => {
            return Err(invalid(format!(
                "an audio reference runs the stock cover row: mode cover with planning melody; the request says planning '{word}'"
            )))
        }
        Some(word) => word.to_owned(),
        // The cover row's own law: a transcribed cover plans by melody. Absent the
        // request's word, the row supplies it — not a value this plane invented.
        None if cover => "melody".to_owned(),
        None => "off".to_owned(),
    };
    if cover {
        if !extras.contains_key("audioEncoder") {
            return Err(invalid(
                "a cover needs 'audioEncoder': the stock AudioEncoderLoader name that transcribes sourceAudio into a melody".to_owned(),
            ));
        }
        if extras.contains_key("abc") {
            return Err(invalid(
                "the stock cover row carries no 'abc' block: its melody comes from the transcribed source".to_owned(),
            ));
        }
    } else {
        if extras.contains_key("sourceAudio") {
            return Err(invalid(
                "'sourceAudio' is the cover row's key: send the file as an audio[]/audioN reference so the uploads seam places it".to_owned(),
            ));
        }
        if extras.contains_key("audioEncoder") {
            return Err(invalid(
                "'audioEncoder' belongs to the cover row: without an audio reference there is nothing to encode".to_owned(),
            ));
        }
        if planning == "off" && extras.contains_key("abc") {
            return Err(invalid(
                "planning off runs no ABC pass: the stock combination law refuses an 'abc' block beside planning off".to_owned(),
            ));
        }
        if planning != "off" && !extras.contains_key("abc") {
            return Err(invalid(format!(
                "planning '{planning}' demands an 'abc' block (the stock combination law); this door never seeds it"
            )));
        }
    }
    fields.push(ResolvedField {
        field: "mode",
        source: Tier::Floor.word(),
        value: json!(if cover { "cover" } else { "t2m" }),
    });
    fields.push(ResolvedField {
        field: "planning",
        source: if request_planning.is_some() {
            Tier::Request.word()
        } else {
            Tier::Floor.word()
        },
        value: json!(&planning),
    });

    // The cover row's source: the placed input name, never the request's raw path (the
    // door's placement law already ran). Stock refuses an output-side name outright.
    if let Some(source) = music_audio.first() {
        reference_file_grammar("audio", source)?;
        if source.ends_with(" [output]") {
            return Err(invalid(format!(
                "sourceAudio '{source}' is an output-side file; the cover row reads an uploaded input"
            )));
        }
        extras.insert("sourceAudio".to_owned(), json!(source));
    }

    // Required keys no tier can supply, completed from stock homes only: the prompt
    // slot is the conditioning text (`style`), an absent lyrics block is the
    // instrumental posture the stock compiler itself accepts, and the duration and the
    // `generation{}` block take the values the stock Workbench seeds.
    if dial_value(&fields, "style").is_none() {
        if let Some(prompt) = &slots.positive_prompt {
            fields.push(ResolvedField {
                field: "style",
                source: Tier::Request.word(),
                value: json!(prompt),
            });
        }
    }
    if dial_value(&fields, "lyrics").is_none() {
        fields.push(ResolvedField {
            field: "lyrics",
            source: Tier::Floor.word(),
            value: json!(""),
        });
    }
    if dial_value(&fields, "maxDuration").is_none() {
        fields.push(ResolvedField {
            field: "maxDuration",
            source: Tier::Stock.word(),
            value: json!(MUSIC_DURATION_FLOOR),
        });
    }
    if dial_value(&fields, "generation").is_none() {
        let block: Map<String, Value> = MUSIC_GENERATION_DEFAULTS
            .iter()
            .map(|(key, value)| ((*key).to_owned(), json!(*value)))
            .collect();
        fields.push(ResolvedField {
            field: "generation",
            source: Tier::Stock.word(),
            // The stock-tier seed carries `topK: 100` as an f64 (the table is one
            // float row per key); the stock `generation` struct types it u64, so the
            // emission home integralizes the integral keys (M11b: the raw f64 landed
            // 100.0 and `jobs_music::compile` refused our own floor).
            value: integralize_music_block(&Value::Object(block)),
        });
    }
    check_music_values(&fields, &extras)?;

    let (seed, seed_mode, seed_mode_source, seed_value_source) =
        resolve_seed(&fields, seed_request)?;
    let plan = IntentPlan {
        family: family.to_owned(),
        mode: spec.mode,
        fields,
        seed,
        seed_mode,
        seed_mode_source,
        seed_value_source,
        extras,
        slots,
        dropped: Vec::new(),
        recipe_id: MUSIC_RECIPE_ID,
        recipe_version: MUSIC_RECIPE_VERSION,
        key_law: KeyLaw::Music,
    };
    Ok(plan)
}

/// Expands an ACE-Step family's `music`/`t2m` request into the stock ACE-Step music
/// intent (LEG M14b). The arm mirrors `jobs_music_ace::validate` wall-for-wall:
///
/// * mode `t2m` and planning `off` ONLY — the stock gate is one equality chain, so a
///   `cover` posture or a `full`/`melody` plan is a refusal naming that law;
/// * the required `ace{}` settings block: bounded keys and closed vocabularies read
///   from the same `aceStepData.json` plugin the stock gate uses, integers where the
///   plugin marks them. A request that sends no block gets the stock Workbench's own
///   seeds — [`ace_floor_block`] (defaultAceSettings + the profile shift) and
///   [`ace_duration_seed`] (the 120 s seed snapped to the family latent grid), the
///   values the Workbench itself submits (`Workbench.part5.test.tsx:1444`);
/// * the loader law of the sheet row: an all-in-one checkpoint for `ace-step-1-0`,
///   the exact 3-key `{textEncoder,textEncoder2,vae}` split triple for the 1.5 rows
///   — NO `clipType`, because the compiler hard-wires the DualCLIPLoader `"ace"`
///   type; a `diffusion` beside a 1.0 row is refused by the stock cause;
/// * `generation`/`abc`/`sourceAudio`/`audioEncoder` (the YuE2 arm's keys) and
///   `options` are refusals naming the key: the stock derive is
///   `deny_unknown_fields` and those keys are not in the ACE struct. Nothing else in
///   this door emits them, so the YuE2 path stays byte-stable beside this arm.
/// * `loras` is the one optional bag the ACE struct counts (owner ruling
///   2026-12-15, B-11): it rides the video arm's shape law from its one home
///   (`check_passthrough_shape`), plus the struct's own facts named at the door —
///   its Lora has no target slot, and the stock gate counts an empty bag invalid.
///   The validated bag rides the extras lane verbatim, like the YuE2 arm's keys.
fn fill_music_ace(
    spec: &ModeSpec,
    family: &str,
    request_dials: Option<&Dials>,
    sheet: &DefaultsSheet,
    request_extras: Option<&Map<String, Value>>,
) -> Result<IntentPlan, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let profile = defaults::builtin_music_profile(family).expect(
        "check_music_family admits the ACE arm only for a family with a builtin.json music profile",
    );
    // The ladder's stock tier is the profile row itself: the ACE sheet rows carry no
    // `defaults` block, and `defaults::builtin_defaults` falls back to the `music`
    // profile — the same block the stock Workbench seeds its controls from.
    let mut fields = defaults::resolve(Some(family), Some(spec.mode), request_dials, sheet);
    // The ACE struct's one optional request key (owner ruling 2026-12-15, B-11):
    // validated in the match below, riding the extras lane verbatim like the YuE2
    // arm's abc/sourceAudio/audioEncoder.
    let mut extras = Map::new();
    let mut slots = Slots::default();
    let mut seed_request: Option<&Value> = None;
    // The music arms keep STRING-only references (`read_reference_array` refuses
    // trim-decorated entries with its own hint): the trim objects ride only the
    // video recipe's lanes, so these ride locals, never `ReferenceArrays`.
    let mut music_images: Vec<String> = Vec::new();
    let mut music_videos: Vec<String> = Vec::new();
    let mut music_audio: Vec<String> = Vec::new();
    let mut request_planning = false;

    for (key, value) in request_extras.into_iter().flatten() {
        if DIAL_NAMES.contains(&key.as_str()) {
            return Err(invalid(format!(
                "'{key}' is a dial; send it in the dials block, not beside it"
            )));
        }
        if key == "family" {
            return Err(invalid(
                "the family is the request's family field; the fill plane writes the intent's family key"
                    .to_owned(),
            ));
        }
        match key.as_str() {
            "checkpoint" | "positivePrompt" | "outputPrefix" => {
                read_slot(key, value, &mut slots)?;
            }
            "diffusion" => {
                check_ace_diffusion_shape(value)?;
                slots.diffusion = Some(value.clone());
            }
            "seed" => seed_request = Some(value),
            "images" => music_images = read_reference_array(key, value)?,
            "videos" => music_videos = read_reference_array(key, value)?,
            "audio" => music_audio = read_reference_array(key, value)?,
            "style" => push_text_field(&mut fields, "style", value, Tier::Request.word())?,
            "lyrics" => push_text_field(&mut fields, "lyrics", value, Tier::Request.word())?,
            "planning" => {
                let word = value.as_str().unwrap_or_default();
                if word != "off" {
                    return Err(invalid(format!(
                        "planning '{word}': the stock ACE-Step gate is mode t2m with planning off only (jobs_music_ace::validate)"
                    )));
                }
                request_planning = true;
            }
            "maxDuration" => {
                push_number_field(&mut fields, "maxDuration", value, Tier::Request.word())?;
            }
            "ace" => {
                check_ace_block(value)?;
                let mut block = value.clone();
                // The plugin's integer members (`bpm`, `topK`) leave the door as JSON
                // integers: the stock gate admits integral floats, the graph feeds INT
                // node inputs (M11 emission law, one home).
                integralize_ace_block(&mut block);
                fields.push(ResolvedField {
                    field: "ace",
                    source: Tier::Request.word(),
                    value: block,
                });
            }
            "loras" => {
                // OWNER RULING 2026-12-15 (B-11): open under the video arm's shape
                // law — `check_passthrough_shape` is the one home the E16 fold
                // already obeys, so neither can drift. The ACE struct's own facts
                // ride on top, named at the door with their stock causes.
                check_passthrough_shape("loras", value)?;
                if value.as_array().is_some_and(Vec::is_empty) {
                    return Err(invalid(
                        "loras: the stock ACE-Step gate counts an empty bag invalid (jobs_music_ace::validate) — send at least one {name, strength} pair or omit the key".to_owned(),
                    ));
                }
                if value
                    .as_array()
                    .is_some_and(|loras| loras.iter().any(|lora| lora.get("target").is_some()))
                {
                    return Err(invalid(
                        "loras: the ACE-Step music Lora counts {name, strength} only — the stock struct is deny_unknown_fields with no target slot (jobs_music_ace::Lora)".to_owned(),
                    ));
                }
                extras.insert("loras".to_owned(), value.clone());
            }
            "audioFormat" => {
                let fmt: crate::jobs_music::AudioFormat = serde_json::from_value(value.clone())
                    .map_err(|e| invalid(format!("Invalid audioFormat: {e}")))?;
                crate::jobs_music::valid_audio_format(&fmt)
                    .map_err(|e| invalid(format!("Invalid audioFormat: {e}")))?;
                extras.insert("audioFormat".to_owned(), value.clone());
            }
            "generation" | "abc" | "sourceAudio" | "audioEncoder" => {
                return Err(invalid(format!(
                    "'{key}' is a YuE2 music key: the stock ACE-Step struct is deny_unknown_fields and counts no '{key}' (jobs_music_ace::Intent) — the ACE arm carries its settings in the required 'ace' block and runs mode t2m with no cover row"
                )));
            }
            other => {
                return Err(invalid(format!(
                    "'{other}' is not an intent key the '{}' door accepts on an ACE-Step family; the closed set is the slots {SLOT_KEYS:?}, the control keys seed/style/lyrics/planning/maxDuration/ace, the loras bag, the audioFormat block, and the reference arrays images/videos/audio (all three have no ACE intent key and are refused)",
                    spec.mode
                )));
            }
        }
    }

    if !music_images.is_empty() || !music_videos.is_empty() {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(
            "the ACE-Step music recipe counts no image or video reference key at all (deny_unknown_fields): there is no lane to fold into".to_owned(),
        ));
    }
    if !music_audio.is_empty() {
        return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(
            "the ACE-Step arm runs no cover row: its stock gate is mode t2m only (jobs_music_ace::validate), so an audio reference has nothing to fold into — the cover row belongs to the YuE2 arm".to_owned(),
        ));
    }
    // The loader law read from the sheet row: `loader: "diffusion"` is the 1.5 split
    // triple (a required slot by `needs_diffusion`), and the 1.0 pairing is refused
    // by the stock cause rather than reaching compile.
    if profile.version == "1.0" && slots.diffusion.is_some() {
        return Err(invalid(
            "ACE-Step 1.0 requires an all-in-one checkpoint: the split {textEncoder,textEncoder2,vae} recipe rides only the 1.5 rows (jobs_music_ace::validate)".to_owned(),
        ));
    }
    if slots
        .checkpoint
        .as_deref()
        .is_some_and(|name| name.to_ascii_lowercase().ends_with(".gguf"))
    {
        return Err(invalid(
            "Unsafe or unsupported ACE model: the stock ACE arm refuses GGUF checkpoints (jobs_music_ace::validate)".to_owned(),
        ));
    }

    // The stock gate's words ride as door-resolved fields: mode t2m, planning off
    // (any other request word was refused above, so only the tier varies).
    fields.push(ResolvedField {
        field: "mode",
        source: Tier::Floor.word(),
        value: json!("t2m"),
    });
    fields.push(ResolvedField {
        field: "planning",
        source: if request_planning {
            Tier::Request.word()
        } else {
            Tier::Floor.word()
        },
        value: json!("off"),
    });

    // Required keys no tier can supply, completed from stock homes only: the prompt
    // slot is the conditioning text (`style`), an absent lyrics block is the
    // instrumental posture the stock compiler itself accepts, the duration is the
    // Workbench seed snapped to the family grid, and the `ace` block lands
    // defaultAceSettings with the profile shift — exactly what the Workbench sends
    // for a bare ACE run.
    if dial_value(&fields, "style").is_none() {
        if let Some(prompt) = &slots.positive_prompt {
            fields.push(ResolvedField {
                field: "style",
                source: Tier::Request.word(),
                value: json!(prompt),
            });
        }
    }
    if dial_value(&fields, "lyrics").is_none() {
        fields.push(ResolvedField {
            field: "lyrics",
            source: Tier::Floor.word(),
            value: json!(""),
        });
    }
    if dial_value(&fields, "maxDuration").is_none() {
        fields.push(ResolvedField {
            field: "maxDuration",
            source: Tier::Stock.word(),
            value: json!(ace_duration_seed(profile)),
        });
    }
    if dial_value(&fields, "ace").is_none() {
        fields.push(ResolvedField {
            field: "ace",
            source: Tier::Stock.word(),
            value: ace_floor_block(profile.shift),
        });
    }
    check_ace_values(&fields, profile)?;

    let (seed, seed_mode, seed_mode_source, seed_value_source) =
        resolve_seed(&fields, seed_request)?;
    Ok(IntentPlan {
        family: family.to_owned(),
        mode: spec.mode,
        fields,
        seed,
        seed_mode,
        seed_mode_source,
        seed_value_source,
        extras,
        slots,
        dropped: Vec::new(),
        recipe_id: MUSIC_RECIPE_ID,
        recipe_version: MUSIC_RECIPE_VERSION,
        key_law: KeyLaw::MusicAce,
    })
}

/// Dispatches an ACE Music Flash `music` or `t2m` request into the stock flash key
/// law (M-03): the official-core Intent (jobs_music_flash.rs) — the two text keys,
/// the ABC bool, the grid duration, the seed and the two slots. The stock gate's
/// only mode word is t2m and the sampling constants ride the compiler, not the
/// intent; the floors are exactly what the Studio sends for a bare run
/// (`defaultAceMusicFlash`), and the stock gate's own refusals are mirrored here.
fn fill_music_flash(
    spec: &ModeSpec,
    family: &str,
    request_dials: Option<&Dials>,
    sheet: &DefaultsSheet,
    request_extras: Option<&Map<String, Value>>,
) -> Result<IntentPlan, ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let mut fields = defaults::resolve(Some(family), Some(spec.mode), request_dials, sheet);
    let mut slots = Slots::default();
    let mut seed_request: Option<&Value> = None;
    let mut extras = Map::new();

    for (key, value) in request_extras.into_iter().flatten() {
        if DIAL_NAMES.contains(&key.as_str()) {
            return Err(invalid(format!(
                "'{key}' is a dial; send it in the dials block, not beside it"
            )));
        }
        if key == "family" {
            return Err(invalid(
                "the family is the request's family field; the fill plane writes the intent's family key"
                    .to_owned(),
            ));
        }
        match key.as_str() {
            "checkpoint" | "positivePrompt" | "outputPrefix" => {
                read_slot(key, value, &mut slots)?;
            }
            "seed" => seed_request = Some(value),
            "style" => push_text_field(&mut fields, "style", value, Tier::Request.word())?,
            "lyrics" => push_text_field(&mut fields, "lyrics", value, Tier::Request.word())?,
            "maxDuration" => {
                push_number_field(&mut fields, "maxDuration", value, Tier::Request.word())?;
            }
            "abc" => {
                let toggle = value.as_bool().ok_or_else(|| {
                    invalid(
                        "'abc' must be a boolean: the stock flash Intent counts the bool toggle, not a block (jobs_music_flash.rs)".to_owned(),
                    )
                })?;
                fields.push(ResolvedField {
                    field: "abc",
                    source: Tier::Request.word(),
                    value: json!(toggle),
                });
            }
            "diffusion" => {
                return Err(invalid(
                    "'diffusion' is not a key the flash door accepts: the family is the official all-in-one checkpoint (loader: checkpoint) and the stock flash Intent counts no component field — the split triple has no lane (jobs_music_flash.rs, deny_unknown_fields)".to_owned(),
                ));
            }
            "audioFormat" => {
                let fmt: crate::jobs_music::AudioFormat = serde_json::from_value(value.clone())
                    .map_err(|e| invalid(format!("Invalid audioFormat: {e}")))?;
                crate::jobs_music::valid_audio_format(&fmt)
                    .map_err(|e| invalid(format!("Invalid audioFormat: {e}")))?;
                extras.insert("audioFormat".to_owned(), value.clone());
            }
            "ace" | "generation" | "sourceAudio" | "audioEncoder" | "planning" => {
                return Err(invalid(format!(
                    "'{key}' is not an intent key the flash door accepts: the stock flash Intent counts the two text keys, the bool abc, the grid maxDuration, the seed and the slots — the ACE block, the YuE2 generation block, the cover keys and the planning word belong to the other music arms"
                )));
            }
            "loras" => {
                return Err(ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!(
                    "family '{family}' carries no LoRAs through the Agent API: the stock flash Intent counts no loras field"
                )));
            }
            other => {
                return Err(invalid(format!(
                    "'{other}' is not an intent key the '{}' door accepts on an ACE Music Flash family; the closed set is the slots {SLOT_KEYS:?}, the control keys style/lyrics/seed/maxDuration/abc and the audioFormat block",
                    spec.mode
                )));
            }
        }
    }

    // The stock gate's only mode word (jobs_music_flash::validate refuses any other),
    // and the stock homes for the keys no tier supplied: the prompt slot is the
    // conditioning text (style — the stock gate refuses a blank style), an absent
    // lyrics block is the instrumental posture the stock compiler accepts, the
    // duration is the Workbench seed on the family grid, and the ABC toggle lands
    // the official template's default route — exactly what Studio sends for a bare
    // run (defaultAceMusicFlash).
    fields.push(ResolvedField {
        field: "mode",
        source: Tier::Floor.word(),
        value: json!("t2m"),
    });
    if dial_value(&fields, "style").is_none() {
        if let Some(prompt) = &slots.positive_prompt {
            fields.push(ResolvedField {
                field: "style",
                source: Tier::Request.word(),
                value: json!(prompt),
            });
        }
    }
    let style = dial_value(&fields, "style")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    if style.trim().is_empty() {
        return Err(invalid(
            "'style' must not be blank: the stock flash gate refuses an empty style (jobs_music_flash.rs) — send the song description or a positivePrompt".to_owned(),
        ));
    }
    if dial_value(&fields, "lyrics").is_none() {
        fields.push(ResolvedField {
            field: "lyrics",
            source: Tier::Floor.word(),
            value: json!(""),
        });
    }
    if dial_value(&fields, "maxDuration").is_none() {
        fields.push(ResolvedField {
            field: "maxDuration",
            source: Tier::Stock.word(),
            value: json!(MUSIC_FLASH_DURATION_SEED),
        });
    }
    if dial_value(&fields, "abc").is_none() {
        fields.push(ResolvedField {
            field: "abc",
            source: Tier::Stock.word(),
            value: json!(MUSIC_FLASH_ABC_DEFAULT),
        });
    }

    // The stock gate's own refusals, mirrored at the door (the mirror law: refused
    // here, not inside the compiler's parse sentence) — the formatted-prompt budget
    // (shared law: jobs_music_flash::prompt_length), the duration bounds and the
    // 0.04 s grid step (ComfyUI rounds off-grid values silently; DEAS does not).
    let lyrics = dial_value(&fields, "lyrics")
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    if crate::jobs_music::flash::prompt_length(&style, &lyrics) > MUSIC_FLASH_PROMPT_CHARS {
        return Err(invalid(
            "'style+lyrics: the formatted prompt exceeds 4096 characters and the core would truncate it — the stock gate refuses it at the same budget (jobs_music_flash.rs)".to_owned(),
        ));
    }
    if let Some(duration) = dial_value(&fields, "maxDuration").and_then(|value| value.as_f64()) {
        if !(MUSIC_FLASH_MIN_DURATION..=MUSIC_FLASH_MAX_DURATION).contains(&duration) {
            return Err(invalid(format!(
                "'maxDuration' {duration}: the stock gate admits 0.08–600 s (jobs_music_flash.rs)"
            )));
        }
        let scaled = duration / MUSIC_FLASH_DURATION_STEP;
        if (scaled - scaled.round()).abs() > 1e-7 {
            return Err(invalid(
                "'maxDuration' must be a multiple of 0.04 seconds: the node's step — ComfyUI validation rounds silently, DEAS does not (jobs_music_flash.rs)".to_owned(),
            ));
        }
    }

    let (seed, seed_mode, seed_mode_source, seed_value_source) =
        resolve_seed(&fields, seed_request)?;
    Ok(IntentPlan {
        family: family.to_owned(),
        mode: spec.mode,
        fields,
        seed,
        seed_mode,
        seed_mode_source,
        seed_value_source,
        extras,
        slots,
        dropped: Vec::new(),
        recipe_id: MUSIC_RECIPE_ID,
        recipe_version: MUSIC_RECIPE_VERSION,
        key_law: KeyLaw::MusicFlash,
    })
}

/// Reads one music text field: a string inside the stock `text()` cap (16384 chars,
/// 65536 bytes, no NUL — mirrored, so a long prompt is refused at the door and not
/// inside the compiler's parse sentence).
fn push_text_field(
    fields: &mut Vec<ResolvedField>,
    name: &'static str,
    value: &Value,
    source: &'static str,
) -> Result<(), ApiError> {
    let text = value.as_str().ok_or_else(|| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("{name} must be a string"))
    })?;
    if text.contains('\0')
        || text.chars().count() > MUSIC_TEXT_CHARS
        || text.len() > MUSIC_TEXT_BYTES
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "{name}: at most {} characters, no NUL",
            MUSIC_TEXT_CHARS
        )));
    }
    fields.push(ResolvedField {
        field: name,
        source,
        value: json!(text),
    });
    Ok(())
}

/// Validates one music sub-block against its stock bounds: the closed key set, every
/// bound key present, a finite number inside the stock range, and an integer where the
/// stock field is a `u64` ([`MUSIC_INTEGRAL_KEYS`]).
fn check_music_block(
    label: &str,
    value: &Value,
    bounds: &[(&str, f64, f64)],
) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let Some(object) = value.as_object() else {
        return Err(invalid(format!(
            "'{label}' must be an object carrying {}",
            bounds
                .iter()
                .map(|(key, ..)| *key)
                .collect::<Vec<_>>()
                .join(", ")
        )));
    };
    let known: Vec<&str> = bounds.iter().map(|(key, ..)| *key).collect();
    if object.keys().any(|key| !known.contains(&key.as_str())) {
        return Err(invalid(format!(
            "'{label}' carries an unknown key; the stock {label} block is {{{}}}",
            known.join(", ")
        )));
    }
    for &(key, min, max) in bounds {
        let number = object
            .get(key)
            .and_then(Value::as_f64)
            .filter(|value| finite(*value))
            .ok_or_else(|| {
                invalid(format!(
                    "{label}.{key} must be a finite number ({min}..{max})"
                ))
            })?;
        if !(min..=max).contains(&number) {
            return Err(invalid(format!("Invalid {label}.{key}: {min}..{max}")));
        }
        if MUSIC_INTEGRAL_KEYS.contains(&key) && number.fract() != 0.0 {
            return Err(invalid(format!(
                "Invalid {label}.{key}: an integer is required"
            )));
        }
    }
    Ok(())
}

/// Shape and grammar checks for the music arm's optional keys, mirroring the stock
/// validator's arms: `abc` against its bounds, `audioEncoder` against the ComfyUI model
/// grammar, and `sourceAudio` (a direct send is refused above, so this covers the
/// structured shape a hand-built body may still carry) against the input-file grammar.
fn check_music_passthrough_shape(key: &str, value: &Value) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    match key {
        "abc" => check_music_block("abc", value, &MUSIC_ABC_BOUNDS),
        "audioEncoder" => {
            if !value.as_str().is_some_and(crate::jobs::comfy_model_name) {
                return Err(invalid(
                    "audioEncoder must be a safe ComfyUI model identifier".to_owned(),
                ));
            }
            Ok(())
        }
        "sourceAudio" => {
            let file = value.as_str().unwrap_or_default();
            if !crate::jobs::model_name(file) || file.ends_with(" [output]") {
                return Err(invalid(
                    "sourceAudio must be a placed input file name, never an output-side entry"
                        .to_owned(),
                ));
            }
            Ok(())
        }
        // Separate files (MD-07): `jobs_music::Diffusion` counts exactly these two names.
        "diffusion" => {
            let exact = value.as_object().is_some_and(|object| object.len() == 2);
            for slot in ["textEncoder", "vae"] {
                let name = value[slot].as_str().unwrap_or_default();
                if !exact
                    || !crate::jobs::comfy_model_name(name)
                    || name.to_ascii_lowercase().ends_with(".gguf")
                {
                    return Err(invalid(
                        "the YuE2 split recipe is exactly {textEncoder, vae}, both safe non-GGUF ComfyUI model identifiers".to_owned(),
                    ));
                }
            }
            Ok(())
        }
        "audioFormat" => {
            let fmt: crate::jobs_music::AudioFormat = serde_json::from_value(value.clone())
                .map_err(|e| invalid(format!("Invalid audioFormat: {e}")))?;
            crate::jobs_music::valid_audio_format(&fmt)
                .map_err(|e| invalid(format!("Invalid audioFormat: {e}")))
        }
        other => {
            unreachable!("MUSIC_PASSTHROUGH_KEYS holds no {other}")
        }
    }
}

/// The door-side value gates stock `jobs_music::validate` runs over the scalar fields,
/// so a queued row never meets the compiler's single flat sentence: the text caps and
/// the blank-`style` law, the 0.04 s duration grid inside 0.04..=900, the 1..=10000
/// steps gate, the 0..=100 cfg gate, and the sampler/scheduler choice grammar (the
/// stock `safe_choice` fn, called rather than restated). A field no tier supplied is
/// skipped here — `complete_or_refuse` names it as an open slot, which is the honest
/// answer for a model the queue door has not resolved yet.
fn check_music_values(
    fields: &[ResolvedField],
    extras: &Map<String, Value>,
) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let number = |field: &str| dial_value(fields, field).and_then(|value| value.as_f64());
    if let Some(style) = dial_value(fields, "style") {
        let style = style.as_str().unwrap_or_default();
        if style.trim().is_empty() {
            return Err(invalid("style must not be blank: it is the music recipe's conditioning text (positivePrompt is its slot)".to_owned()));
        }
    }
    if let Some(duration) = number("maxDuration") {
        if !(MUSIC_DURATION_STEP..=MUSIC_DURATION_LIMIT).contains(&duration) {
            return Err(invalid(format!(
                "Invalid maxDuration: {}..{MUSIC_DURATION_LIMIT}",
                MUSIC_DURATION_STEP
            )));
        }
        // The node's 0.04 s step: ComfyUI rounds silently, the stock compiler does not.
        let scaled = duration / MUSIC_DURATION_STEP;
        if (scaled - scaled.round()).abs() > 1e-7 {
            return Err(invalid(
                "Invalid maxDuration: a multiple of 0.04 seconds".to_owned(),
            ));
        }
    }
    if number("steps").is_some_and(|steps| !(1.0..=10000.0).contains(&steps)) {
        return Err(invalid("Invalid steps: 1..10000".to_owned()));
    }
    if number("cfg").is_some_and(|cfg| !(0.0..=100.0).contains(&cfg)) {
        return Err(invalid("Invalid cfg: 0..100".to_owned()));
    }
    for key in ["sampler", "scheduler"] {
        if let Some(value) = dial_value(fields, key) {
            if !value.as_str().is_some_and(crate::jobs::safe_choice) {
                return Err(invalid(format!(
                    "Unsafe {key}: a short alphanumeric choice word"
                )));
            }
        }
    }
    if let Some(generation) = dial_value(fields, "generation") {
        check_music_block("generation", &generation, &MUSIC_GENERATION_BOUNDS)?;
    }
    if let Some(abc) = extras.get("abc") {
        check_music_block("abc", abc, &MUSIC_ABC_BOUNDS)?;
    }
    Ok(())
}

/// The door's gate for the stock `ace{}` settings block, mirrored wall-for-wall from
/// `jobs_music_ace::settings` and read from the same `aceStepData.json` plugin: the
/// eight bounded keys plus the four vocabulary keys EXACTLY (stock counts
/// `bounds + 4` and refuses any other shape), every bounded key a finite number
/// inside its stock range, an integer where the plugin marks one (`bpm`, `topK`),
/// the three closed vocabularies, and a real boolean `generateAudioCodes`.
fn check_ace_block(value: &Value) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let bounds = ACE_STEP_DATA["bounds"]
        .as_object()
        .expect("the aceStepData plugin carries a bounds object");
    let exact = bounds.len() + ACE_VOCAB_KEYS.len();
    let Some(object) = value.as_object() else {
        return Err(invalid(format!(
            "'ace' must be an object carrying exactly the bounded keys {} and {}",
            bounds.keys().cloned().collect::<Vec<_>>().join(", "),
            ACE_VOCAB_KEYS.join(", ")
        )));
    };
    let unknown: Vec<&str> = object
        .keys()
        .filter(|key| !bounds.contains_key(*key) && !ACE_VOCAB_KEYS.contains(&key.as_str()))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        return Err(invalid(format!(
            "'ace' carries an unknown key '{}'; the stock block is exactly {exact} keys (jobs_music_ace::settings counts no other)",
            unknown.join("', '")
        )));
    }
    if object.len() != exact {
        return Err(invalid(format!(
            "the stock 'ace' block is exactly {exact} keys (the YuE2-free ACE law); the request carries {} — send every key",
            object.len()
        )));
    }
    for (key, bound) in bounds {
        let min = bound[0].as_f64().expect("a numeric bound minimum");
        let max = bound[1].as_f64().expect("a numeric bound maximum");
        let number = object
            .get(key)
            .and_then(Value::as_f64)
            .filter(|value| finite(*value))
            .ok_or_else(|| invalid(format!("Invalid ace.{key}: a finite number ({min}..{max})")))?;
        if !(min..=max).contains(&number) {
            return Err(invalid(format!("Invalid ace.{key}: {min}..{max}")));
        }
        if bound[2] == json!(true) && number.fract() != 0.0 {
            return Err(invalid(format!(
                "Invalid ace.{key}: an integer is required"
            )));
        }
    }
    for (key, list) in [
        ("language", "languages"),
        ("keyScale", "keyScales"),
        ("timeSignature", "timeSignatures"),
    ] {
        if !ACE_STEP_DATA[list]
            .as_array()
            .expect("the aceStepData plugin carries a vocabulary array")
            .contains(&object[key])
        {
            return Err(invalid(format!(
                "Invalid ace.{key}: outside the closed vocabulary of aceStepData.json"
            )));
        }
    }
    if !object["generateAudioCodes"].is_boolean() {
        return Err(invalid(
            "Invalid ace.generateAudioCodes: a boolean".to_owned(),
        ));
    }
    Ok(())
}

/// Emits the plugin's integer-marked members (`bpm`, `topK`) as JSON INTEGERS. The
/// stock `settings` gate admits an integral float (`as_f64` plus a zero-fraction
/// test), but the compiled graph carries the block's values verbatim into INT node
/// inputs — so every value entering an integer key (a request block AND the
/// stock-mirror floor) leaves this one home integral, the M11 emission law that
/// [`integralize_music_block`] applies to the YuE2 sub-blocks.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn integralize_ace_block(block: &mut Value) {
    let Some(object) = block.as_object_mut() else {
        return;
    };
    let bounds = ACE_STEP_DATA["bounds"]
        .as_object()
        .expect("the aceStepData plugin carries a bounds object");
    for (key, bound) in bounds {
        if bound[2] != json!(true) {
            continue;
        }
        if let Some(number) = object.get(key).and_then(Value::as_f64) {
            object.insert(key.clone(), json!(number.round() as u64));
        }
    }
}

/// The ACE-Step split-loader recipe law (LEG M14b): the stock `Diffusion` struct is
/// `deny_unknown_fields` with exactly {textEncoder, textEncoder2, vae} — NO
/// `clipType` (the DualCLIPLoader's `"ace"` type is hard-wired at
/// jobs_music_ace.rs:190, never an intent key, unlike the image arm's recipe),
/// every component a safe non-GGUF model identifier, and the two encoders distinct
/// (`jobs_music_ace::validate`'s split-component law).
fn check_ace_diffusion_shape(value: &Value) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let known = ["textEncoder", "textEncoder2", "vae"];
    let Some(object) = value.as_object() else {
        return Err(invalid(
            "ACE diffusion must be exactly {textEncoder, textEncoder2, vae} — no clipType, no family (the DualCLIPLoader's \"ace\" type is compiler-side)".to_owned(),
        ));
    };
    let unknown: Vec<&str> = object
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        return Err(invalid(format!(
            "diffusion.{} is not an ACE-Step split component: the stock struct counts exactly textEncoder, textEncoder2 and vae — no clipType",
            unknown.join(", ")
        )));
    }
    if object.len() != known.len() {
        return Err(invalid(
            "the ACE-Step split recipe is exactly {textEncoder, textEncoder2, vae}".to_owned(),
        ));
    }
    for key in known {
        let name = object[key].as_str().unwrap_or_default();
        if !crate::jobs::comfy_model_name(name) || name.to_ascii_lowercase().ends_with(".gguf") {
            return Err(invalid(format!(
                "diffusion.{key} must be a safe non-GGUF ComfyUI model identifier (the stock ACE split law)"
            )));
        }
    }
    if object["textEncoder"] == object["textEncoder2"] {
        return Err(invalid(
            "diffusion.textEncoder2 must name a second, distinct encoder (jobs_music_ace refuses identical split encoders)".to_owned(),
        ));
    }
    Ok(())
}

/// The ACE arm's scalar gates, mirrored from `jobs_music_ace::validate`: the
/// blank-`style` law, the 1.0..=1000 duration range with the FAMILY latent grid
/// (whole frames of `samplesPerLatent/sampleRate` from the sheet profile — 4096 of
/// 44100 for 1.0, 1920 of 48000 for 1.5 — plus the 1.0 truncation law the stock
/// test `ace_original_duration_never_silently_loses_a_frame` walks frame by frame),
/// the 1..=10000 steps gate, the 0..=100 cfg gate, the sampler/scheduler choice
/// grammar, and the `ace{}` block re-checked over whatever tier supplied it. A
/// field no tier supplied is skipped — `complete_or_refuse` names it as open.
fn check_ace_values(
    fields: &[ResolvedField],
    profile: &defaults::MusicProfile,
) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let number = |field: &str| dial_value(fields, field).and_then(|value| value.as_f64());
    if let Some(style) = dial_value(fields, "style") {
        if style.as_str().unwrap_or_default().trim().is_empty() {
            return Err(invalid("style must not be blank: it is the music recipe's conditioning text (positivePrompt is its slot)".to_owned()));
        }
    }
    if let Some(duration) = number("maxDuration") {
        if !(1.0..=1000.0).contains(&duration) {
            return Err(invalid("Invalid maxDuration: 1.0..1000.0".to_owned()));
        }
        let frames = duration * profile.sample_rate / profile.samples_per_latent;
        if (frames - frames.round()).abs() > 1e-7 {
            return Err(invalid(format!(
                "Invalid maxDuration: use the model's native latent grid ({:.6} s frames for this row)",
                profile.samples_per_latent / profile.sample_rate
            )));
        }
        if profile.version == "1.0"
            && (duration * profile.sample_rate / 512.0 / 8.0).floor() != frames.round()
        {
            return Err(invalid(
                "Invalid maxDuration: a floating-point value truncates a latent frame".to_owned(),
            ));
        }
    }
    if number("steps").is_some_and(|steps| !(1.0..=10000.0).contains(&steps)) {
        return Err(invalid("Invalid steps: 1..10000".to_owned()));
    }
    if number("cfg").is_some_and(|cfg| !(0.0..=100.0).contains(&cfg)) {
        return Err(invalid("Invalid cfg: 0..100".to_owned()));
    }
    for key in ["sampler", "scheduler"] {
        if let Some(value) = dial_value(fields, key) {
            if !value.as_str().is_some_and(crate::jobs::safe_choice) {
                return Err(invalid(format!(
                    "Unsafe {key}: a short alphanumeric choice word"
                )));
            }
        }
    }
    if let Some(block) = dial_value(fields, "ace") {
        check_ace_block(&block)?;
    }
    Ok(())
}

/// Reads one resolver-owned slot: typed, validated, never defaulted.
fn read_slot(key: &str, value: &Value, slots: &mut Slots) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    match key {
        "checkpoint" => {
            let name = value
                .as_str()
                .ok_or_else(|| invalid("checkpoint must be a model name string".to_owned()))?;
            if !crate::jobs::comfy_model_name(name) {
                return Err(invalid(format!(
                    "checkpoint '{name}' is not a safe ComfyUI model identifier; a 12-hex library handle resolves in the queue door"
                )));
            }
            slots.checkpoint = Some(name.to_owned());
        }
        "positivePrompt" => {
            let prompt = value
                .as_str()
                .ok_or_else(|| invalid("positivePrompt must be a string".to_owned()))?;
            if prompt.encode_utf16().count() > 16_384 || prompt.contains('\0') {
                return Err(invalid(
                    "positivePrompt: maximum 16384 UTF-16 units, no NUL".to_owned(),
                ));
            }
            slots.positive_prompt = Some(prompt.to_owned());
        }
        "outputPrefix" => {
            let prefix = value
                .as_str()
                .ok_or_else(|| invalid("outputPrefix must be a string".to_owned()))?;
            if !crate::jobs::safe_output_prefix(prefix) {
                return Err(invalid(
                    "outputPrefix must be bounded ASCII path segments, no traversal".to_owned(),
                ));
            }
            slots.output_prefix = Some(prefix.to_owned());
        }
        "diffusion" => {
            check_diffusion_shape(value)?;
            slots.diffusion = Some(value.clone());
        }
        other => unreachable!("SLOT_KEYS holds only the four resolver slots: {other}"),
    }
    Ok(())
}

/// compile's structural law for the split-loader recipe (3..=5 known keys, named
/// components, a safe clip type).
fn check_diffusion_shape(value: &Value) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let Some(object) = value.as_object() else {
        return Err(invalid(
            "diffusion must be {textEncoder, clipType, vae} plus optional textEncoder2/family"
                .to_owned(),
        ));
    };
    let known = ["textEncoder", "textEncoder2", "clipType", "vae", "family"];
    if !(3..=5).contains(&object.len()) || object.keys().any(|key| !known.contains(&key.as_str())) {
        return Err(invalid(
            "diffusion must be {textEncoder, clipType, vae} plus optional textEncoder2/family"
                .to_owned(),
        ));
    }
    for key in ["textEncoder", "vae"] {
        if !object[key]
            .as_str()
            .is_some_and(crate::jobs::comfy_model_name)
        {
            return Err(invalid(format!(
                "diffusion.{key} must be a safe ComfyUI model identifier"
            )));
        }
    }
    if !object["clipType"]
        .as_str()
        .is_some_and(crate::jobs::safe_choice)
    {
        return Err(invalid(
            "diffusion.clipType must be a safe choice word".to_owned(),
        ));
    }
    if let Some(second) = object.get("textEncoder2") {
        if !second.as_str().is_some_and(crate::jobs::comfy_model_name)
            || second == &object["textEncoder"]
        {
            return Err(invalid(
                "diffusion.textEncoder2 must be a distinct safe model identifier".to_owned(),
            ));
        }
    }
    if let Some(family) = object.get("family") {
        if !family.as_str().is_some_and(crate::jobs::safe_choice) {
            return Err(invalid(
                "diffusion.family must be a safe choice word".to_owned(),
            ));
        }
    }
    Ok(())
}

/// Shape checks for the pass-through keys this plane does not interpret. Value ranges and
/// the backend model allowlists stay with `compile`/`runnable::check`; only the pairing
/// laws and the identifier grammars that would otherwise produce a confusing compile
/// refusal are checked here. `pub(crate)` because the E16 fold runs the `loras` arm of
/// this same wall before it appends the `--lora` shorthand to a structured bag
/// (LEG AF2-M18c): one law, one home, no drift between the fold and the fill.
pub(crate) fn check_passthrough_shape(key: &str, value: &Value) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    match key {
        "inputImage" | "inputLayers" => {
            if key == "inputImage" {
                if !value.as_str().is_some_and(crate::jobs::model_name) {
                    return Err(invalid(
                        "inputImage must name an uploaded input image (this app's upload plane)"
                            .to_owned(),
                    ));
                }
                return Ok(());
            }
            let layers = value.as_array().ok_or_else(|| {
                invalid("inputLayers must be an array of 1..4 {image,x,y,width,height}".to_owned())
            })?;
            if layers.is_empty()
                || layers.len() > 4
                || layers.iter().any(|layer| {
                    layer.as_object().is_none_or(|object| object.len() != 5)
                        || !layer["image"].as_str().is_some_and(crate::jobs::model_name)
                        // The numeric mirror of compile's layer law (jobs.rs:549):
                        // x/y bounded by 8192, width/height 1..=8192.
                        || ["x", "y", "width", "height"].iter().any(|key| {
                            !layer[*key].as_u64().is_some_and(|n| {
                                n <= crate::jobs::MAX_CANVAS_EDGE
                                    && (n > 0 || *key == "x" || *key == "y")
                            })
                        })
                })
            {
                return Err(invalid(
                    "inputLayers must be 1..4 objects of {image,x,y,width,height} with x/y bounded by 8192 and width/height in 1..=8192"
                        .to_owned(),
                ));
            }
        }
        "inpaintCrop" => {
            // The numeric mirror of compile's crop law (jobs.rs:520-536): exactly
            // six keys, the source rectangle bounded by 8192, and the model-aligned
            // target edges on the 8..=8192 canvas grid under the 16.7M product.
            // The mask pairing and the rectangle's containment in the merged source
            // edges stay `check_pairing_laws`' (they need the ladder), not restated.
            let Some(object) = value.as_object() else {
                return Err(invalid(
                    "inpaintCrop needs {x,y,width,height,targetWidth,targetHeight}".to_owned(),
                ));
            };
            let keys = ["x", "y", "width", "height", "targetWidth", "targetHeight"];
            let number = |key: &str| object.get(key).and_then(Value::as_u64);
            let inside = object.len() == keys.len()
                && !object.keys().any(|key| !keys.contains(&key.as_str()))
                && keys.iter().all(|key| {
                    let positive = *key != "x" && *key != "y";
                    number(key)
                        .is_some_and(|n| n <= crate::jobs::MAX_CANVAS_EDGE && (!positive || n > 0))
                })
                && ["targetWidth", "targetHeight"]
                    .iter()
                    .all(|key| number(key).is_some_and(crate::jobs::canvas_edge_ok))
                && number("targetWidth")
                    .zip(number("targetHeight"))
                    .is_some_and(|(w, h)| crate::jobs::canvas_pixels_ok(w, h));
            if !inside {
                return Err(invalid(
                    "inpaintCrop: a bounded source rectangle and a model-aligned 8..=8192 target under the 16.7M pixel ceiling, with inputMask"
                        .to_owned(),
                ));
            }
        }
        "inputMask" => {
            if !value.as_str().is_some_and(crate::jobs::mask_name) {
                return Err(invalid(
                    "inputMask must name a mask uploaded into deas-masks/".to_owned(),
                ));
            }
        }
        "regions" => {
            // The door mirror of compile's closed row grammar (jobs.rs, PR13 stage 1):
            // 1..8 entries, each with EXACTLY one locator (mask placement OR area
            // rectangle), a non-empty prompt, and the optional weight/order. The slot
            // form is NOT a seat of this wall: the e16 resolver rewrites it to a
            // placement BEFORE fill runs (one home, one grammar), so a slot string
            // reaching here is the malformed-form refusal the inputMask arm gives.
            // The H3 pairing stays `check_pairing_laws` (it reads the whole row), as
            // does the slot resolution (it needs the ledger).
            let entries = value.as_array().ok_or_else(|| {
                invalid(
                    "regions must be an array of 1..8 {mask|area, prompt, weight?, order?, style?} entries"
                        .to_owned(),
                )
            })?;
            if entries.is_empty() || entries.len() > crate::jobs::MAX_REGIONS {
                return Err(invalid(format!(
                    "regions must hold 1..={} entries",
                    crate::jobs::MAX_REGIONS
                )));
            }
            // Red-team C1 — the invoke weight cap is ROW-LEVEL: the row mechanism below
            // routes EVERY entry through the invoke arm when ANY entry says "invoke",
            // so the fp16-overflow cap binds EVERY entry's weight. Computed once here.
            let row_has_invoke = entries
                .iter()
                .any(|entry| entry.get("style").and_then(Value::as_str) == Some("invoke"));
            for (index, entry) in entries.iter().enumerate() {
                let Some(object) = entry.as_object() else {
                    return Err(invalid(format!(
                        "regions[{index}] must be an object {{mask|area, prompt, weight?, order?, style?}}"
                    )));
                };
                if !object.keys().all(|key| {
                    ["mask", "area", "prompt", "weight", "order", "style"].contains(&key.as_str())
                }) {
                    return Err(invalid(format!(
                        "regions[{index}] carries an unknown key; the closed set is mask|area (exactly one), prompt, weight?, order?, style?"
                    )));
                }
                let has_mask = object.contains_key("mask");
                let has_area = object.contains_key("area");
                if has_mask == has_area {
                    return Err(invalid(format!(
                        "regions[{index}] needs exactly one locator: mask or area, never both and never neither"
                    )));
                }
                if has_mask && !object["mask"].as_str().is_some_and(crate::jobs::mask_name) {
                    return Err(invalid(format!(
                        "regions[{index}].mask must name a mask uploaded into deas-masks/"
                    )));
                }
                if let Some(area) = object.get("area") {
                    let rectangle = area.as_object().ok_or_else(|| {
                        invalid(format!(
                            "regions[{index}].area must be {{x,y,width,height}} fractions 0..1"
                        ))
                    })?;
                    let edges_ok = rectangle.len() == 4
                        && ["x", "y", "width", "height"].iter().all(|key| {
                            rectangle
                                .get(*key)
                                .and_then(Value::as_f64)
                                .is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n))
                        });
                    // Every edge is a finite fraction 0..1 (`.get` — a missing edge is a
                    // refusal, never a panic); THEN the bounds: width/height > 0 and the
                    // sums within 1. Same law, same order as compile's.
                    let bounds_ok = ["width", "height"].iter().all(|key| {
                        rectangle
                            .get(*key)
                            .and_then(Value::as_f64)
                            .is_some_and(|n| n > 0.0)
                    }) && rectangle
                        .get("x")
                        .and_then(Value::as_f64)
                        .zip(rectangle.get("width").and_then(Value::as_f64))
                        .is_some_and(|(x, w)| x + w <= 1.0)
                        && rectangle
                            .get("y")
                            .and_then(Value::as_f64)
                            .zip(rectangle.get("height").and_then(Value::as_f64))
                            .is_some_and(|(y, h)| y + h <= 1.0);
                    if !edges_ok || !bounds_ok {
                        return Err(invalid(format!(
                            "regions[{index}].area needs {{x,y,width,height}} as finite fractions 0..1 with width/height > 0 and x+width, y+height within 1"
                        )));
                    }
                }
                match object.get("prompt") {
                    Some(prompt)
                        if prompt.as_str().is_some_and(|text| {
                            !text.is_empty()
                                && text.encode_utf16().count() <= 16384
                                && !text.contains('\0')
                        }) => {}
                    _ => {
                        return Err(invalid(format!(
                            "regions[{index}].prompt must be a non-empty string of at most 16384 UTF-16 units without NUL"
                        )));
                    }
                }
                if let Some(weight) = object.get("weight") {
                    if !weight
                        .as_f64()
                        .is_some_and(|n| n.is_finite() && (0.0..=10.0).contains(&n))
                    {
                        return Err(invalid(format!(
                            "regions[{index}].weight must be a finite number 0..=10"
                        )));
                    }
                }
                if let Some(order) = object.get("order") {
                    if order.as_u64().is_none() {
                        return Err(invalid(format!(
                            "regions[{index}].order must be an integer >= 0 (a tie-break only)"
                        )));
                    }
                }
                // PR13 stage 2 leg A — the per-entry `style` mirror of compile's laws: the
                // closed vocabulary, the mask-shaped law (an area locator beside "invoke"
                // refuses HERE, at the door, before any card is bought) and the leg B
                // measured weight cap (INVOKE_WEIGHT_CAP — the same refusal, same posture).
                if let Some(style) = object.get("style") {
                    match style.as_str() {
                        Some("stock") | Some("invoke") => {}
                        _ => {
                            return Err(invalid(format!(
                                "regions[{index}].style must be \"stock\" or \"invoke\""
                            )));
                        }
                    }
                    if style.as_str() == Some("invoke") && has_area {
                        return Err(invalid(format!(
                            "regions[{index}]: style \"invoke\" is mask-shaped - area locators stay stock-only"
                        )));
                    }
                }
                // The cap fires ROW-LEVEL (red-team C1): the row's mechanism routes every
                // entry through the invoke arm when any entry says "invoke", so the cap
                // binds every entry's weight. The weight law above already refused
                // anything outside 0..=10, so a weight reaching here is finite and in
                // range; the cap refuses the measured fp16-overflow band BY NAME (never
                // a silent clamp).
                if row_has_invoke {
                    if let Some(weight) = object.get("weight") {
                        if weight
                            .as_f64()
                            .is_some_and(|n| n > crate::jobs::INVOKE_WEIGHT_CAP)
                        {
                            let own_invoke =
                                object.get("style").and_then(Value::as_str) == Some("invoke");
                            return Err(invalid(format!(
                                "regions[{index}].weight: style \"invoke\" caps weight at {:.1} - above it the model's fp16 activations overflow and the row renders black (measured){}",
                                crate::jobs::INVOKE_WEIGHT_CAP,
                                if own_invoke {
                                    "; use style \"stock\" for stronger regional blending (weight up to 10)"
                                } else {
                                    "; the row's invoke arm routes EVERY entry through the invoke node, so this cap binds it too - the whole row must go stock to carry a heavier weight"
                                }
                            )));
                        }
                    }
                }
            }
            // PR13 stage 2 leg A — the row is ONE mechanism: an explicit "stock" beside an
            // "invoke" refuses (the mirror of compile's mixed-row law).
            let has_invoke = row_has_invoke;
            let has_explicit_stock = entries
                .iter()
                .any(|entry| entry.get("style").and_then(Value::as_str) == Some("stock"));
            if has_invoke && has_explicit_stock {
                return Err(invalid(
                    "regions: style is per-row in this build - an explicit \"stock\" entry beside an \"invoke\" entry refuses; give the whole row one style".to_owned(),
                ));
            }
        }
        "upscaleModel" => {
            if !value.as_str().is_some_and(crate::jobs::comfy_model_name) {
                return Err(invalid(
                    "upscaleModel must be a listed upscale model name".to_owned(),
                ));
            }
        }
        "inputResize" => {
            // The door mirror of compile's closed-shape law (jobs.rs:1266-1292) — the
            // same closed set: {width, height, crop} with `pad` optional, crop
            // `center`|`disabled`, foreign keys refused. A malformed block used to queue
            // and die at compile AFTER the cycle bought the card; it answers here with
            // the accepted shape named. The padding-sum-equals-output law needs the
            // ladder and stays `check_pairing_laws`' (it reads the whole row), as do the
            // target's canvas bounds there.
            let Some(object) = value.as_object() else {
                return Err(invalid(
                    "inputResize needs {width,height,crop,pad?}: crop is center|disabled, width/height integers 8..=8192 aligned to 8".to_owned(),
                ));
            };
            // The same predicate compile's `aligned` applies (finite, in range, aligned).
            let aligned = |v: Option<&Value>, min: f64| {
                v.and_then(Value::as_f64)
                    .is_some_and(|n| n.is_finite() && n >= min && n <= 8192.0 && n % 8.0 == 0.0)
            };
            let shape_ok = (3..=4).contains(&object.len())
                && !object
                    .keys()
                    .any(|k| !["width", "height", "crop", "pad"].contains(&k.as_str()))
                && object.contains_key("width")
                && object.contains_key("height")
                && object["crop"]
                    .as_str()
                    .is_some_and(|c| ["center", "disabled"].contains(&c))
                && aligned(object.get("width"), 8.0)
                && aligned(object.get("height"), 8.0);
            let pad_ok = match object.get("pad") {
                None => true,
                Some(pad) => {
                    let sides = ["left", "right", "top", "bottom"];
                    pad.as_object().is_some_and(|o| {
                        o.len() == 4
                            && !o.keys().any(|k| !sides.contains(&k.as_str()))
                            && sides.iter().all(|k| aligned(o.get(*k), 0.0))
                    })
                }
            };
            if !shape_ok || !pad_ok {
                return Err(invalid(
                    "inputResize needs {width,height,crop,pad?}: crop is center|disabled, width/height integers 8..=8192 aligned to 8, pad is {left,right,top,bottom} each 0..=8192 aligned to 8".to_owned(),
                ));
            }
        }
        "loras" => {
            let loras = value
                .as_array()
                .ok_or_else(|| invalid("loras must be an array of {name, strength}".to_owned()))?;
            if loras.len() > crate::jobs::MAX_RUN_LORAS
                || loras.iter().any(|lora| {
                    lora.as_object().is_none_or(|object| {
                        !(object.len() == 2
                            || (object.len() == 3
                                && object
                                    .keys()
                                    .all(|k| matches!(k.as_str(), "name" | "strength" | "target"))
                                && object.get("target").is_some_and(Value::is_string)))
                    }) || !lora["name"]
                        .as_str()
                        .is_some_and(crate::jobs::comfy_model_name)
                        || !lora["strength"].as_f64().is_some_and(finite)
                })
            {
                return Err(invalid(format!(
                    "loras must be at most {} {{name, strength, optional target slot}} pairs",
                    crate::jobs::MAX_RUN_LORAS
                )));
            }
            for lora in loras {
                if let Some(name) = lora["name"].as_str() {
                    // LORA FAMILY ROUTING (owner ruling 2026-11-22): a LoRA may ride as a
                    // reference instead of a file name - the 12-hex library handle or the
                    // full 64-hex fingerprint. Both are sha256-based identity words that
                    // resolve against the scan index (resolver::find_entries), so the
                    // safetensors-extension law cannot see them; the index itself only
                    // ever records safetensors LoRAs under those digests. A dotted name
                    // still rides the format wall unchanged.
                    if crate::agent_api::resolver::is_handle(name)
                        || crate::agent_api::resolver::is_sha256(name)
                    {
                        continue;
                    }
                    crate::jobs::validate_lora_format(name).map_err(invalid)?;
                }
            }
        }
        "sigmas" | "lyingSigma" => {
            if key == "sigmas" && !value.is_array() {
                return Err(invalid(
                    "sigmas must be a steps+1 descending schedule ending at 0".to_owned(),
                ));
            }
        }
        "refine" => {
            let Some(object) = value.as_object() else {
                return Err(invalid(
                    "refine must be {width, height, denoise} plus optional upscaleModel/sigmas/tiled"
                        .to_owned(),
                ));
            };
            let known = [
                "width",
                "height",
                "denoise",
                "upscaleModel",
                "sigmas",
                "tiled",
            ];
            if object.keys().any(|key| !known.contains(&key.as_str())) {
                return Err(invalid(
                    "refine keys are width, height, denoise, upscaleModel, sigmas, tiled"
                        .to_owned(),
                ));
            }
            if !object["width"].is_number() || !object["height"].is_number() {
                return Err(invalid("refine needs aligned width and height".to_owned()));
            }
            // The refine pass renders its own canvas: the stock edges and the pixel
            // product (`jobs::valid_refine`, jobs.rs:1457) are mirrored HERE, so an
            // oversized refine block never reaches the spool (the door's rule: what
            // compile will refuse, the door refuses first).
            for field in ["width", "height"] {
                let edge = object[field]
                    .as_f64()
                    .filter(|edge| edge.fract() == 0.0)
                    .map(|edge| {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        {
                            edge as u64
                        }
                    });
                if !edge.is_some_and(crate::jobs::canvas_edge_ok) {
                    return Err(invalid(format!(
                        "refine.{field} must be an integer 8..=8192 aligned to 8 (the stock canvas law)"
                    )));
                }
            }
            let (rw, rh) = (
                object["width"].as_f64().unwrap_or(0.0) as u64,
                object["height"].as_f64().unwrap_or(0.0) as u64,
            );
            if !crate::jobs::canvas_pixels_ok(rw, rh) {
                return Err(invalid(
                    "the refine canvas exceeds the 16.7M pixel ceiling (the stock canvas law)"
                        .to_owned(),
                ));
            }
            if !object["denoise"]
                .as_f64()
                .is_some_and(|value| finite(value) && value > 0.0 && value <= 1.0)
            {
                return Err(invalid("refine.denoise must be in (0, 1]".to_owned()));
            }
            if let Some(model) = object.get("upscaleModel") {
                if !model.as_str().is_some_and(crate::jobs::comfy_model_name) {
                    return Err(invalid(
                        "refine.upscaleModel must be a listed upscale model name".to_owned(),
                    ));
                }
            }
            // Behind the door's own narrower sentences sits the compiler's whole VALUE law
            // (`jobs::valid_refine`), asked here so a block cannot be accepted at the write and
            // then refused at PREPARE. What the mirror above does not cover is `tiled` (the live
            // trap: `tiled: true` was stored, queued and only died at PREPARE; the node wants
            // `{tileWidth, tileHeight, overlap}` aligned to 8 with the overlap below the tile)
            // and the shape of a `sigmas` schedule inside the block. `first_sigmas` is read from
            // the block itself because this call carries no row; pairing that schedule against
            // the row's own is the pairing wall below (`jobs.rs:1927`).
            if !crate::jobs::valid_refine(value, object.contains_key("sigmas")) {
                return Err(invalid(REFINE_VALUE_LAW.to_owned()));
            }
        }
        "componentOverrides" => {
            let slots = ["textEncoders", "vaes", "audioVaes", "textProjections"];
            let object = value.as_object().ok_or_else(|| {
                invalid("componentOverrides needs four explicit slot booleans".to_owned())
            })?;
            if object.len() != slots.len() || slots.iter().any(|slot| !value[*slot].is_boolean()) {
                return Err(invalid(
                    "componentOverrides needs exactly four slot booleans".to_owned(),
                ));
            }
        }
        "imageReference" => {
            let Some(object) = value.as_object() else {
                return Err(invalid(
                    "imageReference needs {visionModel, images: [{image, strength}] x 1..4}"
                        .to_owned(),
                ));
            };
            if object.len() != 2
                || !object["visionModel"]
                    .as_str()
                    .is_some_and(crate::jobs::comfy_model_name)
                || !object["images"]
                    .as_array()
                    .is_some_and(|images| !images.is_empty() && images.len() <= 4)
            {
                return Err(invalid(
                    "imageReference needs {visionModel, images: [{image, strength}] x 1..4}"
                        .to_owned(),
                ));
            }
        }
        "nativeImageReference" => {
            let Some(object) = value.as_object() else {
                return Err(invalid(
                    "nativeImageReference needs {method, images}".to_owned(),
                ));
            };
            // MD-12: the stock compile additionally admits `resolution` (integer 0..4096, the
            // node's own min/max) on qwen-image-2.1 rows; the door mirrors that key law so a bad
            // bag dies here instead of after a cycle.
            let shape = object.len() == 2
                || (object.len() == 3
                    && object.contains_key("resolution")
                    && object["method"] == "qwen-image-2.1"
                    && object["resolution"].as_u64().is_some_and(|n| n <= 4096));
            if !shape || !object["method"].is_string() {
                return Err(invalid(
                    "nativeImageReference needs {method, images} (plus an optional integer resolution 0..4096 on qwen-image-2.1 rows)".to_owned(),
                ));
            }
        }
        // `rtxPost` is the direct-law case: the TVE/video arm already owns this exact stage
        // table (`jobs_video_post::validate_rtx`, the same object `videoPost.rtx` carries), so
        // the door calls it with the still's key word rather than restating the tiers.
        "multiPass" => {
            if !crate::jobs_multi_pass::valid(value, value.get("sigmas").is_some()) {
                return Err(invalid(crate::jobs_multi_pass::LAW.to_owned()));
            }
        }
        "rtxPost" => {
            crate::jobs_video_post::validate_rtx(value, "rtxPost").map_err(invalid)?;
        }
        // maskBlur, inpaintCrop, h3Edit, faceRefine, skipLayers, latentUpscale and
        // wildcard carry value laws the stock compiler owns; the numeric canvas mirrors
        // for refine, inpaintCrop and inputLayers live beside the grammars below, and
        // the pairing laws are enforced in `check_pairing_laws`.
        // (`inputResize` no longer falls here: its closed shape has its own arm above.)
        _ => {}
    }
    Ok(())
}

/// compile's seed ceiling: JSON-safe integers (`2^53 - 1`).
const MAX_SEED: u64 = 9_007_199_254_740_991;

/// Draws a fresh seed in the stock domain (`0..2^32`, the Workbench's `randomSeed()`).
///
/// The randomness comes from a dependency this crate already ships — `uuid` v4 is a v4
/// (random) UUID, and its first four bytes carry no version or variant bits. No new crate.
fn draw_seed() -> u64 {
    let raw = uuid::Uuid::new_v4();
    let bytes = raw.as_bytes();
    u64::from(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// A number that survives compile's `as_f64()` range checks.
fn finite(value: f64) -> bool {
    value.is_finite()
}

/// The door-side half of the stock image arm's canvas law (LEG M13). The law home is
/// `jobs::compile`'s numeric table (jobs.rs:857-868): `width` and `height` are integers
/// in 8..=8192 aligned to 8, and the pixel product stays at or under 16,777,216 (the
/// floor was raised from the historical 64 to the true latent-grid floor, 8: one latent
/// cell; 1x1 cannot exist on the grid, so 8 is as low as the arms can render). The
/// video arm has mirrored its own grid law since M9c (`check_video_ranges`); the image
/// arm left this to compile alone, so a partial body carrying an off-grid width queued
/// green at the door and died only at the drain. Half-override stays legal — the flat
/// intent is per-field, exactly like stock: a width-only body merges with the ladder's
/// height, and the MERGED pair is what both walls measure.
fn check_image_canvas(plan: &IntentPlan) -> Result<(), ApiError> {
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let edges = ["width", "height"].map(|field| {
        plan.dial(field)
            .and_then(|value| value.as_f64())
            .filter(|value| value.fract() == 0.0)
            .map(|value| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    value as u64
                }
            })
    });
    // Beside `inpaintCrop` the pair is the source picture's own size (any), not a render canvas.
    let cropped = plan.extras.contains_key("inpaintCrop");
    for (index, field) in ["width", "height"].into_iter().enumerate() {
        let Some(edge) = edges[index] else {
            return Err(invalid(format!(
                "{field} must be an integer 8..=8192 aligned to 8; supply it in the dials block or the sheet"
            )));
        };
        if !(8..=8192).contains(&edge) || (!cropped && edge % 8 != 0) {
            return Err(invalid(format!(
                "{field} {edge} must be an integer 8..=8192 aligned to 8 (the stock canvas law)"
            )));
        }
    }
    // The family half of the law (PLAN D-15), over the SAME grid compile consults: the
    // model's own canvas grid from the family plugin. An anima (16-grid) width of 24
    // clears the 8-cell alignment and would be padded inside the model at the drain, so
    // the door refuses it here — the row never reaches the spool.
    let grid = crate::model_families::canvas_grid(Some(plan.family.as_str()));
    if !cropped && grid > crate::jobs::LATENT_GRID {
        for (index, field) in ["width", "height"].into_iter().enumerate() {
            if let Some(problem) = edges[index]
                .and_then(|edge| crate::jobs::family_grid_refusal(field, edge, grid, &plan.family))
            {
                return Err(invalid(format!(
                    "{problem}; the dials block or the defaults sheet must name a {grid}-multiple for this family"
                )));
            }
        }
    }
    let (width, height) = (
        edges[0].expect("gated above"),
        edges[1].expect("gated above"),
    );
    if width * height > 16_777_216 {
        return Err(invalid(
            "the image canvas exceeds the 16.7M pixel ceiling (the stock canvas law)".to_owned(),
        ));
    }
    Ok(())
}

/// Read only the head window of a file (the header-dimension laws never decode a
/// body); `None` when the file is absent or unreadable.
fn read_head_bytes(path: &std::path::Path, limit: usize) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).ok()?;
    let mut buffer = vec![0u8; limit];
    let read = file.read(&mut buffer).ok()?;
    buffer.truncate(read);
    Some(buffer)
}

/// The intent's merged edge (the source extent compile measures `inpaintCrop`
/// against); 8193 when the dial is absent, mirroring compile's `unwrap_or(8193)`.
fn plan_source_edge(plan: &IntentPlan, field: &str) -> u64 {
    plan.dial(field)
        .and_then(|edge| edge.as_u64())
        .unwrap_or(8193)
}

/// The latent-upscale RESULT-canvas law at the door: the stock compiler sizes the
/// post-upscale canvas from the merged dials (`jobs_video::latent_upscale_size`:
/// ltx-2 doubles, minimax-h3 scales on its 32-px grid, Hi-Res Regenerate picks a
/// pinned target grid) and refuses an over-canvas result only at compile
/// (`jobs_video::validate_latent_upscale`, jobs_video.rs:515). The door calls the
/// SAME stock size function over the merged dial pair, so the effective canvas is
/// computed identically on both walls and an over-canvas row never queues.
fn check_latent_upscale_canvas(
    family: &str,
    fields: &[ResolvedField],
    extras: &Map<String, Value>,
) -> Result<(), ApiError> {
    let Some(upscale) = extras.get("latentUpscale") else {
        return Ok(());
    };
    let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
    let probe = json!({
        "family": family,
        "width": dial_value(fields, "width").unwrap_or(Value::Null),
        "height": dial_value(fields, "height").unwrap_or(Value::Null),
        "latentUpscale": upscale,
    });
    let (width, height) = crate::jobs_video::latent_upscale_size(&probe);
    if width > crate::jobs::MAX_CANVAS_EDGE
        || height > crate::jobs::MAX_CANVAS_EDGE
        || !crate::jobs::canvas_pixels_ok(width, height)
    {
        return Err(invalid(format!(
            "latentUpscale produces an {width}x{height} effective canvas; edges must stay 8..=8192 and the product at or under 16.7M pixels (the stock latentUpscale canvas law)"
        )));
    }
    Ok(())
}

/// The door mirror of `exact_size::validate`: the saved size is cut from the row's own canvas.
fn check_exact_size(fields: &[ResolvedField], extras: &Map<String, Value>) -> Result<(), ApiError> {
    let Some(exact) = extras.get("exactSize") else {
        return Ok(());
    };
    let probe = json!({
        "recipeId": VIDEO_RECIPE_ID,
        "width": dial_value(fields, "width").unwrap_or(Value::Null),
        "height": dial_value(fields, "height").unwrap_or(Value::Null),
        "exactSize": exact,
    });
    crate::exact_size::validate(&probe)
        .map_err(|law| ApiError::new(ErrorKind::BodyInvalid).with_hint(law))
}

/// The door mirror of the family canvas grid (PLAN D-15): the same eight canvas fields
/// `jobs::compile` walks (`jobs::canvas_fields`), the same grid from the same family
/// plugin, and the same refusal word — reached here for the canvas values that arrive as
/// extras (the refine pass's own canvas, an explicit input resize, an inpaint crop
/// target), while the dial pair is gated by [`check_image_canvas`]. A family declaring no
/// grid (music/SAM) answers the latent floor and the walk is inert: never an invented
/// constraint.
fn check_family_grid(family: &str, extras: &Map<String, Value>) -> Result<(), ApiError> {
    let grid = crate::model_families::canvas_grid(Some(family));
    if grid <= crate::jobs::LATENT_GRID {
        return Ok(());
    }
    let probe = Value::Object(extras.clone());
    for (field, edge) in crate::jobs::canvas_fields(&probe) {
        if let Some(problem) =
            edge.and_then(|edge| crate::jobs::family_grid_refusal(field, edge, grid, family))
        {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint(format!("{problem} (the family canvas grid)")));
        }
    }
    Ok(())
}

/// The mode and family pairing laws, evaluated over exactly the keys the flat intent will
/// carry, so a plan this plane calls complete cannot trip compile's shape refusals.
/// The arm predicate has ONE home (`jobs::h3_ref2img_engaged`): the door's denoise pin, every law below
/// and the compiler's dispatch can never disagree about which arm a row asked for. The refusal prose is
/// in ONE home each, in named declarations, so the source-lift pin
/// (`the_ref2img_refusal_words_are_lifted_from_the_production_source`) can grep it: the door and the
/// stock compiler must tell the same story, and a row's hint is the only diagnosis a bot gets.
const H3_REF2IMG_ROWS_LAW: &str = "the stock picture-edit node has no reference lane: RefMod latents are loaded only by MiniMaxH3Director, so h3Edit.ref2img must be true to carry them";
const H3_REF2IMG_AUDIO_LAW: &str =
    "travels with h3Edit.ref2img: a listed ComfyUI model name for the Director guide's audio VAE";
const H3_REF2IMG_AUDIO_ORPHAN_LAW: &str = "travels with h3Edit.ref2img: it is the Director's component, and the stock picture-edit arm has no audio VAE to load";
const H3_REF2IMG_SHAPE_LAW: &str = "is a JSON boolean: true engages the Director still arm (its RefMod lane and a free canvas at the requested width/height), false or absent stays the stock picture-edit arm";
const H3_REF2IMG_ROWS_SHAPE_LAW: &str =
    "is an array of {slot, name, strength, description?} rows, or absent entirely";

fn check_pairing_laws(
    plan: &IntentPlan,
    input_root: Option<&std::path::Path>,
) -> Result<(), ApiError> {
    let extras = &plan.extras;
    let has = |key: &str| extras.contains_key(key);
    let clip_type = plan
        .slots
        .diffusion
        .as_ref()
        .and_then(|diffusion| diffusion.get("clipType"))
        .and_then(Value::as_str);
    let refusal = |key: &str, law: &str| {
        ApiError::new(ErrorKind::ModeUnsupported).with_hint(format!("'{key}': {law}"))
    };

    // `inputImage` and `denoise` are a pair, present together or absent together.
    let denoise = plan.dial("denoise");
    if has("inputImage") != denoise.is_some() {
        return Err(refusal(
            "inputImage",
            "the stock compiler requires inputImage and denoise together; the ladder supplied one without the other",
        ));
    }

    // PR13 stage 1 — the H3 law, mirrored from compile: regions ride the image
    // conditioning legs (KSampler/CFGGuider); the H3 arms route conditioning through
    // their own nodes, where a region mask is a plausible SILENT NO-OP (the design
    // §5(b) H3 trap). The compile mirror refuses the pair by name before any graph
    // is built; the door answers it here so the row never spends a cycle to die.
    if has("regions") && has("h3Edit") {
        return Err(refusal(
            "regions",
            "the MiniMax H3 arms route conditioning through their own nodes, where a region mask is a silent no-op; regions ride the image families only",
        ));
    }

    // The i2i canvas law (P3): an unresized, uncropped `inputImage` encodes at the
    // SOURCE's own dims (`LoadImage` -> `VAEEncode`, jobs.rs:1111-1127), so legal
    // dials do not bound the canvas. The door reads the placed file's header dims
    // (the same parse the uploads pixel law uses) and applies the canvas law; the
    // compile mirror is `jobs::check_input_canvas`. Inert when the root is unknown,
    // the source is a bracketed stock one, `inputResize`/`inpaintCrop` govern the
    // canvas, or the file/header cannot be read — the existing grammar laws keep
    // refusing a non-image or absent placement there.
    if let (Some(root), Some(name)) = (input_root, extras.get("inputImage").and_then(Value::as_str))
    {
        let governs_encode = !name.contains('[')
            && !has("inputResize")
            && !has("inpaintCrop")
            && crate::jobs::model_name(name);
        if governs_encode {
            let head = read_head_bytes(&root.join(name), 64);
            if let Some((width, height)) = head.as_deref().and_then(crate::jobs::image_header_dims)
            {
                let invalid = |hint: String| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint);
                for (field, edge) in [("width", width), ("height", height)] {
                    if !crate::jobs::canvas_edge_ok(edge) {
                        return Err(invalid(format!(
                            "inputImage reads {width}x{height}: i2i renders at the INPUT's own dims, and the canvas law is 8..=8192 aligned to 8 on {field} (the stock canvas law)",
                        )));
                    }
                }
                if !crate::jobs::canvas_pixels_ok(width, height) {
                    return Err(invalid(format!(
                        "inputImage reads {width}x{height}: i2i renders at the INPUT's own dims, and the 16.7M pixel product is the canvas law (the stock pixel limit)",
                    )));
                }
            }
        }
    }

    // `inputMask` is a mask for an UNRESIZED inputImage; mask legs hang off it.
    for key in ["inputMask", "maskBlur", "inpaintCrop"] {
        if has(key) && (!has("inputImage") || has("inputResize")) {
            return Err(refusal(
                key,
                "needs an inputImage with no inputResize (a mask paints at the source's own size)",
            ));
        }
    }
    // `inpaintCrop`'s source rectangle stays inside the merged source edges — the
    // half of compile's crop law (jobs.rs:526-527) that needs the ladder; the key
    // and canvas numerics ride `check_passthrough_shape`.
    if let Some(crop) = extras.get("inpaintCrop") {
        let extent = |offset: &str, size: &str, edge: &str| {
            crop[offset]
                .as_u64()
                .zip(crop[size].as_u64())
                .is_some_and(|(start, span)| start + span <= plan_source_edge(plan, edge))
        };
        if !extent("x", "width", "width") || !extent("y", "height", "height") {
            return Err(refusal(
                "inpaintCrop",
                "its source rectangle (x+width, y+height) must stay inside the intent's width and height",
            ));
        }
    }
    if has("maskBlur") {
        let edges =
            ["width", "height"].map(|field| plan.dial(field).and_then(|value| value.as_u64()));
        let inside = match (edges[0], edges[1]) {
            (Some(width), Some(height)) => extras["maskBlur"]
                .as_u64()
                .is_some_and(|blur| blur <= 31 && blur < width.min(height)),
            _ => false,
        };
        if !inside {
            return Err(refusal(
                "maskBlur",
                "integer 0..31 smaller than the source edges, with inputMask",
            ));
        }
    }
    // `upscaleModel` is a resize-and-upscale leg (the `upscale` mode's own shape).
    if has("upscaleModel") && !has("inputResize") {
        return Err(refusal("upscaleModel", "needs inputResize beside it"));
    }
    // `inputResize` plus its padding equals the output dimensions, exactly as compile demands.
    if let Some(resize) = extras.get("inputResize") {
        let padding = |keys: [&str; 2]| {
            keys.map(|key| {
                resize
                    .get("pad")
                    .and_then(|pad| pad[key].as_u64())
                    .unwrap_or(0)
            })
            .iter()
            .sum::<u64>()
        };
        let matches = |field: &str, resize_key: &str, pad_keys: [&str; 2]| {
            resize[resize_key]
                .as_u64()
                .zip(plan.dial(field).and_then(|value| value.as_u64()))
                .is_some_and(|(resized, edge)| resized + padding(pad_keys) == edge)
        };
        if !matches("width", "width", ["left", "right"])
            || !matches("height", "height", ["top", "bottom"])
        {
            return Err(refusal(
                "inputResize",
                "its width/height plus padding must equal the intent's width and height",
            ));
        }
        // The resize TARGET obeys the canvas law too (compile admits an aligned
        // 8..=8192 target, jobs.rs:882; the merged output pair already rides the
        // door's canvas gate, so what this wall adds is the target's own bounds).
        for field in ["width", "height"] {
            if !resize[field]
                .as_u64()
                .is_some_and(crate::jobs::canvas_edge_ok)
            {
                return Err(refusal(
                    "inputResize",
                    "its width/height must be integers 8..=8192 aligned to 8 (the stock canvas law)",
                ));
            }
        }
        if !crate::jobs::canvas_pixels_ok(
            resize["width"].as_u64().unwrap_or(0),
            resize["height"].as_u64().unwrap_or(0),
        ) {
            return Err(refusal(
                "inputResize",
                "its width x height must stay at or under 16.7M pixels (the stock canvas law)",
            ));
        }
    }
    // The refine pass and a custom sigma schedule agree or compile refuses.
    if has("refine") && extras["refine"].get("sigmas").is_some() != has("sigmas") {
        return Err(refusal(
            "refine.sigmas",
            "present exactly when the first pass carries sigmas",
        ));
    }
    if has("multiPass") && extras["multiPass"].get("sigmas").is_some() != has("sigmas") {
        return Err(refusal(
            "multiPass.sigmas",
            "present exactly when the first pass carries sigmas",
        ));
    }
    // MiniMax H3 edits: the MiniMax encoder, an input image, no custom sigmas, no refine.
    if has("h3Edit")
        && (clip_type != Some("minimax") || !has("inputImage") || has("sigmas") || has("refine"))
    {
        return Err(refusal(
            "h3Edit",
            "belongs to a diffusion recipe with clipType minimax on an inputImage, without sigmas or refine",
        ));
    }
    for key in ["faceRefine", "latentUpscale"] {
        if has(key)
            && (!has("h3Edit")
                || plan.family != "minimax-h3"
                || (key == "latentUpscale" && has("inputMask")))
        {
            return Err(refusal(
                key,
                "needs an unmasked MiniMax H3 edit on the minimax-h3 family",
            ));
        }
    }
    // `rtxPost`: owner ruling 2026-12-13 — legal for any image family; there is no
    // pairing law left on this key (the old h3Edit/minimax-h3 wall is gone). A mask is
    // no obstacle (unlike the latent upscaler, this node takes a decoded IMAGE batch,
    // and the inpaint composite is upstream).
    // The leg law (R1, owner-approved) is ONE home with the compiler
    // (`jobs_video_post::rtx_post_leg_refusal`): a row carrying refine / inputResize /
    // inpaintCrop / a reshaping latentUpscale refuses by name with the SAME words the
    // compiler answers, because the RTX stage cannot yet measure those legs' output
    // canvas. A plain t2i/i2i row keeps `rtxPost` (the i2i-native residual rides the
    // input-header canvas law above, honestly: dials do not bound the source's own dims).
    // The RESULT canvas law is the compiler's own wall and the SAME sentence (R6/T15):
    // the shared home (`jobs_video_post::rtx_post_canvas_law`) computes the effective
    // canvas with the stock function (`rtx_result_canvas`) and applies the full canvas
    // predicate — edge alignment AND the pixel product — so the door no longer answers
    // ceiling-only. The source extent is the row's own validated pair EXCEPT when the
    // input picture governs the render extent (W1, PRF2-B): on an i2i/inpaint/H3-stock
    // still row the stage multiplies the DECODED image's own edges, which is the INPUT
    // picture's dims — the legal dials do not bound them (the P3 law above says the same
    // for the encode side). There the RESULT is measured from the input header dims the
    // door already reads, so the shared sentence carries honest numbers; the ref2img
    // Director arm is the exception (its canvas IS the requested width/height pair,
    // jobs.rs `h3_refmod_still`), and bracketed stock sources or an unreadable header
    // stay inert on the dial pair (the grammar laws keep refusing those shapes). The
    // canvas-reshaping legs are refused by name before any canvas math.
    if let Some(rtx) = extras.get("rtxPost") {
        if let Some(refusal) = crate::jobs_video_post::rtx_post_leg_refusal(extras) {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(refusal));
        }
        let scale = rtx["upscale"]["scale"].as_f64().unwrap_or(1.0);
        let mut source_w = plan
            .dial("width")
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        let mut source_h = plan
            .dial("height")
            .and_then(|value| value.as_u64())
            .unwrap_or(0);
        if !crate::jobs::h3_ref2img_engaged(extras.get("h3Edit")) {
            if let (Some(root), Some(name)) =
                (input_root, extras.get("inputImage").and_then(Value::as_str))
            {
                // `inputResize`/`inpaintCrop` cannot be tested here: the leg law above
                // has already refused this row beside either key.
                if !name.contains('[') && crate::jobs::model_name(name) {
                    let head = read_head_bytes(&root.join(name), 64);
                    if let Some((width, height)) =
                        head.as_deref().and_then(crate::jobs::image_header_dims)
                    {
                        source_w = width;
                        source_h = height;
                    }
                }
            }
        }
        crate::jobs_video_post::rtx_post_canvas_law(source_w, source_h, scale)
            .map_err(|hint| ApiError::new(ErrorKind::BodyInvalid).with_hint(hint))?;
    }
    // H3 stills: the stock DEAS picture-edit arm (`MiniMaxH3ReferenceToVideo`, canvas matched to the
    // input picture) is the DEFAULT, and the Director-based still arm — which buys the RefMod lane AND a
    // free custom canvas — engages only on the NAMED switch, `h3Edit.ref2img: true` (owner ruling
    // 2026-12-06). The switch is legal with no `refmods` at all: what it carries is the arm, not the bag.
    // The rows' GRAMMAR has one home: they are the video arm's `h3.refmods` rows, so
    // `jobs_video::validate_refmods` answers a bad row with the same words it answers a video row. What
    // this door owns is what only the door can see: the audio VAE the Director guide's audio socket needs
    // travels with the SWITCH (both `MiniMaxH3DirectorGuide` and `DaSiWaH3ContinuitySegmentDecode` take
    // one, rows or no rows); the arm runs in mode `i2i` (the Director's timeline has no masked edit, and
    // `inpaint` is the mode that supplies one); the Director pins its own schedule, so a partial denoise
    // is a different job; and the keys whose legs this path does not compose refuse here instead of
    // vanishing from the row. The stock compiler mirrors every wall (`jobs.rs`'s `h3Edit` law, the one
    // home for the studio too), so a bot row that breaks one answers at the door with the stock words
    // rather than as a failed job.
    if let Some(edit) = extras.get("h3Edit") {
        // Every match below is on the KEY, never on a filtered view of it: a `ref2img` that is present and
        // not a boolean must answer as a shape rather than read as `false`, and a `refmods` that is
        // present and not an array must answer as a shape rather than read as absent (a filter makes both
        // shape arms unreachable and lets the stray value through).
        match edit.get("ref2img") {
            None | Some(Value::Bool(_)) => {}
            Some(_) => {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("'h3Edit.ref2img': {H3_REF2IMG_SHAPE_LAW}")));
            }
        }
        let director = crate::jobs::h3_ref2img_engaged(Some(edit));
        // Rows are the arm's own lane: without the switch there is no node to load them. Written as an
        // if/else rather than a guarded match — a guard that fails falls THROUGH to the next arm, and the
        // shape arm would then answer a legal array with the shape law.
        if let Some(rows) = edit.get("refmods") {
            if rows.is_array() {
                if !director {
                    return Err(refusal("h3Edit.refmods", H3_REF2IMG_ROWS_LAW));
                }
            } else {
                // `refmods` present but not an array would read as no rows at all: refuse rather than
                // drop, and stay the word the stock compiler answers with for the same shape.
                return Err(refusal("h3Edit.refmods", H3_REF2IMG_ROWS_SHAPE_LAW));
            }
        }
        if director {
            // The audio VAE is REQUIRED by the arm, not by the bag: the switch alone still composes the
            // Director guide and the continuity decode, and both take an audio VAE.
            if !edit
                .get("audioVae")
                .and_then(Value::as_str)
                .is_some_and(crate::jobs::comfy_model_name)
            {
                return Err(refusal("h3Edit.audioVae", H3_REF2IMG_AUDIO_LAW));
            }
            // Which word the arm's laws name: the rows when they ride, the switch when they do not.
            let arm = if edit.get("refmods").is_some() {
                "h3Edit.refmods"
            } else {
                "h3Edit.ref2img"
            };
            if plan.mode != "i2i" {
                return Err(refusal(
                    arm,
                    "belongs to mode i2i: the Director's timeline has no masked edit and no inpaint leg",
                ));
            }
            // `denoise` is not refused and not asked for: the fill plane has already written the value the
            // Director's scheduler is built at (`Tier::Pinned`, above). Only the keys with no leg on this
            // path refuse; the latent upscale and the face refiner ride the Director's prepared latent
            // exactly as they ride a film's. `inputResize` is one of them: the plain still arm scales the
            // source with an ImageScale node, the Director arm composes none - the timeline's own
            // `input_scaling` places the picture - so a resize here would validate, queue and be ignored.
            for key in ["inputMask", "imageReference", "inputResize"] {
                if has(key) {
                    return Err(refusal(
                        arm,
                        &format!("the Director encodes this still's own references and has no masked-edit form: {key} is not composed on the path"),
                    ));
                }
            }
            if let Some(rows @ Value::Array(_)) = edit.get("refmods") {
                crate::jobs_video::validate_refmods(rows)
                    .map_err(|law| ApiError::new(ErrorKind::BodyInvalid).with_hint(law))?;
            }
        } else if edit.get("audioVae").is_some() {
            // An audio VAE with no arm has nothing to load: the pair travels together, either way.
            return Err(refusal("h3Edit.audioVae", H3_REF2IMG_AUDIO_ORPHAN_LAW));
        }
    }
    // The Dial Rack on a STILL row rides the Director arm only: the ARRAY `dials`
    // wire word on an image row IS the rack, and the arm it steers
    // (`MiniMaxH3Director`) engages on `h3Edit.ref2img: true`. The stock mirror
    // (`jobs::compile`) refuses the rack off the arm with the same story; the
    // family wall, the cap and the row grammar already answered at the request
    // tier (`check_still_dial_rack`).
    // MOSS-Image and Krea 2 carry it on their own model chain and engage no arm.
    if has("dials")
        && !crate::jobs::h3_ref2img_engaged(extras.get("h3Edit"))
        && !crate::model_families::image_dials(Some(plan.family.as_str()))
    {
        return Err(refusal(
            "dials",
            "the rack rides the h3Edit.ref2img Director still arm on image rows (or a MiniMax H3 video row); this row engages neither",
        ));
    }
    // Skip Layer Guidance is MOSS-Image only; SDXL ReVision needs the plain checkpoint.
    if has("skipLayers") && clip_type != Some("moss_image") {
        return Err(refusal("skipLayers", "is only supported on MOSS-Image"));
    }
    if has("imageReference") && plan.slots.diffusion.is_some() {
        return Err(refusal(
            "imageReference",
            "is a checkpoint-family (SDXL) path; split-loader families use their native reference keys",
        ));
    }
    if has("nativeImageReference") {
        let method = extras["nativeImageReference"]["method"].as_str();
        let paired = matches!(
            (method, clip_type),
            (Some("qwen-image-2.1"), Some("qwen_image"))
                | (Some("krea-2"), Some("krea2"))
                | (Some("moss-image"), Some("moss_image"))
                | (Some("minimax-h3"), Some("minimax"))
        );
        if !paired {
            return Err(refusal(
                "nativeImageReference.method",
                "must pair with diffusion.clipType: qwen-image-2.1/qwen_image, krea-2/krea2, moss-image/moss_image or minimax-h3/minimax",
            ));
        }
    }
    // A GGUF base cannot load as a self-contained checkpoint.
    if let Some(checkpoint) = &plan.slots.checkpoint {
        if crate::jobs::is_gguf(checkpoint) && plan.slots.diffusion.is_none() {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "checkpoint '{checkpoint}' is a GGUF: it needs a diffusion recipe with a separate text encoder and VAE"
            )));
        }
    }
    // Ladder-supplied identifiers must survive compile's grammar checks.
    for field in ["sampler", "scheduler"] {
        if plan
            .dial(field)
            .is_some_and(|value| !value.as_str().is_some_and(crate::jobs::safe_choice))
        {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "{field} must be a safe choice word (alphanumerics and _. -)"
            )));
        }
    }
    if plan
        .dial("imageFormat")
        .is_some_and(|value| !matches!(value.as_str(), Some("png") | Some("webp")))
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("imageFormat is png or webp".to_owned()));
    }
    if plan
        .dial("options")
        .is_some_and(|value| !crate::jobs::valid_options(&value))
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
            "options: attention|sage|cache|compile|vaeTile, one attention patch only".to_owned(),
        ));
    }
    // The family word this plane writes must itself be compile-safe.
    if !crate::jobs::safe_choice(&plan.family) {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "family '{}' is not a safe choice word",
            plan.family
        )));
    }
    // LAST, and most specific: the family canvas grid (PLAN D-15) over the extras that
    // name a canvas — the refine pass's own render canvas, an explicit input resize, an
    // inpaint crop target. The generic stock laws above answer first (their reason words
    // are family-independent); what is left is the grid only the family plugin knows, and
    // what `jobs::compile` refuses there, this door refuses before the row can reach the
    // spool and burn the poison-row guard as a `prepareRefused`.
    check_family_grid(&plan.family, extras)?;
    Ok(())
}

/// The effective value of one ladder field, `None` when unsupplied or cleared.
fn dial_value(fields: &[ResolvedField], name: &str) -> Option<Value> {
    fields
        .iter()
        .find(|field| field.field == name && !field.value.is_null())
        .map(|field| field.value.clone())
}

/// The tier word that supplied one ladder field.
fn dial_source(fields: &[ResolvedField], name: &str) -> &'static str {
    fields
        .iter()
        .find(|field| field.field == name)
        .map(|field| field.source)
        .unwrap_or(Tier::Unsupplied.word())
}

/// Overwrites one ladder field's value and tier word (mode floors, request overrides and
/// law-clearing all land here, so `fields` stays the single record of what was emitted).
fn set_dial(fields: &mut [ResolvedField], name: &str, value: Value, source: &'static str) {
    if let Some(field) = fields.iter_mut().find(|field| field.field == name) {
        field.value = value;
        field.source = source;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(text: &str) -> DefaultsSheet {
        serde_json::from_str(text).expect("test sheet parses")
    }

    fn extras(text: &str) -> Map<String, Value> {
        serde_json::from_str(text).expect("test extras parse")
    }

    fn body(error: ApiError) -> Value {
        error.body_json()
    }

    fn hint_names(body: &Value, word: &str) -> bool {
        body["hint"]
            .as_str()
            .is_some_and(|hint| hint.contains(word))
    }

    fn extend(target: &mut Map<String, Value>, extra: &str) {
        for (key, value) in extras(extra) {
            target.insert(key, value);
        }
    }

    #[test]
    fn the_sam3_mode_words_are_design_excluded_and_name_the_closed_vocabulary() {
        // LEG M12 manager ruling: sam3/sam3_video are DESIGN-EXCLUDED v1 words.
        // The stock compile arms exist (jobs.rs:453-457); the vocabulary does not
        // carry the words, and the door refuses them naming every member of the
        // closed vocabulary (fourteen words since owner ruling 2026-12-10 21:55
        // added `dialmake`).
        // (The verified class is `bodyInvalid` — an out-of-vocabulary word — NOT the
        // `modeUnsupported` a Deferred in-vocabulary word earns.)
        assert_eq!(
            MODES.len(),
            14,
            "the closed vocabulary stays closed and named"
        );
        assert!(
            !MODES.contains(&"sam3") && !MODES.contains(&"sam3_video"),
            "the sam3 words are excluded by ruling, not by omission"
        );
        for mode in ["sam3", "sam3_video"] {
            let error = fill("minimax-h3", mode, None, &DefaultsSheet::default(), None)
                .expect_err("the sam3 words are outside the closed vocabulary");
            let refusal = body(error);
            assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
            let hint = refusal["hint"].as_str().expect("hint");
            assert!(hint.contains(&format!("mode '{mode}'")), "{hint}");
            for word in MODES {
                assert!(
                    hint_names(&refusal, word),
                    "the refusal must name the closed vocabulary; missing '{word}': {hint}"
                );
            }
        }
    }

    /// A complete image request for a split-loader family: every resolver slot filled.
    fn full_slots() -> Map<String, Value> {
        extras(
            r#"{
                "checkpoint": "anima/something.safetensors",
                "positivePrompt": "a lighthouse at dusk",
                "outputPrefix": "agent/run",
                "diffusion": {
                    "textEncoder": "qwen3-0.6b.safetensors",
                    "clipType": "stable_diffusion",
                    "vae": "wan_2.1_vae.safetensors",
                    "family": "anima"
                }
            }"#,
        )
    }

    #[test]
    fn combo_tier_dial_lands_with_its_source_tag() {
        let sheet = sheet(r#"{"combos":{"anima:t2i":{"steps":35}}}"#);
        let plan = fill("anima", "t2i", None, &sheet, None)
            .expect("bare t2i fills")
            .plan();
        assert_eq!(dial_value(&plan.fields, "steps"), Some(json!(35)));
        assert_eq!(dial_source(&plan.fields, "steps"), "combo");
    }

    // The sheet KNOBS (owner ruling 2026-12-06): the encode dials and the post-leg switches
    // an operator reuses every job belong on the sheet, so enabling them is ONE write; the
    // content keys (prompts, inputs, reference files) stay per-row on purpose, so a row is
    // never rendered against material nobody sent it.

    #[test]
    fn a_stored_image_encode_dial_rides_a_dial_free_row_with_its_source_tag() {
        let sheet = sheet(r#"{"combos":{"anima:t2i":{"imageCompression":2}}}"#);
        let plan = fill("anima", "t2i", None, &sheet, Some(&full_slots()))
            .expect("bare t2i fills")
            .plan();
        assert_eq!(dial_value(&plan.fields, "imageCompression"), Some(json!(2)));
        assert_eq!(dial_source(&plan.fields, "imageCompression"), "combo");
        assert_eq!(
            plan.complete_or_refuse().expect("complete")["imageCompression"],
            json!(2),
            "the stored dial lands in the compile-ready intent, not just the preview"
        );
    }

    #[test]
    fn the_compression_floor_still_answers_when_no_tier_stores_the_key() {
        let plan = fill("anima", "t2i", None, &DefaultsSheet::default(), None)
            .expect("bare t2i fills")
            .plan();
        assert_eq!(
            dial_value(&plan.fields, "imageCompression"),
            Some(json!(44))
        );
        assert_eq!(dial_source(&plan.fields, "imageCompression"), "floor");
    }

    #[test]
    fn a_row_sending_its_own_compression_beats_the_stored_one() {
        let sheet = sheet(r#"{"combos":{"anima:t2i":{"imageCompression":2}}}"#);
        let mut request = full_slots();
        extend(&mut request, r#"{"imageCompression": 90}"#);
        let plan = fill("anima", "t2i", None, &sheet, Some(&request))
            .expect("the row's own control key fills")
            .plan();
        assert_eq!(
            dial_value(&plan.fields, "imageCompression"),
            Some(json!(90))
        );
        assert_eq!(dial_source(&plan.fields, "imageCompression"), "request");
    }

    #[test]
    fn a_stored_upscale_model_enables_the_leg_and_the_door_derives_the_resize() {
        // Mode `upscale` REQUIRES `upscaleModel` and `inputResize`; the sheet supplies the
        // model, and the door writes the only resize the stock pairing law admits
        // (`jobs.rs:1141-1172`: the dimensions plus padding equal the canvas — unpadded, that
        // IS the canvas). The row still names its own input image: content is never defaulted.
        let sheet =
            sheet(r#"{"combos":{"anima:upscale":{"upscaleModel":"4x-UltraSharp.safetensors"}}}"#);
        let mut request = full_slots();
        extend(&mut request, r#"{"inputImage":"in/seed.png"}"#);
        let dials = Dials {
            width: Some(1024),
            height: Some(1024),
            ..Dials::default()
        };
        let plan = fill("anima", "upscale", Some(&dials), &sheet, Some(&request))
            .expect("the sheet supplies the model the mode requires")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["upscaleModel"], json!("4x-UltraSharp.safetensors"));
        assert_eq!(
            intent["inputResize"],
            json!({ "width": 1024, "height": 1024, "crop": "disabled" }),
            "the resize the pairing law admits, derived from the resolved canvas"
        );
        assert_eq!(dial_source(&plan.fields, "upscaleModel"), "combo");
    }

    #[test]
    fn a_row_naming_its_own_upscale_model_still_answers_its_missing_resize() {
        // The derived resize is a SHEET convenience only: a row that carried the model by hand
        // keeps the refusal it always got, so this leg cannot hide a pairing the operator must see.
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"in/seed.png","upscaleModel":"4x-UltraSharp.safetensors"}"#,
        );
        let dials = Dials {
            width: Some(1024),
            height: Some(1024),
            ..Dials::default()
        };
        let error = fill(
            "anima",
            "upscale",
            Some(&dials),
            &DefaultsSheet::default(),
            Some(&request),
        )
        .expect_err("the row owes its own inputResize");
        let refusal = body(error);
        assert!(
            hint_names(&refusal, "inputResize"),
            "the refusal names the missing key: {}",
            refusal["hint"]
        );
    }

    #[test]
    fn a_latent_pass_that_is_not_a_family_recipe_refuses_at_the_door_on_both_arms() {
        let still = r#"{
            "checkpoint": "minimax_h3/model.safetensors",
            "positivePrompt": "a lighthouse at dusk",
            "outputPrefix": "agent/run",
            "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
            "inputImage": "deas-inputs/pic.png",
            "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0},
            "latentUpscale": {"model": "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors", "scale": 2}
        }"#;
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
                Some(&extras(still)),
            )
            .expect_err("`{model, scale}` is not a minimax-h3 latent pass"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(
            hint_names(&refused, "owns this key's recipe per family"),
            "{refused}"
        );
        let mut film = h3_slots("minimax_h3");
        extend(
            &mut film,
            r#"{"latentUpscale":{"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2}}"#,
        );
        let refused = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&film))
                .expect_err("the film arm holds the same recipe law"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "steps, denoise"), "{refused}");
    }

    #[test]
    fn a_latent_pass_stored_before_the_recipe_law_is_dropped_not_queued() {
        let sheet = sheet(
            r#"{"families":{"minimax-h3":{"denoise":0.6}},"combos":{"minimax-h3:i2i":{"latentUpscale":{"model":"up.safetensors","scale":2}}}}"#,
        );
        let row = r#"{
            "checkpoint": "minimax_h3/model.safetensors",
            "positivePrompt": "a lighthouse at dusk",
            "outputPrefix": "agent/run",
            "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
            "inputImage": "deas-inputs/pic.png",
            "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0}
        }"#;
        let plan = fill("minimax-h3", "i2i", None, &sheet, Some(&extras(row)))
            .expect("the row still renders without the stored pass")
            .plan();
        assert!(
            !plan.extras.contains_key("latentUpscale"),
            "an illegal stored block never rides the row"
        );
        assert!(
            plan.dropped.iter().any(|drop| {
                drop.field == "latentUpscale" && drop.reason.contains("not a recipe this family")
            }),
            "the envelope names the reason: {:?}",
            plan.dropped
        );
    }

    #[test]
    fn a_stored_latent_pass_is_dropped_from_a_row_that_carries_no_h3_edit() {
        let sheet = sheet(
            r#"{"combos":{"minimax-h3:i2i":{"latentUpscale":{"model":"up.safetensors","scale":2,"steps":8,"denoise":0.5}}}}"#,
        );
        let mut request = full_slots();
        extend(&mut request, r#"{"inputImage":"in/seed.png"}"#);
        let dials = Dials {
            denoise: Some(0.6),
            width: Some(768),
            height: Some(768),
            ..Dials::default()
        };
        let plan = fill("minimax-h3", "i2i", Some(&dials), &sheet, Some(&request))
            .expect("the row renders on the stock arm")
            .plan();
        assert!(
            !plan.extras.contains_key("latentUpscale"),
            "the latent pass needs the row's own h3Edit; it is not smuggled in"
        );
        assert!(
            plan.dropped.iter().any(|drop| drop.field == "latentUpscale"
                && drop.reason.contains("carries no h3Edit to pair it with")),
            "the envelope says so: {:?}",
            plan.dropped
                .iter()
                .map(|drop| drop.field)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_stored_video_encode_quality_writes_the_stock_complete_output_block() {
        let spec = MODE_SPECS
            .iter()
            .find(|spec| spec.mode == "t2v")
            .expect("every MODES word has a spec row");
        let sheet = sheet(r#"{"combos":{"minimax-h3:t2v":{"videoCompression":19}}}"#);
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"h3":{"mode":"T2VA","audioVae":"Minimax\\minimax_h3_audio_vae_fp32.safetensors","shiftVideo":1,"shiftAudio":1}}"#,
        );
        let plan = fill_video(spec, "minimax-h3", None, &sheet, Some(&request))
            .expect("a dial-free film fills");
        let output = &plan.extras["output"];
        assert_eq!(output["quality"], json!(19));
        assert_eq!(
            output["codec"],
            json!("Auto"),
            "the block is the stock default row"
        );
        assert!(
            crate::jobs_video::valid_output(output),
            "stock counts the combine block all-keys-or-absent: {output}"
        );
        assert_eq!(dial_source(&plan.fields, "videoCompression"), "combo");
    }

    #[test]
    fn the_write_gate_refuses_a_stored_key_the_combo_cannot_run() {
        for (key, combo, needle) in [
            (
                r#""imageCompression":2"#,
                "minimax-h3:t2v",
                "image-arm vocabulary",
            ),
            (
                r#""videoCompression":19"#,
                "anima:t2i",
                "video-arm vocabulary",
            ),
            (
                r#""upscaleModel":"4x-UltraSharp.safetensors""#,
                "anima:t2i",
                "does not run key 'upscaleModel'",
            ),
            (
                r#""refine":{"notAKey":1}"#,
                "anima:refine",
                "refine keys are width, height, denoise, upscaleModel, sigmas, tiled",
            ),
            (
                r#""refine":{"width":1536,"height":1536,"denoise":0.35,"tiled":true}"#,
                "anima:refine",
                "Invalid refine: aligned size, denoise in (0, 1]",
            ),
            (
                r#""latentUpscale":{"model":"up.safetensors","scale":9}"#,
                "minimax-h3:t2v",
                "latentUpscale.scale must be a finite number 1..=8",
            ),
            (
                r#""latentUpscale":{"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2}"#,
                "minimax-h3:i2i",
                "owns this key's recipe per family",
            ),
            (
                r#""latentUpscale":{"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2,"regenerate":{"target":"2K"}}"#,
                "minimax-h3:t2v",
                "owns this key's recipe per family",
            ),
        ] {
            let (family, mode) = combo.split_once(':').expect("test combo");
            let dials: Dials =
                serde_json::from_str(&format!("{{{key}}}")).expect("test dials parse");
            let problem = sheet_key_refusal(family, mode, &dials, None)
                .expect_err("{combo} must refuse {key}");
            assert!(
                problem.contains(needle),
                "{combo} storing {key}: expected the refusal to carry '{needle}', got '{problem}'"
            );
        }
    }

    /// The queue-time half of the two model-library traps found live on 0.3.97: a `refine.tiled`
    /// on a family whose image recipe is temporal-latent (`anima`, `krea-2`, `minimax-h3`) died at
    /// PREPARE, and a model FILE the library does not have died at the BACKEND - in both cases after
    /// the cycle's handoff had bought the card. The door now answers both, by asking the compiler's
    /// own recipe chain (`jobs::image_recipe_of`) and by stat-ing the shelf (the RefMod law's shape).
    #[test]
    fn a_tiled_refine_on_a_temporal_latent_family_refuses_at_the_queue() {
        let tiled = r#"{"refine":{"width":1536,"height":1536,"denoise":0.4,"tiled":{"tileWidth":512,"tileHeight":512,"overlap":64}}}"#;
        let refused = body(
            fill("anima", "refine", None, &sheet("{}"), Some(&extras(tiled))).expect_err(
                "anima's recipe is temporal-latent: tiled refine never reaches the spool",
            ),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(
            hint_names(
                &refused,
                "tiled diffusion does not support temporal latent families"
            ),
            "{refused}"
        );
        let admitted = fill("sdxl", "refine", None, &sheet("{}"), Some(&extras(tiled)))
            .expect("sdxl's recipe is not temporal-latent, so the same block is admitted")
            .plan();
        assert!(admitted.extras.contains_key("refine"));
        // The same family with an untiled refine is untouched by this wall.
        fill(
            "anima",
            "refine",
            None,
            &sheet("{}"),
            Some(&extras(
                r#"{"refine":{"width":1536,"height":1536,"denoise":0.4}}"#,
            )),
        )
        .expect("untiled refine on a temporal family stays legal");
    }

    /// Area locators ride every image family: on a temporal-latent one the compiler draws the
    /// rectangle as a mask (`jobs::compile`), so the door has no wall of its own.
    #[test]
    fn area_regions_ride_temporal_latent_families_too() {
        let mixed = r#"{"regions":[{"mask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png","prompt":"x"},{"area":{"x":0,"y":0,"width":0.5,"height":0.5},"prompt":"y"}]}"#;
        for family in ["anima", "krea-2", "sdxl"] {
            let admitted = fill(family, "t2i", None, &sheet("{}"), Some(&extras(mixed)))
                .expect("area and mask regions ride")
                .plan();
            assert!(admitted.extras.contains_key("regions"));
        }
    }

    /// MOSS-Image and Krea 2 take the rack without an arm (no `h3Edit`), and no time curve.
    #[test]
    fn the_rack_rides_moss_and_krea_image_rows() {
        let row = |family: &str, dials: &str| {
            fill(
                family,
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(&format!(r#"{{"dials":{dials}}}"#))),
            )
        };
        for family in ["moss-image", "krea-2"] {
            let plan = row(family, r#"[{"dial":"dials/a.safetensors","strength":4}]"#)
                .expect("the image rack rides")
                .plan();
            assert!(plan.extras.contains_key("dials"));
            let refused = body(
                row(family, r#"[{"dial":"dials/a.safetensors","strength":4,"time":{"type":"keys","points":[[0,0],[1,1]],"unit":"seconds"}}]"#)
                    .expect_err("a still has no clip clock"),
            );
            assert!(hint_names(&refused, "clip clock"), "{refused}");
        }
    }

    /// PR13 stage 2 leg B — the invoke-style walls at the queue (the compile-side mirrors are
    /// jobs.rs's validation + wall sections): the closed style vocabulary and the mask-shaped
    /// law refuse in the regions arm itself (`bodyInvalid` naming the law), and the family law
    /// (leg B: the anima, krea-2 and sdxl ports are admitted; every other family refuses)
    /// answers with `modeUnsupported` naming the law and the fix BEFORE the cycle buys a
    /// card. The mask locator is the only form the invoke arm admits.
    #[test]
    fn regions_invoke_style_walls_at_the_queue() {
        let mask = "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png";
        // The closed vocabulary: anything but "stock"/"invoke" refuses, by name.
        for bad_style in ["turbo", "Stock", "INVOKE", ""] {
            let row = format!(
                r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"{bad_style}"}}]}}"#
            );
            let refused = body(
                fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&row)))
                    .expect_err("the unknown style word refuses at the door"),
            );
            assert_eq!(refused["reason"], "bodyInvalid");
            assert!(hint_names(&refused, "style"), "names the law: {refused}");
        }
        // The mask-shaped law: an area locator beside "invoke" refuses at the door.
        let area_invoke = r#"{"regions":[{"area":{"x":0,"y":0,"width":0.5,"height":0.5},"prompt":"x","style":"invoke"}]}"#;
        let refused = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(area_invoke)),
            )
            .expect_err("the area locator beside invoke refuses"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(
            hint_names(&refused, "mask-shaped"),
            "names the law: {refused}"
        );
        // The per-row mechanism law: an explicit "stock" beside an "invoke" refuses.
        let mixed = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}},{{"mask":"{mask}","prompt":"y","style":"stock"}}]}}"#
        );
        let refused = body(
            fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&mixed)))
                .expect_err("the mixed-style row refuses"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "per-row"), "names the law: {refused}");
        // The family law (leg B): each ported family admits the invoke arm with the mask
        // locator…
        let ok = format!(r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}}]}}"#);
        for family in ["anima", "krea-2", "sdxl"] {
            let admitted = fill(family, "t2i", None, &sheet("{}"), Some(&extras(&ok)))
                .unwrap_or_else(|e| panic!("{family}: the family admits the invoke arm: {e}"))
                .plan();
            assert!(admitted.extras.contains_key("regions"));
        }
        // …every other family refuses with the law named, before any card is bought.
        let family = "flux2";
        let refused = body(
            fill(family, "t2i", None, &sheet("{}"), Some(&extras(&ok)))
                .expect_err("the family law refuses the invoke arm"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(
            hint_names(&refused, "anima, krea-2 and sdxl families only"),
            "{family}: names the law: {refused}"
        );
        // The stock arm is untouched: a stock row on the same family compiles unchanged.
        let stock = format!(r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"stock"}}]}}"#);
        fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&stock)))
            .expect("style stock keeps the stage-1 compile");
    }

    /// PR13 stage 2 leg B — the MEASURED invoke weight cap at the door (the compile mirror is
    /// jobs.rs's per-entry style block, `INVOKE_WEIGHT_CAP`): style "invoke" + weight > 2.0
    /// refuses `bodyInvalid` naming the measurement and the fix (style "stock" for stronger
    /// regional blending) BEFORE any card is bought — never a silent clamp. The weight range
    /// law (0..=10) answers first for anything outside it, so the cap only reads weights the
    /// range law admitted. The boundary 2.0 itself admits, and the cap is INVOKE-ONLY: the
    /// stock arm keeps the full 0..=10 range (output-blend semantics, measured fine).
    #[test]
    fn regions_invoke_style_weight_cap_at_the_queue() {
        let mask = "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png";
        // the measured band refuses, by name: just over the ceiling, the measured black,
        // and the range cap itself (invoke-only).
        for weight in ["2.01", "3", "10"] {
            let row = format!(
                r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke","weight":{weight}}}]}}"#
            );
            let refused = body(
                fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&row)))
                    .expect_err("the invoke weight cap refuses at the door"),
            );
            assert_eq!(refused["reason"], "bodyInvalid");
            assert!(
                hint_names(&refused, "caps weight at 2.0"),
                "names the cap: {refused}"
            );
            assert!(
                hint_names(&refused, "renders black"),
                "names the measurement: {refused}"
            );
        }
        // the boundary itself admits (the measured ceiling: 420 model calls, zero NaN)
        let ok = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke","weight":2.0}}]}}"#
        );
        let admitted = fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&ok)))
            .expect("weight 2.0 is the measured ceiling - admitted")
            .plan();
        assert!(admitted.extras.contains_key("regions"));
        // the cap is INVOKE-ONLY: stock weight 10 rides (mask locator — the area locator
        // stays refused on this temporal family by its own wall, above this one).
        let stock = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"stock","weight":10}}]}}"#
        );
        fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&stock)))
            .expect("style stock keeps the 0..=10 range");
    }

    /// Red-team C1 — the invoke weight cap is ROW-LEVEL at the door too: the row's
    /// mechanism routes EVERY entry through the invoke arm when any entry says
    /// "invoke", so an UNSTYPED entry's weight over the cap refuses `bodyInvalid`
    /// by name BEFORE any card is bought (it used to slip past the per-entry wall).
    #[test]
    fn regions_invoke_cap_is_row_level_at_the_queue() {
        let mask = "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png";
        // [{invoke}, {unstyled weight 5}] refuses, naming the entry and the cap
        let row = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}},{{"mask":"{mask}","prompt":"y","weight":5}}]}}"#
        );
        let refused = body(
            fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&row)))
                .expect_err("the row-level invoke cap refuses at the door"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(
            hint_names(&refused, "regions[1].weight"),
            "names the entry: {refused}"
        );
        assert!(
            hint_names(&refused, "caps weight at 2.0"),
            "names the cap: {refused}"
        );
        assert!(
            hint_names(&refused, "renders black"),
            "names the measurement: {refused}"
        );
        // the same row with every weight at the ceiling admits
        let ok = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}},{{"mask":"{mask}","prompt":"y","weight":2.0}}]}}"#
        );
        let admitted = fill("anima", "t2i", None, &sheet("{}"), Some(&extras(&ok)))
            .expect("an invoke row with every weight <= the cap admits")
            .plan();
        assert!(admitted.extras.contains_key("regions"));
    }

    /// PR13 stage 2 leg A red-team — the invoke arm's refine walls at the door: the ported
    /// mechanism masks the image token grid as ONE picture, so a refine that tiles the frame or
    /// changes the canvas aspect misaligns the mask silently (the node's aspect fallback picks
    /// the transposed factor pair). Both walls read ROW FACTS ONLY and answer `modeUnsupported`
    /// before the cycle buys a card; the mask's OWN aspect wall is client-side (the companion
    /// script's geometry wall — the door cannot stat mask bytes cheaply: the mask ledger stores
    /// placements, byte counts and hashes, never pixel resolutions). The tiled wall answers
    /// BEFORE the temporal wall on purpose: today anima IS temporal-latent, and the row's own
    /// style choice is the law it violated.
    #[test]
    fn regions_invoke_style_refine_walls_at_the_door() {
        let mask = "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png";
        // (1) invoke + refine.tiled refuses with the INVOKE law named — before the temporal
        // wall's sentence (anima is temporal-latent; the row's style choice is the law it broke).
        let tiled = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}}],"refine":{{"width":1024,"height":1024,"denoise":0.4,"tiled":{{"tileWidth":512,"tileHeight":512,"overlap":64}}}}}}"#
        );
        let refused = body(
            fill("anima", "refine", None, &sheet("{}"), Some(&extras(&tiled)))
                .expect_err("the invoke arm refuses a tiled refine at the door"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(
            hint_names(&refused, "full-frame"),
            "names the law: {refused}"
        );
        assert!(
            !refused["hint"].as_str().unwrap().contains("temporal"),
            "the invoke law answers before the temporal wall's sentence: {refused}"
        );
        // The wall keys off the row's STYLE, not the family: a non-anima invoke row with a
        // tiled refine gets the mechanism sentence too (the family law would answer a row
        // without the refine key).
        let sdxl_tiled = fill("sdxl", "refine", None, &sheet("{}"), Some(&extras(&tiled)))
            .expect_err("the tiled wall fires before the family law");
        let refused = body(sdxl_tiled);
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(hint_names(&refused, "full-frame"), "{refused}");
        // (2) invoke + an aspect-changing refine refuses, naming both canvases (the anima stock
        // canvas is 1024x1024; a 512x768 refine is 2:3 against it).
        let reshaping = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}}],"refine":{{"width":512,"height":768,"denoise":0.4}}}}"#
        );
        let refused = body(
            fill(
                "anima",
                "refine",
                None,
                &sheet("{}"),
                Some(&extras(&reshaping)),
            )
            .expect_err("the aspect wall refuses a canvas-aspect-changing refine"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(hint_names(&refused, "aspect"), "names the law: {refused}");
        assert!(
            hint_names(&refused, "1024x1024") && hint_names(&refused, "512x768"),
            "names both canvases: {refused}"
        );
        // The wall reads the ROW's own canvas, not the stock one: a row stamping 1024x768
        // (4:3) admits a 512x384 refine (same aspect) and refuses its transpose (768x512).
        let dials: Dials = serde_json::from_str(r#"{"width":1024,"height":768}"#).unwrap();
        let same_aspect = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}}],"refine":{{"width":512,"height":384,"denoise":0.4}}}}"#
        );
        fill(
            "anima",
            "refine",
            Some(&dials),
            &sheet("{}"),
            Some(&extras(&same_aspect)),
        )
        .expect("a same-aspect refine keeps the fallback's pair class");
        let transposed = format!(
            r#"{{"regions":[{{"mask":"{mask}","prompt":"x","style":"invoke"}}],"refine":{{"width":768,"height":512,"denoise":0.4}}}}"#
        );
        let refused = body(
            fill(
                "anima",
                "refine",
                Some(&dials),
                &sheet("{}"),
                Some(&extras(&transposed)),
            )
            .expect_err("the transposed refine refuses"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        // The stock arm is untouched by both walls: a stock row keeps the temporal law for
        // tiled refine, and an aspect-changing refine is not its law at all.
        let stock_tiled = r#"{"regions":[{"mask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png","prompt":"x"}],"refine":{"width":1024,"height":1024,"denoise":0.4,"tiled":{"tileWidth":512,"tileHeight":512,"overlap":64}}}"#;
        let refused = body(
            fill(
                "anima",
                "refine",
                None,
                &sheet("{}"),
                Some(&extras(stock_tiled)),
            )
            .expect_err("the stock row still hits the temporal wall"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(
            hint_names(&refused, "temporal latent families"),
            "the stock row keeps the temporal sentence: {refused}"
        );
        let stock_reshaping = r#"{"regions":[{"mask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png","prompt":"x"}],"refine":{"width":512,"height":768,"denoise":0.4}}"#;
        fill(
            "anima",
            "refine",
            None,
            &sheet("{}"),
            Some(&extras(stock_reshaping)),
        )
        .expect("the aspect wall is invoke-only: a stock row's refine is untouched");
    }

    #[test]
    fn a_model_file_the_library_does_not_have_refuses_at_the_queue() {
        let shelf = tempfile::TempDir::new().expect("a temp models root");
        std::fs::create_dir_all(shelf.path().join("upscale_models")).expect("the shelf folder");
        std::fs::write(
            shelf
                .path()
                .join("upscale_models/2x-AnimeSharpV4_RCAN.safetensors"),
            b"x",
        )
        .expect("a listed model file");
        let roots = vec![shelf.path().to_path_buf()];
        let listed = fill(
            "sdxl",
            "refine",
            None,
            &sheet("{}"),
            Some(&extras(
                r#"{"refine":{"width":1536,"height":1536,"denoise":0.4,"upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors"}}"#,
            )),
        )
        .expect("the refine leg fills")
        .plan();
        check_upscale_model_files(&listed, Some(&roots))
            .expect("the file sits in <models root>/upscale_models");
        let absent = fill(
            "sdxl",
            "refine",
            None,
            &sheet("{}"),
            Some(&extras(
                r#"{"refine":{"width":1536,"height":1536,"denoise":0.4,"upscaleModel":"4x-UltraSharp.safetensors"}}"#,
            )),
        )
        .expect("the shape wall admits a plausible name; the shelf is the question")
        .plan();
        let problem = check_upscale_model_files(&absent, Some(&roots))
            .expect_err("a name the shelf does not have is a queue refusal, not a spent cycle");
        let hint = problem.hint().unwrap_or_default().to_owned();
        assert!(
            hint.contains("refine.upscaleModel: 4x-UltraSharp.safetensors"),
            "{hint}"
        );
        assert!(hint.contains("upscale_models"), "{hint}");
        // No readable models root is the honest "cannot prove it" answer, same as the RefMod law.
        let blind = check_upscale_model_files(&absent, None)
            .expect_err("a shelf that cannot be stat-ed never admits the row");
        assert!(
            blind
                .hint()
                .unwrap_or_default()
                .contains("no configured models folder is readable"),
            "{}",
            blind.hint().unwrap_or_default()
        );
        // `interpolation` is a kernel, not a file: a regenerate-only take has nothing to stat.
        let still = fill(
            "minimax-h3",
            "i2i",
            None,
            &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
            Some(&extras(
                r#"{
                    "checkpoint": "minimax_h3/model.safetensors",
                    "positivePrompt": "a lighthouse at dusk",
                    "outputPrefix": "agent/run",
                    "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
                    "inputImage": "deas-inputs/pic.png",
                    "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0},
                    "latentUpscale": {"model": "interpolation", "regenerate": {
                        "lora": "minimax_h3/open_h3_regenerate_native.safetensors", "target": "Original", "start": 0.6
                    }}
                }"#,
            )),
        )
        .expect("the regenerate-only take pins the interpolation kernel")
        .plan();
        check_upscale_model_files(&still, Some(&roots)).expect("`interpolation` is never stat-ed");
        // The verbatim spelling of a name only counts in ITS SEAT'S folder. A file that exists
        // under `upscale_models/` must not admit the same name as a `latentUpscale.model`: the
        // backend's latent loader looks inside `latent_upscale_models/`, so admitting the
        // other-category file would let the wall miss exactly the backend failure it prevents.
        let cross = fill(
            "minimax-h3",
            "i2i",
            None,
            &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
            Some(&extras(
                r#"{
                    "checkpoint": "minimax_h3/model.safetensors",
                    "positivePrompt": "a lighthouse at dusk",
                    "outputPrefix": "agent/run",
                    "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
                    "inputImage": "deas-inputs/pic.png",
                    "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0},
                    "latentUpscale": {"model": "upscale_models/2x-AnimeSharpV4_RCAN.safetensors", "scale": 2, "steps": 8, "denoise": 0.5}
                }"#,
            )),
        )
        .expect("the shape wall admits the name; the folder is the question")
        .plan();
        let cross = check_upscale_model_files(&cross, Some(&roots))
            .expect_err("a file in another category folder is not this seat's model");
        let hint = cross.hint().unwrap_or_default().to_owned();
        assert!(hint.contains("latentUpscale.model"), "{hint}");
        assert!(
            hint.contains("latent_upscale_models"),
            "{hint}: the seat's folder is named"
        );
        // And a name that spells its OWN seat's folder verbatim stays legal: the file sits exactly
        // where the loader looks.
        std::fs::create_dir_all(shelf.path().join("latent_upscale_models"))
            .expect("the seat folder");
        std::fs::write(
            shelf
                .path()
                .join("latent_upscale_models/h3_latent.safetensors"),
            b"x",
        )
        .expect("a latent upscaler on its shelf");
        let spelled = fill(
            "minimax-h3",
            "i2i",
            None,
            &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
            Some(&extras(
                r#"{
                    "checkpoint": "minimax_h3/model.safetensors",
                    "positivePrompt": "a lighthouse at dusk",
                    "outputPrefix": "agent/run",
                    "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
                    "inputImage": "deas-inputs/pic.png",
                    "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0},
                    "latentUpscale": {"model": "latent_upscale_models/h3_latent.safetensors", "scale": 2, "steps": 8, "denoise": 0.5}
                }"#,
            )),
        )
        .expect("the shape wall admits the folder-qualified name")
        .plan();
        check_upscale_model_files(&spelled, Some(&roots))
            .expect("a name spelled with its own seat's folder resolves where the loader looks");
    }

    #[test]
    fn a_face_refine_sam_checkpoint_the_shelf_does_not_have_refuses_at_the_queue() {
        // Owner ruling 2026-12-17 (use-pass slice 3 F5): the SAM seat joins the shelf gate —
        // a name the shelf does not have is a queue refusal, not a cycle spent at PREPARE.
        let shelf = tempfile::TempDir::new().expect("a shelf");
        let roots = vec![shelf.path().to_path_buf()];
        let absent = fill(
            "minimax-h3",
            "i2i",
            None,
            &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
            Some(&extras(
                r#"{
                    "checkpoint": "minimax_h3/model.safetensors",
                    "positivePrompt": "the keeper's face, detail recovered",
                    "outputPrefix": "agent/face",
                    "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
                    "inputImage": "deas-inputs/pic.png",
                    "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0},
                    "faceRefine": {"samCheckpoint": "SAM3/sam3.1_multiplex_fp16.safetensors", "prompt": "face", "threshold": 0.3, "maxObjects": 8, "detectInterval": 1, "denoise": 0.35, "cropFactor": 2.0, "feather": 24}
                }"#,
            )),
        )
        .expect("the shape wall admits the block; the shelf is the question")
        .plan();
        let problem = check_upscale_model_files(&absent, Some(&roots))
            .expect_err("a SAM name the shelf does not have is a queue refusal, not a spent cycle");
        let hint = problem.hint().unwrap_or_default().to_owned();
        assert!(hint.contains("faceRefine.samCheckpoint"), "{hint}");
        assert!(hint.contains("checkpoints"), "{hint}");
        // And a name that DOES sit on the checkpoints shelf passes.
        std::fs::create_dir_all(shelf.path().join("checkpoints/SAM3")).expect("the seat folder");
        std::fs::write(
            shelf
                .path()
                .join("checkpoints/SAM3/sam3.1_multiplex_fp16.safetensors"),
            b"x",
        )
        .expect("the SAM file on its shelf");
        check_upscale_model_files(&absent, Some(&roots))
            .expect("a SAM name on the shelf resolves where the loader looks");
    }

    /// m2 (PRF2-A): the dialmake terminal honesty stat — the claimed dial file
    /// resolves under `<models root>/loras/dials/`, the seat the rack law reads (the
    /// same `model_file_resolves` home), and only there: an absent file, an empty name,
    /// an empty root list and a file under a DIFFERENT category folder all answer
    /// false. The maker normalizes the request name; the stat sees that normalization
    /// through `saved_dial_reference`.
    #[test]
    fn the_dial_terminal_stat_reads_the_rack_seat_and_nothing_else() {
        let root = tempfile::tempdir().expect("models root");
        std::fs::create_dir_all(root.path().join("loras/dials")).expect("dial folder");
        std::fs::write(root.path().join("loras/dials/calm_dial.safetensors"), b"x").expect("file");
        let roots = vec![root.path().to_path_buf()];
        assert!(
            dial_file_resolves(&roots, "calm dial"),
            "the request name normalizes to the file"
        );
        assert!(
            dial_file_resolves(&roots, "calm_dial"),
            "the saved form resolves as-is"
        );
        assert!(
            !dial_file_resolves(&roots, "missing"),
            "an absent file does not"
        );
        assert!(
            !dial_file_resolves(&[], "calm dial"),
            "no root proves nothing"
        );
        assert!(
            !dial_file_resolves(&roots, ""),
            "an empty name claims no file (the unsaved compute)"
        );
        // A file under a DIFFERENT category folder never resolves: the verbatim
        // form admits only the same folder as its first component.
        let other = tempfile::tempdir().expect("other root");
        std::fs::create_dir_all(other.path().join("loras")).expect("loras");
        std::fs::write(other.path().join("loras/calm_dial.safetensors"), b"x").expect("file");
        assert!(
            !dial_file_resolves(&[other.path().to_path_buf()], "calm_dial"),
            "the dials/ seat is the law"
        );
    }

    /// The dial-file existence law at the queue door (owner ruling 2026-12-10): a rack row naming a
    /// dial file the models library does not have refuses HERE - before any row queues and before
    /// any VRAM cycle can start - with the MODEL_MISSING word, naming the row, the file and its
    /// folder. Both rack arms ride the wall (the video passthrough and the `h3Edit.ref2img` still);
    /// rows whose dials all exist queue untouched; INACTIVE rows are never stat-ed (the rack's own
    /// activity law drops them, so they can never fail at PREPARE either); and a row with no rack
    /// at all is untouched.
    #[test]
    fn a_rack_dial_file_the_library_does_not_have_refuses_at_the_queue() {
        let shelf = tempfile::TempDir::new().expect("a temp models root");
        std::fs::create_dir_all(shelf.path().join("loras/dials")).expect("the dial folder");
        std::fs::write(shelf.path().join("loras/dials/h3_motion.safetensors"), b"x")
            .expect("a dial file on the shelf");
        let roots = vec![shelf.path().to_path_buf()];

        // (1) The VIDEO arm: the rack rides the passthrough key into the plan's extras.
        let video = |rack: &str| {
            let mut request = h3_slots("minimax_h3");
            extend(
                &mut request,
                &format!(
                    r#"{{"h3":{{"mode":"I2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0}},"images":["deas-inputs/first.png"],"dials":{rack}}}"#
                ),
            );
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect("the shape wall admits a plausible rack; the shelf is the question")
                .plan()
        };
        let present = video(r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5}]"#);
        check_dial_rack_files(&present, Some(&roots))
            .expect("the file sits in <models root>/loras/dials");
        let absent = video(
            r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5},{"dial":"dials/ghost.safetensors","strength":1}]"#,
        );
        let verdict = body(
            check_dial_rack_files(&absent, Some(&roots))
                .expect_err("a dial the shelf does not have is a queue refusal, not a spent cycle"),
        );
        assert_eq!(verdict["error"], "MODEL_MISSING", "{verdict}");
        assert_eq!(verdict["reason"], "modelMissing", "{verdict}");
        assert!(
            hint_names(&verdict, "dials[1]: dials/ghost.safetensors")
                && hint_names(&verdict, "loras/dials"),
            "the refusal names the row, the file and the folder: {verdict}"
        );

        // (2) The STILL arm (the `h3Edit.ref2img` Director): the same wall, same words.
        let still = |rack: &str| {
            fill(
                "minimax-h3",
                "i2i",
                None,
                &sheet(r#"{"families":{"minimax-h3":{"denoise":1.0}}}"#),
                Some(&extras(&format!(
                    r#"{{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"}},"inputImage":"deas-inputs/pic.png","h3Edit":{{"shiftVideo":1.0,"shiftAudio":1.0,"audioVae":"minimax_h3/audio_vae.safetensors","ref2img":true}},"dials":{rack}}}"#
                ))),
            )
            .expect("the Director still arm fills")
            .plan()
        };
        let still_absent = still(r#"[{"dial":"dials/ghost.safetensors","strength":1}]"#);
        let verdict = body(
            check_dial_rack_files(&still_absent, Some(&roots))
                .expect_err("the still arm rides the same shelf law"),
        );
        assert_eq!(verdict["error"], "MODEL_MISSING", "{verdict}");
        assert!(
            hint_names(&verdict, "dials[0]: dials/ghost.safetensors")
                && hint_names(&verdict, "loras/dials"),
            "{verdict}"
        );
        check_dial_rack_files(
            &still(r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5}]"#),
            Some(&roots),
        )
        .expect("the still arm admits a dial the shelf has");

        // (3) The rack's own activity law: an OFF row or a ZERO-STRENGTH row never loads its
        // file, so it can never fail at PREPARE - the wall does not refuse it (a NEW refusal
        // would break rows that work today).
        check_dial_rack_files(
            &video(r#"[{"dial":"dials/ghost.safetensors","strength":1,"on":false}]"#),
            Some(&roots),
        )
        .expect("an off row never loads its file");
        check_dial_rack_files(
            &video(r#"[{"dial":"dials/ghost.safetensors","strength":0}]"#),
            Some(&roots),
        )
        .expect("a zero-strength row never loads its file");

        // (4) A row with no rack at all is untouched: the wall reads the ARRAY key only.
        let mut no_rack = h3_slots("minimax_h3");
        extend(
            &mut no_rack,
            r#"{"h3":{"mode":"I2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0},"images":["deas-inputs/first.png"]}"#,
        );
        let plain = fill("minimax-h3", "video", None, &sheet("{}"), Some(&no_rack))
            .expect("the dial-free video row fills")
            .plan();
        check_dial_rack_files(&plain, Some(&roots)).expect("no rack, no stat");

        // (5) No readable models root is the honest "cannot prove it" answer, same as the
        // upscale-model wall.
        let blind = check_dial_rack_files(&absent, None)
            .expect_err("a shelf that cannot be stat-ed never admits the row");
        let verdict = body(blind);
        assert_eq!(verdict["reason"], "maintenanceActive", "{verdict}");
        assert!(
            hint_names(&verdict, "no configured models folder is readable"),
            "{verdict}"
        );

        // (6) A subfolder dial resolves inside the same seat: the loader takes the dial's own
        // relative path, and so does the wall.
        std::fs::create_dir_all(shelf.path().join("loras/dials/sub")).expect("the subfolder");
        std::fs::write(
            shelf.path().join("loras/dials/sub/h3_calm.safetensors"),
            b"x",
        )
        .expect("a subfoldered dial on the shelf");
        check_dial_rack_files(
            &video(r#"[{"dial":"dials/sub/h3_calm.safetensors","strength":-0.5}]"#),
            Some(&roots),
        )
        .expect("a subfoldered dial resolves under loras/dials");
    }

    /// The write-gate half of the shelf law (owner ruling 2026-12-06, the second ask): a stored
    /// default is the shape of every dial-free row of its scope, so a model name the library does not
    /// have is refused where it is TYPED. One deliberate softness: no readable models root is not a
    /// refusal here - the settings surface must not require the owned environment to be open - while
    /// the queue wall keeps the strict posture and refuses the row it cannot prove.
    #[test]
    fn a_stored_model_name_the_library_does_not_have_refuses_at_the_write() {
        let shelf = tempfile::TempDir::new().expect("a temp models root");
        std::fs::create_dir_all(shelf.path().join("upscale_models")).expect("the shelf folder");
        std::fs::write(
            shelf
                .path()
                .join("upscale_models/2x-AnimeSharpV4_RCAN.safetensors"),
            b"x",
        )
        .expect("a listed model file");
        let roots = vec![shelf.path().to_path_buf()];
        let block = |text: &str| -> Dials {
            serde_json::from_str(text).expect("a stored sheet block parses")
        };
        sheet_key_refusal(
            "anima",
            "upscale",
            &block(r#"{"upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors"}"#),
            Some(&roots),
        )
        .expect("the file sits on the shelf, so the write is nobody's business");
        let problem = sheet_key_refusal(
            "anima",
            "upscale",
            &block(r#"{"upscaleModel":"4x-UltraSharp.safetensors"}"#),
            Some(&roots),
        )
        .expect_err("a stored default shapes every dial-free row of its scope");
        assert!(
            problem.contains("dials.upscaleModel: 4x-UltraSharp.safetensors"),
            "{problem}"
        );
        assert!(problem.contains("upscale_models"), "{problem}");
        // The second seat, and the softness in both directions.
        sheet_key_refusal(
            "anima",
            "refine",
            &block(r#"{"refine":{"width":1536,"height":1536,"denoise":0.4,"upscaleModel":"nope.safetensors"}}"#),
            None,
        )
        .expect("an unreadable shelf is not PROVEN wrong at the write");
        let problem = sheet_key_refusal(
            "anima",
            "refine",
            &block(r#"{"refine":{"width":1536,"height":1536,"denoise":0.4,"upscaleModel":"nope.safetensors"}}"#),
            Some(&roots),
        )
        .expect_err("a proven absence is");
        assert!(
            problem.contains("dials.refine.upscaleModel: nope.safetensors"),
            "{problem}"
        );
        // A narrower fault keeps its own sentence: a key the mode cannot run is refused by the mode
        // wall, not by the shelf, even when the name is also absent.
        let problem = sheet_key_refusal(
            "minimax-h3",
            "t2v",
            &block(r#"{"upscaleModel":"4x-UltraSharp.safetensors"}"#),
            Some(&roots),
        )
        .expect_err("the arm wall answers first");
        assert!(problem.contains("image-arm vocabulary"), "{problem}");
    }

    /// The receipt half of the same law: a row that supplied its own compiler-level `upscaleModel`
    /// / `refine` / `latentUpscale` was accepted and then echoed the seat as `none null` (measured
    /// live on 0.3.97), because the ladder only carries the DIAL seat. The envelope must name what the
    /// row will actually run; a value that came from the sheet keeps `combo`.
    #[test]
    fn a_row_that_names_its_own_model_sees_it_on_its_own_receipt() {
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"in/seed.png","upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors","inputResize":{"width":1024,"height":1024,"crop":"disabled"}}"#,
        );
        let dials = Dials {
            width: Some(1024),
            height: Some(1024),
            ..Dials::default()
        };
        let plan = fill(
            "anima",
            "upscale",
            Some(&dials),
            &sheet("{}"),
            Some(&request),
        )
        .expect("the row carries its own model and resize")
        .plan();
        assert_eq!(dial_source(&plan.fields, "upscaleModel"), "request");
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"in/seed.png","refine":{"width":1536,"height":1536,"denoise":0.4}}"#,
        );
        let dials = Dials {
            denoise: Some(0.4),
            ..Dials::default()
        };
        let plan = fill("sdxl", "refine", Some(&dials), &sheet("{}"), Some(&request))
            .expect("the row carries its own refine")
            .plan();
        assert_eq!(dial_source(&plan.fields, "refine"), "request");
        // The worse case, measured live on the build that fixed only the first one: the combo carries a
        // stored model AND the row names its own. The row wins, so the receipt must name the ROW's
        // model - echoing the sheet's would describe a render that will not happen.
        let stored = sheet(
            r#"{"combos":{"anima:upscale":{"upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors"}}}"#,
        );
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"in/seed.png","upscaleModel":"RealESRGAN_x4plus.pth","inputResize":{"width":1024,"height":1024,"crop":"disabled"}}"#,
        );
        let dials = Dials {
            width: Some(1024),
            height: Some(1024),
            denoise: Some(0.5),
            ..Dials::default()
        };
        let plan = fill("anima", "upscale", Some(&dials), &stored, Some(&request))
            .expect("the row overrides the stored model")
            .plan();
        assert_eq!(dial_source(&plan.fields, "upscaleModel"), "request");
        assert_eq!(
            dial_value(&plan.fields, "upscaleModel"),
            Some(json!("RealESRGAN_x4plus.pth")),
            "the receipt names the model the row will actually run"
        );
    }

    #[test]
    fn the_write_gate_accepts_the_knobs_a_combo_can_run() {
        let dials: Dials = serde_json::from_str(
            r#"{"imageCompression":2,"refine":{"width":1536,"height":1536,"denoise":0.35,"upscaleModel":"4x-UltraSharp.safetensors","tiled":{"tileWidth":512,"tileHeight":512,"overlap":64}}}"#,
        )
        .expect("test dials parse");
        sheet_key_refusal("anima", "refine", &dials, None).expect("a refine combo runs both keys");
        let film: Dials = serde_json::from_str(
            r#"{"videoCompression":19,"latentUpscale":{"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2,"steps":8,"denoise":0.5}}"#,
        )
        .expect("test dials parse");
        sheet_key_refusal("minimax-h3", "t2v", &film, None).expect("an H3 film runs both keys");
        let still: Dials = serde_json::from_str(
            r#"{"latentUpscale":{"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","regenerate":{"lora":"Minimax\\open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors","target":"2K","start":0.4}}}"#,
        )
        .expect("test dials parse");
        sheet_key_refusal("minimax-h3", "i2i", &still, None)
            .expect("a Hi-Res Regenerate recipe is storable on an H3 still combo");
    }

    /// The hole this leg closes (live, 2026-12-06): a stored or supplied `{model, scale}` on an H3
    /// combo passed the door, queued, and died at PREPARE with the compiler's own words after the
    /// VRAM handoff had bought the card. Both arms now answer at the door with the compiler's own
    /// predicate (`jobs_video::latent_upscale_settings_valid`), and a value a sheet stored before
    /// the law was an injection-time drop with its reason named.

    #[test]
    fn request_dial_beats_the_combo_tier() {
        let sheet = sheet(r#"{"combos":{"anima:t2i":{"steps":35}}}"#);
        let dials = Dials {
            steps: Some(12),
            ..Dials::default()
        };
        let plan = fill("anima", "t2i", Some(&dials), &sheet, None)
            .expect("request dials fill")
            .plan();
        assert_eq!(dial_value(&plan.fields, "steps"), Some(json!(12)));
        assert_eq!(dial_source(&plan.fields, "steps"), "request");
    }

    #[test]
    fn floors_supply_seed_mode_format_and_compression() {
        let plan = fill("anima", "t2i", None, &sheet("{}"), None)
            .expect("bare fill")
            .plan();
        assert_eq!(dial_value(&plan.fields, "seedMode"), Some(json!("random")));
        assert_eq!(dial_value(&plan.fields, "imageFormat"), Some(json!("png")));
        assert_eq!(
            dial_value(&plan.fields, "imageCompression"),
            Some(json!(44))
        );
        let seed = plan.seed.as_u64().expect("a random seed is drawn");
        assert!(seed <= u64::from(u32::MAX), "the stock seed domain");
        assert_eq!(plan.seed_value_source, "floor");
    }

    #[test]
    fn fixed_seed_without_a_seed_names_the_missing_key() {
        let dials = Dials {
            seed_mode: Some("fixed".to_owned()),
            ..Dials::default()
        };
        let refused = fill("anima", "t2i", Some(&dials), &sheet("{}"), None)
            .expect_err("fixed seedMode without a seed refuses");
        let body = body(refused);
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "seed") && hint_names(&body, "seedMode"));
    }

    #[test]
    fn fixed_seed_uses_the_requested_value() {
        let dials = Dials {
            seed_mode: Some("fixed".to_owned()),
            ..Dials::default()
        };
        let plan = fill(
            "anima",
            "t2i",
            Some(&dials),
            &sheet("{}"),
            Some(&extras(r#"{"seed":42}"#)),
        )
        .expect("an explicit seed satisfies fixed seedMode")
        .plan();
        assert_eq!(plan.seed, json!(42));
        assert_eq!(plan.seed_value_source, "request");
    }

    #[test]
    fn random_seed_draws_differ_across_calls() {
        let first = fill("anima", "t2i", None, &sheet("{}"), None)
            .expect("first fill")
            .plan();
        let second = fill("anima", "t2i", None, &sheet("{}"), None)
            .expect("second fill")
            .plan();
        assert_ne!(first.seed, second.seed);
    }

    #[test]
    fn seed_outside_the_json_safe_range_refuses() {
        let body = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"seed":"42"}"#)),
            )
            .expect_err("a string seed refuses"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "seed"));
    }

    #[test]
    fn t2i_drops_a_ladder_denoise_and_records_the_law() {
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.6}}}"#);
        let plan = fill("anima", "t2i", None, &sheet, None)
            .expect("bare fill")
            .plan();
        assert_eq!(dial_value(&plan.fields, "denoise"), None);
        assert!(
            plan.dropped
                .iter()
                .any(|dropped| dropped.field == "denoise"),
            "the drop is recorded, not silent: {:?}",
            plan.dropped
        );
    }

    #[test]
    fn t2i_refuses_a_key_the_mode_does_not_run() {
        let body = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"inputImage":"deas-inputs/pic.png"}"#)),
            )
            .expect_err("t2i carries no inputImage"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "inputImage"));
    }

    #[test]
    fn i2i_refuses_a_missing_input_image_by_name() {
        let body = body(
            fill("anima", "i2i", None, &sheet("{}"), None).expect_err("i2i needs a source image"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "inputImage"));
    }

    #[test]
    fn i2i_pairs_a_request_input_image_with_a_ladder_denoise() {
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.5}}}"#);
        let mut request = full_slots();
        extend(&mut request, r#"{"inputImage":"deas-inputs/pic.png"}"#);
        let plan = fill("anima", "i2i", None, &sheet, Some(&request))
            .expect("i2i fills")
            .plan();
        let intent = plan
            .complete_or_refuse()
            .expect("slots landed, so complete");
        assert_eq!(intent["inputImage"], "deas-inputs/pic.png");
        assert_eq!(intent["denoise"], 0.5);
        assert_eq!(intent["recipeId"], IMAGE_RECIPE_ID);
        assert_eq!(intent["version"], 1);
    }

    #[test]
    fn i2i_without_a_denoise_value_refuses_naming_denoise() {
        let body = body(
            fill(
                "anima",
                "i2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"inputImage":"deas-inputs/pic.png"}"#)),
            )
            .expect_err("compile pairs denoise with inputImage"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "denoise"));
    }

    #[test]
    fn inpaint_refuses_input_resize_because_of_the_mask_law() {
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#);
        let body = body(
            fill(
                "anima",
                "inpaint",
                None,
                &sheet,
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png",
                        "inputMask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png",
                        "inputResize":{"width":1024,"height":1024,"crop":"disabled"}}"#,
                )),
            )
            .expect_err("a mask paints an unresized source"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "inputResize"));
    }

    #[test]
    fn inpaint_names_its_missing_mask() {
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#);
        let body = body(
            fill(
                "anima",
                "inpaint",
                None,
                &sheet,
                Some(&extras(r#"{"inputImage":"deas-inputs/pic.png"}"#)),
            )
            .expect_err("inpaint needs a mask"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "inputMask"));
    }

    #[test]
    fn inpaint_completes_with_a_mask_and_blur() {
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#);
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"deas-inputs/pic.png",
                "inputMask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png",
                "maskBlur":16}"#,
        );
        let plan = fill("anima", "inpaint", None, &sheet, Some(&request))
            .expect("inpaint fills")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["maskBlur"], 16);
        assert!(!intent
            .as_object()
            .expect("object")
            .contains_key("inputResize"));
    }

    #[test]
    fn inpaint_admits_content_addressed_masks_and_refuses_their_near_forms() {
        // PR12 decision 1: the queue door's mask wall consults the SAME widened
        // grammar — a content-addressed placement passes exactly where the uuid
        // form passes; 63-hex and uppercase-hex stems refuse with the door's own
        // word, and the receipt echoes the row's own placement.
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#);
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"deas-inputs/pic.png",
                "inputMask":"deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png"}"#,
        );
        let plan = fill("anima", "inpaint", None, &sheet, Some(&request))
            .expect("a content-addressed mask fills")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(
            intent["inputMask"],
            json!(
                "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png"
            )
        );
        for bad in [
            "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3.png",
            "deas-masks/9F2C6B1D4E7A8053C1B9D6F0E2A4C7891B3D5F0A2C4E6B8D0F1A3C5E7B9D1F3A.png",
        ] {
            let body = body(
                fill(
                    "anima",
                    "inpaint",
                    None,
                    &sheet,
                    Some(&extras(&format!(
                        r#"{{"inputImage":"deas-inputs/pic.png","inputMask":"{bad}"}}"#
                    ))),
                )
                .expect_err("the near-form refuses"),
            );
            assert_eq!(body["reason"], "bodyInvalid");
            assert!(hint_names(&body, "inputMask"));
        }
    }

    /* ------- PR13 stage 1: the regions door walls ------- */

    /// PR13 stage 3 (owner direction 2026-12-15): the inpaint mode ADMITS `regions` —
    /// the inpaint leg preserves the unmasked source while the regions chain pushes
    /// regional prompts into the edited sections in ONE render. The row fills (no
    /// modeUnsupported); the compiler composes the two legs (pinned in jobs_tests). A
    /// mask locator is used because the owner's fine-detail lanes are mask-shaped.
    #[test]
    fn inpaint_admits_regions_by_the_mode_wall() {
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#);
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"deas-inputs/pic.png",
                "inputMask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png",
                "regions":[{"mask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png","prompt":"x"}]}"#,
        );
        fill("anima", "inpaint", None, &sheet, Some(&request)).expect("inpaint admits regions");
    }

    /// The mode wall, second seat (PR13 stage 1 N9, orchestrator ruling): the upscale mode
    /// refuses `regions` the same way — at the mode's denoise-0 floor a region conditioning
    /// can never be visible, so the key would be a silent no-op here. The same
    /// forbids-before-unknown-key wall answers `modeUnsupported` naming it.
    #[test]
    fn upscale_refuses_regions_by_the_mode_wall() {
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.0}}}"#);
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"deas-inputs/pic.png",
                "inputResize":{"width":1024,"height":1024,"crop":"disabled"},
                "upscaleModel":"4x-UltraSharp.safetensors",
                "regions":[{"area":{"x":0,"y":0,"width":0.5,"height":0.5},"prompt":"x"}]}"#,
        );
        let body = body(
            fill("anima", "upscale", None, &sheet, Some(&request))
                .expect_err("upscale refuses regions"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(
            hint_names(&body, "mode 'upscale' does not run key 'regions'"),
            "the mode table's own sentence: {body}"
        );
    }

    /// The H3 pairing wall (compile mirror): regions + h3Edit answers `modeUnsupported`
    /// at the door, so the row never spends a cycle to die at the drain.
    #[test]
    fn regions_refuse_the_h3_pairing_by_name() {
        let sheet = sheet(r#"{"families":{"minimax-h3":{"denoise":1}}}"#);
        let request = extras(
            r#"{
                "checkpoint": "minimax_h3/model.safetensors",
                "positivePrompt": "a lighthouse at dusk",
                "outputPrefix": "agent/run",
                "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
                "inputImage": "deas-inputs/pic.png",
                "h3Edit": {"shiftVideo": 10, "shiftAudio": 3},
                "regions": [{"area": {"x":0,"y":0,"width":0.5,"height":0.5}, "prompt": "x"}]
            }"#,
        );
        let body = body(
            fill("minimax-h3", "i2i", None, &sheet, Some(&request))
                .expect_err("the H3 arm refuses regions"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "regions"), "names the key: {body}");
        assert!(hint_names(&body, "silent no-op"), "names the law: {body}");
        // The same row WITHOUT regions fills (the wall refuses the pair, not the key).
        let plain = extras(
            r#"{
                "checkpoint": "minimax_h3/model.safetensors",
                "positivePrompt": "a lighthouse at dusk",
                "outputPrefix": "agent/run",
                "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
                "inputImage": "deas-inputs/pic.png",
                "h3Edit": {"shiftVideo": 10, "shiftAudio": 3}
            }"#,
        );
        fill("minimax-h3", "i2i", None, &sheet, Some(&plain))
            .expect("the H3 still fills without regions");
    }

    /// The receipt echo: `regions` is content — the row's own value rides the fields array
    /// under the request tier, exactly as `inputMask` does; a row without the key carries
    /// no entry (nothing is invented).
    #[test]
    fn regions_ride_the_receipt_echo() {
        let regions = json!([{"mask": "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png", "prompt": "x", "weight": 0.5}]);
        let mut request = full_slots();
        request.insert("regions".to_owned(), regions.clone());
        let plan = fill(
            "anima",
            "t2i",
            None,
            &DefaultsSheet::default(),
            Some(&request),
        )
        .expect("t2i carries regions")
        .plan();
        let field = plan
            .fields
            .iter()
            .find(|field| field.field == "regions")
            .expect("the receipt echoes the row's own regions");
        assert_eq!(field.source, "request");
        assert_eq!(field.value, regions);
        // The intent carries the key verbatim for compile.
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["regions"], regions);
        // A row without the key carries no entry.
        let plain = fill(
            "anima",
            "t2i",
            None,
            &DefaultsSheet::default(),
            Some(&full_slots()),
        )
        .expect("bare t2i fills")
        .plan();
        assert!(
            !plain.fields.iter().any(|field| field.field == "regions"),
            "nothing is invented"
        );
    }

    /// The shape wall mirrors compile's closed grammar: the empty array, the 1..8 cap,
    /// the exactly-one locator, the area bounds, the closed entry keys and the
    /// prompt/weight/order laws all answer `bodyInvalid` naming the seat.
    #[test]
    fn regions_refuse_bad_shapes_at_the_door_wall() {
        let area = json!({"x":0,"y":0,"width":0.5,"height":0.5});
        let mut bad: Vec<Value> = vec![
            json!([]),
            json!(vec![json!({"area": area, "prompt": "x"}); 9]),
            json!("regions"),
            json!({}),
            json!([{"area": area, "prompt": "x", "extra": 1}]),
            json!([{"area": area, "prompt": ""}]),
            json!([{"area": area}]),
            json!([{"prompt": "x"}]),
            json!([{"mask": "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png", "area": area, "prompt": "x"}]),
            json!([{"mask": "mask:inpaint/1", "prompt": "x"}]),
            json!([{"area": {"x":0,"y":0,"width":0,"height":0.5}, "prompt": "x"}]),
            json!([{"area": {"x":0.6,"y":0,"width":0.5,"height":0.5}, "prompt": "x"}]),
            json!([{"area": {"x":0,"y":0,"width":1.5,"height":0.5}, "prompt": "x"}]),
            json!([{"area": {"x":0,"y":0,"width":0.5}, "prompt": "x"}]),
            json!([{"area": area, "prompt": "x", "weight": 10.5}]),
            json!([{"area": area, "prompt": "x", "order": -1}]),
        ];
        // The second entry of a two-entry array refuses too (the seat is named).
        bad.push(json!([
            {"area": area, "prompt": "x"},
            {"mask": "library/not-a-mask.png", "prompt": "y"}
        ]));
        for entry in bad {
            let mut request = full_slots();
            request.insert("regions".to_owned(), entry.clone());
            let body = body(
                fill(
                    "anima",
                    "t2i",
                    None,
                    &DefaultsSheet::default(),
                    Some(&request),
                )
                .expect_err("the bad shape refuses"),
            );
            assert_eq!(body["reason"], "bodyInvalid", "{entry}: {body}");
        }
        // The good shape fills and echoes.
        let mut request = full_slots();
        request.insert(
            "regions".to_owned(),
            json!([{"mask": "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png", "prompt": "x"}]),
        );
        fill(
            "anima",
            "t2i",
            None,
            &DefaultsSheet::default(),
            Some(&request),
        )
        .expect("the good shape fills");
    }

    /// The non-image modes: `regions` is not in the video arm's passthrough set, so a
    /// video row carrying it answers `bodyInvalid` at the passthrough wall — regions are
    /// IMAGE-mode vocabulary, by grammar, not by a mode gate here.
    #[test]
    fn regions_refuse_a_video_mode_at_the_passthrough_wall() {
        // The rejection rides the extras loop itself (regions is not in the video arm's
        // passthrough set), so the row needs nothing else to answer.
        let body = body(
            fill(
                "minimax-h3",
                "video",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"regions":[{"area":{"x":0,"y":0,"width":0.5,"height":0.5},"prompt":"x"}]}"#,
                )),
            )
            .expect_err("the video door refuses regions"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "regions"), "names the key: {body}");
    }

    #[test]
    fn the_receipt_echoes_the_rows_own_input_mask_under_the_request_tier() {
        // PR12 F1 (design §2): the envelope's fields array carries the row's OWN mask
        // value — the placement form echoes as given here; the slot form resolves at
        // the door before fill, so the value this echo reads IS the resolved
        // placement. The key still rides the extras name list, and a row without the
        // key invents no entry.
        let sheet_with_denoise = sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#);
        let placement =
            "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png";
        let mut request = full_slots();
        extend(
            &mut request,
            &format!(r#"{{"inputImage":"deas-inputs/pic.png","inputMask":"{placement}"}}"#),
        );
        let plan = fill(
            "anima",
            "inpaint",
            None,
            &sheet_with_denoise,
            Some(&request),
        )
        .expect("inpaint fills")
        .plan();
        let envelope = serde_json::to_value(plan.envelope()).expect("serializes");
        let echoed: Vec<&Value> = envelope["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .filter(|field| field["field"] == "inputMask")
            .collect();
        assert_eq!(
            echoed.len(),
            1,
            "exactly one inputMask entry rides the receipt"
        );
        assert_eq!(
            echoed[0]["source"], "request",
            "the row's own value answers under the request tier — never a sheet's"
        );
        assert_eq!(echoed[0]["value"], json!(placement));
        // The existing receipt law is unchanged: the key still rides the extras
        // name list, and the ladder's own entries keep their tiers.
        assert!(envelope["extras"]
            .as_array()
            .is_some_and(|names| names.contains(&json!("inputMask"))));
        assert_eq!(
            plan.dial("denoise"),
            Some(json!(0.8)),
            "the sheet dial still rides its own tier"
        );
        assert_eq!(
            envelope["fields"]
                .as_array()
                .expect("fields")
                .iter()
                .find(|field| field["field"] == "denoise")
                .expect("the denoise entry")["source"],
            "family"
        );
        // A row WITHOUT the key invents no entry: the bare t2i fill carries none.
        let bare = fill("anima", "t2i", None, &sheet("{}"), None)
            .expect("bare fill")
            .plan();
        let bare_envelope = serde_json::to_value(bare.envelope()).expect("serializes");
        assert!(
            !bare_envelope["fields"]
                .as_array()
                .expect("fields")
                .iter()
                .any(|field| field["field"] == "inputMask"),
            "no inputMask entry is invented for a row without the key"
        );
    }

    #[test]
    fn missing_slots_name_every_open_gap() {
        let plan = fill("anima", "t2i", None, &sheet("{}"), None)
            .expect("bare fill")
            .plan();
        let expected = vec!["checkpoint", "diffusion", "outputPrefix", "positivePrompt"];
        assert_eq!(plan.missing_slots(), expected);
        assert_eq!(
            plan.complete_or_refuse().expect_err("slots stay open"),
            expected
        );
    }

    #[test]
    fn a_checkpoint_family_does_not_gate_the_diffusion_slot() {
        let plan = fill("sdxl", "t2i", None, &sheet("{}"), None)
            .expect("bare fill")
            .plan();
        assert!(!plan.missing_slots().contains(&"diffusion"));
    }

    #[test]
    fn complete_request_emits_exactly_the_key_law() {
        let plan = fill("anima", "t2i", None, &sheet("{}"), Some(&full_slots()))
            .expect("fills")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        let object = intent.as_object().expect("a flat intent object");
        for field in REQUIRED_FIELDS {
            assert!(object.contains_key(field), "required {field} missing");
        }
        // 13 required + family + imageFormat + imageCompression + diffusion, and nothing
        // else: no ladder vocabulary words, no floor rows compile never counts.
        assert_eq!(object.len(), 17, "{:?}", object.keys().collect::<Vec<_>>());
        for stray in ["seedMode", "batch", "denoise"] {
            assert!(!object.contains_key(stray), "{stray} must never appear");
        }
        assert_eq!(object["family"], "anima");
        assert_eq!(object["negativePrompt"], "");
    }

    #[test]
    fn negative_prompt_falls_through_to_stock_then_to_empty() {
        let stock = fill("moss-image", "t2i", None, &sheet("{}"), None)
            .expect("moss fills")
            .plan();
        let negative = dial_value(&stock.fields, "negativePrompt").expect("stock supplies one");
        assert_eq!(dial_source(&stock.fields, "negativePrompt"), "stock");
        assert!(negative.as_str().is_some_and(|text| !text.is_empty()));

        let bare = fill("sdxl", "t2i", None, &sheet("{}"), None)
            .expect("sdxl fills")
            .plan();
        assert_eq!(dial_value(&bare.fields, "negativePrompt"), None);
        // Only the prompt/naming/model slots stay open: the ladder filled every range.
        assert_eq!(
            bare.missing_slots(),
            vec!["checkpoint", "outputPrefix", "positivePrompt"]
        );
        let intent = fill(
            "sdxl",
            "t2i",
            None,
            &sheet("{}"),
            Some(&extras(
                r#"{"checkpoint":"xl/base.safetensors","positivePrompt":"x","outputPrefix":"agent/r"}"#,
            )),
        ).expect("checkpoint family fills").plan()
        .complete_or_refuse()
        .expect("complete");
        assert_eq!(intent["negativePrompt"], "");
    }

    #[test]
    fn envelope_bytes_are_stable_for_the_same_fill() {
        let mut first = fill("anima", "t2i", None, &sheet("{}"), None)
            .expect("first fill")
            .plan();
        let mut second = fill("anima", "t2i", None, &sheet("{}"), None)
            .expect("second fill")
            .plan();
        // Only the drawn seed may differ; the schema and field order cannot drift.
        first.seed = json!(0);
        second.seed = json!(0);
        assert_eq!(
            serde_json::to_string(&first.envelope()).expect("the envelope serializes"),
            serde_json::to_string(&second.envelope()).expect("the envelope serializes")
        );
    }

    #[test]
    fn envelope_carries_the_api_version_and_recipe_identity() {
        let plan = fill("sdxl", "t2i", None, &sheet("{}"), None)
            .expect("bare fill")
            .plan();
        let envelope = serde_json::to_value(plan.envelope()).expect("serializes");
        assert_eq!(envelope["apiVersion"], ENVELOPE_VERSION);
        assert_eq!(envelope["family"], "sdxl");
        assert_eq!(envelope["mode"], "t2i");
        assert_eq!(envelope["recipe"]["recipeId"], IMAGE_RECIPE_ID);
        assert_eq!(envelope["recipe"]["version"], 1);
        assert_eq!(envelope["seed"]["mode"], "random");
        assert_eq!(envelope["seed"]["modeSource"], "floor");
        assert!(envelope["fields"].is_array());
        assert_eq!(envelope["missingSlots"][0], "checkpoint");
    }

    #[test]
    fn the_refmod_mode_word_is_the_h3_only_export_arm() {
        // E28 (LEG AF2-M24c): `refmod` left the Deferred class — it is the
        // drainable RefMod export ROW. The word still answers `modeUnsupported`
        // for a foreign family (the H3-only ruling, now naming the reason, not a
        // planned leg); only `minimax-h3` (or an omitted family) runs it.
        let refused = fill("anima", "refmod", None, &sheet("{}"), None)
            .expect_err("anima has no RefMod export arm");
        let refusal = body(refused);
        assert_eq!(refusal["reason"], "modeUnsupported");
        assert!(
            hint_names(&refusal, "minimax-h3") && hint_names(&refusal, "cannot run it"),
            "the hint names the one family and the reason: {refusal}"
        );
        let refused = fill("minimax-h3-hyperflow", "refmod", None, &sheet("{}"), None)
            .expect_err("no export arm is proven for the HyperFlow row");
        assert_eq!(body(refused)["reason"], "modeUnsupported");
        // An omitted family (the door passes "") is the one family, not a refusal
        // class of its own — the grammar walls answer instead (both-empty here).
        let refused = fill("", "refmod", None, &sheet("{}"), Some(&extras("{}")))
            .expect_err("the default family still meets the at-least-one wall");
        let refusal = body(refused);
        assert_eq!(refusal["reason"], "bodyInvalid");
        assert!(hint_names(&refusal, "at least one"));
    }

    #[test]
    fn the_dialmake_row_fills_the_closed_request_map_not_a_plan() {
        // OWNER RULING 2026-12-10 21:55: the DialMakeExport arm returns the
        // request map the stock validator holds — no IntentPlan, no ladder
        // fields, no seed, no slots — VERBATIM (normalization is stock-side in
        // the graph compile, one home). An omitted family is legal (the
        // creation door requires none); the map rides unchanged.
        let request = extras(
            r#"{
                "model": "MiniMaxH3/h3_motion.safetensors",
                "pairs": "a calm face ||| a tense face\n# the comment line",
                "name": "calm dial",
                "subjects": "a young woman"
            }"#,
        );
        let outcome = fill("", "dialmake", None, &sheet("{}"), Some(&request))
            .expect("the closed grammar fills");
        let dial = match outcome {
            FillOutcome::DialMake(request) => request,
            FillOutcome::Plan(_) => panic!("the dialmake arm never fills a render plan"),
            FillOutcome::Export(_) => panic!("the dialmake arm is not the refmod export"),
        };
        assert_eq!(
            dial,
            Value::Object(request.clone()),
            "the map rides verbatim"
        );
        // The H3 family word itself is legal (the one family the row runs).
        let with_family = fill("minimax-h3", "dialmake", None, &sheet("{}"), Some(&request))
            .expect("the H3 family runs the row");
        assert!(matches!(with_family, FillOutcome::DialMake(_)));
    }

    #[test]
    fn the_dialmake_row_refuses_foreign_families_and_breaks_the_stock_grammar() {
        // The family law is the H3-only ruling, `modeUnsupported` naming the
        // reason; the grammar is the ONE stock validator, `bodyInvalid` with the
        // stock sentence (the offending key named). Nothing fills a plan.
        let request = extras(r#"{"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b"}"#);
        for family in ["anima", "sdxl", "minimax-h3-hyperflow"] {
            let error = fill(family, "dialmake", None, &sheet("{}"), Some(&request))
                .expect_err("a foreign family cannot run the row");
            let refusal = body(error);
            assert_eq!(refusal["reason"], "modeUnsupported", "{family}: {refusal}");
            assert!(
                refusal["hint"]
                    .as_str()
                    .is_some_and(|h| h.contains("dialmake")),
                "{family}: {refusal}"
            );
        }
        // The stock validator's own walls refuse by name.
        let unknown = extras(r#"{"model":"m","pairs":"a ||| b","grain":1}"#);
        let error = fill("", "dialmake", None, &sheet("{}"), Some(&unknown))
            .expect_err("an unknown key is refused");
        let refusal = body(error);
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(
            refusal["hint"]
                .as_str()
                .is_some_and(|h| h.contains("grain")),
            "the stock sentence names the key: {refusal}"
        );
        let pairs = extras(r#"{"model":"m","pairs":"no separator"}"#);
        let error = fill("", "dialmake", None, &sheet("{}"), Some(&pairs))
            .expect_err("the pairs law is the stock validator's");
        assert_eq!(body(error)["reason"], "bodyInvalid");
        // M1 (PRF2-A): the subjects presence law is the stock validator's too - a
        // subjects-less request refuses bodyInvalid naming the key (the maker node
        // validates it; the row would spend the whole cycle dying at backend
        // validation).
        let no_subjects = extras(r#"{"model":"m","pairs":"a ||| b"}"#);
        let error = fill("", "dialmake", None, &sheet("{}"), Some(&no_subjects))
            .expect_err("a subjects-less row is refused at the door");
        let refusal = body(error);
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(
            refusal["hint"]
                .as_str()
                .is_some_and(|h| h.contains("subjects")),
            "the stock sentence names the key: {refusal}"
        );
        // A render body (model + positivePrompt + slots) is refused by the closed
        // key set, naming the foreign keys — the same honesty the refmod row carries.
        let render = extras(
            r#"{"model":"sd/sdxl_base.safetensors","mode":"dialmake","positivePrompt":"p"}"#,
        );
        let error = fill("minimax-h3", "dialmake", None, &sheet("{}"), Some(&render))
            .expect_err("a render body is not a dialmake request");
        let refusal = body(error);
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(
            refusal["hint"]
                .as_str()
                .is_some_and(|h| h.contains("positivePrompt")),
            "the refusal names the foreign key: {refusal}"
        );
    }

    fn the_refmod_row_fills_the_closed_export_map_not_a_plan() {
        // Manager ruling 2/4: the RefmodExport arm returns the compile-shaped
        // export MAP (no IntentPlan, no ladder fields, no seed, no slots).
        // `media` is door-built by `lane_media_items` (lane order, own-lane
        // slots); the folded `--refmod` rows fold to bare names.
        let mut request = extras(
            r#"{
                "name": "hero",
                "description": "main cast",
                "conceptType": "identity",
                "images": ["deas-inputs/a.png", "deas-inputs/b.png"],
                "videos": [],
                "refmods": [{"slot": 1, "name": "old/set.safetensors", "strength": 0.7}]
            }"#,
        );
        crate::agent_api::e16::fold(&mut request).expect("the door's fold lands first");
        let outcome = fill("minimax-h3", "refmod", None, &sheet("{}"), Some(&request))
            .expect("the closed grammar fills");
        let export = match outcome {
            FillOutcome::Export(export) => export,
            FillOutcome::Plan(_) => panic!("the refmod arm never fills a render plan"),
            FillOutcome::DialMake(_) => {
                panic!("the refmod arm never fills a dial-make request")
            }
        };
        assert_eq!(
            export,
            json!({
                "name": "hero",
                "description": "main cast",
                "conceptType": "identity",
                "media": [
                    {"type": "image", "file": "deas-inputs/a.png", "slot": 0},
                    {"type": "image", "file": "deas-inputs/b.png", "slot": 1}
                ],
                "refmods": ["old/set.safetensors"]
            }),
            "the exact jobs_refmod::compile-shaped request"
        );
        // The pictureN alias rides the same arrays (E16, folded at the door).
        let mut aliased =
            extras(r#"{"picture1": "deas-inputs/a.png", "--refmod": "one.safetensors"}"#);
        crate::agent_api::e16::fold(&mut aliased).expect("the door's fold lands");
        let export = fill("", "refmod", None, &sheet("{}"), Some(&aliased))
            .expect("an omitted family defaults to the one export family")
            .expect_export();
        assert_eq!(
            export["media"],
            json!([{"type": "image", "file": "deas-inputs/a.png", "slot": 0}])
        );
        assert_eq!(export["refmods"], json!(["one.safetensors"]));
        assert!(
            export.get("vae").is_none() && export.get("audioVae").is_none(),
            "unsent optionals never ride"
        );
    }

    #[test]
    fn the_refmod_row_refuses_every_key_outside_its_closed_set() {
        // Ruling 3: model, positivePrompt, slots, seed, frames, dials, family
        // blocks and stray keys are refused NAMING the closed set; `media` is
        // refused as a request key because the door builds it (ruling 4).
        for (key, body_text) in [
            (
                "model",
                r#"{"model":"x.safetensors","refmods":["one.safetensors"]}"#,
            ),
            (
                "positivePrompt",
                r#"{"positivePrompt":"p","refmods":["one.safetensors"]}"#,
            ),
            (
                "checkpoint",
                r#"{"checkpoint":"x.safetensors","refmods":["one.safetensors"]}"#,
            ),
            ("seed", r#"{"seed":42,"refmods":["one.safetensors"]}"#),
            ("frames", r#"{"frames":121,"refmods":["one.safetensors"]}"#),
            (
                "dials",
                r#"{"dials":{"steps":20},"refmods":["one.safetensors"]}"#,
            ),
            ("h3", r#"{"h3":{},"refmods":["one.safetensors"]}"#),
            ("turbo", r#"{"turbo":true,"refmods":["one.safetensors"]}"#),
            (
                "nonsense",
                r#"{"nonsense":1,"refmods":["one.safetensors"]}"#,
            ),
        ] {
            let refused = fill(
                "minimax-h3",
                "refmod",
                None,
                &sheet("{}"),
                Some(&extras(body_text)),
            )
            .expect_err("{key} is outside the refmod grammar");
            let refusal = body(refused);
            assert_eq!(refusal["reason"], "bodyInvalid", "{key}: {refusal}");
            let hint = refusal["hint"].as_str().expect("hint");
            assert!(
                hint.contains(&format!(
                    "'{key}' is not an intent key the 'refmod' door accepts"
                )),
                "the refusal names the offending key: {hint}"
            );
            assert!(
                hint.contains("the closed set is"),
                "the refusal names the closed set: {hint}"
            );
        }
        let refused = fill(
            "minimax-h3",
            "refmod",
            None,
            &sheet("{}"),
            Some(&extras(r#"{"media":[{"type":"image","file":"a","slot":0}],"images":["deas-inputs/a.png"]}"#)),
        )
        .expect_err("media is door-built, never client-supplied");
        let refusal = body(refused);
        assert_eq!(refusal["reason"], "bodyInvalid");
        assert!(
            hint_names(&refusal, "built door-side"),
            "the media refusal says why: {refusal}"
        );
    }

    #[test]
    fn the_refmod_row_value_walls_are_the_creation_doors_shared_ones() {
        // Ruling 4's walls, shared not restated: at-least-one, the conceptType
        // vocabulary, the description cap, the saved-name grammar (an empty-name
        // bag row bounces at the door, never as prepareRefused poison).
        let refused = fill(
            "minimax-h3",
            "refmod",
            None,
            &sheet("{}"),
            Some(&extras("{}")),
        )
        .expect_err("neither references nor saved names");
        let refusal = body(refused);
        assert_eq!(refusal["reason"], "bodyInvalid");
        assert!(hint_names(&refusal, "at least one"));
        let refused = fill(
            "minimax-h3",
            "refmod",
            None,
            &sheet("{}"),
            Some(&extras(
                r#"{"conceptType":"vibe","refmods":["one.safetensors"]}"#,
            )),
        )
        .expect_err("conceptType rides the closed five");
        let refusal = body(refused);
        assert!(hint_names(&refusal, "conceptType must be one of"));
        let long = "x".repeat(4_001);
        let refused = fill(
            "minimax-h3",
            "refmod",
            None,
            &sheet("{}"),
            Some(&extras(&format!(
                r#"{{"description":"{long}","refmods":["one.safetensors"]}}"#
            ))),
        )
        .expect_err("the stock 4000-char cap holds at the row door too");
        let refusal = body(refused);
        assert!(hint_names(&refusal, "at most 4000 characters"));
        let refused = fill(
            "minimax-h3",
            "refmod",
            None,
            &sheet("{}"),
            Some(&extras(r#"{"refmods":[{"slot":1,"strength":0.5}]}"#)),
        )
        .expect_err("an empty saved name bounces at the door");
        let refusal = body(refused);
        assert!(hint_names(&refusal, "library name"));
        let refused = fill(
            "minimax-h3",
            "refmod",
            None,
            &sheet("{}"),
            Some(&extras(r#"{"images":["C:\\Elsewhere\\a.png"]}"#)),
        )
        .expect_err("an unplaced reference name is refused by the media grammar");
        let refusal = body(refused);
        assert_eq!(refusal["reason"], "bodyInvalid");
        assert!(hint_names(&refusal, "placed input"));
    }

    #[test]
    fn only_minimax_h3_serves_the_refmod_word_in_the_families_surface() {
        // The runnable law (ruling 5) has one reading for BOTH the queue door and
        // `GET /v1/families`: only the H3 row answers the word; hyperflow and the
        // image families never see a promise the door would refuse.
        assert!(runnable_modes("minimax-h3").contains(&"refmod"));
        for family in ["anima", "wan", "minimax-h3-hyperflow", "yue2"] {
            assert!(
                !runnable_modes(family).contains(&"refmod"),
                "{family} must not promise the export row"
            );
        }
    }

    #[test]
    fn unknown_mode_and_unknown_family_are_body_invalid() {
        let mode = body(
            fill("anima", "paint", None, &sheet("{}"), None).expect_err("an unknown mode word"),
        );
        assert_eq!(mode["reason"], "bodyInvalid");
        assert!(hint_names(&mode, "t2i"));

        let family = body(
            fill("not-a-family", "t2i", None, &sheet("{}"), None)
                .expect_err("an unknown family id"),
        );
        assert_eq!(family["reason"], "bodyInvalid");
        assert!(hint_names(&family, "not-a-family"));
    }

    #[test]
    fn video_only_families_refuse_the_image_modes() {
        for family in ["wan", "minimax-h3-hyperflow"] {
            let body = body(
                fill(family, "t2i", None, &sheet("{}"), None)
                    .expect_err("{family} is a video recipe only"),
            );
            assert_eq!(body["reason"], "modeUnsupported", "family {family}");
        }
    }

    #[test]
    fn a_family_without_the_mode_pipeline_refuses() {
        // `mage` declares t2i only, so it cannot run an i2i leg.
        let body = body(
            fill("mage", "i2i", None, &sheet("{}"), None).expect_err("no i2i pipeline declared"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "pipelines"));
    }

    #[test]
    fn moss_image_refusals_and_drops_follow_the_stock_law() {
        let body = body(
            fill(
                "moss-image",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"sigmas":[1.0,0.0]}"#)),
            )
            .expect_err("custom sigmas are unverified on MOSS-Image"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "sigmas"));

        let plan = fill(
            "moss-image",
            "t2i",
            None,
            &sheet(r#"{"families":{"moss-image":{"options":{"attention":"pytorch attention"}}}}"#),
            None,
        )
        .expect("a sheet option drop is not a refusal")
        .plan();
        assert_eq!(dial_value(&plan.fields, "options"), None);
        assert!(plan
            .dropped
            .iter()
            .any(|dropped| dropped.field == "options"));
    }

    #[test]
    fn upscale_mode_floors_denoise_at_zero() {
        let dials = Dials {
            width: Some(1536),
            height: Some(1536),
            ..Dials::default()
        };
        let plan = fill(
            "sdxl",
            "upscale",
            Some(&dials),
            &sheet("{}"),
            Some(&extras(
                r#"{"checkpoint":"xl/base.safetensors",
                    "positivePrompt":"upscale",
                    "outputPrefix":"agent/up",
                    "inputImage":"deas-inputs/pic.png",
                    "inputResize":{"width":1536,"height":1536,"crop":"disabled"},
                    "upscaleModel":"RealESRGAN_x4plus.pth"}"#,
            )),
        )
        .expect("the upscale leg fills")
        .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["denoise"], 0.0);
        assert_eq!(intent["upscaleModel"], "RealESRGAN_x4plus.pth");
        assert_eq!(intent["width"], 1536);
    }

    #[test]
    fn a_resize_that_disagrees_with_the_output_size_refuses() {
        let body = body(
            fill(
                "sdxl",
                "upscale",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"checkpoint":"xl/base.safetensors",
                        "positivePrompt":"upscale",
                        "outputPrefix":"agent/up",
                        "inputImage":"deas-inputs/pic.png",
                        "inputResize":{"width":1536,"height":1536,"crop":"disabled"},
                        "upscaleModel":"RealESRGAN_x4plus.pth"}"#,
                )),
            )
            .expect_err("compile demands resize plus padding equal the output edges"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "inputResize"));
    }

    #[test]
    fn unknown_extra_key_is_refused_by_name() {
        let body = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"nonsense":1}"#)),
            )
            .expect_err("the key vocabulary is closed"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "nonsense"));
    }

    #[test]
    fn a_dial_key_in_the_extras_plane_is_refused() {
        let body = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"steps":20}"#)),
            )
            .expect_err("dials belong in the dials block"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "dials"));
    }

    #[test]
    fn a_request_family_key_is_refused() {
        let body = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"family":"sdxl"}"#)),
            )
            .expect_err("the plane writes the family key"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "family"));
    }

    #[test]
    fn refine_sigmas_must_match_the_first_pass() {
        let body = body(
            fill(
                "sdxl",
                "refine",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"refine":{"width":2048,"height":2048,"denoise":0.4,"sigmas":[1.0,0.5,0.0]}}"#,
                )),
            ).expect_err("refine.sigmas rides the first pass schedule"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "refine.sigmas"));
    }

    #[test]
    fn a_gguf_checkpoint_needs_the_diffusion_recipe() {
        let body = body(
            fill(
                "flux",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"checkpoint":"flux/base.gguf","positivePrompt":"x","outputPrefix":"agent/r"}"#,
                )),
            ).expect_err("a GGUF base cannot load as a checkpoint"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "GGUF"));
    }

    #[test]
    fn native_reference_method_must_pair_with_the_clip_type() {
        let body = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"nativeImageReference":{"method":"krea-2","images":["deas-inputs/pic.png"]}}"#,
                )),
            ).expect_err("the method pairs with diffusion.clipType"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "clipType"));
    }

    #[test]
    fn the_reference_door_admits_resolution_on_qwen_rows_only() {
        // MD-12: the stock compile's key law rides the door - qwen rows admit the node's own
        // knob, another method's bag dies before any intent is built.
        let ok = fill(
            "qwen-image-2.1",
            "t2i",
            None,
            &sheet("{}"),
            Some(&extras(
                r#"{"checkpoint":"qwen/model.safetensors","positivePrompt":"a cat","outputPrefix":"agent/run","diffusion":{"textEncoder":"qwen.safetensors","clipType":"qwen_image","vae":"qwen-vae.safetensors"},"nativeImageReference":{"method":"qwen-image-2.1","images":["deas-inputs/pic.png"],"resolution":1024}}"#,
            )),
        )
        .expect("a qwen row admits the resolution knob")
        .plan();
        assert_eq!(ok.extras["nativeImageReference"]["resolution"], json!(1024));
        let bad = body(
            fill(
                "krea-2",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"checkpoint":"krea/model.safetensors","positivePrompt":"a cat","outputPrefix":"agent/run","diffusion":{"textEncoder":"qwen.safetensors","clipType":"krea2","vae":"qwen-vae.safetensors"},"nativeImageReference":{"method":"krea-2","images":["deas-inputs/pic.png"],"resolution":1024}}"#,
                )),
            )
            .expect_err("the knob belongs to the qwen encoder"),
        );
        assert_eq!(bad["reason"], "bodyInvalid");
        assert!(hint_names(&bad, "resolution"));
    }

    #[test]
    fn unsafe_identifiers_refuse_before_any_intent_is_built() {
        let mask = body(
            fill(
                "anima",
                "inpaint",
                None,
                &sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#),
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png","inputMask":"../escape.png"}"#,
                )),
            )
            .expect_err("only an uploaded mask name is legal"),
        );
        assert_eq!(mask["reason"], "bodyInvalid");

        let prefix = body(
            fill(
                "anima",
                "t2i",
                None,
                &sheet("{}"),
                Some(&extras(r#"{"outputPrefix":"../outside"}"#)),
            )
            .expect_err("no traversal in an output prefix"),
        );
        assert_eq!(prefix["reason"], "bodyInvalid");
    }

    #[test]
    fn h3_edit_laws_are_enforced_at_the_door() {
        let body = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png","h3Edit":{"shiftVideo":1.0,"shiftAudio":1.0}}"#,
                )),
            ).expect_err("h3Edit needs the minimax encoder"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "h3Edit"));
    }

    /// Hi-Res Regenerate is a valid option on an H3 Image→Image row (owner scope 2026-12-05).
    /// The door's own mirror of the stock latent-upscale law owns only the scale range and the
    /// family, and the recipe itself is answered by the compiler's OWN predicate
    /// (`jobs_video::latent_upscale_settings_valid`), so a half block is refused at the door
    /// instead of at PREPARE. What the door adds on top is the pairing: the node rejects masked
    /// source latents, so a masked H3 edit refuses at the door, not in the drain.
    #[test]
    fn an_h3_image_to_image_row_admits_hi_res_regenerate_and_refuses_it_masked() {
        let row = r#"{
            "checkpoint": "minimax_h3/model.safetensors",
            "positivePrompt": "a lighthouse at dusk",
            "outputPrefix": "agent/run",
            "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
            "inputImage": "deas-inputs/pic.png",
            "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0},
            "latentUpscale": {"model": "interpolation", "regenerate": {
                "lora": "minimax_h3/open_h3_regenerate_native.safetensors", "target": "2K", "start": 0.6
            }}
        }"#;
        let plan = fill(
            "minimax-h3",
            "i2i",
            None,
            &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
            Some(&extras(row)),
        )
        .expect("an unmasked H3 i2i row admits the regenerate block")
        .plan();
        assert_eq!(plan.extras["latentUpscale"]["regenerate"]["target"], "2K");
        assert_eq!(plan.extras["latentUpscale"]["model"], "interpolation");
        let masked = row.replace(
            "\"h3Edit\": {\"shiftVideo\": 1.0, \"shiftAudio\": 1.0}",
            "\"h3Edit\": {\"shiftVideo\": 1.0, \"shiftAudio\": 1.0}, \"inputMask\": \"deas-inputs/mask.png\"",
        );
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
                Some(&extras(&masked)),
            )
            .expect_err("a masked H3 edit never reaches the regenerate node"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        // The mask dies at a stronger wall first: mode `i2i` never runs `inputMask` at all (a
        // masked H3 edit is mode `inpaint`), so the `latentUpscale` + mask pairing law is the
        // wall for the modes that DO run a mask, not the one this row answers with.
        assert!(hint_names(&refused, "inputMask"), "{refused}");
    }

    /// RefMods on an H3 Image→Image row (owner scope 2026-12-05), now behind the NAMED switch
    /// `h3Edit.ref2img: true` (owner ruling 2026-12-06, pinned in
    /// `the_director_still_arm_engages_only_on_the_named_ref2img_switch`). The door passes the Director's
    /// rows through to compile, but it owns what the door can see: the audio VAE the Director guide's
    /// socket needs travels with the switch, they run in mode `i2i` (the Director's timeline has no masked
    /// form and `inpaint` supplies one), their own pinned schedule means no partial denoise, and the keys
    /// whose legs this path does not compose refuse rather than vanish. Row GRAMMAR is not a second home:
    /// it is the stock `jobs_video::validate_refmods` answering the same words it answers for
    /// `h3.refmods`. `jobs.rs`' `h3Edit` law mirrors every wall below for the studio.
    #[test]
    fn an_h3_image_to_image_row_admits_refmods_at_the_door_and_refuses_what_the_director_cannot_run(
    ) {
        let row = r#"{
            "checkpoint": "minimax_h3/model.safetensors",
            "positivePrompt": "a lighthouse at dusk",
            "outputPrefix": "agent/run",
            "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
            "inputImage": "deas-inputs/pic.png",
            "nativeImageReference": {"method": "minimax-h3", "images": ["deas-inputs/a.png", "deas-inputs/b.png"]},
            "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0, "audioVae": "minimax_h3/audio_vae.safetensors", "ref2img": true, "refmods": [{"slot": 1, "name": "refmods/set.safetensors", "strength": 0.7, "description": "the same cat"}]}
        }"#;
        let loaded = || sheet(r#"{"families":{"minimax-h3":{"denoise":1.0}}}"#);
        let plan = fill("minimax-h3", "i2i", None, &loaded(), Some(&extras(row)))
            .expect("an unmasked H3 i2i row at denoise 1 admits the Director's rows")
            .plan();
        assert_eq!(
            plan.extras["h3Edit"]["refmods"][0]["name"],
            "refmods/set.safetensors"
        );
        assert_eq!(
            plan.extras["h3Edit"]["audioVae"],
            "minimax_h3/audio_vae.safetensors"
        );
        assert_eq!(
            plan.extras["nativeImageReference"]["images"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        // Same rows as `h3.refmods`, same single home: the stock grammar answers a slot outside the
        // Director's eight lanes with its own words.
        let bad_slot = row.replace("\"slot\": 1", "\"slot\": 9");
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&bad_slot)),
            )
            .expect_err("slot 9 is outside the Director's eight lanes"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "refmods"), "{refused}");
        // A `refmods` that is not an array would read as "no rows at all", leaving the audio VAE to
        // ride a still with nothing to load: the shape refuses BY NAME, the same words the stock
        // compile law answers with, rather than vanishing from the row.
        let not_rows = row.replace(
            "\"refmods\": [{\"slot\": 1, \"name\": \"refmods/set.safetensors\", \"strength\": 0.7, \"description\": \"the same cat\"}]",
            "\"refmods\": \"the same cat\"",
        );
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&not_rows)),
            )
            .expect_err("refmods is an array of rows, or absent entirely"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(
            hint_names(&refused, "h3Edit.refmods") && hint_names(&refused, "array"),
            "{refused}: the SHAPE must be named, not the companion key"
        );
        // And it refuses with nothing else in the block to blame: a stray string beside a plain
        // shift pair is still a row that cannot be read, not an absent row.
        let bare_not_rows =
            not_rows.replace(", \"audioVae\": \"minimax_h3/audio_vae.safetensors\"", "");
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&bare_not_rows)),
            )
            .expect_err("a stray string cannot read as no rows"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(hint_names(&refused, "h3Edit.refmods"), "{refused}");
        // The guide's audio socket has no other source: the pair travels together, either way.
        let no_audio = row.replace(", \"audioVae\": \"minimax_h3/audio_vae.safetensors\"", "");
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&no_audio)),
            )
            .expect_err("refmods without the audio VAE cannot load"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(hint_names(&refused, "h3Edit.audioVae"), "{refused}");
        // The guide's audio socket has no other source on the arm either: an audio VAE that never names
        // the switch is the Director's component riding a stock still, and the pair refuses by name
        // whether the switch is absent or written `false`.
        let audio_only = row
            .replace(", \"refmods\": [{\"slot\": 1, \"name\": \"refmods/set.safetensors\", \"strength\": 0.7, \"description\": \"the same cat\"}]", "")
            .replace(", \"ref2img\": true", "");
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&audio_only)),
            )
            .expect_err("an audio VAE on a plain still has nothing to load"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(
            hint_names(&refused, "h3Edit.audioVae") && hint_names(&refused, "ref2img"),
            "{refused}: the orphan pairs with the switch, not with the rows"
        );
        // The Director's scheduler is built at denoise 1, so the door WRITES that value instead of
        // refusing a row it can serve: a sheet asking for a partial denoise is answered with the
        // strength the graph will actually use, and the preview names the law that wrote it.
        let pinned = fill(
            "minimax-h3",
            "i2i",
            None,
            &sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#),
            Some(&extras(row)),
        )
        .expect("a RefMod still is served at the Director's pinned schedule, not refused")
        .plan();
        assert_eq!(
            pinned.dial("denoise"),
            Some(json!(1.0)),
            "a row's denoise cannot override the Director's schedule"
        );
        // Only the keys whose legs this path does not compose refuse instead of vanishing: the Director
        // encodes the still's own references and a still it composes has no masked-edit form.
        // `inputResize` joins the list: the plain still arm applies it with an ImageScale node, the
        // Director arm composes none — the timeline's own input_scaling places the picture — so a
        // resize here would validate, ride the queue and be silently ignored by the graph.
        for (key, extra) in [
            ("inputMask", r#""inputMask":"deas-inputs/mask.png""#),
            (
                "imageReference",
                r#""imageReference":{"visionModel":"clip_vision.safetensors","images":["deas-inputs/c.png"]}"#,
            ),
            (
                "inputResize",
                r#""inputResize":{"width":1024,"height":1024,"crop":"disabled"}"#,
            ),
        ] {
            let with_key = row.replace(
                "\"inputImage\": \"deas-inputs/pic.png\",",
                &format!("\"inputImage\": \"deas-inputs/pic.png\", {extra},"),
            );
            let refused = body(
                fill(
                    "minimax-h3",
                    "i2i",
                    None,
                    &loaded(),
                    Some(&extras(&with_key)),
                )
                .expect_err("{key} is not composed on the RefMod still path"),
            );
            assert_eq!(refused["reason"], "modeUnsupported", "{key}: {refused}");
            assert!(hint_names(&refused, key), "{key}: {refused}");
        }
        // Post-processing rides the Director's prepared latent exactly as it rides a film's: the latent
        // upscale (either shape) and the face refiner are admitted, not refused.
        for (key, extra) in [
            (
                "latentUpscale",
                r#""latentUpscale":{"model":"MiniMaxH3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","regenerate":{"lora":"MiniMaxH3/open_h3_regenerate_native.safetensors","target":"2K","start":0.6}}"#,
            ),
            (
                "faceRefine",
                r#""faceRefine":{"samCheckpoint":"sam.safetensors"}"#,
            ),
        ] {
            let with_key = row.replace(
                "\"inputImage\": \"deas-inputs/pic.png\",",
                &format!("\"inputImage\": \"deas-inputs/pic.png\", {extra},"),
            );
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&with_key)),
            )
            .unwrap_or_else(|error| panic!("{key} must ride the RefMod still: {error:?}"));
        }
    }

    /// THE SWITCH IS NAMED (owner ruling 2026-12-06): the Director-based still arm engages only when
    /// the row says so — `h3Edit.ref2img: true` — and stock DEAS picture-edit behaviour stays the
    /// DEFAULT. The switch buys the RefMod lane AND a free canvas at the requested width/height, and it
    /// is legal with NO `refmods` at all. Pinned here: rows without the switch refuse and the hint names
    /// the switch; the audio VAE pairs with the SWITCH rather than with the rows; a non-boolean
    /// `ref2img` is a SHAPE refusal and is reachable because the match is on the key; the denoise pin
    /// follows the ARM, not the rows; and a stock row is left exactly as it is.
    #[test]
    fn the_director_still_arm_engages_only_on_the_named_ref2img_switch() {
        let base = r#"{
            "checkpoint": "minimax_h3/model.safetensors",
            "positivePrompt": "a lighthouse at dusk",
            "outputPrefix": "agent/run",
            "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
            "inputImage": "deas-inputs/pic.png",
            "h3Edit": __EDIT__
        }"#;
        let row = |edit: &str| base.replace("__EDIT__", &format!("{{ {edit} }}"));
        let with_top = |edit: &str, extra: &str| {
            row(edit).replace(
                "\"inputImage\": \"deas-inputs/pic.png\",",
                &format!("\"inputImage\": \"deas-inputs/pic.png\", {extra},"),
            )
        };
        let loaded = || sheet(r#"{"families":{"minimax-h3":{"denoise":1.0}}}"#);
        let partial = || sheet(r#"{"families":{"minimax-h3":{"denoise":0.6}}}"#);
        let audio = r#""shiftVideo": 1.0, "shiftAudio": 1.0, "audioVae": "minimax_h3/audio_vae.safetensors""#;
        let plain = r#""shiftVideo": 1.0, "shiftAudio": 1.0"#;
        let rows = r#""refmods": [{"slot": 1, "name": "docG2-keeper", "strength": 1.0}]"#;
        let switched = format!("{audio}, \"ref2img\": true");

        // (1) The switch ALONE — no RefMod rows at all — engages the arm, and the arm pins the schedule:
        // a sheet asking a partial denoise is answered with the strength the graph actually uses.
        let plan = fill(
            "minimax-h3",
            "i2i",
            None,
            &partial(),
            Some(&extras(&row(&switched))),
        )
        .expect("ref2img with no rows is the arm: a free canvas and the pinned Director schedule")
        .plan();
        assert_eq!(plan.extras["h3Edit"]["ref2img"], json!(true));
        assert_eq!(
            plan.dial("denoise"),
            Some(json!(1.0)),
            "the pin follows the ARM, not the rows"
        );

        // (2) The same row WITHOUT the switch is the stock arm: the requested denoise survives, so the
        // do-no-harm half of the ruling holds at the door too.
        let stock = fill(
            "minimax-h3",
            "i2i",
            None,
            &partial(),
            Some(&extras(&row(plain))),
        )
        .expect("a plain H3 picture edit stays the stock arm")
        .plan();
        assert_eq!(stock.dial("denoise"), Some(json!(0.6)), "no switch, no pin");

        // (3) Rows WITHOUT the switch refuse, and the hint names the switch and says why.
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&row(&format!("{audio}, {rows}")))),
            )
            .expect_err("the stock picture-edit node has no reference lane"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(&refused, "h3Edit.ref2img")
                && hint_names(&refused, "h3Edit.refmods")
                && hint_names(&refused, "MiniMaxH3Director"),
            "{refused}: the switch and the reason must both be named"
        );

        // (4) The audio VAE pairs with the SWITCH: required whenever the arm engages, rows or no rows...
        let no_vae = fill(
            "minimax-h3",
            "i2i",
            None,
            &loaded(),
            Some(&extras(&row(
                r#""shiftVideo": 1.0, "shiftAudio": 1.0, "ref2img": true"#,
            ))),
        )
        .expect_err("the Director guide's audio socket has no other source");
        let refused = body(no_vae);
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(hint_names(&refused, "h3Edit.audioVae"), "{refused}");
        // ...and refused when it rides a row that never engages the arm, absent or explicit false.
        for edit in [
            format!("{plain}, \"audioVae\": \"minimax_h3/audio_vae.safetensors\""),
            format!(
                "{plain}, \"audioVae\": \"minimax_h3/audio_vae.safetensors\", \"ref2img\": false"
            ),
        ] {
            let refused = body(
                fill(
                    "minimax-h3",
                    "i2i",
                    None,
                    &loaded(),
                    Some(&extras(&row(&edit))),
                )
                .expect_err("the audio VAE is the Director's component, not the stock arm's"),
            );
            assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
            assert!(
                hint_names(&refused, "h3Edit.audioVae") && hint_names(&refused, "ref2img"),
                "{refused}: the pairing is named by both words"
            );
        }

        // (5) `ref2img` is a JSON boolean. Each non-boolean answers as a SHAPE, never as `false`, and
        // the arm is reachable because the match is on the KEY rather than on a filtered view of it.
        for stray in [r#""yes""#, "1", "null", "[true]", "{\"on\": true}"] {
            let refused = body(
                fill(
                    "minimax-h3",
                    "i2i",
                    None,
                    &loaded(),
                    Some(&extras(&row(&format!("{audio}, \"ref2img\": {stray}")))),
                )
                .expect_err("ref2img is a JSON boolean, or absent entirely"),
            );
            assert_eq!(
                refused["reason"], "bodyInvalid",
                "ref2img {stray}: {refused}"
            );
            assert!(hint_names(&refused, "h3Edit.ref2img"), "{refused}");
        }

        // (6) What stays refused on the arm: the keys with no leg, and any mode but i2i — the last one
        // named by the SWITCH alone, with no rows to blame.
        for (key, extra) in [
            ("inputMask", r#""inputMask":"deas-inputs/mask.png""#),
            (
                "imageReference",
                r#""imageReference":{"visionModel":"clip_vision.safetensors","images":["deas-inputs/c.png"]}"#,
            ),
        ] {
            let refused = body(
                fill(
                    "minimax-h3",
                    "i2i",
                    None,
                    &loaded(),
                    Some(&extras(&with_top(&switched, extra))),
                )
                .expect_err("{key} is not composed on the Director still arm"),
            );
            assert_eq!(refused["reason"], "modeUnsupported", "{key}: {refused}");
            assert!(hint_names(&refused, key), "{key}: {refused}");
        }
        let masked = with_top(
            &switched,
            r#""inputMask":"deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png""#,
        );
        let refused = body(
            fill(
                "minimax-h3",
                "inpaint",
                None,
                &loaded(),
                Some(&extras(&masked)),
            )
            .expect_err("the Director's timeline has no masked-edit mode"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(&refused, "h3Edit.ref2img") && hint_names(&refused, "mode i2i"),
            "{refused}: the mode law names the switch when no rows ride"
        );

        // (7) Post-processing rides the arm whether or not rows do: both latent-upscale shapes and the
        // face refiner stay admitted (no regression on the switch-without-rows path).
        for extra in [
            r#""latentUpscale":{"model":"MiniMaxH3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","regenerate":{"lora":"MiniMaxH3/open_h3_regenerate_native.safetensors","target":"2K","start":0.6}}"#,
            r#""latentUpscale":{"model":"MiniMaxH3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2.0,"steps":8,"denoise":0.5}"#,
            r#""faceRefine":{"samCheckpoint":"sam.safetensors"}"#,
        ] {
            fill(
                "minimax-h3",
                "i2i",
                None,
                &loaded(),
                Some(&extras(&with_top(&switched, extra))),
            )
            .unwrap_or_else(|error| panic!("the switch alone must carry {extra}: {error:?}"));
        }
    }

    /// The door side of the RTX stage on image rows (owner ruling 2026-12-13: any image
    /// family, any image mode — the pairing wall is gone): the stage table is the video arm's
    /// one home (the refusal word is the still's own key), the vendor gate answers with the
    /// plan's backend word and refuses an unreadable plan, and the RESULT canvas obeys the
    /// stock law. Non-H3 families ride the same door without a pairing refusal.
    #[test]
    fn multi_pass_rides_image_rows_and_answers_its_laws_at_the_door() {
        let row = |mode: &str, more: &str| {
            fill(
                "anima",
                mode,
                None,
                &sheet("{}"),
                Some(&extras(&format!(
                    r#"{{"checkpoint":"a.safetensors","positivePrompt":"p","outputPrefix":"agent/run","diffusion":{{"textEncoder":"t.safetensors","clipType":"stable_diffusion","vae":"v.safetensors"}},{more}}}"#
                ))),
            )
        };
        let block = r#""multiPass":{"passes":3,"steps":4,"denoise":0.2}"#;
        let intent = row("t2i", block)
            .expect("anima t2i takes follow-up passes")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(intent["multiPass"]["passes"], 3);
        crate::jobs::compile(&intent).expect("the compiler takes the row as filled");
        for (mode, more, word) in [
            (
                "t2i",
                r#""multiPass":{"passes":1,"steps":4,"denoise":0.2}"#,
                "multiPass",
            ),
            (
                "t2i",
                r#""multiPass":{"passes":2,"steps":2,"denoise":0.2,"sigmas":[0.7,0.4,0]}"#,
                "multiPass.sigmas",
            ),
            ("upscale", block, "multiPass"),
        ] {
            let refused = body(row(mode, more).expect_err("a law refuses"));
            assert!(hint_names(&refused, word), "{mode}: {refused}");
        }
    }

    #[test]
    fn multi_pass_on_video_rows_answers_the_family_reasons_at_the_door() {
        let row = |family: &str, block: &str, denoise: f64| {
            fill(
                family,
                "i2v",
                None,
                &sheet("{}"),
                Some(&extras(&format!(
                    r#"{{"checkpoint":"m.safetensors","positivePrompt":"p","outputPrefix":"agent/run","firstFrame":"deas-inputs/a.png","diffusion":{{"textEncoder":"t.safetensors","clipType":"wan","vae":"v.safetensors"}},{block},"multiPass":{{"passes":2,"steps":3,"denoise":{denoise}}}}}"#
                ))),
            )
        };
        let wan = r#""wan":{"lowModel":"low.safetensors","shiftHigh":5.0,"shiftLow":1.0,"refinerStep":2}"#;
        let plan = row("wan", wan, 0.2)
            .expect("wan takes follow-up passes")
            .plan();
        assert_eq!(plan.extras["multiPass"]["steps"], 3);
        let high = body(row("wan", wan, 0.95).expect_err("above the expert switch"));
        assert!(hint_names(&high, "low-noise"), "{high}");
        let ltx =
            r#""ltx":{"textProjection":"p.safetensors","audioVae":"a.safetensors","passes":1}"#;
        let own = body(row("ltx-2", ltx, 0.2).expect_err("LTX has its own passes"));
        assert!(hint_names(&own, "ltx.passes"), "{own}");
    }

    #[test]
    fn rtx_post_rides_any_image_family_and_every_refusal_names_its_cause() {
        use crate::install::Backend;
        let nvidia = || Some(Backend::Nvidia);
        let sheet_h3 = sheet(r#"{"families":{"minimax-h3":{"denoise":0.99}}}"#);
        let row = |backend: Option<Backend>, block: &str| {
            fill_at(
                "minimax-h3",
                "i2i",
                None,
                &sheet_h3,
                Some(&extras(&format!(
                    r#"{{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"}},"inputImage":"deas-inputs/pic.png","h3Edit":{{"shiftVideo":10,"shiftAudio":3}},{block}}}"#
                ))),
                None,
                backend,
            )
        };
        let intent = row(
            nvidia(),
            r#""rtxPost":{"denoise":"Ultra","upscale":{"mode":"VSR","quality":"Ultra","scale":2.0}}"#,
        )
        .map(FillOutcome::plan)
        .expect("the RTX stage rides the H3 still")
        .complete_or_refuse()
        .expect("complete");
        assert_eq!(intent["rtxPost"]["upscale"]["mode"], "VSR");
        // The stage table is the video arm's, one home: the refusal word is the still's key.
        let shape = body(
            row(nvidia(), r#""rtxPost":{"denoise":"Best"}"#)
                .expect_err("a tier word outside the node's tiers refuses"),
        );
        assert_eq!(shape["reason"], "bodyInvalid", "{shape}");
        assert!(hint_names(&shape, "Invalid rtxPost"), "{shape}");
        // The vendor gate answers with the plan's backend word, and an unreadable plan is no
        // proof — both before a card is spent.
        for (backend, word) in [
            (Some(Backend::Amd), "'amd'"),
            (Some(Backend::Cpu), "'cpu'"),
            (None, "cannot read an installed plan"),
        ] {
            let refusal = body(
                row(backend, r#""rtxPost":{"denoise":"Ultra"}"#)
                    .expect_err("RTX refine needs an NVIDIA plan"),
            );
            assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
            assert!(hint_names(&refusal, word), "{refusal}");
        }
        // The node's own `Scale` path: a 1280x1280 row at scale 4 produces 5120x5120, over the
        // stock 16.7M product — refused at the door with the plane's numbers.
        let over = body(
            fill_at(
                "minimax-h3",
                "i2i",
                None,
                &sheet(r#"{"families":{"minimax-h3":{"denoise":0.99,"width":1280,"height":1280}}}"#),
                Some(&extras(r#"{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},"inputImage":"deas-inputs/pic.png","h3Edit":{"shiftVideo":10,"shiftAudio":3},"rtxPost":{"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}}}"#)),
                None,
                nvidia(),
            )
            .expect_err("an over-canvas result never reaches the card"),
        );
        assert_eq!(over["reason"], "bodyInvalid", "{over}");
        assert!(hint_names(&over, "5120x5120"), "{over}");
        // Owner ruling 2026-12-13: no pairing law left — a non-H3 i2i row with `rtxPost`
        // passes the door and carries the block through; t2i rides it too (the mode table
        // no longer forbids the key).
        let sheet_anima = sheet(r#"{"families":{"anima":{"denoise":0.6}}}"#);
        let mut off_edit_request = full_slots();
        extend(
            &mut off_edit_request,
            r#"{"inputImage":"deas-inputs/a.png","rtxPost":{"denoise":"Ultra"}}"#,
        );
        let off_edit = fill_at(
            "anima",
            "i2i",
            None,
            &sheet_anima,
            Some(&off_edit_request),
            None,
            nvidia(),
        )
        .map(FillOutcome::plan)
        .expect("anima i2i with rtxPost passes the door")
        .complete_or_refuse()
        .expect("complete");
        assert_eq!(
            off_edit["rtxPost"]["denoise"], "Ultra",
            "the block rides the intent"
        );
        let mut plain = full_slots();
        extend(&mut plain, r#"{"rtxPost":{"denoise":"Ultra"}}"#);
        let t2i = fill_at(
            "anima",
            "t2i",
            None,
            &sheet_anima,
            Some(&plain),
            None,
            nvidia(),
        )
        .map(FillOutcome::plan)
        .expect("anima t2i with rtxPost passes the door")
        .complete_or_refuse()
        .expect("complete");
        assert_eq!(
            t2i["rtxPost"]["denoise"], "Ultra",
            "t2i carries the block too"
        );
    }

    /// R1 door mirror: the SAME refusal words as the compiler for every leg whose output
    /// canvas the RTX stage cannot yet measure (one home,
    /// `jobs_video_post::rtx_post_leg_refusal`) - BodyInvalid with the sentence in the
    /// hint. A plain t2i/i2i row keeps `rtxPost` (the tests above and below pin that).
    #[test]
    fn rtx_post_door_mirror_names_the_unmeasurable_legs_with_the_compiler_words() {
        use crate::install::Backend;
        let nvidia = || Some(Backend::Nvidia);
        let sheet_h3 =
            sheet(r#"{"families":{"minimax-h3":{"denoise":0.99,"width":1024,"height":768}}}"#);
        let row = |extra: &str| {
            fill_at(
                "minimax-h3",
                "i2i",
                None,
                &sheet_h3,
                Some(&extras(&format!(
                    r#"{{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"}},"inputImage":"deas-inputs/pic.png","h3Edit":{{"shiftVideo":10,"shiftAudio":3}},{extra}}}"#
                ))),
                None,
                nvidia(),
            )
        };
        let sentence = |leg: &str| {
            format!(
                "Invalid rtxPost: this row also carries {leg}, and the RTX stage cannot yet measure that leg's output canvas - the legs can be combined later; until then run rtxPost alone on a plain row"
            )
        };
        let refused = |extra: &str, leg: &str| {
            let body = body(
                row(extra).expect_err("the unmeasurable leg refuses at the door, before any card"),
            );
            assert_eq!(body["reason"], "bodyInvalid", "{body}");
            assert!(hint_names(&body, &sentence(leg)), "{body}");
        };
        // `refine` rides the refine mode (i2i forbids the key at the mode level, and
        // the h3Edit law refuses an edit beside refine - the leg law needs neither).
        let refine_body = body(
            fill_at(
                "minimax-h3",
                "refine",
                None,
                &sheet_h3,
                Some(&extras(r#"{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},"inputImage":"deas-inputs/pic.png","refine":{"width":1024,"height":768,"denoise":0.5},"rtxPost":{"denoise":"Ultra"}}"#)),
                None,
                nvidia(),
            )
            .expect_err("the refine leg refuses at the door"),
        );
        assert_eq!(refine_body["reason"], "bodyInvalid", "{refine_body}");
        assert!(
            hint_names(&refine_body, &sentence("refine")),
            "{refine_body}"
        );
        refused(
            r#""rtxPost":{"denoise":"Ultra"},"inputResize":{"width":1024,"height":768,"crop":"disabled"}"#,
            "inputResize",
        );
        refused(
            r#""rtxPost":{"denoise":"Ultra"},"latentUpscale":{"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2,"steps":4,"denoise":0.5}"#,
            "latentUpscale (scale 2)",
        );
        // `inpaintCrop` rides the inpaint mode (a mask paints at the source's own size).
        let crop_body = body(
            fill_at(
                "minimax-h3",
                "inpaint",
                None,
                &sheet_h3,
                Some(&extras(r#"{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},"inputImage":"deas-inputs/pic.png","inputMask":"deas-masks/00000000-0000-0000-0000-000000000000.png","h3Edit":{"shiftVideo":10,"shiftAudio":3},"inpaintCrop":{"x":0,"y":0,"width":512,"height":512,"targetWidth":512,"targetHeight":512},"rtxPost":{"denoise":"Ultra"}}"#)),
                None,
                nvidia(),
            )
            .expect_err("the crop leg refuses at the door"),
        );
        assert_eq!(crop_body["reason"], "bodyInvalid", "{crop_body}");
        assert!(
            hint_names(&crop_body, &sentence("inpaintCrop")),
            "{crop_body}"
        );
    }

    /// T15/R6: the door's result-canvas wall answers with the compiler's EXACT sentence
    /// under the FULL canvas predicate (edge alignment AND the pixel product) - one home,
    /// `jobs_video_post::rtx_post_canvas_law`, both walls. The door no longer answers
    /// ceiling-only.
    #[test]
    fn rtx_post_door_canvas_wall_answers_the_compiler_sentence_verbatim() {
        use crate::install::Backend;
        let sheet =
            sheet(r#"{"families":{"minimax-h3":{"denoise":0.99,"width":1280,"height":1280}}}"#);
        let refused = body(
            fill_at(
                "minimax-h3",
                "i2i",
                None,
                &sheet,
                Some(&extras(r#"{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},"inputImage":"deas-inputs/pic.png","h3Edit":{"shiftVideo":10,"shiftAudio":3},"rtxPost":{"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}}}"#)),
                None,
                Some(Backend::Nvidia),
            )
            .expect_err("an over-canvas result never reaches the card"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(
            hint_names(
                &refused,
                "Invalid rtxPost: scale 4 on a 1280x1280 canvas produces a 5120x5120 result; edges must stay 8..=8192 aligned to 8 and the product at or under 16.7M pixels (the stock canvas law)"
            ),
            "{refused}"
        );
    }

    /// W1 (PRF2-B): when the input picture GOVERNS the render extent (i2i / inpaint /
    /// the H3 stock still arm — the stage multiplies the DECODED image's own edges,
    /// which is the input picture's dims), the RESULT canvas is measured from the
    /// placed file's header dims — the legal dials do not bound them (the P3 law's own
    /// story). A 4096x4096 placed input (P3-legal: aligned, the exact 16.7M product)
    /// with dials 1024 and upscale scale 4 multiplies the INPUT's edges to 16384 and
    /// refuses with the shared sentence — honest numbers, same words, both walls.
    #[test]
    fn rtx_post_canvas_law_measures_the_governing_input_picture() {
        use crate::install::Backend;
        let root = tempfile::tempdir().expect("input root");
        let folder = root.path().join("deas-inputs");
        std::fs::create_dir_all(&folder).expect("placement folder");
        let mut head = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        head.extend_from_slice(&13u32.to_be_bytes());
        head.extend_from_slice(b"IHDR");
        head.extend_from_slice(&4096u32.to_be_bytes());
        head.extend_from_slice(&4096u32.to_be_bytes());
        head.extend_from_slice(&[8, 6, 0, 0, 0]);
        std::fs::write(folder.join("huge.png"), head).expect("placed");
        let sentence = "Invalid rtxPost: scale 4 on a 4096x4096 canvas produces a 16384x16384 result; edges must stay 8..=8192 aligned to 8 and the product at or under 16.7M pixels (the stock canvas law)";
        let sheet_anima =
            sheet(r#"{"families":{"anima":{"denoise":0.6,"width":1024,"height":1024}}}"#);
        let request = extras(
            r#"{"inputImage":"deas-inputs/huge.png","rtxPost":{"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}}}"#,
        );
        let refused = body(
            fill_at(
                "anima",
                "i2i",
                None,
                &sheet_anima,
                Some(&request),
                Some(root.path()),
                Some(Backend::Nvidia),
            )
            .expect_err("the input's own edges x4 over-canvas refuse at the door"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(hint_names(&refused, sentence), "{refused}");
        // The H3 stock still arm is governed by the input picture too (the same
        // measurement, the same sentence).
        let sheet_h3 =
            sheet(r#"{"families":{"minimax-h3":{"denoise":0.99,"width":1024,"height":1024}}}"#);
        let request = extras(
            r#"{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},"inputImage":"deas-inputs/huge.png","h3Edit":{"shiftVideo":10,"shiftAudio":3},"rtxPost":{"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}}}"#,
        );
        let refused = body(
            fill_at(
                "minimax-h3",
                "i2i",
                None,
                &sheet_h3,
                Some(&request),
                Some(root.path()),
                Some(Backend::Nvidia),
            )
            .expect_err("the H3 stock still arm measures the input picture"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(hint_names(&refused, sentence), "{refused}");
        // The ref2img Director arm is the exception: its canvas IS the requested
        // width/height pair (jobs.rs `h3_refmod_still`), so the dial pair measures —
        // 1024 x 4 = 4096 stays legal and the huge input header does not bind it.
        let request = extras(
            r#"{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},"inputImage":"deas-inputs/huge.png","h3Edit":{"shiftVideo":1.0,"shiftAudio":1.0,"audioVae":"minimax_h3/audio_vae.safetensors","ref2img":true},"rtxPost":{"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}}}"#,
        );
        fill_at(
            "minimax-h3",
            "i2i",
            None,
            &sheet_h3,
            Some(&request),
            Some(root.path()),
            Some(Backend::Nvidia),
        )
        .expect("the Director arm's free canvas measures the dial pair");
        // No root threaded: the header read goes inert and the dial pair measures
        // (1024 x 4 = 4096 stays legal) — the same inertness the P3 law carries.
        let request = extras(
            r#"{"inputImage":"deas-inputs/huge.png","rtxPost":{"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}}}"#,
        );
        fill_at(
            "anima",
            "i2i",
            None,
            &sheet_anima,
            Some(&request),
            None,
            Some(Backend::Nvidia),
        )
        .expect("no root threaded: the dial pair measures, the compile mirror owns the row");
    }

    /// D3: the door mirror of compile's closed `inputResize` shape (jobs.rs:1266-1292) -
    /// foreign keys, a bad crop word, unaligned dimensions or a malformed pad block refuse
    /// HERE with the accepted shape named, instead of the row dying at compile AFTER the
    /// cycle bought the card.
    #[test]
    fn input_resize_door_arm_mirrors_the_compile_closed_shape() {
        let admitted = |value: Value| {
            check_passthrough_shape("inputResize", &value).expect("the closed shape passes")
        };
        admitted(json!({"width":1024,"height":768,"crop":"disabled"}));
        admitted(json!({"width":1024,"height":768,"crop":"center"}));
        admitted(json!({
            "width":1024,"height":768,"crop":"disabled",
            "pad":{"left":0,"right":64,"top":0,"bottom":64}
        }));
        let refused = |value: Value| {
            let error = check_passthrough_shape("inputResize", &value)
                .expect_err("the malformed block refuses at the door");
            let body = body(error);
            assert_eq!(body["reason"], "bodyInvalid", "{body}");
            assert!(
                hint_names(&body, "inputResize needs {width,height,crop,pad?}"),
                "{body}"
            );
        };
        refused(json!("disabled"));
        refused(json!({"width":1024,"height":768}));
        refused(json!({"width":1024,"height":768,"crop":"middle"}));
        refused(json!({"width":1020,"height":768,"crop":"disabled"}));
        refused(json!({"width":4,"height":768,"crop":"disabled"}));
        refused(json!({"width":1024,"height":768,"crop":"disabled","scale":2}));
        refused(json!({
            "width":1024,"height":768,"crop":"disabled",
            "pad":{"left":0,"right":64,"top":0}
        }));
        refused(json!({
            "width":1024,"height":768,"crop":"disabled",
            "pad":{"left":0,"right":64,"top":0,"bottom":64,"extra":1}
        }));
        refused(json!({
            "width":1024,"height":768,"crop":"disabled",
            "pad":{"left":-8,"right":64,"top":0,"bottom":64}
        }));
        // The full door: the same malformed block on an i2i row answers at the door.
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.6}}}"#);
        let mut request = full_slots();
        extend(
            &mut request,
            r#"{"inputImage":"deas-inputs/a.png","inputResize":{"width":1020,"height":1020,"crop":"disabled"}}"#,
        );
        let refused = body(
            fill("anima", "i2i", None, &sheet, Some(&request))
                .expect_err("the malformed resize refuses before the queue"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(
            hint_names(&refused, "inputResize needs {width,height,crop,pad?}"),
            "{refused}"
        );
    }

    /// D14: the `videos`/`audio` lanes belong to mode ref2va ONLY on the MiniMax H3
    /// families; every other H3 video mode (`video`/`t2v`/`i2v`/`v2v`) would silently
    /// DROP them, so the door refuses by name: use mode ref2va or remove the lane.
    #[test]
    fn h3_video_modes_refuse_the_videos_audio_lanes_by_name() {
        for mode in ["video", "t2v", "i2v", "v2v"] {
            for lane in ["videos", "audio"] {
                let mut request = h3_slots("minimax_h3");
                let file = if lane == "videos" {
                    "deas-input-v1.mp4"
                } else {
                    "deas-inputs/s.wav"
                };
                extend(
                    &mut request,
                    &format!(
                        r#"{{"h3":{{"mode":"I2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0}},"images":["deas-inputs/first.png"],"{lane}":["{file}"]}}"#
                    ),
                );
                let refused = body(
                    fill("minimax-h3", mode, None, &sheet("{}"), Some(&request))
                        .expect_err(&format!("mode '{mode}' would drop the '{lane}' lane")),
                );
                assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
                assert!(
                    hint_names(
                        &refused,
                        &format!("the '{lane}' lane belongs to mode ref2va only")
                    ),
                    "{refused}"
                );
                assert!(
                    hint_names(
                        &refused,
                        &format!("mode '{mode}' drops them - use mode ref2va or remove the lane")
                    ),
                    "{refused}"
                );
            }
        }
        // Both lanes at once name both, plural.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"h3":{"mode":"I2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0},"images":["deas-inputs/first.png"],"videos":["deas-input-v1.mp4"],"audio":["deas-inputs/s.wav"]}"#,
        );
        let refused = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("both lanes refuse together"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(
                &refused,
                "the 'videos', 'audio' lanes belong to mode ref2va only"
            ),
            "{refused}"
        );
        // The same lanes on ref2va keep riding (the media-builder tests pin the result).
        let plan = ref2va(
            "minimax-h3",
            r#"{"images":["deas-inputs/a.png"],"videos":["deas-input-v1.mp4"]}"#,
        )
        .expect("ref2va consumes the video lane");
        assert!(
            plan.extras["h3"]["media"].is_array(),
            "the media bag rides the intent"
        );
    }

    /// W2 (PRF2-B): the silent-drop class closed on the NON-H3 video recipes too.
    /// The resolved matrix (compiler paths probed first): the `videos`/`audio` lanes
    /// have exactly ONE reader in the whole video arm - the MiniMax H3 families'
    /// ref2va media bag (`build_media`) - and the ltx-2/wan recipes read no reference
    /// lane at all (their inputs ride firstFrame/lastFrame/sourceVideo and the family
    /// block; the ltx-2 ref2va block has no media leg). So every non-H3 family/mode
    /// combination refuses the lanes by name through the SAME formatter home; the H3
    /// half keeps its own sentence, and the combination that DOES read a lane
    /// (H3 ref2va) still queues it (pinned above).
    #[test]
    fn the_non_h3_video_recipes_refuse_the_silently_dropped_lanes() {
        let ltx = || {
            extras(
                r#"{"checkpoint":"ltx/model.safetensors","positivePrompt":"x",
                    "diffusion":{"textEncoder":"gemma.safetensors","clipType":"ltxv","vae":"video_vae.safetensors"},
                    "ltx":{"textProjection":"proj.safetensors","audioVae":"audio_vae.safetensors","passes":1}}"#,
            )
        };
        let wan = || {
            extras(
                r#"{"checkpoint":"wan/model.safetensors","positivePrompt":"x",
                    "diffusion":{"textEncoder":"umt5_xxl.safetensors","clipType":"wan","vae":"wan_2.1_vae.safetensors"},
                    "wan":{"lowModel":"wan_low.safetensors","shiftHigh":5.0,"shiftLow":1.0,"refinerStep":2}}"#,
            )
        };
        let lanes = [
            ("videos", "deas-input-v1.mp4"),
            ("audio", "deas-inputs/s.wav"),
        ];
        for (family, mode, slots) in [
            ("ltx-2", "t2v", ltx()),
            ("ltx-2", "i2v", ltx()),
            ("ltx-2", "v2v", ltx()),
            ("ltx-2", "video", ltx()),
            ("ltx-2", "ref2va", ltx()),
            ("wan", "i2v", wan()),
            ("wan", "video", wan()),
        ] {
            for (lane, file) in lanes {
                let mut request = slots.clone();
                extend(&mut request, &format!(r#"{{"{lane}":["{file}"]}}"#));
                let refused = body(
                    fill(family, mode, None, &sheet("{}"), Some(&request)).expect_err(&format!(
                        "family '{family}' mode '{mode}' would drop the '{lane}' lane"
                    )),
                );
                assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
                assert!(
                    hint_names(
                        &refused,
                        &format!("the '{lane}' lane dropped by this recipe")
                    ),
                    "the refusal names the lane and the drop: {refused}"
                );
                assert!(
                    hint_names(
                        &refused,
                        &format!("family '{family}' mode '{mode}' consumes neither lane")
                    ),
                    "{refused}"
                );
                assert!(
                    hint_names(
                        &refused,
                        "run the row on a MiniMax H3 family in mode ref2va"
                    ),
                    "the refusal names the arm that reads the lane: {refused}"
                );
            }
        }
        // Both lanes at once name both, plural, through the same formatter.
        let mut request = ltx();
        extend(
            &mut request,
            r#"{"videos":["deas-input-v1.mp4"],"audio":["deas-inputs/s.wav"]}"#,
        );
        let refused = body(
            fill("ltx-2", "t2v", None, &sheet("{}"), Some(&request))
                .expect_err("both lanes refuse together"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(
                &refused,
                "the 'videos', 'audio' lanes dropped by this recipe"
            ),
            "{refused}"
        );
        // The other direction: the same families queue the lanes-free rows, and the
        // H3 ref2va combination that DOES read the lanes keeps riding (the pin above
        // carries the media bag; here the queue-side proof stays green).
        fill("ltx-2", "t2v", None, &sheet("{}"), Some(&ltx())).expect("lanes-free ltx fills");
        fill("wan", "i2v", None, &sheet("{}"), Some(&wan())).expect("lanes-free wan fills");
    }

    #[test]
    fn the_exact_size_door_cuts_from_the_rows_own_canvas() {
        // P-10: the row names the canvas on the family grid and the size its file gets.
        let film = |height: u64| {
            let mut request = h3_slots("minimax_h3");
            request["h3"]["mode"] = json!("T2VA");
            request.insert(
                "exactSize".to_owned(),
                json!({"width":1920,"height":height}),
            );
            let dials: Dials = serde_json::from_value(json!({"width":1920,"height":1088})).unwrap();
            fill(
                "minimax-h3",
                "t2v",
                Some(&dials),
                &sheet("{}"),
                Some(&request),
            )
        };
        assert_eq!(
            film(1080).unwrap().plan().extras["exactSize"]["height"],
            1080
        );
        for refused in [1000, 1081, 1090] {
            let error = film(refused).expect_err("does not fit the canvas");
            assert!(hint_names(&body(error), "exactSize"), "{refused}");
        }
    }

    #[test]
    fn the_stream_decode_door_names_the_families_with_a_leg() {
        // P-02b2/P-02c2: LTX and Wan rows admit the explicit control at the door (the stock
        // compile owns the scope law); an image family has no stream leg and the door refuses
        // by name before any intent is built.
        let request = extras(
            r#"{"checkpoint":"ltx/model.safetensors","positivePrompt":"x",
                "diffusion":{"textEncoder":"gemma.safetensors","clipType":"ltxv","vae":"video_vae.safetensors"},
                "ltx":{"audioVae":"audio_vae.safetensors","passes":1},"streamDecode":true}"#,
        );
        let plan = fill("ltx-2", "t2v", None, &sheet("{}"), Some(&request))
            .expect("an LTX row admits the stream leg at the door")
            .plan();
        assert_eq!(plan.extras["streamDecode"], json!(true));
        let wan_request = extras(
            r#"{"checkpoint":"wan/model.safetensors","positivePrompt":"x",
                "diffusion":{"textEncoder":"umt5_xxl.safetensors","clipType":"wan","vae":"wan_2.1_vae.safetensors"},
                "wan":{"lowModel":"wan_low.safetensors","shiftHigh":5.0,"shiftLow":1.0,"refinerStep":2},"streamDecode":true}"#,
        );
        fill("wan", "i2v", None, &sheet("{}"), Some(&wan_request))
            .expect("a Wan row admits the stream leg at the door");
        // An image family's closed key-set wall refuses the key before any family arm: the
        // hint names it, and the closed set stays the stock compiler's optional keys plus the
        // slots and controls.
        let refused = body(
            fill("krea-2", "t2i", None, &sheet("{}"), Some(&extras(
                r#"{"checkpoint":"krea/model.safetensors","positivePrompt":"x",
                    "diffusion":{"textEncoder":"qwen3vl_4b.safetensors","clipType":"krea2","vae":"qwen_image_vae.safetensors"},"streamDecode":true}"#,
            )))
                .expect_err("an image family has no stream leg"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "streamDecode"));
    }

    /// Door walls, additive (owner ruling 2026-12-13): `rtxPost` rides ANY image family —
    /// anima t2i and krea-2 i2i both pass the door without a pairing refusal, and the
    /// block rides the completed intent.
    #[test]
    fn rtx_post_passes_the_door_on_anima_t2i_and_krea2_i2i() {
        use crate::install::Backend;
        let nvidia = || Some(Backend::Nvidia);
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.6},"krea-2":{"denoise":0.6}}}"#);
        let mut t2i = full_slots();
        extend(&mut t2i, r#"{"rtxPost":{"denoise":"Ultra"}}"#);
        let intent = fill_at("anima", "t2i", None, &sheet, Some(&t2i), None, nvidia())
            .map(FillOutcome::plan)
            .expect("anima t2i with rtxPost passes the door walls")
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(intent["rtxPost"]["denoise"], "Ultra");
        let mut i2i = full_slots();
        i2i["diffusion"] = json!({
            "textEncoder": "qwen3-0.6b.safetensors",
            "clipType": "krea2",
            "vae": "wan_2.1_vae.safetensors",
            "family": "krea-2"
        });
        extend(
            &mut i2i,
            r#"{"inputImage":"deas-inputs/a.png","rtxPost":{"denoise":"Ultra"}}"#,
        );
        let intent = fill_at("krea-2", "i2i", None, &sheet, Some(&i2i), None, nvidia())
            .map(FillOutcome::plan)
            .expect("krea-2 i2i with rtxPost passes the door walls")
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(intent["rtxPost"]["denoise"], "Ultra");
    }

    /// The H3 Dial Rack on the STILL arm answers its walls at the fill plane, from the
    /// video arm's ONE constant homes (`is_h3`, `DIAL_ROWS`, `validate_dial_row`): the
    /// arm-aware family wall, the cap, the row grammar, and the still correction — a
    /// `time` curve has no clip clock on a still and refuses by name.
    #[test]
    fn the_still_rack_walls_answer_at_the_door_from_the_video_homes() {
        let sheet_h3 = sheet(r#"{"families":{"minimax-h3":{"denoise":1.0}}}"#);
        let row = |family: &str, dials: &str| {
            fill(
                family,
                "i2i",
                None,
                &sheet_h3,
                Some(&extras(&format!(
                    r#"{{"inputImage":"deas-inputs/pic.png","dials":{dials}}}"#
                ))),
            )
        };
        // (1) The family wall is arm-aware: a non-H3 image family refuses, naming both
        // arms the rack rides and the family that has neither.
        let refused = body(
            row(
                "sdxl",
                r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5}]"#,
            )
            .expect_err("the rack has no home on a non-H3 image family"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(
                &refused,
                "MiniMax H3 video rows or the MiniMax H3 still-image Director arm"
            ) && hint_names(&refused, "family 'sdxl' has no rack"),
            "{refused}"
        );
        // (2) The stock row grammar refuses a bad row with the STOCK words — one home,
        // `jobs_video::validate_dial_row`, no restated row rules.
        let refused = body(
            row(
                "minimax-h3",
                r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5,"hold":true}]"#,
            )
            .expect_err("hold rows are outside the intent-parity vocabulary"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(
            hint_names(&refused, "Invalid dials")
                && hint_names(&refused, "hold rows are unsupported"),
            "{refused}"
        );
        // (3) The cap is the video arm's one constant: one row over `DIAL_ROWS` refuses
        // by the same number.
        let many: Vec<_> = (0..=crate::jobs_video::DIAL_ROWS)
            .map(|n| json!({"dial":format!("dials/d{n}.safetensors"),"strength":1}))
            .collect();
        let refused = body(
            row(
                "minimax-h3",
                &serde_json::to_string(&many).expect("fixture rows serialize"),
            )
            .expect_err("the rack carries at most DIAL_ROWS rows"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(
            hint_names(
                &refused,
                &format!("at most {} rows", crate::jobs_video::DIAL_ROWS)
            ),
            "{refused}"
        );
        // (4) THE STILL CORRECTION: a `time` curve has no clip clock on a still, so it
        // refuses by name — the compile mirror is `jobs_video::validate_still_dials`.
        let refused = body(
            row(
                "minimax-h3",
                r#"[{"dial":"dials/h3_calm.safetensors","strength":1,"time":{"type":"keys","points":[[0,0],[2,1]],"unit":"seconds"}}]"#,
            )
            .expect_err("a still has no clip clock to sample a time curve against"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(&refused, "time curves need a video clip clock"),
            "{refused}"
        );
    }

    /// The Dial Rack pairs with the Director switch at the door: on an image row the
    /// ARRAY `dials` wire word IS the rack, and the arm it steers (`MiniMaxH3Director`)
    /// engages on `h3Edit.ref2img: true`. A row that does not engage the arm refuses by
    /// name (the stock mirror `jobs::compile` answers the same story); a row that does
    /// carries the rack into its intent verbatim — intent parity, {dial, strength, on?,
    /// time?} in, and the time curve already refused above.
    #[test]
    fn the_rack_pairs_with_the_director_switch_at_the_door() {
        let sheet_h3 = sheet(r#"{"families":{"minimax-h3":{"denoise":1.0}}}"#);
        let rack = r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5},{"dial":"dials/unused.safetensors","strength":1,"on":false}]"#;
        let row = |edit: &str| {
            fill(
                "minimax-h3",
                "i2i",
                None,
                &sheet_h3,
                Some(&extras(&format!(
                    r#"{{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"}},"inputImage":"deas-inputs/pic.png","h3Edit":{{ {edit} }},"dials":{rack}}}"#
                ))),
            )
        };
        // (1) The stock picture-edit arm (no switch) has no rack: the refusal names the
        // switch and says what the rack rides.
        let refused = body(
            row(r#""shiftVideo":1.0,"shiftAudio":1.0"#)
                .expect_err("the stock picture-edit arm has no Dial Rack"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(&refused, "h3Edit.ref2img")
                && hint_names(&refused, "this row engages neither"),
            "{refused}"
        );
        // (2) The switch engages the arm, and the rack rides into the flat intent
        // VERBATIM — the exact rows the request carried, active or not (the rack node's
        // own row filter is what drops the inactive rows at compose, one home with the
        // video arm).
        let plan = row(r#""shiftVideo":1.0,"shiftAudio":1.0,"audioVae":"minimax_h3/audio_vae.safetensors","ref2img":true"#)
            .expect("the rack rides the Director still arm")
            .plan();
        assert_eq!(
            plan.extras["dials"],
            serde_json::from_str::<Value>(rack).expect("the fixture rack parses"),
            "intent parity: the door carries exactly the rows the request carried"
        );
        // (3) A row with no `h3Edit` at all engages no arm: same refusal, same words.
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &sheet_h3,
                Some(&extras(
                    r#"{"checkpoint":"minimax_h3/model.safetensors","positivePrompt":"a lighthouse at dusk","outputPrefix":"agent/run","diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},"inputImage":"deas-inputs/pic.png","dials":[{"dial":"dials/h3_motion.safetensors","strength":1.5}]}"#,
                )),
            )
            .expect_err("a still without the Director arm has no rack"),
        );
        assert_eq!(refused["reason"], "modeUnsupported", "{refused}");
        assert!(
            hint_names(&refused, "h3Edit.ref2img")
                && hint_names(&refused, "this row engages neither"),
            "{refused}"
        );
    }

    /// THE DO-NO-HARM GATE for the overloaded wire word: the ladder OBJECT shape is
    /// lifted as the tier by the queue door before the fill plane, so the rack wall
    /// only ever answers the ARRAY shape. Pinned here at the fill plane: a ladder
    /// block rides the request tier and resolves exactly as before the leg, and the
    /// rack wall never intercepts it.
    #[test]
    fn the_ladder_object_shape_is_lifted_before_the_rack_wall() {
        let ladder = serde_json::from_value::<Dials>(json!({"steps": 8, "cfg": 7, "denoise": 0.6}))
            .expect("the fixture ladder block parses");
        let default_sheet = DefaultsSheet::default();
        let plan = fill(
            "sdxl",
            "i2i",
            Some(&ladder),
            &default_sheet,
            Some(&extras(
                r#"{"checkpoint":"sd/model.safetensors","positivePrompt":"a cat","outputPrefix":"DEAS_test","inputImage":"deas-inputs/src.png"}"#,
            )),
        )
        .expect("the ladder block is the tier, not a rack")
        .plan();
        assert_eq!(plan.dial("steps"), Some(json!(8)));
        // `cfg` is a float dial: the tier types it as f64, so it lands as 7.0.
        assert_eq!(plan.dial("cfg"), Some(json!(7.0)));
        assert_eq!(plan.dial("denoise"), Some(json!(0.6)));
        // And the rack wall answers a NON-array value honestly if one ever arrives at
        // the fill plane: the shape law, not a guess.
        let refused = body(
            fill(
                "minimax-h3",
                "i2i",
                None,
                &sheet(r#"{"families":{"minimax-h3":{"denoise":1.0}}}"#),
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png","dials":{"steps":8}}"#,
                )),
            )
            .expect_err("an object is the ladder tier, which the door lifts before here"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(
            hint_names(&refused, "dials must be a list of rack rows"),
            "{refused}"
        );
    }

    /// SOURCE-LIFT (law): every word the door serves for the `ref2img` law is production prose, not test
    /// prose — the pin greps this file for the declaration each served hint is built from, so the hints
    /// cannot rot into the tests alone. And the stock compiler's mirror must keep telling the SAME story:
    /// it names both the node that loads the latents and the field that engages it.
    #[test]
    fn the_ref2img_refusal_words_are_lifted_from_the_production_source() {
        const DOOR: &str = include_str!("fill_plane.rs");
        const COMPILE: &str = include_str!("../jobs.rs");
        for (name, law) in [
            ("H3_REF2IMG_ROWS_LAW", H3_REF2IMG_ROWS_LAW),
            ("H3_REF2IMG_AUDIO_LAW", H3_REF2IMG_AUDIO_LAW),
            ("H3_REF2IMG_AUDIO_ORPHAN_LAW", H3_REF2IMG_AUDIO_ORPHAN_LAW),
            ("H3_REF2IMG_SHAPE_LAW", H3_REF2IMG_SHAPE_LAW),
            ("H3_REF2IMG_ROWS_SHAPE_LAW", H3_REF2IMG_ROWS_SHAPE_LAW),
        ] {
            // rustfmt may wrap the assignment (`: &str =\n    "…"`) when the line exceeds the
            // width, so the pin is the named const AND the exact law as one quoted literal in
            // this file — not one physical line.
            assert!(
                DOOR.contains(&format!("const {name}: &str ="))
                    && DOOR.contains(&format!("\"{law}\"")),
                "{name}: the served words must live in the door's own source, not only in a test"
            );
        }
        assert!(
            COMPILE.contains("h3Edit.ref2img")
                && COMPILE.contains("MiniMaxH3Director")
                && COMPILE.contains("audio VAE")
                && DOOR.contains("MiniMaxH3Director"),
            "compile and door must name the same node, the same field and the same missing component"
        );
        assert!(
            COMPILE.contains("pub(crate) const H3_REF2IMG_ROWS_LAW: &str =")
                && COMPILE.contains("pub(crate) const H3_REF2IMG_AUDIO_LAW: &str =")
                && COMPILE.contains("pub(crate) const H3_REF2IMG_AUDIO_ORPHAN_LAW: &str =")
                && COMPILE.contains("pub(crate) const H3_REF2IMG_ROWS_SHAPE_LAW: &str =")
                && COMPILE.contains(H3_REF2IMG_ROWS_SHAPE_LAW),
            "compile's mirror words are named declarations in its own source, and the rows' shape sentence is the SAME bytes on both sides"
        );
    }

    /// REFMOD BUNDLE EXISTENCE LAW (owner ruling 2026-12-06, the silent-skip bug): a row naming a
    /// bundle the engine does not have is refused at the door instead of rendering with the
    /// identity lane silently skipped (the live failure: the Director logged `RefMod 1 '...'`
    /// skipped and the job finished GREEN with no reference). The hint is actionable: it names
    /// the `refmods` folder, where the file must sit, and BOTH accepted spellings.
    #[test]
    fn a_refmod_row_naming_a_missing_bundle_refuses_naming_the_folder_and_both_spellings() {
        let shelf = tempfile::tempdir().expect("models root");
        let roots = vec![shelf.path().to_path_buf()];
        // The video arm's bag, written as a FILE name - the spelling that broke live.
        let video = ref2va(
            "minimax-h3",
            r#"{"refmods":[{"slot":1,"name":"mannequin-poses-generic.safetensors","strength":1}]}"#,
        )
        .expect("the grammar admits both spellings");
        let refused = body(
            check_refmod_bundles(&video, Some(&roots))
                .expect_err("a bundle that is not on the shelf never renders blind"),
        );
        assert_eq!(refused["reason"], "refmodMissing", "{refused}");
        let hint = refused["hint"].as_str().expect("an actionable hint");
        assert!(hint.contains("h3.refmods"), "{hint}");
        assert!(
            hint.contains("refmods` folder"),
            "{hint}: the folder is named"
        );
        assert!(
            hint.contains("<models root>/refmods/<name>.safetensors"),
            "{hint}: the placement is named, and no root path is uttered (E26)"
        );
        assert!(
            hint.contains("\"mannequin-poses-generic\""),
            "{hint}: the bare spelling"
        );
        assert!(
            hint.contains("\"mannequin-poses-generic.safetensors\""),
            "{hint}: the file-name spelling"
        );
        // The still arm's rows ride the same law under their own key.
        let still = fill(
            "minimax-h3",
            "i2i",
            None,
            &sheet(r#"{"families":{"minimax-h3":{"denoise":1.0}}}"#),
            Some(&extras(r#"{
                "checkpoint": "minimax_h3/model.safetensors",
                "positivePrompt": "a marble bust",
                "outputPrefix": "doc/run",
                "diffusion": {"textEncoder": "minimax_h3.safetensors", "clipType": "minimax", "vae": "h3_video_vae.safetensors"},
                "inputImage": "deas-inputs/pic.png",
                "h3Edit": {"shiftVideo": 1.0, "shiftAudio": 1.0, "audioVae": "minimax_h3/audio_vae.safetensors", "ref2img": true, "refmods": [{"slot": 1, "name": "docG2-keeper", "strength": 1.0}]}
            }"#)),
        )
        .expect("a RefMod still fills")
        .plan();
        let refused = body(
            check_refmod_bundles(&still, Some(&roots)).expect_err("the still arm refuses too"),
        );
        assert_eq!(refused["reason"], "refmodMissing", "{refused}");
        assert!(hint_names(&refused, "h3Edit.refmods"), "{refused}");
        assert!(
            hint_names(&refused, "\"docG2-keeper.safetensors\""),
            "{refused}: both spellings ride the hint even when the row wrote the bare one"
        );
    }

    /// A bundle that IS on the shelf satisfies the law whichever spelling the row used: the row's
    /// name and the file's name are one bundle to the Director, which resolves the BARE name
    /// inside `refmods` (the compose home strips a trailing extension in any case).
    #[test]
    fn a_refmod_row_whose_bundle_is_on_the_shelf_passes_in_either_spelling() {
        let shelf = tempfile::tempdir().expect("models root");
        let bundles = shelf.path().join("refmods");
        std::fs::create_dir_all(&bundles).expect("refmods folder");
        std::fs::write(
            bundles.join("mannequin-poses-generic.safetensors"),
            b"fixture-bundle",
        )
        .expect("fixture bundle");
        let roots = vec![shelf.path().to_path_buf()];
        for name in [
            "mannequin-poses-generic",
            "mannequin-poses-generic.safetensors",
            "mannequin-poses-generic.SAFETENSORS",
        ] {
            let plan = ref2va(
                "minimax-h3",
                &format!(r#"{{"refmods":[{{"slot":1,"name":"{name}","strength":1}}]}}"#),
            )
            .unwrap_or_else(|error| panic!("a row naming {name} fills: {error:?}"));
            check_refmod_bundles(&plan, Some(&roots))
                .unwrap_or_else(|error| panic!("{name} resolves on disk: {:?}", error.body_json()));
        }
    }

    /// A models folder that cannot be read is not a free pass: the door cannot PROVE the bundle
    /// exists, so it refuses - the posture the input-reference law takes when no input root is
    /// derivable. A row with no `refmods` rows never touches the law, environment or not.
    #[test]
    fn a_refmod_row_over_no_readable_models_folder_refuses_rather_than_rendering_blind() {
        let video = ref2va(
            "minimax-h3",
            r#"{"refmods":[{"slot":1,"name":"keeper","strength":1}]}"#,
        )
        .expect("the bag fills");
        let refused = body(
            check_refmod_bundles(&video, None)
                .expect_err("an unstatable bundle cannot be admitted"),
        );
        assert_eq!(refused["reason"], "maintenanceActive", "{refused}");
        assert!(hint_names(&refused, "refmods"), "{refused}");
        let plain =
            ref2va("minimax-h3", r#"{"images":["deas-inputs/a.png"]}"#).expect("ref2va fills");
        check_refmod_bundles(&plain, None).expect("a row with no RefMod rows is untouched");
    }

    // --- LEG M9c: the video recipe arms (ref2va / video) ---------------------

    /// Stock's video key law mirrored as test constants (`jobs_video::FIELDS` /
    /// `OPTIONAL`, read there and pinned here as the whitelist the emitted flat
    /// intent must never leave).
    const STOCK_VIDEO_FIELDS: [&str; 17] = [
        "recipeId",
        "version",
        "family",
        "positivePrompt",
        "negativePrompt",
        "model",
        "textEncoder",
        "vae",
        "seed",
        "width",
        "height",
        "frames",
        "frameRate",
        "steps",
        "cfg",
        "sampler",
        "scheduler",
    ];
    const STOCK_VIDEO_OPTIONAL: [&str; 15] = [
        "multiPass",
        "dials",
        "streamDecode",
        "faceRefine",
        "enhancedPreview",
        "latentUpscale",
        "videoPost",
        "outputPrefix",
        "sourceVideo",
        "output",
        "loras",
        "options",
        "firstFrame",
        "lastFrame",
        "chunks",
    ];
    /// Not in the stock OPTIONAL array: the audio wrapper `jobs::compile`
    /// validates through `audio_post::settings` and STRIPS before dispatch
    /// (jobs.rs:448-451; jobs_audio_post.rs:13-32). LEG M15: the door emits it
    /// for video intents, so the whitelist mirror carries it with its own
    /// source home cited — a third stock array, not a fudge of the second.
    /// `exactSize` is stripped the same way (`exact_size.rs`): only the savers read it.
    const STOCK_VIDEO_WRAPPER_KEYS: [&str; 2] = ["audioEnhance", "exactSize"];

    /// Complete h3 video slots: the resolver answers checkpoint + the split-loader
    /// recipe for `loader: "diffusion"` families; the door maps them onto the
    /// video arm's model/textEncoder/vae.
    fn h3_slots(prefix: &str) -> Map<String, Value> {
        extras(&format!(
            r#"{{
                "checkpoint": "{prefix}/model.safetensors",
                "positivePrompt": "a lighthouse at dusk",
                "outputPrefix": "agent/run",
                "diffusion": {{
                    "textEncoder": "minimax_h3.safetensors",
                    "clipType": "minimax",
                    "vae": "h3_video_vae.safetensors"
                }},
                "h3": {{
                    "audioVae": "h3_audio_vae.safetensors",
                    "shiftVideo": 1.0,
                    "shiftAudio": 1.0
                }}
            }}"#
        ))
    }

    fn ref2va(family: &str, extra: &str) -> Result<IntentPlan, ApiError> {
        let mut request = h3_slots(if family == "minimax-h3" {
            "minimax_h3"
        } else {
            "hyperflow"
        });
        extend(&mut request, extra);
        fill(family, "ref2va", None, &sheet("{}"), Some(&request)).map(FillOutcome::plan)
    }

    #[test]
    fn ref2va_media_builder_pins_lane_slots_per_stock_lane_order() {
        // Mirror of `validate_h3_media`: slot is the item's position in its own
        // lane (0-based, `slot < lane max`), lanes ordered images, videos, audio.
        let plan = ref2va(
            "minimax-h3",
            r#"{"images":["deas-inputs/a.png","deas-inputs/b.png","deas-inputs/c.png"],
                "videos":["deas-input-v1.mp4","deas-input-v2.mp4"],
                "audio":["deas-inputs/song.wav"]}"#,
        )
        .expect("ref2va fills");
        let intent = plan.complete_or_refuse().expect("complete");
        let media = intent["h3"]["media"].as_array().expect("media");
        assert_eq!(media.len(), 6);
        let slots_of = |kind: &str| -> Vec<u64> {
            media
                .iter()
                .filter(|item| item["type"] == kind)
                .map(|item| item["slot"].as_u64().expect("slot"))
                .collect()
        };
        assert_eq!(slots_of("image"), vec![0, 1, 2]);
        assert_eq!(slots_of("video"), vec![0, 1]);
        assert_eq!(slots_of("audio"), vec![0]);
        assert_eq!(intent["h3"]["mode"], "REF2VA");
        assert_eq!(intent["recipeId"], VIDEO_RECIPE_ID);
        assert_eq!(intent["model"], "minimax_h3/model.safetensors");
        assert_eq!(intent["textEncoder"], "minimax_h3.safetensors");
        assert_eq!(intent["vae"], "h3_video_vae.safetensors");
        // The raw arrays are consumed by the arm: the whitelist never sees them.
        for stray in [
            "images",
            "videos",
            "audio",
            "refmods",
            "diffusion",
            "checkpoint",
        ] {
            assert!(
                !intent.as_object().expect("object").contains_key(stray),
                "{stray} leaked"
            );
        }
    }

    #[test]
    fn a_trim_decorated_audio_entry_lands_the_stock_trim_pair_on_its_media_row() {
        // The audio-trim law at the door: `validate_h3_media`'s trim SHAPE is
        // mirrored (finite seconds 0..=3600, trimStart < trimEnd) and the pair
        // lands on the lane row verbatim; the 2–15 s clip wall stays stock-side
        // at prepare, where it counts the TRIMMED span.
        let plan = ref2va(
            "minimax-h3",
            r#"{"audio":[{"file":"deas-inputs/a.mp3","trimStart":3.43,"trimEnd":15.14}]}"#,
        )
        .expect("a decorated audio reference fills");
        let intent = plan.complete_or_refuse().expect("complete");
        let media = intent["h3"]["media"].as_array().expect("media");
        assert_eq!(media.len(), 1);
        assert_eq!(
            media[0],
            json!({
                "type": "audio",
                "file": "deas-inputs/a.mp3",
                "slot": 0,
                "trimStart": 3.43,
                "trimEnd": 15.14
            }),
            "the trim pair rides the row byte-equal"
        );
    }

    #[test]
    fn a_trim_start_only_entry_emits_trim_start_without_trim_end() {
        let plan = ref2va(
            "minimax-h3",
            r#"{"videos":[{"file":"deas-input-v1.mp4","trimStart":2.0}]}"#,
        )
        .expect("a trimStart-only entry fills");
        let intent = plan.complete_or_refuse().expect("complete");
        let row = &intent["h3"]["media"][0];
        assert_eq!(row["type"], "video");
        assert_eq!(row["trimStart"], json!(2.0));
        assert!(row.get("trimEnd").is_none(), "no trimEnd key is minted");
    }

    #[test]
    fn a_trim_end_not_after_trim_start_refuses_naming_the_stock_order_law() {
        for pair in [
            r#""trimStart":15.0,"trimEnd":15.0"#,
            r#""trimStart":15.14,"trimEnd":3.43"#,
        ] {
            let error = body(
                ref2va(
                    "minimax-h3",
                    &format!(r#"{{"audio":[{{"file":"deas-inputs/a.mp3",{pair}}}]}}"#),
                )
                .expect_err("trimStart must precede trimEnd"),
            );
            assert_eq!(error["reason"], "bodyInvalid", "{pair}");
            assert!(
                hint_names(&error, "trimStart must come before trimEnd"),
                "the hint names the stock order law: {error}"
            );
        }
    }

    #[test]
    fn a_trim_beyond_3600_refuses_naming_the_stock_range_law() {
        let error = body(
            ref2va(
                "minimax-h3",
                r#"{"audio":[{"file":"deas-inputs/a.mp3","trimStart":3601.0}]}"#,
            )
            .expect_err("the stock trim range"),
        );
        assert_eq!(error["reason"], "bodyInvalid");
        assert!(
            hint_names(&error, "0..=3600"),
            "the hint names the range: {error}"
        );
    }

    #[test]
    fn an_entry_object_with_a_foreign_key_refuses_naming_the_closed_set() {
        // `mediaMode` is a real stock h3.media word but a UI-only one: the door's
        // entry closed set is file, trimStart?, trimEnd? (the stock trim law).
        let error = body(
            ref2va(
                "minimax-h3",
                r#"{"videos":[{"file":"deas-input-v1.mp4","mediaMode":"audio"}]}"#,
            )
            .expect_err("the closed entry set"),
        );
        assert_eq!(error["reason"], "bodyInvalid");
        let hint = error["hint"].as_str().expect("hint");
        assert!(
            hint.contains("mediaMode"),
            "the refusal names the key: {hint}"
        );
        assert!(
            hint.contains("closed set"),
            "the refusal names the closed set: {hint}"
        );
    }

    #[test]
    fn the_images_lane_refuses_entry_objects_naming_the_string_law() {
        for entry in [
            r#"{"file":"deas-inputs/a.png","trimStart":1.0,"trimEnd":5.0}"#,
            r#"{"file":"deas-inputs/a.png"}"#,
        ] {
            let error = body(
                ref2va("minimax-h3", &format!(r#"{{"images":[{entry}]}}"#))
                    .expect_err("images stay string-only"),
            );
            assert_eq!(error["reason"], "bodyInvalid", "{entry}");
            let hint = error["hint"].as_str().expect("hint");
            assert!(
                hint.contains("images"),
                "the refusal names the lane: {hint}"
            );
            assert!(
                hint.contains("plain placement names"),
                "the refusal names the string law: {hint}"
            );
        }
    }

    #[test]
    fn hyperflow_ref2va_refuses_video_refs_naming_the_image_only_law() {
        let body = body(
            ref2va(
                "minimax-h3-hyperflow",
                r#"{"videos":["deas-input-v1.mp4"]}"#,
            )
            .expect_err("GGUF refs are images only"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "image references only"));
    }

    #[test]
    fn refmods_strength_edges_refuse_zero_and_one_point_one() {
        for strength in ["0.0", "1.1"] {
            let body = body(
                ref2va(
                    "minimax-h3",
                    &format!(
                        r#"{{"images":["deas-inputs/a.png"],"refmods":[{{"slot":1,"name":"char.safetensors","strength":{strength}}}]}}"#
                    ),
                )
                .expect_err("strength is (0, 1]"),
            );
            assert_eq!(body["reason"], "bodyInvalid", "{strength}");
            assert!(hint_names(&body, "strength"));
        }
        let plan = ref2va(
            "minimax-h3",
            r#"{"images":["deas-inputs/a.png"],"refmods":[{"slot":1,"name":"char.safetensors","strength":1.0}]}"#,
        )
        .expect("1.0 is inside (0, 1]");
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["h3"]["refmods"][0]["slot"], 1);
    }

    #[test]
    fn refmods_row_negatives_answer_with_the_stock_strings_verbatim() {
        // LEG M15: the door arm now CALLS `jobs_video::validate_refmods` (:1035,
        // reached stock-side from `validate_h3`:927), so each refusal below is
        // the stock sentence itself, not a door-restated copy. The same rows
        // die compile-side in the stock suite's own row loop
        // (jobs_video_tests.rs:2444-2459) and in the harness's two-wall test
        // (intent_truth.rs), which is where the agreement is pinned.
        for bad in [
            r#"[{"slot":1,"name":"a.safetensors","strength":1},{"slot":1,"name":"b.safetensors","strength":1}]"#,
            r#"[{"slot":9,"name":"a.safetensors","strength":1}]"#,
            r#"[1]"#,
            r#"[{"slot":1,"name":"a.safetensors","strength":1,"enabled":false}]"#,
        ] {
            let answer = body(
                ref2va(
                    "minimax-h3",
                    &format!(r#"{{"images":["deas-inputs/a.png"],"refmods":{bad}}}"#),
                )
                .expect_err("this row breaks the stock law"),
            );
            assert_eq!(answer["reason"], "bodyInvalid", "{bad}");
            assert!(
                hint_names(&answer, "Invalid h3.refmods row"),
                "{bad} -> {answer}"
            );
        }
        // The cap string is stock's own too: nine distinct rows, no dup wall.
        let rows: Vec<String> = (1..=9)
            .map(|n| format!(r#"{{"slot":{n},"name":"a.safetensors","strength":1}}"#))
            .collect();
        let answer = body(
            ref2va(
                "minimax-h3",
                &format!(
                    r#"{{"images":["deas-inputs/a.png"],"refmods":[{}]}}"#,
                    rows.join(",")
                ),
            )
            .expect_err("nine rows is outside the 1-8 cap"),
        );
        assert!(hint_names(&answer, "h3.refmods: 1-8 rows"), "{answer}");
    }

    #[test]
    fn audio_enhance_wrapper_lands_the_intent_and_stock_shape_laws_fire_at_the_door() {
        // LEG M15: the video arm calls the stock `audio_post::settings` law
        // (jobs_audio_post.rs:13-32, pub(crate) widened visibility-only). The
        // wrapper lands top-level and survives to the plan (the drain hands it
        // to the stock machinery, which strips it from the recipe and runs the
        // native post-render stage — jobs.rs:448-451/2387); the graph truth is
        // pinned by the intent-truth differential, not by this unit test.
        let plan = ref2va(
            "minimax-h3",
            r#"{"images":["deas-inputs/a.png"],"audioEnhance":{"mode":"clean","profile":"mix"}}"#,
        )
        .expect("clean/mix is stock-legal on the video recipe");
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(
            intent["audioEnhance"],
            json!({"mode": "clean", "profile": "mix"}),
            "the wrapper rides verbatim, top-level, exactly where stock reads it"
        );
        // deep is speech-only stock-side; the door answers the stock sentence.
        let answer = body(
            ref2va(
                "minimax-h3",
                r#"{"images":["deas-inputs/a.png"],"audioEnhance":{"mode":"deep","profile":"mix"}}"#,
            )
            .expect_err("deep/mix is no stage"),
        );
        assert_eq!(answer["reason"], "bodyInvalid");
        assert!(hint_names(&answer, "Deep is speech-only"), "{answer}");
        // The shape law: mode alone is not a settings object (both keys are
        // required, `deny_unknown_fields`, device an optional auto|cpu|cuda).
        let answer = body(
            ref2va(
                "minimax-h3",
                r#"{"images":["deas-inputs/a.png"],"audioEnhance":{"mode":"clean"}}"#,
            )
            .expect_err("profile is required stock-side"),
        );
        assert!(hint_names(&answer, "AUDIO_SETTINGS: Expected"), "{answer}");
        let answer = body(
            ref2va(
                "minimax-h3",
                r#"{"images":["deas-inputs/a.png"],"audioEnhance":{"mode":"clean","profile":"mix","bogus":1}}"#,
            )
            .expect_err("unknown settings keys are refused stock-side"),
        );
        assert!(hint_names(&answer, "AUDIO_SETTINGS: Expected"), "{answer}");
    }

    #[test]
    fn ref2va_names_the_required_h3_fields_it_cannot_fabricate() {
        let request = extras(
            r#"{"checkpoint":"minimax_h3/model.safetensors",
                "positivePrompt":"x",
                "diffusion":{"textEncoder":"minimax_h3.safetensors","clipType":"minimax","vae":"h3_video_vae.safetensors"},
                "images":["deas-inputs/a.png"],
                "h3":{"shiftVideo":1.0,"shiftAudio":1.0}}"#,
        );
        let body = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("audioVae required"),
        );
        assert!(hint_names(&body, "audioVae"));
    }

    #[test]
    fn a_missing_path_style_reference_is_refused_naming_the_reference() {
        let body = body(
            ref2va("minimax-h3", r#"{"images":["C:\\inputs\\pic.png"]}"#)
                .expect_err("placement happened at the door; the arm sees grammar"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "C:\\inputs\\pic.png"));
    }

    #[test]
    fn video_mode_h3_pins_mode_vocabulary_and_the_director_slot_law() {
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"h3":{"mode":"I2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0},"images":["deas-inputs/first.png"]}"#,
        );
        let plan = fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
            .expect("I2VA fills")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["h3"]["mode"], "I2VA");
        assert_eq!(intent["h3"]["references"][0]["slot"], 0);
        assert_eq!(
            intent["h3"]["references"][0]["image"],
            "deas-inputs/first.png"
        );

        // The REF2VA word belongs to the ref2va mode.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"h3":{"mode":"REF2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0}}"#,
        );
        let rejection = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("REF2VA is the other mode"),
        );
        assert!(hint_names(&rejection, "ref2va"));

        // T2VA carries no image references.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"h3":{"mode":"T2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0},"images":["deas-inputs/first.png"]}"#,
        );
        let rejection = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("T2VA carries no refs"),
        );
        assert!(hint_names(&rejection, "T2VA"));
    }

    // AF2-M25a: the stock continuity law (`validate_continuity`, jobs_video.rs,
    // extracted from `validate_h3`'s `cont_ok` arm) mirrored at the door. A
    // grammar-bad `h3.continuity` never reaches stock prepare: the refusal is
    // bodyInvalid + the single home's hint, the same wall class the media and
    // refmods tests exercise - so the poison-row guard is never spent on
    // grammar. A legal row rides the intent verbatim.
    fn fl2va_continuity(continuity: &str) -> Map<String, Value> {
        // Stock-valid FL2VA row (director images, slots 0+1) carrying the given
        // continuity object as the request wrote it.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            &format!(
                r#"{{"h3":{{"mode":"FL2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0,"continuity":{continuity}}},"images":["deas-inputs/first.png","deas-inputs/second.png"]}}"#
            ),
        );
        request
    }

    #[test]
    fn video_h3_carries_a_legal_continuity_row_verbatim() {
        let request = fl2va_continuity(
            r#"{"session":"drill-1","sourceId":"","capture":false,"action":"walks forward","outputMode":"full"}"#,
        );
        let intent = fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
            .expect("FL2VA + a legal continuity row fills")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(
            intent["h3"]["continuity"],
            json!({"session": "drill-1", "sourceId": "", "capture": false, "action": "walks forward", "outputMode": "full"})
        );
    }

    #[test]
    fn the_door_refuses_an_unknown_continuity_key_naming_the_closed_set() {
        let request = fl2va_continuity(
            r#"{"session":"drill-1","sourceId":"","capture":false,"action":"walks forward","outputMode":"full","output":"full"}"#,
        );
        let refusal = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("`output` is not a continuity key; the door refuses, not prepare"),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(hint_names(&refusal, "h3.continuity"), "{refusal}");
        assert!(
            hint_names(&refusal, "closed set"),
            "the hint names the closed key law: {refusal}"
        );
    }

    #[test]
    fn the_door_refuses_source_kind_video_without_a_hex_source_id() {
        let request = fl2va_continuity(
            r#"{"session":"drill-1","sourceId":"clip-1","sourceKind":"video","capture":false,"action":"walks forward","outputMode":"full"}"#,
        );
        let refusal = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("sourceKind video needs a 64-lowercase-hex media id"),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(hint_names(&refusal, "sourceKind"), "{refusal}");
    }

    #[test]
    fn continuity_overlap_frames_pins_the_director_ladder() {
        let request = fl2va_continuity(
            r#"{"session":"drill-1","sourceId":"","capture":false,"action":"walks forward","outputMode":"full","overlapFrames":42}"#,
        );
        let refusal = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("42 is off the 73/56/39/22/5 ladder"),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(hint_names(&refusal, "overlapFrames"), "{refusal}");
        let request = fl2va_continuity(
            r#"{"session":"drill-1","sourceId":"","capture":false,"action":"walks forward","outputMode":"full","overlapFrames":73}"#,
        );
        let intent = fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
            .expect("73 rides through")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(intent["h3"]["continuity"]["overlapFrames"], 73);
    }

    #[test]
    fn the_door_refuses_continuity_rows_missing_a_required_field() {
        // capture, action and outputMode are required facts (the stock `cont_ok`
        // arms): a missing one is a door 422 naming the field family, never a
        // prepareRefused poison count.
        for (field, row) in [
            (
                "capture",
                r#"{"session":"drill-1","sourceId":"","action":"walks forward","outputMode":"full"}"#,
            ),
            (
                "action",
                r#"{"session":"drill-1","sourceId":"","capture":false,"outputMode":"full"}"#,
            ),
            (
                "outputMode",
                r#"{"session":"drill-1","sourceId":"","capture":false,"action":"walks forward"}"#,
            ),
        ] {
            let refusal = body(
                fill(
                    "minimax-h3",
                    "video",
                    None,
                    &sheet("{}"),
                    Some(&fl2va_continuity(row)),
                )
                .expect_err("{field} is required stock-side"),
            );
            assert_eq!(refusal["reason"], "bodyInvalid", "{field}: {refusal}");
            assert!(
                hint_names(&refusal, field),
                "the hint names {field}: {refusal}"
            );
        }
    }

    #[test]
    fn continuity_session_imports_is_refused_at_the_door() {
        // `_imports` is the stock import namespace; a row may not claim it.
        let request = fl2va_continuity(
            r#"{"session":"_imports","sourceId":"","capture":false,"action":"walks forward","outputMode":"full"}"#,
        );
        let refusal = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("_imports is reserved stock-side"),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(hint_names(&refusal, "session"), "{refusal}");
    }

    // AF2-M30: the stock closed h3 key set (`crate::jobs_video::H3_KEYS`, the
    // words `validate_h3` gates on) mirrored at the door's unknown-keys
    // wall. The live gap: row `cb46b38f-cf7e-471d-ad05-2f90e3646706` carried
    // `durationSeconds` at h3 top level (it belongs only inside
    // `h3.continuity`), passed the door (200 queue), died at stock prepare as
    // prepareRefused and burned the poison-row guard once. The door now
    // refuses foreign keys as bodyInvalid, naming every offender and the
    // closed set verbatim.
    #[test]
    fn the_door_refuses_h3_top_level_duration_seconds_naming_the_closed_set() {
        // Live-proof pin (row `cb46b38f-cf7e-471d-ad05-2f90e3646706`): the
        // misplaced word alone earns a door refusal, never a prepareRefused
        // poison count.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"h3":{"audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0,"durationSeconds":5.0}}"#,
        );
        let refusal = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request)).expect_err(
                "durationSeconds is not an h3 top-level key; the door refuses, not prepare",
            ),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(
            hint_names(&refusal, "h3.durationSeconds"),
            "the hint names the offending key by name: {refusal}"
        );
        assert!(
            hint_names(&refusal, "closed set"),
            "the hint names the closed key law: {refusal}"
        );
        for word in crate::jobs_video::H3_KEYS {
            assert!(
                hint_names(&refusal, word),
                "the hint quotes the closed set verbatim; missing '{word}': {refusal}"
            );
        }
        assert!(
            hint_names(&refusal, "h3.continuity"),
            "the hint carries the common-trap pointer: {refusal}"
        );
    }

    #[test]
    fn the_door_refuses_several_foreign_h3_keys_naming_all_sorted() {
        // One answer, every offender, sorted by key name (deterministic).
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"h3":{"audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0,"zzzAlien":1,"startSeconds":0.0,"modeX":"T2VA"}}"#,
        );
        let refusal = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("three foreign keys; the door refuses the whole block"),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        let hint = refusal["hint"].as_str().expect("hint");
        let positions: Vec<usize> = ["'h3.modeX'", "'h3.startSeconds'", "'h3.zzzAlien'"]
            .iter()
            .map(|name| {
                hint.find(name)
                    .unwrap_or_else(|| panic!("names every offender by name: {refusal}"))
            })
            .collect();
        assert!(
            positions.windows(2).all(|w| w[0] < w[1]),
            "offenders are named sorted by key name: {hint}"
        );
    }

    #[test]
    fn a_closed_h3_block_rides_the_green_ref2va_grammar_unchanged() {
        // Regression for the exact live-green request shape: audioVae +
        // shiftVideo + shiftAudio, no mode (the door writes REF2VA), mode
        // ref2va. Every member of the closed set stays accepted by the wall.
        let plan = ref2va("minimax-h3", r#"{"images":["deas-inputs/a.png"]}"#)
            .expect("the green grammar stays green behind the wall");
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["h3"]["mode"], "REF2VA");
        assert_eq!(intent["h3"]["audioVae"], "h3_audio_vae.safetensors");
        assert_eq!(intent["h3"]["shiftVideo"], 1.0);
        assert_eq!(intent["h3"]["shiftAudio"], 1.0);
    }

    #[test]
    fn the_media_and_references_built_by_door_refusals_still_fire_after_the_wall() {
        // Order pin: the unknown-keys wall runs FIRST, but the closed-set
        // members `media` and `references` can never trip it — their shipped
        // built-by-door refusals ride through with their exact strings.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"h3":{"audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0,"media":[]}}"#,
        );
        let refusal = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("h3.media is built by the door"),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(
            hint_names(
                &refusal,
                "'h3.media' is built by the door from the reference arrays (images/videos/audio, pictureN/videoN/audioN); do not send it"
            ),
            "{refusal}"
        );
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"h3":{"mode":"T2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0,"references":[]}}"#,
        );
        let refusal = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("h3.references is built by the door"),
        );
        assert_eq!(refusal["reason"], "bodyInvalid", "{refusal}");
        assert!(
            hint_names(
                &refusal,
                "'h3.references' is built by the door from the reference arrays (images/videos/audio, pictureN/videoN/audioN); do not send it"
            ),
            "{refusal}"
        );
    }

    #[test]
    fn video_steps_gate_names_the_family_step_choices() {
        // HyperFlow samples 4/6/8 only (model_families video_recipe seam).
        let dials = Dials {
            steps: Some(7),
            ..Dials::default()
        };
        let mut request = h3_slots("hyperflow");
        extend(&mut request, r#"{"images":["deas-inputs/a.png"]}"#);
        let body = body(
            fill(
                "minimax-h3-hyperflow",
                "ref2va",
                Some(&dials),
                &sheet("{}"),
                Some(&request),
            )
            .expect_err("7 is not a distilled choice"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "4/6/8"));
    }

    #[test]
    fn sampler_grammar_and_empty_choice_refuse() {
        let dials = Dials {
            sampler: Some("".to_owned()),
            ..Dials::default()
        };
        let mut request = h3_slots("minimax_h3");
        extend(&mut request, r#"{"images":["deas-inputs/a.png"]}"#);
        let body = body(
            fill(
                "minimax-h3",
                "ref2va",
                Some(&dials),
                &sheet("{}"),
                Some(&request),
            )
            .expect_err("an empty sampler is refused"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "sampler"));
    }

    #[test]
    fn frames_floor_follows_the_builtin_video_block_and_the_grid_law() {
        // minimax-h3: fps 24, seconds 5 -> 120 frames, H3 grid 17k+5 rounds up to 124.
        let plan = ref2va("minimax-h3", r#"{"images":["deas-inputs/a.png"]}"#).expect("fills");
        assert_eq!(dial_value(&plan.fields, "frameRate"), Some(json!(24.0)));
        assert_eq!(dial_value(&plan.fields, "frames"), Some(json!(124)));
    }

    #[test]
    fn a_grid_illegal_frames_number_refuses_naming_the_law() {
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"frames":120}"#,
        );
        let body = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("120 is not 17k+5"),
        );
        assert!(hint_names(&body, "17k+5"));
    }

    #[test]
    fn a_partial_output_block_refuses_naming_the_stock_combine_law() {
        // LEG M13: the door arm for `output` now calls the stock `valid_output`
        // predicate (jobs_video.rs:209 via validate:1477), which requires EVERY key —
        // a lone {container} is refused here exactly as compile refuses it there.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"output":{"container":"MP4"}}"#,
        );
        let body = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("the block is all-keys-or-absent stock-side"),
        );
        assert!(hint_names(&body, "every required key present"));
        assert!(hint_names(&body, "codec"));
    }

    #[test]
    fn whitelist_discipline_video_intent_stays_inside_the_stock_key_law() {
        // The mirror of the two stock arrays is the law: every key the video arms
        // emit must be a required field, an optional key, or the family block.
        let plan = ref2va(
            "minimax-h3",
            // LEG M14a: the `videoPost` stage here is a LEGAL one — the door arm now
            // calls the stock TVE validator, and an empty block is a stock refusal
            // (jobs_video_tests.rs:980), so it can no longer serve as filler in a
            // whitelist probe.
            r#"{"images":["deas-inputs/a.png"],"videos":["deas-input-v1.mp4"],"audio":["deas-inputs/s.wav"],"videoPost":{"rtx":{"denoise":"High"}},"audioEnhance":{"mode":"clean","profile":"mix"},"output":{"codec":"Auto","container":"MP4","bitDepth":"Auto","quality":20,"audioCodec":"Auto","audioBitrate":"192k","saveFirstFrame":false,"saveLastFrame":false}}"#,
        )
        .expect("ref2va fills");
        let intent = plan.complete_or_refuse().expect("complete");
        let object = intent.as_object().expect("object");
        for key in object.keys() {
            assert!(
                STOCK_VIDEO_FIELDS.contains(&key.as_str())
                    || STOCK_VIDEO_OPTIONAL.contains(&key.as_str())
                    || STOCK_VIDEO_WRAPPER_KEYS.contains(&key.as_str())
                    || key == "h3",
                "'{key}' is outside the stock video whitelist"
            );
        }
        // The ltx/wan arms too, one complete run each, each on a fresh request:
        // another family's recipe block on a request is the cross-family refusal
        // law (its own test), never something an arm may swallow.
        let request = extras(
            r#"{"checkpoint":"ltx/model.safetensors","positivePrompt":"x",
                "diffusion":{"textEncoder":"gemma.safetensors","clipType":"ltxv","vae":"video_vae.safetensors"},
                "ltx":{"textProjection":"proj.safetensors","audioVae":"audio_vae.safetensors","passes":1}}"#,
        );
        let plan = fill("ltx-2", "video", None, &sheet("{}"), Some(&request))
            .expect("ltx video fills")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        for key in intent.as_object().expect("object").keys() {
            assert!(
                STOCK_VIDEO_FIELDS.contains(&key.as_str())
                    || STOCK_VIDEO_OPTIONAL.contains(&key.as_str())
                    || key == "ltx",
                "'{key}' is outside the stock video whitelist (ltx)"
            );
        }
        let wan_request = extras(
            r#"{"checkpoint":"wan/model.safetensors","positivePrompt":"x",
                "diffusion":{"textEncoder":"umt5_xxl.safetensors","clipType":"wan","vae":"wan_2.1_vae.safetensors"},
                "wan":{"lowModel":"wan_low.safetensors","shiftHigh":5.0,"shiftLow":1.0,"refinerStep":2}}"#,
        );
        let plan = fill("wan", "video", None, &sheet("{}"), Some(&wan_request))
            .expect("wan video fills")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        for key in intent.as_object().expect("object").keys() {
            assert!(
                STOCK_VIDEO_FIELDS.contains(&key.as_str())
                    || STOCK_VIDEO_OPTIONAL.contains(&key.as_str())
                    || key == "wan",
                "'{key}' is outside the stock video whitelist (wan)"
            );
        }
        assert_eq!(intent["wan"]["lowModel"], "wan_low.safetensors");
    }

    #[test]
    fn the_wrong_family_block_refuses_naming_the_families_block() {
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"ltx":{"passes":1}}"#,
        );
        let body = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("ltx block on an h3 family"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "'h3'"));
    }

    #[test]
    fn an_unknown_per_mode_key_names_the_accepted_set() {
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"grain":{"amount":2}}"#,
        );
        let body = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("grain is not an intent key"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "grain") && hint_names(&body, "videoPost"));
    }

    #[test]
    fn ref2va_on_a_non_video_family_refuses_naming_the_closed_four() {
        let body = body(
            fill("anima", "ref2va", None, &sheet("{}"), None)
                .expect_err("anima has no video recipe"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(
            &body,
            "ltx-2|wan|minimax-h3|minimax-h3-hyperflow"
        ));
    }

    #[test]
    fn triton_gated_compile_option_answers_the_prereq_cause() {
        // `options` is a ladder dial: it rides the dials block, never beside it.
        // The gate reads the resolved field, so any tier carrying `compile` answers
        // the prereq cause (modeUnsupported), not a shape refusal.
        let mut request = h3_slots("minimax_h3");
        extend(&mut request, r#"{"images":["deas-inputs/a.png"]}"#);
        let dials = Dials {
            options: Some(json!({"compile": "triton"})),
            ..Dials::default()
        };
        let body = body(
            fill(
                "minimax-h3",
                "ref2va",
                Some(&dials),
                &sheet("{}"),
                Some(&request),
            )
            .expect_err("the door cannot prove Triton"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "Triton"));
    }

    #[test]
    fn the_image_arm_answers_the_same_triton_cause_one_home_per_law() {
        // LEG M14a: the gate was the video arm's only. An IMAGE intent carrying
        // `options.compile` passed the door and met the prepare-side allowlist wall
        // (recipe_prerequisites builds allowlist.compile from the graph's
        // TorchCompileModel nodes; jobs.rs:1820 refuses what the owned environment does
        // not admit). Both arms now call `check_triton_gated_compile`.
        for mode in ["t2i", "i2i"] {
            let dials = Dials {
                options: Some(json!({"compile": "inductor"})),
                denoise: if mode == "i2i" { Some(0.6) } else { None },
                ..Dials::default()
            };
            let mut request = Map::new();
            if mode == "i2i" {
                request.insert("inputImage".to_owned(), json!("deas-inputs/a.png"));
            }
            let answer = fill("sdxl", mode, Some(&dials), &sheet("{}"), Some(&request));
            let body = body(answer.expect_err("the door cannot prove Triton on images either"));
            assert_eq!(body["reason"], "modeUnsupported", "{mode}: {body}");
            assert!(hint_names(&body, "Triton"), "{mode}: {body}");
        }
    }

    #[test]
    fn the_modes_table_mirrors_the_closed_vocabulary_one_row_per_word() {
        // The compile-side mirror can never drift from the door-side vocabulary:
        // every MODES word has exactly one MODE_SPECS row, same order.
        assert_eq!(MODE_SPECS.len(), MODES.len());
        for (mode, spec) in MODES.iter().zip(MODE_SPECS.iter()) {
            assert_eq!(&spec.mode, mode, "MODE_SPECS row out of step with MODES");
        }
    }

    #[test]
    fn a_beside_it_options_key_is_still_a_shape_refusal() {
        // The dial law keeps its precedence: an `options` sent beside the dials
        // block is bodyInvalid naming the block, whatever it contains.
        let mut request = h3_slots("minimax_h3");
        extend(
            &mut request,
            r#"{"images":["deas-inputs/a.png"],"options":{"compile":"triton"}}"#,
        );
        let body = body(
            fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
                .expect_err("options is a dial"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "dials block"));
    }

    #[test]
    fn e16_shorthand_fold_lands_the_same_plan_as_the_structured_shape() {
        let mut shorthand = h3_slots("minimax_h3");
        extend(
            &mut shorthand,
            r#"{"picture1":"deas-inputs/a.png","picture2":"deas-inputs/b.png","--lora":"one.safetensors:0.5,two.safetensors:0.7","--refmod":"char.safetensors"}"#,
        );
        crate::agent_api::e16::fold(&mut shorthand).expect("fold lands");
        let dials = Dials {
            steps: Some(20),
            ..Dials::default()
        };
        let plan_a = fill(
            "minimax-h3",
            "ref2va",
            Some(&dials),
            &sheet("{}"),
            Some(&shorthand),
        )
        .expect("shorthand fills")
        .plan();
        let mut plan_b_request = h3_slots("minimax_h3");
        extend(
            &mut plan_b_request,
            r#"{"images":["deas-inputs/a.png","deas-inputs/b.png"],"loras":[{"name":"one.safetensors","strength":0.5},{"name":"two.safetensors","strength":0.7}],"refmods":[{"slot":1,"name":"char.safetensors","strength":1.0}]}"#,
        );
        let plan_b = fill(
            "minimax-h3",
            "ref2va",
            Some(&dials),
            &sheet("{}"),
            Some(&plan_b_request),
        )
        .expect("structured fills")
        .plan();
        assert_eq!(
            plan_a.extras(),
            plan_b.extras(),
            "both shapes land one plan"
        );
    }

    #[test]
    fn the_defaults_ladder_untouched_video_modes_keep_the_tier_order() {
        let filled = sheet(r#"{"combos":{"minimax-h3:ref2va":{"steps":20}}}"#);
        let dials = Dials {
            steps: Some(40),
            ..Dials::default()
        };
        let mut request = h3_slots("minimax_h3");
        extend(&mut request, r#"{"images":["deas-inputs/a.png"]}"#);
        let plan = fill(
            "minimax-h3",
            "ref2va",
            Some(&dials),
            &filled,
            Some(&request),
        )
        .expect("fills")
        .plan();
        assert_eq!(dial_value(&plan.fields, "steps"), Some(json!(40)));
        assert_eq!(dial_source(&plan.fields, "steps"), "request");
        let plan = fill("minimax-h3", "ref2va", None, &filled, Some(&request))
            .expect("combo fills")
            .plan();
        assert_eq!(dial_value(&plan.fields, "steps"), Some(json!(20)));
        assert_eq!(dial_source(&plan.fields, "steps"), "combo");
        // With no request or combo tier, the builtin stock tier wins (30 for H3).
        let plan = fill("minimax-h3", "ref2va", None, &sheet("{}"), Some(&request))
            .expect("stock fills")
            .plan();
        assert_eq!(dial_value(&plan.fields, "steps"), Some(json!(30)));
        assert_eq!(dial_source(&plan.fields, "steps"), "stock");
    }

    #[test]
    fn video_grids_mirror_the_stock_latent_law() {
        // Pinned against the private `jobs_video::grid` table: LTX /32 8k+1,
        // Wan /16 4k+1, H3 /32 17k+5 (the comment above that fn states it).
        assert_eq!(video_grid("ltx-2"), (32, 8, 1));
        assert_eq!(video_grid("wan"), (16, 4, 1));
        assert_eq!(video_grid("minimax-h3"), (32, 17, 5));
        assert_eq!(video_grid("minimax-h3-hyperflow"), (32, 17, 5));
    }

    // ── The music arm (LEG M9e) ────────────────────────────────────────────────────

    /// A YuE2 music request with every resolver slot the queue door would resolve, a
    /// fixed seed so the two mode words compare byte-for-byte, and no music-specific
    /// key: everything else the arm completes from stock homes.
    fn music_slots() -> Map<String, Value> {
        extras(
            r#"{
                "checkpoint": "yue2/yue2-model.safetensors",
                "positivePrompt": "a driving folk reel",
                "outputPrefix": "agent/song",
                "seed": 7
            }"#,
        )
    }

    /// The ACE arm's slots helper (LEG M14b): the four resolver slots a music run
    /// needs, checkpoint named per loader form.
    fn ace_slots(checkpoint: &str) -> Map<String, Value> {
        let mut slots = extras(
            r#"{
                "positivePrompt": "a driving folk reel",
                "outputPrefix": "agent/song",
                "seed": 7
            }"#,
        );
        slots.insert("checkpoint".to_owned(), json!(checkpoint));
        slots
    }

    /// The 3-key ACE split triple, grammar-legal names (the 1.5 loader law).
    const ACE_SPLIT: &str = r#"{"textEncoder":"ace/qwen_0.6b.safetensors","textEncoder2":"ace/qwen_1.7b.safetensors","vae":"ace/ace_1.5_vae.safetensors"}"#;

    /// A legal full `ace{}` block for probe mutation (the stock plugin's twelve keys).
    const ACE_BLOCK: &str = r#""shift":3,"lyricsStrength":1,"bpm":120,"lmCfg":2,"temperature":0.85,"topP":0.9,"topK":30,"minP":0,"timeSignature":"4","language":"en","keyScale":"C major","generateAudioCodes":true"#;

    #[test]
    fn the_music_key_law_is_the_stock_intent_struct_exactly() {
        // Source-lift gate (law): the stock derive is `deny_unknown_fields`, so the arm
        // may emit nothing outside `struct Intent`'s own field list. The derive renames
        // camelCase, so each snake_case field appears in its camel form.
        const SOURCE: &str = include_str!("../jobs_music.rs");
        let start = SOURCE
            .find("struct Intent {")
            .expect("the stock music Intent struct");
        let body = &SOURCE[start..start + SOURCE[start..].find('}').expect("struct end")];
        let camel = |name: &str| {
            let mut out = String::new();
            let mut upper = false;
            for ch in name.chars() {
                if ch == '_' {
                    upper = true;
                    continue;
                }
                out.push(if upper { ch.to_ascii_uppercase() } else { ch });
                upper = false;
            }
            out
        };
        let mut required: Vec<String> = Vec::new();
        let mut optional: Vec<String> = Vec::new();
        for line in body.lines() {
            let Some((name, kind)) = line
                .trim()
                .strip_suffix(',')
                .and_then(|line| line.split_once(':'))
            else {
                continue;
            };
            if kind.trim().starts_with("Option<") {
                optional.push(camel(name.trim()));
            } else {
                required.push(camel(name.trim()));
            }
        }
        assert!(
            required.len() > 10 && !optional.is_empty(),
            "the stock struct parsed: {required:?} | {optional:?}"
        );
        required.sort();
        optional.sort();
        let mut mine: Vec<String> = MUSIC_REQUIRED_FIELDS
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        mine.sort();
        assert_eq!(
            mine, required,
            "MUSIC_REQUIRED_FIELDS is the stock struct's non-Option half"
        );
        let mut passthrough: Vec<String> = MUSIC_PASSTHROUGH_KEYS
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        passthrough.sort();
        assert_eq!(
            passthrough, optional,
            "the arm's optional keys are exactly the stock struct's Option half"
        );
    }

    #[test]
    fn a_bare_yue2_music_fill_lands_the_stock_seeds() {
        let plan = fill("yue2", "music", None, &sheet("{}"), Some(&music_slots()))
            .expect("music fills on the t2m pipeline word")
            .plan();
        let intent = plan
            .complete_or_refuse()
            .expect("the arm completes every key it owns");
        assert_eq!(intent["recipeId"], MUSIC_RECIPE_ID);
        assert_eq!(intent["version"], 1);
        assert_eq!(
            intent["mode"], "t2m",
            "the stock recipe word, not the door's word"
        );
        assert_eq!(intent["planning"], "off");
        assert_eq!(
            intent["style"], "a driving folk reel",
            "the prompt slot is the music recipe's conditioning text"
        );
        assert_eq!(
            intent["lyrics"], "",
            "no lyrics is the instrumental posture stock accepts"
        );
        assert_eq!(intent["maxDuration"], MUSIC_DURATION_FLOOR);
        assert_eq!(
            intent["steps"], 32,
            "the YuE2 defaults block is the ladder's stock tier"
        );
        assert_eq!(intent["generation"]["temperature"], 1.0);
        // M11b: this pin read `100.0` and thereby PINNED the floor-emission defect —
        // the stock `generation.topK` is a u64 and compile refused the float. The
        // emission integralizes it; the pin now proves the integer type.
        assert_eq!(intent["generation"]["topK"], json!(100));
        // The strict deny law, asserted over the emitted set rather than asserted about it.
        let mut allowed: Vec<&str> = MUSIC_REQUIRED_FIELDS.to_vec();
        allowed.extend_from_slice(&MUSIC_PASSTHROUGH_KEYS);
        for key in intent.as_object().expect("a flat intent").keys() {
            assert!(
                allowed.contains(&key.as_str()),
                "{key} is not a stock music field: {intent}"
            );
        }
    }

    #[test]
    fn the_t2m_word_and_the_generic_music_word_land_one_intent() {
        let music = fill("yue2", "music", None, &sheet("{}"), Some(&music_slots()))
            .expect("music fills")
            .plan();
        let concrete = fill("yue2", "t2m", None, &sheet("{}"), Some(&music_slots()))
            .expect("t2m fills")
            .plan();
        assert_eq!(
            music.complete_or_refuse().expect("complete"),
            concrete.complete_or_refuse().expect("complete"),
            "two door words, one recipe"
        );
    }

    #[test]
    fn separate_yue2_files_ride_the_intent_and_compile() {
        let mut request = music_slots();
        request.insert(
            "diffusion".to_owned(),
            json!({"textEncoder":"te.safetensors","vae":"v.safetensors"}),
        );
        let intent = fill("yue2", "music", None, &sheet("{}"), Some(&request))
            .expect("fills")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        let graph = crate::jobs::compile(&intent).expect("stock compile");
        assert_eq!(graph["1"]["class_type"], "UNETLoader");
        assert_eq!(graph["T"]["inputs"]["clip_name"], "te.safetensors");
        // The image recipe's block is not this struct: the CLIP type is the compiler's.
        request.insert(
            "diffusion".to_owned(),
            json!({"textEncoder":"te.safetensors","clipType":"yue2","vae":"v.safetensors"}),
        );
        assert!(fill("yue2", "music", None, &sheet("{}"), Some(&request)).is_err());
    }

    #[test]
    fn audio_format_rides_the_music_intent_on_every_arm() {
        // YuE2 arm: the block rides the extras lane into the flat intent verbatim.
        let mut request = music_slots();
        extend(
            &mut request,
            r#"{"audioFormat":{"format":"mp3","quality":"320k"}}"#,
        );
        let intent = fill("yue2", "music", None, &sheet("{}"), Some(&request))
            .expect("music fills")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(intent["audioFormat"]["format"], "mp3");
        assert_eq!(intent["audioFormat"]["quality"], "320k");
        // ACE arm: the same block rides its extras lane.
        let mut request = ace_slots("ace/ace.safetensors");
        extend(
            &mut request,
            r#"{"audioFormat":{"format":"opus","quality":"192k"}}"#,
        );
        let intent = fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&request))
            .expect("ace music fills")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(intent["audioFormat"]["format"], "opus");
        assert_eq!(intent["audioFormat"]["quality"], "192k");
        // Flash arm: same again.
        let mut request = music_slots();
        extend(&mut request, r#"{"audioFormat":{"format":"mp3"}}"#);
        let intent = fill(
            "ace-music-flash",
            "music",
            None,
            &sheet("{}"),
            Some(&request),
        )
        .expect("flash music fills")
        .plan()
        .complete_or_refuse()
        .expect("complete");
        assert_eq!(intent["audioFormat"]["format"], "mp3");
        assert!(intent["audioFormat"].get("quality").is_none());
        // A malformed block is refused at the door, naming the key.
        let mut request = music_slots();
        extend(&mut request, r#"{"audioFormat":{"format":"wav"}}"#);
        let answer = body(
            fill("yue2", "music", None, &sheet("{}"), Some(&request))
                .expect_err("wav is not a saver format"),
        );
        assert_eq!(answer["reason"], "bodyInvalid");
        assert!(
            hint_names(&answer, "audioFormat"),
            "the refusal names the key: {answer}"
        );
    }

    #[test]
    fn a_lora_on_a_music_mode_refuses_naming_the_family_has_no_loras() {
        let mut request = music_slots();
        extend(&mut request, r#"{"--lora":"one.safetensors:0.5"}"#);
        crate::agent_api::e16::fold(&mut request).expect("the shorthand folds into a loras bag");
        let refused = fill("yue2", "music", None, &sheet("{}"), Some(&request))
            .expect_err("a music recipe has no loras field to fold into");
        let body = body(refused);
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "no loras field"), "{body}");
    }

    #[test]
    fn two_audio_references_refuse_naming_the_cap_of_one() {
        let mut request = music_slots();
        extend(
            &mut request,
            r#"{"audio":["deas-inputs/one.flac","deas-inputs/two.flac"]}"#,
        );
        let refused = fill("yue2", "music", None, &sheet("{}"), Some(&request))
            .expect_err("the stock sourceAudio field is one file");
        let body = body(refused);
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "at most 1 audio reference"), "{body}");
    }

    #[test]
    fn an_image_or_video_reference_refuses_naming_the_missing_lanes() {
        let mut request = music_slots();
        extend(&mut request, r#"{"images":["deas-inputs/frame.png"]}"#);
        let body = body(
            fill("yue2", "music", None, &sheet("{}"), Some(&request))
                .expect_err("the music recipe has no image lane"),
        );
        assert_eq!(body["reason"], "modeUnsupported");
        assert!(hint_names(&body, "no image or video lane"), "{body}");
    }

    #[test]
    fn an_audio_reference_lands_the_cover_row_and_demands_its_encoder() {
        let mut request = music_slots();
        extend(
            &mut request,
            r#"{"audio":["deas-inputs/cover-source.flac"],"audioEncoder":"beats_rapper_encoder.pt"}"#,
        );
        let plan = fill("yue2", "music", None, &sheet("{}"), Some(&request))
            .expect("a cover fills")
            .plan();
        let intent = plan.complete_or_refuse().expect("complete");
        assert_eq!(intent["mode"], "cover");
        assert_eq!(intent["planning"], "melody", "the cover row's own law");
        assert_eq!(intent["sourceAudio"], "deas-inputs/cover-source.flac");
        assert_eq!(intent["audioEncoder"], "beats_rapper_encoder.pt");

        let mut bare = music_slots();
        extend(&mut bare, r#"{"audio":["deas-inputs/cover-source.flac"]}"#);
        let body = body(
            fill("yue2", "music", None, &sheet("{}"), Some(&bare))
                .expect_err("a cover needs the encoder that transcribes it"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "audioEncoder"), "{body}");
    }

    #[test]
    fn the_planning_combination_law_refuses_both_stock_mismatches() {
        let mut bare_plan = music_slots();
        extend(&mut bare_plan, r#"{"planning":"full"}"#);
        let answer = body(
            fill("yue2", "music", None, &sheet("{}"), Some(&bare_plan))
                .expect_err("planning full demands an abc block"),
        );
        assert!(hint_names(&answer, "abc"), "{answer}");

        let mut mismatched = music_slots();
        extend(
            &mut mismatched,
            r#"{"planning":"off","abc":{"maxTokens":8192,"temperature":0.7,"topP":0.9,"topK":30,"repetitionPenalty":1.005,"penaltyWindow":100}}"#,
        );
        let answer = body(
            fill("yue2", "music", None, &sheet("{}"), Some(&mismatched))
                .expect_err("planning off runs no ABC pass"),
        );
        assert!(hint_names(&answer, "planning off"), "{answer}");

        let mut planned = music_slots();
        extend(
            &mut planned,
            r#"{"planning":"full","abc":{"maxTokens":8192,"temperature":0.7,"topP":0.9,"topK":30,"repetitionPenalty":1.005,"penaltyWindow":100}}"#,
        );
        let intent = fill("yue2", "music", None, &sheet("{}"), Some(&planned))
            .expect("a planned t2m fills")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(intent["planning"], "full");
        assert_eq!(intent["abc"]["maxTokens"], 8192, "the block lands verbatim");
    }

    #[test]
    fn the_ace_step_music_families_run_the_open_leg_on_stock_workbench_seeds() {
        // LEG M14b OPENED this leg. The M9e-era refusal pin
        // (`the_ace_step_music_families_meet_the_stock_ace_arm_gate`, fill_plane's
        // 4369-era test) is retired: the door now mirrors stock
        // `jobs_music::compile`'s dispatch completely. A bare ACE fill lands the
        // stock Workbench's OWN seeds: the profile row is the ladder's stock tier
        // (the ACE sheet rows carry no `defaults` block), defaultAceSettings with
        // the profile shift rides the floor, and the 120 s duration seed lands
        // snapped to the family latent grid (`normalizeAceDuration`, not an
        // invented number).
        let one = fill(
            "ace-step-1-0",
            "music",
            None,
            &sheet("{}"),
            Some(&ace_slots("ace/ace.safetensors")),
        )
        .expect("the ACE arm is live")
        .plan()
        .complete_or_refuse()
        .expect("the arm completes every key it owns");
        assert_eq!(one["recipeId"], MUSIC_RECIPE_ID);
        assert_eq!(one["mode"], "t2m", "the stock gate's only mode word");
        assert_eq!(
            one["planning"], "off",
            "the stock gate's only planning word"
        );
        assert_eq!(
            one["steps"], 50,
            "the 1.0 profile row is the ladder's stock tier"
        );
        assert_eq!(one["cfg"], 5.0);
        assert_eq!(one["sampler"], "euler");
        assert_eq!(one["scheduler"], "simple");
        assert_eq!(
            one["ace"]["shift"], 5.0,
            "the profile shift overrides the Workbench seed"
        );
        assert_eq!(
            one["ace"]["bpm"],
            json!(120),
            "integer members emit integral"
        );
        assert_eq!(one["ace"]["topK"], json!(0));
        assert_eq!(one["ace"]["language"], "en");
        assert_eq!(one["ace"]["keyScale"], "C major");
        assert_eq!(one["ace"]["generateAudioCodes"], json!(true));
        assert_eq!(
            one["lyrics"], "",
            "instrumental posture, as stock accepts it"
        );
        let duration = one["maxDuration"]
            .as_f64()
            .expect("the seed duration landed");
        assert_eq!(
            (duration * 44100.0 / 4096.0).round(),
            1292.0,
            "120.0 s is OFF the 1.0 grid; the floor is the stock UI's snap (1292 frames), not 120.0"
        );
        assert!(
            (duration * 44100.0 / 512.0 / 8.0).floor() == (duration * 44100.0 / 4096.0).round(),
            "the 1.0 truncation law must hold for our own floor, or compile refuses us"
        );
        let mut turbo_request = ace_slots("ace/ace-step-1.5-turbo.safetensors");
        extend(
            &mut turbo_request,
            &format!(r#"{{"diffusion":{ACE_SPLIT}}}"#),
        );
        let turbo = fill(
            "ace-step-1-5-turbo",
            "t2m",
            None,
            &sheet("{}"),
            Some(&turbo_request),
        )
        .expect("the 1.5 split form fills")
        .plan()
        .complete_or_refuse()
        .expect("with its triple the arm completes");
        assert_eq!(turbo["steps"], 8, "the turbo row's own profile seed");
        assert_eq!(turbo["cfg"], 1.0);
        assert_eq!(turbo["ace"]["shift"], 3.0);
        assert_eq!(
            turbo["maxDuration"], 120.0,
            "the 1.5 grid (1920 of 48000 = 0.04 s frames) answers 120.0 exactly"
        );
        assert_eq!(
            turbo["diffusion"]["textEncoder2"], "ace/qwen_1.7b.safetensors",
            "the ACE struct's one optional key lands from the resolver slot"
        );
        // The strict ACE deny law, asserted over the emitted sets.
        for key in one.as_object().expect("a flat intent").keys() {
            assert!(
                MUSIC_ACE_REQUIRED_FIELDS.contains(&key.as_str()),
                "{key} is not a stock ACE music field: {one}"
            );
        }
        for key in turbo.as_object().expect("a flat intent").keys() {
            assert!(
                MUSIC_ACE_REQUIRED_FIELDS.contains(&key.as_str()) || key == "diffusion",
                "{key} is outside the ACE struct: {turbo}"
            );
        }
    }

    #[test]
    fn the_ace_music_flash_family_runs_the_open_leg_on_stock_workbench_seeds() {
        // M-03 OPENED this leg: the door mirrors stock `jobs_music::compile`'s
        // dispatch completely, and since the official-core landing that dispatch
        // carries the flash arm too. A bare flash fill lands the Studio's OWN seeds
        // (defaultAceMusicFlash: duration 60 on the 0.04 s grid, ABC on — the
        // official template's default route), the prompt slot as the style, the
        // instrumental lyrics posture and the stock t2m mode word; the flat intent
        // compiles through the stock flash arm untouched.
        let request = extras(
            r#"{"positivePrompt":"English, indie pop","outputPrefix":"agent/m13","seed":42,"checkpoint":"ace-music-flash/model.safetensors"}"#,
        );
        let one = fill(
            "ace-music-flash",
            "music",
            None,
            &sheet("{}"),
            Some(&request),
        )
        .expect("the flash arm is live")
        .plan()
        .complete_or_refuse()
        .expect("the arm completes every key it owns");
        assert_eq!(one["recipeId"], MUSIC_RECIPE_ID);
        assert_eq!(one["mode"], "t2m", "the stock gate's only mode word");
        assert!(
            one.get("planning").is_none(),
            "the flash Intent counts no planning word"
        );
        assert_eq!(
            one["style"], "English, indie pop",
            "the prompt slot is the conditioning text"
        );
        assert_eq!(
            one["lyrics"], "",
            "instrumental posture, as stock accepts it"
        );
        assert_eq!(
            one["abc"],
            json!(true),
            "the official template's default route"
        );
        assert_eq!(one["checkpoint"], "ace-music-flash/model.safetensors");
        assert_eq!(one["outputPrefix"], "agent/m13");
        assert_eq!(one["seed"], json!(42));
        let duration = one["maxDuration"]
            .as_f64()
            .expect("the seed duration landed");
        assert_eq!(duration, 60.0, "the Workbench seed (defaultAceMusicFlash)");
        assert!(
            (duration / 0.04).round() == duration / 0.04,
            "the seed sits on the family's 0.04 s grid, or compile refuses us"
        );
        let graph =
            crate::jobs::compile(&one).expect("the stock flash arm accepts the door's fill");
        assert_eq!(
            graph["M"]["class_type"].as_str().expect("the encoder node"),
            "TextEncodeAceMusicFlash"
        );
        assert_eq!(
            graph
                .get("A")
                .expect("ABC on by default wires the score node")["class_type"]
                .as_str()
                .expect("the ABC node"),
            "AceMusicFlashGenerateABC"
        );
        assert_eq!(
            graph["A"]["inputs"]["max_abc_tokens"],
            json!(8192),
            "the required widget rides explicitly"
        );
        assert_eq!(graph["7"]["inputs"]["format"], "flac");
    }

    #[test]
    fn the_flash_request_keys_ride_over_the_floors_and_the_other_arms_keys_refuse() {
        // The override positive: style/lyrics/maxDuration/abc from the request win
        // over the stock homes, and ABC off drops the score node.
        let mut request = extras(
            r#"{"outputPrefix":"agent/m13","seed":42,"checkpoint":"ace-music-flash/model.safetensors"}"#,
        );
        extend(
            &mut request,
            r#"{"style":"96 BPM indie pop","lyrics":"[Verse]\ntest line","maxDuration":30.04,"abc":false}"#,
        );
        let one = fill("ace-music-flash", "t2m", None, &sheet("{}"), Some(&request))
            .expect("the flash arm is live")
            .plan()
            .complete_or_refuse()
            .expect("the arm completes every key it owns");
        assert_eq!(one["style"], "96 BPM indie pop");
        assert_eq!(one["lyrics"], "[Verse]\ntest line");
        assert_eq!(one["maxDuration"], json!(30.04));
        assert_eq!(one["abc"], json!(false), "the request toggle wins");
        let graph = crate::jobs::compile(&one).expect("the stock flash arm accepts the fill");
        assert!(
            graph.get("A").is_none(),
            "ABC off runs without the score node"
        );

        // The negatives, each by the stock cause the door mirrors.
        let refuse = |extra: &str, reason: &str, names: &str| {
            let mut bad = extras(
                r#"{"positivePrompt":"x","outputPrefix":"agent/m13","seed":42,"checkpoint":"ace-music-flash/model.safetensors"}"#,
            );
            extend(&mut bad, extra);
            let answer = body(
                fill("ace-music-flash", "music", None, &sheet("{}"), Some(&bad))
                    .expect_err("the door refuses by the stock cause before compile can"),
            );
            assert_eq!(answer["reason"], reason, "{extra}");
            assert!(
                hint_names(&answer, names),
                "'{extra}' must name '{names}': {answer}"
            );
        };
        refuse(
            r#"{"diffusion":{"textEncoder":"a.safetensors","textEncoder2":"b.safetensors","vae":"c.safetensors"}}"#,
            "bodyInvalid",
            "all-in-one",
        );
        refuse(
            r#"{"generation":{"temperature":0.9}}"#,
            "bodyInvalid",
            "generation",
        );
        refuse(r#"{"planning":"off"}"#, "bodyInvalid", "planning");
        refuse(r#"{"abc":"yes"}"#, "bodyInvalid", "boolean");
        refuse(
            &format!(r#"{{"style":"{}"}}"#, "x".repeat(MUSIC_FLASH_PROMPT_CHARS)),
            "bodyInvalid",
            "4096",
        );
        refuse(r#"{"maxDuration":30.05}"#, "bodyInvalid", "0.04");
        // The blank-style refusal: no prompt slot and no style key at all.
        let blank = extras(
            r#"{"outputPrefix":"agent/m13","seed":42,"checkpoint":"ace-music-flash/model.safetensors"}"#,
        );
        let answer = body(
            fill("ace-music-flash", "music", None, &sheet("{}"), Some(&blank))
                .expect_err("the stock gate refuses an empty style"),
        );
        assert_eq!(answer["reason"], "bodyInvalid");
        assert!(hint_names(&answer, "blank"), "{answer}");
        // The no-loras law stands for the flash arm too.
        let mut lora_request = extras(
            r#"{"positivePrompt":"x","outputPrefix":"agent/m13","seed":42,"checkpoint":"ace-music-flash/model.safetensors"}"#,
        );
        extend(&mut lora_request, r#"{"--lora":"one.safetensors:0.5"}"#);
        crate::agent_api::e16::fold(&mut lora_request)
            .expect("the shorthand folds into a loras bag");
        let answer = body(
            fill(
                "ace-music-flash",
                "music",
                None,
                &sheet("{}"),
                Some(&lora_request),
            )
            .expect_err("the flash Intent has no loras field to fold into"),
        );
        assert_eq!(answer["reason"], "modeUnsupported");
        assert!(hint_names(&answer, "no loras field"), "{answer}");
    }

    #[test]
    fn the_flash_music_key_law_is_the_stock_flash_intent_struct_exactly() {
        // Source-lift gate (law): the ACE twin's gate, run against the stock flash
        // struct. The flash Intent has NO Option half at all (no diffusion slot, no
        // loras field — the door refuses both by cause), so the whole struct is the
        // required list.
        const SOURCE: &str = include_str!("../jobs_music_flash.rs");
        let start = SOURCE
            .find("struct Intent {")
            .expect("the stock flash music Intent struct");
        let body_src = &SOURCE[start..start + SOURCE[start..].find('}').expect("struct end")];
        let camel = |name: &str| {
            let mut out = String::new();
            let mut upper = false;
            for ch in name.chars() {
                if ch == '_' {
                    upper = true;
                    continue;
                }
                out.push(if upper { ch.to_ascii_uppercase() } else { ch });
                upper = false;
            }
            out
        };
        let mut required: Vec<String> = Vec::new();
        let mut optional: Vec<String> = Vec::new();
        for line in body_src.lines() {
            let Some((name, kind)) = line
                .trim()
                .strip_suffix(',')
                .and_then(|line| line.split_once(':'))
            else {
                continue;
            };
            if kind.trim().starts_with("Option<") {
                optional.push(camel(name.trim()));
            } else {
                required.push(camel(name.trim()));
            }
        }
        assert!(
            required.len() == 11 && optional == ["audioFormat".to_owned()],
            "the stock flash struct parsed: {required:?} | {optional:?}"
        );
        required.sort();
        let mut mine: Vec<String> = MUSIC_FLASH_REQUIRED_FIELDS
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        mine.sort();
        assert_eq!(
            mine, required,
            "MUSIC_FLASH_REQUIRED_FIELDS is the stock flash struct's field list"
        );
    }

    #[test]
    fn the_ace_music_key_law_is_the_stock_ace_intent_struct_exactly() {
        // Source-lift gate (law): the YuE2 twin's gate, run against the stock ACE
        // struct. Required half vs `MUSIC_ACE_REQUIRED_FIELDS`; the struct's whole
        // Option half is `diffusion` (a resolver-slot key, never a passthrough),
        // `loras` (Studio/Movie Maker only; this door still refuses it, see the
        // no-loras test) and `audioFormat` (shared by all three arms, rides the
        // extras lane), and no YuE2 optional key can ride the ACE arm.
        const SOURCE: &str = include_str!("../jobs_music_ace.rs");
        let start = SOURCE
            .find("struct Intent {")
            .expect("the stock ACE music Intent struct");
        let body_src = &SOURCE[start..start + SOURCE[start..].find('}').expect("struct end")];
        let camel = |name: &str| {
            let mut out = String::new();
            let mut upper = false;
            for ch in name.chars() {
                if ch == '_' {
                    upper = true;
                    continue;
                }
                out.push(if upper { ch.to_ascii_uppercase() } else { ch });
                upper = false;
            }
            out
        };
        let mut required: Vec<String> = Vec::new();
        let mut optional: Vec<String> = Vec::new();
        for line in body_src.lines() {
            let Some((name, kind)) = line
                .trim()
                .strip_suffix(',')
                .and_then(|line| line.split_once(':'))
            else {
                continue;
            };
            if kind.trim().starts_with("Option<") {
                optional.push(camel(name.trim()));
            } else {
                required.push(camel(name.trim()));
            }
        }
        assert!(
            required.len() > 10
                && optional
                    == [
                        "diffusion".to_owned(),
                        "loras".to_owned(),
                        "audioFormat".to_owned()
                    ],
            "the stock ACE struct parsed: {required:?} | {optional:?}"
        );
        required.sort();
        let mut mine: Vec<String> = MUSIC_ACE_REQUIRED_FIELDS
            .iter()
            .map(|key| (*key).to_owned())
            .collect();
        mine.sort();
        assert_eq!(
            mine, required,
            "MUSIC_ACE_REQUIRED_FIELDS is the stock ACE struct's non-Option half"
        );
    }

    #[test]
    fn the_yue2_only_music_keys_refuse_an_ace_family_naming_each() {
        // The wrong-body negative: a YuE2-shaped body on an ACE family. The stock
        // derive is `deny_unknown_fields` — the door refuses each key by the cause,
        // naming the key AND the arm it belongs to (the compile-side twin is pinned
        // in `intent_truth` against the raw stock arm).
        for key in ["generation", "abc", "sourceAudio", "audioEncoder"] {
            let mut request = ace_slots("ace/ace.safetensors");
            extend(&mut request, &format!(r#"{{"{key}":{{}}}}"#));
            let answer = body(
                fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&request))
                    .expect_err("the ACE struct counts no YuE2 key"),
            );
            assert_eq!(answer["reason"], "bodyInvalid", "{key}");
            assert!(
                hint_names(&answer, key),
                "the refusal must name '{key}': {answer}"
            );
            assert!(
                hint_names(&answer, "YuE2"),
                "and the arm it belongs to: {answer}"
            );
        }
        let mut request = ace_slots("ace/ace.safetensors");
        extend(&mut request, r#"{"options":{"compile":"triton"}}"#);
        let answer = body(
            fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&request))
                .expect_err("options is not an ACE music key"),
        );
        assert_eq!(answer["reason"], "bodyInvalid");
        assert!(hint_names(&answer, "options"), "{answer}");
    }

    // OWNER RULING 2026-12-15 (B-11): the ACE music door opened under the video arm's
    // shape law. The law test that pinned the old refusal becomes the admit +
    // shape-refusal pair the ruling asks for; M9e's no-loras law still stands for
    // the YuE2 arm above, whose stock intent counts no loras field.
    #[test]
    fn an_ace_music_mode_admits_a_loras_bag_under_the_video_shape_law() {
        // The shorthand path: --lora folds into the bag, the door admits it verbatim.
        let mut request = ace_slots("ace/ace.safetensors");
        extend(&mut request, r#"{"--lora":"one.safetensors:0.5"}"#);
        crate::agent_api::e16::fold(&mut request).expect("the shorthand folds into a loras bag");
        let intent = fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&request))
            .expect("the owner's ruling opened the door")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(
            intent["loras"],
            json!([{"name": "one.safetensors", "strength": 0.5}]),
            "the folded bag rides the intent verbatim: {intent}"
        );
        // The structured path: a direct bag rides the same door and the same law.
        let mut direct = ace_slots("ace/ace.safetensors");
        extend(
            &mut direct,
            r#"{"loras":[{"name":"two.safetensors","strength":1.0}]}"#,
        );
        let intent = fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&direct))
            .expect("a well-formed structured bag is legal")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(
            intent["loras"],
            json!([{"name": "two.safetensors", "strength": 1.0}]),
            "{intent}"
        );
    }

    #[test]
    fn an_ace_music_mode_refuses_malformed_loras_naming_the_stock_causes() {
        // The shared wall's shape refusals ride verbatim; the ACE struct's own facts
        // (no target slot, no empty bag) are named at the door on top of it.
        let refuse = |extra: &str, names: &str| {
            let mut request = ace_slots("ace/ace.safetensors");
            extend(&mut request, extra);
            let answer = body(
                fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&request))
                    .expect_err("the door refuses by the stock cause"),
            );
            assert_eq!(answer["reason"], "bodyInvalid", "{extra}");
            assert!(
                hint_names(&answer, names),
                "'{extra}' must name '{names}': {answer}"
            );
        };
        // A pair missing strength: the shared wall's own sentence.
        refuse(r#"{"loras":[{"name":"one.safetensors"}]}"#, "strength");
        // An empty bag: the stock gate counts it invalid.
        refuse(r#"{"loras":[]}"#, "empty bag");
        // The video law tolerates a target slot; the ACE Lora does not count one.
        refuse(
            r#"{"loras":[{"name":"one.safetensors","strength":0.5,"target":"model"}]}"#,
            "target",
        );
    }

    #[test]
    fn the_ace_block_law_refuses_unknown_missing_and_fractional_members() {
        let probe = |extra: &str| -> Map<String, Value> {
            let mut request = ace_slots("ace/ace.safetensors");
            extend(&mut request, extra);
            request
        };
        let refuse = |extra: &str, names: &str| {
            let answer = body(
                fill(
                    "ace-step-1-0",
                    "music",
                    None,
                    &sheet("{}"),
                    Some(&probe(extra)),
                )
                .expect_err("the door refuses by the stock cause before compile can"),
            );
            assert_eq!(answer["reason"], "bodyInvalid", "{extra}");
            assert!(
                hint_names(&answer, names),
                "'{extra}' must name '{names}': {answer}"
            );
        };
        refuse(
            &format!(r#"{{"ace":{{{ACE_BLOCK},"unknown":1}}}}"#),
            "unknown",
        );
        refuse(r#"{"ace":{"shift":3,"bpm":120}}"#, "exactly 12 keys");
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"topK\":30", "\"topK\":30.5")
            ),
            "ace.topK: an integer is required",
        );
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"bpm\":120", "\"bpm\":120.5")
            ),
            "ace.bpm: an integer is required",
        );
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"bpm\":120", "\"bpm\":301")
            ),
            "ace.bpm: 10..300",
        );
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"topK\":30", "\"topK\":101")
            ),
            "ace.topK: 0..100",
        );
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"language\":\"en\"", "\"language\":\"xx\"")
            ),
            "ace.language",
        );
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"timeSignature\":\"4\"", "\"timeSignature\":\"5\"")
            ),
            "ace.timeSignature",
        );
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"generateAudioCodes\":true", "\"generateAudioCodes\":1")
            ),
            "generateAudioCodes",
        );
        refuse(
            &format!(
                r#"{{"ace":{{{}}}}}"#,
                ACE_BLOCK.replace("\"shift\":3", "\"shift\":\"3\"")
            ),
            "ace.shift",
        );
    }

    #[test]
    fn the_ace_integral_members_accept_integral_floats_and_emit_integers() {
        // The stock settings gate admits an INTEGRAL float (`as_f64` plus a
        // zero-fraction test), but the graph feeds the value into INT node inputs.
        // The M11 emission law integralizes at the door; the fraction side of the
        // law is a refusal (block-law test above). Two-wall agreement lives in
        // `intent_truth`: the stock arm accepts 30.0 too — and refuses 30.5.
        let block = ACE_BLOCK
            .replace("\"topK\":30", "\"topK\":30.0")
            .replace("\"bpm\":120", "\"bpm\":120.0");
        let mut request = ace_slots("ace/ace.safetensors");
        extend(&mut request, &format!(r#"{{"ace":{{{block}}}}}"#));
        let intent = fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&request))
            .expect("integral floats are legal stock-side")
            .plan()
            .complete_or_refuse()
            .expect("complete");
        assert_eq!(
            intent["ace"]["topK"],
            json!(30),
            "emitted as a JSON INTEGER"
        );
        assert!(intent["ace"]["topK"].is_i64(), "not 30.0: {intent}");
        assert_eq!(intent["ace"]["bpm"], json!(120));
        assert!(intent["ace"]["bpm"].is_i64(), "not 120.0: {intent}");
    }

    #[test]
    fn the_ace_diffusion_law_refuses_the_image_shape_the_1_0_pairing_and_a_missing_triple() {
        // 1.0 + split triple: the stock pairing law, refused at the door naming it.
        let mut one = ace_slots("ace/ace.safetensors");
        extend(&mut one, &format!(r#"{{"diffusion":{ACE_SPLIT}}}"#));
        let answer = body(
            fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&one))
                .expect_err("ACE-Step 1.0 is all-in-one only"),
        );
        assert_eq!(answer["reason"], "bodyInvalid");
        assert!(hint_names(&answer, "all-in-one checkpoint"), "{answer}");
        // `clipType` is the IMAGE recipe's key; the ACE struct denies it (the
        // DualCLIPLoader's "ace" type is hard-wired compiler-side).
        let mut clipped = ace_slots("ace/ace-step-1.5-turbo.safetensors");
        extend(
            &mut clipped,
            r#"{"diffusion":{"textEncoder":"ace/e1.safetensors","textEncoder2":"ace/e2.safetensors","vae":"ace/vae.safetensors","clipType":"ace"}}"#,
        );
        let answer = body(
            fill(
                "ace-step-1-5-turbo",
                "t2m",
                None,
                &sheet("{}"),
                Some(&clipped),
            )
            .expect_err("no clipType in the ACE split recipe"),
        );
        assert_eq!(answer["reason"], "bodyInvalid");
        assert!(hint_names(&answer, "clipType"), "{answer}");
        // Identical encoders: the stock split law.
        let mut twin = ace_slots("ace/ace-step-1.5-turbo.safetensors");
        extend(
            &mut twin,
            r#"{"diffusion":{"textEncoder":"ace/e1.safetensors","textEncoder2":"ace/e1.safetensors","vae":"ace/vae.safetensors"}}"#,
        );
        let answer = body(
            fill("ace-step-1-5-turbo", "t2m", None, &sheet("{}"), Some(&twin))
                .expect_err("the two encoders must be distinct"),
        );
        assert!(hint_names(&answer, "distinct"), "{answer}");
        // A GGUF component refuses (the stock split law names it).
        let mut gguf_component = ace_slots("ace/ace-step-1.5-turbo.safetensors");
        extend(
            &mut gguf_component,
            r#"{"diffusion":{"textEncoder":"ace/e1.gguf","textEncoder2":"ace/e2.safetensors","vae":"ace/vae.safetensors"}}"#,
        );
        let answer = body(
            fill(
                "ace-step-1-5-turbo",
                "t2m",
                None,
                &sheet("{}"),
                Some(&gguf_component),
            )
            .expect_err("the ACE split law refuses GGUF components"),
        );
        assert!(hint_names(&answer, "non-GGUF"), "{answer}");
        // A 1.5 row WITHOUT the triple stays open naming the slot (the sheet's
        // loader law): one-wall stricter than compile, and the refusal says so —
        // compile would emit an all-in-one graph around a UNET name that the
        // prereq wall then refuses.
        let plan = fill(
            "ace-step-1-5-turbo",
            "t2m",
            None,
            &sheet("{}"),
            Some(&ace_slots("ace/ace-step-1.5-turbo.safetensors")),
        )
        .expect("fill runs")
        .plan();
        let missing = plan
            .complete_or_refuse()
            .expect_err("the split triple is a required slot for a diffusion-loader row");
        assert!(missing.contains(&"diffusion"), "{missing:?}");
    }

    #[test]
    fn an_ace_duration_off_the_family_grid_or_the_stock_range_refuses() {
        for bad in ["120.0", "0.96", "1000.5"] {
            let mut request = ace_slots("ace/ace.safetensors");
            extend(&mut request, &format!(r#"{{"maxDuration":{bad}}}"#));
            let answer = body(
                fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&request))
                    .expect_err("{bad} is not a legal ACE-1.0 duration"),
            );
            assert_eq!(answer["reason"], "bodyInvalid", "{bad}");
        }
        // 120.0 IS legal on the 1.5 grid (0.04 s frames) — the law is the FAMILY's
        // latent clock, not a global step.
        let mut request = ace_slots("ace/ace-step-1.5-turbo.safetensors");
        extend(
            &mut request,
            &format!(r#"{{"maxDuration":120.0,"diffusion":{ACE_SPLIT}}}"#),
        );
        fill(
            "ace-step-1-5-turbo",
            "t2m",
            None,
            &sheet("{}"),
            Some(&request),
        )
        .expect("120.0 rides the 1.5 grid")
        .plan();
    }

    #[test]
    fn the_ace_arm_refuses_gguf_bogus_planning_and_any_cover_posture() {
        let answer = body(
            fill(
                "ace-step-1-0",
                "music",
                None,
                &sheet("{}"),
                Some(&ace_slots("ace/ace.gguf")),
            )
            .expect_err("the stock ACE arm refuses GGUF checkpoints"),
        );
        assert!(hint_names(&answer, "GGUF"), "{answer}");
        let mut planned = ace_slots("ace/ace.safetensors");
        extend(&mut planned, r#"{"planning":"full"}"#);
        let answer = body(
            fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&planned))
                .expect_err("stock accepts planning off only"),
        );
        assert!(hint_names(&answer, "planning off"), "{answer}");
        let mut cover = ace_slots("ace/ace.safetensors");
        extend(&mut cover, r#"{"audio":["deas-inputs/song.flac"]}"#);
        let answer = body(
            fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&cover))
                .expect_err("the ACE arm runs no cover row"),
        );
        assert_eq!(answer["reason"], "modeUnsupported");
        assert!(hint_names(&answer, "no cover row"), "{answer}");
        // LEG M15 truth: `audioEnhance` IS a door key on the video arm (the
        // stock `audio_post::settings` law at the wall, the stage rides the
        // plan stock-side). The music arms keep their own strict extras law
        // and refuse it naming the closed set: stock is legal for
        // music-generation (jobs_audio_post.rs:18-23) but opening the music
        // extras set is a music-leg ruling — one-wall stricter, stated.
        let mut stray = ace_slots("ace/ace.safetensors");
        extend(&mut stray, r#"{"audioEnhance":{"mode":"clean"}}"#);
        let answer = body(
            fill("ace-step-1-0", "music", None, &sheet("{}"), Some(&stray))
                .expect_err("the wrapper is not a door key"),
        );
        assert!(hint_names(&answer, "audioEnhance"), "{answer}");
    }

    #[test]
    fn a_music_duration_off_the_grid_or_over_the_ceiling_refuses() {
        for bad in ["120.01", "900.5"] {
            let mut request = music_slots();
            extend(&mut request, &format!(r#"{{"maxDuration":{bad}}}"#));
            let answer = body(
                fill("yue2", "music", None, &sheet("{}"), Some(&request))
                    .expect_err("{bad} is not a legal music duration"),
            );
            assert_eq!(answer["reason"], "bodyInvalid", "{bad}");
        }
    }

    #[test]
    fn the_generation_block_must_stay_inside_the_stock_bounds() {
        let mut request = music_slots();
        extend(
            &mut request,
            r#"{"generation":{"temperature":9,"topP":0.95,"topK":100,"repetitionPenalty":1.2,"cfgScale":1}}"#,
        );
        let body = body(
            fill("yue2", "music", None, &sheet("{}"), Some(&request))
                .expect_err("temperature 9 is outside the stock range"),
        );
        assert_eq!(body["reason"], "bodyInvalid");
        assert!(hint_names(&body, "generation.temperature"), "{body}");
    }

    #[test]
    fn runnable_modes_serves_both_music_words_for_yue2_and_every_ace_step_family() {
        // LEG M14b opened the ACE leg: the `..._for_yue2_only` surface pin (the
        // transport.rs:2307 era) is retired. Every t2m-declaring family with a
        // compile arm — the YuE2 row or a `music`-profile row — answers both music
        // words; a family with no music pipeline still never sees them.
        for family in [
            "yue2",
            "ace-step-1-0",
            "ace-step-1-5-turbo",
            "ace-step-1-5-xl-base",
        ] {
            let modes = runnable_modes(family);
            assert!(
                modes.contains(&"music") && modes.contains(&"t2m"),
                "{family}: {modes:?}"
            );
        }
        let anima = runnable_modes("anima");
        assert!(
            !anima.contains(&"music") && !anima.contains(&"t2m"),
            "no music words without the pipeline: {anima:?}"
        );
    }

    #[test]
    fn the_music_seeds_the_arm_invents_nothing_are_inside_the_stock_bounds() {
        // Every completed value is a mirror of a stock home; the law test pins that the
        // mirrors at least satisfy the stock ranges they claim to sit inside.
        for &(key, min, max) in &MUSIC_GENERATION_BOUNDS {
            let seeded = MUSIC_GENERATION_DEFAULTS
                .iter()
                .find(|(name, _)| *name == key)
                .unwrap_or_else(|| panic!("{key} has no stock seed"))
                .1;
            assert!(
                (min..=max).contains(&seeded),
                "generation.{key} seed {seeded} is outside {min}..{max}"
            );
        }
        let scaled = MUSIC_DURATION_FLOOR / MUSIC_DURATION_STEP;
        assert!(
            (scaled - scaled.round()).abs() < 1e-7,
            "the seeded duration rides the node's latent grid"
        );
        const {
            assert!(
                MUSIC_DURATION_STEP <= MUSIC_DURATION_FLOOR
                    && MUSIC_DURATION_FLOOR <= MUSIC_DURATION_LIMIT
            );
        }
        assert_eq!(MUSIC_MAX_AUDIO, 1);
    }

    /* ---------- LEG resolution-sanity: the canvas gates at the door ---------- */

    /// The frames-x-pixels budget: the per-frame laws bound each factor, only the
    /// product bounds the decode. One pair straddles the named constant exactly.
    #[test]
    fn the_video_pixel_frame_budget_refuses_a_film_past_the_wall() {
        let dials = Dials {
            width: Some(4096),
            height: Some(4096),
            ..Dials::default()
        };
        let ltx = extras(
            r#"{"checkpoint":"ltx/model.safetensors","positivePrompt":"x",
                "diffusion":{"textEncoder":"gemma.safetensors","clipType":"ltxv","vae":"video_vae.safetensors"},
                "ltx":{"textProjection":"proj.safetensors","audioVae":"audio_vae.safetensors","passes":1}}"#,
        );
        let over = body(
            fill(
                "ltx-2",
                "video",
                Some(&dials),
                &sheet("{}"),
                Some(&ltx_request(&ltx, 257)),
            )
            .expect_err("4096x4096x257 = 4.3e9+1 pixels-frames"),
        );
        assert_eq!(over["reason"], "bodyInvalid");
        assert!(hint_names(&over, "pixels-frames"));
        assert!(hint_names(&over, "4096x4096 x 257"));
        // One grid step under the wall: 4096x4096x249 = 4,278,190,080 fits.
        fill(
            "ltx-2",
            "video",
            Some(&dials),
            &sheet("{}"),
            Some(&ltx_request(&ltx, 249)),
        )
        .expect("inside the budget fills");
        const {
            assert!(MAX_VIDEO_PIXEL_FRAMES == 4_294_967_296);
        }
    }

    /// The ltx video request of the budget pair: the shared slots/diffusion/`ltx`
    /// block plus the per-case `frames` dial.
    fn ltx_request(ltx: &Map<String, Value>, frames: u64) -> Map<String, Value> {
        let mut request = ltx.clone();
        extend(&mut request, &format!(r#"{{"frames":{frames}}}"#));
        request
    }

    /// The raised floor: 8x8 (one latent cell) fills at the door; 0 (the floor
    /// edge from below) is refused naming the new law.
    #[test]
    fn the_image_canvas_floor_is_eight_and_refuses_the_edge_below_it() {
        // The generic floor is one latent cell (8). It is proven on a family whose OWN
        // grid is 8 — sd15 — because the family grid is a separate, stricter law (see
        // `the_family_grid_refuses_an_off_grid_canvas_at_the_door`): sdxl's 8x8 clears
        // the floor and is still refused for sitting off its 64 grid.
        let dials = Dials {
            width: Some(8),
            height: Some(8),
            ..Dials::default()
        };
        let plan = fill("sd15", "t2i", Some(&dials), &sheet("{}"), None)
            .expect("8x8 is the latent-grid floor")
            .plan();
        assert_eq!(dial_value(&plan.fields, "width"), Some(json!(8)));
        assert_eq!(dial_value(&plan.fields, "height"), Some(json!(8)));
        let dials = Dials {
            width: Some(0),
            ..Dials::default()
        };
        let refused = body(
            fill("sdxl", "t2i", Some(&dials), &sheet("{}"), None)
                .expect_err("0 is under the floor"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "width 0"), "{refused}");
        assert!(hint_names(&refused, "8..=8192"), "{refused}");
    }

    /// The family half of the canvas law (PLAN D-15): the family plugin's `multiple` is
    /// the grid that model's latents sit on, and the door refuses an edge off it naming
    /// the grid — the same law `jobs::compile` applies, so the row never reaches the
    /// spool to die there as a `prepareRefused`.
    #[test]
    fn the_family_grid_refuses_an_off_grid_canvas_at_the_door() {
        // anima's grid is 16: 24x24 clears the generic 8-cell alignment and would be
        // padded inside the model at the drain.
        let dials = Dials {
            width: Some(24),
            height: Some(24),
            ..Dials::default()
        };
        let refused = body(
            fill("anima", "t2i", Some(&dials), &sheet("{}"), None)
                .expect_err("24 is off anima's 16 grid"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(hint_names(&refused, "Invalid width 24"), "{refused}");
        assert!(hint_names(&refused, "16-pixel canvas grid"), "{refused}");
        // On the grid: the same shape resolves. SDXL's grid is 64, and 760 clears %8
        // (and %16) while sitting off its buckets — the only law that can see it.
        let dials = Dials {
            width: Some(512),
            height: Some(768),
            ..Dials::default()
        };
        fill("anima", "t2i", Some(&dials), &sheet("{}"), None)
            .expect("512x768 sits on anima's 16 grid");
        let off_sdxl = Dials {
            width: Some(512),
            height: Some(760),
            ..Dials::default()
        };
        let refused = body(
            fill("sdxl", "t2i", Some(&off_sdxl), &sheet("{}"), None)
                .expect_err("760 is off SDXL's 64 grid"),
        );
        assert!(hint_names(&refused, "Invalid height 760"), "{refused}");
        assert!(hint_names(&refused, "64-pixel canvas grid"), "{refused}");

        // The extras that name a canvas obey the same grid at the door: the refine pass's
        // own render canvas (1000 clears %8 and the 16.7M ceiling, but not anima's 16).
        let refused = body(
            fill(
                "anima",
                "refine",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"refine":{"width":1000,"height":1024,"denoise":0.4}}"#,
                )),
            )
            .expect_err("a 1000 refine edge is off anima's 16 grid"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(hint_names(&refused, "refine.width 1000"), "{refused}");
        assert!(hint_names(&refused, "16-pixel canvas grid"), "{refused}");
        // A family declaring no grid is never invented one: the refusal word appears only
        // for families whose plugin names a `multiple` (checked above); the grid-less
        // families (music, SAM) have no picture canvas at all, so the walk is inert —
        // proven by the whole music suite staying green under this law.
    }

    /// The video arm's floor moved with the image arm's: an under-floor width is
    /// refused naming the 8..=8192 bound (the family grid is a separate law).
    #[test]
    fn the_video_canvas_floor_names_the_eight_bound() {
        let dials = Dials {
            width: Some(4),
            height: Some(704),
            ..Dials::default()
        };
        let request = extras(
            r#"{"checkpoint":"ltx/model.safetensors","positivePrompt":"x",
                "diffusion":{"textEncoder":"gemma.safetensors","clipType":"ltxv","vae":"video_vae.safetensors"},
                "ltx":{"textProjection":"proj.safetensors","audioVae":"audio_vae.safetensors","passes":1}}"#,
        );
        let refused = body(
            fill("ltx-2", "video", Some(&dials), &sheet("{}"), Some(&request))
                .expect_err("4 is under the floor"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "integer 8..=8192"), "{refused}");
    }

    /// The refine block is a second render canvas: the door admits the stock
    /// edges and product, and refuses an oversized one before the spool sees it.
    #[test]
    fn the_refine_block_is_gated_by_the_canvas_law_at_the_door() {
        let refused = body(
            fill(
                "sdxl",
                "refine",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"refine":{"width":16384,"height":1024,"denoise":0.4}}"#,
                )),
            )
            .expect_err("a 16384 refine edge never reaches the spool"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "refine.width"), "{refused}");
        let refused = body(
            fill(
                "sdxl",
                "refine",
                None,
                &sheet("{}"),
                Some(&extras(
                    r#"{"refine":{"width":8192,"height":4096,"denoise":0.4}}"#,
                )),
            )
            .expect_err("8192x4096 is 33.5M"),
        );
        assert!(hint_names(&refused, "16.7M"), "{refused}");
        let admitted = fill(
            "sdxl",
            "refine",
            None,
            &sheet("{}"),
            Some(&extras(
                r#"{"checkpoint":"sd/model.safetensors","positivePrompt":"x","outputPrefix":"agent/r","refine":{"width":8192,"height":2048,"denoise":0.4}}"#,
            )),
        )
        .expect("8192x2048 is exactly 16.7M and admits")
        .plan();
        assert!(admitted.extras.contains_key("refine"));
    }

    /// The latent-upscale result canvas is measured at the door with the stock
    /// size function over the merged dials, and the scale range law mirrors the
    /// stock family law (h3 1..=8, ltx exactly 2).
    #[test]
    fn the_latent_upscale_result_canvas_is_gated_at_the_door() {
        let upscale = |scale: &str| {
            format!(
                r#"{{"latentUpscale":{{"model":"minimax/minimax_h3_latent_upscaler.safetensors","scale":{scale},"steps":4,"denoise":0.5}}}}"#
            )
        };
        let mut request = h3_slots("minimax_h3");
        extend(&mut request, &upscale("8.0"));
        let refused = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("1024x768 x 8 = 8192x6144 crosses the edge"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "8192x6144"), "{refused}");
        let mut request = h3_slots("minimax_h3");
        extend(&mut request, &upscale("9.0"));
        let refused = body(
            fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
                .expect_err("scale 9 is outside the stock range"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "1..=8"), "{refused}");
        let mut request = h3_slots("minimax_h3");
        extend(&mut request, &upscale("4.0"));
        // The accept case must clear the whole door, so it carries the family's
        // mode leg too (`h3.mode` is the stock H3 requirement).
        extend(
            &mut request,
            r#"{"h3":{"mode":"T2VA","audioVae":"h3_audio_vae.safetensors","shiftVideo":1.0,"shiftAudio":1.0}}"#,
        );
        let plan = fill("minimax-h3", "video", None, &sheet("{}"), Some(&request))
            .expect("1024x768 x 4 = 4096x3072 is inside the canvas law")
            .plan();
        assert!(plan.extras.contains_key("latentUpscale"));
        let ltx = |scale: &str| {
            extras(&format!(
                r#"{{"checkpoint":"ltx/model.safetensors","positivePrompt":"x",
                "diffusion":{{"textEncoder":"gemma.safetensors","clipType":"ltxv","vae":"video_vae.safetensors"}},
                "ltx":{{"textProjection":"proj.safetensors","audioVae":"audio_vae.safetensors","passes":1}},
                "latentUpscale":{{"model":"ltx/ltx_2_spatial_upscaler.safetensors","scale":{scale}}}}}"#
            ))
        };
        let request = ltx("3.0");
        let refused = body(
            fill("ltx-2", "video", None, &sheet("{}"), Some(&request))
                .expect_err("ltx-2 pins scale exactly 2"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "exactly 2"), "{refused}");
        let request = ltx("2.0");
        let dials = Dials {
            width: Some(7360),
            height: Some(704),
            ..Dials::default()
        };
        let refused = body(
            fill("ltx-2", "video", Some(&dials), &sheet("{}"), Some(&request))
                .expect_err("7360x704 doubles to a 14720 edge"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "14720x1408"), "{refused}");
    }

    /// The i2i canvas law at the door: an unresized `inputImage` renders at its
    /// own dims, so the PLACED file's header dims ride the canvas law.
    #[test]
    fn an_oversized_placed_input_image_is_refused_at_the_door() {
        let root = tempfile::tempdir().expect("input root");
        let folder = root.path().join("deas-inputs");
        std::fs::create_dir_all(&folder).expect("placement folder");
        let head = |width: u32, height: u32| -> Vec<u8> {
            let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
            bytes.extend_from_slice(&13u32.to_be_bytes());
            bytes.extend_from_slice(b"IHDR");
            bytes.extend_from_slice(&width.to_be_bytes());
            bytes.extend_from_slice(&height.to_be_bytes());
            bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
            bytes
        };
        std::fs::write(folder.join("big.png"), head(10_000, 10_000)).expect("placed");
        std::fs::write(folder.join("legal.png"), head(8, 8)).expect("placed");
        let sheet = sheet(r#"{"families":{"anima":{"denoise":0.5}}}"#);
        let request = extras(r#"{"inputImage":"deas-inputs/big.png"}"#);
        let refused = body(
            fill_at(
                "anima",
                "i2i",
                None,
                &sheet,
                Some(&request),
                Some(root.path()),
                None,
            )
            .expect_err("a 10000x10000 placed input cannot become a canvas"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "10000x10000"), "{refused}");
        assert!(hint_names(&refused, "inputImage"), "{refused}");
        let request = extras(r#"{"inputImage":"deas-inputs/legal.png"}"#);
        fill_at(
            "anima",
            "i2i",
            None,
            &sheet,
            Some(&request),
            Some(root.path()),
            None,
        )
        .expect("an 8x8 placed input is the latent-grid floor");
        // Absent file / no threaded root: the wall is inert, the existing grammar
        // laws own the placement, and the compile-side mirror catches the row.
        let request = extras(r#"{"inputImage":"deas-inputs/absent.png"}"#);
        fill_at(
            "anima",
            "i2i",
            None,
            &sheet,
            Some(&request),
            Some(root.path()),
            None,
        )
        .expect("the existence law is the queue door's, not this wall's");
        let request = extras(r#"{"inputImage":"deas-inputs/big.png"}"#);
        fill("anima", "i2i", None, &sheet, Some(&request))
            .expect("no root threaded: the compile-side mirror owns this row");
    }

    /// `inputResize` targets ride the canvas law; `inpaintCrop` rides compile's
    /// numeric crop mirror (keys, bounds, model-aligned target, product) plus the
    /// ladder half (the rectangle inside the merged source edges); `inputLayers`
    /// rides compile's layer numerics (x/y bounded, width/height 1..=8192).
    #[test]
    fn the_resize_crop_and_layer_legs_mirror_the_compile_numerics() {
        // A target off the canvas grid while the pad-equality law still holds
        // (1020 + 2 + 2 == the merged 1024): D3's door shape mirror (check_passthrough_shape)
        // now answers this FIRST - compile's closed-shape law (jobs.rs:1266-1292) refuses
        // the off-grid target, so the row never queues to die AFTER the cycle. The pairing
        // law's own target bound still stands behind this arm as a redundant mirror
        // (both read the same grid).
        let dials = Dials {
            width: Some(1024),
            height: Some(1024),
            denoise: Some(0.5),
            ..Dials::default()
        };
        let refused = body(
            fill(
                "sdxl",
                "upscale",
                Some(&dials),
                &sheet("{}"),
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png","inputResize":{"width":1020,"height":1024,"crop":"disabled","pad":{"left":2,"right":2,"top":0,"bottom":0}},"upscaleModel":"4x-UltraSharp.pth"}"#,
                )),
            )
            .expect_err("1020 is off the canvas grid"),
        );
        assert_eq!(refused["reason"], "bodyInvalid", "{refused}");
        assert!(hint_names(&refused, "inputResize"), "{refused}");
        assert!(hint_names(&refused, "8..=8192"), "{refused}");

        let mask = sheet(r#"{"families":{"anima":{"denoise":0.8}}}"#);
        let refused = body(
            fill(
                "anima",
                "inpaint",
                None,
                &mask,
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png","inputMask":"deas-masks/00000000-0000-4000-8000-000000000000.png","inpaintCrop":{"x":40,"y":20,"width":1000,"height":800,"targetWidth":1024,"targetHeight":768}}"#,
                )),
            )
            .expect_err("40+1000 crosses the merged 1024 width"),
        );
        assert_eq!(refused["reason"], "modeUnsupported");
        assert!(hint_names(&refused, "source rectangle"), "{refused}");
        let refused = body(
            fill(
                "anima",
                "inpaint",
                None,
                &mask,
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png","inputMask":"deas-masks/00000000-0000-4000-8000-000000000000.png","inpaintCrop":{"x":40,"y":20,"width":100,"height":80,"targetWidth":8200,"targetHeight":768}}"#,
                )),
            )
            .expect_err("an 8200 target edge is off the canvas grid"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "8..=8192"), "{refused}");
        let refused = body(
            fill(
                "anima",
                "i2i",
                None,
                &mask,
                Some(&extras(
                    r#"{"inputImage":"deas-inputs/pic.png","inputLayers":[{"image":"deas-inputs/layer.png","x":0,"y":0,"width":9000,"height":64}]}"#,
                )),
            )
            .expect_err("a 9000-wide layer crosses the 8192 bound"),
        );
        assert_eq!(refused["reason"], "bodyInvalid");
        assert!(hint_names(&refused, "1..=8192"), "{refused}");
    }

    /// LORA FAMILY ROUTING (owner ruling 2026-11-22): the `loras[]` shape wall must
    /// let a 12-hex handle and a full 64-hex fingerprint through its format arm -
    /// those are identity words, not file names, and the extension law cannot see
    /// them. The door rewrite (`routes::resolve_lora_bag`) turns them into the
    /// entry's real index name before the spool; a genuine non-safetensors name
    /// still dies at this wall.
    #[test]
    fn a_hex_lora_reference_passes_the_shape_wall_format_arm() {
        let handle = json!([{"name":"c3d19c1a0def","strength":0.6}]);
        check_passthrough_shape("loras", &handle).expect("the handle form passes");
        let digest = json!([{
            "name": "c3d19c1a0defce6b9005a2c8e1ef5935aaee90cc6ee932d1ed301729af9eca13",
            "strength": 0.6
        }]);
        check_passthrough_shape("loras", &digest).expect("the fingerprint form passes");
        let gguf = json!([{"name":"loose.gguf","strength":0.6}]);
        check_passthrough_shape("loras", &gguf).expect_err("a real GGUF name still dies");
    }
}
