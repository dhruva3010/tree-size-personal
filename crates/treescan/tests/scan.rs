//! End-to-end tests: build real folders on disk, scan them, check the tree.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use treescan::{flags, scan, NodeId, Progress, ScanOptions, ScanOutcome, SortKey, Tree, ROOT};

/// A scratch folder in canonical form, so that long paths work on Windows.
fn temp_root() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = fs::canonicalize(dir.path()).unwrap();
    (dir, path)
}

fn write(path: &Path, len: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0xA5u8; len]).unwrap();
}

fn scan_default(root: &Path) -> ScanOutcome {
    scan(root, &ScanOptions::default(), &Progress::new()).unwrap()
}

fn child(tree: &Tree, parent: NodeId, name: &str) -> NodeId {
    tree.find_child(parent, name)
        .unwrap_or_else(|| panic!("{name} not found under {}", tree.display_path(parent)))
}

fn names(tree: &Tree, ids: &[NodeId]) -> Vec<String> {
    ids.iter().map(|&id| tree.name(id).into_owned()).collect()
}

#[test]
fn totals_counts_sorting_and_paths() {
    let (_guard, root) = temp_root();
    write(&root.join("a.bin"), 10_000);
    write(&root.join("docs").join("b.bin"), 250_000);
    write(&root.join("docs").join("deep").join("c.txt"), 3);
    fs::create_dir(root.join("empty")).unwrap();

    let progress = Progress::new();
    let outcome = scan(&root, &ScanOptions::default(), &progress).unwrap();
    let tree = &outcome.tree;
    assert!(outcome.errors.is_empty());
    assert!(!outcome.cancelled);
    assert_eq!(tree.len(), 7);

    let top = tree.node(ROOT);
    assert_eq!(top.size, 260_003);
    assert_eq!(top.files, 3);
    assert_eq!(top.dirs, 3);

    let docs = child(tree, ROOT, "docs");
    assert!(tree.node(docs).is_dir());
    assert_eq!(tree.node(docs).size, 250_003);
    assert_eq!(tree.node(docs).files, 2);
    assert_eq!(tree.node(docs).dirs, 1);
    assert_eq!(tree.node(docs).child_count(), 2);

    let a = child(tree, ROOT, "a.bin");
    let a_node = tree.node(a);
    assert!(!a_node.is_dir());
    assert_eq!(a_node.size, 10_000);
    assert!(a_node.allocated >= 10_000, "on disk: {}", a_node.allocated);
    assert!(a_node.allocated < 10_000 + (2 << 20));
    assert!(a_node.mtime > 1_600_000_000, "mtime: {}", a_node.mtime);

    let allocated: u64 = tree.children(ROOT).map(|c| tree.node(c).allocated).sum();
    assert_eq!(top.allocated, allocated);

    let by_size = tree.sorted_children(ROOT, SortKey::Size, true);
    assert_eq!(names(tree, &by_size), ["docs", "a.bin", "empty"]);
    let by_name = tree.sorted_children(ROOT, SortKey::Name, false);
    assert_eq!(names(tree, &by_name), ["a.bin", "docs", "empty"]);

    let c = child(tree, child(tree, docs, "deep"), "c.txt");
    assert_eq!(tree.path(c), root.join("docs").join("deep").join("c.txt"));
    assert_eq!(fs::metadata(tree.path(c)).unwrap().len(), 3);
    assert_eq!(tree.root_path(), root);

    let seen = progress.snapshot();
    assert_eq!((seen.files, seen.dirs, seen.size), (3, 3, 260_003));
    assert_eq!(seen.allocated, top.allocated);
    assert_eq!(seen.errors, 0);
}

