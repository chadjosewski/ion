/** The text to show for a caught error: an Error's message, a non-empty string as it is, else
 *  `fallback`, never the value's own string conversion ("[object Object]"). */
export function errorText(e: unknown, fallback: string): string {
  return e instanceof Error ? e.message : typeof e === "string" && e ? e : fallback;
}

/** The prefixes Rust's HerdError puts before a message. */
export const HERD_ERROR_PREFIXES = ["system detection failed: ", "server request failed: ", "io error: ", "tauri error: "];

/** `errorText` without a leading HerdError prefix, for a message written to be shown as it is. */
export function herdErrorDetail(e: unknown, fallback: string): string {
  const text = errorText(e, fallback);
  const prefix = HERD_ERROR_PREFIXES.find((p) => text.startsWith(p));
  return prefix ? text.slice(prefix.length) : text;
}
