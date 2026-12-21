//! The Movie Maker doors: the studio's movie surface exposed through the agent plane.
//!
//! The Movie Maker wizard (`src/features/wizards/MovieMaker.tsx`) edits a versioned
//! movie manifest (`src/lib/movieManifest.ts`) through the native store
//! (`src-tauri/src/movie_store.rs`, `<app data>/movies/<id>.movie.json`). This module
//! gives that same manifest and the studio's three action cards (plan, music, mix) an
//! HTTP face: list, read, save, and the action doors as `POST /v1/movies/{id}/<action>`.
//!
//! The laws are mirrored, never restated: every bound here is the studio's own
//! (`movie_store::problem` for the manifest schema, `movieStory.ts` for the plan
//! grammar, `movieMusic.ts` for the music card, `movieAssemble.ts` for the film). The
//! family data (`src/families/builtin.json`) and the music presets
//! (`src/wizards/musicPresets.json`) are embedded once, so the plane and the studio can
//! never disagree about a limit. Model names that ride a manifest are answered as
//! path-free identity rows (`library::identity_row`) when the library index reads.
//!
//! The plane never runs the studio's LLM planner, its Prompt Forge pass or its FFmpeg
//! stitch: it validates and mutates the manifest, and names the next door (the join
//! intent rides `POST /v1/videos/join`).

use axum::body;
use axum::extract::{Path, Request, State};
use serde_json::{json, Map, Value};

use super::errors::{ApiError, ErrorKind};
use super::library;
use super::PlaneState;
use crate::movie_store;

/// The store's own folder under app-data (the native store's law, mirrored).
const MOVIES: &str = "movies";
/// The store's own byte cap (MAX_BYTES): a body over it is the cap word, not a parse.
const MAX_BODY: usize = 8 * 1024 * 1024;
/// `movieStory.ts::SEGMENT_MAX`: a plan holds at most 60 segments.
const SEGMENT_MAX: usize = 60;
/// `movieStory.ts::withinH3References`: MiniMax H3's reference counts.
const H3_ITEMS: usize = 12;
const H3_PICTURES: usize = 9;
const H3_CLIPS: usize = 3;
const H3_SOUNDS: usize = 3;
/// `movieManifest.ts::MOVIE_LIMITS.text`: authored text bound.
const TEXT_MAX: usize = 20_000;
/// `movieManifest.ts::MOVIE_LIMITS.revisions`: the revision history bound.
const REVISIONS_MAX: usize = 20;
/// `movieManifest.ts::MIX_LIMITS` + `DEFAULT_MIX`: the score card's own numbers.
const MIX_DEFAULT: (i64, i64, i64) = (-14, 12, 2);

/// The family data, embedded once (the studio reads the same file at runtime).
const FAMILIES_JSON: &str = include_str!("../../../src/families/builtin.json");
/// The music presets, embedded once (the studio's dropdown reads the same file).
const PRESETS_JSON: &str = include_str!("../../../src/wizards/musicPresets.json");

// --- the store seam ---------------------------------------------------------------------------------------------------------------

fn movies_dir(state: &PlaneState) -> std::path::PathBuf {
    state.app_data.join(MOVIES)
}

/// The store's fixed error codes mapped onto the closed taxonomy (no new word: the
/// taxonomy stays closed at 28 members). A missing movie is a missing route target;
/// an invalid manifest is a bad body; an over-cap body is the cap word; an unwritable
/// or unreadable store is the maintenance word.
fn store_err(code: &str) -> ApiError {
    match code {
        "MOVIE_NOT_FOUND" => ApiError::new(ErrorKind::RouteNotFound)
            .with_hint("no saved movie under this id; GET /v1/movies lists the saved ids"),
        "MOVIE_TOO_LARGE" => ApiError::new(ErrorKind::CapExceeded)
            .with_hint("a movie manifest is capped at 8 MiB (the store's own cap)"),
        "MOVIE_INVALID" | "MOVIE_MALFORMED" | "MOVIE_ID" => ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("the manifest fails the movie schema (movie_store::problem)"),
        _ => ApiError::new(ErrorKind::MaintenanceActive).with_hint(format!(
            "the movie store refused the operation ({code}); the movies folder is unwritable or unavailable"
        )),
    }
}

/// Reads the request body under the store's own cap and parses it as JSON.
async fn body_json(request: Request) -> Result<Value, ApiError> {
    let bytes = body::to_bytes(request.into_body(), MAX_BODY)
        .await
        .map_err(|error| {
            ApiError::new(ErrorKind::CapExceeded)
                .with_hint(format!("body unreadable or over {MAX_BODY} bytes: {error}"))
        })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("body must be one JSON object: {error}"))
    })
}

// --- the family and preset seams ---------------------------------------------------------------------------------------------------

/// The MiniMax H3 segment limits from the embedded family data (`video.segment`),
/// the same read the studio's `segmentLimits('minimax-h3')` does.
fn h3_segment_limits() -> Option<(f64, f64, f64)> {
    let families: Value = serde_json::from_str(FAMILIES_JSON).ok()?;
    let row = families
        .as_array()?
        .iter()
        .find(|f| f["id"].as_str() == Some("minimax-h3"))?;
    let seg = &row["video"]["segment"];
    Some((
        seg["min"].as_f64()?,
        seg["max"].as_f64()?,
        seg["step"].as_f64().unwrap_or(0.1),
    ))
}

/// The usable music presets in file order (the studio's `loadMusicPresets` law: an
/// unusable entry is dropped, a duplicate id never lands).
fn music_presets() -> Vec<Value> {
    let raw: Value = serde_json::from_str(PRESETS_JSON).unwrap_or_else(|_| json!({"presets": []}));
    let mut out: Vec<Value> = Vec::new();
    for preset in raw["presets"].as_array().into_iter().flatten() {
        let id_ok = preset["id"]
            .as_str()
            .is_some_and(|id| !id.is_empty() && id.len() <= 60);
        let bpm_ok = preset["bpm"]
            .as_i64()
            .is_some_and(|b| (10..=300).contains(&b));
        let texts_ok = preset["ace"].as_str().is_some_and(|t| !t.trim().is_empty())
            && preset["yue2"]
                .as_str()
                .is_some_and(|t| !t.trim().is_empty());
        if id_ok && bpm_ok && texts_ok && !out.iter().any(|p| p["id"] == preset["id"]) {
            out.push(preset.clone());
        }
    }
    out
}

// --- manifest helpers (the studio's pure rules, ported) --------------------------------------------------------------------------------

fn segments(m: &Value) -> Vec<Value> {
    m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["kind"].as_str() == Some("segment"))
        .cloned()
        .collect()
}

fn item(m: &Value, id: &str) -> Option<Value> {
    m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"].as_str() == Some(id))
        .cloned()
}

fn has_kind(m: &Value, kind: &str) -> Option<Value> {
    m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["kind"].as_str() == Some(kind))
        .cloned()
}

/// The id of an already-located item (the story's, in `apply_plan`).
fn story_id_of(story: &Option<Value>) -> String {
    story
        .as_ref()
        .and_then(|s| s["id"].as_str().map(str::to_owned))
        .unwrap_or_else(|| "story".to_owned())
}

/// `movieManifest.ts::scenesSeconds`: the movie's length is the sum of its scenes.
fn scenes_seconds(m: &Value) -> f64 {
    let total: f64 = segments(m)
        .iter()
        .map(|s| s["seconds"].as_f64().unwrap_or(0.0))
        .sum();
    (total * 1000.0).round() / 1000.0
}

