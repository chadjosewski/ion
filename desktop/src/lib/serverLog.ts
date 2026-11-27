import type { LogEvent } from "../api/tauri";
import type { LogLine } from "../store/appStore";

/** A `server://log` event as a store line, stamped `ts`. */
export function logLine(evt: LogEvent, ts: number): LogLine {
  return { server_id: evt.id ?? undefined, ts, stream: evt.stream, message: evt.message };
}

function sameEvent(a: LogEvent, b: LogEvent): boolean {
  return a.id === b.id && a.stream === b.stream && a.message === b.message;
}

/** How many lines at the end of `backlog` are among the first lines in `held`. A window
 *  subscribes before it reads the backlog, so the lines both have are the backlog's last and the
 *  held lines' first; the longest such match is taken. */
export function backlogOverlap(backlog: LogEvent[], held: LogEvent[]): number {
  for (let s = held.length; s > 0; s--) {
    const n = Math.min(s, backlog.length);
    if (n === 0) return 0;
    let same = true;
    for (let j = 1; j <= n && same; j++) same = sameEvent(held[s - j], backlog[backlog.length - j]);
    if (same) return n;
  }
  return 0;
}

/** Live `server://log` events held while a window reads the backlog. Without the hold, lines
 *  that arrive during the read would land above the older history, and those that reached the
 *  backend before its snapshot would show twice. */
export interface LiveLog {
  /** A live event: held until `release`, then appended as it arrives. */
  log(evt: LogEvent): void;
  /** A `server://log-cleared` event during the hold: the lines held so far, and the backlog read
   *  for them, are dropped; the lines held after it are the whole log. */
  cleared(): void;
  /** Ends the hold: appends the backlog's lines that were not held, stamped with the first held
   *  line's time (else the load time), then the held lines with their arrival times, and from
   *  then on appends live events directly. Later calls do nothing. */
  release(backlog: LogEvent[]): void;
}

export function holdLiveLog(append: (line: LogLine) => void, now: () => number = Date.now): LiveLog {
  let held: Array<{ evt: LogEvent; ts: number }> | null = [];
  let clearedWhileHeld = false;
  return {
    log(evt) {
      if (held) held.push({ evt, ts: now() });
      else append(logLine(evt, now()));
    },
    cleared() {
      if (!held) return;
      held = [];
      clearedWhileHeld = true;
    },
    release(backlog) {
      if (!held) return;
      const lines = held;
      held = null;
      const older = clearedWhileHeld
        ? []
        : backlog.slice(0, backlog.length - backlogOverlap(backlog, lines.map((l) => l.evt)));
      // Older lines are stamped no later than the first held line, so times never run backwards.
      const ts = lines.length ? lines[0].ts : now();
      for (const evt of older) append(logLine(evt, ts));
      for (const { evt, ts: arrived } of lines) append(logLine(evt, arrived));
    },
  };
}

/** Appends the lines Herd's backend keeps, oldest first, so a window that opens mid-run shows
 *  recent history. Call it after the server state is applied: `append` keeps only the current
 *  server's lines. A window that subscribed first passes its `live` hold, which this releases with
 *  the backlog, or with none when the read fails. */
export async function loadLogBacklog(
  api: { serverLog(): Promise<LogEvent[]> },
  append: (line: LogLine) => void,
  now: () => number = Date.now,
  live: LiveLog = holdLiveLog(append, now),
): Promise<void> {
  let backlog: LogEvent[];
  try {
    backlog = await api.serverLog();
  } catch (e) {
    live.release([]);
    throw e;
  }
  live.release(backlog);
}
