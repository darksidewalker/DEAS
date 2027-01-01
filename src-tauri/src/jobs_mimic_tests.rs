use super::*;

fn models() -> Value {
    json!({"body":"sam_3d_body_dinov3_bf16.safetensors","surface":"moge_2_vitl_normal_fp16.safetensors","people":"SAM3/sam3.1_multiplex_fp16.safetensors","cutout":"birefnet.safetensors"})
}
fn request() -> Value {
    json!({"name":"front walkover","movement":"She lands on one foot","size":"Light","people":2,"style":"clay","vae":"MiniMaxH3/video.safetensors"})
}

#[test]
fn sizes_and_lengths_match_the_node_pack() {
    // The same cases as tests/test_mimic.py of the pack.
    assert_eq!(fit_size(1920, 1080, 640), (640, 352));
    assert_eq!(fit_size(1920, 1080, 448), (448, 256));
    assert_eq!(fit_size(1080, 1920, 640), (352, 640));
    assert_eq!(fit_size(320, 192, 640), (320, 192));
    let lengths: Vec<u64> = [5, 21, 22, 125, 362, 900]
        .into_iter()
        .map(h3_length)
        .collect();
    assert_eq!(lengths, [5, 5, 22, 124, 362, 362]);
}

#[test]
fn touching_people_are_shaded_from_the_video_and_free_ones_become_3d_bodies() {
    let clay = compile_figures(
        "deas-inputs/a.mp4",
        (960, 540),
        (2, &[]),
        (Style::Clay, true),
        &models(),
        "x",
    )
    .unwrap();
    assert_eq!(clay["figures"]["class_type"], "DaSiWaMimicClay");
    assert_eq!(clay["track"]["inputs"]["max_objects"], 2);
    assert!(clay.get("body").is_none());
    assert_eq!(clay["figures"]["inputs"]["detail"], 0.55);
    let smooth = compile_figures(
        "a.mp4",
        (960, 540),
        (2, &[]),
        (Style::Clay, false),
        &models(),
        "x",
    )
    .unwrap();
    assert_eq!(
        (
            &smooth["figures"]["inputs"]["soften"],
            &smooth["figures"]["inputs"]["detail"]
        ),
        (&json!(6), &json!(0.0))
    );
    let one = compile_figures(
        "deas-inputs/a.mp4",
        (1280, 720),
        (1, &[]),
        (Style::Body, true),
        &models(),
        "x",
    )
    .unwrap();
    assert_eq!(one["figures"]["class_type"], "SAM3DBody_Render");
    assert_eq!(
        (
            &one["figures"]["inputs"]["width"],
            &one["figures"]["inputs"]["height"]
        ),
        (&json!(640), &json!(352))
    );
    // One person is followed too, or the body jumps to others in the picture.
    assert_eq!(one["track"]["inputs"]["max_objects"], 1);
    assert!(one.get("moge").is_none());
    let two = compile_figures(
        "a.mp4",
        (1280, 720),
        (2, &[]),
        (Style::Body, true),
        &models(),
        "x",
    )
    .unwrap();
    assert_eq!(two["pose"]["inputs"]["track_data"], json!(["track", 0]));
    for g in [&clay, &one] {
        assert_eq!(g[OUTPUT]["inputs"]["save_output"], false);
        assert_eq!(g[OUTPUT]["inputs"]["images"], json!(["figures", 0]));
    }
    let error = compile_figures(
        "a.mp4",
        (1280, 720),
        (1, &[]),
        (Style::Clay, true),
        &json!({"people":"s"}),
        "x",
    )
    .unwrap_err();
    assert!(error.contains("MIMIC_MODEL"), "{error}");
}

