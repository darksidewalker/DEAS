//! Refine a saved clip (`h3-clip-refine`, PLAN V-20, issue #96): a finished H3 Continuity checkpoint is the draft, and only
//! the finish runs - Hi-Res Regenerate or the learned latent upscale - without sampling the clip again. The checkpoint is
//! read, never written, so every pass starts from the same draft. The result streams from the latent into the encoder.
//! The clip's references and frames are not stored with it: the pass is conditioned on its text, plus the reference pictures
//! the caller names in `references` (in the clip's own `<Picture N>` order).
use crate::jobs::{comfy_model_name, is_gguf, safe_output_prefix};
use serde_json::{json, Value};

pub(crate) const LOAD_NODE: &str = "DEAS_H3ClipLoad";
const REQUIRED: [&str; 20] = [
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
    "latentUpscale",
];
const OPTIONAL: [&str; 5] = ["loras", "options", "outputPrefix", "output", "references"];
/// Core `MiniMaxH3ReferenceToVideo` takes up to nine reference pictures.
const MAX_REFERENCES: usize = 9;

pub(crate) fn is_clip_refine(i: &Value) -> bool {
    i["recipeId"] == "h3-clip-refine"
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
        && i.get("references").is_none_or(|r| {
            r.as_array().is_some_and(|a| {
                (1..=MAX_REFERENCES).contains(&a.len())
                    && a.iter().all(|f| {
                        f.as_str().is_some_and(|s| {
                            s.starts_with("deas-inputs/") && crate::jobs::model_name(s)
                        })
                    })
            })
        })
        && i.get("options").is_none_or(crate::jobs::valid_options)
        && i.get("outputPrefix")
            .is_none_or(|p| p.as_str().is_some_and(safe_output_prefix))
        && i.get("output").is_none_or(|o| {
            // The streaming saver writes videos only.
            crate::jobs_video::valid_output(o)
                && !matches!(
                    o["container"].as_str(),
                    Some("Animated WebP" | "Animated AVIF")
                )
        })
}

fn valid_loras(i: &Value) -> Result<(), String> {
    let Some(loras) = i.get("loras") else {
        return Ok(());
    };
    let rows = loras
        .as_array()
        .filter(|a| a.len() <= crate::jobs::MAX_RUN_LORAS)
        .ok_or("Invalid h3-clip-refine LoRAs")?;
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
            _ => return Err("Invalid h3-clip-refine LoRAs".into()),
        }
    }
    Ok(())
}

