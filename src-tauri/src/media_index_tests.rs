use super::*;
use std::sync::atomic::AtomicBool;

const PARAMETERS: &str = "A dragon girl <lora:Scales:0.8> in a cave hoard\nNegative prompt: earrings\nSteps: 50, Sampler: euler sgm_uniform, CFG scale: 3.0, Seed: 1984267812, VAE: flux2-vae.safetensors, Size: 1888x1088, Model: MOSS/moss.safetensors";

fn graph() -> String {
    serde_json::json!({
        "1": {"class_type": "UNETLoader", "inputs": {"unet_name": "MOSS/graph.safetensors"}},
        "2": {"class_type": "LoraLoaderModelOnly", "inputs": {"model": ["1", 0], "lora_name": "first.safetensors", "strength_model": 1.0}},
        "3": {"class_type": "LoraLoaderModelOnly", "inputs": {"model": ["2", 0], "lora_name": "second.safetensors", "strength_model": 0.5}},
        "4": {"class_type": "CLIPTextEncode", "inputs": {"text": "graph prompt words", "clip": ["9", 0]}},
        "5": {"class_type": "CFGGuider", "inputs": {"model": ["3", 0], "positive": ["4", 0], "negative": ["4", 0], "cfg": 3.0}},
        "6": {"class_type": "RandomNoise", "inputs": {"noise_seed": 18446744073709551615u64}},
        "7": {"class_type": "KSamplerSelect", "inputs": {"sampler_name": "res_multistep"}},
        "8": {"class_type": "SamplerCustomAdvanced", "inputs": {"guider": ["5", 0], "noise": ["6", 0], "sampler": ["7", 0], "latent_image": ["10", 0]}},
        "10": {"class_type": "EmptySD3LatentImage", "inputs": {"width": 1024, "height": 768, "batch_size": 1}},
        "11": {"class_type": "LoraLoaderModelOnly", "inputs": {"model": ["1", 0], "lora_name": "unwired.safetensors", "strength_model": 1.0}}
    })
    .to_string()
}

fn png(path: &Path, width: u32, height: u32, texts: &[(&str, &str)]) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    for (key, value) in texts {
        encoder
            .add_text_chunk((*key).into(), (*value).into())
            .unwrap();
    }
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&vec![7u8; (width * height * 3) as usize])
        .unwrap();
}

fn no_family(_: &str) -> Option<String> {
    None
}

fn scan(store: &mut Store, root: &Path) -> ScanReport {
    let mut family = |model: &str| model.contains("graph").then(|| "flux-2".to_owned());
    store
        .scan(
            &[root.to_path_buf()],
            false,
            &mut family,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap()
}

fn query(scope: &Path) -> Query {
    Query {
        scope: scope.to_string_lossy().into_owned(),
        ..Default::default()
    }
}

/// Names below the scope; they carry the platform's separator, like a folder listing's.
fn paths(result: &QueryResult) -> Vec<String> {
    let mut names: Vec<String> = result
        .entries
        .iter()
        .map(|e| e.name.replace(std::path::MAIN_SEPARATOR, "/"))
        .collect();
    names.sort();
    names
}

#[test]
fn a1111_parameters_give_prompt_model_lora_seed_sampler_size() {
    let s = meta::summarize(&[("parameters".into(), PARAMETERS.into())]);
    assert_eq!(s.prompt.as_deref(), Some("A dragon girl  in a cave hoard"));
    assert_eq!(s.model.as_deref(), Some("MOSS/moss.safetensors"));
    assert_eq!(s.loras, vec!["Scales"]);
    assert_eq!(s.seed.as_deref(), Some("1984267812"));
    assert_eq!(s.sampler.as_deref(), Some("euler sgm_uniform"));
    assert_eq!((s.width, s.height), (Some(1888), Some(1088)));
}

#[test]
fn comfy_graph_follows_the_sampler_wiring_and_wins_for_model_seed_sampler() {
    let s = meta::summarize(&[("prompt".into(), graph())]);
    assert_eq!(s.model.as_deref(), Some("MOSS/graph.safetensors"));
    assert_eq!(
        s.loras,
        vec!["first.safetensors", "second.safetensors"],
        "the unwired LoRA is not part of the run"
    );
    assert_eq!(
        s.seed.as_deref(),
        Some("18446744073709551615"),
        "u64 seeds survive as text"
    );
    assert_eq!(s.sampler.as_deref(), Some("res_multistep"));
    assert_eq!(s.prompt.as_deref(), Some("graph prompt words"));
    assert_eq!((s.width, s.height), (Some(1024), Some(768)));
    // Both present: executed prompt text from the saver, literal model/seed/sampler from the graph.
    let both = meta::summarize(&[
        ("prompt".into(), graph()),
        ("parameters".into(), PARAMETERS.into()),
    ]);
    assert_eq!(
        both.prompt.as_deref(),
        Some("A dragon girl  in a cave hoard")
    );
    assert_eq!(both.model.as_deref(), Some("MOSS/graph.safetensors"));
    assert_eq!(
        both.loras,
        vec!["first.safetensors", "second.safetensors", "Scales"]
    );
    // The saver's short `<lora:first:1>` is the same file as the graph's `first.safetensors`.
    let short = PARAMETERS.replace("<lora:Scales:0.8>", "<lora:FIRST:1> <lora:Scales:0.8>");
    let merged = meta::summarize(&[
        (
            "prompt".into(),
            graph().replace("\"first.safetensors\"", "\"Sub/first.safetensors\""),
        ),
        ("parameters".into(), short),
    ]);
    assert_eq!(
        merged.loras,
        vec!["Sub/first.safetensors", "second.safetensors", "Scales"]
    );
    assert_eq!(both.sampler.as_deref(), Some("res_multistep"));
    // Legacy NaN tokens, an unrelated JSON document and plain text are tolerated.
    let nan = r#"{"1": {"class_type": "KSampler", "inputs": {"seed": 5, "sampler_name": "euler", "cfg": NaN, "model": ["2", 0], "positive": ["3", 0]}}, "2": {"class_type": "CheckpointLoaderSimple", "inputs": {"ckpt_name": "sd.safetensors"}}, "3": {"class_type": "CLIPTextEncode", "inputs": {"text": "NaN stays text"}}}"#;
    let s = meta::summarize(&[("prompt".into(), nan.into())]);
    assert_eq!(
        (s.model.as_deref(), s.seed.as_deref(), s.prompt.as_deref()),
        (Some("sd.safetensors"), Some("5"), Some("NaN stays text"))
    );
    assert_eq!(
        meta::summarize(&[
            ("prompt".into(), "{\"a\":1}".into()),
            ("comment".into(), "x".into())
        ]),
        meta::Summary::default()
    );
}

#[test]
fn swarm_parameters_are_read() {
    let swarm = r#"{"sui_image_params": {"prompt": "swarm words", "model": "sdxl", "seed": 42, "loras": "a,b", "width": 832, "height": 1216}}"#;
    let s = meta::summarize(&[("parameters".into(), swarm.into())]);
    assert_eq!(
        (s.prompt.as_deref(), s.model.as_deref(), s.seed.as_deref()),
        (Some("swarm words"), Some("sdxl"), Some("42"))
    );
    assert_eq!(s.loras, vec!["a", "b"]);
    assert_eq!((s.width, s.height), (Some(832), Some(1216)));
}

#[test]
fn header_probes_read_size_and_duration() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("a.png");
    png(&image, 12, 5, &[]);
    assert_eq!(meta::probe(&image), (Some((12, 5)), None));
    // WAV: 1 s of 8 kHz mono 16-bit.
    let wav = dir.path().join("a.wav");
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    bytes.extend(16u32.to_le_bytes());
    bytes.extend([1, 0, 1, 0]);
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend([2, 0, 16, 0]);
    bytes.extend(b"data");
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(vec![0u8; 16000]);
    std::fs::write(&wav, bytes).unwrap();
    assert_eq!(meta::probe(&wav), (None, Some(1.0)));
    // MP4: ftyp, a large mdat before moov, mvhd 8 s at 1000 Hz, tkhd 640x360.
    let boxed = |kind: &[u8], body: &[u8]| {
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend(kind);
        b.extend(body);
        b
    };
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&8000u32.to_be_bytes());
    let mut tkhd = vec![0u8; 84];
    tkhd[76..80].copy_from_slice(&(640u32 << 16).to_be_bytes());
    tkhd[80..84].copy_from_slice(&(360u32 << 16).to_be_bytes());
    let mut moov = boxed(b"mvhd", &mvhd);
    moov.extend(boxed(b"trak", &boxed(b"tkhd", &tkhd)));
    let mut file = boxed(b"ftyp", b"isom\0\0\x02\0isom");
    file.extend(boxed(b"mdat", &vec![1u8; 70_000]));
    file.extend(boxed(b"moov", &moov));
    let video = dir.path().join("a.mp4");
    std::fs::write(&video, file).unwrap();
    assert_eq!(meta::probe(&video), (Some((640, 360)), Some(8.0)));
    // Unknown or truncated headers claim nothing.
    std::fs::write(dir.path().join("b.png"), b"\x89PNG").unwrap();
    assert_eq!(meta::probe(&dir.path().join("b.png")), (None, None));
}