#[test]
fn hard_links_are_counted_once() {
    let (_guard, root) = temp_root();
    write(&root.join("data.bin"), 100_000);
    fs::create_dir(root.join("sub")).unwrap();
    fs::hard_link(root.join("data.bin"), root.join("sub").join("link.bin")).unwrap();

    let outcome = scan_default(&root);
    let tree = &outcome.tree;
    assert_eq!(tree.node(ROOT).size, 100_000);
    assert_eq!(tree.node(ROOT).files, 2);

    let data = child(tree, ROOT, "data.bin");
    let link = child(tree, child(tree, ROOT, "sub"), "link.bin");
    let flagged = [data, link]
        .iter()
        .filter(|&&id| tree.node(id).has(flags::HARDLINK_DUP))
        .count();
    assert_eq!(flagged, 1, "exactly one of the two links is the extra one");
    // Both still show their own size, and agree on it.
    assert_eq!(tree.node(data).size, 100_000);
    assert_eq!(tree.node(link).size, 100_000);
    assert_eq!(tree.node(data).allocated, tree.node(link).allocated);
    assert_eq!(tree.node(ROOT).allocated, tree.node(data).allocated);

    let options = ScanOptions {
        dedupe_hard_links: false,
        ..ScanOptions::default()
    };
    let counted_twice = scan(&root, &options, &Progress::new()).unwrap();
    assert_eq!(counted_twice.tree.node(ROOT).size, 200_000);
}

#[cfg(unix)]
fn link_dir(target: &Path, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(windows)]
fn link_dir(target: &Path, link: &Path) {
    // A junction, which unlike a symbolic link needs no special privilege.
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J failed");
}

#[test]
fn links_are_listed_but_not_followed() {
    let (_guard, base) = temp_root();
    let root = base.join("root");
    write(&root.join("real.bin"), 1_000);
    write(&base.join("outside").join("big.bin"), 500_000);
    link_dir(&base.join("outside"), &root.join("link"));

    let outcome = scan_default(&root);
    let tree = &outcome.tree;
    let link = child(tree, ROOT, "link");
    assert!(tree.node(link).has(flags::LINK));
    assert_eq!(tree.node(link).child_count(), 0);

    // The link itself may have a few bytes of its own, but nothing behind it
    // is counted.
    let own = tree.node(link).size;
    assert!(own < 4_096, "link size: {own}");
    assert_eq!(tree.node(ROOT).size, 1_000 + own);
    assert_eq!(tree.node(ROOT).files + tree.node(ROOT).dirs, 2);
}

#[test]
fn a_big_folder_is_read_completely() {
    // Enough entries that one folder needs several listing calls.
    const COUNT: usize = 3_000;
    let (_guard, root) = temp_root();
    let mut expected = 0u64;
    for i in 0..COUNT {
        let len = i % 13;
        expected += len as u64;
        write(
            &root.join(format!("file-with-a-fairly-long-name-{i:05}.dat")),
            len,
        );
    }

    let outcome = scan_default(&root);
    let tree = &outcome.tree;
    assert_eq!(tree.node(ROOT).files as usize, COUNT);
    assert_eq!(tree.node(ROOT).size, expected);

    let found: HashSet<String> = tree
        .children(ROOT)
        .map(|c| tree.name(c).into_owned())
        .collect();
    assert_eq!(found.len(), COUNT);
    assert!(found.contains("file-with-a-fairly-long-name-02999.dat"));
}

#[test]
fn unicode_names_and_long_paths() {
    let (_guard, root) = temp_root();
    for name in ["Übersicht.txt", "日本語のファイル.txt", "emoji 😀.txt"] {
        write(&root.join(name), 5);
    }
    // Twelve levels of 40 characters: well past the classic 260 limit.
    let mut deep = root.clone();
    for level in 0..12 {
        deep.push(format!("{level:02}-{}", "x".repeat(37)));
    }
    write(&deep.join("bottom.bin"), 777);

    let outcome = scan_default(&root);
    let tree = &outcome.tree;
    assert!(outcome.errors.is_empty());
    assert_eq!(tree.node(ROOT).size, 15 + 777);
    assert_eq!(tree.node(ROOT).dirs, 12);
    for name in ["Übersicht.txt", "日本語のファイル.txt", "emoji 😀.txt"] {
        let id = child(tree, ROOT, name);
        assert_eq!(fs::metadata(tree.path(id)).unwrap().len(), 5);
    }

    let mut id = ROOT;
    for _ in 0..12 {
        let below = tree.sorted_children(id, SortKey::Size, true);
        id = below[0];
    }
    let bottom = child(tree, id, "bottom.bin");
    let path = tree.path(bottom);
    assert!(path.as_os_str().len() > 480);
    assert_eq!(path, deep.join("bottom.bin"));
    assert_eq!(fs::metadata(&path).unwrap().len(), 777);
}

