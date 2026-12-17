//! Read-only NVIDIA discovery and the exact Go baseline Torch profiles.
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Persisted GPU identity in plan/install manifests. The five-field shape is stable so
/// environments created by newer builds stay openable by older ones and vice versa; the
/// owned-manifest round-trip check compares this exact shape.
///
/// It records the hardware the installed packages were provisioned against, not the live
/// system. Backend start verifies against it with [`start_hardware_gate`]: the same physical
/// card (UUID, also used as `CUDA_VISIBLE_DEVICES`) and the same compute capability must still
/// be visible, and the live driver must still satisfy the installed CUDA profile's floor. A
/// plain driver update therefore never invalidates an environment; only the install/update
/// paths (`provision`, `refreshed_hardware`) rewrite this record.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub vendor: String,
    pub name: String,
    /// NVIDIA: the `GPU-…` UUID from nvidia-smi. AMD: `AMD-<pci id>` from lspci (Linux) or DXGI (Windows).
    pub uuid: String,
    pub driver_version: String,
    /// NVIDIA: `major.minor` compute capability. AMD: the gfx target (gfx1030…
    /// gfx1201) resolved by `amd::amd_target`; reused so old plans keep serde shape.
    pub compute_capability: String,
}
/// A visible GPU plus its frame-buffer size in MiB from `nvidia-smi memory.total`.
/// Live probe data for the Backend tab's selector and setup preselection; display only,
/// never persisted into plan or install manifests (see `Hardware`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub vendor: String,
    pub name: String,
    pub uuid: String,
    pub driver_version: String,
    pub compute_capability: String,
    pub memory_total_mib: u64,
}
impl From<Hardware> for Gpu {
    /// A persisted identity without live frame-buffer data (unknown size stays 0).
    fn from(hardware: Hardware) -> Self {
        Gpu {
            vendor: hardware.vendor,
            name: hardware.name,
            uuid: hardware.uuid,
            driver_version: hardware.driver_version,
            compute_capability: hardware.compute_capability,
            memory_total_mib: 0,
        }
    }
}
impl Gpu {
    /// The persisted identity without display-only frame-buffer data.
    pub fn hardware(&self) -> Hardware {
        Hardware {
            vendor: self.vendor.clone(),
            name: self.name.clone(),
            uuid: self.uuid.clone(),
            driver_version: self.driver_version.clone(),
            compute_capability: self.compute_capability.clone(),
        }
    }
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Torch {
    pub packages: [String; 3],
    pub index_url: String,
    pub cuda: Option<String>,
}
fn profile(versions: [&str; 3], index: &str, cuda: Option<&str>) -> Torch {
    Torch {
        packages: std::array::from_fn(|i| {
            format!(
                "{}=={}",
                ["torch", "torchvision", "torchaudio"][i],
                versions[i]
            )
        }),
        index_url: format!("https://download.pytorch.org/whl/{index}"),
        cuda: cuda.map(str::to_owned),
    }
}
#[cfg(test)]
pub(crate) fn profile_for_tests(versions: [&str; 3], index: &str, cuda: &str) -> Torch {
    profile(versions, index, Some(cuda))
}
pub fn cpu() -> Torch {
    // CPU baseline aligned with the x86_64 NVIDIA profile (B-14, owner decision
    // 2026-12-14): the 2.15 generation — torch 2.15.0, torchvision 0.29.2 (the
    // cu134/cu135 pairing), torchaudio 2.11.1 (the cpu index's latest and the pair
    // the audio runtime already proves). torchvision 0.29.2+cpu is published as
    // py3-none x3 platforms (version-independent, cp312-compatible); torch 2.15.0+cpu
    // cp312 wheels exist for Linux/Windows x86_64 (and even win_arm64, but torchaudio
    // 2.11.1+cpu has no win_arm64 wheel, so the win_arm64 CPU block stays correct).
    // Verified on the live cpu index 2026-12-14. Not Go's unpinned default.
    profile(["2.15.0", "0.29.2", "2.11.1"], "cpu", None)
}
/// Installer-proven ROCm pins (dasiwa-comfyui-installer amd.go); the pins carry
/// their `+rocm` build tag, so no index-family suffix is appended anywhere.
/// `cuda: None`; node wheels use the Vulkan llama-cpp family (`install::llama_family`).
pub fn amd(target: &str) -> Torch {
    Torch {
        packages: [
            format!("torch[device-{target}]==2.13.0+rocm10.0.0"),
            format!("torchvision[device-{target}]==0.28.0+rocm10.0.0"),
            "torchaudio==2.11.0.2+rocm10.0.0".into(),
        ],
        index_url: crate::amd::AMD_INDEX_URL.into(),
        cuda: None,
    }
}
/// NVIDIA's out-of-tree Torch index: the only publisher of the `+cu135` win_arm64
/// wheels (download.pytorch.org ships no Windows ARM64 CUDA builds).
pub const NVIDIA_WIN_ARM64_INDEX_URL: &str = "https://pypi.nvidia.com/nvtorch_oot/";
pub fn select(h: &Hardware) -> Result<Torch, String> {
    select_for(h, cfg!(all(windows, target_arch = "aarch64")))
}
/// The profile gate split by target so tests can exercise the Windows ARM64 branch
/// on any host: `win_arm64` is the compile-time target decision, never a runtime flag.
pub(crate) fn select_for(h: &Hardware, win_arm64: bool) -> Result<Torch, String> {
    let name = h.name.to_ascii_uppercase();
    let cc: f32 = h
        .compute_capability
        .parse()
        .map_err(|_| "NVIDIA_GPU: invalid compute capability; update nvidia-smi and re-plan")?;
    let driver = driver_parts(&h.driver_version)?;
    if win_arm64 {
        let legacy = name.contains("GTX 10")
            || name.contains("PASCAL")
            || name.contains("LEGACY")
            || (6.0..6.2).contains(&cc);
        if legacy {
            return Err("NVIDIA_GPU: Windows ARM64 CUDA wheels require compute capability 7.5–12.x (no Pascal/CUDA 12.1 win_arm64 wheels)".into());
        }
        if !(7.5..13.0).contains(&cc) {
            return Err("NVIDIA_GPU: supported baseline requires Pascal 6.0/6.1 or compute capability 7.5–12.x; no CPU fallback".into());
        }
        if driver < driver_floor(Some("13.5")).unwrap_or(&[580]).to_vec() {
            return Err(
                "NVIDIA_DRIVER: CUDA 13.5 requires driver >=580; update and re-plan".into(),
            );
        }
        return Ok(Torch {
            packages: [
                "torch==2.15.0+cu135".into(),
                "torchvision==0.29.2+cu135".into(),
                "torchaudio==2.11.1+cu135".into(),
            ],
            index_url: NVIDIA_WIN_ARM64_INDEX_URL.into(),
            cuda: Some("13.5".into()),
        });
    }
    let legacy = name.contains("GTX 10")
        || name.contains("PASCAL")
        || name.contains("LEGACY")
        || (6.0..6.2).contains(&cc);
    if legacy {
        if !(6.0..6.2).contains(&cc) {
            return Err("NVIDIA_GPU: legacy name/capability mismatch; no CPU fallback".into());
        }
        if driver
            < driver_floor(Some("12.1"))
                .unwrap_or(&[525, 60, 13])
                .to_vec()
        {
            return Err(
                "NVIDIA_DRIVER: CUDA 12.1 requires Linux driver >=525.60.13; update and re-plan"
                    .into(),
            );
        }
        return Ok(profile(["2.4.1", "0.19.1", "2.4.1"], "cu121", Some("12.1")));
    }
    if !(7.5..13.0).contains(&cc) {
        return Err("NVIDIA_GPU: supported baseline requires Pascal 6.0/6.1 or compute capability 7.5–12.x; no CPU fallback".into());
    }
    if driver < driver_floor(Some("13.4")).unwrap_or(&[580]).to_vec() {
        return Err(
            "NVIDIA_DRIVER: CUDA 13.4 requires Linux driver >=580; update and re-plan".into(),
        );
    }
    // B-14 (owner decision 2026-12-14): align every CUDA 13.x GPU on the latest working
    // pair — cu134 is download.pytorch.org's torch-2.15 family (its only version), the
    // same trio the ARM64 cu135 profile carries, so the Triton 3.9 <-> Torch 2.15 pairing
    // is guaranteed on both architectures. (Go's config maps 13.x to the cu130 trio;
    // DEAS moves ahead of it.)
    Ok(profile(
        ["2.15.0", "0.29.2", "2.11.1"],
        "cu134",
        Some("13.4"),
    ))
}
/// Dotted driver/toolkit version as number components. An unparsable version is a gate
/// failure, never a silent pass; the driver string comes from `nvidia-smi`, not the frontend.
pub fn driver_parts(version: &str) -> Result<Vec<u32>, String> {
    version
        .split('.')
        .map(|part| {
            part.parse().map_err(|_| {
                format!(
                    "NVIDIA_DRIVER: invalid driver version {version}; update driver and re-plan"
                )
            })
        })
        .collect()
}
/// Minimum NVIDIA driver branch for a CUDA major version: CUDA release notes Table 2
/// ("CUDA Toolkit and Minimum Required Driver Version for CUDA Minor Version Compatibility"):
/// 13.x >= 580, 12.x >= 525, 11.x >= 450. `12.1` carries the stricter floor of the Pascal
/// cu121 pin that `select` installs, so the planning gate and the start gate never disagree.
/// `None` (a CPU profile, or a CUDA major this build does not know) has no NVIDIA floor.
pub fn driver_floor(cuda: Option<&str>) -> Option<&'static [u32]> {
    const FLOORS: &[(&str, &[u32])] = &[
        ("12.1", &[525, 60, 13]),
        ("12.", &[525]),
        ("13.", &[580]),
        ("11.", &[450]),
    ];
    cuda.and_then(|cuda| {
        FLOORS
            .iter()
            .find(|(major, _)| cuda.starts_with(major))
            .map(|(_, floor)| *floor)
    })
}
/// Does a live driver still satisfy the CUDA profile that is already installed in an
/// environment? This is deliberately not `select`: `select` answers what this build would
/// install now, the floor answers whether the wheels already on disk still run.
pub fn check_driver_floor(cuda: Option<&str>, driver: &str) -> Result<(), String> {
    let Some(floor) = driver_floor(cuda) else {
        return Ok(());
    };
    let actual = driver_parts(driver)?;
    if actual < floor.to_vec() {
        return Err(format!(
            "NVIDIA_DRIVER: driver {} is below the minimum {} for the installed CUDA {} PyTorch profile; update the NVIDIA driver (and reboot after a driver update) or re-plan the backend",
            driver,
            floor
                .iter()
                .map(|part| part.to_string())
                .collect::<Vec<_>>()
                .join("."),
            cuda.unwrap_or("unknown"),
        ));
    }
    Ok(())
}
/// The backend-start hardware gate for an existing environment. The planned card is already
/// matched by UUID by the caller; here the compute capability must be unchanged (another
/// capability may not run the installed PyTorch profile, so a new plan is required) and the
/// live driver must still meet that profile's floor. `Ok(Some(notice))` means the start
/// continues after a driver-only change and the caller logs the notice.
pub fn start_hardware_gate(
    recorded: &Hardware,
    installed_cuda: Option<&str>,
    actual: &Gpu,
) -> Result<Option<String>, String> {
    if actual.compute_capability != recorded.compute_capability {
        return Err(format!(
            "NVIDIA_GPU: compute capability changed ({} -> {}) on {}; the installed PyTorch profile may not support it — use Backend → Update environment, or create a new installation plan",
            recorded.compute_capability, actual.compute_capability, actual.uuid
        ));
    }
    check_driver_floor(installed_cuda, &actual.driver_version).map_err(|error| {
        format!(
            "{error} (driver {} recorded at install)",
            recorded.driver_version
        )
    })?;
    if actual.driver_version == recorded.driver_version {
        return Ok(None);
    }
    Ok(Some(format!(
        "NVIDIA driver {} -> {} on {} ({}); the installed PyTorch profile {} is unchanged and still meets its driver floor",
        recorded.driver_version,
        actual.driver_version,
        actual.name,
        actual.uuid,
        installed_cuda
            .map(|cuda| format!("CUDA {cuda}"))
            .unwrap_or_else(|| "CPU".into()),
    )))
}

