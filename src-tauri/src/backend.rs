//! Explicit lifecycle for the current app-owned, successfully provisioned environment.
//! Linux and Windows, matching native provisioning. No target/PID/URL IPC inputs.
use crate::install::{Backend, Plan, VENV_BIN, VENV_PYTHON};
use serde::Serialize;
use tauri::Manager;
fn install_output_naming(root: &Path) -> Result<(), String> {
    install_adapter(
        root,
        "deas_output_naming.py",
        include_str!("output_naming.py").as_bytes(),
    )
}
fn install_lying_sigma(root: &Path) {
    // Optional sampler: installation errors disable only its discovered capability.
    if let Err(error) = install_adapter(
        root,
        "deas_lying_sigma.py",
        include_bytes!("lying_sigma.py"),
    ) {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("WARN backend.lying-sigma install: {error}"),
        );
    }
}
fn install_adapter(root: &Path, name: &str, source: &[u8]) -> Result<(), String> {
    use crate::downloads::fs::Anchor;
    use std::io::Write;
    let directory = root.join("ComfyUI/custom_nodes");
    if !directory.exists() {
        // Explicit mode: the Anchor check below refuses a group-writable folder, and the default
        // mode of a bare create_dir is whatever the process umask allows (issue #50).
        crate::install::create_owned_dir(&directory).map_err(|e| e.to_string())?;
    }
    let anchor = Anchor::open(&directory)?;
    anchor.validate_directory(false)?;
    if directory.join(name).symlink_metadata().is_ok() {
        if read_owned(&directory.join(name), 1024 * 1024)? == source {
            return Ok(());
        }
        anchor.remove_partial(name);
    }
    let temporary = format!(".deas-naming-{}.partial", uuid::Uuid::new_v4());
    let result = (|| {
        let mut file = anchor.partial(&temporary)?;
        file.write_all(source).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        anchor.validate_directory(false)?;
        anchor.publish(&temporary, name)
    })();
    anchor.remove_partial(&temporary);
    result
}

use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: String,
    pub endpoint: Option<String>,
    pub error: Option<String>,
    pub generation_ready: bool,
    #[serde(skip)]
    pub(crate) output_root: Option<PathBuf>,
    /// ComfyUI's temp folder: where Preview-only results are written (and cleaned on its next start).
    #[serde(skip)]
    pub(crate) temp_root: Option<PathBuf>,
    #[serde(skip)]
    pub(crate) input_root: Option<PathBuf>,
    #[serde(skip)]
    pub(crate) model_roots: Vec<PathBuf>,
}
impl Default for Status {
    fn default() -> Self {
        Self {
            state: "stopped".into(),
            endpoint: None,
            error: None,
            generation_ready: false,
            output_root: None,
            temp_root: None,
            input_root: None,
            model_roots: vec![],
        }
    }
}

