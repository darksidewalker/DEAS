//! Refine a saved clip (`h3-clip-refine`, PLAN V-20, issue #96): a finished H3 Continuity checkpoint is the draft, and only
//! the finish runs without sampling the clip again: De-rope and face refinement at the draft's size, Hi-Res Regenerate or
//! the learned latent upscale, then the TVE chain - the order of a generation. The checkpoint is read, never written, so
//! every pass starts from the same draft. An upscale alone streams from the latent into the encoder.
//! The clip's references and frames are not stored with it: the pass is conditioned on its text, plus the reference
//! pictures the intent names (`references`, in `<Picture N>` order).
use crate::jobs::{comfy_model_name, is_gguf, safe_output_prefix};
use serde_json::{json, Value};

pub(crate) const LOAD_NODE: &str = "DEAS_H3ClipLoad";
const REQUIRED: [&str; 19] = [
    "recipeId",
    "version",
    "family",
    "model",
    "textEncoder",
    "vae",
    "audioVae",
    "session",
    "clipId",
    "width",
    "height",
    "frames",
    "prompt",
    "seed",
    "steps",
    "sampler",
    "scheduler",
    "shiftVideo",
    "shiftAudio",
];
const OPTIONAL: [&str; 8] = [
    "latentUpscale",
    "faceRefine",
    "videoPost",
    "references",
    "loras",
    "options",
    "outputPrefix",
    "output",
];

pub(crate) fn is_clip_refine(i: &Value) -> bool {
    i["recipeId"] == "h3-clip-refine"
}

/// An upscale or Hi-Res Regenerate alone goes from the latent straight into the encoder; the other
/// finishes work on decoded frames.
pub(crate) fn streams(i: &Value) -> bool {
    is_clip_refine(i) && i.get("faceRefine").is_none() && i.get("videoPost").is_none()
}

fn valid(i: &Value) -> bool {
    let Some(o) = i.as_object() else {
        return false;
    };
    let text = |k: &str| i[k].as_str().unwrap_or_default();
    let shift = |k: &str| {
        i[k].as_f64()
            .is_some_and(|n| n.is_finite() && (0.01..=100.0).contains(&n))
    };
    o.keys()
        .all(|k| REQUIRED.contains(&k.as_str()) || OPTIONAL.contains(&k.as_str()))
        && REQUIRED.iter().all(|k| o.contains_key(*k))
        && i["version"].as_u64() == Some(1)
        && i["family"] == "minimax-h3"
        && ["model", "textEncoder", "vae", "audioVae"]
            .iter()
            .all(|k| comfy_model_name(text(k)))
        && crate::jobs_video::continuity_id(text("session"))
        && crate::jobs_video::continuity_id(text("clipId"))
        && ["width", "height"].iter().all(|k| {
            i[*k]
                .as_u64()
                .is_some_and(|n| (32..=8192).contains(&n) && n % 32 == 0)
        })
        && i["frames"]
            .as_u64()
            .is_some_and(|n| (5..=1_000_000).contains(&n) && (n - 5) % 17 == 0)
        && i["prompt"]
            .as_str()
            .is_some_and(|p| p.encode_utf16().count() <= 16384 && !p.contains('\0'))
        && i["seed"].as_u64().is_some()
        && i["steps"].as_u64().is_some_and(|n| (1..=200).contains(&n))
        && [text("sampler"), text("scheduler")]
            .iter()
            .all(|s| !s.is_empty() && s.len() <= 64)
        && shift("shiftVideo")
        && shift("shiftAudio")
        && i.get("options").is_none_or(crate::jobs::valid_options)
        && i.get("outputPrefix")
            .is_none_or(|p| p.as_str().is_some_and(safe_output_prefix))
        && i.get("references").is_none_or(|r| {
            r.as_array().is_some_and(|r| {
                (1..=9).contains(&r.len())
                    && r.iter().all(|f| {
                        f.as_str().is_some_and(|f| {
                            (f.starts_with("deas-inputs/") || f.starts_with("deas-input-"))
                                && crate::jobs::model_name(f)
                        })
                    })
            })
        })
        && i.get("output").is_none_or(|o| {
            // The streaming saver writes videos only.
            crate::jobs_video::valid_output(o)
                && !matches!(
                    o["container"].as_str(),
                    Some("Animated WebP" | "Animated AVIF")
                )
        })
}

