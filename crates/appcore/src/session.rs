use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;
use treescan::{NodeId, ProgressSnapshot, ScanOutcome, SortKey, Tree, View, ROOT};

/// The most rows one request may return. A screen shows far fewer; the limit
/// only stops a faulty caller from asking for millions.
const MAX_PAGE: usize = 1_000;

/// One row of the tree view, ready to draw.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowInfo {
    pub id: NodeId,
    pub depth: u16,
    pub name: String,
    pub is_dir: bool,
    pub expanded: bool,
    /// The row is a folder with something in it.
    pub expandable: bool,
    /// Logical size in bytes.
    pub size: u64,
    /// Bytes on disk.
    pub allocated: u64,
    pub files: u32,
    pub dirs: u32,
    /// Last modified, in seconds since the Unix epoch. Zero if unknown.
    pub modified: u32,
    /// The node's `treescan::flags`.
    pub flags: u16,
    /// Share of the parent's size on disk, from 0 to 100.
    pub percent: f32,
}

/// A window of rows and the total number of rows there are.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub total: usize,
    pub start: usize,
    pub rows: Vec<RowInfo>,
}

/// The result of expanding or collapsing a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Toggled {
    /// Where the row is in the list.
    pub index: usize,
    pub expanded: bool,
    /// Number of rows after the change.
    pub total: usize,
}

/// The headline numbers of a finished scan.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub root: String,
    pub files: u32,
    pub dirs: u32,
    pub size: u64,
    pub allocated: u64,
    /// Folders that could not be read.
    pub unreadable: usize,
    pub elapsed_ms: u64,
    pub cancelled: bool,
    /// Memory held by the scan result.
    pub memory_bytes: usize,
    /// Number of rows currently visible.
    pub rows: usize,
}

/// A folder that could not be read, and why.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanFailure {
    pub path: String,
    pub reason: String,
}

/// Counters of a running scan.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressInfo {
    pub files: u64,
    pub dirs: u64,
    pub size: u64,
    pub allocated: u64,
    pub unreadable: u64,
    pub elapsed_ms: u64,
}

impl ProgressInfo {
    pub fn new(snapshot: ProgressSnapshot, elapsed: Duration) -> Self {
        ProgressInfo {
            files: snapshot.files,
            dirs: snapshot.dirs,
            size: snapshot.size,
            allocated: snapshot.allocated,
            unreadable: snapshot.errors,
            elapsed_ms: elapsed.as_millis() as u64,
        }
    }
}

static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

/// A finished scan and the state of the tree view over it.
pub struct Session {
    pub(crate) tree: Tree,
    pub(crate) view: View,
    failures: Vec<ScanFailure>,
    elapsed: Duration,
    cancelled: bool,
    /// Different for every session, so that work started on one result is
    /// never applied to another.
    pub(crate) serial: u64,
}

