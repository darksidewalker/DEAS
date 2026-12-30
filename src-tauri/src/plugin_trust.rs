//! The trusted built-in versus untrusted extension boundary (PLAN PL-03 1941).
//!
//! A downloaded executable/UI plugin is untrusted until it carries a trust sidecar whose
//! SHA-256 matches the file; a plugin inside the app's own directory is built-in and trusted.
//! The boundary is checked before a plugin is loaded, so an untrusted download never runs.
use std::path::{Path, PathBuf};

/// The sidecar a downloaded plugin must carry to be trusted.
pub const TRUST_SUFFIX: &str = ".trust";

fn sha256(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// Whether `path` is trusted: built-in (under `builtin_root`) or a downloaded plugin whose
/// `.trust` sidecar records the file's current SHA-256. Returns the reason when untrusted.
pub fn trust(path: &Path, builtin_root: Option<&Path>) -> Result<(), String> {
    if let Some(root) = builtin_root {
        if path.starts_with(root) {
            return Ok(());
        }
    }
    let sidecar = PathBuf::from(format!("{}{TRUST_SUFFIX}", path.display()));
    let want = std::fs::read_to_string(&sidecar).map_err(|_| "no trust sidecar")?;
    let want = want.trim();
    let have = sha256(path)?;
    if want != have {
        return Err("trust sidecar does not match the file".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn native_plugin_trust(path: String) -> Result<bool, String> {
    let p = PathBuf::from(path);
    match trust(&p, None) {
        Ok(()) => Ok(true),
        Err(_) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn untrusted_without_sidecar_and_trusted_with_matching() {
        let dir = tempfile::tempdir().unwrap();
        let plug = dir.path().join("plug.js");
        std::fs::write(&plug, b"module(){}").unwrap();
        assert!(trust(&plug, None).is_err());
        let hash = sha256(&plug).unwrap();
        std::fs::write(format!("{}{TRUST_SUFFIX}", plug.display()), hash).unwrap();
        assert!(trust(&plug, None).is_ok());
        std::fs::write(&plug, b"module(){changed}").unwrap();
        assert!(trust(&plug, None).is_err());
    }
    #[test]
    fn builtin_root_is_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let plug = dir.path().join("built.js");
        std::fs::write(&plug, b"x").unwrap();
        assert!(trust(&plug, Some(dir.path())).is_ok());
    }
}