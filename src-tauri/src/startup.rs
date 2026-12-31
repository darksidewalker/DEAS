//! Startup optimizations for the owned backend: a fixed allowlist of ComfyUI launch flags,
//! stored as `deas-startup.json` beside the environment and applied on the next (re)start.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE: &str = "deas-startup.json";
/// Mutually exclusive flag groups (ComfyUI argparse groups or one DEAS choice); nothing outside them is ever passed.
const GROUPS: [&[&str]; 12] = [
    // Split and sub-quadratic (quad) attention save memory at a speed cost (AMD ROCm blog,
    // docs/BACKEND.md): fallbacks for out-of-memory runs, never a preset.
    &[
        "--use-pytorch-cross-attention",
        "--use-ck-attention",
        "--use-sage-attention",
        "--use-flash-attention",
        "--use-split-cross-attention",
        "--use-quad-cross-attention",
    ],
    // Measured faster on gfx1201 for LTX 2.3 (Comfy-Org/ComfyUI#14345) and recommended for big
    // models on Windows RDNA4; offered on every GPU, never a preset.
    &["--disable-pinned-memory"],
    // Loads safetensors without mmap; mmap-backed tensors moved to the GPU very slowly on
    // gfx1201 (Comfy-Org/ComfyUI#15001). Costs RAM; never a preset.
    &["--disable-mmap"],
    // Not a default: it turns off ComfyUI's Dynamic VRAM. (Async offload is already on by default on NVIDIA/AMD.)
    &["--highvram"],
    &["--disable-smart-memory"],
    &["--disable-dynamic-vram"],
    // --cpu-vae is not in ComfyUI's VAE precision group; DEAS offers one VAE choice.
    &["--fp32-vae", "--bf16-vae", "--cpu-vae"],
    &["--bf16-unet", "--fp16-unet"],
    &["--fp16-text-enc"],
    // Experimental in Core: IMAGE/intermediate tensors between nodes in fp16 instead of fp32, which
    // halves full-video buffers (a 2x RelayVSR 2432x1408x192 output: 7.9 -> 3.9 GB). Owner-approved
    // opt-in (2026-12-16) for RAM-bound video runs; never a preset.
    &["--fp16-intermediates"],
    &["--cache-classic", "--cache-none"],
    &["--enable-manager"],
];
/// Explicit `--fast` features only: a bare `--fast` would enable every current and future one.
/// `cublas_ops` is left out: no wheels exist (source build against the exact Torch/CUDA).
const FAST: [&str; 3] = ["fp16_accumulation", "fp8_matrix_mult", "autotune"];
/// Flag/feature → Python module it imports; ComfyUI fails or silently ignores it without the package.
const PACKAGES: [(&str, &str); 3] = [
    ("--use-sage-attention", "sageattention"),
    ("--use-flash-attention", "flash_attn"),
    ("--enable-manager", "comfyui_manager"),
];

/// Named presets, resolved against the installed hardware at every start (a new GPU re-resolves them).
const PRESETS: [&str; 3] = ["speed", "compatibility", "off"];
/// Attention flags whose kernel Torch Dynamo cannot trace, so Torch Compile's `inductor` dies inside
/// the sampler. Measured on the Windows test host (0.3.71 session): `--use-ck-attention` + inductor
/// fails with a `__dlpack__` FakeTensor error in `comfy_kitchen.prequantize_int8_attention`. The
/// other members of the attention group are not measured, so they are not refused.
const COMPILE_UNSAFE_ATTENTION: [&str; 1] = ["--use-ck-attention"];
/// ComfyUI's paid API node catalogue. Current cores only; the probe below decides.
const PARTNER_FLAG: &str = "--disable-partner-nodes";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Startup {
    /// When set, the explicit fields stay empty and the preset decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub fast: Vec<String>,
    /// `--reserve-vram <GB>` for VRAM shared with other software.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_vram: Option<f64>,
    /// `--vram-headroom <GB>`, the VRAM ComfyUI's Dynamic VRAM keeps free on the
    /// card, other apps counted. Without it MiniMax H3 fills a 32 GB Radeon and the desktop dies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_headroom: Option<f64>,
    /// `--fast-disk`, disk-backed dynamic loading instead of unpinned RAM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast_disk: Option<bool>,
    /// `--cache-lru <N>` node results; exclusive with the cache flags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_lru: Option<u32>,
    /// `--disable-partner-nodes`. Absent means ON: DEAS recipes never use ComfyUI's paid API
    /// nodes, and on a 2026 core those classes are about half of every `object_info` response.
    /// Orthogonal to the presets, which only cover performance flags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_partner_nodes: Option<bool>,
}

