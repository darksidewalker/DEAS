//! One app-wide log of DEAS messages and child process output (ComfyUI, uv/git/pip), read
//! incrementally by the Logs view. The ring in memory is bounded by bytes and is mirrored line by line
//! into `<app data>/deas-log.jsonl`, so a restart (which the app's own update flow asks the user for)
//! keeps the diagnostics a report depends on; the previous session's tail is read back at startup.
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// The on-disk mirror is bounded too: past this the file is rewritten with the newest entries of the ring.
const MAX_FILE_BYTES: u64 = 12 * 1024 * 1024;
/// Only this tail of a previous session's file is read back; the rest stays available on disk.
const RESTORE_BYTES: u64 = 4 * 1024 * 1024;
pub const LOG_FILE: &str = "deas-log.jsonl";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Deas,
    Comfyui,
    Cli,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    pub time: u64,
    pub source: Source,
    pub text: String,
}

#[derive(Default)]
struct Store {
    entries: VecDeque<Entry>,
    bytes: usize,
    next: u64,
    file: Option<File>,
    file_bytes: u64,
    file_path: Option<PathBuf>,
}

static STORE: Mutex<Store> = Mutex::new(Store {
    entries: VecDeque::new(),
    bytes: 0,
    next: 0,
    file: None,
    file_bytes: 0,
    file_path: None,
});

fn store() -> std::sync::MutexGuard<'static, Store> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn push(source: Source, text: &str) {
    store().push(source, text);
}

impl Store {
    fn push(&mut self, source: Source, text: &str) {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.next += 1;
        let entry = Entry {
            seq: self.next,
            time,
            source,
            text: text.to_owned(),
        };
        self.bytes += entry.text.len();
        self.entries.push_back(entry.clone());
        while self.bytes > MAX_BYTES {
            let Some(old) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= old.text.len();
        }
        self.append_to_file(&entry);
    }

    /// One JSON line per entry. A write failure never changes what the in-memory ring reports.
    fn append_to_file(&mut self, entry: &Entry) {
        let Some(file) = self.file.as_mut() else {
            return;
        };
        let Ok(line) = serde_json::to_string(entry) else {
            return;
        };
        if writeln!(file, "{line}").is_err() || file.flush().is_err() {
            return;
        }
        self.file_bytes += line.len() as u64 + 1;
        let _ = self.rotate_if_over(MAX_FILE_BYTES);
    }

    /// Rewrite the file with the newest entries, then keep appending. At most half the limit is kept:
    /// a file that stayed near it would be rewritten for every following line.
    fn rotate_if_over(&mut self, limit: u64) -> (usize, u64) {
        if self.file_bytes <= limit {
            return (0, self.file_bytes);
        }
        let Some(path) = self.file_path.clone() else {
            return (0, self.file_bytes);
        };
        let mut kept = 0;
        let mut lines: Vec<String> = Vec::new();
        for line in self
            .entries
            .iter()
            .rev()
            .filter_map(|entry| serde_json::to_string(entry).ok())
        {
            kept += line.len() as u64 + 1;
            // The newest entry always stays, however long it is.
            if kept > limit / 2 && !lines.is_empty() {
                break;
            }
            lines.push(line);
        }
        lines.reverse();
        match write_lines(&path, &lines) {
            Ok(size) => {
                self.file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .ok();
                self.file_bytes = size;
            }
            Err(_) => self.file = None,
        }
        (lines.len(), self.file_bytes)
    }
}

fn write_lines(path: &Path, lines: &[String]) -> std::io::Result<u64> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    let mut written = 0_u64;
    for line in lines {
        writeln!(file, "{line}")?;
        written += line.len() as u64 + 1;
    }
    file.flush()?;
    Ok(written)
}

/// Entries from a previous session's file, newest tail only; unparsable lines are skipped.
pub fn restore_entries(text: &str) -> Vec<Entry> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Entry>(line.trim()).ok())
        .collect()
}

