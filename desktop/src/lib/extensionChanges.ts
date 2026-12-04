import type { ExtensionValues } from "../api/tauri";
import { stableKey } from "./launchPolicy";

/** The extension ids of `draft` whose values differ from `baseline`'s, each whole, for a
 *  Settings save. The save replaces each id it is sent, an explicit null included, and keeps
 *  each id it is not sent as stored, so an unchanged id is omitted: its numbers may have been
 *  rounded when Settings were read. Values are compared regardless of key order. */
export function changedExtensions(draft: ExtensionValues | undefined, baseline: ExtensionValues | undefined): ExtensionValues {
  const changed: ExtensionValues = {};
  for (const [id, value] of Object.entries(draft ?? {})) {
    if (!baseline || !Object.hasOwn(baseline, id) || stableKey(value) !== stableKey(baseline[id])) {
      changed[id] = value;
    }
  }
  return changed;
}
