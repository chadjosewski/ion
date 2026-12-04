import { useEffect, useState } from "react";
import { Sidebar } from "./components/Sidebar";
import { Home } from "./pages/Home";
import { Doctor } from "./pages/Doctor";
import { Settings } from "./pages/Settings";
import { useAppStore, type LogLine } from "./store/appStore";
import { api, events } from "./api/tauri";
import { holdLiveLog, loadLogBacklog } from "./lib/serverLog";
import { formatError } from "./lib/errorText";

export default function App() {
  const page = useAppStore((s) => s.page);
  const setServerStatus = useAppStore((s) => s.setServerStatus);
  const appendLog = useAppStore((s) => s.appendLog);
  const clearLogs = useAppStore((s) => s.clearLogs);
  const config = useAppStore((s) => s.serverConfig);
  const setServerConfig = useAppStore((s) => s.setServerConfig);
  const server = useAppStore((s) => s.server);
  const applyServerState = useAppStore((s) => s.applyServerState);
  const applyServerExit = useAppStore((s) => s.applyServerExit);
  const patchDownload = useAppStore((s) => s.patchDownload);
  const platform = useAppStore((s) => s.platform);
  const setPlatform = useAppStore((s) => s.setPlatform);
  const platformError = useAppStore((s) => s.platformError);
  const setPlatformError = useAppStore((s) => s.setPlatformError);

  const [serverError, setServerError] = useState<string | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);

  // Platform drives engine-specific labels and the title bar layout
  useEffect(() => {
    let disposed = false;
    api.getPlatformInfo().then((info) => {
      if (!disposed) setPlatform(info);
    }).catch((e) => {
      if (!disposed) setPlatformError(formatError(e, "Herd could not read the platform. Quit and reopen Herd to try again."));
    });
    return () => { disposed = true; };
  }, [setPlatform, setPlatformError]);

  // Poll the port every 3s: Herd's own server state comes from the lifecycle
  // events, so this only spots a server Herd does not manage (and model ids).
  const pollHost = server.config?.host ?? config.host;
  const pollPort = server.config?.port ?? config.port;
  const phase = server.phase;
  useEffect(() => {
    let cancelled = false;
    let inFlight = false;
    // A poll answered by Herd's own server must not read as an external one.
    if (phase === "stopped") setServerStatus(null);

    const tick = async () => {
      if (inFlight) return;
      inFlight = true;
      // A poll that began before the auto-start server was stopped is stale.
      const epoch = useAppStore.getState().statusEpoch;
      const current = () => !cancelled && useAppStore.getState().statusEpoch === epoch;
      try {
        const status = await api.checkServerStatus(pollHost, pollPort);
        if (current()) {
          setServerStatus(status);
          setStatusError(null);
        }
      } catch (e) {
        if (current()) {
          setServerStatus(null);
          setStatusError(formatError(e, "Herd will check again shortly."));
        }
      } finally {
        inFlight = false;
      }
    };

    tick();
    const id = setInterval(tick, 3000);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [setServerStatus, pollHost, pollPort, phase]);

  // Subscribe to server log/lifecycle events from the Rust side. Events from
  // a previous server are stale and ignored, so a late exit cannot mark the
  // current server dead. Herd's lifecycle lines come from the backend's log.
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
    unlisteners.push(events.onStopping(applyState));
    unlisteners.push(events.onExited((evt) => { if (!disposed) applyServerExit(evt); }));

    // Resync once the listeners are in place, so no transition is missed
    // (e.g. after a webview reload while the server keeps running). The
    // backlog follows the server state, so the current server's lines stay.
    Promise.all(unlisteners)
      .then(async () => {
        if (disposed) return;
        const state = await api.getServerState();
        if (disposed) return;
        if (applyServerState(state) && state.config) setServerConfig({ advanced: null, ...state.config });
        return loadLogBacklog(api, append, Date.now, live);
      })
      .catch((e) => {
        if (!disposed) setServerError(formatError(e, "Quit and reopen Herd to reconnect."));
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

  // Subscribe to download events
  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<Promise<() => void>> = [];

    unlisteners.push(
      events.onDownloadStarted((evt) => {
        if (disposed) return;
        patchDownload(evt.request_id, {
          repo_id: evt.repo_id,
          total_files: evt.total_files,
          overall_bytes_total: evt.overall_bytes_total,
          status: "downloading",
          stage: "transferring",
        });
      })
    );

    unlisteners.push(
      events.onDownloadProgress((evt) => {
        if (disposed) return;
        patchDownload(evt.request_id, {
          stage: "transferring",
          current_file: evt.current_file,
          file_index: evt.file_index,
          total_files: evt.total_files,
          bytes_done: evt.bytes_done,
          bytes_total: evt.bytes_total,
          overall_bytes_done: evt.overall_bytes_done,
          overall_bytes_total: evt.overall_bytes_total,
        });
      })
    );

    unlisteners.push(
      events.onDownloadFinished((evt) => {
        if (disposed) return;
        patchDownload(evt.request_id, { status: "finished", already_present: evt.already_present });
      })
    );

    unlisteners.push(
      events.onDownloadError((evt) => {
        if (disposed) return;
        patchDownload(evt.request_id, { status: "error", error: evt.message });
      })
    );

    unlisteners.push(
      events.onDownloadCancelled((evt) => {
        if (disposed) return;
        patchDownload(evt.request_id, { status: "cancelled" });
      })
    );

    Promise.all(unlisteners).catch((e) => {
      if (!disposed) setDownloadError(formatError(e, "Quit and reopen Herd to reconnect."));
    });

    return () => {
      disposed = true;
      unlisteners.forEach((p) => {
        void p.then((unlisten) => unlisten()).catch(() => {
          // Setup already reports registration failures. This effect is disposed.
        });
      });
    };
  }, [patchDownload]);

  // Nothing OS- or engine-specific renders until the platform is known.
  if (!platform && !platformError) {
    return (
      <div className="flex h-screen items-center justify-center bg-zinc-900 text-xs text-zinc-500">
        Loading…
      </div>
    );
  }

  const dragStyle = { WebkitAppRegion: "drag" } as React.CSSProperties;
  // macOS uses an overlay title bar; other platforms keep native decorations.
  const overlayTitleBar = platform?.os === "macos";

  return (
    <div className="flex h-screen bg-zinc-900 text-zinc-100 overflow-hidden">
      <Sidebar />
      <main className="flex flex-1 min-w-0 flex-col">
        {overlayTitleBar && (
          <div data-tauri-drag-region style={dragStyle} className="h-9 w-full shrink-0" />
        )}
        <div className="flex-1 min-h-0 overflow-y-auto">
          {platformError && (
            <div className="px-8 pt-6">
              <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3">
                Herd could not detect the platform, so engine-specific labels and options are
                hidden. Restart Herd to try again. ({platformError})
              </div>
            </div>
          )}
          {(serverError || statusError || downloadError) && (
            <div className="px-8 pt-6 space-y-2 text-xs text-rose-400" role="status">
              {serverError && <p>Server updates may be incomplete. {serverError}</p>}
              {statusError && <p>Server status unavailable. {statusError}</p>}
              {downloadError && <p>Download updates may be incomplete. {downloadError}</p>}
            </div>
          )}
          {page === "home" && <Home />}
          {page === "doctor" && <Doctor />}
          {page === "settings" && <Settings />}
        </div>
      </main>
    </div>
  );
}
