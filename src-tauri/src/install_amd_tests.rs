// Include inside install.rs's existing #[cfg(test)] mod tests.
#[test]
fn constraint_lines_keep_amd_pins_exact_and_append_pytorch_family() {
    let hw = torch_profile::parse("GPU-t, NVIDIA GeForce 32 GB test GPU, 615.1, 12.0, 8192")
        .unwrap()
        .hardware();
    let nvidia = torch_profile::select_for(&hw, false).unwrap();
    assert_eq!(
        constraint_lines(&nvidia),
        [
            "torch==2.15.0+cu134",
            "torchvision==0.29.2+cu134",
            "torchaudio==2.11.1+cu134"
        ]
    );
    let nvidia_arm64 = torch_profile::select_for(&hw, true).unwrap();
    assert_eq!(
        constraint_lines(&nvidia_arm64),
        [
            "torch==2.15.0+cu135",
            "torchvision==0.29.2+cu135",
            "torchaudio==2.11.1+cu135"
        ]
    );
    let amd = torch_profile::amd("gfx1100");
    assert_eq!(
        constraint_lines(&amd),
        [
            "torch[device-gfx1100]==2.13.0+rocm10.0.0",
            "torchvision[device-gfx1100]==0.28.0+rocm10.0.0",
            "torchaudio==2.11.0.2+rocm10.0.0",
        ]
    );
}

#[test]
fn amd_profile_selects_vulkan_llama_wheel_family() {
    // abetlen publishes no ROCm/HIP wheels; Vulkan runs on the Radeon through the driver.
    let args = llama_wheel_args_for(
        "llama-cpp-python>=0.3.26\n",
        &torch_profile::amd("gfx1100"),
        cfg!(windows),
        false,
    );
    assert!(args.windows(2).any(|w| w
        == [
            "--index",
            "https://abetlen.github.io/llama-cpp-python/whl/vulkan"
        ]));
    assert_eq!(args.last().unwrap(), "llama-cpp-python==0.3.38");
    // Windows AMD gets the same Vulkan family. B-10's Windows-driver-proven evidence was for
    // 0.3.36; 0.3.38 passed the 2026-12-14 dissection gate (0 zmm references, win_amd64) — RDNA
    // re-acceptance rides the open B-10/B-13c hardware sessions.
    let amd = torch_profile::amd("gfx1101");
    assert_eq!(llama_family(&amd, true), "vulkan");
    assert_eq!(llama_family(&amd, false), "vulkan");
}

#[test]
fn installed_amd_environments_can_be_reopened_and_launched() {
    // Reopen (existing_plan) and launch (ApprovedBackend::validate) share this gate; an AMD
    // install that passed Verify used to fail with "Approved backend is not executable".
    assert!(executable_backend(&Backend::Amd));
    assert!(executable_backend(&Backend::Nvidia));
    assert!(executable_backend(&Backend::Cpu));
    assert!(!executable_backend(&Backend::Intel));
    for source in [include_str!("backend.rs"), include_str!("install.rs")] {
        assert!(!source.contains(concat!("Backend::Cpu | Backend::", "Nvidia)")));
    }
}

