//! AMD ROCm provisioning baseline, ported from the DaSiWa ComfyUI installer
//! (internal/native/torch/amd.go, amd_runtime.go). The gfx target map and its
//! failure semantics are copied deliberately: unknown families must never
//! silently receive RDNA3 kernels.
use crate::install::torch_profile::Gpu;

const AMD_ALLOWED_TARGETS: [&str; 7] = [
    "gfx1030", "gfx1100", "gfx1101", "gfx1102", "gfx1151", "gfx1200", "gfx1201",
];
pub const AMD_INDEX_URL: &str = "https://stable.repo.amd.com/rocm/whl-next/";

// Explicit desktop/APU mappings; keep in sync with the installer's amdModelTargets.
const AMD_MODEL_TARGETS: [(&str, &str); 18] = [
    ("RX6800", "gfx1030"),
    ("RX6800XT", "gfx1030"),
    ("RX6900XT", "gfx1030"),
    ("RX6950XT", "gfx1030"),
    ("W6800", "gfx1030"),
    ("RX7600", "gfx1102"),
    ("RX7600XT", "gfx1102"),
    ("RX7700XT", "gfx1101"),
    ("RX7800XT", "gfx1101"),
    ("RX7900XT", "gfx1100"),
    ("RX7900XTX", "gfx1100"),
    ("W7800", "gfx1100"),
    ("W7900", "gfx1100"),
    ("RX9060", "gfx1200"),
    ("RX9060XT", "gfx1200"),
    ("RX9070", "gfx1201"),
    ("RX9070XT", "gfx1201"),
    ("R9700", "gfx1201"),
];
// APU model tokens (8040S/8050S/8060S) match as exact tokens, gfx1151.
const AMD_APU_TARGETS: [(&str, &str); 3] = [
    ("8040S", "gfx1151"),
    ("8050S", "gfx1151"),
    ("8060S", "gfx1151"),
];

fn scan_tokens(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_uppercase());
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// (digits, trailing letters) for a token starting with ASCII digits.
fn split_digits(token: &str) -> Option<(&str, &str)> {
    let index = token
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(token.len());
    (index > 0).then(|| (&token[..index], &token[index..]))
}