/// Point the log at `<dir>/deas-log.jsonl`: read back the tail of the previous session, then mirror
/// every later entry into the file. Returns the path the view can show the user.
pub fn attach_data_dir(dir: &Path) -> PathBuf {
    let path = dir.join(LOG_FILE);
    let mut s = store();
    if let Ok(text) = read_tail(&path) {
        for entry in restore_entries(&text) {
            s.next = s.next.max(entry.seq);
            s.bytes += entry.text.len();
            s.entries.push_back(entry);
            while s.bytes > MAX_BYTES {
                let Some(old) = s.entries.pop_front() else {
                    break;
                };
                s.bytes -= old.text.len();
            }
        }
    }
    #[cfg(unix)]
    if let Ok(existing) = std::fs::metadata(&path) {
        if !existing.is_file() {
            let _ = std::fs::remove_file(&path);
        }
    }
    match OpenOptions::new().create(true).append(true).open(&path) {
        Ok(file) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
            s.file_bytes = file.metadata().map_or(0, |m| m.len());
            s.file = Some(file);
        }
        Err(_) => s.file = None,
    }
    s.file_path = Some(path.clone());
    path
}

fn read_tail(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len > RESTORE_BYTES {
        file.seek(SeekFrom::End(-(RESTORE_BYTES as i64)))?;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    // A seek can start mid-line; drop the leading fragment.
    if len > RESTORE_BYTES {
        if let Some(cut) = text.find('\n') {
            text = text[cut + 1..].to_string();
        }
    }
    Ok(text)
}

/// Entries currently mirrored on disk (a restart-independent view of the same log).
#[tauri::command]
pub fn native_logs_file_entries(limit: u32) -> Vec<Entry> {
    let path = match store().file_path.clone() {
        Some(path) => path,
        None => return Vec::new(),
    };
    read_tail(&path)
        .map(|text| {
            let mut entries = restore_entries(&text);
            let limit = limit.clamp(1, 5000) as usize;
            if entries.len() > limit {
                entries.drain(0..entries.len() - limit);
            }
            entries
        })
        .unwrap_or_default()
}

/// Where the log lives, so a bug report can name it. None when no data folder could be opened.
#[tauri::command]
pub fn native_logs_file() -> Option<String> {
    store().file_path.as_ref().map(|p| p.display().to_string())
}

pub(crate) fn after(seq: u64) -> Vec<Entry> {
    let s = store();
    // Entries are seq-ordered: skip the already delivered prefix.
    let start = s.entries.partition_point(|e| e.seq <= seq);
    s.entries.range(start..).cloned().collect()
}

/// Fixed, path-free UI diagnostic; cannot append arbitrary frontend text.
#[tauri::command]
pub fn native_logs_people_image_error() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    *last = Some(std::time::Instant::now());
    push(
        Source::Deas,
        "ERROR: Studio PeopleBoxes image-load: reference image could not be decoded; box editing disabled (repeats limited to once per minute)",
    );
}

/// Fixed notes-storage failure; no prompt text or paths are accepted.
#[tauri::command]
pub fn native_logs_prompt_notes_error() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    *last = Some(std::time::Instant::now());
    push(Source::Deas, "ERROR: Studio Notes operation=save local profile storage unavailable or full; unsaved draft retained (repeats limited to once per minute)");
}

/// Fixed Library outcomes; no filenames, clipboard data or user notes are accepted.
#[tauri::command]
pub fn native_logs_library_error(operation: String) {
    let (slot, message) = match operation.as_str() {
        "clipboard" => (0, "ERROR: Library gallery clipboard: copy failed; select and copy the text manually"),
        "listing" => (1, "ERROR: Library gallery listing: models folder could not be read; previous browsing snapshot retained if available"),
        "preview" => (2, "WARN: Library gallery preview: image unavailable; placeholder shown"),
        "selection" => (3, "ERROR: Library to Studio LoRA selection: request storage unavailable or queue full; addition was not applied"),
        "organization" => (4, "ERROR: Library favorites and organization operation=save failed"),
        "family" => (5, "ERROR: Library model family batch operation=write failed"),
        "preview-fetch" => (6, "WARN: Library could not save a local CivitAI preview; metadata remains available"),
        "open-link" => (7, "ERROR: Library could not open the requested folder or CivitAI page"),
        "files" => (8, "WARN: Library model file operation did not fully complete"),
        "lora-edit" => (9, "ERROR: Library could not save a LoRA edit"),
        "civitai-link" => (10, "ERROR: Library could not link the model to the pasted CivitAI page"),
        _ => return,
    };
    static LAST: Mutex<[Option<std::time::Instant>; 11]> = Mutex::new([None; 11]);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last[slot].is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    last[slot] = Some(std::time::Instant::now());
    push(
        Source::Deas,
        &format!("{message} (repeats limited to once per operation per minute)"),
    );
}