/// Absent or true disables them; only an explicit false keeps the paid API nodes.
pub fn partner_nodes_disabled(startup: &Startup) -> bool {
    startup.disable_partner_nodes != Some(false)
}

/// Does the installed ComfyUI core know the flag? Text probe of its own argparse file — no
/// Python is started. Older cores must not receive a flag their parser would reject.
pub fn partner_flag_supported(root: &Path) -> bool {
    std::fs::read_to_string(root.join("ComfyUI").join("comfy").join("cli_args.py"))
        .is_ok_and(|text| text.contains(&format!("\"{PARTNER_FLAG}\"")))
}

/// NVIDIA compute capability of the installed plan, `None` for CPU or unknown hardware.
fn capability(plan: Option<&crate::install::Plan>) -> Option<(u32, u32)> {
    let plan = plan.filter(|p| matches!(p.request.backend, crate::install::Backend::Nvidia))?;
    let (major, minor) = plan.hardware.as_ref()?.compute_capability.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// AMD RDNA4 (`gfx1200`/`gfx1201`) plans: the owner's working Windows ROCm launcher runs
/// Comfy Kitchen attention there (B-10 owner decision 2026-12-08).
fn amd_rdna4(plan: Option<&crate::install::Plan>) -> bool {
    plan.filter(|p| matches!(p.request.backend, crate::install::Backend::Amd))
        .and_then(|p| p.hardware.as_ref())
        .is_some_and(|h| matches!(h.compute_capability.as_str(), "gfx1200" | "gfx1201"))
}

/// Speed+ = Comfy Kitchen INT8 attention + fp16 accumulation on NVIDIA SM 7.5+, and Comfy Kitchen
/// attention alone on AMD RDNA4 (never `--fast`: fp16 accumulation is a GEMM no-op under ROCm
/// that still makes ComfyUI prefer fp16, docs/PLAN.md B-02). Other GPUs, Compatibility and Off
/// use ComfyUI's own defaults. Autotune is custom opt-in only.
pub fn preset(name: &str, plan: Option<&crate::install::Plan>) -> Startup {
    let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    match (name, capability(plan)) {
        ("speed", Some(cc)) if cc >= (7, 5) => Startup {
            flags: strings(&["--use-ck-attention"]),
            fast: strings(&["fp16_accumulation"]),
            ..Default::default()
        },
        ("speed", None) if amd_rdna4(plan) => Startup {
            flags: strings(&["--use-ck-attention"]),
            ..Default::default()
        },
        _ => Startup::default(),
    }
}

fn resolve(s: Startup, plan: Option<&crate::install::Plan>) -> Startup {
    match &s.preset {
        // A preset chooses performance flags only; the partner-node choice is saved separately.
        Some(name) => Startup {
            disable_partner_nodes: s.disable_partner_nodes,
            ..preset(name, plan)
        },
        None => s,
    }
}

fn validate(s: &Startup, root: &Path) -> Result<(), String> {
    if let Some(name) = &s.preset {
        if !PRESETS.contains(&name.as_str())
            || *s
                != (Startup {
                    preset: s.preset.clone(),
                    disable_partner_nodes: s.disable_partner_nodes,
                    ..Default::default()
                })
        {
            return Err("A preset excludes explicit startup options".into());
        }
        return Ok(());
    }
    let mut seen = std::collections::HashSet::new();
    for flag in &s.flags {
        let group = GROUPS
            .iter()
            .position(|g| g.contains(&flag.as_str()))
            .ok_or_else(|| format!("Unsupported startup flag {flag}"))?;
        if !seen.insert(group) {
            return Err(format!("{flag} conflicts with another selected flag"));
        }
    }
    let mut fast = std::collections::HashSet::new();
    if s.fast
        .iter()
        .any(|f| !FAST.contains(&f.as_str()) || !fast.insert(f))
    {
        return Err("Unsupported or repeated --fast feature".into());
    }
    if s.reserve_vram
        .is_some_and(|gb| !(gb.is_finite() && gb > 0.0 && gb <= 128.0))
    {
        return Err("Reserved VRAM must be in (0, 128] GB".into());
    }
    if s.vram_headroom
        .is_some_and(|gb| !(gb.is_finite() && gb > 0.0 && gb <= 128.0))
    {
        return Err("VRAM headroom must be in (0, 128] GB".into());
    }
    if s.cache_lru.is_some_and(|n| !(1..=10_000).contains(&n))
        || (s.cache_lru.is_some() && s.flags.iter().any(|f| f.starts_with("--cache-")))
    {
        return Err("LRU cache size must be 1–10000 and excludes the other cache modes".into());
    }
    let present = packages(root);
    for (flag, module) in PACKAGES {
        if (s.flags.iter().any(|f| f == flag) || s.fast.iter().any(|f| f == flag))
            && !present.contains(&module)
        {
            return Err(format!(
                "{flag} needs the Python package {module} in the backend"
            ));
        }
    }
    Ok(())
}

/// Read-only: which optional packages the environment's venv contains (no Python started).
pub fn packages(root: &Path) -> Vec<&'static str> {
    let venv = root.join("venv");
    let mut dirs: Vec<PathBuf> = vec![venv.join("Lib").join("site-packages")];
    if let Ok(entries) = std::fs::read_dir(venv.join("lib")) {
        dirs.extend(entries.flatten().map(|e| e.path().join("site-packages")));
    }
    let names: Vec<String> = dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    // A package dir `sageattention/` or an extension module `flash_attn.cpython-312-….so`.
    PACKAGES
        .iter()
        .map(|(_, module)| *module)
        .filter(|m| names.iter().any(|n| n.split('.').next() == Some(*m)))
        .collect()
}

