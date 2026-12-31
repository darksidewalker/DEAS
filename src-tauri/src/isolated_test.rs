//! Startup-only Movie Maker test profile. The native command boundary is deny-by-default.
use serde_json::{json, Value};
use std::ffi::OsString;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub const OFFICIAL_ID: &str = "com.dasiwa.deas";
const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub struct Launch {
    pub project: Option<PathBuf>,
    media: Vec<PathBuf>,
    backend: Option<reqwest::Url>,
    replay: Option<PathBuf>,
    model: Option<String>,
    selected_media: Vec<PathBuf>,
    ollama: Option<reqwest::Url>,
    writer: Option<String>,
}

pub fn arguments(args: impl IntoIterator<Item = OsString>) -> Result<Option<Launch>, String> {
    let args: Vec<_> = args.into_iter().collect();
    if !args.iter().any(|arg| arg == "--isolated-test") {
        if args.iter().any(|arg| {
            let arg = arg.to_string_lossy();
            arg.starts_with("--isolat") || arg.starts_with("--test-")
        }) {
            return Err("Supply --isolated-test with the test options.".into());
        }
        return Ok(None);
    }
    let mut launch = Launch::default();
    let mut args = args.into_iter();
    if args.next().is_none_or(|arg| arg != "--isolated-test") {
        return Err("--isolated-test must be the first argument.".into());
    }
    while let Some(flag) = args.next() {
        let value = args.next().filter(|v| !v.to_string_lossy().starts_with("--"))
            .ok_or("Missing isolated test option value.")?;
        match flag.to_str() {
            Some("--test-project") if launch.project.is_none() => launch.project = Some(value.into()),
            Some("--test-media-root") => launch.media.push(value.into()),
            Some("--test-media") if launch.selected_media.len() < 32 => launch.selected_media.push(value.into()),
            Some("--test-live-ollama") if launch.ollama.is_none() => {
                launch.ollama = Some(endpoint(value.to_str().ok_or("Invalid test Ollama endpoint.")?)?);
            }
            Some("--test-writer") if launch.writer.is_none() => {
                let name = value.into_string().map_err(|_| "Invalid test writer name.")?;
                if name.is_empty() || name.len() > 200 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"/:._-".contains(&c)) {
                    return Err("Supply the exact local Ollama model name.".into());
                }
                launch.writer = Some(name);
            }
            Some("--test-replay") if launch.replay.is_none() => launch.replay = Some(value.into()),
            Some("--test-model") if launch.model.is_none() => {
                let name = value.into_string().map_err(|_| "Invalid test model name.")?;
                if name.is_empty() || name.len() > 300 || name.chars().any(|c| c.is_control()) {
                    return Err("Supply the exact H3 model name advertised by the test backend.".into());
                }
                launch.model = Some(name);
            }
            Some("--test-backend") if launch.backend.is_none() => {
                launch.backend = Some(endpoint(value.to_str().ok_or("Invalid test endpoint.")?)?);
            }
            _ => return Err("Unknown or repeated isolated test option.".into()),
        }
    }
    if (launch.ollama.is_some() || launch.writer.is_some())
        && (launch.writer.is_none() || launch.ollama.is_none() || launch.backend.is_none()
            || launch.ollama == launch.backend || launch.replay.is_some())
    {
        return Err("Live authoring requires a distinct test backend and Ollama endpoint, one writer, and no replay.".into());
    }
    Ok(Some(launch))
}

fn endpoint(input: &str) -> Result<reqwest::Url, String> {
    let denied = "Select an explicit HTTP test backend at 127.0.0.1 with a port other than the official DEAS default 7801.";
    let parsed = reqwest::Url::parse(input).map_err(|_| denied)?;
    if !input.starts_with("http://127.0.0.1:") || parsed.host_str() != Some("127.0.0.1")
        || parsed.port().is_none_or(|port| port == 0 || port == 7801)
        || parsed.path() != "/" || parsed.query().is_some() || parsed.fragment().is_some()
        || !parsed.username().is_empty() || parsed.password().is_some()
    {
        return Err(denied.into());
    }
    Ok(parsed)
}

