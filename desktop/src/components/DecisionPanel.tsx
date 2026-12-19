import type { JSX } from "react";
import type { Decision, DecisionAction, DecisionFinding, LaunchCheck, LaunchRecord, StopReason, WorkingTable } from "../api/tauri";
import { proposalText, restartDiff } from "../lib/fieldStates";
import { PROVENANCE_LABEL, showsDecision } from "../lib/launchPolicy";
import { useShortWindow } from "../lib/shortWindow";
import { FullText } from "./ui/FullText";
import { Paged } from "./ui/Paged";

const BASE = "text-xs rounded-lg p-3 short:p-2";
const ROSE = "bg-rose-500/10 border border-rose-500/30 text-rose-300";
const ORANGE = "bg-orange-500/10 border border-orange-500/30 text-orange-300";
const CYAN = "bg-cyan-500/10 border border-cyan-500/30 text-cyan-300";
const PANEL_BUTTON = "max-w-full truncate px-3 py-1 text-xs rounded-lg border border-current disabled:opacity-50";

/** How many findings, table rows and actions a panel shows at a time. A launch policy decides how
 *  many there are, so past these a picker pages them: a panel has a greatest height, less in a short window. */
const SHOWN = { findings: 2, rows: 4, actions: 2 };
const SHOWN_SHORT = { findings: 1, rows: 3, actions: 1 };
const useShown = () => (useShortWindow() ? SHOWN_SHORT : SHOWN);

function findingText(f: DecisionFinding): string {
  return `${f.field}${f.value !== null ? ` ${f.value}` : ""}${f.provenance !== null ? ` (${PROVENANCE_LABEL[f.provenance]})` : ""}: ${f.text}`;
}

/** Two findings at a time (one in a short window), each on up to two lines with its whole text on focus. */
function Findings({ findings }: { findings: DecisionFinding[] }): JSX.Element | null {
  const shown = useShown();
  return (
    <Paged items={findings} size={shown.findings} noun="Finding" className="mt-2 short:mt-1">
      {(page) => (
        <ul className="space-y-1">
          {page.map((f, i) => (
            <li key={i}>
              <FullText lines={2} text={findingText(f)}>
                <span className="mono">{f.field}</span>
                {f.value !== null && ` ${f.value}`}
                {f.provenance !== null && ` (${PROVENANCE_LABEL[f.provenance]})`}
                {`: ${f.text}`}
              </FullText>
            </li>
          ))}
        </ul>
      )}
    </Paged>
  );
}

