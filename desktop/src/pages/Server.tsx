import { useEffect, useMemo, useRef, useState } from "react";
import { api, type Settings as AppSettings } from "../api/tauri";
import { formatEndpoint, serverDisplay, useAppStore } from "../store/appStore";

function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(1024));
  return `${(bytes / Math.pow(1024, i)).toFixed(1)} ${units[i]}`;
}

function formatTime(ts: number): string {
  const d = new Date(ts);
  return d.toTimeString().slice(0, 8);
}

type LogLevel = "info" | "ok" | "access" | "warn" | "error";

// llama.cpp's level marker (common/log.cpp): an optional "M.ss.ms.us" timestamp,
// then I, W, E or D and a space. Printed by default since 2026-05-14; older
// builds print it only with --log-prefix.
const LLAMA_LEVEL = /^(?:\d+\.\d{2}\.\d{3}\.\d{3} )?([IWED]) /;

// mlx_lm.server logs "%(asctime)s - %(levelname)s - %(message)s".
const PYTHON_LEVEL =
  /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2},\d{3} - (DEBUG|INFO|WARNING|ERROR|CRITICAL) - /;

// The line that ends a Python traceback: "ValueError: ...", "KeyError: 'x'",
// "huggingface_hub.errors.RepositoryNotFoundError: ...".
const PYTHON_EXCEPTION = /^(?:[A-Za-z_]\w*\.)*(?:[A-Z]\w*)?(?:Error|Exception)(?::|$)/;

// Milestones: the model is loaded and the server is ready to serve. llama-server
// prints "listening on http://..." after the model loads (older builds: "server is
// listening on http://..."); the pre-load "HTTP server is listening, ..." is no milestone.
const MILESTONE = /model loaded|listening on (?:https?|unix):\/\/|\[herd\] server ready/;

// Classify an mlx_lm.server or llama-server log line by content.
// Both write most output to stderr, so we cannot trust the stream alone.
function classifyLine(message: string): LogLevel {
  // A level the line states outright wins over the words in it.
  const llama = LLAMA_LEVEL.exec(message)?.[1];
  const python = PYTHON_LEVEL.exec(message)?.[1];
  if (llama === "E" || python === "ERROR" || python === "CRITICAL") return "error";
  if (llama === "W" || python === "WARNING") return "warn";

  // Lines without a level: judge by what they say.
  if (!llama && !python) {
    // Raw fprintf warnings: "warning: failed to mlock ...", "warn: failed to set thread priority".
    if (/^\s*warn(?:ing)?\s*:/i.test(message)) return "warn";

    // Errors: tracebacks and the exception that ends them, CRITICAL/FATAL, HTTP 4xx/5xx.
    if (/Traceback|CRITICAL|FATAL/.test(message)) return "error";
    if (PYTHON_EXCEPTION.test(message)) return "error";
    if (/ "(?:GET|POST|PUT|DELETE|PATCH) [^"]+" [45]\d{2} /.test(message)) return "error";
    // llama-server logged each request until 2026-06-12 (by default only before 2026-05-14,
    // e.g. Fedora 43/44's b5904/b6153): "srv  log_server_r: request: POST
    // /v1/chat/completions 127.0.0.1 500", later "done request: ...". /health answers 503
    // while the model loads, which is expected. Current builds log no requests; a failed
    // one shows as a W "got exception" line.
    if (/request: (?:GET|POST|PUT|DELETE|PATCH|OPTIONS) (?!\/health\b)\S+ \S+ [45]\d{2}\b/.test(message)) return "error";
    // ERROR/Error words, and unmarked llama.cpp errors: "error loading model", "failed to load model".
    if (/\b(error|failed)\b/i.test(message) && !/UserWarning/.test(message)) return "error";

    // Warnings: Python UserWarning, Warning, warnings.warn, or llama.cpp "warn"/"warning".
    if (/UserWarning|Warning:|warnings\.warn/.test(message)) return "warn";
    if (/\bwarn(ing)?\b/i.test(message)) return "warn";
  }

  if (MILESTONE.test(message)) return "ok";

  // HTTP access lines: llama-server's log_server_r (builds before 2026-06-12, as above;
  // Fedora 45's b9840 and later log none), mlx_lm.server's "GET /path HTTP/1.1" 200.
  if (/log_server_r: request:|request: (?:GET|POST|PUT|DELETE|PATCH|OPTIONS) /.test(message)) return "access";
  if (/ "(?:GET|POST|PUT|DELETE|PATCH) [^"]+" [23]\d{2}\b/.test(message)) return "access";

  // Everything else is info — " - INFO - ", load progress, our own [herd] prefixes, etc.
  return "info";
}

