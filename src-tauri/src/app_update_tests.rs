use super::*;
use std::io::Write;

#[cfg(all(target_os = "linux", feature = "desktop"))]
#[test]
fn tauri_restart_launches_atomically_replaced_scratch_executable() {
    use std::{
        io::{Read, Seek, SeekFrom},
        os::unix::fs::MetadataExt,
    };
    const PHASE: &str = "DEAS_RESTART_TEST_PHASE";
    const MARKER: &str = "DEAS_RESTART_TEST_MARKER";
    const REPLACEMENT: &[u8] = b"DEAS replacement executable regression probe\n";
    match std::env::var(PHASE).as_deref() {
        Ok("restarted") => {
            let mut running = std::fs::File::open("/proc/self/exe").unwrap();
            let installed = std::fs::metadata(std::env::current_exe().unwrap()).unwrap();
            let metadata = running.metadata().unwrap();
            assert_eq!(
                (metadata.dev(), metadata.ino()),
                (installed.dev(), installed.ino())
            );
            assert_eq!(metadata.nlink(), 1);
            running
                .seek(SeekFrom::End(-(REPLACEMENT.len() as i64)))
                .unwrap();
            let mut suffix = Vec::new();
            running.read_to_end(&mut suffix).unwrap();
            assert_eq!(
                suffix, REPLACEMENT,
                "restart must run the new executable bytes"
            );
            std::fs::write(
                std::env::var_os(MARKER).unwrap(),
                format!("{} {}", std::process::id(), metadata.ino()),
            )
            .unwrap();
        }
        Ok("initial") => {
            let env = tauri::Env::default();
            let cached = tauri::process::current_binary(&env).unwrap();
            assert_eq!(cached, std::env::current_exe().unwrap());
            let old = std::fs::File::open("/proc/self/exe").unwrap();
            std::fs::rename(cached.with_extension("new"), &cached).unwrap();
            assert_eq!(old.metadata().unwrap().nlink(), 0);
            assert_ne!(
                old.metadata().unwrap().ino(),
                std::fs::metadata(&cached).unwrap().ino()
            );
            assert!(std::env::current_exe()
                .unwrap()
                .as_os_str()
                .as_encoded_bytes()
                .ends_with(b" (deleted)"));
            assert_eq!(tauri::process::current_binary(&env).unwrap(), cached);
            std::env::set_var(PHASE, "restarted");
            tauri::process::restart(&env);
        }
        _ => {
            let dir = tempfile::tempdir().unwrap();
            let executable = dir.path().join("DEAS ü executable");
            let replacement = executable.with_extension("new");
            let marker = dir.path().join("restarted");
            std::fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
            std::fs::copy(&executable, &replacement).unwrap();
            // Appended bytes keep the ELF runnable while distinguishing the replacement image.
            let mut staged = std::fs::OpenOptions::new()
                .append(true)
                .open(&replacement)
                .unwrap();
            staged.write_all(REPLACEMENT).unwrap();
            staged.sync_all().unwrap();
            drop(staged);
            let expected_inode = std::fs::metadata(&replacement).unwrap().ino();
            let mut child = std::process::Command::new(&executable)
                .args([
                    "--exact",
                    "app_update::tests::tauri_restart_launches_atomically_replaced_scratch_executable",
                ])
                .env(PHASE, "initial")
                .env(MARKER, &marker)
                .env_remove("APPIMAGE")
                .env_remove("APPDIR")
                .spawn()
                .unwrap();
            let first = child.id();
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while !marker.exists() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !marker.exists() {
                let _ = child.kill();
            }
            assert!(child.wait().unwrap().success());
            let result = std::fs::read_to_string(marker).unwrap();
            let (pid, inode) = result.split_once(' ').unwrap();
            assert_ne!(first, pid.parse::<u32>().unwrap());
            assert_eq!(expected_inode, inode.parse::<u64>().unwrap());
        }
    }
}

fn binary() -> Vec<u8> {
    let mut bytes = vec![0u8; 128];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    bytes[16] = 3;
    bytes[18] = 62;
    bytes
}
fn asset(bytes: &[u8]) -> Asset {
    Asset {
        id: 1,
        url: "https://api.github.com/repos/darksidewalker/DEAS/releases/assets/1".into(),
        name: "deas-linux-amd64".into(),
        size: bytes.len() as u64,
        digest: Some(format!("sha256:{:x}", Sha256::digest(bytes))),
        browser_download_url:
            "https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/deas-linux-amd64"
                .into(),
    }
}
fn release() -> Release {
    Release {
        tag_name: "v999.0.0".into(),
        draft: false,
        prerelease: false,
        assets: vec![asset(&binary())],
    }
}

