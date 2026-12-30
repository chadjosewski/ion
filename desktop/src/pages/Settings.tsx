import { useEffect, useRef, useState } from "react";
import {
  api,
  type EnvironmentInfo,
  type AutostartAnswer,
  type AutostartQuestion,
  type AutostartStatus,
  type PathSettings,
  type HfAuthStatus,
  type Settings as AppSettings,
  type ExtensionValues,
  type Decision,
  type PolicyStopStatus,
} from "../api/tauri";
import { Tabs } from "../components/ui/Tabs";
import { FullText } from "../components/ui/FullText";
import { lastLauncherRefusal } from "../lib/launchPolicy";
import { isConfirmation, optionsQuestion } from "../lib/bindGuard";
import { conflictKind } from "../lib/conflictKind";
import { formatError, ionErrorDetail } from "../lib/errorText";
import { changedExtensions } from "../lib/extensionChanges";
import { adoptExtensions, conflictKey, editedSince, keepTheirs, rebase, settingsConflict, type FieldConflict, type SettingsConflict } from "../lib/settingsEdits";
import { useInvalidFields } from "../components/IntField";
import { useAppStore } from "../store/appStore";
import { About } from "./settings/About";
import { Autostart, isFailing } from "./settings/Autostart";
import { HuggingFace } from "./settings/HuggingFace";
import { Paths } from "./settings/Paths";
import { Reset } from "./settings/Reset";
import { ServerDefaults } from "./settings/ServerDefaults";

export type SettingsSection = "defaults" | "autostart" | "paths" | "hf" | "reset" | "about";

/** The sections, in the order the section list shows them. */
const SECTIONS: { id: SettingsSection; label: string }[] = [
  { id: "defaults", label: "Server defaults" },
  { id: "autostart", label: "Auto-start on login" },
  { id: "paths", label: "Paths" },
  { id: "hf", label: "Hugging Face" },
  { id: "reset", label: "Reset" },
  { id: "about", label: "About" },
];

