use super::*;
#[path = "jobs_cancel_tests.rs"]
mod cancel_tests;
#[path = "jobs_model_tests.rs"]
mod model_tests;
#[path = "jobs_observer_tests.rs"]
mod observer_tests;

#[test]
fn oversized_references_name_both_sizes_instead_of_a_bare_413() {
    let error = too_large_error(312 << 20, Some(100 << 20));
    assert!(error.contains("UPLOAD_TOO_LARGE"), "{error}");
    assert!(
        error.contains("312 MiB") && error.contains("100 MiB"),
        "{error}"
    );
    // An endpoint that does not publish /features keeps ComfyUI's stock ceiling in the message.
    assert!(too_large_error(312 << 20, None).contains("at most its declared limit"));
    assert!(!error.contains('/'), "no path reaches the message: {error}");
}

#[test]
fn a_published_ceiling_is_read_in_whatever_form_the_backend_sends_it() {
    // The owned backend is started with `--max-upload-size 528` and ComfyUI parses that flag as a float,
    // so `/features` answers `553648128.0`; an untouched backend answers the integer `104857600`.
    assert_eq!(
        published_upload_cap(&json!({"max_upload_size": 553_648_128.0})),
        Some(553_648_128),
        "the float form must not throw a working ceiling away"
    );
    assert_eq!(
        published_upload_cap(&json!({"max_upload_size": 104_857_600})),
        Some(104_857_600)
    );
    for unusable in [
        json!({}),
        json!({"max_upload_size": 0}),
        json!({"max_upload_size": -1}),
        json!({"max_upload_size": null}),
        json!({"max_upload_size": "100 MB"}),
    ] {
        assert_eq!(published_upload_cap(&unusable), None, "{unusable}");
    }
}

#[tokio::test]
async fn an_oversized_reference_is_refused_before_its_body_is_uploaded() {
    // Issue #92: ComfyUI's aiohttp layer answers 413 for any body above `--max-upload-size` (100 MiB by
    // default). A reference that cannot fit the stock law asks the backend its real ceiling first, so the
    // refusal names both sizes and the doomed body is never uploaded.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("previous-product.mp4");
    std::fs::write(&file, b"\0\0\0\x18ftypisom").unwrap();
    // Sparse on purpose: the size law has to refuse before a single byte is read.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(130 << 20)
        .unwrap();
    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = requests.clone();
    let (base, task) = server(move |path, _| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if path.starts_with("GET ") {
            // The float form an owned backend started with `--max-upload-size 1` really answers.
            return (200, json!({"max_upload_size": 1_048_576.0}).to_string());
        }
        (200, "{}".to_string())
    })
    .await;
    let error = upload_input(&base, file.to_str().unwrap(), true)
        .await
        .unwrap_err();
    assert!(error.starts_with("UPLOAD_TOO_LARGE"), "{error}");
    assert!(
        error.contains("130 MiB") && error.contains("at most 1 MiB"),
        "{error}"
    );
    assert_eq!(
        requests.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "only the capability probe, never the file body"
    );
    task.abort();
    // An endpoint that publishes no `/features` keeps ComfyUI's stock 100 MB law.
    let error = upload_input("http://127.0.0.1:1/", file.to_str().unwrap(), true)
        .await
        .unwrap_err();
    assert!(
        error.contains("130 MiB") && error.contains("at most 100 MiB"),
        "{error}"
    );
    // A backend whose published ceiling fits the file uploads it: the pre-flight must not refuse what the
    // backend accepts, so the failure that follows is the fixture's upload answer, never the size law.
    let (generous, task) = server(move |path, _| {
        if path.starts_with("GET ") {
            return (200, json!({"max_upload_size": 553_648_128.0}).to_string());
        }
        (200, "{}".to_string())
    })
    .await;
    let error = upload_input(&generous, file.to_str().unwrap(), true)
        .await
        .unwrap_err();
    assert!(
        !error.starts_with("UPLOAD_TOO_LARGE"),
        "a 130 MiB reference fits a 528 MiB backend: {error}"
    );
    task.abort();
}

#[tokio::test]
async fn watch_completion_sends_close_frame() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        socket
            .send(Message::Text(
                json!({"type":"execution_start","data":{"prompt_id":PROMPT_ID}})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        socket
            .send(Message::Text(
                json!({"type":"execution_success","data":{"prompt_id":PROMPT_ID}})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        assert!(
            matches!(socket.next().await, Some(Ok(Message::Close(_)))),
            "completion must send a WebSocket Close, not reset TCP"
        );
        socket.flush().await.unwrap();
    });
    let live: Arc<Mutex<Live>> = Arc::default();
    let completed = live.lock().unwrap().observer.completion();
    watch(&base, "test-client", live.clone()).await;
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    observer_tests::finished(completed).await;
}

#[tokio::test]
async fn watch_ignores_foreign_completion_and_progress_but_answers_pings() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let live: Arc<Mutex<Live>> = Arc::default();
    let observed = live.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        for event in [
            json!({"type":"execution_interrupted","data":{"prompt_id":"foreign"}}),
            json!({"type":"execution_start","data":{"prompt_id":PROMPT_ID}}),
            json!({"type":"execution_start","data":{"prompt_id":"foreign"}}),
            json!({"type":"progress","data":{"value":1,"max":10}}),
            json!({"type":"progress","data":{"prompt_id":PROMPT_ID,"value":2,"max":10}}),
            json!({"type":"progress","data":{"prompt_id":"foreign","value":99,"max":100}}),
            json!({"type":"execution_success","data":{"prompt_id":"foreign"}}),
            json!({"type":"execution_error","data":{"prompt_id":"foreign"}}),
            json!({"type":"execution_interrupted","data":{"prompt_id":"foreign"}}),
            json!({"type":"execution_success","data":{}}),
        ] {
            socket
                .send(Message::Text(event.to_string().into()))
                .await
                .unwrap();
        }
        socket
            .send(Message::Binary(
                [0, 0, 0, 1, 0, 0, 0, 1, 0xff, 0xd8, 0xff].to_vec().into(),
            ))
            .await
            .unwrap();
        socket
            .send(Message::Ping(b"heartbeat".to_vec().into()))
            .await
            .unwrap();
        assert_eq!(
            socket.next().await.unwrap().unwrap(),
            Message::Pong(b"heartbeat".to_vec().into())
        );
        {
            let live = observed.lock().unwrap();
            assert_eq!((live.value, live.max), (2, 10));
            assert!(live
                .preview
                .as_ref()
                .unwrap()
                .starts_with("data:image/jpeg;base64,"));
        }
        socket
            .send(Message::Text(
                json!({"type":"execution_success","data":{"prompt_id":PROMPT_ID}})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
        socket.flush().await.unwrap();
    });
    let completed = live.lock().unwrap().observer.completion();
    watch(&base, "test-client", live.clone()).await;
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    observer_tests::finished(completed).await;
}

#[tokio::test]
async fn watch_close_wait_is_bounded_without_holding_live_mutex() {
    use futures_util::{SinkExt, StreamExt};
    use tokio::io::AsyncReadExt;
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let live: Arc<Mutex<Live>> = Arc::default();
    let observed = live.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        for kind in ["execution_start", "execution_error"] {
            socket
                .send(Message::Text(
                    json!({"type":kind,"data":{"prompt_id":PROMPT_ID}})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
        }
        assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
        assert!(
            observed.try_lock().is_ok(),
            "close wait must not hold the live-view mutex"
        );
        // Deliberately do not flush the automatic close reply; read TCP directly.
        let mut byte = [0];
        assert!(
            tokio::time::timeout(Duration::from_millis(50), socket.get_mut().read(&mut byte))
                .await
                .is_err(),
            "client should wait for the peer close reply"
        );
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), socket.get_mut().read(&mut byte))
                .await
                .unwrap()
                .unwrap(),
            0
        );
    });
    let completed = live.lock().unwrap().observer.completion();
    watch(&base, "test-client", live.clone()).await;
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    observer_tests::finished(completed).await;
}

#[tokio::test]
async fn watch_answers_peer_close() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        socket.send(Message::Close(None)).await.unwrap();
        assert!(matches!(socket.next().await, Some(Ok(Message::Close(_)))));
    });
    let live: Arc<Mutex<Live>> = Arc::default();
    let completed = live.lock().unwrap().observer.completion();
    watch(&base, "test-client", live.clone()).await;
    tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    observer_tests::finished(completed).await;
}

fn prepared_video() -> Value {
    json!({"kind":"video","filename":"folder/日本 clip.mp4","clip_id":"a".repeat(64),
        "sha256":"b".repeat(64),"width":1920,"height":1080,"fps":29.97,"seconds":12.5,
        "has_audio":true,"prompt":"secret-prompt","output_path":"secret-host-path","frames":999})
}

#[tokio::test]
async fn h3_video_prepare_posts_only_filename_and_returns_sanitized_source() {
    let (base, task) = server(|path, body| {
        assert_eq!(path, "POST /comfy/df_h3_continuity/video HTTP/1.1");
        assert_eq!(body, json!({"filename":"folder/日本 clip.mp4"}));
        (200, prepared_video().to_string())
    })
    .await;
    let value = native_h3_video_prepare(base, "folder/日本 clip.mp4".into())
        .await
        .unwrap();
    assert_eq!(
        value,
        json!({"sourceId":"a".repeat(64),"filename":"folder/日本 clip.mp4",
        "sha256":"b".repeat(64),"width":1920,"height":1080,"fps":29.97,"seconds":12.5,"hasAudio":true})
    );
    task.abort();
}

#[tokio::test]
async fn h3_session_imported_video_metadata_identifies_backend_parent_without_leaks() {
    let imported = json!({"clip_id":"backend-chosen-parent","frames":124,"width":640,"height":352,
        "mode_family":"fl2va","provenance":{"kind":"imported_video","source_video_id":"a".repeat(64),
        "filename":"secret-input.mp4","sha256":"b".repeat(64)},"output_path":"secret-host"});
    let mut entries = vec![
        imported.clone(),
        json!({"clip_id":"extension","parent_id":"backend-chosen-parent","frames":243}),
    ];
    for (key, value) in [
        ("source_video_id", json!("A".repeat(64))),
        ("kind", json!("generated")),
    ] {
        let mut bad = imported.clone();
        bad["provenance"][key] = value;
        entries.push(bad);
    }
    for (key, value) in [
        ("width", json!(0)),
        ("height", json!(65537)),
        ("mode_family", json!("T2VA")),
    ] {
        let mut bad = imported.clone();
        bad[key] = value;
        entries.push(bad);
    }
    let mut nested = imported.clone();
    nested.as_object_mut().unwrap().remove("provenance");
    nested["metadata"] = json!({"provenance":imported["provenance"]});
    entries.push(nested);
    let mut refmode = imported;
    refmode["mode_family"] = json!("ref2va");
    entries.push(refmode);
    let (base, task) = server(move |_, _| (200, json!({"clips":entries}).to_string())).await;
    let value = native_h3_session(base, "imports".into()).await.unwrap();
    assert_eq!(
        value["clips"][0]["importedVideo"],
        json!({"sourceId":"a".repeat(64),"width":640,"height":352,"modeFamily":"fl2va"})
    );
    assert_eq!(value["clips"][1]["parent"], "backend-chosen-parent");
    // A row still carries the family its checkpoint was made in when its provenance is rejected (issue #87): the chain
    // guard needs it to keep the mode. A malformed family is dropped, and the row keeps the older five-key shape.
    let rows = value["clips"].as_array().unwrap().clone();
    for clip in &rows[1..8] {
        assert!(clip.get("importedVideo").is_none());
        assert_eq!(
            clip.as_object().unwrap().len(),
            // Width and height ride together, only when both are usable (*Refine a saved clip* names the clip with them).
            5 + usize::from(!clip["modeFamily"].is_null())
                + 2 * usize::from(!clip["width"].is_null())
        );
    }
    assert!(rows[1]["modeFamily"].is_null()); // the extension clip reported no family
    assert!(rows[6]["modeFamily"].is_null()); // "T2VA" is not a continuity family
    for clip in [&rows[2], &rows[3], &rows[4], &rows[5], &rows[7]] {
        assert_eq!(clip["modeFamily"], "fl2va");
    }
    assert_eq!(value["clips"][8]["importedVideo"]["modeFamily"], "ref2va");
    assert_eq!(value["clips"][8]["modeFamily"], "ref2va");
    assert!(!value.to_string().contains("secret-"));
    task.abort();
}

#[tokio::test]
async fn h3_video_prepare_rejects_unsafe_inputs_before_network() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let mut invalid: Vec<String> = [
        "",
        "/abs.mp4",
        "C:/video.mp4",
        "C:video.mp4",
        "a\\b.mp4",
        "//server/video",
        "../a.mp4",
        "a/../b.mp4",
        "a/./b.mp4",
        "a//b.mp4",
        "a/",
        "a\0.mp4",
        "a\n.mp4",
        "a\u{7f}.mp4",
        "a\u{85}.mp4",
        "a.mp4 [output]",
        "a.mp4 [temp]",
        "a.mp4 [output] ",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    invalid.push("a".repeat(4097));
    for filename in invalid {
        assert_eq!(
            native_h3_video_prepare(base.clone(), filename)
                .await
                .unwrap_err(),
            "Invalid input-relative video filename"
        );
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );
    assert_eq!(
        native_h3_video_prepare(
            "http://secret-user:secret-pass@private.invalid/?secret-token".into(),
            "video.mp4".into()
        )
        .await
        .unwrap_err(),
        "Backend URL must not contain credentials, a query, or a fragment"
    );
}

#[tokio::test]
async fn h3_video_prepare_rejects_tampered_fields_http_redirects_and_oversize_with_safe_logs() {
    for key in [
        "filename",
        "kind",
        "clip_id",
        "sha256",
        "width",
        "height",
        "fps",
        "seconds",
        "has_audio",
    ] {
        let mut missing = prepared_video();
        missing.as_object_mut().unwrap().remove(key);
        let mut cases = vec![missing];
        let invalid = match key {
            "filename" => vec![json!("secret-other.mp4")],
            "kind" => vec![json!("image")],
            "clip_id" | "sha256" => vec![
                json!("a".repeat(63)),
                json!("a".repeat(65)),
                json!("A".repeat(64)),
                json!("g".repeat(64)),
            ],
            "width" | "height" => {
                vec![json!(0), json!(-1), json!(65537), json!(1.5), json!("1920")]
            }
            "fps" | "seconds" => vec![json!(0), json!(-1), json!("NaN"), Value::Null],
            _ => vec![json!(1), json!("true")],
        };
        for bad in invalid {
            let mut v = prepared_video();
            v[key] = bad;
            cases.push(v);
        }
        for v in cases {
            let (base, task) = server(move |_, _| (200, v.to_string())).await;
            assert_eq!(
                native_h3_video_prepare(base, "folder/日本 clip.mp4".into())
                    .await
                    .unwrap_err(),
                "Malformed video preparation response",
                "{key}"
            );
            task.abort();
        }
    }
    let mut bodies = vec![
        (302, "{}".into()),
        (307, "{}".into()),
        (500, json!({"error":"secret-body secret-token"}).to_string()),
        (200, "secret-invalid-json".into()),
        (200, "x".repeat(RESPONSE_LIMIT + 1)),
    ];
    for literal in ["NaN", "Infinity", "1e999"] {
        bodies.push((200, prepared_video().to_string().replace("29.97", literal)));
    }
    for (status, body) in bodies {
        let (base, task) = server(move |_, _| (status, body.clone())).await;
        let error = native_h3_video_prepare(base, "folder/日本 clip.mp4".into())
            .await
            .unwrap_err();
        assert!(
            !error.contains("secret-") && !error.contains("日本") && !error.contains("http://")
        );
        if status == 302 || status == 307 {
            assert!(error.contains("redirects forbidden"));
        }
        task.abort();
    }
    let reports: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("ERROR: H3 continuity video-prepare:"))
        .collect();
    // The concurrent byte-cap test may evict throttled diagnostics; inspect only retained reports.
    assert!(
        reports.len() <= 2,
        "fixed fifth slot must bound all repeated failures"
    );
    for entry in reports {
        assert_eq!(entry.source, crate::logs::Source::Deas);
        for secret in ["secret-", "private.invalid", "日本", "http://", "session="] {
            assert!(!entry.text.contains(secret));
        }
    }
}

#[tokio::test]
async fn h3_video_prepare_accepts_maximum_path_and_edges_and_silent_video() {
    let filename = "a".repeat(4096);
    let expected = filename.clone();
    let (base, task) = server(move |_, body| {
        assert_eq!(body, json!({"filename":expected}));
        let mut v = prepared_video();
        v["filename"] = json!(expected);
        v["width"] = json!(65536);
        v["height"] = json!(1);
        v["has_audio"] = json!(false);
        (200, v.to_string())
    })
    .await;
    let result = native_h3_video_prepare(base, filename).await.unwrap();
    assert_eq!(result["width"], 65536);
    assert_eq!(result["hasAudio"], false);
    task.abort();
}

#[tokio::test]
async fn h3_video_prepare_bounds_chunked_bodies_and_hides_transport_errors() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = vec![];
        loop {
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            assert!(n > 0);
            request.extend_from_slice(&buf[..n]);
            if request.windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
            .await
            .unwrap();
        let body = "x".repeat(RESPONSE_LIMIT + 1);
        let _ = socket
            .write_all(format!("{:x}\r\n{body}\r\n0\r\n\r\n", body.len()).as_bytes())
            .await;
    });
    assert_eq!(
        native_h3_video_prepare(base, "secret-video.mp4".into())
            .await
            .unwrap_err(),
        "Native job response size limit exceeded"
    );
    task.await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/secret-endpoint/", listener.local_addr().unwrap());
    drop(listener);
    assert_eq!(
        native_h3_video_prepare(base, "secret-video.mp4".into())
            .await
            .unwrap_err(),
        "Native job request failed; execution may be unknown"
    );
}

#[test]
fn h3_video_prepare_is_exported_and_uses_existing_local_permission() {
    let main = include_str!("main.rs");
    assert!(main.contains("deas::native_h3_video_prepare,"));
    let permission: toml::Value = toml::from_str(include_str!("../permissions/api.toml")).unwrap();
    let jobs = permission["permission"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["identifier"].as_str() == Some("allow-native-diagnostic-jobs"))
        .unwrap();
    assert!(jobs["commands"]["allow"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c.as_str() == Some("native_h3_video_prepare")));
    let capability: Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    assert_eq!(capability["local"], true);
    assert_eq!(capability["windows"], json!(["main"]));
    assert!(capability["permissions"]
        .as_array()
        .unwrap()
        .contains(&json!("allow-native-diagnostic-jobs")));
    let _ = crate::native_h3_video_prepare;
}

#[test]
fn wildcard_plugin_keeps_base_prompts_and_rule_snapshot() {
    let mut i = intent();
    i["wildcard"] = json!({"style":"Booru","seed":7,"reroll":3,"token_budget":200,"auto_reroll":true,"selection_state":{"Art/Light/wildcards":{"enabled":true,"weight":1.2}}});
    let graph = compile(&i).unwrap();
    assert_eq!(
        graph["WP"]["class_type"],
        "DaSiWa_WildcardPresetPromptBuilder"
    );
    assert_eq!(graph["WP"]["inputs"]["positive_input"], i["positivePrompt"]);
    assert_eq!(graph["WP"]["inputs"]["negative_input"], i["negativePrompt"]);
    assert_eq!(graph["WP"]["inputs"]["auto_reroll"], true);
    assert_eq!(
        serde_json::from_str::<Value>(graph["WP"]["inputs"]["selection_state"].as_str().unwrap())
            .unwrap(),
        i["wildcard"]["selection_state"]
    );
    assert_eq!(graph["2"]["inputs"]["text"], json!(["WP", 0]));
    assert_eq!(graph["3"]["inputs"]["text"], json!(["WP", 1]));
    let mut saved = graph.clone();
    civitai_saver(
        &mut saved,
        &json!(["DaSiWa_MetadataConfig", "DaSiWa_MetadataImageSaver"]),
        &json!({}),
    );
    assert_eq!(saved["M"]["inputs"]["text_positive"], json!(["WP", 0]));
    assert_eq!(saved["M"]["inputs"]["text_negative"], json!(["WP", 1]));
    for patch in [
        json!({"seed":-1}),
        json!({"seed":4294967296_u64}),
        json!({"reroll":2147483648_u64}),
        json!({"style":"other"}),
        json!({"token_budget":0}),
        json!({"auto_reroll":"yes"}),
        json!({"selection_state":[]}),
        json!({"extra":true}),
    ] {
        let mut bad = i.clone();
        for (k, v) in patch.as_object().unwrap() {
            bad["wildcard"][k] = v.clone();
        }
        assert!(compile(&bad).unwrap_err().contains("wildcard"));
    }
}

#[test]
fn wildcard_seed_is_recorded_and_bounded() {
    let mut i = intent();
    i["wildcardSeed"] = json!(2_147_483_647_u64);
    let graph = compile(&i).unwrap();
    assert_eq!(graph["2"]["inputs"]["text"], i["positivePrompt"]);
    for bad in [json!(-1), json!(4_294_967_296_u64), json!("7"), json!(null)] {
        let mut rejected = i.clone();
        rejected["wildcardSeed"] = bad.clone();
        assert!(
            compile(&rejected).unwrap_err().contains("wildcardSeed"),
            "{bad}"
        );
    }
}

pub(super) fn intent() -> Value {
    json!({"recipeId":"checkpoint-text-to-image-diagnostic","version":1,
        "positivePrompt":"a cat", "negativePrompt":"", "checkpoint":"sd/model.safetensors",
        "seed":123,"width":512,"height":768,"steps":20,"cfg":7,
        "sampler":"euler","scheduler":"normal","outputPrefix":"DEAS_test"})
}

#[test]
fn backend_listed_samplers_and_schedulers_compile_verbatim() {
    let mut i = intent();
    for (sampler, scheduler) in [("res_2s", "beta57"), ("res_multistep", "sgm_uniform")] {
        i["sampler"] = json!(sampler);
        i["scheduler"] = json!(scheduler);
        let graph = compile(&i).unwrap();
        assert_eq!(graph["5"]["inputs"]["sampler_name"], sampler);
        assert_eq!(graph["5"]["inputs"]["scheduler"], scheduler);
    }
    i["scheduler"] = json!("beta57;rm");
    assert!(compile(&i).unwrap_err().contains("sampler or scheduler"));
}

#[test]
fn windows_model_identifiers_survive_compilation_without_relaxing_input_paths() {
    let mut i = intent();
    i["checkpoint"] = json!(r"SDXL\日本語 model.safetensors");
    i["loras"] = json!([{"name":r"styles\detail.safetensors","strength":0.5}]);
    let graph = compile(&i).unwrap();
    assert_eq!(graph["1"]["inputs"]["ckpt_name"], i["checkpoint"]);
    assert!(graph
        .as_object()
        .unwrap()
        .values()
        .any(|n| n["inputs"]["lora_name"] == i["loras"][0]["name"]));
    for bad in [
        r"..\model.safetensors",
        r"a\..\model.safetensors",
        r"a/..\model.safetensors",
        r"\model.safetensors",
        r"C:\model.safetensors",
        r"a\\model.safetensors",
    ] {
        i["checkpoint"] = json!(bad);
        assert!(compile(&i).is_err(), "{bad}");
    }
    i["checkpoint"] = json!(r"SDXL\model.safetensors");
    i["inputImage"] = json!(r"deas-inputs\image.png");
    i["denoise"] = json!(0.5);
    assert!(compile(&i).is_err());
}

#[test]
fn windows_output_subfolders_are_normalized_and_cannot_escape() {
    let entry = |folder: &str| json!({"outputs":{"7":{"images":[{"filename":"image.png","subfolder":folder,"type":"output"}]}}});
    // Stored with `/` like the relocation repair; history validation and availability split on `/` only.
    assert_eq!(
        outputs(&entry(r"raw\image\2026-10-26")).unwrap()[0]["subfolder"],
        "raw/image/2026-10-26"
    );
    for bad in [
        r"..\secret",
        r"raw/..\secret",
        r"\root",
        r"C:\root",
        r"\\host\share",
        r"raw\\image",
    ] {
        assert!(outputs(&entry(bad)).is_err(), "{bad}");
    }
}

#[test]
fn output_naming_paths_are_bounded_relative_and_safe_on_windows() {
    let mut i = intent();
    i["outputPrefix"] = json!("image/2026_10_18/12-34-56-123-My_Model");
    let graph = compile(&i).unwrap();
    assert_eq!(graph["7"]["inputs"]["filename_prefix"], i["outputPrefix"]);
    for bad in [
        "", "../out", "/out", "a//b", "a/./b", "a/../b", "a\\b", "a:b", "a\n", "a/%seed%", "CON",
        "aux.png", "a/NUL", "a/name.",
    ] {
        i["outputPrefix"] = json!(bad);
        assert!(compile(&i).is_err(), "{bad:?}");
    }
    for bad in ["x".repeat(181), vec!["x".repeat(170); 3].join("/") + "/x"] {
        i["outputPrefix"] = json!(bad);
        assert!(compile(&i).is_err());
    }
}

use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PROMPT_ID: &str = "cd5936d0-9f0f-4b82-8cda-b01c241bc669";

#[tokio::test]
async fn wildcard_library_is_bounded_read_only_and_preserves_category_order() {
    let raw = r#"{"categories":{"Z first":[],"A second":[]}}"#;
    let (base, task) = server(move |path, _| {
        assert_eq!(
            path,
            "GET /comfy/dasiwa/wildcard-preset-prompt-builder/library HTTP/1.1"
        );
        (200, raw.to_owned())
    })
    .await;
    assert_eq!(
        crate::wildcard::native_wildcard_library(base)
            .await
            .unwrap(),
        raw
    );
    task.abort();
    for (status, body) in [
        (302, "{}".to_owned()),
        (404, "{}".to_owned()),
        (200, "{\"categories\":[]}".to_owned()),
        (200, "x".repeat(2 * 1024 * 1024 + 1)),
    ] {
        let (base, task) = server(move |_, _| (status, body.clone())).await;
        assert!(crate::wildcard::native_wildcard_library(base)
            .await
            .is_err());
        task.abort();
    }
}

#[tokio::test]
async fn a_big_queue_of_other_workflows_does_not_hide_our_job() {
    // Somebody else's workflow waits in the same ComfyUI (Comfy tab); its queue answer repeats it.
    let mut ours = vec![];
    let (base, task) = server(move |path, body| match path.as_str() {
        "GET /comfy/object_info HTTP/1.1" => (200, nodes().to_string()),
        "POST /comfy/prompt HTTP/1.1" => {
            let id = uuid::Uuid::new_v4().to_string();
            ours.push(json!([1, id, body["prompt"], {"client_id": body["client_id"]}, ["7"]]));
            (
                200,
                json!({"prompt_id": id, "number": 1, "node_errors": {}}).to_string(),
            )
        }
        "GET /comfy/queue HTTP/1.1" => {
            let big = json!([2, "other", {"1": {"text": "x".repeat(2 * 1024 * 1024)}}, {}, ["1"]]);
            (
                200,
                json!({"queue_running": ours, "queue_pending": [big]}).to_string(),
            )
        }
        _ => (200, "{}".into()),
    })
    .await;
    let jobs = Jobs::default();
    jobs.workbench_run(base, intent(), true, 0, None)
        .await
        .unwrap();
    let job = &jobs.workbench_poll().await.unwrap()["jobs"][0];
    task.abort();
    assert_eq!(job["state"], "running", "{}", job["error"]);
}

#[tokio::test]
async fn wildcard_prepare_requires_original_plugin_without_submitting() {
    for installed in [false, true] {
        let (base, task) = server(move |path, _| {
            assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
            let mut n = nodes();
            if installed {
                n[crate::wildcard::NODE] = json!({});
            }
            (200, n.to_string())
        })
        .await;
        let mut i = intent();
        i["wildcard"] = json!({"style":"Booru","seed":0,"reroll":0,"token_budget":200,"auto_reroll":true,"selection_state":{}});
        let result = Jobs::default().prepare(base, i).await;
        if installed {
            assert_eq!(
                result.unwrap()["graph"]["WP"]["class_type"],
                crate::wildcard::NODE
            );
        } else {
            let error = result.unwrap_err();
            assert!(error.contains(crate::wildcard::NODE), "{error}");
        }
        task.abort();
    }
}

fn sam3_video_intent() -> Value {
    json!({"recipeId":"sam3-video-mask","version":1,"checkpoint":"sam3.1.safetensors","sourceVideo":"source.mp4","outputPrefix":"DEAS/mask-video","threshold":0.5,"maxObjects":4,"detectInterval":1,"startSeconds":0,"durationSeconds":1})
}
fn sam3_video_nodes() -> Value {
    let mut n = nodes();
    for node in compile(&sam3_video_intent())
        .unwrap()
        .as_object()
        .unwrap()
        .values()
    {
        let name = node["class_type"].as_str().unwrap();
        if n.get(name).is_none() {
            n[name] = json!({});
        }
    }
    n["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"] = json!([["sam3.1.safetensors"]]);
    n["LoadVideo"] = json!({"input":{"required":{"file":["COMBO",{"options":["source.mp4"]}]}}});
    n["DEAS_SAM3VideoWindow"] = json!({"output":["VIDEO"],"input":{"required":{
        "video":["VIDEO"],"model":["MODEL"],"start_seconds":["FLOAT"],"duration_seconds":["FLOAT"],"max_objects":["INT",{"min":1,"max":64}]}}});
    n
}
#[tokio::test]
async fn sam3_video_prepare_requires_every_emitted_node_source_checkpoint_and_adapter_abi() {
    let graph = compile(&sam3_video_intent()).unwrap();
    let mut scenarios = vec![
        "ok".to_owned(),
        "checkpoint".into(),
        "source".into(),
        "adapter-abi".into(),
    ];
    scenarios.extend(
        graph
            .as_object()
            .unwrap()
            .values()
            .map(|n| n["class_type"].as_str().unwrap().to_owned()),
    );
    for scenario in scenarios {
        let case = scenario.clone();
        let (base, task) = server(move |path, _| {
            assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
            let mut n = sam3_video_nodes();
            match case.as_str() {
                "ok" => {}
                "checkpoint" => {
                    n["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"] =
                        json!([["other.safetensors"]])
                }
                "source" => {
                    n["LoadVideo"]["input"]["required"]["file"] = json!(["COMBO",{"options":[]}])
                }
                "adapter-abi" => n["DEAS_SAM3VideoWindow"]["output"] = json!(["IMAGE"]),
                name => {
                    n.as_object_mut().unwrap().remove(name);
                }
            }
            (200, n.to_string())
        })
        .await;
        let result = Jobs::default().prepare(base, sam3_video_intent()).await;
        if scenario == "ok" {
            assert_eq!(result.unwrap()["graph"], graph);
        } else {
            assert!(result.is_err(), "unsupported {scenario} admitted");
        }
        task.abort();
    }
}
#[tokio::test]
async fn sam3_shot_prepare_requires_optional_node_only_when_enabled_and_checks_abi() {
    let schema = json!({"output":["MASK"],"input":{"required":{
        "images":["IMAGE"],"model":["MODEL"],"conditioning":["CONDITIONING"],
        "detection_threshold":["FLOAT",{"min":0.0,"max":1.0}],
        "max_objects":["INT",{"min":1,"max":64}],
        "detect_interval":["INT",{"min":1,"max":2147483647}],
        "scene_threshold":["FLOAT",{"min":5e-324,"max":1.0,"default":0.3}]}}});
    for enabled in [false, true] {
        for mutation in ["ok", "absent", "output", "field", "extra", "range"] {
            let mut n = sam3_video_nodes();
            n["DEAS_SAM3ShotMask"] = schema.clone();
            match mutation {
                "absent" => {
                    n.as_object_mut().unwrap().remove("DEAS_SAM3ShotMask");
                }
                "output" => n["DEAS_SAM3ShotMask"]["output"] = json!(["IMAGE"]),
                "field" => {
                    n["DEAS_SAM3ShotMask"]["input"]["required"]["conditioning"] = json!(["STRING"])
                }
                "extra" => n["DEAS_SAM3ShotMask"]["input"]["required"]["unknown"] = json!(["INT"]),
                "range" => {
                    n["DEAS_SAM3ShotMask"]["input"]["required"]["max_objects"][1]["max"] = json!(4)
                }
                _ => {}
            }
            let (base, task) = server(move |_, _| (200, n.to_string())).await;
            let mut i = sam3_video_intent();
            if enabled {
                i["sceneThreshold"] = json!(0.3);
            }
            let result = Jobs::default().prepare(base, i).await;
            assert_eq!(
                result.is_ok(),
                !enabled || mutation == "ok",
                "{enabled} {mutation}: {result:?}"
            );
            task.abort();
        }
    }
}
#[tokio::test]
async fn sam3_video_workbench_correlates_indexed_mask_video_and_excludes_generation_history() {
    let expected = compile(&sam3_video_intent()).unwrap();
    let mut tuple = Value::Null;
    let (base,task)=server(move |path,body|match path.as_str(){
        "GET /comfy/object_info HTTP/1.1"=>(200,sam3_video_nodes().to_string()),
        "POST /comfy/prompt HTTP/1.1"=>{
            assert_eq!(body["prompt"],expected);
            tuple=json!([1,PROMPT_ID,body["prompt"],{"client_id":body["client_id"]},["7"]]);
            (200,json!({"prompt_id":PROMPT_ID,"number":1,"node_errors":{}}).to_string())
        },
        p if p==format!("GET /comfy/history/{PROMPT_ID} HTTP/1.1")=>(200,json!({PROMPT_ID:{"prompt":tuple,"outputs":{"2":{"images":[{"filename":"source.mp4","subfolder":"","type":"input"}]},"7":{"images":[{"filename":"mask.mp4","subfolder":"DEAS","type":"output"}],"animated":[true]}},"status":{"completed":true,"status_str":"success","messages":[]}}}).to_string()),
        _=>panic!("unexpected SAM video request {path}")
    }).await;
    let jobs = Jobs::default();
    jobs.workbench_run(base, sam3_video_intent(), true, 0, None)
        .await
        .unwrap();
    let status = jobs.workbench_poll().await.unwrap();
    assert_eq!(status["jobs"][0]["state"], "succeeded", "{status}");
    assert_eq!(
        status["jobs"][0]["outputs"],
        json!([{"filename":"mask.mp4","subfolder":"DEAS","type":"output","format":"video/mp4","role":"mask-preview"}])
    );
    assert_eq!(
        serde_json::to_value(jobs.3.view()).unwrap()["records"],
        json!([])
    );
    let id = status["jobs"][0]["id"].as_str().unwrap().to_owned();
    let held = jobs.workbench_job(&id).unwrap().unwrap();
    assert!(held
        .output(id, 0)
        .await
        .err()
        .unwrap()
        .contains("Auto Refine"));
    task.abort();
}
#[test]
fn sam3_video_output_rejects_nonvideo_foreign_and_multiple_products() {
    let graph = compile(&sam3_video_intent()).unwrap();
    for descriptors in [
        json!([{"filename":"mask.png","subfolder":"","type":"output"}]),
        json!([{"filename":"mask.mp4","subfolder":"../private","type":"output"}]),
        json!([{"filename":"mask.mp4","subfolder":"","type":"temp"}]),
        json!([{"filename":"a.mp4","subfolder":"","type":"output"},{"filename":"b.mp4","subfolder":"","type":"output"}]),
    ] {
        assert!(job_outputs(&json!({"outputs":{"7":{"images":descriptors}}}), &graph).is_err());
    }
}

#[tokio::test]
async fn sam3_prepare_checks_only_emitted_nodes_explicit_checkpoint_and_safe_sources() {
    for scenario in [
        "ok",
        "model",
        "node",
        "image",
        "uploaded-mask",
        "uploaded-input",
        "output-id",
        "unrelated-sam-missing",
    ] {
        let mut i = json!({"recipeId":"sam3-mask","version":1,"checkpoint":"sam3.1.safetensors","inputImage":"ref.png","width":641,"height":479,"outputPrefix":"DEAS/mask","prompt":"eyes","threshold":0.5});
        if scenario == "uploaded-mask" {
            i["inputImage"] = json!("deas-masks/12345678-1234-1234-1234-123456789abc.png");
        }
        if scenario == "uploaded-input" {
            i["inputImage"] = json!("deas-inputs/source.png");
        }
        if scenario == "output-id" {
            i["inputImage"] = json!("DEAS/out.png [output]");
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
            let mut n = nodes();
            if scenario != "model" {
                n["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"] =
                    json!([["sam3.1.safetensors"]]);
            }
            if scenario != "node" && scenario != "unrelated-sam-missing" {
                n["SAM3_Detect"] = json!({});
            }
            n["MaskToImage"] = json!({});
            // The optional metadata saver must never replace the lossless mask saver.
            n["DaSiWa_MetadataImageSaver"] = json!({});
            n["DaSiWa_MetadataConfig"] = json!({});
            if scenario == "image" {
                n["LoadImage"]["input"]["required"]["image"] = json!([[]]);
            }
            (200, n.to_string())
        })
        .await;
        let jobs = Jobs::default();
        if scenario == "unrelated-sam-missing" {
            let mut ordinary = intent();
            ordinary["checkpoint"] = json!("sam3.1.safetensors");
            assert!(jobs.prepare(base, ordinary).await.is_ok());
        } else {
            let result = jobs.prepare(base, i).await;
            match scenario {
                "model" => assert!(result.unwrap_err().contains("checkpoints")),
                "node" => assert!(result.unwrap_err().contains("SAM3_Detect")),
                "image" | "output-id" => assert!(result.unwrap_err().contains("images")),
                _ => {
                    let result = result.unwrap();
                    assert_eq!(result["graph"]["7"]["class_type"], "SaveImage");
                }
            }
        }
        task.abort();
    }
}

#[tokio::test]
async fn sam3_workbench_submits_and_correlates_mask_completion_without_generation_fields() {
    let i = json!({"recipeId":"sam3-mask","version":1,"checkpoint":"sam3.1.safetensors","inputImage":"ref.png","width":641,"height":479,"outputPrefix":"DEAS/mask","prompt":"eyes","threshold":0.5});
    let expected = compile(&i).unwrap();
    let mut tuple = Value::Null;
    let (base, task) = server(move |path, body| match path.as_str() {
        "GET /comfy/object_info HTTP/1.1" => {
            let mut n = nodes();
            n["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"] = json!([["sam3.1.safetensors"]]);
            n["SAM3_Detect"] = json!({}); n["MaskToImage"] = json!({});
            (200, n.to_string())
        }
        "POST /comfy/prompt HTTP/1.1" => {
            assert_eq!(body["prompt"], expected);
            tuple = json!([1,PROMPT_ID,body["prompt"],{"client_id":body["client_id"]},["7"]]);
            (200, json!({"prompt_id":PROMPT_ID,"number":1,"node_errors":{}}).to_string())
        }
        p if p == format!("GET /comfy/history/{PROMPT_ID} HTTP/1.1") => (200, json!({PROMPT_ID:{"prompt":tuple,"outputs":{"7":{"images":[{"filename":"mask.png","subfolder":"DEAS","type":"output"}]}},"status":{"completed":true,"status_str":"success","messages":[]}}}).to_string()),
        _ => panic!("Unexpected SAM3 request: {path}"),
    }).await;
    let jobs = Jobs::default();
    let queued = jobs
        .workbench_run(base, i.clone(), true, 0, None)
        .await
        .unwrap();
    assert_eq!(queued["state"], "queued");
    let status = jobs.workbench_poll().await.unwrap();
    assert_eq!(status["jobs"][0]["state"], "succeeded", "{status}");
    assert_eq!(status["jobs"][0]["intent"], i);
    assert_eq!(status["jobs"][0]["outputs"][0]["filename"], "mask.png");
    let history = serde_json::to_value(jobs.3.view()).unwrap();
    assert_eq!(history["records"], json!([]));
    assert!(history["error"].is_null());
    task.abort();
}

#[tokio::test]
async fn sam3_workbench_validation_failures_use_shared_redacted_logs() {
    workbench::reset_workbench_failure_logging();
    let i = json!({"recipeId":"sam3-mask","version":1,"checkpoint":"secret-token","prompt":"private prompt"});
    assert!(Jobs::default()
        .workbench_run("http://127.0.0.1:1/".into(), i, true, 0, None)
        .await
        .is_err());
    let entries = crate::logs::native_logs(0);
    let log = entries
        .iter()
        .rev()
        .find(|e| e.text.starts_with("ERROR: Workbench run:"))
        .unwrap();
    assert_eq!(log.source, crate::logs::Source::Deas);
    assert!(!log.text.contains("secret-token") && !log.text.contains("private prompt"));
}

#[tokio::test]
async fn workbench_failure_categories_do_not_suppress_each_other_or_expose_inputs() {
    workbench::reset_workbench_failure_logging();
    let before = crate::logs::native_logs(0).last().map_or(0, |e| e.seq);
    let jobs = Jobs::default();
    for (confirmed, epoch) in [
        (false, 0),
        (false, 0),
        (true, workbench::MAX_ADMISSION_EPOCH + 1),
    ] {
        assert!(jobs
            .workbench_run(
                "https://user:secret@private.invalid/?token=secret".into(),
                json!({"prompt":"secret"}),
                confirmed,
                epoch,
                None
            )
            .await
            .is_err());
    }
    let logs: Vec<_> = crate::logs::native_logs(before)
        .into_iter()
        .filter(|e| e.text.starts_with("ERROR: Workbench run:"))
        .collect();
    assert_eq!(
        logs.len(),
        2,
        "rate-limit by category, not the whole operation"
    );
    assert!(logs
        .iter()
        .any(|e| e.text.contains("category=confirmation")));
    assert!(logs.iter().any(|e| e.text.contains("category=admission")));
    assert!(logs
        .iter()
        .all(|e| !e.text.contains("secret") && !e.text.contains("private.invalid")));
}

pub(crate) fn nodes() -> Value {
    json!({"CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["sd/model.safetensors"]]}}},
        "CLIPTextEncode":{},"EmptyLatentImage":{},"KSampler":{"input":{"required":{"sampler_name":[["euler"]],"scheduler":[["normal"]]}}},"VAEDecode":{},"SaveImage":{},
        "LoadImage":{"input":{"required":{"image":[["ref.png","my ref ä.png","../bad.png"]]}}},"VAEEncode":{}})
}

pub(super) async fn server<F>(mut respond: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: FnMut(String, Value) -> (u16, String) + Send + 'static,
{
    server_with_headers(move |path, body, _| respond(path, body)).await
}

async fn server_with_headers<F>(mut respond: F) -> (String, tokio::task::JoinHandle<()>)
where
    F: FnMut(String, Value, String) -> (u16, String) + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/comfy", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = vec![];
            let (head_end, length) = loop {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
                if let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..end]);
                    let length = head
                        .lines()
                        .filter_map(|l| l.split_once(':'))
                        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                        .map(|(_, v)| v.trim().parse::<usize>().unwrap())
                        .unwrap_or(0);
                    break (end + 4, length);
                }
            };
            while bytes.len() < head_end + length {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
            }
            let path = String::from_utf8_lossy(&bytes[..head_end])
                .lines()
                .next()
                .unwrap()
                .to_owned();
            let body = if length == 0 {
                Value::Null
            } else {
                serde_json::from_slice(&bytes[head_end..head_end + length]).unwrap()
            };
            // Only the websocket still has its bare address; the tests below name the routes without the prefix.
            assert!(
                path.contains("/api/") || path.contains("/ws?"),
                "called without /api: {path}"
            );
            let path = path.replacen("/api/", "/", 1);
            // The live-preview websocket is best effort: refusing it must not affect the job.
            let (code, body) = if path.starts_with("GET /comfy/ws?clientId=") {
                (404, "{}".to_owned())
            } else {
                respond(
                    path,
                    body,
                    String::from_utf8_lossy(&bytes[..head_end]).into_owned(),
                )
            };
            if code == 0 {
                continue;
            } // Simulate a lost POST reply after receipt.
            let head = format!(
                "HTTP/1.1 {code} Fixture\r\nContent-Type: application/json\r\nLocation: http://127.0.0.1:9/forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(body.as_bytes()).await;
        }
    });
    (base, task)
}

#[tokio::test]
async fn workbench_poll_isolates_errors_preserves_intents_and_never_resubmits() {
    let posts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (sent, received) = (posts.clone(), reads.clone());
    let mut tuples = std::collections::HashMap::new();
    let (base, task) = server(move |path, body| {
        if path == "GET /comfy/object_info HTTP/1.1" {
            return (200, nodes().to_string());
        }
        if path == "POST /comfy/prompt HTTP/1.1" {
            sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let seed = body["prompt"]["5"]["inputs"]["seed"].as_u64().unwrap();
            if seed == 4 {
                return (0, String::new()); // Lost submission reply: no prompt ID to reconcile.
            }
            let id = uuid::Uuid::new_v4().to_string();
            tuples.insert(id.clone(), (seed, json!([1,id,body["prompt"],{"client_id":body["client_id"]},["7"]])));
            return (200, json!({"prompt_id":id,"number":1,"node_errors":{}}).to_string());
        }
        received.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if path.starts_with("GET /comfy/history/") {
            let id = path.split('/').nth(3).unwrap().split(' ').next().unwrap();
            let (seed, tuple) = &tuples[id];
            return match seed {
                1 => (0, String::new()), // Transport failure must not prevent later refreshes.
                2 => (200, json!({id:{"prompt":tuple,"outputs":{"7":{"images":[{"filename":"out.png","subfolder":"","type":"output"}]}},"status":{"completed":true,"status_str":"success","messages":[]}}}).to_string()),
                _ => (200, "{}".into()),
            };
        }
        assert_eq!(path, "GET /comfy/queue HTTP/1.1");
        let running: Vec<_> = tuples.values().filter(|(seed, _)| *seed == 5).map(|(_, tuple)| tuple).collect();
        (200, json!({"queue_running":running,"queue_pending":[]}).to_string())
    }).await;
    let jobs = Jobs::default();
    let mut plans = vec![];
    for seed in 1..=5 {
        let mut draft = intent();
        draft["seed"] = json!(seed);
        let result = jobs
            .workbench_run(base.clone(), draft.clone(), true, 0, None)
            .await
            .unwrap();
        let held = jobs
            .workbench_job(result["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        let session = held.lock().unwrap();
        plans.push((
            session.plan.as_ref().unwrap().snapshot(),
            session.job.as_ref().unwrap().plan.snapshot(),
        ));
    }
    let before = jobs.workbench_current().unwrap();
    assert_eq!(
        reads.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "current must be network-free"
    );
    assert_eq!(before["jobs"][3]["state"], "unknown");
    let refreshed = jobs.workbench_poll().await.unwrap();
    assert_eq!(refreshed["capacity"], 20);
    assert_eq!(refreshed["preparing"], 0);
    assert_eq!(refreshed["stopAvailable"], true);
    for (index, state) in ["unknown", "succeeded", "unknown", "unknown", "running"]
        .iter()
        .enumerate()
    {
        assert_eq!(refreshed["jobs"][index]["state"], *state);
        assert_eq!(
            refreshed["jobs"][index]["intent"],
            before["jobs"][index]["intent"]
        );
        let held = jobs
            .workbench_job(before["jobs"][index]["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        let session = held.lock().unwrap();
        assert_eq!(session.plan.as_ref().unwrap().snapshot(), plans[index].0);
        assert_eq!(
            session.job.as_ref().unwrap().plan.snapshot(),
            plans[index].1
        );
        assert!(session.plan.as_ref().unwrap().consumed);
    }
    assert_eq!(refreshed["jobs"][1]["outputs"][0]["filename"], "out.png");
    assert!(refreshed["jobs"][0]["error"]
        .as_str()
        .unwrap()
        .contains("request failed"));
    // Seed 3 is in neither history nor queue: its status re-reads both once before going unknown.
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 8);
    let again = jobs.workbench_poll().await.unwrap();
    assert_eq!(
        again["jobs"].as_array().unwrap().len(),
        5,
        "unknowns are retained"
    );
    assert_eq!(
        reads.load(std::sync::atomic::Ordering::SeqCst),
        15,
        "terminal and missing-prompt jobs need no reads"
    );
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 5);
    task.abort();
}

#[tokio::test]
async fn status_rereads_when_the_prompt_finishes_between_history_and_queue_reads() {
    let _gate = crate::resources::fence_test_gate();
    // Issue #84: history (still running, absent) -> prompt finishes -> queue (gone). One more
    // read must find the finished entry instead of reporting the job unknown.
    let history_reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reads = history_reads.clone();
    let mut tuple = Value::Null;
    let (base, task) = server(move |path, body| {
        if path == "GET /comfy/object_info HTTP/1.1" {
            return (200, nodes().to_string());
        }
        if path == "POST /comfy/prompt HTTP/1.1" {
            tuple = json!([1,PROMPT_ID,body["prompt"],{"client_id":body["client_id"]},["7"]]);
            return (200, json!({"prompt_id":PROMPT_ID,"number":1,"node_errors":{}}).to_string());
        }
        if path.starts_with("GET /comfy/history/") {
            if reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                return (200, "{}".into());
            }
            return (200, json!({PROMPT_ID:{"prompt":tuple,"outputs":{"7":{"images":[{"filename":"out.png","subfolder":"","type":"output"}]}},"status":{"completed":true,"status_str":"success","messages":[]}}}).to_string());
        }
        assert_eq!(path, "GET /comfy/queue HTTP/1.1");
        (200, json!({"queue_running":[],"queue_pending":[]}).to_string())
    })
    .await;
    let jobs = Jobs::default();
    jobs.workbench_run(base, intent(), true, 0, None)
        .await
        .unwrap();
    let refreshed = jobs.workbench_poll().await.unwrap();
    assert_eq!(refreshed["jobs"][0]["state"], "succeeded");
    assert_eq!(refreshed["jobs"][0]["outputs"][0]["filename"], "out.png");
    assert_eq!(history_reads.load(std::sync::atomic::Ordering::SeqCst), 2);
    task.abort();
}

#[tokio::test]
async fn a_run_waits_for_its_turn_instead_of_being_refused() {
    let (base, task) = server(move |path, _| match path.as_str() {
        "GET /comfy/object_info HTTP/1.1" => (200, nodes().to_string()),
        "POST /comfy/prompt HTTP/1.1" => {
            let id = uuid::Uuid::new_v4().to_string();
            (
                200,
                json!({"prompt_id": id, "number": 1, "node_errors": {}}).to_string(),
            )
        }
        _ => (200, "{}".into()),
    })
    .await;
    let jobs = Jobs::default();
    // What audio enhancement (Clean/Deep/Stems) holds while it works.
    let stage = jobs.4.reserve().unwrap();
    let run = |seed: u64| {
        let (jobs, base) = (jobs.clone(), base.clone());
        let mut intent = intent();
        intent["seed"] = json!(seed);
        tokio::spawn(async move { jobs.workbench_run(base, intent, true, 0, None).await })
    };
    let (one, two) = (run(1), run(2));
    tokio::time::sleep(Duration::from_millis(700)).await;
    let waiting = jobs.workbench_current().unwrap();
    assert_eq!(waiting["preparing"], 2, "{waiting}");
    drop(stage);
    assert_eq!(one.await.unwrap().unwrap()["state"], "queued");
    assert_eq!(two.await.unwrap().unwrap()["state"], "queued");

    // Stop also ends a Run that is still waiting; it is never sent later.
    let stage = jobs.4.reserve().unwrap();
    let late = run(3);
    tokio::time::sleep(Duration::from_millis(700)).await;
    jobs.workbench_stop(
        true,
        Arc::new(|_| Err("not owned".into())),
        Arc::new(|_| Err("not owned".into())),
    )
    .await
    .unwrap();
    let error = late.await.unwrap().unwrap_err();
    assert!(error.contains("discarded by Stop"), "{error}");
    drop(stage);
    let kept = jobs.workbench_current().unwrap();
    task.abort();
    assert_eq!(kept["jobs"].as_array().unwrap().len(), 2, "{kept}");
}

#[tokio::test]
async fn one_waiting_run_can_be_withdrawn_without_touching_the_others() {
    let (base, task) = server(move |path, _| match path.as_str() {
        "GET /comfy/object_info HTTP/1.1" => (200, nodes().to_string()),
        "POST /comfy/prompt HTTP/1.1" => {
            let id = uuid::Uuid::new_v4().to_string();
            (
                200,
                json!({"prompt_id": id, "number": 1, "node_errors": {}}).to_string(),
            )
        }
        _ => (200, "{}".into()),
    })
    .await;
    let jobs = Jobs::default();
    let stage = jobs.4.reserve().unwrap();
    let run = |ticket: &str| {
        let (jobs, base, ticket) = (jobs.clone(), base.clone(), Some(ticket.to_owned()));
        tokio::spawn(async move {
            jobs.workbench_run_as(base, intent(), true, 0, None, ticket)
                .await
        })
    };
    let (queue, other) = (run("queue"), run("other"));
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(!jobs.workbench_withdraw("unknown").unwrap());
    assert!(jobs.workbench_withdraw("queue").unwrap());
    let error = queue.await.unwrap().unwrap_err();
    assert!(error.contains("discarded by Stop"), "{error}");
    drop(stage);
    assert_eq!(other.await.unwrap().unwrap()["state"], "queued");
    // A Run that has its job is stopped as a job.
    assert!(!jobs.workbench_withdraw("other").unwrap());
    task.abort();
}

#[tokio::test]
async fn workbench_poll_coalesces_concurrent_reads_and_survives_cancelled_waiter() {
    let (base, submission) = server(|path, _| match path.as_str() {
        "GET /comfy/object_info HTTP/1.1" => (200, nodes().to_string()),
        "POST /comfy/prompt HTTP/1.1" => (
            200,
            json!({"prompt_id":PROMPT_ID,"number":1,"node_errors":{}}).to_string(),
        ),
        _ => panic!("unexpected {path}"),
    })
    .await;
    let seed = Jobs::default();
    seed.workbench_run(base, intent(), true, 0, None)
        .await
        .unwrap();
    let template = seed.lock().unwrap().workbench[0]
        .lock()
        .unwrap()
        .job
        .clone()
        .unwrap();
    submission.abort();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = reqwest::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let gate = release.clone();
    let (arrived, mut requests) = tokio::sync::mpsc::channel(64);
    let fixture = tokio::spawn(async move {
        let mut children = tokio::task::JoinSet::new();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (gate, arrived) = (gate.clone(), arrived.clone());
            children.spawn(async move {
                let mut bytes = vec![];
                while !bytes.windows(4).any(|b| b == b"\r\n\r\n") {
                    let mut buf = [0; 1024];
                    let n = socket.read(&mut buf).await.unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8(bytes).unwrap();
                assert_eq!(
                    head.lines().next().unwrap(),
                    format!("GET /api/history/{PROMPT_ID} HTTP/1.1")
                );
                arrived.send(()).await.unwrap();
                gate.acquire().await.unwrap().forget();
                socket
                    .write_all(
                        b"HTTP/1.1 503 Fixture\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
                    )
                    .await
                    .unwrap();
            });
        }
    });
    let jobs = Arc::new(Jobs::default());
    for index in 0..20 {
        let held = Arc::new(Jobs::default());
        if index != 19 {
            let mut job = template.clone();
            job.id = uuid::Uuid::new_v4().to_string();
            job.plan.base = base.clone();
            match index {
                16 => job.state = "succeeded",
                17 => job.state = "failed",
                18 => job.submitting = true,
                _ => {}
            }
            held.lock().unwrap().job = Some(job);
        }
        jobs.lock().unwrap().workbench.push(held);
    }
    // Aggregate polling must not refresh the exclusive diagnostic slot either.
    jobs.lock().unwrap().job = Some(template.clone());
    for round in 0..4 {
        let owner = jobs.clone();
        let waiter = tokio::spawn(async move { owner.workbench_poll().await });
        // Every eligible request arrives before any reply: no serialized timeout chain.
        for _ in 0..16 {
            tokio::time::timeout(Duration::from_secs(3), requests.recv())
                .await
                .unwrap()
                .unwrap();
        }
        let snapshot = jobs.workbench_current().unwrap();
        let overlapping = tokio::time::timeout(Duration::from_secs(1), jobs.workbench_poll())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(overlapping, snapshot);
        assert_eq!(overlapping["preparing"], 1);
        assert_eq!(overlapping["stopAvailable"], true);
        assert!(
            requests.try_recv().is_err(),
            "overlap must not queue another pass"
        );
        if round == 1 {
            waiter.abort();
            assert!(waiter.await.unwrap_err().is_cancelled());
            assert_eq!(jobs.workbench_poll().await.unwrap(), snapshot);
            release.add_permits(16);
            // The detached pass owns the gate until every status has cleared polling.
            let guard = tokio::time::timeout(Duration::from_secs(3), jobs.2.lock())
                .await
                .unwrap();
            drop(guard);
        } else if round == 3 {
            // A whole stalled cohort must finish within one status deadline, not 16 of them.
            tokio::time::timeout(Duration::from_secs(18), waiter)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
        } else {
            release.add_permits(16);
            tokio::time::timeout(Duration::from_secs(3), waiter)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
        }
        assert!(requests.try_recv().is_err());
        let session = jobs.lock().unwrap();
        assert_eq!(
            session.job.as_ref().unwrap().snapshot(),
            template.snapshot()
        );
        for held in &session.workbench[..16] {
            let held = held.lock().unwrap();
            let job = held.job.as_ref().unwrap();
            assert!(!job.polling, "cancelled IPC must not strand status flags");
            assert_eq!(job.state, "unknown");
        }
        assert_eq!(
            session.workbench[16].current().unwrap()["state"],
            "succeeded"
        );
        assert_eq!(session.workbench[17].current().unwrap()["state"], "failed");
        assert!(
            session.workbench[18]
                .lock()
                .unwrap()
                .job
                .as_ref()
                .unwrap()
                .submitting
        );
    }
    fixture.abort();
}

#[tokio::test]
async fn workbench_failed_preparation_releases_reservation_and_diagnostic_exclusion() {
    let mut fail = true;
    let (base, task) = server(move |path, _| match path.as_str() {
        "GET /comfy/object_info HTTP/1.1" if fail => {
            fail = false;
            (503, "{}".into())
        }
        "GET /comfy/object_info HTTP/1.1" => (200, nodes().to_string()),
        "POST /comfy/prompt HTTP/1.1" => (
            200,
            json!({"prompt_id":PROMPT_ID,"number":1,"node_errors":{}}).to_string(),
        ),
        _ => panic!("unexpected {path}"),
    })
    .await;
    let jobs = Jobs::default();
    assert!(jobs.prepare(base.clone(), intent()).await.is_err());
    let job = jobs
        .workbench_run(base, intent(), true, 0, None)
        .await
        .unwrap();
    assert_eq!(job["state"], "queued");
    task.abort();
    let jobs = Jobs::default();
    assert!(jobs
        .workbench_run("http://127.0.0.1:9".into(), json!({}), true, 0, None)
        .await
        .is_err());
    assert_eq!(jobs.workbench_current().unwrap()["preparing"], 0);
    assert!(jobs.lock().unwrap().workbench.is_empty());
}

#[tokio::test]
async fn workbench_capacity_keeps_active_unknown_and_consumed_plans() {
    let posts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = posts.clone();
    let (base, task) = server(move |path, _| match path.as_str() {
        "GET /comfy/object_info HTTP/1.1" => (200, nodes().to_string()),
        "POST /comfy/prompt HTTP/1.1" => {
            let n = observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n == 0 { (0, "".into()) } else {
                (200, json!({"prompt_id":uuid::Uuid::new_v4().to_string(),"number":n,"node_errors":{}}).to_string())
            }
        }
        _ => panic!("unexpected {path}"),
    }).await;
    let jobs = Jobs::default();
    assert!(jobs
        .workbench_run(base.clone(), intent(), false, 0, None)
        .await
        .is_err());
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 0);
    let mut ids = vec![];
    for _ in 0..20 {
        ids.push(
            jobs.workbench_run(base.clone(), intent(), true, 0, None)
                .await
                .unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let unknown = jobs.workbench_job(&ids[0]).unwrap().unwrap();
    assert_eq!(unknown.current().unwrap()["state"], "unknown");
    let plan_id = unknown.lock().unwrap().plan.as_ref().unwrap().id.clone();
    assert!(unknown.submit(plan_id, true).await.is_err());
    assert!(jobs
        .workbench_run(base.clone(), intent(), true, 0, None)
        .await
        .unwrap_err()
        .contains("capacity"));
    for id in &ids {
        assert!(jobs.workbench_job(id).unwrap().is_some());
    }
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 20);
    // Only a positively terminal record may make room; uncertainty must not be evicted.
    jobs.workbench_job(&ids[1])
        .unwrap()
        .unwrap()
        .lock()
        .unwrap()
        .job
        .as_mut()
        .unwrap()
        .state = "failed";
    jobs.workbench_run(base, intent(), true, 0, None)
        .await
        .unwrap();
    assert!(jobs.workbench_job(&ids[0]).unwrap().is_some());
    assert!(jobs.workbench_job(&ids[1]).unwrap().is_none());
    assert_eq!(
        jobs.workbench_current().unwrap()["jobs"]
            .as_array()
            .unwrap()
            .len(),
        20
    );
    assert_eq!(jobs.workbench_current().unwrap()["stopAvailable"], true);
    task.abort();
}

#[tokio::test]
async fn workbench_failures_reach_shared_logs_without_private_intent() {
    let jobs = Jobs::default();
    crate::jobs::workbench::reset_workbench_failure_logging();
    let start = crate::logs::native_logs(0).last().map_or(0, |e| e.seq);
    let mut draft = intent();
    draft["positivePrompt"] = json!("secret-queue-prompt");
    assert!(jobs
        .workbench_run(
            "http://127.0.0.1:9/private-endpoint".into(),
            draft.clone(),
            true,
            0,
            None
        )
        .await
        .is_err());
    assert!(jobs
        .workbench_run(
            "http://127.0.0.1:9/private-endpoint".into(),
            draft,
            true,
            0,
            None
        )
        .await
        .is_err());
    let reports: Vec<_> = crate::logs::native_logs(start)
        .into_iter()
        .filter(|e| e.text.starts_with("ERROR: Workbench run:"))
        .collect();
    // Per-job audit lines are unrate-limited; the generic admission notice is
    // rate-limited and must appear exactly once for both runs.
    let notices: Vec<_> = reports
        .iter()
        .filter(|e| {
            e.text
                .starts_with("ERROR: Workbench run: category=preparation")
        })
        .collect();
    assert_eq!(notices.len(), 1, "start={start}; reports={reports:?}");
    assert!(!reports.is_empty(), "start={start}; reports={reports:?}");
    assert!(reports
        .iter()
        .all(|e| e.source == crate::logs::Source::Deas));
    assert!(reports
        .iter()
        .all(|e| !e.text.contains("secret-queue-prompt")));
    assert!(reports.iter().all(|e| !e.text.contains("private-endpoint")));
}

#[test]
fn workbench_commands_are_registered_exported_and_local_only() {
    let main = include_str!("main.rs");
    let permission: toml::Value = toml::from_str(include_str!("../permissions/api.toml")).unwrap();
    let jobs = permission["permission"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["identifier"].as_str() == Some("allow-native-diagnostic-jobs"))
        .unwrap();
    for command in [
        "native_workbench_run",
        "native_auto_refine",
        "native_workbench_current",
        "native_workbench_poll",
        "native_workbench_cancel_pending",
        "native_workbench_interrupt_running",
        "native_workbench_stop",
        "native_workbench_withdraw",
    ] {
        assert!(main.contains(&format!("deas::{command},")));
        assert!(jobs["commands"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c.as_str() == Some(command)));
    }
    let capability: Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    assert_eq!(capability["local"], true);
    assert_eq!(capability["windows"], json!(["main"]));
    assert!(capability["permissions"]
        .as_array()
        .unwrap()
        .contains(&json!("allow-native-diagnostic-jobs")));
    let _ = crate::native_workbench_run;
    let _ = crate::native_auto_refine;
    let _ = crate::native_workbench_current;
    let _ = crate::native_workbench_poll;
    let _ = crate::native_workbench_cancel_pending;
    let _ = crate::native_workbench_interrupt_running;
    let _ = crate::native_workbench_stop;
}

#[tokio::test]
async fn workbench_runs_keep_three_immutable_correlated_jobs() {
    let mut tuples = std::collections::HashMap::new();
    let (base, task) = server(move |path, body| {
        if path == "GET /comfy/object_info HTTP/1.1" {
            return (200, nodes().to_string());
        }
        if path == "POST /comfy/prompt HTTP/1.1" {
            let id = uuid::Uuid::new_v4().to_string();
            tuples.insert(id.clone(), json!([1,id,body["prompt"],{"client_id":body["client_id"]},["7"]]));
            return (200, json!({"prompt_id":id,"number":1,"node_errors":{}}).to_string());
        }
        if path.starts_with("GET /comfy/history/") {
            let id = path.split('/').nth(3).unwrap().split(' ').next().unwrap();
            return (200, json!({id:{"prompt":tuples[id],"outputs":{"7":{"images":[{"filename":"out.png","subfolder":"","type":"output"}]}},"status":{"completed":true,"status_str":"success","messages":[]}}}).to_string());
        }
        panic!("Unexpected request: {path}");
    }).await;
    let jobs = Jobs::default();
    let mut submitted = vec![];
    for seed in 1..=3 {
        let mut draft = intent();
        draft["seed"] = json!(seed);
        let job = jobs
            .workbench_run(base.clone(), draft.clone(), true, 0, None)
            .await
            .unwrap();
        draft["seed"] = json!(999);
        assert_eq!(job["intent"]["seed"], seed);
        submitted.push(job);
    }
    assert_eq!(
        jobs.workbench_current().unwrap()["jobs"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert!(jobs.prepare(base.clone(), intent()).await.is_err());
    for (index, job) in submitted.iter().enumerate() {
        let id = job["id"].as_str().unwrap();
        assert!(submitted[..index]
            .iter()
            .all(|other| other["id"] != job["id"]));
        let held = jobs.workbench_job(id).unwrap().unwrap();
        assert_eq!(
            jobs.status_for(id.into()).await.unwrap()["state"],
            "succeeded"
        );
        assert_eq!(held.current().unwrap()["intent"]["seed"], index + 1);
    }
    assert!(jobs.workbench_job("foreign").unwrap().is_none());
    assert!(jobs.prepare(base, intent()).await.is_ok());
    task.abort();
}

#[tokio::test]
async fn explicit_prepare_submit_and_correlated_completion() {
    // This test reaches a succeeded site, so its completion fires maybe_free_after_render,
    // which reads the process-wide FREE_ON_RENDER word a sibling flipper test arms under
    // free_on_render_test_gate. Hold the gate for the whole span so the two serialize and
    // the completion never sees a word a concurrent flipper has not yet reset.
    let _gate = free_on_render_test_gate();
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let posts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = posts.clone();
    let mut tuple = Value::Null;
    let mut polls = 0;
    let (base, server) = server(move |path, body| {
        match path.as_str() {
            "GET /comfy/object_info HTTP/1.1" => (200,nodes().to_string()),
            "POST /comfy/prompt HTTP/1.1" => {
                observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                assert_eq!(body.as_object().unwrap().len(),3);
                assert_eq!(body["extra_data"],json!({"preview_method":"auto","extra_pnginfo":{"deas_output_naming":true}}));
                assert_eq!(body["prompt"],compile(&intent()).unwrap());
                assert!(uuid::Uuid::parse_str(body["client_id"].as_str().unwrap()).is_ok());
                tuple = json!([1,PROMPT_ID,body["prompt"],{"client_id":body["client_id"]},["7"]]);
                (200,json!({"prompt_id":PROMPT_ID,"number":1,"node_errors":{}}).to_string())
            },
            p if p == format!("GET /comfy/history/{PROMPT_ID} HTTP/1.1") => {
                polls += 1;
                (200,if polls < 3 {json!({})} else {json!({PROMPT_ID:{"prompt":tuple,"outputs":{"7":{"images":[{"filename":"DEAS_0001.png","subfolder":"","type":"output"}]}},"status":{"completed":true,"status_str":"success","messages":[]}}})}.to_string())
            },
            "GET /comfy/queue HTTP/1.1" => (200,if polls == 1 {json!({"queue_running":[],"queue_pending":[tuple]})} else {json!({"queue_running":[tuple],"queue_pending":[]})}.to_string()),
            _ => panic!("Unexpected request: {path}")
        }
    }).await;
    let jobs = Jobs::default();
    let plan = jobs.prepare(base.clone(), intent()).await.unwrap();
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(plan["generationReady"], false);
    assert_eq!(plan["baseUrl"], format!("{base}/"));
    let id = plan["id"].as_str().unwrap().to_owned();
    jobs.lock().unwrap().plan.as_mut().unwrap().media_root =
        Some(job_outputs::MediaRoot::capture(root.clone()).unwrap());
    assert!(jobs.submit(id.clone(), false).await.is_err());
    assert!(jobs.submit("foreign-plan".into(), true).await.is_err());
    let job = jobs.submit(id.clone(), true).await.unwrap();
    assert_eq!(job["state"], "queued");
    assert_eq!(job["intent"], plan["intent"]);
    assert_eq!(job["appVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(job["generationReady"], false);
    assert!(jobs.submit(id.clone(), true).await.is_err());
    assert!(jobs.prepare(base.clone(), intent()).await.is_err());
    assert!(jobs.status("foreign-job".into()).await.is_err());
    let job_id = job["id"].as_str().unwrap().to_owned();
    for expected in ["queued", "running", "succeeded"] {
        let status = jobs.status(job_id.clone()).await.unwrap();
        assert_eq!(status["state"], expected, "{status}");
        assert_eq!(status["intent"], plan["intent"]);
        assert_eq!(status["generationReady"], false);
        if expected == "succeeded" {
            assert_eq!(status["outputs"].as_array().unwrap().len(), 1);
        }
    }
    assert!(jobs.submit(id, true).await.is_err());
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 1);
    // A subsequent real prepare/submit must preserve the first completion's authority.
    let second = jobs.prepare(base, intent()).await.unwrap();
    jobs.lock().unwrap().plan.as_mut().unwrap().media_root =
        Some(job_outputs::MediaRoot::capture(root.clone()).unwrap());
    let second = jobs
        .submit(second["id"].as_str().unwrap().into(), true)
        .await
        .unwrap();
    let second = jobs
        .status(second["id"].as_str().unwrap().into())
        .await
        .unwrap();
    assert_eq!(second["state"], "succeeded");
    assert_ne!(second["id"], job_id);
    assert_eq!(jobs.lock().unwrap().completed.len(), 2);
    let source = root.join("DEAS_0001.png");
    std::fs::create_dir(root.join("starred")).unwrap();
    let target = root.join("starred/DEAS_0001.png");
    let mut png = Vec::new();
    png::Encoder::new(&mut png, 1, 1)
        .write_header()
        .unwrap()
        .write_image_data(&[127])
        .unwrap();
    std::fs::write(&source, &png).unwrap();
    jobs.relocate_media(&root, &source, || {
        std::fs::rename(&source, &target).unwrap();
        Ok(target.clone())
    })
    .unwrap();
    assert_eq!(jobs.current().unwrap()["intent"], second["intent"]);
    assert_eq!(
        jobs.current().unwrap()["outputs"][0]["subfolder"],
        "starred"
    );
    assert!(
        jobs.media_move_ready(&root, &source).is_err(),
        "all aliases must be repaired"
    );
    jobs.media_move_ready(&root, &target).unwrap();
    assert_eq!(posts.load(std::sync::atomic::Ordering::SeqCst), 2);
    server.abort();
}

#[tokio::test]
async fn h3_prepare_accepts_uploaded_reference_outside_top_level_image_combo() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["h3"]["references"][0]["image"] =
        json!("deas-inputs/4907ef27-6ffc-4fe9-a5af-56bbac500c11.png");
    let graph = compile(&intent).unwrap();
    let mut all = nodes();
    all["UNETLoader"] = json!({"input":{"required":{"unet_name":[[intent["model"]]]}}});
    all["CLIPLoader"] =
        json!({"input":{"required":{"clip_name":[[intent["textEncoder"]]],"type":[["minimax"]]}}});
    all["VAELoader"] =
        json!({"input":{"required":{"vae_name":[[intent["vae"],intent["h3"]["audioVae"]]]}}});
    all["KSampler"]["input"]["required"]["scheduler"] = json!([["simple"]]);
    for node in graph.as_object().unwrap().values() {
        let name = node["class_type"].as_str().unwrap();
        if all.get(name).is_none() {
            all[name] = json!({});
        }
    }
    let (base, task) = server(move |path, _| {
        assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
        (200, all.to_string())
    })
    .await;
    let result = Jobs::default().prepare(base, intent).await;
    task.abort();
    assert_eq!(result.unwrap()["graph"], graph);
}

#[tokio::test]
async fn video_prepare_checks_every_graph_node_and_reads_gifs_outputs() {
    let intent = crate::jobs_video::tests::ltx();
    let graph = compile(&intent).unwrap();
    let mut all = json!({"UNETLoader":{"input":{"required":{"unet_name":[["LTX2/ltx.safetensors"]]}}},
        "CLIPLoader":{"input":{"required":{"clip_name":[["gemma_3_12B_it_fp8.safetensors","ltx-2.3_text_projection_bf16.safetensors"]],"type":[["ltxv","wan","minimax"]]}}},
        "VAELoader":{"input":{"required":{"vae_name":[["LTX2/video_vae.safetensors","LTX2/audio_vae.safetensors"]]}}},
        "DualCLIPLoader":{"input":{"required":{"clip_name1":[["gemma_3_12B_it_fp8.safetensors","ltx-2.3_text_projection_bf16.safetensors"]],"type":[["ltxv"]]}}},
        "KSampler":{"input":{"required":{"sampler_name":[["euler_cfg_pp"]],"scheduler":[["linear_quadratic"]]}}}});
    for n in graph.as_object().unwrap().values() {
        let name = n["class_type"].as_str().unwrap();
        if all.get(name).is_none() {
            all[name] = json!({});
        }
    }
    let without = {
        let mut m = all.clone();
        m.as_object_mut()
            .unwrap()
            .remove("DaSiWa_EnhancedVideoCombine");
        m
    };
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let (base, server) = server(move |path, _| {
        assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
        let n = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (
            200,
            if n == 0 { without.clone() } else { all.clone() }.to_string(),
        )
    })
    .await;
    let jobs = Jobs::default();
    let err = jobs
        .prepare(base.clone(), intent.clone())
        .await
        .unwrap_err();
    assert!(
        err.contains("nodes") && err.contains("DaSiWa_EnhancedVideoCombine"),
        "{err}"
    );
    let plan = jobs.prepare(base, intent).await.unwrap();
    assert_eq!(
        plan["graph"]["7"]["class_type"],
        "DaSiWa_EnhancedVideoCombine"
    );
    server.abort();
    let out = outputs(&json!({"outputs":{"7":{"gifs":[{"filename":"x_00001.webm","subfolder":"video","type":"output","format":"video/webm","codec":"AV1"}],"images":[{"filename":"x_first.png","subfolder":"video","type":"output"}]}}})).unwrap();
    assert_eq!(out, json!([{"filename":"x_first.png","subfolder":"video","type":"output"},{"filename":"x_00001.webm","subfolder":"video","type":"output","format":"video/webm"}]).as_array().unwrap().clone());
}

#[tokio::test]
async fn derope_keep_background_prepare_rejects_missing_old_or_incompatible_recover() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
    let graph = compile(&intent).unwrap();
    let mut all = nodes();
    for node in graph.as_object().unwrap().values() {
        let class = node["class_type"].as_str().unwrap();
        if all.get(class).is_none() {
            all[class] = json!({});
        }
    }
    all["DaSiWa_EnhancedVideoCombine"]["output"] = json!(["IMAGE", "STRING"]);
    all["DEAS_VideoPostprocessGate"] = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
    for (field, names) in crate::jobs_video::requirements(&intent) {
        let (node, input) = match field {
            "diffusionModels" => ("UNETLoader", "unet_name"),
            "textEncoders" => ("CLIPLoader", "clip_name"),
            "clipTypes" => ("CLIPLoader", "type"),
            "vaes" => ("VAELoader", "vae_name"),
            "images" => ("LoadImage", "image"),
            _ if names.is_empty() => continue,
            _ => unreachable!("{field}"),
        };
        all[node]["input"]["required"][input] = json!([names]);
    }
    all["KSampler"]["input"]["required"]["sampler_name"] = json!([[intent["sampler"]]]);
    all["KSampler"]["input"]["required"]["scheduler"] = json!([[intent["scheduler"]]]);
    for case in [
        "missing", "old", "baseline", "boolean", "output", "optional", "required",
    ] {
        let mut info = all.clone();
        info["DaSiWaH3DeropeRecover"] = json!({"input":{"optional":{"baseline":["IMAGE"],"keep_background":["BOOLEAN",{"default":false}]}},"output":["IMAGE"]});
        match case {
            "missing" => {
                info.as_object_mut()
                    .unwrap()
                    .remove("DaSiWaH3DeropeRecover");
            }
            "old" => info["DaSiWaH3DeropeRecover"] = json!({}),
            "baseline" => {
                info["DaSiWaH3DeropeRecover"]["input"]["optional"]["baseline"] = json!(["MASK"])
            }
            "boolean" => {
                info["DaSiWaH3DeropeRecover"]["input"]["optional"]["keep_background"] =
                    json!(["STRING"])
            }
            "output" => info["DaSiWaH3DeropeRecover"]["output"] = json!(["MASK"]),
            "required" => {
                let inputs = info["DaSiWaH3DeropeRecover"]["input"]["optional"].clone();
                info["DaSiWaH3DeropeRecover"]["input"] = json!({"required":inputs});
            }
            _ => {}
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(
                path, "GET /comfy/object_info HTTP/1.1",
                "prepare must not execute"
            );
            (200, info.to_string())
        })
        .await;
        let jobs = Jobs::default();
        for enabled in [false, true] {
            let mut i = intent.clone();
            i["videoPost"]["derope"]["keepBackground"] = json!(enabled);
            let result = jobs.prepare(base.clone(), i).await;
            if enabled && !["optional", "required"].contains(&case) {
                assert!(
                    result.unwrap_err().contains("Keep static background"),
                    "{case}"
                );
            } else if case != "missing" {
                assert!(result.is_ok(), "{case}: {result:?}");
            } else {
                assert!(result.is_err());
            }
        }
        task.abort();
    }
}

#[tokio::test]
async fn dials_prepare_requires_the_optional_nodes_and_the_listed_dial_files() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["videoPost"] = json!({"derope":{"preset":"balanced","inject":0.48}});
    intent["dials"] = json!([
        {"dial":"dials/h3_motion.safetensors","strength":1.5},
        {"dial":"dials/h3_calm.safetensors","strength":1,"time":{"type":"keys","points":[[0,0],[2,1]],"unit":"seconds"}},
        {"dial":"dials/unused.safetensors","strength":1,"on":false},
    ]);
    let graph = compile(&intent).unwrap();
    let mut all = nodes();
    for node in graph.as_object().unwrap().values() {
        let class = node["class_type"].as_str().unwrap();
        if all.get(class).is_none() {
            all[class] = json!({});
        }
    }
    all["DaSiWa_EnhancedVideoCombine"]["output"] = json!(["IMAGE", "STRING"]);
    all["DEAS_VideoPostprocessGate"] = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
    for (field, names) in crate::jobs_video::requirements(&intent) {
        let (node, input) = match field {
            "diffusionModels" => ("UNETLoader", "unet_name"),
            "textEncoders" => ("CLIPLoader", "clip_name"),
            "clipTypes" => ("CLIPLoader", "type"),
            "vaes" => ("VAELoader", "vae_name"),
            "images" => ("LoadImage", "image"),
            // Dial files sit in models/loras/dials: the backend lists them with the LoRAs.
            "loras" => {
                assert_eq!(
                    names,
                    ["dials/h3_motion.safetensors", "dials/h3_calm.safetensors"]
                );
                ("LoraLoader", "lora_name")
            }
            _ if names.is_empty() => continue,
            _ => unreachable!("{field}"),
        };
        all[node]["input"]["required"][input] = json!([names]);
    }
    all["KSampler"]["input"]["required"]["sampler_name"] = json!([[intent["sampler"]]]);
    all["KSampler"]["input"]["required"]["scheduler"] = json!([[intent["scheduler"]]]);
    for case in [
        "ready",
        "no rack",
        "no hold map",
        "no pack",
        "no file",
        "windows",
    ] {
        let mut info = all.clone();
        match case {
            "no rack" => {
                info.as_object_mut().unwrap().remove("MAIDialRack");
            }
            "no hold map" => {
                info.as_object_mut().unwrap().remove("MAIDialHoldMap");
            }
            "no pack" => {
                for node in crate::jobs_video::DIAL_NODES {
                    info.as_object_mut().unwrap().remove(node);
                }
            }
            "no file" => {
                info["LoraLoader"]["input"]["required"]["lora_name"] =
                    json!([["dials/h3_motion.safetensors"]])
            }
            // A Windows backend lists native separators; the intent keeps forward slashes.
            "windows" => {
                info["LoraLoader"]["input"]["required"]["lora_name"] =
                    json!([["dials\\h3_motion.safetensors", "dials\\h3_calm.safetensors"]])
            }
            _ => {}
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(
                path, "GET /comfy/object_info HTTP/1.1",
                "prepare must not execute"
            );
            (200, info.to_string())
        })
        .await;
        let jobs = Jobs::default();
        let result = jobs.prepare(base.clone(), intent.clone()).await;
        match case {
            "ready" | "windows" => {
                let plan = result.unwrap();
                assert_eq!(plan["graph"]["DR"]["class_type"], "MAIDialRack", "{case}");
                assert_eq!(
                    plan["graph"]["DRH"]["class_type"], "MAIDialHoldMap",
                    "{case}"
                );
            }
            "no rack" | "no pack" => assert_eq!(
                result.unwrap_err(),
                "Diagnostic nodes are not available on this backend: MAIDialRack",
                "{case}"
            ),
            "no hold map" => assert_eq!(
                result.unwrap_err(),
                "Diagnostic nodes are not available on this backend: MAIDialHoldMap"
            ),
            _ => assert_eq!(
                result.unwrap_err(),
                "Diagnostic loras are not available on this backend: dials/h3_calm.safetensors"
            ),
        }
        // Without active dials the same backend needs none of it.
        let mut plain = intent.clone();
        plain["dials"] = json!([{"dial":"dials/unused.safetensors","strength":1,"on":false}]);
        assert!(jobs.prepare(base, plain).await.is_ok(), "{case}");
        task.abort();
    }
}

/// prepare() reads the pinned clip's frame count from the session list. An intent whose dial time
/// curve was laid out for another count (Studio sends the one it drew with), or whose clip the
/// list no longer has, is refused before anything else is asked of the backend.
#[tokio::test]
async fn dials_prepare_refuses_a_pinned_clip_whose_frame_count_changed() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["h3"]["continuity"] = json!({"session":"deas-ab12cd34","sourceId":"clip_1","sourceFrames":73,"capture":true,"action":"she turns around","outputMode":"full"});
    intent["dials"] = json!([{"dial":"dials/h3_calm.safetensors","strength":1,"time":{"type":"keys","points":[[2.125,0],[4.125,1]],"unit":"seconds"}}]);
    for (case, frames) in [("changed", Some(243)), ("gone", None), ("same", Some(73))] {
        let (base, task) = server(move |path, _| {
            if path == "GET /comfy/df_h3_continuity/session/deas-ab12cd34 HTTP/1.1" {
                let clips = frames
                    .map(|n| json!([{"clip_id":"clip_1","parent_id":"","frames":n,"completed_ns":1}]))
                    .unwrap_or(json!([]));
                return (200, json!({"latest_id":"clip_1","clips":clips}).to_string());
            }
            assert_eq!(case, "same", "a refused job asks the backend nothing more");
            assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
            (200, json!({}).to_string())
        })
        .await;
        let error = Jobs::default()
            .prepare(base, intent.clone())
            .await
            .unwrap_err();
        match case {
            "changed" => assert_eq!(error, "Invalid dials: the pinned clip has 243 frames in the session list, but the time curves were laid out for 73; press Load checkpoints in the Continuity dialog and check the curves"),
            "gone" => assert_eq!(error, "Invalid dials: the pinned clip's frame count (73 when the time curves were laid out) could not be read from the session list; press Load checkpoints in the Continuity dialog"),
            // The count agrees: the job compiles and reaches the prerequisite check (this fixture backend lists nothing).
            _ => assert!(error.starts_with("Diagnostic ") && error.contains(" are not available on this backend"), "{error}"),
        }
        task.abort();
    }
}

#[tokio::test]
async fn h3_regenerate_original_prepare_skips_upscaler_but_requires_supported_target_and_lora() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["latentUpscale"] = json!({"model":"interpolation", "regenerate":{
        "lora":"open_h3_regenerate_native.safetensors", "target":"Original"}});
    let graph = compile(&intent).unwrap();
    let mut all = nodes();
    for node in graph.as_object().unwrap().values() {
        let class = node["class_type"].as_str().unwrap();
        if all.get(class).is_none() {
            all[class] = json!({});
        }
    }
    all["DaSiWa_EnhancedVideoCombine"]["output"] = json!(["IMAGE", "STRING"]);
    all["DEAS_VideoPostprocessGate"] = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
    for (field, names) in crate::jobs_video::requirements(&intent) {
        if names.is_empty() {
            continue;
        }
        let (node, input) = match field {
            "diffusionModels" => ("UNETLoader", "unet_name"),
            "textEncoders" => ("CLIPLoader", "clip_name"),
            "clipTypes" => ("CLIPLoader", "type"),
            "vaes" => ("VAELoader", "vae_name"),
            "images" => ("LoadImage", "image"),
            "loras" => ("LoraLoader", "lora_name"),
            _ => unreachable!("unexpected file requirement {field}"),
        };
        all[node]["input"]["required"][input] = json!([names]);
    }
    all["KSampler"]["input"]["required"]["sampler_name"] = json!([[intent["sampler"]]]);
    all["KSampler"]["input"]["required"]["scheduler"] = json!([[intent["scheduler"]]]);
    all["DaSiWaH3HiResRegenerate"]["input"]["required"]["target"] =
        json!([["1080P", "2K", "4K", "Original"]]);
    for case in ["ok", "old target schema", "missing lora"] {
        let mut info = all.clone();
        if case == "old target schema" {
            info["DaSiWaH3HiResRegenerate"]["input"]["required"]["target"] =
                json!([["1080P", "2K", "4K"]]);
        }
        if case == "missing lora" {
            info["LoraLoader"]["input"]["required"]["lora_name"] = json!([[]]);
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(
                path, "GET /comfy/object_info HTTP/1.1",
                "must not execute while preparing"
            );
            (200, info.to_string())
        })
        .await;
        let result = Jobs::default().prepare(base, intent.clone()).await;
        match case {
            "ok" => assert!(result.is_ok(), "{result:?}"),
            "old target schema" => assert!(result.unwrap_err().contains("0.5.52")),
            _ => assert!(result
                .unwrap_err()
                .contains("open_h3_regenerate_native.safetensors")),
        }
        task.abort();
    }
}

fn h3_regenerate_prepare_nodes(intent: &Value) -> Value {
    let graph = compile(intent).unwrap();
    let mut all = nodes();
    for node in graph.as_object().unwrap().values() {
        let class = node["class_type"].as_str().unwrap();
        if all.get(class).is_none() {
            all[class] = json!({});
        }
    }
    all["DaSiWa_EnhancedVideoCombine"]["output"] = json!(["IMAGE", "STRING"]);
    all["DEAS_VideoPostprocessGate"] = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
    for (field, names) in crate::jobs_video::requirements(intent) {
        if names.is_empty() {
            continue;
        }
        let (node, input) = match field {
            "diffusionModels" => ("UNETLoader", "unet_name"),
            "textEncoders" => ("CLIPLoader", "clip_name"),
            "clipTypes" => ("CLIPLoader", "type"),
            "vaes" => ("VAELoader", "vae_name"),
            "images" => ("LoadImage", "image"),
            "h3LatentUpscaleModels" => ("DaSiWaH3TiledUpscale", "upscale_model"),
            "loras" => ("LoraLoader", "lora_name"),
            _ => unreachable!("{field}"),
        };
        all[node]["input"]["required"][input] = json!([names]);
    }
    all["KSampler"]["input"]["required"]["sampler_name"] = json!([[intent["sampler"]]]);
    all["KSampler"]["input"]["required"]["scheduler"] = json!([[intent["scheduler"]]]);
    all["DaSiWaH3HiResRegenerate"]["input"]["required"]["target"] =
        json!([["1080P", "2K", "4K", "Original"]]);
    all
}

pub(crate) async fn capture_h3_prompt_post(intent: Value) -> Value {
    use tokio::sync::mpsc::{error::TryRecvError, unbounded_channel};

    let _gate = crate::resources::fence_test_gate();
    let info = h3_regenerate_prepare_nodes(&intent);
    let refmods: Vec<_> = approved_refmod_entries(&intent["movieApproval"]).unwrap().into_iter()
        .flatten().map(|(name, kinds)| json!({"name":name,"kinds":kinds})).collect();
    let expects_library = !refmods.is_empty();
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let backend_reads = reads.clone();
    let (sent, mut received) = unbounded_channel();
    let (base, task) = server(move |path, body| match path.as_str() {
        "GET /comfy/dasiwa/refmods HTTP/1.1" => {
            backend_reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            (200, json!(refmods).to_string())
        }
        "GET /comfy/api/object_info HTTP/1.1" | "GET /comfy/object_info HTTP/1.1" => (200, info.to_string()),
        "POST /comfy/prompt HTTP/1.1" => {
            sent.send(body).unwrap();
            (
                200,
                json!({"prompt_id":PROMPT_ID,"number":0,"node_errors":{}}).to_string(),
            )
        }
        _ => panic!("unexpected fixture request: {path}"),
    })
    .await;
    let jobs = Jobs::default();
    let plan = jobs.prepare(base, intent).await.expect("prepare H3 take");
    let id = plan["id"].as_str().unwrap().to_owned();
    assert!(matches!(received.try_recv(), Err(TryRecvError::Empty)));
    assert!(jobs
        .submit(id.clone(), false)
        .await
        .unwrap_err()
        .contains("confirmation"));
    assert!(matches!(received.try_recv(), Err(TryRecvError::Empty)));
    let job = jobs.submit(id.clone(), true).await.expect("submit H3 take");
    assert_eq!(job["promptId"], PROMPT_ID);
    let captured = received.try_recv().expect("received the authorized POST");
    assert_eq!(captured["prompt"], plan["graph"], "native prepared graph");
    assert!(jobs.submit(id, true).await.is_err(), "a plan is single-use");
    assert!(
        matches!(received.try_recv(), Err(TryRecvError::Empty)),
        "only one authorized POST"
    );
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), if expects_library { 2 } else { 0 });
    task.abort();
    captured
}

#[tokio::test]
async fn h3_stream_prepare_requires_its_actual_lazy_saver_not_the_rgb_gate() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["streamDecode"] = json!(true);
    intent["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    let mut all = h3_regenerate_prepare_nodes(&intent);
    all.as_object_mut()
        .unwrap()
        .remove("DEAS_VideoPostprocessGate");
    let mut required = json!({"samples":["LATENT",{"lazy":true}],"vae":["VAE"],"audio_vae":["VAE"],"frame_rate":["FLOAT"],"quality":["INT"],"filename_prefix":["STRING"]});
    for key in [
        "save_metadata",
        "save_output",
        "crop_to_audio",
        "save_first_frame",
        "save_last_frame",
    ] {
        required[key] = json!(["BOOLEAN"]);
    }
    for (key, choices) in [
        ("codec", json!(crate::jobs_video::CODECS)),
        ("container", json!(crate::jobs_video::CONTAINERS)),
        ("bit_depth", json!(crate::jobs_video::BIT_DEPTHS)),
        ("audio_codec", json!(crate::jobs_video::AUDIO_CODECS)),
        ("audio_bitrate", json!(crate::jobs_video::AUDIO_BITRATES)),
        ("log_level", json!(["Standard", "Verbose"])),
    ] {
        required[key] = json!([choices]);
    }
    all["DEAS_H3StreamVideoSave"] = json!({"input":{"required":required,"optional":{"baseline":["STRING",{"default":""}],"seed":["INT"]}},"output":["IMAGE","STRING"],"output_node":true});
    for case in ["compatible", "missing", "eager samples", "lazy baseline"] {
        let mut info = all.clone();
        match case {
            "missing" => {
                info.as_object_mut()
                    .unwrap()
                    .remove("DEAS_H3StreamVideoSave");
            }
            "eager samples" => {
                info["DEAS_H3StreamVideoSave"]["input"]["required"]["samples"][1]["lazy"] =
                    json!(false)
            }
            "lazy baseline" => {
                info["DEAS_H3StreamVideoSave"]["input"]["optional"]["baseline"][1]["lazy"] =
                    json!(true)
            }
            _ => {}
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(
                path, "GET /comfy/object_info HTTP/1.1",
                "prepare must never execute"
            );
            (200, info.to_string())
        })
        .await;
        let result = Jobs::default().prepare(base, intent.clone()).await;
        if case == "compatible" {
            assert!(result.is_ok(), "{result:?}");
        } else {
            assert!(
                result.unwrap_err().contains("DEAS_H3StreamVideoSave"),
                "{case}"
            );
        }
        task.abort();
    }
}

#[tokio::test]
async fn h3_low_vram_tiling_overrides_need_the_0_5_62_pack_but_defaults_never_block() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["latentUpscale"] =
        json!({"model":"minimax_h3_latent_upscaler.safetensors","scale":2,"steps":1,"denoise":0.2});
    let all = h3_regenerate_prepare_nodes(&intent);
    // DaSiWa node pack 0.5.62: nodes_minimax_h3_tiled_upscale.py::LOW_VRAM_INPUTS.
    let low_vram = json!({
        "temporal_join":[["crossfade","prefix"],{"default":"crossfade"}],
        "tile_references":[["full","crop_video","crop_all"],{"default":"full"}],
        "tile_memory_estimate":["BOOLEAN",{"default":true}],
        "weight_residency":[["auto","keep","stream"],{"default":"auto"}],
        "max_resident_gb":["FLOAT",{"default":0.0}]
    });
    for case in ["older pack", "compatible"] {
        let mut info = all.clone();
        if case == "compatible" {
            info["DaSiWaH3TiledUpscale"]["input"]["optional"] = low_vram.clone();
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(
                path, "GET /comfy/object_info HTTP/1.1",
                "prepare must not execute"
            );
            (200, info.to_string())
        })
        .await;
        let jobs = Jobs::default();
        // The default prefix join and one-tile estimate are emitted for every pack; older packs ignore them.
        let plan = jobs.prepare(base.clone(), intent.clone()).await.unwrap();
        assert_eq!(
            plan["graph"]["U"]["inputs"]["temporal_join"],
            json!("prefix")
        );
        assert_eq!(
            plan["graph"]["U"]["inputs"]["tile_memory_estimate"],
            json!(true)
        );
        for advanced in [
            json!({"temporalJoin":"crossfade"}),
            json!({"tileReferences":"crop_video"}),
            json!({"weightResidency":"stream"}),
            json!({"maxResidentGb":4.0}),
        ] {
            let mut request = intent.clone();
            request["latentUpscale"]["advanced"] = advanced.clone();
            let result = jobs.prepare(base.clone(), request.clone()).await;
            if case == "compatible" {
                assert_eq!(result.unwrap()["graph"], compile(&request).unwrap());
            } else {
                let err = result.unwrap_err();
                assert!(
                    err.contains("node pack 0.5.62")
                        && err.contains("temporal_join")
                        && err.contains("Backend → Upgrade"),
                    "{advanced}: {err}"
                );
                let session = jobs.lock().unwrap();
                assert!(session.plan.is_none() && session.preparing.is_none());
            }
        }
        task.abort();
    }
}

#[tokio::test]
async fn h3_regenerate_tuning_prepare_requires_compatible_optional_inputs() {
    for target in ["1080P", "2K", "4K", "Original"] {
        let mut intent = crate::jobs_video::tests::h3();
        intent["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_2d_conv_v1.safetensors",
            "regenerate":{"lora":"open_h3_regenerate_native.safetensors","target":target}});
        if target == "Original" {
            intent["latentUpscale"]["model"] = json!("interpolation");
        }
        let all = h3_regenerate_prepare_nodes(&intent);
        // DaSiWa node pack 0.5.55: nodes/nodes_minimax_h3_regenerate.py::INPUT_TYPES.
        let optional = json!({"denoise":["FLOAT",{"default":1.0,"min":0.0,"max":1.0}],
            "upscale_sharpness":["INT",{"default":1,"min":1,"max":6}]});
        for case in [
            "legacy",
            "denoise only",
            "sharpness only",
            "bad denoise",
            "bad sharpness",
            "compatible",
        ] {
            let mut info = all.clone();
            let inputs = &mut info["DaSiWaH3HiResRegenerate"]["input"]["optional"];
            *inputs = optional.clone();
            match case {
                "legacy" => *inputs = json!({}),
                "denoise only" => {
                    inputs.as_object_mut().unwrap().remove("upscale_sharpness");
                }
                "sharpness only" => {
                    inputs.as_object_mut().unwrap().remove("denoise");
                }
                "bad denoise" => inputs["denoise"][1]["max"] = json!(0.9),
                "bad sharpness" => inputs["upscale_sharpness"][0] = json!("FLOAT"),
                _ => {}
            }
            let (base, task) = server(move |path, _| {
                assert_eq!(
                    path, "GET /comfy/object_info HTTP/1.1",
                    "prepare must not execute"
                );
                (200, info.to_string())
            })
            .await;
            let jobs = Jobs::default();
            for strength in [None, Some(0.0), Some(1.3), Some(2.0)] {
                let mut legacy = intent.clone();
                if let Some(strength) = strength {
                    legacy["latentUpscale"]["regenerate"]["strength"] = json!(strength);
                }
                let graph = compile(&legacy).unwrap();
                assert!(graph["U"]["inputs"].get("denoise").is_none());
                assert!(graph["U"]["inputs"].get("upscale_sharpness").is_none());
                let plan = jobs.prepare(base.clone(), legacy).await.unwrap();
                assert_eq!(plan["graph"], graph, "{target}: {case}: {strength:?}");
            }
            for tuning in [
                json!({"denoise":0}),
                json!({"denoise":1}),
                json!({"sharpness":1}),
                json!({"sharpness":6}),
                json!({"denoise":0.35,"sharpness":4}),
            ] {
                let mut request = intent.clone();
                request["latentUpscale"]["regenerate"]
                    .as_object_mut()
                    .unwrap()
                    .extend(tuning.as_object().unwrap().clone());
                let graph = compile(&request).unwrap();
                let result = jobs.prepare(base.clone(), request.clone()).await;
                if case == "compatible" {
                    let plan = result.unwrap();
                    assert_eq!(plan["graph"], graph);
                    assert_eq!(plan["intent"], request);
                } else {
                    let err = result.unwrap_err();
                    assert!(
                        err.contains("node pack 0.5.55")
                            && err.contains("denoise")
                            && err.contains("upscale_sharpness")
                            && err.contains("Backend → Upgrade")
                            && err.contains("restart the backend"),
                        "{target}: {case}: {tuning}: {err}"
                    );
                    let session = jobs.lock().unwrap();
                    assert!(session.plan.is_none() && session.preparing.is_none());
                }
            }
            task.abort();
        }
    }
}

#[tokio::test]
async fn h3_regenerate_tuning_prepare_preserves_older_capability_remedies() {
    for target in ["2K", "Original"] {
        let mut intent = crate::jobs_video::tests::h3();
        intent["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_2d_conv_v1.safetensors",
            "regenerate":{"lora":"open_h3_regenerate_native.safetensors","target":target}});
        if target == "Original" {
            intent["latentUpscale"]["model"] = json!("interpolation");
        }
        let all = h3_regenerate_prepare_nodes(&intent);
        intent["latentUpscale"]["regenerate"]["denoise"] = json!(0);
        intent["latentUpscale"]["regenerate"]["sharpness"] = json!(1);
        for case in ["missing node", "old target"] {
            let mut info = all.clone();
            if case == "missing node" {
                info.as_object_mut()
                    .unwrap()
                    .remove("DaSiWaH3HiResRegenerate");
            } else {
                if target != "Original" {
                    continue;
                }
                info["DaSiWaH3HiResRegenerate"]["input"]["required"]["target"] =
                    json!([["1080P", "2K", "4K"]]);
            }
            let (base, task) = server(move |path, _| {
                assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
                (200, info.to_string())
            })
            .await;
            let err = Jobs::default()
                .prepare(base, intent.clone())
                .await
                .unwrap_err();
            task.abort();
            assert!(
                err.contains(if case == "missing node" {
                    "node pack 0.5.50"
                } else {
                    "node pack 0.5.52"
                }),
                "{err}"
            );
            assert!(!err.contains("0.5.55"), "{err}");
        }
    }
}

#[tokio::test]
async fn h3_regenerate_prepare_names_the_node_pack_and_requires_the_lora() {
    let mut intent = crate::jobs_video::tests::h3();
    intent["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
        "regenerate":{"lora":"open_h3_regenerate_2k_native_svd.safetensors","target":"2K"}});
    let all = h3_regenerate_prepare_nodes(&intent);
    for case in ["ok", "old pack", "no lora"] {
        let mut info = all.clone();
        match case {
            "old pack" => {
                info.as_object_mut()
                    .unwrap()
                    .remove("DaSiWaH3HiResRegenerate");
            }
            "no lora" => {
                info["LoraLoader"]["input"]["required"]["lora_name"] =
                    json!([["other.safetensors"]])
            }
            _ => {}
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(
                path, "GET /comfy/object_info HTTP/1.1",
                "prepare must not execute"
            );
            (200, info.to_string())
        })
        .await;
        let result = Jobs::default().prepare(base, intent.clone()).await;
        match case {
            "ok" => assert!(result.is_ok(), "{result:?}"),
            "old pack" => assert!(result.unwrap_err().contains("node pack 0.5.50"), "{case}"),
            _ => assert!(
                result
                    .unwrap_err()
                    .contains("open_h3_regenerate_2k_native_svd.safetensors"),
                "{case}"
            ),
        }
        task.abort();
    }
}

#[tokio::test]
async fn video_postprocess_prepare_requires_the_baseline_first_gate() {
    let plain = crate::jobs_video::tests::ltx();
    let mut post = plain.clone();
    post["videoPost"] = json!({"upscaleModel":"2x-Sharp.safetensors"});
    let mut latent = plain.clone();
    latent["latentUpscale"] = json!({"model":"ltx-spatial-upscaler.safetensors","scale":2});
    let graph = compile(&post).unwrap();
    let mut all = json!({"UNETLoader":{"input":{"required":{"unet_name":[["LTX2/ltx.safetensors"]]}}},
        "CLIPLoader":{"input":{"required":{"clip_name":[["gemma_3_12B_it_fp8.safetensors","ltx-2.3_text_projection_bf16.safetensors"]],"type":[["ltxv"]]}}},
        "VAELoader":{"input":{"required":{"vae_name":[["LTX2/video_vae.safetensors","LTX2/audio_vae.safetensors"]]}}},
        "DualCLIPLoader":{"input":{"required":{"clip_name1":[["gemma_3_12B_it_fp8.safetensors","ltx-2.3_text_projection_bf16.safetensors"]],"type":[["ltxv"]]}}},
        "KSampler":{"input":{"required":{"sampler_name":[["euler_cfg_pp"]],"scheduler":[["linear_quadratic"]]}}},
        "LatentUpscaleModelLoader":{"input":{"required":{"model_name":[["ltx-spatial-upscaler.safetensors"]]}}},
        "LTXVLatentUpsampler":{},
        "UpscaleModelLoader":{"input":{"required":{"model_name":["COMBO",{"multiselect":false,"options":["2x-Sharp.safetensors"]}]}}},
        "DaSiWa_EnhancedVideoCombine":{"output":["IMAGE","STRING"]},
        "DEAS_VideoPostprocessGate":{"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]}});
    for n in graph.as_object().unwrap().values() {
        let name = n["class_type"].as_str().unwrap();
        if all.get(name).is_none() {
            all[name] = json!({});
        }
    }
    for case in [
        "compatible",
        "oldSaver",
        "missingGate",
        "eagerGate",
        "noAudioGate",
    ] {
        let mut info = all.clone();
        if case == "oldSaver" {
            // A saver without the filename socket cannot prove the baseline finished.
            info["DaSiWa_EnhancedVideoCombine"]["output"] = json!(["IMAGE"]);
        }
        match case {
            "missingGate" => {
                info.as_object_mut()
                    .unwrap()
                    .remove("DEAS_VideoPostprocessGate");
            }
            "eagerGate" => {
                info["DEAS_VideoPostprocessGate"]["input"]["required"]["image"] = json!(["IMAGE"]);
            }
            "noAudioGate" => {
                info["DEAS_VideoPostprocessGate"]["input"]
                    .as_object_mut()
                    .unwrap()
                    .remove("optional");
            }
            _ => {}
        }
        let (base, task) = server(move |_, _| (200, info.to_string())).await;
        let jobs = Jobs::default();
        assert!(jobs.prepare(base.clone(), plain.clone()).await.is_ok());
        let latent_result = jobs.prepare(base.clone(), latent.clone()).await;
        let result = jobs.prepare(base, post.clone()).await;
        task.abort();
        if case == "compatible" {
            assert_eq!(
                latent_result.unwrap()["graph"]["7"]["inputs"]["images"],
                json!(["PG", 0])
            );
            let g = &result.unwrap()["graph"];
            assert_eq!(g["PG"]["inputs"]["baseline"], json!(["B7", 1]));
            assert_eq!(g["PG"]["inputs"]["image"], json!(["PM", 0]));
            assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
        } else {
            assert!(result.unwrap_err().contains("baseline-first lazy gate"));
            assert!(latent_result
                .unwrap_err()
                .contains("baseline-first lazy gate"));
        }
    }
}

#[tokio::test]
async fn seamless_loop_prepare_requires_the_audio_aware_node_and_its_model() {
    let mut post = crate::jobs_video::tests::ltx();
    post["videoPost"] =
        json!({"loop":{"backend":"rife","model":"rife_v4.26.safetensors","audio":"crossfade"}});
    let graph = compile(&post).unwrap();
    let new_loop = json!({"input":{"required":{"images":["IMAGE"]},"optional":{"audio":["AUDIO"],"frame_rate":["FLOAT"],
        "audio_loop":[["Crossfade","Beat-aware"]]}},"output":["IMAGE","AUDIO"]});
    let mut all = json!({"UNETLoader":{"input":{"required":{"unet_name":[["LTX2/ltx.safetensors"]]}}},
        "CLIPLoader":{"input":{"required":{"clip_name":[["gemma_3_12B_it_fp8.safetensors","ltx-2.3_text_projection_bf16.safetensors"]],"type":[["ltxv"]]}}},
        "VAELoader":{"input":{"required":{"vae_name":[["LTX2/video_vae.safetensors","LTX2/audio_vae.safetensors"]]}}},
        "DualCLIPLoader":{"input":{"required":{"clip_name1":[["gemma_3_12B_it_fp8.safetensors","ltx-2.3_text_projection_bf16.safetensors"]],"type":[["ltxv"]]}}},
        "KSampler":{"input":{"required":{"sampler_name":[["euler_cfg_pp"]],"scheduler":[["linear_quadratic"]]}}},
        "FrameInterpolationModelLoader":{"input":{"required":{"model_name":[["rife_v4.26.safetensors"]]}}},
        "DaSiWa_EnhancedVideoCombine":{"output":["IMAGE","STRING"]},
        "DaSiWa_SeamlessLoop":new_loop,
        "DEAS_VideoPostprocessGate":{"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]}});
    for n in graph.as_object().unwrap().values() {
        let name = n["class_type"].as_str().unwrap();
        if all.get(name).is_none() {
            all[name] = json!({});
        }
    }
    for case in ["new", "old", "noModel"] {
        let mut info = all.clone();
        match case {
            // Installed 0.5.40 pack: IMAGE in/out only.
            "old" => {
                info["DaSiWa_SeamlessLoop"] =
                    json!({"input":{"required":{"images":["IMAGE"]}},"output":["IMAGE"]})
            }
            "noModel" => {
                info["FrameInterpolationModelLoader"]["input"]["required"]["model_name"] =
                    json!([["film.pth"]])
            }
            _ => {}
        }
        let (base, task) = server(move |_, _| (200, info.to_string())).await;
        let result = Jobs::default().prepare(base, post.clone()).await;
        task.abort();
        match case {
            "new" => {
                let g = &result.unwrap()["graph"];
                assert_eq!(g["LP"]["inputs"]["audio"], json!(["AD", 0]));
                assert_eq!(g["7"]["inputs"]["audio"], json!(["PG", 1]));
            }
            "old" => {
                let e = result.unwrap_err();
                assert!(
                    e.contains("DaSiWa_SeamlessLoop")
                        && e.contains("Update ComfyUI and the node packs via Backend"),
                    "{e}"
                );
            }
            _ => assert!(result.unwrap_err().contains("rife_v4.26.safetensors")),
        }
    }
}

#[tokio::test]
async fn music_prepare_dispatches_without_image_fallbacks_and_reads_audio_outputs() {
    let t2m = crate::jobs_music::tests::full();
    let cover: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/music/cover.intent.json")).unwrap();
    let graph = compile(&t2m).unwrap();
    assert_eq!(graph["7"]["class_type"], "SaveAudioAdvanced");
    assert!(graph
        .as_object()
        .unwrap()
        .values()
        .all(|n| n["class_type"] != "SaveImage"));
    // Captured from the installed core (A6 gate): V1 checkpoint combo, V3 encoder combo, DynamicCombo saver.
    let mut all = json!({"CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["yue2.safetensors","sd/model.safetensors"]]}}},
        "AudioEncoderLoader":{"input":{"required":{"audio_encoder_name":["COMBO",{"multiselect":false,"options":["sheetsage2_bf16.safetensors","../x.safetensors"]}]}}},
        "LoadAudio":{"input":{"required":{"audio":["COMBO",{"options":["tone.flac"]}]}}},
        "KSampler":{"input":{"required":{"sampler_name":[["dpm_2"]],"scheduler":[["sgm_uniform"]]}}},
        "DaSiWa_MetadataImageSaver":{},"DaSiWa_MetadataConfig":{}});
    for n in crate::jobs_music::MUSIC_NODES {
        if all.get(n).is_none() {
            all[n] = json!({});
        }
    }
    let without = {
        let mut m = all.clone();
        m.as_object_mut().unwrap().remove("YuE2GenerateABC");
        m
    };
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let (base, server) = server(move |path, _| {
        assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
        let n = seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (
            200,
            if n == 0 { without.clone() } else { all.clone() }.to_string(),
        )
    })
    .await;
    let jobs = Jobs::default();
    let err = jobs.prepare(base.clone(), t2m.clone()).await.unwrap_err();
    assert!(
        err.contains("nodes") && err.contains("YuE2GenerateABC"),
        "{err}"
    );
    let plan = jobs.prepare(base.clone(), t2m.clone()).await.unwrap();
    assert_eq!(plan["graph"]["7"]["class_type"], "SaveAudioAdvanced");
    assert_eq!(plan["intent"], t2m);
    assert!(plan["graph"].get("M").is_some() && plan["graph"].get("A").is_some());
    // Cover: the fresh upload name is not in the stale LoadAudio combo; the encoder must be listed.
    let plan = jobs.prepare(base.clone(), cover.clone()).await.unwrap();
    assert_eq!(
        plan["graph"]["I"]["inputs"]["audio"],
        "deas-input-source.mp4"
    );
    let mut other = cover.clone();
    other["audioEncoder"] = json!("missing.safetensors");
    let err = jobs.prepare(base.clone(), other).await.unwrap_err();
    assert!(
        err.contains("audioEncoders") && err.contains("missing.safetensors"),
        "{err}"
    );
    let mut other = t2m.clone();
    other["checkpoint"] = json!("sd/other.safetensors");
    assert!(jobs
        .prepare(base, other)
        .await
        .unwrap_err()
        .contains("checkpoints"));
    assert!(calls.load(std::sync::atomic::Ordering::SeqCst) >= 5);
    server.abort();
    // History: SaveAudioAdvanced lists FLAC descriptors under `audio` (A6-captured shape).
    let e = json!({"outputs":{"7":{"audio":[{"filename":"YuE2_00001.flac","subfolder":"raw","type":"output"}]},
        "foreign":{"audio":[{"filename":"foreign.flac","subfolder":"raw","type":"output"}]}}});
    let o = outputs(&e).unwrap();
    assert_eq!(
        o,
        json!([{"filename":"YuE2_00001.flac","subfolder":"raw","type":"output"}])
            .as_array()
            .unwrap()
            .clone()
    );
    assert!(outputs(&json!({"outputs":{"7":{"audio":[{"filename":"../escape.flac","subfolder":"raw","type":"output"}]}}})).is_err());
    assert!(outputs(
        &json!({"outputs":{"7":{"audio":[{"filename":"a.flac","subfolder":"raw","type":"temp"}]}}})
    )
    .is_err());
    assert!(outputs(&json!({"outputs":{"7":{"audio":{"filename":"a.flac"}}}})).is_err());
    let many: Vec<Value> = (0..65)
        .map(|n| json!({"filename":format!("a{n}.flac"),"subfolder":"raw","type":"output"}))
        .collect();
    assert!(outputs(&json!({"outputs":{"7":{"audio":many}}})).is_err());
    assert_eq!(
        outputs(&json!({"outputs":{"7":{"audio":[]}}}))
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn invalid_intents_cannot_smuggle_graphs_or_unbounded_inputs() {
    for field in intent().as_object().unwrap().keys() {
        let mut value = intent();
        value.as_object_mut().unwrap().remove(field);
        assert!(compile(&value).is_err(), "missing {field}");
    }
    for (field, bad) in [
        ("graph", json!({})),
        ("version", json!("1")),
        ("recipeId", json!("Director")),
        ("positivePrompt", json!("x".repeat(16385))),
        ("negativePrompt", json!("\0")),
        ("positivePrompt", json!("😀".repeat(8193))),
        ("positivePrompt", json!(false)),
        ("checkpoint", json!("../model")),
        ("checkpoint", json!("/model")),
        ("checkpoint", json!("dir\\..\\model")),
        ("checkpoint", json!(" model")),
        ("checkpoint", json!("dir//model")),
        ("checkpoint", json!("https://host/model")),
        ("checkpoint", json!("a".repeat(256))),
        ("checkpoint", json!("")),
        ("seed", json!(9_007_199_254_740_992_u64)),
        ("seed", json!(-1)),
        ("seed", json!(0.5)),
        ("width", json!(65)),
        ("width", json!(8200)),
        ("height", json!(4)),
        ("steps", json!(151)),
        ("steps", json!(0)),
        ("cfg", json!(30.1)),
        ("cfg", json!("7")),
        ("sampler", json!("../other")),
        ("scheduler", json!(null)),
        ("outputPrefix", json!("../x")),
        ("outputPrefix", json!("")),
        ("outputPrefix", json!("a".repeat(181))),
        ("outputPrefix", json!("image.")),
    ] {
        let mut value = intent();
        value[field] = bad;
        assert!(compile(&value).is_err(), "accepted {field}: {value}");
    }
    let mut edge = intent();
    edge["positivePrompt"] = json!("😀".repeat(8192));
    edge["cfg"] = json!(0.25);
    edge["seed"] = json!(9_007_199_254_740_991_u64);
    edge["version"] = json!(1.0);
    assert!(compile(&edge).is_ok());
}

#[test]
fn optional_loras_chain_between_checkpoint_and_sampler() {
    let mut with = intent();
    with["loras"] = json!([{"name":"style/a.safetensors","strength":0.8},{"name":"b.safetensors","strength":-1}]);
    let graph = compile(&with).unwrap();
    assert_eq!(graph["L1"]["inputs"]["model"], json!(["1", 0]));
    assert_eq!(graph["L2"]["inputs"]["clip"], json!(["L1", 1]));
    assert_eq!(graph["L2"]["inputs"]["strength_model"], json!(-1));
    assert_eq!(graph["5"]["inputs"]["model"], json!(["L2", 0]));
    assert_eq!(graph["2"]["inputs"]["clip"], json!(["L2", 1]));
    assert_eq!(graph["7"]["class_type"], "SaveImage");
    with["loras"] = json!([]);
    assert_eq!(compile(&with).unwrap(), compile(&intent()).unwrap());
    for bad in [
        json!("x"),
        json!([{"name":"../a","strength":1}]),
        json!([{"name":"a","strength":11}]),
        json!([{"name":"a","strength":1,"extra":1}]),
        json!(vec![json!({"name":"a","strength":1}); 9]),
    ] {
        with["loras"] = bad;
        assert!(compile(&with).is_err(), "accepted loras: {with}");
    }
}

#[test]
fn options_chain_model_patches_and_tile_the_vae() {
    let mut with = intent();
    with["loras"] = json!([{"name":"a.safetensors","strength":1}]);
    with["inputImage"] = json!("ref.png");
    with["denoise"] = json!(0.5);
    with["options"] = json!({"attention":"comfy kitchen attention","cache":{"node":"EasyCache","threshold":0.2},"compile":"inductor","vaeTile":512});
    let graph = compile(&with).unwrap();
    assert_eq!(graph["A"]["inputs"]["model"], json!(["L1", 0]));
    assert_eq!(graph["A"]["inputs"]["attention"], "comfy kitchen attention");
    assert_eq!(graph["E"]["class_type"], "EasyCache");
    assert_eq!(graph["E"]["inputs"]["model"], json!(["A", 0]));
    assert_eq!(graph["T"]["inputs"]["model"], json!(["E", 0]));
    assert_eq!(graph["5"]["inputs"]["model"], json!(["T", 0]));
    assert_eq!(graph["6"]["class_type"], "VAEDecodeTiled");
    assert_eq!(graph["6"]["inputs"]["tile_size"], 512);
    assert_eq!(graph["9"]["class_type"], "VAEEncodeTiled");
    assert_eq!(graph["9"]["inputs"]["pixels"], json!(["8", 0]));
    let mut sage = intent();
    sage["options"] = json!({"sage":"sageattn_qk_int8_pv_fp8_cuda++"});
    assert_eq!(
        compile(&sage).unwrap()["5"]["inputs"]["model"],
        json!(["K", 0])
    );
    let mut empty = intent();
    empty["options"] = json!({});
    assert_eq!(compile(&empty).unwrap(), compile(&intent()).unwrap());
    for bad in [
        json!({"attention":"pytorch attention","sage":"auto"}),
        json!({"fp16Accumulation":true}),
        json!({"cache":{"node":"TeaCache","threshold":0.2}}),
        json!({"cache":{"node":"EasyCache","threshold":4}}),
        json!({"vaeTile":500}),
        json!({"vaeTile":128}),
        json!({"attention":" padded"}),
        json!({"unknown":true}),
        json!([]),
    ] {
        empty["options"] = bad;
        assert!(compile(&empty).is_err(), "accepted options: {empty}");
    }
}

#[test]
fn diagnostic_availability_ignores_windows_separators() {
    let available = [
        "Anima/dasiwaAnima_obsidianArchivesV2+Int8.safetensors",
        "top.safetensors",
    ]
    .map(|s| json!(s));
    for field in ["diffusionModels", "checkpoints"] {
        assert!(listed(
            &available,
            field,
            "Anima\\dasiwaAnima_obsidianArchivesV2+Int8.safetensors"
        ));
        assert!(listed(
            &available,
            field,
            "Anima/dasiwaAnima_obsidianArchivesV2+Int8.safetensors"
        ));
        assert!(listed(&available, field, "top.safetensors"));
        assert!(!listed(&available, field, "Anima\\other.safetensors"));
    }
    assert!(listed(
        &[],
        "images",
        "deas-inputs/550e8400-e29b-41d4-a716-446655440000.png"
    ));
    assert!(!listed(&[], "diffusionModels", "deas-inputs/x.safetensors"));
}

#[tokio::test]
async fn prepare_wrong_loader_folder_blocks_submission_and_preserves_missing_errors() {
    for split in [false, true] {
        let (field, expected, wrong) = if split {
            (
                "diffusionModels",
                "models/diffusion_models",
                "models/checkpoints",
            )
        } else {
            (
                "checkpoints",
                "models/checkpoints",
                "models/diffusion_models",
            )
        };
        for (selected, listed_name) in [
            (
                r"Anima\model+Int8.safetensors",
                "Anima/model+Int8.safetensors",
            ),
            (
                "Anima/model+Int8.safetensors",
                r"Anima\model+Int8.safetensors",
            ),
        ] {
            for placement in ["wrong", "neither", "different", "both", "expected"] {
                let mut value = intent();
                value["checkpoint"] = json!(selected);
                if split {
                    value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"anima","vae":"vae.safetensors"});
                }
                let mut info = nodes();
                info["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"][0] = json!([]);
                info["UNETLoader"] = json!({"input":{"required":{"unet_name":[[]]}}});
                info["CLIPLoader"] = json!({"input":{"required":{"clip_name":[["encoder.safetensors"]],"type":[["anima"]]}}});
                info["VAELoader"] =
                    json!({"input":{"required":{"vae_name":[["vae.safetensors"]]}}});
                for (node, input, is_expected) in [
                    ("UNETLoader", "unet_name", split),
                    ("CheckpointLoaderSimple", "ckpt_name", !split),
                ] {
                    info[node]["input"]["required"][input][0] = if placement == "both"
                        || (is_expected && placement == "expected")
                        || (!is_expected && placement == "wrong")
                    {
                        json!([listed_name])
                    } else if !is_expected && placement == "different" {
                        json!(["Other/model+Int8.safetensors"])
                    } else {
                        json!([])
                    };
                }
                let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                let observed = reads.clone();
                let (base, task) = server(move |path, _| {
                    assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
                    observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    (200, info.to_string())
                })
                .await;
                let jobs = Jobs::default();
                let result = jobs.prepare(base, value).await;
                if matches!(placement, "both" | "expected") {
                    let graph = &result.unwrap()["graph"];
                    assert_eq!(
                        graph["1"]["class_type"],
                        if split {
                            "UNETLoader"
                        } else {
                            "CheckpointLoaderSimple"
                        }
                    );
                } else {
                    let error = result.unwrap_err();
                    if placement == "wrong" {
                        assert!(error.starts_with("MODEL_WRONG_FOLDER:"), "{error}");
                        assert!(error.contains(selected), "{error}");
                        assert!(error.contains(&format!("expected {expected}")), "{error}");
                        assert!(error.contains(&format!("listed in {wrong}")), "{error}");
                        assert!(error.contains("Move"), "{error}");
                    } else {
                        assert_eq!(
                            error,
                            format!(
                                "Diagnostic {field} are not available on this backend: {selected}"
                            )
                        );
                    }
                    assert!(jobs.lock().unwrap().plan.is_none());
                    assert!(jobs.lock().unwrap().preparing.is_none());
                    assert!(jobs.submit("unprepared".into(), true).await.is_err());
                    assert!(jobs.lock().unwrap().job.is_none());
                }
                assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1);
                assert!(!task.is_finished());
                task.abort();
            }
        }
    }
}

#[test]
fn dasiwa_saver_replaces_save_image_only_when_both_nodes_exist() {
    let mut graph = compile(&intent()).unwrap();
    civitai_saver(
        &mut graph,
        &json!(["SaveImage", "DaSiWa_MetadataImageSaver"]),
        &json!({}),
    );
    assert_eq!(graph, compile(&intent()).unwrap());
    civitai_saver(
        &mut graph,
        &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
        &json!({}),
    );
    assert_eq!(graph["7"]["class_type"], "DaSiWa_MetadataImageSaver");
    assert_eq!(graph["7"]["inputs"]["filename_prefix"], "DEAS_test");
    assert_eq!(graph["7"]["inputs"]["metadata_config"], json!(["M", 0]));
    assert_eq!(graph["M"]["inputs"]["node_latent"], json!(["5", 0]));
}

#[test]
fn optional_input_image_switches_to_image_to_image() {
    let mut with = intent();
    with["inputImage"] = json!("ref.png");
    with["denoise"] = json!(0.6);
    let graph = compile(&with).unwrap();
    assert_eq!(graph["8"]["class_type"], "LoadImage");
    assert_eq!(graph["9"]["inputs"]["pixels"], json!(["8", 0]));
    assert_eq!(graph["5"]["inputs"]["latent_image"], json!(["9", 0]));
    assert_eq!(graph["5"]["inputs"]["denoise"], json!(0.6));
    assert!(graph.get("4").is_none());
    for (field, bad) in [
        ("denoise", json!(1.5)),
        ("inputImage", json!("../x.png")),
        ("inputImage", json!(" padded.png")),
        ("inputImage", json!("C:/x.png")),
    ] {
        let mut v = with.clone();
        v[field] = bad;
        assert!(compile(&v).is_err(), "accepted {field}: {v}");
    }
    let mut alone = intent();
    alone["denoise"] = json!(0.5);
    assert!(compile(&alone).is_err());
}

#[test]
fn input_mask_resamples_only_the_painted_area_and_composites_onto_the_source() {
    let mut with = intent();
    with["inputImage"] = json!("out.png [output]");
    with["denoise"] = json!(0.8);
    with["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    let graph = compile(&with).unwrap();
    assert_eq!(
        graph["W"]["inputs"],
        json!({"image":"deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png","channel":"red"})
    );
    assert_eq!(graph["5"]["inputs"]["latent_image"], json!(["X", 0]));
    assert_eq!(graph["X"]["inputs"]["samples"], json!(["9", 0]));
    assert_eq!(graph["Y"]["inputs"]["destination"], json!(["8", 0]));
    assert_eq!(graph["7"]["inputs"]["images"], json!(["Y", 0]));
    // The DaSiWa saver keeps the composite.
    let mut saver = graph.clone();
    civitai_saver(
        &mut saver,
        &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
        &json!({"imageFormat":"webp","imageCompression":10}),
    );
    assert_eq!(saver["7"]["inputs"]["images"], json!(["Y", 0]));
    assert_eq!(saver["7"]["inputs"]["file_format"], "webp");
    assert_eq!(saver["7"]["inputs"]["compression"], 10);
    let mut formatted = with.clone();
    formatted["imageFormat"] = json!("webp");
    assert!(compile(&formatted).is_ok());
    formatted["imageFormat"] = json!("gif");
    assert!(compile(&formatted).is_err());
    for bad in [
        json!("deas-masks/x.png"),
        json!("ref.png"),
        json!("deas-masks/../3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png"),
    ] {
        let mut v = with.clone();
        v["inputMask"] = bad;
        assert!(compile(&v).is_err(), "accepted {v}");
    }
    let mut resized = with.clone();
    resized["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
    assert!(
        compile(&resized).is_err(),
        "mask must match the unresized source"
    );
    let mut no_image = intent();
    no_image["inputMask"] = with["inputMask"].clone();
    assert!(compile(&no_image).is_err());
}

#[test]
fn the_mask_grammar_accepts_uuid_and_content_addressed_placements_and_nothing_else() {
    // PR12 decision 1 widens the mask placement grammar, never replaces it: the
    // uuid form the stock seam mints stays legal, and the content-addressed form
    // (the image rule's minted law: 64 LOWERCASE hex digits) joins it. Every wall
    // — compile, queue door, filter callers — consults this one predicate, so this
    // test pins the whole lockstep.
    assert!(mask_name(
        "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png"
    ));
    assert!(
        mask_name("deas-masks/3F2B1C4D-5E6F-4A7B-8C9D-0E1F2A3B4C5D.png"),
        "the uuid branch stays case-tolerant exactly as stock parses it"
    );
    assert!(mask_name(
        "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png"
    ));
    for bad in [
        // 63 and 65 hex digits: the length law is exact.
        "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3.png",
        "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3aa.png",
        // Uppercase hex: not the form `content_addressed_name` mints (`{:x}`).
        "deas-masks/9F2C6B1D4E7A8053C1B9D6F0E2A4C7891B3D5F0A2C4E6B8D0F1A3C5E7B9D1F3A.png",
        // A non-hex 64-char stem.
        "deas-masks/zz2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png",
        // The uuid form malformed (36 chars, no separators).
        "deas-masks/3f2b1c4d5e6f4a7b8c9d0e1f2a3b4c5d6e7f.png",
        // Wrong folder, wrong extension, bare stem, traversal, empty stem.
        "deas-inputs/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
        "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.jpg",
        "3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
        "deas-masks/../3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
        "deas-masks/x.png",
        "deas-masks/.png",
    ] {
        assert!(!mask_name(bad), "accepted {bad}");
    }
    // The sha256 predicate the ledger's field law rides.
    assert!(sha256_hex(
        "9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a"
    ));
    assert!(!sha256_hex(
        "9F2C6B1D4E7A8053C1B9D6F0E2A4C7891B3D5F0A2C4E6B8D0F1A3C5E7B9D1F3A"
    ));
    assert!(!sha256_hex("9f2c6b1d4e7a8053"));
    assert!(!sha256_hex(""));
}

#[test]
fn content_addressed_masks_compile_through_the_same_inpaint_arm() {
    // The compile wall consults the same widened predicate: a content-addressed
    // placement is an ordinary mask — same arm, same LoadImageMask node, same
    // unresized-source law.
    let mut with = intent();
    with["inputImage"] = json!("out.png [output]");
    with["denoise"] = json!(0.8);
    with["inputMask"] =
        json!("deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png");
    let graph = compile(&with).unwrap();
    assert_eq!(
        graph["W"]["inputs"],
        json!({"image":"deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png","channel":"red"})
    );
    // The near-forms refuse at the compile wall exactly as they refuse at the door.
    for bad in [
        "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3.png",
        "deas-masks/9F2C6B1D4E7A8053C1B9D6F0E2A4C7891B3D5F0A2C4E6B8D0F1A3C5E7B9D1F3A.png",
    ] {
        let mut v = with.clone();
        v["inputMask"] = json!(bad);
        assert!(compile(&v).is_err(), "accepted {bad}");
    }
}

#[test]
fn minimax_h3_edits_the_crop_as_first_frame_and_composites_frame_zero_back() {
    let mut i = intent();
    i["checkpoint"] = json!("MiniMaxH3/fl2va.safetensors");
    i["diffusion"] = json!({"textEncoder":"qwen3vl_32b_minimax_h3.safetensors","clipType":"minimax","vae":"MiniMaxH3/video_vae.safetensors"});
    i["h3Edit"] = json!({"shiftVideo":10,"shiftAudio":3});
    (i["steps"], i["cfg"], i["scheduler"]) = (json!(4), json!(1), json!("simple"));
    i["inputImage"] = json!("out.png [output]");
    i["denoise"] = json!(1);
    i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    i["maskBlur"] = json!(4);
    i["inpaintCrop"] =
        json!({"x":40,"y":20,"width":120,"height":80,"targetWidth":1024,"targetHeight":768});
    let g = compile(&i).unwrap();
    for gone in ["2", "3", "9", "X", "4"] {
        assert!(g.get(gone).is_none(), "{gone} left in the H3 graph");
    }
    assert_eq!(
        g["HE"]["inputs"],
        json!({"clip":["C",0],"vae":["V",0],"prompt":"a cat","width":1024,"height":768,"length":5,"first_frame":["IS",0]})
    );
    assert_eq!(
        g["SS"]["inputs"],
        json!({"model":["1",0],"shift_video":10,"shift_audio":3})
    );
    assert_eq!(
        g["B"]["inputs"],
        json!({"model":["SS",0],"conditioning":["HE",0]})
    );
    assert_eq!(
        g["Z"]["inputs"],
        json!({"model":["SS",0],"scheduler":"simple","steps":4,"denoise":1.0})
    );
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["HE", 1]));
    assert_eq!(g["6"]["inputs"]["samples"], json!(["SEP", 0]));
    assert_eq!(
        g["F"]["inputs"],
        json!({"image":["6",0],"batch_index":0,"length":1})
    );
    // Frame 0 replaces the image decode everywhere: rescaled to the crop, composited through the mask.
    assert_eq!(g["IR"]["inputs"]["image"], json!(["F", 0]));
    assert_eq!(g["Y"]["inputs"]["source"], json!(["IR", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["Y", 0]));
    // The metadata config must not reference the removed text encoders (ComfyUI: KeyError '2').
    let mut saver = g.clone();
    civitai_saver(
        &mut saver,
        &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
        &i,
    );
    assert_eq!(saver["M"]["inputs"]["node_positive"], json!(["HE", 0]));
    assert_eq!(saver["M"]["inputs"]["text_positive"], "a cat");
    assert!(saver["M"]["inputs"].get("node_negative").is_none());
    assert_eq!(saver["7"]["inputs"]["metadata_config"], json!(["M", 0]));
    let mut plain = i.clone();
    for k in ["inputMask", "maskBlur", "inpaintCrop"] {
        plain.as_object_mut().unwrap().remove(k);
    }
    plain["width"] = json!(1024);
    let g = compile(&plain).unwrap();
    assert_eq!(g["HE"]["inputs"]["first_frame"], json!(["8", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["F", 0]));
    let mut off = plain.clone();
    off["width"] = json!(1000);
    assert!(compile(&off).is_err(), "H3 canvas off its 32 px grid");
    for (k, v) in [
        ("h3Edit", Value::Null),
        ("sigmas", json!([1.0, 0.5, 0.2, 0.1, 0.0])),
        ("refine", json!({"width":1024,"height":768,"denoise":0.3})),
    ] {
        let mut bad = plain.clone();
        if v.is_null() {
            bad.as_object_mut().unwrap().remove(k);
        } else {
            bad[k] = v;
        }
        assert!(compile(&bad).is_err(), "accepted {k}");
    }
    let mut text = plain.clone();
    text.as_object_mut().unwrap().remove("inputImage");
    text.as_object_mut().unwrap().remove("denoise");
    assert!(
        compile(&text).is_err(),
        "H3 image recipe needs an input image"
    );
    let mut foreign = intent();
    foreign["h3Edit"] = json!({"shiftVideo":10,"shiftAudio":3});
    assert!(
        compile(&foreign).is_err(),
        "h3Edit outside the minimax encoder"
    );
}

pub(crate) fn h3_still_intent() -> Value {
    let mut i = intent();
    i["checkpoint"] = json!("MiniMaxH3/ref2va.safetensors");
    i["diffusion"] = json!({"textEncoder":"qwen3vl_32b_minimax_h3.safetensors","clipType":"minimax","vae":"MiniMaxH3/video_vae.safetensors"});
    i["h3Edit"] = json!({"shiftVideo":10,"shiftAudio":3});
    (i["width"], i["height"], i["steps"], i["scheduler"]) =
        (json!(1024), json!(768), json!(8), json!("simple"));
    i["inputImage"] = json!("src.png");
    i["denoise"] = json!(1);
    i["nativeImageReference"] = json!({"method":"minimax-h3","images":["jacket.png","pose.png"]});
    i
}

fn h3_face_block() -> Value {
    crate::jobs_face_refine::tests::block()
}

/// H3 Image→Image carries Hi-Res Regenerate: the same pinned recipe the video arm runs
/// (`DaSiWaH3HiResRegenerate` in place of `DaSiWaH3TiledUpscale`), on the still latent the
/// still arm already samples. The video arm's laws ride unchanged: the refiner chain keeps the
/// Workbench options but not the generation LoRAs, `refine_start` is always sent, and the
/// image-side wall (`jobs.rs`) still refuses a masked edit because the node rejects masked source.
#[test]
fn minimax_h3_still_edits_run_hi_res_regenerate_in_place_of_the_tiled_upscale() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["loras"] = json!([{"name":"MiniMaxH3/generation.safetensors","strength":0.7}]);
    i["latentUpscale"] = json!({"model":"interpolation","regenerate":{
        "lora":"MiniMaxH3/open_h3_regenerate_native.safetensors","target":"Original","strength":1.0,"start":0.6}});
    let g = compile(&i).unwrap();
    assert_eq!(g["U"]["class_type"], "DaSiWaH3HiResRegenerate");
    assert_eq!(g["U"]["inputs"]["target"], "Original");
    assert_eq!(g["U"]["inputs"]["upscale_model"], "interpolation");
    assert_eq!(
        g["U"]["inputs"]["lora_name"],
        "MiniMaxH3/open_h3_regenerate_native.safetensors"
    );
    assert_eq!(g["U"]["inputs"]["refine_start"], json!(0.6));
    assert_eq!(g["U"]["inputs"]["latent"], json!(["5", 0]));
    assert_eq!(g["U"]["inputs"]["conditioning"], json!(["HR", 0]));
    assert_eq!(g["U"]["inputs"]["noise"], json!(["N", 0]));
    // The merged regenerate LoRA already carries Turbo and Sharp, so the generation LoRA stays
    // off the refiner chain and on the base chain (the video arm's law).
    assert!(
        g.get("RL1").is_none(),
        "generation LoRA rode the refiner chain"
    );
    assert!(g.get("L1").is_some(), "generation LoRA left the base chain");
    // The still decode tail keeps its shape: upscale leg in, separate, decode, frame 0.
    assert_eq!(g["SEP"]["inputs"]["av_latent"], json!(["U", 0]));
    assert_eq!(g["6"]["inputs"]["samples"], json!(["SEP", 0]));
    assert_eq!(g["F"]["inputs"]["image"], json!(["6", 0]));
    for (label, mut bad) in [
        ("masked edit", {
            let mut m = i.clone();
            m["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
            m
        }),
        ("Original with a learned upscale model", {
            let mut m = i.clone();
            m["latentUpscale"]["model"] =
                json!("minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors");
            m
        }),
        ("regenerate start with denoise", {
            let mut m = i.clone();
            m["latentUpscale"]["regenerate"]["denoise"] = json!(0.4);
            m
        }),
        ("a target outside the pack's grid", {
            let mut m = i.clone();
            m["latentUpscale"]["regenerate"]["target"] = json!("8K");
            m
        }),
    ] {
        assert!(compile(&bad).is_err(), "accepted a regenerate on a {label}");
        bad.as_object_mut().unwrap().remove("latentUpscale");
        if label == "masked edit" {
            continue;
        }
    }
    // Do no harm: the same intent without the regenerate block compiles the plain still graph.
    let mut plain = i.clone();
    plain.as_object_mut().unwrap().remove("latentUpscale");
    let g = compile(&plain).unwrap();
    assert!(g.get("U").is_none(), "an upscale leg rode a plain still");
    assert!(
        g.get("RM").is_none(),
        "a refiner model loader rode a plain still"
    );
}

/// RefMods on an H3 Image→Image row. The node that carries the still today
/// (`MiniMaxH3ReferenceToVideo`) has no refmod input, and the pack loads refmod latents inside
/// `MiniMaxH3Director` — REF2VA is the only Director mode that does. So a refmod still composes
/// the Director at five frames: the same latent the plain still arm hand-builds (`align_frame_count(5)
/// == 5`, `video_latent_t(5) == 2` = the `LatentCut amount:2` result), the Director's own decode
/// pair, and frame 0 into the ordinary image saver. The plain still arm is untouched.
#[test]
fn minimax_h3_refmods_on_a_still_compose_the_director_and_save_frame_zero() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
        "ref2img": true,
        "refmods": [{"slot": 1, "name": "Lenna", "strength": 0.8, "description": "a face"}]
    });
    let g = compile(&i).unwrap();
    // The Director owns the take: REF2VA, five frames at the pack's still grid, the row's canvas.
    assert_eq!(g["D"]["class_type"], "MiniMaxH3Director");
    assert_eq!(g["D"]["inputs"]["mode"], "REF2VA");
    assert_eq!(g["D"]["inputs"]["width"], json!(1024));
    assert_eq!(g["D"]["inputs"]["height"], json!(768));
    assert_eq!(g["D"]["inputs"]["frame_rate"], json!(24));
    assert_eq!(
        g["D"]["inputs"]["duration"].as_f64().unwrap(),
        5.0 / 24.0,
        "five frames on the 24 fps grid"
    );
    assert_eq!(g["D"]["inputs"]["ref_image_size"], "match");
    assert_eq!(g["D"]["inputs"]["prompt"], "a cat");
    assert_eq!(g["D"]["inputs"]["ref2va_model"], json!(["1", 0]));
    let timeline: Value = serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap())
        .expect("the Director takes its timeline as a string");
    assert_eq!(timeline["version"], json!(1));
    assert_eq!(
        timeline["items"],
        json!([
            {"id":"src","type":"image","value":"src.png","slot":0,"order":0,"enabled":true},
            {"id":"ref1","type":"image","value":"jacket.png","slot":1,"order":1,"enabled":true},
            {"id":"ref2","type":"image","value":"pose.png","slot":2,"order":2,"enabled":true}
        ]),
        "the picture being edited leads, its references follow"
    );
    assert_eq!(
        timeline["refmods"],
        json!([{"slot":1,"name":"Lenna","enabled":true,"strength":0.8,"description":"a face"}])
    );
    assert_eq!(timeline["continuity"]["capture"], json!(false));
    // The mode's guide socket carries the conditioning, the still latent and the decode context.
    assert_eq!(
        g["DG"]["inputs"],
        json!({"clip":["C",0],"vae":["V",0],"guide":["D",0],"audio_vae":["AV",0]})
    );
    assert_eq!(
        g["AV"]["inputs"]["vae_name"],
        "MiniMaxH3/h3_audio_vae_fp32.safetensors"
    );
    // The Director supplies its own patched model at socket 5; the shift pair rides the row.
    assert_eq!(
        g["SS"]["inputs"],
        json!({"model":["D",5],"shift_video":10,"shift_audio":3})
    );
    assert_eq!(
        g["Z"]["inputs"],
        json!({"model":["SS",0],"scheduler":"simple","steps":8,"denoise":1.0})
    );
    assert_eq!(g["B"]["inputs"]["conditioning"], json!(["DG", 0]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["DG", 1]));
    // The Director's decode pair (plain decode without capture) and frame 0 as the picture.
    assert_eq!(
        g["SP"]["inputs"],
        json!({"sampled":["5",0],"context":["DG",2]})
    );
    assert_eq!(
        g["SD"]["inputs"],
        json!({"latent":["SP",0],"vae":["V",0],"audio_vae":["AV",0],"context":["SP",1]})
    );
    assert_eq!(
        g["F"]["inputs"],
        json!({"image":["SD",0],"batch_index":0,"length":1})
    );
    assert_eq!(g["7"]["inputs"]["images"], json!(["F", 0]));
    // Nothing of the plain still arm survives next to the Director, and no video container enters.
    for gone in ["2", "3", "6", "8", "9", "HE", "HR", "AS", "AC", "CA", "SEP"] {
        assert!(
            g.get(gone).is_none(),
            "{gone} left in the refmod still graph"
        );
    }
    for video in [
        "DaSiWa_EnhancedVideoCombine",
        "VHS_VideoCombine",
        "SaveVideo",
    ] {
        assert!(
            g.as_object()
                .unwrap()
                .values()
                .all(|node| node["class_type"] != json!(video)),
            "{video} rode a still"
        );
    }
    // What the Director's own schedule imposes. The schedule is PINED, not requested: a row that
    // asks for a partial denoise is served at the Director's own denoise, because the graph has no
    // strength dial on that path (`jobs_video::h3_schedule` builds the scheduler at denoise 1). The
    // door and the studio write the same 1 so no preview can promise a strength the graph ignores.
    let mut partial = i.clone();
    partial["denoise"] = json!(0.6);
    let pinned = compile(&partial)
        .expect("a partial denoise is served at the Director's pinned schedule, not refused");
    assert_eq!(
        pinned["Z"]["inputs"]["denoise"],
        json!(1.0),
        "the row's denoise cannot override the Director's schedule"
    );
    let mut noaudio = i.clone();
    noaudio["h3Edit"]
        .as_object_mut()
        .unwrap()
        .remove("audioVae");
    assert!(
        compile(&noaudio).is_err(),
        "the guide's audio socket needs a named VAE"
    );
    let mut badslot = i.clone();
    badslot["h3Edit"]["refmods"][0]["slot"] = json!(9);
    assert!(compile(&badslot).is_err(), "refmod slots stay 1-8");
    let mut strength = i.clone();
    strength["h3Edit"]["refmods"][0]["strength"] = json!(1.5);
    assert!(compile(&strength).is_err(), "refmod strength stays (0, 1]");
    // The keys with no leg on this path refuse, and they name the RefMod law rather than a
    // generic shape error: the Director encodes its own references (no second reference mechanism),
    // a still this composed has no masked-edit form, and the resize leg is not composed either —
    // the plain arm's ImageScale node is deleted here, the timeline's own input_scaling places the
    // picture, so an `inputResize` would validate, queue and be silently ignored.
    for (key, value) in [
        ("inputMask", json!("mask.png")),
        ("imageReference", json!({"images": ["extra.png"]})),
        (
            "inputResize",
            json!({"width": 512, "height": 512, "crop": "disabled"}),
        ),
    ] {
        let mut extra = i.clone();
        extra[key] = value;
        let error = compile(&extra).expect_err("{key} has no leg on the Director's still path");
        assert!(
            error.contains(key),
            "{key}: the refusal names the key: {error}"
        );
        if key == "inputResize" {
            assert!(
                error.contains("h3Edit.ref2img"),
                "inputResize: the refusal names the switch whose arm has no resize leg: {error}"
            );
        }
    }
    let mut masked = i.clone();
    masked["inputImage"] = json!("out.png [output]");
    assert!(
        compile(&masked).is_err(),
        "an output-sourced picture has no input-relative file for the Director's timeline"
    );
}

/// THE SWITCH, COMPILE SIDE (owner ruling 2026-12-06): the Director still arm is an EXPLICIT, NAMED
/// opt-in — `h3Edit.ref2img: true` — and it engages WHETHER OR NOT the row carries RefMod rows. With no
/// rows the arm is still worth having: a free canvas at the row's own width/height and the pinned
/// Director schedule. Every arm shape the leg promises is pinned here.
#[test]
fn minimax_h3_ref2img_without_refmods_composes_the_director_at_the_row_canvas() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["denoise"] = json!(0.6);
    i["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
        "ref2img": true
    });
    i.as_object_mut().unwrap().remove("nativeImageReference");
    let g = compile(&i).expect("the switch alone engages the Director: no RefMod row is required");
    assert_eq!(g["D"]["class_type"], "MiniMaxH3Director");
    assert_eq!(g["D"]["inputs"]["mode"], "REF2VA");
    assert_eq!(
        g["D"]["inputs"]["width"],
        json!(1024),
        "the canvas is the row's own"
    );
    assert_eq!(g["D"]["inputs"]["height"], json!(768));
    let timeline: Value = serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap())
        .expect("the Director takes its timeline as a string");
    assert_eq!(
        timeline["refmods"],
        json!([]),
        "the RefMod lane is empty, not absent"
    );
    assert_eq!(
        timeline["items"],
        json!([{"id":"src","type":"image","value":"src.png","slot":0,"order":0,"enabled":true}]),
        "the picture being edited still leads the timeline"
    );
    assert_eq!(
        g["DG"]["inputs"],
        json!({"clip":["C",0],"vae":["V",0],"guide":["D",0],"audio_vae":["AV",0]})
    );
    assert_eq!(
        g["AV"]["inputs"]["vae_name"],
        "MiniMaxH3/h3_audio_vae_fp32.safetensors"
    );
    assert_eq!(
        g["SS"]["inputs"],
        json!({"model":["D",5],"shift_video":10,"shift_audio":3})
    );
    assert_eq!(
        g["Z"]["inputs"],
        json!({"model":["SS",0],"scheduler":"simple","steps":8,"denoise":1.0}),
        "the arm pins the schedule on the SWITCH, not on the rows"
    );
    assert_eq!(
        g["SP"]["inputs"],
        json!({"sampled":["5",0],"context":["DG",2]})
    );
    assert_eq!(
        g["SD"]["inputs"],
        json!({"latent":["SP",0],"vae":["V",0],"audio_vae":["AV",0],"context":["SP",1]})
    );
    assert_eq!(
        g["F"]["inputs"],
        json!({"image":["SD",0],"batch_index":0,"length":1})
    );
    assert_eq!(g["7"]["inputs"]["images"], json!(["F", 0]));
    for gone in ["HR", "HE", "AS", "AC", "CA", "SEP"] {
        assert!(g.get(gone).is_none(), "{gone} survived the switch");
    }
    for video in [
        "DaSiWa_EnhancedVideoCombine",
        "VHS_VideoCombine",
        "SaveVideo",
    ] {
        assert!(
            g.as_object()
                .unwrap()
                .values()
                .all(|node| node["class_type"] != json!(video)),
            "{video} rode a still"
        );
    }
}

/// THE DO-NO-HARM GATE for the still rack: a row without active rack rows compiles
/// BYTE-IDENTICAL to the same row before the leg — no `MAIDialRack` node, no re-home.
/// And a row that does not engage the Director arm meets the arm's named refusal.
#[test]
fn minimax_h3_ref2img_still_rack_rows_attach_the_ma_dial_rack_to_the_model_chain() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
        "ref2img": true
    });
    // The base graph: the SAME row without the rack — the Director reads the loaded
    // model directly. Every assertion below is a delta against it.
    let mut plain = i.clone();
    plain.as_object_mut().unwrap().remove("dials");
    let base = compile(&plain).unwrap();
    let loaded = base["D"]["inputs"]["ref2va_model"].clone();

    // Active rows only, in the node's own row shape — the inactive and zero rows drop
    // exactly as the video arm's rack drops them (one `active_dials` home).
    i["dials"] = json!([
        {"dial": "dials/h3_motion.safetensors", "strength": 1.5},
        {"dial": "dials/unused.safetensors", "strength": 1, "on": false},
        {"dial": "dials/zero.safetensors", "strength": 0}
    ]);
    let g = compile(&i).unwrap();
    assert_eq!(g["DR"]["class_type"], "MAIDialRack");
    assert_eq!(
        g["DR"]["inputs"]["model"], loaded,
        "the rack takes the loaded model between the load and the Director, the video arm's own seat"
    );
    let rack: Value = serde_json::from_str(g["DR"]["inputs"]["rack"].as_str().unwrap())
        .expect("the rack rides as JSON");
    assert_eq!(
        rack,
        json!([{"dial": "dials/h3_motion.safetensors", "strength": 1.5}]),
        "the active row only, {{dial, strength}} - a still row cannot carry a time curve"
    );
    assert_eq!(
        g["D"]["inputs"]["ref2va_model"],
        json!(["DR", 0]),
        "the Director's model socket rides the rack"
    );

    // Inactive rows are no rows: the graph is byte-identical to the base.
    let mut inactive = i.clone();
    inactive["dials"] = json!([
        {"dial": "dials/unused.safetensors", "strength": 1, "on": false},
        {"dial": "dials/zero.safetensors", "strength": 0}
    ]);
    let g2 = compile(&inactive).unwrap();
    assert!(g2.get("DR").is_none(), "an all-inactive rack grows no node");
    assert_eq!(g2, base, "no active row, no delta");
}

/// THE STILL CORRECTION (owner ruling): a `time` curve is sampled against a clip's
/// clock, and a still has no clip — a row carrying it refuses by name, on the same
/// words the door answers with (`jobs_video::validate_still_dials` is the one home).
#[test]
fn minimax_h3_ref2img_still_rack_refuses_time_curves_by_name() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
        "ref2img": true
    });
    i["dials"] = json!([{"dial": "dials/h3_calm.safetensors", "strength": 1,
        "time": {"type": "keys", "points": [[0, 0], [2, 1]], "unit": "seconds"}}]);
    let error = compile(&i).expect_err("a still has no clip clock to sample a time curve against");
    assert!(
        error.contains("time curves need a video clip clock"),
        "the refusal names the missing clock: {error}"
    );
}

/// The rack rides the Director arm only: a still that does not engage it — the stock
/// picture-edit arm, or no edit at all — refuses by name rather than dropping the
/// rows silently. Non-H3 families meet the same arm-naming words at the door's typed
/// wall (`fill_plane::check_still_dial_rack`); stock-side the generic arm refusal
/// answers.
#[test]
fn the_still_rack_refuses_rows_that_do_not_engage_the_director_arm() {
    // The stock picture-edit arm (h3Edit without the switch) with rack rows.
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["dials"] = json!([{"dial": "dials/h3_motion.safetensors", "strength": 1.5}]);
    let error = compile(&i).expect_err("the stock picture-edit arm has no Dial Rack");
    assert!(error.contains("h3Edit.ref2img"), "{error}");
    // A plain non-H3 still intent with rack rows: the arm-naming words.
    let mut plain = intent();
    plain["dials"] = json!([{"dial": "dials/h3_motion.safetensors", "strength": 1.5}]);
    let error = compile(&plain).expect_err("a non-H3 still has no rack");
    assert!(
        error.contains("MiniMax H3 video rows or the h3Edit.ref2img Director still arm"),
        "{error}"
    );
}

/// THE DO-NO-HARM GATE (the most important pin of the leg): a row that does not name the switch keeps
/// the stock DEAS picture-edit arm EXACTLY as it compiles today — `MiniMaxH3ReferenceToVideo`, the row's
/// own denoise honoured, no Director node anywhere. Written `false` is the same graph as absent.
#[test]
fn minimax_h3_still_edits_without_ref2img_keep_the_stock_picture_edit_arm() {
    let plain = || {
        let mut i = h3_still_intent();
        i["family"] = json!("minimax-h3");
        i["denoise"] = json!(0.6);
        i
    };
    let g = compile(&plain()).expect("the default H3 still is stock DEAS picture-edit");
    assert_eq!(g["HR"]["class_type"], "MiniMaxH3ReferenceToVideo");
    for absent in ["D", "DG", "AV", "SP", "SD"] {
        assert!(g.get(absent).is_none(), "{absent} entered the stock arm");
    }
    assert_eq!(
        g["Z"]["inputs"]["denoise"],
        json!(0.6),
        "the stock arm honours the row's strength"
    );
    assert_eq!(g["SEP"]["inputs"]["av_latent"], json!(["5", 0]));
    assert_eq!(g["F"]["inputs"]["image"], json!(["6", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["F", 0]));
    let mut explicit = plain();
    explicit["h3Edit"]["ref2img"] = json!(false);
    assert_eq!(
        compile(&explicit).expect("ref2img false is the stock arm by name"),
        g,
        "an explicit false changes nothing at all"
    );
}

/// The RTX stage on an H3 still (owner ask 2026-12-10): the video arm's `PR` node, spliced
/// between the still's decode and its saver, downstream of every reference leg. Proven
/// additively — strip the node and its one saver link and the graph is the off graph byte for
/// byte, so the conditioning and reference side cannot have moved.
#[test]
fn minimax_h3_still_rtx_post_lands_after_the_decode_and_before_the_saver() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    let off = compile(&i).expect("the same row without the leg compiles");
    i["rtxPost"] =
        json!({"denoise":"Ultra","upscale":{"mode":"VSR","quality":"Ultra","scale":2.0}});
    let g = compile(&i).expect("rtxPost compiles on the H3 still");
    assert_eq!(g["PR"]["class_type"], "DaSiWa_RTX_UpscalerRefiner");
    assert_eq!(
        g["PR"]["inputs"]["images"],
        json!(["F", 0]),
        "the leg reads the decoded frame"
    );
    assert_eq!(
        g["6"]["inputs"]["samples"],
        json!(["SEP", 0]),
        "the VAEDecode is untouched"
    );
    assert_eq!(
        g["7"]["inputs"]["images"],
        json!(["PR", 0]),
        "the saver carries the RTX product"
    );
    assert_eq!(g["PR"]["inputs"]["upscale"], "VSR");
    assert_eq!(g["PR"]["inputs"]["scale"], 2.0);
    assert_eq!(g["PR"]["inputs"]["denoise"], true);
    assert_eq!(g["PR"]["inputs"]["deblur"], false);
    assert_eq!(g["PR"]["inputs"]["denoise_quality"], "Ultra");
    assert!(
        g["PR"]["inputs"].get("use_mmap").is_none(),
        "a single still never takes the batch disk tier"
    );
    let mut stripped = g.clone();
    stripped.as_object_mut().unwrap().remove("PR");
    stripped["7"]["inputs"]["images"] = json!(["F", 0]);
    assert_eq!(
        stripped.to_string(),
        off.to_string(),
        "the leg is additive: only PR and the saver link move"
    );
}

/// The Director still arm (`h3Edit.ref2img: true`) carries the same stage: the leg splices
/// after the Director's own decode, and the timeline/guide side stays byte-identical.
#[test]
fn minimax_h3_ref2img_still_rtx_post_splices_after_the_director_decode() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
        "ref2img": true
    });
    i.as_object_mut().unwrap().remove("nativeImageReference");
    let off = compile(&i).expect("the same row without the leg compiles");
    i["rtxPost"] =
        json!({"denoise":"Ultra","upscale":{"mode":"VSR","quality":"Ultra","scale":2.0}});
    let g = compile(&i).expect("rtxPost composes on the Director still arm");
    assert_eq!(g["PR"]["class_type"], "DaSiWa_RTX_UpscalerRefiner");
    assert_eq!(
        g["PR"]["inputs"]["images"],
        json!(["F", 0]),
        "the leg reads the Director's decoded frame"
    );
    assert_eq!(g["7"]["inputs"]["images"], json!(["PR", 0]));
    assert_eq!(
        g["D"]["inputs"]["mode"], "REF2VA",
        "the Director side is untouched"
    );
    let mut stripped = g.clone();
    stripped.as_object_mut().unwrap().remove("PR");
    stripped["7"]["inputs"]["images"] = json!(["F", 0]);
    assert_eq!(
        stripped.to_string(),
        off.to_string(),
        "the leg is additive on the Director arm too"
    );
}

/// Baseline-first precedent (the refine pass): when a `_original` leaf is written, the
/// channel-facing output is the LAST leg. RTX runs after face refinement and after the latent
/// pass, and the gate's lazy input — not the raw pass — reaches the saver.
#[test]
fn minimax_h3_still_rtx_post_after_the_other_post_legs_stays_the_final_image() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["faceRefine"] = h3_face_block();
    i["rtxPost"] = json!({"deblur":"Ultra"});
    let g = compile(&i).expect("face refine and the RTX stage compose");
    assert_eq!(
        g["B7"]["inputs"]["images"],
        json!(["F", 0]),
        "the baseline leaf stays the pre-post frame"
    );
    assert_eq!(
        g["PR"]["inputs"]["images"],
        json!(["FR", 0]),
        "the RTX stage runs on the refined still"
    );
    assert_eq!(
        g["PG"]["inputs"]["image"],
        json!(["PR", 0]),
        "the gate's lazy input is the final image"
    );
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1,"steps":4,"denoise":0.35});
    let g = compile(&i).expect("all three post legs compose");
    assert_eq!(
        g["PR"]["inputs"]["images"],
        json!(["UF", 0]),
        "the RTX stage lands after the latent pass"
    );
    assert_eq!(g["PG"]["inputs"]["image"], json!(["PR", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
}

/// Owner ruling 2026-12-13: `rtxPost` is legal on ANY image family and any image mode —
/// the old h3Edit/minimax-h3 pairing refusal is gone. The stock wall keeps the same
/// grammar (one home, `validate_rtx`) and the canvas law on the RESULT, so a hand-submitted
/// Workbench intent cannot land what the plane refuses.
#[test]
fn rtx_post_lands_on_any_image_family_over_the_canvas_law_and_off_shape() {
    let mut plain = intent();
    let off = compile(&plain).expect("the same row compiles without the leg");
    plain["rtxPost"] = json!({"denoise":"Ultra"});
    let g = compile(&plain).expect("a plain t2i row now compiles with rtxPost");
    assert_eq!(g["PR"]["class_type"], "DaSiWa_RTX_UpscalerRefiner");
    assert_eq!(
        g["PR"]["inputs"]["images"],
        json!(["6", 0]),
        "the leg re-homes the saver's own link"
    );
    assert_eq!(
        g["7"]["inputs"]["images"],
        json!(["PR", 0]),
        "the saver carries the RTX product"
    );
    assert_eq!(g["PR"]["inputs"]["denoise"], true);
    assert_eq!(g["PR"]["inputs"]["deblur"], false);
    let mut stripped = g.clone();
    stripped.as_object_mut().unwrap().remove("PR");
    stripped["7"]["inputs"]["images"] = json!(["6", 0]);
    assert_eq!(
        stripped.to_string(),
        off.to_string(),
        "the leg is additive: only PR and the saver link move"
    );
    let mut big = h3_still_intent();
    big["family"] = json!("minimax-h3");
    big["width"] = json!(1280);
    big["height"] = json!(1280);
    big["rtxPost"] = json!({"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}});
    let problem = compile(&big).expect_err("a 5120x5120 result is over the stock canvas law");
    assert!(problem.contains("5120x5120"), "{problem}");
    assert!(problem.contains("16.7M"), "{problem}");
    let mut misshapen = h3_still_intent();
    misshapen["family"] = json!("minimax-h3");
    misshapen["rtxPost"] = json!({"denoise":"Best"});
    assert!(
        compile(&misshapen)
            .unwrap_err()
            .starts_with("Invalid rtxPost"),
        "the stage law is the video arm's table, one home"
    );
}

/// Owner ruling 2026-12-13, additive proof on a NON-H3 family: an anima t2i row with
/// `rtxPost` compiles, the chain emitter owns the node shape (the video arm's own `PR`
/// table), and the saver's images link comes from the chain — everything else is
/// byte-identical, so the conditioning side cannot have moved.
#[test]
fn anima_t2i_rtx_post_compiles_and_the_saver_link_comes_from_the_chain() {
    let mut i = intent();
    i["diffusion"] = json!({"family":"anima","textEncoder":"clip.safetensors","clipType":"stable_diffusion","vae":"vae.safetensors"});
    let off = compile(&i).expect("the same row compiles without the leg");
    i["rtxPost"] =
        json!({"denoise":"Ultra","upscale":{"mode":"VSR","quality":"Ultra","scale":2.0}});
    let g = compile(&i).expect("anima t2i carries rtxPost");
    assert_eq!(
        g["PR"]["class_type"], "DaSiWa_RTX_UpscalerRefiner",
        "the additive PR node exists"
    );
    assert_eq!(
        g["PR"]["inputs"]["images"],
        json!(["6", 0]),
        "the chain reads the decode"
    );
    assert_eq!(
        g["7"]["inputs"]["images"],
        json!(["PR", 0]),
        "the saver carries the RTX product"
    );
    assert_eq!(g["PR"]["inputs"]["upscale"], "VSR");
    assert_eq!(g["PR"]["inputs"]["scale"], 2.0);
    let mut stripped = g.clone();
    stripped.as_object_mut().unwrap().remove("PR");
    stripped["7"]["inputs"]["images"] = json!(["6", 0]);
    assert_eq!(
        stripped.to_string(),
        off.to_string(),
        "the leg is additive on anima too"
    );
}

/// R1 (owner-approved policy, 2026-12-13): `rtxPost` refuses BY NAME every leg whose
/// output canvas the stage cannot yet measure — `refine`, `inputResize`, `inpaintCrop`
/// and a `latentUpscale` that reshapes the latent (scale != 1, or the Hi-Res Regenerate
/// block). The sentence is ONE home with the door mirror
/// (`jobs_video_post::rtx_post_leg_refusal`); it names the leg and says the legs can be
/// combined later. A canvas-neutral latent pass (scale 1) keeps `rtxPost` — the
/// composition proof above rides it — and plain t2i/i2i rows keep the stage (the tests
/// above pin that).
#[test]
fn rtx_post_refuses_by_name_the_legs_whose_canvas_it_cannot_measure() {
    let sentence = |leg: &str| {
        format!(
            "Invalid rtxPost: this row also carries {leg}, and the RTX stage cannot yet measure that leg's output canvas - the legs can be combined later; until then run rtxPost alone on a plain row"
        )
    };
    // `refine`: an independent second pass after the first decode.
    let mut refine_row = intent();
    refine_row["rtxPost"] = json!({"denoise":"Ultra"});
    refine_row["refine"] = json!({"width":512,"height":768,"denoise":0.5});
    assert_eq!(compile(&refine_row).unwrap_err(), sentence("refine"));
    // `inputResize`: the node samples at the resize target (and `upscaleModel` rides it).
    let mut resize_row = intent();
    resize_row["inputImage"] = json!("src.png");
    resize_row["denoise"] = json!(0.6);
    resize_row["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
    resize_row["rtxPost"] = json!({"denoise":"Ultra"});
    assert_eq!(compile(&resize_row).unwrap_err(), sentence("inputResize"));
    // `inpaintCrop`: the composite restores the SOURCE canvas, not the crop target.
    let mut crop_row = intent();
    crop_row["inputImage"] = json!("src.png");
    crop_row["denoise"] = json!(0.6);
    crop_row["inputMask"] = json!("deas-masks/00000000-0000-0000-0000-000000000000.png");
    crop_row["inpaintCrop"] = json!({
        "x":0,"y":0,"width":256,"height":256,"targetWidth":512,"targetHeight":512
    });
    crop_row["rtxPost"] = json!({"denoise":"Ultra"});
    assert_eq!(compile(&crop_row).unwrap_err(), sentence("inpaintCrop"));
    // `latentUpscale` with a reshaping scale: the product law is missing (H3 scales up to 8).
    let mut latent_row = h3_still_intent();
    latent_row["family"] = json!("minimax-h3");
    latent_row["rtxPost"] = json!({"denoise":"Ultra"});
    latent_row["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":2,"steps":4,"denoise":0.5});
    assert_eq!(
        compile(&latent_row).unwrap_err(),
        sentence("latentUpscale (scale 2)")
    );
    // The Hi-Res Regenerate block reshapes the canvas to its target grid: same refusal.
    let mut regenerate_row = h3_still_intent();
    regenerate_row["family"] = json!("minimax-h3");
    regenerate_row["rtxPost"] = json!({"denoise":"Ultra"});
    regenerate_row["latentUpscale"] = json!({"model":"interpolation","regenerate":{
        "lora":"MiniMaxH3/open_h3_regenerate_native.safetensors","target":"Original","strength":1.0,"start":0.6}});
    assert_eq!(
        compile(&regenerate_row).unwrap_err(),
        sentence("latentUpscale (regenerate)")
    );
    // A canvas-neutral latent pass (scale 1) does NOT refuse: the stage composes with it.
    let mut neutral = h3_still_intent();
    neutral["family"] = json!("minimax-h3");
    neutral["rtxPost"] = json!({"denoise":"Ultra"});
    neutral["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1,"steps":4,"denoise":0.5});
    compile(&neutral).expect("a canvas-neutral latent pass keeps rtxPost");
}

/// R7: the rtxPost canvas law runs AFTER the field/integer laws — a malformed
/// width/height answers with its own field sentence, never a canvas one.
#[test]
fn rtx_post_canvas_law_answers_after_the_field_laws() {
    let mut row = intent();
    row["width"] = json!(20000);
    row["rtxPost"] = json!({"upscale":{"mode":"VSR","quality":"Ultra","scale":4.0}});
    let problem = compile(&row).unwrap_err();
    assert_eq!(problem, "Invalid diagnostic width");
    assert!(
        !problem.contains("rtxPost"),
        "the canvas sentence never reaches a malformed field: {problem}"
    );
}

/// The compile mirror of the door's switch law: rows without the switch refuse with the words that NAME
/// the switch and the node that loads the latents; `audioVae` pairs with the switch in both directions;
/// and `ref2img` is a JSON boolean, never a value to interpret.
#[test]
fn minimax_h3_still_switch_laws_mirror_the_door() {
    let mut rows_only = h3_still_intent();
    rows_only["family"] = json!("minimax-h3");
    rows_only["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
        "refmods": [{"slot": 1, "name": "Lenna", "strength": 0.8}]
    });
    let error = compile(&rows_only).expect_err("the stock picture-edit node has no reference lane");
    assert_eq!(error, H3_REF2IMG_ROWS_LAW);
    assert!(
        error.contains("MiniMaxH3Director") && error.contains("h3Edit.ref2img"),
        "{error}: the hint must name the node and the switch"
    );

    let mut orphan = h3_still_intent();
    orphan["family"] = json!("minimax-h3");
    orphan["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors"
    });
    assert_eq!(
        compile(&orphan).expect_err("the audio VAE is the Director's component"),
        H3_REF2IMG_AUDIO_ORPHAN_LAW
    );

    let mut no_vae = h3_still_intent();
    no_vae["family"] = json!("minimax-h3");
    no_vae["h3Edit"] = json!({"shiftVideo": 10, "shiftAudio": 3, "ref2img": true});
    assert_eq!(
        compile(&no_vae).expect_err("the Director guide's audio socket has no other source"),
        H3_REF2IMG_AUDIO_LAW
    );

    for stray in [
        json!("yes"),
        json!(1),
        json!(null),
        json!([true]),
        json!({"on": true}),
    ] {
        let mut bad = h3_still_intent();
        bad["family"] = json!("minimax-h3");
        bad["h3Edit"]["ref2img"] = stray.clone();
        assert!(
            compile(&bad).is_err(),
            "ref2img {stray} is a JSON boolean, not a value to interpret"
        );
    }
}

/// SOURCE-LIFT (law): the compile side's refusal prose is a named declaration in `jobs.rs` itself, and
/// the arm is chosen by the SWITCH — the old bag predicate is gone from the source.
#[test]
fn the_h3_ref2img_compile_laws_are_named_declarations_in_jobs_source() {
    const SOURCE: &str = include_str!("jobs.rs");
    for (name, law) in [
        ("H3_REF2IMG_ROWS_LAW", H3_REF2IMG_ROWS_LAW),
        ("H3_REF2IMG_AUDIO_LAW", H3_REF2IMG_AUDIO_LAW),
        ("H3_REF2IMG_AUDIO_ORPHAN_LAW", H3_REF2IMG_AUDIO_ORPHAN_LAW),
    ] {
        let declaration = format!("pub(crate) const {name}: &str = \"{law}\";");
        assert!(
            SOURCE.contains(&declaration),
            "{name}: the compile words must live as a named declaration in jobs.rs"
        );
    }
    assert!(
        SOURCE.contains("let h3_ref2img = h3_ref2img_engaged(h3);"),
        "the arm predicate has one home and the compiler calls it"
    );
    assert!(
        !SOURCE.contains("r.as_array().is_some_and(|rows| !rows.is_empty())"),
        "the arm is no longer chosen by the presence of a bag"
    );
    assert!(
        SOURCE.contains("\"shiftVideo\", \"shiftAudio\", \"audioVae\", \"refmods\", \"ref2img\""),
        "the h3Edit whitelist names the switch"
    );
}

/// Post-processing is not married to the plain still arm: the video arm rides the SAME upscale and
/// face-refiner legs on the Director's prepared latent, so a RefMod still gets them too. The pins are
/// the video arm's contract (`jobs_video`): `U` takes the prepared latent plus the continuity context
/// and the guide, and the Director's own decode follows it. With a face refiner in the picture the
/// decode order matters: the refiner reads the PRE-upscale frame (the baseline the gate reports), and
/// the refined picture is re-encoded into `U`, whose own decode chain supplies the saved picture - if
/// `U` were pushed through `SD` in that shape the chain would close a cycle.
/// The same normalization on the STILL arm's own timeline: the door admits both spellings, the
/// Director is handed the bare library name (`jobs_video::refmod_bundle_name`, the one home the
/// video arm and this arm share).
#[test]
fn minimax_h3_refmod_still_rows_accept_both_spellings_and_the_timeline_carries_the_bare_name() {
    let mut i = h3_still_intent();
    i["family"] = json!("minimax-h3");
    i["h3Edit"] = json!({
        "shiftVideo": 10,
        "shiftAudio": 3,
        "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
        "ref2img": true,
        "refmods": [
            {"slot": 1, "name": "docG2-keeper.safetensors", "strength": 1.0, "description": "keeper identity"},
            {"slot": 2, "name": "Lenna.SAFETENSORS", "strength": 0.5}
        ]
    });
    let g = compile(&i).unwrap();
    let timeline: Value = serde_json::from_str(g["D"]["inputs"]["timeline_data"].as_str().unwrap())
        .expect("the Director takes its timeline as a string");
    assert_eq!(
        timeline["refmods"],
        json!([
            {"slot":1,"name":"docG2-keeper","enabled":true,"strength":1.0,"description":"keeper identity"},
            {"slot":2,"name":"Lenna","enabled":true,"strength":0.5,"description":""}
        ]),
        "the still arm hands the Director the bare library name too"
    );
}

#[test]
fn minimax_h3_refmods_on_a_still_run_the_upscale_and_the_face_refiner_on_the_director() {
    let face = || {
        json!({"samCheckpoint":"SAM3/sam3.1_multiplex_fp16.safetensors","prompt":"a detailed face","threshold":0.5,
            "maxObjects":4,"detectInterval":1,"denoise":0.35,"cropFactor":2.5,"feather":6})
    };
    let base = || {
        let mut i = h3_still_intent();
        i["family"] = json!("minimax-h3");
        i["h3Edit"] = json!({
            "shiftVideo": 10,
            "shiftAudio": 3,
            "audioVae": "MiniMaxH3/h3_audio_vae_fp32.safetensors",
            "ref2img": true,
            "refmods": [{"slot": 1, "name": "Lenna", "strength": 0.8, "description": "a face"}]
        });
        i
    };
    // (a) The learned upscaler: the Director's prepared latent, the continuity context and the guide,
    // and the Director's decode now decodes the upscaled latent.
    let mut tiled = base();
    tiled["latentUpscale"] = json!({
        "model": "MiniMaxH3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
        "scale": 2.0, "steps": 8, "denoise": 0.5
    });
    let g = compile(&tiled).expect("the tiled upscale rides the Director's prepared latent");
    assert_eq!(g["U"]["class_type"], "DaSiWaH3TiledUpscale");
    assert_eq!(g["U"]["inputs"]["latent"], json!(["SP", 0]));
    assert_eq!(g["U"]["inputs"]["conditioning"], json!(["DG", 0]));
    assert_eq!(g["U"]["inputs"]["model"], json!(["SS", 0]));
    assert_eq!(g["U"]["inputs"]["sampler"], json!(["Q", 0]));
    assert_eq!(g["U"]["inputs"]["noise"], json!(["N", 0]));
    assert_eq!(g["U"]["inputs"]["continuity_context"], json!(["SP", 1]));
    assert_eq!(g["U"]["inputs"]["director_guide"], json!(["D", 0]));
    assert_eq!(g["U"]["inputs"]["vae"], json!(["V", 0]));
    assert_eq!(g["SD"]["inputs"]["latent"], json!(["U", 0]));
    assert_eq!(g["F"]["inputs"]["image"], json!(["SD", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["F", 0]));
    assert!(
        g.get("FR").is_none() && g.get("PG").is_none(),
        "no refiner was asked for"
    );
    // (b) Hi-Res Regenerate replaces the same leg with the same inputs, and the generation LoRAs stay
    // off its refiner chain (the `RL1`/`L1` shape `h3_regenerate_node` builds).
    let mut regen = base();
    regen["loras"] = json!([{"name": "MiniMaxH3/generation.safetensors", "strength": 0.7}]);
    regen["latentUpscale"] = json!({"model": "MiniMaxH3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
        "regenerate": {"lora": "MiniMaxH3/open_h3_regenerate_native.safetensors", "target": "2K", "start": 0.6}});
    let g = compile(&regen).expect("Hi-Res Regenerate rides the Director's prepared latent");
    assert_eq!(g["U"]["class_type"], "DaSiWaH3HiResRegenerate");
    assert_eq!(g["U"]["inputs"]["latent"], json!(["SP", 0]));
    assert_eq!(g["U"]["inputs"]["continuity_context"], json!(["SP", 1]));
    assert_eq!(g["U"]["inputs"]["director_guide"], json!(["D", 0]));
    assert_eq!(g["U"]["inputs"]["vae"], json!(["V", 0]));
    assert_eq!(
        g["U"]["inputs"]["upscale_model"],
        "MiniMaxH3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors"
    );
    assert!(
        g.get("RL1").is_none() && g.get("L1").is_some(),
        "generation LoRAs stay off the refiner chain"
    );
    assert_eq!(g["SD"]["inputs"]["latent"], json!(["U", 0]));
    // (c) The face refiner alone reads the Director's own frame and keeps the unrefined picture as the
    // gate's baseline.
    let mut refined = base();
    refined["faceRefine"] = face();
    let g = compile(&refined).expect("the face refiner reads the Director's own frame");
    assert_eq!(g["FR"]["inputs"]["images"], json!(["F", 0]));
    assert_eq!(g["FR"]["inputs"]["still_image"], json!(true));
    assert_eq!(g["F"]["inputs"]["image"], json!(["SD", 0]));
    assert!(
        g["B7"]["inputs"]["filename_prefix"]
            .as_str()
            .unwrap()
            .ends_with("_original"),
        "the unrefined picture is the baseline the gate reports"
    );
    assert_eq!(g["PG"]["inputs"]["baseline"], json!(["B7", 0]));
    assert_eq!(g["PG"]["inputs"]["image"], json!(["FR", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    // (d) Refiner plus upscale: the refiner still reads the pre-upscale frame, the refined picture is
    // re-encoded into the upscale's latent, and the upscaled result reaches the saver through its own
    // decode - `SD` stays on the prepared latent so nothing closes a cycle.
    let mut both = base();
    both["faceRefine"] = face();
    both["latentUpscale"] = json!({
        "model": "MiniMaxH3/minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors",
        "scale": 2.0, "steps": 8, "denoise": 0.5
    });
    let g = compile(&both).expect("the refiner and the upscale ride a RefMod still together");
    assert_eq!(
        g["SD"]["inputs"]["latent"],
        json!(["SP", 0]),
        "the refiner's decode stays pre-upscale"
    );
    assert_eq!(g["F"]["inputs"]["image"], json!(["SD", 0]));
    assert_eq!(g["FR"]["inputs"]["images"], json!(["F", 0]));
    assert_eq!(g["RS"]["inputs"]["av_latent"], json!(["SP", 0]));
    assert_eq!(g["RC"]["inputs"]["audio_latent"], json!(["RS", 1]));
    assert_eq!(
        g["U"]["inputs"]["latent"],
        json!(["RC", 0]),
        "the refined picture is what gets upscaled"
    );
    assert_eq!(g["USEP"]["inputs"]["av_latent"], json!(["U", 0]));
    assert_eq!(g["U6"]["inputs"]["samples"], json!(["USEP", 0]));
    assert_eq!(g["UF"]["inputs"]["image"], json!(["U6", 0]));
    assert_eq!(g["PG"]["inputs"]["image"], json!(["UF", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    for video in [
        "DaSiWa_EnhancedVideoCombine",
        "VHS_VideoCombine",
        "SaveVideo",
    ] {
        assert!(
            g.as_object()
                .unwrap()
                .values()
                .all(|node| node["class_type"] != json!(video)),
            "{video} rode a still"
        );
    }
}

#[test]
fn h3_image_face_refine_preserves_metadata_format_options_and_validation() {
    let mut i = h3_still_intent();
    i["faceRefine"] = h3_face_block();
    i["imageFormat"] = json!("webp");
    i["imageCompression"] = json!(80);
    i["options"] = json!({"vaeTile":512});
    i["family"] = json!("minimax-h3");
    i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":4,"denoise":0.35});
    let mut g = compile(&i).unwrap();
    for id in ["6", "U6"] {
        assert_eq!(g[id]["class_type"], "VAEDecodeTiled");
    }
    assert_eq!(g["RE"]["class_type"], "VAEEncodeTiled");
    civitai_saver(
        &mut g,
        &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
        &i,
    );
    for id in ["B7", "7"] {
        assert_eq!(g[id]["class_type"], "DaSiWa_MetadataImageSaver");
        assert_eq!(g[id]["inputs"]["file_format"], "webp");
        assert_eq!(g[id]["inputs"]["compression"], 80);
        assert_eq!(g[id]["inputs"]["metadata_config"], json!(["M", 0]));
    }
    assert_eq!(g["M"]["inputs"]["node_positive"], json!(["HR", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    assert_eq!(g["B7"]["inputs"]["images"], json!(["F", 0]));
    for (key, value) in [
        ("family", json!("sdxl")),
        ("faceRefine", json!(false)),
        ("faceRefine", json!(null)),
        ("faceRefine", json!({})),
        ("outputPrefix", json!("x".repeat(180))),
    ] {
        let mut bad = i.clone();
        bad[key] = value;
        assert!(compile(&bad).is_err(), "accepted {key}");
    }
    let mut foreign = intent();
    foreign["faceRefine"] = h3_face_block();
    assert!(compile(&foreign).unwrap_err().contains("MiniMax H3"));
    let mut foreign = i.clone();
    foreign["diffusion"]["family"] = json!("sdxl");
    assert!(compile(&foreign).is_err());
    let mut missing = i.clone();
    missing.as_object_mut().unwrap().remove("h3Edit");
    assert!(compile(&missing).is_err());
}

#[test]
fn h3_image_face_refine_precedes_latent_upscale_without_changing_the_off_graph() {
    for refs in [false, true] {
        let mut i = h3_still_intent();
        if !refs {
            i.as_object_mut().unwrap().remove("nativeImageReference");
        }
        i["family"] = json!("minimax-h3");
        i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":4,"denoise":0.35});
        let off = compile(&i).unwrap();
        i["faceRefine"] = h3_face_block();
        let g = compile(&i).unwrap();
        assert_eq!(g["SEP"]["inputs"]["av_latent"], json!(["5", 0]));
        assert_eq!(g["B7"]["inputs"]["images"], json!(["F", 0]));
        assert_eq!(g["FR"]["inputs"]["images"], json!(["F", 0]));
        assert_eq!(g["RE"]["inputs"], json!({"pixels":["FR",0],"vae":["V",0]}));
        assert_eq!(
            g["RC"]["inputs"],
            json!({"video_latent":["RE",0],"audio_latent":["SEP",1]})
        );
        assert_eq!(g["U"]["inputs"]["latent"], json!(["RC", 0]));
        assert_eq!(g["USEP"]["inputs"]["av_latent"], json!(["U", 0]));
        assert_eq!(g["U6"]["inputs"]["samples"], json!(["USEP", 0]));
        assert_eq!(
            g["UF"]["inputs"],
            json!({"image":["U6",0],"batch_index":0,"length":1})
        );
        assert_eq!(g["PG"]["inputs"]["image"], json!(["UF", 0]));
        assert_eq!(
            g.as_object()
                .unwrap()
                .values()
                .filter(|n| n["class_type"] == "SamplerCustomAdvanced")
                .count(),
            1
        );
        let mut restored = i.clone();
        restored.as_object_mut().unwrap().remove("faceRefine");
        assert_eq!(compile(&restored).unwrap().to_string(), off.to_string());
        // The baseline closure contains no refinement/upscale loader (the gate is at the end).
        fn visit(g: &Value, id: &str, active: &mut Vec<String>) {
            assert!(!active.iter().any(|n| n == id), "cycle: {active:?} -> {id}");
            active.push(id.into());
            for v in g[id]["inputs"].as_object().unwrap().values() {
                if let Some(next) = v.get(0).and_then(Value::as_str) {
                    assert!(g.get(next).is_some(), "dangling {next}");
                    visit(g, next, active);
                }
            }
            active.pop();
        }
        visit(&g, "7", &mut vec![]);
        let baseline = g["B7"]["inputs"]["images"][0].as_str().unwrap();
        assert_eq!(baseline, "F");
        assert_eq!(g["6"]["inputs"]["samples"], json!(["SEP", 0]));
    }
}

#[test]
fn h3_image_face_refine_saves_complete_baseline_then_refines_with_own_strength() {
    for refs in [false, true] {
        for masked in [false, true] {
            let mut i = h3_still_intent();
            if !refs {
                i.as_object_mut().unwrap().remove("nativeImageReference");
            }
            i["denoise"] = json!(0.25);
            if masked {
                i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
                i["inpaintCrop"] = json!({"x":40,"y":20,"width":120,"height":80,"targetWidth":1024,"targetHeight":768});
            }
            let off = compile(&i).unwrap();
            i["faceRefine"] = h3_face_block();
            let g = compile(&i).unwrap();
            let complete = json!([if masked { "Y" } else { "F" }, 0]);
            assert_eq!(g["B7"]["inputs"]["images"], complete);
            assert_eq!(g["FR"]["inputs"]["images"], complete);
            assert_eq!(g["FR"]["inputs"]["still_image"], true);
            assert_eq!(g["FR"]["inputs"]["fps"], 24);
            for absent in ["audio", "audio_vae"] {
                assert!(g["FR"]["inputs"].get(absent).is_none());
            }
            assert_eq!(g["FRC"]["inputs"]["clip"], json!(["C", 0]));
            assert_eq!(g["FRC"]["inputs"]["vae"], json!(["V", 0]));
            assert_eq!(g["FRG"]["inputs"]["model"], json!(["SS", 0]));
            assert_eq!(g["Z"]["inputs"]["denoise"], 0.25);
            // The adapter cuts its own full schedule at the face strength (i2i denoise ignored).
            assert!(g.get("FRB").is_none() && g.get("FRZ").is_none());
            assert_eq!(g["FR"]["inputs"]["strength"], 0.35);
            assert_eq!(g["FR"]["inputs"]["steps"], g["Z"]["inputs"]["steps"]);
            assert_eq!(
                g["FR"]["inputs"]["scheduler"],
                g["Z"]["inputs"]["scheduler"]
            );
            assert_eq!(
                g["PG"],
                json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":["FR",0]}})
            );
            assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
            assert_eq!(
                g["B7"]["inputs"]["filename_prefix"],
                format!("{}_original", i["outputPrefix"].as_str().unwrap())
            );
            let mut restored = i.clone();
            restored.as_object_mut().unwrap().remove("faceRefine");
            assert_eq!(compile(&restored).unwrap().to_string(), off.to_string());
        }
    }
}

#[test]
fn minimax_h3_references_take_the_still_path_with_the_source_as_picture_one() {
    let i = h3_still_intent();
    let g = compile(&i).unwrap();
    for gone in ["2", "3", "4", "HE", "QI", "X"] {
        assert!(g.get(gone).is_none(), "{gone} left in the H3 still graph");
    }
    assert_eq!(
        g["HR"],
        json!({"class_type":"MiniMaxH3ReferenceToVideo","inputs":{"clip":["C",0],"vae":["V",0],"prompt":"a cat","width":1024,"height":768,"length":5,"ref_image_size":"match",
            "ref_images.ref_image_0":["8",0],"ref_images.ref_image_1":["RI0",0],"ref_images.ref_image_2":["RI1",0]}})
    );
    assert_eq!(g["RI1"]["inputs"]["image"], "pose.png");
    assert_eq!(g["9"]["inputs"]["pixels"], json!(["8", 0]));
    assert_eq!(g["AS"]["inputs"], json!({"av_latent":["HR",1]}));
    assert_eq!(
        g["AC"]["inputs"],
        json!({"samples":["AS",1],"dim":"x","index":0,"amount":2})
    );
    assert_eq!(
        g["CA"]["inputs"],
        json!({"video_latent":["9",0],"audio_latent":["AC",0]})
    );
    assert_eq!(g["B"]["inputs"]["conditioning"], json!(["HR", 0]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["CA", 0]));
    assert_eq!(g["Z"]["inputs"]["denoise"], json!(1.0));
    assert_eq!(g["7"]["inputs"]["images"], json!(["F", 0]));
    let mut saver = g.clone();
    civitai_saver(
        &mut saver,
        &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
        &i,
    );
    assert_eq!(saver["M"]["inputs"]["node_positive"], json!(["HR", 0]));
    assert_eq!(saver["M"]["inputs"]["text_positive"], "a cat");
    assert!(saver["M"]["inputs"].get("node_negative").is_none());
    // Masked + partial denoise: the noise mask stays on the encoded crop, the intent denoise applies.
    let mut masked = i.clone();
    masked["denoise"] = json!(0.6);
    masked["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    masked["inpaintCrop"] =
        json!({"x":40,"y":20,"width":120,"height":80,"targetWidth":1024,"targetHeight":768});
    let g = compile(&masked).unwrap();
    assert_eq!(
        g["HR"]["inputs"]["ref_images.ref_image_0"],
        json!(["IS", 0])
    );
    assert_eq!(g["X"]["inputs"]["samples"], json!(["9", 0]));
    assert_eq!(g["CA"]["inputs"]["video_latent"], json!(["X", 0]));
    assert_eq!(g["Z"]["inputs"]["denoise"], json!(0.6));
    assert_eq!(g["IR"]["inputs"]["image"], json!(["F", 0]));
    assert_eq!(g["7"]["inputs"]["images"], json!(["Y", 0]));
    let mut most = i.clone();
    most["nativeImageReference"]["images"] =
        json!((0..8).map(|n| format!("r{n}.png")).collect::<Vec<_>>());
    assert_eq!(
        compile(&most).unwrap()["HR"]["inputs"]["ref_images.ref_image_8"],
        json!(["RI7", 0])
    );
    for (k, v) in [
        (
            "images",
            json!((0..9).map(|n| format!("r{n}.png")).collect::<Vec<_>>()),
        ),
        ("images", json!(["../x.png"])),
        ("method", json!("qwen-image-2.1")),
    ] {
        let mut bad = i.clone();
        bad["nativeImageReference"][k] = v;
        assert!(compile(&bad).unwrap_err().contains("nativeImageReference"));
    }
    let mut foreign = qwen_intent();
    foreign["nativeImageReference"]["method"] = json!("minimax-h3");
    assert!(
        compile(&foreign).is_err(),
        "minimax-h3 outside the minimax encoder"
    );
}

/// Auto Refine passes (denoise 0.25 with a mask) used to regenerate the whole crop at denoise 1.
#[test]
fn minimax_h3_partial_denoise_without_references_keeps_the_mask_and_the_intent_denoise() {
    let mut i = h3_still_intent();
    i.as_object_mut().unwrap().remove("nativeImageReference");
    i["denoise"] = json!(0.25);
    i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    let g = compile(&i).unwrap();
    assert_eq!(g["Z"]["inputs"]["denoise"], json!(0.25));
    assert_eq!(g["X"]["class_type"], "SetLatentNoiseMask");
    assert_eq!(g["CA"]["inputs"]["video_latent"], json!(["X", 0]));
    assert_eq!(
        g["HR"]["inputs"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| k.starts_with("ref_images."))
            .count(),
        1
    );
    assert!(g.get("HE").is_none());
}

#[test]
fn inpaint_crop_and_blur_use_model_resolution_and_restore_original_coordinates() {
    let mut i = intent();
    i["inputImage"] = json!("out.png [output]");
    i["denoise"] = json!(0.8);
    i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    i["maskBlur"] = json!(8);
    i["inpaintCrop"] =
        json!({"x":40,"y":20,"width":120,"height":80,"targetWidth":1024,"targetHeight":1024});
    let g = compile(&i).unwrap();
    assert_eq!(
        g["IC"]["inputs"],
        json!({"image":["8",0],"x":40,"y":20,"width":120,"height":80})
    );
    assert_eq!(
        g["IS"]["inputs"],
        json!({"image":["IC",0],"upscale_method":"lanczos","width":1024,"height":1024,"crop":"disabled"})
    );
    assert_eq!(g["9"]["inputs"]["pixels"], json!(["IS", 0]));
    assert_eq!(
        g["MB"]["inputs"],
        json!({"image":["MI",0],"blur_radius":8,"sigma":1})
    );
    assert_eq!(g["MC"]["inputs"]["mask"], json!(["BM", 0]));
    assert_eq!(g["X"]["inputs"]["mask"], json!(["NM", 0]));
    assert_eq!(
        g["Y"]["inputs"],
        json!({"destination":["8",0],"source":["IR",0],"x":40,"y":20,"resize_source":false,"mask":["MC",0]})
    );
    assert_eq!(g["IR"]["inputs"]["width"], 120);
    assert_eq!(g["IR"]["inputs"]["height"], 80);
    for bad in [json!(-1), json!(1.5), json!(32), json!(65), Value::Null] {
        let mut v = i.clone();
        v["maskBlur"] = bad;
        assert!(compile(&v).is_err());
    }
    for (key, bad) in [
        ("x", json!(-1)),
        ("width", json!(9000)),
        ("targetWidth", json!(999)),
        ("extra", json!(1)),
    ] {
        let mut v = i.clone();
        v["inpaintCrop"][key] = bad;
        assert!(compile(&v).is_err());
    }
    let mut layered = i.clone();
    layered["inputLayers"] =
        json!([{"image":"out.png [output]","x":0,"y":0,"width":64,"height":64}]);
    layered["options"] = json!({"vaeTile":512});
    let layered = compile(&layered).unwrap();
    assert_eq!(layered["IC"]["inputs"]["image"], json!(["B0", 0]));
    assert_eq!(layered["Y"]["inputs"]["destination"], json!(["B0", 0]));
    assert_eq!(layered["9"]["class_type"], "VAEEncodeTiled");
    assert_eq!(layered["9"]["inputs"]["pixels"], json!(["IS", 0]));
    let mut no_mask = i.clone();
    no_mask.as_object_mut().unwrap().remove("inputMask");
    assert!(compile(&no_mask).is_err());
    i.as_object_mut().unwrap().remove("inpaintCrop");
    i["maskBlur"] = json!(0);
    let zero = compile(&i).unwrap();
    i.as_object_mut().unwrap().remove("maskBlur");
    assert_eq!(zero, compile(&i).unwrap());
}

#[tokio::test]
async fn prepare_requires_only_emitted_crop_and_blur_nodes() {
    let mut failures = vec![];
    for (crop, blur) in [(false, 0), (false, 8), (true, 0), (true, 8)] {
        let mut i = intent();
        i["inputImage"] = json!("ref.png");
        i["denoise"] = json!(0.8);
        i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
        i["maskBlur"] = json!(blur);
        if crop {
            i["inpaintCrop"] = json!({"x":40,"y":20,"width":120,"height":80,"targetWidth":1024,"targetHeight":1024});
        }
        let mut required = vec![
            "LoadImageMask",
            "SetLatentNoiseMask",
            "ImageCompositeMasked",
        ];
        if crop {
            required.extend(["ImageScale", "ImageCrop", "CropMask"]);
        }
        if crop || blur > 0 {
            required.extend(["MaskToImage", "ImageToMask"]);
        }
        if blur > 0 {
            required.push("ImageBlur");
        }
        for absent in std::iter::once(None).chain(required.iter().copied().map(Some)) {
            let mut info = nodes();
            for name in &required {
                info[*name] = json!({});
            }
            if let Some(name) = absent {
                info.as_object_mut().unwrap().remove(name);
            }
            let (base, task) = server(move |path, _| {
                assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
                (200, info.to_string())
            })
            .await;
            let result = Jobs::default().prepare(base, i.clone()).await;
            task.abort();
            match (absent, result) {
                (None, Ok(_)) => {}
                (Some(name), Err(error)) if error.contains(name) => {}
                (absent, result) => failures.push(format!(
                    "crop={crop}, blur={blur}, absent={absent:?}: {result:?}"
                )),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn h3_session_logs_invalid_input_without_payloads() {
    for session in [
        "secret-session/credential".to_owned(),
        "secret-session\nforged".to_owned(),
        "é-secret-session".to_owned(),
        "s".repeat(81),
    ] {
        assert_eq!(
            native_h3_session(
                "http://secret-user:secret-pass@private.invalid/".into(),
                session
            )
            .await
            .unwrap_err(),
            "Invalid continuity session"
        );
    }
    let reports: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| {
            e.text
                .starts_with("WARN: H3 continuity session-list: invalid session")
        })
        .collect();
    assert!(
        !reports.is_empty(),
        "validation failure must reach shared Logs"
    );
    assert!(
        reports.len() <= 2,
        "repeated invalid input must not flood Logs"
    );
    for entry in reports {
        assert_eq!(entry.source, crate::logs::Source::Deas);
        for secret in ["secret-", "private.invalid", "forged", "session=", "é"] {
            assert!(!entry.text.contains(secret), "{}", entry.text);
        }
    }
}

#[tokio::test]
async fn h3_session_logs_endpoint_http_and_shape_failures_without_secrets_or_flooding() {
    let endpoint_session = "log-endpoint-session";
    assert_eq!(
        native_h3_session(
            "http://secret-user:secret-pass@private.invalid/private-secret?secret-token".into(),
            endpoint_session.into(),
        )
        .await
        .unwrap_err(),
        "Backend URL must not contain credentials, a query, or a fragment"
    );
    let endpoint_logs: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.contains(&format!("session={endpoint_session};")))
        .collect();
    assert_eq!(endpoint_logs.len(), 1);
    assert!(endpoint_logs[0]
        .text
        .starts_with("WARN: H3 continuity session-list: invalid backend endpoint"));

    let (base, task) = server(|path, _| {
        assert_eq!(path, "GET /comfy/df_h3_continuity/session/log-http-session HTTP/1.1");
        (503, json!({"error":"secret-body secret-token http://secret-user:secret-pass@private.invalid/"}).to_string())
    })
    .await;
    for _ in 0..6 {
        assert_eq!(
            native_h3_session(base.clone(), "log-http-session".into())
                .await
                .unwrap_err(),
            "Native job endpoint returned HTTP 503 Service Unavailable"
        );
    }
    task.abort();
    let request_logs: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.contains("session=log-http-session;"))
        .collect();
    assert_eq!(
        request_logs.len(),
        2,
        "only first cause and first recurrence are immediate"
    );
    assert!(request_logs[0]
        .text
        .starts_with("ERROR: H3 continuity session-list: backend request failed"));
    assert!(request_logs[0].text.contains("repeated=0"));
    assert!(request_logs[1].text.contains("repeated=1"));

    let (base, task) = server(|_, _| {
        (
            200,
            json!({"clips":{"secret-body":"secret-token"}}).to_string(),
        )
    })
    .await;
    for _ in 0..6 {
        assert_eq!(
            native_h3_session(base.clone(), "log-shape-session".into())
                .await
                .unwrap_err(),
            "Malformed continuity session"
        );
    }
    task.abort();
    let shape_logs: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.contains("session=log-shape-session;"))
        .collect();
    assert_eq!(shape_logs.len(), 2);
    assert!(shape_logs[0]
        .text
        .starts_with("ERROR: H3 continuity session-list: malformed response"));
    assert!(shape_logs[1].text.contains("repeated=1"));

    for entry in endpoint_logs.iter().chain(&request_logs).chain(&shape_logs) {
        assert_eq!(entry.source, crate::logs::Source::Deas);
        for secret in ["secret-", "private.invalid", "http://", "https://"] {
            assert!(!entry.text.contains(secret), "{}", entry.text);
        }
    }
}

#[tokio::test]
async fn h3_session_is_read_only_bounded_and_input_upload_checks_magic_bytes() {
    assert!(
        native_h3_session("http://127.0.0.1:1/".into(), "a/b".into())
            .await
            .is_err()
    );
    let (base, server) = server(|path, _| {
        assert_eq!(path, "GET /comfy/df_h3_continuity/session/deas-ab12 HTTP/1.1");
        (200, json!({"latest_id":"c2","ready_count":2,"clips":[
            {"clip_id":"c2","parent_id":"c1","frames":243,"completed_ns":20,"export":{"filename":"take_00002.webm","subfolder":"video","type":"output","kind":"segment","start_frame":124,"frames":119},"status":"ready"},
            {"clip_id":"c1","parent_id":"","frames":124,"completed_ns":10,"export":{"filename":"../x.webm","subfolder":"","type":"output"}},
            {"clip_id":"../evil","frames":1,"completed_ns":1}]}).to_string())
    })
    .await;
    let value = native_h3_session(base, "deas-ab12".into()).await.unwrap();
    assert_eq!(
        value,
        json!({"latestId":"c2","clips":[
        {"clipId":"c2","parent":"c1","frames":243,"completed":20,"export":{"filename":"take_00002.webm","subfolder":"video","type":"output","startFrame":124,"frames":119}},
        {"clipId":"c1","parent":null,"frames":124,"completed":10,"export":null}]})
    );
    server.abort();
    let dir = tempfile::tempdir().unwrap();
    let gif = dir.path().join("a.gif");
    std::fs::write(&gif, b"GIF89a").unwrap();
    assert!(
        native_input_upload("http://127.0.0.1:1/".into(), gif.to_str().unwrap().into())
            .await
            .is_err()
    );
    assert!(native_input_upload(
        "http://127.0.0.1:1/".into(),
        dir.path().to_str().unwrap().into()
    )
    .await
    .is_err());
}

#[tokio::test]
async fn local_video_upload_cancel_validation_and_logs() {
    let base = "http://127.0.0.1:1/";
    let before_cancel = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("ERROR: Native input-upload:"))
        .count();
    assert_eq!(selected_video_upload(base, None).await.unwrap(), None);
    assert_eq!(
        crate::logs::native_logs(0)
            .into_iter()
            .filter(|e| e.text.starts_with("ERROR: Native input-upload:"))
            .count(),
        before_cancel
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret-local-video.mp4");
    std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
    assert!(selected_video_upload(base, Some(path.clone()))
        .await
        .unwrap_err()
        .contains("video"));
    std::fs::write(&path, b"\0\0\0\x18ftypisom").unwrap();
    let before = std::fs::read(&path).unwrap();
    for _ in 0..5 {
        assert!(selected_video_upload(base, Some(path.clone()))
            .await
            .is_err());
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let logs: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("ERROR: Native input-upload:"))
        .collect();
    assert!(!logs.is_empty());
    assert!(logs.len() <= 2);
    assert!(logs.iter().all(|e| e.source == crate::logs::Source::Deas
        && !e.text.contains("secret")
        && !e.text.contains("http")));
}

#[tokio::test]
async fn local_video_upload_posts_video_only_and_preserves_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Original 电影.mov");
    let original = b"\0\0\0\x14ftypqt  fixture";
    std::fs::write(&path, original).unwrap();
    for outcome in ["success", "http", "tampered", "oversized"] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/comfy/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"--\r\n") {
                let mut buf = [0; 4096];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
            }
            let text = String::from_utf8(bytes).unwrap();
            assert!(text.starts_with("POST /comfy/api/upload/image HTTP/1.1"));
            assert!(text.contains("name=\"subfolder\"\r\n\r\n\r\n"));
            assert!(text.contains("name=\"overwrite\"\r\n\r\nfalse\r\n"));
            assert!(text.contains("name=\"type\"\r\n\r\ninput\r\n"));
            assert!(!text.contains("Original"));
            let name = text
                .split("filename=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .to_owned();
            assert!(name.starts_with("deas-input-") && name.ends_with(".mov"));
            let body = match outcome {
                "tampered" => json!({"name":"../secret.mov","subfolder":""}).to_string(),
                "oversized" => format!(
                    "{}{}",
                    " ".repeat(RESPONSE_LIMIT + 1),
                    json!({"name":name,"subfolder":""})
                ),
                _ => json!({"name":name,"subfolder":""}).to_string(),
            };
            let status = if outcome == "http" {
                "503 Service Unavailable"
            } else {
                "200 OK"
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            name
        });
        let result = selected_video_upload(&base, Some(path.clone())).await;
        let name = task.await.unwrap();
        if outcome == "success" {
            assert_eq!(result.unwrap(), Some(name));
        } else {
            assert!(result.is_err(), "{outcome}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len((512 << 20) + 1)
        .unwrap();
    assert!(selected_video_upload("http://127.0.0.1:1/", Some(path))
        .await
        .unwrap_err()
        .contains("512 MiB"));
}

#[test]
fn reference_files_are_sniffed_by_magic_bytes() {
    let mut mp4 = vec![0, 0, 0, 0x18];
    mp4.extend(b"ftypisom");
    let mut mov = vec![0, 0, 0, 0x14];
    mov.extend(b"ftypqt  ");
    let mut m4a = vec![0, 0, 0, 0x1c];
    m4a.extend(b"ftypM4A ");
    let mut webm = b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84".to_vec();
    webm.extend(b"webm");
    for (head, want) in [
        (b"\x89PNG\r\n\x1a\n".to_vec(), Some(("image", "png"))),
        (b"RIFF\0\0\0\0WEBPVP8 ".to_vec(), Some(("image", "webp"))),
        (b"RIFF\0\0\0\0WAVEfmt ".to_vec(), Some(("audio", "wav"))),
        (mp4, Some(("video", "mp4"))),
        (mov, Some(("video", "mov"))),
        (m4a, Some(("audio", "m4a"))),
        (webm, Some(("video", "webm"))),
        (
            b"\x1a\x45\xdf\xa3\x9f\x42\x82\x88matroska".to_vec(),
            Some(("video", "mkv")),
        ),
        (b"ID3\x04".to_vec(), Some(("audio", "mp3"))),
        (b"fLaC".to_vec(), Some(("audio", "flac"))),
        (b"OggS".to_vec(), Some(("audio", "ogg"))),
        (b"GIF89a".to_vec(), None),
        (vec![], None),
    ] {
        assert_eq!(crate::jobs::sniff_media(&head), want);
    }
}

#[test]
fn reference_uploads_are_content_addressed_not_uuid_per_run() {
    // #89: picking the same reference again must reuse one backend copy, not accumulate a UUID file per run.
    let png: &[u8] = b"\x89PNG\r\n\x1a\n fake";
    let again = content_addressed_name(png, "png");
    assert_eq!(again, content_addressed_name(png, "png"));
    assert_eq!(
        again,
        "ddad34e3b30a4dcd916d2b61c2d0b78bbbbb7ed5ffea73f387cb0a4a65421a60.png"
    );
    assert_ne!(
        again,
        content_addressed_name(b"\x89PNG\r\n\x1a\n other", "png")
    );
    // A hash name is 64 hex chars plus the sniffed extension - no uuid, no spaces, no parentheses - so it is a
    // portable identifier inside the deas-inputs plane and never a ` (N)` collision variant. Masks keep their
    // per-edit fresh name (they are edited results, not picked references).
    assert_eq!(again.len(), 64 + ".png".len());
    assert!(model_name(&format!("{INPUT_FOLDER}/{again}")));
    assert!(!collision_variant(&again, &again, "png"));
}

/// Serve one `upload/image` request; answer the posted name and the requested type.
async fn mask_upload_server(listener: tokio::net::TcpListener, kind: &'static str) -> String {
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut bytes = vec![];
    while !bytes.ends_with(b"--\r\n") {
        let mut buf = [0; 4096];
        let n = socket.read(&mut buf).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n]);
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    assert!(
        text.contains(&format!("name=\"type\"\r\n\r\n{kind}\r\n")),
        "{text}"
    );
    let name = text
        .split("filename=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let body = json!({"name":name,"subfolder":"deas-masks","type":kind}).to_string();
    socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    name
}

/// Studio scratch (masks, flattened layers, edited composites) never lands in the input folder:
/// it goes to the backend's temp folder and carries ComfyUI's `[temp]` annotation, which core
/// LoadImage/LoadImageMask resolve; `input: true` (the H3 Director timeline) and the Agent API keep
/// the input placement.
#[tokio::test]
async fn studio_scratch_uploads_go_to_the_temp_folder_and_input_stays_opt_in() {
    let png = b"\x89PNG\r\n\x1a\nscratch".to_vec();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(mask_upload_server(listener, "temp"));
    let stored = native_mask_upload(base, png.clone(), None).await.unwrap();
    assert_eq!(stored, format!("deas-masks/{} [temp]", task.await.unwrap()));
    assert!(mask_name(&stored));
    for (input, agent) in [(Some(true), false), (None, true)] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(mask_upload_server(listener, "input"));
        let stored = if agent {
            input_mask_upload(base, png.clone()).await.unwrap()
        } else {
            native_mask_upload(base, png.clone(), input).await.unwrap()
        };
        assert_eq!(stored, format!("deas-masks/{}", task.await.unwrap()));
        assert!(mask_name(&stored));
    }
    // A backend that stored the file elsewhere than asked is refused.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = vec![];
        while !bytes.ends_with(b"--\r\n") {
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            bytes.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let name = text
            .split("filename=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned();
        let body = json!({"name":name,"subfolder":"deas-masks","type":"input"}).to_string();
        socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    });
    assert!(native_mask_upload(base, png, None).await.is_err());
    task.await.unwrap();
    assert!(!mask_name(
        "deas-masks/2f1e9d4c-7b3a-4e5f-9c8d-1a2b3c4d5e6f.png [output]"
    ));
    assert!(!mask_name(
        "deas-masks/2f1e9d4c-7b3a-4e5f-9c8d-1a2b3c4d5e6f.png[temp]"
    ));
}

#[tokio::test]
async fn mask_upload_posts_a_fresh_png_name_into_the_mask_folder() {
    assert!(
        native_mask_upload("http://127.0.0.1:1/".into(), b"GIF89a".to_vec(), None)
            .await
            .is_err()
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/comfy", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = vec![];
        while !bytes.ends_with(b"--\r\n") {
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(
            text.starts_with("POST /comfy/api/upload/image HTTP/1.1"),
            "{text}"
        );
        let name = text
            .split("filename=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned();
        assert!(
            text.contains("name=\"subfolder\"\r\n\r\ndeas-masks\r\n")
                && text.contains("\x0c\x0d\x0e")
        );
        let body = json!({"name":name,"subfolder":"deas-masks","type":"input"}).to_string();
        socket.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        name
    });
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(b"\x0c\x0d\x0e");
    let stored = native_mask_upload(base, png, Some(true)).await.unwrap();
    assert_eq!(stored, format!("deas-masks/{}", task.await.unwrap()));
    assert!(mask_name(&stored));
}

#[test]
fn input_layers_paste_scaled_images_onto_the_source_before_resize_and_inpaint() {
    let mut with = intent();
    with["inputImage"] = json!("src.png [output]");
    with["denoise"] = json!(0.6);
    with["inputLayers"] = json!([{"image":"cat.png","x":10,"y":20,"width":100,"height":50},{"image":"dog.png [output]","x":0,"y":0,"width":8,"height":8}]);
    let graph = compile(&with).unwrap();
    assert_eq!(graph["R0"]["inputs"]["image"], json!(["I0", 0]));
    assert_eq!(
        graph["B0"]["inputs"],
        json!({"destination":["8",0],"source":["R0",0],"x":10,"y":20,"resize_source":false})
    );
    assert_eq!(graph["B1"]["inputs"]["destination"], json!(["B0", 0]));
    assert_eq!(graph["9"]["inputs"]["pixels"], json!(["B1", 0]));
    let mut resized = with.clone();
    resized["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
    assert_eq!(
        compile(&resized).unwrap()["S"]["inputs"]["image"],
        json!(["B1", 0])
    );
    let mut masked = with.clone();
    masked["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    assert_eq!(
        compile(&masked).unwrap()["Y"]["inputs"]["destination"],
        json!(["B1", 0])
    );
    for bad in [
        json!([]),
        json!([{"image":"../x.png","x":0,"y":0,"width":8,"height":8}]),
        json!([{"image":"x.png","x":0,"y":0,"width":0,"height":8}]),
        json!([{"image":"x.png","x":-1,"y":0,"width":8,"height":8}]),
        json!([{"image":"x.png","x":0,"y":0,"width":8}]),
        json!(vec![
            json!({"image":"x.png","x":0,"y":0,"width":8,"height":8});
            5
        ]),
    ] {
        let mut v = with.clone();
        v["inputLayers"] = bad;
        assert!(compile(&v).is_err(), "accepted {v}");
    }
    let mut no_image = intent();
    no_image["inputLayers"] = with["inputLayers"].clone();
    assert!(compile(&no_image).is_err());
}

#[tokio::test]
async fn prepare_checks_input_layers_against_the_backend_list() {
    let mut list = nodes();
    list["ImageScale"] = json!({});
    list["ImageCompositeMasked"] = json!({});
    list["LoadImageMask"] = json!({});
    list["SetLatentNoiseMask"] = json!({});
    let (base, task) = server(move |_, _| (200, list.to_string())).await;
    let jobs = Jobs::default();
    let mut with = intent();
    with["inputImage"] = json!("ref.png");
    with["denoise"] = json!(0.6);
    // The uploaded mask is not in object_info's top-level input list; ComfyUI checks it.
    with["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    with["inputLayers"] = json!([{"image":"my ref ä.png","x":0,"y":0,"width":8,"height":8},{"image":"DEAS/out.png [output]","x":0,"y":0,"width":8,"height":8}]);
    assert!(jobs.prepare(base.clone(), with.clone()).await.is_ok());
    // A flattened painted layer carries the mask-upload name; only the exact uuid form passes.
    with["inputLayers"][0]["image"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    assert!(jobs.prepare(base.clone(), with.clone()).await.is_ok());
    with["inputLayers"][0]["image"] = json!("deas-masks/other.png");
    assert!(jobs.prepare(base.clone(), with.clone()).await.is_err());
    with["inputLayers"][0]["image"] = json!("missing.png");
    assert!(jobs.prepare(base, with).await.is_err());
    task.abort();
}

/// `DEAS_LIVE_COMFY=<url> DEAS_LIVE_MASK=<png> cargo test --lib live_mask_upload -- --ignored --nocapture` (throwaway backend only).
#[tokio::test]
#[ignore]
async fn live_mask_upload() {
    let base = std::env::var("DEAS_LIVE_COMFY").unwrap();
    let png = std::fs::read(std::env::var("DEAS_LIVE_MASK").unwrap()).unwrap();
    println!("{}", native_mask_upload(base, png, None).await.unwrap());
}

#[test]
fn image_compile_rejects_video_only_families() {
    let mut i = intent();
    i["family"] = json!("minimax-h3-hyperflow");
    assert!(
        compile(&i).unwrap_err().contains("video-only"),
        "top-level family reached the image graph"
    );
    let mut i = intent();
    i["diffusion"] = json!({"textEncoder":"e.safetensors","clipType":"stable_diffusion","vae":"v.safetensors","family":"minimax-h3-hyperflow"});
    let e = compile(&i).unwrap_err();
    assert!(e.contains("video-only"), "diffusion.family: {e}");
}

#[test]
fn temporal_latent_tiled_refine_direct_intents_are_rejected() {
    for (family, clip_type) in [("anima", "stable_diffusion"), ("krea-2", "krea2")] {
        for selection in ["family", "diffusion", "clipType"] {
            let mut i = intent();
            i["diffusion"] = json!({"textEncoder":"clip.safetensors","clipType":clip_type,"vae":"vae.safetensors"});
            if selection == "family" {
                i["family"] = json!(family);
                i["diffusion"]["family"] = json!("sdxl");
            } else if selection == "diffusion" {
                i["diffusion"]["family"] = json!(family);
            }
            i["refine"] = json!({"width":1024,"height":1536,"denoise":0.3});
            assert!(compile(&i).is_ok(), "untiled {family}/{selection}");
            i["refine"]["tiled"] = json!({"tileWidth":512,"tileHeight":768,"overlap":64});
            assert!(
                compile(&i).unwrap_err().contains("temporal latent"),
                "{family}/{selection}"
            );
        }
    }
    for family in ["anima", "krea-2", "minimax-h3"] {
        let mut i = intent();
        i["family"] = json!(family);
        i["refine"] = json!({"width":1024,"height":1536,"denoise":0.3,"tiled":{"tileWidth":512,"tileHeight":768,"overlap":64}});
        assert!(compile(&i).unwrap_err().contains("temporal latent"));
        i["steps"] = json!(2);
        i["sigmas"] = json!([1.0, 0.5, 0.0]);
        i["refine"]["sigmas"] = json!([0.5, 0.0]);
        assert!(compile(&i).unwrap_err().contains("temporal latent"));
        if family != "minimax-h3" {
            i["refine"].as_object_mut().unwrap().remove("tiled");
            assert_eq!(
                compile(&i).unwrap()["R5"]["class_type"],
                "SamplerCustomAdvanced"
            );
        }
    }
    // An explicit SDXL selection wins over a conflicting diffusion-family hint.
    let mut i = intent();
    i["family"] = json!("sdxl");
    i["diffusion"] = json!({"family":"anima","textEncoder":"clip.safetensors","clipType":"stable_diffusion","vae":"vae.safetensors"});
    i["refine"] = json!({"width":1024,"height":1536,"denoise":0.3,"tiled":{"tileWidth":512,"tileHeight":768,"overlap":64}});
    assert_eq!(
        compile(&i).unwrap()["RT"]["class_type"],
        "DaSiWaTiledDiffusion"
    );
    // H3 already rejects every refine pass, including direct tiled requests.
    i["family"] = json!("minimax-h3");
    i["diffusion"]["clipType"] = json!("minimax");
    i["diffusion"]["family"] = json!("minimax-h3");
    i["inputImage"] = json!("ref.png");
    i["denoise"] = json!(0.5);
    i["h3Edit"] = json!({"shiftVideo":3,"shiftAudio":3});
    assert!(compile(&i)
        .unwrap_err()
        .contains("refine pass are not supported"));
}

#[test]
fn anima_lora_remap_only_replaces_the_explicit_anima_lora_chain() {
    let mut i = intent();
    i["diffusion"] = json!({"family":"anima","textEncoder":"clip.safetensors","clipType":"stable_diffusion","vae":"vae.safetensors"});
    i["loras"] = json!([{"name":"legacy.safetensors","strength":0.7},{"name":"native.safetensors","strength":-0.2}]);
    let ordinary = compile(&i).unwrap();
    assert_eq!(ordinary["L1"]["class_type"], "LoraLoader");
    i["animaLoraRemap"] = json!(false);
    assert_eq!(ordinary, compile(&i).unwrap());
    i["animaLoraRemap"] = json!(true);
    let mut expected = ordinary;
    for node in ["L1", "L2"] {
        expected[node]["class_type"] = json!(ANIMA_LORA_NODE);
    }
    assert_eq!(expected, compile(&i).unwrap());
    i["family"] = json!("sdxl");
    assert!(compile(&i).unwrap_err().contains("Anima image model"));
    i["animaLoraRemap"] = json!(1);
    assert!(compile(&i).unwrap_err().contains("expected a boolean"));
}

#[tokio::test]
async fn temporal_latent_tiled_refine_prepare_rejects_before_backend_access() {
    let jobs = Jobs::default();
    for family in ["anima", "krea-2", "minimax-h3"] {
        let mut i = intent();
        i["family"] = json!(family);
        i["refine"] = json!({"width":1024,"height":1536,"denoise":0.3,"tiled":{"tileWidth":512,"tileHeight":768,"overlap":64}});
        // A valid but unbound endpoint proves rejection happens before capability discovery.
        let error = jobs
            .prepare("http://127.0.0.1:1".into(), i)
            .await
            .unwrap_err();
        assert!(error.contains("temporal latent"), "{family}: {error}");
        assert!(jobs.lock().unwrap().plan.is_none());
    }
}

#[test]
fn refine_pass_upscales_resizes_and_resamples_after_the_first_decode() {
    let mut i = intent();
    i["refine"] =
        json!({"width":1024,"height":1536,"denoise":0.3,"upscaleModel":"2x-Sharp.safetensors"});
    let g = compile(&i).unwrap();
    assert_eq!(g["RU"]["inputs"]["image"], json!(["6", 0]));
    assert_eq!(g["RL"]["inputs"]["model_name"], "2x-Sharp.safetensors");
    assert_eq!(
        g["RS"]["inputs"],
        json!({"image":["RU",0],"upscale_method":"lanczos","width":1024,"height":1536,"crop":"disabled"})
    );
    assert_eq!(g["RE"]["inputs"]["pixels"], json!(["RS", 0]));
    assert_eq!(g["R5"]["inputs"]["latent_image"], json!(["RE", 0]));
    assert_eq!(g["R5"]["inputs"]["denoise"], json!(0.3));
    assert_eq!(g["R5"]["inputs"]["seed"], json!(123));
    assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
    assert_eq!(
        g["PG"],
        json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":["R6",0]}})
    );
    // Same size without a model: no resample of the first pass.
    i["refine"] = json!({"width":512,"height":768,"denoise":0.3});
    let g = compile(&i).unwrap();
    assert!(g.get("RS").is_none() && g.get("RL").is_none());
    assert_eq!(g["RE"]["inputs"]["pixels"], json!(["6", 0]));
    // Model-fixed schedules carry their own refine tail.
    i["steps"] = json!(2);
    i["sigmas"] = json!([1.0, 0.5, 0.0]);
    assert!(compile(&i).is_err());
    i["refine"]["sigmas"] = json!([0.5, 0.0]);
    let g = compile(&i).unwrap();
    assert_eq!(g["RZ"]["inputs"]["sigmas"], "0.5, 0");
    assert_eq!(g["R5"]["class_type"], "SamplerCustomAdvanced");
    for (k, bad) in [
        ("width", json!(1001)),
        ("denoise", json!(0)),
        ("upscaleModel", json!("../x.pth")),
        ("extra", json!(1)),
        (
            "tiled",
            json!({"tileWidth":1024,"tileHeight":1024,"overlap":1024}),
        ),
        (
            "tiled",
            json!({"tileWidth":1024,"tileHeight":1024,"overlap":12}),
        ),
        (
            "tiled",
            json!({"tileWidth":1004,"tileHeight":1024,"overlap":64}),
        ),
        ("tiled", json!({"tileWidth":1024,"tileHeight":1024})),
    ] {
        let mut v = i.clone();
        v["refine"][k] = bad;
        assert!(compile(&v).is_err(), "accepted {k}");
    }
    // Tiled refine: the DaSiWa tiling patch feeds only the refine sampler (own guider on the sigmas path).
    i["refine"]["tiled"] = json!({"tileWidth":1024,"tileHeight":1024,"overlap":128});
    let g = compile(&i).unwrap();
    assert_eq!(
        g["RT"]["inputs"],
        json!({"model":g["G"]["inputs"]["model"],"tile_width":1024,"tile_height":1024,"overlap":128})
    );
    assert_eq!(g["RG"]["inputs"]["model"], json!(["RT", 0]));
    assert_eq!(g["R5"]["inputs"]["guider"], json!(["RG", 0]));
    assert_eq!(g["5"]["inputs"]["guider"], json!(["G", 0]));
    i.as_object_mut().unwrap().remove("sigmas");
    i["refine"].as_object_mut().unwrap().remove("sigmas");
    let g = compile(&i).unwrap();
    assert_eq!(g["RT"]["inputs"]["model"], g["5"]["inputs"]["model"]);
    assert_eq!(g["R5"]["inputs"]["model"], json!(["RT", 0]));
    assert!(g.get("RG").is_none());
}

#[test]
fn upscale_model_runs_on_the_source_before_the_exact_resize() {
    let mut i = intent();
    i["inputImage"] = json!("ref.png");
    i["denoise"] = json!(0.35);
    i["upscaleModel"] = json!("2x-Sharp.safetensors");
    assert!(compile(&i).is_err(), "upscaleModel needs inputResize");
    i["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
    let g = compile(&i).unwrap();
    assert_eq!(g["UM"]["inputs"]["image"], json!(["8", 0]));
    assert_eq!(g["S"]["inputs"]["image"], json!(["UM", 0]));
    assert_eq!(g["9"]["inputs"]["pixels"], json!(["S", 0]));
}

fn image_postprocess_nodes() -> Value {
    let mut info = nodes();
    info["SaveImage"]["output"] = json!(["IMAGE"]);
    info["DEAS_ImagePostprocessGate"] = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
    info
}

#[tokio::test]
async fn h3_image_face_refine_prepare_requires_still_abi_gate_and_sam_checkpoint() {
    let mut i = h3_still_intent();
    i["inputImage"] = json!("ref.png");
    i["nativeImageReference"]["images"] = json!(["ref.png"]);
    i["faceRefine"] = h3_face_block();
    let graph = compile(&i).unwrap();
    for bad in ["none", "old ABI", "wrong ABI", "gate", "saver", "SAM"] {
        let mut info = image_postprocess_nodes();
        for node in graph.as_object().unwrap().values() {
            let class = node["class_type"].as_str().unwrap();
            if info.get(class).is_none() {
                info[class] = json!({});
            }
        }
        info.as_object_mut().unwrap().extend(
            crate::jobs_face_refine::tests::live_object_info()
                .as_object()
                .unwrap()
                .clone(),
        );
        info["DEAS_H3FaceRefine"]["input"]["optional"]["still_image"] =
            json!(["BOOLEAN",{"default":false}]);
        info["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"] =
            json!([[i["faceRefine"]["samCheckpoint"]]]);
        info["UNETLoader"] = json!({"input":{"required":{"unet_name":[[i["checkpoint"]]]}}});
        info["CLIPLoader"] = json!({"input":{"required":{"clip_name":[[i["diffusion"]["textEncoder"]]],"type":[["minimax"]]}}});
        info["VAELoader"] = json!({"input":{"required":{"vae_name":[[i["diffusion"]["vae"]]]}}});
        info["KSampler"]["input"]["required"]["scheduler"] = json!([["simple"]]);
        match bad {
            "old ABI" => {
                info["DEAS_H3FaceRefine"]["input"]["optional"]
                    .as_object_mut()
                    .unwrap()
                    .remove("still_image");
            }
            "wrong ABI" => {
                info["DEAS_H3FaceRefine"]["input"]["optional"]["still_image"] = json!(["INT"])
            }
            "gate" => {
                info["DEAS_ImagePostprocessGate"]["input"]["required"]["image"][1]["lazy"] =
                    json!(false)
            }
            "saver" => info["SaveImage"]["output"] = json!([]),
            "SAM" => info["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"] = json!([[]]),
            _ => {}
        }
        let (base, task) = server(move |path, _| {
            assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
            (200, info.to_string())
        })
        .await;
        let jobs = Jobs::default();
        let result = jobs.prepare(base, i.clone()).await;
        if bad == "none" {
            let plan = result.unwrap();
            assert_eq!(plan["graph"]["FR"]["inputs"]["still_image"], true);
            let session = jobs.lock().unwrap();
            assert_eq!(session.plan.as_ref().unwrap().intent, i);
            assert!(session
                .plan
                .as_ref()
                .unwrap()
                .local_models
                .selected
                .iter()
                .any(|(field, name)| field == "checkpoints"
                    && name == i["faceRefine"]["samCheckpoint"].as_str().unwrap()));
        } else {
            assert!(result.is_err(), "accepted {bad}");
            assert!(jobs.lock().unwrap().plan.is_none());
        }
        task.abort();
    }
}

#[tokio::test]
async fn image_postprocess_prepare_rechecks_effective_saver_without_blocking_plain_jobs() {
    for metadata in [false, true] {
        for compatible in [false, true] {
            let mut info = image_postprocess_nodes();
            if metadata {
                info["DaSiWa_MetadataConfig"] = json!({});
                info["DaSiWa_MetadataImageSaver"] =
                    json!({"output":if compatible {json!(["STRING"])} else {json!([])}});
            } else if !compatible {
                info["SaveImage"]["output"] = json!([]);
            }
            let (base, task) = server(move |path, _| {
                assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
                (200, info.to_string())
            })
            .await;
            let jobs = Jobs::default();
            assert!(jobs.prepare(base.clone(), intent()).await.is_ok());
            let mut i = intent();
            i["refine"] = json!({"width":512,"height":768,"denoise":0.3});
            let result = jobs.prepare(base, i).await;
            if compatible {
                result.unwrap();
                let session = jobs.lock().unwrap();
                let g = &session.plan.as_ref().unwrap().graph;
                assert_eq!(g["PG"]["inputs"]["baseline"], json!(["B7", 0]));
                assert_eq!(
                    g["B7"]["class_type"],
                    if metadata {
                        "DaSiWa_MetadataImageSaver"
                    } else {
                        "SaveImage"
                    }
                );
            } else {
                assert!(result.unwrap_err().contains("baseline-first lazy gate"));
            }
            task.abort();
        }
    }
}

#[tokio::test]
async fn prepare_checks_upscale_models_against_the_v3_backend_list() {
    let mut list = image_postprocess_nodes();
    list["UpscaleModelLoader"] = json!({"input":{"required":{"model_name":["COMBO",{"multiselect":false,"options":["2x-Sharp.safetensors"]}]}}});
    list["ImageUpscaleWithModel"] = json!({});
    list["ImageScale"] = json!({});
    let (base, task) = server(move |_, _| (200, list.to_string())).await;
    let jobs = Jobs::default();
    let mut with = intent();
    with["refine"] =
        json!({"width":1024,"height":1536,"denoise":0.3,"upscaleModel":"2x-Sharp.safetensors"});
    assert!(jobs.prepare(base.clone(), with.clone()).await.is_ok());
    with["refine"]["upscaleModel"] = json!("missing.pth");
    assert!(jobs.prepare(base, with).await.is_err());
    task.abort();
}

#[tokio::test]
async fn prepare_validates_input_image_against_the_backend_list() {
    let (base, task) = server(|_, _| (200, nodes().to_string())).await;
    let jobs = Jobs::default();
    let mut with = intent();
    with["inputImage"] = json!("ref.png");
    with["denoise"] = json!(0.6);
    assert!(jobs.prepare(base.clone(), with.clone()).await.is_ok());
    with["inputImage"] = json!("my ref ä.png"); // user file names with spaces/umlauts work
    assert!(jobs.prepare(base.clone(), with.clone()).await.is_ok());
    with["inputImage"] = json!("DEAS/out.png [output]"); // output images are resolved by ComfyUI, not object_info
    assert!(jobs.prepare(base.clone(), with.clone()).await.is_ok());
    with["inputImage"] = json!("missing.png");
    assert!(jobs.prepare(base, with).await.is_err());
    task.abort();
}

#[tokio::test]
async fn prepare_requires_fresh_native_prerequisites_and_replaces_only_unsubmitted_plan() {
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = count.clone();
    let (base, task) = server(move |path, _| {
        assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
        observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (200, nodes().to_string())
    })
    .await;
    let jobs = Jobs::default();
    let first = jobs.prepare(base.clone(), intent()).await.unwrap();
    let second = jobs.prepare(base.clone(), intent()).await.unwrap();
    assert_ne!(first["id"], second["id"]);
    assert!(jobs
        .submit(first["id"].as_str().unwrap().into(), true)
        .await
        .is_err());
    assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), 2);
    task.abort();
    for field in ["node", "model", "sampler", "scheduler"] {
        let mut info = nodes();
        match field {
            "node" => {
                info.as_object_mut().unwrap().remove("SaveImage");
            }
            "model" => {
                info["CheckpointLoaderSimple"]["input"]["required"]["ckpt_name"][0] = json!([])
            }
            "sampler" => info["KSampler"]["input"]["required"]["sampler_name"][0] = json!([]),
            _ => info["KSampler"]["input"]["required"]["scheduler"][0] = json!([]),
        }
        let (base, task) = server(move |path, _| {
            assert!(path.starts_with("GET "));
            (200, info.to_string())
        })
        .await;
        assert!(
            Jobs::default().prepare(base, intent()).await.is_err(),
            "{field}"
        );
        task.abort();
    }
    for url in [
        "http://user:secret@localhost:9",
        "http://@localhost:9",
        "http://localhost:9/?token=x",
        "http://localhost:9/#x",
        "file:///etc/passwd",
    ] {
        assert!(jobs.prepare(url.into(), intent()).await.is_err());
    }
}

#[tokio::test]
async fn post_ambiguity_keeps_native_id_without_retry_or_success_claim() {
    for (code,reply,expected) in [
        (0,String::new(),"unknown"), (302,"{}".into(),"unknown"),
        (200,"<html>not comfy</html>".into(),"unknown"), (200,"{broken".into(),"unknown"),
        (500,"{}".into(),"unknown"), (401,"{}".into(),"unknown"),
        (200,json!({"prompt_id":"../unsafe","number":1,"node_errors":{}}).to_string(),"unknown"),
        (200,json!({"prompt_id":PROMPT_ID.to_uppercase(),"number":1,"node_errors":{}}).to_string(),"unknown"),
        (200,json!({"prompt_id":PROMPT_ID,"number":-1,"node_errors":{}}).to_string(),"unknown"),
        (200,json!({"prompt_id":PROMPT_ID,"number":1}).to_string(),"unknown"),
        (400,json!({"error":{"message":"invalid prompt"},"node_errors":{"5":{"errors":["bad model"]}}}).to_string(),"failed"),
        (200,json!({"prompt_id":PROMPT_ID,"number":1,"node_errors":{"5":{"errors":["invalid"]}}}).to_string(),"failed"),
        (200," ".repeat(RESPONSE_LIMIT+1),"unknown"),
    ] {
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = count.clone();
        let (base,task) = server(move |path,_| {
            if path == "GET /comfy/object_info HTTP/1.1" {return (200,nodes().to_string());}
            assert_eq!(path,"POST /comfy/prompt HTTP/1.1");
            observed.fetch_add(1,std::sync::atomic::Ordering::SeqCst);
            (code,reply.clone())
        }).await;
        let jobs = Jobs::default();
        let plan = jobs.prepare(base,intent()).await.unwrap();
        let plan_id = plan["id"].as_str().unwrap().to_owned();
        let job = jobs.submit(plan_id.clone(),true).await.unwrap();
        assert_eq!(job["state"],expected,"{job}");
        if expected == "failed" {
            let marker = format!("execution-stage job={} node=5 stage=sampling event=rejected", job["id"].as_str().unwrap());
            assert!(crate::logs::native_logs(0).iter().any(|entry| entry.text.contains(&marker)),
                "submission rejection must identify the graph node without claiming execution");
        }
        assert!(job["promptId"].is_null());
        assert!(canonical_uuid(job["id"].as_str().unwrap()));
        assert_eq!(job["outputs"],json!([]));
        assert_eq!(job["generationReady"],false);
        assert!(job["error"].as_str().unwrap().chars().count() <= 800);
        assert_eq!(jobs.status(job["id"].as_str().unwrap().into()).await.unwrap(),job);
        assert!(jobs.submit(plan_id,true).await.is_err());
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst),1);
        task.abort();
    }
}

#[tokio::test]
async fn concurrent_submit_reserves_job_before_any_network_await() {
    let (base, task) = server(|path, _| {
        if path.starts_with("GET ") {
            (200, nodes().to_string())
        } else {
            (
                400,
                json!({"error":{"message":"validation failed"},"node_errors":{}}).to_string(),
            )
        }
    })
    .await;
    let jobs = Jobs::default();
    let plan = jobs.prepare(base.clone(), intent()).await.unwrap();
    let id = plan["id"].as_str().unwrap().to_owned();
    let (first, duplicate) =
        tokio::join!(jobs.submit(id.clone(), true), jobs.submit(id.clone(), true));
    // Which future reaches the reservation first is the runtime's choice; asserting a specific
    // winner made this a coin flip (roughly half of standalone runs). The contract is that exactly
    // one submit is accepted and the other is refused, both before any network await.
    let accepted: Vec<&Result<Value, String>> = [&first, &duplicate]
        .into_iter()
        .filter(|r| r.is_ok())
        .collect();
    assert_eq!(
        accepted.len(),
        1,
        "exactly one concurrent submit may be accepted; first={first:?} duplicate={duplicate:?}"
    );
    assert_eq!(accepted[0].as_ref().unwrap()["state"], "failed");
    assert!(jobs.submit(id, true).await.is_err());
    let next = jobs.prepare(base, intent()).await.unwrap();
    assert_ne!(plan["id"], next["id"]);
    task.abort();
}

#[tokio::test]
async fn submit_refuses_at_entry_while_a_cycle_holds_the_fence() {
    // LEG AF2-M18c (D-1): the gate ticket is held across the `submit` await below, for
    // the whole claim-test-release span — that is its purpose (one process-wide fence
    // static, serialized against every other fence-reaching test).
    let _gate = crate::resources::fence_test_gate();
    // §14.6/E14: a stock UI submit cannot land on a cycle-owned card. The gate is at
    // submit_inner entry, so the plan survives untouched and the post-cycle retry behaves
    // exactly like the first attempt. The cycle's own drain is exempt (resources pass window).
    let (base, task) = server(|path, _| {
        if path.starts_with("GET ") {
            (200, nodes().to_string())
        } else {
            (
                400,
                json!({"error":{"message":"must not be reached"},"node_errors":{}}).to_string(),
            )
        }
    })
    .await;
    let jobs = Jobs::default();
    let plan = jobs.prepare(base, intent()).await.unwrap();
    let id = plan["id"].as_str().unwrap().to_owned();
    assert!(crate::resources::fence_claim(), "the cycle owns the fence");
    let result = jobs.submit(id.clone(), true).await;
    crate::resources::fence_release();
    let error = result.expect_err("a stock submit waits behind the cycle fence");
    assert!(error.starts_with("CYCLE_FENCE:"), "{error}");
    assert!(error.contains("native submission"), "{error}");
    let session = jobs.lock().unwrap();
    assert!(
        session.job.is_none(),
        "the refused submit created no job row"
    );
    let kept = session
        .plan
        .as_ref()
        .expect("the plan is kept for the retry");
    assert_eq!(kept.id, id);
    assert!(!kept.consumed, "the refused submit never consumed the plan");
    drop(session);
    task.abort();
}

#[tokio::test]
async fn prepare_latent_upscale_requires_exact_catalog_id_without_changing_legacy_admission() {
    for mut intent in [
        crate::jobs_video::tests::ltx(),
        crate::jobs_video::tests::h3(),
    ] {
        let ltx = intent["family"] == "ltx-2";
        let filename = if ltx {
            "ltx-2.3-spatial-upscaler-x2-1.1.safetensors"
        } else {
            "minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors"
        };
        for separator in ["/", "\\"] {
            let exact = format!("nested{separator}{filename}");
            intent["latentUpscale"] = if ltx {
                json!({"model":exact,"scale":2})
            } else {
                json!({"model":exact,"scale":1.5,"steps":2,"denoise":0.2})
            };
            if ltx {
                intent["ltx"]["passes"] = json!(2);
                intent["ltx"]["spatialUpscaler"] = json!(r"legacy\old.safetensors");
            }
            let graph = compile(&intent).unwrap();
            let mut info = nodes();
            for node in graph.as_object().unwrap().values() {
                let class = node["class_type"].as_str().unwrap();
                if info.get(class).is_none() {
                    info[class] = json!({});
                }
            }
            info["DaSiWa_EnhancedVideoCombine"]["output"] = json!(["IMAGE", "STRING"]);
            info["DEAS_VideoPostprocessGate"] = json!({"input":{"required":{"baseline":["IMAGE,STRING"],"image":["IMAGE",{"lazy":true}]},"optional":{"audio":["AUDIO",{"lazy":true}]}},"output":["IMAGE","AUDIO"]});
            for (field, names) in crate::jobs_video::requirements(&intent) {
                let (node, input) = match field {
                    "diffusionModels" => ("UNETLoader", "unet_name"),
                    "ggufDiffusionModels" => ("UnetLoaderGGUF", "unet_name"),
                    "textEncoders" => ("CLIPLoader", "clip_name"),
                    "clipTypes" => ("CLIPLoader", "type"),
                    "vaes" => ("VAELoader", "vae_name"),
                    "images" => ("LoadImage", "image"),
                    "latentUpscaleModels" => ("LatentUpscaleModelLoader", "model_name"),
                    "h3LatentUpscaleModels" => ("DaSiWaH3TiledUpscale", "upscale_model"),
                    _ => unreachable!("{field}"),
                };
                let names: Vec<_> = names
                    .iter()
                    .map(|name| {
                        if *name == r"legacy\old.safetensors" {
                            "legacy/old.safetensors"
                        } else {
                            *name
                        }
                    })
                    .collect();
                info[node]["input"]["required"][input] = json!([names]);
            }
            info["KSampler"]["input"]["required"]["sampler_name"] = json!([[intent["sampler"]]]);
            info["KSampler"]["input"]["required"]["scheduler"] = json!([[intent["scheduler"]]]);
            // LTX compiles DualCLIPLoader (Gemma + text projection); the prerequisites list its combo.
            if graph["C"]["class_type"] == "DualCLIPLoader" {
                info["DualCLIPLoader"]["input"]["required"]["clip_name1"] = json!([[
                    graph["C"]["inputs"]["clip_name1"],
                    graph["C"]["inputs"]["clip_name2"]
                ]]);
                info["DualCLIPLoader"]["input"]["required"]["type"] =
                    json!([[graph["C"]["inputs"]["type"]]]);
            }
            let (base, task) = server(move |path, _| {
                assert_eq!(
                    path, "GET /comfy/object_info HTTP/1.1",
                    "prepare must never submit"
                );
                (200, info.to_string())
            })
            .await;
            let jobs = Jobs::default();
            let prepared = jobs.prepare(base.clone(), intent.clone()).await.unwrap();
            assert_eq!(prepared["intent"]["latentUpscale"]["model"], exact);
            let mut mismatched = intent.clone();
            mismatched["latentUpscale"]["model"] =
                json!(exact.replace(separator, if separator == "/" { "\\" } else { "/" }));
            let result = jobs.prepare(base, mismatched).await;
            assert!(
                result.is_err(),
                "accepted separator-different {exact}: {result:?}"
            );
            assert!(jobs.lock().unwrap().plan.is_none());
            assert!(jobs.lock().unwrap().job.is_none());
            task.abort();
        }
    }
}

#[test]
fn paired_output_roles_are_graph_owned_final_first_and_bounded() {
    let image =
        json!({"filename":"not-a-role.png","subfolder":"DEAS","type":"output","role":"spoofed"});
    let entry = json!({"outputs":{"7":{"images":[image]},"B7":{"images":[image]},"foreign":{"images":[image]}}});
    let plain = compile(&intent()).unwrap();
    assert_eq!(
        job_outputs(&entry, &plain).unwrap(),
        vec![json!({"filename":"not-a-role.png","subfolder":"DEAS","type":"output"})]
    );
    let mut i = intent();
    i["refine"] = json!({"width":512,"height":768,"denoise":0.3});
    let graph = compile(&i).unwrap();
    for listed in [
        json!([]),
        json!(["DaSiWa_MetadataImageSaver"]),
        json!(["DaSiWa_MetadataConfig"]),
    ] {
        let mut fallback = graph.clone();
        civitai_saver(&mut fallback, &listed, &i);
        assert_eq!(fallback["7"]["class_type"], "SaveImage");
        assert_eq!(fallback["B7"]["class_type"], "SaveImage");
        assert!(fallback.get("M").is_none());
    }
    let parsed = job_outputs(&entry, &graph).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0]["role"], "processed");
    assert_eq!(parsed[1]["role"], "original");
    for node in ["7", "B7"] {
        let mut bad = entry.clone();
        bad["outputs"][node]["images"][0]["filename"] = json!("../unsafe.png");
        assert!(job_outputs(&bad, &graph).is_err());
        bad["outputs"][node]["images"] = json!(false);
        assert!(job_outputs(&bad, &graph).is_err());
    }
    let oversized =
        json!({"outputs":{"7":{"images":vec![image.clone();33]},"B7":{"images":vec![image;32]}}});
    assert!(job_outputs(&oversized, &graph).is_err());
    i["outputPrefix"] = json!("x".repeat(172));
    assert!(compile(&i).unwrap_err().contains("prefix"));
    i["outputPrefix"] = json!("x".repeat(171));
    assert!(compile(&i).is_ok());
}

#[test]
fn paired_video_outputs_keep_processed_video_primary_and_validate_both_paths() {
    let graph = json!({
        "7":{"class_type":"DaSiWa_EnhancedVideoCombine","inputs":{}},
        "B7":{"class_type":"DaSiWa_EnhancedVideoCombine","inputs":{}}
    });
    let saver = |node: &str| {
        json!({
            "images":[{"filename":format!("{node}_first.png"),"subfolder":"video/run-1","type":"output","role":"spoofed"}],
            "gifs":[{"filename":format!("{node}.webm"),"subfolder":"video/run-1","type":"output","format":"video/webm","role":"spoofed"}]
        })
    };
    let entry = json!({"outputs":{"7":saver("7"),"B7":saver("B7"),"foreign":saver("foreign")}});
    let parsed = job_outputs(&entry, &graph).unwrap();
    assert_eq!(parsed.len(), 4);
    assert_eq!(parsed[0]["filename"], "7.webm");
    assert_eq!(parsed[0]["format"], "video/webm");
    assert_eq!(parsed[0]["role"], "processed");
    assert_eq!(
        parsed.iter().filter(|o| o["role"] == "processed").count(),
        2
    );
    assert_eq!(parsed.iter().filter(|o| o["role"] == "original").count(), 2);
    assert!(parsed
        .iter()
        .any(|o| o["filename"] == "B7.webm" && o["role"] == "original"));
    // An unpaired legacy combine must retain its existing frame-first indices.
    let legacy = job_outputs(&entry, &json!({"7":graph["7"]})).unwrap();
    assert_eq!(legacy, outputs(&entry).unwrap());
    assert_eq!(legacy[0]["filename"], "7_first.png");
    assert!(legacy.iter().all(|o| o.get("role").is_none()));
    for node in ["7", "B7"] {
        for field in ["images", "gifs"] {
            for (key, value) in [
                ("filename", json!("../unsafe.webm")),
                ("subfolder", json!(r"video\..\private")),
                ("type", json!("temp")),
            ] {
                let mut unsafe_entry = entry.clone();
                unsafe_entry["outputs"][node][field][0][key] = value;
                assert!(
                    job_outputs(&unsafe_entry, &graph).is_err(),
                    "{node}/{field}/{key}"
                );
            }
        }
    }
}

#[tokio::test]
async fn paired_history_preserves_terminal_partial_outputs_but_never_partial_success() {
    for (status, present, expected) in [
        ("success", "both", "succeeded"),
        ("success", "7", "failed"),
        ("success", "B7", "failed"),
        ("error", "B7", "failed"),
        ("interrupted", "B7", "cancelled"),
        ("error", "7", "failed"),
    ] {
        let mut tuple = Value::Null;
        let (base, task) = server(move |path, body| {
            if path == "GET /comfy/object_info HTTP/1.1" { return (200, image_postprocess_nodes().to_string()); }
            if path == "POST /comfy/prompt HTTP/1.1" {
                tuple = json!([0,PROMPT_ID,body["prompt"],{"client_id":body["client_id"]},["7","B7"]]);
                return (200,json!({"prompt_id":PROMPT_ID,"number":0,"node_errors":{}}).to_string());
            }
            assert_eq!(path, format!("GET /comfy/history/{PROMPT_ID} HTTP/1.1"));
            let mut out = json!({});
            for node in ["7", "B7"] {
                if present == "both" || present == node {
                    out[node] = json!({"images":[{"filename":format!("{node}.png"),"subfolder":"DEAS","type":"output","role":"spoofed"}]});
                }
            }
            let messages = match status {
                "error" => json!([["execution_error",{"prompt_id":PROMPT_ID,"node_id":"R5","exception_message":"refine failed"}]]),
                "interrupted" => json!([["execution_interrupted",{"prompt_id":PROMPT_ID}]]),
                _ => json!([]),
            };
            (200,json!({PROMPT_ID:{"prompt":tuple,"outputs":out,"status":{"completed":status=="success","status_str":if status=="success" {"success"} else {"error"},"messages":messages}}}).to_string())
        }).await;
        let jobs = Jobs::default();
        let mut i = intent();
        i["refine"] = json!({"width":512,"height":768,"denoise":0.3});
        let plan = jobs.prepare(base, i).await.unwrap();
        let queued = jobs
            .submit(plan["id"].as_str().unwrap().into(), true)
            .await
            .unwrap();
        let job = jobs
            .status(queued["id"].as_str().unwrap().into())
            .await
            .unwrap();
        assert_eq!(job["state"], expected, "{status}/{present}: {job}");
        assert_eq!(
            job["outputs"].as_array().unwrap().len(),
            if present == "both" { 2 } else { 1 }
        );
        assert_eq!(
            job["outputs"][0]["role"],
            if present == "B7" {
                "original"
            } else {
                "processed"
            }
        );
        task.abort();
    }
}

#[test]
fn graph_equality_tolerates_the_backends_float_drift_and_nothing_else() {
    // Measured live on the RefMod still: this plane sent `duration` as 5 frames / 24 fps
    // (0.20833333333333334) and the backend's echo carried the same quotient one unit in the last
    // place away. Demanding identical digits refused our own job: it parked at `unknown`, and one
    // `unknown` row blocks every later submit in the session.
    assert!(
        same(&json!(5.0 / 24.0), &json!(0.20833333333333337)),
        "one ULP of drift is the backend speaking our number in its own precision"
    );
    // The validator's cosmetic rewrite is the same fault class.
    assert!(same(&json!(1), &json!(1.0)));
    // What the check exists for: a value that actually moved is still refused, at any scale.
    assert!(!same(&json!(1), &json!(999)) && !same(&json!(8), &json!(30)));
    assert!(!same(&json!(0.1), &json!(0.2)));
    assert!(
        !same(&json!(1_000_000.0), &json!(1_000_001.0)),
        "a relative tolerance is not an absolute one"
    );
    // Integers stay exact in BOTH directions of the check. Seeds, steps and canvas edges are
    // integers on the wire, and a relative epsilon at seed magnitudes around 1e9 has a floor of a
    // whole unit — two seeds one step apart would have read as equal and let a foreign graph past
    // the defense-in-depth wall. The epsilon path opens only where drift is measured: floats.
    assert!(
        !same(&json!(1_000_000_000i64), &json!(1_000_000_001i64)),
        "integer-to-integer comparison is exact: a seed a step away is a different seed"
    );
    assert!(
        same(&json!(1_000_000_000i64), &json!(1_000_000_000.0)),
        "an integer echoed back as a float is still our number"
    );
}

#[test]
fn the_graph_diagnostic_names_the_first_place_the_echo_parts_company() {
    let ours = json!({
        "5": {"class_type": "KSampler", "inputs": {"seed": 1, "sigmas": ["Z", 0], "text": "a cat"}},
        "7": {"class_type": "SaveImage", "inputs": {"images": ["5", 0]}}
    });
    // The backend's validator rewrites FLOAT inputs; a rewrite is not a mismatch.
    let echoed = json!({
        "5": {"class_type": "KSampler", "inputs": {"seed": 1.0, "sigmas": ["Z", 0], "text": "a cat"}},
        "7": {"class_type": "SaveImage", "inputs": {"images": ["5", 0]}}
    });
    assert_eq!(
        graph_diff(&ours, &echoed, "graph"),
        None,
        "the FLOAT rewrite is tolerated"
    );
    // A value that moved: the path and both sides, so the next live cycle names the fix.
    let echoed = json!({
        "5": {"class_type": "KSampler", "inputs": {"seed": 999, "sigmas": ["Z", 0], "text": "a cat"}},
        "7": {"class_type": "SaveImage", "inputs": {"images": ["5", 0]}}
    });
    let diff = graph_diff(&ours, &echoed, "graph").unwrap();
    assert!(
        diff.contains("graph.5.inputs.seed") && diff.contains("999"),
        "the moved input is named: {diff}"
    );
    // A node or a key that exists on only one side is a different fault than a moved value, so
    // each is measured against an echo that agrees everywhere else.
    let mut clean = echoed.clone();
    clean["5"]["inputs"]["seed"] = json!(1.0);
    let mut extra = clean.clone();
    extra["9"] = json!({"class_type": "PreviewImage", "inputs": {}});
    let diff = graph_diff(&ours, &extra, "graph").unwrap();
    assert!(
        diff.contains("graph.9") && diff.contains("no such key"),
        "an echo-invented node: {diff}"
    );
    let mut dropped = clean.clone();
    dropped["7"]["inputs"]
        .as_object_mut()
        .unwrap()
        .remove("images");
    let diff = graph_diff(&ours, &dropped, "graph").unwrap();
    assert!(
        diff.contains("graph.7.inputs.images") && diff.contains("no such key"),
        "a key the echo lost: {diff}"
    );
    // Item counts, because a link list that grew is the shape of an inserted node.
    let mut longer = clean.clone();
    longer["5"]["inputs"]["sigmas"] = json!(["Z", 0, 1]);
    let diff = graph_diff(&ours, &longer, "graph").unwrap();
    assert!(
        diff.contains("graph.5.inputs.sigmas") && diff.contains("2 items") && diff.contains("3"),
        "item counts: {diff}"
    );
    // A long value keeps both ends: a timeline that changed in its middle still reads as changed.
    let long = "x".repeat(400);
    let diff = graph_diff(
        &json!({"timeline_data": long}),
        &json!({"timeline_data": format!("{long}y")}),
        "graph.D.inputs",
    )
    .unwrap();
    assert!(
        diff.contains(" chars…") && diff.matches('x').count() > 40,
        "both ends of a long string: {diff}"
    );
}

#[tokio::test]
async fn history_and_queue_refuse_foreign_identity_and_unsafe_outputs() {
    let _gate = crate::resources::fence_test_gate();
    for (case, expected) in [
        ("six_fields", "succeeded"),
        ("error", "failed"),
        ("error_newline", "failed"),
        ("loader_error", "failed"),
        ("foreign_id", "unknown"),
        ("foreign_client", "unknown"),
        ("foreign_graph", "unknown"),
        ("foreign_key", "unknown"),
        ("bad_tuple", "unknown"),
        ("bad_status", "unknown"),
        ("empty_outputs", "unknown"),
        ("other_node", "unknown"),
        ("filename_path", "unknown"),
        ("filename_url", "unknown"),
        ("subfolder_traversal", "unknown"),
        ("subfolder_absolute", "unknown"),
        ("backslash", "succeeded"),
        ("backslash_traversal", "unknown"),
        ("encoded_path", "unknown"),
        ("temp_output", "unknown"),
        ("too_many", "unknown"),
        ("absent", "unknown"),
        ("foreign_queue", "unknown"),
        ("queue_graph", "unknown"),
        ("queue_client", "unknown"),
        ("duplicate_queue", "unknown"),
        ("incomplete", "running"),
        ("history_html", "unknown"),
        ("history_redirect", "unknown"),
        ("queue_bad_json", "unknown"),
    ] {
        let mut tuple = Value::Null;
        let (base,task) = server(move |path,body| {
            if path == "GET /comfy/object_info HTTP/1.1" {return (200,nodes().to_string());}
            if path == "POST /comfy/prompt HTTP/1.1" {
                tuple = json!([0,PROMPT_ID,body["prompt"],{"client_id":body["client_id"],"create_time":1234},["7"]]);
                return (200,json!({"prompt_id":PROMPT_ID,"number":0,"node_errors":{}}).to_string());
            }
            if path == format!("GET /comfy/history/{PROMPT_ID} HTTP/1.1") {
                if case == "history_html" {return (200,"<html>error</html>".into());}
                if case == "history_redirect" {return (302,"{}".into());}
                if ["absent","foreign_queue","queue_graph","queue_client","duplicate_queue","queue_bad_json"].contains(&case) {return (200,"{}".into());}
                let mut entry = json!({"prompt":tuple,"outputs":{"7":{"images":[{"filename":"image.png","subfolder":"DEAS/run-1","type":"output"}]}},"status":{"completed":true,"status_str":"success","messages":[]}});
                match case {
                    "six_fields" => entry["prompt"].as_array_mut().unwrap().push(json!({"hidden":"not returned"})),
                    "error" => entry["status"] = json!({"completed":true,"status_str":"error","messages":[["execution_error",{"node_id":"5","node_type":"KSampler","exception_type":"RuntimeError","exception_message":"failure".repeat(1000)}]]}),
                    "error_newline" => entry["status"] = json!({"completed":true,"status_str":"error","messages":[["execution_error",{"node_id":"5","node_type":"KSampler","exception_type":"RuntimeError","exception_message":"Missing checkpoint\nSelect a compatible dependency.\n"}]]}),
                    "loader_error" => entry["status"] = json!({"completed":true,"status_str":"error","messages":[["execution_error",{"node_id":"1","node_type":"CheckpointLoaderSimple","exception_type":"SafetensorError","exception_message":"Error while deserializing header: incomplete metadata, file not fully covered"}]]}),
                    "foreign_id" => entry["prompt"][1] = json!("other"),
                    "foreign_client" => entry["prompt"][3]["client_id"] = json!("other"),
                    "foreign_graph" => entry["prompt"][2]["5"]["inputs"]["seed"] = json!(999),
                    "bad_tuple" => entry["prompt"] = json!([]),
                    "bad_status" => entry["status"]["completed"] = json!("true"),
                    "empty_outputs" => entry["outputs"]["7"]["images"] = json!([]),
                    "other_node" => entry["outputs"] = json!({"99":{"images":[{"filename":"image.png","subfolder":"","type":"output"}]}}),
                    "filename_path" => entry["outputs"]["7"]["images"][0]["filename"] = json!("../image.png"),
                    "filename_url" => entry["outputs"]["7"]["images"][0]["filename"] = json!("https://host/image.png"),
                    "subfolder_traversal" => entry["outputs"]["7"]["images"][0]["subfolder"] = json!("../private"),
                    "subfolder_absolute" => entry["outputs"]["7"]["images"][0]["subfolder"] = json!("/private"),
                    "backslash" => entry["outputs"]["7"]["images"][0]["subfolder"] = json!("dir\\private"),
                    "backslash_traversal" => entry["outputs"]["7"]["images"][0]["subfolder"] = json!(r"dir/..\private"),
                    "encoded_path" => entry["outputs"]["7"]["images"][0]["filename"] = json!("%2e%2e%2fimage.png"),
                    "temp_output" => entry["outputs"]["7"]["images"][0]["type"] = json!("temp"),
                    "too_many" => entry["outputs"]["7"]["images"] = json!(vec![json!({"filename":"image.png","subfolder":"","type":"output"});65]),
                    "incomplete" => entry["status"]["completed"] = json!(false),
                    _ => {},
                }
                return (200,if case == "foreign_key" {json!({"other":entry})} else {json!({PROMPT_ID:entry})}.to_string());
            }
            assert_eq!(path,"GET /comfy/queue HTTP/1.1");
            if case == "queue_bad_json" {return (200,"[".into());}
            let mut matching = tuple.clone();
            if case == "foreign_queue" {matching[1] = json!("other");}
            if case == "queue_graph" {matching[2] = json!({});}
            if case == "queue_client" {matching[3]["client_id"] = json!("other");}
            (200,match case {
                "absent" => json!({"queue_running":[],"queue_pending":[]}),
                "duplicate_queue" => json!({"queue_running":[matching],"queue_pending":[tuple]}),
                _ => json!({"queue_running":[matching],"queue_pending":[]}),
            }.to_string())
        }).await;
        let jobs = Jobs::default();
        let plan = jobs.prepare(base, intent()).await.unwrap();
        let queued = jobs
            .submit(plan["id"].as_str().unwrap().into(), true)
            .await
            .unwrap();
        let job = jobs
            .status(queued["id"].as_str().unwrap().into())
            .await
            .unwrap();
        assert_eq!(job["state"], expected, "case {case}: {job}");
        assert_eq!(job["generationReady"], false);
        if case == "foreign_graph" {
            let id = job["id"].as_str().unwrap();
            let entries = crate::logs::native_logs(0);
            let warned: Vec<_> = entries
                .iter()
                .filter(|entry| {
                    entry
                        .text
                        .contains(&format!("WARN: job correlation: job={id}"))
                })
                .collect();
            assert_eq!(
                warned.len(),
                1,
                "one line per poisoned job, not one per poll"
            );
            assert!(
                warned[0].text.contains("graph.5.inputs.seed") && warned[0].text.contains("999"),
                "the journal names the input that moved: {}",
                warned[0].text
            );
        }
        if expected != "succeeded" && !["error", "error_newline", "loader_error"].contains(&case) {
            assert_eq!(job["outputs"], json!([]));
        }
        if let Some(error) = job["error"].as_str() {
            assert!(error.chars().count() <= 800);
        }
        if case == "error_newline" {
            let text = job["error"].as_str().unwrap();
            assert_eq!(
                text,
                "node 5 (KSampler): RuntimeError: Missing checkpoint Select a compatible dependency."
            );
            assert!(!text.contains("\\n"));
        }
        if case == "loader_error" {
            assert_eq!(
                job["error"].as_str().unwrap(),
                "node 1 (CheckpointLoaderSimple): SafetensorError: Error while deserializing header: incomplete metadata, file not fully covered [sd/model.safetensors]"
            );
        }
        if case == "error" {
            assert!(job["error"].as_str().unwrap().contains("KSampler"));
        }
        assert!(jobs
            .submit(plan["id"].as_str().unwrap().into(), true)
            .await
            .is_err());
        task.abort();
    }
}

#[tokio::test]
async fn streamed_responses_and_total_request_duration_are_bounded() {
    for chunked in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = crate::validate_base_url(&format!("http://{}", listener.local_addr().unwrap()))
            .unwrap();
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            if chunked {
                socket.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").await.unwrap();
                let chunk = format!(
                    "{:x}\r\n{}\r\n0\r\n\r\n",
                    RESPONSE_LIMIT + 1,
                    " ".repeat(RESPONSE_LIMIT + 1)
                );
                let _ = socket.write_all(chunk.as_bytes()).await;
            } else {
                tokio::time::sleep(Duration::from_secs(11)).await;
            }
        });
        let start = std::time::Instant::now();
        let error = get(&client().unwrap(), &base, "history/test")
            .await
            .unwrap_err();
        if chunked {
            assert!(error.contains("size limit"));
        } else {
            assert!(start.elapsed() >= Duration::from_secs(9));
            assert!(start.elapsed() < Duration::from_secs(11));
        }
        task.abort();
    }
}

#[tokio::test]
async fn current_session_snapshot_survives_frontend_remount_without_network() {
    let jobs = Jobs::default();
    assert_eq!(jobs.current().unwrap(), Value::Null);
    let (base, task) = server(|path, _| {
        if path.starts_with("GET ") {
            (200, nodes().to_string())
        } else {
            (0, String::new())
        }
    })
    .await;
    let plan = jobs.prepare(base, intent()).await.unwrap();
    assert_eq!(jobs.current().unwrap(), Value::Null);
    let job = jobs
        .submit(plan["id"].as_str().unwrap().into(), true)
        .await
        .unwrap();
    task.abort();
    assert_eq!(job["state"], "unknown");
    assert_eq!(jobs.current().unwrap(), job);
    assert_eq!(jobs.current().unwrap(), job);
    assert_eq!(Jobs::default().current().unwrap(), Value::Null);
}

#[test]
fn native_graph_matches_fixed_typescript_compiler() {
    let graph = compile(&intent()).unwrap();
    assert_eq!(
        graph,
        json!({
            "1":{"class_type":"CheckpointLoaderSimple","inputs":{"ckpt_name":"sd/model.safetensors"}},
            "2":{"class_type":"CLIPTextEncode","inputs":{"text":"a cat","clip":["1",1]}},
            "3":{"class_type":"CLIPTextEncode","inputs":{"text":"","clip":["1",1]}},
            "4":{"class_type":"EmptyLatentImage","inputs":{"width":512,"height":768,"batch_size":1}},
            "5":{"class_type":"KSampler","inputs":{"model":["1",0],"positive":["2",0],"negative":["3",0],"latent_image":["4",0],"seed":123,"steps":20,"cfg":7,"sampler_name":"euler","scheduler":"normal","denoise":1}},
            "6":{"class_type":"VAEDecode","inputs":{"samples":["5",0],"vae":["1",2]}},
            "7":{"class_type":"SaveImage","inputs":{"images":["6",0],"filename_prefix":"DEAS_test"}}
        })
    );
}

#[test]
fn resize_graph_and_validation() {
    let mut image = intent();
    image["inputImage"] = json!("ref.png");
    image["denoise"] = json!(0.6);
    let old = compile(&image).unwrap();
    for crop in ["disabled", "center"] {
        let resize = json!({"width":512,"height":768,"crop":crop});
        image["inputResize"] = resize.clone();
        let graph = compile(&image).unwrap();
        assert_eq!(
            graph["S"],
            json!({"class_type":"ImageScale","inputs":{"image":["8",0],"upscale_method":"lanczos","width":512,"height":768,"crop":crop}})
        );
        assert_eq!(graph["9"]["inputs"]["pixels"], json!(["S", 0]));
        assert!(graph.get("P").is_none());
        let mut split = image.clone();
        split["diffusion"] = json!({"textEncoder":"clip","clipType":"sdxl","vae":"vae"});
        split["loras"] = json!([{"name":"lora.safetensors","strength":1}]);
        let split = compile(&split).unwrap();
        assert_eq!(split["9"]["inputs"]["vae"], json!(["V", 0]));
        assert_eq!(split["5"]["inputs"]["model"], json!(["L1", 0]));
        let pad = json!({"left":8,"right":16,"top":24,"bottom":32});
        image["inputResize"]["pad"] = pad.clone();
        image["width"] = json!(536);
        image["height"] = json!(824);
        let graph = compile(&image).unwrap();
        assert_eq!(
            graph["P"],
            json!({"class_type":"ImagePadForOutpaint","inputs":{"image":["S",0],"left":8,"right":16,"top":24,"bottom":32,"feathering":0}})
        );
        assert_eq!(graph["9"]["inputs"]["pixels"], json!(["P", 0]));
        assert_eq!(graph["5"], old["5"]);
        image["width"] = json!(512);
        image["height"] = json!(768);
        let mut bad = vec![
            json!(null),
            json!([]),
            json!("resize"),
            json!({}),
            json!({"width":512,"height":768}),
            json!({"width":512,"height":768,"crop":crop,"extra":1}),
        ];
        for field in ["width", "height"] {
            for value in [
                json!(0),
                json!(-8),
                json!(7),
                json!(511),
                json!(512.5),
                json!(8200),
                json!("512"),
            ] {
                let mut r = resize.clone();
                r[field] = value;
                bad.push(r);
            }
        }
        for value in [json!("fit"), json!(null), json!(1)] {
            let mut r = resize.clone();
            r["crop"] = value;
            bad.push(r);
        }
        for value in [
            json!(null),
            json!([]),
            json!({}),
            json!({"left":0,"right":0,"top":0}),
            json!({"left":0,"right":0,"top":0,"bottom":0,"extra":0}),
            json!({"left":8,"right":0,"top":0,"bottom":0}),
        ] {
            let mut r = resize.clone();
            r["pad"] = value;
            bad.push(r);
        }
        for value in [json!(-8), json!(1), json!(8.5), json!(8200), json!("8")] {
            let mut r = resize.clone();
            r["pad"] = pad.clone();
            r["pad"]["left"] = value;
            bad.push(r);
        }
        for r in bad {
            image["inputResize"] = r;
            assert!(compile(&image).is_err(), "accepted {image}");
        }
        let mut text = intent();
        text["inputResize"] = resize;
        assert!(compile(&text).is_err());
    }
    image.as_object_mut().unwrap().remove("inputResize");
    assert_eq!(compile(&image).unwrap(), old);
    for (width, height, valid) in [
        (3840, 2160, true),
        (4096, 4096, true),
        (8192, 2048, true),
        (2048, 8192, true),
        (8192, 2056, false),
    ] {
        let mut v = intent();
        v["width"] = json!(width);
        v["height"] = json!(height);
        assert_eq!(compile(&v).is_ok(), valid);
    }
}

#[tokio::test]
async fn prepare_requires_only_used_resize_nodes() {
    for absent in [None, Some("ImageScale"), Some("ImagePadForOutpaint")] {
        let mut info = nodes();
        info["ImageScale"] = json!({});
        info["ImagePadForOutpaint"] = json!({});
        if let Some(name) = absent {
            info.as_object_mut().unwrap().remove(name);
        }
        let (base, task) = server(move |_, _| (200, info.to_string())).await;
        let jobs = Jobs::default();
        let mut v = intent();
        v["inputImage"] = json!("ref.png");
        v["denoise"] = json!(0.6);
        assert!(jobs.prepare(base.clone(), v.clone()).await.is_ok());
        v["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
        assert_eq!(
            jobs.prepare(base.clone(), v.clone()).await.is_ok(),
            absent != Some("ImageScale")
        );
        v["inputResize"]["pad"] = json!({"left":0,"right":0,"top":0,"bottom":0});
        assert_eq!(jobs.prepare(base, v).await.is_ok(), absent.is_none());
        task.abort();
    }
}

#[test]
fn mage_flow_compiles_the_combined_encode_node() {
    let mut value = intent();
    value["checkpoint"] = json!("mage_flow_int8_convrot.safetensors");
    value["steps"] = json!(30);
    value["cfg"] = json!(5);
    value["sampler"] = json!("euler");
    value["scheduler"] = json!("simple");
    value["diffusion"] = json!({"textEncoder":"qwen3vl_4b_bf16.safetensors","clipType":"mage","vae":"mage_flow_vae_bf16.safetensors","family":"mage"});
    let g = compile(&value).unwrap();
    assert_eq!(g["2"]["class_type"], json!("TextEncodeMageFlowEdit"));
    assert_eq!(g["2"]["inputs"]["negative_prompt"], json!(""));
    assert_eq!(g["2"]["inputs"]["batch_size"], json!(1));
    assert!(g.get("3").is_none());
    assert!(g.get("4").is_none());
    assert_eq!(g["5"]["inputs"]["negative"], json!(["2", 1]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["2", 2]));
}

#[test]
fn minimax_h3_image_compiles_the_conditioning_node_with_its_latent_output() {
    let mut value = intent();
    value["checkpoint"] = json!("minimax_h3_image_pruned_bf16.safetensors");
    value["width"] = json!(2048);
    value["height"] = json!(2048);
    value["steps"] = json!(6);
    value["cfg"] = json!(1);
    value["sampler"] = json!("euler");
    value["scheduler"] = json!("simple");
    value["family"] = json!("minimax-h3-image");
    value["diffusion"] = json!({"textEncoder":"qwen3vl_32b_minimax_h3_int8_convrot.safetensors","clipType":"minimax","vae":"minimax_h3_image_vae_fp16.safetensors","family":"minimax-h3-image"});
    let g = compile(&value).unwrap();
    // The official Comfy-Org H3-Image template: one conditioning node carries prompt + canvas and
    // emits the image latent (output 1); the negative stays the family zero-out (node 3), node 4 is gone.
    assert_eq!(g["2"]["class_type"], json!("MiniMaxH3ImageConditioning"));
    assert_eq!(g["2"]["inputs"]["clip"], json!(["C", 0]));
    assert_eq!(g["2"]["inputs"]["vae"], json!(["V", 0]));
    assert_eq!(g["2"]["inputs"]["prompt"], json!("a cat"));
    assert_eq!(g["2"]["inputs"]["width"], json!(2048));
    assert_eq!(g["2"]["inputs"]["height"], json!(2048));
    assert!(g["2"]["inputs"].get("text").is_none());
    assert!(g.get("4").is_none());
    assert_eq!(g["3"]["class_type"], json!("ConditioningZeroOut"));
    assert_eq!(g["3"]["inputs"]["conditioning"], json!(["2", 0]));
    assert_eq!(g["5"]["inputs"]["positive"], json!(["2", 0]));
    assert_eq!(g["5"]["inputs"]["negative"], json!(["3", 0]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["2", 1]));
    assert_eq!(g["1"]["class_type"], json!("UNETLoader"));
    assert_eq!(g["C"]["class_type"], json!("CLIPLoader"));
    assert_eq!(g["C"]["inputs"]["type"], json!("minimax"));
    assert_eq!(
        g["V"]["inputs"]["vae_name"],
        json!("minimax_h3_image_vae_fp16.safetensors")
    );
}

#[test]
fn minimax_h3_image_edit_wires_reference_pictures_into_the_autogrow_inputs() {
    let mut value = intent();
    value["checkpoint"] = json!("minimax_h3_image_pruned_bf16.safetensors");
    value["width"] = json!(2048);
    value["height"] = json!(2048);
    value["steps"] = json!(6);
    value["cfg"] = json!(1);
    value["sampler"] = json!("euler");
    value["scheduler"] = json!("simple");
    value["family"] = json!("minimax-h3-image");
    value["diffusion"] = json!({"textEncoder":"qwen3vl_32b_minimax_h3_int8_convrot.safetensors","clipType":"minimax","vae":"minimax_h3_image_vae_fp16.safetensors","family":"minimax-h3-image"});
    // MD-10 edit slice A: image_1 is the picture to edit, the rest are <Picture n> references
    // (the node's own labelling); the canvas, the zeroed negative and the latent leg stay put.
    value["nativeImageReference"] =
        json!({"method":"minimax-h3","images":["edit.png","ref_one.png","ref_two.png"]});
    let g = compile(&value).unwrap();
    assert_eq!(g["2"]["class_type"], json!("MiniMaxH3ImageConditioning"));
    assert_eq!(g["2"]["inputs"]["image_1"], json!(["RI0", 0]));
    assert_eq!(g["2"]["inputs"]["image_2"], json!(["RI1", 0]));
    assert_eq!(g["2"]["inputs"]["image_3"], json!(["RI2", 0]));
    assert_eq!(g["RI0"]["class_type"], json!("LoadImage"));
    assert_eq!(g["RI0"]["inputs"]["image"], json!("edit.png"));
    assert_eq!(g["RI2"]["inputs"]["image"], json!("ref_two.png"));
    assert_eq!(g["2"]["inputs"]["width"], json!(2048));
    assert_eq!(g["2"]["inputs"]["height"], json!(2048));
    assert_eq!(g["2"]["inputs"]["vae"], json!(["V", 0]));
    assert_eq!(g["3"]["class_type"], json!("ConditioningZeroOut"));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["2", 1]));
}

#[test]
fn flux2_compiles_the_family_scheduler_instead_of_ksampler() {
    let mut value = intent();
    value["checkpoint"] = json!("flux-2-klein-base-4b-fp8.safetensors");
    value["cfg"] = json!(5);
    value["diffusion"] = json!({"textEncoder":"qwen_3_4b.safetensors","clipType":"flux2","vae":"flux2-vae.safetensors","family":"flux2"});
    let g = compile(&value).unwrap();
    assert_eq!(g["4"]["class_type"], json!("EmptyFlux2LatentImage"));
    assert_eq!(
        g["Z"],
        json!({"class_type":"Flux2Scheduler","inputs":{"steps":20,"width":512,"height":768}})
    );
    assert_eq!(g["5"]["class_type"], json!("SamplerCustomAdvanced"));
    assert_eq!(g["5"]["inputs"]["sigmas"], json!(["Z", 0]));
    assert_eq!(g["G"]["inputs"]["cfg"], json!(5));
}

#[test]
fn lumina2_compiles_the_checkpoint_recipe_points_by_family_id() {
    let mut value = intent();
    value["steps"] = json!(30);
    value["cfg"] = json!(4);
    value["sampler"] = json!("res_multistep");
    value["scheduler"] = json!("simple");
    value["family"] = json!("lumina2");
    let g = compile(&value).unwrap();
    assert_eq!(g["1"]["class_type"], json!("CheckpointLoaderSimple"));
    assert_eq!(g["4"]["class_type"], json!("EmptySD3LatentImage"));
    assert_eq!(
        g["M"],
        json!({"class_type":"ModelSamplingAuraFlow","inputs":{"model":["1",0],"shift":4.0}})
    );
    assert_eq!(g["5"]["inputs"]["model"], json!(["M", 0]));
    assert_eq!(g["3"]["class_type"], json!("CLIPTextEncode"));
}

#[test]
fn sd3_and_chroma_compile_the_family_recipe_points() {
    let mut value = intent();
    value["checkpoint"] = json!("sd3.safetensors");
    value["diffusion"] = json!({"textEncoder":"clip_l.safetensors","textEncoder2":"t5xxl_fp16.safetensors","clipType":"sd3","vae":"ae.safetensors","family":"sd3"});
    value["steps"] = json!(28);
    value["cfg"] = json!(4.5);
    value["sampler"] = json!("dpmpp_2m");
    value["scheduler"] = json!("karras");
    let g = compile(&value).unwrap();
    assert_eq!(g["4"]["class_type"], json!("EmptySD3LatentImage"));
    assert_eq!(
        g["M"],
        json!({"class_type":"ModelSamplingSD3","inputs":{"model":["1",0],"shift":3.0}})
    );
    assert_eq!(g["3"]["class_type"], json!("CLIPTextEncode"));
    // Chroma Radiance shares the chroma CLIP type but uses the pixel latent; the family id picks it.
    value["checkpoint"] = json!("chroma-radiance.safetensors");
    value["diffusion"] = json!({"textEncoder":"t5xxl_fp16.safetensors","clipType":"chroma","vae":"ae.safetensors","family":"chroma-radiance"});
    let radiance = compile(&value).unwrap();
    assert_eq!(
        radiance["4"]["class_type"],
        json!("EmptyChromaRadianceLatentImage")
    );
    assert!(radiance.get("M").is_none());
    value["diffusion"] =
        json!({"textEncoder":"t5xxl_fp16.safetensors","clipType":"chroma","vae":"ae.safetensors"});
    let shared = compile(&value).unwrap();
    assert_eq!(shared["4"]["class_type"], json!("EmptySD3LatentImage"));
}

#[test]
fn flux_compiles_the_dual_clip_loader_and_family_points() {
    let mut value = intent();
    value["checkpoint"] = json!("flux1-dev.safetensors");
    value["diffusion"] = json!({"textEncoder":"clip_l.safetensors","textEncoder2":"t5xxl_fp16.safetensors","clipType":"flux","vae":"ae.safetensors"});
    value["steps"] = json!(20);
    value["cfg"] = json!(1);
    value["sampler"] = json!("euler");
    value["scheduler"] = json!("simple");
    let g = compile(&value).unwrap();
    assert_eq!(
        g["C"],
        json!({"class_type":"DualCLIPLoader","inputs":{"clip_name1":"clip_l.safetensors","clip_name2":"t5xxl_fp16.safetensors","type":"flux"}})
    );
    assert_eq!(g["2"]["inputs"]["clip"], json!(["C", 0]));
    assert_eq!(g["4"]["class_type"], json!("EmptySD3LatentImage"));
    assert_eq!(
        g["3"],
        json!({"class_type":"ConditioningZeroOut","inputs":{"conditioning":["2",0]}})
    );
    // The second encoder must differ from the first and stay a safe model name.
    value["diffusion"] = json!({"textEncoder":"clip_l.safetensors","textEncoder2":"clip_l.safetensors","clipType":"flux","vae":"ae.safetensors"});
    assert!(compile(&value).is_err());
}

#[test]
fn z_image_compiles_the_family_recipe_points() {
    let mut value = intent();
    value["checkpoint"] = json!("z_image_turbo_bf16.safetensors");
    value["diffusion"] =
        json!({"textEncoder":"qwen_3_4b.safetensors","clipType":"lumina2","vae":"ae.safetensors"});
    value["steps"] = json!(8);
    value["cfg"] = json!(1);
    value["sampler"] = json!("res_multistep");
    value["scheduler"] = json!("simple");
    let g = compile(&value).unwrap();
    assert_eq!(g["4"]["class_type"], json!("EmptySD3LatentImage"));
    assert_eq!(
        g["3"],
        json!({"class_type":"ConditioningZeroOut","inputs":{"conditioning":["2",0]}})
    );
    assert_eq!(
        g["M"],
        json!({"class_type":"ModelSamplingAuraFlow","inputs":{"model":["1",0],"shift":3.0}})
    );
    assert_eq!(g["5"]["inputs"]["model"], json!(["M", 0]));
    assert_eq!(g["5"]["inputs"]["negative"], json!(["3", 0]));
    // Unknown clip types keep the plain graph: generic latent, encoded negative, no patch.
    value["diffusion"] = json!({"textEncoder":"qwen_3_4b.safetensors","clipType":"unknown_type","vae":"ae.safetensors"});
    let plain = compile(&value).unwrap();
    assert_eq!(plain["4"]["class_type"], json!("EmptyLatentImage"));
    assert_eq!(plain["3"]["class_type"], json!("CLIPTextEncode"));
    assert!(plain.get("M").is_none());
}

#[test]
fn moss_compiles_flux2_t2i_and_plain_vae_i2i() {
    let mut value = intent();
    value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"moss_image","vae":"flux2.safetensors"});
    let g = compile(&value).unwrap();
    assert_eq!(
        g["4"],
        json!({"class_type":"EmptyFlux2LatentImage","inputs":{"width":512,"height":768,"batch_size":1}})
    );
    assert_eq!(
        g["C"]["inputs"],
        json!({"clip_name":"encoder.safetensors","type":"moss_image"})
    );
    assert_eq!(g["2"]["inputs"]["clip"], json!(["C", 0]));
    assert_eq!(g["6"]["inputs"]["vae"], json!(["V", 0]));
    value["inputImage"] = json!("ref.png");
    value["denoise"] = json!(0.37);
    let g = compile(&value).unwrap();
    assert!(g.get("4").is_none());
    assert_eq!(
        g["9"],
        json!({"class_type":"VAEEncode","inputs":{"pixels":["8",0],"vae":["V",0]}})
    );
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["9", 0]));
    assert_eq!(g["5"]["inputs"]["denoise"], 0.37);
    // Masked inpaint rides the same model-generic graph: the mask goes on the encoded latent and the
    // decoded pixels are composited onto the untouched source.
    value["inputMask"] = json!("deas-masks/4907ef27-6ffc-4fe9-a5af-56bbac500c11.png");
    let g = compile(&value).unwrap();
    assert_eq!(g["X"]["class_type"], "SetLatentNoiseMask");
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["X", 0]));
    assert_eq!(g["Y"]["class_type"], "ImageCompositeMasked");
}

#[test]
fn moss_rejects_unaligned_dimensions_and_unproved_combinations() {
    let mut value = intent();
    value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"moss_image","vae":"flux2.safetensors"});
    for field in ["width", "height"] {
        let mut bad = value.clone();
        bad[field] = json!(520);
        assert!(compile(&bad).unwrap_err().contains("multiples of 16"));
    }
    value["inputImage"] = json!("ref.png");
    value["denoise"] = json!(0.37);
    for (key, extra) in [
        (
            "inputLayers",
            json!([{"image":"ref.png","x":0,"y":0,"width":512,"height":768}]),
        ),
        ("sigmas", json!([1, 0])),
        ("options", json!({"vaeTile":512})),
        (
            "inputResize",
            json!({"width":512,"height":768,"crop":"disabled","pad":{"left":0,"right":0,"top":0,"bottom":0}}),
        ),
    ] {
        let mut bad = value.clone();
        bad[key] = extra;
        let error = compile(&bad).unwrap_err();
        assert!(
            error.contains("MOSS-Image supports plain"),
            "{key}: {error}"
        );
    }
    value["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
    assert!(compile(&value).is_ok());
}

#[test]
fn moss_refine_passes_compile_the_shared_post_chain_on_the_flux2_grid() {
    let mut value = intent();
    value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"moss_image","vae":"flux2.safetensors"});
    // A same-size refine bag without an upscale model only resamples when the size changes.
    value["refine"] = json!({"width":512,"height":768,"denoise":0.5});
    let graph = compile(&value).expect("MOSS t2i with refine compiles");
    assert_eq!(graph["B7"]["class_type"], graph["7"]["class_type"]);
    assert!(graph["B7"]["inputs"]["filename_prefix"]
        .as_str()
        .is_some_and(|p| p.ends_with("_original")));
    assert_eq!(graph["RE"]["class_type"], "VAEEncode");
    assert_eq!(graph["R5"]["class_type"], "KSampler");
    assert_eq!(graph["R5"]["inputs"]["denoise"], json!(0.5));
    assert_eq!(graph["R6"]["class_type"], "VAEDecode");
    assert_eq!(graph["PG"]["class_type"], "DEAS_ImagePostprocessGate");
    assert_eq!(graph["PG"]["inputs"]["baseline"], json!(["B7", 0]));
    assert_eq!(graph["7"]["inputs"]["images"], json!(["PG", 0]));
    assert!(graph.get("RS").is_none());
    // A listed upscale model brings the learned chain plus the resize leg.
    let mut upscaled = value.clone();
    upscaled["refine"] =
        json!({"width":1024,"height":1024,"denoise":0.5,"upscaleModel":"upscale/2x.safetensors"});
    let learned = compile(&upscaled).expect("MOSS refine with an upscale model compiles");
    assert_eq!(learned["RL"]["class_type"], "UpscaleModelLoader");
    assert_eq!(learned["RU"]["class_type"], "ImageUpscaleWithModel");
    assert_eq!(learned["RS"]["class_type"], "ImageScale");
    assert_eq!(learned["RS"]["inputs"]["image"], json!(["RU", 0]));
    // The refine target re-encodes through the Flux2 VAE: the /16 grid bounds it natively.
    let mut offgrid = value.clone();
    offgrid["refine"] = json!({"width":1032,"height":1024,"denoise":0.5});
    assert!(compile(&offgrid)
        .unwrap_err()
        .contains("refine dimensions must be multiples of 16"));
    // The per-image upscale-pass shape: i2i with an input resize and the top-level model.
    value
        .as_object_mut()
        .expect("object intent")
        .remove("refine");
    value["inputImage"] = json!("ref.png");
    value["denoise"] = json!(0.0);
    value["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
    value["upscaleModel"] = json!("upscale/2x.safetensors");
    let alone = compile(&value).expect("MOSS i2i upscale-only shape compiles");
    assert_eq!(alone["UL"]["class_type"], "UpscaleModelLoader");
    assert_eq!(alone["UM"]["class_type"], "ImageUpscaleWithModel");
    assert_eq!(alone["S"]["class_type"], "ImageScale");
}

#[test]
fn moss_loras_chain_through_the_generic_lora_loader() {
    // Core ComfyUI maps every MOSS LoRA spelling (split q/k/v onto the fused qkv, kohya, PEFT)
    // from the loaded model's own keys, so MOSS takes the same LoRA chain as every family.
    let mut value = intent();
    value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"moss_image","vae":"flux2.safetensors"});
    value["loras"] = json!([{"name":"MOSS/style.safetensors","strength":0.8},{"name":"b.safetensors","strength":-0.5}]);
    let g = compile(&value).unwrap();
    assert_eq!(g["L1"]["inputs"]["lora_name"], "MOSS/style.safetensors");
    assert_eq!(g["L2"]["inputs"]["model"], json!(["L1", 0]));
    assert_eq!(g["L2"]["inputs"]["strength_model"], json!(-0.5));
    assert_eq!(g["5"]["inputs"]["model"], json!(["L2", 0]));
    value["inputImage"] = json!("ref.png");
    value["denoise"] = json!(0.5);
    value["inputMask"] = json!("deas-masks/4907ef27-6ffc-4fe9-a5af-56bbac500c11.png");
    let g = compile(&value).unwrap();
    assert_eq!(g["5"]["inputs"]["model"], json!(["L2", 0]));
    assert_eq!(g["X"]["class_type"], "SetLatentNoiseMask");
}

#[test]
fn moss_skip_layers_chains_simple_slg_before_the_sampler() {
    let mut value = intent();
    value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"moss_image","vae":"flux2.safetensors"});
    value["skipLayers"] = json!("22, 24, 26");
    let g = compile(&value).unwrap();
    assert_eq!(
        g["SLG"],
        json!({"class_type":"SkipLayerGuidanceDiTSimple","inputs":{"model":["1",0],"double_layers":"","single_layers":"22, 24, 26","start_percent":0.0,"end_percent":1.0}})
    );
    assert_eq!(g["5"]["inputs"]["model"], json!(["SLG", 0]));
    value["skipLayers"] = json!("");
    assert!(compile(&value).unwrap().get("SLG").is_none());
    value["skipLayers"] = json!("0, 41");
    assert!(compile(&value).is_ok());
    for bad in [
        json!(22),
        json!("22,,24"),
        json!("a22"),
        json!("1234"),
        json!("22 24"),
        json!("42"),
        json!("999"),
        json!("22, 42"),
    ] {
        let mut wrong = value.clone();
        wrong["skipLayers"] = bad.clone();
        assert!(
            compile(&wrong).unwrap_err().contains("Invalid skipLayers"),
            "{bad}"
        );
    }
    let mut plain = intent();
    plain["skipLayers"] = json!("22");
    assert!(compile(&plain)
        .unwrap_err()
        .contains("only supported on MOSS-Image"));
}

#[test]
fn moss_skip_layers_keep_their_own_id_beside_the_resize_and_refine_chains() {
    // The SLG node and the i2i resize ImageScale used to share the graph key "S": the
    // resize entry overwrote the SLG node and the sampler's model link landed on an
    // IMAGE node — the owner's first MOSS refine run hit exactly that
    // `model, received_type(IMAGE) mismatch` from the backend.
    let mut value = intent();
    value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"moss_image","vae":"flux2.safetensors"});
    value["skipLayers"] = json!("22");
    value["inputImage"] = json!("ref.png");
    value["denoise"] = json!(0.37);
    value["inputResize"] = json!({"width":512,"height":768,"crop":"disabled"});
    let g = compile(&value).expect("MOSS i2i with resize and SLG compiles");
    assert_eq!(g["SLG"]["class_type"], "SkipLayerGuidanceDiTSimple");
    assert_eq!(g["S"]["class_type"], "ImageScale");
    assert_eq!(g["5"]["inputs"]["model"], json!(["SLG", 0]));
    assert_eq!(g["9"]["inputs"]["pixels"], json!(["S", 0]));
    // The refine bag keeps its own lane too: the second pass samples through the same SLG model.
    value["refine"] = json!({"width":512,"height":768,"denoise":0.25});
    let paired = compile(&value).expect("MOSS i2i refine with resize and SLG compiles");
    assert_eq!(paired["R5"]["inputs"]["model"], json!(["SLG", 0]));
    assert_eq!(paired["R5"]["inputs"]["latent_image"], json!(["RE", 0]));
    assert_eq!(paired["S"]["class_type"], "ImageScale");
}

#[tokio::test]
async fn moss_prepare_requires_exact_emitted_nodes_and_components_only() {
    for (image, metadata) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut value = intent();
        value["diffusion"] = json!({"textEncoder":"encoder.safetensors","clipType":"moss_image","vae":"flux2.safetensors"});
        if image {
            value["inputImage"] = json!("ref.png");
            value["denoise"] = json!(0.37);
        }
        let mut graph = compile(&value).unwrap();
        let mut info = json!({
            "UNETLoader":{"input":{"required":{"unet_name":[[value["checkpoint"]]]}}},
            "CLIPLoader":{"input":{"required":{"clip_name":[["encoder.safetensors"]],"type":[["moss_image"]]}}},
            "VAELoader":{"input":{"required":{"vae_name":[["flux2.safetensors"]]}}},
            "KSampler":{"input":{"required":{"sampler_name":[["euler"]],"scheduler":[["normal"]]}}}
        });
        if image {
            info["LoadImage"] = json!({"input":{"required":{"image":[["ref.png"]]}}});
        }
        for node in graph.as_object().unwrap().values() {
            let name = node["class_type"].as_str().unwrap();
            if info.get(name).is_none() {
                info[name] = json!({});
            }
        }
        if metadata {
            info.as_object_mut().unwrap().remove("SaveImage");
            info["DaSiWa_MetadataImageSaver"] = json!({});
            info["DaSiWa_MetadataConfig"] = json!({});
            civitai_saver(
                &mut graph,
                &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
                &value,
            );
        }
        let complete = info.clone();
        let (base, task) = server(move |_, _| (200, complete.to_string())).await;
        let prepared = Jobs::default().prepare(base, value.clone()).await;
        task.abort();
        assert_eq!(prepared.unwrap()["graph"], graph);
        for missing in graph
            .as_object()
            .unwrap()
            .values()
            .filter_map(|n| n["class_type"].as_str())
        {
            let mut incomplete = info.clone();
            incomplete.as_object_mut().unwrap().remove(missing);
            let (base, task) = server(move |_, _| (200, incomplete.to_string())).await;
            let result = Jobs::default().prepare(base, value.clone()).await;
            task.abort();
            assert!(result.is_err(), "accepted absent {missing}, image={image}");
        }
        for (node, field) in [
            ("UNETLoader", "unet_name"),
            ("CLIPLoader", "clip_name"),
            ("CLIPLoader", "type"),
            ("VAELoader", "vae_name"),
        ] {
            let mut incomplete = info.clone();
            incomplete[node]["input"]["required"][field] = json!([[]]);
            let (base, task) = server(move |_, _| (200, incomplete.to_string())).await;
            let result = Jobs::default().prepare(base, value.clone()).await;
            task.abort();
            assert!(result.is_err(), "accepted absent {node}.{field}");
        }
    }
}

#[test]
fn diffusion_intent_splits_model_text_encoder_and_vae() {
    let mut value = intent();
    value["diffusion"] = json!({"textEncoder":"qwen3vl_4b.safetensors","clipType":"krea2","vae":"q/vae.safetensors"});
    value["loras"] = json!([{"name":"k.safetensors","strength":0.5}]);
    let g = compile(&value).unwrap();
    assert_eq!(g["1"]["class_type"], "UNETLoader");
    assert_eq!(g["1"]["inputs"]["unet_name"], value["checkpoint"]);
    assert_eq!(
        g["C"]["inputs"],
        json!({"clip_name":"qwen3vl_4b.safetensors","type":"krea2"})
    );
    assert_eq!(g["L1"]["inputs"]["clip"], json!(["C", 0]));
    assert_eq!(g["2"]["inputs"]["clip"], json!(["L1", 1]));
    assert_eq!(g["6"]["inputs"]["vae"], json!(["V", 0]));
    for bad in [
        json!({"textEncoder":"a.safetensors","clipType":"krea2"}),
        json!({"textEncoder":"../a","clipType":"krea2","vae":"v"}),
        json!({"textEncoder":"a","clipType":"kr ea","vae":"v"}),
    ] {
        value["diffusion"] = bad;
        assert!(compile(&value).is_err(), "accepted {value}");
    }
}

/// Qwen Image 2.1 Turbo: the checkpoint's saved 8-step schedule (official ComfyUI template) replaces KSampler.
#[test]
fn fixed_sigmas_compile_to_manual_sigmas_and_custom_sampler() {
    let mut value = intent();
    value["steps"] = json!(8);
    value["sigmas"] =
        json!([1.0, 0.978453, 0.95418, 0.926626, 0.89508, 0.845148, 0.704534, 0.414568, 0]);
    let g = compile(&value).unwrap();
    assert_eq!(
        g["Z"]["inputs"]["sigmas"],
        "1, 0.978453, 0.95418, 0.926626, 0.89508, 0.845148, 0.704534, 0.414568, 0"
    );
    assert_eq!(g["5"]["class_type"], "SamplerCustomAdvanced");
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["4", 0]));
    assert_eq!(g["G"]["inputs"]["model"], json!(["1", 0]));
    assert_eq!(g["G"]["inputs"]["cfg"], value["cfg"]);
    assert_eq!(g["Q"]["inputs"]["sampler_name"], value["sampler"]);
    assert_eq!(g["N"]["inputs"]["noise_seed"], value["seed"]);
    assert_eq!(g["6"]["inputs"]["samples"], json!(["5", 0]));
    assert!(g.get("KSampler").is_none());
    // Image-to-image: the tail of the schedule carries the strength; SamplerCustomAdvanced has no denoise.
    value["inputImage"] = json!("in.png");
    value["denoise"] = json!(0.5);
    value["steps"] = json!(4);
    value["sigmas"] = json!([0.89508, 0.845148, 0.704534, 0.414568, 0]);
    let g = compile(&value).unwrap();
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["9", 0]));
    assert!(g["5"]["inputs"].get("denoise").is_none());
    for bad in [
        json!([1.0, 0.5]),                // steps mismatch
        json!([1.0, 0.5, 0.5, 0.2, 0]),   // not descending
        json!([1.0, 0.8, 0.6, 0.4, 0.2]), // no zero tail
        json!([1.0, 0.8, 0.6, "0.4", 0]),
        json!("1, 0"),
    ] {
        value["sigmas"] = bad;
        assert!(compile(&value).is_err(), "accepted {value}");
    }
}

#[test]
fn graph_correlation_accepts_comfy_float_rewrites_only() {
    let sent =
        json!({"5":{"inputs":{"cfg":1,"denoise":1,"seed":18446744073709551615u64,"steps":8}}});
    let stored =
        json!({"5":{"inputs":{"cfg":1.0,"denoise":1.0,"seed":18446744073709551615u64,"steps":8}}});
    assert!(same(&stored, &sent));
    assert!(!same(
        &json!({"5":{"inputs":{"cfg":1.5}}}),
        &json!({"5":{"inputs":{"cfg":1}}})
    ));
    assert!(!same(
        &json!({"5":{"inputs":{"cfg":1,"x":0}}}),
        &json!({"5":{"inputs":{"cfg":1}}})
    ));
    assert!(!same(&json!(["1", 0]), &json!(["1", 0, 0])));
}

#[test]
fn preview_frames_need_known_format_and_magic() {
    let jpeg = [&[0, 0, 0, 1, 0, 0, 0, 1][..], &[0xFF, 0xD8, 0xFF, 0xE0]].concat();
    assert_eq!(
        preview_frame(&jpeg).unwrap(),
        "data:image/jpeg;base64,/9j/4A=="
    );
    let png = [&[0, 0, 0, 1, 0, 0, 0, 2][..], b"\x89PNG\r\n\x1a\n"].concat();
    assert!(preview_frame(&png)
        .unwrap()
        .starts_with("data:image/png;base64,"));
    assert!(preview_frame(&[0, 0, 0, 1, 0, 0, 0, 2, 0xFF, 0xD8, 0xFF]).is_none());
    assert!(preview_frame(&[0, 0, 0, 4, 0, 0, 0, 1, 0xFF, 0xD8, 0xFF]).is_none());
    assert!(preview_frame(&[0, 0, 0, 1]).is_none());
}

/// Offline validator fixtures; no backend or model execution.
#[test]
#[ignore]
fn dump_h3_image_face_refine_graphs() {
    let mut graphs = serde_json::Map::new();
    for refs in [false, true] {
        for mode in ["base", "mask", "crop", "upscale"] {
            let mut i = h3_still_intent();
            i["checkpoint"] = json!("MiniMaxH3/fl2va.safetensors");
            i["diffusion"]["textEncoder"] = json!("qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors");
            i["inputImage"] = json!("ref.png");
            i["faceRefine"] = h3_face_block();
            if refs {
                i["nativeImageReference"]["images"] = json!(["first.png", "ref.png"]);
            } else {
                i.as_object_mut().unwrap().remove("nativeImageReference");
            }
            if ["mask", "crop"].contains(&mode) {
                i["denoise"] = json!(0.25);
                i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
            }
            if mode == "crop" {
                i["inpaintCrop"] = json!({"x":40,"y":20,"width":120,"height":80,"targetWidth":1024,"targetHeight":768});
            }
            if mode == "upscale" {
                i["family"] = json!("minimax-h3");
                i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":4,"denoise":0.35});
            }
            let mut g = compile(&i).unwrap();
            civitai_saver(
                &mut g,
                &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
                &i,
            );
            graphs.insert(format!("h3_image_face_{mode}_refs_{refs}"), g);
        }
    }
    println!("{}", Value::Object(graphs));
}

/// `cargo test --lib dump_h3_edit_graph -- --ignored --nocapture` prints the H3 image edit for `tools/validate_video_graphs.py`.
#[test]
#[ignore]
fn dump_h3_edit_graph() {
    let mut i = intent();
    i["checkpoint"] = json!("MiniMaxH3/fl2va.safetensors");
    i["diffusion"] = json!({"textEncoder":"qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors","clipType":"minimax","vae":"MiniMaxH3/video_vae.safetensors"});
    i["h3Edit"] = json!({"shiftVideo":10,"shiftAudio":3});
    (i["width"], i["height"], i["scheduler"]) = (json!(1024), json!(768), json!("simple"));
    i["inputImage"] = json!("ref.png");
    i["denoise"] = json!(1);
    i["inputResize"] = json!({"width":1024,"height":768,"crop":"center"});
    // Fixture names the validator swaps for installed models/inputs.
    let mut refs = i.clone();
    refs["nativeImageReference"] = json!({"method":"minimax-h3","images":["first.png","ref.png"]});
    let mut masked = refs.clone();
    masked.as_object_mut().unwrap().remove("inputResize");
    masked["denoise"] = json!(0.6);
    masked["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    let mut upscaled = i.clone();
    upscaled["family"] = json!("minimax-h3");
    upscaled["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_3d_conv_v1_bf16.safetensors","scale":1.5,"steps":4,"denoise":0.35});
    let mut refs_upscaled = refs.clone();
    refs_upscaled["family"] = json!("minimax-h3");
    refs_upscaled["latentUpscale"] = upscaled["latentUpscale"].clone();
    println!(
        "{}",
        json!({"h3_edit": compile(&i).unwrap(), "h3_edit_refs": compile(&refs).unwrap(), "h3_edit_refs_mask": compile(&masked).unwrap(),
            "h3_edit_upscale": compile(&upscaled).unwrap(), "h3_edit_refs_upscale": compile(&refs_upscaled).unwrap()})
    );
}

#[test]
fn h3_image_latent_upscale_runs_after_the_sampler_and_refuses_masks() {
    let mut i = intent();
    i["checkpoint"] = json!("MiniMaxH3/fl2va.safetensors");
    i["diffusion"] = json!({"textEncoder":"qwen3vl.safetensors","clipType":"minimax","vae":"MiniMaxH3/video_vae.safetensors"});
    i["h3Edit"] = json!({"shiftVideo":10,"shiftAudio":3});
    (i["width"], i["height"]) = (json!(1024), json!(768));
    i["inputImage"] = json!("ref.png");
    i["denoise"] = json!(1);
    i["family"] = json!("minimax-h3");
    let plain = compile(&i).unwrap();
    assert!(plain.get("U").is_none());
    assert_eq!(plain["SEP"]["inputs"]["av_latent"], json!(["5", 0]));
    i["latentUpscale"] = json!({"model":"minimax_h3_latent_upscaler_2d_conv_v1.safetensors","scale":1.5,"steps":4,"denoise":0.35,"advanced":{"sharpness":2,"spatialTiling":false}});
    let g = compile(&i).unwrap();
    let u = &g["U"]["inputs"];
    assert_eq!(g["U"]["class_type"], "DaSiWaH3TiledUpscale");
    assert_eq!(
        (
            &u["model"],
            &u["conditioning"],
            &u["latent"],
            &u["sampler"],
            &u["noise"]
        ),
        (
            &json!(["SS", 0]),
            &json!(["HE", 0]),
            &json!(["5", 0]),
            &json!(["Q", 0]),
            &json!(["N", 0])
        )
    );
    assert_eq!(
        (
            &u["scale"],
            &u["steps"],
            &u["denoise"],
            &u["upscale_sharpness"],
            &u["spatial_tiling"]
        ),
        (
            &json!(1.5),
            &json!(4),
            &json!(0.35),
            &json!(2),
            &json!(false)
        )
    );
    for absent in ["director_guide", "vae", "start_image", "continuity_context"] {
        assert!(u.get(absent).is_none(), "{absent}");
    }
    assert_eq!(g["SEP"]["inputs"]["av_latent"], json!(["U", 0]));
    // References switch to the still path; the upscale follows its conditioning.
    let mut refs = i.clone();
    refs["nativeImageReference"] = json!({"method":"minimax-h3","images":["first.png"]});
    assert_eq!(
        compile(&refs).unwrap()["U"]["inputs"]["conditioning"],
        json!(["HR", 0])
    );
    let mut masked = i.clone();
    masked["denoise"] = json!(0.6);
    masked["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    assert!(compile(&masked)
        .unwrap_err()
        .contains("unmasked MiniMax H3"));
    let mut sdxl = intent();
    sdxl["latentUpscale"] = i["latentUpscale"].clone();
    assert!(compile(&sdxl).unwrap_err().contains("unmasked MiniMax H3"));
    let mut bad = i.clone();
    bad["latentUpscale"]["model"] = json!("4x_foolhardy.pth");
    assert!(compile(&bad).unwrap_err().contains("Invalid latentUpscale"));
    let mut big = i.clone();
    big["latentUpscale"]["scale"] = json!(8.0);
    assert!(compile(&big).unwrap_err().contains("exceeds"));
}

#[test]
fn h3_refmod_library_keeps_safe_names_known_kinds_and_bounded_descriptions() {
    let long = "x".repeat(2500);
    let listed = refmod_entries(&json!([
        {"name":"chars/hero","kind":"image","kinds":["image","audio"],"description":long,"tokens":12,"mtime":1.0},
        {"name":"../escape","kinds":["image"]},
        {"name":"odd","kinds":["latent"]},
        {"name":"empty","kinds":[]},
        {"name":"bare"}
    ]));
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["name"], "chars/hero");
    assert_eq!(listed[0]["kinds"], json!(["image", "audio"]));
    assert_eq!(listed[0]["description"].as_str().unwrap().len(), 2000);
    assert!(listed[0].get("tokens").is_none());
    // What it was saved for: a known word, else generic.
    assert_eq!(listed[0]["concept"], "generic");
    for (given, read) in [("motion", "motion"), ("spell", "generic")] {
        let one = refmod_entries(&json!([{"name":"walk.mimic","kinds":["video"],"concept":given}]));
        assert_eq!(one[0]["concept"], read);
    }
    assert_eq!(refmod_entries(&json!({"error":"x"})), json!([]));
}

fn qwen_intent() -> Value {
    let mut i = intent();
    i["diffusion"] = json!({"textEncoder":"qwen.safetensors","clipType":"qwen_image","vae":"qwen-vae.safetensors"});
    i["nativeImageReference"] = json!({"method":"qwen-image-2.1","images":["first.png","second.png","third.png","fourth.png"]});
    i
}

#[test]
fn qwen_native_references_encode_both_prompts_and_exact_first_reference_latent() {
    let i = qwen_intent();
    let g = compile(&i).unwrap();
    assert_eq!(
        g["QI"],
        json!({"class_type":"TextEncodeQwenImage21","inputs":{
            "clip":["C",0],"vae":["V",0],"prompt":"a cat","negative_prompt":"","resolution":0,
            "images.image_1":["QR",0],"images.image_2":["RI1",0],"images.image_3":["RI2",0],"images.image_4":["RI3",0]
        }})
    );
    assert_eq!(
        g["QR"],
        json!({"class_type":"ImageScale","inputs":{"image":["RI0",0],"upscale_method":"lanczos","width":512,"height":768,"crop":"center"}})
    );
    for (n, image) in i["nativeImageReference"]["images"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        assert_eq!(
            g[format!("RI{n}")],
            json!({"class_type":"LoadImage","inputs":{"image":image}})
        );
    }
    assert_eq!(g["5"]["inputs"]["positive"], json!(["QI", 0]));
    assert_eq!(g["5"]["inputs"]["negative"], json!(["QI", 1]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["QI", 2]));
    for id in ["2", "3", "4"] {
        assert!(g.get(id).is_none());
    }
}

#[test]
fn qwen21_leaves_cores_automatic_prefix_cache_when_the_backend_has_the_node() {
    let listed = json!([QWEN21_CACHE_NODE]);
    let mut i = qwen_intent();
    i["loras"] = json!([{"name":"a.safetensors","strength":1.0}]);
    let compiled = compile(&i).unwrap();
    let mut g = compiled.clone();
    qwen21_cache(&mut g, &listed, &i, false);
    assert_eq!(
        g["QC"],
        json!({"class_type":"QwenImage21Cache","inputs":{"model":["1",0],"device":"gpu","dtype":"default"}})
    );
    // Everything that read the loader reads the patched model; nothing else changes.
    assert_eq!(g["L1"]["inputs"]["model"], json!(["QC", 0]));
    assert_eq!(g["5"], compiled["5"]);
    g["L1"]["inputs"]["model"] = json!(["1", 0]);
    g.as_object_mut().unwrap().remove("QC");
    assert_eq!(g, compiled);
    // Without a LoRA the sampler itself reads it.
    let plain = qwen_intent();
    let mut g = compile(&plain).unwrap();
    qwen21_cache(&mut g, &listed, &plain, true);
    assert_eq!(g["5"]["inputs"]["model"], json!(["QC", 0]));
    assert_eq!(g["QC"]["inputs"]["device"], json!("cpu"), "a small card");
    // An older backend and every other family keep their graph.
    let mut g = compiled.clone();
    qwen21_cache(&mut g, &json!([]), &i, false);
    assert_eq!(g, compiled);
    let mut other = plain.clone();
    other
        .as_object_mut()
        .unwrap()
        .remove("nativeImageReference");
    other["diffusion"]["clipType"] = json!("krea2");
    let krea = compile(&other).unwrap();
    let mut g = krea.clone();
    qwen21_cache(&mut g, &listed, &other, false);
    assert_eq!(g, krea);
}

#[test]
fn qwen_native_references_validate_schema_and_family_fail_closed() {
    let i = qwen_intent();
    for r in [
        json!(null),
        json!([]),
        json!({}),
        json!({"images":["first.png"]}),
        json!({"method":"other","images":["first.png"]}),
        json!({"method":"qwen-image-2.1","images":[]}),
        json!({"method":"qwen-image-2.1","images":(0..17).map(|n| format!("r{n}.png")).collect::<Vec<_>>()}),
        json!({"method":"qwen-image-2.1","images":[null]}),
        json!({"method":"qwen-image-2.1","images":[{"image":"a","strength":1}]}),
        json!({"method":"qwen-image-2.1","images":["a"],"strength":1}),
        json!({"method":"qwen-image-2.1","images":["a"],"visionModel":"v"}),
    ] {
        let mut bad = i.clone();
        bad["nativeImageReference"] = r;
        assert!(compile(&bad).unwrap_err().contains("nativeImageReference"));
    }
    for image in ["../x", "/x", "x\\y", "https://x", "x%20", "x\0", " x"] {
        let mut bad = i.clone();
        bad["nativeImageReference"]["images"] = json!([image]);
        assert!(compile(&bad).is_err());
    }
    for clip in ["sdxl", "qwen_image_edit", "krea2", "anima", "moss_image"] {
        let mut bad = i.clone();
        bad["diffusion"]["clipType"] = json!(clip);
        assert!(compile(&bad).is_err());
    }
    let mut bad = i.clone();
    bad.as_object_mut().unwrap().remove("diffusion");
    assert!(compile(&bad).is_err());
    bad = i.clone();
    bad["imageReference"] = json!({"visionModel":"v","images":[{"image":"a","strength":1}]});
    assert!(compile(&bad).is_err());
    for field in ["width", "height"] {
        let mut bad = i.clone();
        bad[field] = json!(520);
        assert!(compile(&bad).unwrap_err().contains("nativeImageReference"));
    }
    // 16 references is the core TextEncodeQwenImage21 autogrow limit (image_1..image_16).
    let mut most = i.clone();
    most["nativeImageReference"]["images"] =
        json!((0..16).map(|n| format!("r{n}.png")).collect::<Vec<_>>());
    let g = compile(&most).unwrap();
    assert_eq!(g["QI"]["inputs"]["images.image_16"], json!(["RI15", 0]));
    // MD-12: the resolution knob is qwen-only and bounded by the node's own min/max.
    for resolution in [
        json!(4097),
        json!(-1),
        json!(1024.5),
        json!("1024"),
        json!(null),
        json!([1024]),
    ] {
        let mut bad = i.clone();
        bad["nativeImageReference"]["resolution"] = resolution;
        assert!(compile(&bad).unwrap_err().contains("nativeImageReference"));
    }
    let mut bad = i.clone();
    bad["diffusion"]["clipType"] = json!("krea2");
    bad["nativeImageReference"] =
        json!({"method":"krea-2","images":["first.png"],"resolution":1024});
    assert!(compile(&bad).unwrap_err().contains("nativeImageReference"));
}

#[test]
fn qwen_reference_resolution_rides_the_node_and_hands_geometry_to_it() {
    let mut i = qwen_intent();
    i["nativeImageReference"]["resolution"] = json!(1024);
    let g = compile(&i).unwrap();
    assert_eq!(g["QI"]["class_type"], json!("TextEncodeQwenImage21"));
    assert_eq!(g["QI"]["inputs"]["resolution"], json!(1024));
    // The node's native law owns geometry when the knob is set: no QR scale, image_1 is the
    // reference itself, and the latent still comes from the node's third output.
    assert!(g.get("QR").is_none());
    assert_eq!(g["QI"]["inputs"]["images.image_1"], json!(["RI0", 0]));
    assert_eq!(g["QI"]["inputs"]["images.image_2"], json!(["RI1", 0]));
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["QI", 2]));
    // The boundary rides: 4096 is the node's own max.
    let mut hi = qwen_intent();
    hi["nativeImageReference"]["resolution"] = json!(4096);
    assert_eq!(
        compile(&hi).unwrap()["QI"]["inputs"]["resolution"],
        json!(4096)
    );
    // Unset keeps the 0.1.48 law verbatim: resolution 0 and the QR canvas pin.
    let g0 = compile(&qwen_intent()).unwrap();
    assert_eq!(g0["QI"]["inputs"]["resolution"], json!(0));
    assert_eq!(g0["QI"]["inputs"]["images.image_1"], json!(["QR", 0]));
    assert!(g0.get("QR").is_some());
    // An explicit 0 is the same law (0 = each reference at its own size).
    let mut zero = qwen_intent();
    zero["nativeImageReference"]["resolution"] = json!(0);
    let gz = compile(&zero).unwrap();
    assert_eq!(gz["QI"]["inputs"]["resolution"], json!(0));
    assert_eq!(gz["QI"]["inputs"]["images.image_1"], json!(["QR", 0]));
}

#[test]
fn qwen_native_references_preserve_i2i_and_wildcard_sigmas_refiner_conditioning() {
    for custom in [false, true] {
        let mut i = qwen_intent();
        i["inputImage"] = json!("first.png");
        i["denoise"] = json!(0.35);
        i["loras"] = json!([{"name":"style.safetensors","strength":0.5}]);
        i["wildcard"] = json!({"style":"Booru","seed":7,"reroll":3,"token_budget":200,"auto_reroll":true,"selection_state":{}});
        i["refine"] = json!({"width":1024,"height":1536,"denoise":0.4,"tiled":{"tileWidth":512,"tileHeight":768,"overlap":64}});
        if custom {
            i["steps"] = json!(2);
            i["sigmas"] = json!([1, 0.5, 0]);
            i["refine"]["sigmas"] = json!([0.5, 0]);
        }
        let g = compile(&i).unwrap();
        assert_eq!(g["QI"]["inputs"]["prompt"], json!(["WP", 0]));
        assert_eq!(g["QI"]["inputs"]["negative_prompt"], json!(["WP", 1]));
        assert_eq!(g["QI"]["inputs"]["clip"], json!(["L1", 1]));
        assert_eq!(g["5"]["inputs"]["latent_image"], json!(["9", 0]));
        assert_eq!(g["9"]["inputs"], json!({"pixels":["8",0],"vae":["V",0]}));
        assert_eq!(
            g["5"]["inputs"].get("denoise").cloned(),
            if custom { None } else { Some(json!(0.35)) }
        );
        for id in if custom { ["G", "RG"] } else { ["5", "R5"] } {
            assert_eq!(g[id]["inputs"]["positive"], json!(["QI", 0]));
            assert_eq!(g[id]["inputs"]["negative"], json!(["QI", 1]));
        }
        assert_eq!(g["R5"]["inputs"]["latent_image"], json!(["RE", 0]));
        for id in ["2", "3", "4"] {
            assert!(g.get(id).is_none());
        }
    }
}

#[test]
fn qwen_native_metadata_keeps_resolved_prompts_without_dangling_encoders() {
    let i = qwen_intent();
    let mut g = compile(&i).unwrap();
    civitai_saver(
        &mut g,
        &json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]),
        &i,
    );
    assert_eq!(g["M"]["inputs"]["node_positive"], json!(["QI", 0]));
    assert_eq!(g["M"]["inputs"]["node_negative"], json!(["QI", 1]));
    assert_eq!(g["M"]["inputs"]["text_positive"], i["positivePrompt"]);
    assert_eq!(g["M"]["inputs"]["text_negative"], i["negativePrompt"]);
}

#[tokio::test]
async fn qwen_native_prepare_checks_all_images_models_and_required_nodes_without_submitting() {
    for (method, clip, encoder) in [
        ("qwen-image-2.1", "qwen_image", "TextEncodeQwenImage21"),
        ("krea-2", "krea2", "DEAS_ImagePromptEncode"),
        ("moss-image", "moss_image", "DEAS_ImagePromptEncode"),
    ] {
        for missing in [
            None,
            Some(encoder),
            Some("ImageScale"),
            Some("LoadImage"),
            Some("first.png"),
            Some("second.png"),
            Some("third.png"),
            Some("fourth.png"),
            Some("textEncoder"),
            Some("clipType"),
            Some("vae"),
            Some("model"),
        ] {
            let mut info = nodes();
            info["UNETLoader"] =
                json!({"input":{"required":{"unet_name":[["sd/model.safetensors"]]}}});
            info["CLIPLoader"] =
                json!({"input":{"required":{"clip_name":[["qwen.safetensors"]],"type":[[clip]]}}});
            info["VAELoader"] =
                json!({"input":{"required":{"vae_name":[["qwen-vae.safetensors"]]}}});
            info["LoadImage"] = json!({"input":{"required":{"image":[["first.png","second.png","third.png","fourth.png"]]}}});
            info["ImageScale"] = json!({});
            info[encoder] = json!({});
            info["EmptyFlux2LatentImage"] = json!({});
            match missing {
                Some("first.png" | "second.png" | "third.png" | "fourth.png") => {
                    info["LoadImage"]["input"]["required"]["image"][0]
                        .as_array_mut()
                        .unwrap()
                        .retain(|v| v != missing.unwrap());
                }
                Some("textEncoder") => {
                    info["CLIPLoader"]["input"]["required"]["clip_name"][0] = json!([])
                }
                Some("clipType") => info["CLIPLoader"]["input"]["required"]["type"][0] = json!([]),
                Some("vae") => info["VAELoader"]["input"]["required"]["vae_name"][0] = json!([]),
                Some("model") => {
                    info["UNETLoader"]["input"]["required"]["unet_name"][0] = json!([])
                }
                Some(node) => {
                    info.as_object_mut().unwrap().remove(node);
                }
                None => {}
            }
            let (base, task) = server(move |path, _| {
                assert_eq!(path, "GET /comfy/object_info HTTP/1.1");
                (200, info.to_string())
            })
            .await;
            let mut i = qwen_intent();
            i["diffusion"]["clipType"] = json!(clip);
            i["nativeImageReference"]["method"] = json!(method);
            let result = Jobs::default().prepare(base, i).await;
            assert_eq!(
                result.is_ok(),
                missing.is_none() || (missing == Some("ImageScale") && method != "qwen-image-2.1"),
                "{method} missing {missing:?}: {result:?}"
            );
            task.abort();
        }
    }
}

#[test]
fn native_adapter_references_preserve_krea_moss_latents_and_dimensions() {
    for (method, clip, width) in [("krea-2", "krea2", 520), ("moss-image", "moss_image", 528)] {
        for i2i in [false, true] {
            let mut i = qwen_intent();
            i["diffusion"]["clipType"] = json!(clip);
            i["width"] = json!(width);
            i["nativeImageReference"]["method"] = json!(method);
            if i2i {
                i["inputImage"] = json!("first.png");
                i["denoise"] = json!(0.4);
            }
            let g = compile(&i).unwrap();
            let mut plain = i.clone();
            plain
                .as_object_mut()
                .unwrap()
                .remove("nativeImageReference");
            let before = compile(&plain).unwrap();
            assert_eq!(
                g["QI"],
                json!({"class_type":"DEAS_ImagePromptEncode","inputs":{
                    "clip":["C",0],"prompt":"a cat","negative_prompt":"",
                    "image_1":["RI0",0],"image_2":["RI1",0],"image_3":["RI2",0],"image_4":["RI3",0]
                }})
            );
            assert_eq!(
                g["5"]["inputs"]["latent_image"],
                before["5"]["inputs"]["latent_image"]
            );
            assert_eq!(g.get("4"), before.get("4"));
            assert_eq!(g.get("9"), before.get("9"));
            assert!(g.get("QR").is_none());
            assert!(g.get("2").is_none());
            assert!(g.get("3").is_none());
            assert_eq!(g["5"]["inputs"]["positive"], json!(["QI", 0]));
            assert_eq!(g["5"]["inputs"]["negative"], json!(["QI", 1]));
            i["nativeImageReference"]["method"] = json!(if method == "krea-2" {
                "moss-image"
            } else {
                "krea-2"
            });
            assert!(compile(&i).is_err());
        }
    }
}

#[test]
fn native_reference_graphs_match_typescript_compiler_end_to_end() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut cases = Vec::new();
    let mut expected = Vec::new();
    let saver = json!(["DaSiWa_MetadataImageSaver", "DaSiWa_MetadataConfig"]);
    for (method, clip) in [
        ("qwen-image-2.1", "qwen_image"),
        ("krea-2", "krea2"),
        ("moss-image", "moss_image"),
    ] {
        for variant in 0..4 {
            let mut i = qwen_intent();
            i["diffusion"]["clipType"] = json!(clip);
            i["nativeImageReference"]["method"] = json!(method);
            if variant > 0 {
                i["inputImage"] = json!("first.png");
                i["denoise"] = json!(0.4);
                i["wildcard"] = json!({"style":"Booru","seed":7,"reroll":3,"token_budget":200,"auto_reroll":true,"selection_state":{}});
            }
            if clip != "moss_image" && variant > 1 {
                i["refine"] = json!({"width":1024,"height":1536,"denoise":0.4,"tiled":{"tileWidth":512,"tileHeight":768,"overlap":64}});
                if crate::model_families::image_recipe(clip).temporal_latent {
                    assert!(compile(&i).unwrap_err().contains("temporal latent"));
                    i["refine"].as_object_mut().unwrap().remove("tiled");
                }
                if variant == 3 {
                    i["steps"] = json!(2);
                    i["sigmas"] = json!([1, 0.5, 0]);
                    i["refine"]["sigmas"] = json!([0.5, 0]);
                }
            }
            // PR13 stage 1: the native-reference + regions parity — the QI walk runs AFTER the
            // regions arm in both compilers, so the BASE entry's own ["2",0] conditioning
            // input is re-homed to QI and the expected graph (Rust's) must match TS's exactly.
            // (The additive shape: the region encodes carry the row's clip chain and are
            // never re-homed by the QI walk.) On the temporal family (krea-2) the rectangle is
            // drawn as a mask, so both compilers must round it to the same pixels.
            i["regions"] = json!([{"area": {"x": 0.127, "y": 0.253, "width": 0.501, "height": 0.499},
                "prompt": "a region", "weight": 0.8}]);
            // The Dial Rack rides MOSS-Image and Krea 2 in both compilers.
            if clip != "qwen_image" {
                i["family"] = json!(method);
                i["dials"] = json!([{"dial":"dials/a.safetensors","strength":-2.5},{"dial":"dials/off.safetensors","strength":1,"on":false}]);
            }
            let mut g = compile(&i).unwrap();
            civitai_saver(&mut g, &saver, &i);
            cases.push(i);
            expected.push(g);
        }
    }
    // Include the bounded paired-baseline slice in actual TS/native graph parity, not parallel hand-written expectations.
    for variant in 0..6 {
        for metadata in [false, true] {
            let mut i = intent();
            if variant > 0 {
                i["refine"] = json!({"width":512,"height":768,"denoise":0.3});
            }
            if variant == 1 {
                // PR13 stage 1: mask-form regions + refine parity — the refine clones (R5 here,
                // RG on the tiled sigmas path) inherit the combined head in both compilers.
                i["regions"] = json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
                    "prompt": "a region"}]);
            }
            if variant == 2 {
                i["refine"] = json!({"width":1024,"height":1536,"denoise":0.3,"upscaleModel":"2x-Sharp.safetensors"});
            }
            if variant == 3 {
                i["inputImage"] = json!("first.png");
                i["denoise"] = json!(0.4);
                i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
                i["inpaintCrop"] = json!({"x":16,"y":16,"width":128,"height":128,"targetWidth":256,"targetHeight":256});
            }
            if variant == 4 {
                i["options"] = json!({"vaeTile":512});
                i["refine"]["tiled"] = json!({"tileWidth":512,"tileHeight":512,"overlap":64});
            }
            if variant == 5 {
                i["steps"] = json!(2);
                i["sigmas"] = json!([1, 0.5, 0]);
                i["refine"]["sigmas"] = json!([0.5, 0]);
            }
            i["imageFormat"] = json!("webp");
            i["imageCompression"] = json!(73);
            let mut g = compile(&i).unwrap();
            if metadata {
                civitai_saver(&mut g, &saver, &i);
            }
            if variant > 0 {
                let mut first = i.clone();
                first.as_object_mut().unwrap().remove("refine");
                let mut before = compile(&first).unwrap();
                if metadata {
                    civitai_saver(&mut before, &saver, &first);
                }
                before["7"]["inputs"]["filename_prefix"] = json!("DEAS_test_original");
                assert_eq!(g["B7"], before["7"]);
                assert_eq!(g["7"]["inputs"]["images"], json!(["PG", 0]));
                assert_eq!(
                    g["PG"],
                    json!({"class_type":"DEAS_ImagePostprocessGate","inputs":{"baseline":["B7",0],"image":["R6",0]}})
                );
                assert_eq!(
                    g.as_object()
                        .unwrap()
                        .values()
                        .filter(|n| matches!(
                            n["class_type"].as_str(),
                            Some("KSampler" | "SamplerCustomAdvanced")
                        ))
                        .count(),
                    2
                );
            } else {
                assert!(g.get("B7").is_none());
            }
            cases.push(i);
            expected.push(g);
        }
    }
    // PR13 stage 1 (N8 + M2): the two remaining differential shapes — ReVision + regions
    // (the base entry is the unCLIP head the ReVision walk left) and a family sigmaNode row
    // + regions (the anchor is the CFGGuider the Flux2Scheduler path mints). The ReVision
    // variant's second locator rides the CONTENT-ADDRESSED sha256 mask form, so the
    // differential exercises BOTH mask grammars through the widened TS predicate.
    for kind in ["revision", "sigmanode"] {
        for metadata in [false, true] {
            let mut i = intent();
            match kind {
                "revision" => {
                    i["imageReference"] = json!({"visionModel": "clip-vit.safetensors",
                        "images": [{"image": "first.png", "strength": 0.5}]});
                    i["regions"] = json!([
                        {"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "left half", "weight": 0.8},
                        {"mask": "deas-masks/3f2b1c4d5e6f4a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a1b.png",
                         "prompt": "painted region"}]);
                }
                _ => {
                    i["checkpoint"] = json!("flux-2-klein-base-4b-fp8.safetensors");
                    i["diffusion"] = json!({"textEncoder": "qwen_3_4b.safetensors", "clipType": "flux2",
                        "vae": "flux2-vae.safetensors", "family": "flux2"});
                    i["regions"] = json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
                        "prompt": "x"}]);
                }
            }
            i["imageFormat"] = json!("webp");
            i["imageCompression"] = json!(73);
            let mut g = compile(&i).unwrap();
            if metadata {
                civitai_saver(&mut g, &saver, &i);
            }
            cases.push(i);
            expected.push(g);
        }
    }
    // PR13 stage 2 leg B — the invoke-style regions arm rides the same differential: each
    // ported family's row with style:"invoke" entries compiles ITS OWN DaSiWa pack node in
    // BOTH compilers, byte for byte (the RN0 namespace, the per-family class_type branch, the
    // re-home of the positive AND model links, the weight representation, the
    // refine/sigmas inheritance). The mask locator is the only form the invoke arm admits
    // (an area locator beside it refuses in validation).
    for family in ["anima", "krea-2", "sdxl"] {
        for variant in 0..3 {
            for metadata in [false, true] {
                let mut i = intent();
                i["family"] = json!(family);
                i["regions"] = json!([
                    {"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
                     "prompt": "a region", "style": "invoke", "weight": 0.8},
                    {"mask": "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png",
                     "prompt": "another region", "style": "invoke", "order": 1}
                ]);
                match variant {
                    1 => {
                        i["refine"] = json!({"width":512,"height":768,"denoise":0.3});
                    }
                    2 => {
                        i["steps"] = json!(2);
                        i["sigmas"] = json!([1, 0.5, 0]);
                    }
                    _ => {}
                }
                let mut g = compile(&i).unwrap();
                if metadata {
                    civitai_saver(&mut g, &saver, &i);
                }
                cases.push(i);
                expected.push(g);
            }
        }
    }
    // A source picture of any size beside a crop: only the conditioning canvas is rounded up.
    for (references, w, h) in [(false, 1920, 1080), (true, 1920, 1080), (true, 1365, 767)] {
        let mut i = qwen_intent();
        if !references {
            i.as_object_mut().unwrap().remove("nativeImageReference");
        }
        let (tw, th) = (u64::next_multiple_of(w, 32), u64::next_multiple_of(h, 32));
        i["width"] = json!(w);
        i["height"] = json!(h);
        i["inputImage"] = json!("first.png");
        i["denoise"] = json!(0.5);
        i["inputMask"] = json!("deas-masks/00000000-0000-0000-0000-000000000001.png");
        i["inpaintCrop"] =
            json!({"x":0,"y":0,"width":w,"height":h,"targetWidth":tw,"targetHeight":th});
        let g = compile(&i).unwrap();
        cases.push(i);
        expected.push(g);
    }
    let script = r#"
        import fs from 'node:fs';
        import { compileRecipe } from './src/lib/execution.ts';
        const { cases, expected } = JSON.parse(fs.readFileSync(0, 'utf8'));
        const allow = { checkpoints: ['sd/model.safetensors', 'flux-2-klein-base-4b-fp8.safetensors'],
            diffusionModels: ['sd/model.safetensors', 'flux-2-klein-base-4b-fp8.safetensors'],
            textEncoders: ['qwen.safetensors', 'qwen_3_4b.safetensors'], vaes: ['qwen-vae.safetensors', 'flux2-vae.safetensors'],
            clipTypes: ['qwen_image','krea2','moss_image','flux2'], visionModels: ['clip-vit.safetensors'],
            upscaleModels: ['2x-Sharp.safetensors'], loras: ['dials/a.safetensors'],
            images: ['first.png','second.png','third.png','fourth.png'], samplers: ['euler'], schedulers: ['normal'] };
        process.stdout.write(JSON.stringify(cases.map((i,n) => compileRecipe(i, { ...allow, nodes: [...new Set(Object.values(expected[n]).map(n => n.class_type))] }).graph)));
    "#;
    let mut child = Command::new("node")
        .args([
            "--experimental-strip-types",
            "--input-type=module",
            "-e",
            script,
        ])
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Node is required for compiler parity tests");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            serde_json::to_string(&json!({"cases":cases,"expected":expected}))
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn image_reference_compiles_core_revision_and_rejects_split_families() {
    let mut i = intent();
    i["imageReference"] = json!({"visionModel":"clip-vit.safetensors","images":[{"image":"deas-inputs/ref.png","strength":0.5},{"image":"deas-inputs/second.png","strength":0.2}]});
    let g = compile(&i).unwrap();
    assert_eq!(g["CV"]["class_type"], "CLIPVisionLoader");
    assert_eq!(g["CV"]["inputs"]["clip_name"], "clip-vit.safetensors");
    assert_eq!(g["RI0"]["class_type"], "LoadImage");
    assert_eq!(g["CE0"]["inputs"]["clip_vision"], json!(["CV", 0]));
    assert_eq!(g["CE0"]["inputs"]["image"], json!(["RI0", 0]));
    assert_eq!(g["UC0"]["inputs"]["conditioning"], json!(["2", 0]));
    assert_eq!(g["UC1"]["inputs"]["conditioning"], json!(["UC0", 0]));
    assert_eq!(g["UC1"]["inputs"]["strength"], 0.2);
    assert_eq!(g["UC0"]["inputs"]["noise_augmentation"], 0);
    assert_eq!(g["5"]["inputs"]["positive"], json!(["UC1", 0]));
    let mut s = i.clone();
    s["steps"] = json!(2);
    s["sigmas"] = json!([1.0, 0.5, 0.0]);
    let g2 = compile(&s).unwrap();
    assert_eq!(g2["G"]["inputs"]["positive"], json!(["UC1", 0]));
    let mut bad = i.clone();
    bad["imageReference"]["images"][0]["strength"] = json!(1.5);
    assert!(compile(&bad).unwrap_err().contains("imageReference"));
    bad["imageReference"]["images"][0]["strength"] = json!(0.5);
    bad["diffusion"] =
        json!({"textEncoder":"te.safetensors","clipType":"sdxl","vae":"v.safetensors"});
    assert!(compile(&bad).unwrap_err().contains("imageReference"));
    bad.as_object_mut().unwrap().remove("diffusion");
    bad["imageReference"]["images"][0]["image"] = json!("..");
    assert!(compile(&bad).unwrap_err().contains("imageReference"));
    bad["imageReference"]["images"][0]["image"] = json!("deas-inputs/ref.png");
    bad["imageReference"]["images"] = json!([]);
    assert!(compile(&bad).unwrap_err().contains("imageReference"));
}

/* ------- PR13 stage 1: regional prompting ------- */

/// The compile law (ADDITIVE shape, red-team blocker fix): the base entry — the row's positive
/// anchor — stays UNTOUCHED, every region gets its OWN CLIPTextEncode (the row's clip source)
/// into its OWN ConditioningSetMask/ConditioningSetAreaPercentage (`weight` compiled to the
/// stock nodes' `strength`, default the integer 1), and the stock ConditioningCombine joins
/// them folding left (list concatenation — N regions are N ADDITIONAL entries, never N
/// overwrites of one entry). Every `positive` link is re-homed to the combined head — the
/// ReVision-walk pattern, applied for a single region too.
#[test]
fn regions_compile_the_additive_chain_and_rehome_the_positive() {
    let mut i = intent();
    i["regions"] = json!([
        {"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "a red umbrella", "weight": 0.7},
        {"area": {"x": 0.25, "y": 0.5, "width": 0.5, "height": 0.5}, "prompt": "a lake at dusk"},
        {"mask": "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png", "prompt": "warm rim light", "weight": 2.5}
    ]);
    let g = compile(&i).unwrap();
    // Region 0 (mask form): its own encode on the row's clip source, then the LoadImageMask
    // riding the inpaint mask law — red channel.
    assert_eq!(
        g["RX0"],
        json!({"class_type":"CLIPTextEncode","inputs":{"text":"a red umbrella","clip":["1",1]}})
    );
    assert_eq!(
        g["RM0"],
        json!({"class_type":"LoadImageMask","inputs":{"image":"deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png","channel":"red"}})
    );
    assert_eq!(
        g["RG0"],
        json!({"class_type":"ConditioningSetMask","inputs":{"conditioning":["RX0",0],"mask":["RM0",0],"strength":0.7,"set_cond_area":"default"}})
    );
    // Region 1 (area form): an absent weight is the stock integer 1; no mask loader.
    assert_eq!(
        g["RX1"],
        json!({"class_type":"CLIPTextEncode","inputs":{"text":"a lake at dusk","clip":["1",1]}})
    );
    assert_eq!(
        g["RG1"],
        json!({"class_type":"ConditioningSetAreaPercentage","inputs":{"conditioning":["RX1",0],"width":0.5,"height":0.5,"x":0.25,"y":0.5,"strength":1}})
    );
    assert!(
        g.get("RM1").is_none(),
        "an area locator mints no mask loader"
    );
    // Region 2: the sha256-form placement rides the same law as the uuid form.
    assert_eq!(g["RM2"]["class_type"], "LoadImageMask");
    assert_eq!(g["RM2"]["inputs"]["channel"], "red");
    assert_eq!(
        g["RG2"],
        json!({"class_type":"ConditioningSetMask","inputs":{"conditioning":["RX2",0],"mask":["RM2",0],"strength":2.5,"set_cond_area":"default"}})
    );
    // The join: ConditioningCombine folds LEFT — the base entry is node "2"'s output, then
    // each region entry in the order-stable sequence. N regions are N additional entries.
    assert_eq!(
        g["RY0"],
        json!({"class_type":"ConditioningCombine","inputs":{"conditioning_1":["2",0],"conditioning_2":["RG0",0]}})
    );
    assert_eq!(
        g["RY1"],
        json!({"class_type":"ConditioningCombine","inputs":{"conditioning_1":["RY0",0],"conditioning_2":["RG1",0]}})
    );
    assert_eq!(
        g["RY2"],
        json!({"class_type":"ConditioningCombine","inputs":{"conditioning_1":["RY1",0],"conditioning_2":["RG2",0]}})
    );
    // The re-home: the sampler's positive follows the combined head; the negative and the
    // BASE entry stay exactly as they were (the base is never transformed, and regions never
    // touch the negative leg).
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY2", 0]));
    assert_eq!(g["5"]["inputs"]["negative"], json!(["3", 0]));
    assert_eq!(g["2"]["inputs"]["text"], json!("a cat"));
    assert_eq!(g["3"]["class_type"], "CLIPTextEncode");
    // The unused-namespace law: "RG" alone is the refine clone's id — a plain row never mints it.
    assert!(g.get("RG").is_none());
    assert!(g.get("RGC").is_none() && g.get("RMA").is_none());
}

/// One region is still a re-home: the single combined head carries the sampler's positive, the
/// whole-canvas area compiles with the stock defaults (weight 1.0), and the base entry is
/// node "2"'s output UNTOUCHED.
#[test]
fn a_single_region_still_rehomes_and_carries_the_stock_defaults() {
    let mut i = intent();
    i["regions"] =
        json!([{"area": {"x": 0, "y": 0, "width": 1, "height": 1}, "prompt": "the whole canvas"}]);
    let g = compile(&i).unwrap();
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY0", 0]));
    assert_eq!(g["RG0"]["inputs"]["strength"], json!(1));
    assert_eq!(g["RG0"]["inputs"]["conditioning"], json!(["RX0", 0]));
    assert_eq!(g["RX0"]["inputs"]["text"], json!("the whole canvas"));
    assert_eq!(
        g["RY0"]["inputs"]["conditioning_1"],
        json!(["2", 0]),
        "the base entry is node 2's output, untouched"
    );
}

/// The order key is a DEAS-defined tie-break (no Invoke precedent): entries apply in
/// ascending `order`, stable on ties in row order — the same comparator both compilers run.
#[test]
fn regions_apply_in_the_order_stable_sequence() {
    let mut i = intent();
    i["regions"] = json!([
        {"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "first row, last order", "order": 2},
        {"area": {"x": 0.5, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "second row, order 1", "order": 1},
        {"area": {"x": 0, "y": 0.5, "width": 0.5, "height": 0.5}, "prompt": "third row, order 1 (tie: row order)"}
    ]);
    let g = compile(&i).unwrap();
    // Absent order defaults to 0 and sorts FIRST, then the order-1 rows in row order,
    // then the order-2 row: ascending order, ties stable in row order.
    assert_eq!(
        g["RG0"]["inputs"]["y"],
        json!(0.5),
        "the absent-order row sorts first (order defaults to 0)"
    );
    assert_eq!(
        g["RG1"]["inputs"]["x"],
        json!(0.5),
        "then the order-1 rows in row order"
    );
    assert_eq!(g["RG2"]["inputs"]["x"], json!(0), "then the order-2 row");
    // Every region encodes on its own seat; the combines fold left in the SAME sequence.
    assert_eq!(
        g["RX0"]["inputs"]["text"],
        json!("third row, order 1 (tie: row order)")
    );
    assert_eq!(g["RX1"]["inputs"]["text"], json!("second row, order 1"));
    assert_eq!(g["RX2"]["inputs"]["text"], json!("first row, last order"));
    assert_eq!(g["RY0"]["inputs"]["conditioning_1"], json!(["2", 0]));
    assert_eq!(g["RY0"]["inputs"]["conditioning_2"], json!(["RG0", 0]));
    assert_eq!(g["RY1"]["inputs"]["conditioning_1"], json!(["RY0", 0]));
    assert_eq!(g["RY1"]["inputs"]["conditioning_2"], json!(["RG1", 0]));
    assert_eq!(g["RY2"]["inputs"]["conditioning_1"], json!(["RY1", 0]));
    assert_eq!(g["RY2"]["inputs"]["conditioning_2"], json!(["RG2", 0]));
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY2", 0]));
}

/// The exact-count law (jobs.rs compile): `regions` is in the summed field list, so a row
/// carrying it passes the wall — and an unknown key beside it still refuses.
#[test]
fn regions_ride_the_exact_count_law() {
    let mut i = intent();
    i["regions"] = json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]);
    compile(&i).expect("regions rides the exact-count law");
    let mut bad = i.clone();
    bad["regionz"] = json!([]);
    assert!(compile(&bad)
        .unwrap_err()
        .contains("unknown diagnostic intent fields"));
}

/// The row grammar's refusals, each by name: the closed entry keys, the exactly-one locator,
/// the area bounds, the prompt/weight/order laws, the 1..8 cap, and the compile-side mask
/// placement law (the slot form resolves at the queue door — compile never sees it).
#[test]
fn regions_refuse_by_name() {
    let area = json!({"x": 0, "y": 0, "width": 0.5, "height": 0.5});
    let good =
        json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "x"}]);
    let mut bad: Vec<Value> = vec![
        json!([]), // the empty array refuses by the 1..8 law
        json!("regions"),
        json!({}),
        json!(null),
        json!([null]),
        json!(["prompt"]),
        // unknown entry keys
        json!([{"area": area, "prompt": "x", "extra": 1}]),
        json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "area": area, "prompt": "x"}]),
        // the locator laws: both, neither, wrong shapes
        json!([{"prompt": "x"}]),
        json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "x", "area": null}]),
        json!([{"mask": 5, "prompt": "x"}]),
        json!([{"mask": "library/not-a-mask.png", "prompt": "x"}]),
        json!([{"mask": "mask:inpaint/1", "prompt": "x"}]), // the slot form never reaches compile
        json!([{"mask": "deas-masks/../escape.png", "prompt": "x"}]),
        // area bounds
        json!([{"area": {"x": 0, "y": 0, "width": 0.5}, "prompt": "x"}]),
        json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5, "z": 1}, "prompt": "x"}]),
        json!([{"area": {"x": 0, "y": 0, "width": 0, "height": 0.5}, "prompt": "x"}]),
        json!([{"area": {"x": 0, "y": 0, "width": -0.5, "height": 0.5}, "prompt": "x"}]),
        json!([{"area": {"x": 0.6, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]),
        json!([{"area": {"x": 0, "y": 0.8, "width": 0.5, "height": 0.5}, "prompt": "x"}]),
        json!([{"area": {"x": "0", "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]),
        json!([{"area": {"x": 0, "y": 0, "width": 1.5, "height": 0.5}, "prompt": "x"}]),
        // prompt laws
        json!([{"area": area, "prompt": ""}]),
        json!([{"area": area}]),
        json!([{"area": area, "prompt": 5}]),
        json!([{"area": area, "prompt": "nul\u{0}here"}]),
        json!([{"area": area, "prompt": "x".repeat(16385)}]),
        // weight laws
        json!([{"area": area, "prompt": "x", "weight": -0.1}]),
        json!([{"area": area, "prompt": "x", "weight": 10.1}]),
        json!([{"area": area, "prompt": "x", "weight": "1"}]),
        json!([{"area": area, "prompt": "x", "weight": null}]),
        // order laws
        json!([{"area": area, "prompt": "x", "order": -1}]),
        json!([{"area": area, "prompt": "x", "order": 1.5}]),
        json!([{"area": area, "prompt": "x", "order": "1"}]),
    ];
    // The 1..8 cap's upper wall: nine entries refuse.
    bad.push(json!(vec![json!({"area": area, "prompt": "x"}); 9]));
    for entry in &bad {
        let mut i = intent();
        i["regions"] = entry.clone();
        assert!(compile(&i).is_err(), "accepted regions {entry}");
    }
    // The good shape still compiles (the wall refuses the bad, never the good).
    let mut i = intent();
    i["regions"] = good;
    compile(&i).expect("the good shape compiles");
}

/// PR13 stage 2 leg A — the invoke-style regions arm: the anima row with style:"invoke"
/// entries compiles the DaSiWa pack's DaSiWaRegionalAnimaPrompting node instead of the
/// ConditioningSet* chain. The node sits between the loaders and the sampler seam: its
/// MODEL output re-homes the sampler's model input, its CONDITIONING output re-homes the
/// positive link, and the stock arm's RG/RY namespace is never minted.
#[test]
fn regions_invoke_style_compiles_the_pack_node_and_rehomes_both_legs() {
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([
        {"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "a red umbrella", "style": "invoke", "weight": 0.7},
        {"mask": "deas-masks/9f2c6b1d4e7a8053c1b9d6f0e2a4c7891b3d5f0a2c4e6b8d0f1a3c5e7b9d1f3a.png", "prompt": "warm rim light", "style": "invoke"}
    ]);
    let g = compile(&i).unwrap();
    // The node: model + the base anchor + one (conditioning, mask, strength) pair per region.
    assert_eq!(g["RN0"]["class_type"], "DaSiWaRegionalAnimaPrompting");
    assert_eq!(g["RN0"]["inputs"]["model"], json!(["1", 0]));
    assert_eq!(
        g["RN0"]["inputs"]["conditioning"],
        json!(["2", 0]),
        "the base anchor entry is the node's global conditioning input"
    );
    assert_eq!(g["RN0"]["inputs"]["conditioning_1"], json!(["RX0", 0]));
    assert_eq!(g["RN0"]["inputs"]["mask_1"], json!(["RM0", 0]));
    assert_eq!(g["RN0"]["inputs"]["strength_1"], json!(0.7));
    assert_eq!(g["RN0"]["inputs"]["conditioning_2"], json!(["RX1", 0]));
    assert_eq!(g["RN0"]["inputs"]["mask_2"], json!(["RM1", 0]));
    assert_eq!(
        g["RN0"]["inputs"]["strength_2"],
        json!(1),
        "an absent weight is the stock integer 1"
    );
    // The region encodes ride the row's clip source, the masks the inpaint law (red).
    assert_eq!(
        g["RX0"],
        json!({"class_type":"CLIPTextEncode","inputs":{"text":"a red umbrella","clip":["1",1]}})
    );
    assert_eq!(
        g["RM0"],
        json!({"class_type":"LoadImageMask","inputs":{"image":"deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png","channel":"red"}})
    );
    // The re-home: the sampler's model AND positive follow the node; the negative stays.
    assert_eq!(g["5"]["inputs"]["model"], json!(["RN0", 0]));
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RN0", 1]));
    assert_eq!(g["5"]["inputs"]["negative"], json!(["3", 0]));
    assert_eq!(
        g["2"]["inputs"]["text"],
        json!("a cat"),
        "the base entry is untouched"
    );
    // The stock arm's namespace is never minted by an invoke row.
    assert!(g.get("RG0").is_none() && g.get("RY0").is_none() && g.get("RG").is_none());
}

/// The refine clone is minted AFTER the invoke arm, so it inherits the patched model AND
/// the merged head — the second pass samples the regions like the first (the origin law's
/// refine clause, applied to the node's two outputs).
#[test]
fn regions_invoke_style_refine_inherits_the_patched_model_and_the_merged_head() {
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([
        {"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "x", "style": "invoke"}
    ]);
    i["refine"] = json!({"width":512,"height":768,"denoise":0.4});
    let g = compile(&i).unwrap();
    assert_eq!(g["5"]["inputs"]["model"], json!(["RN0", 0]));
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RN0", 1]));
    assert_eq!(
        g["R5"]["inputs"]["model"],
        json!(["RN0", 0]),
        "the refine clone inherits the patched model"
    );
    assert_eq!(
        g["R5"]["inputs"]["positive"],
        json!(["RN0", 1]),
        "the refine clone inherits the merged head"
    );
}

/// The sigmas path: the anchor is the CFGGuider the schedule mints — the invoke arm
/// re-homes the guider's model AND positive the same way.
#[test]
fn regions_invoke_style_rehomes_the_guider_on_the_sigmas_path() {
    let mut i = intent();
    i["family"] = json!("anima");
    i["steps"] = json!(2);
    i["sigmas"] = json!([1, 0.5, 0]);
    i["regions"] = json!([
        {"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "x", "style": "invoke"}
    ]);
    let g = compile(&i).unwrap();
    assert_eq!(g["G"]["inputs"]["model"], json!(["RN0", 0]));
    assert_eq!(g["G"]["inputs"]["positive"], json!(["RN0", 1]));
    assert_eq!(g["G"]["inputs"]["negative"], json!(["3", 0]));
}

/// The invoke-style walls, each by name: the closed style vocabulary, the mask-shaped law
/// (an area locator beside "invoke"), the per-row mechanism law (an explicit "stock" beside
/// an "invoke"), and the family law (leg B admits "invoke" on the three ported families —
/// anima, krea-2 and sdxl, each emitting its own pack node; the explicit `family` or the
/// `diffusion.family` seat name it, and the clipType fallback cannot prove a family, so an
/// unnamed family refuses too).
#[test]
fn regions_invoke_style_refuses_by_name() {
    let mask = "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png";
    let area = json!({"x": 0, "y": 0, "width": 0.5, "height": 0.5});
    let refuse = |regions: Value, needle: &str| {
        let mut i = intent();
        i["regions"] = regions;
        let err = compile(&i).unwrap_err();
        assert!(err.contains(needle), "refusal {err:?} must name {needle:?}");
    };
    // the closed vocabulary
    refuse(
        json!([{"mask": mask, "prompt": "x", "style": "turbo"}]),
        "style",
    );
    refuse(
        json!([{"mask": mask, "prompt": "x", "style": "Stock"}]),
        "style",
    );
    refuse(json!([{"mask": mask, "prompt": "x", "style": 1}]), "style");
    // the mask-shaped law
    refuse(
        json!([{"area": area, "prompt": "x", "style": "invoke"}]),
        "mask-shaped",
    );
    // the per-row mechanism law
    refuse(
        json!([
            {"mask": mask, "prompt": "x", "style": "invoke"},
            {"mask": mask, "prompt": "y", "style": "stock"}
        ]),
        "per-row",
    );
    // the family law: invoke on any family OUTSIDE the three admitted ports refuses
    for family in ["flux2", "qwen-image-2.1"] {
        let mut i = intent();
        i["family"] = json!(family);
        i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke"}]);
        let err = compile(&i).unwrap_err();
        assert!(
            err.contains("anima, krea-2 and sdxl families only"),
            "{family}: refusal {err:?} names the law"
        );
    }
    // a row that names no family cannot prove one — it refuses too
    let mut i = intent();
    i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke"}]);
    assert!(compile(&i)
        .unwrap_err()
        .contains("anima, krea-2 and sdxl families only"));
    // the clipType fallback cannot prove a family either
    let mut i = intent();
    i["diffusion"] = json!({"textEncoder": "clip.safetensors", "clipType": "stable_diffusion", "vae": "vae.safetensors"});
    i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke"}]);
    assert!(compile(&i)
        .unwrap_err()
        .contains("anima, krea-2 and sdxl families only"));
    // the admitted selections: each family emits ITS OWN port node, from the explicit
    // family stamp and from the diffusion.family seat alike
    for (family, node) in [
        ("anima", "DaSiWaRegionalAnimaPrompting"),
        ("krea-2", "DaSiWaRegionalKrea2Prompting"),
        ("sdxl", "DaSiWaRegionalSdxlPrompting"),
    ] {
        let mut i = intent();
        i["family"] = json!(family);
        i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke"}]);
        let g = compile(&i)
            .unwrap_or_else(|err| panic!("{family}: the family admits the invoke arm: {err}"));
        assert_eq!(
            g["RN0"]["class_type"], node,
            "{family}: the row emits its own port node"
        );
        let mut i = intent();
        i["diffusion"] = json!({"textEncoder": "clip.safetensors", "clipType": "stable_diffusion",
            "vae": "vae.safetensors", "family": family});
        i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke"}]);
        let g = compile(&i).unwrap_or_else(|err| {
            panic!("{family} seat: the diffusion.family seat admits too: {err}")
        });
        assert_eq!(
            g["RN0"]["class_type"], node,
            "{family}: the diffusion.family seat emits the same node"
        );
    }
    // "stock" is the unchanged default: a stock row on any family compiles the Set chain.
    let mut i = intent();
    i["regions"] = json!([{"area": area, "prompt": "x", "style": "stock"}]);
    let g = compile(&i).expect("style stock keeps the stage-1 compile");
    assert_eq!(g["RG0"]["class_type"], "ConditioningSetAreaPercentage");
    assert!(g.get("RN0").is_none());
}

/// PR13 stage 2 leg B — the MEASURED invoke weight cap: the invoke arm rides the LLM
/// adapter's output scaling (t5xxl_weights); above 2.0 the scaled region conditioning
/// pushes the model's fp16 activations past the overflow ceiling mid-denoise and the
/// row renders BLACK (measured: 2.5 black at step 2, 3.0 black at two seeds; 1.0/1.5/2.0
/// clean at BOTH 512x512/8 steps and the 1536x1024/30-step house canvas). The refusal
/// names the measurement and the fix (style "stock" for stronger blending); the stock
/// style has NO such limit (output-blend semantics, measured fine at 3.0 — the 0..=10
/// range law stands). The cap is invoke-only and never a silent clamp.
#[test]
fn regions_invoke_style_caps_weight_at_the_measured_ceiling() {
    let mask = "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png";
    let refuse = |weight: Value| {
        let mut i = intent();
        i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke", "weight": weight}]);
        let err = compile(&i).unwrap_err();
        assert!(
            err.contains("caps weight at 2.0"),
            "refusal {err:?} must name the cap"
        );
        assert!(
            err.contains("renders black"),
            "refusal {err:?} must name the measurement"
        );
        assert!(
            err.contains("style \"stock\""),
            "refusal {err:?} must name the fix"
        );
    };
    // the measured band refuses: 2.01 (just over), 3.0 (the measured black), 10 (the range cap)
    refuse(json!(2.01));
    refuse(json!(3.0));
    refuse(json!(10));
    // the boundary itself is admitted, and the floor stays 0
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke", "weight": 2.0}]);
    let g = compile(&i).expect("weight 2.0 is the measured ceiling - admitted");
    assert_eq!(g["RN0"]["inputs"]["strength_1"], json!(2.0));
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke", "weight": 0}]);
    compile(&i).expect("the weight floor stays 0");
    // the cap is INVOKE-ONLY: stock weight 10 still compiles (output-blend semantics)
    let area = json!({"x": 0, "y": 0, "width": 0.5, "height": 0.5});
    let mut i = intent();
    i["regions"] = json!([{"area": area, "prompt": "x", "style": "stock", "weight": 10}]);
    let g = compile(&i).expect("style stock keeps the 0..=10 range");
    assert_eq!(g["RG0"]["class_type"], "ConditioningSetAreaPercentage");
    // ...and an absent style rides the stock arm with the same exemption
    let mut i = intent();
    i["regions"] = json!([{"area": area, "prompt": "x", "weight": 10}]);
    compile(&i).expect("an absent style is stock: weight 10 rides");
}

/// Red-team C1 — the invoke weight cap is ROW-LEVEL: the row mechanism routes EVERY
/// entry through the invoke arm when ANY entry says "invoke", so an UNSTYPED entry's
/// weight over the cap must refuse BY NAME (it used to slip past the per-entry wall,
/// ride the invoke arm and render black). The same row with every weight at or under
/// the cap compiles.
#[test]
fn regions_invoke_cap_is_row_level_unstyled_entries_refuse() {
    let mask = "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png";
    // [{invoke}, {unstyled weight 5}] refuses, naming the entry and the cap
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke"},
                          {"mask": mask, "prompt": "y", "weight": 5}]);
    let err = compile(&i).unwrap_err();
    assert!(
        err.contains("regions[1].weight"),
        "refusal {err:?} must name the entry"
    );
    assert!(
        err.contains("caps weight at 2.0"),
        "refusal {err:?} must name the cap"
    );
    assert!(
        err.contains("renders black"),
        "refusal {err:?} must name the measurement"
    );
    // an unstyled weight AT the ceiling is admitted beside the invoke entry
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([{"mask": mask, "prompt": "x", "style": "invoke"},
                          {"mask": mask, "prompt": "y", "weight": 2.0}]);
    compile(&i).expect("an invoke row with every weight <= the cap compiles");
    // a row with NO invoke entry keeps the stock exemption (weight 10 rides)
    let mut i = intent();
    i["regions"] = json!([{"area": json!({"x": 0, "y": 0, "width": 0.5, "height": 0.5}),
                           "prompt": "x", "weight": 10}]);
    compile(&i).expect("a stock row keeps the 0..=10 range");
}

/// PR13 stage 2 leg A red-team — the invoke arm's refine walls, compile-side (the door's
/// twins): invoke regional masking is FULL-FRAME and the ported token grid derives from the
/// mask's aspect, so a refine that tiles the frame or changes the canvas aspect misaligns the
/// mask layout silently. Compile refuses by name — the queue door answers first, this is the
/// defense-in-depth mirror for rows that bypass the door. The tiled wall answers BEFORE the
/// temporal wall (anima IS temporal-latent; the row's own style choice is the law it violated).
#[test]
fn regions_invoke_style_refine_walls_refuse_by_name() {
    let mask = "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png";
    let invoke = json!([{"mask": mask, "prompt": "x", "style": "invoke"}]);
    // (1) invoke + tiled refine: the invoke law, named before the temporal law.
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = invoke.clone();
    i["refine"] = json!({"width": 512, "height": 512, "denoise": 0.4,
        "tiled": {"tileWidth": 256, "tileHeight": 256, "overlap": 32}});
    let err = compile(&i).unwrap_err();
    assert!(err.contains("full-frame"), "{err}");
    assert!(
        !err.contains("temporal"),
        "the invoke law answers first: {err}"
    );
    // The wall keys off the row's STYLE, not the family (the door's twin): a non-anima
    // invoke row with a tiled refine gets the mechanism law, not the family law.
    let mut i = intent();
    i["family"] = json!("sdxl");
    i["regions"] = invoke.clone();
    i["refine"] = json!({"width": 512, "height": 512, "denoise": 0.4,
        "tiled": {"tileWidth": 256, "tileHeight": 256, "overlap": 32}});
    assert!(compile(&i).unwrap_err().contains("full-frame"));
    // (2) invoke + an aspect-changing refine (the intent's canvas is 512x768, 2:3; the
    // transposed 768x512 refine is 3:4): refuses, naming both canvases.
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = invoke.clone();
    i["refine"] = json!({"width": 768, "height": 512, "denoise": 0.4});
    let err = compile(&i).unwrap_err();
    assert!(err.contains("aspect"), "{err}");
    assert!(err.contains("512x768") && err.contains("768x512"), "{err}");
    // A same-aspect refine is admitted (the fallback's pair class holds).
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = invoke;
    i["refine"] = json!({"width": 512, "height": 768, "denoise": 0.4});
    compile(&i).expect("a same-aspect refine keeps the canvas aspect");
    // The stock arm is untouched: anima stock + tiled still hits the temporal wall, and
    // stock + an aspect-changing refine is not that law.
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([{"mask": mask, "prompt": "x"}]);
    i["refine"] = json!({"width": 512, "height": 512, "denoise": 0.4,
        "tiled": {"tileWidth": 256, "tileHeight": 256, "overlap": 32}});
    assert!(compile(&i)
        .unwrap_err()
        .contains("temporal latent families"));
    let mut i = intent();
    i["family"] = json!("anima");
    i["regions"] = json!([{"mask": mask, "prompt": "x"}]);
    i["refine"] = json!({"width": 768, "height": 512, "denoise": 0.4});
    compile(&i).expect("the aspect wall is invoke-only");
}

/// An area locator on a temporal-latent family. The stock ConditioningSetAreaPercentage stores a
/// 4-value percentage tuple the 5-D latent's 3-dim area resolution cannot index (measured live:
/// every anima/krea-2 area row died in the sampler). Its video twin stores six values. A mask of the
/// box rendered, but wrongly: whole subjects drawn over the canvas and cut at the box (0.4.32). Keyed
/// off the recipe's temporal flag through the compiler's OWN chain, never family names.
#[test]
fn area_regions_on_temporal_latent_families_use_the_video_area_node() {
    let area = json!({"x": 0.5, "y": 0, "width": 0.5, "height": 0.25});
    let split = |clip: &str| json!({"textEncoder": "clip.safetensors", "clipType": clip, "vae": "vae.safetensors"});
    let mut temporal = Vec::new();
    for (family, clip) in [("anima", "stable_diffusion"), ("krea-2", "krea2")] {
        // The explicit family id (over a conflicting diffusion hint) and the diffusion block itself.
        let mut i = intent();
        i["diffusion"] = split(clip);
        i["family"] = json!(family);
        i["diffusion"]["family"] = json!("sdxl");
        temporal.push(i);
        let mut i = intent();
        i["diffusion"] = split(clip);
        i["diffusion"]["family"] = json!(family);
        temporal.push(i);
    }
    let mut i = intent();
    i["diffusion"] = split("krea2");
    temporal.push(i);
    for mut i in temporal {
        // Beside a painted mask, which keeps its loader.
        i["regions"] = json!([
            {"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "x"},
            {"area": area, "prompt": "y", "weight": 2}]);
        let g = compile(&i).unwrap();
        assert_eq!(g["RM0"]["class_type"], "LoadImageMask");
        assert_eq!(
            g["RG1"],
            json!({"class_type":"ConditioningSetAreaPercentageVideo","inputs":{"conditioning":["RX1",0],"width":0.5,"height":0.25,"temporal":1,"x":0.5,"y":0,"z":0,"strength":2}})
        );
        assert!(g.get("RM1").is_none());
        assert_eq!(g["5"]["inputs"]["positive"], json!(["RY1", 0]));
    }
    // A named non-temporal family over a temporal diffusion hint, and a non-temporal clipType.
    let mut named = intent();
    named["family"] = json!("sdxl");
    named["diffusion"] = split("stable_diffusion");
    named["diffusion"]["family"] = json!("anima");
    let mut clip = intent();
    clip["diffusion"] = split("qwen_image");
    for mut i in [named, clip] {
        i["regions"] = json!([{"area": area, "prompt": "x"}]);
        let g = compile(&i).unwrap();
        assert_eq!(g["RG0"]["class_type"], "ConditioningSetAreaPercentage");
    }
}

/// The Dial Rack on MOSS-Image and Krea 2: one node after the last LoRA and before every other
/// patch, in every image mode; nothing without an active row; the dial file is a prepare
/// requirement like a LoRA; no time curves; no other image family.
#[test]
fn image_dials_ride_the_moss_and_krea_model_chain() {
    for (family, clip) in [("moss-image", "moss_image"), ("krea-2", "krea2")] {
        for mode in ["t2i", "i2i", "inpaint", "reference", "refine"] {
            let mut i = qwen_intent();
            i["diffusion"]["clipType"] = json!(clip);
            i["diffusion"]["family"] = json!(family);
            i["family"] = json!(family);
            i["loras"] = json!([{"name": "a.safetensors", "strength": 1}]);
            if mode == "reference" {
                i["nativeImageReference"]["method"] = json!(family);
            } else {
                i.as_object_mut().unwrap().remove("nativeImageReference");
            }
            if mode == "i2i" || mode == "inpaint" {
                i["inputImage"] = json!("first.png");
                i["denoise"] = json!(0.4);
            }
            if mode == "inpaint" {
                i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
            }
            if mode == "refine" {
                i["refine"] = json!({"width":1024,"height":1536,"denoise":0.4});
            }
            let plain = compile(&i).unwrap();
            i["dials"] = json!([{"dial":"dials/off.safetensors","strength":4,"on":false},{"dial":"dials/zero.safetensors","strength":0}]);
            assert_eq!(compile(&i).unwrap(), plain, "{family} {mode}");
            i["dials"] = json!([{"dial":"dials/b.safetensors","strength":4},{"dial":"dials/off.safetensors","strength":4,"on":false},{"dial":"dials/a.safetensors","strength":-1.5}]);
            let mut g = compile(&i).unwrap();
            assert_eq!(
                g["DR"],
                json!({"class_type":"MAIDialRack","inputs":{"model":["L1",0],"rack":r#"[{"dial":"dials/b.safetensors","strength":4},{"dial":"dials/a.safetensors","strength":-1.5}]"#}})
            );
            // The rack is the only difference: every link to the last LoRA's model now takes it.
            g.as_object_mut().unwrap().remove("DR");
            let mut unracked = g.clone();
            for node in unracked.as_object_mut().unwrap().values_mut() {
                if node["inputs"].get("model") == Some(&json!(["DR", 0])) {
                    node["inputs"]["model"] = json!(["L1", 0]);
                }
            }
            assert_ne!(g, plain);
            assert_eq!(unracked, plain, "{family} {mode}");
            assert_eq!(
                crate::jobs_video::dial_files(&i),
                ["dials/b.safetensors", "dials/a.safetensors"]
            );
            i["dials"] = json!([{"dial":"dials/b.safetensors","strength":4,"time":{"type":"keys","points":[[0,0],[1,1]],"unit":"seconds"}}]);
            assert!(compile(&i).unwrap_err().contains("clip clock"));
        }
    }
    let mut i = intent();
    i["family"] = json!("sdxl");
    i["dials"] = json!([{"dial":"dials/b.safetensors","strength":4}]);
    assert!(compile(&i)
        .unwrap_err()
        .contains("MOSS-Image and Krea 2 image families"));
}

#[tokio::test]
async fn image_dials_need_the_rack_node_and_the_dial_file_on_the_backend() {
    for missing in ["", "MAIDialRack", "file"] {
        let mut info = nodes();
        info["UNETLoader"] = json!({"input":{"required":{"unet_name":[["sd/model.safetensors"]]}}});
        info["CLIPLoader"] =
            json!({"input":{"required":{"clip_name":[["qwen.safetensors"]],"type":[["krea2"]]}}});
        info["VAELoader"] = json!({"input":{"required":{"vae_name":[["qwen-vae.safetensors"]]}}});
        info["MAIDialRack"] = json!({"input":{},"output":["MODEL"]});
        info["LoraLoader"] = json!({"input":{"required":{"lora_name":[["dials/a.safetensors"]]}}});
        match missing {
            "file" => info["LoraLoader"]["input"]["required"]["lora_name"][0] = json!([]),
            "" => {}
            node => {
                info.as_object_mut().unwrap().remove(node);
            }
        }
        let (base, task) = server(move |_, _| (200, info.to_string())).await;
        let mut i = qwen_intent();
        i.as_object_mut().unwrap().remove("nativeImageReference");
        i["diffusion"]["clipType"] = json!("krea2");
        i["diffusion"]["family"] = json!("krea-2");
        i["family"] = json!("krea-2");
        i["dials"] = json!([{"dial":"dials/a.safetensors","strength":-2}]);
        let result = Jobs::default().prepare(base, i).await;
        assert_eq!(result.is_ok(), missing.is_empty(), "{missing}: {result:?}");
        if let Err(error) = result {
            assert!(
                error.contains(if missing == "file" {
                    "dials/a.safetensors"
                } else {
                    missing
                }),
                "{error}"
            );
        }
        task.abort();
    }
}

/// The H3 law: an H3 row carrying regions refuses by name BEFORE any graph is built — the
/// H3 arms route conditioning through their own nodes, where a region mask is a silent no-op.
#[test]
fn regions_refuse_the_h3_arms_by_name() {
    let mut i = h3_still_intent();
    i["regions"] = json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]);
    let err = compile(&i).unwrap_err();
    assert!(err.contains("regions"), "names the key: {err}");
    assert!(err.contains("H3"), "names the law: {err}");
    // A row WITHOUT regions still compiles (the wall refuses the pair, not the key alone).
    let plain = h3_still_intent();
    compile(&plain).expect("the H3 row without regions compiles");
}

/// THE ORIGIN LAW (orchestrator ruling): the regions arm runs after the ReVision walk and
/// before the refine clone, and the nativeImageReference walk (which runs AFTER the regions
/// arm) still re-homes the BASE entry's own ["2",0] conditioning input — a row with
/// nativeImageReference + regions keeps its QI anchor AND gets the region chain. The region
/// encodes themselves carry the row's clip chain and the QI walk never touches them.
#[test]
fn the_origin_law_a_native_reference_row_keeps_its_qi_anchor_and_its_regions() {
    let mut i = qwen_intent();
    i["diffusion"]["clipType"] = json!("krea2");
    i["nativeImageReference"] = json!({"method": "krea-2", "images": ["deas-inputs/ref.png"]});
    // The area/temporal wall refuses an area locator on a temporal-latent family (krea2
    // resolves through the clipType chain), so the origin-law slice rides the MASK
    // locator — the form measured working on the temporal families; the anchor law is
    // locator-agnostic. The mixed-locator shape keeps its parity pins on the
    // non-temporal rows (the revision differential slice).
    i["regions"] = json!([
        {"mask": "deas-masks/2f4d9a1e-1c2b-4d3e-8f5a-6b7c8d9e0f11.png", "prompt": "left half"},
        {"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "painted region"}
    ]);
    let g = compile(&i).unwrap();
    // The QI arm ran: nodes 2/3 are gone, every surviving ["2",0] link now points at QI.
    assert_eq!(g["QI"]["class_type"], "DEAS_ImagePromptEncode");
    assert!(g.get("2").is_none() && g.get("3").is_none());
    // The region encodes keep the row's clip chain (the QI walk re-homes ["2",0]/["3",0]/
    // ["4",0] links ONLY — a clip link to "C" is never one of them).
    assert_eq!(
        g["RX0"],
        json!({"class_type":"CLIPTextEncode","inputs":{"text":"left half","clip":["C",0]}})
    );
    assert_eq!(g["RX1"]["inputs"]["clip"], json!(["C", 0]));
    assert_eq!(g["RG0"]["inputs"]["conditioning"], json!(["RX0", 0]));
    assert_eq!(g["RG1"]["inputs"]["conditioning"], json!(["RX1", 0]));
    assert_eq!(g["RG1"]["inputs"]["mask"], json!(["RM1", 0]));
    // The BASE entry was re-homed by the QI walk (this arm's re-home walk touches `positive`
    // links ONLY): the base is the QI-encoded positive, and the regions fold on top of it.
    assert_eq!(g["RY0"]["inputs"]["conditioning_1"], json!(["QI", 0]));
    assert_eq!(g["RY1"]["inputs"]["conditioning_1"], json!(["RY0", 0]));
    // And the sampler's positive follows the combined head (re-homed BEFORE the QI walk ran,
    // so the QI walk left it alone).
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY1", 0]));
    // The QI node's own prompt input still carries the row's positive text.
    assert_eq!(g["QI"]["inputs"]["prompt"], json!(i["positivePrompt"]));
}

/// THE ORIGIN LAW, second property: the refine clone inherits the combined head — `RG` (the
/// tiled sigmas-path guider clone) and `R5` (the plain-path clone of node "5") both sample
/// the regions, so the second pass applies the regions like the first.
#[test]
fn the_origin_law_the_refine_pass_inherits_the_region_chain() {
    // Sigmas path: the refine pass gets its own guider (the G clone, "RG").
    let mut i = intent();
    i["steps"] = json!(2);
    i["sigmas"] = json!([1, 0.5, 0]);
    i["refine"] = json!({"width": 512, "height": 768, "denoise": 0.5, "sigmas": [0.5, 0],
        "tiled": {"tileWidth": 512, "tileHeight": 768, "overlap": 64}});
    i["regions"] = json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]);
    let g = compile(&i).unwrap();
    assert_eq!(
        g["G"]["inputs"]["positive"],
        json!(["RY0", 0]),
        "the first pass samples the combined head"
    );
    assert_eq!(
        g["RG"]["inputs"]["positive"],
        json!(["RY0", 0]),
        "the refine guider clone inherited the head"
    );
    assert_eq!(g["R5"]["inputs"]["guider"], json!(["RG", 0]));
    assert_eq!(
        g["RY0"]["inputs"]["conditioning_1"],
        json!(["2", 0]),
        "the base entry is still node 2's output, untouched"
    );
    // Plain path: the refine pass clones node "5" itself.
    let mut plain = intent();
    plain["refine"] = json!({"width": 512, "height": 768, "denoise": 0.5});
    plain["regions"] =
        json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "x"}]);
    let g = compile(&plain).unwrap();
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY0", 0]));
    assert_eq!(
        g["R5"]["inputs"]["positive"],
        json!(["RY0", 0]),
        "the refine sampler clone inherited the head"
    );
}

/// The anchor law: with a ReVision blend the BASE entry is the unCLIP head (the anchor the
/// ReVision walk left), so the regions blend onto the reference blend instead of orphaning
/// either leg — refusing beats dropping, in every direction.
#[test]
fn regions_blend_onto_the_revision_head_without_orphaning_either_leg() {
    let mut i = intent();
    i["imageReference"] = json!({"visionModel": "clip-vit.safetensors",
        "images": [{"image": "deas-inputs/ref.png", "strength": 0.5}]});
    i["regions"] = json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]);
    let g = compile(&i).unwrap();
    assert_eq!(
        g["UC0"]["inputs"]["conditioning"],
        json!(["2", 0]),
        "the ReVision chain is untouched"
    );
    assert_eq!(
        g["RY0"]["inputs"]["conditioning_1"],
        json!(["UC0", 0]),
        "the base entry is the ReVision head"
    );
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY0", 0]));
}

/// The sigma-schedule anchor: a sigmas row's positive link lives on the CFGGuider ("G"), and
/// the regions re-home it exactly as they re-home the KSampler's.
#[test]
fn regions_rehome_the_sigmas_guider_anchor() {
    let mut i = intent();
    i["steps"] = json!(2);
    i["sigmas"] = json!([1, 0.5, 0]);
    i["regions"] =
        json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png", "prompt": "x"}]);
    let g = compile(&i).unwrap();
    assert_eq!(g["5"]["class_type"], "SamplerCustomAdvanced");
    assert_eq!(g["G"]["inputs"]["positive"], json!(["RY0", 0]));
    assert_eq!(g["RG0"]["inputs"]["mask"], json!(["RM0", 0]));
    assert_eq!(g["RM0"]["inputs"]["channel"], "red");
}

/// The sigmaNode-family anchor (PR13 stage 1 N8): a family-declared scheduler
/// (Flux2Scheduler) puts the positive link on the CFGGuider exactly like an explicit sigma
/// schedule, and the regions re-home it the same way — the base entry stays node "2"'s
/// untouched output.
#[test]
fn regions_rehome_the_sigma_node_family_anchor() {
    let mut i = intent();
    i["checkpoint"] = json!("flux-2-klein-base-4b-fp8.safetensors");
    i["diffusion"] = json!({"textEncoder": "qwen_3_4b.safetensors", "clipType": "flux2",
        "vae": "flux2-vae.safetensors", "family": "flux2"});
    i["regions"] = json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]);
    let g = compile(&i).expect("the flux2 sigmaNode row compiles");
    assert_eq!(g["5"]["class_type"], "SamplerCustomAdvanced");
    assert_eq!(g["Z"]["class_type"], "Flux2Scheduler");
    assert_eq!(g["G"]["inputs"]["positive"], json!(["RY0", 0]));
    assert_eq!(
        g["RY0"]["inputs"]["conditioning_1"],
        json!(["2", 0]),
        "the base entry is untouched"
    );
    assert_eq!(g["RX0"]["class_type"], "CLIPTextEncode");
    assert_eq!(g["RX0"]["inputs"]["clip"], json!(["C", 0]));
}

/// M3 (one-order parity): the regions arm sits AFTER the inputImage/inpaint arm in BOTH
/// compilers — an inpaint-form row (inputMask, unresized) carrying regions compiles with
/// both legs: the noise-mask chain (W/X/Y) and the region chain (RX/RG/RM/RY), the regions
/// re-homing the positive exactly as on a plain row.
#[test]
fn regions_compose_with_the_inpaint_legs_after_the_input_image_arm() {
    let mut i = intent();
    i["inputImage"] = json!("first.png");
    i["denoise"] = json!(0.4);
    i["inputMask"] = json!("deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png");
    i["regions"] = json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]);
    let g = compile(&i).unwrap();
    // The inpaint legs built as usual...
    assert_eq!(g["W"]["class_type"], "LoadImageMask");
    assert_eq!(g["X"]["class_type"], "SetLatentNoiseMask");
    assert_eq!(g["5"]["inputs"]["latent_image"], json!(["X", 0]));
    // ...and the regions chain on top of them, base entry untouched.
    assert_eq!(g["RY0"]["inputs"]["conditioning_1"], json!(["2", 0]));
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY0", 0]));
}

/// Regions compose with the wildcard leg (node "2" keeps its text input; the positive link
/// is untouched by the wildcard arm, so the regions re-home it as usual — and the region
/// encodes carry LITERAL prompt text: the wildcard leg expands the global prompts only).
#[test]
fn regions_compose_with_the_wildcard_leg() {
    let mut i = intent();
    i["wildcard"] = json!({"style": "Booru", "seed": 7, "reroll": 3, "token_budget": 200,
        "auto_reroll": true, "selection_state": {}});
    i["regions"] = json!([{"area": {"x": 0, "y": 0, "width": 0.5, "height": 0.5}, "prompt": "x"}]);
    let g = compile(&i).unwrap();
    assert_eq!(g["2"]["inputs"]["text"], json!(["WP", 0]));
    assert_eq!(
        g["RX0"]["inputs"]["text"],
        json!("x"),
        "the region prompt stays literal"
    );
    assert_eq!(
        g["RX0"]["inputs"]["clip"], g["2"]["inputs"]["clip"],
        "the region encode follows the base encode's clip source"
    );
    assert_eq!(g["RY0"]["inputs"]["conditioning_1"], json!(["2", 0]));
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY0", 0]));
}

/// Regions never touch the zero-negative family: the H3-image conditioning node carries the
/// prompt, the family's zero-out negative keeps its ["2",0] conditioning input, and the
/// combined head splices onto the positive output like any other image family.
#[test]
fn regions_leave_the_zero_negative_family_untouched() {
    let mut i = intent();
    i["checkpoint"] = json!("minimax_h3_image_pruned_bf16.safetensors");
    i["family"] = json!("minimax-h3-image");
    i["diffusion"] = json!({"textEncoder":"te.safetensors","clipType":"minimax",
        "vae":"v.safetensors","family":"minimax-h3-image"});
    i["regions"] = json!([{"mask": "deas-masks/3f2b1c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d.png",
        "prompt": "x"}]);
    let g = compile(&i).unwrap();
    assert_eq!(g["2"]["class_type"], json!("MiniMaxH3ImageConditioning"));
    assert_eq!(
        g["3"]["class_type"],
        json!("ConditioningZeroOut"),
        "the family negative stays the zero-out"
    );
    assert_eq!(
        g["3"]["inputs"]["conditioning"],
        json!(["2", 0]),
        "the zero-out rides the untouched positive encoder output"
    );
    assert_eq!(
        g["RX0"]["inputs"]["clip"], g["2"]["inputs"]["clip"],
        "the region encode follows the base encode's clip source"
    );
    assert_eq!(g["RY0"]["inputs"]["conditioning_1"], json!(["2", 0]));
    assert_eq!(g["5"]["inputs"]["positive"], json!(["RY0", 0]));
    assert_eq!(g["5"]["inputs"]["negative"], json!(["3", 0]));
}

#[test]
fn the_canvas_floor_eight_and_the_header_dims_and_the_input_canvas_wall() {
    // The compile numeric table admits the latent-grid floor and refuses below it.
    let mut i = intent();
    i["width"] = json!(8);
    i["height"] = json!(8);
    compile(&i).expect("8x8 compiles through the numeric table");
    i["width"] = json!(57);
    assert!(
        compile(&i).unwrap_err().contains("width"),
        "57 is off the 8-grid"
    );

    // The shared header parse: PNG IHDR, VP8X, VP8 (lossy) and no-ops.
    let png = |w: u32, h: u32| {
        let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b
    };
    assert_eq!(
        image_header_dims(&png(10_000, 10_000)),
        Some((10_000, 10_000))
    );
    assert_eq!(image_header_dims(&png(8, 8)), Some((8, 8)));
    // A header cut before the IHDR dims land carries no dims: the parse answers None,
    // it never indexes past the bytes that are actually there.
    for cut in [0usize, 8, 12, 16, 19, 20, 23] {
        assert_eq!(
            image_header_dims(&png(8, 8)[..cut]),
            None,
            "a {cut}-byte PNG head has no dims"
        );
    }
    let mut vp8x = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
    vp8x.extend_from_slice(&10u32.to_le_bytes());
    vp8x.push(0);
    vp8x.extend_from_slice(&[0, 0, 0]);
    vp8x.extend_from_slice(&[99, 0, 0]);
    vp8x.extend_from_slice(&[7, 3, 0]);
    assert_eq!(
        image_header_dims(&vp8x),
        Some((100, 776)),
        "the 24-bit LE codes are minus-one"
    );

    // The i2i wall at the compile/prepare boundary: a placed oversized input is
    // refused naming its dims; a legal one, an absent file and the bracketed
    // `[output]` form all pass the wall (other laws own those).
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("deas-inputs")).unwrap();
    std::fs::write(root.path().join("deas-inputs/big.png"), png(10_000, 10_000)).unwrap();
    std::fs::write(root.path().join("deas-inputs/ok.png"), png(1024, 768)).unwrap();
    let mut i2i = intent();
    i2i["inputImage"] = json!("deas-inputs/big.png");
    i2i["denoise"] = json!(0.6);
    let problem = check_input_canvas(Some(root.path()), &i2i).expect_err("the input IS the canvas");
    assert!(problem.contains("10000x10000"), "{problem}");
    assert!(problem.contains("Invalid inputImage canvas"), "{problem}");
    i2i["inputImage"] = json!("deas-inputs/ok.png");
    check_input_canvas(Some(root.path()), &i2i).expect("a legal placed input passes");
    // ComfyUI crops the pixels over the grid, so a photo of any size runs.
    std::fs::write(root.path().join("deas-inputs/photo.png"), png(1083, 1350)).unwrap();
    i2i["inputImage"] = json!("deas-inputs/photo.png");
    check_input_canvas(Some(root.path()), &i2i).expect("sides not divisible by 8 are cropped");
    std::fs::write(root.path().join("deas-inputs/tiny.png"), png(7, 64)).unwrap();
    i2i["inputImage"] = json!("deas-inputs/tiny.png");
    check_input_canvas(Some(root.path()), &i2i).expect_err("nothing is left of a 7 pixel side");
    i2i["inputImage"] = json!("deas-inputs/absent.png");
    check_input_canvas(Some(root.path()), &i2i).expect("the existence law owns an absent file");
    i2i["inputImage"] = json!("out.png [output]");
    check_input_canvas(Some(root.path()), &i2i).expect("bracketed sources sit outside the root");
    check_input_canvas(None, &json!({"inputImage": "deas-inputs/big.png"}))
        .expect("no root: the wall is inert");
}

#[test]
fn the_family_grid_refuses_an_off_grid_canvas_and_names_the_family_grid() {
    // PLAN D-15: the generic wall aligns an edge to one latent cell (8); the FAMILY
    // plugin names the grid that model's latents actually sit on. Both must hold, and
    // the refusal says which grid refused — an invisible 16 would be undiagnosable.
    let mut anima = intent();
    anima["width"] = json!(24);
    anima["height"] = json!(24);
    anima["diffusion"] = json!({
        "family": "anima",
        "textEncoder": "clip.safetensors",
        "clipType": "stable_diffusion",
        "vae": "vae.safetensors"
    });
    let problem = compile(&anima).unwrap_err();
    assert!(problem.contains("Invalid width 24"), "{problem}");
    assert!(
        problem.contains("anima pictures sit on a 16-pixel canvas grid"),
        "{problem}"
    );

    // On the grid: the same shape compiles, so the law refuses the edge and not the run.
    anima["width"] = json!(512);
    anima["height"] = json!(768);
    compile(&anima).expect("512x768 sits on anima's 16-grid");

    // The second-pass canvas obeys the same grid (the refine pass renders its own latent).
    anima["refine"] = json!({"width": 1000, "height": 1024, "denoise": 0.4});
    let problem = compile(&anima).unwrap_err();
    assert!(problem.contains("Invalid refine.width 1000"), "{problem}");
    anima["refine"] = json!({"width": 1024, "height": 1536, "denoise": 0.4});
    compile(&anima).expect("a refine canvas on the grid compiles");

    // An explicit input resize names the dims VAEEncode will encode: same law. The
    // resize + pad pair must match the output dims (the stock crop law), so the off-grid
    // edge rides a canvas that is itself on the grid — the resize arm has to be the one
    // that refuses.
    anima.as_object_mut().unwrap().remove("refine");
    anima["width"] = json!(1024);
    anima["height"] = json!(1536);
    anima["inputImage"] = json!("deas-inputs/pic.png");
    anima["denoise"] = json!(0.6);
    anima["inputResize"] = json!({
        "width": 1000,
        "height": 1536,
        "crop": "disabled",
        "pad": {"left": 16, "right": 8, "top": 0, "bottom": 0}
    });
    let problem = compile(&anima).unwrap_err();
    assert!(
        problem.contains("Invalid inputResize.width 1000"),
        "{problem}"
    );

    // An inpaint crop target is a canvas too.
    anima.as_object_mut().unwrap().remove("inputResize");
    anima["inputMask"] = json!("deas-masks/2f1c6a1e-1a2b-3c4d-5e6f-778899aabbcc.png");
    anima["inpaintCrop"] = json!({
        "x": 0,
        "y": 0,
        "width": 512,
        "height": 512,
        "targetWidth": 1000,
        "targetHeight": 1024
    });
    let problem = compile(&anima).unwrap_err();
    assert!(
        problem.contains("Invalid inpaintCrop.targetWidth 1000"),
        "{problem}"
    );

    // Beside a crop the pair is the source picture's own size: sampled at the target, saved at any size.
    for (w, h) in [(1920, 1080), (1365, 767)] {
        let (tw, th) = (u64::next_multiple_of(w, 16), u64::next_multiple_of(h, 16));
        anima["width"] = json!(w);
        anima["height"] = json!(h);
        anima["inpaintCrop"] =
            json!({"x":0,"y":0,"width":w,"height":h,"targetWidth":tw,"targetHeight":th});
        let g = compile(&anima).unwrap();
        assert_eq!(g["9"]["inputs"]["pixels"], json!(["IS", 0]));
        assert_eq!(g["IS"]["inputs"]["width"], tw);
        assert_eq!(g["IS"]["inputs"]["height"], th);
        assert_eq!(g["IR"]["inputs"]["width"], w);
        assert_eq!(g["IR"]["inputs"]["height"], h);
        assert_eq!(g["Y"]["inputs"]["destination"], json!(["8", 0]));
        assert_eq!(g["7"]["inputs"]["images"], json!(["Y", 0]));
    }
    anima.as_object_mut().unwrap().remove("inpaintCrop");
    compile(&anima).expect_err("without a crop the picture is the canvas");

    // SDXL's grid is 64: a size that clears %8 and even %16 is still off its buckets.
    let mut xl = intent();
    xl["family"] = json!("sdxl");
    xl["width"] = json!(1000);
    compile(&xl).expect_err("1000 is not a 64-multiple");
    xl["width"] = json!(1024);
    compile(&xl).expect("1024x768 is SDXL's own default grid");

    // An 8-grid family keeps the low canvas the resolution ruling opened (PLAN: the
    // family grid, not a generic 64, is what bounds an edge).
    let mut sd15 = intent();
    sd15["family"] = json!("sd15");
    sd15["width"] = json!(56);
    sd15["height"] = json!(56);
    compile(&sd15).expect("56x56 renders on an 8-grid family");

    // No family named, or a family declaring no grid: the generic 8-cell law stays the
    // whole law. Never an invented constraint.
    let mut bare = intent();
    bare["width"] = json!(24);
    bare["height"] = json!(24);
    compile(&bare).expect("an unnamed family keeps the latent-grid floor");
}

#[test]
fn preview_only_writes_to_temp_and_lists_history_as_output() {
    let mut i = intent();
    i["previewOnly"] = json!(true);
    assert!(compile(&i).is_ok());
    for bad in [json!(false), json!("yes"), json!(1)] {
        let mut b = intent();
        b["previewOnly"] = bad;
        assert!(compile(&b).unwrap_err().contains("previewOnly"));
    }
    let plain = compile(&intent()).unwrap();
    assert!(!graph_is_preview(&plain));
    // Plain SaveImage becomes PreviewImage; the DaSiWa saver keeps its metadata with save_output off.
    let mut core = plain.clone();
    preview_saver(&mut core, &i).unwrap();
    assert_eq!(core["7"]["class_type"], "PreviewImage");
    assert_eq!(
        core["7"]["inputs"],
        json!({"images": plain["7"]["inputs"]["images"]})
    );
    assert!(graph_is_preview(&core));
    let mut meta = plain.clone();
    civitai_saver(
        &mut meta,
        &json!(["DaSiWa_MetadataConfig", "DaSiWa_MetadataImageSaver"]),
        &i,
    );
    preview_saver(&mut meta, &i).unwrap();
    assert_eq!(meta["7"]["class_type"], "DaSiWa_MetadataImageSaver");
    assert_eq!(meta["7"]["inputs"]["save_output"], false);
    assert!(graph_is_preview(&meta));
    // Without the flag nothing changes; refine needs the saver's post-save output.
    let mut untouched = plain.clone();
    preview_saver(&mut untouched, &intent()).unwrap();
    assert_eq!(untouched, plain);
    let mut refining = plain.clone();
    let mut with_refine = i.clone();
    with_refine["refine"] = json!({});
    assert!(preview_saver(&mut refining, &with_refine).is_err());
    // ComfyUI reports the files as type temp; DEAS reads them from the temp root as outputs.
    let entry = json!({"outputs":{"7":{"images":[{"filename":"DEAS_00001_.png","subfolder":"","type":"temp"}]}}});
    assert!(job_outputs(&entry, &plain).is_err());
    let listed = job_outputs(&entry, &core).unwrap();
    assert_eq!(listed[0]["type"], "output");
    assert_eq!(listed[0]["filename"], "DEAS_00001_.png");
}

/* ---------------- in-app free-after-render (owner toggle: freeOnRenderComplete) --------
The hook's law in three pins: the word OFF is silent, the word ON rides the cycle
free leg's exact two-key wire to the render's own base, and a backend that does not
acknowledge is one attempt that never panics and never retries. All three serialize
on the process-wide seam's gate and restore the shipped posture (off) before they
return, so no sibling test ever inherits an armed word. */

#[tokio::test]
async fn free_after_render_is_silent_while_the_toggle_is_off() {
    let _gate = free_on_render_test_gate();
    FREE_ON_RENDER.store(false, std::sync::atomic::Ordering::Relaxed);
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = hits.clone();
    let (base, task) = server(move |_path, _body| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        (200, "{}".to_string())
    })
    .await;
    // The production law: the job plan's base is the VALIDATED url
    // (trailing-slash path), which is what makes `join("free")` append rather than
    // replace the last path segment.
    let url = crate::validate_base_url(&base).unwrap();
    maybe_free_after_render(&url);
    // Give any wrongly-spawned attempt room to land, then hold the line: the word
    // is off, so no free request may ever reach the backend.
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "off means silent"
    );
    task.abort();
}

#[tokio::test]
async fn free_after_render_posts_the_cycle_wire_when_the_toggle_is_on() {
    let _gate = free_on_render_test_gate();
    FREE_ON_RENDER.store(true, std::sync::atomic::Ordering::Relaxed);
    let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
    let recorded = seen.clone();
    let (base, task) = server(move |path, body| {
        recorded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((path, body));
        // The stock ack shape the cycle free leg pins: HTTP 200 with an EMPTY body.
        (200, String::new())
    })
    .await;
    // The production law: the job plan's base is the VALIDATED url
    // (trailing-slash path), which is what makes `join("free")` append rather than
    // replace the last path segment.
    let url = crate::validate_base_url(&base).unwrap();
    maybe_free_after_render(&url);
    // The free is fire-and-forget: wait (bounded) for the spawned attempt to land.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let landed = seen
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len();
        if landed > 0 || tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let requests = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    assert_eq!(requests.len(), 1, "exactly one free attempt");
    let (path, body) = &requests[0];
    assert_eq!(path, "POST /comfy/free HTTP/1.1", "the free door");
    assert_eq!(
        *body,
        json!({ "unload_models": true, "free_memory": true }),
        "the cycle free leg's own two-key wire"
    );
    drop(requests);
    task.abort();
    FREE_ON_RENDER.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[tokio::test]
async fn an_unacknowledged_free_is_one_attempt_that_never_panics_or_retries() {
    let _gate = free_on_render_test_gate();
    FREE_ON_RENDER.store(true, std::sync::atomic::Ordering::Relaxed);
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = hits.clone();
    let (base, task) = server(move |_path, _body| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // A refusal and a body both miss the ack law (200 + empty): the attempt
        // still fires exactly once — the failure is a log line, never a loop.
        (500, "no".to_string())
    })
    .await;
    // The production law: the job plan's base is the VALIDATED url
    // (trailing-slash path), which is what makes `join("free")` append rather than
    // replace the last path segment.
    let url = crate::validate_base_url(&base).unwrap();
    maybe_free_after_render(&url);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let landed = hits.load(std::sync::atomic::Ordering::SeqCst);
        if landed > 0 || tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Let any wrongful retry room to arrive, then the count must still be one.
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        hits.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "one attempt, never a retry loop"
    );
    task.abort();
    FREE_ON_RENDER.store(false, std::sync::atomic::Ordering::Relaxed);
}

/* ---------------- in-app LLM cycle (owner toggles: llmCycleUnload + llmCycleReload) --------
The enforcement arm's law in two pins: the word OFF is silent (no read, no server
contact, no log line), and the word ON with an approved environment rides the chat
seam's own `free_llm` — a server that cannot report a loaded model answers
`Freed{skipped}`, so the enforcement never errors and the render proceeds. Both
serialize on the process-wide seam's gate and restore the shipped posture (off)
before they return. */

/// An approved environment over `root`: the same captured shape the backend's own
/// fixture builds — the owned tree `Approved::capture` inspects (manifests, launch
/// files, folder identities), minus the real venv — so `approved_plan` has a plan
/// to read and the capture law passes.
fn approved_fixture(root: &std::path::Path) -> crate::backend::Approved {
    let plan = crate::install::Plan {
        interrupted: None,
        unfinished: None,
        space: None,
        id: "llm-cycle-fixture".into(),
        gguf_ref: None,
        preview_ref: None,
        reopen_id: None,
        repair: None,
        request: crate::install::Request {
            storage_path: root.to_str().unwrap().into(),
            backend: crate::install::Backend::Cpu,
            remote: None,
            features: vec![],
            options: crate::install::Options::default(),
            comfy_ref: "master".into(),
            nodepack_ref: None,
            folders: None,
            takeover: false,
        },
        steps: vec![],
        warnings: vec![],
        unsupported_options: vec![],
        can_execute: true,
        hardware: None,
        torch: Some(crate::install::torch_profile::cpu()),
    };
    for name in [
        "ComfyUI",
        crate::install::VENV_BIN,
        "runtime/python",
        "home",
        "cache",
        "config",
        "tmp",
    ] {
        std::fs::create_dir_all(root.join(name)).unwrap();
    }
    std::fs::write(root.join("ComfyUI/main.py"), "fixture\n").unwrap();
    std::fs::write(root.join(crate::install::VENV_PYTHON), "fixture\n").unwrap();
    std::fs::write(root.join("venv/pyvenv.cfg"), "fixture\n").unwrap();
    std::fs::write(
        root.join("deas-plan.json"),
        serde_json::to_vec(&plan).unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("deas-install.json"),
        serde_json::to_vec(&serde_json::json!({
            "planId": plan.id,
            "backend": "cpu",
            "hardware": null,
            "torchProfile": plan.torch,
            "python": root.join(crate::install::VENV_PYTHON),
            "generationReady": false,
        }))
        .unwrap(),
    )
    .unwrap();
    crate::backend::Approved::capture(&plan).expect("the fixture environment captures")
}

/// A Job carrying the LLM root under test; nothing listens on its backend base, so the
/// reload leg sees no waiting render.
fn cycle_job(llm_root: Option<&str>) -> Job {
    Job {
        id: uuid::Uuid::new_v4().to_string(),
        plan: Plan {
            id: uuid::Uuid::new_v4().to_string(),
            base: reqwest::Url::parse("http://127.0.0.1:9/").unwrap(),
            intent: json!({}),
            graph: json!({}),
            consumed: true,
            media_root: None,
            local_models: LocalModels::default(),
        },
        client_id: uuid::Uuid::new_v4().to_string(),
        prompt_id: None,
        state: "running",
        outputs: vec![],
        history_outputs: vec![],
        transition: None,
        llm_root: llm_root.map(str::to_owned),
        error: None,
        submitting: false,
        polling: false,
        metadata: None,
        live: Arc::default(),
    }
}

#[tokio::test]
async fn llm_cycle_is_silent_while_the_toggle_is_off() {
    let _gate = free_on_render_test_gate();
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    // An approved environment over a root that holds LLM settings: with the word off
    // nothing may read the settings, touch the server or say a word about it. The
    // count is the word's own log lines — sibling tests in this binary push theirs
    // concurrently, so the raw length would race.
    let engine = crate::install::Engine::default();
    let root = tempfile::tempdir().unwrap();
    crate::install::lock(&engine.inner).approved = Some(approved_fixture(root.path()));
    std::fs::write(
        root.path().join("deas-llm.json"),
        r#"{"provider":"openai","baseUrl":"http://127.0.0.1:9"}"#,
    )
    .unwrap();
    let said = || {
        crate::logs::native_logs(0)
            .into_iter()
            .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
            .count()
    };
    let before = said();
    crate::jobs::free_llm_for_render(Some(&engine)).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(said(), before, "off means silent");
}

#[tokio::test]
async fn llm_cycle_unload_frees_the_llm_before_the_render_when_on() {
    let _gate = free_on_render_test_gate();
    let _unloaded = crate::forge::gpu_swap::UNLOADED_TEST_LOCK.lock().await;
    LLM_CYCLE_UNLOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    let engine = crate::install::Engine::default();
    let root = tempfile::tempdir().unwrap();
    crate::install::lock(&engine.inner).approved = Some(approved_fixture(root.path()));
    // The environment's own LLM settings: a Basalt-style server that reports the model
    // loaded, so the enforcement actually unloads and says the freed line — the owner's
    // studio Run path, which must free even when nothing unloaded it first. The card
    // measurement is pinned (9 GB held, then 3 GB free) so the leg's before/after
    // settle sees a release instead of the real card moving on its own.
    crate::monitoring::set_test_gpus(Some(vec![crate::monitoring::Gpu {
        index: 0,
        name: "test".into(),
        utilization: None,
        memory_used: Some(9 << 30),
        memory_total: Some(32 << 30),
        temperature: None,
        power_w: None,
        power_limit_w: None,
    }]));
    let (url, mut rx) =
        held_server(json!({"data":[{"id":"m1","status":{"value":"loaded"}}]})).await;
    std::fs::write(
        root.path().join("deas-llm.json"),
        format!(r#"{{"provider":"openai","baseUrl":"{url}"}}"#),
    )
    .unwrap();
    let before: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .collect();
    // The leg measures the card before AND after the unload and remembers the server as
    // remote when nothing came free. The static fake never moves on its own, so a watcher
    // drops the reading to 3 GB the moment the unload lands — the release the leg waits for.
    let (heads_tx, mut heads_rx) = tokio::sync::mpsc::channel(16);
    tokio::spawn(async move {
        while let Some(head) = rx.recv().await {
            if head.starts_with("POST /unload") {
                crate::monitoring::set_test_gpus(Some(vec![crate::monitoring::Gpu {
                    index: 0,
                    name: "test".into(),
                    utilization: None,
                    memory_used: Some(3 << 30),
                    memory_total: Some(32 << 30),
                    temperature: None,
                    power_w: None,
                    power_limit_w: None,
                }]));
            }
            let _ = heads_tx.send(head).await;
        }
    });
    crate::jobs::free_llm_for_render(Some(&engine)).await;
    let said: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .collect();
    let fresh: Vec<_> = said.iter().skip(before.len()).collect();
    assert_eq!(
        fresh.len(),
        1,
        "one honest line per enforcement: {:?}",
        fresh.iter().map(|e| &e.text).collect::<Vec<_>>()
    );
    assert!(
        fresh[0].text.contains("unloaded the LLM before the render"),
        "the enforcement frees: {:?}",
        fresh[0].text
    );
    let mut heads = vec![];
    while let Ok(h) = heads_rx.try_recv() {
        heads.push(h);
    }
    assert!(
        heads.iter().any(|h| h.starts_with("POST /unload")),
        "the enforcement posts /unload: {heads:?}"
    );
    crate::monitoring::set_test_gpus(None);
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
}

/// A Basalt-style LLM server for the reload leg: `POST /load` answers 200 and
/// `GET /v1/models` reports the model loaded from then on. The heads
/// ride a channel so the test can assert the wire the leg actually sent.
async fn reload_server(models: Value) -> (String, tokio::sync::mpsc::Receiver<String>) {
    served(models, false).await
}

/// The same server, but `POST /unload` answers and the card measurement falls: the
/// unload leg's before/after settle sees a release, so it never remembers the server
/// as remote. Used by the unload enforcement test.
async fn held_server(models: Value) -> (String, tokio::sync::mpsc::Receiver<String>) {
    served(models, true).await
}

async fn served(models: Value, held: bool) -> (String, tokio::sync::mpsc::Receiver<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    let mut loaded = held;
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let mut buf = vec![0; 8192];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n])
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let _ = tx.send(head.clone()).await;
            loaded |= head.starts_with("POST /load");
            let (status, body) = if head.starts_with("GET /v1/models") {
                let mut models = models.clone();
                if !loaded {
                    models["data"][0]["status"]["value"] = json!("unloaded");
                }
                ("200 OK", models.to_string())
            } else if head.starts_with("POST /load") || head.starts_with("POST /unload") {
                // The unload leg waits for GPU memory to come free (SETTLE, 12 s); the
                // held fake answers 9 GB held so the leg sees the release and does not
                // remember the server as remote.
                ("200 OK", "{}".into())
            } else {
                ("404 Not Found", "{}".into())
            };
            let _ = s
                .write_all(
                    format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    (url, rx)
}

#[tokio::test]
async fn llm_cycle_reload_loads_the_llm_back_after_the_render_when_on() {
    let _gate = free_on_render_test_gate();
    let _unloaded = crate::forge::gpu_swap::UNLOADED_TEST_LOCK.lock().await;
    crate::forge::gpu_swap::remember_unloaded(Some("m1"));
    LLM_CYCLE_UNLOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    // The reload leg waits out its 3 s grace, posts /load, reads /v1/models and says
    // the one honest line when the model is back.
    let (url, mut rx) =
        reload_server(json!({"data":[{"id":"m1","status":{"value":"loaded"}}]})).await;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("deas-llm.json"),
        format!(r#"{{"provider":"openai","baseUrl":"{url}"}}"#),
    )
    .unwrap();
    let said = || {
        crate::logs::native_logs(0)
            .into_iter()
            .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
            .count()
    };
    let before = said();
    let job = cycle_job(Some(root.path().to_str().unwrap()));
    crate::jobs::maybe_reload_llm_after_render(&job);
    // Past the leg's 3 s grace.
    tokio::time::sleep(Duration::from_secs(6)).await;
    let fresh: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .collect();
    let fresh: Vec<_> = fresh.iter().skip(before).collect();
    assert!(
        fresh
            .iter()
            .any(|e| e.text == "INFO: llm-cycle: reloaded the LLM after the render"),
        "the reload line rides the log: {:?}",
        fresh.iter().map(|e| &e.text).collect::<Vec<_>>()
    );
    let mut heads = vec![];
    while let Ok(h) = rx.try_recv() {
        heads.push(h);
    }
    assert!(
        heads.iter().any(|h| h.starts_with("POST /load")),
        "the leg posts /load: {heads:?}"
    );
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[tokio::test]
async fn llm_cycle_reload_is_silent_while_the_toggle_is_off() {
    let _gate = free_on_render_test_gate();
    LLM_CYCLE_UNLOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    let (url, mut rx) =
        reload_server(json!({"data":[{"id":"m1","status":{"value":"loaded"}}]})).await;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("deas-llm.json"),
        format!(r#"{{"provider":"openai","baseUrl":"{url}"}}"#),
    )
    .unwrap();
    let before = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .count();
    let job = cycle_job(Some(root.path().to_str().unwrap()));
    crate::jobs::maybe_reload_llm_after_render(&job);
    tokio::time::sleep(Duration::from_millis(150)).await;
    let after = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .count();
    assert_eq!(after, before, "off means silent");
    while rx.try_recv().is_ok() {}
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[tokio::test]
async fn llm_cycle_reload_fires_exactly_once_per_job() {
    let _gate = free_on_render_test_gate();
    let _unloaded = crate::forge::gpu_swap::UNLOADED_TEST_LOCK.lock().await;
    crate::forge::gpu_swap::remember_unloaded(Some("m1"));
    LLM_CYCLE_UNLOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    // The audio stage resets `state` to "running" and the observer re-enters the
    // success branch: the second entry must not fire the leg again. One Job, two
    // calls, exactly one POST /load and one reload line.
    let (url, mut rx) =
        reload_server(json!({"data":[{"id":"m1","status":{"value":"loaded"}}]})).await;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("deas-llm.json"),
        format!(r#"{{"provider":"openai","baseUrl":"{url}"}}"#),
    )
    .unwrap();
    let said = || {
        crate::logs::native_logs(0)
            .into_iter()
            .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
            .count()
    };
    let before = said();
    let job = cycle_job(Some(root.path().to_str().unwrap()));
    crate::jobs::maybe_reload_llm_after_render(&job);
    crate::jobs::maybe_reload_llm_after_render(&job);
    // Past the leg's 3 s grace.
    tokio::time::sleep(Duration::from_secs(6)).await;
    let fresh: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .collect();
    let fresh: Vec<_> = fresh.iter().skip(before).collect();
    assert_eq!(
        fresh
            .iter()
            .filter(|e| e.text == "INFO: llm-cycle: reloaded the LLM after the render")
            .count(),
        1,
        "exactly one reload line per job: {:?}",
        fresh.iter().map(|e| &e.text).collect::<Vec<_>>()
    );
    let mut heads = vec![];
    while let Ok(h) = rx.try_recv() {
        heads.push(h);
    }
    assert_eq!(
        heads.iter().filter(|h| h.starts_with("POST /load")).count(),
        1,
        "exactly one /load per job: {heads:?}"
    );
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[tokio::test]
async fn llm_cycle_reload_says_one_honest_line_when_the_root_is_missing() {
    let _gate = free_on_render_test_gate();
    LLM_CYCLE_UNLOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    // A missed stamp is invisible unless it says so: one honest miss line, and the
    // server is never touched.
    let (url, mut rx) =
        reload_server(json!({"data":[{"id":"m1","status":{"value":"loaded"}}]})).await;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("deas-llm.json"),
        format!(r#"{{"provider":"openai","baseUrl":"{url}"}}"#),
    )
    .unwrap();
    let before = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .count();
    let job = cycle_job(None);
    crate::jobs::maybe_reload_llm_after_render(&job);
    tokio::time::sleep(Duration::from_millis(150)).await;
    let fresh: Vec<_> = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .collect();
    let fresh: Vec<_> = fresh.iter().skip(before).collect();
    assert_eq!(
        fresh.len(),
        1,
        "one honest miss line per job: {:?}",
        fresh.iter().map(|e| &e.text).collect::<Vec<_>>()
    );
    assert_eq!(
        fresh[0].text,
        "INFO: llm-cycle: reload-after-render skipped: no LLM root stamped on the job"
    );
    while rx.try_recv().is_ok() {}
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[tokio::test]
async fn llm_cycle_reload_is_ignored_while_unload_is_off() {
    // The owner ruling: reload is non-functional unless unload is checked first —
    // the runtime ignores the reload word while the unload word is off.
    let _gate = free_on_render_test_gate();
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(true, std::sync::atomic::Ordering::Relaxed);
    let (url, mut rx) =
        reload_server(json!({"data":[{"id":"m1","status":{"value":"loaded"}}]})).await;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("deas-llm.json"),
        format!(r#"{{"provider":"openai","baseUrl":"{url}"}}"#),
    )
    .unwrap();
    let before = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .count();
    let job = cycle_job(Some(root.path().to_str().unwrap()));
    crate::jobs::maybe_reload_llm_after_render(&job);
    tokio::time::sleep(Duration::from_millis(150)).await;
    let after = crate::logs::native_logs(0)
        .into_iter()
        .filter(|e| e.text.starts_with("INFO: llm-cycle:"))
        .count();
    assert_eq!(after, before, "reload without unload does nothing");
    while rx.try_recv().is_ok() {}
    LLM_CYCLE_UNLOAD.store(false, std::sync::atomic::Ordering::Relaxed);
    LLM_CYCLE_RELOAD.store(false, std::sync::atomic::Ordering::Relaxed);
}

/// A backend that accepts prompts and keeps them running; `queue_padding` bytes of somebody else's
/// workflow (Comfy tab) wait in the same queue.
async fn busy_backend(queue_padding: usize) -> (String, tokio::task::JoinHandle<()>) {
    let mut rows: Vec<Value> = vec![];
    server(move |path, body| {
        if path == "GET /comfy/object_info HTTP/1.1" {
            return (200, nodes().to_string());
        }
        if path == "POST /comfy/prompt HTTP/1.1" {
            let id = uuid::Uuid::new_v4().to_string();
            rows.push(json!([1, id, body["prompt"], {"client_id": body["client_id"]}, ["7"]]));
            return (200, json!({"prompt_id": id, "number": 1, "node_errors": {}}).to_string());
        }
        if path.starts_with("GET /comfy/history/") {
            return (200, "{}".into());
        }
        if path == "GET /comfy/queue HTTP/1.1" {
            let mut pending = vec![];
            if queue_padding > 0 {
                pending.push(json!([2, uuid::Uuid::new_v4().to_string(), {"1": {"class_type": "Note", "inputs": {"text": "x".repeat(queue_padding)}}}, {"client_id": "comfy-tab"}, ["1"]]));
            }
            return (200, json!({"queue_running": rows, "queue_pending": pending}).to_string());
        }
        panic!("Unexpected request: {path}");
    })
    .await
}

fn first_state(snapshot: &Value) -> &str {
    snapshot["jobs"][0]["state"].as_str().unwrap()
}

#[tokio::test]
async fn a_job_ends_with_the_owned_backend_that_ran_it() {
    use std::sync::atomic::{AtomicBool, Ordering};
    // `lost`: the submission reply never arrived, so the job has no prompt ID.
    for (owned, lost) in [(true, false), (true, true), (false, false)] {
        let (base, task) = busy_backend(0).await;
        let jobs = Jobs::default();
        jobs.workbench_run(base, intent(), true, 0, None)
            .await
            .unwrap();
        let polled = jobs.workbench_poll().await.unwrap();
        assert_eq!(first_state(&polled), "running");
        let ended = Arc::new(AtomicBool::new(false));
        {
            let session = jobs.lock().unwrap();
            let mut held = session.workbench[0].lock().unwrap();
            if owned {
                let ended = ended.clone();
                held.backend_ended = Some(Arc::new(move || ended.load(Ordering::Relaxed)));
            }
            if lost {
                let job = held.job.as_mut().unwrap();
                job.prompt_id = None;
                job.unknown("reply lost".into());
            }
        }
        task.abort();
        let _ = task.await;
        // No answer alone proves nothing: the process may only be slow.
        let polled = jobs.workbench_poll().await.unwrap();
        assert_eq!(first_state(&polled), "unknown", "owned={owned} lost={lost}");
        assert!(jobs.media_move_idle().is_err());
        ended.store(true, Ordering::Relaxed);
        let polled = jobs.workbench_poll().await.unwrap();
        if owned {
            assert_eq!(first_state(&polled), "failed", "lost={lost}");
            assert!(polled["jobs"][0]["error"]
                .as_str()
                .unwrap()
                .contains("backend stopped"));
            assert!(jobs.media_move_idle().is_ok());
        } else {
            assert_eq!(
                first_state(&polled),
                "unknown",
                "a foreign backend is not judged"
            );
            assert!(jobs.media_move_idle().is_err());
        }
    }
}

#[tokio::test]
async fn stop_all_settles_a_job_whose_owned_backend_is_gone() {
    let (base, task) = busy_backend(0).await;
    let jobs = Jobs::default();
    jobs.workbench_run(base, intent(), true, 0, None)
        .await
        .unwrap();
    jobs.lock().unwrap().workbench[0]
        .lock()
        .unwrap()
        .backend_ended = Some(Arc::new(|| true));
    task.abort();
    let _ = task.await;
    let stop = jobs
        .workbench_stop(
            true,
            Arc::new(|_| Err("No owned running backend".into())),
            Arc::new(|_| Err("No owned running backend".into())),
        )
        .await
        .unwrap();
    assert_eq!(stop["outcome"], "settled", "{stop}");
    assert!(jobs.media_move_idle().is_ok());
}

/// The switch replaces intent and graph together, and only with a saver the backend really has.
#[test]
fn an_ltx_25_clip_too_large_for_the_card_is_recompiled_with_its_stream_saver() {
    let intent = json!({"recipeId":"video-generation","version":1,"family":"ltx-2","model":"ltx-2.5.safetensors",
        "textEncoder":"gemma4.safetensors","vae":"LTX25_video_vae.safetensors","positivePrompt":"x","negativePrompt":"",
        "seed":1,"width":1280,"height":704,"frames":97,"frameRate":24.0,"steps":8,"cfg":1.0,"sampler":"euler",
        "scheduler":"linear_quadratic","outputPrefix":"video/x","ltx":{"audioVae":"LTX25_audio_vae.safetensors","passes":1}});
    let normal = compile(&intent).unwrap();
    let run = |nodes: Value, gb: u64| {
        let (mut i, mut g) = (intent.clone(), normal.clone());
        stream_ltx25_on_small_cards(&mut i, &mut g, &nodes, Some(gb << 30));
        (i, g)
    };
    let (i, g) = run(json!(["DEAS_LTX25StreamVideoSave"]), 8);
    assert_eq!(i["streamDecode"], true);
    assert_eq!(g["7"]["class_type"], "DEAS_LTX25StreamVideoSave");
    assert_eq!(
        run(json!(["DEAS_LTXStreamVideoSave"]), 8),
        (intent.clone(), normal.clone()),
        "older backend"
    );
    assert_eq!(
        run(json!(["DEAS_LTX25StreamVideoSave"]), 32),
        (intent.clone(), normal.clone()),
        "it fits"
    );
}

/// Flux.2 and Flux.3 have no KSampler: Refine used to run their whole schedule, so it drew a new picture
/// whatever its denoise said, and its tiling patch had no model.
#[test]
fn refine_on_a_family_scheduler_runs_only_the_tail_its_denoise_asks_for() {
    for family in ["flux2", "flux3"] {
        let mut i = intent();
        i["steps"] = json!(20);
        i["diffusion"] = json!({"textEncoder":"te.safetensors","clipType":family,"vae":"flux2-vae.safetensors","family":family});
        i["refine"] = json!({"width":1024,"height":1536,"denoise":0.4});
        let g = compile(&i).unwrap();
        assert_eq!(
            g["RZ"],
            json!({"class_type":"Flux2Scheduler","inputs":{"steps":50,"width":1024,"height":1536}})
        );
        assert_eq!(
            g["RZD"]["inputs"],
            json!({"sigmas":["RZ",0],"step":30}),
            "20 of 50 steps run"
        );
        assert_eq!(
            g["R5"]["inputs"],
            json!({"noise":["N",0],"guider":["G",0],"sampler":["Q",0],"sigmas":["RZD",1],"latent_image":["RE",0]})
        );
        assert_eq!(
            g["5"]["inputs"]["sigmas"],
            json!(["Z", 0]),
            "the first pass keeps its own"
        );
        i["refine"]["tiled"] = json!({"tileWidth":768,"tileHeight":768,"overlap":64});
        let g = compile(&i).unwrap();
        assert_eq!(g["RT"]["inputs"]["model"], g["G"]["inputs"]["model"]);
        assert_eq!(g["RG"]["inputs"]["model"], json!(["RT", 0]));
        assert_eq!(g["R5"]["inputs"]["guider"], json!(["RG", 0]));
        i["refine"]["denoise"] = json!(0.0001);
        assert!(compile(&i).unwrap_err().contains("refine steps"));
    }
}

#[tokio::test]
async fn an_exact_size_reaches_the_savers_and_needs_the_updated_backend() {
    let mut video = crate::jobs_video::tests::h3();
    video["width"] = json!(1920);
    video["height"] = json!(1088);
    let mut i = intent();
    i["width"] = json!(1920);
    i["height"] = json!(1088);
    let plain = compile(&i).unwrap();
    for row in [&mut i, &mut video] {
        let before = compile(row).unwrap();
        row["exactSize"] = json!({"width":1920,"height":1080});
        // Every stage works on the whole canvas; only the savers learn the size.
        assert_eq!(compile(row).unwrap(), before);
    }
    for installed in [true, false] {
        let mut info = nodes();
        if installed {
            info["DEAS_ExactSize"] = json!({});
        }
        let (base, task) = server(move |_, _| (200, info.to_string())).await;
        let result = Jobs::default().prepare(base, i.clone()).await;
        if installed {
            let plan = result.unwrap();
            assert_eq!(plan["intent"]["exactSize"]["height"], 1080);
            assert_eq!(plan["graph"]["7"]["inputs"]["images"], json!(["XS7", 0]));
            assert_eq!(
                plan["graph"]["XS7"],
                json!({"class_type":"DEAS_ExactSize","inputs":{
                    "image":plain["7"]["inputs"]["images"],"exact_size":"1920x1080@1920x1088"}})
            );
        } else {
            assert!(result.unwrap_err().contains("Restart the backend once"));
        }
        task.abort();
    }
    i["exactSize"]["height"] = json!(1000);
    assert!(compile(&i).unwrap_err().contains("exactSize"));
}

#[tokio::test]
async fn movie_director_accepts_unchanged_approved_intents_and_refuses_tampering() {
    // When supplied, these are the exact intents captured by the Movie Maker
    // and Workbench interface regression at the IPC boundary.
    let intents = if let Some(path) = std::env::var_os("DEAS_MOVIE_DIRECTOR_UI_CAPTURE") {
        serde_json::from_slice::<Vec<Value>>(&std::fs::read(path).unwrap()).unwrap()
    } else {
        let mut intent = crate::jobs_video::tests::h3();
        let prompt = "subject_definitions:\n<Subject 1> is Mara.\n\nsummary:\nMara waits.\n\nretention_analysis:\nKeep the setting.\n\ndetailed_description:\n<Subject 1> (S1) says: <d>[French] On y va.</d>\n\noverall_soundscape:\nRain.\n\nnon_diegetic_music:\nN/A";
        let media = json!([{"type":"image","file":"deas-inputs/mara.png","slot":0}]);
        intent["positivePrompt"] = json!(prompt);
        intent["h3"]["mode"] = json!("REF2VA");
        intent["h3"]["references"] = json!([]);
        intent["h3"]["media"] = media.clone();
        intent["movieApproval"] = json!({"prompt":prompt,"media":media,"refmods":[]});
        vec![intent]
    };
    assert!(!intents.is_empty());
    for (index, intent) in intents.into_iter().enumerate() {
        let approved = intent["movieApproval"]["prompt"].clone();
        let mut altered = intent.clone();
        altered["positivePrompt"] = json!("Rewritten without approval");
        assert!(compile(&altered).unwrap_err().contains("again"));
        let mut altered = intent.clone();
        altered["h3"]["media"][0]["file"] = json!("deas-inputs/different.png");
        assert!(compile(&altered).unwrap_err().contains("again"));
        if intent["h3"]["continuity"]["sourceId"].as_str().is_some_and(|id| !id.is_empty()) {
            let mut altered = intent.clone();
            altered["h3"]["continuity"]["action"] = json!("Changed raccord");
            assert!(compile(&altered).unwrap_err().contains("again"));
        }
        let post = capture_h3_prompt_post(intent).await;
        assert_eq!(post["prompt"]["D"]["inputs"]["prompt"], approved);
        println!("MOVIE_UI_DIRECTOR_CAPTURE {}", json!({"step":index,"director":post["prompt"]["D"]}));
    }
}
