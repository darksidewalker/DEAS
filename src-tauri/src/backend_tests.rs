use super::*;
use crate::install::{Options, Request};
pub(crate) const SERVER: &str = r#"
import json,sys,http.server,socketserver,time,os
args=sys.argv[1:]
assert '--disable-auto-launch' in args
assert args[args.index('--enable-cors-header')+1]=='tauri://localhost'
assert args[args.index('--listen')+1]=='127.0.0.1'
assert '--cpu' in args
assert os.environ.get('PYTHONPATH') is None
port=int(args[args.index('--port')+1])
class Handler(http.server.BaseHTTPRequestHandler):
 def do_GET(self):
  if self.headers.get('Origin') or not self.headers.get('Host','').startswith('127.0.0.1'):
   self.send_response(403); self.send_header('Content-Length','0'); self.end_headers(); return
  with open('requests.log','a') as f: f.write(self.path+'\n')
  body=json.dumps({'FixtureNode':{}} if self.path=='/api/object_info' else {'devices':[{'name':'CPU fixture'}]}).encode()
  self.send_response(200); self.send_header('Content-Length',str(len(body))); self.end_headers(); self.wfile.write(body)
print('fixture starting',flush=True)
with socketserver.TCPServer(('127.0.0.1',port),Handler) as server: server.serve_forever()
"#;
pub(crate) fn fixture(script: &str) -> (tempfile::TempDir, Approved) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for name in [
        "runtime/python",
        "ComfyUI",
        "home",
        "cache",
        "config",
        "tmp",
    ] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    let result = Command::new("/usr/bin/python3")
        .args(["-m", "venv", "--without-pip", "--copies"])
        .arg(root.join("venv"))
        .status()
        .unwrap();
    assert!(result.success());
    fs::write(root.join("ComfyUI/main.py"), script).unwrap();
    let plan = Plan {
        interrupted: None,
        unfinished: None,
        space: None,
        gguf_ref: None,
        preview_ref: None,
        reopen_id: None,
        repair: None,
        id: uuid::Uuid::new_v4().to_string(),
        request: Request {
            storage_path: root.to_str().unwrap().into(),
            backend: Backend::Cpu,
            remote: None,
            features: vec![],
            options: Options::default(),
            comfy_ref: "master".into(),
            nodepack_ref: None,
            folders: None,
            takeover: false,
        },
        steps: vec![],
        warnings: vec![],
        unsupported_options: vec![],
        can_execute: true,
        hardware: None,
        torch: Some(crate::install::torch_profile::cpu()),
    };
    fs::write(
        root.join("deas-plan.json"),
        serde_json::to_vec(&plan).unwrap(),
    )
    .unwrap();
    fs::write(root.join("deas-install.json"), serde_json::to_vec(&serde_json::json!({"planId":plan.id,"backend":"cpu","hardware":null,"torchProfile":plan.torch,"python":root.join("venv/bin/python"),"generationReady":false})).unwrap()).unwrap();
    let approved = Approved::capture(&plan).unwrap();
    (tmp, approved)
}
pub(crate) fn await_state(lifecycle: &Lifecycle, state: &str) -> Status {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let current = lifecycle.status();
        if current.state == state {
            return current;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {state}: {current:?}"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}
#[test]
fn running_interrupt_adapter_auth_and_mutex_race_fixture() {
    let result = Command::new("/usr/bin/python3")
        .args([
            "-c",
            include_str!("running_interrupt_tests.py"),
            include_str!("running_interrupt.py"),
        ])
        .env_remove("DEAS_TEST_COMFY_SOURCE")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn running_interrupt_protocol_accepts_current_core_and_rejects_moved_lock() {
    // Statement checks, not hashes: the live `master` checkout (when present) must pass.
    let live = {
        let configured = std::env::var("DEAS_TEST_COMFY_ROOT")
            .unwrap_or_else(|_| "~/dev/deas-environment/ComfyUI".to_string());
        PathBuf::from(configured.replacen('~', &std::env::var("HOME").unwrap_or_default(), 1))
    };
    if live.is_dir() {
        for name in INTERRUPT_FILES {
            let text = fs::read_to_string(live.join(name)).unwrap();
            assert!(interrupt_protocol(name, &text), "{name} protocol rejected");
        }
    }
    let ok = "class PromptQueue:\n    def __init__(self):\n        self.mutex = threading.RLock()\n        self.not_empty = threading.Condition(self.mutex)\n\n    def get(self, timeout=None):\n        with self.not_empty:\n            pass\n\n    def task_done(self, item_id):\n        with self.mutex:\n            pass\n\n    def get_current_queue(self):\n        with self.mutex:\n            pass\n\nclass PromptExecutor:\n    async def execute_async(self, prompt):\n        nodes.interrupt_processing(False)\n";
    assert!(interrupt_protocol("execution.py", ok));
    // task_done releasing the queue lock before its body could interrupt a foreign successor.
    assert!(!interrupt_protocol(
        "execution.py",
        &ok.replace(
            "def task_done(self, item_id):\n        with self.mutex:",
            "def task_done(self, item_id):\n        with self.other:"
        )
    ));
    assert!(!interrupt_protocol(
        "execution.py",
        &ok.replace("nodes.interrupt_processing(False)", "pass")
    ));
    assert!(!interrupt_protocol(
        "server.py",
        "# unsupported legacy handler"
    ));
    // Issue #98: a `def` header restyle must not silently disable Stop, and must not admit a
    // moved lock either — headers are prefix-matched, lock identity stays exact.
    let annotated = ok.replace(
        "def get(self, timeout=None):",
        "def get(self, timeout: float = 1.0):",
    );
    assert!(interrupt_protocol("execution.py", &annotated));
    assert!(!interrupt_protocol(
        "execution.py",
        &annotated.replace("with self.not_empty:", "with self.other:")
    ));
    assert!(interrupt_protocol(
        "nodes.py",
        "def interrupt_processing(value=True):\n    comfy.model_management.interrupt_current_processing(value)\n"
    ));
    assert!(interrupt_protocol(
        "nodes.py",
        "def interrupt_processing(value: bool = True):\n    comfy.model_management.interrupt_current_processing(value)\n"
    ));
    assert!(!interrupt_protocol(
        "nodes.py",
        "def interrupt_processing(value=True):\n    pass\n"
    ));
    // Issue #98 (ComfyUI 0.48+): the async multi-prompt protocol — per-run interrupt state,
    // the queue's `interrupt_prompt` hook and the executor resetting the flag from the new
    // run's own state at turn acquisition — must be accepted, and a rewired reset refused.
    let ok_b = "class PromptQueue:\n    def __init__(self):\n        self.mutex = threading.RLock()\n        self.not_empty = threading.Condition(self.mutex)\n        self.on_change = lambda: None\n        self.interrupt_prompt = lambda prompt_id: nodes.interrupt_processing()\n\n    def get(self, timeout=None):\n        with self.not_empty:\n            pass\n\n    def task_done(self, item_id, history_result, status, process_item=None):\n        with self.mutex:\n            pass\n\n    def get_current_queue(self):\n        with self.mutex:\n            pass\n\nclass PromptExecutor:\n    def interrupt(self, prompt_id=None):\n        for run in self.runs:\n            if prompt_id is None or run.prompt_id == prompt_id:\n                run.interrupted = True\n\n    async def acquire_turn(self, run):\n        self.turn_holder = run\n        run.blocked = False\n        nodes.interrupt_processing(run.interrupted)\n";
    assert!(interrupt_protocol("execution.py", ok_b));
    let main_b = "e = execution.PromptExecutor(server_instance)\n    q.interrupt_prompt = e.interrupt\n    asyncio.run(prompt_worker_loop(q, server_instance, asset_manager, e))\n";
    assert!(interrupt_protocol("main.py", main_b));
    // A successor inheriting the flag: the reset must come from the new run's own state.
    assert!(!interrupt_protocol(
        "execution.py",
        &ok_b.replace("nodes.interrupt_processing(run.interrupted)", "pass")
    ));
    assert!(!interrupt_protocol(
        "execution.py",
        &ok_b.replace("run.interrupted = True", "pass")
    ));
    // Without the hook wiring the queue signal would not reach the scoped executor interrupt.
    assert!(!interrupt_protocol(
        "main.py",
        "asyncio.run(prompt_worker_loop(q, server_instance))"
    ));
}

#[test]
fn running_interrupt_unsupported_source_cannot_gain_authority_after_launch() {
    let (tmp, approved) = fixture(SERVER);
    let lifecycle = Lifecycle::default();
    lifecycle.launch(approved, Duration::from_secs(5)).unwrap();
    let base = reqwest::Url::parse(&await_state(&lifecycle, "running").endpoint.unwrap()).unwrap();
    let owner = lifecycle.interruption_owner();
    assert!(owner(&base).is_err());
    fs::write(
        tmp.path().join("ComfyUI/server.py"),
        "# unsupported legacy handler",
    )
    .unwrap();
    assert!(owner(&base).is_err());
    assert!(locked(&lifecycle.inner).interrupt_source.is_none());
    lifecycle.stop();
    assert!(owner(&base).is_err());
}

#[test]
#[ignore = "explicit DEAS_TEST_COMFY_SOURCE directory: read-only exact pinned source, no model imports"]
fn running_interrupt_source_backed_launch_proof_and_queue_race() {
    let source = PathBuf::from(
        std::env::var_os("DEAS_TEST_COMFY_SOURCE").expect("set DEAS_TEST_COMFY_SOURCE"),
    );
    for crlf in [false, true] {
        let (tmp, approved) = fixture(SERVER);
        let root = tmp.path();
        for name in INTERRUPT_FILES {
            let bytes = fs::read(source.join(name)).unwrap();
            let bytes = if crlf {
                String::from_utf8(bytes)
                    .unwrap()
                    .replace("\r\n", "\n")
                    .replace('\n', "\r\n")
                    .into_bytes()
            } else {
                bytes
            };
            fs::write(root.join("ComfyUI").join(name), bytes).unwrap();
        }
        InterruptSource::capture(root).unwrap().validate().unwrap();
        // Fixture interpreter serves only bounded CPU HTTP; pinned main.py is never imported/executed.
        fs::write(
            root.join(VENV_PYTHON),
            format!(
                "#!/usr/bin/python3\n{}",
                SERVER.replace(
                    "args=sys.argv[1:]",
                    "assert os.environ.get('DEAS_RUNNING_INTERRUPT_TOKEN')\nargs=sys.argv[1:]"
                )
            ),
        )
        .unwrap();
        let approved = Approved::capture(approved.plan()).unwrap();
        let lifecycle = Lifecycle::default();
        lifecycle.launch(approved, Duration::from_secs(5)).unwrap();
        let endpoint = await_state(&lifecycle, "running").endpoint.unwrap();
        let base = reqwest::Url::parse(&endpoint).unwrap();
        let owner = lifecycle.interruption_owner();
        let (epoch, token) = owner(&base).unwrap();
        assert!(!token.is_empty());
        assert_eq!(owner(&base).unwrap(), (epoch, token.clone()));
        assert!(owner(&reqwest::Url::parse(&format!("{endpoint}foreign/")).unwrap()).is_err());
        let adapter = root.join("ComfyUI/custom_nodes/deas_running_interrupt.py");
        assert_eq!(
            fs::read(&adapter).unwrap(),
            include_bytes!("running_interrupt.py")
        );
        fs::write(&adapter, "# changed").unwrap();
        assert!(owner(&base).is_err());
        fs::write(&adapter, include_bytes!("running_interrupt.py")).unwrap();
        assert!(owner(&base).is_ok());
        let core = root.join("ComfyUI/server.py");
        let original = fs::read(&core).unwrap();
        fs::write(&core, b"# changed after launch").unwrap();
        assert!(owner(&base).is_err());
        fs::write(&core, original).unwrap();
        assert!(owner(&base).is_ok());
        lifecycle.stop();
        assert!(owner(&base).is_err());
        assert!(!crate::logs::native_logs(0)
            .iter()
            .any(|e| e.text.contains(&token)));
    }
    let result = Command::new("/usr/bin/python3")
        .args([
            "-c",
            include_str!("running_interrupt_tests.py"),
            include_str!("running_interrupt.py"),
        ])
        .env("DEAS_TEST_COMFY_SOURCE", source)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn backend_that_accepts_other_websites_is_stopped() {
    // Neither a missing Origin check nor a missing Host check may reach "running".
    for (from, to) in [
        ("self.headers.get('Origin') or ", ""),
        (
            " or not self.headers.get('Host','').startswith('127.0.0.1')",
            "",
        ),
    ] {
        assert!(SERVER.contains(from));
        let (_tmp, approved) = fixture(&SERVER.replace(from, to));
        let lifecycle = Lifecycle::default();
        lifecycle.launch(approved, Duration::from_secs(10)).unwrap();
        let status = await_state(&lifecycle, "failed");
        assert!(status.error.unwrap().contains("deas_origin_guard.py"));
        assert!(status.endpoint.is_none());
    }
}

#[test]
fn origin_guard_python_contract_fixture() {
    let result = Command::new("/usr/bin/python3")
        .args([
            "-c",
            include_str!("origin_guard_tests.py"),
            include_str!("origin_guard.py"),
        ])
        .env_remove("PYTHONPATH")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn output_naming_python_contract_fixture() {
    let result = Command::new("/usr/bin/python3")
        .args([
            "-c",
            include_str!("output_naming_tests.py"),
            include_str!("output_naming.py"),
        ])
        .env_remove("PYTHONPATH")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn output_naming_adapter_is_installed_and_refuses_symlinks() {
    let (tmp, _) = fixture(SERVER);
    install_output_naming(tmp.path()).unwrap();
    let plugin = tmp
        .path()
        .join("ComfyUI/custom_nodes/deas_output_naming.py");
    assert_eq!(
        fs::read_to_string(&plugin).unwrap(),
        include_str!("output_naming.py")
    );
    install_output_naming(tmp.path()).unwrap();
    fs::remove_file(&plugin).unwrap();
    let foreign = tmp.path().join("foreign.py");
    fs::write(&foreign, "untouched").unwrap();
    std::os::unix::fs::symlink(&foreign, &plugin).unwrap();
    assert!(install_output_naming(tmp.path()).is_err());
    assert_eq!(fs::read_to_string(foreign).unwrap(), "untouched");
}

#[test]
fn gguf_core_compat_python_contract_fixture() {
    let result = Command::new("/usr/bin/python3")
        .args([
            "-c",
            include_str!("gguf_core_compat_tests.py"),
            include_str!("gguf_core_compat.py"),
        ])
        .env_remove("PYTHONPATH")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn image_prompting_python_contract_fixture() {
    let result = Command::new("/usr/bin/python3")
        .args([
            "-c",
            include_str!("image_prompting_tests.py"),
            include_str!("image_prompting.py"),
        ])
        .env_remove("PYTHONPATH")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn image_postprocess_python_contract_fixture() {
    let script = r#"
import sys
scope = {}
exec(sys.argv[1], scope)
Gate = scope['NODE_CLASS_MAPPINGS']['DEAS_ImagePostprocessGate']
assert scope['NODE_CLASS_MAPPINGS']['DEAS_VideoPostprocessGate'] is Gate
gate = Gate()
assert Gate.INPUT_TYPES() == {'required': {'baseline': ('IMAGE,STRING',), 'image': ('IMAGE', {'lazy': True})}, 'optional': {'audio': ('AUDIO', {'lazy': True})}}
assert Gate.RETURN_TYPES == ('IMAGE', 'AUDIO')
image, audio = object(), object()
for baseline in [object(), 'saved.png']:
    # Image graphs: audio unconnected (absent kwarg) is never requested.
    assert gate.check_lazy_status(baseline) == ['image']
    assert gate.check_lazy_status(baseline, image) == []
    assert gate.forward(baseline, image) == (image, None)
    # Looped video: connected audio arrives as None until evaluated.
    assert gate.check_lazy_status(baseline, None, None) == ['image', 'audio']
    assert gate.check_lazy_status(baseline, image, None) == ['audio']
    assert gate.check_lazy_status(baseline, image, audio) == []
    assert gate.forward(baseline, image, audio) == (image, audio)
"#;
    let result = Command::new("/usr/bin/python3")
        .args(["-c", script, include_str!("image_postprocess.py")])
        .env_remove("PYTHONPATH")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn image_prompting_installed_before_owned_child_start() {
    let script = SERVER.replace(
        "args=sys.argv[1:]",
        "assert os.path.isfile('custom_nodes/deas_image_prompting.py') and os.path.isfile('custom_nodes/deas_anima_lora.py')\nargs=sys.argv[1:]",
    );
    let (tmp, approved) = fixture(&script);
    let lifecycle = Lifecycle::default();
    lifecycle
        .launch(approved.clone(), Duration::from_secs(5))
        .unwrap();
    await_state(&lifecycle, "running");
    let directory = tmp.path().join("ComfyUI/custom_nodes");
    assert_eq!(
        fs::read(directory.join("deas_image_prompting.py")).unwrap(),
        include_bytes!("image_prompting.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_image_postprocess.py")).unwrap(),
        include_bytes!("image_postprocess.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_lying_sigma.py")).unwrap(),
        include_bytes!("lying_sigma.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_sam3_video_window.py")).unwrap(),
        include_bytes!("sam3_video_window.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_h3_stream_video.py")).unwrap(),
        include_bytes!("h3_stream_video.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_gguf_core_compat.py")).unwrap(),
        include_bytes!("gguf_core_compat.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_anima_lora.py")).unwrap(),
        include_bytes!("anima_lora.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_ram_reserve.py")).unwrap(),
        include_bytes!("ram_reserve.py")
    );
    assert_eq!(
        fs::read(directory.join("deas_refmod_decode.py")).unwrap(),
        include_bytes!("refmod_decode.py")
    );
    let mut entries: Vec<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        [
            "deas_anima_lora.py",
            "deas_gguf_core_compat.py",
            "deas_h3_stream_video.py",
            "deas_image_postprocess.py",
            "deas_image_prompting.py",
            "deas_lying_sigma.py",
            "deas_origin_guard.py",
            "deas_output_naming.py",
            "deas_overdrive.py",
            "deas_ram_reserve.py",
            "deas_refmod_decode.py",
            "deas_sam3_video_window.py"
        ]
    );
    lifecycle.stop();
}

#[test]
fn image_prompting_install_rejects_linked_files_and_directories() {
    let (tmp, approved) = fixture(SERVER);
    let directory = tmp.path().join("ComfyUI/custom_nodes");
    fs::create_dir(&directory).unwrap();
    let foreign = tmp.path().join("foreign.py");
    fs::write(&foreign, "untouched").unwrap();
    let plugin = directory.join("deas_image_prompting.py");
    std::os::unix::fs::symlink(&foreign, &plugin).unwrap();
    let lifecycle = Lifecycle::default();
    assert!(lifecycle
        .launch(approved.clone(), Duration::from_secs(1))
        .is_err());
    assert!(locked(&lifecycle.inner).child.is_none());
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "untouched");
    fs::remove_file(plugin).unwrap();
    fs::remove_file(directory.join("deas_output_naming.py")).unwrap();
    fs::remove_file(directory.join("deas_origin_guard.py")).unwrap();
    fs::remove_dir(&directory).unwrap();
    let foreign_directory = tmp.path().join("foreign_nodes");
    fs::create_dir(&foreign_directory).unwrap();
    std::os::unix::fs::symlink(&foreign_directory, &directory).unwrap();
    assert!(lifecycle.launch(approved, Duration::from_secs(1)).is_err());
    assert!(locked(&lifecycle.inner).child.is_none());
    assert_eq!(fs::read_dir(foreign_directory).unwrap().count(), 0);
}

