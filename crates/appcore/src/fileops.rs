//! Changing what is on disk: delete, rename, copy and move.
//!
//! Nothing here knows about the scanned tree. Every function is careful in
//! the same ways: it never replaces something that already exists, it never
//! follows a link into the folder the link points to, and it reports what it
//! could not do instead of stopping at the first problem.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use rayon::prelude::*;

/// The most problems one operation lists. The rest are only counted.
pub const MAX_PROBLEMS: usize = 50;

/// Counters of a running copy, move or delete, shared with whoever shows
/// them.
#[derive(Debug, Default)]
pub struct OpProgress {
    files: AtomicU64,
    bytes: AtomicU64,
    cancelled: AtomicBool,
}

impl OpProgress {
    pub fn new() -> OpProgress {
        OpProgress::default()
    }

    /// Asks the operation to stop. It stops between two files, or part of
    /// the way through a large one.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Files finished so far.
    pub fn files(&self) -> u64 {
        self.files.load(Ordering::Relaxed)
    }

    /// Bytes written so far, or freed so far by a delete.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    fn add_file(&self) {
        self.files.fetch_add(1, Ordering::Relaxed);
    }

    fn add_bytes(&self, bytes: u64) {
        self.bytes.fetch_add(bytes, Ordering::Relaxed);
    }
}

/// Something an operation could not do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    pub reason: String,
}

/// The problems of one operation, capped at [`MAX_PROBLEMS`].
#[derive(Debug, Default)]
pub struct Problems {
    pub list: Vec<Problem>,
    /// Problems that were left out of the list.
    pub more: usize,
}

impl Problems {
    pub fn add(&mut self, path: &Path, reason: impl Into<String>) {
        if self.list.len() < MAX_PROBLEMS {
            self.list.push(Problem {
                path: path.to_owned(),
                reason: reason.into(),
            });
        } else {
            self.more += 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

/// Checks that `name` can be the name of a file or folder.
///
/// On Windows that rules out a fair number of characters and a few names
/// the system keeps for itself. Elsewhere only `/` is out.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("The name cannot be empty.".to_owned());
    }
    if name == "." || name == ".." {
        return Err(format!("{name} is not a name."));
    }
    if cfg!(windows) {
        validate_windows_name(name)
    } else if name.contains(['/', '\0']) {
        Err("The name cannot contain /".to_owned())
    } else if name.len() > 255 {
        Err("The name is too long.".to_owned())
    } else {
        Ok(())
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn validate_windows_name(name: &str) -> Result<(), String> {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if let Some(bad) = name
        .chars()
        .find(|c| c.is_control() || r#"\/:*?"<>|"#.contains(*c))
    {
        return Err(if bad.is_control() {
            "The name cannot contain control characters.".to_owned()
        } else {
            format!("The name cannot contain {bad}")
        });
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Err("The name cannot end with a space or a full stop.".to_owned());
    }
    if name.starts_with(' ') {
        return Err("The name cannot start with a space.".to_owned());
    }
    if name.encode_utf16().count() > 255 {
        return Err("The name is too long.".to_owned());
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        return Err(format!("{stem} is a name Windows keeps for itself."));
    }
    Ok(())
}

/// Whether there is anything at `path`, including a link that leads nowhere.
fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Whether `path` is a folder of its own, not a link to one.
pub fn is_real_dir(path: &Path) -> io::Result<bool> {
    let kind = fs::symlink_metadata(path)?.file_type();
    Ok(kind.is_dir() && !kind.is_symlink())
}

/// Deletes `path` for good. A folder goes with everything in it. A link is
/// removed without touching what it points to. Returns whether `path` is
/// gone.
///
/// A folder is emptied on several threads at once, and `progress` counts the
/// files as they go. What cannot be deleted, such as a file another program
/// has open, is left where it is and listed in `problems`, and the rest is
/// still deleted. If `progress` is cancelled the delete stops where it is.
pub fn delete_permanently(path: &Path, progress: &OpProgress, problems: &mut Problems) -> bool {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) => {
            problems.add(path, e.to_string());
            return false;
        }
    };
    let kind = meta.file_type();
    if kind.is_dir() && !kind.is_symlink() {
        return delete_dir(path, progress, &Mutex::new(problems));
    }
    let (removed, size) = if kind.is_symlink() {
        (remove_link(path, kind), 0)
    } else {
        (remove_file(path), meta.len())
    };
    match removed {
        Ok(()) => {
            progress.add_file();
            progress.add_bytes(size);
            true
        }
        Err(e) => {
            problems.add(path, e.to_string());
            false
        }
    }
}

/// Deletes the folder `dir` and everything in it. Returns whether it is gone.
///
/// This walks the folder itself instead of leaving it to
/// `std::fs::remove_dir_all`, which can neither report how far it is nor be
/// stopped, and gives up at the first file it cannot delete.
fn delete_dir(dir: &Path, progress: &OpProgress, problems: &Mutex<&mut Problems>) -> bool {
    let problem = |path: &Path, e: io::Error| {
        let mut list = problems.lock().unwrap_or_else(|e| e.into_inner());
        list.add(path, e.to_string());
    };
    // Whoever listed `dir` saw a folder. If it has been swapped for a link
    // since, the link goes and what it points to is left alone.
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return match remove_link(dir, meta.file_type()) {
                Ok(()) => true,
                Err(e) => {
                    problem(dir, e);
                    false
                }
            };
        }
        Ok(_) => {}
        Err(e) => {
            problem(dir, e);
            return false;
        }
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            problem(dir, e);
            return false;
        }
    };

    let mut folders = Vec::new();
    let mut emptied = true;
    for entry in entries {
        if progress.is_cancelled() {
            return false;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                problem(dir, e);
                emptied = false;
                continue;
            }
        };
        let path = entry.path();
        let removed = match entry.file_type() {
            Ok(kind) if kind.is_symlink() => remove_link(&path, kind).map(|()| 0),
            Ok(kind) if kind.is_dir() => {
                folders.push(path);
                continue;
            }
            Ok(_) => {
                // On Windows the size comes with the listing, at no cost.
                let size = entry.metadata().map_or(0, |m| m.len());
                remove_file(&path).map(|()| size)
            }
            Err(e) => Err(e),
        };
        match removed {
            Ok(size) => {
                progress.add_file();
                progress.add_bytes(size);
            }
            Err(e) => {
                problem(&path, e);
                emptied = false;
            }
        }
    }

    let folders_gone = (folders.par_iter())
        .map(|folder| delete_dir(folder, progress, problems))
        .reduce(|| true, |a, b| a && b);
    if !emptied || !folders_gone || progress.is_cancelled() {
        return false;
    }
    match remove_dir(dir) {
        Ok(()) => true,
        Err(e) => {
            problem(dir, e);
            false
        }
    }
}

