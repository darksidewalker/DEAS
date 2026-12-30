use super::*;
use crate::media_job::progress_seconds;

fn ffmpeg() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok()
}

/// Test clip: colour bars plus a tone unless `silent`, tagged with a fake prompt so stripping can be checked.
fn clip(dir: &Path, name: &str, seconds: f64, size: &str, silent: bool) -> PathBuf {
    let path = dir.join(name);
    let mut c = Command::new("ffmpeg");
    c.args([
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        &format!("testsrc=size={size}:rate=24:duration={seconds}"),
    ]);
    if !silent {
        c.args([
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:sample_rate=48000:duration={seconds}"),
        ]);
    }
    c.args([
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        "libx264",
        "-g",
        "12",
        "-metadata",
        "prompt=secret prompt",
        "-metadata",
        "comment=workflow",
    ]);
    if !silent {
        c.args(["-c:a", "aac"]);
    }
    let o = c.arg(&path).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    path
}

fn probe(p: &Path, entries: &str) -> String {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", entries, "-of", "json"])
        .arg(p)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn duration(p: &Path) -> f64 {
    let v: Value = serde_json::from_str(&probe(p, "format=duration")).unwrap();
    v["format"]["duration"].as_str().unwrap().parse().unwrap()
}

fn info(path: &str, seconds: f64) -> ClipInfo {
    ClipInfo {
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        seconds,
        width: 320,
        height: 176,
        fps_numerator: 24,
        fps_denominator: 1,
        has_audio: true,
        video_codec: "h264".into(),
        pixel_format: "yuv420p".into(),
        audio_codec: Some("aac".into()),
        sample_rate: Some(48000),
        channels: Some(1),
        color_space: None,
        quarter_turns: 0,
    }
}

fn whole(path: &str, seconds: f64) -> FinishClip {
    FinishClip {
        path: path.into(),
        start: 0.0,
        end: seconds,
        audio: true,
    }
}

fn request(clips: Vec<FinishClip>) -> FinishRequest {
    FinishRequest {
        clips,
        watermark: None,
        quality: Quality::Balanced,
    }
}

fn fake(infos: Vec<ClipInfo>) -> impl FnMut(&Path) -> Result<ClipInfo, String> {
    move |p: &Path| {
        infos
            .iter()
            .find(|i| Path::new(&i.path) == p)
            .cloned()
            .ok_or_else(|| fail("TVE_FINISH_CLIP"))
    }
}

fn png_file(dir: &Path, name: &str, edge: u32) -> PathBuf {
    let path = dir.join(name);
    let mut e = png::Encoder::new(std::fs::File::create(&path).unwrap(), edge, edge);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    let mut w = e.write_header().unwrap();
    w.write_image_data(&[255, 0, 0, 255].repeat((edge * edge) as usize))
        .unwrap();
    path
}

#[test]
fn the_verdict_names_the_first_reason_to_re_render() {
    let dir = tempfile::tempdir().unwrap();
    let mark = png_file(dir.path(), "mark.png", 8);
    let infos = vec![
        info("/v/a.mp4", 4.0),
        info("/v/b.mp4", 3.0),
        ClipInfo {
            width: 640,
            ..info("/v/c.mp4", 3.0)
        },
        ClipInfo {
            video_codec: "prores".into(),
            ..info("/v/p.mov", 3.0)
        },
    ];
    let verdict = |req: &FinishRequest| {
        plan_with(req, &mut fake(infos.clone())).map(|p| (p.verdict.mode, p.verdict.reason))
    };
    let mut req = request(vec![whole("/v/a.mp4", 4.0), whole("/v/b.mp4", 3.0)]);
    assert_eq!(verdict(&req), Ok(("copy", None)));
    assert_eq!(
        plan_with(&req, &mut fake(infos.clone()))
            .unwrap()
            .verdict
            .seconds,
        7.0
    );
    req.clips[1].end = 2.5;
    assert_eq!(verdict(&req), Ok(("encode", Some("trim"))));
    req.clips[1].end = 3.0;
    req.clips[0].audio = false;
    assert_eq!(verdict(&req), Ok(("encode", Some("silence"))));
    req.clips[0].audio = true;
    req.watermark = Some(Watermark {
        path: mark.to_string_lossy().into(),
        position: Position::BottomRight,
        size: 10.0,
        opacity: 80.0,
        margin: 2.0,
    });
    assert_eq!(verdict(&req), Ok(("encode", Some("watermark"))));
    let mixed = request(vec![whole("/v/a.mp4", 4.0), whole("/v/c.mp4", 3.0)]);
    assert_eq!(verdict(&mixed), Ok(("encode", Some("mismatch"))));
    assert_eq!(
        verdict(&request(vec![whole("/v/p.mov", 3.0)])),
        Ok(("encode", Some("codec")))
    );
    // A silenced clip that has no sound anyway is no reason to re-render.
    let mute = vec![ClipInfo {
        has_audio: false,
        audio_codec: None,
        sample_rate: None,
        channels: None,
        ..info("/v/m.mp4", 2.0)
    }];
    let quiet = FinishRequest {
        clips: vec![FinishClip {
            audio: false,
            ..whole("/v/m.mp4", 2.0)
        }],
        watermark: None,
        quality: Quality::High,
    };
    assert_eq!(
        plan_with(&quiet, &mut fake(mute)).map(|p| p.verdict.mode),
        Ok("copy")
    );
}

#[test]
fn bad_trims_watermarks_and_sizes_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let infos = vec![info("/v/a.mp4", 4.0)];
    let check = |req: &FinishRequest| {
        plan_with(req, &mut fake(infos.clone()))
            .map(|_| ())
            .unwrap_err()
    };
    for (start, end) in [
        (-1.0, 2.0),
        (2.0, 2.01),
        (3.0, 2.0),
        (0.0, 4.2),
        (f64::NAN, 1.0),
    ] {
        assert_eq!(
            check(&request(vec![FinishClip {
                start,
                end,
                ..whole("/v/a.mp4", 4.0)
            }])),
            "TVE_FINISH_TRIM",
            "{start}..{end}"
        );
    }
    assert_eq!(check(&request(vec![])), "TVE_FINISH_PLAN");
    assert_eq!(
        check(&request(vec![whole("/v/a.mp4", 4.0); 61])),
        "TVE_FINISH_PLAN"
    );
    assert_eq!(
        check(&request(vec![whole("/v/missing.mp4", 4.0)])),
        "TVE_FINISH_CLIP"
    );
    let text = dir.path().join("mark.png");
    std::fs::write(&text, b"not a png at all, really not").unwrap();
    let good = png_file(dir.path(), "good.png", 4);
    for (path, size, opacity, margin) in [
        (&text, 10.0, 50.0, 2.0),
        (&good, 60.0, 50.0, 2.0),
        (&good, 10.0, 101.0, 2.0),
        (&good, 10.0, 50.0, 25.0),
    ] {
        let mut req = request(vec![whole("/v/a.mp4", 4.0)]);
        req.watermark = Some(Watermark {
            path: path.to_string_lossy().into(),
            position: Position::Center,
            size,
            opacity,
            margin,
        });
        assert_eq!(check(&req), "TVE_FINISH_WATERMARK");
    }
}

