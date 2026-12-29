import type { Decision, LaunchCheck, ServerConfig, ServerState, SignInServer } from "../api/tauri";
import type { StartRefusal } from "../store/appStore";
import { proposalHints, restartDiff } from "./fieldStates";
import { switchTarget, type TopCard } from "./homeModel";
import { checkKey } from "./launchCheck";
import { fieldMarks, optionsGate } from "./launchPolicy";
import { rowState, startEnabled, type CheckAnswer, type RowView } from "./rowState";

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

/** What a refusal says as an error, where the card's check cannot show it: `what` did not happen. */
export function refusedText(what: string, decision: Decision): string {
  return `${what}: ${decision.headline || "a launch policy refused it."}`;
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

const NO_VIEW: RowView = { kind: "no_info", text: "", context: null, rechecking: false, pending: false, checkedAt: null };

/** What the top card shows of its check, and what Start, the saves and the restart preview wait on,
 *  read from one render's values. */
export function cardCheck(input: {
  card: TopCard;
  /** The configuration the card edits, as Home holds it; null for a card that edits none. */
  cardConfig: ServerConfig | null;
  /** That configuration with the panel's own edits, which `editPending` says Home does not hold yet. */
  current: ServerConfig | null;
  editPending: boolean;
  hasInvalid: boolean;
  /** The queue's answer for "top", whether its next check is under way, and the queue's revision. */
  answer: CheckAnswer | null;
  pending: boolean;
  revision: string;
  now: number;
  checksLaunches: boolean;
  /** The refusal of the last Start or save, whatever configuration it answered. */
  refusal: StartRefusal | null;
  /** The refusal for now that still shows, or null. */
  giveUp: GiveUp | null;
  server: ServerState;
  signIn: SignInServer | null;
  pathsBusy: boolean;
  pathsRevision: number;
  settingsRevision: number;
  /** The network access question that waits on a click, or null. */
  currentConfirmation: object | null;
}) {
  const {
    card, cardConfig, current, editPending, hasInvalid, answer, pending, revision, now, checksLaunches, refusal,
    giveUp, server, signIn, pathsBusy, pathsRevision, settingsRevision, currentConfirmation,
  } = input;
  // A Start's or a save's refusal shows while the configuration, paths and Settings are those it
  // answered; a server stopping (a switch's stop) does not hide it. A Start's refusal is the
  // card's state until a newer answer for "top" arrives, and stays shown under its own heading
  // until the user acts (selects another row, edits Options or starts); a save's only fills the
  // refusal panel.
  const decisionKey = checkKey(current ?? { model_path: "", host: "", port: 0 }, `${pathsRevision}:${settingsRevision}`);
  const startRefused = !editPending && refusalApplies(refusal, decisionKey, answer);
  const saveRefused = refusal !== null && !refusal.fromStart && refusal.key === decisionKey;
  const startDecision = startRefused || saveRefused ? refusal!.decision : null;
  const lastStartRefusal = !editPending && refusal !== null && refusal.fromStart && refusal.key === decisionKey ? refusal.decision : null;

  const checkOpts = { checksLaunches, revision, now };
  const base = card.kind === "config" ? rowState(answer, { ...checkOpts, pending }) : NO_VIEW;
  const enabled = card.kind === "config" && startEnabled(answer, checkOpts);
  // Only an answer enables Start, in free ion too, where the top card is still checked: with none
  // yet (as right after an edit reaches the queue) the card shows Checking.
  const unanswered = card.kind === "config" && answer === null;
  const gated = cardGate(base, enabled && !unanswered, editPending || unanswered);
  const afterStart = withStartRefusal(gated.view, gated.canStart, startRefused ? refusal : null, checkOpts);
  const { view, canStart } = withGiveUp(afterStart.view, afterStart.canStart, giveUp);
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

  const startable = canStart && !hasInvalid && !pathsBusy && currentConfirmation === null && !!current?.model_path;
  const canSave = !hasInvalid && !pathsBusy && currentConfirmation === null && !!current?.model_path && !gate.blocksSave;
  const sourcePending = editPending || unanswered || hasInvalid || pending || answer?.revision !== revision;
  const restartShown = cardConfig !== null && target === "managed" && check !== null && restartDiff(server.launch, check.launch) !== null;

  return {
    decisionKey, saveRefused, startDecision, lastStartRefusal, view, target, preview, check, decision, marks, tone, hints,
    startable, canSave, sourcePending, restartShown,
  };
}
