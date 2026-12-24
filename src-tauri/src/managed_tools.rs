//! Programs DEAS runs on the host itself: Git for its own checkouts and FFmpeg/ffprobe for local
//! media work. The PC's own programs always come first. On Windows DEAS can put pinned,
//! checksum-verified copies into the environment's runtime folder (`runtime/git`, `runtime/ffmpeg`);
//! nothing outside the environment, PATH or the registry is changed. On Linux the distribution's
//! package is named instead.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::RwLock,
};

/// One pinned Windows archive. Digests come from the release page and are checked before unpacking.
pub(crate) struct Pinned {
    pub id: &'static str,
    pub version: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    /// Archive folder that becomes `runtime/<id>`; empty = the whole archive.
    pub folder: &'static str,
    /// A program that must exist after unpacking.
    pub program: &'static str,
}
/// Largest accepted archive; both pins are well below it.
pub(crate) const ARCHIVE_LIMIT: usize = 256 * 1024 * 1024;
const UNPACKED_LIMIT: u64 = 1024 * 1024 * 1024;

#[cfg(not(target_arch = "aarch64"))]
pub(crate) const GIT: Pinned = Pinned {
    id: "git",
    version: "MinGit 2.56.1.2",
    url: "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/MinGit-2.56.1.2-64-bit.zip",
    sha256: "e9a9cad9be796c049d2bf709aadb728d85615011675b8e0c67548bda66f30d28",
    folder: "",
    program: "cmd/git.exe",
};
#[cfg(target_arch = "aarch64")]
pub(crate) const GIT: Pinned = Pinned {
    id: "git",
    version: "MinGit 2.56.1.2",
    url: "https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/MinGit-2.56.1.2-arm64.zip",
    sha256: "84ae1d8b39131a6ad363004a3681cc9fa7490ce8eb82bc4f956fa047a2701caf",
    folder: "",
    program: "cmd/git.exe",
};
/// x86_64 only; Windows on ARM runs it through its x64 emulation. The shared build ships ffmpeg and
/// ffprobe with one set of libraries (about 100 MB instead of 252 MB for the static one).
pub(crate) const FFMPEG: Pinned = Pinned {
    id: "ffmpeg",
    version: "FFmpeg 9.1",
    url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-full_build-shared.zip",
    sha256: "d010a19b78d5eae62dca8d4c7f195acd56dae8ed6fb85f72821edd9437da2898",
    folder: "ffmpeg-9.1-full_build-shared/bin",
    program: "ffprobe.exe",
};
pub(crate) fn pinned(id: &str) -> Option<&'static Pinned> {
    [&GIT, &FFMPEG].into_iter().find(|tool| tool.id == id)
}

/// The environment whose runtime folder may hold DEAS's own copies.
static ENVIRONMENT: RwLock<Option<PathBuf>> = RwLock::new(None);
pub(crate) fn use_environment(root: &Path) {
    *ENVIRONMENT.write().unwrap_or_else(|e| e.into_inner()) = Some(root.to_owned());
}
fn environment() -> Option<PathBuf> {
    ENVIRONMENT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn file_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}
fn runnable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    meta.is_file()
}
pub(crate) fn in_path(name: &str, paths: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(paths)
        .map(|dir| dir.join(file_name(name)))
        .find(|path| runnable(path))
        .and_then(|path| dunce::canonicalize(path).ok())
}
fn on_path(name: &str) -> Option<PathBuf> {
    in_path(name, &std::env::var_os("PATH")?)
}
/// DEAS's own copy inside an environment. `venv` holds the FFmpeg of the Linux install option.
pub(crate) fn managed(name: &str, root: &Path) -> Option<PathBuf> {
    let folders = match name {
        "git" => vec![root.join("runtime/git/cmd")],
        _ => vec![
            root.join("runtime/ffmpeg"),
            root.join(crate::install::VENV_BIN),
        ],
    };
    folders
        .into_iter()
        .map(|dir| dir.join(file_name(name)))
        .find(|path| runnable(path))
}
/// Git for a checkout of `root`: the PC's own, else DEAS's copy.
pub(crate) fn git(root: Option<&Path>) -> Option<PathBuf> {
    on_path("git").or_else(|| managed("git", root?))
}
/// What to run for `ffmpeg`/`ffprobe`. Without any copy the plain name stays, so the caller's own
/// "not installed" message is unchanged.
pub(crate) fn program(name: &str) -> OsString {
    if on_path(name).is_some() {
        return name.into();
    }
    environment()
        .and_then(|root| managed(name, &root))
        .map_or_else(|| name.into(), PathBuf::into_os_string)
}
/// Folders with DEAS's own FFmpeg for the backend's PATH.
pub(crate) fn backend_path(root: &Path) -> Option<PathBuf> {
    let dir = root.join("runtime/ffmpeg");
    dir.is_dir().then_some(dir)
}

