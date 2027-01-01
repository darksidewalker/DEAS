//! Mimic wizard (PLAN V-21): a part of a video becomes a clip of grey figures, and that clip a Mimic, a RefMod with the
//! concept *motion*. Both are isolated prompts of the RefMod queue (`enqueue`), so their status, files and Cancel are those
//! of Create RefMod. The figures and the file are made by nodes of ComfyUI and of the DaSiWa pack; nothing is trained.
use super::*;
use crate::video_post::{run_encode, run_probe};
use std::{path::PathBuf, process::Command, sync::atomic::AtomicBool, time::Duration};

const FPS: u64 = 24;
/// H3 references: at most 15 s on the 17k + 5 frame grid.
const MAX_FRAMES: u64 = 362;
/// The stored clip; the pack makes the smaller *Light* encoding from it.
const CLIP_EDGE: u64 = 640;
const PEOPLE: std::ops::RangeInclusive<u64> = 1..=8;
const SIZES: [&str; 2] = ["Full", "Light"];
/// (node, the input that lists its models, the file it needs).
const BODY: (&str, &str, &str) = (
    "SAM3DBody_Loader",
    "model_file",
    "sam_3d_body_dinov3_bf16.safetensors",
);
const SURFACE: (&str, &str, &str) = (
    "LoadMoGeModel",
    "model_name",
    "moge_2_vitl_normal_fp16.safetensors",
);
const PEOPLE_MODEL: (&str, &str, &str) = (
    "CheckpointLoaderSimple",
    "ckpt_name",
    "sam3.1_multiplex_fp16.safetensors",
);
const CUTOUT: (&str, &str, &str) = (
    "LoadBackgroundRemovalModel",
    "bg_removal_name",
    "birefnet.safetensors",
);
/// How the figures are made: shaded people, 3D bodies, or everything that is not background.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Style {
    Clay,
    Body,
    All,
}
impl Style {
    fn read(v: &Value) -> Option<Self> {
        Some(match v.as_str()? {
            "clay" => Self::Clay,
            "body" => Self::Body,
            "all" => Self::All,
            _ => return None,
        })
    }
    /// What a mark can be: something to follow, or a correction of what counts as background.
    fn kinds(self) -> [&'static str; 2] {
        if self == Self::All {
            ["remove", "keep"]
        } else {
            ["person", "object"]
        }
    }
}
/// Marks on the first frame; more greys could not be told apart by name.
const MARKS: usize = 4;
/// Dots of one mark.
const DOTS: usize = 16;
const NODES: [&str; 7] = [
    "SAM3_VideoTrack",
    "SAM3DBody_Render",
    "MoGeRender",
    "DaSiWaMimicMarks",
    "DaSiWaMimicForeground",
    "DaSiWaMimicClay",
    "DaSiWaMimicSave",
];

/// The longest H3 length (17k + 5) inside `count` frames.
fn h3_length(count: u64) -> u64 {
    let count = count.clamp(5, MAX_FRAMES);
    count - (count - 5) % 17
}

/// The size near `edge` with the clip's shape on H3's 32 px grid; never enlarged. Mirrors `fit_size` in the pack.
fn fit_size(width: u64, height: u64, edge: u64) -> (u64, u64) {
    let scale = (edge as f64 / width.max(height).max(1) as f64).min(1.0);
    let side = |n: u64| (((n as f64 * scale / 32.0).round_ties_even() as u64) * 32).max(64);
    (side(width), side(height))
}

/// The installed file called `file`, as the backend lists it (it may lie in a subfolder).
fn listed(info: &Value, (node, input, file): (&str, &str, &str)) -> Option<String> {
    let spec = &info[node]["input"]["required"][input];
    let names = spec[0]
        .as_array()
        .or_else(|| spec[1]["options"].as_array())?;
    names
        .iter()
        .filter_map(Value::as_str)
        .filter(|n| comfy_model_name(n))
        .find(|n| n.rsplit(['/', '\\']).next() == Some(file))
        .map(str::to_owned)
}

/// What the running backend offers for both styles.
async fn offered(base: &reqwest::Url) -> Result<Value, String> {
    let mut info = json!({});
    for node in NODES
        .iter()
        .copied()
        .chain([BODY.0, SURFACE.0, PEOPLE_MODEL.0, CUTOUT.0])
    {
        // An unknown node answers `{}`; a lost connection is an error, not a missing node.
        let (_, v) = request_json(base, &format!("object_info/{node}"), None).await?;
        if let Some(found) = v.get(node) {
            info[node] = found.clone();
        }
    }
    Ok(info)
}

