//! H3 face refinement: SAM3.1 tracks faces per shot, the bundled `DEAS_H3FaceRefine` adapter
//! re-samples each face in a square 768 crop with the graph's own H3 sampler and stitches it back.
//! Used standalone on an existing video (`h3-face-refine`) and chained after H3 generation
//! (`faceRefine` on a video or H3 image intent). Both save the unrefined baseline `B7` first.
//! The standalone recipe reads, refines and encodes the source in memory-bounded frame windows
//! (`DEAS_SourceVideoStreamSave` / `DEAS_H3FaceRefineStreamSave`), so any length fits in RAM.
use crate::jobs::{comfy_model_name, model_name, safe_output_prefix};
use serde_json::{json, Value};

/// Refinement nodes no other recipe list already admits into the backend allowlist
/// (the frontend `faceRefineNodes` additionally checks the shared gate/loader/SAM nodes).
pub(crate) const ALLOW_NODES: [&str; 8] = [
    "DEAS_H3FaceRefine",
    "MiniMaxH3ImageToVideo",
    "SplitSigmasDenoise",
    "DEAS_SourceVideoStreamSave",
    "DEAS_H3FaceRefineStreamSave",
    REFINE_SAVER,
    PREVIEW_NODE,
    crate::jobs_derope::SOURCE_NODE,
];
/// Refines the decoded frames of a generation and encodes them without a second full-length copy.
pub(crate) const REFINE_SAVER: &str = "DEAS_H3FaceRefineSave";
/// Contact sheet of the faces a standalone refinement would find (`h3-face-tracks`).
pub(crate) const PREVIEW_NODE: &str = "DEAS_H3FacePreview";
/// Chunked savers of the standalone recipe (the generation chain keeps `DEAS_H3FaceRefine`).
pub(crate) const STREAM_NODES: [&str; 2] =
    ["DEAS_SourceVideoStreamSave", "DEAS_H3FaceRefineStreamSave"];
const BLOCK: [&str; 11] = [
    "samCheckpoint",
    "prompt",
    "threshold",
    "maxObjects",
    "detectInterval",
    "sceneThreshold",
    "denoise",
    "cropFactor",
    "feather",
    "minFace",
    "subjects",
];
const RECIPE: [&str; 20] = [
    "recipeId",
    "version",
    "family",
    "model",
    "textEncoder",
    "vae",
    "audioVae",
    "sourceVideo",
    "startSeconds",
    "durationSeconds",
    "seed",
    "steps",
    "sampler",
    "scheduler",
    "shiftVideo",
    "shiftAudio",
    "faceRefine",
    "outputPrefix",
    "output",
    "skip",
];
/// `skip` limits: a preview lists at most 128 faces; a box every 12 frames covers hours of video.
const SKIP_ROWS: usize = 256;
const SKIP_BOXES: usize = 100_000;

fn finite(v: &Value, min: f64, max: f64) -> bool {
    v.as_f64()
        .is_some_and(|n| n.is_finite() && (min..=max).contains(&n))
}

pub(crate) fn is_face_refine(i: &Value) -> bool {
    i["recipeId"] == "h3-face-refine"
}

pub(crate) fn is_face_tracks(i: &Value) -> bool {
    i["recipeId"] == "h3-face-tracks"
}

/// Faces and shots left out in the face preview, in frames of the whole source:
/// `{shots: [[first, end]], tracks: [[[frame, left, top, right, bottom], ...]]}`.
fn valid_skip(s: &Value) -> bool {
    fn row(v: &Value, length: usize) -> bool {
        v.as_array().is_some_and(|a| {
            a.len() == length
                && a.iter().all(|n| {
                    n.as_f64()
                        .is_some_and(|n| n.is_finite() && (0.0..=1e9).contains(&n))
                })
        })
    }
    let rows = |key: &str| {
        s.get(key).map_or(Some(&[][..]), |v| {
            v.as_array()
                .map(Vec::as_slice)
                .filter(|a| a.len() <= SKIP_ROWS)
        })
    };
    let (Some(o), Some(shots), Some(tracks)) = (s.as_object(), rows("shots"), rows("tracks"))
    else {
        return false;
    };
    o.keys().all(|k| k == "shots" || k == "tracks")
        && shots.len() + tracks.len() > 0
        && shots
            .iter()
            .all(|r| row(r, 2) && r[0].as_f64() < r[1].as_f64())
        && tracks.iter().all(|t| {
            t.as_array()
                .is_some_and(|t| !t.is_empty() && t.iter().all(|r| row(r, 5)))
        })
        && tracks
            .iter()
            .filter_map(Value::as_array)
            .map(Vec::len)
            .sum::<usize>()
            <= SKIP_BOXES
}

/// The `faceRefine` block, shared by the standalone recipe and the generation chain.
pub(crate) fn validate(f: &Value) -> Result<(), String> {
    let o = f.as_object().ok_or("faceRefine must be an object")?;
    let ok = o.keys().all(|k| BLOCK.contains(&k.as_str()))
        && BLOCK
            .iter()
            .filter(|k| !["sceneThreshold", "minFace", "subjects"].contains(*k))
            .all(|k| o.contains_key(*k))
        && f["samCheckpoint"].as_str().is_some_and(comfy_model_name)
        && f["prompt"]
            .as_str()
            .is_some_and(|p| p.len() <= 16384)
        && finite(&f["threshold"], 0.0, 1.0)
        && f["maxObjects"].as_u64().is_some_and(|n| (1..=64).contains(&n))
        // Core io.Int's default upper bound is signed 32-bit.
        && f["detectInterval"]
            .as_u64()
            .is_some_and(|n| (1..=2_147_483_647).contains(&n))
        && f.get("sceneThreshold")
            .is_none_or(|v| finite(v, f64::MIN_POSITIVE, 1.0))
        && f["denoise"].as_f64().is_some_and(|n| n > 0.0 && n <= 1.0)
        && finite(&f["cropFactor"], 1.2, 8.0)
        && f["feather"].as_u64().is_some_and(|n| n <= 256)
        && f.get("minFace")
            .is_none_or(|n| n.as_u64().is_some_and(|n| n <= 4096))
        && f.get("subjects")
            .is_none_or(|s| s == "all" || s == "primary");
    if ok {
        Ok(())
    } else {
        Err("Invalid faceRefine block".into())
    }
}

