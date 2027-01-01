//! Dial creation (owner ruling 2026-12-10 21:55: "dial creates MUST go through the
//! queue -> generate API call method. otherwise you lock up the box and kill your
//! engine, the text encoder is massive and loading it kills your engine."): a dial
//! make is a QUEUE ROW (`mode: "dialmake"`) that drains inside the VRAM cycle,
//! exactly like `refmod`. This module holds the stock maker path's two legs —
//! [`dial_make_submit_to_backend`] (the H3-stack wall, the seat pin, the compile and
//! the ONE `/prompt` POST, called ONLY by the cycle's dialmake arm) and
//! [`dial_make_backend_status`] (the drain's poll read) — plus the studio door's
//! enqueue-and-drive commands ([`native_dial_make_submit`] /
//! [`native_dial_make_status`]). NO direct backend POST remains in the studio path:
//! the old `DIAL_SUBMITTED` registry died with the ruling; the spool row correlates
//! the prompt id. The maker node saves the dial file itself when `name` is set; an
//! empty name computes without saving. No cancel door: the job is one encoder pass.

use serde_json::{json, Value};

/// The request's closed key set — the maker node's user-facing inputs and nothing else
/// (owner: the creation dialog carries only what creating a dial needs).
pub(crate) const DIAL_MAKE_KEYS: [&str; 8] = [
    "model",
    "pairs",
    "name",
    "subjects",
    "inject",
    "debias",
    "nuisance_dims",
    "folder",
];
/// The node's own inject combo values (an advanced knob: the door validates, the node enforces).
const INJECTS: [&str; 2] = ["post_refiner (hook)", "pre_refiner (LoRA file)"];

/// One-home request law for a dial-make submission.
pub(crate) fn validate_dial_make_request(r: &Value) -> Result<(), String> {
    let obj = r
        .as_object()
        .ok_or("Invalid dial make: request is an object")?;
    let unknown: Vec<&str> = obj
        .keys()
        .map(String::as_str)
        .filter(|k| !DIAL_MAKE_KEYS.contains(k))
        .collect();
    if !unknown.is_empty() {
        return Err(format!(
            "Invalid dial make: unknown field(s) {}; the closed set is {}",
            unknown.join(", "),
            DIAL_MAKE_KEYS.join(", ")
        ));
    }
    if !r["model"].as_str().is_some_and(|s| !s.trim().is_empty()) {
        return Err("Invalid dial make: model must be a listed H3-stack model name".into());
    }
    let pairs = r["pairs"]
        .as_str()
        .filter(|p| !p.trim().is_empty())
        .ok_or("Invalid dial make: pairs is required")?;
    let live: Vec<&str> = pairs
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    if live.is_empty() || !live.iter().all(|l| l.contains("|||")) {
        return Err(
            "Invalid dial make: pairs are one pair per line 'A ||| B'; # starts a comment".into(),
        );
    }
    if let Some(name) = r.get("name").and_then(Value::as_str) {
        if !name.is_empty()
            && (name.len() > 80
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ')))
        {
            return Err(
                "Invalid dial make: name is letters, digits, '_', '-' or spaces, max 80 (spaces become '_' when saved; empty computes without saving)"
                    .into(),
            );
        }
    }
    if let Some(inject) = r.get("inject").and_then(Value::as_str) {
        if !INJECTS.contains(&inject) {
            return Err(format!(
                "Invalid dial make: inject is one of {}",
                INJECTS.join(" | ")
            ));
        }
    }
    if r.get("debias").is_some_and(|v| !v.is_boolean()) {
        return Err("Invalid dial make: debias must be a boolean".into());
    }
    if r.get("nuisance_dims")
        .is_some_and(|v| !v.as_u64().is_some_and(|n| (1..=12).contains(&n)))
    {
        return Err("Invalid dial make: nuisance_dims is a whole number from 1 to 12".into());
    }
    // M1 (PRF2-A 2026-12-13): `subjects` presence is a request-field fact the door can
    // answer without the backend, and the maker node REQUIRES it — a subjects-less row
    // queues green and dies at the backend's widget validation AFTER the cycle bought
    // the card (measured: "Prompt outputs failed validation: subjects"). The node itself
    // tolerates an empty string at runtime (its pair parser falls back to no-subject
    // pairs), but blank is refused by law too: a dial computed without explicit subjects
    // is a degraded result the row should not buy a cycle for. One home — every caller
    // (queue door, studio door, spool helper, drain backstop) rides this law.
    if !r["subjects"].as_str().is_some_and(|s| !s.trim().is_empty()) {
        return Err(
            "Invalid dial make: subjects is required as a non-blank string - the maker node validates it, so a missing or blank subjects row would spend the whole cycle and die at backend validation"
                .into(),
        );
    }
    // B1: `name`, `inject` and `folder` carry the string-or-absent law. The `as_str`
    // reads above SKIP a present key with a non-string value, so without this law a
    // wrong-typed `inject`/`name` sails past every wall and dies at the backend's widget
    // validation AFTER the cycle bought the card. One home, one law for the three (null
    // rides the same law: null = absent for the maker). `subjects` left this loop for
    // its own presence law above: null there is the missing key it is, refused by name.
    for key in ["folder", "name", "inject"] {
        if r.get(key).is_some_and(|v| !v.is_null() && !v.is_string()) {
            return Err(format!(
                "Invalid dial make: {key} must be a string or absent"
            ));
        }
    }
    // Catch-before-cycle: an empty folder would sail past the combo check and only die
    // at the node's write - after a VRAM cycle was spent. Refuse it at the door.
    if r.get("folder")
        .is_some_and(|v| v.as_str().is_some_and(|s| s.trim().is_empty()))
    {
        return Err("Invalid dial make: folder must be a non-empty root or absent".into());
    }
    Ok(())
}

/// The H3 stack: every diffusion-model class upstream maps to the same prompt-path family,
/// and every one of them is a model dial creation can ride (owner ruling 2026-12-10).
const H3_STACK: &[&str] = &["minimax-h3", "minimax-h3-hyperflow", "minimax-h3-image"];

/// The compiled graph: the family's CLIP and MODEL feed the maker, which is terminal
/// (`is_output_node`) and writes the dial file itself when `name` is set.
pub(crate) fn compile_dial_make(r: &Value, models_dir: Option<&str>) -> Result<Value, String> {
    validate_dial_make_request(r)?;
    // The H3 stack is a diffusion model, not a checkpoint: load it through the same family
    // recipe home the video arm uses, and feed the maker the family's text encoder resolved
    // from the clip folder through the component detector (owner ruling 2026-12-10).
    let clip = resolve_h3_text_encoder(models_dir)?;
    Ok(dial_make_graph(&r["model"], &clip, r))
}

/// Graph assembly, split out so its shape is testable without a models folder.
pub(crate) fn dial_make_graph(model: &Value, clip: &Value, r: &Value) -> Value {
    let model_node = crate::jobs_video::unet_loader("minimax-h3", model);
    let clip_node = crate::jobs::clip_loader(clip, &json!("minimax"));
    let mut inputs = json!({"clip": ["CL", 0], "model": ["UN", 0], "pairs": r["pairs"]});
    for key in [
        "subjects",
        "name",
        "inject",
        "debias",
        "nuisance_dims",
        "folder",
    ] {
        if let Some(v) = r.get(key).filter(|v| !v.is_null()) {
            inputs[key] = match (key, v.as_str()) {
                ("name", Some(s)) => json!(normalize_dial_name(s)),
                _ => v.clone(),
            };
        }
    }
    // The node's advanced inputs are client-side widgets: an API prompt that omits them
    // fails the backend's validation (measured: inject; nuisance_dims; debias), so emit
    // the installed schema's own defaults when the request does not set them.
    for (key, default) in [
        ("inject", json!("post_refiner (hook)")),
        ("debias", json!(true)),
        ("nuisance_dims", json!(3)),
    ] {
        if inputs.get(key).is_none() {
            inputs[key] = default;
        }
    }
    json!({
        "CL": clip_node,
        "UN": model_node,
        "MK": {"class_type": "MAIDialMake", "inputs": inputs},
    })
}

/// The maker node's save law is [A-Za-z0-9_-]{1,80}; spaces are accepted at the door and
/// normalized to '_' here, so a name typed with spaces never dies at write time.
fn normalize_dial_name(name: &str) -> String {
    name.chars()
        .map(|c| if c == ' ' { '_' } else { c })
        .collect()
}

/// The rack law's reference for a SAVED dial: `dials/<name>.safetensors` with the name
/// normalized exactly the way the maker writes it. `None` for an empty name — an empty
/// name computes without saving, so there is no file to reference. One home: the Agent
/// API's `GET /v1/dials/{id}` status arm reads this instead of restating the law.
pub(crate) fn saved_dial_reference(name: &str) -> Option<String> {
    let normalized = normalize_dial_name(name);
    (!normalized.is_empty()).then(|| format!("dials/{normalized}.safetensors"))
}

/// The combo option that IS the configured library root: separators and case normalized, so the
/// maker saves where the rack's seat law reads. The backend's combo carries folder NAMES
/// (`Comfy Models/loras`), not absolute paths, so the last path component of the library root
/// is what identifies it; one home, testable without a backend.
fn pick_library_folder<'a>(options: &'a [String], library_root: &str) -> Option<&'a String> {
    let want = library_folder_norm(library_root);
    let want_tail = want.rsplit('/').next().unwrap_or(&want).to_owned();
    options.iter().find(|o| {
        let n = library_folder_norm(o);
        n == want || n.rsplit('/').next() == Some(want_tail.as_str())
    })
}

