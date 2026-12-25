use super::*;
use std::io::{Error, ErrorKind};

/// Stand-in for a drive without hard links or without a no-overwrite rename (exFAT, some network shares).
fn refused(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(Error::from(ErrorKind::Unsupported))
}
fn names(dir: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    ["film.mp4", "film-2.mp4", "film-3.mp4"]
        .into_iter()
        .map(|n| dir.join(n))
}

#[test]
fn a_finished_video_is_placed_on_a_drive_that_refuses_the_quick_way() {
    let d = tempfile::tempdir().unwrap();
    let partial = d.path().join(".film.partial.mp4");
    std::fs::write(&partial, b"finished video").unwrap();
    std::fs::write(d.path().join("film.mp4"), b"older film").unwrap();
    let made = publish_with(&partial, names(d.path()), &refused);
    assert_eq!(made, Some(d.path().join("film-2.mp4")));
    assert_eq!(std::fs::read(made.unwrap()).unwrap(), b"finished video");
    assert_eq!(
        std::fs::read(d.path().join("film.mp4")).unwrap(),
        b"older film",
        "an existing file is never replaced"
    );
    assert!(!partial.exists());
}

#[test]
fn a_video_that_cannot_be_placed_is_kept() {
    let d = tempfile::tempdir().unwrap();
    let partial = d.path().join(".film.partial.mp4");
    std::fs::write(&partial, b"finished video").unwrap();
    let nowhere = d.path().join("missing folder");
    assert_eq!(publish_with(&partial, names(&nowhere), &refused), None);
    assert_eq!(std::fs::read(&partial).unwrap(), b"finished video");
}

#[test]
fn the_quick_way_takes_the_first_free_name_and_leaves_nothing_behind() {
    let d = tempfile::tempdir().unwrap();
    let partial = d.path().join(".film.partial.mp4");
    std::fs::write(&partial, b"finished video").unwrap();
    std::fs::write(d.path().join("film.mp4"), b"older film").unwrap();
    assert_eq!(
        publish(&partial, names(d.path())),
        Some(d.path().join("film-2.mp4"))
    );
    assert_eq!(
        std::fs::read(d.path().join("film.mp4")).unwrap(),
        b"older film"
    );
    assert!(!partial.exists());
    // Every name taken: nothing is replaced and the finished file is kept.
    std::fs::write(&partial, b"another").unwrap();
    std::fs::write(d.path().join("film-3.mp4"), b"x").unwrap();
    assert_eq!(publish(&partial, names(d.path())), None);
    assert_eq!(std::fs::read(&partial).unwrap(), b"another");
}

#[test]
fn every_run_gets_a_partial_name_of_its_own() {
    let d = Path::new("folder");
    let (one, two) = (
        partial(d, "grid-video", "mp4"),
        partial(d, "grid-video", "mp4"),
    );
    assert_ne!(one, two);
    assert_eq!(one.extension().unwrap(), "mp4");
}