impl Session {
    pub fn new(outcome: ScanOutcome) -> Session {
        let failures = (outcome.errors.iter())
            .map(|e| ScanFailure {
                path: outcome.tree.display_path(e.node),
                reason: e.error.to_string(),
            })
            .collect();
        let view = View::new(&outcome.tree);
        Session {
            tree: outcome.tree,
            view,
            failures,
            elapsed: outcome.elapsed,
            cancelled: outcome.cancelled,
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub fn summary(&self) -> Summary {
        let root = self.tree.node(ROOT);
        Summary {
            root: self.tree.name(ROOT).into_owned(),
            files: root.files,
            dirs: root.dirs,
            size: root.size,
            allocated: root.allocated,
            unreadable: self.failures.len(),
            elapsed_ms: self.elapsed.as_millis() as u64,
            cancelled: self.cancelled,
            memory_bytes: self.tree.memory_bytes(),
            rows: self.view.len(),
        }
    }

    /// Folders that could not be read.
    pub fn failures(&self) -> &[ScanFailure] {
        &self.failures
    }

    /// The rows from `start` up to but not including `end`.
    pub fn rows(&self, start: usize, end: usize) -> Page {
        let end = end.min(start.saturating_add(MAX_PAGE));
        let rows = self.view.rows(start..end);
        Page {
            total: self.view.len(),
            start: start.min(self.view.len()),
            rows: rows.iter().map(|r| self.row_info(r.id, r.depth)).collect(),
        }
    }

    /// Expands the row showing `id` if it is collapsed, and the other way
    /// round. Returns `None` if `id` is not visible.
    pub fn toggle(&mut self, id: NodeId) -> Option<Toggled> {
        let index = self.view.index_of(id)?;
        let expanded = self.view.toggle(&self.tree, index);
        Some(Toggled {
            index,
            expanded,
            total: self.view.len(),
        })
    }

    /// Sorts by `key`: `allocated`, `size`, `name`, `files` or `modified`.
    /// Returns the number of visible rows.
    pub fn set_sort(&mut self, key: &str, descending: bool) -> Result<usize, String> {
        let key = match key {
            "allocated" => SortKey::Allocated,
            "size" => SortKey::Size,
            "name" => SortKey::Name,
            "files" => SortKey::Files,
            "modified" => SortKey::Modified,
            other => return Err(format!("unknown sort key {other:?}")),
        };
        self.view.set_sort(&self.tree, key, descending);
        Ok(self.view.len())
    }

    /// Collapses everything below the top level. Returns the number of
    /// visible rows.
    pub fn collapse_all(&mut self) -> usize {
        self.view.collapse_all(&self.tree);
        self.view.len()
    }

    fn row_info(&self, id: NodeId, depth: u16) -> RowInfo {
        let node = self.tree.node(id);
        let percent = match self.tree.parent(id) {
            None => 100.0,
            Some(parent) => {
                let whole = self.tree.node(parent).allocated;
                if whole == 0 {
                    0.0
                } else {
                    // An extra hard link is not part of its folder's total, so
                    // its share is capped rather than shown above 100.
                    (node.allocated as f64 / whole as f64 * 100.0).min(100.0) as f32
                }
            }
        };
        RowInfo {
            id,
            depth,
            name: self.tree.name(id).into_owned(),
            is_dir: node.is_dir(),
            expanded: self.view.is_expanded(id),
            expandable: self.tree.has_children(id),
            size: node.size,
            allocated: node.allocated,
            files: node.files,
            dirs: node.dirs,
            modified: node.mtime,
            flags: node.flags,
            percent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use treescan::{scan, Progress, ScanOptions};

    fn write(path: &Path, len: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7u8; len]).unwrap();
    }

    fn session() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(&root.join("big").join("one.bin"), 300_000);
        write(&root.join("big").join("two.bin"), 100_000);
        write(&root.join("small").join("note.txt"), 5_000);
        write(&root.join("top.bin"), 50_000);
        let outcome = scan(root, &ScanOptions::default(), &Progress::new()).unwrap();
        (dir, Session::new(outcome))
    }

    fn names(page: &Page) -> Vec<&str> {
        page.rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn summary_and_first_page() {
        let (_dir, session) = session();
        let summary = session.summary();
        assert_eq!(summary.files, 4);
        assert_eq!(summary.dirs, 2);
        assert_eq!(summary.size, 455_000);
        assert_eq!(summary.rows, 4);
        assert_eq!(summary.unreadable, 0);
        assert!(!summary.cancelled);

        let page = session.rows(0, 100);
        assert_eq!(page.total, 4);
        assert_eq!(&names(&page)[1..], ["big", "top.bin", "small"]);
        let root = &page.rows[0];
        assert!(root.is_dir && root.expanded && root.expandable);
        assert_eq!(root.depth, 0);
        assert_eq!(root.percent, 100.0);

        let big = &page.rows[1];
        assert_eq!((big.depth, big.files, big.size), (1, 2, 400_000));
        assert!(big.expandable && !big.expanded);
        let shares: f32 = page.rows[1..].iter().map(|r| r.percent).sum();
        assert!((shares - 100.0).abs() < 0.01, "shares add up to {shares}");
    }

    #[test]
    fn paging_is_clipped() {
        let (_dir, session) = session();
        let page = session.rows(2, 3);
        assert_eq!((page.start, page.total), (2, 4));
        assert_eq!(names(&page), ["top.bin"]);
        assert!(session.rows(10, 20).rows.is_empty());
        assert_eq!(session.rows(1, usize::MAX).rows.len(), 3);
    }

    #[test]
    fn toggling_and_sorting() {
        let (_dir, mut session) = session();
        let big = session.rows(1, 2).rows[0].id;

        let opened = session.toggle(big).unwrap();
        assert_eq!(
            opened,
            Toggled {
                index: 1,
                expanded: true,
                total: 6
            }
        );
        let page = session.rows(0, 100);
        assert_eq!(&names(&page)[1..4], ["big", "one.bin", "two.bin"]);
        assert_eq!(page.rows[2].depth, 2);
        assert!((page.rows[2].percent - 75.0).abs() < 1.0);

        assert_eq!(session.set_sort("name", false), Ok(6));
        let page = session.rows(0, 100);
        assert_eq!(
            &names(&page)[1..],
            ["big", "one.bin", "two.bin", "small", "top.bin"]
        );
        assert!(session.set_sort("colour", true).is_err());

        let closed = session.toggle(big).unwrap();
        assert!(!closed.expanded);
        assert_eq!(closed.total, 4);
        // A row that is not visible cannot be toggled.
        assert_eq!(session.toggle(page.rows[2].id), None);

        session.toggle(big);
        assert_eq!(session.collapse_all(), 4);
    }

    #[test]
    fn rows_serialize_in_camel_case() {
        let (_dir, session) = session();
        let json = serde_json::to_value(&session.rows(0, 1).rows[0]).unwrap();
        for key in ["isDir", "expandable", "allocated", "modified", "percent"] {
            assert!(json.get(key).is_some(), "missing {key} in {json}");
        }
        let json = serde_json::to_value(session.summary()).unwrap();
        assert!(json.get("elapsedMs").is_some() && json.get("memoryBytes").is_some());
    }
}
