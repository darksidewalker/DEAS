//! Grid wizard export (PLAN UX-22 Grid Generator): one fresh folder `<Output>/grids/<name>[-n]/` holding copies of the
//! finished cell files under `cells/`, the offline HTML viewer, the manifest and the labelled grid pictures. Sources
//! are read only (copied, never moved) and must be regular files inside the Output folder or the owned environment;
//! nothing in an existing folder is ever overwritten. It submits no job and grants no file access beyond the copy.
use serde::Deserialize;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const MAX_FILES: usize = 1024;
const MAX_TEXT: usize = 16 * 1024 * 1024;
const MAX_PICTURE: usize = 128 * 1024 * 1024;
const MAX_PICTURES: usize = 64;
const MAX_SOURCE: u64 = 4 * 1024 * 1024 * 1024;
const CELL_EXT: [&str; 9] = [
    "png", "jpg", "jpeg", "webp", "gif", "mp4", "webm", "mov", "mkv",
];
const TEXT_EXT: [&str; 2] = ["html", "json"];
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridFile {
    pub source: String,
    pub target: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridText {
    pub target: String,
    pub content: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridPicture {
    pub target: String,
    pub bytes: Vec<u8>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridExportRequest {
    pub name: String,
    pub files: Vec<GridFile>,
    pub texts: Vec<GridText>,
    pub pictures: Vec<GridPicture>,
    /// Share-safe export: pictures lose their text/EXIF metadata, videos are remuxed without container metadata.
    #[serde(default)]
    pub clean: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GridFinishRequest {
    pub folder: String,
    pub texts: Vec<GridText>,
}

/// Folder-name stem: letters, digits, `.`, `_`, `-`; everything else becomes `-`; never empty, at most 60 characters.
pub fn clean_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    out = out
        .trim_matches(|c| c == '-' || c == '.')
        .chars()
        .take(60)
        .collect();
    if out.is_empty() {
        "grid".into()
    } else {
        out
    }
}

/// `name.ext` or `cells/name.ext` with a plain file name and one of the allowed extensions.
fn target_ok(target: &str, extensions: &[&str], cells: bool) -> bool {
    let (dir, file) = match target.split_once('/') {
        Some((d, f)) => (Some(d), f),
        None => (None, target),
    };
    if dir.is_some_and(|d| d != "cells") || (dir.is_some() && !cells) || file.contains('/') {
        return false;
    }
    let Some((stem, ext)) = file.rsplit_once('.') else {
        return false;
    };
    (1..=120).contains(&file.len())
        && !stem.is_empty()
        && !stem.starts_with('.')
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && extensions.contains(&ext.to_ascii_lowercase().as_str())
}

/// Checks the whole request before anything is written; returns the canonical source paths in file order.
pub fn check(req: &GridExportRequest, allowed: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    if req.files.len() > MAX_FILES || req.pictures.len() > MAX_PICTURES || req.texts.len() > 8 {
        return Err("GRID_EXPORT_LIMIT".into());
    }
    if req.files.is_empty() {
        return Err("GRID_EXPORT_EMPTY".into());
    }
    let mut seen = std::collections::HashSet::new();
    let unique =
        |t: &str, seen: &mut std::collections::HashSet<String>| seen.insert(t.to_ascii_lowercase());
    for f in &req.files {
        if !target_ok(&f.target, &CELL_EXT, true) || !unique(&f.target, &mut seen) {
            return Err("GRID_EXPORT_TARGET".into());
        }
    }
    for t in &req.texts {
        if !target_ok(&t.target, &TEXT_EXT, false)
            || !unique(&t.target, &mut seen)
            || t.content.len() > MAX_TEXT
        {
            return Err("GRID_EXPORT_TARGET".into());
        }
    }
    for p in &req.pictures {
        if !target_ok(&p.target, &["png"], false)
            || !unique(&p.target, &mut seen)
            || p.bytes.len() > MAX_PICTURE
            || !p.bytes.starts_with(PNG)
        {
            return Err("GRID_EXPORT_PICTURE".into());
        }
    }
    let roots: Vec<PathBuf> = allowed
        .iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    req.files
        .iter()
        .map(|f| {
            let source = Path::new(&f.source);
            if !source.is_absolute() {
                return Err("GRID_EXPORT_SOURCE".into());
            }
            let real = fs::canonicalize(source).map_err(|_| "GRID_EXPORT_SOURCE".to_string())?;
            let meta = fs::metadata(&real).map_err(|_| "GRID_EXPORT_SOURCE".to_string())?;
            if !meta.is_file()
                || meta.len() > MAX_SOURCE
                || !roots.iter().any(|r| real.starts_with(r))
            {
                return Err("GRID_EXPORT_SOURCE".into());
            }
            let ext = real
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !CELL_EXT.contains(&ext.as_str()) {
                return Err("GRID_EXPORT_SOURCE".into());
            }
            Ok(real)
        })
        .collect()
}

/// A folder that did not exist before: `name`, then `name-2` … `name-999`.
fn fresh_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(parent).map_err(|_| "GRID_EXPORT_WRITE".to_string())?;
    for n in 1..1000 {
        let dir = parent.join(if n == 1 {
            name.to_string()
        } else {
            format!("{name}-{n}")
        });
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("GRID_EXPORT_WRITE".into()),
        }
    }
    Err("GRID_EXPORT_WRITE".into())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "GRID_EXPORT_WRITE".to_string())?;
    file.write_all(bytes)
        .map_err(|_| "GRID_EXPORT_WRITE".to_string())
}

