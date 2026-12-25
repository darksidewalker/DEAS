use super::*;
use crate::jobs::compile;
use crate::jobs_video::tests as video;

fn pass(passes: u64, steps: u64, denoise: f64) -> Value {
    json!({"passes":passes,"steps":steps,"denoise":denoise})
}
fn image() -> Value {
    json!({"recipeId":"checkpoint-text-to-image-diagnostic","version":1,
        "positivePrompt":"a cat","negativePrompt":"","checkpoint":"sd/model.safetensors",
        "seed":123,"width":1024,"height":1024,"steps":20,"cfg":7,
        "sampler":"euler","scheduler":"normal","outputPrefix":"DEAS_test"})
}
fn split(family: &str, clip: &str) -> Value {
    let mut i = image();
    i["checkpoint"] = json!("split/model.safetensors");
    i["family"] = json!(family);
    i["diffusion"] = json!({"textEncoder":"te.safetensors","clipType":clip,"vae":"vae.safetensors","family":family});
    i
}
/// Every node a node needs, itself included.
fn needs(g: &Value, id: &str) -> std::collections::BTreeSet<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut open = vec![id.to_owned()];
    while let Some(id) = open.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        for v in g[&id]["inputs"].as_object().unwrap().values() {
            if let Some(link) = v.as_array().filter(|a| a.len() == 2) {
                let to = link[0].as_str().unwrap().to_owned();
                assert!(g.get(&to).is_some(), "{id} reads the missing node {to}");
                open.push(to);
            }
        }
    }
    seen
}
/// The Original needs the first pass only; saver 7 reads everything later through the lazy gate alone.
fn original_first(g: &Value, gate: &str, passes: u64) {
    let b7 = needs(g, "B7");
    assert!(!b7.iter().any(|id| id.starts_with("MP")), "{b7:?}");
    let last = format!("MP{passes}");
    assert!(needs(g, "7").contains(&last));
    let direct: Vec<String> = g["7"]["inputs"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(|v| v.as_array().map(|a| a[0].as_str().unwrap().to_owned()))
        .collect();
    for id in direct.iter().filter(|id| *id != gate) {
        assert!(!needs(g, id).contains("MP2"), "{id} pulls the follow-ups");
    }
}

#[test]
fn off_leaves_every_graph_as_it_was() {
    let nodes = |i: &Value| compile(i).unwrap();
    for i in [image(), video::wan(), video::h3(), video::ltx()] {
        let g = nodes(&i);
        assert!(!g
            .as_object()
            .unwrap()
            .keys()
            .any(|id| id.starts_with("MP") || id.starts_with("MO") || id == "B7" || id == "PG"));
    }
}

#[test]
fn each_pass_samples_the_result_of_the_one_before_with_its_own_noise() {
    let mut i = image();
    let plain = compile(&i).unwrap();
    i["multiPass"] = pass(3, 4, 0.2);
    let g = compile(&i).unwrap();
    assert_eq!(g["5"], plain["5"]);
    for (id, from, seed) in [("MP2", "5", 124), ("MP3", "MP2", 125)] {
        let mut want = plain["5"].clone();
        for (k, v) in [
            ("latent_image", json!([from, 0])),
            ("seed", json!(seed)),
            ("steps", json!(4)),
            ("denoise", json!(0.2)),
        ] {
            want["inputs"][k] = v;
        }
        assert_eq!(g[id], want);
    }
    assert!(g.get("MP4").is_none());
    assert_eq!(g["6"]["inputs"]["samples"], json!(["MP3", 0]));
    assert_eq!(g["MO6"]["inputs"]["samples"], json!(["5", 0]));
    assert_eq!(g["B7"]["inputs"]["images"], json!(["MO6", 0]));
    assert_eq!(g["B7"]["inputs"]["filename_prefix"], "DEAS_test_original");
    assert_eq!(
        g["PG"]["inputs"],
        json!({"baseline":["B7",0],"image":["6",0]})
    );
    original_first(&g, "PG", 3);
    // The largest seed wraps instead of leaving the accepted range.
    i["seed"] = json!(9_007_199_254_740_991u64);
    assert_eq!(compile(&i).unwrap()["MP2"]["inputs"]["seed"], 0);
}

#[test]
fn values_outside_the_law_are_refused() {
    let mut i = image();
    for bad in [
        pass(1, 4, 0.2),
        pass(7, 4, 0.2),
        pass(2, 0, 0.2),
        pass(2, 151, 0.2),
        pass(2, 4, 0.0),
        pass(2, 4, 1.0),
        json!({"passes":2,"steps":4}),
        json!({"passes":2.5,"steps":4,"denoise":0.2}),
        json!({"passes":2,"steps":4,"denoise":"0.2"}),
        json!({"passes":2,"steps":4,"denoise":0.2,"extra":1}),
        json!({"passes":2,"steps":2,"denoise":0.2,"sigmas":[0.5,0.2,0]}),
        json!(true),
        Value::Null,
    ] {
        i["multiPass"] = bad.clone();
        assert!(compile(&i).unwrap_err().contains("multiPass"), "{bad}");
        let mut v = video::wan();
        v["multiPass"] = bad.clone();
        assert!(compile(&v).unwrap_err().contains("multiPass"), "{bad}");
    }
}

#[test]
fn a_fixed_schedule_continues_with_its_own_tail() {
    let mut i = image();
    i["steps"] = json!(4);
    i["sigmas"] = json!([1.0, 0.9, 0.7, 0.4, 0]);
    i["multiPass"] = pass(2, 2, 0.4);
    assert!(compile(&i).unwrap_err().contains("sigmas"));
    i["multiPass"]["sigmas"] = json!([0.7, 0.4, 0]);
    let g = compile(&i).unwrap();
    assert_eq!(g["MPZ"]["inputs"]["sigmas"], "0.7, 0.4, 0");
    assert_eq!(
        g["MP2"]["inputs"],
        json!({"noise":["MPN2",0],"guider":["G",0],"sampler":["Q",0],"sigmas":["MPZ",0],"latent_image":["5",0]})
    );
    assert_eq!(g["MPN2"]["inputs"]["noise_seed"], 124);
    assert_eq!(g["Z"]["inputs"]["sigmas"], "1, 0.9, 0.7, 0.4, 0");
}

#[test]
fn a_family_scheduler_without_denoise_is_split() {
    let mut i = split("flux2", "flux2");
    i["multiPass"] = pass(2, 4, 0.2);
    let g = compile(&i).unwrap();
    assert_eq!(g["MPZ"]["class_type"], "Flux2Scheduler");
    assert_eq!(g["MPZ"]["inputs"]["steps"], 20);
    assert_eq!(g["MPS"]["inputs"], json!({"sigmas":["MPZ",0],"step":16}));
    assert_eq!(g["MP2"]["inputs"]["sigmas"], json!(["MPS", 1]));
}

/// Every image family the app declares compiles with follow-up passes, each keeping its own Original.
#[test]
fn every_image_family_takes_follow_up_passes() {
    let families: Value =
        serde_json::from_str(include_str!("../../src/families/builtin.json")).unwrap();
    let mut seen = 0;
    for f in families.as_array().unwrap() {
        let id = f["id"].as_str().unwrap();
        let image_family = f["pipelines"]
            .as_array()
            .is_some_and(|p| p.contains(&json!("t2i")));
        if !image_family {
            continue;
        }
        let mut i = if f["loader"] == "checkpoint" {
            let mut i = image();
            i["family"] = json!(id);
            i
        } else {
            split(id, f["clipType"].as_str().unwrap())
        };
        if let Some(sigmas) = f.get("sigmas") {
            i["sigmas"] = sigmas.clone();
            i["steps"] = json!(sigmas.as_array().unwrap().len() - 1);
        }
        i["multiPass"] = pass(3, 2, 0.2);
        if f.get("sigmas").is_some() {
            i["multiPass"]["sigmas"] = json!([0.7, 0.4, 0]);
        }
        let g = compile(&i).unwrap_or_else(|e| panic!("{id}: {e}"));
        original_first(&g, "PG", 3);
        // Model, prompts and CFG are the first pass's own.
        for key in ["model", "positive", "negative", "cfg", "guider"] {
            assert_eq!(g["MP2"]["inputs"][key], g["5"]["inputs"][key], "{id} {key}");
        }
        seen += 1;
    }
    assert!(seen > 20, "{seen}");
}

#[test]
fn inpaint_keeps_mask_crop_and_composite_for_both_results() {
    let mut i = image();
    i["inputImage"] = json!("source.png");
    i["denoise"] = json!(0.6);
    i["inputMask"] = json!("deas-masks/12345678-1234-1234-1234-123456789abc.png");
    i["inpaintCrop"] =
        json!({"x":0,"y":0,"width":512,"height":512,"targetWidth":1024,"targetHeight":1024});
    i["options"] = json!({"vaeTile":512});
    let plain = compile(&i).unwrap();
    i["multiPass"] = pass(2, 4, 0.2);
    let g = compile(&i).unwrap();
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["X", 0]));
    assert_eq!(g["B7"]["inputs"]["images"], json!(["MOY", 0]));
    let mut composite = plain["Y"].clone();
    composite["inputs"]["source"] = json!(["MOIR", 0]);
    assert_eq!(g["MOY"], composite);
    assert_eq!(g["Y"], plain["Y"]);
    assert_eq!(g["MO6"]["class_type"], "VAEDecodeTiled");
    assert_eq!(g["PG"]["inputs"]["image"], json!(["Y", 0]));
    original_first(&g, "PG", 2);
}

