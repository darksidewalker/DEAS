//! TVE Finish (PLAN L-06 M7): a release export of one or more clips with local FFmpeg — no backend, no GPU.
//! Clips are trimmed, ordered, kept with or without sound, optionally watermarked with a PNG and joined into one MP4 without
//! metadata. When nothing has to be re-rendered (no trim, no silencing, no watermark) and every clip shares codec, size, frame
//! rate, pixel format and audio layout, the clips are joined losslessly with the concat demuxer (stream copy). One job runs
//! at a time in the background; progress comes from FFmpeg's `-progress` file, Stop kills the owned process, and the result is
//! written next to the chosen name, never replacing an existing file. Uses the same owned-process runner as Movie Maker's
//! stitch (`movie_stitch.rs`) and the TVE source inspection.
use crate::video_post::{complete, inspect_source, run_encode, run_probe, stream_facts};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

const CLIP_EXT: [&str; 5] = ["mp4", "mov", "mkv", "webm", "m4v"];
const MAX_CLIPS: usize = 60;
const MAX_SECONDS: f64 = 3600.0;
const MIN_SPAN: f64 = 0.04;
const MAX_WATERMARK_BYTES: u64 = 32 * 1024 * 1024;
const MAX_WATERMARK_EDGE: u32 = 8192;
/// Codecs an MP4 holds as they are; anything else is re-encoded.
const COPY_VIDEO: [&str; 4] = ["h264", "hevc", "av1", "vp9"];
const COPY_AUDIO: [&str; 3] = ["aac", "mp3", "opus"];

