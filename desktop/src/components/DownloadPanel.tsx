import { useEffect, useRef, useState, type JSX } from "react";
import { api } from "../api/tauri";
import { errorText } from "../lib/errorText";
import { formatBytes } from "../lib/format";
import { useAppStore, type DownloadState } from "../store/appStore";

let nextDownloadRequest = 0;

/** A whole-repo download (llama.cpp, no quant filter) waiting for its confirming click. */
interface PendingAll {
  repo: string;
  files: number;
  bytes: number;
}

/** The download form: catalog, quant, custom repo and the whole-repo confirmation. The
 *  download itself lives in the store, and `DownloadStatus` shows its progress and result. */
export function DownloadPanel({ onClose }: { onClose: () => void }): JSX.Element {
  const catalog = useAppStore((s) => s.catalog);
  const download = useAppStore((s) => s.download);
  const setDownload = useAppStore((s) => s.setDownload);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const hfAuthed = useAppStore((s) => s.hfAuthed);

  // Unset when the platform could not be detected: labels stay neutral then.
  const engine = useAppStore((s) => s.platform?.engine);
  const isLlama = engine === "llamacpp";

  const [customRepo, setCustomRepo] = useState("");
  const [selectedRepo, setSelectedRepo] = useState<string>(() => catalog[0]?.repo_id ?? "");
  const [selectedQuant, setSelectedQuant] = useState<string>(() => catalog[0]?.quants[0] ?? "");
  // Prefilled so a custom GGUF repo fetches one quant unless cleared on purpose
  const [customQuant, setCustomQuant] = useState("Q4_K_M");
  const [error, setError] = useState<string | null>(null);
  const [pendingAll, setPendingAll] = useState<PendingAll | null>(null);
  const downloadRequest = useRef<string | null>(null);
  const confirmationRevision = useRef(0);

  // The catalog can arrive after the panel opens: select its first entry then.
  useEffect(() => {
    if (catalog.length > 0 && !selectedRepo) {
      setSelectedRepo(catalog[0].repo_id);
      setSelectedQuant(catalog[0].quants[0] ?? "");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [catalog]);

  // A changed selection or destination needs a fresh whole-repo size check.
  useEffect(() => {
    confirmationRevision.current += 1;
    setPendingAll(null);
  }, [customRepo, customQuant, selectedRepo, selectedQuant, pathsRevision, pathsBusy]);

  const selectedEntry = catalog.find((c) => c.repo_id === selectedRepo);

  const handleStartDownload = async () => {
    const store = useAppStore.getState();
    if (store.pathsBusy || store.download?.status === "downloading" || downloadRequest.current) return;
    const repo = customRepo.trim() || selectedRepo;
    const quant = !isLlama ? null : customRepo.trim()
      ? customQuant.trim() || null
      : selectedQuant || null;
    if (!repo) {
      setError("Pick a catalog entry or enter a custom repo id");
      return;
    }
    const requestId = `${Date.now()}-${++nextDownloadRequest}`;
    const revision = store.pathsRevision;
    const confirmation = confirmationRevision.current;
    downloadRequest.current = requestId;
    setError(null);
    const confirmed = quant === null && pendingAll?.repo === repo;
    setPendingAll(null);
    const pendingDownload: DownloadState = {
      request_id: requestId,
      repo_id: repo,
      current_file: "",
      file_index: 0,
      total_files: 0,
      bytes_done: 0,
      bytes_total: 0,
      overall_bytes_done: 0,
      overall_bytes_total: 0,
      status: "downloading",
      stage: "preparing",
    };
    setDownload(pendingDownload);
    try {
      const outcome = await api.downloadModel(repo, quant, confirmed, requestId);
      const current = useAppStore.getState();
      if (current.download?.request_id !== requestId) return;
      if (outcome.status === "confirm_all") {
        // No transfer has happened. Only the unchanged selection/destination
        // may reuse this size check for its explicit confirming click.
        setDownload(null);
        if (revision === current.pathsRevision && !current.pathsBusy && confirmation === confirmationRevision.current) {
          setPendingAll({ repo, files: outcome.total_files, bytes: outcome.total_bytes });
        }
      } else if (outcome.status === "cancelled") {
        current.patchDownload(requestId, { status: "cancelled" });
      } else {
        // IPC is authoritative even when a terminal event was missed.
        current.patchDownload(requestId, { status: "finished", already_present: outcome.already_present });
      }
    } catch (e) {
      const current = useAppStore.getState();
      if (current.download?.request_id === requestId && current.download.status !== "error") {
        current.patchDownload(requestId, { status: "error", error: errorText(e, "Herd could not finish the download.") });
      }
    } finally {
      if (downloadRequest.current === requestId) downloadRequest.current = null;
    }
  };

  return (
    <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5 mb-5">
      <div className="flex items-center justify-between mb-4">
        <div className="text-xs uppercase tracking-wider text-zinc-500">
          Download a new model
        </div>
        <button onClick={onClose} className="text-xs text-zinc-400 hover:text-zinc-200">Close</button>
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

      <div className="space-y-4">
        <div>
          <label className="text-[11px] text-zinc-400 block mb-1.5">
            Recommended models{engine && ` (${isLlama ? "GGUF" : "MLX format"})`}
          </label>
          <div className="grid grid-cols-2 gap-2">
            {catalog.map((entry) => (
              <button
                key={entry.repo_id}
                onClick={() => {
                  setSelectedRepo(entry.repo_id);
                  setSelectedQuant(entry.quants[0] ?? "");
                  setCustomRepo("");
                }}
                className={`text-left p-3 rounded-lg border transition-colors ${
                  selectedRepo === entry.repo_id && !customRepo
                    ? "bg-sky-500/10 border-sky-500/40"
                    : "bg-zinc-900/60 border-zinc-800 hover:border-zinc-700"
                }`}
              >
                <div className="flex items-center justify-between mb-0.5">
                  <div className="text-sm font-semibold">{entry.display_name}</div>
                  <div className="text-[10px] text-zinc-500 mono">
                    {entry.size_estimate}
                  </div>
                </div>
                <div className="text-[11px] text-zinc-500">{entry.description}</div>
                <div className="text-[11px] text-zinc-400 mt-1">
                  Model context: {entry.context_length ? `${entry.context_length.toLocaleString()} tokens` : "Unknown"}
                </div>
              </button>
            ))}
          </div>
        </div>

        {!customRepo && selectedEntry && selectedEntry.quants.length > 0 && (
          <div>
            <label className="text-[11px] text-zinc-400 block mb-1.5">Quantization</label>
            <div className="flex flex-wrap gap-2">
              {selectedEntry.quants.map((q) => (
                <button
                  key={q}
                  onClick={() => setSelectedQuant(q)}
                  className={`px-3 py-1.5 text-xs mono rounded border ${
                    selectedQuant === q
                      ? "bg-sky-500/10 border-sky-500/40 text-sky-400"
                      : "bg-zinc-900/60 border-zinc-800 text-zinc-400 hover:border-zinc-700"
                  }`}
                >
                  {q}
                </button>
              ))}
            </div>
          </div>
        )}

        <div>
          <label className="text-[11px] text-zinc-400 block mb-1.5">
            Or enter a custom Hugging Face repo id
          </label>
          <input
            type="text"
            placeholder="owner/repo-name"
            value={customRepo}
            onChange={(e) => setCustomRepo(e.target.value)}
            className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
          />
          {isLlama && (
            <>
              <label className="text-[11px] text-zinc-400 block mt-3 mb-1.5">
                Quant filter for the custom repo (blank downloads every file)
              </label>
              <input
                type="text"
                placeholder="e.g. Q4_K_M or UD-Q4_K_XL"
                value={customQuant}
                onChange={(e) => setCustomQuant(e.target.value)}
                className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono"
              />
            </>
          )}
        </div>

        {pendingAll && (
          <div className="text-[11px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2">
            No quant filter: this downloads every file in{" "}
            <span className="mono">{pendingAll.repo}</span>, {pendingAll.files}{" "}
            {pendingAll.files === 1 ? "file" : "files"} totalling{" "}
            {formatBytes(pendingAll.bytes)}. Add a quant filter to fetch just one.
          </div>
        )}

        <div className="flex gap-2">
          <button
            onClick={handleStartDownload}
            disabled={download?.status === "downloading" || pathsBusy}
            className={`px-4 py-2 text-sm disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded-lg ${
              pendingAll
                ? "bg-orange-500 hover:bg-orange-400"
                : "bg-sky-500 hover:bg-sky-400"
            }`}
          >
            {download?.status === "downloading"
              ? download.stage === "preparing" ? "Preparing..." : "Downloading..."
              : pendingAll
              ? `Confirm: download all ${formatBytes(pendingAll.bytes)}`
              : "Start download"}
          </button>
          {pendingAll && (
            <button
              onClick={() => setPendingAll(null)}
              className="px-4 py-2 text-sm bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg border border-zinc-700"
            >
              Cancel
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

/** The download's preparation, progress, Cancel download, result and error, read from the
 *  store. It renders whether or not the download form is open, and nothing while no download
 *  is shown. */
export function DownloadStatus(): JSX.Element | null {
  const download = useAppStore((s) => s.download);
  const setDownload = useAppStore((s) => s.setDownload);
  const isLlama = useAppStore((s) => s.platform?.engine) === "llamacpp";
  const [cancelling, setCancelling] = useState(false);
  const downloadFeedbackRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (download?.status !== "downloading") setCancelling(false);
  }, [download?.status]);

  useEffect(() => {
    if (download) downloadFeedbackRef.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [download?.request_id, download?.status]);

  const handleCancelDownload = async () => {
    const current = useAppStore.getState().download;
    if (cancelling || current?.status !== "downloading") return;
    const requestId = current.request_id;
    setCancelling(true);
    useAppStore.getState().patchDownload(requestId, { error: undefined });
    try {
      // Admission registers in a blocking worker. A click during preparation
      // may arrive first, so retry only this request until it is acknowledged.
      for (let attempt = 0; attempt < 20; attempt += 1) {
        const active = useAppStore.getState().download;
        if (active?.request_id !== requestId || active.status !== "downloading") return;
        if (await api.cancelDownload(requestId)) return;
        if (attempt < 19) await new Promise((resolve) => setTimeout(resolve, 250));
      }
      throw new Error("The download is still preparing. Try Cancel download again.");
    } catch (e) {
      if (useAppStore.getState().download?.request_id === requestId) {
        useAppStore.getState().patchDownload(requestId, { error: `Could not cancel the download. ${errorText(e, "Try Cancel download again.")}` });
        setCancelling(false);
      }
    }
  };

  const downloadPct = download
    ? download.overall_bytes_total > 0
      ? Math.round((download.overall_bytes_done / download.overall_bytes_total) * 100)
      : 0
    : 0;

  const downloadFeedback = download && (
    <div ref={downloadFeedbackRef} role={download.status === "error" ? "alert" : "status"}
      aria-live="polite" className="bg-zinc-900/60 border border-zinc-700 rounded-lg p-4 mb-5">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="text-xs mono break-all text-zinc-400">{download.repo_id}</div>
          <div className={`text-sm font-medium mt-1 ${download.status === "finished" ? "text-cyan-400" : download.status === "error" ? "text-rose-400" : "text-zinc-200"}`}>
            {download.status === "finished"
              ? download.already_present
                ? "Already downloaded — checked against repository file sizes."
                : "Download complete."
              : download.status === "error"
              ? "Download failed."
              : download.status === "cancelled"
              ? "Download cancelled."
              : download.stage === "preparing"
              ? "Preparing download — checking repository files and available space…"
              : "Downloading model files…"}
          </div>
        </div>
        {download.status === "downloading" ? (
          <button onClick={handleCancelDownload} disabled={cancelling}
            className="shrink-0 px-3 py-1.5 text-xs bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded border border-zinc-700 disabled:opacity-50">
            {cancelling ? "Cancelling..." : "Cancel download"}
          </button>
        ) : (
          <button onClick={() => setDownload(null)} aria-label="Dismiss download result"
            className="shrink-0 text-xs text-zinc-400 hover:text-zinc-200">Dismiss</button>
        )}
      </div>
      {download.status === "downloading" && download.stage === "transferring" && (
        <>
          <div className="text-[11px] text-zinc-400 mt-3">
            File {download.file_index} of {download.total_files}
            {download.current_file && <span className="mono break-all"> · {download.current_file}</span>}
            <span className="block mt-1 mono">{formatBytes(download.overall_bytes_done)} / {formatBytes(download.overall_bytes_total)} ({downloadPct}%)</span>
          </div>
          <div className="h-2 bg-zinc-800 rounded-full overflow-hidden mt-2">
            <div className="h-full bg-sky-500 transition-all" style={{ width: `${downloadPct}%` }} />
          </div>
        </>
      )}
      {download.error && <div className="text-xs text-rose-400 mt-2">{download.error}</div>}
      {download.status === "finished" && (
        <div className="text-xs text-zinc-400 mt-2">
          {download.already_present && "No files needed downloading. "}
          Select the installed model under Your models, then click Start server.
        </div>
      )}
      {download.status === "error" && (
        <div className="text-xs text-zinc-400 mt-2">Resolve the issue above, then open + Download and use Start download to retry.</div>
      )}
      {download.status === "cancelled" && (
        <div className="text-xs text-zinc-400 mt-2">
          {isLlama
            ? "Completed files are kept. Open + Download and start the download again to resume retained partial files."
            : "Completed files are kept. Open + Download and start the download again; incomplete MLX files restart from the beginning."}
        </div>
      )}
    </div>
  );

  return downloadFeedback || null;
}
