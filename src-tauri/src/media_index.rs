//! Library media index (PLAN L-06 M5). Two table groups in one SQLite file in the app data dir:
//! user data (`items`, `item_tags`: rating, tags, notes — the source of truth, exported as a JSON
//! backup on every change) and a metadata cache (`files`, `file_loras`, the FTS5 `search` table —
//! rebuildable from the files at any time). A file's identity is its path plus a content
//! fingerprint (size and SHA-256 of the first and last 64 KiB), so user data follows a file moved
//! outside DEAS on the next scan; DEAS's own moves, trash and deletes update the rows directly.
use rusqlite::{
    params, params_from_iter, types::Value, Connection, OptionalExtension, Transaction,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::Duration,
};

#[path = "media_index_meta.rs"]
mod meta;
pub(crate) use meta::probe;

const FILE: &str = "media-index.sqlite3";
const BACKUPS: &str = "media-index-backups";
const LATEST: &str = "latest.json";
/// The user data as it was before `repair_paths` merged rows; the time and `.json` follow.
const BEFORE_REPAIR: &str = "before-path-repair-";
const FORMAT: &str = "deas-media-index";
/// 2 adds `items.review` (L-06 M6), 4 `item_overrides` (L-07 F9); older databases and backups are
/// migrated/accepted.
const SCHEMA: i64 = 4;
const REVIEW_KEEP: &str = "keep";
const KEEP_DAILY: usize = 7;
const KEEP_RESTORE: usize = 3;
const BLOCK: usize = 64 * 1024;
const MAX_PATHS: usize = 500;
const MAX_TAGS: usize = 32;
const MAX_TAG: usize = 64;
const MAX_NOTES: usize = 8 * 1024;
const MAX_RESULTS: usize = 5000;
const MAX_SCAN: usize = 200_000;
const MAX_DEPTH: usize = 16;
const MAX_ROOTS: usize = 4;
const FACET_LIMIT: i64 = 60;
const MAX_BACKUP: u64 = 64 * 1024 * 1024;
const MAX_BACKUP_ITEMS: usize = 1_000_000;
const BATCH: usize = 200;
const MAX_RELEASES: usize = 16;
const MAX_PLATFORM: usize = 40;
const MAX_URL: usize = 2048;
const MAX_RELEASE_NOTE: usize = 1024;
const MAX_SOURCES: usize = 60;
/// Metadata a user may edit in the index (PLAN L-07 F9). Edited values win over the file's own in
/// full-text search and the Model/Family filters and facets; the file itself is never rewritten.
pub(crate) const OVERRIDE_KEYS: [&str; 5] = ["prompt", "model", "family", "seed", "sampler"];
/// Bytes per edited value (prompt-sized).
const MAX_OVERRIDE: usize = 8 * 1024;
/// SQL condition (with `?1` = item id) for an item that holds no user data at all.
const EMPTY_ITEM: &str = "rating IS NULL AND notes = '' AND review IS NULL
   AND NOT EXISTS (SELECT 1 FROM item_tags WHERE item = ?1)
   AND NOT EXISTS (SELECT 1 FROM item_releases WHERE item = ?1)
   AND NOT EXISTS (SELECT 1 FROM item_overrides WHERE item = ?1)
   AND NOT EXISTS (SELECT 1 FROM item_sources WHERE item = ?1 OR source = ?1)";

static DATA: OnceLock<PathBuf> = OnceLock::new();
static SHARED: Mutex<Option<Store>> = Mutex::new(None);
static SCANNING: AtomicBool = AtomicBool::new(false);
static CANCEL: AtomicBool = AtomicBool::new(false);

/// Called once at startup with the app data dir; without it every index command reports unavailable.
pub fn attach(data: &Path) {
    let _ = DATA.set(data.to_path_buf());
}

fn log(level: &str, text: &str) {
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!("{level} [media.index] {text}"),
    );
}

fn db(error: rusqlite::Error) -> String {
    format!("Media index database error: {error}")
}

fn with<T>(op: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
    let dir = DATA
        .get()
        .ok_or("The media index is unavailable (no app data folder)")?;
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if shared.is_none() {
        *shared = Some(Store::open(dir)?);
    }
    op(shared.as_mut().expect("store opened above"))
}

/// Hooks for DEAS's own file operations: best effort, never fail the operation, and never create
/// an index for someone who has not used it yet.
fn with_existing(op: impl FnOnce(&mut Store) -> Result<(), String>) {
    let Some(dir) = DATA.get() else { return };
    if !dir.join(FILE).is_file() {
        return;
    }
    if let Err(error) = with(op) {
        log("WARN", &error);
    }
}

/// A DEAS move (star, unstar, Move to…, folder rename) changed a file's path.
pub(crate) fn relocated(old: &Path, new: &Path) {
    if let (Some(old), Some(new)) = (old.to_str(), new.to_str()) {
        if old != new {
            with_existing(|store| store.relocate(old, new));
        }
    }
}

/// The environment was moved: every file below `old` now lies at the same place below `new`.
pub(crate) fn tree_moved(old: &Path, new: &Path) {
    if let (Some(old), Some(new)) = (old.to_str(), new.to_str()) {
        with_existing(|store| store.relocate_tree(old, new));
    }
}

/// A DEAS export (TVE Finish, Movie Maker stitch) was made from these files (PLAN L-07 F6). Best effort and
/// never fails the export; unlike the move hooks this creates the index, because provenance cannot be
/// recovered later.
pub(crate) fn derived(output: &Path, sources: &[String], kind: &str) {
    let Some(output) = output.to_str() else {
        return;
    };
    if DATA.get().is_none() {
        return;
    }
    if let Err(error) = with(|store| store.derive(output, sources, kind)) {
        log("WARN", &format!("provenance: {error}"));
    }
}

/// These files are about to go to the trash: their user data waits for the content they have now.
pub(crate) fn before_trashing(paths: &[String]) {
    with_existing(|store| store.refresh_fingerprints(paths));
}

/// A file left its folder: trash keeps its user data (a restore or rescan finds it again by path
/// or fingerprint), permanent deletion drops it.
pub(crate) fn removed(path: &str, keep_user_data: bool) {
    with_existing(|store| store.forget(path, keep_user_data));
}

pub(crate) struct Store {
    db: Connection,
    dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemData {
    pub path: String,
    pub rating: Option<u8>,
    pub tags: Vec<String>,
    pub notes: String,
    /// `"keep"` once a review kept the file.
    pub review: Option<String>,
    /// Where the file was posted (PLAN L-07 F5), one record per platform.
    pub releases: Vec<Release>,
    /// Files this one was made from (PLAN L-07 F6).
    pub sources: Vec<Link>,
    /// Files made from this one.
    pub uses: Vec<Link>,
    /// User-edited metadata by `OVERRIDE_KEYS` key (PLAN L-07 F9).
    pub overrides: BTreeMap<String, String>,
}

/// One edited metadata value.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Override {
    pub key: String,
    pub value: String,
}

