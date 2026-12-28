//! Explicit application-only update. No environment, backend or process lifecycle changes.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
use reqwest::Url;
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
use serde::Deserialize;
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
use sha2::{Digest, Sha256};
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
use std::time::Duration;
use tauri::Manager;

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
const API: &str = "https://api.github.com/repos/darksidewalker/DEAS/releases/latest";
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
const MAX_BINARY: u64 = 256 * 1024 * 1024;
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
const MAX_METADATA: u64 = 1024 * 1024;
static UPDATING: AtomicBool = AtomicBool::new(false);
static RESTART_READY: AtomicBool = AtomicBool::new(false);

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
#[derive(Deserialize)]
struct Asset {
    id: u64,
    url: String,
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

pub(crate) fn version(tag: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<_> = tag.strip_prefix('v').unwrap_or(tag).split('.').collect();
    if parts.len() != 3
        || parts.iter().any(|p| {
            p.is_empty()
                || (p.len() > 1 && p.starts_with('0'))
                || !p.bytes().all(|c| c.is_ascii_digit())
        })
    {
        return None;
    }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

/// Unpacks `.tar.gz`/`.7z` release assets.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
#[path = "app_update_packed.rs"]
mod packed;

/// The one release executable a platform may replace itself with: published raw as `asset`, and
/// optionally packed as `packed`, an archive whose single file is named `asset`.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
#[derive(Clone, Copy)]
struct Platform {
    asset: &'static str,
    packed: Option<&'static str>,
    label: &'static str,
}
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
#[derive(Clone, Copy, PartialEq, Debug)]
enum Format {
    #[cfg_attr(all(windows, not(test)), allow(dead_code))]
    Elf,
    #[cfg_attr(not(any(test, all(windows, target_arch = "x86_64"))), allow(dead_code))]
    Pe,
    #[cfg_attr(
        not(any(test, all(windows, target_arch = "aarch64"))),
        allow(dead_code)
    )]
    PeArm64,
}
#[cfg(any(test, all(target_os = "linux", target_arch = "x86_64")))]
const LINUX: Platform = Platform {
    asset: "deas-linux-amd64",
    packed: Some("deas-linux-amd64.tar.gz"),
    label: "Linux x86_64",
};
#[cfg(any(test, all(windows, target_arch = "x86_64")))]
const WINDOWS: Platform = Platform {
    asset: "deas.exe",
    packed: Some("deas-windows-amd64.7z"),
    label: "Windows x86_64",
};
#[cfg(any(test, all(windows, target_arch = "aarch64")))]
const WINDOWS_ARM64: Platform = Platform {
    asset: "deas-windows-arm64.exe",
    packed: None,
    label: "Windows ARM64",
};

/// The release platform this Windows build replaces itself with.
#[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
fn windows_platform() -> Platform {
    #[cfg(target_arch = "aarch64")]
    {
        WINDOWS_ARM64
    }
    #[cfg(target_arch = "x86_64")]
    {
        WINDOWS
    }
}

/// The PE machine this Windows build validates its downloaded executable against.
#[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
fn windows_format() -> Format {
    #[cfg(target_arch = "aarch64")]
    {
        Format::PeArm64
    }
    #[cfg(target_arch = "x86_64")]
    {
        Format::Pe
    }
}

#[cfg(any(test, all(target_os = "linux", target_arch = "x86_64")))]
fn select<'a>(release: &'a Release, current: &str) -> Result<Option<&'a Asset>, String> {
    select_for(release, current, LINUX)
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn select_for<'a>(
    release: &'a Release,
    current: &str,
    platform: Platform,
) -> Result<Option<&'a Asset>, String> {
    let latest = version(&release.tag_name).ok_or("Invalid release version")?;
    if release.draft || release.prerelease {
        return Err("Expected a published stable release".into());
    }
    if latest <= version(current).ok_or("Invalid application version")? {
        return Ok(None);
    }
    // The smaller packed asset when the release has one, else the raw executable. Installers and
    // other archives are never selected.
    let name = platform
        .packed
        .filter(|packed| release.assets.iter().any(|a| a.name == *packed))
        .unwrap_or(platform.asset);
    let mut matching = release.assets.iter().filter(|a| a.name == name);
    let asset = matching.next().ok_or_else(|| {
        format!(
            "Latest release has no {} executable; install manually",
            platform.label
        )
    })?;
    if matching.next().is_some() || asset.size < 64 || asset.size > MAX_BINARY {
        return Err("Invalid or ambiguous release asset size/selection".into());
    }
    let expected = format!(
        "https://github.com/darksidewalker/DEAS/releases/download/{}/{}",
        release.tag_name, name
    );
    if asset.browser_download_url != expected
        || asset.id == 0
        || asset.url
            != format!(
                "https://api.github.com/repos/darksidewalker/DEAS/releases/assets/{}",
                asset.id
            )
    {
        return Err("Untrusted release asset URL".into());
    }
    let hash = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or("Release asset has no GitHub SHA-256 digest; install manually")?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid release asset SHA-256 digest".into());
    }
    Ok(Some(asset))
}

