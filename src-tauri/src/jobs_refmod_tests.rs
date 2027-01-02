use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const PROMPT: &str = "5f1c3c39-3a37-4c39-9d0d-2bb0e4d4f8a1";

#[tokio::test]
async fn refmod_media_ownership_blocks_deletion_until_verified_terminal_status() {
    let terminal = Arc::new(AtomicUsize::new(0));
    let phase = terminal.clone();
    let (base, task) = crate::jobs::tests::server(move |path, _| {
        let body = if path.starts_with("POST /comfy/prompt ") {
            json!({"prompt_id":PROMPT})
        } else if path.contains("/history/") && phase.load(Ordering::SeqCst) == 1 {
            json!({(PROMPT):{"status":{"completed":true}}})
        } else {
            json!({}) // A malformed queue snapshot must not release media ownership.
        };
        (200, body.to_string())
    })
    .await;
    refmod_submit_inner(base.clone(), request(), None)
        .await
        .unwrap();
    assert!(
        with_idle_media_edit(|| -> Result<(), String> { panic!("active RefMod deletion") })
            .is_err()
    );
    assert!(native_h3_refmod_status(base.clone(), PROMPT.into())
        .await
        .is_err());
    let url = crate::validate_base_url(&base).unwrap();
    assert!(SUBMITTED
        .lock()
        .unwrap()
        .iter()
        .any(|entry| entry.base == url && entry.active));
    terminal.store(1, Ordering::SeqCst);
    assert_eq!(
        native_h3_refmod_status(base, PROMPT.into()).await.unwrap()["state"],
        "failed"
    );
    assert!(SUBMITTED
        .lock()
        .unwrap()
        .iter()
        .filter(|entry| entry.base == url)
        .all(|entry| !entry.active));
    SUBMITTED.lock().unwrap().retain(|entry| entry.base != url);
    task.abort();
}

#[tokio::test]
async fn lost_refmod_submit_reply_keeps_a_bounded_active_reservation() {
    let (base, task) = crate::jobs::tests::server(|_, _| (200, "not json".into())).await;
    assert!(refmod_submit_inner(base.clone(), request(), None)
        .await
        .is_err());
    let url = crate::validate_base_url(&base).unwrap();
    let client_id = SUBMITTED
        .lock()
        .unwrap()
        .iter()
        .find(|entry| entry.base == url && entry.active && entry.prompt_id.is_empty())
        .unwrap()
        .client_id
        .clone();
    let logs = crate::logs::native_logs(0);
    let diagnostic = logs
        .iter()
        .find(|entry| entry.text.contains("operation=submit") && entry.text.contains(&client_id))
        .unwrap();
    assert_eq!(diagnostic.source, crate::logs::Source::Deas);
    assert!(diagnostic.text.starts_with("ERROR:"));
    assert!(!diagnostic.text.contains("deas-input"));
    assert!(
        with_idle_media_edit(|| -> Result<(), String> { panic!("uncertain RefMod deletion") })
            .is_err()
    );
    SUBMITTED.lock().unwrap().retain(|entry| entry.base != url);
    task.abort();
}