fn readiness(info: &Value) -> Value {
    let missing: Vec<&str> = NODES
        .iter()
        .copied()
        .chain([BODY.0, SURFACE.0, CUTOUT.0])
        .filter(|n| info.get(*n).is_none())
        .collect();
    json!({
        // The pack's nodes come with Backend → Upgrade, the others with ComfyUI itself.
        "nodes": missing,
        "models": {"body": listed(info, BODY), "surface": listed(info, SURFACE), "people": listed(info, PEOPLE_MODEL), "cutout": listed(info, CUTOUT)},
        "files": {"body": BODY.2, "surface": SURFACE.2, "people": PEOPLE_MODEL.2, "cutout": CUTOUT.2},
    })
}

/// Packs before 0.5.97 do not know the input; they get the graph they had.
fn completes_people(info: &Value) -> bool {
    info["DaSiWaMimicForeground"]["input"]["optional"]
        .get("complete_people")
        .is_some()
}

/// Nodes and models the wizard needs, as the running backend lists them.
#[tauri::command]
pub async fn native_mimic_check(base_url: String) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    Ok(readiness(&offered(&base).await?))
}

struct Part {
    path: PathBuf,
    start: f64,
    frames: u64,
    people: u64,
    style: Style,
    marks: Vec<Value>,
    fine: bool,
}

/// Marks on the first frame of the part: `{kind, points: [[x, y, 1|0]]}`; a dot with 1 lies
/// on it, one with 0 does not belong to it, both as fractions of the picture.
fn marks(v: &Value, style: Style) -> Option<Vec<Value>> {
    let rows = v.as_array().filter(|a| a.len() <= MARKS)?;
    rows.iter()
        .map(|row| {
            let kind = row["kind"].as_str().filter(|k| style.kinds().contains(k))?;
            let points = row["points"].as_array().filter(|p| p.len() <= DOTS)?;
            let dots: Option<Vec<(f64, f64, u64)>> = points
                .iter()
                .map(|p| {
                    let inside = |n: usize| p[n].as_f64().filter(|n| (0.0..=1.0).contains(n));
                    let on = p[2].as_u64().filter(|n| *n <= 1)?;
                    (p.as_array()?.len() == 3).then_some((inside(0)?, inside(1)?, on))
                })
                .collect();
            let dots = dots.filter(|d| d.iter().any(|(_, _, on)| *on == 1))?;
            Some(json!({"kind":kind,"points":dots}))
        })
        .collect()
}

/// `request`: `{path, start, seconds, people, style: "clay"|"body"|"all", marks: [mark], detail: "fine"|"smooth"}`; marks set the number of people.
fn part(r: &Value) -> Result<Part, String> {
    let known = [
        "path", "start", "seconds", "people", "style", "marks", "detail",
    ];
    if r.as_object()
        .is_none_or(|o| o.len() != known.len() || o.keys().any(|k| !known.contains(&k.as_str())))
    {
        return Err("Invalid Mimic request".into());
    }
    let number = |k: &str, range: std::ops::RangeInclusive<f64>| {
        r[k].as_f64()
            .filter(|n| range.contains(n))
            .ok_or_else(|| format!("Invalid Mimic {k}"))
    };
    let path = PathBuf::from(r["path"].as_str().unwrap_or_default());
    if !path.is_absolute() || !path.is_file() {
        return Err("The video for the Mimic was not found".into());
    }
    let style = Style::read(&r["style"]).ok_or("Invalid Mimic style")?;
    let marks = marks(&r["marks"], style).ok_or("Invalid Mimic marks")?;
    Ok(Part {
        path,
        start: number("start", 0.0..=86_400.0)?,
        frames: h3_length((number("seconds", 0.5..=15.1)? * FPS as f64).floor() as u64),
        people: match marks.len() as u64 {
            // Nobody is counted here.
            _ if style == Style::All => 1,
            0 => r["people"]
                .as_u64()
                .filter(|n| PEOPLE.contains(n))
                .ok_or("Invalid Mimic people")?,
            n => n,
        },
        marks,
        fine: match r["detail"].as_str() {
            Some("fine") => true,
            Some("smooth") => false,
            _ => return Err("Invalid Mimic detail".into()),
        },
        style,
    })
}

/// Longest edge of the part the models look at: long parts are smaller, so that every frame fits in memory.
fn look_edge(p: &Part) -> u64 {
    match (p.style != Style::Body, p.frames > 192) {
        (true, true) => 768,
        (true, false) => 960,
        (false, true) => 960,
        (false, false) => 1280,
    }
}

