//! Movie Maker manifest store (UX-22d1): bounded, atomic save and validated reopen of the versioned movie manifest
//! (`src/lib/movieManifest.ts`) under `<app data>/movies/<id>.movie.json`. It stores and returns the manifest text and
//! nothing else: it never submits a job, resubmits in-flight work or grants file access, so a reopened movie is inert
//! until the user resumes it. The structural rules mirror the TypeScript validator (the frontend validates again).
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

const VERSION: u64 = 1;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ITEMS: usize = 400;
const MAX_DEPS: usize = 64;
const MAX_REVISIONS: usize = 20;
const MAX_TEXT: usize = 20_000;
const MAX_MOVIES: usize = 500;
const SUFFIX: &str = ".movie.json";
const KINDS: [&str; 7] = [
    "brief", "story", "voice", "music", "segment", "assemble", "score",
];
const MAX_REFS: usize = 16;
const MAX_MEDIA: usize = 32;
const MAX_DIALOGUE: usize = 32;
const MAX_LORAS: usize = crate::jobs::MAX_RUN_LORAS;
const STATES: [&str; 4] = ["planned", "done", "stale", "failed"];

const MEDIA: [&str; 3] = ["image", "video", "audio"];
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
fn path_ok(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|p| (1..=1024).contains(&p.len()) && !p.contains('\0'))
}
fn media_ok(v: &Value) -> bool {
    path_ok(&v["path"]) && v["media"].as_str().is_some_and(|m| MEDIA.contains(&m))
}
fn in_range(v: &Value, lo: f64, hi: f64) -> bool {
    v.as_f64()
        .is_some_and(|x| x.is_finite() && (lo..=hi).contains(&x))
}
fn opt_text(v: Option<&Value>, max: usize) -> bool {
    v.is_none_or(|t| t.as_str().is_some_and(|t| t.chars().count() <= max))
}
/// Same rules as `movieManifest.ts::sceneInputsProblem`: typed, bounded, no unknown keys.
fn scene_inputs_problem(v: &Value) -> Option<&'static str> {
    let Some(o) = v.as_object() else {
        return Some("bad scene inputs");
    };
    if o.keys().any(|k| {
        ![
            "first",
            "last",
            "source",
            "sourceStrength",
            "refs",
            "refmods",
        ]
        .contains(&k.as_str())
    }) {
        return Some("bad scene inputs");
    }
    for k in ["first", "last", "source"] {
        if let Some(m) = o.get(k) {
            if !media_ok(m) || m.as_object().is_none_or(|m| m.len() != 2) {
                return Some("bad scene inputs");
            }
        }
    }
    // How closely an LTX scene follows its source clip.
    if o.get("sourceStrength")
        .is_some_and(|s| !in_range(s, 0.0, 1.0) || !o.contains_key("source"))
    {
        return Some("bad scene inputs");
    }
    // RefMods stand beside references, never beside a frame.
    if o.get("refmods").is_some_and(|r| {
        !refmods_ok(r)
            || (r.as_array().is_some_and(|a| !a.is_empty())
                && ["first", "last", "source"]
                    .iter()
                    .any(|k| o.contains_key(*k)))
    }) {
        return Some("bad scene inputs");
    }
    let refs = o.get("refs")?;
    let Some(refs) = refs.as_array() else {
        return Some("bad scene inputs");
    };
    if refs.len() > MAX_REFS {
        return Some("bad scene inputs");
    }
    for r in refs {
        let Some(ro) = r.as_object() else {
            return Some("bad scene inputs");
        };
        let ok = media_ok(r)
            && ro.keys().all(|k| REF_KEYS.contains(&k.as_str()))
            && r["mediaMode"]
                .as_str()
                .is_some_and(|m| ["video", "audio", "video_audio"].contains(&m))
            && in_range(&r["second"], 0.0, 3600.0)
            && in_range(&r["strength"], 0.0, 10.0)
            && ["trimStart", "trimEnd", "sourceDuration"]
                .iter()
                .all(|k| ro.get(*k).is_none_or(|t| in_range(t, 0.0, 36000.0)))
            && ro.get("videoRole").is_none_or(|v| {
                v.as_str()
                    .is_some_and(|v| ["motion", "one_motion"].contains(&v))
            })
            && opt_text(ro.get("label"), 40)
            && ["instructions", "keep", "drop", "description"]
                .iter()
                .all(|k| opt_text(ro.get(*k), 4000))
            && people_ok(ro);
        if !ok {
            return Some("bad scene inputs");
        }
    }
    None
}