/// Every moved dot of the Mimic wizard cancels a preview nobody asks about again.
#[tokio::test]
async fn abandoned_prompts_that_left_the_queue_never_refuse_new_work() {
    let sent = Arc::new(AtomicUsize::new(0));
    let (count, open) = (sent.clone(), Arc::new(AtomicUsize::new(0)));
    let busy = open.clone();
    let id = |n: usize| format!("5f1c3c39-3a37-4c39-9d0d-{n:012}");
    let (base, task) = crate::jobs::tests::server(move |path, _| {
        let body = if path.starts_with("POST /comfy/prompt ") {
            json!({"prompt_id":id(count.fetch_add(1, Ordering::SeqCst))})
        } else if path.contains("/queue ") {
            // The newest `busy` prompts are still there.
            let (all, busy) = (count.load(Ordering::SeqCst), busy.load(Ordering::SeqCst));
            let left: Vec<Value> = (all.saturating_sub(busy)..all)
                .map(|n| json!([n, id(n), {}, {}, []]))
                .collect();
            json!({"queue_running":[],"queue_pending":left})
        } else {
            json!({})
        };
        (200, body.to_string())
    })
    .await;
    let url = crate::validate_base_url(&base).unwrap();
    let held = || {
        let list = SUBMITTED.lock().unwrap();
        list.iter().filter(|e| e.base == url && e.active).count()
    };
    let graph = || json!({"x":{"class_type":"PreviewImage","inputs":{}}});
    for _ in 0..LEDGER * 2 + 3 {
        enqueue(&url, graph(), "Mimic marks").await.unwrap();
    }
    assert!(held() <= LEDGER);
    // What still waits in the queue keeps its place, and a ledger full of those refuses.
    open.store(usize::MAX, Ordering::SeqCst);
    settle().await;
    while held() < LEDGER {
        enqueue(&url, graph(), "Mimic marks").await.unwrap();
    }
    assert!(enqueue(&url, graph(), "Mimic marks").await.is_err());
    // The same after a cancel, without anybody polling.
    open.store(0, Ordering::SeqCst);
    let one = SUBMITTED.lock().unwrap().last().unwrap().prompt_id.clone();
    settle_cancelled(url.clone(), one);
    for _ in 0..100 {
        if held() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(held(), 0);
    enqueue(&url, graph(), "Mimic marks").await.unwrap();
    // A backend that ended takes its queue with it; the next one gets another port.
    task.abort();
    let _ = task.await;
    settle().await;
    assert_eq!(held(), 0);
    SUBMITTED.lock().unwrap().retain(|entry| entry.base != url);
}

fn request() -> Value {
    json!({"name":"hero","description":"main cast","conceptType":"identity",
        "media":[{"type":"image","file":"deas-inputs/a.png","slot":0,"description":"face"},
                 {"type":"video","file":"deas-input-clip.mp4","slot":0,"mediaMode":"video_audio","trimStart":1.0,"trimEnd":4.0}],
        "refmods":["old/set"],"vae":"MiniMaxH3/video_vae.safetensors","audioVae":"MiniMaxH3/audio_vae.safetensors"})
}

#[test]
fn compiles_one_export_node_with_the_director_item_contract() {
    let g = compile(&request(), "req-1").unwrap();
    assert_eq!(
        g["V"],
        json!({"class_type":"VAELoader","inputs":{"vae_name":"MiniMaxH3/video_vae.safetensors"}})
    );
    assert_eq!(
        g["AV"]["inputs"]["vae_name"],
        "MiniMaxH3/audio_vae.safetensors"
    );
    let x = &g[OUTPUT];
    assert_eq!(x["class_type"], "DaSiWaH3RefModExport");
    assert_eq!(x["inputs"]["request_id"], "req-1");
    assert_eq!(x["inputs"]["name"], "hero");
    assert_eq!(x["inputs"]["concept_type"], "identity");
    assert_eq!(x["inputs"]["vae"], json!(["V", 0]));
    assert_eq!(x["inputs"]["audio_vae"], json!(["AV", 0]));
    let timeline: Value =
        serde_json::from_str(x["inputs"]["timeline_data"].as_str().unwrap()).unwrap();
    assert_eq!(
        timeline,
        json!({"items":[
            {"id":"m0","type":"image","value":"deas-inputs/a.png","enabled":true,"description":"face"},
            {"id":"m1","type":"video","value":"deas-input-clip.mp4","enabled":true,"description":"","media_mode":"video_audio","trim_start":1.0,"trim_end":4.0}],
            "refmods":[{"name":"old/set"}]})
    );
    assert_eq!(g.as_object().unwrap().len(), 3);
}

#[test]
fn a_picture_size_reaches_the_node_only_when_chosen() {
    let mut r = request();
    assert!(compile(&r, "x").unwrap()[OUTPUT]["inputs"]
        .get("picture_size")
        .is_none());
    r["pictureSize"] = json!("1024");
    assert_eq!(
        compile(&r, "x").unwrap()[OUTPUT]["inputs"]["picture_size"],
        "1024"
    );
    for bad in [json!("64"), json!(1024), json!(null)] {
        r["pictureSize"] = bad;
        assert_eq!(compile(&r, "x").unwrap_err(), "Invalid RefMod picture size");
    }
}

/// An older pack would ignore the size and save the full one; the form asks for the upgrade instead.
#[tokio::test]
async fn an_older_node_pack_refuses_a_picture_size_before_anything_is_queued() {
    let node = |optional: Value| json!({"input":{"optional":optional}});
    assert!(offers_picture_size(&node(
        json!({"picture_size":[["Full", "1536", "1024"]]})
    )));
    let old = json!({"DaSiWaH3RefModExport":node(json!({"vae":["VAE"]}))}).to_string();
    let queued = Arc::new(AtomicUsize::new(0));
    let count = queued.clone();
    let (base, task) = crate::jobs::tests::server(move |path, _| {
        if path.starts_with("POST ") {
            count.fetch_add(1, Ordering::SeqCst);
        }
        (200, old.clone())
    })
    .await;
    let mut r = request();
    r["pictureSize"] = json!("1024");
    let error = refmod_submit_inner(base, r, None).await.unwrap_err();
    assert_eq!(error, NEEDS_PICTURE_SIZE);
    assert_eq!(queued.load(Ordering::SeqCst), 0);
    task.abort();
}

#[test]
fn loads_only_the_vaes_the_selection_needs() {
    let mut r = request();
    r["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0}]);
    r.as_object_mut().unwrap().remove("audioVae");
    let g = compile(&r, "x").unwrap();
    assert!(g.get("AV").is_none() && g[OUTPUT]["inputs"].get("audio_vae").is_none());
    r["media"] = json!([{"type":"audio","file":"deas-inputs/v.wav","slot":0}]);
    assert_eq!(
        compile(&r, "x").unwrap_err(),
        "Audio references need the MiniMax H3 audio VAE"
    );
    r["media"] = json!([]);
    r.as_object_mut().unwrap().remove("vae");
    // Saved RefMods only: already encoded, no VAE at all.
    let g = compile(&r, "x").unwrap();
    assert!(g.get("V").is_none() && g.get("AV").is_none());
    r["media"] = json!([{"type":"image","file":"deas-inputs/a.png","slot":0}]);
    assert_eq!(
        compile(&r, "x").unwrap_err(),
        "Video references need the MiniMax H3 video VAE"
    );
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| n.to_string()).collect()
}

/// What a real backend advertises: the H3 pair beside LTX2's VAEs and the taeh3 preview decoder.
fn library() -> Vec<String> {
    names(&[
        "Minimax\\minimax_h3_video_vae_fp16.safetensors",
        "Minimax\\minimax_h3_audio_vae_fp32.safetensors",
        "LTX2/video_vae.safetensors",
        "LTX2/audio_vae.safetensors",
        "taeh3.safetensors",
    ])
}

#[test]
fn reads_the_advertised_vae_names() {
    assert_eq!(
        advertised_vaes(
            &json!({"VAELoader":{"input":{"required":{"vae_name":[["a.safetensors","b/c.safetensors"]]}}}})
        ),
        names(&["a.safetensors", "b/c.safetensors"])
    );
    for not_a_list in [
        json!({}),
        json!({"VAELoader":{}}),
        json!({"VAELoader":{"input":{"required":{"vae_name":["combo"]}}}}),
    ] {
        assert_eq!(advertised_vaes(&not_a_list), Vec::<String>::new());
    }
}

/// Each lane defaults to its own MiniMax H3 file: never another family's VAE, never the `tae*` preview
/// decoder that carries the same `h3` token, and never a file belonging to the other lane.
#[test]
fn each_lane_defaults_to_its_own_h3_vae() {
    let catalog = library();
    assert_eq!(
        pick_h3_vae(&catalog, false).as_deref(),
        Some("Minimax\\minimax_h3_video_vae_fp16.safetensors")
    );
    assert_eq!(
        pick_h3_vae(&catalog, true).as_deref(),
        Some("Minimax\\minimax_h3_audio_vae_fp32.safetensors")
    );
    assert_eq!(
        pick_h3_vae(&names(&["Minimax/h3_audio_vae.safetensors"]), false),
        None
    );
    assert_eq!(
        pick_h3_vae(&names(&["Minimax/h3_video_vae.safetensors"]), true),
        None
    );
    // Inside one lane a `video` name wins, then the shortest name, then A-Z.
    assert_eq!(
        pick_h3_vae(
            &names(&["z/h3_vae.safetensors", "a/h3_video_vae.safetensors"]),
            false
        )
        .as_deref(),
        Some("a/h3_video_vae.safetensors")
    );
    assert_eq!(
        pick_h3_vae(
            &names(&["b/h3_video_vae.safetensors", "a/h3_video_vae_x.safetensors"]),
            false
        )
        .as_deref(),
        Some("b/h3_video_vae.safetensors")
    );
    assert_eq!(
        pick_h3_vae(
            &names(&["b/h3_video_vae.safetensors", "a/h3_video_vae.safetensors"]),
            false
        )
        .as_deref(),
        Some("a/h3_video_vae.safetensors")
    );
}

#[test]
fn nothing_resolves_without_an_h3_vae() {
    for catalog in [
        names(&["LTX2/video_vae.safetensors", "LTX2/audio_vae.safetensors"]),
        names(&["taeh3.safetensors", "vae/Taeh3_Video.safetensors"]),
        names(&["vae/tae_h3_video.safetensors"]),
        vec![],
    ] {
        assert_eq!(pick_h3_vae(&catalog, false), None);
        assert_eq!(pick_h3_vae(&catalog, true), None);
    }
}

/// ComfyUI matches the combo value exactly and compile() reads a portable name, so the advertised form
/// crosses unchanged unless it needs `/` separators.
#[test]
fn keeps_a_form_both_the_backend_and_compile_accept() {
    assert_eq!(
        loadable("Minimax/minimax_h3_video_vae_fp16.safetensors").as_deref(),
        Some("Minimax/minimax_h3_video_vae_fp16.safetensors")
    );
    assert_eq!(
        loadable(r"Minimax\minimax_h3_video_vae_fp16.safetensors").as_deref(),
        Some(r"Minimax\minimax_h3_video_vae_fp16.safetensors")
    );
    assert_eq!(loadable(r"../h3\video_vae.safetensors"), None);
}

/// A backend whose VAELoader combo advertises `list`: it counts the library reads and keeps the queued prompt.
async fn library_backend(
    list: Vec<String>,
) -> (
    String,
    Arc<Mutex<Value>>,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let reads = Arc::new(AtomicUsize::new(0));
    let posted = Arc::new(Mutex::new(Value::Null));
    let (counted, saved) = (reads.clone(), posted.clone());
    let combo = json!({"VAELoader":{"input":{"required":{"vae_name":[list]}}}});
    let (base, task) = crate::jobs::tests::server(move |path, body| {
        if path == "GET /comfy/object_info/VAELoader HTTP/1.1" {
            counted.fetch_add(1, Ordering::SeqCst);
            return (200, combo.to_string());
        }
        *saved.lock().unwrap() = body;
        (200, json!({"prompt_id": PROMPT}).to_string())
    })
    .await;
    (base, posted, reads, task)
}

fn queued_prompt(posted: &Arc<Mutex<Value>>) -> Value {
    posted.lock().unwrap()["prompt"].clone()
}

/// Create RefMod needs no hand-picked VAE: the library's own H3 files fill the lanes left blank or empty.
#[tokio::test]
async fn submit_fills_blank_lanes_from_the_advertised_library() {
    let (base, posted, reads, task) = library_backend(library()).await;
    let mut r = request();
    r.as_object_mut().unwrap().remove("vae");
    r["audioVae"] = json!("");
    let id = refmod_submit_inner(base, r, None).await.unwrap();
    assert_eq!(id["promptId"], PROMPT);
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "one library read covers both lanes"
    );
    let graph = queued_prompt(&posted);
    // Advertised names enter the graph unchanged: they are the exact values the backend validates against.
    assert_eq!(
        graph["V"]["inputs"]["vae_name"],
        r"Minimax\minimax_h3_video_vae_fp16.safetensors"
    );
    assert_eq!(
        graph["AV"]["inputs"]["vae_name"],
        r"Minimax\minimax_h3_audio_vae_fp32.safetensors"
    );
    task.abort();
}

