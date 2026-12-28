//! Mimic wizard: a vision model puts the movement of a video part into words. It gets frames in order and answers who moves,
//! which parts of them move and how. Marked people and objects are named first, from the painted picture alone: asked for
//! together with the movement, small models mix up who is under which paint.
use crate::analysis_describe::{open_request, vision_error, NO_VISION};
use crate::forge::chat;
use crate::llm::{LlmConfig, Provider};
use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Paint of the marks in order (`MARK_COLOURS` in the node pack's preview).
const PAINT: [&str; 4] = ["blue", "orange", "green", "pink"];
const EDGE: u32 = 512;
/// Who is under the paint needs a closer look: at 512 a man seen from behind was called a woman every time.
const NAME_EDGE: u32 = 1024;
const TIMEOUT: Duration = Duration::from_secs(900);
const NAME_SYSTEM: &str = "You look at pictures and answer with one JSON object and nothing else.";
const MOVE_SYSTEM: &str = "You watch frames of one video in order and describe only the movement, for an animator who gives the same movement to other characters. Answer with one JSON object and nothing else.";
const NAMING: &str = "one to four plain words that fit only this one, like \"the woman\", \"the man\", \"the left dancer\" or \"the ball\", without clothes or colours";

#[derive(Serialize, Debug, PartialEq)]
pub struct Mover {
    pub name: String,
    pub parts: Vec<String>,
    pub movement: String,
}
#[derive(Serialize, Debug, PartialEq)]
pub struct Movement {
    /// With marks: one per mark, in their order.
    pub movers: Vec<Mover>,
    pub summary: String,
}

/// Enough frames to see a turn or a throw, few enough for a 4k context.
fn frame_count(seconds: f64) -> u32 {
    ((seconds * 2.4).round() as u32).clamp(8, 16)
}

fn scale(edge: u32) -> String {
    format!("scale='min({edge},iw)':'min({edge},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2")
}

fn ffmpeg(args: Vec<std::ffi::OsString>) -> Result<(), String> {
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command.args(["-nostdin", "-y", "-v", "error"]).args(args);
    crate::video_post::run_encode(command, Duration::from_secs(300), &AtomicBool::new(false))
        .map(|_| ())
        .map_err(|e| {
            if e.starts_with("VIDEO_TOOL_MISSING") {
                "MIMIC_FFMPEG: FFmpeg is not installed".to_owned()
            } else {
                "MIMIC_READ: This part of the video could not be read".to_owned()
            }
        })
}

fn picture(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path)
        .map_err(|_| "MIMIC_READ: This part of the video could not be read".to_owned())?;
    Ok(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// The frames as small pictures with their times; for marks the start without and with paint, larger.
type Pictures = (Vec<(f64, String)>, Option<(String, String)>);

fn pictures(
    video: &Path,
    start: f64,
    seconds: f64,
    painted: Option<&Path>,
) -> Result<Pictures, String> {
    let folder = tempfile::tempdir().map_err(|_| "Cannot stage the frames of the video")?;
    let count = frame_count(seconds);
    let rate = f64::from(count) / seconds;
    let mut args: Vec<std::ffi::OsString> = vec![
        "-ss".into(),
        format!("{start:.3}").into(),
        "-t".into(),
        format!("{seconds:.3}").into(),
        "-i".into(),
        video.into(),
    ];
    args.extend(["-map", "0:v:0", "-an", "-vf"].map(Into::into));
    args.push(format!("fps={rate:.5},{}", scale(EDGE)).into());
    args.extend(["-frames:v".into(), count.to_string().into()]);
    args.extend(["-q:v", "3"].map(Into::into));
    args.push(folder.path().join("f%03d.jpg").into());
    ffmpeg(args)?;
    let mut frames = Vec::new();
    for n in 0..count {
        let file = folder.path().join(format!("f{:03}.jpg", n + 1));
        if file.is_file() {
            frames.push((f64::from(n) / rate, picture(&file)?));
        }
    }
    if frames.len() < 2 {
        return Err("MIMIC_SHORT: This part of the video is too short".into());
    }
    let still = |input: Vec<std::ffi::OsString>, name: &str| {
        let file = folder.path().join(name);
        let mut args = input;
        args.extend(["-vf".into(), scale(NAME_EDGE).into()]);
        args.extend(["-frames:v", "1", "-q:v", "3"].map(Into::into));
        args.push(file.clone().into());
        ffmpeg(args)?;
        picture(&file)
    };
    let painted = match painted {
        None => None,
        Some(source) => Some((
            still(
                vec![
                    "-ss".into(),
                    format!("{start:.3}").into(),
                    "-i".into(),
                    video.into(),
                ],
                "plain.jpg",
            )?,
            still(vec!["-i".into(), source.into()], "painted.jpg")?,
        )),
    };
    Ok((frames, painted))
}

fn name_question(colours: &[&str]) -> String {
    let form: Vec<String> = colours.iter().map(|c| format!("\"{c}\":\"...\"")).collect();
    format!(
        "The first picture is the start of a clip, the second the same picture with paint over some people or objects. Who or what is under each paint?\nAnswer: {{{}}}: {NAMING}. No two are equal. Never \"the person\", never the paint colour.",
        form.join(", ")
    )
}

fn move_question(times: &[f64], names: &[String]) -> String {
    const ONE: &str = "\"parts\":[\"...\"],\"movement\":\"...\"";
    let times: Vec<String> = times.iter().map(|t| format!("{t:.1}")).collect();
    let (intro, follow, form) = if names.is_empty() {
        (
            "The pictures".to_owned(),
            format!("Follow the people or objects that move most, at most four. Name each with {NAMING}. No two names are equal."),
            format!("[{{\"name\":\"...\",{ONE}}}]"),
        )
    } else {
        let who: Vec<String> = names
            .iter()
            .zip(PAINT)
            .map(|(n, c)| format!("{n} is covered with {c} paint"))
            .collect();
        let form: Vec<String> = names
            .iter()
            .map(|n| format!("{}:{{{ONE}}}", json!(n)))
            .collect();
        (
            format!(
                "The first picture shows who is who: {}. The other pictures",
                who.join(", ")
            ),
            format!(
                "Follow exactly these and call them exactly so: {}.",
                names.join(", ")
            ),
            format!("{{{}}}", form.join(", ")),
        )
    };
    format!(
        "{intro} are frames of one clip in order, taken at {} s.\n{follow}\n\nCompare the frames: what changes place, direction or pose, and in which order?\nAnswer: {{\"movers\":{form},\"summary\":\"...\"}}\n\
- parts: the body parts, or the parts of the object, that really move, the most important first, at most five; \"whole ball\" when all of it moves.\n\
- movement: one sentence: which part moves where, in which direction as seen in the picture, how often and how fast, and whether they face the camera, away or sideways.\n\
- summary: one or two sentences, at most 60 words: the whole movement in time order, with the names, the moving parts, who touches whom where, and who faces where.\n\
Say nothing about clothes, hair, colours, the place, light or mood. Do not guess what the frames do not show.",
        times.join(", ")
    )
}

/// The JSON object in an answer, whatever stands around it.
fn object(text: &str) -> Option<Value> {
    let (from, to) = (text.find('{')?, text.rfind('}')?);
    serde_json::from_str::<Value>(text.get(from..=to)?)
        .ok()
        .filter(Value::is_object)
}

/// One line without control characters, at most `max` characters, cut at a sentence or word.
fn line(v: &Value, max: usize) -> String {
    let flat = v
        .as_str()
        .unwrap_or_default()
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let short: String = flat.chars().take(max).collect();
    let end = short
        .rfind(". ")
        .map(|n| n + 1)
        .or_else(|| short.rfind(' '))
        .unwrap_or(short.len());
    short[..end].trim_end().to_owned()
}

/// The user's names stay; the others come from the answer. Nobody shares a name: the next question tells them apart by it.
fn names(given: &[String], answer: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (n, own) in given.iter().enumerate() {
        let mut name = if own.is_empty() {
            line(&answer[PAINT[n]], 40)
        } else {
            own.clone()
        };
        let taken = |name: &str| {
            out.iter()
                .chain(given.iter().skip(n + 1))
                .any(|o| o.eq_ignore_ascii_case(name))
        };
        if name.is_empty() || taken(&name) {
            name = format!("figure {}", n + 1);
        }
        out.push(name);
    }
    out
}

fn movement(answer: &Value, names: &[String]) -> Option<Movement> {
    let mover = |name: String, v: &Value| Mover {
        name,
        parts: v["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| line(p, 40))
            .filter(|p| !p.is_empty())
            .take(5)
            .collect(),
        movement: line(&v["movement"], 300),
    };
    let rows = &answer["movers"];
    let movers: Vec<Mover> = if names.is_empty() {
        rows.as_array()
            .into_iter()
            .flatten()
            .take(4)
            .map(|v| mover(line(&v["name"], 40), v))
            .filter(|m| !m.name.is_empty())
            .collect()
    } else {
        names
            .iter()
            .map(|n| {
                let found = rows
                    .as_object()
                    .and_then(|o| o.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(n)));
                mover(n.clone(), found.map_or(&Value::Null, |(_, v)| v))
            })
            .collect()
    };
    let summary = line(&answer["summary"], 600);
    (!summary.is_empty()).then_some(Movement { movers, summary })
}

struct Asker<'a> {
    config: &'a LlmConfig,
    model: &'a str,
    stop: &'a AtomicBool,
}
impl Asker<'_> {
    /// One question with pictures; an answer without a usable JSON object is asked for once more.
    async fn ask<T>(
        &self,
        system: &str,
        question: &str,
        images: &[String],
        tokens: u32,
        read: impl Fn(&Value) -> Option<T>,
    ) -> Result<T, String> {
        let messages = [
            json!({"role":"system","content":system}),
            chat::user_with_images(
                question,
                images,
                !chat::is_local(self.model) && self.config.provider == Provider::Ollama,
            ),
        ];
        for _ in 0..2 {
            let round = chat::Round {
                config: self.config,
                model: self.model,
                messages: &messages,
                tools: None,
                temperature: Some(0.2),
                top_p: None,
                presence_penalty: None,
                max_tokens: Some(tokens),
                timeout: TIMEOUT,
            };
            let reply = chat::stream_round(round, &mut |_| {}, self.stop)
                .await
                .map_err(|e| vision_error(self.model, e))?;
            if self.stop.load(Ordering::Relaxed) {
                return Err("MIMIC_STOPPED: Stopped".into());
            }
            if let Some(found) = object(&reply.content).as_ref().and_then(&read) {
                return Ok(found);
            }
        }
        Err("MIMIC_ANSWER: The model gave no usable description".into())
    }
}