#[test]
fn versions_are_exact_stable_triplets() {
    assert_eq!(version("v1.2.3"), Some((1, 2, 3)));
    assert_eq!(version("1.2.3"), Some((1, 2, 3)));
    for bad in [
        "vv1.2.3",
        "1.2",
        "1.2.3.4",
        "1.2.3-beta",
        "01.2.3",
        "+1.2.3",
        "1. 2.3",
        "../1.2.3",
    ] {
        assert_eq!(version(bad), None, "{bad}");
    }
    assert!(select(&release(), "999.0.0").unwrap().is_none());
    assert!(select(&release(), "1000.0.0").unwrap().is_none());
    assert!(select(&release(), "1.0.0").unwrap().is_some());
}

#[test]
fn release_selection_rejects_archives_urls_missing_integrity_and_duplicates() {
    let mut r = release();
    r.assets[0].name = "DEAS_linux.tar.zst".into();
    assert!(select(&r, "1.0.0").is_err());
    for url in [
        "http://github.com/darksidewalker/DEAS/releases/download/v999.0.0/deas-linux-amd64",
        "https://github.com/other/DEAS/releases/download/v999.0.0/deas-linux-amd64",
        "https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/../deas-linux-amd64",
        "https://evil.example/deas-linux-amd64",
    ] {
        let mut r = release();
        r.assets[0].browser_download_url = url.into();
        assert!(select(&r, "1.0.0").is_err());
    }
    for digest in [
        None,
        Some("sha256:bad".into()),
        Some(format!("sha256:{}", "g".repeat(64))),
    ] {
        let mut r = release();
        r.assets[0].digest = digest;
        assert!(select(&r, "1.0.0").is_err());
    }
    for size in [0, 63, MAX_BINARY + 1] {
        let mut r = release();
        r.assets[0].size = size;
        assert!(select(&r, "1.0.0").is_err());
    }
    let mut r = release();
    r.assets[0].url = "https://api.github.com/repos/other/DEAS/releases/assets/1".into();
    assert!(select(&r, "1.0.0").is_err());
    let mut r = release();
    r.assets[0].id = 0;
    assert!(select(&r, "1.0.0").is_err());
    let mut r = release();
    r.assets.push(asset(&binary()));
    assert!(select(&r, "1.0.0").is_err());
    let mut r = release();
    r.prerelease = true;
    assert!(select(&r, "1.0.0").is_err());
    let mut r = release();
    r.draft = true;
    assert!(select(&r, "1.0.0").is_err());
}

fn named(name: &str, bytes: &[u8]) -> Asset {
    let mut a = asset(bytes);
    a.name = name.into();
    a.browser_download_url =
        format!("https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/{name}");
    a
}
fn gzipped_binary() -> Vec<u8> {
    let bytes = binary();
    tarball(&[("deas-linux-amd64", &bytes)])
}

#[test]
fn selection_prefers_the_packed_asset_and_accepts_raw_only_and_mixed_releases() {
    let packed = gzipped_binary();
    let mut both = release();
    both.assets.push(named("deas-linux-amd64.tar.gz", &packed));
    // Old updaters keep finding the raw file in the same release: it is still listed beside.
    assert!(both.assets.iter().any(|a| a.name == "deas-linux-amd64"));
    assert_eq!(
        select(&both, "1.0.0").unwrap().unwrap().name,
        "deas-linux-amd64.tar.gz"
    );
    // Mixed: Linux packed only for Linux, Windows still raw.
    both.assets.push(named("deas.exe", &pe()));
    assert_eq!(
        select_for(&both, "1.0.0", WINDOWS).unwrap().unwrap().name,
        "deas.exe"
    );
    both.assets.push(named("deas-windows-amd64.7z", &pe()));
    assert_eq!(
        select_for(&both, "1.0.0", WINDOWS).unwrap().unwrap().name,
        "deas-windows-amd64.7z"
    );
    // ARM64 has no packed asset and never takes the x86-64 archive.
    assert!(select_for(&both, "1.0.0", WINDOWS_ARM64).is_err());
    // Releases from before packing hold only the raw file.
    assert_eq!(
        select(&release(), "1.0.0").unwrap().unwrap().name,
        "deas-linux-amd64"
    );
    // A packed asset gets the same URL, digest and ambiguity checks; no silent raw fallback.
    for breakage in ["digest", "url", "duplicate"] {
        let mut r = release();
        let mut a = named("deas-linux-amd64.tar.gz", &packed);
        match breakage {
            "digest" => a.digest = None,
            "url" => {
                a.browser_download_url =
                    "https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/deas-linux-amd64"
                        .into()
            }
            _ => r.assets.push(named("deas-linux-amd64.tar.gz", &packed)),
        }
        r.assets.push(a);
        assert!(select(&r, "1.0.0").is_err(), "{breakage}");
    }
}