#[test]
fn the_graph_trims_silences_overlays_and_strips_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let mark = png_file(dir.path(), "mark.png", 8);
    let infos = vec![
        info("/v/a.mp4", 4.0),
        ClipInfo {
            fps_numerator: 30000,
            fps_denominator: 1001,
            ..info("/v/b.mp4", 3.0)
        },
    ];
    let mut req = request(vec![
        FinishClip {
            start: 1.0,
            end: 3.5,
            audio: false,
            path: "/v/a.mp4".into(),
        },
        whole("/v/b.mp4", 3.0),
    ]);
    req.watermark = Some(Watermark {
        path: mark.to_string_lossy().into(),
        position: Position::TopRight,
        size: 25.0,
        opacity: 50.0,
        margin: 5.0,
    });
    let p = plan_with(&req, &mut fake(infos)).unwrap();
    let g = graph(&p);
    assert!(g.contains("aevalsrc=0|0:c=stereo:s=48000:d=2.500"), "{g}");
    assert!(g.contains("[1:a:0]aresample=48000"), "{g}");
    assert!(
        g.contains("apad=whole_dur=3.000,asetpts='if(isnan(PTS),N/SR/TB,PTS)'[a1]"),
        "{g}"
    );
    assert!(
        g.contains("fps=24/1"),
        "the first clip's rate is the film's: {g}"
    );
    assert!(g.contains("concat=n=2:v=1:a=1[vc][aout]"), "{g}");
    assert!(
        g.contains("[2:v]format=rgba,scale=80:-2,colorchannelmixer=aa=0.500[wm]"),
        "{g}"
    );
    assert!(g.contains("overlay=x=main_w-overlay_w-16:y=16"), "{g}");
    let args: Vec<String> = encode_args(&p, Path::new("/t/p.txt"), Path::new("/o/x.mp4"))
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let joined = args.join(" ");
    assert!(
        joined.contains("-ss 1.000 -t 2.500 -i /v/a.mp4"),
        "{joined}"
    );
    assert!(
        joined.contains("-t 3.000 -i /v/b.mp4") && !joined.contains("-ss 0.000"),
        "no jump to the very start: {joined}"
    );
    assert!(
        joined.contains("-map_metadata -1 -map_chapters -1 -fflags +bitexact"),
        "{joined}"
    );
    assert!(joined.contains("-crf 20"), "{joined}");
    assert_eq!(args.last().map(String::as_str), Some("/o/x.mp4"));
    assert!(args.iter().any(|a| a == "-n"), "never overwrite");
    // The concat list quotes paths; a quote inside a name cannot end the entry.
    let quoted = plan_with(
        &request(vec![whole("/v/it's.mp4", 2.0)]),
        &mut fake(vec![info("/v/it's.mp4", 2.0)]),
    )
    .unwrap();
    assert!(concat_list(&quoted).starts_with("file '/v/it'\\''s.mp4'\noutpoint "));
    for (position, x, y) in [
        (Position::TopLeft, "x=16", "y=16"),
        (Position::BottomLeft, "x=16", "y=main_h-overlay_h-16"),
        (
            Position::Center,
            "x=(main_w-overlay_w)/2",
            "y=(main_h-overlay_h)/2",
        ),
    ] {
        let (_, overlay) = watermark_chain(
            &Watermark {
                position,
                ..req.watermark.clone().unwrap()
            },
            2,
            320,
        );
        assert!(overlay.contains(x) && overlay.contains(y), "{overlay}");
    }
}

