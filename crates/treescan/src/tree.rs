//! The compact in-memory result of a scan.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

use crate::links::NO_LINK;
use crate::platform;

/// Index of a node in a [`Tree`].
pub type NodeId = u32;

/// The node for the folder that was scanned.
pub const ROOT: NodeId = 0;

/// Bits of [`Node::flags`].
pub mod flags {
    /// The node is a folder.
    pub const DIR: u16 = 1 << 0;
    /// A junction, symbolic link or mount point. It is listed but not followed.
    pub const LINK: u16 = 1 << 1;
    /// Another hard link to a file that is already counted elsewhere. The node
    /// keeps its own sizes, but they are left out of folder totals.
    pub const HARDLINK_DUP: u16 = 1 << 2;
    /// The folder could not be read, or only partly.
    pub const ERROR: u16 = 1 << 3;
    pub const HIDDEN: u16 = 1 << 4;
    pub const SYSTEM: u16 = 1 << 5;
    /// Compressed by the file system.
    pub const COMPRESSED: u16 = 1 << 6;
    pub const SPARSE: u16 = 1 << 7;
    /// A cloud placeholder whose data is not (fully) stored on this disk.
    pub const CLOUD: u16 = 1 << 8;
    /// The item has been deleted or moved away since the scan. Such a node is
    /// never listed as a child and is not part of any total.
    pub const REMOVED: u16 = 1 << 15;
}

/// One file or folder.
///
/// For a file, `size` and `allocated` are its own. For a folder they are the
/// totals of everything below it, and `files` / `dirs` count what is below it.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Node {
    /// Logical size in bytes.
    pub size: u64,
    /// Bytes allocated on disk.
    pub allocated: u64,
    pub(crate) name_off: u32,
    pub(crate) parent: NodeId,
    /// For a folder, where its children start and how many there are. A file
    /// has no children, so it keeps its link identity in these two fields
    /// instead: see [`Node::link_id`].
    pub(crate) first_child: NodeId,
    pub(crate) child_count: u32,
    /// Number of files below this folder. Zero for a file.
    pub files: u32,
    /// Number of folders below this folder. Zero for a file.
    pub dirs: u32,
    /// Last modified time, in seconds since the Unix epoch.
    pub mtime: u32,
    pub(crate) name_len: u16,
    /// See [`flags`].
    pub flags: u16,
}

const _: () = assert!(std::mem::size_of::<Node>() == 48);

impl Node {
    pub fn is_dir(&self) -> bool {
        self.has(flags::DIR)
    }

    pub fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    /// For a file, the identity that all hard links to the same data share,
    /// or `links::NO_LINK` if it is not known. Not meaningful for a folder.
    pub(crate) fn link_id(&self) -> u64 {
        (u64::from(self.child_count) << 32) | u64::from(self.first_child)
    }

    /// Splits a link identity into the two fields a file node keeps it in.
    pub(crate) fn link_fields(link_id: u64) -> (NodeId, u32) {
        (link_id as u32, (link_id >> 32) as u32)
    }
}

/// Column to sort children by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    /// Size on disk.
    Allocated,
    /// Logical size.
    Size,
    Name,
    /// Number of files below.
    Files,
    /// Last modified time.
    Modified,
}

/// Everything found by a scan.
///
/// Nodes live in one flat array and the children of a folder sit next to each
/// other, so a folder only stores where its children start and how many there
/// are. A child always has a higher index than its parent.
///
/// After the scan the tree can follow changes on disk: [`Tree::remove`],
/// [`Tree::rename`] and [`crate::refresh_children`]. Ids stay valid through
/// all of them. A removed node keeps its slot and is flagged, and anything
/// added later goes at the end of the array and is listed in `added`.
pub struct Tree {
    pub(crate) nodes: Vec<Node>,
    pub(crate) names: Vec<u8>,
    pub(crate) root_path: PathBuf,
    /// Children added after the scan, by parent. They cannot join the
    /// parent's own block of children, which has no room to grow.
    pub(crate) added: HashMap<NodeId, Vec<NodeId>>,
    /// Link identities that more than one node shares.
    pub(crate) multi_links: HashSet<u64>,
}

/// Sizes and counts that a node contributes to every folder above it.
#[derive(Clone, Copy)]
struct Totals {
    size: u64,
    allocated: u64,
    files: u32,
    dirs: u32,
}

impl Tree {
    /// Number of nodes, including the root.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }

    /// The parent of `id`, or `None` for the root.
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        (id != ROOT).then(|| self.nodes[id as usize].parent)
    }

    /// Ids of the direct children of `id`, in the order they were found.
    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        let n = &self.nodes[id as usize];
        let block = if n.is_dir() && n.child_count > 0 {
            n.first_child..n.first_child + n.child_count
        } else {
            0..0
        };
        let added = self.added.get(&id).map_or(&[][..], Vec::as_slice);
        block
            .chain(added.iter().copied())
            .filter(|&c| !self.nodes[c as usize].has(flags::REMOVED))
    }

    /// Whether `id` is a folder with something in it.
    pub fn has_children(&self, id: NodeId) -> bool {
        self.children(id).next().is_some()
    }

    /// Number of direct children of `id`.
    pub fn child_count(&self, id: NodeId) -> usize {
        self.children(id).count()
    }

    /// The direct children of `id`, sorted by `key`. Ties are broken by name.
    pub fn sorted_children(&self, id: NodeId, key: SortKey, descending: bool) -> Vec<NodeId> {
        let mut ids: Vec<NodeId> = self.children(id).collect();
        ids.sort_unstable_by(|&a, &b| {
            let (na, nb) = (&self.nodes[a as usize], &self.nodes[b as usize]);
            let by_name = || cmp_names(self.name_bytes(a), self.name_bytes(b));
            let ord = match key {
                SortKey::Allocated => na.allocated.cmp(&nb.allocated).then(na.size.cmp(&nb.size)),
                SortKey::Size => na.size.cmp(&nb.size).then(na.allocated.cmp(&nb.allocated)),
                SortKey::Files => na.files.cmp(&nb.files),
                SortKey::Modified => na.mtime.cmp(&nb.mtime),
                SortKey::Name => by_name(),
            };
            let ord = if descending { ord.reverse() } else { ord };
            ord.then_with(by_name)
        });
        ids
    }

    /// The direct child of `parent` called `name`, if there is one.
    pub fn find_child(&self, parent: NodeId, name: &str) -> Option<NodeId> {
        self.children(parent)
            .find(|&c| self.name_bytes(c) == name.as_bytes())
    }

    /// The stored name of `id`: UTF-8 on Unix, WTF-8 on Windows. Empty for the
    /// root.
    pub fn name_bytes(&self, id: NodeId) -> &[u8] {
        let n = &self.nodes[id as usize];
        &self.names[n.name_off as usize..n.name_off as usize + n.name_len as usize]
    }

    /// The name of `id` for display. The root shows its full path.
    pub fn name(&self, id: NodeId) -> Cow<'_, str> {
        if id == ROOT {
            Cow::Owned(display_path(&self.root_path))
        } else {
            String::from_utf8_lossy(self.name_bytes(id))
        }
    }

    /// The exact name of `id` as the operating system knows it.
    pub fn os_name(&self, id: NodeId) -> OsString {
        platform::bytes_to_os(self.name_bytes(id))
    }

    /// The folder that was scanned, in canonical form.
    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    /// The full path of `id`, suitable for file operations.
    pub fn path(&self, id: NodeId) -> PathBuf {
        let mut chain = Vec::new();
        let mut cur = id;
        while cur != ROOT {
            chain.push(cur);
            cur = self.nodes[cur as usize].parent;
        }
        let mut path = self.root_path.clone();
        for &c in chain.iter().rev() {
            path.push(self.os_name(c));
        }
        path
    }

    /// The full path of `id` for display, without the `\\?\` prefix that
    /// Windows uses for long paths.
    pub fn display_path(&self, id: NodeId) -> String {
        display_path(&self.path(id))
    }

    /// Bytes of memory held by the tree.
    pub fn memory_bytes(&self) -> usize {
        let added: usize = (self.added.values())
            .map(|v| v.capacity() * std::mem::size_of::<NodeId>())
            .sum();
        self.nodes.capacity() * std::mem::size_of::<Node>() + self.names.capacity() + added
    }

    /// Takes `id` and everything below it out of the tree, as after deleting
    /// it or moving it away. Folder totals above it shrink to match.
    ///
    /// If a removed file was the counted one of several hard links and
    /// another link is still in the tree, that link is counted from now on,
    /// because the data is still on disk. Removing the root does nothing.
    ///
    /// On NTFS a file's record number can be used again once the file is
    /// deleted. If files were deleted behind the tree's back, a later file
    /// can therefore look like a hard link to one of them until a new scan.
    pub fn remove(&mut self, id: NodeId) {
        let node = self.nodes[id as usize];
        if id == ROOT || node.has(flags::REMOVED) {
            return;
        }

        // Link identity to the sizes of the data, for counted links that go.
        let mut lost_links = HashMap::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            let below: Vec<NodeId> = self.children(current).collect();
            stack.extend(below);
            let n = &mut self.nodes[current as usize];
            n.flags |= flags::REMOVED;
            if !n.is_dir() && !n.has(flags::HARDLINK_DUP) && self.multi_links.contains(&n.link_id())
            {
                lost_links.insert(n.link_id(), (n.size, n.allocated));
            }
            self.added.remove(&current);
        }
        self.adjust(node.parent, Self::contribution(&node), false);

        if lost_links.is_empty() {
            return;
        }
        for i in 0..self.nodes.len() {
            let n = self.nodes[i];
            let waiting = !n.is_dir()
                && n.flags & (flags::REMOVED | flags::HARDLINK_DUP) == flags::HARDLINK_DUP;
            if !waiting {
                continue;
            }
            // The sizes come from the link that was counted: they describe
            // the same data, and the listing entry of another name for it
            // can be out of date on NTFS.
            if let Some((size, allocated)) = lost_links.remove(&n.link_id()) {
                let promoted = &mut self.nodes[i];
                promoted.flags &= !flags::HARDLINK_DUP;
                promoted.size = size;
                promoted.allocated = allocated;
                let totals = Totals {
                    size,
                    allocated,
                    files: 0,
                    dirs: 0,
                };
                self.adjust(n.parent, totals, true);
                if lost_links.is_empty() {
                    break;
                }
            }
        }
    }

    /// Gives `id` a new name, as after renaming it on disk. Renaming the
    /// root does nothing.
    pub fn rename(&mut self, id: NodeId, name: &OsStr) -> io::Result<()> {
        if id == ROOT {
            return Ok(());
        }
        let (name_off, name_len) = self.store_name(&platform::os_to_bytes(name))?;
        let node = &mut self.nodes[id as usize];
        node.name_off = name_off;
        node.name_len = name_len;
        Ok(())
    }

    /// Adds a file, or a folder that is not looked into, under `parent`.
    /// `first_seen` says whether its data is not yet counted elsewhere.
    pub(crate) fn add_leaf(
        &mut self,
        parent: NodeId,
        name: &[u8],
        entry: &platform::RawEntry,
        first_seen: bool,
    ) -> io::Result<NodeId> {
        self.check_room(1, name.len())?;
        let (name_off, name_len) = self.store_name(name)?;
        let is_dir = entry.flags & flags::DIR != 0;
        let (first_child, child_count) = if is_dir {
            (0, 0)
        } else {
            Node::link_fields(entry.link_id)
        };
        let mut node_flags = entry.flags;
        if !is_dir && !first_seen {
            node_flags |= flags::HARDLINK_DUP;
            self.multi_links.insert(entry.link_id);
        }
        let node = Node {
            size: entry.size,
            allocated: entry.allocated,
            name_off,
            parent,
            first_child,
            child_count,
            files: 0,
            dirs: 0,
            mtime: entry.mtime,
            name_len,
            flags: node_flags,
        };
        let id = self.nodes.len() as NodeId;
        self.nodes.push(node);
        self.added.entry(parent).or_default().push(id);
        self.adjust(parent, Self::contribution(&node), true);
        Ok(id)
    }

    /// Adds a freshly scanned folder under `parent`, with the given name.
    /// Returns the id its root now has.
    pub(crate) fn graft(&mut self, parent: NodeId, sub: Tree, name: &[u8]) -> io::Result<NodeId> {
        self.check_room(sub.nodes.len(), sub.names.len() + name.len())?;

        // Files in the new folder that are hard links to files already in the
        // tree must not be counted a second time.
        let candidates: HashSet<u64> = (sub.nodes.iter())
            .filter(|n| !n.is_dir() && !n.has(flags::HARDLINK_DUP) && n.link_id() != NO_LINK)
            .map(Node::link_id)
            .collect();
        let known = self.live_links(&candidates);

        let base = self.nodes.len() as NodeId;
        let name_base = self.names.len() as u32;
        self.names.extend_from_slice(&sub.names);
        let (root_name_off, root_name_len) = self.store_name(name)?;

        self.nodes.reserve(sub.nodes.len());
        for (i, mut n) in sub.nodes.into_iter().enumerate() {
            if i == 0 {
                n.parent = parent;
                n.name_off = root_name_off;
                n.name_len = root_name_len;
            } else {
                n.parent += base;
                n.name_off += name_base;
            }
            if n.is_dir() {
                if n.child_count > 0 {
                    n.first_child += base;
                }
                // Totals are rebuilt below, once duplicates are marked.
                (n.size, n.allocated, n.files, n.dirs) = (0, 0, 0, 0);
            } else if known.contains(&n.link_id()) {
                n.flags |= flags::HARDLINK_DUP;
            }
            self.nodes.push(n);
        }
        for (dir, children) in sub.added {
            let moved = children.into_iter().map(|c| c + base).collect();
            self.added.insert(dir + base, moved);
        }
        self.multi_links.extend(sub.multi_links);
        self.multi_links.extend(known);

        self.roll_up(base);
        self.added.entry(parent).or_default().push(base);
        let root = self.nodes[base as usize];
        self.adjust(parent, Self::contribution(&root), true);
        Ok(base)
    }

    /// Which of `candidates` are the link identity of a file in the tree.
    pub(crate) fn live_links(&self, candidates: &HashSet<u64>) -> HashSet<u64> {
        if candidates.is_empty() {
            return HashSet::new();
        }
        (self.nodes.iter())
            .filter(|n| !n.is_dir() && !n.has(flags::REMOVED))
            .map(Node::link_id)
            .filter(|id| candidates.contains(id))
            .collect()
    }

    /// What `node` adds to the totals of every folder above it.
    fn contribution(node: &Node) -> Totals {
        if node.is_dir() {
            Totals {
                size: node.size,
                allocated: node.allocated,
                files: node.files,
                dirs: 1 + node.dirs,
            }
        } else if node.has(flags::HARDLINK_DUP) {
            Totals {
                size: 0,
                allocated: 0,
                files: 1,
                dirs: 0,
            }
        } else {
            Totals {
                size: node.size,
                allocated: node.allocated,
                files: 1,
                dirs: 0,
            }
        }
    }

    /// Adds `totals` to, or takes them from, `from` and every folder above it.
    fn adjust(&mut self, from: NodeId, totals: Totals, add: bool) {
        let mut current = from;
        loop {
            let n = &mut self.nodes[current as usize];
            if add {
                n.size += totals.size;
                n.allocated += totals.allocated;
                n.files += totals.files;
                n.dirs += totals.dirs;
            } else {
                n.size = n.size.saturating_sub(totals.size);
                n.allocated = n.allocated.saturating_sub(totals.allocated);
                n.files = n.files.saturating_sub(totals.files);
                n.dirs = n.dirs.saturating_sub(totals.dirs);
            }
            if current == ROOT {
                break;
            }
            current = n.parent;
        }
    }

    /// Fails if `nodes` more nodes or `name_bytes` more bytes of names would
    /// outgrow the 32 bit ids and offsets.
    fn check_room(&self, nodes: usize, name_bytes: usize) -> io::Result<()> {
        let fits = self.nodes.len() + nodes < NodeId::MAX as usize
            && self.names.len() + name_bytes <= u32::MAX as usize;
        if fits {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "too many files for one scan",
            ))
        }
    }

    /// Appends `name` to the pool of names and returns where it is.
    fn store_name(&mut self, name: &[u8]) -> io::Result<(u32, u16)> {
        let len = u16::try_from(name.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "the name is too long"))?;
        self.check_room(0, name.len())?;
        let offset = self.names.len() as u32;
        self.names.extend_from_slice(name);
        Ok((offset, len))
    }

    /// Adds every node's sizes and counts to its parent. Children always come
    /// after their parent, so one backwards pass covers the whole tree.
    pub(crate) fn finalize(&mut self) {
        self.roll_up(ROOT);
    }

    /// The same for the nodes after `start`, which must all lie below it.
    fn roll_up(&mut self, start: NodeId) {
        for i in (start as usize + 1..self.nodes.len()).rev() {
            let n = self.nodes[i];
            let p = &mut self.nodes[n.parent as usize];
            if n.is_dir() {
                p.dirs += 1 + n.dirs;
                p.files += n.files;
                p.size += n.size;
                p.allocated += n.allocated;
            } else {
                p.files += 1;
                if !n.has(flags::HARDLINK_DUP) {
                    p.size += n.size;
                    p.allocated += n.allocated;
                }
            }
        }
    }
}

