//! Opt-in isolated audio runtimes; discovery never imports Torch or loads a model.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};
const MODEL: &str = "mbr-win10-sink8.ckpt";
const REVISION: &str = "d9642ed592120dca935ebb783c77f2faa1e6c32b";
const SOURCE_REVISION: &str = "cc43c280518ee5ebab7826d8efe3b5a342df8857";
const MODEL_SHA: &str = "7afe79947745faf8cddd650afc822aa7c387882047e65fe65f136f539365a656";
const SOURCES: &[(&str, &str)] = &[
    (
        "main.py",
        "49cf17862ca45e3089ea66b915b6d9d7488550a80c3bd9b3e81e7889e15e6a86",
    ),
    (
        "model.py",
        "391f188e8f071aeeabd33d5881b8a955091d49488066811ee4ab434f8e09d7e3",
    ),
    (
        "modules.py",
        "5aecf4732ebceb204684b0162a5bdecb79876b48ab8cc221d92932503cc696c6",
    ),
    (
        "flex_attention_utils.py",
        "ac7a3f54c790eb24bc2c1baf4efd953f22393d119eaa81cddc9096895cccb875",
    ),
    (
        "LICENSE",
        "5e2d5d73d953223454aeaa2c819edc8c95b4082caad92186ca81dac22f5b7f4e",
    ),
];
#[cfg(not(windows))]
const REQUIREMENTS: &str = include_str!("audio_runtime_requirements.txt");
#[cfg(windows)]
const REQUIREMENTS: &str = include_str!("audio_runtime_requirements_windows.txt");
#[cfg(not(windows))]
const GPU_REQUIREMENTS: &str = include_str!("audio_gpu_requirements.txt");
// DEAS's own launcher for the CPU Stems CLI: torchaudio 2.10+ reads and writes through TorchCodec (shared
// FFmpeg libraries), which the isolated CPU runtime neither ships nor has a checked Windows wheel for.
// soundfile is already in the CPU lock and carries libsndfile, so the two I/O calls go through it.
const IO_SHIM: &str = include_str!("audio_io_shim.py");
// The Windows provisioner is a no-op until a checked GPU profile exists there.
#[cfg_attr(windows, allow(dead_code))]
const GPU_BOOTSTRAP: &str = include_str!("audio_gpu_bootstrap.py");
fn receipt(mode: &str) -> String {
    if mode == "deep" {
        return "deep-filter=0.5.6".into();
    }
    format!(
        "smule-windowed-roformer={SOURCE_REVISION};model={REVISION}:{MODEL_SHA};requirements={:x}",
        Sha256::digest(REQUIREMENTS.as_bytes())
    )
}
static CANCEL: AtomicBool = AtomicBool::new(false);
static INSTALLING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
static STATUS: Mutex<Status> = Mutex::new(Status {
    running: false,
    mode: String::new(),
    stage: String::new(),
    downloaded: 0,
    total: 0,
});
#[derive(Clone, Serialize)]
pub struct Status {
    running: bool,
    mode: String,
    stage: String,
    downloaded: u64,
    total: u64,
}
fn status(mode: &str, stage: &str, downloaded: u64, total: u64) {
    if let Ok(mut s) = STATUS.lock() {
        if s.mode != mode || s.stage != stage {
            crate::logs::push(
                crate::logs::Source::Deas,
                &format!("INFO: audio-enhance operation=install mode={mode} stage={stage}"),
            );
        }
        *s = Status {
            running: stage != "completed" && stage != "failed" && stage != "cancelled",
            mode: mode.into(),
            stage: stage.into(),
            downloaded,
            total,
        };
    }
}
pub(crate) fn root() -> PathBuf {
    if let Some(path) = std::env::var_os("DEAS_AUDIO_RUNTIME_DIR") {
        return PathBuf::from(path);
    }
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    base.unwrap_or_default().join("deas/audio-runtime")
}
fn deep_asset() -> Result<(&'static str, &'static str), String> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Ok((
            "deep-filter-0.5.6-x86_64-unknown-linux-musl",
            "70775e251eee44c0f2451a1e833326cf8bcbbe304d3e7cd12851e6fce72ef7da",
        ))
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Ok((
            "deep-filter-0.5.6-x86_64-pc-windows-msvc.exe",
            "75e11fa16445f560cb6b021521ddb89e89270d13b83089705d98776f58fd7915",
        ))
    } else {
        Err("AUDIO_PLATFORM: Audio runtimes support x86_64 Linux and Windows".into())
    }
}
fn runtime_dir(mode: &str) -> PathBuf {
    root().join(if mode == "stems" { "smule-stems" } else { mode })
}
fn snapshot(dir: &Path) -> PathBuf {
    dir.join("smule")
}
fn io_shim(dir: &Path) -> PathBuf {
    dir.join("audio-io-shim.py")
}
/// Written on launch too, so a runtime installed by an older DEAS gets it without a reinstall.
fn ensure_io_shim(dir: &Path) {
    let path = io_shim(dir);
    if fs::read_to_string(&path).is_ok_and(|text| text == IO_SHIM) {
        return;
    }
    if let Err(error) = fs::write(&path, IO_SHIM) {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!(
                "WARN: audio-enhance operation=stems stage=io-shim outcome=failed reason={error}"
            ),
        );
    }
}
fn python(dir: &Path) -> PathBuf {
    dir.join(if cfg!(windows) {
        "venv/Scripts/python.exe"
    } else {
        "venv/bin/python"
    })
}
/// GPU bindings are optional: installed only when an owned DEAS environment with CUDA
/// Torch existed at install time. `DEAS_AUDIO_GPU_PYTHON` is an operator-trusted
/// acceptance override at the same level as `DEAS_AUDIO_RUNTIME_DIR`, never frontend input.
struct GpuBinding {
    python: PathBuf,
    abi: String,
    site: PathBuf,
}
fn gpu_binding() -> Option<GpuBinding> {
    let dir = runtime_dir("stems");
    let raw = fs::read_to_string(dir.join("gpu-bound.json")).ok()?;
    let bound: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let abi = bound["abi"].as_str()?;
    // Relative to the mode folder so publishing/renames cannot invalidate the binding.
    let rel = bound["siteRel"].as_str()?;
    let site = dir.join(rel);
    if abi.is_empty()
        || abi.chars().any(char::is_control)
        || rel.is_empty()
        || PathBuf::from(rel).is_absolute()
        || PathBuf::from(rel).components().count()
            != PathBuf::from(rel)
                .components()
                .filter(|c| matches!(c, std::path::Component::Normal(_)))
                .count()
        || !site.starts_with(&dir)
        || !safe_directory(&site)
        || !regular(&dir.join("gpu_bootstrap.py"))
        || !safe_directory(&dir.join("gpu-extras"))
    {
        return None;
    }
    let python = crate::resources::owned_venv_python().or_else(|| {
        std::env::var_os("DEAS_AUDIO_GPU_PYTHON")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && regular(p))
    })?;
    Some(GpuBinding {
        python,
        abi: abi.to_owned(),
        site,
    })
}
pub(crate) fn gpu_ready() -> bool {
    gpu_binding().is_some()
}
/// The additive GPU repair can run: Stems is installed CPU-only and an owned environment exists.
pub(crate) fn gpu_repairable() -> bool {
    cfg!(not(windows))
        && available("stems")
        && !gpu_ready()
        && crate::resources::owned_venv_python().is_some()
}
fn resolve_device(requested: Option<&str>) -> Result<(&'static str, Option<GpuBinding>), String> {
    match requested {
        None | Some("auto") => match gpu_binding() {
            Some(binding) => Ok(("cuda", Some(binding))),
            None => Ok(("cpu", None)),
        },
        Some("cpu") => Ok(("cpu", None)),
        Some("cuda") => gpu_binding()
            .map(|binding| ("cuda", Some(binding)))
            .ok_or("AUDIO_DEVICE: CUDA requires stems installed alongside a compatible owned DEAS environment; select cpu or reinstall stems with that environment".into()),
        Some(_) => Err("AUDIO_DEVICE: Select auto, cpu or cuda".into()),
    }
}
fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
}
fn safe_directory(path: &Path) -> bool {
    path.is_absolute()
        && fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}
