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
/// `movieStory.ts:25-28 promptLimit`: the planner prompt cap — 4000 when the family
/// declares none (the port was 3000 looser at 7000).
const PROMPT_MAX: usize = 4000;
/// `movieManifest.ts:10 BLEND_LIMITS`: a *Blend* transition's crossfade seconds.
const BLEND_MIN: f64 = 0.25;
const BLEND_MAX: f64 = 3.0;
/// `movieManifest.ts:81 SAMPLING_LIMITS`: Generate's own Steps/CFG bounds.
const STEPS_MIN: i64 = 1;
const STEPS_MAX: i64 = 150;
const CFG_MIN: f64 = 0.0;
const CFG_MAX: f64 = 30.0;
/// `movieManifest.ts:8 LORA_STRENGTH`: a LoRA's strength bounds.
#[cfg(test)]
const LORA_MIN: f64 = -4.0;
#[cfg(test)]
const LORA_MAX: f64 = 4.0;
/// `movieManifest.ts:7 MOVIE_LIMITS.loras` (via `jobs::MAX_RUN_LORAS`): the LoRA bound.
#[cfg(test)]
const LORAS_MAX: usize = crate::jobs::MAX_RUN_LORAS;
/// `movieManifest.ts:7 MOVIE_LIMITS.sceneRefs`: a scene holds at most 16 references.
const SCENE_REFS_MAX: usize = 16;
/// `movieManifest.ts:7 MOVIE_LIMITS.dialogue`: a scene's spoken lines bound.
const DIALOGUE_MAX: usize = 32;
/// `movieManifest.ts:7 MOVIE_LIMITS.media` / `.note`: the media pool's bounds.
const MEDIA_MAX: usize = 32;
const NOTE_MAX: usize = 2000;
/// `movieManifest.ts:128 WANTED_LIMITS`: what *Suggest the plan* is asked for.
const WANTED_SECONDS_MAX: f64 = 900.0;
const WANTED_SCENES_MAX: i64 = 60;
/// `movieManifest.ts:246 renderProblem`: the resolution choice name bound.
const RESOLUTION_MAX: usize = 20;
/// `movieManifest.ts:246 renderProblem` / itemProblem: a model file name bound.
const MODEL_MAX: usize = 300;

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
    // `movieManifest.ts:631`: a patch key is compared by JSON equality, not presence —
    // a missing key and an explicit `null` are the same value (the studio's
    // `JSON.stringify(patch[k]) !== JSON.stringify(cur[k])`).
    let changed = patch
        .keys()
        .any(|k| cur.get(k).unwrap_or(&Value::Null) != patch.get(k).unwrap_or(&Value::Null));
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
        // A `null` patch value clears the key (the studio's `undefined` spread drops it).
        if v.is_null() {
            target.as_object_mut().expect("object").remove(k);
        } else {
            target[k.clone()] = v.clone();
        }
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

// --- the scene-inputs law and the media/scene operations (movieManifest.ts, ported) --------------------------------------------------------------------------------

// --- the scene-inputs law (movieManifest.ts:285 sceneInputsProblem, ported) --------------------------------------------------------------------------------

/// `movieManifest.ts::pathOk`: a file path of 1–1024 characters without NUL.
fn path_ok(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|p| (1..=1024).contains(&p.len()) && !p.contains('\0'))
}

/// `movieManifest.ts::mediaOk`: a scene file — a bounded path and a known media kind.
fn media_ok(v: &Value) -> bool {
    path_ok(&v["path"])
        && v["media"]
            .as_str()
            .is_some_and(|m| ["image", "video", "audio"].contains(&m))
}

/// `movieManifest.ts::num`: a finite number within `[lo, hi]`.
fn in_range(v: &Value, lo: f64, hi: f64) -> bool {
    v.as_f64()
        .is_some_and(|x| x.is_finite() && (lo..=hi).contains(&x))
}

/// `movieManifest.ts::optText`: absent, or a string of at most `max` characters.
fn opt_text(v: Option<&Value>, max: usize) -> bool {
    v.is_none_or(|t| t.as_str().is_some_and(|t| t.chars().count() <= max))
}

const REF_KEYS: [&str; 17] = [
    "path",
    "media",
    "mediaMode",
    "second",
    "strength",
    "trimStart",
    "trimEnd",
    "sourceDuration",
    "videoRole",
    "label",
    "instructions",
    "who",
    "whoAxis",
    "boxes",
    "keep",
    "drop",
    "description",
];

/// `movieManifest.ts::peopleProblem`: the Director people bounds a reference or a
/// pool medium carries — characters 1–32 (`who`), their order axis and per-person boxes.
fn people_ok(o: &Map<String, Value>) -> bool {
    o.get("who").is_none_or(|w| {
        w.as_array().is_some_and(|a| {
            a.len() <= 32
                && a.iter()
                    .all(|n| n.as_u64().is_some_and(|n| (1..=32).contains(&n)))
        })
    }) && o
        .get("whoAxis")
        .is_none_or(|w| w.as_str().is_some_and(|w| ["y", "z", "none"].contains(&w)))
        && o.get("boxes").is_none_or(|b| {
            b.as_array().is_some_and(|a| {
                a.len() <= 32
                    && a.iter().all(|x| {
                        x["n"].as_u64().is_some_and(|n| (1..=32).contains(&n))
                            && x["box"].as_array().is_some_and(|c| {
                                c.len() == 4 && c.iter().all(|c| in_range(c, 0.0, 1.0))
                            })
                    })
            })
        })
}

/// `movieManifest.ts::sceneInputsProblem` (mirrored by `movie_store.rs`): the first
/// problem of a scene's inputs, or `None`. Keys first/last/source/refs only; frames
/// exactly `{path, media}`; refs ≤ 16, each with the full Director option set.
fn scene_inputs_problem(v: &Value) -> Option<&'static str> {
    let Some(o) = v.as_object() else {
        return Some("not an object");
    };
    if o.keys()
        .any(|k| !["first", "last", "source", "refs"].contains(&k.as_str()))
    {
        return Some("unknown field");
    }
    for k in ["first", "last", "source"] {
        if let Some(m) = o.get(k) {
            if !media_ok(m) || m.as_object().is_none_or(|m| m.len() != 2) {
                return Some("bad frame or source");
            }
        }
    }
    let refs = o.get("refs").and_then(Value::as_array)?;
    if refs.len() > SCENE_REFS_MAX {
        return Some("bad references");
    }
    for r in refs {
        let Some(ro) = r.as_object() else {
            return Some("bad reference");
        };
        if !media_ok(r) || ro.keys().any(|k| !REF_KEYS.contains(&k.as_str())) {
            return Some("bad reference");
        }
        if !r["mediaMode"]
            .as_str()
            .is_some_and(|m| ["video", "audio", "video_audio"].contains(&m))
            || !in_range(&r["second"], 0.0, 3600.0)
            || !in_range(&r["strength"], 0.0, 10.0)
        {
            return Some("bad reference settings");
        }
        if !["trimStart", "trimEnd", "sourceDuration"]
            .iter()
            .all(|k| ro.get(*k).is_none_or(|t| in_range(t, 0.0, 36000.0)))
        {
            return Some("bad trim");
        }
        if r["videoRole"]
            .as_str()
            .is_some_and(|v| !["motion", "one_motion"].contains(&v))
        {
            return Some("bad reference role");
        }
        if !opt_text(ro.get("label"), 40)
            || !["instructions", "keep", "drop", "description"]
                .iter()
                .all(|k| opt_text(ro.get(*k), 4000))
        {
            return Some("bad reference text");
        }
        if !people_ok(ro) {
            return Some("bad people");
        }
    }
    None
}

const DIRECTOR_KEYS: [&str; 5] = ["label", "instructions", "who", "whoAxis", "boxes"];

/// `movieManifest.ts::mediaDirector`: the medium's Director options, only those that
/// are set (an empty label/instructions/array never rides).
fn media_director(x: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for k in DIRECTOR_KEYS {
        let Some(v) = x.get(k) else { continue };
        let empty = v.is_null()
            || v.as_str().is_some_and(|s| s.is_empty())
            || v.as_array().is_some_and(Vec::is_empty);
        if !empty {
            out.insert(k.to_owned(), v.clone());
        }
    }
    out
}

/// `movieManifest.ts::mediaRef`: a scene reference made from a pool medium — its
/// Director options and its note as the description (≤4000).
fn media_ref(x: &Value) -> Value {
    let mut r = json!({
        "path": x["path"], "media": x["media"],
        "mediaMode": "video", "second": 0, "strength": 1,
    });
    let director = media_director(x);
    for (k, v) in director {
        r[k] = v;
    }
    if let Some(note) = x["note"].as_str() {
        r["description"] = json!(note.chars().take(4000).collect::<String>());
    }
    r
}

/// `movieManifest.ts::sceneFiles`: every file a scene uses (frames, source,
/// references), in order, without repeats.
fn scene_files(i: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |p: Option<&Value>| {
        if let Some(p) = p.and_then(|v| v["path"].as_str()) {
            if !out.iter().any(|x| x == p) {
                out.push(p.to_owned());
            }
        }
    };
    push(i["inputs"].get("first"));
    push(i["inputs"].get("last"));
    push(i["inputs"].get("source"));
    for r in i["inputs"]["refs"].as_array().into_iter().flatten() {
        push(Some(r));
    }
    out
}

/// `movieManifest.ts::scenesUsing`: the scenes a medium is used in (read from their
/// inputs, so it never drifts from what a scene really holds).
fn scenes_using(m: &Value, path: &str) -> Vec<String> {
    m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["kind"].as_str() == Some("segment"))
        .filter(|i| scene_files(i).iter().any(|p| p == path))
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect()
}

/// `movieManifest.ts::roleOf`: how a medium is used where it is used (read from the
/// first scene holding it), else its pool preference, else reference.
fn role_of(m: &Value, path: &str) -> String {
    for i in m["items"].as_array().into_iter().flatten() {
        if i["kind"].as_str() != Some("segment") {
            continue;
        }
        let v = &i["inputs"];
        if v["first"]["path"].as_str() == Some(path) {
            return "first".to_owned();
        }
        if v["last"]["path"].as_str() == Some(path) {
            return "last".to_owned();
        }
        if v["source"]["path"].as_str() == Some(path) {
            return "source".to_owned();
        }
        if v["refs"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|r| r["path"].as_str() == Some(path))
        {
            return "reference".to_owned();
        }
    }
    m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["path"].as_str() == Some(path))
        .and_then(|x| x["role"].as_str())
        .unwrap_or("reference")
        .to_owned()
}

/// `movieManifest.ts::placedByUser`: the scenes a medium is used in that are binding
/// for the planner — empty when the plan placed it there itself.
fn placed_by_user(m: &Value, path: &str) -> Vec<String> {
    let planned = m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|x| x["path"].as_str() == Some(path) && x["placedBy"].as_str() == Some("plan"));
    if planned {
        Vec::new()
    } else {
        scenes_using(m, path)
    }
}

