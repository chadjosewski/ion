import { useEffect, useRef, useState } from "react";
import {
  api,
  type EnvironmentInfo,
  type AutostartStatus,
  type PathSettings,
  type HfAuthStatus,
  type Settings as AppSettings,
  type ExtensionValues,
  type Decision,
  type PolicyStopStatus,
  type UnitState,
} from "../api/tauri";
import { DecisionPanel } from "../components/DecisionPanel";
import { PolicyStopNotice } from "../components/PolicyStopNotice";
import { ExtensionControls } from "../components/ExtensionControls";
import { IonDefaultControl, IonDefaultsNotice } from "../components/IonDefaults";
import { lastLauncherRefusal } from "../lib/launchPolicy";
import { EXTRA_ARGS_EXAMPLE, ExtraArgsField } from "../components/ExtraArgsField";
import { NonLoopbackWarning } from "../components/BindConfirmation";
import { MlxOptionsFields } from "../components/MlxOptionsFields";
import { MlxAccessNotice } from "../components/MlxChatConnection";
import { UnusedEnginePathNotice } from "../components/UnusedEnginePathNotice";
import { formatError, ionErrorDetail } from "../lib/errorText";
import { changedExtensions } from "../lib/extensionChanges";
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
  // The extension values as loaded or last saved, against which a save sends only
  // the changed ids. Set from the first draft, which is the loaded Settings; later
  // reloads keep the draft and so do not set it.
  const savedExtensions = useRef<ExtensionValues | null>(null);
  if (settings && savedExtensions.current === null) savedExtensions.current = settings.extensions ?? {};
  const [env, setEnv] = useState<EnvironmentInfo | null>(null);
  // Logging lasts for the session, including across path changes. Undefined
  // means the first environment read is pending, and null means it failed,
  // so the status is unknown: the same path read can fail while logging works.
  const [loggingStatus, setLoggingStatus] = useState<Pick<EnvironmentInfo, "log_dir" | "file_log"> | null>();
  const [agent, setAgent] = useState<AutostartStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const agentOperation = useRef(false);
  // The auto-start launcher's policy stop, or why its record cannot be read.
  const [policyStop, setPolicyStop] = useState<PolicyStopStatus | null>(null);
  const [policyStopError, setPolicyStopError] = useState<string | null>(null);
  const [acknowledgeError, setAcknowledgeError] = useState<string | null>(null);
  const [policyStopRefreshing, setPolicyStopRefreshing] = useState(false);
  const [policyStopReload, setPolicyStopReload] = useState(0);
  const [acknowledging, setAcknowledging] = useState(false);
  // The decision that refused an install, and the launcher's last refusal in the log.
  const [installDecision, setInstallDecision] = useState<Decision | null>(null);
  const [launcherRefusal, setLauncherRefusal] = useState<string | null>(null);
  const [presetsLoaded, setPresetsLoaded] = useState(false);
  const [presetError, setPresetError] = useState<string | null>(null);
  const [presetReload, setPresetReload] = useState(0);
  const [savingDefaults, setSavingDefaults] = useState(false);
  const [paths, setPaths] = useState<PathSettings | null>(null);
  const [savedPaths, setSavedPaths] = useState<PathSettings | null>(null);
  const [confirmPaths, setConfirmPaths] = useState<PathSettings | null>(null);
  const [pathError, setPathError] = useState<string | null>(null);
  const [pathNote, setPathNote] = useState<string | null>(null);
  const [refreshFailed, setRefreshFailed] = useState(false);
  const [pathsCommitted, setPathsCommitted] = useState(false);
  // The settings file's engine path where the paths file sets another or none.
  const [unusedEngine, setUnusedEngine] = useState<string | null>(null);
  const [engineNote, setEngineNote] = useState<string | null>(null);
  // Forget stored path: its inline confirmation, the request in flight and a refusal.
  const [confirmForget, setConfirmForget] = useState(false);
  const [forgetting, setForgetting] = useState(false);
  const [forgetError, setForgetError] = useState<string | null>(null);
  const pathOperation = useRef(false);
  const [hfStatus, setHfStatus] = useState<HfAuthStatus | null>(null);
  const [tokenInput, setTokenInput] = useState("");
  const [authBusy, setAuthBusy] = useState(false);
  const [authError, setAuthError] = useState<string | null>(null);
  const [authNote, setAuthNote] = useState<string | null>(null);
  const authOperation = useRef(false);
  // An invalid number field or extra-arguments value blocks saving the server defaults.
  const [hasInvalid, reportValidity] = useInvalidFields();

  const defaultPresetId = useAppStore((s) => s.defaultPresetId);
  const presets = useAppStore((s) => s.presets);
  const ionDefaultBusy = useAppStore((s) => s.ionDefaultBusy);
  const setPresetStore = useAppStore((s) => s.setPresetStore);
  const setHfAuthed = useAppStore((s) => s.setHfAuthed);
  const serverPhase = useAppStore((s) => s.server.phase);
  const serverBusy = useAppStore((s) => s.serverBusy);
  const download = useAppStore((s) => s.download);
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  // Unset when the platform could not be detected: labels stay neutral then.
  const engine = useAppStore((s) => s.platform?.engine);
  const isLlama = engine === "llamacpp";
  const isMlx = engine === "mlx";

  const defaultPreset = presets.find((p) => p.id === defaultPresetId);

  useEffect(() => {
    setPresetsLoaded(false);
    setPresetError(null);
    if (pathsBusy) return;
    let current = true;
    const valid = () => current && pathsRevision === useAppStore.getState().pathsRevision;
    api.listPresets().then((store) => {
      if (valid() && setPresetStore(store.presets, store.default_id, pathsRevision)) {
        setPresetsLoaded(true);
      }
    }).catch((e) => { if (valid()) setPresetError(formatError(e, "Ion could not read presets. Try again.")); });
    return () => { current = false; };
  }, [pathsBusy, pathsRevision, presetReload, setPresetStore]);

  useEffect(() => {
    let current = true;
    api.getHfAuthStatus().then((status) => {
      if (current) { setHfStatus(status); setHfAuthed(status.configured); }
    }).catch((e) => { if (current) setAuthError(formatError(e, "Ion could not complete the Hugging Face token action. Try again.")); });
    return () => { current = false; };
  }, [setHfAuthed]);

  useEffect(() => {
    if (pathsBusy) return;
    let current = true;
    const revision = useAppStore.getState().pathsRevision;
    const valid = () => current && revision === useAppStore.getState().pathsRevision;
    api.getSettings().then((s) => { if (valid()) setSettings((draft) => draft ?? s); })
      .catch((e) => { if (valid()) setError(formatError(e, "Ion could not complete this Settings action. Try again.")); });
    api.getEnvironmentInfo().then((environment) => {
      if (valid()) {
        setEnv(environment);
        setLoggingStatus({ log_dir: environment.log_dir, file_log: environment.file_log });
      }
    })
      .catch((e) => {
        if (valid()) {
          setLoggingStatus((previous) => previous ?? null);
          setPathError(formatError(e, "Ion could not complete the path action. Try again."));
          setRefreshFailed(true);
        }
      });
    api.getAutostartStatus().then((a) => { if (current) setAgent(a); })
      .catch((e) => { if (current) setError(formatError(e, "Ion could not complete this Settings action. Try again.")); });
    api.getPaths().then((p) => {
      if (valid()) { setPaths((draft) => draft ?? p); setSavedPaths(p); }
    }).catch((e) => { if (valid()) { setPathError(formatError(e, "Ion could not complete the path action. Try again.")); setRefreshFailed(true); } });
    // This optional recovery read can only offer Forget for a verified stored path.
    // Settings and Doctor report the primary path and engine diagnostics independently.
    // A fresh answer also closes a Forget confirmation and its refusal, so the
    // notice never comes back already asking.
    const showUnusedEngine = (stored: string | null) => {
      setUnusedEngine(stored);
      setConfirmForget(false);
      setForgetError(null);
    };
    api.getUnusedEnginePath().then((stored) => { if (valid()) showUnusedEngine(stored); })
      .catch(() => { if (valid()) showUnusedEngine(null); });
    return () => { current = false; };
  }, [pathsBusy]);

  useEffect(() => {
    if (pathsBusy || acknowledging) return;
    let current = true;
    setPolicyStopRefreshing(true);
    api.getPolicyStop().then((stop) => {
      if (current) { setPolicyStop(stop); setPolicyStopError(null); }
    }).catch((e) => {
      if (current) { setPolicyStop(null); setPolicyStopError(formatError(e, "Ion could not read the last stop. Try again.")); }
    }).finally(() => { if (current) setPolicyStopRefreshing(false); });
    return () => { current = false; };
  }, [pathsBusy, pathsRevision, settingsRevision, presets, agent, acknowledging, policyStopReload]);

  const handleSaveServerDefaults = async () => {
    if (!settings || savingDefaults || useAppStore.getState().pathsBusy) return;
    // The full extension map as of this click; the request carries only its changed ids.
    const extensions = settings.extensions ?? {};
    setSavingDefaults(true);
    try {
      const saved = await api.updateSettings({ ...settings, extensions: changedExtensions(extensions, savedExtensions.current ?? {}) });
      // The baseline is this click's map, not a newer edit, restricted to the ids the
      // file still holds (the reply). An id a recovered file dropped, or one removed
      // from the file, is sent next time; an untouched id whose stored value differs
      // from the page's is still not sent.
      const held = saved.extensions ?? {};
      savedExtensions.current = Object.fromEntries(Object.entries(extensions).filter(([id]) => Object.hasOwn(held, id)));
      // Preserve edits made while the request was in flight; only synchronize
      // the path field, whose editor lives in the separate Paths form.
      setSettings((draft) => draft && { ...draft, llama_server_path: saved.llama_server_path });
      useAppStore.getState().bumpSettingsRevision();
      setError(null);
    } catch (e) {
      setError(formatError(e, "Ion could not complete this Settings action. Try again."));
    } finally {
      setSavingDefaults(false);
    }
  };

  const pathProblem = (name: keyof PathSettings, value: string | null): string | null => {
    if (/[\r\n\0]/.test(value ?? "")) return "Use a single-line path.";
    if (name !== "llama_server_path" && name !== "venv_path" && !(value ?? "").trim()) return "Enter a full path.";
    return null;
  };
  const pathNames: (keyof PathSettings)[] = ["models_dir", "presets_path", "settings_path"];
  if (isLlama) pathNames.push("llama_server_path");
  if (isMlx) pathNames.push("venv_path");
  const invalidPaths = (candidate: PathSettings) => pathNames.some((name) => pathProblem(name, candidate[name]));
  const pathsInvalid = paths !== null && invalidPaths(paths);
  const pathsChanged = paths !== null && JSON.stringify(paths) !== JSON.stringify(savedPaths);
  const pathBlockReason = serverPhase !== "stopped" || serverBusy
    ? "Stop the managed server before saving paths."
    : download?.status === "downloading"
      ? "Wait for the active download to finish before saving paths."
      : null;

  const changePath = (name: keyof PathSettings, value: string) => {
    setPaths((draft) => draft && { ...draft, [name]: (name === "llama_server_path" || name === "venv_path") && value.trim() === "" ? null : value });
    setConfirmPaths(null);
    setPathError(null);
    setPathNote(null);
    setEngineNote(null);
  };

  const refreshPathData = async (revision: number, selectedModel: string, committed = true) => {
    const [environment, persisted, models, presetStore] = await Promise.allSettled([
      api.getEnvironmentInfo(), api.getSettings(), api.listModels(), api.listPresets(),
    ]);
    if (revision !== useAppStore.getState().pathsRevision) return;
    const problems: string[] = [];
    if (environment.status === "fulfilled") {
      const { log_dir, file_log } = environment.value;
      setEnv(environment.value);
      setLoggingStatus({ log_dir, file_log });
    } else {
      setLoggingStatus((previous) => previous ?? null);
      problems.push(`environment: ${formatError(environment.reason, "Could not refresh the environment. Try again.")}`);
    }
    if (persisted.status === "fulfilled") {
      setSettings((draft) => draft
        ? { ...draft, llama_server_path: persisted.value.llama_server_path }
        : persisted.value);
    } else problems.push(`settings: ${formatError(persisted.reason, "Could not refresh Settings. Try again.")}`);
    const store = useAppStore.getState();
    if (models.status === "fulfilled") {
      store.setModels(models.value, revision);
      if (!store.serverConfig.model_path && models.value.some((m) => m.path === selectedModel)) {
        store.setServerConfig({ model_path: selectedModel });
      }
    } else problems.push(`models: ${formatError(models.reason, "Could not refresh models. Try again.")}`);
    if (presetStore.status === "fulfilled") {
      store.setPresetStore(presetStore.value.presets, presetStore.value.default_id, revision);
    } else problems.push(`presets: ${formatError(presetStore.reason, "Could not refresh presets. Try again.")}`);
    setRefreshFailed(problems.length > 0);
    setPathError(problems.length ? `${committed ? "Paths saved, but refreshing failed." : "Refreshing paths failed."} ${problems.join("; ")}` : null);
    setPathNote(problems.length ? null : `${committed ? "Paths saved. " : ""}Model and preset lists refreshed.`);
  };

  /** Saves `request` (the form, or the confirmed copy); true once paths are saved. */
  const handleSavePaths = async (request = confirmPaths ?? paths, confirmMigration = confirmPaths !== null): Promise<boolean> => {
    const store = useAppStore.getState();
    if (!request || invalidPaths(request) || savingDefaults || pathOperation.current || store.pathsBusy) return false;
    if (store.server.phase !== "stopped" || store.serverBusy || store.download?.status === "downloading") {
      setPathError("Stop the managed server and wait for downloads before saving paths.");
      return false;
    }
    pathOperation.current = true;
    store.setPathsBusy(true);
    setPathError(null);
    setPathNote(null);
    try {
      const result = await api.updatePaths(request, confirmMigration);
      if (result.status === "confirm_migration") {
        setPaths(result.paths);
        setConfirmPaths(result.paths);
        return false;
      }
      const selectedModel = useAppStore.getState().serverConfig.model_path;
      const revision = store.invalidatePathData();
      setPaths(result.paths);
      setSavedPaths(result.paths);
      setPathsCommitted(true);
      setConfirmPaths(null);
      setEnv(null);
      setSettings((draft) => draft && { ...draft, llama_server_path: result.paths.llama_server_path });
      await refreshPathData(revision, selectedModel);
      return true;
    } catch (e) {
      setPathError(formatError(e, "Ion could not complete the path action. Try again."));
      setConfirmPaths(null);
      return false;
    } finally {
      pathOperation.current = false;
      useAppStore.getState().setPathsBusy(false);
    }
  };

  // The explicit adoption of the stored engine path: fill the field, then Save paths.
  const handleUseStoredEnginePath = async () => {
    const stored = unusedEngine;
    if (!paths || !stored) return;
    const request = { ...paths, llama_server_path: stored };
    if (invalidPaths(request)) {
      setPaths(request);
      setPathError("Fix the marked path before saving paths.");
      return;
    }
    setPaths(request);
    setConfirmPaths(null);
    setEngineNote(null);
    setForgetError(null);
    if (await handleSavePaths(request, false)) {
      setUnusedEngine(null);
      setEngineNote(`Save paths set the engine path to ${stored}.`);
    }
  };

  // Forget stored path asks first, inline; only the confirmation sends the request.
  const handleForgetStoredEnginePath = () => {
    setForgetError(null);
    setEngineNote(null);
    setConfirmForget(true);
  };
  const handleCancelForget = () => {
    setConfirmForget(false);
    setForgetError(null);
  };
  const handleConfirmForget = async () => {
    const stored = unusedEngine;
    if (!stored || pathOperation.current || useAppStore.getState().pathsBusy) return;
    pathOperation.current = true;
    setForgetting(true);
    setForgetError(null);
    try {
      // The backend re-checks under the storage lock that this path is still unused.
      await api.forgetUnusedEnginePath(stored);
      setUnusedEngine(null);
      setEngineNote(`The stored engine path ${stored} was forgotten; the settings file no longer holds it.`);
    } catch (e) {
      setForgetError(ionErrorDetail(e, "The stored engine path could not be forgotten."));
      // The notice then names what the settings file holds now: another path, or none.
      await api.getUnusedEnginePath().then(setUnusedEngine, () => {});
    } finally {
      setConfirmForget(false);
      setForgetting(false);
      pathOperation.current = false;
    }
  };

  const retryPathRefresh = async () => {
    const store = useAppStore.getState();
    if (pathOperation.current || store.pathsBusy) return;
    pathOperation.current = true;
    store.setPathsBusy(true);
    try {
      if (!paths) {
        const loaded = await api.getPaths();
        setPaths(loaded);
        setSavedPaths(loaded);
      }
      await refreshPathData(store.pathsRevision, store.serverConfig.model_path, pathsCommitted);
    } catch (e) { setPathError(formatError(e, "Ion could not complete the path action. Try again.")); }
    finally { pathOperation.current = false; store.setPathsBusy(false); }
  };

  // A conflicting Linux-AMD llama-server.service needs a confirming second click.
  const [pendingInstall, setPendingInstall] = useState(false);
  // When the unit did not start right away, and when it will.
  const [installNote, setInstallNote] = useState<string | null>(null);
  // Why the last Re-bind to default left auto-start on the previous default.
  const [rebindNote, setRebindNote] = useState<string | null>(null);

  const handleInstallAgent = async () => {
    if (agentOperation.current || useAppStore.getState().pathsBusy || !presetsLoaded || !defaultPreset) return;
    if (agent?.conflict && !pendingInstall) {
      setPendingInstall(true);
      return;
    }
    agentOperation.current = true;
    setBusy(true);
    setError(null);
    setInstallNote(null);
    setInstallDecision(null);
    try {
      const outcome = await api.installAutostart(pendingInstall);
      setAgent(outcome.autostart);
      if (outcome.status === "confirm_conflict") {
        // The TUI's unit turned up after the status was read: confirm first.
        setPendingInstall(true);
      } else if (outcome.status === "installed") {
        setPendingInstall(false);
        setInstallNote(outcome.note);
      } else {
        setPendingInstall(false);
        setInstallDecision(outcome.decision);
        setInstallNote(outcome.status_error);
      }
    } catch (e) {
      setError(formatError(e, "Ion could not complete this Settings action. Try again."));
    } finally {
      agentOperation.current = false;
      setBusy(false);
    }
  };

  const handleAcknowledgeStop = async () => {
    if (acknowledging) return;
    setAcknowledging(true);
    setAcknowledgeError(null);
    try {
      await api.acknowledgePolicyStop();
      setPolicyStop(null);
      setPolicyStopError(null);
    } catch (e) {
      setAcknowledgeError(formatError(e, "Ion could not acknowledge the last stop. Try again."));
    } finally {
      setAcknowledging(false);
    }
  };

  // A failing unit may have been refused by the launcher before it started the engine.
  const unitFailing = Boolean(agent?.installed && agent.unit && isFailing(agent.unit));
  useEffect(() => {
    if (!unitFailing) { setLauncherRefusal(null); return; }
    let current = true;
    api.readAutostartLog().then((lines) => { if (current) setLauncherRefusal(lastLauncherRefusal(lines)); })
      .catch(() => {
        // The unit's known failure stays visible without optional context from its log.
        if (current) setLauncherRefusal(null);
      });
    return () => { current = false; };
  }, [unitFailing, agent, policyStopReload]);

  const handleRemoveAgent = async () => {
    if (agentOperation.current || useAppStore.getState().pathsBusy) return;
    agentOperation.current = true;
    setBusy(true);
    setError(null);
    setInstallNote(null);
    setRebindNote(null);
    setPendingInstall(false);
    try {
      const status = await api.uninstallAutostart();
      setAgent(status);
    } catch (e) {
      setError(formatError(e, "Ion could not complete this Settings action. Try again."));
    } finally {
      agentOperation.current = false;
      setBusy(false);
    }
  };

  const handleRecoveryChange = async (enabled: boolean) => {
    if (agentOperation.current || useAppStore.getState().pathsBusy) return;
    agentOperation.current = true;
    setBusy(true);
    setError(null);
    try {
      setAgent(await api.setAutostartRecovery(enabled));
    } catch (e) {
      setError(formatError(e, "Ion could not complete this Settings action. Try again."));
    } finally {
      agentOperation.current = false;
      setBusy(false);
    }
  };

  // Re-binds the installed auto-start to the saved default: set_default_preset with the default
  // it already has changes no preset and re-binds when the bound preset differs.
  const handleRebind = async () => {
    const st = useAppStore.getState();
    if (agentOperation.current || st.pathsBusy || !st.defaultPresetId) return;
    agentOperation.current = true;
    setBusy(true);
    setError(null);
    setInstallNote(null);
    setRebindNote(null);
    try {
      const saved = await api.setDefaultPreset(st.defaultPresetId);
      setRebindNote(saved.note);
      setAgent(await api.getAutostartStatus());
    } catch (e) {
      setError(formatError(e, "Ion could not complete this Settings action. Try again."));
    } finally {
      agentOperation.current = false;
      setBusy(false);
    }
  };

  const handleTaskStatus = async (stop = false) => {
    if (agentOperation.current || useAppStore.getState().pathsBusy) return;
    agentOperation.current = true;
    setBusy(true);
    setError(null);
    try {
      if (stop) {
        await api.stopAutostartServer();
        setInstallNote("The scheduled task was stopped. It remains installed for your next sign-in.");
      }
      setAgent(await api.getAutostartStatus());
    } catch (e) {
      setError(formatError(e, "Ion could not complete this Settings action. Try again."));
    } finally {
      agentOperation.current = false;
      setBusy(false);
    }
  };

  const handleSaveHfToken = async () => {
    if ((!hfStatus && !authError) || !tokenInput.trim() || authOperation.current) return;
    authOperation.current = true;
    setAuthBusy(true);
    setAuthError(null);
    setAuthNote(null);
    try {
      const status = await api.saveHfToken(tokenInput.trim());
      setHfStatus(status);
      setHfAuthed(status.configured);
      setTokenInput("");
      setPendingClearToken(false);
      setAuthNote("Token saved.");
    } catch (e) {
      setAuthError(formatError(e, "Ion could not complete the Hugging Face token action. Try again."));
    } finally {
      authOperation.current = false;
      setAuthBusy(false);
    }
  };

  const handleClearHfToken = async () => {
    if (authOperation.current) return;
    authOperation.current = true;
    setAuthBusy(true);
    setAuthError(null);
    setAuthNote(null);
    try {
      const status = await api.clearHfToken();
      setHfStatus(status);
      setHfAuthed(status.configured);
      setTokenInput("");
      setAuthNote(status.environment_override
        ? "Saved token cleared. The environment token is still active."
        : "Saved token cleared.");
    } catch (e) {
      setAuthError(formatError(e, "Ion could not complete the Hugging Face token action. Try again."));
    } finally {
      authOperation.current = false;
      setAuthBusy(false);
    }
  };

  const retryAuthStatus = async () => {
    if (authOperation.current) return;
    authOperation.current = true;
    setAuthBusy(true);
    try {
      const status = await api.getHfAuthStatus();
      setHfStatus(status);
      setHfAuthed(status.configured);
      setAuthError(null);
    } catch (e) { setAuthError(formatError(e, "Ion could not complete the Hugging Face token action. Try again.")); }
    finally { authOperation.current = false; setAuthBusy(false); }
  };

  const handleClearPresets = async () => {
    const revision = useAppStore.getState().pathsRevision;
    if (useAppStore.getState().pathsBusy) return;
    try {
      await api.clearAllPresets();
      const store = await api.listPresets();
      setPresetStore(store.presets, store.default_id, revision);
      setError(null);
    } catch (e) {
      setError(formatError(e, "Ion could not complete this Settings action. Try again."));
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
      ? describeFailure(agent, agent.unit, launcherRefusal)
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
          {isLlama && <IonDefaultsNotice />}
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
              <NonLoopbackWarning host={settings.default_host} isMlx={isMlx} />
              {isMlx && <MlxAccessNotice />}
              {isLlama && (
                <div className="pt-3 border-t border-zinc-800/60 space-y-3">
                  <div className="text-[11px] uppercase tracking-wider text-zinc-500">
                    llama.cpp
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
                      <IonDefaultControl field="ctx_size" value={settings.ctx_size} disabled={savingDefaults || pathsBusy}
                        onValue={(ctx_size) => setSettings((draft) => draft && { ...draft, ctx_size })} />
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
                      <IonDefaultControl field="n_gpu_layers" value={settings.n_gpu_layers} disabled={savingDefaults || pathsBusy}
                        onValue={(n_gpu_layers) => setSettings((draft) => draft && { ...draft, n_gpu_layers })} />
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
                        llama-server's <span className="mono">--help</span> lists. Off, Ion adds
                        none of them; it still reads <span className="mono">--help</span> when it
                        needs this llama-server's option list, for example to check a server that
                        listens beyond this computer. Extra arguments come after them and win.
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
              {isMlx && <MlxOptionsFields options={settings} onChange={(patch) => setSettings({ ...settings, ...patch })}
                onValidity={reportValidity} defaults />}
              <ExtensionControls
                scope="settings"
                values={settings.extensions}
                onChange={(extensions) => setSettings({ ...settings, extensions })}
                onValidity={reportValidity}
              />
              <button
                onClick={handleSaveServerDefaults}
                disabled={hasInvalid || savingDefaults || pathsBusy || ionDefaultBusy}
                className="px-4 py-2 text-xs bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded-lg"
              >
                {savingDefaults ? "Saving…" : "Save defaults"}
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
                    {agent.installed && agent.kind === "systemd" && (
                      <UnitBadge unit={agent.unit} />
                    )}
                    {agent.installed && (agent.kind === "scheduledtask" || agent.kind === "launchagent") && (
                      <TaskBadge agent={agent} />
                    )}
                  </div>
                  <div className="text-[11px] text-zinc-500 mt-0.5">
                    {agent.installed
                      ? `Bound to preset: ${agent.bound_preset_name ?? "unknown"}`
                      : agent.kind === "systemd"
                      ? "Installs a systemd user unit that starts your default preset on login"
                      : agent.kind === "launchagent"
                      ? "Installs a macOS LaunchAgent that starts your default preset on login"
                      : agent.kind === "scheduledtask"
                      ? "Installs a Windows scheduled task that starts your default preset at sign-in"
                      : "Auto-start is not supported on this platform"}
                  </div>
                </div>
                {agent.installed ? (
                  <button
                    onClick={handleRemoveAgent}
                    disabled={busy || pathsBusy}
                    className="px-3 py-1.5 text-xs bg-rose-500/10 hover:bg-rose-500/20 text-rose-400 rounded border border-rose-500/30 disabled:opacity-50"
                  >
                    {busy ? "Removing…" : "Remove"}
                  </button>
                ) : (
                  <button
                    onClick={handleInstallAgent}
                    disabled={busy || pathsBusy || !presetsLoaded || !defaultPreset || agent.kind === "unsupported"}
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
              {agent.installed && (
                <label className="flex items-center gap-2 text-xs text-zinc-300 mb-3">
                  <input type="checkbox" checked={agent.recovery} disabled={busy || pathsBusy}
                    onChange={(e) => void handleRecoveryChange(e.currentTarget.checked)}
                    className="accent-sky-500" />
                  Restart the server after a crash
                </label>
              )}
              {agent.kind !== "unsupported" && (
                <div className="space-y-2 mb-3">
                  <p className="text-[11px] text-zinc-500">
                    {agent.kind === "scheduledtask" ? "Task Scheduler" : agent.kind === "systemd" ? "systemd" : "launchd"} runs
                    the saved preset without an Ion window. Service state does not establish model readiness.
                    Remove stops the owned service and disables future sign-in starts.
                  </p>
                  <div className="flex gap-2">
                    <button type="button" onClick={() => handleTaskStatus()} disabled={busy || pathsBusy}
                      className="px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 rounded disabled:opacity-50">
                      Refresh status
                    </button>
                    {agent.installed && (
                      <button type="button" onClick={() => handleTaskStatus(true)} disabled={busy || pathsBusy}
                        className="px-3 py-1.5 text-xs text-rose-400 bg-rose-500/10 hover:bg-rose-500/20 border border-rose-500/30 rounded disabled:opacity-50">
                        {agent.kind === "scheduledtask" ? "Stop task" : "Stop service"}
                      </button>
                    )}
                  </div>
                </div>
              )}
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
              {lastRunFailed(agent) && (
                <div className="text-[11px] text-rose-400 bg-rose-500/5 border border-rose-500/20 rounded p-2 mb-2">
                  The last auto-start run failed (exit code {agent.failed_exit_code}) and the server stays
                  stopped until your next sign-in. Ion's log records why.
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
                    " Click Confirm install to install Ion's unit anyway."}
                </div>
              )}
              <PolicyStopNotice
                stop={policyStop}
                error={policyStopError}
                acknowledgeError={acknowledgeError}
                refreshing={policyStopRefreshing || pathsBusy}
                onRefresh={() => setPolicyStopReload((n) => n + 1)}
                busy={acknowledging}
                onAcknowledge={handleAcknowledgeStop}
              />
              {installDecision && <div className="mb-4"><DecisionPanel decision={installDecision} /></div>}
              {installNote && (
                <div className="text-[11px] text-cyan-300 bg-cyan-500/5 border border-cyan-500/20 rounded p-2 mb-2">
                  {installNote}
                </div>
              )}
              {presetError ? (
                <div role="alert" className="text-[11px] text-rose-400 bg-rose-500/5 border border-rose-500/20 rounded p-2">
                  Could not load saved presets: {presetError}
                  <button type="button" onClick={() => setPresetReload((attempt) => attempt + 1)} disabled={pathsBusy}
                    className="ml-2 underline disabled:opacity-50">Retry presets</button>
                </div>
              ) : !presetsLoaded ? (
                <div role="status" className="text-[11px] text-zinc-500">Loading saved presets…</div>
              ) : !defaultPreset && !agent.installed && (
                <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2">
                  Set a default preset first — auto-start needs to know which model to load at
                  login.
                </div>
              )}
              {presetsLoaded && agent.installed && defaultPreset && agent.bound_preset_name !== defaultPreset.name && (
                <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mt-2">
                  Auto-start is bound to "{agent.bound_preset_name}" but the default preset
                  is now "{defaultPreset.name}". If the auto-start server is running, stop it first,
                  then choose Re-bind to default.
                  <button type="button" onClick={() => void handleRebind()} disabled={busy || pathsBusy}
                    className="ml-2 px-2 py-0.5 text-[11px] bg-orange-500/10 hover:bg-orange-500/20 text-orange-300 border border-orange-500/30 rounded disabled:opacity-50">
                    Re-bind to default
                  </button>
                </div>
              )}
              {rebindNote && (
                <div role="status" className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mt-2">
                  {rebindNote}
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
          {paths ? (
            <div className="space-y-3">
              <PathField name="models_dir" label="Models folder" value={paths.models_dir}
                onChange={changePath} disabled={pathsBusy} error={pathProblem("models_dir", paths.models_dir)}
                hint="Model discovery and new downloads use this folder. Existing model files and preset model paths are not moved." />
              {isMlx && <PathField name="venv_path" label="Python venv folder" value={paths.venv_path ?? ""}
                onChange={changePath} disabled={pathsBusy} error={pathProblem("venv_path", paths.venv_path)}
                hint={`Leave blank for the default environment. Resolved folder: ${env?.venv_path ?? "unavailable"}. A custom folder must contain bin/python and MLX; changes take effect on the next start.`} />}
              {isLlama && <PathField name="llama_server_path" label="llama-server binary" value={paths.llama_server_path ?? ""}
                onChange={changePath} disabled={pathsBusy} error={pathProblem("llama_server_path", paths.llama_server_path)}
                hint={`Leave blank for auto-detection. Resolved binary: ${env?.llama_server_path ?? "not found"}. Changes take effect on the next start.`} />}
              {isLlama && <UnusedEnginePathNotice stored={unusedEngine} inEffect={savedPaths?.llama_server_path ?? null} note={engineNote}
                onUse={handleUseStoredEnginePath} confirmingForget={confirmForget} forgetting={forgetting} forgetError={forgetError}
                onForget={handleForgetStoredEnginePath} onConfirmForget={handleConfirmForget} onCancelForget={handleCancelForget}
                disabled={pathsInvalid || pathsBusy || savingDefaults || busy || forgetting || pathBlockReason !== null || !engine} />}
              <PathField name="presets_path" label="Presets file" value={paths.presets_path}
                onChange={changePath} disabled={pathsBusy} error={pathProblem("presets_path", paths.presets_path)}
                hint="Full path to the presets JSON file. A changed destination must not already exist." />
              <PathField name="settings_path" label="Settings file" value={paths.settings_path}
                onChange={changePath} disabled={pathsBusy} error={pathProblem("settings_path", paths.settings_path)}
                hint="Full path to the settings JSON file. A changed destination must not already exist." />
              {confirmPaths && <div className="text-xs text-orange-300 bg-orange-500/5 border border-orange-500/30 rounded-lg p-3" role="status">
                Copy the current settings or presets to the changed destinations above and use those copies?
                The originals remain in place. Existing model files and Python environments are not moved.
              </div>}
              {pathBlockReason && <div className="text-[11px] text-orange-400">{pathBlockReason}</div>}
              {agent?.installed && <div className="text-[11px] text-orange-400">
                Installed autostart can contain saved paths. Remove and reinstall it after changing paths; saving here does not update it.
              </div>}
              <div className="flex items-center gap-3">
                <button onClick={() => void handleSavePaths()}
                  disabled={!pathsChanged || pathsInvalid || pathsBusy || savingDefaults || busy || pathBlockReason !== null || !engine}
                  className={`px-4 py-2 text-xs font-semibold text-zinc-950 rounded-lg disabled:bg-zinc-800 disabled:text-zinc-500 ${confirmPaths ? "bg-orange-500 hover:bg-orange-400" : "bg-sky-500 hover:bg-sky-400"}`}>
                  {pathsBusy ? "Saving…" : confirmPaths ? "Confirm copy and save paths" : "Save paths"}
                </button>
                {confirmPaths && <button disabled={pathsBusy} onClick={() => setConfirmPaths(null)}
                  className="text-xs text-zinc-400 hover:text-zinc-200 disabled:opacity-50">Cancel confirmation</button>}
              </div>
            </div>
          ) : <div className="text-xs text-zinc-500">{pathError ? "Paths could not be loaded." : "Loading…"}</div>}
          {pathError && <div className="text-xs text-rose-400 mt-3" role="alert">{pathError}</div>}
          {pathNote && <div className="text-xs text-cyan-300 mt-3" role="status">{pathNote}</div>}
          {(refreshFailed || (!paths && pathError)) && <button disabled={pathsBusy} onClick={retryPathRefresh}
            className="text-xs text-sky-400 hover:text-sky-300 mt-2 disabled:opacity-50">Retry refresh</button>}
          <div className="mt-4 border-t border-zinc-800/60 pt-3 space-y-1">
            {loggingStatus?.log_dir ? (
              <dl>
                <dt className="text-[11px] text-zinc-400">Log folder</dt>
                <dd className="text-xs text-zinc-300 mono break-all select-text">{loggingStatus.log_dir}</dd>
              </dl>
            ) : <div className="text-xs text-zinc-500">{loggingStatus === undefined ? "Loading log folder…"
              : loggingStatus === null ? "Log folder status could not be read." : "Log folder unavailable."}</div>}
            {loggingStatus?.file_log === false && (
              <div className="text-[11px] text-orange-400" role="status">File logging is unavailable for this session.</div>
            )}
          </div>
        </div>

        {/* Hugging Face */}
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">Hugging Face</div>
          <div className="text-xs text-zinc-400 mb-3">
            Public models can be downloaded without a token. Save an access token here for gated or private models.
          </div>
          {hfStatus ? <div className="text-[11px] text-zinc-400 mb-3 space-y-1">
            <div>{hfStatus.configured ? "Token configured" : "No token configured"}{hfStatus.source && ` · ${hfStatus.source}`}</div>
            <div className="break-all">Token file: <span className="mono">{hfStatus.token_path}</span></div>
          </div> : <div className="text-xs text-zinc-500 mb-3">{authError ? "Token status unavailable." : "Loading token status…"}</div>}
          {hfStatus?.environment_override && <div className="text-[11px] text-orange-400 mb-3">
            An environment token overrides the saved token. Saving or clearing this file does not replace the environment token for this process.
          </div>}
          <label htmlFor="hf-access-token" className="text-[11px] text-zinc-400 block mb-1.5">Access token</label>
          <input id="hf-access-token" type="password" autoComplete="off" spellCheck={false}
            value={tokenInput} disabled={authBusy} placeholder="Paste a Hugging Face access token"
            onChange={(event) => { setTokenInput(event.target.value); setPendingClearToken(false); setAuthNote(null); }}
            className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50" />
          <div className="flex items-center gap-3 mt-3">
            <button onClick={handleSaveHfToken} disabled={authBusy || (!hfStatus && !authError) || !tokenInput.trim()}
              className="px-3 py-1.5 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded disabled:bg-zinc-800 disabled:text-zinc-500">
              {authBusy ? "Working…" : "Save token"}
            </button>
            <button
              onClick={clearTokenClick}
              disabled={authBusy || (!hfStatus && !authError)}
              className={`px-3 py-1.5 text-xs rounded border font-semibold ${
                pendingClearToken
                  ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
                  : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
              }`}
            >
              {pendingClearToken ? "Confirm clear" : "Clear token"}
            </button>
          </div>
          {pendingClearToken && <div className="text-[11px] text-orange-400 mt-2">Clear the saved token file? An environment token, if set, will remain active.</div>}
          {authError && <div className="text-xs text-rose-400 mt-2" role="alert">{authError}</div>}
          {authNote && <div className="text-xs text-cyan-300 mt-2" role="status">{authNote}</div>}
          {!hfStatus && authError && <button onClick={retryAuthStatus} disabled={authBusy}
            className="text-xs text-sky-400 mt-2 disabled:opacity-50">Retry token status</button>}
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
          <div className="text-sm mb-1">Ion {env?.app_version ?? ""}</div>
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

/** Ion's unit waits for llama-server and the model: in ExecStartPre, or for its next start
 *  after one that ended before llama-server ran, e.g. one that gave up on them. */
function waitsForFiles(unit: UnitState): boolean {
  return unit.sub_state === "start-pre" || (unit.sub_state === "auto-restart" && !unit.main_started);
}

/** Ion's unit failed before llama-server ran: its last start gave up waiting for llama-server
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
function describeFailure(
  agent: AutostartStatus,
  unit: UnitState,
  refusal: string | null,
): { what: string; todo: string } {
  if (refusal !== null) {
    return {
      what: `Auto-start refused this launch before starting it: ${refusal}`,
      todo: "fix what it names; the unit does not retry a refusal",
    };
  }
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

/** The scheduled task's or LaunchAgent's last run failed and it is not running now. */
function lastRunFailed(agent: AutostartStatus): boolean {
  return agent.installed && agent.task_running === false && agent.failed_exit_code != null;
}

/** The scheduled task's or LaunchAgent's state: running, failed (its last run), or not running. */
function TaskBadge({ agent }: { agent: AutostartStatus }) {
  const [label, tone]: [string, keyof typeof BADGE_TONES] =
    agent.task_running == null
      ? ["status unknown", "zinc"]
      : agent.task_running
      ? ["running", "cyan"]
      : lastRunFailed(agent)
      ? [`failed (exit ${agent.failed_exit_code})`, "rose"]
      : ["not running", "zinc"];
  return (
    <span className={`ml-2 text-[10px] uppercase tracking-wider rounded px-1.5 py-0.5 border ${BADGE_TONES[tone]}`}>
      {label}
    </span>
  );
}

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

function PathField({ name, label, value, onChange, disabled, error, hint }: {
  name: keyof PathSettings;
  label: string;
  value: string;
  onChange: (name: keyof PathSettings, value: string) => void;
  disabled: boolean;
  error: string | null;
  hint: string;
}) {
  return (
    <div>
      <label htmlFor={`path-${name}`} className="text-[11px] text-zinc-400 block mb-1.5">{label}</label>
      <input id={`path-${name}`} type="text" value={value} spellCheck={false}
        onChange={(event) => onChange(name, event.target.value)} disabled={disabled}
        aria-invalid={error !== null} aria-describedby={`path-${name}-hint`}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 text-xs mono disabled:opacity-50 ${error ? "border-rose-500/50" : "border-zinc-800"}`} />
      <div id={`path-${name}-hint`} className={`text-[10px] mt-1 break-words ${error ? "text-rose-400" : "text-zinc-500"}`}>
        {error ?? hint}
      </div>
    </div>
  );
}