/// Port of the installer's AMDTarget: model map plus optional explicit gfx
/// tokens; conflicting models or name/target mismatches fail closed.
pub fn amd_target(name: &str) -> Result<String, String> {
    let tokens = scan_tokens(name);
    let mut target = String::new();
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i].as_str();
        if token == "MOBILE" || token == "LAPTOP" {
            return Err(format!(
                "AMD mobile GPU {name:?} is not in the DEAS support list"
            ));
        }
        if let Some(rest) = token.strip_prefix("GFX") {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_hexdigit()) {
                let gfx = token.to_ascii_lowercase();
                if !AMD_ALLOWED_TARGETS.contains(&gfx.as_str()) {
                    return Err(format!(
                        "AMD GPU target {gfx} is not in the DEAS support list"
                    ));
                }
                if !target.is_empty() && target != gfx {
                    return Err(format!(
                        "AMD GPU name/target mismatch in {name:?}: {target} versus {gfx}"
                    ));
                }
                target = gfx;
                i += 1;
                continue;
            }
        }
        let mut model: Option<(String, usize)> = None;
        if token == "RX" {
            if let Some(next) = tokens.get(i + 1).map(String::as_str) {
                if let Some((digits, suffix)) = split_digits(next) {
                    match suffix {
                        "M" | "S" => {
                            return Err(format!(
                                "AMD mobile GPU {name:?} is not in the DEAS support list"
                            ))
                        }
                        "XT" | "XTX" | "" => {
                            let mut key = format!("RX{digits}{suffix}");
                            let mut consumed = 2;
                            if suffix.is_empty()
                                && tokens
                                    .get(i + 2)
                                    .is_some_and(|t2| t2 == "XT" || t2 == "XTX")
                            {
                                key.push_str(&tokens[i + 2]);
                                consumed = 3;
                            }
                            model = Some((key, consumed));
                        }
                        _ => {}
                    }
                }
            }
        } else if let Some(rest) = token.strip_prefix("RX") {
            if let Some((digits, suffix)) = split_digits(rest) {
                match suffix {
                    "M" | "S" => {
                        return Err(format!(
                            "AMD mobile GPU {name:?} is not in the DEAS support list"
                        ))
                    }
                    "XT" | "XTX" | "" => model = Some((format!("RX{digits}{suffix}"), 1)),
                    _ => {}
                }
            }
        }
        let model = model.or_else(|| {
            let mapped = |key: &str| Some((key.to_owned(), 1));
            if let Some(rest) = token.strip_prefix('W') {
                if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                    return mapped(token);
                }
            }
            if let Some(rest) = token.strip_prefix('R') {
                if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                    return mapped(token);
                }
            }
            if AMD_APU_TARGETS.iter().any(|(model, _)| *model == token) {
                return mapped(token);
            }
            None
        });
        if let Some((key, consumed)) = model {
            let mapped = AMD_MODEL_TARGETS
                .iter()
                .chain(AMD_APU_TARGETS.iter())
                .find(|(model, _)| *model == key.as_str())
                .map(|(_, target)| (*target).to_owned())
                .ok_or_else(|| format!("AMD GPU model {key} is not in the DEAS support list"))?;
            if !target.is_empty() && target != mapped {
                return Err(format!("conflicting AMD GPU models in {name:?}"));
            }
            target = mapped;
            i += consumed;
            continue;
        }
        i += 1;
    }
    if target.is_empty() {
        return Err(format!(
            "AMD GPU {name:?} is not recognized; select a supported exact model or gfx target ({})",
            AMD_ALLOWED_TARGETS.join(", ")
        ));
    }
    Ok(target)
}

/// Pure parser for `lspci -nn` output; `driver_version` is injected so tests
/// need no kernel state. shortcut: assumes one display device; multi-GPU
/// selection is an open PLAN.md item (NVIDIA has it since 0.3.21).
#[cfg(any(target_os = "linux", test))]
pub fn parse_amd_lspci(output: &str, driver_version: &str) -> Result<Gpu, String> {
    let mut found: Option<(String, String)> = None;
    for line in output.lines() {
        let is_display = ["VGA compatible", "Display controller", "3D controller"]
            .iter()
            .any(|class| line.contains(class));
        if !is_display {
            continue;
        }
        if !["Advanced Micro Devices", "ATI Technologies", "[AMD/ATI]"]
            .iter()
            .any(|vendor| line.contains(vendor))
        {
            return Err("AMD_GPU: a non-AMD display device is visible; DEAS supports single-vendor GPU hosts — choose CPU or the other vendor's backend".into());
        }
        if found.is_some() {
            return Err("AMD_GPU: expected exactly one AMD display device; multi-GPU selection is not ported. Select CPU explicitly or use a single-GPU host".into());
        }
        let (_, after) = line
            .split_once("]: ")
            .ok_or("AMD_GPU: unparseable lspci line; repair pciutils and re-plan")?;
        let devid = bracket_pci_id(after).ok_or(
            "AMD_GPU: lspci line carries no [vendor:device] id; repair pciutils and re-plan",
        )?;
        let description = after
            .rsplit_once(" [")
            .map_or_else(|| after.trim(), |(description, _)| description.trim())
            .to_owned();
        found = Some((description, format!("AMD-{devid}")));
    }
    let (description, uuid) = found
        .ok_or("AMD_GPU: no AMD display device found by lspci; select CPU or another backend")?;
    let compute_capability = amd_target(&description)?;
    Ok(Gpu {
        vendor: "AMD".into(),
        uuid,
        name: description,
        driver_version: driver_version.into(),
        compute_capability,
        // lspci discovery does not report frame-buffer size; the GPU selector is NVIDIA-only.
        memory_total_mib: 0,
    })
}

