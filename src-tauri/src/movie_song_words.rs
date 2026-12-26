//! The words of a song and when they are sung, for Movie Maker's music video (UX-22d8). Lyrics a file carries itself (songs made in
//! DEAS, tagged files) are read with FFprobe. Local models run once, on the CPU, in the managed environment's Python: Qwen3-ForcedAligner
//! places known lyrics in time, Qwen3-ASR hears them first when they are not known (`song_align_worker.py`). They are only fetched when the
//! user presses the button. A Whisper folder that is already there is used where they are not (`song_words_worker.py`).
use crate::downloads::fs::Anchor;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};

/// A pinned model folder on Hugging Face; `config.json` comes last, so a folder that has it is complete.
struct Pack {
    repo: &'static str,
    revision: &'static str,
    files: &'static [(&'static str, &'static str, u64)],
}
impl Pack {
    fn folder(&self) -> &'static str {
        self.repo.rsplit('/').next().unwrap_or_default()
    }
    fn size(&self) -> u64 {
        self.files.iter().map(|f| f.2).sum()
    }
    /// `<models>/lyrics/<name>` with every file at its size.
    fn find(&self, roots: &[PathBuf]) -> Option<PathBuf> {
        roots
            .iter()
            .map(|root| root.join(DIR).join(self.folder()))
            .find(|dir| {
                self.files.iter().all(|f| {
                    std::fs::metadata(dir.join(f.0)).is_ok_and(|m| m.is_file() && m.len() == f.2)
                })
            })
    }
}
const DIR: &str = "lyrics";
/// Finds when known words are sung (Apache 2.0).
const ALIGN: Pack = Pack {
    repo: "Qwen/Qwen3-ForcedAligner-0.6B-hf",
    revision: "c07281df297b9905d24a508279258cccf987a064",
    files: &[
        (
            "chat_template.jinja",
            "59b5ae119bda7c00089bba5f49af775791ea67c7aeb7d2b828cddda9463121bf",
            551,
        ),
        (
            "processor_config.json",
            "bc0b230081b44e629dd5b9045b78495615c1831b4b9f4cffe97bd37e82a6156a",
            487,
        ),
        (
            "tokenizer.json",
            "cadfb9cbd9ff8f4e309075ec6a71b063295ff796afb4b5dbc0fd2873fbb301f2",
            11429842,
        ),
        (
            "tokenizer_config.json",
            "945e980986de2ca7768f3326bfdbb4fbea3406f972b8ae0be233089f2b253c11",
            998,
        ),
        (
            "model.safetensors",
            "00568245ceca5af1991d28562a75fe1ddc9bfeb041c27fda66947ea05c47fb86",
            1835545960,
        ),
        (
            "config.json",
            "82ac390b36a8f80c5a0c4e202367debd149e5d8c30abe4cf5eed439101b1c5ce",
            248029,
        ),
    ],
};
/// Hears the words of a song whose lyrics are not known (Apache 2.0).
const HEAR: Pack = Pack {
    repo: "Qwen/Qwen3-ASR-0.6B-hf",
    revision: "7f1569a48a89f3e3f4dc3a5c9d28bddd903bc76c",
    files: &[
        (
            "chat_template.jinja",
            "f50e6b694fbf4a683206e37869990d68333fe95d285730f084c838a34b0d98c2",
            1434,
        ),
        (
            "generation_config.json",
            "9939fc9388b79bd70757f938b87381e817173d6a6158f5af6506c0b73e775c3c",
            165,
        ),
        (
            "processor_config.json",
            "bc0b230081b44e629dd5b9045b78495615c1831b4b9f4cffe97bd37e82a6156a",
            487,
        ),
        (
            "tokenizer.json",
            "fe1fad59be22a41ee293363fcf95fdedbc7c93f3b49270b1d2e18bd1399a7a05",
            11429653,
        ),
        (
            "tokenizer_config.json",
            "945e980986de2ca7768f3326bfdbb4fbea3406f972b8ae0be233089f2b253c11",
            998,
        ),
        (
            "model.safetensors",
            "d3f212dd20abecd315d830bc54ae3865e56ebfc3276484e57b771288ba27fd35",
            1564928088,
        ),
        (
            "config.json",
            "9eecf6f1b383e343889c2e6010e632590fa57d4bc678e151c7d6a160a0dfb04a",
            2398,
        ),
    ],
};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WordsStatus {
    /// Known lyrics can be placed in time.
    pub times: bool,
    /// Lyrics can be heard (needs `times` too).
    pub hear: bool,
    /// A Whisper folder does both, less exactly.
    pub whisper: bool,
    /// `idle`, `downloading`, `completed`, `cancelled` or `failed`.
    pub state: String,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
}
static PROGRESS: Mutex<(&str, u64, u64, Option<String>)> = Mutex::new(("idle", 0, 0, None));
static CANCEL: AtomicBool = AtomicBool::new(false);
static FETCHING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
static LISTENING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

