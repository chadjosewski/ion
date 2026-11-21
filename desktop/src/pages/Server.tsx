import { useEffect, useMemo, useRef, useState } from "react";
import { api, type Decision, type DecisionAction, type PlatformInfo, type ServerConfig } from "../api/tauri";
import { BindConfirmation, NonLoopbackWarning } from "../components/BindConfirmation";
import { isBindConfirmation, isLoopbackHost } from "../lib/bindGuard";
import { DecisionPanel, RESTART_CONTEXT, RestartPreview, StopReasonPanel } from "../components/DecisionPanel";
import { useLaunchCheck } from "../components/useLaunchCheck";
import { HerdDefaultsNotice, useLaunchPolicyFeatures } from "../components/HerdDefaults";
import { blankFieldsNote, proposalHints, showsRestartPreview } from "../lib/fieldStates";
import { checkKey } from "../lib/launchCheck";
import { applyAction, applyPatches, blocksSave, blocksStart, fieldMarks, isRefused } from "../lib/launchPolicy";
import { IntField, PORT, useInvalidFields } from "../components/IntField";
import { LlamaOptionsFields } from "../components/LlamaOptionsFields";
import { ExtensionControls } from "../components/ExtensionControls";
import { MlxOptionsFields } from "../components/MlxOptionsFields";
import { ServerContextSummary } from "../components/ContextCapacity";
import { ServingDiagnostics } from "../components/ServingDiagnostics";
import { OpenChatButton } from "../components/OpenChatButton";
import { MlxAccessNotice, MlxChatConnection } from "../components/MlxChatConnection";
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
// builds print it only with --log-prefix, which Herd passes when --help lists it
// and the Recommended flags toggle is on (without it, the content rules below decide).
// Read on llama.cpp lines only: an MLX line may start with "I " too.
const LLAMA_LEVEL = /^(?:\d+\.\d{2}\.\d{3}\.\d{3} )?([IWED]) /;