#[test]
fn fingerprint_is_content_based_and_reads_head_and_tail_only() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a.bin"), dir.path().join("b.bin"));
    let mut data = vec![3u8; 300_000];
    std::fs::write(&a, &data).unwrap();
    std::fs::write(&b, &data).unwrap();
    assert_eq!(fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
    data[299_999] = 4; // tail block
    std::fs::write(&b, &data).unwrap();
    assert_ne!(fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
    let mut middle = vec![3u8; 300_000];
    middle[150_000] = 9; // outside both blocks: same fingerprint by design
    std::fs::write(&b, &middle).unwrap();
    assert_eq!(fingerprint(&a).unwrap(), fingerprint(&b).unwrap());
}

#[test]
fn scope_ranges_and_fts_terms_are_literal() {
    assert_eq!(
        scope_range("/out"),
        ("/out/".to_owned(), "/out0".to_owned())
    );
    assert_eq!(scope_range("/"), ("/".to_owned(), "0".to_owned()));
    assert_eq!(
        scope_range(r"C:\out"),
        (r"C:\out\".to_owned(), r"C:\out]".to_owned())
    );
    assert_eq!(
        fts_query("  dragon \"cave OR  "),
        Some("\"dragon\"* \"\"\"cave\"* \"OR\"*".to_owned())
    );
    assert_eq!(fts_query("  "), None);
    assert_eq!(like("50%_a\\"), "50\\%\\_a\\\\");
}

#[test]
fn scan_is_incremental_and_drops_vanished_files() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let nested = media.path().join("raw/2026");
    std::fs::create_dir_all(&nested).unwrap();
    png(&nested.join("one.png"), 4, 4, &[("prompt", &graph())]);
    png(
        &media.path().join("two.png"),
        8,
        2,
        &[("parameters", PARAMETERS)],
    );
    std::fs::write(media.path().join("notes.txt"), b"not media").unwrap();
    std::fs::write(media.path().join(".hidden.png"), b"x").unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let first = scan(&mut store, media.path());
    assert_eq!(
        (first.scanned, first.indexed, first.unchanged, first.removed),
        (2, 2, 0, 0)
    );
    let again = scan(&mut store, media.path());
    assert_eq!(
        (again.indexed, again.unchanged),
        (0, 2),
        "unchanged size/mtime is skipped"
    );
    let all = store.query(&query(media.path())).unwrap();
    assert_eq!(paths(&all), vec!["raw/2026/one.png", "two.png"]);
    assert_eq!(all.total, 2);
    let model = |value: &str, count| Bucket {
        value: value.into(),
        count,
    };
    assert_eq!(
        all.facets.model,
        vec![
            model("MOSS/graph.safetensors", 1),
            model("MOSS/moss.safetensors", 1)
        ]
    );
    assert_eq!(all.facets.family, vec![model("", 1), model("flux-2", 1)]);
    assert_eq!(all.facets.media, vec![model("image", 2)]);
    assert_eq!(all.facets.rating, vec![model("0", 2)]);
    // Scoped to a subfolder.
    assert_eq!(
        paths(&store.query(&query(&media.path().join("raw"))).unwrap()),
        vec!["2026/one.png"]
    );
    std::fs::remove_file(media.path().join("two.png")).unwrap();
    let gone = scan(&mut store, media.path());
    assert_eq!(gone.removed, 1);
    assert_eq!(store.status().unwrap().files, 1);
    // Rebuild clears the cache and indexes again.
    let rebuilt = store
        .scan(
            &[media.path().to_path_buf()],
            true,
            &mut no_family,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!((rebuilt.indexed, rebuilt.unchanged), (1, 0));
    // Nested roots are walked once.
    let nested = store
        .scan(
            &[
                media.path().join("raw"),
                media.path().to_path_buf(),
                media.path().join("raw"),
            ],
            false,
            &mut no_family,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
    assert_eq!((nested.scanned, nested.unchanged), (1, 1));
    // A cancelled scan stops and removes nothing.
    let cancelled = store
        .scan(
            &[media.path().to_path_buf()],
            false,
            &mut no_family,
            &mut |_, _| {},
            &AtomicBool::new(true),
        )
        .unwrap();
    assert!(cancelled.cancelled);
    assert_eq!(store.status().unwrap().files, 1);
}

#[test]
fn user_data_is_searchable_faceted_and_backed_up() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let (a, b, c) = (
        media.path().join("a.png"),
        media.path().join("b.png"),
        media.path().join("c.png"),
    );
    png(&a, 2, 2, &[("prompt", &graph())]);
    png(&b, 2, 2, &[("parameters", PARAMETERS)]);
    png(&c, 3, 3, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let change = |paths: Vec<String>, rating, add: &[&str], notes: Option<&str>| Change {
        paths,
        rating,
        add_tags: add.iter().map(|t| t.to_string()).collect(),
        remove_tags: vec![],
        notes: notes.map(str::to_owned),
        review: None,
        release: None,
        remove_release: None,
        set_override: None,
        clear_override: None,
    };
    let set = store
        .set(
            &change(
                vec![text(&a), text(&b)],
                Some(4),
                &[" Keeper ", "release  v1"],
                None,
            ),
            &mut no_family,
        )
        .unwrap();
    assert_eq!(set[0].rating, Some(4));
    assert_eq!(
        set[0].tags,
        vec!["Keeper", "release v1"],
        "whitespace collapsed, order by tag"
    );
    store
        .set(
            &change(
                vec![text(&b)],
                Some(5),
                &["keeper"],
                Some(" tail scales look right "),
            ),
            &mut no_family,
        )
        .unwrap();
    let got = store.get(&[text(&b), text(&c)]).unwrap();
    assert_eq!(
        got[0],
        ItemData {
            path: text(&b),
            rating: Some(5),
            tags: vec!["Keeper".into(), "release v1".into()],
            notes: "tail scales look right".into(),
            review: None,
            releases: vec![],
            sources: vec![],
            uses: vec![],
            overrides: BTreeMap::new(),
        }
    );
    assert_eq!(
        got[1],
        ItemData {
            path: text(&c),
            rating: None,
            tags: vec![],
            notes: String::new(),
            review: None,
            releases: vec![],
            sources: vec![],
            uses: vec![],
            overrides: BTreeMap::new(),
        }
    );
    // FTS over prompt, tags, notes, LoRAs, model and a plain name substring.
    let search = |text: &str| {
        paths(
            &store
                .query(&Query {
                    text: text.into(),
                    ..query(media.path())
                })
                .unwrap(),
        )
    };
    assert_eq!(search("dragon cave"), vec!["b.png"]);
    assert_eq!(search("relea"), vec!["a.png", "b.png"]);
    assert_eq!(search("scales"), vec!["b.png"], "notes are searchable");
    assert_eq!(search("second"), vec!["a.png"], "LoRA names are searchable");
    assert_eq!(search("c.pn"), vec!["c.png"]);
    assert_eq!(
        search("\"OR"),
        Vec::<String>::new(),
        "FTS syntax is literal"
    );
    // Facets count without their own filter; other filters apply.
    let rated = store
        .query(&Query {
            rating: Some(5),
            ..query(media.path())
        })
        .unwrap();
    assert_eq!(paths(&rated), vec!["b.png"]);
    let bucket = |value: &str, count| Bucket {
        value: value.into(),
        count,
    };
    assert_eq!(
        rated.facets.rating,
        vec![bucket("5", 1), bucket("4", 1), bucket("0", 1)]
    );
    assert_eq!(
        rated.facets.tag,
        vec![bucket("Keeper", 1), bucket("release v1", 1)]
    );
    let tagged = store
        .query(&Query {
            tag: Some("keeper".into()),
            ..query(media.path())
        })
        .unwrap();
    assert_eq!(
        paths(&tagged),
        vec!["a.png", "b.png"],
        "tags match case-insensitively"
    );
    let lora = store
        .query(&Query {
            lora: Some("Scales".into()),
            ..query(media.path())
        })
        .unwrap();
    assert_eq!(paths(&lora), vec!["b.png"]);
    assert_eq!(lora.facets.lora.len(), 3);
    let unrated = store
        .query(&Query {
            rating: Some(0),
            ..query(media.path())
        })
        .unwrap();
    assert_eq!(paths(&unrated), vec!["c.png"]);
    // Clearing everything removes the item row.
    store
        .set(
            &Change {
                paths: vec![text(&a)],
                rating: Some(0),
                add_tags: vec![],
                remove_tags: vec!["keeper".into(), "RELEASE V1".into()],
                notes: None,
                review: None,
                release: None,
                remove_release: None,
                set_override: None,
                clear_override: None,
            },
            &mut no_family,
        )
        .unwrap();
    assert_eq!(store.status().unwrap().items, 1);
    // Validation happens before anything is written.
    assert!(store
        .set(&change(vec![text(&a)], Some(6), &[], None), &mut no_family)
        .is_err());
    assert!(store
        .set(
            &change(vec![text(&a)], None, &["bad\u{7}tag"], None),
            &mut no_family
        )
        .is_err());
    assert!(store
        .set(
            &change(
                vec![text(&media.path().join("missing.png"))],
                Some(1),
                &[],
                None
            ),
            &mut no_family
        )
        .is_err());
    assert!(store
        .set(&change(vec![], Some(1), &[], None), &mut no_family)
        .is_err());
    // Every change wrote the backup.
    let latest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(data.path().join(BACKUPS).join(LATEST)).unwrap(),
    )
    .unwrap();
    assert_eq!(latest["format"], FORMAT);
    assert_eq!(latest["items"].as_array().unwrap().len(), 1);
    assert_eq!(latest["items"][0]["rating"], 5);
    assert_eq!(
        std::fs::read_dir(data.path().join(BACKUPS))
            .unwrap()
            .count(),
        2,
        "latest plus today's copy"
    );
}

#[test]
fn set_indexes_files_outside_scanned_folders() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let file = media.path().join("ext.png");
    png(&file, 2, 2, &[("parameters", PARAMETERS)]);
    let mut store = Store::open(data.path()).unwrap();
    store
        .set(
            &Change {
                paths: vec![file.to_string_lossy().into()],
                rating: Some(3),
                add_tags: vec![],
                remove_tags: vec![],
                notes: None,
                review: None,
                release: None,
                remove_release: None,
                set_override: None,
                clear_override: None,
            },
            &mut no_family,
        )
        .unwrap();
    let found = store
        .query(&Query {
            text: "dragon".into(),
            ..query(media.path())
        })
        .unwrap();
    assert_eq!(paths(&found), vec!["ext.png"]);
}