/// The library-root identity law in one home (the pin read it, the R2 membership backstop
/// and the R4 folder refusal read it too): separators and case normalized, trailing slashes
/// dropped, the combo's `/loras` suffix stripped.
fn library_folder_norm(s: &str) -> String {
    let s = s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    s.strip_suffix("/loras").unwrap_or(&s).to_owned()
}

/// R2 + A1 (one home): the LISTED entry that matched the model under the
/// separator-insensitive norm — the door's tolerance IS this function
/// (`Some` ⟺ member). R2: the backend's combo form (backslashes) meets a
/// forward-slash request without the model dying at the drain AFTER the cycle
/// bought the card. A1: the entry IS the spelling the graph must carry (the truth
/// `collect_checkpoints` states), so the submit wall and the pre-graph rewrite
/// share this one home — a forward-slash submission is rewritten to the combo
/// form BEFORE the graph sees it.
fn listed_model_form(model: &str, listed: &Value) -> Option<String> {
    let norm = |s: &str| s.replace('\\', "/");
    listed["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find(|m| norm(m) == norm(model))
        .map(str::to_owned)
}

/// R4's folder law in one home, split out so the refusal is testable without a backend:
/// a client folder that differs from the pinned option refuses by name; the same folder
/// in the same spelling family passes.
fn folder_pin_law(client_folder: &str, pinned: &str) -> Result<(), String> {
    if library_folder_norm(client_folder) != library_folder_norm(pinned) {
        return Err(format!(
            "Invalid dial make: folder '{client_folder}' is not the pinned save folder '{pinned}'; the dial is pinned to the models library root, so send that folder or none"
        ));
    }
    Ok(())
}

/// The family's text encoder file: the first file in the clip folder whose detected
/// component the family accepts. Bounded and read-only; no name is invented here.
///
/// `pub(crate)` for the queue door's dialmake arm (A3/B2): the encoder is a PURE DISK
/// fact the drain needs, so its presence is checked at the door with the same
/// catch-before-cycle posture the membership scan carries — never only at the drain.
pub(crate) fn resolve_h3_text_encoder(models_dir: Option<&str>) -> Result<Value, String> {
    let root = models_dir
        .filter(|d| !d.trim().is_empty())
        .map(std::path::PathBuf::from)
        .ok_or_else(|| {
            "Dial creation needs the models folder: reopen the dialog from the studio".to_string()
        })?;
    let (_, dir) = crate::settings::model_locations(&root)
        .into_iter()
        .find(|(category, _)| *category == "clip")
        .ok_or_else(|| "The models root declares no clip folder".to_string())?;
    let entries = clip_entries(&dir).map_err(|e| format!("Clip folder unreadable: {e}"))?;
    let walked = entries.len();
    for path in entries {
        let Some(component) = crate::model_families::detect_component("clip", &path) else {
            continue;
        };
        if crate::model_families::component_matches("minimax-h3", "textEncoders", component)
            .unwrap_or(false)
        {
            if let Ok(rel) = path.strip_prefix(&dir) {
                return Ok(Value::String(rel.to_string_lossy().into_owned()));
            }
        }
    }
    Err(format!(
        "No MiniMax H3 text encoder found in the clip folder '{}' ({walked} entries walked, none detected as an H3-stack text encoder)",
        dir.display()
    ))
}

/// The bounded clip walk (R5): top-level files first, then the one-level-down subfolders
/// (the family's encoder lives there, `clip/MiniMax/...`). Everything is SORTED BEFORE
/// the 64-entry cap is applied - the top level sorted, then each subfolder in sorted
/// order with its own files sorted - so the walk is deterministic no matter what order
/// the filesystem's readdir answers; the old walk tested the cap against whatever order
/// readdir happened to deliver.
fn clip_entries(dir: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    let mut top: Vec<std::path::PathBuf> = Vec::new();
    let mut subdirs: Vec<std::path::PathBuf> = Vec::new();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_file() {
            top.push(path);
        } else {
            subdirs.push(path);
        }
    }
    top.sort();
    subdirs.sort();
    let mut entries = top;
    for sub in subdirs {
        if entries.len() >= 64 {
            break;
        }
        // An unreadable subfolder is skipped, exactly as the old walk did.
        let Ok(found) = std::fs::read_dir(&sub) else {
            continue;
        };
        let mut files: Vec<std::path::PathBuf> = found
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        for path in files {
            if entries.len() >= 64 {
                break;
            }
            entries.push(path);
        }
    }
    entries.truncate(64);
    Ok(entries)
}