/// Writes the export into a fresh folder under `output/grids`; a failure removes that folder again.
pub fn export(
    req: &GridExportRequest,
    output: &Path,
    allowed: &[PathBuf],
) -> Result<PathBuf, String> {
    let sources = check(req, allowed)?;
    let dir = fresh_folder(&output.join("grids"), &clean_name(&req.name))?;
    let written = (|| {
        fs::create_dir(dir.join("cells")).map_err(|_| "GRID_EXPORT_WRITE".to_string())?;
        for (f, source) in req.files.iter().zip(&sources) {
            let target = dir.join(&f.target);
            if req.clean {
                copy_clean(source, &target)?;
                continue;
            }
            let mut input = fs::File::open(source).map_err(|_| "GRID_EXPORT_SOURCE".to_string())?;
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(|_| "GRID_EXPORT_WRITE".to_string())?;
            std::io::copy(&mut input, &mut out).map_err(|_| "GRID_EXPORT_WRITE".to_string())?;
        }
        for p in &req.pictures {
            write_new(&dir.join(&p.target), &p.bytes)?;
        }
        for t in &req.texts {
            write_new(&dir.join(&t.target), t.content.as_bytes())?;
        }
        Ok::<(), String>(())
    })();
    if let Err(e) = written {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    // Provenance (PLAN L-07 F6b): every copied cell links back to its source in the media index.
    for (cell, source) in cell_provenance(&dir, req, &sources) {
        crate::media_index::derived(&cell, &[source], "grid");
    }
    Ok(dir)
}

/// Pairs each copied cell file with the source it was copied from, in file order (PLAN L-07 F6b).
fn cell_provenance(
    dir: &Path,
    req: &GridExportRequest,
    sources: &[PathBuf],
) -> Vec<(PathBuf, String)> {
    req.files
        .iter()
        .zip(sources)
        .map(|(f, source)| (dir.join(&f.target), source.to_string_lossy().into_owned()))
        .collect()
}

/// A copy without generation metadata: pictures through the clean-export chunk filter, videos through a stream-copy remux.
fn copy_clean(source: &Path, target: &Path) -> Result<(), String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        let bytes = fs::read(source).map_err(|_| "GRID_EXPORT_SOURCE".to_string())?;
        let clean = crate::media_export::strip_picture(&ext, &bytes)
            .map_err(|_| "GRID_EXPORT_CLEAN".to_string())?;
        return write_new(target, &clean);
    }
    if ext == "gif" {
        // GIF comment blocks are not stripped; refuse rather than claim a clean copy.
        return Err("GRID_EXPORT_CLEAN".into());
    }
    if target.exists() {
        return Err("GRID_EXPORT_WRITE".into());
    }
    crate::media_export::remux(source, target).map_err(|_| "GRID_EXPORT_CLEAN".to_string())
}

