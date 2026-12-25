// Include inside install.rs's existing #[cfg(test)] mod tests.
/// A folder as a stopped install leaves it: the plan is written, the install manifest is not.
fn stopped(tmp: &tempfile::TempDir, last: progress::Progress) -> Plan {
    let mut plan = Engine::default().plan(request(tmp.path())).unwrap();
    plan.space = None;
    let root = Path::new(&plan.request.storage_path);
    create_owned_dir(root).unwrap();
    prepare_dirs(root).unwrap();
    write_owned_file(
        &root.join("deas-plan.json"),
        &serde_json::to_vec_pretty(&plan).unwrap(),
    )
    .unwrap();
    progress::write(root, &last).unwrap();
    plan
}
fn stopped_at(step: &str, state: &str) -> progress::Progress {
    progress::Progress {
        state: state.into(),
        step: step.into(),
        done: vec!["uv".into(), "python".into()],
        error: Some("network gone".into()),
        ..progress::Progress::new("install")
    }
}

#[test]
fn a_stopped_install_names_its_step_and_offers_both_ways_on() {
    let tmp = scratch();
    let old = stopped(&tmp, stopped_at("torch", "running"));
    let root = Path::new(&old.request.storage_path);
    let engine = Engine::default();
    assert_eq!(
        engine.plan(old.request.clone()).unwrap_err(),
        UNFINISHED_INSTALL
    );
    let (plan, last) = progress::unfinished(root).unwrap();
    assert_eq!(plan.request.storage_path, old.request.storage_path);
    assert_eq!((last.step.as_str(), last.state.as_str()), ("torch", "running"));
    for way in [Unfinished::Resume, Unfinished::Clean] {
        let plan = engine
            .plan_for(old.request.clone(), Some(way))
            .unwrap();
        assert_eq!(plan.unfinished, Some(way));
        assert_ne!(plan.id, old.id);
        assert_baseline_platform_support(&plan);
    }
    // Reading and planning changed nothing.
    assert_eq!(progress::read(root).unwrap().step, "torch");
    // A finished or foreign folder is never continued.
    std::fs::write(root.join("deas-install.json"), "{}").unwrap();
    assert!(progress::unfinished(root).is_none());
    assert!(engine
        .plan_for(old.request.clone(), Some(Unfinished::Clean))
        .is_err());
    let mut other = old.request;
    other.storage_path = tmp.path().to_str().unwrap().into();
    assert!(engine.plan_for(other, Some(Unfinished::Clean)).is_err());
}

#[test]
fn a_folder_left_by_an_older_version_can_be_continued_without_a_record() {
    let tmp = scratch();
    let old = stopped(&tmp, stopped_at("torch", "running"));
    let root = Path::new(&old.request.storage_path);
    progress::clear(root);
    let (_, last) = progress::unfinished(root).unwrap();
    assert_eq!(last, progress::Progress::default());
    assert!(Engine::default()
        .plan_for(old.request, Some(Unfinished::Resume))
        .is_ok());
}

#[test]
fn starting_over_removes_what_deas_made_and_keeps_the_users_files() {
    let tmp = scratch();
    let plan = stopped(&tmp, stopped_at("torch", "failed"));
    let root = Path::new(&plan.request.storage_path);
    let kept = [
        "ComfyUI/models/loras/mine.safetensors",
        "ComfyUI/output/picture.png",
        "ComfyUI/custom_nodes/My-Nodes/.git/HEAD",
        "notes.txt",
    ];
    let removed = [
        "venv/pyvenv.cfg",
        "runtime/uv",
        "cache/uv/wheel",
        "ComfyUI/.git/HEAD",
        "ComfyUI/custom_nodes/ComfyUI-DaSiWa-Nodes/.git/HEAD",
    ];
    for file in kept.iter().chain(&removed) {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), "x").unwrap();
    }
    // An adopted folder keeps everything but its venv and runtime.
    progress::wipe(root, true).unwrap();
    assert!(!root.join("venv").exists() && !root.join("runtime").exists());
    assert!(root.join("cache/uv/wheel").exists() && root.join("ComfyUI/.git/HEAD").exists());
    progress::wipe(root, false).unwrap();
    for file in kept {
        assert!(root.join(file).is_file(), "{file}");
    }
    for file in removed {
        assert!(!root.join(file).exists(), "{file}");
    }
    assert!(progress::read(root).is_none());
}