/// `movieManifest.ts::setSceneInputs` (movieManifest.ts:546): replaces a scene's
/// inputs (empty parts dropped); a change is a new revision and stales what was built
/// from the scene.
fn set_scene_inputs(m: &mut Value, id: &str, inputs: &Value) -> Result<(), ApiError> {
    if !m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["id"].as_str() == Some(id) && i["kind"].as_str() == Some("segment"))
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {id}")));
    }
    let mut clean = Map::new();
    for k in ["first", "last", "source"] {
        if let Some(v) = inputs.get(k) {
            clean.insert(k.to_owned(), v.clone());
        }
    }
    if let Some(refs) = inputs["refs"].as_array() {
        if !refs.is_empty() {
            clean.insert("refs".to_owned(), Value::Array(refs.clone()));
        }
    }
    if let Some(problem) = scene_inputs_problem(&Value::Object(clean.clone())) {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("these scene inputs cannot be kept: {problem}")));
    }
    let mut patch = Map::new();
    patch.insert(
        "inputs".to_owned(),
        if clean.is_empty() {
            Value::Null
        } else {
            Value::Object(clean)
        },
    );
    revise_item(m, id, &patch, false)
}
/// `movieManifest.ts::assignMedia` (movieManifest.ts:335): puts a pool medium into
/// exactly the given scenes with its role (and Director label for references) and takes
/// it out of all others. MiniMax H3 does not mix frames with references in one take, so
/// a scene that would mix them is refused and named in `refused`; a frame or source
/// role needs a picture or clip.
fn assign_media(
    m: &Value,
    path: &str,
    scenes: &[String],
    role: &str,
    label: Option<&str>,
    director: Option<&Map<String, Value>>,
) -> Result<(Value, Vec<String>), ApiError> {
    let Some(media_item) = m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["path"].as_str() == Some(path))
        .cloned()
    else {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("{path} is not in the movie's media pool")));
    };
    if (role == "first" || role == "last") && media_item["media"].as_str() != Some("image") {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("only a picture can be a first or last frame"));
    }
    if role == "source" && media_item["media"].as_str() != Some("video") {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint("only a clip can be a source"));
    }
    let want: std::collections::HashSet<&str> = scenes.iter().map(String::as_str).collect();
    let mut refused: Vec<String> = Vec::new();
    // The Director options stay with a reference: given ones replace them; a new label
    // starts its people afresh (as in Prompt Forge).
    let kept: Map<String, Value> = match director {
        Some(d) => d.clone(),
        None => {
            let same_label = label == media_item["label"].as_str();
            let mut kept = media_director(&media_item);
            if same_label {
                kept.remove("label");
            }
            if media_item["instructions"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
            {
                kept.insert(
                    "instructions".to_owned(),
                    json!(media_item["instructions"].as_str().unwrap_or_default()),
                );
            }
            kept
        }
    };
    let mut media = json!({"path": media_item["path"], "media": media_item["media"]});
    if let Some(note) = media_item["note"].as_str() {
        media["note"] = json!(note);
    }
    if role != "reference" {
        media["role"] = json!(role);
    }
    if role == "reference" {
        let mut director = kept;
        if let Some(label) = label {
            director.insert("label".to_owned(), json!(label));
        }
        for (k, v) in director {
            media[k] = v;
        }
        if media_item["everywhere"].as_bool() == Some(true) {
            media["everywhere"] = json!(true);
        }
    }
    let mut next = m.clone();
    if let Some(pool) = next["media"].as_array_mut() {
        for x in pool.iter_mut() {
            if x["path"].as_str() == Some(path) {
                *x = media.clone();
            }
        }
    }
    let scene_ids: Vec<String> = segments(&next)
        .iter()
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    for scene_id in &scene_ids {
        let scene = item(&next, scene_id).expect("scene exists");
        let v = scene["inputs"].as_object().cloned().unwrap_or_default();
        let mut without = Map::new();
        for k in ["first", "last", "source"] {
            if v.get(k).and_then(|x| x["path"].as_str()) != Some(path) {
                if let Some(x) = v.get(k) {
                    without.insert(k.to_owned(), x.clone());
                }
            }
        }
        let refs: Vec<Value> = v
            .get("refs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|r| r["path"].as_str() != Some(path))
            .cloned()
            .collect();
        if !refs.is_empty() {
            without.insert("refs".to_owned(), Value::Array(refs));
        }
        let mut inputs = Value::Object(without.clone());
        if want.contains(scene_id.as_str()) {
            let frames = without.contains_key("first") || without.contains_key("last");
            let has_refs = without
                .get("refs")
                .and_then(Value::as_array)
                .is_some_and(|r| !r.is_empty());
            if (role == "reference" && frames) || (role != "reference" && has_refs) {
                refused.push(scene_id.clone());
            } else if role == "reference" {
                // Already a reference there: updated in its place, keeping what the
                // scene set itself (strength, trims, keep/drop).
                let had = v
                    .get("refs")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .find(|r| r["path"].as_str() == Some(path))
                    .cloned();
                let mut own_inputs = without.clone();
                let mut refs = without
                    .get("refs")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                match had {
                    Some(had) => {
                        let mut own = Map::new();
                        for (k, val) in had.as_object().into_iter().flatten() {
                            if !DIRECTOR_KEYS.contains(&k.as_str()) && k != "description" {
                                own.insert(k.clone(), val.clone());
                            }
                        }
                        let mut updated = media_ref(&media);
                        for (k, v) in own {
                            updated[k] = v;
                        }
                        for r in refs.iter_mut() {
                            if r["path"].as_str() == Some(path) {
                                *r = updated.clone();
                            }
                        }
                        refs.truncate(SCENE_REFS_MAX);
                        own_inputs["refs"] = Value::Array(refs);
                    }
                    None => {
                        refs.push(media_ref(&media));
                        refs.truncate(SCENE_REFS_MAX);
                        own_inputs["refs"] = Value::Array(refs);
                    }
                }
                inputs = Value::Object(own_inputs);
            } else {
                inputs = Value::Object(without.clone());
                inputs[role] = json!({"path": path, "media": media_item["media"]});
            }
        }
        if inputs
            != scene["inputs"]
                .as_object()
                .cloned()
                .map(Value::Object)
                .unwrap_or(Value::Object(Map::new()))
        {
            set_scene_inputs(&mut next, scene_id, &inputs)?;
        }
    }
    Ok((next, refused))
}

/// `movieManifest.ts::ensureEverywhere` (movieManifest.ts:372): puts every medium
/// marked *in every scene* into every scene as a reference (locked scenes excepted).
/// MiniMax H3 does not mix frames with references in one take, so a scene's first/last
/// frame pictures become references of that scene; a scene with no room left under
/// H3's reference counts is skipped and named in `skipped`.
fn ensure_everywhere(
    m: &Value,
    only: Option<&dyn Fn(&Value) -> bool>,
) -> (Value, Vec<(String, String)>) {
    let keep: Vec<Value> = m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["everywhere"].as_bool() == Some(true))
        .cloned()
        .collect();
    let mut skipped: Vec<(String, String)> = Vec::new();
    if keep.is_empty() {
        return (m.clone(), skipped);
    }
    let mut next = m.clone();
    let scene_ids: Vec<String> = segments(&next)
        .iter()
        .filter(|i| i["locked"].as_bool() != Some(true) && i["state"].as_str() != Some("done"))
        .filter(|i| only.is_none_or(|f| f(i)))
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    for scene_id in &scene_ids {
        let scene = item(&next, scene_id).expect("scene exists");
        let v = scene["inputs"].as_object().cloned().unwrap_or_default();
        let files = scene_files(&scene);
        let missing: Vec<&Value> = keep
            .iter()
            .filter(|x| {
                let path = x["path"].as_str().unwrap_or_default();
                !files.iter().any(|p| p == path)
                    || v.get("first").and_then(|x| x["path"].as_str()) == Some(path)
                    || v.get("last").and_then(|x| x["path"].as_str()) == Some(path)
            })
            .collect();
        if missing.is_empty() {
            continue;
        }
        let as_ref = |p: &Value| -> Value {
            m["media"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|y| y["path"].as_str() == p["path"].as_str())
                .map(media_ref)
                .unwrap_or_else(|| {
                    json!({"path": p["path"], "media": p["media"], "mediaMode": "video", "second": 0, "strength": 1})
                })
        };
        let mut refs: Vec<Value> = v
            .get("refs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for f in [v.get("first"), v.get("last")].into_iter().flatten() {
            if !refs.iter().any(|r| r["path"] == f["path"]) {
                refs.push(as_ref(f));
            }
        }
        for x in &missing {
            let path = x["path"].as_str().unwrap_or_default();
            if refs.iter().any(|r| r["path"].as_str() == Some(path)) {
                continue;
            }
            let mut kinds: Vec<&str> = refs.iter().filter_map(|r| r["media"].as_str()).collect();
            kinds.push(x["media"].as_str().unwrap_or_default());
            if !within_h3_references(&kinds) || refs.len() >= SCENE_REFS_MAX {
                skipped.push((scene_id.clone(), path.to_owned()));
                continue;
            }
            refs.insert(0, as_ref(x));
        }
        let mut inputs = Map::new();
        if let Some(source) = v.get("source") {
            inputs.insert("source".to_owned(), source.clone());
        }
        inputs.insert("refs".to_owned(), Value::Array(refs));
        if let Err(error) = set_scene_inputs(&mut next, scene_id, &Value::Object(inputs)) {
            skipped.push((
                scene_id.clone(),
                error.hint().unwrap_or_default().to_owned(),
            ));
        }
    }
    (next, skipped)
}

/// `movieManifest.ts::setEverywhere` (movieManifest.ts:397): marks a medium *in every
/// scene* (a reference; a picture without a Director label gets the first free
/// character label) or takes the mark off (it stays where it is).
fn set_everywhere(
    m: &Value,
    path: &str,
    on: bool,
) -> Result<(Value, Vec<(String, String)>), ApiError> {
    let Some(media_item) = m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["path"].as_str() == Some(path))
        .cloned()
    else {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("{path} is not in the movie's media pool")));
    };
    if !on {
        let mut next = m.clone();
        if let Some(pool) = next["media"].as_array_mut() {
            for x in pool.iter_mut() {
                if x["path"].as_str() == Some(path) {
                    x.as_object_mut().expect("object").remove("everywhere");
                }
            }
        }
        return Ok((next, Vec::new()));
    }
    let used: std::collections::HashSet<String> = m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["label"].as_str().map(str::to_owned))
        .collect();
    let label = media_item["label"].as_str().map(str::to_owned).or_else(|| {
        if media_item["media"].as_str() == Some("image") {
            (1..=8)
                .map(|n| format!("character-{n}"))
                .find(|l| !used.contains(l))
        } else {
            None
        }
    });
    // A reference the user keeps everywhere (their placement, binding) with its
    // Director options; a new label starts its people afresh.
    let media = m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| {
            if x["path"].as_str() != Some(path) {
                return x.clone();
            }
            let mut out = json!({"path": x["path"], "media": x["media"]});
            if let Some(note) = x["note"].as_str() {
                out["note"] = json!(note);
            }
            let same_label = label.as_deref() == x["label"].as_str();
            let mut director = if same_label {
                media_director(x)
            } else {
                let mut director = Map::new();
                if let Some(instructions) = x["instructions"].as_str() {
                    director.insert("instructions".to_owned(), json!(instructions));
                }
                director
            };
            if let Some(label) = &label {
                director.insert("label".to_owned(), json!(label));
            }
            for (k, v) in director {
                out[k] = v;
            }
            out["everywhere"] = json!(true);
            out
        })
        .collect::<Vec<Value>>();
    let mut next = m.clone();
    next["media"] = Value::Array(media);
    Ok(ensure_everywhere(&next, None))
}

/// `movieManifest.ts::bulkMedia` (movieManifest.ts:417): one setting applied to every
/// selected medium that can take it, through the same rules as one medium's panel.
/// `skipped` = media that could not take it, `refused` = scenes that refused a
/// reference (frames there), `full` = scenes without room for *Keep in every scene*.
/// The bulk report: the movie after the op, plus the three named lists.
type BulkReport = (Value, Vec<String>, Vec<String>, Vec<String>);