/// The CA list that came with DEAS's own Git. DEAS runs Git without its system configuration, so the
/// list is named explicitly instead of relying on a built-in path.
pub(crate) fn git_ca_bundle(root: &Path) -> Option<PathBuf> {
    ["ucrt64", "clangarm64", "mingw64"]
        .iter()
        .map(|dir| {
            root.join("runtime/git")
                .join(dir)
                .join("etc/ssl/certs/ca-bundle.crt")
        })
        .find(|path| path.is_file())
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub id: &'static str,
    /// `system`, `managed` or `missing`.
    pub source: &'static str,
    /// Programs that were not found, e.g. `ffprobe` beside the Linux option's FFmpeg.
    pub missing: Vec<&'static str>,
    /// DEAS can download its pinned copy here (Windows).
    pub installable: bool,
    /// Linux: the command that installs the distribution's package.
    pub hint: Option<String>,
}
pub(crate) fn status(root: Option<&Path>) -> Vec<Tool> {
    [("git", &["git"][..]), ("ffmpeg", &["ffmpeg", "ffprobe"])]
        .into_iter()
        .map(|(id, programs)| {
            let system = programs.iter().all(|name| on_path(name).is_some());
            let missing: Vec<_> = programs
                .iter()
                .copied()
                .filter(|name| {
                    on_path(name).is_none() && root.and_then(|r| managed(name, r)).is_none()
                })
                .collect();
            Tool {
                id,
                source: match (system, missing.is_empty()) {
                    (true, _) => "system",
                    (false, true) => "managed",
                    _ => "missing",
                },
                installable: cfg!(windows) && !missing.is_empty(),
                hint: (!cfg!(windows) && !missing.is_empty()).then(|| package_command(id)),
                missing,
            }
        })
        .collect()
}