#[test]
fn a_mimic_is_saved_by_the_pack_and_reports_like_create_refmod() {
    let g = compile_save(&request(), "deas-inputs/f.mp4").unwrap();
    assert_eq!(g[OUTPUT]["class_type"], "DaSiWaMimicSave");
    assert_eq!(g[OUTPUT]["inputs"]["size"], "Light");
    assert_eq!(g["V"]["inputs"]["vae_name"], "MiniMaxH3/video.safetensors");
    let entry = json!({"outputs":{OUTPUT:{"dasiwa_refmod_export":[{"name":"front walkover_mimic_clay_refmod","members":1,"counts":{"video":1},"warnings":[]}]}}});
    assert_eq!(
        history_state(&entry).unwrap()["result"]["name"],
        "front walkover_mimic_clay_refmod"
    );
    for (key, bad) in [
        ("name", json!("")),
        ("name", json!("../x")),
        ("name", json!("a/b")),
        ("size", json!("Huge")),
        ("people", json!(9)),
        ("style", json!("")),
        ("movement", json!("x".repeat(601))),
        ("vae", Value::Null),
    ] {
        let mut r = request();
        r[key] = bad;
        assert!(compile_save(&r, "f.mp4").is_err(), "{key}");
    }
}

#[test]
fn marked_people_and_objects_are_followed_in_their_order_and_named_in_the_file() {
    let given = json!([{"kind":"person","points":[[0.3, 0.5, 1]]}, {"kind":"object","points":[[0.7, 0.6, 1], [0.7, 0.2, 0]]}]);
    let marks = super::marks(&given, Style::Clay).unwrap();
    let g = compile_figures(
        "a.mp4",
        (960, 540),
        (2, &marks),
        (Style::Clay, true),
        &models(),
        "x",
    )
    .unwrap();
    assert_eq!(g["track"]["inputs"]["initial_mask"], json!(["marks", 0]));
    // No text prompt: nobody else is added.
    assert!(g.get("who").is_none() && g["track"]["inputs"].get("conditioning").is_none());
    assert_eq!(g["track"]["inputs"]["max_objects"], 2);
    assert_eq!(
        serde_json::from_str::<Value>(g["marks"]["inputs"]["marks"].as_str().unwrap()).unwrap(),
        given
    );
    assert_eq!(g["marks"]["inputs"]["images"], json!(["frames", 0]));
    // The preview asks the same question about one picture.
    let shown = compile_marks("f.png", &given, Style::Clay, &models()).unwrap();
    assert_eq!(
        shown["marks"]["inputs"]["marks"],
        g["marks"]["inputs"]["marks"]
    );
    assert_eq!(shown[OUTPUT]["inputs"]["images"], json!(["marks", 2]));
    assert!(compile_marks("f.png", &json!([]), Style::Clay, &models()).is_err());
    let mut r = request();
    r["who"] = json!(["the woman", ""]);
    let saved = compile_save(&r, "f.mp4").unwrap();
    assert_eq!(saved[OUTPUT]["inputs"]["who"], "the woman\n");
    for bad in [
        json!(["a\nb"]),
        json!(["x".repeat(41)]),
        json!("a"),
        json!([1]),
        json!(["", "", "", "", ""]),
    ] {
        r["who"] = bad;
        assert!(compile_save(&r, "f.mp4").is_err());
    }
    assert_eq!(super::marks(&json!([]), Style::Clay), Some(vec![]));
    let one = |points: Value| json!([{"kind":"person","points":points}]);
    for bad in [
        Value::Null,
        one(json!([])),
        one(json!([[0.5, 0.5, 0]])),
        one(json!([[1.5, 0.5, 1]])),
        one(json!([[0.5, 0.5]])),
        one(json!([[0.5, 0.5, 2]])),
        one(json!(vec![[0.5, 0.5, 1.0]; 17])),
        json!([{"kind":"cloud","points":[[0.5, 0.5, 1]]}]),
        json!(vec![json!({"kind":"person","points":[[0.5, 0.5, 1]]}); 5]),
    ] {
        assert_eq!(super::marks(&bad, Style::Clay), None, "{bad}");
    }
}