// A request llama-server answered with 4xx/5xx. Builds until 2026-06-12 log each
// request (by default only before 2026-05-14, e.g. Fedora 43/44's b5904/b6153):
// "srv  log_server_r: request: POST /v1/chat/completions 127.0.0.1 500", later
// "done request: ...", at the I level when the line has a prefix. /health answers 503
// while the model loads, which is expected. Current builds log no requests; a failed
// one shows as a W "got exception" line.
const FAILED_REQUEST = /request: (?:GET|POST|PUT|DELETE|PATCH|OPTIONS) (?!\/health\b)\S+ \S+ [45]\d{2}\b/;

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
function classifyLine(message: string, engine: PlatformInfo["engine"] | undefined): LogLevel {
  // A level the line states outright wins over the words in it, except that
  // llama-server logs a failed request at the I level.
  const llama = engine === "llamacpp" ? LLAMA_LEVEL.exec(message)?.[1] : undefined;
  const python = PYTHON_LEVEL.exec(message)?.[1];
  if (llama === "E" || python === "ERROR" || python === "CRITICAL") return "error";
  if (llama === "W" || python === "WARNING") return "warn";
  if (FAILED_REQUEST.test(message)) return "error";

  // Lines without a level: judge by what they say.
  if (!llama && !python) {
    // Raw fprintf warnings: "warning: failed to mlock ...", "warn: failed to set thread priority".
    if (/^\s*warn(?:ing)?\s*:/i.test(message)) return "warn";

    // Errors: tracebacks and the exception that ends them, CRITICAL/FATAL, HTTP 4xx/5xx.
    if (/Traceback|CRITICAL|FATAL/.test(message)) return "error";
    if (PYTHON_EXCEPTION.test(message)) return "error";
    if (/ "(?:GET|POST|PUT|DELETE|PATCH) [^"]+" [45]\d{2} /.test(message)) return "error";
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

export function Server() {
  const status = useAppStore((s) => s.serverStatus);
  const server = useAppStore((s) => s.server);
  const config = useAppStore((s) => s.serverConfig);
  const setConfig = useAppStore((s) => s.setServerConfig);
  const models = useAppStore((s) => s.models);
  const setModels = useAppStore((s) => s.setModels);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  const bumpSettingsRevision = useAppStore((s) => s.bumpSettingsRevision);
  const logs = useAppStore((s) => s.logs);
  const clearLogs = useAppStore((s) => s.clearLogs);
  const busy = useAppStore((s) => s.serverBusy);
  const setServerBusy = useAppStore((s) => s.setServerBusy);
  const clearServerStatus = useAppStore((s) => s.clearServerStatus);
  const startError = useAppStore((s) => s.startError);
  const setStartError = useAppStore((s) => s.setStartError);
  const setPresetStore = useAppStore((s) => s.setPresetStore);
  const platform = useAppStore((s) => s.platform);
  const isLlama = platform?.engine === "llamacpp";
  const features = useLaunchPolicyFeatures();

  const logsBoxRef = useRef<HTMLDivElement>(null);
  // Follow new output only while the reader is at the bottom of the logs.
  const followLogs = useRef(true);
  const [savePresetName, setSavePresetName] = useState<string | null>(null);
  const [savingPreset, setSavingPreset] = useState(false);
  const presetSaveOperation = useRef(false);
  const [confirmation, setConfirmation] = useState<{
    action: "start" | "save";
    config: ServerConfig;
    name: string | null;
    revision: number;
  } | null>(null);
  // The config holds the last valid numbers; an invalid field blocks start and save.
  const [hasInvalid, reportValidity] = useInvalidFields();
  // Hide stale Start/Save refusals during render, including late answers for
  // an older configuration. Waiting for an effect would flash old findings.
  const decisionKey = checkKey(config, `${pathsRevision}:${settingsRevision}`);
  const [startResult, setStartResult] = useState<{ key: string; decision: Decision } | null>(null);
  const startDecision = startResult?.key === decisionKey ? startResult.decision : null;
  const setStartDecision = (decision: Decision | null) => {
    setStartResult(decision ? { key: decisionKey, decision } : null);
  };
  const managed = server.phase !== "stopped";
  // While Herd runs a server, a provider that checks launches previews what a restart would
  // choose; nothing stops. Free Herd runs no check then, as before.
  const policy = useLaunchCheck(config, {
    enabled: !pathsBusy && (!managed || showsRestartPreview(features)),
    revision: `${pathsRevision}:${settingsRevision}`,
    replacingCurrent: managed,
  });
  // A restart preview describes no field of the running server and blocks no save: it shows
  // only in the restart panels.
  const startCheck = managed ? null : policy.decision;
  const marks = fieldMarks(startDecision ?? startCheck);
  const hints = proposalHints(startCheck?.applied);
  const onAction = async (action: DecisionAction) => {
    const current = useAppStore.getState();
    if (current.serverBusy || current.pathsBusy || current.serverConfig !== config) return;
    const applied = applyAction(config, action);
    setServerBusy(true);
    setStartError(null);
    try {
      if (applied.settings.length > 0) {
        await api.updateSettings(applyPatches(await api.getSettings(), applied.settings), applied.settings.map((p) => p.field));
        bumpSettingsRevision();
      }
      // A failed Settings write must not partially apply the local patches;
      // a newer edit made while saving must not be overwritten either.
      const latest = useAppStore.getState();
      if (!latest.pathsBusy && latest.pathsRevision === pathsRevision && latest.serverConfig === config) {
        setConfig(applied.config);
        setStartDecision(null);
      }
    } catch (e) {
      setStartError(String(e));
    } finally {
      setServerBusy(false);
    }
  };

  useEffect(() => { setConfirmation(null); }, [config, savePresetName, pathsRevision, pathsBusy]);
  const currentConfirmation = confirmation && !hasInvalid && !pathsBusy
    && confirmation.revision === pathsRevision
    && JSON.stringify(confirmation.config) === JSON.stringify(config)
    && (confirmation.action === "start" || confirmation.name === savePresetName)
    ? confirmation : null;

  // Load models on mount
  useEffect(() => {
    if (pathsBusy) return;
    let current = true;
    const revision = useAppStore.getState().pathsRevision;
    api
      .listModels()
      .then((list) => {
        if (!current || !setModels(list, revision)) return;
        // Auto-select the largest model if none selected
        if (!useAppStore.getState().serverConfig.model_path && list.length > 0) {
          setConfig({ model_path: list[0].path });
        }
      })
      .catch((e) => { if (current && revision === useAppStore.getState().pathsRevision) setStartError(String(e)); });
    return () => { current = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathsRevision, pathsBusy]);

  // State comes from Herd's lifecycle events; the port poll only adds
  // "autostart" and "external".
  const display = serverDisplay(server, status);

  // The auto-start server's output goes to the launcher's log file, not to
  // Herd's log events: read its tail while that server is shown.
  const [autostartLog, setAutostartLog] = useState<string[]>([]);
  const [autostartLogError, setAutostartLogError] = useState<string | null>(null);
  useEffect(() => {
    if (display !== "autostart") {
      setAutostartLog([]);
      setAutostartLogError(null);
      return;
    }
    let cancelled = false;
    const read = () =>
      api
        .readAutostartLog()
        .then((lines) => {
          if (!cancelled) {
            setAutostartLog(lines);
            setAutostartLogError(null);
          }
        })
        .catch((e) => { if (!cancelled) setAutostartLogError(String(e)); });
    read();
    const id = setInterval(read, 2000);
    return () => {
      cancelled = true;
      clearInterval(id);
    };
  }, [display]);
  const autostartLast = autostartLog[autostartLog.length - 1];

  // Auto-scroll logs
  useEffect(() => {
    // Scroll the log box only: scrollIntoView would also scroll the page.
    const box = logsBoxRef.current;
    if (box && followLogs.current) box.scrollTop = box.scrollHeight;
  }, [logs.length, autostartLog.length, autostartLast]);
  const locked = managed || busy || pathsBusy || savingPreset;
  const endpoint = server.config
    ? formatEndpoint(server.config.host, server.config.port)
    : status?.endpoint;
  // A stop that gave up leaves the server Stopping; allow another attempt.
  const canStop =
    !busy && (server.phase === "starting" || server.phase === "ready" || server.stop_error !== null);

  // Guards read the store directly: a double-click fires before React re-renders.
  const handleStart = async (confirmed = false) => {
    const { serverBusy, server: current, pathsBusy } = useAppStore.getState();
    if (serverBusy || pathsBusy || current.phase !== "stopped") return;
    if (confirmed && currentConfirmation?.action !== "start") return;
    if (!config.model_path) {
      setStartError("Select a model first");
      return;
    }
    setStartError(null);
    setStartDecision(null);
    setServerBusy(true);
    try {
      if (confirmed || isLoopbackHost(config.host)) clearLogs();
      const outcome = await api.startServer(config, confirmed);
      if (isBindConfirmation(outcome)) {
        setConfirmation({ action: "start", config: { ...config }, name: null, revision: pathsRevision });
        return;
      }
      if (isRefused(outcome)) {
        setStartDecision(outcome.decision);
        setConfirmation(null);
        return;
      }
      setConfirmation(null);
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

  // The platform's service manager stops the auto-start job.
  const handleStopAutostart = async () => {
    if (useAppStore.getState().serverBusy) return;
    setStartError(null);
    setServerBusy(true);
    try {
      await api.stopAutostartServer();
      clearServerStatus();
    } catch (e) {
      setStartError(String(e));
    } finally {
      setServerBusy(false);
    }
  };

  const handleSavePreset = async (confirmed = false) => {
    const revision = useAppStore.getState().pathsRevision;
    if (useAppStore.getState().pathsBusy || presetSaveOperation.current) return;
    if (confirmed && currentConfirmation?.action !== "save") return;
    if (!savePresetName || !savePresetName.trim()) {
      setStartError("Preset name is required");
      return;
    }
    if (!config.model_path) {
      setStartError("Pick a model first");
      return;
    }
    presetSaveOperation.current = true;
    setSavingPreset(true);
    setStartDecision(null);
    try {
      const outcome = await api.createPreset(
        savePresetName.trim(),
        config.model_path,
        config.host,
        config.port,
        config,
        confirmed
      );
      if (isBindConfirmation(outcome)) {
        setConfirmation({ action: "save", config: { ...config }, name: savePresetName, revision });
        return;
      }
      if (isRefused(outcome)) {
        setStartDecision(outcome.decision);
        setConfirmation(null);
        return;
      }
      setConfirmation(null);
      const store = await api.listPresets();
      setPresetStore(store.presets, store.default_id, revision);
      setSavePresetName(null);
      setStartError(null);
    } catch (e) {
      setStartError(String(e));
    } finally {
      presetSaveOperation.current = false;
      setSavingPreset(false);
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
          {display === "autostart" && (
            <>
              <span className="pulse-dot" />
              <span className="text-cyan-400">Running (auto-start)</span>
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
      {server.stop_reason && <StopReasonPanel reason={server.stop_reason} />}

      {currentConfirmation && (
        <BindConfirmation host={currentConfirmation.config.host} port={currentConfirmation.config.port}
          action={currentConfirmation.action} busy={busy || savingPreset}
          onConfirm={() => currentConfirmation.action === "start" ? handleStart(true) : handleSavePreset(true)}
          onCancel={() => setConfirmation(null)} />
      )}

      {isLlama && <HerdDefaultsNotice />}
      {managed && <RestartPreview check={policy.decision} running={server.launch} />}
      {policy.decision && <DecisionPanel decision={policy.decision} onAction={managed ? undefined : onAction} onRecheck={policy.recheck} busy={busy || savingPreset}
        context={managed ? RESTART_CONTEXT : undefined} />}
      {startDecision && <DecisionPanel decision={startDecision} onAction={onAction} busy={busy || savingPreset} />}

      {display === "autostart" && (
        <div className="bg-gradient-to-br from-cyan-900/20 to-zinc-900 border border-cyan-800/40 rounded-xl p-4 mb-4 flex items-center justify-between gap-4">
          <div className="min-w-0">
            <div className="flex items-center gap-2 mb-1">
              <span className="pulse-dot" />
              <span className="text-xs uppercase tracking-wider text-cyan-400 font-semibold">
                Auto-start is serving
              </span>
            </div>
            <div className="text-sm font-semibold truncate">
              {status?.autostart?.preset_name ?? "Herd's auto-start preset"}
            </div>
            <div className="text-[11px] text-zinc-400 mt-0.5">
              Started at login by <span className="mono">{status?.autostart?.label}</span> on{" "}
              <span className="mono">{endpoint}</span>. Stop it to start another model here; it
              starts again at your next login.
            </div>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <OpenChatButton
              endpoint={endpoint}
              className="px-4 py-2 text-xs bg-cyan-500 hover:bg-cyan-400 text-zinc-950 font-semibold rounded-lg"
            />
            <button
              onClick={handleStopAutostart}
              disabled={busy}
              className="px-4 py-2 text-xs bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 text-rose-400 rounded-lg border border-rose-500/30 font-semibold"
            >
              {busy ? "Stopping..." : "Stop"}
            </button>
          </div>
        </div>
      )}

      <MlxChatConnection className="mb-4" />

      <div className="mb-4"><ServingDiagnostics /></div>

      <div className="grid grid-cols-5 gap-4" style={{ height: "620px" }}>
        {/* Config pane */}
        <div className="col-span-2 bg-zinc-800/40 border border-zinc-800 rounded-xl p-5 flex flex-col">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">Configuration</div>

          <div className="space-y-4 flex-1">
            <div>
              <label className="text-[11px] text-zinc-400 block mb-1.5">Model</label>
              {models.length === 0 ? (
                <div className="text-xs text-zinc-500 bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2">
                  No models found in the configured models folder.{" "}
                  <button type="button" onClick={() => useAppStore.getState().setPage("settings")}
                    className="text-sky-400 hover:text-sky-300 underline underline-offset-2">Check Settings</button>
                </div>
              ) : (
                <select
                  value={config.model_path}
                  onChange={(e) => setConfig({ model_path: e.target.value })}
                  disabled={locked}
                  aria-invalid={!!marks.model_path}
                  aria-describedby={marks.model_path ? "server-model-mark" : undefined}
                  className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 text-xs disabled:opacity-50 ${
                    marks.model_path ? "border-rose-500/50" : "border-zinc-800"
                  }`}
                >
                  {models.map((m) => (
                    <option key={m.path} value={m.path}>
                      {m.name} — {formatBytes(m.size_bytes)}
                    </option>
                  ))}
                </select>
              )}
              {marks.model_path && <div id="server-model-mark" className="text-[10px] text-rose-400 mt-1">{marks.model_path}</div>}
              {selectedModel && (
                <div className="text-[10px] text-zinc-600 mono mt-1 truncate">
                  {selectedModel.path}
                </div>
              )}
            </div>

            {selectedModel && <ServerContextSummary model={selectedModel} config={config} applied={startCheck?.applied} />}

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="text-[11px] text-zinc-400 block mb-1.5">Host</label>
                <input
                  type="text"
                  value={config.host}
                  onChange={(e) => setConfig({ host: e.target.value })}
                  disabled={locked}
                  aria-invalid={!!marks.host}
                  className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 text-xs mono disabled:opacity-50 ${
                    marks.host ? "border-rose-500/50" : "border-zinc-800"
                  }`}
                />
                {marks.host && <div className="text-[10px] text-rose-400 mt-1">{marks.host}</div>}
              </div>
              <div>
                <label className="text-[11px] text-zinc-400 block mb-1.5">Port</label>
                <IntField
                  name="port"
                  bounds={PORT}
                  value={config.port}
                  onChange={(port) => {
                    if (port !== null) setConfig({ port });
                  }}
                  onValidity={reportValidity}
                  disabled={locked}
                  mark={marks.port}
                />
              </div>
            </div>

            <NonLoopbackWarning host={config.host} isMlx={platform?.engine === "mlx"} />
            {platform?.engine === "mlx" && <MlxAccessNotice />}

            {isLlama && (
              <LlamaOptionsFields
                options={config}
                onChange={setConfig}
                onValidity={reportValidity}
                disabled={locked}
                note={blankFieldsNote("Blank fields use the defaults from Settings. Saved with presets.", features)}
                marks={marks}
                hints={hints}
              />
            )}
            {platform?.engine === "mlx" && <MlxOptionsFields options={config} onChange={(patch) => setConfig({ ...config, ...patch })}
              onValidity={reportValidity} disabled={locked} marks={marks} />}
            <ExtensionControls
              scope="launch"
              values={config.extensions}
              onChange={(extensions) => setConfig({ ...config, extensions })}
              onValidity={reportValidity}
              disabled={locked}
              marks={marks}
            />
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
            ) : display === "autostart" ? (
              <button
                onClick={handleStopAutostart}
                disabled={busy}
                className="w-full px-4 py-2.5 text-sm bg-rose-500/10 hover:bg-rose-500/20 disabled:opacity-50 disabled:hover:bg-rose-500/10 text-rose-400 rounded-lg border border-rose-500/30 font-semibold"
              >
                {busy ? "Stopping..." : "Stop auto-start server"}
              </button>
            ) : (
              <button
                onClick={() => handleStart()}
                disabled={busy || savingPreset || pathsBusy || currentConfirmation !== null || display === "external" || !config.model_path || hasInvalid
                  // Policy refusals disable Start here, not through useInvalidFields: hasInvalid also blocks saves, and only a decision with blocks_save may block a save.
                  || blocksStart(policy.decision)}
                className="w-full px-4 py-2.5 text-sm bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 rounded-lg font-semibold"
              >
                {busy ? "Starting..." : "Start server"}
              </button>
            )}
            {(display === "ready" || display === "autostart" || display === "external") && (
              <OpenChatButton
                endpoint={endpoint}
                className="w-full px-4 py-2 text-xs bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg border border-zinc-700"
              />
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
                disabled={pathsBusy || savingPreset || !config.model_path || hasInvalid || blocksSave(startCheck)}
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
                  disabled={savingPreset}
                  autoFocus
                  className="flex-1 bg-zinc-900 border border-zinc-800 rounded px-3 py-2 text-xs"
                />
                <button
                  onClick={() => handleSavePreset()}
                  disabled={pathsBusy || savingPreset || currentConfirmation !== null || hasInvalid || blocksSave(startCheck)}
                  className="px-3 py-2 text-xs bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded"
                >
                  Save
                </button>
                <button
                  onClick={() => setSavePresetName(null)}
                  disabled={savingPreset}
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
            <div className="text-xs uppercase tracking-wider text-zinc-500">
              {display === "autostart" ? "Auto-start logs" : "Live logs"}
            </div>
            {display !== "autostart" && (
              <button
                onClick={clearLogs}
                className="text-[10px] text-zinc-500 hover:text-zinc-300"
              >
                Clear
              </button>
            )}
          </div>
          <div
            ref={logsBoxRef}
            onScroll={(e) => {
              const box = e.currentTarget;
              followLogs.current = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
            }}
            className="flex-1 overflow-y-auto py-2"
          >
            {display === "autostart" ? (
              autostartLog.length === 0 ? (
                <div className="text-center text-xs text-zinc-600 py-8">
                  {autostartLogError ?? "The auto-start log is empty."}
                </div>
              ) : (
                autostartLog.map((message, i) => {
                  const style = LEVEL_STYLES[classifyLine(message, platform?.engine)];
                  return (
                    <div key={i} className="mono text-[11px] px-3 py-0.5 leading-relaxed">
                      <span className={`mr-2 ${style.color}`}>{style.label}</span>
                      <span className="text-zinc-300">{message}</span>
                    </div>
                  );
                })
              )
            ) : logs.length === 0 ? (
              <div className="text-center text-xs text-zinc-600 py-8">
                {managed ? "Waiting for output..." : "Start the server to see logs"}
              </div>
            ) : (
              logs.map((line, i) => {
                const level = classifyLine(line.message, platform?.engine);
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
          </div>
        </div>
      </div>
    </div>
  );
}