/// `sudo apt install git` and its siblings, from `/etc/os-release`.
pub(crate) fn package_command(package: &str) -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    package_command_for(&release, package)
}
fn package_command_for(release: &str, package: &str) -> String {
    let ids: Vec<String> = release
        .lines()
        .filter_map(|line| {
            line.strip_prefix("ID=")
                .or_else(|| line.strip_prefix("ID_LIKE="))
        })
        .flat_map(|value| {
            value
                .trim_matches('"')
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    let like = |names: &[&str]| ids.iter().any(|id| names.contains(&id.as_str()));
    if like(&["debian", "ubuntu"]) {
        format!("sudo apt install {package}")
    } else if like(&["fedora", "rhel", "centos"]) {
        format!("sudo dnf install {package}")
    } else if like(&["arch"]) {
        format!("sudo pacman -S {package}")
    } else if like(&["suse", "opensuse"]) || ids.iter().any(|id| id.starts_with("opensuse")) {
        format!("sudo zypper install {package}")
    } else if like(&["alpine"]) {
        format!("sudo apk add {package}")
    } else {
        // Unknown distribution: the package has this name nearly everywhere.
        package.to_owned()
    }
}

/// Check the digest, unpack beside the target and swap it in, so a stopped run never leaves a
/// half-unpacked program behind.
pub(crate) fn unpack(tool: &Pinned, bytes: &[u8], root: &Path) -> Result<PathBuf, String> {
    if format!("{:x}", Sha256::digest(bytes)) != tool.sha256 {
        return Err(format!(
            "{} archive checksum mismatch; refusing to use it",
            tool.version
        ));
    }
    let runtime = root.join("runtime");
    let staged = tempfile::Builder::new()
        .prefix(&format!(".{}-", tool.id))
        .tempdir_in(&runtime)
        .map_err(|e| e.to_string())?;
    extract(bytes, tool.folder, staged.path())?;
    if !staged.path().join(tool.program).is_file() {
        return Err(format!(
            "{} archive did not contain {}",
            tool.version, tool.program
        ));
    }
    let target = runtime.join(tool.id);
    match std::fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&target)
            .map_err(|e| format!("Cannot replace {} (is it in use?): {e}", target.display()))?,
        Ok(_) => return Err(format!("{} is not a folder", target.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    let staged = staged.keep();
    std::fs::rename(&staged, &target).map_err(|e| {
        let _ = std::fs::remove_dir_all(&staged);
        e.to_string()
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
    }
    Ok(target.join(tool.program))
}
fn extract(bytes: &[u8], folder: &str, target: &Path) -> Result<(), String> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let path = entry
            .enclosed_name()
            .ok_or("Archive contains an unsafe path")?;
        let Ok(path) = path.strip_prefix(folder) else {
            continue;
        };
        if path.as_os_str().is_empty() {
            continue;
        }
        let path = target.join(path);
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            continue;
        }
        if entry.is_symlink() {
            return Err("Archive contains a link".into());
        }
        total += entry.size();
        if total > UNPACKED_LIMIT {
            return Err("Archive exceeds the unpacked size limit".into());
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }
    fn tool(bytes: &[u8]) -> Pinned {
        Pinned {
            sha256: Box::leak(format!("{:x}", Sha256::digest(bytes)).into_boxed_str()),
            folder: "build/bin",
            program: "tool.exe",
            ..FFMPEG
        }
    }

    #[test]
    fn unpacks_only_the_wanted_folder_and_replaces_an_older_copy_whole() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("runtime/ffmpeg/old.dll");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "old").unwrap();
        let bytes = archive(&[("build/bin/tool.exe", b"new"), ("build/doc/readme", b"x")]);
        let program = unpack(&tool(&bytes), &bytes, root.path()).unwrap();
        assert_eq!(std::fs::read(&program).unwrap(), b"new");
        assert!(!old.exists());
        let left: Vec<_> = std::fs::read_dir(root.path().join("runtime"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["ffmpeg"], "no staging folder stays");
    }

    #[test]
    fn a_wrong_checksum_or_unsafe_archive_changes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let kept = root.path().join("runtime/ffmpeg/kept");
        std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
        std::fs::write(&kept, "kept").unwrap();
        let good = archive(&[("build/bin/tool.exe", b"new")]);
        assert!(unpack(&FFMPEG, &good, root.path())
            .unwrap_err()
            .contains("checksum mismatch"));
        let escape = archive(&[("build/bin/tool.exe", b"new"), ("../../escape", b"x")]);
        assert!(unpack(&tool(&escape), &escape, root.path()).is_err());
        let empty = archive(&[("build/bin/other", b"new")]);
        assert!(unpack(&tool(&empty), &empty, root.path())
            .unwrap_err()
            .contains("did not contain"));
        assert_eq!(std::fs::read(&kept).unwrap(), b"kept");
        assert!(!root.path().join("escape").exists());
    }

    #[test]
    fn names_the_package_command_of_the_distribution() {
        for (release, expected) in [
            ("ID=ubuntu\nID_LIKE=debian\n", "sudo apt install git"),
            (
                "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
                "sudo apt install git",
            ),
            ("ID=fedora\n", "sudo dnf install git"),
            ("ID=cachyos\nID_LIKE=arch\n", "sudo pacman -S git"),
            ("ID=\"opensuse-tumbleweed\"\n", "sudo zypper install git"),
            ("ID=void\n", "git"),
            ("", "git"),
        ] {
            assert_eq!(package_command_for(release, "git"), expected);
        }
    }

    #[test]
    fn an_environment_copy_is_found_by_its_own_name_only() {
        let root = tempfile::tempdir().unwrap();
        let name = |n: &str| root.path().join("runtime").join(n);
        assert_eq!(managed("git", root.path()), None);
        for path in [
            name("git/cmd").join(file_name("git")),
            name("ffmpeg").join(file_name("ffprobe")),
        ] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "x").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        assert!(managed("git", root.path()).is_some());
        assert!(managed("ffprobe", root.path()).is_some());
        assert_eq!(managed("ffmpeg", root.path()), None);
        assert_eq!(backend_path(root.path()), Some(name("ffmpeg")));
    }
}
