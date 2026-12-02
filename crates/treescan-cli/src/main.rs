//! Command line front end for the scan engine. Scans a folder, prints the
//! largest items, and reports how fast the scan was and how much memory it
//! used, so the engine can be measured on a real drive.

use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use treescan::{flags, NodeId, Progress, ScanOptions, ScanOutcome, SortKey, Tree, ROOT};

const USAGE: &str = "\
Usage: treescan <FOLDER> [OPTIONS]

Options:
  --top <N>         Largest items to show per folder (default 15)
  --depth <N>       Folder levels to show (default 1)
  --sort <KEY>      allocated (default), size, name, files or modified
  --threads <N>     Worker threads (default: one per CPU core)
  --count-hardlinks Count every hard link instead of counting shared data once
  --errors          List the folders that could not be read
  --quiet           No live progress
  -h, --help        Show this help";

struct Args {
    root: PathBuf,
    top: usize,
    depth: usize,
    sort: SortKey,
    options: ScanOptions,
    list_errors: bool,
    quiet: bool,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut root = None;
    let mut args = Args {
        root: PathBuf::new(),
        top: 15,
        depth: 1,
        sort: SortKey::Allocated,
        options: ScanOptions::default(),
        list_errors: false,
        quiet: false,
    };

    let mut it = std::env::args_os().skip(1);
    while let Some(arg) = it.next() {
        let Some(flag) = arg.to_str().filter(|s| s.starts_with('-')) else {
            if root.replace(PathBuf::from(&arg)).is_some() {
                return Err("only one folder can be scanned at a time".into());
            }
            continue;
        };
        let mut number = |name: &str| -> Result<usize, String> {
            it.next()
                .and_then(|v| v.to_str().and_then(|s| s.parse().ok()))
                .ok_or_else(|| format!("{name} needs a whole number"))
        };
        match flag {
            "-h" | "--help" => return Ok(None),
            "--top" => args.top = number("--top")?,
            "--depth" => args.depth = number("--depth")?,
            "--threads" => args.options.threads = number("--threads")?,
            "--count-hardlinks" => args.options.dedupe_hard_links = false,
            "--errors" => args.list_errors = true,
            "--quiet" => args.quiet = true,
            "--sort" => {
                let value = it.next();
                args.sort = match value.as_ref().and_then(|v| v.to_str()) {
                    Some("allocated") => SortKey::Allocated,
                    Some("size") => SortKey::Size,
                    Some("name") => SortKey::Name,
                    Some("files") => SortKey::Files,
                    Some("modified") => SortKey::Modified,
                    _ => return Err("--sort needs allocated, size, name, files or modified".into()),
                };
            }
            other => return Err(format!("unknown option {other}")),
        }
    }

    args.root = root.ok_or("no folder given")?;
    Ok(Some(args))
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let progress = Progress::new();
    let show_progress = !args.quiet && std::io::stderr().is_terminal();
    let result = std::thread::scope(|s| {
        let scan = s.spawn(|| treescan::scan(&args.root, &args.options, &progress));
        if show_progress {
            while !scan.is_finished() {
                std::thread::sleep(Duration::from_millis(100));
                let p = progress.snapshot();
                eprint!(
                    "\r  {} files, {} folders, {} on disk   ",
                    group(p.files),
                    group(p.dirs),
                    human(p.allocated)
                );
                let _ = std::io::stderr().flush();
            }
            eprint!("\r{:70}\r", "");
        }
        scan.join().expect("the scan thread panicked")
    });

    let outcome = match result {
        Ok(outcome) => outcome,
        Err(e) => {
            eprintln!("error: cannot scan {}: {e}", args.root.display());
            return ExitCode::FAILURE;
        }
    };

    let mut out = String::new();
    print_summary(&mut out, &outcome);
    let _ = writeln!(
        out,
        "\n{:>10}  {:>10}  {:>11}  {:>16}  Name",
        "On disk", "Size", "Files", "Modified"
    );
    print_row(&mut out, &outcome.tree, ROOT, 0);
    print_children(&mut out, &outcome.tree, ROOT, 1, &args);

    if args.list_errors && !outcome.errors.is_empty() {
        let _ = writeln!(out, "\nFolders that could not be read:");
        for e in &outcome.errors {
            let _ = writeln!(out, "  {}: {}", outcome.tree.display_path(e.node), e.error);
        }
    }
    // Ignore a closed pipe, as when the output goes to `more` or `head`.
    let _ = std::io::stdout().lock().write_all(out.as_bytes());
    ExitCode::SUCCESS
}

