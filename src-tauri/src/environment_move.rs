//! Move the open DEAS environment to a new folder without reinstalling.
//! Same drive: one rename. Other drive: copy, then the original is removed only after the
//! moved copy passed the Python check. The venv, manifests and launchers store absolute
//! paths; they are rewritten from the old root to the new one.
use crate::install::{lock, Engine, Plan, VENV_BIN, VENV_PYTHON};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};
use tauri::Manager;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentMove {
    pub root: String,
    pub warnings: Vec<String>,
}

#[tauri::command]
pub async fn native_environment_move(
    target: String,
    confirmed: bool,
    app: tauri::AppHandle,
) -> Result<EnvironmentMove, String> {
    if !confirmed {
        return Err("Explicit environment move confirmation is required".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let operations = app.state::<crate::FolderOperations>();
        let _guard = operations.enter()?;
        let engine = app.state::<Engine>();
        if !engine.installation_idle()
            || app.state::<crate::downloads::DownloadEngine>().status()?.state == "running"
            || app.state::<crate::jobs::Jobs>().workbench_busy()?
        {
            return Err("Wait for installations, downloads and Studio jobs before moving the environment. Nothing was stopped or moved.".into());
        }
        move_environment(&engine, &target)
    })
    .await
    .map_err(|e| format!("Environment move worker failed: {e}"))?
}

pub(crate) fn move_environment(engine: &Engine, target: &str) -> Result<EnvironmentMove, String> {
    // §14.6/E14: the only mutating entry (the command funnels here): renaming or copying the
    // live environment while a cycle owns the card moves the engine mid-handoff. Entry gate:
    // nothing is validated, scanned, stopped or touched. Read-only posture reads stay open.
    if let Some(refusal) = crate::resources::fence_wait("environment move") {
        return Err(refusal);
    }
    if !engine.installation_idle() {
        return Err("Wait for the native installation before moving the environment".into());
    }
    crate::install::validate_target(target)?;
    let active = engine.stop_for_maintenance();
    let result = move_stopped_environment(engine, target);
    let resumed = engine.resume_after_maintenance(active, &lock(&engine.inner));
    match (result, resumed) {
        (Ok(mut moved), Err(error)) => {
            moved.warnings.push(error);
            Ok(moved)
        }
        (Err(error), resumed) => {
            let error = match resumed {
                Ok(()) => error,
                Err(restart) => format!("{error}. {restart}"),
            };
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("ERROR: Environment move: {error}"),
            );
            Err(error)
        }
        (Ok(moved), Ok(())) => Ok(moved),
    }
}

