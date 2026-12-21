/** A byte count in the largest binary unit below it, with one decimal ("4.2 GB"). */
export function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / Math.pow(1024, i)).toFixed(1)} ${units[i]}`;
}

/** The size of things of which `unknown` have no known size: "4.9 GB", "at least 4.9 GB", or null
 *  when nothing is known to take any room. */
export function knownSize(bytes: number, unknown: number): string | null {
  if (bytes === 0) return null;
  return unknown > 0 ? `at least ${formatBytes(bytes)}` : formatBytes(bytes);
}

/** `knownSize` of the files a delete plan lists. */
export function filesSize(files: { bytes: number | null }[]): string | null {
  return knownSize(files.reduce((sum, f) => sum + (f.bytes ?? 0), 0), files.filter((f) => f.bytes === null).length);
}
