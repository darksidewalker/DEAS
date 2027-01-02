use super::*;
use serde_json::json;

fn item(id: &str, kind: &str, deps: &[&str]) -> Value {
    json!({ "id": id, "kind": kind, "title": id, "deps": deps, "state": "planned", "text": "t", "revision": 1, "revisions": [{ "n": 1, "text": "t" }] })
}
fn movie(id: &str) -> Value {
    let mut seg = item("s1", "segment", &["brief"]);
    seg["seconds"] = json!(10.0);
    seg["continuous"] = json!(false);
    json!({ "version": 1, "id": id, "title": "Film", "targetSeconds": 30, "aspect": "16:9", "items": [item("brief", "brief", &[]), seg] })
}
fn private() -> tempfile::TempDir {
    let d = tempfile::tempdir_in(
        std::env::var_os("TMPDIR").map_or_else(std::env::temp_dir, Into::into),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    d
}

#[test]
fn saves_atomically_and_reopens_the_same_text() {
    let d = private();
    let text = movie("film1").to_string();
    assert_eq!(save(d.path(), &text).unwrap(), "film1");
    assert_eq!(open(d.path(), "film1").unwrap(), text);
    let again = movie("film1").to_string().replace("Film", "Film 2");
    save(d.path(), &again).unwrap();
    assert_eq!(open(d.path(), "film1").unwrap(), again);
    let leftovers: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        leftovers,
        vec!["film1.movie.json"],
        "no temp file stays behind"
    );
}

#[test]
fn refuses_invalid_manifests_and_keeps_the_previous_file() {
    let d = private();
    save(d.path(), &movie("film1").to_string()).unwrap();
    let before = open(d.path(), "film1").unwrap();
    let mut bad = movie("film1");
    bad["items"][1]["deps"] = json!(["ghost"]);
    assert_eq!(
        save(d.path(), &bad.to_string()),
        Err("MOVIE_INVALID".into())
    );
    assert_eq!(open(d.path(), "film1").unwrap(), before);
    assert_eq!(save(d.path(), "{"), Err("MOVIE_MALFORMED".into()));
    let mut v2 = movie("film1");
    v2["version"] = json!(2);
    assert_eq!(problem(&v2), Some("unsupported manifest version"));
}