async fn describe(
    root: &Path,
    model: &str,
    (video, start, seconds): (PathBuf, f64, f64),
    given: &[String],
    painted: Option<PathBuf>,
    stop: &AtomicBool,
) -> Result<Movement, String> {
    if chat::is_local(model) && !chat::local_has_vision(model) {
        return Err(format!("MIMIC_BLIND: {model} {NO_VISION}"));
    }
    let config = crate::llm::read(root)?;
    let (frames, painted) =
        tokio::task::spawn_blocking(move || pictures(&video, start, seconds, painted.as_deref()))
            .await
            .map_err(|_| "MIMIC_READ: This part of the video could not be read")??;
    let asker = Asker {
        config: &config,
        model,
        stop,
    };
    let (times, mut images): (Vec<f64>, Vec<String>) = frames.into_iter().unzip();
    let mut who = Vec::new();
    if let Some((plain, painted)) = painted {
        let open: Vec<&str> = given
            .iter()
            .zip(PAINT)
            .filter(|(n, _)| n.is_empty())
            .map(|(_, c)| c)
            .collect();
        let answer = if open.is_empty() {
            Value::Null
        } else {
            let pair = [plain, painted.clone()];
            asker
                .ask(NAME_SYSTEM, &name_question(&open), &pair, 200, |v| {
                    Some(v.clone())
                })
                .await?
        };
        who = names(given, &answer);
        images.insert(0, painted);
    }
    asker
        .ask(
            MOVE_SYSTEM,
            &move_question(&times, &who),
            &images,
            1200,
            |v| movement(v, &who),
        )
        .await
}