#[cfg(windows)]
fn remove_link(path: &Path, kind: fs::FileType) -> io::Result<()> {
    use std::os::windows::fs::FileTypeExt;
    // A junction or a link to a folder is itself a kind of folder.
    if kind.is_symlink_dir() {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(not(windows))]
fn remove_link(path: &Path, _kind: fs::FileType) -> io::Result<()> {
    fs::remove_file(path)
}

fn remove_file(path: &Path) -> io::Result<()> {
    remove_despite_read_only(path, |path| fs::remove_file(path))
}

/// Removes the folder `dir`, which must be empty.
fn remove_dir(dir: &Path) -> io::Result<()> {
    remove_despite_read_only(dir, |dir| fs::remove_dir(dir))
}

/// Runs `remove` on `path`. If Windows refuses because the item is marked
/// read-only, takes the mark off and tries once more.
fn remove_despite_read_only(
    path: &Path,
    remove: impl Fn(&Path) -> io::Result<()>,
) -> io::Result<()> {
    match remove(path) {
        Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied => {
            let mut permissions = fs::symlink_metadata(path)?.permissions();
            if !permissions.readonly() {
                return Err(e);
            }
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
            remove(path)
        }
        other => other,
    }
}

/// Moves `path` to the Recycle Bin (the Trash on Linux), from where it can
/// be restored.
///
/// If the Recycle Bin cannot take it (the item is too large, or the drive
/// has none) this fails and the item stays where it is. It is never deleted
/// for good instead.
#[cfg(any(windows, target_os = "linux"))]
pub fn recycle(path: &Path) -> Result<(), String> {
    // On Windows the Recycle Bin is reached through COM, which is set up per
    // thread and in one of two ways. A thread of our own cannot clash with
    // whatever the calling thread has set up.
    let path = path.to_owned();
    std::thread::spawn(move || trash::delete(&path).map_err(|e| e.to_string()))
        .join()
        .unwrap_or_else(|_| Err(format!("The {BIN} could not be reached.")))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn recycle(_path: &Path) -> Result<(), String> {
    Err(format!("The {BIN} is not available on this system."))
}

/// What the place for deleted files is called here.
const BIN: &str = if cfg!(windows) {
    "Recycle Bin"
} else {
    "Trash"
};

/// Gives `path` the name `new_name`, in the same folder. Returns the new
/// path. Fails if something with that name is already there.
pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    validate_name(new_name)?;
    let parent = path.parent().ok_or("This item cannot be renamed.")?;
    let old_name = path.file_name().ok_or("This item cannot be renamed.")?;
    let target = parent.join(new_name);
    if old_name == OsStr::new(new_name) {
        return Ok(target);
    }
    // On Windows names differing only in case are the same name, so the
    // "something" that is already there would be the item itself.
    let same_item =
        cfg!(windows) && old_name.to_string_lossy().to_lowercase() == new_name.to_lowercase();
    if !same_item && exists(&target) {
        return Err(format!("There is already an item named {new_name} here."));
    }
    fs::rename(path, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

/// What a paste does with each item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Move,
}

/// How one item of a copy or move went.
#[derive(Debug, Default)]
pub struct Transfer {
    /// Whether something new now exists in the destination folder, even if
    /// only part of the item got there.
    pub arrived: bool,
    /// Whether the original is gone, after a move.
    pub source_gone: bool,
}

/// Copies or moves `source` into the folder `dest_dir`.
///
/// Nothing in `dest_dir` is ever replaced: if the name is taken, the new item
/// gets a name like `report - Copy.txt` or `report (2).txt`. Links are not
/// copied, since a copy of a link would silently point at the original.
/// After a move across drives the original is only deleted if every part of
/// it was copied.
pub fn transfer(
    source: &Path,
    dest_dir: &Path,
    mode: Mode,
    progress: &OpProgress,
    problems: &mut Problems,
) -> Transfer {
    let mut done = Transfer::default();
    let Some(name) = source.file_name() else {
        problems.add(source, "This item cannot be copied.");
        return done;
    };
    let kind = match fs::symlink_metadata(source) {
        Ok(meta) => meta.file_type(),
        Err(e) => {
            problems.add(source, e.to_string());
            return done;
        }
    };
    let is_folder = kind.is_dir() && !kind.is_symlink();
    let same_folder = source.parent() == Some(dest_dir);

    if mode == Mode::Move && same_folder {
        // It is already where it is being moved to.
        return done;
    }
    if is_folder && dest_dir.starts_with(source) {
        problems.add(source, "A folder cannot be put inside itself.");
        return done;
    }
    let target = free_name(dest_dir, name, same_folder);

    if mode == Mode::Move {
        match fs::rename(source, &target) {
            Ok(()) => {
                progress.add_file();
                done.arrived = true;
                done.source_gone = true;
                return done;
            }
            // On another drive: copy, then delete the original.
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
            Err(e) => {
                problems.add(source, e.to_string());
                return done;
            }
        }
    }
    if kind.is_symlink() {
        problems.add(source, "Links are not copied.");
        return done;
    }

    let before = problems.list.len() + problems.more;
    if is_folder {
        done.arrived = copy_dir(source, &target, progress, problems);
    } else {
        match copy_file(source, &target, progress) {
            Ok(()) => done.arrived = true,
            Err(e) if progress.is_cancelled() => drop(e),
            Err(e) => problems.add(source, e.to_string()),
        }
    }
    let complete =
        done.arrived && !progress.is_cancelled() && problems.list.len() + problems.more == before;
    if mode == Mode::Move && complete {
        // With counters of its own: the copy has been counted already, and
        // once it is complete the original goes whether or not Stop is
        // pressed, so that nothing is left half moved.
        let mut left_behind = Problems::default();
        done.source_gone = delete_permanently(source, &OpProgress::new(), &mut left_behind);
        for problem in left_behind.list {
            problems.add(
                &problem.path,
                format!(
                    "It was copied, but the original could not be removed: {}",
                    problem.reason
                ),
            );
        }
        problems.more += left_behind.more;
    }
    done
}

/// A path in `dir` that is free: `name` itself if nothing has it, otherwise
/// `name - Copy`, `name - Copy (2)` and so on for a copy next to its
/// original, or `name (2)`, `name (3)` and so on elsewhere. A file keeps its
/// extension.
fn free_name(dir: &Path, name: &OsStr, beside_original: bool) -> PathBuf {
    let plain = dir.join(name);
    if !exists(&plain) {
        return plain;
    }
    let name = name.to_string_lossy();
    let is_dir = is_real_dir(&plain).unwrap_or(false);
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if !is_dir && dot > 0 => name.split_at(dot),
        _ => (&*name, ""),
    };
    for n in 1u32.. {
        let candidate = match (beside_original, n) {
            (true, 1) => format!("{stem} - Copy{extension}"),
            (true, n) => format!("{stem} - Copy ({n}){extension}"),
            (false, n) => format!("{stem} ({}){extension}", n + 1),
        };
        let path = dir.join(candidate);
        if !exists(&path) {
            return path;
        }
    }
    unreachable!("ran out of numbers for a free name")
}

/// Copies the folder `source` to `target`, which must not exist. Returns
/// whether `target` was created. What could not be copied is in `problems`.
fn copy_dir(source: &Path, target: &Path, progress: &OpProgress, problems: &mut Problems) -> bool {
    if let Err(e) = fs::create_dir(target) {
        problems.add(source, e.to_string());
        return false;
    }
    let entries = match fs::read_dir(source) {
        Ok(entries) => entries,
        Err(e) => {
            problems.add(source, e.to_string());
            return true;
        }
    };
    for entry in entries {
        if progress.is_cancelled() {
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                problems.add(source, e.to_string());
                continue;
            }
        };
        let (from, to) = (entry.path(), target.join(entry.file_name()));
        match entry.file_type() {
            Ok(kind) if kind.is_symlink() => problems.add(&from, "Links are not copied."),
            Ok(kind) if kind.is_dir() => {
                copy_dir(&from, &to, progress, problems);
            }
            Ok(_) => match copy_file(&from, &to, progress) {
                Err(e) if !progress.is_cancelled() => problems.add(&from, e.to_string()),
                _ => {}
            },
            Err(e) => problems.add(&from, e.to_string()),
        }
    }
    true
}

