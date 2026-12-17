import { useEffect, useRef, useState, type JSX, type ReactNode } from "react";
import {
  api,
  events,
  type ControlGroup,
  type CopyKeyStatus,
  type Decision,
  type DecisionAction,
  type LaunchCheck,
  type ServerConfig,
  type ServerPhase,
  type SignInServer,
} from "../../api/tauri";
import { BindConfirmation, NonLoopbackWarning } from "../BindConfirmation";
import { DecisionPanel, RESTART_CONTEXT, RestartPreview, StopReasonPanel } from "../DecisionPanel";
import { ExtensionControlsView } from "../ExtensionControls";
import { IonDefaultsNotice, useLaunchPolicyFeatures } from "../IonDefaults";
import { IntField, PORT, useInvalidFields } from "../IntField";
import { AdvancedOptionsFields } from "../AdvancedOptionsFields";
import { ValueOrigin } from "../ValueOrigin";
import { LlamaOptionsFields } from "../LlamaOptionsFields";
import { MlxAccessNotice, MlxChatConnection } from "../MlxChatConnection";
import { MlxOptionsFields } from "../MlxOptionsFields";
import { OpenChatButton } from "../OpenChatButton";
import { ServingDiagnostics } from "../ServingDiagnostics";
import { isBindConfirmation, isLoopbackHost } from "../../lib/bindGuard";
import type { CheckQueue } from "../../lib/checkQueue";
import { errorText } from "../../lib/errorText";
import { changedExtensions } from "../../lib/extensionChanges";
import { badgeLabel, loadControls } from "../../lib/extensionControls";
import { blankFieldsNote, proposalHints, proposalText } from "../../lib/fieldStates";
import { switchTarget, type TopCard } from "../../lib/homeModel";
import { CHECK_DELAY_MS, checkKey } from "../../lib/launchCheck";
import { applyAction, applyPatches, fieldMarks, isRefused, optionsGate, stableKey, unplacedFindings } from "../../lib/launchPolicy";
import { launchPreset, startPreviousConfig, type PresetLaunchOutcome } from "../../lib/presetLaunch";
import { launchContext, rowState, startEnabled, type CheckAnswer, type RowView } from "../../lib/rowState";
import { formatEndpoint, NO_START_OUTCOME, serverDisplay, useAppStore, type StartOutcome, type StartRefusal } from "../../store/appStore";
import { MeasurePanel } from "./MeasurePanel";
import { RecheckSlot } from "./RecheckSlot";
import { RequestObservations } from "./RequestObservations";
import { exitView, StartProgress, startStage } from "./StartProgress";

/** The server the top card shows as running, on the Running card or above a switch candidate. */
export interface RunningServer {
  owner: "managed" | "sign_in" | "autostart" | "external";
  model: string;
  endpoint: string;
  /** From the running server's launch record; null when the desktop can read none. */
  context: number | null;
  engine: "mlx" | "llamacpp";
  /** What the last Copy API key did. */
  keyStatus: CopyKeyStatus | null;
  /** Ion's own server's phase; null for a server Ion's slot does not hold, which is running. */
  phase: ServerPhase | null;
}

export interface TopCardViewProps {
  card: TopCard;
  view: RowView;
  decision: LaunchCheck | null;
  canStart: boolean;
  format: "GGUF" | "MLX";
  badge: string | null;
  options: ReactNode;
  optionsOpen: boolean;
  running: RunningServer | null;
  switchCheck: { headline: string } | null;
  stopping: string | null;
  previous: ServerConfig | null;
  /** The decision of the last try to start the previous configuration again, shown beside the offer. */
  previousDecision?: Decision | null;
  /** The refusal of the last Start or switch on this configuration, kept until the user acts. */
  lastStartRefusal?: Decision | null;
  onStart(): void;
  onStop(): void;
  onRecheck(): void;
  onAction(action: DecisionAction): void;
  onStartPrevious(): void;
  onSaveSetup(name: string): void;
  onCopyKey(): void;
  onClearSelection(): void;
  /** Opens the Measure panel (the container renders it below the check line). */
  onMeasure?(): void;
  /** Whether Save setup and Save Preset may run (no invalid field, no refusal that blocks a save). */
  canSave?: boolean;
  /** A start, stop or save is under way: Stop, actions and saves wait. */
  busy?: boolean;
  /** The framing of a refusal shown below the check line, as for a refused switch preview. */
  context?: string;
  /** Shown inside the card below its check: progress, errors, confirmations, panels. */
  children?: ReactNode;
}

const KEY_TEXT: Record<CopyKeyStatus["status"], string> = {
  copied: "Key copied. Paste it into the chat page's key prompt.",
  own_key: "This launch passes its own API key option.",
  no_key: "Ion has no engine key file yet.",
};

const OWNER_TEXT: Record<RunningServer["owner"], string> = {
  managed: "Started by Ion",
  sign_in: "Started by Ion's sign-in task",
  autostart: "Started at sign-in by Ion's auto-start job",
  external: "A server Ion does not manage. Ion cannot stop it: stop it where it was started, or choose another port.",
};

const STOP_BUTTON =
  "px-3 py-1.5 text-xs bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 text-rose-400 rounded-lg border border-rose-500/30 font-semibold";
const SECONDARY_BUTTON =
  "px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-300 rounded-lg border border-zinc-700";
const LINK_BUTTON = "text-xs text-sky-400 hover:text-sky-300 disabled:opacity-50";

/** A token count as the card shows it: 32,768. */
function tokens(n: number): string {
  return n.toLocaleString("en-US");
}