#[test]
fn a_packed_asset_is_verified_before_unpacking_and_checked_after() {
    let install = |bytes: &[u8], published: &Asset| {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        let result = install_as(
            &mut file,
            bytes.len() as u64,
            published,
            Format::Elf,
            "deas-linux-amd64",
        );
        use std::io::{Read, Seek};
        let mut left = Vec::new();
        file.rewind().unwrap();
        file.read_to_end(&mut left).unwrap();
        (result, left)
    };
    let packed = gzipped_binary();
    let published = named("deas-linux-amd64.tar.gz", &packed);
    let (result, installed) = install(&packed, &published);
    assert_eq!(installed, binary());
    // The reported digest is the executable's: the Windows swap re-hashes the installed file.
    assert_eq!(
        result.unwrap(),
        format!("sha256:{:x}", Sha256::digest(binary()))
    );
    // Digest mismatch: nothing is unpacked.
    let other = named(
        "deas-linux-amd64.tar.gz",
        &[packed.clone(), vec![0]].concat(),
    );
    let mut mismatched = named("deas-linux-amd64.tar.gz", &packed);
    mismatched.digest = other.digest;
    let (result, left) = install(&packed, &mismatched);
    assert!(result.unwrap_err().contains("SHA-256"));
    assert_eq!(left, packed);
    // A correctly published archive of the wrong thing still fails the executable checks.
    let wrong = tarball(&[("deas-linux-amd64", &pe())]);
    let (result, _) = install(&wrong, &named("deas-linux-amd64.tar.gz", &wrong));
    assert!(result.unwrap_err().contains("ELF"));
    let extra = tarball(&[("deas-linux-amd64", &binary()), ("extra", b"x")]);
    let (result, _) = install(&extra, &named("deas-linux-amd64.tar.gz", &extra));
    assert!(result.unwrap_err().contains("exactly one"));
    // Packing comes from the bytes: a raw-named asset that is packed still unpacks.
    let (result, installed) = install(&packed, &asset(&packed));
    assert!(result.is_ok());
    assert_eq!(installed, binary());
}

#[test]
fn a_packed_windows_asset_passes_the_pe_check_after_unpacking() {
    let bytes = include_bytes!("app_update_fixtures/deas-windows-amd64.7z");
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    install_as(
        &mut file,
        bytes.len() as u64,
        &named("deas-windows-amd64.7z", bytes),
        Format::Pe,
        "deas.exe",
    )
    .unwrap();
    assert_eq!(file.metadata().unwrap().len(), 512);
}

#[test]
fn asset_redirects_are_https_fixed_hosts_without_credentials() {
    for good in [
        "https://github.com/a",
        "https://release-assets.githubusercontent.com/a?sig=secret",
        "https://objects.githubusercontent.com/a",
    ] {
        assert!(allowed_url(&Url::parse(good).unwrap()));
    }
    for bad in [
        "http://github.com/a",
        "https://github.com.evil.example/a",
        "https://user:secret@github.com/a",
        "https://github.com:444/a",
        "https://api.github.com/a",
        "https://127.0.0.1/a",
        "file:///a",
        "https://github.com/a#fragment",
    ] {
        assert!(!allowed_url(&Url::parse(bad).unwrap()), "{bad}");
    }
}