fn log(level: &str, message: &str) {
    let text = format!("{level}: app-update: {message}");
    crate::logs::push(crate::logs::Source::Deas, &text);
    eprintln!("[DEAS] {text}");
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn allowed_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
#[derive(Clone, Copy, PartialEq)]
enum Payload {
    /// Release JSON; never redirects.
    Metadata,
    /// A release asset, redirected to a release host.
    Asset,
    /// A repository tarball. GitHub answers 415 to the asset `Accept` type here
    /// and redirects to its archive host.
    Archive,
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
impl Payload {
    fn accept(self) -> &'static str {
        match self {
            Payload::Asset => "application/octet-stream",
            Payload::Metadata | Payload::Archive => "application/vnd.github+json",
        }
    }

    fn may_redirect_to(self, url: &Url) -> bool {
        match self {
            Payload::Metadata => false,
            Payload::Asset => allowed_url(url),
            Payload::Archive => {
                url.origin().ascii_serialization() == "https://codeload.github.com"
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.fragment().is_none()
            }
        }
    }
}

/// The error for an answer other than 200. The repository is public, so a token is
/// only mentioned where it is the likely cause or helps.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn refused(status: reqwest::StatusCode) -> String {
    let hint = match status.as_u16() {
        401 => " (GitHub rejected the saved token; renew or remove it)",
        403 | 429 => " (GitHub may be limiting requests; try again later or save a GitHub token)",
        _ => "",
    };
    format!("Update server answered {status}{hint}")
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .user_agent("DEAS-app-update")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Cannot create update client".into())
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
async fn response(
    client: &reqwest::Client,
    url: &str,
    limit: u64,
    mut authorization: Option<reqwest::header::HeaderValue>,
    payload: Payload,
) -> Result<reqwest::Response, String> {
    let mut url = Url::parse(url).map_err(|_| "Invalid update URL")?;
    if authorization.is_some() && url.origin().ascii_serialization() != "https://api.github.com" {
        return Err("Update credentials require the exact GitHub API origin".into());
    }
    for redirects in 0..=5 {
        let mut request = client
            .get(url.clone())
            .header(reqwest::header::ACCEPT, payload.accept());
        if let Some(value) = authorization.take() {
            request = request.header(reqwest::header::AUTHORIZATION, value);
        }
        let response = request
            .send()
            .await
            .map_err(|_| "Update download transport failed")?;
        if response.status().is_redirection() {
            if payload == Payload::Metadata || redirects == 5 {
                return Err("Unexpected or excessive update redirects".into());
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|h| h.to_str().ok())
                .ok_or("Missing update redirect destination")?;
            let destination = url
                .join(location)
                .map_err(|_| "Invalid update redirect destination")?;
            if !payload.may_redirect_to(&destination) {
                return Err("Untrusted update redirect destination".into());
            }
            // Never forward API credentials to release hosts, even on same-origin redirects.
            url = destination;
            continue;
        }
        if response.status() != reqwest::StatusCode::OK {
            return Err(refused(response.status()));
        }
        if response.content_length().is_some_and(|size| size > limit) {
            return Err("Update response exceeds size limit".into());
        }
        return Ok(response);
    }
    Err("Excessive update redirects".into())
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
async fn latest(
    client: &reqwest::Client,
    auth: &crate::auth::AuthState,
) -> Result<Release, String> {
    let mut response = response(
        client,
        API,
        MAX_METADATA,
        auth.authorization("github", &Url::parse(API).unwrap())?,
        Payload::Metadata,
    )
    .await?;
    // The API must not redirect into the asset CDN or another API.
    if response.url().as_str() != API {
        return Err("Unexpected release metadata destination".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Release metadata transfer failed")?
    {
        if bytes.len() as u64 + chunk.len() as u64 > MAX_METADATA {
            return Err("Release metadata exceeds size limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid release metadata".into())
}

#[cfg(test)]
fn validate_binary(file: &mut std::fs::File, size: u64, asset: &Asset) -> Result<(), String> {
    validate_as(file, size, asset, Format::Elf)
}

/// Verify a raw asset in place: published size and digest, then the executable image.
#[cfg(test)]
fn validate_as(
    file: &mut std::fs::File,
    size: u64,
    asset: &Asset,
    format: Format,
) -> Result<(), String> {
    install_as(file, size, asset, format, &asset.name).map(drop)
}

/// SHA-256 of the whole file as `sha256:<hex>`, with its first 64 bytes.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn digest_of(file: &mut std::fs::File) -> Result<(String, [u8; 64]), String> {
    use std::io::{Read, Seek, SeekFrom};
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "Cannot read staged update")?;
    let mut digest = Sha256::new();
    let mut header = [0; 64];
    file.read_exact(&mut header)
        .map_err(|_| "Truncated update binary")?;
    digest.update(header);
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|_| "Cannot hash staged update")?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    Ok((format!("sha256:{:x}", digest.finalize()), header))
}

/// Turn the downloaded asset in `file` into the verified executable: check the published size and
/// digest, unpack a packed asset in place, then check the image. Returns the executable's digest.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn install_as(
    file: &mut std::fs::File,
    size: u64,
    asset: &Asset,
    format: Format,
    entry: &str,
) -> Result<String, String> {
    use std::io::{Seek, SeekFrom};
    if size != asset.size {
        return Err("Update binary size mismatch".into());
    }
    let (mut digest, mut header) = digest_of(file)?;
    if !asset
        .digest
        .as_deref()
        .is_some_and(|d| d.eq_ignore_ascii_case(&digest))
    {
        return Err("Update binary SHA-256 mismatch".into());
    }
    if let Some(kind) = packed::packing(&header) {
        // The verified archive moves aside; only its one executable is left in the staged file.
        let mut archive = tempfile::tempfile().map_err(|_| "Cannot unpack the update archive")?;
        file.seek(SeekFrom::Start(0))
            .and_then(|_| std::io::copy(file, &mut archive))
            .and_then(|_| file.set_len(0))
            .and_then(|_| file.seek(SeekFrom::Start(0)))
            .map_err(|_| "Cannot unpack the update archive")?;
        packed::unpack(kind, &mut archive, entry, file, MAX_BINARY)?;
        (digest, header) = digest_of(file)?;
    }
    match format {
        Format::Pe => pe_image(
            file,
            &header,
            0x8664,
            "Release asset is not a Windows x86-64 executable",
        )?,
        Format::PeArm64 => pe_image(
            file,
            &header,
            0xAA64,
            "Release asset is not a Windows ARM64 executable",
        )?,
        // ELF64 little-endian x86_64 executable/shared PIE; other files and machines fail closed.
        Format::Elf => {
            if &header[..7] != b"\x7fELF\x02\x01\x01"
                || !matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
                || u16::from_le_bytes([header[18], header[19]]) != 62
            {
                return Err("Release asset is not a Linux x86_64 ELF executable".into());
            }
        }
    }
    Ok(digest)
}

/// PE32+ executable image (not a DLL) for `expected_machine`; installers/archives and other
/// machines fail closed.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn pe_image(
    file: &mut std::fs::File,
    header: &[u8; 64],
    expected_machine: u16,
    not_pe: &str,
) -> Result<(), String> {
    use std::io::{Read, Seek, SeekFrom};
    if &header[..2] != b"MZ" {
        return Err(not_pe.into());
    }
    let offset = u32::from_le_bytes([header[60], header[61], header[62], header[63]]);
    if !(64..=4096).contains(&offset) {
        return Err(not_pe.into());
    }
    // Signature, COFF header (20 bytes) and the optional-header magic.
    let mut pe = [0u8; 26];
    file.seek(SeekFrom::Start(offset.into()))
        .and_then(|_| file.read_exact(&mut pe))
        .map_err(|_| not_pe)?;
    let characteristics = u16::from_le_bytes([pe[22], pe[23]]);
    if &pe[..4] != b"PE\0\0"
        || u16::from_le_bytes([pe[4], pe[5]]) != expected_machine
        || characteristics & 0x0002 == 0
        || characteristics & 0x2000 != 0
        || u16::from_le_bytes([pe[24], pe[25]]) != 0x20b
    {
        return Err(not_pe.into());
    }
    Ok(())
}

#[cfg(any(test, all(target_os = "linux", target_arch = "x86_64")))]
async fn download(
    client: &reqwest::Client,
    asset: &Asset,
    staged: &mut std::fs::File,
    auth: &crate::auth::AuthState,
) -> Result<(), String> {
    download_as(client, asset, staged, auth, Format::Elf, LINUX.asset)
        .await
        .map(drop)
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
async fn download_as(
    client: &reqwest::Client,
    asset: &Asset,
    staged: &mut std::fs::File,
    auth: &crate::auth::AuthState,
    format: Format,
    entry: &str,
) -> Result<String, String> {
    use std::io::Write;
    let mut response = response(
        client,
        &asset.url,
        asset.size,
        auth.authorization(
            "github",
            &Url::parse(&asset.url).map_err(|_| "Invalid asset API URL")?,
        )?,
        Payload::Asset,
    )
    .await?;
    let mut size = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Update binary transfer failed")?
    {
        size = size
            .checked_add(chunk.len() as u64)
            .ok_or("Update size overflow")?;
        if size > asset.size {
            return Err("Update binary exceeds declared size".into());
        }
        staged
            .write_all(&chunk)
            .map_err(|_| "Cannot write staged update")?;
    }
    install_as(staged, size, asset, format, entry)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux {
    use super::*;
    use std::{
        fs::File,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::{
                ffi::OsStrExt,
                fs::{MetadataExt, PermissionsExt},
            },
        },
        path::Path,
    };

    struct Target {
        dir: crate::downloads::fs::Anchor,
        old: File,
        name: std::ffi::CString,
    }
    impl Target {
        fn open(path: &Path) -> Result<Self, String> {
            let dir = crate::downloads::fs::Anchor::open(
                path.parent().ok_or("Executable has no parent")?,
            )?;
            dir.writable()?;
            // Cross-instance serialization without creating/deleting a persistent lock file.
            if unsafe { libc::flock(dir.0.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                return Err("Another application update is active".into());
            }
            let name = std::ffi::CString::new(
                path.file_name().ok_or("Executable has no name")?.as_bytes(),
            )
            .map_err(|_| "Invalid executable name")?;
            let fd = unsafe {
                libc::openat(
                    dir.0.as_raw_fd(),
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                return Err("Cannot open installed executable safely".into());
            }
            let old = unsafe { File::from_raw_fd(fd) };
            let m = old
                .metadata()
                .map_err(|_| "Cannot inspect installed executable")?;
            if !m.is_file()
                || m.uid() != unsafe { libc::geteuid() }
                || m.mode() & 0o6022 != 0
                || m.nlink() != 1
            {
                return Err("Executable must be an owned regular non-shared file without special/write permissions".into());
            }
            Ok(Self { dir, old, name })
        }
        fn identity_matches(&self, file: &File) -> Result<(), String> {
            let old = self
                .old
                .metadata()
                .map_err(|_| "Cannot inspect old executable")?;
            let new = file
                .metadata()
                .map_err(|_| "Cannot inspect executable identity")?;
            if (old.dev(), old.ino()) != (new.dev(), new.ino()) {
                return Err("Executable changed during update; restart before retrying".into());
            }
            Ok(())
        }
        fn stage_dir(&self) -> std::path::PathBuf {
            format!("/proc/self/fd/{}", self.dir.0.as_raw_fd()).into()
        }
        fn publish(&self, staged: tempfile::NamedTempFile) -> Result<(), String> {
            staged
                .as_file()
                .sync_all()
                .map_err(|_| "Cannot sync staged update")?;
            let fd = unsafe {
                libc::openat(
                    self.dir.0.as_raw_fd(),
                    self.name.as_ptr(),
                    libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                )
            };
            if fd < 0 {
                return Err("Installed executable disappeared during update".into());
            }
            self.identity_matches(&unsafe { File::from_raw_fd(fd) })?;
            staged
                .persist(
                    self.stage_dir()
                        .join(std::ffi::OsStr::from_bytes(self.name.as_bytes())),
                )
                .map_err(|_| "Atomic executable replacement failed; original retained")?;
            // Rename committed: a durability warning cannot truthfully report a failed replacement.
            if self.dir.0.sync_all().is_err() {
                log(
                    "WARN",
                    "Executable replaced but parent directory sync failed",
                );
            }
            Ok(())
        }
    }

    pub(super) async fn update(auth: &crate::auth::AuthState) -> Result<bool, String> {
        if std::env::var_os("APPIMAGE").is_some() || std::env::var_os("APPDIR").is_some() {
            return Err(
                "AppImage self-update is unsupported; replace the AppImage manually".into(),
            );
        }
        let path = std::env::current_exe().map_err(|_| "Cannot locate application executable")?;
        let target = Target::open(&path)?;
        target.identity_matches(
            &File::open("/proc/self/exe").map_err(|_| "Cannot identify running application")?,
        )?;
        log("INFO", "Checking latest stable GitHub release");
        let client = client()?;
        let release = latest(&client, auth).await?;
        let Some(asset) = select(&release, env!("CARGO_PKG_VERSION"))? else {
            return Ok(false);
        };
        let mut staged = tempfile::Builder::new()
            .prefix(".deas-update-")
            .tempfile_in(target.stage_dir())
            .map_err(|_| "Cannot stage update beside executable")?;
        log(
            "INFO",
            &format!("Downloading {} for {}", asset.name, release.tag_name),
        );
        download(&client, asset, staged.as_file_mut(), auth).await?;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o755))
            .map_err(|_| "Cannot set update executable permissions")?;
        target.publish(staged)?;
        Ok(true)
    }

    #[cfg(test)]
    mod tests {
        include!("app_update_linux_tests.rs");
    }
}

struct Active;
impl Drop for Active {
    fn drop(&mut self) {
        UPDATING.store(false, Ordering::Release);
    }
}
async fn run(confirmed: bool, _auth: &crate::auth::AuthState) -> Result<bool, String> {
    if !confirmed {
        return Err("Explicit application-update confirmation is required".into());
    }
    if UPDATING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("An application update is already active".into());
    }
    let _active = Active;
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        tokio::time::timeout(Duration::from_secs(300), linux::update(_auth))
            .await
            .map_err(|_| "Application update timed out; original retained".to_string())?
    }
    #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        tokio::time::timeout(Duration::from_secs(300), windows::update(_auth))
            .await
            .map_err(|_| "Application update timed out; original retained".to_string())?
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
    )))]
    {
        unsupported(crate::repo::newer_release(_auth).await?)
    }
}

