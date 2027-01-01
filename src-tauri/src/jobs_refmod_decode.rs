//! RefMod contents: what a saved bundle holds, and an explicit VAE decode of one member back into a picture,
//! clip or sound. Listing reads the file header only. A decode is one isolated prompt without a sampler, held
//! by the same ownership record as *Create RefMod*; its files land in ComfyUI's temp folder, and only an
//! explicit keep copies them into the output folder.
use super::super::job_outputs::MediaRoot;
use super::*;
use std::path::PathBuf;

/// Kept clips live beside the other raw results, so Media lists them.
const KEEP_FOLDER: [&str; 2] = ["raw", "refmods"];
const KINDS: [&str; 3] = ["image", "video", "audio"];
const OWNED: &str =
    "RefMod previews need DEAS's own running backend; start it from the Backend tab";

fn identity(v: &str) -> bool {
    v.len() <= 64
        && v.split_once('-').is_some_and(|(a, b)| {
            [a, b]
                .iter()
                .all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        })
}

/// The adapter's reply reduced to the fields DEAS uses; anything out of contract refuses the whole reply.
fn members(v: &Value, name: &str) -> Option<Value> {
    let rows = v["members"].as_array()?;
    if v["name"] != name || !identity(v["identity"].as_str()?) || !(1..=256).contains(&rows.len()) {
        return None;
    }
    let short = |v: &Value| -> String { v.as_str().unwrap_or("").chars().take(2000).collect() };
    let mut list = Vec::with_capacity(rows.len());
    for (n, row) in rows.iter().enumerate() {
        let kind = |key: &str| row[key].as_str().filter(|k| KINDS.contains(k));
        if row["index"] != json!(n) {
            return None;
        }
        let mut member = json!({"index":n,"kind":kind("kind")?,"output":kind("output")?,"description":short(&row["description"])});
        for key in ["width", "height", "frames", "pictures"] {
            if let Some(count) = row[key].as_u64() {
                member[key] = json!(count);
            }
        }
        if let Some(seconds) = row["seconds"].as_f64().filter(|s| s.is_finite()) {
            member["seconds"] = json!(seconds);
        }
        if let Some(problem) = row["problem"].as_str() {
            member["problem"] = json!(if problem == "too-large" {
                problem
            } else {
                "layout"
            });
        }
        if let Some(sound) = row["sound"].as_u64() {
            if rows.get(sound as usize)?["output"] != "audio" {
                return None;
            }
            member["sound"] = json!(sound);
        }
        list.push(member);
    }
    Some(
        json!({"name":name,"identity":v["identity"],"description":short(&v["description"]),"members":list}),
    )
}

async fn contents(base: &reqwest::Url, name: &str) -> Result<Value, String> {
    if !model_name(name) {
        return Err("Invalid RefMod name".into());
    }
    let mut url = base
        .join("api/deas/refmods/contents")
        .map_err(|_| "Invalid backend endpoint")?;
    url.query_pairs_mut().append_pair("name", name);
    let reply = match request_json(base, url.as_str(), None).await {
        Ok((status, _)) if status.as_u16() == 404 => {
            Err("This backend cannot show RefMod contents. Restart DEAS's own backend once so it loads the reader".into())
        }
        Ok((status, v)) if status.is_success() => {
            members(&v, name).ok_or_else(|| "The backend returned invalid RefMod contents".into())
        }
        Ok((_, v)) => Err(bounded(
            v["error"].as_str().unwrap_or("RefMod contents are unavailable"),
        )),
        Err(error) => Err(error),
    };
    reply.inspect_err(|e| log(&format!("ERROR: RefMod operation=contents failed: {e}")))
}

/// Members of one saved RefMod with kind, size and length. Loads no model.
#[tauri::command]
pub async fn native_h3_refmod_contents(base_url: String, name: String) -> Result<Value, String> {
    contents(&crate::validate_base_url(&base_url)?, &name).await
}

