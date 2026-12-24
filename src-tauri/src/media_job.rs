//! One background FFmpeg export at a time per feature (TVE Finish, video assembly): an owned process with progress from
//! FFmpeg's `-progress` file, Stop, a hidden partial file and publication under the chosen name or the next free one, never
//! replacing an existing file. Error codes are `<prefix>_BUSY|CANCELLED|TOOL|FFMPEG|WRITE`.
use crate::video_post::run_tool;
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    pub id: String,
    /// `running`, `succeeded`, `failed` or `cancelled`.
    pub state: &'static str,
    pub progress: f64,
    pub mode: &'static str,
    pub seconds: f64,
    pub path: Option<String>,
    pub error: Option<String>,
    /// The video encoder that made the file, when the feature chooses one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoder: Option<String>,
}

/// What a finished export produced.
pub struct Made {
    pub path: PathBuf,
    pub encoder: Option<String>,
}

struct Job {
    status: JobStatus,
    cancel: Arc<AtomicBool>,
}

/// The feature's single job; it outlives the view that started it.
pub struct JobSlot {
    /// Log component, e.g. `tve.finish`.
    component: &'static str,
    prefix: &'static str,
    job: Mutex<Option<Job>>,
}

fn log(text: &str) {
    crate::logs::push(crate::logs::Source::Deas, text);
}

impl JobSlot {
    pub const fn new(component: &'static str, prefix: &'static str) -> Self {
        Self {
            component,
            prefix,
            job: Mutex::new(None),
        }
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Job>> {
        self.job.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn status(&self) -> Option<JobStatus> {
        self.lock().as_ref().map(|j| j.status.clone())
    }
    /// Refuses while a job runs; checked before a Save dialog opens and again at the start.
    pub fn free(&self) -> Result<(), String> {
        if self
            .lock()
            .as_ref()
            .is_some_and(|j| j.status.state == "running")
        {
            return Err(format!("{}_BUSY", self.prefix));
        }
        Ok(())
    }
    /// Stops the running job (the owned FFmpeg process is killed; the partial file is removed).
    pub fn cancel(&self, id: &str) -> bool {
        match self.lock().as_ref() {
            Some(job) if job.status.id == id && job.status.state == "running" => {
                job.cancel.store(true, Ordering::SeqCst);
                log(&format!(
                    "INFO: {} operation=stop operationId={id}",
                    self.component
                ));
                true
            }
            _ => false,
        }
    }
    fn update(&self, id: &str, change: impl FnOnce(&mut JobStatus)) {
        if let Some(job) = self.lock().as_mut().filter(|j| j.status.id == id) {
            change(&mut job.status);
        }
    }
    /// Runs `work` on its own thread. `about` is the log text describing the job; `sources`/`kind` link the result to its clips
    /// in the media index (PLAN L-07 F6).
    pub fn start(
        &'static self,
        mode: &'static str,
        seconds: f64,
        about: &str,
        sources: Vec<String>,
        kind: &'static str,
        work: impl FnOnce(&AtomicBool, &mut dyn FnMut(f64)) -> Result<Made, String> + Send + 'static,
    ) -> Result<JobStatus, String> {
        let cancel = Arc::new(AtomicBool::new(false));
        let status = JobStatus {
            id: uuid::Uuid::new_v4().to_string(),
            state: "running",
            progress: 0.0,
            mode,
            seconds,
            path: None,
            error: None,
            encoder: None,
        };
        {
            let mut slot = self.lock();
            if slot.as_ref().is_some_and(|j| j.status.state == "running") {
                return Err(format!("{}_BUSY", self.prefix));
            }
            *slot = Some(Job {
                status: status.clone(),
                cancel: cancel.clone(),
            });
        }
        let component = self.component;
        let id = status.id.clone();
        log(&format!(
            "INFO: {component} operation=start operationId={id} {about} mode={mode} seconds={seconds:.3}"
        ));
        let spawned = std::thread::Builder::new()
            .name(component.into())
            .spawn(move || {
                let mut logged = 0u32;
                let mut report = |fraction: f64| {
                    let step = (fraction * 4.0).floor() as u32;
                    if (1..4).contains(&step) && step > logged {
                        logged = step;
                        log(&format!("INFO: {component} operation=progress operationId={id} percent={}", step * 25));
                    }
                    self.update(&id, |s| s.progress = fraction);
                };
                match work(&cancel, &mut report) {
                    Ok(made) => {
                        log(&format!(
                            "INFO: {component} operation=finish operationId={id} outcome=succeeded{}",
                            made.encoder.as_ref().map(|e| format!(" encoder={e}")).unwrap_or_default()
                        ));
                        crate::media_index::derived(&made.path, &sources, kind);
                        self.update(&id, |s| {
                            s.state = "succeeded";
                            s.progress = 1.0;
                            s.path = Some(made.path.to_string_lossy().into_owned());
                            s.encoder = made.encoder;
                        });
                    }
                    Err(code) if code.ends_with("_CANCELLED") => {
                        log(&format!("INFO: {component} operation=finish operationId={id} outcome=cancelled"));
                        self.update(&id, |s| s.state = "cancelled");
                    }
                    Err(code) => {
                        log(&format!("ERROR: {component} operation=finish operationId={id} outcome=failed code={code}"));
                        self.update(&id, |s| {
                            s.state = "failed";
                            s.error = Some(code);
                        });
                    }
                }
            });
        if spawned.is_err() {
            *self.lock() = None;
            return Err(format!("{}_FFMPEG", self.prefix));
        }
        Ok(status)
    }
}

/// `name.mp4`, then `name-2.mp4` …; never an existing file.
fn fresh_names(target: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "video".into());
    (1..500).map(move |n| {
        target.with_file_name(if n == 1 {
            format!("{stem}.mp4")
        } else {
            format!("{stem}-{n}.mp4")
        })
    })
}

/// Last `out_time_us` of FFmpeg's progress file, in seconds.
pub fn progress_seconds(text: &str) -> Option<f64> {
    text.lines()
        .rev()
        .find_map(|l| l.strip_prefix("out_time_us="))
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v >= 0.0)
        .map(|us| us / 1_000_000.0)
}

