//! Free-space estimate before an installation or update. Models are never part of it.
use super::Backend;
use serde::{Deserialize, Serialize};
use std::path::Path;

const GB: u64 = 1_000_000_000;
/// Free space that should be left after an install; below it the plan warns.
const HEADROOM: u64 = 5 * GB;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    /// It fits, but little is left.
    Low,
    /// It does not fit: refused.
    Short,
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Space {
    pub free: u64,
    pub needed: u64,
    pub level: Level,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Work {
    Install,
    Update,
    Torch,
    /// The venv is built again from the download cache.
    Reinstall,
}

/// Measured on a finished Linux NVIDIA environment (2026-12-24): venv 9.4 GB, of it Torch, CUDA
/// libraries and Triton 5.6 GB; Python and uv 0.2 GB; ComfyUI and node packs 0.5 GB. uv links the
/// venv to its cache, so both together take the space once. CPU follows from the same numbers
/// without the GPU part; AMD is not measured and gets a margin on top of NVIDIA.
fn needed(work: Work, backend: &Backend, cached: bool) -> u64 {
    let (whole, torch) = match backend {
        Backend::Cpu | Backend::Intel => (6 * GB, 2 * GB),
        Backend::Nvidia => (12 * GB, 7 * GB),
        Backend::Amd => (15 * GB, 10 * GB),
    };
    match work {
        Work::Install => whole,
        Work::Reinstall if !cached => whole,
        Work::Update | Work::Reinstall => 3 * GB,
        Work::Torch => torch,
    }
}
fn judge(free: u64, needed: u64) -> Space {
    let level = if free < needed {
        Level::Short
    } else if free < needed + HEADROOM {
        Level::Low
    } else {
        Level::Ok
    };
    Space {
        free,
        needed,
        level,
    }
}
#[cfg(test)]
thread_local! {
    /// Test hosts may be nearly full: without a set value there is no estimate.
    pub(super) static FREE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
fn free(_: &Path) -> Option<u64> {
    FREE.get()
}
#[cfg(not(test))]
fn free(path: &Path) -> Option<u64> {
    crate::monitoring::free_bytes(path)
}
/// `None` when the drive cannot be read: no estimate, no refusal.
pub(super) fn check(path: &Path, work: Work, backend: &Backend) -> Option<Space> {
    let existing = path.ancestors().find(|p| p.is_dir())?;
    let cached = path.join("cache/uv").is_dir();
    Some(judge(free(existing)?, needed(work, backend, cached)))
}
pub(crate) fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GB as f64)
}
/// The refusal for an execution-time check.
pub(super) fn refuse(space: Option<Space>) -> Result<(), String> {
    match space {
        Some(space) if space.level == Level::Short => Err(format!(
            "Not enough free space on the environment's drive: about {} are needed and {} are free. Nothing was changed",
            gigabytes(space.needed),
            gigabytes(space.free)
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_below_the_estimate_and_warns_close_to_it() {
        let need = needed(Work::Install, &Backend::Nvidia, false);
        assert_eq!(judge(need - 1, need).level, Level::Short);
        assert_eq!(judge(need, need).level, Level::Low);
        assert_eq!(judge(need + HEADROOM, need).level, Level::Ok);
        let error = refuse(Some(judge(4 * GB, 12 * GB))).unwrap_err();
        assert!(
            error.contains("12.0 GB") && error.contains("4.0 GB"),
            "{error}"
        );
        assert!(refuse(Some(judge(need, need))).is_ok());
        assert!(refuse(None).is_ok());
    }

    #[test]
    fn an_update_needs_less_than_an_install_and_a_lost_cache_means_a_full_download() {
        for backend in [Backend::Cpu, Backend::Nvidia, Backend::Amd] {
            let whole = needed(Work::Install, &backend, false);
            assert!(needed(Work::Update, &backend, true) < whole);
            assert!(needed(Work::Torch, &backend, true) < whole);
            assert_eq!(needed(Work::Reinstall, &backend, false), whole);
            assert!(needed(Work::Reinstall, &backend, true) < whole);
        }
    }

    #[test]
    fn a_target_that_does_not_exist_yet_is_measured_on_its_parent() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(crate::monitoring::free_bytes(tmp.path()).unwrap() > 0);
        let target = tmp.path().join("new/environment");
        assert_eq!(check(&target, Work::Install, &Backend::Cpu), None);
        FREE.set(Some(GB));
        let space = check(&target, Work::Install, &Backend::Cpu).unwrap();
        FREE.set(None);
        assert_eq!((space.free, space.level), (GB, Level::Short));
    }
}