/// Same rules as `movieManifest.ts::refmodsOk`: up to eight different names, strength in (0, 1], a bounded description, known kinds.
fn refmods_ok(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        let names: HashSet<&str> = a.iter().filter_map(|r| r["name"].as_str()).collect();
        a.len() <= 8
            && names.len() == a.len()
            && a.iter().all(|r| {
                r.as_object().is_some_and(|o| {
                    o.keys()
                        .all(|k| ["name", "strength", "description", "kinds"].contains(&k.as_str()))
                }) && r["name"]
                    .as_str()
                    .is_some_and(|n| (1..=300).contains(&n.chars().count()) && !n.contains('\0'))
                    && r["strength"].as_f64().is_some_and(|s| s > 0.0 && s <= 1.0)
                    && r["description"]
                        .as_str()
                        .is_some_and(|d| d.encode_utf16().count() <= 2000)
                    && r.get("kinds").is_none_or(|k| {
                        k.as_array().is_some_and(|k| {
                            k.len() <= 3
                                && k.iter().all(|k| {
                                    matches!(k.as_str(), Some("image" | "video" | "audio"))
                                })
                        })
                    })
            })
    })
}
/// A LoRA list of a scene, the music or the whole movie: named once each, strength within the limits.
fn loras_ok(l: &Value) -> bool {
    l.as_array().is_some_and(|a| {
        let names: HashSet<&str> = a
            .iter()
            .filter_map(|x| x.get("name").and_then(Value::as_str))
            .collect();
        a.len() <= MAX_LORAS
            && names.len() == a.len()
            && a.iter().all(|x| {
                x.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| (1..=300).contains(&n.len()) && !n.contains('\0'))
                    && x.get("strength")
                        .and_then(Value::as_f64)
                        .is_some_and(|s| s.is_finite() && (-4.0..=4.0).contains(&s))
                    && opt_text(x.get("trigger"), 200)
            })
    })
}
/// A Dial Rack: at most eight rows the video compiler accepts.
fn dials_ok(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        a.len() <= 8
            && a.iter()
                .all(|r| crate::jobs_video::validate_dial_row(r).is_ok())
    })
}

