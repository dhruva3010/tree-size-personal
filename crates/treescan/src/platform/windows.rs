//! Windows backend.
//!
//! A directory is opened once and listed with
//! `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)`, which returns a
//! 64 KiB block of entries per system call. Each entry already carries the
//! logical size, the allocated size, the attributes, the reparse tag and the
//! file id, so no file is ever opened and nothing is read from cloud storage.

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, FileStandardInfo,
    GetFileInformationByHandleEx, GetVolumeInformationByHandleW, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, OPEN_EXISTING,
};

use super::{clamp_time, DirBuf, RawEntry};
use crate::links::{LinkSet, NO_LINK};
use crate::tree::flags;
use crate::wtf8::{push_utf16, push_wtf8};

const ATTR_HIDDEN: u32 = 0x2;
const ATTR_SYSTEM: u32 = 0x4;
const ATTR_DIRECTORY: u32 = 0x10;
const ATTR_SPARSE_FILE: u32 = 0x200;
const ATTR_REPARSE_POINT: u32 = 0x400;
const ATTR_COMPRESSED: u32 = 0x800;
const ATTR_OFFLINE: u32 = 0x1000;
const ATTR_RECALL_ON_OPEN: u32 = 0x4_0000;
const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

/// Set in the reparse tag of anything that stands in for another name:
/// junctions, symbolic links and mount points. Cloud folders (OneDrive and
/// similar) are reparse points too but do not have this bit, and are scanned.
const REPARSE_TAG_NAME_SURROGATE: u32 = 0x2000_0000;

/// The low 48 bits of an NTFS file id are the file record number; the rest is
/// a reuse counter.
const NTFS_RECORD_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

/// Seconds between 1601-01-01, where Windows time starts, and 1970-01-01.
const EPOCH_GAP_SECS: i64 = 11_644_473_600;

/// Size of the listing buffer in 8 byte words (64 KiB).
const IO_WORDS: usize = 8 * 1024;

/// The fixed part of `FILE_ID_BOTH_DIR_INFO`. The name follows directly.
#[repr(C)]
#[derive(Clone, Copy)]
struct DirInfoHeader {
    next_entry_offset: u32,
    file_index: u32,
    creation_time: i64,
    last_access_time: i64,
    last_write_time: i64,
    change_time: i64,
    end_of_file: i64,
    allocation_size: i64,
    file_attributes: u32,
    /// Length of the name in bytes.
    file_name_length: u32,
    /// Holds the reparse tag when the entry is a reparse point.
    ea_size: u32,
    short_name_length: i8,
    short_name: [u16; 12],
    file_id: i64,
}

const HEADER_LEN: usize = std::mem::size_of::<DirInfoHeader>();
const _: () = assert!(HEADER_LEN == 104);

/// A directory path as UTF-16 in `\\?\` form, without a trailing NUL.
pub(crate) struct DirPath(Vec<u16>);

impl DirPath {
    pub(crate) fn join(&self, name: &[u8]) -> DirPath {
        const SEP: u16 = b'\\' as u16;
        let mut path = Vec::with_capacity(self.0.len() + name.len() + 1);
        path.extend_from_slice(&self.0);
        if path.last() != Some(&SEP) {
            path.push(SEP);
        }
        push_utf16(&mut path, name);
        DirPath(path)
    }
}

pub(crate) struct Volume {
    ntfs: bool,
}

impl Volume {
    pub(crate) fn link_set(&self, dedupe: bool) -> LinkSet {
        if dedupe && self.ntfs {
            LinkSet::Bitmap(Vec::new())
        } else {
            LinkSet::Off
        }
    }
}

