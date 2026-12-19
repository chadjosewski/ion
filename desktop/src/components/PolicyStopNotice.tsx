import type { JSX } from "react";
import type { PolicyStopStatus } from "../api/tauri";
import { ionErrorDetail } from "../lib/errorText";
import { useShortWindow } from "../lib/shortWindow";
import { FullText } from "./ui/FullText";

const RECORD_SENTENCE = "the policy stop record cannot be read";

/** The error without its IonError prefix, so the record's own sentence is not said twice. */
function unreadableBody(error: string): string {
  const rest = ionErrorDetail(error, "");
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
  // A short window holds each text to one line, whole on focus, and puts the buttons beside the title:
  // the section's other notes can stand over and under this one.
  const short = useShortWindow();
  if (!stop && error === null) return null;
  const applicability = refreshing ? "unknown" : stop?.applicability;
  const applies = refreshing
    ? "Checking whether this stop applies to the current auto-start configuration…"
    : applicability === "matches"
      ? "This stop applies to the current auto-start configuration. It blocks that launch until you acknowledge the stop or change its configuration."
      : applicability === "differs"
        ? "This stop does not apply to the current auto-start configuration. The record is retained and will apply again if the stopped configuration returns."
        : "ion could not determine whether this stop applies to the current auto-start configuration. Check the auto-start preset and engine paths, then refresh. The record is retained.";
  const buttons = (
    <>
      <button
        type="button"
        onClick={onAcknowledge}
        disabled={busy}
        className="mt-1 short:mt-0 px-2 py-1 text-xs bg-orange-500/10 hover:bg-orange-500/20 border border-orange-500/30 rounded disabled:opacity-50"
      >
        {busy ? "Acknowledging…" : "Acknowledge stop"}
      </button>
      {onRefresh && (
        <button
          type="button"
          onClick={onRefresh}
          disabled={busy || refreshing}
          className="mt-1 short:mt-0 ml-2 px-2 py-1 text-xs border border-orange-500/30 rounded disabled:opacity-50"
        >
          {refreshing ? "Checking…" : "Refresh status"}
        </button>
      )}
    </>
  );
  return (
    <div
      role="status"
      className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mb-2 short:mb-1.5 short:p-1.5"
    >
      <div className="flex items-center justify-between gap-3">
        <div className="font-semibold">
          {stop && applicability === "matches" ? "Auto-start stopped by policy" : "Recorded auto-start policy stop"}
        </div>
        {short && <div className="shrink-0">{buttons}</div>}
      </div>
      {/* The provider's headline, or the read error, held to two lines (one in a short window): the whole text on focus. */}
      <FullText lines={short ? 1 : 2} text={stop ? `${stop.reason.headline} (stopped ${stop.stopped_at})` : unreadableBody(error ?? "")} />
      {stop && <div>{short ? <FullText text={applies} /> : applies}</div>}
      {acknowledgeError && (
        <div role="alert" className="mt-1 short:mt-0 text-rose-400">
          <FullText lines={short ? 1 : 2} text={`Could not acknowledge the stop: ${acknowledgeError}`} />
        </div>
      )}
      {!short && buttons}
    </div>
  );
}
