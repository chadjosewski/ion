import { useEffect } from "react";
import { Sidebar } from "./components/Sidebar";
import { Dashboard } from "./pages/Dashboard";
import { Server } from "./pages/Server";
import { Models } from "./pages/Models";
import { Doctor } from "./pages/Doctor";
import { Presets } from "./pages/Presets";
import { Settings } from "./pages/Settings";
import { useAppStore } from "./store/appStore";
import { api, events } from "./api/tauri";

export default function App() {
  const page = useAppStore((s) => s.page);
  const setServerStatus = useAppStore((s) => s.setServerStatus);
  const appendLog = useAppStore((s) => s.appendLog);
  const config = useAppStore((s) => s.serverConfig);
  const setDownload = useAppStore((s) => s.setDownload);
  const patchDownload = useAppStore((s) => s.patchDownload);
  const platform = useAppStore((s) => s.platform);
  const setPlatform = useAppStore((s) => s.setPlatform);

  // Platform drives engine-specific labels and the title bar layout
  useEffect(() => {
    api.getPlatformInfo().then(setPlatform).catch(() => {});
  }, [setPlatform]);

  // Poll HTTP status every 3s
  useEffect(() => {
    let cancelled = false;

    const tick = async () => {
      try {
        const status = await api.checkServerStatus(config.host, config.port);
        if (!cancelled) setServerStatus(status);
      } catch {
        if (!cancelled) {
          setServerStatus({
            running: false,
            endpoint: `${config.host}:${config.port}`,
            model_id: null,
          });
        }
      }
    };

    tick();
    const id = setInterval(tick, 3000);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [setServerStatus, config.host, config.port]);

  // Subscribe to server log/lifecycle events from the Rust side
  useEffect(() => {
    const unlisteners: Array<Promise<() => void>> = [];

    unlisteners.push(
      events.onLog((evt) => {
        appendLog({
          ts: Date.now(),
          stream: evt.stream,
          message: evt.message,
        });
      })
    );

    unlisteners.push(
      events.onStarted(() => {
        appendLog({
          ts: Date.now(),
          stream: "stdout",
          message: "[herd] server process started",
        });
      })
    );

    unlisteners.push(
      events.onReady(() => {
        appendLog({
          ts: Date.now(),
          stream: "stdout",
          message: "[herd] server ready",
        });
      })
    );

    unlisteners.push(
      events.onExited((evt) => {
        appendLog({
          ts: Date.now(),
          stream: "stdout",
          message:
            evt.code === null || evt.code === undefined
              ? "[herd] server process exited"
              : `[herd] server process exited (code ${evt.code})`,
        });
      })
    );

    return () => {
      unlisteners.forEach((p) => {
        p.then((unlisten) => unlisten()).catch(() => {});
      });
    };
  }, [appendLog]);

  // Subscribe to download events
  useEffect(() => {
    const unlisteners: Array<Promise<() => void>> = [];

    unlisteners.push(
      events.onDownloadStarted((evt) => {
        setDownload({
          repo_id: evt.repo_id,
          current_file: "",
          file_index: 0,
          total_files: evt.total_files,
          bytes_done: 0,
          bytes_total: 0,
          overall_bytes_done: 0,
          overall_bytes_total: evt.overall_bytes_total,
          status: "downloading",
        });
      })
    );

    unlisteners.push(
      events.onDownloadProgress((evt) => {
        patchDownload({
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
      events.onDownloadFinished(() => {
        patchDownload({ status: "finished" });
      })
    );

    unlisteners.push(
      events.onDownloadError((evt) => {
        patchDownload({ status: "error", error: evt.message });
      })
    );

    return () => {
      unlisteners.forEach((p) => {
        p.then((unlisten) => unlisten()).catch(() => {});
      });
    };
  }, [setDownload, patchDownload]);

  const dragStyle = { WebkitAppRegion: "drag" } as React.CSSProperties;
  // macOS uses an overlay title bar; other platforms keep native decorations.
  const overlayTitleBar = platform === null || platform.os === "macos";

  return (
    <div className="flex h-screen bg-zinc-900 text-zinc-100 overflow-hidden">
      <Sidebar />
      <main className="flex-1 overflow-y-auto">
        {overlayTitleBar && <div style={dragStyle} className="h-9 w-full" />}
        {page === "dashboard" && <Dashboard />}
        {page === "models" && <Models />}
        {page === "server" && <Server />}
        {page === "presets" && <Presets />}
        {page === "doctor" && <Doctor />}
        {page === "settings" && <Settings />}
      </main>
    </div>
  );
}
