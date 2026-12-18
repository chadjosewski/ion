import type { AdvancedOptions, ControlGroup, ServerConfig } from "../api/tauri";
import { ADVANCED_LABELS, generationKeys, placementKeys } from "../components/AdvancedOptionsFields";
import { PLACEMENT_LABELS } from "../components/PlacementFields";

/** The server panel's tabs that hold a configuration's fields. */
export type FieldTab = "basics" | "runtime" | "generation" | "placement" | "fit";

/** What Fit check calls the launch policy extensions' controls. */
export const CONTROLS_LABEL = "Launch policy controls";

type BasicKey = "host" | "port" | "ctx_size" | "n_gpu_layers" | "threads" | "extra_args";

/** Basics' fields, in the order the tab shows them. */
const BASIC_LABELS: readonly (readonly [BasicKey, string])[] = [
  ["host", "Host"], ["port", "Port"], ["ctx_size", "Context size"], ["n_gpu_layers", "GPU layers"], ["threads", "Threads"], ["extra_args", "Extra arguments"],
];

const ADVANCED_ORDER: readonly (readonly [keyof AdvancedOptions, string])[] = [
  ...ADVANCED_LABELS.filter(([key]) => !generationKeys.has(key)),
  ...ADVANCED_LABELS.filter(([key]) => generationKeys.has(key)),
  ...(Object.entries(PLACEMENT_LABELS) as [keyof AdvancedOptions, string][]),
];

/** A field's value as a save stores it: blank, null, empty and absent are one. */
function stored(value: unknown): string {
  if (value === undefined || value === null || (typeof value === "string" && value.trim() === "") || (Array.isArray(value) && value.length === 0)) return "";
  return JSON.stringify(value);
}

/** Launch policy values without the blank ones, so a value set and cleared again is no change. */
function extensionValues(values: ServerConfig["extensions"]): string {
  const kept: [string, [string, string][]][] = [];
  for (const id of Object.keys(values ?? {}).sort()) {
    const own = (values?.[id] ?? {}) as Record<string, unknown>;
    const set = Object.keys(own).sort().map((key) => [key, stored(own[key])] as [string, string]).filter(([, value]) => value !== "");
    if (set.length > 0) kept.push([id, set]);
  }
  return JSON.stringify(kept);
}

/** The labels of the fields `current` changes from `saved`, in the order the panel's tabs show
 *  them: Basics, Runtime, Generation, Placement, then Fit check's launch policy controls. The model
 *  and the preset a configuration names are not fields of the panel. */
export function unsavedChanges(saved: ServerConfig, current: ServerConfig): string[] {
  const changed: string[] = [];
  for (const [key, label] of BASIC_LABELS) if (stored(saved[key]) !== stored(current[key])) changed.push(label);
  for (const [key, label] of ADVANCED_ORDER) if (stored(saved.advanced?.[key]) !== stored(current.advanced?.[key])) changed.push(label);
  if (extensionValues(saved.extensions) !== extensionValues(current.extensions)) changed.push(CONTROLS_LABEL);
  return changed;
}

/** Where the field an invalid value was reported for (its `onValidity` name) sits: its tab and
 *  label. Launch policy controls are named `ext:<extension>/<key>` and sit in Fit check. */
export function fieldPlace(name: string, groups: ControlGroup[] = []): { tab: FieldTab; label: string } {
  const basic = BASIC_LABELS.find(([key]) => key === name);
  if (basic) return { tab: "basics", label: basic[1] };
  if (name.startsWith("advanced-")) {
    const key = name.slice("advanced-".length) as keyof AdvancedOptions;
    const label = ADVANCED_ORDER.find(([k]) => k === key)?.[1] ?? key;
    return { tab: placementKeys.has(key) ? "placement" : generationKeys.has(key) ? "generation" : "runtime", label };
  }
  if (name.startsWith("ext:")) {
    const [extension, key] = name.slice("ext:".length).split("/");
    const control = groups.find((g) => g.extension_id === extension)?.controls.find((c) => c.key === key);
    return { tab: "fit", label: control?.label || key || CONTROLS_LABEL };
  }
  return { tab: "basics", label: name };
}
