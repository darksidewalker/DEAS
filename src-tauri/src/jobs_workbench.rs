//! Workbench opt-in: each Run owns an existing exclusive lifecycle, never a deferred FIFO.
use super::*;

const WORKBENCH_LIMIT: usize = 20;
pub(super) const MAX_ADMISSION_EPOCH: u64 = (1_u64 << 53) - 1;

/// Pick the queue row a full Workbench should evict to admit one more job. A plain Run
/// takes the oldest terminal row. An Auto Refine chain does the same for foreign rows so
/// a full 20-entry queue can no longer lock the feature out ([issue #77]); its own
/// submitted passes and the source row stay protected, and terminal SAM intermediates
/// remain first in line either way.
pub(super) fn evict_index(session: &Session, auto_refine: bool) -> Option<usize> {
    let candidate = |job: &Job, prefer_sam: bool| -> bool {
        if !job.terminal() {
            return false;
        }
        if !auto_refine {
            return true;
        }
        let sam = job.plan.intent["recipeId"] == "sam3-mask";
        if sam {
            return true;
        }
        if prefer_sam {
            return false;
        }
        !(session
            .auto_refine_passes
            .iter()
            .any(|pass| pass == &job.id)
            || session.auto_refine_source.as_deref() == Some(job.id.as_str()))
    };
    for prefer_sam in [true, false] {
        if !auto_refine && prefer_sam {
            continue;
        }
        for (index, entry) in session.workbench.iter().enumerate() {
            if entry
                .lock()
                .ok()?
                .job
                .as_ref()
                .is_some_and(|job| candidate(job, prefer_sam))
            {
                return Some(index);
            }
        }
    }
    None
}

// Fixed categories keep the shared limiter bounded without hiding a different failure.
static WORKBENCH_FAILURE_LAST: Mutex<std::collections::BTreeMap<&'static str, std::time::Instant>> =
    Mutex::new(std::collections::BTreeMap::new());

/// Test-only: log assertions run in one process sharing this limiter.
#[cfg(test)]
pub(super) fn reset_workbench_failure_logging() {
    WORKBENCH_FAILURE_LAST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

fn failure_category(error: &str) -> &'static str {
    match error.split(':').next().unwrap_or_default() {
        "MODEL_FAMILY_MISMATCH" => return "model-family",
        "MODEL_COMPONENT_MISMATCH" => return "model-component",
        "MODEL_INTEGRITY_INVALID" | "MODEL_METADATA_INVALID" => return "model-integrity",
        _ => {}
    }
    if error.starts_with("MODEL_") {
        "model-validation"
    } else if error.starts_with("AUDIO_") {
        "audio-validation"
    } else if error == "Explicit Workbench submission confirmation is required" {
        "confirmation"
    } else if [
        "Invalid Workbench admission epoch",
        "Stale Workbench admission epoch",
        "Workbench Stop",
        "Workbench preparation discarded",
        "Workbench queue capacity",
        "Auto Refine owns Workbench",
        "An exclusive diagnostic operation",
    ]
    .iter()
    .any(|prefix| error.starts_with(prefix))
    {
        "admission"
    } else if error.starts_with("Invalid ")
        || error.starts_with("Missing ")
        || error.starts_with("Unsupported ")
        || error.starts_with("Expected ")
    {
        "intent-validation"
    } else {
        "preparation"
    }
}

