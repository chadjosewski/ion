import { useEffect, useState } from "react";
import { api, events, type ServerStatus, type SignInServer } from "../api/tauri";
import { LogPanel } from "../components/LogPanel";
import { holdLiveLog, loadLogBacklog } from "../lib/serverLog";
import { serverDisplay, useAppStore } from "../store/appStore";

/** How often the window asks whether the sign-in task's server is the one running. */
const SERVER_POLL_MS = 3000;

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

  useEffect(() => {
    api.getPlatformInfo().then(setPlatform).catch(() => {});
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
    const unlisteners = [
      events.onLog((evt) => live.log(evt)),
      events.onLogCleared((through) => clearLogs(through)),
      events.onLogCleared((through) => live.cleared(through)),
      events.onStarted((state) => void applyServerState(state)),
      events.onReady((state) => void applyServerState(state)),
      events.onStopping((state) => void applyServerState(state)),
      events.onExited((evt) => void applyServerExit(evt)),
    ];
    Promise.all(unlisteners)
      .then(() => api.getServerState())
      .then((state) => {
        if (disposed) return;
        if (applyServerState(state) && state.config) setServerConfig({ advanced: null, ...state.config });
        return loadLogBacklog(api, append, Date.now, live);
      })
      .catch(() => {})
      .finally(() => live.release([]));
    return () => {
      disposed = true;
      unlisteners.forEach((p) => {
        p.then((unlisten) => unlisten()).catch(() => {});
      });
    };
  }, [appendLog, clearLogs, applyServerState, applyServerExit, setServerConfig]);

  // The sign-in task's server logs to its own file, as on Home: it is shown while Herd recognises
  // that server, or while the port poll reports the auto-start job's server.
  const [signIn, setSignIn] = useState<SignInServer | null>(null);
  const [status, setStatus] = useState<ServerStatus | null>(null);
  const host = server.config?.host ?? config.host;
  const port = server.config?.port ?? config.port;
  useEffect(() => {
    let cancelled = false;
    const poll = () => {
      api.signInServer().then((s) => { if (!cancelled) setSignIn(s); }, () => { if (!cancelled) setSignIn(null); });
      api.checkServerStatus(host, port).then((s) => { if (!cancelled) setStatus(s); }, () => { if (!cancelled) setStatus(null); });
    };
    poll();
    const id = setInterval(poll, SERVER_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [host, port]);
  const autostart = serverDisplay(server, status) === "autostart" || signIn !== null;

  return (
    <div className="flex h-screen flex-col bg-zinc-900 p-3 text-zinc-100">
      <LogPanel collapsed={collapsed} onToggle={() => setCollapsed((c) => !c)} autostart={autostart} />
    </div>
  );
}
