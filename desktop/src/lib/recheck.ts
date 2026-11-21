import type { HardwareInfo, LaunchRecheck, ServerState } from "../api/tauri";
import { BROWSER_TIMERS, type CheckTimers } from "./launchCheck";
import { stableKey } from "./launchPolicy";

/** How often an open launch form asks whether to check again, at most. */
export const RECHECK_INTERVAL_MS = 5000;
/** How often an open launch form reads the hardware for a change of cards or memory, while the
 *  recheck poll runs; once it stops, the hardware is read again only when the window regains
 *  focus. */
export const HARDWARE_INTERVAL_MS = 15000;

/** What the machine has, not what it is doing: cards, processor and installed memory. Free
 *  memory is left out, so a check runs again only when the hardware itself changes; free
 *  memory reaches the check through the providers' recheck tokens. */
export function hardwareRevision(hardware: HardwareInfo | null | undefined): string {
  if (!hardware) return "";
  return stableKey({
    gpus: (hardware.gpus ?? []).map((gpu) => [gpu.uuid, gpu.pci_bus_id, gpu.name, gpu.memory_total_bytes]),
    gpu: [hardware.gpu_name, hardware.gpu_memory_bytes, hardware.gpu_integrated],
    cpu: hardware.cpu_name,
    memory: Math.round(hardware.system_memory_gb),
  });
}

/** Changes when Herd starts or stops a server, not as one moves from loading to ready. */
export function serverRevision(server: Pick<ServerState, "id" | "phase">): string {
  return `${server.id}:${server.phase === "stopped" ? "stopped" : "running"}`;
}

export interface HardwareWatch {
  start(): void;
  /** Read every `intervalMs` while `on`, as while the recheck poll runs. */
  setPolling(on: boolean): void;
  /** Read once now, as when the window regains focus, unless a read is on its way. */
  wake(): void;
  stop(): void;
}

/** Reads the hardware at once, then every `intervalMs` only while polling is on, and reports
 *  each new `hardwareRevision`. A failed read keeps the revision. `stop` ends it and drops a
 *  read still on its way. */
export function createHardwareWatch(
  read: () => Promise<HardwareInfo>,
  onRevision: (revision: string) => void,
  intervalMs: number = HARDWARE_INTERVAL_MS,
  timers: CheckTimers = BROWSER_TIMERS,
): HardwareWatch {
  let timer: unknown = null;
  let generation = 0;
  let polling = false;
  let reading = false;
  let running = false;
  let revision: string | null = null;

  const schedule = () => {
    if (timer !== null) timers.clear(timer);
    timer = running && polling && !reading ? timers.set(run, intervalMs) : null;
  };
  const run = () => {
    if (timer !== null) timers.clear(timer);
    timer = null;
    reading = true;
    const mine = generation;
    const settle = (info: HardwareInfo | null) => {
      if (mine !== generation) return;
      reading = false;
      if (info) {
        const next = hardwareRevision(info);
        if (next !== revision) {
          revision = next;
          onRevision(next);
        }
      }
      schedule();
    };
    let promise: Promise<HardwareInfo>;
    try {
      promise = read();
    } catch {
      settle(null);
      return;
    }
    promise.then(settle, () => settle(null));
  };

  return {
    start() {
      this.stop();
      running = true;
      run();
    },
    setPolling(on) {
      polling = on;
      schedule();
    },
    wake() {
      if (running && !reading) run();
    },
    stop() {
      if (timer !== null) timers.clear(timer);
      timer = null;
      reading = false;
      running = false;
      generation += 1;
    },
  };
}

export interface RecheckPoller {
  start(): void;
  /** Ask once now, as when the window regains focus, unless an ask is on its way. */
  wake(): void;
  stop(): void;
}

/** Asks `fetch` at once, then every `intervalMs` while its answer says asking again can
 *  change anything, and reports each new key and each change of that answer (`onPoll`). A
 *  failed ask keeps the key; it asks again only if the last answer said to. Once polling has
 *  stopped, only `wake` asks again: a change nothing reports, such as a rebuilt engine, is
 *  then found when the reader returns to the window. `stop` ends it and drops an answer still
 *  on its way. */
export function createRecheckPoller(
  fetch: () => Promise<LaunchRecheck>,
  onKey: (key: string) => void,
  intervalMs: number = RECHECK_INTERVAL_MS,
  timers: CheckTimers = BROWSER_TIMERS,
  onPoll: (poll: boolean) => void = () => {},
): RecheckPoller {
  let timer: unknown = null;
  let generation = 0;
  let key: string | null = null;
  let poll = false;
  let asking = false;
  let running = false;

  const ask = () => {
    timer = null;
    asking = true;
    const mine = generation;
    const settle = (answer: LaunchRecheck | null) => {
      if (mine !== generation) return;
      asking = false;
      if (answer) {
        if (answer.key !== key) {
          key = answer.key;
          onKey(answer.key);
        }
        if (answer.poll !== poll) {
          poll = answer.poll;
          onPoll(poll);
        }
      }
      if (poll) timer = timers.set(ask, intervalMs);
    };
    let promise: Promise<LaunchRecheck>;
    try {
      promise = fetch();
    } catch {
      settle(null);
      return;
    }
    promise.then(settle, () => settle(null));
  };

  return {
    start() {
      this.stop();
      running = true;
      ask();
    },
    wake() {
      if (!running || asking) return;
      if (timer !== null) timers.clear(timer);
      ask();
    },
    stop() {
      if (timer !== null) timers.clear(timer);
      timer = null;
      asking = false;
      running = false;
      generation += 1;
    },
  };
}