/// Director people of a reference or a pool medium: characters 1–32 (`who`), their order axis and per-person boxes.
fn people_ok(o: &serde_json::Map<String, Value>) -> bool {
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

/// Same rules as `movieManifest.ts::samplingProblem`: optional whole Steps 1–150 and CFG 0–30, the given extra keys, nothing else.
fn sampling_ok(v: &Value, extra: &[&str]) -> bool {
    v.as_object().is_some_and(|o| {
        o.keys()
            .all(|k| k == "steps" || k == "cfg" || extra.contains(&k.as_str()))
            && o.get("steps")
                .is_none_or(|s| s.as_u64().is_some_and(|s| (1..=150).contains(&s)))
            && o.get("cfg").is_none_or(|c| in_range(c, 0.0, 30.0))
    })
}
/// Same rules as `movieManifest.ts::renderProblem`.
fn render_ok(v: &Value) -> bool {
    sampling_ok(v, &["source", "model", "family", "resolution", "dials", "loras", "speed"])
        && v.get("speed").is_none_or(|s| s == "normal" || s == "fast" || s == "overdrive")
        && v.get("dials").is_none_or(dials_ok)
        && v.get("loras").is_none_or(loras_ok)
        && v["source"]
            .as_str()
            .is_some_and(|s| s == "movie" || s == "generate")
        && v.get("model").is_none_or(|m| {
            m.as_str()
                .is_some_and(|m| (1..=300).contains(&m.len()) && !m.contains('\0'))
        })
        // A default model that is not MiniMax H3 is always named together with its family.
        && v.get("family").is_none_or(|f| {
            matches!(f.as_str(), Some("ltx-2" | "ltx-2.5")) && v.get("model").is_some()
        })
        && v.get("resolution")
            .is_none_or(|r| r.as_str().is_some_and(|r| (1..=20).contains(&r.len())))
}
/// Music-only settings: lyrics, ACE-Step tempo and lyrics language, the preset id, the song (vocals) flag and the music-on switch.
fn music_settings_ok(i: &Value) -> bool {
    let lower = |v: &Value, lo: usize, hi: usize, digits: bool| {
        v.as_str().is_some_and(|s| {
            (lo..=hi).contains(&s.len())
                && s.bytes().all(|b| {
                    b.is_ascii_lowercase() || (digits && (b.is_ascii_digit() || b == b'-'))
                })
        })
    };
    opt_text(i.get("lyrics"), 4000)
        // The words of the chosen song with their times (`[mm:ss.xx] words` per line).
        && opt_text(i.get("timed"), 20_000)
        && i.get("fileSeconds").is_none_or(|s| in_range(s, 0.0, 86_400.0))
        && i.get("bpm")
            .is_none_or(|b| b.as_u64().is_some_and(|b| (10..=300).contains(&b)))
        && i.get("language").is_none_or(|l| lower(l, 2, 8, false))
        && i.get("preset").is_none_or(|p| lower(p, 1, 60, true))
        && i.get("vocals").is_none_or(Value::is_boolean)
        // Legacy track length (0.3.57 drafts; ignored, the track follows the film).
        && i.get("trackSeconds").is_none_or(|v| v.as_u64().is_some_and(|v| (1..=600).contains(&v)))
        // *Add music to the film*: only `true` is stored (absent = no music).
        && i.get("enabled").is_none_or(|v| v.as_bool() == Some(true))
}

fn id_ok(s: &str) -> bool {
    (1..=80).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn text_ok(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.chars().count() <= MAX_TEXT && !s.contains('\0'))
}
fn positive(v: Option<&Value>) -> bool {
    v.and_then(Value::as_f64)
        .is_some_and(|n| n.is_finite() && n > 0.0)
}

/// The first structural problem of a manifest, as a fixed message that never echoes manifest text.
pub fn problem(m: &Value) -> Option<&'static str> {
    let Some(o) = m.as_object() else {
        return Some("manifest is not an object");
    };
    if o.get("version").and_then(Value::as_u64) != Some(VERSION) {
        return Some("unsupported manifest version");
    }
    if !o.get("id").and_then(Value::as_str).is_some_and(id_ok)
        || !o.get("title").is_some_and(text_ok)
        || !o.get("aspect").is_some_and(text_ok)
    {
        return Some("bad manifest header");
    }
    if !positive(o.get("targetSeconds")) {
        return Some("bad target length");
    }
    let mut cast = HashSet::new();
    let mut owned_mods = HashSet::new();
    if let Some(identities) = o.get("cast") {
        if !identities.as_array().is_some_and(|rows| {
            rows.len() <= 32 && rows.iter().all(|person| {
                person["id"].as_str().is_some_and(|id| id_ok(id) && cast.insert(id))
                    && person["name"].as_str().is_some_and(|name| !name.trim().is_empty() && name.chars().count() <= 80)
                    && person.get("refmods").is_none_or(|mods| mods.as_array().is_some_and(|mods| {
                        mods.len() <= 8 && mods.iter().all(|name| name.as_str().is_some_and(|name|
                            !name.trim().is_empty() && name.chars().count() <= 300 && owned_mods.insert(name)))
                    }))
            })
        }) {
            return Some("bad movie identities");
        }
    }
    if let Some(pool) = o.get("media") {
        let ok = pool.as_array().is_some_and(|a| {
            let paths: HashSet<&str> = a.iter().filter_map(|x| x["path"].as_str()).collect();
            a.len() <= MAX_MEDIA
                && paths.len() == a.len()
                && a.iter().all(|x| {
                    media_ok(x)
                        && x.as_object().is_some_and(|o| {
                            o.keys().all(|k| {
                                [
                                    "path",
                                    "media",
                                    "sourceDuration",
                                    "characterId",
                                    "note",
                                    "role",
                                    "label",
                                    "placedBy",
                                    "everywhere",
                                    "instructions",
                                    "who",
                                    "whoAxis",
                                    "boxes",
                                ]
                                .contains(&k.as_str())
                            }) && people_ok(o)
                        })
                        // Whose picture or voice it is. Only the form: a removed identity must not make the movie unsavable.
                        && x.get("characterId").is_none_or(|c| c.as_str().is_some_and(id_ok))
                        && x.get("sourceDuration").is_none_or(|t| in_range(t, 0.0, 36000.0))
                        // The Director options every scene reference of this medium gets (as in Prompt Forge).
                        && opt_text(x.get("instructions"), 4000)
                        // `placedBy: "plan"`: the planner put it into scenes (a new plan may move it).
                        && x.get("placedBy").is_none_or(|v| v.as_str() == Some("plan"))
                        // `everywhere: true`: a reference the user keeps in every scene (a character held consistent).
                        && x.get("everywhere").is_none_or(|v| v.as_bool() == Some(true))
                        && opt_text(x.get("note"), 2000)
                        && opt_text(x.get("label"), 40)
                        && x.get("role").is_none_or(|r| {
                            r.as_str().is_some_and(|r| {
                                ["reference", "first", "last", "source"].contains(&r)
                            })
                        })
                })
        });
        if !ok {
            return Some("bad media pool");
        }
    }
    if o.get("refmods").is_some_and(|r| !refmods_ok(r)) {
        return Some("bad RefMods");
    }
    if o.get("render").is_some_and(|r| !render_ok(r)) {
        return Some("bad render settings");
    }
    // What the user asks *Suggest the plan* for: total seconds (0–900] and/or a scene count (1–60); absent = automatic.
    if o.get("wanted").is_some_and(|w| {
        !w.as_object().is_some_and(|w| {
            w.keys().all(|k| k == "seconds" || k == "scenes")
                && w.get("seconds")
                    .is_none_or(|s| s.as_f64().is_some_and(|s| s > 0.0 && s <= 900.0))
                && w.get("scenes")
                    .is_none_or(|n| n.as_u64().is_some_and(|n| (1..=60).contains(&n)))
        })
    }) {
        return Some("bad wanted length");
    }
    let Some(items) = o
        .get("items")
        .and_then(Value::as_array)
        .filter(|a| a.len() <= MAX_ITEMS)
    else {
        return Some("bad item list");
    };
    let mut deps: HashMap<&str, Vec<&str>> = HashMap::new();
    for i in items {
        let Some(id) = i.get("id").and_then(Value::as_str).filter(|s| id_ok(s)) else {
            return Some("bad item id");
        };
        if deps.insert(id, Vec::new()).is_some() {
            return Some("duplicate item id");
        }
    }
    let ids: HashSet<&str> = deps.keys().copied().collect();
    for i in items {
        let id = i["id"].as_str().unwrap_or_default();
        let kind = i.get("kind").and_then(Value::as_str).unwrap_or_default();
        if !KINDS.contains(&kind) {
            return Some("unknown item kind");
        }
        if !i.get("title").is_some_and(text_ok) || !i.get("text").is_some_and(text_ok) {
            return Some("bad item text");
        }
        if !STATES.contains(&i.get("state").and_then(Value::as_str).unwrap_or_default()) {
            return Some("unknown item state");
        }
        let Some(list) = i
            .get("deps")
            .and_then(Value::as_array)
            .filter(|a| a.len() <= MAX_DEPS)
        else {
            return Some("bad dependency");
        };
        let mut seen = HashSet::new();
        for d in list {
            match d.as_str() {
                Some(d) if ids.contains(d) && d != id && seen.insert(d) => {
                    deps.get_mut(id).map(|v| v.push(d)).unwrap_or_default()
                }
                _ => return Some("bad dependency"),
            }
        }
        if !i
            .get("revision")
            .and_then(Value::as_u64)
            .is_some_and(|n| n >= 1)
        {
            return Some("bad revision");
        }
        let Some(revs) = i
            .get("revisions")
            .and_then(Value::as_array)
            .filter(|a| a.len() <= MAX_REVISIONS)
        else {
            return Some("bad revisions");
        };
        let rev_ok = |r: &Value| {
            r.get("n").and_then(Value::as_u64).is_some()
                && r.get("text").is_some_and(text_ok)
                && r.get("result").is_none_or(|x| {
                    x.get("outputId")
                        .and_then(Value::as_str)
                        .is_some_and(|s| (1..=500).contains(&s.len()))
                        // The Continuity session of a chain's clip: it is sent back to the backend as a path part.
                        && x.get("session").is_none_or(|s| {
                            s.as_str().is_some_and(crate::jobs_video::continuity_id)
                        })
                })
        };
        if !revs.iter().all(rev_ok) {
            return Some("bad revision entry");
        }
        if i.get("locked").is_some_and(|l| !l.is_boolean()) {
            return Some("bad lock");
        }
        if i.get("file").is_some_and(|f| {
            kind != "music"
                || !f
                    .as_str()
                    .is_some_and(|f| (1..=1024).contains(&f.len()) && !f.contains('\0'))
        }) {
            return Some("bad music file");
        }
        if let Some(x) = i.get("mix") {
            let num = |k: &str, lo: f64, hi: f64| {
                x.get(k)
                    .and_then(Value::as_f64)
                    .is_some_and(|n| n.is_finite() && (lo..=hi).contains(&n))
            };
            let mode = x
                .get("mode")
                .and_then(Value::as_str)
                .is_some_and(|m| m == "mix" || m == "h3-reference" || m == "song");
            if kind != "score"
                || !mode
                || !num("levelDb", -40.0, 6.0)
                || !num("duckDb", 0.0, 30.0)
                || !num("fadeSeconds", 0.0, 10.0)
            {
                return Some("bad mix settings");
            }
        }
        if i.get("sampling")
            .is_some_and(|s| kind != "segment" || !sampling_ok(s, &[]))
        {
            return Some("bad shot sampling");
        }
        let music_keys = [
            "lyrics",
            "timed",
            "fileSeconds",
            "bpm",
            "language",
            "preset",
            "vocals",
            "trackSeconds",
            "enabled",
        ]
        .iter()
        .any(|k| i.get(*k).is_some());
        if music_keys && (kind != "music" || !music_settings_ok(i)) {
            return Some("bad music settings");
        }
        if i.get("dials")
            .is_some_and(|d| kind != "segment" || !dials_ok(d))
        {
            return Some("bad dials");
        }
        if let Some(inputs) = i.get("inputs") {
            if kind != "segment" {
                return Some("bad scene inputs (scenes only)");
            }
            if let Some(problem) = scene_inputs_problem(inputs) {
                return Some(problem);
            }
        }
        let segment_only = [
            "seconds",
            "continuous",
            "blend",
            "dialogue",
            "entry",
            "exit",
            "model",
            "family",
            "remake",
            "forged",
            "draft",
            "forgedFrom",
            "sings",
        ]
        .iter()
        .any(|k| i.get(*k).is_some());
        // LoRAs belong to a shot's model or to the generated music bed's model.
        if let Some(l) = i.get("loras") {
            let ok = (kind == "segment" || kind == "music") && loras_ok(l);
            if !ok {
                return Some("bad LoRAs (shots and the music only)");
            }
        }
        if kind == "segment" {
            if !positive(i.get("seconds")) || i.get("continuous").is_some_and(|c| !c.is_boolean()) {
                return Some("bad segment");
            }
            if i.get("blend").is_some_and(|b| {
                !in_range(b, 0.25, 3.0)
                    || i.get("continuous").and_then(Value::as_bool) == Some(true)
            }) {
                return Some("bad blend");
            }
            if ["entry", "exit"]
                .iter()
                .any(|k| i.get(*k).is_some_and(|v| !text_ok(v)))
            {
                return Some("bad scene state");
            }
            // The *Remake* switch of a made scene: only `true` is stored.
            if i.get("remake").is_some_and(|r| r.as_bool() != Some(true)) {
                return Some("bad remake mark");
            }
            // The text is a finished Prompt Forge prompt: only `true` is stored.
            if i.get("forged").is_some_and(|r| r.as_bool() != Some(true)) {
                return Some("bad Prompt Forge mark");
            }
            // What that prompt was written from: the scene's own text and a fingerprint, both or neither.
            if (i.get("draft").is_some() || i.get("forgedFrom").is_some())
                && (i.get("forged").is_none()
                    || !i.get("draft").is_some_and(text_ok)
                    || !i["forgedFrom"].as_str().is_some_and(|f| f.len() <= 64))
            {
                return Some("bad Prompt Forge source");
            }
            // A music video scene in which nobody sings: only `false` is stored.
            if i.get("sings").is_some_and(|s| s.as_bool() != Some(false)) {
                return Some("bad singing mark");
            }
            if i.get("model").is_some_and(|m| {
                !m.as_str()
                    .is_some_and(|m| (1..=300).contains(&m.len()) && !m.contains('\0'))
            }) {
                return Some("bad shot model");
            }
            // A scene model that is not MiniMax H3: always named together with its family.
            if i.get("family").is_some_and(|f| {
                !matches!(f.as_str(), Some("ltx-2" | "ltx-2.5")) || i.get("model").is_none()
            }) {
                return Some("bad shot family");
            }
            if let Some(d) = i.get("dialogue") {
                // The dialogue editor adds a line before its words are typed.
                let least = usize::from(i.get("scripted").and_then(Value::as_bool) != Some(true));
                let ok = d.as_array().is_some_and(|a| {
                    a.len() <= MAX_DIALOGUE
                        && a.iter().all(|x| {
                            x.get("speaker")
                                .and_then(Value::as_str)
                                .is_some_and(|c| (1..=80).contains(&c.chars().count()))
                                && x.get("line")
                                    .and_then(Value::as_str)
                                    .is_some_and(|l| (least..=1000).contains(&l.chars().count()))
                                && x.get("delivery").is_none_or(|v| {
                                    v.as_str().is_some_and(|s| s.chars().count() <= 200)
                                })
                        })
                });
                if !ok {
                    return Some("bad dialogue");
                }
            }
        } else if segment_only {
            return Some("seconds/continuity are segment-only");
        }
    }
    // Cycle check: repeatedly strip items whose dependencies are all stripped.
    let mut left: HashMap<&str, usize> = deps.iter().map(|(k, v)| (*k, v.len())).collect();
    let mut ready: Vec<&str> = left
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(k, _)| *k)
        .collect();
    let mut done = 0;
    while let Some(x) = ready.pop() {
        done += 1;
        for (k, v) in &deps {
            if v.contains(&x) {
                let n = left.get_mut(k).unwrap();
                *n -= 1;
                if *n == 0 {
                    ready.push(k);
                }
            }
        }
    }
    (done != deps.len()).then_some("dependency cycle")
}