fn progress(state: &'static str, done: u64, total: u64, error: Option<String>) {
    *PROGRESS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = (state, done, total, error);
}
/// A Whisper folder as Hugging Face ships it, in `<models>/whisper/`.
pub(crate) fn whisper(roots: &[PathBuf]) -> Option<PathBuf> {
    let usable = |dir: &Path| {
        std::fs::read(dir.join("config.json"))
            .ok()
            .filter(|b| b.len() < 1024 * 1024)
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|c| c["model_type"] == "whisper")
            && [
                "model.safetensors",
                "tokenizer.json",
                "preprocessor_config.json",
            ]
            .iter()
            .all(|f| dir.join(f).is_file())
    };
    roots.iter().find_map(|root| {
        let mut found: Vec<PathBuf> = std::fs::read_dir(root.join("whisper"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir() && usable(p))
            .collect();
        found.sort();
        found.pop()
    })
}
fn status(roots: &[PathBuf]) -> WordsStatus {
    let (state, done, total, error) = PROGRESS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    WordsStatus {
        times: ALIGN.find(roots).is_some(),
        hear: HEAR.find(roots).is_some(),
        whisper: whisper(roots).is_some(),
        state: state.into(),
        done,
        total,
        error,
    }
}
fn stopped() -> Result<(), String> {
    if CANCEL.load(Ordering::Relaxed) {
        Err("MOVIE_WORDS_CANCELLED".into())
    } else {
        Ok(())
    }
}
/// One pinned file, published under its name only when size and checksum match.
async fn fetch(
    pack: &Pack,
    dir: &Path,
    file: &(&str, &str, u64),
    done: u64,
    total: u64,
) -> Result<(), String> {
    let (name, sha, size) = *file;
    let refused = || "MOVIE_WORDS_NETWORK".to_string();
    let write = || "MOVIE_WORDS_WRITE".to_string();
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(4 * 3600))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || attempt.url().scheme() != "https" {
                attempt.error("redirect refused")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| refused())?;
    let mut response = client
        .get(format!(
            "https://huggingface.co/{}/resolve/{}/{name}",
            pack.repo, pack.revision
        ))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| refused())?;
    let anchor = Anchor::open(dir).map_err(|_| write())?;
    let partial = format!(".{name}.{}.part", uuid::Uuid::new_v4());
    let mut out = anchor.partial(&partial).map_err(|_| write())?;
    let written = async {
        let mut got = 0u64;
        loop {
            stopped()?;
            let chunk = tokio::select! {
                r = response.chunk() => r.map_err(|_| refused())?,
                _ = tokio::time::sleep(Duration::from_millis(200)) => continue,
            };
            let Some(chunk) = chunk else { break };
            got += chunk.len() as u64;
            if got > size {
                return Err("MOVIE_WORDS_CHECKSUM".to_string());
            }
            out.write_all(&chunk).map_err(|_| write())?;
            progress("downloading", done + got, total, None);
        }
        out.sync_all().map_err(|_| write())
    }
    .await;
    drop(out);
    let result = match written {
        Ok(()) => {
            let path = dir.join(&partial);
            match tokio::task::spawn_blocking(move || crate::analysis::sha256_file(&path)).await {
                Ok(Ok(found)) if found == sha => {
                    anchor.publish(&partial, name).map_err(|_| write())
                }
                _ => Err("MOVIE_WORDS_CHECKSUM".into()),
            }
        }
        Err(e) => Err(e),
    };
    if result.is_err() {
        anchor.remove_partial(&partial);
    }
    result
}
async fn download(models: &Path, packs: &[&Pack]) -> Result<(), String> {
    let folder = models.join(DIR);
    std::fs::create_dir_all(&folder).map_err(|_| "MOVIE_WORDS_WRITE".to_string())?;
    let total: u64 = packs.iter().map(|p| p.size()).sum();
    if crate::monitoring::free_bytes(&folder).is_some_and(|free| free < total + 512 * 1024 * 1024) {
        return Err("MOVIE_WORDS_SPACE".into());
    }
    let mut done = 0;
    for pack in packs {
        let dir = folder.join(pack.folder());
        std::fs::create_dir_all(&dir).map_err(|_| "MOVIE_WORDS_WRITE".to_string())?;
        for file in pack.files {
            // Kept from an interrupted attempt: published files passed their checksum.
            if !std::fs::metadata(dir.join(file.0)).is_ok_and(|m| m.is_file() && m.len() == file.2)
            {
                fetch(pack, &dir, file, done, total).await?;
            }
            done += file.2;
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn native_movie_words_status(models: Vec<String>) -> Result<WordsStatus, String> {
    let roots = crate::analysis::model_roots(&models);
    tauri::async_runtime::spawn_blocking(move || status(&roots))
        .await
        .map_err(|_| "MOVIE_WORDS_WRITE".into())
}
/// Fetches what is missing into the first models folder (the user pressed the button that names size and licence): the aligner, and with
/// `hear` the speech recognition too.
#[tauri::command]
pub async fn native_movie_words_setup(
    models: Vec<String>,
    hear: bool,
) -> Result<WordsStatus, String> {
    let roots = crate::analysis::model_roots(&models);
    let first = roots.first().ok_or("MOVIE_WORDS_FOLDER")?;
    let _permit = FETCHING.try_acquire().map_err(|_| "MOVIE_WORDS_BUSY")?;
    CANCEL.store(false, Ordering::Relaxed);
    let packs: Vec<&Pack> = [Some(&ALIGN), hear.then_some(&HEAR)]
        .into_iter()
        .flatten()
        .filter(|p| p.find(&roots).is_none())
        .collect();
    progress("downloading", 0, packs.iter().map(|p| p.size()).sum(), None);
    let result = download(first, &packs).await;
    match &result {
        Ok(()) => progress("completed", 0, 0, None),
        Err(e) if e == "MOVIE_WORDS_CANCELLED" => progress("cancelled", 0, 0, None),
        Err(e) => progress("failed", 0, 0, Some(e.clone())),
    }
    crate::logs::push(
        crate::logs::Source::Deas,
        &match &result {
            Ok(()) => format!("INFO: Movie Maker installed the lyrics models hear={hear}"),
            Err(e) => format!("WARN: Movie Maker could not fetch the lyrics models code={e}"),
        },
    );
    result?;
    Ok(status(&roots))
}
#[tauri::command]
pub fn native_movie_words_cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}

/// Lyrics from a file's tags: the graph of a song made in DEAS, else the usual lyrics tags.
fn lyrics_in(tags: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let text = |v: &serde_json::Value| {
        v.as_str()
            .map(|s| s.replace("\r\n", "\n").trim().to_owned())
            .filter(|s| !s.is_empty() && s.len() <= 20_000)
    };
    let graph = tags
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("prompt"))
        .and_then(|(_, v)| v.as_str())
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
    let sung = graph
        .as_ref()
        .and_then(|g| g.as_object())
        .and_then(|nodes| {
            nodes
                .values()
                .find_map(|n| n["inputs"].get("lyrics").and_then(text))
        });
    sung.or_else(|| {
        tags.iter()
            .find(|(k, _)| {
                let k = k.to_ascii_lowercase();
                k.starts_with("lyrics") || k == "unsyncedlyrics" || k == "syncedlyrics"
            })
            .and_then(|(_, v)| text(v))
    })
}
fn song_lyrics(path: &Path) -> Result<Option<String>, String> {
    crate::movie_mix::audio_seconds(&path.to_string_lossy())?;
    let mut probe = Command::new(crate::managed_tools::program("ffprobe"));
    probe
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args([
            "-show_entries",
            "format_tags:stream_tags",
            "-of",
            "json",
            "-i",
        ])
        .arg(path);
    let out = crate::video_post::run_tool(
        probe,
        Duration::from_secs(60),
        &AtomicBool::new(false),
        None,
    )
    .map_err(|_| "MOVIE_SONG_READ".to_string())?;
    let v: serde_json::Value =
        serde_json::from_slice(&out).map_err(|_| "MOVIE_SONG_READ".to_string())?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    Ok(std::iter::once(&v["format"])
        .chain(&streams)
        .filter_map(|part| part["tags"].as_object())
        .find_map(lyrics_in))
}
/// The lyrics the file carries itself, if any.
#[tauri::command]
pub async fn native_movie_song_lyrics(path: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || song_lyrics(Path::new(&path)))
        .await
        .map_err(|_| "MOVIE_SONG_READ".to_string())?
}