/// Last `[hhhh:hhhh]` bracket in an lspci description tail.
#[cfg(any(target_os = "linux", test))]
fn bracket_pci_id(tail: &str) -> Option<&str> {
    let (_, rest) = tail.rsplit_once("[")?;
    let id = rest.split_once(']')?.0;
    let (vendor, device) = id.split_once(':')?;
    let hex4 = |part: &str| part.len() == 4 && part.bytes().all(|b| b.is_ascii_hexdigit());
    (hex4(vendor) && hex4(device)).then_some(id)
}

#[cfg(target_os = "linux")]
pub fn amdgpu_driver_version() -> Result<String, String> {
    amdgpu_driver_version_in(std::path::Path::new("/sys/module/amdgpu"))
}

/// AMD's DKMS driver publishes `version`; the in-tree amdgpu that distributions
/// such as Arch ship has none. A loaded module without it reports a fixed
/// `in-kernel` rather than the kernel release, because backend start compares
/// this string with the plan and a kernel update must not force a reinstall.
#[cfg(any(target_os = "linux", test))]
fn amdgpu_driver_version_in(module: &std::path::Path) -> Result<String, String> {
    match std::fs::read_to_string(module.join("version")) {
        Ok(version) => Ok(version.trim().to_owned()),
        Err(_) if module.is_dir() => Ok(AMDGPU_IN_KERNEL.into()),
        Err(_) => Err("AMD_DRIVER: the amdgpu kernel module is not loaded; install the ROCm driver and re-plan".into()),
    }
}

#[cfg(any(target_os = "linux", test))]
const AMDGPU_IN_KERNEL: &str = "in-kernel";

