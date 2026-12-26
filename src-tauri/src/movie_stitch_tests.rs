use super::*;

fn ffmpeg() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok()
}
/// A test clip (colour bars and a tone unless `silent`), made with FFmpeg into a private folder.
fn clip(dir: &Path, name: &str, seconds: f64, silent: bool) -> PathBuf {
    let path = dir.join(name);
    let mut c = Command::new("ffmpeg");
    c.args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        &format!("testsrc=size=320x176:rate=24:duration={seconds}"),
    ]);
    if !silent {
        c.args([
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:sample_rate=48000:duration={seconds}"),
        ]);
    }
    c.args(["-pix_fmt", "yuv420p", "-c:v", "libx264"]);
    if !silent {
        c.args(["-c:a", "aac"]);
    }
    let o = c.arg(&path).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    path
}
fn duration(p: &Path) -> f64 {
    let o = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(p)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).trim().parse().unwrap()
}

#[test]
fn blends_shorten_the_film_and_are_bounded_by_the_clips() {
    assert_eq!(film_seconds(&[5.0, 4.0, 6.0], &[Some(1.0), None]), 14.0);
    assert!(check_blends(&[5.0, 4.0], &[Some(2.0)]).is_ok());
    assert_eq!(
        check_blends(&[5.0, 4.0], &[Some(2.5)]),
        Err("MOVIE_STITCH_BLEND".into())
    ); // more than half of the 4 s clip
    assert_eq!(
        check_blends(&[5.0, 4.0], &[Some(0.1)]),
        Err("MOVIE_STITCH_BLEND".into())
    );
    assert_eq!(
        check_blends(&[5.0, 4.0], &[Some(f64::NAN)]),
        Err("MOVIE_STITCH_BLEND".into())
    );
    assert_eq!(check_blends(&[5.0], &[]), Err("MOVIE_STITCH_PLAN".into()));
    assert_eq!(
        check_blends(&[5.0, 4.0], &[None, None]),
        Err("MOVIE_STITCH_PLAN".into())
    );
}

#[test]
fn the_graph_crossfades_blends_concats_cuts_and_fills_silence() {
    let p = Plan {
        clips: vec![
            Clip {
                path: "/a.mp4".into(),
                seconds: 5.0,
                has_audio: true,
                frames: None,
            },
            Clip {
                path: "/b.mp4".into(),
                seconds: 4.0,
                has_audio: false,
                frames: None,
            },
            Clip {
                path: "/c.mp4".into(),
                seconds: 6.0,
                has_audio: true,
                frames: None,
            },
        ],
        blends: vec![Some(1.0), None],
        width: 1216,
        height: 672,
        seconds: 14.0,
    };
    let g = graph(&p);
    assert!(g.contains("[0:v:0]scale=1216:672:force_original_aspect_ratio=decrease,pad=1216:672"));
    assert!(g.contains("aevalsrc=0|0:c=stereo:s=48000:d=4.000"), "{g}");
    assert!(
        g.contains("[v0][v1]xfade=transition=fade:duration=1.000:offset=4.000[vx1]"),
        "{g}"
    );
    assert!(g.contains("[a0][a1]acrossfade=d=1.000[ax1]"), "{g}");
    assert!(
        g.contains("[vx1][ax1][v2][a2]concat=n=2:v=1:a=1[vx2][ax2]"),
        "{g}"
    );
    assert!(g.ends_with("[vx2]null[vout];[ax2]anull[aout]"), "{g}");
    let a: Vec<String> = args(&p, Path::new("/out/film.mp4"))
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    assert_eq!(a.iter().filter(|x| *x == "-i").count(), 3);
    assert!(a.windows(2).any(|w| w == ["-protocol_whitelist", "file"]));
    assert!(a.contains(&"-n".to_owned()), "never overwrite");
}

#[test]
fn requests_are_checked_before_anything_runs() {
    let bad = |clips: Vec<&str>, blends: Vec<Option<f64>>| {
        plan(&StitchRequest {
            clips: clips.into_iter().map(String::from).collect(),
            blends,
            trims: vec![],
        })
    };
    assert_eq!(bad(vec!["/a.mp4"], vec![]), Err("MOVIE_STITCH_PLAN".into()));
    assert_eq!(
        bad(vec!["/a.mp4", "/b.mp4"], vec![]),
        Err("MOVIE_STITCH_PLAN".into())
    );
    assert_eq!(
        bad(vec!["relative.mp4", "/b.mp4"], vec![None]),
        Err("MOVIE_STITCH_CLIP".into())
    );
    assert_eq!(
        bad(vec!["/nope/a.mp4", "/nope/b.mp4"], vec![None]),
        Err("MOVIE_STITCH_CLIP".into())
    );
}

