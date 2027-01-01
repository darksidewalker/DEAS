#[cfg(all(feature = "desktop", feature = "server"))]
compile_error!("choose one host: build the server with --no-default-features --features server");
#[cfg(not(any(feature = "desktop", feature = "server")))]
compile_error!("choose a host: the feature `desktop` or `server`");

// The server build binds a small stand-in under the name the services already use, so there is
// one source for both hosts (PLAN B-01).
#[cfg(all(feature = "server", not(feature = "desktop")))]
extern crate deas_headless as tauri;
// File dialogs go to the browser.
#[cfg(all(feature = "server", not(feature = "desktop")))]
extern crate deas_headless as rfd;

pub mod agent_api;
pub(crate) mod amd;
pub mod analysis;
pub mod analysis_convert;
pub mod analysis_describe;
pub mod analysis_frames;
pub mod analysis_taggers;
pub mod audio_enhance;
mod audio_runtime;
pub mod mimic_describe;
pub(crate) mod openai_api;
mod resources;
pub use audio_enhance::{
    native_audio_enhance_cancel, native_audio_enhance_capabilities, native_audio_enhance_export,
};
pub use audio_runtime::{
    native_audio_enhance_install, native_audio_enhance_install_cancel,
    native_audio_enhance_install_status,
};
pub use resources::bind_resource_authority;
pub mod auth;
pub mod themes;
pub use themes::{
    native_theme_editor, native_theme_folders, native_theme_packs, native_theme_read,
    native_theme_write,
};
pub mod spellcheck;
pub mod video;
pub mod video_post;
pub mod video_post_source;
pub use video_post::{native_video_post_inspect, native_video_post_inspect_path};
pub use video_post_source::native_video_post_upload;
#[cfg(windows)]
pub(crate) mod win;
pub use auth::{
    native_auth_remove, native_auth_restore, native_auth_set, native_auth_status,
    native_auth_verify,
};
pub mod downloads;
pub use downloads::models::background::{
    native_model_scan_start, native_model_scan_status, ModelScanEngine,
};
pub use downloads::models::files::native_model_files_change;
pub use downloads::models::{
    native_model_edit_lora, native_model_family_write, native_model_family_write_many,
    native_model_info, native_model_link, native_models_civitai_ids, native_models_reachable,
    native_models_scan,
};
pub use downloads::{
    native_download_browse, native_download_cancel, native_download_catalog,
    native_download_clear_queue, native_download_import_catalog, native_download_plan,
    native_download_resume, native_download_start, native_download_start_queue,
    native_download_status,
};
pub use recipe_profiles::{
    native_model_stamps, native_recipe_profile_export, native_recipe_profile_import,
};
pub mod api;
pub use api::native_negotiate_api;
mod exact_size;
pub(crate) mod host_memory;
pub mod jobs;
pub mod jobs_clip_refine;
pub mod jobs_derope;
pub mod jobs_face_refine;
pub mod jobs_multi_pass;
pub mod jobs_music;
pub mod jobs_sam3;
pub mod jobs_sam3_video;
pub mod jobs_video;
pub mod jobs_video_post;
mod overdrive;
pub use jobs::{
    native_auto_refine, native_dial_catalog, native_dial_make_models, native_dial_make_status,
    native_dial_make_submit, native_dial_preset_load, native_dial_preset_save, native_dial_presets,
    native_h3_refmod_cancel, native_h3_refmod_contents, native_h3_refmod_decode,
    native_h3_refmod_decode_status, native_h3_refmod_keep, native_h3_refmod_status,
    native_h3_refmod_submit, native_h3_refmods, native_h3_session, native_h3_video_prepare,
    native_h3_video_upload, native_input_upload, native_job_current, native_job_export,
    native_job_output, native_job_prepare, native_job_status, native_job_submit,
    native_jobs_history, native_jobs_history_outputs, native_logs_history_error,
    native_ltx_session, native_mask_upload, native_mimic_check, native_mimic_figures,
    native_mimic_marks, native_mimic_save, native_workbench_cancel_pending,
    native_workbench_current, native_workbench_interrupt_running, native_workbench_poll,
    native_workbench_run, native_workbench_stop, native_workbench_withdraw,
};
pub mod grid_export;
pub mod grid_store;
pub mod grid_video;
pub mod media_job;
pub mod model_check;
pub mod model_families;
pub mod movie_mix;
pub mod movie_song;
pub mod movie_song_words;
pub mod movie_stitch;
pub mod tve_finish;
pub mod video_assembly;
pub use tve_finish::{
    native_tve_finish_cancel, native_tve_finish_inspect, native_tve_finish_pick_watermark,
    native_tve_finish_plan, native_tve_finish_preview, native_tve_finish_start,
    native_tve_finish_status, native_tve_save_sound,
};
pub mod movie_store;
pub mod isolated_test;
pub mod music_source;
pub(crate) mod ram_reserve;
pub mod recipe_prerequisites;
mod recipe_profiles;
pub mod wildcard;
mod wildcard_packs;
mod wildcard_store;
pub mod window_mode;
pub use music_source::native_music_source_check;
pub use recipe_prerequisites::native_recipe_prerequisites;
pub use wildcard::{
    native_expand_wildcard_packs, native_import_wildcard_pack, native_remove_wildcard_pack,
    native_wildcard_build, native_wildcard_choices, native_wildcard_library, native_wildcard_packs,
};
pub use window_mode::{native_logs_window_error, native_window_read, native_window_write};
pub mod backend;
#[cfg(target_os = "linux")]
pub(crate) mod backend_scope;
pub use backend::{
    native_backend_gpus, native_backend_set_gpu, native_backend_start, native_backend_status,
    native_backend_stop, native_backend_test, native_free_memory,
};
pub mod hardware;
pub mod host;
mod outbound;
#[cfg(all(feature = "server", not(feature = "desktop")))]
pub mod server;
pub use hardware::native_detect_hardware;
pub mod monitoring;
pub use monitoring::native_monitoring_sample;
pub mod projects;
mod publish;
pub use projects::{
    native_project_close, native_project_close_notice, native_project_create,
    native_project_export_package, native_project_import_image, native_project_import_package,
    native_project_open, native_project_save,
};
pub mod directory;
pub use directory::{native_json_open, native_json_save, native_pick_directory};
pub mod media;
mod media_delete;
pub use media_delete::{
    native_media_delete, native_media_trash, native_media_trash_list, native_media_trash_open,
    native_media_trash_restore,
};
pub mod media_export;
pub use media_export::{native_media_export_clean, native_media_export_clean_many};
pub mod media_index;
pub mod media_metadata;
pub use media_index::{
    native_media_index_cancel, native_media_index_get, native_media_index_query,
    native_media_index_restore, native_media_index_scan, native_media_index_set,
    native_media_index_status,
};
mod media_reference;
pub use media::{
    native_media_copy_in, native_media_describe, native_media_folder_create,
    native_media_folder_rename, native_media_list, native_media_move, native_media_paste,
    native_media_reveal, native_media_star, native_media_star_notice, native_media_star_status,
    native_media_thumbnail, native_media_unstar,
};
pub use media_metadata::native_media_metadata;
pub use media_reference::{
    native_media_audio_peaks, native_media_filmstrip, native_media_reference_thumbnail,
};
pub mod token_page;
pub use token_page::{
    native_open_civitai_creator, native_open_civitai_model, native_open_token_page,
    native_open_web_page,
};
// A server is updated from outside; it keeps only the version readout and the documentation refresh.
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub mod app_update;
pub use app_update::{cleanup_previous_update, native_installed_app_version, native_update_docs};
#[cfg(feature = "desktop")]
pub use app_update::{native_app_restart, native_app_update};
// Seen by clippy only in the server build; Tauri's command macro hides it in the desktop one.
#[allow(clippy::items_after_test_module)]
pub mod repo;
pub use repo::{
    native_open_releases, native_open_repo, native_repo_star, native_repo_stars,
    native_update_check,
};
pub mod environment_move;
pub use environment_move::native_environment_move;
pub mod folder_operations;
pub mod presets;
pub mod settings;
pub mod plugin_trust;
pub mod scheduler;
pub use scheduler::{native_job_recover, native_job_schedule};
pub use plugin_trust::native_plugin_trust;
pub mod split;
mod tls_cert;
pub use folder_operations::{native_settings_move, FolderOperations};
pub use presets::{native_presets_invalid, native_presets_read, native_presets_write};
pub use settings::{native_files_present, native_settings_read, native_settings_write};
pub use install::native_features_set;
pub use projects::native_project_revisions;
pub use split::{
    native_discover_compute, native_fetch_outputs, native_firewall_hint, native_remote_models,
    native_split_handshake,
};
#[cfg(feature = "desktop")]
pub mod splash;
pub mod startup;
pub use startup::{native_startup_read, native_startup_write};
pub mod forge;
pub mod llm;
pub use llm::{
    native_forge, native_llm_cancel, native_llm_generate, native_llm_models, native_llm_read,
    native_llm_write,
};
pub mod install_defaults;
pub use install_defaults::native_install_defaults;
pub mod install;
pub mod logs;
mod managed_tools;
pub use install::{
    native_comfy_previous, native_environment_info, native_install_cancel, native_install_open,
    native_install_plan, native_install_repair, native_install_start, native_install_status,
    native_install_unfinished, native_install_update, native_tool_install,
    native_torch_update_check,
};
pub use logs::{
    native_logs, native_logs_beginner_error, native_logs_clear, native_logs_comfy_drop_error,
    native_logs_continuity_join_notice, native_logs_export, native_logs_file,
    native_logs_file_entries, native_logs_library_error, native_logs_media_playback_error,
    native_logs_movie_notice, native_logs_people_image_error, native_logs_prompt_notes_error,
    native_logs_reference_media_error,
};