#[test]
fn bytes_require_size_digest_and_correct_elf() {
    let bytes = binary();
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&bytes).unwrap();
    assert!(validate_binary(&mut file, bytes.len() as u64, &asset(&bytes)).is_ok());
    assert!(validate_binary(&mut file, 1, &asset(&bytes)).is_err());
    let mut corrupt = bytes.clone();
    corrupt[100] = 1;
    assert!(validate_binary(&mut file, bytes.len() as u64, &asset(&corrupt)).is_err());
    for i in [0, 4, 5, 16, 18] {
        let mut wrong = bytes.clone();
        wrong[i] = 99;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&wrong).unwrap();
        assert!(validate_binary(&mut file, wrong.len() as u64, &asset(&wrong)).is_err());
    }
}

#[tokio::test]
async fn denied_consent_is_logged_without_execution() {
    let error = execute(false, &crate::auth::AuthState::default())
        .await
        .unwrap_err();
    assert!(error.contains("confirmation"));
    assert!(crate::logs::native_logs(0)
        .iter()
        .any(|entry| entry.text == format!("ERROR: app-update: {error}")
            && entry.source == crate::logs::Source::Deas));
}

#[test]
fn unsupported_platform_blocks_only_a_newer_release() {
    // Up to date: nothing to replace, so backend updates may proceed.
    assert_eq!(unsupported(None), Ok(false));
    let error = unsupported(Some("v9.9.9".into())).unwrap_err();
    assert!(error.contains("v9.9.9") && error.contains("unsupported"));
}

fn pe() -> Vec<u8> {
    let mut bytes = vec![0u8; 512];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 0x80;
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
    bytes[0x96..0x98].copy_from_slice(&0x0022u16.to_le_bytes());
    bytes[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
    bytes
}

#[test]
fn windows_asset_is_the_raw_pe32_plus_x64_exe() {
    let exe = pe();
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&exe).unwrap();
    assert!(validate_as(&mut file, exe.len() as u64, &asset(&exe), Format::Pe).is_ok());
    // ELF must not pass as PE, nor PE as ELF.
    assert!(validate_as(&mut file, exe.len() as u64, &asset(&exe), Format::Elf).is_err());
    let elf = binary();
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&elf).unwrap();
    assert!(validate_as(&mut file, elf.len() as u64, &asset(&elf), Format::Pe).is_err());
    // Wrong signature, machine (ARM64), DLL flag, PE32 magic, out-of-range header offset.
    for (offset, value) in [
        (0x80, b'X'),
        (0x84, 0x64),
        (0x97, 0x20),
        (0x99, 0x01),
        (61, 0x40),
    ] {
        let mut wrong = exe.clone();
        wrong[offset] = value;
        if offset == 0x84 {
            wrong[0x85] = 0xaa;
        }
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&wrong).unwrap();
        assert!(
            validate_as(&mut file, wrong.len() as u64, &asset(&wrong), Format::Pe).is_err(),
            "{offset:#x}"
        );
    }

    let mut windows = asset(&exe);
    windows.name = "deas.exe".into();
    windows.browser_download_url =
        "https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/deas.exe".into();
    let mut both = release();
    both.assets.push(windows);
    assert_eq!(
        select_for(&both, "1.0.0", WINDOWS).unwrap().unwrap().name,
        "deas.exe"
    );
    assert_eq!(
        select(&both, "1.0.0").unwrap().unwrap().name,
        "deas-linux-amd64"
    );
    assert!(select_for(&release(), "1.0.0", WINDOWS)
        .err()
        .unwrap()
        .contains("Windows x86_64"));
    let mut spoofed = both;
    spoofed.assets[1].browser_download_url =
        "https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/deas-linux-amd64".into();
    assert!(select_for(&spoofed, "1.0.0", WINDOWS).is_err());
}

fn pe_arm64() -> Vec<u8> {
    let mut bytes = vec![0u8; 512];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 0x80;
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&0xAA64u16.to_le_bytes());
    bytes[0x96..0x98].copy_from_slice(&0x0022u16.to_le_bytes());
    bytes[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
    bytes
}