#[test]
fn progress_reads_the_last_out_time() {
    assert_eq!(progress_seconds("frame=1\nout_time_us=500000\nprogress=continue\nout_time_us=2250000\nprogress=continue\n"), Some(2.25));
    assert_eq!(progress_seconds("out_time_us=N/A\n"), None);
    assert_eq!(progress_seconds(""), None);
}

#[test]
fn identical_clips_join_losslessly_without_metadata_and_never_overwrite() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let a = clip(dir.path(), "a.mp4", 2.0, "320x176", false);
    let b = clip(dir.path(), "b.mp4", 1.5, "320x176", false);
    let found = inspect(&a).unwrap();
    assert_eq!(
        (
            found.video_codec.as_str(),
            found.audio_codec.as_deref(),
            found.sample_rate,
            found.has_audio
        ),
        ("h264", Some("aac"), Some(48000), true)
    );
    let p = plan(&request(vec![
        whole(a.to_str().unwrap(), found.seconds),
        whole(b.to_str().unwrap(), inspect(&b).unwrap().seconds),
    ]))
    .unwrap();
    assert_eq!(p.verdict.mode, "copy");
    let target = dir.path().join("out.mp4");
    std::fs::write(&target, b"keep me").unwrap();
    let mut seen = Vec::new();
    let out = run(&p, &target, &AtomicBool::new(false), &mut |f| seen.push(f)).unwrap();
    assert_eq!(out, dir.path().join("out-2.mp4"));
    assert_eq!(std::fs::read(&target).unwrap(), b"keep me");
    assert_eq!(seen.last(), Some(&1.0));
    assert!((duration(&out) - 3.5).abs() < 0.15, "{}", duration(&out));
    let tags = probe(&out, "format_tags:stream_tags");
    assert!(
        !tags.contains("secret prompt") && !tags.contains("workflow") && !tags.contains("Lavf"),
        "{tags}"
    );
    assert!(probe(&out, "stream=codec_name").contains("h264"));
    assert!(std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .all(|e| !e.file_name().to_string_lossy().contains("partial")));
}