#[test]
fn refine_works_on_the_last_pass_and_lying_sigma_stays_on_the_first() {
    let mut i = image();
    i["refine"] = json!({"width":1536,"height":1536,"denoise":0.3});
    i["multiPass"] = pass(2, 4, 0.2);
    i["lyingSigma"] = json!({"factor":-0.05,"startPercent":0.1,"endPercent":0.9});
    let g = compile(&i).unwrap();
    assert_eq!(g["RS"]["inputs"]["image"], json!(["6", 0]));
    assert_eq!(g["6"]["inputs"]["samples"], json!(["MP2", 0]));
    assert_eq!(g["PG"]["inputs"]["image"], json!(["R6", 0]));
    assert_eq!(g["5"]["inputs"]["sampler"], json!(["LS", 0]));
    assert_eq!(g["MP2"]["class_type"], "KSampler");
    original_first(&g, "PG", 2);
}

#[test]
fn regions_and_references_reach_the_follow_up_passes() {
    let mut i = split("krea-2", "krea2");
    i["regions"] = json!([{"area":{"x":0,"y":0,"width":0.5,"height":1},"prompt":"a red door"}]);
    i["nativeImageReference"] = json!({"method":"krea-2","images":["ref.png"]});
    i["multiPass"] = pass(2, 4, 0.2);
    let g = compile(&i).unwrap();
    assert_eq!(g["MP2"]["inputs"]["positive"], g["5"]["inputs"]["positive"]);
    assert_eq!(g["MP2"]["inputs"]["negative"], json!(["QI", 1]));
    original_first(&g, "PG", 2);
}

