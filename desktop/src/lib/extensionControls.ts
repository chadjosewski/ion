import type { ExtensionValues } from "../api/tauri";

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