/// A hand-picked VAE stays the request's own: with nothing missing the library is not even read.
#[tokio::test]
async fn an_explicit_vae_pair_wins_over_the_library_default() {
    let (base, posted, reads, task) = library_backend(library()).await;
    assert_eq!(
        refmod_submit_inner(base, request(), None).await.unwrap()["promptId"],
        PROMPT
    );
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    let graph = queued_prompt(&posted);
    assert_eq!(
        graph["V"]["inputs"]["vae_name"],
        "MiniMaxH3/video_vae.safetensors"
    );
    assert_eq!(
        graph["AV"]["inputs"]["vae_name"],
        "MiniMaxH3/audio_vae.safetensors"
    );
    task.abort();
}

/// An unresolvable lane is left exactly as it was, so the refusal strings stay byte-identical.
#[tokio::test]
async fn an_unresolved_lane_keeps_the_existing_refusal() {
    let (base, _posted, reads, task) =
        library_backend(names(&["LTX2/video_vae.safetensors", "taeh3.safetensors"])).await;
    let mut r = request();
    r.as_object_mut().unwrap().remove("vae");
    r["audioVae"] = json!("");
    assert_eq!(
        refmod_submit_inner(base, r.clone(), None)
            .await
            .unwrap_err(),
        "Video references need the MiniMax H3 video VAE"
    );
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "the library is read once for both lanes"
    );
    task.abort();
    // A lost library read behaves the same, in either lane.
    let dead = crate::validate_base_url("http://127.0.0.1:9").unwrap();
    assert_eq!(fill_h3_vaes(&dead, r.clone(), None).await, r);
    let untouched = fill_h3_vaes(&dead, r, None).await;
    assert_eq!(
        compile(&untouched, "x").unwrap_err(),
        "Video references need the MiniMax H3 video VAE"
    );
    let mut audio = request();
    audio["media"] = json!([{"type":"audio","file":"deas-inputs/v.wav","slot":0}]);
    audio.as_object_mut().unwrap().remove("audioVae");
    assert_eq!(
        compile(&fill_h3_vaes(&dead, audio, None).await, "x").unwrap_err(),
        "Audio references need the MiniMax H3 audio VAE"
    );
}

