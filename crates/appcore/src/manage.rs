//! File management on a scan result: delete, rename, copy, move, refresh and
//! show in the file manager.
//!
//! Every action works in three steps. With the result locked it looks up
//! what to act on. With the lock released it does the work on disk, which
//! can take a while. With the result locked again it brings the tree in line
//! with what happened, so sizes are right without a new scan.
//!
//! Two rules hold for every action that changes something. The scanned
//! folder itself is never changed. And nothing is done to an item whose kind
//! on disk no longer matches the scan, so that what the list shows as a file
//! is never deleted as a whole folder.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use treescan::{flags, refresh_children, NodeId, ScanOptions, ROOT};

use crate::fileops::{self, Mode, OpProgress, Problems};
use crate::session::{Session, Summary};
use crate::shell;

/// Where the app keeps its scan result. `None` until a scan has finished.
pub type Slot = Mutex<Option<Session>>;

const NO_RESULT: &str = "There is no scan result to work on.";
const REPLACED: &str = "The scan result changed in the meantime, so the list was not updated.";
const NOT_LISTED: &str = "That item is no longer in the list.";
const ROOT_REFUSED: &str = "The scanned folder itself cannot be changed here.";
const CHANGED: &str = "It has changed on disk since the scan. Refresh the folder first.";

/// What the interface needs to know about one item before acting on it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemInfo {
    pub id: NodeId,
    pub name: String,
    /// The full path, as File Explorer shows it.
    pub path: String,
    pub is_dir: bool,
    /// A junction or symbolic link.
    pub is_link: bool,
    /// The scanned folder itself.
    pub is_root: bool,
    pub size: u64,
    pub allocated: u64,
    pub files: u32,
    pub dirs: u32,
}

/// Something an action could not do.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProblemInfo {
    pub path: String,
    pub reason: String,
}

/// The state of things after an action.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// The totals of the scan result as they are now.
    pub summary: Summary,
    /// Number of items the action was carried out on.
    pub done: usize,
    pub problems: Vec<ProblemInfo>,
    /// Problems beyond the ones listed.
    pub more_problems: usize,
    pub cancelled: bool,
    /// The item to select now, if the action points at one.
    pub focus: Option<NodeId>,
    /// The row `focus` is on, if it is visible.
    pub focus_index: Option<usize>,
}

/// An item to act on, as looked up in the tree.
struct Target {
    id: NodeId,
    path: PathBuf,
    /// A folder of its own, as opposed to a file or a link.
    real_dir: bool,
}

/// How a target compares with what is on disk now.
enum OnDisk {
    AsScanned,
    Missing,
    Changed,
}

impl Target {
    fn on_disk(&self) -> OnDisk {
        match fileops::is_real_dir(&self.path) {
            Ok(real_dir) if real_dir == self.real_dir => OnDisk::AsScanned,
            Ok(_) => OnDisk::Changed,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => OnDisk::Missing,
            // Leave it to the action itself to report what is wrong.
            Err(_) => OnDisk::AsScanned,
        }
    }
}

impl Session {
    /// Details of the item `id`, or `None` if it is not in the tree.
    pub fn item(&self, id: NodeId) -> Option<ItemInfo> {
        let node = self.live(id).ok()?;
        Some(ItemInfo {
            id,
            name: self.tree.name(id).into_owned(),
            path: self.tree.display_path(id),
            is_dir: node.is_dir(),
            is_link: node.has(flags::LINK),
            is_root: id == ROOT,
            size: node.size,
            allocated: node.allocated,
            files: node.files,
            dirs: node.dirs,
        })
    }

    fn live(&self, id: NodeId) -> Result<&treescan::Node, String> {
        if (id as usize) < self.tree.len() && !self.tree.node(id).has(flags::REMOVED) {
            Ok(self.tree.node(id))
        } else {
            Err(NOT_LISTED.to_owned())
        }
    }

    fn is_real_dir(&self, id: NodeId) -> bool {
        let node = self.tree.node(id);
        node.is_dir() && !node.has(flags::LINK)
    }

    /// The item `id` as something to change. The scanned folder is refused.
    fn target(&self, id: NodeId) -> Result<Target, String> {
        self.live(id)?;
        if id == ROOT {
            return Err(ROOT_REFUSED.to_owned());
        }
        Ok(Target {
            id,
            path: self.tree.path(id),
            real_dir: self.is_real_dir(id),
        })
    }