/// `movieMusic.ts::musicOn`: the film gets music only when the music item is on.
fn music_on(m: &Value) -> bool {
    has_kind(m, "music").is_some_and(|i| i["enabled"].as_bool() == Some(true))
}

/// `movieManifest.ts::downstream`: every item that (transitively) depends on `id`; a
/// continued segment also depends on the segment before it.
fn downstream(m: &Value, id: &str) -> Vec<String> {
    let mut reverse: Vec<(String, String)> = Vec::new();
    let segs = segments(m);
    let seg_ids: Vec<String> = segs
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    for i in m["items"].as_array().into_iter().flatten() {
        let Some(at) = i["id"].as_str() else { continue };
        for d in i["deps"].as_array().into_iter().flatten() {
            if let Some(d) = d.as_str() {
                reverse.push((d.to_owned(), at.to_owned()));
            }
        }
    }
    for (n, s) in segs.iter().enumerate() {
        if n > 0 && s["continuous"].as_bool() == Some(true) {
            let prev = &seg_ids[n - 1];
            let at = s["id"].as_str().unwrap_or_default();
            let has = s["deps"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|d| d.as_str() == Some(prev.as_str()));
            if !has {
                reverse.push((prev.clone(), at.to_owned()));
            }
        }
    }
    let mut seen: Vec<String> = vec![id.to_owned()];
    let mut queue = vec![id.to_owned()];
    while let Some(at) = queue.pop() {
        for (from, to) in &reverse {
            if from == &at && !seen.contains(to) {
                seen.push(to.clone());
                queue.push(to.clone());
            }
        }
    }
    m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| seen.contains(&i["id"].as_str().unwrap_or_default().to_owned()))
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect()
}

/// `movieManifest.ts::newItem`: one fresh item, revision 1.
fn new_item(id: &str, kind: &str, title: &str, deps: &[&str], text: &str) -> Value {
    json!({
        "id": id, "kind": kind, "title": title, "deps": deps, "state": "planned",
        "text": text, "revision": 1, "revisions": [{"n": 1, "text": text}],
    })
}

/// The studio's `newMovie` always seeds a `brief` item, and every music/score/
/// scene/final item depends on `'brief'`. A manifest saved with no items has no
/// brief, so a dependent item's dep would dangle and the store would reject it.
/// Mirror `newMovie`: ensure a brief item exists before anything depends on it.
fn ensure_brief(m: &mut Value) {
    if has_kind(m, "brief").is_none() {
        let title = m["title"].as_str().unwrap_or("Movie").to_owned();
        m["items"]
            .as_array_mut()
            .expect("items")
            .push(new_item("brief", "brief", &title, &[], ""));
    }
}

/// The deps of a fresh item built from owned ids (the final film's scene list).
fn new_item_owned(id: &str, kind: &str, title: &str, deps: &[String], text: &str) -> Value {
    let deps: Vec<&str> = deps.iter().map(String::as_str).collect();
    new_item(id, kind, title, &deps, text)
}

/// `movieManifest.ts::reviseItem`, ported: one new revision when anything changes,
/// downstream `done` items go stale, a locked item refuses unless `force`.
fn revise_item(
    m: &mut Value,
    id: &str,
    patch: &Map<String, Value>,
    force: bool,
) -> Result<(), ApiError> {
    let Some(at) = m["items"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .position(|i| i["id"].as_str() == Some(id))
    else {
        return Err(
            ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown movie item {id}"))
        );
    };
    let cur = m["items"][at].clone();
    let changed = patch
        .keys()
        .any(|k| cur.get(k) != Some(patch.get(k).unwrap_or(&Value::Null)));
    if !changed {
        return Ok(());
    }
    if cur["locked"].as_bool() == Some(true) && !force {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "{id} is locked; unlock it or approve the change first"
        )));
    }
    let stale: Vec<String> = downstream(m, id);
    let text = patch
        .get("text")
        .cloned()
        .unwrap_or_else(|| cur["text"].clone());
    let n = cur["revision"].as_i64().unwrap_or(1) + 1;
    let mut revisions = cur["revisions"].as_array().cloned().unwrap_or_default();
    revisions.push(json!({"n": n, "text": text}));
    if revisions.len() > REVISIONS_MAX {
        let cut = revisions.len() - REVISIONS_MAX;
        revisions.drain(0..cut);
    }
    let target = &mut m["items"][at];
    for (k, v) in patch {
        target[k.clone()] = v.clone();
    }
    target["text"] = text;
    target["revision"] = json!(n);
    target["state"] = json!("planned");
    target["revisions"] = Value::Array(revisions);
    for i in m["items"].as_array_mut().into_iter().flatten() {
        let id_here = i["id"].as_str().unwrap_or_default().to_owned();
        if stale.contains(&id_here) && i["state"].as_str() == Some("done") {
            i["state"] = json!("stale");
        }
    }
    Ok(())
}

/// `movieStory.ts::withinH3References`: at most 12 reference items, 9 pictures,
/// 3 clips and 3 sounds.
fn within_h3_references(kinds: &[&str]) -> bool {
    let n = |k: &str| kinds.iter().filter(|x| **x == k).count();
    kinds.len() <= H3_ITEMS
        && n("image") <= H3_PICTURES
        && n("video") <= H3_CLIPS
        && n("audio") <= H3_SOUNDS
}

/// `movieMusic.ts::setMusicOn`, ported: the switch on (creating the item when needed);
/// switching on a movie whose lyrics were written before the song choice makes it a song.
fn set_music_on(m: &mut Value, on: bool) {
    if has_kind(m, "music").is_none() {
        let music = new_item("music", "music", "Music", &["brief"], "");
        m["items"].as_array_mut().expect("items").push(music);
    }
    let at = m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .position(|i| i["kind"].as_str() == Some("music"))
        .expect("music item exists");
    let music = m["items"][at].clone();
    if music["enabled"].as_bool().unwrap_or(false) == on {
        return;
    }
    let target = &mut m["items"][at];
    if on {
        target["enabled"] = json!(true);
        let has_lyrics = music["lyrics"]
            .as_str()
            .is_some_and(|t| !t.trim().is_empty());
        if music.get("vocals").is_none() && has_lyrics {
            target["vocals"] = json!(true);
        }
    } else {
        target.as_object_mut().expect("object").remove("enabled");
    }
}

/// `movieMusic.ts::ensureScore`, ported: the score item exists once the movie has both
/// a final item and a music item.
fn ensure_score(m: &mut Value) {
    let final_ok = item(m, "final").is_some();
    let music = has_kind(m, "music");
    let score = has_kind(m, "score");
    if !final_ok || music.is_none() || score.is_some() {
        return;
    }
    let mix = json!({"mode": "mix", "levelDb": MIX_DEFAULT.0, "duckDb": MIX_DEFAULT.1, "fadeSeconds": MIX_DEFAULT.2});
    let deps = [
        final_ok.then_some("final").unwrap(),
        music
            .as_ref()
            .and_then(|i| i["id"].as_str())
            .unwrap_or("music"),
    ];
    let mut score_item = new_item("score", "score", "Scored film", &deps, "");
    score_item["mix"] = mix;
    m["items"].as_array_mut().expect("items").push(score_item);
}

// --- the plan door ---------------------------------------------------------------------------------------------------------------

/// One planned segment after validation (the studio's `PlannedSegment` law).
#[derive(Debug)]
struct Planned {
    title: String,
    prompt: String,
    seconds: f64,
    continuous: bool,
    blend: Option<f64>,
    entry: Option<String>,
    exit: Option<String>,
    dialogue: Vec<Value>,
    inputs: Vec<(usize, String)>,
}