/// Load the member, decode with Core's own VAE node, write to temp. No model, text or sampler node.
fn compile_decode(
    contents: &Value,
    index: usize,
    request: &Value,
    id: &str,
) -> Result<Value, String> {
    let member = contents["members"]
        .get(index)
        .ok_or("This RefMod has no such member")?;
    if let Some(problem) = member["problem"].as_str() {
        return Err(format!(
            "RefMod member {} cannot be decoded: {}",
            index + 1,
            if problem == "too-large" {
                "it is larger than the 4 GiB picture or 10 minute sound limit"
            } else {
                "its stored data is missing or damaged"
            }
        ));
    }
    let mut graph = json!({});
    // `load`: VAE loader, member and decode nodes of one lane, prefixed so a clip and its sound coexist.
    let mut load = |prefix: &str, index: &Value, audio: bool| -> Result<Value, String> {
        let (key, error) = if audio {
            ("audioVae", "Audio references need the MiniMax H3 audio VAE")
        } else {
            ("vae", "Video references need the MiniMax H3 video VAE")
        };
        let file = request[key]
            .as_str()
            .filter(|v| comfy_model_name(v))
            .ok_or(error)?;
        let [vae, latent, pixels] = ["vae", "member", "decode"].map(|n| format!("{prefix}{n}"));
        graph[&vae] = json!({"class_type":"VAELoader","inputs":{"vae_name":file}});
        graph[&latent] = json!({"class_type":"DEAS_RefModMember","inputs":{"name":contents["name"],
            "identity":contents["identity"],"member":index,"vae":[vae,0],"request_id":id}});
        graph[&pixels] = json!({"class_type":if audio {"VAEDecodeAudio"} else {"VAEDecode"},
            "inputs":{"samples":[latent,0],"vae":[latent,1]}});
        Ok(json!([pixels, 0]))
    };
    let output = member["output"].as_str().unwrap_or_default();
    let media = load("", &member["index"], output == "audio")?;
    let saver = match output {
        "image" => json!({"class_type":"PreviewImage","inputs":{"images":media}}),
        "audio" => json!({"class_type":"PreviewAudio","inputs":{"audio":media}}),
        _ => {
            // Near-lossless H.264/MP4: plays in both webviews and is what a kept file contains.
            let mut inputs = json!({"images":media,"frame_rate":24.0,"codec":"H.264","container":"MP4","bit_depth":"8-bit",
                "quality":12,"log_level":"Standard","pingpong":false,"save_metadata":false,
                "filename_prefix":format!("deas-refmod/{id}"),"save_output":false,"pass_frames":false,"crop_to_audio":false,
                "audio_codec":"AAC","audio_bitrate":"320k","save_first_frame":false,"save_last_frame":false});
            if member.get("sound").is_some() {
                inputs["audio"] = load("sound_", &member["sound"], true)?;
            }
            json!({"class_type":"DaSiWa_EnhancedVideoCombine","inputs":inputs})
        }
    };
    graph[OUTPUT] = saver;
    Ok(graph)
}

/// `request`: `{name, identity, member, vae?, audioVae?}`; member facts are read again, never taken from the caller.
async fn decode_inner(
    base: &reqwest::Url,
    mut request: Value,
    models: Option<&Path>,
) -> Result<Value, String> {
    let name = request["name"].as_str().unwrap_or_default().to_owned();
    let index = request["member"].as_u64().unwrap_or(u64::MAX) as usize;
    let found = contents(base, &name).await?;
    if request["identity"] != found["identity"] {
        return Err("This RefMod changed since its contents were read; open it again".into());
    }
    let member = &found["members"][index];
    // The same H3 VAE lanes and the same library fallback as Create RefMod.
    let mut lanes = vec![json!({"type":member["output"]})];
    if member.get("sound").is_some() {
        lanes.push(json!({"type":"audio"}));
    }
    if let Some(o) = request.as_object_mut() {
        o.insert("media".into(), json!(lanes));
    }
    let request = fill_h3_vaes(base, request, models).await;
    let graph = compile_decode(&found, index, &request, &uuid::Uuid::new_v4().to_string())?;
    enqueue(base, graph, "decode").await
}

pub(super) fn temp_root(
    engine: &crate::install::Engine,
    base: &reqwest::Url,
) -> Result<PathBuf, String> {
    MediaRoot::for_intent(engine, base.as_str(), &json!({"previewOnly":true}))
        .and_then(|root| root.current_path().map(Path::to_path_buf))
        .ok_or_else(|| OWNED.into())
}

/// Queues the decode of one member; status, files and cancel follow the returned prompt.
#[tauri::command]
pub async fn native_h3_refmod_decode(
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    request: Value,
    models_dir: Option<String>,
) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    temp_root(&engine, &base)?;
    crate::jobs::gate_llm_cycle(Some(&engine)).await;
    decode_inner(&base, request, models_dir.as_deref().map(Path::new)).await
}

