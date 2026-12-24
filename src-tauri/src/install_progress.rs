//! What the current or last run in an environment was doing (`deas-progress.json`). The file is
//! written at every step and removed when a run succeeds, so whatever is left after a crash, a
//! power cut, a cancel or an error names the step that stopped it.
use super::{Request, GIT_SAFE_REPOS};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const FILE: &str = "deas-progress.json";
/// Steps that change the venv: a run killed inside one can leave a half-linked package that looks
/// installed, so the venv is then built again from the download cache.
const PACKAGE_STEPS: [&str; 7] = [
    "venv",
    "torch",
    "requirements",
    "ffmpeg",
    "gguf",
    "preview",
    "nodes",
];

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Progress {
    /// `install`, `update`, `reinstall`, `torch` or `previous`.
    pub run: String,
    /// `running` (nothing ended it: DEAS or the PC stopped), `failed` or `cancelled`.
    pub state: String,
    pub step: String,
    pub done: Vec<String>,
    /// Commit of each finished checkout, by step name.
    pub revisions: BTreeMap<String, String>,
    pub uv_sha256: Option<String>,
    pub error: Option<String>,
    /// Unix seconds of the last change.
    pub at: u64,
}
impl Progress {
    pub(super) fn new(run: &str) -> Self {
        Self {
            run: run.into(),
            state: "running".into(),
            ..Self::default()
        }
    }
    /// Whether the venv may hold a half-installed package. A step that failed by itself ended its
    /// installer normally, so only a kill counts.
    pub(super) fn venv_suspect(&self) -> bool {
        self.state != "failed" && PACKAGE_STEPS.contains(&self.step.as_str())
    }
}

pub(super) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}
pub(super) fn read(root: &Path) -> Option<Progress> {
    let bytes = crate::backend::read_owned(&root.join(FILE), 1024 * 1024).ok()?;
    serde_json::from_slice(&bytes).ok()
}
pub(super) fn write(root: &Path, progress: &Progress) -> Result<(), String> {
    use std::io::Write;
    let mut temp = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    temp.write_all(&serde_json::to_vec_pretty(progress).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(root.join(FILE)).map_err(|e| e.to_string())?;
    Ok(())
}
pub(super) fn clear(root: &Path) {
    let _ = std::fs::remove_file(root.join(FILE));
}

/// The run in this process: where it writes and what it may take over from a stopped install.
#[derive(Clone, Debug, Default)]
pub(super) struct Run {
    pub root: PathBuf,
    pub progress: Progress,
    /// Checkouts of the stopped install that may be kept when their commit still matches.
    pub reuse: BTreeMap<String, String>,
    /// The record an earlier unfinished run left in this environment.
    pub before: Option<Progress>,
    /// The folder already holds files, so a checkout may start in an existing folder.
    pub in_place: bool,
}
impl Run {
    pub(super) fn save(&mut self) {
        self.progress.at = now();
        if let Err(error) = write(&self.root, &self.progress) {
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("WARN installer: cannot record progress: {error}"),
            );
        }
    }
    pub(super) fn step(&mut self, id: &str) {
        let last = std::mem::replace(&mut self.progress.step, id.into());
        if !last.is_empty() {
            self.progress.done.push(last);
        }
        self.save();
    }
}

/// How a new plan treats the folder a stopped install left behind.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unfinished {
    Resume,
    Clean,
}
/// A run that did not finish, for the Backend tab.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Interrupted {
    pub run: String,
    pub state: String,
    /// Empty when an older DEAS version left the folder.
    pub step: String,
    pub error: Option<String>,
    pub at: u64,
}
impl From<Progress> for Interrupted {
    fn from(p: Progress) -> Self {
        Self {
            run: p.run,
            state: p.state,
            step: p.step,
            error: p.error,
            at: p.at,
        }
    }
}
/// An unfinished install together with the choices it was started with.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnfinishedInstall {
    #[serde(flatten)]
    pub interrupted: Interrupted,
    pub request: Request,
}
/// Read-only. `None` when the folder is not an unfinished DEAS install at its recorded place.
pub(super) fn unfinished(path: &Path) -> Option<(super::Plan, Progress)> {
    let root = dunce::canonicalize(path).ok()?;
    if root.join("deas-install.json").exists() {
        return None;
    }
    let bytes = crate::backend::read_owned(&root.join("deas-plan.json"), 1024 * 1024).ok()?;
    let plan: super::Plan = serde_json::from_slice(&bytes).ok()?;
    (dunce::canonicalize(&plan.request.storage_path).ok()? == root)
        .then(|| (plan, read(&root).unwrap_or_default()))
}

/// A killed Git leaves its lock files behind; no Git of DEAS runs when this is called.
pub(super) fn clear_git_locks(root: &Path) {
    for repo in GIT_SAFE_REPOS {
        for entry in std::fs::read_dir(root.join(repo).join(".git"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.path().extension().is_some_and(|x| x == "lock") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}
/// Clean restart: remove what DEAS made. Files in ComfyUI stay, among them models, inputs, outputs
/// and custom nodes; its tracked files are written again. An adopted folder loses only its venv and runtime,
/// as the adoption says.
pub(super) fn wipe(root: &Path, takeover: bool) -> Result<(), String> {
    let mut folders = vec![root.join("venv"), root.join("runtime")];
    if !takeover {
        folders.extend(["cache", "tmp", "home", "config"].map(|name| root.join(name)));
        folders.extend(GIT_SAFE_REPOS.map(|repo| root.join(repo).join(".git")));
    }
    for folder in folders {
        match std::fs::symlink_metadata(&folder) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&folder)
                .map_err(|e| format!("Cannot remove {}: {e}", folder.display()))?,
            Ok(_) => return Err(format!("{} is not a folder", folder.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    clear(root);
    Ok(())
}
