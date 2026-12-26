//! Read-only, chooser-authorized source metadata. No inference or execution readiness.
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const INVALID: &str = "VIDEO_METADATA: Invalid or incomplete video metadata; choose a supported MP4 or Matroska video.";
const SOURCE: &str =
    "VIDEO_SOURCE: Choose an unchanged, regular local MP4 or Matroska file (up to 64 GiB).";
const SYMLINK: &str = "VIDEO_SYMLINK: The selected file is a symbolic link; choose the real file.";
const SIZE: &str = "VIDEO_SIZE: Video sources must be between 12 bytes and 64 GiB.";
const TYPE: &str = "VIDEO_TYPE: The selected file is not an MP4/MOV/MKV/WebM video (container signature mismatch).";
const OUTPUT_LIMIT: usize = 1024 * 1024;
const STDERR_LIMIT: usize = 16 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) static INSPECTING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
static CHOOSING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSourceInspection {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps_numerator: u32,
    pub fps_denominator: u32,
    pub duration_seconds: Option<f64>,
    pub pixel_format: String,
    pub field_order: String,
    pub color_transfer: String,
    pub audio_streams: usize,
    pub subtitle_streams: usize,
    pub blockers: Vec<String>,
    /// Notes shown beside the blockers but never blocking anything: an unreported field order on
    /// progressive containers and colour that is tagged but not the BT.709 combination. Disjoint from `blockers`.
    pub notes: Vec<String>,
    /// The blockers that still matter for a plain join of clips (Continuity *Join clips*, Movie Maker's film): untagged colour and an
    /// unreported field order are tolerated there, because every clip of the join is read the same way and DEAS' own H3 outputs carry
    /// neither tag. A join additionally refuses colour that is tagged but not the BT.709 combination (the clips would be read
    /// differently), except the node pack's BT.601-matrix tagging on BT.709 primaries/transfer — for post-processing that is only a note.
    pub join_blockers: Vec<String>,
    pub timing_verified: bool,
    pub processing_ready: bool,
}

pub(crate) fn finish_operation<T>(
    operation: &str,
    success: &str,
    id: uuid::Uuid,
    result: Result<Option<T>, String>,
) -> Result<Option<T>, String> {
    let (severity, outcome) = match &result {
        Ok(None) => ("INFO", "cancelled"),
        Ok(Some(_)) => ("INFO", success),
        Err(_) => ("ERROR", "failed"),
    };
    // Never forward titles, source names, tool output or OS errors to shared Logs.
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!("{severity}: video-post operation={operation} operationId={id} outcome={outcome}"),
    );
    result
}

fn finish<T>(id: uuid::Uuid, result: Result<Option<T>, String>) -> Result<Option<T>, String> {
    finish_operation("inspect", "inspected", id, result)
}
pub(crate) fn validate_title(title: &str) -> Result<(), String> {
    if title.trim().is_empty() || title.len() > 240 || title.chars().any(char::is_control) {
        return Err("VIDEO_TITLE: Use a nonempty chooser title of at most 240 bytes without control characters.".into());
    }
    Ok(())
}

/// OS-chooser seam: no caller-provided file path, program or probe arguments.
#[tauri::command]
pub async fn native_video_post_inspect(
    title: String,
) -> Result<Option<VideoSourceInspection>, String> {
    let id = uuid::Uuid::new_v4();
    if let Err(error) = validate_title(&title) {
        return finish(id, Err(error));
    }
    choose(id, async move {
        rfd::AsyncFileDialog::new()
            .set_title(title)
            .add_filter("Video", &["mp4", "mov", "m4v", "mkv", "webm"])
            .pick_file()
            .await
            .map(|file| file.path().to_owned())
    })
    .await
}

/// One chooser at a time. The inspection slot is taken only once a file is chosen, so an open chooser never blocks the TVE queue.
async fn choose(
    id: uuid::Uuid,
    pick: impl std::future::Future<Output = Option<std::path::PathBuf>>,
) -> Result<Option<VideoSourceInspection>, String> {
    let Ok(_chooser) = CHOOSING.try_acquire() else {
        return busy(id);
    };
    let Some(selected) = pick.await else {
        return finish(id, Ok(None));
    };
    let Ok(permit) = INSPECTING.acquire().await else {
        return busy(id);
    };
    inspect_owned(id, permit, selected).await
}

