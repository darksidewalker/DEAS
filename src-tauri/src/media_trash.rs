//! Delete to the operating-system trash (PLAN L-06 M4), with the same admission and capture
//! guards as permanent deletion. Linux follows the freedesktop.org Trash specification (home
//! trash on the same device, else `$topdir/.Trash/$uid` or `$topdir/.Trash-$uid`); Windows uses
//! the Recycle Bin. A file whose drive has no usable trash is reported as `unavailable` and is
//! never deleted silently: the caller may offer permanent deletion behind its own confirmation.
//! DEAS never empties the trash. Recently deleted Input/Output files can be listed and restored
//! on Linux; on Windows the Recycle Bin itself restores.
use super::{prepare, revalidate, Candidate};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Marks a per-file result where no trash exists for that drive (not a deletion failure).
const UNAVAILABLE: &str = "TRASH_UNAVAILABLE";
const MAX_LISTED: usize = 500;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const MAX_SCANNED: usize = 5000;

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashReport {
    trashed: Vec<String>,
    failed: Vec<String>,
    /// No usable trash on that drive; the files are untouched.
    unavailable: Vec<String>,
    // Returned over IPC, never logged: paths can contain private filenames.
    errors: Vec<String>,
    deleted_video_source_ids: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntry {
    /// The `.trashinfo` file; restore accepts only ids from the scanned trash folders.
    id: String,
    original: String,
    deleted: String,
    size: u64,
    media: &'static str,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrashListing {
    /// Restore from DEAS is supported (Linux); elsewhere use the OS trash window.
    supported: bool,
    entries: Vec<TrashEntry>,
}

#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    restored: Vec<String>,
    failed: Vec<String>,
    errors: Vec<String>,
}

/// Where the trash may live: the per-user home trash and whether shared drive tops may be used.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct Places {
    home: Option<PathBuf>,
    top_dirs: bool,
}
impl Places {
    fn system() -> Self {
        #[cfg(target_os = "linux")]
        let home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|data| data.join("Trash"));
        #[cfg(not(target_os = "linux"))]
        let home = None;
        Self {
            home,
            top_dirs: true,
        }
    }
}

fn trash(roots: &[PathBuf], paths: &[String], places: &Places) -> Result<TrashReport, String> {
    // Validate the whole batch first, exactly like permanent deletion.
    let candidates = prepare(roots, paths)?;
    let mut report = TrashReport::default();
    for mut candidate in candidates {
        let path = candidate.path.to_string_lossy().into_owned();
        let result = (|| {
            let file = candidate
                .file
                .as_ref()
                .ok_or("Missing media inspection handle")?
                .try_clone()
                .map_err(|_| "Cannot retain media identity for deletion")?;
            crate::video_post_source::with_deleted_source(file, || {
                into_trash(&mut candidate, places)
            })
        })();
        match result {
            Ok(source_id) => {
                report.trashed.push(path);
                report.deleted_video_source_ids.extend(source_id);
            }
            Err(error) if error.starts_with(UNAVAILABLE) => report.unavailable.push(path),
            Err(error) => {
                report.errors.push(format!("{path}: {error}"));
                report.failed.push(path);
            }
        }
    }
    Ok(report)
}

