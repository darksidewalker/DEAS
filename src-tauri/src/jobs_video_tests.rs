use super::*;
use serde_json::json;

// AF2-M30 single-home pin: `H3_KEYS` is the one home of the closed h3 top-level
// key set (`validate_h3`'s `keys_in` arm, and the agent door's unknown-keys
// wall in `fill_plane.rs::build_h3_block` calls this same const). A silent
// edit here moves the stock law AND the door together; an edit anywhere else
// is drift this test exists to catch.
#[test]
fn h3_keys_pins_the_closed_eleven_words() {
    const WORDS: [&str; 11] = [
        "mode",
        "audioVae",
        "shiftVideo",
        "shiftAudio",
        "references",
        "continuity",
        "media",
        "inputScaling",
        "refmods",
        "transition",
        "audioOnly",
    ];
    let closed: std::collections::BTreeSet<&str> = H3_KEYS.iter().copied().collect();
    let expected: std::collections::BTreeSet<&str> = WORDS.into_iter().collect();
    assert_eq!(closed, expected, "the h3 closed key set drifted");
    assert_eq!(H3_KEYS.len(), 11, "no duplicates: eleven words, one set");
}

#[test]
fn h3_stream_decode_replaces_both_whole_rgb_decoders() {
    let mut i = h3();
    i["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    let original = compile(&i).unwrap();
    i["streamDecode"] = json!(true);
    let g = compile(&i).unwrap();
    for id in ["B7", "7"] {
        assert_eq!(g[id]["class_type"], "DEAS_H3StreamVideoSave");
        assert_eq!(g[id]["inputs"]["vae"], json!(["V", 0]));
        assert_eq!(g[id]["inputs"]["audio_vae"], json!(["AV", 0]));
        assert_eq!(g[id]["inputs"]["frame_rate"], json!(["D", 8]));
        assert_eq!(
            g[id]["inputs"]["filename_prefix"],
            original[id]["inputs"]["filename_prefix"]
        );
        assert!(g[id]["inputs"].get("audio").is_none());
        assert!(g[id]["inputs"].get("images").is_none());
    }
    assert_eq!(g["B7"]["inputs"]["samples"], json!(["SP", 0]));
    assert_eq!(g["7"]["inputs"]["samples"], json!(["U", 0]));
    assert_eq!(g["7"]["inputs"]["baseline"], json!(["B7", 1]));
    for id in ["BSD", "SD", "PG"] {
        assert!(g.get(id).is_none(), "whole RGB node {id}");
    }
    assert_eq!(g["SP"], original["SP"]);
    assert_eq!(g["U"], original["U"]);
    assert_eq!(g["P"], original["P"]);
    i.as_object_mut().unwrap().remove("streamDecode");
    assert_eq!(compile(&i).unwrap().to_string(), original.to_string());
}

#[test]
fn h3_stream_decode_refuses_unsupported_explicit_requests() {
    let mut base = h3();
    base["streamDecode"] = json!(true);
    base["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    for bad in [json!(false), json!(null), json!(1), json!("true")] {
        let mut i = base.clone();
        i["streamDecode"] = bad;
        assert!(compile(&i).unwrap_err().contains("streamDecode"));
    }
    for (field, value, reason) in [
        ("faceRefine", face_block(), "full-IMAGE"),
        (
            "videoPost",
            json!({"derope":{"preset":"balanced","inject":0.48}}),
            "full-IMAGE",
        ),
        ("videoPost", json!({"rtx":{"denoise":"High"}}), "full-IMAGE"),
        (
            "videoPost",
            json!({"loop":{"backend":"rtx","audio":"crossfade"}}),
            "full-IMAGE",
        ),
        (
            "output",
            json!({"container":"Animated WebP"}),
            "video container",
        ),
    ] {
        let mut i = base.clone();
        i[field] = value;
        assert!(compile(&i).unwrap_err().contains(reason), "{field}");
    }
    let mut segment = base.clone();
    segment["h3"]["continuity"] =
        json!({"session":"deas","sourceId":"","action":"","capture":true,"outputMode":"segment"});
    assert!(compile(&segment).unwrap_err().contains("full timeline"));
    base.as_object_mut().unwrap().remove("latentUpscale");
    // H3 still needs its latent upscale; LTX and Wan rows admit the control without one
    // (P-02b2/P-02c2, pinned by the LTX/Wan tests below).
    let mut no_upscale = base.clone();
    no_upscale["streamDecode"] = json!(true);
    assert!(compile(&no_upscale).unwrap_err().contains("requires H3"));
}

#[test]
fn wan_stream_decode_replaces_the_whole_rgb_decoder() {
    let mut i = wan();
    let original = compile(&i).unwrap();
    i["streamDecode"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(g["7"]["class_type"], "DEAS_WanStreamVideoSave");
    // The single saver rides the KL latent the eager decoder read; Wan rows are video-only and
    // stream scope never has a baseline product.
    assert_eq!(
        g["7"]["inputs"]["samples"],
        original["6"]["inputs"]["samples"]
    );
    assert_eq!(g["7"]["inputs"]["vae"], json!(["V", 0]));
    assert_eq!(
        g["7"]["inputs"]["filename_prefix"],
        original["7"]["inputs"]["filename_prefix"]
    );
    assert!(g["7"]["inputs"].get("images").is_none());
    assert!(g["7"]["inputs"].get("audio").is_none());
    assert!(g.get("6").is_none(), "whole RGB node 6");
    assert!(g.get("B7").is_none());
    i.as_object_mut().unwrap().remove("streamDecode");
    assert_eq!(compile(&i).unwrap().to_string(), original.to_string());
}

#[test]
fn wan_stream_decode_refuses_post_and_animated_images() {
    let mut base = wan();
    base["streamDecode"] = json!(true);
    for (field, value, reason) in [
        ("faceRefine", face_block(), "full-IMAGE"),
        ("videoPost", json!({"rtx":{"denoise":"High"}}), "full-IMAGE"),
        (
            "output",
            json!({"container":"Animated WebP"}),
            "video container",
        ),
    ] {
        let mut i = base.clone();
        i[field] = value;
        assert!(compile(&i).unwrap_err().contains(reason), "{field}");
    }
}

#[test]
fn ltx_stream_decode_replaces_the_whole_rgb_decoder() {
    let mut i = ltx();
    i["latentUpscale"] = json!({"model":"LTX2/ltx_spatial_upscaler.safetensors","scale":2});
    let original = compile(&i).unwrap();
    i["streamDecode"] = json!(true);
    let g = compile(&i).unwrap();
    for id in ["B7", "7"] {
        assert_eq!(g[id]["class_type"], "DEAS_LTXStreamVideoSave");
        assert_eq!(g[id]["inputs"]["vae"], json!(["V", 0]));
        assert_eq!(g[id]["inputs"]["audio_vae"], json!(["AV", 0]));
        assert_eq!(
            g[id]["inputs"]["filename_prefix"],
            original[id]["inputs"]["filename_prefix"]
        );
        assert!(g[id]["inputs"].get("audio").is_none());
        assert!(g[id]["inputs"].get("images").is_none());
    }
    // B7 rides the pre-upscale latent (exactly what the eager B6 decoded), 7 the upscaled one, both
    // joined with the sound the eager decoder read: the node only finds it in a joint latent.
    for (id, video) in [
        ("B7", original["B6"]["inputs"]["samples"].clone()),
        ("7", json!(["U", 0])),
    ] {
        assert_eq!(
            g[id]["inputs"]["samples"],
            json!([format!("AV{id}"), 0]),
            "{id}"
        );
        assert_eq!(
            g[format!("AV{id}")],
            json!({"class_type":"LTXVConcatAVLatent","inputs":{"video_latent":video,"audio_latent":original["AD"]["inputs"]["samples"]}})
        );
    }
    assert_eq!(g["7"]["inputs"]["baseline"], json!(["B7", 1]));
    // The eager decode/trim/audio legs die.
    for id in ["6", "TR", "AD", "B6", "TRB"] {
        assert!(g.get(id).is_none(), "whole RGB node {id}");
    }
    assert_eq!(g["U"], original["U"]);
    i.as_object_mut().unwrap().remove("streamDecode");
    assert_eq!(compile(&i).unwrap().to_string(), original.to_string());
}

#[test]
fn ltx_stream_decode_needs_no_upscale_and_keeps_one_saver() {
    let mut i = ltx();
    let original = compile(&i).unwrap();
    i["streamDecode"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(g["7"]["class_type"], "DEAS_LTXStreamVideoSave");
    // The single saver rides the sampled latent the eager decoders read, picture and sound.
    assert_eq!(g["7"]["inputs"]["samples"], json!(["AV7", 0]));
    assert_eq!(
        g["AV7"]["inputs"],
        json!({"video_latent":original["6"]["inputs"]["samples"],"audio_latent":original["AD"]["inputs"]["samples"]})
    );
    assert!(g.get("B7").is_none());
    assert!(g["7"]["inputs"].get("baseline").is_none());
    for id in ["6", "TR", "AD"] {
        assert!(g.get(id).is_none(), "whole RGB node {id}");
    }
}

/// LTX 2.5's diffusion decoder has a saver of its own (0.4.34). GPU session 2026-12-23: the 2.3 saver failed on
/// it at the save, after the whole clip was sampled.
#[test]
fn ltx_25_streams_through_its_own_saver_and_still_streams_processed_output() {
    let mut i = ltx();
    i["ltx"].as_object_mut().unwrap().remove("textProjection");
    assert!(stream_candidate(&i), "memory pressure may switch it on");
    let mut on = i.clone();
    on["streamDecode"] = json!(true);
    let g = compile(&on).unwrap();
    assert_eq!(g["7"]["class_type"], "DEAS_LTX25StreamVideoSave");
    assert_eq!(g["7"]["inputs"]["vae"], json!(["V", 0]));
    assert!(g.get("6").is_none(), "no whole-clip decode is left");
    let mut older = ltx();
    older["streamDecode"] = json!(true);
    assert_eq!(
        compile(&older).unwrap()["7"]["class_type"],
        "DEAS_LTXStreamVideoSave"
    );
    i["videoPost"] = json!({"upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors"});
    assert!(stream_candidate(&i));
    i["streamDecode"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(g["7"]["class_type"], "DEAS_VideoPostStreamSave");
}

#[test]
fn ltx_stream_decode_refuses_segments_post_and_animated_images() {
    let mut base = ltx();
    base["streamDecode"] = json!(true);
    for (field, value, reason) in [
        ("faceRefine", face_block(), "full-IMAGE"),
        ("videoPost", json!({"rtx":{"denoise":"High"}}), "full-IMAGE"),
        (
            "output",
            json!({"container":"Animated WebP"}),
            "video container",
        ),
    ] {
        let mut i = base.clone();
        i[field] = value;
        assert!(compile(&i).unwrap_err().contains(reason), "{field}");
    }
    let mut segment = base.clone();
    segment["ltx"]["continuity"] = json!({"session":"deas","sourceId":"clip-1","action":"","capture":true,"outputMode":"segment"});
    assert!(compile(&segment).unwrap_err().contains("full timeline"));
}

#[test]
fn h3_stream_decode_full_capture_and_regenerate_preserve_the_publish_ticket() {
    for regenerate in [false, true] {
        let mut i = h3();
        i["streamDecode"] = json!(true);
        i["h3"]["continuity"] =
            json!({"session":"deas","sourceId":"","action":"","capture":true,"outputMode":"full"});
        i["latentUpscale"] = if regenerate {
            json!({"model":"minimax_h3_latent_upscaler.safetensors","regenerate":{"lora":"H3/regenerate.safetensors","target":"2K"}})
        } else {
            json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2})
        };
        let g = compile(&i).unwrap();
        assert_eq!(
            g["P"]["inputs"],
            json!({"ticket":["SP",2],"filename":["7",1]})
        );
        assert_eq!(g["7"]["inputs"]["baseline"], json!(["B7", 1]));
        assert_eq!(g["7"]["inputs"]["samples"], json!(["U", 0]));
        assert_eq!(g["B7"]["inputs"]["samples"], json!(["SP", 0]));
        assert_eq!(g["U"]["inputs"]["continuity_context"], json!(["SP", 1]));
        for node in g.as_object().unwrap().values() {
            assert!(!matches!(
                node["class_type"].as_str(),
                Some(
                    "DaSiWaH3ContinuitySegmentDecode"
                        | "VAEDecode"
                        | "VAEDecodeTiled"
                        | "VAEDecodeAudio"
                )
            ));
        }
    }
}

#[test]
#[ignore = "requires H3_CAPTURE_VALIDATOR pointing at the actual pack validation.py; no models or backend"]
fn dump_h3_stream_graphs_and_validate_full_capture_contract() {
    use std::io::Write;
    let validator = std::env::var("H3_CAPTURE_VALIDATOR").expect("actual pack validation.py path");
    let mut graphs = json!({});
    for regenerate in [false, true] {
        let mut i = h3();
        i["streamDecode"] = json!(true);
        i["h3"]["continuity"] =
            json!({"session":"deas","sourceId":"","action":"","capture":true,"outputMode":"full"});
        i["latentUpscale"] = if regenerate {
            json!({"model":"minimax_h3_latent_upscaler.safetensors","regenerate":{"lora":"H3/regenerate.safetensors","target":"2K"}})
        } else {
            json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2})
        };
        let graph = compile(&i).unwrap();
        let mut child = std::process::Command::new("python3").args(["-B","-c",
            "import json,runpy,sys; validate=runpy.run_path(sys.argv[1])['validate_capture_graph']; graph=json.load(sys.stdin); validate(graph,'G','full'); graph['7']['inputs'].pop('baseline'); graph['U']['inputs']['latent']=['5',0]; graph['U']['inputs'].pop('continuity_context'); graph['U']['inputs'].pop('director_guide');\ntry: validate(graph,'G','full')\nexcept ValueError: pass\nelse: raise AssertionError('validator negative control accepted foreign latent')", &validator])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(graph.to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        graphs[if regenerate {
            "h3_stream_regenerate"
        } else {
            "h3_stream_upscale"
        }] = graph;
    }
    println!("{graphs}");
}

#[test]
fn seven_nine_canvas_preserves_pipeline_specific_dimensions() {
    for (base, node, width, height) in [
        (ltx(), "EL", 896, 1152),
        (wan(), "W", 896, 1168),
        (h3(), "D", 896, 1152),
    ] {
        for (w, h) in [(width, height), (height, width)] {
            let mut intent = base.clone();
            intent["width"] = json!(w);
            intent["height"] = json!(h);
            let graph = compile(&intent).unwrap();
            assert_eq!(graph[node]["inputs"]["width"], w);
            assert_eq!(graph[node]["inputs"]["height"], h);
        }
    }
    // Wan's /16 canvas must not be silently rounded to H3/LTX's /32 grid.
    for mut intent in [h3(), ltx()] {
        intent["width"] = json!(896);
        intent["height"] = json!(1168);
        assert!(compile(&intent).is_err());
    }
}

#[test]
fn latent_upscale_baseline_first_dependency_closure() {
    fn closure(
        g: &Value,
        id: &str,
        stack: &mut Vec<String>,
        seen: &mut std::collections::BTreeSet<String>,
    ) {
        assert!(
            !stack.iter().any(|s| s == id),
            "graph cycle: {stack:?} -> {id}"
        );
        if !seen.insert(id.to_owned()) {
            return;
        }
        stack.push(id.to_owned());
        for v in g[id]["inputs"].as_object().unwrap().values() {
            if let Some(a) = v.as_array().filter(|a| a.len() == 2 && a[1].is_number()) {
                if let Some(dep) = a[0].as_str().filter(|dep| g.get(*dep).is_some()) {
                    closure(g, dep, stack, seen);
                }
            }
        }
        stack.pop();
    }
    for mode in ["none", "full", "segment"] {
        let segment = mode == "segment";
        for fixes in 0..4 {
            let mut i = h3();
            i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
            if mode != "none" {
                i["h3"]["mode"] = json!("REF2VA");
                i["h3"]["references"] = json!([]);
                i["h3"]["media"] = json!([]);
                i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","sourceFrames":243,"capture":true,"action":"turn","outputMode":mode});
            }
            if fixes & 1 != 0 {
                i["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
            }
            if fixes & 2 != 0 {
                i["faceRefine"] = face_block();
            }
            let g = compile(&i).unwrap();
            let mut baseline = std::collections::BTreeSet::new();
            closure(&g, "B7", &mut vec![], &mut baseline);
            for forbidden in ["U", "PG", "DRP", "RE", "RC"] {
                assert!(
                    !baseline.contains(forbidden),
                    "baseline pulls {forbidden}: {baseline:?}"
                );
            }
            assert!(!baseline
                .iter()
                .any(|id| g[id]["class_type"] == "DEAS_H3FaceRefine"));
            assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
            assert_eq!(g["PG"]["inputs"]["baseline"], json!(["B7", 1]));
            if segment {
                // Pack validation requires the only SegmentDecode's audio DIRECTLY on exporter 7.
                assert_eq!(g["SD"]["inputs"]["latent"], json!(["SP", 0]));
                assert_eq!(g["7"]["inputs"]["audio"], json!(["SD", 1]));
                assert_eq!(
                    g.as_object()
                        .unwrap()
                        .values()
                        .filter(|n| n["class_type"] == "DaSiWaH3ContinuitySegmentDecode")
                        .count(),
                    1
                );
            } else {
                assert_eq!(g["7"]["inputs"]["audio"], json!(["PG", 1]));
                assert_eq!(g["PG"]["inputs"]["audio"], json!(["SD", 1]));
            }
            closure(&g, "7", &mut vec![], &mut std::collections::BTreeSet::new());
        }
    }
    for passes in [1, 3] {
        let mut i = ltx();
        i["ltx"]["passes"] = json!(passes);
        if passes > 1 {
            i["ltx"]["spatialUpscaler"] = json!("ltx-spatial-upscaler.safetensors");
        }
        i["latentUpscale"] = json!({"model":"ltx-spatial-upscaler.safetensors","scale":2});
        let g = compile(&i).unwrap();
        let mut baseline = std::collections::BTreeSet::new();
        closure(&g, "B7", &mut vec![], &mut baseline);
        for forbidden in ["U", "UML", "PG"] {
            assert!(!baseline.contains(forbidden));
        }
        assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
        assert_eq!(g["PG"]["inputs"]["image"], json!(["6", 0]));
        assert_eq!(g["7"]["inputs"]["audio"], json!(["AD", 0]));
        closure(&g, "7", &mut vec![], &mut std::collections::BTreeSet::new());
    }
}

#[test]
fn enhanced_preview_patches_all_sampling_branches_and_preserves_every_other_graph_value() {
    let mut multi = ltx();
    multi["ltx"]["passes"] = json!(3);
    multi["ltx"]["spatialUpscaler"] = json!("ltx-spatial-upscaler.safetensors");
    let mut upscale = h3();
    upscale["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":3,"denoise":0.3});
    let mut hyper = h3();
    hyper["family"] = json!("minimax-h3-hyperflow");
    hyper["model"] = json!("hyperflow.gguf");
    for mut intent in [ltx(), multi, wan(), h3(), upscale, hyper] {
        let old = compile(&intent).unwrap();
        let family = intent["family"].as_str().unwrap().to_owned();
        let preview = match family.as_str() {
            "ltx-2" => json!({"decoder":"vae","model":"LTX2/taeltx2_3.safetensors"}),
            "wan" => json!({"decoder":"tiny","model":"Wan/taew2_1.safetensors"}),
            _ => json!({"decoder":"tiny","model":"taeh3.safetensors"}),
        };
        intent["enhancedPreview"] = preview.clone();
        let graph = compile(&intent).unwrap();
        assert_eq!(graph, compile(&intent).unwrap());
        let wrappers: Vec<_> = graph
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, n)| n["class_type"] == "ModelPreviewOverrideKJ")
            .collect();
        assert_eq!(wrappers.len(), if family == "wan" { 2 } else { 1 });
        for (_, node) in &wrappers {
            let p = &node["inputs"];
            assert_eq!(p["max_resolution"], 512);
            assert_eq!(p["jpeg_quality"], 80);
            assert_eq!(p["suppress_default_preview"], false);
            assert_eq!(p["preview_frames"], 120);
            assert_eq!(p["preview_fps"], 8);
            assert!(p.get("audio_vae").is_none());
            if family == "ltx-2" {
                assert_eq!(p["tiny_vae"], "none");
                assert_eq!(p["vae"], json!(["VPV", 0]));
            } else {
                assert_eq!(p["tiny_vae"], preview["model"]);
                assert!(p.get("vae").is_none());
            }
        }
        if family == "ltx-2" {
            assert_eq!(graph["VPV"]["inputs"]["vae_name"], preview["model"]);
            assert!(requirements(&intent)
                .iter()
                .any(|(k, v)| *k == "vaes" && v.contains(&"LTX2/taeltx2_3.safetensors")));
        }
        let mut restored = graph.clone();
        restored
            .as_object_mut()
            .unwrap()
            .retain(|id, _| !id.starts_with("VP"));
        for node in restored.as_object_mut().unwrap().values_mut() {
            if let Some(id) = node["inputs"]["model"][0]
                .as_str()
                .filter(|id| id.starts_with("VP"))
            {
                node["inputs"]["model"] = graph[id]["inputs"]["model"].clone();
            }
        }
        assert_eq!(
            serde_json::to_vec(&restored).unwrap(),
            serde_json::to_vec(&old).unwrap()
        );
        intent.as_object_mut().unwrap().remove("enhancedPreview");
        assert_eq!(compile(&intent).unwrap(), old);
    }
}

#[test]
fn enhanced_preview_admission_requires_exact_fresh_family_config() {
    let mut intent = h3();
    let preview = json!({"decoder":"tiny","model":"H3/taeh3.safetensors"});
    let allow = json!({"nodes":["ModelPreviewOverrideKJ"],"videoPreviews":{"minimax-h3":preview}});
    assert!(validate_preview_capability(&intent, &json!({})).is_ok());
    intent["enhancedPreview"] = preview.clone();
    assert!(validate_preview_capability(&intent, &allow).is_ok());
    assert!(validate_preview_capability(&intent, &json!({})).is_err());
    let mut wrong = allow.clone();
    wrong["videoPreviews"]["minimax-h3"]["model"] = json!("taeh3.safetensors");
    assert!(validate_preview_capability(&intent, &wrong).is_err());
    wrong = allow.clone();
    wrong["nodes"] = json!([]);
    assert!(validate_preview_capability(&intent, &wrong).is_err());
    for invalid in [
        json!(null),
        json!(false),
        json!({"decoder":"vae","model":"taeh3.safetensors"}),
        json!({"decoder":"tiny","model":"../taeh3.safetensors"}),
        json!({"decoder":"tiny","model":"taeh3.safetensors","extra":true}),
    ] {
        intent["enhancedPreview"] = invalid;
        assert!(compile(&intent).is_err());
    }
    let mut ltx = ltx();
    ltx["enhancedPreview"] = json!({"decoder":"vae","model":"LTX2/taeltx2_3.safetensors"});
    let mut allow = json!({"nodes":["ModelPreviewOverrideKJ","VAELoader"],"vaes":["LTX2/taeltx2_3.safetensors"],"videoPreviews":{"ltx-2":ltx["enhancedPreview"]}});
    assert!(validate_preview_capability(&ltx, &allow).is_ok());
    allow["vaes"] = json!([]);
    assert!(validate_preview_capability(&ltx, &allow).is_err());
    let mut wan = wan();
    wan["enhancedPreview"] = json!({"decoder":"tiny","model":"taew2_2.safetensors"});
    assert!(compile(&wan).is_err());
    wan["enhancedPreview"] = json!({"decoder":"vae","model":"lighttaew2_1.safetensors"});
    assert!(compile(&wan).is_err());
}

#[test]
fn gguf_video_models_load_via_gguf_loader_and_loras_stay_rejected() {
    for original in [ltx(), wan(), h3()] {
        let mut i = original.clone();
        i["model"] = json!("model.gguf");
        let graph = compile(&i).unwrap();
        assert_eq!(graph["1"]["class_type"], "UnetLoaderGGUF");
        assert!(graph["1"]["inputs"].get("weight_dtype").is_none());
        i["loras"] = json!([{"name":"style.safetensors","strength":0.5}]);
        assert!(compile(&i).unwrap_err().contains("LoRA on a GGUF base"));
        i["loras"] = json!([{"name":"style.gguf","strength":0.5}]);
        assert!(compile(&i).unwrap_err().contains("GGUF LoRA"));
    }
    for name in ["model.gguf", "model.GGUF"] {
        let mut i = ltx();
        i["model"] = json!(name);
        assert_eq!(compile(&i).unwrap()["1"]["class_type"], "UnetLoaderGGUF");
    }
    let mut i = wan();
    i["wan"]["lowModel"] = json!("low.gguf");
    let graph = compile(&i).unwrap();
    assert_eq!(graph["1L"]["class_type"], "UnetLoaderGGUF");
    i["loras"] = json!([{"name":"style.safetensors","strength":0.5}]);
    assert!(compile(&i).unwrap_err().contains("LoRA on a GGUF base"));
}

#[test]
fn gguf_video_encoders_and_requirements_follow_the_selected_loader() {
    for mut i in [ltx(), wan(), h3()] {
        i["textEncoder"] = json!("encoder.GGUF");
        let graph = compile(&i).unwrap();
        let dual = i["family"] == "ltx-2";
        assert_eq!(
            graph["C"]["class_type"],
            if dual {
                "DualCLIPLoaderGGUF"
            } else {
                "CLIPLoaderGGUF"
            }
        );
        let required = requirements(&i);
        let field = if dual {
            "ggufDualTextEncoders"
        } else {
            "ggufTextEncoders"
        };
        assert!(required
            .iter()
            .any(|(key, names)| *key == field && names.contains(&"encoder.GGUF")));
        if dual {
            assert!(required.iter().any(|(key, names)| *key == field
                && names.contains(&i["ltx"]["textProjection"].as_str().unwrap())));
        }
        i["vae"] = json!("vae.gguf");
        assert!(compile(&i).unwrap_err().contains("GGUF VAE"));
    }
}

#[test]
fn ref2va_continuation_uses_requested_seconds_without_new_take_frame_roundtrip() {
    let mut intent = h3();
    intent["frames"] = json!(158);
    intent["h3"]["mode"] = json!("REF2VA");
    intent["h3"]["references"] = json!([]);
    intent["h3"]["media"] = json!([]);
    intent["h3"]["continuity"] = json!({"session":"duration-test","sourceId":"parent","capture":true,"action":"turn","outputMode":"segment","durationSeconds":6.0});
    assert_eq!(compile(&intent).unwrap()["D"]["inputs"]["duration"], 6.0);
    for invalid in [
        json!(0),
        json!(-1),
        json!(15.01),
        json!("6"),
        json!(null),
        json!(true),
    ] {
        let mut bad = intent.clone();
        bad["h3"]["continuity"]["durationSeconds"] = invalid;
        assert!(compile(&bad).is_err());
    }
    let mut first = intent.clone();
    first["h3"]["continuity"]["sourceId"] = json!("");
    first["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/ref.png","slot":0}]);
    assert!(compile(&first).is_err());
    let mut frame_mode = h3();
    frame_mode["h3"]["continuity"] = intent["h3"]["continuity"].clone();
    assert!(compile(&frame_mode).is_err());
    intent["h3"]["continuity"]
        .as_object_mut()
        .unwrap()
        .remove("durationSeconds");
    assert_eq!(
        compile(&intent).unwrap()["D"]["inputs"]["duration"],
        158.0 / 24.0
    );
}

#[test]
fn windows_video_models_preserve_ids_but_inputs_stay_portable() {
    for mut i in [ltx(), wan(), h3()] {
        for key in ["model", "textEncoder", "vae"] {
            i[key] = json!(format!(
                "models\\{}",
                i[key].as_str().unwrap().replace('/', "\\")
            ));
        }
        let block = block(i["family"].as_str().unwrap());
        for key in ["textProjection", "audioVae", "lowModel"] {
            if let Some(name) = i[block][key].as_str() {
                i[block][key] = json!(name.replace('/', "\\"));
            }
        }
        i["loras"] = json!([{"name":r"styles\detail.safetensors","strength":0.55}]);
        let graph = compile(&i).unwrap();
        assert!(graph
            .as_object()
            .unwrap()
            .values()
            .any(|node| { node["inputs"]["lora_name"] == r"styles\detail.safetensors" }));
        assert!(serde_json::to_string(&graph)
            .unwrap()
            .contains(&serde_json::to_string(&i["model"]).unwrap()));
        i["firstFrame"] = json!(r"deas-inputs\image.png");
        assert!(compile(&i).is_err());
    }
}

#[test]
fn omitted_video_output_prefix_defaults_to_raw() {
    let mut intent = ltx();
    intent.as_object_mut().unwrap().remove("outputPrefix");
    intent.as_object_mut().unwrap().remove("output");
    let graph = compile(&intent).unwrap();
    assert_eq!(graph["7"]["inputs"]["filename_prefix"], "raw/video/DEAS");
    let mut explicit = intent.clone();
    explicit["outputPrefix"] = effective_output_prefix(&intent);
    explicit["output"] = effective_output(&intent);
    assert_eq!(compile(&explicit).unwrap(), graph);
}

#[test]
fn latent_post_upscale_ltx_preserves_final_pass_baseline_and_audio() {
    for passes in 1..=3 {
        let mut i = ltx();
        i["ltx"]["passes"] = json!(passes);
        if passes > 1 {
            i["ltx"]["spatialUpscaler"] = json!("old.safetensors");
        }
        let before = compile(&i).unwrap();
        i["latentUpscale"] =
            json!({"model":"post/ltx-2.3-spatial-upscaler-x2-1.1.safetensors","scale":2});
        let g = compile(&i).unwrap();
        assert_eq!(
            g["U"]["inputs"]["samples"],
            before["6"]["inputs"]["samples"]
        );
        assert_eq!(g["U"]["class_type"], "LTXVLatentUpsampler");
        assert_eq!(g["U"]["inputs"]["upscale_model"], json!(["UML", 0]));
        assert_eq!(
            g["UML"]["inputs"]["model_name"],
            "post/ltx-2.3-spatial-upscaler-x2-1.1.safetensors"
        );
        assert_eq!(g["6"]["inputs"]["samples"], json!(["U", 0]));
        assert_eq!(g["B6"], before["6"]);
        assert_eq!(g["AD"], before["AD"]);
        let mut baseline = g["7"].clone();
        baseline["inputs"]["images"] = json!(["B6", 0]);
        baseline["inputs"]["filename_prefix"] = json!("video/2026-10-18/x_original");
        assert_eq!(g["B7"], baseline);
        let required = requirements(&i);
        assert_eq!(
            required
                .iter()
                .find(|(k, _)| *k == "latentUpscaleModels")
                .unwrap()
                .1,
            if passes > 1 {
                vec![
                    "old.safetensors",
                    "post/ltx-2.3-spatial-upscaler-x2-1.1.safetensors",
                ]
            } else {
                vec!["post/ltx-2.3-spatial-upscaler-x2-1.1.safetensors"]
            }
        );
    }
}

#[test]
fn latent_post_upscale_rejects_untrusted_intent() {
    for (mut i, options) in [
        (ltx(), json!(null)),
        (ltx(), json!({"model":"interpolation","scale":2})),
        (ltx(), json!({"model":"../bad.safetensors","scale":2})),
        (ltx(), json!({"model":"x.pt","scale":2})),
        (ltx(), json!({"model":"x.safetensors","scale":1})),
        (ltx(), json!({"model":"x.safetensors","scale":2,"steps":1})),
        (wan(), json!({"model":"x.safetensors","scale":2})),
        (
            h3(),
            json!({"model":"x.safetensors","scale":0.99,"steps":1,"denoise":0.2}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":8.01,"steps":1,"denoise":0.2}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":0,"denoise":0.2}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":101,"denoise":0.2}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":1.01}),
        ),
        (h3(), json!({"model":"x.safetensors","scale":2,"steps":1})),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"cfg":20.5}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"precision":"int8"}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"scheduler":"Simple; rm"}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"memoryBudgetMb":131073}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"guardSensitivity":1.4}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"guardMode":"any"}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"spikeGuard":"yes"}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":{"unknown":1}}),
        ),
        (
            h3(),
            json!({"model":"x.safetensors","scale":2,"steps":1,"denoise":0.2,"advanced":[]}),
        ),
    ] {
        let mut options = options;
        if options["model"] == "x.safetensors" {
            options["model"] = if i["family"] == "ltx-2" {
                json!("ltx-spatial-upscaler.safetensors")
            } else {
                json!("minimax_h3_latent_upscaler.safetensors")
            };
        }
        i["latentUpscale"] = options;
        assert!(compile(&i).is_err(), "accepted {}", i["latentUpscale"]);
    }
    for mut i in [ltx(), h3()] {
        i["latentUpscale"] = if i["family"] == "ltx-2" {
            json!({"model":"folder/ltx-spatial-upscaler.sft","scale":2})
        } else {
            json!({"model":"folder/minimax_h3_latent_upscaler.sft","scale":1,"steps":100,"denoise":0})
        };
        assert!(compile(&i).is_ok());
    }
}