pub(crate) fn parse(text: &str) -> Result<Value, String> {
    if text.len() > MAX_BYTES {
        return Err("MOVIE_TOO_LARGE".into());
    }
    let v: Value = serde_json::from_str(text).map_err(|_| "MOVIE_MALFORMED".to_owned())?;
    match problem(&v) {
        Some(_) => Err("MOVIE_INVALID".into()),
        None => Ok(v),
    }
}
fn path(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if !id_ok(id) {
        return Err("MOVIE_ID".into());
    }
    Ok(dir.join(format!("{id}{SUFFIX}")))
}

static WRITE: Mutex<()> = Mutex::new(());

/// Validates and writes the manifest atomically (temp file in the same folder, flushed, then renamed over the old file).
pub fn save(dir: &Path, text: &str) -> Result<String, String> {
    let v = parse(text)?;
    let id = v["id"].as_str().unwrap_or_default().to_owned();
    let target = path(dir, &id)?;
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir).map_err(|_| "MOVIE_WRITE".to_owned())?;
    if !target.exists() && count(dir) >= MAX_MOVIES {
        return Err("MOVIE_LIMIT".into());
    }
    let partial = dir.join(format!(".{id}.partial"));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&partial)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&partial, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
        return Err("MOVIE_WRITE".into());
    }
    Ok(id)
}
/// Reads and validates one movie; a damaged or newer file is refused, never repaired or overwritten.
pub fn open(dir: &Path, id: &str) -> Result<String, String> {
    let target = path(dir, id)?;
    let meta = std::fs::metadata(&target).map_err(|_| "MOVIE_NOT_FOUND".to_owned())?;
    if meta.len() > MAX_BYTES as u64 {
        return Err("MOVIE_TOO_LARGE".into());
    }
    let text = std::fs::read_to_string(&target).map_err(|_| "MOVIE_READ".to_owned())?;
    parse(&text)?;
    Ok(text)
}
/// Takes a movie off the list: its file moves to `removed/` beside the others and can be put back by hand. Clips and music stay
/// where they are.
pub fn remove(dir: &Path, id: &str) -> Result<(), String> {
    let target = path(dir, id)?;
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if !std::fs::symlink_metadata(&target).is_ok_and(|m| m.is_file()) {
        return Err("MOVIE_NOT_FOUND".into());
    }
    let away = dir.join("removed");
    std::fs::create_dir_all(&away).map_err(|_| "MOVIE_WRITE".to_owned())?;
    // The same movie may have been removed before.
    let free = (0..10_000)
        .map(|n| match n {
            0 => away.join(format!("{id}{SUFFIX}")),
            n => away.join(format!("{id}-{n}{SUFFIX}")),
        })
        .find(|p| std::fs::symlink_metadata(p).is_err())
        .ok_or("MOVIE_WRITE")?;
    std::fs::rename(&target, free).map_err(|_| "MOVIE_WRITE".to_owned())
}
fn names(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<_> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(SUFFIX)?.to_owned();
            (id_ok(&id) && e.file_type().ok()?.is_file()).then(|| (id, e.path()))
        })
        .collect();
    out.sort();
    out
}
fn count(dir: &Path) -> usize {
    names(dir).len()
}
/// One line per usable movie; damaged ones are counted, not listed, and left on disk.
pub fn list(dir: &Path) -> Value {
    let (mut movies, mut damaged) = (Vec::new(), 0u32);
    for (id, p) in names(dir).into_iter().take(MAX_MOVIES) {
        let parsed = std::fs::metadata(&p)
            .ok()
            .filter(|m| m.len() <= MAX_BYTES as u64)
            .zip(std::fs::read_to_string(&p).ok())
            .and_then(|(m, t)| parse(&t).ok().map(|v| (m, v)));
        match parsed {
            Some((meta, v)) => {
                let updated = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                movies.push(serde_json::json!({ "id": id, "title": v["title"], "items": v["items"].as_array().map_or(0, Vec::len), "targetSeconds": v["targetSeconds"], "updated": updated }));
            }
            None => damaged += 1,
        }
    }
    serde_json::json!({ "movies": movies, "damaged": damaged })
}