pub(super) fn decoded_state(entry: &Value) -> Option<Value> {
    if let Some(state) = failure_state(entry, "RefMod decode failed") {
        return Some(state);
    }
    let files: Vec<Value> = [("images", "image"), ("audio", "audio"), ("gifs", "video")]
        .iter()
        .flat_map(|(key, media)| {
            entry["outputs"][OUTPUT][*key]
                .as_array()
                .into_iter()
                .flatten()
                .map(move |f| json!({"filename":f["filename"],"subfolder":f["subfolder"],"type":f["type"],"media":media}))
        })
        .collect();
    if !files.is_empty() {
        return Some(json!({"state":"done","files":files}));
    }
    (entry["status"]["completed"] == true || entry["status"]["status_str"] == "error").then(|| {
        json!({"state":"failed","error":"RefMod decode finished without a file; check the backend log"})
    })
}

#[derive(Clone)]
struct DecodedFile {
    path: PathBuf,
    media: &'static str,
    ext: &'static str,
    stem: String,
    size: u64,
    modified: std::time::SystemTime,
}
struct Decoded {
    prompt_id: String,
    files: Vec<DecodedFile>,
}
static DECODED: Mutex<Vec<Decoded>> = Mutex::new(Vec::new());

/// A finished file, proven to be a plain, readable file of the expected kind inside the temp root.
fn verified(root: &Path, file: &Value) -> Option<(PathBuf, &'static str, &'static str)> {
    let name = file["filename"].as_str().filter(|n| output_segment(n))?;
    let folder = file["subfolder"].as_str().unwrap_or("").replace('\\', "/");
    if file["type"] != "temp" || !(folder.is_empty() || folder.split('/').all(output_segment)) {
        return None;
    }
    let root = std::fs::canonicalize(root).ok()?;
    let path = root.join(folder).join(name);
    if !std::fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let path = std::fs::canonicalize(path)
        .ok()
        .filter(|p| p.starts_with(&root))?;
    let mut head = [0; 64];
    let read = std::io::Read::read(&mut std::fs::File::open(&path).ok()?, &mut head).ok()?;
    let (media, ext) = sniff_media(&head[..read]).filter(|(media, _)| file["media"] == *media)?;
    Some((dunce::simplified(&path).to_path_buf(), media, ext))
}

fn output_segment(s: &str) -> bool {
    model_name(s) && !s.contains('/')
}

/// Remembers a decode's verified files and returns what the dialog shows; a second poll reuses the record.
pub(super) fn record(
    root: &Path,
    prompt_id: &str,
    graph: &Value,
    files: &[Value],
) -> Result<Value, String> {
    let mut held = DECODED.lock().unwrap_or_else(|e| e.into_inner());
    if !held.iter().any(|d| d.prompt_id == prompt_id) {
        let inputs = &graph["member"]["inputs"];
        let name = inputs["name"].as_str().unwrap_or("RefMod");
        let stem = format!(
            "{}-{}",
            crate::media::intake::clean_stem(name.rsplit('/').next().unwrap_or(name)),
            inputs["member"].as_u64().unwrap_or(0) + 1
        );
        let found: Option<Vec<DecodedFile>> = files
            .iter()
            .enumerate()
            .map(|(n, file)| {
                let (path, media, ext) = verified(root, file)?;
                let meta = std::fs::metadata(&path).ok()?;
                Some(DecodedFile {
                    path,
                    media,
                    ext,
                    stem: if files.len() > 1 {
                        format!("{stem}-{:03}", n + 1)
                    } else {
                        stem.clone()
                    },
                    size: meta.len(),
                    modified: meta.modified().ok()?,
                })
            })
            .collect();
        let files = found.ok_or("The decoded RefMod file is missing or unreadable")?;
        // One entry per member of the largest bundle; older previews only lose Save and Use as reference.
        if held.len() >= 256 {
            held.remove(0);
        }
        held.push(Decoded {
            prompt_id: prompt_id.to_owned(),
            files,
        });
    }
    let files: Vec<Value> = held
        .iter()
        .find(|d| d.prompt_id == prompt_id)
        .into_iter()
        .flat_map(|d| &d.files)
        .map(|f| json!({"path":f.path.to_str(),"media":f.media,"name":format!("{}.{}", f.stem, f.ext)}))
        .collect();
    Ok(json!({"state":"done","files":files}))
}