#[test]
fn user_data_follows_moves_inside_and_outside_deas() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    std::fs::create_dir(media.path().join("starred")).unwrap();
    let (a, b) = (media.path().join("a.png"), media.path().join("b.png"));
    png(&a, 2, 2, &[]);
    png(&b, 6, 6, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    store
        .set(
            &Change {
                paths: vec![text(&a), text(&b)],
                rating: Some(2),
                add_tags: vec!["kept".into()],
                remove_tags: vec![],
                notes: None,
                review: None,
                release: None,
                remove_release: None,
                set_override: None,
                clear_override: None,
            },
            &mut no_family,
        )
        .unwrap();
    // DEAS move: rows follow at once.
    let starred = media.path().join("starred/a.png");
    std::fs::rename(&a, &starred).unwrap();
    store.relocate(&text(&a), &text(&starred)).unwrap();
    assert_eq!(store.get(&[text(&starred)]).unwrap()[0].rating, Some(2));
    assert_eq!(
        paths(
            &store
                .query(&Query {
                    text: "kept".into(),
                    ..query(media.path())
                })
                .unwrap()
        ),
        vec!["b.png", "starred/a.png"]
    );
    // Outside move: the next scan re-associates by fingerprint.
    let elsewhere = media.path().join("moved-by-hand.png");
    std::fs::rename(&b, &elsewhere).unwrap();
    let report = scan(&mut store, media.path());
    assert_eq!(report.reassociated, 1);
    assert_eq!(
        store.get(&[text(&elsewhere)]).unwrap()[0].tags,
        vec!["kept"]
    );
    // Trash keeps user data, permanent deletion drops it.
    store.forget(&text(&elsewhere), true).unwrap();
    assert_eq!(store.status().unwrap().items, 2);
    store.forget(&text(&starred), false).unwrap();
    assert_eq!(store.status().unwrap().items, 1);
    assert_eq!(store.status().unwrap().files, 0);
}

#[test]
fn ambiguous_fingerprints_do_not_re_associate() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let a = media.path().join("a.png");
    png(&a, 2, 2, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    store
        .set(
            &Change {
                paths: vec![a.to_string_lossy().into()],
                rating: Some(1),
                add_tags: vec![],
                remove_tags: vec![],
                notes: None,
                review: None,
                release: None,
                remove_release: None,
                set_override: None,
                clear_override: None,
            },
            &mut no_family,
        )
        .unwrap();
    std::fs::copy(&a, media.path().join("copy1.png")).unwrap();
    std::fs::rename(&a, media.path().join("copy2.png")).unwrap();
    assert_eq!(scan(&mut store, media.path()).reassociated, 0);
}