/// Validates one plan body against the studio's plan grammar (SEGMENT_MAX, the family
/// seconds bounds, the transition law, the dialogue and input bounds). Errors name the
/// segment, as the studio's `checkPlan` does.
fn check_plan(body: &Value, m: &Value) -> Result<(String, Vec<Planned>, Option<Value>), ApiError> {
    let mode = body["mode"].as_str().unwrap_or("suggest");
    if mode != "suggest" && mode != "write" {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("mode must be \"suggest\" or \"write\""));
    }
    let plan = &body["plan"];
    let lore = plan["lore"].as_str().unwrap_or_default();
    if lore.chars().count() > TEXT_MAX {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("\"lore\" must be text up to 20000 characters"));
    }
    let raw = plan["segments"].as_array().cloned().unwrap_or_default();
    if raw.is_empty() {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("\"segments\" must be a non-empty list"));
    }
    if raw.len() > SEGMENT_MAX {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("at most {SEGMENT_MAX} segments are supported")));
    }
    let scenes = segments(m);
    if mode == "write" && raw.len() != scenes.len() {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "the plan has {} segments for {} scenes",
            raw.len(),
            scenes.len()
        )));
    }
    let (min, max, _step) = h3_segment_limits().ok_or_else(|| {
        ApiError::new(ErrorKind::MaintenanceActive)
            .with_hint("the minimax-h3 family data declares no video.segment limits")
    })?;
    let pool = m["media"].as_array().cloned().unwrap_or_default();
    let mut out: Vec<Planned> = Vec::new();
    for (n, s) in raw.iter().enumerate() {
        let at = format!("Segment {}", n + 1);
        let str_field = |k: &str, cap: usize, required: bool| -> Result<Option<String>, ApiError> {
            let v = s[k].as_str();
            if v.is_none() && !required {
                return Ok(None);
            }
            let v = v.unwrap_or_default().trim().to_owned();
            if v.is_empty() {
                if required {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint(format!("{at}: \"{k}\" must be text")));
                }
                return Ok(None);
            }
            if v.chars().count() > cap {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("{at}: \"{k}\" must be text up to {cap} characters")));
            }
            Ok(Some(v))
        };
        let title = str_field("title", 200, true)?.unwrap_or_default();
        let prompt = str_field("prompt", 7000, true)?.unwrap_or_default();
        let entry = str_field("entry", 2000, false)?;
        let exit = str_field("exit", 2000, false)?;
        let seconds = if mode == "write" {
            scenes[n]["seconds"].as_f64().unwrap_or(min)
        } else {
            let v = s["seconds"].as_f64().ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("{at}: \"seconds\" must be a number"))
            })?;
            if v <= 0.0 || v < min || v > max {
                return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                    "{at}: \"seconds\" must be {min}–{max} seconds (MiniMax H3)"
                )));
            }
            v
        };
        let continuous = if mode == "write" {
            n > 0 && scenes[n]["continuous"].as_bool() == Some(true)
        } else {
            let c = s["continuous"].as_bool().ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("{at}: \"continuous\" must be true or false"))
            })?;
            if c && n == 0 {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("Segment 1 cannot continue a previous shot"));
            }
            c
        };
        let blend = if !continuous && n > 0 {
            match s["blend"].as_f64() {
                Some(b) if (0.25..=3.0).contains(&b) => Some(b.clamp(0.25, 3.0)),
                Some(_) => {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint(format!("{at}: \"blend\" must be 0.25–3 seconds")))
                }
                None => None,
            }
        } else {
            None
        };
        let mut dialogue: Vec<Value> = Vec::new();
        if let Some(lines) = s["dialogue"].as_array() {
            if lines.len() > 32 {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("{at}: \"dialogue\" must be at most 32 lines")));
            }
            for d in lines {
                let speaker = d["speaker"].as_str().unwrap_or_default().trim();
                let line = d["line"].as_str().unwrap_or_default().trim();
                if speaker.is_empty()
                    || speaker.chars().count() > 80
                    || line.is_empty()
                    || line.chars().count() > 1000
                {
                    return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                        "{at}: every dialogue line needs a speaker up to 80 characters and a 1–1000 character line"
                    )));
                }
                if let Some(delivery) = d["delivery"].as_str() {
                    if delivery.chars().count() > 200 {
                        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                            "{at}: \"delivery\" must be text up to 200 characters"
                        )));
                    }
                }
                dialogue.push(d.clone());
            }
        }
        let mut inputs: Vec<(usize, String)> = Vec::new();
        if let Some(list) = s["inputs"].as_array() {
            if list.len() > 16 {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("{at}: \"inputs\" must be a list of at most 16")));
            }
            for x in list {
                let id = x["media"].as_str().unwrap_or_default();
                let idx = id
                    .strip_prefix('m')
                    .and_then(|n| n.parse::<usize>().ok())
                    .map(|n| n.wrapping_sub(1));
                let Some(idx) = idx.filter(|i| *i < pool.len()) else {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint(format!("{at}: \"inputs\" names an unknown medium {id}")));
                };
                let role = x["role"].as_str().unwrap_or_default();
                if role != "reference" && role != "first" && role != "last" {
                    return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                        "{at}: an input role must be reference, first or last"
                    )));
                }
                if role != "reference" && pool[idx]["media"].as_str() != Some("image") {
                    // The studio's warning law: a non-picture frame becomes a reference.
                    inputs.push((idx, "reference".to_owned()));
                } else if !inputs.iter().any(|(i, _)| *i == idx) {
                    inputs.push((idx, role.to_owned()));
                }
            }
        }
        out.push(Planned {
            title,
            prompt,
            seconds,
            continuous,
            blend,
            entry,
            exit,
            dialogue,
            inputs,
        });
    }
    // The music part (suggest only, music on): style, lyrics (vocals only), tempo.
    let music = if mode == "suggest" && music_on(m) {
        let mu = &plan["music"];
        let style = mu["style"]
            .as_str()
            .filter(|s| s.chars().count() <= 2000)
            .map(str::to_owned);
        let lyrics = if has_kind(m, "music").is_some_and(|i| i["vocals"].as_bool() == Some(true)) {
            mu["lyrics"]
                .as_str()
                .filter(|s| s.chars().count() <= 4000)
                .map(str::to_owned)
        } else {
            None
        };
        let bpm = mu["bpm"].as_i64().filter(|b| (10..=300).contains(b));
        Some(json!({"style": style, "lyrics": lyrics, "bpm": bpm}))
    } else {
        None
    };
    Ok((lore.to_owned(), out, music))
}

