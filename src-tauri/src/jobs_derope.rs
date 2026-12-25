//! De-rope an existing H3 video (`h3-derope`, PLAN P-04): the finished clip is encoded again and that latent takes the
//! place of the sampled one, so the motion oracle and the second pass of `videoPost.derope` run on it unchanged. The clip
//! keeps its length and its own sound; the pass is conditioned on a prompt alone (its references are not in the file).
use crate::jobs::{comfy_model_name, is_gguf, model_name, safe_output_prefix};
use serde_json::{json, Value};

/// Reads the video as an H3 baseline: 24 fps, /32 edges, at most 362 frames, held to the 17k+5 grid.
pub(crate) const SOURCE_NODE: &str = "DEAS_H3SourceClip";
const REQUIRED: [&str; 14] = [
    "recipeId",
    "version",
    "family",
    "model",
    "textEncoder",
    "vae",
    "audioVae",
    "sourceVideo",
    "prompt",
    "seed",
    "sampler",
    "scheduler",
    "shiftVideo",
    "shiftAudio",
];
const OPTIONAL: [&str; 5] = ["derope", "loras", "options", "outputPrefix", "output"];

pub(crate) fn is_derope(i: &Value) -> bool {
    i["recipeId"] == "h3-derope"
}

pub(crate) fn compile(i: &Value) -> Result<Value, String> {
    let text = |k: &str| i[k].as_str().unwrap_or_default();
    let shift = |k: &str| {
        i[k].as_f64()
            .is_some_and(|n| n.is_finite() && (0.01..=100.0).contains(&n))
    };
    let ok = i.as_object().is_some_and(|o| {
        REQUIRED.iter().all(|k| o.contains_key(*k))
            && o.contains_key("derope")
            && o.keys()
                .all(|k| REQUIRED.contains(&k.as_str()) || OPTIONAL.contains(&k.as_str()))
    }) && i["version"].as_u64() == Some(1)
        && i["family"] == "minimax-h3"
        && ["model", "textEncoder", "vae", "audioVae"]
            .iter()
            .all(|k| comfy_model_name(text(k)))
        && model_name(text("sourceVideo"))
        && !text("sourceVideo").contains(['/', '[', ']'])
        && i["prompt"]
            .as_str()
            .is_some_and(|p| p.encode_utf16().count() <= 16384 && !p.contains('\0'))
        && i["seed"].as_u64().is_some()
        && [text("sampler"), text("scheduler")]
            .iter()
            .all(|s| !s.is_empty() && s.len() <= 64)
        && shift("shiftVideo")
        && shift("shiftAudio")
        && i.get("options").is_none_or(crate::jobs::valid_options)
        && i.get("outputPrefix")
            .is_none_or(|p| p.as_str().is_some_and(safe_output_prefix))
        && i.get("output").is_none_or(crate::jobs_video::valid_output);
    if !ok {
        return Err("Invalid h3-derope intent".into());
    }
    crate::jobs_clip_refine::valid_loras(i)?;
    let post = json!({"derope":i["derope"]});
    crate::jobs_video_post::validate(&post)?;
    if let Some(lora) = i["derope"]["lora"].as_str() {
        crate::jobs::validate_lora_format(lora)?;
        if is_gguf(text("model")) {
            return Err("MODEL_FORMAT_UNSUPPORTED: LoRA on a GGUF base is not proven".into());
        }
    }
    let mut run = i.clone();
    run["frameRate"] = json!(24);
    // The pass builds its own schedule; the generation's step count is not in a finished file.
    run["steps"] = json!(25);
    let i = &run;
    let mut g = json!({
        "1":crate::jobs_video::unet_loader("minimax-h3", &i["model"]),
        "C":crate::jobs::clip_loader(&i["textEncoder"], &json!("minimax")),
        "V":{"class_type":"VAELoader","inputs":{"vae_name":i["vae"]}},
        "AV":{"class_type":"VAELoader","inputs":{"vae_name":i["audioVae"]}},
        "N":{"class_type":"RandomNoise","inputs":{"noise_seed":i["seed"]}},
        "Q":{"class_type":"KSamplerSelect","inputs":{"sampler_name":i["sampler"]}},
        "2":{"class_type":"LoadVideo","inputs":{"file":i["sourceVideo"]}},
        "SRC":{"class_type":SOURCE_NODE,"inputs":{"video":["2",0]}},
        // The oracle reads the motion from a latent of these very frames.
        "SE":{"class_type":"VAEEncode","inputs":{"pixels":["SRC",0],"vae":["V",0]}},
        // Text only: no picture is attached, so the size here changes nothing.
        "TX":{"class_type":"MiniMaxH3ImageToVideo","inputs":{"clip":["C",0],"vae":["V",0],"prompt":i["prompt"],"width":768,"height":768,"length":5}},
    });
    let model = crate::jobs_video::model_chain(
        &mut g,
        "",
        json!(["1", 0]),
        None,
        i,
        "MiniMaxChunkFeedForward",
        "seq_threshold",
    );
    let model = crate::jobs_video::h3_schedule(
        &mut g,
        model,
        "minimax-h3",
        i,
        &i["shiftVideo"],
        &i["shiftAudio"],
    );
    // The pass has its own schedule (`DRZ`).
    g.as_object_mut().unwrap().remove("Z");
    let frames = crate::jobs_video::derope(
        &mut g,
        json!(["SRC", 0]),
        json!(["SRC", 1]),
        model,
        (json!(["SE", 0]), json!(["TX", 0])),
        &i["derope"],
        i,
    );
    // Off the 17k+5 grid again: the clip ends where the source ends.
    g["CUT"] = json!({"class_type":"ImageFromBatch","inputs":{"image":frames,"batch_index":0,"length":["SRC",2]}});
    crate::jobs_face_refine::gate(&mut g, json!(["CUT", 0]));
    crate::jobs_video::combine(
        &mut g,
        json!(["PG", 0]),
        Some(json!(["SRC", 1])),
        json!(24),
        i,
    );
    crate::jobs_face_refine::source_baseline(&mut g, i, json!(0.0), json!(0.0), 1);
    Ok(g)
}

