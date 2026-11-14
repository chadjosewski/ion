import type { Decision, ServerConfig } from "../api/tauri";
import { stableKey } from "./launchPolicy";

export const CHECK_DELAY_MS = 400;

export interface CheckTimers {
  set(run: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

export interface LaunchChecker {
  request(key: string, run: () => Promise<Decision>): void;
  cancel(): void;
}

const BROWSER_TIMERS: CheckTimers = {
  set: (run, ms) => setTimeout(run, ms),
  clear: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
};

interface Pending {
  key: string;
  run: () => Promise<Decision>;
}

/** Debounces checks and keeps at most one in flight; a check that arrives
 *  meanwhile waits, and a newer one replaces it. */
export function createLaunchChecker(
  onResult: (key: string, decision: Decision | null) => void,
  delayMs: number = CHECK_DELAY_MS,
  timers: CheckTimers = BROWSER_TIMERS,
): LaunchChecker {
  let timer: unknown = null;
  let waiting: Pending | null = null;
  let queued: Pending | null = null;
  let inFlight = false;
  let generation = 0;

  const start = (job: Pending) => {
    inFlight = true;
    const mine = generation;
    const settle = (decision: Decision | null) => {
      if (mine === generation) {
        onResult(job.key, decision);
        inFlight = false;
        const next = queued;
        queued = null;
        if (next) start(next);
      }
    };
    let promise: Promise<Decision>;
    try {
      promise = job.run();
    } catch {
      settle(null);
      return;
    }
    promise.then(settle, () => settle(null));
  };

  return {
    request(key, run) {
      if (timer !== null) timers.clear(timer);
      waiting = { key, run };
      timer = timers.set(() => {
        timer = null;
        const job = waiting;
        waiting = null;
        if (!job) return;
        if (inFlight) queued = job;
        else start(job);
      }, delayMs);
    },
    cancel() {
      if (timer !== null) timers.clear(timer);
      timer = null;
      waiting = null;
      queued = null;
      inFlight = false;
      generation += 1;
    },
  };
}

export function checkKey(config: ServerConfig, revision: string, replacingCurrent?: boolean): string {
  return stableKey({ config, revision, replacing: !!replacingCurrent });
}
