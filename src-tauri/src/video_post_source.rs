//! Session-only retention of the inspected TVE source: an opaque UUID stands for the native path,
//! so the webview can hand the source to the backend enhance recipe without ever seeing the path.
use crate::video_post::{RetainedSource, VideoSourceInspection};
use std::sync::{Arc, Mutex};

const INVALID: &str = "VIDEO_SOURCE_ID: Select the current unchanged source again.";

#[derive(Default)]
struct Session {
    source: Option<Arc<RetainedSource>>,
}
static SESSION: Mutex<Session> = Mutex::new(Session { source: None });

/// Backend input name -> the local original it was uploaded or placed from (PLAN L-07 F6b), so a
/// finished `video-enhance` job can link its output to the source video. Session-only and bounded.
static UPLOADS: Mutex<Vec<(String, std::path::PathBuf)>> = Mutex::new(Vec::new());
const UPLOAD_MEMORY: usize = 64;

fn remember_in(
    uploads: &mut Vec<(String, std::path::PathBuf)>,
    name: &str,
    original: &std::path::Path,
) {
    uploads.retain(|(n, _)| n != name);
    uploads.push((name.to_owned(), original.to_path_buf()));
    let excess = uploads.len().saturating_sub(UPLOAD_MEMORY);
    uploads.drain(..excess);
}

fn remember_upload(name: &str, original: &std::path::Path) {
    if let Ok(mut uploads) = UPLOADS.lock() {
        remember_in(&mut uploads, name, original);
    }
}

#[cfg(test)]
pub(crate) fn remember_upload_for_tests(name: &str, original: &str) {
    remember_upload(name, std::path::Path::new(original));
}

/// The local original behind a backend input name this session uploaded or placed, if any.
pub(crate) fn uploaded_original(name: &str) -> Option<std::path::PathBuf> {
    UPLOADS
        .lock()
        .ok()?
        .iter()
        .rev()
        .find(|(n, _)| n == name)
        .map(|(_, p)| p.clone())
}

pub(crate) fn retain_source(source: RetainedSource) -> Result<VideoSourceInspection, String> {
    SESSION.lock().map_err(|_| INVALID)?.admit_source(source)
}
impl Session {
    fn admit_source(
        &mut self,
        mut source: RetainedSource,
    ) -> Result<VideoSourceInspection, String> {
        source.recheck()?;
        source.metadata.source_id = Some(uuid::Uuid::new_v4().to_string());
        let result = source.metadata.clone();
        self.source = Some(Arc::new(source));
        Ok(result)
    }
    fn source(&self, id: &str) -> Result<Arc<RetainedSource>, String> {
        strict_id(id)?;
        let source = self
            .source
            .as_ref()
            .filter(|s| s.metadata.source_id.as_deref() == Some(id))
            .ok_or(INVALID)?;
        source.recheck().map_err(|_| INVALID)?;
        Ok(Arc::clone(source))
    }
}
pub(crate) fn source(id: &str) -> Result<Arc<RetainedSource>, String> {
    SESSION.lock().map_err(|_| INVALID)?.source(id)
}

/// Hold admission across removal so a concurrent inspection cannot retain the deleted file.
pub(crate) fn with_deleted_source(
    file: std::fs::File,
    remove: impl FnOnce() -> Result<(), String>,
) -> Result<Option<String>, String> {
    let mut session = SESSION.lock().map_err(|_| INVALID)?;
    let source_id = session
        .source
        .as_ref()
        .filter(|source| source.recheck().is_ok() && source.matches_file(&file))
        .and_then(|source| source.metadata.source_id.clone());
    // Identity has been correlated under admission. The temporary clone must
    // not keep the filename pending while the remover verifies disappearance.
    #[cfg(windows)]
    let held_by_source = session
        .source
        .as_ref()
        .is_some_and(|source| source.holds_file(&file));
    drop(file);
    #[cfg(windows)]
    let restore = if held_by_source {
        let held = session.source.take().ok_or(INVALID)?;
        match Arc::try_unwrap(held) {
            Ok(source) => Some(source.release_deletion_handle()),
            Err(held) => {
                session.source = Some(held);
                return Err(
                    "Video source is still in use; finish the active operation before deleting it"
                        .into(),
                );
            }
        }
    } else {
        None
    };
    let result = remove();
    #[cfg(windows)]
    if result.is_err() {
        if let Some(source) = restore {
            session.source = source.restore_deletion_handle().ok().map(Arc::new);
        }
    }
    if result.is_ok() && source_id.is_some() {
        session.source = None;
    }
    result.map(|()| source_id)
}

