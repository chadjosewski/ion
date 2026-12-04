import type { LogEvent } from "../api/tauri";
import type { LogLine } from "../store/appStore";

/** A `server://log` event as a store line, stamped `ts`. `server_id` is taken from `evt.id`, not
 *  from the event's own `server_id`, on purpose: preparation and refused-start notes have `id`
 *  null and so stay unattributed, which keeps them through `appendLog`'s current-server filter.
 *  Using the wire `server_id` would drop those notes. */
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
  /** A `server://log-cleared` event covering every line numbered up to `through`, during the
   *  hold: held lines and backlog lines numbered up to it are dropped, those above it were recorded
   *  after the clear and stay. After the hold the store's own clear does the same. */
  cleared(through: number): void;
  /** Ends the hold: appends the backlog and the held lines merged by number, each number once.
   *  Held lines keep their arrival times, raised to the line before when they arrived out of
   *  order; a backlog line takes the time of the line before it, or of the first held line (else
   *  the load time), so times never run backwards. From then
   *  on live events are appended directly. Later calls do nothing. */
  release(backlog: LogEvent[]): void;
}

export function holdLiveLog(append: (line: LogLine) => void, now: () => number = Date.now): LiveLog {
  let held: Array<{ evt: LogEvent; ts: number }> | null = [];
  let clearedThrough = 0;
  return {
    log(evt) {
      if (held) held.push({ evt, ts: now() });
      else append(logLine(evt, now()));
    },
    cleared(through) {
      if (!held) return;
      held = held.filter((line) => line.evt.seq > through);
      clearedThrough = Math.max(clearedThrough, through);
    },
    release(backlog) {
      if (!held) return;
      const lines = held;
      held = null;
      const merged = new Map<number, { evt: LogEvent; ts?: number }>();
      for (const evt of backlog) if (evt.seq > clearedThrough) merged.set(evt.seq, { evt });
      for (const line of lines) if (line.evt.seq > clearedThrough) merged.set(line.evt.seq, line);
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