#[test]
fn progress_is_written_at_every_step_and_removed_after_success() {
    let tmp = scratch();
    let inner = Arc::new(Mutex::new(Inner::default()));
    let begin = |run: &str| {
        lock(&inner).run = Some(progress::Run {
            root: tmp.path().into(),
            progress: progress::Progress::new(run),
            ..Default::default()
        });
    };
    let finish = |state: &str| {
        let mut g = lock(&inner);
        g.status.state = state.into();
        g.status.error = (state == "failed").then(|| "no route".into());
        finish_progress(&mut g);
        assert!(g.run.is_none());
    };
    begin("install");
    step(&inner, "uv");
    step(&inner, "torch");
    // What a crash would leave behind.
    let crash = progress::read(tmp.path()).unwrap();
    assert_eq!((crash.state.as_str(), crash.step.as_str()), ("running", "torch"));
    assert_eq!(crash.done, ["uv"]);
    assert!(crash.at > 0 && crash.venv_suspect());
    finish("failed");
    let failed = progress::read(tmp.path()).unwrap();
    assert_eq!(failed.error.as_deref(), Some("no route"));
    assert!(!failed.venv_suspect(), "its installer ended normally");
    begin("update");
    step(&inner, "requirements");
    finish("cancelled");
    assert!(progress::read(tmp.path()).unwrap().venv_suspect());
    begin("update");
    step(&inner, "comfy");
    finish("succeeded");
    assert!(progress::read(tmp.path()).is_none());
    // An update that could not even fetch ComfyUI changed nothing.
    begin("update");
    step(&inner, "comfy");
    finish("failed");
    assert!(progress::read(tmp.path()).is_none());
    // ... but it must not hide what an earlier one left half-done.
    begin("update");
    lock(&inner).run.as_mut().unwrap().before = Some(crash.clone());
    step(&inner, "comfy");
    finish("failed");
    assert_eq!(progress::read(tmp.path()), Some(crash));
}

#[test]
fn a_stopped_venv_is_kept_only_when_all_packages_were_in_and_nothing_changed() {
    let tmp = scratch();
    let old = Engine::default().plan(request(tmp.path())).unwrap();
    let same = Plan {
        id: "another".into(),
        ..old.clone()
    };
    assert!(resumable_venv(&old, &same, &stopped_at("verify", "failed")));
    assert!(!resumable_venv(&old, &same, &stopped_at("nodes", "failed")));
    let mut changed = same.clone();
    changed.request.comfy_ref = "v0.50.0".into();
    assert!(!resumable_venv(&old, &changed, &stopped_at("verify", "failed")));
    let mut changed = same;
    changed.torch = Some(old_cpu());
    assert!(!resumable_venv(&old, &changed, &stopped_at("verify", "failed")));
}

