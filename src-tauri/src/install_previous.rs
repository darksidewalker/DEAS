//! One step back from the last ComfyUI update (issue #119): which commit the owned checkout held
//! before, and which DaSiWa node pack stood beside it. Read from the checkouts' own Git logs, so it
//! also works for updates made by older DEAS versions. Read-only and offline.
use super::{isolated, Command};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Core {
    pub revision: String,
    /// `__version__` of that commit, empty when it cannot be read.
    pub version: String,
    /// Commit time, Unix seconds.
    pub date: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Previous {
    pub from: Core,
    pub to: Core,
    /// Node-pack commit in use before that update; `None` keeps the current one.
    #[serde(skip)]
    pub nodepack: Option<String>,
}

fn sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `.git/logs/HEAD` as (commit, Unix time), oldest first.
fn log(repo: &Path) -> Vec<(String, i64)> {
    let text = std::fs::read(repo.join(".git/logs/HEAD")).unwrap_or_default();
    String::from_utf8_lossy(&text)
        .lines()
        .filter_map(|line| {
            let head = line.split('\t').next()?;
            let revision = head.split(' ').nth(1).filter(|text| sha(text))?;
            let time = head.rsplit(' ').nth(1)?.parse().ok()?;
            Some((revision.to_owned(), time))
        })
        .collect()
}

/// The entry that brought `revision` in most recently, repeats of it skipped.
fn arrival(log: &[(String, i64)], revision: &str) -> Option<usize> {
    let mut at = log.iter().rposition(|(r, _)| r == revision)?;
    while at > 0 && log[at - 1].0 == revision {
        at -= 1;
    }
    Some(at)
}

/// `recorded` is the revision of the last update that passed its checks (deas-install.json). It
/// differs from the checkout after a failed update or a failed step back; both can go back too.
/// Only an older commit is offered: after a step back the next older one is not.
fn choose(
    log: &[(String, i64)],
    recorded: Option<&str>,
    date: impl Fn(&str) -> Option<i64>,
) -> Option<(String, String, i64)> {
    let head = log.last()?.0.as_str();
    let (from, to) = match recorded {
        Some(recorded) if recorded != head => {
            if date(recorded)? < date(head)? {
                (head, recorded)
            } else {
                (recorded, head)
            }
        }
        _ => {
            let at = arrival(log, head)?.checked_sub(1)?;
            (head, log[at].0.as_str())
        }
    };
    let updated = log[arrival(log, from)?].1;
    (date(to)? < date(from)?).then(|| (from.to_owned(), to.to_owned(), updated))
}

fn show(git: &Path, root: &Path, repo: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new(git);
    isolated(&mut command, root);
    command.args(args).current_dir(repo);
    let command = command.as_std_mut();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command.stdin(std::process::Stdio::null()).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// When the current node-pack ref was chosen, for the install manifest: carried over while the ref
/// stays the same, `None` for a ref nobody changed.
pub(super) fn nodepack_since(root: &Path, reference: &str) -> Option<i64> {
    let manifest: serde_json::Value = std::fs::read(root.join("deas-install.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    // Manifests of older DEAS versions have no ref: they always followed the default.
    if manifest["nodepackRef"]
        .as_str()
        .unwrap_or(super::NODEPACK_REF)
        == reference
    {
        return manifest["nodepackRefSince"].as_i64();
    }
    Some(super::progress::now() as i64)
}

/// The node-pack commit in use before `updated`. A version the user chose since then is kept: going
/// back concerns ComfyUI, not that choice.
fn choose_nodepack(log: &[(String, i64)], updated: i64, since: Option<i64>) -> Option<String> {
    let current = log.last()?;
    log.iter()
        .rev()
        .find(|(_, time)| *time < updated)
        .filter(|(_, time)| since.is_none_or(|since| *time >= since))
        .or(Some(current))
        .map(|(revision, _)| revision.clone())
}

pub(super) fn find(git: &Path, root: &Path) -> Option<Previous> {
    let comfy = root.join("ComfyUI");
    let manifest: serde_json::Value = std::fs::read(root.join("deas-install.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let date = |revision: &str| {
        show(git, root, &comfy, &["show", "-s", "--format=%ct", revision])?
            .parse()
            .ok()
    };
    let recorded = manifest["comfyRevision"].as_str().filter(|r| sha(r));
    let (from, to, updated) = choose(&log(&comfy), recorded, date)?;
    let core = |revision: String| {
        let file = format!("{revision}:comfyui_version.py");
        let version = show(git, root, &comfy, &["show", &file])
            .and_then(|text| Some(text.split('"').nth(1)?.to_owned()))
            .unwrap_or_default();
        Some(Core {
            date: date(&revision)?,
            version,
            revision,
        })
    };
    let pack = log(&comfy.join("custom_nodes/ComfyUI-DaSiWa-Nodes"));
    Some(Previous {
        from: core(from)?,
        to: core(to)?,
        // An update fetches ComfyUI first, so the pack's own change is later.
        nodepack: choose_nodepack(&pack, updated, manifest["nodepackRefSince"].as_i64()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_step_back_from_the_last_change_and_never_forward() {
        // The digit is also the commit date.
        let rev = |n: u8| char::from(b'0' + n).to_string().repeat(40);
        let date = |r: &str| r[..1].parse::<i64>().ok();
        let entries = |list: &[u8]| -> Vec<(String, i64)> {
            list.iter()
                .enumerate()
                .map(|(i, n)| (rev(*n), 100 + i as i64))
                .collect()
        };
        let pick = |list: &[u8], recorded: Option<u8>| {
            let recorded = recorded.map(rev);
            choose(&entries(list), recorded.as_deref(), date)
        };
        assert_eq!(pick(&[1], Some(1)), None, "a fresh install");
        assert_eq!(pick(&[], None), None);
        // Updates that found nothing new do not hide the last real change.
        assert_eq!(pick(&[1, 2, 2, 2], Some(2)), Some((rev(2), rev(1), 101)));
        assert_eq!(pick(&[1, 2, 1], Some(1)), None, "already back");
        assert_eq!(
            pick(&[1, 2, 1, 2], Some(2)),
            Some((rev(2), rev(1), 103)),
            "updated again"
        );
        assert_eq!(
            pick(&[1, 2, 3], Some(2)),
            Some((rev(3), rev(2), 102)),
            "the last update failed"
        );
        assert_eq!(
            pick(&[1, 2, 1], Some(2)),
            Some((rev(2), rev(1), 101)),
            "the last step back failed"
        );
    }

    #[test]
    fn going_back_keeps_a_node_pack_version_chosen_since_then() {
        let log = [("a", 10), ("b", 21), ("c", 31)].map(|(r, t)| (r.to_owned(), t));
        let pick = |updated, since| choose_nodepack(&log, updated, since).unwrap();
        assert_eq!(pick(30, None), "b");
        assert_eq!(pick(30, Some(15)), "b", "chosen before that update");
        assert_eq!(pick(30, Some(30)), "c", "chosen with that update");
        assert_eq!(pick(5, None), "c", "nothing older is known");
        assert_eq!(choose_nodepack(&[], 5, None), None);
    }

    #[test]
    fn the_time_of_a_choice_is_kept_while_the_ref_stays() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(nodepack_since(tmp.path(), "main"), None);
        assert!(nodepack_since(tmp.path(), "v1").is_some());
        std::fs::write(
            tmp.path().join("deas-install.json"),
            r#"{"nodepackRef":"v1","nodepackRefSince":7}"#,
        )
        .unwrap();
        assert_eq!(nodepack_since(tmp.path(), "v1"), Some(7));
        assert!(nodepack_since(tmp.path(), "main").is_some_and(|t| t > 7));
    }

    #[test]
    fn reads_commits_version_and_the_matching_node_pack_from_real_checkouts() {
        let Some(git) = super::super::git_path(None) else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let comfy = root.join("ComfyUI");
        let pack = comfy.join("custom_nodes/ComfyUI-DaSiWa-Nodes");
        std::fs::create_dir_all(&pack).unwrap();
        let commit = |repo: &Path, version: &str, time: i64| {
            std::fs::write(
                repo.join("comfyui_version.py"),
                format!("__version__ = \"{version}\"\n"),
            )
            .unwrap();
            for args in [&["add", "comfyui_version.py"][..], &["commit", "-qm", "x"]] {
                let done = std::process::Command::new(&git)
                    .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
                    .args(["-c", "commit.gpgsign=false"])
                    .args(args)
                    .env("GIT_COMMITTER_DATE", format!("{time} +0000"))
                    .current_dir(repo)
                    .status()
                    .unwrap();
                assert!(done.success());
            }
            show(&git, root, repo, &["rev-parse", "HEAD"]).unwrap()
        };
        for repo in [&comfy, &pack] {
            show(&git, root, repo, &["init", "-q", "."]).unwrap();
        }
        let old = commit(&comfy, "0.48.0", 1_700_000_000);
        let old_pack = commit(&pack, "1", 1_700_000_001);
        assert_eq!(find(&git, root), None);
        let new = commit(&comfy, "0.50.0", 1_700_000_100);
        commit(&pack, "2", 1_700_000_101);
        let found = find(&git, root).unwrap();
        assert_eq!(found.from.version, "0.50.0");
        assert_eq!(found.from.revision, new);
        assert_eq!(found.to.version, "0.48.0");
        assert_eq!(found.to.revision, old);
        assert_eq!(found.nodepack, Some(old_pack));
    }
}