/// A grid folder this command family created: a direct child of `<output>/grids`.
pub fn grid_folder(output: &Path, folder: &str) -> Result<PathBuf, String> {
    let grids =
        fs::canonicalize(output.join("grids")).map_err(|_| "GRID_EXPORT_FOLDER".to_string())?;
    let dir = fs::canonicalize(folder).map_err(|_| "GRID_EXPORT_FOLDER".to_string())?;
    if dir.parent() != Some(grids.as_path()) || !dir.is_dir() {
        return Err("GRID_EXPORT_FOLDER".into());
    }
    Ok(dir)
}

/// Writes the viewer and manifest into an exported grid folder once its videos exist; never overwrites a file.
pub fn finish(req: &GridFinishRequest, output: &Path) -> Result<(), String> {
    let dir = grid_folder(output, &req.folder)?;
    if req.texts.is_empty() || req.texts.len() > 8 {
        return Err("GRID_EXPORT_LIMIT".into());
    }
    let mut seen = std::collections::HashSet::new();
    for t in &req.texts {
        if !target_ok(&t.target, &TEXT_EXT, false)
            || !seen.insert(t.target.to_ascii_lowercase())
            || t.content.len() > MAX_TEXT
        {
            return Err("GRID_EXPORT_TARGET".into());
        }
    }
    for t in &req.texts {
        write_new(&dir.join(&t.target), t.content.as_bytes())?;
    }
    Ok(())
}

/// Which of these files still exist as regular files inside the allowed roots (metadata only; nothing is opened).
pub fn present(files: &[String], allowed: &[PathBuf]) -> Vec<bool> {
    let roots: Vec<PathBuf> = allowed
        .iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    files
        .iter()
        .map(|f| {
            Path::new(f).is_absolute()
                && fs::canonicalize(f)
                    .is_ok_and(|real| real.is_file() && roots.iter().any(|r| real.starts_with(r)))
        })
        .collect()
}

pub(crate) fn allowed_roots(
    engine: &crate::install::Engine,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let output = crate::media::star::output_root(engine)?;
    let environment = engine
        .approved_plan()
        .map(|plan| PathBuf::from(&plan.request.storage_path));
    let allowed = std::iter::once(output.clone()).chain(environment).collect();
    Ok((output, allowed))
}

#[tauri::command]
pub async fn native_grid_finish(
    request: GridFinishRequest,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<(), String> {
    let (output, _) = allowed_roots(&engine)?;
    let result = finish(&request, &output);
    if let Err(code) = &result {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("ERROR: Grid wizard operation=finish failed code={code}"),
        );
    }
    result
}

