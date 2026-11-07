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
}

export function BindConfirmation({ host, port, action, busy, onConfirm, onCancel }: Props) {
  return (
    <div role="alert" className="bg-orange-500/10 border border-orange-500/30 text-orange-200 text-xs rounded-lg p-3 mb-4">
      <p className="font-semibold mb-1">
        {action === "start" ? "Allow network access to the model?" : "Save a preset with network access?"}
      </p>
      <p>
        {action === "start" ? "The server will listen on " : "This preset will listen on "}
        <span className="mono">{formatEndpoint(host, port)}</span>.
        Other machines may reach this endpoint where the network permits it.
        Requests require the engine API key.
      </p>
      <div className="flex gap-2 mt-3">
        <button type="button" onClick={onConfirm} disabled={busy}
          className="px-3 py-1.5 bg-orange-500 hover:bg-orange-400 disabled:opacity-50 text-zinc-950 font-semibold rounded">
          {action === "start" ? "Confirm start" : "Confirm save"}
        </button>
        <button type="button" onClick={onCancel} disabled={busy}
          className="px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-200 border border-zinc-700 rounded">
          Cancel
        </button>
      </div>
    </div>
  );
}
