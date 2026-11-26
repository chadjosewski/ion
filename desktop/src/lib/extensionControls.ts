import { api, type ControlGroup, type ControlScope, type ExtensionValues } from "../api/tauri";

function entry(values: ExtensionValues | undefined, extensionId: string): Record<string, unknown> {
  const own = values?.[extensionId];
  return typeof own === "object" && own !== null && !Array.isArray(own) ? (own as Record<string, unknown>) : {};
}

/** The value a control holds, or undefined when it is unset. */
export function controlValue(values: ExtensionValues | undefined, extensionId: string, key: string): unknown {
  return entry(values, extensionId)[key];
}

/** The setup badge for `values`: the label of the chosen option of the first control flagged
 *  as the badge, in group order and then catalog order, or of its default when the value is
 *  unset. Null when no control is flagged, the flagged control is not a choice, or no option
 *  matches; a stored value no option has never shows, nor falls back to the default. */
export function badgeLabel(groups: ControlGroup[], values: ExtensionValues | undefined): string | null {
  for (const group of groups) {
    const control = group.controls.find((c) => c.badge === true);
    if (!control) continue;
    if (control.kind.type !== "choice") return null;
    const stored = controlValue(values, group.extension_id, control.key);
    const wanted = stored !== undefined && stored !== null ? stored : typeof control.default === "string" ? control.default : null;
    return control.kind.options.find((o) => o.value === wanted)?.label ?? null;
  }
  return null;
}

/** A copy of `values` with one control set; null removes the key. */
export function withControlValue(
  values: ExtensionValues | undefined,
  extensionId: string,
  key: string,
  value: unknown,
): ExtensionValues {
  const own = { ...entry(values, extensionId) };
  if (value === null) delete own[key];
  else own[key] = value;
  return { ...values, [extensionId]: own };
}

/** Why `text` cannot be saved as a number control's value, or null when it can.
 *  Blank means unset and is valid. */
export function numberError(text: string, min: number, max: number): string | null {
  if (text.trim() === "") return null;
  const n = Number(text);
  if (!Number.isFinite(n)) return "Numbers only";
  if (n < min) return `At least ${min}`;
  if (n > max) return `At most ${max}`;
  return null;
}

/** `numberError` for what a number input holds. The input reports "" for text it cannot
 *  read, such as "1.5-", and sets `badInput`: that is "Numbers only", not a blank. */
export function numberInputError(text: string, badInput: boolean, min: number, max: number): string | null {
  return badInput ? "Numbers only" : numberError(text, min, max);
}

/** The declared controls for a scope; none when they cannot be listed. */
export async function loadControls(scope: ControlScope): Promise<ControlGroup[]> {
  try {
    return await api.listControls(scope);
  } catch {
    return [];
  }
}