#[cfg(any(
    test,
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
#[path = "app_update_windows.rs"]
mod windows;

/// Startup: remove the executable a Windows self-update renamed aside. No-op elsewhere.
pub fn cleanup_previous_update() {
    #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
    windows::cleanup_previous();
}

/// Whether this build can replace its own executable: the raw Linux x86_64 binary (not an
/// AppImage) or the Windows x86_64/ARM64 exe (rename swap). The update dialog skips the app step
/// where this is false instead of failing "Everything".
pub(crate) fn self_update_supported() -> bool {
    cfg!(all(
        windows,
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) || (cfg!(all(target_os = "linux", target_arch = "x86_64"))
        && std::env::var_os("APPIMAGE").is_none()
        && std::env::var_os("APPDIR").is_none())
}

/// Windows swaps the binary while DEAS runs, so the user picks when to restart (OK / Later).
pub(crate) fn restart_prompt() -> bool {
    cfg!(windows)
}

/// The executable a successful Windows swap wrote the new build to.
///
/// Issue #64: after the rename swap, the *running* image reports its own path as `<exe>.old`, so
/// anything that resolves "the current executable" from the live process relaunches the old build -
/// or, as measured on the test PC, appears to restart at all. The swap records the path instead.
#[cfg(any(
    test,
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
static RESTART_TARGET: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

#[cfg(any(
    test,
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn remember_restart_target(path: &std::path::Path) {
    if let Ok(mut slot) = RESTART_TARGET.lock() {
        *slot = Some(path.to_path_buf());
    }
}

#[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
fn recorded_restart_target() -> Option<std::path::PathBuf> {
    RESTART_TARGET.lock().ok().and_then(|slot| slot.clone())
}

/// Which program a restart has to launch: the path the swap recorded, otherwise the running image -
/// and never the renamed-aside `<exe>.old` file, which is the build the update just replaced.
#[cfg(any(
    test,
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn restart_executable(
    running: &std::path::Path,
    recorded: Option<&std::path::Path>,
) -> std::path::PathBuf {
    if let Some(target) = recorded {
        return target.to_path_buf();
    }
    if running.extension().is_some_and(|ext| ext == "old") {
        if let Some(stem) = running.file_stem() {
            return running.with_file_name(stem);
        }
    }
    running.to_path_buf()
}

/// No replacement here, but an up-to-date build must not block ComfyUI/node-pack updates.
#[cfg(any(
    test,
    not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
    ))
))]
fn unsupported(newer: Option<String>) -> Result<bool, String> {
    match newer {
        None => Ok(false),
        Some(tag) => Err(format!(
            "DEAS {tag} is available, but application self-update is unsupported on this platform (including Windows locked executables); download the latest release and replace it after quitting DEAS"
        )),
    }
}

