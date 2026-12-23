import { useEffect, useState } from "react";
import { api, events, type ServerStatus, type SignInServer } from "../api/tauri";
import { LogPanel } from "../components/LogPanel";
import { formatError } from "../lib/errorText";
import { holdLiveLog, loadLogBacklog } from "../lib/serverLog";
import { serverDisplay, useAppStore } from "../store/appStore";

/** How often the window asks whether the sign-in task's server is the one running. */
const SERVER_POLL_MS = 3000;

/** Each probe retries independently. A failed probe leaves its answer unknown while the
 *  other probe can still identify the sign-in log. */
function pollServerProbe<T>(probe: () => Promise<T | null>, publish: (value: T | null) => void) {
  let cancelled = false;
  let inFlight = false;
  const poll = async () => {
    if (inFlight) return;
    inFlight = true;
    try {
      const value = await probe();
      if (!cancelled) publish(value);
    } catch {
      if (!cancelled) publish(null);
    } finally {
      inFlight = false;
    }
  };
  void poll();
  const id = setInterval(poll, SERVER_POLL_MS);
  return () => {
    cancelled = true;
    clearInterval(id);
  };
}

/** The pop-out log window: the server log filling its own window, without Pop out. This webview
 *  has its own store, so it follows the server's lifecycle and log events itself. */
export function LogWindow() {
  const appendLog = useAppStore((s) => s.appendLog);
  const clearLogs = useAppStore((s) => s.clearLogs);
  const applyServerState = useAppStore((s) => s.applyServerState);
  const applyServerExit = useAppStore((s) => s.applyServerExit);
  const setServerConfig = useAppStore((s) => s.setServerConfig);
  const setPlatform = useAppStore((s) => s.setPlatform);
  const server = useAppStore((s) => s.server);
  const config = useAppStore((s) => s.serverConfig);
  const [collapsed, setCollapsed] = useState(false);

  const [logError, setLogError] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    api.getPlatformInfo().then((info) => {
      if (!disposed) setPlatform(info);
    }).catch(() => {
      // LogPanel can use its generic title and styling without platform information.
    });
    return () => { disposed = true; };
  }, [setPlatform]);

  // Lines carry their server's id, and the store keeps only the current server's, so the window
  // applies the lifecycle events too, then the backlog once the server state is known.
  useEffect(() => {
    let disposed = false;
    const append = (line: Parameters<typeof appendLog>[0]) => {
      if (!disposed) appendLog(line);
    };
    // Live lines wait until the backlog is in, so each line shows once and in order.
    const live = holdLiveLog(append);
    const applyState = (state: Parameters<typeof applyServerState>[0]) => {
      if (!disposed) applyServerState(state);
    };
    const unlisteners = [
      events.onLog((evt) => { if (!disposed) live.log(evt); }),
      events.onLogCleared((through) => {
        if (disposed) return;
        clearLogs(through);
        live.cleared(through);
      }),
      events.onStarted(applyState),
      events.onReady(applyState),
      events.onReadiness(applyState),
      events.onStopping(applyState),
      events.onExited((evt) => { if (!disposed) applyServerExit(evt); }),
    ];
    Promise.all(unlisteners)
      .then(async () => {
        if (disposed) return;
        const state = await api.getServerState();
        if (disposed) return;
        if (applyServerState(state) && state.config) setServerConfig({ advanced: null, ...state.config });
        return loadLogBacklog(api, append, Date.now, live);
      })
      .catch((e) => {
        if (!disposed) setLogError(formatError(e, "Close and reopen the log window to reconnect."));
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

  // The sign-in task's server logs to its own file, as on Home: it is shown while ion recognises
  // that server, or while the port poll reports the auto-start job's server.
  const [signIn, setSignIn] = useState<SignInServer | null>(null);
  const [status, setStatus] = useState<ServerStatus | null>(null);
  const host = server.config?.host ?? config.host;
  const port = server.config?.port ?? config.port;
  useEffect(() => pollServerProbe(api.signInServer, setSignIn), []);
  useEffect(() => pollServerProbe(() => api.checkServerStatus(host, port), setStatus), [host, port]);
  const autostart = serverDisplay(server, status) === "autostart" || signIn !== null;

  return (
    <div className="flex h-screen flex-col bg-zinc-900 p-3 text-zinc-100">
      {logError && <p className="mb-2 text-xs text-rose-400" role="status">Server log updates may be incomplete. {logError}</p>}
      <div className={collapsed ? "shrink-0" : "min-h-0 flex-1"}>
        <LogPanel collapsed={collapsed} onToggle={() => setCollapsed((c) => !c)} autostart={autostart} />
      </div>
    </div>
  );
}
