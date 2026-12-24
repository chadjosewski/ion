import { createRef, useEffect, useLayoutEffect, useRef, useState, type JSX, type ReactNode } from "react";
import {
  api,
  events,
  type AdvancedOptions,
  type AutostartChoice,
  type AutostartQuestion,
  type ControlGroup,
  type CopyKeyStatus,
  type Decision,
  type DeletePlan,
  type DecisionAction,
  type LaunchCheck,
  type PlanFile,
  type ReadinessGap,
  type ServerConfig,
  type ServerPhase,
  type SignInServer,
  type StopReason,
} from "../../api/tauri";
import { BindActions, bindNotSavedText, bindText, NonLoopbackWarning } from "../BindConfirmation";
import { DecisionPanel, RESTART_CONTEXT, RestartPreview, StopReasonPanel, stopSource } from "../DecisionPanel";
import { ExtensionControlsView } from "../ExtensionControls";
import { IonDefaultsNotice, useLaunchPolicyFeatures } from "../IonDefaults";
import { IntField, PORT, useInvalidFields } from "../IntField";
import { GenerationFields, PlacementGroupFields, RuntimeFields, useAdvanced } from "../AdvancedOptionsFields";
import { ValueOrigin } from "../ValueOrigin";
import { LlamaOptionsFields } from "../LlamaOptionsFields";
import { MlxAccessNotice, MlxChatButton, MlxChatConnection, MlxConnectionDetails } from "../MlxChatConnection";
import { MlxOptionsFields } from "../MlxOptionsFields";
import { OpenChatButton } from "../OpenChatButton";
import { ServingDiagnostics } from "../ServingDiagnostics";
import { ActionMenu, type MenuItem } from "../ui/ActionMenu";
import { CONFIRM_DELAY_MS, DelayedButton } from "../ui/DelayedButton";
import { FullText } from "../ui/FullText";
import { Paged } from "../ui/Paged";
import { Tabs } from "../ui/Tabs";
import { actLabel, questionText } from "../../lib/autostartQuestion";
import { isBindConfirmation, isLoopbackHost } from "../../lib/bindGuard";
import type { CheckQueue } from "../../lib/checkQueue";
import { errorCode, errorText } from "../../lib/errorText";
import { changedExtensions } from "../../lib/extensionChanges";
import { conflictKey, conflictLabel, conflictValue, patchConflictKey, settingsConflict, type FieldConflict } from "../../lib/settingsEdits";
import { badgeLabel, loadControls } from "../../lib/extensionControls";
import { blankFieldsNote, proposalHints, proposalText, restartDiff } from "../../lib/fieldStates";
import { filesSize, knownSize } from "../../lib/format";
import { autoStartName, fileName, ownAutoStartPreset, switchTarget, type TopCard } from "../../lib/homeModel";
import { CHECK_DELAY_MS, checkKey } from "../../lib/launchCheck";
import { applyAction, applyPatches, fieldMarks, isRefused, optionsGate, showsDecision, stableKey, unplacedFindings } from "../../lib/launchPolicy";
import { launchPreset, startPreviousConfig, type PresetLaunchOutcome } from "../../lib/presetLaunch";
import { usePanelNeed, type OnNeed } from "../../lib/panelNeed";
import { useShortWindow } from "../../lib/shortWindow";
import { launchContext, rowState, startEnabled, type CheckAnswer, type RowView } from "../../lib/rowState";
import { CONTROLS_LABEL, fieldPlace, unsavedChanges } from "../../lib/unsaved";
import { formatEndpoint, NO_START_OUTCOME, readinessUnknown, serverDisplay, serverEnded, useAppStore, type StartOutcome, type StartRefusal } from "../../store/appStore";
import { MeasurePanel } from "./MeasurePanel";
import type { DeleteConfirmation } from "./ModelList";
import { RecheckSlot } from "./RecheckSlot";
import { RequestObservations } from "./RequestObservations";
import { exitView, READINESS_TEXT, READINESS_UNKNOWN, StartProgress, startStage } from "./StartProgress";

// The model path helpers live with Home's model; their callers import them from here too.
export { autoStartName, fileName };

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
  /** ion's own server's phase; null for a server ion's slot does not hold, which is running. */
  phase: ServerPhase | null;
  /** Why ion no longer knows whether ion's own starting server is ready, when its readiness checks
   *  ended without an answer; absent or null otherwise. Such a server is not ready. */
  readiness?: ReadinessGap | null;
}

/** The server panel's tabs. */
export type ServerTab = "basics" | "runtime" | "generation" | "placement" | "fit" | "live";

const TAB_LABELS: Record<ServerTab, string> = {
  live: "Live", basics: "Basics", runtime: "Runtime", generation: "Generation", placement: "Placement", fit: "Fit check",
};

/** The tabs of the server panel for `engine`: MLX has no device placement; Live comes first while
 *  the panel shows the running server. */
export function serverTabs(engine: "mlx" | "llamacpp", running: boolean): ServerTab[] {
  const tabs: ServerTab[] = engine === "mlx"
    ? ["basics", "runtime", "generation", "fit"]
    : ["basics", "runtime", "generation", "placement", "fit"];
  return running ? ["live", ...tabs] : tabs;
}

/** The tabs a card shows: a configuration's, with Live when it has live content. The running card
 *  holds its row's configuration when Home gives it one; without, only Live (and no tabs at all
 *  without live content). */
export function panelTabs(card: TopCard, engine: "mlx" | "llamacpp", live: boolean): ServerTab[] {
  if (card.kind === "config" || (card.kind === "running" && card.config)) return serverTabs(engine, live);
  return ["live"];
}

/** `tab` when the card has it, else its first tab. */
export function shownTab(tabs: ServerTab[], tab: ServerTab): ServerTab {
  return tabs.includes(tab) ? tab : tabs[0];
}

export interface TopCardViewProps {
  card: TopCard;
  /** What a save changes: a saved setup (preset) or a model. */
  kind: "model" | "preset";
  view: RowView;
  decision: LaunchCheck | null;
  canStart: boolean;
  format: "GGUF" | "MLX";
  badge: string | null;
  /** The configuration's fields, one tab each. */
  fields: Record<Exclude<ServerTab, "live" | "fit">, ReactNode>;
  /** The container's part of Fit check, below the notices and the panels: one line with the
   *  model's context and the note on override sources. */
  fit?: ReactNode;
  /** The Measure panel, while it is open: one of Fit check's panels, shown first. */
  measure?: ReactNode;
  /** The restart preview, when there is one: one of Fit check's panels. */
  restart?: ReactNode;
  /** Connect a chat client's click count (`chatClicked`), 0 before the running MLX server's first
   *  click: from then, on a running card with tabs, its connection details are one of Fit check's
   *  panels, after the decisions and the restart preview, and each click (`onChat`) shows them there. */
  chatShown?: number;
  /** The click count Fit check last showed, kept by the container: a card mounted anew shows its
   *  first panel, not the details of a click it already showed. */
  chatSeen?: { current: number };
  onChat?(): void;
  /** The launch policy extensions' controls, when any are declared: the last of Fit check's
   *  panels, kept mounted while another shows. `controlsMarked`: a launch check finding is on one. */
  controls?: ReactNode;
  controlsMarked?: boolean;
  /** The container's notices: errors, a bind confirmation, the start's steps, notes. The view adds
   *  its own (stopping, the previous configuration, the stop, Tight, the admitted notes). */
  notices?: Notice[];
  /** Live content: start progress, serving diagnostics, request observations. A card has a Live
   *  tab only when this is set. */
  live?: ReactNode;
  tab: ServerTab;
  onTab(tab: ServerTab): void;
  onNeed?: OnNeed;
  /** The ⋯ menu's items; no ⋯ without any. */
  menu: MenuItem[];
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
  /** Checks ion's own starting server again once its readiness is unknown; without it the card
   *  offers no Retry. */
  onRetry?(): void;
  /** A Retry is under way: Retry waits. */
  retrying?: boolean;
  onRecheck(): void;
  onAction(action: DecisionAction): void;
  onStartPrevious(): void;
  /** Save to "name": writes the panel's configuration into the selected preset. */
  onUpdate(): void;
  /** Save as new… or Save as preset…: a new preset named `name`. */
  onCreate(name: string): void;
  onCopyKey(): void;
  /** Open chat could not open the page: the card shows `message` as its error notice. */
  onChatError?(message: string): void;
  onClearSelection(): void;
  /** On the card of a server ion does not manage: opens a configuration on Basics with its Port field
   *  focused, so a start can use another port. Without it the card offers none. */
  onAnotherPort?(): void;
  /** Opens the Measure panel (the container renders it below the check line). */
  onMeasure?(): void;
  /** Whether the save buttons may run (no invalid field, no refusal that blocks a save). */
  canSave?: boolean;
  /** The labels of the fields the panel changes from what is saved (`unsavedChanges`). */
  unsaved?: string[];
  /** The tabs holding a field whose value is invalid; `controlsInvalid`: one of the launch policy
   *  controls is. Each is marked, so a field on a tab or panel not shown can be found. */
  invalidTabs?: ServerTab[];
  controlsInvalid?: boolean;
  /** A start, stop or save is under way: Stop, actions and saves wait. */
  busy?: boolean;
  /** The framing of a refusal shown below the check line, as for a refused switch preview. */
  context?: string;
  /** Why a launch policy stopped the server. On a configuration card its panel is one of Fit
   *  check's and the notice slot names it; a card without Fit check shows the panel itself. */
  stopReason?: StopReason | null;
}

const KEY_TEXT: Record<CopyKeyStatus["status"], string> = {
  copied: "Key copied. Paste it into the chat page's key prompt.",
  own_key: "This launch passes its own API key option.",
  no_key: "ion has no engine key file yet.",
  unconfirmed: "ion could not confirm the copy. Paste to check, or try Copy API key again.",
};

const OWNER_TEXT: Record<RunningServer["owner"], string> = {
  managed: "Started by ion",
  sign_in: "Started by ion's sign-in task",
  autostart: "Started at sign-in by ion's auto-start job",
  external: "A server ion does not manage. ion cannot stop it: stop it where it was started, or choose another port.",
};

/** The Basics tab's Port field, which Use another port focuses. */
export const PORT_FIELD_ID = "top-card-port";

const STOP_BUTTON =
  "px-3 py-1.5 short:py-1 text-xs bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 text-rose-400 rounded-lg border border-rose-500/30 font-semibold";
/** Stop in the one-line Running strip above a configuration card's header. */
const STRIP_STOP_BUTTON =
  "px-3 py-0.5 text-xs bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 text-rose-400 rounded-lg border border-rose-500/30 font-semibold";
const SECONDARY_BUTTON =
  "px-3 py-1.5 short:py-1 text-xs bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-300 rounded-lg border border-zinc-700";
const LINK_BUTTON = "text-xs text-sky-400 hover:text-sky-300 disabled:opacity-50";
/** A secondary button in the notice slot, one line high. */
const COMPACT_BUTTON =
  "px-3 text-xs bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-300 rounded-lg border border-zinc-700 whitespace-nowrap";
/** A delete's button in the notice slot: rose, as danger is. */
const DELETE_BUTTON =
  "px-3 text-xs bg-rose-500 hover:bg-rose-400 disabled:opacity-50 text-zinc-950 font-semibold rounded-lg whitespace-nowrap";

/** A token count as the card shows it: 32,768. */
function tokens(n: number): string {
  return n.toLocaleString("en-US");
}

