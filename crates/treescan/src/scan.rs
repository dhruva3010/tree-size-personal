//! The parallel directory walk.
//!
//! Every directory is one task on a work-stealing thread pool. A task lists
//! its directory into a buffer owned by the worker thread, then takes a short
//! lock to append all the entries to the tree as one contiguous block, and
//! finally queues a task for each sub-directory. The lock is only held for a
//! memory copy, so threads spend nearly all their time in the file system.

use std::cell::Cell;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::links::{LinkSet, NO_LINK};
use crate::platform::{self, DirBuf, DirPath, Volume};
use crate::tree::{flags, Node, NodeId, Tree, ROOT};

/// How a scan should run.
#[derive(Clone, Debug)]
pub struct ScanOptions {
    /// Number of worker threads. Zero picks a number from the CPU count.
    pub threads: usize,
    /// Count data shared by several hard links once. Extra links are flagged
    /// with [`flags::HARDLINK_DUP`] and left out of folder totals.
    pub dedupe_hard_links: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            threads: 0,
            dedupe_hard_links: true,
        }
    }
}

/// Live counters for a running scan. Share one with [`scan`] and read it from
/// another thread to show progress, or call [`Progress::cancel`] to stop.
#[derive(Default)]
pub struct Progress {
    files: AtomicU64,
    dirs: AtomicU64,
    size: AtomicU64,
    allocated: AtomicU64,
    errors: AtomicU64,
    cancelled: AtomicBool,
}

/// A point-in-time copy of [`Progress`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProgressSnapshot {
    pub files: u64,
    pub dirs: u64,
    /// Logical bytes found so far.
    pub size: u64,
    /// Bytes on disk found so far.
    pub allocated: u64,
    /// Folders that could not be read.
    pub errors: u64,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the scan to stop. It returns soon after with what it has.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            files: self.files.load(Ordering::Relaxed),
            dirs: self.dirs.load(Ordering::Relaxed),
            size: self.size.load(Ordering::Relaxed),
            allocated: self.allocated.load(Ordering::Relaxed),
            errors: self.errors.load(Ordering::Relaxed),
        }
    }
}

/// A folder that could not be read, or only partly.
#[derive(Debug)]
pub struct ScanError {
    pub node: NodeId,
    pub error: io::Error,
}

/// The result of [`scan`].
pub struct ScanOutcome {
    pub tree: Tree,
    /// Folders that could not be read. Their nodes carry [`flags::ERROR`].
    pub errors: Vec<ScanError>,
    /// The scan was cancelled, so the tree is incomplete.
    pub cancelled: bool,
    pub elapsed: Duration,
}

/// Scans `root` and everything below it.
///
/// Fails only if `root` itself cannot be opened or is not a folder. Folders
/// below it that cannot be read are reported in [`ScanOutcome::errors`].
pub fn scan(root: &Path, options: &ScanOptions, progress: &Progress) -> io::Result<ScanOutcome> {
    let started = Instant::now();
    let (root_dir, root_path, volume) = platform::open_root(root)?;

    let threads = match options.threads {
        0 => std::thread::available_parallelism().map_or(4, usize::from),
        n => n,
    }
    .clamp(1, 64);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .thread_name(|i| format!("treescan-{i}"))
        .build()
        .map_err(io::Error::other)?;

    let root_mtime = std::fs::metadata(&root_path)
        .and_then(|md| md.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| platform::clamp_time(d.as_secs() as i64));

    let mut nodes = Vec::with_capacity(1024);
    nodes.push(Node {
        size: 0,
        allocated: 0,
        name_off: 0,
        parent: ROOT,
        first_child: 0,
        child_count: 0,
        files: 0,
        dirs: 0,
        mtime: root_mtime,
        name_len: 0,
        flags: flags::DIR,
    });

    let shared = Shared {
        build: Mutex::new(Build {
            nodes,
            names: Vec::new(),
            links: volume.link_set(options.dedupe_hard_links),
            errors: Vec::new(),
        }),
        volume,
        progress,
    };

    pool.scope(|scope| scan_dir(scope, &shared, root_dir, ROOT));
    drop(pool);

    let Build {
        mut nodes,
        mut names,
        errors,
        ..
    } = shared.build.into_inner().unwrap_or_else(|e| e.into_inner());
    nodes.shrink_to_fit();
    names.shrink_to_fit();

    let mut tree = Tree {
        nodes,
        names,
        root_path,
    };
    tree.finalize();

    Ok(ScanOutcome {
        tree,
        errors,
        cancelled: progress.is_cancelled(),
        elapsed: started.elapsed(),
    })
}

