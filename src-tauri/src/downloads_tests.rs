use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
};
#[cfg(any(target_os = "linux", windows))]
fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}
fn request(stream: &mut TcpStream) -> String {
    let mut b = Vec::new();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    while !b.ends_with(b"\r\n\r\n") {
        let mut c = [0];
        stream.read_exact(&mut c).unwrap();
        b.push(c[0]);
        assert!(b.len() < 16384);
    }
    String::from_utf8(b).unwrap()
}
fn fixture(body: Vec<u8>) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let req = request(&mut stream);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(&body).unwrap();
        req
    });
    (url, task)
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_leftover_part_of_another_file_does_not_block_a_download() {
    let bytes = b"small file".to_vec();
    // The listed size can also be stale: `behind` lists the old, larger size, so only the
    // provider's 416 tells that the kept bytes belong to another file.
    for behind in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let body = bytes.clone();
        let (seen, asked) = std::sync::mpsc::channel();
        thread::spawn(move || {
            while let Ok((mut s, _)) = listener.accept() {
                let ranged = request(&mut s).to_lowercase().contains("range: bytes=");
                seen.send(ranged).unwrap();
                let _ = if ranged {
                    write!(s, "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                } else {
                    write!(
                        s,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .and_then(|()| s.write_all(&body))
                };
            }
        });
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let size = if behind { 100 } else { bytes.len() as u64 };
        let r = resource(&origin, Some(hash), Some(size));
        let e = engine(provider(origin), &r);
        let d = scratch();
        let leftover = d.path().join("deas-tiny.bin.partial");
        std::fs::write(&leftover, b"a much larger file with the same name").unwrap();
        let plan = e
            .plan(PlanRequest {
                provider_id: "fixture".into(),
                resources: vec![r],
                parent_path: d.path().to_str().unwrap().into(),
                folder_name: String::new(),
                authenticated: false,
            })
            .unwrap();
        e.start(plan.id, true, &AuthState::default()).unwrap();
        let status = finished(&e);
        assert!(!leftover.exists());
        if behind {
            // The listing is wrong, and that is what the message says; it never sticks at 416.
            assert_eq!(status.error.as_deref(), Some("Download size mismatch"));
            assert_eq!(asked.try_iter().collect::<Vec<_>>(), [true, false]);
        } else {
            assert_eq!(status.state, "succeeded", "{:?}", status.error);
            assert_eq!(status.bytes_placed, bytes.len() as u64);
            assert_eq!(std::fs::read(d.path().join("tiny.bin")).unwrap(), bytes);
        }
    }
}
fn provider(origin: String) -> Provider {
    Provider {
        id: "fixture".into(),
        kind: "http".into(),
        label: "Fixture".into(),
        origin,
        scopes: vec!["index".into()],
        anonymous_notice: "Fixture only".into(),
    }
}
#[cfg(any(target_os = "linux", windows))]
fn resource(origin: &str, hash: Option<String>, size: Option<u64>) -> Resource {
    Resource {
        id: "fixture-file".into(),
        label: "Tiny file".into(),
        kind: "file".into(),
        url: Some(format!("{origin}/tiny.bin")),
        size,
        sha256: hash,
        downloadable: true,
        locator: Some("tiny.bin".into()),
        license: Some("fixture license".into()),
        preview: None,
        category: None,
        auth: false,
        nsfw: false,
        base: None,
        published_at: None,
        version: None,
        variant: None,
        model: None,
    }
}
#[cfg(any(target_os = "linux", windows))]
fn engine(p: Provider, r: &Resource) -> DownloadEngine {
    let e = DownloadEngine::default();
    let mut i = e.inner.lock().unwrap();
    i.catalog = Ok(Catalog {
        version: 1,
        providers: vec![p.clone()],
        entries: vec![],
    });
    i.known
        .insert((p.id, r.id.clone()), (r.clone(), "tiny.bin".into()));
    drop(i);
    e
}
#[cfg(any(target_os = "linux", windows))]
fn prepare(e: &DownloadEngine, r: Resource, d: &tempfile::TempDir) -> DownloadPlan {
    e.plan(PlanRequest {
        provider_id: "fixture".into(),
        resources: vec![r],
        parent_path: d.path().to_str().unwrap().into(),
        folder_name: "stage".into(),
        authenticated: false,
    })
    .unwrap()
}
#[cfg(any(target_os = "linux", windows))]
fn finished(e: &DownloadEngine) -> DownloadStatus {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let s = e.status().unwrap();
        if s.state != "running" {
            return s;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(20));
    }
}
#[cfg(not(any(target_os = "linux", windows)))]
#[test]
fn unsupported_platform_anchor_fails_closed() {
    assert!(fs::Anchor::open(std::path::Path::new(".")).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn shared_parent_rejected_before_staging_write() {
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o720, 0o702, 0o777, 0o1777] {
        let d = scratch();
        let anchor = fs::Anchor::open(d.path()).unwrap();
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        assert!(
            anchor.create("stage").is_err(),
            "accepted parent mode {mode:o}"
        );
        assert!(!d.path().join("stage").exists());
    }
}

#[test]
fn strict_catalog_and_extension() {
    let e = DownloadEngine::default();
    let c = e.catalog().unwrap();
    assert_eq!(c.providers.len(), 5);
    assert_eq!(
        serde_json::to_value(&c).unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        20 + 39
    );
    // ACE Music V1 Flash: Comfy-Org's all-in-one checkpoint lands in checkpoints/, where ComfyUI loads it (M-03).
    let ace = c
        .entries
        .iter()
        .find(|e| e.id == "comfy-org-ace-music-v1-flash")
        .unwrap();
    assert_eq!(
        (
            ace.locator.as_str(),
            ace.target.as_str(),
            ace.base.as_deref()
        ),
        (
            "models:Comfy-Org/ACE-Music-V1-Flash",
            "checkpoints",
            Some("ACE Music V1 Flash")
        )
    );
    // RelayVSR: one repository, its models and Flash decoders land in their own folders.
    for (id, target) in [
        ("comfy-org-relayvsr-models", "diffusion_models"),
        ("comfy-org-relayvsr-vae", "vae"),
    ] {
        let entry = c.entries.iter().find(|e| e.id == id).unwrap();
        assert_eq!(
            (entry.locator.as_str(), entry.target.as_str()),
            ("models:Comfy-Org/RelayVSR", target)
        );
    }
    // The H3 companion VAE download opens this repository entry filtered to its VAE files.
    let h3 = c
        .entries
        .iter()
        .find(|e| e.id == "comfy-org-minimax-h3")
        .unwrap();
    assert_eq!(
        (h3.provider_id.as_str(), h3.locator.as_str()),
        ("huggingface", "models:Comfy-Org/MiniMax-H3")
    );
    // The H3-Image companion downloads open this repository entry (VAE + encoder files);
    // the PE-enhancer file in the repo never rides the family's recommendations.
    let h3i = c
        .entries
        .iter()
        .find(|e| e.id == "comfy-org-minimax-h3-image")
        .unwrap();
    assert_eq!(
        (
            h3i.provider_id.as_str(),
            h3i.locator.as_str(),
            h3i.target.as_str(),
            h3i.base.as_deref(),
            h3i.media.as_deref()
        ),
        (
            "huggingface",
            "models:Comfy-Org/MiniMax-H3-Image",
            "vae",
            Some("MiniMax H3 Image"),
            Some("image")
        )
    );
    assert_eq!(
        h3i.license.as_deref(),
        Some("MiniMax H3 Image Community License Agreement")
    );
    let dials = c
        .entries
        .iter()
        .find(|e| e.id == "matlowai-h3-dials")
        .unwrap();
    assert_eq!(dials.provider_id, "huggingface");
    assert_eq!(dials.locator, "models:MATLOWAI/H3-Dials");
    assert_eq!(dials.target, "dials");
    let bundled = c
        .entries
        .iter()
        .filter(|e| e.id.starts_with("civitai-") && !e.id.starts_with("civitai-creator"))
        .collect::<Vec<_>>();
    assert_eq!(bundled.len(), 39);
    assert!(bundled.iter().any(|e| e.auth) && bundled.iter().any(|e| e.media.is_some()));
    assert!(bundled.iter().any(|e| e.nsfw) && bundled.iter().any(|e| !e.nsfw));
    assert!(bundled.iter().all(|e| e.base.is_some()));
    // Every CivitAI model the creator lists is in the bundle: the MOSS family must be present
    // because an image family with its own loader is exactly what a stale catalog drops.
    assert!(bundled
        .iter()
        .any(|e| e.base.as_deref() == Some("MOSS Image")));
    assert!(bundled
        .iter()
        .filter(|e| e.base.as_deref() == Some("MOSS Image"))
        .all(|e| e.target == "diffusion_models" || e.target == "loras"));
    assert!(bundled.iter().all(|e| e.scope == "model"
        && matches!(
            e.target.as_str(),
            "checkpoints" | "diffusion_models" | "loras" | "workflows"
        )));
    assert!(bundled.iter().filter(|e| e.preview.is_some()).count() >= 10);
    for field in ["command='sh'", "token='secret'", "hook='evil'"] {
        assert!(Catalog::parse(&format!("version=1\nproviders=[]\n{field}")).is_err());
    }
    let extra = "version=1\n[[providers]]\nid='custom'\nkind='http'\nlabel='Files'\norigin='https://files.example.org'\nscopes=['index']\nanonymousNotice='Anonymous only'";
    assert_eq!(e.import(extra.into()).unwrap().providers.len(), 6);
    assert!(e.import(extra.into()).is_err());
    assert_eq!(e.catalog().unwrap().providers.len(), 6);
}
#[test]
fn catalog_entry_extension_references_existing_provider() {
    let e = DownloadEngine::default();
    let text = "version=1\nproviders=[]\n[[entries]]\nid='another-repo'\nlabel='Another repo'\nproviderId='github'\nscope='repo'\nlocator='alice/tiny'\nkind='repo'\ntarget='tiny-files'";
    {
        let mut i = e.inner.lock().unwrap();
        i.known_order
            .push_back(("github".into(), "seen-before".into()));
    }
    let c = e.import(text.into()).unwrap();
    assert!(e.inner.lock().unwrap().known_order.is_empty());
    assert_eq!(c.entries.last().unwrap().id, "another-repo");
    assert!(e.import(text.into()).is_err());
}
#[tokio::test]
async fn direct_json_file_and_index_bounds() {
    let p = provider("https://files.example.org".into());
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "index".into(),
        locator: "direct:https://files.example.org/workflow.json".into(),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    let page = providers::list(&p, &r, None, None).await.unwrap();
    assert_eq!(page.resources[0].locator.as_deref(), Some("workflow.json"));
    assert!(page.resources[0].downloadable);
    let (origin, server) = fixture(b"not JSON".to_vec());
    let p = provider(origin.clone());
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "index".into(),
        locator: format!("{origin}/index.json"),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    assert!(providers::list(&p, &r, None, None).await.is_err());
    server.join().unwrap();
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn parent_identity_change_and_existing_target_block_start() {
    let d = scratch();
    let parent = d.path().join("parent");
    std::fs::create_dir(&parent).unwrap();
    let r = resource("https://files.example.org", None, None);
    let e = engine(provider("https://files.example.org".into()), &r);
    let req = PlanRequest {
        provider_id: "fixture".into(),
        resources: vec![r],
        parent_path: parent.to_str().unwrap().into(),
        folder_name: "stage".into(),
        authenticated: false,
    };
    let p = e.plan(req).unwrap();
    std::fs::rename(&parent, d.path().join("old")).unwrap();
    std::fs::create_dir(&parent).unwrap();
    assert!(e.start(p.id, true, &AuthState::default()).is_err());
    assert!(!parent.join("stage").exists());
}
#[test]
fn url_path_metadata_and_auth_safety() {
    for s in ["../x", "x/y", "x\\y", "..", "CON", "x.", "x:"] {
        assert!(safe_name(s).is_err());
    }
    for s in [
        "https://evil.example/x?token=s",
        "https://user:pass@evil.example/x",
        "https://@evil.example/x",
        "http://example.org/x",
        "https://192.168.1.1/x",
    ] {
        assert!(validate_url(s, false, false).is_err());
    }
    for ip in [
        "127.0.0.1",
        "10.1.1.1",
        "169.254.1.1",
        "100.64.1.1",
        "::1",
        "fc00::1",
        "::ffff:127.0.0.1",
    ] {
        assert!(!public_ip(ip.parse().unwrap()));
    }
    assert!(public_ip("1.1.1.1".parse().unwrap()));
    // Real CivitAI version downloads select one file of the version with ?fileId=<n>.
    let mut civitai = provider("https://civitai.com".into());
    civitai.kind = "civitai".into();
    for ok in [
        "https://civitai.com/api/download/models/2953474?fileId=2833009",
        "https://civitai.com/api/download/models/34?type=Model&format=SafeTensor",
    ] {
        assert!(source_url(&civitai, ok).is_ok(), "{ok}");
    }
    for bad in [
        "https://civitai.com/api/download/models/34?token=secret",
        "https://civitai.com/api/download/models/34?fileId=1/2",
    ] {
        assert!(source_url(&civitai, bad).is_err(), "{bad}");
    }
    let p = provider("https://files.example.org".into());
    let auth = AuthState::default();
    assert!(credential(&auth, &p, true).is_err());
    assert!(credential(&auth, &p, false).unwrap().is_none());
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn immutable_plan_rejects_frontend_forgery() {
    let d = scratch();
    let r = resource("https://files.example.org", None, Some(3));
    let e = engine(provider("https://files.example.org".into()), &r);
    let plan = prepare(&e, r.clone(), &d);
    assert!(!d.path().join("stage").exists());
    assert_eq!(plan.total_known_bytes, 3);
    let mut forged = r.clone();
    forged.size = Some(1);
    assert!(e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![forged],
            parent_path: d.path().to_str().unwrap().into(),
            folder_name: "bad".into(),
            authenticated: false
        })
        .is_err());
    assert!(e.start(plan.id, false, &AuthState::default()).is_err());
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn real_stream_digest_bytes_and_status() {
    let bytes = b"real tiny fixture bytes\n".to_vec();
    let (origin, server) = fixture(bytes.clone());
    let r = resource(
        &origin,
        Some(format!("{:x}", Sha256::digest(&bytes))),
        Some(bytes.len() as u64),
    );
    let e = engine(provider(origin), &r);
    let d = scratch();
    let plan = prepare(&e, r, &d);
    let initial = e
        .start(plan.id.clone(), true, &AuthState::default())
        .unwrap();
    assert_eq!(initial.state, "running");
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(status.completed, 1);
    assert_eq!(status.total, 1);
    assert_eq!(status.bytes_downloaded, bytes.len() as u64);
    assert_eq!(
        std::fs::read(d.path().join("stage/tiny.bin")).unwrap(),
        bytes
    );
    assert_eq!(
        std::fs::read_dir(d.path().join("stage")).unwrap().count(),
        2
    );
    let manifest: serde_json::Value = serde_json::from_slice(
        &std::fs::read(d.path().join("stage/deas-download-manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        manifest["plan"]["resources"][0]["license"],
        "fixture license"
    );
    assert!(manifest["plan"]["resources"][0]["sha256"].is_string());
    assert!(!server
        .join()
        .unwrap()
        .to_lowercase()
        .contains("authorization:"));
    assert!(e.start(plan.id, true, &AuthState::default()).is_err());
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn corrupt_digest_or_size_never_publishes() {
    for (hash, size) in [(Some("0".repeat(64)), Some(3)), (None, Some(4))] {
        let (origin, server) = fixture(b"abc".to_vec());
        let r = resource(&origin, hash, size);
        let e = engine(provider(origin), &r);
        let d = scratch();
        let p = prepare(&e, r, &d);
        e.start(p.id, true, &AuthState::default()).unwrap();
        assert_eq!(finished(&e).state, "failed");
        // Nothing was published and no partial survives; only the folder marker remains.
        let mut left: Vec<_> = std::fs::read_dir(d.path().join("stage"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.retain(|name| name != "deas-download-job.json");
        assert_eq!(left.len(), 0, "{left:?}");
        server.join().unwrap();
    }
}
#[tokio::test]
async fn foreign_redirect_strips_credential() {
    let (dest, server) = fixture(b"abc".to_vec());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let redirect = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        write!(s,"HTTP/1.1 302 Found\r\nLocation: {dest}/tiny.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        req
    });
    let p = provider(origin.clone());
    let mut response = fetch(
        &client_for(false, None).unwrap(),
        &p,
        reqwest::Method::GET,
        &format!("{origin}/tiny.bin"),
        Some(HeaderValue::from_static("Bearer fixture-secret")),
        &AtomicBool::new(false),
        None,
    )
    .await
    .unwrap();
    assert_eq!(response.chunk().await.unwrap().unwrap().as_ref(), b"abc");
    assert!(redirect
        .join()
        .unwrap()
        .to_lowercase()
        .contains("authorization: bearer fixture-secret"));
    assert!(!server
        .join()
        .unwrap()
        .to_lowercase()
        .contains("authorization:"));
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn cancellation_interrupts_stalled_stream_and_keeps_the_partial_for_resume() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let task = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        request(&mut s);
        s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc")
            .unwrap();
        tx.send(()).unwrap();
        thread::sleep(Duration::from_millis(700));
    });
    let r = resource(&origin, None, None);
    let e = engine(provider(origin), &r);
    let d = scratch();
    let p = prepare(&e, r, &d);
    e.start(p.id, true, &AuthState::default()).unwrap();
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
    e.cancel().unwrap();
    assert_eq!(finished(&e).state, "cancelled");
    // Cancelling keeps what arrived so the next run can resume it; the folder marker
    // proving the leaf belongs to this job stays beside the partial.
    let kept: Vec<_> = std::fs::read_dir(d.path().join("stage"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(kept
        .iter()
        .any(|n| n.starts_with("deas-") && n.ends_with(".partial")));
    assert!(kept.iter().any(|n| n == "deas-download-job.json"));
    task.join().unwrap();
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn empty_folder_creates_only_the_absent_destination_leaf_after_confirmation() {
    let bytes = b"latent fixture".to_vec();
    let (origin, server) = fixture(bytes.clone());
    let r = resource(
        &origin,
        Some(format!("{:x}", Sha256::digest(&bytes))),
        Some(bytes.len() as u64),
    );
    let e = engine(provider(origin), &r);
    let d = scratch();
    let target = d.path().join("latent_upscale_models");
    let p = e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![r],
            parent_path: target.to_str().unwrap().into(),
            folder_name: String::new(),
            authenticated: false,
        })
        .unwrap();
    assert_eq!(p.target, target.to_str().unwrap());
    assert!(!target.exists());
    assert!(e.start(p.id.clone(), false, &AuthState::default()).is_err());
    assert!(!target.exists());
    e.start(p.id, true, &AuthState::default()).unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    server.join().unwrap();
    assert_eq!(std::fs::read(target.join("tiny.bin")).unwrap(), bytes);
    assert!(!d.path().join("tiny.bin").exists());
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn absent_destination_leaf_rejects_unsafe_paths_and_start_collisions() {
    let d = scratch();
    let r = resource("https://files.example.org", None, Some(3));
    let e = engine(provider("https://files.example.org".into()), &r);
    let request = |path: &std::path::Path, folder: &str| PlanRequest {
        provider_id: "fixture".into(),
        resources: vec![r.clone()],
        parent_path: path.to_str().unwrap().into(),
        folder_name: folder.into(),
        authenticated: false,
    };
    for path in ["missing/latent_upscale_models", "CON", "bad.", "bad:"] {
        assert!(e.plan(request(&d.path().join(path), "")).is_err(), "{path}");
    }
    assert!(e
        .plan(request(&d.path().join("latent_upscale_models"), "nested"))
        .is_err());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    let file = d.path().join("file");
    std::fs::write(&file, b"keep").unwrap();
    for path in [&file, &file.join("latent_upscale_models")] {
        assert!(e.plan(request(path, "")).is_err());
    }
    for directory in [false, true] {
        let target = d
            .path()
            .join(if directory { "directory" } else { "collision" });
        let p = e.plan(request(&target, "")).unwrap();
        if directory {
            std::fs::create_dir(&target).unwrap();
            std::fs::write(target.join("tiny.bin"), b"keep").unwrap();
        } else {
            std::fs::write(&target, b"keep").unwrap();
        }
        assert!(e.start(p.id, true, &AuthState::default()).is_err());
        let existing = if directory {
            target.join("tiny.bin")
        } else {
            target
        };
        assert_eq!(std::fs::read(existing).unwrap(), b"keep");
    }
    let parent = d.path().join("models");
    std::fs::create_dir(&parent).unwrap();
    let p = e
        .plan(request(&parent.join("latent_upscale_models"), ""))
        .unwrap();
    std::fs::rename(&parent, d.path().join("old models")).unwrap();
    std::fs::create_dir(&parent).unwrap();
    assert!(e.start(p.id, true, &AuthState::default()).is_err());
    assert!(!parent.join("latent_upscale_models").exists());
    assert!(!d.path().join("old models/latent_upscale_models").exists());
}
#[cfg(target_os = "linux")]
#[test]
fn absent_destination_leaf_rejects_symlinks_before_plan_and_start() {
    use std::os::unix::fs::symlink;
    let d = scratch();
    let outside = scratch();
    let r = resource("https://files.example.org", None, Some(3));
    let e = engine(provider("https://files.example.org".into()), &r);
    let target = d.path().join("latent_upscale_models");
    let request = PlanRequest {
        provider_id: "fixture".into(),
        resources: vec![r],
        parent_path: target.to_str().unwrap().into(),
        folder_name: String::new(),
        authenticated: false,
    };
    for destination in [outside.path().to_owned(), outside.path().join("missing")] {
        symlink(&destination, &target).unwrap();
        assert!(e.plan(request.clone()).is_err());
        std::fs::remove_file(&target).unwrap();
        let p = e.plan(request.clone()).unwrap();
        symlink(&destination, &target).unwrap();
        assert!(e.start(p.id, true, &AuthState::default()).is_err());
        assert_eq!(std::fs::read_link(&target).unwrap(), destination);
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
        std::fs::remove_file(&target).unwrap();
    }
    symlink(outside.path(), d.path().join("linked models")).unwrap();
    assert!(e
        .plan(PlanRequest {
            parent_path: d
                .path()
                .join("linked models/latent_upscale_models")
                .to_str()
                .unwrap()
                .into(),
            ..request
        })
        .is_err());
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn empty_folder_stages_into_existing_parent_without_manifest_or_clobber() {
    let (origin, server) = fixture(b"abc".to_vec());
    let r = resource(&origin, None, Some(3));
    let e = engine(provider(origin.clone()), &r);
    let d = scratch();
    let request = PlanRequest {
        provider_id: "fixture".into(),
        resources: vec![r.clone()],
        parent_path: d.path().to_str().unwrap().into(),
        folder_name: String::new(),
        authenticated: false,
    };
    let p = e.plan(request.clone()).unwrap();
    assert_eq!(p.target, d.path().to_str().unwrap());
    // Planned before the file is there, started after.
    let late = engine(provider(origin.clone()), &r);
    let late_plan = late.plan(request.clone()).unwrap();
    e.start(p.id, true, &AuthState::default()).unwrap();
    assert_eq!(finished(&e).state, "succeeded");
    server.join().unwrap();
    assert_eq!(std::fs::read(d.path().join("tiny.bin")).unwrap(), b"abc");
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    // A second run into the same folder must not replace the existing file.
    let e2 = engine(provider(origin), &r);
    let refused = e2.plan(request).unwrap();
    assert!(!refused.can_execute && refused.skipped == ["tiny.bin"]);
    late.start(late_plan.id, true, &AuthState::default())
        .unwrap();
    assert_eq!(finished(&late).state, "failed");
    assert_eq!(std::fs::read(d.path().join("tiny.bin")).unwrap(), b"abc");
}
#[cfg(target_os = "linux")]
#[test]
fn anchored_writes_refuse_symlinks_and_overwrites() {
    use std::os::unix::fs::symlink;
    let d = scratch();
    let outside = scratch();
    symlink(outside.path(), d.path().join("link")).unwrap();
    assert!(fs::Anchor::open(&d.path().join("link")).is_err());
    let a = fs::Anchor::open(d.path()).unwrap();
    let sub = a.create("stage").unwrap();
    assert!(a.create("stage").is_err());
    let mut f = sub.partial("part").unwrap();
    f.write_all(b"real").unwrap();
    sub.publish("part", "file").unwrap();
    let mut f = sub.partial("next").unwrap();
    f.write_all(b"bad").unwrap();
    assert!(sub.publish("next", "file").is_err());
    assert_eq!(std::fs::read(d.path().join("stage/file")).unwrap(), b"real");
}
#[tokio::test]
async fn official_adapter_shapes_use_real_fixture_transport() {
    let cases = vec![
        (
            "huggingface",
            "user",
            "datasets:alice",
            serde_json::json!([{"id":"alice/tiny"}]),
            "/api/datasets?author=alice&limit=50",
            false,
        ),
        (
            "huggingface",
            "repo",
            "datasets:alice/tiny",
            serde_json::json!([
                {"type":"file","path":".gitattributes","size":100},
                {"type":"file","path":"sub/.metadata","size":100},
                {"type":"file","path":"sub/tiny.bin","size":3,"lfs":{"oid":"0".repeat(64),"size":3}}
            ]),
            "/api/datasets/alice/tiny/tree/main?recursive=true&limit=50",
            true,
        ),
        (
            "huggingface",
            "repo",
            "models:alice/upscaler",
            serde_json::json!([
                {"type":"file","path":".gitattributes","size":100},
                {"type":"file","path":"weights/upscaler.safetensors","size":3,"lfs":{"oid":"0".repeat(64),"size":3}}
            ]),
            "/api/models/alice/upscaler/tree/main?recursive=true&limit=50",
            true,
        ),
        (
            "github",
            "user",
            "alice",
            serde_json::json!([{"full_name":"alice/tiny","license":{"spdx_id":"MIT"}}]),
            "/users/alice/repos?per_page=50&page=1",
            false,
        ),
        (
            "civitai",
            "model",
            "12",
            serde_json::json!({"id":12,"modelVersions":[{"id":34,"name":"fp8 v2","files":[{"id":56,"name":"tiny.safetensors","downloadUrl":"https://civitai.com/api/download/models/34?fileId=56","hashes":{"SHA256":"0".repeat(64)},"sizeKB":14188263.9375,"metadata":{"format":"SafeTensor","size":"pruned","fp":"fp8"}}]}]}),
            "/api/v1/models/12",
            true,
        ),
        (
            "civitai",
            "user",
            "alice",
            serde_json::json!({"items":[{"id":12,"name":"Tiny model","modelVersions":[{"id":34,"files":[{"id":56,"name":"tiny.safetensors","downloadUrl":"https://civitai.com/api/download/models/34","hashes":{"SHA256":"0".repeat(64)}}]}]}],"metadata":{}}),
            "/api/v1/models?username=alice&sort=Newest&limit=25&page=1&nsfw=false",
            true,
        ),
        (
            "civitai",
            "search",
            "dark lora",
            serde_json::json!({"items":[{"id":12,"name":"Dark","type":"LORA","nsfw":true,"modelVersions":[{"id":34,"name":"v1","availability":"EarlyAccess","baseModel":"LTXV 2.3","publishedAt":"2026-01-02T00:00:00Z","images":[{"type":"video","url":"https://image.civitai.com/x/original=true/0.mp4"},{"type":"image","url":"https://image.civitai.com/x/original=true/1.jpeg"}],"files":[]}]}],"metadata":{}}),
            "/api/v1/models?query=dark+lora&limit=25&sort=Newest&nsfw=false",
            false,
        ),
    ];
    for (kind, scope, locator, body, expected, downloadable) in cases {
        let (origin, server) = fixture(serde_json::to_vec(&body).unwrap());
        let mut p = provider(origin);
        p.kind = kind.into();
        let r = BrowseRequest {
            provider_id: p.id.clone(),
            scope: scope.into(),
            locator: locator.into(),
            cursor: None,
            authenticated: false,
            nsfw: false,
        };
        let page = providers::list(&p, &r, None, None).await.unwrap();
        assert_eq!(page.resources.len(), 1);
        assert_eq!(page.resources[0].downloadable, downloadable);
        assert!(server
            .join()
            .unwrap()
            .starts_with(&format!("GET {expected} HTTP/1.1")));
        if kind == "civitai" && scope == "search" {
            assert_eq!(page.resources[0].locator.as_deref(), Some("12"));
            assert_eq!(page.resources[0].category.as_deref(), Some("loras"));
            assert_eq!(
                page.resources[0].preview.as_deref(),
                Some("https://image.civitai.com/x/width=450/1.jpeg")
            );
            assert_eq!(page.resources[0].label, "Dark · v1");
            assert!(page.resources[0].auth && page.resources[0].nsfw);
            assert_eq!(page.resources[0].base.as_deref(), Some("LTX 2.3"));
            assert_eq!(
                page.resources[0].published_at.as_deref(),
                Some("2026-01-02T00:00:00Z")
            );
        } else if kind == "civitai" {
            assert!(page.resources[0].size.is_none());
            assert_eq!(
                page.resources[0].version.as_deref(),
                (scope == "model").then_some("fp8 v2")
            );
            assert_eq!(
                page.resources[0].model.as_deref(),
                (scope == "user").then_some("Tiny model")
            );
            if scope == "model" {
                assert_eq!(
                    page.resources[0].variant.as_deref(),
                    Some("fp8 · pruned · SafeTensor · ≈13.5 GB")
                );
            }
            assert!(page.resources[0].sha256.is_some());
            assert_eq!(page.resources[0].category.as_deref(), Some("other"));
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let reply = serde_json::json!([{"type":"file","name":".hidden","path":"dir/.hidden","size":5,"url":format!("{origin}/repos/alice/tiny/contents/dir/.hidden")},{"type":"file","name":"tiny.bin","path":"dir/tiny.bin","size":3,"url":format!("{origin}/repos/alice/tiny/contents/dir/tiny.bin?ref=main")}]);
    let task = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        let b = serde_json::to_vec(&reply).unwrap();
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            b.len()
        )
        .unwrap();
        s.write_all(&b).unwrap();
        req
    });
    let mut p = provider(origin);
    p.kind = "github".into();
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "repo".into(),
        locator: "alice/tiny/dir".into(),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    let page = providers::list(&p, &r, None, None).await.unwrap();
    // Hidden repository metadata is skipped, not fatal, mirroring the Hugging Face adapter.
    assert_eq!(page.resources.len(), 1);
    assert!(page.resources[0]
        .url
        .as_deref()
        .unwrap()
        .ends_with("/contents/dir/tiny.bin"));
    assert!(task
        .join()
        .unwrap()
        .starts_with("GET /repos/alice/tiny/contents/dir "));
}
#[tokio::test]
async fn github_user_pagination_may_switch_to_canonical_user_id_path() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let origin2 = origin.clone();
    let task = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        request(&mut s);
        let body = b"[{\"full_name\":\"alice/tiny\"}]";
        write!(s,"HTTP/1.1 200 OK\r\nLink: <{origin2}/user/166579949/repos?per_page=50&page=2>; rel=\"next\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
        s.write_all(body).unwrap();
    });
    let mut p = provider(origin);
    p.kind = "github".into();
    p.scopes = vec!["user".into()];
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "user".into(),
        locator: "alice".into(),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    let page = providers::list(&p, &r, None, None).await.unwrap();
    assert_eq!(page.resources.len(), 1);
    task.join().unwrap();
    // A non-numeric alias must stay rejected.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let origin2 = origin.clone();
    let task = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        request(&mut s);
        let body = b"[]";
        write!(s,"HTTP/1.1 200 OK\r\nLink: <{origin2}/user/eve/repos?per_page=50&page=2>; rel=\"next\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
        s.write_all(body).unwrap();
    });
    let mut p = provider(origin);
    p.kind = "github".into();
    p.scopes = vec!["user".into()];
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "user".into(),
        locator: "alice".into(),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    assert!(providers::list(&p, &r, None, None).await.is_err());
    task.join().unwrap();
}
#[tokio::test]
async fn civitai_creator_page_keeps_every_model_and_pages_without_a_link_header() {
    // Two real CivitAI behaviours that made a creator look half-empty: the next page comes in
    // the JSON body (`metadata.nextPage`), never a Link header; and one paged listing expands
    // into far more files than models (the owner's first ten models carry 56 files), so the
    // shared 50-resource wall used to drop whole models from the middle of a page.
    let models: Vec<serde_json::Value> = (0..10)
        .map(|m| {
            serde_json::json!({
                "id": 100 + m,
                "name": format!("Model {m}"),
                "type": "Checkpoint",
                "modelVersions": [{
                    "id": 900 + m,
                    "name": "v1",
                    "baseModel": "MOSS Image",
                    "files": (0..8).map(|f| serde_json::json!({
                        "id": (100 + m) * 10 + f,
                        "name": format!("model{m}-{f}.safetensors"),
                        "downloadUrl": "https://civitai.com/api/download/models/900",
                        "hashes": {"SHA256": "0".repeat(64)}
                    })).collect::<Vec<_>>()
                }]
            })
        })
        .collect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let origin2 = origin.clone();
    let task = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        let body = serde_json::json!({
            "items": models,
            "metadata": {"nextPage": format!("{origin2}/api/v1/models?username=alice&sort=Newest&limit=25&page=2&cursor=2026-11-08%2016%3A53%3A10.107%7C3042149")}
        });
        let b = serde_json::to_vec(&body).unwrap();
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            b.len()
        )
        .unwrap();
        s.write_all(&b).unwrap();
        req
    });
    let mut p = provider(origin.clone());
    p.kind = "civitai".into();
    p.scopes = vec!["user".into()];
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "user".into(),
        locator: "alice".into(),
        cursor: None,
        authenticated: false,
        nsfw: true,
    };
    let page = providers::list(&p, &r, None, None).await.unwrap();
    assert_eq!(page.resources.len(), 80);
    assert_eq!(
        page.resources
            .iter()
            .filter_map(|res| res.category.clone())
            .collect::<std::collections::HashSet<_>>()
            .len(),
        1
    );
    assert_eq!(
        page.resources
            .iter()
            .map(|res| res.id.split(':').nth(1).unwrap().to_owned())
            .collect::<std::collections::HashSet<_>>()
            .len(),
        10,
        "every model of the page must stay listed"
    );
    assert!(!page.warnings.iter().any(|w| w.contains("truncated")));
    let next = page
        .next
        .expect("CivitAI continuation comes from metadata.nextPage");
    assert!(next
        .query_pairs()
        .any(|(k, v)| k == "cursor" && !v.is_empty()));
    assert!(task
        .join()
        .unwrap()
        .starts_with("GET /api/v1/models?username=alice&sort=Newest&limit=25&page=1&nsfw=true"));
}
#[tokio::test]
async fn continuation_is_native_opaque_and_bound_to_request() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let origin2 = origin.clone();
    let task = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        request(&mut s);
        let body = b"[]";
        write!(s,"HTTP/1.1 200 OK\r\nLink: <{origin2}/users/alice/repos?per_page=50&page=2>; rel=\"next\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
        s.write_all(body).unwrap();
    });
    let mut p = provider(origin);
    p.kind = "github".into();
    p.scopes = vec!["user".into()];
    let e = DownloadEngine::default();
    e.inner.lock().unwrap().catalog = Ok(Catalog {
        version: 1,
        providers: vec![p.clone()],
        entries: vec![],
    });
    let mut r = BrowseRequest {
        provider_id: p.id,
        scope: "user".into(),
        locator: "alice".into(),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    let page = e.browse(r.clone(), &AuthState::default()).await.unwrap();
    let cursor = page.next_cursor.unwrap();
    assert!(uuid::Uuid::parse_str(&cursor).is_ok());
    task.join().unwrap();
    r.cursor = Some(cursor);
    r.locator = "bob".into();
    assert!(e.browse(r, &AuthState::default()).await.is_err());
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_file_that_is_already_there_is_refused_before_the_download() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let r = resource(&origin, None, Some(7));
    let e = engine(provider(origin), &r);
    let d = scratch();
    let request = || PlanRequest {
        provider_id: "fixture".into(),
        resources: vec![r.clone()],
        parent_path: d.path().to_str().unwrap().into(),
        folder_name: String::new(),
        authenticated: false,
    };
    let early = e.plan(request()).unwrap();
    std::fs::write(d.path().join("tiny.bin"), b"already here").unwrap();
    let refused = e.plan(request()).unwrap();
    assert!(!refused.can_execute && refused.resources.is_empty());
    assert!(refused.warnings.concat().contains("tiny.bin is already"));

    // Another file picked together with it is still planned.
    let mut free = r.clone();
    free.id = "free".into();
    let key = ("fixture".to_owned(), free.id.clone());
    let named = (free.clone(), "free.bin".to_owned());
    e.inner.lock().unwrap().known.insert(key, named);
    let mut mixed = request();
    mixed.resources.push(free.clone());
    let mixed = e.plan(mixed).unwrap();
    assert!(mixed.can_execute && mixed.resources == [free]);
    assert_eq!(mixed.skipped, ["tiny.bin"]);

    // The same name can also arrive between the plan and the download.
    e.start(early.id, true, &AuthState::default()).unwrap();
    let error = finished(&e).error.unwrap();
    assert!(error.contains("tiny.bin is already"), "{error}");
    assert!(listener.accept().is_err(), "nothing may be requested");
    let kept = std::fs::read(d.path().join("tiny.bin")).unwrap();
    assert_eq!(kept, b"already here");
}
#[tokio::test]
async fn real_generic_index_and_ollama_non_downloadable() {
    let index = serde_json::json!({"version":1,"resources":[{"id":"index-file","label":"Fixture file","kind":"file","url":"https://files.example.org/tiny.bin","size":3,"sha256":"0".repeat(64),"downloadable":true,"locator":"tiny.bin","license":"fixture license"}]});
    let (origin, server) = fixture(serde_json::to_vec(&index).unwrap());
    let p = provider(origin.clone());
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "index".into(),
        locator: format!("{origin}/index.json"),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    let page = providers::list(&p, &r, None, None).await.unwrap();
    assert_eq!(
        page.resources[0].license.as_deref(),
        Some("fixture license")
    );
    server.join().unwrap();
    let (origin, server) = fixture(
        br#"{"models":[{"name":"fixture:tiny","size":3,"digest":"not-file-hash"}]}"#.to_vec(),
    );
    let mut p = provider(origin.clone());
    p.kind = "ollama".into();
    p.scopes = vec!["backend".into()];
    let r = BrowseRequest {
        provider_id: p.id.clone(),
        scope: "backend".into(),
        locator: origin,
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    let page = providers::list(&p, &r, None, None).await.unwrap();
    assert!(!page.resources[0].downloadable);
    assert!(page.resources[0].url.is_none());
    server.join().unwrap();
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn interrupted_transfer_resumes_from_the_kept_partial() {
    let bytes = b"resume fixture payload".to_vec();
    let half = bytes.len() / 2;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let served = bytes.clone();
    let server = thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        write!(
            s,
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
            served.len() - half,
            half,
            served.len() - 1,
            served.len()
        )
        .unwrap();
        s.write_all(&served[half..]).unwrap();
        req
    });
    let r = resource(&origin, Some(hash), Some(bytes.len() as u64));
    let e = engine(provider(origin), &r);
    let d = scratch();
    // A previous run kept half the file; the shared model folder is where it survives.
    std::fs::write(d.path().join("deas-tiny.bin.partial"), &bytes[..half]).unwrap();
    let plan = e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![r],
            parent_path: d.path().to_str().unwrap().into(),
            folder_name: String::new(),
            authenticated: false,
        })
        .unwrap();
    e.start(plan.id, true, &AuthState::default()).unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(status.bytes_downloaded, (bytes.len() - half) as u64);
    assert_eq!(std::fs::read(d.path().join("tiny.bin")).unwrap(), bytes);
    let req = server.join().unwrap().to_lowercase();
    assert!(req.contains(&format!("range: bytes={half}-")), "{req}");
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn server_ignoring_range_restarts_the_partial_cleanly() {
    let bytes = b"whole fixture payload".to_vec();
    let (origin, server) = fixture(bytes.clone());
    let r = resource(
        &origin,
        Some(format!("{:x}", Sha256::digest(&bytes))),
        Some(bytes.len() as u64),
    );
    let e = engine(provider(origin), &r);
    let d = scratch();
    std::fs::write(d.path().join("deas-tiny.bin.partial"), &bytes[..4]).unwrap();
    let plan = e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![r],
            parent_path: d.path().to_str().unwrap().into(),
            folder_name: String::new(),
            authenticated: false,
        })
        .unwrap();
    e.start(plan.id, true, &AuthState::default()).unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(std::fs::read(d.path().join("tiny.bin")).unwrap(), bytes);
    server.join().unwrap();
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn changed_remote_file_fails_verification_and_retries_once_from_zero() {
    let bytes = b"changed fixture payload".to_vec();
    let half = bytes.len() / 2;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let mut wrong = bytes.clone();
    wrong[half] ^= 0xff;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let served = bytes.clone();
    let server = thread::spawn(move || {
        let mut requests = vec![];
        for (index, tail) in [&wrong[half..], &served[..]].into_iter().enumerate() {
            let (mut s, _) = listener.accept().unwrap();
            requests.push(request(&mut s));
            let (status, range) = if index == 0 {
                (
                    206,
                    format!(
                        "Content-Range: bytes {}-{}/{}\r\n",
                        half,
                        served.len() - 1,
                        served.len()
                    ),
                )
            } else {
                (200, String::new())
            };
            write!(
                s,
                "HTTP/1.1 {} X\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n",
                status,
                tail.len(),
                range
            )
            .unwrap();
            s.write_all(tail).unwrap();
        }
        requests.join("\n")
    });
    let r = resource(&origin, Some(hash), Some(bytes.len() as u64));
    let e = engine(provider(origin), &r);
    let d = scratch();
    std::fs::write(d.path().join("deas-tiny.bin.partial"), &bytes[..half]).unwrap();
    let plan = e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![r],
            parent_path: d.path().to_str().unwrap().into(),
            folder_name: String::new(),
            authenticated: false,
        })
        .unwrap();
    e.start(plan.id, true, &AuthState::default()).unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(std::fs::read(d.path().join("tiny.bin")).unwrap(), bytes);
    let requests = server.join().unwrap().to_lowercase();
    assert!(
        requests.contains(&format!("range: bytes={half}-")),
        "{requests}"
    );
    assert_eq!(requests.matches("range: bytes=").count(), 1, "{requests}");
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn complete_partial_is_published_without_another_request() {
    let bytes = b"finished fixture payload".to_vec();
    let hash = format!("{:x}", Sha256::digest(&bytes));
    // A dropped listener refuses connections, so any request would fail the run.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let r = resource(&origin, Some(hash), Some(bytes.len() as u64));
    let e = engine(provider(origin), &r);
    let d = scratch();
    // A crash after the last byte, before publication, leaves the whole file in the partial.
    std::fs::write(d.path().join("deas-tiny.bin.partial"), &bytes).unwrap();
    let plan = e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![r],
            parent_path: d.path().to_str().unwrap().into(),
            folder_name: String::new(),
            authenticated: false,
        })
        .unwrap();
    e.start(plan.id, true, &AuthState::default()).unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(std::fs::read(d.path().join("tiny.bin")).unwrap(), bytes);
}