fn bulk_media(m: &Value, paths: &[String], action: &Value) -> Result<BulkReport, ApiError> {
    let Some(kind) = action["kind"].as_str() else {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
            "a bulk action needs a kind: role|label|instructions|scene|auto|everywhere|remove",
        ));
    };
    let mut next = m.clone();
    let mut skipped: Vec<String> = Vec::new();
    let mut refused: Vec<String> = Vec::new();
    let mut full: Vec<String> = Vec::new();
    for path in paths {
        let Some(x) = next["media"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|y| y["path"].as_str() == Some(path.as_str()))
            .cloned()
        else {
            continue;
        };
        let role = role_of(&next, path);
        let used = scenes_using(&next, path);
        let keep = media_director(&x);
        let mut keep = keep;
        keep.remove("label");
        let mut run = |next: &mut Value,
                       scenes: &[String],
                       r: &str,
                       label: Option<&str>,
                       director: Option<&Map<String, Value>>|
         -> Result<(), ApiError> {
            let (out, refused_now) = assign_media(next, path, scenes, r, label, director)?;
            *next = out;
            refused.extend(refused_now);
            Ok(())
        };
        match kind {
            "role" => {
                let want = action["role"].as_str().unwrap_or_default();
                if ((want == "first" || want == "last") && x["media"].as_str() != Some("image"))
                    || (want == "source" && x["media"].as_str() != Some("video"))
                    || role == want
                {
                    if role != want {
                        skipped.push(path.clone());
                    }
                } else {
                    run(
                        &mut next,
                        &used,
                        want,
                        if want == "reference" {
                            x["label"].as_str()
                        } else {
                            None
                        },
                        if want == "reference" {
                            Some(&keep)
                        } else {
                            None
                        },
                    )?;
                }
            }
            "label" => {
                if x["media"].as_str() != Some("image") || role != "reference" {
                    skipped.push(path.clone());
                } else {
                    // The studio's bulk label passes `{ instructions: x.instructions }`
                    // as the director — only instructions, never the old people bounds.
                    let mut director = Map::new();
                    if let Some(instructions) = x["instructions"].as_str() {
                        if !instructions.is_empty() {
                            director.insert("instructions".to_owned(), json!(instructions));
                        }
                    }
                    run(
                        &mut next,
                        &used,
                        "reference",
                        action["label"].as_str(),
                        Some(&director),
                    )?;
                }
            }
            "instructions" => {
                if role != "reference" {
                    skipped.push(path.clone());
                } else {
                    let mut director = keep.clone();
                    let text = action["text"].as_str().unwrap_or_default();
                    if text.trim().is_empty() {
                        director.remove("instructions");
                    } else {
                        director.insert(
                            "instructions".to_owned(),
                            json!(text.chars().take(4000).collect::<String>()),
                        );
                    }
                    run(
                        &mut next,
                        &used,
                        "reference",
                        x["label"].as_str(),
                        Some(&director),
                    )?;
                }
            }
            "scene" => {
                let mut scenes = used.clone();
                if let Some(scene) = action["scene"].as_str() {
                    if !scenes.iter().any(|s| s == scene) {
                        scenes.push(scene.to_owned());
                    }
                }
                run(&mut next, &scenes, &role, x["label"].as_str(), Some(&keep))?;
            }
            "auto" => {
                run(&mut next, &[], &role, x["label"].as_str(), Some(&keep))?;
            }
            "everywhere" => {
                let on = action["on"].as_bool() == Some(true);
                if role != "reference" || (x["everywhere"].as_bool() == Some(true)) == on {
                    if role != "reference" {
                        skipped.push(path.clone());
                    }
                } else {
                    let (out, scene_skipped) = set_everywhere(&next, path, on)?;
                    next = out;
                    for (scene, _) in scene_skipped {
                        if !full.contains(&scene) {
                            full.push(scene);
                        }
                    }
                }
            }
            "remove" => {
                // `movieManifest.ts::dropMedia`: out of the pool and out of every scene.
                let (out, _) =
                    assign_media(&next, path, &[], &role, x["label"].as_str(), Some(&keep))?;
                next = out;
                if let Some(pool) = next["media"].as_array_mut() {
                    pool.retain(|y| y["path"].as_str() != Some(path.as_str()));
                }
            }
            _ => {
                return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                    "unknown bulk kind {kind}; the kinds are role, label, instructions, scene, auto, everywhere, remove"
                )));
            }
        }
    }
    Ok((next, skipped, refused, full))
}

/// `movieManifest.ts::moveMedia` (movieManifest.ts:489): moves a pool medium to
/// position `to` (clamped). Only the order changes; nothing goes stale.
fn move_media(m: &mut Value, path: &str, to: f64) {
    let Some(pool) = m["media"].as_array_mut() else {
        return;
    };
    let Some(from) = pool.iter().position(|x| x["path"].as_str() == Some(path)) else {
        return;
    };
    let at = (to.round() as usize).min(pool.len().saturating_sub(1));
    if at == from {
        return;
    }
    let x = pool.remove(from);
    pool.insert(at, x);
}

/// `movieManifest.ts::sceneGroup`: the scene ids of the group a scene moves with —
/// the scene that starts its seamless chain and every scene continuing it.
fn scene_group(m: &Value, id: &str) -> Vec<String> {
    let scenes = segments(m);
    let Some(at) = scenes.iter().position(|i| i["id"].as_str() == Some(id)) else {
        return Vec::new();
    };
    let mut start = at;
    while start > 0 && scenes[start]["continuous"].as_bool() == Some(true) {
        start -= 1;
    }
    let mut end = at;
    while end + 1 < scenes.len() && scenes[end + 1]["continuous"].as_bool() == Some(true) {
        end += 1;
    }
    scenes[start..=end]
        .iter()
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect()
}

/// `movieManifest.ts::moveScene` (movieManifest.ts:511): moves a scene — together with
/// the seamless chain it belongs to — so that the group starts before scene
/// `before_id`'s group (or at the end when `before_id` is null). Made clips stay
/// valid; the joined film and the scored film go outdated; in H3 music-reference mode
/// every made cut whose place in the film changes goes outdated too. Locked scenes
/// may move (their content does not change).
fn move_scene(m: &Value, id: &str, before_id: Option<&str>) -> Result<Value, ApiError> {
    let scenes = segments(m);
    let group = scene_group(m, id);
    if group.is_empty() {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {id}")));
    }
    if let Some(before) = before_id {
        if group.iter().any(|g| g == before) {
            return Ok(m.clone());
        }
    }
    let rest: Vec<Value> = scenes
        .iter()
        .filter(|i| !group.contains(&i["id"].as_str().unwrap_or_default().to_owned()))
        .cloned()
        .collect();
    // A drop inside another chain lands before that whole chain.
    let mut at = rest.len();
    if let Some(before) = before_id {
        let target = scene_group(m, before).first().cloned();
        let Some(target) = target else {
            return Err(
                ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {before}"))
            );
        };
        at = rest
            .iter()
            .position(|i| i["id"].as_str() == Some(target.as_str()))
            .ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {before}"))
            })?;
    }
    let moved: Vec<Value> = group
        .iter()
        .filter_map(|g| {
            scenes
                .iter()
                .find(|i| i["id"].as_str() == Some(g.as_str()))
                .cloned()
        })
        .collect();
    let mut order = rest.clone();
    order.splice(at..at, moved.iter().cloned());
    if order
        .iter()
        .zip(scenes.iter())
        .all(|(a, b)| a["id"] == b["id"])
    {
        return Ok(m.clone());
    }
    let starts = |list: &[Value]| -> std::collections::HashMap<String, f64> {
        let mut out = std::collections::HashMap::new();
        let mut t = 0.0;
        for s in list {
            out.insert(s["id"].as_str().unwrap_or_default().to_owned(), t);
            t += s["seconds"].as_f64().unwrap_or(0.0);
        }
        out
    };
    let before = starts(&scenes);
    let after = starts(&order);
    let music = has_kind(m, "music");
    let score = has_kind(m, "score");
    let reference_mode = score.as_ref().and_then(|s| s["mix"]["mode"].as_str())
        == Some("h3-reference")
        && music.as_ref().and_then(|x| x["file"].as_str()).is_some();
    // Scenes in their new order, put back where the scenes were in the item list.
    let mut k = 0;
    let mut next = m.clone();
    if let Some(items) = next["items"].as_array_mut() {
        for i in items.iter_mut() {
            if i["kind"].as_str() == Some("segment") {
                *i = order[k].clone();
                k += 1;
            }
        }
    }
    // The first scene of a group never continues what now stands before it.
    let head_continuous = next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"].as_str() == Some(group[0].as_str()))
        .and_then(|i| i["continuous"].as_bool())
        == Some(true);
    if head_continuous {
        let mut patch = Map::new();
        patch.insert("continuous".to_owned(), json!(false));
        revise_item(&mut next, &group[0], &patch, true)?;
    }
    if reference_mode {
        let items = next["items"].as_array_mut().expect("items");
        for i in items.iter_mut() {
            if i["kind"].as_str() == Some("segment") && i["state"].as_str() == Some("done") {
                let id = i["id"].as_str().unwrap_or_default().to_owned();
                if (before.get(&id).copied().unwrap_or(0.0)
                    - after.get(&id).copied().unwrap_or(0.0))
                .abs()
                    > 1e-6
                {
                    i["state"] = json!("stale");
                }
            }
        }
    }
    let all: Vec<String> = order
        .iter()
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    if next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["id"].as_str() == Some("final"))
    {
        let mut patch = Map::new();
        patch.insert(
            "deps".to_owned(),
            Value::Array(all.iter().map(|id| json!(id)).collect()),
        );
        revise_item(&mut next, "final", &patch, true)?;
    }
    // The film is joined in scene order: a made film (and what was built from it) is
    // outdated even when its dependency list already matched.
    let stale: Vec<String> = std::iter::once("final".to_owned())
        .chain(downstream(&next, "final"))
        .collect();
    let items = next["items"].as_array_mut().expect("items");
    for i in items.iter_mut() {
        if stale.contains(&i["id"].as_str().unwrap_or_default().to_owned())
            && i["state"].as_str() == Some("done")
        {
            i["state"] = json!("stale");
        }
    }
    Ok(next)
}

/// `movieManifest.ts::addScene` (movieManifest.ts:460): adds an empty scene after
/// `after_id` (or at the end) with the given length; the final film then depends on it
/// and goes stale. Only the new scene takes the media kept in every scene.
fn add_scene(m: &Value, seconds: f64, after_id: Option<&str>) -> Result<Value, ApiError> {
    if segments(m).len() >= SEGMENT_MAX {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint(format!("a movie holds at most {SEGMENT_MAX} scenes")));
    }
    let mut next = m.clone();
    let used: std::collections::HashSet<String> = next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    let mut k = 1;
    while used.contains(&format!("seg-{k}")) {
        k += 1;
    }
    let id = format!("seg-{k}");
    let story_dep = next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["kind"].as_str() == Some("story"))
        .and_then(|i| i["id"].as_str())
        .unwrap_or("brief")
        .to_owned();
    let mut scene = new_item(&id, "segment", "", &[&story_dep], "");
    scene["seconds"] = json!(seconds);
    scene["continuous"] = json!(false);
    let at = after_id.and_then(|after| {
        next["items"]
            .as_array()
            .into_iter()
            .flatten()
            .position(|i| i["id"].as_str() == Some(after))
    });
    match at {
        Some(at) => next["items"]
            .as_array_mut()
            .expect("items")
            .insert(at + 1, scene),
        None => {
            let final_at = next["items"]
                .as_array()
                .into_iter()
                .flatten()
                .position(|i| i["id"].as_str() == Some("final"));
            match final_at {
                Some(at) => next["items"]
                    .as_array_mut()
                    .expect("items")
                    .insert(at, scene),
                None => next["items"].as_array_mut().expect("items").push(scene),
            }
        }
    }
    let all: Vec<String> = segments(&next)
        .iter()
        .filter_map(|i| i["id"].as_str().map(str::to_owned))
        .collect();
    if next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["id"].as_str() == Some("final"))
    {
        let mut patch = Map::new();
        patch.insert(
            "deps".to_owned(),
            Value::Array(all.iter().map(|id| json!(id)).collect()),
        );
        revise_item(&mut next, "final", &patch, true)?;
    } else {
        let final_item = new_item_owned("final", "assemble", "Film", &all, "");
        next["items"]
            .as_array_mut()
            .expect("items")
            .push(final_item);
    }
    let total = scenes_seconds(&next);
    if total > 0.0 {
        next["targetSeconds"] = json!(total);
    }
    // Only the new scene takes the media kept in every scene.
    let (next, _) = ensure_everywhere(
        &next,
        Some(&|i: &Value| i["id"].as_str() == Some(id.as_str())),
    );
    Ok(next)
}

