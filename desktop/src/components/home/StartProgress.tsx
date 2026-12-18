import type { JSX } from "react";
import type { ExitEvent, ServerPhase } from "../../api/tauri";

/** The steps a start shows on the top card, in order. */
export const START_STEPS = ["Checking fit", "Starting engine", "Loading model", "Ready"] as const;

/** Where a start is: its check (a switch's replacing check), the start request, the engine
 *  loading its model (`server://started`), or ready (`server://ready`). */
export type StartStage = "checking" | "starting" | "loading" | "ready";

/** The stage from Ion's server phase and the start the card has asked for (`request`, until the
 *  lifecycle events take over); null when no start is under way. While a switch replaces Ion's
 *  own server (`replaced`: the phase is that server's), the request is the stage. */
export function startStage(phase: ServerPhase, request: "checking" | "starting" | null, replaced = false): StartStage | null {
  if (replaced && request !== null) return request;
  if (phase === "ready") return "ready";
  if (phase === "starting") return "loading";
  if (phase === "stopping") return null;
  return request;
}

/** How the card shows a server's exit: a launch policy's stop with its recorded reason, the
 *  user's own Stop (whatever the exit code), or a failure with the exit message. */
export function exitView(evt: ExitEvent, stopRequested: boolean): { kind: "stopped" } | { kind: "policy_stop" } | { kind: "failed"; reason: string } {
  if (evt.stop_reason) return { kind: "policy_stop" };
  if (stopRequested) return { kind: "stopped" };
  return { kind: "failed", reason: evt.message };
}

const STAGE_STEP: Record<StartStage, number> = { checking: 0, starting: 1, loading: 2, ready: 3 };

/** The start's steps, on one line: the ones done, the one under way, and the ones still to come. */
export function StartProgress({ stage }: { stage: StartStage }): JSX.Element {
  const at = STAGE_STEP[stage];
  return (
    <ol role="status" aria-label="Start progress" className="flex min-w-0 shrink-0 items-center gap-x-3 overflow-hidden whitespace-nowrap text-xs">
      {START_STEPS.map((step, i) => {
        const done = i < at || stage === "ready";
        const current = i === at && stage !== "ready";
        return (
          <li key={step} className={`flex items-center gap-1.5 ${done ? "text-cyan-300" : current ? "text-orange-300" : "text-zinc-600"}`}>
            {done ? <span aria-hidden>✓</span> : current ? <span aria-hidden className="w-2 h-2 rounded-full bg-orange-400 animate-pulse" /> : <span aria-hidden>·</span>}
            <span>{step}</span>
            {i < START_STEPS.length - 1 && <span aria-hidden className="text-zinc-700">→</span>}
          </li>
        );
      })}
    </ol>
  );
}