impl Session {
    pub(super) fn workbench_busy(&self) -> Result<bool, String> {
        if self.stop.is_some() || self.auto_refine {
            return Ok(true);
        }
        for held in &self.workbench {
            if held.lock()?.job.as_ref().is_none_or(|job| !job.terminal()) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Torch Compile's default `inductor` backend generates Triton kernels on the GPU. Refuse it before any
/// upload when the job targets the owned GPU backend and that environment has no usable Triton;
/// external and CPU backends (`owned_triton = None`) are not judged here. `unsafe_attention` is the
/// same owned environment answering for itself: its saved startup selects an attention kernel Dynamo
/// cannot trace, so compiling dies inside the sampler whatever Triton is installed.
pub(crate) fn validate_compile_triton(
    intent: &Value,
    owned_triton: Option<bool>,
    unsafe_attention: bool,
) -> Result<(), String> {
    if intent["options"]["compile"].as_str() != Some("inductor") {
        return Ok(());
    }
    if owned_triton == Some(false) {
        return Err("Torch Compile (inductor) needs Triton, which this owned environment does not have for its GPU; run Backend → Upgrade to install it, or choose another compile backend or Off".into());
    }
    if unsafe_attention {
        return Err("Torch Compile (inductor) cannot run while this backend starts with Comfy Kitchen attention: Torch Dynamo cannot trace that kernel, and the run dies inside the sampler. Choose another compile backend or Off, or pick another Attention backend under Backend → Startup optimizations (the Speed+ preset selects Comfy Kitchen)".into());
    }
    Ok(())
}

impl Jobs {
    /// True while a held Workbench job is not terminal or a Stop is settling; updates must wait.
    pub(crate) fn workbench_busy(&self) -> Result<bool, String> {
        self.lock()?.workbench_busy()
    }
    pub(super) fn workbench_job(&self, id: &str) -> Result<Option<Arc<Jobs>>, String> {
        for held in &self.lock()?.workbench {
            if held.lock()?.job.as_ref().is_some_and(|job| job.id == id) {
                return Ok(Some(held.clone()));
            }
        }
        // F1 (manager-approved narrow stock fence, E14/§14.6): the agent drain's
        // rows live in the ROOT session's current job (API-DESIGN 4.4 scoped
        // cancel + the §10 unknown-row law), so a workbench-only scan can never
        // reach them. After the workbench scan misses, resolve the id against the
        // root session's current job — the SAME Session.job the UI's job_current
        // reads. `Jobs` clones share the Arc'd session, so the returned handle
        // mutates the root session in place; a non-matching id still answers the
        // stock Unknown refusal unchanged.
        if self.lock()?.job.as_ref().is_some_and(|job| job.id == id) {
            return Ok(Some(Arc::new(self.clone())));
        }
        Ok(None)
    }

    pub(super) fn workbench_current(&self) -> Result<Value, String> {
        let session = self.lock()?;
        let mut jobs = Vec::new();
        let mut preparing = 0;
        for held in &session.workbench {
            let held = held.lock()?;
            if held.job.is_some() {
                jobs.push(held.snapshot());
            } else {
                preparing += 1;
            }
        }
        Ok(
            json!({"jobs":jobs,"preparing":preparing,"capacity":WORKBENCH_LIMIT,"stopAvailable":true,"admissionEpoch":session.admission_epoch,"stopping":session.stop.is_some(),"autoRefining":session.auto_refine}),
        )
    }

    pub(super) async fn workbench_poll(&self) -> Result<Value, String> {
        use futures_util::{stream, StreamExt};
        let Ok(guard) = self.2.clone().try_lock_owned() else {
            return self.workbench_current();
        };
        let mut pending = Vec::new();
        for held in &self.lock()?.workbench {
            let session = held.lock()?;
            if let Some(job) = session
                .job
                .as_ref()
                .filter(|j| !j.terminal() && !j.submitting)
            {
                pending.push((held.clone(), job.id.clone()));
            }
        }
        // Finish even if the IPC waiter disappears: status must clear its per-job polling flag.
        tokio::spawn(async move {
            let _guard = guard;
            let results = stream::iter(pending)
                .map(|(held, id)| async move { held.workbench_status(id).await })
                .buffer_unordered(WORKBENCH_LIMIT)
                .collect::<Vec<_>>()
                .await;
            // Transport errors become unknown in status; storage errors cannot short-circuit peers.
            for result in results {
                result?;
            }
            Ok::<(), String>(())
        })
        .await
        .map_err(|_| "Workbench polling task failed")??;
        self.workbench_current()
    }

    async fn workbench_status(&self, job_id: String) -> Result<Value, String> {
        let before = self.current()?;
        let result = self.status(job_id).await?;
        if before["state"] != result["state"] || before["error"] != result["error"] {
            report_job("status", &result);
        }
        Ok(result)
    }

    pub(super) async fn status_for(&self, job_id: String) -> Result<Value, String> {
        if let Some(held) = self.workbench_job(&job_id)? {
            return held.workbench_status(job_id).await;
        }
        self.status(job_id).await
    }

    #[cfg(test)]
    pub(super) async fn workbench_run(
        &self,
        base_url: String,
        intent: Value,
        confirmed: bool,
        admission_epoch: u64,
        engine: Option<&crate::install::Engine>,
    ) -> Result<Value, String> {
        self.workbench_run_as(base_url, intent, confirmed, admission_epoch, engine, None)
            .await
    }

    /// `ticket` lets the caller withdraw this Run while it still waits for its turn.
    pub(super) async fn workbench_run_as(
        &self,
        base_url: String,
        intent: Value,
        confirmed: bool,
        admission_epoch: u64,
        engine: Option<&crate::install::Engine>,
        ticket: Option<String>,
    ) -> Result<Value, String> {
        let result = self
            .workbench_run_inner(
                base_url,
                intent,
                confirmed,
                admission_epoch,
                engine,
                false,
                ticket,
            )
            .await;
        match &result {
            Ok(job) => report_job("run", job),
            Err(error) => {
                let category = failure_category(error);
                let mut last = WORKBENCH_FAILURE_LAST
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if last
                    .get(category)
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(60))
                {
                    last.insert(category, std::time::Instant::now());
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!("ERROR: Workbench run: category={category}; preparation or admission failed; see operation result (repeats limited to once per minute per category)"),
                    );
                }
            }
        }
        result
    }

    pub(super) async fn workbench_auto_refine_run(
        &self,
        base_url: String,
        intent: Value,
        admission_epoch: u64,
        engine: &crate::install::Engine,
    ) -> Result<Value, String> {
        let result = self
            .workbench_run_inner(
                base_url,
                intent,
                true,
                admission_epoch,
                Some(engine),
                true,
                None,
            )
            .await;
        if let Ok(job) = &result {
            report_job("auto-refine", job);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn workbench_run_inner(
        &self,
        base_url: String,
        intent: Value,
        confirmed: bool,
        admission_epoch: u64,
        engine: Option<&crate::install::Engine>,
        auto_refine: bool,
        ticket: Option<String>,
    ) -> Result<Value, String> {
        if !confirmed {
            return Err("Explicit Workbench submission confirmation is required".into());
        }
        if admission_epoch > MAX_ADMISSION_EPOCH {
            return Err(
                "Invalid Workbench admission epoch; expected a nonnegative JavaScript safe integer"
                    .into(),
            );
        }
        let plan_backend = engine
            .and_then(|e| e.approved_plan())
            .map(|p| p.request.backend);
        crate::jobs_video_post::validate_rtx_hardware(&intent, plan_backend.as_ref())?;
        // The still arm's `rtxPost` is NGX-only by definition: the same plan fact gates it (mirror of the
        // agent door's fill_plane call), so a Studio row refuses before any card is spent.
        if intent.get("rtxPost").is_some() {
            crate::jobs_video_post::validate_rtx_hardware_still(plan_backend.as_ref())?;
        }
        validate_compile_triton(
            &intent,
            engine.and_then(|e| e.owned_triton(&base_url)),
            engine
                .map(|e| e.owned_compile_unsafe_attention(&base_url))
                .unwrap_or(false),
        )?;
        let held = Arc::new(Jobs(
            Arc::new(Mutex::new(Session {
                studio: true,
                ticket,
                ..Session::default()
            })),
            Arc::default(),
            Arc::default(),
            self.3.clone(),
            self.4.clone(),
        ));
        {
            let mut session = self.lock()?;
            if session.auto_refine && !auto_refine {
                return Err(
                    "Auto Refine owns Workbench admission until its serial operation finishes"
                        .into(),
                );
            }
            if session.stop.is_some() {
                return Err("Workbench Stop is in progress; no admission".into());
            }
            // Stop advances this fence under the same lock, even when its IPC waiters disappear.
            if admission_epoch != session.admission_epoch {
                return Err(
                    "Stale Workbench admission epoch; read current state before a new Run".into(),
                );
            }
            if session.preparing.is_some() || session.job.as_ref().is_some_and(|j| !j.terminal()) {
                return Err("An exclusive diagnostic operation is in flight or unknown".into());
            }
            if session.workbench.len() == WORKBENCH_LIMIT {
                let index = evict_index(&session, auto_refine).ok_or(
                    "Workbench queue capacity reached; active and unknown jobs are retained",
                )?;
                session.workbench.remove(index);
            }
            session.workbench.push(held.clone());
        }
        let jobs = self.clone();
        // The reload leg's root: stamp the approved environment's root on the held
        // session so the Job built at submit carries it (the reload-after-render
        // seam reads it). Stamped before the spawn, so the submit cannot race it.
        crate::jobs::note_llm_root(&held, engine);
        let media_root = engine.and_then(|engine| {
            crate::validate_base_url(&base_url)
                .ok()
                .and_then(|base| job_outputs::MediaRoot::for_intent(engine, base.as_str(), &intent))
        });
        let model_roots = engine
            .map(|engine| LocalModels::owned(engine, &base_url))
            .unwrap_or_default();
        // The i2i canvas wall rides the same prepared path as the queue plane, so
        // the workbench threads the running backend's snapshotted input root too.
        let input_root = engine.and_then(|engine| engine.backend.status().input_root);
        // Admission owns preparation/submission even when its IPC waiter is cancelled.
        tokio::spawn(async move {
            jobs.workbench_execute(
                held,
                base_url,
                intent,
                media_root,
                model_roots,
                input_root.as_deref(),
            )
            .await
        })
        .await
        .map_err(|_| "Workbench Run task failed")?
    }

    /// Record a job submitted by the in-flight Auto Refine chain so the eviction path
    /// protects it (and only it) among the chain's rows.
    pub(super) fn refine_note(&self, id: &str) -> Result<(), String> {
        let mut session = self.lock()?;
        if session.auto_refine && !session.auto_refine_passes.iter().any(|pass| pass == id) {
            session.auto_refine_passes.push(id.to_owned());
        }
        Ok(())
    }

    /// Auto Refine keeps the source row and every submitted non-SAM pass of the current
    /// chain, but foreign terminal history is evictable exactly like a plain Run, so a
    /// full Workbench queue cannot lock the feature out ([issue #77]). Non-terminal rows
    /// and terminal SAM intermediates keep their previous roles.
    pub(super) fn refine_slots_ok(&self, passes: usize) -> Result<(), String> {
        let session = self.lock()?;
        let occupied = session
            .workbench
            .iter()
            .filter(|held| {
                held.lock()
                    .map(|state| match state.job.as_ref() {
                        None => true,
                        Some(job) if !job.terminal() => true,
                        Some(job) if job.plan.intent["recipeId"] == "sam3-mask" => false,
                        Some(job) => {
                            session
                                .auto_refine_passes
                                .iter()
                                .any(|pass| pass == &job.id)
                                || session.auto_refine_source.as_deref() == Some(job.id.as_str())
                        }
                    })
                    .unwrap_or(true)
            })
            .count();
        if occupied + passes > WORKBENCH_LIMIT {
            return Err(format!(
                "Auto Refine needs {} retained queue slots but only {} are free; reduce targets or masks",
                passes,
                WORKBENCH_LIMIT - occupied
            ));
        }
        Ok(())
    }

    async fn workbench_execute(
        &self,
        held: Arc<Jobs>,
        base_url: String,
        intent: Value,
        media_root: Option<job_outputs::MediaRoot>,
        model_roots: Vec<std::path::PathBuf>,
        input_root: Option<&std::path::Path>,
    ) -> Result<Value, String> {
        let plan = match held
            .prepare_with_models(base_url, intent, model_roots, input_root)
            .await
        {
            Ok(plan) => plan,
            Err(error) => {
                self.lock()?
                    .workbench
                    .retain(|entry| !Arc::ptr_eq(entry, &held));
                return Err(error);
            }
        };
        if let Some(plan) = held.lock()?.plan.as_mut() {
            plan.media_root = media_root;
        }
        let result = held
            .submit(plan["id"].as_str().unwrap().to_owned(), true)
            .await;
        if result.is_err() && held.lock()?.job.is_none() {
            self.lock()?
                .workbench
                .retain(|entry| !Arc::ptr_eq(entry, &held));
        }
        result
    }
}

pub(super) fn report_job(operation: &str, job: &Value) {
    // Never forward backend errors, prompts, filenames or endpoints to the shared log.
    let level = if matches!(job["state"].as_str(), Some("unknown" | "failed")) {
        "ERROR"
    } else {
        "INFO"
    };
    crate::logs::push(
        crate::logs::Source::Deas,
        &format!(
            "{level}: Workbench {operation}: job={} state={}",
            job["id"].as_str().unwrap_or("unknown"),
            job["state"].as_str().unwrap_or("unknown")
        ),
    );
}

/// One explicit Run prepares and immediately submits an immutable native intent.
#[tauri::command]
pub async fn native_workbench_run(
    state: tauri::State<'_, Jobs>,
    engine: tauri::State<'_, crate::install::Engine>,
    base_url: String,
    intent: Value,
    confirmed: bool,
    admission_epoch: u64,
    ticket: Option<String>,
) -> Result<Value, String> {
    // The in-app LLM cycle word's enforcement: with the word ON the chat LLM is
    // unloaded off this PC's card BEFORE the render lands, so the picture gets the
    // VRAM. Awaited, never erroring: `free_llm` answers `Freed{skipped}` for
    // remote/local/absent, and the word OFF is a silent no-op. Gated on `confirmed`
    // and the cycle fence so a refused or cycle-owned submit never unloads for nothing.
    crate::jobs::gate_llm_cycle_for_submit(confirmed, Some(&engine)).await;
    state
        .workbench_run_as(
            base_url,
            intent,
            confirmed,
            admission_epoch,
            Some(&engine),
            ticket,
        )
        .await
}

/// Refresh only held Workbench jobs; no submission, cancellation, or diagnostic polling.
#[tauri::command]
pub async fn native_workbench_poll(state: tauri::State<'_, Jobs>) -> Result<Value, String> {
    state.workbench_poll().await
}

/// Session recovery only: no backend requests, automatic retries, or cancellation.
#[tauri::command]
pub fn native_workbench_current(state: tauri::State<'_, Jobs>) -> Result<Value, String> {
    state.workbench_current()
}