#[test]
fn windows_arm64_asset_is_the_raw_pe32_plus_arm64_exe() {
    let exe = pe_arm64();
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&exe).unwrap();
    assert!(validate_as(&mut file, exe.len() as u64, &asset(&exe), Format::PeArm64).is_ok());
    // x86-64 PE must not pass as ARM64, nor ARM64 as x86-64.
    let mut x64 = exe.clone();
    x64[0x84] = 0x64;
    x64[0x85] = 0x86;
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&x64).unwrap();
    assert!(validate_as(&mut file, x64.len() as u64, &asset(&x64), Format::PeArm64).is_err());
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&exe).unwrap();
    assert!(validate_as(&mut file, exe.len() as u64, &asset(&exe), Format::Pe).is_err());
    // ELF must not pass as PE32+ ARM64.
    let elf = binary();
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&elf).unwrap();
    assert!(validate_as(&mut file, elf.len() as u64, &asset(&elf), Format::PeArm64).is_err());
    // Wrong signature, DLL flag, PE32 magic, out-of-range header offset.
    for (offset, value) in [(0x80, b'X'), (0x97, 0x20), (0x99, 0x01), (61, 0x40)] {
        let mut wrong = exe.clone();
        wrong[offset] = value;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&wrong).unwrap();
        assert!(
            validate_as(
                &mut file,
                wrong.len() as u64,
                &asset(&wrong),
                Format::PeArm64
            )
            .is_err(),
            "{offset:#x}"
        );
    }

    let mut windows = asset(&exe);
    windows.name = "deas-windows-arm64.exe".into();
    windows.browser_download_url =
        "https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/deas-windows-arm64.exe"
            .into();
    let mut both = release();
    both.assets.push(windows);
    assert_eq!(
        select_for(&both, "1.0.0", WINDOWS_ARM64)
            .unwrap()
            .unwrap()
            .name,
        "deas-windows-arm64.exe"
    );
    assert!(select_for(&release(), "1.0.0", WINDOWS_ARM64)
        .err()
        .unwrap()
        .contains("Windows ARM64"));
    let mut spoofed = both;
    spoofed.assets[1].browser_download_url =
        "https://github.com/darksidewalker/DEAS/releases/download/v999.0.0/deas-linux-amd64".into();
    assert!(select_for(&spoofed, "1.0.0", WINDOWS_ARM64).is_err());
}

#[test]
fn self_update_support_matches_the_replacement_platform() {
    if std::env::var_os("APPIMAGE").is_none() && std::env::var_os("APPDIR").is_none() {
        assert_eq!(
            self_update_supported(),
            cfg!(all(target_os = "linux", target_arch = "x86_64"))
                || cfg!(all(
                    windows,
                    any(target_arch = "x86_64", target_arch = "aarch64")
                ))
        );
    }
}

#[tokio::test]
async fn streamed_transfer_checks_size_digest_status_and_redirects() {
    use std::{io::Read, net::TcpListener};
    async fn attempt(
        status: &str,
        body: Vec<u8>,
        expected: Vec<u8>,
        extra: &str,
    ) -> Result<(), String> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let status = status.to_string();
        let extra = extra.to_string();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).unwrap() > 0);
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
                body.len()
            );
            let _ = socket.write_all(header.as_bytes());
            let _ = socket.write_all(&body);
        });
        let mut a = asset(&expected);
        a.url = format!("http://{address}/binary");
        let mut file = tempfile::tempfile().unwrap();
        let result = download(
            &client().unwrap(),
            &a,
            &mut file,
            &crate::auth::AuthState::default(),
        )
        .await;
        server.join().unwrap();
        result
    }
    let bytes = binary();
    assert!(attempt("200 OK", bytes.clone(), bytes.clone(), "")
        .await
        .is_ok());
    let packed = gzipped_binary();
    assert!(attempt("200 OK", packed.clone(), packed.clone(), "")
        .await
        .is_ok());
    let mut corrupt = bytes.clone();
    corrupt[100] = 5;
    assert!(attempt("200 OK", corrupt, bytes.clone(), "")
        .await
        .unwrap_err()
        .contains("SHA-256"));
    assert!(attempt("200 OK", vec![0; 129], bytes.clone(), "")
        .await
        .is_err());
    assert!(attempt("200 OK", vec![0; 100], bytes.clone(), "")
        .await
        .is_err());
    assert!(attempt("403 Forbidden", vec![], bytes.clone(), "")
        .await
        .unwrap_err()
        .contains("403"));
    assert!(attempt(
        "302 Found",
        vec![],
        bytes.clone(),
        "Location: http://127.0.0.1:9/secret\r\n"
    )
    .await
    .is_err());
}