/// Fixed Movie Maker story-planning notices; no story text, cast names, model output or endpoint address is accepted.
#[tauri::command]
pub fn native_logs_movie_notice(operation: String) {
    let (slot, message) = match operation.as_str() {
        "plan-remote" => (0, "INFO: Movie Maker story planning: the request was sent to the configured external LLM endpoint after explicit confirmation"),
        "plan-failed" => (1, "ERROR: Movie Maker story planning: the language model request failed"),
        "plan-invalid" => (2, "WARN: Movie Maker story planning: the answer did not form a valid plan; nothing was applied"),
        "plan-applied" => (3, "INFO: Movie Maker story planning: an approved plan was applied to the movie"),
        "join-blocked" => (4, "WARN: Movie Maker assembly: the shots were not joined (a shot is missing, outdated or its clip is unusable, or the join check refused them)"),
        "join-failed" => (5, "ERROR: Movie Maker assembly: copying the clips or running the join failed"),
        "join-done" => (6, "INFO: Movie Maker assembly: the shots were joined into one film"),
        "join-cancelled" => (7, "INFO: Movie Maker assembly: the join was stopped"),
        "submission-stale" => (8, "WARN: Movie Maker step preparation: the plan changed while this step was being prepared, so nothing was submitted"),
        "join-fallback" => (9, "WARN: Movie Maker assembly: the backend join did not make the film; the clips were stitched natively with FFmpeg instead"),
        "director-validation-blocked" => (10, "WARN: Movie Maker Director validation: structured prompt or references refused during preparation"),
        "director-run-blocked" => (11, "WARN: Movie Maker Director submission: the structured take could not be submitted"),
        _ => return,
    };
    static LAST: Mutex<[Option<std::time::Instant>; 12]> = Mutex::new([None; 12]);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last[slot].is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    last[slot] = Some(std::time::Instant::now());
    push(
        Source::Deas,
        &format!("{message} (repeats limited to once per operation per minute)"),
    );
}

/// Fixed beginner-interface diagnostics; never accept paths, prompts or remote error text.
#[tauri::command]
pub fn native_logs_beginner_error(operation: String) {
    static LAST: Mutex<[Option<std::time::Instant>; 2]> = Mutex::new([None; 2]);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (slot, message) = match operation.as_str() {
        "catalog" => (0, "ERROR: beginner Models catalog-read: native model catalog unavailable (repeats limited to once per minute)"),
        "download" => (1, "ERROR: beginner Models download: native browse, plan, transfer or status unavailable; inspect provider access and destination (repeats limited to once per minute)"),
        _ => return,
    };
    if last[slot].is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    last[slot] = Some(std::time::Instant::now());
    push(Source::Deas, message);
}

/// A Studio preview player could not load its source: the media error code and the kind of address, never the address.
#[tauri::command]
pub fn native_logs_media_playback_error(code: u16, source: String) {
    let reason = match code {
        1 => "loading was aborted",
        2 => "reading failed",
        3 => "decoding failed",
        4 => "the source could not be loaded or its format is not supported",
        _ => return,
    };
    let (slot, source) = match source.as_str() {
        "empty" => (0, "no source"),
        "blob" => (1, "an in-memory copy"),
        "asset" => (2, "a local file"),
        "backend" => (3, "the backend"),
        _ => return,
    };
    static LAST: Mutex<[Option<std::time::Instant>; 4]> = Mutex::new([None; 4]);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last[slot].is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    last[slot] = Some(std::time::Instant::now());
    push(
        Source::Deas,
        &format!("WARN: Studio preview player: {reason}; code={code} source={source} (repeats limited to once per source per minute)"),
    );
}

