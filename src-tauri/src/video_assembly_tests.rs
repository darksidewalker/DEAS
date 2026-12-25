use super::*;
use std::process::Command;

fn info(path: &str, width: u32, height: u32, fps: u32, seconds: f64, has_audio: bool) -> ClipInfo {
    ClipInfo {
        path: path.into(),
        name: path.into(),
        seconds,
        width,
        height,
        fps_numerator: fps,
        fps_denominator: 1,
        has_audio,
        video_codec: "h264".into(),
        pixel_format: "yuv420p".into(),
        audio_codec: None,
        sample_rate: None,
        channels: None,
        color_space: None,
        quarter_turns: 0,
    }
}
fn request(count: usize) -> AssemblyRequest {
    AssemblyRequest {
        clips: (0..count)
            .map(|i| AssemblyClip {
                path: format!("/c/{i}.mp4"),
                label: format!("clip {i}"),
            })
            .collect(),
        layout: Layout::Row,
        columns: 2,
        fit: Fit::Contain,
        shape: Shape::Auto,
        max_edge: 3840,
        length: Length::Longest,
        labels: None,
        sound: Sound::None,
        quality: Quality::Balanced,
        encoder: Encoder::Cpu,
    }
}
fn planned(req: &AssemblyRequest, infos: Vec<ClipInfo>) -> Result<Plan, String> {
    let mut infos = infos.into_iter();
    plan_with(req, &mut |_| Ok(infos.next().unwrap()))
}

#[test]
fn a_tile_is_as_large_as_the_largest_clip_until_the_picture_would_pass_the_limit() {
    let hd = [(1280, 720), (1280, 720)];
    assert_eq!(tile_size(&hd, Shape::Auto, 2, 1, 3840), (1280, 720));
    assert_eq!(tile_size(&hd, Shape::Auto, 2, 1, 1920), (960, 540));
    // A small source beside its upscale keeps the upscale's detail.
    assert_eq!(
        tile_size(&[(640, 360), (1920, 1080)], Shape::Auto, 2, 1, 3840),
        (1920, 1080)
    );
    assert_eq!(tile_size(&hd, Shape::Square, 1, 2, 3840), (1280, 1280));
    assert_eq!(
        tile_size(&[(833, 1217); 2], Shape::Auto, 2, 1, 3840),
        (832, 1216)
    );
    // Many columns are limited by their sum.
    let (w, _) = tile_size(&[(1920, 1080); 5], Shape::Auto, 5, 1, 3840);
    assert_eq!(w * 5, 3840);
}

#[test]
fn the_verdict_takes_the_fastest_rate_the_chosen_length_and_only_clips_with_sound() {
    let clips = || {
        vec![
            info("a", 1280, 720, 24, 5.0, true),
            info("b", 1280, 720, 60, 2.0, false),
            info("c", 1280, 720, 30, 4.0, true),
        ]
    };
    let mut req = request(3);
    req.layout = Layout::Grid;
    req.sound = Sound::Mix;
    let p = planned(&req, clips()).unwrap();
    assert_eq!(
        p.verdict,
        Verdict {
            width: 2560,
            height: 1440,
            columns: 2,
            rows: 2,
            fps: 60.0,
            seconds: 5.0,
            sounds: 2
        }
    );
    // The silent clip is neither an input of the mix nor counted in it.
    let sound = sound_graph(&p).unwrap();
    assert!(sound.contains("[0:a:0]") && sound.contains("[2:a:0]") && !sound.contains("[1:a"));
    assert!(sound.ends_with("[a0][a2]amix=inputs=2:duration=longest:dropout_transition=0[a]"));
    req.length = Length::Shortest;
    assert_eq!(planned(&req, clips()).unwrap().verdict.seconds, 2.0);
    req.sound = Sound::Clip { index: 1 };
    assert_eq!(planned(&req, clips()).unwrap_err(), "VIDEO_ASSEMBLY_SILENT");
    req.sound = Sound::Mix;
    let silent = planned(
        &request(2),
        vec![
            info("a", 64, 64, 24, 1.0, false),
            info("b", 64, 64, 24, 1.0, false),
        ],
    )
    .unwrap();
    assert!(sound_graph(&silent).is_none());
}

