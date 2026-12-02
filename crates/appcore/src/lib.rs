//! What the desktop app shows and does, kept free of any window or web view
//! so it can be built and tested anywhere.
//!
//! A [`Session`] is one finished scan together with the rows currently
//! visible in the tree view. The interface asks it for a window of rows,
//! toggles folders, and changes the sort order. [`drives::list`] finds the
//! drives to offer for scanning.
//!
//! [`manage`] deletes, renames, copies and moves what the tree shows, and
//! keeps the tree in step with the disk. [`fileops`] is the part of that
//! which touches the disk.

pub mod drives;
pub mod fileops;
pub mod manage;
mod session;
mod shell;

pub use manage::{Change, ItemInfo, ProblemInfo, Slot};
pub use session::{Page, ProgressInfo, RowInfo, ScanFailure, Session, Summary, Toggled};