/// Fixed reference-preview diagnostic; no media paths or frontend text cross this boundary.
#[tauri::command]
pub fn native_logs_reference_media_error() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    *last = Some(std::time::Instant::now());
    push(
        Source::Deas,
        "ERROR: Studio ReferenceMedia preview/playback: reference media could not be decoded or played (repeats limited to once per minute)",
    );
}

/// Failure detail for reference-media extraction (callers pass messages that
/// never contain file paths); own rate window so both lines stay independent.
pub fn native_logs_reference_media_detail(detail: &str) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    *last = Some(std::time::Instant::now());
    push(
        Source::Deas,
        &format!("ERROR: Studio ReferenceMedia: {detail} (repeats limited to once per minute)"),
    );
}

/// Fixed local-editor drop diagnostic; never log file paths or workflow contents.
#[tauri::command]
pub fn native_logs_comfy_drop_error() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return;
    }
    *last = Some(std::time::Instant::now());
    push(Source::Deas, "ERROR: Comfy file-drop: intake or editor dispatch failed; check the file, available RAM and connected editor (repeats limited to once per minute)");
}

/// Bounded frontend outcomes; no paths, prompts or remote error text cross this boundary.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContinuityJoinNotice {
    LoadFailed,
    FileBlocked,
    AddFailed,
    PreflightBlocked,
    PreflightFailed,
    PreparationFailed,
    AdmissionFailed,
    ExecutionFailed,
    CorrelationFailed,
    MissingBridge,
    Cancelled,
    CancelFailed,
}

#[tauri::command]
pub fn native_logs_continuity_join_notice(
    reason: ContinuityJoinNotice,
    job_id: Option<String>,
) -> Result<(), String> {
    if job_id
        .as_ref()
        .is_some_and(|id| !uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == *id))
    {
        return Err("Invalid ContinuityJoin job identity".into());
    }
    use ContinuityJoinNotice::*;
    let (slot, severity, operation, outcome) = match reason {
        LoadFailed => (0, "ERROR", "session-read", "session unavailable"),
        FileBlocked => (
            1,
            "WARN",
            "file-pick",
            "media validation blocked the selection",
        ),
        AddFailed => (2, "ERROR", "file-pick", "inspection or upload failed"),
        PreflightBlocked => (
            3,
            "WARN",
            "preflight",
            "assembly validation blocked execution",
        ),
        PreflightFailed => (4, "ERROR", "preflight", "assembly preflight unavailable"),
        PreparationFailed => (
            5,
            "ERROR",
            "prepare",
            "transition settings or references could not be prepared",
        ),
        AdmissionFailed => (
            6,
            "ERROR",
            "admission",
            "job admission or snapshot unavailable",
        ),
        ExecutionFailed => (
            7,
            "ERROR",
            "execute",
            "sequence stopped after a job or transport failure; inspect native job diagnostics",
        ),
        CorrelationFailed => (
            8,
            "ERROR",
            "observe",
            "returned job identity did not match the submitted job",
        ),
        MissingBridge => (
            9,
            "ERROR",
            "transition",
            "successful job returned no bridge",
        ),
        Cancelled => (
            10,
            "INFO",
            "cancel",
            "sequence cancelled; no further submissions",
        ),
        CancelFailed => (
            11,
            "ERROR",
            "cancel",
            "owned job cancellation could not be confirmed",
        ),
    };
    static LAST: Mutex<[Option<std::time::Instant>; 12]> = Mutex::new([None; 12]);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last[slot].is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return Ok(());
    }
    last[slot] = Some(std::time::Instant::now());
    let correlation = job_id.map_or(String::new(), |id| format!(" job={id}"));
    push(Source::Deas, &format!("{severity}: Studio ContinuityJoin {operation}{correlation}: {outcome} (repeats limited to once per reason per minute)"));
    Ok(())
}

