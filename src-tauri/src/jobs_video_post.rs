//! TVE post-processing on decoded frames, the way the owner's "Post Processing" subgraph orders it:
//! model upscale or RelayVSR → RTX refine (denoise/deblur/VSR) → frame generation (RTX or core RIFE) → combine.
//! Used as the optional `videoPost` block of `video-generation` intents and as the standalone
//! `video-enhance` recipe of the TVE tab (LoadVideo → chain → combine).
use crate::jobs::{comfy_model_name, model_name, safe_output_prefix};
use crate::jobs_video::{combine, valid_output};
use serde_json::{json, Value};

pub(crate) const RTX_QUALITIES: [&str; 4] = ["Low", "Medium", "High", "Ultra"];
pub(crate) const RTX_UPSCALE_MODES: [&str; 4] =
    ["VSR", "High Bitrate", "Streaming Medium", "Streaming Ultra"];
pub(crate) const FRAME_GEN_MODES: [&str; 3] = ["LOW", "MEDIUM", "HIGH"];
pub(crate) const POST_NODES: [&str; 18] = [
    "UpscaleModelLoader",
    "ImageUpscaleWithModel",
    // Core RelayVSR (ComfyUI `comfy_extras/nodes_wan.py`); its loaders/sampler are core nodes listed elsewhere.
    "RelayVSRConditioning",
    "VSRDecode",
    // Node pack 0.5.73+: MODEL pass-through that runs the RelayVSR keyframe model in small
    // chunks; preflight drops it from the graph on older packs (native chunking stays).
    "DaSiWa_RelayVSRMemorySaver",
    // Prepends the source-tail context to a continued H3 segment before RelayVSR (core, deprecated alias kept by Core).
    "ImageBatch",
    "DaSiWa_RTX_UpscalerRefiner",
    "DaSiWa_RTX_FrameGeneration",
    "FrameInterpolationModelLoader",
    "FrameInterpolate",
    "DaSiWa_SeamlessLoop",
    "DaSiWaH3DeropePrepare",
    "DaSiWaH3DeropeRecover",
    "SplitSigmasDenoise",
    // Window audio of a continued new-segment capture for De-rope.
    "VAEDecodeAudio",
    // Core trim of the TVE source for a queued cut (PLAN P-09d): only the range is decoded.
    "Video Slice",
    STREAM_SAVER,
    POST_STREAM_SAVER,
];
/// Bundled DEAS saver that reads, upscales/interpolates and encodes a TVE source window by window.
pub(crate) const STREAM_SAVER: &str = "DEAS_VideoEnhanceStreamSave";
/// Its in-memory twin for a generation job's decoded frames (PLAN P-02d): same windowed chain,
/// frames/audio/models lazy behind the baseline `B7` filename.
pub(crate) const POST_STREAM_SAVER: &str = "DEAS_VideoPostStreamSave";
/// De-rope oracle presets (DaSiWa De-rope Prepare) and Motion Lab's two inject fractions.
pub(crate) const DEROPE_PRESETS: [&str; 3] = ["balanced", "max quality", "economy"];
pub(crate) const DEROPE_INJECT: [f64; 2] = [0.48, 0.7];
pub(crate) const LOOP_AUDIO: [(&str, &str); 2] =
    [("crossfade", "Crossfade"), ("beat", "Beat-aware")];
const ENHANCE_FIELDS: [&str; 6] = [
    "recipeId",
    "version",
    "sourceVideo",
    "frameRate",
    "seed",
    "videoPost",
];
const ENHANCE_OPTIONAL: [&str; 3] = ["outputPrefix", "output", "sourceRange"];
/// Longest `sourceRange` start or duration accepted, in seconds (24 h).
const MAX_RANGE_SECONDS: f64 = 86_400.0;

pub(crate) fn is_enhance(i: &Value) -> bool {
    i["recipeId"] == "video-enhance"
}

fn quality(v: &Value) -> bool {
    v.as_str().is_some_and(|q| RTX_QUALITIES.contains(&q))
}

fn keys_in(v: &Value, allowed: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|o| !o.is_empty() && o.keys().all(|k| allowed.contains(&k.as_str())))
}

fn multiplier_ok(v: &Value) -> bool {
    v.as_u64().is_some_and(|m| (2..=16).contains(&m))
}

/// The RTX Upscaler & Refiner's `disk_output` values (DaSiWa node pack 0.5.71, issue #86).
pub(crate) const DISK_OUTPUT_MODES: &[&str] = &["off", "auto", "always"];

/// Whether this chain allows the RTX disk tier. Studio offers Off/Automatic; `always` (0.3.91 intents) and the
/// legacy `useMmap` boolean are the same request, because the node resolves all three identically: the batch
/// stays in RAM while it fits and is written disk-backed only when it does not (node pack 0.5.71).
fn rtx_disk_tier(p: &Value) -> bool {
    p["useMmap"] == true || matches!(p["diskOutput"].as_str(), Some("auto" | "always"))
}

/// A backend without the 0.5.71 `disk_output` input gets the disk tier through the legacy `use_mmap` boolean,
/// which that node resolves the same way, so Automatic works on every node pack instead of being refused.
pub(crate) fn legacy_disk_output(graph: &mut Value) {
    let Some(nodes) = graph.as_object_mut() else {
        return;
    };
    for node in nodes.values_mut() {
        if node["class_type"] != "DaSiWa_RTX_UpscalerRefiner" {
            continue;
        }
        if let Some(inputs) = node["inputs"].as_object_mut() {
            if inputs.remove("disk_output").is_some() {
                inputs.insert("use_mmap".into(), json!(true));
            }
        }
    }
}

/// A backend whose node pack predates 0.5.73 has no `DaSiWa_RelayVSRMemorySaver`: drop it from
/// the compiled graph (the sampler goes straight back to the loader) so the RelayVSR run keeps
/// its native chunking instead of failing on an unknown node. The memory saver is a performance
/// detail, never a correctness one.
pub(crate) fn drop_relay_memory_saver(graph: &mut Value) {
    let Some(nodes) = graph.as_object_mut() else {
        return;
    };
    if !nodes.contains_key("RVS") {
        return;
    }
    for node in nodes.values_mut() {
        if node["class_type"] == "KSampler" && node["inputs"]["model"] == json!(["RVS", 0]) {
            node["inputs"]["model"] = json!(["RVM", 0]);
        }
    }
    nodes.remove("RVS");
}