#[test]
fn a_second_lifecycle_cannot_start_the_same_environment_until_the_first_stops() {
    let (_tmp, approved) = fixture(SERVER);
    let first = Lifecycle::default();
    let second = Lifecycle::default();
    first
        .launch(approved.clone(), Duration::from_secs(5))
        .unwrap();
    await_state(&first, "running");
    let duplicate = second.launch(approved.clone(), Duration::from_secs(5));
    first.stop();
    assert!(
        duplicate.is_err(),
        "second instance must not spawn a duplicate backend"
    );
    second.launch(approved, Duration::from_secs(5)).unwrap();
    await_state(&second, "running");
    second.stop();
}
#[test]
fn real_owned_child_requires_api_before_running_and_stop_is_exact() {
    let (tmp, approved) = fixture(SERVER);
    let lifecycle = Lifecycle::default();
    let cancellation_owner = lifecycle.cancellation_owner();
    assert!(cancellation_owner(&reqwest::Url::parse("http://127.0.0.1:1/").unwrap()).is_err());
    let initial = lifecycle
        .launch(approved.clone(), Duration::from_secs(5))
        .unwrap();
    assert_eq!(initial.state, "starting");
    assert!(initial.endpoint.is_none());
    assert_eq!(initial.output_root, Some(tmp.path().join("ComfyUI/output")));
    assert_eq!(initial.model_roots, vec![tmp.path().join("ComfyUI/models")]);
    assert!(lifecycle.launch(approved, Duration::from_secs(5)).is_err());
    let status = await_state(&lifecycle, "running");
    assert!(!status.generation_ready);
    let endpoint = status.endpoint.unwrap();
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let base = reqwest::Url::parse(&endpoint).unwrap();
    let epoch = cancellation_owner(&base).unwrap();
    assert_eq!(cancellation_owner(&base).unwrap(), epoch);
    for suffix in ["other/", "?token=private", "#fragment"] {
        assert!(
            cancellation_owner(&reqwest::Url::parse(&format!("{endpoint}{suffix}")).unwrap())
                .is_err()
        );
    }
    assert!(cancellation_owner(
        &reqwest::Url::parse(&endpoint.replace("127.0.0.1", "localhost")).unwrap()
    )
    .is_err());
    assert_eq!(
        fs::read_to_string(tmp.path().join("ComfyUI/requests.log")).unwrap(),
        "/api/object_info\n/api/system_stats\n"
    );
    let pid = locked(&lifecycle.inner).child.as_ref().unwrap().id();
    assert_eq!(lifecycle.stop().state, "stopped");
    assert!(cancellation_owner(&base).is_err());
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
    assert!(lifecycle.status().endpoint.is_none());
    assert!(lifecycle.status().output_root.is_none());
    assert!(lifecycle.status().model_roots.is_empty());
    assert!(!lifecycle.stop().generation_ready);
}
#[test]
fn owned_api_readiness_accepts_slow_responses_without_retries() {
    let (tmp, approved) =
        fixture(&SERVER.replace("  body=json.dumps", "  time.sleep(2.25)\n  body=json.dumps"));
    let lifecycle = Lifecycle::default();
    let start = crate::native_logs(0).last().map_or(0, |entry| entry.seq);
    lifecycle.launch(approved, Duration::from_secs(8)).unwrap();
    let status = await_state(&lifecycle, "running");
    assert!(!status.generation_ready);
    let endpoint = reqwest::Url::parse(&status.endpoint.unwrap()).unwrap();
    let port = endpoint.port().unwrap();
    assert_eq!(
        fs::read_to_string(tmp.path().join("ComfyUI/requests.log")).unwrap(),
        "/api/object_info\n/api/system_stats\n"
    );
    let logs = crate::native_logs(start);
    for marker in [
        format!("operation=readiness port={port} listener_ready_ms="),
        format!("operation=readiness port={port} elapsed_ms="),
        "endpoint=object_info elapsed_ms=".into(),
        "endpoint=system_stats elapsed_ms=".into(),
    ] {
        assert!(
            logs.iter()
                .any(|entry| entry.source == crate::logs::Source::Deas
                    && entry.text.contains(&marker)),
            "missing DEAS log: {marker}"
        );
    }
    assert_eq!(lifecycle.stop().state, "stopped");
}
#[test]
fn readiness_timeout_kills_only_owned_process() {
    let (_tmp, approved) = fixture("import time; print('not an API',flush=True); time.sleep(60)");
    let lifecycle = Lifecycle::default();
    lifecycle
        .launch(approved, Duration::from_millis(300))
        .unwrap();
    let pid = locked(&lifecycle.inner).child.as_ref().unwrap().id();
    let status = await_state(&lifecycle, "failed");
    assert!(status.error.unwrap().contains("timed out"));
    assert!(status.endpoint.is_none());
    assert!(!status.generation_ready);
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
    assert!(crate::logs::native_logs(0)
        .iter()
        .any(|entry| entry.text.contains("not an API")));
}
#[test]
fn startup_failure_retains_real_logs() {
    let (_tmp, approved) =
        fixture("import sys; print('fixture startup failed',flush=True); sys.exit(7)");
    let lifecycle = Lifecycle::default();
    lifecycle.launch(approved, Duration::from_secs(2)).unwrap();
    let status = await_state(&lifecycle, "failed");
    assert!(status.error.unwrap().contains("exited"));
    assert!(!status.generation_ready);
    let deadline = Instant::now() + Duration::from_secs(1);
    while !crate::logs::native_logs(0)
        .iter()
        .any(|entry| entry.text.contains("fixture startup failed"))
    {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn manifest_tamper_and_symlink_replacement_never_spawn() {
    let (tmp, approved) = fixture(SERVER);
    fs::write(tmp.path().join("deas-install.json"), "{}").unwrap();
    let lifecycle = Lifecycle::default();
    assert!(lifecycle
        .launch(approved, Duration::from_secs(1))
        .unwrap_err()
        .contains("manifest"));
    assert!(locked(&lifecycle.inner).child.is_none());
    let (tmp, approved) = fixture(SERVER);
    let main = tmp.path().join("ComfyUI/main.py");
    fs::rename(&main, tmp.path().join("original.py")).unwrap();
    std::os::unix::fs::symlink(tmp.path().join("original.py"), &main).unwrap();
    assert!(lifecycle
        .launch(approved, Duration::from_secs(1))
        .unwrap_err()
        .contains("symlink"));
}
#[test]
fn drop_cleans_owned_group() {
    let (_tmp, approved) = fixture("import time; time.sleep(60)");
    let lifecycle = Lifecycle::default();
    lifecycle.launch(approved, Duration::from_secs(5)).unwrap();
    let pid = locked(&lifecycle.inner).child.as_ref().unwrap().id();
    drop(lifecycle);
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
}
#[test]
fn changed_launch_file_never_spawns() {
    let (tmp, approved) = fixture(SERVER);
    fs::write(tmp.path().join("ComfyUI/main.py"), "print('replaced')").unwrap();
    let lifecycle = Lifecycle::default();
    assert!(lifecycle.launch(approved, Duration::from_secs(1)).is_err());
    assert!(locked(&lifecycle.inner).child.is_none());
}
#[test]
fn stalled_owned_http_respects_overall_readiness_deadline() {
    let (tmp, approved) = fixture(&SERVER.replace(
        "  body=json.dumps",
        "  with open('stalled-request.pid','w') as f: f.write(str(os.getpid()))\n  time.sleep(60)\n  body=json.dumps",
    ));
    let lifecycle = Lifecycle::default();
    let overall_deadline = Duration::from_millis(300);
    let total_started = Instant::now();
    let launch_started = Instant::now();
    lifecycle.launch(approved, overall_deadline).unwrap();
    let launch_duration = launch_started.elapsed();
    let terminal_started = Instant::now();
    let status = await_state(&lifecycle, "failed");
    let terminal_observation = terminal_started.elapsed();
    let total_elapsed = total_started.elapsed();
    let stalled_pid = fs::read_to_string(tmp.path().join("ComfyUI/stalled-request.pid"))
        .ok()
        .and_then(|value| value.trim().parse::<u32>().ok());
    let timing = format!(
        "caller-observed durations: launch_call={launch_duration:?}, post_launch_terminal_state={terminal_observation:?}, total={total_elapsed:?}"
    );
    eprintln!(
        "stalled readiness diagnostics: {timing}; stalled_request_pid={stalled_pid:?}; terminal_status={status:?}"
    );

    assert!(
        status.error.as_deref().is_some_and(
            |error| error.contains("Overall readiness deadline reached at object_info")
        ),
        "{timing}; {status:?}"
    );
    assert!(!status.generation_ready, "{timing}; {status:?}");
    assert!(status.endpoint.is_none(), "{timing}; {status:?}");
    assert!(locked(&lifecycle.inner).child.is_none(), "{timing}");
    assert!(
        stalled_pid.is_some(),
        "fixture never recorded entry into the stalled HTTP request; {timing}; {status:?}"
    );
    if let Some(pid) = stalled_pid {
        assert!(!Path::new(&format!("/proc/{pid}")).exists(), "{timing}");
    }
    // Bound caller-observed post-launch liveness, excluding synchronous launch
    // validation/spawn. The supervisor's 300 ms clock starts after runtime
    // construction and may already be running when launch returns; this is not
    // a precise supervisor/cleanup measurement. Retain launch/total diagnostics.
    assert!(
        terminal_observation < Duration::from_secs(1),
        "{timing}; {status:?}"
    );
}
#[test]
fn running_child_losing_owned_listener_is_failed_not_adopted() {
    let script = SERVER.replace(
        "server.serve_forever()",
        "[server.handle_request() for _ in range(4)]; time.sleep(0.3)\ntime.sleep(60)",
    );
    let (_tmp, approved) = fixture(&script);
    let lifecycle = Lifecycle::default();
    lifecycle.launch(approved, Duration::from_secs(2)).unwrap();
    assert_eq!(await_state(&lifecycle, "running").state, "running");
    // The fixture closes its listener after the two API probes and the two request-guard probes but stays alive.
    let status = await_state(&lifecycle, "failed");
    assert!(status.endpoint.is_none());
    assert!(!status.generation_ready);
}
#[test]
fn invalid_owned_api_never_marks_running() {
    let script = SERVER.replace("{'FixtureNode':{}}", "[]").replace(
        "  with open('requests.log','a')",
        "  if self.path == '/api/object_info' and os.path.exists('requests.log'): time.sleep(60)\n  with open('requests.log','a')",
    );
    let (_tmp, approved) = fixture(&script);
    let lifecycle = Lifecycle::default();
    // Preserve the malformed-API diagnostic even if a later probe stalls at the deadline.
    lifecycle.launch(approved, Duration::from_secs(2)).unwrap();
    let status = await_state(&lifecycle, "failed");
    assert!(
        status
            .error
            .as_ref()
            .is_some_and(|e| e.contains("object_info must be a JSON object")),
        "{status:?}"
    );
    assert!(status.endpoint.is_none());
    assert!(!status.generation_ready);
}
#[test]
fn stop_kills_owned_descendant_but_not_unrelated_child() {
    use std::os::unix::process::CommandExt;
    struct Foreign(Child);
    impl Drop for Foreign {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut foreign_command = Command::new("/usr/bin/sleep");
    foreign_command.arg("30").process_group(0);
    let mut foreign = Foreign(foreign_command.spawn().unwrap());
    let script = "import subprocess,time\np=subprocess.Popen(['/usr/bin/sleep','30'])\nopen('descendant.pid','w').write(str(p.pid))\ntime.sleep(30)";
    let (tmp, approved) = fixture(script);
    let lifecycle = Lifecycle::default();
    lifecycle.launch(approved, Duration::from_secs(5)).unwrap();
    let pid_file = tmp.path().join("ComfyUI/descendant.pid");
    let deadline = Instant::now() + Duration::from_secs(2);
    while !pid_file.exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    let pid: u32 = fs::read_to_string(pid_file).unwrap().parse().unwrap();
    lifecycle.stop();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => break,
            Ok(stat) if stat.split_whitespace().nth(2) == Some("Z") => break,
            _ => {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    assert!(foreign.0.try_wait().unwrap().is_none());
}
#[test]
fn stop_during_probe_does_not_allow_stale_running_status() {
    let (_tmp, approved) =
        fixture(&SERVER.replace("  body=json.dumps", "  time.sleep(60)\n  body=json.dumps"));
    let lifecycle = Lifecycle::default();
    lifecycle
        .launch(approved, Duration::from_millis(300))
        .unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(lifecycle.stop().state, "stopped");
    std::thread::sleep(Duration::from_millis(250));
    let status = lifecycle.status();
    assert_eq!(status.state, "stopped");
    assert!(status.endpoint.is_none());
}
#[test]
fn exact_ipc_status_schema_never_claims_generation() {
    assert_eq!(
        serde_json::to_value(Status::default()).unwrap(),
        serde_json::json!({"state":"stopped","endpoint":null,"error":null,"generationReady":false})
    );
}
#[test]
fn the_owned_backend_ceiling_covers_the_native_upload_law() {
    // Issue #92: aiohttp answers 413 above --max-upload-size before `/upload/image` ever runs, while the
    // native reference upload law allows 512 MiB videos. The start line must carry the matching ceiling.
    let start = include_str!("backend.rs");
    assert!(
        start.contains("\"--max-upload-size\""),
        "the owned backend needs ComfyUI's request-body ceiling raised"
    );
    assert!(
        start.contains("crate::jobs::BACKEND_UPLOAD_CEILING_MIB"),
        "and it must be the same ceiling the native upload law uses"
    );
}

#[test]
fn writable_or_replaced_owned_environment_is_rejected() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, approved) = fixture(SERVER);
    fs::set_permissions(
        tmp.path().join("ComfyUI"),
        fs::Permissions::from_mode(0o777),
    )
    .unwrap();
    let lifecycle = Lifecycle::default();
    assert!(lifecycle
        .launch(approved, Duration::from_secs(1))
        .unwrap_err()
        .contains("writable"));
    assert!(locked(&lifecycle.inner).child.is_none());
    let (tmp, approved) = fixture(SERVER);
    fs::rename(
        tmp.path().join("ComfyUI"),
        tmp.path().join("original-comfy"),
    )
    .unwrap();
    fs::create_dir(tmp.path().join("ComfyUI")).unwrap();
    fs::copy(
        tmp.path().join("original-comfy/main.py"),
        tmp.path().join("ComfyUI/main.py"),
    )
    .unwrap();
    assert!(lifecycle
        .launch(approved, Duration::from_secs(1))
        .unwrap_err()
        .contains("identity"));
}
// Issue #50: an environment provisioned on a host whose umask is 0002 left every entry uv, git and
// the managed Python created group-writable, so capture refused the folder the installer had just
// built. capture narrows those bits before recording any identity; only a change made *after*
// capture stays a refusal (writable_or_replaced_owned_environment_is_rejected above).
#[test]
fn capture_narrows_a_group_writable_environment_it_owns() {
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
    fn make_group_writable(dir: &std::path::Path) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                make_group_writable(&path);
            }
            // One entry starts private (0o600) so the repair must show it never widens anything.
            let base = if path.file_name() == Some(std::ffi::OsStr::new("deas-plan.json")) {
                0o600
            } else {
                meta.mode() & 0o777
            };
            fs::set_permissions(&path, fs::Permissions::from_mode(base | 0o022)).unwrap();
        }
        let base = fs::metadata(dir).unwrap().mode() & 0o777;
        fs::set_permissions(dir, fs::Permissions::from_mode(base | 0o022)).unwrap();
    }
    let (tmp, approved) = fixture(SERVER);
    let root = tmp.path().to_path_buf();
    make_group_writable(&root);
    assert_ne!(fs::metadata(root.join("venv")).unwrap().mode() & 0o022, 0);
    // A symlink inside the environment must not drag the repair outside: its target is foreign.
    let outside = tempfile::tempdir().unwrap();
    let outside = outside.path().join("foreign-model");
    fs::write(&outside, "foreign fixture").unwrap();
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o666)).unwrap();
    symlink(&outside, root.join("foreign-link")).unwrap();
    let recaptured = Approved::capture(approved.plan()).unwrap();
    recaptured.validate().unwrap();
    for name in [
        "",
        "ComfyUI",
        "ComfyUI/main.py",
        "venv",
        "venv/bin/python",
        "runtime/python",
        "deas-plan.json",
        "deas-install.json",
    ] {
        let path = root.join(name);
        assert_eq!(
            fs::metadata(&path).unwrap().mode() & 0o022,
            0,
            "{name} keeps group/world write"
        );
    }
    assert_eq!(
        fs::metadata(root.join("deas-plan.json")).unwrap().mode() & 0o777,
        0o600,
        "the repair only ever clears bits"
    );
    assert_eq!(
        fs::metadata(&outside).unwrap().mode() & 0o777,
        0o666,
        "a symlink target outside the environment stays untouched"
    );
    assert!(crate::logs::native_logs(0)
        .iter()
        .any(|entry| entry.text.contains("backend.owned-environment")));
}
#[test]
fn foreign_listener_is_never_adopted_or_stopped() {
    let foreign = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = foreign.local_addr().unwrap().port();
    let (_tmp, approved) = fixture("import time; time.sleep(60)");
    let lifecycle = Lifecycle::default();
    lifecycle
        .launch_port(approved, Duration::from_secs(2), port)
        .unwrap();
    let status = await_state(&lifecycle, "failed");
    assert!(status.error.unwrap().contains("foreign listener"));
    assert!(status.endpoint.is_none());
    foreign.set_nonblocking(true).unwrap();
    assert_eq!(
        foreign.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "The foreign listener must not even receive readiness probes"
    );
    lifecycle.stop();
    assert!(std::net::TcpStream::connect(foreign.local_addr().unwrap()).is_ok());
}
#[test]
fn stop_allows_python_finally_and_drains_shutdown_output_before_restarting() {
    let script = SERVER.replace(
        "with socketserver.TCPServer(('127.0.0.1',port),Handler) as server: server.serve_forever()",
        "try:\n with socketserver.TCPServer(('127.0.0.1',port),Handler) as server: server.serve_forever()\nfinally:\n print('cleanup output\\n' * 20000, flush=True)\n time.sleep(0.1)\n open('clean-stop','w').write('finished')",
    );
    let (tmp, approved) = fixture(&script);
    let lifecycle = Lifecycle::default();
    for _ in 0..2 {
        lifecycle
            .launch(approved.clone(), Duration::from_secs(5))
            .unwrap();
        await_state(&lifecycle, "running");
        let before = crate::logs::native_logs(0).last().map_or(0, |e| e.seq);
        let started = Instant::now();
        assert_eq!(lifecycle.stop().state, "stopped");
        assert!(started.elapsed() < STOP_GRACE);
        let shutdown_logs = crate::logs::native_logs(before);
        assert!(shutdown_logs
            .iter()
            .any(|e| e.text == "Owned backend shut down gracefully"));
        assert!(!shutdown_logs.iter().any(|e| e.text.contains("escalating")));
        assert_eq!(
            fs::read_to_string(tmp.path().join("ComfyUI/clean-stop")).unwrap(),
            "finished"
        );
        fs::remove_file(tmp.path().join("ComfyUI/clean-stop")).unwrap();
    }
}