const MAX_CHECKS: usize = 2000;
/// Which files a stored movie points at are gone: the current revision's result of every item and every scene input. Only paths read
/// from the stored manifest are looked at (never a path from the webview), by metadata only — nothing is opened, read, copied or changed.
pub fn check(dir: &Path, id: &str) -> Result<Value, String> {
    let m: Value =
        serde_json::from_str(&open(dir, id)?).map_err(|_| "MOVIE_MALFORMED".to_owned())?;
    let (mut missing, mut checked) = (Vec::new(), 0usize);
    let mut truncated = false;
    for path in m["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["path"].as_str())
    {
        if checked >= MAX_CHECKS {
            truncated = true;
            break;
        }
        checked += 1;
        if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
            missing.push(serde_json::json!({ "id": "brief", "kind": "reference", "path": path }));
        }
    }
    'items: for item in m["items"].as_array().into_iter().flatten() {
        let current = item["revision"].as_u64();
        let results = item["revisions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["n"].as_u64() == current)
            .filter_map(|r| r["result"]["outputId"].as_str())
            .map(|p| ("result", p));
        let inputs = &item["inputs"];
        let refs = ["first", "last", "source"]
            .iter()
            .filter_map(|k| inputs[*k]["path"].as_str())
            .chain(
                inputs["refs"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r["path"].as_str()),
            )
            .map(|p| ("reference", p));
        let music = item["file"].as_str().into_iter().map(|p| ("music", p));
        for (kind, path) in results.chain(refs).chain(music) {
            if checked >= MAX_CHECKS {
                truncated = true;
                break 'items;
            }
            checked += 1;
            if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
                missing.push(serde_json::json!({ "id": item["id"], "kind": kind, "path": path }));
            }
        }
    }
    Ok(serde_json::json!({ "missing": missing, "checked": checked, "truncated": truncated }))
}

