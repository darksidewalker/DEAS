//! Grid wizard comparison video (PLAN UX-22 Grid Generator, release 2): stitches up to 16 rendered cells of an exported grid
//! folder into one labelled mosaic with FFmpeg `xstack`, cut to the shortest clip (owner decision). Every cell is scaled into the
//! same box (letterboxed, never cropped), brought to the first clip's frame rate and labelled in its top-left corner. Sound is
//! none or one chosen cell. Encoding is AV1 8-bit at CRF/CQ 24: NVENC when FFmpeg offers it and it works, else SVT-AV1, else
//! libaom. The result is written into the grid folder under the requested fresh name through a partial file and a hard link,
//! never overwriting; sources are only read.
use crate::video_post::{complete, inspect_source, run_encode, run_tool, stream_facts};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
    time::Duration,
};

pub const MAX_CELLS: usize = 16;
const MAX_EDGE: u32 = 3840;
const CLIP_EXT: [&str; 4] = ["mp4", "mov", "mkv", "webm"];
const BACKGROUND: &str = "0x101116";
const QUALITY: &str = "24";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VideoCell {
    /// `cells/<file>` inside the grid folder.
    pub file: String,
    pub label: String,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridVideoRequest {
    /// The exported grid folder (a direct child of `<Output>/grids`).
    pub folder: String,
    /// `grid-video-<n>[-<part>].mp4`.
    pub output: String,
    pub columns: u32,
    pub rows: u32,
    /// Row-major, `columns * rows` entries; `None` is an empty (not rendered) place shown with its label.
    pub cells: Vec<Option<VideoCell>>,
    /// Labels of the empty places, same order as `cells` (ignored where a cell is present).
    #[serde(default)]
    pub empty_labels: Vec<String>,
    /// Index into `cells` whose sound the video keeps; `None` = silent.
    pub audio: Option<usize>,
}
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GridVideoResult {
    pub path: String,
    pub encoder: String,
    pub labels: bool,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, PartialEq)]
pub struct Input {
    pub path: PathBuf,
    pub has_audio: bool,
}
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub columns: u32,
    pub rows: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub fps: (u32, u32),
    /// Per place: the input index of its clip, or `None` for an empty place.
    pub places: Vec<Option<usize>>,
    pub labels: Vec<String>,
    pub inputs: Vec<Input>,
    pub audio: Option<usize>,
}