/// Real FFmpeg: two clips (one without sound) crossfaded by 1 s, then a cut — the film is 5 + 4 − 1 + 3 s and has sound throughout.
#[test]
fn a_real_stitch_crossfades_and_cuts_and_never_overwrites() {
    if !ffmpeg() {
        eprintln!("ffmpeg not found; skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (a, b, c) = (
        clip(dir.path(), "a.mp4", 5.0, false),
        clip(dir.path(), "b.mp4", 4.0, true),
        clip(dir.path(), "c.mp4", 3.0, false),
    );
    let req = StitchRequest {
        clips: [&a, &b, &c]
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        blends: vec![Some(1.0), None],
        trims: vec![],
    };
    let r = stitch(&req, &AtomicBool::new(false)).unwrap();
    assert!(r.path.ends_with("film.mp4"));
    assert_eq!(r.seconds, 11.0);
    let got = duration(Path::new(&r.path));
    assert!((got - 11.0).abs() < 0.15, "film is {got} s");
    let audio = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
        ])
        .arg(&r.path)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&audio.stdout).contains("audio"));
    let again = stitch(&req, &AtomicBool::new(false)).unwrap();
    assert!(again.path.ends_with("film-2.mp4"), "{}", again.path);
    assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .contains("partial")));
}

#[test]
fn a_film_that_lost_much_of_a_clip_fails_and_one_spoiled_frame_does_not() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    // Without sound the film gets silence of the full length, so the missing picture does not show in how long it is.
    let good = clip(dir.path(), "good.mp4", 4.0, true);
    let bad = dir.path().join("bad.mp4");
    for blend in [None, Some(0.5)] {
        let film = |bad: &Path| {
            stitch(
                &StitchRequest {
                    clips: [bad, good.as_path()]
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                    blends: vec![blend],
                    trims: vec![],
                },
                &AtomicBool::new(false),
            )
            .map(|r| r.seconds)
        };
        crate::video_post::test_damage(&good, &bad, 0.5, 1500);
        assert!(film(&bad).is_ok(), "one frame, {blend:?}");
        // FFmpeg itself gives up when most of a clip is gone; with less it reports success.
        crate::video_post::test_damage(&good, &bad, 0.7, usize::MAX);
        assert_eq!(film(&bad), Err("MOVIE_STITCH_FFMPEG".into()), "{blend:?}");
    }
}

/// A blend holds the last picture of a clip that broke off, so the film has all its frames although the clip stands still.
#[test]
fn a_blend_does_not_hide_a_clip_that_lost_its_end() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for silent in [true, false] {
        let good = clip(dir.path(), &format!("good-{silent}.mp4"), 5.0, silent);
        // The index first, so a file that was cut off still opens.
        let whole = dir.path().join(format!("whole-{silent}.mp4"));
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&good)
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(&whole)
            .status()
            .unwrap();
        assert!(made.success());
        let bytes = std::fs::read(&whole).unwrap();
        let cut = dir.path().join(format!("cut-{silent}.mp4"));
        std::fs::write(&cut, &bytes[..bytes.len() * 8 / 10]).unwrap();
        for clips in [[&cut, &good, &good], [&good, &cut, &good]] {
            for blend in [1.0, 2.0] {
                let film = stitch(
                    &StitchRequest {
                        clips: clips.map(|p| p.to_string_lossy().into_owned()).to_vec(),
                        blends: vec![Some(blend); 2],
                        trims: vec![],
                    },
                    &AtomicBool::new(false),
                );
                assert_eq!(film, Err("MOVIE_STITCH_FFMPEG".into()), "{silent} {blend}");
            }
        }
    }
}