/** HH:MM:SS in 24-hour local time. */
function clockTime(ts: number): string {
  const d = new Date(ts);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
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

/** The card's own refusal in Fit check's picker, when it has no other framing. */
const THIS_CONFIGURATION = "This configuration";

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
      <FullText text={message} className="text-orange-300">
        {checking && <span className="mr-1.5 inline-flex align-middle"><Spinner /></span>}{message}
      </FullText>
    );
  }
  switch (view.kind) {
    case "fits":
      return <span className="text-cyan-300">{`✓ Fits${context}${suffix}`}</span>;
    case "tight":
      return <span className="text-cyan-300">{`◐ Tight${context}${suffix}`}</span>;
    case "doesnt_fit":
      // A cut-short text takes keyboard focus and shows whole there.
      return refusalShown || !view.text ? <span className="min-w-0 truncate text-rose-300">✕ Doesn't fit</span>
        : <FullText text={`✕ Doesn't fit: ${view.text}`} className="text-rose-300" />;
    case "not_measured":
      return <span className="text-zinc-300">○ Not measured yet</span>;
    case "setup":
      return <FullText text={`Setup problem: ${view.text}`} className="text-rose-300" />;
    case "no_info":
      return null;
  }
}

function Spinner() {
  return <span aria-hidden className="w-2 h-2 rounded-full bg-orange-400 animate-pulse" />;
}

/** A secondary button in the header that holds a preset's name: cut short, whole on hover. In a
 *  configuration card's header narrower than 40rem it narrows further, so the unsaved count keeps its room. */
const NAMED_BUTTON = `${SECONDARY_BUTTON} max-w-[10rem] truncate @max-[40rem]/header:max-w-[5rem]`;

/** The save buttons: on a preset, Save to "name" (that preset) and Save as new…; on a model, Save
 *  as preset…. A new preset's name is asked for inline, on the same line. `compact`: one line high,
 *  for the notice slot. `children`: buttons after the saves, which step aside while the name is
 *  asked for (its own Cancel is then the only one). */
function SaveActions({ kind, name, canSave, canUpdate = true, onUpdate, onCreate, compact = false, children }: {
  kind: "model" | "preset"; name: string | null; canSave: boolean;
  /** Save to "name" changes something: the panel has unsaved changes against the preset. */
  canUpdate?: boolean;
  onUpdate(): void; onCreate(name: string): void; compact?: boolean; children?: ReactNode;
}): JSX.Element {
  const [draft, setDraft] = useState<string | null>(null);
  const button = compact ? COMPACT_BUTTON : SECONDARY_BUTTON;
  if (draft === null) {
    const label = name !== null ? `Save to "${name}"` : "";
    return (
      <div className="flex shrink-0 items-center gap-2">
        {kind === "preset" && name !== null && (
          <button type="button" onClick={onUpdate} disabled={!canSave || !canUpdate} title={label} className={compact ? `${COMPACT_BUTTON} max-w-[10rem] truncate` : NAMED_BUTTON}>{label}</button>
        )}
        <button type="button" onClick={() => setDraft("")} disabled={!canSave} className={button}>
          {kind === "preset" ? "Save as new…" : "Save as preset…"}
        </button>
        {children}
      </div>
    );
  }
  const create = () => {
    if (!canSave || draft.trim() === "") return;
    onCreate(draft.trim());
    setDraft(null);
  };
  return (
    <div className="flex shrink-0 items-center gap-2">
      <input type="text" aria-label="Preset name" placeholder="Preset name" value={draft} autoFocus
        onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") create(); else if (e.key === "Escape") setDraft(null); }}
        className={`w-36 rounded border border-zinc-800 bg-zinc-900 px-3 text-xs ${compact ? "" : "py-1.5 short:py-1 @max-[40rem]/header:w-24"}`} />
      <button type="button" disabled={!canSave || draft.trim() === ""} onClick={create}
        className={`px-3 text-xs bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded ${compact ? "" : "py-1.5 short:py-1"}`}>
        Save
      </button>
      <button type="button" onClick={() => setDraft(null)} className={button}>Cancel</button>
    </div>
  );
}

/** The header's unsaved changes, on its one line: "2 unsaved" in orange, which never shrinks, then
 *  the changed fields' names, which give way first and show whole on focus ("2 unsaved changes:
 *  Context size, Temperature", also the count's title). Two items of the header's line, so the count
 *  keeps its width however narrow the line is. */
function UnsavedLine({ changes }: { changes: string[] }): JSX.Element | null {
  if (changes.length === 0) return null;
  const text = `${unsavedCount(changes.length)}: ${changes.join(", ")}`;
  return (
    <>
      <span data-unsaved-count title={text} className="shrink-0 whitespace-nowrap text-[11px] text-orange-300">{`${changes.length} unsaved`}</span>
      <span data-unsaved className="flex min-w-0 shrink-[60]"><FullText text={text} className="text-[11px] text-orange-300">{changes.join(", ")}</FullText></span>
    </>
  );
}

/** "1 unsaved change", "2 unsaved changes". */
export function unsavedCount(n: number): string {
  return `${n} unsaved change${n === 1 ? "" : "s"}`;
}

/** The header's chat buttons of a running llama.cpp server: Open chat, and Copy API key on a
 *  server ion manages. MLX's chat client connection shows below the header instead. */
function ChatButtons({ running, onCopyKey, onChatError, busy }: { running: RunningServer; onCopyKey(): void; onChatError?(message: string): void; busy: boolean }) {
  if (running.engine === "mlx") return null;
  return (
    <>
      <OpenChatButton endpoint={running.endpoint} engine={running.engine} onError={onChatError}
        className="px-3 py-1.5 short:py-1 text-xs bg-cyan-500 hover:bg-cyan-400 text-zinc-950 font-semibold rounded-lg" />
      {running.owner !== "external" && <button type="button" onClick={onCopyKey} disabled={busy} className={SECONDARY_BUTTON}>Copy API key</button>}
    </>
  );
}

/** The panel's tabs: each tab's content mounts when it first opens and stays mounted, hidden,
 *  after that, so a field's draft survives a tab change and its reads happen on first open.
 *  Runtime, the tallest tab as a rule, is laid out from the start, unseen and out of reach: its
 *  rows hold their place before the engine's options are read, so `onNeed` can count it. */
function PanelTabs({ tabs, active, onTab, content, invalid = [], onNeed }: {
  tabs: ServerTab[]; active: ServerTab; onTab(tab: ServerTab): void; content(tab: ServerTab): ReactNode;
  /** Tabs holding a field whose value is invalid: marked. */
  invalid?: ServerTab[];
  onNeed?: OnNeed;
}) {
  const opened = useRef(new Set<ServerTab>());
  opened.current.add(active);
  if (tabs.includes("runtime")) opened.current.add("runtime");
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const section = box.current?.closest("section");
    const body = box.current?.querySelector('[role="tabpanel"]');
    if (!onNeed || !section || !body) return;
    const tab = (t: ServerTab) => body.querySelector(`:scope > [data-tab="${t}"]`);
    const open = tab(active);
    if (!open) return;
    const runtime = tab("runtime") ?? open;
    const height = (el: Element) => el.getBoundingClientRect().height;
    const measure = () => {
      // Under the download form the panel has no height: what it last needed stands.
      if (height(section) === 0) return;
      // The tolerance keeps rounding noise at a fractional display scale from asking for 1 px more.
      const around = height(section) - height(body) - 0.01;
      onNeed({ open: Math.ceil(around + height(open)), runtime: Math.ceil(around + height(runtime)) });
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    for (const el of [section, body, open, runtime]) observer.observe(el);
    return () => observer.disconnect();
  }, [active, onNeed]);
  // A layout effect, as the measuring is: when another row's panel takes over, its measure comes after this.
  useLayoutEffect(() => () => onNeed?.(null), [onNeed]);
  // Clipped, not hidden: a hidden box is still scrolled by a focus in the unseen Runtime's overflow,
  // which would take the tab row out of view.
  return (
    <div ref={box} className="relative min-h-0 flex-1 overflow-clip">
      <Tabs tabs={tabs.map((id) => ({ id, label: TAB_LABELS[id], mark: invalid.includes(id) ? INVALID_MARK : undefined }))} active={active} onChange={onTab}>
        {tabs.filter((t) => opened.current.has(t)).map((t) => (
          <div key={t} hidden={t !== active && t !== "runtime"} inert={t !== active && t === "runtime"} data-tab={t}
            className={`@container space-y-3 pt-2 short:space-y-1 short:pt-0.5 ${t !== active && t === "runtime" ? "invisible absolute inset-x-0 top-0" : "relative"}`}>{content(t)}</div>
        ))}
      </Tabs>
    </div>
  );
}

/** One of the panel's notices: an error, a confirmation, a progress line, a note. The panel shows
 *  one at a time on one line (the notice slot); Fit check lists them all. */
export interface Notice {
  id: string;
  /** Its place in the slot's order (`NOTICE_RANK`): the least shows first. */
  rank: number;
  /** Its name in a picker. */
  label: string;
  /** Its whole text; on the slot's line it is cut short and shows whole on focus. */
  text: string;
  /** The text's colour class. */
  tone: string;
  role?: "alert" | "status";
  /** Its own buttons, kept on the slot's line, and beside it in Fit check. */
  actions?: ReactNode;
  /** Its own one-line rendering in place of the text, such as the start's steps. */
  line?: ReactNode;
  /** Its own rendering in Fit check, in place of the line or the text. */
  detail?: ReactNode;
}

/** The slot's order. A bind confirmation, the unsaved-changes prompt and a delete's confirmation
 *  come first (the bind confirmation first, as a Save from the prompt waits on it): each is the
 *  question a click just made waits on, and an error kept from before that click (a stop error, an
 *  exit that could not be read) must not put their buttons behind the count. Then what failed, why
 *  Start and the saves wait (an invalid value), a launch policy's stop, what is under way, the offer
 *  of the previous configuration, the start's steps, and the notes. */
export const NOTICE_RANK = {
  bind: 0, unsaved: 0, delete: 0, error: 1, exit: 2, invalid: 3, policyStop: 4, readiness: 4, stopping: 5, previous: 6, progress: 7, defaultSaved: 8, key: 8, stopped: 9, tight: 10, admitted: 11,
} as const;

/** What a tab or a picker option holding an invalid value says. */
const INVALID_MARK = "invalid value";

function byRank(notices: (Notice | null | false | undefined | "")[]): Notice[] {
  return notices.filter((n): n is Notice => !!n).map((n, i) => ({ n, i })).sort((a, b) => a.n.rank - b.n.rank || a.i - b.i).map(({ n }) => n);
}

/** The notice whose buttons the slot holds while it shows `shown`: that notice's own, else the
 *  first in order that has any, so the offer of the previous configuration stays beside the error
 *  of the start that left it. */
function actingNotice(notices: Notice[], shown: Notice | undefined): Notice | undefined {
  return shown?.actions != null ? shown : notices.find((n) => n.actions != null);
}

/** The panel's one notice line, 20 px high whatever it holds: the first notice in order, its text
 *  cut short (whole on focus), and the buttons of the first notice that has any, kept on the line.
 *  On a configuration card the count of the others opens Fit check, which lists every notice; a
 *  card without Fit check picks the notice shown here. */