export function Settings() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  // The extension values as loaded or last saved, against which a save sends only
  // the changed ids. Set from the first draft, which is the loaded Settings; later
  // reloads keep the draft and so do not set it.
  const savedExtensions = useRef<ExtensionValues | null>(null);
  if (settings && savedExtensions.current === null) savedExtensions.current = settings.extensions ?? {};
  // The copy of Settings the backend last served this page: a save sends its revision, so the
  // backend writes only the fields the draft changed from it, and the draft moves onto each newer
  // copy, taking the fields another writer changed and keeping its own edits.
  const base = useRef<AppSettings | null>(null);
  // The fields a save changed that another writer changed meanwhile, still to choose for.
  const [conflict, setConflict] = useState<{ details: SettingsConflict; open: FieldConflict[] } | null>(null);
  const [env, setEnv] = useState<EnvironmentInfo | null>(null);
  // Logging lasts for the session, including across path changes. Undefined
  // means the first environment read is pending, and null means it failed,
  // so the status is unknown: the same path read can fail while logging works.
  const [loggingStatus, setLoggingStatus] = useState<Pick<EnvironmentInfo, "log_dir" | "file_log"> | null>();
  // Undefined means the first status read is pending, and null means the status is unknown: that
  // read failed, or a refused install answered without a status.
  const [agent, setAgent] = useState<AutostartStatus | null>();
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
  const [hasInvalid, reportValidity, invalidFields] = useInvalidFields();
  // One section shows at a time; the others stay mounted, hidden, so their drafts and checks keep.
  const [section, setSection] = useState<SettingsSection>("defaults");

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
    }).catch((e) => { if (valid()) setPresetError(formatError(e, "ion could not read presets. Try again.")); });
    return () => { current = false; };
  }, [pathsBusy, pathsRevision, presetReload, setPresetStore]);

  useEffect(() => {
    let current = true;
    api.getHfAuthStatus().then((status) => {
      if (current) { setHfStatus(status); setHfAuthed(status.configured); }
    }).catch((e) => { if (current) setAuthError(formatError(e, "ion could not complete the Hugging Face token action. Try again.")); });
    return () => { current = false; };
  }, [setHfAuthed]);

  useEffect(() => {
    if (pathsBusy) return;
    let current = true;
    const revision = useAppStore.getState().pathsRevision;
    const valid = () => current && revision === useAppStore.getState().pathsRevision;
    api.getSettings().then((s) => {
      if (valid() && base.current === null) {
        base.current = s;
        setSettings((draft) => draft ?? s);
      }
    })
      .catch((e) => { if (valid()) setError(formatError(e, "ion could not complete this Settings action. Try again.")); });
    api.getEnvironmentInfo().then((environment) => {
      if (valid()) {
        setEnv(environment);
        setLoggingStatus({ log_dir: environment.log_dir, file_log: environment.file_log });
      }
    })
      .catch((e) => {
        if (valid()) {
          setLoggingStatus((previous) => previous ?? null);
          setPathError(formatError(e, "ion could not complete the path action. Try again."));
          setRefreshFailed(true);
        }
      });
    api.getAutostartStatus().then((a) => { if (current) setAgent(a); })
      .catch((e) => { if (current) { setAgent((known) => known ?? null); setError(formatError(e, "ion could not complete this Settings action. Try again.")); } });
    api.getPaths().then((p) => {
      if (valid()) { setPaths((draft) => draft ?? p); setSavedPaths(p); }
    }).catch((e) => { if (valid()) { setPathError(formatError(e, "ion could not complete the path action. Try again.")); setRefreshFailed(true); } });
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
      if (current) { setPolicyStop(null); setPolicyStopError(formatError(e, "ion could not read the last stop. Try again.")); }
    }).finally(() => { if (current) setPolicyStopRefreshing(false); });
    return () => { current = false; };
  }, [pathsBusy, pathsRevision, settingsRevision, presets, agent, acknowledging, policyStopReload]);

  /** Saves `draft` from the copy the page last read. A conflict leaves nothing written: the
   *  draft moves onto the file as it stands and each conflicting field asks which value to keep. */
  const saveDefaults = async (draft: AppSettings) => {
    const since = base.current;
    if (!since) return;
    // The full extension map as of this click; the request carries only its changed ids.
    const extensions = draft.extensions ?? {};
    setSavingDefaults(true);
    try {
      const saved = await api.updateSettings({ ...draft, revision: since.revision, extensions: changedExtensions(extensions, savedExtensions.current ?? {}) });
      // The baseline is this click's map, not a newer edit, restricted to the ids the
      // file still holds (the reply). An id a recovered file dropped, or one removed
      // from the file, is sent next time; an untouched id whose stored value differs
      // from the page's is still not sent.
      const held = saved.extensions ?? {};
      // Each id is then as the file holds it, so a value another writer set is not sent back.
      savedExtensions.current = adoptExtensions(
        Object.fromEntries(Object.entries(extensions).filter(([id]) => Object.hasOwn(held, id))), extensions, held);
      // Take what another writer changed meanwhile, and keep edits made while the request was in flight.
      base.current = saved;
      setSettings((latest) => latest && rebase(latest, draft, saved));
      useAppStore.getState().bumpSettingsRevision();
      setError(null);
    } catch (e) {
      const details = settingsConflict(e);
      if (details) {
        base.current = details.current;
        savedExtensions.current = adoptExtensions(savedExtensions.current ?? {}, since.extensions ?? {}, details.current.extensions ?? {});
        setSettings((latest) => latest && rebase(latest, since, details.current));
        // With no known base, the backend names every field that differs from the file. Only the
        // page's own edits are a choice: the draft already takes the file's value for the others.
        const open = details.base_known ? details.conflicts : details.conflicts.filter((field) => editedSince(draft, since, field));
        setConflict(open.length > 0 ? { details, open } : null);
        setError(null);
      } else {
        setError(formatError(e, "ion could not complete this Settings action. Try again."));
      }
    } finally {
      setSavingDefaults(false);
    }
  };

  const handleSaveServerDefaults = () => {
    if (!settings || savingDefaults || conflict || useAppStore.getState().pathsBusy) return;
    void saveDefaults(settings);
  };

  /** Keep theirs or Use mine for one conflicting field. Once every field has a choice, the save
   *  runs again from the copy the conflict returned, with the values chosen. */
  const chooseConflict = (field: FieldConflict, choice: "theirs" | "mine") => {
    // The same gates as Save defaults, as the last choice saves.
    if (!conflict || !settings || savingDefaults || hasInvalid) return;
    const store = useAppStore.getState();
    if (store.pathsBusy || store.ionDefaultBusy) return;
    let next = settings;
    if (choice === "theirs") {
      // Theirs as the newest copy the page read holds it: a reload since the conflict may have
      // moved past the conflict's copy.
      next = keepTheirs(settings, field, base.current ?? conflict.details.current);
      if (field.field === "extension" && field.extension_id !== undefined) {
        // The value kept is the stored one, so it is not sent.
        const { [field.extension_id]: _, ...rest } = savedExtensions.current ?? {};
        const kept = next.extensions ?? {};
        savedExtensions.current = Object.hasOwn(kept, field.extension_id) ? { ...rest, [field.extension_id]: kept[field.extension_id] } : rest;
      }
      setSettings(next);
    }
    const open = conflict.open.filter((other) => conflictKey(other) !== conflictKey(field));
    if (open.length > 0) {
      setConflict({ ...conflict, open });
      return;
    }
    setConflict(null);
    void saveDefaults(next);
  };

  /** Use ion default wrote the value itself: the draft shows it and moves onto the copy that
   *  holds it, so a later edit of that field is no conflict with this page's own write. */
  const adoptIonDefault = (field: "ctx_size" | "n_gpu_layers", value: number) => {
    setSettings((draft) => draft && { ...draft, [field]: value });
    const since = base.current;
    if (!since) return;
    api.getSettings().then((now) => {
      // A save or a reload that moved the page on meanwhile already read a newer copy.
      if (base.current !== since) return;
      base.current = now;
      savedExtensions.current = adoptExtensions(savedExtensions.current ?? {}, since.extensions ?? {}, now.extensions ?? {});
      setSettings((draft) => draft && rebase(draft, since, now));
    }).catch(() => {
      // The draft already shows the value; a later save from the older copy asks per field.
    });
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
      // The draft moves onto the copy just read, so the next save compares with it.
      const since = base.current;
      base.current = persisted.value;
      if (since && savedExtensions.current) {
        savedExtensions.current = adoptExtensions(savedExtensions.current, since.extensions ?? {}, persisted.value.extensions ?? {});
      }
      setSettings((draft) => draft ? rebase(draft, since ?? draft, persisted.value) : persisted.value);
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
      setPathError(formatError(e, "ion could not complete the path action. Try again."));
      // Busy changed nothing: a copy the user is confirming stays offered, to confirm again later.
      if (conflictKind(e) !== "paths_busy") setConfirmPaths(null);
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
    } catch (e) { setPathError(formatError(e, "ion could not complete the path action. Try again.")); }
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
      setError(formatError(e, "ion could not complete this Settings action. Try again."));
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
      setAcknowledgeError(formatError(e, "ion could not acknowledge the last stop. Try again."));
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
      setError(formatError(e, "ion could not complete this Settings action. Try again."));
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
      setError(formatError(e, "ion could not complete this Settings action. Try again."));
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
      setRebindNote(isConfirmation(saved)
        ? `Not re-bound: the default preset turns on ${[...new Set((optionsQuestion(saved)?.options ?? []).map((o) => o.option))].join(", ")}, and nobody has confirmed that. Choose it on Home, press Start and confirm once, then choose Re-bind to default again.`
        : saved.note);
      setAgent(await api.getAutostartStatus());
    } catch (e) {
      setError(formatError(e, "ion could not complete this Settings action. Try again."));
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
    // A re-bind note answers the status it was given with; Stop and Refresh read a new one.
    setRebindNote(null);
    try {
      if (stop) {
        await api.stopAutostartServer();
        setInstallNote("The scheduled task was stopped. It remains installed for your next sign-in.");
      }
      setAgent(await api.getAutostartStatus());
    } catch (e) {
      setError(formatError(e, "ion could not complete this Settings action. Try again."));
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
      setAuthError(formatError(e, "ion could not complete the Hugging Face token action. Try again."));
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
      setAuthError(formatError(e, "ion could not complete the Hugging Face token action. Try again."));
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
    } catch (e) { setAuthError(formatError(e, "ion could not complete the Hugging Face token action. Try again.")); }
    finally { authOperation.current = false; setAuthBusy(false); }
  };

  // The backend's question before it clears a preset auto-start starts; its answer changes auto-start too.
  const [clearQuestion, setClearQuestion] = useState<AutostartQuestion | null>(null);
  const handleClearPresets = async (answer?: AutostartAnswer) => {
    const revision = useAppStore.getState().pathsRevision;
    if (agentOperation.current || useAppStore.getState().pathsBusy) return;
    agentOperation.current = true;
    setBusy(true);
    setClearQuestion(null);
    if (answer) { setInstallNote(null); setRebindNote(null); }
    let onlyAsked = false;
    try {
      const outcome = await api.clearAllPresets(answer);
      if (outcome.status === "confirm_autostart") {
        onlyAsked = !answer;
        setClearQuestion(outcome);
        return;
      }
      const store = await api.listPresets();
      setPresetStore(store.presets, store.default_id, revision);
      setError(null);
    } catch (e) {
      setError(formatError(e, "ion could not complete this Settings action. Try again."));
    } finally {
      // The clear may have changed auto-start, or dropped a stale record of it, even when it then failed; that error stays shown.
      if (!onlyAsked) {
        await api.getAutostartStatus().then(setAgent)
          .catch((e) => setError((shown) => shown ?? formatError(e, "ion could not complete this Settings action. Try again.")));
      }
      agentOperation.current = false;
      setBusy(false);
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
    <div className="flex h-full min-h-0 w-full min-w-0 flex-col px-8 py-6 short:py-3">
      {/* The error shows beside the title, so it takes no height from the section below. */}
      <div className="mb-6 flex shrink-0 items-start gap-4 short:mb-3">
        <h1 className="text-2xl font-semibold tracking-tight shrink-0">Settings</h1>
        {error && (
          <div role="alert" className="min-w-0 flex-1 bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg px-3 py-1.5 short:py-0">
            <FullText lines={2} text={error} />
          </div>
        )}
      </div>

      <div className="min-h-0 flex-1">
        <Tabs<SettingsSection> tabs={SECTIONS} active={section} onChange={setSection} orientation="vertical">
          <div data-settings-section="defaults" hidden={section !== "defaults"}>
            <ServerDefaults settings={settings} setSettings={setSettings} isLlama={isLlama} isMlx={isMlx}
              savingDefaults={savingDefaults} pathsBusy={pathsBusy} ionDefaultBusy={ionDefaultBusy} hasInvalid={hasInvalid}
              reportValidity={reportValidity} invalidFields={invalidFields} onSave={handleSaveServerDefaults}
              conflict={conflict && { open: conflict.open, baseKnown: conflict.details.base_known }} onChooseConflict={chooseConflict}
              onIonDefault={adoptIonDefault} />
          </div>
          <div data-settings-section="autostart" hidden={section !== "autostart"}>
            <Autostart agent={agent ?? null} unread={agent === null} busy={busy} pathsBusy={pathsBusy} presetsLoaded={presetsLoaded} presetError={presetError}
              presets={presets} defaultPreset={defaultPreset} pendingInstall={pendingInstall} installNote={installNote} rebindNote={rebindNote}
              installDecision={installDecision} launcherRefusal={launcherRefusal} policyStop={policyStop}
              policyStopError={policyStopError} acknowledgeError={acknowledgeError} policyStopRefreshing={policyStopRefreshing}
              acknowledging={acknowledging} onInstall={() => void handleInstallAgent()} onRemove={() => void handleRemoveAgent()}
              onRecovery={(enabled) => void handleRecoveryChange(enabled)} onTaskStatus={(stop) => void handleTaskStatus(stop)}
              onRebind={() => void handleRebind()} onAcknowledge={() => void handleAcknowledgeStop()}
              onRefreshPolicyStop={() => setPolicyStopReload((n) => n + 1)}
              onRetryPresets={() => setPresetReload((attempt) => attempt + 1)} />
          </div>
          <div data-settings-section="paths" hidden={section !== "paths"}>
            <Paths paths={paths} savedPaths={savedPaths} env={env} loggingStatus={loggingStatus} isLlama={isLlama} isMlx={isMlx}
              engine={engine} pathsBusy={pathsBusy} savingDefaults={savingDefaults} busy={busy} agentInstalled={agent?.installed ?? false}
              pathProblem={pathProblem} changePath={changePath} pathsInvalid={pathsInvalid} pathsChanged={pathsChanged}
              pathBlockReason={pathBlockReason} confirmPaths={confirmPaths} setConfirmPaths={setConfirmPaths} pathError={pathError}
              pathNote={pathNote} refreshFailed={refreshFailed} unusedEngine={unusedEngine} engineNote={engineNote}
              confirmForget={confirmForget} forgetting={forgetting} forgetError={forgetError} handleSavePaths={() => handleSavePaths()}
              handleUseStoredEnginePath={() => void handleUseStoredEnginePath()}
              handleForgetStoredEnginePath={handleForgetStoredEnginePath} handleConfirmForget={() => void handleConfirmForget()}
              handleCancelForget={handleCancelForget} retryPathRefresh={() => void retryPathRefresh()} />
          </div>
          <div data-settings-section="hf" hidden={section !== "hf"}>
            <HuggingFace hfStatus={hfStatus} authError={authError} authNote={authNote} authBusy={authBusy} tokenInput={tokenInput}
              pendingClearToken={pendingClearToken}
              onTokenInput={(value) => { setTokenInput(value); setPendingClearToken(false); setAuthNote(null); }}
              onSave={() => void handleSaveHfToken()} onClear={clearTokenClick} onRetry={() => void retryAuthStatus()} />
          </div>
          <div data-settings-section="reset" hidden={section !== "reset"}>
            <Reset pendingClearPresets={pendingClearPresets} busy={busy || pathsBusy} question={clearQuestion} onClearPresets={clearPresetsClick}
              onAnswer={(answer) => void handleClearPresets(answer)} onCancel={() => setClearQuestion(null)} />
          </div>
          <div data-settings-section="about" hidden={section !== "about"}>
            <About version={env?.app_version} engine={engine} />
          </div>
        </Tabs>
      </div>
    </div>
  );
}