/// Media-panel seam: an absolute path of a file DEAS already lists (input/output roots); the same
/// source checks, admission and retention as the chooser, so a listed tile can become the TVE source.
#[tauri::command]
pub async fn native_video_post_inspect_path(
    path: String,
) -> Result<Option<VideoSourceInspection>, String> {
    let id = uuid::Uuid::new_v4();
    let path = std::path::PathBuf::from(&path);
    if !path.is_absolute() || path.as_os_str().is_empty() {
        return finish(
            id,
            Err(format!(
                "{SOURCE}: Media selection must be an absolute path."
            )),
        );
    }
    let Some(permit) = acquire() else {
        return busy(id);
    };
    inspect_owned(id, permit, path).await
}

fn acquire() -> Option<tokio::sync::SemaphorePermit<'static>> {
    INSPECTING.try_acquire().ok()
}
fn busy(id: uuid::Uuid) -> Result<Option<VideoSourceInspection>, String> {
    finish(
        id,
        Err(
            "VIDEO_BUSY: A video inspection is already open; finish it before trying again.".into(),
        ),
    )
}

async fn inspect_owned(
    id: uuid::Uuid,
    permit: tokio::sync::SemaphorePermit<'static>,
    path: std::path::PathBuf,
) -> Result<Option<VideoSourceInspection>, String> {
    // The owner keeps admission, cleanup and diagnostic delivery if its IPC waiter disappears.
    match tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        finish(
            id,
            inspect_retained(&path)
                .and_then(crate::video_post_source::retain_source)
                .map(Some),
        )
    })
    .await
    {
        Ok(result) => result,
        Err(_) => finish(
            id,
            Err("VIDEO_INSPECT: Inspection worker failed; retry the selection.".into()),
        ),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    id: (u64, u64),
    size: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
}
pub(crate) fn identity(file: &File) -> Result<Identity, String> {
    let m = file.metadata().map_err(|_| SOURCE)?;
    if !m.is_file() {
        return Err(SOURCE.into());
    }
    if !(12..=64 * 1024 * 1024 * 1024).contains(&m.len()) {
        return Err(SIZE.into());
    }
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        (m.dev(), m.ino())
    };
    #[cfg(windows)]
    let id = crate::win::identity(file).map_err(|_| SOURCE)?;
    #[cfg(not(any(unix, windows)))]
    let id = return Err("VIDEO_PLATFORM: Source inspection supports Linux and Windows.".into());
    Ok(Identity {
        id,
        size: m.len(),
        modified: m.modified().map_err(|_| SOURCE)?,
        #[cfg(unix)]
        changed: {
            use std::os::unix::fs::MetadataExt;
            (m.ctime(), m.ctime_nsec())
        },
    })
}
pub(crate) fn open_source(path: &Path) -> Result<File, String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(SOURCE.into());
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        {
            return Err(SOURCE.into());
        }
    }
    // Parent-directory symlinks are ordinary navigation (bookmarks like ~/Downloads);
    // only the leaf is rejected — O_NOFOLLOW/open-no-follow enforce it at open time.
    let leaf = fs::symlink_metadata(path).map_err(|_| SOURCE)?;
    if leaf.file_type().is_symlink() {
        return Err(SYMLINK.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if leaf.file_attributes() & 0x400 != 0 {
            return Err(SYMLINK.into());
        }
    }
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| SOURCE)?
    };
    #[cfg(windows)]
    let file = crate::win::open_no_follow(path).map_err(|_| SOURCE)?;
    #[cfg(not(any(unix, windows)))]
    let file = File::open(path).map_err(|_| SOURCE)?;
    identity(&file)?;
    Ok(file)
}

/// Native-only inspection helper; not registered as IPC. The tool is always ffprobe on PATH.
/// shortcut: pre/post identity checks are not a sandbox against hostile same-user path races.
pub fn inspect_source(path: &Path) -> Result<VideoSourceInspection, String> {
    inspect_retained(path).map(|source| source.metadata)
}

