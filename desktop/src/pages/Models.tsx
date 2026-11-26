import { useEffect, useMemo, useRef, useState } from "react";
import { MemoryContextEstimate, useContextCapacity } from "../components/ContextCapacity";
import { DownloadPanel } from "../components/DownloadPanel";
import { api, type LocalModel } from "../api/tauri";
import { formatBytes } from "../lib/format";
import { useAppStore } from "../store/appStore";

export function Models() {
  const capacity = useContextCapacity();
  const models = useAppStore((s) => s.models);
  const setModels = useAppStore((s) => s.setModels);
  const setCatalog = useAppStore((s) => s.setCatalog);
  const hfAuthed = useAppStore((s) => s.hfAuthed);
  const setHfAuthed = useAppStore((s) => s.setHfAuthed);
  const download = useAppStore((s) => s.download);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const pathsBusy = useAppStore((s) => s.pathsBusy);

  // Unset when the platform could not be detected: labels stay neutral then.
  const engine = useAppStore((s) => s.platform?.engine);
  const isLlama = engine === "llamacpp";

  const serverConfig = useAppStore((s) => s.serverConfig);
  const setServerConfig = useAppStore((s) => s.setServerConfig);

  const [showDownload, setShowDownload] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  // What uses the armed model; when anything does, one more click confirms
  const [pendingUses, setPendingUses] = useState<string[]>([]);
  const [usesAcknowledged, setUsesAcknowledged] = useState(false);
  const [incomplete, setIncomplete] = useState<LocalModel[]>([]);
  const [checkingUsage, setCheckingUsage] = useState<string | null>(null);
  const usageRequest = useRef(0);

  // The store keeps loadable models only (the Server and Presets pickers read
  // it); incomplete split sets are listed here so they can be deleted.
  const applyModels = (all: LocalModel[], revision: number) => {
    const ready = all.filter((m) => !m.incomplete);
    if (!setModels(ready, revision)) return null;
    setIncomplete(all.filter((m) => m.incomplete));
    return ready;
  };

  // Load list + catalog + auth on mount
  const refresh = async (isCurrent: () => boolean) => {
    const revision = useAppStore.getState().pathsRevision;
    if (useAppStore.getState().pathsBusy) return;
    try {
      const [list, cat, authed] = await Promise.allSettled([
        api.listAllModels(),
        api.listModelCatalog(),
        api.checkHfAuth(),
      ]);
      if (!isCurrent() || revision !== useAppStore.getState().pathsRevision) return;
      const errors: string[] = [];
      if (list.status === "fulfilled") applyModels(list.value, revision);
      else errors.push(String(list.reason));
      if (cat.status === "fulfilled") setCatalog(cat.value);
      else errors.push(String(cat.reason));
      if (authed.status === "fulfilled") setHfAuthed(authed.value);
      else errors.push(`Hugging Face token status could not be read. ${String(authed.reason)}`);
      if (errors.length) {
        setError(errors.join("; "));
      }
    } catch (e) {
      if (isCurrent() && revision === useAppStore.getState().pathsRevision) setError(String(e));
    }
  };

  useEffect(() => {
    let current = true;
    refresh(() => current);
    return () => { current = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathsRevision, pathsBusy]);

  // Refresh models when a download ends; a cut-off split set shows as incomplete
  useEffect(() => {
    let current = true;
    if (!pathsBusy && (download?.status === "finished" || download?.status === "error" || download?.status === "cancelled")) {
      const revision = useAppStore.getState().pathsRevision;
      api.listAllModels().then((all) => { if (current) applyModels(all, revision); })
        .catch((e) => { if (current && revision === useAppStore.getState().pathsRevision) setError(`Could not refresh models. ${String(e)}`); });
    }
    return () => { current = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [download?.status, pathsRevision, pathsBusy]);

  useEffect(() => {
    usageRequest.current += 1;
    setCheckingUsage(null);
    setPendingDelete(null);
    setPendingUses([]);
    setUsesAcknowledged(false);
    return () => { usageRequest.current += 1; };
  }, [pathsRevision, pathsBusy]);

  const totalSize = useMemo(
    () => [...models, ...incomplete].reduce((a, m) => a + m.size_bytes, 0),
    [models, incomplete]
  );

  const handleDeleteClick = async (path: string) => {
    const store = useAppStore.getState();
    if (store.pathsBusy || deleting || checkingUsage) return;
    // First click: arm the confirmation for this row, naming what uses it
    if (pendingDelete !== path) {
      const request = ++usageRequest.current;
      const revision = store.pathsRevision;
      setError(null);
      setCheckingUsage(path);
      try {
        const uses = await api.modelUsage(path);
        if (request !== usageRequest.current || revision !== useAppStore.getState().pathsRevision || useAppStore.getState().pathsBusy) return;
        setPendingUses(uses);
        setUsesAcknowledged(false);
        setPendingDelete(path);
      } catch (e) {
        if (request === usageRequest.current) setError(`Could not check model usage. ${String(e)}`);
      } finally {
        if (request === usageRequest.current) setCheckingUsage(null);
      }
      return;
    }
    // A model in use takes one more click
    if (pendingUses.length > 0 && !usesAcknowledged) {
      setUsesAcknowledged(true);
      return;
    }
    performDelete(path);
  };

  const performDelete = async (path: string) => {
    if (useAppStore.getState().pathsBusy) return;
    const revision = useAppStore.getState().pathsRevision;
    setPendingDelete(null);
    setDeleting(path);
    try {
      await api.deleteModel(path);
      const next = applyModels(await api.listAllModels(), revision);
      if (!next) return;
      // If the deleted model was selected in Server config, clear it
      if (useAppStore.getState().serverConfig.model_path === path) {
        setServerConfig({ model_path: next[0]?.path ?? "" });
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setDeleting(null);
    }
  };

  return (
    <div className="px-8 py-6">
      <div className="flex items-center justify-between mb-6">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Models</h1>
          <p className="text-xs text-zinc-500 mt-1">
            {models.length} {models.length === 1 ? "model" : "models"}
            {incomplete.length > 0 && ` + ${incomplete.length} incomplete`} ·{" "}
            {formatBytes(totalSize)} total · in the configured models folder{" "}
            <button type="button" onClick={() => useAppStore.getState().setPage("settings")}
              className="text-sky-400 hover:text-sky-300 underline underline-offset-2">Change in Settings</button>
          </p>
        </div>
        <button
          onClick={() => setShowDownload((v) => !v)}
          className="px-4 py-2 text-sm bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded-lg"
        >
          {showDownload ? "Close" : "Download model"}
        </button>
      </div>

      {error && (
        <div className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3 mb-4">
          {error}
        </div>
      )}

      {!hfAuthed && (
        <div className="bg-zinc-800/40 border border-zinc-700 text-zinc-400 text-xs rounded-lg p-3 mb-4">
          Public models can be downloaded without a token. For gated or private models, save an access token in Settings.
        </div>
      )}
      {showDownload && <DownloadPanel onClose={() => setShowDownload(false)} />}

      <p className="text-xs text-zinc-500 mb-3">
        Model context comes from model configuration; optional context extensions are not included. Usable context depends on server settings and available memory.
      </p>

      {/* Model list */}
      {models.length === 0 && incomplete.length === 0 ? (
        <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-8 text-center">
          <div className="text-sm text-zinc-400 mb-1">No models yet</div>
          <div className="text-xs text-zinc-600">
            Click "Download model" above to get started
            {engine && ` with ${isLlama ? "gpt-oss 120B" : "Nemotron Super"}`}.
          </div>
        </div>
      ) : (
        <div className="space-y-2">
          {models.map((m) => {
            const isActive = serverConfig.model_path === m.path;
            return (
              <div
                key={m.path}
                className={`rounded-xl p-4 flex items-center gap-4 ${
                  isActive
                    ? "bg-cyan-900/10 border border-cyan-800/40"
                    : "bg-zinc-800/40 border border-zinc-800"
                }`}
              >
                <div
                  className={`w-10 h-10 rounded-lg flex items-center justify-center ${
                    isActive
                      ? "bg-cyan-500/10 border border-cyan-500/30"
                      : "bg-zinc-800 border border-zinc-700 text-zinc-500"
                  }`}
                >
                  {isActive ? (
                    <span className="pulse-dot" />
                  ) : (
                    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
                      <path d="M21 16V8L12 3L3 8v8l9 5z" />
                      <path d="M3 8l9 5 9-5M12 13v10" />
                    </svg>
                  )}
                </div>
                <div className="flex-1 min-w-0">
                  <div className="flex items-center gap-2 mb-0.5">
                    <div className="text-sm font-semibold truncate">{m.name}</div>
                    {isActive && (
                      <div className="px-2 py-0.5 text-[10px] uppercase tracking-wider bg-cyan-500/10 text-cyan-400 border border-cyan-500/30 rounded">
                        Selected
                      </div>
                    )}
                  </div>
                  <div className="text-[11px] text-zinc-500 mono truncate">{m.path}</div>
                  <div className="text-[11px] text-zinc-400 mt-1">
                    {formatBytes(m.size_bytes)} · Model context: {m.context_length ? `${m.context_length.toLocaleString()} tokens` : "Unknown"}
                  </div>
                  <MemoryContextEstimate model={m} {...capacity} />
                </div>
                <div className="flex gap-2 flex-shrink-0 items-center">
                  {!isActive && (
                    <button
                      onClick={() => setServerConfig({ model_path: m.path })}
                      className="px-3 py-1.5 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded"
                    >
                      Select
                    </button>
                  )}
                  <DeleteControls
                    pending={pendingDelete === m.path}
                    deleting={deleting === m.path}
                    locked={m.downloading === true || pathsBusy || checkingUsage !== null}
                    checking={checkingUsage === m.path}
                    uses={pendingDelete === m.path ? pendingUses : []}
                    acknowledged={usesAcknowledged}
                    onDelete={() => handleDeleteClick(m.path)}
                    onCancel={() => setPendingDelete(null)}
                  />
                </div>
              </div>
            );
          })}
          {incomplete.map((m) => (
            <div
              key={m.path}
              className="rounded-xl p-4 flex items-center gap-4 bg-zinc-800/40 border border-orange-500/20"
            >
              <div className="w-10 h-10 rounded-lg flex items-center justify-center bg-orange-500/10 border border-orange-500/30 text-orange-400">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
                  <path d="M21 16V8L12 3L3 8v8l9 5z" />
                  <path d="M12 8v5M12 16v.01" />
                </svg>
              </div>
              <div className="flex-1 min-w-0">
                <div className="flex items-center gap-2 mb-0.5">
                  <div className="text-sm font-semibold truncate">{m.name}</div>
                  <div className="px-2 py-0.5 text-[10px] uppercase tracking-wider bg-orange-500/10 text-orange-400 border border-orange-500/30 rounded">
                    Incomplete
                  </div>
                </div>
                <div className="text-[11px] text-zinc-500 mono truncate">{m.path}</div>
                <div className="text-[11px] text-orange-400/80 mt-1">
                  {m.downloading
                    ? `${formatBytes(m.size_bytes)} so far · ${m.incomplete}. It can be loaded or deleted once the download has finished.`
                    : `${formatBytes(m.size_bytes)} · ${m.incomplete}. Cannot be loaded until its download is finished: download it again to resume, or delete it.`}
                </div>
              </div>
              <div className="flex gap-2 flex-shrink-0 items-center">
                <DeleteControls
                  pending={pendingDelete === m.path}
                  deleting={deleting === m.path}
                  locked={m.downloading === true || pathsBusy || checkingUsage !== null}
                  checking={checkingUsage === m.path}
                  uses={pendingDelete === m.path ? pendingUses : []}
                  acknowledged={usesAcknowledged}
                  onDelete={() => handleDeleteClick(m.path)}
                  onCancel={() => setPendingDelete(null)}
                />
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** The 2-click inline delete: the first click arms it, the second deletes.
 *  A model something `uses` takes a third click once those are named.
 *  `locked` while a download is writing to the model. */
function DeleteControls({
  pending,
  deleting,
  locked,
  checking,
  uses,
  acknowledged,
  onDelete,
  onCancel,
}: {
  pending: boolean;
  deleting: boolean;
  locked: boolean;
  checking: boolean;
  uses: string[];
  acknowledged: boolean;
  onDelete: () => void;
  onCancel: () => void;
}) {
  const inUse = pending && uses.length > 0;
  const label = checking
    ? "Checking use..."
    : deleting
    ? "Deleting..."
    : !pending
    ? "Delete"
    : inUse && !acknowledged
    ? "Delete anyway"
    : "Confirm delete";
  return (
    <>
      {inUse && (
        <div className="text-[11px] text-orange-400 max-w-xs text-right">
          In use: {uses.join("; ")}. Deleting breaks {uses.length === 1 ? "it" : "them"}.
        </div>
      )}
      {pending && !locked && (
        <button
          onClick={onCancel}
          className="px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded border border-zinc-700"
        >
          Cancel
        </button>
      )}
      <button
        onClick={onDelete}
        disabled={deleting || locked}
        title={locked ? "Wait for the current model or path operation to finish" : undefined}
        className={`px-3 py-1.5 text-xs rounded border font-semibold disabled:opacity-50 ${
          pending
            ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500"
            : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
        }`}
      >
        {label}
      </button>
    </>
  );
}