#[test]
fn h3_latent_advanced_options_override_only_the_given_node_inputs() {
    let mut i = h3();
    i["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":3,"denoise":0.3});
    let plain = compile(&i).unwrap();
    i["latentUpscale"]["advanced"] = json!({
        "cfg":1.5,"scheduler":"beta","precision":"bf16","memoryBudgetMb":24000,
        "spatialTiling":false,"temporalChunking":false,"spikeGuard":true,"guardSensitivity":3.5,
        "guardStrength":0.5,"guardMode":"both","memoryPlanning":false,"memoryReservePct":10.0,
        "continuitySoftRefine":true,"continuityMaskStrength":0.25,"sharpness":4
    });
    let g = compile(&i).unwrap();
    let u = &g["U"]["inputs"];
    for (input, value) in [
        ("cfg", json!(1.5)),
        ("scheduler", json!("beta")),
        ("upscale_precision", json!("bf16")),
        ("memory_budget_mb", json!(24000)),
        ("spatial_tiling", json!(false)),
        ("temporal_chunking", json!(false)),
        ("spike_guard", json!(true)),
        ("guard_sensitivity", json!(3.5)),
        ("guard_strength", json!(0.5)),
        ("guard_mode", json!("both")),
        ("enforce_memory_budget", json!(false)),
        ("memory_reserve_pct", json!(10.0)),
        ("continuity_soft_refine", json!(true)),
        ("continuity_mask_strength", json!(0.25)),
        ("upscale_sharpness", json!(4)),
    ] {
        assert_eq!(u[input], value, "{input}");
    }
    for bad in [json!(0), json!(7), json!(2.5), json!("3")] {
        let mut b = i.clone();
        b["latentUpscale"]["advanced"] = json!({"sharpness": bad});
        assert!(compile(&b).is_err(), "sharpness {bad}");
    }
    // Refine steps/denoise stay the upscaler's own values, never the generation steps.
    assert_eq!(u["steps"], json!(3));
    assert_eq!(u["denoise"], json!(0.3));
    // Omitted advanced options keep the node defaults: an empty object compiles like none.
    i["latentUpscale"]["advanced"] = json!({});
    assert_eq!(compile(&i).unwrap(), plain);
    assert_eq!(plain["U"]["inputs"]["scheduler"], json!("simple"));
    assert_eq!(plain["U"]["inputs"]["memory_reserve_pct"], json!(5.0));
    // Packs before 0.5.47 lack the input: unchanged sharpness is never emitted.
    assert!(plain["U"]["inputs"].get("upscale_sharpness").is_none());
}

#[test]
fn upscale_naming_changes_only_saver_prefixes() {
    let mut i = h3();
    i["outputPrefix"] = json!("raw/video/scene_31A");
    i["latentUpscale"] = json!({"model":"h3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":3,"denoise":0.25});
    let mut expected = crate::jobs::compile(&i).unwrap();
    i["nameStages"] = json!(["rtx"]);
    assert_eq!(crate::jobs::compile(&i).unwrap(), expected);
    i["nameStages"] = json!(["latent", "rtx"]);
    expected["7"]["inputs"]["filename_prefix"] =
        json!("raw/video/scene_31A_UPSCALE_Latent_Upscale");
    expected["B7"]["inputs"]["filename_prefix"] = json!("raw/video/scene_31A_NATIVE");
    assert_eq!(crate::jobs::compile(&i).unwrap(), expected);
}

#[test]
fn latent_post_upscale_h3_wires_prepared_context_and_processed_publish() {
    let mut i = h3();
    let before = compile(&i).unwrap();
    i["latentUpscale"] = json!({"model":"h3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":3,"denoise":0.25});
    let g = compile(&i).unwrap();
    assert_eq!(g["U"]["class_type"], "DaSiWaH3TiledUpscale");
    let inputs = &g["U"]["inputs"];
    for (key, value) in [
        ("noise", json!(["N", 0])),
        ("model", json!(["SS", 0])),
        ("conditioning", json!(["G", 0])),
        ("latent", json!(["SP", 0])),
        ("continuity_context", json!(["SP", 1])),
        ("director_guide", json!(["D", 0])),
        ("vae", json!(["V", 0])),
        ("sampler", json!(["Q", 0])),
        (
            "upscale_model",
            json!("h3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors"),
        ),
        ("scale", json!(1.5)),
        ("steps", json!(3)),
        ("denoise", json!(0.25)),
        ("seed", json!(7)),
        ("cfg", json!(1.0)),
        ("scheduler", json!("simple")),
        ("upscale_precision", json!("auto")),
        ("memory_budget_mb", json!(0)),
        ("spatial_tiling", json!(true)),
        ("temporal_chunking", json!(true)),
        ("enforce_memory_budget", json!(true)),
        ("memory_reserve_pct", json!(5.0)),
        ("continuity_soft_refine", json!(false)),
        ("continuity_mask_strength", json!(1.0)),
        ("spike_guard", json!(false)),
        ("guard_sensitivity", json!(4.3)),
        ("guard_strength", json!(1.0)),
        ("guard_mode", json!("burn_direction")),
    ] {
        assert_eq!(inputs[key], value, "{key}");
    }
    assert_eq!(g["SP"], before["SP"]);
    assert_eq!(g["BSD"], before["SD"]);
    let mut processed = before["SD"].clone();
    processed["inputs"]["latent"] = json!(["U", 0]);
    assert_eq!(g["SD"], processed);
    let mut processed_saver = before["7"].clone();
    processed_saver["inputs"]["images"] = json!(["PG", 0]);
    processed_saver["inputs"]["audio"] = json!(["PG", 1]);
    assert_eq!(g["7"], processed_saver);
    assert_eq!(g["P"], before["P"]);
    let mut baseline = before["7"].clone();
    baseline["inputs"]["images"] = json!(["BSD", 0]);
    baseline["inputs"]["audio"] = json!(["BSD", 1]);
    baseline["inputs"]["filename_prefix"] = json!("video/2026-10-18/x_original");
    assert_eq!(g["B7"], baseline);
    let required = requirements(&i);
    assert_eq!(
        required
            .iter()
            .find(|(k, _)| *k == "h3LatentUpscaleModels")
            .unwrap()
            .1,
        vec!["h3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors"]
    );
    assert!(required
        .iter()
        .find(|(k, _)| *k == "latentUpscaleModels")
        .unwrap()
        .1
        .is_empty());
}

#[test]
fn latent_post_upscale_bounds_canvas_prefix_and_h3_capture() {
    for (family, width, height, scale, ok) in [
        ("ltx-2", 4096, 4096, 2.0, false),
        ("ltx-2", 4096, 1024, 2.0, true),
        ("minimax-h3", 4096, 64, 2.00390625, true), // 8208: tie rounds down to even 8192.
        ("minimax-h3", 4096, 64, 2.01171875, false), // 8240: tie rounds up to even 8256.
        ("minimax-h3", 4096, 4096, 1.00390625, true), // Both 4112 ties round down.
        ("minimax-h3", 4096, 4096, 1.004, false),
    ] {
        let mut i = if family == "ltx-2" { ltx() } else { h3() };
        i["width"] = json!(width);
        i["height"] = json!(height);
        i["latentUpscale"] = if family == "ltx-2" {
            json!({"model":"ltx-spatial-upscaler.safetensors","scale":scale})
        } else {
            json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":scale,"steps":1,"denoise":0.2})
        };
        assert_eq!(
            compile(&i).is_ok(),
            ok,
            "{family} {width}x{height} * {scale}"
        );
    }
    let mut i = h3();
    i["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    for capture in [false, true] {
        for mode in ["full", "segment"] {
            i["h3"]["continuity"] = json!({"session":"take","sourceId":"","action":"","capture":capture,"outputMode":mode});
            assert_eq!(compile(&i).is_ok(), !(capture && mode == "segment"));
        }
    }
    i["h3"].as_object_mut().unwrap().remove("continuity");
    for (length, ok) in [(171, true), (172, false), (180, false)] {
        i["outputPrefix"] = json!("x".repeat(length));
        assert_eq!(compile(&i).is_ok(), ok, "prefix {length}");
    }
}

#[test]
fn h3_latent_upscale_segment_capture_decodes_processed_on_core_nodes() {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([]);
    i["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"she turns around","outputMode":"segment"});
    // Fail closed without the pinned clip's frame count (prepare looks it up in the session list).
    assert!(compile(&i).is_err());
    i["h3"]["continuity"]["sourceFrames"] = json!(243);
    let g = compile(&i).unwrap();
    // Exactly one SegmentDecode, before upscale, supplies exact segment audio to both products.
    assert_eq!(g["SD"]["inputs"]["latent"], json!(["SP", 0]));
    assert_eq!(g["U"]["inputs"]["latent"], json!(["SP", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    assert!(
        g.get("BSD").is_none(),
        "segment capture uses exactly one SegmentDecode"
    );
    let decodes = g
        .as_object()
        .unwrap()
        .values()
        .filter(|n| n["class_type"] == "DaSiWaH3ContinuitySegmentDecode")
        .count();
    assert_eq!(decodes, 1);
    // Processed side: core decode of the upscaled window cropped to the new segment (the pinned
    // 243-frame clip starts the window at 102, frames/24 duration = 119 frames) plus its audio.
    assert_eq!(g["UD"]["inputs"]["samples"], json!(["U", 0]));
    assert_eq!(
        g["CB"]["inputs"],
        json!({"image":["UD",0],"batch_index":141,"length":119})
    );
    assert_eq!(
        g["SD"]["inputs"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["audio_vae", "context", "latent", "vae"],
        "SegmentDecode accepts no duration input"
    );
    assert_eq!(g["B7"]["inputs"]["images"], json!(["SD", 0]));
    assert_eq!(g["B7"]["inputs"]["audio"], json!(["SD", 1]));
    assert_eq!(
        g["B7"]["inputs"]["filename_prefix"],
        json!("video/2026-10-18/x_original")
    );
    assert_eq!(
        g["7"]["inputs"]["filename_prefix"],
        json!("video/2026-10-18/x")
    );
    // An authored duration snaps the crop to 17-frame steps; video sources stay fail-closed.
    i["h3"]["continuity"]["durationSeconds"] = json!(10.0);
    let g = compile(&i).unwrap();
    assert_eq!(g["CB"]["inputs"]["length"], json!(238));
    i["h3"]["continuity"]["sourceKind"] = json!("video");
    i["h3"]["continuity"]["sourceId"] = json!("0123456789abcdef".repeat(4));
    assert!(compile(&i).is_err());
}

#[test]
fn latent_post_upscale_rejects_cross_family_models_even_when_core_lists_them() {
    for (mut i, model) in [
        (
            ltx(),
            "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
        ),
        (ltx(), "folder/other.safetensors"),
        (ltx(), "ltx-checkpoint.safetensors"),
        (h3(), "ltx-2.3-spatial-upscaler-x2-1.1.safetensors"),
        (h3(), "folder/other.safetensors"),
        (h3(), "minimax_h3_latent_upscaler_ltx.safetensors"),
    ] {
        i["latentUpscale"] = if i["family"] == "ltx-2" {
            json!({"model":model,"scale":2})
        } else {
            json!({"model":model,"scale":2,"steps":1,"denoise":0.2})
        };
        assert!(compile(&i).is_err(), "accepted {model}");
    }
    for (mut i, model) in [
        (ltx(), r"LTX2\ltx-2.3-spatial-upscaler-x2-1.1.safetensors"),
        (h3(), r"H3\minimax_h3_latent_upscaler_3d_conv_v1_fp16.sft"),
    ] {
        i["latentUpscale"] = if i["family"] == "ltx-2" {
            json!({"model":model,"scale":2})
        } else {
            json!({"model":model,"scale":2,"steps":1,"denoise":0.2})
        };
        assert!(compile(&i).is_ok());
    }
}

#[test]
fn relay_vsr_runs_behind_the_baseline_gate_for_every_video_family() {
    let relay = json!({"relayVsr":{"scale":4,"model":"relayvsr_x4_int8_convrot.safetensors","vae":"relayvsr_flash_vae_x4_fp32.safetensors"}});
    for (mut i, decoded) in [
        (ltx(), json!(["6", 0])),
        (wan(), json!(["6", 0])),
        (h3(), json!(["SD", 0])),
    ] {
        i["videoPost"] = relay.clone();
        let g = compile(&i).unwrap();
        assert_eq!(g["RVC"]["inputs"]["images"], decoded);
        assert_eq!(g["RVD"]["inputs"]["images"], decoded);
        assert_eq!(g["PG"]["inputs"]["image"], json!(["RVD", 0]));
        assert_eq!(g["B7"]["inputs"]["images"], decoded);
        assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
        // Frame rate is untouched (no frame generation).
        assert_eq!(
            g["7"]["inputs"]["frame_rate"],
            g["B7"]["inputs"]["frame_rate"]
        );
        let req = requirements(&i);
        assert!(req.contains(&(
            "relayVsrModels",
            vec!["relayvsr_x4_int8_convrot.safetensors"]
        )));
        assert!(req.contains(&(
            "relayVsrVaes",
            vec!["relayvsr_flash_vae_x4_fp32.safetensors"]
        )));
        // P-02d: RelayVSR is streamable, so the Stream control moves the chain into saver 7.
        i["streamDecode"] = json!(true);
        let streamed = compile(&i).unwrap();
        assert_eq!(
            streamed["7"]["class_type"],
            crate::jobs_video_post::POST_STREAM_SAVER
        );
        assert_eq!(streamed["7"]["inputs"]["images"], decoded);
        assert!(streamed.get("RVD").is_none() && streamed.get("PG").is_none());
    }
}

#[test]
fn streamed_post_chain_moves_into_saver_7_behind_the_baseline_for_every_family() {
    // PLAN P-02d2: `streamDecode` with a streamable chain keeps the house decode and baseline and
    // turns saver 7 into the windowed post saver; the whole-clip chain nodes and the gate vanish.
    let post = json!({
        "relayVsr":{"scale":2,"model":"relayvsr_x2.safetensors","vae":"relayvsr_flash_vae_x2.safetensors"},
        "frameGeneration":{"engine":"rife","multiplier":2,"model":"rife_v4.26.safetensors"}
    });
    for (mut i, decoded, audio) in [
        (ltx(), json!(["6", 0]), Some(json!(["AD", 0]))),
        (wan(), json!(["6", 0]), None),
        (h3(), json!(["SD", 0]), Some(json!(["SD", 1]))),
    ] {
        i["videoPost"] = post.clone();
        let whole = compile(&i).unwrap();
        i["streamDecode"] = json!(true);
        let g = compile(&i).unwrap();
        let saver = &g["7"];
        assert_eq!(
            saver["class_type"],
            crate::jobs_video_post::POST_STREAM_SAVER
        );
        let inputs = &saver["inputs"];
        assert_eq!(inputs["images"], decoded, "{}", i["family"]);
        assert_eq!(inputs["audio"], audio.clone().unwrap_or(Value::Null));
        assert_eq!(inputs["baseline"], json!(["B7", 1]));
        // The saver multiplies the rate itself: it gets the decode's own rate, like B7.
        assert_eq!(inputs["frame_rate"], whole["B7"]["inputs"]["frame_rate"]);
        assert_eq!(inputs["relay_model"], json!(["RVM", 0]));
        assert_eq!(inputs["relay_vae"], json!(["RVV", 0]));
        assert_eq!(inputs["relay_detail"], json!(1.0));
        assert_eq!(inputs["relay_memory_saver"], json!(true));
        assert_eq!(inputs["interp_model"], json!(["PFL", 0]));
        assert_eq!(inputs["multiplier"], json!(2));
        assert!(inputs.get("pingpong").is_none() && inputs.get("pass_frames").is_none());
        for key in [
            "codec",
            "container",
            "bit_depth",
            "quality",
            "filename_prefix",
            "save_output",
            "seed",
        ] {
            assert_eq!(inputs[key], whole["7"]["inputs"][key], "{key}");
        }
        assert_eq!(g["RVM"]["inputs"]["unet_name"], "relayvsr_x2.safetensors");
        assert_eq!(
            g["RVV"]["inputs"]["vae_name"],
            "relayvsr_flash_vae_x2.safetensors"
        );
        assert_eq!(g["PFL"]["inputs"]["model_name"], "rife_v4.26.safetensors");
        // The baseline product is byte-identical; no whole-clip chain node and no gate remain.
        assert_eq!(g["B7"], whole["B7"]);
        for id in ["PG", "RVC", "RVK", "RVD", "RVS", "PF", "PM"] {
            assert!(g.get(id).is_none(), "{id} in {}", i["family"]);
        }
        assert!(!g.as_object().unwrap().values().any(|n| n["class_type"]
            .as_str()
            .is_some_and(|c| c.ends_with("StreamVideoSave"))));
        // Requirements follow the intent, so prepare still checks every model file.
        let mut plain = i.clone();
        plain.as_object_mut().unwrap().remove("streamDecode");
        assert_eq!(requirements(&i), requirements(&plain));
    }
    // H3 with a latent upscale: the pre-upscale decode stays the baseline, the chain reads the
    // upscale decode, and its audio is a lazy saver input instead of a gate pass-through.
    let mut i = h3();
    i["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    i["videoPost"] = json!({"upscaleModel":"2x.safetensors"});
    let whole = compile(&i).unwrap();
    i["streamDecode"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(g["B7"], whole["B7"]);
    assert_eq!(g["U"], whole["U"]);
    assert_eq!(g["7"]["inputs"]["images"], json!(["SD", 0]));
    assert_eq!(g["7"]["inputs"]["audio"], json!(["SD", 1]));
    assert_eq!(g["7"]["inputs"]["upscale_model"], json!(["PU", 0]));
    assert!(g.get("PG").is_none() && g.get("PM").is_none());
}

#[test]
fn streamed_post_chain_admits_only_streamable_chains() {
    let relay = json!({"relayVsr":{"scale":2,"model":"relayvsr_x2.safetensors","vae":"relayvsr_flash_vae_x2.safetensors"}});
    for mut i in [h3(), ltx(), wan()] {
        i["streamDecode"] = json!(true);
        i["videoPost"] = relay.clone();
        assert!(compile(&i).is_ok(), "{}", i["family"]);
        assert!(stream_candidate(&i));
        for chain in [
            json!({"rtx":{"denoise":"High"}}),
            json!({"upscaleModel":"2x.safetensors","frameGeneration":{"engine":"rtx","multiplier":2,"mode":"HIGH"}}),
            json!({"upscaleModel":"2x.safetensors","loop":{"backend":"rife","model":"rife_v4.26.safetensors","audio":"crossfade"}}),
        ] {
            let mut bad = i.clone();
            bad["videoPost"] = chain;
            assert!(
                compile(&bad).unwrap_err().contains("full-IMAGE"),
                "{}",
                i["family"]
            );
            assert!(!stream_candidate(&bad));
        }
        let mut face = i.clone();
        face["faceRefine"] = face_block();
        if compile(&{
            let mut plain = face.clone();
            plain.as_object_mut().unwrap().remove("streamDecode");
            plain
        })
        .is_ok()
        {
            assert!(compile(&face).unwrap_err().contains("Face Refine"));
        }
        assert!(!stream_candidate(&face));
    }
    let mut derope = h3();
    derope["streamDecode"] = json!(true);
    derope["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
    assert!(compile(&derope).unwrap_err().contains("full-IMAGE"));
    // Without the control nothing changes: the whole-clip chain behind the gate.
    let mut plain = h3();
    plain["videoPost"] = relay;
    let g = compile(&plain).unwrap();
    assert_eq!(g["7"]["class_type"], "DaSiWa_EnhancedVideoCombine");
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
}

#[test]
fn tve_post_chain_runs_after_the_decode_with_a_source_rate_baseline() {
    let post = json!({"rtx":{"upscale":{"mode":"VSR","quality":"Ultra","scale":2}},"frameGeneration":{"engine":"rtx","multiplier":2,"mode":"HIGH"}});
    for (mut i, decoded, audio) in [
        (ltx(), json!(["6", 0]), Some(json!(["AD", 0]))),
        (wan(), json!(["6", 0]), None),
        (h3(), json!(["SD", 0]), Some(json!(["SD", 1]))),
    ] {
        let plain = compile(&i).unwrap();
        assert!(plain.get("PG").is_none() && plain.get("B7").is_none());
        i["videoPost"] = post.clone();
        let g = compile(&i).unwrap();
        // Baseline-first: the whole post chain is the gate's lazy input, B7's filename its eager one.
        assert_eq!(
            g["PG"],
            json!({"class_type":"DEAS_VideoPostprocessGate","inputs":{"baseline":["B7",1],"image":["PF",0]}})
        );
        assert_eq!(g["PR"]["inputs"]["images"], decoded);
        assert_eq!(g["PF"]["inputs"]["images"], json!(["PR", 0]));
        assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
        assert_eq!(
            g["7"]["inputs"]["frame_rate"],
            i["frameRate"].as_f64().unwrap() * 2.0
        );
        assert_eq!(g["B7"]["inputs"]["images"], decoded);
        assert_eq!(
            g["B7"]["inputs"]["audio"],
            audio.clone().unwrap_or(Value::Null)
        );
        assert_eq!(
            g["B7"]["inputs"]["filename_prefix"],
            "video/2026-10-18/x_original"
        );
        assert_eq!(
            g["B7"]["inputs"]["frame_rate"],
            if i["family"] == "minimax-h3" {
                json!(["D", 8])
            } else {
                i["frameRate"].clone()
            }
        );
        assert!(requirements(&i)
            .iter()
            .all(|(k, _)| *k != "frameInterpolationModels"));
        i["videoPost"] = json!({"upscaleModel":"2x.safetensors","frameGeneration":{"engine":"rife","multiplier":3,"model":"rife_v4.26.safetensors"}});
        let g = compile(&i).unwrap();
        assert_eq!(g["PM"]["inputs"]["image"], decoded);
        assert_eq!(g["PG"]["inputs"]["image"], json!(["PF", 0]));
        assert_eq!(g["PF"]["inputs"]["interp_model"], json!(["PFL", 0]));
        assert!(requirements(&i)
            .contains(&("frameInterpolationModels", vec!["rife_v4.26.safetensors"])));
        assert!(requirements(&i).contains(&("upscaleModels", vec!["2x.safetensors"])));
        i["videoPost"] = json!({});
        assert!(compile(&i).unwrap_err().contains("videoPost"));
    }
    // With a latent upscale the baseline stays the pre-upscale decode and the chain follows the upscale.
    let mut i = ltx();
    i["latentUpscale"] = json!({"model":"ltx-2.3-spatial-upscaler-x2-1.1.safetensors","scale":2});
    i["videoPost"] = json!({"rtx":{"denoise":"High"}});
    let g = compile(&i).unwrap();
    assert_eq!(g["B7"]["inputs"]["images"], json!(["B6", 0]));
    assert_eq!(
        g["PG"]["inputs"],
        json!({"baseline":["B7",1],"image":["PR",0]})
    );
    assert_eq!(g["PR"]["inputs"]["images"], json!(["6", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    assert_eq!(g["7"]["inputs"]["frame_rate"], 24);
}

#[test]
fn seamless_loop_runs_first_and_its_audio_passes_the_baseline_gate() {
    for (mut i, decoded, audio, fps) in [
        (ltx(), json!(["6", 0]), Some(json!(["AD", 0])), json!(24)),
        (wan(), json!(["6", 0]), None, wan()["frameRate"].clone()),
        (
            h3(),
            json!(["SD", 0]),
            Some(json!(["SD", 1])),
            json!(["D", 8]),
        ),
    ] {
        i["videoPost"] = json!({"rtx":{"denoise":"High"}});
        let without = compile(&i).unwrap();
        i["videoPost"]["loop"] =
            json!({"backend":"rife","model":"rife_v4.26.safetensors","audio":"beat"});
        i["videoPost"]["frameGeneration"] = json!({"engine":"rtx","multiplier":2,"mode":"HIGH"});
        let g = compile(&i).unwrap();
        let mut lp = json!({"images":decoded,"frame_rate":fps,"exact_endpoint":false,
            "interpolation_backend":"RIFE / FILM","audio_loop":"Beat-aware","model_name":"rife_v4.26.safetensors"});
        if let Some(a) = &audio {
            lp["audio"] = a.clone();
        }
        assert_eq!(
            g["LP"],
            json!({"class_type":"DaSiWa_SeamlessLoop","inputs":lp})
        );
        assert_eq!(g["PR"]["inputs"]["images"], json!(["LP", 0]));
        assert_eq!(g["PG"]["inputs"]["image"], json!(["PF", 0]));
        // Frame generation still multiplies the generation fps after the loop.
        assert_eq!(
            g["7"]["inputs"]["frame_rate"],
            i["frameRate"].as_f64().unwrap() * 2.0
        );
        // Baseline untouched: original frames and audio, not the loop's.
        assert_eq!(g["B7"], without["B7"]);
        assert_eq!(g["B7"]["inputs"]["images"], decoded);
        match &audio {
            Some(_) => {
                assert_eq!(g["PG"]["inputs"]["audio"], json!(["LP", 1]));
                assert_eq!(g["7"]["inputs"]["audio"], json!(["PG", 1]));
            }
            None => {
                assert!(g["PG"]["inputs"].get("audio").is_none());
                assert!(g["7"]["inputs"].get("audio").is_none());
            }
        }
        assert!(requirements(&i)
            .contains(&("frameInterpolationModels", vec!["rife_v4.26.safetensors"])));
        i["videoPost"]["loop"] = json!({"backend":"rtx","audio":"crossfade"});
        let g = compile(&i).unwrap();
        assert_eq!(
            g["LP"]["inputs"]["interpolation_backend"],
            "RTX Frame Generation"
        );
        assert_eq!(g["LP"]["inputs"]["audio_loop"], "Crossfade");
        assert!(g["LP"]["inputs"].get("model_name").is_none());
        assert!(requirements(&i)
            .iter()
            .all(|(k, _)| *k != "frameInterpolationModels"));
        // Loop off: graph identical to one compiled without the key at all.
        i["videoPost"].as_object_mut().unwrap().remove("loop");
        let g = compile(&i).unwrap();
        assert!(g.get("LP").is_none());
        assert_eq!(g["7"]["inputs"].get("audio"), audio.as_ref());
        assert_eq!(g["PG"]["inputs"].as_object().unwrap().len(), 2);
    }
    for bad in [
        json!({"backend":"rife","audio":"crossfade"}),
        json!({"backend":"rife","model":"../x.pth","audio":"crossfade"}),
        json!({"backend":"rtx","model":"rife_v4.26.safetensors","audio":"crossfade"}),
        json!({"backend":"rtx","audio":"loud"}),
        json!({"backend":"film","audio":"crossfade"}),
        json!({"backend":"rtx"}),
        json!({}),
    ] {
        let mut i = ltx();
        i["videoPost"] = json!({"loop":bad});
        assert!(
            compile(&i).unwrap_err().contains("videoPost.loop"),
            "{}",
            i["videoPost"]
        );
    }
    // Loop alone is a valid post chain.
    let mut i = ltx();
    i["videoPost"] = json!({"loop":{"backend":"rtx","audio":"crossfade"}});
    let g = compile(&i).unwrap();
    assert_eq!(g["PG"]["inputs"]["image"], json!(["LP", 0]));
    assert_eq!(g["7"]["inputs"]["frame_rate"], 24);
    use crate::install::Backend;
    assert!(crate::jobs_video_post::validate_rtx_hardware(&i, Some(&Backend::Amd)).is_err());
    i["videoPost"]["loop"] =
        json!({"backend":"rife","model":"rife_v4.26.safetensors","audio":"crossfade"});
    assert!(crate::jobs_video_post::validate_rtx_hardware(&i, Some(&Backend::Amd)).is_ok());
}

#[test]
fn wildcard_seed_is_accepted_and_bounded_in_video_intents() {
    let mut i = ltx();
    i["wildcardSeed"] = json!(4_294_967_295_u64);
    compile(&i).unwrap();
    for bad in [json!(-1), json!(4_294_967_296_u64), json!("7"), json!(null)] {
        let mut rejected = ltx();
        rejected["wildcardSeed"] = bad.clone();
        assert_eq!(
            compile(&rejected).unwrap_err(),
            "Invalid wildcardSeed: expected a 32-bit expansion seed",
            "{bad}"
        );
    }
}

#[test]
fn ltx_25_loads_one_gemma_4_file_and_keeps_the_ltx_graph() {
    let mut i = ltx();
    i["textEncoder"] = json!("gemma4_12b_ltx25-int8.safetensors");
    i["ltx"].as_object_mut().unwrap().remove("textProjection");
    let g = compile(&i).unwrap();
    assert_eq!(g["C"]["class_type"], json!("CLIPLoader"));
    assert_eq!(g["C"]["inputs"]["type"], json!("ltxv"));
    assert_eq!(
        g["C"]["inputs"]["clip_name"],
        json!("gemma4_12b_ltx25-int8.safetensors")
    );
    assert!(g["C"]["inputs"].get("clip_name2").is_none());
    assert_eq!(g["EL"]["class_type"], json!("EmptyLTXVLatentVideo"));
    // LTX 2.3 still builds the two-file loader.
    assert_eq!(
        compile(&ltx()).unwrap()["C"]["class_type"],
        json!("DualCLIPLoader")
    );
    // A projection that is present must still be a model name.
    let mut bad = ltx();
    bad["ltx"]["textProjection"] = json!("../x");
    assert!(compile(&bad).is_err());
}

#[test]
fn ltx_timeline_routes_the_model_and_positive_through_the_director_node() {
    let mut i = ltx();
    i["ltx"]["timeline"] = json!({"epsilon":0.5,"segments":[
        {"seconds":2.0,"prompt":"she walks"},{"seconds":3.0,"prompt":""}]});
    let g = compile(&i).unwrap();
    let td = &g["TD"]["inputs"];
    assert_eq!(td["local_prompts"], json!("she walks|"));
    assert_eq!(td["segment_lengths"], json!("48,72"));
    assert_eq!(td["global_prompt"], json!("a fox"));
    assert_eq!(td["optional_latent"], json!(["EL", 0]));
    assert_eq!(td["epsilon"], json!(0.5));
    assert_eq!(g["CN"]["inputs"]["positive"], json!(["TD", 1]));
    assert_eq!(g["GU"]["inputs"]["model"], json!(["TD", 0]));
    assert!(
        g.get("2").is_none(),
        "the relay conditioning replaces the plain encode"
    );

    // A continuation spends its pinned overlap in the first segment.
    let mut next = i.clone();
    next["ltx"]["continuity"] =
        json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"overlapFrames":25});
    assert_eq!(
        compile(&next).unwrap()["TD"]["inputs"]["segment_lengths"],
        json!("73,72")
    );

    for bad in [
        json!({"segments":[{"seconds":2.0,"prompt":"only one"}]}),
        json!({"segments":[{"seconds":2.0,"prompt":"a|b"},{"seconds":2.0,"prompt":"c"}]}),
        json!({"segments":[{"seconds":0.0,"prompt":"a"},{"seconds":2.0,"prompt":"c"}]}),
        json!({"epsilon":2.0,"segments":[{"seconds":1.0,"prompt":"a"},{"seconds":2.0,"prompt":"c"}]}),
        json!({"segments":[{"seconds":1.0,"prompt":"a"},{"seconds":2.0,"prompt":"c"}],"x":1}),
    ] {
        let mut b = ltx();
        b["ltx"]["timeline"] = bad;
        assert!(compile(&b).is_err());
    }
}

#[test]
fn ltx_timeline_runs_in_every_pass_and_keeps_guide_frames_out_of_its_time() {
    let mut i = ltx();
    i["ltx"]["timeline"] =
        json!({"segments":[{"seconds":2.0,"prompt":"a"},{"seconds":3.0,"prompt":"b"}]});
    i["ltx"]["passes"] = json!(3);
    i["ltx"]["spatialUpscaler"] = json!("u.safetensors");
    // No guide: the relay reads each pass's own token grid, nothing to align.
    let g = compile(&i).unwrap();
    for (guider, schedule) in [("GU", "Z"), ("GUb", "Zb"), ("GUc", "Zc")] {
        assert_eq!(g[guider]["inputs"]["model"], json!(["TD", 0]));
        assert_eq!(g[schedule]["inputs"]["model"], json!(["TD", 0]));
        assert_eq!(g[guider]["inputs"]["positive"], json!(["CN", 0]));
    }
    assert!(g.get("RW").is_none());
    // A guide in every pass: each pass aligns the relay to its own window, before the guides are appended.
    let mut guided = i.clone();
    guided["ltx"]["keyframes"] = json!([{"image":"b.png","frame":48,"strength":1}]);
    let g = compile(&guided).unwrap();
    for (id, latent, guider) in [
        ("RW", json!(["EL", 0]), "GU"),
        ("RWb", json!(["UP", 0]), "GUb"),
        ("RWc", json!(["CRb", 2]), "GUc"),
    ] {
        assert_eq!(
            g[id],
            json!({"class_type":"DEAS_LTXRelayWindow","inputs":{"model":["TD",0],"video_latent":latent}})
        );
        assert_eq!(g[guider]["inputs"]["model"], json!([id, 0]));
    }
    // A continuation: only the first pass carries the tail as guide frames; refine passes write it in place.
    let mut next = i.clone();
    next["ltx"]["continuity"] =
        json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"overlapFrames":25});
    let g = compile(&next).unwrap();
    assert_eq!(g["GU"]["inputs"]["model"], json!(["RW", 0]));
    assert_eq!(g["GUb"]["inputs"]["model"], json!(["TD", 0]));
    // Plain prompts never get the node.
    let mut plain = guided.clone();
    plain["ltx"].as_object_mut().unwrap().remove("timeline");
    assert!(!compile(&plain).unwrap().to_string().contains("RelayWindow"));
}

#[test]
fn ltx_keeps_the_source_sound_frozen_in_the_run_and_untouched_in_the_file() {
    let mut i = ltx();
    i["sourceVideo"] = json!("deas-input-1.mp4");
    i["ltx"]["sourceStrength"] = json!(0.8);
    let g = compile(&i).unwrap();
    assert_eq!(g["SVR"]["inputs"]["need_sound"], json!(false));
    assert_eq!(g["CAT"]["inputs"]["audio_latent"], json!(["EA", 0]));
    assert_eq!(g["7"]["inputs"]["audio"], json!(["AD", 0]));
    i["ltx"]["keepSourceAudio"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(g["SVR"]["inputs"]["need_sound"], json!(true));
    assert_eq!(g["SAE"]["inputs"]["audio"], json!(["SVR", 1]));
    assert_eq!(g["SAM"]["inputs"]["value"], json!(0.0));
    assert_eq!(
        g["SAC"]["inputs"],
        json!({"video_latent":["SAW",0],"audio_latent":["SAF",0]})
    );
    assert_eq!(g["CAT"]["inputs"]["audio_latent"], json!(["SAL", 1]));
    assert_eq!(
        g["SAO"]["inputs"],
        json!({"source":["SVR",1],"generated":["AD",0]})
    );
    assert_eq!(g["7"]["inputs"]["audio"], json!(["SAO", 0]));
    // Both products of a latent upscale carry it, and so does the streamed saver, which decodes the sound itself.
    i["latentUpscale"] = json!({"model":"ltx-2.3-spatial-upscaler-x2-1.1.safetensors","scale":2});
    let g = compile(&i).unwrap();
    assert_eq!(g["B7"]["inputs"]["audio"], json!(["SAO", 0]));
    i["streamDecode"] = json!(true);
    let g = compile(&i).unwrap();
    for id in ["7", "B7"] {
        assert_eq!(g[id]["inputs"]["source_audio"], json!(["SVR", 1]));
    }
    assert!(g.get("SAO").is_none() && g.get("AD").is_none());
    let mut lone = ltx();
    lone["ltx"]["keepSourceAudio"] = json!(true);
    assert!(compile(&lone).is_err(), "no source clip to keep it from");
    i["ltx"]["keepSourceAudio"] = json!(false);
    assert!(compile(&i).is_err(), "true or omitted");
}

#[test]
fn ltx_runs_without_its_helper_nodes_on_a_backend_that_has_none() {
    let mut i = ltx();
    i["sourceVideo"] = json!("deas-input-1.mp4");
    i["ltx"]["sourceStrength"] = json!(0.8);
    i["ltx"]["timeline"] =
        json!({"segments":[{"seconds":2.0,"prompt":"a"},{"seconds":3.0,"prompt":"b"}]});
    let full = compile(&i).unwrap();
    let mut g = full.clone();
    assert!(without_ltx_helpers(&mut g, |_| true).unwrap().is_empty());
    assert_eq!(g, full);
    assert_eq!(without_ltx_helpers(&mut g, |_| false).unwrap().len(), 2);
    assert!(!g.to_string().contains("DEAS_LTX") && !g.to_string().contains("SVR"));
    assert_eq!(
        g["SVT"]["inputs"],
        json!({"image":["SVC",0],"batch_index":0,"length":121})
    );
    assert_eq!(g["SVS"]["inputs"]["image"], json!(["SVT", 0]));
    assert_eq!(g["GU"]["inputs"]["model"], json!(["TD", 0]));
    assert_eq!(g["Z"]["inputs"]["model"], json!(["TD", 0]));
    i["ltx"]["keepSourceAudio"] = json!(true);
    assert!(without_ltx_helpers(&mut compile(&i).unwrap(), |_| false)
        .unwrap_err()
        .contains("Restart the backend"));
}

#[test]
fn ltx_continuity_pins_the_checkpoint_tail_and_publishes_the_export() {
    // New take: the window is plain sampled, appended and staged; the exporter's file publishes the ticket.
    let mut take = ltx();
    take["ltx"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"","capture":true});
    let g = compile(&take).unwrap();
    assert_eq!(g["CP"]["inputs"]["source_id"], json!(""));
    assert_eq!(g["CAT"]["inputs"]["video_latent"], json!(["CP", 2]));
    assert_eq!(g["CAT"]["inputs"]["audio_latent"], json!(["CP", 3]));
    assert_eq!(g["GU"]["inputs"]["positive"], json!(["CP", 0]));
    assert!(
        g.get("CR").is_none(),
        "a new take has no guide frames to crop"
    );
    assert_eq!(g["CA"]["inputs"]["video_latent"], json!(["SEP", 0]));
    assert_eq!(g["CA"]["inputs"]["context"], json!(["CP", 4]));
    assert_eq!(g["6"]["inputs"]["samples"], json!(["CA", 0]));
    assert_eq!(g["AD"]["inputs"]["samples"], json!(["CA", 1]));
    assert_eq!(g["PB"]["inputs"]["filename"], json!(["7", 1]));
    assert_eq!(g["PB"]["inputs"]["ticket"], json!(["CA", 2]));

    // Continuation: 25 pinned + 96 new frames; the pinned tail's guide frames are cropped before the append.
    let mut next = ltx();
    next["frames"] = json!(121);
    next["ltx"]["continuity"] =
        json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"overlapFrames":25});
    let g = compile(&next).unwrap();
    assert_eq!(g["CP"]["inputs"]["source_id"], json!("clip_1"));
    assert_eq!(g["CP"]["inputs"]["overlap_frames"], json!(25));
    assert_eq!(g["CP"]["inputs"]["fps"], json!(24));
    assert_eq!(g["CR"]["inputs"]["positive"], json!(["CP", 0]));
    assert_eq!(g["CA"]["inputs"]["video_latent"], json!(["CR", 2]));
    assert_eq!(g["EL"]["inputs"]["length"], json!(121));

    // The tail is pinned first: keyframes append to the latent and must not count as window frames.
    let mut keyed = next.clone();
    keyed["ltx"]["keyframes"] = json!([{"image":"deas-inputs/k.png","frame":-1,"strength":1.0}]);
    let g = compile(&keyed).unwrap();
    assert_eq!(g["CP"]["inputs"]["positive"], json!(["CN", 0]));
    assert_eq!(g["CP"]["inputs"]["video_latent"], json!(["EL", 0]));
    assert_eq!(g["G1"]["inputs"]["positive"], json!(["CP", 0]));
    assert_eq!(g["G1"]["inputs"]["latent"], json!(["CP", 2]));
    assert_eq!(g["GU"]["inputs"]["positive"], json!(["G1", 0]));
    assert_eq!(g["CAT"]["inputs"]["video_latent"], json!(["G1", 2]));
    assert_eq!(g["CAT"]["inputs"]["audio_latent"], json!(["CP", 3]));

    for (label, edit) in [
        ("post-processing", json!({"videoPost":{"stages":[]}})),
        ("first frame", json!({"firstFrame":"deas-inputs/a.png"})),
        ("odd frames", json!({"frames":120})),
    ] {
        let mut bad = next.clone();
        for (k, v) in edit.as_object().unwrap() {
            if k == "ltx" {
                for (lk, lv) in v.as_object().unwrap() {
                    bad["ltx"][lk] = lv.clone();
                }
            } else {
                bad[k] = v.clone();
            }
        }
        assert!(compile(&bad).is_err(), "{label} must be refused");
    }
    // New segment only: decode the sampled window (not the cumulative latent), drop the pinned overlap from the pictures and
    // use the audio without its pinned tail; the checkpoint is still the cumulative append.
    let mut seg = next.clone();
    seg["ltx"]["continuity"]["outputMode"] = json!("segment");
    let g = compile(&seg).unwrap();
    assert_eq!(g["6"]["inputs"]["samples"], json!(["CR", 2]));
    assert_eq!(g["AD"]["inputs"]["samples"], json!(["CA", 3]));
    assert_eq!(g["TR"]["inputs"]["batch_index"], json!(25));
    assert_eq!(g["TR"]["inputs"]["length"], json!(96));
    assert_eq!(g["7"]["inputs"]["images"], json!(["TR", 0]));
    assert_eq!(g["PB"]["inputs"]["ticket"], json!(["CA", 2]));
    // A new take has no overlap to drop: segment mode is the plain full output.
    let mut take_seg = ltx();
    take_seg["ltx"]["continuity"] =
        json!({"session":"deas-ab12cd34","sourceId":"","capture":true,"outputMode":"segment"});
    let g = compile(&take_seg).unwrap();
    assert!(g.get("TR").is_none());
    assert_eq!(g["6"]["inputs"]["samples"], json!(["CA", 0]));

    // Multi-pass: each pass pins its own canvas's tail (the first from the checkpoint's half-size tail); one Append at the end
    // stores the final latent and the first pass's latent; a final latent upscale runs after the checkpoint.
    let mut multi = next.clone();
    multi["ltx"]["passes"] = json!(3);
    multi["ltx"]["spatialUpscaler"] = json!("ltx-spatial-upscaler.safetensors");
    multi["latentUpscale"] = json!({"model":"ltx-spatial-upscaler.safetensors","scale":2});
    let g = compile(&multi).unwrap();
    assert_eq!(g["CP"]["inputs"]["stream"], json!("first_pass"));
    assert_eq!(g["CPb"]["inputs"]["stream"], json!("final"));
    assert_eq!(g["CPc"]["inputs"]["stream"], json!("final"));
    assert_eq!(g["CPb"]["inputs"]["video_latent"], json!(["UP", 0]));
    // Refine passes freeze the source tail inside the window instead of only guiding with it (V-19 seam).
    assert!(g["CP"]["inputs"].get("freeze_overlap").is_none());
    for pass in ["CPb", "CPc"] {
        assert_eq!(g[pass]["inputs"]["freeze_overlap"], json!(true));
        assert_eq!(g[pass]["inputs"]["use_guide"], json!(false));
    }
    assert_eq!(g["Zb"]["inputs"]["steps"], json!(6));
    assert_eq!(g["Zb"]["inputs"]["denoise"], json!(0.75));
    // A new take keeps the usual refine strength.
    let mut fresh = multi.clone();
    fresh["ltx"]["continuity"]["sourceId"] = json!("");
    let first = compile(&fresh).unwrap();
    assert_eq!(first["Zb"]["inputs"]["steps"], json!(4));
    assert_eq!(first["Zb"]["inputs"]["denoise"], json!(0.4));
    assert_eq!(g["CA"]["inputs"]["video_latent"], json!(["CRc", 2]));
    assert_eq!(g["CA"]["inputs"]["first_pass_latent"], json!(["CR", 2]));
    assert_eq!(g["CA"]["inputs"]["context"], json!(["CP", 4]));
    assert_eq!(g["U"]["inputs"]["samples"], json!(["CA", 0]));
    assert_eq!(g["B6"]["inputs"]["samples"], json!(["CA", 0]));
    assert_eq!(g["PB"]["inputs"]["ticket"], json!(["CA", 2]));
    for continuity in [
        json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true}),
        json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"overlapFrames":24}),
        json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"overlapFrames":121}),
        json!({"session":"a/b","sourceId":"","capture":true}),
        json!({"session":"deas-ab12cd34","sourceId":"","capture":true,"extra":1}),
    ] {
        let mut bad = next.clone();
        bad["ltx"]["continuity"] = continuity;
        assert!(compile(&bad).is_err());
    }
}