#[tauri::command]
pub async fn native_grid_check(
    files: Vec<String>,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<Vec<bool>, String> {
    if files.len() > 2 * MAX_FILES {
        return Err("GRID_EXPORT_LIMIT".into());
    }
    let (_, allowed) = allowed_roots(&engine)?;
    Ok(present(&files, &allowed))
}

#[tauri::command]
pub async fn native_grid_export(
    request: GridExportRequest,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<String, String> {
    let (output, allowed) = allowed_roots(&engine)?;
    let files = request.files.len();
    let result = tauri::async_runtime::spawn_blocking(move || export(&request, &output, &allowed))
        .await
        .map_err(|_| "GRID_EXPORT_WRITE".to_string())
        .and_then(|r| r);
    crate::logs::push(
        crate::logs::Source::Deas,
        &match &result {
            Ok(_) => format!("INFO: Grid wizard operation=export completed files={files}"),
            Err(code) => format!("ERROR: Grid wizard operation=export failed code={code}"),
        },
    );
    result.and_then(|p| {
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| "GRID_EXPORT_WRITE".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(files: Vec<(String, &str)>) -> GridExportRequest {
        GridExportRequest {
            name: "My grid: steps/cfg".into(),
            files: files
                .into_iter()
                .map(|(s, t)| GridFile {
                    source: s,
                    target: t.into(),
                })
                .collect(),
            texts: vec![GridText {
                target: "index.html".into(),
                content: "<html></html>".into(),
            }],
            pictures: vec![GridPicture {
                target: "grid-1.png".into(),
                bytes: [PNG, b"rest"].concat(),
            }],
            clean: false,
        }
    }

    fn png_with_text() -> Vec<u8> {
        let chunk = |kind: &[u8], data: &[u8]| {
            let mut c = (data.len() as u32).to_be_bytes().to_vec();
            c.extend_from_slice(kind);
            c.extend_from_slice(data);
            c.extend_from_slice(&[0, 0, 0, 0]);
            c
        };
        [
            PNG.to_vec(),
            chunk(b"IHDR", &[0; 13]),
            chunk(b"tEXt", b"prompt\0a secret prompt"),
            chunk(b"IDAT", b"x"),
            chunk(b"IEND", b""),
        ]
        .concat()
    }

    #[test]
    fn share_safe_export_strips_picture_metadata_and_finish_writes_the_viewer_once() {
        let out = tempfile::tempdir().unwrap();
        let cell = out.path().join("a.png");
        fs::write(&cell, png_with_text()).unwrap();
        let mut r = req(vec![(cell.to_string_lossy().into(), "cells/c0.png")]);
        r.texts.clear();
        r.clean = true;
        let dir = export(&r, out.path(), &[out.path().to_path_buf()]).unwrap();
        let copied = fs::read(dir.join("cells/c0.png")).unwrap();
        assert!(!copied.windows(6).any(|w| w == b"secret"));
        assert!(copied.windows(4).any(|w| w == b"IDAT"));
        assert!(
            fs::read(&cell).unwrap().windows(6).any(|w| w == b"secret"),
            "the source keeps its metadata"
        );
        let texts = || {
            vec![GridText {
                target: "index.html".into(),
                content: "<html>".into(),
            }]
        };
        let folder = dir.to_string_lossy().to_string();
        finish(
            &GridFinishRequest {
                folder: folder.clone(),
                texts: texts(),
            },
            out.path(),
        )
        .unwrap();
        assert_eq!(
            finish(
                &GridFinishRequest {
                    folder: folder.clone(),
                    texts: texts()
                },
                out.path()
            )
            .unwrap_err(),
            "GRID_EXPORT_WRITE"
        );
        let root = out.path().to_string_lossy().to_string();
        assert_eq!(
            finish(
                &GridFinishRequest {
                    folder: root,
                    texts: texts()
                },
                out.path()
            )
            .unwrap_err(),
            "GRID_EXPORT_FOLDER"
        );
        let files = [
            cell.to_string_lossy().to_string(),
            out.path().join("gone.png").to_string_lossy().to_string(),
            "rel.png".to_string(),
        ];
        assert_eq!(
            present(&files, &[out.path().to_path_buf()]),
            vec![true, false, false]
        );
    }

    #[test]
    fn exports_into_a_fresh_folder_and_never_overwrites() {
        let out = tempfile::tempdir().unwrap();
        let cell = out.path().join("job/a_00001_.png");
        fs::create_dir_all(cell.parent().unwrap()).unwrap();
        fs::write(&cell, b"pixels").unwrap();
        let allowed = vec![out.path().to_path_buf()];
        let r = req(vec![(cell.to_string_lossy().into(), "cells/c0-0.png")]);
        let a = export(&r, out.path(), &allowed).unwrap();
        let b = export(&r, out.path(), &allowed).unwrap();
        assert_eq!(a.file_name().unwrap(), "My-grid--steps-cfg");
        assert_eq!(b.file_name().unwrap(), "My-grid--steps-cfg-2");
        assert_eq!(fs::read(a.join("cells/c0-0.png")).unwrap(), b"pixels");
        assert!(a.join("index.html").is_file() && a.join("grid-1.png").is_file());
        assert_eq!(
            fs::read(&cell).unwrap(),
            b"pixels",
            "the source is copied, not moved"
        );
    }

    #[test]
    fn refuses_sources_outside_the_allowed_roots_bad_targets_and_non_png_pictures() {
        let out = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let foreign = elsewhere.path().join("x.png");
        fs::write(&foreign, b"x").unwrap();
        let inside = out.path().join("y.png");
        fs::write(&inside, b"y").unwrap();
        let allowed = vec![out.path().to_path_buf()];
        let check_one = |source: &Path, target: &str| {
            check(
                &req(vec![(source.to_string_lossy().into(), target)]),
                &allowed,
            )
        };
        assert_eq!(
            check_one(&foreign, "cells/c0.png").unwrap_err(),
            "GRID_EXPORT_SOURCE"
        );
        assert_eq!(
            check_one(Path::new("y.png"), "cells/c0.png").unwrap_err(),
            "GRID_EXPORT_SOURCE"
        );
        for bad in [
            "../c0.png",
            "cells/../c0.png",
            "other/c0.png",
            "cells/.hidden.png",
            "cells/c0.exe",
            "cells/a/b.png",
        ] {
            assert_eq!(
                check_one(&inside, bad).unwrap_err(),
                "GRID_EXPORT_TARGET",
                "{bad}"
            );
        }
        assert!(check_one(&inside, "cells/c0-1.png").is_ok());
        let mut r = req(vec![(inside.to_string_lossy().into(), "cells/c0.png")]);
        r.pictures[0].bytes = b"not a png".to_vec();
        assert_eq!(check(&r, &allowed).unwrap_err(), "GRID_EXPORT_PICTURE");
        let dup = req(vec![
            (inside.to_string_lossy().into(), "cells/c0.png"),
            (inside.to_string_lossy().into(), "cells/C0.png"),
        ]);
        assert_eq!(check(&dup, &allowed).unwrap_err(), "GRID_EXPORT_TARGET");
    }

    #[test]
    fn a_failed_write_reports_a_fixed_code_and_leaves_no_folder_behind() {
        let out = tempfile::tempdir().unwrap();
        let cell = out.path().join("a.png");
        fs::write(&cell, b"a").unwrap();
        // `grids` is a file here, so the export folder cannot be created.
        fs::write(out.path().join("grids"), b"in the way").unwrap();
        let r = req(vec![(cell.to_string_lossy().into(), "cells/c0.png")]);
        assert_eq!(
            export(&r, out.path(), &[out.path().to_path_buf()]).unwrap_err(),
            "GRID_EXPORT_WRITE"
        );
        assert!(out.path().join("grids").is_file());
        assert_eq!(clean_name("..//"), "grid");
        assert_eq!(
            check(&req(vec![]), &[out.path().to_path_buf()]).unwrap_err(),
            "GRID_EXPORT_EMPTY"
        );
    }

    #[test]
    fn cell_provenance_pairs_each_copied_cell_with_its_source() {
        let request = req(vec![
            ("/out/a.png".to_string(), "cells/c0.png"),
            ("/out/b.png".to_string(), "cells/c1.png"),
        ]);
        let pairs = cell_provenance(
            Path::new("/g/dir"),
            &request,
            &[PathBuf::from("/out/a.png"), PathBuf::from("/out/b.png")],
        );
        assert_eq!(
            pairs,
            vec![
                (
                    PathBuf::from("/g/dir/cells/c0.png"),
                    "/out/a.png".to_string()
                ),
                (
                    PathBuf::from("/g/dir/cells/c1.png"),
                    "/out/b.png".to_string()
                ),
            ]
        );
    }
}