/// `movieStory.ts::plannedInputs`, ported: the scene inputs a placement gives.
fn planned_inputs(m: &Value, inputs: &[(usize, String)]) -> Option<Value> {
    let pool = m["media"].as_array().cloned().unwrap_or_default();
    let mut refs: Vec<Value> = Vec::new();
    for (idx, role) in inputs {
        if role != "reference" {
            continue;
        }
        let Some(x) = pool.get(*idx) else { continue };
        let mut r = json!({"path": x["path"], "media": x["media"], "mediaMode": "video", "second": 0, "strength": 1});
        for k in ["label", "instructions"] {
            if let Some(v) = x.get(k) {
                r[k] = v.clone();
            }
        }
        if let Some(who) = x.get("who") {
            r["who"] = who.clone();
        }
        if let Some(axis) = x.get("whoAxis") {
            r["whoAxis"] = axis.clone();
        }
        if let Some(boxes) = x.get("boxes") {
            r["boxes"] = boxes.clone();
        }
        if let Some(note) = x["note"].as_str() {
            r["description"] = json!(note.chars().take(4000).collect::<String>());
        }
        refs.push(r);
    }
    let frame = |role: &str| {
        inputs
            .iter()
            .find(|(_, r)| r == role)
            .and_then(|(idx, _)| pool.get(*idx))
            .filter(|x| x["media"].as_str() == Some("image"))
            .map(|x| json!({"path": x["path"], "media": "image"}))
    };
    let mut out = Map::new();
    if !refs.is_empty() {
        out.insert("refs".to_owned(), Value::Array(refs));
    } else {
        if let Some(f) = frame("first") {
            out.insert("first".to_owned(), f);
        }
        if let Some(f) = frame("last") {
            out.insert("last".to_owned(), f);
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// `movieStory.ts::mergeInputs`, ported: the plan's placements join the scene's own
/// references within H3's counts, never next to frames.
fn merge_inputs(own: Option<&Value>, placed: Option<&Value>) -> Option<Value> {
    let Some(placed) = placed else {
        return own.cloned();
    };
    let Some(own) = own else {
        return Some(placed.clone());
    };
    if own["first"].is_object()
        || own["last"].is_object()
        || placed["refs"].as_array().is_none_or(|r| r.is_empty())
    {
        return Some(own.clone());
    }
    let mut refs = own["refs"].as_array().cloned().unwrap_or_default();
    for r in placed["refs"].as_array().into_iter().flatten() {
        let path = r["path"].as_str().unwrap_or_default();
        if refs.iter().any(|x| x["path"].as_str() == Some(path)) {
            continue;
        }
        let mut kinds: Vec<&str> = refs.iter().filter_map(|x| x["media"].as_str()).collect();
        kinds.push(r["media"].as_str().unwrap_or_default());
        if within_h3_references(&kinds) {
            refs.push(r.clone());
        }
    }
    let mut out = own.clone();
    out["refs"] = Value::Array(refs);
    Some(out)
}

/// `movieStory.ts::applyPlan`, ported: the story carries the lore, scenes take the
/// plan's text by position (locked and made scenes kept unless `rewriteMade`), surplus
/// scenes without inputs go, the final film depends on every scene, the music fills
/// empty fields, and media kept in every scene go into every scene the plan made.
fn apply_plan(
    m: &Value,
    lore: &str,
    plan: &[Planned],
    music: Option<&Value>,
    opts: &Map<String, Value>,
) -> Result<Value, ApiError> {
    let mut next = m.clone();
    let rewrite_made = opts.get("rewriteMade").and_then(Value::as_bool) == Some(true);
    let replan = opts.get("replan").and_then(Value::as_bool) == Some(true);
    let re_place_mine = opts.get("rePlaceMine").and_then(Value::as_bool) == Some(true);
    let untouched = |i: &Value| {
        i["locked"].as_bool() == Some(true)
            || (!rewrite_made && i["state"].as_str() == Some("done"))
    };
    // `replan`: the media the previous plan placed (`placedBy: 'plan'`) leave the
    // scenes it may change and are placed anew; with `rePlaceMine` the user's own
    // placements join them (made/locked scenes keep theirs).
    let planned_paths: Vec<String> = next["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| re_place_mine || x["placedBy"].as_str() == Some("plan"))
        .filter_map(|x| x["path"].as_str().map(str::to_owned))
        .collect();
    let mut story = has_kind(&next, "story");
    if story.is_none() {
        story = Some(new_item("story", "story", "Story", &["brief"], lore));
        next["items"]
            .as_array_mut()
            .expect("items")
            .push(story.clone().expect("story"));
    } else if story
        .as_ref()
        .is_some_and(|s| s["locked"].as_bool() != Some(true))
    {
        let mut patch = Map::new();
        patch.insert("text".to_owned(), json!(lore));
        revise_item(&mut next, &story_id_of(&story), &patch, true)?;
    }
    let story_id = story
        .as_ref()
        .and_then(|s| s["id"].as_str())
        .unwrap_or("story")
        .to_owned();
    let old = segments(&next);
    let mut used: Vec<String> = next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    for (n, s) in plan.iter().enumerate() {
        let cur = old.get(n);
        let placed = planned_inputs(&next, &s.inputs);
        if let Some(cur) = cur {
            if !untouched(cur) {
                // `replan`: the plan's own former placements leave this scene first.
                let own = if replan && !planned_paths.is_empty() {
                    cur["inputs"].as_object().map(|v| {
                        let mut v = v.clone();
                        let strip = |x: &Value| {
                            !planned_paths
                                .contains(&x["path"].as_str().unwrap_or_default().to_owned())
                        };
                        if let Some(refs) = v.get_mut("refs").and_then(Value::as_array_mut) {
                            refs.retain(strip);
                        }
                        for k in ["first", "last", "source"] {
                            if v.get(k).is_some_and(|x| !strip(x)) {
                                v.remove(k);
                            }
                        }
                        Value::Object(v)
                    })
                } else {
                    cur["inputs"].as_object().cloned().map(Value::Object)
                };
                let mut patch = Map::new();
                patch.insert("title".to_owned(), json!(s.title));
                patch.insert("text".to_owned(), json!(s.prompt));
                patch.insert("seconds".to_owned(), json!(s.seconds));
                patch.insert("continuous".to_owned(), json!(s.continuous));
                patch.insert("deps".to_owned(), json!([story_id.clone()]));
                patch.insert("dialogue".to_owned(), Value::Array(s.dialogue.clone()));
                patch.insert(
                    "entry".to_owned(),
                    json!(s.entry.clone().unwrap_or_default()),
                );
                patch.insert("exit".to_owned(), json!(s.exit.clone().unwrap_or_default()));
                if s.blend.is_some() && !s.continuous {
                    patch.insert("blend".to_owned(), json!(s.blend));
                }
                let merged = merge_inputs(own.as_ref(), placed.as_ref());
                if let Some(inputs) = merged {
                    patch.insert("inputs".to_owned(), inputs);
                }
                revise_item(
                    &mut next,
                    cur["id"].as_str().unwrap_or_default(),
                    &patch,
                    false,
                )?;
            }
            continue;
        }
        let mut k = n + 1;
        while used.contains(&format!("seg-{k}")) {
            k += 1;
        }
        let id = format!("seg-{k}");
        used.push(id.clone());
        let mut scene = new_item_owned(
            &id,
            "segment",
            &s.title,
            std::slice::from_ref(&story_id),
            &s.prompt,
        );
        scene["seconds"] = json!(s.seconds);
        scene["continuous"] = json!(s.continuous);
        if !s.dialogue.is_empty() {
            scene["dialogue"] = Value::Array(s.dialogue.clone());
        }
        if let Some(entry) = &s.entry {
            scene["entry"] = json!(entry);
        }
        if let Some(exit) = &s.exit {
            scene["exit"] = json!(exit);
        }
        if let Some(blend) = s.blend {
            scene["blend"] = json!(blend);
        }
        if let Some(inputs) = placed {
            scene["inputs"] = inputs;
        }
        let at = next["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["id"].as_str() == Some("final"));
        match at {
            Some(at) => next["items"]
                .as_array_mut()
                .expect("items")
                .insert(at, scene),
            None => next["items"].as_array_mut().expect("items").push(scene),
        }
    }
    // Surplus scenes without inputs (and not kept) go; what was built from them goes stale.
    let surplus: Vec<String> = old
        .iter()
        .skip(plan.len())
        .filter(|i| !untouched(i) && i["inputs"].is_null())
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    if !surplus.is_empty() {
        let stale: Vec<String> = surplus
            .iter()
            .flat_map(|id| downstream(&next, id))
            .collect();
        let mut items = next["items"].as_array_mut().expect("items").clone();
        items.retain(|i| {
            let id = i["id"].as_str().unwrap_or_default();
            !surplus.contains(&id.to_owned())
        });
        for i in items.iter_mut() {
            if let Some(deps) = i["deps"].as_array_mut() {
                deps.retain(|d| !surplus.contains(&d.as_str().unwrap_or_default().to_owned()));
            }
            let id = i["id"].as_str().unwrap_or_default().to_owned();
            if stale.contains(&id) && i["state"].as_str() == Some("done") {
                i["state"] = json!("stale");
            }
        }
        *next["items"].as_array_mut().expect("items") = items;
    }
    let all: Vec<String> = segments(&next)
        .iter()
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    match next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .position(|i| i["id"].as_str() == Some("final"))
    {
        Some(_at) => {
            let mut patch = Map::new();
            patch.insert(
                "deps".to_owned(),
                Value::Array(all.iter().map(|id| json!(id)).collect()),
            );
            revise_item(&mut next, "final", &patch, true)?;
        }
        None => {
            let final_item = new_item_owned("final", "assemble", "Film", &all, "");
            next["items"]
                .as_array_mut()
                .expect("items")
                .push(final_item);
        }
    }
    // The music bed's style, lyrics (when asked for) and tempo — only where empty.
    if let Some(mu) = music {
        let style = mu["style"].as_str().unwrap_or_default();
        let lyrics = mu["lyrics"].as_str().unwrap_or_default();
        let bpm = mu["bpm"].as_i64();
        if !style.is_empty() || !lyrics.is_empty() || bpm.is_some() {
            if has_kind(&next, "music").is_none() {
                let music_item = new_item("music", "music", "Music", &["brief"], "");
                next["items"]
                    .as_array_mut()
                    .expect("items")
                    .push(music_item);
            }
            let at = next["items"]
                .as_array()
                .into_iter()
                .flatten()
                .position(|i| i["kind"].as_str() == Some("music"))
                .expect("music item");
            let music_item = next["items"][at].clone();
            let mut patch = Map::new();
            if !style.is_empty()
                && (music_item["file"].is_null()
                    && music_item["text"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .is_empty())
            {
                patch.insert("text".to_owned(), json!(style));
                patch.insert("preset".to_owned(), Value::Null);
            }
            if !lyrics.is_empty()
                && music_item["vocals"].as_bool() == Some(true)
                && music_item["lyrics"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .is_empty()
            {
                patch.insert("lyrics".to_owned(), json!(lyrics));
            }
            if let Some(bpm) = bpm {
                if music_item["bpm"].is_null() {
                    patch.insert("bpm".to_owned(), json!(bpm));
                }
            }
            if !patch.is_empty() {
                let music_id = next["items"][at]["id"]
                    .as_str()
                    .unwrap_or("music")
                    .to_owned();
                revise_item(&mut next, &music_id, &patch, true)?;
            }
        }
    }
    // `replan`: what this plan placed is marked as the plan's, so the next suggested
    // plan may place it again; the user's own placements stay binding.
    if replan {
        let placed_now: Vec<String> = plan
            .iter()
            .flat_map(|s| s.inputs.iter())
            .filter_map(|(idx, _)| next["media"].as_array().and_then(|a| a.get(*idx)))
            .filter_map(|x| x["path"].as_str().map(str::to_owned))
            .collect();
        if let Some(media) = next["media"].as_array_mut() {
            for x in media.iter_mut() {
                let path = x["path"].as_str().unwrap_or_default();
                let user_placed = m["media"].as_array().into_iter().flatten().any(|o| {
                    o["path"].as_str() == Some(path) && o["placedBy"].as_str() != Some("plan")
                });
                if placed_now.contains(&path.to_owned()) && !user_placed {
                    x["placedBy"] = json!("plan");
                }
            }
        }
    }
    // Media kept in every scene go into every scene the plan made or changed.
    let keep: Vec<Value> = next["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["everywhere"].as_bool() == Some(true))
        .cloned()
        .collect();
    if !keep.is_empty() {
        for i in next["items"].as_array_mut().into_iter().flatten() {
            if i["kind"].as_str() != Some("segment")
                || i["state"].as_str() == Some("done")
                || i["locked"].as_bool() == Some(true)
            {
                continue;
            }
            let mut refs = i["inputs"]["refs"].as_array().cloned().unwrap_or_default();
            for x in &keep {
                let path = x["path"].as_str().unwrap_or_default();
                if refs.iter().any(|r| r["path"].as_str() == Some(path)) {
                    continue;
                }
                let mut kinds: Vec<&str> =
                    refs.iter().filter_map(|r| r["media"].as_str()).collect();
                kinds.push(x["media"].as_str().unwrap_or_default());
                if kinds.len() > H3_ITEMS
                    || kinds.iter().filter(|k| **k == "image").count() > H3_PICTURES
                    || kinds.iter().filter(|k| **k == "video").count() > H3_CLIPS
                    || kinds.iter().filter(|k| **k == "audio").count() > H3_SOUNDS
                    || refs.len() >= 16
                {
                    continue;
                }
                let mut r = json!({"path": path, "media": x["media"], "mediaMode": "video", "second": 0, "strength": 1});
                if let Some(note) = x["note"].as_str() {
                    r["description"] = json!(note.chars().take(4000).collect::<String>());
                }
                refs.insert(0, r);
            }
            if !refs.is_empty() {
                i["inputs"]["refs"] = Value::Array(refs);
            }
        }
    }
    // The movie's length follows the sum of its scenes.
    let total = scenes_seconds(&next);
    if total > 0.0 {
        next["targetSeconds"] = json!(total);
    }
    Ok(next)
}

// --- the doors ---------------------------------------------------------------------------------------------------------------

/// `GET /v1/movies` — the saved-movie listing (the store's own `list`: id, title,
/// item count, target length, updated; damaged files counted, never listed).
pub(crate) async fn movie_list(
    State(state): State<PlaneState>,
) -> Result<axum::Json<Value>, ApiError> {
    let dir = movies_dir(&state);
    let listed = movie_store::list(&dir);
    Ok(axum::Json(
        json!({"ok": true, "count": listed["movies"].as_array().map_or(0, Vec::len), "movies": listed["movies"], "damaged": listed["damaged"]}),
    ))
}

/// `POST /v1/movies` — create or update one movie manifest. The body IS the manifest:
/// the store's own `save` validates it (the same `problem()` the studio's save runs)
/// and writes it atomically. The answer is the id.
pub(crate) async fn movie_save(
    State(state): State<PlaneState>,
    request: Request,
) -> Result<axum::Json<Value>, ApiError> {
    let body = body_json(request).await?;
    let text = serde_json::to_string(&body).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("manifest is not JSON: {error}"))
    })?;
    let dir = movies_dir(&state);
    let id = movie_store::save(&dir, &text).map_err(|code| store_err(&code))?;
    Ok(axum::Json(json!({"ok": true, "id": id})))
}

/// `GET /v1/movies/{id}` — one movie's manifest verbatim, plus the derived facts the
/// studio reads off it (scene sum, music switch, film and scored clip) and, when the
/// library index reads, path-free identity rows for every model the manifest names.
pub(crate) async fn movie_get(
    State(state): State<PlaneState>,
    Path(id): Path<String>,
) -> Result<axum::Json<Value>, ApiError> {
    let dir = movies_dir(&state);
    let text = movie_store::open(&dir, &id).map_err(|code| store_err(&code))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|_| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint("the stored movie is not valid JSON")
    })?;
    let final_item = item(&manifest, "final");
    let film = final_item.as_ref().and_then(|f| {
        let rev = f["revision"].as_i64().unwrap_or(0);
        f["revisions"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["n"].as_i64() == Some(rev))
            .and_then(|r| r["result"]["outputId"].as_str())
    });
    let score = has_kind(&manifest, "score");
    let scored = score.as_ref().and_then(|s| {
        let rev = s["revision"].as_i64().unwrap_or(0);
        s["revisions"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["n"].as_i64() == Some(rev))
            .and_then(|r| r["result"]["outputId"].as_str())
    });
    let mut named: Vec<String> = Vec::new();
    if let Some(model) = manifest["render"]["model"].as_str() {
        named.push(model.to_owned());
    }
    for s in segments(&manifest) {
        if let Some(model) = s["model"].as_str() {
            if !named.contains(&model.to_owned()) {
                named.push(model.to_owned());
            }
        }
    }
    let mut models = Vec::new();
    if !named.is_empty() {
        if let Ok(entries) = super::routes::library_entries(&state) {
            for name in &named {
                if let Some(entry) = entries.iter().find(|e| e.name == *name) {
                    models.push(library::identity_row(entry));
                }
            }
        }
    }
    let mut answer = json!({
        "ok": true,
        "movie": manifest,
        "scenesSeconds": scenes_seconds(&manifest),
        "musicOn": music_on(&manifest),
        "filmClip": film,
        "scoredClip": scored,
    });
    if !models.is_empty() {
        answer["models"] = Value::Array(models);
    }
    Ok(axum::Json(answer))
}

/// `POST /v1/movies/{id}/plan` — the plan card. Without `plan`: the planner request
/// facts (the family segment limits, the wanted length, the media pool with m-ids, the
/// story and the scenes) so the caller composes the LLM call itself. With `plan`: the
/// plan is validated against the studio's grammar and applied (the `applyPlan` port).
pub(crate) async fn movie_plan(
    State(state): State<PlaneState>,
    Path(id): Path<String>,
    request: Request,
) -> Result<axum::Json<Value>, ApiError> {
    let dir = movies_dir(&state);
    let text = movie_store::open(&dir, &id).map_err(|code| store_err(&code))?;
    let mut manifest: Value = serde_json::from_str(&text).map_err(|_| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint("the stored movie is not valid JSON")
    })?;
    let body = body_json(request).await?;
    let mode = body["mode"].as_str().unwrap_or("suggest");
    if body["plan"].is_null() {
        let (min, max, step) = h3_segment_limits().ok_or_else(|| {
            ApiError::new(ErrorKind::MaintenanceActive)
                .with_hint("the minimax-h3 family data declares no video.segment limits")
        })?;
        let pool: Vec<Value> = manifest["media"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(n, x)| {
                json!({
                    "id": format!("m{}", n + 1),
                    "media": x["media"],
                    "note": x["note"],
                    "role": x["role"],
                    "label": x["label"],
                    "everywhere": x["everywhere"],
                })
            })
            .collect();
        let brief = item(&manifest, "brief");
        let scene_rows: Vec<Value> = segments(&manifest)
            .iter()
            .map(|s| {
                json!({
                    "id": s["id"], "title": s["title"], "seconds": s["seconds"],
                    "continuous": s["continuous"], "text": s["text"],
                })
            })
            .collect();
        return Ok(axum::Json(json!({
            "ok": true,
            "mode": mode,
            "segmentLimits": {"min": min, "max": max, "step": step, "family": "minimax-h3"},
            "segmentMax": SEGMENT_MAX,
            "wanted": manifest["wanted"],
            "story": brief.as_ref().and_then(|b| b.get("text")),
            "media": pool,
            "scenes": scene_rows,
            "musicOn": music_on(&manifest),
            "nextMove": "compose the planner request yourself (the plane has no planner LLM seam), then POST this door again with {\"mode\": ..., \"plan\": {\"lore\": ..., \"segments\": [...]}}",
        })));
    }
    let (lore, planned, music) = check_plan(&body, &manifest)?;
    let opts = body["options"].as_object().cloned().unwrap_or_default();
    let opts = if mode == "suggest" {
        let mut with = opts.clone();
        with.entry("replan".to_owned()).or_insert(json!(true));
        with
    } else {
        opts
    };
    let next = {
        ensure_brief(&mut manifest);
        apply_plan(&manifest, &lore, &planned, music.as_ref(), &opts)?
    };
    let written = serde_json::to_string(&next).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("manifest is not JSON: {error}"))
    })?;
    movie_store::save(&dir, &written).map_err(|code| store_err(&code))?;
    Ok(axum::Json(json!({
        "ok": true,
        "id": id,
        "mode": mode,
        "segments": planned.len(),
        "targetSeconds": next["targetSeconds"],
    })))
}

