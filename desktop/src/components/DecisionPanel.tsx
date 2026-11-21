import type { JSX } from "react";
import type { Decision, DecisionAction, DecisionFinding, LaunchCheck, LaunchRecord, StopReason, WorkingTable } from "../api/tauri";
import { proposalText, restartDiff } from "../lib/fieldStates";
import { PROVENANCE_LABEL, showsDecision } from "../lib/launchPolicy";

const BASE = "text-xs rounded-lg p-3 mb-4";
const ROSE = "bg-rose-500/10 border border-rose-500/30 text-rose-300";
const ORANGE = "bg-orange-500/10 border border-orange-500/30 text-orange-300";
const CYAN = "bg-cyan-500/10 border border-cyan-500/30 text-cyan-300";

function Findings({ findings }: { findings: DecisionFinding[] }): JSX.Element | null {
  if (findings.length === 0) return null;
  return (
    <ul className="mt-2 space-y-1">
      {findings.map((f, i) => (
        <li key={i}>
          <span className="mono">{f.field}</span>
          {f.value !== null && ` ${f.value}`}
          {f.provenance !== null && ` (${PROVENANCE_LABEL[f.provenance]})`}
          {f.limit !== null && ` · ${f.limit}`}
          {`: ${f.text}`}
        </li>
      ))}
    </ul>
  );
}

function Tables({ tables }: { tables: WorkingTable[] }): JSX.Element | null {
  if (tables.length === 0) return null;
  return (
    <>
      {tables.map((t, i) => (
        <table key={i} className="mt-2 w-full text-left">
          <caption className="text-left font-semibold">{t.title}</caption>
          <tbody>
            {t.rows.map((r, j) => (
              <tr key={j}>
                <th scope="row" className="font-normal pr-3">{r.label}</th>
                <td className="mono">{r.value}</td>
              </tr>
            ))}
          </tbody>
        </table>
      ))}
    </>
  );
}

export function DecisionPanel(props: {
  decision: Decision;
  onAction?: (a: DecisionAction) => void;
  onRecheck?: () => void;
  busy?: boolean;
  /** What the decision is about, shown above its headline, such as a restart preview. */
  context?: string;
}): JSX.Element | null {
  const { decision, onAction, onRecheck, busy, context } = props;
  if (!showsDecision(decision)) return null;
  const refusal = decision.outcome === "refuse";
  const alert = refusal && !decision.transient;
  const tone = alert ? ROSE : refusal || decision.outcome === "admit_watched" ? ORANGE : CYAN;
  return (
    <div className={`${BASE} ${tone}`} role={alert ? "alert" : "status"}>
      {context && <div className="text-[10px] uppercase tracking-wider opacity-80 mb-1">{context}</div>}
      <div className="font-semibold">{decision.headline}</div>
      <Findings findings={decision.findings} />
      <Tables tables={decision.working} />
      {onAction && decision.actions.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-2">
          {decision.actions.map((a, i) => (
            <button key={i} type="button" className="px-3 py-1.5 text-xs rounded-lg border border-current disabled:opacity-50" disabled={busy} onClick={() => onAction(a)}>
              {a.label}
            </button>
          ))}
        </div>
      )}
      {/* Every refusal: one that is not transient may be fixed outside Herd, such as this computer's launch policy file. */}
      {refusal && onRecheck && (
        <div className="mt-2">
          <button type="button" className="px-3 py-1.5 text-xs rounded-lg border border-current disabled:opacity-50" disabled={busy} onClick={onRecheck}>
            Check again
          </button>
        </div>
      )}
    </div>
  );
}

/** The framing of everything a check shows while Herd runs a server: it is about a restart. */
export const RESTART_CONTEXT = "If you restart the server now";

/** While Herd runs a server: what a restart would start, beside what runs now. Shown only
 *  when a launch policy provider checked the launch; the running server is not touched. */
export function RestartPreview(props: { check: LaunchCheck | null; running: LaunchRecord | null | undefined }): JSX.Element | null {
  const { check, running } = props;
  const diff = restartDiff(running, check?.launch);
  if (!check || !diff) return null;
  const chosen = (check.applied ?? []).map(proposalText);
  return (
    <div className={`${BASE} ${CYAN}`} role="status">
      <div className="font-semibold">{RESTART_CONTEXT}</div>
      {diff.same ? (
        <div className="mt-1">A restart would start the same launch as the running server.</div>
      ) : (
        <ul className="mt-1 space-y-0.5 mono">
          {diff.removed.map((line, i) => <li key={`r${i}`} className="text-zinc-400">− {line}</li>)}
          {diff.added.map((line, i) => <li key={`a${i}`}>+ {line}</li>)}
        </ul>
      )}
      {chosen.length > 0 && (
        <ul className="mt-2 space-y-0.5">
          {chosen.map((text, i) => <li key={i}>{text}</li>)}
        </ul>
      )}
      <div className="mt-1 text-[10px] text-zinc-400">The running server keeps its settings until it is restarted.</div>
    </div>
  );
}

export function StopReasonPanel(props: { reason: StopReason }): JSX.Element {
  const { reason } = props;
  return (
    <div className={`${BASE} ${ORANGE}`} role="status">
      <div className="font-semibold">
        {reason.source === "herd" ? "Stopped by Herd" : "Stopped by a launch policy extension"}
      </div>
      <div>{reason.headline}</div>
      <Findings findings={reason.findings} />
      <Tables tables={reason.working} />
    </div>
  );
}
