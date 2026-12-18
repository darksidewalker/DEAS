use super::*;
use std::fs;

fn root() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    (dir, root)
}
fn file(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}
/// The real reference-repairing relocation of a restarted (empty) session.
fn with_jobs<'a>(
    jobs: &'a crate::jobs::Jobs,
    root: &Path,
) -> impl Fn(&Path, &dyn Fn() -> Result<PathBuf, String>) -> Result<PathBuf, String> + 'a {
    let root = root.to_path_buf();
    move |source, edit| jobs.relocate_media(&root, source, edit)
}

#[test]
fn moves_into_user_folders_with_suffix_on_collision_and_reports_failures() {
    let (_dir, root) = root();
    let jobs = crate::jobs::Jobs::default();
    let a = root.join("raw/image/a.png");
    let b = root.join("raw/b.png");
    file(&a, b"a");
    file(&b, b"b");
    file(&root.join("raw/Portraits/a.png"), b"existing");
    fs::write(root.join("raw/b.json"), b"{}").unwrap(); // sidecar blocks b
    let outside = root.parent().unwrap().join("outside.png");
    let report = move_many(
        &root,
        &[
            text(&a).unwrap(),
            text(&b).unwrap(),
            text(&outside).unwrap(),
        ],
        Path::new("raw/Portraits"),
        &with_jobs(&jobs, &root),
    );
    assert_eq!(
        report.moved,
        vec![Moved {
            old_path: text(&a).unwrap(),
            path: text(&root.join("raw").join("Portraits").join("a-1.png")).unwrap(),
            starred: false
        }]
    );
    assert_eq!(
        fs::read(root.join("raw/Portraits/a.png")).unwrap(),
        b"existing"
    );
    assert_eq!(fs::read(root.join("raw/Portraits/a-1.png")).unwrap(), b"a");
    assert_eq!(
        report
            .failed
            .iter()
            .map(|f| f.path.clone())
            .collect::<Vec<_>>(),
        vec![text(&b).unwrap(), text(&outside).unwrap()]
    );
    assert!(b.exists());
    // Into a missing starred subfolder: created, flagged starred; moving into its own folder is a no-op.
    let moved = move_many(
        &root,
        &[report.moved[0].path.clone()],
        Path::new("starred/Best"),
        &with_jobs(&jobs, &root),
    );
    assert_eq!(
        moved.moved[0].path,
        text(&root.join("starred").join("Best").join("a-1.png")).unwrap()
    );
    assert!(moved.moved[0].starred);
    let same = move_many(
        &root,
        &[moved.moved[0].path.clone()],
        Path::new("starred/Best"),
        &with_jobs(&jobs, &root),
    );
    assert_eq!(same.moved[0].path, same.moved[0].old_path);
}

#[test]
fn folder_paths_stay_below_raw_or_starred_with_plain_names() {
    let (_dir, root) = root();
    for bad in [
        "",
        "other",
        "raw/../x",
        "raw/.hidden",
        "raw/a:b",
        "raw/CON",
        "raw/x ",
    ] {
        assert!(relative_folder(&root, &root.join(bad)).is_err(), "{bad}");
    }
    // A backslash is a folder-name character only off Windows; on Windows it is a separator, so
    // `starred/a\b` is the plain, valid `starred/a/b` there and must not be rejected.
    #[cfg(not(windows))]
    assert!(
        relative_folder(&root, &root.join("starred/a\\b")).is_err(),
        "starred/a\\b"
    );
    assert!(
        relative_folder(&root, Path::new("raw/x")).is_err(),
        "relative"
    );
    assert!(relative_folder(&root, &root.parent().unwrap().join("raw")).is_err());
    assert_eq!(
        relative_folder(&root, &root.join("raw/Project 1/Shots")).unwrap(),
        Path::new("raw/Project 1/Shots")
    );
    assert_eq!(
        relative_folder(&root, &root.join("starred")).unwrap(),
        Path::new("starred")
    );
}