#[test]
fn documentation_archive_uses_its_own_accept_type_and_host() {
    let codeload =
        Url::parse("https://codeload.github.com/darksidewalker/DEAS/legacy.tar.gz/refs/heads/main")
            .unwrap();
    assert_eq!(Payload::Archive.accept(), "application/vnd.github+json");
    assert_eq!(Payload::Asset.accept(), "application/octet-stream");
    assert!(Payload::Archive.may_redirect_to(&codeload));
    // The archive host never becomes a source of executables.
    assert!(!Payload::Asset.may_redirect_to(&codeload));
    assert!(!Payload::Metadata.may_redirect_to(&codeload));
    for bad in [
        "http://codeload.github.com/x",
        "https://codeload.github.com:444/x",
        "https://user@codeload.github.com/x",
        "https://codeload.github.com.example.invalid/x",
    ] {
        assert!(
            !Payload::Archive.may_redirect_to(&Url::parse(bad).unwrap()),
            "{bad}"
        );
    }
}

#[test]
fn docs_refresh_reads_the_commit_past_githubs_global_header() {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (kind, name, body) in [
        (
            tar::EntryType::XGlobalHeader,
            "pax_global_header",
            b"17 comment=abcdef\n".as_slice(),
        ),
        (
            tar::EntryType::Regular,
            "o-r-abc1234/docs/README.md",
            b"# One".as_slice(),
        ),
    ] {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(kind);
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        builder.append_data(&mut header, name, body).unwrap();
    }
    let bytes = builder.into_inner().unwrap().finish().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (files, commit) = extract_docs(&bytes, &dir.path().join("docs")).unwrap();
    assert_eq!((files, commit.as_str()), (1, "abc1234"));
}

#[test]
fn refusals_mention_a_token_only_where_it_matters() {
    use reqwest::StatusCode;
    assert!(refused(StatusCode::UNAUTHORIZED).contains("rejected the saved token"));
    assert!(refused(StatusCode::FORBIDDEN).contains("limiting requests"));
    for status in [
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        StatusCode::NOT_FOUND,
        StatusCode::BAD_GATEWAY,
    ] {
        assert!(!refused(status).contains("token"), "{status}");
    }
}

#[tokio::test]
#[ignore = "Downloads the actual public repository archive, without a token, into scratch"]
async fn live_documentation_refresh_works_without_a_token() {
    let auth = crate::auth::AuthState::default();
    let bytes = docs_tarball(&client().unwrap(), &auth).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    let (files, commit) = extract_docs(&bytes, &docs).unwrap();
    assert!(docs.join("README.md").is_file());
    assert!(
        commit.len() >= 7 && commit.chars().all(|c| c.is_ascii_hexdigit()),
        "{commit}"
    );
    eprintln!("{files} documentation files at {commit}");
}