/// ComfyUI names the failing node in `error` + `node_errors`; keep both.
fn rejection(v: &Value) -> String {
    let Some(message) = v["error"]["message"].as_str() else {
        return v.to_string();
    };
    let nodes: Vec<&str> = v["node_errors"]
        .as_object()
        .into_iter()
        .flat_map(|n| n.values())
        .flat_map(|e| e["errors"].as_array().into_iter().flatten())
        .filter_map(|e| {
            e["details"]
                .as_str()
                .filter(|d| !d.is_empty())
                .or(e["message"].as_str())
        })
        .collect();
    if nodes.is_empty() {
        message.to_owned()
    } else {
        format!("{message}: {}", nodes.join("; "))
    }
}

fn bounded(s: &str) -> String {
    s.chars().take(400).collect()
}

fn prompt_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// Where the prompt is in the backend queue: `running`, `queued` or neither.
/// Panic-safe on a malformed entry (R3): an entry without a string at index 1 is
/// simply not a match - the queue-shape wall in [`status_from_replies`] refuses
/// such a reply honestly before any state is read from it.
fn queued_state(queue: &Value, id: &str) -> Option<&'static str> {
    let has = |key: &str| {
        queue.get(key).and_then(Value::as_array).is_some_and(|a| {
            a.iter()
                .any(|e| e.get(1).and_then(Value::as_str) == Some(id))
        })
    };
    if has("queue_running") {
        Some("running")
    } else if has("queue_pending") {
        Some("queued")
    } else {
        None
    }
}

/// The history entry's terminal state, when it has one.
fn failure(entry: &Value) -> Option<Value> {
    let failure = entry["status"]["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|m| {
            let kind = m[0].as_str()?;
            ["execution_error", "execution_interrupted"]
                .contains(&kind)
                .then_some((kind, &m[1]))
        });
    failure.map(|(kind, detail)| {
        if kind == "execution_interrupted" {
            json!({"state": "cancelled"})
        } else {
            json!({"state": "failed", "error": bounded(detail["exception_message"].as_str().unwrap_or("Dial creation failed"))})
        }
    })
}

/// Local http helpers: the jobs-scope glob carries other `client`/`request` names, so this
/// module shadows them with its own minimal pair (the same discipline `refmod` uses).
fn client() -> Result<reqwest::Client, String> {
    Ok(reqwest::Client::new())
}

async fn send_json(
    c: &reqwest::Client,
    base: &reqwest::Url,
    path: &str,
    body: Option<Value>,
) -> Result<(reqwest::StatusCode, Value), String> {
    let url = base
        .join(&crate::api_path(path))
        .map_err(|e| e.to_string())?;
    let res = match body {
        Some(b) => c.post(url).json(&b).send().await,
        None => c.get(url).send().await,
    }
    .map_err(|e| e.to_string())?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    Ok((status, v))
}

/// The stock maker path's SUBMIT leg (owner ruling 2026-12-10 21:55): the H3-stack
/// membership wall, the seat pin, the graph compile and the `/prompt` POST — with NO
/// registry of its own. The spool row correlates the prompt id (the drain's
/// carve-out write), so this leg answers the backend `promptId` only.
///
/// THIS is the only place the maker graph may be posted, and its one production
/// caller is the cycle's dialmake arm (`agent_api::cycle::run_dial_make_row`),
/// DURING the drain — never at queue time, never outside a VRAM cycle: the H3 text
/// encoder's load outside the cycle starves RAM/VRAM and kills the box's engine
/// (measured 2026-12-10).
pub(crate) async fn dial_make_submit_to_backend(
    base_url: String,
    request: Value,
    models_dir: Option<String>,
) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    // Catch-before-cycle: the model must be one the H3-stack scan actually lists, in
    // the backend's own combo form. The queue door already refused the disk-answerable
    // half of this wall (membership + root, one home below); this arm stays as the
    // drain's backstop for the backend-shaped facts (combo form, seat pin).
    let listed = native_dial_make_models(base_url.clone(), models_dir.clone()).await?;
    let model = request["model"].as_str().unwrap_or_default();
    // A1: the wall and the rewrite are one home — the entry that matched under the
    // norm IS the spelling the graph must carry (see [`listed_model_form`]).
    let listed_model = listed_model_form(model, &listed).ok_or_else(|| {
        format!("Invalid dial make: model '{model}' is not one of the H3-stack models on this box")
    })?;
    // The rack's seat law resolves dial files under the configured library roots, while the
    // maker's default folder is the backend's private models root, where a rack row would never
    // find the dial. Pin the save to the combo option that IS the library root (the same roots
    // the law reads), caught here before the graph runs.
    let library_root = models_dir
        .clone()
        .filter(|d| !d.trim().is_empty())
        .ok_or_else(|| {
            "Dial creation needs the models folder: reopen the dialog from the studio".to_string()
        })?;
    let (status, info) = send_json(&client()?, &base, "object_info/MAIDialMake", None)
        .await
        .map_err(|e| format!("Dial creation submit failed: {e}"))?;
    // S2 (PRF2-B): the node-info read's status law — a non-success answer names the
    // code it got instead of parsing a node-less body into an empty option list and
    // wearing the folder-refusal costume (the seat pin would then refuse with
    // "not one of the maker's folder options " over a backend read failure).
    if let Some(problem) = options_read_refusal(status) {
        return Err(problem);
    }
    let options = combo_values(&info, "MAIDialMake", "folder")?;
    let pinned = pick_library_folder(&options, &library_root).ok_or_else(|| {
        format!(
            "Invalid dial make: the models library root '{library_root}' is not one of the maker's folder options {}",
            options.join(" | ")
        )
    })?;
    // R4 (refusing beats dropping): the pin IS the law. A client folder that differs
    // from the pinned option refuses by name instead of being silently overwritten;
    // the same folder in the same spelling family (separators, case, the `/loras`
    // suffix) passes. One home: [`library_folder_norm`].
    if let Some(client_folder) = request.get("folder").and_then(Value::as_str) {
        folder_pin_law(client_folder, pinned)?;
    }
    let mut request = request;
    // A1: the graph carries the LISTED combo spelling, not the client's raw
    // spelling — the same rewrite the folder pin carries, so a forward-slash
    // submission never dies at the backend's combo validation AFTER the cycle
    // bought the card.
    request["model"] = json!(listed_model);
    request["folder"] = json!(pinned);
    let graph = compile_dial_make(&request, models_dir.as_deref())?;
    let client_id = format!("deas-dial-make-{}", uuid::Uuid::new_v4());
    let (status, v) = send_json(
        &client()?,
        &base,
        "prompt",
        Some(json!({"prompt": graph, "client_id": client_id})),
    )
    .await
    .map_err(|e| format!("Dial creation submit failed: {e}"))?;
    let id = v["prompt_id"].as_str().filter(|id| prompt_id(id));
    match (status.is_success(), id) {
        (true, Some(id)) => Ok(json!({"promptId": id})),
        _ => {
            if !status.is_success() {
                Err(format!(
                    "Dial creation rejected: {}",
                    bounded(&rejection(&v))
                ))
            } else {
                Err(
                    "Dial creation submit failed: the backend answer carries no prompt id"
                        .to_string(),
                )
            }
        }
    }
}