#[cfg(target_os = "linux")]
use linux::{into_trash, list, restore};

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::downloads::fs::Anchor;
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

    pub(super) struct TrashDir {
        files: PathBuf,
        info: PathBuf,
        /// Shared drive trash: `Path=` is relative to this top directory.
        top: Option<PathBuf>,
    }

    fn uid() -> u32 {
        unsafe { libc::getuid() }
    }

    /// An existing private directory of this user, or a newly created one (0700). Never a link.
    fn private_dir(path: &Path, create: bool) -> Result<(), String> {
        match std::fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && create => {
                std::fs::DirBuilder::new()
                    .mode(0o700)
                    .create(path)
                    .map_err(|_| "Cannot create the trash folder")?;
                private_dir(path, false)
            }
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() && m.uid() == uid() => Ok(()),
            _ => Err("The trash folder is unusable".into()),
        }
    }

    fn open(base: PathBuf, top: Option<PathBuf>, create: bool) -> Result<TrashDir, String> {
        private_dir(&base, create)?;
        let (files, info) = (base.join("files"), base.join("info"));
        private_dir(&files, create)?;
        private_dir(&info, create)?;
        Ok(TrashDir { files, info, top })
    }

    fn device(path: &Path) -> Option<u64> {
        std::fs::metadata(path).ok().map(|m| m.dev())
    }

    /// The highest ancestor on the same device: the mount point.
    fn mount_top(start: &Path) -> Option<PathBuf> {
        let dev = device(start)?;
        let mut top = start.to_path_buf();
        while let Some(parent) = top.parent() {
            if device(parent) != Some(dev) {
                break;
            }
            top = parent.to_path_buf();
        }
        Some(top)
    }

    fn shared(top: &Path, create: bool) -> Option<TrashDir> {
        // `$topdir/.Trash` must be a real sticky directory to be trusted.
        let admin = top.join(".Trash");
        if std::fs::symlink_metadata(&admin)
            .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink() && m.mode() & 0o1000 != 0)
        {
            if let Ok(dir) = open(admin.join(uid().to_string()), Some(top.into()), create) {
                return Some(dir);
            }
        }
        open(
            top.join(format!(".Trash-{}", uid())),
            Some(top.into()),
            create,
        )
        .ok()
    }

    /// The trash for a file on device `dev`; `None` when no trash may be used on that drive.
    fn trash_for(parent: &Path, dev: u64, places: &Places) -> Option<TrashDir> {
        if let Some(home) = &places.home {
            let probe = home.ancestors().find(|p| p.exists())?;
            if device(probe) == Some(dev) {
                if let Some(data) = home.parent() {
                    let _ = std::fs::create_dir_all(data);
                }
                return open(home.clone(), None, true).ok();
            }
        }
        if !places.top_dirs {
            return None;
        }
        shared(&mount_top(parent)?, true)
    }

    /// Every trash folder that may hold files from these roots (existing ones only).
    fn known(roots: &[PathBuf], places: &Places) -> Vec<TrashDir> {
        let mut dirs: Vec<TrashDir> = Vec::new();
        if let Some(home) = &places.home {
            dirs.extend(open(home.clone(), None, false));
        }
        if places.top_dirs {
            for root in roots {
                if let Some(dir) = mount_top(root).and_then(|top| shared(&top, false)) {
                    if !dirs.iter().any(|d| d.info == dir.info) {
                        dirs.push(dir);
                    }
                }
            }
        }
        dirs
    }

    fn encode(path: &Path) -> String {
        path.as_os_str()
            .as_bytes()
            .iter()
            .map(|&b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect()
    }

    fn decode(text: &str) -> Option<PathBuf> {
        let (bytes, mut out, mut i) = (text.as_bytes(), Vec::new(), 0);
        while i < bytes.len() {
            if bytes[i] == b'%' {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        Some(PathBuf::from(std::ffi::OsStr::from_bytes(&out)))
    }

    fn now() -> String {
        let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
        let t = unsafe { libc::time(std::ptr::null_mut()) };
        unsafe { libc::localtime_r(&t, &mut tm) };
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }

    fn numbered(name: &str, n: usize) -> String {
        if n == 0 {
            return name.to_owned();
        }
        let path = Path::new(name);
        match (path.file_stem(), path.extension()) {
            (Some(stem), Some(ext)) => {
                format!("{} ({n}).{}", stem.to_string_lossy(), ext.to_string_lossy())
            }
            _ => format!("{name} ({n})"),
        }
    }

    pub(super) fn into_trash(c: &mut Candidate, places: &Places) -> Result<(), String> {
        revalidate(c)?;
        let admitted = c.file.as_ref().ok_or("Missing media inspection handle")?;
        let name = c
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("Invalid media filename")?;
        let parent = c.path.parent().ok_or("Missing media parent")?;
        let Some(dir) = trash_for(parent, c.metadata.dev(), places) else {
            return Err(format!("{UNAVAILABLE}: no trash on this drive"));
        };
        let original = match &dir.top {
            Some(top) => c
                .path
                .strip_prefix(top)
                .map_err(|_| "Media is outside its drive trash")?
                .to_path_buf(),
            None => c.path.clone(),
        };
        let record = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            encode(&original),
            now()
        );
        let files = Anchor::open(&dir.files)?;
        for n in 0..1000 {
            let target = numbered(name, n);
            if files.absent(&target).is_err() {
                continue;
            }
            // The .trashinfo reserves the name atomically (spec), then the file follows it.
            let info = dir.info.join(format!("{target}.trashinfo"));
            let mut handle = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&info)
            {
                Ok(handle) => handle,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err("Cannot write the trash record; nothing was deleted".into()),
            };
            if handle
                .write_all(record.as_bytes())
                .and_then(|_| handle.sync_all())
                .is_err()
            {
                let _ = std::fs::remove_file(&info);
                return Err("Cannot write the trash record; nothing was deleted".into());
            }
            revalidate(c)?;
            let moved = dir.files.join(&target);
            if crate::media::star::rename_no_replace(
                &c.parent, name, &files, &target, &c.path, &moved,
            )
            .is_err()
            {
                let _ = std::fs::remove_file(&info);
                if files.absent(&target).is_err() {
                    continue;
                }
                return Err("Cannot move media to the trash; nothing was deleted".into());
            }
            if !files.owns_partial(&target, admitted) {
                // Something else arrived under that name: put it back, never leave a stray record.
                let back = crate::media::star::rename_no_replace(
                    &files, &target, &c.parent, name, &moved, &c.path,
                );
                let _ = std::fs::remove_file(&info);
                return Err(match back {
                    Ok(()) => "Media changed while moving to the trash; nothing was deleted".into(),
                    Err(_) => format!(
                        "Media changed while moving to the trash; inspect {}",
                        moved.display()
                    ),
                });
            }
            return Ok(());
        }
        Err("Cannot find a free name in the trash".into())
    }

    fn read_info(path: &Path, dir: &TrashDir) -> Option<(PathBuf, String)> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
            .ok()?;
        let mut text = String::new();
        use std::io::Read;
        file.take(16 * 1024).read_to_string(&mut text).ok()?;
        let mut lines = text.lines();
        if lines.next()?.trim() != "[Trash Info]" {
            return None;
        }
        let (mut original, mut deleted) = (None, String::new());
        for line in lines {
            if let Some(value) = line.strip_prefix("Path=") {
                original = decode(value.trim());
            } else if let Some(value) = line.strip_prefix("DeletionDate=") {
                deleted = value.trim().to_owned();
            }
        }
        let original = original?;
        let original = match &dir.top {
            Some(top) if original.is_relative() => top.join(original),
            _ if original.is_absolute() => original,
            _ => return None,
        };
        if original
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return None;
        }
        Some((original, deleted))
    }

    pub(super) fn list(roots: &[PathBuf], places: &Places) -> Vec<TrashEntry> {
        let mut entries = Vec::new();
        for dir in known(roots, places) {
            let Ok(read) = std::fs::read_dir(&dir.info) else {
                continue;
            };
            for entry in read.flatten().take(MAX_SCANNED) {
                let info = entry.path();
                let Some(stored) = info
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".trashinfo"))
                else {
                    continue;
                };
                let Some((original, deleted)) = read_info(&info, &dir) else {
                    continue;
                };
                let name = original.file_name().and_then(|n| n.to_str()).unwrap_or("");
                let (Some(media), true) = (
                    crate::media::media_kind(name),
                    roots.iter().any(|r| original.starts_with(r)),
                ) else {
                    continue;
                };
                let Ok(meta) = std::fs::symlink_metadata(dir.files.join(stored)) else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                entries.push(TrashEntry {
                    id: info.to_string_lossy().into_owned(),
                    original: original.to_string_lossy().into_owned(),
                    deleted,
                    size: meta.len(),
                    media,
                });
            }
        }
        entries.sort_by(|a, b| b.deleted.cmp(&a.deleted).then(a.original.cmp(&b.original)));
        entries.truncate(MAX_LISTED);
        entries
    }

    /// Folders inside the root are recreated as needed; nothing outside it is touched.
    fn parent_anchor(root: &Path, parent: &Path) -> Result<Anchor, String> {
        let relative = parent
            .strip_prefix(root)
            .map_err(|_| "The original folder is outside the DEAS folders")?;
        let mut anchor = Anchor::open(root)?;
        let mut path = root.to_path_buf();
        for part in relative.components() {
            let std::path::Component::Normal(part) = part else {
                return Err("Unsafe original folder".into());
            };
            let part = part.to_str().ok_or("Invalid original folder")?;
            path.push(part);
            anchor = match Anchor::open(&path) {
                Ok(existing) => existing,
                Err(_) => anchor.create(part)?,
            };
        }
        anchor.writable()?;
        Ok(anchor)
    }

    pub(super) fn restore(roots: &[PathBuf], id: &str, places: &Places) -> Result<String, String> {
        let info = Path::new(id);
        let dirs = known(roots, places);
        let dir = dirs
            .iter()
            .find(|d| info.parent() == Some(d.info.as_path()))
            .ok_or("Not an entry of a known trash folder")?;
        let stored = info
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".trashinfo"))
            .filter(|n| !n.is_empty() && !n.contains('/'))
            .ok_or("Not a trash entry")?;
        let (original, _) = read_info(info, dir).ok_or("Unreadable trash entry")?;
        let root = roots
            .iter()
            .find(|r| original.starts_with(r))
            .ok_or("Only files from the DEAS Input/Output folders can be restored here")?;
        let name = original
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| crate::media::media_kind(n).is_some())
            .ok_or("Only media files can be restored here")?;
        let from = dir.files.join(stored);
        let meta = std::fs::symlink_metadata(&from).map_err(|_| "The trashed file is gone")?;
        if !meta.is_file() {
            return Err("The trashed entry is not a regular file".into());
        }
        let files = Anchor::open(&dir.files)?;
        let target = parent_anchor(root, original.parent().ok_or("Missing original folder")?)?;
        crate::media::star::rename_no_replace(&files, stored, &target, name, &from, &original)
            .map_err(|_| "A file with that name exists again; move or rename it, then restore")?;
        let _ = std::fs::remove_file(info);
        Ok(original.to_string_lossy().into_owned())
    }

    #[cfg(test)]
    pub(super) fn test_encode(path: &Path) -> String {
        encode(path)
    }
    #[cfg(test)]
    pub(super) fn test_decode(text: &str) -> Option<PathBuf> {
        decode(text)
    }
}