fn cut_args(p: &Part, output: &Path) -> Vec<std::ffi::OsString> {
    let edge = look_edge(p);
    let filter = format!(
        "fps={FPS},scale='min({edge},iw)':'min({edge},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
    );
    let mut args: Vec<std::ffi::OsString> = ["-nostdin", "-y", "-v", "error", "-ss"]
        .map(Into::into)
        .into();
    args.push(format!("{:.3}", p.start).into());
    args.push("-i".into());
    args.push(p.path.clone().into());
    args.extend(["-map", "0:v:0", "-an", "-vf"].map(Into::into));
    args.push(filter.into());
    args.push("-frames:v".into());
    args.push(p.frames.to_string().into());
    args.extend(
        [
            "-c:v", "libx264", "-preset", "fast", "-crf", "12", "-pix_fmt", "yuv420p", "-f", "mp4",
        ]
        .map(Into::into),
    );
    args.push(output.into());
    args
}

/// Cuts the part to a small 24 fps file; returns its size and frame count.
fn cut(p: &Part, folder: &Path) -> Result<(PathBuf, u64, u64, u64), String> {
    let output = folder.join("part.mp4");
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command.args(cut_args(p, &output));
    run_encode(command, Duration::from_secs(600), &AtomicBool::new(false)).map_err(|e| {
        if e.starts_with("VIDEO_TOOL_MISSING") {
            "MIMIC_FFMPEG: FFmpeg is not installed".to_owned()
        } else {
            "MIMIC_READ: This part of the video could not be read".to_owned()
        }
    })?;
    let mut command = Command::new(crate::managed_tools::program("ffprobe"));
    command.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-count_packets",
        "-show_entries",
    ]);
    command
        .args(["stream=width,height,nb_read_packets", "-of", "json"])
        .arg(&output);
    let facts = run_probe(command, Duration::from_secs(60))
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string()))
        .map_err(|_| "MIMIC_READ: This part of the video could not be read".to_owned())?;
    let stream = &facts["streams"][0];
    let count = stream["nb_read_packets"]
        .as_str()
        .and_then(|n| n.parse::<u64>().ok());
    match (stream["width"].as_u64(), stream["height"].as_u64(), count) {
        (Some(w), Some(h), Some(n)) if w > 0 && h > 0 && n >= 5 => Ok((output, w, h, h3_length(n))),
        _ => Err("MIMIC_SHORT: This part of the video is too short".into()),
    }
}

/// Cuts the marks out of the first picture of `images`; one dot is enough for a whole person.
fn select(g: &mut Value, images: Value, marks: &[Value]) {
    g["whole"] =
        json!({"class_type":"CLIPTextEncode","inputs":{"clip":["sam",1],"text":"person:16"}});
    g["marks"] = json!({"class_type":"DaSiWaMimicMarks","inputs":{"sam_model":["sam",0],"images":images,
        "marks":json!(marks).to_string(),"person":["whole",0]}});
}

/// Everything but the background; marks correct what the model keeps. They need SAM, and so does completing people.
fn cut_out(g: &mut Value, images: Value, marks: &[Value], models: &Value) -> Result<(), String> {
    g["cutter"] =
        json!({"class_type":CUTOUT.0,"inputs":{"bg_removal_name":installed(models, "cutout")?}});
    g["cut"] = json!({"class_type":"DaSiWaMimicForeground","inputs":{"background_model":["cutter",0],"images":images,
        "marks":json!(marks).to_string()}});
    // Heads, arms and legs that drop out behind something bright come back when the pack can do it and SAM is there.
    let complete = models["complete"] == true && models["people"].is_string();
    if complete {
        g["cut"]["inputs"]["complete_people"] = json!(true);
    }
    if complete || !marks.is_empty() {
        g["sam"] = json!({"class_type":PEOPLE_MODEL.0,"inputs":{"ckpt_name":installed(models, "people")?}});
        g["whole"] =
            json!({"class_type":"CLIPTextEncode","inputs":{"clip":["sam",1],"text":"person:16"}});
        g["cut"]["inputs"]["sam_model"] = json!(["sam", 0]);
        g["cut"]["inputs"]["person"] = json!(["whole", 0]);
    }
    Ok(())
}

fn installed<'a>(models: &'a Value, key: &str) -> Result<&'a str, String> {
    models[key]
        .as_str()
        .ok_or_else(|| format!("MIMIC_MODEL: the {key} model is not installed"))
}

