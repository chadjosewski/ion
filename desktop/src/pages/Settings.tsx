import { useEffect, useState } from "react";
import {
  api,
  type EnvironmentInfo,
  type AutostartStatus,
  type Settings as AppSettings,
} from "../api/tauri";
import { useAppStore } from "../store/appStore";

export function Settings() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [env, setEnv] = useState<EnvironmentInfo | null>(null);
  const [agent, setAgent] = useState<AutostartStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const defaultPresetId = useAppStore((s) => s.defaultPresetId);
  const presets = useAppStore((s) => s.presets);
  const setPresetStore = useAppStore((s) => s.setPresetStore);
  const setHfAuthed = useAppStore((s) => s.setHfAuthed);
  const platform = useAppStore((s) => s.platform);
  const isLlama = platform?.engine === "llamacpp";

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

  const handleInstallAgent = async () => {
    setBusy(true);
    setError(null);
    try {
      const status = await api.installAutostart();
      setAgent(status);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleRemoveAgent = async () => {
    setBusy(true);
    setError(null);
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
                  <input
                    type="number"
                    value={settings.default_port}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        default_port: parseInt(e.target.value || "8080", 10),
                      })
                    }
                    className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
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
                      placeholder={env?.llama_server_path ?? "Auto-detect (PATH, Linux-AMD/llama.cpp/build/bin)"}
                      onChange={(e) =>
                        setSettings({ ...settings, llama_server_path: e.target.value || null })
                      }
                      className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
                    />
                  </div>
                  <div className="grid grid-cols-3 gap-3">
                    <div>
                      <label className="text-[11px] text-zinc-400 block mb-1.5">Context size</label>
                      <input
                        type="number"
                        value={settings.ctx_size ?? ""}
                        onChange={(e) =>
                          setSettings({ ...settings, ctx_size: optionalInt(e.target.value) })
                        }
                        className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
                      />
                    </div>
                    <div>
                      <label className="text-[11px] text-zinc-400 block mb-1.5">GPU layers</label>
                      <input
                        type="number"
                        value={settings.n_gpu_layers ?? ""}
                        onChange={(e) =>
                          setSettings({ ...settings, n_gpu_layers: optionalInt(e.target.value) })
                        }
                        className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
                      />
                    </div>
                    <div>
                      <label className="text-[11px] text-zinc-400 block mb-1.5">Threads</label>
                      <input
                        type="number"
                        value={settings.threads ?? ""}
                        placeholder="auto"
                        onChange={(e) =>
                          setSettings({ ...settings, threads: optionalInt(e.target.value) })
                        }
                        className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
                      />
                    </div>
                  </div>
                  <div>
                    <label className="text-[11px] text-zinc-400 block mb-1.5">Extra arguments</label>
                    <input
                      type="text"
                      value={settings.extra_args ?? ""}
                      placeholder='e.g. --batch-size 512 --alias "Llama 3.3 70B"'
                      onChange={(e) =>
                        setSettings({ ...settings, extra_args: e.target.value || null })
                      }
                      className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
                    />
                  </div>
                  <div className="flex items-start justify-between gap-4">
                    <div>
                      <div className="text-[11px] text-zinc-400">Recommended flags</div>
                      <div className="text-[10px] text-zinc-600 mt-0.5">
                        Turns mmap off (<span className="mono">--load-mode none</span>, or{" "}
                        <span className="mono">--no-mmap</span> on older builds) and flash attention
                        on, in the form this llama-server's <span className="mono">--help</span>{" "}
                        lists. Extra arguments come after them and win.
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
                className="px-4 py-2 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded-lg"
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
                    {agent.installed && agent.loaded && (
                      <span className="ml-2 text-[10px] uppercase tracking-wider text-cyan-400 bg-cyan-500/10 border border-cyan-500/30 rounded px-1.5 py-0.5">
                        loaded
                      </span>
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
                    className="px-3 py-1.5 text-xs bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded"
                  >
                    {busy ? "Installing…" : "Install"}
                  </button>
                )}
              </div>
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
            Built with Tauri 2 · Rust · React 19 · {isLlama ? "llama.cpp" : "MLX"}
          </div>
          <div className="text-[11px] text-zinc-500 mt-0.5">
            Local LLM inference. Full GPU memory. No cloud required.
          </div>
        </div>
      </div>
    </div>
  );
}

/** Parse an optional numeric input; blank means "unset". */
function optionalInt(value: string): number | null {
  if (value.trim() === "") return null;
  const n = parseInt(value, 10);
  return Number.isNaN(n) ? null : n;
}

function PathRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start gap-3">
      <div className="w-24 flex-shrink-0 text-zinc-500">{label}</div>
      <div className="flex-1 min-w-0 text-zinc-300 mono truncate">{value}</div>
    </div>
  );
}