#[tokio::test]
async fn credentials_are_rejected_before_any_foreign_request() {
    let result = response(
        &client().unwrap(),
        "http://127.0.0.1:9/fixture",
        128,
        Some(reqwest::header::HeaderValue::from_static(
            "Bearer fixture-secret",
        )),
        Payload::Asset,
    )
    .await;
    let error = result.unwrap_err();
    assert!(error.contains("exact GitHub API origin"));
    assert!(!error.contains("fixture-secret"));
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
#[tokio::test]
#[ignore = "Reads the actual latest release; never downloads or installs"]
async fn live_unsupported_platform_reads_latest_release() {
    let auth = crate::auth::AuthState::default();
    if let Ok(token) = std::env::var("DEAS_LIVE_GITHUB_TOKEN") {
        auth.set("github", token, false).unwrap();
    }
    eprintln!("native_app_update -> {:?}", execute(true, &auth).await);
}

#[tokio::test]
#[ignore = "Downloads the actual public release executable into scratch; never installs it"]
async fn live_latest_release_binary_verifies_without_installing() {
    let client = client().unwrap();
    let auth = crate::auth::AuthState::default();
    if let Ok(token) = std::env::var("DEAS_LIVE_GITHUB_TOKEN") {
        auth.set("github", token, false).unwrap();
    }
    let release = latest(&client, &auth).await.unwrap();
    let asset = select(&release, "0.0.0").unwrap().unwrap();
    let mut file = tempfile::tempfile().unwrap();
    download(&client, asset, &mut file, &auth).await.unwrap();
    assert_eq!(file.metadata().unwrap().len(), asset.size);
    eprintln!(
        "Verified published {} / {} ({} bytes, {}) without replacement",
        release.tag_name,
        asset.name,
        asset.size,
        asset.digest.as_deref().unwrap()
    );
}

#[test]
fn a_cycle_fence_refuses_a_restart_at_entry() {
    let _gate = crate::resources::fence_test_gate();
    // §14.6/E14: restarting DEAS mid-cycle would kill the handoff in flight. The gate is the
    // first statement of `native_app_restart`; it is extracted here because the command itself
    // needs live Tauri states, and the gate answers without touching the ready flag.
    assert!(
        restart_fence_gate().is_ok(),
        "an open fence leaves restart exactly as shipped"
    );
    assert!(crate::resources::fence_claim(), "the cycle owns the fence");
    let error = restart_fence_gate().expect_err("restart waits behind the fence");
    crate::resources::fence_release();
    assert!(error.starts_with("CYCLE_FENCE:"), "{error}");
    assert!(error.contains("application restart"), "{error}");
}

#[test]
fn a_windows_restart_relaunches_the_swapped_executable_not_the_renamed_aside_one() {
    // Issue #64: after the rename swap the live image reports `<exe>.old`, so resolving "the current
    // executable" from the running process either relaunches the replaced build or, as measured on
    // the test PC, restarts at all.
    let installed = std::path::Path::new("deas-0371.exe");
    let renamed = std::path::Path::new("deas-0371.exe.old");
    assert_eq!(
        restart_executable(renamed, Some(installed)),
        installed,
        "the path the swap recorded wins over what the live image reports"
    );
    assert_eq!(
        restart_executable(renamed, None),
        installed,
        "with no record, a renamed-aside image still means the name beside it"
    );
    assert_eq!(
        restart_executable(installed, None),
        installed,
        "an ordinary restart keeps the running path"
    );
}

/// A gzipped tar with the given `name -> bytes` entries, as the GitHub tarball
/// endpoint answers it.
fn tarball(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let enc = flate2::write::GzEncoder::new(&mut buf, flate2::Compression::default());
        let mut ar = tar::Builder::new(enc);
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_path(name).unwrap();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            ar.append(&header, *data).unwrap();
        }
        ar.into_inner().unwrap().finish().unwrap();
    }
    buf
}

#[test]
fn docs_refresh_extracts_the_tree_and_prunes_only_what_it_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    // An adopted folder (`D:\AI` holding `ComfyUI`) can already have its own `docs`.
    std::fs::create_dir_all(docs.join("Letters")).unwrap();
    std::fs::write(docs.join("Letters/tax 2026.docx"), b"mine").unwrap();
    std::fs::write(dir.path().join("outside.md"), b"mine").unwrap();
    let first = tarball(&[
        ("owner-repo-abc1233/docs/stale.md", b"gone".as_slice()),
        ("owner-repo-abc1233/docs/old/B.md", b"gone too".as_slice()),
    ]);
    super::extract_docs(&first, &docs).unwrap();
    assert!(docs.join("stale.md").exists() && docs.join("old/B.md").exists());
    // A damaged list never reaches outside the folder.
    let list = docs.join(super::DOCS_LIST);
    let text = std::fs::read_to_string(&list).unwrap();
    std::fs::write(&list, text.replacen('[', "[\"../outside.md\",", 1)).unwrap();
    let bytes = tarball(&[
        ("owner-repo-abc1234/docs/A.md", b"# A".as_slice()),
        ("owner-repo-abc1234/docs/sub/B.md", b"# B".as_slice()),
        ("owner-repo-abc1234/src/x.rs", b"fn main(){}".as_slice()),
        ("owner-repo-abc1234/README.md", b"root".as_slice()),
    ]);
    let (files, commit) = super::extract_docs(&bytes, &docs).unwrap();
    assert_eq!(files, 2);
    assert_eq!(commit, "abc1234");
    assert_eq!(std::fs::read(docs.join("A.md")).unwrap(), b"# A");
    assert_eq!(
        std::fs::read(docs.join("sub").join("B.md")).unwrap(),
        b"# B"
    );
    assert!(!docs.join("src").exists(), "non-docs paths never land");
    assert!(!docs.join("stale.md").exists(), "stale files are pruned");
    assert!(!docs.join("old").join("B.md").exists());
    assert_eq!(
        std::fs::read(docs.join("Letters/tax 2026.docx")).unwrap(),
        b"mine"
    );
    assert!(dir.path().join("outside.md").exists());
}

