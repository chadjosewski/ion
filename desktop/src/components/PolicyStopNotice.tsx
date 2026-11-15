import type { JSX } from "react";
import type { PolicyStopStatus } from "../api/tauri";

// The prefixes Rust's HerdError puts before a message.
const HERD_ERROR_PREFIXES = ["system detection failed: ", "server request failed: ", "io error: ", "tauri error: "];
const RECORD_SENTENCE = "the policy stop record cannot be read";

/** The error without its HerdError prefix, so the record's own sentence is not said twice. */
function unreadableBody(error: string): string {
  const prefix = HERD_ERROR_PREFIXES.find((p) => error.startsWith(p));
  const rest = prefix ? error.slice(prefix.length) : error;
  if (rest.trim().replace(/\.$/, "").toLowerCase() === RECORD_SENTENCE) {
    return "The policy stop record cannot be read.";
  }
  return `The policy stop record cannot be read: ${rest}`;
}

export function PolicyStopNotice(props: {
  stop: PolicyStopStatus | null;
  error: string | null;
  acknowledgeError?: string | null;
  refreshing?: boolean;
  busy: boolean;
  onAcknowledge: () => void;
  onRefresh?: () => void;
}): JSX.Element | null {
  const { stop, error, acknowledgeError, refreshing, busy, onAcknowledge, onRefresh } = props;
  if (!stop && error === null) return null;
  const applicability = refreshing ? "unknown" : stop?.applicability;
  return (
    <div
      role="status"
      className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mb-2"
    >
      <div className="font-semibold">
        {stop && applicability === "matches" ? "Auto-start stopped by policy" : "Recorded auto-start policy stop"}
      </div>
      <div>
        {stop
          ? `${stop.reason.headline} (stopped ${stop.stopped_at})`
          : unreadableBody(error ?? "")}
      </div>
      {stop && (
        <div>
          {refreshing
            ? "Checking whether this stop applies to the current auto-start configuration…"
            : applicability === "matches"
              ? "This stop applies to the current auto-start configuration. It blocks that launch until you acknowledge the stop or change its configuration."
              : applicability === "differs"
                ? "This stop does not apply to the current auto-start configuration. The record is retained and will apply again if the stopped configuration returns."
                : "Herd could not determine whether this stop applies to the current auto-start configuration. Check the auto-start preset and engine paths, then refresh. The record is retained."}
        </div>
      )}
      {acknowledgeError && <div role="alert" className="mt-1 text-rose-400">Could not acknowledge the stop: {acknowledgeError}</div>}
      <button
        type="button"
        onClick={onAcknowledge}
        disabled={busy}
        className="mt-1 px-2 py-1 text-xs bg-orange-500/10 hover:bg-orange-500/20 border border-orange-500/30 rounded disabled:opacity-50"
      >
        {busy ? "Acknowledging…" : "Acknowledge stop"}
      </button>
      {onRefresh && (
        <button
          type="button"
          onClick={onRefresh}
          disabled={busy || refreshing}
          className="mt-1 ml-2 px-2 py-1 text-xs border border-orange-500/30 rounded disabled:opacity-50"
        >
          {refreshing ? "Checking…" : "Refresh status"}
        </button>
      )}
    </div>
  );
}