/// Runs the command `build(progress file, partial file)` makes and publishes its result as `target` or the next free name.
/// `seconds` is the length of the result; progress is reported 0–1. Blocking.
pub fn export(
    prefix: &str,
    target: &Path,
    seconds: f64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
    build: impl FnOnce(&Path, &Path) -> Command,
) -> Result<PathBuf, String> {
    let fail = |code: &str| format!("{prefix}_{code}");
    let folder = target
        .parent()
        .filter(|f| f.is_dir())
        .ok_or_else(|| fail("WRITE"))?;
    let work = tempfile::tempdir().map_err(|_| fail("WRITE"))?;
    let progress_file = work.path().join("progress.txt");
    let partial = folder.join(format!(
        ".export-{}-{}.partial.mp4",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let command = build(&progress_file, &partial);
    let timeout = Duration::from_secs(900 + (seconds * 30.0) as u64);
    let total = seconds.max(0.001);
    let result = std::thread::scope(|scope| {
        let worker = scope.spawn(|| run_tool(command, timeout, cancel, None));
        while !worker.is_finished() {
            if let Some(done) = std::fs::read_to_string(&progress_file)
                .ok()
                .and_then(|t| progress_seconds(&t))
            {
                progress((done / total).clamp(0.0, 0.99));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        worker.join().unwrap_or_else(|_| Err(fail("FFMPEG")))
    });
    if let Err(e) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(
            if cancel.load(Ordering::Relaxed) || e.starts_with("AUDIO_CANCELLED") {
                fail("CANCELLED")
            } else if e.starts_with("VIDEO_TOOL_MISSING") {
                fail("TOOL")
            } else {
                fail("FFMPEG")
            },
        );
    }
    for name in fresh_names(target) {
        match std::fs::hard_link(&partial, &name) {
            Ok(()) => {
                let _ = std::fs::remove_file(&partial);
                progress(1.0);
                return Ok(name);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => break,
        }
    }
    let _ = std::fs::remove_file(&partial);
    Err(fail("WRITE"))
}

/// A fresh preview still in the app cache folder `name` (the last eight are kept).
pub fn preview_file(cache: &Path, name: &str) -> std::io::Result<PathBuf> {
    let dir = cache.join(name);
    std::fs::create_dir_all(&dir)?;
    let mut old: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)?
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    old.sort();
    for (_, p) in old.iter().rev().skip(7) {
        let _ = std::fs::remove_file(p);
    }
    Ok(dir.join(format!("preview-{}.png", uuid::Uuid::new_v4().simple())))
}