/** HH:MM:SS in 24-hour local time. */
function clockTime(ts: number): string {
  const d = new Date(ts);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

/** The last part of a model path, on either separator. */
export function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

/** The saved setup a row stands for, or null for a model row. */
function setupId(rowId: string): string | null {
  return rowId.startsWith("setup:") ? rowId.slice("setup:".length) : null;
}

/** While an Options edit has not yet reached the queue (`editPending`), the card is Checking and
 *  Start is disabled, so the answer for the previous configuration never enables Start. */
export function cardGate(view: RowView, canStart: boolean, editPending: boolean): { view: RowView; canStart: boolean } {
  if (!editPending) return { view, canStart };
  return { view: { ...view, kind: "checking", text: "", context: null, rechecking: false, checkedAt: null }, canStart: false };
}

/** A transient refusal of a Start, a switch or a save for the configuration `key`, shown as the
 *  card's own check state until an answer for "top" checked after it (whose `checkedAt` differs
 *  from `after`) arrives. `expired`: it ends a switch whose retries used up their 30 s window;
 *  any other transient refusal is younger than 30 s, so it reads Checking. */
export interface GiveUp {
  key: string;
  headline: string;
  checkingFiles: boolean;
  after: number | null;
  expired: boolean;
}

export function giveUpOf(decision: Decision, after: number | null, key = "", expired = false): GiveUp {
  return { key, headline: decision.headline, checkingFiles: decision.findings.some((f) => f.limit === "checking_files"), after, expired };
}

/** Whether a give-up still shows: for the configuration it was made on, until a newer answer
 *  arrives. An answer that has gone (a switch target appeared or went, so the queue's answers were
 *  dropped) is no newer answer. */
export function giveUpApplies(giveUp: GiveUp | null, key: string, answer: CheckAnswer | null): boolean {
  return giveUp !== null && giveUp.key === key && (answer === null || answer.checkedAt === giveUp.after);
}

/** While a give-up shows: Can't check with its headline when it ends a switch's window and carries
 *  no `checking_files`, else Checking with it; Start waits for the next answer. */
export function withGiveUp(view: RowView, canStart: boolean, giveUp: GiveUp | null): { view: RowView; canStart: boolean } {
  if (giveUp === null) return { view, canStart };
  const kind = giveUp.expired && !giveUp.checkingFiles ? "cant_check" : "checking";
  return { view: { ...view, kind, text: giveUp.headline, rechecking: false, checkedAt: null }, canStart: false };
}

/** Whether a Start's refusal is still the newest answer for the card's configuration `key`: no
 *  answer for "top" checked after it has arrived. A save's refusal is never the card's state. */
export function refusalApplies(refusal: StartRefusal | null, key: string, answer: CheckAnswer | null): boolean {
  return refusal !== null && refusal.fromStart && refusal.key === key && (answer === null || answer.checkedAt === refusal.after);
}

/** While a Start's refusal is the newest answer, the card shows that refusal's state, not the kept
 *  answer that enabled the click, and Start is disabled. */
export function withStartRefusal(
  view: RowView,
  canStart: boolean,
  refusal: StartRefusal | null,
  opts: { checksLaunches: boolean; revision: string; now: number },
): { view: RowView; canStart: boolean } {
  if (refusal === null) return { view, canStart };
  const answer: CheckAnswer = { check: { ...refusal.decision, applied: [] }, error: null, revision: opts.revision, transientSince: null, checkedAt: refusal.at };
  return { view: rowState(answer, { ...opts, pending: view.pending }), canStart: false };
}

/** What a decision is about when it is the last try to start the previous configuration again. */
export const PREVIOUS_CONTEXT = "Starting the previous configuration";

/** The neutral heading above a Start's or a switch's refusal the card keeps until the user acts. */
export const LAST_START_REFUSED = "The last start was refused";

/** The lines under an admitted answer's check line: each applied proposal, with its reason, and each
 *  finding no Options field shows. Only while the card shows that answer as Fits or Tight, and not
 *  the Tight text it already shows. */
export function admittedNotes(view: RowView, decision: LaunchCheck | null, switchCheck: { headline: string } | null): string[] {
  if (decision === null || decision.outcome === "refuse" || switchCheck !== null) return [];
  if (view.kind !== "fits" && view.kind !== "tight") return [];
  const tightShown = view.kind === "tight" ? decision.findings.find((f) => f.limit === "reduced_context") : undefined;
  const findings = unplacedFindings(decision).filter((f) => f !== tightShown && f.text !== "").map((f) => f.text);
  return [...(decision.applied ?? []).map(proposalText), ...findings];
}

function CheckState({ view, switchCheck, ifSwitch, refusalShown }: { view: RowView; switchCheck: { headline: string } | null; ifSwitch: boolean; refusalShown: boolean }) {
  const suffix = ifSwitch ? " if you switch" : "";
  const context = view.context !== null ? ` · context ${tokens(view.context)}` : "";
  if (switchCheck || view.kind === "checking" || view.kind === "cant_check") {
    const checking = switchCheck !== null || view.kind === "checking";
    const message = checking ? (switchCheck?.headline ?? view.text) || "checking fit…" : `Couldn't check: ${view.text}`;
    return (
      <span tabIndex={0} title={message} className="min-w-0 overflow-x-auto whitespace-nowrap text-orange-300">
        {checking && <span className="mr-1.5 inline-flex align-middle"><Spinner /></span>}{message}
      </span>
    );
  }
  switch (view.kind) {
    case "fits":
      return <span className="text-cyan-300">{`✓ Fits${context}${suffix}`}</span>;
    case "tight":
      return <span className="text-cyan-300">{`◐ Tight${context}${suffix}`}</span>;
    case "doesnt_fit":
      return <span className="text-rose-300">{refusalShown || !view.text ? "✕ Doesn't fit" : `✕ Doesn't fit: ${view.text}`}</span>;
    case "not_measured":
      return <span className="text-zinc-300">○ Not measured yet</span>;
    case "setup":
      return <span className="text-rose-300">{`Setup problem: ${view.text}`}</span>;
    case "no_info":
      return null;
  }
}

function Spinner() {
  return <span aria-hidden className="w-2 h-2 rounded-full bg-orange-400 animate-pulse" />;
}

/** Save setup (when the card holds a saved setup) and Save Preset, with its name field. */
function SaveSetup({ setupName, canSave, onSaveSetup }: { setupName: string | null; canSave: boolean; onSaveSetup(name: string): void }) {
  const [name, setName] = useState<string | null>(null);
  if (name === null) {
    return (
      <div className="flex flex-wrap gap-2">
        {setupName !== null && (
          <button type="button" onClick={() => onSaveSetup(setupName)} disabled={!canSave} className={SECONDARY_BUTTON}>
            Save setup
          </button>
        )}
        <button type="button" onClick={() => setName("")} disabled={!canSave} className={SECONDARY_BUTTON}>
          Save Preset
        </button>
      </div>
    );
  }
  return (
    <div className="flex gap-2">
      <input type="text" aria-label="Preset name" placeholder="Preset name" value={name} onChange={(e) => setName(e.target.value)} autoFocus
        className="flex-1 bg-zinc-900 border border-zinc-800 rounded px-3 py-1.5 text-xs" />
      <button type="button" disabled={!canSave || name.trim() === ""}
        onClick={() => { onSaveSetup(name.trim()); setName(null); }}
        className="px-3 py-1.5 text-xs bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded">
        Save
      </button>
      <button type="button" onClick={() => setName(null)} className={SECONDARY_BUTTON}>Cancel</button>
    </div>
  );
}

/** The chat controls of a running server: Open chat and Copy API key on llama.cpp, the chat
 *  client connection on MLX. */
function ChatControls({ running, onCopyKey, busy }: { running: RunningServer; onCopyKey(): void; busy: boolean }) {
  if (running.engine === "mlx") return <MlxChatConnection />;
  const copies = running.owner !== "external";
  return (
    <div className="space-y-1">
      <div className="flex flex-wrap items-start gap-2">
        <OpenChatButton endpoint={running.endpoint} engine={running.engine}
          className="px-3 py-1.5 text-xs bg-cyan-500 hover:bg-cyan-400 text-zinc-950 font-semibold rounded-lg" />
        {copies && <button type="button" onClick={onCopyKey} disabled={busy} className={SECONDARY_BUTTON}>Copy API key</button>}
      </div>
      {copies && running.keyStatus && <p role="status" className="text-[11px] text-zinc-400">{KEY_TEXT[running.keyStatus.status]}</p>}
    </div>
  );
}

/** Home's top card, pure: the configuration Start will launch, or the running server. */
/** The owner-fixed confirmation of a new auto-start default, and on its own line, in orange,
 *  why an installed auto-start still launches the previous default. */
export function DefaultSavedNote({ note }: { note: string | null }): JSX.Element {
  return (
    <div role="status" className="space-y-1">
      <p className="text-xs text-zinc-400">Auto-Start Default Saved</p>
      {note && <p className="text-xs text-orange-400">{note}</p>}
    </div>
  );
}

export function TopCardView(props: TopCardViewProps): JSX.Element {
  const { card, view, decision, canStart, format, badge, options, optionsOpen, running, switchCheck, stopping, previous,
    previousDecision = null, lastStartRefusal = null, onStart, onStop, onRecheck, onAction, onStartPrevious, onSaveSetup, onCopyKey, onClearSelection, onMeasure,
    canSave = true, busy = false, context, children } = props;

  if (card.kind === "empty") {
    return (
      <section className="rounded-xl border border-zinc-800 bg-zinc-800/40 p-4 text-xs text-zinc-400">
        No model to start yet. Download one below, or check the models folder in{" "}
        <button type="button" onClick={() => useAppStore.getState().setPage("settings")} className="text-sky-400 hover:text-sky-300 underline underline-offset-2">Settings</button>.
        {children}
      </section>
    );
  }

  if (card.kind === "running") {
    const owner = running?.owner ?? card.owner;
    // Ion's own server is Running only once it is ready; while it loads or stops, the header says so
    // and Open chat waits.
    const phase = running?.phase ?? "ready";
    return (
      <section aria-label="Running server" className="rounded-xl border border-cyan-800/40 bg-gradient-to-br from-cyan-900/20 to-zinc-900 p-4 space-y-3">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            {phase === "starting" || phase === "stopping" ? (
              <div className="flex items-center gap-2 text-[10px] uppercase tracking-wider text-orange-400 font-semibold">
                <Spinner />{phase === "starting" ? "Starting" : "Stopping"}
              </div>
            ) : (
              <div className="flex items-center gap-2 text-[10px] uppercase tracking-wider text-cyan-400 font-semibold">
                <span className="pulse-dot" />Running
              </div>
            )}
            <div className="flex items-center gap-2 mt-0.5">
              <span className="text-sm font-semibold truncate">{running?.model ?? ""}</span>
              <span className="px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-400">{format}</span>
            </div>
            {running && (
              <div className="text-[11px] text-zinc-400 mt-0.5 mono">
                {running.context !== null ? `${running.endpoint} · context ${tokens(running.context)}` : running.endpoint}
              </div>
            )}
            <div className="text-[11px] text-zinc-500 mt-0.5">{OWNER_TEXT[owner]}</div>
          </div>
          {owner !== "external" && (
            <button type="button" onClick={onStop} disabled={busy} className={STOP_BUTTON}>Stop</button>
          )}
        </div>
        {running && phase === "ready" && <ChatControls running={running} onCopyKey={onCopyKey} busy={busy} />}
        {children}
      </section>
    );
  }

  const ifSwitch = running?.owner === "managed" || running?.owner === "sign_in";
  const refusalShown = decision?.outcome === "refuse" && !decision.transient && view.kind !== "setup" && view.kind !== "not_measured";
  const startLabel = stopping ? "Switching…" : switchCheck || view.kind === "checking" ? "Checking…" : "Start server";
  const startDisabled = !canStart || stopping !== null || switchCheck !== null || busy;
  const showsRecheck = switchCheck === null && (view.pending || (view.kind !== "checking" && view.kind !== "no_info"));
  const recheckLabel = view.pending ? "Checking again…" : view.kind === "cant_check" ? "Try again" : "Check again";
  const notes = admittedNotes(view, decision, switchCheck);
  const optionsSummary = format === "MLX" ? "Options (extra arguments, host and port)" : "Options (context, GPU layers, threads, extra arguments, host and port)";

  return (
    <section aria-label="Top card" className="rounded-xl border border-zinc-800 bg-zinc-800/40 p-4 space-y-3">
      {running && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-cyan-800/40 bg-cyan-500/5 px-3 py-2 text-xs">
          <span className="text-cyan-300 min-w-0 truncate">{`Running: ${running.model} · ${running.endpoint}`}</span>
          <div className="flex items-center gap-3">
            <button type="button" onClick={onClearSelection} className={LINK_BUTTON}>Back to the running server</button>
            {running.owner !== "external" && (
              <button type="button" onClick={onStop} disabled={busy || stopping !== null} className={STOP_BUTTON}>Stop</button>
            )}
          </div>
        </div>
      )}
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0">
          <div className="text-[10px] uppercase tracking-wider text-zinc-500">{card.label}</div>
          <div className="flex items-center gap-2 mt-0.5">
            <span className="text-sm font-semibold truncate" title={card.config.model_path}>{fileName(card.config.model_path)}</span>
            <span className="px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-400">{format}</span>
          </div>
          {(card.setupName !== null || badge !== null) && (
            <div className="text-xs text-zinc-300 mt-0.5">
              {card.setupName}
              {badge !== null && <span data-badge className="ml-2 px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-300">{badge}</span>}
            </div>
          )}
        </div>
        <div className="shrink-0">
          {view.kind === "not_measured" && switchCheck === null && stopping === null ? (
            <button type="button" onClick={() => onMeasure?.()} className="px-4 py-2 text-sm bg-sky-500 hover:bg-sky-400 text-zinc-950 rounded-lg font-semibold">
              Measure this model
            </button>
          ) : (
            <button type="button" onClick={onStart} disabled={startDisabled}
              className="px-4 py-2 text-sm bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 rounded-lg font-semibold">{startLabel}</button>
          )}
        </div>
      </div>
      <div className={`flex gap-x-3 gap-y-1 text-xs ${switchCheck || view.kind === "cant_check" || view.kind === "checking" ? "items-start" : "flex-wrap items-center"}`}>
        <CheckState view={view} switchCheck={switchCheck} ifSwitch={ifSwitch} refusalShown={refusalShown || lastStartRefusal !== null} />
        {showsRecheck && (
          <button type="button" onClick={onRecheck} disabled={view.pending} className={`${LINK_BUTTON} shrink-0 whitespace-nowrap`}>{recheckLabel}</button>
        )}
        <RecheckSlot on={view.rechecking && view.kind !== "checking" && switchCheck === null} live />
        {view.checkedAt !== null && view.kind !== "checking" && switchCheck === null && (
          <span className="shrink-0 whitespace-nowrap text-[10px] text-zinc-500">{`Checked ${clockTime(view.checkedAt)}`}</span>
        )}
      </div>
      {view.kind === "tight" && view.text && switchCheck === null && <p className="text-xs text-zinc-400">{view.text}</p>}
      {notes.length > 0 && (
        <ul data-admitted className="space-y-0.5 text-xs text-zinc-400">
          {notes.map((text, i) => <li key={i}>{text}</li>)}
        </ul>
      )}
      {refusalShown && decision && <DecisionPanel decision={decision} onAction={onAction} busy={busy} context={context} />}
      {lastStartRefusal && (
        <div>
          <div className="text-[10px] uppercase tracking-wider text-zinc-400 mb-1">{LAST_START_REFUSED}</div>
          <DecisionPanel decision={lastStartRefusal} onAction={refusalShown ? undefined : onAction} busy={busy} />
        </div>
      )}
      {stopping && <p role="status" className="text-xs text-orange-300">{stopping}</p>}
      {previous && (
        <div className="space-y-2">
          {previousDecision && <DecisionPanel decision={previousDecision} context={PREVIOUS_CONTEXT} />}
          <button type="button" onClick={onStartPrevious} disabled={busy} className={SECONDARY_BUTTON}>Start the previous configuration</button>
        </div>
      )}
      {children}
      <details open={optionsOpen} className="border-t border-zinc-800/60 pt-3">
        <summary className="cursor-pointer text-xs text-zinc-400 hover:text-zinc-300">{optionsSummary}</summary>
        <div className="pt-3">{options}</div>
      </details>
      <SaveSetup setupName={setupId(card.rowId) !== null ? card.setupName : null} canSave={canSave && !busy} onSaveSetup={onSaveSetup} />
    </section>
  );
}