#[test]
fn trims_silence_and_a_watermark_re_render_exactly() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let a = clip(dir.path(), "a.mp4", 3.0, "320x176", false);
    let b = clip(dir.path(), "b.mp4", 2.0, "640x352", true);
    let mark = png_file(dir.path(), "mark.png", 16);
    let req = FinishRequest {
        clips: vec![
            FinishClip {
                path: a.to_string_lossy().into(),
                start: 0.5,
                end: 2.0,
                audio: false,
            },
            FinishClip {
                path: b.to_string_lossy().into(),
                start: 0.0,
                end: 1.25,
                audio: true,
            },
        ],
        watermark: Some(Watermark {
            path: mark.to_string_lossy().into(),
            position: Position::BottomRight,
            size: 20.0,
            opacity: 100.0,
            margin: 0.0,
        }),
        quality: Quality::Small,
    };
    let p = plan(&req).unwrap();
    assert_eq!(
        (
            p.verdict.mode,
            p.verdict.reason,
            p.verdict.width,
            p.verdict.height
        ),
        ("encode", Some("watermark"), 320, 176)
    );
    let out = run(
        &p,
        &dir.path().join("film.mp4"),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    assert!((duration(&out) - 2.75).abs() < 0.12, "{}", duration(&out));
    let streams = probe(&out, "stream=codec_type,width,height");
    assert!(
        streams.contains("\"width\": 320") && streams.contains("audio"),
        "{streams}"
    );
    // The first clip's sound was replaced by silence.
    let o = Command::new("ffmpeg")
        .args(["-v", "info", "-t", "1.4", "-i"])
        .arg(&out)
        .args(["-af", "volumedetect", "-vn", "-f", "null", "-"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&o.stderr);
    assert!(
        log.contains("max_volume: -91") || log.contains("max_volume: -inf"),
        "{log}"
    );
    assert!(!probe(&out, "format_tags").contains("secret prompt"));
    // The preview still carries the watermark in its corner: red bottom right, test pattern elsewhere.
    let still = dir.path().join("still.png");
    preview(&p, 1, 0.5, &still).unwrap();
    let decoder = png::Decoder::new(std::fs::File::open(&still).unwrap());
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).unwrap();
    assert_eq!((frame.width, frame.height), (320, 176));
    let step = frame.line_size / frame.width as usize;
    let pixel = |x: usize, y: usize| {
        &buf[y * frame.line_size + x * step..y * frame.line_size + x * step + 3]
    };
    let corner = pixel(310, 170);
    assert!(
        corner[0] > 200 && corner[1] < 60 && corner[2] < 60,
        "{corner:?}"
    );
}

#[test]
fn a_stopped_job_leaves_nothing_behind() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let a = clip(dir.path(), "a.mp4", 2.0, "320x176", false);
    let p = plan(&request(vec![FinishClip {
        path: a.to_string_lossy().into(),
        start: 0.2,
        end: 1.8,
        audio: true,
    }]))
    .unwrap();
    let before: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(
        run(
            &p,
            &dir.path().join("x.mp4"),
            &AtomicBool::new(true),
            &mut |_| {}
        ),
        Err("TVE_FINISH_CANCELLED".into())
    );
    let after: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(before.len(), after.len());
}