fn checked_path(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() || path.components().any(|part| matches!(part, Component::ParentDir)) {
        return Err("Use an absolute local path without parent traversal.".into());
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
        || path.components().any(|part| matches!(part, Component::Normal(name) if name.to_string_lossy().contains(':')))
    {
        return Err("Use a local drive path without a device/share prefix or alternate data stream.".into());
    }
    for ancestor in path.ancestors().filter(|p| p.has_root()) {
        let metadata = fs::symlink_metadata(ancestor).map_err(|_| format!("The selected path is unavailable: {}", path.display()))?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                return Err("The selected path crosses a Windows reparse point.".into());
            }
        }
        if metadata.file_type().is_symlink() {
            return Err("The selected path crosses a symbolic link.".into());
        }
    }
    let canonical = dunce::canonicalize(path).map_err(|_| "Cannot resolve the selected path.")?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
        let root = canonical.ancestors().find(|ancestor| ancestor.has_root() && ancestor.parent().is_none())
            .ok_or("Cannot identify the selected local drive.")?;
        let root: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
        // The nul-terminated root stays alive for the call (2 = removable, 3 = fixed).
        if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
            return Err("Network or virtual drive paths are blocked in this test profile.".into());
        }
    }
    Ok(canonical)
}

fn under(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    {
        // Canonical paths stabilize drive spelling. Compare components case-insensitively
        // for the conventional case-insensitive Windows profile directories.
        let mut parts = path.components();
        root.components().all(|part| parts.next().is_some_and(|p| {
            p.as_os_str().to_string_lossy().to_lowercase() == part.as_os_str().to_string_lossy().to_lowercase()
        }))
    }
    #[cfg(not(windows))]
    path.starts_with(root)
}

fn private_path(path: &Path, forbidden: &[PathBuf]) -> Result<PathBuf, String> {
    let path = checked_path(path)?;
    if forbidden.iter().any(|root| under(&path, root)) {
        return Err("Access to the official DEAS profile is blocked. Select a project copy and media outside it.".into());
    }
    Ok(path)
}

fn ordinary_file(path: &Path) -> Result<fs::File, String> {
    if !fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) {
        return Err("Select a regular local file.".into());
    }
    let file = fs::File::open(path).map_err(|_| "Cannot open the selected file read-only.")?;
    let metadata = file.metadata().map_err(|_| "Cannot verify the selected file.")?;
    if !metadata.is_file() {
        return Err("Select a regular file.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 { return Err("Files with hard links are blocked in this test profile.".into()); }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // Read metadata on this open handle. The structure is initialized only on success.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE, info.as_mut_ptr()) } == 0
            || unsafe { info.assume_init() }.nNumberOfLinks != 1
        {
            return Err("Cannot verify that the selected file has no hard links.".into());
        }
    }
    Ok(file)
}

fn read_text(path: &Path) -> Result<String, String> {
    let mut text = String::new();
    ordinary_file(path)?.take(LIMIT + 1).read_to_string(&mut text).map_err(|_| "Cannot read the selected UTF-8 file.")?;
    if text.len() as u64 > LIMIT {
        return Err("The selected file exceeds the 8 MiB limit.".into());
    }
    Ok(text)
}

fn manifest_paths(manifest: &Value) -> Vec<&str> {
    let mut paths: Vec<_> = manifest["media"].as_array().into_iter().flatten()
        .filter_map(|row| row["path"].as_str()).collect();
    for item in manifest["items"].as_array().into_iter().flatten() {
        let inputs = &item["inputs"];
        paths.extend(["first", "last", "source"].iter().filter_map(|key| inputs[key]["path"].as_str()));
        paths.extend(inputs["refs"].as_array().into_iter().flatten().filter_map(|row| row["path"].as_str()));
        paths.extend(item["file"].as_str());
        paths.extend(item["revisions"].as_array().into_iter().flatten().filter_map(|row| row["result"]["outputId"].as_str()));
    }
    paths
}

pub struct Profile {
    pub data: PathBuf,
    pub webview: PathBuf,
    files: std::collections::HashSet<PathBuf>,
    media: Vec<PathBuf>,
    official: Vec<PathBuf>,
    backend: Option<reqwest::Url>,
    replay: Vec<Value>,
    imported: Option<String>,
    model: Option<String>,
    selected_media: Vec<Value>,
    author: Option<LiveAuthor>,
}