function NoticeSlot({ notices, hasFit, onOpen }: { notices: Notice[]; hasFit: boolean; onOpen?: () => void }): JSX.Element | null {
  const [chosen, setChosen] = useState<string | null>(null);
  if (notices.length === 0) return null;
  const shown = (!hasFit && notices.find((n) => n.id === chosen)) || notices[0];
  const more = notices.length - 1;
  const acting = actingNotice(notices, shown);
  return (
    <div data-notice-slot className="flex h-5 min-w-0 shrink-0 items-center gap-3 overflow-hidden text-xs">
      <div role={shown.role} data-notice={shown.id} className="flex min-w-0 items-center gap-3 empty:hidden">
        {shown.line ?? (shown.text !== "" && <FullText text={shown.text} className={shown.tone} />)}
      </div>
      {acting && <div data-notice-actions={acting.id} className="flex shrink-0 items-center gap-2">{acting.actions}</div>}
      {hasFit ? (
        onOpen ? (
          <button type="button" data-notice-more onClick={onOpen} aria-label={more > 0 ? `${more} more in Fit check` : "Open Fit check"}
            className="shrink-0 whitespace-nowrap text-[11px] text-sky-400 underline underline-offset-2 hover:text-sky-300">
            {more > 0 ? `${more} more` : "Fit check"}
          </button>
        ) : more > 0 && <span data-notice-more className="shrink-0 whitespace-nowrap text-[11px] text-zinc-500">{`${more} more below`}</span>
      ) : more > 0 && (
        <select aria-label="Notice shown" value={shown.id} onChange={(e) => setChosen(e.currentTarget.value)}
          className="max-w-[45%] shrink-0 truncate rounded border border-zinc-700 bg-zinc-900 px-2 text-[11px] text-zinc-300">
          {notices.map((n, i) => <option key={n.id} value={n.id}>{`Notice ${i + 1} of ${notices.length}: ${n.label}`}</option>)}
        </select>
      )}
    </div>
  );
}

/** Every notice in Fit check, one at a time: a picker names which of how many shows, and the one
 *  shown has its text on up to four lines (two in a short window, its buttons beside them; whole on
 *  focus) and its buttons, unless the slot above already holds them (`slotId`). A new first notice shows first. */
function NoticeList({ notices, slotId }: { notices: Notice[]; slotId: string | null }): JSX.Element | null {
  const short = useShortWindow();
  const listed = notices.filter((n) => n.text !== "" || n.line != null || n.detail != null || (n.actions != null && n.id !== slotId));
  return (
    <Paged key={listed[0]?.id} items={listed} noun="Notice" name={(n) => n.label}>
      {([n]) => (
        <div data-notice-detail={n.id} className="space-y-1 text-xs short:flex short:items-center short:gap-3 short:space-y-0">
          {n.detail ?? n.line ?? (n.text !== "" && <FullText lines={short ? 2 : 4} text={n.text} className={n.tone} />)}
          {n.actions != null && n.id !== slotId && <div className="flex flex-wrap items-center gap-2 short:shrink-0 short:flex-nowrap">{n.actions}</div>}
        </div>
      )}
    </Paged>
  );
}

/** What Fit check's picker calls the launch policy extensions' controls. */
export const CONTROLS_PANEL = CONTROLS_LABEL;

/** One of Fit check's panels: `id` says which it is (two can share a `name`, the picker's words). */
interface FitPanel { id: string; name: string; panel: ReactNode }

/** The id Fit check's picker gives the launch policy controls. */
const CONTROLS_ID = "controls";

/** Fit check's panels, one at a time: the decisions, the Measure panel and the restart preview,
 *  then the chat client connection, then the launch policy controls. A picker names which of how
 *  many shows, so Fit check is as high for five panels as for one. The picker keeps its choice by
 *  `id`, so a panel that leaves and comes back (a refusal while an edit is checked) is still the
 *  one shown. A new first panel (an `id` not first before, a moment with no panel aside) is the one
 *  shown, unless focus is in the controls: the control being edited stays. The controls stay
 *  mounted, hidden, while another panel shows, so what was typed in them and their validity stay. */
function FitPanels({ panels, controls, controlsMarked, controlsInvalid = false, reveal }: {
  panels: FitPanel[]; controls?: ReactNode; controlsMarked: boolean; controlsInvalid?: boolean;
  /** The panel `id` is shown whenever `count` changes, whichever the picker showed, and on mount
   *  when `count` differs from `seen` (the count shown before, which this keeps up to date). */
  reveal?: { id: string; count: number; seen?: { current: number } };
}): JSX.Element | null {
  // The chosen panel's id; null shows the first.
  const [chosen, setChosen] = useState<string | null>(null);
  const controlsBox = useRef<HTMLDivElement>(null);
  const [revealed, setRevealed] = useState(reveal?.seen?.current ?? 0);
  if (reveal && reveal.count !== revealed) {
    setRevealed(reveal.count);
    if (panels.some((p) => p.id === reveal.id)) setChosen(reveal.id);
  }
  useEffect(() => {
    if (reveal?.seen) reveal.seen.current = revealed;
  });
  // A new first panel is the one shown. Not by a key: that would mount the controls anew. A moment
  // with no panel (an edit being checked) is no new first panel.
  const first = panels[0]?.id;
  const [shownFirst, setShownFirst] = useState(first);
  if (first !== undefined && first !== shownFirst) {
    setShownFirst(first);
    const editing = typeof document !== "undefined" && controlsBox.current?.contains(document.activeElement) === true;
    if (!editing) setChosen(null);
  }
  const ids = [...panels.map((p) => p.id), ...(controls != null ? [CONTROLS_ID] : [])];
  const names = [...panels.map((p) => p.name), ...(controls != null ? [`${CONTROLS_PANEL}${controlsMarked ? " · marked" : ""}${controlsInvalid ? ` · ${INVALID_MARK}` : ""}`] : [])];
  if (names.length === 0) return null;
  // A chosen panel that has left for now shows the first, and shows again when it is back.
  const at = Math.max(0, chosen === null ? 0 : ids.indexOf(chosen));
  return (
    <div data-fit-panels className="min-w-0 space-y-1">
      {names.length > 1 && (
        <select aria-label="Panel shown" value={at} onChange={(e) => setChosen(ids[Number(e.currentTarget.value)] ?? null)}
          className="block max-w-full truncate rounded border border-zinc-700 bg-zinc-900 px-2 py-0.5 text-xs text-zinc-300">
          {names.map((name, i) => <option key={i} value={i}>{`Panel ${i + 1} of ${names.length}: ${name}`}</option>)}
        </select>
      )}
      {at < panels.length && panels[at].panel}
      {controls != null && <div ref={controlsBox} data-fit-controls hidden={at !== panels.length}>{controls}</div>}
    </div>
  );
}

/** The owner-fixed confirmation of a new auto-start default, and on its own line, in orange,
 *  why an installed auto-start still launches the previous default: on up to three lines (one in a
 *  short window), whole on focus. This is how Fit check shows it; the notice slot holds both on its one line. */
export function DefaultSavedNote({ note }: { note: string | null }): JSX.Element {
  const short = useShortWindow();
  return (
    <div className="min-w-0">
      <p className="truncate text-xs text-zinc-400">{DEFAULT_SAVED}</p>
      {note && <FullText lines={short ? 1 : 3} text={note} className="text-xs text-orange-400" />}
    </div>
  );
}

const DEFAULT_SAVED = "Auto-Start Default Saved";

/** Connect a chat client's clicks after one more on the server `id`. The count goes on from the
 *  previous server's, so a new server's first click is a count Fit check has not shown yet; only
 *  the server `id` the clicks are for decides whether its details are in Fit check. */
export function chatClicked(c: { id: number; clicks: number } | null, id: number): { id: number; clicks: number } {
  return { id, clicks: (c?.clicks ?? 0) + 1 };
}

/** What Fit check's picker calls a running MLX server's chat client connection details, and their id. */
const CHAT_PANEL = "Chat client connection";
const CHAT_PANEL_ID = "running-chat-connection";

/** The notice of a new auto-start default: on the slot's line the fixed text, then the orange note. */
export function defaultSavedNotice(note: string | null): Notice {
  return {
    id: "default-saved", rank: NOTICE_RANK.defaultSaved, label: DEFAULT_SAVED, text: note ? `${DEFAULT_SAVED}. ${note}` : DEFAULT_SAVED, tone: "text-zinc-400", role: "status",
    line: (
      <>
        <span className="shrink-0 whitespace-nowrap text-zinc-400">{DEFAULT_SAVED}</span>
        {note && <FullText text={note} className="text-orange-400" />}
      </>
    ),
    detail: <DefaultSavedNote note={note} />,
  };
}

export { CONFIRM_DELAY_MS };

/** What auto-start does instead of the preset that goes, on the slot's one line. */
function AutostartSelect({ question, choice, onChoice }: { question: AutostartQuestion; choice: AutostartChoice | null; onChoice(choice: AutostartChoice): void }): JSX.Element {
  const value = choice === null ? "" : choice.choice === "rebind" ? `preset:${choice.preset_id}` : choice.choice;
  // The default first: it is the one offered.
  const presets = [...question.presets].sort((a, b) => Number(b.id === question.default_id) - Number(a.id === question.default_id));
  return (
    <select aria-label="What auto-start does instead" value={value}
      onChange={(e) => onChoice(e.currentTarget.value === "remove" ? { choice: "remove" } : { choice: "rebind", preset_id: e.currentTarget.value.slice("preset:".length) })}
      className="w-40 truncate rounded border border-zinc-700 bg-zinc-900 px-2 text-xs text-zinc-300">
      {choice === null && <option value="" disabled>Choose…</option>}
      {presets.map((p) => <option key={p.id} value={`preset:${p.id}`}>{`Re-bind to ${p.name}${p.id === question.default_id ? " (default)" : question.becomes_default ? " (becomes the default)" : ""}`}</option>)}
      <option value="remove">Remove auto-start (stops its server)</option>
    </select>
  );
}