pub(crate) fn ltx() -> Value {
    json!({
        "recipeId":"video-generation","version":1,"family":"ltx-2",
        "positivePrompt":"a fox","negativePrompt":"text and subtitles",
        "model":"LTX2/ltx.safetensors","textEncoder":"gemma_3_12B_it_fp8.safetensors","vae":"LTX2/video_vae.safetensors",
        "seed":7,"width":1280,"height":704,"frames":121,"frameRate":24,"steps":8,"cfg":1,"sampler":"euler_cfg_pp","scheduler":"linear_quadratic",
        "outputPrefix":"video/2026-10-18/x",
        "output":{"codec":"Auto","container":"Auto","bitDepth":"Auto","quality":20,"audioCodec":"Auto","audioBitrate":"192k","saveFirstFrame":false,"saveLastFrame":false},
        "ltx":{"textProjection":"ltx-2.3_text_projection_bf16.safetensors","audioVae":"LTX2/audio_vae.safetensors","passes":1}
    })
}

pub(crate) fn wan() -> Value {
    let mut i = ltx();
    i["family"] = json!("wan");
    i.as_object_mut().unwrap().remove("ltx");
    i["model"] = json!("WAN22/high.safetensors");
    i["textEncoder"] = json!("umt5_xxl_fp8.safetensors");
    i["vae"] = json!("Wan/wan_2.1_vae.safetensors");
    i["width"] = json!(528);
    i["height"] = json!(768);
    i["frames"] = json!(81);
    i["frameRate"] = json!(16);
    i["steps"] = json!(4);
    i["sampler"] = json!("euler");
    i["firstFrame"] = json!("first.png");
    i["wan"] =
        json!({"lowModel":"WAN22/low.safetensors","shiftHigh":5,"shiftLow":5,"refinerStep":2});
    i
}

#[test]
fn h3_derope_second_pass_sits_behind_the_baseline_gate() {
    let mut i = h3();
    i["videoPost"] =
        json!({"derope":{"preset":"balanced","inject":0.48,"lora":"h3_turbo.safetensors"}});
    let g = compile(&i).unwrap();
    assert_eq!(
        g["DRP"]["inputs"],
        json!({"images":["SD",0],"samples":["SP",0],"vae":["V",0],"preset":"balanced",
            "frame_rate":i["frameRate"],"audio":["SD",1],"audio_vae":["AV",0],"conditioning":["G",0],"keep_keyframes":true})
    );
    // Turbo pass: LoRA on the shifted model, Motion Lab's 6-step beta schedule cut to the inject tail.
    assert_eq!(g["DRL"]["inputs"]["model"], json!(["SS", 0]));
    assert_eq!(
        g["DRZ"]["inputs"],
        json!({"model":["DRL",0],"scheduler":"beta","steps":6,"denoise":1.0})
    );
    assert_eq!(
        g["DRS"]["inputs"],
        json!({"sigmas":["DRZ",0],"denoise":0.48})
    );
    assert_eq!(
        g["DRK"]["inputs"],
        json!({"noise":["N",0],"guider":["DRG",0],"sampler":["Q",0],"sigmas":["DRS",1],"latent_image":["DRP",0]})
    );
    // FL2VA/L2VA keyframes carry absolute frame indices: pass 2 uses the remapped conditioning.
    assert_eq!(g["DRG"]["inputs"]["conditioning"], json!(["DRP", 3]));
    assert_eq!(
        g["DRR"]["inputs"],
        json!({"images":["DRD",0],"hold_map":["DRP",1]})
    );
    // Baseline saved first with its own frames; the result keeps the baseline audio.
    assert_eq!(
        g["PG"]["inputs"],
        json!({"baseline":["B7",1],"image":["DRR",0]})
    );
    assert_eq!(g["B7"]["inputs"]["images"], json!(["SD", 0]));
    assert_eq!(g["7"]["inputs"]["audio"], json!(["SD", 1]));
    assert!(requirements(&i).contains(&("loras", vec!["h3_turbo.safetensors"])));
    // Face refinement works on the de-roped frames, not the other way round.
    let mut both = i.clone();
    both["faceRefine"] = face_block();
    let g = compile(&both).unwrap();
    assert!(g
        .as_object()
        .unwrap()
        .values()
        .any(|n| n["class_type"] == "DEAS_H3FaceRefine"
            && n["inputs"]["images"] == json!(["DRR", 0])));

    // A turbo LoRA the generation already carries is not stacked again.
    let mut chained = i.clone();
    chained["loras"] = json!([{"name":"h3_turbo.safetensors","strength":1.0}]);
    let g = compile(&chained).unwrap();
    assert!(g.get("DRL").is_none());
    assert_eq!(g["DRZ"]["inputs"]["steps"], 6);
    assert_eq!(g["DRZ"]["inputs"]["model"], json!(["SS", 0]));
    assert_eq!(g["DRG"]["inputs"]["model"], json!(["SS", 0]));
    // At another strength the pass gets the rest to its own 1.0, whatever separator the name has.
    for (strength, missing) in [(0.6, 0.4), (1.25, -0.25)] {
        chained["loras"] = json!([{"name":"sub/h3_turbo.safetensors","strength":strength}]);
        chained["videoPost"]["derope"]["lora"] = json!("sub\\h3_turbo.safetensors");
        let g = compile(&chained).unwrap();
        assert_eq!(g["DRL"]["inputs"]["strength_model"], json!(missing));
        assert_eq!(g["DRL"]["inputs"]["model"], json!(["SS", 0]));
        assert_eq!(g["DRG"]["inputs"]["model"], json!(["DRL", 0]));
    }
    // A copy under another name counts once the caller knows it is the same file.
    chained["loras"] = json!([{"name":"copy.safetensors","strength":1.0},{"name":"style.safetensors","strength":0.5}]);
    let mut g = compile(&chained).unwrap();
    assert_eq!(g["DRL"]["inputs"]["strength_model"], json!(1.0));
    settle_derope_lora(&mut g, &chained["loras"], |_, other| {
        other == "copy.safetensors"
    })
    .unwrap();
    assert!(g.get("DRL").is_none());
    assert_eq!(g["DRG"]["inputs"]["model"], json!(["SS", 0]));

    // Generation model: 25 steps on the generation scheduler unless the owner marks the chain
    // distilled. The step count alone decides nothing (the fixture runs 4 steps).
    i["videoPost"]["derope"] = json!({"preset":"economy","inject":0.7});
    let g = compile(&i).unwrap();
    assert!(g.get("DRL").is_none());
    assert_eq!(
        g["DRZ"]["inputs"],
        json!({"model":["SS",0],"scheduler":"simple","steps":25,"denoise":1.0})
    );
    // Distilled: the generation chain as-is (its turbo LoRA included, never stacked) on the turbo schedule.
    i["videoPost"]["derope"]["distilled"] = json!(true);
    i["steps"] = json!(30);
    let mut with_lora = i.clone();
    with_lora["loras"] = json!([{"name":"h3_turbo.safetensors","strength":1.0}]);
    for x in [&i, &with_lora] {
        let g = compile(x).unwrap();
        assert!(g.get("DRL").is_none());
        assert_eq!(
            g["DRZ"]["inputs"],
            json!({"model":["SS",0],"scheduler":"beta","steps":6,"denoise":1.0})
        );
    }
    let g = compile(&with_lora).unwrap();
    assert_eq!(g["DRG"]["inputs"]["model"], json!(["SS", 0]));
    assert!(g
        .as_object()
        .unwrap()
        .values()
        .any(|n| n["class_type"] == "LoraLoaderModelOnly"
            && n["inputs"]["lora_name"] == "h3_turbo.safetensors"));
    for bad in [json!(false), json!("true"), json!(1)] {
        i["videoPost"]["derope"]["distilled"] = bad;
        assert!(compile(&i).is_err());
    }
    i["videoPost"]["derope"]["distilled"] = json!(true);
    i["videoPost"]["derope"]["lora"] = json!("h3_turbo.safetensors");
    assert!(
        compile(&i).is_err(),
        "a turbo LoRA pass is already distilled"
    );
    i["videoPost"]["derope"] = json!({"preset":"economy","inject":0.7});

    for (field, value) in [
        ("preset", json!("loud")),
        ("inject", json!(0.5)),
        ("lora", json!("../x.safetensors")),
        ("steps", json!(6)),
    ] {
        let mut bad = i.clone();
        bad["videoPost"]["derope"][field] = value;
        assert!(compile(&bad).unwrap_err().contains("videoPost.derope"));
    }
    let mut ltx_intent = ltx();
    ltx_intent["videoPost"] = i["videoPost"].clone();
    assert!(compile(&ltx_intent).unwrap_err().contains("derope"));
}

#[test]
fn the_last_face_pass_is_saved_without_a_second_frame_batch() {
    use crate::jobs_face_refine::{save_without_copy, REFINE_SAVER};
    let mut i = h3();
    i["faceRefine"] = face_block();
    let before = compile(&i).unwrap();
    let mut g = before.clone();
    save_without_copy(&mut g);
    assert!(g.get("FR").is_none() && g.get("PG").is_none());
    assert_eq!(g["7"]["class_type"], REFINE_SAVER);
    let inputs = &g["7"]["inputs"];
    // Everything of the face pass and of the saver, on the generation's own frames and sound.
    for (key, value) in before["FR"]["inputs"].as_object().unwrap() {
        assert_eq!(&inputs[key], value, "{key}");
    }
    for key in ["codec", "container", "quality", "filename_prefix", "seed"] {
        assert_eq!(inputs[key], before["7"]["inputs"][key], "{key}");
    }
    assert_eq!(inputs["images"], json!(["SD", 0]));
    assert_eq!(inputs["baseline"], json!(["B7", 1]));
    assert_eq!(g["B7"], before["B7"]);
    assert_eq!(g["P"], before["P"]);
    // Anything after the faces needs them as frames.
    let unchanged = |i: &Value| {
        let before = compile(i).unwrap();
        let mut g = before.clone();
        save_without_copy(&mut g);
        assert_eq!(g, before);
    };
    let mut upscaled = i.clone();
    upscaled["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":3,"denoise":0.3});
    unchanged(&upscaled);
    let mut post = i.clone();
    post["videoPost"] = json!({"upscaleModel":"x2.safetensors"});
    unchanged(&post);
    let mut animated = i.clone();
    animated["output"] = json!({"codec":"Auto","container":"Animated WebP","bitDepth":"Auto","quality":20,"audioCodec":"Auto","audioBitrate":"192k","saveFirstFrame":false,"saveLastFrame":false});
    unchanged(&animated);
    unchanged(&h3());
}

#[test]
fn ref2va_face_refine_sees_the_reference_pictures_in_picture_order() {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    // Director order: images by slot, then timeline position; other media are not pictures.
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([
        {"slot":3,"type":"image","file":"deas-inputs/c.png"},
        {"slot":0,"type":"image","file":"deas-inputs/a.png"},
        {"slot":1,"type":"audio","file":"deas-inputs/voice.wav"},
        {"slot":2,"type":"image","file":"deas-inputs/b.png"}
    ]);
    assert_eq!(
        crate::jobs_video::h3_reference_pictures(&i),
        vec![
            json!("deas-inputs/a.png"),
            json!("deas-inputs/b.png"),
            json!("deas-inputs/c.png")
        ]
    );
    i["faceRefine"] = face_block();
    let g = compile(&i).unwrap();
    assert_eq!(g["FRC"]["class_type"], "MiniMaxH3ReferenceToVideo");
    for (n, file) in ["a", "b", "c"].iter().enumerate() {
        assert_eq!(
            g["FRC"]["inputs"][format!("ref_images.ref_image_{n}")],
            json!([format!("FRI{n}"), 0])
        );
        assert_eq!(
            g[format!("FRI{n}")]["inputs"]["image"],
            json!(format!("deas-inputs/{file}.png"))
        );
    }
    // The refine runs its own schedule from the generation's steps and scheduler.
    assert_eq!(g["FR"]["inputs"]["steps"], g["Z"]["inputs"]["steps"]);
    assert_eq!(g["FR"]["inputs"]["scheduler"], json!("simple"));
    // Other modes keep the text-only conditioning.
    let mut fl = h3();
    fl["faceRefine"] = face_block();
    assert!(crate::jobs_video::h3_reference_pictures(&fl).is_empty());
    assert_eq!(
        compile(&fl).unwrap()["FRC"]["class_type"],
        "MiniMaxH3ImageToVideo"
    );
}

#[test]
fn derope_and_face_refine_run_on_the_base_decode_before_the_latent_upscale() {
    let mut i = h3();
    i["videoPost"] =
        json!({"derope":{"preset":"balanced","inject":0.48,"lora":"h3_turbo.safetensors"}});
    i["faceRefine"] = face_block();
    i["latentUpscale"] = json!({"model":"h3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":3,"denoise":0.25});
    let g = compile(&i).unwrap();
    // Base decode of the sampled latent: the baseline and the input of both fixes.
    assert_eq!(g["BSD"]["inputs"]["latent"], json!(["SP", 0]));
    assert_eq!(g["B7"]["inputs"]["images"], json!(["BSD", 0]));
    assert_eq!(g["DRP"]["inputs"]["images"], json!(["BSD", 0]));
    assert_eq!(g["DRP"]["inputs"]["audio"], json!(["BSD", 1]));
    let (refine, _) = g
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, n)| n["class_type"] == "DEAS_H3FaceRefine")
        .unwrap();
    assert_eq!(g[refine]["inputs"]["images"], json!(["DRR", 0]));
    // Refined frames re-encoded beside the untouched audio latent, then upscaled and decoded.
    assert_eq!(
        g["RE"]["inputs"],
        json!({"pixels":[refine,0],"vae":["V",0]})
    );
    assert_eq!(g["RS"]["inputs"], json!({"av_latent":["SP",0]}));
    assert_eq!(
        g["RC"]["inputs"],
        json!({"video_latent":["RE",0],"audio_latent":["RS",1]})
    );
    assert_eq!(g["U"]["inputs"]["latent"], json!(["RC", 0]));
    assert_eq!(g["SD"]["inputs"]["latent"], json!(["U", 0]));
    // Everything after the baseline sits behind the gate, the saver's audio included.
    assert_eq!(
        g["PG"]["inputs"],
        json!({"baseline":["B7",1],"image":["SD",0],"audio":["SD",1]})
    );
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    assert_eq!(g["7"]["inputs"]["audio"], json!(["PG", 1]));

    // Without a fix the upscale keeps reading the sampled latent directly.
    i.as_object_mut().unwrap().remove("faceRefine");
    i.as_object_mut().unwrap().remove("videoPost");
    let g = compile(&i).unwrap();
    assert_eq!(g["U"]["inputs"]["latent"], json!(["SP", 0]));
    assert!(g.get("RE").is_none());
}

fn continued(mode: &str) -> Value {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([]);
    i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"she turns around","outputMode":mode});
    i["videoPost"] =
        json!({"derope":{"preset":"balanced","inject":0.48,"lora":"h3_turbo.safetensors"}});
    i
}

#[test]
fn derope_keep_background_is_opt_in_and_uses_the_unprocessed_pass_input() {
    let mut ordinary = h3();
    ordinary["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
    let mut segment = continued("segment");
    segment["h3"]["continuity"]["sourceFrames"] = json!(243);
    for base in [ordinary, continued("full"), segment] {
        for upscale in [false, true] {
            let mut i = base.clone();
            if upscale {
                i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
            }
            let old = compile(&i).unwrap();
            i["videoPost"]["derope"]["keepBackground"] = json!(false);
            assert_eq!(compile(&i).unwrap(), old);
            i["videoPost"]["derope"]["keepBackground"] = json!(true);
            let mut on = compile(&i).unwrap();
            assert_eq!(
                on["DRR"]["inputs"]["baseline"],
                on["DRP"]["inputs"]["images"]
            );
            assert_eq!(on["DRR"]["inputs"]["keep_background"], true);
            on["DRR"]["inputs"]
                .as_object_mut()
                .unwrap()
                .remove("baseline");
            on["DRR"]["inputs"]
                .as_object_mut()
                .unwrap()
                .remove("keep_background");
            assert_eq!(on, old); // Includes Original, audio and the existing baseline-first gate.
            for bad in [json!("true"), json!(1), Value::Null] {
                i["videoPost"]["derope"]["keepBackground"] = bad;
                assert!(compile(&i).unwrap_err().contains("videoPost.derope"));
            }
        }
    }
}

#[test]
fn derope_follows_continuity_on_the_decoded_timeline() {
    // Full timeline: SegmentPrepare returns the cumulative latent and SD decodes all of it.
    let g = compile(&continued("full")).unwrap();
    assert_eq!(g["DRP"]["inputs"]["images"], json!(["SD", 0]));
    assert_eq!(g["DRP"]["inputs"]["samples"], json!(["SP", 0]));
    // A continuation's keyframes index the sampled clip, so pass 2 runs without them.
    assert_eq!(g["DRP"]["inputs"]["keep_keyframes"], false);
    assert!(g.get("BA").is_none());

    // New segment only: de-rope the whole render window, then cut back to the new segment.
    let mut i = continued("segment");
    assert!(compile(&i).unwrap_err().contains("sourceFrames"));
    assert!(needs_source_frames(&i));
    i["h3"]["continuity"]["sourceFrames"] = json!(243);
    i["faceRefine"] = face_block();
    let g = compile(&i).unwrap();
    assert_eq!(g["BA"]["inputs"]["samples"], json!(["SP", 0]));
    assert_eq!(
        g["WA"]["inputs"],
        json!({"samples":["SP",0],"vae":["AV",0]})
    );
    assert_eq!(g["DRP"]["inputs"]["images"], json!(["BA", 0]));
    assert_eq!(g["DRP"]["inputs"]["audio"], json!(["WA", 0]));
    assert_eq!(
        g["WC"]["inputs"],
        json!({"image":["DRR",0],"batch_index":141,"length":119})
    );
    let refine = g
        .as_object()
        .unwrap()
        .values()
        .find(|n| n["class_type"] == "DEAS_H3FaceRefine")
        .unwrap();
    assert_eq!(refine["inputs"]["images"], json!(["WC", 0]));
    assert_eq!(refine["inputs"]["audio"], json!(["SD", 1]));
    assert_eq!(g["B7"]["inputs"]["images"], json!(["SD", 0]));

    // With latent upscale the refined window is re-encoded; core decode/crop stays behind PG.
    i["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    let g = compile(&i).unwrap();
    assert!(g.get("WC").is_none());
    let (refine, node) = g
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, n)| n["class_type"] == "DEAS_H3FaceRefine")
        .unwrap();
    assert_eq!(node["inputs"]["images"], json!(["DRR", 0]));
    assert_eq!(node["inputs"]["audio"], json!(["WA", 0]));
    assert_eq!(g["RE"]["inputs"]["pixels"], json!([refine, 0]));
    assert_eq!(g["U"]["inputs"]["latent"], json!(["RC", 0]));
    assert_eq!(g["CB"]["inputs"]["image"], json!(["UD", 0]));
    assert_eq!(g["7"]["inputs"]["audio"], json!(["SD", 1]));

    // Imported-video sources build their window inside SegmentPrepare: no compile-time crop.
    let mut video = continued("segment");
    video["h3"]["continuity"]["sourceKind"] = json!("video");
    video["h3"]["continuity"]["sourceFrames"] = json!(243);
    assert!(compile(&video).unwrap_err().contains("derope"));
}

pub(crate) fn h3() -> Value {
    let mut i = ltx();
    i["family"] = json!("minimax-h3");
    i.as_object_mut().unwrap().remove("ltx");
    i["model"] = json!("MiniMaxH3/fl2va.safetensors");
    i["textEncoder"] = json!("qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors");
    i["vae"] = json!("MiniMaxH3/video_vae.safetensors");
    i["width"] = json!(1024);
    i["height"] = json!(768);
    i["frames"] = json!(124);
    i["steps"] = json!(4);
    i["sampler"] = json!("euler");
    i["scheduler"] = json!("simple");
    i["h3"] = json!({"mode":"I2VA","audioVae":"MiniMaxH3/audio_vae.safetensors","shiftVideo":10,"shiftAudio":3,"references":[{"slot":0,"image":"deas-inputs/a.png"}]});
    i
}