#[test]
fn everything_but_the_background_needs_no_people_and_sam_only_for_marks() {
    let make = |marks: &[Value]| {
        compile_figures(
            "a.mp4",
            (960, 540),
            (1, marks),
            (Style::All, true),
            &models(),
            "x",
        )
        .unwrap()
    };
    let auto = make(&[]);
    assert!(["sam", "track", "who", "body"]
        .iter()
        .all(|n| auto.get(*n).is_none()));
    assert_eq!(auto["figures"]["inputs"]["mask"], json!(["cut", 0]));
    assert_eq!(auto["figures"]["inputs"]["depth"], json!(["depth", 0]));
    assert!(auto["figures"]["inputs"].get("track_data").is_none());
    let given = json!([{"kind":"remove","points":[[0.8, 0.2, 1]]}]);
    let marks = super::marks(&given, Style::All).unwrap();
    let corrected = make(&marks);
    assert_eq!(corrected["cut"]["inputs"]["sam_model"], json!(["sam", 0]));
    // The two kinds of marks are not mixed up.
    assert_eq!(super::marks(&given, Style::Clay), None);
    assert_eq!(
        super::marks(
            &json!([{"kind":"person","points":[[0.5, 0.5, 1]]}]),
            Style::All
        ),
        None
    );
    // Completing people needs a pack that knows it and SAM; marks may come on top.
    let mut able = models();
    able["complete"] = json!(true);
    let whole = |models: &Value| {
        let look = ((960, 540), (1, [].as_slice()), (Style::All, true));
        compile_figures("a.mp4", look.0, look.1, look.2, models, "x").unwrap()
    };
    let completed = whole(&able);
    assert_eq!(completed["cut"]["inputs"]["complete_people"], true);
    assert_eq!(completed["cut"]["inputs"]["person"], json!(["whole", 0]));
    assert!(auto["cut"]["inputs"].get("complete_people").is_none());
    able["people"] = json!(null);
    assert_eq!(whole(&able), auto);
    let pack =
        |v: Value| completes_people(&json!({"DaSiWaMimicForeground":{"input":{"optional":v}}}));
    assert!(pack(json!({"complete_people":["BOOLEAN"]})) && !pack(json!({"sam_model":["MODEL"]})));
    // The preview works without a mark, and without SAM then.
    let shown = compile_marks("f.png", &json!([]), Style::All, &json!({"cutout":"b"})).unwrap();
    assert_eq!(shown[OUTPUT]["inputs"]["images"], json!(["cut", 1]));
    assert!(compile_marks("f.png", &given, Style::All, &json!({"cutout":"b"})).is_err());
}

#[test]
fn readiness_names_what_is_missing_and_finds_models_in_subfolders() {
    let combo = |input: &str, names: Value| json!({"input":{"required":{input:["COMBO",{"options":names}]}}});
    let mut info = json!({
        "SAM3DBody_Loader":combo("model_file", json!(["other.safetensors"])),
        "LoadMoGeModel":combo("model_name", json!(["sub\\moge_2_vitl_normal_fp16.safetensors"])),
        "LoadBackgroundRemovalModel":combo("bg_removal_name", json!(["birefnet.safetensors"])),
        "CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["SAM3/sam3.1_multiplex_fp16.safetensors"]]}}},
    });
    for n in NODES {
        info[n] = json!({});
    }
    let r = readiness(&info);
    assert_eq!(r["nodes"], json!([]));
    assert_eq!(
        r["models"],
        json!({"body":null,"surface":"sub\\moge_2_vitl_normal_fp16.safetensors","people":"SAM3/sam3.1_multiplex_fp16.safetensors","cutout":"birefnet.safetensors"})
    );
    info.as_object_mut().unwrap().remove("DaSiWaMimicClay");
    assert_eq!(readiness(&info)["nodes"], json!(["DaSiWaMimicClay"]));
}

#[test]
fn a_part_is_checked_and_cut_to_the_h3_grid() {
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("clip with space.mp4");
    let ask = |seconds: f64| json!({"path":source,"start":0.5,"seconds":seconds,"people":1,"style":"clay","marks":[],"detail":"fine"});
    assert!(part(&ask(2.0)).is_err(), "no file yet");
    let made = Command::new(crate::managed_tools::program("ffmpeg"))
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1280x720:r=30:d=3",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&source)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("skipped: no FFmpeg");
        return;
    }
    let p = part(&ask(2.0)).unwrap();
    assert_eq!(p.frames, 39);
    let (path, w, h, n) = cut(&p, folder.path()).unwrap();
    assert_eq!((w, h, n), (960, 540, 39));
    assert!(path.is_file());
    // Asked for more than there is: the part ends with the video, on the grid.
    assert_eq!(
        cut(&part(&ask(15.0)).unwrap(), folder.path()).unwrap().3,
        56
    );
    for (key, bad) in [
        ("seconds", json!(0.1)),
        ("seconds", json!(20)),
        ("start", json!(-1)),
        ("people", json!(0)),
        ("style", json!("x")),
        ("detail", json!("")),
        ("extra", json!(1)),
    ] {
        let mut r = ask(2.0);
        r[key] = bad;
        assert!(part(&r).is_err(), "{key}");
    }
}