fn output_ok(name: &str) -> bool {
    name.strip_prefix("grid-video-")
        .and_then(|s| s.strip_suffix(".mp4"))
        .is_some_and(|s| {
            (1..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
fn even(n: f64) -> u32 {
    ((n / 2.0).floor() as u32).max(1) * 2
}
/// Cell box from the first clip: as large as the source, but the whole mosaic at most 3840 px on either edge.
pub fn cell_size(columns: u32, rows: u32, width: u32, height: u32) -> (u32, u32) {
    let scale = (1.0f64)
        .min(MAX_EDGE as f64 / (columns * width) as f64)
        .min(MAX_EDGE as f64 / (rows * height) as f64);
    (even(width as f64 * scale), even(height as f64 * scale))
}

/// Checks the request against the folder and probes the clips; nothing is written.
pub fn plan(req: &GridVideoRequest, folder: &Path) -> Result<Plan, String> {
    let places = (req.columns as usize).saturating_mul(req.rows as usize);
    if req.columns == 0 || req.rows == 0 || places > MAX_CELLS || req.cells.len() != places {
        return Err("GRID_VIDEO_LAYOUT".into());
    }
    if !output_ok(&req.output) || folder.join(&req.output).exists() {
        return Err("GRID_VIDEO_OUTPUT".into());
    }
    let mut inputs = Vec::new();
    let mut map = Vec::with_capacity(places);
    let mut labels = Vec::with_capacity(places);
    let mut first = None;
    for (i, cell) in req.cells.iter().enumerate() {
        let Some(cell) = cell else {
            map.push(None);
            labels.push(req.empty_labels.get(i).cloned().unwrap_or_default());
            continue;
        };
        let name = cell
            .file
            .strip_prefix("cells/")
            .filter(|f| !f.is_empty() && !f.contains(['/', '\\']) && !f.starts_with('.'));
        let Some(name) = name else {
            return Err("GRID_VIDEO_CELL".into());
        };
        let path = folder.join("cells").join(name);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !CLIP_EXT.contains(&ext.as_str()) || !path.is_file() {
            return Err("GRID_VIDEO_CELL".into());
        }
        let info = inspect_source(&path).map_err(|e| tool_code(&e, "GRID_VIDEO_CELL"))?;
        if info.width == 0 || info.height == 0 {
            return Err("GRID_VIDEO_CELL".into());
        }
        if first.is_none() {
            first = Some((
                info.width,
                info.height,
                info.fps_numerator.max(1),
                info.fps_denominator.max(1),
            ));
        }
        map.push(Some(inputs.len()));
        labels.push(
            cell.label
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect(),
        );
        inputs.push(Input {
            path,
            has_audio: info.audio_streams > 0,
        });
    }
    let Some((w, h, num, den)) = first else {
        return Err("GRID_VIDEO_EMPTY".into());
    };
    let audio = match req.audio {
        Some(i) => match map.get(i) {
            Some(Some(input)) if inputs[*input].has_audio => Some(*input),
            Some(_) => None,
            None => return Err("GRID_VIDEO_LAYOUT".into()),
        },
        None => None,
    };
    let (cell_width, cell_height) = cell_size(req.columns, req.rows, w, h);
    Ok(Plan {
        columns: req.columns,
        rows: req.rows,
        cell_width,
        cell_height,
        fps: (num, den),
        places: map,
        labels,
        inputs,
        audio,
    })
}

/// The filtergraph; label `i` is drawn from `l<i>.txt` with `font.ttf`, both in FFmpeg's working directory.
pub fn graph(p: &Plan, labels: bool) -> String {
    let (w, h) = (p.cell_width, p.cell_height);
    let size = (h / 18).max(14);
    let text = |i: usize| {
        if labels {
            format!(",drawtext=fontfile=font.ttf:textfile=l{i}.txt:expansion=none:fontsize={size}:fontcolor=white:box=1:boxcolor=0x000000@0.6:boxborderw=6:x=10:y=10")
        } else {
            String::new()
        }
    };
    let mut g = Vec::new();
    for (i, place) in p.places.iter().enumerate() {
        let fps = format!("fps={}/{}", p.fps.0, p.fps.1);
        match place {
            Some(input) => g.push(format!(
                "[{input}:v]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color={BACKGROUND},setsar=1,{fps},format=yuv420p{}[c{i}]",
                text(i)
            )),
            None => g.push(format!("color=c={BACKGROUND}:s={w}x{h}:r={}/{},format=yuv420p{}[c{i}]", p.fps.0, p.fps.1, text(i))),
        }
    }
    if p.places.len() == 1 {
        g.push("[c0]null[v]".into());
    } else {
        let layout: Vec<String> = (0..p.places.len() as u32)
            .map(|i| format!("{}_{}", (i % p.columns) * w, (i / p.columns) * h))
            .collect();
        let inputs: String = (0..p.places.len()).map(|i| format!("[c{i}]")).collect();
        g.push(format!(
            "{inputs}xstack=inputs={}:layout={}:fill={BACKGROUND}:shortest=1[v]",
            p.places.len(),
            layout.join("|")
        ));
    }
    g.join(";\n")
}

/// AV1 8-bit at constant quality `crf` (CQ for NVENC).
pub fn encoder_args<'a>(encoder: &str, crf: &'a str) -> Vec<&'a str> {
    match encoder {
        "av1_nvenc" => vec![
            "-c:v",
            "av1_nvenc",
            "-preset",
            "p5",
            "-tune",
            "hq",
            "-rc",
            "vbr",
            "-cq",
            crf,
            "-b:v",
            "0",
        ],
        "libsvtav1" => vec!["-c:v", "libsvtav1", "-crf", crf, "-preset", "8"],
        _ => vec![
            "-c:v",
            "libaom-av1",
            "-crf",
            crf,
            "-b:v",
            "0",
            "-cpu-used",
            "6",
            "-row-mt",
            "1",
        ],
    }
}
/// The graph goes inline (`-filter_complex`): FFmpeg 8 dropped `-filter_complex_script`, and 16 cells stay far below command-line limits.
pub fn args(p: &Plan, encoder: &str, graph: &str, output: &Path) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = ["-hide_banner", "-nostdin", "-v", "error"]
        .iter()
        .map(Into::into)
        .collect();
    for input in &p.inputs {
        a.push("-i".into());
        a.push(input.path.clone().into());
    }
    a.push("-filter_complex".into());
    a.push(graph.into());
    a.extend(["-map", "[v]"].iter().map(Into::into));
    if let Some(i) = p.audio {
        a.extend([
            "-map".into(),
            format!("{i}:a:0").into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
            "-shortest".into(),
        ]);
    } else {
        a.push("-an".into());
    }
    a.extend(encoder_args(encoder, QUALITY).into_iter().map(Into::into));
    a.extend(
        ["-pix_fmt", "yuv420p", "-movflags", "+faststart", "-n"]
            .iter()
            .map(Into::into),
    );
    a.push(output.into());
    a
}

/// AV1 encoders this FFmpeg build lists, in preference order.
pub fn encoders(listing: &str) -> Vec<&'static str> {
    ["av1_nvenc", "libsvtav1", "libaom-av1"]
        .into_iter()
        .filter(|e| {
            listing
                .lines()
                .any(|l| l.split_whitespace().nth(1) == Some(*e))
        })
        .collect()
}