/// `true`: replaced, restart authorized after pending work completes. `false`: no newer release.
#[cfg(feature = "desktop")]
#[tauri::command]
pub async fn native_app_update(
    app: tauri::AppHandle,
    confirmed: bool,
    auth: tauri::State<'_, crate::auth::AuthState>,
) -> Result<bool, String> {
    // Cache the original executable path before Linux replacement unlinks its inode.
    tauri::process::current_binary(&app.env()).map_err(|_| "Cannot locate restart executable")?;
    let replaced = execute(confirmed, &auth).await?;
    if replaced {
        // Record the build now on disk so the UI can report it before the restart
        // (issue #113): the running image keeps its compile-time version until then.
        if let Ok(Some(tag)) = crate::repo::newer_release(&auth).await {
            record_installed_version(&app, &tag);
        }
    }
    Ok(replaced)
}

/// The build recorded as installed on disk, distinct from the running image's
/// compile-time version: an in-place app update replaces the binary, but the
/// running process keeps reporting its own build until it restarts (issue #113).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersion {
    pub running: String,
    pub installed: String,
}

fn version_file(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|dir| dir.join("deas-app.json"))
}

fn record_installed_version(app: &tauri::AppHandle, tag: &str) {
    write_version(version_file(app).as_deref(), tag);
}

