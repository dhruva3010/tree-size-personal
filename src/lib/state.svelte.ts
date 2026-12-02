// What the whole interface knows, and the actions that change it.

import { backend } from "./api";
import { bytes, count } from "./format";
import { BIN } from "./platform";
import type {
  Change,
  Drive,
  ItemInfo,
  OperationProgress,
  ProblemInfo,
  ProgressInfo,
  ScanFailure,
  SortKey,
  Summary,
} from "./types";

/** A file operation that is running, and how far along it is. */
export interface Busy {
  label: string;
  /** A line for when there are no numbers to show. */
  detail: string;
  /** The counters, once the first ones have arrived. */
  progress: OperationProgress | null;
  /** How much there is to do, when that is known, for a bar that fills up. */
  total: { files: number; bytes: number } | null;
  /** What the operation does, which decides how the numbers are worded. */
  kind: "delete" | "copy" | "other";
  cancellable: boolean;
  /** When it started, in milliseconds as `Date.now()` gives them. */
  startedAt: number;
}

/** What `run` needs to know to show an operation while it runs. */
type Showing = Pick<Busy, "label"> & Partial<Pick<Busy, "detail" | "total" | "kind" | "cancellable">>;

/** A short message about what a file operation did, or could not do. */
export interface Notice {
  tone: "ok" | "warn";
  text: string;
  problems: ProblemInfo[];
  /** Problems beyond the ones listed. */
  more: number;
}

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

  /** The row that is selected in the tree. */
  selectedId: null as number | null,
  /** A row to scroll to, once the rows have been read again. */
  scrollTo: null as number | null,
  /** A row to select by its place in the list, once the rows have been read again. */
  selectIndex: null as number | null,
  /** The item that was copied or cut inside the app, waiting to be pasted. */
  clipboard: null as { id: number; name: string; cut: boolean } | null,
  /** The row whose name is being edited. */
  renamingId: null as number | null,
  /** A delete waiting for a yes or no. */
  confirm: null as { item: ItemInfo; permanent: boolean; index: number } | null,
  /** The file operation that is running. */
  busy: null as Busy | null,
  notice: null as Notice | null,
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
  // Nothing from the previous result means anything in this one.
  app.selectedId = null;
  app.clipboard = null;
  app.renamingId = null;
  app.confirm = null;
  app.notice = null;
  app.version += 1;
  app.phase = "ready";
}