use reqwest::Url;

// Windows editors (PowerShell `Out-File`, VS Code "UTF-8 with BOM") prefix saved config files
// with a UTF-8 BOM, which `serde_json` rejects; strip it at every user-file parse boundary.
pub(crate) fn strip_bom(text: &str) -> &str {
    text.trim_start_matches('\u{feff}')
}

pub(crate) fn bom_free(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
}

fn validate_base_url(input: &str) -> Result<Url, String> {
    let mut url = Url::parse(input.trim())
        .map_err(|_| "Enter an absolute HTTP or HTTPS backend URL".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("Backend URL must use HTTP or HTTPS and include a host".into());
    }
    let authority_has_credentials = input
        .trim()
        .split_once("://")
        .map(|(_, rest)| {
            rest.split(['/', '\\', '?', '#'])
                .next()
                .unwrap_or("")
                .contains('@')
        })
        .unwrap_or(false);
    if authority_has_credentials
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Backend URL must not contain credentials, a query, or a fragment".into());
    }
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Ok(url)
}

const REQUIRED_NODES: [&str; 2] = ["MiniMaxH3Director", "MiniMaxH3DirectorGuide"];

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendSnapshot {
    pub base_url: String,
    pub node_count: usize,
    pub devices: Vec<String>,
    pub missing_required_nodes: Vec<String>,
    pub capabilities: Vec<String>,
}

