import type { Decision, ServerConfig, StartStatus } from "../api/tauri";
import { isBindConfirmation } from "./bindGuard";
import { errorText } from "./errorText";
import { isRefused } from "./launchPolicy";
import { TRANSIENT_GIVE_UP_MS } from "./rowState";

/** A switch checks, or starts, again this long after a transient refusal. */
export const SWITCH_RETRY_MS = 2000;

/** The time a switch's retries read and wait on. */
export interface LaunchClock {
  now(): number;
  sleep(ms: number): Promise<void>;
}

export const REAL_CLOCK: LaunchClock = {
  now: () => Date.now(),
  sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
};

export interface PresetLaunchApi {
  checkLaunch(config: ServerConfig, replacingCurrent: boolean): Promise<Decision>;
  stopServer(serverId: number): Promise<void>;
  /** Ends the sign-in task by the Stop task path and waits for its port to be free. */
  stopSignInServer(): Promise<void>;
  startServer(config: ServerConfig, confirmed?: boolean, presetId?: string | null): Promise<StartStatus>;
}

export type PresetLaunchOutcome =
  | { kind: "started" }
  | { kind: "confirm" }
  | { kind: "refused"; decision: Decision; previous: ServerConfig | null }
  | { kind: "check_failed"; error: string }
  | { kind: "stop_failed"; error: string }
  | { kind: "start_failed"; error: string; previous: ServerConfig | null };

export interface LaunchOptions {
  confirmed: boolean;
  loopback: boolean;
  /** Herd's own running server, which a switch stops. */
  runningId: number | null;
  /** What ran before the switch, offered back once something was stopped. */
  previous: ServerConfig | null;
  /** The saved setup started, recorded as the last used; null for none. */
  presetId?: string | null;
  clock?: LaunchClock;
  /** A transient refusal of the switch's check or Start, with its headline, before the next try. */
  onChecking?(headline: string): void;
  /** The running server is the sign-in task's: the switch stops it with Stop task. */
  signIn?: boolean;
  /** Called just before the switch stops the running server. */
  onStopping?(): void;
  /** Called once the stop is done, just before the switch's first Start. */
  onStarting?(): void;
}

/** Calls `attempt` until it gives something other than a transient refusal, every
 *  `SWITCH_RETRY_MS` and for at most `TRANSIENT_GIVE_UP_MS` from its first transient refusal;
 *  then the last transient refusal is the answer. */
async function retryTransient<T>(
  attempt: () => Promise<T>,
  transient: (answer: T) => Decision | null,
  clock: LaunchClock,
  onChecking: ((headline: string) => void) | undefined,
): Promise<T> {
  let first: number | null = null;
  for (;;) {
    const answer = await attempt();
    const refusal = transient(answer);
    if (refusal === null) return answer;
    first ??= clock.now();
    if (clock.now() - first >= TRANSIENT_GIVE_UP_MS) return answer;
    onChecking?.(refusal.headline);
    await clock.sleep(SWITCH_RETRY_MS);
  }
}

const isTransientRefusal = (d: Decision | null | undefined): d is Decision => d?.outcome === "refuse" && d.transient;

/** Launches a configuration. While a server Home can switch from runs (Herd's own, `runningId`,
 *  or the sign-in task's, `signIn`), it is a switch: a fresh replacing check first, so a refusal
 *  leaves the running server alone; then the stop; then the Start, whose own decision is the real
 *  one. Nothing restarts by itself: a failure after the stop offers `previous` back. */
export async function launchPreset(
  api: PresetLaunchApi,
  config: ServerConfig,
  opts: LaunchOptions,
): Promise<PresetLaunchOutcome> {
  const presetId = opts.presetId ?? null;
  const clock = opts.clock ?? REAL_CLOCK;
  // Ask before stopping an existing model. The backend's unconfirmed
  // remote-bind path has no process or server-state side effects.
  if (!opts.confirmed && !opts.loopback) {
    const preview = await api.startServer(config, undefined, presetId);
    if (isBindConfirmation(preview)) return { kind: "confirm" };
    if (isRefused(preview)) return { kind: "refused", decision: preview.decision, previous: null };
    return { kind: "started" };
  }
  if (opts.runningId == null && !opts.signIn) {
    const outcome = await api.startServer(config, opts.confirmed, presetId);
    if (isBindConfirmation(outcome)) return { kind: "confirm" };
    if (isRefused(outcome)) return { kind: "refused", decision: outcome.decision, previous: null };
    return { kind: "started" };
  }

  let decision: Decision | null;
  try {
    decision = await retryTransient(() => api.checkLaunch(config, true), (d) => (isTransientRefusal(d) ? d : null), clock, opts.onChecking);
  } catch (error) {
    return { kind: "check_failed", error: errorText(error, "Herd could not check this launch.") };
  }
  if (decision?.outcome === "refuse") return { kind: "refused", decision, previous: null };
  if (decision?.outcome !== "admit" && decision?.outcome !== "admit_watched") {
    return { kind: "check_failed", error: "The launch check returned no usable decision." };
  }

  opts.onStopping?.();
  try {
    if (opts.runningId != null) await api.stopServer(opts.runningId);
    else await api.stopSignInServer();
  } catch (e) {
    return { kind: "stop_failed", error: errorText(e, "Herd could not stop the running server.") };
  }

  // Something was stopped: from here on every failure offers the previous configuration back.
  const previous = opts.previous;
  opts.onStarting?.();
  let outcome: StartStatus;
  try {
    outcome = await retryTransient(
      () => api.startServer(config, opts.confirmed, presetId),
      (status) => (isRefused(status) && isTransientRefusal(status.decision) ? status.decision : null),
      clock,
      opts.onChecking,
    );
  } catch (e) {
    return { kind: "start_failed", error: errorText(e, "The server could not be started."), previous };
  }
  if (isBindConfirmation(outcome)) return { kind: "confirm" };
  if (isRefused(outcome)) return { kind: "refused", decision: outcome.decision, previous };
  return { kind: "started" };
}

/** Starts the previous configuration, recording `presetId` (the previous server's setup) as the
 *  last used. A non-loopback bind asks first (`confirm`) unless confirmed. */
export async function startPreviousConfig(
  api: Pick<PresetLaunchApi, "startServer">,
  previous: ServerConfig,
  confirmed: boolean,
  presetId: string | null = null,
): Promise<{ kind: "started" } | { kind: "confirm" } | { kind: "refused"; decision: Decision }> {
  const outcome = await api.startServer(previous, confirmed, presetId);
  if (isBindConfirmation(outcome)) return { kind: "confirm" };
  if (isRefused(outcome)) return { kind: "refused", decision: outcome.decision };
  return { kind: "started" };
}
