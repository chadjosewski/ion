import { useEffect, useState } from "react";
import { api, type ServerStatus, type SignInServer } from "../api/tauri";
import { LogPanel } from "../components/LogPanel";
import { useServerEvents } from "../lib/useServerEvents";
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
  const setPlatform = useAppStore((s) => s.setPlatform);
  const server = useAppStore((s) => s.server);
  const config = useAppStore((s) => s.serverConfig);
  const [collapsed, setCollapsed] = useState(false);

  useEffect(() => {
    let disposed = false;
    api.getPlatformInfo().then((info) => {
      if (!disposed) setPlatform(info);
    }).catch(() => {
      // LogPanel can use its generic title and styling without platform information.
    });
    return () => { disposed = true; };
  }, [setPlatform]);

  const logError = useServerEvents("Close and reopen the log window to reconnect.");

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