/// A font for the labels `text`: one with Chinese, Japanese and Korean characters when the text has any (the usual Latin fonts
/// draw empty boxes for them), else the usual one.
pub fn label_font(text: &str) -> Option<PathBuf> {
    let east_asian = text
        .chars()
        .any(|c| matches!(c as u32, 0x1100..=0x11ff | 0x2e80..=0xd7ff | 0xf900..=0xfaff | 0xff00..=0xffef));
    let wide: &[&str] = if cfg!(windows) {
        &[
            "C:\\Windows\\Fonts\\msyh.ttc",
            "C:\\Windows\\Fonts\\YuGothM.ttc",
            "C:\\Windows\\Fonts\\malgun.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
        ]
    };
    east_asian
        .then(|| wide.iter().map(PathBuf::from).find(|p| p.is_file()))
        .flatten()
        .or_else(font)
}

/// A TrueType font for the labels; without one the video is made without labels.
fn font() -> Option<PathBuf> {
    let candidates: &[&str] = if cfg!(windows) {
        &[
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/Library/Fonts/Arial.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ]
    };
    candidates.iter().map(PathBuf::from).find(|p| p.is_file())
}

/// A missing FFmpeg/ffprobe keeps its own code; any other failure is `other`.
fn tool_code(error: &str, other: &str) -> String {
    if error.starts_with("VIDEO_TOOL_MISSING") {
        "GRID_VIDEO_TOOL".into()
    } else {
        other.into()
    }
}

/// What the Logs add to a failure code the user can act on.
fn advice(code: &str) -> &'static str {
    match code {
        "GRID_VIDEO_TOOL" => {
            ": FFmpeg (with ffprobe) is not installed; make it available on PATH and restart DEAS"
        }
        "GRID_VIDEO_ENCODER" => {
            ": this FFmpeg has no AV1 encoder (av1_nvenc, libsvtav1 or libaom-av1)"
        }
        _ => "",
    }
}

/// FFmpeg for an AV1 export. SVT-AV1 prints a banner on stderr, which the owned-process runner reads as a failure, so its log
/// is limited to errors.
pub(crate) fn encoder_command() -> Command {
    let mut c = Command::new(crate::managed_tools::program("ffmpeg"));
    c.env("SVT_LOG", "1");
    c
}
fn tool(args: &[&str]) -> Command {
    let mut c = encoder_command();
    c.args(args);
    c
}

/// Whether a video made in spite of reported problems lasts as long as its shortest clip (or the chosen sound, if that is shorter).
fn whole(p: &Plan, made: &Path) -> bool {
    let mut seconds = f64::INFINITY;
    for input in &p.inputs {
        match stream_facts(&input.path, "v:0") {
            Some(clip) => seconds = seconds.min(clip.seconds),
            None => return false,
        }
    }
    if let Some(sound) = p.audio.and_then(|i| stream_facts(&p.inputs[i].path, "a:0")) {
        seconds = seconds.min(sound.seconds);
    }
    complete(made, seconds, seconds * p.fps.0 as f64 / p.fps.1 as f64)
}