pub(crate) fn available(mode: &str) -> bool {
    let dir = runtime_dir(mode);
    let installed = fs::read_to_string(dir.join("installed.txt")).unwrap_or_default();
    // Retain already installed native DeepFilterNet; its binary is verified before inference.
    let compatible = installed == receipt(mode)
        || (mode == "deep" && installed.starts_with("deep-filter=0.5.6;"));
    if !safe_directory(&dir) || !compatible {
        return false;
    }
    match mode {
        "deep" => regular(&dir.join("deep-filter.exe")),
        "stems" => {
            python(&dir).is_file()
                && regular(&snapshot(&dir).join(MODEL))
                && SOURCES
                    .iter()
                    .all(|(name, _)| regular(&snapshot(&dir).join(name)))
        }
        _ => false,
    }
}
fn verify(path: &Path, expected: &str) -> Result<(), String> {
    if !regular(path) {
        return Err("AUDIO_INTEGRITY: Missing or unsafe runtime artifact".into());
    }
    let mut file = fs::File::open(path).map_err(|_| "AUDIO_INTEGRITY: Cannot read artifact")?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|_| "AUDIO_INTEGRITY: Cannot hash artifact")?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    if format!("{:x}", hash.finalize()) != expected {
        return Err(
            "AUDIO_INTEGRITY: Runtime/model checksum mismatch; reinstall explicitly".into(),
        );
    }
    Ok(())
}
fn check_cancel() -> Result<(), String> {
    if CANCEL.load(Ordering::Relaxed) {
        Err("AUDIO_CANCELLED: Installation cancelled".into())
    } else {
        Ok(())
    }
}
async fn download(mode: &str, url: &str, path: &Path, sha: &str, limit: u64) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(3600))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || attempt.url().scheme() != "https" {
                attempt.error("Audio artifact redirect refused")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "AUDIO_INSTALL: Cannot create download client")?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|_| "AUDIO_INSTALL: Download connection failed")?
        .error_for_status()
        .map_err(|_| "AUDIO_INSTALL: Download rejected")?;
    let total = response.content_length().unwrap_or(0);
    if total > limit {
        return Err("AUDIO_INSTALL: Artifact exceeds expected size".into());
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "AUDIO_INSTALL: Cannot create artifact")?;
    let mut size = 0;
    loop {
        check_cancel()?;
        let chunk = tokio::select! { result=response.chunk()=>result.map_err(|_|"AUDIO_INSTALL: Download interrupted")?, _=tokio::time::sleep(Duration::from_millis(200))=>{check_cancel()?; continue;} };
        let Some(chunk) = chunk else { break };
        size += chunk.len() as u64;
        if size > limit {
            return Err("AUDIO_INSTALL: Artifact exceeds expected size".into());
        }
        file.write_all(&chunk)
            .map_err(|_| "AUDIO_INSTALL: Cannot write artifact")?;
        status(mode, "downloading", size, total);
    }
    file.sync_all()
        .map_err(|_| "AUDIO_INSTALL: Cannot sync artifact")?;
    verify(path, sha)
}
struct OwnedCli {
    child: std::process::Child,
    #[cfg(windows)]
    job: crate::win::Job,
}
impl std::ops::Deref for OwnedCli {
    type Target = std::process::Child;
    fn deref(&self) -> &Self::Target {
        &self.child
    }
}
impl std::ops::DerefMut for OwnedCli {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.child
    }
}
impl Drop for OwnedCli {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        self.job.kill();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn run(mut command: Command, cancel: &AtomicBool) -> Result<(), String> {
    use std::process::Stdio;
    command
        .env("OMP_NUM_THREADS", "1")
        .env("MKL_NUM_THREADS", "1")
        .env("PYTHONNOUSERSITE", "1")
        .env("UV_CACHE_DIR", root().join("uv-cache"))
        .env("UV_PYTHON_INSTALL_DIR", root().join("python"));
    let named = tempfile::NamedTempFile::new_in(root())
        .map_err(|_| "AUDIO_RUNTIME: Cannot create diagnostics")?;
    let sink = named.as_file();
    // Separate open file description: reading must not move the child's shared write offset.
    let mut diagnostics = named
        .reopen()
        .map_err(|_| "AUDIO_RUNTIME: Cannot capture diagnostics")?;
    let mut pending = Vec::new();
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(
            sink.try_clone()
                .map_err(|_| "AUDIO_RUNTIME: Cannot capture diagnostics")?,
        ))
        .stderr(Stdio::from(
            sink.try_clone()
                .map_err(|_| "AUDIO_RUNTIME: Cannot capture diagnostics")?,
        ));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
        #[cfg(target_os = "linux")]
        unsafe {
            let parent = libc::getpid();
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::win::CREATE_NO_WINDOW);
    }
    #[cfg(windows)]
    let job = crate::win::Job::new()?;
    #[allow(unused_mut)] // Windows assignment failure must terminate the unowned child.
    let mut child = command.spawn().map_err(|_| {
        "AUDIO_RUNTIME: Cannot launch CLI; install uv on PATH for provisioning, then restart DEAS"
    })?;
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        if let Err(e) = job.assign(child.as_raw_handle()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    }
    #[allow(unused_mut)] // Windows waits for the process handle before Job cleanup.
    let mut child = OwnedCli {
        child,
        #[cfg(windows)]
        job,
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(3600);
    let result: Result<(), String> = loop {
        if cancel.load(Ordering::Relaxed) {
            break Err("AUDIO_CANCELLED: Audio operation cancelled".into());
        }
        if std::time::Instant::now() > deadline {
            break Err("AUDIO_RUNTIME: CLI exceeded one-hour deadline".into());
        }
        if diagnostics
            .metadata()
            .map_or(true, |m| m.len() > 1024 * 1024)
        {
            break Err("AUDIO_RUNTIME: CLI diagnostics exceeded 1 MiB".into());
        }
        #[cfg(unix)]
        {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            if unsafe {
                libc::waitid(
                    libc::P_PID,
                    child.id(),
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            } != 0
            {
                break Err("AUDIO_RUNTIME: Cannot monitor CLI".into());
            }
            if unsafe { info.si_pid() } != 0 {
                break if info.si_code == libc::CLD_EXITED && unsafe { info.si_status() } == 0 {
                    Ok(())
                } else {
                    Err("AUDIO_RUNTIME: CLI failed; verify runtime dependencies, input and available memory".into())
                };
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            match crate::win::exited(child.as_raw_handle()){Ok(true)=>break child.wait().map_err(|_|"AUDIO_RUNTIME: Cannot read CLI status".into()).and_then(|s|if s.success(){Ok(())}else{Err("AUDIO_RUNTIME: CLI failed; verify runtime dependencies, input and available memory".into())}),Err(_)=>break Err("AUDIO_RUNTIME: Cannot monitor CLI".into()),_=>()}
        }
        stream_cli(&mut diagnostics, &mut pending, false);
        std::thread::sleep(Duration::from_millis(30));
    };
    drop(child);
    stream_cli(&mut diagnostics, &mut pending, true);
    if let Err(error) = result {
        if error.starts_with("AUDIO_CANCELLED:") {
            return Err(error);
        }
        let size = diagnostics.metadata().map_or(0, |m| m.len());
        let _ = diagnostics.seek(SeekFrom::Start(size.saturating_sub(4096)));
        let mut text = String::new();
        let _ = diagnostics.take(4096).read_to_string(&mut text);
        let safe = sanitize_cli(&text);
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!(
                "ERROR: audio-enhance operation=cli stage={} reason={safe}",
                native_audio_enhance_install_status().stage
            ),
        );
        return Err(format!("{error}: {safe}"));
    }
    Ok(())
}
/// Drops secret-bearing lines, URLs, private paths and control characters from CLI output.
fn sanitize_cli(text: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut safe = text
        .lines()
        .filter(|l| {
            !["token", "password", "secret", "authorization"]
                .iter()
                .any(|s| l.to_ascii_lowercase().contains(s))
        })
        .collect::<Vec<_>>()
        .join(" ");
    safe = safe
        .split_whitespace()
        .map(|word| {
            if word.contains("://") {
                "<download-url>"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    safe = safe.replace(&root().to_string_lossy().to_string(), "<audio-runtime>");
    if !home.is_empty() {
        safe = safe.replace(&home, "<home>");
    }
    safe.chars()
        .filter(|c| !c.is_control())
        .take(2048)
        .collect()
}
/// Forwards each completed CLI output line (split on `\n` and tqdm's `\r`) to central Logs.
fn stream_cli(reader: &mut fs::File, pending: &mut Vec<u8>, flush: bool) {
    let _ = reader.read_to_end(pending);
    let push = |line: &[u8]| {
        let safe = sanitize_cli(&String::from_utf8_lossy(line));
        if !safe.is_empty() {
            crate::logs::push(crate::logs::Source::Cli, &format!("audio-enhance: {safe}"));
        }
    };
    while let Some(end) = pending.iter().position(|b| *b == b'\n' || *b == b'\r') {
        push(&pending.drain(..=end).collect::<Vec<_>>());
    }
    if flush && !pending.is_empty() {
        push(&std::mem::take(pending));
    }
}
/// Windows ARM64 has no win_arm64 CPU torch/torchaudio wheel upstream: the hash-locked
/// audio requirements (`audio_runtime_requirements_windows.txt`) pin `win_amd64` wheels
/// and the managed Python there is native aarch64, so the `--require-hashes` install
/// cannot resolve them; `deep-filter` 0.5.6 likewise ships x86_64 assets only. The
/// runtime blocks with this named reason (PR #109's backend-block pattern) instead of
/// failing deep inside `uv`. The flag is the compile-time target decision, so the gate
/// is testable on any host (the `install_torch.rs::select_for` pattern).
fn win_arm64_audio_block(win_arm64: bool) -> Option<&'static str> {
    if win_arm64 {
        Some("AUDIO_INSTALL: Windows ARM64 is not supported for the audio runtime (the pinned Torch/torchaudio CPU wheels are win_amd64-only and deep-filter 0.5.6 ships x86_64 assets; use an x86_64 build or another platform)")
    } else {
        None
    }
}

/// A runtime an older DEAS finished installing: its receipt names other pins, so `available`
/// rejects it and a new install takes its place. A folder without a receipt is never touched.
fn outdated(mode: &str, dir: &Path) -> bool {
    let own = if mode == "deep" {
        "deep-filter="
    } else {
        "smule-windowed-roformer="
    };
    let marker = dir.join("installed.txt");
    safe_directory(dir)
        && regular(&marker)
        && fs::read_to_string(marker)
            .is_ok_and(|text| text.starts_with(own) && text != receipt(mode))
}
/// Move the finished install into place. An outdated runtime steps aside first and is deleted only
/// after the new one stands; if the swap fails it returns.
fn publish(stage: &Path, target: &Path) -> Result<(), String> {
    const FAILED: &str = "AUDIO_INSTALL: Cannot publish runtime";
    if !target.exists() {
        return fs::rename(stage, target).map_err(|_| FAILED.into());
    }
    let aside = tempfile::Builder::new()
        .prefix(".replaced-")
        .tempdir_in(target.parent().ok_or(FAILED)?)
        .map_err(|_| FAILED)?;
    let old = aside.path().join("runtime");
    fs::rename(target, &old).map_err(|_| {
        "AUDIO_INSTALL: The outdated runtime is in use; wait for audio jobs to finish and install again"
    })?;
    if fs::rename(stage, target).is_err() {
        if fs::rename(&old, target).is_err() {
            // Never delete the only copy.
            let _ = aside.keep();
        }
        return Err(FAILED.into());
    }
    Ok(())
}
async fn install(mode: &str, preferred_uv: Option<PathBuf>) -> Result<(), String> {
    if let Some(reason) = win_arm64_audio_block(cfg!(all(windows, target_arch = "aarch64"))) {
        return Err(reason.to_owned());
    }
    deep_asset()?;
    let base = root();
    if !base.is_absolute() {
        return Err(
            "AUDIO_INSTALL: Runtime root must be absolute; configure a host data directory".into(),
        );
    }
    fs::create_dir_all(&base).map_err(|_| "AUDIO_INSTALL: Cannot create private runtime folder")?;
    if !safe_directory(&base) {
        return Err("AUDIO_INSTALL: Runtime folder must not contain symlinks".into());
    }
    let target = runtime_dir(mode);
    if available(mode) {
        // Additive repair only: an already installed stems runtime gains the optional GPU
        // binding without touching its verified CPU artifacts.
        if mode == "stems" && !gpu_ready() {
            let dir = target.clone();
            status("stems", "gpu-optional", 0, 0);
            tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
                match provision_gpu(&dir, preferred_uv) {
                    Ok(bound) => {
                        crate::logs::push(
                            crate::logs::Source::Deas,
                            &format!(
                                "INFO: audio-enhance operation=install mode=stems stage=gpu outcome={}",
                                if bound { "bound" } else { "cpu-only" }
                            ),
                        );
                        Ok(())
                    }
                    Err(error) => {
                        crate::logs::push(
                            crate::logs::Source::Deas,
                            &format!("WARN: audio-enhance operation=install mode=stems stage=gpu outcome=cpu-only reason={error}"),
                        );
                        Ok(())
                    }
                }
            })
            .await
            .map_err(|_| "AUDIO_INSTALL: GPU worker failed")??;
        }
        return Ok(());
    }
    if target.exists() && !outdated(mode, &target) {
        return Err(
            "AUDIO_INSTALL: Incomplete runtime exists; remove its mode folder before reinstalling"
                .into(),
        );
    }
    let stage = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(&base)
        .map_err(|_| "AUDIO_INSTALL: Cannot stage runtime")?;
    if mode == "deep" {
        let (asset, sha) = deep_asset()?;
        let path = stage.path().join("deep-filter.exe");
        download(
            mode,
            &format!("https://github.com/Rikorose/DeepFilterNet/releases/download/v0.5.6/{asset}"),
            &path,
            sha,
            40_000_000,
        )
        .await?;
        // run() sleep-polls; keep it off the async runtime workers like the stems block.
        tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
                    .map_err(|_| "AUDIO_INSTALL: Cannot mark executable")?;
            }
            let mut cmd = Command::new(&path);
            cmd.arg("--version");
            run(cmd, &CANCEL)
        })
        .await
        .map_err(|_| "AUDIO_INSTALL: Verify worker failed")??;
    } else {
        let repo = snapshot(stage.path());
        fs::create_dir_all(&repo).map_err(|_| "AUDIO_INSTALL: Cannot create model repo")?;
        download(
            mode,
            &format!(
                "https://huggingface.co/smulelabs/windowed-roformer/resolve/{REVISION}/{MODEL}"
            ),
            &repo.join(MODEL),
            MODEL_SHA,
            920_000_000,
        )
        .await?;
        for (name, sha) in SOURCES {
            download(mode,
                &format!("https://raw.githubusercontent.com/smulelabs/windowed-roformer/{SOURCE_REVISION}/{name}"),
                &repo.join(name), sha, 131072).await?;
        }
        fs::write(stage.path().join("requirements.txt"), REQUIREMENTS)
            .map_err(|_| "AUDIO_INSTALL: Cannot write package lock")?;
        fs::write(stage.path().join("audio-io-shim.py"), IO_SHIM)
            .map_err(|_| "AUDIO_INSTALL: Cannot write audio I/O launcher")?;
        status(mode, "python-environment", 0, 0);
        // Specialized upstream CLI only: this venv never touches ComfyUI or a user Python.
        let dir = stage.path().to_owned();
        tauri::async_runtime::spawn_blocking(move || {
            let uv = preferred_uv
                .filter(|path| path.is_absolute() && path.is_file())
                .or_else(|| {
                    std::env::var_os("PATH").and_then(|paths| {
                        std::env::split_paths(&paths)
                            .map(|p| p.join(if cfg!(windows) { "uv.exe" } else { "uv" }))
                            .find(|p| p.is_file())
                    })
                })
                .ok_or("AUDIO_INSTALL: Install uv on PATH before provisioning audio runtimes")?;
            let uv = dunce::canonicalize(uv)
                .map_err(|_| "AUDIO_INSTALL: Cannot resolve uv executable")?;
            let mut cmd = Command::new(&uv);
            cmd.arg("--version");
            run(cmd, &CANCEL)?;
            let mut cmd = Command::new(&uv);
            cmd.args([
                "--no-config",
                "venv",
                "--python",
                "3.12",
                "--managed-python",
                "--relocatable",
            ])
            .arg(dir.join("venv"));
            run(cmd, &CANCEL)?;
            status("stems", "packages", 0, 0); // The hash-locked package install is the longest silent stage; name it.
            let mut cmd = Command::new(&uv);
            cmd.args([
                "--no-config",
                "pip",
                "install",
                "--require-hashes",
                "--python",
            ])
            .arg(python(&dir))
            .args([
                "--index-url",
                "https://pypi.org/simple",
                "--index-strategy",
                "first-index",
                "--build-constraint",
            ])
            .arg(dir.join("requirements.txt"))
            .arg("-r")
            .arg(dir.join("requirements.txt"));
            run(cmd, &CANCEL)?;
            let mut cmd = Command::new(python(&dir));
            cmd.args(["-s", "-E"])
                .arg(snapshot(&dir).join("main.py"))
                .arg("--help");
            run(cmd, &CANCEL)?;
            status("stems", "inference-check", 0, 0);
            let input = dir.join("smoke-input.wav");
            let output = dir.join("smoke-output.wav");
            let mut cmd = Command::new(crate::managed_tools::program("ffmpeg"));
            cmd.args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=44100:cl=stereo",
                "-t",
                "8",
                "-c:a",
                "pcm_f32le",
            ])
            .arg(&input);
            run(cmd, &CANCEL)?;
            // Compile the real upstream CPU FlexAttention path before advertising readiness.
            #[cfg(windows)]
            if msvc_environment().is_empty() {
                crate::logs::push(
                    crate::logs::Source::Deas,
                    "WARN: audio-enhance operation=install mode=stems stage=compiler outcome=missing reason=no Visual Studio C++ build tools found; install Build Tools with the Desktop C++ workload and press Install again",
                );
            }
            run(smule_command(&dir, &input, &output, "cpu", None), &CANCEL)?;
            fs::remove_file(input).map_err(|_| "AUDIO_INSTALL: Cannot clean smoke input")?;
            fs::remove_file(output).map_err(|_| "AUDIO_INSTALL: Cannot clean smoke output")?;
            // Optional GPU binding; failures degrade to CPU-only and never fail the install.
            status("stems", "gpu-optional", 0, 0);
            match provision_gpu(&dir, Some(uv.clone())) {
                Ok(bound) => crate::logs::push(
                    crate::logs::Source::Deas,
                    &format!(
                        "INFO: audio-enhance operation=install mode=stems stage=gpu outcome={}",
                        if bound { "bound" } else { "cpu-only" }
                    ),
                ),
                Err(error) => crate::logs::push(
                    crate::logs::Source::Deas,
                    &format!("WARN: audio-enhance operation=install mode=stems stage=gpu outcome=cpu-only reason={error}"),
                ),
            }
            Ok::<(), String>(())
        })
        .await
        .map_err(|_| "AUDIO_INSTALL: Environment worker failed")??;
    }
    check_cancel()?;
    fs::write(stage.path().join("installed.txt"), receipt(mode))
        .map_err(|_| "AUDIO_INSTALL: Cannot write receipt")?;
    publish(stage.path(), &target)
}
/// Optional CUDA binding for the pinned upstream Smule CLI. Read-only reuse of the
/// approved owned environment's GPU Torch plus the isolated extras already installed
/// for CPU; nothing is ever installed into the owned environment itself. GPU-only
/// codec bridges go to an isolated gpu-extras directory. Failures degrade to CPU-only.
/// Linux x86_64 has a checked codec profile; other platforms report cpu-only.
fn provision_gpu(dir: &Path, preferred_uv: Option<PathBuf>) -> Result<bool, String> {
    let cleanup = |dir: &Path| {
        let _ = fs::remove_dir_all(dir.join("gpu-extras"));
        let _ = fs::remove_file(dir.join("gpu_bootstrap.py"));
        let _ = fs::remove_file(dir.join("gpu-bound.json"));
    };
    match provision_gpu_inner(dir, preferred_uv) {
        Ok(bound) => Ok(bound),
        Err(error) => {
            cleanup(dir);
            Err(error)
        }
    }
}
#[cfg(not(windows))]
fn provision_gpu_inner(dir: &Path, preferred_uv: Option<PathBuf>) -> Result<bool, String> {
    // Operator-trusted acceptance override, same level as DEAS_AUDIO_RUNTIME_DIR.
    let Some(managed) = crate::resources::owned_venv_python().or_else(|| {
        std::env::var_os("DEAS_AUDIO_GPU_PYTHON")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && regular(p))
    }) else {
        return Ok(false); // No approved owned environment to borrow CUDA Torch from.
    };
    check_cancel()?;
    // The CPU venv ABI must match the managed environment's CPython exactly.
    let abi_file = dir.join("gpu-abi.txt");
    let mut query = Command::new(python(dir));
    query
        .args(["-s", "-E", "-c", "import os,sysconfig;open(os.environ['DEAS_ABI_OUT'],'w').write(f\"{sysconfig.get_config_var('SOABI')}\\n{sysconfig.get_paths()['purelib']}\")"])
        .env("DEAS_ABI_OUT", &abi_file);
    let queried = (|| {
        run(query, &CANCEL)?;
        let text = fs::read_to_string(&abi_file).map_err(|_| "AUDIO_GPU: ABI query failed")?;
        let mut lines = text.lines();
        let abi = lines.next().unwrap_or_default().to_owned();
        let site = PathBuf::from(lines.next().unwrap_or_default());
        fs::remove_file(&abi_file).ok();
        if abi.is_empty() || site == PathBuf::new() {
            return Err("AUDIO_GPU: ABI query incomplete".to_string());
        }
        Ok((abi, site))
    })();
    let (abi, site) = queried?;
    check_cancel()?;
    fs::write(dir.join("gpu_bootstrap.py"), GPU_BOOTSTRAP)
        .map_err(|_| "AUDIO_GPU: Cannot stage bootstrap")?;
    let mut probe = Command::new(&managed);
    probe
        .args(["-s", "-E"])
        .arg(dir.join("gpu_bootstrap.py"))
        .arg(&site)
        .arg(&abi)
        .arg(snapshot(dir))
        .arg("probe")
        .env("TORCHINDUCTOR_CACHE_DIR", dir.join("inductor-gpu"))
        .env("NUMBA_CACHE_DIR", dir.join("numba-gpu"))
        .env("HF_HUB_OFFLINE", "1")
        // Issue #90 (pytorch#208555): Torch pins inductor's subprocess decode
        // arguments from locale.getpreferredencoding() at cpp_builder import;
        // under cp1252/cp850 the FlexAttention compile+link access-violates.
        // UTF-8 mode makes that preferred encoding utf-8 before any Python code
        // runs, so the pin never sees the legacy console code page.
        .env("PYTHONUTF8", "1");
    run(probe, &CANCEL)?;
    check_cancel()?;
    // Isolated checked codec bridge for managed torchaudio; --no-deps never drags Torch in.
    let uv = preferred_uv
        .filter(|path| path.is_absolute() && path.is_file())
        .or_else(|| {
            std::env::var_os("PATH").and_then(|paths| {
                std::env::split_paths(&paths)
                    .map(|p| p.join(if cfg!(windows) { "uv.exe" } else { "uv" }))
                    .find(|p| p.is_file())
            })
        })
        .ok_or("AUDIO_GPU: uv required for the isolated codec bridge")?;
    let uv = dunce::canonicalize(uv).map_err(|_| "AUDIO_GPU: Cannot resolve uv")?;
    fs::write(dir.join("gpu-requirements.txt"), GPU_REQUIREMENTS)
        .map_err(|_| "AUDIO_GPU: Cannot write codec lock")?;
    let mut pip = Command::new(&uv);
    pip.args([
        "--no-config",
        "pip",
        "install",
        "--require-hashes",
        "--no-deps",
        "--python",
    ])
    // Resolve wheels for the interpreter that loads them, never a PATH/conda discovery.
    .arg(&managed)
    .arg("--target")
    .arg(dir.join("gpu-extras"))
    .arg("-r")
    .arg(dir.join("gpu-requirements.txt"));
    run(pip, &CANCEL)?;
    check_cancel()?;
    // Publish the binding only after one real CUDA inference window succeeds.
    let input = dir.join("gpu-smoke-input.wav");
    let output = dir.join("gpu-smoke-output.wav");
    let mut synth = Command::new(crate::managed_tools::program("ffmpeg"));
    synth
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=stereo",
            "-t",
            "1",
            "-c:a",
            "pcm_f32le",
        ])
        .arg(&input);
    run(synth, &CANCEL)?;
    let binding = GpuBinding {
        python: managed,
        abi: abi.clone(),
        site,
    };
    // The smoke respects the same VRAM admission as production inference.
    crate::resources::admit(
        crate::resources::Need {
            ram_bytes: 0,
            vram_bytes: VRAM_RESERVE,
            device_index: Some(0),
        },
        &CANCEL,
    )?;
    let smoke = run(
        smule_command(dir, &input, &output, "cuda", Some(&binding)),
        &CANCEL,
    );
    let _ = fs::remove_file(&input);
    let _ = fs::remove_file(&output);
    smoke?;
    let rel = binding
        .site
        .strip_prefix(dir)
        .map_err(|_| "AUDIO_GPU: codec extras site escaped the runtime folder")?
        .to_string_lossy()
        .replace('\\', "/");
    fs::write(
        dir.join("gpu-bound.json"),
        serde_json::to_string(&serde_json::json!({"abi": abi, "siteRel": rel}))
            .map_err(|_| "AUDIO_GPU: Cannot write binding")?,
    )
    .map_err(|_| "AUDIO_GPU: Cannot publish binding")?;
    Ok(true)
}
#[cfg(windows)]
fn provision_gpu_inner(_dir: &Path, _preferred_uv: Option<PathBuf>) -> Result<bool, String> {
    // No checked GPU codec/compiler profile for the owned Windows environment yet.
    Ok(false)
}
#[tauri::command]
pub fn native_audio_enhance_install_status() -> Status {
    STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
#[tauri::command]
pub fn native_audio_enhance_install_cancel() {
    CANCEL.store(true, Ordering::Relaxed);
}
#[tauri::command]
pub async fn native_audio_enhance_install(
    engine: tauri::State<'_, crate::install::Engine>,
    mode: String,
    confirmed: bool,
    weights_acknowledged: Option<bool>,
) -> Result<crate::audio_enhance::Capabilities, String> {
    let managed_uv = engine.approved_plan().map(|plan| {
        PathBuf::from(plan.request.storage_path).join(if cfg!(windows) {
            "runtime/uv.exe"
        } else {
            "runtime/uv"
        })
    });
    install_requested(mode, confirmed, weights_acknowledged, managed_uv).await
}

pub(crate) async fn install_requested(
    mode: String,
    confirmed: bool,
    weights_acknowledged: Option<bool>,
    preferred_uv: Option<PathBuf>,
) -> Result<crate::audio_enhance::Capabilities, String> {
    let _ = weights_acknowledged; // Compatibility only; the selected code and checkpoint are MIT.
    if !confirmed {
        return Err("AUDIO_CONSENT: Confirm runtime, package and model installation (DeepFilterNet MIT/Apache-2.0; Smule Windowed RoFormer code and checkpoint MIT)".into());
    }
    if !matches!(mode.as_str(), "deep" | "stems") {
        return Err("AUDIO_MODE: Install deep or stems".into());
    }
    let _permit = INSTALLING
        .try_acquire()
        .map_err(|_| "AUDIO_BUSY: An audio installation is active")?;
    CANCEL.store(false, Ordering::Relaxed);
    status(&mode, "starting", 0, 0);
    let result = async {
        if mode == "stems" && !available("deep") {
            install("deep", preferred_uv.clone()).await?;
        }
        install(&mode, preferred_uv).await
    }
    .await;
    let stage = if result.is_ok() {
        "completed"
    } else if CANCEL.load(Ordering::Relaxed) {
        "cancelled"
    } else {
        "failed"
    };
    status(&mode, stage, 0, 0);
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "{}: audio-enhance operation=install mode={mode} outcome={stage}",
            if result.is_err() && stage != "cancelled" {
                "ERROR"
            } else {
                "INFO"
            }
        ),
    );
    result?;
    tauri::async_runtime::spawn_blocking(crate::audio_enhance::capabilities)
        .await
        .map_err(|_| "AUDIO_PROBE: Capability worker failed".into())
}

