import { useState } from "react";
import { api, type ServerState, type ServerStatus } from "../api/tauri";
import { formatEndpoint, useAppStore, type ServerDisplay } from "../store/appStore";
import { OpenChatButton } from "./OpenChatButton";
import { MlxChatConnection } from "./MlxChatConnection";
import { StopReasonPanel } from "./DecisionPanel";

interface Props {
  display: ServerDisplay;
  server: ServerState;
  status: ServerStatus | null;
}

export function StatusHero(props: Props) {
  return <><StatusHeroContent {...props} /><MlxChatConnection className="-mt-2 mb-6" /></>;
}

function StatusHeroContent({ display, server, status }: Props) {
  const setPage = useAppStore((s) => s.setPage);
  const busy = useAppStore((s) => s.serverBusy);
  const setServerBusy = useAppStore((s) => s.setServerBusy);
  const clearServerStatus = useAppStore((s) => s.clearServerStatus);
  const [autostartError, setAutostartError] = useState<string | null>(null);
  const endpoint = server.config
    ? formatEndpoint(server.config.host, server.config.port)
    : status?.endpoint;

  // Same guard as the Server page: a double-click fires before React re-renders.
  // A failed stop leaves the server Stopping with stop_error, shown below.
  const handleStop = async () => {
    if (useAppStore.getState().serverBusy) return;
    setServerBusy(true);
    try {
      await api.stopServer();
    } catch {
      // stop_error carries the reason
    } finally {
      setServerBusy(false);
    }
  };

  // The auto-start job is not Herd's child: systemd or launchd stops it.
  const handleStopAutostart = async () => {
    if (useAppStore.getState().serverBusy) return;
    setAutostartError(null);
    setServerBusy(true);
    try {
      await api.stopAutostartServer();
      clearServerStatus();
    } catch (e) {
      setAutostartError(String(e));
    } finally {
      setServerBusy(false);
    }
  };

  if (display === "autostart") {
    const preset = status?.autostart?.preset_name;
    return (
      <div className="bg-gradient-to-br from-cyan-900/20 to-zinc-900 border border-cyan-800/40 rounded-xl p-6 mb-6">
        <div className="flex items-start justify-between">
          <div>
            <div className="flex items-center gap-2 mb-2">
              <span className="pulse-dot" />
              <span className="text-xs uppercase tracking-wider text-cyan-400 font-semibold">
                Auto-start
              </span>
            </div>
            <h2 className="text-2xl font-semibold mb-1">
              {preset ? `Auto-start is serving ${preset}` : "Auto-start is serving"}
            </h2>
            <p className="text-sm text-zinc-400">
              {status?.model_id ?? "A model is loaded and serving requests."}
            </p>
            <div className="flex items-center gap-6 mt-4 text-xs">
              <div>
                <div className="text-zinc-500 uppercase tracking-wider mb-0.5">Endpoint</div>
                <div className="mono text-zinc-200">{endpoint}</div>
              </div>
              <div>
                <div className="text-zinc-500 uppercase tracking-wider mb-0.5">Started by</div>
                <div className="mono text-zinc-200">{status?.autostart?.label}</div>
              </div>
            </div>
            <p className="text-xs text-zinc-500 mt-3">
              Stopped here, it starts again at your next login.
            </p>
            {autostartError && <p className="text-xs text-rose-400 mt-2">{autostartError}</p>}
          </div>
          <div className="flex gap-2">
            <OpenChatButton
              endpoint={endpoint}
              className="px-4 py-2 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded-lg"
            />
            <button
              onClick={handleStopAutostart}
              disabled={busy}
              className="px-4 py-2 text-xs bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 text-rose-400 rounded-lg border border-rose-500/30"
            >
              {busy ? "Stopping..." : "Stop server"}
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (display === "ready") {
    return (
      <div className="bg-gradient-to-br from-cyan-900/20 to-zinc-900 border border-cyan-800/40 rounded-xl p-6 mb-6">
        <div className="flex items-start justify-between">
          <div>
            <div className="flex items-center gap-2 mb-2">
              <span className="pulse-dot" />
              <span className="text-xs uppercase tracking-wider text-cyan-400 font-semibold">
                Online
              </span>
            </div>
            <h2 className="text-2xl font-semibold mb-1">Herd is running</h2>
            <p className="text-sm text-zinc-400">
              {status?.model_id ?? "A model is loaded and serving requests."}
            </p>
            <div className="flex items-center gap-6 mt-4 text-xs">
              <div>
                <div className="text-zinc-500 uppercase tracking-wider mb-0.5">Endpoint</div>
                <div className="mono text-zinc-200">{endpoint}</div>
              </div>
              <div>
                <div className="text-zinc-500 uppercase tracking-wider mb-0.5">Status</div>
                <div className="mono text-zinc-200">healthy</div>
              </div>
            </div>
          </div>
          <div className="flex gap-2">
            <OpenChatButton
              endpoint={endpoint}
              className="px-4 py-2 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded-lg"
            />
            <button
              onClick={handleStop}
              disabled={busy}
              className="px-4 py-2 text-xs bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 text-rose-400 rounded-lg border border-rose-500/30"
            >
              Stop server
            </button>
          </div>
        </div>
      </div>
    );
  }

  if (display === "starting" || display === "stopping") {
    const starting = display === "starting";
    return (
      <div className="bg-gradient-to-br from-orange-900/20 to-zinc-900 border border-orange-800/40 rounded-xl p-6 mb-6">
        <div className="flex items-center gap-2 mb-2">
          <span className="w-2.5 h-2.5 rounded-full bg-orange-400 animate-pulse" />
          <span className="text-xs uppercase tracking-wider text-orange-400 font-semibold">
            {starting ? "Starting" : "Stopping"}
          </span>
        </div>
        <h2 className="text-2xl font-semibold mb-1">
          {starting ? "Loading the model" : "Stopping the server"}
        </h2>
        <p className="text-sm text-zinc-400">
          {starting
            ? "The server answers requests once the model has loaded."
            : server.stop_error ?? "Waiting for the server process to exit."}
        </p>
        <div className="flex items-center gap-6 mt-4 text-xs">
          <div>
            <div className="text-zinc-500 uppercase tracking-wider mb-0.5">Endpoint</div>
            <div className="mono text-zinc-200">{endpoint}</div>
          </div>
          <div>
            <div className="text-zinc-500 uppercase tracking-wider mb-0.5">Status</div>
            <div className="mono text-zinc-200">{starting ? "loading" : "stopping"}</div>
          </div>
        </div>
      </div>
    );
  }

  if (display === "external") {
    return (
      <div className="bg-gradient-to-br from-sky-900/20 to-zinc-900 border border-sky-800/40 rounded-xl p-6 mb-6">
        <div className="flex items-start justify-between">
          <div className="flex items-center gap-2 mb-2">
            <span className="w-2.5 h-2.5 rounded-full bg-sky-400" />
            <span className="text-xs uppercase tracking-wider text-sky-400 font-semibold">
              External server
            </span>
          </div>
          <OpenChatButton
            endpoint={endpoint}
            className="px-4 py-2 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded-lg"
          />
        </div>
        <h2 className="text-2xl font-semibold mb-1">A server Herd does not manage</h2>
        <p className="text-sm text-zinc-400">
          {status?.model_id ? `${status.model_id} is being served` : "Something is serving"} on
          this port. Herd cannot stop it: stop it where it was started.
        </p>
        <div className="flex items-center gap-6 mt-4 text-xs">
          <div>
            <div className="text-zinc-500 uppercase tracking-wider mb-0.5">Endpoint</div>
            <div className="mono text-zinc-200">{endpoint}</div>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="bg-gradient-to-br from-sky-900/20 to-zinc-900 border border-sky-800/40 rounded-xl p-6 mb-6">
      <div className="flex items-start justify-between">
        <div>
          <div className="flex items-center gap-2 mb-2">
            <span className="w-2.5 h-2.5 rounded-full bg-zinc-600" />
            <span className="text-xs uppercase tracking-wider text-zinc-400 font-semibold">
              Offline
            </span>
          </div>
          {server.stop_reason ? (
            <StopReasonPanel reason={server.stop_reason} />
          ) : (
            <>
              <h2 className="text-2xl font-semibold mb-1">Server not running</h2>
              <p className="text-sm text-zinc-400">
                Start the inference server to begin serving requests on localhost.
              </p>
            </>
          )}
        </div>
        {/* Starting needs a model and flags, which the Server page holds */}
        <button
          onClick={() => setPage("server")}
          className="px-4 py-2 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded-lg"
        >
          Start server
        </button>
      </div>
    </div>
  );
}
