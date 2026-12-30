//! Copy/verify/commit/cleanup relocation. Guards protect against other users, not
//! concurrent hostile processes running as this user. Caller must exclude app writers.
//! The algorithm is shared; `platform` supplies identity, link and permission checks.
use super::{Folders, FILE};
use platform::{
    chosen, comparable, create_dir, create_file, identity, identity_at, open, regular, safe_dir,
    save as store, stamp, stamp_at, volume, Identity, Stamp,
};
use serde::Serialize;
use std::{
    fs::{self, File, Metadata},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveReport {
    pub folders: Folders,
    pub moved_files: usize,
    pub warnings: Vec<String>,
}

pub fn validate(folders: &Folders) -> Result<(), String> {
    normalized(folders.clone()).map(|_| ())
}

fn normalized(mut folders: Folders) -> Result<Folders, String> {
    for path in [&mut folders.models, &mut folders.input, &mut folders.output]
        .into_iter()
        .flatten()
    {
        *path = chosen(Path::new(path))?
            .to_str()
            .ok_or("Folder path must be UTF-8")?
            .to_owned();
    }
    // Extra model roots are canonicalised and validated like the primary ones; the mover
    // never touches their contents.
    for path in &mut folders.extra_models {
        *path = chosen(Path::new(path))?
            .to_str()
            .ok_or("Folder path must be UTF-8")?
            .to_owned();
    }
    Ok(folders)
}

pub(super) fn save(root: &Path, folders: Folders) -> Result<Folders, String> {
    store(root, folders)
}

pub fn move_folders(root: &Path, folders: Folders) -> Result<MoveReport, String> {
    relocate(root, super::validate_split(folders)?, |_| Ok(()))
}

fn error(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}
fn metadata(path: &Path) -> Result<Option<Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(error(path, e)),
    }
}
fn default_path(root: &Path, category: &str) -> Result<PathBuf, String> {
    let path = root.join("ComfyUI").join(category);
    for p in [root.join("ComfyUI"), path.clone()] {
        if metadata(&p)?.is_some() {
            safe_dir(&p, true)?;
        }
    }
    Ok(path)
}
fn equal(a: &Path, b: &Path) -> Result<(), String> {
    let mut a = open(a)?;
    let mut b = open(b)?;
    let mut x = [0u8; 65536];
    let mut y = [0u8; 65536];
    loop {
        let n = a.read(&mut x).map_err(|e| e.to_string())?;
        b.read_exact(&mut y[..n]).map_err(|e| e.to_string())?;
        if x[..n] != y[..n] {
            return Err("Copied bytes differ".into());
        }
        if n == 0 {
            if b.read(&mut y[..1]).map_err(|e| e.to_string())? != 0 {
                return Err("Copied size differs".into());
            }
            return Ok(());
        }
    }
}
struct Entry {
    source: PathBuf,
    target: PathBuf,
    size: u64,
    original: Stamp,
}
fn scan(
    source: &Path,
    target: &Path,
    entries: &mut Vec<Entry>,
    dirs: &mut Vec<PathBuf>,
) -> Result<(), String> {
    safe_dir(source, true)?;
    match metadata(target)? {
        Some(_) => safe_dir(target, true)?,
        None => dirs.push(target.to_owned()),
    }
    for child in fs::read_dir(source).map_err(|e| error(source, e))? {
        let child = child.map_err(|e| e.to_string())?;
        let src = child.path();
        let dst = target.join(child.file_name());
        let m = fs::symlink_metadata(&src).map_err(|e| error(&src, e))?;
        if m.is_dir() {
            scan(&src, &dst, entries, dirs)?;
        } else {
            regular(&src, &m)?;
            if metadata(&dst)?.is_some() {
                return Err(error(&dst, "destination conflict (never overwritten)"));
            }
            entries.push(Entry {
                target: dst,
                size: m.len(),
                original: stamp_at(&src)?,
                source: src,
            });
        }
    }
    Ok(())
}
fn inspect_tree(path: &Path) -> Result<(), String> {
    safe_dir(path, true)?;
    for child in fs::read_dir(path).map_err(|e| error(path, e))? {
        let p = child.map_err(|e| e.to_string())?.path();
        let m = fs::symlink_metadata(&p).map_err(|e| error(&p, e))?;
        if m.is_dir() {
            inspect_tree(&p)?;
        } else {
            regular(&p, &m)?;
        }
    }
    Ok(())
}
fn ensure_dir(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), String> {
    if metadata(path)?.is_some() {
        return safe_dir(path, true);
    }
    ensure_dir(path.parent().ok_or("Missing parent")?, created)?;
    create_dir(path).map_err(|e| error(path, e))?;
    created.push(path.to_owned());
    Ok(())
}
/// Files are copied before the originals go, also on one drive, so every drive needs their full size.
fn enough_space(entries: &[Entry]) -> Result<(), String> {
    let mut drives: Vec<(u64, PathBuf, u64)> = Vec::new();
    for entry in entries {
        let Some(folder) = entry.target.ancestors().find(|p| p.is_dir()) else {
            continue;
        };
        let volume = volume(folder)?;
        match drives.iter_mut().find(|(known, ..)| *known == volume) {
            Some((.., size)) => *size += entry.size,
            None => drives.push((volume, folder.to_owned(), entry.size)),
        }
    }
    for (_, folder, size) in drives {
        if let Some(free) = crate::monitoring::free_bytes(&folder).filter(|free| *free < size) {
            let gigabytes = crate::install::gigabytes;
            return Err(format!(
                "Not enough free space on the drive of {}: the files need {} and {} are free. Nothing was moved",
                folder.display(),
                gigabytes(size),
                gigabytes(free)
            ));
        }
    }
    Ok(())
}
fn relocate(
    root: &Path,
    folders: Folders,
    mut hook: impl FnMut(&str) -> Result<(), String>,
) -> Result<MoveReport, String> {
    let root = chosen(root)?;
    let folders = normalized(folders)?;
    let old = normalized(super::read(&root)?)?;
    let mut pairs = Vec::new();
    for (category, before, after) in [
        ("models", old.models, &folders.models),
        ("input", old.input, &folders.input),
        ("output", old.output, &folders.output),
    ] {
        let src = match before {
            Some(p) => PathBuf::from(p),
            None => default_path(&root, category)?,
        };
        let dst = match after {
            Some(p) => PathBuf::from(p),
            None => default_path(&root, category)?,
        };
        pairs.push((src, dst));
    }
    for (i, (a, b)) in pairs.iter().enumerate() {
        for (j, (c, d)) in pairs.iter().enumerate() {
            for x in [a, b] {
                for y in [c, d] {
                    let (x, y) = (comparable(x), comparable(y));
                    if (i != j || x != y) && (x.starts_with(&y) || y.starts_with(&x)) {
                        return Err(
                            "Folder paths overlap or are nested (including across categories)"
                                .into(),
                        );
                    }
                }
            }
        }
    }
    let mut entries = Vec::new();
    let mut dirs = Vec::new();
    for (src, dst) in &pairs {
        if src == dst {
            continue;
        }
        if metadata(dst)?.is_some() {
            inspect_tree(dst)?;
        }
        if metadata(src)?.is_some() {
            scan(src, dst, &mut entries, &mut dirs)?;
        }
    }
    enough_space(&entries)?;
    // All trees/conflicts have been inspected before the first write.
    let mut created_dirs = Vec::new();
    let mut copied: Vec<(PathBuf, Identity)> = Vec::new();
    let result = (|| {
        for dir in &dirs {
            ensure_dir(dir, &mut created_dirs)?;
        }
        for entry in &entries {
            let mut src = open(&entry.source)?;
            if stamp(&src)? != entry.original {
                return Err(error(&entry.source, "source changed"));
            }
            let mut dst = create_file(&entry.target).map_err(|e| error(&entry.target, e))?;
            copied.push((entry.target.clone(), identity(&dst)?));
            std::io::copy(&mut src, &mut dst).map_err(|e| error(&entry.target, e))?;
            dst.sync_all().map_err(|e| e.to_string())?;
            hook("copied")?;
            equal(&entry.source, &entry.target)?;
            if stamp(&src)? != entry.original {
                return Err(error(&entry.source, "source changed during copy"));
            }
        }
        hook("save")?;
        save(&root, folders.clone())
    })();
    let folders = match result {
        Ok(f) => f,
        Err(mut e) => {
            for (p, made) in copied.iter().rev() {
                match metadata(p) {
                    Ok(Some(_)) if identity_at(p).as_ref() == Ok(made) => {
                        if let Err(err) = fs::remove_file(p) {
                            e.push_str(&format!(
                                "; copied destination leftover {}: {err}",
                                p.display()
                            ));
                        }
                    }
                    Ok(None) => (),
                    _ => e.push_str(&format!("; destination leftover/replaced: {}", p.display())),
                }
            }
            for p in created_dirs.iter().rev() {
                if let Err(err) = fs::remove_dir(p) {
                    e.push_str(&format!(
                        "; destination directory leftover {}: {err}",
                        p.display()
                    ));
                }
            }
            return Err(e);
        }
    };
    let mut warnings = Vec::new();
    if let Err(e) = hook("cleanup") {
        warnings.push(e);
    }
    let mut moved_files = 0;
    for entry in &entries {
        let unchanged = (|| {
            metadata(&entry.source)?.ok_or("Source disappeared")?;
            if stamp_at(&entry.source)? != entry.original {
                return Err("Source changed; original retained".into());
            }
            equal(&entry.source, &entry.target)?;
            metadata(&entry.source)?.ok_or("Source disappeared")?;
            if stamp_at(&entry.source)? != entry.original {
                return Err("Source changed during cleanup verification; original retained".into());
            }
            fs::remove_file(&entry.source).map_err(|e| e.to_string())
        })();
        match unchanged {
            Ok(()) => moved_files += 1,
            Err(e) => warnings.push(error(&entry.source, e)),
        }
    }
    // Keep source directories: removing them could remove newly-created empty user folders.
    Ok(MoveReport {
        folders,
        moved_files,
        warnings,
    })
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::{
        fs::OpenOptions,
        io::Write,
        os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    };

    pub(super) fn safe_dir(path: &Path, owned: bool) -> Result<(), String> {
        let m = fs::symlink_metadata(path).map_err(|e| error(path, e))?;
        let uid = unsafe { libc::geteuid() };
        if !m.is_dir() || m.mode() & 0o022 != 0 || (m.uid() != uid && (owned || m.uid() != 0)) {
            return Err(error(
                path,
                "requires a safe owned directory without group/world write",
            ));
        }
        Ok(())
    }
    // Root-owned read-only ancestors are trusted; shared writable ancestors are not.
    fn safe_path(path: &Path) -> Result<(), String> {
        if !path.is_absolute() {
            return Err("Folder must be absolute".into());
        }
        for p in path.ancestors() {
            safe_dir(p, p == path)?;
        }
        Ok(())
    }
    pub(super) fn chosen(path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute() {
            return Err("Folder must be absolute".into());
        }
        let real = dunce::canonicalize(path).map_err(|e| error(path, e))?;
        safe_path(&real)?;
        Ok(real)
    }
    pub(super) fn regular(path: &Path, m: &Metadata) -> Result<(), String> {
        if !m.is_file() || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o022 != 0 {
            return Err(error(
                path,
                "requires an owned regular file without group/world write",
            ));
        }
        Ok(())
    }
    pub(super) fn open(path: &Path) -> Result<File, String> {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|e| error(path, e))
    }
    pub(super) type Identity = (u64, u64);
    /// Identity, size and both change times.
    pub(super) type Stamp = (u64, u64, u64, i64, i64, i64, i64);
    fn stamp_of(m: &Metadata) -> Stamp {
        (
            m.dev(),
            m.ino(),
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    }
    pub(super) fn stamp(file: &File) -> Result<Stamp, String> {
        file.metadata()
            .map(|m| stamp_of(&m))
            .map_err(|e| e.to_string())
    }
    pub(super) fn stamp_at(path: &Path) -> Result<Stamp, String> {
        fs::symlink_metadata(path)
            .map(|m| stamp_of(&m))
            .map_err(|e| error(path, e))
    }
    pub(super) fn identity(file: &File) -> Result<Identity, String> {
        stamp(file).map(|s| (s.0, s.1))
    }
    pub(super) fn identity_at(path: &Path) -> Result<Identity, String> {
        stamp_at(path).map(|s| (s.0, s.1))
    }
    pub(super) fn volume(path: &Path) -> Result<u64, String> {
        stamp_at(path).map(|s| s.0)
    }
    pub(super) fn comparable(path: &Path) -> PathBuf {
        path.to_owned()
    }
    pub(super) fn create_dir(path: &Path) -> std::io::Result<()> {
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    pub(super) fn create_file(path: &Path) -> std::io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)
    }
    pub(super) fn save(root: &Path, folders: Folders) -> Result<Folders, String> {
        let folders = normalized(folders)?;
        let root = chosen(root)?;
        let target = root.join(FILE);
        if let Some(m) = metadata(&target)? {
            regular(&target, &m)?;
        }
        let tmp = root.join(format!(".{}.{}", FILE, uuid::Uuid::new_v4()));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)
            .map_err(|e| error(&tmp, e))?;
        let result = (|| {
            f.write_all(&serde_json::to_vec_pretty(&folders).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
            // A directory sync failure must occur before commit, never trigger rollback after rename.
            let dir = File::open(&root).map_err(|e| e.to_string())?;
            dir.sync_all().map_err(|e| e.to_string())?;
            fs::rename(&tmp, &target).map_err(|e| error(&target, e))?;
            // shortcut: post-rename directory sync is best effort; power-loss durability is not transactional.
            let _ = dir.sync_all();
            Ok(folders)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }
}

/// Windows: ownership is ACL based and the folders come from the native chooser, so the checks are
/// "a regular file or folder, never a link or junction", by handle.
#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::fs::MetadataExt;

    const REPARSE_POINT: u32 = 0x400;

    pub(super) fn safe_dir(path: &Path, _owned: bool) -> Result<(), String> {
        let file = crate::win::open_no_follow(path).map_err(|e| error(path, e))?;
        if !crate::win::is_directory(&file)? {
            return Err(error(path, "requires a folder"));
        }
        Ok(())
    }
    pub(super) fn chosen(path: &Path) -> Result<PathBuf, String> {
        if !path.is_absolute() || !path.is_dir() {
            return Err("Folder must be an existing absolute directory".into());
        }
        let real = dunce::canonicalize(path).map_err(|e| e.to_string())?;
        safe_dir(&real, true)?;
        Ok(real)
    }
    pub(super) fn regular(path: &Path, m: &Metadata) -> Result<(), String> {
        if !m.is_file() || m.file_attributes() & REPARSE_POINT != 0 {
            return Err(error(path, "requires a regular file, not a link"));
        }
        Ok(())
    }
    pub(super) fn open(path: &Path) -> Result<File, String> {
        crate::win::open_no_follow(path)
    }
    pub(super) type Identity = (u64, u64);
    /// Volume and file index, size, creation and last write time.
    pub(super) type Stamp = (u64, u64, u64, u64, u64);
    pub(super) fn stamp(file: &File) -> Result<Stamp, String> {
        let (volume, index) = identity(file)?;
        let m = file.metadata().map_err(|e| e.to_string())?;
        Ok((
            volume,
            index,
            m.len(),
            m.creation_time(),
            m.last_write_time(),
        ))
    }
    pub(super) fn stamp_at(path: &Path) -> Result<Stamp, String> {
        stamp(&open(path)?)
    }
    pub(super) fn identity(file: &File) -> Result<Identity, String> {
        crate::win::identity(file)
    }
    pub(super) fn identity_at(path: &Path) -> Result<Identity, String> {
        identity(&open(path)?)
    }
    pub(super) fn volume(path: &Path) -> Result<u64, String> {
        identity_at(path).map(|(volume, _)| volume)
    }
    /// Upper/lower case names the same folder here, and long paths keep their `\\?\` prefix.
    pub(super) fn comparable(path: &Path) -> PathBuf {
        let text = path.to_string_lossy().to_lowercase().replace('/', "\\");
        text.strip_prefix(r"\\?\")
            .map(|rest| {
                rest.strip_prefix(r"unc\")
                    .map_or(rest.to_owned(), |share| format!(r"\\{share}"))
            })
            .unwrap_or(text)
            .into()
    }
    pub(super) fn create_dir(path: &Path) -> std::io::Result<()> {
        fs::create_dir(path)
    }
    pub(super) fn create_file(path: &Path) -> std::io::Result<File> {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
    }
    pub(super) fn save(root: &Path, folders: Folders) -> Result<Folders, String> {
        use std::io::Write;
        let folders = normalized(folders)?;
        let root = chosen(root)?;
        let target = root.join(FILE);
        match fs::symlink_metadata(&target) {
            Ok(m) if !m.is_file() || m.file_type().is_symlink() => {
                return Err("Settings target must be a regular file".into());
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => (),
        }
        let tmp = root.join(format!(".{}.{}", FILE, uuid::Uuid::new_v4()));
        let result = (|| {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
                .map_err(|e| e.to_string())?;
            file.write_all(&serde_json::to_vec_pretty(&folders).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
            drop(file);
            fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
            Ok(folders)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

#[cfg(test)]
#[path = "settings_move_tests.rs"]
mod tests;