#[cfg(windows)]
fn into_trash(c: &mut Candidate, _places: &Places) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHFileOperationW, SHQueryRecycleBinW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI,
        FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW, SHQUERYRBINFO,
    };
    let current = revalidate(c)?;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let drive = c
        .path
        .ancestors()
        .last()
        .ok_or("Missing drive")?
        .to_path_buf();
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    if unsafe { SHQueryRecycleBinW(PCWSTR(wide(&drive).as_ptr()), &mut info) }.is_err() {
        return Err(format!("{UNAVAILABLE}: no Recycle Bin on this drive"));
    }
    // The shell takes a path: release our readers so the move is not blocked by our own handles.
    drop(current);
    drop(c.file.take());
    let mut from = wide(&c.path);
    from.push(0); // pFrom is a double-NUL-terminated list
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        // WANTNUKEWARNING: if the bin refuses this file, Windows asks instead of deleting silently.
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOERRORUI
            | FOF_SILENT
            | FOF_WANTNUKEWARNING)
            .0 as u16,
        ..Default::default()
    };
    let result = unsafe { SHFileOperationW(&mut op) };
    if result != 0 || op.fAnyOperationsAborted.as_bool() {
        return Err("Windows did not move the file to the Recycle Bin; it may be in use".into());
    }
    match c.path.try_exists() {
        Ok(false) => Ok(()),
        _ => Err("The file is still present after moving it to the Recycle Bin".into()),
    }
}
#[cfg(windows)]
fn list(_: &[PathBuf], _: &Places) -> Vec<TrashEntry> {
    Vec::new()
}
#[cfg(windows)]
fn restore(_: &[PathBuf], _: &str, _: &Places) -> Result<String, String> {
    Err("Restore from the Windows Recycle Bin".into())
}
#[cfg(not(any(target_os = "linux", windows)))]
fn into_trash(_: &mut Candidate, _: &Places) -> Result<(), String> {
    Err(format!("{UNAVAILABLE}: unsupported platform"))
}
#[cfg(not(any(target_os = "linux", windows)))]
fn list(_: &[PathBuf], _: &Places) -> Vec<TrashEntry> {
    Vec::new()
}
#[cfg(not(any(target_os = "linux", windows)))]
fn restore(_: &[PathBuf], _: &str, _: &Places) -> Result<String, String> {
    Err("Unsupported platform".into())
}