fn print_summary(out: &mut String, outcome: &ScanOutcome) {
    let tree = &outcome.tree;
    let root = tree.node(ROOT);
    let items = tree.len() as u64;
    let secs = outcome.elapsed.as_secs_f64();

    let _ = writeln!(
        out,
        "Scanned {} in {:.2} s ({} items per second){}",
        tree.name(ROOT),
        secs,
        group((items as f64 / secs.max(1e-9)) as u64),
        if outcome.cancelled { ", cancelled" } else { "" }
    );
    let _ = writeln!(
        out,
        "  Files: {}   Folders: {}   Unreadable folders: {}",
        group(u64::from(root.files)),
        group(u64::from(root.dirs)),
        group(outcome.errors.len() as u64)
    );
    let _ = writeln!(
        out,
        "  Size: {} ({} bytes)   On disk: {} ({} bytes)",
        human(root.size),
        group(root.size),
        human(root.allocated),
        group(root.allocated)
    );
    let memory = tree.memory_bytes() as u64;
    let _ = write!(
        out,
        "  Tree memory: {} ({:.1} bytes per item)",
        human(memory),
        memory as f64 / items as f64
    );
    match peak_memory() {
        Some(peak) => {
            let _ = writeln!(out, "   Peak process memory: {}", human(peak));
        }
        None => out.push('\n'),
    }
}

fn print_children(out: &mut String, tree: &Tree, id: NodeId, level: usize, args: &Args) {
    if level > args.depth {
        return;
    }
    let children = tree.sorted_children(id, args.sort, args.sort != SortKey::Name);
    for &child in children.iter().take(args.top) {
        print_row(out, tree, child, level);
        if tree.node(child).is_dir() {
            print_children(out, tree, child, level + 1, args);
        }
    }
    if children.len() > args.top {
        let _ = writeln!(
            out,
            "{:55}{}... {} more",
            "",
            "  ".repeat(level),
            group((children.len() - args.top) as u64)
        );
    }
}

fn print_row(out: &mut String, tree: &Tree, id: NodeId, level: usize) {
    let n = tree.node(id);
    let files = if n.is_dir() {
        group(u64::from(n.files))
    } else {
        String::new()
    };
    let mut notes = String::new();
    for (flag, note) in [
        (flags::LINK, " [link, not followed]"),
        (flags::HARDLINK_DUP, " [hard link, counted elsewhere]"),
        (flags::ERROR, " [could not be read]"),
    ] {
        if n.has(flag) {
            notes.push_str(note);
        }
    }
    let _ = writeln!(
        out,
        "{:>10}  {:>10}  {:>11}  {:>16}  {}{}{}{}",
        human(n.allocated),
        human(n.size),
        files,
        date(n.mtime),
        "  ".repeat(level),
        tree.name(id),
        if n.is_dir() && id != ROOT {
            std::path::MAIN_SEPARATOR_STR
        } else {
            ""
        },
        notes
    );
}

/// Formats a byte count the way Windows Explorer does, with 1 KB = 1024 bytes.
fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Formats a number with thousands separators.
fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Formats seconds since the Unix epoch as a UTC date and time.
fn date(unix_secs: u32) -> String {
    if unix_secs == 0 {
        return String::new();
    }
    let days = i64::from(unix_secs / 86_400);
    let secs = unix_secs % 86_400;
    // Civil-from-days, after Howard Hinnant's date algorithms.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        secs / 3600,
        secs % 3600 / 60
    )
}

/// The most memory this process has held at once, if the OS can tell.
#[cfg(windows)]
fn peak_memory() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: the counters struct is plain data, so all zeroes is valid.
    let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the pseudo handle for this process is always valid and
    // `counters` is writable for the size passed.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    (ok != 0).then_some(counters.PeakWorkingSetSize as u64)
}

#[cfg(not(windows))]
fn peak_memory() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_sizes() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(1023), "1023 B");
        assert_eq!(human(1024), "1.0 KB");
        assert_eq!(human(1536), "1.5 KB");
        assert_eq!(human(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn groups_digits() {
        assert_eq!(group(0), "0");
        assert_eq!(group(999), "999");
        assert_eq!(group(1000), "1,000");
        assert_eq!(group(1_234_567), "1,234,567");
    }

    #[test]
    fn formats_dates() {
        assert_eq!(date(0), "");
        assert_eq!(date(86_400), "1970-01-02 00:00");
        assert_eq!(date(951_782_400), "2000-02-29 00:00");
        assert_eq!(date(1_796_208_302), "2026-12-02 10:45");
    }
}