/// Pure halves of the record, so the tests need no `AppHandle`.
fn write_version(path: Option<&std::path::Path>, tag: &str) {
    let Some(path) = path else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let version = plain_version(tag);
    let _ = std::fs::write(
        path,
        serde_json::to_vec(&serde_json::json!({ "version": version })).unwrap_or_default(),
    );
}

/// Release tags carry a `v`, the running build does not.
fn plain_version(tag: &str) -> &str {
    tag.strip_prefix('v').unwrap_or(tag)
}

/// The recorded build while it waits for a restart. A record that is not newer than the running
/// build is spent: that restart happened, or the person installed a newer DEAS another way.
fn read_version(path: Option<&std::path::Path>, running: &str) -> String {
    let parts = |version: &str| -> Option<Vec<u64>> {
        version.split('.').map(|part| part.parse().ok()).collect()
    };
    path.and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| {
            // Records written before this strip still hold the tag.
            let recorded = plain_version(value.get("version")?.as_str()?).to_owned();
            (parts(&recorded)? > parts(running)?).then_some(recorded)
        })
        .unwrap_or_else(|| running.to_string())
}

#[tauri::command]
pub fn native_installed_app_version(app: tauri::AppHandle) -> AppVersion {
    let running = env!("CARGO_PKG_VERSION").to_string();
    let installed = read_version(version_file(&app).as_deref(), &running);
    AppVersion { running, installed }
}

