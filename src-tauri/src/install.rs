//! Native provisioning and checked existing-environment reopening. No sidecar, shell, system package manager or wipe.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

// uv pins per platform (owner decision 2026-12-14, B-13a option A). Linux moves to
// the current 0.13.15 (command-shape probe green); the Windows line stays on its
// proven pins: x86_64 on 0.8.22 because uv 0.13.x creates an NTFS-junction
// minor-version link on its download path and Windows refuses that junction in
// certain environments (os error 448 "untrusted mount point", astral-sh/uv#19616
// open, spans 0.12.x-0.13.x; reproduced on the Windows test host with 0.13.8 and
// 0.13.15 on 2026-12-14 — 0.8.22 has no link step and provisions fine there and on
// the owner's environment). Windows ARM64 stays on 0.13.8 — the floor for native
// `cpython-3.12-windows-aarch64-none` resolution (no lower uv provisions it) — and
// carries the same 448-class risk until upstream fixes it or a DEAS delete-and-retry
// fallback lands (PLAN B-13a; mechanism proven on the test host, not yet scheduled).
// Digests are the release assets' own .sha256 files, verified against the downloaded
// assets on 2026-12-14. uv 0.13.0 changed the default stable Python to 3.15; every
// DEAS uv invocation pins 3.12 explicitly (`python install`, `venv`, the audio
// runtime), so that default never applies.
#[cfg(not(windows))]
const UV_VERSION: &str = "0.13.15";
#[cfg(not(windows))]
const UV_URL: &str =
    "https://github.com/astral-sh/uv/releases/download/0.13.15/uv-x86_64-unknown-linux-gnu.tar.gz";
#[cfg(not(windows))]
const UV_SHA: &str = "0bfe1e1319fcf977189b2cae1e39de6525f9412714a580b5c6d209d03e7dceab";
// Digest from the release asset uv-x86_64-pc-windows-msvc.zip.sha256 (0.8.22).
#[cfg(all(windows, not(target_arch = "aarch64")))]
const UV_VERSION: &str = "0.8.22";
#[cfg(all(windows, not(target_arch = "aarch64")))]
const UV_URL: &str =
    "https://github.com/astral-sh/uv/releases/download/0.8.22/uv-x86_64-pc-windows-msvc.zip";
#[cfg(all(windows, not(target_arch = "aarch64")))]
const UV_SHA: &str = "5049375aa2a5162f132b2c1cb992e25d42d47d934cab8c174dbe6f60973dcc12";
// Windows ARM64 needs uv >= 0.13.8 so `uv python install 3.12` downloads native
// `cpython-3.12-windows-aarch64-none` instead of falling back to `windows-x86_64`
// (which cannot resolve `win_arm64` CUDA Torch wheels).
// Digest from the release asset uv-aarch64-pc-windows-msvc.zip.sha256 (0.13.8).
#[cfg(all(windows, target_arch = "aarch64"))]
const UV_VERSION: &str = "0.13.8";
#[cfg(all(windows, target_arch = "aarch64"))]
const UV_URL: &str =
    "https://github.com/astral-sh/uv/releases/download/0.13.8/uv-aarch64-pc-windows-msvc.zip";
#[cfg(all(windows, target_arch = "aarch64"))]
const UV_SHA: &str = "59e6d919bed1f72035e622a7c930058f08a8931c4c78ceaf9f56e7fb74dd2c48";
const MANAGED_UV: &str = if cfg!(windows) {
    "runtime/uv.exe"
} else {
    "runtime/uv"
};
const UV_STALL: Duration = Duration::from_secs(60);
const UNFINISHED_INSTALL: &str = "This folder holds an unfinished DEAS installation: an earlier install failed or was cancelled. Continue it or start it over in Backend, or choose a new directory (you may delete this one yourself).";
/// Same state in an adopted folder. It holds the person's own ComfyUI, so this never says that the
/// folder may go.
const UNFINISHED_ADOPTION: &str = "This folder holds an unfinished DEAS installation: adopting it was started but not finished. Continue it or start it over in Backend. It still holds your own ComfyUI with its models and pictures: do not delete it.";
/// An adoption whose record cannot be continued. It avoids the phrase the setup page answers by
/// offering a new folder and calling the old one deletable.
const LOST_ADOPTION: &str = "Adopting this folder was started but not finished, and its record cannot be continued, so DEAS cannot open it. It still holds your own ComfyUI with its models and pictures: do not delete it. DEAS never deletes it either; choose a new directory and set your model folder there.";
fn unfinished_install(root: &Path, plan: &[u8]) -> String {
    let adopted = serde_json::from_slice::<serde_json::Value>(plan)
        .is_ok_and(|plan| plan["request"]["takeover"] == true);
    if !adopted {
        UNFINISHED_INSTALL
    } else if progress::unfinished(root).is_some() {
        UNFINISHED_ADOPTION
    } else {
        LOST_ADOPTION
    }
    .into()
}
pub(crate) const VENV_BIN: &str = if cfg!(windows) {
    "venv/Scripts"
} else {
    "venv/bin"
};
pub(crate) const VENV_PYTHON: &str = if cfg!(windows) {
    "venv/Scripts/python.exe"
} else {
    "venv/bin/python"
};
const COMFY: &str = "https://github.com/comfyanonymous/ComfyUI.git";
const NODEPACK: &str = "https://github.com/darksidewalker/ComfyUI-DaSiWa-Nodes.git";
const GGUF: &str = "https://github.com/city96/ComfyUI-GGUF.git";
const GGUF_REVISION: &str = "6ea2651e7df66d7585f6ffee804b20e92fb38b8a";
/// HyperFlow Flash node pack for MiniMax H3 HyperFlow GGUF checkpoints; provisioning pins the
/// inspected SHA and its sole pip requirement (`gguf`) already comes from ComfyUI-GGUF.
const HYPERFLOW: &str = "https://github.com/Video-Rebirth/ComfyUI-HyperFlow-Flash.git";
const HYPERFLOW_REVISION: &str = "356649c32dca9a1dd46608d530ccb5e025fb338d";
// Optional Dial Rack pack for the experimental MiniMax H3 dials (docs/DIALS.md). The pin is a commit of
// matlowai/ComfyUI-Dials; to control updates, fork that repository and point both constants at the fork.
const DIALS: &str = "https://github.com/matlowai/ComfyUI-Dials.git";
const DIALS_REVISION: &str = "5984e0865fa1e989c4791012042fb8a9d0b720b7";
/// Triton build for Windows matching the CUDA 13 Torch 2.15 profiles — x86_64 (cu134) and
/// ARM64 (cu135): Triton 3.9 <-> Torch 2.15 is the officially guaranteed pairing (triton-windows
/// release notes), and PyPI ships win_amd64 + win_arm64 wheels. Linux wheels pull `triton~=3.9.0`
/// through Torch itself. Needed by Torch Compile's inductor backend and Triton-based nodes.
const WINDOWS_TRITON: &str = "triton-windows==3.9.0.post30";
const KJNODES: &str = "https://github.com/kijai/ComfyUI-KJNodes.git";
const KJNODES_REVISION: &str = "01cec8f4519e35fdbd4f3e40c8e72bcf3fe692db";
/// The node-pack ref every environment follows unless the user chose another one.
const NODEPACK_REF: &str = "main";
#[path = "install_previous.rs"]
mod previous;
#[path = "install_progress.rs"]
mod progress;
#[path = "install_space.rs"]
mod space;
pub use progress::{Interrupted, Unfinished, UnfinishedInstall};
pub(crate) use space::gigabytes;
pub use space::Space;
#[path = "install_torch.rs"]
pub(crate) mod torch_profile;
/// Re-exported so backend commands can name the GPU types in their signatures.
pub use torch_profile::{Gpu, Hardware};
/// Read-only snapshot for the Backend tab's GPU selector: every visible NVIDIA GPU plus the card
/// the installed environment is currently pointed at (the approved plan's recorded UUID).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendGpus {
    pub planned: Option<Gpu>,
    pub gpus: Vec<Gpu>,
}
/// Exact llama-cpp-python release per wheel-index family, chosen because its `ggml-cpu` library
/// contains no AVX-512 code on any platform DEAS installs for (AVX2/FMA/F16C baseline). Upstream
/// builds each release on whatever CI runner it gets with native CPU flags, so some releases need
/// AVX-512 and fail on most desktop CPUs with *Windows Error 0xc000001d* (illegal instruction) or
/// SIGILL; e.g. cu130 0.3.29, 0.3.32–0.3.35 (Windows) and 0.3.37 do, 0.3.36 does not. Re-check
/// the disassembly of every wheel (Windows and Linux) before moving a pin.
/// 2026-12-14 re-check (B-13d, 8 binaries: cpu/vulkan x 0.3.36/0.3.38 x Windows/Linux): the
/// 0.3.38 cpu win_amd64 `ggml-cpu.dll` carries 8538 AVX-512 (zmm) references while every other
/// candidate has zero — cpu stays 0.3.36 (the pin is per-family; the clean Linux build cannot
/// split it without a platform dimension). vulkan 0.3.38 is clean on both platforms and moves.
/// cu121/cu130 publish no 0.3.38 wheels at all. Linux 0.3.38 cpu passed the fp16 round-trip
/// probe; the Windows test host CPU is AVX-512-capable, so a functional illegal-instruction
/// reproduction is inconclusive there — the baseline comparison is the evidence.
/// The cu130 entry covers every CUDA 13.x Torch profile: abtelen publishes no cu134 family
/// (B-14 keeps x86_64 on torch 2.15.0+cu134), and CUDA 13.x wheels are minor-version
/// compatible, so llama_family maps all 13.x profiles to cu130.
const LLAMA_PINS: [(&str, &str); 4] = [
    ("cpu", "llama-cpp-python==0.3.36"),
    ("cu121", "llama-cpp-python==0.3.37"),
    ("cu130", "llama-cpp-python==0.3.36"),
    ("vulkan", "llama-cpp-python==0.3.38"),
];
/// Executes ggml-cpu's vectorized fp16 conversion without loading CUDA or a model: a library built
/// for instructions this CPU lacks fails here (Windows: OSError illegal instruction; Linux: SIGILL)
/// instead of at the first Prompt Forge/Chat request.
const LLAMA_CPU_PROBE: &str = r#"import ctypes,importlib.util,os,pathlib
spec=importlib.util.find_spec('llama_cpp')
lib=pathlib.Path(next(iter(spec.submodule_search_locations)))/'lib'
if os.name=='nt':
    os.add_dll_directory(str(lib));cpu=ctypes.CDLL(str(lib/'ggml-cpu.dll'))
else:
    cpu=ctypes.CDLL(str(lib/'libggml-cpu.so'))
cpu.ggml_cpu_init.restype=None;cpu.ggml_cpu_init()
n=256;src=(ctypes.c_float*n)(*[i*0.25 for i in range(n)]);half=(ctypes.c_uint16*n)();back=(ctypes.c_float*n)()
for f in (cpu.ggml_cpu_fp32_to_fp16,cpu.ggml_cpu_fp16_to_fp32):f.restype=None;f.argtypes=[ctypes.c_void_p,ctypes.c_void_p,ctypes.c_int64]
cpu.ggml_cpu_fp32_to_fp16(src,half,n);cpu.ggml_cpu_fp16_to_fp32(half,back,n)
assert list(back)==list(src),'fp16 round trip mismatch'
print('llama-cpp CPU library OK')
vk=lib/('ggml-vulkan.dll' if os.name=='nt' else 'libggml-vulkan.so')
if vk.is_file():
    try:
        v=ctypes.CDLL(str(vk));v.ggml_backend_vk_get_device_count.restype=ctypes.c_int
        print('VULKAN_DEVICES',v.ggml_backend_vk_get_device_count())
    except OSError as e:
        print('VULKAN_UNAVAILABLE',e)
"#;
// --help exits before imports. Initialize actual core/nodes without binding a
// listener, then assert the selected package registered its required nodes.
const COMFY_PROBE: &str = r#"import sys,json
backend,selected=sys.argv[1:3]
gguf=len(sys.argv)>3 and sys.argv[3]=='gguf'
preview=len(sys.argv)>4 and sys.argv[4]=='preview'
sys.argv=['main.py','--disable-auto-launch','--cpu']
import main,nodes
main.start_comfyui()
required={'MiniMaxH3Director','MiniMaxH3DirectorGuide','DaSiWaH3ContinuityAppend','DaSiWaH3ContinuityPublish'} if selected=='nodes' else set()
if gguf: required.update({'UnetLoaderGGUF','CLIPLoaderGGUF','DualCLIPLoaderGGUF','HyperFlowGGUFLoader','HyperFlowLoader','HyperFlowSigmas'})
if preview: required.add('ModelPreviewOverrideKJ')
missing=required-set(nodes.NODE_CLASS_MAPPINGS)
assert not missing, 'Missing selected nodes: '+', '.join(sorted(missing))
print(json.dumps({'coreImported':True,'selectedNodes':sorted(required),'generationReady':False}))
"#;
const MAX_LOGS: usize = 300;
const FRAMEWORK_PROBE: &str = r#"import json,sys,os
p=json.loads(sys.argv[2]); h=json.loads(sys.argv[3]); backend=sys.argv[4] if len(sys.argv)>4 else 'nvidia'
if h and h['uuid'].startswith('GPU-'): os.environ['CUDA_VISIBLE_DEVICES']=h['uuid']
if backend=='amd': os.environ['HIP_VISIBLE_DEVICES']='0'
import torch,torchvision,torchaudio
assert sys.version_info[:2]==(3,12)
assert sys.prefix!=sys.base_prefix
assert os.path.normcase(os.path.commonpath([sys.base_prefix,sys.argv[1]]))==os.path.normcase(sys.argv[1])
for module,spec in zip([torch,torchvision,torchaudio],p['packages']):
    expected=spec.split('==')[1]
    family=p['indexUrl'].rsplit('/',1)[-1]
    if family and '+' not in expected: expected += '+' + family
    assert module.__version__==expected, (module.__version__,expected)
metadata={'python':sys.version,'basePrefix':sys.base_prefix,'torch':torch.__version__,'torchvision':torchvision.__version__,'torchaudio':torchaudio.__version__,'cuda':torch.version.cuda,'generationReady':False}
if backend=='amd':
    assert torch.version.hip, 'ROCm torch expected'
    assert torch.cuda.is_available(), 'HIP unavailable; Linux: check amdgpu driver, /dev/kfd and render group membership; Windows: update the AMD Adrenalin driver'
    props=torch.cuda.get_device_properties(0)
    arch=getattr(props,'gcnArchName','').split(':')[0]
    assert arch==h['computeCapability'], ('HIP device 0 is not the planned GPU (another AMD GPU may enumerate first); disable it or re-plan', arch, h['computeCapability'])
    x=torch.ones((2,2),device='cuda'); y=x@x
    torch.cuda.synchronize()
    assert bool(torch.isfinite(y).all().item() and (y==2).all().item())
    metadata.update(gpu=props.name,uuid=h['uuid'],computeCapability=arch,hip=torch.version.hip,computed=True)
elif h:
    assert not torch.version.hip
    assert torch.version.cuda==p['cuda']
    assert torch.cuda.is_available(), 'CUDA unavailable; check driver and device access'
    props=torch.cuda.get_device_properties(0)
    assert f'{props.major}.{props.minor}'==h['computeCapability'], 'GPU architecture changed; re-plan'
    if hasattr(props,'uuid'):
        assert str(props.uuid).removeprefix('GPU-').lower()==h['uuid'].removeprefix('GPU-').lower(), 'GPU identity changed; re-plan'
    x=torch.ones((2,2),device='cuda'); y=x@x
    torch.cuda.synchronize()
    assert bool(torch.isfinite(y).all().item() and (y==2).all().item())
    metadata.update(gpu=props.name,uuid=str(getattr(props,'uuid',h['uuid'])),computeCapability=f'{props.major}.{props.minor}',computed=True)
else:
    assert not torch.version.hip
    assert torch.version.cuda is None
    assert (torch.ones(2)+1).tolist()==[2,2]