/// What the marks select, or what is left without the background, as a picture under the RefMod queue's output node.
pub(crate) fn compile_marks(
    file: &str,
    v: &Value,
    style: Style,
    models: &Value,
) -> Result<Value, String> {
    let marks = marks(v, style)
        .filter(|m| style == Style::All || !m.is_empty())
        .ok_or("Invalid Mimic marks")?;
    let mut g = json!({"picture":{"class_type":"LoadImage","inputs":{"image":file}}});
    let shown = if style == Style::All {
        cut_out(&mut g, json!(["picture", 0]), &marks, models)?;
        json!(["cut", 1])
    } else {
        g["sam"] = json!({"class_type":PEOPLE_MODEL.0,"inputs":{"ckpt_name":installed(models, "people")?}});
        select(&mut g, json!(["picture", 0]), &marks);
        json!(["marks", 2])
    };
    g[OUTPUT] = json!({"class_type":"PreviewImage","inputs":{"images":shown}});
    Ok(g)
}

/// The picture uploaded last: placing dots asks for the same one again and again.
static FRAME: Mutex<Option<(String, String, String)>> = Mutex::new(None);

/// Shows what the dots on `frame` select; `native_h3_refmod_decode_status` follows the returned prompt.
#[tauri::command]
pub async fn native_mimic_marks(
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    frame: String,
    marks: Value,
    style: String,
) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    decode::temp_root(&engine, &base)?;
    let style = Style::read(&json!(style)).ok_or("Invalid Mimic style")?;
    show_marks(&base, &frame, &marks, style)
        .await
        .inspect_err(|e| {
            log(&format!(
                "ERROR: Mimic operation=marks failed: {}",
                bounded(e)
            ))
        })
}

async fn show_marks(
    base: &reqwest::Url,
    frame: &str,
    marks: &Value,
    style: Style,
) -> Result<Value, String> {
    let mut models = json!({});
    for (key, model) in [("people", PEOPLE_MODEL), ("cutout", CUTOUT)] {
        let path = format!("object_info/{}", model.0);
        models[key] = json!(listed(&request_json(base, &path, None).await?.1, model));
    }
    // Refuses bad marks before the picture is sent.
    compile_marks("deas-inputs/check.png", marks, style, &models)?;
    let held = FRAME
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|(b, path, _)| b == base.as_str() && path == frame);
    let file = match held {
        Some((_, _, file)) => file,
        None => {
            let file = upload_input(base.as_str(), frame, false).await?;
            *FRAME.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((base.to_string(), frame.to_owned(), file.clone()));
            file
        }
    };
    enqueue(
        base,
        compile_marks(&file, marks, style, &models)?,
        "Mimic marks",
    )
    .await
}