#[cfg(target_os = "linux")]
pub fn probe_amd() -> Result<Gpu, String> {
    let driver_version = amdgpu_driver_version()?;
    let output = std::process::Command::new("lspci")
        .arg("-nn")
        .output()
        .map_err(|_| "AMD_GPU: lspci is unavailable; install pciutils and re-plan".to_string())?;
    if !output.status.success() {
        return Err(format!(
            "AMD_GPU: lspci failed ({})",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    parse_amd_lspci(&String::from_utf8_lossy(&output.stdout), &driver_version)
}

/// One display adapter as Windows reports it through DXGI. Plain data, so the
/// selection rules below are testable on every OS.
#[cfg(any(windows, test))]
#[derive(Debug, Clone)]
pub struct WindowsAdapter {
    pub vendor_id: u32,
    pub device_id: u32,
    pub description: String,
    pub subsys_id: u32,
    pub revision: u32,
    /// DXGI_ADAPTER_FLAG_SOFTWARE (WARP / Basic Render Driver).
    pub software: bool,
    /// User-mode driver version `a.b.c.d`; empty when DXGI does not report one.
    pub driver_version: String,
}

#[cfg(any(windows, test))]
const PCI_VENDOR_AMD: u32 = 0x1002;
#[cfg(any(windows, test))]
const PCI_VENDOR_NVIDIA: u32 = 0x10de;
/// Microsoft's software adapters (Basic Render Driver, WARP) are not GPUs.
#[cfg(any(windows, test))]
const PCI_VENDOR_MICROSOFT: u32 = 0x1414;

/// Windows counterpart of `parse_amd_lspci`: same gfx-map rules, with two
/// deliberate differences. AMD adapters outside the support list (typically the
/// CPU's integrated Radeon) are skipped when exactly one supported Radeon
/// remains, and non-NVIDIA display adapters (Intel integrated graphics,
/// DisplayLink) are ignored because HIP never enumerates them; an NVIDIA GPU
/// still blocks. Verify still fails closed if HIP device 0 is not the planned
/// gfx target, so a skipped adapter can never run the workload.
#[cfg(any(windows, test))]
pub fn select_amd_windows(adapters: &[WindowsAdapter]) -> Result<Gpu, String> {
    // DXGI can list one physical card twice under different LUIDs (seen with a
    // virtual-display driver installed). Identical hardware identity counts once:
    // even two truly identical cards resolve to the same gfx target on HIP device 0.
    // Of the copies, keep the one that reports a driver version.
    let mut unique: Vec<&WindowsAdapter> = Vec::new();
    for adapter in adapters {
        if adapter.software || adapter.vendor_id == PCI_VENDOR_MICROSOFT {
            continue;
        }
        let id = |a: &WindowsAdapter| (a.vendor_id, a.device_id, a.subsys_id, a.revision);
        match unique.iter_mut().find(|kept| id(kept) == id(adapter)) {
            Some(kept) if kept.driver_version.is_empty() => *kept = adapter,
            Some(_) => {}
            None => unique.push(adapter),
        }
    }
    let mut supported: Vec<(&WindowsAdapter, String)> = Vec::new();
    let mut first_unsupported: Option<String> = None;
    for adapter in unique {
        match adapter.vendor_id {
            PCI_VENDOR_AMD => {}
            // A second GPU vendor's CUDA stack next to ROCm is the single-vendor rule.
            PCI_VENDOR_NVIDIA => {
                return Err(format!(
                    "AMD_GPU: an NVIDIA GPU is visible ({}); DEAS supports single-vendor GPU hosts — choose CPU or the NVIDIA backend",
                    adapter.description
                ))
            }
            // Intel integrated graphics, DisplayLink and other display-only adapters:
            // HIP never enumerates them, so they cannot shift the Radeon's device index.
            _ => continue,
        }
        match amd_target(&adapter.description) {
            Ok(target) => supported.push((adapter, target)),
            Err(error) => {
                first_unsupported.get_or_insert(error);
            }
        }
    }
    let (adapter, target) = match supported.len() {
        1 => supported.remove(0),
        0 => {
            return Err(first_unsupported.unwrap_or_else(|| {
                "AMD_GPU: no AMD display adapter found; select CPU or another backend".into()
            }))
        }
        _ => return Err("AMD_GPU: expected exactly one supported AMD GPU; multi-GPU selection is not ported. Select CPU explicitly or use a single-GPU host".into()),
    };
    if adapter.driver_version.is_empty() {
        return Err("AMD_DRIVER: Windows reports no AMD driver version; install the current AMD Adrenalin driver and re-plan".into());
    }
    Ok(Gpu {
        vendor: "AMD".into(),
        uuid: format!("AMD-{:04x}:{:04x}", adapter.vendor_id, adapter.device_id),
        name: adapter.description.clone(),
        driver_version: adapter.driver_version.clone(),
        compute_capability: target,
        // Parity with Linux discovery; the GPU selector is NVIDIA-only.
        memory_total_mib: 0,
    })
}

/// Extra ComfyUI launch environment for Windows ROCm, taken from the owner's
/// working `comfyui-rocm.bat` (B-10). Deliberately left out: `HIP_PATH`/`ROCM_PATH`
/// and `MIOPEN_SYSTEM_DB_PATH` (they point into `rocm-sdk-devel`, which DEAS does
/// not install), every `TRITON_*`/`FLASH_ATTENTION_TRITON_AMD_ENABLE` switch (no
/// Triton on Windows AMD) and the attention launch flags.
pub fn windows_launch_env(
    root: &std::path::Path,
    gfx: &str,
) -> Vec<(&'static str, std::ffi::OsString)> {
    let mut env: Vec<(&'static str, std::ffi::OsString)> = Vec::new();
    let mut set = |name: &'static str, value: &str| env.push((name, value.into()));
    // RDNA1/2 get the math SDP backend only; newer cards enable Torch's built-in
    // AOTriton SDPA kernels (precompiled inside Torch, no Triton package involved).
    if gfx.starts_with("gfx101") || gfx.starts_with("gfx103") {
        set("TORCH_BACKENDS_CUDA_FLASH_SDP_ENABLED", "0");
        set("TORCH_BACKENDS_CUDA_MEM_EFF_SDP_ENABLED", "0");
        set("TORCH_BACKENDS_CUDA_MATH_SDP_ENABLED", "1");
    } else {
        set("TORCH_ROCM_AOTRITON_ENABLE_EXPERIMENTAL", "1");
    }
    for (name, value) in [
        ("COMFYUI_ENABLE_MIOPEN", "0"),
        ("MIOPEN_FIND_ENFORCE", "1"),
        ("MIOPEN_FIND_MODE", "2"),
        ("MIOPEN_DEBUG_DISABLE_FIND_DB", "0"),
        ("MIOPEN_SEARCH_CUTOFF", "1"),
        ("MIOPEN_ENABLE_LOGGING", "0"),
        ("MIOPEN_LOG_LEVEL", "0"),
        ("MIOPEN_ENABLE_LOGGING_CMD", "0"),
    ] {
        set(name, value);
    }
    env.push((
        "PYTORCH_TUNABLEOP_CACHE_DIR",
        root.join("cache").join("tunableop").into_os_string(),
    ));
    // rocBLAS Tensile files ship in rocm-sdk-libraries too; the .bat skips them on gfx1100.
    let rocblas = [
        "venv",
        "Lib",
        "site-packages",
        "_rocm_sdk_libraries",
        "bin",
        "rocblas",
    ]
    .iter()
    .fold(root.to_path_buf(), |path, part| path.join(part));
    if gfx != "gfx1100" && rocblas.join("library").is_dir() {
        env.push(("ROCBLAS_TENSILE_DB_PATH", rocblas.clone().into_os_string()));
        env.push((
            "ROCBLAS_TENSILE_LIBPATH",
            rocblas.join("library").into_os_string(),
        ));
    }
    env
}

/// Read-only DXGI enumeration (no device is created, nothing runs on the GPU).
#[cfg(windows)]
fn dxgi_adapters() -> Result<Vec<WindowsAdapter>, String> {
    use windows::core::Interface;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
        DXGI_ERROR_NOT_FOUND,
    };
    // SAFETY: plain COM factory creation; the interface is released on drop.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(|e| {
        format!(
            "AMD_GPU: DXGI is unavailable ({e}); update Windows and the AMD driver, then re-plan"
        )
    })?;
    let mut adapters = Vec::new();
    for index in 0u32.. {
        // SAFETY: index-based enumeration ends with DXGI_ERROR_NOT_FOUND.
        let adapter = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(error) => {
                return Err(format!(
                    "AMD_GPU: DXGI adapter enumeration failed ({error})"
                ))
            }
        };
        // SAFETY: GetDesc1 fills a plain struct.
        let desc = unsafe { adapter.GetDesc1() }
            .map_err(|e| format!("AMD_GPU: DXGI adapter description failed ({e})"))?;
        let len = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        // SAFETY: CheckInterfaceSupport only reads the UMD version for IDXGIDevice.
        let driver_version = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
            .map(|raw| {
                let v = raw as u64;
                format!(
                    "{}.{}.{}.{}",
                    (v >> 48) & 0xffff,
                    (v >> 32) & 0xffff,
                    (v >> 16) & 0xffff,
                    v & 0xffff
                )
            })
            .unwrap_or_default();
        adapters.push(WindowsAdapter {
            subsys_id: desc.SubSysId,
            revision: desc.Revision,
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            description: String::from_utf16_lossy(&desc.Description[..len])
                .trim()
                .to_owned(),
            software: desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0,
            driver_version,
        });
    }
    Ok(adapters)
}