export async function init() {
  await backend.onProgress((progress) => {
    if (app.phase === "scanning") app.progress = progress;
  });
  await backend.onFinished(showResult);
  await backend.onOperationProgress((progress) => {
    if (app.busy) app.busy.progress = progress;
  });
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
  // A scan replaces the result that a running file operation is working on.
  if (app.phase === "scanning" || app.busy) return;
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
  if (app.busy) return;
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

// File management. Every action below runs one operation on the Rust side,
// which answers with the new totals, and then has the rows read again.

let noticeTimer: ReturnType<typeof setTimeout> | undefined;

function notify(notice: Notice | null) {
  clearTimeout(noticeTimer);
  app.notice = notice;
  // Good news goes away by itself. Problems stay until they are dismissed.
  if (notice?.tone === "ok") noticeTimer = setTimeout(() => (app.notice = null), 5000);
}

export function dismissNotice() {
  notify(null);
}

function applyChange(change: Change) {
  app.summary = change.summary;
  app.total = change.summary.rows;
  if (change.focus !== null) {
    app.selectedId = change.focus;
    app.scrollTo = change.focusIndex;
  }
  app.version += 1;
}

/**
 * Runs one file operation and shows how it went. `describe` words the
 * result when nothing went wrong, or returns "" to say nothing.
 */
async function run(
  showing: Showing,
  work: () => Promise<Change>,
  describe: (change: Change) => string,
  /** Runs on success, just before the rows are read again. */
  settle?: (change: Change) => void,
): Promise<Change | null> {
  if (app.busy || app.phase !== "ready") return null;
  app.busy = {
    detail: "",
    total: null,
    kind: "other",
    cancellable: false,
    ...showing,
    progress: null,
    startedAt: Date.now(),
  };
  notify(null);
  try {
    const change = await work();
    settle?.(change);
    applyChange(change);
    const failed = change.problems.length + change.moreProblems;
    if (failed > 0) {
      const done = describe(change);
      const what = failed === 1 ? "One thing could not be done." : `${failed} things could not be done.`;
      notify({
        tone: "warn",
        text: done ? `${done} ${what}` : what,
        problems: change.problems,
        more: change.moreProblems,
      });
    } else {
      const text = describe(change);
      if (text) notify({ tone: "ok", text, problems: [], more: 0 });
    }
    return change;
  } catch (error) {
    notify({ tone: "warn", text: message(error), problems: [], more: 0 });
    // The operation may have corrected the list before it gave up.
    const summary = await backend.summary();
    if (summary) {
      app.summary = summary;
      app.total = summary.rows;
    }
    app.version += 1;
    return null;
  } finally {
    app.busy = null;
  }
}

export async function cancelOperation() {
  await backend.cancelOperation();
}

/** Asks whether to delete the item on row `index`. Nothing is deleted yet. */
export async function askDelete(id: number, permanent: boolean, index: number) {
  if (app.busy) return;
  try {
    const item = await backend.item(id);
    if (item.isRoot) {
      notify({ tone: "warn", text: "The scanned folder itself cannot be deleted here.", problems: [], more: 0 });
      return;
    }
    app.confirm = { item, permanent, index };
  } catch (error) {
    notify({ tone: "warn", text: message(error), problems: [], more: 0 });
  }
}

export async function confirmDelete() {
  const pending = app.confirm;
  if (!pending) return;
  app.confirm = null;
  const { item, permanent, index } = pending;
  const files = item.isDir && !item.isLink ? item.files : 1;
  await run(
    permanent
      ? {
          label: `Deleting ${item.name}`,
          kind: "delete",
          total: { files, bytes: item.size },
          cancellable: true,
        }
      : {
          label: `Moving ${item.name} to the ${BIN}`,
          // The system does this part and says nothing until it is done.
          detail:
            files > 1
              ? `The system is moving ${count(files)} files. A large folder can take a while.`
              : "",
        },
    () => backend.deleteItems([item.id], permanent),
    (change) => {
      if (change.cancelled && change.done === 0) {
        return `Stopped. What was already deleted is gone, and the rest of ${item.name} is still there.`;
      }
      if (change.done === 0) {
        return change.problems.length > 0 ? "" : `${item.name} was already gone, so it was taken off the list.`;
      }
      const where = permanent ? "Deleted" : `Moved to the ${BIN}:`;
      const freed = !permanent
        ? ` Space is freed once the ${BIN} is emptied.`
        : item.allocated > 0
          ? ` ${bytes(item.allocated)} freed.`
          : "";
      return `${where} ${item.name}.${freed}`;
    },
    (change) => {
      // What was copied or cut may have been inside what is gone now.
      app.clipboard = null;
      // Keep the selection where it was, on whatever row moved up. If the
      // item is still there, it stays selected.
      if (change.done > 0) {
        app.selectedId = null;
        app.selectIndex = index;
      }
    },
  );
}

export function startRename(id: number) {
  if (!app.busy) app.renamingId = id;
}

export async function commitRename(id: number, oldName: string, newName: string) {
  app.renamingId = null;
  const name = newName.trim();
  if (name === "" || name === oldName) return;
  const change = await run({ label: `Renaming ${oldName}` }, () => backend.renameItem(id, name), () => "");
  if (change && app.clipboard?.id === id) app.clipboard.name = name;
}

export function copyItem(id: number, name: string, cut: boolean) {
  app.clipboard = { id, name, cut };
}

/** Pastes what was copied or cut into `dest`, or into the folder `dest` is in. */
export async function paste(dest: number) {
  const clip = app.clipboard;
  if (!clip || app.busy) return;
  // How much there is to copy, for the bar. Without it the copy still runs.
  const item = await backend.item(clip.id).catch(() => null);
  const change = await run(
    {
      label: clip.cut ? `Moving ${clip.name}` : `Copying ${clip.name}`,
      kind: "copy",
      total: item && { files: item.isDir && !item.isLink ? item.files : 1, bytes: item.size },
      cancellable: true,
    },
    () => backend.pasteItems([clip.id], dest, clip.cut),
    (change) => {
      if (change.cancelled) return "Stopped. What was already copied has been kept.";
      if (change.done === 0) {
        return change.problems.length > 0 ? "" : `${clip.name} is already in this folder.`;
      }
      return clip.cut ? `Moved ${clip.name}.` : `Copied ${clip.name}.`;
    },
  );
  // What was cut has moved, or is no longer where the list had it.
  if (clip.cut && (change === null || change.done > 0)) app.clipboard = null;
}

export async function refreshFolder(id: number) {
  await run({ label: "Reading the folder again" }, () => backend.refreshFolder(id), () => "");
}

export async function reveal(id: number) {
  try {
    await backend.revealItem(id);
  } catch (error) {
    notify({ tone: "warn", text: message(error), problems: [], more: 0 });
  }
}

/** Puts text on the system clipboard. */
async function writeClipboard(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // The older way, for a web view that will not hand out the clipboard.
    const box = document.createElement("textarea");
    box.value = text;
    box.style.position = "fixed";
    box.style.opacity = "0";
    document.body.append(box);
    box.select();
    const copied = document.execCommand("copy");
    box.remove();
    if (!copied) throw new Error("the clipboard is not available");
  }
}

export async function copyPath(id: number) {
  try {
    const item = await backend.item(id);
    await writeClipboard(item.path);
    notify({ tone: "ok", text: "Path copied.", problems: [], more: 0 });
  } catch (error) {
    notify({ tone: "warn", text: `The path could not be copied: ${message(error)}`, problems: [], more: 0 });
  }
}