/// Adds SAM tracking, the H3 conditioning and the refine adapter behind the baseline gate.
/// Expects house H3 ids `AV`/`N`/`Q`/`Z` and explicit CLIP/VAE links; returns refined images.
/// `refs` are the generation's REF2VA reference pictures (input-relative files, in the Director's
/// `<Picture N>` order): the face pass sees them too, so a refined face keeps its identity.
#[allow(clippy::too_many_arguments)]
pub(crate) fn insert(
    g: &mut Value,
    images: Value,
    audio: Option<Value>,
    fps: Value,
    model: Value,
    f: &Value,
    clip_vae: (Value, Value),
    refs: &[Value],
) -> Value {
    g["FRS"] =
        json!({"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":f["samCheckpoint"]}});
    g["FRT"] = json!({"class_type":"CLIPTextEncode","inputs":{"clip":["FRS",1],"text":"face"}});
    // Guides/keyframes belong to the generation canvas; reference pictures carry identity only.
    if refs.is_empty() {
        g["FRC"] = json!({"class_type":"MiniMaxH3ImageToVideo","inputs":{"clip":clip_vae.0,"vae":clip_vae.1,"prompt":f["prompt"],"width":768,"height":768,"length":5}});
    } else {
        let mut inputs = json!({"clip":clip_vae.0,"vae":clip_vae.1,"prompt":f["prompt"],"width":768,"height":768,"length":5,"ref_image_size":"match"});
        for (n, image) in refs.iter().enumerate() {
            let id = format!("FRI{n}");
            g[&id] = json!({"class_type":"LoadImage","inputs":{"image":image}});
            inputs[format!("ref_images.ref_image_{n}")] = json!([id, 0]);
        }
        g["FRC"] = json!({"class_type":"MiniMaxH3ReferenceToVideo","inputs":inputs});
    }
    g["FRG"] =
        json!({"class_type":"BasicGuider","inputs":{"model":model,"conditioning":["FRC",0]}});
    let mut inputs = json!({
        "images":images,"fps":fps,"sam_model":["FRS",0],"sam_conditioning":["FRT",0],
        "detection_threshold":f["threshold"],"max_objects":f["maxObjects"],"detect_interval":f["detectInterval"],
        "scene_threshold":f.get("sceneThreshold").cloned().unwrap_or(json!(0.0)),
        "noise":["N",0],"guider":["FRG",0],"sampler":["Q",0],"sigmas":["Z",0],"vae":clip_vae.1,
        "crop_factor":f["cropFactor"],"feather":f["feather"],
    });
    if g["Z"]["class_type"] == "BasicScheduler" {
        // The adapter builds each face's schedule as BasicScheduler(steps, denoise) does on the
        // same model and scheduler, with the strength lowered for large faces; a split of the
        // generation schedule started at sigma ~0.77 for strength 0.3 at shift 10 and redrew
        // every face. `sigmas` stays wired (required input) and is unused in this mode.
        inputs["strength"] = f["denoise"].clone();
        inputs["steps"] = g["Z"]["inputs"]["steps"].clone();
        inputs["scheduler"] = g["Z"]["inputs"]["scheduler"].clone();
    } else {
        inputs["sigmas"] = legacy_sigmas(g, audio.is_none(), f);
    }
    if let Some(n) = f.get("minFace") {
        inputs["min_face"] = n.clone();
    }
    if let Some(s) = f.get("subjects") {
        inputs["subjects"] = s.clone();
    }
    if let Some(a) = audio {
        inputs["audio"] = a;
        inputs["audio_vae"] = json!(["AV", 0]);
    }
    g["FR"] = json!({"class_type":"DEAS_H3FaceRefine","inputs":inputs});
    json!(["FR", 0])
}

/// Distilled checkpoints sample their own stored schedule node (no scheduler to rebuild): the
/// face pass keeps splitting that schedule, with at least 2 executed steps.
fn legacy_sigmas(g: &mut Value, still: bool, f: &Value) -> Value {
    // SplitSigmasDenoise runs round(steps × strength) steps: a short (distilled) schedule at a low
    // strength runs 1 or even 0. Keep the strength but give refine its own schedule with >= 2 steps.
    let strength = f["denoise"].as_f64().unwrap_or(1.0);
    let steps = g["Z"]["inputs"]["steps"].as_f64().unwrap_or(0.0);
    // A still i2i scheduler already starts at generation denoise; face strength cuts a full schedule.
    let truncated = still
        && g["Z"]["inputs"]["denoise"]
            .as_f64()
            .is_some_and(|d| d < 1.0);
    let sigmas = if truncated || (steps > 0.0 && steps * strength < 1.5) {
        g["FRB"] = g["Z"].clone();
        g["FRB"]["inputs"]["steps"] = json!((2.0 / strength).ceil().max(steps) as u64);
        if truncated {
            g["FRB"]["inputs"]["denoise"] = json!(1.0);
        }
        json!(["FRB", 0])
    } else {
        json!(["Z", 0])
    };
    g["FRZ"] = json!({"class_type":"SplitSigmasDenoise","inputs":{"sigmas":sigmas,"denoise":f["denoise"]}});
    json!(["FRZ", 1])
}

/// A house saver turned into a chunked one that reads its frames and sound from the source video.
fn source_saver(
    mut saver: Value,
    class: &str,
    start: Value,
    duration: Value,
    max_objects: u64,
) -> Value {
    saver["class_type"] = json!(class);
    let inputs = saver["inputs"].as_object_mut().unwrap();
    for key in ["images", "frame_rate", "pingpong", "pass_frames", "audio"] {
        inputs.remove(key);
    }
    inputs.insert("video".into(), json!(["2", 0]));
    inputs.insert("start_seconds".into(), start);
    inputs.insert("duration_seconds".into(), duration);
    inputs.insert("max_objects".into(), json!(max_objects));
    saver
}

/// `B7`: the source video `2` re-encoded window by window with the settings of saver `7`.
pub(crate) fn source_baseline(
    g: &mut Value,
    i: &Value,
    start: Value,
    duration: Value,
    max_objects: u64,
) {
    crate::jobs_video::baseline_combine(g, Value::Null, None, json!(24), i);
    let saver = g["B7"].clone();
    g["B7"] = source_saver(saver, STREAM_NODES[0], start, duration, max_objects);
}