pub(crate) struct RetainedSource {
    path: std::path::PathBuf,
    pub(crate) metadata: VideoSourceInspection,
    file: Option<File>,
    identity: Identity,
}
impl RetainedSource {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
    pub(crate) fn matches_file(&self, file: &File) -> bool {
        identity(file).is_ok_and(|id| id == self.identity)
    }
    #[cfg(windows)]
    pub(crate) fn holds_file(&self, file: &File) -> bool {
        self.file.as_ref().is_some_and(|held| {
            matches!((crate::win::identity(held),crate::win::identity(file)),(Ok(a),Ok(b)) if a==b)
        })
    }
    #[cfg(windows)]
    pub(crate) fn release_deletion_handle(mut self) -> Self {
        drop(self.file.take());
        self
    }
    #[cfg(windows)]
    pub(crate) fn restore_deletion_handle(mut self) -> Result<Self, String> {
        let file = open_source(&self.path)?;
        if identity(&file)? != self.identity {
            return Err(SOURCE.into());
        }
        self.file = Some(file);
        self.recheck()?;
        Ok(self)
    }
    pub(crate) fn recheck(&self) -> Result<(), String> {
        if identity(self.file.as_ref().ok_or(SOURCE)?)? != self.identity
            || identity(&open_source(&self.path)?)? != self.identity
        {
            return Err(SOURCE.into());
        }
        Ok(())
    }
}
fn inspect_retained(path: &Path) -> Result<RetainedSource, String> {
    let mut file = open_source(path)?;
    let before = identity(&file)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.chars().any(char::is_control) && n.len() <= 1024)
        .ok_or(SOURCE)?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header).map_err(|_| SOURCE)?;
    let demuxer = if &header[4..8] == b"ftyp" {
        "mov"
    } else if header[..4] == [0x1a, 0x45, 0xdf, 0xa3] {
        "matroska"
    } else {
        return Err(TYPE.into());
    };
    let mut command = Command::new(crate::managed_tools::program("ffprobe"));
    command.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-f",
        demuxer,
        "-probesize",
        "4194304",
        "-analyzeduration",
        "1000000",
        "-max_alloc",
        "67108864",
    ]);
    if demuxer == "mov" {
        command.args(["-enable_drefs", "0", "-use_absolute_path", "0"]);
    }
    command
        .args(["-show_streams", "-show_format", "-of", "json", "-i"])
        .arg(path);
    let bytes = run_probe(command, PROBE_TIMEOUT)?;
    if identity(&file)? != before || identity(&open_source(path)?)? != before {
        return Err("VIDEO_CHANGED: Source changed during inspection; select it again.".into());
    }
    let metadata = parse_metadata(name.to_owned(), &bytes)?;
    Ok(RetainedSource {
        path: path.to_owned(),
        metadata,
        file: Some(file),
        identity: before,
    })
}

struct OwnedProbe {
    child: Child,
    #[cfg(windows)]
    job: crate::win::Job,
}
impl OwnedProbe {
    fn spawn(mut command: Command, output: Option<File>) -> Result<Self, String> {
        command
            .stdin(Stdio::null())
            .stdout(output.map(Stdio::from).unwrap_or_else(Stdio::piped))
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
            #[cfg(target_os = "linux")]
            unsafe {
                let parent = libc::getpid();
                // The initial inspector also runs inside a force-killable render worker.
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
        let job =
            crate::win::Job::new().map_err(|_| "VIDEO_PROBE: Cannot create owned probe job.")?;
        let child = command.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound {
            "VIDEO_TOOL_MISSING: Install FFmpeg (including ffprobe) and make ffprobe available on PATH, then restart DEAS."
        } else { "VIDEO_PROBE: Cannot start ffprobe; check the installed FFmpeg tools and permissions." })?;
        let owned = Self {
            child,
            #[cfg(windows)]
            job,
        };
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            owned
                .job
                .assign(owned.child.as_raw_handle())
                .map_err(|_| "VIDEO_PROBE: Cannot own ffprobe process.")?;
        }
        Ok(owned)
    }
    fn exited(&self) -> Result<bool, String> {
        #[cfg(unix)]
        {
            // Same WNOWAIT ownership proof as backend.rs: never reap before group cleanup.
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            if unsafe {
                libc::waitid(
                    libc::P_PID,
                    self.child.id(),
                    &mut info,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            } != 0
            {
                return Err("VIDEO_PROBE: Cannot monitor ffprobe.".into());
            }
            Ok(unsafe { info.si_pid() } != 0)
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            crate::win::exited(self.child.as_raw_handle())
                .map_err(|_| "VIDEO_PROBE: Cannot monitor ffprobe.".into())
        }
        #[cfg(not(any(unix, windows)))]
        {
            Err("VIDEO_PLATFORM: Source inspection supports Linux and Windows.".into())
        }
    }
    fn terminate(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        self.job.kill();
        let _ = self.child.kill();
    }
}
impl Drop for OwnedProbe {
    fn drop(&mut self) {
        self.terminate();
        let _ = self.child.wait();
    }
}
fn capture(reader: impl Read, limit: usize, overflow: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "VIDEO_PROBE: Cannot read ffprobe response.")?;
    if bytes.len() > limit {
        overflow.store(true, Ordering::Relaxed);
    }
    Ok(bytes)
}
pub(crate) fn run_probe(command: Command, timeout: Duration) -> Result<Vec<u8>, String> {
    run_tool(command, timeout, &AtomicBool::new(false), None)
}

