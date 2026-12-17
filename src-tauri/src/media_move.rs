//! Organizing Output media into user folders (PLAN L-06 M3): move files, create folders and
//! rename/merge folders below `raw/` or `starred/`. Every file goes through the checked,
//! no-clobber star relocation and the same held-job/history reference repair; folders are never
//! renamed as a whole, so each moved file keeps those guarantees and partial failures stay visible.
use super::star::{self, output_root};
use crate::downloads::fs::Anchor;
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

/// The reference-repairing relocation (`Jobs::relocate_media`) wrapped around one file edit.
pub(crate) type Relocate<'a> =
    &'a dyn Fn(&Path, &dyn Fn() -> Result<PathBuf, String>) -> Result<PathBuf, String>;

/// Matches the Media selection limit.
const MAX_MOVE: usize = 500;
/// A folder rename/merge touches every file inside; larger folders need several smaller steps.
const MAX_FOLDER_ENTRIES: usize = 1000;

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub old_path: String,
    pub path: String,
    pub starred: bool,
}
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MoveFailure {
    pub path: String,
    pub error: String,
}
#[derive(Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MoveReport {
    pub moved: Vec<Moved>,
    pub failed: Vec<MoveFailure>,
}
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderRename {
    /// The renamed (or merged-into) folder.
    pub path: String,
    pub moved: Vec<Moved>,
    pub failed: Vec<MoveFailure>,
    /// Files that are not movable media (or failed) kept the old folder alive.
    pub left: bool,
}

fn text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "Non-Unicode media path".into())
}

/// The folder relative to the Output root; it must be a user folder below `raw/` or `starred/`.
pub(crate) fn relative_folder(root: &Path, folder: &Path) -> Result<PathBuf, String> {
    if !folder.is_absolute()
        || folder
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err("Folder path must be absolute without traversal".into());
    }
    let relative = folder
        .strip_prefix(root)
        .map_err(|_| "Only folders inside the DEAS Output folder can be organized")?;
    star::user_folder(relative)?;
    Ok(relative.to_path_buf())
}

fn is_starred(relative: &Path) -> bool {
    relative.starts_with("starred")
}

/// Move one file with reference repair; `folder` is relative to `root`.
fn move_one(
    root: &Path,
    source: &Path,
    folder: &Path,
    relocate: Relocate<'_>,
) -> Result<Moved, String> {
    let target = relocate(source, &|| star::move_into_folder(root, source, folder))?;
    Ok(Moved {
        old_path: text(source)?,
        starred: target.strip_prefix(root).is_ok_and(is_starred),
        path: text(&target)?,
    })
}

pub(crate) fn move_many(
    root: &Path,
    paths: &[String],
    folder: &Path,
    relocate: Relocate<'_>,
) -> MoveReport {
    let mut report = MoveReport::default();
    for path in paths {
        match move_one(root, Path::new(path), folder, relocate) {
            Ok(done) => report.moved.push(done),
            Err(error) => report.failed.push(MoveFailure {
                path: path.clone(),
                error,
            }),
        }
    }
    report
}

pub(crate) fn create_folder(root: &Path, parent: &Path, name: &str) -> Result<PathBuf, String> {
    let relative = relative_folder(root, parent)?;
    star::folder_name(name)?;
    star::user_folder(&relative.join(name))?;
    if root
        .join(&relative)
        .ancestors()
        .any(|p| p.join(crate::projects::MANIFEST).exists())
    {
        return Err("Project folders are managed by their project".into());
    }
    // The fixed bases may still be missing on a fresh Output folder.
    let mut anchor = Anchor::open(root)?;
    let mut path = root.to_path_buf();
    for part in relative.components() {
        let Component::Normal(part) = part else {
            return Err("Unsafe folder path".into());
        };
        let part = part.to_str().ok_or("Invalid folder name")?;
        path.push(part);
        anchor = match Anchor::open(&path) {
            Ok(existing) => existing,
            Err(_) => anchor.create(part)?,
        };
    }
    anchor.writable()?;
    anchor
        .absent(name)
        .map_err(|_| "A file or folder with that name already exists")?;
    anchor.create(name)?;
    Ok(path.join(name))
}

/// Regular files (any type) and directories below `folder`, without following links; bounded.
fn walk(folder: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>, bool), String> {
    let (mut files, mut dirs, mut other) = (Vec::new(), Vec::new(), false);
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|_| "Cannot read the folder")? {
            let entry = entry.map_err(|_| "Cannot read the folder")?;
            if files.len() + dirs.len() >= MAX_FOLDER_ENTRIES {
                return Err(format!(
                    "The folder holds more than {MAX_FOLDER_ENTRIES} entries; move its files in smaller batches first"
                ));
            }
            let kind = entry.file_type().map_err(|_| "Cannot inspect the folder")?;
            if kind.is_dir() {
                dirs.push(entry.path());
                pending.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            } else {
                other = true;
            }
        }
    }
    Ok((files, dirs, other))
}