impl Profile {
    pub fn create(launch: &Launch, data: PathBuf, local: PathBuf, official: Vec<PathBuf>) -> Result<Self, String> {
        if official.iter().any(|root| under(&data, root) || under(&local, root)) {
            return Err("The test profile cannot be created inside the official DEAS profile.".into());
        }
        let media = launch.media.iter().map(|path| private_path(path, &official)).collect::<Result<Vec<_>, _>>()?;
        if media.iter().any(|path| !path.is_dir() || official.iter().any(|root| under(root, path))) {
            return Err("Select a specific media directory outside the official DEAS profile.".into());
        }
        let author = match (&launch.ollama, &launch.writer) {
            (Some(ollama), Some(writer)) => {
                require_private_network()?;
                Some(LiveAuthor { config: crate::llm::LlmConfig {
                    provider: crate::llm::Provider::Ollama, base_url: ollama.to_string(), api_key: String::new(),
                }, writer: writer.clone() })
            }
            _ => None,
        };
        let mut profile = Self {
            webview: local.join("webview"), data, files: Default::default(), media, official,
            backend: launch.backend.clone(), replay: Vec::new(), imported: None, model: launch.model.clone(),
            selected_media: Vec::new(), author,
        };
        for path in &launch.selected_media {
            let path = profile.approve_media(path)?;
            let kind = match path.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
                "png" | "jpg" | "jpeg" | "webp" => "image",
                "wav" | "flac" | "mp3" | "m4a" | "ogg" => "audio",
                "mp4" | "mov" | "mkv" | "webm" => "video",
                _ => return Err("Select a supported picture, audio or video file for the movie.".into()),
            };
            if profile.files.insert(path.clone()) {
                profile.selected_media.push(json!({"path":path,"media":kind}));
            }
        }
        let project = launch.project.as_deref().map(|path| profile.read_selection(path)).transpose()?;
        if let Some(path) = &launch.replay {
            let text = profile.read_selection(path)?;
            let value: Value = serde_json::from_str(&text).map_err(|_| "Invalid Forge replay JSON.")?;
            profile.replay = value["forge"].as_array().filter(|rows| !rows.is_empty() && rows.len() <= 400)
                .ok_or("Forge replay needs a nonempty forge array (up to 400 entries).")?.clone();
        }
        // Never use an existing profile, even if an attacker substituted a link at this name.
        fresh_directory(&profile.data)?;
        if local != profile.data {
            fresh_directory(&local)?;
        }
        fresh_directory(&profile.webview)?;
        fresh_directory(&profile.data.join("movies"))?;
        if let Some(text) = project {
            profile.import(&text)?;
        }
        Ok(profile)
    }

    fn read_selection(&self, path: &Path) -> Result<String, String> {
        read_text(&private_path(path, &self.official)?)
    }

    fn import(&mut self, text: &str) -> Result<(), String> {
        let mut manifest = crate::movie_store::parse(text)?;
        for path in manifest_paths(&manifest) {
            let path = self.approve_media(Path::new(path))?;
            self.files.insert(path);
        }
        let id = format!("test-{}", uuid::Uuid::new_v4().simple());
        manifest["id"] = json!(id);
        let text = serde_json::to_string(&manifest).map_err(|_| "Cannot serialize the test copy.")?;
        crate::movie_store::save(&self.data.join("movies"), &text)?;
        self.imported = Some(id);
        Ok(())
    }

    fn approve_media(&self, path: &Path) -> Result<PathBuf, String> {
        let path = private_path(path, &self.official)?;
        if !self.media.iter().any(|root| under(&path, root)) {
            return Err("A movie reference is outside the explicitly selected media directories.".into());
        }
        ordinary_file(&path)?;
        Ok(path)
    }

    pub fn files(&self) -> impl Iterator<Item = &PathBuf> { self.files.iter() }

    pub fn ui(&self) -> Value {
        json!({
            "root": self.data, "webview": self.webview, "endpoint": self.backend.as_ref().map(reqwest::Url::as_str), "imported": self.imported,
            "replay": !self.replay.is_empty(), "model": self.model,
            "media": self.selected_media, "liveAuthoring": self.author.is_some(),
        })
    }

    fn bound_endpoint(&self, args: &Value) -> bool {
        args["baseUrl"].as_str().and_then(|url| endpoint(url).ok()).as_ref() == self.backend.as_ref()
            && self.backend.is_some()
    }

    fn media_file(&self, path: &str) -> bool {
        private_path(Path::new(path), &self.official).is_ok_and(|path| self.files.contains(&path) && ordinary_file(&path).is_ok())
    }

    fn safe_movie_storage(&self) -> bool {
        let movies = self.data.join("movies");
        for directory in [movies.clone(), movies.join("removed"), movies.join("unreadable-drafts")] {
            let main = directory == movies;
            if !main && fs::symlink_metadata(&directory).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
                continue;
            }
            let Ok(directory) = checked_path(&directory) else { return false };
            let Ok(mut entries) = fs::read_dir(directory) else { return false };
            if !entries.all(|entry| entry.is_ok_and(|entry| checked_path(&entry.path()).is_ok_and(|path| {
                if path.is_dir() {
                    main && matches!(entry.file_name().to_str(), Some("removed" | "unreadable-drafts"))
                } else {
                    ordinary_file(&path).is_ok()
                }
            }))) {
                return false;
            }
        }
        true
    }

    pub fn permits(&self, command: &str, args: &Value) -> bool {
        if command.starts_with("native_movie_") && !self.safe_movie_storage() { return false; }
        match command {
            "native_movie_list" | "native_movie_open" | "native_movie_remove" |
            "native_movie_check" | "native_movie_keep_draft" | "native_logs_movie_notice" |
            "native_logs" | "native_startup_ready" | "native_startup_phase" |
            "native_workbench_current" | "native_jobs_history" => true,
            "native_h3_refmods" | "native_recipe_prerequisites" => self.bound_endpoint(args),
            "native_music_source_check" => args["path"].as_str().is_some_and(|path| self.media_file(path)),
            "native_movie_save" => args["manifest"].as_str().and_then(|text| crate::movie_store::parse(text).ok())
                .is_some_and(|manifest| manifest_paths(&manifest).into_iter().all(|path| self.media_file(path))),
            _ => false,
        }
    }

    pub fn has_live_authoring(&self) -> bool { self.author.is_some() }

    pub async fn author_command(&self, command: &str, args: &Value) -> Result<Value, String> {
        let result = self.author_request(command, args).await;
        if result.is_err() {
            crate::logs::push(crate::logs::Source::Deas, "WARN: Isolated Movie Maker authoring was refused or failed");
        }
        result
    }

    async fn author_request(&self, command: &str, args: &Value) -> Result<Value, String> {
        require_private_network()?;
        let author = self.author.as_ref().ok_or("Live authoring is disabled.")?;
        if command != "native_llm_cancel" && args["root"].as_str().map(Path::new) != Some(self.data.as_path()) {
            return Err("Authoring can only use the current isolated test profile.".into());
        }
        match command {
            "native_llm_read" => Ok(json!(author.config)),
            "native_llm_models" => Ok(json!({"models":[author.installed_model().await?],"warnings":[]})),
            "native_llm_cancel" => Ok(json!(crate::llm::native_llm_cancel(author_request_id(&args["requestId"])?))),
            "native_llm_generate" => {
                let request: crate::llm::LlmRequest = serde_json::from_value(args["request"].clone()).map_err(|_| "Invalid isolated planner request.")?;
                if request.model.provider != crate::llm::Provider::Ollama || request.model.id != author.writer {
                    return Err("The planner must use the selected local Ollama writer.".into());
                }
                let id = args.get("requestId").map(author_request_id).transpose()?;
                let result = crate::llm::cancellable(id, crate::llm::generate(&self.data, &author.config, &request)).await?;
                Ok(json!(result))
            }
            "native_forge" if self.bound_endpoint(args) => {
                let route = args["route"].as_str().ok_or("Invalid isolated Forge route.")?;
                if route == "models" {
                    let model = author.installed_model().await?;
                    return Ok(json!({"models":[{"id":format!("ollama:{}",model.id),"label":model.name}],
                        "errors":{}, "creativity":[], "shot_counts":[1], "default_shots":1}));
                }
                let body = author.forge_body(route, &args["body"])?;
                let backend = self.backend.as_ref().ok_or("No test backend selected.")?;
                let root = self.data.to_str().ok_or("Invalid test profile path.")?;
                crate::llm::forge_with_config(backend.as_str(), root, route, body, Some(&author.config)).await
            }
            _ => Err("This authoring action is blocked in the isolated test profile.".into()),
        }
    }

    pub fn forge_replay(&self, args: &Value) -> Result<Value, String> {
        if !self.bound_endpoint(args) || args["root"].as_str().map(Path::new) != Some(self.data.as_path()) {
            return Err("Select the test backend explicitly before opening Prompt Forge.".into());
        }
        if self.replay.is_empty() {
            return Err("Live Forge is blocked: a stock DaSiWa endpoint cannot attest separate provider settings, model memory and queue. Select a local Forge replay for this test.".into());
        }
        if args["route"] == "models" {
            return Ok(json!({"models":[{"id":"local:isolated-replay","label":"Recorded Forge response"}],
                "errors":{}, "creativity":[], "shot_counts":[1], "default_shots":1}));
        }
        if args["route"] == "cancel" { return Ok(json!({})); }
        let body = &args["body"];
        if args["route"] != "h3" || body["model"] != "local:isolated-replay" || body["mode"] != "REF2VA" {
            return Err("The test replay supports only Movie Maker H3 REF2VA authoring.".into());
        }
        for row in self.replay.iter().rev() {
            if row["body"]["brief"].as_str().is_some() && row["body"]["brief"] == body["brief"]
                && row["body"]["duration"] == body["duration"] && row["body"]["references"] == body["references"]
            {
                if row["status"] == 200 && row["response"]["simple_prompt"].is_string() {
                    return Ok(row["response"].clone());
                }
                return Err("The recorded Forge response for this scene failed validation at its source.".into());
            }
        }
        Err("No recorded Forge response matches this exact scene brief, timing and references.".into())
    }
}

