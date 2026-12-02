//! The tree follows changes on disk without a new scan. Every test changes
//! real files, applies the same change to the tree, and then checks the tree
//! against a fresh scan of the folder.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use treescan::{flags, refresh_children, scan, NodeId, Progress, ScanOptions, Tree, View, ROOT};

fn temp_root() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = fs::canonicalize(dir.path()).unwrap();
    (dir, path)
}

fn write(path: &Path, len: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0x5Au8; len]).unwrap();
}

fn scan_tree(root: &Path) -> Tree {
    let outcome = scan(root, &ScanOptions::default(), &Progress::new()).unwrap();
    assert!(outcome.errors.is_empty());
    outcome.tree
}

fn child(tree: &Tree, parent: NodeId, name: &str) -> NodeId {
    tree.find_child(parent, name)
        .unwrap_or_else(|| panic!("{name} not found under {}", tree.display_path(parent)))
}

/// Every item below `id` as (path, is folder, size, on disk, files, folders),
/// in name order.
fn listing(
    tree: &Tree,
    id: NodeId,
    prefix: &str,
    out: &mut Vec<(String, bool, u64, u64, u32, u32)>,
) {
    let mut children: Vec<NodeId> = tree.children(id).collect();
    children.sort_by_key(|&c| tree.name(c).into_owned());
    for c in children {
        let n = tree.node(c);
        let path = format!("{prefix}/{}", tree.name(c));
        out.push((
            path.clone(),
            n.is_dir(),
            n.size,
            n.allocated,
            n.files,
            n.dirs,
        ));
        listing(tree, c, &path, out);
    }
}

/// The tree must describe the folder exactly as a new scan of it would.
fn assert_matches_disk(tree: &Tree) {
    let fresh = scan_tree(tree.root_path());
    let (mut ours, mut theirs) = (Vec::new(), Vec::new());
    listing(tree, ROOT, "", &mut ours);
    listing(&fresh, ROOT, "", &mut theirs);
    assert_eq!(ours, theirs);

    let (a, b) = (tree.node(ROOT), fresh.node(ROOT));
    assert_eq!(
        (a.size, a.allocated, a.files, a.dirs),
        (b.size, b.allocated, b.files, b.dirs)
    );
}

fn build_sample(root: &Path) {
    write(&root.join("a.bin"), 10_000);
    write(&root.join("docs").join("b.bin"), 250_000);
    write(&root.join("docs").join("deep").join("c.txt"), 3);
    write(&root.join("docs").join("deep").join("d.txt"), 70_000);
    write(&root.join("media").join("e.bin"), 123_456);
    fs::create_dir(root.join("empty")).unwrap();
}

#[test]
fn removing_items_shrinks_every_folder_above() {
    let (_guard, root) = temp_root();
    build_sample(&root);
    let mut tree = scan_tree(&root);
    let before = tree.len();

    let docs = child(&tree, ROOT, "docs");
    let deep = child(&tree, docs, "deep");
    let c = child(&tree, deep, "c.txt");

    fs::remove_file(tree.path(c)).unwrap();
    tree.remove(c);
    assert_eq!(tree.find_child(deep, "c.txt"), None);
    assert_eq!(tree.node(deep).files, 1);
    assert_eq!(tree.node(ROOT).files, 4);
    assert_matches_disk(&tree);

    fs::remove_dir_all(tree.path(docs)).unwrap();
    tree.remove(docs);
    assert_eq!(tree.find_child(ROOT, "docs"), None);
    assert!(tree.node(deep).has(flags::REMOVED));
    assert_eq!(tree.node(ROOT).size, 10_000 + 123_456);
    assert_eq!(tree.node(ROOT).dirs, 2);
    assert_matches_disk(&tree);

    // Removing something twice, or the root, changes nothing.
    tree.remove(docs);
    tree.remove(c);
    tree.remove(ROOT);
    assert_matches_disk(&tree);
    // Ids are stable: nothing was moved or dropped.
    assert_eq!(tree.len(), before);
}

