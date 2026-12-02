// A stand-in for the Rust side, with made-up data, so the interface can run
// in a plain browser during development. It is never part of a release build.
//
// Add `?hold` to the address to keep a scan running forever, which is handy
// for working on the progress display.

import type { Backend } from "./api";
import type {
  Change,
  Drive,
  ItemInfo,
  OperationProgress,
  Page,
  ProgressInfo,
  RowInfo,
  SortKey,
  Summary,
  Toggled,
} from "./types";
import { Flag } from "./types";

interface Node {
  id: number;
  name: string;
  parent: Node | null;
  children: Node[];
  isDir: boolean;
  size: number;
  allocated: number;
  files: number;
  dirs: number;
  modified: number;
  flags: number;
}

/** A small seeded random number generator, so the data is the same each run. */
function mulberry32(seed: number): () => number {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const FOLDERS = [
  "Users", "Windows", "Program Files", "Program Files (x86)", "ProgramData",
  "Documents", "Downloads", "Pictures", "Videos", "Music", "Projects", "Games",
  "AppData", "node_modules", "target", "cache", "Backups", "Steam", "System32",
  "WinSxS", "Installer", "Temp", "logs", "assets", "src", "build", "Photos 2024",
];
const FILES = [
  "pagefile.sys", "hiberfil.sys", "swapfile.sys", "setup.exe", "archive.zip",
  "movie.mkv", "backup.vhdx", "photo.raw", "index.db", "report.pdf", "notes.txt",
  "game.pak", "installer.msi", "data.bin", "thumbs.db", "song.flac", "disk.iso",
  "model.safetensors", "trace.etl", "readme.md",
];

function buildTree(rootName: string): Node {
  const random = mulberry32(42);
  let nextId = 0;
  const now = Math.floor(Date.UTC(2026, 10, 30) / 1000);
  const pick = <T>(list: T[]) => list[Math.floor(random() * list.length)];

  const make = (name: string, parent: Node | null, isDir: boolean): Node => ({
    id: nextId++,
    name,
    parent,
    children: [],
    isDir,
    size: 0,
    allocated: 0,
    files: 0,
    dirs: 0,
    modified: now - Math.floor(random() * 86_400 * 900),
    flags: isDir ? Flag.Dir : 0,
  });

  const fill = (dir: Node, depth: number) => {
    const used = new Set<string>();
    const unique = (base: string) => {
      let name = base;
      for (let n = 2; used.has(name); n++) name = base.replace(/(\.\w+)?$/, ` (${n})$1`);
      used.add(name);
      return name;
    };
    const dirCount = depth >= 5 ? 0 : Math.floor(random() * (depth === 0 ? 9 : 5)) + (depth < 2 ? 2 : 0);
    const fileCount = Math.floor(random() * 9) + (depth === 0 ? 3 : 1);

    for (let i = 0; i < dirCount; i++) {
      const child = make(unique(pick(FOLDERS)), dir, true);
      dir.children.push(child);
      if (random() < 0.04) {
        child.flags |= Flag.Link;
      } else if (random() < 0.03) {
        child.flags |= Flag.Error;
      } else {
        fill(child, depth + 1);
      }
      dir.dirs += 1 + child.dirs;
      dir.files += child.files;
      dir.size += child.size;
      dir.allocated += child.allocated;
    }
    for (let i = 0; i < fileCount; i++) {
      const child = make(unique(pick(FILES)), dir, false);
      child.size = Math.floor(Math.exp(random() * 22 + 2));
      child.allocated = Math.ceil(child.size / 4096) * 4096;
      const kind = random();
      if (kind < 0.08) {
        child.flags |= Flag.Compressed;
        child.allocated = Math.ceil((child.size * 0.45) / 4096) * 4096;
      } else if (kind < 0.11) {
        child.flags |= Flag.HardLinkDup;
      } else if (kind < 0.13) {
        child.flags |= Flag.Cloud;
        child.allocated = 0;
      }
      dir.children.push(child);
      dir.files += 1;
      if (!(child.flags & Flag.HardLinkDup)) {
        dir.size += child.size;
        dir.allocated += child.allocated;
      }
    }
  };

  const root = make(rootName, null, true);
  fill(root, 0);
  return root;
}

const DRIVES: Drive[] = [
  { path: "C:\\", label: "Windows", kind: "fixed", fileSystem: "NTFS", total: 511e9, free: 86e9 },
  { path: "D:\\", label: "Data", kind: "fixed", fileSystem: "NTFS", total: 2000e9, free: 1210e9 },
  { path: "E:\\", label: "", kind: "removable", fileSystem: "exFAT", total: 64e9, free: 3.1e9 },
];

export function mockBackend(): Backend {
  const hold = new URLSearchParams(location.search).has("hold");
  const progressHandlers = new Set<(p: ProgressInfo) => void>();
  const operationHandlers = new Set<(p: OperationProgress) => void>();
  let stopOperation = false;
  // Ids for copies, far above anything the made-up tree uses.
  let nextCopyId = 1_000_000;
  const finishedHandlers = new Set<(s: Summary) => void>();

  let root: Node | null = null;
  let rows: { node: Node; depth: number }[] = [];
  let expanded = new Set<number>();
  let sort: SortKey = "allocated";
  let descending = true;
  let elapsedMs = 0;
  let timer: ReturnType<typeof setInterval> | undefined;

  const compare = (a: Node, b: Node) => {
    const byName = a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
    let order: number;
    switch (sort) {
      case "allocated": order = a.allocated - b.allocated || a.size - b.size; break;
      case "size": order = a.size - b.size || a.allocated - b.allocated; break;
      case "files": order = a.files - b.files; break;
      case "modified": order = a.modified - b.modified; break;
      case "name": order = byName; break;
    }
    return (descending ? -order : order) || byName;
  };

  const pushChildren = (node: Node, depth: number, out: typeof rows) => {
    for (const child of [...node.children].sort(compare)) {
      out.push({ node: child, depth });
      if (expanded.has(child.id)) pushChildren(child, depth + 1, out);
    }
  };

  const rebuild = () => {
    rows = [];
    if (!root) return;
    rows.push({ node: root, depth: 0 });
    if (expanded.has(root.id)) pushChildren(root, 1, rows);
  };

  const toRow = ({ node, depth }: (typeof rows)[number]): RowInfo => ({
    id: node.id,
    depth,
    name: node.name,
    isDir: node.isDir,
    expanded: expanded.has(node.id),
    expandable: node.children.length > 0,
    size: node.size,
    allocated: node.allocated,
    files: node.files,
    dirs: node.dirs,
    modified: node.modified,
    flags: node.flags,
    percent: node.parent
      ? node.parent.allocated === 0
        ? 0
        : Math.min(100, (node.allocated / node.parent.allocated) * 100)
      : 100,
  });

  const summary = (): Summary | null =>
    root && {
      root: root.name,
      files: root.files,
      dirs: root.dirs,
      size: root.size,
      allocated: root.allocated,
      unreadable: 3,
      elapsedMs,
      cancelled: false,
      memoryBytes: (root.files + root.dirs) * 75,
      rows: rows.length,
    };

  const find = (id: number, from: Node | null = root): Node | null => {
    if (!from) return null;
    if (from.id === id) return from;
    for (const child of from.children) {
      const found = find(id, child);
      if (found) return found;
    }
    return null;
  };

  const must = (id: number): Node => {
    const node = find(id);
    if (!node) throw new Error("That item is no longer in the list.");
    return node;
  };

  const pathOf = (node: Node): string =>
    node.parent ? `${pathOf(node.parent).replace(/\\$/, "")}\\${node.name}` : node.name;

  const isFolder = (node: Node) => node.isDir && !(node.flags & Flag.Link);

  /** Adds what `node` weighs to every folder above it, or takes it away. */
  const adjust = (node: Node, sign: 1 | -1) => {
    const counted = node.isDir || !(node.flags & Flag.HardLinkDup);
    for (let at = node.parent; at; at = at.parent) {
      at.files += sign * (node.isDir ? node.files : 1);
      at.dirs += sign * (node.isDir ? node.dirs + 1 : 0);
      if (counted) {
        at.size += sign * node.size;
        at.allocated += sign * node.allocated;
      }
    }
  };

  const detach = (node: Node) => {
    adjust(node, -1);
    node.parent!.children = node.parent!.children.filter((c) => c !== node);
  };

  const attach = (node: Node, parent: Node) => {
    node.parent = parent;
    parent.children.push(node);
    adjust(node, 1);
  };

  const clone = (node: Node, parent: Node | null): Node => {
    const copy: Node = { ...node, id: nextCopyId++, parent, children: [] };
    copy.children = node.children.map((child) => clone(child, copy));
    return copy;
  };

  const freeName = (parent: Node, name: string, beside: boolean): string => {
    const taken = (n: string) => parent.children.some((c) => c.name === n);
    if (!taken(name)) return name;
    const dot = name.lastIndexOf(".");
    const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
    for (let n = 1; ; n++) {
      const suffix = beside ? (n === 1 ? " - Copy" : ` - Copy (${n})`) : ` (${n + 1})`;
      if (!taken(stem + suffix + ext)) return stem + suffix + ext;
    }
  };

  const change = (done: number, focus: number | null): Change => {
    rebuild();
    const index = focus === null ? -1 : rows.findIndex((r) => r.node.id === focus);
    return {
      summary: summary()!,
      done,
      problems: [],
      moreProblems: 0,
      cancelled: false,
      focus,
      focusIndex: index < 0 ? null : index,
    };
  };

  const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

  const finish = (path: string) => {
    clearInterval(timer);
    timer = undefined;
    root = buildTree(path);
    expanded = new Set([root.id]);
    rebuild();
    for (const handler of finishedHandlers) handler(summary()!);
  };

  return {
    listDrives: async () => DRIVES,
    pickFolder: async () => "C:\\Users\\me\\Projects",
    startupPath: async () => new URLSearchParams(location.search).get("scan"),
    startScan: async (path) => {
      if (timer) throw new Error("A scan is already running.");
      root = null;
      rows = [];
      const started = performance.now();
      timer = setInterval(() => {
        elapsedMs = performance.now() - started;
        const files = Math.floor(elapsedMs * 310);
        const progress: ProgressInfo = {
          files,
          dirs: Math.floor(files / 7),
          size: files * 310_000,
          allocated: files * 290_000,
          unreadable: Math.floor(elapsedMs / 500),
          elapsedMs,
        };
        for (const handler of progressHandlers) handler(progress);
        if (!hold && elapsedMs > 1200) finish(path);
      }, 100);
    },
    cancelScan: async () => {
      if (timer) finish("C:\\");
    },
    summary: async () => summary(),
    failures: async () => [
      { path: "C:\\System Volume Information", reason: "Access is denied. (os error 5)" },
      { path: "C:\\Windows\\System32\\config\\BFS", reason: "Access is denied. (os error 5)" },
      { path: "C:\\Recovery", reason: "Access is denied. (os error 5)" },
    ],
    rows: async (start, end): Promise<Page> => ({
      total: rows.length,
      start: Math.min(start, rows.length),
      rows: rows.slice(start, end).map(toRow),
    }),
    toggle: async (id): Promise<Toggled | null> => {
      const index = rows.findIndex((r) => r.node.id === id);
      if (index < 0) return null;
      const { node } = rows[index];
      if (expanded.has(id)) expanded.delete(id);
      else if (node.children.length > 0) expanded.add(id);
      rebuild();
      return { index, expanded: expanded.has(id), total: rows.length };
    },
    setSort: async (key, desc) => {
      sort = key;
      descending = desc;
      rebuild();
      return rows.length;
    },
    collapseAll: async () => {
      expanded = new Set(root ? [root.id] : []);
      rebuild();
      return rows.length;
    },
    item: async (id): Promise<ItemInfo> => {
      const node = must(id);
      return {
        id,
        name: node.name,
        path: pathOf(node),
        isDir: node.isDir,
        isLink: (node.flags & Flag.Link) !== 0,
        isRoot: node === root,
        size: node.size,
        allocated: node.allocated,
        files: node.files,
        dirs: node.dirs,
      };
    },
    deleteItems: async (ids, permanent) => {
      stopOperation = false;
      let done = 0;
      for (const id of ids) {
        const node = must(id);
        if (node === root) throw new Error("The scanned folder itself cannot be changed here.");
        // Pretend that it takes a moment. Only a permanent delete says how
        // far along it is, as in the real app.
        const files = node.isDir ? node.files : 1;
        const steps = files > 1 ? 14 : 2;
        for (let step = 1; step <= steps && !stopOperation; step++) {
          await pause(140);
          if (!permanent) continue;
          const progress = {
            files: Math.round((files * step) / steps),
            bytes: (node.size * step) / steps,
          };
          for (const handler of operationHandlers) handler(progress);
        }
        if (stopOperation) break;
        detach(node);
        expanded.delete(id);
        done += 1;
      }
      return { ...change(done, null), cancelled: stopOperation };
    },
    renameItem: async (id, name) => {
      const node = must(id);
      if (/[\\/:*?"<>|]/.test(name)) throw new Error("The name cannot contain that character.");
      if (node.parent!.children.some((c) => c !== node && c.name === name))
        throw new Error(`There is already an item named ${name} here.`);
      node.name = name;
      return change(1, id);
    },
    pasteItems: async (ids, dest, cut) => {
      const target = must(dest);
      const folder = isFolder(target) ? target : target.parent!;
      stopOperation = false;
      let focus: number | null = null;
      let done = 0;
      for (const id of ids) {
        const node = must(id);
        if (node === root) throw new Error("The scanned folder itself cannot be changed here.");
        if (cut && node.parent === folder) continue;
        // Pretend that it takes a moment, and say how far along it is.
        const files = node.isDir ? node.files : 1;
        for (let step = 1; step <= 8 && !stopOperation; step++) {
          await pause(120);
          const progress = { files: Math.round((files * step) / 8), bytes: (node.size * step) / 8 };
          for (const handler of operationHandlers) handler(progress);
        }
        const beside = !cut && node.parent === folder;
        const arrived = cut ? node : clone(node, null);
        if (cut) detach(node);
        arrived.name = freeName(folder, node.name, beside);
        attach(arrived, folder);
        focus ??= arrived.id;
        done += 1;
      }
      if (focus !== null) expanded.add(folder.id);
      return { ...change(done, focus), cancelled: stopOperation };
    },
    cancelOperation: async () => {
      stopOperation = true;
    },
    refreshFolder: async (id) => {
      await pause(300);
      const node = must(id);
      return change(1, isFolder(node) ? node.id : node.parent!.id);
    },
    revealItem: async () => {},
    onOperationProgress: async (handler) => {
      operationHandlers.add(handler);
      return () => operationHandlers.delete(handler);
    },
    onProgress: async (handler) => {
      progressHandlers.add(handler);
      return () => progressHandlers.delete(handler);
    },
    onFinished: async (handler) => {
      finishedHandlers.add(handler);
      return () => finishedHandlers.delete(handler);
    },
    onFailed: async () => () => {},
  };
}