#[derive(Default)]
pub(crate) struct IoBuf {
    /// Listing buffer. Words rather than bytes so entries are aligned.
    data: Vec<u64>,
    /// NUL terminated copy of the path being opened.
    path: Vec<u16>,
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful `CreateFileW` and is
        // closed exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

fn open_dir(path: &[u16], scratch: &mut Vec<u16>) -> io::Result<Handle> {
    scratch.clear();
    scratch.extend_from_slice(path);
    scratch.push(0);
    // SAFETY: `scratch` is a NUL terminated UTF-16 string that outlives the
    // call; the optional pointers are null.
    let handle = unsafe {
        CreateFileW(
            scratch.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(Handle(handle))
    }
}

/// Checks that `path` is a directory and returns what a scan of it needs.
pub(crate) fn open_root(path: &Path) -> io::Result<(DirPath, PathBuf, Volume)> {
    // Canonical paths on Windows are in `\\?\` form, which lifts the 260
    // character limit for everything below.
    let canonical = std::fs::canonicalize(path)?;
    if !std::fs::metadata(&canonical)?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "the scan root is not a folder",
        ));
    }
    let wide: Vec<u16> = canonical.as_os_str().encode_wide().collect();
    let handle = open_dir(&wide, &mut Vec::new())?;

    let mut fs_name = [0u16; 32];
    // SAFETY: the handle is open, `fs_name` is writable for the length given
    // and the other outputs are optional.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            handle.0,
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    };
    let ntfs = ok != 0 && fs_name.starts_with(&[b'N', b'T', b'F', b'S', 0].map(u16::from));

    Ok((DirPath(wide), canonical, Volume { ntfs }))
}

/// Lists `dir` into `buf`. On error, `buf` holds what was read before it.
pub(crate) fn read_dir(dir: &DirPath, vol: &Volume, buf: &mut DirBuf) -> io::Result<()> {
    let handle = open_dir(&dir.0, &mut buf.io.path)?;
    if buf.io.data.is_empty() {
        buf.io.data.resize(IO_WORDS, 0);
    }
    let block_len = buf.io.data.len() * 8;

    let mut class = FileIdBothDirectoryRestartInfo;
    loop {
        // SAFETY: the handle is open and the buffer is writable for
        // `block_len` bytes.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle.0,
                class,
                buf.io.data.as_mut_ptr().cast(),
                block_len as u32,
            )
        };
        if ok == 0 {
            // SAFETY: reads the calling thread's last error code.
            let code = unsafe { GetLastError() };
            return if code == ERROR_NO_MORE_FILES {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(code as i32))
            };
        }
        class = FileIdBothDirectoryInfo;

        let block = buf.io.data.as_ptr().cast::<u8>();
        let mut off = 0usize;
        loop {
            if !off.is_multiple_of(8) || off + HEADER_LEN > block_len {
                return Err(bad_listing());
            }
            // SAFETY: `off + HEADER_LEN` is inside the buffer (checked above)
            // and the header is plain data, valid for any bit pattern.
            let header = unsafe { block.add(off).cast::<DirInfoHeader>().read_unaligned() };
            let name_bytes = header.file_name_length as usize;
            if off + HEADER_LEN + name_bytes > block_len {
                return Err(bad_listing());
            }
            // SAFETY: the name lies inside the buffer (checked above) and is
            // aligned for `u16`: the buffer is 8 byte aligned, `off` is a
            // multiple of 8 and the header length is even.
            let name = unsafe {
                std::slice::from_raw_parts(
                    block.add(off + HEADER_LEN).cast::<u16>(),
                    name_bytes / 2,
                )
            };
            push_entry(&mut buf.entries, &mut buf.names, &header, name, vol);

            if header.next_entry_offset == 0 {
                break;
            }
            off += header.next_entry_offset as usize;
        }
    }
}