fn dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    app.path()
        .app_data_dir()
        .map(|d| d.join("movies"))
        .map_err(|_| "MOVIE_UNAVAILABLE".to_owned())
}
/// Fixed, rate-limited Central Logs line per failure code; never the manifest text or a path.
fn report(op: &str, code: &str) {
    static LAST: Mutex<Option<(std::time::Instant, String)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last
        .as_ref()
        .is_some_and(|(at, c)| c == code && at.elapsed() < std::time::Duration::from_secs(60))
    {
        return;
    }
    *last = Some((std::time::Instant::now(), code.to_owned()));
    crate::logs::push(crate::logs::Source::Deas, &format!("WARN: Movie Maker operation={op} failed code={code} (repeats limited to once per minute)"));
}
fn logged<T>(op: &str, r: Result<T, String>) -> Result<T, String> {
    r.inspect_err(|code| report(op, code))
}

#[tauri::command]
pub fn native_movie_list(app: tauri::AppHandle) -> Result<Value, String> {
    logged("list", dir(&app).map(|d| list(&d)))
}
#[tauri::command]
pub fn native_movie_open(app: tauri::AppHandle, id: String) -> Result<String, String> {
    logged("open", dir(&app).and_then(|d| open(&d, &id)))
}
#[tauri::command]
pub fn native_movie_check(app: tauri::AppHandle, id: String) -> Result<Value, String> {
    let found = logged("check", dir(&app).and_then(|d| check(&d, &id)))?;
    let n = found["missing"].as_array().map_or(0, Vec::len);
    if n > 0 {
        crate::logs::push(crate::logs::Source::Deas, &format!("WARN: Movie Maker operation=check {n} referenced file(s) of the reopened movie are missing"));
    }
    Ok(found)
}
#[tauri::command]
pub fn native_movie_save(app: tauri::AppHandle, manifest: String) -> Result<String, String> {
    logged("save", dir(&app).and_then(|d| save(&d, &manifest)))
}
#[tauri::command]
pub fn native_movie_remove(app: tauri::AppHandle, id: String) -> Result<(), String> {
    logged("remove", dir(&app).and_then(|d| remove(&d, &id)))
}

