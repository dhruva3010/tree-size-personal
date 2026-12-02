// Shapes of the data the Rust side sends. They mirror `crates/appcore`.

export interface Drive {
  path: string;
  label: string;
  kind: "fixed" | "removable" | "network" | "optical" | "other";
  fileSystem: string;
  total: number;
  free: number;
}

export interface RowInfo {
  id: number;
  depth: number;
  name: string;
  isDir: boolean;
  expanded: boolean;
  expandable: boolean;
  size: number;
  allocated: number;
  files: number;
  dirs: number;
  /** Seconds since the Unix epoch, or 0 if unknown. */
  modified: number;
  flags: number;
  /** Share of the parent's size on disk, 0 to 100. */
  percent: number;
}

export interface Page {
  total: number;
  start: number;
  rows: RowInfo[];
}

export interface Toggled {
  index: number;
  expanded: boolean;
  total: number;
}

export interface Summary {
  root: string;
  files: number;
  dirs: number;
  size: number;
  allocated: number;
  unreadable: number;
  elapsedMs: number;
  cancelled: boolean;
  memoryBytes: number;
  rows: number;
}

export interface ProgressInfo {
  files: number;
  dirs: number;
  size: number;
  allocated: number;
  unreadable: number;
  elapsedMs: number;
}

export interface ScanFailure {
  path: string;
  reason: string;
}

/** What the interface needs to know about one item before acting on it. */
export interface ItemInfo {
  id: number;
  name: string;
  /** The full path, as File Explorer shows it. */
  path: string;
  isDir: boolean;
  isLink: boolean;
  /** The scanned folder itself. */
  isRoot: boolean;
  size: number;
  allocated: number;
  files: number;
  dirs: number;
}

/** Something a file operation could not do. */
export interface ProblemInfo {
  path: string;
  reason: string;
}

/** The state of things after a file operation. */
export interface Change {
  summary: Summary;
  /** Number of items the operation was carried out on. */
  done: number;
  problems: ProblemInfo[];
  /** Problems beyond the ones listed. */
  moreProblems: number;
  cancelled: boolean;
  /** The item to select now, if the operation points at one. */
  focus: number | null;
  /** The row `focus` is on, if it is visible. */
  focusIndex: number | null;
}

/** Counters of a running copy or move. */
export interface OperationProgress {
  files: number;
  bytes: number;
}

export type SortKey = "allocated" | "size" | "name" | "files" | "modified";

/** Bits of `RowInfo.flags`. They mirror `treescan::flags`. */
export const Flag = {
  Dir: 1 << 0,
  Link: 1 << 1,
  HardLinkDup: 1 << 2,
  Error: 1 << 3,
  Hidden: 1 << 4,
  System: 1 << 5,
  Compressed: 1 << 6,
  Sparse: 1 << 7,
  Cloud: 1 << 8,
} as const;
