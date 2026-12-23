/** The kinds of typed conflict the backend reports in an error envelope's `details.kind`. */
export type ConflictKind = "paths_busy" | "review_changed" | "settings_conflict";

const KINDS: readonly string[] = ["paths_busy", "review_changed", "settings_conflict"] satisfies ConflictKind[];

/** The `details` of an IPC error envelope, or null for anything else. */
function details(e: unknown): Record<string, unknown> | null {
  if (!e || typeof e !== "object" || !("error" in e)) return null;
  const error = e.error;
  if (!error || typeof error !== "object" || !("details" in error)) return null;
  const found = error.details;
  return found && typeof found === "object" && !Array.isArray(found) ? (found as Record<string, unknown>) : null;
}

/** The typed conflict kind of an IPC error, or null for any other error, a plain conflict included. */
export function conflictKind(e: unknown): ConflictKind | null {
  const kind = details(e)?.kind;
  return typeof kind === "string" && KINDS.includes(kind) ? (kind as ConflictKind) : null;
}

/** A fact the backend reports beside a typed conflict's kind (a sibling key of `details.kind`,
 *  such as `changed`); undefined when the error is no typed conflict or has no such fact. */
export function conflictFact(e: unknown, key: string): unknown {
  const found = details(e);
  return found && conflictKind(e) !== null ? found[key] : undefined;
}