print(json.dumps(metadata))
"#;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Cpu,
    Nvidia,
    Amd,
    Intel,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub sage: bool,
    pub radial: bool,
    pub flash: bool,
    pub ffmpeg: bool,
}
/// Split deployment (PLAN B-17a): generation runs on another machine at this endpoint.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    pub storage_path: String,
    pub backend: Backend,
    pub features: Vec<String>,
    pub options: Options,
    pub comfy_ref: String,
    /// Branch, tag or full commit of the DaSiWa node pack; absent = `main`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodepack_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<crate::settings::Folders>,
    /// Rebuild an existing foreign ComfyUI folder in place: its venv and runtime are replaced,
    /// the requested ref and selected node packs are fetched, and DEAS manifests mark the folder
    /// as managed. Models, inputs, outputs and untracked files are never deleted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takeover: bool,
    /// Split deployment (PLAN B-17a): the interface machine records this endpoint instead of
    /// installing its own ComfyUI; pairing runs the required-node check against it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<Remote>,
}
impl Request {
    pub(crate) fn nodepack_ref(&self) -> &str {
        self.nodepack_ref.as_deref().unwrap_or(NODEPACK_REF)
    }
    /// Any of the features that come with the shared DaSiWa node pack.
    fn wants_nodepack(&self) -> bool {
        self.features
            .iter()
            .any(|f| ["director", "forge", "refmods", "continuity"].contains(&f.as_str()))
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    pub label_key: String,
    pub detail: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gguf_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reopen_id: Option<String>,
    /// Preview-only: an existing environment whose pinned node packs are outdated. It cannot be
    /// opened as-is; `native_install_repair` updates it to the pins (never persisted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<Repair>,
    /// Preview-only: the last run in this existing environment did not finish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<Interrupted>,
    /// Until Start: this plan continues or restarts the unfinished install in its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unfinished: Option<Unfinished>,
    /// Until Start: free-space estimate of the target drive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    pub request: Request,
    pub steps: Vec<Step>,
    pub warnings: Vec<String>,
    pub unsupported_options: Vec<String>,
    pub can_execute: bool,
    pub hardware: Option<torch_profile::Hardware>,
    pub torch: Option<torch_profile::Torch>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Repair {
    pub id: String,
    pub reason: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: String,
    pub step_id: Option<String>,
    pub logs: Vec<String>,
    pub error: Option<String>,
}
impl Default for Status {
    fn default() -> Self {
        Self {
            state: "idle".into(),
            step_id: None,
            logs: vec![],
            error: None,
        }
    }
}
/// What a confirmed backend update changes: ComfyUI with its node packs and Python
/// dependencies under the pinned Torch, or only Torch to a newer profile this build knows.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum UpdateScope {
    #[default]
    Comfy,
    Torch,
    /// ComfyUI and the DaSiWa node pack as they were before the last ComfyUI update.
    Previous,
}
/// Read-only facts for the Backend tab's Components section and update dialogs.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentInfo {
    pub nodepack: Option<NodepackInfo>,
    /// The tag or commit this environment was installed with; an update keeps ComfyUI there.
    pub comfy_pin: Option<String>,
    pub tools: Vec<crate::managed_tools::Tool>,
    pub interrupted: Option<Interrupted>,
    pub space: Option<UpdateSpace>,
    /// Split deployment (PLAN B-17a): the compute machine this interface pairs with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteEndpoint>,
}
#[derive(Clone, Debug, Serialize)]
pub struct RemoteEndpoint {
    pub url: String,
    pub endpoint: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct NodepackInfo {
    pub reference: String,
    pub revision: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct UpdateSpace {
    pub comfy: Space,
    pub torch: Space,
    pub reinstall: Space,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorchUpdate {
    pub from: Vec<String>,
    pub to: Option<Vec<String>>,
    pub blocked: Option<String>,
}
#[derive(Clone, Default)]
pub struct Engine {
    pub(crate) inner: Arc<Mutex<Inner>>,
    pub(crate) backend: Arc<crate::backend::Lifecycle>,
}
#[derive(Default)]
pub(crate) struct Inner {
    plans: HashMap<String, Plan>,
    pub(crate) approved: Option<crate::backend::Approved>,
    reopen: Option<(String, crate::backend::Approved)>,
    /// Split deployment: the open pairing with a compute machine, and a saved one waiting to be opened.
    remote: Option<Plan>,
    reopen_remote: Option<(String, Plan)>,
    // Outdated-pin preview of an existing environment: token and its unmodified saved plan.
    pin_repair: Option<(String, Plan)>,
    // Environment of the last upgrade/reinstall, so a failed or cancelled run can be repaired.
    pub(crate) repair: Option<Plan>,
    status: Status,
    cancel: Arc<AtomicBool>,
    // The run that records its progress in the environment, while one is running.
    run: Option<progress::Run>,
}
pub(crate) fn lock(engine: &Arc<Mutex<Inner>>) -> std::sync::MutexGuard<'_, Inner> {
    engine.lock().unwrap_or_else(|e| e.into_inner())
}
fn log_remote(text: &str) {
    crate::logs::push(crate::logs::Source::Deas, text);
}
fn log(engine: &Arc<Mutex<Inner>>, text: String) {
    crate::logs::push(crate::logs::Source::Deas, &text);
    keep(engine, text);
}
/// Status tail only; the full history lives in `crate::logs`.
fn keep(engine: &Arc<Mutex<Inner>>, text: String) {
    let mut g = lock(engine);
    if g.status.logs.len() >= MAX_LOGS {
        g.status.logs.remove(0);
    }
    g.status.logs.push(text.chars().take(4096).collect());
}

/// Require a new directory directly inside an existing, non-symlink parent.
/// Reject lexical traversal before any filesystem writes, even if it resolves safely.
pub(crate) fn validate_target(input: &str) -> Result<PathBuf, String> {
    let path = Path::new(input);
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || input.split(['/', '\\']).any(|s| s == ".." || s == ".")
    {
        return Err("Choose an absolute new directory without traversal".into());
    }
    if path.file_name().is_none() {
        return Err("A filesystem root cannot be an installation target".into());
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err("Installation paths must not contain symlinks".into());
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && current == path => {}
            Err(e) => return Err(format!("Installation parent must exist: {e}")),
        }
    }
    if path.exists() {
        return Err(
            "Choose a new directory: existing environments are never modified or wiped".into(),
        );
    }
    let parent = path.parent().ok_or("Missing installation parent")?;
    if !parent.is_dir() {
        return Err("Installation parent must be a directory".into());
    }
    Ok(path.to_owned())
}
/// An existing foreign ComfyUI folder to rebuild in place. Same absolute-path, traversal and
/// symlink rules as `validate_target`; the target itself must exist as a directory containing
/// `ComfyUI/main.py`. While `creating`, folders that already carry a DEAS manifest are rejected:
/// they reopen through the normal owned-environment flow.
fn validate_takeover(request: &Request, creating: bool) -> Result<PathBuf, String> {
    let input = request.storage_path.as_str();
    let path = Path::new(input);
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || input.split(['/', '\\']).any(|s| s == ".." || s == ".")
    {
        return Err("Choose an existing directory without traversal".into());
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err("Takeover paths must not contain symlinks".into());
            }
            Ok(_) => {}
            Err(e) => return Err(format!("Takeover parent must exist: {e}")),
        }
    }
    if !path.is_dir() {
        return Err("Takeover target must be an existing directory".into());
    }
    match std::fs::symlink_metadata(path.join("deas-plan.json")) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err("DEAS manifest must be a regular file".into());
        }
        Ok(_) if creating && !path.join("deas-install.json").exists() => {
            return Err(unfinished_install(
                path,
                &std::fs::read(path.join("deas-plan.json")).unwrap_or_default(),
            ));
        }
        Ok(_) if creating => {
            return Err("This folder is already DEAS-managed; reopen it from Setup instead".into());
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    let comfy = path.join("ComfyUI");
    match std::fs::symlink_metadata(&comfy) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
        Ok(_) => return Err("Takeover target must contain a regular ComfyUI folder".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err("Takeover target must contain a ComfyUI folder".into());
        }
        Err(e) => return Err(e.to_string()),
    }
    if !comfy.join("main.py").is_file() {
        return Err("Takeover target must contain ComfyUI/main.py".into());
    }
    // `checkout` can only move an existing git checkout to the selected version. A copy from a ZIP
    // or portable package would stop it halfway, after the manifests are written: refuse first.
    for repo in GIT_SAFE_REPOS {
        if repo == NODEPACK_FOLDER && !request.wants_nodepack() {
            continue;
        }
        let folder = path.join(repo);
        if std::fs::symlink_metadata(&folder).is_ok() && !folder.join(".git").is_dir() {
            return Err(format!(
                "{repo} in this folder was not installed with git (it has no .git folder), so DEAS cannot update it in place. Nothing was changed. {}",
                if repo == "ComfyUI" {
                    "Choose a new directory for DEAS and set your existing models folder there."
                } else {
                    "Move that node folder somewhere else, then try again: DEAS installs its own copy."
                }
            ));
        }
    }
    Ok(path.to_owned())
}
fn validate_ref(reference: &str) -> Result<(), String> {
    if reference.is_empty()
        || reference.len() > 128
        || reference.starts_with('-')
        || reference.contains("..")
        || !reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_-.".contains(&b))
    {
        return Err("ComfyUI ref must be a branch, tag or commit (for example master); no command options or URLs".into());
    }
    Ok(())
}
/// ComfyUI's own branch: what an update follows unless a fixed version was typed.
const COMFY_REF: &str = "master";
/// A tag (`v0.48.0`) or commit names one version for ever; a branch moves.
fn is_fixed_ref(reference: &str) -> bool {
    let commit =
        (7..=40).contains(&reference.len()) && reference.bytes().all(|b| b.is_ascii_hexdigit());
    let version = reference.strip_prefix('v').unwrap_or(reference);
    let tag = version.contains('.')
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    commit || tag
}
/// `main` and an empty text are the default and are stored as absent, so plain plans stay
/// byte-identical to those of older DEAS versions.
fn nodepack_choice(reference: Option<&str>) -> Result<Option<String>, String> {
    let reference = reference.unwrap_or_default().trim();
    if reference.is_empty() || reference == NODEPACK_REF {
        return Ok(None);
    }
    validate_ref(reference).map_err(|_| {
        "DaSiWa node pack ref must be a branch, tag or full commit (for example main); no command options or URLs".to_string()
    })?;
    Ok(Some(reference.to_owned()))
}
fn is_commit(reference: &str) -> bool {
    reference.len() == 40 && reference.bytes().all(|b| b.is_ascii_hexdigit())
}
/// Git for the environment at `root`: the PC's own, else the copy DEAS put into its runtime folder.
pub(crate) fn git_path(root: Option<&Path>) -> Option<PathBuf> {
    crate::managed_tools::git(root)
}
/// Whether an installer run can fetch Git itself when the PC has none.
const GIT_BOOTSTRAP: bool = cfg!(windows);
fn git_missing() -> String {
    if GIT_BOOTSTRAP {
        "Git is not available; run Upgrade once, DEAS then downloads its own copy".into()
    } else {
        format!(
            "git: Git is not installed. Install your distribution's package (`{}`), then check again",
            crate::managed_tools::package_command("git")
        )
    }
}
impl Engine {
    /// The plan of the currently approved (installed or reopened) environment, if any.
    pub(crate) fn approved_plan(&self) -> Option<Plan> {
        lock(&self.inner)
            .approved
            .as_ref()
            .map(|a| a.plan().clone())
    }
    /// The environment root the maintenance actions (update, documentation
    /// refresh) write to: the open environment when the backend is active,
    /// otherwise the last prepared plan (issue #113).
    pub fn environment_root(&self) -> Result<PathBuf, String> {
        let g = lock(&self.inner);
        let plan = self.maintenance_plan(&g)?;
        Ok(Path::new(&plan.request.storage_path).to_path_buf())
    }
    pub fn shutdown_backend(&self) {
        self.backend.stop();
    }
    pub(crate) fn installation_idle(&self) -> bool {
        lock(&self.inner).status.state != "running"
    }
    pub(crate) fn folders_idle(&self) -> bool {
        self.installation_idle() && !self.backend.active()
    }
    pub(crate) fn stop_for_maintenance(&self) -> bool {
        let active = self.backend.active();
        if active {
            self.backend.stop();
        }
        active
    }
    /// Start only the current checked environment; a failed mutation must never authorize it.
    pub(crate) fn resume_after_maintenance(&self, active: bool, g: &Inner) -> Result<(), String> {
        if active {
            g.approved
                .clone()
                .ok_or_else(|| {
                    "No checked environment remains; repair it before restarting".to_string()
                })
                .and_then(|approved| self.backend.start(approved).map(|_| ()))
                .map_err(|e| {
                    let error = format!("Owned backend could not restart after maintenance: {e}");
                    crate::logs::push(crate::logs::Source::Deas, &format!("ERROR: {error}"));
                    error
                })?;
        }
        Ok(())
    }
    pub(crate) fn backend_start(&self) -> Result<crate::backend::Status, String> {
        let g = lock(&self.inner);
        if g.status.state == "running" {
            return Err("Provisioning is still running".into());
        }
        let approved = g
            .approved
            .clone()
            .ok_or("No successful native installation or verified existing environment is open")?;
        validate_gguf_install(
            approved.plan(),
            Path::new(&approved.plan().request.storage_path),
        )?;
        if let Some(warning) = llama_install_warning(
            approved.plan(),
            Path::new(&approved.plan().request.storage_path),
            cpu_has_avx512(),
        ) {
            crate::logs::push(crate::logs::Source::Deas, &warning);
        }
        self.backend.start(approved)
    }
    /// Read-only snapshot for the GPU selector: every visible NVIDIA GPU (nvidia-smi index order)
    /// plus the card the installed environment is currently pointed at, if any.
    pub fn backend_gpus(&self) -> Result<BackendGpus, String> {
        let gpus = torch_profile::probe_all()?;
        let planned = self
            .approved_plan()
            .filter(|plan| matches!(plan.request.backend, Backend::Nvidia))
            .and_then(|plan| plan.hardware)
            .map(|core| {
                // Selector labels come from the live probe; a planned card that is no longer
                // visible keeps its identity with an unknown (0) frame-buffer size.
                let mut gpu = Gpu::from(core);
                if let Some(visible) = gpus.iter().find(|g| g.uuid == gpu.uuid) {
                    gpu.memory_total_mib = visible.memory_total_mib;
                }
                gpu
            });
        Ok(BackendGpus { planned, gpus })
    }
    /// Point an installed NVIDIA environment at another visible GPU. Guards: nothing is
    /// installing, the backend is stopped, and the target passes the same Torch-profile gate as
    /// the installed profile (a legacy/modern mix needs a new plan). Both manifests are rewritten
    /// atomically with read-before-write checks and the approval is re-captured from disk.
    pub fn backend_set_gpu(&self, uuid: &str) -> Result<torch_profile::Gpu, String> {
        // Probe before taking the Engine lock: nvidia-smi may take up to its 5 s bound and must
        // not stall status/plan calls that share `inner`.
        let gpus = torch_profile::probe_all()?;
        let mut g = lock(&self.inner);
        if g.status.state == "running" {
            return Err("A native installation is already running".into());
        }
        if self.backend.active() {
            return Err("Stop the backend before changing its GPU".into());
        }
        let approved = g
            .approved
            .clone()
            .ok_or("No installed DEAS environment is open")?;
        approved.validate()?;
        let mut plan = approved.plan().clone();
        if !matches!(plan.request.backend, Backend::Nvidia) {
            return Err("GPU selection applies to NVIDIA environments only".into());
        }
        let planned = plan
            .hardware
            .as_ref()
            .ok_or("Planned GPU identity is missing from the installation plan")?;
        if uuid == planned.uuid {
            // No-op selection: report the live card so the selector label keeps its frame-buffer size.
            let mut gpu = Gpu::from(planned.clone());
            if let Some(visible) = gpus.iter().find(|g| g.uuid == uuid) {
                gpu.memory_total_mib = visible.memory_total_mib;
            }
            return Ok(gpu);
        }
        let selected = gpus
            .into_iter()
            .find(|gpu| gpu.uuid == uuid)
            .ok_or_else(|| format!("NVIDIA_GPU: {uuid} is not visible on this host"))?;
        let profile = torch_profile::select(&selected.hardware())?;
        if plan
            .torch
            .as_ref()
            .is_some_and(|current| *current != profile)
        {
            return Err(format!(
                "NVIDIA_GPU: {} needs a different PyTorch profile ({index}); create a new installation plan for it",
                selected.name,
                index = profile.index_url
            ));
        }
        let root = Path::new(&plan.request.storage_path);
        let plan_path = root.join("deas-plan.json");
        let install_path = root.join("deas-install.json");
        let before_plan = crate::backend::read_owned(&plan_path, 1024 * 1024)?;
        let before_install = crate::backend::read_owned(&install_path, 1024 * 1024)?;
        plan.hardware = Some(selected.hardware());
        let new_plan = serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?;
        let mut manifest: serde_json::Value = serde_json::from_slice(&before_install)
            .map_err(|_| "Owned install manifest is invalid".to_string())?;
        manifest["hardware"] = serde_json::to_value(&plan.hardware).map_err(|e| e.to_string())?;
        let new_install = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
        write_owned_atomic(&plan_path, &before_plan, &new_plan)?;
        if let Err(error) = write_owned_atomic(&install_path, &before_install, &new_install) {
            // Best-effort rollback so the two manifests never disagree.
            let _ = std::fs::write(&plan_path, before_plan);
            return Err(error);
        }
        g.approved = Some(crate::backend::Approved::capture(&plan)?);
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!(
                "INFO backend.gpu selected: {} ({})",
                selected.name, selected.uuid
            ),
        );
        Ok(selected)
    }
    /// For the running owned GPU backend at `base`: whether Torch Compile's inductor can use Triton
    /// there. `None` for CPU plans, other endpoints or a stopped backend (no claim either way).
    pub(crate) fn owned_triton(&self, base: &str) -> Option<bool> {
        let status = self.backend.status();
        if status.state != "running"
            || crate::validate_base_url(status.endpoint.as_deref()?).ok()?
                != crate::validate_base_url(base).ok()?
        {
            return None;
        }
        let plan = lock(&self.inner).approved.as_ref()?.plan().clone();
        if matches!(plan.request.backend, Backend::Cpu | Backend::Intel) {
            return None;
        }
        Some(triton_expected(&plan) && triton_installed(Path::new(&plan.request.storage_path)))
    }
    /// For the running owned backend at `base`: whether its installed plan has the NVIDIA GPU that RTX
    /// Video needs. The node pack registers its RTX nodes everywhere, so they prove nothing.
    pub(crate) fn owned_rtx(&self, base: &str) -> Option<bool> {
        let status = self.backend.status();
        if status.state != "running"
            || crate::validate_base_url(status.endpoint.as_deref()?).ok()?
                != crate::validate_base_url(base).ok()?
        {
            return None;
        }
        Some(crate::jobs_video_post::rtx_hardware_ready(Some(
            &self.approved_plan()?.request.backend,
        )))
    }
    /// For the running owned backend at `base`: whether its own saved startup selects an attention
    /// kernel Torch Dynamo cannot trace, which makes Torch Compile's `inductor` unusable even when
    /// Triton is installed. Only a claim for that exact endpoint; false means "no claim".
    pub(crate) fn owned_compile_unsafe_attention(&self, base: &str) -> bool {
        let status = self.backend.status();
        if status.state != "running"
            || crate::validate_base_url(status.endpoint.as_deref().unwrap_or_default()).ok()
                != crate::validate_base_url(base).ok()
        {
            return false;
        }
        let guard = lock(&self.inner);
        let Some(approved) = guard.approved.as_ref() else {
            return false;
        };
        let plan = approved.plan();
        crate::startup::compile_unsafe_attention(
            Path::new(plan.request.storage_path.as_str()),
            Some(plan),
        )
        .is_some()
    }
    /// Read-only dependency check for the owned backend; lists every check, launches nothing.
    pub(crate) fn backend_test(&self) -> Vec<crate::backend::DependencyCheck> {
        let g = lock(&self.inner);
        let root = g
            .approved
            .as_ref()
            .map(|a| Path::new(a.plan().request.storage_path.as_str()));
        [
            ("environment", root.is_some()),
            (
                "python",
                root.is_some_and(|r| r.join(VENV_PYTHON).is_file()),
            ),
            (
                "comfyui",
                root.is_some_and(|r| r.join("ComfyUI/main.py").is_file()),
            ),
            (
                "nodes",
                root.is_some_and(|r| r.join("ComfyUI/custom_nodes/ComfyUI-DaSiWa-Nodes").is_dir()),
            ),
            ("api", self.backend.status().state == "running"),
        ]
        .into_iter()
        .map(|(id, ok)| crate::backend::DependencyCheck { id, ok })
        .collect()
    }
    /// A webview refresh restores the saved environment while the owned backend is still running.
    /// Re-opening the environment that is already open changes nothing, so it is not an error.
    fn already_open(g: &Inner, root: &Path) -> bool {
        g.status.state != "running"
            && g.approved.as_ref().is_some_and(|open| {
                dunce::canonicalize(&open.plan().request.storage_path)
                    .is_ok_and(|open| open == root)
            })
    }
    fn open_existing(&self, id: &str, confirmed: bool) -> Result<Status, String> {
        if !confirmed {
            return Err("Explicit existing environment approval is required".into());
        }
        let mut g = lock(&self.inner);
        if self.backend.active() && g.reopen.as_ref().is_some_and(|(token, _)| token == id) {
            let root = g
                .reopen
                .as_ref()
                .map(|(_, a)| a.plan().request.storage_path.clone());
            if root
                .is_some_and(|r| dunce::canonicalize(&r).is_ok_and(|r| Self::already_open(&g, &r)))
            {
                // Webview refresh: the environment and its running backend stay exactly as they are.
                g.reopen = None;
                return Ok(g.status.clone());
            }
        }
        if g.status.state == "running" || self.backend.active() {
            return Err("Wait for installation and stop only the owned backend before changing environments; no service was stopped".into());
        }
        if let Some((_, plan)) = g.reopen_remote.take_if(|(token, _)| token == id) {
            let remote = plan.request.remote.clone().ok_or("The pairing is incomplete")?;
            // Opening asks nothing of the other machine: it may be off now.
            crate::split_tunnel::open(&remote.url, remote.token.as_deref())?;
            g.approved = None;
            g.remote = Some(plan);
            g.status = Status {
                state: "succeeded".into(),
                logs: vec![format!("Generation runs on the compute machine at {}", remote.url)],
                ..Status::default()
            };
            crate::forget_object_info(None);
            return Ok(g.status.clone());
        }
        if !g.reopen.as_ref().is_some_and(|(token, _)| token == id) {
            return Err(
                "Existing environment preview is missing or stale; choose the folder again".into(),
            );
        }
        let (_, approved) = g.reopen.take().unwrap();
        approved.validate()?;
        validate_gguf_install(
            approved.plan(),
            Path::new(&approved.plan().request.storage_path),
        )?;
        crate::managed_tools::use_environment(Path::new(&approved.plan().request.storage_path));
        g.approved = Some(approved);
        g.remote = None;
        crate::split_tunnel::close();
        crate::split_models::forget();
        g.status = Status { state: "succeeded".into(), step_id: None, logs: vec!["Existing DEAS environment opened. No installation, downloads or backend start performed.".into()], error: None };
        // The opened environment can expose a different node set than the one before it.
        crate::forget_object_info(None);
        Ok(g.status.clone())
    }
    /// Turn a confirmed outdated-pin preview into the repair plan an ordinary update consumes.
    /// Returns whether its venv has to be built again.
    fn arm_pin_repair(&self, id: &str, confirmed: bool) -> Result<bool, String> {
        if !confirmed {
            return Err("Explicit confirmation is required".into());
        }
        let mut g = lock(&self.inner);
        if g.status.state == "running" || self.backend.active() {
            return Err("Wait for installation and stop only the owned backend before updating; no service was stopped".into());
        }
        if !g.pin_repair.as_ref().is_some_and(|(token, _)| token == id) {
            return Err(
                "Environment update preview is missing or stale; choose the folder again".into(),
            );
        }
        let (_, plan) = g.pin_repair.take().unwrap();
        let root = Path::new(&plan.request.storage_path);
        let rebuild = !root.join(VENV_PYTHON).is_file()
            || progress::read(root).is_some_and(|last| last.venv_suspect());
        g.approved = None;
        g.repair = Some(plan);
        Ok(rebuild)
    }
    fn existing_plan(&self, input: &str) -> Result<Plan, String> {
        let path = Path::new(input);
        if !path.is_absolute() || input.split(['/', '\\']).any(|s| s == ".." || s == ".") {
            return Err("Existing environment needs an absolute path without traversal".into());
        }
        let root = dunce::canonicalize(path)
            .map_err(|e| format!("Existing environment is unavailable: {e}"))?;
        let bytes = crate::backend::read_owned(&root.join("deas-plan.json"), 1024 * 1024)
            .map_err(|_| "This folder is not a complete DEAS environment; choose a new directory or a completed DEAS installation".to_string())?;
        // provision() writes the plan first and the install manifest last: plan alone = an interrupted install.
        if !root.join("deas-install.json").exists() {
            return Err(unfinished_install(&root, &bytes));
        }
        let interrupted = progress::read(&root);
        let mut plan: Plan = serde_json::from_slice(&bytes)
            .map_err(|_| "Existing DEAS plan is invalid".to_string())?;
        let persisted_root = dunce::canonicalize(&plan.request.storage_path)
            .map_err(|e| format!("Recorded environment location is unavailable: {e}"))?;
        if persisted_root != root
            || plan.reopen_id.is_some()
            || uuid::Uuid::parse_str(&plan.id).is_err()
            || !plan.can_execute
            || !plan.unsupported_options.is_empty()
            || !executable_backend(&plan.request.backend)
            || plan.request.features.iter().any(|id| {
                !["installer", "director", "forge", "refmods", "continuity"].contains(&id.as_str())
            })
            || plan.request.options.sage
            || plan.request.options.radial
            || plan.request.options.flash
        {
            return Err(
                "Existing DEAS environment is incompatible or its recorded location changed".into(),
            );
        }
        if plan.request.remote.is_some() {
            let id = uuid::Uuid::new_v4().to_string();
            let mut g = lock(&self.inner);
            if g.status.state == "running" || self.backend.active() {
                return Err(
                    "An owned installation/backend is active; no environment was changed".into(),
                );
            }
            g.reopen = None;
            let mut shown = plan.clone();
            g.reopen_remote = Some((id.clone(), plan));
            // The interface does not need the code again.
            if let Some(remote) = shown.request.remote.as_mut() {
                remote.token = None;
            }
            shown.id = id.clone();
            shown.reopen_id = Some(id);
            shown.steps.clear();
            return Ok(shown);
        }
        validate_ref(&plan.request.comfy_ref)?;
        nodepack_choice(plan.request.nodepack_ref.as_deref())?;
        let checked = validate_gguf_install(&plan, &root)
            .and_then(|()| crate::backend::Approved::capture(&plan));
        let approved = match checked {
            Ok(approved) => approved,
            // An older DEAS installed other pack revisions, or an update stopped half-way: offer the
            // explicit update instead of a dead end. Nothing is opened, started or changed until the
            // user confirms it.
            Err(error) if pin_outdated(&error) || interrupted.is_some() => {
                let id = uuid::Uuid::new_v4().to_string();
                let mut g = lock(&self.inner);
                if g.status.state == "running" || self.backend.active() {
                    return Err(
                        "An owned installation/backend is active; no environment was changed"
                            .into(),
                    );
                }
                g.reopen = None;
                g.pin_repair = Some((id.clone(), plan.clone()));
                plan.id = id.clone();
                plan.repair = Some(Repair { id, reason: error });
                plan.steps.clear();
                plan.interrupted = interrupted.map(Into::into);
                plan.warnings = vec!["Existing DEAS installation with outdated node-pack revisions or an unfinished update: it is not opened. Update environment fetches the pinned packs and keeps models, inputs and outputs; nothing changes before you confirm.".into()];
                return Ok(plan);
            }
            Err(error) => return Err(error),
        };
        let id = uuid::Uuid::new_v4().to_string();
        let mut g = lock(&self.inner);
        let root = Path::new(&plan.request.storage_path).to_path_buf();
        let refresh = self.backend.active() && Self::already_open(&g, &root);
        if !refresh && (g.status.state == "running" || self.backend.active()) {
            return Err(
                "An owned installation/backend is active; no environment was changed".into(),
            );
        }
        g.reopen = Some((id.clone(), approved));
        plan.id = id.clone();
        plan.reopen_id = Some(id);
        plan.interrupted = interrupted.map(Into::into);
        plan.steps.clear();
        plan.warnings = vec!["Existing DEAS installation: opening does not reinstall, update or remove files. Backend start remains a separate explicit action; generation readiness is not verified.".into()];
        Ok(plan)
    }
    #[cfg(test)]
    fn plan(&self, request: Request) -> Result<Plan, String> {
        self.plan_for(request, None)
    }
    /// `unfinished`: plan the continuation or clean restart of a stopped install in its folder.
    fn plan_for(
        &self,
        mut request: Request,
        unfinished: Option<Unfinished>,
    ) -> Result<Plan, String> {
        // Split deployment (PLAN B-17a): the interface machine records the remote endpoint and
        // pairs with it; no local ComfyUI is installed here.
        if let Some(remote) = request.remote.clone() {
            let url = remote.url.trim().trim_end_matches('/').to_owned();
            if !url.starts_with("http://") || url.contains('@') {
                return Err("The address of the other machine must start with http:// and hold no password".into());
            }
            validate_target(&request.storage_path)?;
            let token = remote
                .token
                .as_deref()
                .map(crate::split::typed_code)
                .filter(|t| !t.is_empty());
            // Models lie on the other machine; a folder of this one would only be mixed up with them.
            if let Some(folders) = request.folders.as_mut() {
                folders.models = None;
                folders.extra_models.clear();
                folders.listen = None;
                folders.pair_token = None;
            }
            request.remote = Some(Remote {
                url: url.clone(),
                token,
            });
            let plan = Plan {
                interrupted: None,
                unfinished: None,
                space: None,
                gguf_ref: None,
                preview_ref: None,
                reopen_id: None,
                repair: None,
                id: uuid::Uuid::new_v4().to_string(),
                request,
                steps: vec![Step {
                    id: "pairing".into(),
                    label_key: "installer.chain.pairing".into(),
                    detail: format!(
                        "Check the compute machine at {url}: required nodes and pairing token"
                    ),
                }],
                warnings: vec![format!(
                    "Generation runs on the compute machine at {url}; this machine keeps the interface, settings, uploads and library only."
                )],
                can_execute: true,
                unsupported_options: vec![],
                hardware: None,
                torch: None,
            };
            let mut g = lock(&self.inner);
            if g.plans.len() >= 64 {
                return Err("Plan limit reached; restart app to discard old plans".into());
            }
            g.plans.insert(plan.id.clone(), plan.clone());
            return Ok(plan);
        }
        if unfinished.is_some() {
            validate_unfinished(&request)?;
        } else if request.takeover {
            validate_takeover(&request, true)?;
        } else if Path::new(&request.storage_path).exists() {
            return self.existing_plan(&request.storage_path);
        } else {
            validate_target(&request.storage_path)?;
        }
        validate_ref(&request.comfy_ref)?;
        request.nodepack_ref = nodepack_choice(request.nodepack_ref.as_deref())?;
        if let Some(folders) = &request.folders {
            crate::settings::validate(folders)?;
        }
        // Director is one selected package: its companion capabilities are included,
        // not independently optional. Persist the complete request before consent.
        if request.features.iter().any(|feature| feature == "director") {
            for included in ["forge", "refmods", "continuity"] {
                if !request.features.iter().any(|feature| feature == included) {
                    request.features.push(included.into());
                }
            }
        }
        let mut unsupported = vec![];
        let mut hardware = None;
        let mut torch = None;
        let mut warnings = vec!["New environment only. Downloads Python, selected pinned Torch and selected source dependencies; may require several GB. No models, launch, API readiness or generation verification. Failed/cancelled partial directories are retained, never wiped.".into(),format!("ComfyUI branches/tags and selected nodepack {} are fetched at execution time; final Git revisions are recorded. Dependency installation executes upstream package build code inside the managed environment.", request.nodepack_ref())];
        match unfinished {
            Some(Unfinished::Resume) => warnings.push("Continues the unfinished installation in this folder: downloads and checkouts that can be checked are kept, everything else is made again.".into()),
            Some(Unfinished::Clean) => warnings.push("Starts the unfinished installation over: DEAS deletes the Python environment, runtime and download cache it made in this folder. Models, inputs, outputs and your own files stay.".into()),
            None => {}
        }
        match request.backend {
            Backend::Cpu => {
                // Upstream publishes no win_arm64 CPU torchaudio wheel, so the CPU
                // baseline cannot be provisioned there; NVIDIA is the only ARM64 path.
                if cfg!(all(windows, target_arch = "aarch64")) {
                    unsupported.push("backend:Cpu (upstream PyTorch publishes no win_arm64 CPU torchaudio wheel; use NVIDIA backend on Windows ARM64)".into());
                } else {
                    torch = Some(torch_profile::cpu());
                }
            }
            Backend::Nvidia => match torch_profile::probe_all() {
                Ok(gpus) if gpus.len() == 1 => {
                    let found = gpus.into_iter().next().unwrap();
                    match torch_profile::select(&found.hardware()) {
                        Ok(selected) => torch = Some(selected),
                        Err(error) => unsupported.push(error),
                    }
                    hardware = Some(found.hardware());
                }
                Ok(gpus) => match torch_profile::pick(&gpus) {
                    Ok(found) => {
                        warnings.push(format!(
                            "Multiple NVIDIA GPUs detected; {} selected by default — change the selection in the Backend tab",
                            found.name
                        ));
                        // pick() only returns a GPU that already passed select().
                        match torch_profile::select(&found.hardware()) {
                            Ok(selected) => torch = Some(selected),
                            Err(error) => unsupported.push(error),
                        }
                        hardware = Some(found.hardware());
                    }
                    Err(error) => unsupported.push(error),
                },
                Err(error) => unsupported.push(error),
            },
            // Linux discovers through lspci/amdgpu, Windows x86_64 through DXGI (docs/PLAN.md B-02, B-10).
            Backend::Amd => {
                if cfg!(all(windows, target_arch = "aarch64")) {
                    unsupported.push(
                        "backend:Amd (AMD publishes no win_arm64 ROCm wheels; use NVIDIA backend on Windows ARM64)"
                            .into(),
                    );
                } else {
                    match crate::amd::probe_amd() {
                        Ok(found) => {
                            hardware = Some(found.hardware());
                            torch = Some(torch_profile::amd(&found.compute_capability));
                        }
                        Err(error) => unsupported.push(error),
                    }
                }
            }
            Backend::Intel => unsupported.push(
                "backend:Intel (no verified Intel path; the reference installer has none either — see docs/PLAN.md 4.8)".into(),
            ),
        }
        if !((cfg!(target_os = "linux") && cfg!(target_arch = "x86_64"))
            || (cfg!(windows) && cfg!(any(target_arch = "x86_64", target_arch = "aarch64"))))
        {
            unsupported.push(
                "platform: only Linux/Windows x86_64 (CPU/NVIDIA/AMD) and Windows ARM64 (NVIDIA) are supported".into(),
            );
        }
        for (name, selected) in [
            ("sage", request.options.sage),
            ("radial", request.options.radial),
            ("flash", request.options.flash),
        ] {
            if selected {
                unsupported.push(name.into());
            }
        }
        for feature in &request.features {
            if !["installer", "director", "forge", "refmods", "continuity"]
                .contains(&feature.as_str())
            {
                unsupported.push(format!("feature:{feature}"));
            }
        }
        let bootstrap_git =
            git_path(Some(Path::new(&request.storage_path))).is_none() && GIT_BOOTSTRAP;
        if bootstrap_git {
            warnings.push(format!("Git is not installed on this PC. DEAS downloads its own copy ({}, about 40 MB, checksum verified) into this environment and uses it only for its own checkouts; PATH and the system stay unchanged.", crate::managed_tools::GIT.version));
        } else if git_path(Some(Path::new(&request.storage_path))).is_none() {
            unsupported.push(git_missing());
        }
        if request.wants_nodepack() {
            warnings.push("Selected DaSiWa features select the shared nodepack only; model recipes, weights, workflows and feature readiness are not provisioned.".into());
        }
        let mut steps = vec![];
        if bootstrap_git {
            steps.push(git_step());
        }
        let takeover = request.takeover;
        if takeover {
            warnings.push("Existing folder is not DEAS-managed. DEAS will delete and rebuild its venv and runtime, fetch the selected ComfyUI ref and node packs, and write DEAS manifests that mark the folder as DEAS-managed. Models, inputs, outputs and untracked files are never deleted.".into());
        }
        let comfy_detail = if takeover {
            "Fetch requested ComfyUI ref into target/ComfyUI; tracked files reset, untracked files kept"
        } else {
            "Fetch requested ComfyUI ref into new target/ComfyUI"
        };
        let venv_detail = if takeover {
            "Delete the existing target/venv and create a fresh isolated venv"
        } else {
            "Create isolated target/venv"
        };
        let torch_detail = torch.as_ref().map_or_else(
            || "Torch profile unresolved; plan blocked".to_owned(),
            |profile| {
                format!(
                    "Install {} from {}",
                    profile.packages.join(" / "),
                    profile.index_url
                )
            },
        );
        let uv_detail = format!(
            "Download official uv {UV_VERSION} archive and verify embedded SHA-256 before extracting executable"
        );
        for (id, detail) in [
            ("uv", uv_detail.as_str()),
            (
                "python",
                "Install managed Python 3.12 under target/runtime; no system Python or PATH changes",
            ),
            ("comfy", comfy_detail),
            ("venv", venv_detail),
            ("torch", torch_detail.as_str()),
            (
                "requirements",
                "Install ComfyUI requirements with Torch constraints",
            ),
        ] {
            steps.push(Step {
                id: id.into(),
                label_key: format!("installer.steps.{id}"),
                detail: detail.into(),
            });
        }
        if request.options.ffmpeg {
            steps.push(Step{id:"ffmpeg".into(),label_key:"installer.steps.ffmpeg".into(),detail:if cfg!(windows){format!("Download {} (ffmpeg and ffprobe), verify its SHA-256 and unpack it into target/runtime",crate::managed_tools::FFMPEG.version)}else{"Install imageio-ffmpeg; copy its static FFmpeg binary into the managed venv bin".into()}});
        }
        steps.push(Step {
            id: "gguf".into(),
            label_key: "installer.steps.nodes".into(),
            detail: format!("Fetch ComfyUI-GGUF at {GGUF_REVISION}; install required GGUF loader dependencies in managed venv (no models or LoRAs)"),
        });
        steps.push(preview_step());
        if request.wants_nodepack() {
            steps.push(Step {
                id: "nodes".into(),
                label_key: "installer.steps.nodes".into(),
                detail: nodepack_detail(&request),
            });
        }
        steps.push(Step{id:"verify".into(),label_key:"installer.steps.verify".into(),detail:"Import exact Torch trio, confirm CPU tensors and initialize actual ComfyUI core/selected nodes without a listener; record manifest (not generation readiness)".into()});
        if let Some(selected) = &torch {
            if let Some(step) = steps.iter_mut().find(|s| s.id == "torch") {
                step.detail = format!(
                    "Install {} from {}",
                    selected.packages.join(" / "),
                    selected.index_url
                );
                let windows_nvidia = cfg!(windows) && matches!(request.backend, Backend::Nvidia);
                // Mirrors triton_package: the Windows Triton pin covers every CUDA 13.x
                // profile whose Torch version has published triton-windows wheels.
                if windows_nvidia
                    && selected
                        .cuda
                        .as_deref()
                        .is_some_and(|cuda| cuda.starts_with("13."))
                    && (selected.packages[0].starts_with("torch==2.14.")
                        || selected.packages[0].starts_with("torch==2.15."))
                {
                    step.detail += &format!(", plus {WINDOWS_TRITON} from PyPI");
                }
            }
        }
        if matches!(request.backend, Backend::Nvidia) {
            warnings.push("NVIDIA preflight is read-only and bounded to 5 seconds; on multi-GPU hosts the highest-capability card is selected by default (change it in the Backend tab). CUDA 13 requires driver >=580; Pascal uses CUDA 12.1. No CUDA toolkit or attention extensions are installed.".into());
            steps.last_mut().unwrap().detail = "Verify exact framework trio, CUDA metadata, planned GPU identity and synchronized CUDA matrix multiplication; initialize actual ComfyUI core/selected nodes without a listener (not generation readiness)".into();
        }
        let space = space::check(
            Path::new(&request.storage_path),
            space::Work::Install,
            &request.backend,
        );
        let fits = space
            .as_ref()
            .is_none_or(|s| s.level != space::Level::Short);
        let plan = Plan {
            interrupted: None,
            unfinished,
            space,
            gguf_ref: Some(GGUF_REVISION.into()),
            preview_ref: Some(KJNODES_REVISION.into()),
            reopen_id: None,
            repair: None,
            id: uuid::Uuid::new_v4().to_string(),
            request,
            steps,
            warnings,
            can_execute: unsupported.is_empty() && fits,
            unsupported_options: unsupported,
            hardware,
            torch,
        };
        let mut g = lock(&self.inner);
        if g.plans.len() >= 64 {
            return Err("Plan limit reached; restart app to discard old plans".into());
        }
        g.plans.insert(plan.id.clone(), plan.clone());
        Ok(plan)
    }
    /// Split deployment (PLAN B-17a/b): pairing check against the compute machine, then record.
    fn pair_checked(plan: &Plan, remote: &Remote) -> Result<(), String> {
        let base = reqwest::Url::parse(&remote.url).map_err(|e| e.to_string())?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let get = |path: &str, token: Option<&str>| {
            let client = client.clone();
            let base = base.clone();
            let path = path.to_owned();
            let token = token.map(str::to_owned);
            runtime.block_on(async move {
                let url = base
                    .join(&crate::api_path(&path))
                    .map_err(|e| e.to_string())?;
                let mut req = client.get(url);
                if let Some(token) = token.as_deref() {
                    req = req.header("X-DEAS-Token", token);
                }
                let reply = req.send().await.map_err(|e| e.without_url().to_string())?;
                let status = reply.status();
                let body = reply.json::<serde_json::Value>().await.ok();
                Ok::<_, String>((status, body))
            })
        };
        let (nodes_status, nodes) = get("object_info", remote.token.as_deref())?;
        if !nodes_status.is_success() {
            return Err(format!(
                "Compute machine answered {nodes_status} for object_info"
            ));
        }
        let nodes = nodes.ok_or("object_info returned no JSON")?;
        let (stats_status, stats) = get("system_stats", remote.token.as_deref())?;
        if !stats_status.is_success() {
            return Err(format!(
                "Compute machine answered {stats_status} for system_stats"
            ));
        }
        let stats = stats.ok_or("system_stats returned no JSON")?;
        let snapshot = crate::parse_snapshot(&base, &nodes, &stats, None)?;
        if !snapshot.missing_required_nodes.is_empty() {
            return Err(format!(
                "Compute machine is missing required nodes: {}",
                snapshot.missing_required_nodes.join(", ")
            ));
        }
        // A code must be enforced by the compute machine. Through an SSH tunnel it looks local there and needs none.
        let tunnelled = base
            .host_str()
            .is_some_and(|h| ["127.0.0.1", "localhost", "[::1]"].contains(&h));
        if remote.token.is_some() && !tunnelled {
            let (bare, _) = get("system_stats", None)?;
            if bare != reqwest::StatusCode::UNAUTHORIZED {
                return Err("Compute machine does not enforce the pairing token".into());
            }
        }
        // Record the pairing: plan and manifest in this machine's own folder, with the places for uploads and results.
        let root = Path::new(&plan.request.storage_path);
        for folder in ["ComfyUI/input", "ComfyUI/output/raw", "ComfyUI/models"] {
            std::fs::create_dir_all(root.join(folder)).map_err(|e| e.to_string())?;
        }
        if let Some(folders) = &plan.request.folders {
            crate::settings::write(root, folders.clone())?;
        }
        // Both hold the pairing code.
        write_owned_file(
            &root.join("deas-plan.json"),
            &serde_json::to_vec_pretty(&plan).map_err(|e| e.to_string())?,
        )?;
        write_owned_file(
            &root.join("deas-install.json"),
            &serde_json::to_vec_pretty(&serde_json::json!({"planId":plan.id,"remote":remote}))
                .map_err(|e| e.to_string())?,
        )
    }
    /// Checks and records the pairing, then opens it; the status tells the result.
    fn pair(&self, plan: Plan, remote: Remote) {
        let result = Self::pair_checked(&plan, &remote)
            .and_then(|()| crate::split_tunnel::open(&remote.url, remote.token.as_deref()));
        let mut g = lock(&self.inner);
        g.status.step_id = Some("pairing".into());
        match result {
            Ok(_) => {
                g.approved = None;
                g.remote = Some(plan);
                g.status.state = "succeeded".into();
                g.status.logs = vec![format!("Paired with compute machine at {}", remote.url)];
                log_remote(&format!("INFO install.remote paired: {}", remote.url));
            }
            Err(error) => {
                log_remote(&format!("ERROR install.remote pairing failed: {error}"));
                g.status.state = "failed".into();
                g.status.error = Some(error);
            }
        }
    }
    fn start(&self, id: &str, confirmed: bool) -> Result<Status, String> {
        if !confirmed {
            return Err("Explicit confirmation is required".into());
        }
        let mut g = lock(&self.inner);
        if g.status.state == "running" {
            return Err("A native installation is already running".into());
        }
        if self.backend.active() {
            return Err("Stop the owned backend before starting a new provision".into());
        }
        let mut plan = g
            .plans
            .get(id)
            .ok_or("Unknown or already consumed plan ID")?
            .clone();
        if !plan.can_execute {
            return Err("Plan contains unsupported selections or prerequisites".into());
        }
        // Split deployment (PLAN B-17a/b): pairing check and record, no local provision.
        if let Some(remote) = plan.request.remote.clone() {
            // The folder must still be free; the plan may be old.
            validate_target(&plan.request.storage_path)?;
            g.plans.remove(id);
            g.status = Status {
                state: "running".into(),
                step_id: Some("pairing".into()),
                ..Status::default()
            };
            let (engine, status) = (self.clone(), g.status.clone());
            // Two requests over the network: never on the thread of the window.
            std::thread::spawn(move || engine.pair(plan, remote));
            return Ok(status);
        }
        // Preview-only facts are not part of the recorded plan.
        let unfinished = plan.unfinished.take();
        plan.space = None;
        let root = Path::new(&plan.request.storage_path);
        if unfinished.is_some() {
            validate_unfinished(&plan.request)?;
        } else if plan.request.takeover {
            validate_takeover(&plan.request, false)?;
        } else {
            validate_target(&plan.request.storage_path)?;
        }
        space::refuse(space::check(
            root,
            space::Work::Install,
            &plan.request.backend,
        ))?;
        let git = git_path(Some(root));
        if git.is_none() && !GIT_BOOTSTRAP {
            return Err(git_missing());
        }
        g.plans.remove(id);
        g.approved = None;
        g.remote = None;
        crate::split_tunnel::close();
        crate::split_models::forget();
        g.cancel = Arc::new(AtomicBool::new(false));
        g.status = Status {
            state: "running".into(),
            ..Status::default()
        };
        launch(
            self.clone(),
            g.cancel.clone(),
            plan,
            git,
            Task::Install(unfinished),
            None,
        );
        Ok(g.status.clone())
    }
    // Windows locks the running manifest exclusively; mutation revalidates after owned shutdown.
    fn maintenance_plan(&self, g: &Inner) -> Result<Plan, String> {
        if self.backend.active() {
            g.approved
                .as_ref()
                .map(|approved| approved.plan().clone())
                .ok_or_else(|| "No checked owned environment is open".into())
        } else {
            current_plan(g)
        }
    }
    /// Read-only: the newer Torch profile this build would install for the open environment.
    fn torch_check(&self) -> Result<TorchUpdate, String> {
        let plan = self.maintenance_plan(&lock(&self.inner))?;
        let from = plan.torch.as_ref().ok_or("Missing planned Torch profile")?;
        let (to, blocked) = match torch_target(&plan) {
            Err(error) => (None, Some(error)),
            Ok(None) => (None, None),
            Ok(Some((torch, _))) => (Some(torch.packages.to_vec()), foreign_nodes(&plan)),
        };
        Ok(TorchUpdate {
            from: from.packages.to_vec(),
            to,
            blocked,
        })
    }
    /// Read-only: what a step back from the last ComfyUI update would restore.
    fn previous_check(&self) -> Result<Option<previous::Previous>, String> {
        let plan = self.maintenance_plan(&lock(&self.inner))?;
        let root = Path::new(&plan.request.storage_path);
        let git = git_path(Some(root)).ok_or_else(git_missing)?;
        Ok(previous::find(&git, root))
    }
    /// The open pairing: the compute machine's address, and where this machine reaches it. Never the code.
    fn remote_endpoint(&self) -> Option<RemoteEndpoint> {
        let remote = lock(&self.inner).remote.as_ref()?.request.remote.clone()?;
        let endpoint = crate::split_tunnel::open(&remote.url, remote.token.as_deref()).ok()?;
        Some(RemoteEndpoint {
            url: remote.url,
            endpoint,
        })
    }
    /// The paired machine's tunnel and the folder here that mirrors its models.
    pub(crate) fn remote_models(&self) -> Option<(String, PathBuf)> {
        let endpoint = self.remote_endpoint()?.endpoint;
        let g = lock(&self.inner);
        let root = Path::new(&g.remote.as_ref()?.request.storage_path).join("ComfyUI/models");
        Some((endpoint, root))
    }
    /// Read-only facts about the open environment; without one only the PC's tools.
    fn info(&self) -> EnvironmentInfo {
        // Status and manifests only; never waits for a run.
        let plan = self.maintenance_plan(&lock(&self.inner)).ok();
        let root = plan
            .as_ref()
            .map(|plan| PathBuf::from(&plan.request.storage_path));
        let idle = self.installation_idle();
        let nodepack = plan.as_ref().zip(root.as_ref()).and_then(|(plan, root)| {
            let manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(root.join("deas-install.json")).ok()?)
                    .ok()?;
            Some(NodepackInfo {
                reference: plan.request.nodepack_ref().into(),
                revision: manifest["nodepackRevision"].as_str()?.into(),
            })
        });
        let space = plan.as_ref().zip(root.as_ref()).and_then(|(plan, root)| {
            let check = |work| space::check(root, work, &plan.request.backend);
            Some(UpdateSpace {
                comfy: check(space::Work::Update)?,
                torch: check(space::Work::Torch)?,
                reinstall: check(space::Work::Reinstall)?,
            })
        });
        let info = EnvironmentInfo {
            nodepack,
            comfy_pin: plan
                .as_ref()
                .map(|plan| plan.request.comfy_ref.clone())
                .filter(|reference| is_fixed_ref(reference)),
            tools: crate::managed_tools::status(root.as_deref()),
            interrupted: root
                .as_deref()
                .filter(|_| idle)
                .and_then(progress::read)
                .map(Into::into),
            space,
            remote: self.remote_endpoint(),
        };
        info
    }
    /// Download DEAS's pinned copy of `git` or `ffmpeg` into the open environment (Windows).
    fn install_tool(&self, id: &str, confirmed: bool) -> Result<Status, String> {
        if !confirmed {
            return Err("Explicit confirmation is required".into());
        }
        let tool = crate::managed_tools::pinned(id).ok_or("Unknown tool")?;
        if !cfg!(windows) {
            return Err(format!(
                "Install the package of your distribution: {}",
                crate::managed_tools::package_command(id)
            ));
        }
        let mut g = lock(&self.inner);
        if g.status.state == "running" {
            return Err("A native installation is already running".into());
        }
        let root = PathBuf::from(self.maintenance_plan(&g)?.request.storage_path);
        g.cancel = Arc::new(AtomicBool::new(false));
        g.status = Status {
            state: "running".into(),
            step_id: Some(tool.id.into()),
            ..Status::default()
        };
        let (inner, cancel) = (self.inner.clone(), g.cancel.clone());
        tauri::async_runtime::spawn(async move {
            let result = fetch_tool(tool, &root, &inner, &cancel).await;
            finish_status(&mut lock(&inner), &cancel, result.err());
        });
        Ok(g.status.clone())
    }
    #[cfg(test)]
    fn update(
        &self,
        reinstall: bool,
        confirmed: bool,
        scope: UpdateScope,
    ) -> Result<Status, String> {
        self.update_to(reinstall, confirmed, scope, None, false)
    }
    /// Update (`reinstall=false`) or rebuild the venv of (`reinstall=true`) the open environment.
    /// `nodepack` changes the recorded DaSiWa node-pack ref; `None` keeps it. `comfy_latest` lets go
    /// of a fixed ComfyUI version; without it the environment stays on the one it was installed with.
    fn update_to(
        &self,
        mut reinstall: bool,
        confirmed: bool,
        scope: UpdateScope,
        nodepack: Option<&str>,
        comfy_latest: bool,
    ) -> Result<Status, String> {
        if !confirmed {
            return Err("Explicit confirmation is required".into());
        }
        let mut g = lock(&self.inner);
        if g.status.state == "running" {
            return Err("A native installation is already running".into());
        }
        let mut plan = self.maintenance_plan(&g)?;
        let original = plan.clone();
        let root = PathBuf::from(&plan.request.storage_path);
        let git = git_path(Some(&root));
        if git.is_none() && !GIT_BOOTSTRAP {
            return Err(git_missing());
        }
        if let Some(nodepack) = nodepack {
            if matches!(scope, UpdateScope::Torch | UpdateScope::Previous) {
                return Err("The node pack can only be changed with a ComfyUI update".into());
            }
            set_nodepack_ref(&mut plan, nodepack_choice(Some(nodepack))?);
        }
        if comfy_latest {
            if reinstall || scope != UpdateScope::Comfy {
                return Err("The ComfyUI version can only be changed with a ComfyUI update".into());
            }
            plan.request.comfy_ref = COMFY_REF.into();
        }
        // Decided before the backend stops; the dialog's earlier answer is not trusted.
        let back = if scope == UpdateScope::Previous {
            if reinstall {
                return Err("Going back cannot be combined with reinstallation".into());
            }
            Some(
                previous::find(git.as_deref().ok_or_else(git_missing)?, &root)
                    .ok_or("No earlier ComfyUI version of this environment is known")?,
            )
        } else {
            None
        };
        if scope == UpdateScope::Torch {
            if reinstall {
                return Err("A PyTorch update cannot be combined with reinstallation".into());
            }
            // Re-check the gates at execution time; the dialog's earlier answer is not trusted.
            let (torch, hardware) = torch_target(&plan)?
                .ok_or("No newer PyTorch profile is known for this environment")?;
            if let Some(reason) = foreign_nodes(&plan) {
                return Err(reason);
            }
            plan.torch = Some(torch);
            if let Some(hardware) = hardware {
                plan.hardware = Some(hardware.hardware());
            }
        } else {
            enable_gguf_upgrade(&mut plan);
            enable_preview_upgrade(&mut plan);
            if let Some(recorded) = &plan.hardware {
                let probed = match plan.request.backend {
                    Backend::Amd => crate::amd::probe_amd()?,
                    _ => probe_planned(&plan)?,
                };
                let swapped = (probed.uuid != recorded.uuid).then(|| {
                    format!(
                        "{} ({}) -> {} ({})",
                        recorded.name, recorded.uuid, probed.name, probed.uuid
                    )
                });
                plan.hardware = Some(refreshed_hardware(
                    recorded,
                    probed,
                    &plan.request.backend,
                    plan.torch.as_ref(),
                )?);
                if let Some(swapped) = swapped {
                    crate::logs::push(
                        crate::logs::Source::Deas,
                        &format!("INFO backend.gpu replaced: {swapped}; recorded by this reinstall/upgrade"),
                    );
                }
            }
        }
        space::refuse(space::check(
            &root,
            match scope {
                UpdateScope::Torch => space::Work::Torch,
                _ if reinstall => space::Work::Reinstall,
                _ => space::Work::Update,
            },
            &plan.request.backend,
        ))?;
        if !reinstall && progress::read(&root).is_some_and(|last| last.venv_suspect()) {
            crate::logs::push(
                crate::logs::Source::Deas,
                "WARN: the last run was stopped while it installed Python packages; the venv is built again from the download cache",
            );
            reinstall = true;
        }
        let previous = g.approved.clone();
        let active = self.stop_for_maintenance();
        if let Some(previous) = &previous {
            if let Err(error) = previous.validate() {
                crate::logs::push(
                    crate::logs::Source::Deas,
                    &format!("ERROR: Update refused after owned shutdown: {error}"),
                );
                return Err(error);
            }
        }
        // A Torch change is recorded only after its verify step passes (in `launch`).
        g.repair = Some(if scope == UpdateScope::Torch {
            original
        } else {
            plan.clone()
        });
        g.approved = None;
        g.cancel = Arc::new(AtomicBool::new(false));
        g.status = Status {
            state: "running".into(),
            ..Status::default()
        };
        launch(
            self.clone(),
            g.cancel.clone(),
            plan,
            git,
            Task::Update {
                reinstall,
                scope,
                back,
            },
            Some((active, previous)),
        );
        Ok(g.status.clone())
    }
}
/// What `launch` runs in the background.
enum Task {
    Install(Option<Unfinished>),
    Update {
        reinstall: bool,
        scope: UpdateScope,
        back: Option<previous::Previous>,
    },
}
/// Terminal status of a run; its error also goes to Logs.
fn finish_status(g: &mut Inner, cancel: &AtomicBool, error: Option<String>) {
    g.status.state = if cancel.load(Ordering::SeqCst) {
        "cancelled"
    } else if error.is_none() {
        "succeeded"
    } else {
        "failed"
    }
    .into();
    if let Some(error) = &error {
        crate::logs::push(crate::logs::Source::Deas, &format!("ERROR: {error}"));
    }
    g.status.error = error;
    g.status.step_id = None;
}
/// Leave the record of a run that did not finish, remove it after success. An update that stopped
/// at its first checkout has changed nothing worth reporting.
fn finish_progress(g: &mut Inner) {
    let Some(mut run) = g.run.take() else { return };
    if g.status.state == "succeeded" {
        return progress::clear(&run.root);
    }
    let untouched = run.progress.run != "install"
        && run.progress.done.iter().all(|step| step == "git")
        && g.status.state == "failed";
    if untouched {
        // What an earlier run left half-done is still true.
        return match run.before {
            Some(before) => {
                let _ = progress::write(&run.root, &before);
            }
            None => progress::clear(&run.root),
        };
    }
    run.progress.state = g.status.state.clone();
    run.progress.error = g
        .status
        .error
        .as_ref()
        .map(|error| error.chars().take(2000).collect());
    run.save();
}
/// Run provisioning or an update of the existing environment in the background.
fn launch(
    engine: Engine,
    cancel: Arc<AtomicBool>,
    plan: Plan,
    git: Option<PathBuf>,
    task: Task,
    resume: Option<(bool, Option<crate::backend::Approved>)>,
) {
    tauri::async_runtime::spawn(async move {
        let inner = engine.inner.clone();
        let torch = matches!(
            task,
            Task::Update {
                scope: UpdateScope::Torch,
                ..
            }
        );
        let result = match task {
            Task::Install(unfinished) => provision(&plan, git, unfinished, &inner, &cancel).await,
            Task::Update {
                reinstall,
                scope,
                back,
            } => update(&plan, git, &inner, &cancel, reinstall, scope, back.as_ref()).await,
        };
        let result = result.and_then(|()| crate::backend::Approved::capture(&plan));
        let previous = torch.then(|| current_plan(&lock(&inner)).ok()).flatten();
        let result = result.map_err(|e| match previous.as_ref().and_then(|p| p.torch.as_ref()) {
            Some(old) => format!("PyTorch update failed; deas-plan.json still records {}. The venv may be partially changed: Update ComfyUI reinstalls the recorded profile. {e}", old.packages.join(", ")),
            None => e,
        });
        let mut g = lock(&inner);
        if !cancel.load(Ordering::SeqCst) {
            if let Ok(approved) = &result {
                g.approved = Some(approved.clone());
                crate::managed_tools::use_environment(Path::new(&plan.request.storage_path));
                if torch {
                    g.repair = Some(plan.clone());
                }
            }
        }
        finish_status(&mut g, &cancel, result.err());
        finish_progress(&mut g);
        if let Some((active, previous)) = resume {
            // Failed/cancelled updates may resume only when the original launch proof still holds.
            if g.approved.is_none() {
                g.approved = previous.filter(|approved| approved.validate().is_ok());
            }
            // Keep the engine locked until startup is issued: no terminal-status/start race.
            if let Err(error) = engine.resume_after_maintenance(active, &g) {
                g.status.error = Some(match g.status.error.take() {
                    Some(original) => format!("{original}. {error}"),
                    None => error,
                });
            }
        }
    });
}
#[tauri::command]
pub fn native_install_plan(
    request: Request,
    unfinished: Option<Unfinished>,
    engine: tauri::State<'_, Engine>,
) -> Result<Plan, String> {
    engine.plan_for(request, unfinished)
}
/// Read-only: the unfinished install in `storage_path` and its choices, `None` when there is none.
#[tauri::command]
pub fn native_install_unfinished(
    storage_path: String,
    engine: tauri::State<'_, Engine>,
) -> Option<UnfinishedInstall> {
    if !engine.installation_idle() {
        return None;
    }
    progress::unfinished(Path::new(&storage_path)).map(|(plan, progress)| UnfinishedInstall {
        interrupted: progress.into(),
        request: plan.request,
    })
}
/// Read-only: node-pack version, Git/FFmpeg, free space and an unfinished update.
#[tauri::command]
pub async fn native_environment_info(app: tauri::AppHandle) -> Result<EnvironmentInfo, String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || app.state::<Engine>().info())
        .await
        .map_err(|e| e.to_string())
}
/// Windows: put DEAS's pinned, checksum-verified Git or FFmpeg into the open environment.
#[tauri::command]
pub fn native_tool_install(
    tool: String,
    confirmed: bool,
    engine: tauri::State<'_, Engine>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<Status, String> {
    let _guard = operations.enter()?;
    engine.install_tool(&tool, confirmed)
}
#[tauri::command]
pub fn native_install_start(
    plan_id: String,
    confirmed: bool,
    engine: tauri::State<'_, Engine>,
    operations: tauri::State<'_, crate::FolderOperations>,
) -> Result<Status, String> {
    let _guard = operations.enter()?;
    engine.start(&plan_id, confirmed)
}
#[tauri::command]
pub fn native_install_open(
    plan_id: String,
    confirmed: bool,
    engine: tauri::State<'_, Engine>,
    operations: tauri::State<'_, crate::FolderOperations>,
    downloads: tauri::State<'_, crate::downloads::DownloadEngine>,
) -> Result<Status, String> {
    let _guard = operations.enter()?;
    if downloads.status()?.state == "running" {
        return Err(
            "Wait for downloads before changing environments; no download was stopped".into(),
        );
    }
    engine.open_existing(&plan_id, confirmed)
}
/// Update an existing environment whose pinned node packs are outdated (from its repair preview).
/// Same mutation as a confirmed Upgrade: packs are fetched at their pins, models/inputs/outputs stay.
#[tauri::command]
pub async fn native_install_repair(
    plan_id: String,
    confirmed: bool,
    app: tauri::AppHandle,
) -> Result<Status, String> {
    use tauri::Manager;
    // D4 gate order (red-team): check the cycle fence BEFORE the pin is armed. A held
    // fence refuses here and leaves the engine byte-unchanged; arming first consumed the
    // one-time `pin_repair` token (and nulled `approved`) before the refusal could run.
    update_fence_gate()?;
    let rebuild = app.state::<Engine>().arm_pin_repair(&plan_id, confirmed)?;
    native_install_update(rebuild, confirmed, None, None, None, app).await
}
/// §14.6/E14: an agent-API cycle owns the card during a handoff; mutating the environment
/// then takes the engine out from under it. Extracted so the refusal is testable without a
/// live `AppHandle` (`native_install_repair` routes through `native_install_update` too).
fn update_fence_gate() -> Result<(), String> {
    crate::resources::fence_wait("environment update").map_or(Ok(()), Err)
}