#[test]
fn renaming_changes_the_name_and_the_paths_below() {
    let (_guard, root) = temp_root();
    build_sample(&root);
    let mut tree = scan_tree(&root);

    let docs = child(&tree, ROOT, "docs");
    let deep = child(&tree, docs, "deep");
    let new_name = "Papers \u{00e9}\u{4e2d}";
    fs::rename(tree.path(docs), root.join(new_name)).unwrap();
    tree.rename(docs, OsStr::new(new_name)).unwrap();

    assert_eq!(tree.name(docs), new_name);
    assert_eq!(tree.find_child(ROOT, new_name), Some(docs));
    assert_eq!(tree.find_child(ROOT, "docs"), None);
    assert_eq!(tree.path(deep), root.join(new_name).join("deep"));
    assert!(tree.path(child(&tree, deep, "c.txt")).is_file());
    assert_matches_disk(&tree);

    let too_long = "x".repeat(70_000);
    assert!(tree.rename(docs, OsStr::new(&too_long)).is_err());
    assert_eq!(tree.name(docs), new_name);
}

#[test]
fn refreshing_a_folder_picks_up_what_changed_in_it() {
    let (_guard, root) = temp_root();
    build_sample(&root);
    let mut tree = scan_tree(&root);
    let options = ScanOptions::default();

    // Nothing changed, so nothing is done.
    let same = refresh_children(&mut tree, ROOT, &options).unwrap();
    assert!(same.added.is_empty());
    assert_eq!(same.removed, 0);

    // A new folder with things in it, a new file, and one file gone.
    write(&root.join("new").join("n1.bin"), 40_000);
    write(&root.join("new").join("inner").join("n2.bin"), 5);
    fs::create_dir(root.join("new").join("hollow")).unwrap();
    write(&root.join("z.bin"), 9_999);
    fs::remove_file(root.join("a.bin")).unwrap();

    let refreshed = refresh_children(&mut tree, ROOT, &options).unwrap();
    assert_eq!(refreshed.added.len(), 2);
    assert_eq!(refreshed.removed, 1);
    assert_matches_disk(&tree);

    let new = child(&tree, ROOT, "new");
    assert!(refreshed.added.contains(&new));
    assert_eq!(tree.node(new).size, 40_005);
    assert_eq!(tree.node(new).files, 2);
    assert_eq!(tree.node(new).dirs, 2);
    assert_eq!(tree.parent(new), Some(ROOT));
    let inner = child(&tree, new, "inner");
    assert_eq!(
        tree.path(child(&tree, inner, "n2.bin")),
        root.join("new").join("inner").join("n2.bin")
    );

    // What was added can be changed like anything else.
    write(&root.join("new").join("inner").join("n3.bin"), 777);
    let again = refresh_children(&mut tree, inner, &options).unwrap();
    assert_eq!(again.added.len(), 1);
    assert_matches_disk(&tree);

    fs::rename(root.join("new"), root.join("newer")).unwrap();
    tree.rename(new, OsStr::new("newer")).unwrap();
    assert_matches_disk(&tree);

    fs::remove_dir_all(root.join("newer").join("inner")).unwrap();
    tree.remove(inner);
    assert_matches_disk(&tree);

    fs::remove_dir_all(root.join("newer")).unwrap();
    tree.remove(new);
    assert_eq!(tree.find_child(ROOT, "newer"), None);
    assert_matches_disk(&tree);

    // A file cannot be refreshed, and neither can something that is gone.
    let z = child(&tree, ROOT, "z.bin");
    assert!(refresh_children(&mut tree, z, &options).is_err());
    assert!(refresh_children(&mut tree, new, &options).is_err());
}