/// The stock maker path's STATUS leg for the drain's poll loop (owner ruling
/// 2026-12-10 21:55): queue position first, terminal history states after — read
/// from the backend's own `/queue` + `/history` for the prompt id the row was
/// correlated to. NO registry (it died with the ruling), so `done` carries no name:
/// the runner holds the request's name and attaches the rack law's reference at the
/// terminal report. The vocabulary the drain's terminal words read:
/// `queued`/`running` keep polling, `done`/`failed`/`cancelled` end it.
pub(crate) async fn dial_make_backend_status(
    base_url: String,
    prompt_id: String,
) -> Result<Value, String> {
    let base = crate::validate_base_url(&base_url)?;
    let (_, queue) = send_json(&client()?, &base, "queue", None).await?;
    let (_, history) = send_json(&client()?, &base, &format!("history/{prompt_id}"), None).await?;
    status_from_replies(&queue, &history, &prompt_id)
}

/// The drain's decision over the two replies, split out so the law is testable
/// without a backend. R3 (the refmod sibling's posture, `jobs_refmod.rs:578-597`):
/// a reply that is not the backend's shape refuses honestly instead of indexing
/// into it - a non-object history simply carries no terminal state, and a queue
/// reply missing its arrays (or carrying an entry without an id at index 1)
/// refuses with its own word rather than guessing a state.
fn status_from_replies(queue: &Value, history: &Value, id: &str) -> Result<Value, String> {
    let hist = history.get(id);
    if let Some(f) = hist.and_then(failure) {
        return Ok(f);
    }
    if !["queue_running", "queue_pending"].iter().all(|key| {
        queue
            .get(*key)
            .and_then(Value::as_array)
            .is_some_and(|entries| {
                entries
                    .iter()
                    .all(|entry| entry.get(1).and_then(Value::as_str).is_some())
            })
    }) {
        return Err("Invalid dial make queue reply; the backend's queue answer is not in shape, so the drain cannot read the row's state".into());
    }
    match queued_state(queue, id) {
        Some("running") => Ok(json!({"state": "running"})),
        Some("queued") => Ok(json!({"state": "queued"})),
        // A2 (the refmod sibling's terminal law, `jobs_refmod.rs` history_state):
        // `done` rides the EXPLICIT completed flag alone. An entry the backend
        // recorded an error status on (even without a message) fails, and so does an
        // entry that is neither — the old code trusted the entry's silence, which
        // read a recorded error as `done` and published a dial that may not exist.
        _ => match hist {
            Some(h) if !h.is_null() => {
                if h["status"]["completed"] == true {
                    Ok(json!({"state": "done"}))
                } else {
                    Ok(
                        json!({"state": "failed", "error": "Dial creation finished without a completed status; check the backend log"}),
                    )
                }
            }
            _ => Ok(json!({"state": "queued"})),
        },
    }
}

/// The studio door (owner ruling 2026-12-10 21:55): enqueue the dialmake row
/// through the QUEUE DOOR's one home (`agent_api::routes::queue_enqueue` — the
/// identical path `POST /v1/queue` and `POST /v1/dials` take) and trigger the SAME
/// cycle drain `POST /v1/generate` drives (`agent_api::routes::start_cycle_drain`).
/// NO direct backend POST remains anywhere in the dial path: the maker graph rides
/// the drain, under the cycle's unload leg by construction. The answer's
/// `promptId` is the ROW id — the dialog's status poll reads the row's posture
/// ([`native_dial_make_status`]), keeping the submit-then-poll UX and the locales
/// untouched.
#[tauri::command]
pub async fn native_dial_make_submit(
    engine: tauri::State<'_, crate::install::Engine>,
    request: Value,
    models_dir: Option<String>,
) -> Result<Value, String> {
    // The closed grammar, the stock validator (one home) — before anything lands.
    validate_dial_make_request(&request)?;
    // The studio dialog always carries the models folder; the drain's seat pin needs
    // it, so a missing one refuses here instead of at the drain (the same honest
    // catch-before posture the old direct submit carried).
    if !models_dir.as_deref().is_some_and(|d| !d.trim().is_empty()) {
        return Err(
            "Dial creation needs the models folder: reopen the dialog from the studio".to_string(),
        );
    }
    // The in-app LLM cycle word's enforcement: dial creation is an in-app generation,
    // so with the word ON the chat LLM is freed off the card before it lands. After
    // the refusals above, so a refused submit never unloads for nothing.
    crate::jobs::gate_llm_cycle(Some(&engine)).await;
    // The plane must be bound: the row rides the spool and the cycle. An unbound
    // plane has no queue and no drain — the honest refusal, never a guessed POST.
    let Some(plane) = crate::agent_api::live_plane() else {
        return Err(
            "the agent plane is not bound (settings disabled or boot refused); dial creation rides the queue and the VRAM cycle, so it needs the /v1 plane enabled"
                .to_string(),
        );
    };
    // The mid-cycle wall (owner ruling: a second drain must never start). The API
    // door carries the same wall; the claim inside the drain driver is its backstop.
    let live = plane.cycle_cell().live();
    if live.phase != crate::agent_api::CyclePhase::Idle {
        return Err(format!(
            "a VRAM cycle is live (phase '{}', cycle '{}'); dial creation rides the queue and the VRAM cycle, so it is refused until the cycle answers idle — a second drain must never start",
            crate::agent_api::phase_word(live.phase),
            live.cycle_id.clone().unwrap_or_default(),
        ));
    }
    // The enqueue rides the QUEUE DOOR's one home: the same body grammar, fill and
    // spool append a `mode: "dialmake"` row takes.
    let mut body = serde_json::Map::new();
    body.insert("mode".to_owned(), json!("dialmake"));
    let fields = request
        .as_object()
        .ok_or("Invalid dial make: request is an object")?;
    for (key, value) in fields {
        body.insert(key.clone(), value.clone());
    }
    let answer = crate::agent_api::queue_enqueue(plane, body)
        .await
        .map_err(native_refusal)?;
    // The SAME drain driver POST /v1/generate drives (guard file, the correlation
    // law, the claim, the detached drive). A refusal here leaves the row honestly
    // QUEUED for the next drain - it never strands and it is never posted - so the
    // answer says so instead of pretending the submit failed.
    match crate::agent_api::start_cycle_drain(plane).await {
        Ok(_cycle_id) => Ok(json!({"promptId": answer["id"]})),
        Err(problem) => Ok(json!({
            "promptId": answer["id"],
            "drain": "refused",
            "note": format!(
                "the row is queued; the drain was refused ({problem}) - it rides the next cycle instead of being stranded"
            ),
        })),
    }
}

