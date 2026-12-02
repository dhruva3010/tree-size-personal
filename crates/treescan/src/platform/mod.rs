//! Operating system specific directory listing.
//!
//! Each backend provides the same items:
//!
//! * `DirPath`, a directory path in the form the OS wants, with `join`.
//! * `Volume`, facts about the scanned volume that listing needs.
//! * `IoBuf`, scratch space a worker thread reuses between directories.
//! * `open_root`, `read_dir` and `bytes_to_os`.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use self::windows::*;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use self::unix::*;

#[cfg(not(any(windows, unix)))]
compile_error!("treescan supports Windows and Unix only");

/// One directory entry as read from the OS, before it becomes a tree node.
#[derive(Clone)]
pub(crate) struct RawEntry {
    pub size: u64,
    pub allocated: u64,
    /// Identity used to spot hard links, or `links::NO_LINK`.
    pub link_id: u64,
    /// Start of the name in [`DirBuf::names`].
    pub name_off: u32,
    pub mtime: u32,
    pub name_len: u16,
    pub flags: u16,
}

/// The entries of one directory. A worker thread keeps one of these and
/// reuses it, so listing a directory does not allocate once it is warm.
#[derive(Default)]
pub(crate) struct DirBuf {
    pub entries: Vec<RawEntry>,
    pub names: Vec<u8>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub io: IoBuf,
}

impl DirBuf {
    /// Above this many entries the buffer is shrunk after use, so one huge
    /// directory does not pin memory for the rest of the scan.
    const KEEP_ENTRIES: usize = 16 * 1024;
    const KEEP_NAME_BYTES: usize = 512 * 1024;

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.names.clear();
        if self.entries.capacity() > Self::KEEP_ENTRIES {
            self.entries.shrink_to(Self::KEEP_ENTRIES);
        }
        if self.names.capacity() > Self::KEEP_NAME_BYTES {
            self.names.shrink_to(Self::KEEP_NAME_BYTES);
        }
    }

    pub(crate) fn name(&self, e: &RawEntry) -> &[u8] {
        &self.names[e.name_off as usize..e.name_off as usize + e.name_len as usize]
    }
}

/// Converts a time in whole seconds since the Unix epoch to the 32 bit form
/// stored in the tree, clamping times outside 1970 to 2106.
pub(crate) fn clamp_time(unix_secs: i64) -> u32 {
    unix_secs.clamp(0, i64::from(u32::MAX)) as u32
}
