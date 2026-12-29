import type { JSX } from "react";
import { conflictKey, conflictLabel, conflictValue, type FieldConflict } from "../lib/settingsEdits";
import { FullText } from "./ui/FullText";

/** The fields a Settings save changed that another window or program changed meanwhile: one row
 *  each, with the other value and this page's, and Keep theirs / Use mine. Nothing was written.
 *  A row is one line high: a value too long for it shows whole on focus. */
export function SettingsConflictNotice({ open, baseKnown, disabled, onChoose }: {
  open: FieldConflict[];
  /** False when the copy the page read is unknown: the rows then name no earlier value. */
  baseKnown: boolean;
  disabled: boolean;
  onChoose(field: FieldConflict, choice: "theirs" | "mine"): void;
}): JSX.Element {
  const button = "px-2 py-0.5 text-[11px] rounded-md border border-zinc-700 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 disabled:text-zinc-500";
  return (
    <div role="group" aria-label="Settings changed elsewhere" className="rounded-lg border border-orange-500/30 bg-zinc-900 px-3 py-2 short:py-1 space-y-1.5 text-xs">
      <p className="text-orange-300">
        {baseKnown
          ? "Another window or program changed these settings after this page read them, so nothing was saved."
          : "These settings differ from what is saved, and ion cannot tell which copy is newer, so nothing was saved."}
        {" "}Choose a value for each; ion then saves again.
      </p>
      {open.map((field) => (
        <div key={conflictKey(field)} className="flex items-center gap-x-3">
          <span className={field.field === "extension" ? "min-w-0 truncate text-zinc-300" : "shrink-0 text-zinc-300"}>{conflictLabel(field)}</span>
          <span className="flex min-w-0 gap-1 mono text-zinc-400">theirs: <FullText stop="cut" className="text-zinc-200" text={conflictValue(field.theirs)} /></span>
          <span className="flex min-w-0 gap-1 mono text-zinc-400">yours: <FullText stop="cut" className="text-sky-300" text={conflictValue(field.yours)} /></span>
          <span className="ml-auto flex shrink-0 gap-2">
            <button type="button" className={button} disabled={disabled} onClick={() => onChoose(field, "theirs")}>Keep theirs</button>
            <button type="button" className={button} disabled={disabled} onClick={() => onChoose(field, "mine")}>Use mine</button>
          </span>
        </div>
      ))}
    </div>
  );
}
