//! Fast, memory efficient directory size scanner.
//!
//! [`scan`] walks a directory tree on several threads and returns a compact
//! [`Tree`]: one 48 byte [`Node`] per file or folder plus a shared pool of
//! names. Folder totals (size, size on disk, file and folder counts) are
//! computed once after the walk, so every query afterwards is a lookup.
//!
//! On Windows the scanner reads sizes straight from directory listings, so a
//! file is never opened, and it does not follow junctions or symbolic links.
//! Extra hard links to a file that was already seen are flagged and left out
//! of folder totals, so shared data is counted once.

#![deny(unsafe_op_in_unsafe_fn)]

mod links;
mod platform;
mod scan;
mod tree;
mod view;
mod wtf8;

pub use scan::{
    refresh_children, scan, Progress, ProgressSnapshot, Refreshed, ScanError, ScanOptions,
    ScanOutcome,
};
pub use tree::{display_path, flags, Node, NodeId, SortKey, Tree, ROOT};
pub use view::{Row, View};