fn roots(engine: &crate::install::Engine) -> Result<[PathBuf; 2], String> {
    Ok([
        crate::media::star::output_root(engine)?,
        crate::media::intake::input_root(engine)?,
    ])
}

fn log(operation: &str, problems: usize, ok: bool) {
    crate::logs::push(
        crate::logs::Source::Deas,
        &match (ok, problems) {
            (true, 0) => format!("INFO: Media operation={operation} completed"),
            (true, n) => format!("WARN: Media operation={operation} completed problems={n}"),
            (false, _) => format!("ERROR: Media operation={operation} failed"),
        },
    );
}

/// Move confirmed owned Input/Output files to the OS trash; `unavailable` files are untouched.
#[tauri::command]
pub fn native_media_trash(
    paths: Vec<String>,
    engine: tauri::State<'_, crate::install::Engine>,
    jobs: tauri::State<'_, crate::jobs::Jobs>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<TrashReport, String> {
    let result = (|| {
        let _guard = operations.enter()?;
        let roots = roots(&engine)?;
        crate::jobs::with_idle_media_edit(|| {
            jobs.with_idle_media_edit(|| {
                crate::media_index::before_trashing(&paths);
                trash(&roots, &paths, &Places::system())
            })
        })
    })();
    if let Ok(report) = &result {
        // Trashed files keep their rating/tags/notes: a restore finds them again by path.
        for path in &report.trashed {
            crate::media_index::removed(path, true);
        }
    }
    log(
        "trash",
        result
            .as_ref()
            .map_or(0, |r| r.failed.len() + r.unavailable.len()),
        result.is_ok(),
    );
    result
}

