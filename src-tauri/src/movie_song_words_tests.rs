use super::*;

fn tags(v: serde_json::Value) -> Option<String> {
    lyrics_in(v.as_object().unwrap())
}

#[test]
fn lyrics_come_from_the_songs_graph_or_its_tags() {
    let graph = r#"{"1":{"class_type":"CLIPLoader","inputs":{"clip":"a"}},"2":{"class_type":"X","inputs":{"lyrics":"[Verse 1]\nHello there"}}}"#;
    assert_eq!(
        tags(serde_json::json!({"PROMPT": graph, "lyrics": "other"})).as_deref(),
        Some("[Verse 1]\nHello there"),
        "a song made in DEAS"
    );
    assert_eq!(
        tags(serde_json::json!({"lyrics-eng": "One\r\nTwo\n"})).as_deref(),
        Some("One\nTwo")
    );
    assert_eq!(
        tags(serde_json::json!({"title": "x", "prompt": "no graph"})),
        None
    );
    assert_eq!(tags(serde_json::json!({"lyrics": "  "})), None);
    // A linked input is not text.
    assert_eq!(
        tags(serde_json::json!({"prompt": r#"{"2":{"inputs":{"lyrics":["3",0]}}}"#})),
        None
    );
}

#[test]
fn only_a_complete_whisper_folder_counts() {
    let models = tempfile::tempdir().unwrap();
    let roots = vec![models.path().to_path_buf()];
    assert_eq!(whisper(&roots), None);
    let dir = models.path().join("whisper/some-whisper");
    std::fs::create_dir_all(&dir).unwrap();
    for f in [
        "model.safetensors",
        "tokenizer.json",
        "preprocessor_config.json",
    ] {
        std::fs::write(dir.join(f), "x").unwrap();
    }
    assert_eq!(
        whisper(&roots),
        None,
        "still downloading: config.json comes last"
    );
    std::fs::write(dir.join("config.json"), r#"{"model_type":"bert"}"#).unwrap();
    assert_eq!(whisper(&roots), None);
    std::fs::write(dir.join("config.json"), r#"{"model_type":"whisper"}"#).unwrap();
    assert_eq!(whisper(&roots), Some(dir));
}

#[test]
fn the_best_installed_reader_is_used() {
    let models = tempfile::tempdir().unwrap();
    let roots = vec![models.path().to_path_buf()];
    let install = |pack: &Pack, short: bool| {
        assert_eq!(pack.files.last().unwrap().0, "config.json");
        let dir = models.path().join(DIR).join(pack.folder());
        std::fs::create_dir_all(&dir).unwrap();
        for (name, _, size) in pack.files {
            let size = size - u64::from(short && *name == "model.safetensors");
            std::fs::File::create(dir.join(name))
                .unwrap()
                .set_len(size)
                .unwrap();
        }
    };
    let kind = |known| match reader(&roots, known) {
        Ok(Reader::Qwen(_, hear)) => if hear.is_some() { "hear" } else { "times" }.to_string(),
        Ok(Reader::Whisper(_)) => "whisper".into(),
        Err(e) => e,
    };
    assert_eq!(kind(true), "MOVIE_WORDS_MISSING");
    install(&ALIGN, true);
    assert_eq!(kind(true), "MOVIE_WORDS_MISSING", "a file is too short");
    install(&ALIGN, false);
    assert_eq!((kind(true), kind(false)), ("times".into(), "times".into()));
    let dir = models.path().join("whisper/w");
    std::fs::create_dir_all(&dir).unwrap();
    for f in [
        "model.safetensors",
        "tokenizer.json",
        "preprocessor_config.json",
    ] {
        std::fs::write(dir.join(f), "x").unwrap();
    }
    std::fs::write(dir.join("config.json"), r#"{"model_type":"whisper"}"#).unwrap();
    assert_eq!(
        (kind(true), kind(false)),
        ("times".into(), "whisper".into())
    );
    install(&HEAR, false);
    assert_eq!((kind(true), kind(false)), ("hear".into(), "hear".into()));
    let s = status(&roots);
    assert!(s.times && s.hear && s.whisper);
}

#[test]
fn the_workers_answer_is_words_or_a_known_code() {
    assert_eq!(
        read_answer(br#"{"words": [[1.0, 1.25, "Hi"]]}"#).unwrap(),
        vec![(1.0, 1.25, "Hi".to_string())]
    );
    for (answer, code) in [
        (r#"{"error":"MOVIE_SONG_RUNTIME"}"#, "MOVIE_SONG_RUNTIME"),
        (r#"{"error":"MOVIE_SONG_OTHER"}"#, "MOVIE_SONG_OTHER"),
        (r#"{"error":"/home/me/secret"}"#, "MOVIE_SONG_WORDS"),
        ("Traceback", "MOVIE_SONG_WORDS"),
    ] {
        assert_eq!(read_answer(answer.as_bytes()).unwrap_err(), code);
    }
}

/// `DEAS_PYTHON`, `DEAS_MODELS` and `DEAS_SONG` name a managed Python, a models folder and a song; `DEAS_LYRICS=1` uses the song's own lyrics.
#[test]
#[ignore = "needs a lyrics model"]
fn live_song_words() {
    let var = |n| PathBuf::from(std::env::var(n).unwrap());
    let from = std::time::Instant::now();
    let lyrics = if std::env::var_os("DEAS_LYRICS").is_some() {
        let text = song_lyrics(&var("DEAS_SONG")).unwrap().unwrap();
        let sung = text.lines().filter(|l| !l.starts_with('['));
        sung.collect::<Vec<_>>().join("\n")
    } else {
        String::new()
    };
    let words = reader(&[var("DEAS_MODELS")], !lyrics.is_empty())
        .and_then(|r| listen(&var("DEAS_PYTHON"), &r, &var("DEAS_SONG"), "", &lyrics));
    let words = words.unwrap();
    println!(
        "{} words in {:.0} s",
        words.len(),
        from.elapsed().as_secs_f64()
    );
    println!("WORDS{}", serde_json::to_string(&words).unwrap());
}