/// A manual record that a file was posted somewhere. Recording only: DEAS uploads nothing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Release {
    pub platform: String,
    #[serde(default)]
    pub url: String,
    /// `YYYY-MM-DD` or empty.
    #[serde(default)]
    pub posted: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub path: String,
    /// `finish`, `join`, `stitch`, …
    pub kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    pub paths: Vec<String>,
    /// 1–5 sets the rating, 0 clears it, absent leaves it.
    #[serde(default)]
    pub rating: Option<u8>,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
    /// Replaces the notes; absent leaves them.
    #[serde(default)]
    pub notes: Option<String>,
    /// `"keep"` marks the file kept in a review, `""` clears it, absent leaves it.
    #[serde(default)]
    pub review: Option<String>,
    /// Adds or replaces the record for its platform.
    #[serde(default)]
    pub release: Option<Release>,
    /// Removes the record for this platform.
    #[serde(default)]
    pub remove_release: Option<String>,
    /// Sets one edited metadata value (PLAN L-07 F9).
    #[serde(default)]
    pub set_override: Option<Override>,
    /// Removes the edited value for this key.
    #[serde(default)]
    pub clear_override: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    /// Folder whose files (at any depth) are searched.
    pub scope: String,
    #[serde(default)]
    pub text: String,
    pub media: Option<String>,
    pub model: Option<String>,
    pub lora: Option<String>,
    /// `""` matches files whose family is unknown.
    pub family: Option<String>,
    /// 0 matches unrated files.
    pub rating: Option<u8>,
    /// `YYYY-MM` of the file's modification time (local time).
    pub month: Option<String>,
    pub tag: Option<String>,
    /// `"keep"` matches kept files, `""` files no review kept yet.
    pub review: Option<String>,
    /// A platform matches files posted there, `""` files posted nowhere.
    pub posted: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Bucket {
    pub value: String,
    pub count: u64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Facets {
    pub media: Vec<Bucket>,
    pub model: Vec<Bucket>,
    pub lora: Vec<Bucket>,
    pub family: Vec<Bucket>,
    pub rating: Vec<Bucket>,
    pub month: Vec<Bucket>,
    pub tag: Vec<Bucket>,
    pub review: Vec<Bucket>,
    pub posted: Vec<Bucket>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResult {
    pub entries: Vec<crate::media::MediaEntry>,
    pub total: u64,
    pub truncated: bool,
    pub facets: Facets,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub scanned: usize,
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub reassociated: usize,
    pub failed: usize,
    pub truncated: bool,
    pub cancelled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub files: u64,
    pub items: u64,
    pub scanning: bool,
    pub backups: String,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub restored: usize,
    pub unmatched: usize,
    pub snapshot: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupItem {
    path: String,
    fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    releases: Vec<Release>,
    /// Paths of the files this one was made from (each is an item of the same backup).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sources: Vec<Link>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    overrides: BTreeMap<String, String>,
    #[serde(default)]
    updated: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Backup {
    format: String,
    version: i64,
    exported: i64,
    items: Vec<BackupItem>,
}

/// One file found by a scan.
struct Found {
    path: String,
    name: String,
    folder: String,
    media: &'static str,
    size: u64,
    modified: i64,
}

#[derive(Clone, Copy, PartialEq)]
enum Facet {
    Media,
    Model,
    Lora,
    Family,
    Rating,
    Month,
    Tag,
    Review,
    Posted,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn modified_secs(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// Size plus SHA-256 of the first and last 64 KiB: survives renames and moves, cheap on big videos.
pub(crate) fn fingerprint(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    let len = meta.len();
    let mut hash = Sha256::new();
    hash.update(len.to_le_bytes());
    let mut buf = vec![0u8; BLOCK];
    let mut fill = |file: &mut File, hash: &mut Sha256| -> Result<usize, String> {
        let mut filled = 0;
        while filled < BLOCK {
            match file.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) => return Err(e.to_string()),
            }
        }
        hash.update(&buf[..filled]);
        Ok(filled)
    };
    let head = fill(&mut file, &mut hash)?;
    if len > BLOCK as u64 {
        let tail = len.saturating_sub(BLOCK as u64).max(head as u64);
        file.seek(SeekFrom::Start(tail))
            .map_err(|e| e.to_string())?;
        fill(&mut file, &mut hash)?;
    }
    Ok(hash.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn normalize_tag(tag: &str) -> Result<String, String> {
    let tag = tag.split_whitespace().collect::<Vec<_>>().join(" ");
    if tag.is_empty() || tag.chars().count() > MAX_TAG || tag.chars().any(char::is_control) {
        return Err(format!("Tags are 1 to {MAX_TAG} visible characters"));
    }
    Ok(tag)
}

fn clean_platform(platform: &str) -> Result<String, String> {
    let p = platform.split_whitespace().collect::<Vec<_>>().join(" ");
    if p.is_empty() || p.chars().count() > MAX_PLATFORM || p.chars().any(char::is_control) {
        return Err(format!("A platform name is 1 to {MAX_PLATFORM} characters"));
    }
    Ok(p)
}

fn valid_release(r: &Release) -> Result<Release, String> {
    let platform = clean_platform(&r.platform)?;
    let url = r.url.trim().to_owned();
    if !url.is_empty()
        && (url.len() > MAX_URL
            || !(url.starts_with("https://") || url.starts_with("http://"))
            || url.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err("The post link must be an http(s) address without spaces".into());
    }
    let posted = r.posted.trim().to_owned();
    let date_ok = posted.is_empty()
        || (posted.len() == 10
            && posted.as_bytes()[4] == b'-'
            && posted.as_bytes()[7] == b'-'
            && posted
                .chars()
                .enumerate()
                .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
            && (1..=12).contains(&posted[5..7].parse::<u8>().unwrap_or(0))
            && (1..=31).contains(&posted[8..10].parse::<u8>().unwrap_or(0)));
    if !date_ok {
        return Err("The post date is YYYY-MM-DD".into());
    }
    let note = r.note.trim().to_owned();
    if note.len() > MAX_RELEASE_NOTE || note.chars().any(|c| c.is_control() && c != '\n') {
        return Err(format!(
            "A release note is at most {MAX_RELEASE_NOTE} bytes"
        ));
    }
    Ok(Release {
        platform,
        url,
        posted,
        note,
    })
}

fn override_key(key: &str) -> Result<&'static str, String> {
    OVERRIDE_KEYS
        .iter()
        .find(|k| **k == key)
        .copied()
        .ok_or_else(|| format!("Unknown metadata field: {key}"))
}

/// A trimmed edited value: not empty (clear it instead), at most 8 KiB, no control characters
/// besides newline and tab.
fn valid_override(o: &Override) -> Result<(&'static str, String), String> {
    let key = override_key(&o.key)?;
    let value = o.value.trim();
    if value.is_empty() {
        return Err("An edited value cannot be empty; remove it instead".into());
    }
    if value.len() > MAX_OVERRIDE
        || value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(format!(
            "Edited metadata is at most {} KiB of text",
            MAX_OVERRIDE / 1024
        ));
    }
    Ok((key, value.to_owned()))
}

/// SQL for a file's effective `key` (edited value, else the cached `f.<column>`); needs `files f`
/// joined with `items i` on the path. `key` and `column` are crate constants, never user input.
fn effective(key: &str, column: &str) -> String {
    format!("coalesce((SELECT o.value FROM item_overrides o WHERE o.item = i.id AND o.key = '{key}'), f.{column})")
}

fn valid_kind(kind: &str) -> bool {
    !kind.is_empty()
        && kind.len() <= 16
        && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

fn file_path(path: &str) -> Result<PathBuf, String> {
    let file = PathBuf::from(path);
    if !file.is_absolute() {
        return Err("Media path must be absolute".into());
    }
    let meta =
        std::fs::symlink_metadata(&file).map_err(|_| format!("{path}: missing or unreadable"))?;
    if !meta.is_file() {
        return Err(format!("{path}: not a regular file"));
    }
    let name = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Invalid media file name")?;
    crate::media::media_kind(name).ok_or_else(|| format!("{path}: not a media file"))?;
    Ok(file)
}

/// Escapes `%`, `_` and `\` for `LIKE … ESCAPE '\'`.
fn like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// The one spelling the index stores a path in. Windows takes both separators and DEAS produces both
/// (the interface builds `C:\env/ComfyUI/output/raw`, native code joins `C:\env\ComfyUI/output`), but
/// rows are matched as text. Elsewhere a backslash is part of a file name and nothing changes.
fn key(path: &str) -> String {
    if cfg!(windows) {
        let path: PathBuf = Path::new(&path.replace('/', "\\")).components().collect();
        path.to_string_lossy().into_owned()
    } else {
        path.to_owned()
    }
}

/// Where the user data of a trashed file waits: a name below the file itself, which no other file can
/// have. The path is free again, so the next output to use the name starts without marks.
const TRASHED: &str = ".deas-trashed-";
fn trashed_path(path: &str, id: i64) -> String {
    format!("{path}{}{TRASHED}{id}", std::path::MAIN_SEPARATOR)
}

/// The path a trashed file had; other paths unchanged.
fn before_trash(path: &str) -> &str {
    match path.rsplit_once(std::path::MAIN_SEPARATOR) {
        Some((file, name)) if name.starts_with(TRASHED) => file,
        _ => path,
    }
}

/// Half-open byte range of every path below `scope` (`>= prefix`, `< upper`), index friendly.
fn scope_range(scope: &str) -> (String, String) {
    let separator = if scope.contains('\\') && !scope.contains('/') {
        '\\'
    } else {
        '/'
    };
    let prefix = if scope.ends_with(['/', '\\']) {
        scope.to_owned()
    } else {
        format!("{scope}{separator}")
    };
    let last = prefix.chars().last().unwrap_or('/');
    let mut upper = prefix[..prefix.len() - last.len_utf8()].to_owned();
    upper.push(char::from_u32(last as u32 + 1).unwrap_or(last));
    (prefix, upper)
}

/// Words become quoted FTS5 prefix terms (implicit AND); FTS syntax in the input is never interpreted.
fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split_whitespace()
        .take(16)
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

impl Store {
    pub(crate) fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir)
            .map_err(|_| "Cannot open the DEAS data folder for the media index")?;
        let path = dir.join(FILE);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err("Expected a regular media index database".into()),
        }
        let conn = Connection::open(&path).map_err(db)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(db)?;
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
            .map_err(db)?;
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(db)?;
        if version > SCHEMA {
            return Err(
                "The media index was written by a newer DEAS; update DEAS to use it".into(),
            );
        }
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS items (
               id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, fingerprint TEXT NOT NULL,
               rating INTEGER CHECK (rating IS NULL OR rating BETWEEN 1 AND 5),
               notes TEXT NOT NULL DEFAULT '', updated INTEGER NOT NULL,
               review TEXT CHECK (review IS NULL OR review = 'keep')
             );
             CREATE INDEX IF NOT EXISTS items_by_fingerprint ON items(fingerprint);
             CREATE TABLE IF NOT EXISTS item_tags (
               item INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
               tag TEXT NOT NULL COLLATE NOCASE, PRIMARY KEY (item, tag)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS item_tags_by_tag ON item_tags(tag);
             CREATE TABLE IF NOT EXISTS files (
               id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, name TEXT NOT NULL, folder TEXT NOT NULL,
               media TEXT NOT NULL, size INTEGER NOT NULL, modified INTEGER NOT NULL, fingerprint TEXT NOT NULL,
               width INTEGER, height INTEGER, duration REAL, prompt TEXT, model TEXT, family TEXT,
               seed TEXT, sampler TEXT, scanned INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS files_by_fingerprint ON files(fingerprint);
             CREATE INDEX IF NOT EXISTS files_by_model ON files(model);
             CREATE INDEX IF NOT EXISTS files_by_modified ON files(modified);
             CREATE TABLE IF NOT EXISTS file_loras (
               file INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE, lora TEXT NOT NULL,
               PRIMARY KEY (file, lora)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS file_loras_by_lora ON file_loras(lora);
             CREATE TABLE IF NOT EXISTS item_releases (
               item INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
               platform TEXT NOT NULL COLLATE NOCASE, url TEXT NOT NULL DEFAULT '',
               posted TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '',
               PRIMARY KEY (item, platform)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS item_releases_by_platform ON item_releases(platform);
             CREATE TABLE IF NOT EXISTS item_sources (
               item INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
               source INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
               kind TEXT NOT NULL, PRIMARY KEY (item, source),
               CHECK (item <> source)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS item_sources_by_source ON item_sources(source);
             CREATE TABLE IF NOT EXISTS item_overrides (
               item INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
               key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (item, key)
             ) WITHOUT ROWID;
             CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(
               name, prompt, model, loras, tags, notes, tokenize = 'unicode61 remove_diacritics 2'
             );
",
        )
        .map_err(db)?;
        if version == 1 {
            conn.execute_batch(
                "ALTER TABLE items ADD COLUMN review TEXT CHECK (review IS NULL OR review = 'keep')",
            )
            .map_err(db)?;
        }
        conn.pragma_update(None, "user_version", SCHEMA)
            .map_err(db)?;
        let mut store = Self {
            db: conn,
            dir: dir.to_path_buf(),
        };
        if cfg!(windows) {
            store.repair()?;
        }
        Ok(store)
    }

    /// DEAS up to 0.4.30 stored Windows paths as given, so one file could own two rows. Runs on
    /// every open: an older DEAS may have written such rows again.
    fn repair(&mut self) -> Result<(), String> {
        let mixed = |table: &str| -> Result<bool, String> {
            self.db
                .query_row(
                    &format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE instr(path, '/') > 0)"),
                    [],
                    |r| r.get(0),
                )
                .map_err(db)
        };
        let items = mixed("items")?;
        if !items && !mixed("files")? {
            return Ok(());
        }
        let mut merge = items && Self::doubled(&self.db)?;
        if merge {
            // Never over an earlier copy: that one may hold what this one no longer does.
            let before = (now()..)
                .map(|at| self.backups().join(format!("{BEFORE_REPAIR}{at}.json")))
                .find(|path| !path.exists())
                .unwrap_or_default();
            let saved = std::fs::create_dir_all(self.backups())
                .map_err(|e| e.to_string())
                .and_then(|_| Self::write_json(&before, &self.export()?));
            if let Err(error) = saved {
                // Never merge user data without a way back; the next open tries again.
                log(
                    "WARN",
                    &format!("operation=repair-paths not merged: {error}"),
                );
                merge = false;
            }
        }
        // Immediate: a scan opens its own connection and may repair at the same time.
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db)?;
        let repaired = Self::repair_paths(&tx, merge)?;
        tx.commit().map_err(db)?;
        if repaired > 0 {
            log("INFO", &format!("operation=repair-paths items={repaired}"));
            if let Err(error) = self.write_backup() {
                log("WARN", &format!("backup: {error}"));
            }
        }
        Ok(())
    }

    /// Rows of `table` whose path is not in its `key` spelling.
    fn mixed_rows(conn: &Connection, table: &str) -> Result<Vec<(i64, String)>, String> {
        let mut query = conn
            .prepare(&format!(
                "SELECT id, path FROM {table} WHERE instr(path, '/') > 0"
            ))
            .map_err(db)?;
        let rows = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }

    fn item_at(conn: &Connection, path: &str) -> Result<Option<(i64, String)>, String> {
        conn.query_row(
            "SELECT id, fingerprint FROM items WHERE path = ?1",
            [path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(db)
    }

    /// Whether `repair_paths` would merge anything.
    fn doubled(conn: &Connection) -> Result<bool, String> {
        let mut seen = HashSet::new();
        for (_, path) in Self::mixed_rows(conn, "items")? {
            let own = Self::item_at(conn, &path)?.map(|(_, print)| print);
            let path = key(&path);
            let twin = Self::item_at(conn, &path)?.map(|(_, print)| print);
            if (twin.is_some() && twin == own) || !seen.insert((path, own)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Gives every row its `key` spelling and merges rows of the same file: the row changed last
    /// wins, the older one fills what is missing, and tags, notes, releases and links of both are
    /// kept. Rows with other content belong to two files that had the path one after the other:
    /// the one that matches the file on disk gets the path, the other keeps its old spelling until
    /// a scan finds its file. So does a row alone at the path of a file with other content. Cached files are dropped; the next scan reads them again.
    fn repair_paths(conn: &Connection, merge: bool) -> Result<usize, String> {
        for (id, _) in Self::mixed_rows(conn, "files")? {
            Self::drop_file(conn, id)?;
        }
        let mut repaired = 0;
        for (id, old) in Self::mixed_rows(conn, "items")? {
            let path = key(&old);
            let set = |id: i64, path: &str| {
                conn.execute(
                    "UPDATE items SET path = ?1 WHERE id = ?2",
                    params![path, id],
                )
                .map_err(db)
            };
            let own = Self::item_at(conn, &old)?.map(|(_, own)| own);
            match Self::item_at(conn, &path)? {
                None => {
                    let there = fingerprint(Path::new(&path)).ok();
                    if there.is_some() && there != own {
                        continue;
                    }
                    set(id, &path)?
                }
                Some((twin, print)) => {
                    if own.as_ref() == Some(&print) {
                        if !merge {
                            continue;
                        }
                        let keep = Self::merge_items(conn, id, twin)?;
                        set(keep, &path)?
                    } else if own.is_some() && fingerprint(Path::new(&path)).ok() == own {
                        // Paths are unique: step aside first.
                        set(twin, &format!("{old}/"))?;
                        set(id, &path)?;
                        set(twin, &old)?
                    } else {
                        continue;
                    }
                }
            };
            repaired += 1;
            Self::refresh_search_path(conn, &path)?;
        }
        Ok(repaired)
    }

    /// Folds the older of two items into the newer one and returns the id that is left.
    fn merge_items(conn: &Connection, a: i64, b: i64) -> Result<i64, String> {
        let read = |id: i64| -> Result<(i64, String), String> {
            conn.query_row(
                "SELECT updated, notes FROM items WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(db)
        };
        let (one, two) = (read(a)?, read(b)?);
        let ((keep, notes), (old, old_notes)) = if one.0 >= two.0 {
            ((a, one.1), (b, two.1))
        } else {
            ((b, two.1), (a, one.1))
        };
        let both = if notes.is_empty() {
            old_notes
        } else if old_notes.is_empty() || notes.contains(&old_notes) {
            notes
        } else {
            let both = format!("{notes}\n\n{old_notes}");
            // Too long together: the older note stays in the backup made before the repair.
            if both.len() > MAX_NOTES {
                notes
            } else {
                both
            }
        };
        conn.execute(
            "UPDATE items SET notes = ?3,
               rating = coalesce(rating, (SELECT rating FROM items WHERE id = ?2)),
               review = coalesce(review, (SELECT review FROM items WHERE id = ?2)) WHERE id = ?1",
            params![keep, old, both],
        )
        .map_err(db)?;
        for sql in [
            "INSERT OR IGNORE INTO item_tags (item, tag) SELECT ?1, tag FROM item_tags WHERE item = ?2",
            "INSERT OR IGNORE INTO item_releases (item, platform, url, posted, note)
             SELECT ?1, platform, url, posted, note FROM item_releases WHERE item = ?2",
            "INSERT OR IGNORE INTO item_overrides (item, key, value)
             SELECT ?1, key, value FROM item_overrides WHERE item = ?2",
            "INSERT OR IGNORE INTO item_sources (item, source, kind)
             SELECT ?1, source, kind FROM item_sources WHERE item = ?2 AND source <> ?1",
            "INSERT OR IGNORE INTO item_sources (item, source, kind)
             SELECT item, ?1, kind FROM item_sources WHERE source = ?2 AND item <> ?1",
        ] {
            conn.execute(sql, [keep, old]).map_err(db)?;
        }
        conn.execute("DELETE FROM items WHERE id = ?1", [old])
            .map_err(db)?;
        Ok(keep)
    }

    fn backups(&self) -> PathBuf {
        self.dir.join(BACKUPS)
    }

    // ── search rows ─────────────────────────────────────────────────────────

    fn refresh_search(conn: &Connection, id: i64) -> Result<(), String> {
        conn.execute("DELETE FROM search WHERE rowid = ?1", [id])
            .map_err(db)?;
        conn.execute(
            "INSERT INTO search (rowid, name, prompt, model, loras, tags, notes)
             SELECT f.id, f.name,
               coalesce((SELECT o.value FROM items i JOIN item_overrides o ON o.item = i.id WHERE i.path = f.path AND o.key = 'prompt'), f.prompt, ''),
               coalesce((SELECT o.value FROM items i JOIN item_overrides o ON o.item = i.id WHERE i.path = f.path AND o.key = 'model'), f.model, ''),
               coalesce((SELECT group_concat(lora, ' ') FROM file_loras WHERE file = f.id), ''),
               coalesce((SELECT group_concat(t.tag, ' ') FROM items i JOIN item_tags t ON t.item = i.id WHERE i.path = f.path), ''),
               coalesce((SELECT notes FROM items WHERE path = f.path), '')
             FROM files f WHERE f.id = ?1",
            [id],
        )
        .map_err(db)?;
        Ok(())
    }

    fn refresh_search_path(conn: &Connection, path: &str) -> Result<(), String> {
        let id: Option<i64> = conn
            .query_row("SELECT id FROM files WHERE path = ?1", [path], |r| r.get(0))
            .optional()
            .map_err(db)?;
        id.map_or(Ok(()), |id| Self::refresh_search(conn, id))
    }

    fn drop_file(conn: &Connection, id: i64) -> Result<(), String> {
        conn.execute("DELETE FROM search WHERE rowid = ?1", [id])
            .map_err(db)?;
        conn.execute("DELETE FROM files WHERE id = ?1", [id])
            .map_err(db)?;
        Ok(())
    }

    fn put_file(
        tx: &Transaction,
        found: &Found,
        fingerprint: &str,
        summary: &meta::Summary,
        family: Option<String>,
    ) -> Result<(), String> {
        let id: Option<i64> = tx
            .query_row("SELECT id FROM files WHERE path = ?1", [&found.path], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db)?;
        let values = params![
            found.path,
            found.name,
            found.folder,
            found.media,
            found.size as i64,
            found.modified,
            fingerprint,
            summary.width,
            summary.height,
            summary.duration,
            summary.prompt,
            summary.model,
            family,
            summary.seed,
            summary.sampler,
            now()
        ];
        let id = match id {
            Some(id) => {
                tx.execute(
                    "UPDATE files SET name = ?2, folder = ?3, media = ?4, size = ?5, modified = ?6,
                       fingerprint = ?7, width = ?8, height = ?9, duration = ?10, prompt = ?11, model = ?12,
                       family = ?13, seed = ?14, sampler = ?15, scanned = ?16 WHERE path = ?1",
                    values,
                )
                .map_err(db)?;
                tx.execute("DELETE FROM file_loras WHERE file = ?1", [id])
                    .map_err(db)?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO files (path, name, folder, media, size, modified, fingerprint, width, height,
                       duration, prompt, model, family, seed, sampler, scanned)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                    values,
                )
                .map_err(db)?;
                tx.last_insert_rowid()
            }
        };
        for lora in &summary.loras {
            tx.execute(
                "INSERT OR IGNORE INTO file_loras (file, lora) VALUES (?1, ?2)",
                params![id, lora],
            )
            .map_err(db)?;
        }
        Self::refresh_search(tx, id)
    }

    // ── DEAS file operations ────────────────────────────────────────────────

    fn relocate(&mut self, old: &str, new: &str) -> Result<(), String> {
        let (old, new) = (&*key(old), &*key(new));
        if old == new {
            return Ok(());
        }
        let tx = self.db.transaction().map_err(db)?;
        // No-clobber moves never land on an indexed file; a stale cache row there is dropped.
        let stale: Option<i64> = tx
            .query_row("SELECT id FROM files WHERE path = ?1", [new], |r| r.get(0))
            .optional()
            .map_err(db)?;
        if let Some(id) = stale {
            Self::drop_file(&tx, id)?;
        }
        // A row already at the new path belongs to a file that is gone, unless the moved file has
        // no row and the content matches: then it was moved away without the index noticing.
        if let Some((there, print)) = Self::item_at(&tx, new)? {
            if Self::item_at(&tx, old)?.is_some() || fingerprint(Path::new(new)).ok() != Some(print)
            {
                tx.execute("DELETE FROM items WHERE id = ?1", [there])
                    .map_err(db)?;
            }
        }
        let target = Path::new(new);
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = target
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        tx.execute(
            "UPDATE files SET path = ?1, name = ?2, folder = ?3 WHERE path = ?4",
            params![new, name, folder, old],
        )
        .map_err(db)?;
        tx.execute(
            "UPDATE items SET path = ?1 WHERE path = ?2",
            params![new, old],
        )
        .map_err(db)?;
        Self::refresh_search_path(&tx, new)?;
        tx.commit().map_err(db)
    }

    /// Rows below `old` follow a moved folder tree. Where the new place already has a row, the old one
    /// stays as it is: a scan finds its file by content.
    fn relocate_tree(&mut self, old: &str, new: &str) -> Result<(), String> {
        let (low, high) = scope_range(&key(old));
        let (target, _) = scope_range(&key(new));
        // Without the separator at the end, so that `folder` can be the moved folder itself.
        let (from, to) = (&low[..low.len() - 1], &target[..target.len() - 1]);
        let tx = self.db.transaction().map_err(db)?;
        for (table, folder) in [
            ("files", ", folder = ?1 || substr(folder, length(?2) + 1)"),
            ("items", ""),
        ] {
            tx.execute(
                &format!("UPDATE OR IGNORE {table} SET path = ?1 || substr(path, length(?2) + 1){folder} WHERE path >= ?3 AND path < ?4"),
                params![to, from, low, high],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)?;
        if let Err(error) = self.write_backup() {
            log("WARN", &format!("backup: {error}"));
        }
        Ok(())
    }

    fn forget(&mut self, path: &str, keep_user_data: bool) -> Result<(), String> {
        let path = &*key(path);
        let tx = self.db.transaction().map_err(db)?;
        let id: Option<i64> = tx
            .query_row("SELECT id FROM files WHERE path = ?1", [path], |r| r.get(0))
            .optional()
            .map_err(db)?;
        if let Some(id) = id {
            Self::drop_file(&tx, id)?;
        }
        let dropped = !keep_user_data
            && tx
                .execute("DELETE FROM items WHERE path = ?1", [path])
                .map_err(db)?
                > 0;
        if keep_user_data {
            if let Some((id, _)) = Self::item_at(&tx, path)? {
                tx.execute(
                    "UPDATE items SET path = ?1 WHERE id = ?2",
                    params![trashed_path(path, id), id],
                )
                .map_err(db)?;
            }
        }
        tx.commit().map_err(db)?;
        if dropped {
            self.write_backup()?;
        }
        Ok(())
    }

    /// A file edited in place after it was rated has other content than its row remembers.
    fn refresh_fingerprints(&mut self, paths: &[String]) -> Result<(), String> {
        for path in paths {
            let path = &*key(path);
            let Some((id, old)) = Self::item_at(&self.db, path)? else {
                continue;
            };
            if let Some(now) = fingerprint(Path::new(path)).ok().filter(|now| *now != old) {
                self.db
                    .execute(
                        "UPDATE items SET fingerprint = ?1 WHERE id = ?2",
                        params![now, id],
                    )
                    .map_err(db)?;
            }
        }
        Ok(())
    }

    /// Gives restored files their user data back at once, without waiting for a scan: the trashed row of
    /// the same path and content, unless the file has data of its own by now.
    pub(crate) fn reclaim(&mut self, paths: &[String]) -> Result<(), String> {
        for path in paths {
            let path = &*key(path);
            if Self::item_at(&self.db, path)?.is_some() {
                continue;
            }
            let (low, high) = scope_range(&format!("{path}{}", std::path::MAIN_SEPARATOR));
            let waiting: Vec<(i64, String)> = {
                let mut query = self
                    .db
                    .prepare_cached("SELECT id, fingerprint, path FROM items WHERE path >= ?1 AND path < ?2 ORDER BY id DESC")
                    .map_err(db)?;
                let rows = query
                    .query_map([&low, &high], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))
                    })
                    .map_err(db)?;
                rows.filter_map(Result::ok)
                    .filter(|(.., at)| before_trash(at) == path)
                    .map(|(id, print, _)| (id, print))
                    .collect()
            };
            if waiting.is_empty() {
                continue;
            }
            let Ok(print) = fingerprint(Path::new(path)) else {
                continue;
            };
            if let Some((id, _)) = waiting.iter().find(|(_, own)| *own == print) {
                let tx = self.db.transaction().map_err(db)?;
                tx.execute(
                    "UPDATE items SET path = ?1 WHERE id = ?2",
                    params![path, id],
                )
                .map_err(db)?;
                Self::refresh_search_path(&tx, path)?;
                tx.commit().map_err(db)?;
            }
        }
        Ok(())
    }

    // ── user data ───────────────────────────────────────────────────────────

    /// One answer per given path, in the caller's spelling.
    pub(crate) fn get(&self, paths: &[String]) -> Result<Vec<ItemData>, String> {
        let shown = |link: Link| Link {
            path: before_trash(&link.path).to_owned(),
            ..link
        };
        paths
            .iter()
            .map(|path| {
                let row: Option<(i64, Option<u8>, String, Option<String>)> = self
                    .db
                    .query_row(
                        "SELECT id, rating, notes, review FROM items WHERE path = ?1",
                        [key(path)],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()
                    .map_err(db)?;
                let Some((id, rating, notes, review)) = row else {
                    return Ok(ItemData {
                        path: path.clone(),
                        rating: None,
                        tags: vec![],
                        notes: String::new(),
                        review: None,
                        releases: vec![],
                        sources: vec![],
                        uses: vec![],
                        overrides: BTreeMap::new(),
                    });
                };
                let mut query = self
                    .db
                    .prepare_cached("SELECT tag FROM item_tags WHERE item = ?1 ORDER BY tag")
                    .map_err(db)?;
                let tags = query
                    .query_map([id], |r| r.get(0))
                    .map_err(db)?
                    .collect::<Result<_, _>>()
                    .map_err(db)?;
                Ok(ItemData {
                    path: path.clone(),
                    rating,
                    tags,
                    notes,
                    review,
                    releases: Self::releases_of(&self.db, id)?,
                    sources: Self::links(&self.db, "SELECT s.path, l.kind FROM item_sources l JOIN items s ON s.id = l.source WHERE l.item = ?1 ORDER BY s.path", id)?.into_iter().map(shown).collect(),
                    uses: Self::links(&self.db, "SELECT o.path, l.kind FROM item_sources l JOIN items o ON o.id = l.item WHERE l.source = ?1 ORDER BY o.path", id)?.into_iter().map(shown).collect(),
                    overrides: Self::overrides_of(&self.db, id)?,
                })
            })
            .collect()
    }

    fn overrides_of(conn: &Connection, id: i64) -> Result<BTreeMap<String, String>, String> {
        let mut query = conn
            .prepare_cached("SELECT key, value FROM item_overrides WHERE item = ?1")
            .map_err(db)?;
        let rows = query
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }

    fn releases_of(conn: &Connection, id: i64) -> Result<Vec<Release>, String> {
        let mut query = conn
            .prepare_cached("SELECT platform, url, posted, note FROM item_releases WHERE item = ?1 ORDER BY platform")
            .map_err(db)?;
        let rows = query
            .query_map([id], |r| {
                Ok(Release {
                    platform: r.get(0)?,
                    url: r.get(1)?,
                    posted: r.get(2)?,
                    note: r.get(3)?,
                })
            })
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }

    fn links(conn: &Connection, sql: &str, id: i64) -> Result<Vec<Link>, String> {
        let mut query = conn.prepare_cached(sql).map_err(db)?;
        let rows = query
            .query_map([id], |r| {
                Ok(Link {
                    path: r.get(0)?,
                    kind: r.get(1)?,
                })
            })
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }

    /// Records that `output` was made from `sources` (PLAN L-07 F6). Every existing file gets an item
    /// (indexed now if needed); missing sources are skipped. An earlier record for the same output is replaced.
    pub(crate) fn derive(
        &mut self,
        output: &str,
        sources: &[String],
        kind: &str,
    ) -> Result<(), String> {
        if !valid_kind(kind) || sources.is_empty() || sources.len() > MAX_SOURCES {
            return Err("Invalid provenance record".into());
        }
        // Before the rows below: a new empty one would hide the data of a restored file for good.
        self.reclaim(sources)?;
        self.reclaim(&[output.to_owned()])?;
        let mut seen = HashSet::new();
        let mut prepared = Vec::new();
        for path in std::iter::once(output).chain(sources.iter().map(String::as_str)) {
            if !seen.insert(key(path)) {
                continue;
            }
            let Ok(file) = file_path(path) else {
                if path == output {
                    return Err("The export is not a readable file".into());
                }
                continue;
            };
            prepared.push((key(path), file.clone(), fingerprint(&file)?));
        }
        if prepared.len() < 2 {
            return Ok(());
        }
        let missing: Vec<(Found, String, meta::Summary)> = prepared
            .iter()
            .filter(|(path, ..)| {
                self.db
                    .query_row("SELECT 1 FROM files WHERE path = ?1", [path], |_| Ok(()))
                    .optional()
                    .ok()
                    .flatten()
                    .is_none()
            })
            .filter_map(|(_, file, fp)| Some((describe(file)?, fp.clone(), summarize(file))))
            .collect();
        let tx = self.db.transaction().map_err(db)?;
        for (found, fp, summary) in &missing {
            Self::put_file(&tx, found, fp, summary, None)?;
        }
        let stamp = now();
        let mut ids = Vec::with_capacity(prepared.len());
        for (path, _, fp) in &prepared {
            tx.execute(
                "INSERT INTO items (path, fingerprint, updated) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET fingerprint = excluded.fingerprint, updated = excluded.updated",
                params![path, fp, stamp],
            )
            .map_err(db)?;
            ids.push(
                tx.query_row("SELECT id FROM items WHERE path = ?1", [path], |r| {
                    r.get::<_, i64>(0)
                })
                .map_err(db)?,
            );
        }
        tx.execute("DELETE FROM item_sources WHERE item = ?1", [ids[0]])
            .map_err(db)?;
        for source in &ids[1..] {
            tx.execute(
                "INSERT OR IGNORE INTO item_sources (item, source, kind) VALUES (?1, ?2, ?3)",
                params![ids[0], source, kind],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)?;
        if let Err(error) = self.write_backup() {
            log("WARN", &format!("backup: {error}"));
        }
        Ok(())
    }

    /// Applies one change to up to 500 files. Files not in the cache yet are indexed now, so the
    /// change is searchable at once. Items left without rating, tags and notes are removed.
    pub(crate) fn set(
        &mut self,
        change: &Change,
        family: &mut dyn FnMut(&str) -> Option<String>,
    ) -> Result<Vec<ItemData>, String> {
        let mut seen = HashSet::new();
        let paths: Vec<String> = change
            .paths
            .iter()
            .filter(|p| seen.insert((*p).clone()))
            .cloned()
            .collect();
        if paths.is_empty() || paths.len() > MAX_PATHS {
            return Err(format!("Select 1 to {MAX_PATHS} files"));
        }
        self.reclaim(&paths)?;
        if change.rating.is_some_and(|r| r > 5) {
            return Err("Ratings are 1 to 5 stars (0 clears)".into());
        }
        if change
            .review
            .as_deref()
            .is_some_and(|r| !r.is_empty() && r != REVIEW_KEEP)
        {
            return Err("The review state is \"keep\" or empty".into());
        }
        let add = change
            .add_tags
            .iter()
            .map(|t| normalize_tag(t))
            .collect::<Result<Vec<_>, _>>()?;
        let remove = change
            .remove_tags
            .iter()
            .map(|t| normalize_tag(t))
            .collect::<Result<Vec<_>, _>>()?;
        if add.len() > MAX_TAGS || remove.len() > MAX_TAGS {
            return Err(format!("At most {MAX_TAGS} tags per change"));
        }
        let notes = change.notes.as_deref().map(str::trim);
        if notes.is_some_and(|n| {
            n.len() > MAX_NOTES
                || n.chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        }) {
            return Err(format!(
                "Notes are at most {} KiB of text",
                MAX_NOTES / 1024
            ));
        }
        let release = change.release.as_ref().map(valid_release).transpose()?;
        let remove_release = change
            .remove_release
            .as_deref()
            .map(clean_platform)
            .transpose()?;
        let set_override = change
            .set_override
            .as_ref()
            .map(valid_override)
            .transpose()?;
        let clear_override = change
            .clear_override
            .as_deref()
            .map(override_key)
            .transpose()?;
        // Validate and fingerprint every file before anything is written.
        let mut prepared = Vec::with_capacity(paths.len());
        for path in &paths {
            let file = file_path(path)?;
            prepared.push((key(path), file.clone(), fingerprint(&file)?));
        }
        let missing: Vec<(Found, String, meta::Summary, Option<String>)> = prepared
            .iter()
            .filter(|(path, ..)| {
                self.db
                    .query_row("SELECT 1 FROM files WHERE path = ?1", [path], |_| Ok(()))
                    .optional()
                    .ok()
                    .flatten()
                    .is_none()
            })
            .filter_map(|(_, file, fp)| {
                let found = describe(file)?;
                let summary = summarize(file);
                let fam = summary.model.as_deref().and_then(&mut *family);
                Some((found, fp.clone(), summary, fam))
            })
            .collect();
        let tx = self.db.transaction().map_err(db)?;
        for (found, fp, summary, fam) in &missing {
            Self::put_file(&tx, found, fp, summary, fam.clone())?;
        }
        let stamp = now();
        for (path, _, fp) in &prepared {
            tx.execute(
                "INSERT INTO items (path, fingerprint, updated) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET fingerprint = excluded.fingerprint, updated = excluded.updated",
                params![path, fp, stamp],
            )
            .map_err(db)?;
            let id: i64 = tx
                .query_row("SELECT id FROM items WHERE path = ?1", [path], |r| r.get(0))
                .map_err(db)?;
            if let Some(rating) = change.rating {
                tx.execute(
                    "UPDATE items SET rating = ?1 WHERE id = ?2",
                    params![(rating > 0).then_some(rating), id],
                )
                .map_err(db)?;
            }
            if let Some(review) = &change.review {
                tx.execute(
                    "UPDATE items SET review = ?1 WHERE id = ?2",
                    params![(!review.is_empty()).then_some(review), id],
                )
                .map_err(db)?;
            }
            if let Some(notes) = notes {
                tx.execute(
                    "UPDATE items SET notes = ?1 WHERE id = ?2",
                    params![notes, id],
                )
                .map_err(db)?;
            }
            for tag in &remove {
                tx.execute(
                    "DELETE FROM item_tags WHERE item = ?1 AND tag = ?2",
                    params![id, tag],
                )
                .map_err(db)?;
            }
            for tag in &add {
                let count: i64 = tx
                    .query_row(
                        "SELECT count(*) FROM item_tags WHERE item = ?1",
                        [id],
                        |r| r.get(0),
                    )
                    .map_err(db)?;
                if count as usize >= MAX_TAGS {
                    return Err(format!("A file holds at most {MAX_TAGS} tags"));
                }
                tx.execute(
                    "INSERT OR IGNORE INTO item_tags (item, tag) VALUES (?1, ?2)",
                    params![id, tag],
                )
                .map_err(db)?;
            }
            if let Some(platform) = &remove_release {
                tx.execute(
                    "DELETE FROM item_releases WHERE item = ?1 AND platform = ?2",
                    params![id, platform],
                )
                .map_err(db)?;
            }
            if let Some(r) = &release {
                let count: i64 = tx
                    .query_row(
                        "SELECT count(*) FROM item_releases WHERE item = ?1 AND platform <> ?2",
                        params![id, r.platform],
                        |row| row.get(0),
                    )
                    .map_err(db)?;
                if count as usize >= MAX_RELEASES {
                    return Err(format!(
                        "A file holds at most {MAX_RELEASES} release records"
                    ));
                }
                tx.execute(
                    "INSERT INTO item_releases (item, platform, url, posted, note) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(item, platform) DO UPDATE SET platform = excluded.platform, url = excluded.url,
                       posted = excluded.posted, note = excluded.note",
                    params![id, r.platform, r.url, r.posted, r.note],
                )
                .map_err(db)?;
            }
            if let Some(key) = clear_override {
                tx.execute(
                    "DELETE FROM item_overrides WHERE item = ?1 AND key = ?2",
                    params![id, key],
                )
                .map_err(db)?;
            }
            if let Some((key, value)) = &set_override {
                tx.execute(
                    "INSERT INTO item_overrides (item, key, value) VALUES (?1, ?2, ?3)
                     ON CONFLICT(item, key) DO UPDATE SET value = excluded.value",
                    params![id, key, value],
                )
                .map_err(db)?;
            }
            tx.execute(
                &format!("DELETE FROM items WHERE id = ?1 AND {EMPTY_ITEM}"),
                [id],
            )
            .map_err(db)?;
            Self::refresh_search_path(&tx, path)?;
        }
        tx.commit().map_err(db)?;
        if let Err(error) = self.write_backup() {
            log("WARN", &format!("backup: {error}"));
        }
        self.get(&paths)
    }

    // ── scan ────────────────────────────────────────────────────────────────

    /// Incremental scan of folder trees: unchanged size and modification time skip the file;
    /// `rebuild` clears the whole cache first. Files gone from a scanned tree leave the cache.
    pub(crate) fn scan(
        &mut self,
        roots: &[PathBuf],
        rebuild: bool,
        family: &mut dyn FnMut(&str) -> Option<String>,
        progress: &mut dyn FnMut(usize, usize),
        cancel: &AtomicBool,
    ) -> Result<ScanReport, String> {
        let mut report = ScanReport::default();
        if rebuild {
            self.db
                .execute_batch("DELETE FROM search; DELETE FROM file_loras; DELETE FROM files;")
                .map_err(db)?;
        }
        let roots: Vec<PathBuf> = roots
            .iter()
            .map(|r| r.to_str().map_or_else(|| r.clone(), |r| key(r).into()))
            .collect();
        // A root inside another root is walked once, as part of the outer one.
        let mut outer: Vec<PathBuf> = Vec::new();
        for root in &roots {
            if !roots.iter().any(|o| o != root && root.starts_with(o)) && !outer.contains(root) {
                outer.push(root.clone());
            }
        }
        let roots = outer.as_slice();
        let mut found = Vec::new();
        for root in roots {
            report.truncated |= walk(root, &mut found);
        }
        let total = found.len();
        report.scanned = total;
        progress(0, total);
        let mut seen: HashMap<String, HashSet<String>> = HashMap::new();
        let mut batch: Vec<(Found, String, meta::Summary, Option<String>)> = Vec::new();
        for (done, file) in found.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                report.cancelled = true;
                break;
            }
            let known: Option<(i64, i64)> = self
                .db
                .query_row(
                    "SELECT size, modified FROM files WHERE path = ?1",
                    [&file.path],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(db)?;
            for root in roots {
                if Path::new(&file.path).starts_with(root) {
                    seen.entry(root.to_string_lossy().into_owned())
                        .or_default()
                        .insert(file.path.clone());
                }
            }
            if known == Some((file.size as i64, file.modified)) {
                report.unchanged += 1;
            } else {
                match fingerprint(Path::new(&file.path)) {
                    Ok(fp) => {
                        let summary = summarize(Path::new(&file.path));
                        let fam = summary.model.as_deref().and_then(&mut *family);
                        batch.push((file, fp, summary, fam));
                    }
                    Err(_) => report.failed += 1,
                }
            }
            if batch.len() >= BATCH {
                report.indexed += self.flush(&mut batch)?;
            }
            if done % 50 == 49 {
                progress(done + 1, total);
            }
        }
        report.indexed += self.flush(&mut batch)?;
        if !report.cancelled && !report.truncated {
            if cfg!(windows) {
                report.removed += self.drop_other_case(seen.values().flatten())?;
            }
            for root in roots {
                let Some(scope) = root.to_str() else { continue };
                let keep = seen.remove(scope).unwrap_or_default();
                let (low, high) = scope_range(scope);
                let gone: Vec<(i64, String)> = {
                    let mut query = self
                        .db
                        .prepare("SELECT id, path FROM files WHERE path >= ?1 AND path < ?2")
                        .map_err(db)?;
                    let rows = query
                        .query_map([&low, &high], |r| Ok((r.get(0)?, r.get(1)?)))
                        .map_err(db)?;
                    rows.filter_map(Result::ok)
                        .filter(|(_, p): &(i64, String)| !keep.contains(p))
                        .collect()
                };
                let tx = self.db.transaction().map_err(db)?;
                for (id, _) in &gone {
                    Self::drop_file(&tx, *id)?;
                }
                tx.commit().map_err(db)?;
                report.removed += gone.len();
            }
        }
        report.reassociated = self.reassociate()?;
        if report.reassociated > 0 {
            if let Err(error) = self.write_backup() {
                log("WARN", &format!("backup: {error}"));
            }
        }
        progress(total, total);
        Ok(report)
    }

    fn flush(
        &mut self,
        batch: &mut Vec<(Found, String, meta::Summary, Option<String>)>,
    ) -> Result<usize, String> {
        if batch.is_empty() {
            return Ok(0);
        }
        let tx = self.db.transaction().map_err(db)?;
        for (found, fp, summary, fam) in batch.iter() {
            Self::put_file(&tx, found, fp, summary, fam.clone())?;
        }
        tx.commit().map_err(db)?;
        let count = batch.len();
        batch.clear();
        Ok(count)
    }

    /// Cached files that differ from a file just found in upper/lower case only are the same file
    /// on Windows, left from before the folder was renamed or chosen again; user data can then follow.
    fn drop_other_case<'a>(
        &mut self,
        found: impl Iterator<Item = &'a String>,
    ) -> Result<usize, String> {
        let mut spellings: HashMap<String, HashSet<&str>> = HashMap::new();
        for path in found {
            spellings
                .entry(path.to_lowercase())
                .or_default()
                .insert(path);
        }
        let stale: Vec<i64> = {
            let mut query = self.db.prepare("SELECT id, path FROM files").map_err(db)?;
            let rows = query
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(db)?;
            rows.filter_map(Result::ok)
                .filter(|(_, path): &(i64, String)| {
                    spellings
                        .get(&path.to_lowercase())
                        .is_some_and(|now| !now.contains(path.as_str()))
                })
                .map(|(id, _)| id)
                .collect()
        };
        let tx = self.db.transaction().map_err(db)?;
        for id in &stale {
            Self::drop_file(&tx, *id)?;
        }
        tx.commit().map_err(db)?;
        Ok(stale.len())
    }

    /// User data whose file is gone follows a cached file with the same fingerprint, when exactly
    /// one such file exists and it carries no user data of its own.
    fn reassociate(&mut self) -> Result<usize, String> {
        let orphans: Vec<(i64, String, String)> = {
            let mut query = self
                .db
                .prepare("SELECT i.id, i.path, i.fingerprint FROM items i WHERE NOT EXISTS (SELECT 1 FROM files f WHERE f.path = i.path)")
                .map_err(db)?;
            let rows = query
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(db)?;
            rows.filter_map(Result::ok).collect()
        };
        let mut moved = 0;
        for (id, path, fp) in orphans {
            // A row still in an old spelling waits for its own file; see `repair_paths`.
            let present = path == key(&path) && Path::new(&path).exists();
            if present && !cfg!(windows) {
                continue; // present, just not scanned yet
            }
            let mut candidates: Vec<String> = {
                let mut query = self
                    .db
                    .prepare_cached("SELECT f.path FROM files f WHERE f.fingerprint = ?1 AND NOT EXISTS (SELECT 1 FROM items j WHERE j.path = f.path) LIMIT ?2")
                    .map_err(db)?;
                let limit = if present { -1 } else { 2 };
                let rows = query
                    .query_map(params![fp, limit], |r| r.get(0))
                    .map_err(db)?;
                rows.filter_map(Result::ok).collect()
            };
            // A restored file goes before a copy of it elsewhere.
            let home = before_trash(&path);
            if home != path {
                let back: Option<String> = self
                    .db
                    .query_row(
                        "SELECT f.path FROM files f WHERE f.path = ?1 AND f.fingerprint = ?2 AND NOT EXISTS (SELECT 1 FROM items j WHERE j.path = f.path)",
                        [home, &fp],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(db)?;
                if let Some(back) = back {
                    candidates = vec![back];
                }
            }
            if present {
                // Windows still finds a file by its old name when only upper/lower case changed.
                let folded = path.to_lowercase();
                candidates.retain(|c| c.to_lowercase() == folded);
            }
            if let [target] = candidates.as_slice() {
                let tx = self.db.transaction().map_err(db)?;
                tx.execute(
                    "UPDATE items SET path = ?1 WHERE id = ?2",
                    params![target, id],
                )
                .map_err(db)?;
                Self::refresh_search_path(&tx, target)?;
                tx.commit().map_err(db)?;
                moved += 1;
            }
        }
        Ok(moved)
    }

    // ── query ───────────────────────────────────────────────────────────────

    fn conditions(query: &Query, skip: Option<Facet>) -> (String, Vec<Value>) {
        let (low, high) = scope_range(&key(&query.scope));
        let mut sql = vec!["f.path >= ? AND f.path < ?".to_owned()];
        let mut values = vec![Value::Text(low), Value::Text(high)];
        if let Some(fts) = fts_query(&query.text) {
            sql.push("(f.id IN (SELECT rowid FROM search WHERE search MATCH ?) OR f.name LIKE ? ESCAPE '\\')".into());
            values.push(Value::Text(fts));
            values.push(Value::Text(format!("%{}%", like(query.text.trim()))));
        }
        let mut add = |facet: Facet, value: Option<Value>, clause: &str| {
            if skip != Some(facet) {
                if let Some(value) = value {
                    sql.push(clause.to_owned());
                    values.push(value);
                }
            }
        };
        add(
            Facet::Media,
            query.media.clone().map(Value::Text),
            "f.media = ?",
        );
        add(
            Facet::Model,
            query.model.clone().map(Value::Text),
            &format!("{} = ?", effective("model", "model")),
        );
        add(
            Facet::Family,
            query.family.clone().map(Value::Text),
            &format!("coalesce({}, '') = ?", effective("family", "family")),
        );
        add(
            Facet::Rating,
            query.rating.map(|r| Value::Integer(r as i64)),
            "coalesce(i.rating, 0) = ?",
        );
        add(
            Facet::Month,
            query.month.clone().map(Value::Text),
            "strftime('%Y-%m', f.modified, 'unixepoch', 'localtime') = ?",
        );
        add(
            Facet::Lora,
            query.lora.clone().map(Value::Text),
            "EXISTS (SELECT 1 FROM file_loras l WHERE l.file = f.id AND l.lora = ?)",
        );
        add(
            Facet::Tag,
            query.tag.clone().map(Value::Text),
            "EXISTS (SELECT 1 FROM item_tags t WHERE t.item = i.id AND t.tag = ?)",
        );
        add(
            Facet::Review,
            query.review.clone().map(Value::Text),
            "coalesce(i.review, '') = ?",
        );
        match &query.posted {
            Some(p) if skip != Some(Facet::Posted) && p.is_empty() => {
                sql.push("NOT EXISTS (SELECT 1 FROM item_releases r WHERE r.item = i.id)".into());
            }
            Some(p) if skip != Some(Facet::Posted) => {
                sql.push(
                    "EXISTS (SELECT 1 FROM item_releases r WHERE r.item = i.id AND r.platform = ?)"
                        .into(),
                );
                values.push(Value::Text(p.clone()));
            }
            _ => (),
        }
        (sql.join(" AND "), values)
    }

    fn facet(&self, query: &Query, facet: Facet) -> Result<Vec<Bucket>, String> {
        let (filter, values) = Self::conditions(query, Some(facet));
        let base = "FROM files f LEFT JOIN items i ON i.path = f.path";
        let (model, family) = (effective("model", "model"), effective("family", "family"));
        let sql = match facet {
            Facet::Media => format!("SELECT f.media, count(*) {base} WHERE {filter} GROUP BY 1 ORDER BY 2 DESC, 1"),
            Facet::Model => format!("SELECT {model}, count(*) {base} WHERE {filter} AND {model} IS NOT NULL GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT {FACET_LIMIT}"),
            Facet::Family => format!("SELECT coalesce({family}, ''), count(*) {base} WHERE {filter} GROUP BY 1 ORDER BY 2 DESC, 1"),
            Facet::Rating => format!("SELECT coalesce(i.rating, 0), count(*) {base} WHERE {filter} GROUP BY 1 ORDER BY 1 DESC"),
            Facet::Month => format!("SELECT strftime('%Y-%m', f.modified, 'unixepoch', 'localtime'), count(*) {base} WHERE {filter} GROUP BY 1 ORDER BY 1 DESC LIMIT {FACET_LIMIT}"),
            Facet::Lora => format!("SELECT l.lora, count(DISTINCT f.id) {base} JOIN file_loras l ON l.file = f.id WHERE {filter} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT {FACET_LIMIT}"),
            Facet::Tag => format!("SELECT t.tag, count(DISTINCT f.id) {base} JOIN item_tags t ON t.item = i.id WHERE {filter} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT {FACET_LIMIT}"),
            Facet::Review => format!("SELECT coalesce(i.review, ''), count(*) {base} WHERE {filter} GROUP BY 1 ORDER BY 1 DESC"),
            // One bucket per platform plus `""` (posted nowhere); a file posted twice counts in both platforms.
            Facet::Posted => format!("SELECT coalesce(r.platform, ''), count(DISTINCT f.id) {base} LEFT JOIN item_releases r ON r.item = i.id WHERE {filter} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT {FACET_LIMIT}"),
        };
        let mut statement = self.db.prepare(&sql).map_err(db)?;
        let rows = statement
            .query_map(params_from_iter(values), |r| {
                let value = match r.get_ref(0)? {
                    rusqlite::types::ValueRef::Integer(n) => n.to_string(),
                    rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
                    _ => String::new(),
                };
                Ok(Bucket {
                    value,
                    count: r.get::<_, i64>(1)? as u64,
                })
            })
            .map_err(db)?;
        rows.collect::<Result<_, _>>().map_err(db)
    }

    pub(crate) fn query(&self, query: &Query) -> Result<QueryResult, String> {
        let scope = query.scope.trim();
        if !Path::new(scope).is_absolute() {
            return Err("Search scope must be an absolute folder".into());
        }
        if query.text.len() > 1024 {
            return Err("Search text is at most 1024 characters".into());
        }
        let (filter, values) = Self::conditions(query, None);
        let base = "FROM files f LEFT JOIN items i ON i.path = f.path";
        let total: i64 = self
            .db
            .query_row(
                &format!("SELECT count(*) {base} WHERE {filter}"),
                params_from_iter(values.clone()),
                |r| r.get(0),
            )
            .map_err(db)?;
        let (prefix, _) = scope_range(&key(scope));
        let mut statement = self
            .db
            .prepare(&format!("SELECT f.path, f.media, f.size, f.modified {base} WHERE {filter} ORDER BY f.modified DESC, f.path LIMIT {}", MAX_RESULTS + 1))
            .map_err(db)?;
        let rows = statement
            .query_map(params_from_iter(values), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(db)?;
        let mut entries = Vec::new();
        for row in rows {
            let (path, media, size, modified) = row.map_err(db)?;
            let media = match media.as_str() {
                "image" => "image",
                "video" => "video",
                _ => "audio",
            };
            let name = path.strip_prefix(&prefix).unwrap_or(&path).to_owned();
            entries.push(crate::media::MediaEntry {
                // Below the scope as given: the same text a folder listing returns for the file.
                path: Path::new(scope).join(&name).to_string_lossy().into_owned(),
                name,
                kind: "file",
                symlink: false,
                media: Some(media),
                size: size.max(0) as u64,
                modified: modified.max(0) as u64,
            });
        }
        let truncated = entries.len() > MAX_RESULTS;
        entries.truncate(MAX_RESULTS);
        let facets = Facets {
            media: self.facet(query, Facet::Media)?,
            model: self.facet(query, Facet::Model)?,
            lora: self.facet(query, Facet::Lora)?,
            family: self.facet(query, Facet::Family)?,
            rating: self.facet(query, Facet::Rating)?,
            month: self.facet(query, Facet::Month)?,
            tag: self.facet(query, Facet::Tag)?,
            review: self.facet(query, Facet::Review)?,
            posted: self.facet(query, Facet::Posted)?,
        };
        Ok(QueryResult {
            entries,
            total: total.max(0) as u64,
            truncated,
            facets,
        })
    }

    pub(crate) fn status(&self) -> Result<IndexStatus, String> {
        let count = |table: &str| -> Result<u64, String> {
            self.db
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                    r.get::<_, i64>(0)
                })
                .map(|n| n as u64)
                .map_err(db)
        };
        Ok(IndexStatus {
            files: count("files")?,
            items: count("items")?,
            scanning: SCANNING.load(Ordering::Relaxed),
            backups: self.backups().to_string_lossy().into_owned(),
        })
    }

    // ── backup / restore ────────────────────────────────────────────────────

    fn export(&self) -> Result<Backup, String> {
        let mut items = Vec::new();
        let mut statement = self
            .db
            .prepare(
                "SELECT id, path, fingerprint, rating, notes, updated, review FROM items ORDER BY path",
            )
            .map_err(db)?;
        let rows = statement
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .map_err(db)?;
        let mut tags = self
            .db
            .prepare("SELECT tag FROM item_tags WHERE item = ?1 ORDER BY tag")
            .map_err(db)?;
        for row in rows {
            let (id, path, fingerprint, rating, notes, updated, review) = row.map_err(db)?;
            let item_tags = tags
                .query_map([id], |r| r.get(0))
                .map_err(db)?
                .collect::<Result<_, _>>()
                .map_err(db)?;
            items.push(BackupItem {
                path,
                fingerprint,
                rating,
                tags: item_tags,
                notes,
                review,
                releases: Self::releases_of(&self.db, id)?,
                sources: Self::links(&self.db, "SELECT s.path, l.kind FROM item_sources l JOIN items s ON s.id = l.source WHERE l.item = ?1 ORDER BY s.path", id)?,
                overrides: Self::overrides_of(&self.db, id)?,
                updated,
            });
        }
        Ok(Backup {
            format: FORMAT.into(),
            version: SCHEMA,
            exported: now(),
            items,
        })
    }

    fn write_json(path: &Path, backup: &Backup) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(backup).map_err(|e| e.to_string())?;
        let partial = path.with_extension("json.partial");
        std::fs::write(&partial, text)
            .map_err(|e| format!("Cannot write the media index backup: {e}"))?;
        std::fs::rename(&partial, path).map_err(|e| {
            let _ = std::fs::remove_file(&partial);
            format!("Cannot write the media index backup: {e}")
        })
    }

    fn prune(dir: &Path, keep: usize, matches: impl Fn(&str) -> bool) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut names: Vec<String> = read
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| matches(n))
            .collect();
        names.sort();
        let excess = names.len().saturating_sub(keep);
        for name in names.into_iter().take(excess) {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }

    /// `latest.json` after every change, plus one dated copy per day (the last seven are kept).
    pub(crate) fn write_backup(&self) -> Result<PathBuf, String> {
        let dir = self.backups();
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Cannot create the media index backup folder: {e}"))?;
        let backup = self.export()?;
        let latest = dir.join(LATEST);
        Self::write_json(&latest, &backup)?;
        let day: String = self
            .db
            .query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))
            .map_err(db)?;
        let daily = dir.join(format!("{day}.json"));
        if !daily.exists() {
            Self::write_json(&daily, &backup)?;
        }
        Self::prune(&dir, KEEP_DAILY, |n| {
            n.len() == 15
                && n.ends_with(".json")
                && n[..10].bytes().all(|b| b.is_ascii_digit() || b == b'-')
        });
        Ok(latest)
    }

    /// Replaces all user data with a backup's. The current data is saved first
    /// (`before-restore-<time>.json`), so a restore can itself be undone.
    pub(crate) fn restore(&mut self, text: &str) -> Result<RestoreReport, String> {
        let backup: Backup = serde_json::from_str(crate::strip_bom(text))
            .map_err(|e| format!("Not a DEAS media index backup: {e}"))?;
        if backup.format != FORMAT || backup.version < 1 || backup.version > SCHEMA {
            return Err("Not a DEAS media index backup (or one from a newer DEAS)".into());
        }
        if backup.items.len() > MAX_BACKUP_ITEMS {
            return Err("The backup holds too many entries".into());
        }
        let mut items: HashMap<String, BackupItem> = HashMap::new();
        for mut item in backup.items {
            if !Path::new(&item.path).is_absolute()
                || item.fingerprint.len() > 128
                || item.rating.is_some_and(|r| !(1..=5).contains(&r))
                || item.notes.len() > MAX_NOTES
                || item.review.as_deref().is_some_and(|r| r != REVIEW_KEEP)
            {
                return Err(format!("Invalid backup entry for {}", item.path));
            }
            item.tags = item
                .tags
                .iter()
                .map(|t| normalize_tag(t))
                .collect::<Result<Vec<_>, _>>()?;
            item.tags.truncate(MAX_TAGS);
            item.releases = item
                .releases
                .iter()
                .map(valid_release)
                .collect::<Result<Vec<_>, _>>()?;
            item.releases.truncate(MAX_RELEASES);
            if item.sources.len() > MAX_SOURCES
                || item
                    .sources
                    .iter()
                    .any(|l| !Path::new(&l.path).is_absolute() || !valid_kind(&l.kind))
            {
                return Err(format!("Invalid backup entry for {}", item.path));
            }
            item.overrides = item
                .overrides
                .iter()
                .map(|(key, value)| {
                    valid_override(&Override {
                        key: key.clone(),
                        value: value.clone(),
                    })
                    .map(|(k, v)| (k.to_owned(), v))
                })
                .collect::<Result<_, _>>()
                .map_err(|e| format!("Invalid backup entry for {}: {e}", item.path))?;
            items.insert(item.path.clone(), item);
        }
        let current = self.export()?;
        let snapshot = if current.items.is_empty() {
            None
        } else {
            let dir = self.backups();
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("Cannot create the media index backup folder: {e}"))?;
            let path = dir.join(format!("before-restore-{}.json", now()));
            Self::write_json(&path, &current)?;
            Self::prune(&dir, KEEP_RESTORE, |n| {
                n.starts_with("before-restore-") && n.ends_with(".json")
            });
            Some(path.to_string_lossy().into_owned())
        };
        let tx = self.db.transaction().map_err(db)?;
        tx.execute_batch(
            "DELETE FROM item_overrides; DELETE FROM item_sources; DELETE FROM item_releases; DELETE FROM item_tags; DELETE FROM items;",
        )
        .map_err(db)?;
        // A file that is only some export's source carries no data of its own but must stay an item.
        let referenced: HashSet<&str> = items
            .values()
            .flat_map(|i| i.sources.iter().map(|l| l.path.as_str()))
            .collect();
        for item in items.values() {
            if item.rating.is_none()
                && item.tags.is_empty()
                && item.notes.trim().is_empty()
                && item.review.is_none()
                && item.releases.is_empty()
                && item.sources.is_empty()
                && item.overrides.is_empty()
                && !referenced.contains(item.path.as_str())
            {
                continue;
            }
            tx.execute(
                "INSERT INTO items (path, fingerprint, rating, notes, updated, review) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![item.path, item.fingerprint, item.rating, item.notes.trim(), item.updated, item.review],
            )
            .map_err(db)?;
            let id = tx.last_insert_rowid();
            let mut platforms = HashSet::new();
            for r in &item.releases {
                if platforms.insert(r.platform.to_lowercase()) {
                    tx.execute(
                        "INSERT INTO item_releases (item, platform, url, posted, note) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![id, r.platform, r.url, r.posted, r.note],
                    )
                    .map_err(db)?;
                }
            }
            for (key, value) in &item.overrides {
                tx.execute(
                    "INSERT INTO item_overrides (item, key, value) VALUES (?1, ?2, ?3)",
                    params![id, key, value],
                )
                .map_err(db)?;
            }
            let mut unique = HashSet::new();
            for tag in &item.tags {
                if unique.insert(tag.to_lowercase()) {
                    tx.execute(
                        "INSERT OR IGNORE INTO item_tags (item, tag) VALUES (?1, ?2)",
                        params![id, tag],
                    )
                    .map_err(db)?;
                }
            }
        }
        for item in items.values() {
            for link in &item.sources {
                tx.execute(
                    "INSERT OR IGNORE INTO item_sources (item, source, kind)
                     SELECT o.id, s.id, ?3 FROM items o, items s WHERE o.path = ?1 AND s.path = ?2 AND o.id <> s.id",
                    params![item.path, link.path, link.kind],
                )
                .map_err(db)?;
            }
        }
        if cfg!(windows) {
            Self::repair_paths(&tx, true)?;
        }
        let ids: Vec<i64> = {
            let mut query = tx.prepare("SELECT id FROM files").map_err(db)?;
            let rows = query.query_map([], |r| r.get(0)).map_err(db)?;
            rows.filter_map(Result::ok).collect()
        };
        for id in ids {
            Self::refresh_search(&tx, id)?;
        }
        tx.commit().map_err(db)?;
        self.reassociate()?;
        let restored: i64 = self
            .db
            .query_row("SELECT count(*) FROM items", [], |r| r.get(0))
            .map_err(db)?;
        let unmatched = {
            let mut query = self.db.prepare("SELECT path FROM items").map_err(db)?;
            let rows = query.query_map([], |r| r.get::<_, String>(0)).map_err(db)?;
            rows.filter_map(Result::ok)
                .filter(|p| !Path::new(p).exists())
                .count()
        };
        self.write_backup()?;
        Ok(RestoreReport {
            restored: restored as usize,
            unmatched,
            snapshot,
        })
    }
}

fn describe(file: &Path) -> Option<Found> {
    let meta = std::fs::symlink_metadata(file).ok()?;
    let name = file.file_name()?.to_str()?.to_owned();
    Some(Found {
        path: key(file.to_str()?),
        folder: key(file.parent()?.to_str()?),
        media: crate::media::media_kind(&name)?,
        size: meta.len(),
        modified: modified_secs(&meta),
        name,
    })
}

fn summarize(file: &Path) -> meta::Summary {
    let mut summary = crate::media_metadata::read_metadata(file)
        .map(|entries| meta::summarize(&entries))
        .unwrap_or_default();
    let (dims, duration) = meta::probe(file);
    if let Some((w, h)) = dims {
        summary.width = Some(w);
        summary.height = Some(h);
    }
    summary.duration = duration;
    summary
}

/// Media files below `root` (hidden entries and symlinks skipped, at most 16 levels); true when cut off.
fn walk(root: &Path, out: &mut Vec<Found>) -> bool {
    let mut pending = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    pending.push((path, depth + 1));
                }
            } else if kind.is_file() {
                if out.len() >= MAX_SCAN {
                    return true;
                }
                if let Some(found) = describe(&path) {
                    out.push(found);
                }
            }
        }
    }
    false
}