pub(crate) fn check_memory(
    duration: f64,
    mode: &str,
    channels: u32,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if !duration.is_finite() || duration <= 0.0 {
        return Err("AUDIO_MEMORY: Source duration is invalid".into());
    }
    // Conservative admission: Smule holds one window; DeepFilterNet retains full waveforms.
    let estimate = if mode == "stems" {
        4_294_967_296 + (WINDOW * 2 * 4 * 8) as u64
    } else {
        (134_217_728.0 + duration * 48000.0 * f64::from(channels) * 16.0) as u64
    };
    crate::resources::admit(
        crate::resources::Need {
            ram_bytes: estimate,
            vram_bytes: 0,
            device_index: None,
        },
        cancel,
    )
    .map_err(|error| {
        format!(
            "AUDIO_MEMORY: {:.0} MiB estimated; {error}. Free memory or use a shorter clip",
            estimate as f64 / 1048576.0
        )
    })
}

pub(crate) fn enhance(
    input: &Path,
    dir: &Path,
    mode: &str,
    profile: &str,
    requested: Option<&str>,
    cancel: &AtomicBool,
    progress: crate::audio_enhance::Progress<'_>,
) -> Result<PathBuf, String> {
    let runtime = runtime_dir(mode);
    if !available(mode) {
        return Err("AUDIO_UNAVAILABLE: Explicit installation required".into());
    }
    if mode == "deep" {
        verify(&runtime.join("deep-filter.exe"), deep_asset()?.1)?;
        let out = dir.join("deep");
        fs::create_dir(&out).map_err(|_| "AUDIO_RUNTIME: Cannot create work directory")?;
        let mut probe = Command::new(crate::managed_tools::program("ffprobe"));
        probe
            .args([
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "json",
            ])
            .arg(input);
        let bytes = crate::video_post::run_tool(probe, Duration::from_secs(10), cancel, None)?;
        let metadata: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|_| "AUDIO_RUNTIME: Invalid PCM duration")?;
        let duration = metadata["format"]["duration"]
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or("AUDIO_RUNTIME: Missing PCM duration")?;
        let padded = dir.join("padded.wav");
        let mut pad = Command::new(crate::managed_tools::program("ffmpeg"));
        pad.args(["-v", "error", "-nostdin", "-i"])
            .arg(input)
            .args(["-af", "apad=pad_dur=1", "-ar", "48000", "-c:a", "pcm_s16le"])
            .arg(&padded);
        run(pad, cancel)?;
        let mut cmd = Command::new(runtime.join("deep-filter.exe"));
        cmd.args(["-D", "-o"]).arg(&out).arg(&padded);
        run(cmd, cancel)?;
        let target = dir.join("deep-enhanced.wav");
        let mut trim = Command::new(crate::managed_tools::program("ffmpeg"));
        trim.args(["-v", "error", "-nostdin", "-i"])
            .arg(out.join("padded.wav"))
            .args([
                "-af",
                &format!("atrim=end_sample={}", (duration * 48000.0).round() as u64),
                "-c:a",
                "pcm_f32le",
            ])
            .arg(&target);
        run(trim, cancel)?;
        return Ok(target);
    }
    verify(&snapshot(&runtime).join(MODEL), MODEL_SHA)?;
    for (name, sha) in SOURCES {
        verify(&snapshot(&runtime).join(name), sha)?;
    }
    let (mut device, mut binding) = resolve_device(requested)?;
    if device == "cuda" {
        // VRAM admission requests an owned-idle release and remeasures before launch.
        if let Err(error) = crate::resources::admit(
            crate::resources::Need {
                ram_bytes: 0,
                vram_bytes: VRAM_RESERVE,
                device_index: Some(0),
            },
            cancel,
        ) {
            if matches!(requested, None | Some("auto")) {
                crate::logs::push(crate::logs::Source::Deas,
                    &format!("WARN: audio-enhance operation=separate engine=smule requested=cuda outcome=cpu-fallback reason={error}"));
                device = "cpu";
                binding = None;
            } else {
                return Err(format!("AUDIO_DEVICE: {error}"));
            }
        }
    }
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "INFO: audio-enhance operation=separate engine=smule requested={} device={device}",
            requested.unwrap_or("auto")
        ),
    );
    let (mut vocal, samples) = separate(
        input,
        dir,
        &runtime,
        device,
        binding.as_ref(),
        cancel,
        progress,
    )?;
    let instrumental = dir.join("instrumental.wav");
    let mut subtract = Command::new(crate::managed_tools::program("ffmpeg"));
    subtract.args(["-v", "error", "-nostdin", "-i"]).arg(input)
        .arg("-i").arg(&vocal)
        .args(["-filter_complex", "[0:a]aformat=sample_fmts=flt:channel_layouts=stereo[m];[1:a]volume=-1[v];[m][v]amix=inputs=2:normalize=0:duration=first[out]", "-map", "[out]", "-c:a", "pcm_f32le"])
        .arg(&instrumental);
    run(subtract, cancel)?;
    if profile == "speech" {
        let voice = dir.join("voice.wav");
        let mut cmd = Command::new(crate::managed_tools::program("ffmpeg"));
        cmd.args(["-v", "error", "-nostdin", "-i"])
            .arg(&vocal)
            .args(["-ar", "48000", "-c:a", "pcm_s16le"])
            .arg(&voice);
        run(cmd, cancel)?;
        vocal = enhance(&voice, dir, "deep", "speech", None, cancel, None)?;
    }
    let target = dir.join("remix.wav");
    let mut cmd = Command::new(crate::managed_tools::program("ffmpeg"));
    cmd.args(["-v", "error", "-nostdin", "-i"]).arg(instrumental)
        .arg("-i").arg(vocal)
        // No speech isolation on singing or independent normalization: retain relative stem gains.
        .args(["-filter_complex", &format!("[0:a]highpass=f=20[i];[1:a]aresample=44100,highpass=f=40[v];[i][v]amix=inputs=2:normalize=0:duration=first,apad,atrim=end_sample={samples}[out]"), "-map", "[out]", "-ar", "44100", "-c:a", "pcm_f32le"])
        .arg(&target);
    run(cmd, cancel)?;
    Ok(target)
}

