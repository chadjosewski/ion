import type { LaunchCheck, LaunchRecord } from "../api/tauri";

/** A transient refusal counts as Checking for this long, then as Can't check. */
export const TRANSIENT_GIVE_UP_MS = 30000;

/** The finding limit names Home gives a category. Providers set the first three, Herd's core the
 *  last two; any other limit name carries no category. */
export const RESERVED_LIMITS = ["unmeasured", "reduced_context", "checking_files", "provider_failure", "setup"] as const;

export type RowKind = "checking" | "fits" | "tight" | "doesnt_fit" | "not_measured" | "cant_check" | "setup" | "no_info";

/** A configuration's last check: its answer or its error, the trigger revision it was made for,
 *  when its 30 s give-up clock started (null while none runs: not transient, or checking files),
 *  and when it arrived. */
export interface CheckAnswer {
  check: LaunchCheck | null;
  error: string | null;
  revision: string;
  transientSince: number | null;
  checkedAt: number;
}

/** What a row or the top card shows for a configuration. `text` is the headline or finding text
 *  to show, empty when the state has none; `context` is the checked launch's context size. */
export interface RowView {
  kind: RowKind;
  text: string;
  context: number | null;
  rechecking: boolean;
  pending: boolean;
  checkedAt: number | null;
}

/** The kind and text of an answer, from `outcome`, `transient` and finding limit names only. */
function classify(answer: CheckAnswer | null, checksLaunches: boolean, now: number): { kind: RowKind; text: string } {
  const none: RowKind = checksLaunches ? "checking" : "no_info";
  if (answer === null) return { kind: none, text: "" };
  if (answer.error !== null) return { kind: "setup", text: answer.error };
  const check = answer.check;
  if (check === null) return { kind: none, text: "" };
  const finding = (limit: string) => check.findings.find((f) => f.limit === limit);
  const setup = finding("setup");
  if (setup) return { kind: "setup", text: setup.text || check.headline };
  const refusal = { kind: "doesnt_fit" as const, text: check.findings[0]?.text || check.headline };
  if (!checksLaunches) {
    return check.outcome === "refuse" && !check.transient ? refusal : { kind: "no_info", text: "" };
  }
  if (finding("provider_failure")) return { kind: "cant_check", text: check.headline };
  if (check.transient) {
    if (finding("checking_files")) return { kind: "checking", text: check.headline };
    // A transient answer whose run start is unknown has just begun.
    const age = answer.transientSince === null ? 0 : now - answer.transientSince;
    return { kind: age < TRANSIENT_GIVE_UP_MS ? "checking" : "cant_check", text: check.headline };
  }
  if (check.outcome === "refuse") {
    const unmeasured = finding("unmeasured");
    if (unmeasured) return { kind: "not_measured", text: unmeasured.text || check.headline };
    return refusal;
  }
  const reduced = finding("reduced_context");
  if (reduced) return { kind: "tight", text: reduced.text };
  return { kind: "fits", text: "" };
}

/** How a row shows its configuration's last check. `opts.revision` is the current trigger revision:
 *  an answer for another one is kept and marked rechecking. */
export function rowState(
  answer: CheckAnswer | null,
  opts: { checksLaunches: boolean; revision: string; now: number; pending?: boolean },
): RowView {
  const { kind, text } = classify(answer, opts.checksLaunches, opts.now);
  const check = answer?.error === null ? answer.check : null;
  return {
    kind,
    text,
    context: check ? contextOf(check) : null,
    rechecking: answer !== null && answer.revision !== opts.revision,
    pending: opts.pending ?? false,
    checkedAt: answer?.checkedAt ?? null,
  };
}

/** Start is enabled only by an answer for the current revision that fits, is tight, or, in free
 *  Herd, refuses nothing. */
export function startEnabled(
  answer: CheckAnswer | null,
  opts: { checksLaunches: boolean; revision: string; now: number },
): boolean {
  const view = rowState(answer, opts);
  return (view.kind === "fits" || view.kind === "tight" || view.kind === "no_info") && !view.rechecking;
}

/** The context size the launch record's `--ctx-size` words give; the last one wins, as for the engine.
 *  Null for 0, the engine's "take it from the model", whose figure the record does not hold. */
export function launchContext(launch: LaunchRecord | undefined): number | null {
  let context: number | null = null;
  for (const { words } of launch?.args ?? []) {
    for (let i = 0; i < words.length; i++) {
      if (words[i] === "--ctx-size") context = tokens(words[i + 1]) ?? context;
    }
  }
  return context === 0 ? null : context;
}

/** A checked launch's context size: from its launch record, else from an applied `ctx_size` proposal. */
export function contextOf(check: LaunchCheck): number | null {
  const fromLaunch = launchContext(check.launch);
  if (fromLaunch !== null) return fromLaunch;
  const applied = check.applied?.filter((p) => p.field === "ctx_size").at(-1);
  const proposed = tokens(applied?.values[0]);
  return proposed === 0 ? null : proposed;
}

function tokens(word: string | undefined): number | null {
  return word !== undefined && /^\d+$/.test(word) ? Number(word) : null;
}