/// `names`: one per mark, empty when the user gave none; they need `painted`, the picture that shows the marks in colour.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri commands take their IPC arguments flat.
pub async fn native_mimic_describe(
    root: String,
    model: String,
    path: String,
    start: f64,
    seconds: f64,
    names: Vec<String>,
    painted: Option<String>,
    request_id: String,
) -> Result<Movement, String> {
    let root = PathBuf::from(root);
    let file = |p: String| Some(PathBuf::from(p)).filter(|p| p.is_absolute() && p.is_file());
    let video = file(path).ok_or("The video for the Mimic was not found")?;
    let painted = match painted {
        None => None,
        Some(p) => Some(file(p).ok_or("MIMIC_GONE: The picture of the marks is no longer there")?),
    };
    let given: Vec<String> = names.iter().map(|n| line(&json!(n), 40)).collect();
    if !root.is_dir()
        || model.trim().is_empty()
        || !(0.0..=86_400.0).contains(&start)
        || !(0.5..=15.1).contains(&seconds)
        || given.len() > PAINT.len()
        || given.is_empty() != painted.is_none()
    {
        return Err("Invalid Mimic request".into());
    }
    let request = open_request(&request_id)?;
    let work = describe(
        &root,
        &model,
        (video, start, seconds),
        &given,
        painted,
        request.flag(),
    );
    chat::with_local_runner(&root, work).await.inspect_err(|e| {
        if !e.starts_with("MIMIC_STOPPED") {
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("ERROR: Mimic operation=describe failed: {e}"),
            );
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_name_the_paint_first_and_then_use_the_names() {
        let q = name_question(&["blue", "orange"]);
        assert!(q.contains(r#"{"blue":"...", "orange":"..."}"#));
        let q = move_question(&[0.0, 0.42], &["the man".into(), "the \"ball\"".into()]);
        assert!(q.contains("the man is covered with blue paint"));
        assert!(q.contains("taken at 0.0, 0.4 s."));
        assert!(q.contains(r#""the \"ball\"":{"parts""#));
        let q = move_question(&[0.0], &[]);
        assert!(!q.contains("paint") && q.contains(r#"[{"name":"...""#));
    }

    #[test]
    fn given_names_stay_and_nobody_shares_one() {
        let answer = json!({"blue":"The man","orange":" the  man ","green":"x"});
        let open = |n: usize| vec![String::new(); n];
        assert_eq!(names(&open(2), &answer), ["The man", "figure 2"]);
        assert_eq!(
            names(&["".into(), "the man".into()], &answer),
            ["figure 1", "the man"]
        );
        assert_eq!(names(&open(1), &json!({})), ["figure 1"]);
    }

    #[test]
    fn an_answer_is_read_by_name_in_the_order_of_the_marks() {
        let text = "Sure:\n```json\n{\"movers\":{\"the ball\":{\"parts\":[\"whole ball\"],\"movement\":\"It bounces.\"},\"The Man\":{\"parts\":[\"arms\",\"\",3],\"movement\":\"He\\nleans.\"}},\"summary\":\"He dribbles the ball.\"}\n```";
        let m = movement(
            &object(text).unwrap(),
            &["the man".into(), "the ball".into()],
        )
        .unwrap();
        assert_eq!(m.movers[0].name, "the man");
        assert_eq!(m.movers[0].parts, ["arms"]);
        assert_eq!(m.movers[0].movement, "He leans.");
        assert_eq!(m.movers[1].movement, "It bounces.");
        // Without marks the model names them; without a summary the answer is unusable.
        let free = json!({"movers":[{"name":"the cat","parts":["tail"],"movement":"It wags."},{"parts":[]}],"summary":"A tail wags."});
        assert_eq!(movement(&free, &[]).unwrap().movers.len(), 1);
        assert!(movement(&json!({"movers":[]}), &[]).is_none());
        assert!(object("no json").is_none() && object("} {").is_none());
    }

    #[test]
    fn long_text_ends_at_a_sentence() {
        let v = json!(format!("One. Two. {}", "x".repeat(700)));
        assert_eq!(line(&v, 600), "One. Two.");
        assert_eq!(
            (frame_count(0.5), frame_count(5.0), frame_count(15.0)),
            (8, 12, 16)
        );
    }

    /// `DEAS_TEST_ROOT`, `DEAS_TEST_MODEL`, `DEAS_TEST_CLIP`, `DEAS_TEST_START` and, for marks, `DEAS_TEST_PAINTED` with
    /// `DEAS_TEST_NAMES` (comma-separated, may be empty).
    #[tokio::test]
    #[ignore = "asks the configured LLM"]
    async fn describes_a_real_clip() {
        let env = |k: &str| std::env::var(k).ok();
        let out = native_mimic_describe(
            env("DEAS_TEST_ROOT").unwrap(),
            env("DEAS_TEST_MODEL").unwrap(),
            env("DEAS_TEST_CLIP").unwrap(),
            env("DEAS_TEST_START").unwrap().parse().unwrap(),
            5.0,
            env("DEAS_TEST_NAMES")
                .map(|n| n.split(',').map(str::to_owned).collect())
                .unwrap_or_default(),
            env("DEAS_TEST_PAINTED"),
            uuid::Uuid::new_v4().to_string(),
        )
        .await
        .unwrap();
        println!("{out:#?}");
    }
}
