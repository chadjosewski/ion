import { useEffect, useRef, useState } from "react";
import { api, type ServerState } from "../api/tauri";
import { errorText } from "../lib/errorText";
import { classifyLine, LEVEL_STYLES } from "../lib/logClass";
import { useAppStore } from "../store/appStore";

/** How often the sign-in task's log file is read again while it is shown. */
const AUTOSTART_LOG_POLL_MS = 2000;

/** Whether the log panel is open. `userOpen` is the user's own toggle, which wins; without one
 *  the panel is open while a server starts, runs or stops (Herd's own, or the sign-in or auto-start
 *  server whose log file it shows, `autostart`), and after it has stopped or failed while lines
 *  remain, and collapsed with no server and no lines. */
export function panelOpen(server: ServerState, lines: number, userOpen: boolean | null, autostart = false): boolean {
  if (userOpen !== null) return userOpen;
  return server.phase !== "stopped" || lines > 0 || autostart;
}

function formatTime(ts: number): string {
  return new Date(ts).toTimeString().slice(0, 8);
}

/** The server log: Herd's own server's lines from the store or, while `autostart` is true, the
 *  sign-in task's log file. It follows new lines unless the reader has scrolled up. */
export function LogPanel(props: {
  collapsed: boolean;
  onToggle(): void;
  onPopOut?: () => void | Promise<void>;
  autostart: boolean;
}) {
  const { collapsed, onToggle, onPopOut, autostart } = props;
  const logs = useAppStore((s) => s.logs);
  const engine = useAppStore((s) => s.platform?.engine);
  const [error, setError] = useState<string | null>(null);

  // The sign-in task's server writes to the launcher's log file, not to Herd's log events.
  const [autostartLog, setAutostartLog] = useState<string[]>([]);
  const [autostartLogError, setAutostartLogError] = useState<string | null>(null);
  useEffect(() => {
    if (!autostart) {
      setAutostartLog([]);
      setAutostartLogError(null);
      return;
    }
    let cancelled = false;
    const read = () =>
      api
        .readAutostartLog()
        .then((lines) => {
          if (cancelled) return;
          setAutostartLog(lines);
          setAutostartLogError(null);
        })
        .catch((e) => {
          if (!cancelled) setAutostartLogError(errorText(e, "Herd could not read the auto-start log."));
        });
    read();
    const id = setInterval(read, AUTOSTART_LOG_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [autostart]);

  // Follow new lines only while the reader is at the bottom; reopening the panel follows again.
  const box = useRef<HTMLDivElement>(null);
  const follow = useRef(true);
  useEffect(() => {
    if (!collapsed) follow.current = true;
  }, [collapsed]);
  const lastLine = logs[logs.length - 1];
  const lastAutostartLine = autostartLog[autostartLog.length - 1];
  useEffect(() => {
    // Scroll the log box only: scrollIntoView would also scroll the page.
    if (box.current && follow.current) box.current.scrollTop = box.current.scrollHeight;
  }, [collapsed, autostart, logs.length, lastLine, autostartLog.length, lastAutostartLine]);

  const clear = () => {
    setError(null);
    api.clearServerLog().catch((e) => setError(errorText(e, "Herd could not clear the server log.")));
  };
  const popOut = () => {
    if (!onPopOut) return;
    setError(null);
    Promise.resolve()
      .then(onPopOut)
      .catch((e) => setError(errorText(e, "Herd could not open the log window.")));
  };

  const button = "text-[11px] text-zinc-400 hover:text-sky-400";
  return (
    <section
      className={`flex flex-col overflow-hidden rounded-xl border border-zinc-800 bg-zinc-950 ${
        collapsed ? "shrink-0" : "min-h-0 flex-1"
      }`}
    >
      <div className="flex items-center gap-3 border-b border-zinc-800 px-4 py-2">
        <button
          type="button"
          onClick={onToggle}
          aria-expanded={!collapsed}
          className="flex items-center gap-2 text-xs uppercase tracking-wider text-zinc-400 hover:text-zinc-200"
        >
          <span aria-hidden="true" className="text-zinc-500">{collapsed ? "▸" : "▾"}</span>
          Server log
        </button>
        {autostart && <span className="text-[11px] text-zinc-500">From the auto-start log file</span>}
        {error && <span className="truncate text-[11px] text-rose-400">{error}</span>}
        <div className="ml-auto flex items-center gap-3">
          {!autostart && (
            <button type="button" onClick={clear} className={button}>
              Clear
            </button>
          )}
          {onPopOut && (
            <button type="button" onClick={popOut} className={button}>
              Pop out
            </button>
          )}
        </div>
      </div>
      {!collapsed && (
        <div
          ref={box}
          onScroll={(e) => {
            const el = e.currentTarget;
            follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
          }}
          className="min-h-0 flex-1 overflow-y-auto py-2"
        >
          {autostart ? (
            autostartLog.length === 0 ? (
              <div className="py-6 text-center text-xs text-zinc-600">
                {autostartLogError ?? "The auto-start log is empty."}
              </div>
            ) : (
              autostartLog.map((message, i) => {
                const style = LEVEL_STYLES[classifyLine(message, engine)];
                return (
                  <div key={i} className="mono px-3 py-0.5 text-[11px] leading-relaxed">
                    <span className={`mr-2 ${style.color}`}>{style.label}</span>
                    <span className="text-zinc-300">{message}</span>
                  </div>
                );
              })
            )
          ) : logs.length === 0 ? (
            <div className="py-6 text-center text-xs text-zinc-600">No server output yet.</div>
          ) : (
            logs.map((line, i) => {
              const style = LEVEL_STYLES[classifyLine(line.message, engine)];
              return (
                <div key={i} className="mono px-3 py-0.5 text-[11px] leading-relaxed">
                  <span className="text-zinc-600">{formatTime(line.ts)}</span>
                  <span className={`mx-2 ${style.color}`}>{style.label}</span>
                  <span className="text-zinc-300">{line.message}</span>
                </div>
              );
            })
          )}
        </div>
      )}
    </section>
  );
}