/// The studio door's status poll (owner ruling 2026-12-10 21:55): the ROW's posture
/// through the one home (`agent_api::results::dial_row_view`) — the same read
/// `GET /v1/dials/{id}` answers. The backend prompt id the old registry keyed on
/// died with it; the ROW id the submit answer carried is the key now. An id that
/// is not a row answers the stock `missing` word, never an error (the honesty law
/// the old registry status carried, kept).
#[tauri::command]
pub async fn native_dial_make_status(prompt_id: String) -> Result<Value, String> {
    let Some(plane) = crate::agent_api::live_plane() else {
        return Ok(json!({"state": "missing"}));
    };
    crate::agent_api::dial_row_view(plane, &prompt_id).map_err(native_refusal)
}

/// The native command surface answers stock human-readable strings, never the API
/// error taxonomy: the closed reason word plus the hint verbatim.
fn native_refusal(error: crate::agent_api::ApiError) -> String {
    // `reason(self)` consumes, so the hint is lifted first (owned) — no borrow
    // across the move.
    let hint = error.hint().map(str::to_owned);
    let reason = error.reason();
    match hint {
        Some(hint) => format!("{reason}: {hint}"),
        None => reason.to_owned(),
    }
}

/// The checkpoints the maker can ride, resolved from the configured models root on disk with the
/// same category map that writes deas-models.yaml. The maker node is model-agnostic; the H3
/// family wall lives at the rack rows that consume dials, not here. Bounded like the refmod
/// scan: 4 levels deep, 512 files, sidecars never match.
///
/// In-process only (A5: the dead `#[tauri::command]` attribute was removed — the
/// function is never registered in the invoke handler, and `&Path` is not an IPC
/// argument shape the handler could serve): the queue door and the unit tests call
/// it directly.
/// The H3-stack membership scan is a PURE DISK fact: what the disk can answer must
/// refuse at the door, not spend a whole unload/restore cycle dying at the drain
/// (the owner principle the dial-file law rides on).
pub(crate) fn dial_make_model_names(root: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    for (category, dir) in crate::settings::model_locations(root) {
        // Owner ruling 2026-12-10: list only the models dial creation actually needs. The H3
        // stack rides the diffusion-model loaders; the "checkpoints" folder is where SDXL-era
        // checkpoints live, which is where illustrious leaked from.
        if !["diffusion_models", "unet"].contains(&category) {
            continue;
        }
        collect_checkpoints(category, &dir, &dir, 0, &mut found);
    }
    found.sort();
    found.dedup();
    found
}

#[tauri::command]
pub async fn native_dial_make_models(
    base_url: String,
    models_dir: Option<String>,
) -> Result<Value, String> {
    crate::validate_base_url(&base_url)?;
    let Some(root) = models_dir
        .filter(|d| !d.trim().is_empty())
        .map(std::path::PathBuf::from)
    else {
        return Ok(json!({"models": []}));
    };
    Ok(json!({"models": dial_make_model_names(&root)}))
}

/// One checkpoint folder, bounded: 4 levels deep and 512 files, so a misconfigured root can
/// never turn a dial-creation click into a walk of the drive.
fn collect_checkpoints(
    category: &str,
    root: &std::path::Path,
    dir: &std::path::Path,
    depth: usize,
    found: &mut Vec<String>,
) {
    if depth > 3 || found.len() >= 512 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_checkpoints(category, root, &path, depth + 1, found);
            continue;
        }
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !["safetensors", "sft", "ckpt", "pt", "pth", "gguf", "bin"].contains(&extension.as_str())
        {
            continue;
        }
        // The single family home answers "is this file H3 stack": nothing invented here.
        if !crate::model_families::detect(category, &path, None)
            .is_some_and(|f| H3_STACK.contains(&f.as_str()))
        {
            continue;
        }
        if let Ok(rel) = path.strip_prefix(root) {
            // The backend's combos list folder-relative paths with on-disk separators;
            // the graph must carry exactly that form or the loader's validation refuses it.
            found.push(rel.to_string_lossy().into_owned());
        }
    }
}

/// The node's own combo choices for a field (required first, then optional), so a bad `folder`
/// is refused at the door instead of dying at the node's write-time check after a cycle.
/// S2 (PRF2-B): the maker node-info read's status law — `Ok(None)` on a success,
/// and otherwise the honest sentence naming the status code the backend answered.
/// A 404/500 body parses as a node-less map and `combo_values` answers an empty
/// list, so without this law a backend read failure reaches the seat pin dressed as
/// a config fact ("not one of the maker's folder options", empty list).
fn options_read_refusal(status: reqwest::StatusCode) -> Option<String> {
    if status.is_success() {
        return None;
    }
    Some(format!(
        "Dial creation submit failed: the backend answered HTTP {} reading the maker's node info (object_info/MAIDialMake); the folder options cannot be listed, so the save seat cannot be pinned",
        status.as_u16()
    ))
}

