import type { JSX } from "react";
import type { PolicyStop } from "../api/tauri";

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
  stop: PolicyStop | null;
  error: string | null;
  busy: boolean;
  onAcknowledge: () => void;
}): JSX.Element | null {
  const { stop, error, busy, onAcknowledge } = props;
  if (!stop && error === null) return null;
  return (
    <div
      role="status"
      className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mb-2"
    >
      <div className="font-semibold">Auto-start stopped by policy</div>
      <div>
        {stop
          ? `${stop.reason.headline} (stopped ${stop.stopped_at})`
          : unreadableBody(error ?? "")}
      </div>
      {stop && (
        <div>
          The auto-start launch exits without starting this preset until you acknowledge the stop or change the preset.
        </div>
      )}
      <button
        type="button"
        onClick={onAcknowledge}
        disabled={busy}
        className="mt-1 px-2 py-1 text-xs bg-orange-500/10 hover:bg-orange-500/20 border border-orange-500/30 rounded disabled:opacity-50"
      >
        {busy ? "Acknowledging…" : "Acknowledge stop"}
      </button>
    </div>
  );
}
