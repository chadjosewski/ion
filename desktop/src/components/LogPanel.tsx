import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type ServerState } from "../api/tauri";
import { errorText } from "../lib/errorText";
import { classifyLine, LEVEL_STYLES } from "../lib/logClass";
import { useAppStore } from "../store/appStore";

/** How often the sign-in task's log file is read again while it is shown. */
const AUTOSTART_LOG_POLL_MS = 2000;

/** Whether the log panel is open. `userOpen` is the user's own toggle, which wins; without one
 *  the panel is open while a server starts, runs or stops (ion's own, or the sign-in or auto-start
 *  server whose log file it shows, `autostart`), and after it has stopped or failed while lines
 *  remain, and collapsed with no server and no lines. */
export function panelOpen(server: ServerState, lines: number, userOpen: boolean | null, autostart = false): boolean {
  if (userOpen !== null) return userOpen;
  return server.phase !== "stopped" || lines > 0 || autostart;
}

function formatTime(ts: number): string {
  return new Date(ts).toTimeString().slice(0, 8);
}

/** The server log: ion's own server's lines from the store or, while `autostart` is true, the
 *  sign-in task's log file. It follows new lines unless the reader has scrolled up. */
export function LogPanel(props: {
  collapsed: boolean;
  onToggle(): void;
  onPopOut?: () => void | Promise<void>;
  autostart: boolean;
  /** Whether the page holding the panel is shown: Home stays mounted, hidden, under another page.
   *  The pop-out window leaves it out. */
  shown?: boolean;
}) {
  const { collapsed, onToggle, onPopOut, autostart, shown = true } = props;
  const logs = useAppStore((s) => s.logs);
  const engine = useAppStore((s) => s.platform?.engine);
  const [error, setError] = useState<string | null>(null);

  // The sign-in task's server writes to the launcher's log file, not to ion's log events.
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
          if (!cancelled) setAutostartLogError(errorText(e, "ion could not read the auto-start log."));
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
  // Where the log was last scrolled to: only a scroll up from there is the reader's. A pane made lower
  // also leaves the end out of view, before the scroll event of the last new line comes.
  const lastTop = useRef(0);
  const toEnd = (el: HTMLDivElement) => {
    // A hidden box has no end to go to, and its offset of 0 is not where the log was.
    if (el.clientHeight === 0) return;
    el.scrollTop = el.scrollHeight;
    lastTop.current = el.scrollTop;
  };
  useEffect(() => {
    if (!collapsed) follow.current = true;
  }, [collapsed]);
  const lastLine = logs[logs.length - 1];
  const lastAutostartLine = autostartLog[autostartLog.length - 1];
  useEffect(() => {
    // Scroll the log box only: scrollIntoView would also scroll the page.
    if (box.current && follow.current) toEnd(box.current);
  }, [collapsed, autostart, logs.length, lastLine, autostartLog.length, lastAutostartLine]);
  // Back on its page the log goes to its newest line, as for a new line: lines that came while it was
  // hidden had no layout to scroll to. Before paint, so the old offset never shows.
  useLayoutEffect(() => {
    if (shown && box.current && follow.current) toEnd(box.current);
  }, [shown]);
  // A lower pane (a tall tab opened over it) would hide the newest lines until the next one came.
  useEffect(() => {
    const el = box.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      if (follow.current) toEnd(el);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [collapsed]);

  const clear = () => {
    setError(null);
    api.clearServerLog().catch((e) => setError(errorText(e, "ion could not clear the server log.")));
  };
  const popOut = () => {
    if (!onPopOut) return;
    setError(null);
    Promise.resolve()
      .then(onPopOut)
      .catch((e) => setError(errorText(e, "ion could not open the log window.")));
  };

  const button = "text-[11px] text-zinc-400 hover:text-sky-400";
  return (
    <section className="flex h-full min-h-0 flex-col overflow-hidden rounded-xl border border-zinc-800 bg-zinc-950">
      <div className="flex h-[30px] shrink-0 items-center gap-3 border-b border-zinc-800 px-4">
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
            // A hidden box's scroll event says nothing about the reader.
            if (el.clientHeight === 0) return;
            if (el.scrollHeight - el.scrollTop - el.clientHeight < 24) follow.current = true;
            else if (el.scrollTop < lastTop.current) follow.current = false;
            lastTop.current = el.scrollTop;
          }}
          className="min-h-0 flex-1 overflow-y-scroll scroll-shown py-2"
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