pub(crate) fn requirements(i: &Value) -> Vec<(&'static str, Vec<&str>)> {
    fn s(v: &Value) -> &str {
        v.as_str().unwrap_or_default()
    }
    let mut required = crate::jobs_clip_refine::h3_files(i, s(&i["model"]));
    required.push(("videos", vec![s(&i["sourceVideo"])]));
    if let Some(lora) = i["derope"]["lora"].as_str() {
        required.push(("loras", vec![lora]));
    }
    required
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent() -> Value {
        json!({"recipeId":"h3-derope","version":1,"family":"minimax-h3","model":"MiniMaxH3/h3.safetensors",
            "textEncoder":"qwen3vl_32b_minimax_h3_int4_convrot.safetensors","vae":"MiniMaxH3/video_vae.safetensors",
            "audioVae":"MiniMaxH3/audio_vae.safetensors","sourceVideo":"take.mp4","prompt":"a kick","seed":7,"sampler":"euler",
            "scheduler":"simple","shiftVideo":12.0,"shiftAudio":3.0,"derope":{"preset":"balanced","inject":0.48}})
    }

    #[test]
    fn the_second_pass_reads_a_latent_of_the_sources_own_frames() {
        let g = crate::jobs::compile(&intent()).unwrap();
        assert_eq!(
            g["DRP"]["inputs"],
            json!({"images":["SRC",0],"samples":["SE",0],"vae":["V",0],"preset":"balanced","frame_rate":24,
                "audio":["SRC",1],"audio_vae":["AV",0],"conditioning":["TX",0],"keep_keyframes":true})
        );
        assert_eq!(g["SE"]["inputs"], json!({"pixels":["SRC",0],"vae":["V",0]}));
        assert_eq!(
            g["DRZ"]["inputs"],
            json!({"model":["SS",0],"scheduler":"simple","steps":25,"denoise":1.0})
        );
        // Padding off, then behind the Original, with the source's own sound.
        assert_eq!(
            g["CUT"]["inputs"],
            json!({"image":["DRR",0],"batch_index":0,"length":["SRC",2]})
        );
        assert_eq!(
            g["PG"]["inputs"],
            json!({"baseline":["B7",1],"image":["CUT",0]})
        );
        assert_eq!(g["7"]["inputs"]["audio"], json!(["SRC", 1]));
        assert_eq!(g["B7"]["class_type"], "DEAS_SourceVideoStreamSave");
        assert_eq!(g["B7"]["inputs"]["video"], json!(["2", 0]));
        for (id, node) in g.as_object().unwrap() {
            for (name, v) in node["inputs"].as_object().unwrap() {
                if let Some([from, _]) = v.as_array().map(Vec::as_slice) {
                    assert!(g.get(from.as_str().unwrap()).is_some(), "{id}.{name}");
                }
            }
        }
        assert!(crate::jobs_video::is_video(&intent()));
    }

    #[test]
    fn a_turbo_pass_and_the_background_switch_work_as_after_a_generation() {
        let mut i = intent();
        i["derope"]["lora"] = json!("h3_turbo.safetensors");
        i["derope"]["keepBackground"] = json!(true);
        i["loras"] = json!([{"name":"h3_turbo.safetensors","strength":0.5}]);
        let g = compile(&i).unwrap();
        assert_eq!(g["DRL"]["inputs"]["strength_model"], json!(0.5));
        assert_eq!(g["DRZ"]["inputs"]["steps"], json!(6));
        assert_eq!(g["DRR"]["inputs"]["baseline"], json!(["SRC", 0]));
        assert!(requirements(&i).contains(&("loras", vec!["h3_turbo.safetensors"])));
        assert!(requirements(&i).contains(&("videos", vec!["take.mp4"])));
    }

    #[test]
    fn unsafe_or_incomplete_intents_are_refused() {
        for (key, value) in [
            ("sourceVideo", json!("../take.mp4")),
            ("sourceVideo", json!("sub/take.mp4")),
            ("family", json!("minimax-h3-hyperflow")),
            ("prompt", json!("a\0b")),
            ("derope", json!({"preset":"loud","inject":0.48})),
            ("derope", json!(null)),
            ("steps", json!(8)),
            ("shiftVideo", json!(0)),
            ("output", json!({"codec":"nope"})),
        ] {
            let mut i = intent();
            i[key] = value;
            assert!(compile(&i).is_err(), "{i}");
        }
        for key in REQUIRED {
            let mut i = intent();
            i.as_object_mut().unwrap().remove(key);
            assert!(compile(&i).is_err(), "{key}");
        }
    }
}
