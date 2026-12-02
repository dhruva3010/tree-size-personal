//! What the desktop app shows and does, kept free of any window or web view
//! so it can be built and tested anywhere.
//!
//! A [`Session`] is one finished scan together with the rows currently
//! visible in the tree view. The interface asks it for a window of rows,
//! toggles folders, and changes the sort order. [`drives::list`] finds the
//! drives to offer for scanning.

pub mod drives;
mod session;

pub use session::{Page, ProgressInfo, RowInfo, ScanFailure, Session, Summary, Toggled};