#[test]
fn finish_commands_are_registered_and_permitted() {
    let main = include_str!("main.rs");
    let permissions = include_str!("../permissions/video_post.toml");
    for command in [
        "native_tve_finish_inspect",
        "native_tve_finish_plan",
        "native_tve_finish_pick_watermark",
        "native_tve_finish_preview",
        "native_tve_finish_start",
        "native_tve_finish_status",
        "native_tve_finish_cancel",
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

/// `DEAS_LIVE_CLIPS=a.mp4:b.mp4 cargo test --lib live_tve_finish -- --ignored --nocapture`: real clips (read only) into a scratch
/// folder — lossless join, then a trimmed, watermarked re-encode; prints verdicts, durations, stream start offsets and timings.
#[test]
#[ignore]
fn live_tve_finish() {
    let Some(list) = std::env::var_os("DEAS_LIVE_CLIPS") else {
        return;
    };
    let paths: Vec<String> = list
        .to_string_lossy()
        .split(':')
        .map(str::to_owned)
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let infos: Vec<ClipInfo> = paths
        .iter()
        .map(|p| inspect(Path::new(p)).unwrap())
        .collect();
    for i in &infos {
        println!(
            "{} {:.3}s {}x{} {}/{} {} {:?}",
            i.name,
            i.seconds,
            i.width,
            i.height,
            i.fps_numerator,
            i.fps_denominator,
            i.video_codec,
            i.audio_codec
        );
    }
    let whole_req = request(infos.iter().map(|i| whole(&i.path, i.seconds)).collect());
    let p = plan(&whole_req).unwrap();
    let started = std::time::Instant::now();
    let out = run(
        &p,
        &dir.path().join("join.mp4"),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    println!(
        "join {:?} {:?} -> {:.3}s in {:?}",
        p.verdict.mode,
        p.verdict.reason,
        duration(&out),
        started.elapsed()
    );
    let mark = png_file(dir.path(), "mark.png", 64);
    let trimmed = FinishRequest {
        clips: infos
            .iter()
            .map(|i| FinishClip {
                path: i.path.clone(),
                start: 1.0,
                end: (i.seconds - 1.0).max(1.5),
                audio: true,
            })
            .collect(),
        watermark: Some(Watermark {
            path: mark.to_string_lossy().into(),
            position: Position::BottomRight,
            size: 10.0,
            opacity: 70.0,
            margin: 3.0,
        }),
        quality: Quality::Balanced,
    };
    let p = plan(&trimmed).unwrap();
    let started = std::time::Instant::now();
    let out = run(
        &p,
        &dir.path().join("final.mp4"),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    println!(
        "final expected {:.3}s got {:.3}s in {:?}; streams {}",
        p.verdict.seconds,
        duration(&out),
        started.elapsed(),
        probe(&out, "stream=codec_type,start_time,duration")
    );
    println!("tags {}", probe(&out, "format_tags:stream_tags"));
}

#[test]
fn one_damaged_frame_does_not_throw_the_whole_export_away() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let good = clip(dir.path(), "good.mp4", 4.0, "320x176", false);
    let bad = dir.path().join("bad.mp4");
    crate::video_post::test_damage(&good, &bad, 0.5, 1500);
    for path in [&good, &bad] {
        let p = plan(&request(vec![FinishClip {
            start: 0.1,
            ..whole(path.to_str().unwrap(), 3.8)
        }]))
        .unwrap();
        let out = dir.path().join("out.mp4");
        let made = run(&p, &out, &AtomicBool::new(false), &mut |_| {}).unwrap();
        assert!((duration(&made) - 3.7).abs() < 0.2);
    }
}

/// One spoiled frame is accepted, also in a film of several clips; a clip that lost much of its picture is a failed export, wherever the hole is.
#[test]
fn an_export_that_lost_much_of_a_clip_fails() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let good = clip(dir.path(), "good.mp4", 4.0, "320x176", false);
    let size = std::fs::metadata(&good).unwrap().len() as usize;
    let out = dir.path().join("out.mp4");
    for (name, from, length, fine) in [
        ("frame", 0.5, 1500, true),
        ("end", 0.45, size, false),
        ("middle", 0.35, size * 3 / 10, false),
    ] {
        let bad = dir.path().join(format!("{name}.mp4"));
        crate::video_post::test_damage(&good, &bad, from, length);
        let p = plan(&request(vec![
            FinishClip {
                start: 0.1,
                ..whole(bad.to_str().unwrap(), 4.0)
            },
            whole(good.to_str().unwrap(), 4.0),
        ]))
        .unwrap();
        assert_eq!(p.verdict.mode, "encode");
        let made = run(&p, &out, &AtomicBool::new(false), &mut |_| {});
        assert_eq!(made.is_ok(), fine, "{name}: {made:?}");
    }
    assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .contains("partial")));
}