#[tauri::command]
pub async fn native_install_update(
    reinstall: bool,
    confirmed: bool,
    scope: Option<UpdateScope>,
    nodepack_ref: Option<String>,
    comfy_latest: Option<bool>,
    app: tauri::AppHandle,
) -> Result<Status, String> {
    // §14.6/E14: entry refusal while the cycle fence holds; no worker is spawned.
    update_fence_gate()?;
    use tauri::Manager;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    // The worker owns the folder gate until asynchronous mutation and resume have finished.
    tauri::async_runtime::spawn_blocking(move || {
        let operations = app.state::<crate::FolderOperations>();
        let engine = app.state::<Engine>();
        let result = (|| {
            let guard = operations.enter()?;
            if app
                .state::<crate::downloads::DownloadEngine>()
                .status()?
                .state
                == "running"
            {
                return Err(
                    "Wait for downloads before updating the environment; no download was stopped"
                        .into(),
                );
            }
            if app.state::<crate::jobs::Jobs>().workbench_busy()? {
                return Err(
                    "Wait for running Studio jobs before updating; no job was stopped".into(),
                );
            }
            let status = engine.update_to(
                reinstall,
                confirmed,
                scope.unwrap_or_default(),
                nodepack_ref.as_deref(),
                comfy_latest.unwrap_or_default(),
            )?;
            Ok((guard, status))
        })();
        match result {
            Ok((_guard, status)) => {
                let _ = sender.send(Ok(status));
                while !engine.installation_idle() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Err(error) => {
                let _ = sender.send(Err(error));
            }
        }
    });
    receiver
        .await
        .map_err(|e| format!("Update worker failed: {e}"))?
}
/// Read-only: the ComfyUI version before the last update, `None` when there is none to go back to.
#[tauri::command]
pub async fn native_comfy_previous(
    app: tauri::AppHandle,
) -> Result<Option<previous::Previous>, String> {
    use tauri::Manager;
    tauri::async_runtime::spawn_blocking(move || app.state::<Engine>().previous_check())
        .await
        .map_err(|e| e.to_string())?
}
/// Read-only check for the PyTorch-only update: from → to and why it is blocked, if it is.
#[tauri::command]
pub fn native_torch_update_check(engine: tauri::State<'_, Engine>) -> Result<TorchUpdate, String> {
    engine.torch_check()
}
#[tauri::command]
pub fn native_install_status(engine: tauri::State<'_, Engine>) -> Status {
    lock(&engine.inner).status.clone()
}
#[tauri::command]
pub fn native_install_cancel(engine: tauri::State<'_, Engine>) -> Status {
    let g = lock(&engine.inner);
    if g.status.state == "running" {
        g.cancel.store(true, Ordering::SeqCst);
    }
    g.status.clone()
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        Err("Cancelled; partial installation retained".into())
    } else {
        Ok(())
    }
}
fn step(inner: &Arc<Mutex<Inner>>, id: &str) {
    {
        let mut g = lock(inner);
        g.status.step_id = Some(id.into());
        if let Some(run) = &mut g.run {
            run.step(id);
        }
    }
    log(inner, format!("Step: {id}"));
}
/// certifi's CA bundle in the environment venv. The uv-managed Python on Windows trusts only
/// roots already in the Windows store, which a fresh Windows fills lazily, so urllib/aiohttp
/// downloads (torch.hub, torchvision, Civitai lookups, install scripts) fail with
/// CERTIFICATE_VERIFY_FAILED. Windows Python loads SSL_CERT_FILE in addition to the store,
/// so private CAs installed there keep working.
pub(crate) fn certifi_bundle(root: &Path) -> Option<PathBuf> {
    let bundle = ["venv", "Lib", "site-packages", "certifi", "cacert.pem"]
        .iter()
        .fold(root.to_path_buf(), |path, part| path.join(part));
    bundle.is_file().then_some(bundle)
}
/// The repositories DEAS provisions into an environment — the only ones its isolated
/// maintenance git may trust. A checkout owned by a *different* Windows account otherwise
/// aborts every fetch/checkout with `dubious ownership` (git's cross-user guard), and the
/// isolation law in `isolated` forbids reading a user gitconfig that could whitelist it.
const NODEPACK_FOLDER: &str = "ComfyUI/custom_nodes/ComfyUI-DaSiWa-Nodes";
const GIT_SAFE_REPOS: [&str; 6] = [
    "ComfyUI",
    NODEPACK_FOLDER,
    "ComfyUI/custom_nodes/ComfyUI-GGUF",
    "ComfyUI/custom_nodes/ComfyUI-HyperFlow-Flash",
    "ComfyUI/custom_nodes/ComfyUI-Dials",
    "ComfyUI/custom_nodes/ComfyUI-KJNodes",
];
/// Keeps the isolated git config in step with the provisioned repositories: the DEAS-owned
/// `config/empty-gitconfig`, rewritten only when its bytes diverge. `safe.directory` entries
/// are slash-separated on every platform (git's own repo-path form on Windows). Best effort:
/// a failed write degrades to the previous `dubious ownership` refusal, never to a broken
/// provisioning step, and an existing foreign content is replaced — the file is DEAS-managed.
fn ensure_isolated_gitconfig(root: &Path) {
    let mut config = String::from(
        "# DEAS-managed isolated git config (provisioning/update children only).\n\
         # Trust exactly the repositories DEAS provisions into this environment.\n[safe]\n",
    );
    for repo in GIT_SAFE_REPOS {
        let path = root.join(repo).to_string_lossy().replace('\\', "/");
        config.push_str(&format!("\tdirectory = {path}\n"));
    }
    let file = root.join("config").join("empty-gitconfig");
    if std::fs::read_to_string(&file).is_ok_and(|current| current == config) {
        return;
    }
    if let Some(parent) = file.parent() {
        if std::fs::create_dir_all(parent).is_ok() {
            let _ = write_owned_file(&file, config.as_bytes());
        }
    }
}
fn isolated(command: &mut Command, root: &Path) {
    // Keep only OS execution essentials. Remove inherited Python/pip/uv, proxies,
    // Git overrides and credentials so user configuration cannot redirect writes.
    let path = std::env::var_os("PATH");
    command.env_clear();
    if let Some(path) = path {
        command.env("PATH", path);
    }
    for name in ["SYSTEMROOT", "WINDIR", "COMSPEC"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for (key, folder) in [
        ("HOME", "home"),
        ("USERPROFILE", "home"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_CONFIG_HOME", "config"),
        ("UV_CACHE_DIR", "cache/uv"),
        ("UV_PYTHON_INSTALL_DIR", "runtime/python"),
        ("UV_PYTHON_BIN_DIR", "runtime/bin"),
        ("TMPDIR", "tmp"),
        ("TMP", "tmp"),
        ("TEMP", "tmp"),
    ] {
        command.env(key, root.join(folder));
    }
    let constraints = root.join("constraints.txt");
    if constraints.is_file() {
        if let Ok(uri) = reqwest::Url::from_file_path(&constraints) {
            // uv splits bare paths on spaces; an encoded URI propagates safely
            // into child package installers, with final imports still mandatory.
            command.env("UV_CONSTRAINT", uri.as_str());
        }
    }
    command
        .env("UV_NO_CONFIG", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_GLOBAL", root.join("config/empty-gitconfig"));
    ensure_isolated_gitconfig(root);
    if cfg!(windows) {
        if let Some(bundle) = certifi_bundle(root) {
            command.env("SSL_CERT_FILE", bundle);
        }
        if let Some(bundle) = crate::managed_tools::git_ca_bundle(root) {
            command.env("GIT_SSL_CAINFO", bundle);
        }
    }
}
async fn capture<R: AsyncRead + Unpin>(
    stream: R,
    inner: Arc<Mutex<Inner>>,
) -> Result<String, String> {
    use tokio::io::AsyncBufReadExt;
    let mut reader = tokio::io::BufReader::new(stream);
    let mut collected = Vec::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = (&mut reader)
            .take(crate::backend::MAX_LOG_LINE)
            .read_until(b'\n', &mut line)
            .await
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let text = crate::backend::clean_log_line(&line);
        if !text.is_empty() {
            crate::logs::push(crate::logs::Source::Cli, &text);
            keep(&inner, text);
        }
        if collected.len() < 262144 {
            let take = n.min(262144 - collected.len());
            collected.extend_from_slice(&line[..take]);
        }
    }
    Ok(String::from_utf8_lossy(&collected).into_owned())
}
async fn run(
    program: &Path,
    args: &[&str],
    cwd: &Path,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    run_with_timeout(
        program,
        args,
        cwd,
        root,
        inner,
        cancel,
        Duration::from_secs(3600),
    )
    .await
}

async fn run_with_timeout(
    program: &Path,
    args: &[&str],
    cwd: &Path,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
    timeout: Duration,
) -> Result<String, String> {
    run_with_env(program, args, cwd, root, inner, cancel, timeout, &[]).await
}

/// The same launch environment the owned backend adds on top of `isolated()` for this
/// plan (Windows AMD: `amd::windows_launch_env`), so Verify runs HIP/rocBLAS under it.
fn verify_env(
    plan: &Plan,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
) -> Vec<(&'static str, std::ffi::OsString)> {
    match (&plan.hardware, &plan.request.backend) {
        (Some(hardware), Backend::Amd) if cfg!(windows) => {
            if let Err(e) = std::fs::create_dir_all(root.join("cache").join("tunableop")) {
                log(inner, format!("WARN: cannot create cache/tunableop: {e}"));
            }
            crate::amd::windows_launch_env(root, &hardware.compute_capability)
        }
        _ => Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_with_env(
    program: &Path,
    args: &[&str],
    cwd: &Path,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
    timeout: Duration,
    extra_env: &[(&'static str, std::ffi::OsString)],
) -> Result<String, String> {
    cancelled(cancel)?;
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    isolated(&mut command, root);
    command.envs(extra_env.iter().map(|(k, v)| (k, v)));
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    command.creation_flags(crate::win::CREATE_NO_WINDOW);
    let mut child = command
        .spawn()
        .map_err(|e| format!("Cannot run {}: {e}", program.display()))?;
    #[cfg(unix)]
    let pid = child.id();
    // Kill-on-close job: descendants die with the runner even on early return.
    #[cfg(windows)]
    let job = crate::win::Job::new()?;
    #[cfg(windows)]
    job.assign(child.raw_handle().ok_or("Missing child handle")?)?;
    let stdout = tokio::spawn(capture(
        child.stdout.take().ok_or("Missing stdout")?,
        inner.clone(),
    ));
    let stderr = tokio::spawn(capture(
        child.stderr.take().ok_or("Missing stderr")?,
        inner.clone(),
    ));
    let deadline = tokio::time::Instant::now() + timeout;
    let status = loop {
        if cancel.load(Ordering::SeqCst) || tokio::time::Instant::now() > deadline {
            #[cfg(unix)]
            if let Some(pid) = pid {
                // Only our freshly spawned private process group.
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            #[cfg(windows)]
            job.kill();
            let _ = child.kill().await;
            let _ = child.wait().await;
            stdout.abort();
            stderr.abort();
            return Err(if cancel.load(Ordering::SeqCst) {
                "Cancelled; partial installation retained".into()
            } else {
                format!("Command timed out after {} seconds", timeout.as_secs())
            });
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    // A package builder must not leave descendants holding pipes or working
    // after its parent exits. This group was created exclusively by this runner.
    #[cfg(unix)]
    if let Some(pid) = pid {
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    job.kill();
    let out = stdout.await.map_err(|e| e.to_string())??;
    let err = stderr.await.map_err(|e| e.to_string())??;
    if !status.success() {
        return Err(format!(
            "{} exited {status}: {}",
            program.display(),
            err.lines()
                .map(|l| crate::backend::clean_log_line(l.as_bytes()))
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
                .chars()
                .take(2048)
                .collect::<String>()
        ));
    }
    cancelled(cancel)?;
    Ok(out)
}
/// The client of every pinned download.
fn download_client() -> Result<reqwest::Client, String> {
    // A slow but moving download is fine; only a stalled one fails. A whole-request deadline
    // surfaced mid-body as reqwest's misleading "error decoding response body".
    reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(UV_STALL)
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|e| e.to_string())
}
/// Download, verify and unpack DEAS's own Git or FFmpeg into `root/runtime`.
async fn fetch_tool(
    tool: &'static crate::managed_tools::Pinned,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<PathBuf, String> {
    log(
        inner,
        format!("Downloading {} from {}", tool.version, tool.url),
    );
    let bytes = download_with_retry(
        &download_client()?,
        tool.url,
        crate::managed_tools::ARCHIVE_LIMIT,
        inner,
        cancel,
    )
    .await
    .map_err(|e| format!("{}: {}", tool.version, e.replacen("uv ", "", 1)))?;
    cancelled(cancel)?;
    let target = root.to_owned();
    let program = tauri::async_runtime::spawn_blocking(move || {
        crate::managed_tools::unpack(tool, &bytes, &target)
    })
    .await
    .map_err(|e| e.to_string())??;
    log(
        inner,
        format!("{} SHA-256 verified and unpacked", tool.version),
    );
    Ok(program)
}
/// The PC's Git, DEAS's own copy, or (Windows) a fresh download of it.
async fn ensure_git(
    git: Option<PathBuf>,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<PathBuf, String> {
    if let Some(git) = git {
        return Ok(git);
    }
    if !GIT_BOOTSTRAP {
        return Err(git_missing());
    }
    step(inner, "git");
    fetch_tool(&crate::managed_tools::GIT, root, inner, cancel).await?;
    git_path(Some(root)).ok_or_else(|| "DEAS's own Git did not unpack correctly".into())
}
async fn bootstrap(
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<PathBuf, String> {
    let bytes =
        download_with_retry(&download_client()?, UV_URL, 64 * 1024 * 1024, inner, cancel).await?;
    let uv = root.join(MANAGED_UV);
    if uv.exists() {
        // A stopped install or an adopted folder: never trust the file, always replace it.
        std::fs::remove_file(&uv).map_err(|e| format!("Cannot replace the old uv: {e}"))?;
    }
    let uv = extract_verified_uv(&bytes, root)?;
    log(
        inner,
        "uv archive SHA-256 verified against embedded release digest".into(),
    );
    Ok(uv)
}
/// Attempts for one release-asset download: a transient network/server failure is retried with a
/// short backoff before the error reaches the user (a fresh GitHub connection usually succeeds).
const DOWNLOAD_ATTEMPTS: u32 = 3;
#[cfg(not(test))]
const DOWNLOAD_BACKOFF: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];
#[cfg(test)]
const DOWNLOAD_BACKOFF: [Duration; 2] = [Duration::from_millis(10), Duration::from_millis(10)];
/// Whole-body download of a fixed asset; the caller verifies its digest afterwards.
async fn download_with_retry(
    client: &reqwest::Client,
    url: &str,
    limit: usize,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<u8>, String> {
    let mut attempt = 1;
    loop {
        match download_once(client, url, limit, cancel).await {
            Ok(bytes) => return Ok(bytes),
            Err(Failure::Final(error)) => return Err(error),
            Err(Failure::Transient(error)) if attempt >= DOWNLOAD_ATTEMPTS => return Err(error),
            Err(Failure::Transient(error)) => {
                let wait = DOWNLOAD_BACKOFF[(attempt - 1) as usize];
                log(
                    inner,
                    format!(
                        "WARN: download attempt {attempt}/{DOWNLOAD_ATTEMPTS} failed, retrying in {} ms: {error}",
                        wait.as_millis()
                    ),
                );
                tokio::select! { _=tokio::time::sleep(wait)=>{}, _=wait_cancel(cancel)=>return Err("Cancelled".into()) }
                attempt += 1;
            }
        }
    }
}
enum Failure {
    Transient(String),
    Final(String),
}
fn classify(error: reqwest::Error) -> Failure {
    // Client errors (404/403…) will not change on retry; rate limits and server errors may.
    let status = error.status();
    let message = uv_download_error(error);
    match status {
        Some(code) if code.is_client_error() && code.as_u16() != 429 => Failure::Final(message),
        _ => Failure::Transient(message),
    }
}
async fn download_once(
    client: &reqwest::Client,
    url: &str,
    limit: usize,
    cancel: &Arc<AtomicBool>,
) -> Result<Vec<u8>, Failure> {
    let cancelled = || Failure::Final("Cancelled".into());
    let mut response = tokio::select! {r=client.get(url).send()=>r.map_err(classify)?, _=wait_cancel(cancel)=>return Err(cancelled())}
        .error_for_status()
        .map_err(classify)?;
    let mut bytes = vec![];
    loop {
        let chunk = tokio::select! { r=response.chunk()=>r.map_err(classify)?, _=wait_cancel(cancel)=>return Err(cancelled()) };
        let Some(chunk) = chunk else { break };
        if bytes.len() + chunk.len() > limit {
            return Err(Failure::Final("uv archive exceeds size limit".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
fn uv_download_error(error: reqwest::Error) -> String {
    if error.is_timeout() {
        format!(
            "uv download stalled (no data for {} s, or over 15 minutes in total); check the network connection or pause other downloads, then retry",
            UV_STALL.as_secs()
        )
    } else {
        // The cause (name not found, connection refused, certificate) is only in the chain behind the message.
        let mut cause = std::error::Error::source(&error);
        while let Some(deeper) = cause.and_then(std::error::Error::source) {
            cause = Some(deeper);
        }
        match cause {
            Some(cause) => format!("download failed: {cause}; check the network connection, then retry ({error})"),
            None => format!("download failed: {error}"),
        }
    }
}
async fn wait_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
fn extract_verified_uv(bytes: &[u8], root: &Path) -> Result<PathBuf, String> {
    if format!("{:x}", Sha256::digest(bytes)) != UV_SHA {
        return Err("uv archive checksum mismatch; refusing execution".into());
    }
    if cfg!(windows) {
        let uv = root.join("runtime/uv.exe");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&uv)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut zip_member(bytes, "uv.exe")?.as_slice(), &mut file)
            .map_err(|e| e.to_string())?;
        return Ok(uv);
    }
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        if entry.path().map_err(|e| e.to_string())?.as_ref()
            != Path::new("uv-x86_64-unknown-linux-gnu/uv")
        {
            continue;
        }
        if !entry.header().entry_type().is_file() || entry.size() > 128 * 1024 * 1024 {
            return Err("Invalid uv archive executable".into());
        }
        let uv = root.join("runtime/uv");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&uv)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&uv, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
        return Ok(uv);
    }
    Err("Official archive did not contain uv".into())
}
// Minimal reader for one stored/deflated member of a verified zip (no zip64, no encryption).
fn zip_member(bytes: &[u8], name: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let u16_at = |i: usize| {
        bytes
            .get(i..i + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    };
    let u32_at = |i: usize| {
        bytes
            .get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let eocd = (0..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or("Invalid uv archive")?;
    let count = u16_at(eocd + 10).ok_or("Invalid uv archive")?;
    let mut offset = u32_at(eocd + 16).ok_or("Invalid uv archive")?;
    for _ in 0..count {
        if bytes.get(offset..offset + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err("Invalid uv archive".into());
        }
        let (method, size, len) = (
            u16_at(offset + 10).ok_or("Invalid uv archive")?,
            u32_at(offset + 20).ok_or("Invalid uv archive")?,
            u32_at(offset + 24).ok_or("Invalid uv archive")?,
        );
        let (n, m, k) = (
            u16_at(offset + 28).ok_or("Invalid uv archive")?,
            u16_at(offset + 30).ok_or("Invalid uv archive")?,
            u16_at(offset + 32).ok_or("Invalid uv archive")?,
        );
        let local = u32_at(offset + 42).ok_or("Invalid uv archive")?;
        if bytes.get(offset + 46..offset + 46 + n) == Some(name.as_bytes()) {
            if len > 128 * 1024 * 1024
                || bytes.get(local..local + 4) != Some(&[0x50, 0x4b, 0x03, 0x04])
            {
                return Err("Invalid uv archive executable".into());
            }
            let start = local
                + 30
                + u16_at(local + 26).ok_or("Invalid uv archive")?
                + u16_at(local + 28).ok_or("Invalid uv archive")?;
            let data = bytes.get(start..start + size).ok_or("Invalid uv archive")?;
            let mut out = Vec::with_capacity(len);
            match method {
                0 => out.extend_from_slice(data),
                8 => flate2::read::DeflateDecoder::new(data)
                    .take(len as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| e.to_string())
                    .map(|_| ())?,
                _ => return Err("Unsupported uv archive compression".into()),
            }
            if out.len() != len {
                return Err("Invalid uv archive executable".into());
            }
            return Ok(out);
        }
        offset += 46 + n + m + k;
    }
    Err("Official archive did not contain uv".into())
}
async fn checkout(
    git: &Path,
    url: &str,
    reference: &str,
    target: &Path,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    if target.join(".git").is_dir() {
        let actual = run(
            git,
            &["rev-parse", "--show-toplevel"],
            target,
            root,
            inner,
            cancel,
        )
        .await?;
        if dunce::canonicalize(actual.trim()).map_err(|e| e.to_string())?
            != dunce::canonicalize(target).map_err(|e| e.to_string())?
        {
            return Err("Git worktree redirects outside the approved checkout".into());
        }
        // Existing owned checkout (upgrade/reinstall): point origin at the canonical URL again.
        run(
            git,
            &["remote", "set-url", "origin", url],
            target,
            root,
            inner,
            cancel,
        )
        .await?;
    } else {
        let in_place = lock(inner).run.as_ref().is_some_and(|run| run.in_place);
        if !(in_place && target.is_dir()) {
            create_owned_dir(target)?;
        }
        run(git, &["init", "."], target, root, inner, cancel).await?;
        run(
            git,
            &["remote", "add", "origin", url],
            target,
            root,
            inner,
            cancel,
        )
        .await?;
    }
    run(
        git,
        &["fetch", "--depth", "1", "origin", reference],
        target,
        root,
        inner,
        cancel,
    )
    .await?;
    run(
        git,
        &[
            "-c",
            "advice.detachedHead=false",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            "checkout",
            "--force",
            "--detach",
            "FETCH_HEAD",
        ],
        target,
        root,
        inner,
        cancel,
    )
    .await?;
    Ok(
        run(git, &["rev-parse", "HEAD"], target, root, inner, cancel)
            .await?
            .trim()
            .into(),
    )
}
/// `checkout`, unless a stopped install already finished this one: its commit and tracked files are
/// compared first. Records the commit for a later continuation.
#[allow(clippy::too_many_arguments)]
async fn fetch(
    id: &str,
    git: &Path,
    url: &str,
    reference: &str,
    target: &Path,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    let known = lock(inner)
        .run
        .as_ref()
        .and_then(|run| run.reuse.get(id).cloned())
        .filter(|known| !is_commit(reference) || known == reference);
    let mut revision = None;
    if let Some(known) = known.filter(|_| target.join(".git").is_dir()) {
        let intact = head(git, target, root, inner, cancel).await.ok().as_ref() == Some(&known)
            && run(
                git,
                &["status", "--porcelain", "--untracked-files=no"],
                target,
                root,
                inner,
                cancel,
            )
            .await
            .is_ok_and(|changes| changes.trim().is_empty());
        cancelled(cancel)?;
        if intact {
            log(inner, format!("Kept the finished checkout {id} at {known}"));
            revision = Some(known);
        }
    }
    let revision = match revision {
        Some(revision) => revision,
        None => checkout(git, url, reference, target, root, inner, cancel).await?,
    };
    if let Some(run) = &mut lock(inner).run {
        run.progress.revisions.insert(id.into(), revision.clone());
        run.save();
    }
    Ok(revision)
}
/// A chosen node-pack ref is checked before anything is downloaded or changed. A full commit cannot
/// be looked up by name; fetching it is its check.
async fn check_nodepack_ref(
    git: &Path,
    reference: &str,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    if reference == NODEPACK_REF || is_commit(reference) {
        return Ok(());
    }
    let found = run_with_timeout(
        git,
        &["ls-remote", NODEPACK, reference],
        root,
        root,
        inner,
        cancel,
        Duration::from_secs(60),
    )
    .await
    .map_err(|e| format!("Cannot check the DaSiWa node pack version: {e}"))?;
    if found.trim().is_empty() {
        return Err(format!("The DaSiWa node pack has no branch or tag \"{reference}\"; a commit needs its full 40-character form. Nothing was changed"));
    }
    Ok(())
}
/// Revision of an existing owned checkout, without fetching; rejects redirected worktrees.
async fn head(
    git: &Path,
    target: &Path,
    root: &Path,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<String, String> {
    if !target.join(".git").is_dir() {
        return Err(format!(
            "{} is not an owned checkout; run Update ComfyUI first",
            target.display()
        ));
    }
    let actual = run(
        git,
        &["rev-parse", "--show-toplevel"],
        target,
        root,
        inner,
        cancel,
    )
    .await?;
    if dunce::canonicalize(actual.trim()).map_err(|e| e.to_string())?
        != dunce::canonicalize(target).map_err(|e| e.to_string())?
    {
        return Err("Git worktree redirects outside the approved checkout".into());
    }
    Ok(
        run(git, &["rev-parse", "HEAD"], target, root, inner, cancel)
            .await?
            .trim()
            .into(),
    )
}
// Reject redirected custom-node/Git directories before touching the owned checkout.
fn node_target(comfy: &Path, name: &str) -> Result<PathBuf, String> {
    let node = comfy.join(format!("custom_nodes/{name}"));
    for path in [
        comfy.to_owned(),
        comfy.join("custom_nodes"),
        node.clone(),
        node.join(".git"),
    ] {
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if meta.file_attributes() & 0x400 != 0 {
                        return Err(format!("{name} directories must not be reparse points"));
                    }
                }
                if !meta.is_dir() || meta.file_type().is_symlink() {
                    return Err(format!(
                        "{name} directories must be regular owned directories"
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Cannot validate {name} directory: {e}")),
        }
    }
    Ok(node)
}

fn validate_gguf_sources(node: &Path, reference: &str) -> Result<(), String> {
    // Preserve previous manifests here if a later release adds another supported pin.
    let source: serde_json::Value =
        serde_json::from_str(include_str!("../gguf-source.json")).map_err(|e| e.to_string())?;
    if source["revision"] != reference {
        return Err("Unsupported ComfyUI-GGUF source revision".into());
    }
    for (name, expected) in source["files"]
        .as_object()
        .ok_or("Invalid bundled GGUF source manifest")?
    {
        let actual = Sha256::digest(crate::backend::read_owned(&node.join(name), 1024 * 1024)?);
        if Some(format!("{actual:x}").as_str()) != expected.as_str() {
            return Err(format!(
                "ComfyUI-GGUF source changed: {name}; re-provision required"
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_gguf_install(plan: &Plan, root: &Path) -> Result<(), String> {
    let result = (|| {
        validate_preview_install(plan, root)?;
        let Some(reference) = plan.gguf_ref.as_deref() else {
            return Ok(());
        };
        if reference.len() != 40 || !reference.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid immutable ComfyUI-GGUF revision".into());
        }
        let manifest: serde_json::Value = serde_json::from_slice(&crate::backend::read_owned(
            &root.join("deas-install.json"),
            1024 * 1024,
        )?)
        .map_err(|e| format!("Invalid ComfyUI-GGUF install manifest: {e}"))?;
        let node = node_target(&root.join("ComfyUI"), "ComfyUI-GGUF")?;
        let head = crate::backend::read_owned(&node.join(".git/HEAD"), 1024)?;
        if manifest["ggufRevision"] != reference
            || std::str::from_utf8(&head)
                .map_err(|e| e.to_string())?
                .trim()
                != reference
        {
            return Err(
                "ComfyUI-GGUF install does not match its pinned revision; re-provision required"
                    .into(),
            );
        }
        validate_gguf_sources(&node, reference)?;
        // The HyperFlow pack carries a revision pin only (no source manifest yet); an older
        // environment without the checkout stays valid until an upgrade provisions it.
        let hyperflow = node_target(&root.join("ComfyUI"), "ComfyUI-HyperFlow-Flash")?;
        if hyperflow.join(".git").is_dir() {
            let head = crate::backend::read_owned(&hyperflow.join(".git/HEAD"), 1024)?;
            if std::str::from_utf8(&head)
                .map_err(|e| e.to_string())?
                .trim()
                != HYPERFLOW_REVISION
            {
                return Err(
                    "ComfyUI-HyperFlow-Flash install does not match its pinned revision; re-provision required"
                        .into(),
                );
            }
        }
        // The Dial Rack pack follows the same rule: a revision pin, provisioned by an upgrade.
        let dials = node_target(&root.join("ComfyUI"), "ComfyUI-Dials")?;
        if dials.join(".git").is_dir() {
            let head = crate::backend::read_owned(&dials.join(".git/HEAD"), 1024)?;
            if std::str::from_utf8(&head)
                .map_err(|e| e.to_string())?
                .trim()
                != DIALS_REVISION
            {
                return Err(
                    "ComfyUI-Dials install does not match its pinned revision; re-provision required"
                        .into(),
                );
            }
        }
        Ok(())
    })();
    result.inspect_err(|error| {
        crate::logs::push(
            crate::logs::Source::Deas,
            &format!("ERROR installer.gguf verify: {error}"),
        );
    })
}

fn git_step() -> Step {
    Step {
        id: "git".into(),
        label_key: "installer.steps.git".into(),
        detail: format!(
            "Download {}, verify its SHA-256 and unpack it into target/runtime/git; PATH stays unchanged",
            crate::managed_tools::GIT.version
        ),
    }
}
fn nodepack_detail(request: &Request) -> String {
    format!(
        "Fetch DaSiWa nodepack {}; install its requirements in managed venv",
        request.nodepack_ref()
    )
}
fn set_nodepack_ref(plan: &mut Plan, reference: Option<String>) {
    plan.request.nodepack_ref = reference;
    let detail = nodepack_detail(&plan.request);
    if let Some(step) = plan.steps.iter_mut().find(|s| s.id == "nodes") {
        step.detail = detail;
    }
}
/// The folder of `request` still holds the unfinished install the user wants to go on with.
fn validate_unfinished(request: &Request) -> Result<PathBuf, String> {
    let path = Path::new(&request.storage_path);
    let (plan, _) = progress::unfinished(path)
        .ok_or("This folder no longer holds an unfinished DEAS installation; check it again")?;
    if plan.request.takeover != request.takeover {
        return Err("An adopted folder can only be continued as an adoption".into());
    }
    // The recorded spelling passed the target checks (no links, no traversal) when it was made.
    if plan.request.storage_path != request.storage_path {
        return Err(format!(
            "Use the recorded folder path of the unfinished installation: {}",
            plan.request.storage_path
        ));
    }
    Ok(path.to_owned())
}

fn preview_step() -> Step {
    Step {
        id: "preview".into(),
        label_key: "installer.steps.nodes".into(),
        detail: format!("Fetch official ComfyUI-KJNodes at {KJNODES_REVISION} for Enhanced preview; install its requirements in the managed venv with existing Torch constraints (no weights, models or LoRAs)"),
    }
}

fn enable_preview_upgrade(plan: &mut Plan) {
    // A stale pin (an older DEAS recorded another revision) must be bumped, not kept:
    // provision() refuses any preview_ref other than the current pin.
    if plan.preview_ref.as_deref() != Some(KJNODES_REVISION) {
        plan.preview_ref = Some(KJNODES_REVISION.into());
        if !plan.steps.iter().any(|s| s.id == "preview") {
            let index = plan
                .steps
                .iter()
                .position(|s| s.id == "nodes" || s.id == "verify")
                .unwrap_or(plan.steps.len());
            plan.steps.insert(index, preview_step());
        }
    }
}

/// A well-formed 40-hex pin other than the current one is an outdated install
/// (repairable via the pin-repair preview); anything else is not a pin at all.
fn stale_preview_pin(reference: &str) -> bool {
    reference.len() == 40
        && reference.bytes().all(|b| b.is_ascii_hexdigit())
        && reference != KJNODES_REVISION
}

fn validate_preview_sources(node: &Path, reference: &str) -> Result<(), String> {
    let source: serde_json::Value =
        serde_json::from_str(include_str!("../kjnodes-source.json")).map_err(|e| e.to_string())?;
    if source["revision"] != reference {
        return Err(if stale_preview_pin(reference) {
            "ComfyUI-KJNodes install does not match its pinned revision; re-provision required"
                .into()
        } else {
            "Unsupported immutable ComfyUI-KJNodes revision".into()
        });
    }
    for (name, expected) in source["files"]
        .as_object()
        .ok_or("Invalid bundled KJNodes source manifest")?
    {
        let actual = Sha256::digest(crate::backend::read_owned(&node.join(name), 1024 * 1024)?);
        if Some(format!("{actual:x}").as_str()) != expected.as_str() {
            return Err(format!(
                "ComfyUI-KJNodes source changed: {name}; re-provision required"
            ));
        }
    }
    Ok(())
}

fn validate_preview_install(plan: &Plan, root: &Path) -> Result<(), String> {
    let Some(reference) = plan.preview_ref.as_deref() else {
        return Ok(());
    };
    if reference != KJNODES_REVISION {
        return Err(if stale_preview_pin(reference) {
            "ComfyUI-KJNodes install does not match its pinned revision; re-provision required"
                .into()
        } else {
            "Unsupported immutable ComfyUI-KJNodes revision".into()
        });
    }
    let manifest: serde_json::Value = serde_json::from_slice(&crate::backend::read_owned(
        &root.join("deas-install.json"),
        1024 * 1024,
    )?)
    .map_err(|e| format!("Invalid ComfyUI-KJNodes install manifest: {e}"))?;
    let node = node_target(&root.join("ComfyUI"), "ComfyUI-KJNodes")?;
    let head = crate::backend::read_owned(&node.join(".git/HEAD"), 1024)?;
    if manifest["previewRevision"] != reference
        || std::str::from_utf8(&head)
            .map_err(|e| e.to_string())?
            .trim()
            != reference
    {
        return Err(
            "ComfyUI-KJNodes install does not match its pinned revision; re-provision required"
                .into(),
        );
    }
    validate_preview_sources(&node, reference)
}

// Only explicit Upgrade/Reinstall extends a legacy plan; opening/starting stays read-only.
fn enable_gguf_upgrade(plan: &mut Plan) {
    if plan.gguf_ref.is_none() {
        plan.gguf_ref = Some(GGUF_REVISION.into());
        let index = plan
            .steps
            .iter()
            .position(|s| s.id == "nodes" || s.id == "verify")
            .unwrap_or(plan.steps.len());
        plan.steps.insert(index, Step {
            id: "gguf".into(), label_key: "installer.steps.nodes".into(),
            detail: format!("Fetch ComfyUI-GGUF at {GGUF_REVISION}; install required GGUF loaders (no models or LoRAs)"),
        });
    }
}

/// Backends an installed environment may be reopened and launched with. Intel has no install path;
/// AMD (Linux and Windows) is planned, provisioned and verified like NVIDIA (B-02, B-10).
pub(crate) fn executable_backend(backend: &Backend) -> bool {
    matches!(backend, Backend::Cpu | Backend::Nvidia | Backend::Amd)
}
/// The environment an update acts on: the checked open environment, else the last update's plan.
/// GPU profiles that ship a usable Triton: CUDA 13 NVIDIA (Linux through Torch's own dependency,
/// Windows through `WINDOWS_TRITON`) and Linux ROCm (AMD's Torch pulls its ROCm Triton). Pascal's
/// CUDA 12.1 profile is excluded: Triton does not compile for compute capability 6.x. Windows
/// ROCm is excluded too: AMD's Windows Torch declares no Triton dependency and DEAS installs none
/// (B-10), so Torch Compile and Triton-based nodes stay refused there.
pub(crate) fn triton_expected(plan: &Plan) -> bool {
    triton_expected_on(plan, cfg!(windows))
}
fn triton_expected_on(plan: &Plan, windows: bool) -> bool {
    match plan.request.backend {
        Backend::Nvidia => plan
            .torch
            .as_ref()
            .and_then(|t| t.cuda.as_deref())
            .is_some_and(|c| c.starts_with("13.")),
        Backend::Amd => !windows,
        Backend::Cpu | Backend::Intel => false,
    }
}
/// The extra package that brings Triton to `plan`, if Torch does not already depend on it.
/// PyPI ships `triton-windows==3.9.0.post30` wheels for both `win_amd64` and `win_arm64`;
/// the x86_64 (cu134) and ARM64 (cu135) profiles are both Torch 2.15 — the officially
/// guaranteed Triton 3.9 pairing — so both take the same pin. The 2.14 branch stays accepted
/// for plans recorded before the B-14 alignment; they rebuild on the next install/upgrade.
fn triton_package(plan: &Plan, windows: bool) -> Option<&'static str> {
    let torch = plan.torch.as_ref()?;
    (windows
        && matches!(plan.request.backend, Backend::Nvidia)
        && torch.cuda.as_deref().is_some_and(|c| c.starts_with("13."))
        && (torch.packages[0].starts_with("torch==2.14.")
            || torch.packages[0].starts_with("torch==2.15.")))
    .then_some(WINDOWS_TRITON)
}
/// Whether the environment's venv contains the `triton` package (file check only, nothing runs).
pub(crate) fn triton_installed(root: &Path) -> bool {
    if root
        .join("venv/Lib/site-packages/triton/__init__.py")
        .is_file()
    {
        return true;
    }
    std::fs::read_dir(root.join("venv/lib"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            entry.file_name().to_string_lossy().starts_with("python3")
                && entry
                    .path()
                    .join("site-packages/triton/__init__.py")
                    .is_file()
        })
}
/// A pack checkout at another revision than this build pins (older DEAS); modified files are not.
fn pin_outdated(error: &str) -> bool {
    error.starts_with("ComfyUI-")
        && error.ends_with("install does not match its pinned revision; re-provision required")
}
fn current_plan(g: &Inner) -> Result<Plan, String> {
    match &g.approved {
        Some(approved) => {
            approved.validate()?;
            Ok(approved.plan().clone())
        }
        None => g
            .repair
            .clone()
            .ok_or_else(|| "No installed DEAS environment is open".into()),
    }
}
/// The visible GPU an explicit maintenance action runs against: the plan's recorded UUID, or
/// after a card swap the single visible NVIDIA GPU (`planned_or_replacement`). `probe_all()`
/// keeps a `CUDA_VISIBLE_DEVICES` pin; with several cards and the planned one gone nothing is
/// guessed. Callers gate the card's Torch profile (`refreshed_hardware`, `newer`).
fn probe_planned(plan: &Plan) -> Result<torch_profile::Gpu, String> {
    if !matches!(plan.request.backend, Backend::Nvidia) {
        return Err("No NVIDIA GPU was planned for this environment".into());
    }
    let recorded = plan
        .hardware
        .as_ref()
        .ok_or("Planned GPU identity is missing from the installation plan")?;
    torch_profile::planned_or_replacement(recorded, torch_profile::probe_all()?)
}
/// Newer Torch for `plan` plus the hardware it was gated on (CUDA probes the GPU read-only).
fn torch_target(
    plan: &Plan,
) -> Result<Option<(torch_profile::Torch, Option<torch_profile::Gpu>)>, String> {
    let current = plan.torch.as_ref().ok_or("Missing planned Torch profile")?;
    if matches!(plan.request.backend, Backend::Amd) {
        // shortcut: no newer ROCm profile is defined yet; an AMD Torch update needs
        // its own installer-proven pins (docs/PLAN.md 4.8), never a pytorch.org profile.
        return Ok(None);
    }
    let hardware = match current.cuda {
        Some(_) => Some(probe_planned(plan)?),
        None => None,
    };
    Ok(torch_profile::newer(current, hardware.as_ref())?.map(|torch| (torch, hardware)))
}
/// Hardware a reinstall/update may record: a driver update or same-capability GPU keeps the
/// installed Torch valid. Another compute capability (a card swap, e.g. RTX 40 -> RTX 50) is
/// recorded only when this build selects exactly the installed Torch profile for it; otherwise
/// it needs a new plan and Torch profile.
fn refreshed_hardware(
    recorded: &torch_profile::Hardware,
    probed: torch_profile::Gpu,
    backend: &Backend,
    installed: Option<&torch_profile::Torch>,
) -> Result<torch_profile::Hardware, String> {
    let profile = if matches!(backend, Backend::Amd) {
        torch_profile::amd(&crate::amd::amd_target(&probed.name)?)
    } else {
        torch_profile::select(&probed.hardware())?
    };
    if probed.compute_capability != recorded.compute_capability && installed != Some(&profile) {
        return Err(format!(
            "{}_GPU: compute capability changed ({} -> {}); the installed PyTorch profile may not support it. Run the PyTorch-only upgrade if one is offered, otherwise create a new installation plan",
            if matches!(backend, Backend::Amd) { "AMD" } else { "NVIDIA" },
            recorded.compute_capability,
            probed.compute_capability
        ));
    }
    Ok(probed.hardware())
}
/// Node packs DEAS does not install have unknown compatibility with another Torch.
fn foreign_nodes(plan: &Plan) -> Option<String> {
    let dir = Path::new(&plan.request.storage_path).join("ComfyUI/custom_nodes");
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() || kind.is_symlink())
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            if name == "ComfyUI-KJNodes" {
                return plan.preview_ref.is_none()
                    || validate_preview_install(plan, Path::new(&plan.request.storage_path))
                        .is_err();
            }
            ![
                "ComfyUI-GGUF",
                "ComfyUI-DaSiWa-Nodes",
                "ComfyUI-HyperFlow-Flash",
                "ComfyUI-Dials",
                "__pycache__",
            ]
            .contains(&name.as_str())
        })
        .collect();
    names.sort();
    (!names.is_empty()).then(|| format!("Node packs not installed by DEAS ({}) are not known to work with another PyTorch; remove them or keep the current profile", names.join(", ")))
}
/// Atomic replacement with a read-before-write check; refuses if the file changed meanwhile.
fn write_owned_atomic(path: &Path, before: &[u8], bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Owned path has no parent")?)
            .map_err(|e| e.to_string())?;
    temp.write_all(bytes).map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    if crate::backend::read_owned(path, 1024 * 1024)? != before {
        return Err("Owned manifest changed during GPU selection; retry".into());
    }
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
fn persist_updated_plan(plan: &Plan) -> Result<(), String> {
    use std::io::Write;
    let root = Path::new(&plan.request.storage_path);
    let path = root.join("deas-plan.json");
    let before = crate::backend::read_owned(&path, 1024 * 1024)?;
    let mut expected: Plan = serde_json::from_slice(&before).map_err(|e| e.to_string())?;
    let actual = serde_json::to_value(plan).map_err(|e| e.to_string())?;
    if serde_json::to_value(&expected).map_err(|e| e.to_string())? == actual {
        return Ok(());
    }
    // Allowed differences: explicit companion upgrades, a chosen node-pack ref, a fixed ComfyUI
    // version that was let go of and a verified PyTorch update.
    if plan.request.comfy_ref == COMFY_REF {
        expected.request.comfy_ref = COMFY_REF.into();
    }
    if plan.gguf_ref.is_some() {
        enable_gguf_upgrade(&mut expected);
    }
    if plan.preview_ref.is_some() {
        enable_preview_upgrade(&mut expected);
    }
    if plan.request.nodepack_ref != expected.request.nodepack_ref {
        set_nodepack_ref(&mut expected, plan.request.nodepack_ref.clone());
    }
    expected.torch = plan.torch.clone();
    expected.hardware = plan.hardware.clone();
    if serde_json::to_value(&expected).map_err(|e| e.to_string())? != actual {
        return Err("Owned plan changed during GGUF upgrade; refusing manifest replacement".into());
    }
    let mut temp = tempfile::NamedTempFile::new_in(root).map_err(|e| e.to_string())?;
    temp.write_all(&serde_json::to_vec_pretty(plan).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    if crate::backend::read_owned(&path, 1024 * 1024)? != before {
        return Err("Owned plan changed during GGUF upgrade; refusing manifest replacement".into());
    }
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

// uv normally links the venv executable to managed Python. Materialize a regular
// copy so launch never follows an interpreter symlink or escapes this runtime.
fn own_interpreter(root: &Path, python: &Path) -> Result<(), String> {
    let resolved = dunce::canonicalize(python).map_err(|e| e.to_string())?;
    // Windows: uv places a regular trampoline .exe inside the venv, so compare canonical
    // roots; Linux: a symlink into the managed runtime.
    let inside = |folder: &str| {
        dunce::canonicalize(root.join(folder)).is_ok_and(|base| resolved.starts_with(base))
    };
    if !inside("runtime/python") && !(cfg!(windows) && inside("venv")) {
        return Err("Venv interpreter is not inside the approved managed runtime".into());
    }
    let temporary = python.with_extension("deas-copy");
    let mut source = std::fs::File::open(&resolved).map_err(|e| e.to_string())?;
    let mut destination = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| e.to_string())?;
    std::io::copy(&mut source, &mut destination).map_err(|e| e.to_string())?;
    std::fs::set_permissions(
        &temporary,
        std::fs::metadata(&resolved)
            .map_err(|e| e.to_string())?
            .permissions(),
    )
    .map_err(|e| e.to_string())?;
    std::fs::rename(temporary, python).map_err(|e| e.to_string())?;
    Ok(())
}
// NVIDIA's PyPI sdist is a wheel-downloader stub. Resolve the real wheel
// explicitly, without making that index authoritative for bulk requirements.
fn nvidia_vfx_requirement(requirements: &str) -> Option<&str> {
    requirements
        .lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .find(|line| {
            let name = line
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .next()
                .unwrap_or("");
            name.replace('_', "-").eq_ignore_ascii_case("nvidia-vfx")
        })
}

/// Constraints.txt lines: pytorch.org profiles append the index family
/// (`torch==2.15.0+cu134`); AMD pins already carry their `+rocm…` build tag
/// and must stay byte-exact, or node child installers would fight the venv.
fn constraint_lines(profile: &torch_profile::Torch) -> Vec<String> {
    let family = profile.index_url.rsplit('/').next().unwrap_or_default();
    profile
        .packages
        .iter()
        .map(|s| {
            if s.contains('+') || family.is_empty() {
                s.clone()
            } else {
                format!("{s}+{family}")
            }
        })
        .collect()
}

// Match the reference installer's backend-specific llama wheels. Never silently
// compile a CPU library for a CUDA plan or depend on a host CMake/toolchain.
/// abetlen wheel family. AMD gets Vulkan (no ROCm/HIP wheels exist; Vulkan runs on the Radeon
/// through the graphics driver). Windows Pascal (CUDA 12.1) also gets Vulkan: the cu121 family has
/// no Windows wheel newer than 0.3.4, and Vulkan needs no CUDA runtime of a matching version.
fn llama_family(profile: &torch_profile::Torch, windows: bool) -> String {
    if profile.index_url == crate::amd::AMD_INDEX_URL {
        return "vulkan".into();
    }
    match profile.cuda.as_deref() {
        None => "cpu".into(),
        Some("12.1") if windows => "vulkan".into(),
        Some(cuda) => {
            let family = format!("cu{}", cuda.replace('.', ""));
            // abtelen publishes CUDA-13 llama wheels only in the cu130 family (no cu134/
            // cu135 — verified 2026-12-14, explicit 404s). CUDA 13.x wheels are minor-
            // version compatible across the family, so newer 13.x Torch profiles resolve
            // to cu130; revisit if abtelen ever publishes a cu134 family.
            if family.starts_with("cu13") && family != "cu130" {
                "cu130".into()
            } else {
                family
            }
        }
    }
}

/// On Windows ARM64, filter out node-pack requirements that have no installable `win_arm64`
/// wheels and cannot build inside the isolated environment:
/// - `amd-adlx`: AMD x86_64-only Windows telemetry SDK (`win_amd64` wheel only, no sdist).
/// - `llama-cpp-python`: no prebuilt `win_arm64` wheel upstream (sdist-only); only local GGUF
///   Prompt Forge/Chat depend on it, so DEAS logs a warning instead of failing the install.
#[cfg_attr(
    not(any(test, all(windows, target_arch = "aarch64"))),
    allow(dead_code)
)]
fn filter_win_arm64_node_requirements(requirements: &str) -> (String, Vec<&'static str>) {
    drop_requirements(requirements, &["amd-adlx", "llama-cpp-python"])
}

/// The requirements without the named packages, and which of them were there.
fn drop_requirements(
    requirements: &str,
    names: &[&'static str],
) -> (String, Vec<&'static str>) {
    let mut kept = Vec::new();
    let mut skipped = Vec::new();
    for line in requirements.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        let name = trimmed
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .next()
            .unwrap_or("")
            .replace('_', "-");
        match names.iter().find(|n| name.eq_ignore_ascii_case(n)) {
            Some(n) if skipped.contains(n) => {}
            Some(n) => skipped.push(*n),
            None => kept.push(line),
        }
    }
    let mut out = kept.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    (out, skipped)
}

fn node_wheel_args(requirements: &str, profile: &torch_profile::Torch) -> Vec<String> {
    llama_wheel_args_for(
        requirements,
        profile,
        cfg!(windows),
        cfg!(all(windows, target_arch = "aarch64")),
    )
}

/// abetlen's wheel index publishes no `win_arm64` wheels at all, so forcing
/// `--only-binary llama-cpp-python` against it would fail the install there;
/// Windows ARM64 leaves llama-cpp-python to the regular index resolution.
fn llama_wheel_args_for(
    requirements: &str,
    profile: &torch_profile::Torch,
    windows: bool,
    win_arm64: bool,
) -> Vec<String> {
    if win_arm64 {
        return Vec::new();
    }
    let needs_llama = requirements.lines().any(|line| {
        let line = line.split('#').next().unwrap_or("").trim();
        let name = line
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
            .next()
            .unwrap_or("");
        name.replace('_', "-")
            .eq_ignore_ascii_case("llama-cpp-python")
    });
    if !needs_llama {
        return Vec::new();
    }
    let family = llama_family(profile, windows);
    let mut args = vec![
        "--only-binary".into(),
        "llama-cpp-python".into(),
        "--index".into(),
        format!("https://abetlen.github.io/llama-cpp-python/whl/{family}"),
    ];
    // Also replaces an AVX-512 build already in the venv, with or without --upgrade.
    if let Some((_, pin)) = LLAMA_PINS.iter().find(|(f, _)| *f == family) {
        args.push((*pin).into());
    }
    args
}

/// DEAS's own checked release is installed, so the range in the node pack must not be given beside
/// it: the pack caps the version for plain ComfyUI (`<0.3.37`), which contradicts the Vulkan and
/// cu121 pins and made every such install unsatisfiable (#132).
fn own_llama_pin(wheel_args: &[String]) -> bool {
    wheel_args
        .last()
        .is_some_and(|arg| arg.starts_with("llama-cpp-python=="))
}

fn cpu_has_avx512() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx512f")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Installed llama-cpp-python: version from its dist-info folder and GPU backend from the libraries
/// it ships (`vulkan`, `cuda` or `cpu`). `None` when the venv has none.
fn installed_llama(root: &Path) -> Option<(String, &'static str)> {
    let mut sites = vec![root.join("venv/Lib/site-packages")];
    sites.extend(
        std::fs::read_dir(root.join("venv/lib"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("python3"))
            .map(|e| e.path().join("site-packages")),
    );
    sites.iter().find_map(|site| {
        let version = std::fs::read_dir(site).ok()?.flatten().find_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_prefix("llama_cpp_python-")?
                .strip_suffix(".dist-info")
                .map(str::to_owned)
        })?;
        let libs: Vec<String> = std::fs::read_dir(site.join("llama_cpp/lib"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
            .collect();
        let has = |part: &str| libs.iter().any(|n| n.contains(part));
        let backend = if has("ggml-vulkan") {
            "vulkan"
        } else if has("ggml-cuda") {
            "cuda"
        } else {
            "cpu"
        };
        Some((version, backend))
    })
}

/// Backend start: an environment installed before the llama-cpp-python pins may hold an AVX-512
/// build (fails on this CPU) or the CPU-only build on AMD/Windows-Pascal (no GPU). Warn, never block.
fn llama_install_warning(plan: &Plan, root: &Path, avx512: bool) -> Option<String> {
    let family = llama_family(plan.torch.as_ref()?, cfg!(windows));
    let pin = LLAMA_PINS
        .iter()
        .find(|(f, _)| *f == family)?
        .1
        .strip_prefix("llama-cpp-python==")?;
    let (version, backend) = installed_llama(root)?;
    let expected = match family.as_str() {
        "vulkan" => "vulkan",
        "cpu" => "cpu",
        _ => "cuda",
    };
    let fix = "run Backend → Upgrade → ComfyUI and node packs once";
    if backend != expected {
        return Some(format!("WARN: llama-cpp-python {version} is the {backend} build, but this environment should use the {expected} build {pin}; local GGUF models in Prompt Forge and Chat do not use the GPU until you {fix}"));
    }
    (version != pin && !avx512).then(|| format!("WARN: llama-cpp-python {version} may need AVX-512, which this processor lacks; if local GGUF models in Prompt Forge or Chat fail with Windows Error 0xc000001d (illegal instruction), {fix} to install {pin}"))
}

/// The self-test's Vulkan line: no loader/driver or no device means local GGUF runs on the CPU.
fn vulkan_warning(probe: &str) -> Option<String> {
    let line = probe.lines().find(|l| l.starts_with("VULKAN_"))?;
    let fix = "install the GPU driver's Vulkan support (Linux: Mesa RADV / mesa-vulkan-drivers and libvulkan1; Windows: the current AMD/NVIDIA driver)";
    if let Some(error) = line.strip_prefix("VULKAN_UNAVAILABLE") {
        return Some(format!("WARN: llama-cpp-python found no Vulkan driver; local GGUF models in Prompt Forge and Chat run on the CPU until you {fix}:{error}"));
    }
    match line.strip_prefix("VULKAN_DEVICES ")?.trim().parse::<u32>() {
        Ok(0) => Some(format!("WARN: llama-cpp-python found no Vulkan GPU; local GGUF models in Prompt Forge and Chat run on the CPU until you {fix}")),
        _ => None,
    }
}

/// Paths DEAS creates itself get an explicit mode. The owned-environment checks
/// (`backend::identity`, `settings_move::safe_dir`) refuse anything group/world writable, while a
/// bare `create_dir`/`fs::write` inherits the process umask - `0002` on distributions with user
/// private groups, where the installer used to reject its own output (issue #50). `0o755` and
/// `0o644` carry no group/other write bit, so any umask can only tighten them further.
#[cfg(unix)]
const OWNED_DIR_MODE: u32 = 0o755;
#[cfg(unix)]
const OWNED_FILE_MODE: u32 = 0o644;

pub(crate) fn create_owned_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(OWNED_DIR_MODE).create(path)
    };
    #[cfg(not(unix))]
    let created = std::fs::create_dir(path);
    created.map_err(|e| e.to_string())
}

pub(crate) fn create_owned_dirs(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(OWNED_DIR_MODE)
            .create(path)
    };
    #[cfg(not(unix))]
    let created = std::fs::create_dir_all(path);
    created.map_err(|e| e.to_string())
}

/// A manifest or constraints file inside the environment. Not atomic, like the `std::fs::write`
/// it replaces: these are written while no other DEAS instance may hold the environment.
pub(crate) fn write_owned_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    #[cfg(unix)]
    let written = (|| -> std::io::Result<()> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(OWNED_FILE_MODE)
            .open(path)?;
        file.write_all(bytes)?;
        file.flush()
    })();
    #[cfg(not(unix))]
    let written = std::fs::write(path, bytes);
    written.map_err(|e| e.to_string())
}

fn prepare_dirs(root: &Path) -> Result<(), String> {
    for folder in ["runtime", "home", "cache", "config", "tmp"] {
        // create_owned_dirs: takeover targets already carry some of these folders.
        create_owned_dirs(&root.join(folder))?;
    }
    Ok(())
}
/// A stopped install's venv is kept only when every package step had finished and the new plan
/// installs the same things; otherwise it is built again from the download cache.
fn resumable_venv(old: &Plan, plan: &Plan, last: &progress::Progress) -> bool {
    let packages = |plan: &Plan| {
        serde_json::json!([
            plan.torch,
            plan.request.backend,
            plan.request.features,
            plan.request.options,
            plan.request.comfy_ref,
            plan.request.nodepack_ref,
            plan.gguf_ref,
            plan.preview_ref
        ])
    };
    last.step == "verify" && packages(old) == packages(plan)
}
async fn provision(
    plan: &Plan,
    git: Option<PathBuf>,
    unfinished: Option<Unfinished>,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    if let Some(expected) = &plan.hardware {
        let amd = matches!(plan.request.backend, Backend::Amd);
        let actual = if amd {
            crate::amd::probe_amd()?
        } else {
            // Multi-GPU hosts: find the exact planned card by UUID, never guess.
            torch_profile::probe_all()?
                .into_iter()
                .find(|gpu| gpu.uuid == expected.uuid)
                .ok_or_else(|| {
                    format!(
                        "NVIDIA_GPU: planned GPU {} ({}) is no longer visible; create a new plan",
                        expected.name, expected.uuid
                    )
                })?
        };
        if actual.uuid != expected.uuid
            || actual.compute_capability != expected.compute_capability
            || actual.driver_version != expected.driver_version
        {
            return Err(format!(
                "{}_GPU: hardware/driver changed since confirmation; create a new plan (target not touched)",
                if amd { "AMD" } else { "NVIDIA" }
            ));
        }
    }
    let takeover = plan.request.takeover;
    let root = if unfinished.is_some() {
        validate_unfinished(&plan.request)?
    } else if takeover {
        validate_takeover(&plan.request, false)?
    } else {
        validate_target(&plan.request.storage_path)?
    };
    cancelled(cancel)?;
    let mut run_state = progress::Run {
        root: root.clone(),
        progress: progress::Progress::new("install"),
        in_place: unfinished.is_some(),
        ..Default::default()
    };
    let mut keep_venv = false;
    let mut kept_uv = None;
    match unfinished {
        Some(Unfinished::Clean) => {
            log(inner, "Starting the unfinished installation over".into());
            let target = root.clone();
            tauri::async_runtime::spawn_blocking(move || progress::wipe(&target, takeover))
                .await
                .map_err(|e| e.to_string())??;
        }
        Some(Unfinished::Resume) => {
            let (old, last) = progress::unfinished(&root)
                .ok_or("The unfinished installation changed; check the folder again")?;
            log(
                inner,
                format!(
                    "Continuing the unfinished installation; it stopped at: {}",
                    if last.step.is_empty() {
                        "unknown"
                    } else {
                        &last.step
                    }
                ),
            );
            keep_venv = resumable_venv(&old, plan, &last) && root.join(VENV_PYTHON).is_file();
            run_state.reuse = last.revisions.clone();
            if old.request.comfy_ref != plan.request.comfy_ref {
                run_state.reuse.remove("comfy");
            }
            if old.request.nodepack_ref != plan.request.nodepack_ref {
                run_state.reuse.remove("nodes");
            }
            run_state.progress.revisions = run_state.reuse.clone();
            kept_uv = last.uv_sha256.filter(|sha| {
                std::fs::read(root.join(MANAGED_UV))
                    .is_ok_and(|bytes| format!("{:x}", Sha256::digest(bytes)) == *sha)
            });
        }
        None => {}
    }
    if unfinished.is_some() || takeover {
        progress::clear_git_locks(&root);
    }
    if unfinished.is_none() && !takeover {
        // Exclusive claim; never accept a target introduced after planning.
        create_owned_dir(&root).map_err(|e| format!("Cannot claim new target: {e}"))?;
    }
    run_state.progress.uv_sha256 = kept_uv.clone();
    run_state.save();
    lock(inner).run = Some(run_state);
    prepare_dirs(&root)?;
    match &plan.request.folders {
        Some(folders) => {
            crate::settings::write(&root, folders.clone())?;
        }
        // The stopped install may have written folders that are no longer chosen.
        None if unfinished.is_some() && root.join(crate::settings::FILE).exists() => {
            crate::settings::write(&root, crate::settings::Folders::default())?;
        }
        None => {}
    }
    write_owned_file(
        &root.join("deas-plan.json"),
        &serde_json::to_vec_pretty(plan).map_err(|e| e.to_string())?,
    )?;
    let git = &ensure_git(git, &root, inner, cancel).await?;
    if plan.request.wants_nodepack() {
        check_nodepack_ref(git, plan.request.nodepack_ref(), &root, inner, cancel).await?;
    }
    step(inner, "uv");
    let uv = if kept_uv.is_some() {
        log(
            inner,
            "Kept the verified uv of the unfinished installation".into(),
        );
        root.join(MANAGED_UV)
    } else {
        let uv = bootstrap(&root, inner, cancel).await?;
        let bytes = std::fs::read(&uv).map_err(|e| e.to_string())?;
        if let Some(run) = &mut lock(inner).run {
            run.progress.uv_sha256 = Some(format!("{:x}", Sha256::digest(bytes)));
            run.save();
        }
        uv
    };
    step(inner, "python");
    run(
        &uv,
        &["python", "install", "--managed-python", "--no-bin", "3.12"],
        &root,
        &root,
        inner,
        cancel,
    )
    .await?;
    step(inner, "comfy");
    let comfy = root.join("ComfyUI");
    let revision = fetch(
        "comfy",
        git,
        COMFY,
        &plan.request.comfy_ref,
        &comfy,
        &root,
        inner,
        cancel,
    )
    .await?;
    packages(
        plan,
        git,
        &root,
        &uv,
        &comfy,
        revision,
        plan.request.nodepack_ref(),
        !keep_venv,
        true,
        inner,
        cancel,
    )
    .await?;
    log(inner,"Provisioning checks succeeded; backend is not launched and generation readiness is not verified".into());
    Ok(())
}
/// Upgrade or reinstall an existing owned environment in place: ComfyUI and nodepack are
/// fetched again, packages upgraded within the planned Torch profile, then re-verified.
/// Models, inputs, outputs, workflows and settings are left untouched.
async fn update(
    plan: &Plan,
    git: Option<PathBuf>,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
    reinstall: bool,
    scope: UpdateScope,
    back: Option<&previous::Previous>,
) -> Result<(), String> {
    let root = dunce::canonicalize(&plan.request.storage_path).map_err(|e| e.to_string())?;
    let uv = root.join(MANAGED_UV);
    if !uv.is_file() || !root.join("ComfyUI/.git").is_dir() {
        return Err("Environment is missing its managed uv or ComfyUI checkout".into());
    }
    cancelled(cancel)?;
    let before = progress::read(&root);
    if before.is_some() {
        progress::clear_git_locks(&root);
    }
    let mut run_state = progress::Run {
        root: root.clone(),
        progress: progress::Progress::new(match scope {
            UpdateScope::Torch => "torch",
            UpdateScope::Previous => "previous",
            UpdateScope::Comfy if reinstall => "reinstall",
            UpdateScope::Comfy => "update",
        }),
        before,
        ..Default::default()
    };
    run_state.save();
    lock(inner).run = Some(run_state);
    let git = &ensure_git(git, &root, inner, cancel).await?;
    let comfy = root.join("ComfyUI");
    let sources = scope != UpdateScope::Torch;
    if scope == UpdateScope::Comfy && plan.request.wants_nodepack() {
        check_nodepack_ref(git, plan.request.nodepack_ref(), &root, inner, cancel).await?;
    }
    // A PyTorch update keeps the current ComfyUI and node-pack checkouts.
    if let Some(back) = back {
        let name = |core: &previous::Core| {
            let short = &core.revision[..8];
            format!("ComfyUI {} ({short})", core.version)
        };
        log(
            inner,
            format!("Going back: {} -> {}", name(&back.from), name(&back.to)),
        );
    }
    let revision = if sources {
        step(inner, "comfy");
        checkout(
            git,
            COMFY,
            back.map_or(plan.request.comfy_ref.as_str(), |b| &b.to.revision),
            &comfy,
            &root,
            inner,
            cancel,
        )
        .await?
    } else {
        head(git, &comfy, &root, inner, cancel).await?
    };
    packages(
        plan,
        git,
        &root,
        &uv,
        &comfy,
        revision,
        back.and_then(|b| b.nodepack.as_deref())
            .unwrap_or(plan.request.nodepack_ref()),
        reinstall,
        sources,
        inner,
        cancel,
    )
    .await?;
    persist_updated_plan(plan)?;
    log(
        inner,
        if reinstall {
            "Reinstallation checks succeeded; generation readiness is not verified"
        } else {
            "Upgrade checks succeeded; generation readiness is not verified"
        }
        .into(),
    );
    Ok(())
}
/// The NVIDIA win_arm64 index only carries the `+cu135` Torch wheels; it is never
/// the AMD index and never a download.pytorch.org family index.
fn uses_nvidia_arm64_index(selected: &torch_profile::Torch) -> bool {
    selected.index_url == torch_profile::NVIDIA_WIN_ARM64_INDEX_URL
}
/// The exact `uv pip install` arguments for the Torch trio. AMD keeps PyPI as the
/// default index (`--index`) with isolation off; the win_arm64 profile keeps PyPI
/// default too so pure-Python dependencies still resolve, while `--index-strategy
/// unsafe-best-match` stops plain PyPI `torch` from shadowing the `+cu135` pins;
/// every other profile replaces the default index outright (`--index-url`).
fn torch_install_args<'a>(
    py: &'a str,
    selected: &'a torch_profile::Torch,
    backend: &Backend,
) -> Vec<&'a str> {
    let mut args = vec!["pip", "install", "--python", py];
    match backend {
        Backend::Amd => {
            // ROCm's meta-package is source-only (setuptools.build_meta): the build
            // prereq precedes the Torch install and comes from PyPI, never AMD's index.
            args.extend([
                "--index",
                selected.index_url.as_str(),
                "--no-build-isolation",
            ]);
        }
        _ if uses_nvidia_arm64_index(selected) => {
            args.extend([
                "--index",
                selected.index_url.as_str(),
                "--index-strategy",
                "unsafe-best-match",
            ]);
        }
        _ => args.extend(["--index-url", selected.index_url.as_str()]),
    }
    args.extend(selected.packages.iter().map(String::as_str));
    args
}
/// Extra `uv pip install` flags for the requirements-style installs that pass the
/// selected index via `--index`: on the win_arm64 index, plain PyPI `torch` must not
/// shadow the `+cu135` pins, so uv keeps PyPI as a fallback and prefers best matches.
fn nvidia_arm64_index_strategy(selected: &torch_profile::Torch) -> Vec<&'static str> {
    if uses_nvidia_arm64_index(selected) {
        vec!["--index-strategy", "unsafe-best-match"]
    } else {
        Vec::new()
    }
}
#[allow(clippy::too_many_arguments)]
async fn packages(
    plan: &Plan,
    git: &Path,
    root: &Path,
    uv: &Path,
    comfy: &Path,
    revision: String,
    nodepack_ref: &str,
    fresh_venv: bool,
    // false: install against the existing checkouts without upgrading other packages.
    upgrade: bool,
    inner: &Arc<Mutex<Inner>>,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    step(inner, "venv");
    let venv = root.join("venv");
    let python = root.join(VENV_PYTHON);
    if fresh_venv {
        if let Ok(meta) = std::fs::symlink_metadata(&venv) {
            if !meta.is_dir() {
                return Err("venv is not a directory; refusing to replace it".into());
            }
            log(
                inner,
                "Removing the existing venv for a clean reinstall".into(),
            );
            std::fs::remove_dir_all(&venv).map_err(|e| format!("Cannot remove old venv: {e}"))?;
        }
        run(
            uv,
            &[
                "venv",
                "--managed-python",
                "--python",
                "3.12",
                venv.to_str().ok_or("Path must be UTF-8")?,
            ],
            root,
            root,
            inner,
            cancel,
        )
        .await?;
        own_interpreter(root, &python)?;
    } else if !python.is_file() {
        return Err("The environment has no venv; use Re-run installation".into());
    }
    let py = python.to_str().ok_or("Python path must be UTF-8")?;
    let constraint = root.join("constraints.txt");
    let selected = plan.torch.as_ref().ok_or("Missing planned Torch profile")?;
    write_owned_file(
        &constraint,
        constraint_lines(selected).join("\n").as_bytes(),
    )?;
    step(inner, "torch");
    if matches!(plan.request.backend, Backend::Amd) {
        // ROCm's meta-package is source-only (setuptools.build_meta): the build
        // prereq precedes the Torch install and comes from PyPI, never AMD's index.
        run(
            uv,
            &[
                "pip",
                "install",
                "--python",
                py,
                "--only-binary",
                "setuptools",
                "--no-deps",
                "setuptools>=70.2.0",
            ],
            root,
            root,
            inner,
            cancel,
        )
        .await?;
    }
    let torch_args = torch_install_args(py, selected, &plan.request.backend);
    run(uv, &torch_args, root, root, inner, cancel).await?;
    if let Some(triton) = triton_package(plan, cfg!(windows)) {
        // PyPI wheel only; the Torch constraints keep the trio from moving.
        log(
            inner,
            format!("Installing {triton} (Triton for Torch Compile and Triton-based nodes)"),
        );
        run(
            uv,
            &[
                "pip",
                "install",
                "--python",
                py,
                "--only-binary",
                ":all:",
                triton,
            ],
            root,
            root,
            inner,
            cancel,
        )
        .await
        .map_err(|e| format!("Triton for Windows ({triton}) failed: {e}"))?;
    }
    step(inner, "requirements");
    let mut args = vec![
        "pip",
        "install",
        "--python",
        py,
        "--index",
        &selected.index_url,
    ];
    args.extend(nvidia_arm64_index_strategy(selected));
    if upgrade {
        args.push("--upgrade");
    }
    args.extend(["-r", "requirements.txt"]);
    run(uv, &args, comfy, root, inner, cancel).await?;
    if plan.request.options.ffmpeg && cfg!(windows) {
        // The wheel used on Linux has no ffprobe, which most of DEAS's media tools need.
        step(inner, "ffmpeg");
        if crate::managed_tools::backend_path(root).is_none() {
            fetch_tool(&crate::managed_tools::FFMPEG, root, inner, cancel).await?;
        }
    } else if plan.request.options.ffmpeg {
        step(inner, "ffmpeg");
        run(
            uv,
            &["pip", "install", "--python", py, "imageio-ffmpeg"],
            comfy,
            root,
            inner,
            cancel,
        )
        .await?;
        run(
            python.as_path(),
            &["-c", "import imageio_ffmpeg,os,shutil,sys;b=imageio_ffmpeg.get_ffmpeg_exe();d=os.path.join(sys.prefix,'Scripts' if os.name=='nt' else 'bin');shutil.copy2(b,os.path.join(d,'ffmpeg.exe' if os.name=='nt' else 'ffmpeg'))"],
            root,
            root,
            inner,
            cancel,
        )
        .await?;
    }
    let mut gguf_revision = None;
    let mut hyperflow_revision = None;
    let mut dials_revision = None;
    // Legacy immutable plans keep their original dependency scope.
    if let Some(reference) = plan.gguf_ref.as_deref() {
        if reference.len() != 40 || !reference.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid immutable ComfyUI-GGUF revision".into());
        }
        step(inner, "gguf");
        let node = node_target(comfy, "ComfyUI-GGUF")?;
        if node.join(".git").exists() {
            crate::backend::read_owned(&node.join(".git/config"), 1024 * 1024)?;
        }
        create_owned_dirs(&comfy.join("custom_nodes"))?;
        let fetched = if upgrade {
            fetch("gguf", git, GGUF, reference, &node, root, inner, cancel).await?
        } else {
            head(git, &node, root, inner, cancel).await?
        };
        if fetched != reference {
            return Err("ComfyUI-GGUF revision does not match the pinned source".into());
        }
        validate_gguf_sources(&node, reference)?;
        let mut args = vec![
            "pip",
            "install",
            "--python",
            py,
            "--index",
            selected.index_url.as_str(),
        ];
        args.extend(nvidia_arm64_index_strategy(selected));
        args.extend(["-r", "requirements.txt"]);
        run(uv, &args, &node, root, inner, cancel)
            .await
            .map_err(|e| format!("Required ComfyUI-GGUF dependencies failed: {e}"))?;
        // The HyperFlow Flash node pack rides the same step; it needs no pip install of its
        // own (requirements.txt pins `gguf`, which the step above just installed).
        let hyperflow = node_target(comfy, "ComfyUI-HyperFlow-Flash")?;
        let hyperflow_fetched = if upgrade || !hyperflow.join(".git").exists() {
            fetch(
                "hyperflow",
                git,
                HYPERFLOW,
                HYPERFLOW_REVISION,
                &hyperflow,
                root,
                inner,
                cancel,
            )
            .await?
        } else {
            head(git, &hyperflow, root, inner, cancel).await?
        };
        if hyperflow_fetched != HYPERFLOW_REVISION {
            return Err("ComfyUI-HyperFlow-Flash revision does not match the pinned source".into());
        }
        // The Dial Rack pack rides the same step too. It has no requirements of its own, and it is not
        // part of the verify probe: an environment stays usable if the experimental pack fails to load.
        let dials = node_target(comfy, "ComfyUI-Dials")?;
        let dials_fetched = if upgrade || !dials.join(".git").exists() {
            fetch(
                "dials",
                git,
                DIALS,
                DIALS_REVISION,
                &dials,
                root,
                inner,
                cancel,
            )
            .await?
        } else {
            head(git, &dials, root, inner, cancel).await?
        };
        if dials_fetched != DIALS_REVISION {
            return Err("ComfyUI-Dials revision does not match the pinned source".into());
        }
        gguf_revision = Some(fetched);
        hyperflow_revision = Some(hyperflow_fetched);
        dials_revision = Some(dials_fetched);
    }
    let mut preview_revision = None;
    if let Some(reference) = plan.preview_ref.as_deref() {
        if reference != KJNODES_REVISION {
            return Err("Unsupported immutable ComfyUI-KJNodes revision".into());
        }
        step(inner, "preview");
        let node = node_target(comfy, "ComfyUI-KJNodes")?;
        create_owned_dirs(&comfy.join("custom_nodes"))?;
        let fetched = if upgrade {
            fetch(
                "preview", git, KJNODES, reference, &node, root, inner, cancel,
            )
            .await?
        } else {
            head(git, &node, root, inner, cancel).await?
        };
        if fetched != reference {
            return Err("ComfyUI-KJNodes revision does not match the pinned source".into());
        }
        validate_preview_sources(&node, reference)?;
        let mut args = vec![
            "pip",
            "install",
            "--python",
            py,
            "--index",
            selected.index_url.as_str(),
        ];
        args.extend(nvidia_arm64_index_strategy(selected));
        args.extend(["-r", "requirements.txt"]);
        run(uv, &args, &node, root, inner, cancel)
            .await
            .map_err(|e| format!("Required ComfyUI-KJNodes dependencies failed: {e}"))?;
        preview_revision = Some(fetched);
    }
    let mut node_revision = None;
    let nodepack_since = previous::nodepack_since(root, plan.request.nodepack_ref());
    if plan.request.wants_nodepack() {
        step(inner, "nodes");
        let nodes = comfy.join("custom_nodes");
        if !nodes.exists() {
            create_owned_dir(&nodes)?;
        }
        let node = nodes.join("ComfyUI-DaSiWa-Nodes");
        node_revision = Some(if upgrade {
            fetch(
                "nodes",
                git,
                NODEPACK,
                nodepack_ref,
                &node,
                root,
                inner,
                cancel,
            )
            .await
            .map_err(|e| format!("DaSiWa node pack \"{nodepack_ref}\" could not be fetched: {e}"))?
        } else {
            head(git, &node, root, inner, cancel).await?
        });
        if node.join("requirements.txt").is_file() {
            let requirements = std::fs::read_to_string(node.join("requirements.txt"))
                .map_err(|e| format!("Cannot read required node dependencies: {e}"))?;
            if let Some(requirement) = nvidia_vfx_requirement(&requirements) {
                run(
                    uv,
                    &[
                        "pip",
                        "install",
                        "--python",
                        py,
                        "--index",
                        "https://pypi.nvidia.com/",
                        "--only-binary",
                        "nvidia-vfx",
                        requirement,
                    ],
                    &node,
                    root,
                    inner,
                    cancel,
                )
                .await
                .map_err(|e| format!("Required NVIDIA VFX wheel installation failed: {e}"))?;
            }
            let wheel_args = node_wheel_args(&requirements, selected);
            let mut req_path = "requirements.txt".to_owned();
            if cfg!(all(windows, target_arch = "aarch64")) {
                let (filtered, skipped) = filter_win_arm64_node_requirements(&requirements);
                if !skipped.is_empty() {
                    let filtered_file = root.join("runtime/nodepack-requirements.txt");
                    write_owned_file(&filtered_file, filtered.as_bytes())?;
                    req_path = filtered_file
                        .to_str()
                        .ok_or("Filtered requirements path must be UTF-8")?
                        .to_owned();
                    if skipped.contains(&"amd-adlx") {
                        log(
                            inner,
                            "INFO: skipped amd-adlx on Windows ARM64 (AMD x86_64-only Windows telemetry wheel)".into(),
                        );
                    }
                    if skipped.contains(&"llama-cpp-python") {
                        log(
                            inner,
                            "WARN: skipped llama-cpp-python on Windows ARM64 (no prebuilt win_arm64 wheel); local GGUF models in Prompt Forge and Chat will be unavailable, everything else works".into(),
                        );
                    }
                }
            } else if own_llama_pin(&wheel_args) {
                let (rest, _) = drop_requirements(&requirements, &["llama-cpp-python"]);
                let file = root.join("runtime/nodepack-requirements.txt");
                write_owned_file(&file, rest.as_bytes())?;
                req_path = file
                    .to_str()
                    .ok_or("Filtered requirements path must be UTF-8")?
                    .to_owned();
            }
            let mut args = vec![
                "pip",
                "install",
                "--python",
                py,
                "--index",
                &selected.index_url,
            ];
            args.extend(nvidia_arm64_index_strategy(selected));
            args.extend(wheel_args.iter().map(String::as_str));
            if upgrade {
                args.push("--upgrade");
            }
            args.extend(["-r", req_path.as_str()]);
            run(uv, &args, &node, root, inner, cancel)
                .await
                .map_err(|e| format!("Required node dependencies failed (llama-cpp-python requires a matching backend wheel; no source/CPU fallback): {e}"))?;
            if !wheel_args.is_empty() {
                // Only local GGUF Prompt Forge/Chat depend on it: warn, do not fail the install.
                let probe = run_with_timeout(
                    &python,
                    &["-I", "-c", LLAMA_CPU_PROBE],
                    &node,
                    root,
                    inner,
                    cancel,
                    Duration::from_secs(60),
                )
                .await;
                cancelled(cancel)?;
                match probe {
                    Err(e) => log(inner, format!("WARN: llama-cpp-python's CPU library failed its self-test (usually a processor without AVX2/FMA/F16C); local GGUF models in Prompt Forge and Chat will not work, everything else does: {e}")),
                    Ok(out) => {
                        if let Some(warning) = vulkan_warning(&out) {
                            log(inner, warning);
                        }
                    }
                }
            }
        }
    }
    step(inner, "verify");
    let profile_json = serde_json::to_string(selected).map_err(|e| e.to_string())?;
    let hardware_json = serde_json::to_string(&plan.hardware).map_err(|e| e.to_string())?;
    let backend_id = match plan.request.backend {
        Backend::Cpu => "cpu",
        Backend::Nvidia => "nvidia",
        Backend::Amd => "amd",
        Backend::Intel => "intel",
    };
    let launch_env = verify_env(plan, root, inner);
    let versions = run_with_env(
        &python,
        &[
            "-I",
            "-c",
            FRAMEWORK_PROBE,
            root.join("runtime/python")
                .to_str()
                .ok_or("Managed Python path must be UTF-8")?,
            &profile_json,
            &hardware_json,
            backend_id,
        ],
        comfy,
        root,
        inner,
        cancel,
        Duration::from_secs(3600),
        &launch_env,
    )
    .await?;
    let triton_version = if triton_expected(plan) {
        let version = run(
            &python,
            &["-I", "-c", "import triton;print(triton.__version__)"],
            comfy,
            root,
            inner,
            cancel,
        )
        .await
        .map_err(|e| format!("Triton import failed for this GPU profile: {e}"))?;
        Some(version.trim().to_string())
    } else {
        None
    };
    run_with_env(
        &python,
        &[
            "-c",
            COMFY_PROBE,
            backend_id,
            if node_revision.is_some() {
                "nodes"
            } else {
                "core"
            },
            if gguf_revision.is_some() {
                "gguf"
            } else {
                "legacy"
            },
            if preview_revision.is_some() {
                "preview"
            } else {
                "legacy"
            },
        ],
        comfy,
        root,
        inner,
        cancel,
        // Cold first import on Windows can trigger Defender cloud-delivered protection
        // lookups on newly extracted Torch/ComfyUI/nodepack DLLs and PYDs, which can
        // exceed 300s on a fresh install before Defender caches the binary hashes.
        Duration::from_secs(if cfg!(windows) { 600 } else { 120 }),
        &launch_env,
    )
    .await?;
    cancelled(cancel)?;
    let manifest = serde_json::json!({"planId":plan.id,"comfyRevision":revision,"nodepackRevision":node_revision,"nodepackRef":plan.request.nodepack_ref(),"nodepackRefSince":nodepack_since,"ggufRevision":gguf_revision,"hyperflowRevision":hyperflow_revision,"dialsRevision":dials_revision,"previewRevision":preview_revision,"tritonVersion":triton_version,"backend":plan.request.backend,"hardware":plan.hardware,"torchProfile":selected,"python":py,"versions":versions.trim(),"generationReady":false});
    write_owned_file(
        &root.join("deas-install.json"),
        &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn certifi_bundle_is_offered_only_when_the_venv_ships_it() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(certifi_bundle(root.path()), None);
        let bundle = root
            .path()
            .join("venv")
            .join("Lib")
            .join("site-packages")
            .join("certifi")
            .join("cacert.pem");
        std::fs::create_dir_all(bundle.parent().unwrap()).unwrap();
        std::fs::write(&bundle, "pem").unwrap();
        assert_eq!(certifi_bundle(root.path()), Some(bundle));
    }
    include!("install_amd_tests.rs");
    include!("install_gguf_tests.rs");
    include!("install_preview_tests.rs");
    include!("install_update_tests.rs");
    include!("install_resume_tests.rs");

    // Issue #50: paths DEAS writes itself must carry an explicit mode, because the owned
    // environment checks refuse anything group/world writable and a bare create inherits the
    // process umask. The mask is derived here from a plain create (a test must never change the
    // process umask: cargo test runs tests in threads of one process), which makes the expected
    // bits exact on a 0002 host as well as on a 0022 one.
    #[cfg(unix)]
    #[test]
    fn owned_creates_carry_an_explicit_mode_under_any_umask() {
        use std::os::unix::fs::MetadataExt;
        let tmp = tempfile::tempdir().unwrap();
        let probe = tmp.path().join("probe");
        std::fs::create_dir(&probe).unwrap();
        let mask = std::fs::metadata(&probe).unwrap().mode() & 0o777; // 0o777 & !umask
        let dir = tmp.path().join("environment");
        create_owned_dir(&dir).unwrap();
        let nested = tmp.path().join("environment/ComfyUI/custom_nodes");
        create_owned_dirs(&nested).unwrap();
        let file = tmp.path().join("deas-plan.json");
        write_owned_file(&file, b"{}").unwrap();
        for (path, want) in [(&dir, 0o755), (&nested, 0o755), (&file, 0o644)] {
            let mode = std::fs::metadata(path).unwrap().mode();
            assert_eq!(mode & 0o777, want & mask, "{}", path.display());
            assert_eq!(mode & 0o022, 0, "{}", path.display());
        }
        assert!(create_owned_dir(&dir).is_err(), "must stay exclusive");
    }

    #[test]
    fn git_lookup_skips_unusable_candidates_and_preserves_native_paths() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let usable = root.path().join("日本語 git tools");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&usable).unwrap();
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(first.join(name), "not executable").unwrap();
            std::fs::set_permissions(first.join(name), std::fs::Permissions::from_mode(0o600))
                .unwrap();
        }
        #[cfg(windows)]
        std::fs::create_dir(first.join(name)).unwrap();
        let git = usable.join(name);
        std::fs::write(&git, "fixture executable").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let paths = std::env::join_paths([first, usable]).unwrap();
        assert_eq!(
            crate::managed_tools::in_path("git", &paths),
            Some(dunce::canonicalize(git).unwrap())
        );
    }

    /// Pairing froze DEAS for good and was not found again after a restart (until 0.5.0).
    #[test]
    fn a_paired_machine_is_connected_now_and_after_a_restart_without_showing_the_code() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                let node = serde_json::json!({"input":{"required":{}},"output":[],"category":"x"});
                let body = if head.contains("/api/object_info") {
                    serde_json::json!({"MiniMaxH3Director":node,"MiniMaxH3DirectorGuide":node})
                } else {
                    serde_json::json!({"system":{"comfyui_version":"0.50.0"},"devices":[]})
                }
                .to_string();
                let status = if head.contains("x-deas-token: my-own-code") { "200 OK" } else { "401 No" };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let pair = |root: &Path, code: &str| {
            let engine = Engine::default();
            let mut wanted = request(root);
            wanted.remote = Some(Remote {
                url: url.clone(),
                token: Some(code.into()),
            });
            let plan = engine.plan(wanted).unwrap();
            assert_eq!(engine.start(&plan.id, true).unwrap().state, "running");
            for _ in 0..200 {
                if engine.installation_idle() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let status = lock(&engine.inner).status.clone();
            (engine, status)
        };
        let wrong = scratch();
        let (engine, status) = pair(wrong.path(), "wrong-code");
        assert_eq!(status.state, "failed");
        assert!(status.error.unwrap().contains("401"));
        assert!(engine.info().remote.is_none() && !wrong.path().join("new").exists());

        let tmp = scratch();
        let (engine, status) = pair(tmp.path(), "my-own-code");
        assert_eq!((status.state.as_str(), status.error), ("succeeded", None));
        let reach = |engine: &Engine| {
            let remote = engine.info().remote.expect("connected");
            assert_eq!(remote.url, url);
            let info = serde_json::to_string(&engine.info()).unwrap();
            assert!(!info.contains("my-own-code"));
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let url = format!("{}/api/object_info", remote.endpoint);
                reqwest::get(url).await.unwrap().status().as_u16()
            })
        };
        assert_eq!(reach(&engine), 200);

        let again = Engine::default();
        let mut open = request(tmp.path());
        open.storage_path = tmp.path().join("new").to_str().unwrap().into();
        let plan = again.plan(open).unwrap();
        assert!(!serde_json::to_string(&plan).unwrap().contains("my-own-code"));
        assert!(plan.reopen_id.is_some() && plan.request.remote.is_some());
        assert_eq!(again.open_existing(&plan.id, true).unwrap().state, "succeeded");
        assert_eq!(reach(&again), 200);
        assert!(again.backend_start().is_err());
    }

    fn scratch() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }
    fn request(root: &Path) -> Request {
        Request {
            storage_path: root.join("new").to_str().unwrap().into(),
            backend: Backend::Cpu,
            remote: None,
            features: vec!["installer".into()],
            options: Options::default(),
            comfy_ref: "master".into(),
            nodepack_ref: None,
            folders: None,
            takeover: false,
        }
    }
    fn assert_baseline_platform_support(plan: &Plan) {
        #[cfg(all(any(target_os = "linux", windows), target_arch = "x86_64"))]
        assert!(plan.can_execute, "{:?}", plan.unsupported_options);

        // Windows ARM64 is a supported platform, but only for the NVIDIA backend:
        // the CPU baseline has no win_arm64 torchaudio wheel upstream.
        #[cfg(all(windows, target_arch = "aarch64"))]
        {
            assert!(!plan.can_execute);
            assert!(!plan
                .unsupported_options
                .iter()
                .any(|option| option.starts_with("platform:")));
            assert!(plan
                .unsupported_options
                .iter()
                .any(|option| option.starts_with("backend:Cpu")));
        }

        #[cfg(not(any(
            all(any(target_os = "linux", windows), target_arch = "x86_64"),
            all(windows, target_arch = "aarch64")
        )))]
        {
            assert!(!plan.can_execute);
            assert!(plan
                .unsupported_options
                .iter()
                .any(|option| option.starts_with("platform:")));
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn managed_interpreter_is_copied_not_external_or_symlinked() {
        let tmp = scratch();
        std::fs::create_dir_all(tmp.path().join("runtime/python")).unwrap();
        std::fs::create_dir_all(tmp.path().join("venv/bin")).unwrap();
        let managed = tmp.path().join("runtime/python/python");
        std::fs::write(&managed, "owned interpreter").unwrap();
        let py = tmp.path().join("venv/bin/python");
        std::os::unix::fs::symlink(&managed, &py).unwrap();
        own_interpreter(tmp.path(), &py).unwrap();
        assert!(!std::fs::symlink_metadata(&py)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(std::fs::read_to_string(&py).unwrap(), "owned interpreter");
        std::fs::remove_file(&py).unwrap();
        std::os::unix::fs::symlink("/usr/bin/python3", &py).unwrap();
        assert!(own_interpreter(tmp.path(), &py).is_err());
    }
    #[test]
    fn optional_folders_are_validated_and_held_in_the_plan_without_writes() {
        let tmp = scratch();
        let models = scratch();
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.folders = Some(crate::settings::Folders {
            models: Some(models.path().to_str().unwrap().into()),
            ..Default::default()
        });
        let plan = engine.plan(r.clone()).unwrap();
        r.folders.as_mut().unwrap().models = Some("relative".into());
        assert!(engine.plan(r).is_err());
        assert_eq!(
            plan.request.folders.as_ref().unwrap().models.as_deref(),
            models.path().to_str()
        );
        assert!(!tmp.path().join("new").exists());
        assert!(!models.path().join(crate::settings::FILE).exists());
        assert!(engine.folders_idle());
        lock(&engine.inner).status.state = "running".into();
        assert!(!engine.folders_idle());
    }
    #[test]
    fn interrupted_install_folder_says_so_for_reopen_and_takeover() {
        // provision() writes deas-plan.json before any download and deas-install.json last.
        let tmp = scratch();
        std::fs::create_dir(tmp.path().join("ComfyUI")).unwrap();
        std::fs::write(tmp.path().join("ComfyUI/main.py"), "fixture").unwrap();
        std::fs::write(tmp.path().join("deas-plan.json"), "{}").unwrap();
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        assert_eq!(engine.plan(r.clone()).unwrap_err(), UNFINISHED_INSTALL);
        r.takeover = true;
        assert_eq!(engine.plan(r).unwrap_err(), UNFINISHED_INSTALL);
        assert!(tmp.path().join("deas-plan.json").exists());
    }

    #[test]
    fn an_unfinished_adoption_never_says_the_folder_may_be_deleted() {
        let tmp = scratch();
        std::fs::create_dir_all(tmp.path().join("ComfyUI/.git")).unwrap();
        std::fs::write(tmp.path().join("ComfyUI/main.py"), "fixture").unwrap();
        std::fs::write(
            tmp.path().join("deas-plan.json"),
            r#"{"request":{"takeover":true}}"#,
        )
        .unwrap();
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        for takeover in [false, true] {
            r.takeover = takeover;
            let error = engine.plan(r.clone()).unwrap_err();
            assert_eq!(error, LOST_ADOPTION, "takeover={takeover}");
        }
        // The setup page answers this phrase with a new folder and "you can delete the old one".
        assert!(!LOST_ADOPTION.contains("unfinished DEAS installation"));

        // A record that can be continued says so, and lets the setup page load it.
        std::fs::remove_file(tmp.path().join("deas-plan.json")).unwrap();
        let plan = engine.plan(r.clone()).unwrap();
        std::fs::write(
            tmp.path().join("deas-plan.json"),
            serde_json::to_vec(&plan).unwrap(),
        )
        .unwrap();
        for takeover in [false, true] {
            r.takeover = takeover;
            let error = engine.plan(r.clone()).unwrap_err();
            assert_eq!(error, UNFINISHED_ADOPTION, "takeover={takeover}");
        }
        assert!(UNFINISHED_ADOPTION.contains("unfinished DEAS installation"));
        r.takeover = true;
        assert!(engine.plan_for(r, Some(Unfinished::Resume)).is_ok());
    }

    #[test]
    fn adopting_a_folder_without_git_is_refused_before_anything_is_written() {
        for repo in ["ComfyUI", "ComfyUI/custom_nodes/ComfyUI-KJNodes"] {
            let tmp = scratch();
            std::fs::create_dir_all(tmp.path().join("ComfyUI/models")).unwrap();
            std::fs::write(tmp.path().join("ComfyUI/main.py"), "").unwrap();
            if repo != "ComfyUI" {
                std::fs::create_dir(tmp.path().join("ComfyUI/.git")).unwrap();
                std::fs::create_dir_all(tmp.path().join(repo)).unwrap();
            }
            let engine = Engine::default();
            let mut r = request(tmp.path());
            r.storage_path = tmp.path().to_str().unwrap().into();
            r.takeover = true;
            let error = engine.plan(r.clone()).unwrap_err();
            assert!(error.starts_with(repo) && error.contains(".git"), "{error}");
            assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
            std::fs::create_dir(tmp.path().join(repo).join(".git")).unwrap();
            assert!(engine.plan(r).is_ok(), "{repo} with git is accepted");
        }
        // The DaSiWa nodes are only checked out for a feature that needs them.
        let tmp = scratch();
        let nodes = tmp.path().join(NODEPACK_FOLDER);
        std::fs::create_dir_all(&nodes).unwrap();
        std::fs::create_dir(tmp.path().join("ComfyUI/.git")).unwrap();
        std::fs::write(tmp.path().join("ComfyUI/main.py"), "").unwrap();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        r.takeover = true;
        r.features = vec![];
        assert!(Engine::default().plan(r.clone()).is_ok());
        for feature in ["director", "forge", "refmods", "continuity"] {
            r.features = vec![feature.into()];
            let error = Engine::default().plan(r.clone()).unwrap_err();
            assert!(error.starts_with(NODEPACK_FOLDER), "{error}");
        }
    }

    #[test]
    fn uv_download_stall_is_reported_as_a_stall() {
        // A loopback server that sends headers and part of the body, then goes silent.
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\npartial");
            std::thread::sleep(Duration::from_secs(3));
        });
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let error = runtime.block_on(async {
            let client = reqwest::Client::builder()
                .read_timeout(Duration::from_millis(300))
                .build()
                .unwrap();
            let mut response = client
                .get(format!("http://{address}/"))
                .send()
                .await
                .unwrap();
            loop {
                match response.chunk().await {
                    Ok(Some(_)) => continue,
                    Ok(None) => panic!("stalled body must not complete"),
                    Err(error) => break uv_download_error(error),
                }
            }
        });
        assert!(error.starts_with("uv download stalled"), "{error}");
    }

    /// Serves scripted responses in order: `None` drops the connection without an answer.
    fn scripted_server(
        script: Vec<Option<&'static [u8]>>,
    ) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for reply in script {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                counter.fetch_add(1, Ordering::SeqCst);
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request);
                if let Some(reply) = reply {
                    let _ = stream.write_all(reply);
                }
            }
        });
        (format!("http://{address}/uv.zip"), hits)
    }
    #[tokio::test]
    async fn release_download_retries_a_transient_failure_but_not_a_missing_asset() {
        let client = reqwest::Client::builder().build().unwrap();
        let inner = Arc::new(Mutex::new(Inner::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let ok: &'static [u8] =
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nuvok";
        let busy: &'static [u8] =
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        // Dropped connection, then a server error, then success: recovered within the bound.
        let (url, hits) = scripted_server(vec![None, Some(busy), Some(ok)]);
        let bytes = download_with_retry(&client, &url, 1024, &inner, &cancel)
            .await
            .unwrap();
        assert_eq!(bytes, b"uvok");
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        assert!(lock(&inner)
            .status
            .logs
            .iter()
            .any(|l| l.contains("attempt 1/3")));
        // Every attempt failing surfaces the last error after exactly three tries.
        let (url, hits) = scripted_server(vec![None, None, None, Some(ok)]);
        assert!(download_with_retry(&client, &url, 1024, &inner, &cancel)
            .await
            .unwrap_err()
            .starts_with("download failed"));
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        // A missing asset is final at once.
        let missing: &'static [u8] =
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        let (url, hits) = scripted_server(vec![Some(missing), Some(ok)]);
        assert!(download_with_retry(&client, &url, 1024, &inner, &cancel)
            .await
            .is_err());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // Oversized bodies are not retried either.
        let (url, hits) = scripted_server(vec![Some(ok), Some(ok)]);
        assert!(download_with_retry(&client, &url, 2, &inner, &cancel)
            .await
            .unwrap_err()
            .contains("size limit"));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn existing_environment_requires_explicit_open_without_reinstall_or_autostart() {
        let (tmp, _) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        let before = std::fs::read(tmp.path().join("deas-install.json")).unwrap();
        let plan = engine.plan(r).unwrap();
        assert!(plan.reopen_id.is_some());
        assert!(lock(&engine.inner).approved.is_none());
        assert!(engine.start(&plan.id, true).is_err());
        assert!(engine.open_existing(&plan.id, false).is_err());
        assert_eq!(
            engine.open_existing(&plan.id, true).unwrap().state,
            "succeeded"
        );
        assert!(lock(&engine.inner).approved.is_some());
        assert!(!engine.backend.active());
        assert_eq!(
            before,
            std::fs::read(tmp.path().join("deas-install.json")).unwrap()
        );
        assert!(engine.open_existing(&plan.id, true).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn outdated_pack_pin_previews_an_explicit_repair_instead_of_a_dead_end() {
        let (tmp, _) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
        let root = tmp.path();
        // An older DEAS recorded the Enhanced-preview pack at another revision.
        let mut saved: Plan =
            serde_json::from_slice(&std::fs::read(root.join("deas-plan.json")).unwrap()).unwrap();
        saved.preview_ref = Some(KJNODES_REVISION.into());
        std::fs::write(
            root.join("deas-plan.json"),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        let node = root.join("ComfyUI/custom_nodes/ComfyUI-KJNodes/.git");
        std::fs::create_dir_all(&node).unwrap();
        std::fs::write(
            node.join("HEAD"),
            "0000000000000000000000000000000000000000\n",
        )
        .unwrap();
        // A stale recorded pin (the 0.4.20 KJNodes revision) is repairable too:
        // validate_preview_install must report the pinned-revision mismatch, not
        // the opaque immutable error, and the upgrade must bump the pin.
        let mut stale = saved.clone();
        stale.preview_ref = Some("d3cfe21625e5170126ce06fbfcfe1d88108688c3".into());
        assert!(validate_preview_install(&stale, root)
            .unwrap_err()
            .contains("ComfyUI-KJNodes install does not match its pinned revision"));
        assert!(pin_outdated(
            &validate_preview_install(&stale, root).unwrap_err()
        ));
        enable_preview_upgrade(&mut stale);
        assert_eq!(stale.preview_ref.as_deref(), Some(KJNODES_REVISION));
        assert!(stale.steps.iter().any(|s| s.id == "preview"));
        let before = std::fs::read(root.join("deas-plan.json")).unwrap();
        let engine = Engine::default();
        let mut r = request(root);
        r.storage_path = root.to_str().unwrap().into();
        let preview = engine.plan(r.clone()).unwrap();
        let repair = preview
            .repair
            .clone()
            .expect("outdated pin must offer a repair");
        assert!(preview.reopen_id.is_none());
        assert!(repair
            .reason
            .contains("ComfyUI-KJNodes install does not match its pinned revision"));
        // The preview is never persisted and authorizes nothing by itself.
        assert!(!serde_json::to_string(&saved).unwrap().contains("repair"));
        assert!(engine.open_existing(&repair.id, true).is_err());
        assert!(engine.arm_pin_repair(&repair.id, false).is_err());
        assert!(engine.arm_pin_repair("stale", true).is_err());
        assert!(lock(&engine.inner).repair.is_none());
        engine.arm_pin_repair(&repair.id, true).unwrap();
        {
            let g = lock(&engine.inner);
            assert!(g.approved.is_none());
            let armed = g.repair.as_ref().unwrap();
            assert_eq!(armed.id, saved.id);
            assert!(armed.repair.is_none());
        }
        // One-time token; files untouched until the confirmed update runs.
        assert!(engine.arm_pin_repair(&repair.id, true).is_err());
        assert_eq!(before, std::fs::read(root.join("deas-plan.json")).unwrap());
        assert!(!engine.backend.active());
    }
    #[test]
    fn triton_comes_from_torch_on_linux_and_from_triton_windows_on_windows_nvidia() {
        let tmp = scratch();
        let mut plan = Engine::default().plan(request(tmp.path())).unwrap();
        // CPU: no Triton expected, nothing extra installed on either OS.
        assert!(!triton_expected(&plan));
        assert_eq!(triton_package(&plan, true), None);
        // CUDA 13 NVIDIA: expected everywhere; only Windows needs the extra wheel.
        plan.request.backend = Backend::Nvidia;
        plan.torch = Some(
            torch_profile::select(&torch_profile::Hardware {
                vendor: "NVIDIA".into(),
                name: "NVIDIA GeForce RTX 4070 Ti SUPER".into(),
                uuid: "GPU-fixture".into(),
                driver_version: "621.24".into(),
                compute_capability: "8.9".into(),
            })
            .unwrap(),
        );
        assert!(triton_expected(&plan));
        assert_eq!(triton_package(&plan, true), Some(WINDOWS_TRITON));
        assert_eq!(triton_package(&plan, false), None);
        assert!(WINDOWS_TRITON.starts_with("triton-windows==3.9."));
        // Pascal's CUDA 12.1 profile: Triton cannot compile for 6.x, so nothing is promised.
        // select_for(..., false) is the x86_64/Linux selection: ARM64 refuses Pascal outright.
        plan.torch = Some(
            torch_profile::select_for(
                &torch_profile::Hardware {
                    vendor: "NVIDIA".into(),
                    name: "NVIDIA GeForce GTX 1080".into(),
                    uuid: "GPU-fixture".into(),
                    driver_version: "560.0".into(),
                    compute_capability: "6.1".into(),
                },
                false,
            )
            .unwrap(),
        );
        assert!(!triton_expected(&plan));
        assert_eq!(triton_package(&plan, true), None);
        // A future Torch beyond the pinned 2.14/2.15 windows wheels gets no stale pin.
        plan.torch = Some(torch_profile::Torch {
            packages: [
                "torch==2.16.0".into(),
                "torchvision==0.30.0".into(),
                "torchaudio==2.12.0".into(),
            ],
            index_url: "https://download.pytorch.org/whl/cu134".into(),
            cuda: Some("13.4".into()),
        });
        assert_eq!(triton_package(&plan, true), None);
        // ROCm: AMD's Linux Torch depends on its own Triton build; nothing extra.
        // AMD's Windows Torch has no Triton dependency and DEAS adds none (B-10).
        plan.request.backend = Backend::Amd;
        plan.torch = Some(torch_profile::amd("gfx1100"));
        assert!(triton_expected_on(&plan, false));
        assert!(!triton_expected_on(&plan, true));
        assert_eq!(triton_package(&plan, false), None);
        assert_eq!(triton_package(&plan, true), None);
    }
    /// The win_arm64 profile installs from NVIDIA's out-of-tree index with PyPI kept
    /// as the default fallback; every other profile replaces the default index.
    #[test]
    fn torch_install_args_use_nvidia_arm64_index_with_unsafe_best_match() {
        let hardware = torch_profile::Hardware {
            vendor: "NVIDIA".into(),
            name: "NVIDIA ARM64 test GPU".into(),
            uuid: "GPU-fixture".into(),
            driver_version: "621.40".into(),
            compute_capability: "12.1".into(),
        };
        let arm64 = torch_profile::select_for(&hardware, true).unwrap();
        let args = torch_install_args("py", &arm64, &Backend::Nvidia);
        assert!(args.contains(&"--index"));
        assert!(args.contains(&torch_profile::NVIDIA_WIN_ARM64_INDEX_URL));
        assert!(args.contains(&"--index-strategy"));
        assert!(args.contains(&"unsafe-best-match"));
        assert!(args.contains(&"torch==2.15.0+cu135"));
        assert!(args.contains(&"torchvision==0.29.2+cu135"));
        assert!(args.contains(&"torchaudio==2.11.1+cu135"));
        assert!(!args.contains(&"--index-url"));
        // x86_64 NVIDIA keeps the plain --index-url form.
        let x86 = torch_profile::select_for(&hardware, false).unwrap();
        let args = torch_install_args("py", &x86, &Backend::Nvidia);
        assert!(args.contains(&"--index-url"));
        assert!(!args.contains(&"--index-strategy"));
        assert_eq!(args[args.len() - 3..], x86.packages);
        // AMD keeps --index plus --no-build-isolation, never --index-url.
        let amd_profile = torch_profile::amd("gfx1100");
        let amd = torch_install_args("py", &amd_profile, &Backend::Amd);
        assert!(amd.contains(&"--index"));
        assert!(amd.contains(&"--no-build-isolation"));
        assert!(!amd.contains(&"--index-url"));
    }
    /// The win_arm64 cu135 profile takes the same Windows Triton pin as x86_64:
    /// PyPI ships triton-windows wheels for win_arm64 too.
    #[test]
    fn triton_package_covers_the_win_arm64_cu135_profile() {
        let tmp = scratch();
        let mut plan = Engine::default().plan(request(tmp.path())).unwrap();
        plan.request.backend = Backend::Nvidia;
        plan.torch = Some(torch_profile::Torch {
            packages: [
                "torch==2.15.0+cu135".into(),
                "torchvision==0.29.2+cu135".into(),
                "torchaudio==2.11.1+cu135".into(),
            ],
            index_url: torch_profile::NVIDIA_WIN_ARM64_INDEX_URL.into(),
            cuda: Some("13.5".into()),
        });
        assert!(triton_expected(&plan));
        assert_eq!(triton_package(&plan, true), Some(WINDOWS_TRITON));
        assert_eq!(triton_package(&plan, false), None);
    }
    /// abetlen publishes no win_arm64 llama-cpp wheels, so the wheel-index forcing
    /// is skipped there and every other target keeps the exact existing arguments.
    #[test]
    fn llama_wheel_args_skip_the_wheel_index_on_win_arm64() {
        let requirements = "llama-cpp-python>=0.3.26\n";
        let profile = torch_profile::cpu();
        assert!(llama_wheel_args_for(requirements, &profile, true, true).is_empty());
        assert_eq!(
            llama_wheel_args_for(requirements, &profile, false, false),
            vec![
                "--only-binary",
                "llama-cpp-python",
                "--index",
                "https://abetlen.github.io/llama-cpp-python/whl/cpu",
                "llama-cpp-python==0.3.36"
            ]
        );
        // The non-ARM64 Windows behavior is unchanged: the x86_64 profile's CUDA 13.4
        // maps to abtelen's cu130 family (no cu134 published), which still pins 0.3.36.
        let mut cuda = torch_profile::cpu();
        cuda.cuda = Some("13.4".into());
        let args = llama_wheel_args_for(requirements, &cuda, true, false);
        assert_eq!(
            args[3],
            "https://abetlen.github.io/llama-cpp-python/whl/cu130"
        );
        assert_eq!(args[4], "llama-cpp-python==0.3.36");
    }
    #[test]
    fn win_arm64_node_requirements_filter_skips_amd_adlx_and_llama_cpp() {
        let input = concat!(
            "torch\n",
            "nvidia-vfx\n",
            "av>=18.0\n",
            "amd-adlx; platform_system == \"Windows\" and python_version < \"3.15\"\n",
            "llama-cpp-python>=0.3.26\n",
        );
        let (filtered, skipped) = filter_win_arm64_node_requirements(input);
        assert_eq!(skipped, vec!["amd-adlx", "llama-cpp-python"]);
        assert!(filtered.contains("nvidia-vfx"));
        assert!(filtered.contains("av>=18.0"));
        assert!(!filtered.contains("amd-adlx"));
        assert!(!filtered.contains("llama-cpp-python"));
        let (unchanged, none) = filter_win_arm64_node_requirements("Pillow\nnumpy\n");
        assert!(none.is_empty());
        assert_eq!(unchanged, "Pillow\nnumpy\n");
    }
    #[test]
    fn triton_presence_is_a_venv_file_check_for_both_layouts() {
        let tmp = scratch();
        assert!(!triton_installed(tmp.path()));
        let linux = tmp.path().join("venv/lib/python3.12/site-packages/triton");
        std::fs::create_dir_all(&linux).unwrap();
        assert!(!triton_installed(tmp.path()));
        std::fs::write(linux.join("__init__.py"), "").unwrap();
        assert!(triton_installed(tmp.path()));
        let other = scratch();
        let windows = other.path().join("venv/Lib/site-packages/triton");
        std::fs::create_dir_all(&windows).unwrap();
        std::fs::write(windows.join("__init__.py"), "").unwrap();
        assert!(triton_installed(other.path()));
        // A stopped backend makes no claim.
        assert_eq!(
            Engine::default().owned_triton("http://127.0.0.1:8188/"),
            None
        );
    }
    #[test]
    fn torch_compile_inductor_is_refused_only_for_an_owned_environment_without_triton() {
        use crate::jobs::validate_compile_triton as check;
        let inductor = serde_json::json!({"options":{"compile":"inductor"}});
        let graphs = serde_json::json!({"options":{"compile":"cudagraphs"}});
        assert!(check(&inductor, Some(false), false)
            .unwrap_err()
            .contains("needs Triton"));
        assert!(check(&inductor, Some(true), false).is_ok());
        assert!(check(&inductor, None, false).is_ok());
        assert!(check(&graphs, Some(false), false).is_ok());
        assert!(check(&serde_json::json!({}), Some(false), false).is_ok());
    }
    #[test]
    fn torch_compile_inductor_is_refused_while_the_backend_starts_comfy_kitchen_attention() {
        use crate::jobs::validate_compile_triton as check;
        let inductor = serde_json::json!({"options":{"compile":"inductor"}});
        // Triton is installed; the environment's own attention flag is still the blocker
        // (measured on Windows 0.3.71: the job died at the sampler).
        let error = check(&inductor, Some(true), true).unwrap_err();
        assert!(error.contains("Comfy Kitchen attention"), "{error}");
        assert!(error.contains("Attention backend"), "{error}");
        assert!(check(&inductor, Some(true), false).is_ok());
        assert!(check(
            &serde_json::json!({"options":{"compile":"cudagraphs"}}),
            Some(true),
            true
        )
        .is_ok());
        assert!(check(&serde_json::json!({"options": {}}), Some(true), true).is_ok());
    }
    #[test]
    fn only_revision_mismatches_are_repairable_not_modified_sources() {
        assert!(pin_outdated(
            "ComfyUI-HyperFlow-Flash install does not match its pinned revision; re-provision required"
        ));
        assert!(!pin_outdated(
            "ComfyUI-KJNodes source changed: nodes.py; re-provision required"
        ));
        assert!(!pin_outdated(
            "Owned environment identity changed; re-provision required"
        ));
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn changed_existing_environment_cannot_be_opened() {
        let (tmp, _) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        let plan = engine.plan(r).unwrap();
        std::fs::write(tmp.path().join("ComfyUI/main.py"), "changed after preview").unwrap();
        assert!(engine.open_existing(&plan.id, true).is_err());
        assert!(lock(&engine.inner).approved.is_none());
        assert!(!engine.backend.active());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn reopened_environment_can_explicitly_start_only_its_owned_fixture_backend() {
        let (tmp, _) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        let plan = engine.plan(r).unwrap();
        engine.open_existing(&plan.id, true).unwrap();
        assert!(!engine.backend.active());
        engine.backend_start().unwrap();
        let status = crate::backend::tests::await_state(&engine.backend, "running");
        engine.shutdown_backend();
        assert!(!status.generation_ready);
        assert!(status.endpoint.unwrap().starts_with("http://127.0.0.1:"));
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn webview_refresh_reopens_the_open_environment_while_its_backend_runs() {
        let (tmp, _) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        let plan = engine.plan(r.clone()).unwrap();
        engine.open_existing(&plan.id, true).unwrap();
        engine.backend_start().unwrap();
        crate::backend::tests::await_state(&engine.backend, "running");
        // The refreshed webview plans and opens the same environment again: no error, no change.
        let again = engine.plan(r).unwrap();
        assert!(again.reopen_id.is_some());
        assert_eq!(
            engine.open_existing(&again.id, true).unwrap().state,
            "succeeded"
        );
        assert!(engine.backend.active());
        assert!(lock(&engine.inner).approved.is_some());
        // A different, already-running environment is still refused.
        let other = tempfile::tempdir().unwrap();
        let mut o = request(other.path());
        o.storage_path = other.path().to_str().unwrap().into();
        assert!(engine.plan(o).is_err());
        engine.shutdown_backend();
    }
    /// The storage path typed by hand; `update()` records the canonical spelling of the interpreter.
    #[cfg(windows)]
    fn reopen_typed(
        typed: impl Fn(&str) -> String,
        updated: bool,
        python: &str,
    ) -> Result<bool, String> {
        let tmp = scratch();
        let root = dunce::canonicalize(tmp.path()).unwrap();
        for name in [
            "runtime/python",
            "ComfyUI",
            VENV_BIN,
            "home",
            "cache",
            "config",
            "tmp",
        ] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        for name in ["ComfyUI/main.py", VENV_PYTHON, "venv/pyvenv.cfg"] {
            std::fs::write(root.join(name), "owned fixture; never executed").unwrap();
        }
        let typed = typed(root.to_str().unwrap());
        let mut r = request(&root);
        r.storage_path = typed.clone();
        let persisted = Plan {
            interrupted: None,
            unfinished: None,
            space: None,
            gguf_ref: None,
            preview_ref: None,
            reopen_id: None,
            repair: None,
            id: uuid::Uuid::new_v4().to_string(),
            request: r.clone(),
            steps: vec![],
            warnings: vec![],
            unsupported_options: vec![],
            can_execute: true,
            hardware: None,
            torch: Some(torch_profile::cpu()),
        };
        let recorded = if updated { root.clone() } else { typed.into() };
        for (name, value) in [
            ("deas-plan.json", serde_json::to_value(&persisted).unwrap()),
            (
                "deas-install.json",
                serde_json::json!({
                    "planId": persisted.id, "backend": "cpu", "hardware": null,
                    "torchProfile": persisted.torch, "python": recorded.join(python),
                    "generationReady": false
                }),
            ),
        ] {
            std::fs::write(root.join(name), serde_json::to_vec(&value).unwrap()).unwrap();
        }
        Engine::default().plan(r).map(|p| p.reopen_id.is_some())
    }
    #[cfg(windows)]
    #[test]
    fn a_typed_storage_path_reopens_after_an_install_and_after_an_update() {
        for updated in [false, true] {
            for typed in [
                str::to_owned,
                |p: &str| p.replace('\\', "/"),
                str::to_lowercase,
            ] {
                assert_eq!(
                    reopen_typed(typed, updated, VENV_PYTHON),
                    Ok(true),
                    "updated={updated}"
                );
            }
        }
        // Another interpreter, inside or outside the environment, is still refused.
        for python in ["runtime/python.exe", "../venv/Scripts/python.exe"] {
            assert!(
                reopen_typed(str::to_owned, true, python).is_err(),
                "{python}"
            );
        }
    }
    #[cfg(windows)]
    #[test]
    fn existing_environment_reopens_non_verbatim_windows_path_without_changing_manifests() {
        let tmp = scratch();
        let canonical = std::fs::canonicalize(tmp.path()).unwrap();
        let root = Path::new(
            canonical
                .to_str()
                .unwrap()
                .strip_prefix(r"\\?\")
                .expect("Windows canonical path must be verbatim"),
        );
        assert!(matches!(
            root.components().next(),
            Some(std::path::Component::Prefix(prefix))
                if matches!(prefix.kind(), std::path::Prefix::Disk(_))
        ));
        assert_ne!(root, canonical);
        for name in [
            "runtime/python",
            "ComfyUI",
            VENV_BIN,
            "home",
            "cache",
            "config",
            "tmp",
        ] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        for name in ["ComfyUI/main.py", VENV_PYTHON, "venv/pyvenv.cfg"] {
            std::fs::write(root.join(name), "owned fixture; never executed").unwrap();
        }
        let mut r = request(root);
        r.storage_path = root.to_str().unwrap().into();
        let persisted = Plan {
            interrupted: None,
            unfinished: None,
            space: None,
            gguf_ref: None,
            preview_ref: None,
            reopen_id: None,
            repair: None,
            id: uuid::Uuid::new_v4().to_string(),
            request: r.clone(),
            steps: vec![],
            warnings: vec![],
            unsupported_options: vec![],
            can_execute: true,
            hardware: None,
            torch: Some(torch_profile::cpu()),
        };
        let plan_bytes = serde_json::to_vec(&persisted).unwrap();
        let install_bytes = serde_json::to_vec(&serde_json::json!({
            "planId": persisted.id, "backend": "cpu", "hardware": null,
            "torchProfile": persisted.torch, "python": root.join(VENV_PYTHON),
            "generationReady": false
        }))
        .unwrap();
        std::fs::write(root.join("deas-plan.json"), &plan_bytes).unwrap();
        std::fs::write(root.join("deas-install.json"), &install_bytes).unwrap();
        let engine = Engine::default();
        let plan = engine.plan(r.clone()).unwrap();
        assert_eq!(plan.request.storage_path, persisted.request.storage_path);
        assert!(plan.reopen_id.is_some());
        assert!(lock(&engine.inner).approved.is_none());
        assert!(engine.open_existing(&plan.id, false).is_err());
        assert_eq!(
            engine.open_existing(&plan.id, true).unwrap().state,
            "succeeded"
        );
        assert!(lock(&engine.inner).approved.is_some());
        assert!(!engine.backend.active());
        assert_eq!(
            std::fs::read(root.join("deas-plan.json")).unwrap(),
            plan_bytes
        );
        assert_eq!(
            std::fs::read(root.join("deas-install.json")).unwrap(),
            install_bytes
        );

        let preview = engine.plan(r).unwrap();
        let mut changed = plan_bytes;
        changed.push(b' ');
        std::fs::write(root.join("deas-plan.json"), changed).unwrap();
        assert!(engine.open_existing(&preview.id, true).is_err());
        assert!(!engine.backend.active());
    }
    #[test]
    #[ignore = "explicit read-only inspection/open of DEAS_EXISTING_ROOT; never starts a backend"]
    fn inspect_existing_environment_from_env() {
        let root = std::env::var("DEAS_EXISTING_ROOT").expect("Set DEAS_EXISTING_ROOT explicitly");
        let engine = Engine::default();
        let mut r = request(Path::new(&root));
        r.storage_path = root;
        let plan = engine.plan(r).unwrap();
        assert!(plan.reopen_id.is_some());
        let status = engine.open_existing(&plan.id, true).unwrap();
        assert!(!engine.backend.active());
        println!(
            "Existing environment checked/opened without writes or backend start: root={}, backend={:?}, features={:?}, state={}",
            plan.request.storage_path, plan.request.backend, plan.request.features, status.state
        );
    }
    #[test]
    fn backend_requires_current_successful_provision() {
        let engine = Engine::default();
        assert!(engine.backend_start().unwrap_err().contains("successful"));
    }
    #[test]
    fn prepared_plan_or_success_label_does_not_authorize_backend() {
        let tmp = scratch();
        let engine = Engine::default();
        let plan = engine.plan(request(tmp.path())).unwrap();
        assert_baseline_platform_support(&plan);
        assert!(engine.backend_start().is_err());
        lock(&engine.inner).status.state = "succeeded".into();
        assert!(engine.backend_start().is_err());
        lock(&engine.inner).status.state = "failed".into();
        assert!(engine.backend_start().is_err());
        assert!(!tmp.path().join("new").exists());
    }
    #[test]
    fn safe_read_only_plans_and_confirmation() {
        let tmp = scratch();
        let engine = Engine::default();
        let r = request(tmp.path());
        let plan = engine.plan(r.clone()).unwrap();
        assert!(!Path::new(&r.storage_path).exists());
        assert!(engine.start(&plan.id, false).is_err());
        let mut changed = r;
        changed.options.sage = true;
        let blocked = engine.plan(changed).unwrap();
        assert!(!blocked.can_execute);
        assert!(engine.start(&blocked.id, true).is_err());
        assert!(
            !lock(&engine.inner)
                .plans
                .get(&plan.id)
                .unwrap()
                .request
                .options
                .sage
        );
        std::fs::create_dir(tmp.path().join("new")).unwrap();
        assert!(engine.start(&plan.id, true).is_err());
    }
    #[test]
    fn rejects_unsafe_paths_refs_and_binary() {
        let tmp = scratch();
        assert!(validate_target("/").is_err());
        assert!(validate_target(&format!("{}/../escape", tmp.path().display())).is_err());
        assert!(validate_ref("--upload-pack=evil").is_err());
        assert!(extract_verified_uv(b"unverified", tmp.path())
            .unwrap_err()
            .contains("checksum"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path(), tmp.path().join("link")).unwrap();
            assert!(validate_target(tmp.path().join("link/new").to_str().unwrap()).is_err());
        }
    }
    #[test]
    fn zip_member_reads_stored_and_deflated_entries_only() {
        use std::io::Write;
        fn zip(members: &[(&str, &[u8], u16)]) -> Vec<u8> {
            let (mut out, mut central) = (vec![], vec![]);
            for (name, raw, method) in members {
                let data = if *method == 8 {
                    let mut e = flate2::write::DeflateEncoder::new(vec![], Default::default());
                    e.write_all(raw).unwrap();
                    e.finish().unwrap()
                } else {
                    raw.to_vec()
                };
                let local = out.len() as u32;
                let mut header = vec![];
                header.extend_from_slice(&method.to_le_bytes());
                header.extend_from_slice(&[0; 8]);
                header.extend_from_slice(&(data.len() as u32).to_le_bytes());
                header.extend_from_slice(&(raw.len() as u32).to_le_bytes());
                header.extend_from_slice(&(name.len() as u16).to_le_bytes());
                out.extend_from_slice(&[0x50, 0x4b, 3, 4, 20, 0, 0, 0]);
                out.extend_from_slice(&header);
                out.extend_from_slice(&[0, 0]);
                out.extend_from_slice(name.as_bytes());
                out.extend_from_slice(&data);
                central.extend_from_slice(&[0x50, 0x4b, 1, 2, 20, 0, 20, 0, 0, 0]);
                central.extend_from_slice(&header);
                central.extend_from_slice(&[0; 8]);
                central.extend_from_slice(&[0; 4]);
                central.extend_from_slice(&local.to_le_bytes());
                central.extend_from_slice(name.as_bytes());
            }
            let (start, size) = (out.len() as u32, central.len() as u32);
            out.extend(central);
            out.extend_from_slice(&[0x50, 0x4b, 5, 6, 0, 0, 0, 0]);
            out.extend_from_slice(&(members.len() as u16).to_le_bytes());
            out.extend_from_slice(&(members.len() as u16).to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&start.to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out
        }
        let big = vec![7u8; 100_000];
        let archive = zip(&[
            ("uvw.exe", b"other", 0),
            ("uv.exe", &big, 8),
            ("x", b"s", 0),
        ]);
        assert_eq!(zip_member(&archive, "uv.exe").unwrap(), big);
        assert_eq!(zip_member(&archive, "x").unwrap(), b"s");
        assert!(zip_member(&archive, "missing").is_err());
        assert!(zip_member(&zip(&[("uv.exe", b"lzma", 14)]), "uv.exe").is_err());
        assert!(zip_member(b"not a zip", "uv.exe").is_err());
    }
    #[tokio::test]
    async fn real_git_runner_and_checkout_in_scratch() {
        let tmp = scratch();
        prepare_dirs(tmp.path()).unwrap();
        let source = tmp.path().join("source");
        std::fs::create_dir(&source).unwrap();
        let git = git_path(None).expect("Git prerequisite");
        let inner = Arc::new(Mutex::new(Inner::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        run(&git, &["init", "."], &source, tmp.path(), &inner, &cancel)
            .await
            .unwrap();
        std::fs::write(source.join("fixture.txt"), "real fixture").unwrap();
        run(
            &git,
            &["add", "fixture.txt"],
            &source,
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        run(
            &git,
            &[
                "-c",
                "user.name=DEAS test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-m",
                "fixture",
            ],
            &source,
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        let rev = checkout(
            &git,
            source.to_str().unwrap(),
            "HEAD",
            &tmp.path().join("checkout"),
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(rev.len(), 40);
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("checkout/fixture.txt")).unwrap(),
            "real fixture"
        );
        // Upgrade: same target again picks up the new commit, overwrites tracked edits, keeps untracked data.
        std::fs::write(source.join("fixture.txt"), "updated").unwrap();
        std::fs::write(tmp.path().join("checkout/fixture.txt"), "local edit").unwrap();
        std::fs::write(tmp.path().join("checkout/model.safetensors"), "user data").unwrap();
        run(
            &git,
            &[
                "-c",
                "user.name=DEAS test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-am",
                "update",
            ],
            &source,
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        let updated = checkout(
            &git,
            source.to_str().unwrap(),
            "HEAD",
            &tmp.path().join("checkout"),
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        assert_ne!(updated, rev);
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("checkout/fixture.txt")).unwrap(),
            "updated"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("checkout/model.safetensors")).unwrap(),
            "user data"
        );
        cancel.store(true, Ordering::SeqCst);
        assert!(run(&git, &["status"], &source, tmp.path(), &inner, &cancel)
            .await
            .unwrap_err()
            .contains("Cancelled"));
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn real_runner_enforces_short_timeout_without_deleting_partial_install() {
        let tmp = scratch();
        prepare_dirs(tmp.path()).unwrap();
        std::fs::write(tmp.path().join("retained.txt"), "keep").unwrap();
        let inner = Arc::new(Mutex::new(Inner::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let start = std::time::Instant::now();
        let error = run_with_timeout(
            Path::new("/usr/bin/sleep"),
            &["30"],
            tmp.path(),
            tmp.path(),
            &inner,
            &cancel,
            Duration::from_secs(1),
        )
        .await
        .unwrap_err();
        assert_eq!(error, "Command timed out after 1 seconds");
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("retained.txt")).unwrap(),
            "keep"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn real_runner_cancels_and_reaps_owned_process() {
        let tmp = scratch();
        prepare_dirs(tmp.path()).unwrap();
        let inner = Arc::new(Mutex::new(Inner::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            signal.store(true, Ordering::SeqCst);
        });
        let start = std::time::Instant::now();
        let result = run(
            Path::new("/usr/bin/sleep"),
            &["30"],
            tmp.path(),
            tmp.path(),
            &inner,
            &cancel,
        )
        .await;
        assert!(result.unwrap_err().contains("Cancelled"));
        assert!(start.elapsed() < Duration::from_secs(3));
        for _ in 0..400 {
            log(&inner, "bounded".repeat(1000));
        }
        assert_eq!(lock(&inner).status.logs.len(), MAX_LOGS);
        assert!(lock(&inner)
            .status
            .logs
            .iter()
            .all(|line| line.len() <= 4096));
    }

    #[test]
    fn every_unsupported_selection_blocks_execution() {
        let tmp = scratch();
        for backend in [Backend::Amd, Backend::Intel] {
            // A host with a supported Radeon legitimately plans AMD (Linux and Windows).
            if matches!(backend, Backend::Amd) && crate::amd::probe_amd().is_ok() {
                continue;
            }
            let engine = Engine::default();
            let mut request = request(tmp.path());
            request.backend = backend;
            let plan = engine.plan(request).unwrap();
            assert!(!plan.can_execute);
            assert!(engine.start(&plan.id, true).is_err());
        }
        for option in ["sage", "radial", "flash", "unknown-feature"] {
            let engine = Engine::default();
            let mut request = request(tmp.path());
            match option {
                "sage" => request.options.sage = true,
                "radial" => request.options.radial = true,
                "flash" => request.options.flash = true,
                _ => request.features.push(option.into()),
            }
            assert!(!engine.plan(request).unwrap().can_execute);
        }
        assert!(!tmp.path().join("new").exists());
    }

    #[test]
    fn ffmpeg_opt_in_is_supported_and_adds_an_install_step() {
        let tmp = scratch();
        let engine = Engine::default();
        let mut request = request(tmp.path());
        request.options.ffmpeg = true;
        let plan = engine.plan(request).unwrap();
        assert_baseline_platform_support(&plan);
        assert!(!plan
            .unsupported_options
            .iter()
            .any(|o| o.contains("ffmpeg")));
        assert!(plan.steps.iter().any(|s| s.id == "ffmpeg"));
        assert!(!tmp.path().join("new").exists());
    }

    #[test]
    fn managed_constraints_use_encoded_uri_and_no_inherited_configuration() {
        let tmp = scratch();
        let root = tmp.path().join("path with spaces");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("constraints.txt"), "torch==2.15.0+cu134\n").unwrap();
        let mut command = Command::new("python");
        isolated(&mut command, &root);
        let env: HashMap<_, _> = command
            .as_std()
            .get_envs()
            .filter_map(|(key, value)| {
                value.map(|v| {
                    (
                        key.to_string_lossy().into_owned(),
                        v.to_string_lossy().into_owned(),
                    )
                })
            })
            .collect();
        assert!(env["UV_CONSTRAINT"].starts_with("file://"));
        assert!(env["UV_CONSTRAINT"].contains("path%20with%20spaces"));
        assert_eq!(env["HOME"], root.join("home").to_string_lossy());
        assert!(!env.contains_key("PYTHONPATH"));
        assert!(!env.contains_key("CUDA_VISIBLE_DEVICES"));
        assert!(!env.contains_key("PIP_INDEX_URL"));
    }

    #[test]
    fn isolated_gitconfig_trusts_only_the_provisioned_repositories() {
        let tmp = scratch();
        let root = tmp.path().join("env");
        std::fs::create_dir(&root).unwrap();
        let mut command = Command::new("python");
        isolated(&mut command, &root);
        let file = root.join("config/empty-gitconfig");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("[safe]"));
        for repo in GIT_SAFE_REPOS {
            let expected = root.join(repo).to_string_lossy().replace('\\', "/");
            assert!(
                text.contains(&format!("directory = {expected}\n")),
                "{repo} is not trusted"
            );
        }
        // Never a blanket wildcard, and nothing outside the provisioned set.
        assert!(!text.contains('*'));
        assert_eq!(text.matches("directory = ").count(), GIT_SAFE_REPOS.len());
        // Idempotent: a second run keeps the exact bytes (no rewrite churn).
        let before = std::fs::read(&file).unwrap();
        let mut again = Command::new("python");
        isolated(&mut again, &root);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        // A foreign or stale file is replaced by the DEAS-managed content.
        std::fs::write(&file, "[safe]\n\tdirectory = *\n").unwrap();
        let mut third = Command::new("python");
        isolated(&mut third, &root);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        // GIT_CONFIG_GLOBAL points at the managed file.
        let global = command
            .as_std()
            .get_envs()
            .find(|(key, _)| *key == std::ffi::OsStr::new("GIT_CONFIG_GLOBAL"))
            .and_then(|(_, value)| value.map(|v| v.to_owned()));
        assert_eq!(global, Some(file.into_os_string()));
    }

    #[test]
    fn takeover_plan_warns_about_the_foreign_rebuild() {
        let tmp = scratch();
        std::fs::create_dir_all(tmp.path().join("ComfyUI/.git")).unwrap();
        std::fs::write(tmp.path().join("ComfyUI/main.py"), "").unwrap();
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        r.takeover = true;
        let plan = engine.plan(r).unwrap();
        assert!(plan.request.takeover);
        assert!(plan
            .warnings
            .iter()
            .any(|w| w.contains("not DEAS-managed") && w.contains("never deleted")));
        assert!(plan
            .steps
            .iter()
            .any(|s| s.id == "venv" && s.detail.contains("Delete the existing")));
    }

    #[test]
    fn takeover_requires_main_py_and_rejects_managed_folders() {
        let tmp = scratch();
        let engine = Engine::default();
        // Legacy manifests predate `takeover`: plain plans must serialize without the key so reopening stays byte-compatible.
        assert!(serde_json::to_value(request(tmp.path()))
            .unwrap()
            .get("takeover")
            .is_none());
        let mut r = request(tmp.path());
        r.storage_path = tmp.path().to_str().unwrap().into();
        r.takeover = true;
        assert!(engine
            .plan(r.clone())
            .unwrap_err()
            .contains("ComfyUI folder"));
        std::fs::create_dir_all(tmp.path().join("ComfyUI/.git")).unwrap();
        std::fs::write(tmp.path().join("ComfyUI/main.py"), "").unwrap();
        assert!(engine.plan(r.clone()).is_ok());
        std::fs::write(tmp.path().join("deas-plan.json"), "{}").unwrap();
        // Plan without install manifest = interrupted install (see interrupted_install_folder_…).
        std::fs::write(tmp.path().join("deas-install.json"), "{}").unwrap();
        assert!(engine.plan(r).unwrap_err().contains("already DEAS-managed"));
    }

    #[test]
    fn director_plan_includes_companions_without_writes() {
        let tmp = scratch();
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.features = vec!["director".into()];
        let plan = engine.plan(r).unwrap();
        assert_eq!(
            plan.request.features,
            ["director", "forge", "refmods", "continuity"]
        );
        assert_eq!(plan.steps.iter().filter(|s| s.id == "nodes").count(), 1);
        assert!(!Path::new(&plan.request.storage_path).exists());
        assert_eq!(
            lock(&engine.inner).plans[&plan.id].request.features,
            plan.request.features
        );
    }

    #[test]
    fn all_selected_features_share_one_main_nodepack_and_keep_request() {
        let tmp = scratch();
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.features = vec![
            "director".into(),
            "forge".into(),
            "refmods".into(),
            "continuity".into(),
        ];
        let original = serde_json::to_value(&r).unwrap();
        let plan = engine.plan(r).unwrap();
        assert_baseline_platform_support(&plan);
        assert_eq!(serde_json::to_value(&plan.request).unwrap(), original);
        assert_eq!(plan.steps.iter().filter(|s| s.id == "nodes").count(), 1);
        assert!(plan
            .steps
            .iter()
            .find(|s| s.id == "nodes")
            .unwrap()
            .detail
            .contains("main"));
        assert!(!Path::new(&plan.request.storage_path).exists());
        #[cfg(all(windows, target_arch = "aarch64"))]
        assert!(plan.torch.is_none());
        #[cfg(not(all(windows, target_arch = "aarch64")))]
        assert_eq!(
            plan.torch.unwrap().index_url,
            "https://download.pytorch.org/whl/cpu"
        );
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    #[ignore = "Read-only live NVIDIA immutable plan; no installation"]
    fn live_nvidia_plan() {
        let tmp = scratch();
        let engine = Engine::default();
        let mut r = request(tmp.path());
        r.backend = Backend::Nvidia;
        r.features = vec![
            "director".into(),
            "forge".into(),
            "refmods".into(),
            "continuity".into(),
        ];
        let original = serde_json::to_value(&r).unwrap();
        let plan = engine.plan(r).unwrap();
        assert!(plan.can_execute, "{:?}", plan.unsupported_options);
        assert_eq!(serde_json::to_value(&plan.request).unwrap(), original);
        assert_eq!(plan.steps.iter().filter(|s| s.id == "nodes").count(), 1);
        assert!(plan.hardware.is_some());
        println!("{}", serde_json::to_string(&plan).unwrap());
        assert!(!Path::new(&plan.request.storage_path).exists());
        assert!(engine.start(&plan.id, false).is_err());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn comfy_probe_runs_without_unix_signal_alarm() {
        let tmp = scratch();
        prepare_dirs(tmp.path()).unwrap();
        std::fs::write(tmp.path().join("main.py"), "def start_comfyui(): pass\n").unwrap();
        std::fs::write(tmp.path().join("nodes.py"), "NODE_CLASS_MAPPINGS = {}\n").unwrap();
        let inner = Arc::new(Mutex::new(Inner::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let probe = format!("import signal; del signal.alarm\n{COMFY_PROBE}");
        for backend in ["cpu", "nvidia"] {
            let result = run(
                Path::new("/usr/bin/python3"),
                &["-c", &probe, backend, "core"],
                tmp.path(),
                tmp.path(),
                &inner,
                &cancel,
            )
            .await
            .unwrap();
            let result: serde_json::Value = serde_json::from_str(result.trim()).unwrap();
            assert_eq!(result["coreImported"], true);
            assert_eq!(result["generationReady"], false);
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn comfy_probe_rejects_missing_selected_nodes_after_real_import() {
        let tmp = scratch();
        prepare_dirs(tmp.path()).unwrap();
        std::fs::write(
            tmp.path().join("main.py"),
            "import nodes\ndef start_comfyui(): pass\n",
        )
        .unwrap();
        std::fs::write(tmp.path().join("nodes.py"), "NODE_CLASS_MAPPINGS = {}\n").unwrap();
        let inner = Arc::new(Mutex::new(Inner::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let result = run(
            Path::new("/usr/bin/python3"),
            &["-c", COMFY_PROBE, "cpu", "nodes"],
            tmp.path(),
            tmp.path(),
            &inner,
            &cancel,
        )
        .await;
        assert!(
            result.is_err(),
            "Selected nodepack must not silently fail import"
        );
        assert!(result.unwrap_err().contains("Missing selected nodes"));
    }

    #[test]
    fn nvidia_vfx_uses_explicit_wheels_only_for_exact_requirement() {
        assert_eq!(
            nvidia_vfx_requirement("torch\n nvidia-vfx>=0.2 # stub\n"),
            Some("nvidia-vfx>=0.2")
        );
        assert_eq!(
            nvidia_vfx_requirement("# nvidia-vfx\nnvidia-vfx-extra\n"),
            None
        );
    }

    #[test]
    fn node_llama_wheels_match_approved_backend_without_source_fallback() {
        let cpu = llama_wheel_args_for(
            "torch\nllama-cpp-python>=0.3.26\n",
            &torch_profile::cpu(),
            cfg!(windows),
            false,
        );
        assert_eq!(
            cpu,
            vec![
                "--only-binary",
                "llama-cpp-python",
                "--index",
                "https://abetlen.github.io/llama-cpp-python/whl/cpu",
                "llama-cpp-python==0.3.36"
            ]
        );
        let mut cuda = torch_profile::cpu();
        cuda.cuda = Some("13.4".into());
        let gpu = llama_wheel_args_for(
            " LLAMA_CPP_PYTHON>=0.3.26 # wheel\n",
            &cuda,
            cfg!(windows),
            false,
        );
        assert_eq!(
            gpu[3],
            "https://abetlen.github.io/llama-cpp-python/whl/cu130"
        );
        assert_eq!(gpu[4], "llama-cpp-python==0.3.36");
        assert!(llama_wheel_args_for(
            "# llama-cpp-python\nllama-cpp-python-extra\n",
            &cuda,
            cfg!(windows),
            false
        )
        .is_empty());
    }

    #[test]
    fn windows_pascal_and_amd_use_vulkan_llama_wheels() {
        let hardware = |name: &str, cc: &str| torch_profile::Hardware {
            vendor: "NVIDIA".into(),
            name: name.into(),
            uuid: "GPU-test".into(),
            driver_version: "581.57".into(),
            compute_capability: cc.into(),
        };
        // select_for(..., false) is the x86_64/Linux selection: ARM64 refuses Pascal; the
        // Ada card resolves to the cu134 profile (B-14), whose CUDA 13.4 maps to abtelen's
        // cu130 llama family (no cu134 family published).
        let pascal =
            torch_profile::select_for(&hardware("NVIDIA GeForce GTX 1080 Ti", "6.1"), false)
                .unwrap();
        assert_eq!(llama_family(&pascal, true), "vulkan");
        assert_eq!(llama_family(&pascal, false), "cu121");
        let ada =
            torch_profile::select_for(&hardware("NVIDIA GeForce RTX 4070", "8.9"), false).unwrap();
        assert_eq!(llama_family(&ada, true), "cu130");
        assert_eq!(
            llama_family(&torch_profile::amd("gfx1100"), false),
            "vulkan"
        );
        assert_eq!(llama_family(&torch_profile::cpu(), true), "cpu");
    }

    #[test]
    fn startup_warns_about_pre_pin_llama_installs() {
        let root = tempfile::tempdir().unwrap();
        let site = root.path().join("venv/lib/python3.12/site-packages");
        let install = |version: &str, lib: &str| {
            let _ = std::fs::remove_dir_all(&site);
            std::fs::create_dir_all(site.join(format!("llama_cpp_python-{version}.dist-info")))
                .unwrap();
            std::fs::create_dir_all(site.join("llama_cpp/lib")).unwrap();
            std::fs::write(site.join("llama_cpp/lib").join(lib), b"").unwrap();
        };
        let mut plan: Plan = serde_json::from_value(serde_json::json!({
            "id": "p", "request": {"storagePath": "/x", "backend": "nvidia", "features": [],
                "options": {"sage": false, "radial": false, "flash": false, "ffmpeg": false},
                "comfyRef": "master"},
            "steps": [], "warnings": [], "unsupportedOptions": [], "canExecute": true,
            "hardware": null, "torch": null
        }))
        .unwrap();
        let mut cuda = torch_profile::cpu();
        cuda.cuda = Some("13.4".into());
        plan.torch = Some(cuda);
        assert_eq!(
            llama_install_warning(&plan, root.path(), false),
            None,
            "no llama"
        );
        install("0.3.37", "libggml-cuda.so");
        assert_eq!(
            llama_install_warning(&plan, root.path(), true),
            None,
            "AVX-512 host"
        );
        let warning = llama_install_warning(&plan, root.path(), false).unwrap();
        assert!(
            warning.contains("0xc000001d") && warning.contains("0.3.36"),
            "{warning}"
        );
        install("0.3.36", "libggml-cuda.so");
        assert_eq!(llama_install_warning(&plan, root.path(), false), None);
        plan.torch = Some(torch_profile::amd("gfx1100"));
        install("0.3.36", "libggml-cpu.so");
        let warning = llama_install_warning(&plan, root.path(), true).unwrap();
        assert!(
            warning.contains("cpu build") && warning.contains("vulkan"),
            "{warning}"
        );
        // The vulkan pin moved to 0.3.38 (2026-12-14 dissection): a 0.3.36 install is
        // pre-pin on a non-AVX-512 host and gets the upgrade nudge; the matching pin is silent.
        install("0.3.36", "libggml-vulkan.so");
        let warning = llama_install_warning(&plan, root.path(), false).unwrap();
        assert!(
            warning.contains("0xc000001d") && warning.contains("0.3.38"),
            "{warning}"
        );
        install("0.3.38", "libggml-vulkan.so");
        assert_eq!(llama_install_warning(&plan, root.path(), false), None);
    }

    #[test]
    fn vulkan_self_test_warns_only_without_a_device_or_driver() {
        assert_eq!(vulkan_warning("llama-cpp CPU library OK\n"), None);
        assert_eq!(
            vulkan_warning("llama-cpp CPU library OK\nVULKAN_DEVICES 1\n"),
            None
        );
        assert!(vulkan_warning("VULKAN_DEVICES 0")
            .unwrap()
            .contains("no Vulkan GPU"));
        let missing = vulkan_warning("VULKAN_UNAVAILABLE libvulkan.so.1: cannot open").unwrap();
        assert!(missing.contains("no Vulkan driver") && missing.contains("libvulkan.so.1"));
    }

    /// Every x86_64 profile DEAS can install pins an AVX-512-free llama-cpp-python (#0xc000001d reports).
    #[test]
    fn every_selectable_profile_pins_an_avx512_free_llama_wheel() {
        let hardware = |name: &str, cc: &str| torch_profile::Hardware {
            vendor: "NVIDIA".into(),
            name: name.into(),
            uuid: "GPU-test".into(),
            driver_version: "590.10".into(),
            compute_capability: cc.into(),
        };
        let profiles = [
            torch_profile::cpu(),
            torch_profile::amd("gfx1100"),
            torch_profile::select_for(&hardware("NVIDIA GeForce GTX 1080", "6.1"), false).unwrap(),
            torch_profile::select_for(&hardware("NVIDIA GeForce RTX 4070", "8.9"), false).unwrap(),
        ];
        for profile in profiles {
            let args =
                llama_wheel_args_for("llama-cpp-python>=0.3.26\n", &profile, cfg!(windows), false);
            let pin = args.last().unwrap();
            assert!(
                pin.starts_with("llama-cpp-python=="),
                "{profile:?}: {args:?}"
            );
        }
    }

    /// The node pack caps llama-cpp-python for plain ComfyUI; DEAS's pin replaces that range (#132).
    #[test]
    fn the_node_packs_llama_range_is_not_given_beside_the_own_pin() {
        let pack = "numpy\nllama_cpp_python >=0.3.26,<0.3.37  # cap\nav>=18.0\n";
        for profile in [torch_profile::cpu(), torch_profile::amd("gfx1151")] {
            assert!(own_llama_pin(&llama_wheel_args_for(pack, &profile, true, false)));
        }
        let (rest, dropped) = drop_requirements(pack, &["llama-cpp-python"]);
        assert_eq!(rest, "numpy\nav>=18.0\n");
        assert_eq!(dropped, ["llama-cpp-python"]);
        // Without a pin of its own (Windows ARM64, no llama in the pack) nothing is replaced.
        assert!(!own_llama_pin(&llama_wheel_args_for(pack, &torch_profile::cpu(), true, true)));
        assert!(!own_llama_pin(&llama_wheel_args_for("numpy\n", &torch_profile::cpu(), true, false)));
    }

    /// Full upstream baseline acceptance; only an owned temporary CPU environment.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[tokio::test]
    #[ignore = "Downloads real ComfyUI, managed Python and CPU Torch; run explicitly"]
    async fn real_comfy_cpu_install_and_owned_lifecycle() {
        real_comfy_install_and_owned_lifecycle(Backend::Cpu, false).await;
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[tokio::test]
    #[ignore = "Downloads real CUDA Torch and ComfyUI; exercises planned NVIDIA GPU"]
    async fn real_comfy_nvidia_install_and_owned_lifecycle() {
        real_comfy_install_and_owned_lifecycle(Backend::Nvidia, false).await;
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[tokio::test]
    #[ignore = "Downloads CUDA Torch, ComfyUI and complete selected Director nodepack"]
    async fn real_comfy_director_install_and_owned_lifecycle() {
        real_comfy_install_and_owned_lifecycle(Backend::Nvidia, true).await;
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    async fn real_comfy_install_and_owned_lifecycle(backend: Backend, director: bool) {
        let tmp = scratch();
        let engine = Engine::default();
        let mut request = request(tmp.path());
        request.backend = backend;
        if director {
            request.features.push("director".into());
        }
        let plan = engine.plan(request).unwrap();
        assert!(plan.can_execute, "{:?}", plan.unsupported_options);
        assert!(engine.start(&plan.id, false).is_err());
        engine.start(&plan.id, true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(1800);
        loop {
            let status = lock(&engine.inner).status.clone();
            if status.state != "running" {
                assert_eq!(status.state, "succeeded", "{status:?}");
                break;
            }
            if std::time::Instant::now() >= deadline {
                lock(&engine.inner).cancel.store(true, Ordering::SeqCst);
                panic!("Full installation exceeded acceptance deadline: {status:?}");
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let root = Path::new(&plan.request.storage_path);
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("deas-install.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["generationReady"], false);
        assert_eq!(manifest["planId"], plan.id);
        assert_eq!(engine.backend.status().state, "stopped");
        engine.backend_start().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(150);
        loop {
            let status = engine.backend.status();
            if status.state == "running" {
                assert!(status.endpoint.is_some());
                assert!(!status.generation_ready);
                println!(
                    "Real {:?} ComfyUI installed and API ready: {manifest}; {status:?}",
                    plan.request.backend
                );
                break;
            }
            if status.state == "failed" || std::time::Instant::now() >= deadline {
                engine.shutdown_backend();
                panic!("Real ComfyUI failed readiness: {status:?}");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        engine.shutdown_backend();
        assert_eq!(engine.backend.status().state, "stopped");
    }

    /// Issue #119: install, stand on 0.48.0, update to the newest ComfyUI, then go back.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[tokio::test]
    #[ignore = "Downloads real CPU Torch and two ComfyUI versions with their packages"]
    async fn real_comfy_update_goes_one_step_back() {
        let tmp = scratch();
        let engine = Engine::default();
        let mut request = request(tmp.path());
        request.features.push("director".into());
        let plan = engine.plan(request).unwrap();
        let settled = || async {
            loop {
                let status = lock(&engine.inner).status.clone();
                if status.state != "running" {
                    assert_eq!(status.state, "succeeded", "{status:?}");
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        };
        engine.start(&plan.id, true).unwrap();
        settled().await;
        assert_eq!(engine.previous_check().unwrap(), None);
        let root = Path::new(&plan.request.storage_path);
        let git = git_path(None).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let comfy = root.join("ComfyUI");
        let old = checkout(&git, COMFY, "v0.48.0", &comfy, root, &engine.inner, &cancel)
            .await
            .unwrap();
        engine.update(false, true, UpdateScope::Comfy).unwrap();
        settled().await;
        let kitchen = || {
            let python = root.join(VENV_PYTHON);
            let code = "import importlib.metadata as m;print(m.version('comfy-kitchen'))";
            let out = std::process::Command::new(python)
                .args(["-I", "-c", code])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        let newest = kitchen();
        let back = engine.previous_check().unwrap().unwrap();
        assert_eq!(back.to.revision, old);
        assert_eq!(back.to.version, "0.48.0");
        engine.update(false, true, UpdateScope::Previous).unwrap();
        settled().await;
        println!("{back:?}; comfy-kitchen {newest} -> {}", kitchen());
        assert_ne!(newest, "0.2.43");
        assert_eq!(kitchen(), "0.2.43");
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("deas-install.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["comfyRevision"], old);
        assert_eq!(manifest["nodepackRevision"], back.nodepack.unwrap());
        assert_eq!(engine.previous_check().unwrap(), None);
        engine.backend_start().unwrap();
        crate::backend::tests::await_state(&engine.backend, "running");
        engine.shutdown_backend();
    }

    /// Explicit network smoke only: no Torch, models or user target touched.
    #[tokio::test]
    #[ignore = "Downloads checksum-verified uv and isolated Python; run explicitly"]
    async fn real_uv_isolated_minimal_package() {
        let tmp = scratch();
        prepare_dirs(tmp.path()).unwrap();
        let inner = Arc::new(Mutex::new(Inner::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let uv = bootstrap(tmp.path(), &inner, &cancel).await.unwrap();
        run(
            &uv,
            &["python", "install", "--managed-python", "--no-bin", "3.12"],
            tmp.path(),
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        let venv = tmp.path().join("venv");
        run(
            &uv,
            &[
                "venv",
                "--managed-python",
                "--python",
                "3.12",
                venv.to_str().unwrap(),
            ],
            tmp.path(),
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        let python = venv.join("bin/python");
        own_interpreter(tmp.path(), &python).unwrap();
        assert!(!std::fs::symlink_metadata(&python)
            .unwrap()
            .file_type()
            .is_symlink());
        run(
            &uv,
            &[
                "pip",
                "install",
                "--python",
                python.to_str().unwrap(),
                "packaging==25.0",
            ],
            tmp.path(),
            tmp.path(),
            &inner,
            &cancel,
        )
        .await
        .unwrap();
        let output=run(&python,&["-I","-c","import packaging,sys,os;assert packaging.__version__=='25.0';assert sys.prefix!=sys.base_prefix;assert sys.version_info[:2]==(3,12);assert os.path.commonpath([sys.base_prefix,sys.argv[1]])==sys.argv[1];print(sys.prefix)",tmp.path().join("runtime/python").to_str().unwrap()],tmp.path(),tmp.path(),&inner,&cancel).await.unwrap();
        assert!(output.contains(venv.to_str().unwrap()));
        assert!(tmp.path().join("runtime/python").is_dir());
        // Real managed uv/Python + local API fixture, not a full Comfy/Torch install.
        #[cfg(target_os = "linux")]
        {
            std::fs::create_dir(tmp.path().join("ComfyUI")).unwrap();
            std::fs::write(
                tmp.path().join("ComfyUI/main.py"),
                crate::backend::tests::SERVER,
            )
            .unwrap();
            let mut r = request(tmp.path());
            r.storage_path = tmp.path().to_str().unwrap().into();
            let plan = Plan {
                interrupted: None,
                unfinished: None,
                space: None,
                gguf_ref: None,
                preview_ref: None,
                reopen_id: None,
                repair: None,
                id: uuid::Uuid::new_v4().to_string(),
                request: r,
                steps: vec![],
                warnings: vec![],
                unsupported_options: vec![],
                can_execute: true,
                hardware: None,
                torch: Some(torch_profile::cpu()),
            };
            std::fs::write(
                tmp.path().join("deas-plan.json"),
                serde_json::to_vec(&plan).unwrap(),
            )
            .unwrap();
            std::fs::write(tmp.path().join("deas-install.json"), serde_json::to_vec(&serde_json::json!({"planId":plan.id,"backend":"cpu","hardware":null,"torchProfile":plan.torch,"python":python,"generationReady":false})).unwrap()).unwrap();
            let engine = Engine::default();
            lock(&engine.inner).approved = Some(crate::backend::Approved::capture(&plan).unwrap());
            assert_eq!(engine.backend_start().unwrap().state, "starting");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                let status = engine.backend.status();
                if status.state == "running" {
                    assert!(!status.generation_ready);
                    break;
                }
                assert!(std::time::Instant::now() < deadline, "{status:?}");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            engine.shutdown_backend();
            assert_eq!(engine.backend.status().state, "stopped");
        }
    }
}