/// Captured after native provisioning or explicit validated existing-environment approval.
#[derive(Clone)]
pub(crate) struct Approved {
    plan: Plan,
    files: Vec<(PathBuf, Vec<u8>)>,
    fingerprints: Vec<(PathBuf, [u8; 32])>,
    identities: Vec<(PathBuf, (u64, u64, u32))>,
}
fn safe_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("Owned path must be absolute".into());
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        if matches!(
            component,
            std::path::Component::ParentDir | std::path::Component::CurDir
        ) {
            return Err("Owned path contains traversal".into());
        }
        current.push(component);
        let meta =
            fs::symlink_metadata(&current).map_err(|e| format!("Owned path missing: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err("Owned paths must not contain symlinks".into());
        }
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn identity(path: &Path) -> Result<(u64, u64, u32), String> {
    use std::os::unix::fs::MetadataExt;
    safe_path(path)?;
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let euid = unsafe { libc::geteuid() };
    if meta.uid() != euid {
        return Err(format!(
            "Owned environment path {} is owned by uid {}, not by your uid {euid}",
            path.display(),
            meta.uid()
        ));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(format!(
            "Owned environment path {} is mode {:o}: group or world writable. Fix it with: chmod go-w \"{}\"",
            path.display(),
            meta.mode() & 0o7777,
            path.display()
        ));
    }
    Ok((meta.dev(), meta.ino(), meta.uid()))
}

/// Environments provisioned before DEAS normalised its umask (issue #50), and environments
/// touched by an external `chmod`/remount, can carry group/world write bits on entries DEAS never
/// wrote itself: uv's venv, the managed Python, the `git checkout` of ComfyUI and the node packs.
/// That is not only a failed check - a member of the owning group could swap a Python file the
/// backend then executes. Narrow those bits once per capture, before any identity is recorded.
/// The walk never widens a mode, never follows a symlink, and leaves entries owned by another uid
/// exactly as they are; the checks still refuse those.
#[cfg(target_os = "linux")]
fn clear_writable_bits(path: &Path, meta: &fs::Metadata, euid: u32) -> Result<bool, String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    if meta.file_type().is_symlink() {
        // chmod(2) follows the link: a symlink inside the environment would drag the repair to a
        // target that is not ours to manage. Its own bits (always 0o777) are not used by anything.
        return Ok(false);
    }
    if meta.uid() != euid || meta.mode() & 0o022 == 0 {
        return Ok(false);
    }
    fs::set_permissions(path, fs::Permissions::from_mode(meta.mode() & !0o022))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

#[cfg(target_os = "linux")]
fn narrow_writable_bits(root: &Path) -> Result<usize, String> {
    // A venv plus five node-pack checkouts is well under this; the cap only bounds a pathological
    // or looped tree, and a partial repair still leaves the caller's checks in charge.
    const MAX_ENTRIES: usize = 1_000_000;
    const MAX_DEPTH: usize = 64;
    let euid = unsafe { libc::geteuid() };
    let root_meta = fs::symlink_metadata(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let mut changed = usize::from(clear_writable_bits(root, &root_meta, euid)?);
    let mut visited = 0usize;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((directory, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue; // unreadable folder: untouched, and its own check will refuse it
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // symlink_metadata: a symlink's target is not ours to manage, and a symlink is never
            // descended into.
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            visited += 1;
            if visited > MAX_ENTRIES {
                return Err(format!(
                    "stopped after {visited} entries under {}",
                    root.display()
                ));
            }
            changed += usize::from(clear_writable_bits(&path, &meta, euid)?);
            if meta.is_dir() && depth < MAX_DEPTH {
                stack.push((path, depth + 1));
            }
        }
    }
    Ok(changed)
}

/// Best effort: a repair failure must not replace the precise identity error that follows.
#[cfg(target_os = "linux")]
fn repair_owned_environment(root: &Path) {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = fs::symlink_metadata(root) else {
        return;
    };
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o022 == 0 {
        return;
    }
    match narrow_writable_bits(root) {
        Ok(0) => {}
        Ok(changed) => crate::logs::push(
            crate::logs::Source::Deas,
            &format!(
                "WARN backend.owned-environment: cleared group/world write bits on {changed} entries under {}; the installer had created them with the process umask",
                root.display()
            ),
        ),
        Err(error) => crate::logs::push(
            crate::logs::Source::Deas,
            &format!(
                "WARN backend.owned-environment: permission repair failed ({error}); run: chmod -R go-w \"{}\"",
                root.display()
            ),
        ),
    }
}

#[cfg(not(target_os = "linux"))]
fn repair_owned_environment(_root: &Path) {}

// Windows: handle identity only; ownership is ACL-based and the environment root was
// created by this app, so the uid slot is always 0.
#[cfg(windows)]
fn identity(path: &Path) -> Result<(u64, u64, u32), String> {
    safe_path(path)?;
    let (volume, index) = crate::win::identity(&crate::win::open_no_follow(path)?)?;
    Ok((volume, index, 0))
}
#[cfg(not(any(target_os = "linux", windows)))]
fn identity(_: &Path) -> Result<(u64, u64, u32), String> {
    Err("Owned lifecycle supports Linux and Windows only".into())
}
pub(crate) fn read_owned(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    safe_path(path)?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err("Owned file is not regular or exceeds size limit".into());
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Owned file exceeds size limit".into());
    }
    Ok(bytes)
}
/// The recorded interpreter is this environment's `venv` one. Installing records the storage path as
/// it was typed, an update its canonical spelling (`x:/ai` / `X:\AI`), so folders are compared by
/// identity. The interpreter's own link target is never followed: it leads out of the venv on Linux.
fn is_environment_python(root: &Path, python: &str) -> bool {
    let python = Path::new(python);
    let levels = Path::new(VENV_PYTHON).components().count();
    let Some(recorded) = python.ancestors().nth(levels) else {
        return false;
    };
    python == recorded.join(VENV_PYTHON)
        && (recorded == root
            || matches!((dunce::canonicalize(recorded), dunce::canonicalize(root)), (Ok(a), Ok(b)) if a == b))
}
impl Approved {
    pub(crate) fn plan(&self) -> &Plan {
        &self.plan
    }
    pub(crate) fn capture(plan: &Plan) -> Result<Self, String> {
        let root = Path::new(&plan.request.storage_path);
        repair_owned_environment(root);
        let expected = serde_json::to_value(plan).map_err(|e| e.to_string())?;
        let plan_bytes = read_owned(&root.join("deas-plan.json"), 1024 * 1024)?;
        if serde_json::from_slice::<serde_json::Value>(&plan_bytes).map_err(|e| e.to_string())?
            != expected
        {
            return Err("Owned plan manifest does not match approved plan".into());
        }
        let install_bytes = read_owned(&root.join("deas-install.json"), 1024 * 1024)?;
        let manifest: serde_json::Value =
            serde_json::from_slice(&install_bytes).map_err(|e| e.to_string())?;
        if manifest["planId"] != plan.id
            || !manifest["python"]
                .as_str()
                .is_some_and(|python| is_environment_python(root, python))
            || manifest["backend"] != expected["request"]["backend"]
            || manifest["hardware"] != expected["hardware"]
            || manifest["torchProfile"] != expected["torch"]
            || manifest["generationReady"] != false
        {
            return Err("Owned install manifest does not match approved plan".into());
        }
        let mut identities = vec![];
        for name in [
            "",
            "ComfyUI",
            "ComfyUI/main.py",
            "venv",
            VENV_BIN,
            VENV_PYTHON,
            "venv/pyvenv.cfg",
            "runtime",
            "runtime/python",
            "home",
            "cache",
            "config",
            "tmp",
            "deas-plan.json",
            "deas-install.json",
        ] {
            let path = root.join(name);
            identities.push((path.clone(), identity(&path)?));
        }
        if !root.join(VENV_PYTHON).is_file() || !root.join("ComfyUI/main.py").is_file() {
            return Err("Owned executable/main.py must be regular files".into());
        }
        let mut fingerprints = vec![];
        for name in ["ComfyUI/main.py", VENV_PYTHON, "venv/pyvenv.cfg"] {
            let path = root.join(name);
            fingerprints.push((
                path.clone(),
                Sha256::digest(read_owned(&path, 128 * 1024 * 1024)?).into(),
            ));
        }
        let approved = Self {
            plan: plan.clone(),
            files: vec![
                (root.join("deas-plan.json"), plan_bytes),
                (root.join("deas-install.json"), install_bytes),
            ],
            identities,
            fingerprints,
        };
        approved.validate()?;
        Ok(approved)
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.plan.can_execute || !crate::install::executable_backend(&self.plan.request.backend)
        {
            return Err("Approved backend is not executable".into());
        }
        crate::install::validate_gguf_install(
            &self.plan,
            Path::new(&self.plan.request.storage_path),
        )?;
        for (path, expected) in &self.identities {
            if identity(path)? != *expected {
                return Err("Owned environment identity changed; re-provision required".into());
            }
        }
        for (path, expected) in &self.files {
            let actual = read_owned(path, 1024 * 1024)?;
            if Sha256::digest(&actual) != Sha256::digest(expected) {
                return Err("Owned manifest changed; refusing launch".into());
            }
        }
        for (path, expected) in &self.fingerprints {
            let actual: [u8; 32] = Sha256::digest(read_owned(path, 128 * 1024 * 1024)?).into();
            if actual != *expected {
                return Err("Owned launch file changed; refusing launch".into());
            }
        }
        Ok(())
    }
}

/// Core files whose queue-to-interrupt protocol the adapter (`running_interrupt.py`) relies on.
/// Installs track `master`, so the protocol is checked by its statements, not by whole-file hashes.
const INTERRUPT_FILES: [&str; 4] = ["server.py", "execution.py", "main.py", "nodes.py"];
/// Body of a `def` up to the next definition at the same or lower indentation.
fn def_body<'a>(text: &'a str, def: &str) -> Option<&'a str> {
    let rest = &text[text.find(def)? + def.len()..];
    let end = [
        "\n    def ",
        "\n    async def ",
        "\ndef ",
        "\nasync def ",
        "\nclass ",
    ]
    .iter()
    .filter_map(|d| rest.find(d))
    .min()
    .unwrap_or(rest.len());
    Some(&rest[..end])
}
/// First `with` statement of a def body is the given lock.
fn locked_by(text: &str, def: &str, lock: &str) -> bool {
    def_body(text, def).is_some_and(|b| b.find("with ").is_some_and(|i| b[i..].starts_with(lock)))
}
fn interrupt_protocol(name: &str, text: &str) -> bool {
    match name {
        // get/task_done/get_current_queue share one RLock (the Condition wraps it); every prompt resets the flag first.
        // `def` headers match by prefix only: the safety property is the first `with` lock of the
        // body, so an upstream signature restyle (type annotations, a changed default) must not
        // silently disable Stop (issue #98). The lock-identity statements stay exact.
        "execution.py" => {
            let Some(queue) = text.find("class PromptQueue:").map(|i| &text[i..]) else {
                return false;
            };
            if !(queue.contains("self.mutex = threading.RLock()")
                && queue.contains("self.not_empty = threading.Condition(self.mutex)")
                && locked_by(queue, "def get(self,", "with self.not_empty:")
                && locked_by(queue, "def task_done(", "with self.mutex:")
                && locked_by(queue, "def get_current_queue(", "with self.mutex:"))
            {
                return false;
            }
            // Two known queue-to-flag protocols. Shape A (core up to 0.47): the executor
            // resets the global flag at the start of every execution. Shape B (core 0.48+,
            // issue #98): per-run interrupt state — the queue exposes an `interrupt_prompt`
            // hook and the executor re-sets the flag from the run's OWN state at turn
            // acquisition, so a foreign successor can never inherit a signalled flag.
            if def_body(text, "async def execute_async(")
                .is_some_and(|b| b.contains("nodes.interrupt_processing(False)"))
            {
                return true;
            }
            queue.contains("self.interrupt_prompt = lambda prompt_id: nodes.interrupt_processing()")
                && def_body(text, "async def acquire_turn(self,")
                    .is_some_and(|b| b.contains("nodes.interrupt_processing(run.interrupted)"))
                && def_body(text, "def interrupt(self,")
                    .is_some_and(|b| b.contains("run.interrupted = True"))
        }
        "main.py" => {
            // Shape A: the worker consumes and returns the queue itself.
            if def_body(text, "def prompt_worker(")
                .is_some_and(|b| b.contains("q.get(") && b.contains("q.task_done("))
            {
                return true;
            }
            // Shape B (0.48+): the worker loop is async and nested, so the safety statement
            // is the hook wiring — the queue's interrupt hook must route to the executor's
            // prompt-scoped interrupt before the loop runs.
            text.contains("q.interrupt_prompt = e.interrupt")
        }
        "nodes.py" => def_body(text, "def interrupt_processing(").is_some_and(|b| {
            b.contains("comfy.model_management.interrupt_current_processing(value)")
        }),
        "server.py" => text.contains("self.prompt_queue = execution.PromptQueue(self)"),
        _ => false,
    }
}
struct InterruptSource {
    files: Vec<(PathBuf, [u8; 32])>,
    token: String,
}
impl InterruptSource {
    fn capture(root: &Path) -> Result<Self, String> {
        let mut files = Vec::new();
        for name in INTERRUPT_FILES {
            let path = root.join("ComfyUI").join(name);
            let bytes = read_owned(&path, 1024 * 1024)?;
            // Accept Windows checkout CRLF, but retain and revalidate the exact launched raw bytes.
            let normalized = std::str::from_utf8(&bytes)
                .map_err(|_| "Invalid backend source encoding")?
                .replace("\r\n", "\n");
            if !interrupt_protocol(name, &normalized) {
                return Err("Scoped interruption requires inspected backend sources".into());
            }
            files.push((path, Sha256::digest(&bytes).into()));
        }
        Ok(Self {
            files,
            token: uuid::Uuid::new_v4().to_string(),
        })
    }
    fn validate(&self) -> Result<(), String> {
        for (path, digest) in &self.files {
            let bytes = read_owned(path, 1024 * 1024)?;
            if <[u8; 32]>::from(Sha256::digest(bytes)) != *digest {
                return Err("Scoped interruption backend sources changed since launch".into());
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Inner {
    status: Status,
    child: Option<Child>,
    environment_lock: Option<fs::File>,
    #[cfg(windows)]
    job: Option<crate::win::Job>,
    serial: u64,
    port: u16,
    interrupt_source: Option<InterruptSource>,
}
#[derive(Default)]
pub struct Lifecycle {
    inner: Arc<Mutex<Inner>>,
}
fn locked(inner: &Arc<Mutex<Inner>>) -> std::sync::MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(|e| e.into_inner())
}
pub(crate) const MAX_LOG_LINE: u64 = 64 * 1024;

/// The Python-facing environment of every owned child.
///
/// `PYTHONFAULTHANDLER` is there because of issue #66: an owned Windows backend exited with
/// `0xc000070a` (`STATUS_THREADPOOL_HANDLE_EXCEPTION`) 20-36 s after readiness and the log held only
/// that status. With a fault handler, a fatal native exception dumps the Python threads to stderr,
/// which DEAS already pipes into central Logs - the difference between "it died" and "where it died".
pub(crate) fn python_child_env() -> [(&'static str, &'static str); 4] {
    [
        ("PYTHONUTF8", "1"),
        ("PYTHONNOUSERSITE", "1"),
        ("PYTHONDONTWRITEBYTECODE", "1"),
        ("PYTHONFAULTHANDLER", "1"),
    ]
}
/// Child output as display text: ANSI escapes and control characters removed,
/// a carriage return overwrites the line like a terminal (progress bars).
pub(crate) fn clean_log_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_end_matches(['\r', '\n']);
    let text = text.rsplit('\r').next().unwrap_or_default();
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.next() {
                // CSI: parameters until a final byte in @..=~
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                // OSC: until BEL or ESC \\
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' || (n == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if c == '\t' || !c.is_control() {
            out.push(c);
        }
    }
    out.trim_end().to_string()
}
fn log(text: &str) {
    crate::logs::push(crate::logs::Source::Deas, text);
}
// Keep the leader unreaped until its private group is killed: no PID/group reuse window.
#[cfg(target_os = "linux")]
fn exited(child: &Child) -> Result<bool, String> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id(),
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result != 0 {
        return Err(format!(
            "Owned child wait failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(unsafe { info.si_pid() } != 0)
}
#[cfg(windows)]
fn exited(child: &Child) -> Result<bool, String> {
    use std::os::windows::io::AsRawHandle;
    crate::win::exited(child.as_raw_handle())
}
#[cfg(not(any(target_os = "linux", windows)))]
fn exited(_: &Child) -> Result<bool, String> {
    Err("Unsupported platform".into())
}
fn lock_environment(root: &Path) -> Result<fs::File, String> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Write access is what a second locker cannot share; readers (the owned manifest checks) can.
        options
            .write(true)
            .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(root.join("deas-install.json")).map_err(|_| {
        "Environment is unavailable or already in use by another DEAS instance".to_string()
    })?;
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err("Environment is already running in another DEAS instance; no duplicate backend was started".into());
        }
    }
    Ok(file)
}
const STOP_GRACE: Duration = Duration::from_secs(5);
// CREATE_NO_WINDOW has no console for GenerateConsoleCtrlEvent. The private pipe
// asks Python to run its normal SIGINT handler, waking ComfyUI's asyncio loop.
#[cfg(any(windows, test))]
const WINDOWS_BOOTSTRAP: &str = r#"
import sys, runpy, threading, _thread, os, time
sys.argv = sys.argv[1:]
def deas_wait_stop():
    if os.name != 'nt':
        return sys.stdin.buffer.readline(6)
    # A blocking ReadFile on the synchronous stdin pipe stalls the main thread's
    # DLL loads (numpy during `import torch`); poll and read only when complete.
    import ctypes, msvcrt
    from ctypes import wintypes
    peek = ctypes.windll.kernel32.PeekNamedPipe
    peek.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD, ctypes.c_void_p, ctypes.POINTER(wintypes.DWORD), ctypes.c_void_p]
    handle = msvcrt.get_osfhandle(sys.stdin.fileno())
    avail = wintypes.DWORD()
    while peek(handle, None, 0, None, ctypes.byref(avail), None):
        if avail.value >= 5:
            return sys.stdin.buffer.read(5)
        time.sleep(0.2)
    return b''