#[test]
fn restore_replaces_user_data_and_snapshots_the_current_state() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let (a, b) = (media.path().join("a.png"), media.path().join("b.png"));
    png(&a, 2, 2, &[]);
    png(&b, 4, 4, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    store
        .set(
            &Change {
                paths: vec![text(&a)],
                rating: Some(5),
                add_tags: vec![],
                remove_tags: vec![],
                notes: None,
                review: None,
                release: None,
                remove_release: None,
                set_override: None,
                clear_override: None,
            },
            &mut no_family,
        )
        .unwrap();
    let backup = serde_json::json!({
        "format": FORMAT, "version": 1, "exported": 0,
        "items": [
            {"path": text(&b), "fingerprint": fingerprint(&b).unwrap(), "tags": ["from backup"], "notes": "n"},
            {"path": text(&media.path().join("gone.png")), "fingerprint": "00", "rating": 3}
        ]
    })
    .to_string();
    let report = store.restore(&backup).unwrap();
    assert_eq!((report.restored, report.unmatched), (2, 1));
    let snapshot = report.snapshot.expect("current data saved first");
    assert!(std::fs::read_to_string(&snapshot)
        .unwrap()
        .contains("\"rating\": 5"));
    assert_eq!(store.get(&[text(&a)]).unwrap()[0].rating, None);
    assert_eq!(
        paths(
            &store
                .query(&Query {
                    text: "backup".into(),
                    ..query(media.path())
                })
                .unwrap()
        ),
        vec!["b.png"]
    );
    // Foreign or newer documents are refused and change nothing.
    assert!(store
        .restore(r#"{"format":"other","version":1,"exported":0,"items":[]}"#)
        .is_err());
    assert!(store
        .restore(&backup.replace("\"version\":1", "\"version\":9"))
        .is_err());
    assert!(store
        .restore(&backup.replace("\"notes\":\"n\"", "\"notes\":\"n\",\"rating\":7"))
        .is_err());
    assert_eq!(store.status().unwrap().items, 2);
}

#[test]
fn review_keep_is_user_data_a_filter_and_a_facet() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let (a, b) = (media.path().join("a.png"), media.path().join("b.png"));
    png(&a, 2, 2, &[]);
    png(&b, 4, 4, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let review = |paths: Vec<String>, value: &str| Change {
        paths,
        rating: None,
        add_tags: vec![],
        remove_tags: vec![],
        notes: None,
        review: Some(value.into()),
        release: None,
        remove_release: None,
        set_override: None,
        clear_override: None,
    };
    let kept = store
        .set(&review(vec![text(&a)], "keep"), &mut no_family)
        .unwrap();
    assert_eq!(kept[0].review.as_deref(), Some("keep"));
    assert_eq!(store.status().unwrap().items, 1, "keep alone is user data");
    let only = store
        .query(&Query {
            review: Some("keep".into()),
            ..query(media.path())
        })
        .unwrap();
    assert_eq!(paths(&only), vec!["a.png"]);
    let bucket = |value: &str, count| Bucket {
        value: value.into(),
        count,
    };
    assert_eq!(only.facets.review, vec![bucket("keep", 1), bucket("", 1)]);
    let open = store
        .query(&Query {
            review: Some(String::new()),
            ..query(media.path())
        })
        .unwrap();
    assert_eq!(paths(&open), vec!["b.png"]);
    assert!(store
        .set(&review(vec![text(&a)], "reject"), &mut no_family)
        .is_err());
    let latest = std::fs::read_to_string(data.path().join(BACKUPS).join(LATEST)).unwrap();
    assert!(latest.contains("\"review\": \"keep\"") && latest.contains("\"version\": 4"));
    // Clearing the only data removes the item.
    store
        .set(&review(vec![text(&a)], ""), &mut no_family)
        .unwrap();
    assert_eq!(store.status().unwrap().items, 0);
    // A backup with the state restores it; an unknown state is refused.
    let backup = serde_json::json!({"format": FORMAT, "version": 2, "exported": 0, "items": [
        {"path": text(&b), "fingerprint": fingerprint(&b).unwrap(), "review": "keep"}]})
    .to_string();
    store.restore(&backup).unwrap();
    assert_eq!(
        store.get(&[text(&b)]).unwrap()[0].review.as_deref(),
        Some("keep")
    );
    assert!(store
        .restore(&backup.replace("\"keep\"", "\"maybe\""))
        .is_err());
}

#[test]
fn a_version_1_index_is_migrated_and_keeps_its_data() {
    let data = tempfile::tempdir().unwrap();
    {
        let db = rusqlite::Connection::open(data.path().join(FILE)).unwrap();
        db.execute_batch(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, fingerprint TEXT NOT NULL,
               rating INTEGER CHECK (rating IS NULL OR rating BETWEEN 1 AND 5), notes TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL);
             INSERT INTO items (path, fingerprint, rating, updated) VALUES ('/x/a.png', 'ff', 3, 1);
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let store = Store::open(data.path()).unwrap();
    let item = &store.get(&["/x/a.png".into()]).unwrap()[0];
    assert_eq!((item.rating, item.review.clone()), (Some(3), None));
    let version: i64 = store
        .db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA);
    drop(store);
    Store::open(data.path()).unwrap();
}

#[test]
fn a_newer_schema_is_refused() {
    let data = tempfile::tempdir().unwrap();
    drop(Store::open(data.path()).unwrap());
    rusqlite::Connection::open(data.path().join(FILE))
        .unwrap()
        .execute_batch("PRAGMA user_version = 9")
        .unwrap();
    assert!(Store::open(data.path()).is_err());
}

#[test]
fn index_commands_are_registered_and_permitted() {
    let main = include_str!("main.rs");
    let permissions = include_str!("../permissions/media.toml");
    for command in [
        "native_media_index_get",
        "native_media_index_set",
        "native_media_index_query",
        "native_media_index_status",
        "native_media_index_scan",
        "native_media_index_cancel",
        "native_media_index_restore",
    ] {
        assert!(
            main.contains(&format!("deas::{command},")),
            "{command} registered"
        );
        assert!(
            permissions.contains(&format!("\"{command}\"")),
            "{command} permitted"
        );
    }
}

#[test]
fn release_records_are_user_data_a_filter_and_a_facet() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let (a, b) = (media.path().join("a.png"), media.path().join("b.png"));
    png(&a, 2, 2, &[]);
    png(&b, 4, 4, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let with_release = |release: Release| Change {
        paths: vec![text(&a)],
        rating: None,
        add_tags: vec![],
        remove_tags: vec![],
        notes: None,
        review: None,
        release: Some(release),
        remove_release: None,
        set_override: None,
        clear_override: None,
    };
    let release = Release {
        platform: "Civitai".into(),
        url: "https://civitai.red/posts/1".into(),
        posted: "2026-12-19".into(),
        note: String::new(),
    };
    store
        .set(&with_release(release.clone()), &mut no_family)
        .unwrap();
    assert_eq!(
        store.get(&[text(&a)]).unwrap()[0].releases,
        vec![release.clone()]
    );
    assert_eq!(
        store.status().unwrap().items,
        1,
        "a release alone is user data"
    );
    assert_eq!(
        paths(
            &store
                .query(&Query {
                    posted: Some("Civitai".into()),
                    ..query(media.path())
                })
                .unwrap()
        ),
        vec!["a.png"]
    );
    assert_eq!(
        paths(
            &store
                .query(&Query {
                    posted: Some(String::new()),
                    ..query(media.path())
                })
                .unwrap()
        ),
        vec!["b.png"]
    );
    // Both buckets have count 1, so ORDER BY 2 DESC, 1 puts "" before "Civitai".
    let bucket = |value: &str, count| Bucket {
        value: value.into(),
        count,
    };
    assert_eq!(
        store.query(&query(media.path())).unwrap().facets.posted,
        vec![bucket("", 1), bucket("Civitai", 1)]
    );
    // Upsert for the same platform (case-insensitively) replaces the record.
    let mut lower = release.clone();
    lower.platform = "civitai".into();
    store.set(&with_release(lower), &mut no_family).unwrap();
    let upserted = store.get(&[text(&a)]).unwrap()[0].releases.clone();
    assert_eq!(upserted.len(), 1);
    assert_eq!(upserted[0].url, release.url);
    assert_eq!(upserted[0].posted, release.posted);
    let latest = std::fs::read_to_string(data.path().join(BACKUPS).join(LATEST)).unwrap();
    assert!(latest.contains("\"releases\""), "backup holds the release");
    for invalid in [
        Release {
            platform: "Civitai".into(),
            url: "ftp://x".into(),
            posted: String::new(),
            note: String::new(),
        },
        Release {
            platform: "Civitai".into(),
            url: "https://a b".into(),
            posted: String::new(),
            note: String::new(),
        },
        Release {
            platform: "Civitai".into(),
            url: String::new(),
            posted: "2026-13-01".into(),
            note: String::new(),
        },
        Release {
            platform: String::new(),
            url: String::new(),
            posted: String::new(),
            note: String::new(),
        },
    ] {
        assert!(store.set(&with_release(invalid), &mut no_family).is_err());
    }
    assert_eq!(
        store.get(&[text(&a)]).unwrap()[0].releases.len(),
        1,
        "invalid changes write nothing"
    );
    store
        .set(
            &Change {
                paths: vec![text(&a)],
                rating: None,
                add_tags: vec![],
                remove_tags: vec![],
                notes: None,
                review: None,
                release: None,
                remove_release: Some("Civitai".into()),
                set_override: None,
                clear_override: None,
            },
            &mut no_family,
        )
        .unwrap();
    assert!(store.get(&[text(&a)]).unwrap()[0].releases.is_empty());
    assert_eq!(
        store.status().unwrap().items,
        0,
        "removing the only release removes the item"
    );
}

#[test]
fn provenance_links_exports_to_sources_and_survives_moves_and_restore() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let (src1, src2, out) = (
        media.path().join("src1.png"),
        media.path().join("src2.png"),
        media.path().join("out.png"),
    );
    png(&src1, 2, 2, &[]);
    png(&src2, 3, 3, &[]);
    png(&out, 4, 4, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    store
        .derive(
            &text(&out),
            &[text(&src1), text(&src2), "/missing/x.png".into()],
            "join",
        )
        .unwrap();
    assert_eq!(
        store.get(&[text(&out)]).unwrap()[0].sources,
        vec![
            Link {
                path: text(&src1),
                kind: "join".into()
            },
            Link {
                path: text(&src2),
                kind: "join".into()
            },
        ]
    );
    assert_eq!(
        store.get(&[text(&src1)]).unwrap()[0].uses,
        vec![Link {
            path: text(&out),
            kind: "join".into()
        }]
    );
    assert_eq!(store.status().unwrap().items, 3);
    // A DEAS move keeps the links: they hang off the item id, not the path.
    let out2 = media.path().join("out2.png");
    std::fs::rename(&out, &out2).unwrap();
    store.relocate(&text(&out), &text(&out2)).unwrap();
    assert_eq!(store.get(&[text(&out2)]).unwrap()[0].sources.len(), 2);
    // The exported backup restores the links by path.
    let backup_text = std::fs::read_to_string(data.path().join(BACKUPS).join(LATEST)).unwrap();
    store.restore(&backup_text).unwrap();
    assert_eq!(store.get(&[text(&out2)]).unwrap()[0].sources.len(), 2);
    assert_eq!(
        store.get(&[text(&src2)]).unwrap()[0].uses,
        vec![Link {
            path: text(&out2),
            kind: "join".into()
        }]
    );
    assert!(store
        .derive(&text(&out2), &[text(&src1)], "Bad Kind")
        .is_err());
    assert!(store.derive(&text(&out2), &[], "join").is_err());
}

#[test]
fn metadata_overrides_win_in_search_filters_and_facets_and_survive_rebuild_and_restore() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let (a, b) = (media.path().join("a.png"), media.path().join("b.png"));
    png(&a, 2, 2, &[("parameters", PARAMETERS)]);
    png(&b, 3, 3, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let edit = |paths: Vec<String>, set: Option<(&str, &str)>, clear: Option<&str>| Change {
        paths,
        rating: None,
        add_tags: vec![],
        remove_tags: vec![],
        notes: None,
        review: None,
        release: None,
        remove_release: None,
        set_override: set.map(|(key, value)| Override {
            key: key.into(),
            value: value.into(),
        }),
        clear_override: clear.map(str::to_owned),
    };
    // A file with no metadata of its own (e.g. a Suno track) gets model, family and prompt.
    for (key, value) in [
        ("model", "suno-v4"),
        ("family", "suno"),
        ("prompt", "  late night synthwave "),
    ] {
        store
            .set(
                &edit(vec![text(&b)], Some((key, value)), None),
                &mut no_family,
            )
            .unwrap();
    }
    let got = store.get(&[text(&b)]).unwrap();
    assert_eq!(
        got[0].overrides,
        BTreeMap::from([
            ("family".to_owned(), "suno".to_owned()),
            ("model".to_owned(), "suno-v4".to_owned()),
            ("prompt".to_owned(), "late night synthwave".to_owned()),
        ]),
        "values are trimmed"
    );
    // An edited prompt replaces the file's own in search.
    store
        .set(
            &edit(vec![text(&a)], Some(("prompt", "castle keep")), None),
            &mut no_family,
        )
        .unwrap();
    let check = |store: &Store| {
        let search = |text: &str| {
            paths(
                &store
                    .query(&Query {
                        text: text.into(),
                        ..query(media.path())
                    })
                    .unwrap(),
            )
        };
        assert_eq!(search("synthwave"), vec!["b.png"]);
        assert_eq!(
            search("suno"),
            vec!["b.png"],
            "the edited model is searchable"
        );
        assert_eq!(search("castle"), vec!["a.png"]);
        assert_eq!(
            search("dragon"),
            Vec::<String>::new(),
            "the edited prompt wins"
        );
        let by_model = store
            .query(&Query {
                model: Some("suno-v4".into()),
                ..query(media.path())
            })
            .unwrap();
        assert_eq!(paths(&by_model), vec!["b.png"]);
        assert!(by_model.facets.model.contains(&Bucket {
            value: "suno-v4".into(),
            count: 1
        }));
        assert_eq!(by_model.facets.model.len(), 2, "a keeps its own model");
        let by_family = store
            .query(&Query {
                family: Some("suno".into()),
                ..query(media.path())
            })
            .unwrap();
        assert_eq!(paths(&by_family), vec!["b.png"]);
        assert!(by_family.facets.family.contains(&Bucket {
            value: "suno".into(),
            count: 1
        }));
    };
    check(&store);
    // Rebuild clears the metadata cache only; the edits are user data.
    store
        .scan(
            &[media.path().to_path_buf()],
            true,
            &mut no_family,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
    check(&store);
    // Invalid edits change nothing.
    let items = store.status().unwrap().items;
    for bad in [
        edit(vec![text(&a)], Some(("steps", "30")), None),
        edit(vec![text(&a)], Some(("seed", "   ")), None),
        edit(vec![text(&a)], Some(("seed", "1\u{7}")), None),
        edit(
            vec![text(&a)],
            Some(("prompt", &"x".repeat(MAX_OVERRIDE + 1))),
            None,
        ),
        edit(vec![text(&a)], None, Some("steps")),
    ] {
        assert!(store.set(&bad, &mut no_family).is_err());
    }
    assert_eq!(store.status().unwrap().items, items);
    assert_eq!(store.get(&[text(&a)]).unwrap()[0].overrides.len(), 1);
    // The backup carries the edits; a file whose only user data is an edit is restored.
    let latest = std::fs::read_to_string(data.path().join(BACKUPS).join(LATEST)).unwrap();
    assert!(latest.contains("\"overrides\"") && latest.contains("synthwave"));
    for key in ["model", "family", "prompt"] {
        store
            .set(&edit(vec![text(&b)], None, Some(key)), &mut no_family)
            .unwrap();
    }
    assert_eq!(store.status().unwrap().items, 1, "b held only edits");
    store.restore(&latest).unwrap();
    assert_eq!(store.get(&[text(&b)]).unwrap()[0].overrides.len(), 3);
    check(&store);
    // Clearing the edited prompt brings the file's own back.
    store
        .set(&edit(vec![text(&a)], None, Some("prompt")), &mut no_family)
        .unwrap();
    assert_eq!(
        paths(
            &store
                .query(&Query {
                    text: "dragon".into(),
                    ..query(media.path())
                })
                .unwrap()
        ),
        vec!["a.png"]
    );
    // A backup with an invalid edit is refused and changes nothing.
    let bad = serde_json::json!({"format": FORMAT, "version": 4, "exported": 0, "items": [
        {"path": text(&a), "fingerprint": fingerprint(&a).unwrap(), "overrides": {"steps": "30"}}]})
    .to_string();
    assert!(store.restore(&bad).is_err());
    assert_eq!(store.get(&[text(&b)]).unwrap()[0].overrides.len(), 3);
}

#[test]
fn a_version_3_index_gains_the_overrides_table() {
    let data = tempfile::tempdir().unwrap();
    drop(Store::open(data.path()).unwrap());
    rusqlite::Connection::open(data.path().join(FILE))
        .unwrap()
        .execute_batch("DROP TABLE item_overrides; PRAGMA user_version = 3;")
        .unwrap();
    let store = Store::open(data.path()).unwrap();
    let version: i64 = store
        .db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA);
    assert_eq!(
        store.get(&["/x/a.png".into()]).unwrap()[0].overrides,
        BTreeMap::new()
    );
}

/// `DEAS_LIVE_MEDIA=<folder> cargo test --lib live_media_index -- --ignored --nocapture`: read-only
/// scan of a real folder into a scratch index; prints timing and facet heads.
#[test]
#[ignore]
fn live_media_index() {
    let Some(root) = std::env::var_os("DEAS_LIVE_MEDIA") else {
        return;
    };
    let data = tempfile::tempdir().unwrap();
    let mut store = Store::open(data.path()).unwrap();
    let models: Vec<PathBuf> = std::env::var_os("DEAS_LIVE_MODELS")
        .map(|m| vec![PathBuf::from(m)])
        .unwrap_or_default();
    let mut family = family_resolver(models);
    let started = std::time::Instant::now();
    let report = store
        .scan(
            &[PathBuf::from(&root)],
            false,
            &mut family,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
    let first = started.elapsed();
    let started = std::time::Instant::now();
    let again = store
        .scan(
            &[PathBuf::from(&root)],
            false,
            &mut family,
            &mut |_, _| {},
            &AtomicBool::new(false),
        )
        .unwrap();
    println!(
        "first {report:?} in {first:?}; again {again:?} in {:?}",
        started.elapsed()
    );
    let started = std::time::Instant::now();
    let all = store
        .query(&Query {
            scope: root.to_string_lossy().into(),
            ..Default::default()
        })
        .unwrap();
    println!("query total={} in {:?}", all.total, started.elapsed());
    for (name, buckets) in [
        ("media", &all.facets.media),
        ("model", &all.facets.model),
        ("lora", &all.facets.lora),
        ("family", &all.facets.family),
        ("month", &all.facets.month),
    ] {
        println!(
            "{name}: {:?}",
            buckets
                .iter()
                .take(6)
                .map(|b| format!("{}={}", b.value, b.count))
                .collect::<Vec<_>>()
        );
    }
    let started = std::time::Instant::now();
    let hits = store
        .query(&Query {
            scope: root.to_string_lossy().into(),
            text: "dragon".into(),
            ..Default::default()
        })
        .unwrap();
    println!("'dragon' total={} in {:?}", hits.total, started.elapsed());
}

fn change(value: serde_json::Value) -> Change {
    serde_json::from_value(value).unwrap()
}

/// The interface builds folders as `{environment}/ComfyUI/output/raw`, native code joins the same
/// environment itself; on Windows the two spell one file differently. Uses the app's own producers.
#[test]
fn library_folders_and_native_moves_name_the_same_file() {
    let data = tempfile::tempdir().unwrap();
    let environment = tempfile::tempdir().unwrap();
    let environment = dunce::canonicalize(environment.path()).unwrap();
    let shown = format!("{}/ComfyUI/output", environment.to_str().unwrap());
    let native = environment.join("ComfyUI/output");
    std::fs::create_dir_all(native.join("raw")).unwrap();
    png(&native.join("raw").join("a.png"), 2, 2, &[]);
    png(&native.join("raw").join("b.png"), 4, 4, &[]);
    let listed = |folder: &str| -> Vec<String> {
        crate::media::list_directory(Path::new(&format!("{shown}/{folder}")), 1)
            .unwrap()
            .entries
            .into_iter()
            .map(|e| e.path)
            .collect()
    };
    let raw = listed("raw");
    let mut store = Store::open(data.path()).unwrap();
    let set = store
        .set(
            &change(serde_json::json!({"paths": raw, "rating": 4, "addTags": ["kept"]})),
            &mut no_family,
        )
        .unwrap();
    assert_eq!(
        set.iter().map(|i| &i.path).collect::<Vec<_>>(),
        raw.iter().collect::<Vec<_>>(),
        "answers use the caller's spelling"
    );

    // Search in the Library's own folder finds both files, spelled as the listing spells them.
    let folder = PathBuf::from(format!("{shown}/raw"));
    assert_eq!(scan(&mut store, &folder).unchanged, 2);
    let found = store.query(&query(&folder)).unwrap();
    let mut entries: Vec<_> = found.entries.into_iter().map(|e| e.path).collect();
    entries.sort();
    assert_eq!(entries, raw);

    // Starring moves the file natively; the rating is there when the Library lists it again.
    let source = Path::new(&raw[0]);
    let target = crate::media::star::move_media(&native, source).unwrap();
    store
        .relocate(source.to_str().unwrap(), target.to_str().unwrap())
        .unwrap();
    let starred = listed("starred");
    assert_eq!(store.get(&starred).unwrap()[0].rating, Some(4));
    // A move that only respells the path is no move and must not drop the data.
    store
        .relocate(target.to_str().unwrap(), &starred[0])
        .unwrap();
    assert_eq!(store.get(&starred).unwrap()[0].rating, Some(4));
    store
        .derive(&starred[0], &[raw[1].clone()], "frame")
        .unwrap();
    assert_eq!(
        store.status().unwrap().items,
        2,
        "no second row for one file"
    );

    // Vanished files leave the cache; permanent deletion drops the row whatever the spelling.
    std::fs::remove_file(&raw[1]).unwrap();
    assert_eq!(scan(&mut store, &folder).removed, 1);
    store.forget(&starred[0], false).unwrap();
    assert_eq!(store.get(&starred).unwrap()[0].rating, None);
    assert_eq!(store.status().unwrap().items, 1);
}

/// Explorer can rename a file or folder in upper/lower case only; the old name keeps resolving there.
#[cfg(windows)]
#[test]
fn user_data_follows_a_rename_in_letter_case_only() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let text = |p: &Path| p.to_string_lossy().into_owned();
    std::fs::create_dir(media.path().join("ordner")).unwrap();
    let (file, copy) = (
        media.path().join("ordner/кошка.png"),
        media.path().join("copy.png"),
    );
    png(&file, 2, 2, &[]);
    std::fs::copy(&file, &copy).unwrap();
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let rated = change(serde_json::json!({"paths": [text(&file)], "rating": 4}));
    store.set(&rated, &mut no_family).unwrap();
    std::fs::rename(&file, media.path().join("ordner/КОШКА.png")).unwrap();
    std::fs::rename(media.path().join("ordner"), media.path().join("Ordner")).unwrap();
    assert_eq!(scan(&mut store, media.path()).reassociated, 1);
    let now = text(&media.path().join(r"Ordner\КОШКА.png"));
    assert_eq!(store.get(&[now]).unwrap()[0].rating, Some(4));
    assert_eq!(store.get(&[text(&copy)]).unwrap()[0].rating, None);
    assert_eq!(scan(&mut store, media.path()).reassociated, 0);
    // The scanned folder itself, chosen again in another spelling.
    let shouted = PathBuf::from(text(media.path()).to_uppercase());
    assert_eq!(scan(&mut store, &shouted).reassociated, 1);
    let now = text(&shouted.join(r"Ordner\КОШКА.png"));
    assert_eq!(store.get(&[now]).unwrap()[0].rating, Some(4));
    assert_eq!(store.status().unwrap().files, 2);
}

/// Databases and backups written by DEAS up to 0.4.30 on Windows hold one file under two spellings.
#[cfg(windows)]
#[test]
fn rows_saved_under_two_spellings_become_one() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let root = media.path().to_str().unwrap();
    let (file, clip) = (media.path().join("a.png"), media.path().join("clip.png"));
    png(&file, 2, 2, &[]);
    png(&clip, 4, 4, &[]);
    let (older, newer) = (format!("{root}/a.png"), format!(r"{root}\a.png"));
    let fp = fingerprint(&file).unwrap();
    let legacy = serde_json::json!({
        "format": FORMAT, "version": SCHEMA, "exported": 0,
        "items": [
            {"path": older, "fingerprint": fp, "rating": 2, "tags": ["old", "both"], "notes": "first note",
             "review": "keep", "updated": 10, "overrides": {"seed": "1", "model": "old"},
             "releases": [{"platform": "Civitai", "note": "old"}, {"platform": "Other"}],
             "sources": [{"path": format!("{root}/clip.png"), "kind": "frame"}]},
            {"path": newer, "fingerprint": fp, "rating": 5, "tags": ["new", "both"], "notes": "second note",
             "updated": 20, "overrides": {"model": "new"},
             "releases": [{"platform": "Civitai", "note": "new"}]},
            {"path": format!("{root}/clip.png"), "fingerprint": fingerprint(&clip).unwrap()}
        ]
    });
    let check = |store: &Store| {
        assert_eq!(store.status().unwrap().items, 2);
        let item = store.get(std::slice::from_ref(&older)).unwrap().remove(0);
        assert_eq!(item.rating, Some(5), "the newest rating wins");
        assert_eq!(item.review.as_deref(), Some("keep"));
        assert_eq!(item.tags, vec!["both", "new", "old"]);
        assert_eq!(item.notes, "second note\n\nfirst note", "no note is lost");
        assert_eq!(item.overrides["model"], "new");
        assert_eq!(item.overrides["seed"], "1");
        let releases: Vec<_> = item
            .releases
            .iter()
            .map(|r| (&*r.platform, &*r.note))
            .collect();
        assert_eq!(releases, vec![("Civitai", "new"), ("Other", "")]);
        assert_eq!(item.sources[0].path, clip.to_str().unwrap());
    };
    // An old backup.
    let mut store = Store::open(data.path()).unwrap();
    store.restore(&legacy.to_string()).unwrap();
    check(&store);
    drop(store);

    // An old database: the same rows written directly, as an older DEAS left them.
    let data = tempfile::tempdir().unwrap();
    let store = Store::open(data.path()).unwrap();
    let backup: Backup = serde_json::from_value(legacy).unwrap();
    for (id, item) in backup.items.iter().enumerate() {
        store
            .db
            .execute(
                "INSERT INTO items (id, path, fingerprint, rating, notes, updated, review) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id as i64, item.path, item.fingerprint, item.rating, item.notes, item.updated, item.review],
            )
            .unwrap();
        for tag in &item.tags {
            store
                .db
                .execute(
                    "INSERT INTO item_tags VALUES (?1, ?2)",
                    params![id as i64, tag],
                )
                .unwrap();
        }
        for r in &item.releases {
            store
                .db
                .execute(
                    "INSERT INTO item_releases VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id as i64, r.platform, r.url, r.posted, r.note],
                )
                .unwrap();
        }
        for (key, value) in &item.overrides {
            store
                .db
                .execute(
                    "INSERT INTO item_overrides VALUES (?1, ?2, ?3)",
                    params![id as i64, key, value],
                )
                .unwrap();
        }
    }
    store
        .db
        .execute_batch("INSERT INTO item_sources VALUES (0, 2, 'frame')")
        .unwrap();
    drop(store);
    check(&Store::open(data.path()).unwrap());
    let copies = || -> Vec<PathBuf> {
        std::fs::read_dir(data.path().join(BACKUPS))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_str().unwrap().contains(BEFORE_REPAIR))
            .collect()
    };
    let [kept] = copies().try_into().unwrap();
    let kept: Backup = serde_json::from_str(&std::fs::read_to_string(kept).unwrap()).unwrap();
    assert_eq!(kept.items.len(), 3, "the rows as they were are saved first");
    // Opening again changes nothing and saves nothing.
    check(&Store::open(data.path()).unwrap());
    assert_eq!(copies().len(), 1);
}