async fn execute(confirmed: bool, auth: &crate::auth::AuthState) -> Result<bool, String> {
    let result = run(confirmed, auth).await;
    match &result {
        Ok(true) => {
            RESTART_READY.store(true, Ordering::Release);
            log(
                "INFO",
                "Executable replaced; automatic restart pending completed work",
            );
        }
        Ok(false) => log("INFO", "No newer stable application release"),
        Err(error) => log("ERROR", error),
    }
    result
}

/// §14.6/E14: an agent-API cycle owns the card during a handoff; restarting DEAS then
/// kills the cycle mid-leg. Extracted so the refusal is testable without a live `AppHandle`.
fn restart_fence_gate() -> Result<(), String> {
    crate::resources::fence_wait("application restart").map_or(Ok(()), Err)
}

/// The repository tarball the documentation refresh downloads (issue #113): one
/// request carrying the whole `docs/` tree at the default branch, which is what
/// a fresh checkout would carry.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
const DOCS_TARBALL: &str = "https://api.github.com/repos/darksidewalker/DEAS/tarball/main";

/// What a documentation refresh wrote: file count, the commit the tarball was
/// cut at, and the folder it landed in.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocsUpdate {
    pub files: usize,
    pub commit: String,
    pub path: String,
}

/// Refresh the repository documentation into `<environment>/docs`, replacing its
/// contents so it mirrors a fresh checkout. Explicit and idempotent; also runs
/// as part of an upgrade-all (issue #113). The download/extract machinery is
/// self-update-platform only; elsewhere the command answers honestly.
#[tauri::command]
pub async fn native_update_docs(
    app: tauri::AppHandle,
    auth: tauri::State<'_, crate::auth::AuthState>,
) -> Result<DocsUpdate, String> {
    #[cfg(any(
        test,
        all(target_os = "linux", target_arch = "x86_64"),
        all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
    ))]
    {
        refresh_docs(app, auth).await
    }
    #[cfg(not(any(
        test,
        all(target_os = "linux", target_arch = "x86_64"),
        all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
    )))]
    {
        let _ = (app, auth);
        Err("Documentation refresh is unavailable on this platform".to_string())
    }
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
async fn refresh_docs(
    app: tauri::AppHandle,
    auth: tauri::State<'_, crate::auth::AuthState>,
) -> Result<DocsUpdate, String> {
    let root = app.state::<crate::install::Engine>().environment_root()?;
    let docs = root.join("docs");
    let bytes = docs_tarball(&client()?, &auth).await?;
    let (files, commit) = extract_docs(&bytes, &docs)?;
    Ok(DocsUpdate {
        files,
        commit,
        path: docs.display().to_string(),
    })
}