/// The figures as a temporary video under the RefMod queue's output node, so `decoded_state` finds it.
pub(crate) fn compile_figures(
    file: &str,
    (width, height): (u64, u64),
    (people, marks): (u64, &[Value]),
    (style, fine): (Style, bool),
    models: &Value,
    id: &str,
) -> Result<Value, String> {
    let mut g = json!({
        "video":{"class_type":"LoadVideo","inputs":{"file":file}},
        "frames":{"class_type":"GetVideoComponents","inputs":{"video":["video",0]}},
    });
    let surface = |g: &mut Value| -> Result<(), String> {
        g["moge"] =
            json!({"class_type":SURFACE.0,"inputs":{"model_name":installed(models, "surface")?}});
        g["shape"] = json!({"class_type":"MoGeInference","inputs":{"moge_model":["moge",0],"image":["frames",0],"resolution_level":9,
            "fov_x_degrees":0.0,"batch_size":4,"force_projection":true,"apply_mask":false,"refine_steps":0}});
        g["normals"] = json!({"class_type":"MoGeRender","inputs":{"moge_geometry":["shape",0],"output":"normal_opengl"}});
        Ok(())
    };
    // Fine: faces, hands and folds tell front from back. Smooth: less of the look, but the two can be confused.
    let (soften, detail) = if fine { (1, 0.55) } else { (6, 0.0) };
    if style != Style::All {
        // SAM 3.1 follows the people. Without it the 3D body jumps between them as soon as a second one is in the picture.
        // Marked people and objects are followed exactly and in their order; without marks it looks for people.
        g["sam"] = json!({"class_type":PEOPLE_MODEL.0,"inputs":{"ckpt_name":installed(models, "people")?}});
        g["track"] = json!({"class_type":"SAM3_VideoTrack","inputs":{"images":["frames",0],"model":["sam",0],
            "detection_threshold":0.5,"max_objects":people,"detect_interval":1}});
        if marks.is_empty() {
            g["who"] =
                json!({"class_type":"CLIPTextEncode","inputs":{"clip":["sam",1],"text":"person"}});
            g["track"]["inputs"]["conditioning"] = json!(["who", 0]);
        } else {
            select(&mut g, json!(["frames", 0]), marks);
            g["track"]["inputs"]["initial_mask"] = json!(["marks", 0]);
        }
    }
    let figures = if style == Style::All {
        cut_out(&mut g, json!(["frames", 0]), marks, models)?;
        surface(&mut g)?;
        g["depth"] = json!({"class_type":"MoGeRender","inputs":{"moge_geometry":["shape",0],"output":"depth"}});
        g["figures"] = json!({"class_type":"DaSiWaMimicClay","inputs":{"normals":["normals",0],"mask":["cut",0],"depth":["depth",0],
            "soften":soften,"detail":detail}});
        json!(["figures", 0])
    } else if style == Style::Clay {
        surface(&mut g)?;
        g["figures"] = json!({"class_type":"DaSiWaMimicClay","inputs":{"normals":["normals",0],"track_data":["track",0],
            "soften":soften,"detail":detail}});
        json!(["figures", 0])
    } else {
        let (w, h) = fit_size(width, height, CLIP_EDGE);
        g["body"] = json!({"class_type":BODY.0,"inputs":{"model_file":installed(models, "body")?}});
        g["pose"] = json!({"class_type":"SAM3DBody_Predict","inputs":{"sam3d_body_model":["body",0],"image":["frames",0],
            "run_hand_refinement":true,"fov":0.0,"batch_size":32}});
        g["pose"]["inputs"]["track_data"] = json!(["track", 0]);
        g["steady"] = json!({"class_type":"SAM3DBody_Smooth","inputs":{"mhr_pose_data":["pose",0],"strength":1.0,"method":"savgol",
            "window":7,"rotation_threshold_degrees":30.0}});
        g["room"] = json!({"class_type":"EmptyImage","inputs":{"width":w,"height":h,"batch_size":1,"color":0x00FF_FFFF}});
        g["figures"] = json!({"class_type":"SAM3DBody_Render","inputs":{"pose_data":["steady",0],"background":["room",0],"width":w,"height":h,
            "render_style":"mesh","render_style.shader":"default","render_style.opacity":1.0,"render_style.person_palette_falloff":0.75,
            "render_style.region":"full_body"}});
        json!(["figures", 0])
    };
    g[OUTPUT] = json!({"class_type":"DaSiWa_EnhancedVideoCombine","inputs":{"images":figures,"frame_rate":FPS as f64,"codec":"H.264",
        "container":"MP4","bit_depth":"8-bit","quality":10,"log_level":"Standard","pingpong":false,"save_metadata":false,
        "filename_prefix":format!("deas-mimic/{id}"),"save_output":false,"pass_frames":false,"crop_to_audio":false,
        "audio_codec":"AAC","audio_bitrate":"320k","save_first_frame":false,"save_last_frame":false}});
    Ok(g)
}

/// Cuts the part, sends it and queues the figures; `native_h3_refmod_decode_status` follows the returned prompt.
#[tauri::command]
pub async fn native_mimic_figures(
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    request: Value,
) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    decode::temp_root(&engine, &base)?;
    crate::jobs::gate_llm_cycle(Some(&engine)).await;
    figures(&base, &request).await.inspect_err(|e| {
        log(&format!(
            "ERROR: Mimic operation=figures failed: {}",
            bounded(e)
        ))
    })
}