pub(crate) fn strict_id(id: &str) -> Result<(), String> {
    let parsed = uuid::Uuid::parse_str(id).map_err(|_| INVALID)?;
    if parsed.get_version_num() != 4 || parsed.to_string() != id {
        return Err(INVALID.into());
    }
    Ok(())
}

/// The running owned backend's snapshotted plane roots, only for exactly this endpoint.
fn owned_status(engine: &crate::install::Engine, base: &str) -> Option<crate::backend::Status> {
    let status = engine.backend.status();
    (status.state == "running"
        && status
            .endpoint
            .as_deref()
            .and_then(|url| crate::validate_base_url(url).ok())
            == crate::validate_base_url(base).ok())
    .then_some(status)
}

/// Issue #92: a TVE source that already lives in the running backend's own planes never travels back over
/// HTTP. ComfyUI's aiohttp layer refuses any request body above `--max-upload-size` (100 MiB by default)
/// with `413 Payload Too Large` before `/upload/image` runs, which is what re-enhancing a previous
/// TVE/Studio product hit: that product is exactly the big file the user selects as the next source.
/// A top-level input-plane file is addressed directly; anything else inside the input, output or temp
/// plane is placed into the input root by hard link (copy fallback) under the native `deas-input-<uuid>`
/// law, because core `LoadVideo` lists top-level input files only. The source itself is never moved.
/// `None` leaves the HTTP upload law (foreign endpoints, or files outside every owned plane) untouched.
pub(crate) fn place_locally(
    roots: &crate::backend::Status,
    path: &std::path::Path,
) -> Option<String> {
    let input = std::fs::canonicalize(roots.input_root.as_deref()?).ok()?;
    let file = std::fs::canonicalize(path).ok()?;
    // The same magic-byte law as the upload: only a real video can be placed for `LoadVideo`.
    let mut head = [0u8; 64];
    let read = std::io::Read::read(&mut std::fs::File::open(&file).ok()?, &mut head).ok()?;
    let (kind, ext) = crate::jobs::sniff_media(&head[..read])?;
    if kind != "video" {
        return None;
    }
    let parent = file.parent()?;
    if parent == input {
        // Already a top-level input file: name it, copy nothing.
        return file.file_name()?.to_str().map(str::to_owned);
    }
    let inside = |root: &Option<std::path::PathBuf>| {
        root.as_deref()
            .and_then(|root| std::fs::canonicalize(root).ok())
            .is_some_and(|root| parent.starts_with(&root))
    };
    if !inside(&roots.input_root) && !inside(&roots.output_root) && !inside(&roots.temp_root) {
        return None;
    }
    let placed = format!("deas-input-{}.{}", uuid::Uuid::new_v4(), ext);
    let target = input.join(&placed);
    if std::fs::hard_link(&file, &target).is_err() {
        std::fs::copy(&file, &target).ok()?;
    }
    Some(placed)
}