/// Standalone refinement of an existing (H3-rate) video in the input folder.
pub(crate) fn compile(i: &Value) -> Result<Value, String> {
    let o = i.as_object().ok_or("Invalid h3-face-refine intent")?;
    let family = i["family"].as_str().unwrap_or_default();
    let names = [&i["model"], &i["textEncoder"], &i["vae"], &i["audioVae"]];
    let ok = o.keys().all(|k| RECIPE.contains(&k.as_str()))
        && RECIPE[..17].iter().all(|k| o.contains_key(*k))
        && i["version"].as_u64() == Some(1)
        && ["minimax-h3", "minimax-h3-hyperflow"].contains(&family)
        && names
            .iter()
            .all(|n| n.as_str().is_some_and(comfy_model_name))
        && i["sourceVideo"]
            .as_str()
            .is_some_and(|s| model_name(s) && !s.contains(['/', '[', ']']))
        && finite(&i["startSeconds"], 0.0, f64::MAX)
        && i["durationSeconds"].as_f64().is_some_and(|n| {
            n.is_finite() && (n > 0.0 || (n == 0.0 && i["startSeconds"].as_f64() == Some(0.0)))
        })
        && i["seed"].as_u64().is_some()
        && i["steps"].as_u64().is_some_and(|n| (1..=200).contains(&n))
        && [&i["sampler"], &i["scheduler"]]
            .iter()
            .all(|s| s.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 64))
        && finite(&i["shiftVideo"], 0.01, 100.0)
        && finite(&i["shiftAudio"], 0.01, 100.0)
        && i.get("outputPrefix")
            .is_none_or(|p| p.as_str().is_some_and(safe_output_prefix))
        && i.get("output").is_none_or(crate::jobs_video::valid_output)
        && i.get("skip").is_none_or(valid_skip);
    if !ok {
        return Err("Invalid h3-face-refine intent".into());
    }
    validate(&i["faceRefine"])?;
    let mut g = json!({
        "1":crate::jobs_video::unet_loader(family, &i["model"]),
        "C":crate::jobs::clip_loader(&i["textEncoder"], &json!("minimax")),
        "V":{"class_type":"VAELoader","inputs":{"vae_name":i["vae"]}},
        "AV":{"class_type":"VAELoader","inputs":{"vae_name":i["audioVae"]}},
        "N":{"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}},
        "Q":{"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}},
        "2":{"class_type":"LoadVideo","inputs":{"file":i["sourceVideo"]}},
    });
    let model = crate::jobs_video::h3_schedule(
        &mut g,
        json!(["1", 0]),
        family,
        i,
        &i["shiftVideo"],
        &i["shiftAudio"],
    );
    // The refine wiring (SAM, conditioning, guider, sigmas) is the chain's; only its frames,
    // soundtrack and saving move into the chunked saver, which reads them window by window.
    insert(
        &mut g,
        json!(["2", 0]),
        Some(json!(["2", 0])),
        json!(24),
        model,
        &i["faceRefine"],
        (json!(["C", 0]), json!(["V", 0])),
        &[],
    );
    let refine = g.as_object_mut().unwrap().remove("FR").unwrap()["inputs"].clone();
    crate::jobs_video::combine(&mut g, Value::Null, None, json!(24), i);
    let faces = i["faceRefine"]["maxObjects"].as_u64().unwrap_or(1);
    source_baseline(
        &mut g,
        i,
        i["startSeconds"].clone(),
        i["durationSeconds"].clone(),
        faces,
    );
    let saver = g["7"].clone();
    g["7"] = source_saver(
        saver,
        STREAM_NODES[1],
        i["startSeconds"].clone(),
        i["durationSeconds"].clone(),
        faces,
    );
    let inputs = g["7"]["inputs"].as_object_mut().unwrap();
    for (key, value) in refine.as_object().unwrap() {
        if !["images", "fps", "audio", "max_objects"].contains(&key.as_str()) {
            inputs.insert(key.clone(), value.clone());
        }
    }
    // Baseline-first: the saver loads the refine models only after B7's file exists.
    inputs.insert("baseline".into(), json!(["B7", 1]));
    if let Some(skip) = i.get("skip") {
        inputs.insert("skip".into(), json!(skip.to_string()));
    }
    Ok(g)
}

/// Read-only face preview of an existing video: the refinement's own detection settings on the whole
/// source, one contact sheet. The face list travels in the PNG (`deas_face_tracks`).
pub(crate) fn compile_tracks(i: &Value) -> Result<Value, String> {
    const FIELDS: [&str; 8] = [
        "recipeId",
        "version",
        "samCheckpoint",
        "sourceVideo",
        "threshold",
        "maxObjects",
        "detectInterval",
        "outputPrefix",
    ];
    let ok = i.as_object().is_some_and(|o| {
        FIELDS.iter().all(|k| o.contains_key(*k))
            && o.keys()
                .all(|k| FIELDS.contains(&k.as_str()) || k == "sceneThreshold")
    }) && i["version"].as_u64() == Some(1)
        && i["samCheckpoint"].as_str().is_some_and(comfy_model_name)
        && i["sourceVideo"]
            .as_str()
            .is_some_and(|s| model_name(s) && !s.contains(['/', '[', ']']))
        && i["outputPrefix"].as_str().is_some_and(safe_output_prefix)
        && finite(&i["threshold"], 0.0, 1.0)
        && i["maxObjects"]
            .as_u64()
            .is_some_and(|n| (1..=64).contains(&n))
        && i["detectInterval"]
            .as_u64()
            .is_some_and(|n| (1..=2_147_483_647).contains(&n))
        && i.get("sceneThreshold")
            .is_none_or(|v| finite(v, f64::MIN_POSITIVE, 1.0));
    if !ok {
        return Err("Invalid h3-face-tracks intent".into());
    }
    Ok(json!({
        "2":{"class_type":"LoadVideo","inputs":{"file":i["sourceVideo"]}},
        "FRS":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":i["samCheckpoint"]}},
        // The refinement's own prompt (`insert`): another one would find other faces.
        "FRT":{"class_type":"CLIPTextEncode","inputs":{"clip":["FRS",1],"text":"face"}},
        "7":{"class_type":PREVIEW_NODE,"inputs":{"video":["2",0],"sam_model":["FRS",0],"sam_conditioning":["FRT",0],
            "detection_threshold":i["threshold"],"max_objects":i["maxObjects"],"detect_interval":i["detectInterval"],
            "scene_threshold":i.get("sceneThreshold").cloned().unwrap_or(json!(0.0)),"filename_prefix":i["outputPrefix"]}},
    }))
}

/// At prepare, on a backend that has the node: the processed product of a generation whose last stage
/// is the face refinement is refined and encoded in one node (`REFINE_SAVER`), so the refined clip
/// never exists as a second full-length frame batch. Compiled graphs stay as they are. A Continuity
/// capture keeps the plain saver, whose wiring the node pack checks.
pub(crate) fn save_without_copy(g: &mut Value, intent: &Value) {
    let animated = |saver: &Value| {
        matches!(
            saver["inputs"]["container"].as_str(),
            Some("Animated WebP" | "Animated AVIF")
        )
    };
    if g["FR"]["class_type"] != "DEAS_H3FaceRefine"
        || g["FR"]["inputs"].get("still_image").is_some()
        || g["7"]["class_type"] != "DaSiWa_EnhancedVideoCombine"
        || g["7"]["inputs"]["images"] != json!(["PG", 0])
        || g["PG"]["inputs"]["image"] != json!(["FR", 0])
        || g["PG"]["inputs"].get("audio").is_some()
        || g["7"]["inputs"]["audio"] != g["FR"]["inputs"]["audio"]
        || animated(&g["7"])
        || intent["h3"]["continuity"]["capture"] == true
    {
        return;
    }
    let nodes = g.as_object_mut().expect("indexed above");
    let refine = nodes.remove("FR").expect("checked above");
    nodes.remove("PG");
    let saver = nodes.get_mut("7").expect("checked above");
    saver["class_type"] = json!(REFINE_SAVER);
    let inputs = saver["inputs"].as_object_mut().expect("compiled saver");
    for key in ["images", "pingpong", "pass_frames"] {
        inputs.remove(key);
    }
    for (key, value) in refine["inputs"].as_object().expect("compiled refine") {
        inputs.insert(key.clone(), value.clone());
    }
    inputs.insert("baseline".into(), json!(["B7", 1]));
}

/// Baseline-first: the refine chain sits behind the gate's lazy input, after `B7` is encoded.
pub(crate) fn gate(g: &mut Value, images: Value) {
    g["PG"] = json!({"class_type":"DEAS_VideoPostprocessGate","inputs":{"baseline":["B7",1],"image":images}});
}

pub(crate) fn requirements(i: &Value) -> Vec<(&'static str, Vec<&str>)> {
    fn s(v: &Value) -> &str {
        v.as_str().unwrap_or_default()
    }
    if is_face_tracks(i) {
        return vec![
            ("checkpoints", vec![s(&i["samCheckpoint"])]),
            ("videos", vec![s(&i["sourceVideo"])]),
        ];
    }
    let model = s(&i["model"]);
    let gguf = crate::jobs::is_gguf(model);
    vec![
        ("diffusionModels", if gguf { vec![] } else { vec![model] }),
        (
            "ggufDiffusionModels",
            if gguf { vec![model] } else { vec![] },
        ),
        ("textEncoders", vec![s(&i["textEncoder"])]),
        ("clipTypes", vec!["minimax"]),
        ("vaes", vec![s(&i["vae"]), s(&i["audioVae"])]),
        ("checkpoints", vec![s(&i["faceRefine"]["samCheckpoint"])]),
        ("videos", vec![s(&i["sourceVideo"])]),
    ]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn block() -> Value {
        json!({"samCheckpoint":"SAM3/sam3.1_multiplex_fp16.safetensors","prompt":"a detailed face","threshold":0.5,
            "maxObjects":4,"detectInterval":1,"denoise":0.35,"cropFactor":2.5,"feather":6})
    }
    fn intent() -> Value {
        json!({"recipeId":"h3-face-refine","version":1,"family":"minimax-h3","model":"MiniMaxH3/h3.safetensors",
            "textEncoder":"qwen3vl_32b_minimax_h3_int4_convrot.safetensors","vae":"MiniMaxH3/video_vae.safetensors",
            "audioVae":"MiniMaxH3/audio_vae.safetensors","sourceVideo":"take.mp4","startSeconds":0.0,"durationSeconds":5.0,
            "seed":7,"steps":30,"sampler":"euler","scheduler":"simple","shiftVideo":12.0,"shiftAudio":3.0,"faceRefine":block()})
    }

    #[test]
    fn insert_uses_explicit_clip_vae_without_changing_video_defaults() {
        let mut g = json!({"Z":{"class_type":"BasicScheduler","inputs":{"model":["SS",0],"scheduler":"simple","steps":8,"denoise":1.0}}});
        insert(
            &mut g,
            json!(["F", 0]),
            None,
            json!(24),
            json!(["SS", 0]),
            &block(),
            (json!(["custom_clip", 2]), json!(["custom_vae", 3])),
            &[],
        );
        assert_eq!(g["FRC"]["inputs"]["clip"], json!(["custom_clip", 2]));
        assert_eq!(g["FRC"]["inputs"]["vae"], json!(["custom_vae", 3]));
        assert_eq!(g["FR"]["inputs"]["vae"], json!(["custom_vae", 3]));
        let video = compile(&intent()).unwrap();
        assert!(video["7"]["inputs"].get("still_image").is_none());
        assert_eq!(video["7"]["inputs"]["vae"], json!(["V", 0]));
        assert_eq!(video["FRC"]["inputs"]["clip"], json!(["C", 0]));
    }

    #[test]
    fn standalone_whole_source_and_legacy_windows_preserve_audio_routes() {
        for (start, duration) in [(0.0, 0.0), (0.0, 5.0), (0.0, 2.0), (1.0, 2.0)] {
            let mut i = intent();
            i["startSeconds"] = json!(start);
            i["durationSeconds"] = json!(duration);
            let g = crate::jobs::compile(&i).unwrap();
            // Both chunked savers read the same window and its soundtrack from the source file.
            for node in ["B7", "7"] {
                assert_eq!(g[node]["inputs"]["video"], json!(["2", 0]));
                assert_eq!(g[node]["inputs"]["start_seconds"], json!(start));
                assert_eq!(g[node]["inputs"]["duration_seconds"], json!(duration));
                assert!(g[node]["inputs"].get("audio").is_none());
            }
            assert_eq!(g["7"]["inputs"]["audio_vae"], json!(["AV", 0]));
        }
    }

    #[test]
    fn left_out_faces_reach_the_adapter_and_malformed_ones_never_do() {
        let mut i = intent();
        assert!(compile(&i).unwrap()["7"]["inputs"].get("skip").is_none());
        let skip = json!({"shots":[[0,48]],"tracks":[[[48,10.5,20,60,90],[60,12,20,61,90]]]});
        i["skip"] = skip.clone();
        let g = compile(&i).unwrap();
        let sent: Value = serde_json::from_str(g["7"]["inputs"]["skip"].as_str().unwrap()).unwrap();
        assert_eq!(sent, skip);
        assert!(g["B7"]["inputs"].get("skip").is_none());
        for bad in [
            json!(null),
            json!({}),
            json!({"shots":[],"tracks":[]}),
            json!({"faces":[1]}),
            json!({"shots":[[5,5]]}),
            json!({"shots":[[1]]}),
            json!({"shots":[[-1,5]]}),
            json!({"tracks":[[]]}),
            json!({"tracks":[[[0,1,2,3]]]}),
            json!({"tracks":[[[0,1,2,3,"4"]]]}),
            json!({"shots":vec![json!([0,1]);SKIP_ROWS + 1]}),
        ] {
            i["skip"] = bad;
            assert!(compile(&i).is_err(), "{}", i["skip"]);
        }
    }

    #[test]
    fn the_face_preview_detects_like_the_refinement_and_samples_nothing() {
        let i = json!({"recipeId":"h3-face-tracks","version":1,"samCheckpoint":"SAM3/sam3.1_multiplex_fp16.safetensors",
            "sourceVideo":"take.mp4","threshold":0.5,"maxObjects":4,"detectInterval":1,"sceneThreshold":0.3,"outputPrefix":"DEAS/SAM3/faces"});
        let g = crate::jobs::compile(&i).unwrap();
        let mut block = block();
        block["sceneThreshold"] = json!(0.3);
        let mut refine = intent();
        refine["faceRefine"] = block;
        let refine = compile(&refine).unwrap();
        for key in [
            "sam_model",
            "sam_conditioning",
            "detection_threshold",
            "max_objects",
            "detect_interval",
            "scene_threshold",
        ] {
            assert_eq!(g["7"]["inputs"][key], refine["7"]["inputs"][key], "{key}");
        }
        for id in ["2", "FRS", "FRT"] {
            assert_eq!(g[id], refine[id], "{id}");
        }
        assert_eq!(g.as_object().unwrap().len(), 4);
        assert!(crate::jobs_video::is_video(&i));
        assert_eq!(requirements(&i).len(), 2);
        for (key, value) in [
            ("sourceVideo", json!("../x.mp4")),
            ("maxObjects", json!(0)),
            ("sceneThreshold", json!(0)),
            ("faceRefine", json!({})),
        ] {
            let mut bad = i.clone();
            bad[key] = value;
            assert!(crate::jobs::compile(&bad).is_err(), "{key}");
        }
    }

    /// `DEAS_DUMP_FACE_SAVE=<intent.json>` prints the graph the prepare step submits for it.
    #[test]
    #[ignore = "writes a graph for the offline Core validation"]
    fn dump_face_save_graph() {
        let Some(path) = std::env::var_os("DEAS_DUMP_FACE_SAVE") else {
            return;
        };
        let i: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let mut g = crate::jobs::compile(&i).unwrap();
        save_without_copy(&mut g, &i);
        println!("GRAPH:{g}");
    }

    #[test]
    fn standalone_rejects_partial_sentinels_and_non_numeric_windows() {
        for (start, duration) in [
            (json!(1), json!(0)),
            (json!(-1), json!(0)),
            (json!(0), json!(-1)),
            (json!(false), json!(0)),
            (json!(0), json!(false)),
            (json!(true), json!(2)),
            (json!(0), json!(true)),
            (json!("0"), json!(0)),
            (json!(0), json!("0")),
            (json!(null), json!(0)),
            (json!(0), json!(null)),
        ] {
            let mut i = intent();
            i["startSeconds"] = start;
            i["durationSeconds"] = duration;
            assert!(compile(&i).is_err(), "{i}");
        }
    }

    #[test]
    fn empty_face_prompts_reach_conditioning_without_replacement() {
        for prompt in ["", "  "] {
            let mut i = intent();
            i["faceRefine"]["prompt"] = json!(prompt);
            let g = crate::jobs::compile(&i).unwrap();
            assert_eq!(g["FRC"]["inputs"]["prompt"], json!(prompt));
            assert_eq!(g["FRT"]["inputs"]["text"], json!("face"));
        }
    }

    #[test]
    fn standalone_graph_streams_both_products_and_refines_behind_the_baseline() {
        let g = crate::jobs::compile(&intent()).unwrap();
        for id in ["W", "VC", "FR", "PG"] {
            assert!(
                g.get(id).is_none(),
                "{id}: no full-length frame tensor in the graph"
            );
        }
        assert_eq!(g["B7"]["class_type"], json!("DEAS_SourceVideoStreamSave"));
        assert_eq!(g["7"]["class_type"], json!("DEAS_H3FaceRefineStreamSave"));
        let r = &g["7"]["inputs"];
        assert_eq!(r["baseline"], json!(["B7", 1]));
        assert_eq!(r["sam_model"], json!(["FRS", 0]));
        assert_eq!(r["sam_conditioning"], json!(["FRT", 0]));
        assert_eq!(r["guider"], json!(["FRG", 0]));
        // The adapter builds the face schedule from the generation's steps/scheduler.
        assert_eq!(r["sigmas"], json!(["Z", 0]));
        assert_eq!(
            (&r["strength"], &r["steps"], &r["scheduler"]),
            (&json!(0.35), &json!(30), &json!("simple"))
        );
        assert_eq!(r["max_objects"], json!(4));
        assert_eq!(r["scene_threshold"], json!(0.0));
        for gone in [
            "images",
            "fps",
            "audio",
            "frame_rate",
            "pingpong",
            "pass_frames",
        ] {
            assert!(r.get(gone).is_none(), "{gone}");
            assert!(g["B7"]["inputs"].get(gone).is_none(), "{gone}");
        }
        assert!(g.get("FRZ").is_none() && g.get("FRB").is_none());
        assert_eq!(g["FRG"]["inputs"]["model"], json!(["SS", 0]));
        assert_eq!(g["SS"]["inputs"]["model"], json!(["1", 0]));
        assert_eq!(g["FRC"]["inputs"]["prompt"], json!("a detailed face"));
        let prefix = g["7"]["inputs"]["filename_prefix"].as_str().unwrap();
        assert_eq!(
            g["B7"]["inputs"]["filename_prefix"],
            json!(format!("{prefix}_original"))
        );
        // Every input is one the live adapter schema declares, and every required one is set.
        let info = stream_object_info();
        for id in ["B7", "7"] {
            let schema = &info[g[id]["class_type"].as_str().unwrap()]["input"];
            for key in g[id]["inputs"].as_object().unwrap().keys() {
                assert!(
                    schema["required"].get(key).is_some() || schema["optional"].get(key).is_some(),
                    "{id}.{key}"
                );
            }
            for key in schema["required"].as_object().unwrap().keys() {
                assert!(g[id]["inputs"].get(key).is_some(), "{id} misses {key}");
            }
        }
        assert!(crate::jobs_video::is_video(&intent()));
        assert_eq!(
            requirements(&intent())[5],
            (
                "checkpoints",
                vec!["SAM3/sam3.1_multiplex_fp16.safetensors"]
            )
        );
    }

    /// object_info of the chunked savers, generated from their INPUT_TYPES with the installed
    /// house saver (descriptions and widget options trimmed; types and lazy flags kept).
    pub(crate) fn stream_object_info() -> Value {
        serde_json::from_str(STREAM_OBJECT_INFO).unwrap()
    }

    const STREAM_OBJECT_INFO: &str = r#"{"DEAS_SourceVideoStreamSave":{"input":{"required":{"video":["VIDEO"],"start_seconds":["FLOAT"],"duration_seconds":["FLOAT"],"max_objects":["INT"],"codec":["COMBO"],"container":["COMBO"],"bit_depth":["COMBO"],"quality":["INT"],"log_level":["COMBO"],"save_metadata":["BOOLEAN"],"filename_prefix":["STRING"],"save_output":["BOOLEAN"],"crop_to_audio":["BOOLEAN"],"audio_codec":["COMBO"],"audio_bitrate":["COMBO"],"save_first_frame":["BOOLEAN"],"save_last_frame":["BOOLEAN"]},"optional":{"seed":["INT"],"free_memory_if_needed":["BOOLEAN"]}},"output":["IMAGE","STRING"],"output_node":true},"DEAS_H3FaceRefineStreamSave":{"input":{"required":{"video":["VIDEO"],"start_seconds":["FLOAT"],"duration_seconds":["FLOAT"],"max_objects":["INT"],"codec":["COMBO"],"container":["COMBO"],"bit_depth":["COMBO"],"quality":["INT"],"log_level":["COMBO"],"save_metadata":["BOOLEAN"],"filename_prefix":["STRING"],"save_output":["BOOLEAN"],"crop_to_audio":["BOOLEAN"],"audio_codec":["COMBO"],"audio_bitrate":["COMBO"],"save_first_frame":["BOOLEAN"],"save_last_frame":["BOOLEAN"],"sam_model":["MODEL",{"lazy":true}],"sam_conditioning":["CONDITIONING",{"lazy":true}],"detection_threshold":["FLOAT"],"detect_interval":["INT"],"scene_threshold":["FLOAT"],"noise":["NOISE",{"lazy":true}],"guider":["GUIDER",{"lazy":true}],"sampler":["SAMPLER",{"lazy":true}],"sigmas":["SIGMAS",{"lazy":true}],"vae":["VAE",{"lazy":true}],"crop_factor":["FLOAT"],"feather":["INT"]},"optional":{"seed":["INT"],"free_memory_if_needed":["BOOLEAN"],"audio_vae":["VAE",{"lazy":true}],"min_face":["INT"],"subjects":["COMBO"],"baseline":["STRING"],"strength":["FLOAT"],"steps":["INT"],"scheduler":["STRING"],"colour_match":["FLOAT"]}},"output":["IMAGE","STRING"],"output_node":true}}"#;

    /// The same for the in-memory refine saver.
    const REFINE_SAVER_INFO: &str = r#"{"DEAS_H3FaceRefineSave":{"input":{"required":{"frame_rate":["FLOAT"],"baseline":["STRING"],"images":["IMAGE",{"lazy":true}],"fps":["FLOAT"],"sam_model":["MODEL",{"lazy":true}],"sam_conditioning":["CONDITIONING",{"lazy":true}],"detection_threshold":["FLOAT"],"max_objects":["INT"],"detect_interval":["INT"],"scene_threshold":["FLOAT"],"noise":["NOISE",{"lazy":true}],"guider":["GUIDER",{"lazy":true}],"sampler":["SAMPLER",{"lazy":true}],"sigmas":["SIGMAS",{"lazy":true}],"vae":["VAE",{"lazy":true}],"crop_factor":["FLOAT"],"feather":["INT"],"codec":["COMBO"],"container":["COMBO"],"bit_depth":["COMBO"],"quality":["INT"],"log_level":["COMBO"],"save_metadata":["BOOLEAN"],"filename_prefix":["STRING"],"save_output":["BOOLEAN"],"crop_to_audio":["BOOLEAN"],"audio_codec":["COMBO"],"audio_bitrate":["COMBO"],"save_first_frame":["BOOLEAN"],"save_last_frame":["BOOLEAN"]},"optional":{"seed":["INT"],"free_memory_if_needed":["BOOLEAN"],"audio":["AUDIO",{"lazy":true}],"audio_vae":["VAE",{"lazy":true}],"min_face":["INT"],"subjects":["COMBO"],"strength":["FLOAT"],"steps":["INT"],"scheduler":["STRING"],"colour_match":["FLOAT"]}},"output":["IMAGE","STRING"],"output_node":true}}"#;

    #[test]
    fn the_refine_saver_is_offered_only_with_everything_lazy_behind_the_baseline() {
        let info: Value = serde_json::from_str(REFINE_SAVER_INFO).unwrap();
        let ready = crate::recipe_prerequisites::face_refine_saver_ready;
        assert!(ready(&info));
        for (group, field) in [
            ("required", "images"),
            ("required", "sam_model"),
            ("optional", "audio"),
        ] {
            let mut eager = info.clone();
            eager[REFINE_SAVER]["input"][group][field] =
                json!([info[REFINE_SAVER]["input"][group][field][0]]);
            assert!(!ready(&eager), "{field}");
        }
        assert!(!ready(&json!({})));
        // Every input the prepare step writes is declared, and every required one is written.
        let mut i = crate::jobs_video::tests::h3();
        i["faceRefine"] = block();
        let mut g = crate::jobs::compile(&i).unwrap();
        save_without_copy(&mut g, &i);
        let schema = &info[REFINE_SAVER]["input"];
        let sent = g["7"]["inputs"].as_object().unwrap();
        for key in sent.keys() {
            assert!(
                schema["required"].get(key).is_some() || schema["optional"].get(key).is_some(),
                "{key}"
            );
        }
        for key in schema["required"].as_object().unwrap().keys() {
            assert!(sent.contains_key(key), "misses {key}");
        }
    }

    #[test]
    fn stream_readiness_requires_both_savers_lazy_models_and_baseline() {
        let info = stream_object_info();
        assert!(crate::recipe_prerequisites::face_refine_stream_ready(&info));
        let mut eager = info.clone();
        eager["DEAS_H3FaceRefineStreamSave"]["input"]["required"]["guider"] = json!(["GUIDER"]);
        assert!(!crate::recipe_prerequisites::face_refine_stream_ready(
            &eager
        ));
        let mut missing = info.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove("DEAS_SourceVideoStreamSave");
        assert!(!crate::recipe_prerequisites::face_refine_stream_ready(
            &missing
        ));
        let mut no_baseline = info.clone();
        no_baseline["DEAS_H3FaceRefineStreamSave"]["input"]["optional"]
            .as_object_mut()
            .unwrap()
            .remove("baseline");
        assert!(!crate::recipe_prerequisites::face_refine_stream_ready(
            &no_baseline
        ));
        let mut eager_images = info;
        eager_images["DEAS_SourceVideoStreamSave"]["input"]["required"]["images"] =
            json!(["IMAGE"]);
        assert!(!crate::recipe_prerequisites::face_refine_stream_ready(
            &eager_images
        ));
    }

    /// object_info as the bundled adapter reports it on the owned backend (captured live).
    pub(crate) fn live_object_info() -> Value {
        json!({"DEAS_H3FaceRefine":{"input":{"required":{"images":["IMAGE"],"fps":["FLOAT",{"default":24.0,"min":0.0,"max":1000.0}],
            "sam_model":["MODEL"],"sam_conditioning":["CONDITIONING"],"detection_threshold":["FLOAT",{"default":0.5,"min":0.0,"max":1.0}],
            "max_objects":["INT",{"default":4,"min":1,"max":64}],"detect_interval":["INT",{"default":1,"min":1,"max":2147483647}],
            "scene_threshold":["FLOAT",{"default":0.0,"min":0.0,"max":1.0}],"noise":["NOISE"],"guider":["GUIDER"],"sampler":["SAMPLER"],
            "sigmas":["SIGMAS"],"vae":["VAE"],"crop_factor":["FLOAT",{"default":2.5,"min":1.2,"max":8.0}],"feather":["INT",{"default":6,"min":0,"max":256}]},
            "optional":{"audio":["AUDIO"],"audio_vae":["VAE"],"strength":["FLOAT"],"steps":["INT"],"scheduler":["STRING"],"colour_match":["FLOAT"]}},"output":["IMAGE"]},
            "DEAS_SAM3VideoWindow":{"input":{"optional":{"include_audio":["BOOLEAN",{"default":false}]}}}})
    }

    #[test]
    fn readiness_requires_the_audio_aware_adapter_pair() {
        assert!(crate::recipe_prerequisites::face_refine_ready(
            &live_object_info()
        ));
        let mut old_window = live_object_info();
        old_window["DEAS_SAM3VideoWindow"]["input"] = json!({});
        assert!(!crate::recipe_prerequisites::face_refine_ready(&old_window));
        let mut no_audio = live_object_info();
        no_audio["DEAS_H3FaceRefine"]["input"]["optional"] = json!({});
        assert!(!crate::recipe_prerequisites::face_refine_ready(&no_audio));
        let mut changed = live_object_info();
        changed["DEAS_H3FaceRefine"]["input"]["required"]["sigmas"] = json!(["FLOAT"]);
        assert!(!crate::recipe_prerequisites::face_refine_ready(&changed));
        // An adapter without its own face schedule would sample the full generation schedule.
        for name in ["strength", "steps", "scheduler", "colour_match"] {
            let mut old = live_object_info();
            old["DEAS_H3FaceRefine"]["input"]["optional"]
                .as_object_mut()
                .unwrap()
                .remove(name);
            assert!(
                !crate::recipe_prerequisites::face_refine_ready(&old),
                "{name}"
            );
            let mut old = stream_object_info();
            old["DEAS_H3FaceRefineStreamSave"]["input"]["optional"]
                .as_object_mut()
                .unwrap()
                .remove(name);
            assert!(
                !crate::recipe_prerequisites::face_refine_stream_ready(&old),
                "{name}"
            );
        }
    }

    #[test]
    fn refined_job_reports_paired_processed_then_original_not_a_mask_preview() {
        let g = compile(&intent()).unwrap();
        // History entry shape the live owned-backend run returned (DaSiWa combine `gifs`).
        let gif = |name: &str| json!({"filename":name,"subfolder":"","type":"output","format":"video/mp4"});
        let entry = json!({"outputs":{"7":{"gifs":[gif("fr_refined_00001_audio.mp4")]},"B7":{"gifs":[gif("fr_refined_original_00001_audio.mp4")]}}});
        let out = crate::jobs::job_outputs(&entry, &g).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(
            (out[0]["filename"].as_str(), out[0]["role"].as_str()),
            (Some("fr_refined_00001_audio.mp4"), Some("processed"))
        );
        assert_eq!(
            (out[1]["filename"].as_str(), out[1]["role"].as_str()),
            (
                Some("fr_refined_original_00001_audio.mp4"),
                Some("original")
            )
        );
    }

    #[test]
    fn invalid_recipes_and_blocks_fail_closed() {
        for (k, v) in [
            ("version", json!(2)),
            ("family", json!("wan")),
            ("sourceVideo", json!("nested/take.mp4")),
            ("sourceVideo", json!("take.mp4 [output]")),
            ("model", json!("../h3.safetensors")),
            ("steps", json!(0)),
            ("shiftVideo", json!(0)),
            ("durationSeconds", json!(-1)),
            ("outputPrefix", json!("../x")),
            ("extra", json!(1)),
        ] {
            let mut i = intent();
            i[k] = v;
            assert!(compile(&i).is_err(), "{k}");
        }
        for (k, v) in [
            ("prompt", json!(null)),
            ("prompt", json!("x".repeat(16385))),
            ("denoise", json!(0)),
            ("denoise", json!(1.5)),
            ("cropFactor", json!(1.0)),
            ("feather", json!(257)),
            ("feather", json!(1.5)),
            ("maxObjects", json!(65)),
            ("detectInterval", json!(0)),
            ("sceneThreshold", json!(0)),
            ("threshold", json!(1.1)),
            ("samCheckpoint", json!("../sam.safetensors")),
            ("other", json!(true)),
        ] {
            let mut b = block();
            b[k] = v;
            assert!(validate(&b).is_err(), "{k}");
        }
        for k in block().as_object().unwrap().keys() {
            let mut b = block();
            b.as_object_mut().unwrap().remove(k);
            assert!(validate(&b).is_err(), "{k}");
        }
        let mut cuts = block();
        cuts["sceneThreshold"] = json!(0.3);
        assert!(validate(&cuts).is_ok());
        // Optional minimum face size: absent = refine every face, never stacked onto the node otherwise.
        for (n, ok) in [
            (json!(0), true),
            (json!(96), true),
            (json!(4097), false),
            (json!(-1), false),
            (json!(1.5), false),
        ] {
            let mut b = block();
            b["minFace"] = n.clone();
            assert_eq!(validate(&b).is_ok(), ok, "{n}");
        }
        let mut g = json!({});
        let mut b = block();
        insert(
            &mut g,
            json!(["SD", 0]),
            None,
            json!(24),
            json!(["SS", 0]),
            &b,
            (json!(["C", 0]), json!(["V", 0])),
            &[],
        );
        assert!(g["FR"]["inputs"].get("min_face").is_none());
        assert!(
            g.get("FRB").is_none(),
            "no schedule of its own without a Z to extend"
        );
        b["minFace"] = json!(96);
        insert(
            &mut g,
            json!(["SD", 0]),
            None,
            json!(24),
            json!(["SS", 0]),
            &b,
            (json!(["C", 0]), json!(["V", 0])),
            &[],
        );
        assert_eq!(g["FR"]["inputs"]["min_face"], 96);
        assert!(g["FR"]["inputs"].get("subjects").is_none());
        // Optional subject scope: absent = every tracked face; only all/primary pass.
        for (s, ok) in [
            (json!("primary"), true),
            (json!("all"), true),
            (json!("largest"), false),
            (json!(1), false),
        ] {
            let mut b = block();
            b["subjects"] = s.clone();
            assert_eq!(validate(&b).is_ok(), ok, "{s}");
        }
        b["subjects"] = json!("primary");
        insert(
            &mut g,
            json!(["SD", 0]),
            None,
            json!(24),
            json!(["SS", 0]),
            &b,
            (json!(["C", 0]), json!(["V", 0])),
            &[],
        );
        assert_eq!(g["FR"]["inputs"]["subjects"], "primary");
        // A BasicScheduler generation: the adapter gets strength/steps/scheduler and builds the
        // face schedule itself (no split of the generation schedule, no own scheduler node).
        for steps in [4, 8, 2, 30] {
            let mut g = json!({"Z":{"class_type":"BasicScheduler","inputs":{"model":["SS",0],"scheduler":"simple","steps":steps,"denoise":1.0}}});
            insert(
                &mut g,
                json!(["SD", 0]),
                None,
                json!(24),
                json!(["SS", 0]),
                &b,
                (json!(["C", 0]), json!(["V", 0])),
                &[],
            );
            assert!(g.get("FRB").is_none() && g.get("FRZ").is_none());
            let r = &g["FR"]["inputs"];
            assert_eq!(r["sigmas"], json!(["Z", 0]));
            assert_eq!(
                (&r["strength"], &r["steps"], &r["scheduler"]),
                (&json!(0.35), &json!(steps), &json!("simple"))
            );
        }
        b["denoise"] = json!(0.1); // 4 steps × 0.1 ran 0 steps; now 20 total, 2 run
        let mut g =
            json!({"Z":{"class_type":"HyperFlowSigmas","inputs":{"model":["1",0],"steps":4}}});
        insert(
            &mut g,
            json!(["SD", 0]),
            None,
            json!(24),
            json!(["1", 0]),
            &b,
            (json!(["C", 0]), json!(["V", 0])),
            &[],
        );
        assert_eq!(g["FRB"]["inputs"], json!({"model":["1",0],"steps":20}));
        // A distilled stored schedule keeps the split: no strength inputs for the adapter.
        assert_eq!(g["FR"]["inputs"]["sigmas"], json!(["FRZ", 1]));
        assert!(g["FR"]["inputs"].get("strength").is_none());
    }

    #[test]
    fn reference_pictures_condition_the_face_pass_in_picture_order() {
        let mut g = json!({"Z":{"class_type":"BasicScheduler","inputs":{"model":["SS",0],"scheduler":"simple","steps":8,"denoise":1.0}}});
        let refs = [json!("deas-inputs/a.png"), json!("deas-inputs/b.png")];
        insert(
            &mut g,
            json!(["SD", 0]),
            Some(json!(["SD", 1])),
            json!(["D", 8]),
            json!(["SS", 0]),
            &block(),
            (json!(["C", 0]), json!(["V", 0])),
            &refs,
        );
        assert_eq!(
            g["FRC"],
            json!({"class_type":"MiniMaxH3ReferenceToVideo","inputs":{"clip":["C",0],"vae":["V",0],
                "prompt":"a detailed face","width":768,"height":768,"length":5,"ref_image_size":"match",
                "ref_images.ref_image_0":["FRI0",0],"ref_images.ref_image_1":["FRI1",0]}})
        );
        assert_eq!(
            g["FRI1"],
            json!({"class_type":"LoadImage","inputs":{"image":"deas-inputs/b.png"}})
        );
        assert_eq!(g["FRG"]["inputs"]["conditioning"], json!(["FRC", 0]));
    }
}