#[test]
fn the_view_follows_the_tree() {
    let (_guard, root) = temp_root();
    build_sample(&root);
    let mut tree = scan_tree(&root);
    let mut view = View::new(&tree);
    let docs = child(&tree, ROOT, "docs");
    view.expand(&tree, view.index_of(docs).unwrap());
    // The root, its four children, and the two things in docs.
    assert_eq!(view.len(), 7);

    write(&root.join("docs").join("huge.bin"), 900_000);
    refresh_children(&mut tree, docs, &ScanOptions::default()).unwrap();
    view.refresh(&tree);
    assert_eq!(view.len(), 8);
    // Sorted by size on disk, largest first, so the new file leads its folder.
    let huge = child(&tree, docs, "huge.bin");
    assert_eq!(view.index_of(huge), Some(view.index_of(docs).unwrap() + 1));

    fs::remove_dir_all(root.join("docs")).unwrap();
    tree.remove(docs);
    view.refresh(&tree);
    assert_eq!(view.len(), 4);
    assert_eq!(view.index_of(docs), None);
    assert!(!view.is_expanded(docs));
}

#[test]
fn hard_links_stay_counted_once_through_changes() {
    let (_guard, root) = temp_root();
    write(&root.join("one").join("data.bin"), 300_000);
    fs::create_dir(root.join("two")).unwrap();
    fs::hard_link(
        root.join("one").join("data.bin"),
        root.join("two").join("same.bin"),
    )
    .unwrap();
    let mut tree = scan_tree(&root);
    let options = ScanOptions::default();
    let on_disk = tree.node(ROOT).allocated;
    assert_eq!(tree.node(ROOT).size, 300_000);

    // A third name for the same data, found by a refresh, adds no size.
    fs::hard_link(root.join("one").join("data.bin"), root.join("third.bin")).unwrap();
    refresh_children(&mut tree, ROOT, &options).unwrap();
    let third = child(&tree, ROOT, "third.bin");
    assert!(tree.node(third).has(flags::HARDLINK_DUP));
    assert_eq!(tree.node(ROOT).size, 300_000);
    assert_eq!(tree.node(ROOT).files, 3);

    // So does a new folder that holds a fourth name.
    fs::create_dir(root.join("four")).unwrap();
    fs::hard_link(
        root.join("one").join("data.bin"),
        root.join("four").join("again.bin"),
    )
    .unwrap();
    refresh_children(&mut tree, ROOT, &options).unwrap();
    let four = child(&tree, ROOT, "four");
    assert_eq!(tree.node(four).size, 0);
    assert_eq!(tree.node(four).files, 1);
    assert_eq!(tree.node(ROOT).size, 300_000);
    assert_eq!(tree.node(ROOT).allocated, on_disk);

    // Deleting names one at a time: the data stays counted, exactly once,
    // until the last name is gone.
    let one = child(&tree, ROOT, "one");
    let two = child(&tree, ROOT, "two");
    for (id, files_left) in [(one, 3), (third, 2), (two, 1)] {
        let path = tree.path(id);
        if path.is_dir() {
            fs::remove_dir_all(&path).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
        tree.remove(id);
        assert_eq!(tree.node(ROOT).size, 300_000, "after removing {path:?}");
        assert_eq!(tree.node(ROOT).allocated, on_disk);
        assert_eq!(tree.node(ROOT).files, files_left);
        let counted: Vec<NodeId> = (0..tree.len() as NodeId)
            .filter(|&i| {
                let n = tree.node(i);
                !n.is_dir() && !n.has(flags::REMOVED) && !n.has(flags::HARDLINK_DUP)
            })
            .collect();
        assert_eq!(counted.len(), 1);
    }
    assert_eq!(tree.node(four).size, 300_000);

    fs::remove_dir_all(root.join("four")).unwrap();
    tree.remove(four);
    assert_eq!(tree.node(ROOT).size, 0);
    assert_eq!(tree.node(ROOT).allocated, 0);
    assert_eq!(tree.node(ROOT).files, 0);
    assert_matches_disk(&tree);
}
