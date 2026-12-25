//! Packed release assets. A release may publish the executable inside a `.tar.gz` (Linux) or `.7z`
//! (Windows) beside the raw file. Packing is detected from the leading bytes, not the name, and only
//! after the published file matched its release size and digest. An archive must hold exactly one
//! plain file with the expected executable name; the caller then applies the same image checks and
//! replacement as for a raw asset.
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
};

const GZIP: &[u8] = &[0x1f, 0x8b];
const SEVEN_Z: &[u8] = &[0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c];
/// Room for tar headers, padding and the end marker around the one executable.
const TAR_OVERHEAD: u64 = 1024 * 1024;
/// Decoder memory for 7z (dictionary and header); `-mx=9` uses at most 64 MiB for one file this size.
#[cfg(any(test, windows))]
const SEVEN_Z_MEMORY_KB: usize = 128 * 1024;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Packing {
    TarGz,
    SevenZ,
}

/// `None` for a raw file.
pub(super) fn packing(header: &[u8]) -> Option<Packing> {
    if header.starts_with(GZIP) {
        Some(Packing::TarGz)
    } else if header.starts_with(SEVEN_Z) {
        Some(Packing::SevenZ)
    } else {
        None
    }
}

/// Write the single executable `entry` of `archive` to `out`, at most `limit` bytes.
pub(super) fn unpack(
    kind: Packing,
    archive: &mut File,
    entry: &str,
    out: &mut File,
    limit: u64,
) -> Result<(), String> {
    archive
        .seek(SeekFrom::Start(0))
        .map_err(|_| "Cannot read the update archive")?;
    match kind {
        Packing::TarGz => tar_gz(archive, entry, out, limit),
        #[cfg(any(test, windows))]
        Packing::SevenZ => seven_z(archive, entry, out, limit),
        #[cfg(not(any(test, windows)))]
        Packing::SevenZ => {
            Err("Release asset is a 7z archive, which this platform does not unpack".into())
        }
    }
}

fn unexpected(entry: &str) -> String {
    format!("Update archive must hold exactly one plain file named {entry}")
}

/// Copy the entry and require exactly the size the archive declared.
fn copy_entry(
    reader: &mut dyn Read,
    out: &mut dyn Write,
    declared: u64,
    limit: u64,
) -> Result<(), String> {
    if declared > limit {
        return Err("Update archive entry exceeds size limit".into());
    }
    let written = io::copy(&mut reader.take(declared + 1), out)
        .map_err(|_| "Cannot unpack the update archive")?;
    if written != declared {
        return Err("Update archive entry does not match its declared size".into());
    }
    Ok(())
}

fn tar_gz(archive: &mut File, entry: &str, out: &mut File, limit: u64) -> Result<(), String> {
    const UNREADABLE: &str = "Update archive is damaged or unreadable";
    // Bounds everything the decompressor may produce, including tar extension records.
    let stream = flate2::read::GzDecoder::new(archive).take(limit.saturating_add(TAR_OVERHEAD));
    let mut tar = tar::Archive::new(stream);
    {
        let mut entries = tar.entries().map_err(|_| UNREADABLE)?;
        let mut file = entries
            .next()
            .ok_or_else(|| unexpected(entry))?
            .map_err(|_| UNREADABLE)?;
        if !file.header().entry_type().is_file() || *file.path_bytes() != *entry.as_bytes() {
            return Err(unexpected(entry));
        }
        let declared = file.size();
        copy_entry(&mut file, out, declared, limit)?;
        match entries.next() {
            None => {}
            Some(Ok(_)) => return Err(unexpected(entry)),
            Some(Err(_)) => return Err(UNREADABLE.into()),
        }
    }
    // Reading to the end verifies the gzip checksum and shows a stream larger than the bound.
    let mut rest = tar.into_inner();
    io::copy(&mut rest, &mut io::sink()).map_err(|_| UNREADABLE)?;
    if rest.limit() == 0 {
        return Err("Update archive expands beyond the size limit".into());
    }
    Ok(())
}

#[cfg(any(test, windows))]
fn seven_z(archive: &mut File, entry: &str, out: &mut File, limit: u64) -> Result<(), String> {
    use sevenz_rust2::{ArchiveEntry, ArchiveReader, Password};
    const UNREADABLE: &str = "Update archive is damaged, unsupported or unreadable";
    // Windows attributes, plus the Unix mode 7-Zip stores in the high half when bit 15 is set.
    fn plain(file: &ArchiveEntry) -> bool {
        const DIRECTORY: u32 = 0x10;
        const REPARSE_POINT: u32 = 0x400;
        const UNIX_MODE: u32 = 0x8000;
        let attributes = if file.has_windows_attributes {
            file.windows_attributes
        } else {
            0
        };
        file.has_stream
            && !file.is_directory
            && !file.is_anti_item
            && attributes & (DIRECTORY | REPARSE_POINT) == 0
            && (attributes & UNIX_MODE == 0
                || matches!((attributes >> 16) & 0o170000, 0 | 0o100000))
    }
    let mut reader =
        ArchiveReader::new_with_memory_limit(archive, Password::empty(), SEVEN_Z_MEMORY_KB)
            .map_err(|_| UNREADABLE)?;
    reader.set_thread_count(1);
    match reader.archive().files.as_slice() {
        [file] if file.name == entry && plain(file) => {
            if file.size > limit {
                return Err("Update archive entry exceeds size limit".into());
            }
        }
        _ => return Err(unexpected(entry)),
    }
    let mut result = Err(unexpected(entry));
    reader
        .for_each_entries(|file, data| {
            result = copy_entry(data, out, file.size, limit);
            // Read to the end so the entry checksum is verified.
            io::copy(data, &mut io::sink())?;
            Ok(true)
        })
        .map_err(|_| UNREADABLE)?;
    result
}

#[cfg(test)]
#[path = "app_update_packed_tests.rs"]
mod tests;
