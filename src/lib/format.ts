const UNITS = ["KB", "MB", "GB", "TB", "PB"];

/** Formats a byte count the way Windows Explorer does, with 1 KB = 1024 bytes. */
export function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  let value = n / 1024;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = value >= 100 ? 0 : 1;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

const grouped = new Intl.NumberFormat();

/** Formats a whole number with thousands separators. */
export function count(n: number): string {
  return grouped.format(n);
}

const dateTime = new Intl.DateTimeFormat(undefined, {
  dateStyle: "medium",
  timeStyle: "short",
});

/** Formats seconds since the Unix epoch in the user's locale and time zone. */
export function date(unixSeconds: number): string {
  return unixSeconds === 0 ? "" : dateTime.format(unixSeconds * 1000);
}

export function percent(p: number): string {
  if (p > 0 && p < 0.1) return "< 0.1 %";
  return `${p.toFixed(1)} %`;
}

export function duration(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds.toFixed(seconds < 10 ? 2 : 1)} s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes} min ${Math.round(seconds - minutes * 60)} s`;
}