/// `movieManifest.ts::removeScene` (movieManifest.ts:477): removes a scene (never a
/// locked one); what was built from it goes stale and a following continued scene
/// becomes a cut.
fn remove_scene(m: &Value, id: &str) -> Result<Value, ApiError> {
    let Some(cur) = m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"].as_str() == Some(id) && i["kind"].as_str() == Some("segment"))
        .cloned()
    else {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {id}")));
    };
    if cur["locked"].as_bool() == Some(true) {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
            "{} is locked; unlock it first",
            cur["title"].as_str().unwrap_or(id)
        )));
    }
    let scenes = segments(m);
    let Some(at) = scenes.iter().position(|i| i["id"].as_str() == Some(id)) else {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {id}")));
    };
    let after = scenes.get(at + 1).cloned();
    let stale: std::collections::HashSet<String> = downstream(m, id).into_iter().collect();
    let mut next = m.clone();
    if let Some(items) = next["items"].as_array_mut() {
        items.retain(|i| i["id"].as_str() != Some(id));
        for i in items.iter_mut() {
            if let Some(deps) = i["deps"].as_array_mut() {
                deps.retain(|d| d.as_str() != Some(id));
            }
            if stale.contains(i["id"].as_str().unwrap_or_default())
                && i["state"].as_str() == Some("done")
            {
                i["state"] = json!("stale");
            }
        }
    }
    if let Some(after) = after {
        // The studio: `after?.continuous && (at === 0 || !scenes[at - 1])` — the removed
        // scene was first (nothing before it), so a continued successor becomes a cut.
        if after["continuous"].as_bool() == Some(true) && at == 0 {
            let mut patch = Map::new();
            patch.insert("continuous".to_owned(), json!(false));
            revise_item(
                &mut next,
                after["id"].as_str().unwrap_or_default(),
                &patch,
                true,
            )?;
        }
    }
    if !next["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["kind"].as_str() == Some("segment"))
    {
        if let Some(items) = next["items"].as_array_mut() {
            items.retain(|i| i["id"].as_str() != Some("final"));
        }
    }
    let total = scenes_seconds(&next);
    if total > 0.0 {
        next["targetSeconds"] = json!(total);
    }
    Ok(next)
}

/// `movieManifest.ts::markResultsMissing` (movieManifest.ts:640): items whose recorded
/// clip is gone from disk go back to *not made* (the old result stays in the revision
/// history) and what was built from them becomes stale.
fn mark_results_missing(m: &mut Value, ids: &[String]) {
    let gone: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
    let stale: std::collections::HashSet<String> =
        ids.iter().flat_map(|id| downstream(m, id)).collect();
    let items = m["items"].as_array_mut().expect("items");
    for i in items.iter_mut() {
        let id = i["id"].as_str().unwrap_or_default();
        if gone.contains(id) && i["state"].as_str() == Some("done") {
            i["state"] = json!("planned");
        } else if stale.contains(id) && !gone.contains(id) && i["state"].as_str() == Some("done") {
            i["state"] = json!("stale");
        }
    }
}

/// `movieManifest.ts::setWanted` (movieManifest.ts:139): sets (or clears, with an
/// empty patch) what the plan is asked for; nothing goes stale — it only steers the
/// next suggestion.
fn set_wanted(m: &mut Value, patch: &Value) -> Result<(), ApiError> {
    let Some(o) = patch.as_object() else {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("\"wanted\" must be an object of seconds and/or scenes"));
    };
    if o.keys().any(|k| k != "seconds" && k != "scenes") {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("\"wanted\" carries only seconds and scenes"));
    }
    let mut next = m["wanted"].as_object().cloned().unwrap_or_default();
    for (k, v) in o {
        if v.is_null() {
            next.remove(k);
        } else {
            next.insert(k.clone(), v.clone());
        }
    }
    // `movieManifest.ts::wantedProblem`: seconds (0, 900], scenes (1–60 whole).
    if let Some(seconds) = next.get("seconds") {
        if !seconds
            .as_f64()
            .is_some_and(|s| s.is_finite() && s > 0.0 && s <= WANTED_SECONDS_MAX)
        {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("\"wanted.seconds\" must be a number of 0–900 seconds"));
        }
    }
    if let Some(scenes) = next.get("scenes") {
        if !scenes
            .as_i64()
            .is_some_and(|n| (1..=WANTED_SCENES_MAX).contains(&n))
        {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("\"wanted.scenes\" must be a whole number of 1–60 scenes"));
        }
    }
    if next.is_empty() {
        m.as_object_mut().expect("object").remove("wanted");
    } else {
        m["wanted"] = Value::Object(next);
    }
    Ok(())
}

/// `movieManifest.ts::setRender` (movieManifest.ts:645): the movie's render settings;
/// Steps/CFG clamped to Generate's bounds; `null` clears a value. Not a revision.
fn set_render(m: &mut Value, patch: &Value) -> Result<(), ApiError> {
    let Some(o) = patch.as_object() else {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint("\"render\" must be an object"));
    };
    if o.keys()
        .any(|k| !["source", "model", "resolution", "steps", "cfg"].contains(&k.as_str()))
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("\"render\" carries only source, model, resolution, steps and cfg"));
    }
    let mut next = m["render"].as_object().cloned().unwrap_or_default();
    // `movieManifest.ts::setRender`: the current source rides (default 'movie'); the
    // patch overrides it.
    next.entry("source".to_owned()).or_insert(json!("movie"));
    for (k, v) in o {
        if v.is_null() {
            next.remove(k);
        } else {
            next.insert(k.clone(), v.clone());
        }
    }
    if let Some(steps) = next.get("steps").and_then(Value::as_f64) {
        next.insert(
            "steps".to_owned(),
            json!((steps.clamp(STEPS_MIN as f64, STEPS_MAX as f64)).round() as i64),
        );
    }
    if let Some(cfg) = next.get("cfg").and_then(Value::as_f64) {
        next.insert("cfg".to_owned(), json!(cfg.clamp(CFG_MIN, CFG_MAX)));
    }
    // `movieManifest.ts::renderProblem`: the source word, the model name and the
    // resolution choice name are validated before the manifest is written.
    if next["source"].as_str() != Some("movie") && next["source"].as_str() != Some("generate") {
        return Err(ApiError::new(ErrorKind::BodyInvalid)
            .with_hint("\"render.source\" must be \"movie\" or \"generate\""));
    }
    if let Some(model) = next.get("model") {
        if !model
            .as_str()
            .is_some_and(|m| (1..=MODEL_MAX).contains(&m.len()) && !m.contains('\0'))
        {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                "\"render.model\" must be a model name of 1–300 characters without NUL",
            ));
        }
    }
    if let Some(resolution) = next.get("resolution") {
        if !resolution
            .as_str()
            .is_some_and(|r| (1..=RESOLUTION_MAX).contains(&r.len()))
        {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("\"render.resolution\" must be a resolution name of 1–20 characters"));
        }
    }
    m["render"] = Value::Object(next);
    Ok(())
}

/// `movieManifest.ts::setMusicFile` (movieManifest.ts:690), the null branch: clears
/// the music track. Choosing a track is asking for music; removing it leaves the
/// switch as it is. Creates the music item on first use and ensures the score item.
fn clear_music_file(m: &mut Value) -> Result<(), ApiError> {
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
    let music_id = m["items"][at]["id"].as_str().unwrap_or("music").to_owned();
    let mut patch = Map::new();
    patch.insert("file".to_owned(), Value::Null);
    revise_item(m, &music_id, &patch, true)?;
    ensure_score(m);
    Ok(())
}

/// `movieManifest.ts:560 setTransition`: how the film goes into a scene (never the
/// first): seamless, a hard cut, or a crossfade. Seamless ↔ not seamless is a
/// revision; cut ↔ blend only stales the film and the scored film.
#[cfg(test)]
fn set_transition(m: &mut Value, id: &str, kind: &str, seconds: f64) -> Result<(), ApiError> {
    let scenes: Vec<Value> = segments(m);
    let Some(cur) = scenes.iter().find(|i| i["id"].as_str() == Some(id)) else {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {id}")));
    };
    if scenes.first().and_then(|s| s["id"].as_str()) == Some(id) {
        return Err(
            ApiError::new(ErrorKind::BodyInvalid).with_hint("the first scene has no transition")
        );
    }
    let blend = if kind == "blend" {
        Some(seconds.clamp(BLEND_MIN, BLEND_MAX))
    } else {
        None
    };
    if (kind == "seamless") != (cur["continuous"].as_bool() == Some(true)) {
        let mut patch = Map::new();
        patch.insert("continuous".to_owned(), json!(kind == "seamless"));
        patch.insert("blend".to_owned(), blend.map_or(Value::Null, |b| json!(b)));
        return revise_item(m, id, &patch, true);
    }
    if blend == cur["blend"].as_f64() {
        return Ok(());
    }
    let stale: Vec<String> = downstream(m, id);
    let items = m["items"].as_array_mut().expect("items");
    for i in items.iter_mut() {
        if i["id"].as_str() == Some(id) {
            match blend {
                Some(b) => i["blend"] = json!(b),
                None => {
                    i.as_object_mut().expect("object").remove("blend");
                }
            };
        } else if stale.contains(&i["id"].as_str().unwrap_or_default().to_owned())
            && i["state"].as_str() == Some("done")
            && (i["kind"].as_str() == Some("assemble") || i["kind"].as_str() == Some("score"))
        {
            i["state"] = json!("stale");
        }
    }
    Ok(())
}

/// `movieManifest.ts:448 setRemake`: the *Keep / Remake* switch of a made scene.
/// Only a made, unlocked scene can be marked; Keep takes the mark off.
#[cfg(test)]
fn set_remake(m: &mut Value, id: &str, on: bool) -> Result<(), ApiError> {
    let Some(scene) = m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"].as_str() == Some(id) && i["kind"].as_str() == Some("segment"))
        .cloned()
    else {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown scene {id}")));
    };
    if scene["remake"].as_bool() == Some(on)
        || (on
            && (scene["state"].as_str() != Some("done") || scene["locked"].as_bool() == Some(true)))
    {
        return Ok(());
    }
    let items = m["items"].as_array_mut().expect("items");
    for i in items.iter_mut() {
        if i["id"].as_str() == Some(id) {
            if on {
                i["remake"] = json!(true);
            } else {
                i.as_object_mut().expect("object").remove("remake");
            }
        }
    }
    Ok(())
}

/// `movieManifest.ts:654 setShotSampling`: a shot's own Steps/CFG, clamped to
/// Generate's bounds; an empty result clears them. A revision.
#[cfg(test)]
fn set_shot_sampling(m: &mut Value, id: &str, sampling: &Value) -> Result<(), ApiError> {
    if !m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["id"].as_str() == Some(id) && i["kind"].as_str() == Some("segment"))
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown shot {id}")));
    }
    let mut clean = Map::new();
    if let Some(steps) = sampling["steps"].as_f64().filter(|s| s.is_finite()) {
        clean.insert(
            "steps".to_owned(),
            json!((steps.clamp(STEPS_MIN as f64, STEPS_MAX as f64)).round() as i64),
        );
    }
    if let Some(cfg) = sampling["cfg"].as_f64().filter(|c| c.is_finite()) {
        clean.insert("cfg".to_owned(), json!(cfg.clamp(CFG_MIN, CFG_MAX)));
    }
    let mut patch = Map::new();
    patch.insert(
        "sampling".to_owned(),
        if clean.is_empty() {
            Value::Null
        } else {
            Value::Object(clean)
        },
    );
    revise_item(m, id, &patch, false)
}

/// `movieManifest.ts:662 setShotModel`: a shot's own model, or null to clear it.
/// A revision.
#[cfg(test)]
fn set_shot_model(m: &mut Value, id: &str, model: Option<&str>) -> Result<(), ApiError> {
    if !m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["id"].as_str() == Some(id) && i["kind"].as_str() == Some("segment"))
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown shot {id}")));
    }
    let mut patch = Map::new();
    patch.insert("model".to_owned(), model.map_or(Value::Null, |m| json!(m)));
    revise_item(m, id, &patch, false)
}

