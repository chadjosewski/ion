import type { ExtensionValues, Settings } from "../api/tauri";
import { conflictFact, conflictKind } from "./conflictKind";
import { stableKey } from "./launchPolicy";

/** The fields a Save writes. The engine path and the recovery choice have their own commands,
 *  and extensions go by id. */
export const SAVED_FIELDS = ["default_host", "default_port", "ctx_size", "n_gpu_layers", "threads", "extra_args", "recommended_flags", "allowed_web_pages", "metrics"] as const;
export type SavedField = (typeof SAVED_FIELDS)[number];

/** One field a save changed that also changed on disk since its copy was read. */
export interface FieldConflict {
  field: SavedField | "extension";
  extension_id?: string;
  /** The value the copy was read with; null when unknown or absent. */
  base: unknown;
  /** The value on disk now; null when absent. */
  theirs: unknown;
  /** The value the save sent. */
  yours: unknown;
}

/** A `settings_conflict`: nothing was written. `current` is the file as it stands, as served. */
export interface SettingsConflict {
  revision: string;
  current: Settings;
  base_known: boolean;
  conflicts: FieldConflict[];
}

/** A Settings save's conflict, read from its typed kind; null for any other error. */
export function settingsConflict(e: unknown): SettingsConflict | null {
  if (conflictKind(e) !== "settings_conflict") return null;
  const current = conflictFact(e, "current");
  const conflicts = conflictFact(e, "conflicts");
  const revision = conflictFact(e, "revision");
  if (!current || typeof current !== "object" || !Array.isArray(conflicts) || typeof revision !== "string") return null;
  return { revision, current: current as Settings, base_known: conflictFact(e, "base_known") === true, conflicts: conflicts as FieldConflict[] };
}

/** `values` moved onto `now`: each extension id `now` holds takes `now`'s value where `values`
 *  still has it as `since` had it. An id `now` lacks stays as `values` has it. */
export function adoptExtensions(values: ExtensionValues, since: ExtensionValues, now: ExtensionValues): ExtensionValues {
  const out = { ...values };
  for (const [id, value] of Object.entries(now)) {
    if (stableKey(values[id]) === stableKey(since[id])) out[id] = value;
  }
  return out;
}

/** `draft` moved onto `now`: each saved field and extension id still as `since` had it takes
 *  `now`'s value, and one edited since keeps the edit. The engine path, the recovery choice and
 *  the revision are `now`'s. */
export function rebase(draft: Settings, since: Settings, now: Settings): Settings {
  const out: Record<string, unknown> = { ...draft, llama_server_path: now.llama_server_path, autostart_recovery: now.autostart_recovery, revision: now.revision };
  for (const field of SAVED_FIELDS) {
    if (draft[field] === since[field]) out[field] = now[field];
  }
  if (now.extensions) out.extensions = adoptExtensions(draft.extensions ?? {}, since.extensions ?? {}, now.extensions);
  return out as unknown as Settings;
}

/** Whether `draft` changed the conflicting field from `since`. */
export function editedSince(draft: Settings, since: Settings, conflict: FieldConflict): boolean {
  if (conflict.field !== "extension") return draft[conflict.field] !== since[conflict.field];
  const id = conflict.extension_id ?? "";
  return stableKey(draft.extensions?.[id]) !== stableKey(since.extensions?.[id]);
}

/** One key per conflicting field: the field, or the extension id. */
export function conflictKey(conflict: FieldConflict): string {
  return conflict.field === "extension" ? `extension:${conflict.extension_id ?? ""}` : conflict.field;
}

/** The conflict key of a decision action's Settings patch field (`ctx_size`, `extensions/<id>/<key>`). */
export function patchConflictKey(field: string): string {
  if (!field.startsWith("extensions/")) return field;
  const rest = field.slice("extensions/".length);
  return `extension:${rest.slice(0, rest.lastIndexOf("/"))}`;
}

/** Keep theirs: `draft` with the conflicting field as `current` holds it. */
export function keepTheirs(draft: Settings, conflict: FieldConflict, current: Settings): Settings {
  if (conflict.field !== "extension") return { ...draft, [conflict.field]: current[conflict.field] };
  const id = conflict.extension_id ?? "";
  const extensions = { ...draft.extensions };
  if (current.extensions && Object.hasOwn(current.extensions, id)) extensions[id] = current.extensions[id];
  else delete extensions[id];
  return { ...draft, extensions };
}

const LABELS: Record<SavedField, string> = {
  default_host: "Host", default_port: "Port", ctx_size: "Context size", n_gpu_layers: "GPU layers", threads: "Threads",
  extra_args: "Extra arguments", recommended_flags: "Recommended flags", allowed_web_pages: "Allowed web pages",
  metrics: "Usage figures",
};

/** The conflicting field's name as the page shows it. */
export function conflictLabel(conflict: FieldConflict): string {
  return conflict.field === "extension" ? `Extension ${conflict.extension_id ?? ""}` : LABELS[conflict.field];
}

/** A conflicting value as the page shows it. */
export function conflictValue(value: unknown): string {
  if (value === null || value === undefined) return "not set";
  if (typeof value === "boolean") return value ? "on" : "off";
  if (typeof value === "string") return value === "" ? "empty" : value;
  if (typeof value === "number") return String(value);
  return stableKey(value);
}