/// `videoPost`: at least one stage; each stage only with the node's own enum/range values.
pub(crate) fn validate(p: &Value) -> Result<(), String> {
    if !keys_in(
        p,
        &[
            "upscaleModel",
            "rtx",
            "frameGeneration",
            "useMmap",
            "diskOutput",
            "loop",
            "derope",
            "relayVsr",
        ],
    ) {
        return Err(
            "videoPost needs upscaleModel, relayVsr, rtx, frameGeneration, loop or derope".into(),
        );
    }
    if let Some(r) = p.get("relayVsr") {
        let ok = keys_in(r, &["scale", "model", "vae", "detail", "memorySaver"])
            && matches!(r["scale"].as_u64(), Some(2 | 4))
            && r["model"].as_str().is_some_and(comfy_model_name)
            && r["vae"].as_str().is_some_and(comfy_model_name)
            && r.get("detail").is_none_or(|d| {
                d.as_f64()
                    .is_some_and(|d| d.is_finite() && (0.0..=1.0).contains(&d))
            })
            && r.get("memorySaver").is_none_or(Value::is_boolean);
        if !ok {
            return Err(
                "Invalid videoPost.relayVsr: {scale 2|4, model, vae, optional detail 0..1, optional memorySaver bool}".into(),
            );
        }
        // One spatial upscaler per chain: RelayVSR already sets the output size.
        if p.get("upscaleModel").is_some() || p["rtx"].get("upscale").is_some() {
            return Err("videoPost.relayVsr replaces the model upscale and RTX upscale; RTX denoise/deblur stay available".into());
        }
    }
    if let Some(d) = p.get("derope") {
        let ok = keys_in(d, &["preset", "inject", "lora", "keepBackground", "distilled"])
            && d.get("keepBackground").is_none_or(Value::is_boolean)
            // `distilled` describes the generation chain the base-model pass reuses; a turbo LoRA pass is always distilled.
            && d.get("distilled").is_none_or(|v| v == true && d.get("lora").is_none())
            && d["preset"]
                .as_str()
                .is_some_and(|v| DEROPE_PRESETS.contains(&v))
            && d["inject"]
                .as_f64()
                .is_some_and(|v| DEROPE_INJECT.contains(&v))
            && d.get("lora")
                .is_none_or(|l| l.as_str().is_some_and(comfy_model_name));
        if !ok {
            return Err("Invalid videoPost.derope: {preset balanced|max quality|economy, inject 0.48|0.7, optional turbo lora, optional keepBackground boolean, optional distilled true without lora}".into());
        }
    }
    if let Some(l) = p.get("loop") {
        let audio = LOOP_AUDIO.iter().any(|(k, _)| l["audio"] == *k);
        let ok = audio
            && match l["backend"].as_str() {
                Some("rife") => {
                    keys_in(l, &["backend", "model", "audio"])
                        // The loop node lists only native .safetensors interpolators (core also lists .pth).
                        && l["model"].as_str().is_some_and(|m| {
                            comfy_model_name(m) && m.to_ascii_lowercase().ends_with(".safetensors")
                        })
                }
                Some("rtx") => keys_in(l, &["backend", "audio"]),
                _ => false,
            };
        if !ok {
            return Err("Invalid videoPost.loop: {backend rife, model, audio crossfade|beat} or {backend rtx, audio crossfade|beat}".into());
        }
    }
    if p.get("useMmap").is_some_and(|v| !v.is_boolean()) {
        return Err("videoPost.useMmap must be a boolean".into());
    }
    // #86: the RTX output disk tier. `off` is the node default, `auto` falls back to a disk-backed output when
    // RAM cannot hold the batch, `always` asks for the disk tier directly. `useMmap` stays as the legacy switch.
    if p.get("diskOutput")
        .is_some_and(|v| !v.as_str().is_some_and(|s| DISK_OUTPUT_MODES.contains(&s)))
    {
        return Err("videoPost.diskOutput must be off, auto or always".into());
    }
    if p.get("upscaleModel")
        .is_some_and(|m| !m.as_str().is_some_and(comfy_model_name))
    {
        return Err("Unsafe videoPost.upscaleModel".into());
    }
    if let Some(r) = p.get("rtx") {
        validate_rtx(r, "videoPost.rtx")?;
    }
    if let Some(f) = p.get("frameGeneration") {
        let ok = match f["engine"].as_str() {
            Some("rtx") => {
                keys_in(f, &["engine", "multiplier", "mode"])
                    && multiplier_ok(&f["multiplier"])
                    && f["mode"]
                        .as_str()
                        .is_some_and(|m| FRAME_GEN_MODES.contains(&m))
            }
            Some("rife") => {
                keys_in(f, &["engine", "multiplier", "model"])
                    && multiplier_ok(&f["multiplier"])
                    && f["model"].as_str().is_some_and(comfy_model_name)
            }
            _ => false,
        };
        if !ok {
            return Err("Invalid videoPost.frameGeneration: {engine rtx, multiplier 2..16, mode LOW|MEDIUM|HIGH} or {engine rife, multiplier 2..16, model}".into());
        }
    }
    Ok(())
}

/// The RTX stage table itself — ONE home for the shape both arms send it (`videoPost.rtx`
/// and the still arm's `rtxPost`). The refusal word names the key the caller sent, so a
/// still row's bad block answers with the still's own key instead of the video arm's.
pub(crate) fn validate_rtx(r: &Value, word: &str) -> Result<(), String> {
    let upscale_ok = r.get("upscale").is_none_or(|u| {
        keys_in(u, &["mode", "quality", "scale"])
            && u["mode"]
                .as_str()
                .is_some_and(|m| RTX_UPSCALE_MODES.contains(&m))
            && quality(&u["quality"])
            && u["scale"]
                .as_f64()
                .is_some_and(|s| (1.0..=4.0).contains(&s))
    });
    if !keys_in(r, &["denoise", "deblur", "upscale", "chunkFrames"])
        || !r.get("denoise").is_none_or(quality)
        || !r.get("deblur").is_none_or(quality)
        || !upscale_ok
        || !r
            .get("chunkFrames")
            .is_none_or(|n| n.as_u64().is_some_and(|n| (1..=1024).contains(&n)))
    {
        return Err(format!("Invalid {word}: denoise/deblur quality Low|Medium|High|Ultra, upscale {{mode, quality, scale 1..4}}, chunkFrames 1..1024"));
    }
    Ok(())
}

/// The plan backend's wire word (the same lowercase identity `install.rs` and the plan
/// JSON use), so a refusal names the card the plan actually chose.
fn backend_word(backend: &crate::install::Backend) -> &'static str {
    match backend {
        crate::install::Backend::Cpu => "cpu",
        crate::install::Backend::Nvidia => "nvidia",
        crate::install::Backend::Amd => "amd",
        crate::install::Backend::Intel => "intel",
    }
}

/// RTX refine/frame generation/seamless loop drive the NVIDIA NGX SDK; the node pack
/// registers those nodes even where nvvfx is missing, so the installed plan's backend is the
/// only reliable vendor truth at admission. One home for that truth — model upscale and RIFE
/// stay available on AMD/CPU plans.
pub(crate) fn rtx_hardware_ready(backend: Option<&crate::install::Backend>) -> bool {
    matches!(backend, Some(crate::install::Backend::Nvidia))
}

/// The `rtxPost` (still arm) vendor gate. Unlike `videoPost`, this key is NGX-only by
/// definition, so the answer is the plan fact itself: a non-NVIDIA plan refuses by its word,
/// and a plan the plane cannot read is no proof at all — the row refuses before any card is
/// spent rather than discovering it on the card.
pub(crate) fn validate_rtx_hardware_still(
    backend: Option<&crate::install::Backend>,
) -> Result<(), String> {
    if rtx_hardware_ready(backend) {
        return Ok(());
    }
    Err(match backend {
        Some(backend) => format!(
            "Invalid rtxPost: the RTX refine/upscale leg runs on the NVIDIA NGX SDK and needs an owned backend installed on an NVIDIA GPU; the installed plan reports backend '{}'. Use latentUpscale, refine or upscaleModel instead",
            backend_word(backend)
        ),
        None => "Invalid rtxPost: the RTX refine/upscale leg runs on the NVIDIA NGX SDK and needs an owned backend installed on an NVIDIA GPU; this plane cannot read an installed plan's backend — open the owned DEAS environment, or use latentUpscale, refine or upscaleModel".to_owned(),
    })
}

/// The node's own `Scale` path result size (`chain` hard-codes `resize_type:"Scale"` and
/// `divisible_by:"8"`, the node multiplies the source edges by `scale` and aligns to 8).
/// The node's `_aligned_aspect_size` may land one alignment step lower to hold the aspect,
/// so this bound rounds UP: it refuses at most what the node would produce, never less.
/// Without an `upscale` block the stage is `Off` and the canvas is the source's own.
pub(crate) fn rtx_result_canvas(width: u64, height: u64, scale: f64) -> (u64, u64) {
    let align_up = |edge: u64| edge.div_ceil(8) * 8;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let scaled = |edge: u64| align_up((edge as f64 * scale).ceil() as u64);
    (scaled(width), scaled(height))
}

/// The still arm's canvas law, ONE home for BOTH walls (the compiler's `jobs::compile` and
/// the door's still grammar): the node's `Scale` path multiplies the source edges and aligns
/// each to 8 (`divisible_by`), so the RESULT must stay on the stock canvas law. Both walls
/// answer with this exact sentence (T15: the hint words are shared, never paraphrased).
pub(crate) fn rtx_post_canvas_law(source_w: u64, source_h: u64, scale: f64) -> Result<(), String> {
    let (result_w, result_h) = rtx_result_canvas(source_w, source_h, scale);
    if !crate::jobs::canvas_edge_ok(result_w)
        || !crate::jobs::canvas_edge_ok(result_h)
        || !crate::jobs::canvas_pixels_ok(result_w, result_h)
    {
        return Err(format!(
            "Invalid rtxPost: scale {scale} on a {source_w}x{source_h} canvas produces a {result_w}x{result_h} result; edges must stay 8..=8192 aligned to 8 and the product at or under 16.7M pixels (the stock canvas law)"
        ));
    }
    Ok(())
}