/// The file was moved away unnoticed, then back by DEAS: the data waiting at its path is its own.
#[test]
fn moving_a_file_back_to_its_data_keeps_the_data() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let text = |name: &str| media.path().join(name).to_str().unwrap().to_owned();
    let (home, away) = (text("a.png"), text("b.png"));
    png(Path::new(&home), 2, 2, &[]);
    let mut store = Store::open(data.path()).unwrap();
    let rate = |path: &str, rating: u8, tag: &str| {
        change(serde_json::json!({"paths": [path], "rating": rating, "addTags": [tag]}))
    };
    store.set(&rate(&home, 4, "home"), &mut no_family).unwrap();
    std::fs::rename(&home, &away).unwrap();
    std::fs::rename(&away, &home).unwrap();
    store.relocate(&away, &home).unwrap();
    assert_eq!(
        store.get(std::slice::from_ref(&home)).unwrap()[0].rating,
        Some(4)
    );
    // With data of its own the moved file keeps that, not what an identical file left there.
    std::fs::rename(&home, &away).unwrap();
    store.set(&rate(&away, 5, "away"), &mut no_family).unwrap();
    store.set(&rate(&away, 2, "away"), &mut no_family).unwrap();
    std::fs::rename(&away, &home).unwrap();
    store.relocate(&away, &home).unwrap();
    let item = store.get(std::slice::from_ref(&home)).unwrap().remove(0);
    assert_eq!(item.rating, Some(2));
    assert_eq!(item.tags, vec!["away"]);
    assert_eq!(store.status().unwrap().items, 1);
    // Another file arriving there does not inherit it.
    std::fs::remove_file(&home).unwrap();
    png(Path::new(&home), 6, 6, &[]);
    store.relocate(&away, &home).unwrap();
    assert_eq!(store.get(&[home]).unwrap()[0].rating, None);
}