fn version(spec: &str) -> Vec<u32> {
    let number = spec.split_once("==").map_or("", |(_, v)| v);
    number.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}
/// The profile this build would install instead of `current`, only when it is a newer Torch on
/// the same device class (CPU stays CPU, CUDA stays CUDA). `probed` is required for CUDA and must
/// pass the same hardware/driver gates as a fresh install.
pub fn newer(current: &Torch, probed: Option<&Gpu>) -> Result<Option<Torch>, String> {
    let target = match (&current.cuda, probed) {
        (None, _) => cpu(),
        (Some(_), Some(hardware)) => select(&hardware.hardware())?,
        (Some(_), None) => return Err("NVIDIA_GPU: hardware probe required".into()),
    };
    let same_class = target.cuda.is_some() == current.cuda.is_some();
    Ok(
        (same_class && version(&target.packages[0]) > version(&current.packages[0]))
            .then_some(target),
    )
}
/// The error for a planned NVIDIA card that no visible GPU matches by UUID — typically a card swap.
/// It names what is visible and the in-app recovery, so nobody edits the owned manifests by hand.
pub fn missing_planned_gpu(recorded: &Hardware, visible: &[Gpu]) -> String {
    let names = visible
        .iter()
        .map(|gpu| gpu.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "NVIDIA_GPU: planned GPU {} ({}) is no longer visible (visible now: {}). After a GPU swap, select the new card under Backend → GPU (the backend must be stopped) or run Backend → Re-run installation; no manual manifest edit is needed",
        recorded.name,
        recorded.uuid,
        if names.is_empty() { "none" } else { &names },
    )
}
/// The visible card an explicit, user-confirmed maintenance action (reinstall, upgrade, PyTorch
/// update) runs against: the planned card by UUID, else — after a card swap — the single visible
/// NVIDIA GPU. Several visible cards without the planned one need an explicit Backend → GPU choice;
/// no card is ever guessed. The caller still gates the replacement's Torch profile.
pub fn planned_or_replacement(recorded: &Hardware, visible: Vec<Gpu>) -> Result<Gpu, String> {
    if let Some(index) = visible.iter().position(|gpu| gpu.uuid == recorded.uuid) {
        return Ok(visible
            .into_iter()
            .nth(index)
            .expect("position is in range"));
    }
    if visible.len() == 1 {
        return Ok(visible.into_iter().next().expect("one visible GPU"));
    }
    Err(missing_planned_gpu(recorded, &visible))
}
fn parse_line(line: &str) -> Result<Gpu, String> {
    let fields: Vec<_> = line.split(',').map(str::trim).collect();
    if fields.len() != 5
        || fields.iter().any(|s| s.is_empty() || *s == "N/A")
        || !fields[0].starts_with("GPU-")
    {
        return Err("NVIDIA_GPU: nvidia-smi returned invalid UUID/name/driver/capability/memory; repair driver and re-plan".into());
    }
    let memory_total_mib = fields[4].parse::<u64>().map_err(|_| {
        "NVIDIA_GPU: nvidia-smi returned a non-numeric memory total; repair driver and re-plan"
    })?;
    Ok(Gpu {
        vendor: "NVIDIA".into(),
        uuid: fields[0].into(),
        name: fields[1].into(),
        driver_version: fields[2].into(),
        compute_capability: fields[3].into(),
        memory_total_mib,
    })
}
/// Every visible GPU, in nvidia-smi index order. A `CUDA_VISIBLE_DEVICES` pin still narrows the list.
/// Integrated NVIDIA SoCs also enumerate a Deep Learning Accelerator / NPU (`DLA-…`, `[N/A]`
/// capability and memory); skip those non-GPU co-processors while still rejecting malformed GPU lines.
pub fn parse_all(output: &str) -> Result<Vec<Gpu>, String> {
    let lines: Vec<_> = output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter(|l| {
            !l.split(',')
                .next()
                .map(str::trim)
                .is_some_and(|uuid| uuid.starts_with("DLA-"))
        })
        .collect();
    if lines.is_empty() {
        return Err("NVIDIA_GPU: nvidia-smi returned no visible GPU; install/repair the NVIDIA driver and re-plan".into());
    }
    lines.iter().map(|line| parse_line(line)).collect()
}
pub fn parse(output: &str) -> Result<Gpu, String> {
    let gpus = parse_all(output)?;
    if gpus.len() != 1 {
        return Err("NVIDIA_GPU: expected exactly one visible GPU; set CUDA_VISIBLE_DEVICES to pin one GPU, select CPU explicitly, or use a single-GPU host".into());
    }
    Ok(gpus.into_iter().next().unwrap())
}
/// Multi-GPU default: the passing GPU with the highest compute capability (lowest index on ties).
/// A card that fails the driver/capability gates never wins; if none passes, the first gate error is reported.
pub fn pick(gpus: &[Gpu]) -> Result<Gpu, String> {
    let mut best: Option<(f32, &Gpu)> = None;
    let mut first_error: Option<String> = None;
    for gpu in gpus {
        match select(&gpu.hardware()) {
            Ok(_) => match gpu.compute_capability.parse::<f32>() {
                Ok(cc) if best.is_none_or(|(current, _)| cc > current) => {
                    best = Some((cc, gpu));
                }
                _ => {
                    first_error.get_or_insert_with(|| {
                        "NVIDIA_GPU: invalid compute capability; update nvidia-smi and re-plan"
                            .into()
                    });
                }
            },
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    best.map(|(_, gpu)| gpu.clone())
        .ok_or_else(|| first_error.unwrap_or_else(|| "NVIDIA_GPU: no visible GPU".into()))
}
pub fn probe() -> Result<Gpu, String> {
    let bytes = run_probe("nvidia-smi", Duration::from_secs(5))?;
    parse(std::str::from_utf8(&bytes).map_err(|_| "NVIDIA_GPU: invalid UTF-8")?)
}
pub fn probe_all() -> Result<Vec<Gpu>, String> {
    let bytes = run_probe("nvidia-smi", Duration::from_secs(5))?;
    parse_all(std::str::from_utf8(&bytes).map_err(|_| "NVIDIA_GPU: invalid UTF-8")?)
}
fn probe_command(program: &str) -> Command {
    let mut command = Command::new(program);
    let mut args: Vec<String> = vec![
        // `memory.total` is the exact nvidia-smi CSV field (dot notation); an underscore variant makes the query fail with exit code 2.
        "--query-gpu=uuid,name,driver_version,compute_cap,memory.total".to_owned(),
        "--format=csv,noheader,nounits".to_owned(),
    ];
    // nvidia-smi enumerates every GPU regardless of CUDA_VISIBLE_DEVICES; pass the variable through as -i so a multi-GPU host can pin one visible device. Unset keeps the full enumeration.
    if let Ok(visible) = std::env::var("CUDA_VISIBLE_DEVICES") {
        let visible = visible.trim().to_owned();
        if !visible.is_empty() {
            args.push("-i".to_owned());
            args.push(visible);
        }
    }
    command
        .args(args)
        // NVML uses the host driver environment; this query performs no installation.
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::win::CREATE_NO_WINDOW);
    }
    command
}
/// Runs the read-only probe and returns its bounded stdout; parsing stays in `parse_all`.
fn run_probe(program: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let mut child = probe_command(program).spawn().map_err(|e| format!("NVIDIA_DRIVER: cannot run nvidia-smi ({e}); install/repair the NVIDIA driver and re-plan"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or("NVIDIA_GPU: missing probe output")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(16385).read_to_end(&mut bytes).map(|_| bytes)
    });
    let stderr = child
        .stderr
        .take()
        .ok_or("NVIDIA_GPU: missing probe stderr")?;
    let error_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.take(16385).read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                break Err(
                    "NVIDIA_DRIVER: nvidia-smi timed out; repair driver and re-plan".to_owned(),
                );
            }
            Err(e) => break Err(format!("NVIDIA_DRIVER: probe wait failed: {e}")),
        }
    };
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    let bytes = reader
        .join()
        .map_err(|_| "NVIDIA_GPU: probe reader failed")?
        .map_err(|e| e.to_string())?;
    let errors = error_reader
        .join()
        .map_err(|_| "NVIDIA_GPU: probe stderr reader failed")?
        .map_err(|e| e.to_string())?;
    let status = status?;
    if bytes.len() > 16384 || errors.len() > 16384 {
        return Err("NVIDIA_GPU: probe output exceeds limit".into());
    }
    if !status.success() {
        return Err(format!(
            "NVIDIA_DRIVER: nvidia-smi failed ({status}, raw code {}); stdout: {}; stderr: {}",
            status
                .code()
                .map(|code| format!("{:#010x}", code as u32))
                .unwrap_or_else(|| "none".into()),
            String::from_utf8_lossy(&bytes).trim(),
            String::from_utf8_lossy(&errors).trim(),
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(name: &str, driver: &str, cc: &str) -> Gpu {
        parse(&format!("GPU-test, {name}, {driver}, {cc}, 8192")).unwrap()
    }
    #[test]
    fn newer_profile_only_upgrades_within_the_device_class() {
        let gpu = fixture("NVIDIA GeForce 32 GB test GPU", "615.71.09", "12.0");
        let old = profile(["2.9.0", "0.24.0", "2.9.0"], "cu128", Some("12.8"));
        let expected = if cfg!(all(windows, target_arch = "aarch64")) {
            "torch==2.15.0+cu135"
        } else {
            "torch==2.15.0"
        };
        assert_eq!(
            newer(&old, Some(&gpu)).unwrap().unwrap().packages[0],
            expected
        );
        assert!(newer(&select(&gpu.hardware()).unwrap(), Some(&gpu))
            .unwrap()
            .is_none());
        // Never a downgrade: a legacy GPU profile is older than an existing newer pin
        // (and refused on Windows ARM64, which has no Pascal CUDA wheels).
        let pascal = fixture("GTX 1080", "580.1.0", "6.1");
        if cfg!(all(windows, target_arch = "aarch64")) {
            assert!(newer(&old, Some(&pascal)).is_err());
        } else {
            assert!(newer(&old, Some(&pascal)).unwrap().is_none());
        }
        assert!(newer(&old, Some(&fixture("GPU", "570.1.0", "12.0"))).is_err());
        assert!(newer(&old, None).is_err());
        let old_cpu = profile(["2.7.0", "0.22.0", "2.7.0"], "cpu", None);
        assert_eq!(
            newer(&old_cpu, None).unwrap().unwrap().packages,
            cpu().packages
        );
        assert!(newer(&cpu(), Some(&gpu)).unwrap().is_none());
    }
    #[test]
    fn exact_go_profiles_and_failure_gates() {
        for name in [
            "NVIDIA GeForce 32 GB test GPU",
            "Blackwell",
            "RTX 4090",
            "RTX 2080",
        ] {
            let p = select_for(&fixture(name, "615.71.09", "12.0").hardware(), false).unwrap();
            assert_eq!(
                p.packages,
                ["torch==2.15.0", "torchvision==0.29.2", "torchaudio==2.11.1"]
            );
            assert!(p.index_url.ends_with("cu134"));
        }
        for name in ["GTX 1080", "Pascal", "Tesla P100"] {
            assert_eq!(
                select_for(&fixture(name, "580.1.0", "6.1").hardware(), false)
                    .unwrap()
                    .packages[0],
                "torch==2.4.1"
            );
        }
        for (driver, cc) in [
            ("570.1.0", "12.0"),
            ("615.1", "7.0"),
            ("615.1", "5.2"),
            ("bad", "12.0"),
        ] {
            assert!(select_for(&fixture("GPU", driver, cc).hardware(), false).is_err());
        }
        assert!(select_for(&fixture("GTX 1080", "520.1.0", "6.1").hardware(), false).is_err());
        assert!(parse("").is_err());
        assert!(parse("GPU-a, A, 615.1, 12.0, 8192\nGPU-b, B, 615.1, 12.0, 8192").is_err());
        assert!(parse("GPU-a, A, 615.1, 12.0, not-a-number").is_err());
    }
    /// Windows ARM64 has no PyTorch CPU or Pascal wheels: only the NVIDIA out-of-tree
    /// `+cu135` trio, gated on compute capability 7.5–12.x and the CUDA 13.5 driver floor.
    #[test]
    fn win_arm64_selects_the_nvidia_out_of_tree_cu135_profile() {
        let gpu = fixture("NVIDIA ARM64 test GPU", "621.40", "12.1");
        let torch = select_for(&gpu.hardware(), true).unwrap();
        assert_eq!(torch.index_url, NVIDIA_WIN_ARM64_INDEX_URL);
        assert_eq!(torch.cuda.as_deref(), Some("13.5"));
        assert_eq!(
            torch.packages,
            [
                "torch==2.15.0+cu135",
                "torchvision==0.29.2+cu135",
                "torchaudio==2.11.1+cu135"
            ]
        );
        // Legacy Pascal: no win_arm64 CUDA 12.1 wheels exist, so the name/capability is refused.
        let pascal = fixture("ARM64 legacy test GPU", "621.40", "6.1");
        let error = select_for(&pascal.hardware(), true).unwrap_err();
        assert!(error.contains("NVIDIA_GPU"), "{error}");
        // A driver below the CUDA 13.5 floor is refused.
        let old = fixture("NVIDIA ARM64 test GPU", "575.0", "12.1");
        let error = select_for(&old.hardware(), true).unwrap_err();
        assert!(error.contains("NVIDIA_DRIVER"), "{error}");
        assert_eq!(driver_floor(Some("13.5")), Some(&[580][..]));
    }
    /// The planning gate and the start gate must agree about which driver can run which CUDA.
    #[test]
    fn driver_floors_match_the_profile_gates() {
        assert_eq!(driver_floor(Some("13.0")), Some(&[580][..]));
        assert_eq!(driver_floor(Some("13.2")), Some(&[580][..]));
        assert_eq!(driver_floor(Some("13.4")), Some(&[580][..]));
        assert_eq!(driver_floor(Some("12.8")), Some(&[525][..]));
        assert_eq!(driver_floor(Some("12.1")), Some(&[525, 60, 13][..]));
        assert_eq!(driver_floor(Some("11.8")), Some(&[450][..]));
        assert_eq!(driver_floor(None), None);
        assert_eq!(driver_floor(Some("10.0")), None);
        for (driver, passes) in [
            ("580", true),
            ("579.99", false),
            ("620.85.02", true),
            ("570.172.08", false),
            ("unparsable", false),
        ] {
            assert_eq!(
                select_for(
                    &fixture("NVIDIA GeForce RTX 4070", driver, "8.9").hardware(),
                    false
                )
                .is_ok(),
                passes,
                "{driver}"
            );
            assert_eq!(
                select_for(
                    &fixture("NVIDIA GeForce RTX 4070", driver, "8.9").hardware(),
                    true
                )
                .is_ok(),
                passes,
                "{driver}"
            );
            assert_eq!(
                check_driver_floor(Some("13.0"), driver).is_ok(),
                passes,
                "{driver}"
            );
            assert_eq!(
                check_driver_floor(Some("13.5"), driver).is_ok(),
                passes,
                "{driver}"
            );
        }
        for (driver, passes) in [("525.60.13", true), ("525.60.12", false)] {
            assert_eq!(
                select_for(&fixture("GTX 1080", driver, "6.1").hardware(), false).is_ok(),
                passes,
                "{driver}"
            );
            assert_eq!(
                check_driver_floor(Some("12.1"), driver).is_ok(),
                passes,
                "{driver}"
            );
        }
        // A CPU profile has no NVIDIA floor; a broken driver string never passes.
        assert!(check_driver_floor(None, "470.0").is_ok());
        assert!(driver_parts("").is_err());
    }
    #[test]
    fn start_gate_accepts_a_driver_change_on_the_same_card() {
        let recorded = fixture("NVIDIA GeForce RTX 5090", "620.85.02", "12.0").hardware();
        let notice = start_hardware_gate(
            &recorded,
            Some("13.0"),
            &fixture("NVIDIA GeForce RTX 5090", "625.10.01", "12.0"),
        )
        .unwrap()
        .unwrap();
        assert!(notice.contains("620.85.02 -> 625.10.01"), "{notice}");
        assert!(notice.contains("CUDA 13.0"), "{notice}");
        // Unchanged identity: no notice, no log line.
        assert_eq!(
            start_hardware_gate(
                &recorded,
                Some("13.0"),
                &fixture("NVIDIA GeForce RTX 5090", "620.85.02", "12.0"),
            )
            .unwrap(),
            None
        );
        // A rollback that still meets the installed profile's floor starts as well.
        assert!(start_hardware_gate(
            &recorded,
            Some("13.0"),
            &fixture("NVIDIA GeForce RTX 5090", "580.65", "12.0"),
        )
        .unwrap()
        .is_some());
    }
    #[test]
    fn start_gate_refuses_another_capability_or_a_driver_below_the_floor() {
        let recorded = fixture("NVIDIA GeForce RTX 4070", "620.85.02", "8.9").hardware();
        let capability = start_hardware_gate(
            &recorded,
            Some("13.0"),
            &fixture("NVIDIA GeForce RTX 4070", "620.85.02", "12.0"),
        )
        .unwrap_err();
        assert!(
            capability.contains("compute capability changed (8.9 -> 12.0)"),
            "{capability}"
        );
        // The refusal must not push the user into the destructive reinstall any more.
        assert!(!capability.contains("Re-run installation"), "{capability}");
        let old_driver = start_hardware_gate(
            &recorded,
            Some("13.0"),
            &fixture("NVIDIA GeForce RTX 4070", "570.172.08", "8.9"),
        )
        .unwrap_err();
        assert!(old_driver.contains("below the minimum 580"), "{old_driver}");
        assert!(
            old_driver.contains("driver 620.85.02 recorded at install"),
            "{old_driver}"
        );
        // An unparsable live driver is a refusal, never a silent pass.
        assert!(start_hardware_gate(
            &recorded,
            Some("13.0"),
            &fixture("NVIDIA GeForce RTX 4070", "n/a", "8.9"),
        )
        .is_err());
    }
    #[test]
    #[ignore = "Read-only live NVIDIA gate against the host driver; no installation"]
    fn live_host_driver_passes_the_gate_with_a_stale_record() {
        let live = probe().unwrap();
        let stale = Hardware {
            driver_version: "580.65".into(),
            ..live.clone().hardware()
        };
        let cuda = select(&live.hardware()).unwrap().cuda.unwrap_or_default();
        let notice = start_hardware_gate(&stale, Some(&cuda), &live)
            .unwrap()
            .unwrap();
        println!("live {cuda} gate: {notice}");
        // Synthetic floor check with the live card's capability.
        let below = Gpu {
            driver_version: "470.0".into(),
            ..live.clone()
        };
        assert!(start_hardware_gate(&stale, Some(&cuda), &below).is_err());
    }
    fn gpu(uuid: &str, name: &str, driver: &str, cc: &str) -> Gpu {
        Gpu {
            vendor: "NVIDIA".into(),
            uuid: uuid.into(),
            name: name.into(),
            driver_version: driver.into(),
            compute_capability: cc.into(),
            memory_total_mib: 8192,
        }
    }
    #[test]
    fn parse_all_keeps_index_order_and_rejects_invalid_rows() {
        let gpus = parse_all(
            "GPU-a, Card A, 615.71.09, 8.9, 8192\nGPU-b, Card B, 615.71.09, 12.0, 16384\r\n",
        )
        .unwrap();
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].uuid, "GPU-a");
        assert_eq!(gpus[1].compute_capability, "12.0");
        assert_eq!(gpus[1].memory_total_mib, 16384);
        assert!(parse_all("").is_err());
        assert!(parse_all("   \n").is_err());
        assert!(parse_all("GPU-a, Card A, N/A, 8.9, 8192").is_err());
    }
    #[test]
    fn pick_prefers_higher_compute_capability_then_lower_index() {
        let older = gpu("GPU-a", "NVIDIA GeForce RTX 2080 SUPER", "615.71.09", "7.5");
        let newer = gpu("GPU-b", "NVIDIA GeForce RTX 5060 Ti", "615.71.09", "12.0");
        // List order never matters: the highest passing capability wins.
        assert_eq!(pick(&[older.clone(), newer.clone()]).unwrap().uuid, "GPU-b");
        assert_eq!(pick(&[newer.clone(), older.clone()]).unwrap().uuid, "GPU-b");
        // Equal capability: the lowest nvidia-smi index wins.
        let twin_a = gpu("GPU-a", "NVIDIA GeForce RTX 4090", "615.71.09", "8.9");
        let twin_b = gpu("GPU-b", "NVIDIA GeForce RTX 4090", "615.71.09", "8.9");
        assert_eq!(
            pick(&[twin_a.clone(), twin_b.clone()]).unwrap().uuid,
            "GPU-a"
        );
    }
    #[test]
    fn pick_never_returns_a_gpu_that_fails_the_gates() {
        let old_driver = gpu("GPU-a", "NVIDIA GeForce RTX 4090", "570.1.0", "8.9");
        let passing = gpu("GPU-b", "NVIDIA GeForce RTX 2080 SUPER", "615.71.09", "7.5");
        assert_eq!(pick(&[old_driver.clone(), passing]).unwrap().uuid, "GPU-b");
        // No passing GPU: report the first gate error, never a fallback card.
        let legacy = gpu("GPU-c", "NVIDIA GeForce GTX 980", "615.71.09", "5.2");
        assert!(pick(&[old_driver.clone(), legacy.clone()])
            .unwrap_err()
            .contains("NVIDIA_DRIVER"));
        assert!(!pick(&[legacy, old_driver])
            .unwrap_err()
            .contains("NVIDIA_DRIVER"));
    }
    #[cfg(unix)]
    #[test]
    fn probe_inherits_host_driver_environment() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("nvidia-smi");
        std::fs::write(
            &program,
            "#!/bin/sh\nprintf 'GPU-env, %s, 617.42, 8.9, 8192\\n' \"$HOME\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let expected = std::env::var("HOME").unwrap();
        assert!(!expected.is_empty());
        let bytes = run_probe(program.to_str().unwrap(), Duration::from_secs(1)).unwrap();
        let gpus = parse_all(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].name, expected);
    }
    #[test]
    #[ignore = "Read-only live NVIDIA preflight; no installation"]
    fn live_nvidia_preflight() {
        let hardware = probe().unwrap();
        let torch = select(&hardware.hardware()).unwrap();
        println!("{}", serde_json::to_string(&hardware).unwrap());
        println!("{}", serde_json::to_string(&torch).unwrap());
    }
    #[test]
    fn parse_all_skips_integrated_dla_npu_rows() {
        let output = concat!(
            "GPU-00000000-0000-0000-0000-000000000001, NVIDIA ARM64 test GPU, 621.40, 12.1, 98304\r\n",
            "DLA-00000000-0000-0000-0000-000000000002, NVIDIA NPU, 621.40, [N/A], [N/A]\r\n"
        );
        let gpu = parse(output).unwrap();
        assert_eq!(gpu.uuid, "GPU-00000000-0000-0000-0000-000000000001");
        assert_eq!(gpu.compute_capability, "12.1");
        assert_eq!(gpu.memory_total_mib, 98304);
        // Only a DLA row with no real GPU still fails cleanly as no visible GPU.
        assert!(parse_all(
            "DLA-00000000-0000-0000-0000-000000000002, NVIDIA NPU, 621.40, [N/A], [N/A]\n"
        )
        .unwrap_err()
        .contains("no visible GPU"));
    }
    #[test]
    fn reported_windows_4080_query_passes_unchanged() {
        let hardware = parse(
            "GPU-3a261b54-349e-40a0-c826-4f5cdd2cbdec, NVIDIA GeForce RTX 4080, 617.42, 8.9, 16384\r\n",
        )
        .unwrap();
        assert_eq!(hardware.name, "NVIDIA GeForce RTX 4080");
        assert_eq!(
            select_for(&hardware.hardware(), false)
                .unwrap()
                .cuda
                .as_deref(),
            Some("13.4")
        );
        assert_eq!(
            select_for(&hardware.hardware(), true)
                .unwrap()
                .cuda
                .as_deref(),
            Some("13.5")
        );
    }
    #[cfg(unix)]
    #[test]
    fn probe_returns_real_process_diagnostics() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("nvidia-smi");
        std::fs::write(&program, "#!/bin/sh\nprintf 'driver diagnostic on stdout'\nprintf 'driver diagnostic on stderr' >&2\nexit 9\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        let error = run_probe(program.to_str().unwrap(), Duration::from_secs(1)).unwrap_err();
        assert!(error.contains("0x00000009"), "{error}");
        assert!(
            error.contains("stdout: driver diagnostic on stdout"),
            "{error}"
        );
        assert!(
            error.contains("stderr: driver diagnostic on stderr"),
            "{error}"
        );
        std::fs::write(&program, "#!/bin/sh\nexec /usr/bin/yes diagnostic >&2\n").unwrap();
        let start = Instant::now();
        let error = run_probe(program.to_str().unwrap(), Duration::from_millis(100)).unwrap_err();
        assert!(error.contains("exceeds limit") || error.contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }
    #[cfg(unix)]
    #[test]
    fn timeout_is_bounded() {
        let start = Instant::now();
        assert!(run_probe("/usr/bin/yes", Duration::from_millis(100)).is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(run_probe("/nonexistent/nvidia-smi", Duration::from_millis(100)).is_err());
    }
}