#[test]
fn windows_amd_keeps_every_non_nvidia_gate_closed() {
    let plan = Plan {
        interrupted: None,
        unfinished: None,
        space: None,
        id: "test".into(),
        gguf_ref: None,
        preview_ref: None,
        reopen_id: None,
        repair: None,
        request: Request {
            storage_path: "/nonexistent-deas-amd-plan".into(),
            backend: Backend::Amd,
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
        torch: Some(torch_profile::amd("gfx1101")),
    };
    // No Triton: none expected, none installed (AMD's Windows Torch declares no Triton).
    assert!(!triton_expected_on(&plan, true));
    assert_eq!(triton_package(&plan, true), None);
    // ROCm pins stay exact; pytorch.org can never replace them.
    assert_eq!(
        constraint_lines(plan.torch.as_ref().unwrap())[0],
        "torch[device-gfx1101]==2.13.0+rocm10.0.0"
    );
    assert!(torch_target(&plan).unwrap().is_none());
    // RTX Video (NVIDIA NGX) stays refused at admission on AMD plans.
    let rtx = serde_json::json!({"videoPost": {"rtx": {"scale": 2}}});
    assert!(
        crate::jobs_video_post::validate_rtx_hardware(&rtx, Some(&plan.request.backend)).is_err()
    );
    // Attention extensions stay refused for every backend, AMD included.
    let tmp = scratch();
    let mut amd_request = request(tmp.path());
    amd_request.backend = Backend::Amd;
    amd_request.options.sage = true;
    amd_request.options.flash = true;
    let planned = Engine::default().plan(amd_request).unwrap();
    assert!(planned.unsupported_options.iter().any(|o| o == "sage"));
    assert!(planned.unsupported_options.iter().any(|o| o == "flash"));
    assert!(!planned.can_execute);
}

#[test]
fn amd_torch_target_never_swaps_the_rocm_profile_for_cpu() {
    // torch_target() probes only when current.cuda is set; an AMD plan has
    // cuda: None, which the older code path could have "upgraded" to CPU torch.
    let plan = Plan {
        interrupted: None,
        unfinished: None,
        space: None,
        id: "test".into(),
        gguf_ref: None,
        preview_ref: None,
        reopen_id: None,
        repair: None,
        request: Request {
            storage_path: "/nonexistent-deas-amd-plan".into(),
            backend: Backend::Amd,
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
        torch: Some(torch_profile::amd("gfx1100")),
    };
    assert!(torch_target(&plan).unwrap().is_none());
}

#[test]
fn starting_an_amd_environment_checks_the_radeon_never_nvidia_smi() {
    let gpu = |uuid: &str, gfx: &str, driver: &str| torch_profile::Gpu {
        vendor: "AMD".into(),
        name: "AMD fixture".into(),
        uuid: uuid.into(),
        driver_version: driver.into(),
        compute_capability: gfx.into(),
        memory_total_mib: 0,
    };
    let planned = gpu("AMD-1002:0001", "gfx1201", "1.0");
    let mut plan = Plan {
        interrupted: None,
        unfinished: None,
        space: None,
        id: "test".into(),
        gguf_ref: None,
        preview_ref: None,
        reopen_id: None,
        repair: None,
        request: Request {
            storage_path: "/nonexistent-deas-amd-start".into(),
            backend: Backend::Amd,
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
        hardware: Some(planned.hardware()),
        torch: Some(torch_profile::amd("gfx1201")),
    };
    let no_smi = || -> Result<Vec<torch_profile::Gpu>, String> {
        panic!("an AMD start must not run nvidia-smi")
    };
    assert_eq!(
        crate::backend::start_gpu_gate(&plan, no_smi, || Ok(planned.clone())),
        Ok(None)
    );
    let notice = crate::backend::start_gpu_gate(&plan, no_smi, || {
        Ok(gpu("AMD-1002:0001", "gfx1201", "2.0"))
    })
    .unwrap()
    .unwrap();
    assert!(notice.contains("AMD driver changed"));
    for swapped in [
        gpu("AMD-1002:0002", "gfx1201", "1.0"),
        gpu("AMD-1002:0001", "gfx1100", "1.0"),
    ] {
        let error = crate::backend::start_gpu_gate(&plan, no_smi, || Ok(swapped)).unwrap_err();
        assert!(error.starts_with("AMD_GPU:"), "{error}");
    }
    assert_eq!(
        crate::backend::start_gpu_gate(&plan, no_smi, || Err("AMD_DRIVER: fixture".into())),
        Err("AMD_DRIVER: fixture".into())
    );
    // NVIDIA plans still use nvidia-smi and never the AMD probe.
    plan.request.backend = Backend::Nvidia;
    let error = crate::backend::start_gpu_gate(
        &plan,
        || Ok(vec![]),
        || -> Result<torch_profile::Gpu, String> { panic!("an NVIDIA start must not probe AMD") },
    )
    .unwrap_err();
    assert!(error.starts_with("NVIDIA_GPU:"), "{error}");
    plan.hardware = None;
    plan.request.backend = Backend::Cpu;
    assert_eq!(
        crate::backend::start_gpu_gate(&plan, no_smi, || -> Result<torch_profile::Gpu, String> {
            panic!("cpu")
        }),
        Ok(None)
    );
}