fn push_entry(
    entries: &mut Vec<RawEntry>,
    names: &mut Vec<u8>,
    header: &DirInfoHeader,
    name: &[u16],
    vol: &Volume,
) {
    const DOT: u16 = b'.' as u16;
    if name == [DOT] || name == [DOT, DOT] {
        return;
    }

    let attrs = header.file_attributes;
    let is_dir = attrs & ATTR_DIRECTORY != 0;
    let mut entry_flags = 0;
    if is_dir {
        entry_flags |= flags::DIR;
    }
    if attrs & ATTR_REPARSE_POINT != 0 && header.ea_size & REPARSE_TAG_NAME_SURROGATE != 0 {
        entry_flags |= flags::LINK;
    }
    if attrs & ATTR_HIDDEN != 0 {
        entry_flags |= flags::HIDDEN;
    }
    if attrs & ATTR_SYSTEM != 0 {
        entry_flags |= flags::SYSTEM;
    }
    if attrs & ATTR_COMPRESSED != 0 {
        entry_flags |= flags::COMPRESSED;
    }
    if attrs & ATTR_SPARSE_FILE != 0 {
        entry_flags |= flags::SPARSE;
    }
    if attrs & (ATTR_OFFLINE | ATTR_RECALL_ON_OPEN | ATTR_RECALL_ON_DATA_ACCESS) != 0 {
        entry_flags |= flags::CLOUD;
    }

    let name_off = names.len();
    push_wtf8(names, name);
    // A name is at most 255 UTF-16 units, so at most 765 bytes here.
    let name_len = (names.len() - name_off) as u16;

    entries.push(RawEntry {
        size: if is_dir {
            0
        } else {
            header.end_of_file.max(0) as u64
        },
        allocated: if is_dir {
            0
        } else {
            header.allocation_size.max(0) as u64
        },
        link_id: if !is_dir && vol.ntfs {
            header.file_id as u64 & NTFS_RECORD_MASK
        } else {
            NO_LINK
        },
        name_off: name_off as u32,
        mtime: clamp_time(header.last_write_time / 10_000_000 - EPOCH_GAP_SECS),
        name_len,
        flags: entry_flags,
    });
}

fn bad_listing() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Windows returned a malformed directory listing",
    )
}

pub(crate) fn bytes_to_os(bytes: &[u8]) -> OsString {
    let mut wide = Vec::with_capacity(bytes.len());
    push_utf16(&mut wide, bytes);
    OsString::from_wide(&wide)
}

/// Corrects entries whose listed size on disk cannot be right.
///
/// Files compressed by Windows itself (CompactOS, `compact /exe`, tools built
/// on the same mechanism) keep their data in a side stream, and a directory
/// listing shows them as taking no space at all. A file that has content but
/// no allocation is therefore asked directly. Sparse files and cloud
/// placeholders legitimately take no space and are left alone.
pub(crate) fn refine(dir: &DirPath, buf: &mut DirBuf) {
    const SEP: u16 = b'\\' as u16;
    const TRUSTED: u16 = flags::DIR | flags::LINK | flags::CLOUD | flags::SPARSE;

    for i in 0..buf.entries.len() {
        let entry = &buf.entries[i];
        if entry.size == 0 || entry.allocated != 0 || entry.flags & TRUSTED != 0 {
            continue;
        }
        let name = entry.name_off as usize..entry.name_off as usize + entry.name_len as usize;

        let path = &mut buf.io.path;
        path.clear();
        path.extend_from_slice(&dir.0);
        if path.last() != Some(&SEP) {
            path.push(SEP);
        }
        push_utf16(path, &buf.names[name]);
        path.push(0);

        if let Ok((_, allocated)) = query_sizes(path) {
            let entry = &mut buf.entries[i];
            entry.allocated = allocated;
            if allocated != 0 && allocated < entry.size {
                entry.flags |= flags::COMPRESSED;
            }
        }
    }
}

/// The logical size and the size on disk of the file at `path`.
pub(crate) fn file_sizes(path: &Path) -> io::Result<(u64, u64)> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    query_sizes(&wide)
}

/// Opens the file for attributes only, which reads no data, and asks for its
/// sizes. `path` must be NUL terminated.
fn query_sizes(path: &[u16]) -> io::Result<(u64, u64)> {
    debug_assert_eq!(path.last(), Some(&0));
    // SAFETY: `path` is a NUL terminated UTF-16 string that outlives the
    // call; the optional pointers are null.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let handle = Handle(handle);

    // SAFETY: the struct is plain data, so all zeroes is valid.
    let mut info: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: the handle is open and `info` is writable for its size.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.0,
            FileStandardInfo,
            ptr::from_mut(&mut info).cast(),
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        info.EndOfFile.max(0) as u64,
        info.AllocationSize.max(0) as u64,
    ))
}

pub(crate) fn os_to_bytes(name: &std::ffi::OsStr) -> Vec<u8> {
    let wide: Vec<u16> = name.encode_wide().collect();
    let mut bytes = Vec::with_capacity(wide.len());
    push_wtf8(&mut bytes, &wide);
    bytes
}