    /// The items `ids` as things to change, each once, and without any that
    /// lie inside another one of them.
    fn targets(&self, ids: &[NodeId]) -> Result<Vec<Target>, String> {
        let mut chosen: Vec<NodeId> = Vec::new();
        for &id in ids {
            self.live(id)?;
            if !chosen.contains(&id) {
                chosen.push(id);
            }
        }
        let inside_another = |id: NodeId| {
            let mut current = id;
            while let Some(parent) = self.tree.parent(current) {
                if chosen.contains(&parent) {
                    return true;
                }
                current = parent;
            }
            false
        };
        (chosen.iter())
            .filter(|&&id| !inside_another(id))
            .map(|&id| self.target(id))
            .collect()
    }

    /// The folder a paste on `id` goes into: `id` itself if it is a folder,
    /// otherwise the folder `id` is in.
    fn folder_for(&self, id: NodeId) -> Result<(NodeId, PathBuf), String> {
        self.live(id)?;
        let folder = if self.is_real_dir(id) {
            id
        } else {
            self.tree.parent(id).ok_or(NOT_LISTED)?
        };
        Ok((folder, self.tree.path(folder)))
    }

    /// Reads the folder `id` again from disk, with everything in it.
    fn rescan(&mut self, id: NodeId) -> Result<(), String> {
        // If the folder cannot be read now, say a drive was unplugged, keep
        // what the scan found rather than emptying the list.
        std::fs::read_dir(self.tree.path(id)).map_err(|e| e.to_string())?;
        let children: Vec<NodeId> = self.tree.children(id).collect();
        for child in children {
            self.tree.remove(child);
        }
        refresh_children(&mut self.tree, id, &ScanOptions::default())
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Redraws the view after the tree changed and reports the new state.
    fn change(
        &mut self,
        done: usize,
        problems: Problems,
        cancelled: bool,
        focus: Option<NodeId>,
    ) -> Change {
        self.view.refresh(&self.tree);
        Change {
            summary: self.summary(),
            done,
            problems: (problems.list.into_iter())
                .map(|p| ProblemInfo {
                    path: treescan::display_path(&p.path),
                    reason: p.reason,
                })
                .collect(),
            more_problems: problems.more,
            cancelled,
            focus,
            focus_index: focus.and_then(|id| self.view.index_of(id)),
        }
    }
}

fn lock(slot: &Slot) -> std::sync::MutexGuard<'_, Option<Session>> {
    slot.lock().unwrap_or_else(|e| e.into_inner())
}

/// Step one of an action: looks things up in the scan result. Also returns
/// which result that was.
fn plan<T>(
    slot: &Slot,
    look_up: impl FnOnce(&Session) -> Result<T, String>,
) -> Result<(u64, T), String> {
    let guard = lock(slot);
    let session = guard.as_ref().ok_or(NO_RESULT)?;
    Ok((session.serial, look_up(session)?))
}

/// Step three of an action: updates the scan result, provided it is still
/// the one the action started on.
fn apply<T>(slot: &Slot, serial: u64, update: impl FnOnce(&mut Session) -> T) -> Result<T, String> {
    let mut guard = lock(slot);
    match guard.as_mut() {
        Some(session) if session.serial == serial => Ok(update(session)),
        _ => Err(REPLACED.to_owned()),
    }
}

/// Details of one item, for a confirmation or for copying its path.
pub fn item(slot: &Slot, id: NodeId) -> Result<ItemInfo, String> {
    let guard = lock(slot);
    let session = guard.as_ref().ok_or(NO_RESULT)?;
    session.item(id).ok_or_else(|| NOT_LISTED.to_owned())
}