fn parse_snapshot(
    base: &Url,
    nodes: &serde_json::Value,
    stats: &serde_json::Value,
    features: Option<&serde_json::Value>,
) -> Result<BackendSnapshot, String> {
    let nodes = nodes
        .as_object()
        .ok_or("object_info must be a JSON object")?;
    if nodes.values().any(|node| !node.is_object()) {
        return Err("object_info contains malformed node definitions".into());
    }
    let reported_devices = stats
        .get("devices")
        .and_then(|v| v.as_array())
        .ok_or("system_stats must include a devices array")?;
    let devices = reported_devices
        .iter()
        .map(|device| {
            device
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| "system_stats contains a device without a name".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut capabilities = match features {
        Some(value) => value
            .as_object()
            .ok_or("features must be a JSON object")?
            .iter()
            .filter(|(_, value)| !value.is_null() && **value != serde_json::Value::Bool(false))
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>(),
        None => vec![],
    };
    capabilities.sort();
    Ok(BackendSnapshot {
        base_url: base.to_string(),
        node_count: nodes.len(),
        devices,
        missing_required_nodes: REQUIRED_NODES
            .iter()
            .filter(|name| !nodes.contains_key(**name))
            .map(|name| (*name).to_owned())
            .collect(),
        capabilities,
    })
}

// Bounds apply even to chunked responses with no Content-Length.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
/// `/object_info` alone gets a larger bound: LoRA and checkpoint names repeat across every loader
/// class, so a big personal library outgrows the shared 16 MiB wall by itself. A reporter with
/// ~4,880 LoRAs could not start the owned backend at all (the same failure underlies the "backend
/// start times out at 120 s" reports in issues #71/#73). 128 MiB is that request's answer, exactly
/// as the reporter asked; every other endpoint keeps the 16 MiB bound.
const MAX_OBJECT_INFO_BYTES: usize = 128 * 1024 * 1024;

fn response_limit(endpoint: &str) -> usize {
    if endpoint == "object_info" || endpoint.starts_with("object_info/") {
        MAX_OBJECT_INFO_BYTES
    } else {
        MAX_RESPONSE_BYTES
    }
}
const LOCAL_DISCOVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);
const DEFAULT_DISCOVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

fn classic_discovery_timeout(base: &Url) -> std::time::Duration {
    if base.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }) {
        LOCAL_DISCOVERY_TIMEOUT
    } else {
        DEFAULT_DISCOVERY_TIMEOUT
    }
}

// Shared probe diagnostics limiter: once per endpoint+code per minute.
static BACKEND_PROBE_LAST: std::sync::Mutex<
    std::collections::BTreeMap<String, std::time::Instant>,
> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Test-only: probe log assertions run in one process sharing this limiter.
#[cfg(test)]
pub fn reset_backend_probe_diagnostics() {
    BACKEND_PROBE_LAST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// Log a repeating backend diagnostic at most once per minute per key.
pub(crate) fn warn_backend_limited(key: &str, text: impl FnOnce() -> String) {
    let mut last = BACKEND_PROBE_LAST.lock().unwrap_or_else(|e| e.into_inner());
    if !last
        .get(key)
        .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60))
    {
        last.insert(key.to_owned(), std::time::Instant::now());
        logs::push(logs::Source::Deas, &text());
    }
}

fn backend_request_error(endpoint: &str, error: reqwest::Error, elapsed_ms: u128) -> String {
    let (code, message) = if error.is_timeout() {
        ("BACKEND_TIMEOUT", "The backend did not respond in time. It may still be starting or busy. Wait briefly and retry; check Backend and Logs if this continues.")
    } else if error.is_connect() {
        ("BACKEND_UNAVAILABLE", "The backend is not reachable. Start it under Backend. If it is already started, wait for readiness and check its address and Logs.")
    } else {
        (
            "BACKEND_REQUEST_FAILED",
            "The backend connection failed or was interrupted. Check Backend and Logs, then retry.",
        )
    };
    // Only the fixed discovery endpoints call this helper; repeated readiness probes share diagnostics.
    warn_backend_limited(&format!("{endpoint}:{code}"), || {
        format!("WARN: backend operation=GET endpoint={endpoint} code={code} elapsed_ms={elapsed_ms}: {} (repeats limited to once per minute)", error.without_url())
    });
    format!("{code}: {message}")
}