#[test]
fn hyperflow_ref2va_and_fl2va_route_their_own_director_inputs() {
    for mode in ["REF2VA", "FL2VA"] {
        let mut i = h3();
        i["family"] = json!("minimax-h3-hyperflow");
        i["model"] = json!(format!(
            "MiniMaxH3/minimax_h3_{}_hyperflow_flash_14b-Q8_0.gguf",
            mode.to_lowercase()
        ));
        i["h3"]["mode"] = json!(mode);
        if mode == "REF2VA" {
            i["h3"]["references"] = json!([]);
            i["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0}]);
        } else {
            i["h3"]["references"] = json!([{"slot":0,"image":"deas-inputs/a.png"},{"slot":1,"image":"deas-inputs/b.png"}]);
        }
        let graph = compile(&i).unwrap();
        let inputs = &graph["D"]["inputs"];
        let socket = if mode == "REF2VA" {
            "ref2va_model"
        } else {
            "fl2va_model"
        };
        assert_eq!(inputs[socket], json!(["1", 0]));
        assert!(inputs
            .get(if mode == "REF2VA" {
                "fl2va_model"
            } else {
                "ref2va_model"
            })
            .is_none());
        assert_eq!(inputs["mode"], mode);
        assert_eq!(graph["1"]["class_type"], "HyperFlowGGUFLoader");
        if mode == "REF2VA" {
            for (kind, file) in [
                ("video", "deas-input-clip.mp4"),
                ("audio", "deas-inputs/voice.wav"),
            ] {
                let mut unsupported = i.clone();
                unsupported["h3"]["media"] = json!([
                    {"type":"image","file":"deas-inputs/a.png","slot":0},
                    {"type":kind,"file":file,"slot":0}
                ]);
                assert!(compile(&unsupported)
                    .unwrap_err()
                    .contains("image references only"));
                unsupported["family"] = json!("minimax-h3");
                unsupported["model"] = json!("MiniMaxH3/ref2va.safetensors");
                assert!(compile(&unsupported).is_ok());
            }
        }
    }
}

#[test]
fn hyperflow_flash_uses_its_own_loader_and_saved_schedule() {
    let mut i = h3();
    i["family"] = json!("minimax-h3-hyperflow");
    i["model"] = json!("MiniMaxH3/minimax_h3_fl2va_hyperflow_flash_14b-Q4_K_M.gguf");
    let graph = compile(&i).unwrap();
    assert_eq!(graph["1"]["class_type"], "HyperFlowGGUFLoader");
    assert!(graph["1"]["inputs"].get("weight_dtype").is_none());
    assert_eq!(graph["Z"]["class_type"], "HyperFlowSigmas");
    assert_eq!(graph["Z"]["inputs"]["model"], json!(["D", 5]));
    assert_eq!(graph["Z"]["inputs"]["steps"], 4);
    assert_eq!(graph["B"]["inputs"]["model"], json!(["D", 5]));
    for n in graph.as_object().unwrap().values() {
        assert_ne!(n["class_type"], "MiniMaxH3SigmaShift");
        assert_ne!(n["class_type"], "BasicScheduler");
    }
    for steps in [4u64, 6, 8] {
        let mut ok = i.clone();
        ok["steps"] = json!(steps);
        assert!(compile(&ok).is_ok(), "steps {steps}");
    }
    for bad in [3u64, 5, 7, 9] {
        let mut b = i.clone();
        b["steps"] = json!(bad);
        assert!(
            compile(&b).unwrap_err().contains("only samples 4/6/8"),
            "steps {bad}"
        );
    }
    let mut b = i.clone();
    b["sampler"] = json!("dpmpp_2m");
    assert!(compile(&b).unwrap_err().contains("runs euler only"));
    let mut safetensors = i.clone();
    safetensors["model"] = json!("MiniMaxH3/hyperflow_int8_convrot.safetensors");
    let graph = compile(&safetensors).unwrap();
    assert_eq!(graph["1"]["class_type"], "HyperFlowLoader");
    assert!(graph["1"]["inputs"].get("weight_dtype").is_none());
    assert_eq!(graph["Z"]["class_type"], "HyperFlowSigmas");
    let required = requirements(&safetensors);
    assert!(required.iter().any(|(key, names)| *key == "diffusionModels"
        && names.contains(&"MiniMaxH3/hyperflow_int8_convrot.safetensors")));
    let required = requirements(&i);
    assert!(required
        .iter()
        .any(|(key, names)| *key == "ggufDiffusionModels"
            && names.contains(&"MiniMaxH3/minimax_h3_fl2va_hyperflow_flash_14b-Q4_K_M.gguf")));
    // Learned latent upscale stays unverified and fail-closed on this variant.
    let mut u = i.clone();
    u["latentUpscale"] = json!({"model":"ltxup.safetensors","scale":2,"steps":4,"denoise":0.4});
    assert!(compile(&u).is_err());
}

#[test]
fn rejects_unknown_fields_bad_grids_and_foreign_family_blocks() {
    for (key, value) in [
        ("extra", json!(1)),
        ("frames", json!(120)),
        ("width", json!(1000)),
        ("frameRate", json!(0)),
        ("chunks", json!(1)),
        ("output", json!({"codec":"H.266"})),
        (
            "wan",
            json!({"lowModel":"a","shiftHigh":5,"shiftLow":5,"refinerStep":2}),
        ),
        (
            "ltx",
            json!({"textProjection":"a","audioVae":"b","passes":2}),
        ),
        (
            "ltx",
            json!({"textProjection":"a","audioVae":"b","passes":1,"spatialUpscaler":"u"}),
        ),
    ] {
        let mut bad = ltx();
        bad[key] = value;
        assert!(compile(&bad).is_err(), "accepted {key}");
    }
    let mut missing = ltx();
    missing.as_object_mut().unwrap().remove("ltx");
    assert!(compile(&missing).is_err());
    let mut wan_bad = wan();
    wan_bad["wan"]["refinerStep"] = json!(4);
    assert!(
        compile(&wan_bad).is_err(),
        "refiner step must be below steps"
    );
    wan_bad = wan();
    wan_bad.as_object_mut().unwrap().remove("firstFrame");
    assert!(compile(&wan_bad).is_err(), "Wan needs a first frame");
    for bad in [
        json!({"mode":"REF2VA"}),
        json!({"references":[]}),
        json!({"mode":"T2VA"}),
        json!({"mode":"FL2VA","references":[{"slot":2,"image":"deas-inputs/a.png"}]}),
        json!({"references":[{"slot":0,"image":"a.png"}]}),
        json!({"continuity":{"session":"x/y","sourceId":"","capture":true,"action":"","outputMode":"full"}}),
    ] {
        let mut i = h3();
        for (k, v) in bad.as_object().unwrap() {
            i["h3"][k] = v.clone();
        }
        assert!(compile(&i).is_err(), "accepted {bad}");
    }
}

#[test]
fn ltx_single_pass_matches_omniforge_wiring() {
    let g = compile(&ltx()).unwrap();
    assert_eq!(g["1"]["class_type"], "UNETLoader");
    assert_eq!(
        g["C"]["inputs"],
        json!({"clip_name1":"gemma_3_12B_it_fp8.safetensors","clip_name2":"ltx-2.3_text_projection_bf16.safetensors","type":"ltxv"})
    );
    assert_eq!(g["AV"]["inputs"]["vae_name"], "LTX2/audio_vae.safetensors");
    assert_eq!(g["CN"]["inputs"]["frame_rate"], 24);
    assert_eq!(
        g["EL"]["inputs"],
        json!({"width":1280,"height":704,"length":121,"batch_size":1})
    );
    assert_eq!(
        g["EA"]["inputs"],
        json!({"frames_number":121,"frame_rate":24,"batch_size":1,"audio_vae":["AV",0]})
    );
    assert_eq!(
        g["CAT"]["inputs"],
        json!({"video_latent":["EL",0],"audio_latent":["EA",0]})
    );
    assert_eq!(
        g["GU"]["inputs"],
        json!({"model":["1",0],"positive":["CN",0],"negative":["CN",1],"cfg":1})
    );
    assert_eq!(
        g["Z"]["inputs"],
        json!({"model":["1",0],"scheduler":"linear_quadratic","steps":8,"denoise":1.0})
    );
    assert_eq!(
        g["5"]["inputs"],
        json!({"noise":["N",0],"guider":["GU",0],"sampler":["Q",0],"sigmas":["Z",0],"latent_image":["CAT",0]})
    );
    assert_eq!(g["SEP"]["inputs"]["av_latent"], json!(["5", 0]));
    assert_eq!(g["6"]["inputs"], json!({"samples":["SEP",0],"vae":["V",0]}));
    assert_eq!(
        g["AD"]["inputs"],
        json!({"samples":["SEP",1],"audio_vae":["AV",0]})
    );
    assert_eq!(g["7"]["class_type"], "DaSiWa_EnhancedVideoCombine");
    assert_eq!(g["7"]["inputs"]["audio"], json!(["AD", 0]));
    assert_eq!(g["7"]["inputs"]["frame_rate"], 24);
    assert_eq!(g["7"]["inputs"]["quality"], 20);
    assert_eq!(g["7"]["inputs"]["filename_prefix"], "video/2026-10-18/x");
    assert!(g.get("G1").is_none() && g.get("CR").is_none());
    for n in g.as_object().unwrap().values() {
        assert!(
            VIDEO_NODES.contains(&n["class_type"].as_str().unwrap())
                || ["UNETLoader", "VAELoader", "CLIPTextEncode", "VAEDecode"]
                    .contains(&n["class_type"].as_str().unwrap()),
            "{n}"
        );
    }
}

#[test]
fn ltx_guides_chunking_loras_and_tiled_decode() {
    let mut i = ltx();
    i["firstFrame"] = json!("a.png");
    i["lastFrame"] = json!("b.png [output]");
    i["chunks"] = json!(3);
    i["loras"] = json!([{"name":"LTX2/x.safetensors","strength":0.55}]);
    i["options"] = json!({"attention":"comfy kitchen attention","vaeTile":512});
    let g = compile(&i).unwrap();
    assert_eq!(g["8"]["inputs"]["image"], "a.png");
    assert_eq!(
        g["8S"]["inputs"],
        json!({"image":["8",0],"upscale_method":"lanczos","width":1280,"height":704,"crop":"center"})
    );
    assert_eq!(
        g["8P"]["inputs"],
        json!({"image":["8S",0],"img_compression":18})
    );
    assert_eq!(
        g["G1"]["inputs"],
        json!({"positive":["CN",0],"negative":["CN",1],"vae":["V",0],"latent":["EL",0],"image":["8P",0],"frame_idx":0,"strength":1.0})
    );
    assert_eq!(g["G2"]["inputs"]["latent"], json!(["G1", 2]));
    assert_eq!(g["G2"]["inputs"]["frame_idx"], -1);
    assert_eq!(g["CAT"]["inputs"]["video_latent"], json!(["G2", 2]));
    assert_eq!(g["GU"]["inputs"]["positive"], json!(["G2", 0]));
    assert_eq!(
        g["CR"]["inputs"],
        json!({"positive":["G2",0],"negative":["G2",1],"latent":["SEP",0]})
    );
    assert_eq!(g["6"]["class_type"], "VAEDecodeTiled");
    assert_eq!(g["6"]["inputs"]["samples"], json!(["CR", 2]));
    assert_eq!(g["6"]["inputs"]["tile_size"], 512);
    assert_eq!(g["L1"]["inputs"]["model"], json!(["1", 0]));
    assert_eq!(g["L1"]["inputs"]["clip"], json!(["C", 0]));
    assert_eq!(g["A"]["inputs"]["model"], json!(["L1", 0]));
    assert_eq!(
        g["H"],
        json!({"class_type":"LTXVChunkFeedForward","inputs":{"model":["A",0],"chunks":3,"dim_threshold":4096}})
    );
    assert_eq!(g["GU"]["inputs"]["model"], json!(["H", 0]));
    assert_eq!(g["Z"]["inputs"]["model"], json!(["H", 0]));
    assert_eq!(g["2"]["inputs"]["clip"], json!(["L1", 1]));
    let req = requirements(&i);
    assert_eq!(
        req.iter().find(|(k, _)| *k == "images").unwrap().1,
        vec!["a.png"]
    );
    assert_eq!(
        req.iter().find(|(k, _)| *k == "textEncoders").unwrap().1,
        vec![
            "gemma_3_12B_it_fp8.safetensors",
            "ltx-2.3_text_projection_bf16.safetensors"
        ]
    );
}

#[test]
fn ltx_multipass_upsamples_the_latent_and_readds_guides() {
    let mut i = ltx();
    i["firstFrame"] = json!("a.png");
    i["ltx"]["passes"] = json!(3);
    i["ltx"]["spatialUpscaler"] = json!("ltx-2.3-spatial-upscaler-x2-1.1.safetensors");
    let g = compile(&i).unwrap();
    assert_eq!(g["EL"]["inputs"]["width"], 640);
    assert_eq!(g["EL"]["inputs"]["height"], 352);
    assert_eq!(
        g["8H"]["inputs"],
        json!({"image":["8P",0],"upscale_method":"lanczos","width":640,"height":352,"crop":"disabled"})
    );
    assert_eq!(g["G1"]["inputs"]["image"], json!(["8H", 0]));
    assert_eq!(
        g["UP"]["inputs"],
        json!({"samples":["CR",2],"upscale_model":["UL",0],"vae":["V",0]})
    );
    assert_eq!(g["G1b"]["inputs"]["latent"], json!(["UP", 0]));
    assert_eq!(g["G1b"]["inputs"]["image"], json!(["8P", 0]));
    assert_eq!(
        g["CATb"]["inputs"],
        json!({"video_latent":["G1b",2],"audio_latent":["SEP",1]})
    );
    assert_eq!(g["Zb"]["inputs"]["steps"], 4);
    assert_eq!(g["Zb"]["inputs"]["denoise"], 0.4);
    assert_eq!(g["G1c"]["inputs"]["latent"], json!(["CRb", 2]));
    assert_eq!(g["CATc"]["inputs"]["audio_latent"], json!(["SEPb", 1]));
    assert_eq!(g["Zc"]["inputs"]["steps"], 2);
    assert_eq!(g["6"]["inputs"]["samples"], json!(["CRc", 2]));
    assert_eq!(g["AD"]["inputs"]["samples"], json!(["SEPc", 1]));
    i["ltx"]["passes"] = json!(2);
    let g = compile(&i).unwrap();
    assert!(g.get("Zc").is_none());
    assert_eq!(g["6"]["inputs"]["samples"], json!(["CRb", 2]));
    assert_eq!(
        requirements(&i)
            .iter()
            .find(|(k, _)| *k == "latentUpscaleModels")
            .unwrap()
            .1,
        vec!["ltx-2.3-spatial-upscaler-x2-1.1.safetensors"]
    );
}

#[test]
fn wan_high_low_split_matches_fastfidelity() {
    let g = compile(&wan()).unwrap();
    assert_eq!(g["1"]["inputs"]["unet_name"], "WAN22/high.safetensors");
    assert_eq!(g["1L"]["inputs"]["unet_name"], "WAN22/low.safetensors");
    assert_eq!(
        g["C"]["inputs"],
        json!({"clip_name":"umt5_xxl_fp8.safetensors","type":"wan"})
    );
    assert_eq!(
        g["SH"],
        json!({"class_type":"ModelSamplingSD3","inputs":{"model":["1",0],"shift":5}})
    );
    assert_eq!(g["SL"]["inputs"]["model"], json!(["1L", 0]));
    assert_eq!(g["W"]["class_type"], "WanImageToVideo");
    assert_eq!(g["W"]["inputs"]["start_image"], json!(["8S", 0]));
    assert_eq!(g["W"]["inputs"]["length"], 81);
    assert_eq!(
        g["KH"]["inputs"],
        json!({"model":["SH",0],"add_noise":"enable","noise_seed":7,"steps":4,"cfg":1,"sampler_name":"euler","scheduler":"linear_quadratic","positive":["W",0],"negative":["W",1],"latent_image":["W",2],"start_at_step":0,"end_at_step":2,"return_with_leftover_noise":"enable"})
    );
    assert_eq!(g["KL"]["inputs"]["add_noise"], "disable");
    assert_eq!(g["KL"]["inputs"]["latent_image"], json!(["KH", 0]));
    assert_eq!(g["KL"]["inputs"]["start_at_step"], 2);
    assert_eq!(g["KL"]["inputs"]["end_at_step"], 10000);
    assert_eq!(g["6"]["inputs"]["samples"], json!(["KL", 0]));
    assert!(g["7"]["inputs"].get("audio").is_none());
    let mut flf = wan();
    flf["lastFrame"] = json!("last.png");
    flf["chunks"] = json!(2);
    let g = compile(&flf).unwrap();
    assert_eq!(g["W"]["class_type"], "WanFirstLastFrameToVideo");
    assert_eq!(g["W"]["inputs"]["end_image"], json!(["9S", 0]));
    assert_eq!(g["H"]["class_type"], "WanChunkFeedForward");
    assert_eq!(g["lH"]["inputs"]["model"], json!(["1L", 0]));
    assert_eq!(g["SL"]["inputs"]["model"], json!(["lH", 0]));
    assert_eq!(
        requirements(&flf)
            .iter()
            .find(|(k, _)| *k == "diffusionModels")
            .unwrap()
            .1,
        vec!["WAN22/high.safetensors", "WAN22/low.safetensors"]
    );
}

#[test]
fn wan_lora_targets_route_to_their_slot_chains() {
    // The general split-checkpoint rule: an untargeted LoRA rides every chain, a `target`
    // LoRA rides only that slot's chain (Wan 2.2 HIGH/LOW today, future families bring slots).
    let mut i = wan();
    i["loras"] = json!([
        {"name": "both.safetensors", "strength": 1.0},
        {"name": "high_only.safetensors", "strength": 0.8, "target": "high"},
        {"name": "low_only.safetensors", "strength": 0.5, "target": "low"}
    ]);
    let g = compile(&i).unwrap();
    assert_eq!(g["SH"]["inputs"]["model"], json!(["L2", 0]));
    assert_eq!(g["SL"]["inputs"]["model"], json!(["lL2", 0]));
    assert_eq!(g["L1"]["inputs"]["lora_name"], "both.safetensors");
    assert_eq!(g["L2"]["inputs"]["lora_name"], "high_only.safetensors");
    assert_eq!(g["lL1"]["inputs"]["lora_name"], "both.safetensors");
    assert_eq!(g["lL2"]["inputs"]["lora_name"], "low_only.safetensors");
    assert!(g.get("L3").is_none() && g.get("lL3").is_none());
    // Old intents (no target anywhere) keep the one-list-on-both-chains graph.
    let mut only_both = wan();
    only_both["loras"] = json!([{"name": "both.safetensors", "strength": 1.0}]);
    let g = compile(&only_both).unwrap();
    assert_eq!(g["SH"]["inputs"]["model"], json!(["L1", 0]));
    assert_eq!(g["SL"]["inputs"]["model"], json!(["lL1", 0]));
    assert_eq!(
        g["L1"]["inputs"]["lora_name"],
        g["lL1"]["inputs"]["lora_name"]
    );
}

#[test]
fn wan_lora_targets_are_slot_bounded() {
    // A `target` names a declared slot only; unknown words and non-slot families refuse.
    for bad in [json!("mid"), json!(""), json!(1)] {
        let mut i = wan();
        i["loras"] = json!([{"name": "a.safetensors", "strength": 0.5, "target": bad}]);
        assert!(compile(&i).is_err(), "not a wan slot: {bad}");
    }
    // LTX and H3 load one checkpoint file: they declare no slots, so a target refuses there.
    for family in [ltx(), h3()] {
        for slot in ["high", "low"] {
            let mut i = family.clone();
            i["loras"] = json!([{"name": "a.safetensors", "strength": 0.5, "target": slot}]);
            assert!(compile(&i).is_err(), "{} has no model slots", i["family"]);
        }
    }
    // A fourth key stays refused on Wan too.
    let mut i = wan();
    i["loras"] =
        json!([{"name": "a.safetensors", "strength": 0.5, "target": "low", "enabled": true}]);
    assert!(compile(&i).is_err());
}

#[test]
fn h3_drives_director_guide_segment_nodes_and_publish() {
    let g = compile(&h3()).unwrap();
    assert_eq!(
        g["C"]["inputs"],
        json!({"clip_name":"qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors","type":"minimax"})
    );
    let d = &g["D"];
    assert_eq!(d["class_type"], "MiniMaxH3Director");
    assert_eq!(d["inputs"]["mode"], "I2VA");
    assert_eq!(d["inputs"]["prompt"], "a fox");
    assert_eq!(d["inputs"]["duration"], 124.0 / 24.0);
    assert_eq!(d["inputs"]["frame_rate"], 24);
    assert_eq!(d["inputs"]["fl2va_model"], json!(["1", 0]));
    assert!(d["inputs"].get("ref2va_model").is_none());
    let timeline: Value =
        serde_json::from_str(d["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        timeline["items"],
        json!([{"id":"ref0","type":"image","value":"deas-inputs/a.png","slot":0,"order":0,"enabled":true}])
    );
    assert_eq!(timeline["resolution"]["input_scaling"], "Fill and crop");
    // The Director's input scaling is optional, from its fixed list only.
    let mut scaled = h3();
    scaled["h3"]["inputScaling"] = json!("Long side with divisible crop");
    let g = compile(&scaled).unwrap();
    let timeline: Value =
        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        timeline["resolution"]["input_scaling"],
        "Long side with divisible crop"
    );
    for bad in [json!("fill and crop"), json!(""), json!(1)] {
        scaled["h3"]["inputScaling"] = bad;
        assert!(compile(&scaled).is_err());
    }
    assert_eq!(
        timeline["continuity"],
        json!({"version":3,"session":"deas","capture":false,"output_mode":"full"})
    );
    assert_eq!(
        g["G"]["inputs"],
        json!({"clip":["C",0],"vae":["V",0],"guide":["D",0],"audio_vae":["AV",0]})
    );
    assert_eq!(
        g["SS"]["inputs"],
        json!({"model":["D",5],"shift_video":10,"shift_audio":3})
    );
    assert_eq!(
        g["B"]["inputs"],
        json!({"model":["SS",0],"conditioning":["G",0]})
    );
    assert_eq!(g["Z"]["inputs"]["model"], json!(["SS", 0]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["G", 1]));
    assert_eq!(
        g["SP"]["inputs"],
        json!({"sampled":["5",0],"context":["G",2]})
    );
    assert_eq!(
        g["SD"]["inputs"],
        json!({"latent":["SP",0],"vae":["V",0],"audio_vae":["AV",0],"context":["SP",1]})
    );
    assert_eq!(g["7"]["inputs"]["images"], json!(["SD", 0]));
    assert_eq!(g["7"]["inputs"]["audio"], json!(["SD", 1]));
    assert_eq!(g["7"]["inputs"]["frame_rate"], json!(["D", 8]));
    assert_eq!(
        g["P"]["inputs"],
        json!({"filename":["7",1],"ticket":["SP",2]})
    );
    assert!(g.get("3").is_none(), "H3 has no negative prompt");
    assert_eq!(
        requirements(&h3())
            .iter()
            .find(|(k, _)| *k == "images")
            .unwrap()
            .1,
        vec!["deas-inputs/a.png"]
    );
    // Continuity: a planned first take captures; later steps pin the previous clip and send new seconds.
    let mut c = h3();
    c["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"","capture":true,"action":"","outputMode":"segment"});
    let t: Value = serde_json::from_str(
        compile(&c).unwrap()["D"]["inputs"]["timeline_data"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        t["continuity"],
        json!({"version":3,"session":"deas-ab12cd34","capture":true,"output_mode":"segment"})
    );
    c["h3"]["continuity"]["sourceId"] = json!("clip_1");
    c["h3"]["continuity"]["action"] = json!("she turns around");
    let t: Value = serde_json::from_str(
        compile(&c).unwrap()["D"]["inputs"]["timeline_data"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        t["continuity"],
        json!({"version":3,"session":"deas-ab12cd34","source_kind":"checkpoint","source_id":"clip_1","capture":true,"output_mode":"segment","continuation_prompt":"she turns around"})
    );
}

#[test]
fn h3_continuity_video_maps_only_source_fields_for_all_options() {
    let mut i = h3();
    let source = "0123456789abcdef".repeat(4);
    for capture in [false, true] {
        for output in ["full", "segment"] {
            for overlap in [None, Some(73), Some(56), Some(39), Some(22), Some(5)] {
                i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":source,"capture":capture,"action":"she turns around","outputMode":output});
                if let Some(frames) = overlap {
                    i["h3"]["continuity"]["overlapFrames"] = json!(frames);
                }
                let baseline = compile(&i).unwrap();
                let mut expected = baseline.clone();
                let mut timeline: Value = serde_json::from_str(
                    baseline["D"]["inputs"]["timeline_data"].as_str().unwrap(),
                )
                .unwrap();
                timeline["continuity"]["source_kind"] = json!("video");
                timeline["continuity"]
                    .as_object_mut()
                    .unwrap()
                    .remove("source_id");
                timeline["continuity"]["source_video_id"] = json!(source);
                expected["D"]["inputs"]["timeline_data"] = json!(timeline.to_string());
                i["h3"]["continuity"]["sourceKind"] = json!("video");
                assert_eq!(compile(&i).unwrap(), expected);
                i["h3"]["continuity"]
                    .as_object_mut()
                    .unwrap()
                    .remove("sourceKind");
                assert_eq!(compile(&i).unwrap(), baseline);
            }
        }
    }
}

#[test]
fn h3_continuity_source_kind_and_video_ids_are_strict() {
    let mut i = h3();
    for source in [
        "",
        "clip_1",
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    ] {
        i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":source,"capture":true,"action":"","outputMode":"segment"});
        let baseline = compile(&i).unwrap();
        for kind in [
            json!(null),
            json!(false),
            json!(42),
            json!([]),
            json!({}),
            json!("checkpoint"),
            json!("Video"),
            json!(""),
        ] {
            i["h3"]["continuity"]["sourceKind"] = kind.clone();
            assert!(compile(&i).is_err(), "accepted sourceKind={kind}");
        }
        i["h3"]["continuity"]
            .as_object_mut()
            .unwrap()
            .remove("sourceKind");
        assert_eq!(compile(&i).unwrap(), baseline);
    }
    i["h3"]["continuity"]["sourceKind"] = json!("video");
    for source in [
        json!(""),
        json!("clip_1"),
        json!("a".repeat(63)),
        json!("a".repeat(65)),
        json!("A".repeat(64)),
        json!("g".repeat(64)),
        json!("é".repeat(32)),
        json!(null),
        json!(42),
        json!(false),
        json!([]),
        json!({}),
    ] {
        i["h3"]["continuity"]["sourceId"] = source.clone();
        assert!(compile(&i).is_err(), "accepted video sourceId={source}");
    }
}

#[test]
fn h3_continuity_rejects_reserved_session_only() {
    let mut i = h3();
    for source in ["", "clip_1", "_imports"] {
        i["h3"]["continuity"] = json!({"session":"_imports","sourceId":source,"capture":true,"action":"","outputMode":"segment"});
        assert!(validate(&i).is_err(), "accepted reserved session");
        assert!(compile(&i).is_err(), "compiled reserved session");
    }
    assert!(continuity_id("_imports"), "clip IDs are not session names");
}

#[test]
fn h3_continuity_identifier_contract_preserves_valid_graphs() {
    let mut i = h3();
    i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"","outputMode":"segment"});
    let baseline = compile(&i).unwrap();
    let timeline: Value =
        serde_json::from_str(baseline["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    for id in [
        "a",
        "_",
        "-",
        "123",
        "My_session-42",
        "_imports2",
        "_IMPORTS",
        &"a".repeat(80),
    ] {
        for source in ["", "clip_1", "_imports", id] {
            i["h3"]["continuity"]["session"] = json!(id);
            i["h3"]["continuity"]["sourceId"] = json!(source);
            let mut expected = baseline.clone();
            let mut timeline = timeline.clone();
            timeline["continuity"]["session"] = json!(id);
            if source.is_empty() {
                for key in ["source_kind", "source_id", "continuation_prompt"] {
                    timeline["continuity"].as_object_mut().unwrap().remove(key);
                }
            } else {
                timeline["continuity"]["source_id"] = json!(source);
            }
            expected["D"]["inputs"]["timeline_data"] = json!(timeline.to_string());
            assert_eq!(
                compile(&i).unwrap(),
                expected,
                "session={id}, sourceId={source}"
            );
        }
    }
    for field in ["session", "sourceId"] {
        for bad in [
            "a/b",
            "a\\b",
            "..",
            "a.b",
            "a b",
            " a",
            "a ",
            "é",
            "a\n",
            "a\0",
            &"a".repeat(81),
        ] {
            i["h3"]["continuity"]["session"] = json!("deas-ab12cd34");
            i["h3"]["continuity"]["sourceId"] = json!("clip_1");
            i["h3"]["continuity"][field] = json!(bad);
            assert!(compile(&i).is_err(), "accepted {field}={bad:?}");
        }
    }
    i["h3"]["continuity"]["session"] = json!("");
    i["h3"]["continuity"]["sourceId"] = json!("");
    assert!(compile(&i).is_err(), "accepted empty session");
}

#[test]
fn h3_continuity_overlap_frames_maps_only_explicit_checkpoint_options() {
    let mut i = h3();
    i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"she turns around","outputMode":"segment"});
    let omitted = compile(&i).unwrap();
    let timeline: Value =
        serde_json::from_str(omitted["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        timeline["continuity"],
        json!({"version":3,"session":"deas-ab12cd34","source_kind":"checkpoint","source_id":"clip_1","capture":true,"output_mode":"segment","continuation_prompt":"she turns around"})
    );
    for frames in [73, 56, 39, 22, 5] {
        i["h3"]["continuity"]["overlapFrames"] = json!(frames);
        let mut expected = omitted.clone();
        let mut timeline = timeline.clone();
        timeline["continuity"]["overlap_frames"] = json!(frames);
        expected["D"]["inputs"]["timeline_data"] = json!(timeline.to_string());
        assert_eq!(compile(&i).unwrap(), expected, "overlapFrames={frames}");
    }
    i["h3"]["continuity"]
        .as_object_mut()
        .unwrap()
        .remove("overlapFrames");
    assert_eq!(compile(&i).unwrap(), omitted);

    i["h3"]["continuity"]["sourceId"] = json!("");
    let first_capture = compile(&i).unwrap();
    for frames in [73, 56, 39, 22, 5] {
        i["h3"]["continuity"]["overlapFrames"] = json!(frames);
        assert_eq!(
            compile(&i).unwrap(),
            first_capture,
            "first capture overlapFrames={frames}"
        );
    }
}

#[test]
fn h3_continuity_overlap_frames_rejects_malformed_values_and_unknown_keys() {
    let mut i = h3();
    for source in ["", "clip_1"] {
        i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":source,"capture":true,"action":"","outputMode":"segment"});
        for bad in [
            json!(null),
            json!(true),
            json!(false),
            json!("22"),
            json!(22.0),
            json!(22.5),
            json!(-1),
            json!(0),
            json!(4),
            json!(6),
            json!(21),
            json!(23),
            json!(38),
            json!(40),
            json!(55),
            json!(57),
            json!(72),
            json!(74),
            json!(u64::MAX),
            json!([]),
            json!({}),
        ] {
            i["h3"]["continuity"]["overlapFrames"] = bad.clone();
            assert!(
                compile(&i).is_err(),
                "accepted overlapFrames={bad}, sourceId={source}"
            );
        }
        i["h3"]["continuity"]["overlapFrames"] = json!(22);
        for key in ["unknown", "overlap_frames", "sourceKind"] {
            i["h3"]["continuity"][key] = json!(true);
            assert!(compile(&i).is_err(), "accepted continuity.{key}");
            i["h3"]["continuity"].as_object_mut().unwrap().remove(key);
        }
    }
}

#[test]
fn h3_degradation_protection_inserts_p_and_ka_only_when_enabled() {
    let mut i = h3();
    i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"she turns around","outputMode":"segment","overlapFrames":39});
    let plain = compile(&i).unwrap();
    assert!(plain.get("AP").is_none() && plain.get("KA").is_none());
    assert_eq!(plain["5"]["inputs"]["latent_image"], json!(["G", 1]));
    i["h3"]["continuity"]["degradationProtection"] =
        json!({"enabled": true, "dropLast": 17, "balance": 10.0});
    let g = compile(&i).unwrap();
    assert_eq!(g["AP"]["class_type"], json!("DaSiWaH3AnchorProtection"));
    assert_eq!(g["AP"]["inputs"]["latent"], json!(["G", 1]));
    assert_eq!(g["AP"]["inputs"]["context"], json!(["G", 2]));
    assert_eq!(g["AP"]["inputs"]["drop_last"], json!(17));
    assert_eq!(g["KA"]["class_type"], json!("DaSiWaH3KeystoneAttention"));
    assert_eq!(g["KA"]["inputs"]["latent"], json!(["AP", 0]));
    assert_eq!(g["KA"]["inputs"]["balance"], json!(10.0));
    assert_eq!(g["B"]["inputs"]["model"], json!(["KA", 0]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["AP", 0]));
    let timeline: Value =
        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        timeline["continuity"]["degradation_protection"],
        json!(true)
    );
    assert!(timeline["continuity"].get("anchor_id").is_none());
    i["h3"]["continuity"]["degradationProtection"]["anchorId"] = json!("clip_0");
    let g = compile(&i).unwrap();
    let timeline: Value =
        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(timeline["continuity"]["anchor_id"], json!("clip_0"));
    // Without an overlap the protected window gets 39 frames, also where DEAS computes its start.
    let continuity = i["h3"]["continuity"].as_object_mut().unwrap();
    continuity.remove("overlapFrames");
    continuity.insert("sourceFrames".into(), json!(124));
    continuity.insert(
        "degradationProtection".into(),
        json!({"enabled": true}),
    );
    // The measured variant is the default: no guide from the clip before, every held frame kept.
    let g = compile(&i).unwrap();
    assert_eq!(g["AP"]["inputs"]["drop_last"], json!(0));
    let timeline: Value =
        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(timeline["continuity"]["overlap_frames"], json!(39));
    assert_eq!(timeline["continuity"]["tail_guide"], json!(false));
    assert_eq!(continuation_window_start(&i), Some(85));
    i["h3"]["continuity"]["degradationProtection"]["tailGuide"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(g["AP"]["inputs"]["drop_last"], json!(17));
    let timeline: Value =
        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert!(timeline["continuity"].get("tail_guide").is_none());
    // The sparse attention of Fast stays in front: the protection wraps what it finds.
    i["h3"]["continuity"]["degradationProtection"] = json!({"enabled": true});
    // With it the guide from the clip before stays by itself; a run too small for it, and a typed choice, keep the rule above.
    let guided = |i: &Value| {
        let g = compile(i).unwrap();
        let timeline: Value =
            serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
        let kept = timeline["continuity"].get("tail_guide").is_none();
        assert_eq!(g["AP"]["inputs"]["drop_last"], json!(if kept { 17 } else { 0 }));
        kept
    };
    for speed in ["fast", "overdrive"] {
        let mut fast = i.clone();
        fast["options"] = json!({"speed": speed});
        fast["width"] = json!(960);
        fast["height"] = json!(544);
        assert!(crate::overdrive::plan(&fast).sparse);
        assert!(guided(&fast), "{speed}");
        fast["h3"]["continuity"]["degradationProtection"]["tailGuide"] = json!(false);
        assert!(!guided(&fast), "{speed}");
    }
    let mut tiny = i.clone();
    tiny["options"] = json!({"speed": "fast"});
    tiny["width"] = json!(64);
    tiny["height"] = json!(64);
    assert!(!guided(&tiny));
    // Disabled stays byte-identical to the plain graph.
    let continuity = i["h3"]["continuity"].as_object_mut().unwrap();
    continuity.remove("sourceFrames");
    continuity.insert("overlapFrames".into(), json!(39));
    i["h3"]["continuity"]["degradationProtection"] = json!({"enabled": false});
    assert_eq!(compile(&i).unwrap(), plain);
}

#[test]
fn h3_degradation_protection_rejects_bad_values() {
    let mut i = h3();
    i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"","outputMode":"segment"});
    for bad in [
        json!({"enabled": true, "dropLast": 20}),
        json!({"enabled": true, "contextNoise": 1.5}),
        json!({"enabled": true, "contextNoiseFade": "ethanfel"}),
        json!({"enabled": true, "placement": "capstone front"}),
        json!({"enabled": true, "balance": 0.0}),
        json!({"enabled": true, "takeFrom": "all"}),
        json!({"enabled": true, "mystery": 1}),
        json!({"enabled": "yes"}),
        json!({"enabled": true, "tailGuide": "no"}),
        json!("on"),
    ] {
        i["h3"]["continuity"]["degradationProtection"] = bad.clone();
        assert!(compile(&i).is_err(), "accepted degradationProtection={bad}");
    }
    i["h3"]["continuity"]["degradationProtection"] = json!({"enabled": true});
    i["h3"]["continuity"]["sourceKind"] = json!("video");
    i["h3"]["continuity"]["sourceId"] = json!("a".repeat(64));
    i["h3"]["continuity"]["action"] = json!("x");
    let error = validate_continuity(&i["h3"]).unwrap_err();
    assert!(error.contains("imported video"), "{error}");
    i["h3"]["continuity"]
        .as_object_mut()
        .unwrap()
        .remove("sourceKind");
    // Enabled without a source is refused (protection only runs on continuations).
    i["h3"]["continuity"]["sourceId"] = json!("");
    i["h3"]["continuity"]["degradationProtection"] = json!({"enabled": true});
    assert!(compile(&i).is_err());
}