/// The still arm's leg law, ONE home for BOTH walls (owner-approved policy, R1):
/// `rtxPost` refuses BY NAME on a row that carries a leg whose output canvas the stage
/// cannot yet measure - `refine` (an independent second pass), `inputResize` (the node
/// samples at the resize target, and `upscaleModel` rides it), `inpaintCrop` (the
/// composite restores the SOURCE canvas, not the crop target) and `latentUpscale` that
/// reshapes the latent (scale != 1, or the Hi-Res Regenerate block). The refusal names
/// the fix: run `rtxPost` alone on a plain t2i/i2i row; the legs can be combined later.
/// Both walls hand it the row they already hold: the compiler's intent object, the door's
/// request extras (a `Map<String, Value>` either way).
pub(crate) fn rtx_post_leg_refusal(row: &serde_json::Map<String, Value>) -> Option<String> {
    let sentence = |leg: &str| {
        format!(
            "Invalid rtxPost: this row also carries {leg}, and the RTX stage cannot yet measure that leg's output canvas - the legs can be combined later; until then run rtxPost alone on a plain row"
        )
    };
    for leg in ["refine", "inputResize", "inpaintCrop"] {
        if row.get(leg).is_some() {
            return Some(sentence(leg));
        }
    }
    if let Some(u) = row.get("latentUpscale") {
        let scale = u["scale"].as_f64().unwrap_or(1.0);
        let reshapes = scale != 1.0 || u.get("regenerate").is_some();
        if reshapes {
            if u.get("regenerate").is_some() {
                return Some(sentence("latentUpscale (regenerate)"));
            }
            let shown = (scale * 100.0).round() / 100.0;
            return Some(sentence(&format!("latentUpscale (scale {shown})")));
        }
    }
    None
}

/// Picture size the node's `Scale` path produces for a scaled edge pair: of the /8 neighbours of the
/// target it takes the one closest in aspect, then area, then distance (`_aligned_aspect_size`).
/// More than one entry is an exact tie, which the node breaks by set order.
fn rtx_scaled_sizes(width: u64, height: u64, scale: f64) -> Vec<(u64, u64)> {
    const STEP: f64 = 8.0;
    let (tw, th) = (width as f64 * scale, height as f64 * scale);
    let (bw, bh) = (tw.max(STEP), th.max(STEP));
    let aspect = width as f64 / height as f64;
    let rounders: [fn(f64) -> f64; 3] = [
        |v| (v / STEP).floor().max(1.0) * STEP,
        |v| (v / STEP + 0.5).floor().max(1.0) * STEP,
        |v| (v / STEP).ceil().max(1.0) * STEP,
    ];
    let mut best = [f64::INFINITY; 3];
    let mut sizes = Vec::new();
    let mut offer = |w: f64, h: f64| {
        let area = (tw * th).max(1.0);
        let score = [
            (w / h - aspect).abs() / aspect,
            (w * h - area).abs() / area,
            (w - bw).abs() / bw + (h - bh).abs() / bh,
        ];
        if score < best {
            best = score;
            sizes.clear();
        }
        let size = (w as u64, h as u64);
        if score == best && !sizes.contains(&size) {
            sizes.push(size);
        }
    };
    for first in rounders {
        let (w, h) = (first(bw), first(bh));
        for second in rounders {
            offer(w, second(w / aspect));
            offer(second(h * aspect), h);
        }
    }
    sizes
}

/// Picture size of a generation's processed video, where the chain fixes it: RelayVSR multiplies
/// exactly and RTX follows its own alignment. Empty (open) for a model upscale (its factor lives in the
/// file) and for an existing source (its size is not in the intent).
pub(crate) fn processed_sizes(i: &Value) -> Vec<(u64, u64)> {
    let p = &i["videoPost"];
    if p.get("upscaleModel").is_some() {
        return Vec::new();
    }
    let (mut w, mut h) = crate::jobs_video::latent_upscale_size(i);
    if w == 0 || h == 0 {
        return Vec::new();
    }
    if let Some(scale) = p["relayVsr"]["scale"].as_u64() {
        (w, h) = (w * scale, h * scale);
    }
    match p["rtx"]["upscale"]["scale"].as_f64() {
        Some(scale) => rtx_scaled_sizes(w, h, scale),
        None => vec![(w, h)],
    }
}

/// Output frame-rate multiplier of the chain (1 without frame generation).
pub(crate) fn multiplier(p: &Value) -> u64 {
    p["frameGeneration"]["multiplier"].as_u64().unwrap_or(1)
}

/// RTX refine/frame-generation drive the NVIDIA NGX SDK; the node pack registers those nodes even
/// where nvvfx is missing, so the installed plan's backend is the only reliable vendor truth at
/// admission (docs/PLAN.md 4.8). Model upscale and RIFE stay available on AMD/CPU plans.
pub(crate) fn validate_rtx_hardware(
    intent: &Value,
    backend: Option<&crate::install::Backend>,
) -> Result<(), String> {
    let post = &intent["videoPost"];
    let rtx = post.get("rtx").is_some_and(|r| !r.is_null())
        || post["frameGeneration"]["engine"].as_str() == Some("rtx")
        || post["loop"]["backend"].as_str() == Some("rtx");
    if rtx && !matches!(backend, Some(crate::install::Backend::Nvidia)) {
        return Err("videoPost RTX refine/frame generation/seamless loop requires an owned backend installed on an NVIDIA GPU (RTX Video runs on the NVIDIA NGX SDK); AMD and CPU plans keep upscaleModel, RIFE frame interpolation and every other stage".into());
    }
    Ok(())
}

/// Seamless loop, first in the chain (fewest frames, `frame_rate` = generation fps): trims to a
/// loop at unchanged fps and maps `audio` sample-exactly. Returns (images, audio) for the rest;
/// audio becomes `LP` output 1 only when there is audio (silent videos stay unconnected).
pub(crate) fn seamless_loop(
    g: &mut Value,
    images: Value,
    frame_rate: Value,
    audio: Option<Value>,
    p: &Value,
) -> (Value, Option<Value>) {
    let Some(l) = p.get("loop") else {
        return (images, audio);
    };
    let rife = l["backend"] == "rife";
    let mut inputs = json!({
        "images":images,"frame_rate":frame_rate,"exact_endpoint":false,
        "interpolation_backend":if rife {"RIFE / FILM"} else {"RTX Frame Generation"},
        "audio_loop":LOOP_AUDIO.iter().find(|(k, _)| l["audio"] == *k).map(|(_, v)| *v).unwrap_or("Crossfade")
    });
    if rife {
        inputs["model_name"] = l["model"].clone();
    }
    let audio = audio.map(|a| {
        inputs["audio"] = a;
        json!(["LP", 1])
    });
    g["LP"] = json!({"class_type":"DaSiWa_SeamlessLoop","inputs":inputs});
    (json!(["LP", 0]), audio)
}

/// RelayVSR as the Comfy-Org template runs it: the one-step Wan model paints every 15th frame
/// (1 step, cfg 1, euler/simple, its baked positive conditioning), the Flash decoder restores
/// every frame from those keyframes plus the low-quality frames. Pixels in, exactly x2/x4 out;
/// ComfyUI pads to its patch grid and crops back, so any size/frame count is exact.
/// The memory saver (default ON, node pack 0.5.73+) is a MODEL pass-through between the loader
/// and the sampler: it runs the keyframe model in small chunks so the VRAM stays flat on small
/// GPUs. Chunking constants and bench by lonecatone23 (LC Relay VSR Upscale,
/// ComfyUI_LC_MaskMaker_nodes; civitai.red/articles/38504). `memorySaver: false` (or an older
/// pack, dropped by preflight) keeps the native chunking.
fn relay_vsr(g: &mut Value, images: Value, r: &Value) -> Value {
    g["RVM"] = json!({"class_type":"UNETLoader","inputs":{"unet_name":r["model"],"weight_dtype":"default"}});
    let sampled = if r.get("memorySaver").and_then(Value::as_bool) != Some(false) {
        g["RVS"] = json!({"class_type":"DaSiWa_RelayVSRMemorySaver","inputs":{"model":["RVM",0]}});
        json!(["RVS", 0])
    } else {
        json!(["RVM", 0])
    };
    g["RVC"] = json!({"class_type":"RelayVSRConditioning","inputs":{"model":["RVM",0],"images":images.clone()}});
    // cfg 1 never evaluates the negative; the template feeds the same conditioning to both.
    // A fixed seed keeps a re-run of the same clip identical (the step starts from pure noise).
    g["RVK"] = json!({"class_type":"KSampler","inputs":{"model":sampled,"seed":0,"steps":1,"cfg":1.0,
        "sampler_name":"euler","scheduler":"simple","positive":["RVC",0],"negative":["RVC",0],"latent_image":["RVC",1],"denoise":1.0}});
    g["RVV"] = json!({"class_type":"VAELoader","inputs":{"vae_name":r["vae"]}});
    g["RVD"] = json!({"class_type":"VSRDecode","inputs":{"vae":["RVV",0],"samples":["RVK",0],"images":images,
        "detail":r.get("detail").cloned().unwrap_or(json!(1.0))}});
    json!(["RVD", 0])
}

