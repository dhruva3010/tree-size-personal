//! Portable backend built on `std::fs`. The app targets Windows; this exists
//! so the engine can be developed and tested on other systems.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::{clamp_time, DirBuf, RawEntry};
use crate::links::{LinkSet, NO_LINK};
use crate::tree::flags;

pub(crate) struct DirPath(PathBuf);

impl DirPath {
    pub(crate) fn join(&self, name: &[u8]) -> DirPath {
        DirPath(self.0.join(OsStr::from_bytes(name)))
    }
}

pub(crate) struct Volume {
    dev: u64,
}

impl Volume {
    pub(crate) fn link_set(&self, dedupe: bool) -> LinkSet {
        if dedupe {
            LinkSet::Hash(HashSet::new())
        } else {
            LinkSet::Off
        }
    }
}

#[derive(Default)]
pub(crate) struct IoBuf;

/// Checks that `path` is a directory and returns what a scan of it needs.
pub(crate) fn open_root(path: &Path) -> io::Result<(DirPath, PathBuf, Volume)> {
    let canonical = std::fs::canonicalize(path)?;
    let md = std::fs::metadata(&canonical)?;
    if !md.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "the scan root is not a folder",
        ));
    }
    Ok((
        DirPath(canonical.clone()),
        canonical,
        Volume { dev: md.dev() },
    ))
}

/// Lists `dir` into `buf`. On error, `buf` holds what was read before it.
pub(crate) fn read_dir(dir: &DirPath, vol: &Volume, buf: &mut DirBuf) -> io::Result<()> {
    let mut first_error = None;
    for entry in std::fs::read_dir(&dir.0)? {
        // `DirEntry::metadata` does not follow symbolic links.
        let (entry, md) = match entry.and_then(|e| e.metadata().map(|md| (e, md))) {
            Ok(pair) => pair,
            Err(e) => {
                first_error.get_or_insert(e);
                continue;
            }
        };
        let name = entry.file_name();
        let name = name.as_bytes();
        let Ok(name_len) = u16::try_from(name.len()) else {
            continue;
        };

        let file_type = md.file_type();
        let mut entry_flags = 0;
        if file_type.is_dir() {
            entry_flags |= flags::DIR;
            // Another file system mounted here: list it but stay on this one.
            if md.dev() != vol.dev {
                entry_flags |= flags::LINK;
            }
        } else if file_type.is_symlink() {
            entry_flags |= flags::LINK;
        }
        if name.first() == Some(&b'.') {
            entry_flags |= flags::HIDDEN;
        }

        let is_dir = file_type.is_dir();
        buf.entries.push(RawEntry {
            size: if is_dir { 0 } else { md.len() },
            allocated: if is_dir { 0 } else { md.blocks() * 512 },
            link_id: if !is_dir && md.nlink() > 1 {
                md.ino()
            } else {
                NO_LINK
            },
            name_off: buf.names.len() as u32,
            mtime: clamp_time(md.mtime()),
            name_len,
            flags: entry_flags,
        });
        buf.names.extend_from_slice(name);
    }
    first_error.map_or(Ok(()), Err)
}

pub(crate) fn bytes_to_os(bytes: &[u8]) -> OsString {
    OsStr::from_bytes(bytes).to_owned()
}

/// Nothing to do here: sizes from `lstat` are already those of the file.
pub(crate) fn refine(_dir: &DirPath, _buf: &mut DirBuf) {}

/// The logical size and the size on disk of the file at `path`.
pub(crate) fn file_sizes(path: &Path) -> io::Result<(u64, u64)> {
    let md = std::fs::symlink_metadata(path)?;
    Ok((md.len(), md.blocks() * 512))
}

pub(crate) fn os_to_bytes(name: &OsStr) -> Vec<u8> {
    name.as_bytes().to_vec()
}
