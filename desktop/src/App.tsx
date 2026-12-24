import { useEffect, useRef, useState } from "react";
import { IconRail } from "./components/IconRail";
import { StatusBar } from "./components/StatusBar";
import { Home } from "./pages/Home";
import { Doctor } from "./pages/Doctor";
import { Settings } from "./pages/Settings";
import { useAppStore, type LogLine } from "./store/appStore";
import { api, events, type ServerStatus } from "./api/tauri";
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
  const adoptDownload = useAppStore((s) => s.adoptDownload);
  const setDownload = useAppStore((s) => s.setDownload);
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
      if (!disposed) setPlatformError(formatError(e, "ion could not read the platform. Quit and reopen ion to try again."));
    });
    return () => { disposed = true; };
  }, [setPlatform, setPlatformError]);

  // Poll the port every 3s: ion's own server state comes from the lifecycle
  // events, so this only spots a server ion does not manage (and model ids).
  const pollHost = server.config?.host ?? config.host;
  const pollPort = server.config?.port ?? config.port;
  const phase = server.phase;
  // A server ion does not manage that answered on the port the poll followed before Home's
  // configuration moved elsewhere: the status bar keeps naming it while it answers.
  const [held, setHeld] = useState<{ host: string; port: number; status: ServerStatus } | null>(null);
  const lastPoll = useRef<{ host: string; port: number; phase: string } | null>(null);
  useEffect(() => {
    let cancelled = false;
    let inFlight = false;
    const previous = lastPoll.current;
    lastPoll.current = { host: pollHost, port: pollPort, phase };
    if (phase === "stopped") {
      // Only a move while ion's slot stayed stopped: the last answer then came from a server ion
      // does not manage, not from ion's own server that has just exited.
      const last = useAppStore.getState().serverStatus;
      const moved = previous !== null && previous.phase === "stopped" && (previous.host !== pollHost || previous.port !== pollPort);
      if (moved && last?.running && last.autostart == null) setHeld({ host: previous.host, port: previous.port, status: last });
      // A poll answered by ion's own server must not read as an external one.
      setServerStatus(null);
    }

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
          // The polled port's own server is the one the bar names now.
          if (status.running) setHeld(null);
        }
      } catch (e) {
        if (current()) {
          setServerStatus(null);
          setStatusError(formatError(e, "ion will check again shortly."));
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

  // The held server is asked every 3s too, until it gives any other answer or an error, ion's slot
  // leaves stopped, or the poll returns to its port.
  const heldHost = held?.host ?? null;
  const heldPort = held?.port ?? null;
  useEffect(() => {
    if (heldHost === null || heldPort === null) return;
    if (phase !== "stopped" || (heldHost === pollHost && heldPort === pollPort)) {
      setHeld(null);
      return;
    }
    let cancelled = false;
    let inFlight = false;
    // Only while this server is still held: the main poll may have let it go meanwhile.
    const update = (status: ServerStatus | null) => setHeld((current) =>
      current === null || current.host !== heldHost || current.port !== heldPort ? current
        : status !== null && status.running && status.autostart == null ? { ...current, status } : null);
    const tick = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const status = await api.checkServerStatus(heldHost, heldPort);
        if (!cancelled) update(status);
      } catch {
        if (!cancelled) update(null);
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
  }, [heldHost, heldPort, phase, pollHost, pollPort]);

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
        if (!disposed) setServerError(formatError(e, "Quit and reopen ion to reconnect."));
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

  // Subscribe to download events. A download runs in the backend and outlives a reload of this
  // window, so the window asks get_download_state for it once the listeners are in, and adopts one it
  // did not start: its progress and Cancel download come back. Events that arrive while a read is in
  // flight wait and follow its answer in order, so an end event that overtakes a stale answer still
  // ends the download. An event of a download this window does not show asks for another read, and
  // so does an adopted download that may end with no event (still preparing, or no longer reported),
  // slowly, until it has ended. A failed read is tried again at the next poll while the window may
  // be missing a download: before any read has answered, or while an adopted one runs.
  useEffect(() => {
    const POLL_MS = 1500;
    const READ_GAP_MS = 1000;
    let disposed = false;
    const unlisteners: Array<Promise<() => void>> = [];
    // Events waiting for the read in flight; null while none is.
    let held: Array<() => void> | null = [];
    let answered = false;
    let lastRead = 0;
    let timer: ReturnType<typeof setTimeout> | null = null;
    // The adopted download the last read no longer reported. It ends at the next read that still
    // does not report it, unless its end event comes first.
    let gone: string | null = null;

    const schedule = (delay: number) => {
      if (disposed || timer !== null) return;
      timer = setTimeout(read, Math.max(0, delay));
    };
    // Held events are replayed only after their read, so this never runs while a read is in flight.
    const want = () => schedule(lastRead + READ_GAP_MS - Date.now());
    const apply = (requestId: string | null, patch: Parameters<typeof patchDownload>[1]) => {
      if (requestId !== null && useAppStore.getState().download?.request_id !== requestId) want();
      else patchDownload(requestId, patch);
    };
    const deliver = (requestId: string | null, patch: Parameters<typeof patchDownload>[1]) => {
      if (disposed) return;
      if (held) held.push(() => apply(requestId, patch));
      else apply(requestId, patch);
    };
    function read() {
      timer = null;
      if (disposed) return;
      held ??= [];
      api.getDownloadState()
        .then((snapshot) => {
          if (!disposed) adoptDownload(snapshot);
          return snapshot;
        }, (e: unknown) => {
          if (!disposed) setDownloadError(formatError(e, "Quit and reopen ion to reconnect."));
          return undefined;
        })
        .then((snapshot) => {
          const waiting = held ?? [];
          held = null;
          lastRead = Date.now();
          if (disposed) return;
          waiting.forEach((replay) => replay());
          if (snapshot === undefined) {
            const current = useAppStore.getState().download;
            if (!answered || gone !== null || (current?.adopted && current.status === "downloading")) schedule(POLL_MS);
            return;
          }
          answered = true;
          let shown = useAppStore.getState().download;
          const ended = shown?.adopted && shown.status === "downloading" && snapshot?.request_id !== shown.request_id;
          if (ended && gone === shown!.request_id) {
            gone = null;
            setDownload(null);
            adoptDownload(snapshot);
            shown = useAppStore.getState().download;
          } else {
            gone = ended ? shown!.request_id : null;
          }
          const running = shown?.status === "downloading";
          const watch = gone !== null
            || (running && shown!.adopted && shown!.stage === "preparing")
            || (!!snapshot?.request_id && snapshot.request_id !== shown?.request_id);
          if (watch) schedule(POLL_MS);
        });
    }

    unlisteners.push(events.onDownloadStarted((evt) => deliver(evt.request_id, {
      repo_id: evt.repo_id,
      total_files: evt.total_files,
      overall_bytes_total: evt.overall_bytes_total,
      status: "downloading",
      stage: "transferring",
    })));
    unlisteners.push(events.onDownloadProgress((evt) => deliver(evt.request_id, {
      stage: "transferring",
      current_file: evt.current_file,
      file_index: evt.file_index,
      total_files: evt.total_files,
      bytes_done: evt.bytes_done,
      bytes_total: evt.bytes_total,
      overall_bytes_done: evt.overall_bytes_done,
      overall_bytes_total: evt.overall_bytes_total,
    })));
    unlisteners.push(events.onDownloadFinished((evt) =>
      deliver(evt.request_id, { status: "finished", already_present: evt.already_present, note: evt.note })));
    unlisteners.push(events.onDownloadError((evt) => deliver(evt.request_id, { status: "error", error: evt.message })));
    unlisteners.push(events.onDownloadCancelled((evt) => deliver(evt.request_id, { status: "cancelled" })));

    Promise.all(unlisteners)
      .catch((e) => {
        if (!disposed) setDownloadError(formatError(e, "Quit and reopen ion to reconnect."));
      })
      .finally(read);

    return () => {
      disposed = true;
      if (timer !== null) clearTimeout(timer);
      unlisteners.forEach((p) => {
        void p.then((unlisten) => unlisten()).catch(() => {
          // Setup already reports registration failures. This effect is disposed.
        });
      });
    };
  }, [patchDownload, adoptDownload, setDownload]);

  // Nothing OS- or engine-specific renders until the platform is known.
  if (!platform && !platformError) {
    return (
      <div className="flex h-screen items-center justify-center bg-zinc-900 text-xs text-zinc-500">
        Loading…
      </div>
    );
  }

  const errors = [
    serverError && `Server updates may be incomplete. ${serverError}`,
    statusError && `Server status unavailable. ${statusError}`,
    downloadError && `Download updates may be incomplete. ${downloadError}`,
  ].filter((line): line is string => !!line);

  return (
    <div className="flex h-screen flex-col bg-zinc-900 text-zinc-100 overflow-hidden">
      <StatusBar errors={errors} held={held?.status ?? null} />
      <div className="flex flex-1 min-h-0">
        <IconRail />
        <main className="flex flex-1 min-w-0 min-h-0">
          {/* Home stays mounted, hidden, while another page shows: the server panel's edits, its
              unsaved list and the download form survive the page change. */}
          <div data-page="home" hidden={page !== "home"} className="flex min-h-0 min-w-0 flex-1">
            <Home />
          </div>
          {page === "doctor" && <Doctor />}
          {page === "settings" && <Settings />}
        </main>
      </div>
    </div>
  );
}