/// Frames RelayVSR reads before a continued H3 segment: three keyframe intervals, so the
/// segment starts on a keyframe whose latent saw three earlier keyframes (the model's context).
pub(crate) const RELAY_CONTEXT_FRAMES: u64 = 45;

/// Emits the chain on `images` and returns the processed images link.
pub(crate) fn chain(g: &mut Value, images: Value, p: &Value) -> Value {
    chain_with_context(g, images, p, None)
}

/// `context` = (frames before `images`, their count, the count of `images`): RelayVSR runs on
/// context + images and the context is cropped off again, so the first frames get keyframe
/// context instead of a cold start. Other stages never see the context.
pub(crate) fn chain_with_context(
    g: &mut Value,
    mut images: Value,
    p: &Value,
    context: Option<(Value, u64, u64)>,
) -> Value {
    if let Some(model) = p.get("upscaleModel") {
        g["PU"] = json!({"class_type":"UpscaleModelLoader","inputs":{"model_name":model}});
        g["PM"] = json!({"class_type":"ImageUpscaleWithModel","inputs":{"upscale_model":["PU",0],"image":images}});
        images = json!(["PM", 0]);
    }
    if let Some(r) = p.get("relayVsr") {
        match context {
            Some((prefix, before, count)) => {
                g["RVJ"] =
                    json!({"class_type":"ImageBatch","inputs":{"image1":prefix,"image2":images}});
                let out = relay_vsr(g, json!(["RVJ", 0]), r);
                g["RVX"] = json!({"class_type":"ImageFromBatch","inputs":{"image":out,"batch_index":before,"length":count}});
                images = json!(["RVX", 0]);
            }
            None => images = relay_vsr(g, images, r),
        }
    }
    if let Some(r) = p.get("rtx") {
        let u = &r["upscale"];
        // Required inputs only; resize_type Scale keeps the owner's node defaults for the unused resize controls.
        let mut inputs = json!({
            "images":images,
            "denoise":r.get("denoise").is_some(),"denoise_quality":r.get("denoise").cloned().unwrap_or(json!("Ultra")),
            "deblur":r.get("deblur").is_some(),"deblur_quality":r.get("deblur").cloned().unwrap_or(json!("Ultra")),
            "upscale":u.get("mode").cloned().unwrap_or(json!("Off")),"upscale_quality":u.get("quality").cloned().unwrap_or(json!("Ultra")),
            "resize_type":"Scale","scale":u.get("scale").cloned().unwrap_or(json!(1.0)),
            "megapixels":2.0,"width":1920,"height":1080,"divisible_by":"8","ratio_preset":"16:9","resize_method":"Center Crop (Fill)","device_id":0
        });
        // Node optional inputs, only when selected: the complete IMAGE batch is still allocated up front,
        // so these bound SDK work / move the batch to disk, they never shrink the required storage.
        // Sent as `auto` (not the legacy boolean) so the node logs the fallback with its disk budget; an
        // older backend gets `use_mmap` instead (`legacy_disk_output`).
        if rtx_disk_tier(p) {
            inputs["disk_output"] = json!("auto");
        }
        if let Some(frames) = r["chunkFrames"].as_u64() {
            inputs["chunking"] = json!(true);
            inputs["chunk_frames"] = json!(frames);
        }
        g["PR"] = json!({"class_type":"DaSiWa_RTX_UpscalerRefiner","inputs":inputs});
        images = json!(["PR", 0]);
    }
    if let Some(f) = p.get("frameGeneration") {
        if f["engine"] == "rife" {
            g["PFL"] = json!({"class_type":"FrameInterpolationModelLoader","inputs":{"model_name":f["model"]}});
            g["PF"] = json!({"class_type":"FrameInterpolate","inputs":{"interp_model":["PFL",0],"images":images,"multiplier":f["multiplier"]}});
        } else {
            let mut inputs = json!({
                "images":images,"generation_type":"frame rate multiplier","multiplier":f["multiplier"],"timestep":0.5,"mode":f["mode"],
                "automatic_shot_change_detection":true,"shot_change":false,"device_id":0
            });
            // RTX Frame Generation has no `disk_output` input (only the Upscaler & Refiner gained it in 0.5.71),
            // so a disk tier there stays the legacy boolean.
            if rtx_disk_tier(p) {
                inputs["use_mmap"] = json!(true);
            }
            g["PF"] = json!({"class_type":"DaSiWa_RTX_FrameGeneration","inputs":inputs});
        }
        images = json!(["PF", 0]);
    }
    images
}

pub(crate) fn validate_enhance(i: &Value) -> Result<(), String> {
    let object = i.as_object().ok_or("Expected a video intent object")?;
    if object
        .keys()
        .any(|k| !(ENHANCE_FIELDS.contains(&k.as_str()) || ENHANCE_OPTIONAL.contains(&k.as_str())))
        || ENHANCE_FIELDS.iter().any(|k| !object.contains_key(*k))
    {
        return Err("Missing or unknown video-enhance intent fields".into());
    }
    if i["version"].as_f64() != Some(1.0) {
        return Err("Unsupported video recipe version".into());
    }
    // core LoadVideo lists top-level input files only.
    if !i["sourceVideo"]
        .as_str()
        .is_some_and(|s| model_name(s) && !s.contains('/'))
    {
        return Err("sourceVideo: a top-level input video".into());
    }
    if !i["frameRate"]
        .as_f64()
        .is_some_and(|f| f.is_finite() && (1.0..=120.0).contains(&f))
    {
        return Err("Invalid frameRate".into());
    }
    if !i["seed"]
        .as_u64()
        .is_some_and(|s| s <= 9_007_199_254_740_991)
    {
        return Err("Invalid seed".into());
    }
    if i.get("output").is_some_and(|o| !valid_output(o)) {
        return Err("Invalid output settings".into());
    }
    if i.get("outputPrefix")
        .is_some_and(|p| !p.as_str().is_some_and(safe_output_prefix))
    {
        return Err("Unsafe output prefix".into());
    }
    if let Some(range) = i.get("sourceRange") {
        valid_range(range)?;
    }
    if i["videoPost"].get("derope").is_some() {
        return Err("videoPost.derope re-renders a MiniMax H3 generation from its own latent; it is not a TVE stage".into());
    }
    validate(&i["videoPost"])
}

/// `sourceRange` (PLAN P-09d): `{start, duration}` in seconds, closed. The enhance job decodes only
/// that part of the source (Core `Video Slice`), so a trim needs no re-encode before enhancement.
fn valid_range(range: &Value) -> Result<(), String> {
    let object = range.as_object().ok_or("Invalid sourceRange")?;
    let seconds = |key: &str, positive: bool| {
        object[key].as_f64().is_some_and(|v| {
            v.is_finite() && v <= MAX_RANGE_SECONDS && if positive { v > 0.0 } else { v >= 0.0 }
        })
    };
    if object.len() != 2
        || !object.contains_key("start")
        || !object.contains_key("duration")
        || !seconds("start", false)
        || !seconds("duration", true)
    {
        return Err("sourceRange: {start >= 0, duration > 0} in seconds".into());
    }
    Ok(())
}

/// The source video the chain reads: `LoadVideo` "SV", or its `Video Slice` "SVT" when the intent
/// carries a `sourceRange`.
fn source_video(g: &mut Value, i: &Value) -> Value {
    let Some(range) = i.get("sourceRange") else {
        return json!(["SV", 0]);
    };
    g["SVT"] = json!({"class_type":"Video Slice","inputs":{"video":["SV",0],
        "start_time":range["start"],"duration":range["duration"],"strict_duration":false}});
    json!(["SVT", 0])
}

/// Stages the streaming saver can run per window: model upscale and RIFE are frame-local (RIFE
/// pairwise), RelayVSR runs its keyframe model once and its Flash decoder per keyframe window,
/// while RTX refine/frame generation and the seamless loop need the whole clip.
pub(crate) fn streamable(p: &Value) -> bool {
    p.get("rtx").is_none()
        && p.get("loop").is_none()
        && p.get("frameGeneration")
            .is_none_or(|f| f["engine"] == "rife")
}

/// A generation job's `videoPost` the windowed post saver can run (PLAN P-02d): the TVE stream
/// rules, and no De-rope (a whole-clip re-sample that only generation graphs offer).
pub(crate) fn post_streamable(p: &Value) -> bool {
    streamable(p) && p.get("derope").is_none()
}