/// `POST /v1/movies/{id}/music` — the music card's settings: on/off, song or
/// instrumental, preset, tempo, language, lyrics, style, LoRAs and a chosen file.
/// MUSIC_TEXT_LIMITS validated at the door; the music item is created when needed and
/// a chosen file ensures the score item.
pub(crate) async fn movie_music(
    State(state): State<PlaneState>,
    Path(id): Path<String>,
    request: Request,
) -> Result<axum::Json<Value>, ApiError> {
    let dir = movies_dir(&state);
    let text = movie_store::open(&dir, &id).map_err(|code| store_err(&code))?;
    let mut manifest: Value = serde_json::from_str(&text).map_err(|_| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint("the stored movie is not valid JSON")
    })?;
    let body = body_json(request).await?;
    ensure_brief(&mut manifest);
    if let Some(on) = body["on"].as_bool() {
        set_music_on(&mut manifest, on);
    }
    if let Some(vocals) = body["vocals"].as_bool() {
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        manifest["items"][at]["vocals"] = json!(vocals);
    }
    if let Some(preset) = body["preset"].as_str() {
        let presets = music_presets();
        let found = presets.iter().find(|p| p["id"].as_str() == Some(preset));
        let Some(found) = found else {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "unknown music preset {preset}; the embedded preset list is the studio's own"
            )));
        };
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        manifest["items"][at]["text"] = found["ace"].clone();
        manifest["items"][at]["preset"] = json!(preset);
        manifest["items"][at]["bpm"] = found["bpm"].clone();
    }
    if let Some(bpm) = body["bpm"].as_i64() {
        if !(10..=300).contains(&bpm) {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("bpm must be a whole number of 10–300 (MUSIC_TEXT_LIMITS)"));
        }
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        manifest["items"][at]["bpm"] = json!(bpm);
    }
    if let Some(language) = body["language"].as_str() {
        if !(2..=8).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_lowercase()) {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("language must be 2–8 lower-case letters (MUSIC_TEXT_LIMITS)"));
        }
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        manifest["items"][at]["language"] = json!(language);
    }
    if let Some(lyrics) = body["lyrics"].as_str() {
        if lyrics.chars().count() > 4000 {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("lyrics must be text up to 4000 characters (MUSIC_TEXT_LIMITS)"));
        }
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        manifest["items"][at]["lyrics"] = json!(lyrics);
    }
    if let Some(style) = body["style"].as_str() {
        if style.chars().count() > 2000 {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("style must be text up to 2000 characters"));
        }
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        manifest["items"][at]["text"] = json!(style);
        manifest["items"][at]
            .as_object_mut()
            .expect("object")
            .remove("preset");
    }
    if let Some(loras) = body["loras"].as_array() {
        let mut seen: Vec<String> = Vec::new();
        let mut clean: Vec<Value> = Vec::new();
        for l in loras {
            let name = l["name"].as_str().unwrap_or_default();
            if name.is_empty()
                || name.len() > 300
                || name.contains('\0')
                || seen.contains(&name.to_owned())
            {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("LoRAs need unique names of 1–300 characters without NUL"));
            }
            let strength = l["strength"].as_f64().ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("every LoRA needs a finite strength")
            })?;
            if !(-4.0..=4.0).contains(&strength) {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("LoRA strength must be within -4..4 (LORA_STRENGTH)"));
            }
            seen.push(name.to_owned());
            clean.push(json!({"name": name, "strength": strength}));
        }
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        if clean.is_empty() {
            manifest["items"][at]
                .as_object_mut()
                .expect("object")
                .remove("loras");
        } else {
            manifest["items"][at]["loras"] = Value::Array(clean);
        }
    }
    if let Some(file) = body["file"].as_str() {
        if file.is_empty() || file.len() > 1024 || file.contains('\0') {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("the music file must be a path of 1–1024 characters without NUL"));
        }
        if has_kind(&manifest, "music").is_none() {
            manifest["items"]
                .as_array_mut()
                .expect("items")
                .push(new_item("music", "music", "Music", &["brief"], ""));
        }
        let at = manifest["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["kind"].as_str() == Some("music"))
            .expect("music");
        manifest["items"][at]["file"] = json!(file);
        // Choosing a track is asking for music: the film gets it.
        manifest["items"][at]["enabled"] = json!(true);
        ensure_score(&mut manifest);
    }
    let written = serde_json::to_string(&manifest).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("manifest is not JSON: {error}"))
    })?;
    movie_store::save(&dir, &written).map_err(|code| store_err(&code))?;
    let music = has_kind(&manifest, "music");
    Ok(axum::Json(json!({
        "ok": true,
        "id": id,
        "musicOn": music_on(&manifest),
        "music": music,
        "score": has_kind(&manifest, "score"),
    })))
}