/// Real Git against a local repository: an intact finished checkout is kept without a fetch, a
/// changed one is fetched again, and a stale lock of a killed Git does not block it.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_finished_checkout_is_reused_only_while_it_is_intact() {
    let Some(git) = git_path(None) else { return };
    let tmp = scratch();
    let root = tmp.path();
    prepare_dirs(root).unwrap();
    let source = root.join("source");
    let target = root.join("ComfyUI");
    std::fs::create_dir(&source).unwrap();
    let inner = Arc::new(Mutex::new(Inner::default()));
    let cancel = Arc::new(AtomicBool::new(false));
    let git_run = |dir: PathBuf, args: Vec<&'static str>| {
        let (git, inner, cancel) = (git.clone(), inner.clone(), cancel.clone());
        async move {
            run(&git, &args, &dir, root, &inner, &cancel)
                .await
                .unwrap()
        }
    };
    let commit = vec![
        "-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false",
        "commit", "-qam", "x",
    ];
    git_run(source.clone(), vec!["init", "-q", "."]).await;
    std::fs::write(source.join("main.py"), "1").unwrap();
    git_run(source.clone(), vec!["add", "main.py"]).await;
    git_run(source.clone(), commit.clone()).await;
    let url = source.to_str().unwrap().to_owned();
    lock(&inner).run = Some(progress::Run {
        root: root.into(),
        in_place: true,
        ..Default::default()
    });
    // The user's file is already there: the checkout starts in the existing folder.
    std::fs::create_dir_all(target.join("models")).unwrap();
    std::fs::write(target.join("models/mine"), "mine").unwrap();
    let get = || fetch("comfy", &git, &url, "HEAD", &target, root, &inner, &cancel);
    let first = get().await.unwrap();
    assert_eq!(
        progress::read(root).unwrap().revisions["comfy"],
        first,
        "recorded for a continuation"
    );
    // Upstream moves on; the finished checkout stays at the recorded commit.
    std::fs::write(source.join("main.py"), "2").unwrap();
    git_run(source.clone(), commit).await;
    lock(&inner).run.as_mut().unwrap().reuse = [("comfy".to_owned(), first.clone())].into();
    assert_eq!(get().await.unwrap(), first);
    std::fs::write(target.join("main.py"), "half").unwrap();
    std::fs::write(target.join(".git/index.lock"), "").unwrap();
    progress::clear_git_locks(root);
    assert_ne!(get().await.unwrap(), first, "a changed checkout is fetched");
    assert_eq!(std::fs::read(target.join("main.py")).unwrap(), b"2");
    assert_eq!(std::fs::read(target.join("models/mine")).unwrap(), b"mine");
}

#[cfg(target_os = "linux")]
#[test]
fn an_unfinished_update_is_named_when_the_environment_opens_and_repaired_when_it_cannot() {
    let (tmp, approved) = crate::backend::tests::fixture(crate::backend::tests::SERVER);
    let root = tmp.path();
    let last = progress::Progress {
        state: "running".into(),
        step: "requirements".into(),
        ..progress::Progress::new("update")
    };
    progress::write(root, &last).unwrap();
    let engine = Engine::default();
    let request = approved.plan().request.clone();
    let preview = engine.plan(request.clone()).unwrap();
    assert!(preview.reopen_id.is_some());
    assert_eq!(preview.interrupted.unwrap().step, "requirements");
    // A reinstall stopped after it removed the venv: offered as a repair, not as a dead end.
    std::fs::remove_dir_all(root.join("venv")).unwrap();
    let preview = engine.plan(request.clone()).unwrap();
    let repair = preview.repair.unwrap();
    assert!(preview.interrupted.is_some() && preview.reopen_id.is_none());
    assert!(engine.arm_pin_repair(&repair.id, true).unwrap(), "rebuilds the venv");
    // Without a record the same damage stays an error.
    progress::clear(root);
    assert!(engine.plan(request).is_err());
}