struct LiveAuthor {
    config: crate::llm::LlmConfig,
    writer: String,
}

impl LiveAuthor {
    async fn installed_model(&self) -> Result<crate::llm::Model, String> {
        crate::llm::remote_models(&self.config).await?.into_iter()
            .find(|model| model.id == self.writer)
            .ok_or_else(|| "The selected writer must already be installed in the isolated Ollama instance.".into())
    }

    fn forge_body(&self, route: &str, body: &Value) -> Result<Value, String> {
        let id = author_request_id(&body["request_id"])?;
        if route == "cancel" {
            return Ok(json!({"request_id":id}));
        }
        if route != "h3" || body["model"] != format!("ollama:{}", self.writer) || body["mode"] != "REF2VA"
            || body.get("continuity").is_some() || body["see_pictures"] != false
        {
            return Err("Isolated live Forge only writes text briefs for H3 REF2VA with the selected writer.".into());
        }
        let refs = body["references"].as_array().ok_or("Missing Forge reference list.")?;
        if refs.len() > 12 || refs.iter().any(|row| row.get("path").is_some() || row.get("local").is_some()) {
            return Err("Isolated live Forge never uploads or opens a backend media path.".into());
        }
        let mut safe = serde_json::Map::new();
        for field in ["model", "mode", "brief", "existing_definitions", "duration", "shots", "detail", "creativity", "references", "easy"] {
            if let Some(value) = body.get(field) {
                safe.insert(field.into(), value.clone());
            }
        }
        safe.insert("request_id".into(), json!(id));
        safe.insert("see_pictures".into(), Value::Bool(false));
        Ok(Value::Object(safe))
    }
}