#[test]
fn the_graph_fits_holds_centres_and_labels() {
    let mut req = request(3);
    req.layout = Layout::Grid;
    req.labels = Some(Labels {
        position: LabelPosition::BottomRight,
        size: 5.0,
    });
    req.clips[1].label = "  ".into();
    let clips = || {
        vec![
            info("a", 1280, 720, 24, 5.0, true),
            info("b", 640, 480, 24, 2.0, false),
            info("c", 1280, 720, 24, 5.0, true),
        ]
    };
    let p = planned(&req, clips()).unwrap();
    let g = picture_graph(&p, true, false);
    assert!(g.contains("force_original_aspect_ratio=decrease") && g.contains("pad=1280:720"));
    // Only the short clip is held, and only for the missing time (plus the second `-t` cuts off).
    assert_eq!(g.matches("tpad").count(), 1);
    assert!(g.contains("tpad=stop_mode=clone:stop_duration=4.000"));
    // The third clip sits in the middle of its row; empty labels draw nothing.
    assert!(g.contains("layout=0_0|1280_0|640_720"));
    assert!(g.contains("l0.txt:expansion=none") && !g.contains("l1.txt"));
    assert!(g.contains("x=w-text_w-29:y=h-text_h-29"));
    // Untagged SD is read as BT.601, HD as BT.709; everything leaves as BT.709.
    assert!(g.contains("[1:v:0]") && g.contains("in_color_matrix=bt601:out_color_matrix=bt709"));
    assert!(!picture_graph(&p, true, true).contains("tpad"));
    req.fit = Fit::Cover;
    let g = picture_graph(&planned(&req, clips()).unwrap(), false, false);
    assert!(g.contains("increase") && g.contains("crop=1280:720") && !g.contains("drawtext"));
}

#[test]
fn impossible_requests_are_refused_before_anything_runs() {
    let two = || {
        vec![
            info("a", 64, 64, 24, 1.0, true),
            info("b", 64, 64, 24, 1.0, true),
        ]
    };
    let one = planned(&request(1), two());
    assert_eq!(one.unwrap_err(), "VIDEO_ASSEMBLY_PLAN");
    let mut req = request(2);
    req.max_edge = 100_000;
    assert!(planned(&req, two()).is_err());
    let mut req = request(2);
    req.layout = Layout::Grid;
    req.columns = 0;
    assert!(planned(&req, two()).is_err());
    let mut req = request(2);
    req.sound = Sound::Clip { index: 7 };
    assert!(planned(&req, two()).is_err());
    assert_eq!(
        plan(&request(2)).unwrap_err(),
        "VIDEO_ASSEMBLY_CLIP",
        "missing files"
    );
    assert!(serde_json::from_value::<AssemblyRequest>(
        serde_json::json!({"clips": [], "extra": 1})
    )
    .is_err());
}

#[test]
fn the_request_the_page_sends_is_accepted() {
    let req: AssemblyRequest = serde_json::from_value(serde_json::json!({
        "clips": [{"path": "/a.mp4", "label": "A"}, {"path": "/b.mp4", "label": ""}],
        "layout": "grid", "columns": 2, "fit": "cover", "shape": "9:16", "maxEdge": 3840, "length": "shortest",
        "labels": {"position": "top-left", "size": 6}, "sound": {"kind": "clip", "index": 1}, "quality": "small", "encoder": "auto"
    }))
    .unwrap();
    assert_eq!(
        (req.layout, req.shape, req.sound),
        (Layout::Grid, Shape::Tall, Sound::Clip { index: 1 })
    );
}

#[test]
fn assembly_commands_are_registered_and_permitted() {
    let main = include_str!("main.rs");
    let permissions = include_str!("../permissions/video_post.toml");
    assert!(include_str!("../capabilities/main.json").contains("\"allow-native-video-assembly\""));
    for command in [
        "native_videos_pick",
        "native_video_assembly_plan",
        "native_video_assembly_preview",
        "native_video_assembly_start",
        "native_video_assembly_status",
        "native_video_assembly_cancel",
    ] {
        assert!(
            main.contains(&format!("deas::video_assembly::{command},")),
            "{command} registered"
        );
        assert!(
            permissions.contains(&format!("\"{command}\"")),
            "{command} permitted"
        );
    }
}