#[test]
fn a_part_that_is_missing_from_the_file_is_refused_before_the_export() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let good = clip(dir.path(), "good.mkv", 4.0, "320x176", false);
    let bytes = std::fs::read(&good).unwrap();
    let cut = dir.path().join("cut.mkv");
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let go = AtomicBool::new(false);
    let part = |path: &Path, start: f64, end: f64| FinishClip {
        start,
        end,
        ..whole(path.to_str().unwrap(), 4.0)
    };
    assert_eq!(shows_a_picture(&part(&good, 3.0, 4.0), &go), Ok(true));
    assert_eq!(shows_a_picture(&part(&cut, 0.0, 1.0), &go), Ok(true));
    assert_eq!(shows_a_picture(&part(&cut, 3.0, 4.0), &go), Ok(false));
    let out = dir.path().join("out.mp4");
    let export = |clip: FinishClip, cancel: bool| {
        let p = plan(&request(vec![clip, part(&good, 0.0, 1.0)])).unwrap();
        assert_eq!(p.verdict.mode, "encode");
        run(&p, &out, &AtomicBool::new(cancel), &mut |_| {})
    };
    assert_eq!(
        export(part(&cut, 3.0, 4.0), false),
        Err("TVE_FINISH_CLIP".into())
    );
    assert_eq!(
        export(part(&good, 3.0, 4.0), true),
        Err("TVE_FINISH_CANCELLED".into())
    );
    assert!(!out.exists());
    assert!(export(part(&good, 3.0, 4.0), false).is_ok());
}

#[test]
fn a_part_after_the_end_of_the_sound_is_joined_with_silence() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let good = clip(dir.path(), "good.mp4", 4.0, "320x176", false);
    let short = dir.path().join("short.mp4");
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&good)
        .args(["-af", "atrim=end=1", "-c:v", "copy", "-c:a", "aac"])
        .arg(&short)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let part = |path: &Path| FinishClip {
        start: 2.0,
        end: 3.0,
        ..whole(path.to_str().unwrap(), 4.0)
    };
    let p = plan(&request(vec![part(&short), part(&good)])).unwrap();
    let out = dir.path().join("out.mp4");
    let made = run(&p, &out, &AtomicBool::new(false), &mut |_| {}).unwrap();
    let facts = stream_facts(&made, "v:0").unwrap();
    assert!((47..=50).contains(&facts.packets), "{}", facts.packets);
}