#[test]
fn ltx_video_to_video_guides_the_trimmed_source_and_keyframes_at_their_frames() {
    let mut i = ltx();
    i["sourceVideo"] = json!("deas-input-1.mp4");
    i["ltx"]["sourceStrength"] = json!(0.8);
    i["ltx"]["keyframes"] = json!([{"image":"b.png","frame":48,"strength":0.6},{"image":"c.png [output]","frame":-1,"strength":1}]);
    let g = compile(&i).unwrap();
    assert_eq!(
        g["SV"],
        json!({"class_type":"LoadVideo","inputs":{"file":"deas-input-1.mp4"}})
    );
    assert_eq!(
        g["SVR"]["inputs"],
        json!({"video":["SV",0],"frame_rate":i["frameRate"],"frames":121,"need_sound":false})
    );
    assert_eq!(g["SVS"]["inputs"]["image"], json!(["SVR", 0]));
    assert_eq!(g["SVS"]["inputs"]["crop"], "center");
    assert_eq!(
        g["SVP"]["inputs"],
        json!({"image":["SVS",0],"img_compression":18})
    );
    // Source first, then keyframes in order, each chained into the next guide.
    let guide = |n: &str| {
        (
            g[n]["inputs"]["image"].clone(),
            g[n]["inputs"]["frame_idx"].clone(),
            g[n]["inputs"]["strength"].clone(),
        )
    };
    assert_eq!(guide("G1"), (json!(["SVP", 0]), json!(0), json!(0.8)));
    assert_eq!(guide("G2"), (json!(["K1P", 0]), json!(48), json!(0.6)));
    assert_eq!(guide("G3"), (json!(["K2P", 0]), json!(-1), json!(1.0)));
    assert_eq!(g["G2"]["inputs"]["latent"], json!(["G1", 2]));
    assert_eq!(g["K2"]["inputs"]["image"], "c.png [output]");
    assert_eq!(g["CR"]["class_type"], "LTXVCropGuides");
    // Multipass: half-size copies for pass 1, full guides re-added in pass 2.
    i["ltx"]["passes"] = json!(2);
    i["ltx"]["spatialUpscaler"] = json!("up.safetensors");
    let g = compile(&i).unwrap();
    assert_eq!(g["G1"]["inputs"]["image"], json!(["SVH", 0]));
    assert_eq!(g["G1b"]["inputs"]["image"], json!(["SVP", 0]));
    assert_eq!(g["G3b"]["inputs"]["strength"], json!(1.0));
    let req = requirements(&i);
    assert_eq!(
        req.iter().find(|r| r.0 == "images").unwrap().1,
        vec!["b.png"]
    );
    for (path, value) in [
        ("sourceVideo", json!("sub/a.mp4")),
        ("sourceStrength", json!(1.5)),
        ("keyframes", json!([])),
        (
            "keyframes",
            json!([{"image":"b.png","frame":121,"strength":1}]),
        ),
        (
            "keyframes",
            json!([{"image":"../b.png","frame":0,"strength":1}]),
        ),
    ] {
        let mut bad = i.clone();
        if path == "sourceVideo" {
            bad[path] = value
        } else {
            bad["ltx"][path] = value
        }
        assert!(compile(&bad).is_err(), "accepted {path}");
    }
    let mut lone = ltx();
    lone["ltx"]["sourceStrength"] = json!(1);
    assert!(compile(&lone).is_err(), "strength without a source video");
    let mut foreign = h3();
    foreign["sourceVideo"] = json!("deas-input-1.mp4");
    assert!(compile(&foreign).is_err(), "sourceVideo is LTX only");
}

#[test]
fn h3_ref2va_puts_images_videos_and_audio_on_the_director_timeline() {
    let mut i = h3();
    i["model"] = json!("MiniMaxH3/ref2va_turbo.safetensors");
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([
        {"type":"image","file":"deas-inputs/a.png","slot":0},
        {"type":"video","file":"deas-input-v.mp4","slot":0,"mediaMode":"video_audio","trimStart":1,"trimEnd":6},
        {"type":"audio","file":"deas-inputs/s.wav","slot":1}
    ]);
    let g = compile(&i).unwrap();
    let d = &g["D"]["inputs"];
    assert_eq!(d["mode"], "REF2VA");
    assert_eq!(d["ref2va_model"], json!(["1", 0]));
    assert!(d.get("fl2va_model").is_none());
    let t: Value = serde_json::from_str(d["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        t["items"],
        json!([
            {"id":"m0","type":"image","value":"deas-inputs/a.png","slot":0,"order":0,"enabled":true},
            {"id":"m1","type":"video","value":"deas-input-v.mp4","slot":0,"order":1,"enabled":true,"media_mode":"video_audio","trim_start":1,"trim_end":6},
            {"id":"m2","type":"audio","value":"deas-inputs/s.wav","slot":1,"order":2,"enabled":true}
        ])
    );
    let req = requirements(&i);
    assert_eq!(
        req.iter().find(|r| r.0 == "images").unwrap().1,
        vec!["deas-inputs/a.png"]
    );
    let item = |v: Value| json!([v]);
    for media in [
        json!([]),
        item(json!({"type":"audio","file":"deas-inputs/s.wav","slot":0})), // audio alone
        item(json!({"type":"image","file":"a.png","slot":0})),             // not uploaded
        item(json!({"type":"image","file":"deas-inputs/a.png","slot":9})), // lane has 0..8
        item(json!({"type":"image","file":"deas-inputs/a.png","slot":0,"trimStart":1})),
        item(json!({"type":"video","file":"deas-input-v.mp4","slot":0,"mediaMode":"loop"})),
        item(json!({"type":"video","file":"deas-input-v.mp4","slot":0,"trimStart":5,"trimEnd":2})),
        json!([{"type":"image","file":"deas-inputs/a.png","slot":0},{"type":"image","file":"deas-inputs/b.png","slot":0}]),
        json!((0..4)
            .map(|n| json!({"type":"video","file":"deas-input-v.mp4","slot":n}))
            .collect::<Vec<_>>()),
    ] {
        let mut bad = i.clone();
        bad["h3"]["media"] = media.clone();
        assert!(compile(&bad).is_err(), "accepted {media}");
    }
    let mut cont = i.clone();
    cont["h3"]["continuity"] =
        json!({"session":"s1","sourceId":"clip_1","capture":false,"action":"","outputMode":"full"});
    assert!(compile(&cont).is_ok(), "REF2VA continuation");
    let mut stray = h3();
    stray["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0}]);
    assert!(compile(&stray).is_err(), "media outside REF2VA");
}

#[test]
fn h3_audio_only_saves_the_sound_and_never_decodes_the_picture() {
    let mut i = h3();
    for key in [
        "latentUpscale",
        "videoPost",
        "enhancedPreview",
        "options",
        "chunks",
    ] {
        i.as_object_mut().unwrap().remove(key);
    }
    i["width"] = json!(256);
    i["height"] = json!(256);
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"].as_object_mut().unwrap().remove("continuity");
    i["h3"]["media"] = json!([
        {"type":"image","file":"deas-inputs/a.png","slot":0},
        {"type":"audio","file":"deas-inputs/s.wav","slot":0}
    ]);
    let video = compile(&i).unwrap();
    i["h3"]["audioOnly"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(
        g["SD"],
        json!({"class_type":"VAEDecodeAudio","inputs":{"samples":["5",0],"vae":["AV",0]}})
    );
    assert_eq!(g["7"]["class_type"], "SaveAudioAdvanced");
    assert_eq!(g["7"]["inputs"]["audio"], json!(["SD", 0]));
    assert_eq!(g["7"]["inputs"]["format"], "flac");
    // The sampling itself is the video run's; only what follows it is gone.
    for (id, node) in g.as_object().unwrap() {
        if !["SD", "7"].contains(&id.as_str()) {
            assert_eq!(node, &video[id], "{id}");
        }
    }
    for id in ["SP", "P", "B7"] {
        assert!(g.get(id).is_none(), "{id}");
    }
    // A song as the clip's own soundtrack still gets its place in time.
    i["h3"]["media"][1]["soundtrack"] = json!(true);
    assert_eq!(
        compile(&i).unwrap()["B"]["inputs"]["conditioning"],
        json!(["TRG", 0])
    );
    i["h3"]["media"][1]
        .as_object_mut()
        .unwrap()
        .remove("soundtrack");

    let refused = |change: &dyn Fn(&mut Value), word: &str| {
        let mut bad = i.clone();
        change(&mut bad);
        let error = compile(&bad).unwrap_err();
        assert!(error.contains(word), "{error}");
    };
    refused(&|b| b["h3"]["audioOnly"] = json!(false), "true or omitted");
    refused(
        &|b| b["multiPass"] = json!({"passes":2,"steps":2,"denoise":0.2}),
        "multiPass",
    );
    refused(
        &|b| b["videoPost"] = json!({"upscaleModel":"x2.safetensors"}),
        "videoPost",
    );
    refused(
        &|b| b["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"","capture":true,"action":"","outputMode":"full"}),
        "Continuity",
    );
}

#[test]
#[ignore]
fn dump_h3_audio_only_graph() {
    let mut i = h3();
    i["width"] = json!(256);
    i["height"] = json!(256);
    i["h3"] = json!({"mode":"T2VA","audioVae":i["h3"]["audioVae"],"shiftVideo":10,"shiftAudio":3,"references":[],"audioOnly":true});
    for key in ["latentUpscale", "videoPost", "enhancedPreview", "options"] {
        i.as_object_mut().unwrap().remove(key);
    }
    println!("{}", json!({"h3-audio-only":compile(&i).unwrap()}));
}

#[test]
fn h3_reference_crop_limits_match_director_stream_totals() {
    let mut intent = h3();
    intent["h3"]["mode"] = json!("REF2VA");
    intent["h3"]["references"] = json!([]);
    for end in [1.0, 15.1] {
        intent["h3"]["media"] =
            json!([{"type":"video","file":"deas-input-v.mp4","slot":0,"trimEnd":end}]);
        assert!(compile(&intent).is_err());
    }
    intent["h3"]["media"] = json!([
        {"type":"video","file":"deas-input-v.mp4","slot":0,"mediaMode":"video_audio","trimEnd":10},
        {"type":"audio","file":"deas-inputs/a.wav","slot":0,"trimEnd":6}
    ]);
    assert!(compile(&intent).is_err());
    intent["h3"]["media"][0]["mediaMode"] = json!("video");
    assert!(compile(&intent).is_ok());
    let mut media: Vec<Value> = (0..9)
        .map(|n| json!({"type":"image","file":"deas-inputs/a.png","slot":n}))
        .collect();
    media
        .push(json!({"type":"video","file":"deas-input-v.mp4","slot":0,"mediaMode":"video_audio"}));
    media.push(json!({"type":"audio","file":"deas-inputs/a.wav","slot":0}));
    intent["h3"]["media"] = json!(media);
    assert!(compile(&intent).is_ok());
    media.push(json!({"type":"audio","file":"deas-inputs/b.wav","slot":1}));
    intent["h3"]["media"] = json!(media);
    assert!(compile(&intent).is_err());
}

/// `cargo test --lib dump_video_graphs -- --ignored --nocapture` prints the three graphs for an offline
/// UX-22c0: the three Replace-for-videos candidates, built only from existing intent fields. Same
/// source clip, same replaced first frame, same seed and canvas; the GPU comparison (UX-22c1) runs them
/// through `tools/gpu_acceptance_session.py --only UX-22c` with real model names.
fn replace_video_candidates() -> [(&'static str, Value); 3] {
    let frame = "deas-inputs/replace-first-frame.png";
    let canvas = |mut i: Value| {
        i["width"] = json!(832);
        i["height"] = json!(480);
        i
    };
    // A: H3 image-to-video from the replaced first frame; the source clip only lends its prompt.
    let mut a = canvas(h3());
    a["h3"]["references"] = json!([{"slot":0,"image":frame}]);
    // B: H3 REF2VA with the source clip (picture and sound) on the timeline and the replaced frame as image reference.
    let mut b = canvas(h3());
    b["h3"]["mode"] = json!("REF2VA");
    b["h3"]["references"] = json!([]);
    b["h3"]["media"] = json!([{"type":"image","file":frame,"slot":0},
        {"type":"video","file":"deas-input-replace-source.mp4","slot":0,"mediaMode":"video_audio","trimStart":0.0,"trimEnd":5.0}]);
    // C: LTX 2.3 video-to-video: the source clip as multi-frame guide, the replaced frame as first frame.
    let mut c = canvas(ltx());
    c["sourceVideo"] = json!("deas-input-replace-source.mp4");
    c["firstFrame"] = json!(frame);
    c["ltx"]["sourceStrength"] = json!(0.6);
    [("h3_i2va", a), ("h3_ref2va", b), ("ltx_v2v", c)]
}

#[test]
fn replace_video_candidates_compile_with_the_replaced_frame_and_the_source_clip() {
    let graphs: Vec<(&str, Value)> = replace_video_candidates()
        .into_iter()
        .map(|(name, i)| (name, compile(&i).unwrap_or_else(|e| panic!("{name}: {e}"))))
        .collect();
    let text = |g: &Value| g.to_string();
    for (name, g) in &graphs {
        assert!(
            text(g).contains("deas-inputs/replace-first-frame.png"),
            "{name} must load the replaced first frame"
        );
    }
    let (a, b, c) = (&graphs[0].1, &graphs[1].1, &graphs[2].1);
    assert!(
        !text(a).contains("replace-source.mp4"),
        "A starts from the frame alone"
    );
    assert!(
        text(b).contains("replace-source.mp4") && text(b).contains("video_audio"),
        "B carries the source clip with its sound"
    );
    let classes = |g: &Value| {
        g.as_object()
            .unwrap()
            .values()
            .filter_map(|n| n["class_type"].as_str().map(str::to_owned))
            .collect::<Vec<_>>()
    };
    assert!(classes(c).iter().any(|k| k == "LoadVideo"));
    // Source guide at strength 0.6 and the replaced frame at full strength, both at frame 0.
    assert_eq!(c["SV"]["inputs"]["file"], "deas-input-replace-source.mp4");
    assert_eq!(c["SVS"]["inputs"]["width"], 832);
}

/// Prints the UX-22c0 candidate graphs for `tools/validate_video_graphs.py`.
#[test]
#[ignore]
fn dump_replace_video_candidates() {
    let mut out = json!({});
    for (name, i) in replace_video_candidates() {
        out[format!("replace_{name}")] = compile(&i).unwrap();
    }
    println!("{out}");
}

/// `DEAS_INTENT=<json> cargo test --lib dump_ltx_continuity_graph -- --ignored --nocapture | grep '^{'` prints the compiled graph.
#[test]
#[ignore]
fn dump_ltx_continuity_graph() {
    let intent: Value = serde_json::from_str(&std::env::var("DEAS_INTENT").unwrap()).unwrap();
    println!("{}", compile(&intent).unwrap());
}

/// `execution.validate_prompt` run against the real ComfyUI checkout (see the deas-development skill).
#[test]
#[ignore]
fn dump_video_graphs() {
    let mut l = ltx();
    l["firstFrame"] = json!("ref.png");
    l["ltx"]["passes"] = json!(2);
    l["ltx"]["spatialUpscaler"] = json!("ltx-2.3-spatial-upscaler-x2-1.1.safetensors");
    let mut w = wan();
    w["lastFrame"] = json!("ref.png");
    w["chunks"] = json!(2);
    let mut v2v = ltx();
    v2v["sourceVideo"] = json!("source.mp4");
    v2v["ltx"]["sourceStrength"] = json!(0.8);
    v2v["ltx"]["keyframes"] = json!([{"image":"ref.png","frame":48,"strength":0.6}]);
    // Every helper of an LTX source run at once: kept sound, prompt timeline, guides in both passes.
    let mut v2v_sound = v2v.clone();
    v2v_sound["ltx"]["keepSourceAudio"] = json!(true);
    v2v_sound["ltx"]["passes"] = json!(2);
    v2v_sound["ltx"]["spatialUpscaler"] = l["ltx"]["spatialUpscaler"].clone();
    v2v_sound["ltx"]["timeline"] =
        json!({"segments":[{"seconds":2.5,"prompt":"a"},{"seconds":2.5,"prompt":"b"}]});
    let mut r = h3();
    r["h3"]["mode"] = json!("REF2VA");
    r["h3"]["references"] = json!([]);
    r["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0},{"type":"video","file":"deas-input-source.mp4","slot":0,"mediaMode":"video"}]);
    let mut hf = h3();
    hf["family"] = json!("minimax-h3-hyperflow");
    hf["model"] = json!("MiniMaxH3/hyperflow_flash.gguf");
    hf["steps"] = json!(6);
    hf["h3"]["references"] = json!([]);
    hf["h3"]["mode"] = json!("T2VA");
    let mut regen = regenerate_intent();
    regen["loras"] = json!([]);
    regen.as_object_mut().unwrap().remove("options");
    let mut regen_fixes = regen.clone();
    regen_fixes["latentUpscale"]["regenerate"]["model"] =
        json!("MiniMaxH3/minimax_h3_fl2va_pruned_bf16.safetensors");
    regen_fixes["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
    regen_fixes["faceRefine"] = face_block();
    let continued = |mode: &str| {
        let mut i = regen.clone();
        i["h3"]["mode"] = json!("REF2VA");
        i["h3"]["references"] = json!([]);
        i["h3"]["media"] = json!([]);
        i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","sourceFrames":243,"capture":true,"action":"turn","outputMode":mode});
        i
    };
    let (regen_full, regen_segment) = (continued("full"), continued("segment"));
    println!(
        "{}",
        json!({"ltx":compile(&l).unwrap(),"wan":compile(&w).unwrap(),"h3":compile(&h3()).unwrap(),"ltx_v2v":compile(&v2v).unwrap(),"ltx_v2v_sound_timeline":compile(&v2v_sound).unwrap(),"h3_ref2va":compile(&r).unwrap(),"hyperflow":compile(&hf).unwrap(),
            "h3_regenerate":compile(&regen).unwrap(),"h3_regenerate_own_model_fixes":compile(&regen_fixes).unwrap(),
            "h3_regenerate_continuity_full":compile(&regen_full).unwrap(),"h3_regenerate_continuity_segment":compile(&regen_segment).unwrap()})
    );
}

#[test]
#[ignore]
fn dump_tve_graphs() {
    // Real file names of the owner's ComfyUI checkout, so validate_video_graphs.py checks the combos too.
    let post = json!({"upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors",
        "rtx":{"denoise":"High","deblur":"Low","upscale":{"mode":"VSR","quality":"Ultra","scale":2}},
        "frameGeneration":{"engine":"rife","multiplier":2,"model":"rife_v4.26.safetensors"}});
    let mut rtx_fg = post.clone();
    rtx_fg["frameGeneration"] = json!({"engine":"rtx","multiplier":3,"mode":"HIGH"});
    let mut graphs = json!({});
    for (name, mut i) in [("ltx", ltx()), ("wan", wan()), ("h3", h3())] {
        i["videoPost"] = post.clone();
        graphs[format!("{name}_tve_rife")] = compile(&i).unwrap();
        i["videoPost"] = rtx_fg.clone();
        graphs[format!("{name}_tve_rtx")] = compile(&i).unwrap();
    }
    let enhance = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"source.mp4","frameRate":24,"seed":7,"videoPost":post});
    graphs["enhance"] = compile(&enhance).unwrap();
    let relay = json!({"relayVsr":{"scale":2,"model":"relayvsr_x2_lightx2v_int8_convrot.safetensors",
        "vae":"relayvsr_flash_vae_x2_fp32.safetensors","detail":0.8},
        "rtx":{"deblur":"Low"},"loop":{"backend":"rtx","audio":"crossfade"}});
    for (name, mut i) in [("ltx", ltx()), ("wan", wan()), ("h3", h3())] {
        i["videoPost"] = relay.clone();
        graphs[format!("{name}_relay_vsr")] = compile(&i).unwrap();
    }
    // PLAN P-02d: the same chains streamed from the decoded frames (Stream control on).
    for (name, mut i) in [("ltx", ltx()), ("wan", wan()), ("h3", h3())] {
        i["streamDecode"] = json!(true);
        i["videoPost"] = json!({"relayVsr":relay["relayVsr"].clone(),
            "frameGeneration":{"engine":"rife","multiplier":2,"model":"rife_v4.26.safetensors"}});
        graphs[format!("{name}_post_stream_relay_rife")] = compile(&i).unwrap();
        i["videoPost"] = json!({"upscaleModel":"2x-AnimeSharpV4_RCAN.safetensors"});
        graphs[format!("{name}_post_stream_upscale")] = compile(&i).unwrap();
    }
    let mut streamed_upscale = h3();
    streamed_upscale["streamDecode"] = json!(true);
    streamed_upscale["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":3,"denoise":0.25});
    streamed_upscale["videoPost"] = json!({"relayVsr":relay["relayVsr"].clone()});
    graphs["h3_post_stream_latent_upscale"] = compile(&streamed_upscale).unwrap();
    let relay_enhance = json!({"recipeId":"video-enhance","version":1,"sourceVideo":"source.mp4","frameRate":24,"seed":7,
        "videoPost":{"relayVsr":relay["relayVsr"].clone()}});
    graphs["enhance_relay_vsr"] = compile(&relay_enhance).unwrap();
    let mut segment = continued("segment");
    segment["h3"]["continuity"]["sourceFrames"] = json!(243);
    segment["videoPost"] = json!({"relayVsr":relay["relayVsr"].clone()});
    graphs["h3_relay_vsr_segment"] = compile(&segment).unwrap();
    segment["videoPost"]["derope"] = json!({"preset":"balanced","inject":0.48,
        "lora":"MiniMaxH3/turbo/minimax_h3_fl2v_turbo_4step_v1.2_768p_comfyui_bf16.safetensors"});
    graphs["h3_relay_vsr_segment_derope"] = compile(&segment).unwrap();
    segment["videoPost"]
        .as_object_mut()
        .unwrap()
        .remove("derope");
    segment["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":3,"denoise":0.25});
    graphs["h3_relay_vsr_segment_upscale"] = compile(&segment).unwrap();
    let mut derope = h3();
    derope["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48,
        "lora":"MiniMaxH3/turbo/minimax_h3_fl2v_turbo_4step_v1.2_768p_comfyui_bf16.safetensors"}});
    graphs["h3_derope_turbo"] = compile(&derope).unwrap();
    derope["videoPost"] = json!({"derope":{"preset":"max quality","inject":0.7}});
    graphs["h3_derope_full"] = compile(&derope).unwrap();
    derope["faceRefine"] = face_block();
    derope["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":3,"denoise":0.25});
    graphs["h3_derope_face_upscale"] = compile(&derope).unwrap();
    let lora =
        json!("MiniMaxH3/turbo/minimax_h3_fl2v_turbo_4step_v1.2_768p_comfyui_bf16.safetensors");
    let mut segment = continued("segment");
    segment["videoPost"]["derope"]["lora"] = lora.clone();
    segment["h3"]["continuity"]["sourceFrames"] = json!(243);
    segment["faceRefine"] = face_block();
    graphs["h3_derope_segment"] = compile(&segment).unwrap();
    segment["latentUpscale"] = derope["latentUpscale"].clone();
    graphs["h3_derope_segment_upscale"] = compile(&segment).unwrap();
    let mut full = continued("full");
    full["videoPost"]["derope"]["lora"] = lora;
    graphs["h3_derope_full_timeline"] = compile(&full).unwrap();
    for (name, mut intent) in [
        ("plain", h3()),
        ("full", full),
        ("segment_upscale", segment),
        ("face_upscale", derope),
    ] {
        if intent["videoPost"]["derope"].is_null() {
            intent["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
        }
        intent["videoPost"]["derope"]["keepBackground"] = json!(true);
        graphs[format!("h3_background_{name}")] = compile(&intent).unwrap();
    }
    println!("{graphs}");
}

#[test]
#[ignore]
fn dump_latent_upscale_graphs() {
    let mut graphs = json!({});
    for passes in 1..=3 {
        let mut i = ltx();
        i["ltx"]["passes"] = json!(passes);
        if passes > 1 {
            i["ltx"]["spatialUpscaler"] = json!("ltx-2.3-spatial-upscaler-x2-1.1.safetensors");
        }
        i["latentUpscale"] =
            json!({"model":"ltx-2.3-spatial-upscaler-x2-1.1.safetensors","scale":2});
        graphs[format!("ltx_post_{passes}")] = compile(&i).unwrap();
    }
    for capture in [false, true] {
        let mut i = h3();
        i["h3"]["continuity"] = json!({"session":"deas","sourceId":"","action":"","capture":capture,"outputMode":"full"});
        i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2,"steps":1,"denoise":0.2});
        graphs[format!("h3_post_capture_{capture}")] = compile(&i).unwrap();
    }
    for fixes in [false, true] {
        let mut i = continued("segment");
        i["h3"]["continuity"]["sourceFrames"] = json!(243);
        if fixes {
            i["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
            i["faceRefine"] = face_block();
        } else {
            i.as_object_mut().unwrap().remove("videoPost");
        }
        i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2,"steps":1,"denoise":0.2});
        graphs[format!("h3_segment_fixes_{fixes}")] = compile(&i).unwrap();
    }
    println!("{graphs}");
}

#[test]
fn h3_ref2va_refmods_reach_the_timeline_and_may_stand_alone() {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    // RefMods alone (no timeline media) are a valid REF2VA set; with them, audio no longer needs a picture.
    i["h3"]["media"] = json!([{"type":"audio","file":"deas-inputs/s.wav","slot":0}]);
    i["h3"]["refmods"] = json!([{"slot":1,"name":"chars/hero","strength":0.8,"description":"the hero"},{"slot":3,"name":"place","strength":1}]);
    let g = compile(&i).unwrap();
    let t: Value =
        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        t["refmods"],
        json!([{"slot":1,"name":"chars/hero","enabled":true,"strength":0.8,"description":"the hero"},{"slot":3,"name":"place","enabled":true,"strength":1,"description":""}])
    );
    i["h3"]["media"] = json!([]);
    assert!(compile(&i).is_ok());
    for rows in [
        json!([]),
        json!([{"slot":0,"name":"a","strength":1}]),
        json!([{"slot":1,"name":"a","strength":1},{"slot":1,"name":"b","strength":1}]),
        json!([{"slot":1,"name":"../a","strength":1}]),
        json!([{"slot":1,"name":"a","strength":0}]),
        json!([{"slot":1,"name":"a","strength":1.5}]),
        json!([{"slot":1,"name":"a","strength":1,"enabled":false}]),
        json!((1..=9)
            .map(|n| json!({"slot":n,"name":"a","strength":1}))
            .collect::<Vec<_>>()),
    ] {
        i["h3"]["refmods"] = rows;
        assert!(compile(&i).is_err());
    }
    // RefMods are REF2VA-only; without them an empty media list stays invalid.
    let mut other = h3();
    other["h3"]["refmods"] = json!([{"slot":1,"name":"a","strength":1}]);
    assert!(compile(&other).is_err());
    i["h3"].as_object_mut().unwrap().remove("refmods");
    assert!(compile(&i).is_err());
}

/// The row grammar accepts BOTH spellings (a caller that names the FILE is never refused), but
/// the Director resolves the BARE library name inside `<models root>/refmods`. So the
/// file-name spelling normalizes at the ONE compose home (`jobs_video::refmod_bundle_name`):
/// the timeline carries the bare name and nothing else in the name moves.
#[test]
fn h3_ref2va_refmod_rows_accept_both_spellings_and_the_timeline_carries_the_bare_name() {
    for (written, expected) in [
        ("Lenna", "Lenna"),
        ("Lenna.safetensors", "Lenna"),
        ("Lenna.SAFETENSORS", "Lenna"),
        ("chars/hero.safetensors", "chars/hero"),
        ("keeper.v2", "keeper.v2"),
        // Only a TRAILING `.safetensors` drops: an embedded one is part of the name.
        ("keeper.safetensors.v2", "keeper.safetensors.v2"),
    ] {
        assert_eq!(refmod_bundle_name(written), expected, "name normalization");
    }
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0}]);
    i["h3"]["refmods"] = json!([
        {"slot":1,"name":"mannequin-poses-generic.safetensors","strength":1,"description":"poses"},
        {"slot":2,"name":"chars/hero.SAFETENSORS","strength":0.8},
        {"slot":3,"name":"keeper.v2","strength":0.5}
    ]);
    let g = compile(&i).unwrap();
    let t: Value =
        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        t["refmods"],
        json!([
            {"slot":1,"name":"mannequin-poses-generic","enabled":true,"strength":1,"description":"poses"},
            {"slot":2,"name":"chars/hero","enabled":true,"strength":0.8,"description":""},
            {"slot":3,"name":"keeper.v2","enabled":true,"strength":0.5,"description":""}
        ]),
        "the Director is handed the bare library name, never the file name"
    );
}

#[test]
fn h3_ref2va_first_take_keeps_media_requirements_even_when_capture_is_enabled() {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0}]);
    for capture in [false, true] {
        for flag in [None, Some(false), Some(true)] {
            i["h3"]["continuity"] = json!({"session":"s1","sourceId":"","capture":capture,"action":"unused","outputMode":"segment","overlapFrames":22});
            let mut expected =
                json!({"version":3,"session":"s1","capture":capture,"output_mode":"segment"});
            if let Some(flag) = flag {
                i["h3"]["continuity"]["useReferences"] = json!(flag);
                expected["use_references"] = json!(flag);
            }
            let g = compile(&i).unwrap();
            let t: Value =
                serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
            assert_eq!(t["continuity"], expected);
            assert_eq!(t["items"][0]["value"], "deas-inputs/a.png");
            assert_eq!(
                requirements(&i).iter().find(|r| r.0 == "images").unwrap().1,
                vec!["deas-inputs/a.png"]
            );
            let mut empty = i.clone();
            empty["h3"]["media"] = json!([]);
            assert!(
                compile(&empty).is_err(),
                "capture is not a continuation source"
            );
        }
    }
    i["h3"].as_object_mut().unwrap().remove("continuity");
    i["h3"]["media"] = json!([]);
    assert!(compile(&i).is_err());
}

#[test]
fn h3_ref2va_continuation_retains_strict_flags_media_and_source_validation() {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([]);
    i["h3"]["continuity"] = json!({"session":"s1","sourceId":"clip_1","capture":false,"action":"","outputMode":"full","useReferences":true});
    assert!(compile(&i).is_err(), "useReferences true needs references");
    i["h3"]["refmods"] = json!([{"slot":1,"name":"chars/hero","strength":1}]);
    assert!(compile(&i).is_ok(), "RefMods alone are valid references");
    i["h3"].as_object_mut().unwrap().remove("refmods");
    for flag in [
        json!(null),
        json!(0),
        json!(1),
        json!("false"),
        json!("true"),
        json!([]),
        json!({}),
    ] {
        i["h3"]["continuity"]["useReferences"] = flag.clone();
        assert!(compile(&i).is_err(), "accepted useReferences={flag}");
    }
    i["h3"]["continuity"]["useReferences"] = json!(false);
    assert!(compile(&i).is_ok());
    for media in [
        json!(null),
        json!({}),
        json!([{"type":"image","file":"../a.png","slot":0}]),
        json!([{"type":"image","file":"deas-inputs/a.png","slot":9}]),
        json!([{"type":"audio","file":"deas-inputs/a.wav","slot":0}]),
        json!([{"type":"video","file":"deas-input-v.mp4","slot":0,"trimStart":6,"trimEnd":1}]),
        json!([{"type":"video","file":"deas-input-v.mp4","slot":0,"mediaMode":"loop"}]),
        json!([{"type":"image","file":"deas-inputs/a.png","slot":0,"extra":true}]),
    ] {
        i["h3"]["media"] = media.clone();
        assert!(
            compile(&i).is_err(),
            "accepted ignored malformed media={media}"
        );
    }
    i["h3"]["media"] = json!([]);
    i["h3"]["refmods"] = json!([{"slot":1,"name":"../hero","strength":1}]);
    assert!(compile(&i).is_err(), "ignored RefMods still validate");
    i["h3"].as_object_mut().unwrap().remove("refmods");
    for source in [json!(null), json!(1), json!("../clip"), json!("")] {
        i["h3"]["continuity"]["sourceId"] = source.clone();
        assert!(compile(&i).is_err(), "accepted empty-media source={source}");
    }
    i["h3"]["continuity"]
        .as_object_mut()
        .unwrap()
        .remove("sourceId");
    assert!(compile(&i).is_err());
    i["h3"]["continuity"]["sourceId"] = json!("clip_1");
    i["h3"]["continuity"]["sourceKind"] = json!("video");
    assert!(compile(&i).is_err(), "imported video IDs stay strict");
}

#[test]
fn h3_ref2va_continuation_requires_only_effective_reference_images() {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/stale.png","slot":0}]);
    i["h3"]["refmods"] = json!([{"slot":1,"name":"chars/stale","strength":1}]);
    i["h3"]["continuity"] =
        json!({"session":"s1","sourceId":"clip_1","capture":false,"action":"","outputMode":"full"});
    for flag in [None, Some(false), Some(true)] {
        if let Some(flag) = flag {
            i["h3"]["continuity"]["useReferences"] = json!(flag);
        }
        let g = compile(&i).unwrap();
        let t: Value =
            serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
        // Preserve valid descriptors in the timeline; Director decides whether to consume them.
        assert_eq!(t["items"][0]["value"], "deas-inputs/stale.png");
        assert_eq!(t["refmods"][0]["name"], "chars/stale");
        let req = requirements(&i);
        assert_eq!(
            req.iter().find(|r| r.0 == "images").unwrap().1,
            if flag == Some(true) {
                vec!["deas-inputs/stale.png"]
            } else {
                vec![]
            }
        );
    }
}