/// A RefMod needs the folders on disk, not a running backend: with the backend down the same H3 pair is
/// resolved from `vae/`, named the way this machine's backend lists them — the exact state that used to
/// answer "…need the MiniMax H3 video VAE".
#[tokio::test]
async fn a_stopped_backend_still_resolves_the_h3_vaes_from_the_model_folders() {
    let models = vae_library();
    let dead = crate::validate_base_url("http://127.0.0.1:9").unwrap();
    let mut r = request();
    r.as_object_mut().unwrap().remove("vae");
    r["audioVae"] = json!("");
    let filled = fill_h3_vaes(&dead, r, Some(models.path())).await;
    assert_eq!(
        filled["vae"],
        json!(native("Minimax/minimax_h3_video_vae_fp16.safetensors"))
    );
    assert_eq!(
        filled["audioVae"],
        json!(native("Minimax/minimax_h3_audio_vae_fp32.safetensors"))
    );
    assert!(compile(&filled, "x").is_ok());
}

/// An explicit choice is forwarded exactly as the app showed it. ComfyUI validates `vae_name` against its
/// own enum, which on Windows reads `Minimax\file`; the earlier rewrite to `/` passed `compile()` and then
/// failed that enum check, and the older strict gate refused the native id outright.
#[tokio::test]
async fn an_explicit_native_id_is_forwarded_unchanged() {
    let dead = crate::validate_base_url("http://127.0.0.1:9").unwrap();
    let mut r = request();
    r["vae"] = json!(r"Minimax\minimax_h3_video_vae_fp16.safetensors");
    r["audioVae"] = json!(r"Minimax\minimax_h3_audio_vae_fp32.safetensors");
    let filled = fill_h3_vaes(&dead, r, None).await;
    assert_eq!(
        filled["vae"],
        json!(r"Minimax\minimax_h3_video_vae_fp16.safetensors")
    );
    assert_eq!(
        filled["audioVae"],
        json!(r"Minimax\minimax_h3_audio_vae_fp32.safetensors")
    );
    assert_eq!(
        compile(&filled, "x").unwrap()["V"]["inputs"]["vae_name"],
        json!(r"Minimax\minimax_h3_video_vae_fp16.safetensors")
    );
}