const LEVEL_STYLES: Record<LogLevel, { label: string; color: string }> = {
  info: { label: "INFO", color: "text-cyan-400" },
  ok: { label: "OK  ", color: "text-sky-400" },
  access: { label: "HTTP", color: "text-zinc-500" },
  warn: { label: "WARN", color: "text-orange-400" },
  error: { label: "ERR ", color: "text-rose-400" },
};

/** Parse an optional numeric input; blank means "use the default". */
function optionalInt(value: string): number | null {
  if (value.trim() === "") return null;
  const n = parseInt(value, 10);
  return Number.isNaN(n) ? null : n;
}

export function Server() {
  const status = useAppStore((s) => s.serverStatus);
  const server = useAppStore((s) => s.server);
  const config = useAppStore((s) => s.serverConfig);
  const setConfig = useAppStore((s) => s.setServerConfig);
  const models = useAppStore((s) => s.models);
  const setModels = useAppStore((s) => s.setModels);
  const logs = useAppStore((s) => s.logs);
  const clearLogs = useAppStore((s) => s.clearLogs);
  const busy = useAppStore((s) => s.serverBusy);
  const setServerBusy = useAppStore((s) => s.setServerBusy);
  const startError = useAppStore((s) => s.startError);
  const setStartError = useAppStore((s) => s.setStartError);
  const setPresetStore = useAppStore((s) => s.setPresetStore);
  const platform = useAppStore((s) => s.platform);
  const isLlama = platform?.engine === "llamacpp";

  const [defaults, setDefaults] = useState<AppSettings | null>(null);
  const logsEndRef = useRef<HTMLDivElement>(null);
  const [savePresetName, setSavePresetName] = useState<string | null>(null);

  // Load models on mount
  useEffect(() => {
    api
      .listModels()
      .then((list) => {
        setModels(list);
        // Auto-select the largest model if none selected
        if (!config.model_path && list.length > 0) {
          setConfig({ model_path: list[0].path });
        }
      })
      .catch((e) => setStartError(String(e)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Settings supply the llama.cpp defaults shown as placeholders
  useEffect(() => {
    if (!isLlama) return;
    api.getSettings().then(setDefaults).catch(() => {});
  }, [isLlama]);

  // Auto-scroll logs
  useEffect(() => {
    logsEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [logs.length]);

  // State comes from Herd's lifecycle events; the port poll only adds "external".
  const display = serverDisplay(server, status);
  const managed = server.phase !== "stopped";
  const locked = managed || busy;
  const endpoint = server.config
    ? formatEndpoint(server.config.host, server.config.port)
    : status?.endpoint;
  // A stop that gave up leaves the server Stopping; allow another attempt.
  const canStop =
    !busy && (server.phase === "starting" || server.phase === "ready" || server.stop_error !== null);

  // Guards read the store directly: a double-click fires before React re-renders.
  const handleStart = async () => {
    const { serverBusy, server: current } = useAppStore.getState();
    if (serverBusy || current.phase !== "stopped") return;
    if (!config.model_path) {
      setStartError("Select a model first");
      return;
    }
    setStartError(null);
    setServerBusy(true);
    try {
      clearLogs();
      await api.startServer(config);
    } catch (e) {
      setStartError(String(e));
    } finally {
      setServerBusy(false);
    }
  };

  const handleStop = async () => {
    if (useAppStore.getState().serverBusy) return;
    setStartError(null);
    setServerBusy(true);
    try {
      await api.stopServer();
    } catch (e) {
      setStartError(String(e));
    } finally {
      setServerBusy(false);
    }
  };

  const handleSavePreset = async () => {
    if (!savePresetName || !savePresetName.trim()) {
      setStartError("Preset name is required");
      return;
    }
    if (!config.model_path) {
      setStartError("Pick a model first");
      return;
    }
    try {
      await api.createPreset(
        savePresetName.trim(),
        config.model_path,
        config.host,
        config.port,
        config
      );
      const store = await api.listPresets();
      setPresetStore(store.presets, store.default_id);
      setSavePresetName(null);
      setStartError(null);
    } catch (e) {
      setStartError(String(e));
    }
  };

  const selectedModel = useMemo(
    () => models.find((m) => m.path === config.model_path),
    [models, config.model_path]
  );

  return (
    <div className="px-8 py-6">
      <div className="flex items-center justify-between mb-6">
        <h1 className="text-2xl font-semibold tracking-tight">Server</h1>
        <div className="flex items-center gap-2 text-xs">
          {display === "ready" && (
            <>
              <span className="pulse-dot" />
              <span className="text-cyan-400">Running</span>
            </>
          )}
          {(display === "starting" || display === "stopping") && (
            <>
              <span className="w-2.5 h-2.5 rounded-full bg-orange-400 animate-pulse" />
              <span className="text-orange-400">
                {display === "starting" ? "Starting (loading model)" : "Stopping"}
              </span>
            </>
          )}
          {display === "external" && (
            <>
              <span className="w-2.5 h-2.5 rounded-full bg-sky-400" />
              <span className="text-sky-400">External server</span>
            </>
          )}
          {display === "stopped" ? (
            <>
              <span className="w-2.5 h-2.5 rounded-full bg-zinc-700" />
              <span className="text-zinc-500">Stopped</span>
            </>
          ) : (
            <span className="text-zinc-500 mono">· {endpoint}</span>
          )}
        </div>
      </div>

      {(startError ?? server.stop_error) && (
        <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3 mb-4">
          {startError ?? server.stop_error}
        </div>
      )}

      <div className="grid grid-cols-5 gap-4" style={{ height: "620px" }}>
        {/* Config pane */}
        <div className="col-span-2 bg-zinc-800/40 border border-zinc-800 rounded-xl p-5 flex flex-col">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">Configuration</div>

          <div className="space-y-4 flex-1">
            <div>
              <label className="text-[11px] text-zinc-400 block mb-1.5">Model</label>
              {models.length === 0 ? (
                <div className="text-xs text-zinc-500 bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2">
                  No models found in <span className="mono">~/models</span>
                </div>
              ) : (
                <select
                  value={config.model_path}
                  onChange={(e) => setConfig({ model_path: e.target.value })}
                  disabled={locked}
                  className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs disabled:opacity-50"
                >
                  {models.map((m) => (
                    <option key={m.path} value={m.path}>
                      {m.name} — {formatBytes(m.size_bytes)}
                    </option>
                  ))}
                </select>
              )}
              {selectedModel && (
                <div className="text-[10px] text-zinc-600 mono mt-1 truncate">
                  {selectedModel.path}
                </div>
              )}
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="text-[11px] text-zinc-400 block mb-1.5">Host</label>
                <input
                  type="text"
                  value={config.host}
                  onChange={(e) => setConfig({ host: e.target.value })}
                  disabled={locked}
                  className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50"
                />
              </div>
              <div>
                <label className="text-[11px] text-zinc-400 block mb-1.5">Port</label>
                <input
                  type="number"
                  value={config.port}
                  onChange={(e) => setConfig({ port: parseInt(e.target.value || "8080", 10) })}
                  disabled={locked}
                  className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50"
                />
              </div>
            </div>

            {isLlama && (
              <div className="pt-3 border-t border-zinc-800/60 space-y-3">
                <div className="text-[11px] uppercase tracking-wider text-zinc-500">
                  llama.cpp options
                </div>
                <div className="grid grid-cols-3 gap-3">
                  <div>
                    <label className="text-[11px] text-zinc-400 block mb-1.5">Context size</label>
                    <input
                      type="number"
                      value={config.ctx_size ?? ""}
                      placeholder={String(defaults?.ctx_size ?? "default")}
                      onChange={(e) => setConfig({ ctx_size: optionalInt(e.target.value) })}
                      disabled={locked}
                      className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50"
                    />
                  </div>
                  <div>
                    <label className="text-[11px] text-zinc-400 block mb-1.5">GPU layers</label>
                    <input
                      type="number"
                      value={config.n_gpu_layers ?? ""}
                      placeholder={String(defaults?.n_gpu_layers ?? "default")}
                      onChange={(e) => setConfig({ n_gpu_layers: optionalInt(e.target.value) })}
                      disabled={locked}
                      className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50"
                    />
                  </div>
                  <div>
                    <label className="text-[11px] text-zinc-400 block mb-1.5">Threads</label>
                    <input
                      type="number"
                      value={config.threads ?? ""}
                      placeholder={defaults?.threads != null ? String(defaults.threads) : "auto"}
                      onChange={(e) => setConfig({ threads: optionalInt(e.target.value) })}
                      disabled={locked}
                      className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50"
                    />
                  </div>
                </div>
                <div>
                  <label className="text-[11px] text-zinc-400 block mb-1.5">Extra arguments</label>
                  <input
                    type="text"
                    value={config.extra_args ?? ""}
                    placeholder={
                      defaults?.extra_args
                        ? `Settings adds: ${defaults.extra_args}`
                        : 'e.g. --batch-size 512 --alias "Llama 3.3 70B"'
                    }
                    onChange={(e) => setConfig({ extra_args: e.target.value || null })}
                    disabled={locked}
                    className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50"
                  />
                </div>
                <div className="text-[10px] text-zinc-600">
                  Blank fields use the defaults from Settings. Saved with presets.
                </div>
              </div>
            )}
          </div>

          <div className="pt-4 border-t border-zinc-800 space-y-2">
            {managed ? (
              <button
                onClick={handleStop}
                disabled={!canStop}
                className="w-full px-4 py-2.5 text-sm bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 disabled:hover:bg-rose-500/10 text-rose-400 rounded-lg border border-rose-500/30 font-semibold"
              >
                {server.phase !== "stopping"
                  ? "Stop server"
                  : canStop
                    ? "Retry stop"
                    : "Stopping..."}
              </button>
            ) : (
              <button
                onClick={handleStart}
                disabled={busy || display === "external" || !config.model_path}
                className="w-full px-4 py-2.5 text-sm bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 rounded-lg font-semibold"
              >
                {busy ? "Starting..." : "Start server"}
              </button>
            )}
            {display === "external" && (
              <div className="text-[11px] text-sky-400/80">
                A server Herd does not manage is answering on{" "}
                <span className="mono">{endpoint}</span>. Herd cannot stop it: stop it where
                it was started, or choose another port.
              </div>
            )}
            {savePresetName === null ? (
              <button
                onClick={() => setSavePresetName("")}
                disabled={!config.model_path}
                className="w-full px-4 py-2 text-xs bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-300 rounded-lg border border-zinc-700"
              >
                Save current config as preset
              </button>
            ) : (
              <div className="flex gap-2">
                <input
                  type="text"
                  placeholder="Preset name"
                  value={savePresetName}
                  onChange={(e) => setSavePresetName(e.target.value)}
                  autoFocus
                  className="flex-1 bg-zinc-900 border border-zinc-800 rounded px-3 py-2 text-xs"
                />
                <button
                  onClick={handleSavePreset}
                  className="px-3 py-2 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded"
                >
                  Save
                </button>
                <button
                  onClick={() => setSavePresetName(null)}
                  className="px-3 py-2 text-xs bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded border border-zinc-700"
                >
                  Cancel
                </button>
              </div>
            )}
          </div>
        </div>

        {/* Logs pane */}
        <div className="col-span-3 bg-zinc-950 border border-zinc-800 rounded-xl flex flex-col overflow-hidden">
          <div className="flex items-center justify-between px-4 py-2.5 border-b border-zinc-800">
            <div className="text-xs uppercase tracking-wider text-zinc-500">Live logs</div>
            <button
              onClick={clearLogs}
              className="text-[10px] text-zinc-500 hover:text-zinc-300"
            >
              Clear
            </button>
          </div>
          <div className="flex-1 overflow-y-auto py-2">
            {logs.length === 0 ? (
              <div className="text-center text-xs text-zinc-600 py-8">
                {managed ? "Waiting for output..." : "Start the server to see logs"}
              </div>
            ) : (
              logs.map((line, i) => {
                const level = classifyLine(line.message);
                const style = LEVEL_STYLES[level];
                return (
                  <div
                    key={i}
                    className="mono text-[11px] px-3 py-0.5 leading-relaxed"
                  >
                    <span className="text-zinc-600">{formatTime(line.ts)}</span>
                    <span className={`mx-2 ${style.color}`}>{style.label}</span>
                    <span className="text-zinc-300">{line.message}</span>
                  </div>
                );
              })
            )}
            <div ref={logsEndRef} />
          </div>
        </div>
      </div>
    </div>
  );
}