/// Live CivitAI acceptance for a bundled checkpoint card; run with `cargo test -- --ignored live_civitai`.
#[tokio::test]
#[ignore]
async fn live_civitai_checkpoint_lists_selectable_files() {
    let e = DownloadEngine::default();
    e.inner.lock().unwrap().catalog = Catalog::load();
    let listing = e
        .browse(
            BrowseRequest {
                provider_id: "civitai".into(),
                scope: "model".into(),
                locator: "1981116".into(),
                cursor: None,
                authenticated: false,
                nsfw: true,
            },
            &AuthState::default(),
        )
        .await
        .unwrap();
    let files: Vec<_> = listing
        .resources
        .iter()
        .filter(|r| r.downloadable)
        .collect();
    assert!(!files.is_empty());
    assert!(files.iter().all(|r| r.version.is_some()));
    assert!(files.iter().all(|r| r.variant.is_some()));
    eprintln!(
        "{} files, first {:?} ({:?})",
        files.len(),
        files[0].label,
        files[0].version
    );
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn cancel_stops_the_waiting_downloads_too_and_they_can_be_resumed_or_cleared() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (started, wait) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        request(&mut s);
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\npay");
        let _ = s.flush();
        started.send(()).unwrap();
        thread::sleep(Duration::from_secs(2));
    });
    let r = resource(&origin, None, Some(7));
    let e = engine(provider(origin), &r);
    let (one, two) = (scratch(), scratch());
    let ids = vec![prepare(&e, r.clone(), &one).id, prepare(&e, r, &two).id];
    e.enqueue(ids, true, &AuthState::default()).unwrap();
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    e.cancel().unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "cancelled");
    let states: Vec<_> = status.jobs.iter().map(|j| j.state.as_str()).collect();
    assert_eq!(states, ["cancelled", "cancelled"]);

    // A queue file written by an older version can still hold a waiting job.
    let saved = scratch();
    let mut jobs = status.jobs;
    jobs[1].state = "queued".into();
    std::fs::write(
        saved.path().join("download-queue.json"),
        serde_json::to_vec(&PersistedQueue { version: 1, jobs }).unwrap(),
    )
    .unwrap();
    let restarted = DownloadEngine::default();
    restarted.attach(saved.path());
    assert_eq!(restarted.status().unwrap().jobs[1].state, "interrupted");

    assert!(e.clear_finished().unwrap().jobs.is_empty());
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn queued_folder_groups_run_in_order_as_one_background_batch() {
    let bytes = b"queue fixture payload".to_vec();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let served = bytes.clone();
    let server = thread::spawn(move || {
        // Two queue jobs hit the same fixture origin; serve both requests.
        for _ in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            request(&mut s);
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                served.len()
            )
            .unwrap();
            s.write_all(&served).unwrap();
        }
    });
    let p = provider(origin.clone());
    let mut a = resource(&origin, None, Some(bytes.len() as u64));
    a.id = "queue-a".into();
    let mut b = resource(&origin, None, Some(bytes.len() as u64));
    b.id = "queue-b".into();
    let e = engine(p.clone(), &a);
    {
        let mut i = e.inner.lock().unwrap();
        i.known
            .insert((p.id.clone(), b.id.clone()), (b.clone(), "tiny.bin".into()));
    }
    let d = scratch();
    let d2 = scratch();
    let first = prepare(&e, a.clone(), &d);
    let second = e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![b.clone()],
            parent_path: d2.path().to_str().unwrap().into(),
            folder_name: "stage2".into(),
            authenticated: false,
        })
        .unwrap();
    e.enqueue(vec![first.id, second.id], true, &AuthState::default())
        .unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(status.completed, 2);
    assert_eq!(status.total, 2);
    assert_eq!(status.bytes_downloaded, (bytes.len() * 2) as u64);
    assert_eq!(status.jobs.len(), 2);
    assert!(status.jobs.iter().all(|j| j.state == "succeeded"));
    assert_eq!(
        std::fs::read(d.path().join("stage/tiny.bin")).unwrap(),
        bytes
    );
    assert_eq!(
        std::fs::read(d2.path().join("stage2/tiny.bin")).unwrap(),
        bytes
    );
    server.join().unwrap();
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn cancelled_download_survives_app_restart_and_resumes_from_the_partial() {
    let bytes = b"cross restart resume fixture payload!".to_vec();
    let half = bytes.len() / 2;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let served = bytes.clone();
    let server = thread::spawn(move || {
        // First attempt: half the file, then hold the stalled stream until the client cancels.
        let (first, _) = listener.accept().unwrap();
        let mut s = first;
        request(&mut s);
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            served.len()
        )
        .unwrap();
        s.write_all(&served[..half]).unwrap();
        s.flush().unwrap();
        // The client cancels and its connection drops; only then answer the resume.
        thread::sleep(Duration::from_millis(400));
        drop(s);
        // Second attempt (after the restart): answer the kept range.
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        let from = req
            .rfind("bytes=")
            .and_then(|i| req[i + 6..].split('-').next())
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        write!(
            s,
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
            served.len() - from,
            from,
            served.len() - 1,
            served.len()
        )
        .unwrap();
        s.write_all(&served[from..]).unwrap();
    });
    let p = provider(origin.clone());
    let r = resource(&origin, Some(hash), Some(bytes.len() as u64));
    let state = scratch(); // persistence folder (the DEAS data folder stand-in)
    let target = scratch(); // download destination
    let e = engine(p.clone(), &r);
    e.attach(state.path());
    let plan = prepare(&e, r.clone(), &target);
    e.start(plan.id, true, &AuthState::default()).unwrap();
    let partial = target.path().join("stage/deas-tiny.bin.partial");
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::metadata(&partial).map(|m| m.len()).unwrap_or(0) < half as u64 {
        assert!(Instant::now() < deadline, "partial never reached half");
        thread::sleep(Duration::from_millis(20));
    }
    e.cancel().unwrap();
    assert_eq!(finished(&e).state, "cancelled");
    // App restart: a fresh engine restores the persisted queue as resumable.
    let e2 = engine(p, &r);
    e2.attach(state.path());
    let restored = e2.status().unwrap();
    assert_eq!(restored.jobs.len(), 1);
    assert_eq!(restored.jobs[0].state, "cancelled");
    assert_eq!(restored.jobs[0].bytes_placed, half as u64);
    e2.resume(None, &AuthState::default()).unwrap();
    let status = finished(&e2);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(
        status.bytes_downloaded,
        (bytes.len() - half) as u64,
        "{:?}",
        status.error
    );
    assert_eq!(
        std::fs::read(target.path().join("stage/tiny.bin")).unwrap(),
        bytes
    );
    server.join().unwrap();
}
#[cfg(any(target_os = "linux", windows))]
#[test]
fn resumed_multi_file_job_skips_published_files_and_reports_per_file_bytes() {
    let first = b"first file fully published".to_vec();
    let second = b"second file cancelled halfway, then resumed".to_vec();
    let half = second.len() / 2;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (a_body, b_body) = (first.clone(), second.clone());
    let server = thread::spawn(move || {
        let mut paths = vec![];
        // a.bin in full.
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        paths.push(req.lines().next().unwrap().to_owned());
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            a_body.len()
        )
        .unwrap();
        s.write_all(&a_body).unwrap();
        drop(s);
        // b.bin: half, then stall until the client cancels.
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        paths.push(req.lines().next().unwrap().to_owned());
        write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            b_body.len()
        )
        .unwrap();
        s.write_all(&b_body[..half]).unwrap();
        s.flush().unwrap();
        thread::sleep(Duration::from_millis(400));
        drop(s);
        // Resume: must ask for b.bin's remaining range, never a.bin again.
        let (mut s, _) = listener.accept().unwrap();
        let req = request(&mut s);
        paths.push(req.lines().next().unwrap().to_owned());
        let from = req
            .rfind("bytes=")
            .and_then(|i| req[i + 6..].split('-').next())
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        write!(
            s,
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
            b_body.len() - from,
            from,
            b_body.len() - 1,
            b_body.len()
        )
        .unwrap();
        s.write_all(&b_body[from..]).unwrap();
        paths
    });
    let p = provider(origin.clone());
    let mut a = resource(
        &origin,
        Some(format!("{:x}", Sha256::digest(&first))),
        Some(first.len() as u64),
    );
    a.id = "multi-a".into();
    a.url = Some(format!("{origin}/a.bin"));
    a.locator = Some("a.bin".into());
    let mut b = resource(
        &origin,
        Some(format!("{:x}", Sha256::digest(&second))),
        Some(second.len() as u64),
    );
    b.id = "multi-b".into();
    b.url = Some(format!("{origin}/b.bin"));
    b.locator = Some("b.bin".into());
    let e = engine(p.clone(), &a);
    {
        let mut i = e.inner.lock().unwrap();
        i.known.clear();
        i.known
            .insert((p.id.clone(), a.id.clone()), (a.clone(), "a.bin".into()));
        i.known
            .insert((p.id.clone(), b.id.clone()), (b.clone(), "b.bin".into()));
    }
    let target = scratch();
    let plan = e
        .plan(PlanRequest {
            provider_id: "fixture".into(),
            resources: vec![a.clone(), b.clone()],
            parent_path: target.path().to_str().unwrap().into(),
            folder_name: "stage".into(),
            authenticated: false,
        })
        .unwrap();
    e.start(plan.id, true, &AuthState::default()).unwrap();
    let partial = target.path().join("stage/deas-b.bin.partial");
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::metadata(&partial).map(|m| m.len()).unwrap_or(0) < half as u64 {
        assert!(
            Instant::now() < deadline,
            "second partial never reached half"
        );
        thread::sleep(Duration::from_millis(20));
    }
    let running = e.status().unwrap();
    assert_eq!(running.jobs[0].completed, 1);
    assert_eq!(
        running.jobs[0].file_bytes,
        vec![first.len() as u64, half as u64]
    );
    e.cancel().unwrap();
    assert_eq!(finished(&e).state, "cancelled");
    e.resume(None, &AuthState::default()).unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    assert_eq!(status.jobs[0].completed, 2);
    assert_eq!(
        status.jobs[0].file_bytes,
        vec![first.len() as u64, second.len() as u64]
    );
    assert_eq!(
        std::fs::read(target.path().join("stage/a.bin")).unwrap(),
        first
    );
    assert_eq!(
        std::fs::read(target.path().join("stage/b.bin")).unwrap(),
        second
    );
    let paths = server.join().unwrap();
    assert!(paths[0].starts_with("GET /a.bin"), "{paths:?}");
    assert!(paths[1].starts_with("GET /b.bin"), "{paths:?}");
    assert!(
        paths[2].starts_with("GET /b.bin"),
        "resume must not fetch a.bin again: {paths:?}"
    );
}