const RATE: usize = 44100;
const WINDOW: usize = RATE * 8;
const HOP: usize = RATE * 4;
// Conservative GPU reserve for one 8-second window plus weights and CUDA context;
// the measured peak from acceptance runs stays below this (recorded in VERIFICATION).
const VRAM_RESERVE: u64 = 10_737_418_240;

fn smule_command(
    runtime: &Path,
    input: &Path,
    output: &Path,
    device: &str,
    binding: Option<&GpuBinding>,
) -> Command {
    let model = snapshot(runtime).join(MODEL);
    if device == "cuda" {
        let binding = binding.expect("cuda requires a binding");
        let mut cmd = Command::new(&binding.python);
        cmd.args(["-s", "-E"])
            .arg(runtime.join("gpu_bootstrap.py"))
            .arg(&binding.site)
            .arg(&binding.abi)
            .arg(snapshot(runtime))
            .arg("run")
            .arg("--checkpoint")
            .arg(&model)
            .arg("--input")
            .arg(input)
            .arg("--output")
            .arg(output)
            .args([
                "--device",
                "cuda",
                "--sample_rate",
                "44100",
                "--chunk_size",
                "8",
                "--batch_size",
                "1",
            ])
            .env("TORCHINDUCTOR_CACHE_DIR", runtime.join("inductor-gpu"))
            .env("NUMBA_CACHE_DIR", runtime.join("numba-gpu"))
            .env("HF_HUB_OFFLINE", "1")
            // Issue #90 (pytorch#208555): Torch pins inductor's subprocess decode
            // arguments from locale.getpreferredencoding() at cpp_builder import;
            // under cp1252/cp850 the FlexAttention compile+link access-violates.
            // UTF-8 mode makes that preferred encoding utf-8 before any Python code
            // runs, so the pin never sees the legacy console code page.
            .env("PYTHONUTF8", "1");
        return cmd;
    }
    ensure_io_shim(runtime);
    let mut cmd = Command::new(python(runtime));
    cmd.args(["-s", "-E"])
        .arg(io_shim(runtime))
        .arg(snapshot(runtime).join("main.py"))
        .arg("--checkpoint")
        .arg(&model)
        .arg("--input")
        .arg(input)
        .arg("--output")
        .arg(output)
        .args([
            "--device",
            "cpu",
            "--sample_rate",
            "44100",
            "--chunk_size",
            "8",
            "--batch_size",
            "1",
        ])
        .env("CUDA_VISIBLE_DEVICES", "")
        .env("HIP_VISIBLE_DEVICES", "")
        .env("TORCHINDUCTOR_CACHE_DIR", runtime.join("inductor"))
        .env("NUMBA_CACHE_DIR", runtime.join("numba"))
        .env("HF_HUB_OFFLINE", "1")
        // Issue #90 (pytorch#208555): Torch pins inductor's subprocess decode
        // arguments from locale.getpreferredencoding() at cpp_builder import;
        // under cp1252/cp850 the FlexAttention compile+link access-violates.
        // UTF-8 mode makes that preferred encoding utf-8 before any Python code
        // runs, so the pin never sees the legacy console code page.
        .env("PYTHONUTF8", "1");
    for (name, value) in msvc_environment() {
        cmd.env(name, value);
    }
    cmd
}

