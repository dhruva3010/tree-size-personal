//! The parallel directory walk.
//!
//! Every directory is one task on a work-stealing thread pool. A task lists
//! its directory into a buffer owned by the worker thread, then takes a short
//! lock to append all the entries to the tree as one contiguous block, and
//! finally queues a task for each sub-directory. The lock is only held for a
//! memory copy, so threads spend nearly all their time in the file system.

use std::cell::Cell;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rayon::prelude::*;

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
            multi_links: Vec::new(),
            errors: Vec::new(),
        }),
        volume,
        progress,
    };

    pool.scope(|scope| scan_dir(scope, &shared, root_dir, ROOT));

    let Build {
        mut nodes,
        mut names,
        multi_links,
        errors,
        ..
    } = shared.build.into_inner().unwrap_or_else(|e| e.into_inner());
    nodes.shrink_to_fit();
    names.shrink_to_fit();

    let mut tree = Tree {
        nodes,
        names,
        root_path,
        added: HashMap::new(),
        multi_links: multi_links.into_iter().collect(),
    };
    if !progress.is_cancelled() {
        recheck_hard_links(&pool, &mut tree);
    }
    drop(pool);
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
    /// Link identities that were seen more than once.
    multi_links: Vec<u64>,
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
    platform::refine(&dir, &mut buf);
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
                let (mut first_child, mut child_count) = (0, 0);
                if entry_flags & flags::DIR != 0 {
                    dirs += 1;
                } else {
                    files += 1;
                    (first_child, child_count) = Node::link_fields(entry.link_id);
                    if entry.link_id != NO_LINK && !build.links.insert(entry.link_id) {
                        entry_flags |= flags::HARDLINK_DUP;
                        build.multi_links.push(entry.link_id);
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
                    first_child,
                    child_count,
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

/// Reads the sizes of hard-linked files again, from the files themselves.
///
/// A directory listing shows the sizes recorded for that one name. When a
/// file has several names and was changed through one of them, for example
/// compressed by Windows after it was linked, the other names can still show
/// the old numbers. Asking the file directly gives every link the same,
/// current answer, so totals do not depend on which link was found first.
fn recheck_hard_links(pool: &rayon::ThreadPool, tree: &mut Tree) {
    if tree.multi_links.is_empty() {
        return;
    }
    let multi = std::mem::take(&mut tree.multi_links);
    let is_multi = |n: &Node| !n.is_dir() && multi.contains(&n.link_id());

    // One query per file, through the link that is being counted.
    let counted: Vec<NodeId> = (tree.nodes.iter().enumerate())
        .filter(|(_, n)| {
            is_multi(n) && n.flags & (flags::HARDLINK_DUP | flags::LINK | flags::CLOUD) == 0
        })
        .map(|(i, _)| i as NodeId)
        .collect();
    let shared_tree = &*tree;
    let sizes: HashMap<u64, (u64, u64)> = pool.install(|| {
        counted
            .par_iter()
            .filter_map(|&id| {
                let sizes = platform::file_sizes(&shared_tree.path(id)).ok()?;
                Some((shared_tree.node(id).link_id(), sizes))
            })
            .collect()
    });

    for node in tree.nodes.iter_mut().filter(|n| is_multi(n)) {
        if let Some(&(size, allocated)) = sizes.get(&node.link_id()) {
            node.size = size;
            node.allocated = allocated;
        }
    }
    tree.multi_links = multi;
}

/// What [`refresh_children`] changed.
#[derive(Debug, Default)]
pub struct Refreshed {
    /// Nodes for items that were not in the tree before.
    pub added: Vec<NodeId>,
    /// Number of items that were in the tree but are gone from disk.
    pub removed: usize,
}

/// Brings the direct children of the folder `dir` in line with what is on
/// disk now: items that have appeared are scanned and added, and items that
/// are gone are removed. Items that are still there are left as they are.
///
/// This is how the tree follows a copy or a move into a folder without the
/// whole drive being scanned again.
pub fn refresh_children(
    tree: &mut Tree,
    dir: NodeId,
    options: &ScanOptions,
) -> io::Result<Refreshed> {
    if !tree.node(dir).is_dir() || tree.node(dir).has(flags::REMOVED | flags::LINK) {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "only a folder that is in the tree can be refreshed",
        ));
    }
    let path = tree.path(dir);
    let (dir_path, _, volume) = platform::open_root(&path)?;
    let mut buf = DirBuf::default();
    platform::read_dir(&dir_path, &volume, &mut buf)?;
    platform::refine(&dir_path, &mut buf);

    let mut known: HashMap<Vec<u8>, NodeId> = tree
        .children(dir)
        .map(|c| (tree.name_bytes(c).to_vec(), c))
        .collect();
    let new: Vec<&platform::RawEntry> = (buf.entries.iter())
        .filter(|e| known.remove(buf.name(e)).is_none())
        .collect();

    // New files that are hard links to files already in the tree must not be
    // counted a second time.
    let mut seen = match options.dedupe_hard_links {
        true => tree.live_links(
            &(new.iter())
                .filter(|e| e.flags & flags::DIR == 0 && e.link_id != NO_LINK)
                .map(|e| e.link_id)
                .collect(),
        ),
        false => Default::default(),
    };

    let mut refreshed = Refreshed::default();
    for entry in new {
        let name = buf.name(entry);
        let id = if entry.flags & flags::DIR != 0 && entry.flags & flags::LINK == 0 {
            let folder = path.join(platform::bytes_to_os(name));
            let outcome = scan(&folder, options, &Progress::new())?;
            tree.graft(dir, outcome.tree, name)?
        } else {
            let countable = options.dedupe_hard_links
                && entry.flags & flags::DIR == 0
                && entry.link_id != NO_LINK;
            let first_seen = !countable || seen.insert(entry.link_id);
            tree.add_leaf(dir, name, entry, first_seen)?
        };
        refreshed.added.push(id);
    }

    refreshed.removed = known.len();
    for id in known.into_values() {
        tree.remove(id);
    }
    Ok(refreshed)
}