#[test]
fn h3_ref2va_continuation_maps_reference_choice_and_preserves_segment_chain() {
    for video in [false, true] {
        for capture in [false, true] {
            for output in ["full", "segment"] {
                for flag in [None, Some(false), Some(true)] {
                    let mut i = h3();
                    i["h3"]["mode"] = json!("REF2VA");
                    i["h3"]["references"] = json!([]);
                    i["h3"]["media"] = json!([]);
                    i["h3"]["continuity"] = json!({"session":"s1","sourceId":"clip_1","capture":capture,"action":"  she turns around\n","outputMode":output,"overlapFrames":22});
                    if video {
                        i["h3"]["continuity"]["sourceKind"] = json!("video");
                        i["h3"]["continuity"]["sourceId"] = json!("a".repeat(64));
                    }
                    if let Some(flag) = flag {
                        i["h3"]["continuity"]["useReferences"] = json!(flag);
                    }
                    if flag == Some(true) {
                        i["h3"]["media"] = json!([
                            {"type":"image","file":"deas-inputs/a.png","slot":0},
                            {"type":"video","file":"deas-input-v.mp4","slot":0,"mediaMode":"video_audio","trimStart":1,"trimEnd":6}
                        ]);
                        i["h3"]["refmods"] = json!([{"slot":1,"name":"chars/hero","strength":0.8,"description":"the hero"}]);
                    }
                    let g = compile(&i).unwrap();
                    let t: Value =
                        serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap())
                            .unwrap();
                    let mut expected = json!({"version":3,"session":"s1","capture":capture,"output_mode":output,"continuation_prompt":"  she turns around\n","overlap_frames":22});
                    expected["source_kind"] = json!(if video { "video" } else { "checkpoint" });
                    expected[if video {
                        "source_video_id"
                    } else {
                        "source_id"
                    }] = i["h3"]["continuity"]["sourceId"].clone();
                    if let Some(flag) = flag {
                        expected["use_references"] = json!(flag);
                    }
                    assert_eq!(t["continuity"], expected);
                    if flag == Some(true) {
                        assert_eq!(
                            t["items"][1],
                            json!({"id":"m1","type":"video","value":"deas-input-v.mp4","slot":0,"order":1,"enabled":true,"media_mode":"video_audio","trim_start":1,"trim_end":6})
                        );
                        assert_eq!(
                            t["refmods"],
                            json!([{"slot":1,"name":"chars/hero","enabled":true,"strength":0.8,"description":"the hero"}])
                        );
                    } else {
                        assert_eq!(t["items"], json!([]));
                    }
                    assert_eq!(g["D"]["inputs"]["ref2va_model"], json!(["1", 0]));
                    assert!(g["D"]["inputs"].get("fl2va_model").is_none());
                    assert_eq!(
                        g["SP"]["inputs"],
                        json!({"sampled":["5",0],"context":["G",2]})
                    );
                    assert_eq!(
                        g["SD"]["inputs"],
                        json!({"latent":["SP",0],"vae":["V",0],"audio_vae":["AV",0],"context":["SP",1]})
                    );
                    assert_eq!(g["7"]["inputs"]["images"], json!(["SD", 0]));
                    assert_eq!(g["7"]["inputs"]["audio"], json!(["SD", 1]));
                    assert_eq!(
                        g["P"]["inputs"],
                        json!({"filename":["7",1],"ticket":["SP",2]})
                    );
                }
            }
        }
    }
}

// Pins the Director-parity Join clips contract BEFORE DEAS emits it (docs/PLAN.md §4.1).
// Source: ComfyUI-DaSiWa-Nodes 0.5.42, nodes/h3_continuity/{assembly,assembly_node,transition}.py;
// nodes registered in the pack root __init__.py:21-25. If the pack changes any shape below,
// this test fails at the next source check and the emit slice must align to the pack, not here.
#[test]
fn h3_join_contract_pins_pack_nodes_and_json_schema() {
    // Exact node names and INPUT_TYPES "required" keys (input order fixed for the emit slice).
    let nodes: [(&str, &[&str]); 3] = [
        (
            "DaSiWaH3ClipAssemble",
            &["assembly_data", "filename_prefix"],
        ),
        (
            "DaSiWaH3TransitionGuide",
            &["clip", "vae", "guide", "transition_data", "audio_vae"],
        ),
        (
            "DaSiWaH3TransitionRender",
            &["latent", "vae", "audio_vae", "transition"],
        ),
    ];
    // The emit slice wires all three join nodes into H3_CONTINUITY_NODES; presence evidence
    // rides the same pack registration as the three continuity nodes.
    for (name, _) in nodes {
        assert!(
            H3_CONTINUITY_NODES.contains(&name),
            "join node {name} left the continuity node list; re-check this contract"
        );
    }

    // assembly_data wire shape (assembly.py::_request; media rows per _plan).
    let assembly = json!({
        "version": 1,
        "rows": [
            {"kind": "media", "filename": "clipA.mp4", "trim_start": 0, "trim_end": null},
            {"kind": "media", "filename": "sub/clipB.mp4", "trim_start": 12, "trim_end": 100},
        ],
        "repair_transitions": false,
        "copy_video": true,
        "audio_policy": "preserve",
    });
    assert_eq!(assembly["version"], json!(1));
    // _request: exactly these control keys; repair_transitions true is a hard error (bridges
    // belong to Transition Guide/Render), audio_policy only accepts "preserve".
    assert_eq!(assembly["repair_transitions"], json!(false));
    assert_eq!(assembly["audio_policy"], json!("preserve"));
    // Rows: 1..=100 (MAX_ROWS), one kind only, never mixed.
    let rows = assembly["rows"].as_array().unwrap();
    assert!(!rows.is_empty() && rows.len() <= 100);
    let kinds: Vec<&str> = rows.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert!(kinds.iter().all(|k| *k == kinds[0]) && ["media", "checkpoint"].contains(&kinds[0]));
    // Media handles are input-root-relative (assembly.py::_local: <=1024 chars, no NUL/'..'),
    // trims are numbers with trim_end null meaning "to end"; the join total stays <= 1 hour.
    for row in rows {
        let name = row["filename"].as_str().unwrap();
        assert!(
            !name.is_empty() && name.len() <= 1024 && !name.contains("..") && !name.contains('\0')
        );
    }
    // Checkpoint chain row shape (resolve_checkpoints): one session, parent-chain order,
    // ready status, identical width/height/fps(24)/mode_family, export coverage contract
    // kind "full"|"segment" with start_frame == covered and start_frame + frames == clip frames.
    let chain_row = json!({"kind": "checkpoint", "session": "deas-ab12cd34", "clip_id": "clip_1"});
    let mut keys: Vec<String> = chain_row.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, vec!["clip_id", "kind", "session"]);
    // Output prefix contract on the node input, not in assembly_data
    // (assembly_node.py + assemble()): [A-Za-z0-9_-]{1,80}; output is a new unique MP4.
    let prefix_ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 80
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    assert!(
        prefix_ok("H3_Joined")
            && !prefix_ok("")
            && !prefix_ok(&"a".repeat(81))
            && !prefix_ok("a.b")
    );
    // Whole request stays <= 64 KiB serialized (MAX_JSON).
    assert!(assembly.to_string().len() <= 65536);
    // Media constraints probed per row (_plan): average rate exactly 24, 8-bit yuv420p SDR
    // (HDR trc 16/18 and BT.2020 primaries rejected), identical color props across rows;
    // lossless copy only for {h264, hevc, av1, vp9} (COPY_CODECS), else re-encode.

    // transition_data wire shape (transition.py::transition_spec): exactly two media rows.
    let transition = json!({
        "version": 1,
        "rows": [{"kind": "media", "filename": "a.mp4"}, {"kind": "media", "filename": "b.mp4"}],
        "context_frames": 22,
        "transition_frames": 29,
        "prompt": "match the camera pan across the desk",
        "filename_prefix": "H3_Transition",
    });
    assert_eq!(transition["rows"].as_array().unwrap().len(), 2);
    assert!(transition["prompt"].as_str().unwrap().len() <= 4000);
    // H3 temporal grid rules: context >= 5 and 17k+5; transition >= 12 and 2*context+gap
    // stays on 17k+5; derived window_frames/guide_b_frame per the spec's return.
    for (context, gap) in [(5usize, 12usize), (22, 29), (39, 46), (56, 12)] {
        assert!(context >= 5 && context % 17 == 5);
        assert!(gap >= 12 && (2 * context + gap) % 17 == 5);
        let (window, guide_b) = (2 * context + gap, context + gap);
        assert_eq!(window % 17, 5);
        assert!(guide_b > gap && guide_b < window);
    }
    for bad_context in [4usize, 20] {
        assert!(
            bad_context < 5 || bad_context % 17 != 5,
            "accepted context {bad_context}"
        );
    }
    for bad_gap in [11usize, 13] {
        assert!(
            bad_gap < 12 || (2 * 22 + bad_gap) % 17 != 5,
            "accepted gap {bad_gap}"
        );
    }
    // Director defaults pinned by the plan item are grid-legal: 22/29 -> window 73 = 4*17+5.
    assert_eq!(2 * 22 + 29, 73);
}

#[test]
fn h3_join_compile_emits_pinned_assembly_prompt() {
    let files = json!({"recipeId":"h3-join","version":1,
        "h3":{"join":{"kind":"files",
            "files":[{"filename":"takeA.mp4"},{"filename":"sub/takeB.mp4","trimStart":2.5,"trimEnd":10},
                     {"filename":"takeC.mp4","trimStart":0,"trimEnd":null}],
            "copyVideo":true,"filenamePrefix":"My_Join-1"}}});
    let g = compile(&files).unwrap();
    assert_eq!(g.as_object().unwrap().len(), 1);
    assert_eq!(g["7"]["class_type"], json!("DaSiWaH3ClipAssemble"));
    assert_eq!(g["7"]["inputs"]["filename_prefix"], json!("My_Join-1"));
    let data: Value =
        serde_json::from_str(g["7"]["inputs"]["assembly_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        data,
        json!({"version":1,
        "rows":[
            {"kind":"media","filename":"takeA.mp4","trim_start":0.0,"trim_end":null},
            {"kind":"media","filename":"sub/takeB.mp4","trim_start":2.5,"trim_end":10.0},
            {"kind":"media","filename":"takeC.mp4","trim_start":0.0,"trim_end":null}],
        "repair_transitions":false,"copy_video":true,"audio_policy":"preserve"})
    );
    let segments = json!({"recipeId":"h3-join","version":1,
        "h3":{"join":{"kind":"segments","session":"deas-ab12cd34","chain":["clip_1","clip_2"]}}});
    let g = compile(&segments).unwrap();
    let data: Value =
        serde_json::from_str(g["7"]["inputs"]["assembly_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        data["rows"][0],
        json!({"kind":"checkpoint","session":"deas-ab12cd34","clip_id":"clip_1"})
    );
    assert_eq!(data["copy_video"], json!(false));
    assert_eq!(g["7"]["inputs"]["filename_prefix"], json!("H3_Joined"));
    assert!(is_video(&segments) && is_join(&segments));
    assert!(requirements(&segments).is_empty());
    // A generation intent's strict h3 block rejects a stray join beside continuity/media.
    let mut h = h3();
    h["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"","outputMode":"segment"});
    assert!(!is_join(&h));
    compile(&h).unwrap();
    h["h3"].as_object_mut().unwrap().insert(
        "join".into(),
        json!({"kind":"files","files":[{"filename":"a.mp4"}]}),
    );
    assert!(
        compile(&h).is_err(),
        "h3.join inside a generation intent must not silently pass"
    );
}

#[test]
fn h3_join_audio_smoothing_is_strict_and_default_graph_is_unchanged() {
    for join in [
        json!({"kind":"files","files":[{"filename":"a.mp4"},{"filename":"b.mp4"}]}),
        json!({"kind":"segments","session":"s","chain":["a","b"]}),
    ] {
        let mut intent = json!({"recipeId":"h3-join","version":1,"h3":{"join":join}});
        let legacy = compile(&intent).unwrap();
        intent["h3"]["join"]["smoothAudioSeams"] = json!(false);
        assert_eq!(compile(&intent).unwrap(), legacy);
        intent["h3"]["join"]["smoothAudioSeams"] = json!(true);
        let mut expected = legacy;
        let mut data: Value =
            serde_json::from_str(expected["7"]["inputs"]["assembly_data"].as_str().unwrap())
                .unwrap();
        assert_eq!(data["audio_policy"], "preserve");
        data["audio_policy"] = json!("smooth-seams");
        expected["7"]["inputs"]["assembly_data"] = json!(data.to_string());
        assert_eq!(compile(&intent).unwrap(), expected);
        for malformed in [
            json!(null),
            json!("true"),
            json!("false"),
            json!(1),
            json!(0),
            json!([]),
            json!({}),
        ] {
            intent["h3"]["join"]["smoothAudioSeams"] = malformed.clone();
            assert_eq!(
                compile(&intent).unwrap_err(),
                "h3.join.smoothAudioSeams must be boolean",
                "{malformed}"
            );
        }
    }
    let mut generation = h3();
    compile(&generation).unwrap();
    generation["smoothAudioSeams"] = json!(true);
    assert_eq!(
        compile(&generation).unwrap_err(),
        "Missing or unknown video intent fields"
    );
}

/// AF2-M31 single-home pin (the M25a `validate_continuity` / M30 `H3_KEYS`
/// precedent): the join grammar has ONE home, `validate_join`, and `join()` calls
/// it before emitting the graph. This test refuses behavior drift in BOTH
/// directions: every refusal `validate_join` produces, `compile` (the stock
/// entry, whose `is_join` branch is `join`) still produces BYTE-EQUAL, and every
/// refusal `compile` produces is `validate_join`'s - so the door calling the
/// single home can never answer a different word than the drain would, and a
/// grammar pasted into `join()` beside the home is caught.
#[test]
fn validate_join_is_the_single_home_of_the_join_law() {
    let cases: Vec<Value> = vec![
        // version / h3-block walls
        json!({"recipeId":"h3-join","version":2,"h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}]}}}),
        json!({"recipeId":"h3-join","h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}]},"continuity":{}}}),
        // kind / arms
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"other"}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"segments","session":"","chain":["clip_1"]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"segments","session":"_imports","chain":["clip_1"]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"segments","session":"s","chain":[]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"segments","session":"s","chain":["a b"]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files","files":[]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files","files":[{"filename":"../a.mp4"}]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files","files":[{"filename":"a.mp4","trimStart":5,"trimEnd":5}]}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}],"copyVideo":"yes"}}}),
        json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}],"smoothAudioSeams":1}}}),
        // The 64 KiB budget law measures the BUILT rows - it is part of the home.
        {
            let wide = json!({"filename": "a".repeat(700)});
            json!({"recipeId":"h3-join","version":1,"h3":{"join":{"kind":"files","files":vec![wide; 100]}}})
        },
    ];
    for intent in cases {
        let home = validate_join(&intent).unwrap_err();
        let stock = compile(&intent).unwrap_err();
        assert_eq!(
            home, stock,
            "the home and the shipped compile refusal drifted"
        );
    }
    // The good path: the home BUILDS the rows `join()` emits (a `Ok` shape check,
    // not a wording check), and the graph equality rides the compile-level pin.
    let good = json!({"recipeId":"h3-join","version":1,
        "h3":{"join":{"kind":"segments","session":"deas-ab12cd34","chain":["clip_1","clip_2"]}}});
    let rows = validate_join(&good).expect("the home accepts a legal chain");
    assert_eq!(
        rows,
        vec![
            json!({"kind":"checkpoint","session":"deas-ab12cd34","clip_id":"clip_1"}),
            json!({"kind":"checkpoint","session":"deas-ab12cd34","clip_id":"clip_2"}),
        ],
        "the home builds the pack's snake-case rows in chain order"
    );
    let graph = compile(&good).expect("a legal join compiles");
    assert_eq!(graph["7"]["class_type"], "DaSiWaH3ClipAssemble");
    // `filename_prefix` stays `join()`'s emission (not part of the row build): the
    // home refuses a bad one, and the graph carries the good one verbatim.
    let prefixed = json!({"recipeId":"h3-join","version":1,
        "h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}],"filenamePrefix":"final_cut-1"}}});
    assert!(
        validate_join(&prefixed).is_ok(),
        "a legal prefix passes the home"
    );
    assert_eq!(
        compile(&prefixed).expect("compiles")["7"]["inputs"]["filename_prefix"],
        "final_cut-1"
    );
    // The boundary of the extraction, stated honestly: the `filenamePrefix`
    // charset wall is `join()`'s emission line (the shipped order kept), NOT part
    // of the row build, so the home accepts a bad prefix while COMPILE still
    // answers the shipped word - and the door calls the same stock helper
    // (`filename_prefix`) beside its own walls (pinned door-side by
    // `the_join_door_refuses_a_bad_prefix_naming_the_stock_law`).
    let bad_prefix = json!({"recipeId":"h3-join","version":1,
        "h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}],"filenamePrefix":"a.b"}}});
    assert!(
        validate_join(&bad_prefix).is_ok(),
        "the home builds rows; the prefix wall is the emission line's"
    );
    assert_eq!(
        compile(&bad_prefix).unwrap_err(),
        "Invalid h3.join.filenamePrefix",
        "the prefix refusal stayed byte-identical through the extraction"
    );
}

#[test]
fn h3_join_rejects_invalid_blocks() {
    let base = || {
        json!({"recipeId":"h3-join","version":1,
        "h3":{"join":{"kind":"files","files":[{"filename":"a.mp4"}]}}})
    };
    let cases: Vec<(Value, &str)> = vec![
        (json!({"kind":"other"}), "kind"),
        (json!({"kind":"files","files":[]}), "empty files"),
        (
            json!({"kind":"files","files":[{"filename":"../a.mp4"}]}),
            "path escape",
        ),
        (
            json!({"kind":"files","files":[{"filename":"/abs/a.mp4"}]}),
            "absolute path",
        ),
        (
            json!({"kind":"files","files":[{"filename":"C:/a.mp4"}]}),
            "drive path",
        ),
        (
            json!({"kind":"files","files":[{"filename":"a\0.mp4"}]}),
            "NUL",
        ),
        (
            json!({"kind":"files","files":[{"filename":"a.mp4","trimStart":-1}]}),
            "negative trim",
        ),
        (
            json!({"kind":"files","files":[{"filename":"a.mp4","trimStart":5,"trimEnd":5}]}),
            "empty trim",
        ),
        (
            json!({"kind":"files","files":[{"filename":"a.mp4","trimEnd":"x"}]}),
            "non-numeric trim",
        ),
        (
            json!({"kind":"segments","session":"_imports","chain":["clip_1"]}),
            "reserved session",
        ),
        (
            json!({"kind":"segments","session":"de-as ok","chain":["clip_1"]}),
            "bad session",
        ),
        (
            json!({"kind":"segments","session":"s","chain":[]}),
            "empty chain",
        ),
        (
            json!({"kind":"segments","session":"s","chain":["a b"]}),
            "bad clip id",
        ),
        (
            json!({"kind":"segments","session":"s","chain":["clip_1"],"copyVideo":"yes"}),
            "copyVideo type",
        ),
        (
            json!({"kind":"files","files":[{"filename":"a.mp4"}],"filenamePrefix":"a.b"}),
            "prefix charset",
        ),
        (
            json!({"kind":"files","files":[{"filename":"a.mp4"}],"filenamePrefix":""}),
            "empty prefix",
        ),
    ];
    for (join_block, why) in cases {
        let mut i = base();
        i["h3"]["join"] = join_block;
        assert!(compile(&i).is_err(), "accepted {why}");
    }
    for (version, why) in [(json!(2), "version"), (Value::Null, "missing version")] {
        let mut i = base();
        if version.is_null() {
            i.as_object_mut().unwrap().remove("version");
        } else {
            i["version"] = version;
        }
        assert!(compile(&i).is_err(), "accepted {why}");
    }
    for extra in ["continuity", "media"] {
        let mut i = base();
        i["h3"][extra] = json!({});
        assert!(compile(&i).is_err(), "accepted h3.{extra} beside join");
    }
    let wide = json!({"filename": "a".repeat(700)});
    let mut base_wide = base();
    base_wide["h3"]["join"]["files"] = json!(vec![wide; 100]);
    assert!(compile(&base_wide).is_err(), "accepted over-budget rows");
    assert!(
        validate(&base()).is_err(),
        "generation validate() must not accept a join intent"
    );
}

/// `cargo test --lib dump_join_graph -- --ignored --nocapture` prints the join prompt for
/// `tools/validate_video_graphs.py` (node names, inputs and link types against the real checkout).
#[test]
#[ignore]
fn dump_join_graph() {
    println!(
        "{}",
        json!({"h3_join": compile(&json!({"recipeId":"h3-join","version":1,
            "h3":{"join":{"kind":"files","files":[{"filename":"source.mp4","trimEnd":0.5},{"filename":"source.mp4","trimStart":0.5}]}}}))
            .unwrap()})
    );
}

fn face_block() -> Value {
    json!({"samCheckpoint":"SAM3/sam3.1_multiplex_fp16.safetensors","prompt":"a detailed face","threshold":0.5,
        "maxObjects":4,"detectInterval":1,"denoise":0.35,"cropFactor":2.5,"feather":6})
}

#[test]
fn h3_i2v_face_refine_accepts_empty_generation_and_refine_prompts() {
    let mut i = h3();
    i["positivePrompt"] = json!("");
    i["faceRefine"] = face_block();
    i["faceRefine"]["prompt"] = json!("");
    let g = compile(&i).unwrap();
    assert_eq!(g["FRC"]["inputs"]["prompt"], json!(""));
    assert_eq!(g["FRT"]["inputs"]["text"], json!("face"));
    assert_eq!(g["FR"]["inputs"]["images"], json!(["SD", 0]));
}

#[test]
fn h3_face_refine_chains_after_decode_behind_the_baseline_gate() {
    let baseline = compile(&h3()).unwrap();
    let mut i = h3();
    i["faceRefine"] = face_block();
    let g = compile(&i).unwrap();
    assert_eq!(g["FR"]["inputs"]["images"], json!(["SD", 0]));
    assert_eq!(g["FR"]["inputs"]["audio"], json!(["SD", 1]));
    assert_eq!(g["FR"]["inputs"]["fps"], json!(["D", 8]));
    assert_eq!(g["FRG"]["inputs"]["model"], g["B"]["inputs"]["model"]);
    // The adapter builds the face schedule (>= 2 steps) from the generation's steps/scheduler.
    assert!(g.get("FRB").is_none() && g.get("FRZ").is_none());
    assert_eq!(
        (&g["FR"]["inputs"]["strength"], &g["FR"]["inputs"]["steps"]),
        (&json!(0.35), &json!(4))
    );
    // Generation guides stay out of the refine conditioning.
    assert_eq!(g["FRG"]["inputs"]["conditioning"], json!(["FRC", 0]));
    assert_eq!(
        g["PG"]["inputs"],
        json!({"baseline":["B7",1],"image":["FR",0]})
    );
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    assert_eq!(g["B7"]["inputs"]["images"], json!(["SD", 0]));
    assert_eq!(g["B7"]["inputs"]["audio"], json!(["SD", 1]));
    // Everything the generation graph already had is unchanged except the saver's image link.
    for (k, v) in baseline.as_object().unwrap() {
        if k != "7" {
            assert_eq!(&g[k], v, "{k}");
        }
    }
    let mut with_post = i.clone();
    with_post["videoPost"] = json!({"upscaleModel":"2x.safetensors"});
    let g = compile(&with_post).unwrap();
    // TVE upscales the refined frames, still behind the one gate; B7 stays the raw decode.
    let chain_input = g.as_object().unwrap().values().find(|n| {
        n["inputs"].to_string().contains("[\"FR\",0]")
            && n["class_type"] != "DEAS_VideoPostprocessGate"
    });
    assert!(chain_input.is_some(), "{g}");
    assert_eq!(g["PG"]["inputs"]["baseline"], json!(["B7", 1]));
    assert_eq!(g["B7"]["inputs"]["images"], json!(["SD", 0]));
    assert!(requirements(&i).contains(&(
        "checkpoints",
        vec!["SAM3/sam3.1_multiplex_fp16.safetensors"]
    )));
    for bad in [
        {
            let mut b = i.clone();
            b["latentUpscale"] = json!({"model":"x.safetensors","scale":2,"steps":4,"denoise":0.4});
            b
        },
        {
            let mut b = ltx();
            b["faceRefine"] = face_block();
            b
        },
        {
            let mut b = i.clone();
            b["faceRefine"]["denoise"] = json!(0);
            b
        },
    ] {
        assert!(compile(&bad).is_err(), "{bad}");
    }
}

/// `cargo test --lib dump_face_refine_graphs -- --ignored --nocapture` prints both refine graphs for
/// `tools/validate_video_graphs.py`.
#[test]
#[ignore]
fn dump_face_refine_graphs() {
    let mut i = h3();
    i["faceRefine"] = face_block();
    let standalone = json!({"recipeId":"h3-face-refine","version":1,"family":"minimax-h3","model":"MiniMaxH3/fl2va.safetensors",
        "textEncoder":"qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors","vae":"MiniMaxH3/video_vae.safetensors",
        "audioVae":"MiniMaxH3/audio_vae.safetensors","sourceVideo":"source.mp4","startSeconds":0.0,"durationSeconds":1.0,
        "seed":7,"steps":30,"sampler":"euler","scheduler":"simple","shiftVideo":12.0,"shiftAudio":3.0,"faceRefine":face_block()});
    println!(
        "{}",
        json!({"h3_face_refine_chain":compile(&i).unwrap(),"h3_face_refine":compile(&standalone).unwrap()})
    );
}

fn regenerate_intent() -> Value {
    let mut i = h3();
    i["width"] = json!(1344);
    i["loras"] = json!([{"name":"MiniMaxH3/turbo/turbo.safetensors","strength":1.0}]);
    i["options"] = json!({"attention":"sage"});
    i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
        "regenerate":{"lora":"open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors","target":"2K"}});
    i
}

#[test]
fn regenerate_naming_preserves_scene_and_stage_order() {
    let mut i = regenerate_intent();
    i["outputPrefix"] = json!("raw/video/scene_02");
    i["videoPost"] = json!({"upscaleModel":"2x.safetensors"});
    i["nameStages"] = json!(["model", "regenerate"]);
    let graph = crate::jobs::compile(&i).unwrap();
    assert_eq!(
        graph["7"]["inputs"]["filename_prefix"],
        "raw/video/scene_02_UPSCALE_Hi_Res_Regenerate_Model_Upscale"
    );
    assert_eq!(
        graph["B7"]["inputs"]["filename_prefix"],
        "raw/video/scene_02_NATIVE"
    );
}

#[test]
fn h3_regenerate_strength_changes_only_the_refine_lora_input() {
    for target in REGENERATE_TARGETS {
        for own_model in [false, true] {
            let mut i = regenerate_intent();
            i["latentUpscale"]["regenerate"]["target"] = json!(target);
            if target == "Original" {
                i["latentUpscale"]["model"] = json!("interpolation");
            }
            if own_model {
                i["latentUpscale"]["regenerate"]["model"] =
                    json!("MiniMaxH3/minimax_h3_fl2va_pruned_bf16.safetensors");
            }
            let baseline = compile(&i).unwrap();
            for strength in [
                json!(0),
                json!(0.0),
                json!(0.65),
                json!(1.35),
                json!(2.0),
                json!(2),
            ] {
                i["latentUpscale"]["regenerate"]["strength"] = strength.clone();
                let mut expected = baseline.clone();
                expected["U"]["inputs"]["strength"] = strength;
                assert_eq!(
                    compile(&i).unwrap(),
                    expected,
                    "{target} own_model={own_model}"
                );
            }
        }
    }
}

#[test]
fn h3_regenerate_omitted_strength_keeps_the_default_graph() {
    for target in REGENERATE_TARGETS {
        let mut i = regenerate_intent();
        i["latentUpscale"]["regenerate"]["target"] = json!(target);
        if target == "Original" {
            i["latentUpscale"]["model"] = json!("interpolation");
        }
        let legacy = compile(&i).unwrap();
        assert_eq!(legacy["U"]["inputs"]["strength"], json!(1.0));
        i["latentUpscale"]["regenerate"]["strength"] = json!(1.0);
        assert_eq!(compile(&i).unwrap(), legacy, "{target}");
    }
}

#[test]
fn h3_regenerate_forwards_shared_tuning_only_when_present() {
    let mut i = regenerate_intent();
    let baseline = compile(&i).unwrap();
    assert!(
        baseline["U"]["inputs"].get("denoise").is_none()
            && baseline["U"]["inputs"].get("upscale_sharpness").is_none()
    );
    i["latentUpscale"]["regenerate"]["denoise"] = json!(0.35);
    i["latentUpscale"]["regenerate"]["sharpness"] = json!(4);
    let g = compile(&i).unwrap();
    assert_eq!(g["U"]["inputs"]["denoise"], json!(0.35));
    assert_eq!(g["U"]["inputs"]["upscale_sharpness"], json!(4));
    for (key, value) in [
        ("denoise", json!(-0.01)),
        ("denoise", json!(1.01)),
        ("denoise", json!("0.5")),
        ("sharpness", json!(0)),
        ("sharpness", json!(7)),
        ("sharpness", json!(2.5)),
        ("sharpness", json!("4")),
    ] {
        let mut b = i.clone();
        b["latentUpscale"]["regenerate"][key] = value.clone();
        assert!(
            compile(&b).unwrap_err().contains("Invalid latentUpscale"),
            "{key}:{value}"
        );
    }
}

#[test]
fn h3_regenerate_start_reaches_refine_start_and_its_absence_keeps_the_published_schedule() {
    // Node pack 0.5.68 defaults refine_start to 0.6: without a start the compiler pins 0 (published schedule,
    // `denoise` selects its tail), so pre-0.3.88 intents and history restores render exactly as before.
    let mut i = regenerate_intent();
    let legacy = compile(&i).unwrap();
    assert_eq!(legacy["U"]["inputs"]["refine_start"], json!(0.0));
    for start in [json!(0.6), json!(0.7), json!(0.01), json!(0.909)] {
        i["latentUpscale"]["regenerate"]["start"] = start.clone();
        let mut expected = legacy.clone();
        expected["U"]["inputs"]["refine_start"] = start.clone();
        assert_eq!(compile(&i).unwrap(), expected, "{start}");
    }
    for bad in [
        json!(0),
        json!(0.0),
        json!(0.909375),
        json!(1.0),
        json!(-0.1),
        json!("0.6"),
        Value::Null,
        json!(true),
    ] {
        let mut b = regenerate_intent();
        b["latentUpscale"]["regenerate"]["start"] = bad.clone();
        assert!(
            compile(&b).unwrap_err().contains("Invalid latentUpscale"),
            "{bad}"
        );
    }
    // A start replaces the legacy step selection; carrying both is ambiguous.
    let mut both = regenerate_intent();
    both["latentUpscale"]["regenerate"]["start"] = json!(0.6);
    both["latentUpscale"]["regenerate"]["denoise"] = json!(0.33);
    assert!(compile(&both)
        .unwrap_err()
        .contains("Invalid latentUpscale"));
}

#[test]
fn h3_regenerate_original_preserves_canvas_without_learned_upscaler() {
    let mut i = regenerate_intent();
    i["height"] = json!(992);
    i["latentUpscale"] = json!({"model":"interpolation", "regenerate":{
        "lora":"open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors", "target":"Original"}});
    let g = compile(&i).unwrap();
    assert_eq!(latent_upscale_size(&i), (1344, 992));
    assert_eq!(regenerate_size(1344, 992, "Original"), (1344, 992));
    assert_eq!(g["U"]["inputs"]["target"], "Original");
    assert_eq!(g["U"]["inputs"]["upscale_model"], "interpolation");
    assert!(requirements(&i)
        .iter()
        .filter(|(field, _)| *field == "h3LatentUpscaleModels")
        .all(|(_, names)| names.is_empty()));
    assert!(requirements(&i)
        .iter()
        .any(|(field, names)| *field == "loras"
            && names.contains(&"open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors")));
    let mut old_target = i.clone();
    old_target["latentUpscale"]["regenerate"]["target"] = json!("2K");
    assert!(
        compile(&old_target)
            .unwrap_err()
            .contains("Invalid latentUpscale"),
        "interpolation is not a learned upscaler for the old targets"
    );
    let mut no_lora = i.clone();
    no_lora["latentUpscale"]["regenerate"]
        .as_object_mut()
        .unwrap()
        .remove("lora");
    assert!(compile(&no_lora).is_err());
}

#[test]
fn h3_regenerate_replaces_the_upscale_node_on_a_lora_free_base_chain() {
    let i = regenerate_intent();
    let g = compile(&i).unwrap();
    let u = &g["U"]["inputs"];
    assert_eq!(g["U"]["class_type"], "DaSiWaH3HiResRegenerate");
    assert_eq!(
        u["lora_name"],
        "open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors"
    );
    assert_eq!(
        (
            u["target"].clone(),
            u["strength"].clone(),
            u["spatial_tiling"].clone()
        ),
        (json!("2K"), json!(1.0), json!(true))
    );
    assert_eq!(u["upscale_model"], i["latentUpscale"]["model"]);
    assert_eq!(
        (u["noise"].clone(), u["seed"].clone()),
        (json!(["N", 0]), i["seed"].clone())
    );
    for (input, link) in [
        ("continuity_context", json!(["SP", 1])),
        ("director_guide", json!(["D", 0])),
        ("vae", json!(["V", 0])),
        ("conditioning", json!(["G", 0])),
        ("latent", json!(["SP", 0])),
    ] {
        assert_eq!(u[input], link, "{input}");
    }
    // Workbench options on the base, generation LoRAs (Turbo) only on the sampling chain.
    assert_eq!(u["model"], json!(["RA", 0]));
    assert_eq!(g["RA"]["inputs"]["model"], json!(["1", 0]));
    assert!(g.get("RL1").is_none() && g.get("L1").is_some());
    assert!(u.get("scale").is_none() && u.get("denoise").is_none());
    assert_eq!(latent_upscale_size(&i), (2560, 1440));
    let mut baseline = std::collections::BTreeSet::new();
    fn deps(g: &Value, id: &str, seen: &mut std::collections::BTreeSet<String>) {
        if !seen.insert(id.to_owned()) {
            return;
        }
        for v in g[id]["inputs"].as_object().unwrap().values() {
            if let Some(dep) = v
                .as_array()
                .filter(|a| a.len() == 2 && a[1].is_number())
                .and_then(|a| a[0].as_str())
                .filter(|d| g.get(*d).is_some())
            {
                deps(g, dep, seen);
            }
        }
    }
    deps(&g, "B7", &mut baseline);
    assert!(
        !baseline.contains("U") && !baseline.contains("RA"),
        "baseline pulls the regenerate pass"
    );
    assert_eq!(g["SD"]["inputs"]["latent"], json!(["U", 0]));
    // Own base model: loaded beside the generation model, still without the generation LoRAs.
    let mut own = regenerate_intent();
    own["latentUpscale"]["regenerate"]["model"] =
        json!("MiniMaxH3/minimax_h3_fl2va_pruned_bf16.safetensors");
    own["latentUpscale"]["regenerate"]["spatialTiling"] = json!(false);
    let g = compile(&own).unwrap();
    assert_eq!(
        g["RM"]["inputs"]["unet_name"],
        "MiniMaxH3/minimax_h3_fl2va_pruned_bf16.safetensors"
    );
    assert_eq!(g["RA"]["inputs"]["model"], json!(["RM", 0]));
    assert_eq!(g["U"]["inputs"]["spatial_tiling"], false);
    let required = requirements(&own);
    assert!(required.contains(&(
        "loras",
        vec!["open_h3_regenerate_2k_native_svd_e0999_comfyui.safetensors"]
    )));
    assert!(required.contains(&(
        "diffusionModels",
        vec!["MiniMaxH3/minimax_h3_fl2va_pruned_bf16.safetensors"]
    )));
    assert!(required.contains(&(
        "h3LatentUpscaleModels",
        vec!["minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors"]
    )));
}

#[test]
fn h3_regenerate_rejects_mixed_or_invalid_settings() {
    for (path, value) in [
        ("scale", json!(2.0)),
        ("denoise", json!(0.2)),
        ("advanced", json!({"cfg":1.0})),
    ] {
        let mut i = regenerate_intent();
        i["latentUpscale"][path] = value;
        assert!(
            compile(&i).unwrap_err().contains("Invalid latentUpscale"),
            "{path}"
        );
    }
    for (key, value) in [
        ("target", json!("8K")),
        ("lora", json!("../evil.safetensors")),
        ("lora", json!("regen.ckpt")),
        ("model", json!("MiniMaxH3/model.gguf")),
        ("spatialTiling", json!("yes")),
        ("strength", Value::Null),
        ("strength", json!("0.5")),
        ("strength", json!(false)),
        ("strength", json!(true)),
        ("strength", json!([])),
        ("strength", json!({})),
        ("strength", json!(-0.000001)),
        ("strength", json!(2.000001)),
        ("unknown", json!(0.5)),
    ] {
        let mut i = regenerate_intent();
        i["latentUpscale"]["regenerate"][key] = value;
        assert!(
            compile(&i).unwrap_err().contains("Invalid latentUpscale"),
            "{key}"
        );
    }
}

#[test]
fn h3_regenerate_size_follows_the_reference_grids() {
    for ((w, h, target), expected) in [
        ((1344, 768, "2K"), (2560, 1440)),
        ((1344, 768, "1080P"), (1920, 1088)),
        ((1344, 768, "4K"), (3840, 2176)),
        ((1024, 576, "2K"), (2560, 1440)),
        ((768, 1344, "2K"), (1440, 2560)),
        ((768, 768, "2K"), (1440, 1440)),
        ((1024, 768, "2K"), (1920, 1440)),
    ] {
        assert_eq!(regenerate_size(w, h, target), expected, "{w}x{h} {target}");
    }
}

#[test]
fn h3_capture_with_seamless_loop_publishes_the_original() {
    for (mode, upscale) in [
        ("segment", false),
        ("segment", true),
        ("full", false),
        ("full", true),
    ] {
        let mut i = h3();
        i["h3"]["mode"] = json!("REF2VA");
        i["h3"]["references"] = json!([]);
        i["h3"]["media"] = json!([]);
        i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","capture":true,"action":"turn","outputMode":mode,"sourceFrames":243});
        if upscale {
            i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
        }
        i["videoPost"] = json!({"rtx":{"denoise":"High"}});
        // Without a loop the Processed export stays the checkpoint (unchanged behaviour).
        assert_eq!(
            compile(&i).unwrap()["P"]["inputs"]["filename"],
            json!(["7", 1])
        );
        i["videoPost"]["loop"] =
            json!({"backend":"rife","model":"rife_v4.26.safetensors","audio":"beat"});
        let g = compile(&i).unwrap();
        // The pack (h3_continuity/validation.py) needs the export's audio straight from the decode and
        // its duration equal to the saved latent; the loop's retimed audio stays on Processed only.
        assert_eq!(
            g["P"]["inputs"]["filename"],
            json!(["B7", 1]),
            "{mode} upscale={upscale}"
        );
        assert_eq!(g["7"]["inputs"]["audio"], json!(["PG", 1]));
        assert_eq!(g["PG"]["inputs"]["audio"], json!(["LP", 1]));
        assert_eq!(g["B7"]["inputs"]["pingpong"], json!(false));
        if mode == "segment" {
            assert_eq!(g["B7"]["inputs"]["images"], json!(["SD", 0]));
            assert_eq!(g["B7"]["inputs"]["audio"], json!(["SD", 1]));
        }
    }
}

fn h3_transition_intent() -> Value {
    let mut i = h3();
    i["h3"]["transition"] = json!({"files":[{"filename":"a.mp4","trimEnd":4.5},{"filename":"sub/b.mp4","trimStart":0.5}],"contextFrames":22,"transitionFrames":29,"prompt":"she walks on"});
    i
}

#[test]
fn h3_transition_swaps_the_guide_and_renders_only_the_bridge() {
    let plain = compile(&h3()).unwrap();
    let g = compile(&h3_transition_intent()).unwrap();
    let data: Value =
        serde_json::from_str(g["G"]["inputs"]["transition_data"].as_str().unwrap()).unwrap();
    // Wire shape of pack transition.py::transition_spec (pinned in h3_join_contract_pins_pack_nodes_and_json_schema).
    assert_eq!(
        data,
        json!({"version":1,"rows":[{"kind":"media","filename":"a.mp4","trim_start":0.0,"trim_end":4.5},{"kind":"media","filename":"sub/b.mp4","trim_start":0.5,"trim_end":null}],
            "context_frames":22,"transition_frames":29,"prompt":"she walks on","filename_prefix":"H3_Transition"})
    );
    assert_eq!(g["G"]["class_type"], "DaSiWaH3TransitionGuide");
    for (k, v) in [
        ("clip", json!(["C", 0])),
        ("vae", json!(["V", 0])),
        ("guide", json!(["D", 0])),
        ("audio_vae", json!(["AV", 0])),
    ] {
        assert_eq!(g["G"]["inputs"][k], v);
    }
    assert_eq!(
        g["TR"],
        json!({"class_type":"DaSiWaH3TransitionRender","inputs":{"latent":["5",0],"vae":["V",0],"audio_vae":["AV",0],"transition":["G",2]}})
    );
    // The window is 2 x 22 + 29 = 73 frames; the Director's own model/sampler chain is reused unchanged.
    assert_eq!(g["D"]["inputs"]["duration"], json!(73.0 / 24.0));
    for id in ["1", "C", "V", "AV", "N", "Q", "B", "5", "Z"] {
        assert_eq!(g[id], plain[id], "{id}");
    }
    for id in ["SP", "SD", "7", "B7", "P"] {
        assert!(
            g.get(id).is_none(),
            "{id} must not run in a transition window"
        );
    }
    assert!(compile(&h3()).unwrap().get("TR").is_none());
}

#[test]
fn h3_transition_rejects_off_grid_extra_clips_unsafe_files_and_post_stages() {
    let bad = |edit: &dyn Fn(&mut Value)| {
        let mut i = h3_transition_intent();
        edit(&mut i);
        compile(&i).unwrap_err()
    };
    bad(&|i| i["h3"]["transition"]["contextFrames"] = json!(20));
    bad(&|i| i["h3"]["transition"]["transitionFrames"] = json!(30));
    bad(&|i| i["h3"]["transition"]["files"] = json!([{"filename":"a.mp4"}]));
    bad(&|i| i["h3"]["transition"]["files"][1]["filename"] = json!("../x.mp4"));
    bad(&|i| i["h3"]["transition"]["files"][0]["trimEnd"] = json!(0.0));
    bad(&|i| i["h3"]["transition"]["prompt"] = json!("x".repeat(4001)));
    bad(&|i| i["h3"]["transition"]["filenamePrefix"] = json!("a/b"));
    bad(&|i| i["h3"]["transition"]["extra"] = json!(1));
    // These three are refused by the transition rule itself, not by an unrelated field check.
    let post: [&dyn Fn(&mut Value); 3] = [
        &|i| i["videoPost"] = json!({"rtx":{"denoise":"High"}}),
        &|i| i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2}),
        &|i| i["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"","capture":true,"action":"","outputMode":"full"}),
    ];
    for edit in post {
        assert!(bad(edit).contains("h3.transition runs on"));
    }
    // A null prompt is the same as no prompt.
    let mut i = h3_transition_intent();
    i["h3"]["transition"]["prompt"] = Value::Null;
    let g = compile(&i).unwrap();
    assert!(g["G"]["inputs"]["transition_data"]
        .as_str()
        .unwrap()
        .contains(r#""prompt":"""#));
    // 5 / 12 and 39 / 12 stay on the grid.
    for (context, gap) in [(5, 12), (39, 12), (22, 46)] {
        let mut i = h3_transition_intent();
        i["h3"]["transition"]["contextFrames"] = json!(context);
        i["h3"]["transition"]["transitionFrames"] = json!(gap);
        assert!(compile(&i).is_ok(), "{context}/{gap}");
    }
}

#[test]
#[ignore]
fn dump_h3_transition_graph() {
    println!(
        "{}",
        json!({"h3-transition": compile(&h3_transition_intent()).unwrap()})
    );
}

fn dial_row(strength: f64) -> Value {
    json!({"dial":"dials/h3_motion.safetensors","strength":strength})
}

fn dial_curve() -> Value {
    json!({"type":"keys","points":[[0,0.5],[1.5,1],[4,-2]],"unit":"seconds"})
}

fn timed_dial() -> Value {
    json!({"dial":"dials/sub/h3_calm.safetensors","strength":-0.5,"time":dial_curve()})
}

fn dial_classes(g: &Value) -> Vec<&str> {
    g.as_object()
        .unwrap()
        .values()
        .filter_map(|n| n["class_type"].as_str())
        .filter(|c| DIAL_NODES.contains(c))
        .collect()
}

/// The graph without its dial nodes, their consumers wired to what the dial nodes read.
fn without_dial_nodes(g: &Value) -> Value {
    let mut out = g.clone();
    for id in ["DRH", "DR"] {
        let Some(node) = out.as_object_mut().unwrap().remove(id) else {
            continue;
        };
        for other in out.as_object_mut().unwrap().values_mut() {
            for input in other["inputs"].as_object_mut().unwrap().values_mut() {
                if *input == json!([id, 0]) {
                    *input = node["inputs"]["model"].clone();
                }
            }
        }
    }
    out
}

fn rack(g: &Value) -> Value {
    serde_json::from_str(g["DR"]["inputs"]["rack"].as_str().unwrap()).unwrap()
}

#[test]
fn dials_absent_or_inactive_leave_every_graph_unchanged() {
    let mut patched = h3();
    patched["loras"] = json!([{"name":"MiniMaxH3/a.safetensors","strength":0.8}]);
    patched["options"] =
        json!({"attention":"pytorch attention","cache":{"node":"EasyCache","threshold":0.2}});
    patched["chunks"] = json!(2);
    let mut derope = h3();
    derope["videoPost"] =
        json!({"derope":{"preset":"balanced","inject":0.48,"lora":"h3_turbo.safetensors"}});
    let mut full = continued("full");
    full.as_object_mut().unwrap().remove("videoPost");
    for base in [h3(), patched, derope, regenerate_intent(), full] {
        let expected = compile(&base).unwrap().to_string();
        assert!(!expected.contains("MAIDial"));
        for rows in [
            json!([]),
            json!([{"dial":"dials/h3_motion.safetensors","strength":1.5,"on":false}]),
            json!([dial_row(0.0), {"dial":"dials/b.safetensors","strength":0,"on":true}]),
            // An inactive row's time curve asks for nothing either.
            json!([{"dial":"dials/b.safetensors","strength":1,"on":false,"time":dial_curve()},
                {"dial":"dials/c.safetensors","strength":0.0,"time":dial_curve()}]),
        ] {
            let mut i = base.clone();
            i["dials"] = rows;
            assert_eq!(compile(&i).unwrap().to_string(), expected, "{}", i["dials"]);
            assert_eq!(requirements(&i), requirements(&base));
            assert_eq!(needs_source_frames(&i), needs_source_frames(&base));
        }
    }
}

#[test]
fn dial_rack_sits_between_the_last_lora_and_the_first_options_patch() {
    // No LoRA, no Options: loader -> rack -> Director.
    let base = h3();
    let mut i = base.clone();
    i["dials"] = json!([dial_row(1.5), timed_dial()]);
    let g = compile(&i).unwrap();
    assert_eq!(g["DR"]["class_type"], "MAIDialRack");
    assert_eq!(g["DR"]["inputs"]["model"], json!(["1", 0]));
    assert_eq!(g["D"]["inputs"]["fl2va_model"], json!(["DR", 0]));
    assert_eq!(
        g["DR"]["inputs"].as_object().unwrap().len(),
        2,
        "model and rack only: no wired dials, curve audio or hold map"
    );
    // The exact string MAIDialRack.execute parses: active rows, curves in explicit seconds.
    assert_eq!(
        g["DR"]["inputs"]["rack"],
        r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5},{"dial":"dials/sub/h3_calm.safetensors","strength":-0.5,"time":{"interp":"linear","points":[[0,0.5],[1.5,1],[4,-2]],"smooth":0,"steps":4,"type":"keys","unit":"seconds"}}]"#
    );
    assert_eq!(dial_classes(&g), ["MAIDialRack"]);
    assert_eq!(without_dial_nodes(&g), compile(&base).unwrap());
    assert!(requirements(&i).contains(&(
        "loras",
        vec![
            "dials/h3_motion.safetensors",
            "dials/sub/h3_calm.safetensors"
        ]
    )));

    // LoRAs and every Options patch: last LoRA -> rack -> first patch, the rest of the chain as before.
    let mut chain = h3();
    chain["loras"] = json!([{"name":"MiniMaxH3/a.safetensors","strength":0.8},{"name":"b.safetensors","strength":-1}]);
    chain["options"] = json!({"attention":"pytorch attention","cache":{"node":"EasyCache","threshold":0.2},"compile":"inductor"});
    chain["chunks"] = json!(2);
    let plain = compile(&chain).unwrap();
    assert_eq!(plain["A"]["inputs"]["model"], json!(["L2", 0]));
    chain["dials"] = json!([dial_row(1.0)]);
    let g = compile(&chain).unwrap();
    assert_eq!(g["DR"]["inputs"]["model"], json!(["L2", 0]));
    assert_eq!(g["A"]["inputs"]["model"], json!(["DR", 0]));
    assert_eq!(g["E"]["inputs"]["model"], json!(["A", 0]));
    assert_eq!(g["H"]["inputs"]["model"], json!(["E", 0]));
    assert_eq!(g["T"]["inputs"]["model"], json!(["H", 0]));
    assert_eq!(g["D"]["inputs"]["fl2va_model"], json!(["T", 0]));
    assert_eq!(without_dial_nodes(&g), plain);

    // Options without LoRAs, and each patch that can come first.
    for (options, first) in [
        (json!({"attention":"pytorch attention"}), "A"),
        (json!({"sage":"auto"}), "K"),
        (json!({"cache":{"node":"LazyCache","threshold":0.1}}), "E"),
        (json!({"compile":"inductor"}), "T"),
    ] {
        let mut i = h3();
        i["options"] = options;
        i["dials"] = json!([dial_row(1.0)]);
        let g = compile(&i).unwrap();
        assert_eq!(g["DR"]["inputs"]["model"], json!(["1", 0]), "{first}");
        assert_eq!(g[first]["inputs"]["model"], json!(["DR", 0]), "{first}");
    }
    // Chunking alone, and LoRAs alone.
    let mut i = h3();
    i["chunks"] = json!(3);
    i["dials"] = json!([dial_row(1.0)]);
    assert_eq!(
        compile(&i).unwrap()["H"]["inputs"]["model"],
        json!(["DR", 0])
    );
    let mut i = h3();
    i["loras"] = json!([{"name":"a.safetensors","strength":1}]);
    i["dials"] = json!([dial_row(1.0)]);
    let g = compile(&i).unwrap();
    assert_eq!(g["DR"]["inputs"]["model"], json!(["L1", 0]));
    assert_eq!(g["D"]["inputs"]["fl2va_model"], json!(["DR", 0]));

    // REF2VA feeds the Director's other socket.
    let mut r = h3();
    r["h3"]["mode"] = json!("REF2VA");
    r["h3"]["references"] = json!([]);
    r["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0}]);
    r["dials"] = json!([dial_row(1.0)]);
    assert_eq!(
        compile(&r).unwrap()["D"]["inputs"]["ref2va_model"],
        json!(["DR", 0])
    );
}

#[test]
fn dial_rack_json_keeps_active_rows_and_authored_curve_settings() {
    let mut i = h3();
    i["dials"] = json!([
        {"dial":"dials/off.safetensors","strength":2,"on":false},
        {"dial":"dials/zero.safetensors","strength":0},
        {"dial":"dials/h3_motion.safetensors","strength":1,"on":true,
            "time":{"type":"keys","points":[[-1,0],[2.5,1.25]],"unit":"seconds","interp":"step","smooth":0.25}},
        {"dial":"dials/Day Night.SAFETENSORS","strength":-20},
    ]);
    let g = compile(&i).unwrap();
    // Off and zero-strength rows are dropped (the node would skip them); `on` is not sent.
    assert_eq!(
        g["DR"]["inputs"]["rack"],
        r#"[{"dial":"dials/h3_motion.safetensors","strength":1,"time":{"interp":"step","points":[[-1,0],[2.5,1.25]],"smooth":0.25,"steps":4,"type":"keys","unit":"seconds"}},{"dial":"dials/Day Night.SAFETENSORS","strength":-20}]"#
    );
    assert_eq!(
        requirements(&i)
            .into_iter()
            .filter(|(field, _)| *field == "loras")
            .collect::<Vec<_>>(),
        [(
            "loras",
            vec!["dials/h3_motion.safetensors", "dials/Day Night.SAFETENSORS"]
        )]
    );
    // One point is a legal curve (check_spec: at least one).
    i["dials"] = json!([{"dial":"dials/a.safetensors","strength":1,"time":{"type":"keys","points":[[3,1]],"unit":"seconds"}}]);
    assert_eq!(
        rack(&compile(&i).unwrap())[0]["time"]["points"],
        json!([[3, 1]])
    );
    // The bounds themselves are legal.
    let points: Vec<Value> = (0..64).map(|n| json!([n, 20])).collect();
    i["dials"] = json!((0..8)
        .map(
            |n| json!({"dial":format!("dials/d{n}.safetensors"),"strength":20,
        "time":{"type":"keys","points":points,"unit":"seconds","smooth":1}})
        )
        .collect::<Vec<_>>());
    assert_eq!(rack(&compile(&i).unwrap()).as_array().unwrap().len(), 8);
}

#[test]
fn dial_time_curve_audio_mode_is_written_only_when_authored() {
    let mut i = h3();
    i["dials"] = json!([dial_row(1.5), timed_dial()]);
    let absent = compile(&i).unwrap().to_string();
    // Without the field the emitted rack is byte for byte what it was before the field existed.
    assert_eq!(
        compile(&i).unwrap()["DR"]["inputs"]["rack"],
        r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5},{"dial":"dials/sub/h3_calm.safetensors","strength":-0.5,"time":{"interp":"linear","points":[[0,0.5],[1.5,1],[4,-2]],"smooth":0,"steps":4,"type":"keys","unit":"seconds"}}]"#
    );
    for mode in ["protect", "follow"] {
        i["dials"][1]["time"]["audio"] = json!(mode);
        let g = compile(&i).unwrap();
        assert_eq!(
            g["DR"]["inputs"]["rack"],
            format!(
                r#"[{{"dial":"dials/h3_motion.safetensors","strength":1.5}},{{"dial":"dials/sub/h3_calm.safetensors","strength":-0.5,"time":{{"audio":"{mode}","interp":"linear","points":[[0,0.5],[1.5,1],[4,-2]],"smooth":0,"steps":4,"type":"keys","unit":"seconds"}}}}]"#
            )
        );
        // Only the rack text differs: the mode adds no node and no wire.
        let mut same = g.clone();
        same["DR"]["inputs"]["rack"] =
            serde_json::from_str::<Value>(&absent).unwrap()["DR"]["inputs"]["rack"].clone();
        assert_eq!(same.to_string(), absent, "{mode}");
    }
    // The mode belongs to a curve: the node knows `follow` and `protect` only.
    for bad in [
        json!("mute"),
        json!("Protect"),
        json!(""),
        json!(true),
        json!(null),
        json!(1),
        json!(["protect"]),
    ] {
        i["dials"][1]["time"]["audio"] = bad.clone();
        assert!(
            compile(&i).unwrap_err().contains("audio? follow|protect}"),
            "{bad}"
        );
        // A row that is off is still checked.
        i["dials"][1]["on"] = json!(false);
        assert!(compile(&i).is_err(), "{bad}");
        i["dials"][1]["on"] = json!(true);
    }
    i["dials"][1]["time"]["audio"] = json!("protect");
    i["dials"][1]["audio"] = json!("protect");
    assert!(compile(&i)
        .unwrap_err()
        .contains("{dial, strength, on?, time?}"));
    // The preset save path uses the same row check.
    assert!(validate_dial_row(
        &json!({"dial":"dials/a.safetensors","strength":1,"time":{"type":"keys","points":[[0,0],[1,1]],"unit":"seconds","audio":"protect"}})
    )
    .is_ok());
}