/// Model roots of the approved environment (primary, else `ComfyUI/models`, plus extra roots).
fn model_roots(engine: &crate::install::Engine) -> Vec<PathBuf> {
    let Some(plan) = engine.approved_plan() else {
        return vec![];
    };
    let environment = Path::new(&plan.request.storage_path);
    let Ok(folders) = crate::settings::read(environment) else {
        return vec![];
    };
    let mut roots = vec![folders
        .models
        .map(PathBuf::from)
        .unwrap_or_else(|| environment.join("ComfyUI/models"))];
    roots.extend(folders.extra_models.into_iter().map(PathBuf::from));
    roots.retain(|r| r.is_absolute());
    roots
}

/// Family of a model named in metadata, read once per name from the model file's header.
fn family_resolver(roots: Vec<PathBuf>) -> impl FnMut(&str) -> Option<String> {
    let mut known: HashMap<String, Option<String>> = HashMap::new();
    move |name: &str| {
        known
            .entry(name.to_owned())
            .or_insert_with(|| {
                let relative = Path::new(name);
                if relative.is_absolute()
                    || relative
                        .components()
                        .any(|c| !matches!(c, std::path::Component::Normal(_)))
                {
                    return None;
                }
                for root in &roots {
                    for category in ["diffusion_models", "checkpoints", "unet"] {
                        let file = root.join(category).join(relative);
                        if file.is_file() {
                            return crate::model_families::detect(category, &file, None);
                        }
                    }
                }
                None
            })
            .clone()
    }
}

