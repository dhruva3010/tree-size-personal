// The one place the interface talks to the Rust side.

import type {
  Drive,
  Page,
  ProgressInfo,
  ScanFailure,
  SortKey,
  Summary,
  Toggled,
} from "./types";

export type Unlisten = () => void;

export interface Backend {
  listDrives(): Promise<Drive[]>;
  /** Shows the system folder picker. Resolves to null if it is dismissed. */
  pickFolder(): Promise<string | null>;
  /** A folder given on the command line, to scan straight away. */
  startupPath(): Promise<string | null>;
  startScan(path: string): Promise<void>;
  cancelScan(): Promise<void>;
  summary(): Promise<Summary | null>;
  failures(): Promise<ScanFailure[]>;
  rows(start: number, end: number): Promise<Page>;
  toggle(id: number): Promise<Toggled | null>;
  setSort(key: SortKey, descending: boolean): Promise<number>;
  collapseAll(): Promise<number>;
  onProgress(handler: (progress: ProgressInfo) => void): Promise<Unlisten>;
  onFinished(handler: (summary: Summary) => void): Promise<Unlisten>;
  onFailed(handler: (message: string) => void): Promise<Unlisten>;
}

async function tauriBackend(): Promise<Backend> {
  const { invoke } = await import("@tauri-apps/api/core");
  const { listen } = await import("@tauri-apps/api/event");
  const on = <T>(event: string, handler: (payload: T) => void) =>
    listen<T>(event, (e) => handler(e.payload));

  return {
    listDrives: () => invoke("list_drives"),
    pickFolder: () => invoke("pick_folder"),
    startupPath: () => invoke("startup_path"),
    startScan: (path) => invoke("start_scan", { path }),
    cancelScan: () => invoke("cancel_scan"),
    summary: () => invoke("summary"),
    failures: () => invoke("failures"),
    rows: (start, end) => invoke("rows", { start, end }),
    toggle: (id) => invoke("toggle", { id }),
    setSort: (key, descending) => invoke("set_sort", { key, descending }),
    collapseAll: () => invoke("collapse_all"),
    onProgress: (handler) => on("scan-progress", handler),
    onFinished: (handler) => on("scan-finished", handler),
    onFailed: (handler) => on("scan-failed", handler),
  };
}

async function connect(): Promise<Backend> {
  if ("__TAURI_INTERNALS__" in window) return tauriBackend();
  // Outside the app window there is no Rust side. During development a
  // stand-in with made-up data lets the interface run in a plain browser.
  if (import.meta.env.DEV) return (await import("./mock")).mockBackend();
  throw new Error("This page only works inside the Tree Size Personal app.");
}

export const backend: Backend = await connect();