// ── real FFmpeg runs on small generated clips, CPU encoder only (skipped without FFmpeg) ──

fn make(dir: &Path, name: &str, args: &[&str]) -> Option<String> {
    let path = dir.join(name);
    let made = Command::new("ffmpeg")
        .args(["-hide_banner", "-v", "error", "-y"])
        .args(args)
        .arg(&path)
        .status()
        .is_ok_and(|s| s.success());
    made.then(|| path.to_string_lossy().into_owned())
}
/// The RGB value of one pixel at `at` seconds.
fn pixel(path: &Path, at: f64, x: u32, y: u32) -> [u8; 3] {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-ss", &at.to_string(), "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale=in_color_matrix=bt709:out_range=pc,format=rgb24,crop=1:1:{x}:{y}"),
            "-f",
            "rawvideo",
            "-",
        ])
        .output()
        .unwrap()
        .stdout;
    [out[0], out[1], out[2]]
}
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 14)
}

#[test]
fn mixed_clips_become_one_file_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    // Different size, rate, length and colour matrix; one without sound; an apostrophe and an umlaut in the name.
    let Some(red) = make(
        dir.path(),
        "it's röt.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=red:s=320x180:r=24:d=2,scale=out_color_matrix=bt709",
            "-f",
            "lavfi",
            "-i",
            "sine=d=2",
            "-colorspace",
            "bt709",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
    ) else {
        eprintln!("skipped: ffmpeg not usable");
        return;
    };
    let green = make(
        dir.path(),
        "green.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=0x00ff00:s=160x160:r=30:d=1,scale=out_color_matrix=bt601",
            "-colorspace",
            "smpte170m",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ],
    )
    .unwrap();
    let mut req = request(2);
    req.clips[0].path = red;
    req.clips[1].path = green;
    req.clips[0].label = "50% \\ 'a': ü %{n}".into();
    req.labels = Some(Labels {
        position: LabelPosition::TopLeft,
        size: 10.0,
    });
    req.sound = Sound::Mix;
    let p = plan(&req).unwrap();
    assert_eq!(
        (p.verdict.width, p.verdict.height, p.verdict.sounds),
        (640, 180, 1)
    );
    let still = dir.path().join("still.png");
    let labels = preview(&p, 1.8, &still);
    if labels == Err("VIDEO_ASSEMBLY_FONT".into()) {
        eprintln!("skipped: no font or drawtext");
        return;
    }
    labels.unwrap();
    assert!(near(pixel(&still, 0.0, 480, 90), [0, 255, 0]));
    let target = dir.path().join("out.mp4");
    std::fs::write(&target, b"keep me").unwrap();
    let mut seen = vec![];
    let made = run(&p, &target, &AtomicBool::new(false), &mut |f| seen.push(f)).unwrap();
    // SVT-AV1 when this FFmpeg has it: its banner must not count as a failure.
    if ask(&["-hide_banner", "-encoders"])
        .unwrap()
        .contains("libsvtav1")
    {
        assert_eq!(made.encoder.as_deref(), Some("libsvtav1"));
    }
    assert_eq!(made.path, dir.path().join("out-2.mp4"));
    assert_eq!(std::fs::read(&target).unwrap(), b"keep me");
    let got = inspect(&made.path).unwrap();
    assert_eq!(
        (got.width, got.height, got.has_audio, got.fps_numerator),
        (640, 180, true, 30)
    );
    assert!((got.seconds - 2.0).abs() < 0.1, "{}", got.seconds);
    assert_eq!(got.color_space.as_deref(), Some("bt709"));
    assert!(near(pixel(&made.path, 1.8, 160, 150), [255, 0, 0]));
    // The one-second clip is held on its last frame, in its own colour although its matrix differs.
    assert!(near(pixel(&made.path, 1.8, 480, 90), [0, 255, 0]));
    assert_eq!(seen.last(), Some(&1.0));
    // Stop leaves nothing behind.
    let stopped = run(&p, &target, &AtomicBool::new(true), &mut |_| {});
    assert_eq!(stopped.err().as_deref(), Some("VIDEO_ASSEMBLY_CANCELLED"));
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 5, "{names:?}");
}
