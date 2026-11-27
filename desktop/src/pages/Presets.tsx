import { useEffect, useRef, useState } from "react";
import { api, type Decision, type DecisionAction, type Preset, type ServerConfig } from "../api/tauri";
import { BindConfirmation, NonLoopbackWarning } from "../components/BindConfirmation";
import { isBindConfirmation, isLoopbackHost } from "../lib/bindGuard";
import { PresetExtraArgsNotice } from "../components/ExtraArgsField";
import { IntField, PORT, useInvalidFields } from "../components/IntField";
import { LlamaOptionsFields } from "../components/LlamaOptionsFields";
import { ExtensionControls } from "../components/ExtensionControls";
import { MlxOptionsFields } from "../components/MlxOptionsFields";
import { DecisionPanel } from "../components/DecisionPanel";
import { useLaunchCheck } from "../components/useLaunchCheck";
import { useLaunchPolicyFeatures } from "../components/HerdDefaults";
import { blankFieldsNote, proposalHints } from "../lib/fieldStates";
import { applyAction, applyPatches, blocksSave, fieldMarks, formConfig, isRefused, presetConfig, presetForm, type PresetForm } from "../lib/launchPolicy";
import { launchPreset, startPreviousConfig } from "../lib/presetLaunch";
import { useAppStore } from "../store/appStore";

const blankForm: PresetForm = {
  id: null,
  name: "",
  model_path: "",
  host: "127.0.0.1",
  port: 8080,
};