/// Two files that had one path one after the other, saved by an older DEAS in two spellings.
#[cfg(windows)]
#[test]
fn rows_of_two_different_files_are_never_merged() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let root = media.path().to_str().unwrap();
    std::fs::create_dir(media.path().join("starred")).unwrap();
    let (first, second) = (format!(r"{root}\starred\a.png"), format!(r"{root}\a.png"));
    png(Path::new(&first), 2, 2, &[]);
    png(Path::new(&second), 4, 4, &[]);
    // Either file's row can be the one that is spelled right.
    for swapped in [false, true] {
        let dir = data.path().join(swapped.to_string());
        let mut store = Store::open(&dir).unwrap();
        let print = |path: &str| fingerprint(Path::new(path)).unwrap();
        let (right, wrong) = (second.clone(), format!("{root}/a.png"));
        let (moved, here) = if swapped {
            (&right, &wrong)
        } else {
            (&wrong, &right)
        };
        for (path, of, rating) in [(moved, &first, 2), (here, &second, 5)] {
            store
                .db
                .execute(
                    "INSERT INTO items (path, fingerprint, rating, notes, updated) VALUES (?1, ?2, ?3, '', 1)",
                    params![path, print(of), rating],
                )
                .unwrap();
        }
        drop(store);
        store = Store::open(&dir).unwrap();
        let rating = |store: &Store, path: &str| store.get(&[path.to_owned()]).unwrap()[0].rating;
        assert_eq!(rating(&store, &second), Some(5));
        assert_eq!(store.status().unwrap().items, 2);
        assert_eq!(scan(&mut store, media.path()).reassociated, 1);
        assert_eq!(rating(&store, &first), Some(2));
        assert_eq!(rating(&store, &second), Some(5));
    }
}