/// Keeps a working draft this version cannot read, as it is, beside the saved movies (never listed as one). Returns where.
pub fn keep_draft(dir: &Path, text: &str) -> Result<String, String> {
    if text.len() > MAX_BYTES {
        return Err("MOVIE_TOO_LARGE".into());
    }
    let folder = dir.join("unreadable-drafts");
    std::fs::create_dir_all(&folder).map_err(|_| "MOVIE_WRITE".to_owned())?;
    let mut file = tempfile::Builder::new()
        .prefix("draft-")
        .suffix(".json")
        .tempfile_in(&folder)
        .map_err(|_| "MOVIE_WRITE".to_owned())?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.as_file().sync_all())
        .map_err(|_| "MOVIE_WRITE".to_owned())?;
    let (_, path) = file.keep().map_err(|_| "MOVIE_WRITE".to_owned())?;
    Ok(path.to_string_lossy().into_owned())
}
#[tauri::command]
pub fn native_movie_keep_draft(app: tauri::AppHandle, text: String) -> Result<String, String> {
    let kept = logged("keep-draft", dir(&app).and_then(|d| keep_draft(&d, &text)))?;
    crate::logs::push(crate::logs::Source::Deas, "WARN: Movie Maker operation=keep-draft an unreadable working draft was kept in the movies folder");
    Ok(kept)
}

#[cfg(test)]
#[path = "movie_store_tests.rs"]
mod tests;
