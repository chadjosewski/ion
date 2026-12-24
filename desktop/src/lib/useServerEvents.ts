import { useEffect, useRef, useState } from "react";
import { api, events } from "../api/tauri";
import { useAppStore, type LogLine } from "../store/appStore";
import { formatError } from "./errorText";
import { holdLiveLog, loadLogBacklog } from "./serverLog";

/** Follows ion's server in this window, for as long as it is mounted: each window has its own
 *  store, so the main window and the pop-out log each call it once. The log and the lifecycle
 *  share one subscription, because the log's backlog may load only after the server state is
 *  applied. Returns why the updates may be incomplete, or null; `reconnectHint` stands in for a
 *  failure without a message of its own. */
export function useServerEvents(reconnectHint: string): string | null {
  const appendLog = useAppStore((s) => s.appendLog);
  const clearLogs = useAppStore((s) => s.clearLogs);
  const applyServerState = useAppStore((s) => s.applyServerState);
  const applyServerExit = useAppStore((s) => s.applyServerExit);
  const setServerConfig = useAppStore((s) => s.setServerConfig);
  const [error, setError] = useState<string | null>(null);
  // In a ref, so another hint never subscribes again.
  const hint = useRef(reconnectHint);
  hint.current = reconnectHint;

  // Subscribe to server log/lifecycle events from the Rust side. Events from
  // a previous server are stale and ignored, so a late exit cannot mark the
  // current server dead. ion's lifecycle lines come from the backend's log.
  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<Promise<() => void>> = [];
    const append = (line: LogLine) => {
      if (!disposed) appendLog(line);
    };
    // Live lines wait until the backlog is in, so each line shows once and in order.
    const live = holdLiveLog(append);

    const applyState = (state: Parameters<typeof applyServerState>[0]) => {
      if (!disposed) applyServerState(state);
    };
    unlisteners.push(events.onLog((evt) => { if (!disposed) live.log(evt); }));
    // A Clear in any window clears the backend's log and every window's lines.
    unlisteners.push(events.onLogCleared((through) => {
      if (disposed) return;
      clearLogs(through);
      live.cleared(through);
    }));
    unlisteners.push(events.onStarted(applyState));
    unlisteners.push(events.onReady(applyState));
    unlisteners.push(events.onReadiness(applyState));
    unlisteners.push(events.onStopping(applyState));
    unlisteners.push(events.onExited((evt) => { if (!disposed) applyServerExit(evt); }));

    // Resync once the listeners are in place, so no transition is missed
    // (e.g. after a webview reload while the server keeps running). The
    // backlog follows the server state: a line carries its server's id, and the
    // store keeps only the current server's.
    Promise.all(unlisteners)
      .then(async () => {
        if (disposed) return;
        const state = await api.getServerState();
        if (disposed) return;
        if (applyServerState(state) && state.config) setServerConfig({ advanced: null, ...state.config });
        return loadLogBacklog(api, append, Date.now, live);
      })
      .catch((e) => {
        if (!disposed) setError(formatError(e, hint.current));
      })
      .finally(() => live.release([]));

    return () => {
      disposed = true;
      unlisteners.forEach((p) => {
        void p.then((unlisten) => unlisten()).catch(() => {
          // Setup already reports registration failures. This effect is disposed.
        });
      });
    };
  }, [appendLog, clearLogs, applyServerState, applyServerExit, setServerConfig]);

  return error;
}