fn combo_values(nodes: &Value, node: &str, field: &str) -> Result<Vec<String>, String> {
    let Some(info) = nodes.get(node) else {
        return Ok(Vec::new());
    };
    for slot in ["required", "optional"] {
        let Some(schema) = info["input"][slot][field].as_array() else {
            continue;
        };
        let choices = match schema.first().and_then(Value::as_array) {
            Some(choices) => choices,
            None if schema.iter().all(Value::is_string) => schema,
            None if schema.len() >= 2 && schema[1].is_object() => {
                // Tagged form: the comfy_api serializer leads with a type tag ("COMBO")
                // and nests the choices under the payload object's `options`.
                schema[1]["options"].as_array().ok_or_else(|| {
                    format!(
                        "object_info {node}.{field} must be a combo array, got {}",
                        serde_json::to_string(schema).unwrap_or_else(|_| "<unserializable>".into())
                    )
                })?
            }
            None => {
                return Err(format!(
                    "object_info {node}.{field} must be a combo array, got {}",
                    serde_json::to_string(schema).unwrap_or_else(|_| "<unserializable>".into())
                ))
            }
        };
        return choices
            .iter()
            .map(|v| {
                v.as_str().map(str::to_owned).ok_or_else(|| {
                    format!("object_info {node}.{field} contains a non-string choice")
                })
            })
            .collect();
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_root_pins_to_its_combo_option_across_separator_forms() {
        let options = vec![
            "D:\\deas\\private".to_string(),
            "F:\\Comfy Models".to_string(),
        ];
        assert_eq!(
            pick_library_folder(&options, "f:/comfy models/"),
            Some(&"F:\\Comfy Models".to_string())
        );
        assert_eq!(pick_library_folder(&options, "F:\\Nowhere"), None);
    }

    #[test]
    fn the_library_root_pins_to_the_backend_name_form_and_the_tagged_combo_shape() {
        // The owned backend's combo carries folder NAMES with a /loras suffix ...
        let options = vec!["models/loras".to_string(), "Comfy Models/loras".to_string()];
        assert_eq!(
            pick_library_folder(&options, "F:\\Comfy Models"),
            Some(&"Comfy Models/loras".to_string())
        );
        // ... and its serializer leads with a type tag and nests the choices under options.
        let nodes = json!({"MAIDialMake": {"input": {"optional": {"folder": [
            "COMBO", {"advanced": true, "default": "models/loras", "multiselect": false,
                      "options": ["models/loras", "Comfy Models/loras"]}
        ]}}}});
        assert_eq!(
            combo_values(&nodes, "MAIDialMake", "folder").expect("tagged form reads"),
            vec!["models/loras".to_string(), "Comfy Models/loras".to_string()]
        );
    }

    #[test]
    fn name_spaces_are_accepted_and_normalized_to_underscores() {
        assert_eq!(normalize_dial_name("my dial"), "my_dial");
        let ok = json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","name":"my dial","subjects":"a face"});
        assert!(validate_dial_make_request(&ok).is_ok());
        let bad = json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","name":"bad.name","subjects":"a face"});
        assert!(validate_dial_make_request(&bad).is_err());
        // The backend's combos carry on-disk separators; the law must accept that form.
        assert!(validate_dial_make_request(&json!({"model":"MiniMax\\qwen3vl_32b_minimax_h3_bf16.safetensors","pairs":"a ||| b","subjects":"a face"})).is_ok());
    }

    #[test]
    fn saved_dial_references_follow_the_rack_row_word() {
        assert_eq!(
            saved_dial_reference("my dial"),
            Some("dials/my_dial.safetensors".to_string())
        );
        assert_eq!(
            saved_dial_reference("h3_calm"),
            Some("dials/h3_calm.safetensors".to_string())
        );
        // Empty computes without saving: no file, no reference.
        assert_eq!(saved_dial_reference(""), None);
    }

    #[test]
    fn dial_make_request_law_is_minimal_and_named() {
        let ok = json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a still ||| a running","name":"my_dial","subjects":"a face"});
        assert!(validate_dial_make_request(&ok).is_ok());
        assert!(validate_dial_make_request(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"no separator here","subjects":"a face"})).is_err());
        assert!(validate_dial_make_request(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","name":"bad name!","subjects":"a face"})).is_err());
        assert!(validate_dial_make_request(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","grain":1,"subjects":"a face"})).is_err());
        assert!(validate_dial_make_request(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","nuisance_dims":13,"subjects":"a face"})).is_err());
        assert!(validate_dial_make_request(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","folder":"","subjects":"a face"})).is_err());
        assert!(validate_dial_make_request(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","inject":"sideways","subjects":"a face"})).is_err());
        assert!(
            validate_dial_make_request(&json!({"pairs":"a ||| b","subjects":"a face"})).is_err()
        );
        assert!(validate_dial_make_request(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"# only comments ||| x","subjects":"a face"})).is_err());
    }

    /// M1 (PRF2-A): the `subjects` presence law — the maker node requires the key, so
    /// a subjects-less row refuses at the ONE home every caller rides (queue door,
    /// studio door, spool helper, drain backstop) instead of spending a whole cycle
    /// dying at backend validation. Missing, null, non-string and blank all answer
    /// with the one sentence naming the key and the reason; a non-blank string passes.
    #[test]
    fn dial_make_subjects_is_required_non_blank_and_named() {
        let base = json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b"});
        // Missing refuses, naming the key and the reason.
        let err = validate_dial_make_request(&base).unwrap_err();
        assert!(err.contains("subjects is required"), "{err}");
        assert!(
            err.contains("die at backend validation"),
            "the reason rides the sentence: {err}"
        );
        // Null, a number, an array and an object all answer the same law.
        for bad in [json!(null), json!(5), json!([]), json!({})] {
            let mut r = base.clone();
            r["subjects"] = bad.clone();
            assert!(
                validate_dial_make_request(&r).is_err(),
                "{bad} must refuse as the missing key it is"
            );
        }
        // Blank and all-spaces refuse too: the node tolerates an empty string at
        // runtime, but the law requires explicit subjects rather than a degraded
        // no-subject compute.
        for blank in ["", "   ", "\n"] {
            let mut r = base.clone();
            r["subjects"] = json!(blank);
            let err = validate_dial_make_request(&r).unwrap_err();
            assert!(err.contains("subjects is required"), "{blank:?}: {err}");
        }
        // A non-blank string (padded) passes.
        let mut r = base.clone();
        r["subjects"] = json!(" a face ");
        assert!(validate_dial_make_request(&r).is_ok());
    }

    /// S2 (PRF2-B): the node-info read's status law — a non-success answer names the
    /// code; a success carries no refusal.
    #[test]
    fn the_node_info_read_refusal_names_a_non_success_status() {
        assert!(options_read_refusal(reqwest::StatusCode::OK).is_none());
        for (status, code) in [
            (reqwest::StatusCode::NOT_FOUND, "404"),
            (reqwest::StatusCode::INTERNAL_SERVER_ERROR, "500"),
        ] {
            let refusal = options_read_refusal(status).expect("a non-success refuses");
            assert!(refusal.contains(code), "{refusal}");
            assert!(
                refusal.contains("object_info/MAIDialMake"),
                "the sentence names the read: {refusal}"
            );
        }
    }

    #[test]
    fn dial_make_folder_combo_refuses_unknown_roots() {
        let info = json!({"MAIDialMake": {"input": {"optional": {"folder": [["a", "b"], {}]}}}});
        assert_eq!(
            combo_values(&info, "MAIDialMake", "folder").unwrap(),
            ["a", "b"]
        );
        assert!(combo_values(&json!({}), "MAIDialMake", "folder")
            .unwrap()
            .is_empty());
    }

    /// R2: the submit backstop's membership is separator-insensitive exactly like the
    /// queue door's norm (routes.rs) — the backend's combo form (backslashes) meets a
    /// forward-slash request without the model dying AFTER the cycle bought the card.
    /// (A1: the same function answers the rewrite — `Some` ⟺ member.)
    #[test]
    fn membership_is_separator_insensitive_like_the_door_norm() {
        let listed = json!({"models":["MiniMaxH3/h3.safetensors","MiniMaxH3/other.safetensors"]});
        assert!(listed_model_form("MiniMaxH3/h3.safetensors", &listed).is_some());
        assert!(listed_model_form(
            "MiniMaxH3/h3.safetensors",
            &json!({"models":["MiniMaxH3\\h3.safetensors"]})
        )
        .is_some());
        assert!(listed_model_form(
            "MiniMaxH3\\h3.safetensors",
            &json!({"models":["MiniMaxH3/h3.safetensors"]})
        )
        .is_some());
        // A model outside the stack still refuses, on both separator forms.
        assert!(listed_model_form("SDXL/model.safetensors", &listed).is_none());
        assert!(listed_model_form("", &listed).is_none());
        assert!(listed_model_form("x", &json!({})).is_none());
    }

    /// R3: the status leg's decision refuses a malformed reply honestly instead of
    /// indexing into it (the refmod sibling's posture, jobs_refmod.rs:578-597), and
    /// every read is panic-safe: a short queue entry, a non-object history and a
    /// missing id all answer with words, never a panic.
    #[test]
    fn status_legs_refuse_a_malformed_reply_instead_of_indexing_it() {
        let good_queue =
            json!({"queue_running":[[1,"abc",{},[],[]]],"queue_pending":[[2,"def",{},[],[]]]});
        let empty_queue = json!({"queue_running":[],"queue_pending":[]});
        // Terminal states ride the history entry.
        let failed_history = json!({"abc":{"status":{"messages":[["execution_error",{"exception_message":"boom"}]]}}});
        assert_eq!(
            status_from_replies(&empty_queue, &failed_history, "abc").unwrap()["state"],
            "failed"
        );
        // The poll vocabulary keeps its old readings.
        assert_eq!(
            status_from_replies(&good_queue, &json!({}), "abc").unwrap()["state"],
            "running"
        );
        assert_eq!(
            status_from_replies(&good_queue, &json!({}), "def").unwrap()["state"],
            "queued"
        );
        assert_eq!(
            status_from_replies(
                &empty_queue,
                &json!({"abc":{"status":{"completed":true}}}),
                "abc"
            )
            .unwrap()["state"],
            "done"
        );
        // A reply that is not the backend's shape refuses with its own word ...
        let err = status_from_replies(
            &json!({"error":"backend exploded"}),
            &json!({"error":"x"}),
            "abc",
        )
        .unwrap_err();
        assert!(err.contains("Invalid dial make queue reply"), "{err}");
        // ... and so does a queue entry with no id at index 1 (the old walk indexed it).
        let err = status_from_replies(
            &json!({"queue_running":[[1]],"queue_pending":[]}),
            &json!({}),
            "abc",
        )
        .unwrap_err();
        assert!(err.contains("Invalid dial make queue reply"), "{err}");
        // A non-object history simply carries no terminal state; no panic.
        assert_eq!(
            status_from_replies(&empty_queue, &json!("oops"), "abc").unwrap()["state"],
            "queued"
        );
        // queued_state itself is panic-safe on a malformed entry.
        assert_eq!(
            queued_state(&json!({"queue_running":[[1]],"queue_pending":[]}), "abc"),
            None
        );
    }

    /// R4: refusing beats dropping — a client folder that differs from the pin refuses
    /// by name; the same folder in the same spelling family passes.
    #[test]
    fn a_client_folder_that_differs_from_the_pin_refuses_instead_of_being_dropped() {
        folder_pin_law("Comfy Models/loras", "Comfy Models/loras").expect("the pin itself passes");
        // The same folder in the same spelling family passes ...
        folder_pin_law("comfy models\\loras/", "Comfy Models/loras")
            .expect("case/slash forms pass");
        folder_pin_law("D:\\deas\\private", "d:/deas/private").expect("separator forms pass");
        // ... a differing folder refuses by name (the sentence rides the drain verbatim).
        let err = folder_pin_law("models/loras", "Comfy Models/loras").unwrap_err();
        assert!(
            err.contains("is not the pinned save folder 'Comfy Models/loras'"),
            "{err}"
        );
        assert!(err.contains("send that folder or none"), "{err}");
    }

    /// A1: the submit wall's membership AND the graph's spelling share one home — the
    /// forward-slash submission is rewritten to the LISTED combo form BEFORE the graph
    /// sees it (the graph must carry the backend's own spelling or the loader's
    /// validation refuses it), while the membership tolerance itself is unchanged.
    #[test]
    fn the_forward_slash_spelling_is_rewritten_to_the_listed_combo_form() {
        let listed = json!({"models":["MiniMaxH3\\h3.safetensors"]});
        // membership stays separator-insensitive (the R2 tolerance, pinned above) ...
        assert!(listed_model_form("MiniMaxH3/h3.safetensors", &listed).is_some());
        // ... and the rewrite carries the LISTED form, verbatim, into the graph.
        let form = listed_model_form("MiniMaxH3/h3.safetensors", &listed)
            .expect("the entry matched under the norm");
        assert_eq!(form, "MiniMaxH3\\h3.safetensors");
        let graph = dial_make_graph(
            &json!(form),
            &json!("MiniMax/enc.safetensors"),
            &json!({"pairs":"a ||| b"}),
        );
        assert_eq!(
            graph["UN"]["inputs"]["unet_name"],
            json!("MiniMaxH3\\h3.safetensors"),
            "the graph carries exactly the listed combo spelling"
        );
        // No listed match answers None — the submit wall refuses with its own word.
        assert_eq!(listed_model_form("SDXL/model.safetensors", &listed), None);
    }

    /// A2: the terminal-word law — a history entry counts `done` ONLY through the
    /// explicit completed flag; an error-status entry without a message fails, and so
    /// does an entry that is neither (the refmod sibling's posture: trust the
    /// completion flag, not the entry's silence).
    #[test]
    fn status_done_requires_the_explicit_completed_flag() {
        let empty_queue = json!({"queue_running":[],"queue_pending":[]});
        // completed == true -> done (the only door to done).
        assert_eq!(
            status_from_replies(
                &empty_queue,
                &json!({"abc":{"status":{"completed":true}}}),
                "abc"
            )
            .unwrap()["state"],
            "done"
        );
        // error status WITHOUT a message -> failed, not done ...
        let answer = status_from_replies(
            &empty_queue,
            &json!({"abc":{"status":{"status_str":"error"}}}),
            "abc",
        )
        .unwrap();
        assert_eq!(answer["state"], "failed");
        assert!(
            answer["error"]
                .as_str()
                .is_some_and(|e| e.contains("without a completed status")),
            "{answer}"
        );
        // ... an entry that is neither completed nor error fails with the same word ...
        assert_eq!(
            status_from_replies(
                &empty_queue,
                &json!({"abc":{"status":{"completed":false,"status_str":"success"}}}),
                "abc"
            )
            .unwrap()["state"],
            "failed"
        );
        // ... and so does an entry carrying no status at all.
        assert_eq!(
            status_from_replies(&empty_queue, &json!({"abc":{}}), "abc").unwrap()["state"],
            "failed"
        );
        // A non-object history entry carries no terminal state (R3, unchanged).
        assert_eq!(
            status_from_replies(&empty_queue, &json!("oops"), "abc").unwrap()["state"],
            "queued"
        );
    }

    /// B1: `name` and `inject` carry the string-or-absent law `folder` carries — a
    /// non-string refuses at the door, naming the key and the expected type; the
    /// string forms and the null-as-absent forms still pass. (`subjects` left this
    /// loop for its own presence law, M1: null there is the missing key.)
    #[test]
    fn a_non_string_name_or_inject_refuses_at_the_door() {
        let ok = json!({
            "model":"MiniMaxH3/h3.safetensors",
            "pairs":"a ||| b",
            "name":"d",
            "inject":"post_refiner (hook)",
            "subjects":"a face"
        });
        assert!(validate_dial_make_request(&ok).is_ok());
        for (key, bad) in [
            ("name", json!(5)),
            ("name", json!(true)),
            ("name", json!([])),
            ("inject", json!(5)),
            ("inject", json!({})),
            ("inject", json!(true)),
        ] {
            let mut r =
                json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","subjects":"a face"});
            r[key] = bad.clone();
            let err = validate_dial_make_request(&r).unwrap_err();
            assert!(
                err.contains(&format!("{key} must be a string or absent")),
                "{key} {bad}: {err}"
            );
        }
        // Null still rides the folder law: null = absent for the maker. (Null
        // `subjects` answers the M1 presence law instead — the missing key itself.)
        assert!(validate_dial_make_request(&json!({
            "model":"MiniMaxH3/h3.safetensors",
            "pairs":"a ||| b",
            "name":null,
            "inject":null,
            "subjects":"a face"
        }))
        .is_ok());
        assert!(validate_dial_make_request(&json!({
            "model":"MiniMaxH3/h3.safetensors",
            "pairs":"a ||| b",
            "subjects":null
        }))
        .is_err());
    }

    /// R5: the clip walk sorts BEFORE the 64 cap is applied, so the walk is
    /// deterministic no matter what order the filesystem's readdir answers (the old
    /// walk tested the cap against readdir order and could skip the encoder's folder).
    #[test]
    fn the_clip_walk_is_sorted_before_the_cap_so_it_is_deterministic() {
        let tmp = tempfile::tempdir().unwrap();
        let clip = tmp.path().join("clip");
        std::fs::create_dir_all(&clip).unwrap();
        // 70 top-level files: over the cap on their own.
        for n in 0..70u32 {
            std::fs::write(clip.join(format!("file_{n:03}.safetensors")), b"x").unwrap();
        }
        // ... and a subfolder whose own files join only when the cap leaves room.
        let sub = clip.join("MiniMax");
        std::fs::create_dir_all(&sub).unwrap();
        for n in 0..5u32 {
            std::fs::write(sub.join(format!("enc_{n}.safetensors")), b"x").unwrap();
        }
        let first = clip_entries(&clip).unwrap();
        let second = clip_entries(&clip).unwrap();
        assert_eq!(
            first, second,
            "the walk is deterministic regardless of readdir order"
        );
        assert_eq!(first.len(), 64, "the cap bounds the walk");
        assert!(
            first.windows(2).all(|w| w[0] <= w[1]),
            "entries stay sorted"
        );
        // With room under the cap, the subfolder's files join in sorted order.
        let small = tempfile::tempdir().unwrap();
        let clip2 = small.path().join("clip");
        std::fs::create_dir_all(clip2.join("MiniMax")).unwrap();
        std::fs::write(clip2.join("a.safetensors"), b"x").unwrap();
        std::fs::write(clip2.join("MiniMax").join("b.safetensors"), b"x").unwrap();
        std::fs::write(clip2.join("MiniMax").join("c.safetensors"), b"x").unwrap();
        let names: Vec<String> = clip_entries(&clip2)
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.safetensors", "b.safetensors", "c.safetensors"]);
    }

    #[test]
    fn dial_make_graph_feeds_clip_and_model_to_the_maker() {
        let g = compile_dial_make(&json!({"model":"MiniMaxH3/h3.safetensors","pairs":"a ||| b","name":"d","subjects":"s"}), None).unwrap_err();
        assert!(
            g.contains("models folder"),
            "missing models folder must be refused before any cycle: {g}"
        );
        let graph = dial_make_graph(
            &json!("Minimax/h3.safetensors"),
            &json!("MiniMax/qwen3vl_32b_minimax_h3_bf16.safetensors"),
            &json!({"pairs":"a ||| b","name":"d","subjects":"s"}),
        );
        assert_eq!(graph["UN"]["class_type"], "UNETLoader");
        // The advanced inputs the API path must carry explicitly (installed schema defaults).
        assert_eq!(
            graph["MK"]["inputs"]["inject"],
            json!("post_refiner (hook)")
        );
        assert_eq!(graph["MK"]["inputs"]["debias"], json!(true));
        assert_eq!(graph["MK"]["inputs"]["nuisance_dims"], json!(3));
        assert_eq!(graph["CL"]["class_type"], "CLIPLoader");
        assert_eq!(graph["CL"]["inputs"]["type"], "minimax");
        assert_eq!(graph["MK"]["inputs"]["model"], json!(["UN", 0]));
        assert_eq!(graph["MK"]["inputs"]["clip"], json!(["CL", 0]));
        // The checkpoint loader is the retired shape: pin its absence, not its presence.
        assert_ne!(graph["CL"]["class_type"], json!("CheckpointLoaderSimple"));
        assert_eq!(graph["MK"]["class_type"], json!("MAIDialMake"));
        assert_eq!(graph["MK"]["inputs"]["name"], json!("d"));
        assert_eq!(graph["MK"]["inputs"]["subjects"], json!("s"));
        // A request that sets an advanced input wins over the schema default.
        let overridden = dial_make_graph(
            &json!("M/h3.safetensors"),
            &json!("c"),
            &json!({"pairs":"a ||| b","inject":"pre_refiner (LoRA file)"}),
        );
        assert_eq!(
            overridden["MK"]["inputs"]["inject"],
            json!("pre_refiner (LoRA file)")
        );
    }
}
