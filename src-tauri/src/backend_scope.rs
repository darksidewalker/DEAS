//! Linux: run the owned ComfyUI backend in its own transient systemd user scope with a
//! `MemoryMax` that leaves the desktop a fixed reserve.
//!
//! Why (incident 2026-12-16, journal): after a few MiniMax H3 + RelayVSR generations
//! `systemd-oomd` killed DEAS's whole app unit (UI, WebKit and backend: 221 processes) for
//! `/user.slice` memory pressure above 60 % for 30 s, at 42.8 GB unit usage. The backend
//! itself peaked at 50.4 GiB (VmHWM) on a 61.7 GiB host during one H3 + RelayVSR run: ComfyUI's
//! RAM-pressure cache and pinned weights fill RAM down to its own small headroom
//! (`--cache-ram` defaults to 10 % of RAM, at most 10 GB; pins keep 2 GB) and the kernel then
//! reclaims hard. ComfyUI reads its own cgroup's `memory.max` at import
//! (`comfy/system_memory.py::virtual_memory_total/available`) and sizes the cache headroom and
//! the pinned-memory budget against it, so a limit on the backend's own cgroup makes it keep
//! the reserve free by itself; and a separate cgroup means a pressure kill takes the backend
//! only, while the app stays alive and reports the exit.
//!
//! The scope is created over D-Bus with `busctl` right after spawn (before Python has imported
//! torch, let alone ComfyUI's memory module). Any failure leaves the backend where it was and is
//! logged once; it never blocks the start.

const GIB: u64 = 1 << 30;

/// RAM left to the desktop, DEAS's own UI and the page cache: a fifth of the host, at least
/// 4 GiB, at most 16 GiB.
pub(crate) fn reserve(total: u64) -> u64 {
    (total / 5).clamp(4 * GIB, 16 * GIB)
}

/// The backend scope's `MemoryMax`, `None` when the host is too small for a useful limit.
pub(crate) fn memory_max(total: u64) -> Option<u64> {
    total
        .checked_sub(reserve(total))
        .filter(|limit| *limit >= 4 * GIB)
}

/// `MemTotal` from `/proc/meminfo` text, in bytes.
pub(crate) fn mem_total(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let rest = line.strip_prefix("MemTotal:")?;
        let kib: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
        kib.checked_mul(1024)
    })
}

/// Unit name for one backend start: port + PID keep concurrent instances apart.
pub(crate) fn unit_name(port: u16, pid: u32) -> String {
    format!("deas-backend-{port}-{pid}.scope")
}