#[test]
fn creates_folders_once_without_replacing_anything() {
    let (_dir, root) = root();
    let made = create_folder(&root, &root.join("raw"), "Shots").unwrap();
    assert_eq!(made, root.join("raw/Shots"));
    assert!(made.is_dir());
    assert!(create_folder(&root, &root.join("raw"), "Shots").is_err());
    file(&root.join("raw/taken"), b"x");
    assert!(create_folder(&root, &root.join("raw"), "taken").is_err());
    assert!(create_folder(&root, &root.join("raw"), "a/b").is_err());
    assert!(create_folder(&root, &root, "loose").is_err());
    assert!(!root.join("loose").exists());
}

#[test]
fn rename_moves_nested_media_merges_and_keeps_non_media() {
    let (_dir, root) = root();
    let jobs = crate::jobs::Jobs::default();
    file(&root.join("raw/Old/one.png"), b"1");
    file(&root.join("raw/Old/deep/two.mp4"), b"2");
    let renamed = rename_folder(
        &root,
        &root.join("raw/Old"),
        "New",
        &with_jobs(&jobs, &root),
    )
    .unwrap();
    assert_eq!(renamed.path, text(&root.join("raw").join("New")).unwrap());
    assert_eq!(renamed.moved.len(), 2);
    assert!(renamed.failed.is_empty() && !renamed.left);
    assert_eq!(fs::read(root.join("raw/New/one.png")).unwrap(), b"1");
    assert_eq!(fs::read(root.join("raw/New/deep/two.mp4")).unwrap(), b"2");
    assert!(!root.join("raw/Old").exists());
    // Merge into an existing folder: collisions get a suffix, notes.txt keeps the old folder alive.
    file(&root.join("raw/Other/one.png"), b"other");
    file(&root.join("raw/Other/notes.txt"), b"keep");
    let merged = rename_folder(
        &root,
        &root.join("raw/Other"),
        "New",
        &with_jobs(&jobs, &root),
    )
    .unwrap();
    assert_eq!(merged.moved.len(), 1);
    assert!(merged.left);
    assert_eq!(fs::read(root.join("raw/New/one.png")).unwrap(), b"1");
    assert_eq!(fs::read(root.join("raw/New/one-1.png")).unwrap(), b"other");
    assert_eq!(fs::read(root.join("raw/Other/notes.txt")).unwrap(), b"keep");
    // Empty folders rename too; the fixed bases never do.
    fs::create_dir_all(root.join("starred/Empty")).unwrap();
    let empty = rename_folder(
        &root,
        &root.join("starred/Empty"),
        "Fresh",
        &with_jobs(&jobs, &root),
    )
    .unwrap();
    assert!(
        root.join("starred/Fresh").is_dir() && !root.join("starred/Empty").exists() && !empty.left
    );
    assert!(rename_folder(&root, &root.join("raw"), "x", &with_jobs(&jobs, &root)).is_err());
    assert!(rename_folder(
        &root,
        &root.join("raw/New"),
        "../x",
        &with_jobs(&jobs, &root)
    )
    .is_err());
}

#[test]
fn rename_refuses_oversized_folders_before_moving_anything() {
    let (_dir, root) = root();
    let jobs = crate::jobs::Jobs::default();
    for i in 0..=MAX_FOLDER_ENTRIES {
        file(&root.join(format!("raw/Big/{i}.png")), b"x");
    }
    assert!(rename_folder(
        &root,
        &root.join("raw/Big"),
        "Small",
        &with_jobs(&jobs, &root)
    )
    .is_err());
    assert_eq!(
        fs::read_dir(root.join("raw/Big")).unwrap().count(),
        MAX_FOLDER_ENTRIES + 1
    );
}

#[test]
fn commands_are_registered_and_permitted() {
    for command in [
        "native_media_move",
        "native_media_folder_create",
        "native_media_folder_rename",
    ] {
        assert!(include_str!("../permissions/media.toml").contains(&format!("\"{command}\"")));
        assert!(include_str!("main.rs").contains(&format!("deas::{command},")));
    }
}