pub fn stitch(
    req: &GridVideoRequest,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<GridVideoResult, String> {
    let p = plan(req, folder)?;
    let listing = run_tool(
        tool(&["-hide_banner", "-encoders"]),
        Duration::from_secs(20),
        cancel,
        None,
    )
    .map_err(|e| tool_code(&e, "GRID_VIDEO_FFMPEG"))?;
    let available = encoders(&String::from_utf8_lossy(&listing));
    if available.is_empty() {
        return Err("GRID_VIDEO_ENCODER".into());
    }
    let work = std::env::temp_dir().join(format!(
        "deas-grid-video-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    std::fs::create_dir_all(&work).map_err(|_| "GRID_VIDEO_WRITE".to_string())?;
    let result = (|| {
        let labels = match label_font(&p.labels.concat()) {
            Some(f) => std::fs::copy(&f, work.join("font.ttf")).is_ok(),
            None => false,
        };
        if labels {
            for (i, l) in p.labels.iter().enumerate() {
                std::fs::write(work.join(format!("l{i}.txt")), l)
                    .map_err(|_| "GRID_VIDEO_WRITE".to_string())?;
            }
        }
        let filter = graph(&p, labels);
        let partial = crate::publish::partial(folder, "grid-video", "mp4");
        let mut last = "GRID_VIDEO_FFMPEG".to_string();
        for encoder in available {
            let _ = std::fs::remove_file(&partial);
            let mut command = encoder_command();
            command
                .current_dir(&work)
                .args(args(&p, encoder, &filter, &partial));
            match run_encode(command, Duration::from_secs(3600), cancel) {
                // Another encoder would meet the same damaged clip.
                Ok(messages) if messages && !whole(&p, &partial) => break,
                Ok(_) => {
                    let target = crate::publish::publish(
                        &partial,
                        std::iter::once(folder.join(&req.output)),
                    )
                    .ok_or_else(|| "GRID_VIDEO_OUTPUT".to_string())?;
                    return Ok(GridVideoResult {
                        path: target.to_string_lossy().into_owned(),
                        encoder: encoder.into(),
                        labels,
                        width: p.columns * p.cell_width,
                        height: p.rows * p.cell_height,
                    });
                }
                Err(e) if e.starts_with("AUDIO_CANCELLED") => {
                    let _ = std::fs::remove_file(&partial);
                    return Err("GRID_VIDEO_CANCELLED".to_string());
                }
                // NVENC may be listed but unusable (no NVIDIA card or driver): the next encoder takes over.
                Err(_) => last = "GRID_VIDEO_FFMPEG".into(),
            }
        }
        let _ = std::fs::remove_file(&partial);
        Err(last)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[tauri::command]
pub async fn native_grid_video(
    request: GridVideoRequest,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<GridVideoResult, String> {
    let (output, _) = crate::grid_export::allowed_roots(&engine)?;
    let folder = crate::grid_export::grid_folder(&output, &request.folder)?;
    let out = tauri::async_runtime::spawn_blocking(move || {
        stitch(&request, &folder, &AtomicBool::new(false))
    })
    .await
    .map_err(|_| "GRID_VIDEO_FFMPEG".to_string())?;
    crate::logs::push(
        crate::logs::Source::Deas,
        &match &out {
            Ok(r) => format!(
                "INFO: Grid wizard operation=video completed encoder={} size={}x{} labels={}",
                r.encoder, r.width, r.height, r.labels
            ),
            Err(code) => format!(
                "WARN: Grid wizard operation=video failed code={code}{}",
                advice(code)
            ),
        },
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan2x2(audio: Option<usize>) -> Plan {
        Plan {
            columns: 2,
            rows: 2,
            cell_width: 640,
            cell_height: 360,
            fps: (24, 1),
            places: vec![Some(0), Some(1), Some(2), None],
            labels: vec!["a".into(), "b".into(), "c".into(), "d (failed)".into()],
            inputs: (0..3)
                .map(|i| Input {
                    path: PathBuf::from(format!("/g/cells/c{i}.mp4")),
                    has_audio: i == 1,
                })
                .collect(),
            audio,
        }
    }

    #[test]
    fn mosaic_graph_letterboxes_every_cell_into_one_box_and_cuts_to_the_shortest() {
        let g = graph(&plan2x2(None), true);
        assert!(g.contains("[0:v]scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2:color=0x101116,setsar=1,fps=24/1,format=yuv420p,drawtext=fontfile=font.ttf:textfile=l0.txt"));
        assert!(g.contains("color=c=0x101116:s=640x360:r=24/1,format=yuv420p,drawtext=fontfile=font.ttf:textfile=l3.txt"));
        assert!(g.ends_with("[c0][c1][c2][c3]xstack=inputs=4:layout=0_0|640_0|0_360|640_360:fill=0x101116:shortest=1[v]"));
        assert!(!graph(&plan2x2(None), false).contains("drawtext"));
    }

    #[test]
    fn encoder_args_are_av1_8bit_crf_24_with_sound_from_one_chosen_cell_or_none() {
        let p = plan2x2(Some(1));
        let a: Vec<String> = args(&p, "av1_nvenc", "GRAPH", Path::new("/g/out.mp4"))
            .iter()
            .map(|s| s.to_string_lossy().into())
            .collect();
        let joined = a.join(" ");
        assert!(joined
            .contains("-filter_complex GRAPH -map [v] -map 1:a:0 -c:a aac -b:a 192k -shortest"));
        assert!(joined
            .contains("-c:v av1_nvenc -preset p5 -tune hq -rc vbr -cq 24 -b:v 0 -pix_fmt yuv420p"));
        assert!(joined.ends_with("-n /g/out.mp4"));
        let silent: Vec<String> = args(&plan2x2(None), "libsvtav1", "g", Path::new("o"))
            .iter()
            .map(|s| s.to_string_lossy().into())
            .collect();
        assert!(silent
            .join(" ")
            .contains("-an -c:v libsvtav1 -crf 24 -preset 8 -pix_fmt yuv420p"));
        let listing = " V....D av1_nvenc            NVIDIA NVENC av1 encoder\n V..... libsvtav1            SVT-AV1\n V....D libx264 H.264";
        assert_eq!(encoders(listing), vec!["av1_nvenc", "libsvtav1"]);
    }

    #[test]
    fn cell_box_keeps_the_source_size_until_the_mosaic_would_pass_3840() {
        assert_eq!(cell_size(2, 2, 1280, 720), (1280, 720));
        assert_eq!(cell_size(4, 4, 1280, 720), (960, 540));
        assert_eq!(cell_size(16, 1, 1024, 768), (240, 180));
        assert!(output_ok("grid-video-1.mp4") && output_ok("grid-video-2-3.mp4"));
        assert!(
            !output_ok("grid-video-.mp4")
                && !output_ok("../grid-video-1.mp4")
                && !output_ok("grid-video-1.mkv")
        );
    }

    #[test]
    fn layout_and_cell_paths_are_checked_before_anything_runs() {
        let dir = tempfile::tempdir().unwrap();
        let req = |cells: Vec<Option<VideoCell>>, columns, rows| GridVideoRequest {
            folder: String::new(),
            output: "grid-video-1.mp4".into(),
            columns,
            rows,
            cells,
            empty_labels: vec![],
            audio: None,
        };
        let cell = |file: &str| {
            Some(VideoCell {
                file: file.into(),
                label: "x".into(),
            })
        };
        assert_eq!(
            plan(&req(vec![None; 17], 17, 1), dir.path()).unwrap_err(),
            "GRID_VIDEO_LAYOUT"
        );
        assert_eq!(
            plan(&req(vec![None; 3], 2, 2), dir.path()).unwrap_err(),
            "GRID_VIDEO_LAYOUT"
        );
        assert_eq!(
            plan(&req(vec![None; 4], 2, 2), dir.path()).unwrap_err(),
            "GRID_VIDEO_EMPTY"
        );
        assert_eq!(
            plan(&req(vec![cell("../x.mp4"), None], 2, 1), dir.path()).unwrap_err(),
            "GRID_VIDEO_CELL"
        );
        assert_eq!(
            plan(
                &req(vec![cell("cells/missing.mp4"), None], 2, 1),
                dir.path()
            )
            .unwrap_err(),
            "GRID_VIDEO_CELL"
        );
        std::fs::write(dir.path().join("grid-video-1.mp4"), b"x").unwrap();
        assert_eq!(
            plan(&req(vec![None, None], 2, 1), dir.path()).unwrap_err(),
            "GRID_VIDEO_OUTPUT"
        );
    }

    /// Windows session 2026-12-23: without FFmpeg every cell looked broken (`GRID_VIDEO_CELL`).
    #[test]
    fn a_missing_ffmpeg_is_named_instead_of_blaming_the_cells() {
        assert_eq!(
            tool_code("VIDEO_TOOL_MISSING: Install", "GRID_VIDEO_CELL"),
            "GRID_VIDEO_TOOL"
        );
        assert_eq!(tool_code("other", "GRID_VIDEO_CELL"), "GRID_VIDEO_CELL");
        assert!(advice("GRID_VIDEO_TOOL").contains("FFmpeg"));
        assert_eq!(advice("GRID_VIDEO_CELL"), "");
    }

    /// Real FFmpeg run on two tiny generated clips (skipped when FFmpeg or an AV1 encoder is missing on this host).
    #[test]
    fn stitches_a_labelled_av1_mosaic_with_ffmpeg_when_available() {
        let dir = tempfile::tempdir().unwrap();
        let cells = dir.path().join("cells");
        std::fs::create_dir_all(&cells).unwrap();
        for (i, (size, secs)) in [("320x240", "2"), ("320x180", "1")].iter().enumerate() {
            let made = Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc=size={size}:rate=24:duration={secs}"),
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("sine=duration={secs}"),
                    "-c:v",
                    "libx264",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-shortest",
                    "-y",
                ])
                .arg(cells.join(format!("c{i}.mp4")))
                .status();
            if !made.is_ok_and(|s| s.success()) {
                eprintln!("skipped: ffmpeg not usable");
                return;
            }
        }
        let req = GridVideoRequest {
            folder: String::new(),
            output: "grid-video-1.mp4".into(),
            columns: 2,
            rows: 1,
            cells: vec![
                Some(VideoCell {
                    file: "cells/c0.mp4".into(),
                    label: "steps 8".into(),
                }),
                Some(VideoCell {
                    file: "cells/c1.mp4".into(),
                    label: "steps 12".into(),
                }),
            ],
            empty_labels: vec![],
            audio: Some(1),
        };
        match stitch(&req, dir.path(), &AtomicBool::new(false)) {
            Ok(r) => {
                assert_eq!((r.width, r.height), (640, 240));
                let info = inspect_source(Path::new(&r.path)).unwrap();
                assert_eq!((info.width, info.height, info.audio_streams), (640, 240, 1));
                assert!(
                    info.duration_seconds.unwrap_or(9.0) < 1.6,
                    "cut to the shortest clip"
                );
                assert!(!std::fs::read_dir(dir.path())
                    .unwrap()
                    .flatten()
                    .any(|e| e.file_name().to_string_lossy().contains("partial")));
                assert_eq!(
                    stitch(&req, dir.path(), &AtomicBool::new(false)).unwrap_err(),
                    "GRID_VIDEO_OUTPUT"
                );
            }
            Err(code) if code == "GRID_VIDEO_ENCODER" || code == "GRID_VIDEO_TOOL" => {
                eprintln!("skipped: {code}")
            }
            Err(code) => panic!("{code}"),
        }
    }

    /// On the processor only (SVT-AV1 or libaom), so no graphics card is needed.
    #[test]
    fn a_comparison_video_that_a_damaged_clip_cut_short_is_not_whole() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.mp4");
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=size=320x176:rate=24:duration=4")
            .args(["-f", "lavfi", "-i", "sine=duration=3"])
            .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"])
            .arg(&good)
            .status();
        let listing = Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output();
        let (Ok(made), Ok(listing)) = (made, listing) else {
            return;
        };
        assert!(made.success());
        let found = encoders(&String::from_utf8_lossy(&listing.stdout));
        let Some(encoder) = found.into_iter().find(|e| *e != "av1_nvenc") else {
            return;
        };
        let bad = dir.path().join("bad.mp4");
        for (from, length, audio, fine) in [
            (0.5, 0, None, true),
            (0.5, 0, Some(1), true),
            (0.5, 1500, None, true),
            (0.45, usize::MAX, None, false),
        ] {
            crate::video_post::test_damage(&good, &bad, from, length);
            let p = Plan {
                columns: 2,
                rows: 1,
                cell_width: 320,
                cell_height: 176,
                fps: (24, 1),
                places: vec![Some(0), Some(1)],
                labels: vec![String::new(), String::new()],
                inputs: [&bad, &good]
                    .iter()
                    .map(|path| Input {
                        path: path.to_path_buf(),
                        has_audio: true,
                    })
                    .collect(),
                audio,
            };
            let out = dir.path().join("out.mp4");
            let _ = std::fs::remove_file(&out);
            let mut command = Command::new("ffmpeg");
            command.args(args(&p, encoder, &graph(&p, false), &out));
            run_encode(command, Duration::from_secs(120), &AtomicBool::new(false)).unwrap();
            assert_eq!(whole(&p, &out), fine, "{from} {length} {audio:?}");
        }
    }
}
