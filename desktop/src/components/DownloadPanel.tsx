import { useEffect, useId, useRef, useState, type JSX } from "react";
import { api, type CatalogEntry, type OfferedPicture, type PictureChoice, type PictureOffer, type WholeRepoPlan } from "../api/tauri";
import { errorText } from "../lib/errorText";
import { formatBytes } from "../lib/format";
import { usePanelNeed, type OnNeed } from "../lib/panelNeed";
import { useAppStore, type DownloadState } from "../store/appStore";
import { FullText } from "./ui/FullText";
import { Paged } from "./ui/Paged";

let nextDownloadRequest = 0;

/** Catalog cards a page shows, two to a line, and quants a page shows, on one line: so the form
 *  is as high for a long catalog or a repo of many quants as for a short one. */
const CATALOG_PAGE = 10;
const QUANT_PAGE = 4;
const SECONDARY_BUTTON = "shrink-0 rounded-lg border border-zinc-700 bg-zinc-800 px-3 py-1 text-xs text-zinc-300 hover:bg-zinc-700";

/** A catalog entry's context length, as the form names it. */
function contextText(entry: CatalogEntry): string {
  return `Model context: ${entry.context_length ? `${entry.context_length.toLocaleString("en-US")} tokens` : "Unknown"}`;
}

/** A whole-repo plan's file count and size, as its confirmation names them. */
function filesText(plan: WholeRepoPlan): string {
  return `${plan.total_files} ${plan.total_files === 1 ? "file" : "files"} totalling ${formatBytes(plan.total_bytes)}`;
}

/** A whole-repo download (llama.cpp, no quant filter) waiting for its confirming click, which sends
 *  back the plan shown. `changed`: a confirmation found the plan changed, and this is the new one. */
interface PendingAll {
  repo: string;
  plan: WholeRepoPlan;
  changed: boolean;
}

/** The picture files a repository offers with one of its quants, waiting for the click that says which
 *  one to fetch, if any. `path` is the one shown as chosen; `changed` as in `PendingAll`. */
interface PendingPicture {
  repo: string;
  quant: string;
  offer: PictureOffer;
  path: string | null;
  changed: boolean;
}

/** A picture file as the list names it. What tells files apart comes first: the name may be cut. */
function pictureText(file: OfferedPicture): string {
  const state = {
    new: file.bytes_left < file.size_bytes ? `${formatBytes(file.bytes_left)} left` : null,
    in_place: "already here",
    older: "replaces the older one here",
    taken: "another file here has this name",
  }[file.state];
  return [file.precision, formatBytes(file.size_bytes), state, file.path].filter(Boolean).join(" · ");
}

/** How long `bytes` take over a line of 100 Mbit/s, which the text names. */
function timeText(bytes: number): string {
  const minutes = (bytes * 8) / 100e6 / 60;
  if (minutes < 1) return "under a minute at 100 Mbit/s";
  if (minutes < 90) return `about ${Math.round(minutes)} ${Math.round(minutes) === 1 ? "minute" : "minutes"} at 100 Mbit/s`;
  return `about ${(minutes / 60).toFixed(1)} hours at 100 Mbit/s`;
}

/** What a click on the download button fetches: the model, the picture file, the sum and its time. */
function offerText({ offer, path }: PendingPicture): string {
  const left = offer.files.find((file) => file.path === path)?.bytes_left ?? 0;
  const total = offer.model_bytes + left;
  const model = offer.model_bytes > 0
    ? `${offer.installed ? "update of the model" : "model"} ${formatBytes(offer.model_bytes)}`
    : "model already here";
  const picture = path === null ? "no picture file" : left > 0 ? `picture file ${formatBytes(left)}` : "picture file already here";
  const sum = total > 0 ? `To download: ${formatBytes(total)}, ${timeText(total)}` : "Nothing to download";
  return `${sum} (${model}, ${picture}).`;
}

/** The download form, which Home's server panel shows in place of a row's content: catalog, quant,
 *  custom repo and, below them, the whole-repo confirmation or the choice of a picture file, each held to a fixed height (lists paged, long
 *  texts cut with the whole text on focus). The download itself lives in the store, and
 *  `DownloadStatus` shows its progress and result. */
