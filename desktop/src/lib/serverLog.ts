import type { LogEvent } from "../api/tauri";
import type { LogLine } from "../store/appStore";

/** A `server://log` event as a store line, stamped `ts`. */
export function logLine(evt: LogEvent, ts: number): LogLine {
  return { server_id: evt.id ?? undefined, ts, stream: evt.stream, message: evt.message, seq: evt.seq };
}

/** Live `server://log` events held while a window reads the backlog. Without the hold, lines
 *  that arrive during the read would land above the older history. Lines are told apart and
 *  ordered by their backend number (`seq`), never by their text. */
export interface LiveLog {
  /** A live event: held until `release`, then appended as it arrives; the store places it by
   *  its number and drops one it already shows. */
  log(evt: LogEvent): void;
  /** A `server://log-cleared` event during the hold: the lines held so far, and the backlog read
   *  for them, are dropped; the lines held after it are the whole log. After the hold the store's
   *  own clear resets the shown lines. */
  cleared(): void;
  /** Ends the hold: appends the backlog and the held lines merged by number, each number once.
   *  Held lines keep their arrival times, raised to the line before when they arrived out of
   *  order; a backlog line takes the time of the line before it, or of the first held line (else
   *  the load time), so times never run backwards. From then
   *  on live events are appended directly. Later calls do nothing. */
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
      const merged = new Map<number, { evt: LogEvent; ts?: number }>();
      if (!clearedWhileHeld) for (const evt of backlog) merged.set(evt.seq, { evt });
      for (const line of lines) merged.set(line.evt.seq, line);
      // Held lines are in arrival order, so the first is the earliest.
      let ts = lines.length ? lines[0].ts : now();
      for (const line of [...merged.values()].sort((a, b) => a.evt.seq - b.evt.seq)) {
        ts = Math.max(ts, line.ts ?? ts);
        append(logLine(line.evt, ts));
      }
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