// ── commands ────────────────────────────────────────────────────────────────

fn logged<T>(operation: &str, result: Result<T, String>) -> Result<T, String> {
    if let Err(error) = &result {
        log("ERROR", &format!("operation={operation} {error}"));
    }
    result
}

#[tauri::command(async)]
pub fn native_media_index_get(paths: Vec<String>) -> Result<Vec<ItemData>, String> {
    logged(
        "get",
        (|| {
            if paths.len() > MAX_PATHS {
                return Err(format!("At most {MAX_PATHS} files"));
            }
            with(|store| {
                // Reading works without it, also while a scan holds the database.
                if let Err(error) = store.reclaim(&paths) {
                    log("WARN", &error);
                }
                store.get(&paths)
            })
        })(),
    )
}

#[tauri::command(async)]
pub fn native_media_index_set(
    change: Change,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<Vec<ItemData>, String> {
    let mut family = family_resolver(model_roots(&engine));
    logged("set", with(|store| store.set(&change, &mut family)))
}

#[tauri::command(async)]
pub fn native_media_index_query(query: Query) -> Result<QueryResult, String> {
    logged("query", with(|store| store.query(&query)))
}

#[tauri::command(async)]
pub fn native_media_index_status() -> Result<IndexStatus, String> {
    logged("status", with(|store| store.status()))
}

#[derive(Clone, Serialize)]
struct Progress {
    done: usize,
    total: usize,
}

/// Scans up to four folder trees on its own connection; one scan at a time. Progress arrives as
/// `deas-media-index-progress` events.
#[tauri::command]
pub async fn native_media_index_scan(
    app: tauri::AppHandle,
    paths: Vec<String>,
    rebuild: bool,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<ScanReport, String> {
    use tauri::Emitter;
    let roots: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    if roots.is_empty()
        || roots.len() > MAX_ROOTS
        || roots
            .iter()
            .any(|r| !r.is_absolute() || !r.is_dir() || r.to_str().is_none())
    {
        return logged(
            "scan",
            Err(format!("Scan 1 to {MAX_ROOTS} existing folders")),
        );
    }
    let dir = DATA
        .get()
        .cloned()
        .ok_or("The media index is unavailable (no app data folder)")?;
    if SCANNING.swap(true, Ordering::SeqCst) {
        return Err("The media index is already scanning".into());
    }
    CANCEL.store(false, Ordering::SeqCst);
    let models = model_roots(&engine);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut store = Store::open(&dir)?;
        let mut family = family_resolver(models);
        let mut progress = |done: usize, total: usize| {
            let _ = app.emit("deas-media-index-progress", Progress { done, total });
        };
        store.scan(&roots, rebuild, &mut family, &mut progress, &CANCEL)
    })
    .await
    .map_err(|_| "The media index scan stopped unexpectedly".to_string())
    .and_then(|r| r);
    SCANNING.store(false, Ordering::SeqCst);
    if let Ok(report) = &result {
        log(
            "INFO",
            &format!(
                "operation=scan rebuild={rebuild} scanned={} indexed={} removed={} reassociated={} failed={} cancelled={}",
                report.scanned, report.indexed, report.removed, report.reassociated, report.failed, report.cancelled
            ),
        );
    }
    logged("scan", result)
}