/** "1 file", "2 files". */
function counted(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** "a", "a and b", "a, b and c". */
function listed(parts: string[]): string {
  return parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts[parts.length - 1]}` : parts.join("");
}

/** A numbered shard: "model-00002-of-00006.safetensors", or its partial download. A name in another
 *  case is its own file on some disks, so it never shares an entry. */
const SHARD = /^(.+)-(\d+)-of-(\d+)(\.[^/]+)$/;

/** Every name, none left out: only the numbered shards of one set (the same name but for the
 *  number) share an entry, its first name and how many they are. */
function everyName(names: string[]): string {
  const sets = new Map<string, string[]>();
  for (const name of names) {
    const [, stem, number, total, end] = SHARD.exec(name) ?? [];
    const shard = number !== undefined && Number(number) >= 1 && Number(number) <= Number(total);
    const key = JSON.stringify(shard ? [stem, number.length, total, end] : [name]);
    sets.set(key, [...(sets.get(key) ?? []), name]);
  }
  return [...sets.values()].map((set) => (set.length > 1 ? `${set[0]} (${set.length} shards)` : set[0])).join(", ");
}

/** The first five names, then how many more of `total`: "a, b, c, d, e and 2 more". */
function firstFive(names: string[], total: number): string {
  const shown = names.slice(0, 5).join(", ");
  return total > 5 ? `${shown} and ${total - 5} more` : shown;
}

/** A plan's files as the confirmation names them: below the folder they all share, when they do. */
function planNames(plan: DeletePlan): (files: PlanFile[]) => string[] {
  const paths = [...plan.remove, ...plan.optional, ...plan.keep].map((f) => f.path);
  const top = paths[0]?.split("/")[0] ?? "";
  const shared = top !== "" && paths.every((p) => p.startsWith(`${top}/`));
  return (files) => files.map((f) => (shared ? f.path.slice(top.length + 1) : f.path));
}

/** What a model's delete removes, offers and keeps, as the confirmation says it. What goes, or may
 *  go, is named in full; what stays is named up to five. */
function planText(plan: DeletePlan): string {
  const names = planNames(plan);
  const sized = (size: string | null) => (size ? ` (${size})` : "");
  const removed = everyName(names(plan.remove));
  // A folder is removed only as a link to one: the model's folder is a link, and what it points to stays.
  const link = plan.remove.length === 1 && plan.remove[0].kind === "folder";
  const keptFiles = plan.keep_count - plan.keep_folders - plan.keep_unreadable;
  const kept = listed([
    keptFiles > 0 && counted(keptFiles, "other file", "other files"),
    plan.keep_folders > 0 && counted(plan.keep_folders, "folder", "folders"),
    plan.keep_unreadable > 0 && counted(plan.keep_unreadable, "unreadable item", "unreadable items"),
  ].filter((part) => part !== false));
  const keptNames = names(plan.keep).map((name, i) => (plan.keep[i].kind === "file" ? name : `${name} (${plan.keep[i].kind})`));
  return [
    link ? `Deletes only the link to a folder: ${removed}.`
      : `Deletes ${counted(plan.remove.length, "file", "files")}${sized(filesSize(plan.remove))}${removed && `: ${removed}`}.`,
    plan.optional.length > 0 && `${counted(plan.optional.length, "file came with it and stays", "files came with it and stay")} unless ticked: ${everyName(names(plan.optional))}.`,
    plan.keep_count > 0 && `Keeps ${kept}${sized(knownSize(plan.keep_bytes, plan.keep_folders + plan.keep_unreadable))} in this folder: ${firstFive(keptNames, plan.keep_count)}.`,
  ].filter(Boolean).join(" ");
}

/** The confirmation's box that also removes the files that came with the model, unticked until
 *  the user ticks it; null when the plan offers none. The text names those files; the label is
 *  capped so the box and the step's buttons fit the narrowest server panel. */
function optionalBox(d: DeleteConfirmation): ReactNode {
  const offered = d.plan?.optional ?? [];
  if (!d.plan || offered.length === 0) return null;
  const names = planNames(d.plan)(offered);
  return (
    <label key="optional" title={names.join(", ")} className="flex min-w-0 max-w-48 items-center gap-1 text-zinc-300">
      <input type="checkbox" checked={d.includeOptional ?? false} onChange={(e) => d.onIncludeOptional?.(e.currentTarget.checked)} className="shrink-0 accent-sky-500" />
      <span className="truncate">{`Also remove ${counted(offered.length, "file", "files")} that came with this model`}</span>
    </label>
  );
}

/** The confirmation of a delete the models pane asked for, on the notice slot's one line. A delete
 *  that breaks nothing asks once: the question, Cancel and Delete. One that breaks what names the
 *  model asks twice: first the question and what uses it, with Cancel and Continue… (which only
 *  acknowledges); then what it breaks, with the delete button, whose label names the break, and
 *  Cancel where Continue… was. That button is a new one, disabled for a moment as it appears, so one
 *  gesture never answers both steps; focus that was on Continue… goes to Cancel. A preset that
 *  auto-start starts asks a second time too: what auto-start does instead. A model's confirmation
 *  shown again says why first: what it reviews changed, or earlier work kept the delete from running. */
export function deleteNotice(d: DeleteConfirmation): Notice {
  const cancel = <button key="cancel" type="button" onClick={d.onCancel} className={COMPACT_BUTTON}>Cancel</button>;
  if (d.step === "checking") {
    return { id: "delete", rank: NOTICE_RANK.delete, label: "Delete", text: `Checking what uses ${d.name}…`, tone: "text-zinc-400", role: "status", actions: cancel };
  }
  if (d.step === "deleting") {
    return { id: "delete", rank: NOTICE_RANK.delete, label: "Delete", text: `Deleting ${d.name}…`, tone: "text-zinc-400", role: "status" };
  }
  const question = d.kind === "preset" ? `Delete ${d.name}?`
    : `Delete ${d.kind === "partial" ? "the partial download " : ""}${d.name}${d.size ? ` (${d.size})` : ""} from ${d.folder}?`;
  // A model's delete says which files go and which stay, and offers the ones it may not take alone.
  const files = d.plan ? ` ${planText(d.plan)}` : "";
  const offer = optionalBox(d);
  const { presets, other, serving = [] } = d.uses;
  const breaks = presets.length + other.length;
  const others = other.join("; ");
  const othersText = others && `${others[0].toUpperCase()}${others.slice(1)}.`;
  const named = (n: number) => `${n} ${n === 1 ? "preset" : "presets"}`;
  const why = d.note === "changed" ? "This changed since you reviewed it. " : "";
  const notice = (text: string, actions: ReactNode): Notice => ({
    id: "delete", rank: NOTICE_RANK.delete, label: "Delete", role: "alert", tone: breaks > 0 || why ? "text-orange-300" : "text-zinc-200", text: `${why}${text}`, actions,
  });
  // The backend asked: auto-start starts this preset, so it changes first. A new question is a new button.
  if (d.autostart) {
    const { question: asked, choice } = d.autostart;
    const stay = createRef<HTMLButtonElement>();
    return { ...notice(questionText(asked, choice, d.name), (
      <>
        {asked.presets.length > 0 && <AutostartSelect question={asked} choice={choice} onChoice={(next) => d.onAutostartChoice?.(next)} />}
        <DelayedButton key={asked.review} label={actLabel(asked, choice, "delete")} onClick={d.onConfirmDelete} cancel={stay} disabled={choice === null} className={DELETE_BUTTON} />
        <button key="cancel" ref={stay} type="button" onClick={d.onCancel} className={COMPACT_BUTTON}>Cancel</button>
      </>
    )), tone: "text-orange-300" };
  }
  // A server serving the model is a blocker, not a use to acknowledge: the delete waits for its stop.
  if (serving.length > 0) {
    return { id: "delete", rank: NOTICE_RANK.delete, label: "Delete", role: "alert", tone: "text-orange-300",
      text: `${why}Stop the server before deleting ${d.name}: ${serving.join("; ")}.`, actions: cancel };
  }
  if (breaks === 0) {
    return notice(`${question}${files}`, <>{offer}{cancel}<button key="delete" type="button" onClick={d.onConfirmDelete} className={DELETE_BUTTON}>Delete</button></>);
  }
  if (d.step === "armed") {
    const uses = [
      presets.length > 0 && `${presets.length} ${presets.length === 1 ? "preset uses" : "presets use"} it: ${presets.join(", ")}.`,
      othersText,
      `Deleting breaks ${breaks === 1 ? "it" : "them"}.`,
    ].filter(Boolean).join(" ");
    return notice(`${question} ${uses}${files}`, <>{offer}{cancel}<button key="continue" type="button" onClick={d.onAcknowledge} className={COMPACT_BUTTON}>Continue…</button></>);
  }
  const what = d.kind === "partial" ? `the partial download ${d.name}` : d.name;
  const broken = [presets.length > 0 && `It breaks ${named(presets.length)}: ${presets.join(", ")}.`, othersText].filter(Boolean).join(" ");
  const label = presets.length > 0 ? `Delete model and break ${named(presets.length)}` : "Delete anyway";
  const stay = createRef<HTMLButtonElement>();
  return notice(`Delete ${what} anyway? ${broken}${files}`, (
    <>
      {offer}
      <DelayedButton key="confirm" label={label} onClick={d.onConfirmDelete} cancel={stay} className={DELETE_BUTTON} />
      <button key="cancel" ref={stay} type="button" onClick={d.onCancel} className={COMPACT_BUTTON}>Cancel</button>
    </>
  ));
}

/** Home's server panel, pure: the configuration Start will launch, or the running server, with
 *  its fields, Fit check and Live content in tabs. */
export function TopCardView(props: TopCardViewProps): JSX.Element {
  const { card, kind, view, decision, canStart, format, badge, fields, fit, live, tab, onTab, menu, running, switchCheck, stopping, previous,
    previousDecision = null, lastStartRefusal = null, onStart, onStop, onRetry, retrying = false, onRecheck, onAction, onStartPrevious, onUpdate, onCreate, onCopyKey, onChatError, onClearSelection, onAnotherPort, onMeasure,
    canSave = true, busy = false, context, stopReason = null, measure, restart, controls, controlsMarked = false, unsaved = [], invalidTabs = [], controlsInvalid = false,
    chatShown = 0, chatSeen, onChat, onNeed } = props;
  const short = useShortWindow();
  // For the cards without tabs; `PanelTabs` measures the others.
  const tabless = usePanelNeed(onNeed);
  const tabs = panelTabs(card, format === "MLX" ? "mlx" : "llamacpp", live != null);
  const active = shownTab(tabs, tab);
  const actionMenu = menu.length > 0 && <ActionMenu items={menu} label="Server actions" />;
  const ownNotices = byRank(props.notices ?? []);

  if (card.kind === "empty") {
    return (
      <section ref={tabless} className="rounded-xl border border-zinc-800 bg-zinc-800/40 p-4 text-xs text-zinc-400">
        <div>
          No model to start yet. Use + Download in Your models, or check the models folder in{" "}
          <button type="button" onClick={() => useAppStore.getState().setPage("settings")} className="text-sky-400 hover:text-sky-300 underline underline-offset-2">Settings</button>.
        </div>
        {ownNotices.length > 0 && <div className="mt-2"><NoticeSlot key={ownNotices[0].id} notices={ownNotices} hasFit={false} /></div>}
        {stopReason && <div className="mt-2"><StopReasonPanel reason={stopReason} /></div>}
      </section>
    );
  }

  // The configuration the panel edits: the selected row's, or the running row's when Home gives it one.
  const config = card.kind === "config" ? card.config : card.config ?? null;
  const setupName = card.kind === "config" ? card.setupName : card.setupName ?? null;
  const saveActions = config !== null && (
    <SaveActions kind={kind} name={kind === "preset" ? setupName : null} canSave={canSave && !busy} canUpdate={unsaved.length > 0} onUpdate={onUpdate} onCreate={onCreate} />
  );
  // Fit check's content, set below for the card's kind.
  let fitContent: ReactNode = null;
  const hasFit = tabs.includes("fit");
  const fieldContent = (t: ServerTab) => (t === "fit" ? fitContent : t === "live" ? live : fields[t]);
  const refusalShown = decision?.outcome === "refuse" && !decision.transient && view.kind !== "setup" && view.kind !== "not_measured";
  // Fit check's panels, one at a time: the Measure panel just opened, then the card's own refusal,
  // which carries the actions, then what earlier tries left, and the controls last. The running
  // card shows its own stop reason, and keeps no Start's refusal or offer.
  const panels: FitPanel[] = [];
  if (measure != null) panels.push({ id: "measure", name: "Measure this model", panel: measure });
  // Keyed on its context, so a refusal in a new context (a restart preview's) is a new first panel.
  if (refusalShown && decision) panels.push({ id: `refusal:${context ?? ""}`, name: context ?? THIS_CONFIGURATION, panel: <DecisionPanel decision={decision} onAction={onAction} busy={busy} context={context} /> });
  if (card.kind === "config" && showsDecision(lastStartRefusal)) {
    panels.push({
      id: "last-start",
      name: LAST_START_REFUSED,
      panel: (
        <div>
          <div className="text-[10px] uppercase tracking-wider text-zinc-400 mb-1">{LAST_START_REFUSED}</div>
          <DecisionPanel decision={lastStartRefusal!} onAction={refusalShown ? undefined : onAction} busy={busy} />
        </div>
      ),
    });
  }
  if (card.kind === "config" && previous && showsDecision(previousDecision)) panels.push({ id: "previous", name: PREVIOUS_CONTEXT, panel: <DecisionPanel decision={previousDecision!} context={PREVIOUS_CONTEXT} /> });
  if (hasFit && stopReason) panels.push({ id: "stop", name: stopSource(stopReason), panel: <StopReasonPanel reason={stopReason} /> });
  if (restart != null) panels.push({ id: "restart", name: RESTART_CONTEXT, panel: restart });

  if (card.kind === "running") {
    const owner = running?.owner ?? card.owner;
    // ion's own server is Running only once it is ready; while it loads or stops, the header says so
    // and Open chat waits.
    const phase = running?.phase ?? "ready";
    const ready = running !== null && phase === "ready";
    // Checks that ended without an answer leave nothing under way: no spinner, and Retry beside Stop.
    const unknown = phase === "starting" && running?.readiness != null;
    const keyText = ready && running.owner !== "external" && running.keyStatus ? KEY_TEXT[running.keyStatus.status] : null;
    // MLX's chat client connection: with tabs, its details are one of Fit check's panels, after the
    // decisions and the restart preview, which a click shows, so the one line above the tabs is its
    // button, which in a short window stands with the header's buttons; without tabs they open below the button.
    const chat = ready && running.engine === "mlx";
    const chatInHeader = chat && hasFit && short;
    const chatPanel = chat && hasFit && chatShown > 0;
    if (chatPanel) panels.push({ id: "chat", name: CHAT_PANEL, panel: <MlxConnectionDetails id={CHAT_PANEL_ID} /> });
    // Above full tabs every line is one notice line: the stop and the key's status join the notices,
    // and the stop's whole panel is one of Fit check's.
    const notices = hasFit ? byRank([
      ...ownNotices,
      stopReason && { id: "policy-stop", rank: NOTICE_RANK.policyStop, label: "Policy stop", text: `${stopSource(stopReason)}: ${stopReason.headline}`, tone: "text-orange-300" },
      keyText && { id: "key", rank: NOTICE_RANK.key, label: "API key", text: keyText, tone: "text-zinc-400", role: "status" as const },
    ]) : ownNotices;
    fitContent = hasFit && (
      <>
        <NoticeList notices={notices} slotId={actingNotice(notices, notices[0])?.id ?? null} />
        <FitPanels panels={panels} controls={controls} controlsMarked={controlsMarked} controlsInvalid={controlsInvalid}
          reveal={chatPanel ? { id: "chat", count: chatShown, seen: chatSeen } : undefined} />
        {fit}
      </>
    );
    const showChat = () => { onChat?.(); onTab("fit"); };
    const hasTabs = live != null || config !== null;
    return (
      <section ref={hasTabs ? undefined : tabless} aria-label="Running server" className="flex h-full min-h-0 flex-col gap-2 overflow-hidden rounded-xl border border-cyan-800/40 bg-gradient-to-br from-cyan-900/20 to-zinc-900 p-3 short:gap-1 short:px-2 short:py-1.5">
        <div className="flex shrink-0 items-start justify-between gap-4">
          <div className="min-w-0 flex-1">
            {unknown ? (
              <div className="flex items-center gap-2 text-[10px] uppercase tracking-wider text-orange-400 font-semibold">
                <span aria-hidden className="w-2 h-2 rounded-full bg-orange-400" />{READINESS_UNKNOWN}
              </div>
            ) : phase === "starting" || phase === "stopping" ? (
              <div className="flex items-center gap-2 text-[10px] uppercase tracking-wider text-orange-400 font-semibold">
                <Spinner />{phase === "starting" ? "Starting" : "Stopping"}
              </div>
            ) : (
              <div className="flex items-center gap-2 text-[10px] uppercase tracking-wider text-cyan-400 font-semibold">
                <span className="pulse-dot" />Running
              </div>
            )}
            <div className="flex min-w-0 items-center gap-2 mt-0.5 short:mt-0">
              <span className="text-sm font-semibold truncate">{running?.model ?? ""}</span>
              <span className="shrink-0 px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-400">{format}</span>
              <UnsavedLine changes={unsaved} />
            </div>
            {running && (
              <FullText stop="cut" text={running.context !== null ? `${running.endpoint} · context ${tokens(running.context)}` : running.endpoint}
                className="mt-0.5 short:mt-0 text-[11px] text-zinc-400 mono" />
            )}
            <FullText stop="cut" text={OWNER_TEXT[owner]} className="mt-0.5 short:mt-0 text-[11px] text-zinc-500" />
          </div>
          {/* Beside the four lines on the left: the server's buttons, then the saves, on a second row in a
              narrow panel; on a LAN address the chat address takes the place of Open chat, on three lines at most
              (one in a short window). */}
          <div className="flex min-w-0 max-w-[70%] flex-wrap items-start justify-end gap-2 short:gap-1">
            {ready && <ChatButtons running={running} onCopyKey={onCopyKey} onChatError={onChatError} busy={busy} />}
            {chatInHeader && <MlxChatButton controls={CHAT_PANEL_ID} onClick={showChat} />}
            {unknown && onRetry && (
              <button type="button" onClick={onRetry} disabled={busy || retrying} className={SECONDARY_BUTTON}>Retry</button>
            )}
            {owner !== "external" && (
              <button type="button" onClick={onStop} disabled={busy} className={STOP_BUTTON}>Stop</button>
            )}
            {owner === "external" && onAnotherPort && (
              <button type="button" onClick={onAnotherPort} disabled={busy} className={SECONDARY_BUTTON}>Use another port</button>
            )}
            {saveActions}
            {actionMenu}
          </div>
        </div>
        {keyText && !hasFit && <p role="status" className="shrink-0 text-[11px] text-zinc-400">{keyText}</p>}
        {chat && !chatInHeader && (hasFit ? <MlxChatButton className="shrink-0 self-start" controls={CHAT_PANEL_ID} onClick={showChat} />
          : <MlxChatConnection className="shrink-0" />)}
        {notices.length > 0 && <NoticeSlot key={notices[0].id} notices={notices} hasFit={hasFit} onOpen={hasFit && active !== "fit" ? () => onTab("fit") : undefined} />}
        {stopReason && !hasFit && <div className="shrink-0"><StopReasonPanel reason={stopReason} /></div>}
        {hasTabs && <PanelTabs tabs={tabs} active={active} onTab={onTab} content={fieldContent} invalid={invalidTabs} onNeed={onNeed} />}
      </section>
    );
  }

  const ifSwitch = running?.owner === "managed" || running?.owner === "sign_in";
  const startLabel = stopping ? "Switching…" : switchCheck || view.kind === "checking" ? "Checking…" : ifSwitch ? "Switch to this" : "Start server";
  const startDisabled = !canStart || stopping !== null || switchCheck !== null || busy;
  const showsRecheck = switchCheck === null && (view.pending || (view.kind !== "checking" && view.kind !== "no_info"));
  const recheckLabel = view.pending ? "Checking again…" : view.kind === "cant_check" ? "Try again" : "Check again";
  const notes = admittedNotes(view, decision, switchCheck);
  const name = kind === "preset" && card.setupName !== null ? card.setupName : fileName(card.config.model_path);
  // The refusal panels sit in Fit check; on another tab the fit line carries the refusal's text.
  const panelsShown = active === "fit" && (refusalShown || lastStartRefusal !== null);
  const tightText = view.kind === "tight" && view.text && switchCheck === null ? view.text : null;
  const previousTone = previousDecision === null ? "" : previousDecision.outcome === "refuse" && !previousDecision.transient ? "text-rose-300"
    : previousDecision.outcome === "refuse" || previousDecision.outcome === "admit_watched" ? "text-orange-300" : "text-cyan-300";
  // One notice shows above the tabs, on one line; Fit check lists them all, one at a time.
  const notices = byRank([
    ...ownNotices,
    stopReason && { id: "policy-stop", rank: NOTICE_RANK.policyStop, label: "Policy stop", text: `${stopSource(stopReason)}: ${stopReason.headline}`, tone: "text-orange-300" },
    stopping && { id: "stopping", rank: NOTICE_RANK.stopping, label: "Stopping", text: stopping, tone: "text-orange-300", role: "status" as const },
    previous && {
      id: "previous", rank: NOTICE_RANK.previous, label: "Previous configuration", tone: previousTone,
      text: previousDecision ? `${PREVIOUS_CONTEXT}: ${previousDecision.headline}` : "",
      actions: <button type="button" onClick={onStartPrevious} disabled={busy} className={COMPACT_BUTTON}>Start the previous configuration</button>,
    },
    tightText && { id: "tight", rank: NOTICE_RANK.tight, label: "Tight", text: tightText, tone: "text-zinc-400" },
    ...notes.map((text, i) => ({ id: `note-${i}`, rank: NOTICE_RANK.admitted, label: `Note ${i + 1}`, text, tone: "text-zinc-400" })),
  ]);
  fitContent = (
    <>
      <NoticeList notices={notices} slotId={actingNotice(notices, notices[0])?.id ?? null} />
      <FitPanels panels={panels} controls={controls} controlsMarked={controlsMarked} controlsInvalid={controlsInvalid} />
      {fit}
    </>
  );

  return (
    <section aria-label="Top card" className="flex h-full min-h-0 flex-col gap-2 overflow-hidden rounded-xl border border-zinc-800 bg-zinc-800/40 p-3 short:gap-1 short:px-2 short:py-1.5">
      {running && (
        <div className="flex shrink-0 items-center justify-between gap-2 rounded-lg border border-cyan-800/40 bg-cyan-500/5 px-3 py-1 short:py-0 text-xs">
          {(() => {
            const text = `${running.phase === "starting" && running.readiness != null ? READINESS_UNKNOWN : "Running"}: ${running.model} · ${running.endpoint}`;
            return <span className={`${running.phase === "starting" && running.readiness != null ? "text-orange-300" : "text-cyan-300"} min-w-0 truncate`} title={text}>{text}</span>;
          })()}
          <div className="flex shrink-0 items-center gap-3">
            <button type="button" onClick={onClearSelection} className={`${LINK_BUTTON} whitespace-nowrap`}>Back to the running server</button>
            {running.owner !== "external" && (
              <button type="button" onClick={onStop} disabled={busy || stopping !== null} className={STRIP_STOP_BUTTON}>Stop</button>
            )}
          </div>
        </div>
      )}
      {/* The header is the container its named save button and name field narrow in (`/header`). */}
      <div className="@container/header flex shrink-0 items-center justify-between gap-3">
        {/* When the row is narrow the unsaved fields' names give way first, then the crumb, badge and file
            name, then the name, then the kind and format; the unsaved count, outside the boxes that cut
            them, never does. */}
        <div className="flex min-w-0 items-center gap-2">
          <div className="flex min-w-0 items-center gap-2 overflow-hidden">
            <span className="shrink-0 text-[10px] tracking-wider text-zinc-500">{kind === "preset" ? "PRESET" : "MODEL"}</span>
            <span className="flex min-w-0 items-center gap-2 overflow-hidden">
              <span className="min-w-0 shrink-[50] truncate rounded bg-zinc-800 px-1.5 text-[10px] tracking-wider text-zinc-400" title={card.label}>{card.label}</span>
              {badge !== null && <span data-badge className="min-w-0 shrink-[50] truncate px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-300" title={badge}>{badge}</span>}
              <span className="min-w-0 text-sm font-semibold truncate" title={kind === "preset" ? `${name} · ${card.config.model_path}` : card.config.model_path}>{name}</span>
              {kind === "preset" && <span className="min-w-0 shrink-[50] truncate text-[11px] text-zinc-500" title={card.config.model_path}>{fileName(card.config.model_path)}</span>}
            </span>
            <span className="shrink-0 px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-400">{format}</span>
          </div>
          <UnsavedLine changes={unsaved} />
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {saveActions}
          {view.kind === "not_measured" && switchCheck === null && stopping === null ? (
            <button type="button" onClick={() => onMeasure?.()} className="px-4 py-1.5 short:py-1 text-sm bg-sky-500 hover:bg-sky-400 text-zinc-950 rounded-lg font-semibold">
              Measure this model
            </button>
          ) : (
            <button type="button" onClick={onStart} disabled={startDisabled}
              className="px-4 py-1.5 short:py-1 text-sm bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 rounded-lg font-semibold">{startLabel}</button>
          )}
          {actionMenu}
        </div>
      </div>
      <div className="flex shrink-0 items-center gap-x-3 text-xs">
        <CheckState view={view} switchCheck={switchCheck} ifSwitch={ifSwitch} refusalShown={panelsShown} />
        {showsRecheck && (
          <button type="button" onClick={onRecheck} disabled={view.pending} className={`${LINK_BUTTON} shrink-0 whitespace-nowrap`}>{recheckLabel}</button>
        )}
        <RecheckSlot on={view.rechecking && view.kind !== "checking" && switchCheck === null} live />
        {view.checkedAt !== null && view.kind !== "checking" && switchCheck === null && (
          <span className="shrink-0 whitespace-nowrap text-[10px] text-zinc-500">{`Checked ${clockTime(view.checkedAt)}`}</span>
        )}
      </div>
      {notices.length > 0 && <NoticeSlot key={notices[0].id} notices={notices} hasFit onOpen={active !== "fit" ? () => onTab("fit") : undefined} />}
      <PanelTabs tabs={tabs} active={active} onTab={onTab} content={fieldContent} invalid={invalidTabs} onNeed={onNeed} />
    </section>
  );
}

/** How often the card's view is computed again without a queue change, so a transient answer
 *  turns into Can't check on time. */
const VIEW_TICK_MS = 5000;

const NO_VIEW: RowView = { kind: "no_info", text: "", context: null, rechecking: false, pending: false, checkedAt: null };

/** What a save writes: the selected preset, or `preset` when it names one (`update`), or a new
 *  preset named `name`; `asDefault` then makes the preset written the auto-start default, `proceed`
 *  then takes the click that waited on the unsaved changes on to its row. */
type SaveTarget = { kind: "update"; preset?: { id: string; name: string }; asDefault?: boolean; proceed?: boolean }
  | { kind: "create"; name: string; asDefault?: boolean; proceed?: boolean };

type Confirmation = { action: "start" | "save" | "previous"; config: ServerConfig; save: SaveTarget | null; revision: number };

async function clearLogBeforeLaunch(): Promise<void> {
  try {
    await api.clearServerLog();
  } catch {
    // Log lines are scoped by server generation and sequence. A failed clear can leave old
    // history visible, and the new launch still records its own lines.
  }
}

/** The top card with its state: Start (a switch while a server Home
 *  can switch from runs), the bind confirmation, refusals, the restart preview and the save
 *  buttons. The card's check is the queue's `"top"` entry. An Options edit is passed to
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
  /** The open tab, which Home keeps per selection; without it, the card keeps its own. */
  tab?: ServerTab;
  onTab?(tab: ServerTab): void;
  onNeed?: OnNeed;
  /** The header's ⋯ menu items; none hides the menu. */
  menu?: MenuItem[];
  /** The launch-scope controls, when the caller has listed them already; else the card lists them. */
  groups?: ControlGroup[];
  /** The configuration the card showed before the panel's edits, which the unsaved changes are
   *  counted from; without it, the configuration the card came with. */
  saved?: ServerConfig | null;
  /** Told the labels of the unsaved changes on the row `rowId` whenever they change. */
  onUnsaved?(rowId: string, changes: string[]): void;
  /** Use another port, on the card of a server ion does not manage (`TopCardViewProps.onAnotherPort`). */
  onAnotherPort?(): void;
  /** Back to the running server, which Home asks about first when changes are unsaved; without it,
   *  `onClearSelection`, which is also how a start clears the selection. */
  onBack?(): void;
  /** Save as new… or Save as preset… made the preset `id` from the configuration of `from`, the row
   *  the panel showed at the click: Home reads the presets again and selects the new one if the panel
   *  still shows that row and no click waits. Without it, `onSaved`. */
  onCreated?(id: string, from: string): void;
  /** A click on another row waits on the unsaved changes: the panel asks to save them first
   *  (`onProceed` once saved), to discard them (`onProceed`) or to stay (`onCancel`). A save already
   *  under way at the click answers the question by itself (`onEditsSaved`). */
  leaving?: { onProceed(): void; onCancel(): void; onEditsSaved(): void } | null;
  /** The delete the models pane asks the panel to confirm, on the notice slot. */
  deletion?: DeleteConfirmation | null;
  /** Told whether a question of the card's own (the bind confirmation) waits on a click, whenever
   *  that changes, and false once the card unmounts: Home shows the card over the download form then. */
  onAsking?(asking: boolean): void;
  /** Set as auto-start default from a row's menu: done once per `n`, if the panel shows `rowId`. */
  setDefault?: { rowId: string; n: number } | null;
}): JSX.Element {
  const { card, queue, signIn, signInConfig, onConfigChange, onSaved, onClearSelection, onServersChanged, menu = [], groups: givenGroups, onUnsaved, leaving = null } = props;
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
  // was made from or the one last passed to onConfigChange. The running card edits its row's
  // configuration when Home gives it one.
  const cardConfig = card.kind === "config" ? card.config : card.kind === "running" ? card.config ?? null : null;
  const cardKey = cardConfig ? stableKey(cardConfig) : "";
  const rowId = card.kind === "empty" || cardConfig === null ? null : card.rowId;
  const setupName = card.kind === "config" ? card.setupName : card.kind === "running" ? card.setupName ?? null : null;
  const presetId = rowId === null ? null : setupId(rowId);
  // A preset becomes the default as it is; a model row's configuration is saved as a preset first,
  // its own auto-start preset, so a model whose own preset is the default already offers it no more.
  const modelPath = cardConfig?.model_path ?? null;
  const canSetDefault = useAppStore((s) => presetId !== null ? s.defaultPresetId !== presetId && s.presets.some((p) => p.id === presetId)
    : rowId !== null && !(modelPath !== null && s.defaultPresetId !== null && ownAutoStartPreset(s.presets, modelPath)?.id === s.defaultPresetId));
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

  /** Drops the panel's own draft, and an edit still waiting to reach Home, then goes on: the row it
   *  goes to can be the running card of the same row, which would otherwise keep the draft. */
  const discardDraft = (then: () => void) => {
    if (editTimer.current !== null) clearTimeout(editTimer.current);
    editTimer.current = null;
    sent.current = null;
    currentRef.current = cardConfig;
    setEdit(null);
    then();
  };

  const [hasInvalid, reportValidity, invalidNames] = useInvalidFields();
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const inFlight = useRef(false);
  const [switchCheck, setSwitchCheck] = useState<{ headline: string } | null>(null);
  const [stopping, setStopping] = useState<string | null>(null);
  const [request, setRequest] = useState<"checking" | "starting" | null>(null);
  // ion's own server a switch replaces, while the switch runs: its phase is not the start's.
  const replacedId = useRef<number | null>(null);
  const [measureOpen, setMeasureOpen] = useState(false);
  // Connect a chat client's clicks for the server `id`: a new server's details are not in Fit check
  // until its first click. `chatSeen`: the click count Fit check last showed, across the card's remounts.
  const [chat, setChat] = useState<{ id: number; clicks: number } | null>(null);
  const chatSeen = useRef(0);
  const [stopNote, setStopNote] = useState<string | null>(null);
  // `follows`: it was set for a click that waited, and goes on with it to the clicked row.
  const [defaultNote, setDefaultNote] = useState<{ note: string | null; follows?: boolean } | null>(null);
  // A decision action whose Settings write met another writer's change to a field it sets: the
  // fields still to choose for, and those whose other value is kept.
  const [settingsConflictState, setSettingsConflict] = useState<{ action: DecisionAction; open: FieldConflict[]; theirs: string[] } | null>(null);
  // The note of a new default belongs to the row it was set on.
  // A pending Settings conflict belongs to the row it was met on: Use mine must not apply that
  // row's action to another one.
  useEffect(() => { setDefaultNote((n) => (n?.follows ? { note: n.note } : null)); setSettingsConflict(null); }, [rowId]);
  const [keyStatus, setKeyStatus] = useState<{ endpoint: string; status: CopyKeyStatus } | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  // A save made on the row `from` whose bind confirmation came when it could no longer be asked there:
  // said on whichever row shows, until the user has been back on that row (`back`) and left it, or
  // saves, starts or stops anything.
  const [notSaved, setNotSaved] = useState<{ text: string; from: string; back: boolean } | null>(null);
  useEffect(() => {
    setNotSaved((n) => (n === null ? null : n.from === rowId ? { ...n, back: true } : n.back ? null : n));
  }, [rowId]);
  useEffect(() => { if (saving || serverBusy) setNotSaved(null); }, [saving, serverBusy]);
  // The configuration `key` of the row `rowId`, which a preset just saved holds, until the presets are
  // read again. A click that waits on those edits, from during the save or since, goes on: nothing is
  // lost. An edit made since is in no preset, so it is asked about.
  const [savedEdits, setSavedEdits] = useState<{ rowId: string; key: string; asDefault: boolean } | null>(null);
  useLayoutEffect(() => {
    if (savedEdits === null || leaving === null || savedEdits.rowId !== rowId || savedEdits.key !== currentKey) return;
    setSavedEdits(null);
    if (savedEdits.asDefault) setDefaultNote((n) => n && { ...n, follows: true });
    leaving.onEditsSaved();
  }, [savedEdits, leaving, rowId, currentKey]);
  const presetsRead = useAppStore((s) => s.presets);
  useEffect(() => { setSavedEdits(null); }, [presetsRead]);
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

  // ion's own server `id` could not be stopped: said until that server has ended.
  const setStopError = (id: number, text: string) => {
    if (!serverEnded(useAppStore.getState().server, id)) patchOutcome({ rowId: cardRow, error: text, stopOf: id });
  };

  const revision = queue.revision();
  const answer = cardConfig !== null ? queue.answer("top") : null;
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
  // A pending Settings conflict holds an action worked out for this configuration: once the
  // configuration changes, Use mine must not apply it over the change.
  useEffect(() => { setSettingsConflict(null); }, [currentKey]);
  // A new server under way ends what the last Start left: the card shows that server starting.
  // The server a switch replaces stopping is no new server.
  const seenServer = useRef(server.id);
  useEffect(() => {
    if (server.phase === "stopped" || server.id === seenServer.current) return;
    seenServer.current = server.id;
    setRequest(null);
    patchOutcome(NO_START_OUTCOME);
  }, [server.id, server.phase, patchOutcome]);

  // The exit of the server ion last stopped, or started, as the card shows it.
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
  // Only an answer enables Start, in free ion too, where the top card is still checked: with none
  // yet (as right after an edit reaches the queue) the card shows Checking.
  const unanswered = card.kind === "config" && answer === null;
  const gated = cardGate(base, enabled && !unanswered, editPending || unanswered);
  const afterStart = withStartRefusal(gated.view, gated.canStart, startRefused ? refusal : null, checkOpts);
  const { view, canStart } = withGiveUp(afterStart.view, afterStart.canStart, giveUpShown ? giveUp : null);
  // While a server Home can switch from runs, the card's check is a replacing one: a preview of
  // the switch, which marks no Options field as an error and blocks no save.
  const target = switchTarget(server, signIn);
  const preview = card.kind !== "empty" && target !== null;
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
      model = status?.autostart?.preset_name ?? status?.model_id ?? "ion's auto-start preset";
    } else if (owner === "external") {
      model = status?.model_id ?? "A server ion does not manage";
    }
    const phase = owner === "managed" ? server.phase : null;
    const readiness = owner === "managed" ? readinessUnknown(server) : null;
    return { owner, model, endpoint, context, engine, keyStatus: keyStatus?.endpoint === endpoint ? keyStatus.status : null, phase, readiness };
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
  const canSave = !hasInvalid && !pathsBusy && currentConfirmation === null && !!current?.model_path && !gate.blocksSave;
  const kind = rowId !== null && setupId(rowId) !== null ? "preset" : "model";

  // What the panel's edits change from what the card showed, told to Home so a click elsewhere can ask first.
  const saved = props.saved ?? cardConfig;
  const unsaved = saved && current ? unsavedChanges(saved, current) : [];
  const unsavedKey = JSON.stringify([rowId, unsaved]);
  const onUnsavedRef = useRef(onUnsaved);
  onUnsavedRef.current = onUnsaved;
  useEffect(() => {
    const [row, changes] = JSON.parse(unsavedKey) as [string | null, string[]];
    if (row !== null) onUnsavedRef.current?.(row, changes);
  }, [unsavedKey]);
  // A question of the card's own waits on a click, told to Home so the download form never hides it.
  const asking = currentConfirmation !== null;
  const onAskingRef = useRef(props.onAsking);
  onAskingRef.current = props.onAsking;
  useEffect(() => { onAskingRef.current?.(asking); }, [asking]);
  useEffect(() => () => onAskingRef.current?.(false), []);
  // Where each invalid value sits, so the panel can say why Start and the saves wait.
  const invalidPlaces = [...invalidNames].map((name) => fieldPlace(name, groups));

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
          setConfirmation({ action: "start", config: { ...config }, save: null, revision: st.pathsRevision });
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
          patchOutcome({ rowId: row, error: ["ion could not check the switch, so nothing was stopped.", outcome.error].filter(Boolean).join(" ") });
          break;
        case "stop_failed": {
          const text = `ion could not stop the running server, so nothing was started: ${outcome.error}`;
          if (runningId !== null) setStopError(runningId, text);
          else patchOutcome({ rowId: row, error: text });
          break;
        }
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
        setConfirmation({ action: "previous", config: { ...prev.config }, save: null, revision: st.pathsRevision });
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

  // Stop ends the running server: the sign-in task's through Stop task, ion's own through its
  // Stop, the auto-start job through its service manager. A server ion does not manage has none.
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
      const text = errorText(e, "ion could not stop the server.");
      if (running.owner === "managed") setStopError(st.server.id, text);
      else setError(text);
    } finally {
      setStopNote(null);
      setServerBusy(false);
      onServersChanged();
    }
  };

  // Retry checks ion's own server again once its readiness is unknown: the same process, so it never
  // starts one. A refusal (its readiness is no longer unknown) is a note, kept only while the server
  // reports the same checks; any other failure an error.
  const [retrying, setRetrying] = useState(false);
  const [retryNote, setRetryNote] = useState<{ id: number; attempt: number; text: string } | null>(null);
  const retryingNow = useRef(false);
  const handleRetry = async () => {
    const st = useAppStore.getState();
    if (retryingNow.current || st.serverBusy || readinessUnknown(st.server) === null) return;
    const id = st.server.id;
    const attempt = st.server.readiness?.attempt ?? 1;
    retryingNow.current = true;
    setRetrying(true);
    setRetryNote(null);
    setError(null);
    try {
      await api.recheckServerReadiness(id);
    } catch (e) {
      const text = errorText(e, "ion could not check the server again.");
      if (errorCode(e) === "conflict") setRetryNote({ id, attempt, text });
      else setError(text);
    } finally {
      retryingNow.current = false;
      setRetrying(false);
    }
  };

  // A copy can wait up to ten seconds for the clipboard; clicks meanwhile start no second copy.
  const copyingKey = useRef(false);
  const handleCopyKey = async () => {
    if (running === null || copyingKey.current) return;
    copyingKey.current = true;
    const endpoint = running.endpoint;
    setError(null);
    try {
      setKeyStatus({ endpoint, status: await api.copyEngineKey() });
    } catch (e) {
      setError(errorText(e, "ion could not copy the API key."));
    } finally {
      copyingKey.current = false;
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
    setSettingsConflict(null);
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
      // Another window or program changed a field this action sets: nothing was written, and
      // each such field asks which value to keep.
      const conflict = settingsConflict(e);
      if (conflict) setSettingsConflict({ action, open: conflict.conflicts, theirs: [] });
      else setError(errorText(e, "ion could not apply this change."));
    } finally {
      setServerBusy(false);
    }
  };

  /** Keep theirs or Use mine for one field of a decision action's Settings conflict. Once every
   *  field has a choice, the action applies again without the Settings patches of the fields
   *  whose other value is kept. */
  const chooseSettingsConflict = (field: FieldConflict, choice: "theirs" | "mine") => {
    const pending = settingsConflictState;
    if (pending === null) return;
    // The action would not run now: the choice waits, and the notice stays.
    const st = useAppStore.getState();
    if (st.serverBusy || st.pathsBusy) return;
    const theirs = choice === "theirs" ? [...pending.theirs, conflictKey(field)] : pending.theirs;
    const open = pending.open.filter((other) => conflictKey(other) !== conflictKey(field));
    if (open.length > 0) {
      setSettingsConflict({ ...pending, open, theirs });
      return;
    }
    setSettingsConflict(null);
    const patch = pending.action.patch.filter((p) => !p.field.startsWith("settings/")
      || !theirs.includes(patchConflictKey(p.field.slice("settings/".length))));
    void handleAction({ ...pending.action, patch });
  };

  /** Writes the panel's configuration as `target` says. True once it is saved (and, for a new
   *  default, set); false when it waits on a bind confirmation, was refused or failed. A confirmation
   *  the panel can no longer ask, as it shows another row or configuration, is not kept for later: the
   *  panel says that nothing was saved. */
  const writePreset = async (target: SaveTarget, confirmed = false): Promise<boolean> => {
    if (current === null || rowId === null) return false;
    const st = useAppStore.getState();
    if (st.pathsBusy || savingRef.current) return false;
    if (confirmed && currentConfirmation?.action !== "save") return false;
    const name = target.kind === "update" ? target.preset?.name ?? setupName ?? "" : target.name.trim();
    if (!name) {
      setError("A preset needs a name.");
      return false;
    }
    const id = target.kind === "update" && target.preset ? target.preset.id : setupId(rowId);
    if (target.kind === "update" && id === null) return false;
    const config = current;
    const key = decisionKey;
    const configKey = currentKey;
    savingRef.current = true;
    setSaving(true);
    patchOutcome({ refusal: null, error: null });
    if (target.asDefault) setDefaultNote(null);
    try {
      const outcome = target.kind === "update"
        ? await api.updatePreset(id!, name, config.model_path, config.host, config.port, config, confirmed)
        : await api.createPreset(name, config.model_path, config.host, config.port, config, confirmed);
      if (isBindConfirmation(outcome)) {
        const now = useAppStore.getState();
        if (rowRef.current === rowId && currentRef.current !== null && stableKey(currentRef.current) === configKey
          && !now.pathsBusy && now.pathsRevision === st.pathsRevision) {
          setConfirmation({ action: "save", config: { ...config }, save: target, revision: st.pathsRevision });
        } else {
          setNotSaved({ text: bindNotSavedText(name, config.host, config.port, setupName ?? fileName(config.model_path), target.asDefault), from: rowId, back: false });
        }
        return false;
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
        return false;
      }
      setConfirmation(null);
      if (target.asDefault) {
        try {
          const saved = await api.setDefaultPreset(target.kind === "create" ? outcome.id : id!);
          setDefaultNote({ note: saved.note });
        } catch (e) {
          setError(`Could not set the auto-start default. ${errorText(e, "Try again.")}`);
          onSaved();
          return false;
        }
      }
      // A new preset holds the configuration of the row it was saved from (`rowId`, as at the click):
      // the panel moves to it while it shows that row, unless a click waits.
      if (target.kind === "create" && !target.asDefault && !target.proceed && props.onCreated) props.onCreated(outcome.id, rowId);
      else onSaved();
      if (target.proceed) props.leaving?.onProceed();
      else setSavedEdits({ rowId, key: configKey, asDefault: target.asDefault === true });
      return true;
    } catch (e) {
      setError(errorText(e, "ion could not save this preset."));
      return false;
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };
  /** Save to "name": always the selected preset. */
  const handleUpdate = (proceed = false) => writePreset({ kind: "update", proceed });
  /** Save as new… or Save as preset…: always a new preset. */
  const handleCreate = (name: string, proceed = false) => writePreset({ kind: "create", name, proceed });

  const handleSetDefault = async () => {
    const st = useAppStore.getState();
    if (st.pathsBusy || st.pathsRevision !== pathsRevision || savingRef.current) return;
    if (presetId === null) {
      // A model row: its configuration becomes the default as the model's auto-start preset, written
      // over when the model has one, else made.
      if (current === null) return;
      const own = ownAutoStartPreset(st.presets, current.model_path);
      if (own && st.defaultPresetId === own.id) return;
      await writePreset(own ? { kind: "update", preset: { id: own.id, name: own.name }, asDefault: true } : { kind: "create", name: autoStartName(current.model_path), asDefault: true });
      return;
    }
    if (st.defaultPresetId === presetId || !st.presets.some((p) => p.id === presetId)) return;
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

  // A row menu's Set as auto-start default runs the panel's own. Home selects the row in the same
  // update that asks, so the first render with the request shows that row, or the request lapses.
  // A panel mounted anew takes the request it finds as done.
  const defaultsDone = useRef(props.setDefault?.n ?? 0);
  useEffect(() => {
    const request = props.setDefault;
    if (!request || request.n === defaultsDone.current) return;
    defaultsDone.current = request.n;
    if (request.rowId === rowId) void handleSetDefault();
  });

  const handleRecheck = () => queue.recheck("top");

  const isMlx = platform?.engine === "mlx";
  const isLlama = platform?.engine === "llamacpp";
  const hostMarked = !!marks.host && tone === "error";
  const checkedPreset = check?.launch?.preset;
  const sourcePending = editPending || unanswered || hasInvalid || pending || answer?.revision !== revision;
  const presetSelected = current?.preset_id != null;

  // The open tab: Home's, else the card's own; one the card lacks shows its first tab.
  const [ownTab, setOwnTab] = useState<ServerTab>(card.kind === "running" ? "live" : "basics");
  const requestedTab = props.tab ?? ownTab;
  const onTab = props.onTab ?? setOwnTab;
  const requestsShown = owner === "managed" && server.launch?.engine === "llamacpp" && server.phase === "ready";
  const unknownGap = readinessUnknown(server);
  const stage = startStage(server.phase, request, replacedId.current !== null && replacedId.current === server.id, unknownGap !== null);
  const progress = stage !== null && stage !== "ready" ? <StartProgress stage={stage} /> : null;
  // Live: on the running card, its start progress, serving diagnostics and request values; on a
  // configuration card, the running server's request values while ion's own server runs. None:
  // no Live tab.
  const diagnosticsShown = owner === "managed" && engine === "llamacpp";
  const live = card.kind === "running" ? (progress !== null || diagnosticsShown || requestsShown ? (
    <>
      {progress}
      {diagnosticsShown && <ServingDiagnostics />}
      {requestsShown && <RequestObservations serverId={server.id} />}
    </>
  ) : null) : requestsShown ? <RequestObservations serverId={server.id} /> : null;
  const tab = shownTab(panelTabs(card, engine, live !== null), requestedTab);
  // The fields' rows, the advanced groups and placement, reset per row, paths and engine as one
  // panel; the engine's supported options are read once, when a tab that needs them first opens.
  const panelKey = JSON.stringify([card.kind === "running" ? `running:${rowId ?? ""}` : rowId ?? card.kind, pathsRevision, engine]);
  const [advancedFor, setAdvancedFor] = useState<string | null>(null);
  if (current !== null && (tab === "runtime" || tab === "generation" || tab === "placement") && advancedFor !== panelKey) setAdvancedFor(panelKey);
  const advancedProps = {
    value: current?.advanced, onChange: (advanced: AdvancedOptions | null) => editConfig({ advanced }),
    onValidity: reportValidity, disabled: locked, preset: checkedPreset, sourcePending, presetSelected,
  };
  const advanced = useAdvanced(advancedProps, { enabled: advancedFor === panelKey, reload: panelKey });

  const basics = current === null ? null : (
    <div className="space-y-3 short:space-y-1">
      {canSetDefault && (
        <button type="button" onClick={handleSetDefault} disabled={pathsBusy || saving || (presetId === null && !canSave)} className={SECONDARY_BUTTON}>
          Set as auto-start default
        </button>
      )}
      {isLlama && <IonDefaultsNotice />}
      {marks.model_path && <div className={`text-[10px] ${tone === "error" ? "text-rose-400" : "text-zinc-400"}`}>{marks.model_path}</div>}
      <div className="text-[11px] text-zinc-500">Connection · needs restart</div>
      <div className="grid grid-cols-2 gap-3">
        <div>
          <label htmlFor="top-card-host" className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">Host</label>
          <input id="top-card-host" type="text" value={current.host} onChange={(e) => editConfig({ host: e.target.value })}
            disabled={locked} aria-invalid={hostMarked}
            className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs mono disabled:opacity-50 ${hostMarked ? "border-rose-500/50" : "border-zinc-800"}`} />
          {marks.host && <div className={`text-[10px] mt-1 ${hostMarked ? "text-rose-400" : "text-zinc-400"}`}>{marks.host}</div>}
          <ValueOrigin field="host" configured preset={checkedPreset} pending={sourcePending} presetSelected={presetSelected} />
        </div>
        <div>
          <label htmlFor={PORT_FIELD_ID} className="text-[11px] text-zinc-400 block mb-1.5 short:mb-0.5">Port</label>
          <IntField id={PORT_FIELD_ID} name="port" bounds={PORT} value={current.port} onChange={(port) => { if (port !== null) editConfig({ port }); }}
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
    </div>
  );
  const advancedShown = current !== null && (isLlama || isMlx);
  const fields = {
    basics,
    runtime: advancedShown ? <RuntimeFields {...advancedProps} advanced={advanced} placement={false} /> : null,
    generation: advancedShown ? <GenerationFields {...advancedProps} advanced={advanced} /> : null,
    placement: advancedShown ? <PlacementGroupFields {...advancedProps} advanced={advanced} /> : null,
  };

  const model = current ? models.find((m) => m.path === current.model_path) : undefined;
  const exitShown = exit !== null && exit.id === server.id && server.phase === "stopped" ? exit.view : null;
  const shownError = [error ?? server.stop_error, exitError && `Server exit details unavailable. ${exitError}`]
    .filter(Boolean).join(" ");

  const exitText = exitShown?.kind === "failed" ? `The server stopped: ${exitShown.reason}. The server log below has its last lines.` : null;
  // The panel shows one of these at a time, on one line; Fit check lists them all.
  const notices: Notice[] = [];
  if (currentConfirmation) {
    const action = currentConfirmation.action === "save" ? "save" : "start";
    notices.push({
      id: "bind", rank: NOTICE_RANK.bind, label: "Network access", tone: "text-orange-200", role: "alert",
      text: bindText(action, currentConfirmation.config.host, currentConfirmation.config.port),
      actions: (
        <BindActions action={action} busy={serverBusy || saving}
          onConfirm={() => {
            if (currentConfirmation.action === "start") void handleStart(true);
            else if (currentConfirmation.action === "previous") void startPrevious(true);
            else if (currentConfirmation.save) void writePreset(currentConfirmation.save, true);
          }}
          onCancel={() => setConfirmation(null)} />
      ),
    });
  }
  // After the bind confirmation, whose Confirm is what a Save just made waits on.
  if (leaving && unsaved.length > 0 && current !== null) {
    const name = kind === "preset" && setupName !== null ? setupName : fileName(current.model_path);
    const discardAndCancel = (
      <>
        <button type="button" onClick={() => discardDraft(leaving.onProceed)} className={COMPACT_BUTTON}>Discard</button>
        <button type="button" onClick={leaving.onCancel} className={COMPACT_BUTTON}>Cancel</button>
      </>
    );
    notices.push({
      id: "unsaved", rank: NOTICE_RANK.unsaved, label: "Unsaved changes", tone: "text-orange-300", role: "alert",
      text: `${unsavedCount(unsaved.length)} to ${name}`,
      actions: kind === "preset" ? (
        <>
          <button type="button" onClick={() => void handleUpdate(true)} disabled={!canSave || saving || serverBusy} className={COMPACT_BUTTON}>Save</button>
          {discardAndCancel}
        </>
      ) : (
        <SaveActions compact kind="model" name={null} canSave={canSave && !saving && !serverBusy} onUpdate={() => {}} onCreate={(name) => void handleCreate(name, true)}>
          {discardAndCancel}
        </SaveActions>
      ),
    });
  }
  if (props.deletion) notices.push(deleteNotice(props.deletion));
  for (const field of settingsConflictState?.open ?? []) {
    notices.push({
      id: `settings-conflict-${conflictKey(field)}`, rank: NOTICE_RANK.bind, label: "Settings changed elsewhere", tone: "text-orange-300", role: "alert",
      text: `Nothing was saved: another window or program changed ${conflictLabel(field)} in Settings. Theirs: ${conflictValue(field.theirs)}; yours: ${conflictValue(field.yours)}.`,
      actions: (
        <>
          <button type="button" onClick={() => chooseSettingsConflict(field, "theirs")} disabled={serverBusy || pathsBusy} className={COMPACT_BUTTON}>Keep theirs</button>
          <button type="button" onClick={() => chooseSettingsConflict(field, "mine")} disabled={serverBusy || pathsBusy} className={COMPACT_BUTTON}>Use mine</button>
        </>
      ),
    });
  }
  if (shownError) notices.push({ id: "error", rank: NOTICE_RANK.error, label: "Error", text: shownError, tone: "text-rose-400", role: "alert" });
  // A save a launch policy refused: its panel is in Fit check, which the notice line opens.
  if (saveRefused) notices.push({ id: "save-refused", rank: NOTICE_RANK.error, label: "Not saved", text: refusal!.decision.headline ? `Not saved: ${refusal!.decision.headline}` : "Not saved: a launch policy refused it.", tone: "text-rose-400", role: "alert" });
  if (notSaved) notices.push({ id: "not-saved", rank: NOTICE_RANK.error, label: "Not saved", text: notSaved.text, tone: "text-rose-400", role: "alert" });
  if (exitText) notices.push({ id: "exit", rank: NOTICE_RANK.exit, label: "Server exit", text: exitText, tone: "text-rose-400", role: "alert" });
  if (stopNote) notices.push({ id: "stop-note", rank: NOTICE_RANK.stopping, label: "Stopping", text: stopNote, tone: "text-orange-300", role: "status" });
  if (card.kind === "running" && owner === "managed" && unknownGap !== null) {
    notices.push({ id: "readiness", rank: NOTICE_RANK.readiness, label: "Readiness", text: READINESS_TEXT[unknownGap], tone: "text-orange-300", role: "status" });
  }
  if (retryNote !== null && retryNote.id === server.id && retryNote.attempt === (server.readiness?.attempt ?? 1) && server.phase === "starting") {
    notices.push({ id: "retry", rank: NOTICE_RANK.error, label: "Retry", text: retryNote.text, tone: "text-orange-300", role: "status" });
  }
  if (card.kind !== "running" && progress) notices.push({ id: "progress", rank: NOTICE_RANK.progress, label: "Start progress", text: "", tone: "", line: progress });
  if (defaultNote) notices.push(defaultSavedNotice(defaultNote.note));
  if (exitShown?.kind === "stopped") notices.push({ id: "stopped", rank: NOTICE_RANK.stopped, label: "Stopped", text: "Stopped.", tone: "text-zinc-400" });
  if (invalidPlaces.length > 0) {
    const waits = card.kind === "running" ? "Saving waits" : "Start and saving wait";
    notices.push({
      id: "invalid", rank: NOTICE_RANK.invalid, label: "Invalid value", tone: "text-rose-400",
      text: `${waits} for ${invalidPlaces.length === 1 ? "a valid value" : "valid values"}: ${invalidPlaces.map((p) => `${p.label} (${TAB_LABELS[p.tab]})`).join(", ")}`,
    });
  }

  const restartShown = cardConfig !== null && target === "managed" && check !== null && restartDiff(server.launch, check.launch) !== null;
  const modelContext = view.kind === "no_info" && card.kind === "config" && model?.context_length != null ? `Model context: ${tokens(model.context_length)} tokens` : null;
  // Below Fit check's panels, on one line whatever it holds: the model's context, then the note, cut short.
  const fit = current !== null && (
    <div className="flex min-w-0 items-baseline gap-3">
      {modelContext && <p className="shrink-0 whitespace-nowrap text-xs text-zinc-400">{modelContext}</p>}
      <FullText text="Override sources describe the values in this form. Extra arguments can change the effective settings." className="text-[11px] text-zinc-500" />
    </div>
  );
  const controls = current !== null && groups.length > 0 ? (
    <ExtensionControlsView bounded groups={groups} values={current.extensions} onChange={(extensions) => editConfig({ extensions })}
      onValidity={reportValidity} disabled={locked} marks={marks} tone={tone} invalid={invalidNames} />
  ) : undefined;

  return (
    <TopCardView
      key={panelKey}
      card={card}
      kind={kind}
      view={view}
      decision={decision}
      canStart={startable}
      format={engine === "mlx" ? "MLX" : "GGUF"}
      badge={current ? badgeLabel(groups, current.extensions) : null}
      fields={fields}
      fit={fit}
      measure={view.kind === "not_measured" && measureOpen ? <MeasurePanel text={view.text} /> : undefined}
      restart={restartShown ? <RestartPreview check={check} running={server.launch} /> : undefined}
      controls={controls}
      controlsMarked={Object.keys(marks).some((field) => field.startsWith("extensions/"))}
      controlsInvalid={invalidPlaces.some((p) => p.tab === "fit")}
      invalidTabs={[...new Set(invalidPlaces.map((p) => p.tab))]}
      unsaved={unsaved}
      notices={notices}
      live={live}
      tab={tab}
      onTab={onTab}
      onNeed={props.onNeed}
      menu={menu}
      running={running}
      switchCheck={switchCheck}
      stopping={stopping}
      previous={previous?.config ?? null}
      previousDecision={previous?.decision ?? null}
      lastStartRefusal={lastStartRefusal}
      onStart={() => void handleStart()}
      onStop={() => void handleStop()}
      onRetry={() => void handleRetry()}
      retrying={retrying}
      onRecheck={handleRecheck}
      onAction={(action) => void handleAction(action)}
      onStartPrevious={() => void startPrevious()}
      onUpdate={() => void handleUpdate()}
      onCreate={(name) => void handleCreate(name)}
      onCopyKey={() => void handleCopyKey()}
      onChatError={(message) => setError(message)}
      onClearSelection={props.onBack ?? onClearSelection}
      onAnotherPort={props.onAnotherPort}
      onMeasure={() => {
        // The measure text sits in Fit check: Measure opens it there.
        onTab("fit");
        setMeasureOpen(true);
      }}
      chatShown={chat?.id === server.id ? chat.clicks : 0}
      chatSeen={chatSeen}
      onChat={() => setChat((c) => chatClicked(c, server.id))}
      canSave={canSave}
      busy={serverBusy || saving}
      context={preview && startDecision === null ? RESTART_CONTEXT : undefined}
      stopReason={server.phase === "stopped" ? server.stop_reason ?? null : null}
    />
  );
}