/// Model loaders and chain settings of a streamed saver "7" (TVE source or generation frames).
pub(crate) fn stream_models(g: &mut Value, p: &Value) {
    if let Some(model) = p.get("upscaleModel") {
        g["7"]["inputs"]["upscale_model"] = json!(["PU", 0]);
        g["PU"] = json!({"class_type":"UpscaleModelLoader","inputs":{"model_name":model}});
    }
    if let Some(r) = p.get("relayVsr") {
        // Same loaders as the whole-clip stage; the saver mirrors its 1-step sampler and VSR Decode.
        g["RVM"] = json!({"class_type":"UNETLoader","inputs":{"unet_name":r["model"],"weight_dtype":"default"}});
        g["RVV"] = json!({"class_type":"VAELoader","inputs":{"vae_name":r["vae"]}});
        g["7"]["inputs"]["relay_model"] = json!(["RVM", 0]);
        g["7"]["inputs"]["relay_vae"] = json!(["RVV", 0]);
        g["7"]["inputs"]["relay_detail"] = r.get("detail").cloned().unwrap_or(json!(1.0));
        // The saver is a node input on the stream saver (optional, default true), not a graph node.
        g["7"]["inputs"]["relay_memory_saver"] =
            r.get("memorySaver").cloned().unwrap_or(json!(true));
    }
    if let Some(f) = p.get("frameGeneration") {
        g["7"]["inputs"]["interp_model"] = json!(["PFL", 0]);
        g["7"]["inputs"]["multiplier"] = f["multiplier"].clone();
        g["PFL"] = json!({"class_type":"FrameInterpolationModelLoader","inputs":{"model_name":f["model"]}});
    }
}

/// LoadVideo → `DEAS_VideoEnhanceStreamSave` "7": the source is decoded, processed and encoded in
/// memory-bounded windows, so a TVE upscale of any length never builds a whole-clip IMAGE batch.
fn compile_stream(i: &Value) -> Value {
    let p = &i["videoPost"];
    let mut g = json!({"SV":{"class_type":"LoadVideo","inputs":{"file":i["sourceVideo"]}}});
    let source = source_video(&mut g, i);
    combine(&mut g, Value::Null, None, json!(0), i);
    let inputs = g["7"]["inputs"].as_object_mut().unwrap();
    for key in ["images", "frame_rate", "pingpong", "pass_frames", "audio"] {
        inputs.remove(key);
    }
    inputs.insert("video".into(), source);
    stream_models(&mut g, p);
    g["7"]["class_type"] = json!(STREAM_SAVER);
    g
}

/// Streamable chains use the windowed saver; RTX/loop chains keep LoadVideo → GetVideoComponents →
/// chain → combine "7". The imported source stays the baseline either way.
pub(crate) fn compile_enhance(i: &Value) -> Result<Value, String> {
    validate_enhance(i)?;
    if streamable(&i["videoPost"]) {
        return Ok(compile_stream(i));
    }
    let mut g = json!({"SV":{"class_type":"LoadVideo","inputs":{"file":i["sourceVideo"]}}});
    let source = source_video(&mut g, i);
    g["SVC"] = json!({"class_type":"GetVideoComponents","inputs":{"video":source}});
    let (images, audio) = seamless_loop(
        &mut g,
        json!(["SVC", 0]),
        i["frameRate"].clone(),
        Some(json!(["SVC", 1])),
        &i["videoPost"],
    );
    let images = chain(&mut g, images, &i["videoPost"]);
    let fps = i["frameRate"].as_f64().unwrap() * multiplier(&i["videoPost"]) as f64;
    combine(&mut g, images, audio, json!(fps), i);
    Ok(g)
}

