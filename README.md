# tree-size-personal

A fast, memory efficient disk space analyzer for Windows, written in Rust. It
shows where disk space goes, largest first, and is being built towards a full
app that can also delete, rename, copy and move what it finds.

## Status

| Step | What | State |
| --- | --- | --- |
| 1 | Scan engine and command line tool | Done |
| 2 | Desktop app (Tauri) with a size-sorted tree | Next |
| 3 | File management: delete, rename, copy, cut and paste | Planned |
| 4 | Optional extras: admin "turbo" scan, treemap, installer | Planned |

## Layout

| Path | What |
| --- | --- |
| `crates/treescan` | The scan engine, as a library |
| `crates/treescan-cli` | `treescan`, a command line tool for trying and measuring the engine |

## Try it

```
cargo build --release
target\release\treescan.exe C:\Users --top 20 --depth 2
```

It prints how long the scan took, how many items per second it read, how much
memory the result takes, and the largest items. `treescan --help` lists the
options.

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
```

The engine also builds on Linux and macOS with a simple portable backend, so
most of it can be developed and tested anywhere. The Windows backend is in
`crates/treescan/src/platform/windows.rs`.