/// Deletes the items `ids`: to the Recycle Bin, or for good if `permanent`.
///
/// A permanent delete counts the files it removes in `progress` and stops
/// if that is cancelled. The Recycle Bin is in the hands of the system,
/// which reports nothing until it is done and cannot be stopped.
pub fn delete(
    slot: &Slot,
    ids: &[NodeId],
    permanent: bool,
    progress: &OpProgress,
) -> Result<Change, String> {
    let (serial, targets) = plan(slot, |s| s.targets(ids))?;

    let mut problems = Problems::default();
    let mut gone = Vec::new();
    let mut deleted = 0;
    // Folders that may have lost some of their contents but are still there.
    let mut partial = Vec::new();
    for target in &targets {
        if progress.is_cancelled() {
            break;
        }
        match target.on_disk() {
            OnDisk::AsScanned => {}
            OnDisk::Missing => {
                // Someone else deleted it first. The list should follow.
                gone.push(target.id);
                continue;
            }
            OnDisk::Changed => {
                problems.add(&target.path, CHANGED);
                continue;
            }
        }
        let is_gone = if permanent {
            fileops::delete_permanently(&target.path, progress, &mut problems)
        } else {
            fileops::recycle(&target.path)
                .map_err(|reason| problems.add(&target.path, reason))
                .is_ok()
        };
        if is_gone {
            gone.push(target.id);
            deleted += 1;
        } else if target.real_dir {
            partial.push(target.id);
        }
    }
    let cancelled = progress.is_cancelled();

    apply(slot, serial, |session| {
        for id in gone {
            session.tree.remove(id);
        }
        for id in partial {
            if let Err(reason) = session.rescan(id) {
                problems.add(&session.tree.path(id), reason);
            }
        }
        session.change(deleted, problems, cancelled, None)
    })
}

/// Renames the item `id` to `new_name`.
pub fn rename(slot: &Slot, id: NodeId, new_name: &str) -> Result<Change, String> {
    fileops::validate_name(new_name)?;
    let (serial, target) = plan(slot, |s| s.target(id))?;
    match target.on_disk() {
        OnDisk::AsScanned => {}
        OnDisk::Changed => return Err(CHANGED.to_owned()),
        OnDisk::Missing => {
            apply(slot, serial, |session| {
                session.tree.remove(id);
                session.view.refresh(&session.tree);
            })?;
            return Err("It no longer exists on disk, so it was taken off the list.".to_owned());
        }
    }
    let new_path = fileops::rename(&target.path, new_name)?;
    apply(slot, serial, |session| {
        let renamed = match new_path.file_name() {
            Some(name) => session.tree.rename(id, name),
            None => Ok(()),
        };
        let mut problems = Problems::default();
        if let Err(e) = renamed {
            problems.add(&new_path, e.to_string());
        }
        session.change(1, problems, false, Some(id))
    })
}

/// Copies or moves the items `ids` into the folder `dest`. If `dest` is not
/// a folder, they go into the folder it is in.
pub fn paste(
    slot: &Slot,
    ids: &[NodeId],
    dest: NodeId,
    mode: Mode,
    progress: &OpProgress,
) -> Result<Change, String> {
    let (serial, (targets, (dest_id, dest_path))) =
        plan(slot, |s| Ok((s.targets(ids)?, s.folder_for(dest)?)))?;

    let mut problems = Problems::default();
    let mut arrived = 0;
    let mut gone = Vec::new();
    // Folders a move across drives may have removed only part of.
    let mut partial = Vec::new();
    for target in &targets {
        if progress.is_cancelled() {
            break;
        }
        match target.on_disk() {
            OnDisk::AsScanned => {}
            OnDisk::Missing => {
                problems.add(&target.path, "It no longer exists on disk.");
                gone.push(target.id);
                continue;
            }
            OnDisk::Changed => {
                problems.add(&target.path, CHANGED);
                continue;
            }
        }
        let done = fileops::transfer(&target.path, &dest_path, mode, progress, &mut problems);
        arrived += usize::from(done.arrived);
        if done.source_gone {
            gone.push(target.id);
        } else if mode == Mode::Move && done.arrived && target.real_dir {
            partial.push(target.id);
        }
    }
    let cancelled = progress.is_cancelled();

    apply(slot, serial, |session| {
        // Sources first: a moved hard link must leave the tree before the
        // same data is found again in the destination.
        for id in gone {
            session.tree.remove(id);
        }
        for id in partial {
            if let Err(reason) = session.rescan(id) {
                problems.add(&session.tree.path(id), reason);
            }
        }
        let focus = match refresh_children(&mut session.tree, dest_id, &ScanOptions::default()) {
            Ok(refreshed) => refreshed.added.first().copied(),
            Err(e) => {
                problems.add(
                    &dest_path,
                    format!("The folder could not be read again: {e}"),
                );
                None
            }
        };
        if focus.is_some() {
            // Show what arrived.
            session.view.refresh(&session.tree);
            if let Some(index) = session.view.index_of(dest_id) {
                session.view.expand(&session.tree, index);
            }
        }
        session.change(arrived, problems, cancelled, focus)
    })
}