#[test]
fn h3_stills_keep_the_audio_video_latent_whole() {
    let base = crate::jobs::tests::h3_still_intent();
    for (refs, denoise) in [(true, 1.0), (false, 1.0), (false, 0.5)] {
        for extra in ["", "face", "upscale", "both", "rtx"] {
            let mut i = base.clone();
            i["family"] = json!("minimax-h3");
            i["denoise"] = json!(denoise);
            if !refs {
                i.as_object_mut().unwrap().remove("nativeImageReference");
            }
            if ["face", "both"].contains(&extra) {
                i["faceRefine"] = crate::jobs_face_refine::tests::block();
            }
            if ["upscale", "both"].contains(&extra) {
                i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":4,"denoise":0.35});
            }
            if extra == "rtx" {
                i["rtxPost"] = json!({"denoise":"High"});
            }
            i["multiPass"] = pass(3, 2, 0.2);
            let g = compile(&i).unwrap_or_else(|e| panic!("{refs} {extra}: {e}"));
            assert_eq!(g["MP2"]["inputs"]["latent_image"], json!(["5", 0]));
            assert_eq!(g["MPZ"]["class_type"], "BasicScheduler");
            assert_eq!(g["MPZ"]["inputs"]["denoise"], 0.2);
            assert_eq!(g["MOSEP"]["inputs"]["av_latent"], json!(["5", 0]));
            original_first(&g, "PG", 3);
        }
    }
    // The Director still.
    for upscale in [false, true] {
        let mut i = base.clone();
        i["family"] = json!("minimax-h3");
        i["inputImage"] = json!("deas-inputs/src.png");
        i["h3Edit"]["ref2img"] = json!(true);
        i["h3Edit"]["audioVae"] = json!("h3_audio.safetensors");
        if upscale {
            i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":4,"denoise":0.35});
        }
        i["multiPass"] = pass(2, 2, 0.2);
        let g = compile(&i).unwrap();
        assert_eq!(g["SP"]["inputs"]["sampled"], json!(["MP2", 0]));
        original_first(&g, "PG", 2);
    }
}