export function Presets() {
  const presets = useAppStore((s) => s.presets);
  const defaultPresetId = useAppStore((s) => s.defaultPresetId);
  const setPresetStore = useAppStore((s) => s.setPresetStore);
  const models = useAppStore((s) => s.models);
  const setModels = useAppStore((s) => s.setModels);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const setServerConfig = useAppStore((s) => s.setServerConfig);
  const setPage = useAppStore((s) => s.setPage);
  const serverPhase = useAppStore((s) => s.server.phase);
  const serverBusy = useAppStore((s) => s.serverBusy);
  const setServerBusy = useAppStore((s) => s.setServerBusy);
  const launchBlocked = pathsBusy || serverBusy || serverPhase === "starting" || serverPhase === "stopping";
  const isLlama = useAppStore((s) => s.platform?.engine === "llamacpp");
  const isMlx = useAppStore((s) => s.platform?.engine === "mlx");
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  const bumpSettingsRevision = useAppStore((s) => s.bumpSettingsRevision);
  const features = useLaunchPolicyFeatures();

  const [form, setForm] = useState<PresetForm | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [launchDecision, setLaunchDecision] = useState<
    { decision: Decision; previous: ServerConfig | null } | null
  >(null);
  const [saveDecision, setSaveDecision] = useState<Decision | null>(null);
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const saveOperation = useRef(false);
  const [confirmation, setConfirmation] = useState<
    | { action: "save"; form: PresetForm; revision: number }
    | { action: "start"; preset: Preset; revision: number }
    | { action: "previous"; config: ServerConfig; revision: number }
    | null
  >(null);
  // An invalid number field in the form blocks saving it.
  const [hasInvalid, reportValidity] = useInvalidFields();

  const formCheck = useLaunchCheck(form ? formConfig(form) : null, {
    enabled: form !== null && !pathsBusy,
    revision: `${pathsRevision}:${settingsRevision}`,
  });
  // The fields a refusal names, marked as on the Server page.
  const formMarks = fieldMarks(saveDecision ?? formCheck.decision);
  const onFormAction = async (action: DecisionAction) => {
    if (!form) return;
    const applied = applyAction(formConfig(form), action);
    setForm({ ...form, ...applied.config });
    if (applied.settings.length > 0) {
      try {
        await api.updateSettings(applyPatches(await api.getSettings(), applied.settings), applied.settings.map((p) => p.field));
        bumpSettingsRevision();
      } catch (e) {
        setError(String(e));
      }
    }
  };

  useEffect(() => { setSaveDecision(null); }, [form]);
  useEffect(() => { setConfirmation(null); }, [form, pathsRevision, pathsBusy]);
  const currentConfirmation = confirmation && !pathsBusy
    && confirmation.revision === pathsRevision
    && (confirmation.action === "previous"
      ? true
      : confirmation.action === "save"
      ? !hasInvalid && JSON.stringify(confirmation.form) === JSON.stringify(form)
      : JSON.stringify(confirmation.preset) === JSON.stringify(presets.find((p) => p.id === confirmation.preset.id)))
    ? confirmation : null;

  const refresh = async () => {
    const revision = useAppStore.getState().pathsRevision;
    if (useAppStore.getState().pathsBusy) return;
    try {
      const [store, modelList] = await Promise.all([
        api.listPresets(),
        api.listModels(),
      ]);
      if (!setPresetStore(store.presets, store.default_id, revision)) return;
      setModels(modelList, revision);
    } catch (e) {
      if (revision === useAppStore.getState().pathsRevision) setError(String(e));
    }
  };

  useEffect(() => {
    refresh();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathsRevision, pathsBusy]);

  const startCreate = () => {
    setError(null);
    setForm({
      ...blankForm,
      model_path: models[0]?.path ?? "",
    });
  };

  const startEdit = (p: Preset) => {
    setError(null);
    setLaunchDecision(null);
    setForm(presetForm(p));
  };

  const handleSave = async (confirmed = false) => {
    if (useAppStore.getState().pathsBusy || saveOperation.current) return;
    if (confirmed && currentConfirmation?.action !== "save") return;
    if (!form) return;
    if (!form.name.trim()) {
      setError("Name is required");
      return;
    }
    if (!form.model_path) {
      setError("Pick a model");
      return;
    }
    saveOperation.current = true;
    setSaving(true);
    setError(null);
    setSaveDecision(null);
    try {
      const outcome = form.id
        ? await api.updatePreset(
          form.id,
          form.name.trim(),
          form.model_path,
          form.host,
          form.port,
          form,
          confirmed
        )
        : await api.createPreset(form.name.trim(), form.model_path, form.host, form.port, form, confirmed);
      if (isRefused(outcome)) {
        setSaveDecision(outcome.decision);
        return;
      }
      if (isBindConfirmation(outcome)) {
        setConfirmation({ action: "save", form: { ...form }, revision: pathsRevision });
        return;
      }
      setConfirmation(null);
      setForm(null);
      await refresh();
    } catch (e) {
      setError(String(e));
    } finally {
      saveOperation.current = false;
      setSaving(false);
    }
  };

  const handleDelete = (id: string) => {
    if (useAppStore.getState().pathsBusy) return;
    if (pendingDelete !== id) {
      setPendingDelete(id);
      return;
    }
    (async () => {
      try {
        await api.deletePreset(id);
        setPendingDelete(null);
        await refresh();
      } catch (e) {
        setError(String(e));
        setPendingDelete(null);
      }
    })();
  };

  const handleSetDefault = async (id: string) => {
    if (useAppStore.getState().pathsBusy) return;
    try {
      await api.setDefaultPreset(id);
      await refresh();
    } catch (e) {
      setError(String(e));
    }
  };

  const handleLaunch = async (p: Preset, confirmed = false) => {
    // Read the store directly: a double-click fires before React re-renders.
    const { serverBusy: busy, server, pathsBusy } = useAppStore.getState();
    if (busy || pathsBusy || server.phase === "starting" || server.phase === "stopping") return;
    if (confirmed && (currentConfirmation?.action !== "start" || currentConfirmation.preset.id !== p.id)) return;
    setServerBusy(true);
    setError(null);
    const config = presetConfig(p);
    try {
      const outcome = await launchPreset(api, config, {
        confirmed,
        loopback: isLoopbackHost(p.host),
        runningId: server.phase === "stopped" ? null : server.id,
        previous: server.config,
      });
      if (outcome.kind === "confirm") {
        setConfirmation({ action: "start", preset: { ...p }, revision: pathsRevision });
        return;
      }
      if (outcome.kind === "refused") {
        setConfirmation(null);
        setLaunchDecision({ decision: outcome.decision, previous: outcome.previous });
        return;
      }
      if (outcome.kind === "check_failed") {
        setError(["Could not check the replacement preset. Herd did not request a stop.", outcome.error].filter(Boolean).join(" "));
        return;
      }
      if (outcome.kind === "stop_failed") {
        setError(`Could not stop the running server: ${outcome.error}`);
        return;
      }
      // A start that fails after the stop leaves the preset on the Server page, ready to fix, as before.
      if (outcome.kind === "start_failed") {
        setServerConfig(config);
        setError(outcome.error);
        return;
      }
      setConfirmation(null);
      setLaunchDecision(null);
      setServerConfig(config);
      setPage("server");
    } catch (e) {
      // Keep an approved start available to fix; a failed remote preview
      // must preserve the current configuration until the user confirms it.
      if (confirmed || isLoopbackHost(p.host)) setServerConfig(config);
      setError(String(e));
    } finally {
      setServerBusy(false);
    }
  };

  const startPrevious = async (previous: ServerConfig, confirmed = false) => {
    if (useAppStore.getState().serverBusy || useAppStore.getState().pathsBusy) return;
    if (confirmed && currentConfirmation?.action !== "previous") return;
    setServerBusy(true);
    setError(null);
    try {
      const outcome = await startPreviousConfig(api, previous, confirmed);
      if (outcome.kind === "confirm") {
        setConfirmation({ action: "previous", config: { ...previous }, revision: pathsRevision });
        return;
      }
      setConfirmation(null);
      if (outcome.kind === "refused") {
        setLaunchDecision({ decision: outcome.decision, previous });
        return;
      }
      setLaunchDecision(null);
      setServerConfig(previous);
      setPage("server");
    } catch (e) {
      setConfirmation(null);
      setError(String(e));
    } finally {
      setServerBusy(false);
    }
  };

  const modelName = (path: string) => {
    const found = models.find((m) => m.path === path);
    return found?.name ?? path.split(/[\\/]/).pop() ?? path;
  };

  return (
    <div className="px-8 py-6">
      <div className="flex items-center justify-between mb-6">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Presets</h1>
          <p className="text-xs text-zinc-500 mt-1">
            Saved server configurations for one-click launch
          </p>
        </div>
        <button
          onClick={startCreate}
          disabled={pathsBusy || form !== null}
          className="px-4 py-2 text-sm bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded-lg flex items-center gap-2"
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5">
            <path d="M12 5v14M5 12h14" />
          </svg>
          New preset
        </button>
      </div>

      {error && (
        <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3 mb-4">
          {error}
        </div>
      )}

      {launchDecision && (
        <div className="mb-4">
          <DecisionPanel decision={launchDecision.decision} />
          {launchDecision.previous && serverPhase === "stopped" && (
            <div className="mt-2">
              <p className="text-xs text-zinc-400">The previous server stopped. You can start its configuration again.</p>
              <button
                onClick={() => startPrevious(launchDecision.previous as ServerConfig)}
                disabled={serverBusy}
                className="mt-2 px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 rounded border border-zinc-700"
              >
                Start the previous configuration
              </button>
            </div>
          )}
        </div>
      )}

      {currentConfirmation && (
        <BindConfirmation
          host={currentConfirmation.action === "save" ? currentConfirmation.form.host
            : currentConfirmation.action === "previous" ? currentConfirmation.config.host : currentConfirmation.preset.host}
          port={currentConfirmation.action === "save" ? currentConfirmation.form.port
            : currentConfirmation.action === "previous" ? currentConfirmation.config.port : currentConfirmation.preset.port}
          action={currentConfirmation.action === "save" ? "save" : "start"} busy={saving || serverBusy}
          onConfirm={() => currentConfirmation.action === "save" ? handleSave(true)
            : currentConfirmation.action === "previous" ? startPrevious(currentConfirmation.config, true)
            : handleLaunch(currentConfirmation.preset, true)}
          onCancel={() => setConfirmation(null)} />
      )}

      {/* Create/Edit form; the key gives each preset fresh fields */}
      {form && (
        <fieldset
          key={form.id ?? "new"}
          disabled={saving || pathsBusy}
          className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5 mb-5"
        >
          <div className="text-xs uppercase tracking-wider text-zinc-500 mb-4">
            {form.id ? "Edit preset" : "New preset"}
          </div>

          <div className="space-y-3">
            <div>
              <label className="text-[11px] text-zinc-400 block mb-1.5">Name</label>
              <input
                type="text"
                placeholder="e.g. Nemotron Super default"
                value={form.name}
                onChange={(e) => setForm({ ...form, name: e.target.value })}
                autoFocus
                className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs"
              />
            </div>

            <div>
              <label className="text-[11px] text-zinc-400 block mb-1.5">Model</label>
              {models.length === 0 ? (
                <div className="text-xs text-zinc-500 bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2">
                  No models available. Download one from the Models page first.
                </div>
              ) : (
                <select
                  value={form.model_path}
                  onChange={(e) => setForm({ ...form, model_path: e.target.value })}
                  className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs"
                >
                  {models.map((m) => (
                    <option key={m.path} value={m.path}>
                      {m.name}
                    </option>
                  ))}
                </select>
              )}
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div>
                <label className="text-[11px] text-zinc-400 block mb-1.5">Host</label>
                <input
                  type="text"
                  value={form.host}
                  onChange={(e) => setForm({ ...form, host: e.target.value })}
                  aria-invalid={!!formMarks.host}
                  className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 text-xs mono ${
                    formMarks.host ? "border-rose-500/50" : "border-zinc-800"
                  }`}
                />
                {formMarks.host && <div className="text-[10px] text-rose-400 mt-1">{formMarks.host}</div>}
              </div>
              <div>
                <label className="text-[11px] text-zinc-400 block mb-1.5">Port</label>
                <IntField
                  name="port"
                  bounds={PORT}
                  value={form.port}
                  onChange={(port) => {
                    if (port !== null) setForm({ ...form, port });
                  }}
                  onValidity={reportValidity}
                  mark={formMarks.port}
                />
              </div>
            </div>

            <NonLoopbackWarning host={form.host} isMlx={isMlx} />

            {(saveDecision ?? formCheck.decision) && (
              <DecisionPanel
                decision={(saveDecision ?? formCheck.decision) as Decision}
                onAction={onFormAction}
                onRecheck={() => {
                  setSaveDecision(null);
                  formCheck.recheck();
                }}
              />
            )}

            {isLlama && (
              <LlamaOptionsFields
                options={form}
                onChange={(patch) => setForm({ ...form, ...patch })}
                onValidity={reportValidity}
                note={blankFieldsNote("Blank fields use the defaults from Settings.", features)}
                marks={formMarks}
                hints={proposalHints(formCheck.decision?.applied)}
              />
            )}
            {isMlx && <MlxOptionsFields options={form} onChange={(patch) => setForm({ ...form, ...patch })}
              onValidity={reportValidity} marks={formMarks} />}
            <ExtensionControls
              scope="launch"
              values={form.extensions}
              onChange={(extensions) => setForm({ ...form, extensions })}
              onValidity={reportValidity}
              marks={formMarks}
            />

            <div className="flex gap-2 pt-2">
              <button
                onClick={() => handleSave()}
                disabled={pathsBusy || saving || currentConfirmation !== null || hasInvalid || blocksSave(formCheck.decision)}
                className="px-4 py-2 text-sm bg-sky-500 hover:bg-sky-400 disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded-lg"
              >
                {form.id ? "Save changes" : "Create preset"}
              </button>
              <button
                onClick={() => setForm(null)}
                className="px-4 py-2 text-sm bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg border border-zinc-700"
              >
                Cancel
              </button>
            </div>
          </div>
        </fieldset>
      )}

      {/* List */}
      {presets.length === 0 && !form ? (
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-8 text-center">
          <div className="text-sm text-zinc-400 mb-1">No presets yet</div>
          <div className="text-xs text-zinc-600">
            Create a preset to launch a model configuration with one click.
          </div>
        </div>
      ) : (
        <div className="space-y-3">
          {presets.map((p) => {
            const isDefault = defaultPresetId === p.id;
            const isPendingDelete = pendingDelete === p.id;
            return (
              <div key={p.id} className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
                <div className="flex items-start justify-between gap-4">
                  <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-2 mb-1">
                      <div className="text-base font-semibold truncate">{p.name}</div>
                      {isDefault && (
                        <div className="px-2 py-0.5 text-[10px] uppercase tracking-wider bg-sky-500/10 text-sky-400 border border-sky-500/30 rounded">
                          Default
                        </div>
                      )}
                    </div>
                    <div className="text-xs text-zinc-400 truncate">
                      {modelName(p.model_path)} Â· {p.host}:{p.port}
                    </div>
                    <div className="text-[10px] text-zinc-600 mono truncate mt-0.5">
                      {p.model_path}
                    </div>
                    {p.extra_args && <PresetExtraArgsNotice value={p.extra_args} />}
                  </div>
                  <div className="flex gap-2 flex-shrink-0">
                    <button
                      onClick={() => handleLaunch(p)}
                      disabled={launchBlocked || saving || currentConfirmation !== null}
                      className="px-3 py-1.5 text-xs bg-cyan-500/10 hover:bg-cyan-500/20 disabled:opacity-50 disabled:hover:bg-cyan-500/10 text-cyan-400 rounded border border-cyan-500/30 font-semibold"
                    >
                      Launch
                    </button>
                    <button
                      onClick={() => startEdit(p)}
                      className="px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 rounded border border-zinc-700"
                    >
                      Edit
                    </button>
                    {!isDefault && (
                      <button
                        onClick={() => handleSetDefault(p.id)}
                        className="px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 text-zinc-400 rounded border border-zinc-700"
                      >
                        Set default
                      </button>
                    )}
                    {isPendingDelete && (
                      <button
                        onClick={() => setPendingDelete(null)}
                        className="px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded border border-zinc-700"
                      >
                        Cancel
                      </button>
                    )}
                    <button
                      onClick={() => handleDelete(p.id)}
                      className={`px-3 py-1.5 text-xs rounded border font-semibold ${
                        isPendingDelete
                          ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
                          : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
                      }`}
                    >
                      {isPendingDelete ? "Confirm" : "Delete"}
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