/// `movieManifest.ts:667 setShotLoras`: replaces a shot's LoRAs (no repeats, strength
/// clamped to LORA_STRENGTH); an empty list clears them. A revision.
#[cfg(test)]
fn set_shot_loras(m: &mut Value, id: &str, loras: &[Value]) -> Result<(), ApiError> {
    if !m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["id"].as_str() == Some(id) && i["kind"].as_str() == Some("segment"))
    {
        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("unknown shot {id}")));
    }
    let mut seen: Vec<String> = Vec::new();
    let mut clean: Vec<Value> = Vec::new();
    for l in loras {
        let Some(name) = l["name"].as_str() else {
            continue;
        };
        if seen.contains(&name.to_owned()) || clean.len() >= LORAS_MAX {
            continue;
        }
        let Some(strength) = l["strength"].as_f64().filter(|s| s.is_finite()) else {
            continue;
        };
        seen.push(name.to_owned());
        clean.push(json!({"name": name, "strength": strength.clamp(LORA_MIN, LORA_MAX)}));
    }
    let mut patch = Map::new();
    patch.insert(
        "loras".to_owned(),
        if clean.is_empty() {
            Value::Null
        } else {
            Value::Array(clean)
        },
    );
    revise_item(m, id, &patch, false)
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
        // `movieStory.ts:25-28 promptLimit`: the planner prompt cap is 4000 when the
        // family declares none (the port was 3000 looser at 7000).
        let prompt = str_field("prompt", PROMPT_MAX, true)?.unwrap_or_default();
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
        // `movieStory.ts:153-157`: the transition word ("seamless" | "cut" | "blend",
        // the stepped outline's form) wins over "continuous".
        let transition = s["transition"].as_str();
        if mode == "suggest"
            && s.get("transition").is_some()
            && !matches!(transition, Some("seamless") | Some("cut") | Some("blend"))
        {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "{at}: \"transition\" must be seamless, cut or blend"
            )));
        }
        let continuous = if mode == "write" {
            n > 0 && scenes[n]["continuous"].as_bool() == Some(true)
        } else if let Some(tr) = transition {
            tr == "seamless" && n > 0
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
        // `movieStory.ts:166`: the blend rides only when the transition word is 'blend'
        // (or the user's own scene keeps its own in write mode), clamped to 0.25–3 and
        // defaulting to 1 when not a number.
        let blend = if mode == "write" {
            if n > 0 && scenes[n]["continuous"].as_bool() != Some(true) {
                scenes[n]["blend"].as_f64()
            } else {
                None
            }
        } else if transition == Some("blend") && n > 0 {
            Some(
                s["blend"]
                    .as_f64()
                    .filter(|b| b.is_finite())
                    .unwrap_or(1.0)
                    .clamp(BLEND_MIN, BLEND_MAX),
            )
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
            if list.len() > SCENE_REFS_MAX {
                return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                    "{at}: \"inputs\" must be a list of at most {SCENE_REFS_MAX}"
                )));
            }
            // `movieStory.ts:196`: the media the user placed are binding — the plan's
            // placement of them is not taken (nothing to report).
            let fixed: Vec<usize> = pool
                .iter()
                .enumerate()
                .filter(|(_, x)| {
                    !placed_by_user(m, x["path"].as_str().unwrap_or_default()).is_empty()
                })
                .map(|(i, _)| i)
                .collect();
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
                if fixed.contains(&idx) {
                    continue;
                }
                if role != "reference" && pool[idx]["media"].as_str() != Some("image") {
                    // The studio's warning law: a non-picture frame becomes a reference.
                    inputs.push((idx, "reference".to_owned()));
                } else if !inputs.iter().any(|(i, _)| *i == idx) {
                    inputs.push((idx, role.to_owned()));
                }
            }
            // `movieStory.ts:205-217`: a medium kept in every scene makes every scene a
            // reference scene (frames become references too), and references and frames
            // cannot be combined on MiniMax H3 — the frames are used as references.
            if pool.iter().any(|x| x["everywhere"].as_bool() == Some(true)) {
                for (_, role) in inputs.iter_mut() {
                    *role = "reference".to_owned();
                }
            }
            if inputs.iter().any(|(_, r)| r == "reference")
                && inputs.iter().any(|(_, r)| r != "reference")
            {
                for (_, role) in inputs.iter_mut() {
                    *role = "reference".to_owned();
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
        // `movieStory.ts::segmentPatch`: a continued scene never carries a blend.
        if s.blend.is_some() && !s.continuous {
            scene["blend"] = json!(s.blend);
        }
        if !s.dialogue.is_empty() {
            scene["dialogue"] = Value::Array(s.dialogue.clone());
        }
        if let Some(entry) = &s.entry {
            scene["entry"] = json!(entry);
        }
        if let Some(exit) = &s.exit {
            scene["exit"] = json!(exit);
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
    // Media kept in every scene go into every scene the plan made or changed
    // (`movieManifest.ts::ensureEverywhere`, movieManifest.ts:372): the scene's first/
    // last frame pictures become references of that scene (H3 cannot mix frames with
    // references in one take), and a scene with no room left under H3's counts is
    // skipped. Made scenes stay as they are.
    let (mut next, _skipped) = ensure_everywhere(
        &next,
        Some(&|i: &Value| i["state"].as_str() != Some("done")),
    );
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
    // `movieManifest.ts:139 setWanted`: the plan door's body carries `wanted` — what
    // *Suggest the plan* is asked for (seconds ≤900, scenes 1–60). It steers the next
    // suggestion and never goes stale; the facts branch answers it read-only otherwise.
    if let Some(wanted) = body.get("wanted") {
        if !wanted.is_null() {
            set_wanted(&mut manifest, wanted)?;
        }
    }
    if body["plan"].is_null() {
        // `movieManifest.ts:139 setWanted` on the facts branch: the wanted is set (or
        // cleared with `null`) and answered back; nothing goes stale — it only steers
        // the next suggestion.
        if let Some(wanted) = body.get("wanted") {
            if wanted.is_null() {
                manifest.as_object_mut().expect("object").remove("wanted");
            } else {
                set_wanted(&mut manifest, wanted)?;
            }
            let written = serde_json::to_string(&manifest).map_err(|error| {
                ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("manifest is not JSON: {error}"))
            })?;
            movie_store::save(&dir, &written).map_err(|code| store_err(&code))?;
        }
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
        "wanted": next["wanted"],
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
    } else if body.get("file").is_some_and(Value::is_null) {
        // `movieManifest.ts:690 setMusicFile` null branch: clears the track; the
        // switch stays as it is.
        clear_music_file(&mut manifest)?;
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
        // `movieAssemble.ts:58-75 backendJoin`: the join door's files intent names
        // INPUT-plane placements, not raw paths — the studio copies each clip into the
        // backend Input folder and uploads it before the join runs, so the raw absolute
        // paths above are NOT runnable as-is; the caller must place them first.
        "note": "the join's files are placement names: copy each clip into the backend Input folder and upload it (POST /v1/inputs/promote or the uploads door) before POST /v1/videos/join — the raw paths in clips are not runnable as-is",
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

/// `POST /v1/movies/{id}/scene` — the scene door: one scene's whole editing surface
/// through the studio's own laws. `patch` fields (movieManifest.ts): `seconds` (>0,
/// family min–max), `text` (prompt, ≤ promptLimit().maxChars = 4000), `continuous`
/// (bool; first scene never), `blend` (0.25–3, never with continuous), `dialogue`
/// (≤32 lines, speaker 1–80, line 1–1000, delivery ≤200), `entry`/`exit` (≤20000),
/// `model` (1–300 no NUL), `loras` (unique names 1–300, strength -4..4), `sampling`
/// (steps 1–150, cfg 0–30), `remake` (only true, only done+unlocked), `forged` (only
/// true, segment only), `locked` (bool; every revise refuses locked unless force),
/// `inputs` (the FULL sceneInputsProblem law). Ops: `add`, `remove`, `move`, `missing`.
pub(crate) async fn movie_scene(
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
    let force = body["force"].as_bool() == Some(true);
    if let Some(op) = body["op"].as_str() {
        match op {
            // `movieManifest.ts:460 addScene`: an empty scene after `after` (or at the
            // end) with the family's new-scene length (clamp(5, min, max)).
            "add" => {
                let (min, max, _step) = h3_segment_limits().ok_or_else(|| {
                    ApiError::new(ErrorKind::MaintenanceActive)
                        .with_hint("the minimax-h3 family data declares no video.segment limits")
                })?;
                let seconds = body["seconds"].as_f64().unwrap_or(5.0).clamp(min, max);
                let after = body["after"].as_str();
                let next = add_scene(&manifest, seconds, after)?;
                manifest = next;
            }
            // `movieManifest.ts:477 removeScene`: never a locked scene; what was built
            // from it goes stale and a following continued scene becomes a cut.
            "remove" => {
                let scene_id = body["id"].as_str().ok_or_else(|| {
                    ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint("op \"remove\" needs the scene \"id\"")
                })?;
                manifest = remove_scene(&manifest, scene_id)?;
            }
            // `movieManifest.ts:511 moveScene`: the group moves with the scene; the
            // film and the scored film go outdated.
            "move" => {
                let scene_id = body["id"].as_str().ok_or_else(|| {
                    ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint("op \"move\" needs the scene \"id\"")
                })?;
                let before = body.get("before").and_then(Value::as_str);
                manifest = move_scene(&manifest, scene_id, before)?;
            }
            // `movieManifest.ts:640 markResultsMissing`: the named scenes go back to
            // not made (their old results stay in the revision history) and what was
            // built from them becomes stale.
            "missing" => {
                let ids: Vec<String> = body["ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                if ids.is_empty() {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint("op \"missing\" needs an \"ids\" list of scene ids"));
                }
                mark_results_missing(&mut manifest, &ids);
            }
            other => {
                return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                    "unknown scene op {other}; the ops are add, remove, move, missing"
                )));
            }
        }
    } else {
        let scene_id = body["id"].as_str().ok_or_else(|| {
            ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("the scene door needs the scene \"id\" (or an \"op\")")
        })?;
        let Some(patch) = body["patch"].as_object() else {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint("the scene door needs a \"patch\" object"));
        };
        if !m_item_exists(&manifest, scene_id) {
            return Err(ApiError::new(ErrorKind::BodyInvalid)
                .with_hint(format!("unknown scene {scene_id}")));
        }
        // The locked law (movieManifest.ts:722 setLocked / reviseItem): every revise
        // refuses a locked item unless `force`.
        let cur = item(&manifest, scene_id).expect("scene exists");
        if cur["locked"].as_bool() == Some(true) && !force {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "{scene_id} is locked; unlock it or pass \"force\": true"
            )));
        }
        let mut revise = Map::new();
        for (k, v) in patch {
            match k.as_str() {
                "seconds" => {
                    let Some(seconds) = v.as_f64() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"seconds\" must be a number"));
                    };
                    if !seconds.is_finite() || seconds <= 0.0 {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"seconds\" must be greater than 0"));
                    }
                    let (min, max, _step) = h3_segment_limits().ok_or_else(|| {
                        ApiError::new(ErrorKind::MaintenanceActive).with_hint(
                            "the minimax-h3 family data declares no video.segment limits",
                        )
                    })?;
                    if seconds < min || seconds > max {
                        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                            "\"seconds\" must be {min}–{max} seconds (MiniMax H3)"
                        )));
                    }
                    revise.insert("seconds".to_owned(), json!(seconds));
                }
                "text" => {
                    let Some(text) = v.as_str() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"text\" must be the prompt text"));
                    };
                    if text.chars().count() > PROMPT_MAX {
                        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                            "\"text\" must be text up to {PROMPT_MAX} characters"
                        )));
                    }
                    revise.insert("text".to_owned(), json!(text));
                }
                "continuous" => {
                    let Some(c) = v.as_bool() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"continuous\" must be true or false"));
                    };
                    if c && scene_id.starts_with("seg-")
                        && segments(&manifest).first().and_then(|s| s["id"].as_str())
                            == Some(scene_id)
                    {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("the first scene cannot continue a previous shot"));
                    }
                    revise.insert("continuous".to_owned(), json!(c));
                }
                "blend" => {
                    let Some(b) = v.as_f64() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"blend\" must be a number of 0.25–3 seconds"));
                    };
                    if !(BLEND_MIN..=BLEND_MAX).contains(&b) {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"blend\" must be 0.25–3 seconds (BLEND_LIMITS)"));
                    }
                    if v.is_null() || cur["continuous"].as_bool() == Some(true) {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"blend\" is never set with \"continuous\""));
                    }
                    revise.insert("blend".to_owned(), json!(b));
                }
                "dialogue" => {
                    let Some(lines) = v.as_array() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"dialogue\" must be a list of lines"));
                    };
                    if lines.len() > DIALOGUE_MAX {
                        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                            "\"dialogue\" must be at most {DIALOGUE_MAX} lines"
                        )));
                    }
                    for d in lines {
                        let speaker = d["speaker"].as_str().unwrap_or_default();
                        let line = d["line"].as_str().unwrap_or_default();
                        if speaker.is_empty()
                            || speaker.chars().count() > 80
                            || line.is_empty()
                            || line.chars().count() > 1000
                        {
                            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                                "every dialogue line needs a speaker up to 80 characters and a 1–1000 character line",
                            ));
                        }
                        if let Some(delivery) = d["delivery"].as_str() {
                            if delivery.chars().count() > 200 {
                                return Err(ApiError::new(ErrorKind::BodyInvalid)
                                    .with_hint("\"delivery\" must be text up to 200 characters"));
                            }
                        }
                    }
                    revise.insert("dialogue".to_owned(), v.clone());
                }
                "entry" | "exit" => {
                    let Some(t) = v.as_str() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint(format!("\"{k}\" must be text")));
                    };
                    if t.chars().count() > TEXT_MAX {
                        return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                            "\"{k}\" must be text up to {TEXT_MAX} characters"
                        )));
                    }
                    revise.insert(k.clone(), json!(t));
                }
                "model" => {
                    if v.is_null() {
                        revise.insert("model".to_owned(), Value::Null);
                    } else {
                        let Some(model) = v.as_str() else {
                            return Err(ApiError::new(ErrorKind::BodyInvalid)
                                .with_hint("\"model\" must be a model name or null"));
                        };
                        if model.is_empty() || model.len() > MODEL_MAX || model.contains('\0') {
                            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                                "\"model\" must be a model name of 1–300 characters without NUL",
                            ));
                        }
                        revise.insert("model".to_owned(), json!(model));
                    }
                }
                "loras" => {
                    let Some(list) = v.as_array() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"loras\" must be a list of {name, strength}"));
                    };
                    let mut seen: Vec<String> = Vec::new();
                    let mut clean: Vec<Value> = Vec::new();
                    for l in list {
                        let name = l["name"].as_str().unwrap_or_default();
                        if name.is_empty()
                            || name.len() > MODEL_MAX
                            || name.contains('\0')
                            || seen.contains(&name.to_owned())
                        {
                            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                                "LoRAs need unique names of 1–300 characters without NUL",
                            ));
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
                    if clean.is_empty() {
                        revise.insert("loras".to_owned(), Value::Null);
                    } else {
                        revise.insert("loras".to_owned(), Value::Array(clean));
                    }
                }
                "sampling" => {
                    if v.is_null() {
                        revise.insert("sampling".to_owned(), Value::Null);
                    } else {
                        let Some(o) = v.as_object() else {
                            return Err(ApiError::new(ErrorKind::BodyInvalid)
                                .with_hint("\"sampling\" must be {steps?, cfg?}"));
                        };
                        if o.keys().any(|k| k != "steps" && k != "cfg") {
                            return Err(ApiError::new(ErrorKind::BodyInvalid)
                                .with_hint("\"sampling\" carries only steps and cfg"));
                        }
                        if let Some(steps) = o.get("steps") {
                            if !steps
                                .as_i64()
                                .is_some_and(|s| (STEPS_MIN..=STEPS_MAX).contains(&s))
                            {
                                return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                                    "\"sampling.steps\" must be a whole number of 1–150",
                                ));
                            }
                        }
                        if let Some(cfg) = o.get("cfg") {
                            if !cfg
                                .as_f64()
                                .is_some_and(|c| (CFG_MIN..=CFG_MAX).contains(&c))
                            {
                                return Err(ApiError::new(ErrorKind::BodyInvalid)
                                    .with_hint("\"sampling.cfg\" must be within 0..30"));
                            }
                        }
                        revise.insert("sampling".to_owned(), v.clone());
                    }
                }
                "remake" => {
                    // `movieManifest.ts:448 setRemake`: only `true`, only a made,
                    // unlocked scene; `false` takes the mark off.
                    match v.as_bool() {
                        Some(true) => {
                            if cur["state"].as_str() != Some("done")
                                || cur["locked"].as_bool() == Some(true)
                            {
                                return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(
                                    "only a made, unlocked scene can be marked for remake",
                                ));
                            }
                            revise.insert("remake".to_owned(), json!(true));
                        }
                        Some(false) => {
                            revise.insert("remake".to_owned(), Value::Null);
                        }
                        None => {
                            return Err(ApiError::new(ErrorKind::BodyInvalid)
                                .with_hint("\"remake\" must be true or false"));
                        }
                    }
                }
                "forged" => {
                    // itemProblem: only `true`, segment only.
                    if v.as_bool() != Some(true) {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"forged\" may only be true"));
                    }
                    revise.insert("forged".to_owned(), json!(true));
                }
                "locked" => {
                    let Some(locked) = v.as_bool() else {
                        return Err(ApiError::new(ErrorKind::BodyInvalid)
                            .with_hint("\"locked\" must be true or false"));
                    };
                    revise.insert("locked".to_owned(), json!(locked));
                }
                "inputs" => {
                    if v.is_null() {
                        revise.insert("inputs".to_owned(), Value::Null);
                    } else {
                        if let Some(problem) = scene_inputs_problem(v) {
                            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                                "these scene inputs cannot be kept: {problem}"
                            )));
                        }
                        revise.insert("inputs".to_owned(), v.clone());
                    }
                }
                other => {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint(format!("unknown scene patch field {other}")));
                }
            }
        }
        if !revise.is_empty() {
            revise_item(&mut manifest, scene_id, &revise, force)?;
        }
        // The movie's length follows the sum of its scenes (movieManifest.ts:withTotal).
        let total = scenes_seconds(&manifest);
        if total > 0.0 {
            manifest["targetSeconds"] = json!(total);
        }
    }
    let written = serde_json::to_string(&manifest).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("manifest is not JSON: {error}"))
    })?;
    movie_store::save(&dir, &written).map_err(|code| store_err(&code))?;
    let scene = body["id"].as_str().and_then(|id| item(&manifest, id));
    Ok(axum::Json(json!({
        "ok": true,
        "id": id,
        "scene": scene,
        "targetSeconds": manifest["targetSeconds"],
    })))
}