#[test]
fn single_thread_and_many_threads_agree() {
    let (_guard, root) = temp_root();
    for d in 0..20 {
        for f in 0..20 {
            write(
                &root.join(format!("d{d}")).join(format!("f{f}")),
                d * 100 + f,
            );
        }
    }
    let run = |threads| {
        let options = ScanOptions {
            threads,
            ..ScanOptions::default()
        };
        let outcome = scan(&root, &options, &Progress::new()).unwrap();
        let top = *outcome.tree.node(ROOT);
        (
            top.size,
            top.allocated,
            top.files,
            top.dirs,
            outcome.tree.len(),
        )
    };
    let one = run(1);
    assert_eq!(one.2, 400);
    assert_eq!(one.3, 20);
    assert_eq!(one, run(8));
}

#[test]
fn a_cancelled_scan_stops() {
    let (_guard, root) = temp_root();
    write(&root.join("sub").join("a.bin"), 10);

    let progress = Progress::new();
    progress.cancel();
    let outcome = scan(&root, &ScanOptions::default(), &progress).unwrap();
    assert!(outcome.cancelled);
    assert_eq!(outcome.tree.len(), 1);
}

#[test]
fn a_bad_root_is_an_error() {
    let (_guard, root) = temp_root();
    write(&root.join("file.txt"), 1);
    let options = ScanOptions::default();
    assert!(scan(&root.join("missing"), &options, &Progress::new()).is_err());
    assert!(scan(&root.join("file.txt"), &options, &Progress::new()).is_err());
}

#[cfg(unix)]
#[test]
fn unreadable_folders_are_reported() {
    use std::os::unix::fs::PermissionsExt;

    let (_guard, root) = temp_root();
    write(&root.join("ok.bin"), 10);
    let locked = root.join("locked");
    write(&locked.join("hidden.bin"), 10);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    // Permissions do not stop root, so there is nothing to observe then.
    let enforced = fs::read_dir(&locked).is_err();
    let outcome = scan_default(&root);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

    if enforced {
        let tree = &outcome.tree;
        let id = child(tree, ROOT, "locked");
        assert!(tree.node(id).has(flags::ERROR));
        assert_eq!(outcome.errors.len(), 1);
        assert_eq!(outcome.errors[0].node, id);
        assert_eq!(tree.node(ROOT).size, 10);
    }
}