/// Orders names without regard to ASCII case, the way file managers do.
fn cmp_names(a: &[u8], b: &[u8]) -> Ordering {
    let lower_a = a.iter().map(u8::to_ascii_lowercase);
    let lower_b = b.iter().map(u8::to_ascii_lowercase);
    lower_a.cmp(lower_b).then_with(|| a.cmp(b))
}

/// `path` the way File Explorer shows it, without the `\\?\` in front that
/// Windows uses for long paths.
pub fn display_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        s.into_owned()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct Builder(Tree);

    impl Builder {
        fn new() -> Self {
            let mut b = Builder(Tree {
                nodes: Vec::new(),
                names: Vec::new(),
                root_path: PathBuf::from("root"),
                added: HashMap::new(),
                multi_links: HashSet::new(),
            });
            b.push(ROOT, "", flags::DIR, 0, 0);
            b
        }

        fn push(&mut self, parent: NodeId, name: &str, flags: u16, size: u64, alloc: u64) {
            let t = &mut self.0;
            t.nodes.push(Node {
                size,
                allocated: alloc,
                name_off: t.names.len() as u32,
                parent,
                first_child: 0,
                child_count: 0,
                files: 0,
                dirs: 0,
                mtime: size as u32,
                name_len: name.len() as u16,
                flags,
            });
            t.names.extend_from_slice(name.as_bytes());
        }

        /// Adds `children` under `parent` as one contiguous block and returns
        /// the id of the first.
        fn children(&mut self, parent: NodeId, children: &[(&str, u16, u64, u64)]) -> NodeId {
            let first = self.0.nodes.len() as NodeId;
            for &(name, flags, size, alloc) in children {
                self.push(parent, name, flags, size, alloc);
            }
            let p = &mut self.0.nodes[parent as usize];
            p.first_child = first;
            p.child_count = children.len() as u32;
            first
        }
    }

    pub(crate) fn sample() -> Tree {
        let mut b = Builder::new();
        let first = b.children(
            ROOT,
            &[
                ("b.txt", 0, 100, 4096),
                ("Docs", flags::DIR, 0, 0),
                ("a.txt", 0, 5000, 8192),
                ("empty", flags::DIR, 0, 0),
            ],
        );
        let docs = first + 1;
        let first = b.children(
            docs,
            &[
                ("big.bin", 0, 1_000_000, 1_003_520),
                ("link.bin", flags::HARDLINK_DUP, 1_000_000, 1_003_520),
                ("deep", flags::DIR, 0, 0),
            ],
        );
        b.children(first + 2, &[("x", 0, 1, 4096)]);
        b.0.finalize();
        b.0
    }

    #[test]
    fn totals_roll_up_and_hard_links_count_once() {
        let t = sample();
        let root = t.node(ROOT);
        assert_eq!(root.size, 100 + 5000 + 1_000_000 + 1);
        assert_eq!(root.allocated, 4096 + 8192 + 1_003_520 + 4096);
        assert_eq!(root.files, 5);
        assert_eq!(root.dirs, 3);

        let docs = t.find_child(ROOT, "Docs").unwrap();
        assert_eq!(t.node(docs).size, 1_000_001);
        assert_eq!(t.node(docs).files, 3);
        assert_eq!(t.node(docs).dirs, 1);

        let dup = t.find_child(docs, "link.bin").unwrap();
        assert_eq!(t.node(dup).size, 1_000_000);
    }

    #[test]
    fn sorts_children_by_each_key() {
        let t = sample();
        let names = |key, desc| -> Vec<String> {
            t.sorted_children(ROOT, key, desc)
                .into_iter()
                .map(|c| t.name(c).into_owned())
                .collect()
        };
        assert_eq!(
            names(SortKey::Allocated, true),
            ["Docs", "a.txt", "b.txt", "empty"]
        );
        assert_eq!(
            names(SortKey::Size, false),
            ["empty", "b.txt", "a.txt", "Docs"]
        );
        assert_eq!(
            names(SortKey::Name, false),
            ["a.txt", "b.txt", "Docs", "empty"]
        );
        assert_eq!(
            names(SortKey::Name, true),
            ["empty", "Docs", "b.txt", "a.txt"]
        );
        assert_eq!(
            names(SortKey::Files, true),
            ["Docs", "a.txt", "b.txt", "empty"]
        );
    }

    #[test]
    fn paths_and_parents() {
        let t = sample();
        let docs = t.find_child(ROOT, "Docs").unwrap();
        let deep = t.find_child(docs, "deep").unwrap();
        let x = t.find_child(deep, "x").unwrap();
        assert_eq!(
            t.path(x),
            Path::new("root").join("Docs").join("deep").join("x")
        );
        assert_eq!(t.parent(x), Some(deep));
        assert_eq!(t.parent(ROOT), None);
        assert_eq!(t.child_count(x), 0);
        assert!(!t.has_children(x));
        assert_eq!(t.name(ROOT), "root");
    }

    #[test]
    fn display_path_drops_the_long_path_prefix() {
        assert_eq!(display_path(Path::new(r"\\?\C:\Users\me")), r"C:\Users\me");
        assert_eq!(
            display_path(Path::new(r"\\?\UNC\server\share\x")),
            r"\\server\share\x"
        );
        assert_eq!(display_path(Path::new("/home/me")), "/home/me");
    }
}
