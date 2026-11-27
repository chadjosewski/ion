import type { LogEvent } from "../api/tauri";
import type { LogLine } from "../store/appStore";

/** A `server://log` event as a store line, stamped `ts`. */
export function logLine(evt: LogEvent, ts: number): LogLine {
  return { server_id: evt.id ?? undefined, ts, stream: evt.stream, message: evt.message };
}

/** Appends the lines Herd's backend keeps, oldest first, so a window that opens mid-run shows
 *  recent history. Call it after the server state is applied: `append` keeps only the current
 *  server's lines. */
export async function loadLogBacklog(
  api: { serverLog(): Promise<LogEvent[]> },
  append: (line: LogLine) => void,
  now: () => number = Date.now,
): Promise<void> {
  const backlog = await api.serverLog();
  const ts = now();
  for (const evt of backlog) append(logLine(evt, ts));
}