/// Compares the size on disk the scanner reads from directory listings with
/// what Windows reports when each file is opened and asked individually.
#[cfg(windows)]
#[test]
fn sizes_on_disk_match_windows() {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::Storage::FileSystem::{
        FileStandardInfo, GetCompressedFileSizeW, GetFileInformationByHandleEx, FILE_STANDARD_INFO,
    };

    /// The space allocated to the file, which is what "size on disk" means:
    /// whole clusters for an ordinary file, less for a compressed one.
    fn allocation_size(path: &Path) -> u64 {
        let file = fs::File::open(path).unwrap();
        // SAFETY: the struct is plain data, so all zeroes is valid.
        let mut info: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is open and `info` is writable for its size.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle() as _,
                FileStandardInfo,
                (&mut info as *mut FILE_STANDARD_INFO).cast(),
                std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
            )
        };
        assert!(ok != 0, "FileStandardInfo failed for {}", path.display());
        info.AllocationSize as u64
    }

    /// The compressed size, before rounding up to clusters. Shown for
    /// reference only: for an ordinary file it is just the file size.
    fn compressed_size(path: &Path) -> u64 {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut high = 0u32;
        // SAFETY: `wide` is NUL terminated and `high` is writable.
        let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
        (u64::from(high) << 32) | u64::from(low)
    }

    fn compact(args: &[&str], file: &Path) -> bool {
        Command::new("compact")
            .args(args)
            .arg(file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    let (guard, root) = temp_root();
    write(&root.join("plain.bin"), 300_000);
    write(&root.join("tiny.txt"), 10);
    write(&root.join("empty.txt"), 0);
    write(&root.join("ntfs-compressed.bin"), 1 << 20);
    write(&root.join("wof-compressed.bin"), 1 << 20);
    // `compact` does not accept the `\\?\` form of a path, so give it the
    // plain one.
    let plain_root = guard.path();
    let ntfs_compressed = compact(&["/C", "/Q"], &plain_root.join("ntfs-compressed.bin"));
    let wof_compressed = compact(
        &["/C", "/Q", "/EXE:XPRESS4K"],
        &plain_root.join("wof-compressed.bin"),
    );
    eprintln!(
        "ntfs compression applied: {ntfs_compressed}, wof compression applied: {wof_compressed}"
    );

    let outcome = scan_default(&root);
    let tree = &outcome.tree;
    eprintln!(
        "{:<22} {:>10} {:>12} {:>12} {:>12}",
        "file", "size", "scanner", "allocation", "compressed"
    );
    for id in tree.sorted_children(ROOT, SortKey::Name, false) {
        let n = tree.node(id);
        let path = tree.path(id);
        eprintln!(
            "{:<22} {:>10} {:>12} {:>12} {:>12}  flags {:#06x}",
            tree.name(id),
            n.size,
            n.allocated,
            allocation_size(&path),
            compressed_size(&path),
            n.flags
        );
    }

    let on_disk = |name: &str| tree.node(child(tree, ROOT, name)).allocated;
    assert_eq!(
        on_disk("plain.bin"),
        allocation_size(&root.join("plain.bin"))
    );
    assert!(on_disk("plain.bin") >= 300_000);
    assert_eq!(on_disk("empty.txt"), 0);

    if ntfs_compressed {
        let n = tree.node(child(tree, ROOT, "ntfs-compressed.bin"));
        assert!(n.has(flags::COMPRESSED));
        assert!(
            n.allocated < n.size,
            "compressed file shows {} on disk for {} bytes",
            n.allocated,
            n.size
        );
        assert_eq!(
            n.allocated,
            allocation_size(&root.join("ntfs-compressed.bin"))
        );
    }

    // Compressed by Windows itself, as CompactOS does. The directory listing
    // shows such a file as taking no space; the scanner must not.
    if wof_compressed {
        let n = tree.node(child(tree, ROOT, "wof-compressed.bin"));
        assert!(n.allocated > 0, "shows nothing on disk");
        assert!(n.allocated < n.size);
        assert!(n.has(flags::COMPRESSED));
        assert_eq!(
            n.allocated,
            allocation_size(&root.join("wof-compressed.bin"))
        );
    }
}

/// A hard-linked file that is compressed after it was linked: the listing of
/// one link still shows the old size on disk. Whichever link the scan counts,
/// the answer must be the file's real allocation.
#[cfg(windows)]
#[test]
fn hard_links_report_the_current_size_on_disk() {
    use std::process::{Command, Stdio};

    let (guard, root) = temp_root();
    write(&root.join("a").join("data.bin"), 1 << 20);
    fs::create_dir(root.join("b")).unwrap();
    fs::hard_link(
        root.join("a").join("data.bin"),
        root.join("b").join("link.bin"),
    )
    .unwrap();
    let compressed = Command::new("compact")
        .args(["/C", "/Q", "/EXE:XPRESS4K"])
        .arg(guard.path().join("a").join("data.bin"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !compressed {
        eprintln!("compact is not available here; nothing to check");
        return;
    }

    let outcome = scan_default(&root);
    let tree = &outcome.tree;
    let data = tree.node(child(tree, child(tree, ROOT, "a"), "data.bin"));
    let link = tree.node(child(tree, child(tree, ROOT, "b"), "link.bin"));
    eprintln!(
        "data.bin: {} on disk, link.bin: {} on disk, total {}",
        data.allocated,
        link.allocated,
        tree.node(ROOT).allocated
    );
    assert!(data.allocated > 0 && data.allocated < 1 << 20);
    assert_eq!(data.allocated, link.allocated);
    assert_eq!(tree.node(ROOT).allocated, data.allocated);
    assert_eq!(tree.node(ROOT).size, 1 << 20);
}