/// Reads the folder `id` again from disk, with everything in it. If `id` is
/// not a folder, the folder it is in is read.
pub fn refresh(slot: &Slot, id: NodeId) -> Result<Change, String> {
    let mut guard = lock(slot);
    let session = guard.as_mut().ok_or(NO_RESULT)?;
    let (folder, path) = session.folder_for(id)?;
    if folder != ROOT && matches!(target_state(session, folder), OnDisk::Missing) {
        session.tree.remove(folder);
        session.view.refresh(&session.tree);
        return Err(format!(
            "{} no longer exists, so it was taken off the list.",
            treescan::display_path(&path)
        ));
    }
    session.rescan(folder)?;
    Ok(session.change(1, Problems::default(), false, Some(folder)))
}

fn target_state(session: &Session, id: NodeId) -> OnDisk {
    match session.target(id) {
        Ok(target) => target.on_disk(),
        Err(_) => OnDisk::Changed,
    }
}

/// Shows the item `id` in the file manager, which on Windows is File Explorer.
pub fn reveal(slot: &Slot, id: NodeId) -> Result<(), String> {
    let path = item(slot, id)?.path;
    if std::fs::symlink_metadata(&path).is_err() {
        return Err("It no longer exists on disk.".to_owned());
    }
    shell::reveal(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use treescan::{scan, Progress};

    fn write(path: &Path, len: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7u8; len]).unwrap();
    }

    /// A scanned folder:
    ///
    /// ```text
    /// big/one.bin    300,000
    /// big/two.bin    100,000
    /// big/inner/x    1,000
    /// small/note.txt 5,000
    /// top.bin        50,000
    /// ```
    fn scanned() -> (tempfile::TempDir, PathBuf, Slot) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        write(&root.join("big").join("one.bin"), 300_000);
        write(&root.join("big").join("two.bin"), 100_000);
        write(&root.join("big").join("inner").join("x"), 1_000);
        write(&root.join("small").join("note.txt"), 5_000);
        write(&root.join("top.bin"), 50_000);
        let slot = Mutex::new(Some(rescan_session(&root)));
        (dir, root, slot)
    }

    fn rescan_session(root: &Path) -> Session {
        Session::new(scan(root, &ScanOptions::default(), &Progress::new()).unwrap())
    }

    /// The id of the item at `path`, given relative to the scanned folder.
    fn id(slot: &Slot, path: &str) -> NodeId {
        let guard = lock(slot);
        let tree = &guard.as_ref().unwrap().tree;
        path.split('/').fold(ROOT, |at, name| {
            tree.find_child(at, name)
                .unwrap_or_else(|| panic!("{name} of {path} is not in the tree"))
        })
    }

    fn has(slot: &Slot, path: &str) -> bool {
        let guard = lock(slot);
        let tree = &guard.as_ref().unwrap().tree;
        path.split('/')
            .try_fold(ROOT, |at, name| tree.find_child(at, name))
            .is_some()
    }

    fn visible(slot: &Slot) -> Vec<String> {
        let guard = lock(slot);
        let page = guard.as_ref().unwrap().rows(0, 1000);
        page.rows.into_iter().skip(1).map(|r| r.name).collect()
    }

    /// The tree must be what a new scan of the folder would give.
    fn assert_matches_disk(slot: &Slot, root: &Path) {
        let fresh = rescan_session(root).summary();
        let ours = lock(slot).as_ref().unwrap().summary();
        assert_eq!(
            (ours.files, ours.dirs, ours.size, ours.allocated),
            (fresh.files, fresh.dirs, fresh.size, fresh.allocated)
        );
    }

    #[test]
    fn deleting_updates_the_totals() {
        let (_dir, root, slot) = scanned();
        let before = lock(&slot).as_ref().unwrap().summary();

        let change = delete(&slot, &[id(&slot, "top.bin")], true, &OpProgress::new()).unwrap();
        assert_eq!(change.done, 1);
        assert!(change.problems.is_empty());
        assert_eq!(change.summary.files, before.files - 1);
        assert_eq!(change.summary.size, before.size - 50_000);
        assert!(!root.join("top.bin").exists());
        assert_eq!(visible(&slot), ["big", "small"]);

        // A folder and something inside it: the inner one goes with it.
        let ids = [id(&slot, "big/inner/x"), id(&slot, "big"), id(&slot, "big")];
        let change = delete(&slot, &ids, true, &OpProgress::new()).unwrap();
        assert_eq!(change.done, 1);
        assert!(!root.join("big").exists());
        assert_eq!(change.summary.size, 5_000);
        assert_eq!((change.summary.files, change.summary.dirs), (1, 1));
        assert_eq!(change.summary.rows, 2);
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn a_delete_reports_progress_and_can_be_stopped() {
        let (_dir, root, slot) = scanned();
        let before = lock(&slot).as_ref().unwrap().summary();

        // Stopped before it began: nothing is deleted and the list is right.
        let progress = OpProgress::new();
        progress.cancel();
        let change = delete(&slot, &[id(&slot, "big")], true, &progress).unwrap();
        assert!(change.cancelled);
        assert_eq!(change.done, 0);
        assert!(change.problems.is_empty());
        assert_eq!(change.summary.size, before.size);
        assert!(root.join("big").join("one.bin").is_file());
        assert_matches_disk(&slot, &root);

        let progress = OpProgress::new();
        let change = delete(&slot, &[id(&slot, "big")], true, &progress).unwrap();
        assert!(!change.cancelled);
        assert_eq!(change.done, 1);
        assert_eq!(progress.files(), 3);
        assert_eq!(progress.bytes(), 401_000);
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn the_scanned_folder_is_never_changed() {
        let (_dir, root, slot) = scanned();
        assert!(delete(&slot, &[ROOT], true, &OpProgress::new()).is_err());
        assert!(delete(
            &slot,
            &[id(&slot, "top.bin"), ROOT],
            true,
            &OpProgress::new()
        )
        .is_err());
        assert!(rename(&slot, ROOT, "other").is_err());
        let small = id(&slot, "small");
        let progress = OpProgress::new();
        assert!(paste(&slot, &[ROOT], small, Mode::Move, &progress).is_err());
        assert!(paste(&slot, &[ROOT], small, Mode::Copy, &progress).is_err());
        assert!(delete(&slot, &[9_999], true, &OpProgress::new()).is_err());
        assert!(root.join("top.bin").is_file());
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn what_changed_behind_the_list_is_not_touched() {
        let (_dir, root, slot) = scanned();
        let top = id(&slot, "top.bin");
        let small = id(&slot, "small");

        // The file was replaced by a folder with things in it.
        fs::remove_file(root.join("top.bin")).unwrap();
        write(&root.join("top.bin").join("valuable.doc"), 10);
        let change = delete(&slot, &[top], true, &OpProgress::new()).unwrap();
        assert_eq!(change.done, 0);
        assert_eq!(change.problems.len(), 1);
        assert!(root.join("top.bin").join("valuable.doc").is_file());
        assert!(rename(&slot, top, "other").is_err());
        assert!(root.join("top.bin").join("valuable.doc").is_file());

        // Something already deleted elsewhere just leaves the list.
        fs::remove_dir_all(root.join("small")).unwrap();
        let change = delete(&slot, &[small], true, &OpProgress::new()).unwrap();
        assert_eq!(change.done, 0);
        assert!(change.problems.is_empty());
        assert!(!has(&slot, "small"));

        // Refreshing brings the list back in line with the disk.
        refresh(&slot, ROOT).unwrap();
        assert!(has(&slot, "top.bin/valuable.doc"));
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn renaming_keeps_the_sizes_and_resorts() {
        let (_dir, root, slot) = scanned();
        lock(&slot)
            .as_mut()
            .unwrap()
            .set_sort("name", false)
            .unwrap();
        assert_eq!(visible(&slot), ["big", "small", "top.bin"]);

        let big = id(&slot, "big");
        let change = rename(&slot, big, "zeta").unwrap();
        assert_eq!(change.focus, Some(big));
        assert_eq!(change.focus_index, Some(3));
        assert_eq!(visible(&slot), ["small", "top.bin", "zeta"]);
        assert!(root.join("zeta").join("inner").join("x").is_file());
        assert_eq!(item(&slot, big).unwrap().size, 401_000);
        assert!(item(&slot, big).unwrap().path.ends_with("zeta"));

        assert!(rename(&slot, big, "small").is_err());
        assert!(rename(&slot, big, "a/b").is_err());
        assert!(rename(&slot, big, "").is_err());
        assert_eq!(visible(&slot), ["small", "top.bin", "zeta"]);

        // Gone from disk: the rename fails and the row goes away.
        fs::remove_file(root.join("top.bin")).unwrap();
        assert!(rename(&slot, id(&slot, "top.bin"), "bottom.bin").is_err());
        assert_eq!(visible(&slot), ["small", "zeta"]);
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn copying_adds_to_the_destination() {
        let (_dir, root, slot) = scanned();
        let progress = OpProgress::new();
        let (big, small) = (id(&slot, "big"), id(&slot, "small"));

        let change = paste(&slot, &[big], small, Mode::Copy, &progress).unwrap();
        assert_eq!(change.done, 1);
        assert!(change.problems.is_empty() && !change.cancelled);
        assert_eq!(change.summary.size, 455_000 + 1_000 + 401_000);
        assert_eq!(change.focus, Some(id(&slot, "small/big")));
        // The destination is opened to show what arrived.
        assert_eq!(
            visible(&slot),
            ["small", "big", "note.txt", "big", "top.bin"]
        );
        assert_eq!(item(&slot, small).unwrap().size, 406_000);
        assert_eq!(item(&slot, small).unwrap().files, 4);
        assert_eq!(progress.files(), 3);
        assert_eq!(progress.bytes(), 401_000);

        // Pasting on a file puts the copy in the folder the file is in, and
        // a copy next to its original gets a name that says so.
        let note = id(&slot, "small/note.txt");
        let change = paste(&slot, &[note], note, Mode::Copy, &progress).unwrap();
        assert_eq!(change.focus, Some(id(&slot, "small/note - Copy.txt")));
        assert!(root.join("small").join("note - Copy.txt").is_file());

        // Into the scanned folder itself.
        let change = paste(&slot, &[note], ROOT, Mode::Copy, &progress).unwrap();
        assert_eq!(change.focus, Some(id(&slot, "note.txt")));
        assert_matches_disk(&slot, &root);

        // A folder cannot go inside itself.
        let inner = id(&slot, "big/inner");
        let change = paste(&slot, &[big], inner, Mode::Copy, &progress).unwrap();
        assert_eq!(change.done, 0);
        assert_eq!(change.problems.len(), 1);
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn moving_keeps_the_total_and_shifts_the_sizes() {
        let (_dir, root, slot) = scanned();
        let before = lock(&slot).as_ref().unwrap().summary();
        let progress = OpProgress::new();
        let (big, small) = (id(&slot, "big"), id(&slot, "small"));
        let ids = [id(&slot, "big/inner"), id(&slot, "top.bin")];

        let change = paste(&slot, &ids, small, Mode::Move, &progress).unwrap();
        assert_eq!(change.done, 2);
        assert!(change.problems.is_empty());
        assert_eq!(change.summary.size, before.size);
        assert_eq!(change.summary.files, before.files);
        assert_eq!(change.summary.dirs, before.dirs);
        assert!(!has(&slot, "big/inner") && !has(&slot, "top.bin"));
        assert!(has(&slot, "small/inner/x") && has(&slot, "small/top.bin"));
        assert_eq!(item(&slot, big).unwrap().size, 400_000);
        assert_eq!(item(&slot, small).unwrap().size, 56_000);
        assert!(root.join("small").join("inner").join("x").is_file());
        assert!(!root.join("big").join("inner").exists());
        assert_matches_disk(&slot, &root);

        // Moving something to where it already is changes nothing.
        let top = id(&slot, "small/top.bin");
        let change = paste(&slot, &[top], small, Mode::Move, &progress).unwrap();
        assert_eq!(change.done, 0);
        assert!(change.problems.is_empty());
        assert!(has(&slot, "small/top.bin"));
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn hard_links_stay_counted_once_when_moved() {
        let (_dir, root, slot) = scanned();
        fs::hard_link(
            root.join("big").join("one.bin"),
            root.join("small").join("same.bin"),
        )
        .unwrap();
        *lock(&slot) = Some(rescan_session(&root));
        let before = lock(&slot).as_ref().unwrap().summary();
        let progress = OpProgress::new();

        let ids = [id(&slot, "big/one.bin")];
        let change = paste(&slot, &ids, ROOT, Mode::Move, &progress).unwrap();
        assert_eq!(change.summary.size, before.size);
        assert_eq!(change.summary.allocated, before.allocated);
        assert_eq!(change.summary.files, before.files);

        let change = delete(&slot, &[id(&slot, "one.bin")], true, &OpProgress::new()).unwrap();
        assert_eq!(change.summary.size, before.size);
        let change = delete(
            &slot,
            &[id(&slot, "small/same.bin")],
            true,
            &OpProgress::new(),
        )
        .unwrap();
        assert_eq!(change.summary.size, before.size - 300_000);
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn refreshing_reads_a_folder_again() {
        let (_dir, root, slot) = scanned();
        // Changes made by another program: a file grows, one appears, one goes.
        write(&root.join("big").join("two.bin"), 250_000);
        write(&root.join("big").join("new").join("n.bin"), 40);
        fs::remove_file(root.join("big").join("one.bin")).unwrap();
        write(&root.join("small").join("unseen.txt"), 77);

        // Asked for on a file, the folder it is in is read.
        let change = refresh(&slot, id(&slot, "big/two.bin")).unwrap();
        assert_eq!(change.focus, Some(id(&slot, "big")));
        assert_eq!(item(&slot, id(&slot, "big")).unwrap().size, 251_040);
        assert!(has(&slot, "big/new/n.bin") && !has(&slot, "big/one.bin"));
        // Only that folder: the other change is not seen yet.
        assert!(!has(&slot, "small/unseen.txt"));

        refresh(&slot, ROOT).unwrap();
        assert!(has(&slot, "small/unseen.txt"));
        assert_matches_disk(&slot, &root);

        fs::remove_dir_all(root.join("small")).unwrap();
        assert!(refresh(&slot, id(&slot, "small")).is_err());
        assert!(!has(&slot, "small"));
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn a_folder_that_cannot_be_read_keeps_its_contents_in_the_list() {
        let (dir, root, slot) = scanned();
        let before = lock(&slot).as_ref().unwrap().summary();
        // The whole scanned folder disappears, as when a drive is unplugged.
        drop(dir);
        assert!(!root.exists());
        assert!(refresh(&slot, ROOT).is_err());
        let after = lock(&slot).as_ref().unwrap().summary();
        assert_eq!((after.files, after.size), (before.files, before.size));
        assert!(has(&slot, "big/inner/x"));
    }

    #[test]
    fn a_new_scan_in_the_meantime_is_left_alone() {
        let (_dir, root, slot) = scanned();
        let (serial, _) = plan(&slot, |_| Ok(())).unwrap();
        *lock(&slot) = Some(rescan_session(&root));
        assert!(apply(&slot, serial, |_| ()).is_err());
        *lock(&slot) = None;
        assert!(apply(&slot, serial, |_| ()).is_err());
        assert!(delete(&slot, &[1], true, &OpProgress::new()).is_err());
        assert!(item(&slot, ROOT).is_err());
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn deleting_to_the_recycle_bin() {
        let (_dir, root, slot) = scanned();
        let before = lock(&slot).as_ref().unwrap().summary();
        let change = delete(
            &slot,
            &[id(&slot, "big"), id(&slot, "top.bin")],
            false,
            &OpProgress::new(),
        )
        .unwrap();
        assert_eq!(change.done, 2);
        assert!(change.problems.is_empty(), "{:?}", change.problems);
        assert!(!root.join("big").exists() && !root.join("top.bin").exists());
        assert_eq!(change.summary.size, before.size - 451_000);
        assert_matches_disk(&slot, &root);
    }

    #[test]
    fn changes_serialize_in_camel_case() {
        let (_dir, _root, slot) = scanned();
        let change = rename(&slot, id(&slot, "small"), "tiny").unwrap();
        let json = serde_json::to_value(&change).unwrap();
        for key in [
            "summary",
            "done",
            "problems",
            "moreProblems",
            "focus",
            "focusIndex",
        ] {
            assert!(json.get(key).is_some(), "missing {key} in {json}");
        }
        let json = serde_json::to_value(item(&slot, ROOT).unwrap()).unwrap();
        for key in ["isDir", "isLink", "isRoot", "path", "allocated"] {
            assert!(json.get(key).is_some(), "missing {key} in {json}");
        }
    }
}