/// Which compile-unsafe attention flag this environment's effective startup selects (`None` when it
/// selects none of them). Presets resolve against the installed plan, exactly like `args`.
pub fn compile_unsafe_attention(
    root: &Path,
    plan: Option<&crate::install::Plan>,
) -> Option<&'static str> {
    resolve(read(root).ok()?, plan)
        .flags
        .iter()
        .find_map(|flag| {
            COMPILE_UNSAFE_ATTENTION
                .iter()
                .find(|unsafe_flag| **unsafe_flag == *flag)
                .copied()
        })
}

pub fn read(root: &Path) -> Result<Startup, String> {
    match std::fs::read(root.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(crate::bom_free(&bytes))
            .map_err(|e| format!("Invalid {FILE}: {e}")),
        // No saved choice: Speed+ is the default.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Startup {
            preset: Some("speed".into()),
            ..Default::default()
        }),
        Err(e) => Err(format!("{FILE}: {e}")),
    }
}

pub fn write(root: &Path, startup: Startup) -> Result<Startup, String> {
    if !root.is_absolute() || !root.is_dir() {
        return Err("Environment root must be an existing absolute directory".into());
    }
    validate(&startup, root)?;
    let target = root.join(FILE);
    match std::fs::symlink_metadata(&target) {
        Ok(m) if !m.is_file() => {
            return Err("Startup settings target must be a regular file".into())
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => (),
    }
    let bytes = serde_json::to_vec_pretty(&startup).map_err(|e| e.to_string())?;
    let tmp = root.join(format!(".{FILE}.{}", uuid::Uuid::new_v4()));
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(&bytes)?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, &target));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    Ok(startup)
}

/// Launch arguments; revalidated at every start so a removed package fails the start instead of the job.
pub fn args(root: &Path, plan: Option<&crate::install::Plan>) -> Result<Vec<String>, String> {
    let s = resolve(read(root)?, plan);
    validate(&s, root)?;
    let mut args = s.flags.clone();
    if !s.fast.is_empty() {
        args.push("--fast".into());
        args.extend(s.fast.iter().cloned());
    }
    if let Some(gb) = s.reserve_vram {
        args.extend(["--reserve-vram".into(), gb.to_string()]);
    }
    if let Some(n) = s.cache_lru {
        args.extend(["--cache-lru".into(), n.to_string()]);
    }
    if let Some(gb) = s.vram_headroom {
        args.extend(["--vram-headroom".into(), gb.to_string()]);
    }
    if s.fast_disk == Some(true) {
        args.push("--fast-disk".into());
    }
    if partner_nodes_disabled(&s) && partner_flag_supported(root) {
        args.push(PARTNER_FLAG.into());
    }
    Ok(args)
}