/// ComfyUI mirrors every route under `/api` and will remove the bare ones. A finished address stays as it is.
pub(crate) fn api_path(path: &str) -> String {
    let path = path.trim_start_matches('/');
    if path.starts_with("api/") || path.contains("://") {
        path.to_owned()
    } else {
        format!("api/{path}")
    }
}

async fn get_json(
    client: &reqwest::Client,
    base: &Url,
    endpoint: &str,
    optional: bool,
) -> Result<Option<serde_json::Value>, String> {
    let url = base
        .join(&api_path(endpoint))
        .map_err(|_| "Invalid backend endpoint".to_string())?;
    let started = std::time::Instant::now();
    let transport_error =
        |error| backend_request_error(endpoint, error, started.elapsed().as_millis());
    let mut request = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json");
    if optional {
        request = request.timeout(DEFAULT_DISCOVERY_TIMEOUT);
    }
    let mut response = request.send().await.map_err(transport_error)?;
    if optional && response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    // error_for_status doesn't reject redirects, so require a success explicitly.
    if !response.status().is_success() {
        let status = response.status();
        warn_backend_limited(&format!("{endpoint}:HTTP:{status}"), || {
            format!("WARN: backend operation=GET endpoint={endpoint} returned HTTP {status} elapsed_ms={} (repeats limited to once per minute)", started.elapsed().as_millis())
        });
        return Err(format!(
            "BACKEND_HTTP_ERROR: {endpoint} returned HTTP {status}"
        ));
    }
    let limit = response_limit(endpoint);
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(format!(
            "{endpoint} exceeded response size limit ({limit} bytes)"
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        if chunk.len() > limit - body.len() {
            return Err(format!(
                "{endpoint} exceeded response size limit ({limit} bytes)"
            ));
        }
        body.extend_from_slice(&chunk);
    }
    let json = serde_json::from_slice(&body)
        .map_err(|error| format!("{endpoint} returned invalid JSON: {error}"))?;
    let elapsed = started.elapsed();
    if elapsed >= std::time::Duration::from_secs(2) {
        logs::push(logs::Source::Deas, &format!(
            "INFO: backend operation=GET endpoint={endpoint} elapsed_ms={} response_bytes={} (slow response)",
            elapsed.as_millis(), body.len()
        ));
    }
    Ok(Some(json))
}

/// How long the handoff answer below stays acceptable. Only the caller that follows a backend start
/// within this window can use it, and preparation is never served from it afterwards.
pub(crate) const OBJECT_INFO_TTL: std::time::Duration = std::time::Duration::from_secs(10);

type ObjectInfoEntry = (serde_json::Value, std::time::Instant);

fn object_info_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<String, ObjectInfoEntry>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, ObjectInfoEntry>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// A backend start hands its `/object_info` answer to the next DEAS caller of that same backend,
/// once. DEAS asks for the identical body twice in the same cold start (readiness, then Studio's
/// first inspection/prerequisite check), and on slow hosts that answer is the largest cold-start
/// cost measured: ~4 s per answer on the Windows test PC (issue #65) against 0.1 s for the same
/// environment started by hand, on top of a process start that costs the same as bare ComfyUI.
/// Reuse is deliberately single use and never reaches preparation loops: a job must keep being
/// admitted against what the backend lists **now**.
pub(crate) fn take_object_info_handoff(
    base: &Url,
    max_age: std::time::Duration,
) -> Option<serde_json::Value> {
    let cache = object_info_cache();
    let mut guard = cache.lock().ok()?;
    let (_, stored) = guard.get(base.as_str())?;
    if stored.elapsed() > max_age {
        guard.remove(base.as_str());
        return None;
    }
    let (value, _) = guard.remove(base.as_str())?;
    Some(value)
}

pub(crate) fn remember_object_info(base: &Url, value: &serde_json::Value) {
    if let Ok(mut guard) = object_info_cache().lock() {
        guard.retain(|_, (_, stored)| stored.elapsed() <= OBJECT_INFO_TTL);
        guard.insert(
            base.as_str().to_string(),
            (value.clone(), std::time::Instant::now()),
        );
    }
}

/// Drop one backend's handoff, or every handoff (`None`): the node set behind that base URL can now
/// be different (owned backend started/stopped, environment installed or updated), or a caller has
/// already taken the answer.
pub(crate) fn forget_object_info(base: Option<&Url>) {
    let Ok(mut guard) = object_info_cache().lock() else {
        return;
    };
    match base {
        Some(base) => {
            guard.remove(base.as_str());
        }
        None => guard.clear(),
    }
}

/// `GET /object_info` for a backend that is coming up: keep the answer for the caller that follows.
pub(crate) async fn get_object_info_for_backend_start(
    client: &reqwest::Client,
    base: &Url,
) -> Result<serde_json::Value, String> {
    forget_object_info(Some(base));
    let nodes = get_json(client, base, "object_info", false)
        .await?
        .ok_or("Missing object_info response")?;
    remember_object_info(base, &nodes);
    Ok(nodes)
}

/// `GET /object_info`, except that the first caller after a backend start may hand its answer over.
pub(crate) async fn get_object_info(
    client: &reqwest::Client,
    base: &Url,
) -> Result<serde_json::Value, String> {
    if let Some(handoff) = take_object_info_handoff(base, OBJECT_INFO_TTL) {
        warn_backend_limited("object_info:HANDOFF", || {
            format!(
                "INFO: backend operation=GET endpoint=object_info handed_over_from_backend_start response_nodes={}",
                handoff.as_object().map(|nodes| nodes.len()).unwrap_or(0)
            )
        });
        return Ok(handoff);
    }
    forget_object_info(Some(base));
    match get_json(client, base, "object_info", false).await {
        Ok(Some(nodes)) => Ok(nodes),
        Ok(None) => Err("Missing object_info response".to_string()),
        // Only the connect-shaped failure retries: a backend that answers garbage has to stay named
        // as broken rather than be relaunched-as-unreachable by a retry.
        Err(error) if error.starts_with("BACKEND_UNAVAILABLE:") => {
            // Measured on the Windows test PC: the freshly started listener refused the next
            // connection for a moment right after readiness (`error sending request`), so the first
            // prerequisite check called a healthy backend unreachable - the same endpoint answered
            // in 0.08 s a minute later. One short retry, then the honest error.
            warn_backend_limited("object_info:TRANSPORT_RETRY", || {
                format!("INFO: backend operation=GET endpoint=object_info retried_after_transport_error: {error}")
            });
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            get_json(client, base, "object_info", false)
                .await?
                .ok_or_else(|| "Missing object_info response".to_string())
        }
        Err(error) => Err(error),
    }
}

pub mod commands {
    use super::{
        classic_discovery_timeout, get_json, get_object_info, parse_snapshot, validate_base_url,
        BackendSnapshot,
    };
    use std::time::Duration;

    /// Observe an existing backend only: never install, launch, mutate, or stop it.
    #[tauri::command]
    pub async fn inspect_backend(base_url: String) -> Result<BackendSnapshot, String> {
        let base = validate_base_url(&base_url)?;
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(classic_discovery_timeout(&base))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|error| format!("Could not create inspection client: {error}"))?;
        let nodes = get_object_info(&client, &base).await?;
        let stats = get_json(&client, &base, "system_stats", false)
            .await?
            .ok_or("Missing system_stats response")?;
        let features = get_json(&client, &base, "features", true).await?;
        parse_snapshot(&base, &nodes, &stats, features.as_ref())
    }
}
pub use commands::inspect_backend;

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn serve(
        responses: Vec<(&'static str, String)>,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        serve_delayed(responses, usize::MAX).await
    }

    async fn serve_delayed(
        responses: Vec<(&'static str, String)>,
        delay_response_index: usize,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let mut requests = vec![];
            for (index, (status, body)) in responses.into_iter().enumerate() {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = vec![0; 4096];
                let count = stream.read(&mut bytes).await.unwrap();
                requests.push(
                    String::from_utf8_lossy(&bytes[..count])
                        .lines()
                        .next()
                        .unwrap()
                        .to_owned(),
                );
                let header = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n", body.len());
                stream.write_all(header.as_bytes()).await.unwrap();
                if index == delay_response_index {
                    tokio::time::sleep(std::time::Duration::from_millis(10_300)).await;
                }
                // The client is permitted to drop the connection on an oversized response.
                let _ = stream.write_all(body.as_bytes()).await;
            }
            requests
        });
        (url, task)
    }

    #[tokio::test]
    async fn inspection_uses_only_get_and_tolerates_features_404() {
        let (url, server) = serve(vec![
            (
                "200 OK",
                r#"{"MiniMaxH3Director":{},"MiniMaxH3DirectorGuide":{}}"#.into(),
            ),
            (
                "200 OK",
                r#"{"devices":[{"name":"Test device reported by fixture"}]}"#.into(),
            ),
            ("404 Not Found", "".into()),
        ])
        .await;
        let snapshot = super::inspect_backend(url).await.unwrap();
        assert_eq!(snapshot.node_count, 2);
        assert!(snapshot.missing_required_nodes.is_empty());
        assert_eq!(snapshot.devices, ["Test device reported by fixture"]);
        assert!(snapshot.capabilities.is_empty());
        assert_eq!(
            server.await.unwrap(),
            [
                "GET /api/object_info HTTP/1.1",
                "GET /api/system_stats HTTP/1.1",
                "GET /api/features HTTP/1.1"
            ]
        );
    }

    #[tokio::test]
    async fn inspection_rejects_http_failure() {
        let (url, server) = serve(vec![("500 Internal Server Error", "{}".into())]).await;
        assert!(super::inspect_backend(url)
            .await
            .unwrap_err()
            .contains("500"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn inspection_rejects_invalid_json() {
        let (url, server) = serve(vec![("200 OK", "not JSON".into())]).await;
        assert!(super::inspect_backend(url)
            .await
            .unwrap_err()
            .contains("JSON"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn a_backend_start_hands_its_object_info_answer_to_the_next_caller_once() {
        // Cold start asks twice (readiness, then Studio's first check); only the second ask is free.
        let (url, server) = serve(vec![
            ("200 OK", r#"{"KSampler":{"a":1}}"#.into()),
            ("200 OK", r#"{"KSampler":{"a":2}}"#.into()),
        ])
        .await;
        let base = super::validate_base_url(&url).unwrap();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .no_proxy()
            .build()
            .unwrap();
        assert!(super::OBJECT_INFO_TTL > std::time::Duration::ZERO);
        let started = super::get_object_info_for_backend_start(&client, &base)
            .await
            .unwrap();
        let handed_over = super::get_object_info(&client, &base).await.unwrap();
        assert_eq!(started, handed_over);
        // A third ask goes back to the backend: preparation must see what it lists now.
        let fresh = super::get_object_info(&client, &base).await.unwrap();
        assert_eq!(
            fresh,
            serde_json::from_str::<serde_json::Value>(r#"{"KSampler":{"a":2}}"#).unwrap()
        );
        assert_eq!(
            server.await.unwrap(),
            ["GET /api/object_info HTTP/1.1", "GET /api/object_info HTTP/1.1"]
        );
    }

    #[test]
    fn object_info_is_the_only_endpoint_with_the_larger_response_bound() {
        assert_eq!(
            super::response_limit("object_info"),
            super::MAX_OBJECT_INFO_BYTES
        );
        assert_eq!(
            super::response_limit("object_info/VAELoader"),
            super::MAX_OBJECT_INFO_BYTES
        );
        assert_eq!(
            super::response_limit("system_stats"),
            super::MAX_RESPONSE_BYTES
        );
        assert_eq!(super::MAX_OBJECT_INFO_BYTES, 128 * 1024 * 1024);
    }

    #[tokio::test]
    async fn an_object_info_answer_above_the_shared_bound_is_accepted() {
        // The 0.3.76 report: a ~4,880-LoRA library pushes /object_info past 16 MiB and the
        // backend could not start at all. The same answer must now parse cleanly.
        let body = format!(
            r#"{{"KSampler":{{"pad":"{}"}}}}"#,
            "x".repeat(super::MAX_RESPONSE_BYTES)
        );
        let (url, server) = serve(vec![("200 OK", body)]).await;
        let base = super::validate_base_url(&url).unwrap();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .no_proxy()
            .build()
            .unwrap();
        let nodes = super::get_json(&client, &base, "object_info", false)
            .await
            .unwrap()
            .unwrap();
        assert!(nodes["KSampler"]["pad"].is_string());
        server.await.unwrap();
    }

    #[tokio::test]
    async fn an_ordinary_endpoint_above_the_shared_bound_is_rejected_declared_or_chunked() {
        let size = super::MAX_RESPONSE_BYTES + 1;
        for response in [
            format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n"),
            format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{size:x}\r\n{}\r\n0\r\n\r\n",
                " ".repeat(size)
            ),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let task = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    let mut buffer = [0; 1024];
                    let n = socket.read(&mut buffer).await.unwrap();
                    assert!(n > 0);
                    request.extend_from_slice(&buffer[..n]);
                }
                // The client is permitted to drop the connection on an oversized response.
                let _ = socket.write_all(response.as_bytes()).await;
                String::from_utf8(request).unwrap()
            });
            let base = super::validate_base_url(&url).unwrap();
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .no_proxy()
                .build()
                .unwrap();
            assert!(super::get_json(&client, &base, "system_stats", false)
                .await
                .unwrap_err()
                .contains("response size limit"));
            task.await.unwrap();
        }
    }

    #[tokio::test]
    async fn an_ordinary_caller_does_not_seed_the_handoff_and_age_or_forget_clears_it() {
        let (url, server) = serve(vec![
            ("200 OK", r#"{"KSampler":{}}"#.into()),
            ("200 OK", r#"{"KSampler":{}}"#.into()),
        ])
        .await;
        let base = super::validate_base_url(&url).unwrap();
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(5))
            .no_proxy()
            .build()
            .unwrap();
        super::get_object_info(&client, &base).await.unwrap();
        super::get_object_info(&client, &base).await.unwrap();
        assert_eq!(server.await.unwrap().len(), 2);
        // Seeded by a start, then expired or forgotten: never served.
        let (url, server) = serve(vec![
            ("200 OK", r#"{"KSampler":{}}"#.into()),
            ("200 OK", r#"{"KSampler":{}}"#.into()),
            ("200 OK", r#"{"KSampler":{}}"#.into()),
        ])
        .await;
        let base = super::validate_base_url(&url).unwrap();
        super::get_object_info_for_backend_start(&client, &base)
            .await
            .unwrap();
        assert!(super::take_object_info_handoff(&base, std::time::Duration::ZERO).is_none());
        super::get_object_info_for_backend_start(&client, &base)
            .await
            .unwrap();
        super::forget_object_info(Some(&base));
        assert!(super::take_object_info_handoff(&base, super::OBJECT_INFO_TTL).is_none());
        super::get_object_info(&client, &base).await.unwrap();
        assert_eq!(server.await.unwrap().len(), 3);
    }

    /// A listener that hangs up after reading the request - a backend that answers nothing useful.
    async fn serve_hang_up() -> (String, tokio::task::JoinHandle<usize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let mut accepts = 0;
            // One request is the whole point of this fixture: a retry would be a second accept.
            if let Ok((mut stream, _)) = listener.accept().await {
                accepts += 1;
                let mut bytes = vec![0; 4096];
                let _ = stream.read(&mut bytes).await;
                drop(stream);
            }
            accepts
        });
        (url, task)
    }

    #[tokio::test]
    async fn an_object_info_connection_refused_right_after_a_start_is_retried_once() {
        // The Windows shape of issue #65/#66 territory: the connection DEAS makes next is refused,
        // and a listener answers a moment later. Learn a free port, leave it closed, open it while
        // the retry is due.
        let probe = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);
        let base = super::validate_base_url(&format!("http://{addr}/")).unwrap();
        let server = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = vec![0; 4096];
            let _ = stream.read(&mut bytes).await.unwrap();
            let body = r#"{"KSampler":{}}"#;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(header.as_bytes()).await.unwrap();
            let _ = stream.write_all(body.as_bytes()).await;
        });
        let client = reqwest::Client::new();
        let nodes = super::get_object_info(&client, &base).await.unwrap();
        assert_eq!(
            nodes.as_object().map(|map| map.len()),
            Some(1),
            "the retried answer is what the caller gets"
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn a_backend_that_hangs_up_mid_request_is_not_retried_as_unreachable() {
        // The retry is only for a refused connection: a backend that takes the request and answers
        // nothing stays named as a failed request, so the user is not told to start a running backend.
        let (url, server) = serve_hang_up().await;
        let client = reqwest::Client::new();
        let base = super::validate_base_url(&url).unwrap();
        let error = super::get_object_info(&client, &base).await.unwrap_err();
        assert!(error.starts_with("BACKEND_REQUEST_FAILED:"), "{error}");
        assert_eq!(server.await.unwrap(), 1, "no second request");
    }

    #[tokio::test]
    async fn inspection_does_not_follow_redirects() {
        let (url, server) = serve(vec![(
            "302 Found\r\nLocation: http://127.0.0.1:9/private",
            "".into(),
        )])
        .await;
        assert!(super::inspect_backend(url)
            .await
            .unwrap_err()
            .contains("302"));
        assert_eq!(server.await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn inspection_caps_response_size() {
        // `/object_info` carries the 128 MiB bound (0.3.76); a declared Content-Length past
        // it is rejected before the body is read, so the wall stays cheap to prove.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            super::MAX_OBJECT_INFO_BYTES + 1
        );
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let count = stream.read(&mut request).await.unwrap();
            assert!(count > 0);
            // The client drops an oversized response without reading the body.
            let _ = stream.write_all(response.as_bytes()).await;
        });
        assert!(super::inspect_backend(url)
            .await
            .unwrap_err()
            .contains("size limit"));
        server.await.unwrap();
    }
    #[tokio::test]
    async fn inspection_caps_chunked_response_without_content_length() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let count = stream.read(&mut request).await.unwrap();
            assert!(count > 0);
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            let data = vec![b' '; 1024 * 1024];
            // Past the 128 MiB `/object_info` bound; the client stops reading at the wall.
            for _ in 0..129 {
                if stream.write_all(b"100000\r\n").await.is_err() {
                    break;
                }
                if stream.write_all(&data).await.is_err() {
                    break;
                }
                if stream.write_all(b"\r\n").await.is_err() {
                    break;
                }
            }
            let _ = stream.write_all(b"0\r\n\r\n").await;
        });
        assert!(super::inspect_backend(url)
            .await
            .unwrap_err()
            .contains("size limit"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn inspection_reports_unavailable_without_transport_urls() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        crate::reset_backend_probe_diagnostics();
        // Shared per-minute probe limiter: only entries from this call onward are eligible.
        let start = crate::native_logs(0).last().map_or(0, |e| e.seq);
        let error = super::inspect_backend(url.clone()).await.unwrap_err();
        assert!(error.starts_with("BACKEND_UNAVAILABLE:"), "{error}");
        assert!(!error.contains(&url));
        assert!(!error.contains("object_info"));
        assert!(crate::native_logs(start).iter().any(|e| e
            .text
            .contains("endpoint=object_info code=BACKEND_UNAVAILABLE")
            && !e.text.contains(&url)));
    }

    #[tokio::test]
    async fn inspection_distinguishes_a_broken_response_from_an_offline_backend() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let _ = stream.read(&mut request).await;
            stream
                .write_all(b"not an HTTP response\r\n\r\n")
                .await
                .unwrap();
        });
        let error = super::inspect_backend(url).await.unwrap_err();
        assert!(error.starts_with("BACKEND_REQUEST_FAILED:"), "{error}");
        server.await.unwrap();
    }

    #[tokio::test]
    async fn classic_local_discovery_accepts_slow_object_info_bodies() {
        let (inspect_url, inspection_server) = serve_delayed(
            vec![
                ("200 OK", "{}".into()),
                ("200 OK", r#"{"devices":[]}"#.into()),
                ("404 Not Found", "".into()),
            ],
            0,
        )
        .await;
        let (recipe_url, recipe_server) = serve_delayed(vec![("200 OK", "{}".into())], 0).await;
        let start = crate::native_logs(0).last().map_or(0, |e| e.seq);
        let (inspection, recipe) = tokio::join!(
            super::inspect_backend(inspect_url),
            crate::recipe_prerequisites::recipe_prerequisites(recipe_url, None),
        );
        assert_eq!(inspection.unwrap().node_count, 0);
        recipe.unwrap();
        inspection_server.await.unwrap();
        recipe_server.await.unwrap();
        assert!(crate::native_logs(start)
            .iter()
            .any(|e| e.source == crate::logs::Source::Deas
                && e.text.contains("endpoint=object_info elapsed_ms=")
                && e.text.contains("(slow response)")));
    }

    #[tokio::test]
    async fn inspection_keeps_shorter_timeout_for_optional_features() {
        let (url, server) = serve_delayed(
            vec![
                ("200 OK", "{}".into()),
                ("200 OK", r#"{"devices":[]}"#.into()),
                ("200 OK", "{}".into()),
            ],
            2,
        )
        .await;
        let error = super::inspect_backend(url).await.unwrap_err();
        assert!(error.starts_with("BACKEND_TIMEOUT:"), "{error}");
        server.abort();
    }

    #[tokio::test]
    async fn inspection_preserves_backend_path_prefix_and_reported_features() {
        let (url, server) = serve(vec![
            ("200 OK", "{}".into()),
            ("200 OK", r#"{"devices":[]}"#.into()),
            ("200 OK", r#"{"reported_feature":true}"#.into()),
        ])
        .await;
        let snapshot = super::inspect_backend(format!("{url}/comfy"))
            .await
            .unwrap();
        assert_eq!(snapshot.capabilities, ["reported_feature"]);
        assert_eq!(
            server.await.unwrap(),
            [
                "GET /comfy/api/object_info HTTP/1.1",
                "GET /comfy/api/system_stats HTTP/1.1",
                "GET /comfy/api/features HTTP/1.1"
            ]
        );
    }

    #[test]
    fn rejects_empty_url_credentials() {
        assert!(super::validate_base_url("http://@localhost:8188").is_err());
    }

    #[test]
    fn parses_only_reported_backend_data() {
        let base = super::validate_base_url("http://localhost:8188").unwrap();
        let snapshot = super::parse_snapshot(
            &base,
            &serde_json::json!({"MiniMaxH3Director": {}, "OtherNode": {}}),
            &serde_json::json!({"devices": [{"name": "Real GPU", "type": "cuda"}]}),
            Some(&serde_json::json!({"preview": true, "disabled": false, "api": {"version": 1}})),
        )
        .unwrap();
        let snapshot = serde_json::to_value(snapshot).unwrap();
        assert_eq!(
            snapshot,
            serde_json::json!({"baseUrl":"http://localhost:8188/", "nodeCount":2, "devices":["Real GPU"], "missingRequiredNodes":["MiniMaxH3DirectorGuide"], "capabilities":["api", "preview"]})
        );
        assert!(super::parse_snapshot(
            &base,
            &serde_json::json!([]),
            &serde_json::json!({"devices":[]}),
            None
        )
        .is_err());
        assert!(
            super::parse_snapshot(&base, &serde_json::json!({}), &serde_json::json!({}), None)
                .is_err()
        );
        assert!(super::parse_snapshot(
            &base,
            &serde_json::json!({}),
            &serde_json::json!({"devices":[{}]}),
            None
        )
        .is_err());
        let empty = serde_json::to_value(
            super::parse_snapshot(
                &base,
                &serde_json::json!({}),
                &serde_json::json!({"devices":[]}),
                None,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(empty["capabilities"], serde_json::json!([]));
        assert_eq!(empty["devices"], serde_json::json!([]));
        assert_eq!(
            empty["missingRequiredNodes"],
            serde_json::json!(["MiniMaxH3Director", "MiniMaxH3DirectorGuide"])
        );
    }
    use super::*;
    #[test]
    fn validates_http_backend_urls() {
        assert_eq!(
            validate_base_url("http://127.0.0.1:8188").unwrap().as_str(),
            "http://127.0.0.1:8188/"
        );
        assert_eq!(
            validate_base_url("https://example.com/comfy")
                .unwrap()
                .as_str(),
            "https://example.com/comfy/"
        );
        for bad in [
            "file:///etc/passwd",
            "ftp://host",
            "http://user:pass@host",
            "http://host?token=x",
            "http://host/#fragment",
            "not a url",
        ] {
            assert!(validate_base_url(bad).is_err(), "accepted {bad}");
        }
    }
}

pub mod tag_completion;