pub(crate) fn valid_loras(i: &Value) -> Result<(), String> {
    let Some(loras) = i.get("loras") else {
        return Ok(());
    };
    let rows = loras
        .as_array()
        .filter(|a| a.len() <= crate::jobs::MAX_RUN_LORAS)
        .ok_or("Invalid LoRAs")?;
    if !rows.is_empty() && is_gguf(i["model"].as_str().unwrap_or_default()) {
        return Err("MODEL_FORMAT_UNSUPPORTED: LoRA on a GGUF base is not proven".into());
    }
    for row in rows {
        let name = row["name"].as_str().filter(|n| comfy_model_name(n));
        let strength = row["strength"].as_f64().filter(|s| s.is_finite());
        match (name, strength) {
            (Some(name), Some(s)) if (-10.0..=10.0).contains(&s) => {
                crate::jobs::validate_lora_format(name)?
            }
            _ => return Err("Invalid LoRAs".into()),
        }
    }
    Ok(())
}

pub(crate) fn compile(i: &Value) -> Result<Value, String> {
    if !valid(i) {
        return Err("Invalid h3-clip-refine intent".into());
    }
    valid_loras(i)?;
    let finishes = ["latentUpscale", "faceRefine", "videoPost"];
    if finishes.iter().all(|k| i.get(*k).is_none()) {
        return Err("Refining a saved clip needs a finish: latent upscale, Hi-Res Regenerate, De-rope, face refinement or a TVE stage".into());
    }
    if i.get("latentUpscale").is_some() {
        if !i["latentUpscale"].is_object() {
            return Err("Invalid latentUpscale".into());
        }
        crate::jobs_video::validate_latent_upscale(i, "minimax-h3")?;
    }
    if let Some(f) = i.get("faceRefine") {
        crate::jobs_face_refine::validate(f)?;
    }
    if let Some(p) = i.get("videoPost") {
        crate::jobs_video_post::validate(p)?;
        if let Some(lora) = p["derope"]["lora"].as_str() {
            crate::jobs::validate_lora_format(lora)?;
            if is_gguf(i["model"].as_str().unwrap_or_default()) {
                return Err("MODEL_FORMAT_UNSUPPORTED: LoRA on a GGUF base is not proven".into());
            }
        }
    }
    let regenerate = i["latentUpscale"].get("regenerate").is_some();
    let mut g = json!({
        "1":crate::jobs_video::unet_loader("minimax-h3", &i["model"]),
        "C":crate::jobs::clip_loader(&i["textEncoder"], &json!("minimax")),
        "V":{"class_type":"VAELoader","inputs":{"vae_name":i["vae"]}},
        "AV":{"class_type":"VAELoader","inputs":{"vae_name":i["audioVae"]}},
        "N":{"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}},
        "CL":{"class_type":LOAD_NODE,"inputs":{"session":i["session"],"clip_id":i["clipId"],"width":i["width"],"height":i["height"],"frames":i["frames"]}},
    });
    let references: Vec<Value> = i["references"].as_array().cloned().unwrap_or_default();
    // No frame is attached, as the face pass does it: the encoder reads the prompt and the pictures.
    let mut inputs = json!({"clip":["C",0],"vae":["V",0],"prompt":i["prompt"],"width":i["width"],"height":i["height"],"length":5});
    let node = if references.is_empty() {
        "MiniMaxH3ImageToVideo"
    } else {
        inputs["ref_image_size"] = json!("match");
        for (n, image) in references.iter().enumerate() {
            let id = format!("RI{n}");
            g[&id] = json!({"class_type":"LoadImage","inputs":{"image":image}});
            inputs[format!("ref_images.ref_image_{n}")] = json!([id, 0]);
        }
        "MiniMaxH3ReferenceToVideo"
    };
    g["TX"] = json!({"class_type":node,"inputs":inputs});
    if !streams(i) {
        return Ok(finish_frames(g, i, &references));
    }
    let (conditioning, latent) = (json!(["TX", 0]), json!(["CL", 0]));
    g["U"] = if regenerate {
        // The regenerate recipe brings its own schedule and refuses other LoRAs.
        crate::jobs_video::h3_regenerate_node(&mut g, i, conditioning, latent)
    } else {
        g["Q"] = json!({"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}});
        let model = crate::jobs_video::model_chain(
            &mut g,
            "",
            json!(["1", 0]),
            None,
            i,
            "MiniMaxChunkFeedForward",
            "seq_threshold",
        );
        // The upscale node builds its own short schedule on the shifted model.
        g["SS"] = json!({"class_type":"MiniMaxH3SigmaShift","inputs":{"model":model,"shift_video":i["shiftVideo"],"shift_audio":i["shiftAudio"]}});
        crate::jobs_video::h3_upscale_node(i, conditioning, latent)
    };
    if regenerate && i["latentUpscale"]["regenerate"].get("model").is_some() {
        g.as_object_mut().unwrap().remove("1");
    }
    crate::jobs_video::combine(&mut g, Value::Null, None, json!(24), i);
    stream_saver(&mut g["7"], json!(["U", 0]));
    Ok(g)
}

/// The Continuity session *Keep a draft* writes ordinary clips to (`DRAFT_SESSION` in `clipRefine.ts`).
const DRAFT_SESSION: &str = "deas-drafts";

/// Deletes one kept draft of the owned backend. Only this session: a clip of a Continuity chain may be
/// the start of others. The folder must hold exactly what the clip store writes.
fn delete_draft(output: &std::path::Path, clip: &str) -> Result<(), String> {
    if !crate::jobs_video::continuity_id(clip) {
        return Err("Invalid draft id".into());
    }
    let folder = output
        .join("df_h3_continuity")
        .join(DRAFT_SESSION)
        .join(clip);
    let plain =
        |path: &std::path::Path, directory: bool| {
            std::fs::symlink_metadata(path).is_ok_and(|m| {
                if directory {
                    m.is_dir()
                } else {
                    m.is_file()
                }
            })
        };
    if !plain(&folder, true) {
        return Err("This draft is no longer there; read the list again".into());
    }
    let record: Value = std::fs::read(folder.join("clip.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if record["session"] != DRAFT_SESSION || record["clip_id"] != clip {
        return Err("This folder is not the chosen draft".into());
    }
    let files = std::fs::read_dir(&folder)
        .and_then(|entries| {
            entries
                .map(|e| e.map(|e| e.path()))
                .collect::<Result<Vec<_>, _>>()
        })
        .map_err(|e| format!("The draft could not be read: {e}"))?;
    if let Some(other) = files.iter().find(|f| !plain(f, false)) {
        return Err(format!(
            "The draft holds something DEAS did not write: {}",
            other.file_name().unwrap_or_default().to_string_lossy()
        ));
    }
    // The record goes last: a deletion that stops half-way leaves a draft the list still names.
    let last = folder.join("clip.json");
    for file in files.iter().filter(|f| **f != last).chain([&last]) {
        std::fs::remove_file(file).map_err(|e| format!("The draft could not be deleted: {e}"))?;
    }
    std::fs::remove_dir(&folder).map_err(|e| format!("The draft could not be deleted: {e}"))
}

#[tauri::command]
pub async fn native_h3_draft_delete(
    clip_id: String,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<(), String> {
    let output = crate::media::star::output_root(&engine)?;
    let id = clip_id.clone();
    let result = tokio::task::spawn_blocking(move || delete_draft(&output, &clip_id))
        .await
        .map_err(|_| "The draft could not be deleted")?;
    crate::logs::push(
        crate::logs::Source::Deas,
        &match &result {
            Ok(()) => format!("H3 draft deleted: clip={id}"),
            Err(error) => format!("ERROR: H3 draft delete: {error}"),
        },
    );
    result
}

/// The finishes that work on frames, in a generation's order: De-rope and face refinement on the decoded draft, the
/// latent upscale on their re-encoded result, the TVE chain on its decode. The sound is the draft's own throughout.
fn finish_frames(mut g: Value, i: &Value, references: &[Value]) -> Value {
    let mut run = i.clone();
    run["frameRate"] = json!(24);
    let i = &run;
    g["Q"] = json!({"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}});
    let model = crate::jobs_video::model_chain(
        &mut g,
        "",
        json!(["1", 0]),
        None,
        i,
        "MiniMaxChunkFeedForward",
        "seq_threshold",
    );
    let sampling = crate::jobs_video::h3_schedule(
        &mut g,
        model,
        "minimax-h3",
        i,
        &i["shiftVideo"],
        &i["shiftAudio"],
    );
    g["DA"] = json!({"class_type":"VAEDecodeAudio","inputs":{"samples":["CL",0],"vae":["AV",0]}});
    let (audio, upscale) = (json!(["DA", 0]), i.get("latentUpscale").is_some());
    let derope = i["videoPost"].get("derope");
    let fixes = derope.is_some() || i.get("faceRefine").is_some();
    let mut frames = json!(["DV", 0]);
    if fixes || !upscale {
        crate::jobs_video::decode(&mut g, "DV", json!(["CL", 0]), json!(["V", 0]), i);
    }
    if let Some(d) = derope {
        let source = (json!(["CL", 0]), json!(["TX", 0]));
        frames = crate::jobs_video::derope(
            &mut g,
            frames,
            audio.clone(),
            sampling.clone(),
            source,
            d,
            i,
        );
    }
    if let Some(f) = i.get("faceRefine") {
        frames = crate::jobs_face_refine::insert(
            &mut g,
            frames,
            Some(audio.clone()),
            json!(24),
            sampling,
            f,
            (json!(["C", 0]), json!(["V", 0])),
            references,
        );
    }
    if upscale {
        let latent = if fixes {
            g["RS"] = json!({"class_type":"LTXVSeparateAVLatent","inputs":{"av_latent":["CL",0]}});
            g["RE"] = json!({"class_type":"VAEEncode","inputs":{"pixels":frames,"vae":["V",0]}});
            g["RC"] = json!({"class_type":"LTXVConcatAVLatent","inputs":{"video_latent":["RE",0],"audio_latent":["RS",1]}});
            json!(["RC", 0])
        } else {
            json!(["CL", 0])
        };
        g["U"] = if i["latentUpscale"].get("regenerate").is_some() {
            crate::jobs_video::h3_regenerate_node(&mut g, i, json!(["TX", 0]), latent)
        } else {
            crate::jobs_video::h3_upscale_node(i, json!(["TX", 0]), latent)
        };
        crate::jobs_video::decode(&mut g, "DU", json!(["U", 0]), json!(["V", 0]), i);
        frames = json!(["DU", 0]);
    }
    let (frames, fps, audio) = crate::jobs_video::post(&mut g, frames, json!(24), Some(audio), i);
    crate::jobs_video::combine(&mut g, frames, audio, fps, i);
    // The Original is the draft itself, streamed from its latent before any finish loads a model.
    crate::jobs_video::baseline_combine(&mut g, Value::Null, None, json!(24), i);
    stream_saver(&mut g["B7"], json!(["CL", 0]));
    g
}

/// Turns a compiled house saver into the one that decodes `samples` itself, window by window.
fn stream_saver(saver: &mut Value, samples: Value) {
    saver["class_type"] = json!("DEAS_H3StreamVideoSave");
    let inputs = saver["inputs"].as_object_mut().unwrap();
    for key in ["images", "pingpong", "pass_frames"] {
        inputs.remove(key);
    }
    inputs.insert("samples".into(), samples);
    inputs.insert("vae".into(), json!(["V", 0]));
    inputs.insert("audio_vae".into(), json!(["AV", 0]));
}

/// The model files every H3 pass on an existing clip loads.
pub(crate) fn h3_files<'a>(i: &'a Value, model: &'a str) -> Vec<(&'static str, Vec<&'a str>)> {
    let s = |k: &str| i[k].as_str().unwrap_or_default();
    let encoder = s("textEncoder");
    let (encoders, types) = if is_gguf(encoder) {
        ("ggufTextEncoders", "ggufClipTypes")
    } else {
        ("textEncoders", "clipTypes")
    };
    vec![
        (
            if is_gguf(model) {
                "ggufDiffusionModels"
            } else {
                "diffusionModels"
            },
            vec![model],
        ),
        (encoders, vec![encoder]),
        (types, vec!["minimax"]),
        ("vaes", vec![s("vae"), s("audioVae")]),
    ]
}

pub(crate) fn requirements(i: &Value) -> Vec<(&'static str, Vec<&str>)> {
    fn s(v: &Value) -> &str {
        v.as_str().unwrap_or_default()
    }
    let u = &i["latentUpscale"];
    let r = &u["regenerate"];
    let own = r["model"].as_str();
    // Hi-Res Regenerate may name its own model; streamed, the clip's is then not loaded.
    let mut required = h3_files(i, own.filter(|_| streams(i)).unwrap_or(s(&i["model"])));
    if let Some(model) = own.filter(|_| !streams(i)) {
        required.push(("diffusionModels", vec![model]));
    }
    if let Some(sam) = i["faceRefine"]["samCheckpoint"].as_str() {
        required.push(("checkpoints", vec![sam]));
    }
    if let Some(references) = i["references"].as_array() {
        required.push(("images", references.iter().map(s).collect()));
    }
    required.extend(crate::jobs_video_post::requirements(&i["videoPost"]));
    if u.is_object() && !(r.is_object() && r["target"] == "Original") {
        required.push(("h3LatentUpscaleModels", vec![s(&u["model"])]));
    }
    if let Some(lora) = r["lora"].as_str() {
        required.push(("loras", vec![lora]));
    }
    required
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent() -> Value {
        json!({"recipeId":"h3-clip-refine","version":1,"family":"minimax-h3","model":"MiniMaxH3/h3.safetensors",
            "textEncoder":"qwen3vl_32b_minimax_h3_int4_convrot.safetensors","vae":"MiniMaxH3/video_vae.safetensors",
            "audioVae":"MiniMaxH3/audio_vae.safetensors","session":"my-film","clipId":"a1b2","width":1152,"height":672,"frames":124,
            "prompt":"Anna runs","seed":7,"steps":30,"sampler":"euler","scheduler":"simple","shiftVideo":10.0,"shiftAudio":3.0,
            "loras":[{"name":"style.safetensors","strength":0.8}],"outputPrefix":"raw/video/DEAS_clip_refine",
            "latentUpscale":{"model":"minimax_h3_latent_upscale_3d_conv.safetensors","regenerate":{"lora":"h3_regenerate.safetensors","target":"2K","start":0.6}}})
    }
    fn upscale() -> Value {
        let mut i = intent();
        i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscale_2d_conv.safetensors","scale":2.0,"steps":4,"denoise":0.3});
        i
    }

    #[test]
    fn an_exact_size_cuts_the_result_and_the_original() {
        let mut i = intent();
        i["width"] = json!(1920);
        i["height"] = json!(1088);
        i.as_object_mut().unwrap().remove("latentUpscale");
        i["videoPost"] = json!({"upscaleModel":"2x.safetensors"});
        let mut g = crate::jobs::compile(&i).unwrap();
        i["exactSize"] = json!({"width":1920,"height":1080});
        assert_eq!(crate::jobs::compile(&i).unwrap(), g);
        crate::exact_size::apply(&mut g, &i);
        assert_eq!(g["B7"]["inputs"]["exact_size"], "1920x1080@1920x1088");
        assert!(g.get("XS7").is_some() || g["7"]["inputs"]["exact_size"] == "1920x1080@1920x1088");
        i["exactSize"]["height"] = json!(1000);
        assert!(crate::jobs::compile(&i).unwrap_err().contains("exactSize"));
    }

    #[test]
    fn regenerate_refines_the_saved_latent_without_any_sampler() {
        let g = compile(&intent()).unwrap();
        assert_eq!(
            g["CL"]["inputs"],
            json!({"session":"my-film","clip_id":"a1b2","width":1152,"height":672,"frames":124})
        );
        assert_eq!(g["U"]["class_type"], "DaSiWaH3HiResRegenerate");
        assert_eq!(g["U"]["inputs"]["latent"], json!(["CL", 0]));
        assert_eq!(g["U"]["inputs"]["conditioning"], json!(["TX", 0]));
        assert_eq!(g["U"]["inputs"]["refine_start"], json!(0.6));
        assert_eq!(g["7"]["class_type"], "DEAS_H3StreamVideoSave");
        assert_eq!(g["7"]["inputs"]["samples"], json!(["U", 0]));
        assert!(g["7"]["inputs"].get("baseline").is_none() && g.get("B7").is_none());
        // Nothing samples a new clip, writes a checkpoint or loads the generation LoRAs.
        for n in g.as_object().unwrap().values() {
            let class = n["class_type"].as_str().unwrap();
            assert!(
                !class.contains("Sampler")
                    && !class.contains("Continuity")
                    && !class.contains("Director"),
                "{class}"
            );
            assert_ne!(class, "LoraLoaderModelOnly");
        }
        // Its own model replaces the clip's.
        let mut own = intent();
        own["latentUpscale"]["regenerate"]["model"] = json!("h3_base.safetensors");
        let g = compile(&own).unwrap();
        assert!(g.get("1").is_none());
        assert_eq!(g["RM"]["inputs"]["unet_name"], "h3_base.safetensors");
        assert!(requirements(&own).contains(&("diffusionModels", vec!["h3_base.safetensors"])));
    }

    #[test]
    fn latent_upscale_runs_on_the_shifted_model_with_its_loras() {
        let g = compile(&upscale()).unwrap();
        assert_eq!(g["U"]["class_type"], "DaSiWaH3TiledUpscale");
        assert_eq!(g["U"]["inputs"]["model"], json!(["SS", 0]));
        assert_eq!(g["SS"]["inputs"]["model"], json!(["L1", 0]));
        assert_eq!(g["U"]["inputs"]["sampler"], json!(["Q", 0]));
        assert_eq!(g["U"]["inputs"]["latent"], json!(["CL", 0]));
        assert!(g.get("Z").is_none());
    }

    /// Every finish at once on a REF2VA draft with its pictures.
    fn all_finishes() -> Value {
        let mut i = upscale();
        i["faceRefine"] = crate::jobs_face_refine::tests::block();
        i["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48},"frameGeneration":{"engine":"rife","model":"rife.safetensors","multiplier":2}});
        i["references"] = json!(["deas-inputs/anna.png", "deas-inputs/tom.png"]);
        i
    }

    #[test]
    fn frame_finishes_run_on_the_draft_in_a_generations_order() {
        let i = all_finishes();
        assert!(!streams(&i) && !crate::jobs_video::stream_decode(&i));
        let g = compile(&i).unwrap();
        // Draft -> De-rope -> faces -> re-encode -> upscale -> TVE chain, behind the Original.
        assert_eq!(g["DV"]["inputs"]["samples"], json!(["CL", 0]));
        assert_eq!(g["DRP"]["inputs"]["images"], json!(["DV", 0]));
        assert_eq!(g["DRP"]["inputs"]["samples"], json!(["CL", 0]));
        assert_eq!(g["DRP"]["inputs"]["conditioning"], json!(["TX", 0]));
        assert_eq!(g["FR"]["inputs"]["images"], json!(["DRR", 0]));
        assert_eq!(g["RE"]["inputs"]["pixels"], json!(["FR", 0]));
        assert_eq!(g["RC"]["inputs"]["audio_latent"], json!(["RS", 1]));
        assert_eq!(g["U"]["inputs"]["latent"], json!(["RC", 0]));
        assert_eq!(g["PF"]["inputs"]["images"], json!(["DU", 0]));
        assert_eq!(
            g["PG"]["inputs"],
            json!({"baseline":["B7",1],"image":["PF",0]})
        );
        assert_eq!(g["7"]["inputs"]["frame_rate"].as_f64(), Some(48.0));
        // The Original is the draft, decoded and encoded without a full frame batch.
        assert_eq!(g["B7"]["class_type"], "DEAS_H3StreamVideoSave");
        assert_eq!(g["B7"]["inputs"]["samples"], json!(["CL", 0]));
        assert_eq!(g["B7"]["inputs"]["frame_rate"], json!(24));
        assert!(g["B7"]["inputs"]["filename_prefix"]
            .as_str()
            .unwrap()
            .ends_with("_original"));
        assert!(!g.to_string().contains("ContinuityPublish"));
        // Both the pass and the face crops see the pictures, in their order.
        assert_eq!(g["TX"]["class_type"], "MiniMaxH3ReferenceToVideo");
        assert_eq!(g["RI1"]["inputs"]["image"], json!("deas-inputs/tom.png"));
        assert_eq!(
            g["TX"]["inputs"]["ref_images.ref_image_1"],
            json!(["RI1", 0])
        );
        assert_eq!(g["FRC"]["class_type"], "MiniMaxH3ReferenceToVideo");
        let needed = requirements(&i);
        for want in [
            ("diffusionModels", vec!["MiniMaxH3/h3.safetensors"]),
            (
                "checkpoints",
                vec!["SAM3/sam3.1_multiplex_fp16.safetensors"],
            ),
            (
                "images",
                vec!["deas-inputs/anna.png", "deas-inputs/tom.png"],
            ),
        ] {
            assert!(needed.contains(&want), "{want:?}");
        }
    }

    #[test]
    fn one_finish_is_enough_and_none_is_refused() {
        let mut i = intent();
        i.as_object_mut().unwrap().remove("latentUpscale");
        assert!(compile(&i).unwrap_err().contains("needs a finish"));
        let mut tve = i.clone();
        tve["videoPost"] = json!({"upscaleModel":"x2.safetensors"});
        let g = compile(&tve).unwrap();
        assert_eq!(g["PM"]["inputs"]["image"], json!(["DV", 0]));
        assert!(g.get("U").is_none() && g.get("RE").is_none());
        let mut faces = i.clone();
        faces["faceRefine"] = crate::jobs_face_refine::tests::block();
        let mut g = compile(&faces).unwrap();
        assert_eq!(g["PG"]["inputs"]["image"], json!(["FR", 0]));
        // The prepare step's saver works here too: only the crops are held beside the frames.
        crate::jobs_face_refine::save_without_copy(&mut g);
        assert_eq!(g["7"]["class_type"], "DEAS_H3FaceRefineSave");
        // An upscale alone, regenerate on its own model included, keeps the decoded frames out.
        let mut plain = intent();
        plain["references"] = json!(["deas-inputs/anna.png"]);
        let g = compile(&plain).unwrap();
        assert_eq!(g["7"]["class_type"], "DEAS_H3StreamVideoSave");
        assert!(g.get("DV").is_none() && g.get("B7").is_none());
        assert_eq!(g["TX"]["class_type"], "MiniMaxH3ReferenceToVideo");
        // With frame finishes the draft's own model is loaded beside the regenerate one.
        let mut both = intent();
        both["latentUpscale"]["regenerate"]["model"] = json!("h3_base.safetensors");
        both["faceRefine"] = crate::jobs_face_refine::tests::block();
        let g = compile(&both).unwrap();
        assert_eq!(g["SS"]["inputs"]["model"], json!(["L1", 0]));
        assert_eq!(g["U"]["inputs"]["model"], json!(["RM", 0]));
        let needed = requirements(&both);
        for model in ["MiniMaxH3/h3.safetensors", "h3_base.safetensors"] {
            assert!(
                needed.contains(&("diffusionModels", vec![model])),
                "{model}"
            );
        }
    }

    #[test]
    fn every_link_points_at_a_node_that_exists() {
        for i in [intent(), upscale(), all_finishes()] {
            let g = compile(&i).unwrap();
            for (id, node) in g.as_object().unwrap() {
                for (name, v) in node["inputs"].as_object().unwrap() {
                    if let Some([from, _]) = v.as_array().map(Vec::as_slice) {
                        assert!(g.get(from.as_str().unwrap()).is_some(), "{id}.{name}");
                    }
                }
                assert!(
                    crate::jobs_video::VIDEO_NODES.contains(&node["class_type"].as_str().unwrap())
                        || crate::jobs_face_refine::ALLOW_NODES
                            .contains(&node["class_type"].as_str().unwrap())
                        || crate::jobs::H3_EDIT_NODES
                            .contains(&node["class_type"].as_str().unwrap())
                        || crate::jobs_video_post::POST_NODES
                            .contains(&node["class_type"].as_str().unwrap())
                        || [
                            "UNETLoader",
                            "CLIPLoader",
                            "VAELoader",
                            "VAEEncode",
                            "VAEDecode",
                            "LoadImage",
                            "CheckpointLoaderSimple",
                            "CLIPTextEncode",
                            "BasicScheduler",
                            "DEAS_VideoPostprocessGate",
                        ]
                        .contains(&node["class_type"].as_str().unwrap()),
                    "{}",
                    node["class_type"]
                );
            }
        }
    }

    #[test]
    fn only_a_kept_draft_is_deleted_and_nothing_beside_it() {
        let output = tempfile::tempdir().unwrap();
        let store = output.path().join("df_h3_continuity");
        let clip = |session: &str, id: &str| {
            let folder = store.join(session).join(id);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("latent.safetensors"), b"latent").unwrap();
            std::fs::write(
                folder.join("clip.json"),
                json!({"session":session,"clip_id":id}).to_string(),
            )
            .unwrap();
            folder
        };
        let (draft, other) = (clip(DRAFT_SESSION, "a1"), clip(DRAFT_SESSION, "b2"));
        let film = clip("my-film", "a1");
        delete_draft(output.path(), "a1").unwrap();
        assert!(!draft.exists() && other.exists() && film.exists());
        assert!(delete_draft(output.path(), "a1").is_err());
        for bad in ["", "..", "../my-film/a1", "b2/x"] {
            assert!(delete_draft(output.path(), bad).is_err(), "{bad}");
        }
        // Something unknown in the folder, or a record of another clip: nothing is removed.
        std::fs::create_dir(other.join("mine")).unwrap();
        assert!(delete_draft(output.path(), "b2").is_err());
        std::fs::remove_dir(other.join("mine")).unwrap();
        std::fs::write(other.join("clip.json"), b"{}").unwrap();
        assert!(delete_draft(output.path(), "b2").is_err());
        assert!(other.join("latent.safetensors").exists());
    }

    #[test]
    fn unsafe_or_incomplete_intents_are_refused() {
        let bad = |f: &dyn Fn(&mut Value)| {
            let mut i = intent();
            f(&mut i);
            compile(&i).unwrap_err()
        };
        for (key, value) in [
            ("session", json!("../x")),
            ("clipId", json!("")),
            ("width", json!(1150)),
            ("frames", json!(125)),
            ("family", json!("ltx-2")),
            ("prompt", json!("a\0b")),
            ("extra", json!(1)),
            ("output", json!({"container":"Animated WebP"})),
            ("model", json!("../h3.safetensors")),
            ("latentUpscale", json!(null)),
            ("faceRefine", json!({})),
            ("videoPost", json!({})),
            ("references", json!([])),
            ("references", json!(["a.png"])),
            ("references", json!(["deas-inputs/../a.png"])),
            ("loras", json!([{"name":"../x.safetensors","strength":1.0}])),
        ] {
            bad(&|i| i[key] = value.clone());
        }
        // 4K from a wide draft is over the canvas limit of the shared rule only when it really is.
        assert!(
            bad(&|i| i["latentUpscale"]["regenerate"]["target"] = json!("8K"))
                .contains("latentUpscale")
        );
        let gguf = bad(&|i| i["model"] = json!("h3-Q4.gguf"));
        assert!(gguf.starts_with("MODEL_FORMAT_UNSUPPORTED"), "{gguf}");
    }

    #[test]
    fn it_is_a_video_job_that_always_streams_and_needs_its_models() {
        let i = intent();
        assert!(crate::jobs_video::is_video(&i));
        assert!(crate::jobs_video::stream_decode(&i));
        assert!(!crate::jobs_video::stream_candidate(&i));
        assert!(!crate::jobs_video::needs_source_frames(&upscale()));
        assert_eq!(
            crate::jobs_video::compile(&i).unwrap(),
            compile(&i).unwrap()
        );
        let needed = crate::jobs_video::requirements(&i);
        for want in [
            ("diffusionModels", vec!["MiniMaxH3/h3.safetensors"]),
            ("loras", vec!["h3_regenerate.safetensors"]),
            (
                "h3LatentUpscaleModels",
                vec!["minimax_h3_latent_upscale_3d_conv.safetensors"],
            ),
        ] {
            assert!(needed.contains(&want), "{want:?}");
        }
        let mut original = intent();
        original["latentUpscale"] = json!({"model":"interpolation","regenerate":{"lora":"h3_regenerate.safetensors","target":"Original"}});
        compile(&original).unwrap();
        assert!(requirements(&original)
            .iter()
            .all(|(k, _)| *k != "h3LatentUpscaleModels"));
    }

    /// Writes the graphs for `tools/validate_video_graphs.py`.
    #[test]
    #[ignore = "writes graphs for the offline Core validation"]
    fn dump_clip_refine_graphs() {
        println!(
            "GRAPHS:{}",
            json!({"h3_clip_regenerate":compile(&intent()).unwrap(),"h3_clip_upscale":compile(&upscale()).unwrap(),"h3_clip_all":compile(&all_finishes()).unwrap()})
        );
    }
}