/** One table at a time, four rows at a time (three in a short window); each cell is one line with its whole text on focus. */
function Tables({ tables }: { tables: WorkingTable[] }): JSX.Element | null {
  const { rows } = useShown();
  const parts = tables.flatMap((t) => {
    const count = Math.max(1, Math.ceil(t.rows.length / rows));
    return Array.from({ length: count }, (_, i) => ({ title: t.title, rows: t.rows.slice(i * rows, (i + 1) * rows), part: i + 1, count }));
  });
  return (
    <Paged items={parts} noun="Table" name={(t) => (t.count > 1 ? `${t.title} (${t.part} of ${t.count})` : t.title)} className="mt-2 short:mt-1">
      {([t]) => (
        <table className="w-full table-fixed text-left">
          {/* No width of its own (w-0), so a long title cannot widen the table; it fills the caption (min-w-full). */}
          <caption className="text-left font-semibold"><div className="w-0 min-w-full"><FullText stop="cut" text={t.title} /></div></caption>
          <tbody>
            {t.rows.map((r, j) => (
              <tr key={j}>
                <th scope="row" className="w-1/2 pr-3 font-normal"><FullText stop="cut" text={r.label} /></th>
                <td className="mono"><FullText stop="cut" text={r.value} /></td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Paged>
  );
}

/** A decision in a box with a greatest height: its headline and each finding on up to two lines,
 *  its findings, table rows and actions paged. A text cut short shows whole on focus. */
export function DecisionPanel(props: {
  decision: Decision;
  onAction?: (a: DecisionAction) => void;
  onRecheck?: () => void;
  busy?: boolean;
  /** What the decision is about, shown above its headline, such as a restart preview. */
  context?: string;
}): JSX.Element | null {
  const { decision, onAction, onRecheck, busy, context } = props;
  const shown = useShown();
  if (!showsDecision(decision)) return null;
  const refusal = decision.outcome === "refuse";
  const alert = refusal && !decision.transient;
  const tone = alert ? ROSE : refusal || decision.outcome === "admit_watched" ? ORANGE : CYAN;
  return (
    <div data-decision-panel className={`${BASE} ${tone}`} role={alert ? "alert" : "status"}>
      {context && <div className="truncate text-[10px] uppercase tracking-wider opacity-80 mb-1" title={context}>{context}</div>}
      <FullText lines={2} className="font-semibold" text={decision.headline} />
      <Findings findings={decision.findings} />
      <Tables tables={decision.working} />
      {onAction && (
        <Paged items={decision.actions} size={shown.actions} noun="Action" className="mt-2 short:mt-1">
          {(page) => (
            <div className="flex flex-wrap gap-2">
              {page.map((a, i) => (
                <button key={i} type="button" title={a.label} className={PANEL_BUTTON} disabled={busy} onClick={() => onAction(a)}>
                  {a.label}
                </button>
              ))}
            </div>
          )}
        </Paged>
      )}
      {/* Every refusal: one that is not transient may be fixed outside ion, such as this computer's launch policy file. */}
      {refusal && onRecheck && (
        <div className="mt-2 short:mt-1">
          <button type="button" className={PANEL_BUTTON} disabled={busy} onClick={onRecheck}>
            Check again
          </button>
        </div>
      )}
    </div>
  );
}

/** The framing of everything a check shows while ion runs a server: it is about a restart. */
export const RESTART_CONTEXT = "If you restart the server now";

/** While ion runs a server: what a restart would start, beside what runs now. Shown only
 *  when a launch policy provider checked the launch; the running server is not touched. */
export function RestartPreview(props: { check: LaunchCheck | null; running: LaunchRecord | null | undefined }): JSX.Element | null {
  const { check, running } = props;
  const diff = restartDiff(running, check?.launch);
  if (!check || !diff) return null;
  const chosen = (check.applied ?? []).map(proposalText);
  const lines = [...diff.removed.map((line) => ({ text: `− ${line}`, tone: "text-zinc-400" })), ...diff.added.map((line) => ({ text: `+ ${line}`, tone: "" }))];
  return (
    <div data-decision-panel className={`${BASE} ${CYAN}`} role="status">
      <div className="font-semibold">{RESTART_CONTEXT}</div>
      {diff.same ? (
        <div className="mt-1">A restart would start the same launch as the running server.</div>
      ) : (
        <Paged items={lines} size={4} noun="Line" className="mt-1">
          {(page) => (
            <ul className="space-y-0.5 mono">
              {page.map((line, i) => <li key={i} className={line.tone}><FullText stop="cut" text={line.text} /></li>)}
            </ul>
          )}
        </Paged>
      )}
      <Paged items={chosen} size={2} noun="Chosen value" className="mt-2 short:mt-1">
        {(page) => (
          <ul className="space-y-0.5">
            {page.map((text, i) => <li key={i}><FullText stop="cut" text={text} /></li>)}
          </ul>
        )}
      </Paged>
      <div className="mt-1 truncate text-[10px] text-zinc-400">The running server keeps its settings until it is restarted.</div>
    </div>
  );
}

/** Why a launch policy stopped the server, in a box with a greatest height, as DecisionPanel. */
export function StopReasonPanel(props: { reason: StopReason }): JSX.Element {
  const { reason } = props;
  return (
    <div data-decision-panel className={`${BASE} ${ORANGE}`} role="status">
      <div className="font-semibold">{stopSource(reason)}</div>
      <FullText lines={2} text={reason.headline} />
      <Findings findings={reason.findings} />
      <Tables tables={reason.working} />
    </div>
  );
}

/** Who stopped the server: ion's own launch policy, or an extension's. */
export function stopSource(reason: StopReason): string {
  return reason.source === "ion" ? "Stopped by ion" : "Stopped by a launch policy extension";
}