/// Copies one file to `target`, which must not exist. If the copy fails or
/// is cancelled, nothing is left at `target`.
#[cfg(windows)]
fn copy_file(source: &Path, target: &Path, progress: &OpProgress) -> io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Storage::FileSystem::{CopyFileExW, COPY_FILE_FAIL_IF_EXISTS};

    const PROGRESS_CONTINUE: u32 = 0;
    const PROGRESS_CANCEL: u32 = 1;

    struct Watch<'a> {
        progress: &'a OpProgress,
        /// Bytes of this file already added to the counters.
        counted: u64,
    }

    unsafe extern "system" fn routine(
        _total_size: i64,
        transferred: i64,
        _stream_size: i64,
        _stream_transferred: i64,
        _stream: u32,
        _reason: u32,
        _source: HANDLE,
        _target: HANDLE,
        data: *const c_void,
    ) -> u32 {
        // SAFETY: `data` is the `Watch` handed to `CopyFileExW` below, which
        // outlives the call and is used by nothing else during it.
        let watch = unsafe { &mut *(data as *mut Watch) };
        let transferred = transferred.max(0) as u64;
        watch
            .progress
            .add_bytes(transferred.saturating_sub(watch.counted));
        watch.counted = watch.counted.max(transferred);
        if watch.progress.is_cancelled() {
            PROGRESS_CANCEL
        } else {
            PROGRESS_CONTINUE
        }
    }

    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain([0]).collect() };
    let (from, to) = (wide(source), wide(target));
    let mut watch = Watch {
        progress,
        counted: 0,
    };
    // The system does the copy, so attributes, times and extra data streams
    // come along, and it removes a partial file if it fails or is cancelled.
    // SAFETY: both paths are NUL terminated and `watch` lives past the call.
    let ok = unsafe {
        CopyFileExW(
            from.as_ptr(),
            to.as_ptr(),
            Some(routine),
            (&raw mut watch).cast::<c_void>(),
            std::ptr::null_mut(),
            COPY_FILE_FAIL_IF_EXISTS,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    progress.add_file();
    Ok(())
}

#[cfg(not(windows))]
fn copy_file(source: &Path, target: &Path, progress: &OpProgress) -> io::Result<()> {
    use std::io::{Read, Write};

    let mut from = fs::File::open(source)?;
    let mut to = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let mut copy = || -> io::Result<()> {
        let mut buffer = vec![0u8; 1 << 20];
        loop {
            if progress.is_cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            let n = from.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            to.write_all(&buffer[..n])?;
            progress.add_bytes(n as u64);
        }
        to.set_permissions(from.metadata()?.permissions())
    };
    if let Err(e) = copy() {
        drop(to);
        let _ = fs::remove_file(target);
        return Err(e);
    }
    progress.add_file();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, len: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![3u8; len]).unwrap();
    }

    fn temp() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = fs::canonicalize(dir.path()).unwrap();
        (dir, path)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) -> bool {
        // A junction needs no special rights, unlike a symbolic link.
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|o| o.status.success())
    }

    #[cfg(unix)]
    fn link_dir(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[test]
    fn names_are_checked_everywhere() {
        for good in ["a", "report.txt", ".gitignore", "a b", "números ü"] {
            assert_eq!(validate_name(good), Ok(()), "{good}");
        }
        for bad in ["", ".", "..", "a/b"] {
            assert!(validate_name(bad).is_err(), "{bad:?} should be refused");
        }
        assert!(validate_name(&"x".repeat(255)).is_ok());
        assert!(validate_name(&"x".repeat(256)).is_err());
    }

    #[test]
    fn windows_names_are_checked() {
        let validate_name = validate_windows_name;
        for good in [
            "a",
            "report.txt",
            ".gitignore",
            "a b",
            "números ü",
            "config",
            "x.y.z",
        ] {
            assert_eq!(validate_name(good), Ok(()), "{good}");
        }
        for bad in [
            "a/b",
            "a\\b",
            "a:b",
            "a*b",
            "what?",
            "\"q\"",
            "<a>",
            "a|b",
            "tab\tname",
            "trailing ",
            "trailing.",
            " leading",
            "CON",
            "nul",
            "com1.txt",
            "LPT9.tar.gz",
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?} should be refused");
        }
        assert!(validate_name(&"x".repeat(255)).is_ok());
        assert!(validate_name(&"x".repeat(256)).is_err());
    }

    #[test]
    fn rename_never_replaces() {
        let (_guard, root) = temp();
        write(&root.join("a.txt"), 10);
        write(&root.join("b.txt"), 20);

        assert!(rename(&root.join("a.txt"), "b.txt").is_err());
        assert!(rename(&root.join("a.txt"), "bad/name.txt").is_err());
        assert_eq!(fs::metadata(root.join("b.txt")).unwrap().len(), 20);

        let renamed = rename(&root.join("a.txt"), "c.txt").unwrap();
        assert_eq!(renamed, root.join("c.txt"));
        assert_eq!(names(&root), ["b.txt", "c.txt"]);

        // A change of case only is a rename like any other.
        rename(&root.join("c.txt"), "C.TXT").unwrap();
        assert_eq!(names(&root), ["C.TXT", "b.txt"]);
        // The same name again is fine and changes nothing.
        rename(&root.join("b.txt"), "b.txt").unwrap();
        assert!(rename(&root.join("missing"), "x").is_err());
    }

    #[test]
    fn permanent_delete_takes_folders_and_leaves_link_targets() {
        let (_guard, root) = temp();
        write(&root.join("keep").join("precious.txt"), 100);
        write(&root.join("junk").join("deep").join("a.bin"), 1000);
        write(&root.join("junk").join("b.bin"), 1000);
        let linked = link_dir(&root.join("keep"), &root.join("junk").join("to-keep"));

        // Read-only files must not get in the way.
        let stubborn = root.join("junk").join("deep").join("a.bin");
        let mut permissions = fs::metadata(&stubborn).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&stubborn, permissions).unwrap();
        let single = root.join("single.txt");
        write(&single, 5);
        let mut permissions = fs::metadata(&single).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&single, permissions).unwrap();

        let progress = OpProgress::new();
        let mut problems = Problems::default();
        let mut delete = |path: &Path| delete_permanently(path, &progress, &mut problems);
        assert!(delete(&single));
        assert!(delete(&root.join("junk")));
        assert_eq!(names(&root), ["keep"]);
        assert!(root.join("keep").join("precious.txt").is_file());

        // Deleting a link on its own removes the link only.
        if linked {
            assert!(link_dir(&root.join("keep"), &root.join("alias")));
            assert!(delete(&root.join("alias")));
            assert_eq!(names(&root), ["keep"]);
            assert!(root.join("keep").join("precious.txt").is_file());
        }
        // What was deleted is counted: three files, and a link or two.
        assert_eq!(progress.bytes(), 5 + 1000 + 1000);
        assert_eq!(progress.files(), if linked { 5 } else { 3 });
        assert!(!delete(&root.join("missing")));
        assert_eq!(problems.list.len(), 1, "{:?}", problems.list);
    }

    #[test]
    fn a_big_delete_counts_every_file() {
        let (_guard, root) = temp();
        for folder in 0..40 {
            for file in 0..25 {
                let path = (root.join("junk").join(format!("d{folder}")))
                    .join(format!("sub{}", file % 3))
                    .join(format!("f{file}.bin"));
                write(&path, 10);
            }
        }
        write(&root.join("keep.txt"), 1);
        let progress = OpProgress::new();
        let mut problems = Problems::default();
        assert!(delete_permanently(
            &root.join("junk"),
            &progress,
            &mut problems
        ));
        assert_eq!(progress.files(), 1000);
        assert_eq!(progress.bytes(), 10_000);
        assert!(problems.is_empty());
        assert_eq!(names(&root), ["keep.txt"]);
    }

    #[test]
    fn a_cancelled_delete_leaves_the_rest() {
        let (_guard, root) = temp();
        for i in 0..50 {
            write(
                &root
                    .join("junk")
                    .join(format!("d{}", i % 5))
                    .join(format!("{i}.bin")),
                10,
            );
        }
        let progress = OpProgress::new();
        progress.cancel();
        let mut problems = Problems::default();
        assert!(!delete_permanently(
            &root.join("junk"),
            &progress,
            &mut problems
        ));
        // Stopping is not a problem to report, and nothing was half deleted.
        assert!(problems.is_empty());
        assert_eq!(progress.files(), 0);
        assert_eq!(names(&root.join("junk")).len(), 5);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn recycling_takes_the_item_away() {
        let (_guard, root) = temp();
        write(&root.join("old").join("a.bin"), 1000);
        write(&root.join("note.txt"), 10);
        write(&root.join("stay.txt"), 10);
        recycle(&root.join("old")).unwrap();
        recycle(&root.join("note.txt")).unwrap();
        assert_eq!(names(&root), ["stay.txt"]);
        assert!(recycle(&root.join("missing")).is_err());
    }

    #[test]
    fn copies_never_replace_and_get_free_names() {
        let (_guard, root) = temp();
        write(&root.join("src").join("report.txt"), 1234);
        write(&root.join("src").join("folder").join("in.bin"), 99);
        write(
            &root.join("src").join("folder").join("sub").join("deep.bin"),
            7,
        );
        fs::create_dir(root.join("dst")).unwrap();
        let progress = OpProgress::new();
        let mut problems = Problems::default();
        let mut copy = |from: &Path, to: &Path| {
            let done = transfer(from, to, Mode::Copy, &progress, &mut problems);
            assert!(done.arrived && !done.source_gone);
        };

        let (src, dst) = (root.join("src"), root.join("dst"));
        copy(&src.join("report.txt"), &dst);
        copy(&src.join("report.txt"), &dst);
        copy(&src.join("report.txt"), &dst);
        copy(&src.join("folder"), &dst);
        copy(&src.join("folder"), &dst);
        assert_eq!(
            names(&dst),
            [
                "folder",
                "folder (2)",
                "report (2).txt",
                "report (3).txt",
                "report.txt"
            ]
        );
        assert_eq!(
            fs::metadata(dst.join("report (3).txt")).unwrap().len(),
            1234
        );
        assert_eq!(names(&dst.join("folder (2)")), ["in.bin", "sub"]);
        assert!(dst
            .join("folder (2)")
            .join("sub")
            .join("deep.bin")
            .is_file());

        // A copy next to the original says that it is a copy.
        copy(&src.join("report.txt"), &src);
        copy(&src.join("report.txt"), &src);
        copy(&src.join("folder"), &src);
        assert_eq!(
            names(&src),
            [
                "folder",
                "folder - Copy",
                "report - Copy (2).txt",
                "report - Copy.txt",
                "report.txt"
            ]
        );
        assert!(problems.is_empty(), "{:?}", problems.list);
        assert_eq!(progress.files(), 5 + 2 * 2 + 2);
        assert_eq!(progress.bytes(), 5 * 1234 + 3 * (99 + 7));
    }

    #[test]
    fn a_folder_cannot_go_inside_itself() {
        let (_guard, root) = temp();
        write(&root.join("a").join("b").join("x.bin"), 10);
        let progress = OpProgress::new();
        for mode in [Mode::Copy, Mode::Move] {
            for dest in [root.join("a"), root.join("a").join("b")] {
                let mut problems = Problems::default();
                let done = transfer(&root.join("a"), &dest, mode, &progress, &mut problems);
                assert!(!done.arrived && !done.source_gone);
                assert_eq!(problems.list.len(), 1, "{mode:?} into {dest:?}");
            }
        }
        assert_eq!(names(&root), ["a"]);
        assert_eq!(names(&root.join("a")), ["b"]);
        assert_eq!(names(&root.join("a").join("b")), ["x.bin"]);
    }

    #[test]
    fn moving_takes_the_original_away() {
        let (_guard, root) = temp();
        write(&root.join("src").join("folder").join("in.bin"), 99);
        write(&root.join("src").join("one.txt"), 5);
        write(&root.join("dst").join("one.txt"), 500);
        let progress = OpProgress::new();
        let mut problems = Problems::default();
        let (src, dst) = (root.join("src"), root.join("dst"));

        let done = transfer(
            &src.join("folder"),
            &dst,
            Mode::Move,
            &progress,
            &mut problems,
        );
        assert!(done.arrived && done.source_gone);
        // The name is taken, so the moved file gets another one.
        let done = transfer(
            &src.join("one.txt"),
            &dst,
            Mode::Move,
            &progress,
            &mut problems,
        );
        assert!(done.arrived && done.source_gone);
        assert_eq!(names(&src), Vec::<String>::new());
        assert_eq!(names(&dst), ["folder", "one (2).txt", "one.txt"]);
        assert_eq!(fs::metadata(dst.join("one.txt")).unwrap().len(), 500);
        assert_eq!(fs::metadata(dst.join("one (2).txt")).unwrap().len(), 5);

        // Moving something to where it already is does nothing.
        let done = transfer(
            &dst.join("folder"),
            &dst,
            Mode::Move,
            &progress,
            &mut problems,
        );
        assert!(!done.arrived && !done.source_gone);
        assert_eq!(names(&dst), ["folder", "one (2).txt", "one.txt"]);
        assert!(problems.is_empty(), "{:?}", problems.list);
    }

    #[test]
    fn links_are_skipped_and_reported() {
        let (_guard, root) = temp();
        write(&root.join("outside").join("secret.bin"), 4096);
        write(&root.join("src").join("real.bin"), 10);
        if !link_dir(&root.join("outside"), &root.join("src").join("alias")) {
            return;
        }
        fs::create_dir(root.join("dst")).unwrap();
        let progress = OpProgress::new();
        let mut problems = Problems::default();
        let done = transfer(
            &root.join("src"),
            &root.join("dst"),
            Mode::Copy,
            &progress,
            &mut problems,
        );
        assert!(done.arrived);
        assert_eq!(names(&root.join("dst").join("src")), ["real.bin"]);
        assert_eq!(problems.list.len(), 1);
        assert_eq!(problems.list[0].path, root.join("src").join("alias"));
        assert_eq!(progress.bytes(), 10);
    }

    #[test]
    fn a_cancelled_copy_stops() {
        let (_guard, root) = temp();
        for i in 0..20 {
            write(&root.join("src").join(format!("{i}.bin")), 100);
        }
        fs::create_dir(root.join("dst")).unwrap();
        let progress = OpProgress::new();
        progress.cancel();
        let mut problems = Problems::default();
        let done = transfer(
            &root.join("src"),
            &root.join("dst"),
            Mode::Move,
            &progress,
            &mut problems,
        );
        // On one drive a move is a single step and has already happened;
        // across drives nothing would have been deleted.
        if !done.source_gone {
            assert_eq!(names(&root.join("src")).len(), 20);
        }
        let mut problems = Problems::default();
        let done = transfer(
            &root.join("dst"),
            &root,
            Mode::Copy,
            &progress,
            &mut problems,
        );
        assert!(!done.source_gone);
        assert!(problems.is_empty());
        assert_eq!(progress.bytes(), 0);
    }

    #[test]
    fn the_problem_list_is_capped() {
        let mut problems = Problems::default();
        for i in 0..MAX_PROBLEMS + 7 {
            problems.add(Path::new("x"), format!("problem {i}"));
        }
        assert_eq!(problems.list.len(), MAX_PROBLEMS);
        assert_eq!(problems.more, 7);
    }
}