/// The check behind it must not refuse clips that are only unusual; it runs when any of them has a spoiled frame.
#[test]
fn a_sound_that_never_came_counts_as_silence() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let good = clip(dir.path(), "good.mp4", 4.0, false);
    let cut = dir.path().join("cut.mp4");
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&good)
        .args(["-c", "copy", "-movflags"])
        .arg("frag_keyframe+empty_moov+default_base_moof")
        .arg(&cut)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let whole = std::fs::read(&cut).unwrap();
    std::fs::write(&cut, &whole[..whole.len() / 5]).unwrap();
    let p = plan(&StitchRequest {
        clips: [&cut, &good].map(|c| c.to_str().unwrap().into()).to_vec(),
        blends: vec![Some(1.0)],
        trims: vec![],
    })
    .unwrap();
    assert_eq!(
        p.clips.iter().map(|c| c.has_audio).collect::<Vec<_>>(),
        [false, true]
    );
    // A music video's scenes keep their length, too.
    let made = stitch(
        &StitchRequest {
            clips: [&cut, &good].map(|c| c.to_str().unwrap().into()).to_vec(),
            blends: vec![None],
            trims: vec![0.5, 1.0],
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!((duration(Path::new(&made.path)) - 1.5).abs() < 0.1);
}

#[test]
fn unusual_clips_with_a_spoiled_frame_are_still_blended() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, picture: &str, sound: Option<f64>, vary: bool| {
        let path = dir.path().join(name);
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-f", "lavfi", "-i"])
            .arg(format!("testsrc=size=320x176:{picture}"));
        if let Some(seconds) = sound {
            c.args(["-f", "lavfi", "-i"])
                .arg(format!("sine=sample_rate=48000:duration={seconds}"))
                .args(["-c:a", "aac"]);
        }
        if vary {
            c.args(["-vf", "select='lt(mod(n,7),5)'"]);
            c.args(leave_holes());
        }
        c.args(["-pix_fmt", "yuv420p", "-c:v", "libx264"]);
        assert!(c.arg(&path).status().unwrap().success(), "{name}");
        path
    };
    let spoiled = dir.path().join("spoiled.mp4");
    let good = clip(dir.path(), "good.mp4", 4.0, true);
    crate::video_post::test_damage(&good, &spoiled, 0.5, 1500);
    for (odd, blend) in [
        (
            make("long.mp4", "rate=24:duration=4", Some(4.6), false),
            1.5,
        ),
        (
            make("short.mp4", "rate=24:duration=4", Some(3.4), false),
            1.5,
        ),
        (make("vary.mp4", "rate=30:duration=4", None, true), 1.5),
        (
            make("ntsc.mp4", "rate=30000/1001:duration=4", None, false),
            1.5,
        ),
        (make("slow.mp4", "rate=8:duration=4", None, false), 1.5),
        (
            make("tiny.mp4", "rate=24:duration=0.5", Some(0.5), false),
            0.25,
        ),
    ] {
        let film = stitch(
            &StitchRequest {
                clips: [&spoiled, &odd, &good]
                    .map(|p| p.to_string_lossy().into_owned())
                    .to_vec(),
                blends: vec![Some(blend); 2],
                trims: vec![],
            },
            &AtomicBool::new(false),
        );
        assert!(film.is_ok(), "{}: {film:?}", odd.display());
        assert!(keeps_its_end(&odd, 24), "{}", odd.display());
    }
}

/// A film that could not get its name is kept, and the next try leaves it alone.
#[test]
fn the_next_try_does_not_delete_a_film_that_was_kept() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (
        clip(dir.path(), "a.mp4", 1.0, false),
        clip(dir.path(), "b.mp4", 1.0, false),
    );
    for name in fresh_names(&a) {
        std::fs::write(name, b"taken").unwrap();
    }
    let req = StitchRequest {
        clips: [&a, &b]
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        blends: vec![None],
        trims: vec![],
    };
    for tries in 1..=2 {
        assert_eq!(
            stitch(&req, &AtomicBool::new(false)),
            Err("MOVIE_STITCH_WRITE".into())
        );
        let kept = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains(".partial."))
            .count();
        assert_eq!(kept, tries);
    }
}

/// Three cuts of a music video: every clip is made longer than its place in the song and the film must have exactly the wanted frames.
#[test]
fn trimmed_clips_make_a_film_of_exactly_the_wanted_frames() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let clips: Vec<String> = [
        ("a.mp4", 5.0, false),
        ("b.mp4", 4.0, true),
        ("c.mp4", 3.0, false),
    ]
    .iter()
    .map(|(n, s, silent)| {
        clip(dir.path(), n, *s, *silent)
            .to_string_lossy()
            .into_owned()
    })
    .collect();
    let keep = [107.0 / 24.0, 71.0 / 24.0, 49.0 / 24.0];
    let req = |trims: &[f64], blend| StitchRequest {
        clips: clips.clone(),
        blends: vec![blend, None],
        trims: trims.to_vec(),
    };
    let r = stitch(&req(&keep, None), &AtomicBool::new(false)).unwrap();
    let film = stream_facts(Path::new(&r.path), "v:0").unwrap();
    assert_eq!(film.packets, 107 + 71 + 49);
    assert!((r.seconds - 227.0 / 24.0).abs() < 0.001);
    let sound = stream_facts(Path::new(&r.path), "a:0").unwrap();
    assert!(
        (sound.seconds - 227.0 / 24.0).abs() < 0.05,
        "{}",
        sound.seconds
    );
    for (bad, code) in [
        (req(&[5.5, 2.0, 2.0], None), "MOVIE_STITCH_TRIM"),
        (req(&[2.0, 2.0], None), "MOVIE_STITCH_PLAN"),
    ] {
        assert_eq!(plan(&bad).unwrap_err(), code);
    }
    // A film to a track is cut at its end and may still blend; the crossfade counts from the cut lengths.
    let both = plan(&req(&keep, Some(0.5))).unwrap();
    assert!(
        (both.seconds - (227.0 / 24.0 - 0.5)).abs() < 0.001,
        "{}",
        both.seconds
    );
    let made = stitch(&req(&keep, Some(0.5)), &AtomicBool::new(false)).unwrap();
    let facts = stream_facts(Path::new(&made.path), "v:0").unwrap();
    assert!(
        (facts.seconds - both.seconds).abs() < 0.05,
        "{}",
        facts.seconds
    );
}
