//! The desktop app: a window around `appcore`.
//!
//! Everything the interface can ask for is one of the commands below. A scan
//! runs on its own threads and reports back through three events:
//! `scan-progress` while it runs, then `scan-finished` or `scan-failed`.

// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use appcore::drives::{self, Drive};
use appcore::{Page, ProgressInfo, ScanFailure, Session, Summary, Toggled};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use treescan::{Progress, ScanOptions};

/// How often a running scan reports its counters.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
struct AppState {
    /// The last finished scan and its tree view.
    session: Mutex<Option<Session>>,
    /// The scan that is running now, if any.
    running: Mutex<Option<Arc<Progress>>>,
}

/// Locks `mutex`, carrying on with the data if another thread panicked while
/// holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
fn list_drives() -> Vec<Drive> {
    drives::list()
}

/// Shows the system folder picker. `None` if it was dismissed.
#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    let folder = app.dialog().file().blocking_pick_folder()?;
    let path = folder.into_path().ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// A folder named on the command line, to scan as soon as the window opens.
#[tauri::command]
fn startup_path() -> Option<String> {
    let arg = std::env::args_os().nth(1)?;
    let path = PathBuf::from(arg);
    path.is_dir().then(|| path.to_string_lossy().into_owned())
}

#[tauri::command]
fn start_scan(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<(), String> {
    let progress = Arc::new(Progress::new());
    {
        let mut running = lock(&state.running);
        if running.is_some() {
            return Err("A scan is already running.".to_owned());
        }
        *running = Some(Arc::clone(&progress));
    }
    // Let go of the previous result before the new scan builds its own, so
    // the two are never in memory together.
    *lock(&state.session) = None;

    let worker = app.clone();
    let spawned = std::thread::Builder::new()
        .name("scan".to_owned())
        .spawn(move || run_scan(worker, PathBuf::from(path), progress));
    if let Err(e) = spawned {
        *lock(&state.running) = None;
        return Err(format!("Could not start the scan: {e}"));
    }
    Ok(())
}

fn run_scan(app: AppHandle, path: PathBuf, progress: Arc<Progress>) {
    let started = Instant::now();
    let result = std::thread::scope(|scope| {
        let scan = scope.spawn(|| treescan::scan(&path, &ScanOptions::default(), &progress));
        while !scan.is_finished() {
            std::thread::sleep(PROGRESS_INTERVAL);
            let info = ProgressInfo::new(progress.snapshot(), started.elapsed());
            let _ = app.emit("scan-progress", info);
        }
        scan.join()
    });

    let state = app.state::<AppState>();
    let outcome = match result {
        Ok(Ok(outcome)) => {
            let session = Session::new(outcome);
            let summary = session.summary();
            *lock(&state.session) = Some(session);
            Ok(summary)
        }
        Ok(Err(e)) => Err(format!("Cannot scan {}: {e}", path.display())),
        Err(_) => Err("The scan stopped unexpectedly.".to_owned()),
    };
    *lock(&state.running) = None;

    let _ = match outcome {
        Ok(summary) => app.emit("scan-finished", summary),
        Err(message) => app.emit("scan-failed", message),
    };
}

/// Asks the running scan to stop. It finishes with what it has found so far.
#[tauri::command]
fn cancel_scan(state: State<'_, AppState>) {
    if let Some(progress) = lock(&state.running).as_ref() {
        progress.cancel();
    }
}

#[tauri::command]
fn summary(state: State<'_, AppState>) -> Option<Summary> {
    lock(&state.session).as_ref().map(Session::summary)
}

#[tauri::command]
fn failures(state: State<'_, AppState>) -> Vec<ScanFailure> {
    lock(&state.session)
        .as_ref()
        .map(|s| s.failures().to_vec())
        .unwrap_or_default()
}

#[tauri::command]
fn rows(state: State<'_, AppState>, start: usize, end: usize) -> Page {
    match lock(&state.session).as_ref() {
        Some(session) => session.rows(start, end),
        None => Page {
            total: 0,
            start: 0,
            rows: Vec::new(),
        },
    }
}

#[tauri::command]
fn toggle(state: State<'_, AppState>, id: u32) -> Option<Toggled> {
    lock(&state.session).as_mut()?.toggle(id)
}

#[tauri::command]
fn set_sort(state: State<'_, AppState>, key: String, descending: bool) -> Result<usize, String> {
    match lock(&state.session).as_mut() {
        Some(session) => session.set_sort(&key, descending),
        None => Ok(0),
    }
}

#[tauri::command]
fn collapse_all(state: State<'_, AppState>) -> usize {
    lock(&state.session)
        .as_mut()
        .map_or(0, Session::collapse_all)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_drives,
            pick_folder,
            startup_path,
            start_scan,
            cancel_scan,
            summary,
            failures,
            rows,
            toggle,
            set_sort,
            collapse_all,
        ])
        .run(tauri::generate_context!())
        .expect("the app failed to start");
}