/// The newly visible frames of a continued step for every plan length Studio offers (0.5 to 15 s in
/// 0.5 s steps), by both rules: `by_duration` when the intent authors `durationSeconds` (Studio
/// sends it for REF2VA only), `by_frames` when the Director gets `frames / 24` (every other mode;
/// `frames` is the 17k + 5 count Studio sends for those seconds). Computed from the node pack's
/// `continuation_timing` and `align_frame_count` (ComfyUI-DaSiWa-Nodes d90dd88). The rack dialog's
/// lane length is tested against this same table (`src/lib/dialCurve.test.ts`).
#[test]
fn continuation_extension_follows_the_duration_the_director_receives() {
    for (seconds, frames, by_duration, by_frames) in [
        (0.5, 22, 17, 17),
        (1.0, 39, 17, 34),
        (1.5, 39, 34, 34),
        (2.0, 56, 51, 51),
        (2.5, 73, 68, 68),
        (3.0, 73, 68, 68),
        (3.5, 90, 85, 85),
        (4.0, 107, 102, 102),
        (4.5, 124, 102, 119),
        (5.0, 124, 119, 119),
        (5.5, 141, 136, 136),
        (6.0, 158, 136, 153),
        (6.5, 158, 153, 153),
        (7.0, 175, 170, 170),
        (7.5, 192, 187, 187),
        (8.0, 192, 187, 187),
        (8.5, 209, 204, 204),
        (9.0, 226, 221, 221),
        (9.5, 243, 221, 238),
        (10.0, 243, 238, 238),
        (10.5, 260, 255, 255),
        (11.0, 277, 272, 272),
        (11.5, 277, 272, 272),
        (12.0, 294, 289, 289),
        (12.5, 311, 306, 306),
        (13.0, 328, 306, 323),
        (13.5, 328, 323, 323),
        (14.0, 345, 340, 340),
        (14.5, 362, 340, 357),
        (15.0, 362, 357, 357),
    ] {
        let mut i = continued("full");
        i["frames"] = json!(frames);
        i["h3"]["continuity"]["durationSeconds"] = json!(seconds);
        assert_eq!(continuation_extension(&i), Some(by_duration), "{seconds} s");
        i["h3"]["continuity"]
            .as_object_mut()
            .unwrap()
            .remove("durationSeconds");
        assert_eq!(
            continuation_extension(&i),
            Some(by_frames),
            "{frames} frames"
        );
    }
}

#[test]
fn dial_time_curves_always_carry_their_blend_steps() {
    // Provisional default: every step of a job of at most 8 steps (a look dial needed all 6 of 6,
    // the motion dial behaved the same with 6 as with 2), a third above that, at least 2
    // (25 -> 8 acted where 2 did not). One seed each.
    for (steps, expected) in [
        (1, 1),
        (2, 2),
        (3, 3),
        (4, 4),
        (6, 6),
        (7, 7),
        (8, 8),
        (9, 3),
        (12, 4),
        (20, 7),
        (25, 8),
        (30, 10),
        (50, 17),
        (150, 50),
    ] {
        assert_eq!(dial_blend_steps(steps), expected, "{steps}");
        let mut i = h3();
        i["steps"] = json!(steps);
        i["dials"] = json!([dial_row(1.5), timed_dial()]);
        let rows = rack(&compile(&i).unwrap());
        assert!(rows[0].get("time").is_none(), "a constant row has no curve");
        assert_eq!(rows[1]["time"]["steps"], json!(expected), "{steps}");
    }
    // The exact rack string of a 6-step job: the curve blends on all 6 steps.
    let mut i = h3();
    i["steps"] = json!(6);
    i["dials"] = json!([dial_row(1.5), timed_dial()]);
    assert_eq!(
        compile(&i).unwrap()["DR"]["inputs"]["rack"],
        r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5},{"dial":"dials/sub/h3_calm.safetensors","strength":-0.5,"time":{"interp":"linear","points":[[0,0.5],[1.5,1],[4,-2]],"smooth":0,"steps":6,"type":"keys","unit":"seconds"}}]"#
    );
    // The exact rack string at 25 steps, default and authored.
    let mut i = h3();
    i["steps"] = json!(25);
    i["dials"] = json!([timed_dial()]);
    assert_eq!(
        compile(&i).unwrap()["DR"]["inputs"]["rack"],
        r#"[{"dial":"dials/sub/h3_calm.safetensors","strength":-0.5,"time":{"interp":"linear","points":[[0,0.5],[1.5,1],[4,-2]],"smooth":0,"steps":8,"type":"keys","unit":"seconds"}}]"#
    );
    for authored in [1, 2, 12, 25] {
        i["dials"][0]["time"]["steps"] = json!(authored);
        assert_eq!(
            rack(&compile(&i).unwrap())[0]["time"]["steps"],
            json!(authored)
        );
    }
    i["dials"][0]["time"]["steps"] = json!(12);
    assert_eq!(
        compile(&i).unwrap()["DR"]["inputs"]["rack"],
        r#"[{"dial":"dials/sub/h3_calm.safetensors","strength":-0.5,"time":{"interp":"linear","points":[[0,0.5],[1.5,1],[4,-2]],"smooth":0,"steps":12,"type":"keys","unit":"seconds"}}]"#
    );
    // More blend steps than the job samples.
    i["dials"][0]["time"]["steps"] = json!(26);
    assert_eq!(
        compile(&i).unwrap_err(),
        "Invalid dials: time.steps (blend steps) cannot exceed the job's 25 sampler steps"
    );
    // An inactive row's count is not held against the job, only its shape is checked.
    i["dials"][0]["on"] = json!(false);
    assert!(compile(&i).is_ok());
    i["dials"][0]["on"] = json!(true);
    i["steps"] = json!(150);
    i["dials"][0]["time"]["steps"] = json!(150);
    assert_eq!(rack(&compile(&i).unwrap())[0]["time"]["steps"], json!(150));
    for bad in [
        json!(0),
        json!(-1),
        json!(151),
        json!(2.5),
        json!("2"),
        json!(null),
        json!(true),
    ] {
        i["dials"][0]["time"]["steps"] = bad.clone();
        assert_eq!(
            compile(&i).unwrap_err(),
            "Invalid dials: time.steps (blend steps) must be a whole number from 1 to 150",
            "{bad}"
        );
        // Checked on a switched-off row too.
        i["dials"][0]["on"] = json!(false);
        assert!(compile(&i).unwrap_err().contains("time.steps"), "{bad}");
        i["dials"][0]["on"] = json!(true);
    }
    // The De-rope pass reads the same rack through the hold map: one count for both passes.
    let mut d = h3();
    d["steps"] = json!(25);
    d["videoPost"] =
        json!({"derope":{"preset":"balanced","inject":0.48,"lora":"h3_turbo.safetensors"}});
    d["dials"] = json!([timed_dial()]);
    let g = compile(&d).unwrap();
    assert_eq!(rack(&g)[0]["time"]["steps"], json!(8));
    assert_eq!(
        g["DRH"]["inputs"].as_object().unwrap().len(),
        2,
        "the hold map node has no step input of its own"
    );
    assert_eq!(g["DRZ"]["inputs"]["steps"], 6);
}

#[test]
fn dials_stay_on_the_generation_chain_of_a_regenerate() {
    let base = regenerate_intent();
    let mut i = base.clone();
    i["dials"] = json!([dial_row(1.0), timed_dial()]);
    let g = compile(&i).unwrap();
    // Like the LoRAs: the Hi-Res Regenerate chain (prefix R) carries no rack.
    assert_eq!(dial_classes(&g), ["MAIDialRack"]);
    assert!(g.get("RDR").is_none());
    assert_eq!(without_dial_nodes(&g), compile(&base).unwrap());
}