def deas_stop():
    if deas_wait_stop() == b'stop\n':
        loop = getattr(sys.modules.get('__main__'), 'event_loop', None)
        if loop is not None and loop.is_running():
            loop.call_soon_threadsafe(_thread.interrupt_main)
        else:
            _thread.interrupt_main()
threading.Thread(target=deas_stop, daemon=True).start()
runpy.run_path(sys.argv[0], run_name='__main__')
"#;

#[cfg(target_os = "linux")]
fn group_exited(child: &Child) -> Result<bool, String> {
    // Keep the zombie leader as the group identity anchor while descendants exit.
    for entry in fs::read_dir("/proc").map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
            continue;
        }
        if let Ok(stat) = fs::read_to_string(entry.path().join("stat")) {
            if let Some((_, fields)) = stat.rsplit_once(") ") {
                let fields: Vec<_> = fields.split_whitespace().take(3).collect();
                if fields.len() == 3
                    && fields[2].parse::<u32>().ok() == Some(child.id())
                    && fields[0] != "Z"
                    && fields[0] != "X"
                {
                    return Ok(false);
                }
            }
        }
    }
    exited(child)
}
#[cfg(windows)]
fn group_exited(inner: &Inner, child: &Child) -> Result<bool, String> {
    match &inner.job {
        Some(job) => job.empty(),
        None => exited(child),
    }
}
fn terminate(inner: &mut Inner, grace: Duration) {
    if let Some(mut child) = inner.child.take() {
        let mut graceful = false;
        if !grace.is_zero() {
            log(&format!(
                "Requesting graceful owned backend shutdown (PID {})",
                child.id()
            ));
            #[cfg(target_os = "linux")]
            if unsafe { libc::kill(-(child.id() as i32), libc::SIGINT) } != 0 {
                log(&format!(
                    "Owned shutdown signal failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            #[cfg(windows)]
            {
                use std::io::Write;
                if let Some(mut stdin) = child.stdin.take() {
                    if let Err(error) = stdin.write_all(b"stop\n") {
                        log(&format!("Owned shutdown request failed: {error}"));
                    }
                }
            }
            let deadline = Instant::now() + grace;
            loop {
                #[cfg(target_os = "linux")]
                let done = group_exited(&child);
                #[cfg(windows)]
                let done = group_exited(inner, &child);
                #[cfg(not(any(target_os = "linux", windows)))]
                let done = exited(&child);
                match done {
                    Ok(true) => {
                        graceful = true;
                        break;
                    }
                    Err(error) => {
                        log(&error);
                    }
                    Ok(false) => {}
                }
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            if graceful {
                log("Owned backend shut down gracefully");
            } else {
                log(
                    "Owned backend graceful shutdown timed out; escalating to forced owned-group cleanup",
                );
            }
        }
        if !graceful {
            #[cfg(target_os = "linux")]
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            #[cfg(windows)]
            if let Some(job) = inner.job.take() {
                job.kill();
            }
            let _ = child.kill();
        }
        #[cfg(windows)]
        {
            inner.job = None;
        }
        match child.wait() {
            Ok(status) => log(&format!("Owned child exited: {status}")),
            Err(error) => log(&format!("Owned child reap failed: {error}")),
        }
    }
    inner.interrupt_source = None;
    inner.environment_lock = None;
    inner.status.endpoint = None;
    crate::monitoring::set_backend_endpoint(None);
    inner.status.output_root = None;
    inner.status.temp_root = None;
    inner.status.input_root = None;
    inner.status.model_roots.clear();
}
fn fail(inner: &mut Inner, error: String) {
    terminate(inner, Duration::ZERO);
    inner.status.state = "failed".into();
    log(&error);
    inner.status.error = Some(error);
}
// Require the listening socket to belong to the exact unreaped child, not just
// a successful response on a raced ephemeral port. Do not adopt any other PID.
#[cfg(target_os = "linux")]
fn owns_listener(inner: &Inner, port: u16) -> Result<bool, String> {
    let child = inner.child.as_ref().ok_or("No owned child")?;
    let table = fs::read_to_string("/proc/net/tcp").map_err(|e| e.to_string())?;
    // On the loopback address, or on every address when other machines are allowed.
    let addresses = ["0100007F", "00000000"].map(|host| format!("{host}:{port:04X}"));
    let inodes: Vec<&str> = table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() > 9 && addresses.iter().any(|a| a == fields[1]) && fields[3] == "0A" {
                Some(fields[9])
            } else {
                None
            }
        })
        .collect();
    if inodes.len() != 1 {
        return Ok(false);
    }
    for entry in fs::read_dir(format!("/proc/{}/fd", child.id())).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if let Ok(target) = fs::read_link(entry.path()) {
            if inodes
                .iter()
                .any(|inode| target == Path::new(&format!("socket:[{inode}]")))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
// On Windows the venv python.exe is a launcher, so the listener is usually its
// child: accept the spawned PID or a member of its kill-on-close job, nothing else.
#[cfg(windows)]
fn owns_listener(inner: &Inner, port: u16) -> Result<bool, String> {
    let child = inner.child.as_ref().ok_or("No owned child")?;
    let loopback: Vec<u32> = crate::win::listeners(port)?
        .into_iter()
        .filter(|(addr, _)| [Some(crate::win::LOOPBACK_V4), Some(0)].contains(addr))
        .map(|(_, pid)| pid)
        .collect();
    Ok(match loopback[..] {
        [pid] => pid == child.id() || inner.job.as_ref().is_some_and(|job| job.contains(pid)),
        _ => false,
    })
}
#[cfg(not(any(target_os = "linux", windows)))]
fn owns_listener(_: &Inner, _: u16) -> Result<bool, String> {
    Err("Unsupported platform".into())
}
#[cfg(windows)]
fn port_has_listener(port: u16) -> bool {
    crate::win::listeners(port).is_ok_and(|rows| !rows.is_empty())
}
#[cfg(not(windows))]
fn port_has_listener(port: u16) -> bool {
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|path| {
        fs::read_to_string(path).is_ok_and(|table| {
            table.lines().skip(1).any(|line| {
                let fields: Vec<_> = line.split_whitespace().collect();
                fields.len() > 3
                    && fields[3] == "0A"
                    && fields[1].ends_with(&format!(":{port:04X}"))
            })
        })
    })
}
/// Start-time check that the planned GPU is still the one present. NVIDIA reads nvidia-smi and keeps
/// its driver/CUDA gate; AMD reads the same detection the installer used (DXGI/lspci) and requires
/// the same PCI identity and gfx target, so a swapped card never runs the old ROCm wheels. A driver
/// update alone only returns a notice. CPU plans record no hardware and pass.
pub(crate) fn start_gpu_gate(
    plan: &Plan,
    probe_nvidia: impl FnOnce() -> Result<Vec<crate::install::torch_profile::Gpu>, String>,
    probe_amd: impl FnOnce() -> Result<crate::install::torch_profile::Gpu, String>,
) -> Result<Option<String>, String> {
    let Some(expected) = &plan.hardware else {
        return Ok(None);
    };
    match plan.request.backend {
        Backend::Amd => {
            let actual = probe_amd()?;
            if actual.uuid != expected.uuid
                || actual.compute_capability != expected.compute_capability
            {
                return Err(format!(
                    "AMD_GPU: planned GPU {} ({}, {}) is no longer the visible Radeon; re-plan the backend",
                    expected.name, expected.uuid, expected.compute_capability
                ));
            }
            Ok((actual.driver_version != expected.driver_version).then(|| {
                format!(
                    "AMD driver changed from {} to {}; the installed ROCm environment is kept",
                    expected.driver_version, actual.driver_version
                )
            }))
        }
        Backend::Nvidia => {
            // Multi-GPU hosts: find the planned card by UUID among all visible GPUs. A start never
            // substitutes another card; the error names the in-app recovery (Backend -> GPU).
            let visible = probe_nvidia()?;
            let actual = visible
                .iter()
                .find(|gpu| gpu.uuid == expected.uuid)
                .cloned()
                .ok_or_else(|| {
                    crate::install::torch_profile::missing_planned_gpu(expected, &visible)
                })?;
            let cuda = plan.torch.as_ref().and_then(|torch| torch.cuda.as_deref());
            crate::install::torch_profile::start_hardware_gate(expected, cuda, &actual)
        }
        _ => Err("Unsupported backend".into()),
    }
}
impl Lifecycle {
    pub(crate) fn active(&self) -> bool {
        locked(&self.inner).child.is_some()
    }
    pub(crate) fn start(&self, approved: Approved) -> Result<Status, String> {
        // A fresh process means a fresh node set: never answer the new backend's object_info from
        // the previous one's.
        crate::forget_object_info(None);
        approved.validate()?;
        if let Some(notice) = start_gpu_gate(
            &approved.plan,
            crate::install::torch_profile::probe_all,
            crate::amd::probe_amd,
        )? {
            // A driver update is worth a log line, not a rebuilt environment.
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("WARN backend.gpu: {notice}"),
            );
        }
        self.launch(approved, Duration::from_secs(120))
    }
    fn launch(&self, approved: Approved, timeout: Duration) -> Result<Status, String> {
        // A paired machine and a firewall rule need the same port after every start.
        let lan = crate::settings::read(Path::new(&approved.plan.request.storage_path))?
            .serves_others();
        let listener = if lan {
            std::net::TcpListener::bind(("0.0.0.0", crate::split::COMPUTE_PORT)).map_err(|e| {
                format!(
                    "Port {} for other machines is in use: {e}",
                    crate::split::COMPUTE_PORT
                )
            })?
        } else {
            std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?
        };
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        self.spawn_reserved(approved, timeout, port, Some(listener))
    }
    #[cfg(all(test, target_os = "linux"))]
    fn launch_port(
        &self,
        approved: Approved,
        timeout: Duration,
        port: u16,
    ) -> Result<Status, String> {
        self.spawn_reserved(approved, timeout, port, None)
    }
    fn spawn_reserved(
        &self,
        approved: Approved,
        timeout: Duration,
        port: u16,
        listener: Option<std::net::TcpListener>,
    ) -> Result<Status, String> {
        let mut inner = locked(&self.inner);
        if inner.child.is_some() {
            return Err("An owned backend is already starting or running".into());
        }
        approved.validate()?;
        let root = Path::new(&approved.plan.request.storage_path);
        let environment_lock = lock_environment(root)?;
        install_output_naming(root)?;
        // Required: replaces the website check that `--enable-cors-header` below switches off.
        // `supervise` probes it before the backend counts as running.
        install_adapter(
            root,
            "deas_origin_guard.py",
            include_bytes!("origin_guard.py"),
        )?;
        install_adapter(
            root,
            "deas_image_prompting.py",
            include_bytes!("image_prompting.py"),
        )?;
        install_adapter(
            root,
            "deas_image_postprocess.py",
            include_bytes!("image_postprocess.py"),
        )?;
        // Optional: the pre-stage RAM reserve node and the pressure-watchdog route. A failed install
        // only drops the node from object_info, and prepare then leaves graphs unchanged.
        if let Err(error) = install_adapter(
            root,
            "deas_ram_reserve.py",
            include_bytes!("ram_reserve.py"),
        ) {
            log(&format!("WARN backend.ram-reserve install: {error}"));
        }
        // For paired machines only: the list of the models here. Without it they cannot recognise a model.
        let lan = crate::settings::read(root)?.serves_others();
        if lan {
            install_adapter(root, "deas_remote_models.py", include_bytes!("remote_models.py"))?;
        } else {
            let _ = std::fs::remove_file(root.join("ComfyUI/custom_nodes/deas_remote_models.py"));
        }
        install_lying_sigma(root);
        // Optional: without it Overdrive keeps to the sparse attention.
        if let Err(error) =
            install_adapter(root, "deas_overdrive.py", include_bytes!("overdrive.py"))
        {
            log(&format!("WARN backend.overdrive install: {error}"));
        }
        // Optional: RefMod contents and preview decode; without it only that dialog is unavailable.
        if let Err(error) = install_adapter(
            root,
            "deas_refmod_decode.py",
            include_bytes!("refmod_decode.py"),
        ) {
            log(&format!("WARN backend.refmod-decode install: {error}"));
        }
        if let Err(error) =
            install_adapter(root, "deas_anima_lora.py", include_bytes!("anima_lora.py"))
        {
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("WARN backend.anima-lora install: {error}"),
            );
        }
        install_adapter(
            root,
            "deas_sam3_video_window.py",
            include_bytes!("sam3_video_window.py"),
        )?;
        install_adapter(
            root,
            "deas_h3_stream_video.py",
            include_bytes!("h3_stream_video.py"),
        )?;
        // Core's fused linear_input_act must not bypass ComfyUI-GGUF's own dequantizing cast.
        install_adapter(
            root,
            "deas_gguf_core_compat.py",
            include_bytes!("gguf_core_compat.py"),
        )?;
        // Optional capability: unsupported sources must not prevent normal backend startup, but
        // the refusal is logged once at start (issue #98): a silent `None` left users with only
        // the opaque Stop error and no way to learn why scoped interruption was off.
        let mut interrupt_source = match InterruptSource::capture(root) {
            Ok(mut proof) => {
                let installed = install_adapter(
                    root,
                    "deas_running_interrupt.py",
                    include_bytes!("running_interrupt.py"),
                )
                .and_then(|()| {
                    proof.files.push((
                        root.join("ComfyUI/custom_nodes/deas_running_interrupt.py"),
                        Sha256::digest(include_bytes!("running_interrupt.py")).into(),
                    ));
                    proof.validate()
                });
                match installed {
                    Ok(()) => Some(proof),
                    Err(error) => {
                        log(&format!(
                            "WARN backend.scoped-interrupt: adapter install or revalidation failed: {error}; Stop cannot interrupt a running job on this backend source"
                        ));
                        None
                    }
                }
            }
            Err(error) => {
                log(&format!(
                    "WARN backend.scoped-interrupt: source check failed: {error}; Stop cannot interrupt a running job on this backend source"
                ));
                None
            }
        };
        // Split deployment (PLAN B-17b): the LAN listen address and pairing token live in the
        // environment settings; absent keeps the private loopback default.
        let split = crate::settings::read(root)?;
        let listen = split
            .listen
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| "127.0.0.1".to_owned());
        let mut pair_token = split
            .pair_token
            .as_deref()
            .filter(|t| !t.trim().is_empty())
            .map(crate::split::typed_code);
        // Settings write a code when the LAN is allowed; a file edited by hand may lack it.
        if lan && pair_token.is_none() {
            let token = crate::split::new_code();
            pair_token = Some(token.clone());
            let mut updated = split.clone();
            updated.pair_token = Some(token);
            let _ = crate::settings::write(root, updated);
        }
        let mut command = Command::new(root.join(VENV_PYTHON));
        command.arg("-u");
        #[cfg(windows)]
        command.args(["-c", WINDOWS_BOOTSTRAP]);
        command.args(["main.py", "--listen"]);
        // DEAS itself always talks to its backend on the loopback address.
        command.arg(match listen.as_str() {
            "127.0.0.1" | "0.0.0.0" => listen.clone(),
            "::" => "0.0.0.0,::".to_owned(),
            _ => format!("127.0.0.1,{listen}"),
        });
        command.args([
            "--port",
            &port.to_string(),
            "--disable-auto-launch",
            // ComfyUI's default origin middleware answers the Comfy tab's cross-site iframe navigation with 403; CORS mode
            // replaces it and refuses nothing. `origin_guard.py` does the refusing instead (PLAN B-15).
            "--enable-cors-header",
            "tauri://localhost",
            // aiohttp refuses any request body above this (413) before `/upload/image` runs, and the
            // native reference upload law allows 512 MiB videos (jobs::upload_input, issue #92). It sits
            // before the settings/startup args, so an explicit `--max-upload-size` there still wins.
            "--max-upload-size",
            &crate::jobs::BACKEND_UPLOAD_CEILING_MIB.to_string(),
        ]);
        match approved.plan.request.backend {
            Backend::Cpu => {
                command.arg("--cpu");
            }
            Backend::Nvidia => {
                // A numeric --cuda-device makes ComfyUI's main.py rewrite CUDA_VISIBLE_DEVICES
                // to that index (CUDA enumeration order, not nvidia-smi order), which would
                // break the UUID pin on multi-GPU hosts. "all" leaves our pin intact: only
                // the planned card is visible, as device 0.
                command.args(["--cuda-device", "all"]);
            }
            // ROCm Torch is detected by ComfyUI itself; the device pin is HIP_VISIBLE_DEVICES=0
            // below (a numeric --cuda-device would rewrite it). No extra argument.
            Backend::Amd => {}
            Backend::Intel => return Err("Unsupported backend".into()),
        }
        let (folder_args, model_roots) = crate::settings::backend_configuration(root)?;
        // Snapshot the exact argv, not settings that can change while this child runs.
        let output_root = folder_args
            .windows(2)
            .find(|pair| pair[0] == "--output-directory")
            .map(|pair| PathBuf::from(&pair[1]))
            .unwrap_or_else(|| root.join("ComfyUI/output"));
        let temp_root = folder_args
            .windows(2)
            .find(|pair| pair[0] == "--temp-directory")
            .map(|pair| PathBuf::from(&pair[1]))
            .unwrap_or_else(|| root.join("ComfyUI/temp"));
        // The input root joins the snapshot: LoadImage/LoadVideo resolve input-folder
        // names against exactly this argv value, and the door-side i2i canvas law
        // (jobs::check_input_canvas) reads placed files from it.
        let input_root = folder_args
            .windows(2)
            .find(|pair| pair[0] == "--input-directory")
            .map(|pair| PathBuf::from(&pair[1]))
            .unwrap_or_else(|| root.join("ComfyUI/input"));
        command.args(folder_args);
        command.args(crate::startup::args(root, Some(&approved.plan))?);
        command.env_clear().envs(crate::backend::python_child_env());
        #[cfg(windows)]
        {
            // Python refuses to start without SYSTEMROOT; System32 supplies only OS DLLs.
            let system_root = std::env::var_os("SYSTEMROOT").unwrap_or_default();
            let mut path = vec![Path::new(&system_root).join("System32")];
            if approved.plan.request.options.ffmpeg {
                path.push(root.join("venv").join("Scripts"));
            }
            path.extend(crate::managed_tools::backend_path(root));
            command.env(
                "PATH",
                std::env::join_paths(path).map_err(|_| "FFmpeg path invalid".to_string())?,
            );
            // SYSTEMDRIVE: the driver's NGX runtime builds its paths from it; without it every
            // RTX VSR/frame-generation effect fails NvVFX_Load with code -12.
            for name in ["SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC"] {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
            if let Some(bundle) = crate::install::certifi_bundle(root) {
                command.env("SSL_CERT_FILE", bundle);
            }
        }
        #[cfg(not(windows))]
        command.env(
            "PATH",
            if approved.plan.request.options.ffmpeg {
                format!("/usr/bin:/bin:{}", root.join("venv").join("bin").display())
            } else {
                "/usr/bin:/bin".to_string()
            },
        );
        if let Some(proof) = &interrupt_source {
            command.env("DEAS_RUNNING_INTERRUPT_TOKEN", &proof.token);
        }
        if let Some(token) = &pair_token {
            command.env("DEAS_PAIR_TOKEN", token);
        }
        for (name, folder) in [
            ("HOME", "home"),
            ("USERPROFILE", "home"),
            ("XDG_CACHE_HOME", "cache"),
            ("LOCALAPPDATA", "cache"),
            ("XDG_CONFIG_HOME", "config"),
            ("APPDATA", "config"),
            ("TMPDIR", "tmp"),
            ("TMP", "tmp"),
            ("TEMP", "tmp"),
        ] {
            command.env(name, root.join(folder));
        }
        if let Some(hardware) = &approved.plan.hardware {
            match approved.plan.request.backend {
                // shortcut: ROCm has no CUDA-style UUID pin; HIP_VISIBLE_DEVICES=0 is
                // correct on the single-GPU hosts DEAS admits (multi-GPU is a PLAN.md item).
                crate::install::Backend::Amd => {
                    command.env("HIP_VISIBLE_DEVICES", "0");
                    if cfg!(windows) {
                        if let Err(error) =
                            std::fs::create_dir_all(root.join("cache").join("tunableop"))
                        {
                            log(&format!("Cannot create cache/tunableop: {error}"));
                        }
                        command.envs(crate::amd::windows_launch_env(
                            root,
                            &hardware.compute_capability,
                        ));
                    }
                }
                _ => {
                    command.env("CUDA_VISIBLE_DEVICES", &hardware.uuid);
                }
            }
        }
        command
            .current_dir(root.join("ComfyUI"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.stdin(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(crate::win::CREATE_NO_WINDOW);
        }
        if interrupt_source
            .as_ref()
            .is_some_and(|proof| proof.validate().is_err())
        {
            interrupt_source = None;
            command.env_remove("DEAS_RUNNING_INTERRUPT_TOKEN");
        }
        // One reservation, one spawn. A bind race fails ownership/readiness; never retry/adopt.
        drop(listener);
        let mut child = command.spawn().map_err(|e| {
            inner.status = Status {
                state: "failed".into(),
                error: Some(format!("Owned backend spawn failed: {e}")),
                ..Status::default()
            };
            inner.status.error.clone().unwrap()
        })?;
        // Own memory-limited cgroup before Python imports ComfyUI's memory module (which reads it).
        #[cfg(target_os = "linux")]
        log(&crate::backend_scope::isolate(child.id(), port));
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            let job = crate::win::Job::new()
                .and_then(|job| job.assign(child.as_raw_handle()).map(|_| job));
            match job {
                Ok(job) => inner.job = Some(job),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    inner.status = Status {
                        state: "failed".into(),
                        error: Some(error.clone()),
                        ..Status::default()
                    };
                    return Err(error);
                }
            }
        }
        inner.interrupt_source = interrupt_source;
        inner.environment_lock = Some(environment_lock);
        inner.serial += 1;
        let serial = inner.serial;
        inner.port = port;
        inner.status = Status {
            state: "starting".into(),
            output_root: Some(output_root),
            temp_root: Some(temp_root),
            input_root: Some(input_root),
            model_roots,
            ..Status::default()
        };
        log(&format!(
            "Starting owned backend on {listen}:{port}; API readiness only"
        ));
        let stdout = child.stdout.take().ok_or("Missing owned stdout")?;
        let stderr = child.stderr.take().ok_or("Missing owned stderr")?;
        inner.child = Some(child);
        let initial = inner.status.clone();
        drop(inner);
        capture(stdout, self.inner.clone(), serial);
        capture(stderr, self.inner.clone(), serial);
        let state = self.inner.clone();
        // How this machine looks from the network, to prove that the code is asked for there.
        let outside = lan
            .then(|| match listen.as_str() {
                "0.0.0.0" | "::" => crate::split::lan_ip(),
                own => Some(own.to_owned()),
            })
            .flatten()
            .and_then(|ip| ip.parse::<std::net::IpAddr>().ok())
            .filter(|ip| !ip.is_loopback())
            .map(|ip| format!("http://{}/", std::net::SocketAddr::new(ip, port)));
        std::thread::spawn(move || supervise(state, serial, port, timeout, outside));
        if lan {
            let state = self.inner.clone();
            crate::split::announce(port, move || {
                let guard = locked(&state);
                guard.serial == serial && guard.child.is_some()
            });
        }
        #[cfg(target_os = "linux")]
        {
            let state = self.inner.clone();
            std::thread::spawn(move || pressure_watchdog(state, serial, port));
        }
        Ok(initial)
    }
    pub fn status(&self) -> Status {
        let mut inner = locked(&self.inner);
        if let Some(child) = &inner.child {
            match exited(child) {
                Ok(true) => fail(&mut inner, "Owned backend exited".into()),
                Err(error) => fail(&mut inner, error),
                Ok(false) => {
                    if inner.status.state == "running"
                        && !owns_listener(&inner, inner.port).unwrap_or(false)
                    {
                        fail(
                            &mut inner,
                            "Owned backend lost its loopback listener".into(),
                        );
                    }
                }
            }
        }
        inner.status.clone()
    }
    /// Revalidate exact owned listener and lifecycle, without adopting an endpoint.
    pub(crate) fn cancellation_owner(
        &self,
    ) -> impl Fn(&reqwest::Url) -> Result<u64, String> + Send + Sync + 'static {
        let inner = self.inner.clone();
        move |base| {
            let inner = locked(&inner);
            let valid = inner.status.state == "running"
                && inner
                    .child
                    .as_ref()
                    .is_some_and(|child| exited(child) == Ok(false))
                && owns_listener(&inner, inner.port).unwrap_or(false)
                && inner
                    .status
                    .endpoint
                    .as_deref()
                    .and_then(|s| reqwest::Url::parse(s).ok())
                    .as_ref()
                    == Some(base)
                && base.scheme() == "http"
                && base.host_str() == Some("127.0.0.1")
                && base.path() == "/"
                && base.username().is_empty()
                && base.password().is_none()
                && base.query().is_none()
                && base.fragment().is_none();
            if valid {
                Ok(inner.serial)
            } else {
                Err("Pending cancellation requires the exact running owned loopback backend".into())
            }
        }
    }

    /// For a job sent to `base`: tells later whether the owned process that took it has ended.
    /// `None` when `base` is not the running owned backend; nothing is claimed about others. The
    /// process is matched by its launch, not its port, which a later one may get again.
    pub(crate) fn run_watch(&self) -> crate::jobs::OwnedRun {
        let owner = self.cancellation_owner();
        let inner = self.inner.clone();
        Arc::new(move |base| {
            let serial = owner(base).ok()?;
            let inner = inner.clone();
            Some(Arc::new(move || {
                let inner = locked(&inner);
                inner.serial != serial
                    || inner
                        .child
                        .as_ref()
                        .is_none_or(|child| exited(child) == Ok(true))
            }))
        })
    }

    /// Who may take a waiting job back: the running owned backend, or the paired machine the job was sent to.
    pub(crate) fn pending_owner(
        &self,
    ) -> impl Fn(&reqwest::Url) -> Result<u64, String> + Send + Sync + 'static {
        let owned = self.cancellation_owner();
        move |base| match crate::split_tunnel::epoch(base) {
            Some(epoch) => Ok(epoch),
            None => owned(base),
        }
    }

    pub(crate) fn interruption_owner(
        &self,
    ) -> impl Fn(&reqwest::Url) -> Result<(u64, String), String> + Send + Sync + 'static {
        let owner = self.cancellation_owner();
        let inner = self.inner.clone();
        move |base| {
            // The tunnel adds the pairing code, which the other machine accepts in place of its launch secret.
            if let Some(epoch) = crate::split_tunnel::epoch(base) {
                return Ok((epoch, String::new()));
            }
            let epoch = owner(base)?;
            let inner = locked(&inner);
            if inner.serial != epoch {
                return Err("Owned backend lifecycle changed".into());
            }
            let proof = inner
                .interrupt_source
                .as_ref()
                .ok_or("Scoped interruption is unsupported by this launched backend source; see the backend.scoped-interrupt entry in the start Logs")?;
            proof
                .validate()
                .map_err(|_| "Scoped interruption source changed or unavailable")?;
            Ok((epoch, proof.token.clone()))
        }
    }

    pub fn stop(&self) -> Status {
        let mut inner = locked(&self.inner);
        inner.serial += 1;
        terminate(&mut inner, STOP_GRACE);
        inner.status.state = "stopped".into();
        inner.status.error = None;
        crate::forget_object_info(None);
        inner.status.clone()
    }
}
impl Drop for Lifecycle {
    fn drop(&mut self) {
        self.stop();
    }
}
/// Reads one log segment ending at `\n` or `\r` (progress bars redraw with `\r` only, so a
/// newline-only split showed a sampler's `1/4 … 3/4` steps only as the final `4/4`).
pub(crate) fn read_log_segment<R: std::io::BufRead>(
    reader: &mut R,
    line: &mut Vec<u8>,
) -> std::io::Result<usize> {
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok(line.len());
        }
        let room = (MAX_LOG_LINE as usize).saturating_sub(line.len());
        let end = buffer.iter().position(|b| matches!(b, b'\n' | b'\r'));
        let take = end.map_or(buffer.len(), |i| i + 1).min(room);
        line.extend_from_slice(&buffer[..take]);
        reader.consume(take);
        if end.is_some_and(|i| i < room) || line.len() >= MAX_LOG_LINE as usize {
            return Ok(line.len());
        }
    }
}
/// Condenses known-harmless optional-node import tracebacks into one line. ComfyUI-KJNodes logs a
/// full traceback on every start where `triton` is absent (stock Windows) for its optional
/// Patch Triton VAE node; users read it as a failed backend. Anything else passes unchanged, and an
/// unexpected end of the held block is flushed verbatim.
#[derive(Default)]
pub(crate) struct LogCondenser {
    held: Vec<String>,
}
const KJNODES_TRITON_START: &str = "KJNodes: PatchTritonVAE node could not be imported";
const KJNODES_TRITON_END: &str = "ImportError: PatchTritonVAE requires triton";
pub(crate) const KJNODES_TRITON_SUMMARY: &str = "INFO: KJNodes: optional Patch Triton VAE node unavailable because triton is not installed; all other KJNodes nodes load normally (traceback condensed by DEAS)";
impl LogCondenser {
    pub(crate) fn feed(&mut self, line: String) -> Vec<String> {
        if self.held.is_empty() {
            if line.contains(KJNODES_TRITON_START) {
                self.held.push(line);
                return vec![];
            }
            return vec![line];
        }
        if line.starts_with(KJNODES_TRITON_END) {
            self.held.clear();
            return vec![KJNODES_TRITON_SUMMARY.into()];
        }
        let traceback_line = line.starts_with(' ')
            || line.starts_with('\t')
            || line.starts_with("Traceback (most recent call last)")
            || line.starts_with("The above exception was the direct cause")
            || line.starts_with("During handling of the above exception")
            || line == "ModuleNotFoundError: No module named 'triton'"
            || line.starts_with("ModuleNotFoundError: No module named 'triton.");
        self.held.push(line);
        if !traceback_line || self.held.len() > 80 {
            return std::mem::take(&mut self.held);
        }
        vec![]
    }
    pub(crate) fn finish(&mut self) -> Vec<String> {
        std::mem::take(&mut self.held)
    }
}
fn capture<R: std::io::Read + Send + 'static>(reader: R, inner: Arc<Mutex<Inner>>, serial: u64) {
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(reader);
        let mut line = Vec::new();
        let mut condenser = LogCondenser::default();
        loop {
            line.clear();
            match read_log_segment(&mut reader, &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            // Drain during stop too: cleanup can fill stdout while holding the lifecycle lock.
            if let Ok(guard) = inner.try_lock() {
                if guard.serial != serial {
                    break;
                }
            }
            let text = clean_log_line(&line);
            if !text.is_empty() {
                for text in condenser.feed(text) {
                    crate::logs::push(crate::logs::Source::Comfyui, &text);
                }
            }
        }
        for text in condenser.finish() {
            crate::logs::push(crate::logs::Source::Comfyui, &text);
        }
    });
}
/// The runtime word of the guard file's `ramWatchdog` (Backend → Memory). `true` is the shipped
/// posture (the watchdog below runs on its own); the settings bridge mirrors every landed guard
/// write into it and `agent_api::init_free_on_render` seeds it at boot, so a switch takes effect
/// on the next 2 s tick without restarting the backend.
pub(crate) static RAM_WATCHDOG: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);
/// Memory-pressure watchdog (owner decision 2026-12-16): while this backend runs, sample PSI and
/// available RAM every 2 s; under pressure ask the backend's DEAS route to release the RAM copies of
/// models the running prompt does not use (`ram_reserve.py`, never the running models). At most one
/// request per 15 s; an absent route (older adapter) answers 404 and is logged once.
#[cfg(target_os = "linux")]
fn pressure_watchdog(inner: Arc<Mutex<Inner>>, serial: u64, port: u16) {
    use crate::backend_scope::{mem_available, mem_total, psi_some_avg10, watchdog_target};
    let Some(total) = fs::read_to_string("/proc/meminfo")
        .ok()
        .as_deref()
        .and_then(mem_total)
    else {
        return;
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
    else {
        return;
    };
    let url = format!("http://127.0.0.1:{port}/api/deas/ram/release");
    let mut last: Option<Instant> = None;
    let mut route_missing = false;
    loop {
        std::thread::sleep(Duration::from_secs(2));
        {
            let g = locked(&inner);
            if g.serial != serial || g.child.is_none() {
                return;
            }
            if g.status.state != "running" {
                continue;
            }
        }
        if route_missing
            || !RAM_WATCHDOG.load(std::sync::atomic::Ordering::Relaxed)
            || last.is_some_and(|t| t.elapsed() < Duration::from_secs(15))
        {
            continue;
        }
        let available = fs::read_to_string("/proc/meminfo")
            .ok()
            .as_deref()
            .and_then(mem_available);
        let psi = fs::read_to_string("/proc/pressure/memory")
            .ok()
            .as_deref()
            .and_then(psi_some_avg10)
            .unwrap_or(0.0);
        let Some(target) = available.and_then(|a| watchdog_target(total, a, psi)) else {
            continue;
        };
        last = Some(Instant::now());
        let response = runtime.block_on(async {
            let r = client
                .post(&url)
                .json(&serde_json::json!({ "target_available": target }))
                .send()
                .await?;
            let status = r.status();
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            Ok::<_, reqwest::Error>((status, body))
        });
        match response {
            Ok((status, _)) if status == reqwest::StatusCode::NOT_FOUND => {
                route_missing = true;
                log("INFO: backend operation=ram-watchdog outcome=unsupported (restart the backend once to install the DEAS RAM adapter)");
            }
            Ok((status, body)) => {
                log(&format!(
                    "WARN: backend operation=ram-watchdog trigger psi_some_avg10={psi:.1} available_mib={} status={status} freed_mib={} available_after_mib={}",
                    available.unwrap_or(0) >> 20,
                    body["freed"].as_u64().unwrap_or(0) >> 20,
                    body["available"].as_u64().unwrap_or(0) >> 20
                ));
            }
            Err(error) => log(&format!(
                "WARN: backend operation=ram-watchdog outcome=request-failed: {error}"
            )),
        }
    }
}
/// Whether the running backend refuses other websites: a foreign Origin (cross-site requests) and
/// a foreign Host (DNS rebinding) must both answer 403. `Err` is a transport failure, worth a retry.
async fn refuses_websites(
    client: &reqwest::Client,
    base: &reqwest::Url,
    outside: Option<&str>,
) -> Result<bool, String> {
    use reqwest::header::{HOST, ORIGIN};
    // Probe "/", not /api/system_stats: the guard exempts the health poll from the Origin
    // check, so a foreign Origin there correctly answers 200 and the guard looks unloaded.
    let url = base.join("").map_err(|e| e.to_string())?;
    for (name, value) in [
        (ORIGIN, "https://website.invalid"),
        (HOST, "website.invalid"),
    ] {
        let reply = client
            .get(url.clone())
            .header(name, value)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if reply.status() != reqwest::StatusCode::FORBIDDEN {
            return Ok(false);
        }
    }
    // Open to the network: a request that does not come from this machine's loopback address needs the code.
    let Some(outside) = outside else {
        return Ok(true);
    };
    let bare = client
        .get(outside)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    Ok(bare.status() == reqwest::StatusCode::UNAUTHORIZED)
}

fn supervise(
    inner: Arc<Mutex<Inner>>,
    serial: u64,
    port: u16,
    timeout: Duration,
    outside: Option<String>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let mut g = locked(&inner);
            if g.serial == serial {
                fail(&mut g, error.to_string());
            }
            return;
        }
    };
    let started = Instant::now();
    let deadline = started + timeout;
    let base =
        reqwest::Url::parse(&format!("http://127.0.0.1:{port}/")).expect("constant loopback URL");
    let client = match reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_millis(500))
        .timeout(crate::LOCAL_DISCOVERY_TIMEOUT)
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            let mut g = locked(&inner);
            if g.serial == serial {
                fail(&mut g, error.to_string());
            }
            return;
        }
    };
    let mut last_error = "Owned listener not ready".to_string();
    let mut attempts = 0u32;
    loop {
        {
            let mut guard = locked(&inner);
            if guard.serial != serial || guard.child.is_none() {
                return;
            }
            let child = guard.child.as_ref().unwrap();
            match exited(child) {
                Ok(false) => {}
                Ok(true) => {
                    fail(&mut guard, "Owned backend exited before readiness".into());
                    return;
                }
                Err(error) => {
                    fail(&mut guard, error);
                    return;
                }
            }
            if Instant::now() >= deadline {
                fail(
                    &mut guard,
                    format!("Backend readiness timed out after {} ms ({attempts} API attempts): {last_error}", started.elapsed().as_millis()),
                );
                return;
            }
            if !owns_listener(&guard, port).unwrap_or(false) {
                if port_has_listener(port) && !owns_listener(&guard, port).unwrap_or(false) {
                    fail(
                        &mut guard,
                        "Startup collision: foreign listener owns the chosen port".into(),
                    );
                    return;
                }
                drop(guard);
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        }
        attempts += 1;
        if attempts == 1 {
            log(&format!(
                "INFO: backend operation=readiness port={port} listener_ready_ms={} response_timeout_ms={} startup_deadline_ms={}",
                started.elapsed().as_millis(), crate::LOCAL_DISCOVERY_TIMEOUT.as_millis(), timeout.as_millis()
            ));
        }
        let mut stage = "object_info";
        let mut stage_started = Instant::now();
        let result = runtime
            .block_on(async {
                tokio::time::timeout(deadline.saturating_duration_since(Instant::now()), async {
                    let nodes = crate::get_object_info_for_backend_start(&client, &base).await?;
                    stage = "system_stats";
                    stage_started = Instant::now();
                    let stats = crate::get_json(&client, &base, stage, false)
                        .await?
                        .ok_or("Missing system_stats")?;
                    stage = "snapshot_validation";
                    stage_started = Instant::now();
                    crate::parse_snapshot(&base, &nodes, &stats, None)?;
                    stage = "origin_guard";
                    stage_started = Instant::now();
                    refuses_websites(&client, &base, outside.as_deref()).await
                })
                .await
            })
            .unwrap_or_else(|_| {
                Err(format!(
                    "Overall readiness deadline reached at {stage} after {} ms; last probe: {last_error}",
                    stage_started.elapsed().as_millis()
                ))
            });
        let mut guard = locked(&inner);
        if guard.serial != serial || guard.child.is_none() {
            return;
        }
        let child = guard.child.as_ref().unwrap();
        if exited(child).unwrap_or(true) {
            fail(&mut guard, "Owned backend exited during API probe".into());
            return;
        }
        if result == Ok(false) {
            fail(
                &mut guard,
                "Backend stopped: it accepts requests from other websites because the DEAS request guard (custom_nodes/deas_origin_guard.py) did not load. Look for its import error in the log above"
                    .into(),
            );
            return;
        }
        if result.is_ok()
            && Instant::now() < deadline
            && owns_listener(&guard, port).unwrap_or(false)
        {
            guard.status.state = "running".into();
            guard.status.endpoint = Some(base.to_string());
            crate::monitoring::set_backend_endpoint(Some(base.to_string()));
            log(&format!(
                "INFO: backend operation=readiness port={port} elapsed_ms={} attempts={attempts}: Owned ComfyUI API responded; generation/model readiness remains unverified",
                started.elapsed().as_millis()
            ));
            // Liveness only; the UI polls once a second too, so 100 ms would be 10x wasted /proc scans.
            drop(guard);
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let mut g = locked(&inner);
                if g.serial != serial || g.child.is_none() {
                    return;
                }
                if exited(g.child.as_ref().unwrap()).unwrap_or(true) {
                    fail(&mut g, "Owned backend exited".into());
                    return;
                }
                if !owns_listener(&g, port).unwrap_or(false) {
                    fail(&mut g, "Owned backend lost its loopback listener".into());
                    return;
                }
            }
        }
        if let Err(error) = result {
            if Instant::now() >= deadline {
                fail(&mut guard, format!("Backend readiness timed out after {} ms ({attempts} API attempts): {error}", started.elapsed().as_millis()));
                return;
            }
            if attempts == 1 && !error.starts_with("BACKEND_") {
                log(&format!(
                    "WARN: backend operation=readiness port={port} stage={stage} elapsed_ms={}: {error}; retrying",
                    stage_started.elapsed().as_millis()
                ));
            }
            last_error = format!(
                "{stage} after {} ms: {error}",
                stage_started.elapsed().as_millis()
            );
        }
        drop(guard);
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "backend_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
mod lying_sigma_install_tests {
    use super::*;
    #[test]
    fn bundled_adapter_is_installed_and_refreshed_without_package_setup() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("ComfyUI")).unwrap();
        install_lying_sigma(root.path());
        let path = root.path().join("ComfyUI/custom_nodes/deas_lying_sigma.py");
        assert_eq!(fs::read(&path).unwrap(), include_bytes!("lying_sigma.py"));
        fs::write(&path, "previous DEAS adapter").unwrap();
        install_lying_sigma(root.path());
        assert_eq!(fs::read(&path).unwrap(), include_bytes!("lying_sigma.py"));
        assert!(!root.path().join("venv").exists());
        assert!(!root.path().join("deas-plan.json").exists());
    }
    #[test]
    fn failed_optional_adapter_install_is_logged_and_does_not_remove_a_directory() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("ComfyUI/custom_nodes/deas_lying_sigma.py");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("keep.txt"), "user data").unwrap();
        install_lying_sigma(root.path());
        assert_eq!(
            fs::read_to_string(path.join("keep.txt")).unwrap(),
            "user data"
        );
        assert!(crate::logs::native_logs(0)
            .iter()
            .any(|e| e.text.contains("WARN backend.lying-sigma install:")));
    }
}