/// Model names prepare() must find in object_info for the chain (both recipes); only used fields,
/// so older prerequisite fixtures without the new list stay valid.
pub(crate) fn requirements(p: &Value) -> Vec<(&'static str, Vec<&str>)> {
    let fields = [
        (
            "upscaleModels",
            p["upscaleModel"].as_str().into_iter().collect(),
        ),
        (
            "frameInterpolationModels",
            [&p["frameGeneration"], &p["loop"]]
                .into_iter()
                .filter(|s| s["engine"] == "rife" || s["backend"] == "rife")
                .filter_map(|s| s["model"].as_str())
                .collect(),
        ),
        ("loras", p["derope"]["lora"].as_str().into_iter().collect()),
        (
            "relayVsrModels",
            p["relayVsr"]["model"].as_str().into_iter().collect(),
        ),
        (
            "relayVsrVaes",
            p["relayVsr"]["vae"].as_str().into_iter().collect(),
        ),
    ];
    fields
        .into_iter()
        .filter(|(_, names): &(&str, Vec<&str>)| !names.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post() -> Value {
        json!({"upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors",
               "rtx":{"denoise":"High","upscale":{"mode":"VSR","quality":"Ultra","scale":1.5}},
               "frameGeneration":{"engine":"rife","multiplier":2,"model":"rife_v4.26.safetensors"}})
    }

    #[test]
    fn rtx_stages_require_an_nvidia_installed_backend() {
        use crate::install::Backend;
        let with_rtx = json!({"recipeId": "video-enhance", "videoPost": post()});
        assert!(validate_rtx_hardware(&with_rtx, Some(&Backend::Nvidia)).is_ok());
        for backend in [Backend::Amd, Backend::Cpu] {
            assert!(validate_rtx_hardware(&with_rtx, Some(&backend)).is_err());
        }
        assert!(validate_rtx_hardware(&with_rtx, None).is_err());
        let rife_only = json!({"recipeId": "video-enhance",
            "videoPost": {"upscaleModel":"2x.safetensors","frameGeneration":{"engine":"rife","multiplier":2,"model":"rife_v4.26.safetensors"}}});
        assert!(validate_rtx_hardware(&rife_only, Some(&Backend::Amd)).is_ok());
        let rtx_engine = json!({"recipeId": "video-enhance",
            "videoPost": {"frameGeneration":{"engine":"rtx","multiplier":2,"mode":"HIGH"}}});
        assert!(validate_rtx_hardware(&rtx_engine, Some(&Backend::Amd)).is_err());
    }

    /// The stage table is ONE home for both arms: the refusal word names the key the caller
    /// sent, so a still row's bad block answers with the still's own key.
    #[test]
    fn the_rtx_stage_law_is_one_home_and_names_the_word_the_caller_sent() {
        let good = json!({"denoise":"Ultra","deblur":"High","upscale":{"mode":"VSR","quality":"Ultra","scale":2.0},"chunkFrames":16});
        assert_eq!(validate_rtx(&good, "rtxPost"), Ok(()));
        assert_eq!(validate_rtx(&good, "videoPost.rtx"), Ok(()));
        let still = validate_rtx(&json!({"denoise":"Best"}), "rtxPost")
            .expect_err("a quality word outside the node's tiers refuses");
        assert!(
            still.contains("rtxPost") && !still.contains("videoPost"),
            "{still}"
        );
        let video = validate_rtx(&json!({"denoise":"Best"}), "videoPost.rtx")
            .expect_err("the same table answers the video word");
        assert!(video.contains("videoPost.rtx"), "{video}");
        for bad in [
            json!({}),
            json!([]),
            json!({"upscale": {"mode": "Off", "quality": "Ultra", "scale": 2.0}}),
            json!({"upscale": {"mode": "VSR", "quality": "Ultra", "scale": 4.01}}),
            json!({"upscale": {"mode": "VSR", "quality": "Ultra"}}),
            json!({"chunkFrames": 0}),
            // `useMmap` is a post-block disk tier for whole video batches, never a still dial.
            json!({"useMmap": true}),
        ] {
            assert!(validate_rtx(&bad, "rtxPost").is_err(), "{bad} must refuse");
        }
    }

    /// The still arm is NGX-only by definition: the gate answers with the plan's backend word,
    /// and an unreadable plan is no proof, so it refuses too.
    #[test]
    fn the_still_rtx_gate_names_the_backend_it_read() {
        use crate::install::Backend;
        assert!(validate_rtx_hardware_still(Some(&Backend::Nvidia)).is_ok());
        for backend in [Backend::Amd, Backend::Cpu, Backend::Intel] {
            let problem = validate_rtx_hardware_still(Some(&backend))
                .expect_err("RTX refine runs on the NVIDIA NGX SDK only");
            assert!(
                problem.contains(&format!("'{}'", backend_word(&backend))),
                "the refusal must name the plan's backend word: {problem}"
            );
        }
        let unreadable = validate_rtx_hardware_still(None).expect_err("no plan, no proof, no leg");
        assert!(
            unreadable.contains("cannot read an installed plan"),
            "{unreadable}"
        );
    }

    /// The canvas bound for the node's own `Scale` path: source edges × `scale`, aligned up to
    /// the node's 8-px grid — never more permissive than what the node produces.
    const RTX_SIZES: [((u64, u64, f64), (u64, u64)); 7] = [
        ((960, 544, 2.0), (1920, 1088)),
        ((1152, 672, 1.5), (1728, 1008)),
        ((1920, 1088, 1.35), (2584, 1464)),
        ((768, 1376, 1.05), (808, 1448)),
        ((1024, 576, 2.25), (2304, 1296)),
        ((832, 480, 3.95), (3288, 1896)),
        ((1376, 768, 1.15), (1576, 880)),
    ];

    /// Expected sizes computed with the node pack's own `_aligned_aspect_size` (alignment 8).
    #[test]
    fn processed_size_follows_the_chain_and_the_nodes_alignment() {
        for ((w, h, scale), expected) in RTX_SIZES {
            assert_eq!(
                rtx_scaled_sizes(w, h, scale),
                [expected],
                "{w}x{h} x{scale}"
            );
        }
        let i = |p: Value| json!({"family":"ltx-2","width":960,"height":544,"videoPost":p});
        let rife = json!({"engine":"rife","model":"rife.pth","multiplier":2});
        assert_eq!(
            processed_sizes(&i(json!({"frameGeneration":rife}))),
            [(960, 544)]
        );
        assert_eq!(
            processed_sizes(&i(
                json!({"relayVsr":{"scale":4,"model":"m","vae":"v"},"rtx":{"deblur":"High"}})
            )),
            [(3840, 2176)]
        );
        // An exact tie: the node's pick depends on its set order, both are its results.
        assert_eq!(rtx_scaled_sizes(584, 448, 1.5).len(), 2);
        assert!(processed_sizes(&i(json!({"upscaleModel":"x4.pth"}))).is_empty());
        assert!(processed_sizes(
            &json!({"recipeId":"video-enhance","videoPost":{"rtx":{"deblur":"High"}}})
        )
        .is_empty());
    }

    #[test]
    fn the_rtx_scale_bound_tracks_the_nodes_scale_path() {
        assert_eq!(rtx_result_canvas(1024, 768, 2.0), (2048, 1536));
        assert_eq!(rtx_result_canvas(512, 512, 1.0), (512, 512));
        assert_eq!(rtx_result_canvas(1280, 1280, 4.0), (5120, 5120));
        assert_eq!(rtx_result_canvas(1000, 1000, 1.05), (1056, 1056));
        assert_eq!(rtx_result_canvas(4096, 4096, 4.0), (16384, 16384));
    }

    #[test]
    fn chain_follows_the_owners_post_order_and_multiplies_the_frame_rate() {
        let mut g = json!({});
        let out = chain(&mut g, json!(["6", 0]), &post());
        assert_eq!(out, json!(["PF", 0]));
        assert_eq!(g["PM"]["inputs"]["image"], json!(["6", 0]));
        assert_eq!(g["PR"]["inputs"]["images"], json!(["PM", 0]));
        assert_eq!(g["PR"]["inputs"]["denoise"], true);
        assert_eq!(g["PR"]["inputs"]["deblur"], false);
        assert_eq!(g["PR"]["inputs"]["upscale"], "VSR");
        assert_eq!(g["PR"]["inputs"]["scale"], 1.5);
        assert_eq!(g["PF"]["inputs"]["images"], json!(["PR", 0]));
        assert_eq!(g["PF"]["class_type"], "FrameInterpolate");
        assert_eq!(g["PFL"]["inputs"]["model_name"], "rife_v4.26.safetensors");
        assert_eq!(multiplier(&post()), 2);
        let mut rtx = post();
        rtx["frameGeneration"] = json!({"engine":"rtx","multiplier":3,"mode":"HIGH"});
        rtx.as_object_mut().unwrap().remove("rtx");
        let mut g = json!({});
        assert_eq!(chain(&mut g, json!(["6", 0]), &rtx), json!(["PF", 0]));
        assert_eq!(g["PF"]["class_type"], "DaSiWa_RTX_FrameGeneration");
        assert_eq!(g["PF"]["inputs"]["images"], json!(["PM", 0]));
        assert!(g.get("PR").is_none());
        assert_eq!(multiplier(&json!({"upscaleModel":"x.pth"})), 1);
    }

    fn relay() -> Value {
        json!({"scale":2,"model":"RelayVSR/relayvsr_x2_lightx2v_int8_convrot.safetensors",
               "vae":"relayvsr_flash_vae_x2_fp32.safetensors"})
    }

    #[test]
    fn relay_vsr_runs_the_template_graph_before_rtx_refine_and_frame_generation() {
        let p = json!({"relayVsr":relay(),"rtx":{"deblur":"High"},
            "frameGeneration":{"engine":"rife","multiplier":2,"model":"rife_v4.26.safetensors"}});
        assert!(validate(&p).is_ok());
        let mut g = json!({});
        assert_eq!(chain(&mut g, json!(["6", 0]), &p), json!(["PF", 0]));
        assert_eq!(
            g["RVM"],
            json!({"class_type":"UNETLoader","inputs":{"unet_name":relay()["model"],"weight_dtype":"default"}})
        );
        assert_eq!(
            g["RVC"]["inputs"],
            json!({"model":["RVM",0],"images":["6",0]})
        );
        // Default ON: the sampler pulls the model through the memory saver pass-through.
        assert_eq!(
            g["RVS"],
            json!({"class_type":"DaSiWa_RelayVSRMemorySaver","inputs":{"model":["RVM",0]}})
        );
        assert_eq!(g["RVK"]["inputs"]["model"], json!(["RVS", 0]));
        let k = &g["RVK"]["inputs"];
        assert_eq!(g["RVK"]["class_type"], "KSampler");
        for (key, value) in [
            ("steps", json!(1)),
            ("cfg", json!(1.0)),
            ("sampler_name", json!("euler")),
            ("scheduler", json!("simple")),
            ("denoise", json!(1.0)),
            ("seed", json!(0)),
            ("positive", json!(["RVC", 0])),
            ("negative", json!(["RVC", 0])),
            ("latent_image", json!(["RVC", 1])),
        ] {
            assert_eq!(k[key], value, "{key}");
        }
        assert_eq!(
            g["RVV"]["inputs"]["vae_name"],
            "relayvsr_flash_vae_x2_fp32.safetensors"
        );
        assert_eq!(g["RVD"]["class_type"], "VSRDecode");
        assert_eq!(
            g["RVD"]["inputs"],
            json!({"vae":["RVV",0],"samples":["RVK",0],"images":["6",0],"detail":1.0})
        );
        assert_eq!(g["PR"]["inputs"]["images"], json!(["RVD", 0]));
        assert_eq!(g["PR"]["inputs"]["upscale"], "Off");
        assert!(g.get("PM").is_none());
        let mut detail = relay();
        detail["detail"] = json!(0.6);
        let mut g = json!({});
        assert_eq!(
            chain(&mut g, json!(["6", 0]), &json!({"relayVsr":detail})),
            json!(["RVD", 0])
        );
        assert_eq!(g["RVD"]["inputs"]["detail"], 0.6);
        assert!(streamable(&json!({"relayVsr":relay()})));
        assert!(!streamable(
            &json!({"relayVsr":relay(),"rtx":{"deblur":"Low"}})
        ));
        assert_eq!(
            requirements(&json!({"relayVsr":relay()})),
            vec![
                ("relayVsrModels", vec![relay()["model"].as_str().unwrap()]),
                (
                    "relayVsrVaes",
                    vec!["relayvsr_flash_vae_x2_fp32.safetensors"]
                )
            ]
        );
    }

    #[test]
    fn relay_memory_saver_defaults_on_and_drops_for_older_packs() {
        // Explicitly off: no saver node, the sampler keeps the loader.
        let mut off = relay();
        off["memorySaver"] = json!(false);
        let mut g = json!({});
        chain(&mut g, json!(["6", 0]), &json!({"relayVsr":off}));
        assert!(g.get("RVS").is_none());
        assert_eq!(g["RVK"]["inputs"]["model"], json!(["RVM", 0]));
        // Validation accepts the boolean and rejects everything else.
        let mut ok = relay();
        ok["memorySaver"] = json!(true);
        assert!(validate(&json!({"relayVsr":ok})).is_ok());
        let mut bad = relay();
        bad["memorySaver"] = json!("yes");
        assert!(validate(&json!({"relayVsr":bad})).is_err());
        // Preflight downgrade for node packs older than 0.5.73: drop the node, keep the run.
        let mut g = json!({});
        chain(&mut g, json!(["6", 0]), &json!({"relayVsr":relay()}));
        drop_relay_memory_saver(&mut g);
        assert!(g.get("RVS").is_none());
        assert_eq!(g["RVK"]["inputs"]["model"], json!(["RVM", 0]));
        // The streamed path carries the flag as a node input, default true.
        let enhance = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"clip.mp4","frameRate":24.0,
            "seed":1,"videoPost":{"relayVsr":relay()}});
        let g = compile_enhance(&enhance).unwrap();
        assert_eq!(g["7"]["inputs"]["relay_memory_saver"], true);
        let mut off_stream = enhance.clone();
        off_stream["videoPost"]["relayVsr"]["memorySaver"] = json!(false);
        let g = compile_enhance(&off_stream).unwrap();
        assert_eq!(g["7"]["inputs"]["relay_memory_saver"], false);
    }

    #[test]
    fn relay_vsr_validation_keeps_one_spatial_upscaler_and_exact_values() {
        let with = |extra: Value| {
            let mut p = json!({"relayVsr":relay()});
            for (k, v) in extra.as_object().unwrap() {
                p[k] = v.clone();
            }
            p
        };
        assert!(validate(&with(json!({"rtx":{"denoise":"Low"}}))).is_ok());
        assert!(validate(&with(json!({"loop":{"backend":"rtx","audio":"beat"}}))).is_ok());
        for bad in [
            with(json!({"upscaleModel":"2x.safetensors"})),
            with(json!({"rtx":{"upscale":{"mode":"VSR","quality":"Ultra","scale":2}}})),
            json!({"relayVsr":{"scale":3,"model":"m.safetensors","vae":"v.safetensors"}}),
            json!({"relayVsr":{"scale":2,"model":"../m.safetensors","vae":"v.safetensors"}}),
            json!({"relayVsr":{"scale":2,"model":"m.safetensors"}}),
            json!({"relayVsr":{"scale":2,"model":"m.safetensors","vae":"v.safetensors","detail":1.5}}),
            json!({"relayVsr":{"scale":2,"model":"m.safetensors","vae":"v.safetensors","steps":2}}),
        ] {
            assert!(validate(&bad).is_err(), "{bad}");
        }
        // TVE runs it on an imported clip through the whole-clip path.
        let enhance = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"clip.mp4","frameRate":24.0,
            "seed":1,"videoPost":{"relayVsr":relay()}});
        // Streamable: the bounded saver runs it window by window (no whole-clip IMAGE batch).
        let g = compile_enhance(&enhance).unwrap();
        assert_eq!(g["7"]["class_type"], STREAM_SAVER);
        assert_eq!(g["7"]["inputs"]["relay_model"], json!(["RVM", 0]));
        assert_eq!(g["7"]["inputs"]["relay_vae"], json!(["RVV", 0]));
        assert_eq!(g["7"]["inputs"]["relay_detail"], 1.0);
        assert_eq!(g["7"]["inputs"]["relay_memory_saver"], true);
        assert_eq!(g["RVM"]["inputs"]["unet_name"], relay()["model"]);
        assert!(g.get("RVC").is_none() && g.get("SVC").is_none());
        // With RTX refine it keeps the whole-clip core chain.
        let mut whole = enhance.clone();
        whole["videoPost"]["rtx"] = json!({"deblur":"Low"});
        let g = compile_enhance(&whole).unwrap();
        assert_eq!(g["RVC"]["inputs"]["images"], json!(["SVC", 0]));
        assert_eq!(g["PR"]["inputs"]["images"], json!(["RVD", 0]));
    }

    #[test]
    fn rtx_disk_tier_is_one_request_on_every_node_pack() {
        // #86: Automatic, the 0.3.91 `always` and the legacy boolean all reach the refiner as `auto` (the node
        // logs the fallback); RTX Frame Generation only ever had the boolean. An older backend gets `use_mmap`.
        let post = |extra: Value| {
            let mut p = json!({"rtx":{"denoise":"Low"},
                "frameGeneration":{"engine":"rtx","multiplier":2,"mode":"HIGH"}});
            p.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            p
        };
        for request in [
            json!({"diskOutput":"auto"}),
            json!({"diskOutput":"always","useMmap":true}),
            json!({"useMmap":true}),
        ] {
            let mut g = json!({});
            chain(&mut g, json!(["6", 0]), &post(request.clone()));
            assert_eq!(g["PR"]["inputs"]["disk_output"], "auto", "{request}");
            assert!(g["PR"]["inputs"].get("use_mmap").is_none(), "{request}");
            assert_eq!(g["PF"]["inputs"]["use_mmap"], true, "{request}");
            assert!(g["PF"]["inputs"].get("disk_output").is_none(), "{request}");
            legacy_disk_output(&mut g);
            assert!(g["PR"]["inputs"].get("disk_output").is_none(), "{request}");
            assert_eq!(g["PR"]["inputs"]["use_mmap"], true, "{request}");
        }
        let mut g = json!({});
        chain(&mut g, json!(["6", 0]), &post(json!({"diskOutput":"off"})));
        legacy_disk_output(&mut g);
        assert!(g["PR"]["inputs"].get("disk_output").is_none());
        assert!(g["PR"]["inputs"].get("use_mmap").is_none());
        assert!(g["PF"]["inputs"].get("use_mmap").is_none());
        assert!(validate(&json!({"rtx":{"denoise":"Low"},"diskOutput":"maybe"})).is_err());
        assert!(validate(&json!({"rtx":{"denoise":"Low"},"diskOutput":"auto"})).is_ok());
    }

    #[test]
    fn rtx_refine_without_upscale_turns_the_stage_off() {
        let mut g = json!({});
        chain(&mut g, json!(["6", 0]), &json!({"rtx":{"deblur":"Low"}}));
        assert_eq!(g["PR"]["inputs"]["upscale"], "Off");
        assert_eq!(g["PR"]["inputs"]["deblur"], true);
        assert_eq!(g["PR"]["inputs"]["deblur_quality"], "Low");
        assert_eq!(g["PR"]["inputs"]["denoise"], false);
    }

    #[test]
    fn rtx_memory_options_reach_the_nodes_only_when_selected() {
        let mut g = json!({});
        chain(&mut g, json!(["6", 0]), &json!({"rtx":{"denoise":"Low"}}));
        assert!(g["PR"]["inputs"].get("use_mmap").is_none());
        assert!(g["PR"]["inputs"].get("disk_output").is_none());
        assert!(g["PR"]["inputs"].get("chunk_frames").is_none());
        let p = json!({"useMmap":true,
            "rtx":{"denoise":"Low","chunkFrames":8},
            "frameGeneration":{"engine":"rtx","multiplier":2,"mode":"HIGH"}});
        let mut g = json!({});
        chain(&mut g, json!(["6", 0]), &p);
        assert_eq!(g["PR"]["inputs"]["disk_output"], "auto");
        assert_eq!(g["PR"]["inputs"]["chunking"], true);
        assert_eq!(g["PR"]["inputs"]["chunk_frames"], 8);
        assert_eq!(g["PF"]["inputs"]["use_mmap"], true);
        assert!(validate(&p).is_ok());
        for bad in [
            json!({"rtx":{"denoise":"Low","chunkFrames":0}}),
            json!({"rtx":{"denoise":"Low","chunkFrames":1025}}),
            json!({"useMmap":"yes","rtx":{"denoise":"Low"}}),
        ] {
            assert!(validate(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn validation_rejects_empty_unknown_and_out_of_range_stages() {
        assert!(validate(&post()).is_ok());
        for bad in [
            json!({}),
            json!({"extra":1}),
            json!({"upscaleModel":"../x.pth"}),
            json!({"rtx":{}}),
            json!({"rtx":{"denoise":"Best"}}),
            json!({"rtx":{"upscale":{"mode":"VSR","quality":"Ultra","scale":4.5}}}),
            json!({"rtx":{"upscale":{"mode":"Bilinear","quality":"Ultra","scale":2}}}),
            json!({"frameGeneration":{"engine":"rtx","multiplier":1,"mode":"HIGH"}}),
            json!({"frameGeneration":{"engine":"rtx","multiplier":2,"mode":"BEST"}}),
            json!({"frameGeneration":{"engine":"rife","multiplier":2}}),
            json!({"frameGeneration":{"engine":"rife","multiplier":17,"model":"rife.safetensors"}}),
            json!({"frameGeneration":{"engine":"other","multiplier":2}}),
            json!({"loop":{"backend":"rife","model":"rife49.pth","audio":"crossfade"}}),
            json!({"loop":{"backend":"rife","audio":"beat"}}),
            json!({"loop":{"backend":"rtx","audio":"stretch"}}),
        ] {
            assert!(validate(&bad).is_err(), "{bad}");
        }
        assert!(validate(
            &json!({"loop":{"backend":"rife","model":"rife_v4.26.SafeTensors","audio":"beat"}})
        )
        .is_ok());
    }

    #[test]
    fn a_source_range_slices_the_input_in_both_graph_shapes_and_is_validated() {
        let output = json!({"codec":"AV1","container":"MKV","bitDepth":"10-bit","quality":18,"audioCodec":"Opus","audioBitrate":"128k","saveFirstFrame":false,"saveLastFrame":false});
        let range = json!({"start":2.0,"duration":6.5});
        let slice = json!({"class_type":"Video Slice","inputs":{"video":["SV",0],"start_time":2.0,"duration":6.5,"strict_duration":false}});
        // Streamed chain: the windowed saver reads the slice, so only that part is decoded.
        let streamed = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"deas-input-1.mp4","frameRate":24,"seed":7,
            "videoPost":{"upscaleModel":"4x.safetensors"},"output":output,"sourceRange":range});
        let g = compile_enhance(&streamed).unwrap();
        assert_eq!(g["SVT"], slice);
        assert_eq!(g["7"]["inputs"]["video"], json!(["SVT", 0]));
        // Whole-clip chain: GetVideoComponents (images and audio) reads the slice.
        let batch = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"deas-input-1.mp4","frameRate":24,"seed":7,
            "videoPost":post(),"output":output,"sourceRange":range});
        let g = compile_enhance(&batch).unwrap();
        assert_eq!(g["SVT"], slice);
        assert_eq!(g["SVC"]["inputs"]["video"], json!(["SVT", 0]));
        // Without a range nothing changes.
        let mut whole = streamed.clone();
        whole.as_object_mut().unwrap().remove("sourceRange");
        let g = compile_enhance(&whole).unwrap();
        assert!(g.get("SVT").is_none());
        assert_eq!(g["7"]["inputs"]["video"], json!(["SV", 0]));
        for bad in [
            json!({"start":-1.0,"duration":2.0}),
            json!({"start":0.0,"duration":0.0}),
            json!({"start":0.0}),
            json!({"start":0.0,"duration":2.0,"extra":1}),
            json!({"start":0.0,"duration":86_401.0}),
            json!("0-2"),
        ] {
            let mut i = streamed.clone();
            i["sourceRange"] = bad.clone();
            assert!(compile_enhance(&i).is_err(), "{bad}");
        }
    }

    #[test]
    fn enhance_loads_the_source_and_keeps_its_audio() {
        let i = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"deas-input-1.mp4","frameRate":24,"seed":7,
            "videoPost":post(),"output":{"codec":"AV1","container":"MKV","bitDepth":"10-bit","quality":18,"audioCodec":"Opus","audioBitrate":"128k","saveFirstFrame":false,"saveLastFrame":false}});
        let g = compile_enhance(&i).unwrap();
        assert_eq!(g["SV"]["inputs"]["file"], "deas-input-1.mp4");
        assert_eq!(g["PM"]["inputs"]["image"], json!(["SVC", 0]));
        assert_eq!(g["7"]["inputs"]["images"], json!(["PF", 0]));
        assert_eq!(g["7"]["inputs"]["audio"], json!(["SVC", 1]));
        assert_eq!(g["7"]["inputs"]["frame_rate"], 48.0);
        assert_eq!(g["7"]["inputs"]["codec"], "AV1");
        assert_eq!(g["7"]["inputs"]["filename_prefix"], "raw/tve/DEAS");
        assert!(g.get("B7").is_none());
        let names: Vec<_> = requirements(&i["videoPost"]);
        assert!(names.contains(&("upscaleModels", vec!["2x-AnimeSharpV4_RCAN.safetensors"])));
        assert!(names.contains(&("frameInterpolationModels", vec!["rife_v4.26.safetensors"])));
        // TVE has no baseline gate: the loop takes the source audio and feeds saver 7 directly.
        let mut looped = i.clone();
        looped["videoPost"]["loop"] =
            json!({"backend":"rife","model":"rife_v4.27.safetensors","audio":"crossfade"});
        let g = compile_enhance(&looped).unwrap();
        assert_eq!(g["LP"]["inputs"]["images"], json!(["SVC", 0]));
        assert_eq!(g["LP"]["inputs"]["audio"], json!(["SVC", 1]));
        assert_eq!(g["LP"]["inputs"]["frame_rate"], 24);
        assert_eq!(g["PM"]["inputs"]["image"], json!(["LP", 0]));
        assert_eq!(g["7"]["inputs"]["audio"], json!(["LP", 1]));
        assert_eq!(
            requirements(&looped["videoPost"])[1],
            (
                "frameInterpolationModels",
                vec!["rife_v4.26.safetensors", "rife_v4.27.safetensors"]
            )
        );
        for (key, value) in [
            ("sourceVideo", json!("sub/clip.mp4")),
            ("frameRate", json!(0)),
            ("videoPost", json!({})),
            ("extra", json!(1)),
        ] {
            let mut bad = i.clone();
            bad[key] = value;
            assert!(compile_enhance(&bad).is_err(), "{key}");
        }
    }

    #[test]
    fn upscale_and_rife_chains_stream_windows_instead_of_one_whole_clip_batch() {
        let output = json!({"codec":"AV1","container":"MKV","bitDepth":"10-bit","quality":18,"audioCodec":"Opus","audioBitrate":"128k","saveFirstFrame":false,"saveLastFrame":false});
        let i = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"deas-input-1.mp4","frameRate":60,"seed":7,
            "videoPost":{"upscaleModel":"4x.safetensors"},"output":output});
        let g = compile_enhance(&i).unwrap();
        // No whole-clip decode and no whole-batch ImageUpscaleWithModel (issue: 82 GiB requested for a 1-minute clip).
        for node in ["SVC", "PM", "PF"] {
            assert!(g.get(node).is_none(), "{node}");
        }
        let saver = &g["7"];
        assert_eq!(saver["class_type"], STREAM_SAVER);
        assert_eq!(saver["inputs"]["video"], json!(["SV", 0]));
        assert_eq!(saver["inputs"]["upscale_model"], json!(["PU", 0]));
        assert_eq!(g["PU"]["inputs"]["model_name"], "4x.safetensors");
        for key in [
            "images",
            "frame_rate",
            "audio",
            "pingpong",
            "pass_frames",
            "interp_model",
            "multiplier",
        ] {
            assert!(saver["inputs"].get(key).is_none(), "{key}");
        }
        assert_eq!(saver["inputs"]["codec"], "AV1");
        assert_eq!(saver["inputs"]["filename_prefix"], "raw/tve/DEAS");
        let mut rife = i.clone();
        rife["videoPost"]["frameGeneration"] =
            json!({"engine":"rife","multiplier":2,"model":"rife_v4.26.safetensors"});
        let g = compile_enhance(&rife).unwrap();
        assert_eq!(g["7"]["inputs"]["interp_model"], json!(["PFL", 0]));
        assert_eq!(g["7"]["inputs"]["multiplier"], 2);
        assert_eq!(g["PFL"]["inputs"]["model_name"], "rife_v4.26.safetensors");
        let mut rife_only = rife.clone();
        rife_only["videoPost"]
            .as_object_mut()
            .unwrap()
            .remove("upscaleModel");
        let g = compile_enhance(&rife_only).unwrap();
        assert!(g.get("PU").is_none() && g["7"]["inputs"].get("upscale_model").is_none());
        // Whole-clip stages keep the batch chain.
        for extra in [
            json!({"rtx":{"denoise":"High"}}),
            json!({"frameGeneration":{"engine":"rtx","multiplier":2,"mode":"HIGH"}}),
            json!({"loop":{"backend":"rife","model":"rife_v4.27.safetensors","audio":"crossfade"}}),
        ] {
            let mut whole = i.clone();
            for (k, v) in extra.as_object().unwrap() {
                whole["videoPost"][k] = v.clone();
            }
            let g = compile_enhance(&whole).unwrap();
            assert_eq!(
                g["7"]["class_type"], "DaSiWa_EnhancedVideoCombine",
                "{extra}"
            );
        }
    }
}
