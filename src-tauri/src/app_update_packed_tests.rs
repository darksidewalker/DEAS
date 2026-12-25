use super::*;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter};

const NAME: &str = "deas-linux-amd64";
const LIMIT: u64 = 4096;

fn payload() -> Vec<u8> {
    (0..300u32).map(|i| (i % 251) as u8).collect()
}

/// Unpack `bytes` as a downloaded asset, returning what landed in the staged file.
fn run(bytes: &[u8], limit: u64) -> Result<Vec<u8>, String> {
    let mut archive = tempfile::tempfile().unwrap();
    archive.write_all(bytes).unwrap();
    let mut out = tempfile::tempfile().unwrap();
    let kind = packing(bytes).expect("fixture must look packed");
    unpack(kind, &mut archive, NAME, &mut out, limit)?;
    let mut written = Vec::new();
    out.seek(SeekFrom::Start(0)).unwrap();
    out.read_to_end(&mut written).unwrap();
    Ok(written)
}

/// One tar record with a raw name, so hostile names the builder refuses can be written too.
fn record(tar: &mut Vec<u8>, name: &str, kind: tar::EntryType, data: &[u8]) {
    let mut header = tar::Header::new_gnu();
    header.as_mut_bytes()[..name.len()].copy_from_slice(name.as_bytes());
    header.set_entry_type(kind);
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    tar.extend_from_slice(header.as_bytes());
    tar.extend_from_slice(data);
    tar.resize(tar.len().next_multiple_of(512), 0);
}
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(data).unwrap();
    enc.finish().unwrap()
}
fn tar_of(entries: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
    let mut tar = Vec::new();
    for (name, kind, data) in entries {
        record(&mut tar, name, *kind, data);
    }
    tar.resize(tar.len() + 1024, 0);
    gzip(&tar)
}