/// The variables a Visual Studio developer shell adds that a C++ compile and link actually need. A full
/// `vcvars64.bat` dump carries much more; passing the rest to the child would only widen what it inherits.
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows branch calls it
const MSVC_BUILD_VARS: &[&str] = &["PATH", "INCLUDE", "LIB", "LIBPATH"];

/// Read the build variables out of a developer shell's `set` dump (`NAME=VALUE` per line). Names are
/// normalised to upper case because the dump spells `Path`/`PATH` depending on the shell.
#[cfg_attr(not(windows), allow(dead_code))] // only the Windows branch calls it
fn parse_msvc_env(dump: &str) -> Vec<(String, String)> {
    dump.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim(), value.trim()))
        .filter(|(name, _)| {
            MSVC_BUILD_VARS
                .iter()
                .any(|wanted| wanted.eq_ignore_ascii_case(name))
        })
        .map(|(name, value)| (name.to_uppercase(), value.to_owned()))
        .collect()
}

/// The C++ toolset component and vcvars script this target's inductor builds need:
/// x64 hosts use the x86.x64 toolset with vcvars64.bat; Windows ARM64 needs the
/// ARM64 toolset and `vcvarsall.bat arm64`.
#[cfg_attr(not(windows), allow(dead_code))]
fn msvc_toolset() -> (&'static str, &'static str, Option<&'static str>) {
    if cfg!(target_arch = "aarch64") {
        (
            "Microsoft.VisualStudio.Component.VC.Tools.ARM64",
            "vcvarsall.bat",
            Some("arm64"),
        )
    } else {
        (
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "vcvars64.bat",
            None,
        )
    }
}

