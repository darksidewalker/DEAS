//! Gives a finished video its final name without ever replacing a file. Hard links do not exist on exFAT drives and many network
//! shares, so the file is renamed where the system can refuse an existing name, and copied to a new file where it cannot.
use std::{
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
};

/// A name next to the finished video that no other run uses: a video kept because it could not be placed must survive the next try.
pub(crate) fn partial(folder: &Path, what: &str, ext: &str) -> PathBuf {
    folder.join(format!(
        ".{what}-{}.partial.{ext}",
        uuid::Uuid::new_v4().simple()
    ))
}

/// Moves `partial` to the first free name. When no way works the finished file stays where it is and `None` is returned.
pub(crate) fn publish(partial: &Path, names: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    publish_with(partial, names, &move_new)
}

fn publish_with(
    partial: &Path,
    names: impl Iterator<Item = PathBuf>,
    quick: &dyn Fn(&Path, &Path) -> Result<()>,
) -> Option<PathBuf> {
    for name in names {
        let placed = quick(partial, &name).or_else(|e| match e.kind() {
            ErrorKind::AlreadyExists => Err(e),
            _ => copy_new(partial, &name),
        });
        match placed {
            Ok(()) => return Some(name),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => break,
        }
    }
    crate::logs::push(
        crate::logs::Source::Deas,
        "WARN: a finished video could not be given its final name; it was kept in the target folder as a hidden .partial file",
    );
    None
}

#[cfg(windows)]
fn move_new(from: &Path, to: &Path) -> Result<()> {
    crate::win::rename_no_replace(from, to).map_err(|_| {
        Error::from(if to.symlink_metadata().is_ok() {
            ErrorKind::AlreadyExists
        } else {
            ErrorKind::Other
        })
    })
}
#[cfg(not(windows))]
fn move_new(from: &Path, to: &Path) -> Result<()> {
    std::fs::hard_link(from, to)?;
    let _ = std::fs::remove_file(from);
    Ok(())
}

/// Copies into a file that did not exist before; a copy that breaks off is removed, the original stays.
fn copy_new(from: &Path, to: &Path) -> Result<()> {
    let mut source = std::fs::File::open(from)?;
    let mut target = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let copied = std::io::copy(&mut source, &mut target).and_then(|_| target.sync_all());
    drop((source, target));
    if let Err(e) = copied {
        let _ = std::fs::remove_file(to);
        // Never read as "the name is taken": the next name would only fail the same way.
        return Err(Error::other(e));
    }
    let _ = std::fs::remove_file(from);
    Ok(())
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