/// Shared owned-process runner: streamed output stays descriptor-anchored, diagnostics bounded.
/// Strict: anything on stderr is a failure, which is right for reading a source.
pub(crate) fn run_tool(
    command: Command,
    timeout: Duration,
    cancel: &AtomicBool,
    file: Option<File>,
) -> Result<Vec<u8>, String> {
    run_owned(command, timeout, cancel, file, true).map(|(output, _)| output)
}

/// The same runner for making a video: FFmpeg reports a damaged frame and carries on, so its exit code decides. Returns whether it
/// reported anything; the caller then checks that the result is `complete`.
pub(crate) fn run_encode(
    command: Command,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    let (_, messages) = run_owned(command, timeout, cancel, None, false)?;
    if messages > 0 {
        // Never the text itself: it names files.
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("WARN: FFmpeg finished but reported problems with a source (messageBytes={messages}); a frame may be damaged"),
        );
    }
    Ok(messages > 0)
}

/// One stream as its file states it: length in seconds, mean frame rate (0 for sound) and the packets that are really there.
pub(crate) struct StreamFacts {
    pub seconds: f64,
    pub rate: f64,
    pub packets: u64,
}

/// Matroska and WebM keep a stream's length in a tag, as h:m:s.
pub(crate) fn tagged_seconds(stream: &Value) -> Option<f64> {
    stream["tags"]["DURATION"]
        .as_str()?
        .split(':')
        .try_fold(0.0, |sum, part| {
            Some(sum * 60.0 + part.parse::<f64>().ok()?)
        })
}

/// Whether the first sound stream holds any sound. A file that broke off can state one that never came. An unanswered question
/// counts as yes.
pub(crate) fn holds_sound(path: &Path) -> bool {
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command
        .args([
            "-nostdin",
            "-v",
            "quiet",
            "-protocol_whitelist",
            "file",
            "-i",
        ])
        .arg(path)
        .args(["-map", "0:a:0", "-frames:a", "1", "-f", "framecrc", "-"]);
    run_probe(command, Duration::from_secs(60)).map_or(true, |out| prints_a_frame(&out))
}

/// Whether FFmpeg's `framecrc` output lists a frame.
pub(crate) fn prints_a_frame(out: &[u8]) -> bool {
    String::from_utf8_lossy(out)
        .lines()
        .any(|l| !l.starts_with('#') && !l.trim().is_empty())
}

/// Reads a stream without decoding it (`v:0`, `a:0`). Messages about damage are expected here, and the path may be a network share.
pub(crate) fn stream_facts(path: &Path, stream: &str) -> Option<StreamFacts> {
    let mut command = Command::new(crate::managed_tools::program("ffprobe"));
    command
        .args(["-v", "error", "-protocol_whitelist", "file"])
        .args(["-select_streams", stream, "-count_packets"])
        .args([
            "-show_entries",
            "stream=duration,avg_frame_rate,nb_read_packets:stream_tags=DURATION:format=duration",
        ])
        .args(["-of", "json", "-i"])
        .arg(path);
    let (out, _) = run_owned(
        command,
        Duration::from_secs(600),
        &AtomicBool::new(false),
        None,
        false,
    )
    .ok()?;
    let v: Value = serde_json::from_slice(&out).ok()?;
    let s = v["streams"].get(0)?;
    let number = |v: &Value| v.as_str().and_then(|t| t.parse::<f64>().ok());
    let tag = tagged_seconds(s);
    let rate = s["avg_frame_rate"]
        .as_str()
        .and_then(|r| r.split_once('/'))
        .and_then(|(n, d)| Some(n.parse::<f64>().ok()? / d.parse::<f64>().ok()?))
        .filter(|r| r.is_finite())
        .unwrap_or(0.0);
    Some(StreamFacts {
        seconds: number(&s["duration"])
            .or(tag)
            .or_else(|| number(&v["format"]["duration"]))?,
        rate,
        packets: s["nb_read_packets"].as_str()?.parse().ok()?,
    })
}

