//! The words of a song and when they are sung, for Movie Maker's music video (UX-22d8). Lyrics a file carries itself (songs made in
//! DEAS, tagged files) are read with FFprobe; the times come from a local Whisper model that runs once, on the CPU, in the managed
//! environment's Python (`song_words_worker.py`). Whisper is only fetched when the user presses the button.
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

/// openai/whisper-large-v3-turbo (MIT), pinned.
const REPO: &str = "openai/whisper-large-v3-turbo";
const REVISION: &str = "41f01f3fe87f28c78e2fbf8b568835947dd65ed9";
const DIR: &str = "whisper-large-v3-turbo";
const FILES: [(&str, &str, u64); 11] = [
    (
        "added_tokens.json",
        "3c51f66c4c21f9e126970078f11ae77a78c74aee8df606ee9daba86e467108e0",
        34648,
    ),
    (
        "generation_config.json",
        "cce11bfe3aaa6ae9e072ea2637caaec8795e68d9b67e655a5af16ee509681a4c",
        3772,
    ),
    (
        "merges.txt",
        "2df2990a395e35e8dfbc7511e08c12d56018d8d04691e0133e5d63b21e154dc6",
        493869,
    ),
    (
        "normalizer.json",
        "bf1c507dc8724ca9cf9903640dacfb69dae2f00edee4f21ceba106a7392f26dd",
        52666,
    ),
    (
        "preprocessor_config.json",
        "7ccc62c6f2765af1f3b46c00c9b5894426835a05021c8b9c01eecb6dfb542711",
        340,
    ),
    (
        "special_tokens_map.json",
        "baea4ea09372eb4fca86b4e4346139fd73cb807d5087e9de0948e971739c3e74",
        2186,
    ),
    (
        "tokenizer.json",
        "297b13372ac43916285644fb9687add3cc62ee2a1adb60da3dc25cc94c1871fd",
        2710337,
    ),
    (
        "tokenizer_config.json",
        "844b642c73a91359722f47b35705f7174686df33d252695d8572cf9ac03a6389",
        282843,
    ),
    (
        "vocab.json",
        "e2aa043ef015641d363d8288e7c241c85e36a5c761fb303598e0710233344387",
        1036558,
    ),
    (
        "model.safetensors",
        "542566a422ae4f3fd23f1ba11add198fca01bbf82e66e6a2857b3f608b1eb9d1",
        1617824864,
    ),
    // Last: a folder without it is not taken for a finished model.
    (
        "config.json",
        "c5b526b3e3cd64cd8940dabb45e8ba726629e22d8ed389c29b552f9140daf04a",
        1256,
    ),
];

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WordsStatus {
    /// Name of the Whisper folder that is used, if one is installed.
    pub model: Option<String>,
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
        model: whisper(roots).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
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
async fn fetch(dir: &Path, file: &(&str, &str, u64), done: u64, total: u64) -> Result<(), String> {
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
            "https://huggingface.co/{REPO}/resolve/{REVISION}/{name}"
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
async fn download(models: &Path) -> Result<(), String> {
    let dir = models.join("whisper").join(DIR);
    std::fs::create_dir_all(&dir).map_err(|_| "MOVIE_WORDS_WRITE".to_string())?;
    let total: u64 = FILES.iter().map(|f| f.2).sum();
    if crate::monitoring::free_bytes(&dir).is_some_and(|free| free < total + 512 * 1024 * 1024) {
        return Err("MOVIE_WORDS_SPACE".into());
    }
    let mut done = 0;
    for file in &FILES {
        // Kept from an interrupted attempt: published files passed their checksum.
        if !std::fs::metadata(dir.join(file.0)).is_ok_and(|m| m.is_file() && m.len() == file.2) {
            fetch(&dir, file, done, total).await?;
        }
        done += file.2;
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
/// Fetches Whisper into the first models folder (the user pressed the button that names size and licence).
#[tauri::command]
pub async fn native_movie_words_setup(models: Vec<String>) -> Result<WordsStatus, String> {
    let roots = crate::analysis::model_roots(&models);
    let first = roots.first().ok_or("MOVIE_WORDS_FOLDER")?;
    let _permit = FETCHING.try_acquire().map_err(|_| "MOVIE_WORDS_BUSY")?;
    CANCEL.store(false, Ordering::Relaxed);
    progress("downloading", 0, FILES.iter().map(|f| f.2).sum(), None);
    let result = download(first).await;
    match &result {
        Ok(()) => progress("completed", 0, 0, None),
        Err(e) if e == "MOVIE_WORDS_CANCELLED" => progress("cancelled", 0, 0, None),
        Err(e) => progress("failed", 0, 0, Some(e.clone())),
    }
    crate::logs::push(
        crate::logs::Source::Deas,
        &match &result {
            Ok(()) => format!("INFO: Movie Maker installed {REPO} for song lyrics"),
            Err(e) => format!("WARN: Movie Maker could not fetch {REPO} code={e}"),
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
        Some(code) if matches!(code.as_str(), "MOVIE_SONG_RUNTIME" | "MOVIE_SONG_MEMORY") => {
            Err(code)
        }
        Some(_) => Err("MOVIE_SONG_WORDS".into()),
        None => Ok(heard.words),
    }
}
pub(crate) fn listen(
    python: &Path,
    model: &Path,
    song: &Path,
    language: &str,
) -> Result<Vec<Word>, String> {
    let folder = tempfile::tempdir().map_err(|_| "MOVIE_SONG_READ".to_string())?;
    let raw = folder.path().join("song.f32");
    let seconds = crate::movie_song::decode_to(song, 16_000, &raw)?;
    let mut command = Command::new(python);
    command
        .args(["-I", "-c", include_str!("song_words_worker.py")])
        .arg(model)
        .arg(&raw)
        .arg(language)
        .current_dir(folder.path())
        .env("PYTHONUTF8", "1")
        .env_remove("PYTHONPATH")
        .env_remove("PYTHONHOME");
    // On a slow processor Whisper needs a few times the song's length.
    let limit = Duration::from_secs(300 + (seconds * 12.0) as u64);
    let out = crate::video_post::run_tool(command, limit, &AtomicBool::new(false), None)
        .map_err(|_| "MOVIE_SONG_WORDS".to_string())?;
    read_answer(&out)
}
/// The song's words with their times (local Whisper, CPU). `language` is a two-letter code or empty for automatic.
#[tauri::command]
pub async fn native_movie_song_words(
    root: String,
    models: Vec<String>,
    path: String,
    language: String,
) -> Result<Vec<Word>, String> {
    if !language.is_empty()
        && !(language.len() <= 3 && language.bytes().all(|b| b.is_ascii_lowercase()))
    {
        return Err("MOVIE_SONG_WORDS".into());
    }
    let model = whisper(&crate::analysis::model_roots(&models)).ok_or("MOVIE_WORDS_MISSING")?;
    let _permit = LISTENING.try_acquire().map_err(|_| "MOVIE_WORDS_BUSY")?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let root = PathBuf::from(root);
        crate::llm::owned_environment(&root).map_err(|_| "MOVIE_SONG_RUNTIME".to_string())?;
        listen(
            &root.join(crate::install::VENV_PYTHON),
            &model,
            Path::new(&path),
            &language,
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