/// PyTorch's inductor compiles the FlexAttention extension with `cl`, which needs the compiler directory on
/// PATH plus the MSVC and Windows SDK `INCLUDE`/`LIB`. A GUI process never inherits a developer prompt, so
/// DEAS asks the Visual Studio installer where its C++ tools are and reads that shell's environment once.
/// Empty means "no C++ toolchain found" (Linux/macOS use the compiler in PATH and never call this).
fn msvc_environment() -> Vec<(String, String)> {
    #[cfg(windows)]
    {
        static CACHED: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
        CACHED
            .get_or_init(|| {
                let installer = ["ProgramFiles(x86)", "ProgramFiles"]
                    .iter()
                    .filter_map(|key| std::env::var(key).ok())
                    .map(|root| {
                        PathBuf::from(root)
                            .join("Microsoft Visual Studio")
                            .join("Installer")
                            .join("vswhere.exe")
                    })
                    .find(|path| path.is_file());
                let Some(installer) = installer else {
                    return Vec::new();
                };
                // The same query torch's own helper uses: the newest install (including prereleases) that
                // really has this target's C++ toolset, not just the installer itself.
                let (component, vcvars_name, vcvars_arch) = msvc_toolset();
                let found = Command::new(&installer)
                    .args([
                        "-latest",
                        "-prerelease",
                        "-products",
                        "*",
                        "-requires",
                        component,
                        "-property",
                        "installationPath",
                    ])
                    .output()
                    .ok()
                    .filter(|out| out.status.success())
                    .and_then(|out| {
                        String::from_utf8_lossy(&out.stdout)
                            .lines()
                            .next()
                            .map(|line| line.trim().to_owned())
                    })
                    .filter(|path| !path.is_empty());
                let Some(found) = found else {
                    return Vec::new();
                };
                let vcvars = PathBuf::from(&found)
                    .join("VC")
                    .join("Auxiliary")
                    .join("Build")
                    .join(vcvars_name);
                if !vcvars.is_file() {
                    return Vec::new();
                }
                let mut call = vec![
                    "/C".to_owned(),
                    "call".to_owned(),
                    vcvars.to_string_lossy().into_owned(),
                ];
                // vcvarsall.bat takes the target architecture; vcvars64.bat hardcodes x64.
                if let Some(arch) = vcvars_arch {
                    call.push(arch.to_owned());
                }
                call.extend([">nul".to_owned(), "&&".to_owned(), "set".to_owned()]);
                Command::new("cmd")
                    .args(&call)
                    .output()
                    .ok()
                    .filter(|out| out.status.success())
                    .map(|out| parse_msvc_env(&String::from_utf8_lossy(&out.stdout)))
                    .unwrap_or_default()
            })
            .clone()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

fn overlap(previous: &[f32], current: &mut [f32]) {
    for (index, (old, new)) in previous.iter().zip(current.iter_mut()).enumerate() {
        let fade = (index / 2) as f32 / (HOP - 1) as f32;
        *new = old * (1.0 - fade) + *new * fade;
    }
}

fn separate(
    input: &Path,
    dir: &Path,
    runtime: &Path,
    device: &str,
    binding: Option<&GpuBinding>,
    cancel: &AtomicBool,
    progress: crate::audio_enhance::Progress<'_>,
) -> Result<(PathBuf, u64), String> {
    let mut probe = Command::new(crate::managed_tools::program("ffprobe"));
    probe
        .args([
            "-v",
            "error",
            "-select_streams",
            "a:0",
            "-show_entries",
            "stream=duration_ts,time_base,sample_rate",
            "-of",
            "json",
        ])
        .arg(input);
    let bytes = crate::video_post::run_tool(probe, Duration::from_secs(10), cancel, None)?;
    let metadata: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "AUDIO_RUNTIME: Invalid PCM metadata")?;
    let stream = &metadata["streams"][0];
    let samples = stream["duration_ts"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("AUDIO_RUNTIME: Missing exact PCM sample count")?;
    if stream["sample_rate"] != "44100" || stream["time_base"] != "1/44100" {
        return Err("AUDIO_RUNTIME: Separator requires exact 44100 Hz PCM".into());
    }
    let raw = dir.join("vocals.f32");
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&raw)
        .map_err(|_| "AUDIO_RUNTIME: Cannot create separated PCM")?;
    let mut previous = Vec::new();
    let mut start = 0_u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("AUDIO_CANCELLED: Separation cancelled".into());
        }
        let work = tempfile::Builder::new()
            .prefix("window-")
            .tempdir_in(dir)
            .map_err(|_| "AUDIO_RUNTIME: Cannot create window workspace")?;
        let chunk = work.path().join("input.wav");
        let vocal = work.path().join("vocals.wav");
        let pcm = work.path().join("vocals.f32");
        let mut cmd = Command::new(crate::managed_tools::program("ffmpeg"));
        cmd.args(["-v", "error", "-nostdin", "-i"]).arg(input)
            .args(["-af", &format!("atrim=start_sample={start}:end_sample={},apad=whole_len={WINDOW},atrim=end_sample={WINDOW}", start + WINDOW as u64), "-ac", "2", "-c:a", "pcm_f32le"]).arg(&chunk);
        run(cmd, cancel)?;
        let begin = std::time::Instant::now();
        // Upstream --overlap is ignored. Reloading the unmodified CLI per window costs startup/model time.
        run(
            smule_command(runtime, &chunk, &vocal, device, binding),
            cancel,
        )?;
        crate::logs::push(crate::logs::Source::Deas,
            &format!("INFO: audio-enhance operation=separate engine=smule device={device} startSample={start} totalSamples={samples} windowSamples={WINDOW} overlapSamples={HOP} elapsedMs={}", begin.elapsed().as_millis()));
        // Issue #92: the window is the only unit of this stage that advances on a wall-clock scale, so it
        // is what the Studio queue and the TVE panel show while the separator owns the job. A non-final
        // window commits one hop (the next starts `HOP` later); the final window commits the rest, so the
        // bar really reaches the end.
        if let Some(report) = progress {
            let done = if samples - start <= WINDOW as u64 {
                samples
            } else {
                (start + HOP as u64).min(samples)
            };
            report(done * 1_000 / RATE as u64, samples * 1_000 / RATE as u64);
        }
        let mut cmd = Command::new(crate::managed_tools::program("ffmpeg"));
        cmd.args(["-v", "error", "-nostdin", "-i"])
            .arg(&vocal)
            .args(["-f", "f32le", "-c:a", "pcm_f32le"])
            .arg(&pcm);
        run(cmd, cancel)?;
        if fs::metadata(&pcm)
            .map_err(|_| "AUDIO_VERIFY: Missing separated PCM")?
            .len()
            != (WINDOW * 2 * 4) as u64
        {
            return Err("AUDIO_VERIFY: Separator changed window sample count".into());
        }
        let bytes = fs::read(&pcm).map_err(|_| "AUDIO_RUNTIME: Cannot read window PCM")?;
        let mut current: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        if current.iter().any(|n| !n.is_finite()) {
            return Err("AUDIO_VERIFY: Non-finite separated PCM".into());
        }
        overlap(&previous, &mut current);
        let last = samples - start <= WINDOW as u64;
        let count = if last {
            (samples - start) as usize
        } else {
            HOP
        } * 2;
        let bytes: Vec<u8> = current[..count]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        output
            .write_all(&bytes)
            .map_err(|_| "AUDIO_RUNTIME: Cannot write separated PCM")?;
        if last {
            break;
        }
        previous = current[HOP * 2..].to_vec();
        start += HOP as u64;
    }
    drop(output);
    let vocal = dir.join("vocals.wav");
    let mut cmd = Command::new(crate::managed_tools::program("ffmpeg"));
    cmd.args([
        "-v", "error", "-nostdin", "-f", "f32le", "-ar", "44100", "-ac", "2", "-i",
    ])
    .arg(raw)
    .args(["-c:a", "pcm_f32le"])
    .arg(&vocal);
    run(cmd, cancel)?;
    Ok((vocal, samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_output_streams_live_lines_to_logs() {
        let mut sink = tempfile::NamedTempFile::new().unwrap();
        let mut reader = sink.reopen().unwrap();
        let mut pending = Vec::new();
        let logged = |needle: &str| {
            crate::logs::after(0)
                .iter()
                .any(|e| e.source == crate::logs::Source::Cli && e.text == needle)
        };
        write!(sink, "zq7 resolved 12\rzq7 token=abc\nzq7 part").unwrap();
        stream_cli(&mut reader, &mut pending, false);
        assert!(logged("audio-enhance: zq7 resolved 12"));
        assert!(!crate::logs::after(0)
            .iter()
            .any(|e| e.text.contains("zq7 token")));
        assert!(!crate::logs::after(0)
            .iter()
            .any(|e| e.text.contains("zq7 part")));
        write!(sink, "ial done").unwrap();
        stream_cli(&mut reader, &mut pending, true);
        assert!(logged("audio-enhance: zq7 partial done"));
    }

    #[test]
    fn smule_overlap_is_complementary_and_preserves_stereo() {
        let old = vec![1.0; HOP * 2];
        let mut new = vec![3.0; WINDOW * 2];
        overlap(&old, &mut new);
        assert_eq!(&new[..2], &[1.0, 1.0]);
        assert_eq!(&new[HOP * 2 - 2..HOP * 2], &[3.0, 3.0]);
        assert!((new[HOP] - 2.0).abs() < 0.00002);
        let mut same = old.clone();
        overlap(&old, &mut same);
        assert!(same.iter().all(|v| (*v - 1.0).abs() < f32::EPSILON));
    }

    #[test]
    fn msvc_env_dump_keeps_only_the_build_variables() {
        let dump = "Command Prompt=C:\\Windows\\system32\r\n".to_owned()
            + "Path=C:\\MSVC\\bin\\Hostx64\\x64;C:\\Windows\r\n"
            + " INCLUDE = C:\\MSVC\\include;C:\\SDK\\include \r\n"
            + "LIB=C:\\MSVC\\lib\\x64;C:\\SDK\\lib\\x64\r\n"
            + "LIBPATH=C:\\MSVC\\lib\\x64\r\n"
            + "VSINSTALLDIR=C:\\VS\r\n";
        let kept = parse_msvc_env(&dump);
        assert_eq!(
            kept.iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["PATH", "INCLUDE", "LIB", "LIBPATH"]
        );
        assert!(kept
            .iter()
            .any(|(name, value)| name == "INCLUDE" && value.contains("SDK")));
        assert!(!kept.iter().any(|(name, _)| name == "VSINSTALLDIR"));
        // An unrelated or empty dump never invents variables for the child.
        assert_eq!(parse_msvc_env("PATH=C:\\Windows\r\nNOPE=1").len(), 1);
        assert!(parse_msvc_env("").is_empty());
        // Windows without a C++ toolchain leaves the child environment untouched.
        #[cfg(not(windows))]
        assert!(msvc_environment().is_empty());
    }

    #[test]
    fn msvc_toolset_matches_the_target_architecture() {
        let (component, script, arch) = msvc_toolset();
        if cfg!(target_arch = "aarch64") {
            assert_eq!(component, "Microsoft.VisualStudio.Component.VC.Tools.ARM64");
            assert_eq!(script, "vcvarsall.bat");
            assert_eq!(arch, Some("arm64"));
        } else {
            assert_eq!(
                component,
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64"
            );
            assert_eq!(script, "vcvars64.bat");
            assert_eq!(arch, None);
        }
    }

    #[test]
    fn win_arm64_audio_block_refuses_only_windows_arm64() {
        // The compile-time decision matches the function's contract on this target.
        let compile_time = cfg!(all(windows, target_arch = "aarch64"));
        assert_eq!(win_arm64_audio_block(compile_time).is_some(), compile_time);
        // Explicit branches: Windows ARM64 refuses with the named reason; every
        // other target passes, so the x86_64/Linux install path is unchanged.
        let reason = win_arm64_audio_block(true).expect("Windows ARM64 must block");
        assert!(reason.starts_with("AUDIO_INSTALL:"), "{reason}");
        assert!(reason.contains("win_amd64"), "{reason}");
        assert!(win_arm64_audio_block(false).is_none());
    }

    #[test]
    fn smule_pins_and_cli_are_explicit_cpu_not_ignored_overlap() {
        assert!(!REQUIREMENTS.contains("demucs"));
        assert!(REQUIREMENTS.contains("torch-2.12.1"));
        assert_eq!(MODEL_SHA.len(), 64);
        assert!(SOURCES.iter().all(|(_, sha)| sha.len() == 64));
        let cmd = smule_command(
            Path::new("runtime"),
            Path::new("input.wav"),
            Path::new("output.wav"),
            "cpu",
            None,
        );
        let args: Vec<_> = cmd
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(2).any(|a| a == ["--device", "cpu"]));
        // The CPU CLI runs through DEAS's soundfile launcher (issue #85: torchaudio 2.10+ needs TorchCodec).
        assert!(IO_SHIM.contains("torchaudio.load = _load") && IO_SHIM.contains("soundfile.read"));
        assert!(args[2].ends_with("audio-io-shim.py") && args[3].ends_with("main.py"));
        assert!(args.windows(2).any(|a| a == ["--batch_size", "1"]));
        assert!(!args.iter().any(|a| a == "--overlap"));
        // Issue #90: UTF-8 mode keeps torch's inductor subprocess decode pin off
        // the legacy console code page (pytorch#208555).
        assert_eq!(
            cmd.get_envs()
                .find(|(key, _)| key.to_str() == Some("PYTHONUTF8"))
                .map(|(_, value)| value),
            Some(Some(std::ffi::OsStr::new("1"))),
        );
        // CUDA launches the read-only bootstrap around the pinned upstream CLI, never main.py directly.
        let cuda = GpuBinding {
            python: PathBuf::from("managed/python"),
            abi: "cpython-312-x86_64-linux-gnu".into(),
            site: PathBuf::from("runtime/venv/lib/python3.12/site-packages"),
        };
        let cmd = smule_command(
            Path::new("runtime"),
            Path::new("input.wav"),
            Path::new("output.wav"),
            "cuda",
            Some(&cuda),
        );
        assert_eq!(cmd.get_program().to_string_lossy(), "managed/python");
        let args: Vec<_> = cmd
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert!(args.iter().any(|a| a.ends_with("gpu_bootstrap.py")));
        assert!(args.iter().any(|a| a == "run"));
        assert_eq!(
            cmd.get_envs()
                .find(|(key, _)| key.to_str() == Some("PYTHONUTF8"))
                .map(|(_, value)| value),
            Some(Some(std::ffi::OsStr::new("1"))),
        );
        assert!(args.windows(2).any(|a| a == ["--device", "cuda"]));
        assert!(!args.iter().any(|a| a == "--overlap"));
    }

    #[test]
    #[ignore = "requires explicitly installed Smule runtime; real short/over-window CPU inference"]
    fn smule_real_short_and_overlapping_cpu() {
        assert!(std::env::var_os("DEAS_AUDIO_RUNTIME_DIR").is_some());
        assert!(available("stems"));
        let cancel = AtomicBool::new(false);
        for samples in [44101_u64, 396901] {
            let work = tempfile::Builder::new()
                .prefix("smule-acceptance-")
                .tempdir_in(root())
                .unwrap();
            let input = work.path().join("input.wav");
            let mut cmd = Command::new("ffmpeg");
            cmd.args([
                "-v",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=523:sample_rate=44100",
                "-af",
                &format!("atrim=end_sample={samples}"),
                "-ac",
                "2",
                "-c:a",
                "pcm_f32le",
            ])
            .arg(&input);
            run(cmd, &cancel).unwrap();
            let started = std::time::Instant::now();
            // Issue #92 evidence: the stage's progress sink is the window loop itself, so a real run has to
            // report the media it processed - monotone, in milliseconds, ending exactly at the whole length.
            let reports: std::sync::Mutex<Vec<(u64, u64)>> = std::sync::Mutex::new(vec![]);
            let sink = |value: u64, max: u64| reports.lock().unwrap().push((value, max));
            let progress: crate::audio_enhance::Progress<'_> =
                Some(&sink as &(dyn Fn(u64, u64) + Send + Sync));
            let remix = enhance(
                &input,
                work.path(),
                "stems",
                "mix",
                Some("cpu"),
                &cancel,
                progress,
            )
            .unwrap();
            let reported = reports.into_inner().unwrap();
            let media_ms = samples * 1_000 / RATE as u64;
            let windows = 1 + samples.saturating_sub(WINDOW as u64).div_ceil(HOP as u64) as usize;
            assert_eq!(reported.len(), windows, "one report per separation window");
            assert!(
                reported.windows(2).all(|w| w[0].0 <= w[1].0),
                "progress never goes backwards: {reported:?}"
            );
            assert!(
                reported.iter().all(|(_, max)| *max == media_ms),
                "the bar is the whole media ({media_ms} ms): {reported:?}"
            );
            assert_eq!(
                reported.last().unwrap().0,
                media_ms,
                "the last window reaches the end: {reported:?}"
            );
            eprintln!("Smule CPU stage progress (issue #92): {reported:?} of {media_ms} ms");
            let pcm = |path: &Path| {
                let out = Command::new("ffmpeg")
                    .args(["-v", "error", "-i"])
                    .arg(path)
                    .args(["-f", "f32le", "pipe:1"])
                    .output()
                    .unwrap();
                assert!(out.status.success());
                out.stdout
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b))
                    .collect::<Vec<_>>()
            };
            let source = pcm(&input);
            let vocal = pcm(&work.path().join("vocals.wav"));
            let instrumental = pcm(&work.path().join("instrumental.wav"));
            let processed = pcm(&remix);
            for stem in [&source, &vocal, &instrumental, &processed] {
                assert_eq!(stem.len() as u64, samples * 2);
                assert!(stem.iter().all(|n| n.is_finite()));
            }
            let error = source
                .iter()
                .zip(&vocal)
                .zip(&instrumental)
                .map(|((mix, v), i)| (mix - v - i).abs())
                .fold(0.0_f32, f32::max);
            assert!(error < 1e-6, "complement error {error}");
            assert_ne!(source, processed);
            assert!(vocal.iter().any(|v| v.abs() > 0.0));
            eprintln!("Smule CPU samples={samples} elapsed={:?} complementMaxError={error}; exact vocals/instrumental/remix length", started.elapsed());
        }
    }

    #[test]
    #[ignore = "requires provisioned GPU binding and >=10 GiB free VRAM; run when the owned GPU is idle"]
    fn smule_real_short_cuda() {
        assert!(std::env::var_os("DEAS_AUDIO_RUNTIME_DIR").is_some());
        assert!(available("stems"));
        assert!(gpu_ready(), "run gpu_provision_repair_real first");
        let cancel = AtomicBool::new(false);
        // Admission fails closed while the GPU lacks its reserve; that is an honest failure.
        let work = tempfile::Builder::new()
            .prefix("smule-cuda-acceptance-")
            .tempdir_in(root())
            .unwrap();
        let input = work.path().join("input.wav");
        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=523:sample_rate=44100",
            "-af",
            "atrim=end_sample=396901",
            "-ac",
            "2",
            "-c:a",
            "pcm_f32le",
        ])
        .arg(&input);
        run(cmd, &cancel).unwrap();
        let started = std::time::Instant::now();
        let remix = enhance(
            &input,
            work.path(),
            "stems",
            "mix",
            Some("cuda"),
            &cancel,
            None,
        )
        .unwrap();
        let pcm = |path: &Path| {
            let out = Command::new("ffmpeg")
                .args(["-v", "error", "-i"])
                .arg(path)
                .args(["-f", "f32le", "pipe:1"])
                .output()
                .unwrap();
            assert!(out.status.success());
            out.stdout
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect::<Vec<_>>()
        };
        let source = pcm(&input);
        let vocal = pcm(&work.path().join("vocals.wav"));
        let instrumental = pcm(&work.path().join("instrumental.wav"));
        for stem in [&source, &vocal, &instrumental, &pcm(&remix)] {
            assert_eq!(stem.len() as u64, 396901 * 2);
            assert!(stem.iter().all(|n| n.is_finite()));
        }
        let error = source
            .iter()
            .zip(&vocal)
            .zip(&instrumental)
            .map(|((mix, v), i)| (mix - v - i).abs())
            .fold(0.0_f32, f32::max);
        assert!(error < 1e-4, "cuda complement error {error}");
        eprintln!(
            "Smule CUDA multi-window elapsed={:?} complementMaxError={error}",
            started.elapsed()
        );
    }

    #[test]
    fn an_outdated_runtime_is_replaced_and_an_unknown_folder_is_not() {
        let base = tempfile::tempdir().unwrap();
        let target = base.path().join("smule-stems");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("file"), "old").unwrap();
        // No receipt: an aborted or foreign folder.
        assert!(!outdated("stems", &target));
        fs::write(target.join("installed.txt"), "deep-filter=0.5.6").unwrap();
        assert!(!outdated("stems", &target));
        fs::write(target.join("installed.txt"), receipt("stems")).unwrap();
        assert!(!outdated("stems", &target));
        fs::write(
            target.join("installed.txt"),
            "smule-windowed-roformer=a;requirements=0",
        )
        .unwrap();
        assert!(outdated("stems", &target));

        let stage = base.path().join("stage");
        // The new install is gone: the old runtime returns.
        assert!(publish(&stage, &target).is_err());
        assert_eq!(fs::read_to_string(target.join("file")).unwrap(), "old");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("file"), "new").unwrap();
        publish(&stage, &target).unwrap();
        assert_eq!(fs::read_to_string(target.join("file")).unwrap(), "new");
        let left: Vec<_> = fs::read_dir(base.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["smule-stems"]);
    }

    #[test]
    #[ignore = "installs or replaces the real Stems runtime in DEAS_AUDIO_RUNTIME_DIR; downloads about 1 GB"]
    fn stems_install_real() {
        assert!(std::env::var_os("DEAS_AUDIO_RUNTIME_DIR").is_some());
        tauri::async_runtime::block_on(install_requested("stems".into(), true, None, None))
            .unwrap();
        assert!(available("stems"));
        eprintln!("stems installed, gpu={}", gpu_ready());
    }

    #[test]
    #[ignore = "provisions/repairs the optional GPU binding against the owned environment; needs CUDA Torch and VRAM for its inference smoke"]
    fn gpu_provision_repair_real() {
        assert!(std::env::var_os("DEAS_AUDIO_RUNTIME_DIR").is_some());
        assert!(available("stems"));
        let bound = provision_gpu(&runtime_dir("stems"), None).unwrap();
        eprintln!("gpu provision outcome={bound}");
    }
}