#[tauri::command(async)]
pub fn native_media_trash_list(
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<TrashListing, String> {
    let roots = roots(&engine)?;
    Ok(TrashListing {
        supported: cfg!(target_os = "linux"),
        entries: list(&roots, &Places::system()),
    })
}

#[tauri::command]
pub fn native_media_trash_restore(
    ids: Vec<String>,
    engine: tauri::State<'_, crate::install::Engine>,
    jobs: tauri::State<'_, crate::jobs::Jobs>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<RestoreReport, String> {
    let result = (|| {
        if ids.is_empty() || ids.len() > MAX_LISTED {
            return Err(format!("Select 1 to {MAX_LISTED} entries to restore"));
        }
        let _guard = operations.enter()?;
        let roots = roots(&engine)?;
        jobs.with_idle_media_edit(|| {
            let mut report = RestoreReport::default();
            for id in &ids {
                match restore(&roots, id, &Places::system()) {
                    Ok(path) => report.restored.push(path),
                    Err(error) => {
                        report.errors.push(error);
                        report.failed.push(id.clone());
                    }
                }
            }
            Ok(report)
        })
    })();
    log(
        "trash-restore",
        result.as_ref().map_or(0, |r| r.failed.len()),
        result.is_ok(),
    );
    result
}

/// Open the OS trash window (Linux file manager `trash:///`, Windows Recycle Bin).
#[tauri::command]
pub fn native_media_trash_open() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let spawned = std::process::Command::new("xdg-open")
        .arg("trash:///")
        .spawn();
    #[cfg(windows)]
    let spawned = std::process::Command::new("explorer.exe")
        .arg("shell:RecycleBinFolder")
        .spawn();
    #[cfg(not(any(target_os = "linux", windows)))]
    let spawned: std::io::Result<std::process::Child> =
        Err(std::io::Error::other("unsupported platform"));
    spawned
        .map(|_| ())
        .map_err(|_| "Cannot open the trash in the file manager".into())
}

#[cfg(test)]
#[path = "media_trash_tests.rs"]
mod tests;