#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
async fn docs_tarball(
    client: &reqwest::Client,
    auth: &crate::auth::AuthState,
) -> Result<Vec<u8>, String> {
    let url = Url::parse(DOCS_TARBALL).map_err(|_| "Invalid documentation URL")?;
    let authorization = auth.authorization("github", &url)?;
    let mut response = response(
        client,
        DOCS_TARBALL,
        MAX_BINARY,
        authorization,
        Payload::Archive,
    )
    .await?;
    let mut bytes = Vec::new();
    // The archive host sends no length, so the limit is checked while reading.
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Documentation download transport failed")?
    {
        if bytes.len() as u64 + chunk.len() as u64 > MAX_BINARY {
            return Err("Documentation archive exceeds size limit".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Extract the `docs/` tree from a repository tarball into `docs`, replacing its
/// own files; returns the file count and the commit the tarball was cut at. The
/// tarball root is `<owner>-<repo>-<shortsha>`; only files under `docs/` land.
/// A file an earlier refresh wrote and this archive no longer carries is pruned;
/// anything else in the folder is the person's own (an adopted folder can already
/// have a `docs` folder) and stays. A different file under a name DEAS ships moves
/// to [`DOCS_ASIDE`] unless an earlier refresh wrote it.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn extract_docs(tarball: &[u8], docs: &std::path::Path) -> Result<(usize, String), String> {
    let decoder = flate2::read::GzDecoder::new(tarball);
    let mut archive = tar::Archive::new(decoder);
    let earlier: HashSet<String> = docs_list(docs).iter().map(|n| docs_key(n)).collect();
    let mut written: HashSet<String> = HashSet::new();
    let mut commit = String::new();
    for entry in archive
        .entries()
        .map_err(|_| "Documentation archive is unreadable")?
    {
        let mut entry = entry.map_err(|_| "Documentation archive entry failed")?;
        // GitHub puts a `pax_global_header` entry before the repository folder.
        if entry.header().entry_type().is_pax_global_extensions() {
            continue;
        }
        let path = entry
            .path()
            .map_err(|_| "Documentation archive path failed")?
            .to_path_buf();
        let Some(first) = path.components().next() else {
            continue;
        };
        let prefix = first.as_os_str().to_string_lossy().to_string();
        if commit.is_empty() {
            commit = prefix.rsplit('-').next().unwrap_or("").to_string();
        }
        let rel = path.strip_prefix(&prefix).unwrap_or(&path);
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let Some(in_docs) = rel_str.strip_prefix("docs/") else {
            continue;
        };
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let target = docs.join(in_docs);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|_| "Cannot create documentation folder")?;
        }
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes)
            .map_err(|_| "Documentation archive entry failed")?;
        if !std::fs::read(&target).is_ok_and(|own| own == bytes) {
            if !earlier.contains(&docs_key(in_docs)) {
                set_aside(docs, in_docs)?;
            }
            std::fs::write(&target, bytes).map_err(|_| "Documentation file failed to write")?;
        }
        written.insert(in_docs.to_string());
    }
    if written.is_empty() {
        return Err("The repository archive carried no docs/ tree".into());
    }
    prune_docs(docs, &written)?;
    Ok((written.len(), commit))
}

/// Names the refresh wrote, kept beside them. Without this list nothing is pruned.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
const DOCS_LIST: &str = ".deas-docs.json";

/// Folder inside `docs` for files that stood where DEAS puts its own.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
const DOCS_ASIDE: &str = "replaced-by-deas";