/// FFmpeg 6.1 and older fill a hole at the end of a clip with copies of its last picture, so a film that lost much of a clip
/// still has all its frames. Newer versions leave the hole; this asks every version for that. 5.1 renamed the option, and later
/// versions no longer know the old name.
pub(crate) fn leave_holes() -> [&'static str; 2] {
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command
        .args(["-nostdin", "-v", "error", "-f", "lavfi"])
        .args(["-i", "nullsrc=s=16x16:d=0.1"])
        .args(["-fps_mode", "vfr", "-f", "null", "-"]);
    let renamed = run_probe(command, PROBE_TIMEOUT).is_ok();
    [if renamed { "-fps_mode" } else { "-vsync" }, "vfr"]
}

/// Frames a result may miss: one damaged frame can take a few neighbours with it.
const MISSING_FRAMES: f64 = 5.0;

/// Whether a video made in spite of reported problems is whole. A source that broke off leaves frames out; a hole in the middle
/// makes the picture run longer than planned, because it stands still there.
pub(crate) fn complete(path: &Path, seconds: f64, frames: f64) -> bool {
    stream_facts(path, "v:0").is_some_and(|made| {
        made.packets as f64 >= frames - MISSING_FRAMES && made.seconds <= seconds + 0.25
    })
}

/// Whether a clip still shows pictures up to the end its file states, at `rate` frames a second. Decodes the clip. A crossfade
/// holds the last picture of a clip that broke off, so the finished film cannot show that.
pub(crate) fn keeps_its_end(path: &Path, rate: u32) -> bool {
    let Some(stated) = stream_facts(path, "v:0") else {
        return false;
    };
    let mut command = Command::new(crate::managed_tools::program("ffmpeg"));
    command
        .args(["-nostdin", "-nostats", "-v", "error", "-stats_period", "10"])
        .args(["-progress", "-", "-protocol_whitelist", "file", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-vf", &format!("fps={rate}")])
        .args(["-f", "null", "-"]);
    let timeout = Duration::from_secs(900 + (stated.seconds * 20.0) as u64);
    run_owned(command, timeout, &AtomicBool::new(false), None, false)
        .ok()
        .and_then(|(out, _)| {
            String::from_utf8_lossy(&out)
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix("frame=")?.trim().parse::<f64>().ok())
        })
        .is_some_and(|shown| shown >= stated.seconds * f64::from(rate) - MISSING_FRAMES)
}

/// Test helper: overwrites a clip's stored picture and sound from `from` (0-1 of the data) for `length` bytes.
#[cfg(test)]
pub(crate) fn test_damage(good: &Path, to: &Path, from: f64, length: usize) {
    let mut bytes = std::fs::read(good).unwrap();
    let at = bytes.windows(4).position(|w| w == b"mdat").unwrap() + 4;
    let size = u32::from_be_bytes(bytes[at - 8..at - 4].try_into().unwrap()) as usize - 8;
    let start = at + (size as f64 * from) as usize;
    let end = start.saturating_add(length).min(at + size);
    let mut noise = 7u32;
    for b in &mut bytes[start..end] {
        noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        *b = (noise >> 16) as u8;
    }
    std::fs::write(to, bytes).unwrap();
}

fn run_owned(
    command: Command,
    timeout: Duration,
    cancel: &AtomicBool,
    file: Option<File>,
    strict: bool,
) -> Result<(Vec<u8>, u64), String> {
    let mut owned = OwnedProbe::spawn(command, file)?;
    let stdout = owned.child.stdout.take();
    let stderr = owned
        .child
        .stderr
        .take()
        .ok_or("VIDEO_PROBE: Missing probe stderr.")?;
    let overflow = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let output = scope.spawn(|| match stdout {
            Some(stdout) => capture(stdout, OUTPUT_LIMIT, &overflow),
            None => Ok(Vec::new()),
        });
        let errors = scope.spawn(|| {
            if strict {
                capture(stderr, STDERR_LIMIT, &overflow).map(|bytes| bytes.len() as u64)
            } else {
                // Read to the end, however much it is: a full pipe would stop FFmpeg.
                std::io::copy(&mut { stderr }, &mut std::io::sink())
                    .map_err(|_| "VIDEO_PROBE: Cannot read ffprobe response.".to_string())
            }
        });
        let deadline = Instant::now() + timeout;
        let outcome = loop {
            if cancel.load(Ordering::Relaxed) {
                break Err("AUDIO_CANCELLED: Audio enhancement cancelled; original preserved.");
            }
            if overflow.load(Ordering::Relaxed) {
                break Err("VIDEO_PROBE_LIMIT: ffprobe metadata exceeded its output limit.");
            }
            match owned.exited() {
                Ok(true) => break Ok(()),
                Err(_) => break Err("VIDEO_PROBE: Cannot monitor ffprobe."),
                Ok(false) if Instant::now() >= deadline => {
                    break Err(
                        "VIDEO_PROBE_TIMEOUT: ffprobe exceeded the 10-second inspection deadline; try a smaller or repaired source.",
                    );
                }
                Ok(false) => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        // `exited` reads the exit code, which Windows sets before the process object is
        // signalled; the job kill below can still overwrite it with 1 until then.
        #[cfg(windows)]
        let status = match outcome {
            Ok(()) => Some(
                owned
                    .child
                    .wait()
                    .map_err(|_| "VIDEO_PROBE: Cannot read probe status.")?,
            ),
            Err(_) => None,
        };
        owned.terminate();
        // Join while the unreaped leader still protects the owned process-group ID.
        let output = output
            .join()
            .map_err(|_| "VIDEO_PROBE: Output reader failed.")?;
        let errors = errors
            .join()
            .map_err(|_| "VIDEO_PROBE: Error reader failed.")?;
        outcome?;
        let output = output?;
        let errors = errors?;
        if overflow.load(Ordering::Relaxed) {
            return Err("VIDEO_PROBE_LIMIT: ffprobe metadata exceeded its output limit.".into());
        }
        // Reap only in Drop, after process-group cleanup; waitid has preserved exit status.
        #[cfg(unix)]
        let success = {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let ok = unsafe {
                libc::waitid(
                    libc::P_PID,
                    owned.child.id(),
                    &mut info,
                    libc::WEXITED | libc::WNOWAIT,
                )
            } == 0;
            ok && info.si_code == libc::CLD_EXITED && unsafe { info.si_status() } == 0
        };
        #[cfg(windows)]
        let success = status.is_some_and(|s| s.success());
        #[cfg(not(any(unix, windows)))]
        let success = false;
        if !success || (strict && errors > 0) {
            return Err("VIDEO_PROBE_FAILED: ffprobe could not inspect this source cleanly; try a repaired supported video.".into());
        }
        Ok((output, errors))
    })
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
        })
        .ok_or_else(|| INVALID.into())
}
fn optional_text<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    if v.get(key).is_none() {
        Ok("unknown")
    } else {
        text(v, key)
    }
}
fn rate(v: &Value, key: &str) -> Result<Option<(u32, u32)>, String> {
    let Some(value) = v.get(key) else {
        return Ok(None);
    };
    let raw = value.as_str().ok_or(INVALID)?;
    if raw == "0/0" || raw == "N/A" {
        return Ok(None);
    }
    let (n, d) = raw.split_once('/').ok_or(INVALID)?;
    let parse = |s: &str| -> Result<u32, String> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(INVALID.into());
        }
        s.parse::<u32>().map_err(|_| INVALID.into())
    };
    let (n, d) = (parse(n)?, parse(d)?);
    if d == 0 {
        return Err(INVALID.into());
    }
    if n == 0 {
        return Ok(None);
    }
    if u64::from(n) > 1000 * u64::from(d) {
        return Err(INVALID.into());
    }
    let (mut a, mut b) = (n, d);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    Ok(Some((n / a, d / a)))
}
fn duration(v: Option<&Value>) -> Result<Option<f64>, String> {
    let Some(v) = v else { return Ok(None) };
    let raw = v.as_str().ok_or(INVALID)?;
    if raw == "N/A" {
        return Ok(None);
    }
    let n = raw.parse::<f64>().map_err(|_| INVALID)?;
    if !n.is_finite() || n <= 0.0 || n > 7.0 * 24.0 * 60.0 * 60.0 {
        return Err(INVALID.into());
    }
    Ok(Some(n))
}
fn parse_metadata(name: String, bytes: &[u8]) -> Result<VideoSourceInspection, String> {
    let root: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let streams = root
        .get("streams")
        .and_then(Value::as_array)
        .filter(|s| !s.is_empty() && s.len() <= 256)
        .ok_or(INVALID)?;
    let format = root
        .get("format")
        .filter(|f| f.is_object())
        .ok_or(INVALID)?;
    let format_name = format
        .get("format_name")
        .and_then(Value::as_str)
        .ok_or(INVALID)?;
    if !format_name
        .split(',')
        .any(|s| matches!(s, "mov" | "mp4" | "matroska" | "webm"))
    {
        return Err(INVALID.into());
    }
    let mut videos = Vec::new();
    let (mut audio, mut subtitles) = (0, 0);
    for stream in streams {
        match text(stream, "codec_type")? {
            "video" => videos.push(stream),
            "audio" => audio += 1,
            "subtitle" => subtitles += 1,
            "data" | "attachment" => (),
            _ => return Err(INVALID.into()),
        }
    }
    // Multiple video tracks are structurally ambiguous; never silently pick the first.
    if videos.len() != 1 {
        return Err("VIDEO_STREAMS: Select a source with exactly one video stream.".into());
    }
    let v = videos[0];
    let dimension = |key| -> Result<u32, String> {
        v.get(key)
            .and_then(Value::as_u64)
            .filter(|n| (1..=65536).contains(n))
            .map(|n| n as u32)
            .ok_or_else(|| INVALID.into())
    };
    let (width, height) = (dimension("width")?, dimension("height")?);
    let pixel = text(v, "pix_fmt")?;
    let field = optional_text(v, "field_order")?;
    let transfer = optional_text(v, "color_transfer")?;
    let primaries = optional_text(v, "color_primaries")?;
    let space = optional_text(v, "color_space")?;
    let nominal = rate(v, "r_frame_rate")?;
    let average = rate(v, "avg_frame_rate")?;
    let stream_duration = duration(v.get("duration"))?;
    let format_duration = duration(format.get("duration"))?;
    let mut blockers = Vec::new();
    let mut notes = Vec::new();
    let mut block = |code: &str| {
        if !blockers.iter().any(|b| b == code) {
            blockers.push(code.to_owned());
        }
    };
    let mut note = |code: &str| {
        if !notes.iter().any(|b| b == code) {
            notes.push(code.to_owned());
        }
    };
    if nominal.is_none() || average.is_none() {
        block("cadenceUnknown");
    } else if nominal != average {
        block("cadenceMismatch");
    }
    // Progressive containers (MP4/MOV) leave `field_order` unset; ffprobe then reports
    // "unknown" although the stream is progressive. Only a real interlace pattern blocks;
    // the unreported case stays a note (`joinBlockers` never carries it).
    match field {
        "progressive" => (),
        "tt" | "bb" | "tb" | "bt" => block("interlaced"),
        "unknown" => note("fieldOrderUnknown"),
        _ => return Err(INVALID.into()),
    }
    if width < 16
        || height < 16
        || width > 8192
        || height > 8192
        || width % 2 != 0
        || height % 2 != 0
    {
        block("unsupportedDimensions");
    }
    if [
        "yuva", "gbrap", "rgba", "bgra", "argb", "abgr", "ya", "ayuv",
    ]
    .iter()
    .any(|prefix| pixel.starts_with(prefix))
        || matches!(pixel, "pal8" | "vuya")
    {
        block("alpha");
    }
    if pixel != "yuv420p" {
        block("unsupportedPixelFormat");
    }
    if matches!(transfer, "smpte2084" | "arib-std-b67")
        || primaries == "bt2020"
        || space.starts_with("bt2020")
    {
        block("hdr");
    }
    let untagged = |v: &str| matches!(v, "unknown" | "unspecified");
    let trio = transfer == "bt709" && primaries == "bt709" && space == "bt709";
    // DaSiWa node pack 0.5.72+ tags its exports with what they always were (BT.601 matrix on
    // BT.709 primaries/transfer); the pack's assembly joins them with its older untagged exports.
    let pack_colour = transfer == "bt709" && primaries == "bt709" && space == "smpte170m";
    if untagged(transfer) || untagged(primaries) || untagged(space) {
        // At least one tag is genuinely missing; the decoder would have to guess.
        block("colorUnknown");
    } else if !trio {
        // Known tags that are not the BT.709 combination (e.g. the pack's honest BT.601 matrix):
        // every reader decodes by the tags, so this is an informational note, not "unknown".
        note("colorNotBt709");
    }
    let colour_untagged =
        (untagged(transfer) && untagged(primaries) && untagged(space)) || pack_colour;
    match v.get("sample_aspect_ratio") {
        None => block("pixelAspectUnknown"),
        Some(Value::String(s)) if matches!(s.as_str(), "N/A" | "0:1" | "0:0") => {
            block("pixelAspectUnknown")
        }
        Some(Value::String(s)) => {
            let (n, d) = s.split_once(':').ok_or(INVALID)?;
            let parse = |s: &str| -> Result<u32, String> {
                if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(INVALID.into());
                }
                s.parse().map_err(|_| INVALID.into())
            };
            let (n, d) = (parse(n)?, parse(d)?);
            if n == 0 || d == 0 {
                return Err(INVALID.into());
            }
            if n != d {
                block("nonSquarePixels");
            }
        }
        Some(_) => return Err(INVALID.into()),
    }
    if let Some(tags) = v.get("tags") {
        let tags = tags.as_object().ok_or(INVALID)?;
        for (key, value) in tags {
            if key.eq_ignore_ascii_case("rotate") {
                let rotation = value
                    .as_str()
                    .ok_or(INVALID)?
                    .parse::<f64>()
                    .map_err(|_| INVALID)?;
                if !rotation.is_finite() {
                    return Err(INVALID.into());
                }
                if rotation != 0.0 {
                    block("rotation");
                }
            }
        }
    }
    if let Some(side) = v.get("side_data_list") {
        for entry in side.as_array().ok_or(INVALID)? {
            let kind = entry
                .get("side_data_type")
                .and_then(Value::as_str)
                .ok_or(INVALID)?;
            if kind == "Display Matrix" {
                // A matrix may contain mirroring/shear even with a zero rotation summary.
                block("rotation");
                let angle = entry
                    .get("rotation")
                    .and_then(Value::as_f64)
                    .ok_or(INVALID)?;
                if !angle.is_finite() {
                    return Err(INVALID.into());
                }
            } else if entry.get("rotation").is_some() {
                block("rotation");
            }
            if kind.contains("Mastering display")
                || kind.contains("Content light")
                || kind.contains("DOVI")
                || kind.contains("HDR")
            {
                block("hdr");
            }
        }
    }
    let mut join_blockers: Vec<String> = blockers
        .iter()
        .filter(|b| match b.as_str() {
            "colorUnknown" => !colour_untagged,
            _ => true,
        })
        .cloned()
        .collect();
    // A join still refuses colour that is tagged but not the BT.709 combination (the clips would
    // be read differently) — except the node pack's self-describing BT.601-matrix tagging, which
    // post-processing only shows as a note.
    if !untagged(transfer) && !untagged(primaries) && !untagged(space) && !trio && !pack_colour {
        join_blockers.push("colorNotBt709".to_owned());
    }
    let (fps_numerator, fps_denominator) = average.or(nominal).unwrap_or((0, 1));
    Ok(VideoSourceInspection {
        source_id: None,
        name,
        width,
        height,
        fps_numerator,
        fps_denominator,
        duration_seconds: stream_duration.or(format_duration),
        pixel_format: pixel.into(),
        field_order: field.into(),
        color_transfer: transfer.into(),
        audio_streams: audio,
        subtitle_streams: subtitles,
        blockers,
        notes,
        join_blockers,
        timing_verified: false,
        processing_ready: false,
    })
}

#[cfg(test)]
pub(crate) fn test_retained(path: &Path, metadata: VideoSourceInspection) -> RetainedSource {
    let file = open_source(path).unwrap();
    let identity = identity(&file).unwrap();
    RetainedSource {
        path: path.to_owned(),
        metadata,
        file: Some(file),
        identity,
    }
}

#[cfg(test)]
#[path = "video_post_tests.rs"]
mod tests;
