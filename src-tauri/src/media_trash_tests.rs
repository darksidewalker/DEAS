#![cfg_attr(not(target_os = "linux"), allow(unused_imports))]
use super::*;
use std::fs;

#[cfg(target_os = "linux")]
fn setup() -> (tempfile::TempDir, PathBuf, Places) {
    let dir = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(dir.path()).unwrap();
    let root = base.join("Output");
    fs::create_dir_all(root.join("raw/People")).unwrap();
    let places = Places {
        home: Some(base.join("data/Trash")),
        top_dirs: false,
    };
    (dir, root, places)
}
#[cfg(target_os = "linux")]
fn put(path: &Path, bytes: &[u8]) -> String {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    path.to_str().unwrap().to_owned()
}

#[cfg(target_os = "linux")]
#[test]
fn trashes_into_the_home_trash_with_spec_records_and_numbered_names() {
    let (_dir, root, places) = setup();
    let trash_dir = places.home.clone().unwrap();
    let first = put(&root.join("raw/People/a b ü.png"), b"one");
    let report = trash(
        std::slice::from_ref(&root),
        std::slice::from_ref(&first),
        &places,
    )
    .unwrap();
    assert_eq!(report.trashed, vec![first.clone()]);
    assert!(!Path::new(&first).exists());
    assert_eq!(fs::read(trash_dir.join("files/a b ü.png")).unwrap(), b"one");
    let info = fs::read_to_string(trash_dir.join("info/a b ü.png.trashinfo")).unwrap();
    assert!(info.starts_with("[Trash Info]\nPath="), "{info}");
    assert!(info.contains(&format!("Path={}\n", linux::test_encode(Path::new(&first)))));
    assert!(info.contains("%20") && info.contains("%C3%BC"), "{info}");
    assert!(info
        .lines()
        .any(|l| l.len() == "DeletionDate=2026-12-17T10:00:00".len()
            && l.starts_with("DeletionDate=")));
    // Same name again: numbered, the first trashed copy is untouched.
    let again = put(&root.join("raw/People/a b ü.png"), b"two");
    trash(std::slice::from_ref(&root), &[again], &places).unwrap();
    assert_eq!(fs::read(trash_dir.join("files/a b ü.png")).unwrap(), b"one");
    assert_eq!(
        fs::read(trash_dir.join("files/a b ü (1).png")).unwrap(),
        b"two"
    );
    assert!(trash_dir.join("info/a b ü (1).png.trashinfo").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn no_trash_means_unavailable_and_untouched_while_guards_still_fail_files() {
    let (_dir, root, _) = setup();
    let none = Places {
        home: None,
        top_dirs: false,
    };
    let file = put(&root.join("raw/x.png"), b"keep");
    let report = trash(
        std::slice::from_ref(&root),
        std::slice::from_ref(&file),
        &none,
    )
    .unwrap();
    assert_eq!(report.unavailable, vec![file.clone()]);
    assert!(report.trashed.is_empty() && report.failed.is_empty());
    assert_eq!(fs::read(&file).unwrap(), b"keep");
    // A sidecar is a real refusal (failed), never "unavailable".
    let (_dir2, root2, places) = setup();
    let guarded = put(&root2.join("raw/y.png"), b"y");
    fs::write(root2.join("raw/y.json"), b"{}").unwrap();
    assert!(trash(
        std::slice::from_ref(&root2),
        std::slice::from_ref(&guarded),
        &places
    )
    .is_err());
    assert!(Path::new(&guarded).exists());
    assert!(trash(&[root], &["/elsewhere/z.png".into()], &none).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn lists_only_owned_media_and_restores_without_overwriting() {
    let (_dir, root, places) = setup();
    let a = put(&root.join("raw/People/a.png"), b"a");
    let b = put(&root.join("raw/b.png"), b"b");
    trash(
        std::slice::from_ref(&root),
        &[a.clone(), b.clone()],
        &places,
    )
    .unwrap();
    // Foreign entries in the same trash (another app's file, a non-media file) are not listed.
    let trash_dir = places.home.clone().unwrap();
    fs::write(trash_dir.join("files/other.png"), b"o").unwrap();
    fs::write(
        trash_dir.join("info/other.png.trashinfo"),
        "[Trash Info]\nPath=/elsewhere/other.png\nDeletionDate=2099-01-01T00:00:00\n",
    )
    .unwrap();
    let entries = list(std::slice::from_ref(&root), &places);
    let mut originals: Vec<_> = entries.iter().map(|e| e.original.clone()).collect();
    originals.sort();
    assert_eq!(originals, vec![a.clone(), b.clone()]);
    assert!(entries.iter().all(|e| e.size == 1 && e.media == "image"));
    // Restore recreates the removed folder; an occupied name refuses and keeps the trashed copy.
    fs::remove_dir(root.join("raw/People")).unwrap();
    let id_a = entries.iter().find(|e| e.original == a).unwrap().id.clone();
    assert_eq!(
        restore(std::slice::from_ref(&root), &id_a, &places).unwrap(),
        a
    );
    assert_eq!(fs::read(&a).unwrap(), b"a");
    assert!(!Path::new(&id_a).exists());
    put(&root.join("raw/b.png"), b"new");
    let id_b = entries.iter().find(|e| e.original == b).unwrap().id.clone();
    assert!(restore(std::slice::from_ref(&root), &id_b, &places).is_err());
    assert_eq!(fs::read(&b).unwrap(), b"new");
    assert!(Path::new(&id_b).exists());
    // Ids outside the known trash, or of foreign originals, are refused.
    assert!(restore(std::slice::from_ref(&root), "/tmp/x.png.trashinfo", &places).is_err());
    let foreign = trash_dir.join("info/other.png.trashinfo");
    assert!(restore(&[root], foreign.to_str().unwrap(), &places).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn trash_paths_round_trip_percent_encoding() {
    let path = Path::new("/data/Out/raw/a b%c ü#?.png");
    let encoded = linux::test_encode(path);
    assert_eq!(encoded, "/data/Out/raw/a%20b%25c%20%C3%BC%23%3F.png");
    assert_eq!(linux::test_decode(&encoded).unwrap(), path);
    assert!(linux::test_decode("/bad%2").is_none());
}

#[test]
fn commands_are_registered_and_permitted() {
    for command in [
        "native_media_trash",
        "native_media_trash_list",
        "native_media_trash_restore",
        "native_media_trash_open",
    ] {
        assert!(include_str!("../permissions/media.toml").contains(&format!("\"{command}\"")));
        assert!(include_str!("main.rs").contains(&format!("deas::{command},")));
    }
}