#[test]
fn docs_refresh_sets_a_persons_file_of_the_same_name_aside() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    let aside = docs.join(super::DOCS_ASIDE);
    std::fs::create_dir_all(docs.join("sub")).unwrap();
    std::fs::write(docs.join("README.md"), b"mine").unwrap();
    std::fs::write(docs.join("sub/B.md"), b"mine too").unwrap();
    std::fs::write(docs.join("SAME.md"), b"# Same").unwrap();
    let read = |path: std::path::PathBuf| std::fs::read(path).unwrap();
    // No list yet: also an install from before the list, whose documents must refresh.
    let first = tarball(&[
        ("o-r-abc1233/docs/README.md", b"# One".as_slice()),
        ("o-r-abc1233/docs/sub/B.md", b"# B".as_slice()),
        ("o-r-abc1233/docs/SAME.md", b"# Same".as_slice()),
    ]);
    super::extract_docs(&first, &docs).unwrap();
    assert_eq!(read(docs.join("README.md")), b"# One");
    assert_eq!(read(aside.join("README.md")), b"mine");
    assert_eq!(read(aside.join("sub/B.md")), b"mine too");
    assert!(!aside.join("SAME.md").exists(), "an equal file is no loss");

    // From now on they are DEAS's own: refreshed in place, then pruned.
    let second = tarball(&[("o-r-abc1234/docs/README.md", b"# Two".as_slice())]);
    super::extract_docs(&second, &docs).unwrap();
    assert_eq!(read(docs.join("README.md")), b"# Two");
    assert!(!docs.join("sub/B.md").exists());
    assert_eq!(read(aside.join("README.md")), b"mine");
    assert_eq!(read(aside.join("sub/B.md")), b"mine too");

    // A second file of the person's never replaces the one already kept.
    std::fs::write(docs.join("sub/B.md"), b"mine again").unwrap();
    super::extract_docs(&first, &docs).unwrap();
    assert_eq!(read(aside.join("sub/B.md")), b"mine too");
    assert_eq!(read(aside.join("2/sub/B.md")), b"mine again");
}

#[test]
fn docs_refresh_keeps_a_file_renamed_only_in_letter_case() {
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("docs");
    let old = tarball(&[("o-r-abc1233/docs/Foo.md", b"old".as_slice())]);
    super::extract_docs(&old, &docs).unwrap();
    let new = tarball(&[("o-r-abc1234/docs/foo.md", b"new".as_slice())]);
    super::extract_docs(&new, &docs).unwrap();
    assert_eq!(std::fs::read(docs.join("foo.md")).unwrap(), b"new");
    assert!(!docs.join(super::DOCS_ASIDE).exists());
    let files = std::fs::read_dir(&docs).unwrap().count();
    assert_eq!(files, 2, "the document and the list");
}

#[test]
fn docs_refresh_without_a_tree_errors() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = tarball(&[("owner-repo-abc1234/src/x.rs", b"x".as_slice())]);
    assert!(super::extract_docs(&bytes, &dir.path().join("docs")).is_err());
}

#[test]
fn version_record_round_trips_and_falls_back_to_running() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deas-app.json");
    super::write_version(Some(&path), "v0.4.29");
    assert_eq!(super::read_version(Some(&path), "0.4.0"), "0.4.29");
    // After the restart, and after a newer DEAS was installed another way, nothing is waiting.
    assert_eq!(super::read_version(Some(&path), "0.4.29"), "0.4.29");
    assert_eq!(super::read_version(Some(&path), "0.4.30"), "0.4.30");
    // Records of earlier versions still hold the release tag.
    std::fs::write(&path, r#"{"version":"v0.4.29"}"#).unwrap();
    assert_eq!(super::read_version(Some(&path), "0.4.29"), "0.4.29");
    assert_eq!(super::read_version(Some(&path), "0.4.9"), "0.4.29");
    assert_eq!(
        super::read_version(Some(&dir.path().join("missing.json")), "0.4.0"),
        "0.4.0",
        "no record means the running build is the installed one"
    );
    assert_eq!(super::read_version(None, "0.4.0"), "0.4.0");
}