#[test]
fn wan_follow_ups_run_on_the_low_noise_model() {
    let mut i = video::wan();
    let plain = compile(&i).unwrap();
    let (steps, high) = (
        i["steps"].as_u64().unwrap(),
        i["wan"]["refinerStep"].as_u64().unwrap(),
    );
    i["multiPass"] = pass(3, 3, 0.2);
    let g = compile(&i).unwrap();
    assert_eq!((&g["KH"], &g["KL"]), (&plain["KH"], &plain["KL"]));
    let m = &g["MP2"]["inputs"];
    assert_eq!(m["model"], json!(["SL", 0]));
    assert_eq!(m["positive"], json!(["W", 0]));
    assert_eq!(m["latent_image"], json!(["KL", 0]));
    assert_eq!(
        (&m["add_noise"], &m["steps"], &m["start_at_step"]),
        (&json!("enable"), &json!(15), &json!(12))
    );
    assert_eq!(g["B7"]["inputs"]["images"], json!(["MO6", 0]));
    original_first(&g, "PG", 3);
    // Above the expert switch the high-noise model would be needed.
    i["multiPass"]["denoise"] = json!(1.0 - high as f64 / steps as f64 + 0.01);
    assert!(compile(&i).unwrap_err().contains("low-noise"));
    i["multiPass"]["denoise"] = json!(0.2);
    i["streamDecode"] = json!(true);
    assert!(compile(&i).unwrap_err().contains("stream saver"));
    i.as_object_mut().unwrap().remove("streamDecode");
    assert!(!crate::jobs_video::stream_candidate(&i));
}

