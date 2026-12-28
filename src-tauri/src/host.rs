//! What the desktop app and the server do alike: share the services, start them, end them.
use std::path::Path;
use tauri::Manager;

/// Adds every shared service to a host's builder. A service missing here is missing in both.
/// The hosts differ only in where saved provider keys are kept.
#[macro_export]
macro_rules! manage_services {
    ($builder:expr, $auth:expr) => {
        $builder
            .manage($crate::install::Engine::default())
            .manage($crate::FolderOperations::default())
            .manage($crate::jobs::Jobs::default())
            .manage($crate::projects::Projects::default())
            .manage($auth.restore_saved())
            .manage($crate::downloads::DownloadEngine::default())
            .manage($crate::ModelScanEngine::default())
    };
}

/// Starts the services; `data` is the DEAS data folder, `None` when it cannot be located.
pub fn start(app: &tauri::AppHandle, data: Option<&Path>) {
    let jobs = app.state::<crate::jobs::Jobs>();
    // The shared Engine Arc is the only authority admissions may consult for owned
    // backends and environments.
    crate::bind_resource_authority(app.state::<crate::install::Engine>().inner().clone());
    match data {
        Some(path) => {
            // On the very first start nothing has made the folder yet, and the log would stay unsaved.
            let _ = std::fs::create_dir_all(path);
            // Central Logs survive a restart: read the previous session's tail back, then
            // mirror every entry into <app data>/deas-log.jsonl (issue #69).
            crate::logs::attach_data_dir(path);
            crate::media_index::attach(path);
            crate::logs::push(
                crate::logs::Source::Deas,
                "INFO: Logs session start; the log file in the DEAS data folder is read back and appended, so a restart keeps earlier diagnostics",
            );
            jobs.initialize_history(path);
            app.state::<crate::downloads::DownloadEngine>().attach(path);
            // The in-app VRAM free toggle seeds from the guard file at boot —
            // the same file the panel writes and the runtime seam flips; an
            // absent or refused file leaves the shipped default (off).
            crate::agent_api::init_free_on_render(path);
            crate::agent_api::start_if_enabled(app, path);
        }
        None => jobs.initialize_history_unavailable(),
    }
    crate::monitoring::spawn_job_sampler(jobs.inner().clone());
}

/// Ends what DEAS started. Safe to call more than once.
pub fn stop(app: &tauri::AppHandle) {
    app.state::<crate::jobs::Jobs>().cancel_audio_stages();
    crate::native_audio_enhance_install_cancel();
    crate::audio_enhance::shutdown();
    app.state::<crate::install::Engine>().shutdown_backend();
    let _ = app.state::<crate::downloads::DownloadEngine>().cancel();
}
