import type { JSX } from "react";
import { SectionCard } from "./SectionCard";

/** Delete all saved presets, confirmed by a second click. */
export function Reset({ pendingClearPresets, onClearPresets }: {
  pendingClearPresets: boolean;
  /** The first click asks; the second deletes. */
  onClearPresets: () => void;
}): JSX.Element {
  return (
    <SectionCard title="Reset" danger>
      <div className="flex items-center justify-between">
        <div className="text-xs text-zinc-400">Delete all saved presets</div>
        <button
          onClick={onClearPresets}
          className={`px-3 py-1.5 text-xs rounded border font-semibold ${
            pendingClearPresets
              ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
              : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
          }`}
        >
          {pendingClearPresets ? "Confirm clear" : "Clear all presets"}
        </button>
      </div>
    </SectionCard>
  );
}
