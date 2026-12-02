# tree-size-personal

A fast, memory efficient disk space analyzer for Windows and Linux, written in Rust. It
shows where disk space goes, largest first, and can delete, rename, copy and
move what it finds, with the sizes following along without a new scan.

## Download

Ready-made downloads for Windows and Linux are on the
[Releases page](https://github.com/dhruva3010/tree-size-personal/releases):
an installer and a portable zip for Windows, and a `.deb`, an AppImage and a
plain archive for Linux. Each release says which file is for what.

Windows is the main target and has a fast scanner of its own for NTFS. The
Linux build uses a simpler portable scanner and sends deleted files to the
Trash.

## Status

| Step | What | State |
| --- | --- | --- |
| 1 | Scan engine and command line tool | Done |
| 2 | Desktop app (Tauri) with a size-sorted tree | Done |
| 3 | File management: delete, rename, copy, cut and paste | Done |
| 4 | Optional extras: admin "turbo" scan, treemap, installer | Next, if wanted |

## Layout

| Path | What |
| --- | --- |
| `crates/treescan` | The scan engine and the tree view logic, as a library |
| `crates/treescan-cli` | `treescan`, a command line tool for trying and measuring the engine |
| `crates/appcore` | What the app shows and does, without the window, so it can be tested anywhere |
| `src-tauri` | The desktop app: a Tauri window around `appcore` |
| `src` | The interface, in Svelte and TypeScript |

## Run the app

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org) 22 or newer.

```
npm install
npm run tauri dev
```

To build a release executable at `target\release\treesize-personal.exe`:

```
npm run tauri build -- --no-bundle
```

Pick a drive or choose a folder, and the tree shows what is in it, largest
first. Click a column heading to sort by it. Double-click a folder, or use the
arrow keys, to open and close it. Starting the app with a folder as its
argument scans that folder straight away.

### Managing files

Right-click a row, or select it and use the keyboard:

| Action | Key | What it does |
| --- | --- | --- |
| Move to Recycle Bin | `Del` | Asks first. The item can be restored from the Recycle Bin. |
| Delete permanently | `Shift+Del` | Asks first, in red. This cannot be undone. Shows how many files are gone so far, and can be stopped. |
| Rename | `F2` | Edits the name in place. `Enter` accepts, `Esc` cancels. |
| Copy, Cut, Paste | `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | Pastes into the selected folder, or next to the selected file. |
| Read this folder again | `F5` | Picks up changes other programs made in that folder. |
| Show in File Explorer | | Opens the folder with the item selected. |
| Copy path | | Puts the full path on the clipboard. |

A delete or copy that takes a while shows a bar with how far along it is,
the time taken so far, and a Stop button. Moving a large folder to the
Recycle Bin is done by Windows itself, which gives no numbers until it is
finished and cannot be stopped, so there the bar only shows that it is still
working.

After each of these the sizes of every folder above are corrected at once.
Nothing is scanned again, except a folder that just arrived by a copy or move.

The app is careful with your files:

- It never replaces anything. If a name is taken, a pasted item is called
  `name - Copy` or `name (2)`, and a rename to a taken name is refused.
- The scanned folder itself cannot be deleted, renamed or moved from inside
  the app.
- Before it deletes, renames or moves something, it checks that the item is
  still what the scan saw. If a file has since become a folder, or the other
  way round, it stops and asks you to read the folder again.
- If the Recycle Bin cannot take an item, for example because it is too
  large, the delete fails and says so. It never turns into a permanent delete.
- A junction or symbolic link is removed as a link. What it points to is not
  touched, and links inside a folder are not followed when copying.
- A move to another drive only removes the original once every part of it
  has been copied.

Copy and cut work inside the app. They do not use the Windows clipboard, so
you cannot paste into File Explorer from here, or the other way round.

The interface also runs on its own in a browser with made-up data, which is
the quick way to work on how it looks: `npm run dev`, then open
`http://localhost:1420`.

## Try the engine from the command line

```
cargo build --release
target\release\treescan.exe C:\Users --top 20 --depth 2
```

It prints how long the scan took, how many items per second it read, how much
memory the result takes, and the largest items. `treescan --help` lists the
options.

## How the app is put together

The scan result stays in Rust. The interface never receives the whole tree:
Rust keeps the list of rows that are currently visible, and the interface asks
only for the slice that is on screen, so scrolling a folder with a million
files costs the same as scrolling one with ten.

The window may call the app's own commands and nothing else. There is no
shell access, no file system access from the interface, and no remote content.

File management lives in `crates/appcore`: `fileops.rs` is the part that
touches the disk, and `manage.rs` ties it to the scan result. Each action
looks up what to act on, does the work on disk without holding the result
locked, and then updates the tree. The tree keeps its ids through all of
this: a removed item is only marked as gone, and new items are added at the
end, so the interface can keep referring to rows by id.

## How the engine works

**Speed.** Every folder is a task on a work-stealing thread pool. A folder is
opened once and Windows hands back its entries 64 KiB at a time, each one
already carrying the size, the size on disk, the attributes and the file id.
No file is ever opened, and nothing is downloaded from cloud storage.

**Memory.** The result is one flat array with a 48 byte record per file or
folder, plus one shared pool of names. The children of a folder sit next to
each other, so a folder only stores where they start and how many there are.
In practice that is about 75 bytes per item including its name, so a drive
with two million files needs roughly 150 MB.

**Accuracy.**

* Both the logical size and the size on disk are kept. Size on disk reflects
  NTFS compression, sparse files and cloud placeholders that are not
  downloaded.
* Files compressed by Windows itself (CompactOS, `compact /exe`, and tools
  built on it) show as taking no space in a directory listing. Those files
  are asked directly, so they report what they really occupy.
* Data shared by several hard links is counted once. The extra links are
  still listed, marked as counted elsewhere. This matters most for
  `C:\Windows\WinSxS`. Hard-linked files are also asked directly, because a
  listing can show stale numbers for a link that was not the one last used.
* Junctions, symbolic links and mount points are listed but not followed, so
  nothing is counted twice and a scan cannot loop.
* Paths longer than 260 characters and names with any Unicode work.
* Folders that cannot be read are marked and reported instead of silently
  skipped.

Known limits: alternate data streams and the space folders themselves take in
the file system are not counted.

## Development

```
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all
npm run check
```

Plain `cargo` commands leave the desktop app out, because it needs a web view
to build. Add `--workspace` to include it. On Linux that needs the WebKitGTK
4.1 development package (`libwebkit2gtk-4.1-dev` on Ubuntu).

### Making a release

1. Set the new version in `Cargo.toml`, `src-tauri/tauri.conf.json` and
   `package.json`. All three must agree.
2. Merge that, then push a tag with the same number, such as `v0.2.0`.

The `Release` workflow builds the Windows and Linux downloads, starts the
Linux app once to see that it runs, and publishes everything with checksums
on the Releases page. It can also be started by hand from the Actions tab. A
pull request that changes the packaging runs the same builds without
publishing.

The engine also builds on Linux and macOS with a simple portable backend, so
most of the project can be developed and tested anywhere. The Windows backend
is in `crates/treescan/src/platform/windows.rs`.