struct Shared<'a> {
    build: Mutex<Build>,
    volume: Volume,
    progress: &'a Progress,
}

/// The tree while it is being built. Guarded by one lock.
struct Build {
    nodes: Vec<Node>,
    names: Vec<u8>,
    links: LinkSet,
    errors: Vec<ScanError>,
}

thread_local! {
    /// Each worker's reusable listing buffer.
    static SCRATCH: Cell<Option<Box<DirBuf>>> = const { Cell::new(None) };
}

fn scan_dir<'s>(scope: &rayon::Scope<'s>, shared: &'s Shared<'s>, dir: DirPath, node: NodeId) {
    if shared.progress.is_cancelled() {
        return;
    }
    let mut buf = SCRATCH.take().unwrap_or_default();
    buf.clear();

    let result = platform::read_dir(&dir, &shared.volume, &mut buf);
    let first_child = append(shared, node, &buf, result.err());

    if let Some(first_child) = first_child {
        for (i, entry) in buf.entries.iter().enumerate() {
            if entry.flags & flags::DIR != 0 && entry.flags & flags::LINK == 0 {
                let child_dir = dir.join(buf.name(entry));
                let child_node = first_child + i as NodeId;
                scope.spawn(move |scope| scan_dir(scope, shared, child_dir, child_node));
            }
        }
    }
    SCRATCH.set(Some(buf));
}

/// Adds the entries in `buf` to the tree as the children of `node` and
/// returns the id of the first one. Returns `None` if nothing was added.
fn append(
    shared: &Shared<'_>,
    node: NodeId,
    buf: &DirBuf,
    error: Option<io::Error>,
) -> Option<NodeId> {
    let (mut files, mut dirs, mut size, mut allocated) = (0u64, 0u64, 0u64, 0u64);
    let mut error = error;
    let mut first_child = None;

    {
        let mut guard = shared.build.lock().unwrap_or_else(|e| e.into_inner());
        let build = &mut *guard;

        // Node ids and name offsets are 32 bit. A tree that would outgrow
        // them (billions of files) stops growing here instead of wrapping.
        let fits = build.nodes.len() + buf.entries.len() < NodeId::MAX as usize
            && build.names.len() + buf.names.len() <= u32::MAX as usize;

        if !fits {
            error.get_or_insert_with(|| {
                io::Error::new(io::ErrorKind::OutOfMemory, "too many files for one scan")
            });
        } else if !buf.entries.is_empty() {
            let first = build.nodes.len() as NodeId;
            let name_base = build.names.len() as u32;
            build.names.extend_from_slice(&buf.names);
            build.nodes.reserve(buf.entries.len());

            for entry in &buf.entries {
                let mut entry_flags = entry.flags;
                if entry_flags & flags::DIR != 0 {
                    dirs += 1;
                } else {
                    files += 1;
                    if entry.link_id != NO_LINK && !build.links.insert(entry.link_id) {
                        entry_flags |= flags::HARDLINK_DUP;
                    } else {
                        size += entry.size;
                        allocated += entry.allocated;
                    }
                }
                build.nodes.push(Node {
                    size: entry.size,
                    allocated: entry.allocated,
                    name_off: name_base + entry.name_off,
                    parent: node,
                    first_child: 0,
                    child_count: 0,
                    files: 0,
                    dirs: 0,
                    mtime: entry.mtime,
                    name_len: entry.name_len,
                    flags: entry_flags,
                });
            }

            let parent = &mut build.nodes[node as usize];
            parent.first_child = first;
            parent.child_count = buf.entries.len() as u32;
            first_child = Some(first);
        }

        if let Some(error) = error.take() {
            build.nodes[node as usize].flags |= flags::ERROR;
            build.errors.push(ScanError { node, error });
            shared.progress.errors.fetch_add(1, Ordering::Relaxed);
        }
    }

    let p = shared.progress;
    p.files.fetch_add(files, Ordering::Relaxed);
    p.dirs.fetch_add(dirs, Ordering::Relaxed);
    p.size.fetch_add(size, Ordering::Relaxed);
    p.allocated.fetch_add(allocated, Ordering::Relaxed);

    first_child
}