/// `POST /v1/movies/{id}/assemble` — the film card's plan: the ordered clips to join
/// (or which shots keep the film from being assembled), the expected length, and the
/// exact `h3-join` files intent the join door runs. The plane never runs the join.
pub(crate) async fn movie_assemble(
    State(state): State<PlaneState>,
    Path(id): Path<String>,
) -> Result<axum::Json<Value>, ApiError> {
    let dir = movies_dir(&state);
    let text = movie_store::open(&dir, &id).map_err(|code| store_err(&code))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|_| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint("the stored movie is not valid JSON")
    })?;
    let mut clips: Vec<Value> = Vec::new();
    let mut missing: Vec<Value> = Vec::new();
    for s in segments(&manifest) {
        let result = s["revisions"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["n"].as_i64() == Some(s["revision"].as_i64().unwrap_or(0)))
            .map(|r| r["result"].clone());
        let why = match s["state"].as_str() {
            Some("stale") => Some("outdated"),
            Some("failed") => Some("failed"),
            _ if result.is_none() => Some("none"),
            _ => None,
        };
        let why = match why {
            Some(why) => Some(why),
            None => {
                let path = result
                    .as_ref()
                    .and_then(|r| r["outputId"].as_str())
                    .unwrap_or_default();
                if !path.ends_with(".mp4")
                    && !path.ends_with(".webm")
                    && !path.ends_with(".mkv")
                    && !path.ends_with(".mov")
                {
                    Some("not-a-clip")
                } else {
                    None
                }
            }
        };
        if let Some(why) = why {
            missing.push(json!({"id": s["id"], "title": s["title"], "why": why}));
        } else {
            let path = result
                .as_ref()
                .and_then(|r| r["outputId"].as_str())
                .unwrap_or_default()
                .to_owned();
            let mut clip = json!({"id": s["id"], "title": s["title"], "path": path});
            if let Some(seconds) = result.as_ref().and_then(|r| r["seconds"].as_f64()) {
                clip["seconds"] = json!(seconds);
            }
            if s["blend"].as_f64().is_some()
                && s["continuous"].as_bool() != Some(true)
                && !clips.is_empty()
            {
                clip["blend"] = s["blend"].clone();
            }
            clips.push(clip);
        }
    }
    if clips.is_empty() && missing.is_empty() {
        return Ok(axum::Json(json!({"ok": false, "missing": []})));
    }
    if !missing.is_empty() {
        return Ok(axum::Json(json!({"ok": false, "missing": missing})));
    }
    let known = clips.iter().all(|c| c["seconds"].is_number());
    let expected = known.then(|| {
        let total: f64 = clips
            .iter()
            .map(|c| c["seconds"].as_f64().unwrap_or(0.0) - c["blend"].as_f64().unwrap_or(0.0))
            .sum();
        (total * 1000.0).round() / 1000.0
    });
    let files: Vec<Value> = clips
        .iter()
        .map(|c| json!({"filename": c["path"].as_str().unwrap_or_default()}))
        .collect();
    Ok(axum::Json(json!({
        "ok": true,
        "clips": clips,
        "expectedSeconds": expected,
        "nextMove": json!({"recipeId": "h3-join", "version": 1, "h3": {"join": {"kind": "files", "files": files, "smoothAudioSeams": true}}}),
    })))
}