pub(crate) fn rename_folder(
    root: &Path,
    folder: &Path,
    name: &str,
    relocate: Relocate<'_>,
) -> Result<FolderRename, String> {
    let relative = relative_folder(root, folder)?;
    if relative.components().count() < 2 {
        return Err("Output → raw and Output → starred cannot be renamed".into());
    }
    star::folder_name(name)?;
    let parent = relative.parent().ok_or("Missing parent folder")?;
    let target = parent.join(name);
    star::user_folder(&target)?;
    let source = root.join(&relative);
    if root
        .join(&relative)
        .ancestors()
        .any(|p| p.join(crate::projects::MANIFEST).exists())
    {
        return Err("Project folders are managed by their project".into());
    }
    let held = Anchor::open(&source)?;
    let destination = root.join(&target);
    match Anchor::open(&destination) {
        // Same directory under another spelling (case-insensitive file systems): nothing to merge.
        Ok(existing) if existing.identity()? == held.identity()? => {
            return Err("Changing only the letter case of a folder is not supported".into())
        }
        Ok(existing) => existing.writable()?,
        Err(_) => {
            Anchor::open(&root.join(parent))?
                .absent(name)
                .map_err(|_| "A file with that name already exists")?;
            Anchor::open(&root.join(parent))?.create(name)?;
        }
    }
    let (files, mut dirs, other) = walk(&source)?;
    let mut report = MoveReport::default();
    for file in &files {
        let sub = file
            .parent()
            .and_then(|p| p.strip_prefix(&source).ok())
            .ok_or("Unsafe folder layout")?;
        let into = target.join(sub);
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if crate::media::media_kind(name).is_none() {
            continue;
        }
        match move_one(root, file, &into, relocate) {
            Ok(done) => report.moved.push(done),
            Err(error) => report.failed.push(MoveFailure {
                path: text(file)?,
                error,
            }),
        }
    }
    // Remove only folders that became empty, deepest first; anything left keeps its folder.
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for dir in dirs.iter().chain(std::iter::once(&source)) {
        if std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
            let _ = std::fs::remove_dir(dir);
        }
    }
    Ok(FolderRename {
        path: text(&destination)?,
        moved: report.moved,
        failed: report.failed,
        left: other || std::fs::symlink_metadata(&source).is_ok(),
    })
}

fn logged<T>(operation: &str, result: &Result<T, String>, failed: usize) {
    crate::logs::push(
        crate::logs::Source::Deas,
        &match result {
            Ok(_) if failed == 0 => format!("INFO: Media operation={operation} completed"),
            Ok(_) => format!("WARN: Media operation={operation} completed failed={failed}"),
            Err(_) => format!("ERROR: Media operation={operation} failed"),
        },
    );
}

/// Move up to 500 owned Output files into one user folder; per-file failures are reported.
#[tauri::command(async)]
pub fn native_media_move(
    paths: Vec<String>,
    folder: String,
    engine: tauri::State<'_, crate::install::Engine>,
    jobs: tauri::State<'_, crate::jobs::Jobs>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<MoveReport, String> {
    let result = (|| {
        let mut seen = std::collections::HashSet::new();
        let paths: Vec<String> = paths
            .into_iter()
            .filter(|p| seen.insert(p.clone()))
            .collect();
        if paths.is_empty() || paths.len() > MAX_MOVE {
            return Err(format!("Select 1 to {MAX_MOVE} files to move"));
        }
        // One guard for the whole batch (try-lock, not reentrant): no folder relocation can interleave.
        let _guard = operations.enter()?;
        let root = output_root(&engine)?;
        let relative = relative_folder(&root, Path::new(&folder))?;
        jobs.media_move_idle()?;
        let relocate = |source: &Path, edit: &dyn Fn() -> Result<PathBuf, String>| {
            jobs.relocate_media(&root, source, edit)
        };
        Ok(move_many(&root, &paths, &relative, &relocate))
    })();
    logged(
        "move",
        &result,
        result.as_ref().map_or(0, |r| r.failed.len()),
    );
    result
}

#[tauri::command(async)]
pub fn native_media_folder_create(
    parent: String,
    name: String,
    engine: tauri::State<'_, crate::install::Engine>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<String, String> {
    let result = (|| {
        let _guard = operations.enter()?;
        text(&create_folder(
            &output_root(&engine)?,
            Path::new(&parent),
            &name,
        )?)
    })();
    logged("folder-create", &result, 0);
    result
}

#[tauri::command(async)]
pub fn native_media_folder_rename(
    path: String,
    name: String,
    engine: tauri::State<'_, crate::install::Engine>,
    jobs: tauri::State<'_, crate::jobs::Jobs>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<FolderRename, String> {
    let result = (|| {
        let _guard = operations.enter()?;
        let root = output_root(&engine)?;
        jobs.media_move_idle()?;
        let relocate = |source: &Path, edit: &dyn Fn() -> Result<PathBuf, String>| {
            jobs.relocate_media(&root, source, edit)
        };
        rename_folder(&root, Path::new(&path), &name, &relocate)
    })();
    logged(
        "folder-rename",
        &result,
        result.as_ref().map_or(0, |r| r.failed.len()),
    );
    result
}

#[cfg(test)]
#[path = "media_move_tests.rs"]
mod tests;