fn author_request_id(value: &Value) -> Result<String, String> {
    let value = value.as_str().ok_or("Missing isolated authoring request ID.")?;
    uuid::Uuid::parse_str(value).map(|id| id.to_string()).map_err(|_| "Invalid isolated authoring request ID.".into())
}

const NETNS_ERROR: &str = "Live authoring requires the private Linux network namespace deas-movie-test with only loopback. Start the test backend, Ollama and DEAS inside that namespace.";

fn require_private_network() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        const REGISTERED: &str = "/run/netns/deas-movie-test";
        let directory = fs::symlink_metadata("/run/netns").map_err(|_| NETNS_ERROR)?;
        let expected = fs::symlink_metadata(REGISTERED).map_err(|_| NETNS_ERROR)?;
        // Compare the namespace handles, never an address or a caller's assertion.
        let current = fs::metadata("/proc/self/ns/net").map_err(|_| NETNS_ERROR)?;
        if !directory.is_dir() || directory.uid() != 0 || directory.mode() & 0o022 != 0
            || !expected.is_file() || expected.uid() != 0
            || (expected.dev(), expected.ino()) != (current.dev(), current.ino())
        {
            return Err(NETNS_ERROR.into());
        }
        let mut list = std::ptr::null_mut();
        // getifaddrs returns a libc-owned, null-terminated list for the current network namespace.
        if unsafe { libc::getifaddrs(&mut list) } != 0 { return Err(NETNS_ERROR.into()); }
        let mut entry = list;
        let mut only_loopback = true;
        let mut loopback_up = false;
        while !entry.is_null() {
            let row = unsafe { &*entry };
            only_loopback &= row.ifa_flags & libc::IFF_LOOPBACK as u32 != 0;
            loopback_up |= row.ifa_flags & libc::IFF_LOOPBACK as u32 != 0 && row.ifa_flags & libc::IFF_UP as u32 != 0;
            entry = row.ifa_next;
        }
        unsafe { libc::freeifaddrs(list); }
        if only_loopback && loopback_up { return Ok(()); }
    }
    Err(NETNS_ERROR.into())
}