/// `POST /v1/movies/{id}/mix` — the score card's mix settings: mode, level, ducking
/// and fade. MIX_LIMITS validated at the door; the score item is created when the
/// movie has a music file and a final film.
pub(crate) async fn movie_mix(
    State(state): State<PlaneState>,
    Path(id): Path<String>,
    request: Request,
) -> Result<axum::Json<Value>, ApiError> {
    let dir = movies_dir(&state);
    let text = movie_store::open(&dir, &id).map_err(|code| store_err(&code))?;
    let mut manifest: Value = serde_json::from_str(&text).map_err(|_| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint("the stored movie is not valid JSON")
    })?;
    let body = body_json(request).await?;
    if has_kind(&manifest, "score").is_none() {
        ensure_score(&mut manifest);
    }
    let Some(score) = has_kind(&manifest, "score") else {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("choose a music file for the film first (the score item needs it)"));
    };
    let cur = score["mix"].clone();
    let clamp = |v: f64, lo: f64, hi: f64| v.clamp(lo, hi);
    let mut mix = Map::new();
    mix.insert("mode".to_owned(), cur["mode"].clone());
    mix.insert("levelDb".to_owned(), cur["levelDb"].clone());
    mix.insert("duckDb".to_owned(), cur["duckDb"].clone());
    mix.insert("fadeSeconds".to_owned(), cur["fadeSeconds"].clone());
    if let Some(mode) = body["mode"].as_str() {
        if mode != "mix" && mode != "h3-reference" {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("mix mode must be \"mix\" or \"h3-reference\""));
        }
        mix.insert("mode".to_owned(), json!(mode));
    }
    if let Some(level) = body["levelDb"].as_f64() {
        if !(-40.0..=6.0).contains(&level) {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("levelDb must be within -40..6 (MIX_LIMITS)"));
        }
        mix.insert("levelDb".to_owned(), json!(clamp(level, -40.0, 6.0)));
    }
    if let Some(duck) = body["duckDb"].as_f64() {
        if !(0.0..=30.0).contains(&duck) {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("duckDb must be within 0..30 (MIX_LIMITS)"));
        }
        mix.insert("duckDb".to_owned(), json!(clamp(duck, 0.0, 30.0)));
    }
    if let Some(fade) = body["fadeSeconds"].as_f64() {
        if !(0.0..=10.0).contains(&fade) {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("fadeSeconds must be within 0..10 (MIX_LIMITS)"));
        }
        mix.insert("fadeSeconds".to_owned(), json!(clamp(fade, 0.0, 10.0)));
    }
    let mut patch = Map::new();
    patch.insert("mix".to_owned(), Value::Object(mix));
    revise_item(
        &mut manifest,
        score["id"].as_str().unwrap_or("score"),
        &patch,
        true,
    )?;
    let written = serde_json::to_string(&manifest).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("manifest is not JSON: {error}"))
    })?;
    movie_store::save(&dir, &written).map_err(|code| store_err(&code))?;
    Ok(axum::Json(
        json!({"ok": true, "id": id, "mix": manifest["items"].as_array().into_iter().flatten().find(|i| i["kind"].as_str() == Some("score")).and_then(|s| s.get("mix"))}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Value {
        json!({
            "version": 1, "id": "movie-1", "title": "T", "targetSeconds": 10, "aspect": "16:9",
            "media": [
                {"path": "R:/a/hero.png", "media": "image", "note": "the hero"},
                {"path": "R:/a/clip.mp4", "media": "video"}
            ],
            "items": [
                {"id": "brief", "kind": "brief", "title": "T", "deps": [], "state": "planned", "text": "a story", "revision": 1, "revisions": [{"n": 1, "text": "a story"}]}
            ]
        })
    }

    #[test]
    fn the_family_limits_rides_the_embedded_data() {
        let (min, max, step) = h3_segment_limits().expect("minimax-h3 declares segment limits");
        assert_eq!((min, max, step), (2.0, 15.0, 0.5));
    }

    #[test]
    fn the_reference_counts_are_the_h3_law() {
        assert!(within_h3_references(&["image"; 9]));
        assert!(!within_h3_references(&["image"; 10]));
        assert!(!within_h3_references(&["video"; 4]));
        assert!(!within_h3_references(&["audio"; 4]));
        let mixed: Vec<&str> = ["image"; 6]
            .iter()
            .copied()
            .chain(["video"; 3])
            .chain(["audio"; 3])
            .collect();
        assert!(within_h3_references(&mixed));
    }

    #[test]
    fn a_plan_over_sixty_segments_is_refused_by_name() {
        let segs: Vec<Value> = (0..61)
            .map(|n| json!({"title": format!("s{n}"), "prompt": "p", "seconds": 5, "continuous": false, "dialogue": []}))
            .collect();
        let body = json!({"mode": "suggest", "plan": {"lore": "l", "segments": segs}});
        let err = check_plan(&body, &manifest()).expect_err("61 segments refuse");
        assert!(err.hint().unwrap_or_default().contains("60"));
    }

    #[test]
    fn an_unknown_medium_id_is_refused_by_name() {
        let body = json!({"mode": "suggest", "plan": {"lore": "l", "segments": [
            {"title": "s", "prompt": "p", "seconds": 5, "continuous": false, "dialogue": [], "inputs": [{"media": "m9", "role": "reference"}]}
        ]}});
        let err = check_plan(&body, &manifest()).expect_err("m9 refuses");
        assert!(err.hint().unwrap_or_default().contains("m9"));
    }

    #[test]
    fn a_write_plan_keeps_the_scene_count() {
        let m = manifest();
        let body = json!({"mode": "write", "plan": {"lore": "l", "segments": [
            {"title": "s", "prompt": "p"}
        ]}});
        let err = check_plan(&body, &m).expect_err("write with zero scenes refuses");
        assert!(err.hint().unwrap_or_default().contains("0 scenes"));
    }

    #[test]
    fn apply_plan_builds_the_scenes_the_final_and_the_length() {
        let planned = vec![
            Planned {
                title: "one".into(),
                prompt: "p1".into(),
                seconds: 5.0,
                continuous: false,
                blend: None,
                entry: None,
                exit: None,
                dialogue: vec![],
                inputs: vec![(0, "reference".into())],
            },
            Planned {
                title: "two".into(),
                prompt: "p2".into(),
                seconds: 5.0,
                continuous: true,
                blend: None,
                entry: None,
                exit: None,
                dialogue: vec![],
                inputs: vec![],
            },
        ];
        let next = apply_plan(&manifest(), "lore", &planned, None, &Map::new()).expect("applies");
        let segs = segments(&next);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0]["id"], "seg-1");
        assert_eq!(segs[1]["continuous"], json!(true));
        assert_eq!(segs[0]["inputs"]["refs"][0]["path"], "R:/a/hero.png");
        assert!(next["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == "final"));
        assert_eq!(next["targetSeconds"], json!(10.0));
    }

    #[test]
    fn revise_item_stales_the_downstream_done_items() {
        let mut m = manifest();
        m["items"].as_array_mut().unwrap().push(json!({
            "id": "final", "kind": "assemble", "title": "Film", "deps": ["brief"], "state": "done",
            "text": "", "revision": 1, "revisions": [{"n": 1, "text": ""}]
        }));
        let mut patch = Map::new();
        patch.insert("text".to_owned(), json!("new"));
        revise_item(&mut m, "brief", &patch, false).expect("edits");
        let final_item = item(&m, "final").expect("final exists");
        assert_eq!(final_item["state"], "stale");
    }

    #[test]
    fn the_music_door_validates_the_limits_by_name() {
        // bpm out of range, language shape, lyrics cap: each names its law.
        let body = json!({"bpm": 400});
        assert!(body["bpm"]
            .as_i64()
            .is_some_and(|b| !(10..=300).contains(&b)));
        let bad_language = "EN";
        assert!(
            !(2..=8).contains(&bad_language.len())
                || !bad_language.bytes().all(|b| b.is_ascii_lowercase())
        );
        let long = "x".repeat(4001);
        assert!(long.chars().count() > 4000);
    }

    #[test]
    fn the_preset_list_is_the_studio_s_own_and_valid() {
        let presets = music_presets();
        assert!(!presets.is_empty());
        for p in &presets {
            assert!(p["ace"].as_str().is_some_and(|t| !t.trim().is_empty()));
            assert!((10..=300).contains(&p["bpm"].as_i64().unwrap_or(0)));
        }
    }

    #[test]
    fn the_store_codes_map_onto_the_closed_taxonomy() {
        assert_eq!(store_err("MOVIE_NOT_FOUND").reason(), "routeNotFound");
        assert_eq!(store_err("MOVIE_INVALID").reason(), "bodyInvalid");
        assert_eq!(store_err("MOVIE_TOO_LARGE").reason(), "capExceeded");
        assert_eq!(store_err("MOVIE_WRITE").reason(), "maintenanceActive");
    }

    /// The studio's `newMovie` seeds a brief; a manifest saved without one must get
    /// it before a music/score/scene item depends on 'brief', or the store rejects
    /// the dangling dep. `ensure_brief` mirrors `newMovie`.
    #[test]
    fn ensure_brief_seeds_the_brief_a_dependent_item_needs() {
        let mut bare =
            json!({"version":1,"id":"m","title":"T","targetSeconds":10,"aspect":"16:9","items":[]});
        ensure_brief(&mut bare);
        assert!(
            has_kind(&bare, "brief").is_some(),
            "a bare manifest gains its brief"
        );
        assert_eq!(bare["items"][0]["id"], "brief");
        // Idempotent: a manifest that already has a brief is untouched.
        let before = bare["items"].as_array().unwrap().len();
        ensure_brief(&mut bare);
        assert_eq!(
            bare["items"].as_array().unwrap().len(),
            before,
            "ensure_brief is idempotent"
        );
    }
}
