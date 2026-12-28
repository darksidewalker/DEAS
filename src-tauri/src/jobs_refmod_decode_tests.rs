use super::*;

const PROMPT: &str = "6f1c3c39-3a37-4c39-9d0d-2bb0e4d4f8a2";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n picture";

/// The adapter's reply for a mixed bundle: a picture, a clip with its sound, a stack of stills, a damaged row.
fn reply() -> Value {
    json!({"name":"chars/hero","identity":"17-90","description":"set","members":[
        {"index":0,"kind":"image","output":"image","description":"front","pictures":1,"width":96,"height":64},
        {"index":1,"kind":"video","output":"video","description":"","frames":22,"seconds":0.9166,"width":64,"height":64,"sound":2},
        {"index":2,"kind":"audio","output":"audio","description":"","seconds":0.925},
        {"index":3,"kind":"video","output":"image","description":"","pictures":20,"width":512,"height":512},
        {"index":4,"kind":"image","output":"image","description":"","problem":"layout"},
        {"index":5,"kind":"video","output":"video","description":"","problem":"too-large"}]})
}
fn vaes() -> Value {
    json!({"vae":"MiniMaxH3/minimax_h3_video_vae_fp16.safetensors","audioVae":"MiniMaxH3/minimax_h3_audio_vae_fp32.safetensors"})
}
fn classes(graph: &Value) -> Vec<&str> {
    let mut list: Vec<_> = graph
        .as_object()
        .unwrap()
        .values()
        .map(|n| n["class_type"].as_str().unwrap())
        .collect();
    list.sort();
    list
}

#[test]
fn contents_reply_is_bounded_and_refused_out_of_contract() {
    let found = members(&reply(), "chars/hero").unwrap();
    assert_eq!(found, reply());
    let break_it = |edit: &dyn Fn(&mut Value)| {
        let mut v = reply();
        edit(&mut v);
        members(&v, "chars/hero")
    };
    for refused in [
        break_it(&|v| v["name"] = json!("other")),
        break_it(&|v| v["identity"] = json!("../x")),
        break_it(&|v| v["members"] = json!([])),
        break_it(&|v| v["members"][1]["index"] = json!(0)),
        break_it(&|v| v["members"][0]["kind"] = json!("text")),
        break_it(&|v| v["members"][1]["sound"] = json!(0)),
        break_it(&|v| v["members"][1]["sound"] = json!(99)),
    ] {
        assert!(refused.is_none());
    }
    let long = break_it(&|v| v["members"][0]["description"] = json!("x".repeat(9000))).unwrap();
    assert_eq!(
        long["members"][0]["description"].as_str().unwrap().len(),
        2000
    );
}

#[test]
fn a_decode_uses_core_vae_nodes_and_never_a_sampler() {
    let graph = |n: usize| compile_decode(&reply(), n, &vaes(), "r").unwrap();
    assert_eq!(
        classes(&graph(0)),
        [
            "DEAS_RefModMember",
            "PreviewImage",
            "VAEDecode",
            "VAELoader"
        ]
    );
    assert_eq!(classes(&graph(3)), classes(&graph(0)));
    let sound = graph(2);
    assert_eq!(
        classes(&sound),
        [
            "DEAS_RefModMember",
            "PreviewAudio",
            "VAEDecodeAudio",
            "VAELoader"
        ]
    );
    assert_eq!(sound["vae"]["inputs"]["vae_name"], vaes()["audioVae"]);
    assert_eq!(
        sound["member"]["inputs"],
        json!({"name":"chars/hero","identity":"17-90","member":2,"vae":["vae",0],"request_id":"r"})
    );
    // A clip stored with its sound comes back as one file, at the H3 frame rate and into temp only.
    let clip = graph(1);
    let saver = &clip["refmod"]["inputs"];
    assert_eq!(saver["images"], json!(["decode", 0]));
    assert_eq!(saver["audio"], json!(["sound_decode", 0]));
    assert_eq!(clip["sound_member"]["inputs"]["member"], 2);
    assert_eq!(
        (&saver["frame_rate"], &saver["save_output"]),
        (&json!(24.0), &json!(false))
    );
    let mut silent = reply();
    silent["members"][1]
        .as_object_mut()
        .unwrap()
        .remove("sound");
    let clip = compile_decode(&silent, 1, &vaes(), "r").unwrap();
    assert!(clip["refmod"]["inputs"].get("audio").is_none() && clip.get("sound_vae").is_none());
}