/** How often the card's view is computed again without a queue change, so a transient answer
 *  turns into Can't check on time. */
const VIEW_TICK_MS = 5000;

const NO_VIEW: RowView = { kind: "no_info", text: "", context: null, rechecking: false, pending: false, checkedAt: null };

type Confirmation = { action: "start" | "save" | "previous"; config: ServerConfig; name: string | null; revision: number };

async function clearLogBeforeLaunch(): Promise<void> {
  try {
    await api.clearServerLog();
  } catch {
    // Log lines are scoped by server generation and sequence. A failed clear can leave old
    // history visible, and the new launch still records its own lines.
  }
}

/** The top card with its state: Start (a switch while a server Home
 *  can switch from runs), the bind confirmation, refusals, the restart preview, Save setup and
 *  Save Preset. The card's check is the queue's `"top"` entry. An Options edit is passed to
 *  `onConfigChange` once no edit follows for `CHECK_DELAY_MS`; Home updates the queue's `"top"`
 *  entry there, before it renders the edited configuration back as `card.config`, and until it
 *  does the card shows Checking. `onSaved` means the preset store changed (a save, or a start
 *  that recorded the last used): Home reloads it. */
export function TopCardContainer(props: {
  card: TopCard;
  queue: CheckQueue;
  signIn: SignInServer | null;
  signInConfig: ServerConfig | null;
  onConfigChange(config: ServerConfig): void;
  onSaved(): void;
  onClearSelection(): void;
  onServersChanged(): void;
  /** Opens Options, as a setup row's Edit does. */
  optionsOpen?: boolean;
  /** The launch-scope controls, when the caller has listed them already; else the card lists them. */
  groups?: ControlGroup[];
}): JSX.Element {
  const { card, queue, signIn, signInConfig, onConfigChange, onSaved, onClearSelection, onServersChanged, optionsOpen = false, groups: givenGroups } = props;
  const server = useAppStore((s) => s.server);
  const status = useAppStore((s) => s.serverStatus);
  const platform = useAppStore((s) => s.platform);
  const models = useAppStore((s) => s.models);
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  const serverBusy = useAppStore((s) => s.serverBusy);
  const setServerBusy = useAppStore((s) => s.setServerBusy);
  const bumpSettingsRevision = useAppStore((s) => s.bumpSettingsRevision);
  const clearServerStatus = useAppStore((s) => s.clearServerStatus);
  const features = useLaunchPolicyFeatures();
  const checksLaunches = features?.checks_launches === true;
  const engine = platform?.engine === "mlx" ? "mlx" : "llamacpp";

  // The queue's answers, read again on each of its changes and every few seconds.
  const [, setTick] = useState(0);
  useEffect(() => queue.subscribe(() => setTick((n) => n + 1)), [queue]);
  useEffect(() => {
    const id = setInterval(() => setTick((n) => n + 1), VIEW_TICK_MS);
    return () => clearInterval(id);
  }, []);

  const [ownGroups, setOwnGroups] = useState<ControlGroup[]>([]);
  const listsGroups = givenGroups === undefined;
  useEffect(() => {
    if (!listsGroups) return;
    let current = true;
    loadControls("launch").then((next) => { if (current) setOwnGroups(next); });
    return () => { current = false; };
  }, [listsGroups]);
  const groups = givenGroups ?? ownGroups;

  // An Options edit applies while the card shows the row it was made on, and the configuration it
  // was made from or the one last passed to onConfigChange.
  const cardConfig = card.kind === "config" ? card.config : null;
  const cardKey = cardConfig ? stableKey(cardConfig) : "";
  const rowId = card.kind === "config" ? card.rowId : null;
  const presetId = rowId === null ? null : setupId(rowId);
  const canSetDefault = useAppStore((s) => presetId !== null && s.defaultPresetId !== presetId && s.presets.some((p) => p.id === presetId));
  const [edit, setEdit] = useState<{ rowId: string; from: string; config: ServerConfig } | null>(null);
  const sent = useRef<string | null>(null);
  const editApplies = edit !== null && edit.rowId === rowId && (edit.from === cardKey || sent.current === cardKey);
  const current = editApplies ? edit.config : cardConfig;
  const currentKey = current ? stableKey(current) : "";
  const editPending = current !== null && currentKey !== cardKey;
  const currentRef = useRef(current);
  currentRef.current = current;
  const rowRef = useRef(rowId);
  rowRef.current = rowId;
  const editTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => { if (edit !== null && !editApplies) setEdit(null); }, [edit, editApplies]);
  useEffect(() => () => { if (editTimer.current !== null) clearTimeout(editTimer.current); }, []);
  useEffect(() => {
    if (editTimer.current !== null) clearTimeout(editTimer.current);
    editTimer.current = null;
  }, [rowId]);

  const editConfig = (patch: Partial<ServerConfig>) => {
    const base = currentRef.current;
    const at = rowRef.current;
    if (base === null || at === null) return;
    const next = { ...base, ...patch };
    // An edit is the user acting on the card: a kept refusal no longer shows.
    if (useAppStore.getState().startOutcome.refusal !== null) patchOutcome({ refusal: null });
    setEdit({ rowId: at, from: cardKey, config: next });
    currentRef.current = next;
    if (editTimer.current !== null) clearTimeout(editTimer.current);
    editTimer.current = setTimeout(() => {
      editTimer.current = null;
      if (rowRef.current !== at) return;
      sent.current = stableKey(next);
      onConfigChange(next);
    }, CHECK_DELAY_MS);
  };

  const [hasInvalid, reportValidity] = useInvalidFields();
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const inFlight = useRef(false);
  const [switchCheck, setSwitchCheck] = useState<{ headline: string } | null>(null);
  const [stopping, setStopping] = useState<string | null>(null);
  const [request, setRequest] = useState<"checking" | "starting" | null>(null);
  // Ion's own server a switch replaces, while the switch runs: its phase is not the start's.
  const replacedId = useRef<number | null>(null);
  const [measureOpen, setMeasureOpen] = useState(false);
  const [stopNote, setStopNote] = useState<string | null>(null);
  const [defaultNote, setDefaultNote] = useState<{ note: string | null } | null>(null);
  const [keyStatus, setKeyStatus] = useState<{ endpoint: string; status: CopyKeyStatus } | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  // A transient refusal of a Start (a switch that gave up included) or a save: shown until the
  // next answer for "top" arrives.
  const [giveUp, setGiveUp] = useState<GiveUp | null>(null);
  // The error, the Start's refusal and the previous configuration are the store's, so Home opened
  // again after a page change, even during the Start, shows them. The error belongs to the card row
  // it was made on, and shows only there.
  const kept: StartOutcome = useAppStore((s) => s.startOutcome);
  const patchOutcome = useAppStore((s) => s.patchStartOutcome);
  const cardRow = card.kind === "config" ? card.rowId : card.kind;
  const error = kept.error !== null && kept.rowId === cardRow ? kept.error : null;
  const setError = (text: string | null) => patchOutcome(text === null ? { error: null } : { error: text, rowId: cardRow });

  const revision = queue.revision();
  const answer = card.kind === "config" ? queue.answer("top") : null;
  const pending = queue.pending("top");
  const now = Date.now();
  // A Start's or a save's refusal shows while the configuration, paths and Settings are those it
  // answered; a server stopping (a switch's stop) does not hide it. A Start's refusal is the
  // card's state until a newer answer for "top" arrives, and stays shown under its own heading
  // until the user acts (selects another row, edits Options or starts); a save's only fills the
  // refusal panel.
  const decisionKey = checkKey(current ?? { model_path: "", host: "", port: 0 }, `${pathsRevision}:${settingsRevision}`);
  const refusal = kept.refusal;
  const startRefused = !editPending && refusalApplies(refusal, decisionKey, answer);
  const saveRefused = refusal !== null && !refusal.fromStart && refusal.key === decisionKey;
  const startDecision = startRefused || saveRefused ? refusal!.decision : null;
  const lastStartRefusal = !editPending && refusal !== null && refusal.fromStart && refusal.key === decisionKey ? refusal.decision : null;

  const giveUpShown = card.kind === "config" && !editPending && giveUpApplies(giveUp, currentKey, answer);
  useEffect(() => { if (giveUp !== null && !giveUpShown) setGiveUp(null); }, [giveUp, giveUpShown]);
  useEffect(() => { setMeasureOpen(false); }, [currentKey]);
  useEffect(() => { setConfirmation(null); }, [currentKey, pathsRevision, pathsBusy]);
  // A new server under way ends what the last Start left: the card shows that server starting.
  // The server a switch replaces stopping is no new server.
  const seenServer = useRef(server.id);
  useEffect(() => {
    if (server.phase === "stopped" || server.id === seenServer.current) return;
    seenServer.current = server.id;
    setRequest(null);
    patchOutcome(NO_START_OUTCOME);
  }, [server.id, server.phase, patchOutcome]);

  // The exit of the server Ion last stopped, or started, as the card shows it.
  const stopRequested = useRef<number | null>(null);
  const [exit, setExit] = useState<{ id: number; view: ReturnType<typeof exitView> } | null>(null);
  const [exitError, setExitError] = useState<string | null>(null);
  useEffect(() => {
    let disposed = false;
    const subscription = events.onExited((evt) => {
      if (disposed) return;
      // A switch's own stop ends the server it replaces: the Start's steps go on.
      if (!inFlight.current) setRequest(null);
      setExit({ id: evt.id, view: exitView(evt, stopRequested.current === evt.id) });
    });
    void subscription.catch((e) => {
      if (!disposed) setExitError(errorText(e, "Open Home again to reconnect."));
    });
    return () => {
      disposed = true;
      void subscription.then((unlisten) => unlisten()).catch(() => {
        // Setup already reports registration failures. Late callbacks are ignored after disposal.
      });
    };
  }, []);

  const checkOpts = { checksLaunches, revision, now };
  const base = card.kind === "config" ? rowState(answer, { ...checkOpts, pending }) : NO_VIEW;
  const enabled = card.kind === "config" && startEnabled(answer, checkOpts);
  // Only an answer enables Start, in free Ion too, where the top card is still checked: with none
  // yet (as right after an edit reaches the queue) the card shows Checking.
  const unanswered = card.kind === "config" && answer === null;
  const gated = cardGate(base, enabled && !unanswered, editPending || unanswered);
  const afterStart = withStartRefusal(gated.view, gated.canStart, startRefused ? refusal : null, checkOpts);
  const { view, canStart } = withGiveUp(afterStart.view, afterStart.canStart, giveUpShown ? giveUp : null);
  // While a server Home can switch from runs, the card's check is a replacing one: a preview of
  // the switch, which marks no Options field as an error and blocks no save.
  const target = switchTarget(server, signIn);
  const preview = card.kind === "config" && target !== null;
  // While an edit waits for its check, the answer for the previous configuration shows nothing.
  const check = answer?.error === null && !editPending ? answer.check : null;
  // A Start's refusal shows under its own heading (`lastStartRefusal`), never as the card's check.
  const decision: LaunchCheck | null = saveRefused ? refusal!.decision : startRefused ? null : check;
  const marks = fieldMarks(startDecision ?? check);
  const gate = optionsGate(startDecision, check, preview);
  const tone = gate.tone;
  const hints = proposalHints(check?.applied);

  const previous = kept.previous;
  const currentConfirmation = confirmation && !pathsBusy && confirmation.revision === pathsRevision
    && (confirmation.action === "previous"
      ? previous !== null && stableKey(confirmation.config) === stableKey(previous.config)
      : !hasInvalid && stableKey(confirmation.config) === currentKey)
    ? confirmation : null;
  const locked = serverBusy || pathsBusy || saving || switchCheck !== null || stopping !== null;
  const display = serverDisplay(server, status);
  const owner: RunningServer["owner"] | null = card.kind === "running" ? card.owner
    : target ?? (display === "autostart" ? "autostart" : display === "external" ? "external" : null);

  const running: RunningServer | null = (() => {
    if (owner === null) return null;
    let model = "";
    let endpoint = status?.endpoint ?? "";
    let context: number | null = null;
    if (owner === "managed" && server.config) {
      model = fileName(server.config.model_path);
      endpoint = formatEndpoint(server.config.host, server.config.port);
      context = launchContext(server.launch);
    } else if (owner === "sign_in" && signIn) {
      model = signInConfig ? fileName(signInConfig.model_path) : "";
      endpoint = signIn.endpoint;
    } else if (owner === "autostart") {
      model = status?.autostart?.preset_name ?? status?.model_id ?? "Ion's auto-start preset";
    } else if (owner === "external") {
      model = status?.model_id ?? "A server Ion does not manage";
    }
    const phase = owner === "managed" ? server.phase : null;
    return { owner, model, endpoint, context, engine, keyStatus: keyStatus?.endpoint === endpoint ? keyStatus.status : null, phase };
  })();

  /** After a start: the selection clears so the card shows Running, and the preset store, which
   *  the start wrote the last used into, is read again. */
  const onStarted = () => {
    patchOutcome(NO_START_OUTCOME);
    setConfirmation(null);
    onSaved();
    onClearSelection();
    onServersChanged();
  };

  const startable = canStart && !hasInvalid && !pathsBusy && currentConfirmation === null && !!current?.model_path;

  const handleStart = async (confirmed = false) => {
    if (card.kind !== "config" || current === null) return;
    const st = useAppStore.getState();
    // A server that is stopping is no switch target yet, and not stopped either.
    if (st.serverBusy || st.pathsBusy || inFlight.current || st.server.phase === "stopping") return;
    if (confirmed ? currentConfirmation?.action !== "start" : !startable) return;
    const config = current;
    const key = decisionKey;
    const configKey = currentKey;
    const row = cardRow;
    const presetId = setupId(card.rowId);
    const switching = switchTarget(st.server, signIn);
    const runningId = switching === "managed" ? st.server.id : null;
    const idBefore = st.server.id;
    inFlight.current = true;
    replacedId.current = runningId;
    let started = false;
    let recheckTop = false;
    patchOutcome(NO_START_OUTCOME);
    setGiveUp(null);
    setExit(null);
    setServerBusy(true);
    setRequest(switching ? "checking" : "starting");
    queue.hold(true);
    try {
      await queue.idle();
      const proceeds = confirmed || isLoopbackHost(config.host);
      if (proceeds && !switching) await clearLogBeforeLaunch();
      const outcome: PresetLaunchOutcome = await launchPreset(api, config, {
        confirmed,
        loopback: isLoopbackHost(config.host),
        runningId,
        signIn: switching === "sign_in",
        previous: switching === "managed" ? st.server.config : switching === "sign_in" ? signInConfig : null,
        presetId,
        onChecking: (headline) => {
          setStopping(null);
          setSwitchCheck({ headline });
        },
        onStopping: () => {
          setSwitchCheck(null);
          setStopping(switching === "sign_in" ? "Stopping the sign-in server…" : "Stopping the running server…");
          if (runningId !== null) stopRequested.current = runningId;
          void clearLogBeforeLaunch();
        },
        onStarting: () => {
          setStopping(null);
          setRequest("starting");
        },
      });
      setSwitchCheck(null);
      setStopping(null);
      if (switching) onServersChanged();
      const previousId = switching === "sign_in" && signIn ? signIn.preset_id : null;
      const offered = (config: ServerConfig | null) => (config ? { config, presetId: previousId, decision: null } : null);
      switch (outcome.kind) {
        case "confirm":
          setConfirmation({ action: "start", config: { ...config }, name: null, revision: st.pathsRevision });
          break;
        case "started":
          started = true;
          onStarted();
          break;
        case "refused": {
          setConfirmation(null);
          const after = queue.answer("top")?.checkedAt ?? null;
          if (outcome.decision.transient) {
            // A plain Start's transient refusal is younger than 30 s, so the card is Checking; a
            // switch that used up its window shows Can't check, until the recheck answers.
            setGiveUp(giveUpOf(outcome.decision, after, configKey, switching !== null));
          } else {
            patchOutcome({ rowId: row, refusal: { key, decision: outcome.decision, after, at: Date.now(), fromStart: true } });
          }
          // The kept answer that enabled the click is no longer the newest: check "top" again.
          recheckTop = true;
          if (outcome.previous) patchOutcome({ rowId: row, previous: offered(outcome.previous) });
          break;
        }
        case "check_failed":
          patchOutcome({ rowId: row, error: ["Ion could not check the switch, so nothing was stopped.", outcome.error].filter(Boolean).join(" ") });
          break;
        case "stop_failed":
          patchOutcome({ rowId: row, error: `Ion could not stop the running server, so nothing was started: ${outcome.error}` });
          break;
        case "start_failed":
          patchOutcome({ rowId: row, error: outcome.error, previous: offered(outcome.previous) });
          break;
      }
    } catch (e) {
      patchOutcome({ rowId: row, error: errorText(e, "The server could not be started.") });
    } finally {
      queue.hold(false);
      if (recheckTop) queue.recheck("top");
      replacedId.current = null;
      setSwitchCheck(null);
      setStopping(null);
      // A started server shows "Starting engine" until it reports itself.
      if (!started || useAppStore.getState().server.id !== idBefore) setRequest(null);
      setServerBusy(false);
      inFlight.current = false;
    }
  };

  const startPrevious = async (confirmed = false) => {
    const st = useAppStore.getState();
    const prev = st.startOutcome.previous;
    if (prev === null || st.serverBusy || st.pathsBusy || inFlight.current) return;
    if (confirmed && currentConfirmation?.action !== "previous") return;
    const row = cardRow;
    const idBefore = st.server.id;
    inFlight.current = true;
    let started = false;
    // The previous configuration's own decision shows beside the offer, never as the card's check.
    patchOutcome({ error: null, refusal: null, previous: { ...prev, decision: null } });
    setGiveUp(null);
    setExit(null);
    setServerBusy(true);
    setRequest("starting");
    queue.hold(true);
    try {
      await queue.idle();
      if (confirmed || isLoopbackHost(prev.config.host)) await clearLogBeforeLaunch();
      const outcome = await startPreviousConfig(api, prev.config, confirmed, prev.presetId);
      if (outcome.kind === "confirm") {
        setConfirmation({ action: "previous", config: { ...prev.config }, name: null, revision: st.pathsRevision });
      } else if (outcome.kind === "refused") {
        setConfirmation(null);
        patchOutcome({ previous: { ...prev, decision: outcome.decision } });
      } else {
        started = true;
        onStarted();
      }
    } catch (e) {
      patchOutcome({ rowId: row, error: errorText(e, "The previous configuration could not be started.") });
    } finally {
      queue.hold(false);
      if (!started || useAppStore.getState().server.id !== idBefore) setRequest(null);
      setServerBusy(false);
      inFlight.current = false;
    }
  };

  // Stop ends the running server: the sign-in task's through Stop task, Ion's own through its
  // Stop, the auto-start job through its service manager. A server Ion does not manage has none.
  const handleStop = async () => {
    const st = useAppStore.getState();
    if (st.serverBusy || running === null) return;
    if (running.owner === "managed") {
      const canStop = st.server.phase === "starting" || st.server.phase === "ready" || st.server.stop_error !== null;
      if (!canStop) return;
    }
    if (running.owner === "external") return;
    setError(null);
    setServerBusy(true);
    setStopNote(running.owner === "sign_in" ? "Stopping the sign-in server…" : "Stopping the server…");
    try {
      if (running.owner === "sign_in") {
        await api.stopSignInServer();
      } else if (running.owner === "managed") {
        stopRequested.current = st.server.id;
        await api.stopServer(st.server.id);
      } else {
        await api.stopAutostartServer();
        clearServerStatus();
      }
    } catch (e) {
      setError(errorText(e, "Ion could not stop the server."));
    } finally {
      setStopNote(null);
      setServerBusy(false);
      onServersChanged();
    }
  };

  const handleCopyKey = async () => {
    if (running === null) return;
    const endpoint = running.endpoint;
    setError(null);
    try {
      setKeyStatus({ endpoint, status: await api.copyEngineKey() });
    } catch (e) {
      setError(errorText(e, "Ion could not copy the API key."));
    }
  };

  // A decision action patches the configuration and, through Settings, the defaults it falls back to.
  const handleAction = async (action: DecisionAction) => {
    const st = useAppStore.getState();
    if (st.serverBusy || st.pathsBusy || current === null) return;
    const from = current;
    const revisionAtStart = st.pathsRevision;
    const applied = applyAction(from, action);
    setServerBusy(true);
    setError(null);
    try {
      if (applied.settings.length > 0) {
        // Only the extension ids the patches change are sent; the save keeps the others as stored.
        const stored = await api.getSettings();
        const next = applyPatches(stored, applied.settings);
        await api.updateSettings({ ...next, extensions: changedExtensions(next.extensions, stored.extensions) },
          applied.settings.map((p) => p.field));
        bumpSettingsRevision();
      }
      // A failed Settings write must not partially apply the local patches;
      // a newer edit made while saving must not be overwritten either.
      const latest = useAppStore.getState();
      if (!latest.pathsBusy && latest.pathsRevision === revisionAtStart && currentRef.current !== null
        && stableKey(currentRef.current) === stableKey(from)) {
        editConfig(applied.config);
        patchOutcome({ refusal: null });
      }
    } catch (e) {
      setError(errorText(e, "Ion could not apply this change."));
    } finally {
      setServerBusy(false);
    }
  };

  const handleSave = async (name: string, confirmed = false) => {
    if (card.kind !== "config" || current === null) return;
    const st = useAppStore.getState();
    if (st.pathsBusy || savingRef.current) return;
    if (confirmed && currentConfirmation?.action !== "save") return;
    const trimmed = name.trim();
    if (!trimmed) {
      setError("A setup needs a name.");
      return;
    }
    const config = current;
    const key = decisionKey;
    const configKey = currentKey;
    const id = setupId(card.rowId);
    const update = id !== null && trimmed === card.setupName;
    savingRef.current = true;
    setSaving(true);
    patchOutcome({ refusal: null, error: null });
    try {
      const outcome = update && id !== null
        ? await api.updatePreset(id, trimmed, config.model_path, config.host, config.port, config, confirmed)
        : await api.createPreset(trimmed, config.model_path, config.host, config.port, config, confirmed);
      if (isBindConfirmation(outcome)) {
        setConfirmation({ action: "save", config: { ...config }, name: trimmed, revision: st.pathsRevision });
        return;
      }
      if (isRefused(outcome)) {
        const after = queue.answer("top")?.checkedAt ?? null;
        if (outcome.decision.transient) {
          setGiveUp(giveUpOf(outcome.decision, after, configKey));
          queue.recheck("top");
        } else {
          patchOutcome({ rowId: cardRow, refusal: { key, decision: outcome.decision, after, at: Date.now(), fromStart: false } });
        }
        setConfirmation(null);
        return;
      }
      setConfirmation(null);
      onSaved();
    } catch (e) {
      setError(errorText(e, "Ion could not save this setup."));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  const handleSetDefault = async () => {
    const st = useAppStore.getState();
    if (presetId === null || st.pathsBusy || st.pathsRevision !== pathsRevision || savingRef.current ||
        st.defaultPresetId === presetId || !st.presets.some((p) => p.id === presetId)) return;
    savingRef.current = true;
    setSaving(true);
    setError(null);
    setDefaultNote(null);
    try {
      const saved = await api.setDefaultPreset(presetId);
      setDefaultNote({ note: saved.note });
      onSaved();
    } catch (e) {
      setError(`Could not set the auto-start default. ${errorText(e, "Try again.")}`);
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  const handleRecheck = () => queue.recheck("top");

  const isMlx = platform?.engine === "mlx";
  const isLlama = platform?.engine === "llamacpp";
  const hostMarked = !!marks.host && tone === "error";
  const checkedPreset = check?.launch?.preset;
  const sourcePending = editPending || unanswered || hasInvalid || pending || answer?.revision !== revision;
  const presetSelected = current?.preset_id != null;
  const options = current === null ? null : (
    <div className="space-y-4">
      {canSetDefault && (
        <button type="button" onClick={handleSetDefault} disabled={pathsBusy || saving} className={SECONDARY_BUTTON}>
          Set as auto-start default
        </button>
      )}
      {isLlama && <IonDefaultsNotice />}
      {marks.model_path && <div className={`text-[10px] ${tone === "error" ? "text-rose-400" : "text-zinc-400"}`}>{marks.model_path}</div>}
      <div className="text-[11px] text-zinc-500">Connection · needs restart</div>
      <div className="grid grid-cols-2 gap-3">
        <div>
          <label htmlFor="top-card-host" className="text-[11px] text-zinc-400 block mb-1.5">Host</label>
          <input id="top-card-host" type="text" value={current.host} onChange={(e) => editConfig({ host: e.target.value })}
            disabled={locked} aria-invalid={hostMarked}
            className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 text-xs mono disabled:opacity-50 ${hostMarked ? "border-rose-500/50" : "border-zinc-800"}`} />
          {marks.host && <div className={`text-[10px] mt-1 ${hostMarked ? "text-rose-400" : "text-zinc-400"}`}>{marks.host}</div>}
          <ValueOrigin field="host" configured preset={checkedPreset} pending={sourcePending} presetSelected={presetSelected} />
        </div>
        <div>
          <label className="text-[11px] text-zinc-400 block mb-1.5">Port</label>
          <IntField name="port" bounds={PORT} value={current.port} onChange={(port) => { if (port !== null) editConfig({ port }); }}
            onValidity={reportValidity} disabled={locked} mark={marks.port} tone={tone} />
          <ValueOrigin field="port" configured preset={checkedPreset} pending={sourcePending} presetSelected={presetSelected} />
        </div>
      </div>
      <NonLoopbackWarning host={current.host} isMlx={isMlx} />
      {isMlx && <MlxAccessNotice />}
      {isLlama && (
        <LlamaOptionsFields options={current} onChange={editConfig} onValidity={reportValidity} disabled={locked}
          note={blankFieldsNote("Blank fields use the defaults from Settings. Saved with setups.", features)}
          marks={marks} hints={hints} tone={tone} preset={checkedPreset} sourcePending={sourcePending} presetSelected={presetSelected} />
      )}
      {isMlx && <MlxOptionsFields options={current} onChange={editConfig} onValidity={reportValidity} disabled={locked} marks={marks} tone={tone} preset={checkedPreset} sourcePending={sourcePending} presetSelected={presetSelected} />}
      {(isLlama || isMlx) && (
        <AdvancedOptionsFields key={JSON.stringify([rowId, pathsRevision, engine])}
          value={current.advanced} onChange={(advanced) => editConfig({ advanced })}
          onValidity={reportValidity} disabled={locked} preset={checkedPreset} sourcePending={sourcePending} presetSelected={presetSelected} />
      )}
      <p className="text-[11px] text-zinc-500">Override sources describe the values in this form. Extra arguments can change the effective settings.</p>
      <ExtensionControlsView groups={groups} values={current.extensions} onChange={(extensions) => editConfig({ extensions })}
        onValidity={reportValidity} disabled={locked} marks={marks} tone={tone} />
    </div>
  );

  const stage = startStage(server.phase, request, replacedId.current !== null && replacedId.current === server.id);
  const model = current ? models.find((m) => m.path === current.model_path) : undefined;
  const exitShown = exit !== null && exit.id === server.id && server.phase === "stopped" ? exit.view : null;
  const shownError = [error ?? server.stop_error, exitError && `Server exit details unavailable. ${exitError}`]
    .filter(Boolean).join(" ");

  return (
    <TopCardView
      card={card}
      view={view}
      decision={decision}
      canStart={startable}
      format={engine === "mlx" ? "MLX" : "GGUF"}
      badge={current ? badgeLabel(groups, current.extensions) : null}
      options={options}
      optionsOpen={optionsOpen}
      running={running}
      switchCheck={switchCheck}
      stopping={stopping}
      previous={previous?.config ?? null}
      previousDecision={previous?.decision ?? null}
      lastStartRefusal={lastStartRefusal}
      onStart={() => void handleStart()}
      onStop={() => void handleStop()}
      onRecheck={handleRecheck}
      onAction={(action) => void handleAction(action)}
      onStartPrevious={() => void startPrevious()}
      onSaveSetup={(name) => void handleSave(name)}
      onCopyKey={() => void handleCopyKey()}
      onClearSelection={onClearSelection}
      onMeasure={() => setMeasureOpen((open) => !open)}
      canSave={!hasInvalid && !pathsBusy && currentConfirmation === null && !!current?.model_path && !gate.blocksSave}
      busy={serverBusy || saving}
      context={preview && startDecision === null ? RESTART_CONTEXT : undefined}
    >
      {stage !== null && stage !== "ready" && <StartProgress stage={stage} />}
      {stopNote && <p role="status" className="text-xs text-orange-300">{stopNote}</p>}
      {defaultNote && <DefaultSavedNote note={defaultNote.note} />}
      {shownError && <div role="alert" className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3">{shownError}</div>}
      {exitShown?.kind === "failed" && (
        <div role="alert" className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3">
          {`The server stopped: ${exitShown.reason}. The server log below has its last lines.`}
        </div>
      )}
      {exitShown?.kind === "stopped" && <p className="text-xs text-zinc-400">Stopped.</p>}
      {/* From the store, so a launch policy's stop stays shown after a reload or a page change. */}
      {server.phase === "stopped" && server.stop_reason && <StopReasonPanel reason={server.stop_reason} />}
      {currentConfirmation && (
        <BindConfirmation host={currentConfirmation.config.host} port={currentConfirmation.config.port}
          action={currentConfirmation.action === "save" ? "save" : "start"} busy={serverBusy || saving}
          onConfirm={() => {
            if (currentConfirmation.action === "start") void handleStart(true);
            else if (currentConfirmation.action === "previous") void startPrevious(true);
            else void handleSave(currentConfirmation.name ?? "", true);
          }}
          onCancel={() => setConfirmation(null)} />
      )}
      {view.kind === "not_measured" && measureOpen && <MeasurePanel text={view.text} />}
      {view.kind === "no_info" && card.kind === "config" && model?.context_length != null && (
        <p className="text-xs text-zinc-400">{`Model context: ${tokens(model.context_length)} tokens`}</p>
      )}
      {card.kind === "config" && target === "managed" && <RestartPreview check={check} running={server.launch} />}
      {card.kind === "running" && owner === "managed" && <ServingDiagnostics />}
      {owner === "managed" && server.launch?.engine === "llamacpp" && server.phase === "ready" && <RequestObservations serverId={server.id} />}
    </TopCardView>
  );
}