fn move_stopped_environment(engine: &Engine, target: &str) -> Result<EnvironmentMove, String> {
    let approved = lock(&engine.inner)
        .approved
        .clone()
        .ok_or("No DEAS environment is open")?;
    approved.validate()?;
    let old = PathBuf::from(&approved.plan().request.storage_path);
    let new = crate::install::validate_target(target)?;
    let parent = dunce::canonicalize(new.parent().ok_or("Missing target parent")?)
        .map_err(|e| e.to_string())?;
    let new = parent.join(new.file_name().ok_or("Missing target name")?);
    if new.starts_with(&old) {
        return Err("The new location must not be inside the current environment".into());
    }
    let from = old.to_str().ok_or("Environment path must be UTF-8")?;
    let to = new.to_str().ok_or("Target path must be UTF-8")?;
    let mut seen = Stamps::new();
    let copied = match fs::rename(&old, &new) {
        Ok(()) => false,
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            seen = stamps(&old);
            if let Err(e) = copy_tree(&old, &new, &old.join("cache")) {
                return Err(format!(
                    "Copy to the other drive failed; the environment was not moved: {e}"
                ));
            }
            true
        }
        Err(e) => return Err(format!("Cannot move the environment: {e}")),
    };
    let mut warnings = vec![];
    let mut whole = true;
    let checked = (|| {
        rebase_environment(&new, from, to, &mut warnings)?;
        python_check(&new)?;
        // The copy and this check take minutes, and chats and settings stay usable meanwhile.
        if copied {
            whole = catch_up(&old, &new, &mut seen, false, &mut warnings);
        }
        let bytes = crate::backend::read_owned(&new.join("deas-plan.json"), 1024 * 1024)?;
        let plan: Plan = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        crate::backend::Approved::capture(&plan)
    })();
    let moved = match checked {
        Ok(moved) => moved,
        Err(e) => {
            let undo = if copied {
                fs::remove_dir_all(&new).map_err(|e| e.to_string())
            } else {
                rebase_environment(&new, to, from, &mut vec![])
                    .and_then(|()| fs::rename(&new, &old).map_err(|e| e.to_string()))
            };
            return Err(match undo {
                Ok(()) => {
                    // Atomic rewrites changed file identities even after restoring the original bytes.
                    match crate::backend::Approved::capture(approved.plan()) {
                        Ok(restored) => {
                            lock(&engine.inner).approved = Some(restored);
                            format!(
                                "The moved environment failed its check, so it was put back: {e}"
                            )
                        }
                        Err(check) => {
                            lock(&engine.inner).approved = None;
                            format!(
                                "The moved environment failed its check ({e}) and was put back, but could not be reopened safely: {check}"
                            )
                        }
                    }
                }
                Err(u) => format!(
                    "The moved environment failed its check ({e}) and could not be put back automatically ({u}); it is at {to}"
                ),
            });
        }
    };
    crate::managed_tools::use_environment(&new);
    let mut g = lock(&engine.inner);
    g.approved = Some(moved);
    if let Some(plan) = g.repair.as_mut() {
        plan.request.storage_path = to.into();
    }
    drop(g);
    // Ratings, tags and notes are stored by full path.
    crate::media_index::tree_moved(&old, &new);
    if copied {
        // Writes that began just before the switch; from here on everything goes to the new root.
        whole &= catch_up(&old, &new, &mut seen, true, &mut warnings);
        if !whole {
            warnings.push(format!(
                "The original at {from} was kept, because files written during the move could not be copied"
            ));
        } else if let Err(e) = fs::remove_dir_all(&old) {
            warnings.push(format!(
                "The original at {from} could not be removed completely: {e}"
            ));
        }
    }
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!("Environment moved from {from} to {to}"),
    );
    Ok(EnvironmentMove {
        root: to.into(),
        warnings,
    })
}

type Stamps = HashMap<PathBuf, (SystemTime, u64)>;

/// Time and size of every file a running DEAS can write. Python and the caches are left out:
/// they are large and only the (blocked) installer writes them.
fn stamps(root: &Path) -> Stamps {
    fn walk(root: &Path, dir: &Path, out: &mut Stamps) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(rest) = path.strip_prefix(root) else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !["venv", "runtime", "cache"]
                    .iter()
                    .any(|n| rest == Path::new(n))
                {
                    walk(root, &path, out);
                }
            } else if kind.is_file() {
                if let Ok(meta) = fs::metadata(&path) {
                    let time = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    out.insert(rest.to_path_buf(), (time, meta.len()));
                }
            }
        }
    }
    let mut out = Stamps::new();
    walk(root, root, &mut out);
    out
}