#[test]
fn validator_matches_the_typescript_rules() {
    let mut m = movie("a");
    assert_eq!(problem(&m), None);
    m["items"][0]["deps"] = json!(["s1"]);
    assert_eq!(problem(&m), Some("dependency cycle"));
    let mut m = movie("a");
    m["items"][0]["deps"] = json!(["brief"]);
    assert_eq!(problem(&m), Some("bad dependency"));
    let mut m = movie("a");
    m["items"][1]["seconds"] = json!(null);
    assert_eq!(problem(&m), Some("bad segment"));
    let mut m = movie("a");
    m["items"][0]["seconds"] = json!(3);
    assert_eq!(problem(&m), Some("seconds/continuity are segment-only"));
    let mut m = movie("a");
    m["items"][1]["id"] = json!("brief");
    assert_eq!(problem(&m), Some("duplicate item id"));
    let mut m = movie("a");
    m["items"][0]["kind"] = json!("nope");
    assert_eq!(problem(&m), Some("unknown item kind"));
    // Cast entries are gone: a scene holds its own inputs (frames, source, references with the Director options).
    let mut m = movie("a");
    m["items"][0]["kind"] = json!("cast");
    assert_eq!(problem(&m), Some("unknown item kind"));
    let mut m = movie("a");
    m["items"][0]["inputs"] = json!({});
    assert_eq!(problem(&m), Some("bad scene inputs (scenes only)"));
    m["items"][0].as_object_mut().unwrap().remove("inputs");
    // The source strength is 0-1 and only ever rides with a source clip.
    let clip = json!({ "path": "/p/c.mp4", "media": "video" });
    m["items"][1]["inputs"] = json!({ "source": clip, "sourceStrength": 0.4 });
    assert_eq!(problem(&m), None);
    for bad in [
        json!({ "sourceStrength": 0.4 }),
        json!({ "source": clip, "sourceStrength": 1.2 }),
    ] {
        m["items"][1]["inputs"] = bad;
        assert_eq!(problem(&m), Some("bad scene inputs"));
    }
    m["items"][1]["inputs"] = json!({ "first": { "path": "/p/f.png", "media": "image" },
        "refs": [{ "path": "/p/a.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1, "label": "character-1",
                   "boxes": [{ "n": 1, "box": [0.1, 0.1, 0.5, 0.9] }], "who": [1], "whoAxis": "y", "description": "Anna" },
                 { "path": "/p/c.mp4", "media": "video", "mediaMode": "video_audio", "second": 0, "strength": 1, "trimStart": 1, "trimEnd": 4 },
                 // One motion (0.4.19): an H3 clip lends one movement, performed by `who`.
                 { "path": "/p/spin.mp4", "media": "video", "mediaMode": "video", "second": 0, "strength": 1, "videoRole": "one_motion", "who": [2], "keep": "the spin" }] });
    assert_eq!(problem(&m), None);
    for bad in [
        json!({ "first": { "path": "/p/f.png", "media": "pdf" } }),
        json!({ "first": { "path": "/p/f.png", "media": "image", "extra": 1 } }),
        json!({ "other": {} }),
        json!({ "refs": [{ "path": "/p/a.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 99 }] }),
        json!({ "refs": [{ "path": "/p/a.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1, "secret": 1 }] }),
        json!({ "refs": [{ "path": "/p/c.mp4", "media": "video", "mediaMode": "video", "second": 0, "strength": 1, "videoRole": "dance" }] }),
        json!({ "refs": [{ "path": "/p/a.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1, "boxes": [{ "n": 1, "box": [0, 0, 2, 1] }] }] }),
        json!({ "refs": (0..17).map(|i| json!({ "path": format!("/p/{i}.png"), "media": "image", "mediaMode": "video", "second": 0, "strength": 1 })).collect::<Vec<_>>() }),
    ] {
        m["items"][1]["inputs"] = bad.clone();
        assert_eq!(problem(&m), Some("bad scene inputs"), "{bad}");
    }
    let mut m = movie("bad/id");
    assert_eq!(problem(&m), Some("bad manifest header"));
    m["id"] = json!("ok");
    m["targetSeconds"] = json!(0);
    assert_eq!(problem(&m), Some("bad target length"));
}

#[test]
fn ids_cannot_escape_the_folder_and_missing_movies_are_reported() {
    let d = private();
    for id in ["../x", "a/b", "", "a.b"] {
        assert_eq!(open(d.path(), id), Err("MOVIE_ID".into()));
    }
    assert_eq!(open(d.path(), "nothing"), Err("MOVIE_NOT_FOUND".into()));
}

#[test]
fn list_skips_damaged_files_without_touching_them() {
    let d = private();
    save(d.path(), &movie("b").to_string()).unwrap();
    save(d.path(), &movie("a").to_string()).unwrap();
    std::fs::write(d.path().join("broken.movie.json"), "not json").unwrap();
    std::fs::write(d.path().join("notes.txt"), "x").unwrap();
    let l = list(d.path());
    assert_eq!(l["damaged"], 1);
    assert_eq!(
        l["movies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(l["movies"][0]["items"], 2);
    assert_eq!(
        std::fs::read_to_string(d.path().join("broken.movie.json")).unwrap(),
        "not json"
    );
    assert_eq!(
        list(&d.path().join("absent"))["movies"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn oversized_manifests_are_refused() {
    let d = private();
    let mut m = movie("big");
    m["title"] = json!("x".repeat(MAX_BYTES));
    assert_eq!(
        save(d.path(), &m.to_string()),
        Err("MOVIE_TOO_LARGE".into())
    );
}

#[test]
fn segment_dialogue_and_scene_state_follow_the_rules() {
    let mut m = movie("a");
    m["items"][1]["dialogue"] =
        json!([{ "speaker": "Anna", "line": "Stop!", "delivery": "shouted" }]);
    m["items"][1]["entry"] = json!("dusk");
    m["items"][1]["exit"] = json!("");
    assert_eq!(problem(&m), None);
    m["items"][1]["dialogue"] = json!([{ "speaker": "", "line": "x" }]);
    assert_eq!(problem(&m), Some("bad dialogue"));
    m["items"][1]["dialogue"] = json!([{ "speaker": "Anna", "line": "" }]);
    assert_eq!(problem(&m), Some("bad dialogue"));
    m["items"][1]["dialogue"] = json!([]);
    m["items"][1]["entry"] = json!(5);
    assert_eq!(problem(&m), Some("bad scene state"));
    m["items"][1]["entry"] = json!("ok");
    m["items"][0]["dialogue"] = json!([]);
    assert_eq!(problem(&m), Some("seconds/continuity are segment-only"));
}

#[test]
fn shot_model_and_loras_follow_the_rules() {
    let mut m = movie("a");
    m["items"][1]["model"] = json!("MiniMaxH3/h3.safetensors");
    m["items"][1]["loras"] = json!([{ "name": "MiniMaxH3/style.safetensors", "strength": 0.8 }, { "name": "other.safetensors", "strength": -1.5 }]);
    assert_eq!(problem(&m), None);
    m["items"][1]["loras"][1]["strength"] = json!(4.5);
    assert_eq!(problem(&m), Some("bad LoRAs (shots and the music only)"));
    m["items"][1]["loras"] =
        json!([{ "name": "a", "strength": 1 }, { "name": "a", "strength": 1 }]);
    assert_eq!(problem(&m), Some("bad LoRAs (shots and the music only)"));
    m["items"][1]["loras"] = json!((0..=crate::jobs::MAX_RUN_LORAS)
        .map(|i| json!({ "name": format!("l{i}"), "strength": 1 }))
        .collect::<Vec<_>>());
    assert_eq!(problem(&m), Some("bad LoRAs (shots and the music only)"));
    m["items"][1]["loras"] = json!([]);
    m["items"][1]["model"] = json!("");
    assert_eq!(problem(&m), Some("bad shot model"));
    // A family is named only together with its model, and only one Movie Maker knows.
    m["items"][1]["model"] = json!("LTX2/ltx.safetensors");
    m["items"][1]["family"] = json!("ltx-2.5");
    assert_eq!(problem(&m), None);
    m["items"][1]["family"] = json!("wan");
    assert_eq!(problem(&m), Some("bad shot family"));
    m["items"][1]["family"] = json!("ltx-2");
    m["items"][1].as_object_mut().unwrap().remove("model");
    assert_eq!(problem(&m), Some("bad shot family"));
    m["items"][1].as_object_mut().unwrap().remove("family");
    m["items"][0]["loras"] = json!([]);
    assert_eq!(problem(&m), Some("bad LoRAs (shots and the music only)"));
    m["items"][0].as_object_mut().unwrap().remove("loras");
    // The generated music bed's model takes LoRAs too, under the same rules.
    let mut music = item("music", "music", &["brief"]);
    music["loras"] = json!([{ "name": "ace/lofi.safetensors", "strength": 0.7 }]);
    m["items"].as_array_mut().unwrap().push(music);
    assert_eq!(problem(&m), None);
    m["items"][2]["loras"][0]["strength"] = json!(-4.5);
    assert_eq!(problem(&m), Some("bad LoRAs (shots and the music only)"));
}

#[test]
fn check_reports_missing_results_and_references_from_the_stored_manifest_only() {
    let d = private();
    let files = private();
    let (have, gone) = (files.path().join("clip.mp4"), files.path().join("gone.mp4"));
    let (pic, nopic) = (files.path().join("a.png"), files.path().join("b.png"));
    std::fs::write(&have, b"x").unwrap();
    std::fs::write(&pic, b"x").unwrap();
    let mut m = movie("film1");
    m["items"][1]["state"] = json!("done");
    m["items"][1]["revisions"] =
        json!([{ "n": 1, "text": "t", "result": { "outputId": have.to_str().unwrap() } }]);
    m["items"][1]["inputs"] = json!({ "first": { "path": pic.to_str().unwrap(), "media": "image" },
        "refs": [{ "path": nopic.to_str().unwrap(), "media": "image", "mediaMode": "video", "second": 0, "strength": 1 }] });
    let mut old = item("c2", "voice", &["brief"]);
    old["revision"] = json!(2);
    old["revisions"] = json!([{ "n": 1, "text": "t", "result": { "outputId": gone.to_str().unwrap() } }, { "n": 2, "text": "u" }]);
    m["items"].as_array_mut().unwrap().push(old);
    save(d.path(), &m.to_string()).unwrap();
    let r = check(d.path(), "film1").unwrap();
    assert_eq!(
        r["checked"], 3,
        "only the current revision's result plus the references are looked at"
    );
    assert_eq!(
        r["missing"],
        json!([{ "id": "s1", "kind": "reference", "path": nopic.to_str().unwrap() }])
    );
    std::fs::remove_file(&have).unwrap();
    std::fs::create_dir(&have).unwrap();
    let r = check(d.path(), "film1").unwrap();
    assert_eq!(
        r["missing"].as_array().unwrap().len(),
        2,
        "a directory is not a file"
    );
    let mut m2 = movie("film2");
    let mut music = item("mu", "music", &["brief"]);
    music["file"] = json!(files.path().join("no.wav").to_str().unwrap());
    m2["items"].as_array_mut().unwrap().push(music);
    save(d.path(), &m2.to_string()).unwrap();
    assert_eq!(
        check(d.path(), "film2").unwrap()["missing"][0]["kind"],
        "music"
    );
    assert_eq!(check(d.path(), "../x"), Err("MOVIE_ID".into()));
    assert_eq!(check(d.path(), "none"), Err("MOVIE_NOT_FOUND".into()));
}

#[test]
fn music_file_and_mix_settings_follow_the_rules() {
    let mut m = movie("a");
    let mut music = item("music", "music", &["brief"]);
    music["file"] = json!("/music/bed.wav");
    let mut score = item("score", "score", &["brief", "music"]);
    score["mix"] = json!({ "mode": "mix", "levelDb": -14, "duckDb": 12, "fadeSeconds": 2 });
    m["items"].as_array_mut().unwrap().extend([music, score]);
    assert_eq!(problem(&m), None);
    m["items"][3]["mix"]["duckDb"] = json!(31);
    assert_eq!(problem(&m), Some("bad mix settings"));
    m["items"][3]["mix"]["duckDb"] = json!(12);
    m["items"][3]["mix"]["mode"] = json!("loud");
    assert_eq!(problem(&m), Some("bad mix settings"));
    m["items"][3]["mix"]["mode"] = json!("h3-reference");
    assert_eq!(problem(&m), None);
    m["items"][0]["mix"] = m["items"][3]["mix"].clone();
    assert_eq!(problem(&m), Some("bad mix settings"));
    m["items"][0].as_object_mut().unwrap().remove("mix");
    m["items"][0]["file"] = json!("/x.wav");
    assert_eq!(problem(&m), Some("bad music file"));
    m["items"][0].as_object_mut().unwrap().remove("file");
    m["items"][2]["file"] = json!("");
    assert_eq!(problem(&m), Some("bad music file"));
}

#[test]
fn music_settings_are_typed_and_bounded() {
    let mut m = movie("music");
    m["items"].as_array_mut().unwrap().push(json!({
        "id": "music", "kind": "music", "title": "Music", "text": "bed", "revision": 1, "deps": ["brief"], "state": "planned", "revisions": [{ "n": 1, "text": "bed" }],
        "lyrics": "[Verse]\nRain", "bpm": 120, "language": "en", "preset": "cinematic-trailer", "vocals": true, "trackSeconds": 90
    }));
    assert_eq!(problem(&m), None);
    for bad in [json!(0), json!(601), json!(90.5), json!("90")] {
        m["items"][2]["trackSeconds"] = bad.clone();
        assert_eq!(problem(&m), Some("bad music settings"), "{bad}");
    }
    m["items"][2]
        .as_object_mut()
        .unwrap()
        .remove("trackSeconds");
    m["items"][2]["trackSeconds"] = json!(20);
    assert_eq!(problem(&m), None, "a whole number in range is kept");
    m["items"][2]
        .as_object_mut()
        .unwrap()
        .remove("trackSeconds");
    assert_eq!(problem(&m), None);
    m["items"][2]["enabled"] = json!(true);
    assert_eq!(problem(&m), None, "music switched on");
    for bad in [json!(false), json!(1), json!("yes")] {
        m["items"][2]["enabled"] = bad.clone();
        assert_eq!(problem(&m), Some("bad music settings"), "{bad}");
    }
    m["items"][2].as_object_mut().unwrap().remove("enabled");
    m["items"][1]["enabled"] = json!(true);
    assert_eq!(
        problem(&m),
        Some("bad music settings"),
        "only a music item can switch music on"
    );
}

#[test]
fn media_pool_is_typed_bounded_and_checked_on_reopen() {
    let mut m = movie("pool");
    m["wanted"] = json!({ "seconds": 60, "scenes": 6 });
    assert_eq!(problem(&m), None);
    for bad in [
        json!({ "seconds": 0 }),
        json!({ "seconds": 901 }),
        json!({ "scenes": 61 }),
        json!({ "scenes": 2.5 }),
        json!({ "extra": 1 }),
        json!(5),
    ] {
        m["wanted"] = bad.clone();
        assert_eq!(problem(&m), Some("bad wanted length"), "{bad}");
    }
    m.as_object_mut().unwrap().remove("wanted");
    m["media"] = json!([{ "path": "/p/a.png", "media": "image", "note": "Anna", "role": "first" }, { "path": "/p/b.wav", "media": "audio", "label": "character-1", "placedBy": "plan", "everywhere": true }]);
    assert_eq!(problem(&m), None);
    // Prompt Forge's Director options on a reference medium.
    m["media"] = json!([{ "path": "/p/a.png", "media": "image", "label": "group-12", "who": [1, 2], "whoAxis": "y", "instructions": "both faces", "boxes": [{ "n": 1, "box": [0.1, 0.1, 0.4, 0.9] }] }]);
    assert_eq!(problem(&m), None);
    for bad in [
        json!([{ "path": "/p/a.png", "media": "image", "placedBy": "user" }]),
        json!([{ "path": "/p/a.png", "media": "image", "placedBy": true }]),
        json!([{ "path": "/p/a.png", "media": "image", "everywhere": false }]),
        json!([{ "path": "/p/a.png", "media": "pdf" }]),
        json!([{ "path": "/p/a.png", "media": "image", "extra": 1 }]),
        json!([{ "path": "/p/a.png", "media": "image", "role": "hero" }]),
        json!([{ "path": "/p/a.png", "media": "image", "who": [0] }]),
        json!([{ "path": "/p/a.png", "media": "image", "whoAxis": "x" }]),
        json!([{ "path": "/p/a.png", "media": "image", "boxes": [{ "n": 1, "box": [0, 0, 2, 1] }] }]),
        json!([{ "path": "/p/a.png", "media": "image", "instructions": "x".repeat(4001) }]),
        json!([{ "path": "/p/a.png", "media": "image" }, { "path": "/p/a.png", "media": "image" }]),
        json!((0..33)
            .map(|i| json!({ "path": format!("/p/{i}.png"), "media": "image" }))
            .collect::<Vec<_>>()),
    ] {
        m["media"] = bad.clone();
        assert_eq!(problem(&m), Some("bad media pool"), "{bad}");
    }
    let d = private();
    let files = private();
    let have = files.path().join("a.png");
    std::fs::write(&have, b"x").unwrap();
    let gone = files.path().join("gone.png");
    m["media"] = json!([{ "path": have.to_str().unwrap(), "media": "image" }, { "path": gone.to_str().unwrap(), "media": "image" }]);
    save(d.path(), &m.to_string()).unwrap();
    let r = check(d.path(), "pool").unwrap();
    assert_eq!(
        r["missing"],
        json!([{ "id": "brief", "kind": "reference", "path": gone.to_str().unwrap() }])
    );
}

#[test]
fn render_settings_shot_sampling_and_music_settings_follow_the_rules() {
    let mut m = movie("a");
    m["render"] = json!({ "source": "movie", "model": "LTX2/ltx.safetensors", "family": "ltx-2" });
    assert_eq!(problem(&m), None);
    for bad in [
        json!({ "source": "movie", "family": "ltx-2" }),
        json!({ "source": "movie", "model": "x", "family": "wan" }),
    ] {
        m["render"] = bad;
        assert!(
            problem(&m).is_some(),
            "a family needs its model and must be known"
        );
    }
    m["render"] = json!({ "source": "movie", "model": "MiniMaxH3/h3_turbo.safetensors", "resolution": "720p", "steps": 8, "cfg": 1 });
    m["items"][1]["sampling"] = json!({ "steps": 30, "cfg": 3.5 });
    let mut music = item("music", "music", &["brief"]);
    music["lyrics"] = json!("[Verse]\nla la");
    music["bpm"] = json!(90);
    music["language"] = json!("en");
    music["preset"] = json!("cinematic-orchestral");
    music["vocals"] = json!(true);
    m["items"].as_array_mut().unwrap().push(music);
    assert_eq!(problem(&m), None);
    m["render"]["source"] = json!("studio");
    assert_eq!(problem(&m), Some("bad render settings"));
    m["render"] = json!({ "source": "generate", "steps": 151 });
    assert_eq!(problem(&m), Some("bad render settings"));
    m["render"] = json!({ "source": "movie", "extra": 1 });
    assert_eq!(problem(&m), Some("bad render settings"));
    m["render"] = json!({ "source": "generate" });
    m["items"][1]["sampling"] = json!({ "steps": 7.5 });
    assert_eq!(problem(&m), Some("bad shot sampling"));
    m["items"][1]["sampling"] = json!({ "cfg": 31 });
    assert_eq!(problem(&m), Some("bad shot sampling"));
    m["items"][1]["sampling"] = json!({ "sampler": "euler" });
    assert_eq!(problem(&m), Some("bad shot sampling"));
    m["items"][1].as_object_mut().unwrap().remove("sampling");
    m["items"][0]["sampling"] = json!({ "steps": 8 });
    assert_eq!(problem(&m), Some("bad shot sampling"));
    m["items"][0].as_object_mut().unwrap().remove("sampling");
    m["items"][2]["bpm"] = json!(301);
    assert_eq!(problem(&m), Some("bad music settings"));
    m["items"][2]["bpm"] = json!(90);
    m["items"][2]["language"] = json!("EN");
    assert_eq!(problem(&m), Some("bad music settings"));
    m["items"][2]["language"] = json!("de");
    m["items"][2]["preset"] = json!("../x");
    assert_eq!(problem(&m), Some("bad music settings"));
    m["items"][2]["preset"] = json!("lofi");
    m["items"][1]["lyrics"] = json!("not a music item");
    assert_eq!(problem(&m), Some("bad music settings"));
    m["items"][1].as_object_mut().unwrap().remove("lyrics");
    assert_eq!(problem(&m), None);
}

#[test]
fn refmods_and_dials_follow_the_rules_of_the_video_compiler() {
    let row =
        json!({ "name": "Tria", "strength": 1, "description": "a singer", "kinds": ["image"] });
    let dial = json!({ "dial": "dials/h3_aura.safetensors", "strength": 1.5, "on": true });
    let mut m = movie("a");
    m["refmods"] = json!([row]);
    m["render"] = json!({ "source": "movie", "dials": [dial] });
    m["items"][1]["inputs"] = json!({ "refmods": [row] });
    m["items"][1]["dials"] = json!([]);
    assert_eq!(problem(&m), None);
    for bad in [
        json!([row, row]),
        json!([{ "name": "x", "strength": 0, "description": "" }]),
        json!([{ "name": "x", "strength": 1.5, "description": "" }]),
        json!([{ "name": "x", "strength": 1, "description": "", "path": "/x" }]),
        json!([{ "name": "x", "strength": 1, "description": "", "kinds": ["text"] }]),
    ] {
        m["refmods"] = bad.clone();
        assert_eq!(problem(&m), Some("bad RefMods"), "{bad}");
        m["refmods"] = json!([]);
        m["items"][1]["inputs"] = json!({ "refmods": bad });
        assert_eq!(problem(&m), Some("bad scene inputs"), "{bad}");
    }
    m["items"][1]["inputs"] =
        json!({ "first": { "path": "/a.png", "media": "image" }, "refmods": [row] });
    assert_eq!(problem(&m), Some("bad scene inputs"));
    m["items"][1].as_object_mut().unwrap().remove("inputs");
    m["items"][1]["dials"] = json!([{ "dial": "../x.safetensors", "strength": 1 }]);
    assert_eq!(problem(&m), Some("bad dials"));
    m["items"][1]["dials"] = json!(vec![dial.clone(); 9]);
    assert_eq!(problem(&m), Some("bad dials"));
    m["items"][1].as_object_mut().unwrap().remove("dials");
    m["render"]["dials"] = json!([{ "dial": "dials/a.safetensors", "strength": 99 }]);
    assert_eq!(problem(&m), Some("bad render settings"));
}

#[test]
fn a_forged_prompt_may_keep_what_it_was_written_from() {
    let mut m = movie("a");
    m["items"][1]["forged"] = json!(true);
    m["items"][1]["draft"] = json!("Anna runs.");
    m["items"][1]["forgedFrom"] = json!("1a2b");
    assert_eq!(problem(&m), None);
    m["items"][1]["forgedFrom"] = json!("x".repeat(65));
    assert_eq!(problem(&m), Some("bad Prompt Forge source"));
    m["items"][1].as_object_mut().unwrap().remove("forgedFrom");
    assert_eq!(problem(&m), Some("bad Prompt Forge source"));
    m["items"][1]["forgedFrom"] = json!("1a2b");
    m["items"][1].as_object_mut().unwrap().remove("forged");
    assert_eq!(problem(&m), Some("bad Prompt Forge source"));
}

#[test]
fn the_remake_mark_is_a_segment_only_true() {
    let mut m = movie("remake");
    m["items"][1]["remake"] = json!(true);
    assert_eq!(problem(&m), None);
    m["items"][1]["remake"] = json!(false);
    assert_eq!(problem(&m), Some("bad remake mark"));
    m["items"][1].as_object_mut().unwrap().remove("remake");
    m["items"][0]["remake"] = json!(true);
    assert_eq!(problem(&m), Some("seconds/continuity are segment-only"));
    m["items"][0].as_object_mut().unwrap().remove("remake");
    m["items"][1]["forged"] = json!(true);
    assert_eq!(problem(&m), None, "a Prompt Forge prompt");
    m["items"][1]["forged"] = json!(1);
    assert_eq!(problem(&m), Some("bad Prompt Forge mark"));
}

#[test]
fn saves_and_reopens_a_film_of_sixty_scenes() {
    let d = private();
    let mut m = movie("long");
    let items = m["items"].as_array_mut().unwrap();
    for n in 2..=60 {
        let mut seg = item(&format!("s{n}"), "segment", &["brief"]);
        seg["seconds"] = json!(10.0);
        seg["continuous"] = json!(false);
        items.push(seg);
    }
    let ids: Vec<String> = (1..=60).map(|n| format!("s{n}")).collect();
    let deps: Vec<&str> = ids.iter().map(String::as_str).collect();
    items.push(item("final", "assemble", &deps));
    let text = m.to_string();
    assert_eq!(save(d.path(), &text), Ok("long".into()));
    assert_eq!(open(d.path(), "long").unwrap(), text);
}

#[test]
fn an_unreadable_draft_is_kept_beside_the_movies_and_never_listed() {
    let d = private();
    let (one, two) = (
        keep_draft(d.path(), "{ broken").unwrap(),
        keep_draft(d.path(), "{ broken").unwrap(),
    );
    assert_ne!(one, two, "an earlier copy is never replaced");
    assert_eq!(std::fs::read_to_string(&one).unwrap(), "{ broken");
    assert_eq!(list(d.path()), json!({ "movies": [], "damaged": 0 }));
    assert_eq!(
        keep_draft(d.path(), &"x".repeat(MAX_BYTES + 1)),
        Err("MOVIE_TOO_LARGE".into())
    );
}

#[test]
fn a_removed_movie_leaves_the_list_but_not_the_disk() {
    let d = private();
    let text = movie("film1").to_string();
    for _ in 0..2 {
        save(d.path(), &text).unwrap();
        remove(d.path(), "film1").unwrap();
        assert_eq!(list(d.path()), json!({ "movies": [], "damaged": 0 }));
    }
    for name in ["film1.movie.json", "film1-1.movie.json"] {
        let kept = std::fs::read_to_string(d.path().join("removed").join(name)).unwrap();
        assert_eq!(kept, text);
    }
    assert_eq!(remove(d.path(), "film1"), Err("MOVIE_NOT_FOUND".into()));
    assert_eq!(remove(d.path(), "../film1"), Err("MOVIE_ID".into()));
}

#[test]
fn the_whole_movie_can_have_loras() {
    let mut m = movie("film1");
    m["render"] = json!({ "source": "movie", "loras": [{ "name": "style.safetensors", "strength": 0.7, "trigger": "neon noir" }] });
    assert_eq!(problem(&m), None);
    for bad in [
        json!([{ "name": "a", "strength": 5 }]),
        json!([{ "name": "a", "strength": 1 }, { "name": "a", "strength": 1 }]),
        json!([{ "name": "a", "strength": 1, "trigger": 3 }]),
        json!([{ "name": "a", "strength": 1, "trigger": "x".repeat(201) }]),
        json!("a"),
    ] {
        m["render"]["loras"] = bad;
        assert!(problem(&m).is_some());
    }
}

#[test]
fn a_result_names_its_continuity_session_only_by_a_plain_id() {
    let mut m = movie("session");
    m["items"][1]["revisions"] = json!([{ "n": 1, "text": "t", "result": { "outputId": "/out/a.mp4", "session": "mm-movie-1-c1" } }]);
    assert_eq!(problem(&m), None);
    for bad in [json!("../x"), json!(""), json!(7), json!("a".repeat(81))] {
        m["items"][1]["revisions"][0]["result"]["session"] = bad;
        assert_eq!(problem(&m), Some("bad revision entry"));
    }
}

/// `tests/movieManifest.test.ts` reads the same file: what the interface accepts must be storable. Until 0.5.2 a
/// film whose media belonged to cast members could not be saved.
#[test]
fn a_film_with_a_cast_and_scripted_dialogue_is_stored_as_the_interface_writes_it() {
    let text = include_str!("../../tests/fixtures/movie-cast.json");
    let film: Value = serde_json::from_str(text).unwrap();
    assert_eq!(problem(&film), None);
    let d = private();
    assert_eq!(save(d.path(), text).unwrap(), "cast-film");
    assert_eq!(open(d.path(), "cast-film").unwrap(), text);
    // The store drops nothing it does not know and still refuses nonsense.
    for (pointer, value) in [
        ("/media/0/characterId", json!("")),
        ("/media/2/sourceDuration", json!(-1)),
        ("/media/0/other", json!(1)),
    ] {
        let mut bad = film.clone();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        bad.pointer_mut(parent).unwrap()[key] = value;
        assert_eq!(problem(&bad), Some("bad media pool"), "{pointer}");
    }
    let mut plain = film.clone();
    plain["items"][1].as_object_mut().unwrap().remove("scripted");
    assert_eq!(problem(&plain), Some("bad dialogue"));
}