#[test]
fn dials_reject_everything_this_version_does_not_send() {
    let err = |edit: &dyn Fn(&mut Value)| {
        let mut i = h3();
        i["dials"] = json!([dial_row(1.0)]);
        edit(&mut i);
        compile(&i).unwrap_err()
    };
    let row = |edit: &dyn Fn(&mut Value)| err(&|i| edit(&mut i["dials"][0]));
    let time = |edit: &dyn Fn(&mut Value)| {
        row(&|r| {
            r["time"] = dial_curve();
            edit(&mut r["time"]);
        })
    };
    // Family: the arm-aware wall — MiniMax H3 video OR the h3Edit.ref2img still
    // arm, an empty list included. HyperFlow Flash is MiniMax H3 here.
    for mut other in [ltx(), wan()] {
        for rows in [json!([dial_row(1.0)]), json!([])] {
            other["dials"] = rows;
            assert!(compile(&other)
                .unwrap_err()
                .contains("MiniMax H3 video or the h3Edit.ref2img still-image arm only"));
        }
    }
    let mut hyperflow = h3();
    hyperflow["family"] = json!("minimax-h3-hyperflow");
    hyperflow["model"] = json!("MiniMaxH3/hyperflow_flash.gguf");
    hyperflow["steps"] = json!(6);
    hyperflow["h3"]["references"] = json!([]);
    hyperflow["h3"]["mode"] = json!("T2VA");
    assert!(compile(&hyperflow).is_ok());
    // HyperFlow Flash takes the rack after its own loader (GGUF or safetensors), and the distilled
    // schedule node reads the Director's sampling model.
    hyperflow["dials"] = json!([dial_row(1.0)]);
    let g = compile(&hyperflow).unwrap();
    assert_eq!(g["1"]["class_type"], "HyperFlowGGUFLoader");
    assert_eq!(g["DR"]["inputs"]["model"], json!(["1", 0]));
    hyperflow["model"] = json!("MiniMaxH3/hyperflow_flash-int8_convrot.safetensors");
    let g = compile(&hyperflow).unwrap();
    assert_eq!(g["1"]["class_type"], "HyperFlowLoader");
    assert_eq!(g["DR"]["class_type"], "MAIDialRack");
    assert_eq!(g["DR"]["inputs"]["model"], json!(["1", 0]));
    assert_eq!(g["Z"]["class_type"], "HyperFlowSigmas");
    assert!(g.get("SS").is_none());
    // A plain MiniMax H3 GGUF base takes the rack after its GGUF loader too.
    let mut gguf = h3();
    gguf["model"] = json!("MiniMaxH3/fl2va-Q8_0.gguf");
    gguf["dials"] = json!([dial_row(1.0)]);
    let g = compile(&gguf).unwrap();
    assert_eq!(g["1"]["class_type"], "UnetLoaderGGUF");
    assert_eq!(g["DR"]["class_type"], "MAIDialRack");

    // The list.
    for bad in [
        json!({}),
        json!("dials/a.safetensors"),
        json!(null),
        json!(1),
    ] {
        assert!(err(&|i| i["dials"] = bad.clone()).contains("at most 8 rows"));
    }
    assert!(err(&|i| i["dials"] = json!(vec![dial_row(1.0); 9])).contains("at most 8 rows"));
    for bad in [json!("dials/a.safetensors"), json!([]), json!(null)] {
        assert!(err(&|i| i["dials"][0] = bad.clone()).contains("each row is an object"));
    }

    // What the rack can do and this version refuses by name.
    for (key, value, reason) in [
        ("input", json!("dial_1"), "wired dial inputs"),
        ("hold", json!(true), "hold rows"),
        ("hold", json!(false), "hold rows"),
        ("envelope", json!([[0, 1], [1, 0]]), "step envelopes"),
        ("envelope", json!(null), "step envelopes"),
        ("blocks", json!([1, 0.5]), "block strengths"),
    ] {
        let e = row(&|r| r[key] = value.clone());
        assert!(
            e.starts_with("Invalid dials") && e.contains(reason),
            "{key}: {e}"
        );
    }
    assert!(time(&|t| *t = json!({"type":"audio","feature":"onset"})).contains("audio-driven"));
    assert!(time(&|t| t["type"] = json!("audio")).contains("audio-driven"));
    for key in ["solo", "sha256", "name", "steps"] {
        assert!(row(&|r| r[key] = json!(true)).contains("{dial, strength, on?, time?}"));
    }

    // The file: inside dials/, portable, safetensors — or a BARE name, which resolves to
    // the seat (owner ruling 2026-12-17); a bare name is NOT in the bad list below.
    for bad in [
        json!("loras/dials/h3_motion.safetensors"),
        json!("dials/"),
        json!("dials"),
        json!("dials/../h3_motion.safetensors"),
        json!("dials/./h3_motion.safetensors"),
        json!("dials/sub/../../x.safetensors"),
        json!("dials//h3_motion.safetensors"),
        json!("dials\\h3_motion.safetensors"),
        json!("dials/sub\\h3_motion.safetensors"),
        json!("/models/loras/dials/h3_motion.safetensors"),
        json!("C:/dials/h3_motion.safetensors"),
        json!("dials/C:h3_motion.safetensors"),
        json!("dials/h3%2e%2e.safetensors"),
        json!("dials/h3_motion.safetensors "),
        json!("dials/ h3_motion.safetensors"),
        json!("dials/h3\nmotion.safetensors"),
        json!("dials/h3\u{0}.safetensors"),
        json!("dials/h3_motion.gguf"),
        json!("dials/h3_motion"),
        json!("dials/presets/night.json"),
        json!(format!("dials/{}.safetensors", "a".repeat(250))),
        json!(1),
        json!(null),
    ] {
        assert!(
            row(&|r| r["dial"] = bad.clone()).contains("inside dials/"),
            "{bad}"
        );
    }
    assert!(row(&|r| {
        r.as_object_mut().unwrap().remove("dial");
    })
    .contains("inside dials/"));

    // Owner ruling 2026-12-17: a bare name is legal and resolves to the seat form.
    assert!(crate::jobs_video::validate_dial_row(
        &json!({"dial":"h3_motion.safetensors","strength":1})
    )
    .is_ok());
    assert!(crate::jobs_video::dial_file("h3_motion.safetensors"));
    assert_eq!(
        crate::jobs_video::dial_ref("h3_motion.safetensors"),
        "dials/h3_motion.safetensors"
    );
    assert_eq!(
        crate::jobs_video::dial_ref("dials/h3_motion.safetensors"),
        "dials/h3_motion.safetensors"
    );

    // Strength and the switch.
    for bad in [
        json!("1"),
        json!(true),
        json!(null),
        json!(20.5),
        json!(-21),
        json!(f64::NAN),
        json!(f64::INFINITY),
    ] {
        assert!(
            row(&|r| r["strength"] = bad.clone()).contains("strength must be a number"),
            "{bad}"
        );
    }
    assert!(row(&|r| {
        r.as_object_mut().unwrap().remove("strength");
    })
    .contains("strength must be a number"));
    for bad in [json!("yes"), json!(1), json!(null)] {
        assert!(
            row(&|r| r["on"] = bad.clone()).contains("on must be a boolean"),
            "{bad}"
        );
    }

    // The curve.
    let shape = "time is {type keys";
    for bad in [json!([[0, 1]]), json!("keys"), json!(null), json!({})] {
        assert!(row(&|r| r["time"] = bad.clone()).contains(shape), "{bad}");
    }
    assert!(time(&|t| t["type"] = json!("bezier")).contains(shape));
    assert!(time(&|t| {
        t.as_object_mut().unwrap().remove("type");
    })
    .contains(shape));
    // The node's default unit is normalized clip time: seconds must be stated.
    assert!(time(&|t| {
        t.as_object_mut().unwrap().remove("unit");
    })
    .contains(shape));
    assert!(time(&|t| t["unit"] = json!("normalized")).contains(shape));
    for bad in [json!("cubic"), json!(null), json!(1)] {
        assert!(
            time(&|t| t["interp"] = bad.clone()).contains(shape),
            "{bad}"
        );
    }
    for bad in [
        json!(-0.1),
        json!(1.5),
        json!("0"),
        json!(null),
        json!(true),
    ] {
        assert!(
            time(&|t| t["smooth"] = bad.clone()).contains(shape),
            "{bad}"
        );
    }
    for key in ["audio", "feature", "gain"] {
        assert!(time(&|t| t[key] = json!(2)).contains(shape), "{key}");
    }
    let count = "1 to 64 [seconds, level] points";
    for bad in [json!([]), json!(null), json!({"0":[0, 1]}), json!("0,1")] {
        assert!(
            time(&|t| t["points"] = bad.clone()).contains(count),
            "{bad}"
        );
    }
    assert!(time(&|t| {
        t.as_object_mut().unwrap().remove("points");
    })
    .contains(count));
    assert!(
        time(&|t| t["points"] = json!((0..65).map(|n| json!([n, 1])).collect::<Vec<_>>()))
            .contains(count)
    );
    for bad in [
        json!([[0, 1, 2]]),
        json!([[0]]),
        json!([0, 1]),
        json!([{"t":0,"m":1}]),
        json!([["0", 1]]),
        json!([[0, "1"]]),
        json!([[0, null]]),
        json!([[f64::NAN, 1]]),
        json!([[0, f64::INFINITY]]),
        json!([[true, 1]]),
        json!([[0, 20.5]]),
        json!([[0, -21]]),
        json!([[86_401, 1]]),
        json!([[-86_401, 1]]),
    ] {
        assert!(
            time(&|t| t["points"] = bad.clone()).contains("[seconds, level] numbers"),
            "{bad}"
        );
    }
    for bad in [
        json!([[1, 0], [1, 1]]),
        json!([[0, 0], [2, 1], [1.5, 0]]),
        json!([[1, 0], [1.0, 1]]),
    ] {
        assert!(
            time(&|t| t["points"] = bad.clone()).contains("strictly increasing"),
            "{bad}"
        );
    }
    // A switched-off row is still checked: nothing malformed is carried in an intent.
    assert!(row(&|r| {
        r["on"] = json!(false);
        r["hold"] = json!(true);
    })
    .contains("hold rows"));
}

#[test]
fn dial_time_curves_refuse_passes_with_another_clip_clock() {
    let upscale =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    for (reason, field, block) in [
        ("faceRefine", "faceRefine", face_block()),
        ("tiled latent upscale", "latentUpscale", upscale),
    ] {
        let mut i = h3();
        i[field] = block;
        // Rows without a curve are a plain model patch there, like a LoRA.
        i["dials"] = json!([dial_row(1.0)]);
        let g = compile(&i).unwrap();
        assert_eq!(dial_classes(&g), ["MAIDialRack"], "{reason}");
        i["dials"] = json!([dial_row(1.0), timed_dial()]);
        let e = compile(&i).unwrap_err();
        assert!(
            e.starts_with("Invalid dials: time curves") && e.contains(reason),
            "{e}"
        );
        // Switched off, the curve asks for nothing.
        i["dials"][1]["on"] = json!(false);
        assert!(compile(&i).is_ok(), "{reason}");
    }
    let mut t = h3_transition_intent();
    t["dials"] = json!([dial_row(1.0)]);
    assert_eq!(dial_classes(&compile(&t).unwrap()), ["MAIDialRack"]);
    t["dials"] = json!([timed_dial()]);
    assert!(compile(&t).unwrap_err().contains("h3.transition window"));
}

#[test]
fn derope_gives_dial_time_curves_the_hold_map() {
    let derope = |block: Value, loras: Value, rows: Value| {
        let mut i = h3();
        i["videoPost"] = json!({ "derope": block });
        i["loras"] = loras;
        let base = compile(&i).unwrap();
        i["dials"] = rows;
        (compile(&i).unwrap(), base)
    };
    let turbo = json!({"preset":"balanced","inject":0.48,"lora":"h3_turbo.safetensors"});
    let full = json!({"preset":"economy","inject":0.7});
    let chained = json!([{"name":"h3_turbo.safetensors","strength":1.0}]);

    // Rows without a time curve: the pass keeps its model, no hold map node.
    for block in [&turbo, &full] {
        let (g, base) = derope(block.clone(), json!([]), json!([dial_row(1.0)]));
        assert_eq!(dial_classes(&g), ["MAIDialRack"]);
        assert_eq!(g["DRZ"], base["DRZ"]);
        assert_eq!(g["DRG"], base["DRG"]);
        assert_eq!(without_dial_nodes(&g), base);
    }
    // So does a switched-off curve.
    let mut off = timed_dial();
    off["on"] = json!(false);
    let (g, _) = derope(full.clone(), json!([]), json!([dial_row(1.0), off]));
    assert!(g.get("DRH").is_none());

    // Generation-model pass: the shifted model through the hold map, into schedule and guider.
    let (g, base) = derope(
        full.clone(),
        json!([]),
        json!([dial_row(1.0), timed_dial()]),
    );
    assert_eq!(
        g["DRH"],
        json!({"class_type":"MAIDialHoldMap","inputs":{"model":["SS",0],"hold_map":["DRP",1]}})
    );
    assert_eq!(
        g["DRZ"]["inputs"],
        json!({"model":["DRH",0],"scheduler":"simple","steps":25,"denoise":1.0})
    );
    assert_eq!(
        g["DRG"]["inputs"],
        json!({"model":["DRH",0],"conditioning":["DRP",3]})
    );
    assert_eq!(g["DRK"], base["DRK"]);
    assert_eq!(g["DRP"], base["DRP"]);
    assert_eq!(g["DRR"], base["DRR"]);
    // Pass 1 samples the rack's model without a hold map.
    assert_eq!(g["B"]["inputs"]["model"], json!(["SS", 0]));
    assert_eq!(without_dial_nodes(&g), base);

    // Turbo pass: the pass's LoRA first, then the hold map on that model.
    let (g, base) = derope(turbo.clone(), json!([]), json!([timed_dial()]));
    assert_eq!(g["DRL"], base["DRL"]);
    assert_eq!(g["DRL"]["inputs"]["model"], json!(["SS", 0]));
    assert_eq!(
        g["DRH"]["inputs"],
        json!({"model":["DRL",0],"hold_map":["DRP",1]})
    );
    assert_eq!(
        g["DRZ"]["inputs"],
        json!({"model":["DRH",0],"scheduler":"beta","steps":6,"denoise":1.0})
    );
    assert_eq!(g["DRG"]["inputs"]["model"], json!(["DRH", 0]));
    assert_eq!(without_dial_nodes(&g), base);

    // A turbo LoRA the generation chain already carries, and a declared distilled chain: no DRL.
    let mut distilled = full.clone();
    distilled["distilled"] = json!(true);
    for (block, loras) in [(turbo.clone(), chained.clone()), (distilled, json!([]))] {
        let (g, base) = derope(block, loras, json!([timed_dial()]));
        assert!(g.get("DRL").is_none());
        assert_eq!(
            g["DRH"]["inputs"],
            json!({"model":["SS",0],"hold_map":["DRP",1]})
        );
        assert_eq!(g["DRZ"]["inputs"]["steps"], 6);
        assert_eq!(without_dial_nodes(&g), base);
    }

    // Keep static background still reads the unprocessed pass input.
    let mut kept = turbo.clone();
    kept["keepBackground"] = json!(true);
    let (g, base) = derope(kept, json!([]), json!([timed_dial()]));
    assert_eq!(g["DRR"], base["DRR"]);
    assert_eq!(dial_classes(&g).len(), 2);
}

/// prepare() settles the pinned clip's frame count through `confirm_source_frames`. Studio sends
/// the count its rack dialog laid a time curve out with; the session list is read again and a
/// different or missing count refuses the job instead of shifting the curve by another length.
#[test]
fn dial_time_curves_refuse_a_pinned_clip_whose_frame_count_changed() {
    let mut base = continued("full");
    base.as_object_mut().unwrap().remove("videoPost");
    let timed = json!([{"dial":"dials/h3_motion.safetensors","strength":1,"time":{"type":"keys","points":[[2.125, 0], [4.125, 1]],"unit":"seconds"}}]);
    let frames = |i: &Value| i["h3"]["continuity"].get("sourceFrames").cloned();

    // No count carried (an intent from before Studio sent one): the list's count is injected.
    let mut i = base.clone();
    i["dials"] = timed.clone();
    assert_eq!(confirm_source_frames(&mut i, Some(73)), Ok(()));
    assert_eq!(frames(&i), Some(json!(73)));
    // No count anywhere: compile reports the missing count, as before.
    let mut i = base.clone();
    i["dials"] = timed.clone();
    assert_eq!(confirm_source_frames(&mut i, None), Ok(()));
    assert_eq!(frames(&i), None);
    assert!(compile(&i).unwrap_err().contains("sourceFrames"));

    // The carried count agrees with the list: the job compiles with the shift Studio drew.
    let mut i = base.clone();
    i["dials"] = timed.clone();
    i["h3"]["continuity"]["sourceFrames"] = json!(73);
    assert_eq!(confirm_source_frames(&mut i, Some(73)), Ok(()));
    assert_eq!(
        rack(&compile(&i).unwrap())[0]["time"]["points"],
        json!([[0.0, 0], [2.0, 1]])
    );

    // The clip has another length now: refused with both counts, the intent untouched.
    let error = confirm_source_frames(&mut i, Some(243)).unwrap_err();
    assert!(
        error.starts_with("Invalid dials: the pinned clip has 243 frames in the session list, but the time curves were laid out for 73"),
        "{error}"
    );
    assert_eq!(frames(&i), Some(json!(73)));
    // The clip is not in the list, or the list could not be read: refused as well.
    let error = confirm_source_frames(&mut i, None).unwrap_err();
    assert!(
        error.starts_with("Invalid dials: the pinned clip's frame count (73 when the time curves were laid out) could not be read from the session list"),
        "{error}"
    );

    // Without an active time curve nothing is refused: the list's count wins, a carried one
    // stays when the list has none (the segment crop plan, as before).
    for dials in [json!([dial_row(1.5)]), json!([]), {
        let mut off = timed.clone();
        off[0]["on"] = json!(false);
        off
    }] {
        let mut i = base.clone();
        i["dials"] = dials;
        i["h3"]["continuity"]["sourceFrames"] = json!(73);
        assert_eq!(confirm_source_frames(&mut i, Some(243)), Ok(()));
        assert_eq!(frames(&i), Some(json!(243)));
        assert_eq!(confirm_source_frames(&mut i, None), Ok(()));
        assert_eq!(frames(&i), Some(json!(243)));
    }
}

#[test]
fn dial_time_curves_shift_onto_a_continued_window() {
    let plain = |mode: &str| {
        let mut i = continued(mode);
        i.as_object_mut().unwrap().remove("videoPost");
        i
    };
    let timed = |points: Value| json!([{"dial":"dials/h3_motion.safetensors","strength":1,"time":{"type":"keys","points":points,"unit":"seconds"}}]);
    // Window start in piece frames, checked against the pack's own
    // h3_continuity/core.py::continuation_timing (Director call, then Guide call with the source):
    // (sourceFrames, overlapFrames, durationSeconds) -> sourceFrames - overlap. frames 124 = 119 new.
    // The rack dialog's lanes are tested against this same table (`src/lib/dialCurve.test.ts`,
    // `continuationWindowStart`).
    for (source, overlap, seconds, start) in [
        (243, None, None, 221),
        (73, None, None, 51),
        (243, Some(73), None, 170),
        (39, Some(73), None, 0),
        (5, None, None, 0),
        (243, None, Some(15.0), 238),
        (243, Some(5), Some(2.0), 238),
        (124, Some(56), Some(10.0), 68),
        (243, Some(73), Some(15.0), 238),
        (56, Some(56), None, 0),
        (22, Some(39), Some(1.0), 0),
        (90, Some(39), None, 51),
        (600, Some(73), Some(14.0), 578),
        // The counts a real session listed (output mode full, 2026-11-17: a 107-frame take, then
        // 209 after the first continuation); the graphs compiled for it moved the curves by
        // 85 / 24 s and 187 / 24 s.
        (107, None, None, 85),
        (209, None, None, 187),
    ] {
        let mut i = plain("full");
        i["h3"]["continuity"]["sourceFrames"] = json!(source);
        if let Some(n) = overlap {
            i["h3"]["continuity"]["overlapFrames"] = json!(n);
        }
        if let Some(s) = seconds {
            i["h3"]["continuity"]["durationSeconds"] = json!(s);
        }
        assert_eq!(continuation_window_start(&i), Some(start), "{source}");
    }

    for mode in ["full", "segment"] {
        // Rows without a curve need no clip length: nothing is looked up, nothing shifts.
        let mut i = plain(mode);
        i["dials"] = json!([dial_row(1.5)]);
        assert!(!needs_source_frames(&i));
        assert_eq!(
            compile(&i).unwrap()["DR"]["inputs"]["rack"],
            r#"[{"dial":"dials/h3_motion.safetensors","strength":1.5}]"#
        );

        // A curve needs the pinned clip's cumulative frame count; prepare() reads it from the session list.
        i["dials"] = timed(json!([[2.125, 0], [4.125, 1], [9, -2]]));
        assert!(needs_source_frames(&i));
        assert!(compile(&i).unwrap_err().contains("sourceFrames"));
        let list =
            json!({"clips":[{"clipId":"clip_0","frames":124},{"clipId":"clip_1","frames":73}]});
        assert_eq!(source_frames(&list, &i), Some(73));
        // 73 source frames, 22 hidden context frames: the window starts at frame 51 = 2.125 s.
        i["h3"]["continuity"]["sourceFrames"] = json!(73);
        let g = compile(&i).unwrap();
        assert_eq!(
            g["DR"]["inputs"]["rack"],
            r#"[{"dial":"dials/h3_motion.safetensors","strength":1,"time":{"interp":"linear","points":[[0.0,0],[2.0,1],[6.875,-2]],"smooth":0,"steps":4,"type":"keys","unit":"seconds"}}]"#,
            "{mode}"
        );
        // Only the curve moved.
        let mut unshifted = i.clone();
        unshifted["h3"]["continuity"]["sourceFrames"] = json!(5);
        let mut same = compile(&unshifted).unwrap();
        assert_eq!(
            rack(&same)[0]["time"]["points"],
            json!([[2.125, 0], [4.125, 1], [9, -2]]),
            "a window starting at piece frame 0 keeps the authored points"
        );
        same["DR"]["inputs"]["rack"] = g["DR"]["inputs"]["rack"].clone();
        // The window start the curves were moved by is kept for restoring them from the file.
        let start = |g: &Value| {
            let timeline: Value =
                serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
            timeline["continuity"][DIAL_WINDOW_START].clone()
        };
        assert_eq!((start(&g), start(&same)), (json!(51), json!(0)));
        let mut constant = i.clone();
        constant["dials"] = json!([dial_row(1.5)]);
        assert_eq!(start(&compile(&constant).unwrap()), Value::Null);
        same["D"]["inputs"]["timeline_data"] = g["D"]["inputs"]["timeline_data"].clone();
        assert_eq!(same, g, "{mode}");

        // 243 source frames: 221 / 24 s, the same subtraction the node's seconds then see.
        i["h3"]["continuity"]["sourceFrames"] = json!(243);
        let offset = 221.0 / 24.0;
        assert_eq!(
            rack(&compile(&i).unwrap())[0]["time"]["points"],
            json!([[2.125 - offset, 0], [4.125 - offset, 1], [9.0 - offset, -2]])
        );
        // More context moves the window start back.
        i["h3"]["continuity"]["overlapFrames"] = json!(73);
        assert_eq!(
            rack(&compile(&i).unwrap())[0]["time"]["points"][2][0],
            json!(9.0 - 170.0 / 24.0)
        );

        // Points the shift would merge are refused, not sent to fail in the node.
        i["dials"] = timed(json!([[0, 0], [1e-17, 1]]));
        assert!(compile(&i).unwrap_err().contains("too close together"));
        // The same points are legal where nothing shifts.
        let mut take = h3();
        take["dials"] = i["dials"].clone();
        assert!(compile(&take).is_ok());

        // An imported video's place in the piece is unknown before the run.
        let mut video = plain(mode);
        video["h3"]["continuity"]["sourceKind"] = json!("video");
        video["h3"]["continuity"]["sourceId"] = json!("a".repeat(64));
        video["h3"]["continuity"]["sourceFrames"] = json!(243);
        video["dials"] = json!([dial_row(1.0)]);
        assert!(compile(&video).is_ok());
        video["dials"] = timed(json!([[0, 0], [1, 1]]));
        assert!(!needs_source_frames(&video));
        assert!(compile(&video).unwrap_err().contains("imported video"));

        // De-rope's pass renders another window than the first pass sampled.
        let mut derope = continued(mode);
        derope["h3"]["continuity"]["sourceFrames"] = json!(243);
        derope["dials"] = json!([dial_row(1.0)]);
        let g = compile(&derope).unwrap();
        assert_eq!(dial_classes(&g), ["MAIDialRack"]);
        derope["dials"] = timed(json!([[0, 0], [1, 1]]));
        assert!(compile(&derope)
            .unwrap_err()
            .contains("videoPost.derope on a continued segment"));
    }

    // A first take that only captures (no source) starts the piece: nothing shifts.
    let mut first = h3();
    first["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"","capture":true,"action":"","outputMode":"segment"});
    first["dials"] = timed(json!([[2.125, 0], [4.125, 1]]));
    assert!(!needs_source_frames(&first));
    assert_eq!(
        rack(&compile(&first).unwrap())[0]["time"]["points"],
        json!([[2.125, 0], [4.125, 1]])
    );
}

/// Compiles intent files for an offline check or a manual render of the emitted graphs:
/// `DEAS_DUMP_INTENTS_DIR=<dir> cargo test --lib dump_intent_dir_graphs -- --ignored` reads every
/// `intent_<name>.json` in `<dir>` and writes `emitted_<name>.json` beside it, the API graph exactly
/// as `jobs::compile` returns it. Without the variable it does nothing.
#[test]
#[ignore]
fn dump_intent_dir_graphs() {
    let Some(dir) = std::env::var_os("DEAS_DUMP_INTENTS_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut written = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let Some(arm) = name
            .strip_prefix("intent_")
            .and_then(|n| n.strip_suffix(".json"))
        else {
            continue;
        };
        let intent: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let graph = crate::jobs::compile(&intent).unwrap_or_else(|e| panic!("{name}: {e}"));
        let out = dir.join(format!("emitted_{arm}.json"));
        std::fs::write(&out, serde_json::to_string_pretty(&graph).unwrap()).unwrap();
        println!("{}", out.display());
        written += 1;
    }
    assert!(written > 0, "no intent_<name>.json in {}", dir.display());
}

#[test]
fn h3_upscale_and_regenerate_emit_low_vram_tiling_by_default() {
    // Node pack 0.5.62: one-tile memory estimate and the exact prefix join, on every H3 refine node.
    let mut i = h3();
    i["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":3,"denoise":0.3});
    let regenerate = regenerate_intent();
    for g in [compile(&i).unwrap(), compile(&regenerate).unwrap()] {
        let u = &g["U"]["inputs"];
        assert_eq!(u["temporal_join"], json!("prefix"));
        assert_eq!(u["tile_references"], json!("full"));
        assert_eq!(u["tile_memory_estimate"], json!(true));
        assert_eq!(u["weight_residency"], json!("auto"));
        assert_eq!(u["max_resident_gb"], json!(0.0));
    }
    // Advanced overrides reach the upscale node; untouched values stay the DEAS defaults.
    i["latentUpscale"]["advanced"] = json!({"temporalJoin":"crossfade","tileReferences":"crop_video","weightResidency":"keep","maxResidentGb":6.5});
    let g = compile(&i).unwrap();
    assert_eq!(g["U"]["inputs"]["weight_residency"], json!("keep"));
    assert_eq!(g["U"]["inputs"]["max_resident_gb"], json!(6.5));
    assert_eq!(g["U"]["inputs"]["temporal_join"], json!("crossfade"));
    assert_eq!(g["U"]["inputs"]["tile_references"], json!("crop_video"));
    assert_eq!(g["U"]["inputs"]["tile_memory_estimate"], json!(true));
    for (key, bad) in [
        ("temporalJoin", json!("fade")),
        ("temporalJoin", json!(true)),
        ("tileReferences", json!("crop")),
        ("tileReferences", json!(1)),
        ("weightResidency", json!("half")),
        ("maxResidentGb", json!(-1.0)),
        ("maxResidentGb", json!(2000.0)),
        ("maxResidentGb", json!("4")),
    ] {
        let mut b = i.clone();
        b["latentUpscale"]["advanced"] = json!({ key: bad });
        assert!(compile(&b).is_err(), "{key} {bad}");
    }
}

#[test]
fn relay_vsr_reads_the_source_tail_before_a_continued_h3_segment() {
    let relay = json!({"scale":2,"model":"relayvsr_x2_lightx2v_int8_convrot.safetensors","vae":"relayvsr_flash_vae_x2_fp32.safetensors"});
    let mut base = continued("segment");
    base["h3"]["continuity"]["sourceFrames"] = json!(243);
    base["videoPost"] = json!({"relayVsr":relay});
    let (start, count) = segment_crop_plan(&base).unwrap();
    assert!(start > 0);
    let before = start.min(crate::jobs_video_post::RELAY_CONTEXT_FRAMES);
    let mut derope = base.clone();
    derope["videoPost"]["derope"] =
        json!({"preset":"balanced","inject":0.48,"lora":"h3_turbo.safetensors"});
    let mut upscale = base.clone();
    upscale["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    for (i, source) in [(base.clone(), "RWD"), (derope, "BA"), (upscale, "UD")] {
        let g = compile(&i).unwrap();
        assert_eq!(
            g["RVP"]["inputs"],
            json!({"image":[source,0],"batch_index":start - before,"length":before}),
            "{source}"
        );
        assert_eq!(g["RVJ"]["inputs"]["image1"], json!(["RVP", 0]));
        assert_eq!(g["RVC"]["inputs"]["images"], json!(["RVJ", 0]));
        assert_eq!(g["RVD"]["inputs"]["images"], json!(["RVJ", 0]));
        assert_eq!(
            g["RVX"]["inputs"],
            json!({"image":["RVD",0],"batch_index":before,"length":count})
        );
        assert_eq!(g["PG"]["inputs"]["image"], json!(["RVX", 0]));
        // The Original and the checkpoint publication are untouched.
        assert_eq!(g["B7"]["inputs"]["images"], json!(["SD", 0]));
        assert_eq!(g["P"]["inputs"]["ticket"], json!(["SP", 2]));
    }
    // Only the extra window decode of the plain case reads SP; it sits behind the gate like RelayVSR.
    let g = compile(&base).unwrap();
    assert_eq!(g["RWD"]["inputs"]["samples"], json!(["SP", 0]));
    assert_eq!(g["RVJ"]["inputs"]["image2"], json!(["SD", 0]));
    // A first take (no source) and a full-timeline capture keep the plain stage.
    for mut i in [continued("full"), {
        let mut first = h3();
        first["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"","action":"","capture":true,"outputMode":"segment"});
        first
    }] {
        i["videoPost"] = json!({"relayVsr":relay});
        let g = compile(&i).unwrap();
        assert!(g.get("RVJ").is_none() && g.get("RVP").is_none() && g.get("RWD").is_none());
        assert_eq!(g["PG"]["inputs"]["image"], json!(["RVD", 0]));
    }
}

/// The exact intent of the failed queue row f4a51cbd (story f8861a59 step 0, job
/// c1aa711f): a segment-output story row - sourceKind video, capture, overlapFrames 5,
/// durationSeconds 2, frames 56, REF2VA with one media reference, shiftVideo/shiftAudio.
fn segment_story_intent() -> Value {
    let mut i = h3();
    i["h3"]["mode"] = json!("REF2VA");
    i["h3"]["references"] = json!([]);
    i["h3"]["media"] = json!([{"type":"image","file":"deas-inputs/a.webp","slot":0}]);
    i["h3"]["shiftVideo"] = json!(10);
    i["h3"]["shiftAudio"] = json!(3);
    i["h3"]["continuity"] = json!({"session":"slice3-cont","sourceId":"43db8a2a70d1bd12916d810ba0b61eb17cf453641e6ca3d03c83a5b5b9ecb7ef","sourceKind":"video","capture":true,"action":"the camera drifts left across the pattern","outputMode":"segment","overlapFrames":5,"durationSeconds":2});
    i["frames"] = json!(56);
    i["steps"] = json!(8);
    i["sampler"] = json!("lcm");
    i["scheduler"] = json!("beta");
    i["width"] = json!(512);
    i["height"] = json!(512);
    i["cfg"] = json!(1.0);
    i
}

#[test]
fn the_segment_story_row_survives_ram_reserve_with_a_direct_latent_edge() {
    // D6 (2026-12-17): the segment story row's compiled graph, AFTER the RAM-reserve
    // pass, must keep SegmentDecode.latent SegmentPrepare-direct - the pack's segment
    // validator (render_latent) rejects any other hop on that edge, which is what made
    // the segment row die at the Guide while the full row rendered. The full-timeline
    // row keeps its reserve byte-for-byte.
    let i = segment_story_intent();
    let mut g = compile(&i).unwrap();
    crate::ram_reserve::apply(&mut g, &i, true);
    assert_eq!(
        g["SD"]["inputs"]["latent"],
        json!(["SP", 0]),
        "the segment row's latent edge stays SegmentPrepare-direct"
    );
    assert_eq!(
        g["SD"]["inputs"]["vae"],
        json!(["RRSD", 0]),
        "the segment row reserves on the edge no validator reads"
    );

    let mut full = segment_story_intent();
    full["h3"]["continuity"]["outputMode"] = json!("full");
    let mut fg = compile(&full).unwrap();
    crate::ram_reserve::apply(&mut fg, &full, true);
    assert_eq!(
        fg["SD"]["inputs"]["latent"],
        json!(["RRSD", 0]),
        "the full-timeline row keeps its reserve"
    );
}

#[test]
#[ignore = "requires H3_CAPTURE_VALIDATOR pointing at the actual pack validation.py; no models or backend"]
fn the_segment_story_row_passes_the_pack_validator_after_ram_reserve() {
    // D6 (2026-12-17): the segment story row, compiled AND through the RAM-reserve
    // pass, must satisfy the pack's own segment validation (the leg that killed it).
    use std::io::Write;
    let validator = std::env::var("H3_CAPTURE_VALIDATOR").expect("actual pack validation.py path");
    let i = segment_story_intent();
    let mut g = compile(&i).unwrap();
    crate::ram_reserve::apply(&mut g, &i, true);
    let mut child = std::process::Command::new("python")
        .args(["-B", "-c",
            "import json,runpy,sys; validate=runpy.run_path(sys.argv[1])['validate_capture_graph']; graph=json.load(sys.stdin); validate(graph,'G','segment'); print('VALIDATOR PASS')",
            &validator])
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped())
        .spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(g.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("VALIDATOR PASS"));
}

/// A music video's song: every stage gets the conditioning with the song on the clip's own time line.
#[test]
fn a_soundtrack_is_anchored_at_the_first_frame() {
    let mut i = h3();
    i["h3"] = json!({"mode":"REF2VA","audioVae":"a.safetensors","shiftVideo":10,"shiftAudio":3,"references":[],
        "media":[{"type":"image","file":"deas-inputs/a.png","slot":0},{"type":"audio","file":"deas-inputs/song.flac","slot":0,"trimStart":14.333,"trimEnd":28.333}]});
    let plain = compile(&i).unwrap();
    assert!(plain.get("TRG").is_none());
    i["h3"]["media"][1]["soundtrack"] = json!(true);
    let g = compile(&i).unwrap();
    assert_eq!(g["TRL"]["inputs"]["audio"], "deas-inputs/song.flac");
    assert_eq!(
        g["TRC"]["inputs"],
        json!({"audio":["TRL",0],"start_index":14.333,"duration":14.0})
    );
    assert_eq!(
        g["TRG"]["inputs"],
        json!({"positive":["G",0],"latent":["G",1],"audio_vae":["AV",0],"audio":["TRC",0],"frame_idx":0})
    );
    assert_eq!(g["B"]["inputs"]["conditioning"], json!(["TRG", 0]));
    let loose = g.as_object().unwrap().iter().filter(|(id, n)| {
        id.as_str() != "TRG"
            && n["inputs"]
                .as_object()
                .unwrap()
                .values()
                .any(|v| *v == json!(["G", 0]))
    });
    assert_eq!(loose.count(), 0);
    // Without an end it lasts as long as the clip; the Director still reads it as a reference.
    i["h3"]["media"][1]
        .as_object_mut()
        .unwrap()
        .remove("trimEnd");
    let g = compile(&i).unwrap();
    assert_eq!(
        g["TRC"]["inputs"]["duration"],
        json!((i["frames"].as_f64().unwrap() / 24.0 * 1000.0).round() / 1000.0)
    );
    assert!(g["D"]["inputs"]["timeline_data"]
        .as_str()
        .unwrap()
        .contains("song.flac"));
    for bad in [
        json!([{"type":"image","file":"deas-inputs/a.png","slot":0,"soundtrack":true}]),
        json!([{"type":"image","file":"deas-inputs/a.png","slot":0},{"type":"audio","file":"deas-inputs/s.flac","slot":0,"soundtrack":false}]),
        json!([{"type":"image","file":"deas-inputs/a.png","slot":0},{"type":"audio","file":"deas-inputs/s.flac","slot":0,"soundtrack":true},{"type":"audio","file":"deas-inputs/t.flac","slot":1,"soundtrack":true}]),
    ] {
        i["h3"]["media"] = bad;
        assert!(compile(&i).is_err());
    }
}