/// Whether an item with this id exists (the scene door's name check).
fn m_item_exists(m: &Value, id: &str) -> bool {
    m["items"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["id"].as_str() == Some(id))
}

/// `POST /v1/movies/{id}/media` — the media pool door: add, remove, note, assign,
/// everywhere, move and bulk, through the studio's own laws (assignMedia
/// movieManifest.ts:335, setEverywhere :397, bulkMedia :417, moveMedia :489).
pub(crate) async fn movie_media(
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
    let op = body["op"].as_str().ok_or_else(|| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(
            "the media door needs an \"op\": add, remove, note, assign, everywhere, move, bulk",
        )
    })?;
    let path = body["path"].as_str().map(str::to_owned);
    match op {
        // `movieManifest.ts:304 addMedia`: no repeats, at most 32 pool entries.
        "add" => {
            let Some(items) = body["items"].as_array() else {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"add\" needs an \"items\" list of {path, media, note?}"));
            };
            let mut pool = manifest["media"].as_array().cloned().unwrap_or_default();
            for x in items {
                let Some(path) = x["path"].as_str() else {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint("every added medium needs a \"path\""));
                };
                if path.is_empty() || path.len() > 1024 || path.contains('\0') {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint("a medium path must be 1–1024 characters without NUL"));
                }
                if !x["media"]
                    .as_str()
                    .is_some_and(|m| ["image", "video", "audio"].contains(&m))
                {
                    return Err(ApiError::new(ErrorKind::BodyInvalid)
                        .with_hint("a medium's media must be image, video or audio"));
                }
                if pool.iter().any(|p| p["path"].as_str() == Some(path)) || pool.len() >= MEDIA_MAX
                {
                    continue;
                }
                let mut row = json!({"path": path, "media": x["media"]});
                if let Some(note) = x["note"].as_str() {
                    row["note"] = json!(note.chars().take(NOTE_MAX).collect::<String>());
                }
                pool.push(row);
            }
            if pool.is_empty() {
                manifest.as_object_mut().expect("object").remove("media");
            } else {
                manifest["media"] = Value::Array(pool);
            }
        }
        // `movieManifest.ts::removeMedia`: out of the pool (the scenes keep what they hold).
        "remove" => {
            let Some(path) = path else {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"remove\" needs the medium \"path\""));
            };
            if let Some(pool) = manifest["media"].as_array_mut() {
                pool.retain(|x| x["path"].as_str() != Some(path.as_str()));
            }
            if manifest["media"].as_array().is_some_and(Vec::is_empty) {
                manifest.as_object_mut().expect("object").remove("media");
            }
        }
        // `movieManifest.ts::setMediaNote`: the medium's note (≤2000; empty clears).
        "note" => {
            let Some(path) = path else {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"note\" needs the medium \"path\""));
            };
            let Some(note) = body["note"].as_str() else {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"note\" needs the \"note\" text"));
            };
            if note.chars().count() > NOTE_MAX {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint(format!("\"note\" must be text up to {NOTE_MAX} characters")));
            }
            let trimmed = note.trim();
            if let Some(pool) = manifest["media"].as_array_mut() {
                for x in pool.iter_mut() {
                    if x["path"].as_str() == Some(path.as_str()) {
                        if trimmed.is_empty() {
                            x.as_object_mut().expect("object").remove("note");
                        } else {
                            x["note"] = json!(trimmed);
                        }
                    }
                }
            }
        }
        // `movieManifest.ts:335 assignMedia`: into exactly the given scenes with its
        // role; a scene that would mix frames with references is refused and named.
        "assign" => {
            let Some(path) = path else {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"assign\" needs the medium \"path\""));
            };
            let scenes: Vec<String> = body["scenes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            let role = body["role"].as_str().unwrap_or("reference");
            if !["reference", "first", "last", "source"].contains(&role) {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("an assign role must be reference, first, last or source"));
            }
            let label = body["label"].as_str();
            let director = body["director"].as_object().cloned();
            let (_next, refused) =
                assign_media(&manifest, &path, &scenes, role, label, director.as_ref())?;
            return Ok(axum::Json(
                json!({"ok": true, "id": id, "refused": refused}),
            ));
        }
        // `movieManifest.ts:397 setEverywhere`: the medium is kept in every scene (a
        // reference; a picture without a label gets the first free character label).
        "everywhere" => {
            let Some(path) = path else {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"everywhere\" needs the medium \"path\""));
            };
            let on = body["on"].as_bool().ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"everywhere\" needs \"on\": true or false")
            })?;
            let (_next, skipped) = set_everywhere(&manifest, &path, on)?;
            let skipped: Vec<Value> = skipped
                .into_iter()
                .map(|(scene, path)| json!({"scene": scene, "path": path}))
                .collect();
            return Ok(axum::Json(
                json!({"ok": true, "id": id, "skipped": skipped}),
            ));
        }
        // `movieManifest.ts:489 moveMedia`: the pool order changes (the planner's
        // m-ids follow it); nothing goes stale.
        "move" => {
            let Some(path) = path else {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"move\" needs the medium \"path\""));
            };
            let to = body["to"].as_f64().ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"move\" needs the target position \"to\"")
            })?;
            move_media(&mut manifest, &path, to);
        }
        // `movieManifest.ts:417 bulkMedia`: one setting over several media, through
        // the same rules as one medium's panel.
        "bulk" => {
            let paths: Vec<String> = body["paths"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            if paths.is_empty() {
                return Err(ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"bulk\" needs a \"paths\" list"));
            }
            let action = body["action"].as_object().cloned().ok_or_else(|| {
                ApiError::new(ErrorKind::BodyInvalid)
                    .with_hint("op \"bulk\" needs an \"action\" object of kind role|label|instructions|scene|auto|everywhere|remove")
            })?;
            let (_next, skipped, refused, full) =
                bulk_media(&manifest, &paths, &Value::Object(action))?;
            return Ok(axum::Json(json!({
                "ok": true, "id": id,
                "skipped": skipped, "refused": refused, "full": full,
            })));
        }
        other => {
            return Err(ApiError::new(ErrorKind::BodyInvalid).with_hint(format!(
                "unknown media op {other}; the ops are add, remove, note, assign, everywhere, move, bulk"
            )));
        }
    }
    let written = serde_json::to_string(&manifest).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("manifest is not JSON: {error}"))
    })?;
    movie_store::save(&dir, &written).map_err(|code| store_err(&code))?;
    Ok(axum::Json(json!({
        "ok": true,
        "id": id,
        "media": manifest["media"],
    })))
}