#[tauri::command]
pub fn native_backend_start(
    engine: tauri::State<'_, crate::install::Engine>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<Status, String> {
    let _guard = operations.enter()?;
    engine.backend_start()
}
#[derive(Serialize)]
pub struct DependencyCheck {
    pub id: &'static str,
    pub ok: bool,
}
#[tauri::command]
pub async fn native_backend_status(
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<Status, String> {
    let backend = engine.backend.clone();
    tauri::async_runtime::spawn_blocking(move || backend.status())
        .await
        .map_err(|error| format!("Backend status worker failed: {error}"))
}
#[tauri::command]
pub fn native_backend_test(
    engine: tauri::State<'_, crate::install::Engine>,
) -> Vec<DependencyCheck> {
    engine.backend_test()
}
/// Quick Settings / Backend → Memory "Free RAM/VRAM now": ComfyUI's own "Unload Models" + "Free
/// model and node cache" in one call — `POST /free {"unload_models": true, "free_memory": true}` to
/// the running owned backend (the same wire as free-after-render). ComfyUI acknowledges at once and
/// frees when its queue is idle, so a render in flight finishes first. Refused while an agent-API
/// cycle owns the card (its own end legs free it) and when no backend is running.
#[tauri::command]
pub async fn native_free_memory(
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<(), String> {
    if let Some(refusal) = crate::resources::fence_wait("Free RAM/VRAM") {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("INFO: free-memory refused: {refusal}"),
        );
        return Err(refusal);
    }
    let status = engine.backend.status();
    let endpoint = match (status.state.as_str(), status.endpoint) {
        ("running", Some(endpoint)) => endpoint,
        (state, _) => {
            return Err(format!(
                "No backend is running (state '{state}'); start it first."
            ))
        }
    };
    let base = reqwest::Url::parse(&endpoint)
        .map_err(|_| format!("backend endpoint '{endpoint}' is not a URL"))?;
    match crate::jobs::free_render_backend(base).await {
        Ok(()) => {
            crate::logs::push(
                crate::logs::Source::Deas,
                "INFO: free-memory: models unloaded and caches freed on request (ComfyUI /free; a running render finishes first)",
            );
            Ok(())
        }
        Err(problem) => {
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("WARN: free-memory failed: {problem}"),
            );
            Err(problem)
        }
    }
}
#[tauri::command]
pub fn native_backend_stop(engine: tauri::State<'_, crate::install::Engine>) -> Status {
    engine.backend.stop()
}
/// Read-only snapshot for the Backend tab selector: every visible NVIDIA GPU plus the card the
/// installed environment is currently pointed at.
#[tauri::command]
pub async fn native_backend_gpus(
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<crate::install::BackendGpus, String> {
    let engine = (*engine).clone();
    tauri::async_runtime::spawn_blocking(move || engine.backend_gpus())
        .await
        .map_err(|error| format!("GPU enumeration worker failed: {error}"))?
}
/// Point the installed NVIDIA environment at another visible GPU (backend must be stopped).
#[tauri::command]
pub async fn native_backend_set_gpu(
    uuid: String,
    engine: tauri::State<'_, crate::install::Engine>,
    app: tauri::AppHandle,
) -> Result<crate::install::Gpu, String> {
    let engine = (*engine).clone();
    // The folder guard must not cross the await; take it inside the worker like native_settings_move does.
    tauri::async_runtime::spawn_blocking(move || {
        let operations = app.state::<crate::FolderOperations>();
        let _guard = operations.enter()?;
        engine.backend_set_gpu(&uuid)
    })
    .await
    .map_err(|error| format!("GPU selection worker failed: {error}"))?
}
