import { useEffect, useState } from "react";
import {
  api,
  type EnvironmentInfo,
  type AutostartStatus,
  type Settings as AppSettings,
  type UnitState,
} from "../api/tauri";
import { EXTRA_ARGS_EXAMPLE, ExtraArgsField } from "../components/ExtraArgsField";
import {
  CTX_SIZE,
  GPU_LAYERS,
  IntField,
  PORT,
  THREADS,
  useInvalidFields,
} from "../components/IntField";
import { useAppStore } from "../store/appStore";

export function Settings() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [env, setEnv] = useState<EnvironmentInfo | null>(null);
  const [agent, setAgent] = useState<AutostartStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // An invalid number field or extra-arguments value blocks saving the server defaults.
  const [hasInvalid, reportValidity] = useInvalidFields();

  const defaultPresetId = useAppStore((s) => s.defaultPresetId);
  const presets = useAppStore((s) => s.presets);
  const setPresetStore = useAppStore((s) => s.setPresetStore);
  const setHfAuthed = useAppStore((s) => s.setHfAuthed);
  // Unset when the platform could not be detected: labels stay neutral then.
  const engine = useAppStore((s) => s.platform?.engine);
  const isLlama = engine === "llamacpp";

  const defaultPreset = presets.find((p) => p.id === defaultPresetId);

  const loadAll = async () => {
    try {
      const [s, e, a] = await Promise.all([
        api.getSettings(),
        api.getEnvironmentInfo(),
        api.getAutostartStatus(),
      ]);
      setSettings(s);
      setEnv(e);
      setAgent(a);
    } catch (e) {
      setError(String(e));
    }
  };

  useEffect(() => {
    loadAll();
  }, []);

  const handleSaveServerDefaults = async () => {
    if (!settings) return;
    try {
      await api.updateSettings(settings);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  };

  // A conflicting Linux-AMD llama-server.service needs a confirming second click.
  const [pendingInstall, setPendingInstall] = useState(false);
  // When the unit did not start right away, and when it will.
  const [installNote, setInstallNote] = useState<string | null>(null);

  const handleInstallAgent = async () => {
    if (agent?.conflict && !pendingInstall) {
      setPendingInstall(true);
      return;
    }
    setBusy(true);
    setError(null);
    setInstallNote(null);
    try {
      const outcome = await api.installAutostart(pendingInstall);
      setAgent(outcome.autostart);
      if (outcome.status === "confirm_conflict") {
        // The TUI's unit turned up after the status was read: confirm first.
        setPendingInstall(true);
      } else {
        setPendingInstall(false);
        setInstallNote(outcome.note);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleRemoveAgent = async () => {
    setBusy(true);
    setError(null);
    setInstallNote(null);
    setPendingInstall(false);
    try {
      const status = await api.uninstallAutostart();
      setAgent(status);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleClearHfToken = async () => {
    try {
      await api.clearHfToken();
      setHfAuthed(false);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  };

  const handleClearPresets = async () => {
    try {
      await api.clearAllPresets();
      const store = await api.listPresets();
      setPresetStore(store.presets, store.default_id);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  };

  // 2-click confirmation helpers for destructive actions
  const [pendingClearToken, setPendingClearToken] = useState(false);
  const [pendingClearPresets, setPendingClearPresets] = useState(false);

  const clearTokenClick = () => {
    if (!pendingClearToken) {
      setPendingClearToken(true);
      return;
    }
    handleClearHfToken();
    setPendingClearToken(false);
  };
  const clearPresetsClick = () => {
    if (!pendingClearPresets) {
      setPendingClearPresets(true);
      return;
    }
    handleClearPresets();
    setPendingClearPresets(false);
  };

  // Why the installed systemd unit is failing, and what to do about it.
  const failure =
    agent?.installed && agent.unit && isFailing(agent.unit)
      ? describeFailure(agent, agent.unit)
      : null;

  return (
    <div className="px-8 py-6">
      <h1 className="text-2xl font-semibold tracking-tight mb-6">Settings</h1>

      {error && (
        <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3 mb-4">
          {error}
        </div>
      )}

      <div className="space-y-4 max-w-2xl">
        {/* Server defaults */}
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">
            Server defaults
          </div>
          {settings ? (
            <div className="space-y-3">
              <div className="grid grid-cols-2 gap-3">
                <div>
                  <label className="text-[11px] text-zinc-400 block mb-1.5">Host</label>
                  <input
                    type="text"
                    value={settings.default_host}
                    onChange={(e) =>
                      setSettings({ ...settings, default_host: e.target.value })
                    }
                    className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
                  />
                </div>
                <div>
                  <label className="text-[11px] text-zinc-400 block mb-1.5">Port</label>
                  <IntField
                    name="default_port"
                    bounds={PORT}
                    value={settings.default_port}
                    onChange={(port) => {
                      if (port !== null) setSettings({ ...settings, default_port: port });
                    }}
                    onValidity={reportValidity}
                  />
                </div>
              </div>
              {isLlama && (
                <div className="pt-3 border-t border-zinc-800/60 space-y-3">
                  <div className="text-[11px] uppercase tracking-wider text-zinc-500">
                    llama.cpp
                  </div>
                  <div>
                    <label className="text-[11px] text-zinc-400 block mb-1.5">
                      llama-server binary
                    </label>
                    <input
                      type="text"
                      value={settings.llama_server_path ?? ""}
                      placeholder={
                        env?.llama_server_path ??
                        "Auto-detect (Linux-AMD/build/bin, then PATH, then ~/llama.cpp/build/bin)"
                      }
                      onChange={(e) =>
                        setSettings({ ...settings, llama_server_path: e.target.value || null })
                      }
                      className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
                    />
                  </div>
                  <div className="grid grid-cols-3 gap-3">
                    <div>
                      <label className="text-[11px] text-zinc-400 block mb-1.5">Context size</label>
                      <IntField
                        name="ctx_size"
                        bounds={CTX_SIZE}
                        value={settings.ctx_size}
                        onChange={(ctx_size) => setSettings({ ...settings, ctx_size })}
                        onValidity={reportValidity}
                      />
                    </div>
                    <div>
                      <label className="text-[11px] text-zinc-400 block mb-1.5">GPU layers</label>
                      <IntField
                        name="n_gpu_layers"
                        bounds={GPU_LAYERS}
                        value={settings.n_gpu_layers}
                        onChange={(n_gpu_layers) => setSettings({ ...settings, n_gpu_layers })}
                        onValidity={reportValidity}
                      />
                    </div>
                    <div>
                      <label className="text-[11px] text-zinc-400 block mb-1.5">Threads</label>
                      <IntField
                        name="threads"
                        bounds={THREADS}
                        value={settings.threads}
                        placeholder="auto"
                        onChange={(threads) => setSettings({ ...settings, threads })}
                        onValidity={reportValidity}
                      />
                    </div>
                  </div>
                  <div>
                    <label className="text-[11px] text-zinc-400 block mb-1.5">Extra arguments</label>
                    <ExtraArgsField
                      value={settings.extra_args}
                      placeholder={EXTRA_ARGS_EXAMPLE}
                      onChange={(extra_args) => setSettings({ ...settings, extra_args })}
                      onValidity={reportValidity}
                    />
                  </div>
                  <div className="flex items-start justify-between gap-4">
                    <div>
                      <div className="text-[11px] text-zinc-400">Recommended flags</div>
                      <div className="text-[10px] text-zinc-600 mt-0.5">
                        Adds flash attention (<span className="mono">--flash-attn on</span>), mmap
                        off (<span className="mono">--load-mode none</span>, or{" "}
                        <span className="mono">--no-mmap</span> on older builds) and the log prefix
                        (<span className="mono">--log-prefix</span>), each in the form this
                        llama-server's <span className="mono">--help</span> lists. Off, Herd adds
                        none of them and does not run <span className="mono">--help</span>. Extra
                        arguments come after them and win.
                      </div>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={settings.recommended_flags}
                      aria-label="Recommended flags"
                      onClick={() =>
                        setSettings({ ...settings, recommended_flags: !settings.recommended_flags })
                      }
                      className={`relative flex-shrink-0 w-9 h-5 rounded-full border transition-colors ${
                        settings.recommended_flags
                          ? "bg-sky-500 border-sky-400"
                          : "bg-zinc-800 border-zinc-700"
                      }`}
                    >
                      <span
                        className={`absolute top-0.5 left-0.5 w-3.5 h-3.5 rounded-full transition-transform ${
                          settings.recommended_flags ? "translate-x-4 bg-zinc-950" : "bg-zinc-500"
                        }`}
                      />
                    </button>
                  </div>
                </div>
              )}
              <button
                onClick={handleSaveServerDefaults}
                disabled={hasInvalid}
                className="px-4 py-2 text-xs bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded-lg"
              >
                Save defaults
              </button>
            </div>
          ) : (
            <div className="text-xs text-zinc-500">Loading…</div>
          )}
        </div>

        {/* Auto-start */}
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">
            Auto-start on login
          </div>
          {agent ? (
            <>
              <div className="flex items-center justify-between mb-3">
                <div>
                  <div className="text-sm">
                    {agent.installed ? (
                      <span className="text-cyan-400">Installed</span>
                    ) : (
                      <span className="text-zinc-500">Not installed</span>
                    )}
                    {agent.installed && agent.kind === "launchagent" && agent.loaded && (
                      <span className="ml-2 text-[10px] uppercase tracking-wider text-cyan-400 bg-cyan-500/10 border border-cyan-500/30 rounded px-1.5 py-0.5">
                        loaded
                      </span>
                    )}
                    {agent.installed && agent.kind === "systemd" && (
                      <UnitBadge unit={agent.unit} />
                    )}
                  </div>
                  <div className="text-[11px] text-zinc-500 mt-0.5">
                    {agent.installed
                      ? `Bound to preset: ${agent.bound_preset_name ?? "unknown"}`
                      : agent.kind === "systemd"
                      ? "Installs a systemd user unit that starts your default preset on login"
                      : agent.kind === "launchagent"
                      ? "Installs a macOS LaunchAgent that starts your default preset on login"
                      : "Auto-start is not supported on this platform"}
                  </div>
                </div>
                {agent.installed ? (
                  <button
                    onClick={handleRemoveAgent}
                    disabled={busy}
                    className="px-3 py-1.5 text-xs bg-rose-500/10 hover:bg-rose-500/20 text-rose-400 rounded border border-rose-500/30 disabled:opacity-50"
                  >
                    {busy ? "Removing…" : "Remove"}
                  </button>
                ) : (
                  <button
                    onClick={handleInstallAgent}
                    disabled={busy || !defaultPreset || agent.kind === "unsupported"}
                    className={`px-3 py-1.5 text-xs disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded ${
                      pendingInstall
                        ? "bg-orange-500 hover:bg-orange-400"
                        : "bg-sky-500 hover:bg-sky-400"
                    }`}
                  >
                    {busy ? "Installing…" : pendingInstall ? "Confirm install" : "Install"}
                  </button>
                )}
              </div>
              {agent.installed && agent.unit && waitsForFiles(agent.unit) && (
                <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mb-2">
                  {agent.unit.sub_state === "start-pre"
                    ? "The unit is waiting for llama-server and the model to appear, e.g. for their drive to be mounted, and starts the server once they are there."
                    : startGaveUp(agent.unit)
                    ? "llama-server or the model did not appear in time, so systemd starts the unit again in a moment."
                    : `The unit's last start ended (${agent.unit.result}) before llama-server ran, so systemd starts it again in a moment.`}{" "}
                  Each start waits up to {waitTime(agent)}, and systemd tries a few starts before
                  it gives up. See <span className="mono">journalctl --user -u {agent.label}</span>.
                </div>
              )}
              {failure && (
                <div className="text-[11px] text-rose-400 bg-rose-500/5 border border-rose-500/20 rounded p-2 mb-2">
                  {failure.what} See{" "}
                  <span className="mono">journalctl --user -u {agent.label}</span>, {failure.todo}.
                </div>
              )}
              {agent.conflict && (
                <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mb-2">
                  {agent.conflict}
                  {!agent.installed &&
                    pendingInstall &&
                    " Click Confirm install to install Herd's unit anyway."}
                </div>
              )}
              {installNote && (
                <div className="text-[11px] text-cyan-300 bg-cyan-500/5 border border-cyan-500/20 rounded p-2 mb-2">
                  {installNote}
                </div>
              )}
              {!defaultPreset && !agent.installed && (
                <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2">
                  Set a default preset first — auto-start needs to know which model to load at
                  login.
                </div>
              )}
              {agent.installed && defaultPreset && agent.bound_preset_name !== defaultPreset.name && (
                <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mt-2">
                  Auto-start is bound to "{agent.bound_preset_name}" but the default preset
                  is now "{defaultPreset.name}". Remove and re-install to refresh.
                </div>
              )}
              <div className="mt-3 text-[10px] text-zinc-600 mono">
                {agent.path}
              </div>
            </>
          ) : (
            <div className="text-xs text-zinc-500">Loading…</div>
          )}
        </div>

        {/* Paths */}
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">Paths</div>
          {env ? (
            <div className="space-y-2.5 text-xs">
              <PathRow label="Models" value={env.models_dir} />
              {env.venv_path && <PathRow label="Python venv" value={env.venv_path} />}
              {isLlama && (
                <PathRow label="llama-server" value={env.llama_server_path ?? "Not found"} />
              )}
              <PathRow label="Presets" value={env.presets_path} />
              <PathRow label="Settings" value={env.settings_path} />
            </div>
          ) : (
            <div className="text-xs text-zinc-500">Loading…</div>
          )}
          <div className="text-[10px] text-zinc-600 mt-3">
            Paths are read-only in v0.1. Moving the models directory is planned for a future release.
          </div>
        </div>

        {/* Hugging Face */}
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">Hugging Face</div>
          <div className="flex items-center justify-between">
            <div className="text-xs text-zinc-400">
              Token stored at <span className="mono">~/.cache/huggingface/token</span>
            </div>
            <button
              onClick={clearTokenClick}
              className={`px-3 py-1.5 text-xs rounded border font-semibold ${
                pendingClearToken
                  ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
                  : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
              }`}
            >
              {pendingClearToken ? "Confirm clear" : "Clear token"}
            </button>
          </div>
          <div className="text-[10px] text-zinc-600 mt-2">
            After clearing, re-authenticate in Terminal: <span className="mono">hf auth login</span>
          </div>
        </div>

        {/* Reset */}
        <div className="bg-zinc-800/40 border border-rose-500/20 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-rose-400/80 mb-4">Reset</div>
          <div className="flex items-center justify-between">
            <div className="text-xs text-zinc-400">Delete all saved presets</div>
            <button
              onClick={clearPresetsClick}
              className={`px-3 py-1.5 text-xs rounded border font-semibold ${
                pendingClearPresets
                  ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
                  : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
              }`}
            >
              {pendingClearPresets ? "Confirm clear" : "Clear all presets"}
            </button>
          </div>
        </div>

        {/* About */}
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-3">About</div>
          <div className="text-sm mb-1">Herd {env?.app_version ?? ""}</div>
          <div className="text-[11px] text-zinc-500">
            Built with Tauri 2 · Rust · React 19{engine && ` · ${isLlama ? "llama.cpp" : "MLX"}`}
          </div>
          <div className="text-[11px] text-zinc-500 mt-0.5">
            Local LLM inference. Full GPU memory. No cloud required.
          </div>
        </div>
      </div>
    </div>
  );
}

/** Herd's unit waits for llama-server and the model: in ExecStartPre, or for its next start
 *  after one that ended before llama-server ran, e.g. one that gave up on them. */
function waitsForFiles(unit: UnitState): boolean {
  return unit.sub_state === "start-pre" || (unit.sub_state === "auto-restart" && !unit.main_started);
}

/** Herd's unit failed before llama-server ran: its last start gave up waiting for llama-server
 *  and the model. */
function gaveUpOnFiles(unit: UnitState): boolean {
  return unit.active_state === "failed" && startGaveUp(unit);
}

/** How a start that gave up on its files ends: the wait ran out (exit-code) or systemd's start
 *  timeout cut it short (timeout). A start the start limit refuses keeps the previous start's
 *  result (exit-code after give-ups, signal after a stop), so start-limit-hit is only listed for
 *  completeness. */
const GAVE_UP_RESULTS = ["exit-code", "timeout", "start-limit-hit"];

/** The latest start gave up on llama-server and the model before llama-server ran (as
 *  UnitState::start_gave_up in settings.rs). A stop during the wait (systemctl --user stop) also
 *  ends a start before llama-server runs, with "signal"; that is no give-up. */
function startGaveUp(unit: UnitState): boolean {
  return !unit.main_started && GAVE_UP_RESULTS.includes(unit.result);
}

/** Failed for good, or restarting after the server exited. */
function isFailing(unit: UnitState): boolean {
  return unit.active_state === "failed" || (unit.sub_state === "auto-restart" && unit.main_started);
}

/** What a failing unit's note says happened, and what to do about it. */
function describeFailure(agent: AutostartStatus, unit: UnitState): { what: string; todo: string } {
  const fixServer = "fix the preset or the binary, then remove and re-install";
  if (unit.active_state !== "failed") {
    return {
      what: `The server exited (${unit.result}) and the unit is restarting it.`,
      todo: fixServer,
    };
  }
  if (gaveUpOnFiles(unit)) {
    return {
      what: `The unit gave up (${unit.result}): llama-server or the model did not appear within ${waitTime(agent)} of its starts.`,
      todo: "mount their drive or point the default preset at a model that exists, then remove and re-install",
    };
  }
  if (unit.main_started) return { what: `The unit failed (${unit.result}).`, todo: fixServer };
  const how =
    unit.result === "signal" ? ": its wait for llama-server and the model was stopped or killed" : "";
  return {
    what: `The unit failed (${unit.result}) before llama-server started${how}.`,
    todo: `then clear its start limit and start it again (systemctl --user reset-failed ${agent.label} && systemctl --user start --no-block ${agent.label}) or remove and re-install`,
  };
}

/** How long each start of the unit waits for its files, e.g. "5 minutes". */
function waitTime(agent: AutostartStatus): string {
  if (agent.file_wait_secs === null) return "a few minutes";
  const minutes = Math.round(agent.file_wait_secs / 60);
  return minutes === 1 ? "1 minute" : `${minutes} minutes`;
}

const BADGE_TONES = {
  cyan: "text-cyan-400 bg-cyan-500/10 border-cyan-500/30",
  orange: "text-orange-400 bg-orange-500/10 border-orange-500/30",
  rose: "text-rose-400 bg-rose-500/10 border-rose-500/30",
  zinc: "text-zinc-400 bg-zinc-800 border-zinc-700",
};

/** The systemd unit's real state, from systemctl --user show. */
function UnitBadge({ unit }: { unit: UnitState | null }) {
  const [label, tone]: [string, keyof typeof BADGE_TONES] = !unit
    ? ["state unknown", "zinc"]
    : unit.load_state !== "loaded"
    ? ["not loaded", "orange"]
    : unit.active_state === "failed"
    ? [gaveUpOnFiles(unit) ? "files missing" : "failed", "rose"]
    : waitsForFiles(unit)
    ? ["waiting for files", "orange"]
    : unit.sub_state === "auto-restart"
    ? ["restarting", "orange"]
    : unit.active_state === "active"
    ? ["running", "cyan"]
    : unit.active_state === "activating"
    ? ["starting", "cyan"]
    : unit.unit_file_state.startsWith("enabled")
    ? ["starts at login", "zinc"]
    : [`${unit.active_state}, not enabled`, "orange"];
  return (
    <span
      className={`ml-2 text-[10px] uppercase tracking-wider border rounded px-1.5 py-0.5 ${BADGE_TONES[tone]}`}
    >
      {label}
    </span>
  );
}

function PathRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start gap-3">
      <div className="w-24 flex-shrink-0 text-zinc-500">{label}</div>
      <div className="flex-1 min-w-0 text-zinc-300 mono truncate">{value}</div>
    </div>
  );
}