#[test]
fn h3_video_keeps_sound_and_later_stages_behind_the_original() {
    let upscale =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":3,"denoise":0.3});
    for (face, up, derope, stream) in [
        (false, false, false, false),
        (true, false, false, false),
        (false, true, false, false),
        (true, true, true, false),
        (false, false, true, false),
        (false, true, false, true),
    ] {
        let mut i = video::h3();
        i["multiPass"] = pass(2, 2, 0.2);
        if face {
            i["faceRefine"] = crate::jobs_face_refine::tests::block();
        }
        if up {
            i["latentUpscale"] = upscale.clone();
        }
        if derope {
            i["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
        }
        if stream {
            i["streamDecode"] = json!(true);
        }
        let g = compile(&i).unwrap_or_else(|e| panic!("{face} {up} {derope} {stream}: {e}"));
        assert_eq!(g["SP"]["inputs"]["sampled"], json!(["MP2", 0]));
        assert_eq!(g["MP2"]["inputs"]["guider"], json!(["B", 0]));
        let b7 = needs(&g, "B7");
        assert!(!b7.contains("MP2") && !b7.contains("SP"), "{b7:?}");
        if stream {
            // The saver's own lazy latent waits for `baseline`.
            assert_eq!(g["B7"]["inputs"]["samples"], json!(["5", 0]));
            assert_eq!(g["7"]["inputs"]["baseline"], json!(["B7", 1]));
        } else {
            assert_eq!(g["B7"]["inputs"]["audio"], json!(["MOD", 1]));
            assert_eq!(g["7"]["inputs"]["audio"], json!(["PG", 1]));
            original_first(&g, "PG", 2);
        }
    }
}

#[test]
fn hyperflow_samples_the_end_of_its_stored_schedule() {
    let mut i = video::h3();
    i["family"] = json!("minimax-h3-hyperflow");
    i["model"] = json!("MiniMaxH3/hyperflow_flash.gguf");
    i["steps"] = json!(6);
    i["sampler"] = json!("euler");
    i["multiPass"] = pass(2, 2, 0.2);
    assert!(compile(&i).unwrap_err().contains("stored 6-step schedule"));
    i["multiPass"]["steps"] = json!(1);
    let g = compile(&i).unwrap();
    assert_eq!(g["MPS"]["inputs"], json!({"sigmas":["Z",0],"step":5}));
    assert_eq!(g["MP2"]["inputs"]["sigmas"], json!(["MPS", 1]));
}

#[test]
fn blocked_videos_name_their_reason() {
    let mut i = video::ltx();
    i["multiPass"] = pass(2, 4, 0.2);
    assert!(compile(&i).unwrap_err().contains("ltx.passes"));
    for (source, capture) in [("", true), ("clip-1", true)] {
        let mut i = video::h3();
        i["h3"]["continuity"] = json!({"session":"s","sourceId":source,"capture":capture,"action":"","outputMode":"full"});
        i["multiPass"] = pass(2, 4, 0.2);
        assert!(compile(&i).unwrap_err().contains("Continuity"));
    }
}

#[test]
fn the_running_pass_is_named_only_inside_a_chain() {
    let mut i = image();
    assert_eq!(pass_of(&compile(&i).unwrap(), "5"), None);
    i["multiPass"] = pass(3, 4, 0.2);
    let g = compile(&i).unwrap();
    assert_eq!(pass_of(&g, "5"), Some((1, 3)));
    assert_eq!(pass_of(&g, "MP3"), Some((3, 3)));
    for other in ["6", "MPZ", "MO6", "B7", "MP4"] {
        assert_eq!(pass_of(&g, other), None, "{other}");
    }
}

fn shared_cases() -> Vec<(&'static str, Value)> {
    let mut plain = image();
    plain["multiPass"] = pass(3, 4, 0.2);
    let mut inpaint = image();
    inpaint["inputImage"] = json!("source.png");
    inpaint["denoise"] = json!(0.6);
    inpaint["inputMask"] = json!("deas-masks/12345678-1234-1234-1234-123456789abc.png");
    inpaint["inpaintCrop"] =
        json!({"x":0,"y":0,"width":512,"height":512,"targetWidth":1024,"targetHeight":1024});
    inpaint["options"] = json!({"vaeTile":512});
    inpaint["refine"] = json!({"width":1536,"height":1536,"denoise":0.3});
    inpaint["multiPass"] = pass(2, 4, 0.2);
    let mut lying = plain.clone();
    lying["lyingSigma"] = json!({"factor":-0.05,"startPercent":0.1,"endPercent":0.9});
    let mut turbo = split("qwen-image-2.1-turbo", "qwen_image");
    turbo["steps"] = json!(4);
    turbo["sigmas"] = json!([1, 0.9, 0.7, 0.4, 0]);
    turbo["nativeImageReference"] = json!({"method":"qwen-image-2.1","images":["ref.png"]});
    turbo["multiPass"] = json!({"passes":2,"steps":2,"denoise":0.4,"sigmas":[0.7,0.4,0]});
    let mut flux = split("flux2", "flux2");
    flux["multiPass"] = pass(2, 4, 0.2);
    let mut regions = split("krea-2", "krea2");
    regions["regions"] =
        json!([{"area":{"x":0,"y":0,"width":0.5,"height":1},"prompt":"a red door"}]);
    regions["nativeImageReference"] = json!({"method":"krea-2","images":["ref.png"]});
    regions["multiPass"] = pass(2, 4, 0.2);
    vec![
        ("plain", plain),
        ("inpaint-refine", inpaint),
        ("lying-sigma", lying),
        ("fixed-schedule-reference", turbo),
        ("family-scheduler", flux),
        ("regions-reference", regions),
    ]
}

/// `tests/multiPass.test.ts` compiles the same intents and must reach the same graphs.
/// `DEAS_WRITE_FIXTURE=1 cargo test --lib shared_graphs` writes the file again.
#[test]
fn shared_graphs_match_typescript() {
    let cases: Vec<Value> = shared_cases()
        .into_iter()
        .map(
            |(name, intent)| json!({"name":name,"graph":compile(&intent).unwrap(),"intent":intent}),
        )
        .collect();
    if std::env::var_os("DEAS_WRITE_FIXTURE").is_some() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tests/fixtures/multi-pass.json"
        );
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
        return;
    }
    let fixture: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/multi-pass.json")).unwrap();
    assert_eq!(json!(cases), fixture);
}

/// Video graphs whose follow-up passes the Studio reads back from a file (`imageMetadata.ts`).
#[test]
fn saved_video_graphs_are_the_ones_studio_reads() {
    let mut wan = video::wan();
    wan["multiPass"] = pass(3, 3, 0.35);
    let mut h3 = video::h3();
    h3["multiPass"] = pass(2, 2, 0.2);
    let mut flash = video::h3();
    flash["family"] = json!("minimax-h3-hyperflow");
    flash["model"] = json!("MiniMaxH3/hyperflow_flash.gguf");
    flash["steps"] = json!(6);
    flash["sampler"] = json!("euler");
    flash["multiPass"] = pass(2, 1, 0.2);
    let cases: Vec<Value> = [wan, h3, flash]
        .iter()
        .map(|i| json!({"multiPass":i["multiPass"],"family":i["family"],"graph":compile(i).unwrap()}))
        .collect();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tests/fixtures/multi-pass-video.json"
    );
    if std::env::var_os("DEAS_WRITE_FIXTURE").is_some() {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
        return;
    }
    let fixture: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(json!(cases), fixture);
}
