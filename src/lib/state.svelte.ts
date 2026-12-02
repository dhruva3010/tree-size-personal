// What the whole interface knows, and the actions that change it.

import { backend } from "./api";
import type { Drive, ProgressInfo, ScanFailure, SortKey, Summary } from "./types";

export const app = $state({
  phase: "idle" as "idle" | "scanning" | "ready",
  drives: [] as Drive[],
  /** The folder being scanned, or scanned last. */
  target: "",
  progress: null as ProgressInfo | null,
  summary: null as Summary | null,
  error: "",
  /** Number of rows in the tree view. */
  total: 0,
  /** Goes up whenever the rows have changed and must be read again. */
  version: 0,
  sortKey: "allocated" as SortKey,
  descending: true,
  /** Folders that could not be read, once asked for. */
  failures: null as ScanFailure[] | null,
});

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function showResult(summary: Summary) {
  app.summary = summary;
  app.target = summary.root;
  app.total = summary.rows;
  app.progress = null;
  // A new result always starts largest first.
  app.sortKey = "allocated";
  app.descending = true;
  app.version += 1;
  app.phase = "ready";
}

export async function init() {
  await backend.onProgress((progress) => {
    if (app.phase === "scanning") app.progress = progress;
  });
  await backend.onFinished(showResult);
  await backend.onFailed((text) => {
    app.error = text;
    app.phase = "idle";
  });

  app.drives = await backend.listDrives();
  const existing = await backend.summary();
  if (existing) {
    showResult(existing);
    return;
  }
  const startup = await backend.startupPath();
  if (startup) await scan(startup);
}

export async function scan(path: string) {
  if (app.phase === "scanning") return;
  app.error = "";
  app.target = path;
  app.summary = null;
  app.failures = null;
  app.progress = null;
  app.total = 0;
  app.phase = "scanning";
  try {
    await backend.startScan(path);
  } catch (error) {
    app.error = message(error);
    app.phase = "idle";
  }
}

export async function chooseFolder() {
  const path = await backend.pickFolder();
  if (path) await scan(path);
}

export async function cancel() {
  await backend.cancelScan();
}

export async function toggle(id: number) {
  const result = await backend.toggle(id);
  if (result) {
    app.total = result.total;
    app.version += 1;
  }
  return result;
}

export async function sortBy(key: SortKey) {
  // A second click on the same column reverses it. Otherwise numbers start
  // largest first and names start at A.
  const descending = app.sortKey === key ? !app.descending : key !== "name";
  app.total = await backend.setSort(key, descending);
  app.sortKey = key;
  app.descending = descending;
  app.version += 1;
}

export async function collapseAll() {
  app.total = await backend.collapseAll();
  app.version += 1;
}

export async function toggleFailures() {
  app.failures = app.failures ? null : await backend.failures();
}