/// Start, end (seconds) and text of one sung word.
pub type Word = (f64, f64, String);
#[derive(Deserialize)]
struct Heard {
    #[serde(default)]
    words: Vec<Word>,
    error: Option<String>,
}
fn read_answer(bytes: &[u8]) -> Result<Vec<Word>, String> {
    let heard: Heard = serde_json::from_slice(bytes).map_err(|_| "MOVIE_SONG_WORDS".to_string())?;
    match heard.error {
        Some(code)
            if matches!(
                code.as_str(),
                "MOVIE_SONG_RUNTIME" | "MOVIE_SONG_MEMORY" | "MOVIE_SONG_OTHER" | "MOVIE_SONG_HEAR"
            ) =>
        {
            Err(code)
        }
        Some(_) => Err("MOVIE_SONG_WORDS".into()),
        None => Ok(heard.words),
    }
}
/// What reads the words: the aligner with or without the speech recognition, or a Whisper folder.
pub(crate) enum Reader {
    Qwen(PathBuf, Option<PathBuf>),
    Whisper(PathBuf),
}
/// The best installed reader for a song; `known`: its lyrics are given.
fn reader(roots: &[PathBuf], known: bool) -> Result<Reader, String> {
    let hear = HEAR.find(roots);
    match (ALIGN.find(roots), whisper(roots)) {
        (Some(align), other) if known || hear.is_some() || other.is_none() => {
            Ok(Reader::Qwen(align, hear))
        }
        (_, Some(model)) => Ok(Reader::Whisper(model)),
        _ => Err("MOVIE_WORDS_MISSING".into()),
    }
}
pub(crate) fn listen(
    python: &Path,
    reader: &Reader,
    song: &Path,
    language: &str,
    lyrics: &str,
) -> Result<Vec<Word>, String> {
    let folder = tempfile::tempdir().map_err(|_| "MOVIE_SONG_READ".to_string())?;
    let raw = folder.path().join("song.f32");
    let seconds = crate::movie_song::decode_to(song, 16_000, &raw)?;
    let mut command = Command::new(python);
    match reader {
        Reader::Whisper(model) => {
            command
                .args(["-I", "-c", include_str!("song_words_worker.py")])
                .arg(model)
                .arg(&raw)
                .arg(language);
        }
        Reader::Qwen(align, hear) => {
            let text = folder.path().join("lyrics.txt");
            std::fs::write(&text, lyrics).map_err(|_| "MOVIE_SONG_READ".to_string())?;
            command
                .args(["-I", "-c", include_str!("song_align_worker.py")])
                .arg(align)
                .arg(hear.as_deref().unwrap_or(Path::new("")))
                .arg(&raw)
                .arg(language);
            if lyrics.trim().is_empty() {
                command.arg("");
            } else {
                command.arg(&text);
            }
        }
    }
    command
        .current_dir(folder.path())
        .env("PYTHONUTF8", "1")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONHOME");
    // On a slow processor this takes a few times the song's length.
    let limit = Duration::from_secs(300 + (seconds * 12.0) as u64);
    let out = crate::video_post::run_tool(command, limit, &AtomicBool::new(false), None)
        .map_err(|_| "MOVIE_SONG_WORDS".to_string())?;
    read_answer(&out)
}
/// The song's words with their times (local models, CPU). `language` is a two-letter code or empty for automatic; `lyrics` are the song's
/// words, one line each, or empty when they have to be heard.
#[tauri::command]
pub async fn native_movie_song_words(
    root: String,
    models: Vec<String>,
    path: String,
    language: String,
    lyrics: String,
) -> Result<Vec<Word>, String> {
    if lyrics.len() > 80_000 {
        return Err("MOVIE_SONG_WORDS".into());
    }
    if !language.is_empty()
        && !(language.len() <= 3 && language.bytes().all(|b| b.is_ascii_lowercase()))
    {
        return Err("MOVIE_SONG_WORDS".into());
    }
    let reader = reader(
        &crate::analysis::model_roots(&models),
        !lyrics.trim().is_empty(),
    )?;
    let _permit = LISTENING.try_acquire().map_err(|_| "MOVIE_WORDS_BUSY")?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let root = PathBuf::from(root);
        crate::llm::owned_environment(&root).map_err(|_| "MOVIE_SONG_RUNTIME".to_string())?;
        listen(
            &root.join(crate::install::VENV_PYTHON),
            &reader,
            Path::new(&path),
            &language,
            &lyrics,
        )
    })
    .await
    .map_err(|_| "MOVIE_SONG_WORDS".to_string())?;
    crate::logs::push(
        crate::logs::Source::Deas,
        &match &result {
            Ok(w) => format!("INFO: Movie Maker read the song's lyrics words={}", w.len()),
            Err(code) => format!("WARN: Movie Maker could not read the song's lyrics code={code}"),
        },
    );
    result
}

#[cfg(test)]
#[path = "movie_song_words_tests.rs"]
mod tests;
