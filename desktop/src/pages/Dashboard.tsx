import { useEffect, useState } from "react";
import { api, type HardwareInfo } from "../api/tauri";
import { serverDisplay, useAppStore } from "../store/appStore";
import { HardwareCard } from "../components/HardwareCard";
import { HARDWARE_POLL_MS } from "../components/HardwareLine";
import { StatusHero } from "../components/StatusHero";

export function Dashboard() {
  const status = useAppStore((s) => s.serverStatus);
  const setPage = useAppStore((s) => s.setPage);
  const server = useAppStore((s) => s.server);
  const display = serverDisplay(server, status);
  const managedModel = server.config?.model_path.split(/[\\/]/).pop();
  // The poll's model id is what clients send; until it answers, name the file.
  const activeModel =
    status?.model_id ?? (display === "ready" || display === "stopping" ? managedModel : null);
  // Unset when the platform could not be detected: labels stay neutral then.
  const platform = useAppStore((s) => s.platform);
  const engine = platform?.engine;
  const isLlama = engine === "llamacpp";
  const backend = platform?.os === "windows" ? "CUDA" : platform?.os === "linux" ? "Vulkan" : null;
  const [hardware, setHardware] = useState<HardwareInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Memory moves as models load and unload: re-read it every few seconds, and
  // at once when the server starts, stops or another one appears.
  useEffect(() => {
    let cancelled = false;
    let inFlight = false;
    const read = () => {
      if (inFlight) return;
      inFlight = true;
      api
        .getHardwareInfo()
        .then((info) => {
          if (cancelled) return;
          setHardware(info);
          setError(null);
        })
        .catch((e) => {
          if (!cancelled) setError(String(e));
        })
        .finally(() => {
          inFlight = false;
        });
    };
    read();
    const timer = setInterval(read, HARDWARE_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [display]);

  return (
    <div className="px-8 py-6">
      <div className="flex items-center justify-between mb-6">
        <h1 className="text-2xl font-semibold tracking-tight">Dashboard</h1>
        <div className="text-xs text-zinc-500">
          {status ? "Last checked just now" : "Checking status..."}
        </div>
      </div>

      <StatusHero display={display} server={server} status={status} />

      {error && (
        <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3 mb-4">
          Hardware detection failed: {error}
        </div>
      )}

      <div className="grid grid-cols-3 gap-4 mb-6">
        <HardwareCard hardware={hardware} />

        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-3">Active model</div>
          {display === "starting" ? (
            <>
              <div className="text-lg font-semibold mb-1 truncate">{managedModel}</div>
              <div className="text-xs text-orange-400">Loading model...</div>
            </>
          ) : activeModel ? (
            <>
              <div className="text-lg font-semibold mb-1 truncate">{activeModel}</div>
              <div className="text-xs text-zinc-400">
                {display === "autostart"
                  ? "Served by Herd's auto-start"
                  : display === "external"
                  ? "Served by a server Herd does not manage"
                  : engine
                  ? `Serving via ${isLlama ? `llama.cpp${backend ? ` (${backend})` : ""}` : "MLX"}`
                  : "Serving requests"}
              </div>
            </>
          ) : (
            <>
              <div className="text-lg font-semibold text-zinc-500 mb-1">No model loaded</div>
              <div className="text-xs text-zinc-500">
                Start the server to load a model.
              </div>
            </>
          )}
        </div>

        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-3">Quick actions</div>
          <div className="space-y-2">
            <button onClick={() => setPage("models")} className="w-full text-left px-3 py-2 text-xs bg-zinc-800 hover:bg-zinc-700/70 rounded-lg border border-zinc-700">
              Download a new model
            </button>
            <button onClick={() => setPage("server")} className="w-full text-left px-3 py-2 text-xs bg-zinc-800 hover:bg-zinc-700/70 rounded-lg border border-zinc-700">
              Switch model
            </button>
          </div>
        </div>
      </div>

      <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl">
        <div className="px-5 py-3 border-b border-zinc-800 text-xs uppercase tracking-wider text-zinc-500">
          System
        </div>
        <div className="px-5 py-4 text-xs text-zinc-400 space-y-1 mono">
          {hardware ? (
            <>
              <div>
                {engine === "mlx" ? "Chip" : "CPU"}: {hardware.cpu_name}
              </div>
              {isLlama && <div>GPU: {hardware.gpu_name ?? "not detected"}</div>}
              <div>
                {hardware.os_name}: {hardware.os_version}
              </div>
              <div>
                Memory: {hardware.used_memory_gb} used / {hardware.free_memory_gb} free /{" "}
                {hardware.total_memory_gb} total (GB)
                {hardware.gpu_carveout_gb !== null &&
                  ` · ${hardware.system_memory_gb} system RAM + ${hardware.gpu_carveout_gb} GPU carve-out`}
              </div>
            </>
          ) : (
            <div className="text-zinc-600">Loading...</div>
          )}
        </div>
      </div>
    </div>
  );
}