/// Copy what changed in `old` since `seen`, and point the settings among it at the new root (only
/// those: a new root that contains the old path must not be rewritten twice). With
/// `live`, DEAS already writes to `new` and a newer file there wins. `false` when something could
/// not be copied; the next call tries that file again.
fn catch_up(
    old: &Path,
    new: &Path,
    seen: &mut Stamps,
    live: bool,
    warnings: &mut Vec<String>,
) -> bool {
    let mut now = stamps(old);
    // Only the installer writes these two, and the approval of the new root holds their identity.
    now.retain(|rest, _| {
        !["deas-plan.json", "deas-install.json"]
            .iter()
            .any(|n| rest == Path::new(n))
    });
    let (root, target) = (old.to_string_lossy(), new.to_string_lossy());
    let mut failed = vec![];
    for (rest, stamp) in &now {
        let (from, to) = (old.join(rest), new.join(rest));
        let newer = || {
            fs::metadata(&to)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t > stamp.0)
        };
        if seen.get(rest) == Some(stamp) || (live && newer()) {
            continue;
        }
        // Whole or not at all: a half copy would look newer than the original.
        let tmp = to.with_file_name(format!(".deas-move-{}", uuid::Uuid::new_v4()));
        let copied = to
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::copy(&from, &tmp))
            .and_then(|_| {
                if rest == Path::new("deas-settings.json") {
                    rewrite(&tmp, |text| rebase(text, &json(&root), &json(&target)))
                } else if rest == Path::new("deas-models.yaml") {
                    rewrite(&tmp, |text| rebase(text, &root, &target))
                } else {
                    Ok(())
                }
                .map_err(io::Error::other)
            })
            .and_then(|()| fs::rename(&tmp, &to));
        if let Err(e) = copied {
            let _ = fs::remove_file(&tmp);
            // A temporary file that was renamed since is no loss.
            if from.exists() {
                warnings.push(format!("{}: {e}", from.display()));
                failed.push(rest.clone());
            }
        }
    }
    let whole = failed.is_empty();
    for rest in failed {
        now.remove(&rest);
    }
    *seen = now;
    whole
}

/// Rewrite every absolute path under the environment that points at `from`.
fn rebase_environment(
    root: &Path,
    from: &str,
    to: &str,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    for name in ["deas-plan.json", "deas-install.json", "deas-settings.json"] {
        rewrite(&root.join(name), |text| {
            rebase(text, &json(from), &json(to))
        })?;
    }
    for name in ["deas-models.yaml", "venv/pyvenv.cfg"] {
        rewrite(&root.join(name), |text| rebase(text, from, to))?;
    }
    let bin = root.join(VENV_BIN);
    for entry in fs::read_dir(&bin).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("exe"))
        {
            relaunch(&path, from, to)?;
        } else if entry.metadata().map_err(|e| e.to_string())?.len() < 1024 * 1024 {
            rewrite(&path, |text| rebase(text, from, to))?;
        }
    }
    relink(
        root,
        Path::new(from),
        Path::new(to),
        &root.join("cache"),
        warnings,
    )
}

fn json(path: &str) -> String {
    let quoted = serde_json::to_string(path).unwrap_or_default();
    quoted[1..quoted.len() - 1].to_owned()
}

/// Replace `from` only where it is a whole path prefix, never inside a longer name.
fn rebase(text: &str, from: &str, to: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;
    while let Some(i) = rest.find(from) {
        let after = &rest[i + from.len()..];
        let whole = after
            .chars()
            .next()
            .is_none_or(|c| matches!(c, '/' | '\\' | '"' | '\'' | '\n' | '\r' | ' '));
        out.push_str(&rest[..i]);
        out.push_str(if whole { to } else { from });
        changed |= whole;
        rest = after;
    }
    out.push_str(rest);
    changed.then_some(out)
}

/// Atomic in-place rewrite of a text file; non-UTF-8 files and missing files are left alone.
fn rewrite(path: &Path, edit: impl Fn(&str) -> Option<String>) -> Result<(), String> {
    let Ok(bytes) = fs::read(path) else {
        return Ok(());
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok(());
    };
    match edit(text) {
        Some(next) => replace(path, next.as_bytes()),
        None => Ok(()),
    }
}

fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let permissions = fs::metadata(path).map_err(|e| e.to_string())?.permissions();
    let tmp = path.with_file_name(format!(".deas-move-{}", uuid::Uuid::new_v4()));
    let written = fs::write(&tmp, bytes)
        .and_then(|()| fs::set_permissions(&tmp, permissions))
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map_err(|e| format!("{}: {e}", path.display()))
}