/// An old row alone at a path that another file has taken since waits for its own file.
#[cfg(windows)]
#[test]
fn an_old_row_does_not_go_to_a_new_file_at_its_path() {
    for lost in [false, true] {
        let data = tempfile::tempdir().unwrap();
        let media = tempfile::tempdir().unwrap();
        let root = media.path().to_str().unwrap();
        let (moved, here) = (format!(r"{root}\b.png"), format!(r"{root}\a.png"));
        png(Path::new(&moved), 2, 2, &[]);
        png(Path::new(&here), 4, 4, &[]);
        let store = Store::open(data.path()).unwrap();
        store
            .db
            .execute(
                "INSERT INTO items (path, fingerprint, rating, notes, updated) VALUES (?1, ?2, 3, '', 1)",
                params![format!("{root}/a.png"), fingerprint(Path::new(&moved)).unwrap()],
            )
            .unwrap();
        drop(store);
        if lost {
            std::fs::remove_file(&moved).unwrap();
        }
        let mut store = Store::open(data.path()).unwrap();
        let rating = |store: &Store, path: &str| store.get(&[path.to_owned()]).unwrap()[0].rating;
        assert_eq!(rating(&store, &here), None);
        scan(&mut store, media.path());
        let (at_moved, at_here) = (rating(&store, &moved), rating(&store, &here));
        assert_eq!(
            (at_moved, at_here),
            (if lost { None } else { Some(3) }, None)
        );
        assert_eq!(store.status().unwrap().items, 1, "never dropped");
    }
}