/// Copies the retained TVE source into the backend input folder for the `video-enhance` recipe;
/// the retained path never leaves the native side.
#[tauri::command]
pub async fn native_video_post_upload(
    base_url: String,
    source_id: String,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<String, String> {
    upload_for(
        owned_status(&engine, &base_url).as_ref(),
        base_url,
        source_id,
    )
    .await
}

async fn upload_for(
    roots: Option<&crate::backend::Status>,
    base_url: String,
    source_id: String,
) -> Result<String, String> {
    let started = std::time::Instant::now();
    crate::logs::push(
        crate::logs::Source::Deas,
        "INFO: origin=video-post stage=upload outcome=start elapsed_ms=0",
    );
    let result = async {
        crate::validate_base_url(&base_url)?;
        let source = SESSION.lock().map_err(|_| INVALID)?.source(&source_id)?;
        let path = source
            .path()
            .to_str()
            .ok_or("Video path must be UTF-8")?
            .to_owned();
        if let Some(roots) = roots {
            if let Some(name) = place_locally(roots, std::path::Path::new(&path)) {
                // The zero-copy path is visible in Logs without the private source path.
                crate::logs::push(
                    crate::logs::Source::Deas,
                    &format!(
                        "INFO: origin=video-post stage=place outcome=succeeded elapsed_ms={}",
                        started.elapsed().as_millis()
                    ),
                );
                remember_upload(&name, std::path::Path::new(&path));
                return Ok(name);
            }
        }
        let name = crate::jobs::upload_input(&base_url, &path, true).await?;
        remember_upload(&name, std::path::Path::new(&path));
        Ok(name)
    }
    .await;
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "INFO: origin=video-post stage=upload outcome={} elapsed_ms={}",
            if result.is_ok() {
                "succeeded"
            } else {
                "failed"
            },
            started.elapsed().as_millis()
        ),
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_memory_keeps_the_latest_original_per_name_and_stays_bounded() {
        let mut uploads = Vec::new();
        remember_in(&mut uploads, "a.mp4", std::path::Path::new("/v/one.mp4"));
        remember_in(&mut uploads, "a.mp4", std::path::Path::new("/v/two.mp4"));
        assert_eq!(
            uploads,
            vec![("a.mp4".to_string(), std::path::PathBuf::from("/v/two.mp4"))]
        );
        for n in 0..UPLOAD_MEMORY + 5 {
            remember_in(
                &mut uploads,
                &format!("fill-{n}.mp4"),
                std::path::Path::new("/v/x.mp4"),
            );
        }
        assert_eq!(uploads.len(), UPLOAD_MEMORY);
        assert!(!uploads.iter().any(|(n, _)| n == "a.mp4"));
        assert_eq!(uploaded_original("deas-input-never-uploaded.mp4"), None);
    }
    use std::fs;

    #[tokio::test]
    async fn native_processing_logs_upload_validation_without_private_values() {
        assert!(
            upload_for(None, "private-endpoint".into(), "private-source".into())
                .await
                .is_err()
        );
        let lines: Vec<_> = crate::logs::after(0)
            .into_iter()
            .filter(|e| e.text.contains("origin=video-post stage=upload "))
            .collect();
        assert!(lines.iter().any(|e| e.text.contains("outcome=start")));
        assert!(lines
            .iter()
            .any(|e| e.text.contains("outcome=failed elapsed_ms=")));
        assert!(lines.iter().all(|e| !e.text.contains("private-")));
    }

    fn metadata(name: &str) -> VideoSourceInspection {
        VideoSourceInspection {
            source_id: None,
            name: name.into(),
            width: 512,
            height: 256,
            fps_numerator: 30000,
            fps_denominator: 1001,
            duration_seconds: Some(10.0),
            pixel_format: "yuv420p".into(),
            field_order: "progressive".into(),
            color_transfer: "bt709".into(),
            audio_streams: 1,
            subtitle_streams: 0,
            blockers: vec![],
            notes: vec![],
            join_blockers: vec![],
            timing_verified: false,
            processing_ready: false,
        }
    }

    #[test]
    fn admission_issues_fresh_v4_ids_rejects_missing_files_and_replaces_the_previous_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private source.mp4");
        fs::write(&path, b"abcdefghijklmnop").unwrap();
        let mut state = Session::default();
        let first = state
            .admit_source(crate::video_post::test_retained(
                &path,
                metadata("private source.mp4"),
            ))
            .unwrap();
        let id = first.source_id.unwrap();
        assert!(strict_id(&id).is_ok());
        assert_eq!(state.source(&id).unwrap().path(), path);
        for bad in [
            "",
            "not-a-uuid",
            &id.to_uppercase(),
            &uuid::Uuid::new_v4().to_string(),
        ] {
            assert!(state.source(bad).is_err(), "{bad}");
        }
        let missing = dir.path().join("gone.mp4");
        fs::write(&missing, b"abcdefghijklmnop").unwrap();
        let retained = crate::video_post::test_retained(&missing, metadata("gone.mp4"));
        fs::remove_file(&missing).unwrap();
        assert!(state.admit_source(retained).is_err());
        assert!(
            state.source(&id).is_ok(),
            "a failed admission keeps the previous source"
        );
        let second = state
            .admit_source(crate::video_post::test_retained(
                &path,
                metadata("private source.mp4"),
            ))
            .unwrap();
        assert_ne!(second.source_id.as_deref(), Some(id.as_str()));
        assert!(state.source(&id).is_err());
        fs::remove_file(&path).unwrap();
        assert!(
            state.source(second.source_id.as_deref().unwrap()).is_err(),
            "a changed source fails the recheck"
        );
    }

    #[test]
    fn deletion_holds_admission_and_failed_removal_keeps_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.mp4");
        fs::write(&path, b"abcdefghijklmnop").unwrap();
        let inspected = retain_source(crate::video_post::test_retained(
            &path,
            metadata("source.mp4"),
        ))
        .unwrap();
        let result = with_deleted_source(fs::File::open(&path).unwrap(), || {
            assert!(
                SESSION.try_lock().is_err(),
                "inspection admission must wait for removal"
            );
            Err("removal failed".into())
        });
        assert_eq!(result, Err("removal failed".into()));
        assert!(source(inspected.source_id.as_deref().unwrap()).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn active_source_borrow_blocks_deletion_without_losing_inspection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("borrowed source.mp4");
        fs::write(&path, b"abcdefghijklmnop").unwrap();
        let inspected = retain_source(crate::video_post::test_retained(
            &path,
            metadata("source.mp4"),
        ))
        .unwrap();
        let id = inspected.source_id.unwrap();
        let held = source(&id).unwrap();
        let result = with_deleted_source(fs::File::open(&path).unwrap(), || {
            panic!("an active source must not be deleted")
        });
        assert!(result.unwrap_err().contains("still in use"));
        drop(held);
        assert!(source(&id).is_ok());
        assert_eq!(fs::read(&path).unwrap(), b"abcdefghijklmnop");
    }
    #[cfg(windows)]
    #[test]
    fn failed_deletion_never_restores_a_different_file_under_the_old_source_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source.mp4");
        let saved = dir.path().join("original.mp4");
        fs::write(&path, b"abcdefghijklmnop").unwrap();
        let inspected = retain_source(crate::video_post::test_retained(
            &path,
            metadata("source.mp4"),
        ))
        .unwrap();
        let id = inspected.source_id.unwrap();
        let result = with_deleted_source(fs::File::open(&path).unwrap(), || {
            fs::rename(&path, &saved).unwrap();
            fs::write(&path, b"a different replacement source").unwrap();
            Err("injected failure".into())
        });
        assert!(result.is_err());
        assert!(source(&id).is_err());
        assert_eq!(fs::read(&saved).unwrap(), b"abcdefghijklmnop");
        assert_eq!(fs::read(&path).unwrap(), b"a different replacement source");
    }
    /// A byte string core `LoadVideo` would accept (an MP4 `ftyp` box) — `sniff_media` law, not an extension.
    fn video_bytes() -> Vec<u8> {
        let mut bytes = vec![
            0u8, 0, 0, 0x18, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm',
        ];
        bytes.extend(b"the previous processed product");
        bytes
    }

    fn planes(dir: &std::path::Path) -> crate::backend::Status {
        let mut roots = crate::backend::Status {
            state: "running".into(),
            ..Default::default()
        };
        roots.input_root = Some(dir.join("input"));
        roots.output_root = Some(dir.join("output"));
        roots.temp_root = Some(dir.join("temp"));
        for root in roots
            .input_root
            .iter()
            .chain(roots.output_root.iter())
            .chain(roots.temp_root.iter())
        {
            std::fs::create_dir_all(root).unwrap();
        }
        roots
    }

    #[test]
    fn a_previous_output_is_placed_into_the_input_plane_instead_of_uploaded() {
        let dir = tempfile::tempdir().unwrap();
        let roots = planes(dir.path());
        // The issue #92 shape: the user re-enhances DEAS' own product from `output/raw/tve/`.
        let product = dir.path().join("output/raw/tve/DEAS-00003-audio.mp4");
        std::fs::create_dir_all(product.parent().unwrap()).unwrap();
        std::fs::write(&product, video_bytes()).unwrap();
        let placed = place_locally(&roots, &product).expect("output plane places locally");
        assert!(
            placed.starts_with("deas-input-") && placed.ends_with(".mp4"),
            "{placed}"
        );
        assert!(
            !placed.contains('/'),
            "LoadVideo sees top-level input files only"
        );
        let target = dir.path().join("input").join(&placed);
        assert_eq!(std::fs::read(&target).unwrap(), video_bytes());
        assert_eq!(
            std::fs::read(&product).unwrap(),
            video_bytes(),
            "the source stays"
        );
        // The temp plane is a source plane too (Preview-only results).
        let preview = dir.path().join("temp/preview.mp4");
        std::fs::write(&preview, video_bytes()).unwrap();
        assert!(place_locally(&roots, &preview).is_some());
    }

    #[test]
    fn an_existing_top_level_input_file_is_named_without_copying_but_a_subfolder_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let roots = planes(dir.path());
        let top = dir.path().join("input/clip.mp4");
        std::fs::write(&top, video_bytes()).unwrap();
        assert_eq!(place_locally(&roots, &top).as_deref(), Some("clip.mp4"));
        assert_eq!(
            std::fs::read_dir(dir.path().join("input")).unwrap().count(),
            1,
            "no duplicate copy of an input-plane source"
        );
        let nested = dir.path().join("input/deas-inputs/nested.mp4");
        std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
        std::fs::write(&nested, video_bytes()).unwrap();
        let placed = place_locally(&roots, &nested).expect("input subfolders place at top level");
        assert!(placed.starts_with("deas-input-") && !placed.contains('/'));
    }

    #[test]
    fn foreign_paths_and_non_videos_keep_the_http_upload_law() {
        let dir = tempfile::tempdir().unwrap();
        let roots = planes(dir.path());
        let outside = dir.path().join("elsewhere/clip.mp4");
        std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
        std::fs::write(&outside, video_bytes()).unwrap();
        assert_eq!(place_locally(&roots, &outside), None);
        let png = dir.path().join("output/pic.png");
        std::fs::write(&png, b"\x89PNG\r\n\x1a\nrest").unwrap();
        assert_eq!(
            place_locally(&roots, &png),
            None,
            "only videos go to LoadVideo"
        );
        assert_eq!(
            std::fs::read_dir(dir.path().join("input")).unwrap().count(),
            0,
            "a refused placement copies nothing"
        );
        let no_roots = crate::backend::Status::default();
        assert_eq!(place_locally(&no_roots, &outside), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_out_of_the_planes_is_not_an_input_plane_source() {
        let dir = tempfile::tempdir().unwrap();
        let roots = planes(dir.path());
        let outside = dir.path().join("elsewhere/real.mp4");
        std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
        std::fs::write(&outside, video_bytes()).unwrap();
        std::os::unix::fs::symlink(&outside, dir.path().join("input/link.mp4")).unwrap();
        assert_eq!(
            place_locally(&roots, &dir.path().join("input/link.mp4")),
            None
        );
    }

    #[test]
    fn permission_and_registration() {
        for name in ["native_video_post_upload", "native_video_post_inspect_path"] {
            assert!(include_str!("main.rs").contains(&format!("deas::{name},")));
            assert!(include_str!("lib.rs").contains(name));
            assert!(include_str!("../permissions/video_post.toml").contains(&format!("\"{name}\"")));
        }
    }
}