fn fresh_directory(path: &Path) -> Result<(), String> {
    let parent = path.parent().ok_or("Missing isolated profile parent.")?;
    checked_path(parent)?;
    fs::create_dir(path).map_err(|_| "Cannot create a fresh isolated profile directory.".into())
}

pub fn check_webview_overrides() -> Result<(), String> {
    if std::env::vars_os().any(|(name, _)| name.to_string_lossy().to_ascii_uppercase().starts_with("WEBVIEW2_")) {
        return Err("Remove WebView2 environment overrides before starting the isolated test profile.".into());
    }
    #[cfg(windows)]
    windows_policy()?;
    Ok(())
}

#[cfg(windows)]
fn windows_policy() -> Result<(), String> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    };
    let path: Vec<u16> = "SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2".encode_utf16().chain([0]).collect();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
            let mut key = std::ptr::null_mut();
            let status = unsafe { RegOpenKeyExW(hive, path.as_ptr(), 0, KEY_READ | view, &mut key) };
            if status == 0 {
                unsafe { RegCloseKey(key); }
                return Err("A WebView2 registry policy may override the test browser profile. Startup was blocked.".into());
            }
            if status != ERROR_FILE_NOT_FOUND && status != ERROR_PATH_NOT_FOUND {
                return Err("Cannot verify WebView2 registry overrides. Startup was blocked.".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(media: &Path) -> Value {
        json!({
            "version":1,"id":"outline-v4","title":"Outline V4","targetSeconds":30,"aspect":"16:9",
            "media":[{"media":"image","path":media}],
            "items":[{"id":"brief","kind":"brief","title":"Idea","deps":[],"state":"planned",
                      "text":"A fictional scene.","revision":1,"revisions":[{"n":1,"text":"A fictional scene."}]}]
        })
    }

    fn fixture() -> (tempfile::TempDir, Launch, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let official = temp.path().join(OFFICIAL_ID);
        fs::create_dir(&official).unwrap();
        fs::write(official.join("settings.json"), "official sentinel").unwrap();
        let media = temp.path().join("media");
        fs::create_dir(&media).unwrap();
        let picture = media.join("shot.png");
        fs::write(&picture, "fixture picture").unwrap();
        let original = temp.path().join("outline-copy.movie.json");
        fs::write(&original, manifest(&picture).to_string()).unwrap();
        let launch = Launch { project: Some(original.clone()), media: vec![media], ..Default::default() };
        (temp, launch, official, original)
    }

    #[test]
    fn isolated_launch_is_opt_in_and_refuses_ambiguous_or_production_default_endpoints() {
        let parse = |args: &[&str]| arguments(args.iter().map(OsString::from));
        assert!(parse(&[]).unwrap().is_none());
        assert!(parse(&["--test-backend", "http://127.0.0.1:8791"]).is_err());
        assert!(parse(&["--isolated-tests"]).is_err());
        let target = |url| parse(&["--isolated-test", "--test-backend", url]);
        assert!(target("http://127.0.0.1:8791").is_ok());
        for url in ["http://127.0.0.1:7801", "http://127.0.0.1:8791/queue", "http://localhost:8791",
                    "http://127.0.0.1:8791/?x=1", "http://127.0.0.1:8791#queue", "http://other.invalid:8791"] {
            assert!(target(url).is_err(), "{url}");
        }
    }

    #[test]
    fn imports_with_a_fresh_id_and_save_and_remove_only_change_the_copy() {
        let (temp, launch, official, original) = fixture();
        let data = temp.path().join("test-a");
        let before = fs::read(&original).unwrap();
        let profile = Profile::create(&launch, data.clone(), data.clone(), vec![official.clone()]).unwrap();
        let id = profile.imported.as_deref().unwrap();
        let movies = data.join("movies");
        assert_ne!(id, "outline-v4");
        assert_eq!(profile.files.len(), 1);
        assert!(profile.webview.is_dir());
        let mut copy = crate::movie_store::parse(&crate::movie_store::open(&movies, id).unwrap()).unwrap();
        copy["title"] = json!("Edited test copy");
        let edited = copy.to_string();
        assert!(profile.permits("native_movie_save", &json!({"manifest":edited})));
        crate::movie_store::save(&movies, &edited).unwrap();
        assert_eq!(crate::movie_store::open(&movies, id).unwrap(), edited);
        crate::movie_store::remove(&movies, id).unwrap();
        assert_eq!(fs::read(&original).unwrap(), before);
        assert_eq!(fs::read_to_string(official.join("settings.json")).unwrap(), "official sentinel");
        assert!(Profile::create(&launch, data.clone(), data, vec![official]).is_err());
    }

    #[test]
    fn blocks_official_profile_reads_unapproved_media_and_hardlink_aliases() {
        let (temp, mut launch, official, original) = fixture();
        let data = temp.path().join("test-b");
        let private = official.join("settings.json");
        launch.project = Some(private.clone());
        assert!(Profile::create(&launch, data.clone(), data.clone(), vec![official.clone()]).is_err());
        launch.project = Some(original.clone());
        fs::write(&original, manifest(&private).to_string()).unwrap();
        assert!(Profile::create(&launch, data.clone(), data.clone(), vec![official.clone()]).is_err());
        let other = temp.path().join("unselected.png");
        fs::write(&other, "fixture").unwrap();
        fs::write(&original, manifest(&other).to_string()).unwrap();
        assert!(Profile::create(&launch, temp.path().join("other"), temp.path().join("other"), vec![official.clone()]).is_err());
        let alias = launch.media[0].join("alias.png");
        fs::hard_link(&private, &alias).unwrap();
        fs::write(&original, manifest(&alias).to_string()).unwrap();
        assert!(Profile::create(&launch, temp.path().join("alias"), temp.path().join("alias"), vec![official]).is_err());
    }

    #[test]
    fn only_selected_loopback_read_routes_are_allowed_and_stock_forge_fails_closed() {
        let (temp, mut launch, official, _) = fixture();
        let data = temp.path().join("test-c");
        launch.backend = Some(endpoint("http://127.0.0.1:8791").unwrap());
        let profile = Profile::create(&launch, data.clone(), data, vec![official]).unwrap();
        let args = json!({"baseUrl":"http://127.0.0.1:8791","root":profile.data});
        assert!(profile.permits("native_recipe_prerequisites", &args));
        assert!(profile.permits("native_h3_refmods", &args));
        assert!(!profile.permits("native_h3_refmods", &json!({"baseUrl":"http://127.0.0.1:8792"})));
        for command in ["native_install_open", "native_backend_start", "native_backend_stop", "native_backend_status",
                        "native_auth_read", "native_auth_restore", "native_auth_set", "native_agent_settings_read",
                        "native_agent_settings_write", "native_download_start", "native_workbench_run",
                        "native_job_prepare", "native_job_submit", "native_workbench_cancel_pending",
                        "native_workbench_interrupt_running", "native_free_memory", "native_input_upload",
                        "native_media_copy_in", "native_media_move", "native_media_delete", "native_settings_write",
                        "native_llm_generate", "native_llm_read", "native_models_scan", "native_logs_export"] {
            assert!(!profile.permits(command, &args), "{command}");
        }
        let private = temp.path().join(OFFICIAL_ID).join("settings.json");
        assert!(!profile.permits("native_music_source_check", &json!({"path":private})));
        assert!(!profile.permits("native_movie_save", &json!({"manifest":manifest(&private).to_string()})));
        assert!(profile.forge_replay(&args).unwrap_err().contains("cannot attest"));
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_profiles_and_linked_saved_movie_paths() {
        let (temp, launch, official, _) = fixture();
        let data = temp.path().join("test-d");
        let alias = temp.path().join("linked-profile");
        std::os::unix::fs::symlink(&official, &alias).unwrap();
        assert!(Profile::create(&launch, alias.clone(), alias, vec![official.clone()]).is_err());
        let profile = Profile::create(&launch, data.clone(), data.clone(), vec![official.clone()]).unwrap();
        std::os::unix::fs::symlink(official.join("settings.json"), data.join("movies/linked.movie.json")).unwrap();
        assert!(!profile.permits("native_movie_list", &json!({})));
        assert!(!profile.permits("native_movie_keep_draft", &json!({})));
    }
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn replay_matches_only_the_exact_scene_and_never_uses_a_provider() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("test");
        let replay = temp.path().join("forge.json");
        let body = json!({"model":"local:isolated-replay","mode":"REF2VA","brief":"Fictional shot",
                           "duration":6,"references":[{"kind":"image","label":"<Picture 1>"}]});
        fs::write(&replay, json!({"forge":[{"body":body,"status":200,"response":{"simple_prompt":"Fixture"}}]}).to_string()).unwrap();
        let launch = Launch { replay: Some(replay), backend: Some(endpoint("http://127.0.0.1:8791").unwrap()), ..Default::default() };
        let profile = Profile::create(&launch, data.clone(), data, vec![]).unwrap();
        let mut args = json!({"root":profile.data,"baseUrl":"http://127.0.0.1:8791","route":"h3","body":body});
        assert_eq!(profile.forge_replay(&args).unwrap()["simple_prompt"], "Fixture");
        args["body"]["brief"] = json!("Another scene");
        assert!(profile.forge_replay(&args).is_err());
        args["body"]["model"] = json!("openai:provider");
        assert!(profile.forge_replay(&args).is_err());
        args["root"] = json!(temp.path().join(OFFICIAL_ID));
        assert!(profile.forge_replay(&args).is_err());
    }
}

#[cfg(test)]
#[tokio::test]
async fn isolated_live_refmods_sends_only_a_metadata_get() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("test");
    let launch = Launch { backend: Some(endpoint(&base).unwrap()), ..Default::default() };
    let profile = Profile::create(&launch, data.clone(), data, vec![]).unwrap();
    let fixture = tokio::spawn(async move {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(client.read_u8().await.unwrap());
            assert!(request.len() < 4096);
        }
        let start = std::str::from_utf8(&request).unwrap().lines().next().unwrap();
        assert_eq!(start, "GET /api/dasiwa/refmods HTTP/1.1");
        let body = r#"[{"name":"fixture-identity","kinds":["video"],"description":""}]"#;
        client.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        assert!(tokio::time::timeout(std::time::Duration::from_millis(100), listener.accept()).await.is_err());
    });
    let args = json!({"baseUrl":base,"root":profile.data});
    assert!(!profile.permits("native_job_submit", &args));
    assert!(profile.forge_replay(&args).is_err());
    assert!(profile.permits("native_h3_refmods", &args));
    let rows = crate::jobs::native_h3_refmods(base).await.unwrap();
    assert_eq!(rows[0]["kinds"], json!(["video"]));
    fixture.await.unwrap();
}