/// uv's Windows launchers end with `<python path><u32 LE length><UVSC|UVPY>`.
fn relaunch(path: &Path, from: &str, to: &str) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let Some(n) = bytes.len().checked_sub(8) else {
        return Ok(());
    };
    if !matches!(&bytes[n + 4..], b"UVSC" | b"UVPY") {
        return Ok(());
    }
    let length = u32::from_le_bytes(bytes[n..n + 4].try_into().unwrap()) as usize;
    let Some(start) = n.checked_sub(length) else {
        return Ok(());
    };
    let Ok(python) = std::str::from_utf8(&bytes[start..n]) else {
        return Ok(());
    };
    let Some(python) = rebase(python, from, to) else {
        return Ok(());
    };
    let mut out = bytes[..start].to_vec();
    out.extend_from_slice(python.as_bytes());
    out.extend_from_slice(&(python.len() as u32).to_le_bytes());
    out.extend_from_slice(&bytes[n + 4..]);
    replace(path, &out)
}

/// Absolute links into the old root (uv's cache uses them) follow the move. On Windows a
/// cache link is dropped instead (uv rebuilds the entry); other links are reported.
#[allow(clippy::only_used_in_recursion)] // each platform uses a different subset of the parameters
fn relink(
    dir: &Path,
    from: &Path,
    to: &Path,
    cache: &Path,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            relink(&path, from, to, cache, warnings)?;
            continue;
        }
        if !kind.is_symlink() {
            continue;
        }
        let Ok(target) = fs::read_link(&path) else {
            continue;
        };
        let Ok(rest) = target.strip_prefix(from) else {
            continue;
        };
        #[cfg(unix)]
        {
            fs::remove_file(&path)
                .and_then(|()| std::os::unix::fs::symlink(to.join(rest), &path))
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        #[cfg(not(unix))]
        {
            let _ = rest;
            if path.starts_with(cache) {
                let _ = fs::remove_file(&path).or_else(|_| fs::remove_dir(&path));
            } else {
                warnings.push(format!(
                    "Link still points to the old location: {}",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

/// Copy a tree for a move across drives: files with permissions, links as links. Windows links
/// under the uv cache are skipped (uv rebuilds them); any other Windows link aborts the copy.
#[allow(clippy::only_used_in_recursion)] // `cache` is read by the Windows branch only
fn copy_tree(src: &Path, dst: &Path, cache: &Path) -> io::Result<()> {
    fs::create_dir(dst)?;
    let copied = (|| {
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let (from, to) = (entry.path(), dst.join(entry.file_name()));
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                #[cfg(unix)]
                std::os::unix::fs::symlink(fs::read_link(&from)?, &to)?;
                #[cfg(not(unix))]
                if !from.starts_with(cache) {
                    return Err(io::Error::other(format!(
                        "{} is a link; move the environment on the same drive instead",
                        from.display()
                    )));
                }
            } else if kind.is_dir() {
                copy_tree(&from, &to, cache)?;
            } else if fs::copy(&from, &to)? != entry.metadata()?.len() {
                return Err(io::Error::other(format!(
                    "{}: copied size differs",
                    from.display()
                )));
            }
        }
        fs::set_permissions(dst, fs::metadata(src)?.permissions())
    })();
    // A failed create_dir never grants ownership of a colliding destination.
    if copied.is_err() {
        let _ = fs::remove_dir_all(dst);
    }
    copied
}

/// The moved interpreter must start from its new prefix and load PyTorch.
fn python_check(root: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new(root.join(VENV_PYTHON));
    command
        .args(["-I", "-c", "import sys,torch;print(sys.prefix)"])
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::win::CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Moved Python does not start: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(300);
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Moved Python check timed out".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let prefix = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let expected = dunce::canonicalize(root.join("venv")).map_err(|e| e.to_string())?;
    if !output.status.success() || dunce::canonicalize(&prefix).ok() != Some(expected) {
        return Err(format!(
            "Moved Python check failed: {}",
            String::from_utf8_lossy(&output.stderr)
                .trim()
                .chars()
                .take(2000)
                .collect::<String>()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cycle_fence_refuses_a_move_before_anything_is_touched() {
        let _gate = crate::resources::fence_test_gate();
        // §14.6/E14: a mid-cycle move renames the environment out from under the handoff.
        // The gate is the first statement in the only mutating entry point: no target
        // validation, no backend stop, no scan, no rename. Read-only posture reads stay open.
        let engine = Engine::default();
        assert!(crate::resources::fence_claim(), "the cycle owns the fence");
        let error = move_environment(&engine, "D:/deas-fence-refusal-target")
            .expect_err("the move waits behind the fence");
        crate::resources::fence_release();
        assert!(error.starts_with("CYCLE_FENCE:"), "{error}");
        assert!(error.contains("environment move"), "{error}");
    }

    #[test]
    fn what_is_written_during_a_cross_drive_move_is_not_lost() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("old"), tmp.path().join("new"));
        fs::create_dir_all(old.join("chats")).unwrap();
        fs::write(old.join("chats/a.json"), "one").unwrap();
        fs::write(old.join("chats/idle.json"), "idle").unwrap();
        let mut seen = stamps(&old);
        copy_tree(&old, &new, &old.join("cache")).unwrap();
        // The person keeps chatting while the copy is checked.
        fs::write(old.join("chats/a.json"), "one two").unwrap();
        fs::write(old.join("chats/b.json"), "new chat").unwrap();
        fs::write(new.join("chats/idle.json"), "rebased").unwrap();
        assert!(catch_up(&old, &new, &mut seen, false, &mut vec![]));
        let read = |name: &str| fs::read_to_string(new.join("chats").join(name)).unwrap();
        assert_eq!(read("a.json"), "one two");
        assert_eq!(read("b.json"), "new chat");
        assert_eq!(
            read("idle.json"),
            "rebased",
            "an unchanged file is left alone"
        );
        // After the switch: a late write arrives, but never over a newer one.
        fs::write(old.join("chats/late.json"), "late").unwrap();
        fs::write(old.join("chats/a.json"), "stale answer").unwrap();
        std::thread::sleep(Duration::from_millis(50));
        fs::write(new.join("chats/a.json"), "one two three").unwrap();
        assert!(catch_up(&old, &new, &mut seen, true, &mut vec![]));
        assert_eq!(read("late.json"), "late");
        assert_eq!(read("a.json"), "one two three");
    }

    /// `/ai` to `/mnt/ai`: the new path contains the old one, so a second rewrite would find it again.
    #[test]
    fn saved_folders_are_pointed_at_the_new_root_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("env");
        // On every system: the old path in full, somewhere inside the new one.
        let tail: PathBuf = old
            .components()
            .filter(|c| !matches!(c, std::path::Component::Prefix(_)))
            .collect();
        let new = PathBuf::from(format!("{}/moved{}", tmp.path().display(), tail.display()));
        let (from, to) = (tail.to_str().unwrap(), new.to_str().unwrap());
        fs::create_dir_all(&new).unwrap();
        fs::create_dir(&old).unwrap();
        let yaml = |root: &str| format!("deas:\n  base_path: {root}/models\n");
        fs::write(old.join("deas-models.yaml"), yaml(from)).unwrap();
        let mut seen = stamps(&old);
        // What the first rewrite after the copy left behind.
        fs::write(new.join("deas-models.yaml"), yaml(to)).unwrap();
        let mut warnings = vec![];
        for live in [false, true] {
            assert!(catch_up(
                Path::new(from),
                &new,
                &mut seen,
                live,
                &mut warnings
            ));
            let text = fs::read_to_string(new.join("deas-models.yaml")).unwrap();
            assert_eq!(text, yaml(to));
        }
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_late_write_that_cannot_be_copied_is_reported_and_tried_again() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("old"), tmp.path().join("new"));
        fs::create_dir(&old).unwrap();
        fs::write(old.join("a.json"), "one").unwrap();
        let mut seen = stamps(&old);
        copy_tree(&old, &new, &old.join("cache")).unwrap();
        fs::write(old.join("a.json"), "one two").unwrap();
        let saved = serde_json::json!({ "models": old.join("models") }).to_string();
        fs::write(old.join("deas-settings.json"), saved).unwrap();
        fs::remove_file(new.join("a.json")).unwrap();
        fs::create_dir(new.join("a.json")).unwrap();
        let mut warnings = vec![];
        assert!(!catch_up(&old, &new, &mut seen, false, &mut warnings));
        assert!(warnings.len() == 1 && warnings[0].contains("a.json"));
        // Settings saved during the move point at the new root.
        let settings = fs::read(new.join("deas-settings.json")).unwrap();
        let settings: serde_json::Value = serde_json::from_slice(&settings).unwrap();
        assert_eq!(settings["models"], serde_json::json!(new.join("models")));

        fs::remove_dir(new.join("a.json")).unwrap();
        assert!(catch_up(&old, &new, &mut seen, true, &mut warnings));
        assert_eq!(fs::read_to_string(new.join("a.json")).unwrap(), "one two");
        assert_eq!(fs::read_dir(&new).unwrap().count(), 2, "no leftovers");
    }

    #[test]
    fn cross_drive_copy_preserves_a_colliding_destination() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source");
        let dst = tmp.path().join("destination");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(src.join("source.txt"), b"original").unwrap();
        fs::write(dst.join("keep.txt"), b"not ours").unwrap();
        assert_eq!(
            copy_tree(&src, &dst, &src.join("cache"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(dst.join("keep.txt")).unwrap(), b"not ours");
        assert_eq!(fs::read(src.join("source.txt")).unwrap(), b"original");
        let missing = tmp.path().join("missing source");
        let partial = tmp.path().join("partial copy");
        assert!(copy_tree(&missing, &partial, &missing.join("cache")).is_err());
        assert!(!partial.exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn maintenance_move_restarts_only_previously_active_backend() {
        for active in [false, true] {
            let (tmp, approved) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
            let site = fs::read_dir(tmp.path().join("venv/lib"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            fs::create_dir_all(site.join("site-packages/torch")).unwrap();
            fs::write(site.join("site-packages/torch/__init__.py"), "").unwrap();
            let engine = Engine::default();
            lock(&engine.inner).approved = Some(approved);
            if active {
                engine.backend_start().unwrap();
                let before = crate::backend::tests::await_state(&engine.backend, "running");
                assert!(move_environment(&engine, tmp.path().to_str().unwrap()).is_err());
                assert_eq!(engine.backend.status().endpoint, before.endpoint);
            }
            let parent = tempfile::tempdir().unwrap();
            let target = parent.path().join("moved environment");
            let gate = crate::FolderOperations::default();
            let guard = gate.enter().unwrap();
            let moved = move_environment(&engine, target.to_str().unwrap()).unwrap();
            assert_eq!(moved.root, target.to_str().unwrap());
            assert!(moved.warnings.is_empty(), "{:?}", moved.warnings);
            assert!(gate.enter().is_err());
            assert_eq!(engine.backend.active(), active);
            if active {
                crate::backend::tests::await_state(&engine.backend, "running");
            }
            drop(guard);
            assert!(gate.enter().is_ok());
            engine.shutdown_backend();
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn maintenance_move_rolls_back_and_resumes_after_python_check_failure() {
        let (tmp, approved) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
        // No Torch module: the moved interpreter fails its check, but the original HTTP fixture works.
        let engine = Engine::default();
        lock(&engine.inner).approved = Some(approved);
        engine.backend_start().unwrap();
        crate::backend::tests::await_state(&engine.backend, "running");
        let parent = tempfile::tempdir().unwrap();
        let target = parent.path().join("rejected move");
        let error = move_environment(&engine, target.to_str().unwrap()).unwrap_err();
        assert!(error.contains("put back"), "{error}");
        assert!(!error.contains("could not restart"), "{error}");
        assert!(tmp.path().is_dir() && !target.exists());
        lock(&engine.inner)
            .approved
            .as_ref()
            .unwrap()
            .validate()
            .unwrap();
        crate::backend::tests::await_state(&engine.backend, "running");
        engine.shutdown_backend();
    }

    #[test]
    fn rebase_replaces_whole_path_prefixes_only() {
        let text = "home = /a/env/runtime/bin\nx=/a/env2/y '/a/env' \"/a/env\"";
        assert_eq!(
            rebase(text, "/a/env", "/b/new env").unwrap(),
            "home = /b/new env/runtime/bin\nx=/a/env2/y '/b/new env' \"/b/new env\""
        );
        assert!(rebase("/a/env2", "/a/env", "/b").is_none());
        assert_eq!(json(r"C:\x\env"), r"C:\\x\\env");
        assert_eq!(
            rebase(
                r#"{"p":"C:\\x\\env\\venv"}"#,
                &json(r"C:\x\env"),
                &json(r"D:\e")
            )
            .unwrap(),
            r#"{"p":"D:\\e\\venv"}"#
        );
    }

    #[test]
    fn windows_launcher_trailer_is_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool.exe");
        let path = r"C:\x\env\venv\Scripts\python.exe";
        let mut bytes = b"MZpayload".to_vec();
        bytes.extend_from_slice(path.as_bytes());
        bytes.extend_from_slice(&(path.len() as u32).to_le_bytes());
        bytes.extend_from_slice(b"UVSC");
        fs::write(&exe, &bytes).unwrap();
        relaunch(&exe, r"C:\x\env", r"D:\longer\env").unwrap();
        let out = fs::read(&exe).unwrap();
        let new = r"D:\longer\env\venv\Scripts\python.exe";
        assert!(out.starts_with(b"MZpayload") && out.ends_with(b"UVSC"));
        assert_eq!(&out[9..9 + new.len()], new.as_bytes());
        assert_eq!(
            u32::from_le_bytes(out[9 + new.len()..13 + new.len()].try_into().unwrap()) as usize,
            new.len()
        );
        // Not a launcher: untouched.
        fs::write(&exe, b"plain").unwrap();
        relaunch(&exe, r"C:\x\env", r"D:\e").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"plain");
    }

    /// Real interpreter: `DEAS_MOVE_FIXTURE=<root with runtime/ and a uv venv/ (torch may be a stub)>`.
    /// Renames it away, rewrites, runs the moved Python, then moves it back the same way.
    #[test]
    #[ignore = "needs a prepared uv venv fixture"]
    fn real_venv_survives_a_move_and_back() {
        let old = PathBuf::from(std::env::var("DEAS_MOVE_FIXTURE").unwrap());
        let new = old.with_file_name(format!("moved-{}", uuid::Uuid::new_v4()));
        let (o, n) = (old.to_str().unwrap(), new.to_str().unwrap());
        fs::rename(&old, &new).unwrap();
        rebase_environment(&new, o, n, &mut vec![]).unwrap();
        python_check(&new).unwrap();
        rebase_environment(&new, n, o, &mut vec![]).unwrap();
        fs::rename(&new, &old).unwrap();
        python_check(&old).unwrap();
    }

    /// Whole command path on a real venv: same-drive rename and, when /dev/shm is another
    /// device, the copy path. The moved environment must pass the launch identity checks.
    #[cfg(target_os = "linux")]
    #[test]
    fn open_environment_moves_and_stays_launchable() {
        use std::os::unix::fs::MetadataExt;
        let (tmp, approved) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
        let lib = tmp.path().join("venv/lib");
        let site = fs::read_dir(&lib).unwrap().next().unwrap().unwrap().path();
        fs::create_dir_all(site.join("site-packages/torch")).unwrap();
        fs::write(site.join("site-packages/torch/__init__.py"), "").unwrap();
        let approved = crate::backend::Approved::capture(approved.plan()).unwrap();
        let engine = Engine::default();
        lock(&engine.inner).approved = Some(approved);
        let parent = tempfile::tempdir().unwrap();
        let shm = Path::new("/dev/shm");
        let mut targets = vec![parent.path().join("same drive")];
        if shm.is_dir()
            && fs::metadata(shm).unwrap().dev() != fs::metadata(parent.path()).unwrap().dev()
        {
            targets.push(shm.join(format!("deas-move-{}", uuid::Uuid::new_v4())));
        }
        let mut current = tmp.path().to_owned();
        for target in targets {
            let moved = move_environment(&engine, target.to_str().unwrap()).unwrap();
            assert_eq!(Path::new(&moved.root), target);
            assert!(!current.exists() && target.join("deas-plan.json").is_file());
            let g = lock(&engine.inner);
            let approved = g.approved.as_ref().unwrap();
            assert_eq!(approved.plan().request.storage_path, moved.root);
            approved.validate().unwrap();
            drop(g);
            current = target;
        }
        assert!(move_environment(&engine, current.join("inside").to_str().unwrap()).is_err());
        let _ = fs::remove_dir_all(&current);
    }

    #[cfg(unix)]
    #[test]
    fn copy_and_rebase_keep_a_venv_usable() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old");
        let bin = old.join(VENV_BIN);
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(old.join("cache/archive")).unwrap();
        let o = old.to_str().unwrap();
        fs::write(
            old.join("venv/pyvenv.cfg"),
            format!("home = {o}/runtime/bin\n"),
        )
        .unwrap();
        fs::write(
            bin.join("tool"),
            format!("#!{o}/venv/bin/python\nimport x\n"),
        )
        .unwrap();
        fs::set_permissions(bin.join("tool"), fs::Permissions::from_mode(0o755)).unwrap();
        symlink("python", bin.join("python3")).unwrap();
        symlink(old.join("cache/archive"), old.join("cache/entry")).unwrap();
        fs::write(
            old.join("deas-plan.json"),
            format!("{{\"storagePath\":\"{o}\"}}"),
        )
        .unwrap();
        let new = dir.path().join("new");
        copy_tree(&old, &new, &old.join("cache")).unwrap();
        let n = new.to_str().unwrap();
        rebase_environment(&new, o, n, &mut vec![]).unwrap();
        assert_eq!(
            fs::read_to_string(new.join("venv/pyvenv.cfg")).unwrap(),
            format!("home = {n}/runtime/bin\n")
        );
        assert!(fs::read_to_string(new.join("venv/bin/tool"))
            .unwrap()
            .starts_with(&format!("#!{n}/venv/bin/python\n")));
        assert_eq!(
            fs::metadata(new.join("venv/bin/tool"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        assert_eq!(
            fs::read_link(new.join("venv/bin/python3")).unwrap(),
            Path::new("python")
        );
        assert_eq!(
            fs::read_link(new.join("cache/entry")).unwrap(),
            new.join("cache/archive")
        );
        assert_eq!(
            fs::read_to_string(new.join("deas-plan.json")).unwrap(),
            format!("{{\"storagePath\":\"{n}\"}}")
        );
        // The original is untouched until the caller removes it.
        assert_eq!(
            fs::read_to_string(old.join("venv/pyvenv.cfg")).unwrap(),
            format!("home = {o}/runtime/bin\n")
        );
    }
}