#[test]
fn a_decode_names_what_is_missing() {
    let error = |n: usize, r: Value| compile_decode(&reply(), n, &r, "r").unwrap_err();
    assert!(error(0, json!({})).contains("video VAE"));
    assert!(error(1, json!({"vae":vaes()["vae"]})).contains("audio VAE"));
    assert!(error(0, json!({"vae":"../x"})).contains("video VAE"));
    assert!(error(4, vaes()).contains("missing or damaged"));
    assert!(error(5, vaes()).contains("4 GiB"));
    assert!(error(6, vaes()).contains("no such member"));
}

#[tokio::test]
async fn listing_reads_one_route_and_an_old_backend_is_named() {
    let posted = Arc::new(Mutex::new(Vec::new()));
    let seen = posted.clone();
    let (base, task) = crate::jobs::tests::server(move |path, _| {
        seen.lock().unwrap().push(path.clone());
        if path.contains("name=chars%2Fhero") {
            (200, reply().to_string())
        } else if path.contains("name=gone") {
            (
                400,
                json!({"error":"This RefMod is no longer in the refmods folders"}).to_string(),
            )
        } else {
            (404, "{}".into())
        }
    })
    .await;
    assert_eq!(
        native_h3_refmod_contents(base.clone(), "chars/hero".into())
            .await
            .unwrap()["members"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        posted.lock().unwrap().as_slice(),
        ["GET /comfy/deas/refmods/contents?name=chars%2Fhero HTTP/1.1"]
    );
    assert!(native_h3_refmod_contents(base.clone(), "gone".into())
        .await
        .unwrap_err()
        .contains("no longer"));
    assert!(native_h3_refmod_contents(base.clone(), "x".into())
        .await
        .unwrap_err()
        .contains("Restart"));
    let sent = posted.lock().unwrap().len();
    assert!(native_h3_refmod_contents(base, "../x".into())
        .await
        .is_err());
    assert_eq!(posted.lock().unwrap().len(), sent);
    task.abort();
}

#[tokio::test]
async fn submit_trusts_the_file_not_the_caller_and_refuses_a_changed_bundle() {
    let posted = Arc::new(Mutex::new(Value::Null));
    let seen = posted.clone();
    let (base, task) = crate::jobs::tests::server(move |path, body| {
        let reply = if path.contains("/deas/refmods/contents") {
            reply()
        } else if path.starts_with("POST /comfy/prompt ") {
            *seen.lock().unwrap() = body["prompt"].clone();
            json!({"prompt_id":PROMPT})
        } else {
            json!({"queue_running":[[1,PROMPT,{},{},[]]],"queue_pending":[]})
        };
        (200, reply.to_string())
    })
    .await;
    let base = crate::validate_base_url(&base).unwrap();
    let mut request = vaes();
    request["name"] = json!("chars/hero");
    request["member"] = json!(1);
    request["identity"] = json!("17-91");
    assert!(decode_inner(&base, request.clone(), None)
        .await
        .unwrap_err()
        .contains("changed"));
    assert!(posted.lock().unwrap().is_null());
    request["identity"] = json!("17-90");
    assert_eq!(
        decode_inner(&base, request, None).await.unwrap()["promptId"],
        PROMPT
    );
    assert_eq!(posted.lock().unwrap()["member"]["inputs"]["member"], 1);
    // Same ownership record as an export: visible to the drain and to Cancel until it ends.
    assert!(active_exports().contains(&PROMPT.to_string()));
    assert_eq!(
        observe(&base, PROMPT, decoded_state).await.unwrap()["state"],
        "running"
    );
    SUBMITTED.lock().unwrap().retain(|entry| entry.base != base);
    task.abort();
}

#[test]
fn history_yields_files_failures_and_cancels() {
    let done = json!({"outputs":{"refmod":{"images":[{"filename":"a.png","subfolder":"","type":"temp"}]}},"status":{"completed":true}});
    assert_eq!(
        decoded_state(&done).unwrap(),
        json!({"state":"done","files":[{"filename":"a.png","subfolder":"","type":"temp","media":"image"}]})
    );
    let wrong = json!({"status":{"messages":[["execution_error",{"exception_message":"Choose the MiniMax H3 video VAE"}]]},"outputs":{}});
    assert_eq!(
        decoded_state(&wrong).unwrap()["error"],
        "Choose the MiniMax H3 video VAE"
    );
    let stopped = json!({"status":{"messages":[["execution_interrupted",{}]]}});
    assert_eq!(decoded_state(&stopped).unwrap()["state"], "cancelled");
    assert_eq!(
        decoded_state(&json!({"status":{"completed":true}})).unwrap()["state"],
        "failed"
    );
    assert!(decoded_state(&json!({"status":{}})).is_none());
}

#[test]
fn only_verified_temp_files_are_shown_and_a_keep_never_overwrites() {
    let dir = tempfile::tempdir().unwrap();
    let (temp, output) = (dir.path().join("temp"), dir.path().join("output"));
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(temp.join("a.png"), PNG).unwrap();
    std::fs::write(temp.join("b.png"), PNG).unwrap();
    std::fs::write(temp.join("text.png"), "not a picture").unwrap();
    std::fs::write(dir.path().join("outside.png"), PNG).unwrap();
    let file = |name: &str, folder: &str, kind: &str, media: &str| json!({"filename":name,"subfolder":folder,"type":kind,"media":media});
    let graph = json!({"member":{"inputs":{"name":"chars/Hero: red","member":2}}});
    for bad in [
        file("missing.png", "", "temp", "image"),
        file("text.png", "", "temp", "image"),
        file("a.png", "", "output", "image"),
        file("a.png", "", "temp", "video"),
        file("outside.png", "..", "temp", "image"),
        file("../outside.png", "", "temp", "image"),
    ] {
        assert!(record(&temp, "bad", &graph, &[bad]).is_err());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("outside.png"), temp.join("link.png")).unwrap();
        assert!(record(
            &temp,
            "bad",
            &graph,
            &[file("link.png", "", "temp", "image")]
        )
        .is_err());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let files = [
        file("a.png", "", "temp", "image"),
        file("b.png", "", "temp", "image"),
    ];
    let shown = record(&temp, &id, &graph, &files).unwrap();
    assert_eq!(shown["files"][1]["name"], "Hero_ red-3-002.png");
    assert_eq!(record(&temp, &id, &graph, &files).unwrap(), shown);
    let first = keep(&output, &id, 0, None).unwrap();
    let again = keep(&output, &id, 0, None).unwrap();
    // A given name is cleaned and stays inside the folder.
    let named = keep(&output, &id, 0, Some("../my dance_clay_figures")).unwrap();
    assert_eq!(named.parent(), first.parent());
    assert!(named
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains("dance_clay_figures"));
    std::fs::remove_file(named).unwrap();
    assert_eq!(first, output.join("raw/refmods/Hero_ red-3-001.png"));
    assert_eq!(again, output.join("raw/refmods/Hero_ red-3-001-2.png"));
    assert_eq!(std::fs::read(&first).unwrap(), PNG);
    assert!(temp.join("a.png").is_file());
    assert!(keep(&output, &id, 9, None).is_err() && keep(&output, "unknown", 0, None).is_err());
    std::fs::write(temp.join("b.png"), b"\x89PNG\r\n\x1a\n replaced afterwards").unwrap();
    assert!(keep(&output, &id, 1, None).unwrap_err().contains("changed"));
}

#[test]
fn refmod_reader_python_contract() {
    // Needs torch and safetensors: an interpreter without them (plain CI) proves nothing either way.
    let python = std::env::var("DEAS_TEST_PYTHON")
        .unwrap_or_else(|_| if cfg!(windows) { "python" } else { "python3" }.into());
    let run = |args: &[&str]| {
        std::process::Command::new(&python)
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .output()
            .expect("Python is required for bundled adapter tests")
    };
    let required = std::env::var_os("DEAS_TEST_PYTHON").is_some();
    if !required && !run(&["-c", "import torch, safetensors"]).status.success() {
        eprintln!("skipped: set DEAS_TEST_PYTHON to an environment with torch and safetensors");
        return;
    }
    let result = run(&["-B", "src/test_refmod_decode.py"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

/// Graphs for `tools/validate_video_graphs.py`, one per member kind.
#[test]
#[ignore]
fn dump_refmod_decode_graphs() {
    println!(
        "{}",
        json!({"refmod_image":compile_decode(&reply(), 0, &vaes(), "r").unwrap(),
        "refmod_video":compile_decode(&reply(), 1, &vaes(), "r").unwrap(),
        "refmod_audio":compile_decode(&reply(), 2, &vaes(), "r").unwrap()})
    );
}

/// Real decode against a throwaway backend with this adapter in its `custom_nodes`:
/// `DEAS_REFMOD_PROBE=http://127.0.0.1:8199/ DEAS_REFMOD_TEMP=<its temp folder> DEAS_REFMOD_CASE=<case.json>
/// cargo test --lib live_refmod_decode -- --ignored --nocapture`.
/// Case: `{"create"?: Create RefMod request, "name"?: library name, "vae", "audioVae"}`.
#[tokio::test]
#[ignore]
async fn live_refmod_decode() {
    let var = |key: &str| std::env::var(key).unwrap_or_else(|_| panic!("set {key}"));
    let url = var("DEAS_REFMOD_PROBE");
    let base = crate::validate_base_url(&url).unwrap();
    let temp = PathBuf::from(var("DEAS_REFMOD_TEMP"));
    let case: Value =
        serde_json::from_str(&std::fs::read_to_string(var("DEAS_REFMOD_CASE")).unwrap()).unwrap();
    let mut name = case["name"].as_str().unwrap_or_default().to_owned();
    if case.get("create").is_some() {
        let id = refmod_submit_inner(url.clone(), case["create"].clone(), None)
            .await
            .unwrap()["promptId"]
            .as_str()
            .unwrap()
            .to_owned();
        loop {
            let state = native_h3_refmod_status(url.clone(), id.clone())
                .await
                .unwrap();
            if state["state"] == "done" {
                name = state["result"]["name"].as_str().unwrap().to_owned();
                break;
            }
            assert!(
                state["state"] == "queued" || state["state"] == "running",
                "{state}"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
    let found = contents(&base, &name).await.unwrap();
    for member in found["members"].as_array().unwrap() {
        println!("{member}");
        if member.get("problem").is_some() {
            continue;
        }
        let request = json!({"name":name,"identity":found["identity"],"member":member["index"],"vae":case["vae"],"audioVae":case["audioVae"]});
        let started = std::time::Instant::now();
        let id = decode_inner(&base, request, None).await.unwrap()["promptId"]
            .as_str()
            .unwrap()
            .to_owned();
        loop {
            let state = observe(&base, &id, decoded_state).await.unwrap();
            if state["state"] == "done" {
                let (_, graph) = submitted(&base, &id).unwrap();
                let files = state["files"].as_array().unwrap();
                println!(
                    "{} after {:.1}s",
                    record(&temp, &id, &graph, files).unwrap(),
                    started.elapsed().as_secs_f64()
                );
                break;
            }
            assert!(
                state["state"] == "queued" || state["state"] == "running",
                "{state}"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}
