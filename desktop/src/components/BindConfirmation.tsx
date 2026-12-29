import { isLoopbackHost } from "../lib/bindGuard";
import { formatEndpoint } from "../store/appStore";

export function NonLoopbackWarning({ host, isMlx = false }: { host: string; isMlx?: boolean }) {
  if (isLoopbackHost(host)) return null;
  return (
    <div role="note" className="text-[11px] text-orange-300 bg-orange-500/10 border border-orange-500/30 rounded-lg px-3 py-2 short:py-1">
      {isMlx
        ? "MLX can serve only on this computer. Choose a loopback host such as 127.0.0.1."
        : "This host can listen beyond this computer. Starting requires confirmation and an engine API key."}
    </div>
  );
}

/** What the confirmation asks, whole. */
export function bindText(action: "start" | "save", host: string, port: number): string {
  return `${action === "start" ? "Allow network access to the model? The server will listen on " : "Save a preset with network access? This preset will listen on "}${formatEndpoint(host, port)}. `
    + "Other machines may reach this endpoint where the network permits it. Requests require the engine API key.";
}

/** Said in place of a save's confirmation when its answer came too late to ask on the row `row` it was
 *  made on: the preset `name` was not saved, why, and what to do. `asDefault`: Set as auto-start default. */
export function bindNotSavedText(name: string, host: string, port: number, row: string, asDefault = false): string {
  return `Not saved: saving "${name}" with network access (${formatEndpoint(host, port)}) needs your confirmation. `
    + `Select ${row} and ${asDefault ? "set it as the auto-start default" : "save it"} again.`;
}

/** The same for a Start of the row `row`. */
export function bindNotStartedText(host: string, port: number, row: string): string {
  return `Not started: starting ${row} with network access (${formatEndpoint(host, port)}) needs your confirmation. Select ${row} and start it again.`;
}

/** The same for a Start of the previous configuration, once it is no longer on offer. */
export function bindPreviousNotStartedText(host: string, port: number, model: string): string {
  return `Not started: starting the previous configuration (${model}) with network access (${formatEndpoint(host, port)}) needs your confirmation. Select its row and start it there.`;
}

/** The confirmation's buttons, one line high: they sit beside its text (`bindText`) in the server
 *  panel's notice slot. */
export function BindActions({ action, busy, onConfirm, onCancel }: { action: "start" | "save"; busy: boolean; onConfirm: () => void; onCancel: () => void }) {
  return (
    <>
      <button type="button" onClick={onConfirm} disabled={busy}
        className="shrink-0 whitespace-nowrap px-3 bg-orange-500 hover:bg-orange-400 disabled:opacity-50 text-zinc-950 font-semibold rounded">
        {action === "start" ? "Confirm start" : "Confirm save"}
      </button>
      <button type="button" onClick={onCancel} disabled={busy}
        className="shrink-0 px-3 bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-200 border border-zinc-700 rounded">
        Cancel
      </button>
    </>
  );
}