/// `cargo test --lib dump_mimic_graphs -- --ignored --nocapture`: the graphs for a real backend.
#[test]
#[ignore]
fn dump_mimic_graphs() {
    let clip = std::env::var("DEAS_CLIP").unwrap_or("a.mp4".into());
    let g = |people, style| {
        compile_figures(
            &clip,
            (960, 540),
            (people, &[]),
            (style, true),
            &models(),
            "dump",
        )
        .unwrap()
    };
    println!(
        "\n{}",
        json!({"clay":g(2, Style::Clay),"body":g(1, Style::Body),"bodies":g(2, Style::Body),"all":g(1, Style::All),"save":compile_save(&request(), &clip).unwrap()})
    );
}

/// The wizard's native path against a real backend: `DEAS_MIMIC_PROBE=<url> DEAS_MIMIC_TEMP=<its temp folder>/temp
/// DEAS_MIMIC_VIDEO=<clip> cargo test --lib live_mimic -- --ignored --nocapture`.
#[tokio::test]
#[ignore]
async fn live_mimic() {
    let var = |key: &str| std::env::var(key).unwrap_or_else(|_| panic!("set {key}"));
    let base = crate::validate_base_url(&var("DEAS_MIMIC_PROBE")).unwrap();
    async fn wait(base: &reqwest::Url, id: &str, finished: fn(&Value) -> Option<Value>) -> Value {
        loop {
            let state = observe(base, id, finished).await.unwrap();
            if state["state"] != "queued" && state["state"] != "running" {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
    for (people, style, marks) in [
        (1, "all", json!([])),
        (
            1,
            "all",
            json!([{"kind":"remove","points":[[0.42, 0.55, 1]]}]),
        ),
        (1, "body", json!([])),
        (2, "clay", json!([])),
        (
            2,
            "clay",
            json!([{"kind":"person","points":[[0.42, 0.55, 1]]}, {"kind":"person","points":[[0.65, 0.5, 1]]}]),
        ),
    ] {
        let ask = json!({"path":var("DEAS_MIMIC_VIDEO"),"start":1.0,"seconds":2.0,"people":people,"style":style,"marks":marks,"detail":"fine"});
        let queued = figures(&base, &ask).await.unwrap();
        let id = queued["promptId"].as_str().unwrap();
        let shown = wait(&base, id, decode::decoded_state).await;
        assert_eq!(shown["state"], "done", "{shown}");
        let files = decode::record(
            Path::new(&var("DEAS_MIMIC_TEMP")),
            id,
            &json!({}),
            shown["files"].as_array().unwrap(),
        )
        .unwrap();
        println!("{style}: {queued} {files}");
        let name = format!("live {style} {}", &uuid::Uuid::new_v4().to_string()[..6]);
        let request = json!({"figures":id,"name":name,"movement":"They dance","size":"Light","people":people,"style":style,"who":["the woman","the man"]});
        let saved = save(&base, request.clone(), None).await.unwrap();
        let done = wait(&base, saved["promptId"].as_str().unwrap(), history_state).await;
        assert_eq!(
            done["result"]["name"],
            format!("{name}_mimic_{style}_refmod"),
            "{done}"
        );
        // The same name again is refused by the pack and told in its words.
        let again = save(&base, request, None).await.unwrap();
        let refused = wait(&base, again["promptId"].as_str().unwrap(), history_state).await;
        assert!(
            refused["error"]
                .as_str()
                .unwrap()
                .contains("already exists"),
            "{refused}"
        );
    }
}