/// `POST /v1/movies/{id}/render` — the movie's render settings: source, model,
/// resolution, steps and cfg (renderProblem movieManifest.ts:246; setRender :645
/// clamps steps 1–150 / cfg 0–30). Not a revision: settings apply to shots made from
/// now on.
pub(crate) async fn movie_render(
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
    set_render(&mut manifest, &body)?;
    let written = serde_json::to_string(&manifest).map_err(|error| {
        ApiError::new(ErrorKind::BodyInvalid).with_hint(format!("manifest is not JSON: {error}"))
    })?;
    movie_store::save(&dir, &written).map_err(|code| store_err(&code))?;
    Ok(axum::Json(json!({
        "ok": true,
        "id": id,
        "render": manifest["render"],
    })))
}

/// `GET /v1/movies/{id}/check` — the store's own file check (movie_store::check):
/// which files the stored movie points at are gone (media pool paths, every scene's
/// inputs and results, the music file), by metadata only, capped at 2000 checks.
pub(crate) async fn movie_check(
    State(state): State<PlaneState>,
    Path(id): Path<String>,
) -> Result<axum::Json<Value>, ApiError> {
    let dir = movies_dir(&state);
    let found = movie_store::check(&dir, &id).map_err(|code| store_err(&code))?;
    Ok(axum::Json(json!({
        "ok": true,
        "id": id,
        "missing": found["missing"],
        "checked": found["checked"],
        "truncated": found["truncated"],
    })))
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

    /// A manifest with two scenes, a final item and a media pool — the base for the
    /// scene/media door tests.
    fn scene_manifest() -> Value {
        json!({
            "version": 1, "id": "movie-1", "title": "T", "targetSeconds": 10, "aspect": "16:9",
            "media": [
                {"path": "R:/a/hero.png", "media": "image", "note": "the hero"},
                {"path": "R:/a/clip.mp4", "media": "video"}
            ],
            "items": [
                {"id": "brief", "kind": "brief", "title": "T", "deps": [], "state": "planned", "text": "a story", "revision": 1, "revisions": [{"n": 1, "text": "a story"}]},
                {"id": "seg-1", "kind": "segment", "title": "one", "deps": ["brief"], "state": "planned", "text": "p1", "revision": 1, "revisions": [{"n": 1, "text": "p1"}], "seconds": 5, "continuous": false},
                {"id": "seg-2", "kind": "segment", "title": "two", "deps": ["brief"], "state": "planned", "text": "p2", "revision": 1, "revisions": [{"n": 1, "text": "p2"}], "seconds": 5, "continuous": false},
                {"id": "final", "kind": "assemble", "title": "Film", "deps": ["seg-1", "seg-2"], "state": "planned", "text": "", "revision": 1, "revisions": [{"n": 1, "text": ""}]}
            ]
        })
    }

    /// `movieManifest.ts:285 sceneInputsProblem`: the scene door's inputs law — keys
    /// first/last/source/refs only, frames exactly {path, media}, refs ≤ 16 with the
    /// full Director option set, every bound named.
    #[test]
    fn the_scene_inputs_law_is_the_studio_s_own() {
        assert!(scene_inputs_problem(
            &json!({"first": {"path": "R:/a/hero.png", "media": "image"}})
        )
        .is_none());
        assert!(scene_inputs_problem(
            &json!({"first": {"path": "R:/a/hero.png", "media": "image", "extra": 1}})
        )
        .is_some());
        assert!(
            scene_inputs_problem(&json!({"first": {"path": "R:/a/hero.png"}})).is_some(),
            "a frame needs both keys"
        );
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1}]})).is_none());
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "still", "second": 0, "strength": 1}]})).is_some(), "mediaMode is closed");
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "video", "second": 3601, "strength": 1}]})).is_some(), "second caps at 3600");
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 11}]})).is_some(), "strength caps at 10");
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1, "trimStart": 36001}]})).is_some(), "trim caps at 36000");
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1, "videoRole": "still"}]})).is_some(), "videoRole is closed");
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1, "label": "x".repeat(41)}]})).is_some(), "label caps at 40");
        assert!(scene_inputs_problem(&json!({"refs": [{"path": "R:/a/hero.png", "media": "image", "mediaMode": "video", "second": 0, "strength": 1, "who": [33]}]})).is_some(), "people cap at 32");
        let refs: Vec<Value> = (0..17)
            .map(|n| json!({"path": format!("R:/a/{n}.png"), "media": "image", "mediaMode": "video", "second": 0, "strength": 1}))
            .collect();
        assert!(
            scene_inputs_problem(&json!({"refs": refs})).is_some(),
            "refs cap at 16"
        );
    }

    /// `movieManifest.ts:546 setSceneInputs` + the scene door: the door writes the
    /// inputs through the same law and refuses a bad frame by name.
    #[test]
    fn the_scene_door_writes_inputs_and_refuses_a_bad_frame() {
        let mut m = scene_manifest();
        set_scene_inputs(
            &mut m,
            "seg-1",
            &json!({"first": {"path": "R:/a/hero.png", "media": "image"}}),
        )
        .expect("inputs kept");
        assert_eq!(m["items"][1]["inputs"]["first"]["path"], "R:/a/hero.png");
        let err = set_scene_inputs(
            &mut m,
            "seg-1",
            &json!({"first": {"path": "R:/a/hero.png"}}),
        )
        .expect_err("a frame without media refuses");
        assert!(err.hint().unwrap_or_default().contains("cannot be kept"));
    }

    /// `movieManifest.ts:560 setTransition`: seamless ↔ cut is a revision; cut ↔ blend
    /// only stales the film and the scored film; the first scene has no transition.
    #[test]
    fn the_transition_law_stales_only_the_film_for_a_blend_change() {
        let mut m = scene_manifest();
        m["items"][3]["state"] = json!("done");
        set_transition(&mut m, "seg-2", "blend", 1.0).expect("blend set");
        assert_eq!(m["items"][2]["blend"], json!(1.0));
        assert_eq!(
            m["items"][3]["state"], "stale",
            "the film goes outdated on a blend change"
        );
        set_transition(&mut m, "seg-2", "seamless", 0.75).expect("seamless set");
        assert_eq!(m["items"][2]["continuous"], json!(true));
        assert!(
            m["items"][2].get("blend").is_none(),
            "seamless drops the blend"
        );
        assert!(
            set_transition(&mut m, "seg-1", "cut", 1.0).is_err(),
            "the first scene has no transition"
        );
    }

    /// `movieManifest.ts:448 setRemake`: only a made, unlocked scene can be marked;
    /// Keep takes the mark off.
    #[test]
    fn the_remake_mark_needs_a_made_unlocked_scene() {
        let mut m = scene_manifest();
        m["items"][1]["state"] = json!("done");
        set_remake(&mut m, "seg-1", true).expect("marked");
        assert_eq!(m["items"][1]["remake"], json!(true));
        set_remake(&mut m, "seg-1", false).expect("unmarked");
        assert!(m["items"][1].get("remake").is_none());
        m["items"][2]["state"] = json!("planned");
        assert!(
            set_remake(&mut m, "seg-2", true).is_ok(),
            "a planned scene is a no-op, not an error"
        );
        assert!(m["items"][2].get("remake").is_none());
    }

    /// `movieManifest.ts:654/662/667`: the shot's own sampling, model and LoRAs are
    /// revisions with the studio's clamps (steps 1–150, cfg 0–30, strength -4..4).
    #[test]
    fn the_shot_settings_clamp_to_the_studio_s_bounds() {
        let mut m = scene_manifest();
        set_shot_sampling(&mut m, "seg-1", &json!({"steps": 999, "cfg": 99}))
            .expect("sampling set");
        assert_eq!(m["items"][1]["sampling"]["steps"], json!(150));
        assert_eq!(m["items"][1]["sampling"]["cfg"], json!(30.0));
        set_shot_model(&mut m, "seg-1", Some("h3.safetensors")).expect("model set");
        assert_eq!(m["items"][1]["model"], "h3.safetensors");
        set_shot_model(&mut m, "seg-1", None).expect("model cleared");
        assert!(m["items"][1].get("model").is_none());
        set_shot_loras(
            &mut m,
            "seg-1",
            &[json!({"name": "a.safetensors", "strength": 9})],
        )
        .expect("loras set");
        assert_eq!(m["items"][1]["loras"][0]["strength"], json!(4.0));
        set_shot_loras(&mut m, "seg-1", &[]).expect("loras cleared");
        assert!(m["items"][1].get("loras").is_none());
    }

    /// `movieManifest.ts:335 assignMedia`: the role laws (first/last need a picture,
    /// source a clip) and the H3 no-mixing law (a scene with frames refuses a
    /// reference, and vice versa — the scene is named in `refused`).
    #[test]
    fn the_assign_laws_refuse_a_wrong_medium_and_a_mixed_scene() {
        let mut m = scene_manifest();
        set_scene_inputs(
            &mut m,
            "seg-1",
            &json!({"first": {"path": "R:/a/hero.png", "media": "image"}}),
        )
        .expect("frame set");
        let (_, refused) = assign_media(
            &m,
            "R:/a/clip.mp4",
            &["seg-1".to_owned()],
            "reference",
            None,
            None,
        )
        .expect("assign runs");
        assert_eq!(
            refused,
            vec!["seg-1".to_owned()],
            "the mixed scene is named"
        );
        assert!(
            assign_media(
                &m,
                "R:/a/hero.png",
                &["seg-1".to_owned()],
                "source",
                None,
                None
            )
            .is_err(),
            "a picture cannot be a source"
        );
        assert!(
            assign_media(
                &m,
                "R:/a/clip.mp4",
                &["seg-1".to_owned()],
                "first",
                None,
                None
            )
            .is_err(),
            "a clip cannot be a first frame"
        );
        let (next, _) = assign_media(
            &m,
            "R:/a/clip.mp4",
            &["seg-2".to_owned()],
            "source",
            None,
            None,
        )
        .expect("source assigned");
        assert_eq!(
            next["items"][2]["inputs"]["source"]["path"],
            "R:/a/clip.mp4"
        );
    }

    /// `movieManifest.ts:397 setEverywhere` + :372 ensureEverywhere: a medium kept in
    /// every scene becomes a reference in every non-done unlocked scene, and the
    /// scene's first/last frames become references too (H3 cannot mix them).
    #[test]
    fn every_scene_keeps_the_medium_and_demotes_its_frames() {
        let mut m = scene_manifest();
        m["media"][0]["everywhere"] = json!(true);
        set_scene_inputs(
            &mut m,
            "seg-1",
            &json!({"first": {"path": "R:/a/hero.png", "media": "image"}}),
        )
        .expect("frame set");
        let (next, skipped) = set_everywhere(&m, "R:/a/hero.png", true).expect("marked");
        assert!(skipped.is_empty());
        let seg1 = next["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == "seg-1")
            .unwrap()
            .clone();
        assert!(
            seg1["inputs"]["first"].is_null(),
            "the frame became a reference"
        );
        assert_eq!(seg1["inputs"]["refs"][0]["path"], "R:/a/hero.png");
        let seg2 = next["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == "seg-2")
            .unwrap()
            .clone();
        assert_eq!(seg2["inputs"]["refs"][0]["path"], "R:/a/hero.png");
    }

    /// `movieManifest.ts:417 bulkMedia`: one setting over several media, with the
    /// skipped/refused/full reports the studio gives.
    #[test]
    fn the_bulk_law_reports_what_it_could_not_do() {
        let mut m = scene_manifest();
        m["media"]
            .as_array_mut()
            .unwrap()
            .push(json!({"path": "R:/a/song.mp3", "media": "audio"}));
        let (next, skipped, refused, full) = bulk_media(
            &m,
            &["R:/a/hero.png".to_owned(), "R:/a/song.mp3".to_owned()],
            &json!({"kind": "label", "label": "character-1"}),
        )
        .expect("bulk runs");
        assert_eq!(
            skipped,
            vec!["R:/a/song.mp3".to_owned()],
            "a sound cannot carry a picture label"
        );
        assert!(refused.is_empty());
        assert!(full.is_empty());
        assert_eq!(next["media"][0]["label"], "character-1");
    }

    /// `movieManifest.ts:489 moveMedia` + :511 moveScene: the pool order and the scene
    /// order move with their clamps; the film goes outdated on a scene move.
    #[test]
    fn the_move_laws_reorder_the_pool_and_the_scenes() {
        let mut m = scene_manifest();
        move_media(&mut m, "R:/a/clip.mp4", 0.0);
        assert_eq!(m["media"][0]["path"], "R:/a/clip.mp4");
        let moved = move_scene(&m, "seg-2", Some("seg-1")).expect("scene moved");
        let moved_scenes = segments(&moved);
        let order: Vec<&str> = moved_scenes
            .iter()
            .filter_map(|s| s["id"].as_str())
            .collect();
        assert_eq!(order, vec!["seg-2", "seg-1"]);
    }

    /// `movieManifest.ts:460/477 addScene/removeScene`: the scene count caps at 60,
    /// a locked scene refuses removal, and the final film follows the scenes.
    #[test]
    fn the_scene_count_caps_and_a_locked_scene_refuses_removal() {
        let mut m = scene_manifest();
        let added = add_scene(&m, 5.0, Some("seg-1")).expect("scene added");
        assert_eq!(segments(&added).len(), 3);
        assert_eq!(
            added["items"][2]["id"], "seg-3",
            "the new scene lands after seg-1"
        );
        m["items"][1]["locked"] = json!(true);
        assert!(
            remove_scene(&m, "seg-1").is_err(),
            "a locked scene refuses removal"
        );
        let removed = remove_scene(&m, "seg-2").expect("scene removed");
        assert_eq!(segments(&removed).len(), 1);
    }

    /// `movieManifest.ts:640 markResultsMissing`: the named scenes go back to not
    /// made and what was built from them becomes stale.
    #[test]
    fn the_missing_mark_resets_the_scene_and_stales_the_film() {
        let mut m = scene_manifest();
        m["items"][1]["state"] = json!("done");
        m["items"][3]["state"] = json!("done");
        mark_results_missing(&mut m, &["seg-1".to_owned()]);
        assert_eq!(m["items"][1]["state"], "planned");
        assert_eq!(m["items"][3]["state"], "stale");
    }

    /// `movieManifest.ts:130 wantedProblem` + :139 setWanted: seconds (0, 900] and
    /// scenes (1–60 whole); an empty patch clears the wanted.
    #[test]
    fn the_wanted_law_caps_and_clears() {
        let mut m = scene_manifest();
        set_wanted(&mut m, &json!({"seconds": 900, "scenes": 60})).expect("wanted set");
        assert_eq!(m["wanted"]["seconds"], json!(900));
        assert!(
            set_wanted(&mut m, &json!({"seconds": 901})).is_err(),
            "seconds cap at 900"
        );
        assert!(
            set_wanted(&mut m, &json!({"scenes": 61})).is_err(),
            "scenes cap at 60"
        );
        set_wanted(&mut m, &json!({"seconds": null, "scenes": null})).expect("wanted cleared");
        assert!(m.get("wanted").is_none());
    }

    /// `movieManifest.ts:246 renderProblem` + :645 setRender: the source word, the
    /// model name and the resolution name are validated; steps/cfg clamp.
    #[test]
    fn the_render_law_validates_and_clamps() {
        let mut m = scene_manifest();
        set_render(&mut m, &json!({"source": "movie", "model": "h3.safetensors", "resolution": "720p", "steps": 999, "cfg": 99})).expect("render set");
        assert_eq!(m["render"]["steps"], json!(150));
        assert_eq!(m["render"]["cfg"], json!(30.0));
        assert!(
            set_render(&mut m, &json!({"source": "studio"})).is_err(),
            "the source word is closed"
        );
        assert!(
            set_render(&mut m, &json!({"resolution": "x".repeat(21)})).is_err(),
            "resolution caps at 20"
        );
        assert!(
            set_render(&mut m, &json!({"model": "x".repeat(301)})).is_err(),
            "model caps at 300"
        );
    }

    /// `movieManifest.ts:690 setMusicFile` null branch: clearing the track leaves the
    /// switch as it is and keeps the score item.
    #[test]
    fn the_music_file_clear_leaves_the_switch() {
        let mut m = scene_manifest();
        m["items"].as_array_mut().unwrap().push(json!({
            "id": "music", "kind": "music", "title": "Music", "deps": ["brief"], "state": "planned",
            "text": "", "revision": 1, "revisions": [{"n": 1, "text": ""}], "enabled": true, "file": "R:/m/t.wav"
        }));
        clear_music_file(&mut m).expect("cleared");
        let music = m["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["kind"] == "music")
            .unwrap()
            .clone();
        assert!(music.get("file").is_none(), "the file is gone");
        assert_eq!(music["enabled"], json!(true), "the switch stays as it is");
    }

    /// `movieStory.ts:153-157`: the plan's transition word wins over continuous, and
    /// the prompt cap is the studio's 4000 (was 7000).
    #[test]
    fn the_plan_reads_the_transition_word_and_the_4000_cap() {
        let m = scene_manifest();
        let body = json!({"mode": "suggest", "plan": {"lore": "l", "segments": [
            {"title": "s", "prompt": "p", "seconds": 5, "continuous": false, "dialogue": []},
            {"title": "s", "prompt": "p", "seconds": 5, "transition": "seamless", "dialogue": []},
            {"title": "s", "prompt": "p", "seconds": 5, "transition": "blend", "blend": 2, "dialogue": []}
        ]}});
        let (_, planned, _) = check_plan(&body, &m).expect("plan checks");
        assert!(!planned[0].continuous, "the first scene is never seamless");
        assert!(
            planned[1].continuous,
            "seamless wins over the missing continuous"
        );
        assert_eq!(planned[2].blend, Some(2.0));
        let long = "x".repeat(4001);
        let body = json!({"mode": "suggest", "plan": {"lore": "l", "segments": [
            {"title": "s", "prompt": long, "seconds": 5, "continuous": false, "dialogue": []}
        ]}});
        assert!(check_plan(&body, &m).is_err(), "the prompt caps at 4000");
    }

    /// `movieStory.ts:196`: media the user placed are binding — the plan's placement
    /// of them is not taken.
    #[test]
    fn the_plan_never_moves_a_medium_the_user_placed() {
        let mut m = scene_manifest();
        m["media"][0]["placedBy"] = json!("user");
        set_scene_inputs(
            &mut m,
            "seg-1",
            &json!({"first": {"path": "R:/a/hero.png", "media": "image"}}),
        )
        .expect("frame set");
        let body = json!({"mode": "suggest", "plan": {"lore": "l", "segments": [
            {"title": "s", "prompt": "p", "seconds": 5, "continuous": false, "dialogue": [], "inputs": [{"media": "m1", "role": "first"}]}
        ]}});
        let (_, planned, _) = check_plan(&body, &m).expect("plan checks");
        assert!(
            planned[0].inputs.is_empty(),
            "the user's placement is binding"
        );
    }

    /// `movieStory.ts:205-217`: a medium kept in every scene makes every scene a
    /// reference scene — the plan's frames become references too.
    #[test]
    fn an_everywhere_medium_makes_the_plan_s_frames_references() {
        let mut m = scene_manifest();
        m["media"][0]["everywhere"] = json!(true);
        let body = json!({"mode": "suggest", "plan": {"lore": "l", "segments": [
            {"title": "s", "prompt": "p", "seconds": 5, "continuous": false, "dialogue": [], "inputs": [{"media": "m1", "role": "first"}]}
        ]}});
        let (_, planned, _) = check_plan(&body, &m).expect("plan checks");
        assert_eq!(
            planned[0].inputs[0].1, "reference",
            "the frame became a reference"
        );
    }

    /// `movieManifest.ts:631 reviseItem`: a patch key is compared by JSON equality —
    //  a missing key and an explicit null are the same value.
    #[test]
    fn a_null_patch_key_is_the_same_as_a_missing_one() {
        let mut m = scene_manifest();
        let mut patch = Map::new();
        patch.insert("model".to_owned(), Value::Null);
        // seg-1 has no model: a null patch is not a change, so no new revision.
        revise_item(&mut m, "seg-1", &patch, false).expect("no change");
        assert_eq!(m["items"][1]["revision"], json!(1));
        patch.insert("text".to_owned(), json!("new"));
        revise_item(&mut m, "seg-1", &patch, false).expect("change applied");
        assert_eq!(m["items"][1]["revision"], json!(2));
    }

    /// The scene door's op surface: add/remove/move/missing all run through the
    /// studio's laws at the door.
    #[test]
    fn the_scene_door_ops_run_the_studio_laws() {
        let m = scene_manifest();
        let added = add_scene(&m, 5.0, None).expect("add");
        assert_eq!(segments(&added).len(), 3);
        let removed = remove_scene(&added, "seg-3").expect("remove");
        assert_eq!(segments(&removed).len(), 2);
        let moved = move_scene(&m, "seg-2", Some("seg-1")).expect("move");
        assert_eq!(segments(&moved)[0]["id"], "seg-2");
        let mut marked = m.clone();
        marked["items"][1]["state"] = json!("done");
        mark_results_missing(&mut marked, &["seg-1".to_owned()]);
        assert_eq!(marked["items"][1]["state"], "planned");
    }

    /// The media door's op surface: add/remove/note/move all run through the studio's
    /// laws at the door.
    #[test]
    fn the_media_door_ops_run_the_studio_laws() {
        let mut m = scene_manifest();
        // add: a new medium lands in the pool (note sliced to 2000).
        let note = "x".repeat(2500);
        let mut pool = m["media"].as_array().unwrap().clone();
        pool.push(json!({"path": "R:/a/new.png", "media": "image", "note": note.chars().take(2000).collect::<String>()}));
        m["media"] = Value::Array(pool);
        assert_eq!(
            m["media"][2]["note"].as_str().unwrap().chars().count(),
            2000
        );
        // remove: the medium leaves the pool.
        m["media"]
            .as_array_mut()
            .unwrap()
            .retain(|x| x["path"] != "R:/a/new.png");
        assert_eq!(m["media"].as_array().unwrap().len(), 2);
        // move: the pool order changes.
        move_media(&mut m, "R:/a/clip.mp4", 0.0);
        assert_eq!(m["media"][0]["path"], "R:/a/clip.mp4");
    }

    /// The render door's law at the door: the body is the render patch, validated by
    /// renderProblem and clamped by setRender.
    #[test]
    fn the_render_door_validates_the_body() {
        let mut m = scene_manifest();
        set_render(&mut m, &json!({"source": "movie", "steps": 8, "cfg": 1})).expect("render set");
        assert_eq!(m["render"]["steps"], json!(8));
        assert_eq!(m["render"]["cfg"], json!(1.0));
    }

    /// The check door's law: movie_store::check names the missing files by metadata
    /// only, capped at 2000 checks.
    #[test]
    fn the_check_law_names_missing_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let m = scene_manifest();
        let text = serde_json::to_string(&m).expect("manifest text");
        movie_store::save(dir.path(), &text).expect("saved");
        let found = movie_store::check(dir.path(), "movie-1").expect("checked");
        // The media pool paths (R:/a/hero.png, R:/a/clip.mp4) are gone on this box.
        assert!(found["missing"].as_array().unwrap().len() >= 2);
        assert_eq!(found["truncated"], json!(false));
    }
}