#[test]
fn user_data_follows_a_moved_environment() {
    let data = tempfile::tempdir().unwrap();
    let place = tempfile::tempdir().unwrap();
    let (old, new) = (place.path().join("old ü"), place.path().join("new"));
    let beside = place.path().join("old ü 2");
    std::fs::create_dir_all(old.join("output")).unwrap();
    std::fs::create_dir(&beside).unwrap();
    let text = |p: PathBuf| p.to_string_lossy().into_owned();
    png(&old.join("a.png"), 2, 2, &[]);
    // Two equal files: a scan could not tell which one the marks belong to.
    png(&old.join("output/b.png"), 4, 4, &[]);
    png(&old.join("output/copy.png"), 4, 4, &[]);
    png(&beside.join("c.png"), 6, 6, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, place.path());
    let marked = [
        text(old.join("a.png")),
        text(old.join("output/b.png")),
        text(beside.join("c.png")),
    ];
    let marks = change(serde_json::json!({"paths": marked, "rating": 4, "addTags": ["kept"]}));
    store.set(&marks, &mut no_family).unwrap();
    std::fs::rename(&old, &new).unwrap();
    store.relocate_tree(&text(old), &text(new.clone())).unwrap();

    let rating = |path: String| store.get(&[path]).unwrap()[0].rating;
    assert_eq!(rating(text(new.join("a.png"))), Some(4));
    assert_eq!(rating(text(new.join("output/b.png"))), Some(4));
    assert_eq!(rating(text(new.join("output/copy.png"))), None);
    assert_eq!(
        rating(text(beside.join("c.png"))),
        Some(4),
        "a neighbour stays"
    );
    let found = store
        .query(&Query {
            text: "kept".into(),
            ..query(&new)
        })
        .unwrap();
    assert_eq!(paths(&found), vec!["a.png", "output/b.png"]);
    let folders: i64 = store
        .db
        .query_row(
            "SELECT count(*) FROM files WHERE folder IN (?1, ?2)",
            [key(&text(new.clone())), key(&text(new.join("output")))],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(folders, 3);
    let report = scan(&mut store, &new);
    assert_eq!((report.unchanged, report.reassociated), (3, 0));
}

#[test]
fn a_new_file_does_not_inherit_the_marks_of_a_trashed_one() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let a = media.path().join("DEAS-00001.png");
    let trash = media.path().join(".trash.png");
    let path = a.to_string_lossy().into_owned();
    let mark = |store: &mut Store, rating: u8| {
        let marks = change(
            serde_json::json!({"paths": [&path], "rating": rating, "notes": format!("note {rating}")}),
        );
        store.set(&marks, &mut no_family).unwrap();
    };
    let shown = |store: &Store| {
        let item = store.get(std::slice::from_ref(&path)).unwrap().remove(0);
        (item.rating, item.notes)
    };
    let mut store = Store::open(data.path()).unwrap();
    png(&a, 2, 2, &[]);
    scan(&mut store, media.path());
    mark(&mut store, 5);
    // DEAS trash, then the next output takes the free number.
    std::fs::rename(&a, &trash).unwrap();
    store.forget(&path, true).unwrap();
    png(&a, 9, 5, &[]);
    scan(&mut store, media.path());
    assert_eq!(shown(&store), (None, String::new()));

    // The new file's own marks and the waiting ones are both kept, also through a backup.
    mark(&mut store, 2);
    assert_eq!(shown(&store), (Some(2), "note 2".into()));
    let backup = std::fs::read_to_string(store.write_backup().unwrap()).unwrap();
    assert_eq!(store.restore(&backup).unwrap().restored, 2);
    assert_eq!(shown(&store), (Some(2), "note 2".into()));

    // The new file leaves for good and the old one comes back: it has its own marks again.
    std::fs::remove_file(&a).unwrap();
    store.forget(&path, false).unwrap();
    std::fs::rename(&trash, &a).unwrap();
    scan(&mut store, media.path());
    assert_eq!(shown(&store), (Some(5), "note 5".into()));
    assert_eq!(store.status().unwrap().items, 1);
}

#[test]
fn a_restored_file_has_its_marks_before_the_next_scan() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let (a, b) = (media.path().join("a.png"), media.path().join("b.png"));
    let trash = media.path().join(".trash.png");
    let text = |p: &Path| p.to_string_lossy().into_owned();
    png(&a, 2, 2, &[]);
    png(&b, 4, 4, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let marks = change(serde_json::json!({"paths": [text(&a)], "rating": 4}));
    store.set(&marks, &mut no_family).unwrap();
    store.derive(&text(&b), &[text(&a)], "frame").unwrap();
    std::fs::rename(&a, &trash).unwrap();
    store.forget(&text(&a), true).unwrap();
    // The export still names the file it came from.
    let sources = store.get(&[text(&b)]).unwrap().remove(0).sources;
    assert_eq!(sources[0].path, text(&a));

    // Another file at the path gets nothing; the same file gets its row back.
    png(&a, 9, 5, &[]);
    store.reclaim(&[text(&a)]).unwrap();
    assert_eq!(store.get(&[text(&a)]).unwrap()[0].rating, None);
    std::fs::rename(&trash, &a).unwrap();
    store.reclaim(&[text(&a)]).unwrap();
    assert_eq!(store.get(&[text(&a)]).unwrap()[0].rating, Some(4));
    assert_eq!(store.status().unwrap().items, 2);
}

#[test]
fn a_file_trashed_by_an_older_deas_still_gets_its_marks_back() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let a = media.path().join("a.png");
    let path = a.to_string_lossy().into_owned();
    png(&a, 2, 2, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    let marks = change(serde_json::json!({"paths": [&path], "rating": 4}));
    store.set(&marks, &mut no_family).unwrap();
    // Older versions left the row under the file's own path.
    store.db.execute("DELETE FROM files", []).unwrap();
    let print = fingerprint(&a).unwrap();
    std::fs::remove_file(&a).unwrap();
    drop(store);
    let mut store = Store::open(data.path()).unwrap();
    png(&a, 2, 2, &[]);
    assert_eq!(fingerprint(&a).unwrap(), print);
    scan(&mut store, media.path());
    assert_eq!(store.get(&[path]).unwrap()[0].rating, Some(4));
}

#[test]
fn an_export_from_a_restored_file_does_not_hide_its_marks() {
    let data = tempfile::tempdir().unwrap();
    let media = tempfile::tempdir().unwrap();
    let text = |name: &str| media.path().join(name).to_string_lossy().into_owned();
    let (clip, export, trash) = (text("clip.png"), text("export.png"), text(".trash.png"));
    png(Path::new(&clip), 2, 2, &[]);
    png(Path::new(&export), 4, 4, &[]);
    let mut store = Store::open(data.path()).unwrap();
    scan(&mut store, media.path());
    for path in [&clip, &export] {
        let marks = change(serde_json::json!({"paths": [path], "rating": 4, "notes": "mine"}));
        store.set(&marks, &mut no_family).unwrap();
        std::fs::rename(path, &trash).unwrap();
        store.forget(path, true).unwrap();
        std::fs::rename(&trash, path).unwrap();
    }
    // Restored outside Library's view, then used before anything selected or scanned it.
    store
        .derive(&export, std::slice::from_ref(&clip), "frame")
        .unwrap();
    for item in store.get(&[clip.clone(), export]).unwrap() {
        assert_eq!(
            (item.rating, &*item.notes),
            (Some(4), "mine"),
            "{}",
            item.path
        );
    }
    assert_eq!(store.status().unwrap().items, 2);
}

#[test]
fn a_file_edited_after_rating_gets_its_marks_back_from_the_trash() {
    // The index may have seen the edit (scan) or not, and may have older content than the rating.
    for (scanned, rated_again) in [(true, false), (false, false), (false, true)] {
        let data = tempfile::tempdir().unwrap();
        let media = tempfile::tempdir().unwrap();
        let a = media.path().join("a.png");
        let path = a.to_string_lossy().into_owned();
        let trash = media.path().join(".trash.png");
        let marks = change(serde_json::json!({"paths": [&path], "rating": 4}));
        let mut store = Store::open(data.path()).unwrap();
        png(&a, 2, 2, &[]);
        scan(&mut store, media.path());
        store.set(&marks, &mut no_family).unwrap();
        png(&a, 9, 5, &[]);
        if scanned {
            scan(&mut store, media.path());
        }
        if rated_again {
            store.set(&marks, &mut no_family).unwrap();
        }
        store
            .refresh_fingerprints(std::slice::from_ref(&path))
            .unwrap();
        std::fs::rename(&a, &trash).unwrap();
        store.forget(&path, true).unwrap();
        std::fs::rename(&trash, &a).unwrap();
        store.reclaim(std::slice::from_ref(&path)).unwrap();
        let rating = store.get(std::slice::from_ref(&path)).unwrap()[0].rating;
        assert_eq!(
            rating,
            Some(4),
            "scanned {scanned}, rated again {rated_again}"
        );
    }
}