fn fail(code: &str) -> String {
    code.to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Position {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Quality {
    High,
    Balanced,
    Small,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishClip {
    pub path: String,
    /// Seconds into the source.
    pub start: f64,
    pub end: f64,
    /// False replaces the clip's sound with silence of the same length.
    pub audio: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Watermark {
    pub path: String,
    pub position: Position,
    /// Width in percent of the video width (2–50).
    pub size: f64,
    /// 0–100 %.
    pub opacity: f64,
    /// Distance from the edges in percent of the video width (0–20).
    pub margin: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishRequest {
    pub clips: Vec<FinishClip>,
    #[serde(default)]
    pub watermark: Option<Watermark>,
    pub quality: Quality,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClipInfo {
    pub path: String,
    pub name: String,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps_numerator: u32,
    pub fps_denominator: u32,
    pub has_audio: bool,
    pub video_codec: String,
    pub pixel_format: String,
    pub audio_codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    /// Quarter turns players apply when showing the clip (phone videos); `width` and `height` are as shown.
    #[serde(skip)]
    pub quarter_turns: u8,
}

/// What a run would do: `copy` (lossless) or `encode`, with the first reason that forces re-rendering.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub mode: &'static str,
    pub reason: Option<&'static str>,
    pub seconds: f64,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinishStatus {
    pub id: String,
    /// `running`, `succeeded`, `failed` or `cancelled`.
    pub state: &'static str,
    pub progress: f64,
    pub mode: &'static str,
    pub seconds: f64,
    pub path: Option<String>,
    pub error: Option<String>,
}

fn extension(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Size, rate, length and stream codecs of one clip (the TVE inspection plus one ffprobe stream read).
pub fn inspect(path: &Path) -> Result<ClipInfo, String> {
    if !path.is_absolute()
        || !std::fs::metadata(path).is_ok_and(|m| m.is_file())
        || !CLIP_EXT.contains(&extension(path).as_str())
    {
        return Err(fail("TVE_FINISH_CLIP"));
    }
    let info = inspect_source(path).map_err(|_| fail("TVE_FINISH_CLIP"))?;
    let seconds = info
        .duration_seconds
        .filter(|s| *s > 0.0 && *s <= MAX_SECONDS)
        .ok_or_else(|| fail("TVE_FINISH_CLIP"))?;
    if info.width == 0 || info.height == 0 || info.fps_numerator == 0 || info.fps_denominator == 0 {
        return Err(fail("TVE_FINISH_CLIP"));
    }
    let mut probe = Command::new("ffprobe");
    probe
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file",
            "-show_entries",
        ])
        .arg("stream=codec_type,codec_name,sample_rate,channels:stream_side_data=rotation")
        .args(["-of", "json"])
        .arg(path);
    let json: Value = serde_json::from_slice(
        &run_probe(probe, Duration::from_secs(10)).map_err(|_| fail("TVE_FINISH_CLIP"))?,
    )
    .map_err(|_| fail("TVE_FINISH_CLIP"))?;
    let streams = json["streams"].as_array().cloned().unwrap_or_default();
    let first = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind).cloned();
    let video = first("video").ok_or_else(|| fail("TVE_FINISH_CLIP"))?;
    let audio = first("audio");
    let text = |v: &Value, key: &str| v[key].as_str().filter(|s| s.len() <= 64).map(str::to_owned);
    // FFmpeg turns the picture upright before it is scaled, so the canvas must have the shown shape.
    let rotation = video["side_data_list"]
        .as_array()
        .and_then(|list| list.iter().find_map(|d| d["rotation"].as_f64()))
        .unwrap_or(0.0);
    let quarter_turns = (rotation / 90.0).round().rem_euclid(4.0) as u8;
    let (width, height) = if quarter_turns % 2 == 1 {
        (info.height, info.width)
    } else {
        (info.width, info.height)
    };
    Ok(ClipInfo {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        seconds,
        width,
        height,
        fps_numerator: info.fps_numerator,
        fps_denominator: info.fps_denominator,
        has_audio: audio.is_some(),
        video_codec: text(&video, "codec_name").unwrap_or_default(),
        pixel_format: info.pixel_format,
        audio_codec: audio.as_ref().and_then(|a| text(a, "codec_name")),
        sample_rate: audio
            .as_ref()
            .and_then(|a| text(a, "sample_rate"))
            .and_then(|r| r.parse().ok()),
        channels: audio
            .as_ref()
            .and_then(|a| a["channels"].as_u64())
            .map(|c| c as u32),
        quarter_turns,
    })
}

/// A checked request: clips with their inspection, the canvas (first clip, even edges) and the verdict.
#[derive(Debug)]
pub struct Plan {
    pub clips: Vec<(FinishClip, ClipInfo)>,
    pub watermark: Option<Watermark>,
    pub quality: Quality,
    pub verdict: Verdict,
}

fn check_watermark(w: &Watermark) -> Result<(), String> {
    let path = Path::new(&w.path);
    let bad = || fail("TVE_FINISH_WATERMARK");
    if !path.is_absolute()
        || !(2.0..=50.0).contains(&w.size)
        || !(0.0..=100.0).contains(&w.opacity)
        || !(0.0..=20.0).contains(&w.margin)
    {
        return Err(bad());
    }
    let meta = std::fs::metadata(path).map_err(|_| bad())?;
    if !meta.is_file() || meta.len() > MAX_WATERMARK_BYTES {
        return Err(bad());
    }
    let mut head = [0u8; 24];
    use std::io::Read;
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .map_err(|_| bad())?;
    let edge = |at: usize| u32::from_be_bytes(head[at..at + 4].try_into().unwrap());
    if &head[..8] != b"\x89PNG\r\n\x1a\n"
        || &head[12..16] != b"IHDR"
        || !(1..=MAX_WATERMARK_EDGE).contains(&edge(16))
        || !(1..=MAX_WATERMARK_EDGE).contains(&edge(20))
    {
        return Err(bad());
    }
    Ok(())
}

pub fn plan(req: &FinishRequest) -> Result<Plan, String> {
    plan_with(req, &mut |p| inspect(p))
}

pub fn plan_with(
    req: &FinishRequest,
    inspect: &mut dyn FnMut(&Path) -> Result<ClipInfo, String>,
) -> Result<Plan, String> {
    if req.clips.is_empty() || req.clips.len() > MAX_CLIPS {
        return Err(fail("TVE_FINISH_PLAN"));
    }
    if let Some(w) = &req.watermark {
        check_watermark(w)?;
    }
    let mut clips = Vec::with_capacity(req.clips.len());
    for clip in &req.clips {
        let info = inspect(Path::new(&clip.path))?;
        if !clip.start.is_finite()
            || !clip.end.is_finite()
            || clip.start < 0.0
            || clip.end - clip.start < MIN_SPAN
            || clip.end > info.seconds + 0.05
        {
            return Err(fail("TVE_FINISH_TRIM"));
        }
        clips.push((clip.clone(), info));
    }
    let seconds: f64 = clips.iter().map(|(c, _)| c.end - c.start).sum();
    if seconds > MAX_SECONDS {
        return Err(fail("TVE_FINISH_PLAN"));
    }
    let first = &clips[0].1;
    // Less than half a frame off the end is rounding; one whole frame, also of a 60 fps clip, is a trim.
    let trimmed = clips.iter().any(|(c, i)| {
        let half_frame = 0.5 * f64::from(i.fps_denominator) / f64::from(i.fps_numerator);
        c.start > 0.001 || c.end < i.seconds - half_frame.clamp(0.002, 0.05)
    });
    let silenced = clips.iter().any(|(c, i)| !c.audio && i.has_audio);
    let same = clips.iter().all(|(_, i)| {
        i.video_codec == first.video_codec
            && i.width == first.width
            && i.height == first.height
            && i.quarter_turns == first.quarter_turns
            && i.fps_numerator as u64 * first.fps_denominator as u64
                == first.fps_numerator as u64 * i.fps_denominator as u64
            && i.pixel_format == first.pixel_format
            && i.has_audio == first.has_audio
            && i.audio_codec == first.audio_codec
            && i.sample_rate == first.sample_rate
            && i.channels == first.channels
    });
    let copyable = COPY_VIDEO.contains(&first.video_codec.as_str())
        && first
            .audio_codec
            .as_deref()
            .is_none_or(|a| COPY_AUDIO.contains(&a));
    let reason = if req.watermark.is_some() {
        Some("watermark")
    } else if trimmed {
        Some("trim")
    } else if silenced {
        Some("silence")
    } else if !same {
        Some("mismatch")
    } else if !copyable {
        Some("codec")
    } else {
        None
    };
    let verdict = Verdict {
        mode: if reason.is_some() { "encode" } else { "copy" },
        reason,
        seconds: (seconds * 1000.0).round() / 1000.0,
        width: first.width & !1,
        height: first.height & !1,
    };
    Ok(Plan {
        clips,
        watermark: req.watermark.clone(),
        quality: req.quality,
        verdict,
    })
}

fn fps(p: &Plan) -> String {
    let i = &p.clips[0].1;
    format!("{}/{}", i.fps_numerator, i.fps_denominator)
}

/// Watermark chain on input `index`, scaled against the canvas width; outputs `[wm]`.
fn watermark_chain(w: &Watermark, index: usize, width: u32) -> (String, String) {
    let pixels = (((width as f64) * w.size / 100.0 / 2.0).round() as u32 * 2).max(2);
    let margin = ((width as f64) * w.margin / 100.0).round() as u32;
    let (x, y) = match w.position {
        Position::TopLeft => (format!("{margin}"), format!("{margin}")),
        Position::TopRight => (format!("main_w-overlay_w-{margin}"), format!("{margin}")),
        Position::BottomLeft => (format!("{margin}"), format!("main_h-overlay_h-{margin}")),
        Position::BottomRight => (
            format!("main_w-overlay_w-{margin}"),
            format!("main_h-overlay_h-{margin}"),
        ),
        Position::Center => (
            "(main_w-overlay_w)/2".to_owned(),
            "(main_h-overlay_h)/2".to_owned(),
        ),
    };
    (
        format!(
            "[{index}:v]format=rgba,scale={pixels}:-2,colorchannelmixer=aa={:.3}[wm]",
            w.opacity / 100.0
        ),
        format!("overlay=x={x}:y={y}:format=auto"),
    )
}

/// The re-encode filter graph; outputs `[vout]` and `[aout]`.
pub fn graph(p: &Plan) -> String {
    let (w, h) = (p.verdict.width, p.verdict.height);
    let rate = fps(p);
    let mut g = Vec::new();
    let mut joined = String::new();
    for (i, (clip, info)) in p.clips.iter().enumerate() {
        let length = clip.end - clip.start;
        g.push(format!(
            "[{i}:v:0]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,fps={rate},format=yuv420p,setsar=1,settb=AVTB[v{i}]"
        ));
        g.push(if clip.audio && info.has_audio {
            format!("[{i}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,apad=whole_dur={length:.3}[a{i}]")
        } else {
            format!("aevalsrc=0|0:c=stereo:s=48000:d={length:.3},aformat=sample_fmts=fltp[a{i}]")
        });
        joined.push_str(&format!("[v{i}][a{i}]"));
    }
    g.push(format!(
        "{joined}concat=n={}:v=1:a=1[vc][aout]",
        p.clips.len()
    ));
    match &p.watermark {
        Some(mark) => {
            let (chain, overlay) = watermark_chain(mark, p.clips.len(), w);
            g.push(chain);
            g.push(format!("[vc][wm]{overlay},format=yuv420p[vout]"));
        }
        None => g.push("[vc]null[vout]".into()),
    }
    g.join(";")
}

const HEAD: [&str; 7] = [
    "-hide_banner",
    "-nostdin",
    "-nostats",
    "-v",
    "error",
    "-protocol_whitelist",
    "file",
];
/// Metadata stripped: no global, chapter or stream tags, no encoder tag.
const CLEAN: [&str; 10] = [
    "-map_metadata",
    "-1",
    "-map_chapters",
    "-1",
    "-fflags",
    "+bitexact",
    "-flags:v",
    "+bitexact",
    "-flags:a",
    "+bitexact",
];

fn os(items: &[&str]) -> Vec<std::ffi::OsString> {
    items.iter().map(Into::into).collect()
}

pub fn encode_args(p: &Plan, progress: &Path, output: &Path) -> Vec<std::ffi::OsString> {
    let mut a = os(&HEAD);
    a.push("-progress".into());
    a.push(progress.into());
    for (clip, _) in &p.clips {
        a.extend(os(&[
            "-ss",
            &format!("{:.3}", clip.start),
            "-t",
            &format!("{:.3}", clip.end - clip.start),
            "-i",
        ]));
        a.push(PathBuf::from(&clip.path).into());
    }
    if let Some(w) = &p.watermark {
        a.push("-i".into());
        a.push(PathBuf::from(&w.path).into());
    }
    a.push("-filter_complex".into());
    a.push(graph(p).into());
    let (preset, crf) = match p.quality {
        Quality::High => ("slow", "16"),
        Quality::Balanced => ("medium", "20"),
        Quality::Small => ("medium", "26"),
    };
    a.extend(os(&[
        "-map", "[vout]", "-map", "[aout]", "-c:v", "libx264", "-preset", preset, "-crf", crf,
        "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k",
    ]));
    a.extend(os(&CLEAN));
    a.extend(os(&["-movflags", "+faststart", "-f", "mp4", "-n"]));
    a.push(output.into());
    a
}

/// Concat demuxer list: every path single-quoted with `'` escaped as `'\''`.
pub fn concat_list(p: &Plan) -> String {
    p.clips
        .iter()
        .map(|(c, _)| format!("file '{}'\n", c.path.replace('\'', "'\\''")))
        .collect()
}

pub fn copy_args(list: &Path, progress: &Path, output: &Path) -> Vec<std::ffi::OsString> {
    let mut a = os(&HEAD);
    a.push("-progress".into());
    a.push(progress.into());
    a.extend(os(&["-f", "concat", "-safe", "0", "-i"]));
    a.push(list.into());
    a.extend(os(&["-map", "0:v:0", "-map", "0:a:0?", "-c", "copy"]));
    a.extend(os(&CLEAN));
    a.extend(os(&["-movflags", "+faststart", "-f", "mp4", "-n"]));
    a.push(output.into());
    a
}

/// `name.mp4`, then `name-2.mp4` …; never an existing file.
fn fresh_names(target: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "finish".into());
    (1..500).map(move |n| {
        target.with_file_name(if n == 1 {
            format!("{stem}.mp4")
        } else {
            format!("{stem}-{n}.mp4")
        })
    })
}

/// Last `out_time_us` of FFmpeg's progress file, in seconds.
pub fn progress_seconds(text: &str) -> Option<f64> {
    text.lines()
        .rev()
        .find_map(|l| l.strip_prefix("out_time_us="))
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v >= 0.0)
        .map(|us| us / 1_000_000.0)
}

/// The frames the result has when no clip lost any: copied clips keep their own rate, encoded ones get the first clip's.
fn planned_frames(p: &Plan) -> Option<f64> {
    let first = &p.clips.first()?.1;
    let rate = first.fps_numerator as f64 / first.fps_denominator as f64;
    let mut frames = 0.0;
    for (clip, _) in &p.clips {
        let source = stream_facts(Path::new(&clip.path), "v:0")?;
        let seconds = (clip.end.min(source.seconds) - clip.start).max(0.0);
        frames += seconds
            * if p.verdict.mode == "copy" {
                source.rate
            } else {
                rate
            };
    }
    Some(frames)
}

/// Runs a planned job to `target` (or the next free name), reporting progress 0–1. Blocking.
pub fn run(
    p: &Plan,
    target: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<PathBuf, String> {
    let folder = target.parent().ok_or_else(|| fail("TVE_FINISH_WRITE"))?;
    if !folder.is_dir() {
        return Err(fail("TVE_FINISH_WRITE"));
    }
    let work = tempfile::tempdir().map_err(|_| fail("TVE_FINISH_WRITE"))?;
    let progress_file = work.path().join("progress.txt");
    let partial = folder.join(format!(
        ".finish-{}-{}.partial.mp4",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let mut command = Command::new("ffmpeg");
    if p.verdict.mode == "copy" {
        let list = work.path().join("clips.txt");
        std::fs::write(&list, concat_list(p)).map_err(|_| fail("TVE_FINISH_WRITE"))?;
        command.args(copy_args(&list, &progress_file, &partial));
    } else {
        command.args(encode_args(p, &progress_file, &partial));
    }
    let timeout = Duration::from_secs(900 + (p.verdict.seconds * 30.0) as u64);
    let total = p.verdict.seconds.max(0.001);
    let result = std::thread::scope(|scope| {
        let worker = scope.spawn(|| run_encode(command, timeout, cancel));
        while !worker.is_finished() {
            if let Some(done) = std::fs::read_to_string(&progress_file)
                .ok()
                .and_then(|t| progress_seconds(&t))
            {
                progress((done / total).clamp(0.0, 0.99));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        worker
            .join()
            .unwrap_or_else(|_| Err("TVE_FINISH_FFMPEG".into()))
    })
    .and_then(|messages| {
        if messages && !planned_frames(p).is_some_and(|n| complete(&partial, p.verdict.seconds, n))
        {
            return Err("TVE_FINISH_FFMPEG".into());
        }
        Ok(())
    });
    if let Err(e) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(
            if cancel.load(Ordering::Relaxed) || e.starts_with("AUDIO_CANCELLED") {
                fail("TVE_FINISH_CANCELLED")
            } else if e.starts_with("VIDEO_TOOL_MISSING") {
                fail("TVE_FINISH_TOOL")
            } else {
                fail("TVE_FINISH_FFMPEG")
            },
        );
    }
    let name = crate::publish::publish(&partial, fresh_names(target))
        .ok_or_else(|| fail("TVE_FINISH_WRITE"))?;
    progress(1.0);
    Ok(name)
}

/// One still of the finished film at `at` seconds into clip `index` (after its trim start), watermark included.
pub fn preview(p: &Plan, index: usize, at: f64, output: &Path) -> Result<(), String> {
    let (clip, _) = p.clips.get(index).ok_or_else(|| fail("TVE_FINISH_PLAN"))?;
    let at = (clip.start + at.max(0.0)).min((clip.end - 0.01).max(clip.start));
    let (w, h) = (p.verdict.width, p.verdict.height);
    let mut a = os(&HEAD);
    a.extend(os(&["-ss", &format!("{at:.3}"), "-i"]));
    a.push(PathBuf::from(&clip.path).into());
    let base = format!("[0:v:0]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1");
    let graph = match &p.watermark {
        Some(mark) => {
            a.push("-i".into());
            a.push(PathBuf::from(&mark.path).into());
            let (chain, overlay) = watermark_chain(mark, 1, w);
            format!("{base}[b];{chain};[b][wm]{overlay}[out]")
        }
        None => format!("{base}[out]"),
    };
    a.extend(os(&[
        "-filter_complex",
        &graph,
        "-map",
        "[out]",
        "-frames:v",
        "1",
        "-y",
    ]));
    a.push(output.into());
    let mut command = Command::new("ffmpeg");
    command.args(a);
    run_encode(command, Duration::from_secs(30), &AtomicBool::new(false))
        .map(|_| ())
        .map_err(|e| {
            if e.starts_with("VIDEO_TOOL_MISSING") {
                fail("TVE_FINISH_TOOL")
            } else {
                fail("TVE_FINISH_FFMPEG")
            }
        })
}

// ── job and commands ─────────────────────────────────────────────────────────

struct Job {
    status: FinishStatus,
    cancel: Arc<AtomicBool>,
}
static JOB: Mutex<Option<Job>> = Mutex::new(None);

fn log(text: &str) {
    crate::logs::push(crate::logs::Source::Deas, text);
}

fn update(id: &str, change: impl FnOnce(&mut FinishStatus)) {
    if let Some(job) = JOB
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .filter(|j| j.status.id == id)
    {
        change(&mut job.status);
    }
}

/// Clip facts for the Finish list (1–60 paths).
#[tauri::command(async)]
pub fn native_tve_finish_inspect(paths: Vec<String>) -> Result<Vec<ClipInfo>, String> {
    if paths.is_empty() || paths.len() > MAX_CLIPS {
        return Err(fail("TVE_FINISH_PLAN"));
    }
    paths.iter().map(|p| inspect(Path::new(p))).collect()
}

/// The copy/re-encode verdict without running anything.
#[tauri::command(async)]
pub fn native_tve_finish_plan(request: FinishRequest) -> Result<Verdict, String> {
    plan(&request).map(|p| p.verdict)
}

/// A PNG chosen in the native open dialog, checked like a watermark (≤ 32 MiB, ≤ 8192 px); `None` when cancelled.
#[tauri::command]
pub async fn native_tve_finish_pick_watermark(title: String) -> Result<Option<String>, String> {
    if title.is_empty() || title.len() > 200 || title.chars().any(char::is_control) {
        return Err(fail("TVE_FINISH_PLAN"));
    }
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("PNG", &["png"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let path = file.path().to_string_lossy().into_owned();
    check_watermark(&Watermark {
        path: path.clone(),
        position: Position::BottomRight,
        size: 10.0,
        opacity: 100.0,
        margin: 0.0,
    })?;
    Ok(Some(path))
}

/// Preview still into the app cache (`tve-finish/preview-<uuid>.png`, the last eight kept).
#[tauri::command]
pub async fn native_tve_finish_preview(
    app: tauri::AppHandle,
    request: FinishRequest,
    index: usize,
    at: f64,
) -> Result<String, String> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| fail("TVE_FINISH_WRITE"))?
        .join("tve-finish");
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|_| fail("TVE_FINISH_WRITE"))?;
        let mut old: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
            .map(|r| {
                r.flatten()
                    .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
                    .collect()
            })
            .unwrap_or_default();
        old.sort();
        for (_, p) in old.iter().rev().skip(7) {
            let _ = std::fs::remove_file(p);
        }
        let p = plan(&request)?;
        let out = dir.join(format!("preview-{}.png", uuid::Uuid::new_v4().simple()));
        preview(&p, index, at, &out)?;
        Ok(out.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| fail("TVE_FINISH_FFMPEG"))?
}

/// Asks for the target in the native Save dialog, then starts the background job; `None` when the dialog was cancelled.
#[tauri::command]
pub async fn native_tve_finish_start(
    request: FinishRequest,
    title: String,
) -> Result<Option<FinishStatus>, String> {
    if title.is_empty() || title.len() > 200 || title.chars().any(char::is_control) {
        return Err(fail("TVE_FINISH_PLAN"));
    }
    if JOB
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|j| j.status.state == "running")
    {
        return Err(fail("TVE_FINISH_BUSY"));
    }
    let checked =
        tauri::async_runtime::spawn_blocking(move || plan(&request).map(|p| (p, request)))
            .await
            .map_err(|_| fail("TVE_FINISH_PLAN"))??;
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("MP4", &["mp4"])
        .set_file_name("finish.mp4")
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let target = file.path().with_extension("mp4");
    start_job(checked.0, target).map(Some)
}

fn start_job(p: Plan, target: PathBuf) -> Result<FinishStatus, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    let status = FinishStatus {
        id: uuid::Uuid::new_v4().to_string(),
        state: "running",
        progress: 0.0,
        mode: p.verdict.mode,
        seconds: p.verdict.seconds,
        path: None,
        error: None,
    };
    {
        let mut slot = JOB.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|j| j.status.state == "running") {
            return Err(fail("TVE_FINISH_BUSY"));
        }
        *slot = Some(Job {
            status: status.clone(),
            cancel: cancel.clone(),
        });
    }
    log(&format!(
        "INFO: tve.finish operation=start operationId={} clips={} mode={} seconds={:.3}",
        status.id,
        p.clips.len(),
        p.verdict.mode,
        p.verdict.seconds
    ));
    let id = status.id.clone();
    std::thread::Builder::new()
        .name("tve-finish".into())
        .spawn(move || {
            let mut logged = 0u32;
            let mut report = |fraction: f64| {
                let step = (fraction * 4.0).floor() as u32;
                if (1..4).contains(&step) && step > logged {
                    logged = step;
                    log(&format!("INFO: tve.finish operation=progress operationId={id} percent={}", step * 25));
                }
                update(&id, |s| s.progress = fraction);
            };
            let outcome = run(&p, &target, &cancel, &mut report);
            match &outcome {
                Ok(path) => {
                    log(&format!("INFO: tve.finish operation=finish operationId={id} outcome=succeeded"));
                    // Provenance (PLAN L-07 F6): the release links back to its clips in the media index.
                    let sources: Vec<String> = p.clips.iter().map(|(c, _)| c.path.clone()).collect();
                    crate::media_index::derived(path, &sources, if sources.len() > 1 { "join" } else { "finish" });
                    let path = path.to_string_lossy().into_owned();
                    update(&id, |s| {
                        s.state = "succeeded";
                        s.progress = 1.0;
                        s.path = Some(path);
                    });
                }
                Err(code) if code == "TVE_FINISH_CANCELLED" => {
                    log(&format!("INFO: tve.finish operation=finish operationId={id} outcome=cancelled"));
                    update(&id, |s| s.state = "cancelled");
                }
                Err(code) => {
                    log(&format!("ERROR: tve.finish operation=finish operationId={id} outcome=failed code={code}"));
                    let code = code.clone();
                    update(&id, |s| {
                        s.state = "failed";
                        s.error = Some(code);
                    });
                }
            }
        })
        .map_err(|_| fail("TVE_FINISH_FFMPEG"))?;
    Ok(status)
}

#[tauri::command]
pub fn native_tve_finish_status() -> Option<FinishStatus> {
    JOB.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|j| j.status.clone())
}

/// Stops the running job (the owned FFmpeg process is killed; the partial file is removed).
#[tauri::command]
pub fn native_tve_finish_cancel(id: String) -> bool {
    let slot = JOB.lock().unwrap_or_else(|e| e.into_inner());
    match slot.as_ref() {
        Some(job) if job.status.id == id && job.status.state == "running" => {
            job.cancel.store(true, Ordering::SeqCst);
            log(&format!("INFO: tve.finish operation=stop operationId={id}"));
            true
        }
        _ => false,
    }
}

#[cfg(test)]
#[path = "tve_finish_tests.rs"]
mod tests;