export function DownloadPanel({ onClose, onAsk, onNeed }: {
  onClose: () => void;
  /** The whole-repo confirmation or the picture file is asked: Home shows the form again if a row was chosen meanwhile. */
  onAsk?: () => void;
  onNeed?: OnNeed;
}): JSX.Element {
  const panel = usePanelNeed(onNeed);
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
  const [pendingPicture, setPendingPicture] = useState<PendingPicture | null>(null);
  const downloadRequest = useRef<string | null>(null);
  const confirmationRevision = useRef(0);
  const repoId = useId();
  const quantId = useId();
  const pictureId = useId();

  // The catalog can arrive after the panel opens: select its first entry then.
  useEffect(() => {
    if (catalog.length > 0 && !selectedRepo) {
      setSelectedRepo(catalog[0].repo_id);
      setSelectedQuant(catalog[0].quants[0] ?? "");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [catalog]);

  // A changed selection or destination needs a fresh look at the repository.
  useEffect(() => {
    confirmationRevision.current += 1;
    setPendingAll(null);
    setPendingPicture(null);
  }, [customRepo, customQuant, selectedRepo, selectedQuant, pathsRevision, pathsBusy]);

  const selectedEntry = catalog.find((c) => c.repo_id === selectedRepo);

  /** Start the download, or send back what was reviewed. `onlyPicture` leaves the installed model as it is. */
  const handleStartDownload = async (onlyPicture = false) => {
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
    const reviewed = quant === null && pendingAll?.repo === repo ? pendingAll.plan : null;
    setPendingAll(null);
    const offered = quant !== null && pendingPicture?.repo === repo && pendingPicture.quant === quant ? pendingPicture : null;
    setPendingPicture(null);
    const picture: PictureChoice = offered
      ? { choice: "reviewed", path: offered.path, only: onlyPicture, plan_id: offered.offer.plan_id }
      : { choice: "ask" };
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
      const outcome = reviewed
        ? await api.downloadModel(repo, quant, true, requestId, reviewed)
        : quant !== null
        ? await api.downloadModel(repo, quant, false, requestId, undefined, picture)
        : await api.downloadModel(repo, quant, false, requestId);
      const current = useAppStore.getState();
      if (current.download?.request_id !== requestId) return;
      if (outcome.status === "confirm_all") {
        // No transfer has happened. Only the unchanged selection/destination
        // may reuse this plan for its explicit confirming click. A confirmation
        // whose plan changed gets the new plan to review, never a download.
        setDownload(null);
        if (revision === current.pathsRevision && !current.pathsBusy && confirmation === confirmationRevision.current) {
          const { total_files, total_bytes, revision: commit, plan_id } = outcome;
          setPendingAll({ repo, plan: { total_files, total_bytes, revision: commit, plan_id }, changed: outcome.changed === true });
          onAsk?.();
        }
      } else if (outcome.status === "choose_picture") {
        // As above: nothing was transferred, and only this selection may use the offer.
        setDownload(null);
        if (quant !== null && revision === current.pathsRevision && !current.pathsBusy && confirmation === confirmationRevision.current) {
          const { files, chosen, model_bytes, installed, plan_id } = outcome;
          // What the user chose before the repository changed stays chosen, if it is still offered.
          const again = offered && (offered.path === null || files.some((f) => f.path === offered.path && f.state !== "taken"));
          setPendingPicture({
            repo, quant, offer: { files, chosen, model_bytes, installed, plan_id },
            path: again ? offered.path : chosen, changed: outcome.changed === true,
          });
          onAsk?.();
        }
      } else if (outcome.status === "cancelled") {
        current.patchDownload(requestId, { status: "cancelled", note: outcome.note });
      } else {
        // IPC is authoritative even when a terminal event was missed.
        current.patchDownload(requestId, { status: "finished", already_present: outcome.already_present, note: outcome.note, picture_file: outcome.picture_file });
      }
    } catch (e) {
      const current = useAppStore.getState();
      if (current.download?.request_id === requestId && current.download.status !== "error") {
        current.patchDownload(requestId, { status: "error", error: errorText(e, "ion could not finish the download.") });
      }
    } finally {
      if (downloadRequest.current === requestId) downloadRequest.current = null;
    }
  };

  const pictureLeft = pendingPicture?.offer.files.find((f) => f.path === pendingPicture.path)?.bytes_left ?? 0;
  const offeredBytes = (pendingPicture?.offer.model_bytes ?? 0) + pictureLeft;

  return (
    <section ref={panel} aria-label="Download a new model"
      className="flex h-full min-h-0 flex-col gap-2 overflow-hidden rounded-xl border border-zinc-800 bg-zinc-800/40 p-3 text-xs">
      <div className="flex shrink-0 items-center justify-between gap-3">
        <h2 className="min-w-0 truncate text-sm font-semibold">Download a new model</h2>
        <button type="button" onClick={onClose} className={SECONDARY_BUTTON}>Close</button>
      </div>

      {error && (
        <div role="alert" className="shrink-0 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2 py-1 text-rose-400">
          <FullText lines={2} text={error} />
        </div>
      )}

      {!hfAuthed && (
        <FullText stop="cut" className="shrink-0 text-zinc-400"
          text="Public models can be downloaded without a token. For gated or private models, save an access token in Settings." />
      )}

      <div className="shrink-0 space-y-1">
        <div className="text-[11px] text-zinc-400">Recommended models{engine && ` (${isLlama ? "GGUF" : "MLX format"})`}</div>
        <Paged items={catalog} size={CATALOG_PAGE} noun="Model">
          {(page) => (
            <div className="grid grid-cols-2 gap-1">
              {page.map((entry) => {
                const chosen = selectedRepo === entry.repo_id && !customRepo;
                return (
                  <button
                    type="button"
                    key={entry.repo_id}
                    data-catalog-card
                    aria-pressed={chosen}
                    title={`${entry.display_name} · ${entry.size_estimate}\n${entry.description}\n${contextText(entry)}`}
                    onClick={() => {
                      setSelectedRepo(entry.repo_id);
                      setSelectedQuant(entry.quants[0] ?? "");
                      setCustomRepo("");
                    }}
                    className={`flex h-8 min-w-0 items-center justify-between gap-2 rounded-lg border px-2 text-left transition-colors ${
                      chosen ? "bg-sky-500/10 border-sky-500/40" : "bg-zinc-900/60 border-zinc-800 hover:border-zinc-700"
                    }`}
                  >
                    <span className="min-w-0 truncate font-semibold">{entry.display_name}</span>
                    <span className="shrink-0 whitespace-nowrap text-[10px] text-zinc-500 mono">{entry.size_estimate}</span>
                  </button>
                );
              })}
            </div>
          )}
        </Paged>
        {!customRepo && selectedEntry && (
          <div data-catalog-detail>
            <FullText stop="cut" className="text-[11px] text-zinc-400" text={`${selectedEntry.description} ${contextText(selectedEntry)}.`} />
          </div>
        )}
      </div>

      {!customRepo && selectedEntry && selectedEntry.quants.length > 0 && (
        <div className="shrink-0 space-y-1">
          <div className="text-[11px] text-zinc-400">Quantization</div>
          <Paged items={selectedEntry.quants} size={QUANT_PAGE} noun="Quant" key={selectedEntry.repo_id}>
            {(page) => (
              <div className="grid grid-cols-4 gap-1">
                {page.map((q) => (
                  <button
                    type="button"
                    key={q}
                    data-quant
                    aria-pressed={selectedQuant === q}
                    title={q}
                    onClick={() => setSelectedQuant(q)}
                    className={`h-7 min-w-0 truncate rounded border px-2 mono ${
                      selectedQuant === q
                        ? "bg-sky-500/10 border-sky-500/40 text-sky-400"
                        : "bg-zinc-900/60 border-zinc-800 text-zinc-400 hover:border-zinc-700"
                    }`}
                  >
                    {q}
                  </button>
                ))}
              </div>
            )}
          </Paged>
        </div>
      )}

      {/* The offer for a catalog entry takes this block's place, so the form fits the shortest window with a
          full page of cards too. Typing here would drop the offer anyway; its Cancel brings the block back. */}
      {(!pendingPicture || customRepo) && (
        <div className="shrink-0 space-y-1">
          <label htmlFor={repoId} className="block truncate text-[11px] text-zinc-400">Or enter a custom Hugging Face repo id</label>
          <input
            id={repoId}
            type="text"
            placeholder="owner/repo-name"
            value={customRepo}
            onChange={(e) => setCustomRepo(e.target.value)}
            className="h-7 w-full rounded-lg border border-zinc-800 bg-zinc-900 px-2 mono"
          />
          {isLlama && (
            <>
              <label htmlFor={quantId} title="Quant filter for the custom repo (blank downloads every file)"
                className="block truncate text-[11px] text-zinc-400">Quant filter for the custom repo (blank downloads every file)</label>
              <input
                id={quantId}
                type="text"
                placeholder="e.g. Q4_K_M or UD-Q4_K_XL"
                value={customQuant}
                onChange={(e) => setCustomQuant(e.target.value)}
                className="h-7 w-full rounded-lg border border-zinc-800 bg-zinc-900 px-2 mono"
              />
            </>
          )}
        </div>
      )}

      {pendingAll && (
        <div className="shrink-0 rounded border border-orange-500/20 bg-orange-500/5 px-2 py-1">
          {/* A changed plan takes the same two lines, so the form keeps its height. */}
          <div data-whole-repo>
            {pendingAll.changed ? (
              <div data-whole-repo-changed>
                <FullText lines={2} className="text-[11px] text-orange-400"
                  text={`The download changed since you reviewed it: every file in ${pendingAll.repo} is now ${filesText(pendingAll.plan)}. Add a quant filter to fetch just one.`} />
              </div>
            ) : (
              <FullText lines={2} className="text-[11px] text-orange-400"
                text={`No quant filter: this downloads every file in ${pendingAll.repo}, ${filesText(pendingAll.plan)}. Add a quant filter to fetch just one.`} />
            )}
          </div>
        </div>
      )}

      {pendingPicture && (
        <div data-picture-offer className="shrink-0 space-y-1 rounded border border-sky-500/20 bg-sky-500/5 px-2 py-1">
          {pendingPicture.changed && (
            <FullText stop="cut" className="text-[11px] text-orange-400" text="The repository changed since you reviewed it. Nothing was downloaded." />
          )}
          <div className="flex items-baseline gap-2 text-[11px]">
            <label htmlFor={pictureId} className="shrink-0 font-semibold">Picture file</label>
            <FullText stop="cut" className="flex-1 text-zinc-400"
              text="A model needs one to read pictures. Downloading it does not turn pictures on." />
          </div>
          <select
            id={pictureId}
            value={pendingPicture.path ?? ""}
            title={pendingPicture.path ?? undefined}
            onChange={(e) => setPendingPicture({ ...pendingPicture, path: e.currentTarget.value || null })}
            className="block h-7 w-full min-w-0 truncate rounded border border-zinc-700 bg-zinc-900 px-2 text-xs text-zinc-300"
          >
            <option value="">No picture file</option>
            {pendingPicture.offer.files.map((file) => (
              <option key={file.path} value={file.path} disabled={file.state === "taken"}>{pictureText(file)}</option>
            ))}
          </select>
          <div data-picture-sum>
            <FullText stop="cut" lines={2} className="text-[11px] text-zinc-400" text={offerText(pendingPicture)} />
          </div>
        </div>
      )}

      <div className="flex shrink-0 gap-2">
        <button
          type="button"
          onClick={() => void handleStartDownload()}
          disabled={download?.status === "downloading" || pathsBusy}
          className={`px-4 py-1.5 text-sm disabled:bg-zinc-800 disabled:text-zinc-500 text-zinc-950 font-semibold rounded-lg ${
            pendingAll
              ? "bg-orange-500 hover:bg-orange-400"
              : "bg-sky-500 hover:bg-sky-400"
          }`}
        >
          {download?.status === "downloading"
            ? download.stage === "preparing" ? "Preparing..." : "Downloading..."
            : pendingAll
            ? `Confirm: download all ${formatBytes(pendingAll.plan.total_bytes)}`
            : pendingPicture
            ? offeredBytes > 0 ? `Download ${formatBytes(offeredBytes)}` : "Check files"
            : "Start download"}
        </button>
        {pendingPicture?.offer.installed && pendingPicture.offer.model_bytes > 0 && pendingPicture.path !== null && (
          <button type="button" onClick={() => void handleStartDownload(true)} disabled={download?.status === "downloading" || pathsBusy}
            title="Fetch only the picture file and leave the installed model as it is" className={SECONDARY_BUTTON}>
            Only the picture file{pictureLeft > 0 && ` (${formatBytes(pictureLeft)})`}
          </button>
        )}
        {(pendingAll || pendingPicture) && (
          <button type="button" onClick={() => { setPendingAll(null); setPendingPicture(null); }} className={SECONDARY_BUTTON}>
            Cancel
          </button>
        )}
      </div>
    </section>
  );
}

/** The download's preparation, progress, Cancel download, result and error, read from the
 *  store, pinned above Your models' list. It renders whether or not the download form is open, and
 *  nothing while no download is shown. Each part keeps its lines: a long repo id, file name, error
 *  or hint is cut, with the whole text on focus. */
export function DownloadStatus(): JSX.Element | null {
  const download = useAppStore((s) => s.download);
  const setDownload = useAppStore((s) => s.setDownload);
  const [cancelling, setCancelling] = useState(false);

  useEffect(() => {
    if (download?.status !== "downloading") setCancelling(false);
  }, [download?.status]);

  const handleCancelDownload = async () => {
    const current = useAppStore.getState().download;
    if (cancelling || current?.status !== "downloading") return;
    const requestId = current.request_id;
    setCancelling(true);
    useAppStore.getState().patchDownload(requestId, { error: undefined });
    try {
      // Admission registers in a blocking worker. A click during preparation
      // may arrive first, so retry only this request until it is acknowledged.
      // An adopted download was registered when it was read: once the backend
      // no longer reports it, it has ended, and its end event or the next read
      // ends it here too.
      for (let attempt = 0; attempt < 20; attempt += 1) {
        const active = useAppStore.getState().download;
        if (active?.request_id !== requestId || active.status !== "downloading") return;
        if (await api.cancelDownload(requestId)) return;
        if (active.adopted && (await api.getDownloadState())?.request_id !== requestId) return;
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
    <div data-download-status role={download.status === "error" ? "alert" : "status"}
      aria-live="polite" className="shrink-0 space-y-1 rounded-lg border border-zinc-700 bg-zinc-900/60 px-2 py-1.5 text-xs">
      <div className="flex items-center gap-2">
        <FullText stop="cut" className={`flex-1 font-medium ${download.status === "finished" ? "text-cyan-400" : download.status === "error" ? "text-rose-400" : "text-zinc-200"}`}
          text={download.status === "finished"
            ? download.already_present
              ? "Already downloaded and up to date."
              : "Download complete."
            : download.status === "error"
            ? "Download stopped."
            : download.status === "cancelled"
            ? "Download cancelled."
            : download.stage === "preparing"
            ? "Preparing download — checking repository files and available space…"
            : "Downloading and checking model files…"} />
        {download.status === "downloading" ? (
          <button onClick={handleCancelDownload} disabled={cancelling || download.cancel_requested === true}
            className="shrink-0 whitespace-nowrap px-2 py-0.5 text-xs bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded border border-zinc-700 disabled:opacity-50">
            {cancelling || download.cancel_requested === true ? "Cancelling..." : "Cancel download"}
          </button>
        ) : (
          <button onClick={() => setDownload(null)} aria-label="Dismiss download result"
            className="shrink-0 text-xs text-zinc-400 hover:text-zinc-200">Dismiss</button>
        )}
      </div>
      <FullText stop="cut" className="mono text-[11px] text-zinc-400" text={download.repo_id} />
      {download.status === "downloading" && download.stage === "transferring" && (
        <>
          <div className="flex items-center gap-2 text-[11px] text-zinc-400">
            <FullText stop="cut" className="flex-1" text={`File ${download.file_index} of ${download.total_files}${download.current_file ? ` · ${download.current_file}` : ""}`} />
            <span className="shrink-0 whitespace-nowrap mono">{formatBytes(download.overall_bytes_done)} / {formatBytes(download.overall_bytes_total)} ({downloadPct}%)</span>
          </div>
          <div className="h-1.5 bg-zinc-800 rounded-full overflow-hidden">
            <div className="h-full bg-sky-500 transition-all" style={{ width: `${downloadPct}%` }} />
          </div>
        </>
      )}
      {download.error && <FullText lines={2} className="text-rose-400" text={download.error} />}
      {download.status === "finished" && (
        <FullText stop="cut" lines={2} className="text-zinc-400"
          text={`${download.already_present ? "No files needed downloading. " : ""}Select the installed model under Your models, then click Start server.`} />
      )}
      {download.status === "finished" && download.picture_file && (
        <FullText stop="cut" lines={2} className="text-zinc-400"
          text={`No setup was changed. To use pictures, choose this under Picture file on Basics: ${download.picture_file}`} />
      )}
      {(download.status === "finished" || download.status === "cancelled") && download.note && (
        <FullText stop="cut" lines={2} className="text-orange-400" text={download.note} />
      )}
      {download.status === "error" && (
        <FullText stop="cut" lines={2} className="text-zinc-400" text="Resolve the issue above, then open + Download and use Start download to retry." />
      )}
      {download.status === "cancelled" && (
        <FullText stop="cut" lines={2} className="text-zinc-400"
          text="What was downloaded is kept. Open + Download and start the download again to continue." />
      )}
    </div>
  );

  return downloadFeedback || null;
}