#[test]
fn stop_escalates_only_after_grace_when_descendant_ignores_interrupt() {
    let script = SERVER.replace(
        "args=sys.argv[1:]",
        "import subprocess\np=subprocess.Popen([sys.executable,'-c',\"import signal,time; signal.signal(signal.SIGINT,signal.SIG_IGN); open('stubborn-ready','w').write('ready'); time.sleep(60)\"])\nopen('descendant.pid','w').write(str(p.pid))\nargs=sys.argv[1:]",
    );
    let (tmp, approved) = fixture(&script);
    let lifecycle = Lifecycle::default();
    lifecycle.launch(approved, Duration::from_secs(5)).unwrap();
    await_state(&lifecycle, "running");
    let deadline = Instant::now() + Duration::from_secs(2);
    while !tmp.path().join("ComfyUI/stubborn-ready").exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    let pid: u32 = fs::read_to_string(tmp.path().join("ComfyUI/descendant.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let before = crate::logs::native_logs(0).last().map_or(0, |e| e.seq);
    let started = Instant::now();
    lifecycle.stop();
    assert!(started.elapsed() >= STOP_GRACE);
    assert!(started.elapsed() < STOP_GRACE + Duration::from_secs(2));
    let deadline = Instant::now() + Duration::from_secs(2);
    while fs::read_to_string(format!("/proc/{pid}/stat"))
        .is_ok_and(|s| s.split_whitespace().nth(2) != Some("Z"))
    {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(crate::logs::native_logs(before)
        .iter()
        .any(|e| e.text.contains("escalating to forced owned-group cleanup")));
}

#[test]
fn no_console_python_shutdown_pipe_wakes_asyncio_and_runs_finally() {
    use std::io::Write;
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("main.py"),
        r#"
import asyncio, sys
assert sys.argv == ['main.py', 'fixture-arg']
event_loop = asyncio.new_event_loop()
async def wait():
    open('ready', 'w').write('ready')
    await asyncio.Event().wait()
try:
    event_loop.run_until_complete(wait())
except KeyboardInterrupt:
    pass
finally:
    open('clean-stop', 'w').write('finished')
"#,
    )
    .unwrap();
    let mut child = Command::new("/usr/bin/python3")
        .args(["-u", "-c", WINDOWS_BOOTSTRAP, "main.py", "fixture-arg"])
        .current_dir(tmp.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !tmp.path().join("ready").exists() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("bootstrap did not start");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.stdin.take().unwrap().write_all(b"stop\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("bootstrap did not stop");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(child.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(tmp.path().join("clean-stop")).unwrap(),
        "finished"
    );
}

#[test]
fn clean_log_line_strips_terminal_control_sequences() {
    assert_eq!(
        clean_log_line(b"\x1b[32m[INFO]\x1b[0m Starting server\n"),
        "[INFO] Starting server"
    );
    assert_eq!(clean_log_line(b" 10%\r 55%\r100% done\r\n"), "100% done");
    assert_eq!(
        clean_log_line(b"\x1b]0;title\x07a\tb\x08c\x1b]8;;x\x1b\\d"),
        "a\tbcd"
    );
    assert_eq!(
        clean_log_line("Gr\u{fc}\u{df}e \u{2713}\n".as_bytes()),
        "Grüße ✓"
    );
    assert_eq!(clean_log_line(b"\n"), "");
}
#[test]
fn log_capture_splits_progress_bar_redraws_into_live_segments() {
    let mut reader = std::io::Cursor::new(
        b" 25%|##  | 1/4\r 50%|### | 2/4\r100%|####| 4/4\r\nDone\nTail".to_vec(),
    );
    let mut segments = vec![];
    let mut line = Vec::new();
    loop {
        line.clear();
        match read_log_segment(&mut reader, &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = clean_log_line(&line);
                if !text.is_empty() {
                    segments.push(text);
                }
            }
        }
    }
    assert_eq!(
        segments,
        [
            " 25%|##  | 1/4",
            " 50%|### | 2/4",
            "100%|####| 4/4",
            "Done",
            "Tail"
        ]
    );
    // An endless line without delimiters is still bounded per segment.
    let mut long = std::io::Cursor::new(vec![b'x'; MAX_LOG_LINE as usize + 10]);
    let mut line = Vec::new();
    assert_eq!(
        read_log_segment(&mut long, &mut line).unwrap(),
        MAX_LOG_LINE as usize
    );
    line.clear();
    assert_eq!(read_log_segment(&mut long, &mut line).unwrap(), 10);
}
#[test]
fn native_backend_test_command_is_registered_and_permitted() {
    assert!(include_str!("../permissions/backend.toml").contains("\"native_backend_test\""));
    assert!(include_str!("main.rs").contains("deas::native_backend_test"));
}
#[test]
fn native_backend_gpu_commands_are_registered_and_permitted() {
    for command in ["native_backend_gpus", "native_backend_set_gpu"] {
        assert!(
            include_str!("../permissions/backend.toml").contains(&format!("\"{command}\"")),
            "{command} missing from backend permission"
        );
        assert!(
            include_str!("main.rs").contains(&format!("deas::{command},")),
            "{command} missing from the invoke handler"
        );
    }
}
#[test]
fn native_backend_test_lists_dependencies_of_the_approved_environment() {
    let (_tmp, approved) = fixture(SERVER);
    let engine = crate::install::Engine::default();
    let missing = engine.backend_test();
    assert_eq!(missing.len(), 5);
    assert!(missing.iter().all(|c| !c.ok));
    crate::install::lock(&engine.inner).approved = Some(approved);
    let checks = engine.backend_test();
    let ok = |id: &str| checks.iter().find(|c| c.id == id).unwrap().ok;
    assert!(ok("environment") && ok("python") && ok("comfyui"));
    assert!(!ok("nodes")); // The fixture environment has no DaSiWa node checkout.
    assert!(!ok("api"));
}

#[test]
fn kjnodes_missing_triton_traceback_is_condensed_and_other_output_is_untouched() {
    let traceback = [
        "[WARNING] KJNodes: PatchTritonVAE node could not be imported. PatchTritonVAE will be unavailable.",
        "Traceback (most recent call last):",
        r#"  File "C:\env\ComfyUI\custom_nodes\ComfyUI-KJNodes\nodes\triton_vae.py", line 10, in <module>"#,
        "    import triton",
        "ModuleNotFoundError: No module named 'triton'",
        "The above exception was the direct cause of the following exception:",
        "Traceback (most recent call last):",
        r#"  File "C:\env\ComfyUI\custom_nodes\ComfyUI-KJNodes\__init__.py", line 386, in <module>"#,
        "    from .nodes.triton_vae import PatchTritonVAE",
        "    ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^",
        "ImportError: PatchTritonVAE requires triton (pip install triton, or triton-windows)",
    ];
    let mut condenser = super::LogCondenser::default();
    let mut out = vec![];
    for line in ["Import times for custom nodes:"]
        .iter()
        .chain(traceback.iter())
        .chain(["Starting server"].iter())
    {
        out.extend(condenser.feed((*line).into()));
    }
    out.extend(condenser.finish());
    assert_eq!(
        out,
        vec![
            "Import times for custom nodes:".to_string(),
            super::KJNODES_TRITON_SUMMARY.into(),
            "Starting server".into()
        ]
    );
    // A different failure inside the same block is never hidden.
    let mut condenser = super::LogCondenser::default();
    let mut out = vec![];
    for line in &traceback[..3] {
        out.extend(condenser.feed((*line).into()));
    }
    out.extend(condenser.feed("RuntimeError: CUDA driver mismatch".into()));
    out.extend(condenser.feed("next".into()));
    assert_eq!(out.len(), 5);
    assert_eq!(out[3], "RuntimeError: CUDA driver mismatch");
    // A block cut off by process exit is flushed verbatim.
    let mut condenser = super::LogCondenser::default();
    for line in &traceback[..4] {
        assert!(condenser.feed((*line).into()).is_empty());
    }
    assert_eq!(condenser.finish().len(), 4);
}

#[test]
fn the_owned_backend_child_asks_python_for_a_fault_handler() {
    // Issue #66: a backend that dies from a native NTSTATUS left nothing readable in the log.
    let env = python_child_env();
    let keys: Vec<&str> = env.iter().map(|(key, _)| *key).collect();
    assert!(
        keys.contains(&"PYTHONFAULTHANDLER"),
        "a fatal native exception has to leave a Python traceback: {keys:?}"
    );
    for kept in ["PYTHONUTF8", "PYTHONNOUSERSITE", "PYTHONDONTWRITEBYTECODE"] {
        assert!(
            keys.contains(&kept),
            "{kept} is still part of the child environment"
        );
    }
    assert!(
        env.iter().all(|(_, value)| *value == "1"),
        "every switch is an on/off flag, not a path an environment could smuggle"
    );
}

/// Opened for other machines: DEAS still recognises its own listener, and a backend that does not ask them for the
/// code is stopped. Until 0.5.0 it never started ("foreign listener").
#[cfg(target_os = "linux")]
#[test]
fn a_backend_open_to_the_network_runs_only_when_it_asks_for_the_code() {
    let open = SERVER
        .replace("=='127.0.0.1'", "=='0.0.0.0'")
        .replace("(('127.0.0.1',port)", "(('0.0.0.0',port)")
        .replace("print(", "socketserver.TCPServer.allow_reuse_address=True\nprint(");
    let asking = open.replace(
        " def do_GET(self):\n",
        " def do_GET(self):\n  if self.client_address[0]!='127.0.0.1':\n   self.send_response(401); self.send_header('Content-Length','0'); self.end_headers(); return\n",
    );
    for (script, state) in [(asking, "running"), (open, "failed")] {
        if state == "failed" && crate::split::lan_ip().is_none_or(|ip| ip.starts_with("127.")) {
            continue; // No network: nobody outside could be asked.
        }
        let (tmp, approved) = fixture(&script);
        let folders = crate::settings::Folders {
            listen: Some("0.0.0.0".into()),
            ..Default::default()
        };
        let saved = crate::settings::write(tmp.path(), folders).unwrap();
        assert_eq!(saved.pair_token.unwrap().len(), 14);
        let lifecycle = Lifecycle::default();
        lifecycle.start(approved).unwrap();
        let status = await_state(&lifecycle, state);
        lifecycle.stop();
        if state == "running" {
            assert!(status.endpoint.unwrap().starts_with("http://127.0.0.1:"));
        }
    }
}
