import type { LaunchCheck, ServerConfig } from "../api/tauri";
import { errorText } from "./errorText";
import { BROWSER_TIMERS, checkKey, type CheckTimers } from "./launchCheck";
import type { CheckAnswer } from "./rowState";

/** A transient answer is checked again after this long. */
export const RECHECK_TRANSIENT_MS = 2000;

export interface QueueApi {
  check(config: ServerConfig, replacingCurrent: boolean): Promise<LaunchCheck>;
}

export interface CheckQueue {
  setConfigs(entries: { id: string; config: ServerConfig }[]): void;
  setRevision(revision: string, replacingCurrent: boolean): void;
  /** The revision setRevision last received ("" before the first call). */
  revision(): string;
  recheck(id: string): void;
  /** While held, no new check starts; the check in flight finishes. */
  hold(held: boolean): void;
  /** Resolves once no `api.check` call is in flight and the queue starts none (held, or nothing
   *  queued), at once when none is. A call for an entry since removed still counts. */
  idle(): Promise<void>;
  answer(id: string): CheckAnswer | null;
  pending(id: string): boolean;
  subscribe(listener: () => void): () => void;
  stop(): void;
}

interface Entry {
  config: ServerConfig;
  /** The form part of `checkKey`: the configuration and whether the check replaces the running server. */
  formKey: string;
}

interface Kept {
  formKey: string;
  answer: CheckAnswer;
}

const CHECK_FAILED = "Herd could not check this launch.";

/** Checks Home's configurations one `check_launch` at a time and keeps each one's last answer
 *  under its form key. `priority` is the id checked first (the top card). */
export function createCheckQueue(
  api: QueueApi,
  now: () => number,
  priority?: string,
  timers: CheckTimers = BROWSER_TIMERS,
): CheckQueue {
  let order: string[] = [];
  const entries = new Map<string, Entry>();
  const answers = new Map<string, Kept>();
  const pendingIds = new Set<string>();
  const retries = new Map<string, unknown>();
  const listeners = new Set<() => void>();
  let queue: string[] = [];
  let currentRevision = "";
  let replacing = false;
  let held = false;
  let stopped = false;
  /** The `api.check` call in flight, whichever entry it was for: its entry may since be gone. */
  let inFlight: Promise<void> | null = null;
  let idleWaiters: (() => void)[] = [];

  const notify = () => {
    for (const listener of [...listeners]) listener();
  };

  const clearRetry = (id: string) => {
    if (retries.has(id)) {
      timers.clear(retries.get(id));
      retries.delete(id);
    }
  };

  /** Queues `id` unless it is already queued; `first` (or the priority id) goes to the front. */
  const enqueue = (id: string, first = false) => {
    const at = queue.indexOf(id);
    if (first) {
      if (at >= 0) queue.splice(at, 1);
      queue.unshift(id);
    } else if (at < 0) {
      if (id === priority) queue.unshift(id);
      else queue.push(id);
    }
  };

  const transientSince = (id: string, formKey: string, check: LaunchCheck): number | null => {
    if (!check.transient) return null;
    if (check.findings.some((f) => f.limit === "checking_files")) return null;
    const previous = answers.get(id);
    const since = previous?.formKey === formKey && previous.answer.check?.transient ? previous.answer.transientSince : null;
    return since ?? now();
  };

  const store = (id: string, formKey: string, revision: string, check: LaunchCheck | null, error: string | null) => {
    answers.set(id, {
      formKey,
      answer: { check, error, revision, transientSince: check ? transientSince(id, formKey, check) : null, checkedAt: now() },
    });
    if (check?.transient) {
      clearRetry(id);
      const handle = timers.set(() => {
        if (retries.get(id) !== handle) return;
        retries.delete(id);
        if (stopped || !entries.has(id)) return;
        enqueue(id);
        pump();
      }, RECHECK_TRANSIENT_MS);
      retries.set(id, handle);
    }
  };

  const pump = () => {
    if (stopped || held || inFlight !== null) {
      if (inFlight === null) wake();
      return;
    }
    let id: string | undefined;
    while ((id = queue.shift()) !== undefined && !entries.has(id));
    if (id === undefined) {
      wake();
      return;
    }
    const checked = id;
    const { config, formKey } = entries.get(checked)!;
    const revision = currentRevision;
    const clearsPending = pendingIds.has(checked);
    clearRetry(checked);
    let call: Promise<LaunchCheck>;
    try {
      call = api.check(config, replacing);
    } catch (e) {
      call = Promise.reject(e);
    }
    const settle = (check: LaunchCheck | null, error: string | null) => {
      inFlight = null;
      try {
        // An answer for a removed entry, or for the configuration it had when the check started, is dropped.
        if (!stopped && entries.get(checked)?.formKey === formKey) {
          store(checked, formKey, revision, check, error);
          if (clearsPending) pendingIds.delete(checked);
          notify();
        }
      } finally {
        pump();
      }
    };
    inFlight = call.then(
      (check) => settle(check, null),
      (e) => settle(null, errorText(e, CHECK_FAILED)),
    );
  };

  const wake = () => {
    const waiters = idleWaiters;
    idleWaiters = [];
    for (const resolve of waiters) resolve();
  };

  return {
    setConfigs(list) {
      let changed = false;
      const ids = new Set(list.map((e) => e.id));
      for (const id of order) {
        if (ids.has(id)) continue;
        entries.delete(id);
        changed = answers.delete(id) || changed;
        changed = pendingIds.delete(id) || changed;
        clearRetry(id);
      }
      queue = queue.filter((id) => ids.has(id));
      order = list.map((e) => e.id);
      for (const { id, config } of list) {
        const formKey = checkKey(config, "", replacing);
        const entry = entries.get(id);
        if (entry?.formKey === formKey) continue;
        entries.set(id, { config, formKey });
        changed = answers.delete(id) || changed;
        clearRetry(id);
        enqueue(id);
      }
      if (changed) notify();
      pump();
    },
    setRevision(revision, replacingCurrent) {
      if (revision === currentRevision && replacingCurrent === replacing) return;
      currentRevision = revision;
      if (replacingCurrent !== replacing) {
        replacing = replacingCurrent;
        for (const entry of entries.values()) entry.formKey = checkKey(entry.config, "", replacing);
        answers.clear();
      }
      for (const id of order) {
        clearRetry(id);
        enqueue(id);
      }
      notify();
      pump();
    },
    revision: () => currentRevision,
    recheck(id) {
      if (stopped || !entries.has(id)) return;
      pendingIds.add(id);
      enqueue(id, true);
      notify();
      pump();
    },
    hold(next) {
      held = next;
      pump();
    },
    idle() {
      if (inFlight === null) return Promise.resolve();
      return new Promise<void>((resolve) => idleWaiters.push(resolve));
    },
    answer: (id) => (entries.has(id) ? answers.get(id)?.answer ?? null : null),
    pending: (id) => pendingIds.has(id),
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    stop() {
      stopped = true;
      queue = [];
      for (const id of [...retries.keys()]) clearRetry(id);
      listeners.clear();
    },
  };
}
