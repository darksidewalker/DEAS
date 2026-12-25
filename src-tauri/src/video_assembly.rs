//! Video assembly (PLAN R-02): 2–16 local videos beside each other in one AV1 file, with local FFmpeg. Every clip keeps its
//! own time from its start; it is fitted into one tile size (whole, filled or stretched), brought to the fastest clip's frame
//! rate and to BT.709, optionally labelled, and held on its last frame while longer clips still play. Sound is none, one clip or
//! a mix of the clips that have some. Uses the Grid wizard's comparison-video encoder choice and TVE Finish's job, progress and
//! no-clobber publication. Joining clips one after the other is a separate contract: TVE Finish.
use crate::grid_video::{encoder_args, encoder_command, encoders, label_font};
use crate::media_job::{export, preview_file, JobSlot, JobStatus, Made};
use crate::tve_finish::{inspect, os, ClipInfo, CLEAN, HEAD};
use crate::video_post::run_tool;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

const MAX_CLIPS: usize = 16;
const EDGES: std::ops::RangeInclusive<u32> = 640..=7680;
const BACKGROUND: &str = "0x101116";
const VIDEO_EXT: [&str; 5] = ["mp4", "mov", "mkv", "webm", "m4v"];

fn fail(code: &str) -> String {
    format!("VIDEO_ASSEMBLY_{code}")
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Layout {
    Row,
    Column,
    Grid,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fit {
    /// The whole picture, with bars where the shape differs.
    Contain,
    /// Fills the tile and cuts what does not fit.
    Cover,
    Stretch,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub enum Shape {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "16:9")]
    Wide,
    #[serde(rename = "4:3")]
    Classic,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "3:4")]
    Portrait,
    #[serde(rename = "9:16")]
    Tall,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LabelPosition {
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    Bottom,
    BottomRight,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Sound {
    None,
    Clip { index: usize },
    Mix,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Quality {
    High,
    Balanced,
    Small,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Encoder {
    /// AV1 on the graphics card when FFmpeg can use it, else on the CPU.
    Auto,
    Cpu,
}
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Length {
    Longest,
    Shortest,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssemblyClip {
    pub path: String,
    pub label: String,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Labels {
    pub position: LabelPosition,
    /// Text height in percent of the tile height (2–20).
    pub size: f64,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssemblyRequest {
    /// In reading order: left to right, top to bottom.
    pub clips: Vec<AssemblyClip>,
    pub layout: Layout,
    /// Used by the grid only.
    pub columns: u32,
    pub fit: Fit,
    pub shape: Shape,
    /// Longest side the finished picture may have; tiles are never larger than the clips need.
    pub max_edge: u32,
    pub length: Length,
    #[serde(default)]
    pub labels: Option<Labels>,
    pub sound: Sound,
    pub quality: Quality,
    pub encoder: Encoder,
}

/// What the run would make.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub width: u32,
    pub height: u32,
    pub columns: u32,
    pub rows: u32,
    pub fps: f64,
    pub seconds: f64,
    /// How many clips are heard.
    pub sounds: usize,
}

#[derive(Debug)]
pub struct Plan {
    pub clips: Vec<(AssemblyClip, ClipInfo)>,
    pub request: AssemblyRequest,
    pub tile: (u32, u32),
    /// The fastest clip's rate, so no clip loses frames.
    pub fps: (u32, u32),
    pub sounds: Vec<usize>,
    pub verdict: Verdict,
}

fn even(n: f64) -> u32 {
    ((n / 2.0).floor() as u32).max(1) * 2
}

/// One tile: the shape (the first clip's, unless one is chosen) just large enough for the largest clip, scaled down when the
/// whole picture would pass `max_edge`.
pub fn tile_size(
    sizes: &[(u32, u32)],
    shape: Shape,
    columns: u32,
    rows: u32,
    max_edge: u32,
) -> (u32, u32) {
    let ratio = match shape {
        Shape::Auto => sizes[0].0 as f64 / sizes[0].1 as f64,
        Shape::Wide => 16.0 / 9.0,
        Shape::Classic => 4.0 / 3.0,
        Shape::Square => 1.0,
        Shape::Portrait => 3.0 / 4.0,
        Shape::Tall => 9.0 / 16.0,
    };
    // The first of the largest, so equal sizes keep the first clip's own size.
    let largest = sizes.iter().fold(sizes[0], |best, s| {
        if s.0 as u64 * s.1 as u64 > best.0 as u64 * best.1 as u64 {
            *s
        } else {
            best
        }
    });
    let width = (largest.0 as f64).max(largest.1 as f64 * ratio);
    let height = width / ratio;
    let scale = 1.0f64
        .min(max_edge as f64 / (columns as f64 * width))
        .min(max_edge as f64 / (rows as f64 * height));
    // The tiny offset keeps an exact size exact: 1280 / (1280/720) is 719.999….
    (even(width * scale + 0.01), even(height * scale + 0.01))
}

pub fn plan(req: &AssemblyRequest) -> Result<Plan, String> {
    plan_with(req, &mut |p| {
        inspect(p).map_err(|e| {
            fail(if e == "TVE_FINISH_TOOL" {
                "TOOL"
            } else {
                "CLIP"
            })
        })
    })
}

pub fn plan_with(
    req: &AssemblyRequest,
    inspect: &mut dyn FnMut(&Path) -> Result<ClipInfo, String>,
) -> Result<Plan, String> {
    let count = req.clips.len();
    if !(2..=MAX_CLIPS).contains(&count)
        || !EDGES.contains(&req.max_edge)
        || req
            .labels
            .as_ref()
            .is_some_and(|l| !(2.0..=20.0).contains(&l.size))
        || (req.layout == Layout::Grid && !(1..=MAX_CLIPS as u32).contains(&req.columns))
    {
        return Err(fail("PLAN"));
    }
    let clips = req
        .clips
        .iter()
        .map(|c| Ok((c.clone(), inspect(Path::new(&c.path))?)))
        .collect::<Result<Vec<_>, String>>()?;
    let columns = match req.layout {
        Layout::Row => count as u32,
        Layout::Column => 1,
        Layout::Grid => req.columns.min(count as u32),
    };
    let rows = (count as u32).div_ceil(columns);
    let sizes: Vec<(u32, u32)> = clips.iter().map(|(_, i)| (i.width, i.height)).collect();
    let tile = tile_size(&sizes, req.shape, columns, rows, req.max_edge);
    let rate = |i: &ClipInfo| i.fps_numerator as f64 / i.fps_denominator as f64;
    let fastest =
        clips.iter().map(|(_, i)| i).fold(
            &clips[0].1,
            |best, i| if rate(i) > rate(best) { i } else { best },
        );
    let lengths = clips.iter().map(|(_, i)| i.seconds);
    let seconds = match req.length {
        Length::Longest => lengths.fold(0.0, f64::max),
        Length::Shortest => lengths.fold(f64::INFINITY, f64::min),
    };
    // A clip without sound is left out of the mix instead of failing the whole run.
    let sounds: Vec<usize> = match req.sound {
        Sound::None => vec![],
        Sound::Clip { index } => {
            let (_, info) = clips.get(index).ok_or_else(|| fail("PLAN"))?;
            if !info.has_audio {
                return Err(fail("SILENT"));
            }
            vec![index]
        }
        Sound::Mix => (0..count).filter(|i| clips[*i].1.has_audio).collect(),
    };
    let fps = (fastest.fps_numerator, fastest.fps_denominator);
    let verdict = Verdict {
        width: columns * tile.0,
        height: rows * tile.1,
        columns,
        rows,
        fps: rate(fastest),
        seconds: (seconds * 1000.0).round() / 1000.0,
        sounds: sounds.len(),
    };
    Ok(Plan {
        clips,
        request: req.clone(),
        tile,
        fps,
        sounds,
        verdict,
    })
}

/// The matrix a clip is read with: its tag, else what players assume for its size.
fn matrix(i: &ClipInfo) -> &'static str {
    match i.color_space.as_deref() {
        Some("bt709") => "bt709",
        Some("smpte170m" | "bt470bg") => "bt601",
        Some("bt2020nc") => "bt2020",
        _ if i.width >= 1280 || i.height > 576 => "bt709",
        _ => "bt601",
    }
}

fn label_filter(l: &Labels, index: usize, tile_height: u32) -> String {
    let size = ((tile_height as f64 * l.size / 100.0).round() as u32).max(10);
    let edge = (size as f64 * 0.8).round() as u32;
    let (left, middle, right) = (
        format!("{edge}"),
        "(w-text_w)/2".to_owned(),
        format!("w-text_w-{edge}"),
    );
    let (top, bottom) = (format!("{edge}"), format!("h-text_h-{edge}"));
    let (x, y) = match l.position {
        LabelPosition::TopLeft => (left, top),
        LabelPosition::Top => (middle, top),
        LabelPosition::TopRight => (right, top),
        LabelPosition::BottomLeft => (left, bottom),
        LabelPosition::Bottom => (middle, bottom),
        LabelPosition::BottomRight => (right, bottom),
    };
    // expansion=none: a label such as "CFG 50%" is text, not a drawtext expression.
    format!(
        ",drawtext=fontfile=font.ttf:textfile=l{index}.txt:expansion=none:fontsize={size}:fontcolor=white:box=1:boxcolor=0x000000@0.6:boxborderw={}:x={x}:y={y}",
        size / 3
    )
}

/// The picture graph, ending in `[v]`. `still` leaves out the holding of short clips: every input is then read at one moment.
pub fn picture_graph(p: &Plan, labels: bool, still: bool) -> String {
    let (w, h) = p.tile;
    let mut g = Vec::new();
    for (i, (clip, info)) in p.clips.iter().enumerate() {
        let colour = format!(
            "in_color_matrix={}:out_color_matrix=bt709:out_range=tv",
            matrix(info)
        );
        let fitted = match p.request.fit {
            Fit::Contain => format!("scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2:{colour},pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color={BACKGROUND}"),
            Fit::Cover => format!("scale={w}:{h}:force_original_aspect_ratio=increase:force_divisible_by=2:{colour},crop={w}:{h}"),
            Fit::Stretch => format!("scale={w}:{h}:{colour}"),
        };
        let hold = p.verdict.seconds - info.seconds;
        let hold = if !still && hold > 0.0 {
            // One second more than needed; `-t` ends the file exactly.
            format!(",tpad=stop_mode=clone:stop_duration={:.3}", hold + 1.0)
        } else {
            String::new()
        };
        let text = match &p.request.labels {
            Some(l) if labels && !clip.label.trim().is_empty() => label_filter(l, i, h),
            _ => String::new(),
        };
        g.push(format!(
            "[{i}:v:0]{fitted},setsar=1,fps={}/{},format=yuv420p{hold}{text}[c{i}]",
            p.fps.0, p.fps.1
        ));
    }
    let count = p.clips.len() as u32;
    let columns = p.verdict.columns;
    let places: Vec<String> = (0..count)
        .map(|i| {
            let row = i / columns;
            // An incomplete last row is centred.
            let shown = (count - row * columns).min(columns);
            let x = (columns - shown) * w / 2 + (i % columns) * w;
            format!("{}_{}", x & !1, row * h)
        })
        .collect();
    let inputs: String = (0..count).map(|i| format!("[c{i}]")).collect();
    g.push(format!(
        "{inputs}xstack=inputs={count}:layout={}:fill={BACKGROUND}[s];[s]setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709[v]",
        places.join("|")
    ));
    g.join(";")
}

/// The sound graph, ending in `[a]`; `None` for a silent file. Every heard clip is padded to the full length, so the mix keeps
/// one level instead of getting louder when a clip ends.
pub fn sound_graph(p: &Plan) -> Option<String> {
    if p.sounds.is_empty() {
        return None;
    }
    let mut g: Vec<String> = p
        .sounds
        .iter()
        .map(|i| {
            format!("[{i}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,apad=whole_dur={:.3}[a{i}]", p.verdict.seconds)
        })
        .collect();
    let inputs: String = p.sounds.iter().map(|i| format!("[a{i}]")).collect();
    g.push(if p.sounds.len() == 1 {
        format!("{inputs}anull[a]")
    } else {
        format!(
            "{inputs}amix=inputs={}:duration=longest:dropout_transition=0[a]",
            p.sounds.len()
        )
    });
    Some(g.join(";"))
}

pub fn encode_args(
    p: &Plan,
    encoder: &str,
    labels: bool,
    progress: &Path,
    output: &Path,
) -> Vec<std::ffi::OsString> {
    let mut a = os(&HEAD);
    a.push("-progress".into());
    a.push(progress.into());
    for (clip, _) in &p.clips {
        a.push("-i".into());
        a.push(PathBuf::from(&clip.path).into());
    }
    let sound = sound_graph(p);
    let picture = picture_graph(p, labels, false);
    a.push("-filter_complex".into());
    a.push(
        match &sound {
            Some(s) => format!("{picture};{s}"),
            None => picture,
        }
        .into(),
    );
    a.extend(os(&["-map", "[v]"]));
    a.extend(match sound {
        Some(_) => os(&["-map", "[a]", "-c:a", "aac", "-b:a", "192k"]),
        None => os(&["-an"]),
    });
    let crf = match p.request.quality {
        Quality::High => "18",
        Quality::Balanced => "24",
        Quality::Small => "32",
    };
    a.extend(os(&encoder_args(encoder, crf)));
    a.extend(os(&[
        "-pix_fmt",
        "yuv420p",
        "-t",
        &format!("{:.3}", p.verdict.seconds),
    ]));
    a.extend(os(&CLEAN));
    a.extend(os(&["-movflags", "+faststart", "-f", "mp4", "-n"]));
    a.push(output.into());
    a
}

fn ask(args: &[&str]) -> Result<String, String> {
    let mut c = encoder_command();
    c.args(args);
    run_tool(c, Duration::from_secs(20), &AtomicBool::new(false), None)
        .map(|out| String::from_utf8_lossy(&out).into_owned())
        .map_err(|e| {
            fail(if e.starts_with("VIDEO_TOOL_MISSING") {
                "TOOL"
            } else {
                "FFMPEG"
            })
        })
}

/// The font and one text file per label in `dir`, FFmpeg's working directory. Labels asked for but not possible are an error,
/// not a file without them.
fn prepare_labels(p: &Plan, dir: &Path) -> Result<bool, String> {
    if p.request.labels.is_none() || p.clips.iter().all(|(c, _)| c.label.trim().is_empty()) {
        return Ok(false);
    }
    let texts: Vec<String> = p
        .clips
        .iter()
        .map(|(c, _)| {
            c.label
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect()
        })
        .collect();
    let font = label_font(&texts.concat()).ok_or_else(|| fail("FONT"))?;
    if !ask(&["-hide_banner", "-filters"])?
        .lines()
        .any(|l| l.split_whitespace().nth(1) == Some("drawtext"))
    {
        return Err(fail("FONT"));
    }
    std::fs::copy(font, dir.join("font.ttf")).map_err(|_| fail("WRITE"))?;
    for (i, text) in texts.iter().enumerate() {
        std::fs::write(dir.join(format!("l{i}.txt")), text).map_err(|_| fail("WRITE"))?;
    }
    Ok(true)
}

/// Encodes to `target` or the next free name. Blocking.
pub fn run(
    p: &Plan,
    target: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<Made, String> {
    let available: Vec<&str> = encoders(&ask(&["-hide_banner", "-encoders"])?)
        .into_iter()
        .filter(|e| p.request.encoder == Encoder::Auto || *e != "av1_nvenc")
        .collect();
    let dir = tempfile::tempdir().map_err(|_| fail("WRITE"))?;
    let labels = prepare_labels(p, dir.path())?;
    let mut last = fail("ENCODER");
    for encoder in available {
        match export(
            "VIDEO_ASSEMBLY",
            target,
            p.verdict.seconds,
            cancel,
            progress,
            |progress_file, partial| {
                let mut c = encoder_command();
                c.current_dir(dir.path()).args(encode_args(
                    p,
                    encoder,
                    labels,
                    progress_file,
                    partial,
                ));
                c
            },
            // A clip that ends early stands still here, so the length cannot show what was lost: any reported problem fails.
            |_| false,
        ) {
            Ok(path) => {
                return Ok(Made {
                    path,
                    encoder: Some(encoder.into()),
                })
            }
            // NVENC may be listed but unusable (no NVIDIA card or driver, or a size it refuses): the next encoder takes over.
            Err(e) if e == "VIDEO_ASSEMBLY_FFMPEG" => last = e,
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// One still of the finished picture at `at` seconds, labels included, at most 1280 px on its longer side.
pub fn preview(p: &Plan, at: f64, output: &Path) -> Result<(), String> {
    let dir = tempfile::tempdir().map_err(|_| fail("WRITE"))?;
    let labels = prepare_labels(p, dir.path())?;
    let mut a = os(&HEAD);
    for (clip, info) in &p.clips {
        // A clip that has ended shows its last frame, as in the file.
        let last = info.seconds - 1.5 * info.fps_denominator as f64 / info.fps_numerator as f64;
        a.extend(os(&["-ss", &format!("{:.3}", at.min(last).max(0.0)), "-i"]));
        a.push(PathBuf::from(&clip.path).into());
    }
    let graph = format!(
        "{};[v]scale='min(1280,iw)':'min(1280,ih)':force_original_aspect_ratio=decrease[out]",
        picture_graph(p, labels, true)
    );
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
    let mut c = encoder_command();
    c.current_dir(dir.path()).args(a);
    run_tool(c, Duration::from_secs(60), &AtomicBool::new(false), None)
        .map(|_| ())
        .map_err(|e| {
            fail(if e.starts_with("VIDEO_TOOL_MISSING") {
                "TOOL"
            } else {
                "FFMPEG"
            })
        })
}

// ── commands ─────────────────────────────────────────────────────────────────

static JOB: JobSlot = JobSlot::new("video.assembly", "VIDEO_ASSEMBLY");

fn title_ok(title: &str) -> Result<(), String> {
    if title.is_empty() || title.len() > 200 || title.chars().any(char::is_control) {
        return Err(fail("PLAN"));
    }
    Ok(())
}

fn logged<T>(operation: &str, result: Result<T, String>) -> Result<T, String> {
    if let Err(code) = &result {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("WARN: video.assembly operation={operation} outcome=failed code={code}"),
        );
    }
    result
}

/// Videos chosen in the native open dialog, for the comparison and the assembly; empty when cancelled.
#[tauri::command]
pub async fn native_videos_pick(title: String) -> Result<Vec<String>, String> {
    title_ok(&title)?;
    let files = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("Video", &VIDEO_EXT)
        .pick_files()
        .await
        .unwrap_or_default();
    Ok(files
        .iter()
        .take(MAX_CLIPS)
        .map(|f| f.path().to_string_lossy().into_owned())
        .collect())
}

/// Size, rate and length of the result, without making anything.
#[tauri::command(async)]
pub fn native_video_assembly_plan(request: AssemblyRequest) -> Result<Verdict, String> {
    plan(&request).map(|p| p.verdict)
}

/// Preview still into the app cache (`video-assembly/preview-<uuid>.png`, the last eight kept).
#[tauri::command]
pub async fn native_video_assembly_preview(
    app: tauri::AppHandle,
    request: AssemblyRequest,
    at: f64,
) -> Result<String, String> {
    use tauri::Manager;
    let cache = app.path().app_cache_dir().map_err(|_| fail("WRITE"))?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let p = plan(&request)?;
        let out = preview_file(&cache, "video-assembly").map_err(|_| fail("WRITE"))?;
        preview(&p, if at.is_finite() { at } else { 0.0 }, &out)?;
        Ok(out.to_string_lossy().into_owned())
    })
    .await
    .map_err(|_| fail("FFMPEG"))?;
    logged("preview", result)
}

/// Asks for the target in the native Save dialog, then starts the background job; `None` when the dialog was cancelled.
#[tauri::command]
pub async fn native_video_assembly_start(
    request: AssemblyRequest,
    title: String,
) -> Result<Option<JobStatus>, String> {
    title_ok(&title)?;
    JOB.free()?;
    let checked = tauri::async_runtime::spawn_blocking(move || plan(&request))
        .await
        .map_err(|_| fail("PLAN"))?;
    let p = logged("plan", checked)?;
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("MP4", &["mp4"])
        .set_file_name("assembly.mp4")
        .save_file()
        .await
    else {
        return Ok(None);
    };
    start_job(p, file.path().with_extension("mp4")).map(Some)
}

fn start_job(p: Plan, target: PathBuf) -> Result<JobStatus, String> {
    let sources = p.clips.iter().map(|(c, _)| c.path.clone()).collect();
    let about = format!(
        "clips={} size={}x{} sounds={}",
        p.clips.len(),
        p.verdict.width,
        p.verdict.height,
        p.verdict.sounds
    );
    JOB.start(
        "encode",
        p.verdict.seconds,
        &about,
        sources,
        "assembly",
        move |cancel, progress| run(&p, &target, cancel, progress),
    )
}

#[tauri::command]
pub fn native_video_assembly_status() -> Option<JobStatus> {
    JOB.status()
}

#[tauri::command]
pub fn native_video_assembly_cancel(id: String) -> bool {
    JOB.cancel(&id)
}

#[cfg(test)]
#[path = "video_assembly_tests.rs"]
mod tests;