/// A 7z with the given entries; `None` data makes a directory.
fn seven(entries: &[(ArchiveEntry, Option<&[u8]>)]) -> Vec<u8> {
    let mut writer = ArchiveWriter::new(std::io::Cursor::new(Vec::new())).unwrap();
    for (entry, data) in entries {
        writer.push_archive_entry(entry.clone(), *data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}
fn file(name: &str) -> ArchiveEntry {
    ArchiveEntry::new_file(name)
}

#[test]
fn packing_is_told_by_magic_bytes_only() {
    assert_eq!(packing(&[0x1f, 0x8b, 8, 0]), Some(Packing::TarGz));
    assert_eq!(packing(b"7z\xbc\xaf\x27\x1c\x00"), Some(Packing::SevenZ));
    for raw in [&b"\x7fELF"[..], b"MZ\x90\x00", b"PK\x03\x04", b"7z", b""] {
        assert_eq!(packing(raw), None, "{raw:?}");
    }
}

#[test]
fn one_expected_file_unpacks_from_both_formats() {
    let data = payload();
    let tar = tar_of(&[(NAME, tar::EntryType::Regular, &data)]);
    assert_eq!(run(&tar, LIMIT).unwrap(), data);
    let archive = seven(&[(file(NAME), Some(&data))]);
    assert_eq!(run(&archive, LIMIT).unwrap(), data);
}

#[test]
fn tar_gz_rejects_extra_entries_paths_links_and_directories() {
    use tar::EntryType::*;
    let data = payload();
    for name in [
        "deas",
        "../deas-linux-amd64",
        "./deas-linux-amd64",
        "/deas-linux-amd64",
        "bin/deas-linux-amd64",
        "deas-linux-amd64/",
    ] {
        let error = run(&tar_of(&[(name, Regular, &data)]), LIMIT).unwrap_err();
        assert!(error.contains("exactly one plain file"), "{name}: {error}");
    }
    for kind in [Symlink, Link, Directory, Fifo, Char] {
        let error = run(&tar_of(&[(NAME, kind, b"")]), LIMIT).unwrap_err();
        assert!(
            error.contains("exactly one plain file"),
            "{kind:?}: {error}"
        );
    }
    for extra in [NAME, "README", "../escape"] {
        let tar = tar_of(&[(NAME, Regular, &data), (extra, Regular, b"x")]);
        assert!(
            run(&tar, LIMIT).unwrap_err().contains("exactly one"),
            "{extra}"
        );
    }
    // A symlink after the good file is just as much an extra entry.
    let tar = tar_of(&[(NAME, Regular, &data), ("link", Symlink, b"")]);
    assert!(run(&tar, LIMIT).unwrap_err().contains("exactly one"));
    assert!(run(&tar_of(&[]), LIMIT)
        .unwrap_err()
        .contains("exactly one"));
}

#[test]
fn tar_gz_bounds_bombs_and_detects_damage() {
    use tar::EntryType::*;
    let big = vec![0u8; 1024 * 1024];
    let error = run(&tar_of(&[(NAME, Regular, &big)]), LIMIT).unwrap_err();
    assert!(error.contains("exceeds size limit"), "{error}");
    // A small entry followed by gigabytes-worth of padding (here: just past the bound).
    let mut tar = Vec::new();
    record(&mut tar, NAME, Regular, &payload());
    tar.resize(tar.len() + 1024 + 2 * 1024 * 1024, 0);
    let error = run(&gzip(&tar), LIMIT).unwrap_err();
    assert!(error.contains("beyond the size limit"), "{error}");
    // An oversized long-name record is cut off by the same bound before it can fill memory.
    let mut tar = Vec::new();
    record(
        &mut tar,
        "././@LongLink",
        GNULongName,
        &vec![b'a'; 2 * 1024 * 1024],
    );
    record(&mut tar, NAME, Regular, &payload());
    assert!(run(&gzip(&tar), LIMIT).is_err());

    let good = tar_of(&[(NAME, Regular, &payload())]);
    assert!(run(&good[..good.len() / 2], LIMIT).is_err(), "truncated");
    let mut corrupt = good.clone();
    let checksum = corrupt.len() - 6;
    corrupt[checksum] ^= 0xff;
    assert!(run(&corrupt, LIMIT).is_err(), "bad gzip checksum");
}

#[test]
fn seven_z_rejects_extra_entries_paths_links_and_directories() {
    let data = payload();
    for name in [
        "deas",
        "../deas-linux-amd64",
        "./deas-linux-amd64",
        "/deas-linux-amd64",
        "bin/deas-linux-amd64",
        "bin\\deas-linux-amd64",
    ] {
        let error = run(&seven(&[(file(name), Some(&data))]), LIMIT).unwrap_err();
        assert!(error.contains("exactly one plain file"), "{name}: {error}");
    }
    let two = seven(&[(file(NAME), Some(&data)), (file("extra"), Some(&data))]);
    assert!(run(&two, LIMIT).unwrap_err().contains("exactly one"));
    let dir = seven(&[(ArchiveEntry::new_directory(NAME), None)]);
    assert!(run(&dir, LIMIT).unwrap_err().contains("exactly one"));
    let empty = seven(&[]);
    assert!(run(&empty, LIMIT).unwrap_err().contains("exactly one"));
    // Unix symlink/FIFO modes as 7-Zip stores them, a Windows reparse point, a directory bit.
    for attributes in [0xA1FF_8000u32, 0x11FF_8000, 0x400, 0x10] {
        let mut entry = file(NAME);
        entry.has_windows_attributes = true;
        entry.windows_attributes = attributes;
        let error = run(&seven(&[(entry, Some(&data))]), LIMIT).unwrap_err();
        assert!(error.contains("exactly one"), "{attributes:#x}: {error}");
    }
    // A plain Unix file mode and the archive bit are what 7-Zip writes for a normal file.
    let mut entry = file(NAME);
    entry.has_windows_attributes = true;
    entry.windows_attributes = 0x81ED_8020;
    assert_eq!(run(&seven(&[(entry, Some(&data))]), LIMIT).unwrap(), data);
}

#[test]
fn seven_z_bounds_bombs_and_detects_damage() {
    let big = vec![0u8; 1024 * 1024];
    let error = run(&seven(&[(file(NAME), Some(&big))]), LIMIT).unwrap_err();
    assert!(error.contains("exceeds size limit"), "{error}");
    let good = seven(&[(file(NAME), Some(&payload()))]);
    assert!(run(&good[..good.len() / 2], LIMIT).is_err(), "truncated");
    // Past the 32-byte start header lies the packed data: its damage must not pass the checksum.
    let mut corrupt = good.clone();
    corrupt[40] ^= 0xff;
    assert!(run(&corrupt, LIMIT).is_err(), "corrupt data");
    let mut garbage = SEVEN_Z.to_vec();
    garbage.resize(200, 0x55);
    assert!(run(&garbage, LIMIT).is_err());
}

/// Written by the real tools with the flags `build-linux.sh --release` uses.
#[test]
fn archives_from_gnu_tar_and_7zip_unpack() {
    for (bytes, name, magic, size) in [
        (
            &include_bytes!("app_update_fixtures/deas-linux-amd64.tar.gz")[..],
            "deas-linux-amd64",
            &b"\x7fELF"[..],
            128,
        ),
        (
            &include_bytes!("app_update_fixtures/deas-windows-amd64.7z")[..],
            "deas.exe",
            &b"MZ"[..],
            512,
        ),
    ] {
        let mut archive = tempfile::tempfile().unwrap();
        archive.write_all(bytes).unwrap();
        let mut out = tempfile::tempfile().unwrap();
        unpack(packing(bytes).unwrap(), &mut archive, name, &mut out, LIMIT).unwrap();
        let mut written = Vec::new();
        out.seek(SeekFrom::Start(0)).unwrap();
        out.read_to_end(&mut written).unwrap();
        assert_eq!(written.len(), size, "{name}");
        assert!(written.starts_with(magic), "{name}");
    }
}

/// Release gate: `DEAS_RELEASE_DIR=<staged folder>` proves each staged archive holds its raw asset.
#[test]
#[ignore = "Needs a staged release folder in DEAS_RELEASE_DIR"]
fn staged_release_archives_unpack_to_the_raw_assets() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("DEAS_RELEASE_DIR").expect("set DEAS_RELEASE_DIR"),
    );
    let mut checked = 0;
    for (packed, raw) in [
        ("deas-linux-amd64.tar.gz", "deas-linux-amd64"),
        ("deas-windows-amd64.7z", "deas.exe"),
    ] {
        if !dir.join(packed).exists() {
            continue;
        }
        let mut archive = File::open(dir.join(packed)).unwrap();
        let mut header = [0; 6];
        archive.read_exact(&mut header).unwrap();
        let mut out = tempfile::tempfile().unwrap();
        unpack(
            packing(&header).unwrap(),
            &mut archive,
            raw,
            &mut out,
            256 * 1024 * 1024,
        )
        .unwrap();
        let mut written = Vec::new();
        out.seek(SeekFrom::Start(0)).unwrap();
        out.read_to_end(&mut written).unwrap();
        assert!(
            written == std::fs::read(dir.join(raw)).unwrap(),
            "{packed} does not hold {raw}"
        );
        eprintln!(
            "{packed}: {} bytes for {} raw",
            archive.metadata().unwrap().len(),
            written.len()
        );
        checked += 1;
    }
    assert!(checked > 0, "no packed asset in {}", dir.display());
}