#[cfg(test)]
mod live_author_tests {
    use super::*;

    #[test]
    fn new_movie_media_must_be_named_inside_the_selected_roots() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("test");
        let media = temp.path().join("media");
        fs::create_dir(&media).unwrap();
        let portrait = media.join("portrait.png");
        let sibling = media.join("other.png");
        fs::write(&portrait, b"fixture").unwrap();
        fs::write(&sibling, b"fixture").unwrap();
        let launch = Launch { selected_media: vec![portrait.clone()], media: vec![media], ..Default::default() };
        let profile = Profile::create(&launch, data.clone(), data, vec![]).unwrap();
        assert_eq!(profile.ui()["imported"], Value::Null);
        assert_eq!(profile.ui()["media"][0]["media"], "image");
        assert!(profile.media_file(portrait.to_str().unwrap()));
        assert!(!profile.media_file(sibling.to_str().unwrap()));
        assert_eq!(profile.files().count(), 1);
    }

    #[test]
    fn live_forge_rejects_other_routes_models_and_attachment_paths() {
        let author = LiveAuthor {
            config: crate::llm::LlmConfig {
                provider: crate::llm::Provider::Ollama, base_url: "http://127.0.0.1:8792/".into(),
                api_key: String::new(),
            },
            writer: "fixture:local".into(),
        };
        let id = uuid::Uuid::new_v4().to_string();
        let mut body = json!({"request_id":id,"model":"ollama:fixture:local","mode":"REF2VA","see_pictures":false,
          "brief":"A fictional scene","existing_definitions":"binding contract","references":[{"kind":"image"}],
          "settings":{"openai_api_key":"fixture-unused"}});
        let safe = author.forge_body("h3", &body).unwrap();
        assert_eq!(safe["brief"], body["brief"]);
        assert_eq!(safe["existing_definitions"], body["existing_definitions"]);
        assert!(safe.get("settings").is_none());
        assert!(author.forge_body("write",&body).is_err());
        assert!(author.forge_body("release",&body).is_err());
        body["references"][0]["path"] = json!("foreign.png");
        assert!(author.forge_body("h3",&body).is_err());
        body["references"][0] = json!({"kind":"image"});
        body["model"] = json!("openai:foreign");
        assert!(author.forge_body("h3",&body).is_err());
    }
}
