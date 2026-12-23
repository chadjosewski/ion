import type { IonErrorCode } from "../api/tauri";

/** The user-facing message from an IPC envelope, native Error or legacy string.
 * Diagnostic details are not display text; unknown values use the caller's fallback. */
export function formatError(e: unknown, fallback: string): string {
  if (e instanceof Error) return e.message.trim() ? e.message : fallback;
  if (typeof e === "string" && e.trim()) return e;
  if (e && typeof e === "object" && !Array.isArray(e) && "error" in e) {
    const error = e.error;
    if (error && typeof error === "object" && !Array.isArray(error)
      && "code" in error && typeof error.code === "string" && error.code.trim()
      && "retryable" in error && typeof error.retryable === "boolean"
      && "message" in error && typeof error.message === "string" && error.message.trim()) {
      return error.message;
    }
  }
  return fallback;
}

/** The code of an IPC error envelope, or null for any other value. */
export function errorCode(e: unknown): IonErrorCode | null {
  if (!e || typeof e !== "object" || Array.isArray(e) || !("error" in e)) return null;
  const error = e.error;
  return error && typeof error === "object" && "code" in error && typeof error.code === "string" ? (error.code as IonErrorCode) : null;
}

/** Compatibility name for callers migrated before structured IPC errors. */
export const errorText = formatError;

/** The prefixes Rust's IonError puts before a message. */
export const ION_ERROR_PREFIXES = ["system detection failed: ", "server request failed: ", "io error: ", "tauri error: "];

/** `errorText` without a leading IonError prefix, for a message written to be shown as it is. */
export function ionErrorDetail(e: unknown, fallback: string): string {
  const text = formatError(e, fallback);
  const prefix = ION_ERROR_PREFIXES.find((p) => text.startsWith(p));
  return prefix ? text.slice(prefix.length) : text;
}