#[tauri::command]
pub fn native_media_index_cancel() {
    CANCEL.store(true, Ordering::SeqCst);
}

/// Native open dialog in the backup folder; `None` when cancelled.
#[tauri::command]
pub async fn native_media_index_restore(title: String) -> Result<Option<RestoreReport>, String> {
    if title.is_empty() || title.len() > 200 || title.chars().any(char::is_control) {
        return Err("Invalid dialog title".into());
    }
    let dir = DATA
        .get()
        .ok_or("The media index is unavailable (no app data folder)")?
        .join(BACKUPS);
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("JSON", &["json"]);
    if dir.is_dir() {
        dialog = dialog.set_directory(&dir);
    }
    let Some(file) = dialog.pick_file().await else {
        return Ok(None);
    };
    let path = file.path().to_path_buf();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let size = std::fs::metadata(&path)
            .map_err(|e| format!("Cannot read the backup: {e}"))?
            .len();
        if size > MAX_BACKUP {
            return Err("The backup is larger than 64 MiB".into());
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("Cannot read the backup: {e}"))?;
        with(|store| store.restore(&text))
    })
    .await
    .map_err(|_| "The media index restore stopped unexpectedly".to_string())
    .and_then(|r| r);
    if let Ok(report) = &result {
        log(
            "INFO",
            &format!(
                "operation=restore restored={} unmatched={}",
                report.restored, report.unmatched
            ),
        );
    }
    logged("restore", result).map(Some)
}

#[cfg(test)]
#[path = "media_index_tests.rs"]
mod tests;