#[test]
fn the_node_pack_ref_is_optional_validated_and_only_recorded_when_chosen() {
    let tmp = scratch();
    let engine = Engine::default();
    let mut r = request(tmp.path());
    r.features = vec!["director".into()];
    for default in [None, Some("main"), Some("  ")] {
        r.nodepack_ref = default.map(Into::into);
        let plan = engine.plan(r.clone()).unwrap();
        assert_eq!(plan.request.nodepack_ref(), "main");
        assert!(serde_json::to_value(&plan.request)
            .unwrap()
            .get("nodepackRef")
            .is_none());
    }
    for bad in ["--upload-pack=x", "a b", "../x", "https://x/y"] {
        r.nodepack_ref = Some(bad.into());
        assert!(engine.plan(r.clone()).unwrap_err().contains("node pack ref"), "{bad}");
    }
    r.nodepack_ref = Some("v0.5.70".into());
    let mut plan = engine.plan(r).unwrap();
    let detail = |plan: &Plan| {
        plan.steps
            .iter()
            .find(|s| s.id == "nodes")
            .unwrap()
            .detail
            .clone()
    };
    assert!(detail(&plan).contains("v0.5.70"));
    // An update may change exactly this choice in the recorded plan.
    plan.space = None;
    let root = Path::new(&plan.request.storage_path);
    std::fs::create_dir_all(root).unwrap();
    let path = root.join("deas-plan.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&plan).unwrap()).unwrap();
    let mut updated = plan.clone();
    set_nodepack_ref(&mut updated, None);
    persist_updated_plan(&updated).unwrap();
    let stored: Plan = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(stored.request.nodepack_ref(), "main");
    assert!(detail(&stored).contains("nodepack main"));
}

#[test]
fn a_node_pack_change_belongs_to_a_comfyui_update() {
    let tmp = scratch();
    let engine = Engine::default();
    let plan = engine.plan(request(tmp.path())).unwrap();
    lock(&engine.inner).repair = Some(plan);
    for scope in [UpdateScope::Torch, UpdateScope::Previous] {
        assert!(engine
            .update_to(false, true, scope, Some("main"), false)
            .unwrap_err()
            .contains("ComfyUI update"));
    }
    assert!(engine
        .update_to(false, true, UpdateScope::Comfy, Some("--bad"), false)
        .is_err());
    assert_ne!(lock(&engine.inner).status.state, "running");
}

#[test]
fn a_full_drive_blocks_the_plan_and_every_update_before_anything_changes() {
    let tmp = scratch();
    let engine = Engine::default();
    let plan = engine.plan(request(tmp.path())).unwrap();
    space::FREE.set(Some(1_000_000_000));
    let blocked = engine.plan(request(tmp.path())).unwrap();
    assert!(!blocked.can_execute);
    assert!(blocked.unsupported_options.is_empty(), "named by its own field");
    assert_eq!(blocked.space.unwrap().level, space::Level::Short);
    // The drive filled up between the plan and Start.
    #[cfg(target_os = "linux")]
    assert!(engine
        .start(&plan.id, true)
        .unwrap_err()
        .contains("Not enough free space"));
    lock(&engine.inner).repair = Some(plan);
    assert!(engine
        .update(false, true, UpdateScope::Comfy)
        .unwrap_err()
        .contains("Not enough free space"));
    space::FREE.set(None);
    assert_ne!(lock(&engine.inner).status.state, "running");
    assert!(!tmp.path().join("new").exists());
}

/// Real downloads into a scratch folder: DEAS's own Git and FFmpeg for Windows.
/// `DEAS_TOOLS_DIR` keeps them for a look.
#[tokio::test]
#[ignore = "downloads the pinned MinGit and FFmpeg archives (about 140 MB)"]
async fn real_pinned_tools_download_verify_and_unpack() {
    let tmp = scratch();
    let root = std::env::var_os("DEAS_TOOLS_DIR").map_or(tmp.path().into(), PathBuf::from);
    prepare_dirs(&root).unwrap();
    let inner = Arc::new(Mutex::new(Inner::default()));
    let cancel = Arc::new(AtomicBool::new(false));
    for tool in [&crate::managed_tools::GIT, &crate::managed_tools::FFMPEG] {
        let program = fetch_tool(tool, &root, &inner, &cancel).await.unwrap();
        println!("{}: {}", tool.version, program.display());
    }
    assert!(root.join("runtime/git/cmd/git.exe").is_file());
    assert!(root.join("runtime/ffmpeg/ffmpeg.exe").is_file());
    #[cfg(windows)]
    {
        let git = crate::managed_tools::managed("git", &root).unwrap();
        let version = run(&git, &["ls-remote", NODEPACK, "main"], &root, &root, &inner, &cancel)
            .await
            .unwrap();
        assert!(version.contains("refs/heads/main"), "{version}");
    }
}

/// Real CPU install, stopped while it installs packages, continued by a new Engine (= the next
/// start), then moved to a chosen node-pack commit and one ComfyUI version back.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
#[ignore = "downloads CPU Torch, ComfyUI and the node pack; no GPU"]
async fn real_cpu_install_continues_after_a_stop_and_follows_a_chosen_node_pack() {
    let tmp = scratch();
    async fn settled(engine: &Engine) -> Status {
        loop {
            let status = lock(&engine.inner).status.clone();
            if status.state != "running" {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let mut wanted = request(tmp.path());
    wanted.features = vec!["director".into()];
    let engine = Engine::default();
    let plan = engine.plan(wanted).unwrap();
    engine.start(&plan.id, true).unwrap();
    let root = Path::new(&plan.request.storage_path);
    loop {
        let status = lock(&engine.inner).status.clone();
        assert_eq!(status.state, "running", "{status:?}");
        if status.step_id.as_deref() == Some("requirements") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(3)).await;
    lock(&engine.inner).cancel.store(true, Ordering::SeqCst);
    assert_eq!(settled(&engine).await.state, "cancelled");
    let (old, last) = progress::unfinished(root).unwrap();
    println!("stopped: {last:?}");
    assert_eq!(last.step, "requirements");

    let engine = Engine::default();
    let resumed = engine
        .plan_for(old.request, Some(Unfinished::Resume))
        .unwrap();
    engine.start(&resumed.id, true).unwrap();
    let mut seen = Vec::new();
    let status = loop {
        let status = lock(&engine.inner).status.clone();
        for line in &status.logs {
            if line.starts_with("Kept ") && !seen.contains(line) {
                seen.push(line.clone());
            }
        }
        if status.state != "running" {
            break status;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(status.state, "succeeded", "{status:?}");
    println!("kept: {seen:?}");
    assert!(seen.iter().any(|l| l.contains("uv")) && seen.iter().any(|l| l.contains("comfy")));
    assert!(progress::read(root).is_none());
    let info = engine.info();
    let before = info.nodepack.unwrap();
    assert_eq!(before.reference, "main");

    // A name that does not exist stops before anything changes.
    engine
        .update_to(false, true, UpdateScope::Comfy, Some("no-such-version"), false)
        .unwrap();
    let status = settled(&engine).await;
    assert_eq!(status.state, "failed");
    assert!(status.error.unwrap().contains("no branch or tag"));
    assert_eq!(engine.info().nodepack.unwrap().reference, "main");
    let chosen = before.revision.clone();
    engine
        .update_to(false, true, UpdateScope::Comfy, Some(&chosen), false)
        .unwrap();
    let status = settled(&engine).await;
    assert_eq!(status.state, "succeeded", "{status:?}");
    let after = engine.info().nodepack.unwrap();
    assert_eq!((after.reference, after.revision), (chosen.clone(), chosen));
    println!("size: {:?}", std::process::Command::new("du").args(["-sc", "--block-size=1M"]).arg(root).output());
}

#[test]
fn a_fixed_comfyui_version_stays_until_the_user_lets_go_of_it() {
    for fixed in ["v0.48.0", "0.48.0", "fdeffc2", "908b255a5c7f421e908b255a5c7f421e908b255a"] {
        assert!(is_fixed_ref(fixed), "{fixed}");
    }
    for moving in ["master", "main", "release/0.48", "v0.48.x", "v1", "feed"] {
        assert!(!is_fixed_ref(moving), "{moving}");
    }
    let tmp = scratch();
    let engine = Engine::default();
    let mut typed = request(tmp.path());
    typed.comfy_ref = "v0.48.0".into();
    let mut plan = engine.plan(typed).unwrap();
    plan.space = None;
    let root = Path::new(&plan.request.storage_path);
    std::fs::create_dir_all(root).unwrap();
    let path = root.join("deas-plan.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&plan).unwrap()).unwrap();
    let mut updated = plan.clone();
    // Only the way to the latest version is recorded, never another fixed one.
    updated.request.comfy_ref = "v0.50.0".into();
    assert!(persist_updated_plan(&updated).is_err());
    updated.request.comfy_ref = COMFY_REF.into();
    persist_updated_plan(&updated).unwrap();
    let stored: Plan = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(stored.request.comfy_ref, "master");

    lock(&engine.inner).repair = Some(plan);
    assert_eq!(engine.info().comfy_pin.as_deref(), Some("v0.48.0"));
    for (reinstall, scope) in [
        (false, UpdateScope::Torch),
        (false, UpdateScope::Previous),
        (true, UpdateScope::Comfy),
    ] {
        assert!(engine
            .update_to(reinstall, true, scope, None, true)
            .unwrap_err()
            .contains("ComfyUI update"));
    }
}
