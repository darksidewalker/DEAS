//! Native-owned optional audio stage; backend completion is not job completion.
#[cfg(test)]
#[path = "jobs_audio_post_tests.rs"]
mod tests;
use super::*;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) fn settings(
    intent: &Value,
) -> Result<Option<crate::audio_enhance::AudioSettings>, String> {
    let Some(value) = intent.get("audioEnhance") else {
        return Ok(None);
    };
    if !matches!(
        intent["recipeId"].as_str(),
        Some("video-generation" | "music-generation" | "video-enhance")
    ) {
        return Err("AUDIO_INTENT: Audio enhancement requires video or music".into());
    }
    let settings: crate::audio_enhance::AudioSettings = serde_json::from_value(value.clone())
        .map_err(|_| "AUDIO_SETTINGS: Expected {mode: clean|deep|stems, profile: mix|speech}")?;
    if !matches!(settings.mode.as_str(), "clean" | "deep" | "stems")
        || !matches!(settings.profile.as_str(), "mix" | "speech")
        || (settings.mode == "deep" && settings.profile != "speech")
    {
        return Err("AUDIO_SETTINGS: Deep is speech-only; select a supported mode/profile".into());
    }
    Ok(Some(settings))
}

impl Jobs {
    /// Cancel only this app's native post-processing before its owned runtime shuts down.
    pub fn cancel_audio_stages(&self) {
        if let Ok(mut session) = self.lock() {
            session.stop_requested = true;
            if let Some(cancel) = &session.audio_post {
                cancel.store(true, Ordering::Relaxed);
            }
            for held in &session.workbench {
                if let Ok(mut entry) = held.lock() {
                    entry.stop_requested = true;
                    if let Some(cancel) = &entry.audio_post {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
    }

    pub(super) fn start_audio_observer(&self) {
        let jobs = self.clone();
        tokio::spawn(async move {
            let mut delay = 250;
            loop {
                let id = match jobs.lock() {
                    Ok(session) => match session.job.as_ref() {
                        Some(job) if !job.terminal() && !session.stop_requested => job.id.clone(),
                        _ => break,
                    },
                    Err(_) => break,
                };
                let recovered = jobs
                    .status(id)
                    .await
                    .is_ok_and(|snapshot| snapshot["state"] != "unknown");
                delay = if recovered {
                    250
                } else {
                    (delay * 2).min(5000)
                };
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
        });
    }

    pub(super) fn start_audio_post(&self, job: Job, cancel: Arc<AtomicBool>) {
        let started = std::time::Instant::now();
        log(&job.id, "start", 0, started.elapsed());
        let jobs = self.clone();
        tokio::spawn(async move {
            let id = job.id.clone();
            let worker_cancel = cancel.clone();
            let result = tokio::task::spawn_blocking(move || {
                let mut outputs = job.outputs.clone();
                for output in &mut outputs {
                    output["role"] = json!("original");
                }
                let result = process(&job, &worker_cancel, &mut outputs);
                if result.is_ok() && outputs.len() == job.outputs.len() {
                    // A video without audio is a true no-op, including its existing output roles.
                    outputs = job.outputs.clone();
                }
                (outputs, result)
            })
            .await;
            let Ok(mut session) = jobs.lock() else { return };
            let Some(job) = session.job.as_mut().filter(|job| job.id == id) else {
                return;
            };
            match result {
                Ok((outputs, result)) => {
                    job.outputs = outputs;
                    let result = if cancel.load(Ordering::Relaxed) {
                        Err("AUDIO_CANCELLED: Audio stage cancelled; original preserved".into())
                    } else {
                        result
                    };
                    match result {
                        Ok(()) => {
                            job.state = "succeeded";
                            job.error = None;
                        }
                        Err(error) => {
                            job.state = if error.starts_with("AUDIO_CANCELLED:") {
                                "cancelled"
                            } else {
                                "failed"
                            };
                            job.error = Some(error);
                        }
                    }
                }
                Err(_) => {
                    job.state = "failed";
                    job.error = Some("AUDIO_WORKER: Audio stage failed; original preserved".into());
                }
            }
            log(&id, job.state, 0, started.elapsed());
            job.history_outputs = job.outputs.clone();
            job.stop_observer_if_terminal();
            jobs.3.observe(job);
            workbench::report_job("audio-post", &job.snapshot());
            session.audio_post = None;
            session.retain_completed();
        });
    }
}

fn process(job: &Job, cancel: &AtomicBool, outputs: &mut Vec<Value>) -> Result<(), String> {
    // Issue #92: the stage — not the finished backend run — is what is still executing, so it reports the
    // milliseconds it has actually processed into the job's shared snapshot (queue and TVE panel).
    let report = |value: u64, max: u64| job.report_post_progress(value, max);
    let settings = settings(&job.plan.intent)?.ok_or("AUDIO_SETTINGS: Missing audio stage")?;
    let root = job
        .plan
        .media_root
        .as_ref()
        .and_then(job_outputs::MediaRoot::current_path)
        .ok_or("AUDIO_SOURCE: Automatic enhancement requires an unchanged owned media root")?;
    let canonical_root =
        std::fs::canonicalize(root).map_err(|_| "AUDIO_SOURCE: Root unavailable")?;
    let candidates: Vec<_> = job
        .outputs
        .iter()
        .filter(|output| {
            output["role"] != "original"
                && output["filename"].as_str().is_some_and(|name| {
                    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                    [
                        "mp4", "mkv", "webm", "mov", "flac", "wav", "mp3", "ogg", "opus", "m4a",
                    ]
                    .contains(&ext.as_str())
                })
        })
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Err("AUDIO_SOURCE: No encoded audio/video product; original preserved".into());
    }
    if outputs.len() + candidates.len() > 64 {
        return Err("AUDIO_OUTPUTS: Too many paired products; originals preserved".into());
    }
    for output in candidates {
        if cancel.load(Ordering::Relaxed) {
            return Err("AUDIO_CANCELLED: Audio stage cancelled; original preserved".into());
        }
        let source = root.join(output["subfolder"].as_str().unwrap_or("")).join(
            output["filename"]
                .as_str()
                .ok_or("AUDIO_SOURCE: Missing filename")?,
        );
        let canonical =
            std::fs::canonicalize(&source).map_err(|_| "AUDIO_SOURCE: Output unavailable")?;
        if !canonical.starts_with(&canonical_root) {
            return Err("AUDIO_SOURCE: Output escaped owned root".into());
        }
        let source_file = crate::video_post::open_source(&source)?;
        let source_identity = crate::video_post::identity(&source_file)?;
        let source_extension = source
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        // The source's container (Input::muxer) survives enhancement; audio-only gets FLAC.
        let extension = if ["mp4", "mov", "mkv", "webm"].contains(&source_extension.as_str()) {
            source_extension.as_str()
        } else {
            "flac"
        };
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("AUDIO_SOURCE: Missing source stem")?;
        // Anchor the resolved directory: the owned media root may itself sit behind a
        // symlinked folder (a bookmarked output root), which the strict walk would refuse.
        let parent = crate::downloads::fs::Anchor::open(
            canonical.parent().ok_or("AUDIO_SOURCE: Missing parent")?,
        )?;
        let stage_name = format!(".deas-audio-stage-{}.{}", uuid::Uuid::new_v4(), extension);
        let stage: PathBuf = canonical.with_file_name(&stage_name);
        // The automatic stage never interrupts other work: a busy compute gate or busy
        // owned queue defers it; after bounded waits the baseline stays and the stage fails.
        let mut attempt = 0_u8;
        let started = std::time::Instant::now();
        let processed_stage = loop {
            match crate::audio_enhance::process_file(
                &source,
                &stage,
                &settings,
                cancel,
                crate::audio_enhance::Operation::Job(uuid::Uuid::parse_str(&job.id).ok()),
                Some(&report),
            ) {
                Ok(_) => break Ok(()),
                Err(error)
                    if error.contains("RESOURCE_BUSY")
                        && attempt < 6
                        && !cancel.load(Ordering::Relaxed) =>
                {
                    attempt += 1;
                    log(&job.id, "retry-resource-busy", attempt, started.elapsed());
                    std::thread::sleep(Duration::from_secs(5));
                }
                Err(error) if extension != "flac" && error.starts_with("AUDIO_NO_STREAM:") => {
                    break Err(error)
                }
                Err(error) => break Err(error),
            }
        };
        if let Err(error) = processed_stage {
            if extension != "flac" && error.starts_with("AUDIO_NO_STREAM:") {
                log(&job.id, "skip-no-audio", attempt, started.elapsed());
                continue;
            }
            return Err(error);
        }
        let staged = crate::video_post::open_source(&stage)?;
        let published = (|| {
            for counter in 1..=99_999 {
                if cancel.load(Ordering::Relaxed) {
                    return Err("AUDIO_CANCELLED: Audio stage cancelled; original preserved".into());
                }
                job.plan
                    .media_root
                    .as_ref()
                    .and_then(job_outputs::MediaRoot::current_path)
                    .ok_or("AUDIO_SOURCE: Owned media root changed before publication")?;
                parent.validate_directory(false)?;
                if crate::video_post::identity(&source_file)? != source_identity
                    || crate::video_post::identity(&crate::video_post::open_source(&source)?)?
                        != source_identity
                {
                    return Err("AUDIO_CHANGED: Source changed before publication".into());
                }
                if !parent.owns_partial(&stage_name, &staged) {
                    return Err("AUDIO_OUTPUT: Staged output changed".into());
                }
                let suffix = if counter == 1 {
                    String::new()
                } else {
                    format!("-{counter:05}")
                };
                let filename = format!("{stem}-audio-enhanced{suffix}.{extension}");
                match parent.publish(&stage_name, &filename) {
                    Ok(()) => return Ok(filename),
                    // Retry only a real name collision while we still own the encoded stage.
                    Err(_)
                        if parent.owns_partial(&stage_name, &staged)
                            && std::fs::symlink_metadata(stage.with_file_name(&filename))
                                .is_ok() => {}
                    Err(error) => return Err(error),
                }
            }
            Err("AUDIO_OUTPUT: No free enhanced filename".into())
        })();
        if parent.owns_partial(&stage_name, &staged) {
            parent.remove_partial(&stage_name);
        }
        let filename = published?;
        let mut processed = output;
        processed["filename"] = json!(filename);
        processed["format"] = json!(match extension {
            "flac" => "audio/flac",
            "mp4" => "video/mp4",
            "mov" => "video/quicktime",
            "webm" => "video/webm",
            _ => "video/x-matroska",
        });
        processed["role"] = json!("processed");
        outputs.insert(0, processed);
    }
    Ok(())
}

fn log(id: &str, outcome: &str, attempt: u8, elapsed: Duration) {
    let id = uuid::Uuid::parse_str(id).map_or_else(|_| "none".into(), |id| id.to_string());
    let severity = if outcome == "failed" { "ERROR" } else { "INFO" };
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "{severity}: origin=audio-post job={id} outcome={outcome} elapsed_ms={} attempt={attempt}",
            elapsed.as_millis()
        ),
    );
}
