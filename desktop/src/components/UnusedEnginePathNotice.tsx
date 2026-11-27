/** The engine path settings.json holds where paths.json sets another, or none.
 *  paths.json stays authoritative: nothing changes until the user chooses
 *  Use this path, which saves paths with it. */
export function UnusedEnginePathNotice({ stored, inEffect, disabled, note, onUse }: {
  /** The stored path, or null when there is none to adopt. */
  stored: string | null;
  /** The engine path paths.json sets; null for none (automatic discovery). */
  inEffect: string | null;
  disabled: boolean;
  /** What the last Use this path saved. */
  note: string | null;
  onUse: () => void;
}) {
  if (!stored || stored === inEffect) {
    return note ? <div className="text-[11px] text-cyan-300" role="status">{note}</div> : null;
  }
  return (
    <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2" role="status">
      <div className="break-words">
        The settings file holds the engine path <span className="mono break-all">{stored}</span>, which is not in use:
        the paths file sets {inEffect
          ? <span className="mono break-all">{inEffect}</span>
          : "none, so Herd detects the binary"}.
      </div>
      <div className="flex items-center gap-3 mt-2">
        <button type="button" onClick={onUse} disabled={disabled}
          className="px-3 py-1.5 text-xs font-semibold text-zinc-950 rounded-lg bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500">
          Use this path
        </button>
        <span className="text-zinc-500">Saves paths with this engine path.</span>
      </div>
    </div>
  );
}
