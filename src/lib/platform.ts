// The few words that differ between Windows and Linux.

const windows = navigator.userAgent.includes("Windows");

/** Where deleted files go: the Recycle Bin on Windows, the Trash on Linux. */
export const BIN = windows ? "Recycle Bin" : "Trash";

/** The menu entry that shows an item in the system's file manager. */
export const SHOW_IN_FILE_MANAGER = windows ? "Show in File Explorer" : "Show in file manager";
