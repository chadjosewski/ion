import { FullText } from "./ui/FullText";

/** The engine path settings.json holds where paths.json sets another, or none.
 *  paths.json stays authoritative: nothing changes until the user chooses
 *  Use this path, which saves the Paths form with it, or confirms
 *  Forget stored path, which removes it from settings.json. */
export function UnusedEnginePathNotice({ stored, inEffect, disabled, note, short = false, onUse, confirmingForget, forgetting, forgetError,
  onForget, onConfirmForget, onCancelForget }: {
  /** The stored path, or null when there is none to adopt. */
  stored: string | null;
  /** The engine path paths.json sets; null for none (automatic discovery). */
  inEffect: string | null;
  /** Both actions follow Save paths' conditions. */
  disabled: boolean;
  /** What the last Use this path or Forget stored path did. */
  note: string | null;
  /** The window is short (`useShortWindow`): an error is held to one line. */
  short?: boolean;
  onUse: () => void;
  /** The inline confirmation for Forget stored path is showing. */
  confirmingForget: boolean;
  forgetting: boolean;
  /** Why the last forget was refused or failed. */
  forgetError: string | null;
  onForget: () => void;
  onConfirmForget: () => void;
  onCancelForget: () => void;
}) {
  if (!stored || stored === inEffect) {
    // A refusal that found nothing left to forget stays visible after the notice goes.
    if (!note && !forgetError) return null;
    return (
      <>
        {note && <div className="text-[11px] text-cyan-300 short:col-span-2" role="status">{note}</div>}
        {forgetError && <div className="text-[11px] text-rose-400 short:col-span-2" role="alert"><FullText lines={short ? 1 : 2} text={forgetError} /></div>}
      </>
    );
  }
  return (
    <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 short:col-span-2 short:p-1.5" role="status">
      {/* Two paths of any length: held to two lines, the whole sentence on focus. */}
      <FullText lines={2} className="wrap-anywhere"
        text={`The settings file holds the engine path ${stored}, which is not in use: the paths file sets ${inEffect ?? "none, so ion detects the binary"}.`}>
        The settings file holds the engine path <span className="mono">{stored}</span>, which is not in use:
        the paths file sets {inEffect
          ? <span className="mono">{inEffect}</span>
          : "none, so ion detects the binary"}.
      </FullText>
      {confirmingForget ? (
        <div className="mt-2 text-orange-300 short:mt-1">
          <FullText lines={2} className="wrap-anywhere"
            text={`Remove ${stored} from the settings file? The paths file and presets are not changed.`}>
            Remove <span className="mono">{stored}</span> from the settings file? The paths file and presets are not changed.
          </FullText>
          <div className="flex items-center gap-3 mt-2 short:mt-1">
            <button type="button" onClick={onConfirmForget} disabled={disabled}
              className="px-3 py-1.5 short:py-1 text-xs font-semibold text-zinc-950 rounded-lg bg-rose-500 hover:bg-rose-400 disabled:bg-zinc-800 disabled:text-zinc-500">
              {forgetting ? "Forgetting…" : "Confirm forget"}
            </button>
            <button type="button" onClick={onCancelForget} disabled={forgetting}
              className="text-xs text-zinc-400 hover:text-zinc-200 disabled:opacity-50">
              Cancel
            </button>
          </div>
        </div>
      ) : (
        <div className="flex flex-wrap items-center gap-3 mt-2 short:mt-1">
          <button type="button" onClick={onUse} disabled={disabled}
            className="px-3 py-1.5 short:py-1 text-xs font-semibold text-zinc-950 rounded-lg bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500">
            Use this path
          </button>
          <button type="button" onClick={onForget} disabled={disabled}
            className="px-3 py-1.5 short:py-1 text-xs font-semibold text-zinc-200 rounded-lg bg-zinc-700 hover:bg-zinc-600 disabled:bg-zinc-800 disabled:text-zinc-500">
            Forget stored path
          </button>
          <span className="text-zinc-500">Use this path saves the whole Paths form with this engine path.</span>
        </div>
      )}
      {/* A message of any length: held to two lines (one in a short window), the whole message on focus. */}
      {forgetError && <div className="mt-2 text-rose-400 short:mt-1" role="alert"><FullText lines={short ? 1 : 2} text={forgetError} /></div>}
    </div>
  );
}
