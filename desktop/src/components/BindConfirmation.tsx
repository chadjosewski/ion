import { isLoopbackHost } from "../lib/bindGuard";
import { formatEndpoint } from "../store/appStore";

export function NonLoopbackWarning({ host, isMlx = false }: { host: string; isMlx?: boolean }) {
  if (isLoopbackHost(host)) return null;
  return (
    <div role="note" className="text-[11px] text-orange-300 bg-orange-500/10 border border-orange-500/30 rounded-lg p-3">
      {isMlx
        ? "MLX can serve only on this computer. Choose a loopback host such as 127.0.0.1."
        : "This host can listen beyond this computer. Starting requires confirmation and an engine API key."}
    </div>
  );
}

interface Props {
  host: string;
  port: number;
  action: "start" | "save";
  busy: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  /** Opens where the whole text shows; without it, the text takes keyboard focus instead. */
  onDetails?: () => void;
}

/** What the confirmation asks, whole. */
export function bindText(action: "start" | "save", host: string, port: number): string {
  return `${action === "start" ? "Allow network access to the model? The server will listen on " : "Save a preset with network access? This preset will listen on "}${formatEndpoint(host, port)}. `
    + "Other machines may reach this endpoint where the network permits it. Requests require the engine API key.";
}

/** The confirmation on one line: its text cut short, with the whole text as the tooltip and, with
 *  `onDetails`, a link to where it shows whole; then Confirm and Cancel. */
export function BindConfirmation({ host, port, action, busy, onConfirm, onCancel, onDetails }: Props) {
  const text = bindText(action, host, port);
  return (
    <div role="alert" className="flex min-w-0 shrink-0 items-center gap-2 rounded-lg border border-orange-500/30 bg-orange-500/10 px-2 text-xs text-orange-200">
      {onDetails ? (
        <button type="button" onClick={onDetails} title={text} className="flex min-w-0 flex-1 items-center gap-2 text-left">
          <span className="min-w-0 truncate">{text}</span>
          <span className="shrink-0 text-[11px] underline underline-offset-2">Fit check</span>
        </button>
      ) : <span tabIndex={0} title={text} className="min-w-0 flex-1 truncate">{text}</span>}
      <button type="button" onClick={onConfirm} disabled={busy}
        className="shrink-0 whitespace-nowrap px-3 bg-orange-500 hover:bg-orange-400 disabled:opacity-50 text-zinc-950 font-semibold rounded">
        {action === "start" ? "Confirm start" : "Confirm save"}
      </button>
      <button type="button" onClick={onCancel} disabled={busy}
        className="shrink-0 px-3 bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-200 border border-zinc-700 rounded">
        Cancel
      </button>
    </div>
  );
}