/// Answers each connection with the next raw response and returns the request lines.
fn script(replies: Vec<&'static str>) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                let req = request(&mut stream);
                stream.write_all(reply.as_bytes()).unwrap();
                req.lines().next().unwrap_or_default().to_string()
            })
            .collect()
    });
    (url, task)
}
#[cfg(any(target_os = "linux", windows))]
fn request_for(r: Resource, d: &tempfile::TempDir) -> PlanRequest {
    PlanRequest {
        provider_id: "fixture".into(),
        resources: vec![r],
        parent_path: d.path().to_str().unwrap().into(),
        folder_name: "stage".into(),
        authenticated: false,
    }
}

#[cfg(any(target_os = "linux", windows))]
#[tokio::test]
async fn a_plan_asks_the_server_for_missing_sizes() {
    let cases: [(Vec<&'static str>, Option<u64>, &[&str]); 4] = [
        (
            vec!["HTTP/1.1 200 OK\r\nContent-Length: 4096\r\nConnection: close\r\n\r\n"],
            Some(4096),
            &["HEAD"],
        ),
        // Signed download links refuse HEAD; the ranged GET names the whole length.
        (
            vec![
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-99/100\r\nContent-Length: 100\r\nConnection: close\r\n\r\n",
            ],
            Some(100),
            &["HEAD", "GET"],
        ),
        // A login or error page has a length too, but not the file's.
        (
            vec![
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 900\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 900\r\nConnection: close\r\n\r\n",
            ],
            None,
            &["HEAD", "GET"],
        ),
        (
            vec![
                "HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 500 Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            ],
            None,
            &["HEAD", "GET"],
        ),
    ];
    for (replies, size, methods) in cases {
        let (origin, server) = script(replies);
        let r = resource(&origin, None, None);
        let e = engine(provider(origin), &r);
        let d = scratch();
        let plan = e
            .plan_measured(request_for(r, &d), &AuthState::default())
            .await
            .unwrap();
        assert_eq!(plan.resources[0].size, size);
        assert_eq!(plan.total_known_bytes, size.unwrap_or(0));
        assert_eq!(plan.unknown_size_count, usize::from(size.is_none()));
        assert!(plan.can_execute && plan.free_bytes.is_some());
        let seen = server.join().unwrap();
        assert_eq!(seen.len(), methods.len());
        for (line, method) in seen.iter().zip(methods) {
            assert_eq!(line, &format!("{method} /tiny.bin HTTP/1.1"));
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_plan_without_enough_free_space_cannot_run() {
    let origin = "http://127.0.0.1:9".to_string();
    let r = resource(&origin, None, Some(3));
    let e = engine(provider(origin), &r);
    e.inner.lock().unwrap().free_space = |_| Some(2);
    let d = scratch();
    let plan = prepare(&e, r.clone(), &d);
    assert!(!plan.can_execute);
    assert_eq!(plan.free_bytes, Some(2));
    assert!(plan
        .warnings
        .iter()
        .any(|w| w.starts_with("Not enough free space")));
    assert!(e.start(plan.id, true, &AuthState::default()).is_err());

    // Two folder groups that fit alone but not together are refused when queued.
    e.inner.lock().unwrap().free_space = |_| Some(5);
    let first = prepare(&e, r.clone(), &d);
    let second = e
        .plan(PlanRequest {
            folder_name: "other".into(),
            ..request_for(r, &d)
        })
        .unwrap();
    assert!(first.can_execute && second.can_execute);
    let error = e
        .enqueue(vec![first.id, second.id], true, &AuthState::default())
        .unwrap_err();
    assert!(error.starts_with("Not enough free space"), "{error}");
    assert!(e.status().unwrap().jobs.is_empty());
    assert!(!d.path().join("stage").exists() && !d.path().join("other").exists());
}

#[test]
fn variant_labels_name_the_quantization_and_size() {
    for (name, size, label) in [
        (
            "wan2.2-i2v-Q4_K_M.gguf",
            Some(4_402_341_888),
            Some("Q4_K_M · 4.1 GB"),
        ),
        ("flux1-dev-Q8_0.gguf", None, Some("Q8_0")),
        (
            "qwen3vl_32b_minimax_h3_int8_convrot.safetensors",
            None,
            Some("int8_convrot"),
        ),
        (
            "t5xxl_fp8_e4m3fn_scaled.safetensors",
            Some(2048),
            Some("fp8_e4m3fn_scaled · 2 KB"),
        ),
        ("ltx-2.3-22b-dev-fp8.safetensors", None, Some("fp8")),
        (
            "Model-BF16.safetensors",
            Some(1_073_741_824),
            Some("BF16 · 1 GB"),
        ),
        // No quantization in the name: the size alone, and nothing without one.
        ("qwen3vl_4b.safetensors", Some(5), Some("5 B")),
        ("qwen3vl_4b.safetensors", None, None),
        ("readme.md", Some(0), None),
    ] {
        assert_eq!(
            providers::file_variant(name, size).as_deref(),
            label,
            "{name}"
        );
    }
}

#[tokio::test]
async fn browsed_hugging_face_files_carry_a_variant_label() {
    let body = serde_json::json!([{"type":"file","path":"split/model-Q4_K_M.gguf","size":3,"lfs":{"oid":"0".repeat(64),"size":3}}]);
    let (origin, server) = fixture(serde_json::to_vec(&body).unwrap());
    let mut p = provider(origin);
    p.kind = "huggingface".into();
    p.scopes = vec!["repo".into()];
    let e = DownloadEngine::default();
    e.inner.lock().unwrap().catalog = Ok(Catalog {
        version: 1,
        providers: vec![p.clone()],
        entries: vec![],
    });
    let listing = e
        .browse(
            BrowseRequest {
                provider_id: p.id,
                scope: "repo".into(),
                locator: "models:alice/tiny".into(),
                cursor: None,
                authenticated: false,
                nsfw: false,
            },
            &AuthState::default(),
        )
        .await
        .unwrap();
    assert_eq!(
        listing.resources[0].variant.as_deref(),
        Some("Q4_K_M · 3 B")
    );
    server.join().unwrap();
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_full_batch_survives_earlier_plans_that_were_never_started() {
    let origin = "http://127.0.0.1:9".to_string();
    let r = resource(&origin, None, Some(3));
    let e = engine(provider(origin), &r);
    let d = scratch();
    for _ in 0..40 {
        prepare(&e, r.clone(), &d);
    }
    let batch: Vec<String> = (0..MAX_FILES)
        .map(|_| prepare(&e, r.clone(), &d).id)
        .collect();
    let i = e.inner.lock().unwrap();
    assert!(i.plans.len() <= MAX_PLANS);
    assert!(batch.iter().all(|id| i.plans.contains_key(id)));
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn two_downloads_into_one_new_folder_both_arrive() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        while let Ok((mut s, _)) = listener.accept() {
            request(&mut s);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\npayload"
            );
        }
    });
    let first = resource(&origin, None, Some(7));
    let mut second = first.clone();
    second.id = "other".into();
    second.url = Some(format!("{origin}/other.bin"));
    second.locator = Some("other.bin".into());
    let e = engine(provider(origin), &first);
    e.inner.lock().unwrap().known.insert(
        ("fixture".into(), "other".into()),
        (second.clone(), "other.bin".into()),
    );
    let d = scratch();
    let ids = vec![
        prepare(&e, first, &d).id,
        prepare(&e, second.clone(), &d).id,
    ];
    let folder = d.path().join("stage");
    e.enqueue(ids, true, &AuthState::default()).unwrap();
    let status = finished(&e);
    assert_eq!(status.state, "succeeded", "{:?}", status.error);
    for name in ["tiny.bin", "other.bin", "deas-download-manifest.json"] {
        assert!(folder.join(name).is_file(), "{name}");
    }
    let second_record = format!("deas-download-manifest-{}.json", status.jobs[1].id);
    assert!(folder.join(second_record).is_file());
    assert!(!folder.join(JOB_MARKER).exists());

    // A folder this queue did not make is still refused.
    let d = scratch();
    let plan = prepare(&e, second, &d);
    std::fs::create_dir(d.path().join("stage")).unwrap();
    assert!(e.start(plan.id, true, &AuthState::default()).is_err());
}

#[tokio::test]
async fn a_long_listing_keeps_its_first_files_downloadable() {
    let page = |n: usize| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let body = serde_json::json!({"version":1,"resources":[{"id":format!("file-{n}"),"label":"Fixture file","kind":"file","url":format!("{origin}/tiny.bin"),"size":3,"downloadable":true,"locator":"tiny.bin"}]}).to_string();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            request(&mut stream);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        (origin, server)
    };
    let (origin, server) = page(1);
    let p = provider(origin.clone());
    let e = DownloadEngine::default();
    let use_provider = |p: &Provider| {
        e.inner.lock().unwrap().catalog = Ok(Catalog {
            version: 1,
            providers: vec![p.clone()],
            entries: vec![],
        });
    };
    let browse = |origin: &str| BrowseRequest {
        provider_id: "fixture".into(),
        scope: "index".into(),
        locator: format!("{origin}/index.json"),
        cursor: None,
        authenticated: false,
        nsfw: false,
    };
    use_provider(&p);
    let auth = AuthState::default();
    let first = e.browse(browse(&origin), &auth).await.unwrap().resources;
    server.join().unwrap();
    // Many pages of the same creator later, the first file is still in the list on screen.
    let fill = |count: usize| {
        let mut i = e.inner.lock().unwrap();
        for n in 0..count {
            let key = ("fixture".to_owned(), format!("filler-{n}"));
            i.known.insert(key.clone(), (first[0].clone(), "x".into()));
            i.known_order.push_back(key);
        }
    };
    let known = |id: &str| {
        let i = e.inner.lock().unwrap();
        i.known.contains_key(&("fixture".to_owned(), id.to_owned()))
    };
    fill(5000);
    let (origin, server) = page(2);
    use_provider(&provider(origin.clone()));
    e.browse(browse(&origin), &auth).await.unwrap();
    server.join().unwrap();
    assert!(known("file-1") && known("file-2"));

    // The list stays bounded: the oldest entries go first.
    fill(MAX_KNOWN);
    let (origin, server) = page(3);
    use_provider(&provider(origin.clone()));
    e.browse(browse(&origin), &auth).await.unwrap();
    server.join().unwrap();
    assert!(!known("file-1") && known("file-3"));
    assert_eq!(e.inner.lock().unwrap().known.len(), MAX_KNOWN);
}