/// How two names compare on this system's file systems.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn docs_key(name: &str) -> String {
    if cfg!(windows) {
        name.to_lowercase()
    } else {
        name.to_owned()
    }
}

/// The names the last refresh wrote; empty before the first one.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn docs_list(docs: &std::path::Path) -> Vec<String> {
    std::fs::read(docs.join(DOCS_LIST))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Move `docs/<name>` out of the way, under a name that is still free.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn set_aside(docs: &std::path::Path, name: &str) -> Result<(), String> {
    let taken = |path: &std::path::Path| std::fs::symlink_metadata(path).is_ok();
    let own = docs.join(name);
    if !taken(&own) {
        return Ok(());
    }
    let mut kept = docs.join(DOCS_ASIDE).join(name);
    let mut number = 2;
    while taken(&kept) {
        kept = docs.join(DOCS_ASIDE).join(format!("{number}")).join(name);
        number += 1;
    }
    let failed = |_| format!("Cannot keep your own docs/{name}; nothing in it was changed");
    std::fs::create_dir_all(kept.parent().unwrap_or(docs)).map_err(failed)?;
    std::fs::rename(&own, &kept).map_err(failed)
}

/// Remove files an earlier refresh wrote and this one did not, then record this one.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64"),
    all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))
))]
fn prune_docs(docs: &std::path::Path, written: &HashSet<String>) -> Result<(), String> {
    use std::path::{Component, Path};
    let current: HashSet<String> = written.iter().map(|name| docs_key(name)).collect();
    for name in docs_list(docs) {
        if current.contains(&docs_key(&name)) {
            continue;
        }
        // Only a plain relative name can be one of ours, whatever the list says.
        if Path::new(&name)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            let _ = std::fs::remove_file(docs.join(name));
        }
    }
    let mut names: Vec<&String> = written.iter().collect();
    names.sort();
    let bytes = serde_json::to_vec_pretty(&names).map_err(|e| e.to_string())?;
    std::fs::write(docs.join(DOCS_LIST), bytes)
        .map_err(|_| "Cannot record the documentation files".into())
}

/// Only a successful, confirmed replacement authorizes restarting this process.
#[cfg(feature = "desktop")]
#[tauri::command]
pub fn native_app_restart(
    app: tauri::AppHandle,
    engine: tauri::State<'_, crate::install::Engine>,
    downloads: tauri::State<'_, crate::downloads::DownloadEngine>,
    scans: tauri::State<'_, crate::ModelScanEngine>,
    jobs: tauri::State<'_, crate::jobs::Jobs>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<bool, String> {
    // §14.6/E14: entry refusal while the cycle fence holds; the ready flag is left as it was.
    restart_fence_gate()?;
    if !RESTART_READY.load(Ordering::Acquire) {
        return Err("No confirmed application update is awaiting restart".into());
    }
    let _guard = match operations.enter() {
        Ok(guard) => guard,
        Err(_) => return Ok(false),
    };
    if UPDATING.load(Ordering::Acquire)
        || crate::install::native_install_status(engine.clone()).state == "running"
        || downloads.status()?.state == "running"
        || scans.status().state == "running"
        || jobs.media_move_idle().is_err()
    {
        return Ok(false);
    }
    if RESTART_READY.swap(false, Ordering::AcqRel) {
        log("INFO", "Restarting DEAS to load the updated executable");
        engine.shutdown_backend();
        #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            // Issue #64: Tauri's restart resolves the live image, which after the swap answers as
            // `<exe>.old`. Launch the recorded path ourselves and exit; a failed launch is an error
            // the dialog can show instead of a silently unchanged version.
            let running = tauri::process::current_binary(&app.env())
                .map_err(|_| "Cannot locate restart executable")?;
            let target = restart_executable(&running, recorded_restart_target().as_deref());
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
            match std::process::Command::new(&target).args(&args).spawn() {
                Ok(_) => {
                    log(
                        "INFO",
                        &format!(
                            "Updated executable launched; this process is exiting ({})",
                            target.display()
                        ),
                    );
                    std::process::exit(0);
                }
                Err(error) => {
                    log(
                        "ERROR",
                        &format!("Restart could not launch {}: {error}", target.display()),
                    );
                    return Err(format!(
                        "The update is installed, but DEAS could not start the new version ({error}). Quit DEAS and start it again."
                    ));
                }
            }
        }
        #[cfg(not(all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))))]
        // Tauri can restart directly if posting its exit event fails.
        app.request_restart();
    }
    Ok(true)
}

#[cfg(test)]
#[path = "app_update_tests.rs"]
mod tests;
