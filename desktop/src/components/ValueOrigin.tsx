import type { RecordedPreset } from "../api/tauri";

interface Props {
  field: string;
  configured: boolean;
  preset?: RecordedPreset | null;
  pending?: boolean;
  presetSelected?: boolean;
}

/** The source of an explicit value in the currently checked configuration. */
export function ValueOrigin({ field, configured, preset, pending = false, presetSelected = false }: Props) {
  if (!configured) return null;
  const source = pending
    ? "not yet checked"
    : presetSelected && !preset
      ? "unverified preset"
      : preset?.fields.includes(field)
        ? `preset “${preset.name}”`
        : "this launch";
  return <p className="mt-1 text-[11px] text-zinc-500">Override source: {source}</p>;
}