pub(crate) fn compile(i: &Value) -> Result<Value, String> {
    if !valid(i) {
        return Err("Invalid h3-clip-refine intent".into());
    }
    valid_loras(i)?;
    if i.get("latentUpscale").is_none_or(|u| !u.is_object()) {
        return Err("Refining a saved clip needs a latent upscale or Hi-Res Regenerate".into());
    }
    crate::jobs_video::validate_latent_upscale(i, "minimax-h3")?;
    let regenerate = i["latentUpscale"].get("regenerate").is_some();
    let mut g = json!({
        "1":crate::jobs_video::unet_loader("minimax-h3", &i["model"]),
        "C":crate::jobs::clip_loader(&i["textEncoder"], &json!("minimax")),
        "V":{"class_type":"VAELoader","inputs":{"vae_name":i["vae"]}},
        "AV":{"class_type":"VAELoader","inputs":{"vae_name":i["audioVae"]}},
        "N":{"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}},
        "CL":{"class_type":LOAD_NODE,"inputs":{"session":i["session"],"clip_id":i["clipId"],"width":i["width"],"height":i["height"],"frames":i["frames"]}},
        // Text only, as the face pass does it: no frame is attached, so the encoder reads the prompt alone.
        "TX":{"class_type":"MiniMaxH3ImageToVideo","inputs":{"clip":["C",0],"vae":["V",0],"prompt":i["prompt"],"width":i["width"],"height":i["height"],"length":5}},
    });
    if let Some(references) = i["references"].as_array() {
        // The same-run finish is conditioned on them too; without them a redrawn face loses its likeness.
        let mut inputs = g["TX"]["inputs"].take();
        inputs["ref_image_size"] = json!("match");
        for (n, file) in references.iter().enumerate() {
            let id = format!("TXI{n}");
            inputs[format!("ref_images.ref_image_{n}")] = json!([id, 0]);
            g[&id] = json!({"class_type":"LoadImage","inputs":{"image":file}});
        }
        g["TX"] = json!({"class_type":"MiniMaxH3ReferenceToVideo","inputs":inputs});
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
    let saver = &mut g["7"];
    saver["class_type"] = json!("DEAS_H3StreamVideoSave");
    let inputs = saver["inputs"].as_object_mut().unwrap();
    for key in ["images", "pingpong", "pass_frames"] {
        inputs.remove(key);
    }
    inputs.insert("samples".into(), json!(["U", 0]));
    inputs.insert("vae".into(), json!(["V", 0]));
    inputs.insert("audio_vae".into(), json!(["AV", 0]));
    Ok(g)
}

pub(crate) fn requirements(i: &Value) -> Vec<(&'static str, Vec<&str>)> {
    fn s(v: &Value) -> &str {
        v.as_str().unwrap_or_default()
    }
    let u = &i["latentUpscale"];
    let r = &u["regenerate"];
    // Hi-Res Regenerate may name its own model; then the clip's is not loaded.
    let model = r["model"].as_str().unwrap_or_else(|| s(&i["model"]));
    let encoder = s(&i["textEncoder"]);
    let (encoders, types) = if is_gguf(encoder) {
        ("ggufTextEncoders", "ggufClipTypes")
    } else {
        ("textEncoders", "clipTypes")
    };
    let mut required = vec![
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
        ("vaes", vec![s(&i["vae"]), s(&i["audioVae"])]),
    ];
    if !(r.is_object() && r["target"] == "Original") {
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

    #[test]
    fn named_reference_pictures_condition_the_pass_in_their_order() {
        assert_eq!(
            compile(&intent()).unwrap()["TX"]["class_type"],
            "MiniMaxH3ImageToVideo"
        );
        for mut i in [intent(), upscale()] {
            i["references"] = json!(["deas-inputs/anna.png", "deas-inputs/coat.png"]);
            let g = compile(&i).unwrap();
            let inputs = &g["TX"]["inputs"];
            assert_eq!(g["TX"]["class_type"], "MiniMaxH3ReferenceToVideo");
            assert_eq!(inputs["prompt"], "Anna runs");
            assert_eq!(inputs["ref_images.ref_image_0"], json!(["TXI0", 0]));
            assert_eq!(inputs["ref_images.ref_image_1"], json!(["TXI1", 0]));
            assert_eq!(g["TXI0"]["inputs"]["image"], "deas-inputs/anna.png");
            assert_eq!(g["TXI1"]["inputs"]["image"], "deas-inputs/coat.png");
            assert_eq!(g["U"]["inputs"]["conditioning"], json!(["TX", 0]));
        }
    }

    #[test]
    fn every_link_points_at_a_node_that_exists() {
        let mut referenced = intent();
        referenced["references"] = json!(["deas-inputs/anna.png"]);
        for i in [intent(), upscale(), referenced] {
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
                        || [
                            "UNETLoader",
                            "CLIPLoader",
                            "VAELoader",
                            "LoadImage",
                            "MiniMaxH3ReferenceToVideo",
                        ]
                        .contains(&node["class_type"].as_str().unwrap()),
                    "{}",
                    node["class_type"]
                );
            }
        }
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
            ("references", json!([])),
            ("references", json!(["anna.png"])),
            ("references", json!(["deas-inputs/../anna.png"])),
            ("references", json!(vec!["deas-inputs/a.png"; 10])),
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
            json!({"h3_clip_regenerate":compile(&intent()).unwrap(),"h3_clip_upscale":compile(&upscale()).unwrap()})
        );
    }
}