/// The folders are read through the same category map that writes `deas-models.yaml`: `vae/` supplies VAEs,
/// a sidecar is not a model, and another category's file of the same name never joins.
#[test]
fn disk_vaes_lists_the_vae_folders_only() {
    let models = vae_library();
    assert_eq!(
        disk_vaes(models.path()),
        names(&[
            &native("Minimax/minimax_h3_audio_vae_fp32.safetensors"),
            &native("Minimax/minimax_h3_video_vae_fp16.safetensors"),
            "taeh3.safetensors",
        ])
    );
}

/// The backend's own list wins because the queued prompt is validated against it; the folder list is the
/// fallback, and a lane with neither source stays unresolved.
#[test]
fn the_backend_list_wins_and_the_folder_list_is_the_fallback() {
    let disk = disk_vaes(vae_library().path());
    assert_eq!(
        resolve_lane(&[], &disk, false),
        Some((
            "library",
            native("Minimax/minimax_h3_video_vae_fp16.safetensors")
        ))
    );
    assert_eq!(
        resolve_lane(
            &names(&["Other/h3_video_vae_bf16.safetensors"]),
            &disk,
            false
        ),
        Some(("backend", "Other/h3_video_vae_bf16.safetensors".to_owned()))
    );
    assert_eq!(resolve_lane(&[], &[], true), None);
}

