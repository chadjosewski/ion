import { api, type ControlGroup, type ControlScope, type ExtensionValues } from "../api/tauri";

function entry(values: ExtensionValues | undefined, extensionId: string): Record<string, unknown> {
  const own = values?.[extensionId];
  return typeof own === "object" && own !== null && !Array.isArray(own) ? (own as Record<string, unknown>) : {};
}

/** The value a control holds, or undefined when it is unset. */
export function controlValue(values: ExtensionValues | undefined, extensionId: string, key: string): unknown {
  return entry(values, extensionId)[key];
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