/// `queued` | `running` | `done` (+files) | `failed` (+error) | `cancelled` | `missing`.
#[tauri::command]
pub async fn native_h3_refmod_decode_status(
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    prompt_id: String,
) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    let (_, graph) = submitted(&base, &prompt_id)?;
    let mut state = observe(&base, &prompt_id, decoded_state).await?;
    if state["state"] == "done" {
        let files = state["files"].as_array().cloned().unwrap_or_default();
        state = temp_root(&engine, &base)
            .and_then(|root| record(&root, &prompt_id, &graph, &files))
            .unwrap_or_else(|error| json!({"state":"failed","error":error}));
    }
    match state["state"].as_str() {
        Some("done") => log(&format!(
            "INFO: RefMod decode finished: prompt={prompt_id}; files={}",
            state["files"].as_array().map_or(0, Vec::len)
        )),
        Some("failed") => log(&format!(
            "ERROR: RefMod decode failed: prompt={prompt_id}; {}",
            state["error"].as_str().unwrap_or_default()
        )),
        Some("cancelled") => log(&format!(
            "INFO: RefMod decode cancelled: prompt={prompt_id}"
        )),
        _ => {}
    }
    Ok(state)
}

/// The unchanged video of a finished preview.
pub(super) fn held_video(prompt_id: &str) -> Option<String> {
    let held = DECODED.lock().unwrap_or_else(|e| e.into_inner());
    let file = held
        .iter()
        .find(|d| d.prompt_id == prompt_id)?
        .files
        .iter()
        .find(|f| f.media == "video")?;
    let meta = std::fs::symlink_metadata(&file.path).ok()?;
    (meta.is_file() && meta.len() == file.size && meta.modified().ok() == Some(file.modified))
        .then(|| file.path.to_str().map(str::to_owned))?
}

/// Copies one decoded file into `<output>/raw/refmods` under a free name (`name` or the member's own); the preview stays.
fn keep(
    output: &Path,
    prompt_id: &str,
    index: usize,
    name: Option<&str>,
) -> Result<PathBuf, String> {
    use crate::downloads::fs::Anchor;
    let file = DECODED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|d| d.prompt_id == prompt_id)
        .and_then(|d| d.files.get(index).cloned())
        .ok_or("This preview is no longer held; decode the member again")?;
    let mut source = std::fs::File::open(&file.path)
        .map_err(|_| "The preview file is gone; decode the member again")?;
    let meta = source
        .metadata()
        .map_err(|_| "Cannot inspect the preview file")?;
    if !meta.is_file() || meta.len() != file.size || meta.modified().ok() != Some(file.modified) {
        return Err("The preview file changed; decode the member again".into());
    }
    let mut folder = output.to_path_buf();
    for name in KEEP_FOLDER {
        let parent = Anchor::open(&folder)?;
        folder = folder.join(name);
        if std::fs::symlink_metadata(&folder).is_err() {
            parent.create(name)?;
        }
    }
    let stem = name.map_or(file.stem, crate::media::intake::clean_stem);
    crate::media::intake::publish_from(&folder, &stem, file.ext, &mut source)
}

/// Save to Media: a normal file in the output folder; returns its path.
#[tauri::command(async)]
pub fn native_h3_refmod_keep(
    engine: tauri::State<'_, crate::install::Engine>,
    operations: tauri::State<'_, crate::FolderOperations>,
    prompt_id: String,
    index: usize,
    name: Option<String>,
) -> Result<String, String> {
    let result = operations.enter().and_then(|_guard| {
        keep(
            &crate::media::star::output_root(&engine)?,
            &prompt_id,
            index,
            name.as_deref(),
        )
    });
    log(&match &result {
        Ok(_) => format!("INFO: RefMod operation=keep saved: prompt={prompt_id}; file={index}"),
        Err(error) => {
            format!(
                "ERROR: RefMod operation=keep failed: prompt={prompt_id}; file={index}; {error}"
            )
        }
    });
    result.and_then(|p| {
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| "Non-Unicode media path".into())
    })
}

#[cfg(test)]
#[path = "jobs_refmod_decode_tests.rs"]
mod tests;