/// A folder-path id in the form a ComfyUI on this machine lists: `/` in the tests, the platform separator
/// on disk, because `folder_paths` reports what the filesystem shows and the prompt is validated against it.
fn native(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// A real `vae/` folder for the resolver: the H3 pair, a preview decoder, a sidecar, and the same name in a
/// category that must not be read.
fn vae_library() -> tempfile::TempDir {
    let models = tempfile::tempdir().unwrap();
    for file in [
        "vae/Minimax/minimax_h3_video_vae_fp16.safetensors",
        "vae/Minimax/minimax_h3_audio_vae_fp32.safetensors",
        "vae/Minimax/minimax_h3_audio_vae_fp32.safetensors.deas.json",
        "vae/taeh3.safetensors",
        "loras/Minimax/minimax_h3_video_vae_fp16.safetensors",
    ] {
        let path = models.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
    }
    models
}

#[test]
fn rejects_unsafe_names_paths_and_empty_selections() {
    for bad in ["../x", "a/b", ".hidden", "trail.", " pad", "a:b", "x%y"] {
        let mut r = request();
        r["name"] = json!(bad);
        assert!(compile(&r, "x").is_err(), "{bad}");
    }
    let mut r = request();
    r["name"] = json!("");
    assert!(
        compile(&r, "x").is_ok(),
        "empty name = node picks a unique one"
    );
    r["conceptType"] = json!("lora");
    assert!(compile(&r, "x").is_err());
    let mut r = request();
    r["media"][0]["file"] = json!("/etc/passwd");
    assert!(
        compile(&r, "x").is_err(),
        "files must be this app's uploads"
    );
    let mut r = request();
    r["media"] = json!([]);
    r["refmods"] = json!([]);
    assert!(compile(&r, "x").is_err());
    let mut r = request();
    r["extra"] = json!(1);
    assert!(compile(&r, "x").is_err());
    let mut r = request();
    r["media"][0]["description"] = json!(7);
    assert!(compile(&r, "x").is_err());
}

#[test]
fn reads_the_saved_result_failures_and_interrupts_from_history() {
    let done = json!({"status":{"completed":true,"messages":[]},"outputs":{"refmod":{"dasiwa_refmod_export":[
        {"name":"hero","members":3,"counts":{"image":1,"video":1,"audio":1},"warnings":["Item 2: H3 frame grid kept 56/60 frames."],"message":"x"}]}}});
    assert_eq!(
        history_state(&done).unwrap(),
        json!({"state":"done","result":{"name":"hero","members":3,"counts":{"image":1,"video":1,"audio":1},"warnings":["Item 2: H3 frame grid kept 56/60 frames."]}})
    );
    let failed = json!({"status":{"status_str":"error","completed":false,"messages":[["execution_error",{"exception_message":"Connect the MiniMax H3 video VAE"}]]},"outputs":{}});
    assert_eq!(
        history_state(&failed).unwrap(),
        json!({"state":"failed","error":"Connect the MiniMax H3 video VAE"})
    );
    let interrupted = json!({"status":{"messages":[["execution_interrupted",{}]]},"outputs":{}});
    assert_eq!(history_state(&interrupted).unwrap()["state"], "cancelled");
    assert!(history_state(&json!({"status":{"completed":false},"outputs":{}})).is_none());
    let empty = json!({"status":{"completed":true},"outputs":{}});
    assert_eq!(history_state(&empty).unwrap()["state"], "failed");
    let forged =
        json!({"outputs":{"refmod":{"dasiwa_refmod_export":[{"name":"../x","members":1}]}}});
    assert_eq!(history_state(&forged).unwrap()["state"], "failed");
}

#[test]
fn queue_state_and_rejection_reason() {
    let id = "5f1c3c39-3a37-4c39-9d0d-2bb0e4d4f8a1";
    let queue = json!({"queue_running":[[1,id,{},{},[]]],"queue_pending":[[2,"other",{},{},[]]]});
    assert_eq!(queued_state(&queue, id), Some("running"));
    assert_eq!(queued_state(&queue, "other"), Some("queued"));
    assert_eq!(queued_state(&queue, "gone"), None);
    assert!(prompt_id(id) && !prompt_id("../../x"));
    let v = json!({"error":{"message":"Prompt outputs failed validation"},"node_errors":{"refmod":{"errors":[{"message":"Value not in list","details":"vae_name: 'x' not in []"}]}}});
    assert_eq!(
        rejection(&v),
        "Prompt outputs failed validation: vae_name: 'x' not in []"
    );
    assert_eq!(
        rejection(&json!({"error":{"message":"invalid prompt"}})),
        "invalid prompt"
    );
}

#[tokio::test]
async fn status_and_cancel_only_answer_for_prompts_this_app_queued() {
    let id = "5f1c3c39-3a37-4c39-9d0d-2bb0e4d4f8a1".to_string();
    let err = native_h3_refmod_status("http://127.0.0.1:9".into(), id)
        .await
        .unwrap_err();
    assert_eq!(err, "Unknown RefMod export");
}

#[test]
fn commands_are_registered_and_permitted() {
    let main = include_str!("main.rs");
    let permission: toml::Value = toml::from_str(include_str!("../permissions/api.toml")).unwrap();
    let jobs = permission["permission"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["identifier"].as_str() == Some("allow-native-diagnostic-jobs"))
        .unwrap();
    for command in [
        "native_h3_refmod_submit",
        "native_h3_refmod_status",
        "native_h3_refmod_cancel",
        "native_h3_refmod_contents",
        "native_h3_refmod_decode",
        "native_h3_refmod_decode_status",
        "native_h3_refmod_keep",
        "native_mimic_check",
        "native_mimic_figures",
        "native_mimic_marks",
        "native_mimic_save",
    ] {
        assert!(main.contains(&format!("deas::{command},")), "{command}");
        assert!(
            jobs["commands"]["allow"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c.as_str() == Some(command)),
            "{command}"
        );
    }
}

/// `cargo test --lib dump_refmod_graph -- --ignored --nocapture` prints the export graph for
/// `tools/validate_video_graphs.py` (node names, inputs and link types against the real checkout).
#[test]
#[ignore]
fn dump_refmod_graph() {
    println!(
        "{}",
        json!({"h3_refmod_export":compile(&request(), "probe").unwrap()})
    );
}

/// Live acceptance against a throwaway backend: `DEAS_REFMOD_PROBE=http://127.0.0.1:8199/ cargo test --lib
/// live_refmod_export -- --ignored --nocapture` with `deas-inputs/probe.png` in its input folder.
#[tokio::test]
#[ignore]
async fn live_refmod_export() {
    let base = std::env::var("DEAS_REFMOD_PROBE").unwrap();
    let request = json!({"name":format!("deas-probe-{}", uuid::Uuid::new_v4().simple()),"description":"probe","conceptType":"identity",
        "media":[{"type":"image","file":"deas-inputs/probe.png","slot":0,"description":"noise"}],"refmods":[],
        "vae":"MiniMaxH3/minimax_h3_video_vae_fp16.safetensors"});
    let id = refmod_submit_inner(base.clone(), request, None)
        .await
        .unwrap()["promptId"]
        .as_str()
        .unwrap()
        .to_owned();
    let started = std::time::Instant::now();
    loop {
        let state = native_h3_refmod_status(base.clone(), id.clone())
            .await
            .unwrap();
        if !["queued", "running"].contains(&state["state"].as_str().unwrap()) {
            println!("{state} after {:.1}s", started.elapsed().as_secs_f64());
            assert_eq!(state["state"], "done");
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// A job of a few milliseconds ends between the history and the queue question; its error must not get lost as "missing".
#[tokio::test]
async fn a_job_that_ends_between_the_two_questions_is_not_missing() {
    const ID: &str = "7a1c3c39-3a37-4c39-9d0d-2bb0e4d4f8a2";
    let asked = Arc::new(AtomicUsize::new(0));
    let (base, task) = crate::jobs::tests::server(move |path, _| {
        let body = if path.starts_with("POST /comfy/prompt ") {
            json!({"prompt_id":ID})
        } else if path.contains("/history/") {
            if asked.fetch_add(1, Ordering::SeqCst) == 0 {
                json!({})
            } else {
                json!({(ID):{"status":{"messages":[["execution_error",{"exception_message":"already exists"}]]}}})
            }
        } else {
            json!({"queue_running":[],"queue_pending":[]})
        };
        (200, body.to_string())
    })
    .await;
    refmod_submit_inner(base.clone(), request(), None)
        .await
        .unwrap();
    assert_eq!(
        native_h3_refmod_status(base.clone(), ID.into())
            .await
            .unwrap(),
        json!({"state":"failed","error":"already exists"})
    );
    let url = crate::validate_base_url(&base).unwrap();
    SUBMITTED.lock().unwrap().retain(|entry| entry.base != url);
    task.abort();
}