#[test]
fn a_clip_is_as_long_as_its_picture_when_the_sound_is_longer() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for name in ["long.mkv", "long.mp4"] {
        let path = dir.path().join(name);
        let o = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x176:rate=24:duration=2")
            .args(["-f", "lavfi", "-i", "sine=duration=4"])
            .args(["-pix_fmt", "yuv420p", "-c:v", "libx264", "-c:a", "aac"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let seconds = inspect(&path).unwrap().seconds;
        assert!((seconds - 2.0).abs() < 0.1, "{name}: {seconds}");
    }
}

#[test]
fn removing_the_last_frame_is_a_trim_at_every_frame_rate() {
    let mode = |fps: u32, end: f64| {
        let film = ClipInfo {
            fps_numerator: fps,
            ..info("/v/a.mp4", 4.0)
        };
        plan_with(
            &request(vec![whole("/v/a.mp4", end)]),
            &mut fake(vec![film]),
        )
        .unwrap()
        .verdict
        .reason
    };
    for fps in [24, 60, 120] {
        // "End here" on the second-last frame.
        assert_eq!(mode(fps, 4.0 - 1.5 / f64::from(fps)), Some("trim"), "{fps}");
        // A length rounded to milliseconds is still the whole clip.
        assert_eq!(mode(fps, 3.999), None, "{fps}");
    }
}

/// A clip filmed upright: stored 320x176 with a quarter turn, shown 176x320.
fn phone_clip(dir: &Path) -> (PathBuf, PathBuf) {
    let flat = clip(dir, "flat.mp4", 1.0, "320x176", false);
    let phone = dir.join("phone.mp4");
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-display_rotation", "90", "-i"])
        .arg(&flat)
        .args(["-c", "copy"])
        .arg(&phone)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    (flat, phone)
}

#[test]
fn a_portrait_phone_clip_stays_portrait() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (flat, phone) = phone_clip(dir.path());
    let seconds = inspect(&phone).unwrap().seconds;
    let export = |clips: Vec<FinishClip>, name: &str| {
        let p = plan(&request(clips)).unwrap();
        let out = run(
            &p,
            &dir.path().join(name),
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        let made = inspect(&out).unwrap();
        (p.verdict.mode, made.width, made.height)
    };
    let phone_whole = || whole(phone.to_str().unwrap(), seconds);
    // Trimmed (re-encoded) and copied: shown 176x320 either way.
    let trimmed = FinishClip {
        start: 0.2,
        ..whole(phone.to_str().unwrap(), 0.9)
    };
    assert_eq!(export(vec![trimmed], "trimmed.mp4"), ("encode", 176, 320));
    assert_eq!(
        export(vec![phone_whole()], "copied.mp4"),
        ("copy", 176, 320)
    );
    // Joined with a flat clip it cannot be copied: one of the two would be shown lying down.
    let flat_whole = whole(flat.to_str().unwrap(), seconds);
    assert_eq!(
        export(vec![phone_whole(), flat_whole], "joined.mp4"),
        ("encode", 176, 320)
    );
}

/// The sound of a clip often ends some milliseconds after its picture. Both ways of joining must still give the clips' frame rate.
#[test]
fn a_join_keeps_the_frame_rate_when_the_sound_ends_a_little_later() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, size: &str| {
        let path = dir.path().join(name);
        let o = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg(format!("testsrc=size={size}:rate=24:duration=2.166667"))
            .args(["-f", "lavfi", "-i", "sine=sample_rate=48000:duration=2.2"])
            .args(["-pix_fmt", "yuv420p", "-c:v", "libx264", "-c:a", "aac"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        whole(path.to_str().unwrap(), inspect(&path).unwrap().seconds)
    };
    let (a, small) = (make("a.mp4", "320x176"), make("b.mp4", "160x88"));
    for (clips, mode) in [
        (vec![a.clone(), a.clone(), a.clone()], "copy"),
        (vec![a.clone(), small, a], "encode"),
    ] {
        let p = plan(&request(clips)).unwrap();
        assert_eq!(p.verdict.mode, mode);
        let target = dir.path().join(format!("{mode}.mp4"));
        let out = run(&p, &target, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let facts = stream_facts(&out, "v:0").unwrap();
        assert_eq!((facts.rate, facts.packets), (24.0, 3 * 52), "{mode}");
    }
}

#[test]
fn sound_export_refuses_silent_and_writes_audio_only() {
    if !ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let loud = clip(dir.path(), "loud.mp4", 1.0, "64x64", false);
    let quiet = clip(dir.path(), "quiet.mp4", 1.0, "64x64", true);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    // A clip without a sound track is refused by name.
    let err = super::sound_export(
        &[super::FinishClip {
            path: quiet.to_str().unwrap().into(),
            start: 0.0,
            end: 1.0,
            audio: true,
        }],
        &dir.path().join("out.wav"),
        &cancel,
    )
    .unwrap_err();
    assert!(err.contains("TVE_FINISH_NO_SOUND"), "{err}");
    // With sound it writes an audio-only file.
    let out = dir.path().join("out.wav");
    super::sound_export(
        &[super::FinishClip {
            path: loud.to_str().unwrap().into(),
            start: 0.0,
            end: 1.0,
            audio: true,
        }],
        &out,
        &cancel,
    )
    .unwrap();
    assert!(out.exists());
    assert!(out.metadata().unwrap().len() > 0);
}