/// `busctl --user call … StartTransientUnit` arguments that move `pid` into a new scope.
pub(crate) fn busctl_args(unit: &str, pid: u32, max: u64) -> Vec<String> {
    [
        "--user",
        "call",
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
        "StartTransientUnit",
        "ssa(sv)a(sa(sv))",
        unit,
        "fail",
        "4",
        "PIDs",
        "au",
        "1",
        &pid.to_string(),
        "MemoryMax",
        "t",
        &max.to_string(),
        "Description",
        "s",
        "DEAS owned ComfyUI backend",
        "CollectMode",
        "s",
        "inactive-or-failed",
        "0",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// A finite `memory.max` on DEAS's own cgroup or an ancestor (a container, a bounded
/// `systemd-run` session). Moving the backend to a sibling scope would escape that limit, so
/// the backend then stays where it is. `read` maps a cgroup-v2 relative path to its
/// `memory.max` text.
pub(crate) fn inherited_limit(
    self_cgroup: &str,
    total: u64,
    read: impl Fn(&str) -> Option<String>,
) -> Option<u64> {
    let path = self_cgroup
        .lines()
        .find_map(|line| line.strip_prefix("0::"))?;
    let mut current = path.trim().trim_end_matches('/').to_string();
    loop {
        if !current.is_empty() {
            if let Some(limit) = read(&current)
                .and_then(|text| text.trim().parse::<u64>().ok())
                .filter(|limit| *limit < total)
            {
                return Some(limit);
            }
        }
        let cut = current.rfind('/')?;
        current.truncate(cut);
        if current.is_empty() {
            return None;
        }
    }
}

/// Move the freshly spawned backend into its own memory-limited scope. Returns the log line.
pub(crate) fn isolate(pid: u32, port: u16) -> String {
    use std::fs::read_to_string;
    if std::env::var_os("DEAS_BACKEND_SCOPE").is_some_and(|v| v == "off") {
        return "INFO: backend operation=scope outcome=skipped reason=DEAS_BACKEND_SCOPE=off"
            .into();
    }
    let Some(total) = read_to_string("/proc/meminfo")
        .ok()
        .as_deref()
        .and_then(mem_total)
    else {
        return "WARN: backend operation=scope outcome=skipped reason=meminfo-unreadable".into();
    };
    let own = read_to_string("/proc/self/cgroup").unwrap_or_default();
    if let Some(limit) = inherited_limit(&own, total, |path| {
        read_to_string(format!("/sys/fs/cgroup{path}/memory.max")).ok()
    }) {
        return format!(
            "INFO: backend operation=scope outcome=skipped reason=inherited-memory-limit limit_mib={}",
            limit >> 20
        );
    }
    let Some(max) = memory_max(total) else {
        return format!(
            "INFO: backend operation=scope outcome=skipped reason=small-host total_mib={}",
            total >> 20
        );
    };
    let unit = unit_name(port, pid);
    let output = std::process::Command::new("busctl")
        .args(busctl_args(&unit, pid, max))
        .stdin(std::process::Stdio::null())
        .output();
    match output {
        Ok(out) if out.status.success() => format!(
            "INFO: backend operation=scope outcome=isolated unit={unit} memory_max_mib={} reserve_mib={} total_mib={}",
            max >> 20,
            reserve(total) >> 20,
            total >> 20
        ),
        Ok(out) => format!(
            "WARN: backend operation=scope outcome=failed unit={unit} status={}: {}; the backend runs in the app's cgroup, so a memory-pressure kill can take the whole app",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(error) => format!(
            "WARN: backend operation=scope outcome=unavailable ({error}); the backend runs in the app's cgroup, so a memory-pressure kill can take the whole app"
        ),
    }
}

/// `some avg10` from `/proc/pressure/memory`.
pub(crate) fn psi_some_avg10(text: &str) -> Option<f64> {
    let line = text.lines().find(|l| l.starts_with("some "))?;
    line.split_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))?
        .parse()
        .ok()
}

/// `MemAvailable` from `/proc/meminfo` text, in bytes.
pub(crate) fn mem_available(meminfo: &str) -> Option<u64> {
    meminfo.lines().find_map(|line| {
        let rest = line.strip_prefix("MemAvailable:")?;
        let kib: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
        kib.checked_mul(1024)
    })
}

/// Pressure watchdog trigger (owner decision 2026-12-16): memory stall above 10 % over 10 s, or
/// available RAM below half the desktop reserve. Answers the `target_available` to ask the backend
/// for (the full reserve), `None` when calm.
pub(crate) fn watchdog_target(total: u64, available: u64, psi_avg10: f64) -> Option<u64> {
    let reserve = reserve(total);
    (psi_avg10 >= 10.0 || available < reserve / 2).then_some(reserve)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_fires_on_stall_or_low_available_only() {
        let host = 64 * GIB;
        let reserve = reserve(host);
        assert_eq!(watchdog_target(host, 30 * GIB, 0.5), None);
        assert_eq!(watchdog_target(host, 30 * GIB, 12.0), Some(reserve));
        assert_eq!(watchdog_target(host, reserve / 2 - 1, 0.0), Some(reserve));
        let psi = "some avg10=36.58 avg60=4.00 avg300=1.00 total=1\nfull avg10=30.00 avg60=0 avg300=0 total=1\n";
        assert_eq!(psi_some_avg10(psi), Some(36.58));
        assert_eq!(
            mem_available("MemTotal: 10 kB\nMemAvailable:    2048 kB\n"),
            Some(2048 * 1024)
        );
    }

    #[test]
    fn reserve_and_limit_scale_with_the_host() {
        // The incident host: 63158 MiB.
        let host = 63_158 * (1 << 20);
        assert_eq!(reserve(host), host / 5);
        assert_eq!(memory_max(host), Some(host - host / 5));
        assert_eq!(reserve(16 * GIB), 4 * GIB);
        assert_eq!(memory_max(16 * GIB), Some(12 * GIB));
        assert_eq!(reserve(256 * GIB), 16 * GIB);
        assert_eq!(memory_max(256 * GIB), Some(240 * GIB));
        assert_eq!(memory_max(6 * GIB), None);
    }

    #[test]
    fn meminfo_total_parses() {
        let text = "MemTotal:       64674000 kB\nMemFree:         1000 kB\n";
        assert_eq!(mem_total(text), Some(64_674_000 * 1024));
        assert_eq!(mem_total("MemFree: 1 kB\n"), None);
    }

    #[test]
    fn busctl_call_names_pid_limit_and_collect_mode() {
        let args = busctl_args("deas-backend-44947-7.scope", 7, 5 * GIB);
        assert_eq!(args[7], "deas-backend-44947-7.scope");
        assert_eq!(args[9], "4", "property count matches the four properties");
        let props: Vec<&str> = args[10..args.len() - 1]
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(
            props,
            [
                "PIDs",
                "au",
                "1",
                "7",
                "MemoryMax",
                "t",
                &(5 * GIB).to_string(),
                "Description",
                "s",
                "DEAS owned ComfyUI backend",
                "CollectMode",
                "s",
                "inactive-or-failed"
            ]
        );
        assert_eq!(args.last().unwrap(), "0", "no auxiliary units");
    }

    #[test]
    fn an_inherited_finite_limit_keeps_the_backend_in_place() {
        let own = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-deas.service\n";
        let total = 64 * GIB;
        let max = |limits: &'static [(&'static str, &'static str)]| {
            move |path: &str| {
                limits
                    .iter()
                    .find(|(p, _)| *p == path)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(
            inherited_limit(
                own,
                total,
                max(&[
                    (
                        "/user.slice/user-1000.slice/user@1000.service/app.slice/app-deas.service",
                        "max"
                    ),
                    ("/user.slice", "max"),
                ])
            ),
            None
        );
        assert_eq!(
            inherited_limit(
                own,
                total,
                max(&[(
                    "/user.slice/user-1000.slice/user@1000.service/app.slice",
                    "12884901888"
                )])
            ),
            Some(12 * GIB)
        );
        // A "limit" at or above the host total is no limit.
        assert_eq!(
            inherited_limit(own, total, max(&[("/user.slice", "68719476736")])),
            None
        );
        assert_eq!(inherited_limit("", total, max(&[])), None);
    }
}