/// Windows AMD discovery through DXGI vendor 0x1002 (no `lspci` on Windows).
#[cfg(windows)]
pub fn probe_amd() -> Result<Gpu, String> {
    select_amd_windows(&dxgi_adapters()?)
}

/// Cross-platform compile stub for hosts with neither discovery path.
#[cfg(not(any(target_os = "linux", windows)))]
pub fn probe_amd() -> Result<Gpu, String> {
    Err("AMD_BACKEND: AMD backends are only offered on Linux and Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amd_target_map_matches_installer() {
        for (name, want) in [
            ("Radeon RX 6800 XT", "gfx1030"),
            ("Radeon RX 6900 XT", "gfx1030"),
            ("Radeon RX 6950 XT", "gfx1030"),
            ("Radeon PRO W6800", "gfx1030"),
            ("Radeon RX 7600 XT", "gfx1102"),
            ("Radeon RX 7700 XT", "gfx1101"),
            ("Radeon RX 7800 XT", "gfx1101"),
            ("Radeon RX 7900 XT", "gfx1100"),
            ("Radeon PRO W7900", "gfx1100"),
            ("Radeon PRO W7800", "gfx1100"),
            ("Radeon RX 9060 XT", "gfx1200"),
            ("Radeon RX 9070 XT", "gfx1201"),
            ("Radeon AI PRO R9700", "gfx1201"),
            ("Radeon 8060S", "gfx1151"),
            ("Radeon 8050S", "gfx1151"),
            ("Radeon 8040S", "gfx1151"),
            ("AMD GPU gfx1100", "gfx1100"),
            ("Radeon RX 7900 XTX GFX1100", "gfx1100"),
            ("Radeon RX7900XTX", "gfx1100"),
            ("Radeon RX7800XT", "gfx1101"),
        ] {
            assert_eq!(amd_target(name).as_deref(), Ok(want), "{name}");
        }
    }

    #[test]
    fn amd_rejects_unknown_mobile_or_conflicting_targets() {
        for name in [
            "Manual: AMD",
            "Radeon RX 7000",
            "Radeon RX 9000",
            "Radeon RX 580",
            "Radeon RX 580 gfx1100",
            "Radeon RX 7900 GRE gfx1100",
            "Radeon RX 7900M",
            "Radeon RX 7600M XT",
            "Radeon RX 6800 XT gfx1100",
            "AMD gfx900",
            "AMD gfx1100 gfx1201",
            "Radeon RX 9070 Laptop GPU",
        ] {
            assert!(amd_target(name).is_err(), "{name} must fail closed");
        }
    }

    #[test]
    fn lspci_amd_line_resolves_gfx_and_pci_id() {
        let line = "01:00.0 VGA compatible controller [0300]: Advanced Micro Devices, Inc. [AMD/ATI] Navi 31 [Radeon RX 7900 XT/XTX/REX] [1002:744c] (rev c0)";
        let hardware = parse_amd_lspci(line, "6.16.13").unwrap();
        assert_eq!(hardware.vendor, "AMD");
        assert_eq!(hardware.uuid, "AMD-1002:744c");
        assert_eq!(hardware.compute_capability, "gfx1100");
        assert_eq!(hardware.driver_version, "6.16.13");
    }

    #[test]
    fn lspci_rejects_mixed_vendors_multi_amd_and_absent_amd() {
        let intel = "00:02.0 VGA compatible controller [0300]: Intel Corporation Arrow [8086:a780]";
        let amd = "01:00.0 VGA compatible controller [0300]: Advanced Micro Devices, Inc. [AMD/ATI] Navi 31 [Radeon RX 7900 XT/XTX/REX] [1002:744c] (rev c0)";
        assert!(parse_amd_lspci(&format!("{intel}\n{amd}"), "6.16.13").is_err());
        assert!(parse_amd_lspci(&format!("{amd}\n{amd}"), "6.16.13").is_err());
        assert!(parse_amd_lspci(intel, "6.16.13").is_err());
        assert!(parse_amd_lspci("", "6.16.13").is_err());
    }

    #[test]
    fn in_tree_amdgpu_without_version_file_is_in_kernel() {
        let sys = tempfile::tempdir().unwrap();
        let module = sys.path().join("amdgpu");
        assert!(amdgpu_driver_version_in(&module).is_err());
        std::fs::create_dir(&module).unwrap();
        assert_eq!(amdgpu_driver_version_in(&module).unwrap(), "in-kernel");
        std::fs::write(module.join("version"), "6.16.13\n").unwrap();
        assert_eq!(amdgpu_driver_version_in(&module).unwrap(), "6.16.13");
    }

    #[test]
    fn lspci_r9700_line_resolves_gfx1201() {
        let line = "0a:00.0 VGA compatible controller [0300]: Advanced Micro Devices, Inc. [AMD/ATI] Navi 48 [Radeon AI PRO R9700] [1002:7551] (rev c0)";
        let hardware = parse_amd_lspci(line, "in-kernel").unwrap();
        assert_eq!(hardware.uuid, "AMD-1002:7551");
        assert_eq!(hardware.compute_capability, "gfx1201");
    }

    fn adapter(vendor_id: u32, device_id: u32, description: &str) -> WindowsAdapter {
        WindowsAdapter {
            subsys_id: 0x1234_5678,
            revision: 0xc0,
            vendor_id,
            device_id,
            description: description.into(),
            software: false,
            driver_version: "32.0.21000.1000".into(),
        }
    }

    #[test]
    fn windows_amd_resolves_gfx_and_pci_id() {
        let gpu = select_amd_windows(&[adapter(0x1002, 0x744c, "AMD Radeon RX 7900 XTX")]).unwrap();
        assert_eq!(gpu.vendor, "AMD");
        assert_eq!(gpu.uuid, "AMD-1002:744c");
        assert_eq!(gpu.compute_capability, "gfx1100");
        assert_eq!(gpu.driver_version, "32.0.21000.1000");
    }

    #[test]
    fn windows_amd_skips_software_adapters_and_unsupported_integrated_radeon() {
        let mut warp = adapter(0x1414, 0x008c, "Microsoft Basic Render Driver");
        warp.software = true;
        let gpu = select_amd_windows(&[
            adapter(0x1002, 0x164e, "AMD Radeon(TM) Graphics"),
            warp,
            adapter(0x1002, 0x744c, "AMD Radeon RX 7900 XT"),
        ])
        .unwrap();
        assert_eq!(gpu.compute_capability, "gfx1100");
        assert_eq!(gpu.uuid, "AMD-1002:744c");
        // The same card listed twice by DXGI is one GPU, not a multi-GPU host.
        let card = adapter(0x1002, 0x73bf, "AMD Radeon RX 6800 XT");
        let gpu = select_amd_windows(&[card.clone(), card.clone()]).unwrap();
        assert_eq!(gpu.compute_capability, "gfx1030");
        // A shadow copy without a driver version listed first must not hide the real one.
        let mut shadow = card.clone();
        shadow.driver_version.clear();
        let gpu = select_amd_windows(&[shadow, card]).unwrap();
        assert_eq!(gpu.driver_version, "32.0.21000.1000");
    }

    #[test]
    fn windows_amd_ignores_intel_igpu_and_display_only_adapters() {
        let radeon = adapter(0x1002, 0x744c, "AMD Radeon RX 7900 XT");
        for other in [
            adapter(0x8086, 0xa780, "Intel(R) UHD Graphics 770"),
            adapter(0x17e9, 0x0001, "DisplayLink USB Device"),
        ] {
            let gpu = select_amd_windows(&[other.clone(), radeon.clone()]).unwrap();
            assert_eq!(gpu.compute_capability, "gfx1100");
            // Without a Radeon there is still nothing to select.
            assert!(select_amd_windows(&[other]).is_err());
        }
    }

    #[test]
    fn windows_amd_fails_closed_like_linux() {
        let nvidia = adapter(0x10de, 0x2782, "NVIDIA GeForce test GPU");
        let amd = adapter(0x1002, 0x744c, "AMD Radeon RX 7900 XT");
        // Mixed vendors, two supported Radeons, only an unsupported Radeon, nothing at all.
        assert!(select_amd_windows(&[nvidia.clone(), amd.clone()]).is_err());
        let second = adapter(0x1002, 0x747e, "AMD Radeon RX 7800 XT");
        assert!(select_amd_windows(&[amd.clone(), second]).is_err());
        let igpu = select_amd_windows(&[adapter(0x1002, 0x164e, "AMD Radeon(TM) Graphics")]);
        assert!(igpu.unwrap_err().contains("not recognized"));
        assert!(select_amd_windows(&[]).is_err());
        // Mobile parts stay refused; a missing driver version blocks the plan.
        assert!(select_amd_windows(&[adapter(0x1002, 0x7480, "AMD Radeon RX 7600M XT")]).is_err());
        let mut no_driver = amd;
        no_driver.driver_version.clear();
        assert!(select_amd_windows(&[no_driver])
            .unwrap_err()
            .starts_with("AMD_DRIVER"));
    }

    #[test]
    fn windows_launch_env_copies_the_owner_bat_without_triton_or_devel() {
        let root = tempfile::tempdir().unwrap();
        let get = |env: &[(&str, std::ffi::OsString)], name: &str| {
            env.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string_lossy().into_owned())
        };
        let rdna4 = windows_launch_env(root.path(), "gfx1201");
        assert_eq!(
            get(&rdna4, "TORCH_ROCM_AOTRITON_ENABLE_EXPERIMENTAL").as_deref(),
            Some("1")
        );
        assert_eq!(get(&rdna4, "COMFYUI_ENABLE_MIOPEN").as_deref(), Some("0"));
        assert!(get(&rdna4, "PYTORCH_TUNABLEOP_CACHE_DIR").is_some());
        // No rocm-sdk-libraries in the venv yet: no rocBLAS override.
        assert!(get(&rdna4, "ROCBLAS_TENSILE_LIBPATH").is_none());
        for (name, _) in &rdna4 {
            assert!(
                !name.contains("TRITON_") || *name == "TORCH_ROCM_AOTRITON_ENABLE_EXPERIMENTAL",
                "{name}"
            );
            assert!(
                !["HIP_PATH", "ROCM_PATH", "MIOPEN_SYSTEM_DB_PATH"].contains(name),
                "{name}"
            );
        }
        // RDNA2 gets the math SDP backend instead of AOTriton.
        let rdna2 = windows_launch_env(root.path(), "gfx1030");
        assert_eq!(
            get(&rdna2, "TORCH_BACKENDS_CUDA_FLASH_SDP_ENABLED").as_deref(),
            Some("0")
        );
        assert!(get(&rdna2, "TORCH_ROCM_AOTRITON_ENABLE_EXPERIMENTAL").is_none());
        // rocBLAS paths only when the libraries package exists, never for gfx1100 (.bat parity).
        let library = root
            .path()
            .join("venv/Lib/site-packages/_rocm_sdk_libraries/bin/rocblas/library");
        std::fs::create_dir_all(&library).unwrap();
        let rdna4 = windows_launch_env(root.path(), "gfx1201");
        assert_eq!(
            get(&rdna4, "ROCBLAS_TENSILE_LIBPATH").map(std::path::PathBuf::from),
            Some(library)
        );
        assert!(get(
            &windows_launch_env(root.path(), "gfx1100"),
            "ROCBLAS_TENSILE_LIBPATH"
        )
        .is_none());
    }

    #[test]
    #[ignore = "read-only AMD live discovery; needs an AMD host"]
    fn live_amd_probe() {
        #[cfg(windows)]
        {
            for adapter in dxgi_adapters().unwrap() {
                println!("{adapter:?}");
            }
        }
        #[cfg(any(target_os = "linux", windows))]
        {
            let hardware = probe_amd().unwrap();
            println!("{}", serde_json::to_string(&hardware).unwrap());
            assert_eq!(hardware.vendor, "AMD");
            assert!(hardware.compute_capability.starts_with("gfx"));
        }
    }
}