/// Entries newer than `after` (0 = everything still retained).
#[tauri::command]
pub fn native_logs(after: u64) -> Vec<Entry> {
    self::after(after)
}

/// Drop the retained ring and truncate the on-disk mirror; the next push reopens it.
#[tauri::command]
pub fn native_logs_clear() {
    let mut s = store();
    s.entries.clear();
    s.bytes = 0;
    if let Some(path) = s.file_path.clone() {
        let _ = std::fs::write(path, "");
    }
    s.file = None;
    s.file_bytes = 0;
}

/// Save the given (already filtered) log text through an OS save dialog; cancel returns false.
#[tauri::command]
pub async fn native_logs_export(title: String, text: String) -> Result<bool, String> {
    if title.chars().count() > 240 || title.chars().any(char::is_control) {
        return Err("Invalid save dialog title".into());
    }
    if text.len() > MAX_BYTES * 2 {
        return Err("Log export exceeds the size limit".into());
    }
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("Text", &["txt"])
        .set_file_name("deas-logs.txt")
        .save_file()
        .await
    else {
        return Ok(false);
    };
    std::fs::write(file.path(), text).map_err(|e| format!("Cannot write log export: {e}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The store and its log file are process-wide, so the file tests take turns.
    static FILE_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn probe_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "deas-log-{}-{}-{}",
            std::process::id(),
            tag,
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_log_file_mirrors_every_entry_and_reads_it_back() {
        let _turn = FILE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = probe_dir("mirror");
        let path = attach_data_dir(&dir);
        let marker = "INFO: persistence probe entry for the mirror test";
        push(Source::Deas, marker);
        let on_disk = read_tail(&path).unwrap();
        assert!(
            restore_entries(&on_disk)
                .iter()
                .any(|entry| entry.text == marker),
            "the appended entry must be readable from the log file"
        );
        assert_eq!(native_logs_file().map(PathBuf::from), Some(path));
    }

    #[test]
    fn a_previous_sessions_tail_restores_with_its_sequence_numbers() {
        let _turn = FILE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = probe_dir("restore");
        let path = dir.join(LOG_FILE);
        std::fs::write(
            &path,
            "{\"seq\":3,\"time\":1,\"source\":\"deas\",\"text\":\"INFO: earlier session one\"}\nbroken line\n{\"seq\":7,\"time\":2,\"source\":\"comfyui\",\"text\":\"INFO: earlier session two\"}\n",
        )
        .unwrap();
        let restored = restore_entries(&read_tail(&path).unwrap());
        assert_eq!(restored.len(), 2, "unparsable lines are skipped");
        assert_eq!(restored[1].source, Source::Comfyui);
        let before = native_logs(0).last().map_or(0, |entry| entry.seq);
        attach_data_dir(&dir);
        push(Source::Deas, "INFO: after the restore");
        let entries = native_logs(0);
        assert!(entries
            .iter()
            .any(|entry| entry.text == "INFO: earlier session one"));
        assert!(
            entries.iter().any(|entry| entry.seq > before.max(7)),
            "new entries continue above the restored sequence"
        );
    }

    #[test]
    fn an_oversized_log_file_is_rewritten_with_its_newest_entries() {
        let _turn = FILE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = probe_dir("rotate");
        let path = attach_data_dir(&dir);
        let marker = "INFO: persistence probe entry that must survive rotation";
        for _ in 0..40 {
            push(
                Source::Deas,
                "INFO: filler line to grow the mirrored file beyond its budget",
            );
        }
        push(Source::Deas, marker);
        let (written, size_before, size_after, entries) = {
            let mut s = store();
            let limit = s.file_bytes - 1;
            let (written, size_after) = s.rotate_if_over(limit);
            // Read the tail under the SAME store lock the rotation ran under. The log
            // store is process-wide, so a sibling test's push between rotation and read
            // would otherwise append past what this rotation wrote and break the bound;
            // holding the lock makes the (written, tail) snapshot atomic.
            let entries = restore_entries(&read_tail(&path).unwrap());
            (written, limit + 1, size_after, entries)
        };
        assert!(written > 0, "an oversized file must rotate");
        assert!(
            entries.iter().any(|entry| entry.text == marker),
            "rotation keeps the newest entries"
        );
        // The tail is now read atomically with the rotation, so the bound is exact:
        // rotation wrote `written` lines and the rewritten file's tail holds no more.
        assert!(
            entries.len() <= written,
            "the tail of the rewritten file cannot hold more than what rotation wrote: {} entries vs {written}",
            entries.len()
        );
        assert!(
            size_after <= size_before / 2,
            "the rewritten file leaves room for new lines: {size_after} of {size_before} bytes"
        );
    }

    #[test]
    fn a_long_session_does_not_rewrite_the_file_for_every_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOG_FILE);
        let mut store = Store {
            file: File::create(&path).ok(),
            file_path: Some(path.clone()),
            ..Store::default()
        };
        // Short lines: their JSON is far larger than the text the ring counts.
        for n in 0..1000 {
            store.push(Source::Comfyui, &format!("{n:>40}"));
        }
        let limit = store.file_bytes - 1;
        let (written, size) = store.rotate_if_over(limit);
        assert!(written > 0 && size <= limit / 2);
        assert_eq!(size, std::fs::metadata(&path).unwrap().len());
        let mut rewritten = 0;
        for n in 1000..1100 {
            store.push(Source::Comfyui, &format!("{n:>40}"));
            rewritten += store.rotate_if_over(limit).0;
        }
        assert_eq!(rewritten, 0, "the rotated file has room for new lines");
        let entries = restore_entries(&read_tail(&path).unwrap());
        let first = 1000 - written as u64 + 1;
        assert_eq!(
            entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            (first..=1100).collect::<Vec<_>>(),
            "the newest lines, in order and without a gap"
        );
        assert_eq!(store.entries.len(), 1100, "the Logs view keeps everything");
    }

    #[test]
    fn movie_notices_are_fixed_rate_limited_and_registered() {
        let start = native_logs(0).last().map_or(0, |e| e.seq);
        native_logs_movie_notice("my secret story".into());
        for op in [
            "plan-remote",
            "plan-failed",
            "plan-invalid",
            "plan-applied",
            "join-blocked",
            "join-failed",
            "join-done",
            "join-cancelled",
            "submission-stale",
            "join-fallback",
        ] {
            native_logs_movie_notice(op.into());
            native_logs_movie_notice(op.into());
        }
        let entries: Vec<_> = native_logs(start)
            .into_iter()
            .filter(|e| {
                e.text.contains("Movie Maker story planning")
                    || e.text.contains("Movie Maker assembly")
                    || e.text.contains("Movie Maker step preparation")
            })
            .collect();
        assert_eq!(entries.len(), 10);
        assert!(entries
            .iter()
            .all(|e| e.source == Source::Deas && !e.text.contains("secret")));
        assert!(include_str!("main.rs").contains("deas::native_logs_movie_notice"));
        assert!(include_str!("../permissions/logs.toml").contains("native_logs_movie_notice"));
    }

    #[test]
    fn playback_errors_log_code_and_source_kind_only() {
        let before = native_logs(0).len();
        native_logs_media_playback_error(4, "/home/me/private.mp4".into());
        native_logs_media_playback_error(9, "blob".into());
        native_logs_media_playback_error(4, "blob".into());
        native_logs_media_playback_error(4, "blob".into());
        let lines = native_logs(0);
        let mine: Vec<_> = lines
            .iter()
            .filter(|e| e.text.contains("Studio preview player"))
            .collect();
        assert!(lines.len() >= before);
        assert_eq!(mine.len(), 1);
        assert!(mine[0].text.contains("code=4 source=an in-memory copy"));
        assert!(include_str!("main.rs").contains("deas::native_logs_media_playback_error"));
        assert!(
            include_str!("../permissions/logs.toml").contains("native_logs_media_playback_error")
        );
    }

    #[test]
    fn library_gallery_errors_are_shared_fixed_and_rate_limited() {
        let start = native_logs(0).last().map_or(0, |e| e.seq);
        native_logs_library_error("secret-user-note".into());
        for operation in [
            "clipboard",
            "listing",
            "preview",
            "selection",
            "organization",
            "family",
        ] {
            native_logs_library_error(operation.into());
            native_logs_library_error(operation.into());
        }
        let entries: Vec<_> = native_logs(start)
            .into_iter()
            .filter(|e| {
                e.text.contains("Library gallery")
                    || e.text.contains("Library to Studio")
                    || e.text.contains("Library favorites")
                    || e.text.contains("Library model family")
            })
            .collect();
        assert_eq!(entries.len(), 6);
        assert!(entries
            .iter()
            .all(|e| e.source == Source::Deas && !e.text.contains("secret-user-note")));
        assert!(include_str!("main.rs").contains("deas::native_logs_library_error"));
    }

    #[test]
    fn continuity_join_notices_are_fixed_correlated_rate_limited_and_registered() {
        let id = "11111111-2222-4333-8444-555555555555";
        let cases = [
            ("load-failed", "ERROR", "session-read"),
            ("file-blocked", "WARN", "file-pick"),
            ("add-failed", "ERROR", "file-pick"),
            ("preflight-blocked", "WARN", "preflight"),
            ("preflight-failed", "ERROR", "preflight"),
            ("preparation-failed", "ERROR", "prepare"),
            ("admission-failed", "ERROR", "admission"),
            ("execution-failed", "ERROR", "execute"),
            ("correlation-failed", "ERROR", "observe"),
            ("missing-bridge", "ERROR", "transition"),
            ("cancelled", "INFO", "cancel"),
            ("cancel-failed", "ERROR", "cancel"),
        ];
        for (reason, _, _) in cases {
            let reason =
                serde_json::from_value::<ContinuityJoinNotice>(serde_json::json!(reason)).unwrap();
            native_logs_continuity_join_notice(reason, Some(id.into())).unwrap();
            native_logs_continuity_join_notice(reason, None).unwrap();
        }
        let reports: Vec<_> = native_logs(0)
            .into_iter()
            .filter(|e| e.text.contains(": Studio ContinuityJoin "))
            .collect();
        assert_eq!(reports.len(), cases.len());
        for (entry, (_, severity, operation)) in reports.iter().zip(cases) {
            assert_eq!(entry.source, Source::Deas);
            assert!(entry.text.starts_with(&format!(
                "{severity}: Studio ContinuityJoin {operation} job={id}:"
            )));
            assert!(entry
                .text
                .ends_with("(repeats limited to once per reason per minute)"));
            assert!(entry.text.len() < 300);
        }
        assert!(include_str!("main.rs").contains("deas::native_logs_continuity_join_notice,"));
        assert!(include_str!("lib.rs").contains("native_logs_continuity_join_notice"));
        assert!(include_str!("../permissions/logs.toml")
            .contains("\"native_logs_continuity_join_notice\""));
        assert!(include_str!("../capabilities/main.json").contains("\"allow-native-logs\""));
    }

    #[test]
    fn continuity_join_notices_reject_untrusted_reasons_and_job_identities() {
        for value in [
            serde_json::json!("/private/prompt token=secret"),
            serde_json::json!({"reason":"cancelled"}),
            serde_json::Value::Null,
        ] {
            assert!(serde_json::from_value::<ContinuityJoinNotice>(value).is_err());
        }
        for id in [
            "",
            "/private/movie.mp4",
            "secret\nERROR: forged",
            "11111111222243338444555555555555",
            "11111111-2222-4333-8444-AAAAAAAAAAAA",
        ] {
            assert_eq!(
                native_logs_continuity_join_notice(
                    ContinuityJoinNotice::MissingBridge,
                    Some(id.into())
                ),
                Err("Invalid ContinuityJoin job identity".into())
            );
        }
    }

    #[test]
    fn comfy_drop_errors_are_shared_rate_limited_and_registered() {
        native_logs_comfy_drop_error();
        native_logs_comfy_drop_error();
        let reports: Vec<_> = native_logs(0)
            .into_iter()
            .filter(|e| e.text.starts_with("ERROR: Comfy file-drop:"))
            .collect();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].source, Source::Deas);
        assert!(include_str!("main.rs").contains("deas::native_logs_comfy_drop_error,"));
        assert!(
            include_str!("../permissions/logs.toml").contains("\"native_logs_comfy_drop_error\"")
        );
    }

    #[test]
    fn beginner_catalog_errors_are_fixed_shared_and_rate_limited() {
        native_logs_beginner_error("secret arbitrary text".into());
        native_logs_beginner_error("catalog".into());
        native_logs_beginner_error("catalog".into());
        let reports: Vec<_> = native_logs(0)
            .into_iter()
            .filter(|e| e.text.starts_with("ERROR: beginner Models catalog-read:"))
            .collect();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].source, Source::Deas);
        assert!(!reports[0].text.contains("secret"));
        native_logs_beginner_error("download".into());
        native_logs_beginner_error("download".into());
        let downloads: Vec<_> = native_logs(0)
            .into_iter()
            .filter(|e| e.text.starts_with("ERROR: beginner Models download:"))
            .collect();
        assert_eq!(downloads.len(), 1);
        assert_eq!(downloads[0].source, Source::Deas);
    }

    #[test]
    fn people_image_error_is_fixed_shared_and_rate_limited() {
        native_logs_people_image_error();
        native_logs_people_image_error();
        let entries = native_logs(0);
        let reports: Vec<_> = entries
            .iter()
            .filter(|e| e.text.starts_with("ERROR: Studio PeopleBoxes image-load:"))
            .collect();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].source, Source::Deas);
        assert!(!reports[0].text.contains("private.png"));
    }

    #[test]
    fn reference_media_error_is_fixed_shared_and_rate_limited() {
        native_logs_reference_media_error();
        native_logs_reference_media_error();
        let entries = native_logs(0);
        let reports: Vec<_> = entries
            .iter()
            .filter(|e| {
                e.text
                    .starts_with("ERROR: Studio ReferenceMedia preview/playback:")
            })
            .collect();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].source, Source::Deas);
        assert!(!reports[0].text.contains("private.mp4"));
    }

    #[test]
    fn incremental_reads_and_byte_cap() {
        push(Source::Deas, "first");
        let seq = after(0).last().unwrap().seq;
        push(Source::Comfyui, "second");
        // Other tests share the global store: only assert on this test's own entries.
        assert!(after(seq)
            .iter()
            .any(|e| e.text == "second" && e.source == Source::Comfyui));
        assert!(after(seq).iter().all(|e| e.text != "first"));
    }

    #[test]
    fn byte_cap_evicts_oldest_entries() {
        // A private store: overflowing the shared one would evict entries other tests are reading.
        let mut s = Store::default();
        s.push(Source::Deas, "first");
        let line = "x".repeat(1024 * 1024);
        for _ in 0..12 {
            s.push(Source::Cli, &line);
        }
        assert!(s.bytes <= MAX_BYTES);
        assert_eq!(
            s.bytes,
            s.entries.iter().map(|e| e.text.len()).sum::<usize>()
        );
        assert!(s.entries.iter().all(|e| e.seq > 1));
    }
    #[test]
    fn prompt_notes_storage_error_is_fixed_and_rate_limited() {
        let start = native_logs(0).last().map_or(0, |entry| entry.seq);
        native_logs_prompt_notes_error();
        native_logs_prompt_notes_error();
        let entries: Vec<_> = native_logs(start)
            .into_iter()
            .filter(|entry| entry.text.contains("Studio Notes operation=save"))
            .collect();
        assert_eq!(entries.len(), 1);
        assert!(include_str!("main.rs").contains("deas::native_logs_prompt_notes_error"));
        assert!(include_str!("../permissions/logs.toml").contains("native_logs_prompt_notes_error"));
    }
}