#[derive(Serialize)]
pub struct StartupState {
    startup: Startup,
    packages: Vec<&'static str>,
    /// Each preset resolved for the open environment's hardware, for display.
    presets: std::collections::BTreeMap<&'static str, Startup>,
    /// Whether this core accepts `--disable-partner-nodes`; false greys the switch out.
    partner_flag: bool,
    /// The open environment's installed plan targets an AMD GPU: the panel shows AMD advice.
    amd: bool,
}

#[tauri::command]
pub fn native_startup_read(
    root: String,
    engine: tauri::State<'_, crate::install::Engine>,
) -> Result<StartupState, String> {
    let path = PathBuf::from(&root);
    if !path.is_absolute() {
        return Err("Environment root must be absolute".into());
    }
    let plan = engine
        .approved_plan()
        .filter(|p| p.request.storage_path == root);
    Ok(StartupState {
        startup: read(&path)?,
        packages: packages(&path),
        presets: PRESETS
            .iter()
            .map(|name| (*name, preset(name, plan.as_ref())))
            .collect(),
        partner_flag: partner_flag_supported(&path),
        amd: plan
            .as_ref()
            .is_some_and(|p| matches!(p.request.backend, crate::install::Backend::Amd)),
    })
}

#[tauri::command]
pub fn native_startup_write(
    root: String,
    startup: Startup,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<Startup, String> {
    let _guard = operations.enter()?;
    write(Path::new(&root), startup)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(flags: &[&str], fast: &[&str]) -> Startup {
        Startup {
            flags: flags.iter().map(|f| f.to_string()).collect(),
            fast: fast.iter().map(|f| f.to_string()).collect(),
            ..Default::default()
        }
    }

    fn gpu_plan(cc: &str) -> crate::install::Plan {
        let mut p: crate::install::Plan = serde_json::from_value(serde_json::json!({
            "id":"p","request":{"storagePath":"/env","backend":"nvidia","features":[],"options":{"sage":false,"radial":false,"flash":false,"ffmpeg":false},"comfyRef":"master"},
            "steps":[],"warnings":[],"unsupportedOptions":[],"canExecute":true,"hardware":null,"torch":null
        }))
        .unwrap();
        p.hardware = Some(
            serde_json::from_value(serde_json::json!({
                "vendor":"NVIDIA","name":"GPU","uuid":"u","driverVersion":"1","computeCapability":cc
            }))
            .unwrap(),
        );
        p
    }

    #[test]
    fn compile_unsafe_attention_follows_the_resolved_startup_not_the_saved_text() {
        let root = tempfile::tempdir().unwrap();
        let rtx = gpu_plan("12.0");
        // No saved file means Speed+, which resolves to Comfy Kitchen attention on this GPU.
        assert_eq!(
            compile_unsafe_attention(root.path(), Some(&rtx)),
            Some("--use-ck-attention")
        );
        // Speed+ on a GPU too old for the INT8 kernel never selects it, so nothing is blocked.
        assert_eq!(
            compile_unsafe_attention(root.path(), Some(&gpu_plan("6.1"))),
            None
        );
        write(
            root.path(),
            Startup {
                preset: Some("compatibility".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(compile_unsafe_attention(root.path(), Some(&rtx)), None);
        write(root.path(), s(&["--use-pytorch-cross-attention"], &[])).unwrap();
        assert_eq!(compile_unsafe_attention(root.path(), Some(&rtx)), None);
        // An explicit choice is named whatever the plan is; the user picked that kernel.
        write(root.path(), s(&["--use-ck-attention"], &[])).unwrap();
        assert_eq!(
            compile_unsafe_attention(root.path(), Some(&rtx)),
            Some("--use-ck-attention")
        );
        assert_eq!(
            compile_unsafe_attention(root.path(), Some(&gpu_plan("6.1"))),
            Some("--use-ck-attention")
        );
        // Sage and Flash are not measured as compile-unsafe, so only Comfy Kitchen is listed here.
        write(root.path(), s(&[], &["autotune"])).unwrap();
        assert_eq!(compile_unsafe_attention(root.path(), Some(&rtx)), None);
    }

    #[test]
    fn memory_saving_attention_and_loading_switches_roundtrip_and_stay_exclusive() {
        let root = tempfile::tempdir().unwrap();
        let mut saved = s(
            &[
                "--use-quad-cross-attention",
                "--disable-pinned-memory",
                "--disable-mmap",
            ],
            &[],
        );
        saved.reserve_vram = Some(0.75);
        write(root.path(), saved.clone()).unwrap();
        assert_eq!(read(root.path()).unwrap(), saved);
        assert_eq!(
            args(root.path(), None).unwrap(),
            [
                "--use-quad-cross-attention",
                "--disable-pinned-memory",
                "--disable-mmap",
                "--reserve-vram",
                "0.75"
            ]
        );
        write(root.path(), s(&["--use-split-cross-attention"], &[])).unwrap();
        // One attention backend at a time, as ComfyUI's argparse group demands.
        for bad in [
            s(
                &["--use-split-cross-attention", "--use-quad-cross-attention"],
                &[],
            ),
            s(&["--use-quad-cross-attention", "--use-ck-attention"], &[]),
            s(&["--disable-mmap", "--disable-mmap"], &[]),
        ] {
            assert!(write(root.path(), bad.clone()).is_err(), "accepted {bad:?}");
        }
        // No preset ever picks them.
        for name in PRESETS {
            for p in [preset(name, None), preset(name, Some(&gpu_plan("12.0")))] {
                assert!(p.flags.iter().all(|f| ![
                    "--use-split-cross-attention",
                    "--use-quad-cross-attention",
                    "--disable-pinned-memory",
                    "--disable-mmap"
                ]
                .contains(&f.as_str())));
            }
        }
    }

    #[test]
    fn bom_prefixed_startup_file_still_reads() {
        let root = tempfile::tempdir().unwrap();
        let saved = s(&["--highvram"], &[]);
        write(root.path(), saved.clone()).unwrap();
        let file = root.path().join(FILE);
        let bytes = std::fs::read(&file).unwrap();
        std::fs::write(&file, [b"\xef\xbb\xbf".as_slice(), &bytes].concat()).unwrap();
        assert_eq!(read(root.path()).unwrap(), saved);
    }

    #[test]
    fn allowlisted_flags_roundtrip_into_launch_args() {
        let root = tempfile::tempdir().unwrap();
        // No saved file = Speed+, which is empty without NVIDIA hardware.
        assert_eq!(read(root.path()).unwrap().preset.as_deref(), Some("speed"));
        assert!(args(root.path(), None).unwrap().is_empty());
        let mut saved = s(
            &["--use-ck-attention", "--highvram", "--bf16-vae"],
            &["fp16_accumulation", "autotune"],
        );
        saved.reserve_vram = Some(1.5);
        saved.cache_lru = Some(8);
        write(root.path(), saved.clone()).unwrap();
        assert_eq!(read(root.path()).unwrap(), saved);
        assert_eq!(
            args(root.path(), None).unwrap(),
            [
                "--use-ck-attention",
                "--highvram",
                "--bf16-vae",
                "--fast",
                "fp16_accumulation",
                "autotune",
                "--reserve-vram",
                "1.5",
                "--cache-lru",
                "8"
            ]
        );
    }

    #[test]
    fn local_vram_headroom_and_fast_disk_reach_the_launch_args() {
        let root = tempfile::tempdir().unwrap();
        let saved = Startup {
            reserve_vram: Some(8.0),
            vram_headroom: Some(5.0),
            fast_disk: Some(true),
            ..Default::default()
        };
        write(root.path(), saved.clone()).unwrap();
        assert_eq!(read(root.path()).unwrap(), saved);
        assert_eq!(
            args(root.path(), None).unwrap(),
            ["--reserve-vram", "8", "--vram-headroom", "5", "--fast-disk"]
        );
        let zero = Startup {
            vram_headroom: Some(0.0),
            ..Default::default()
        };
        assert!(write(root.path(), zero).is_err());
    }

    #[test]
    fn partner_nodes_default_on_and_orthogonal_to_presets() {
        let root = tempfile::tempdir().unwrap();
        // No core yet: never pass the flag, so an old backend cannot die on an unknown argument.
        assert!(partner_nodes_disabled(&Startup::default()));
        assert!(!partner_flag_supported(root.path()));
        assert!(args(root.path(), None).unwrap().is_empty());
        let core = root.path().join("ComfyUI").join("comfy");
        std::fs::create_dir_all(&core).unwrap();
        std::fs::write(
            core.join("cli_args.py"),
            "parser.add_argument(\"--disable-partner-nodes\", action=\"store_true\")\n",
        )
        .unwrap();
        assert!(partner_flag_supported(root.path()));
        // Absent settings already mean disabled: DEAS recipes never use those nodes.
        assert_eq!(args(root.path(), None).unwrap(), [PARTNER_FLAG]);
        for name in PRESETS {
            let saved = Startup {
                preset: Some(name.into()),
                ..Default::default()
            };
            assert_eq!(write(root.path(), saved.clone()).unwrap(), saved);
            assert_eq!(args(root.path(), None).unwrap(), [PARTNER_FLAG]);
            let kept = Startup {
                preset: Some(name.into()),
                disable_partner_nodes: Some(false),
                ..Default::default()
            };
            assert_eq!(write(root.path(), kept.clone()).unwrap(), kept);
            assert!(args(root.path(), None).unwrap().is_empty());
        }
        // Custom options still combine with an explicit choice.
        let custom = Startup {
            flags: vec!["--highvram".into()],
            cache_lru: Some(4),
            disable_partner_nodes: Some(true),
            ..Default::default()
        };
        write(root.path(), custom.clone()).unwrap();
        assert_eq!(read(root.path()).unwrap(), custom);
        assert_eq!(
            args(root.path(), None).unwrap(),
            ["--highvram", "--cache-lru", "4", PARTNER_FLAG]
        );
        // A preset still rejects every other explicit option; only the partner choice rides along.
        assert!(write(
            root.path(),
            Startup {
                preset: Some("speed".into()),
                fast: vec!["autotune".into()],
                disable_partner_nodes: Some(true),
                ..Default::default()
            }
        )
        .is_err());
        // A core downgraded to a revision without the option starts without the flag.
        std::fs::write(
            core.join("cli_args.py"),
            "parser.add_argument(\"--offline\")\n",
        )
        .unwrap();
        assert!(!partner_flag_supported(root.path()));
        assert!(args(root.path(), None)
            .unwrap()
            .iter()
            .all(|a| a != PARTNER_FLAG));
    }

    #[test]
    fn rejects_unknown_conflicting_and_package_less_flags() {
        let root = tempfile::tempdir().unwrap();
        for bad in [
            s(&["--listen"], &[]),
            s(&["--use-ck-attention", "--use-sage-attention"], &[]),
            s(&["--fp32-vae", "--cpu-vae"], &[]),
            s(&[], &["everything"]),
            s(&[], &["autotune", "autotune"]),
            s(&["--use-sage-attention"], &[]),
            s(&[], &["cublas_ops"]),
            s(&["--async-offload"], &[]),
            s(&["--use-flash-attention"], &[]),
            Startup {
                reserve_vram: Some(0.0),
                ..Default::default()
            },
            Startup {
                flags: vec!["--cache-none".into()],
                cache_lru: Some(4),
                ..Default::default()
            },
        ] {
            assert!(write(root.path(), bad.clone()).is_err(), "accepted {bad:?}");
        }
        assert!(!root.path().join(FILE).exists());
        let site = root.path().join("venv/lib/python3.12/site-packages");
        std::fs::create_dir_all(site.join("sageattention")).unwrap();
        std::fs::write(site.join("flash_attn.cpython-312-x86_64-linux-gnu.so"), "").unwrap();
        assert_eq!(packages(root.path()), ["sageattention", "flash_attn"]);
        write(root.path(), s(&["--use-sage-attention"], &[])).unwrap();
        // A package removed after saving fails the start, not the first job.
        std::fs::remove_dir(site.join("sageattention")).unwrap();
        assert!(args(root.path(), None).is_err());
    }

    #[test]
    fn presets_follow_the_installed_gpu() {
        let plan = |backend: &str, cc: &str| -> crate::install::Plan {
            let mut p: crate::install::Plan = serde_json::from_value(serde_json::json!({
                "id":"p","request":{"storagePath":"/env","backend":backend,"features":[],"options":{"sage":false,"radial":false,"flash":false,"ffmpeg":false},"comfyRef":"master"},
                "steps":[],"warnings":[],"unsupportedOptions":[],"canExecute":true,"hardware":null,"torch":null
            })).unwrap();
            p.hardware = Some(serde_json::from_value(serde_json::json!({"vendor":"NVIDIA","name":"GPU","uuid":"u","driverVersion":"1","computeCapability":cc})).unwrap());
            p
        };
        let rtx = plan("nvidia", "12.0");
        let speed = preset("speed", Some(&rtx));
        assert_eq!(speed.flags, ["--use-ck-attention"]);
        assert_eq!(speed.fast, ["fp16_accumulation"]);
        assert_eq!(preset("compatibility", Some(&rtx)), Startup::default());
        assert_eq!(preset("speed", Some(&plan("nvidia", "7.5"))), speed);
        for cc in ["6.1", "7.0", "unknown"] {
            assert_eq!(
                preset("speed", Some(&plan("nvidia", cc))),
                Startup::default()
            );
        }
        assert_eq!(preset("off", Some(&rtx)), Startup::default());
        // Pascal: no Comfy Kitchen INT8 kernel (SM 7.5+), so ComfyUI would exit.
        assert!(preset("speed", Some(&plan("nvidia", "6.1")))
            .flags
            .is_empty());
        assert_eq!(
            preset("speed", Some(&plan("cpu", "12.0"))),
            Startup::default()
        );
        // AMD plans never get --fast (fp16_accumulation is a no-op-but-harmful GEMM
        // flag under ROCm, docs/PLAN.md 4.8 research). Only RDNA4 gets Comfy Kitchen
        // attention (B-10 owner decision); RDNA2/3 keep ComfyUI defaults.
        for gfx in ["gfx1030", "gfx1100", "gfx1101", "gfx1151"] {
            assert_eq!(
                preset("speed", Some(&plan("amd", gfx))),
                Startup::default(),
                "{gfx}"
            );
        }
        for gfx in ["gfx1200", "gfx1201"] {
            let rdna4 = preset("speed", Some(&plan("amd", gfx)));
            assert_eq!(rdna4.flags, ["--use-ck-attention"], "{gfx}");
            assert!(rdna4.fast.is_empty(), "{gfx}");
            assert_eq!(
                preset("compatibility", Some(&plan("amd", gfx))),
                Startup::default()
            );
        }
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            args(root.path(), Some(&rtx)).unwrap(),
            ["--use-ck-attention", "--fast", "fp16_accumulation"]
        );
        for name in PRESETS {
            let saved = Startup {
                preset: Some(name.into()),
                ..Default::default()
            };
            assert_eq!(write(root.path(), saved.clone()).unwrap(), saved);
            assert_eq!(read(root.path()).unwrap(), saved);
            assert!(!args(root.path(), Some(&rtx))
                .unwrap()
                .iter()
                .any(|a| a == "autotune"));
        }
        let custom = s(&[], &["autotune"]);
        write(root.path(), custom.clone()).unwrap();
        assert_eq!(read(root.path()).unwrap(), custom);
        assert_eq!(
            args(root.path(), Some(&rtx)).unwrap(),
            ["--fast", "autotune"]
        );
        let mut mixed = Startup {
            preset: Some("speed".into()),
            ..Default::default()
        };
        mixed.fast.push("autotune".into());
        assert!(write(root.path(), mixed).is_err());
        assert!(write(
            root.path(),
            Startup {
                preset: Some("turbo".into()),
                ..Default::default()
            }
        )
        .is_err());
        write(
            root.path(),
            Startup {
                preset: Some("off".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(args(root.path(), Some(&rtx)).unwrap().is_empty());
    }
}