async fn figures(base: &reqwest::Url, request: &Value) -> Result<Value, String> {
    let p = part(request)?;
    let info = offered(base).await?;
    let ready = readiness(&info);
    if ready["nodes"].as_array().is_some_and(|n| !n.is_empty()) {
        return Err(format!("MIMIC_NODES: missing {}", ready["nodes"]));
    }
    let mut models = ready["models"].clone();
    models["complete"] = json!(completes_people(&info));
    let (people, style, marks, fine) = (p.people, p.style, p.marks.clone(), p.fine);
    let (file, width, height, frames) = {
        let folder = tempfile::tempdir().map_err(|_| "MIMIC_READ: no room for a temporary file")?;
        let place = folder.path().to_path_buf();
        let (cut_file, w, h, n) = tauri::async_runtime::spawn_blocking(move || cut(&p, &place))
            .await
            .map_err(|_| "MIMIC_READ: This part of the video could not be read")??;
        let path = cut_file.to_str().ok_or("Non-Unicode temporary path")?;
        (upload_input(base.as_str(), path, true).await?, w, h, n)
    };
    let graph = compile_figures(
        &file,
        (width, height),
        (people, &marks),
        (style, fine),
        &models,
        &uuid::Uuid::new_v4().to_string(),
    )?;
    let mut queued = enqueue(base, graph, "Mimic figures").await?;
    queued["frames"] = json!(frames);
    queued["seconds"] = json!((frames as f64 / FPS as f64 * 1000.0).round() / 1000.0);
    Ok(queued)
}

/// `request`: `{figures: promptId, name, movement, size, people, style, who?: [name], vae?}` with the uploaded clip's name.
pub(crate) fn compile_save(r: &Value, file: &str) -> Result<Value, String> {
    let name = text(r.get("name"), 100)?;
    let name = name.trim();
    if name.is_empty() || !bundle_name(name) {
        return Err(
            "MIMIC_NAME: letters, digits, space, - _ . ( ) only, no leading/trailing dot or space"
                .into(),
        );
    }
    let movement = text(r.get("movement"), 600)?;
    let size = r["size"]
        .as_str()
        .filter(|s| SIZES.contains(s))
        .ok_or("Invalid Mimic size")?;
    let people = r["people"]
        .as_u64()
        .filter(|n| PEOPLE.contains(n))
        .ok_or("Invalid Mimic people")?;
    let style = r["style"]
        .as_str()
        .filter(|s| ["clay", "body", "all"].contains(s))
        .ok_or("Invalid Mimic style")?;
    let vae = r["vae"]
        .as_str()
        .filter(|v| comfy_model_name(v))
        .ok_or("MIMIC_VAE: the MiniMax H3 video VAE is not installed")?;
    // Who each figure is, in the order of the marks; an empty name keeps its place.
    let who = match r.get("who") {
        None => Vec::new(),
        Some(v) => v
            .as_array()
            .filter(|a| a.len() <= MARKS)
            .and_then(|a| {
                a.iter()
                    .map(|n| {
                        n.as_str()
                            .filter(|n| n.chars().count() <= 40 && !n.contains(['\n', '\r']))
                    })
                    .collect::<Option<Vec<_>>>()
            })
            .ok_or("Invalid Mimic names")?,
    };
    let mut g = json!({
        "video":{"class_type":"LoadVideo","inputs":{"file":file}},
        "frames":{"class_type":"GetVideoComponents","inputs":{"video":["video",0]}},
        "V":{"class_type":"VAELoader","inputs":{"vae_name":vae}},
    });
    g[OUTPUT] = json!({"class_type":"DaSiWaMimicSave","inputs":{"figures":["frames",0],"vae":["V",0],"name":name,"movement":movement,
        "size":size,"people":people,"style":style,"who":who.join("\n")}});
    Ok(g)
}

/// Encodes shown figures into a Mimic; `native_h3_refmod_status` follows the returned prompt.
#[tauri::command]
pub async fn native_mimic_save(
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    request: Value,
    models_dir: Option<String>,
) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    crate::jobs::gate_llm_cycle(Some(&engine)).await;
    save(&base, request, models_dir.as_deref().map(Path::new))
        .await
        .inspect_err(|e| {
            log(&format!(
                "ERROR: Mimic operation=save failed: {}",
                bounded(e)
            ))
        })
}

async fn save(
    base: &reqwest::Url,
    mut request: Value,
    models: Option<&Path>,
) -> Result<Value, String> {
    let shown = request["figures"].as_str().unwrap_or_default().to_owned();
    let path = decode::held_video(&shown)
        .ok_or("MIMIC_GONE: the figures are no longer there; make them again")?;
    let given = request.as_object_mut().ok_or("Invalid Mimic request")?;
    given.insert(
        "media".into(),
        json!([{"type":"video","mediaMode":"video"}]),
    );
    let request = fill_h3_vaes(base, request, models).await;
    // Refuses a bad name or size before the clip is sent.
    compile_save(&request, "deas-inputs/check.mp4")?;
    let file = upload_input(base.as_str(), &path, true).await?;
    enqueue(base, compile_save(&request, &file)?, "Mimic").await
}

#[cfg(test)]
#[path = "jobs_mimic_tests.rs"]
mod tests;
