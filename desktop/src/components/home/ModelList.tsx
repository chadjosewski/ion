import { useEffect, useRef, useState, type JSX, type MouseEvent, type ReactNode } from "react";
import { api, type LocalModel } from "../../api/tauri";
import { DownloadPanel, DownloadStatus } from "../DownloadPanel";
import type { CheckQueue } from "../../lib/checkQueue";
import { errorText } from "../../lib/errorText";
import { formatBytes } from "../../lib/format";
import type { HomeRow } from "../../lib/homeModel";
import { rowState, type RowView } from "../../lib/rowState";
import { useAppStore } from "../../store/appStore";
import { MeasurePanel } from "./MeasurePanel";
import { RecheckSlot } from "./RecheckSlot";

/** Where a model or setup Delete stands. `armed` is the key whose Delete waits for its second
 *  click: a setup row's id, or `model:<path>` for a model (a row or an incomplete download).
 *  `uses` names what refers to an armed model; while it names anything, one more click
 *  (`acknowledged`) confirms. `checking` is the model whose usage is being read, `deleting` the
 *  key being deleted. */
export interface DeleteState {
  armed: string | null;
  uses: string[];
  acknowledged: boolean;
  checking: string | null;
  deleting: string | null;
}

export const NO_DELETE: DeleteState = { armed: null, uses: [], acknowledged: false, checking: null, deleting: null };

/** What a click on Delete for `key` does: arm a setup's confirmation, read what names a model
 *  first, acknowledge the setups that name it, or delete; nothing while a check or delete runs. */
export function deleteStep(state: DeleteState, key: string): "arm" | "check_usage" | "acknowledge" | "delete" | null {
  if (state.checking !== null || state.deleting !== null) return null;
  const isModel = key.startsWith("model:");
  if (state.armed !== key) return isModel ? "check_usage" : "arm";
  if (isModel && state.uses.length > 0 && !state.acknowledged) return "acknowledge";
  return "delete";
}

/** The setup problem the list shows once above its rows. With a provider: the text shared by
 *  every setup problem among the rows and the top card, null when they differ or there is none.
 *  In free Herd, where rows run no checks: the top card's. */
export function setupBanner(views: RowView[], top: RowView | null, checksLaunches: boolean): string | null {
  if (!checksLaunches) return top?.kind === "setup" && top.text ? top.text : null;
  const setups = [...views, ...(top ? [top] : [])].filter((view) => view.kind === "setup");
  const text = setups[0]?.text;
  return text && setups.every((view) => view.text === text) ? text : null;
}

export interface ModelListViewProps {
  rows: HomeRow[];
  views: Record<string, RowView>;
  selected: string | null;
  runningRowId: string | null;
  /** A switch target runs (`switchTarget(server, signIn) !== null`): fits and tight rows read
   *  "if you switch". */
  switching: boolean;
  engine: "mlx" | "llamacpp";
  badges: Record<string, string>;
  setupBanner: string | null;
  incomplete: LocalModel[];
  totalBytes: number;
  onSelect(id: string): void;
  onMeasure(id: string): void;
  onRecheck(id: string): void;
  onRecheckSetup(): void;
  /** The row whose Measure panel is open. */
  measuring?: string | null;
  confirming?: DeleteState;
  /** A paths operation runs: deletes and default changes wait. */
  pathsBusy?: boolean;
  /** A recheck the banner's Check again asked for is pending; by default, any setup row's. */
  bannerPending?: boolean;
  onSetDefault?(id: string): void;
  onEdit?(id: string): void;
  /** A Delete click on a setup row (its id) or a model (`model:<path>`). */
  onDelete?(id: string): void;
  onCancelDelete?(): void;
}

const LINK_BUTTON = "text-xs text-sky-400 hover:text-sky-300 disabled:opacity-50";
const ACTION_BUTTON = "min-w-[4.75rem] rounded border px-2 py-1 text-xs font-semibold whitespace-nowrap disabled:opacity-50";
const MENU_BUTTON = "px-2 py-1 text-xs bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-300 rounded border border-zinc-700";
const TAG = "px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-400";
const CARD = "relative grid h-24 w-full shrink-0 box-border grid-cols-[minmax(0,1fr)_auto] gap-x-3 rounded-lg border px-3 py-2";
const DIALOG = "m-auto w-96 max-w-[90vw] max-h-[80vh] overflow-auto rounded-lg border border-zinc-700 bg-zinc-900 p-4 text-xs text-zinc-200 shadow-lg backdrop:bg-black/60";
const SCROLL_LINE = "min-w-0 overflow-x-auto whitespace-nowrap";
const NO_INFO: RowView = { kind: "no_info", text: "", context: null, rechecking: false, pending: false, checkedAt: null };
const GIB = 1024 ** 3;

/** A token count as rows show it: 32,768. */
function tokens(n: number): string {
  return n.toLocaleString("en-US");
}

/** HH:MM:SS in 24-hour local time, as the top card shows its check time. */
function clockTime(ts: number): string {
  const d = new Date(ts);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((n) => String(n).padStart(2, "0")).join(":");
}

/** A click handler for a control inside a row: it does not also select the row. */
function act(fn: () => void) {
  return (e: MouseEvent) => {
    e.stopPropagation();
    fn();
  };
}

function Spinner() {
  return <span aria-hidden className="w-2 h-2 rounded-full bg-orange-400 animate-pulse" />;
}

/** A row's check state, with its Measure or Check again action. */
function RowStatus(props: {
  id: string;
  view: RowView;
  banner: string | null;
  running: boolean;
  ifSwitch: boolean;
  onMeasure(id: string): void;
  onRecheck(id: string): void;
}): JSX.Element | null {
  const { id, view, banner, running, ifSwitch, onMeasure, onRecheck } = props;
  if (running) {
    return <span className="flex items-center gap-1.5 text-cyan-300"><span className="pulse-dot" />Running</span>;
  }
  const title = view.checkedAt !== null && view.kind !== "checking" ? `Checked ${clockTime(view.checkedAt)}` : undefined;
  const context = view.context !== null ? ` · context ${tokens(view.context)}` : "";
  const suffix = ifSwitch ? " if you switch" : "";
  const fitReasonId = `fit-reason-${encodeURIComponent(id)}`;
  let state: ReactNode;
  switch (view.kind) {
    case "checking":
      state = (
        <span tabIndex={view.text ? 0 : undefined} title={view.text || undefined}
          className={`${SCROLL_LINE} flex items-center gap-1.5 text-orange-300`}>
          <Spinner />{view.text || "checking fit…"}
        </span>
      );
      break;
    case "fits":
      state = <span title={title} className="text-cyan-300">{`✓ fits${context}${suffix}`}</span>;
      break;
    case "tight":
      state = <span title={title} className="text-cyan-300">{`◐ tight${context}${suffix}`}</span>;
      break;
    case "doesnt_fit":
      state = view.text ? (
        <>
          <button type="button" title={title} aria-label="Doesn't fit: show reason" aria-haspopup="dialog" aria-controls={fitReasonId}
            className="rounded border border-rose-400/40 px-2 text-rose-300 hover:bg-rose-400/10"
            onClick={(event) => {
              event.stopPropagation();
              const dialog = document.getElementById(fitReasonId);
              if (dialog instanceof HTMLDialogElement) dialog.showModal();
            }}>✕ doesn't fit</button>
          <dialog id={fitReasonId} aria-label="Why this doesn't fit" className={DIALOG} onClick={(event) => event.stopPropagation()}>
            <p className="font-semibold text-rose-300">Why this doesn't fit</p>
            <p className="my-3 whitespace-pre-wrap wrap-anywhere">{view.text}</p>
            <button type="button" className={MENU_BUTTON} onClick={(event) => event.currentTarget.closest("dialog")?.close()}>Close</button>
          </dialog>
        </>
      ) : <span title={title} className="text-rose-300">✕ doesn't fit</span>;
      break;
    case "not_measured":
      state = (
        <>
          <span title={title} className="text-zinc-300">○ not measured yet</span>
          <button type="button" onClick={act(() => onMeasure(id))} className={LINK_BUTTON}>Measure</button>
        </>
      );
      break;
    case "cant_check": {
      const warning = `Couldn't check: ${view.text}`;
      state = (
        <span tabIndex={0} title={[warning, title].filter(Boolean).join("\n")}
          className={`${SCROLL_LINE} text-orange-300`}>{warning}</span>
      );
      break;
    }
    case "setup": {
      const warning = `Setup problem: ${view.text}`;
      state = banner !== null && view.text === banner
        ? <span title={title} className="text-zinc-500">—</span>
        : (
          <>
            <span tabIndex={0} title={[warning, title].filter(Boolean).join("\n")}
              className={`${SCROLL_LINE} text-rose-300`}>{warning}</span>
            <button type="button" onClick={act(() => onRecheck(id))} disabled={view.pending} className={`${LINK_BUTTON} shrink-0`}>
              {view.pending ? "Checking again…" : "Check again"}
            </button>
          </>
        );
      break;
    }
    case "no_info":
      return null;
  }
  return <>{state}</>;
}

/** The two-click inline delete: the first click arms it, the second
 *  deletes. A model something `uses` takes a third click once those are named. `locked` while
 *  a download writes to the model or a paths operation runs. */
function DeleteControls(props: {
  retry?: ReactNode;
  pending: boolean;
  deleting: boolean;
  locked: boolean;
  checking: boolean;
  uses: string[];
  acknowledged: boolean;
  onDelete(): void;
  onCancel(): void;
}): JSX.Element {
  const { pending, deleting, locked, checking, uses, acknowledged, onDelete, onCancel } = props;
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
        <span role="alert" tabIndex={0} className="absolute right-0 top-full z-20 mt-1 w-64 max-w-[70vw] max-h-40 overflow-auto rounded border border-orange-500/40 bg-zinc-900 p-2 text-[11px] text-orange-400 shadow-lg wrap-anywhere">
          In use: {uses.join("; ")}. Deleting breaks {uses.length === 1 ? "it" : "them"}.
        </span>
      )}
      {pending && !locked && (
        <button type="button" onClick={act(onCancel)} className={MENU_BUTTON}>Cancel</button>
      )}
      {props.retry}
      <button
        type="button"
        onClick={act(onDelete)}
        disabled={deleting || locked}
        title={locked ? "Wait for the current model or path operation to finish" : undefined}
        className={`${ACTION_BUTTON} ${
          pending ? "bg-rose-500 hover:bg-rose-400 text-zinc-950 border-rose-500" : "bg-zinc-800 hover:bg-zinc-700 text-rose-400 border-zinc-700"
        }`}
      >
        {label}
      </button>
    </>
  );
}

/** Home's model list, pure: the setup banner, one row per model with its saved setups under it,
 *  the models still downloading or incomplete, and the models folder's total. */
export function ModelListView(props: ModelListViewProps): JSX.Element {
  const { rows, views, selected, runningRowId, switching, engine, badges, setupBanner: banner, incomplete, totalBytes,
    onSelect, onMeasure, onRecheck, onRecheckSetup, measuring = null, confirming = NO_DELETE, pathsBusy = false,
    bannerPending = rows.some((r) => views[r.id]?.kind === "setup" && views[r.id].pending), onSetDefault = () => {}, onEdit = () => {}, onDelete = () => {}, onCancelDelete = () => {} } = props;
  const format = engine === "mlx" ? "MLX" : "GGUF";
  const deleteLocked = (model: LocalModel) => model.downloading === true || pathsBusy || confirming.checking !== null;
  const deleteControls = (key: string, locked: boolean, retry?: ReactNode) => {
    return (
      <DeleteControls
        pending={confirming.armed === key}
        deleting={confirming.deleting === key}
        locked={locked}
        retry={retry}
        checking={confirming.checking === key}
        uses={confirming.armed === key ? confirming.uses : []}
        acknowledged={confirming.acknowledged}
        onDelete={() => onDelete(key)}
        onCancel={onCancelDelete}
      />
    );
  };
  return (
    <div className="space-y-2">
      {banner !== null && (
        <div role="alert" className="rounded-lg border border-rose-500/30 bg-rose-500/10 p-3 text-xs space-y-2">
          <p className="text-rose-300">{`Setup problem: ${banner}`}</p>
          <div className="flex flex-wrap gap-3">
            <button type="button" onClick={onRecheckSetup} disabled={bannerPending} className={LINK_BUTTON}>
              {bannerPending ? "Checking again…" : "Check again"}
            </button>
            <button type="button" onClick={() => useAppStore.getState().setPage("settings")} className={LINK_BUTTON}>Open Settings</button>
          </div>
        </div>
      )}

      {rows.length === 0 && incomplete.length === 0 && (
        <div className="rounded-lg border border-zinc-800 bg-zinc-800/40 p-6 text-center text-xs text-zinc-400">
          No models yet. Click + Download above to get started.
        </div>
      )}

      {rows.map((row) => {
        const view = views[row.id] ?? NO_INFO;
        const isSelected = selected === row.id;
        const running = runningRowId === row.id;
        // A setup on a missing or incomplete model file carries that file's reason too; neither is checked.
        const missing = row.model.incomplete ? row.model.incomplete : null;
        const armed = confirming.armed === row.id;
        const name = row.kind === "setup" ? row.preset?.name ?? "" : row.model.name;
        const retry = !running && missing === null && view.kind === "cant_check" ? (
          <button type="button" onClick={act(() => onRecheck(row.id))} disabled={view.pending}
            title={view.pending ? "Checking again…" : undefined}
            className={`${ACTION_BUTTON} border-sky-500/40 bg-sky-500/10 text-sky-400 hover:bg-sky-500/20`}>
            {view.pending ? (
              <>
                <span aria-hidden="true" className="inline-block size-3 animate-spin rounded-full border-2 border-current border-r-transparent align-middle motion-reduce:animate-none" />
                <span className="sr-only">Checking again…</span>
              </>
            ) : "Try again"}
          </button>
        ) : null;
        return (
          <div
            key={row.id}
            data-row-id={row.id}
            onClick={() => onSelect(row.id)}
            className={`${CARD} cursor-pointer ${
              isSelected ? "border-sky-500/50 bg-sky-500/5" : "border-zinc-800 bg-zinc-800/40 hover:bg-zinc-800/70"
            }`}
          >
            <div className="grid min-w-0 grid-rows-[1.25rem_1.25rem_minmax(0,1fr)] gap-y-0.5">
              <button type="button" onClick={act(() => onSelect(row.id))} aria-pressed={isSelected} title={name}
                className="max-w-full justify-self-start truncate text-left text-sm font-semibold hover:text-sky-300">
                {row.kind === "setup" && <span aria-hidden className="mr-1 text-zinc-600">└</span>}
                {name}
              </button>
              <div className="flex min-w-0 items-center gap-1.5 overflow-x-auto whitespace-nowrap">
                {row.kind === "setup" && badges[row.id] !== undefined && (
                  <span data-badge className="px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-300">{badges[row.id]}</span>
                )}
                {row.isDefault && (
                  <span className="px-1.5 rounded border border-sky-500/30 bg-sky-500/10 text-[10px] text-sky-400">Sign-in default</span>
                )}
                <span className={TAG}>{format}</span>
                {row.model.size_bytes > 0 && <span className="text-[11px] text-zinc-400 mono">{`${(row.model.size_bytes / GIB).toFixed(1)} GB`}</span>}
              </div>
              <div className="flex min-h-0 min-w-0 items-start gap-x-2 overflow-auto whitespace-nowrap text-xs">
                {missing !== null
                  ? <span tabIndex={0} title={missing} className={`${SCROLL_LINE} text-orange-400`}>{missing}</span>
                  : <RowStatus id={row.id} view={view} banner={banner} running={running}
                      ifSwitch={switching && !running} onMeasure={onMeasure} onRecheck={onRecheck} />}
              </div>
            </div>
            <div className="flex flex-col items-end justify-between">
              <div className="relative flex items-center gap-2">
                {((row.kind === "model" && missing === null) || retry) && (
                  <div className="relative grid auto-cols-fr grid-flow-col gap-2">
                    {deleteControls(row.id, row.kind === "model" ? deleteLocked(row.model) : pathsBusy, retry)}
                  </div>
                )}
                {row.kind === "setup" && (
                  <details open={(!retry && armed) || undefined} onClick={(e) => e.stopPropagation()} className="relative text-xs">
                    <summary aria-label="Setup actions" className="cursor-pointer list-none px-2 rounded text-zinc-400 hover:text-zinc-200">⋯</summary>
                    <div className="absolute right-0 top-full z-20 mt-1 grid w-max gap-2 rounded border border-zinc-700 bg-zinc-900 p-2 shadow-lg">
                      {!row.isDefault && (
                        <button type="button" onClick={act(() => onSetDefault(row.id))} disabled={pathsBusy} className={MENU_BUTTON}>
                          Set as sign-in default
                        </button>
                      )}
                      <button type="button" onClick={act(() => onEdit(row.id))} className={MENU_BUTTON}>Edit</button>
                      {!retry && deleteControls(row.id, pathsBusy)}
                    </div>
                  </details>
                )}
              </div>
              <RecheckSlot on={missing === null && !running && view.rechecking && view.kind !== "checking" && view.kind !== "no_info"} />
            </div>
            {measuring === row.id && view.kind === "not_measured" && missing === null && !running && (
              <dialog aria-label="Measure this model" className={DIALOG}
                ref={(dialog) => { if (dialog && !dialog.open) dialog.showModal(); }}
                onClick={(event) => event.stopPropagation()} onClose={() => onMeasure(row.id)}>
                <MeasurePanel text={view.text} />
                <button type="button" className={`${MENU_BUTTON} mt-3`} onClick={(event) => event.currentTarget.closest("dialog")?.close()}>Close</button>
              </dialog>
            )}
          </div>
        );
      })}

      {incomplete.map((m) => (
        <div key={m.path} data-incomplete={m.path} className={`${CARD} border-orange-500/20 bg-zinc-800/40`}>
          <div className="min-h-0 min-w-0 flex flex-col gap-1">
            <div className="flex items-center gap-2">
              <span title={m.name} className="text-sm font-semibold truncate">{m.name}</span>
              <span className="px-1.5 rounded border border-orange-500/30 bg-orange-500/10 text-[10px] uppercase tracking-wider text-orange-400">Incomplete</span>
            </div>
            <div tabIndex={0} className={`${SCROLL_LINE} text-[11px] text-orange-400/80`}>
              {m.downloading
                ? `${formatBytes(m.size_bytes)} so far · ${m.incomplete}. It can be loaded or deleted once the download has finished.`
                : `${formatBytes(m.size_bytes)} · ${m.incomplete}. Cannot be loaded until its download is finished: download it again to resume, or delete it.`}
            </div>
          </div>
          <div className="relative flex items-center self-start gap-2">{deleteControls(`model:${m.path}`, deleteLocked(m))}</div>
        </div>
      ))}

      <p className="text-[11px] text-zinc-500">
        {`${formatBytes(totalBytes)} total · in the configured models folder `}
        <button type="button" onClick={() => useAppStore.getState().setPage("settings")}
          className="text-sky-400 hover:text-sky-300 underline underline-offset-2">Change in Settings</button>
      </p>
    </div>
  );
}

/** How often the rows' views are computed again without a queue change, so a transient answer
 *  turns into Can't check on time. */
const VIEW_TICK_MS = 5000;

/** Home's model list with its state: the rows' views from the check queue, the setup banner from
 *  them and the top card's view, + Download with the download panel and its status, the row
 *  Measure panel, deletion with its confirmations, and a setup row's menu. `onChanged` means
 *  models or presets changed (a delete, a default change): Home reloads them. */
export function ModelList(props: {
  collapsed: boolean;
  onToggle(): void;
  rows: HomeRow[];
  queue: CheckQueue;
  checksLaunches: boolean;
  selected: string | null;
  badges: Record<string, string>;
  topView: RowView | null;
  runningRowId: string | null;
  switching: boolean;
  incomplete: LocalModel[];
  totalBytes: number;
  onSelect(id: string): void;
  onEdit(id: string): void;
  onChanged(): void;
}): JSX.Element {
  const { rows, queue, checksLaunches, selected, badges, topView, runningRowId, switching, incomplete, totalBytes, onSelect, onEdit, onChanged } = props;
  const toggleRef = useRef<HTMLButtonElement>(null);
  const engine = useAppStore((s) => s.platform?.engine) === "mlx" ? "mlx" : "llamacpp";
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const pathsRevision = useAppStore((s) => s.pathsRevision);

  // The queue's answers, read again on each of its changes and every few seconds.
  const [, setTick] = useState(0);
  useEffect(() => queue.subscribe(() => setTick((n) => n + 1)), [queue]);
  useEffect(() => {
    const id = setInterval(() => setTick((n) => n + 1), VIEW_TICK_MS);
    return () => clearInterval(id);
  }, []);

  const [showDownload, setShowDownload] = useState(false);
  const [measuring, setMeasuring] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirmingState] = useState<DeleteState>(NO_DELETE);
  // Read by the handlers, so a second click before React renders sees the first one's state.
  const confirmingRef = useRef(confirming);
  const setConfirming = (next: DeleteState) => {
    confirmingRef.current = next;
    setConfirmingState(next);
  };
  const usageRequest = useRef(0);

  useEffect(() => {
    usageRequest.current += 1;
    setConfirming(NO_DELETE);
    return () => { usageRequest.current += 1; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathsRevision, pathsBusy]);

  // Free Herd runs no row checks: rows show size and format only.
  const revision = queue.revision();
  const now = Date.now();
  const views: Record<string, RowView> = {};
  for (const row of rows) {
    views[row.id] = checksLaunches
      ? rowState(queue.answer(row.id), { checksLaunches, revision, now, pending: queue.pending(row.id) })
      : NO_INFO;
  }
  const banner = setupBanner(Object.values(views), topView, checksLaunches);
  const bannerPending = rows.some((r) => views[r.id].kind === "setup" && views[r.id].pending)
    || (topView?.kind === "setup" && queue.pending("top"));

  const recheckSetup = () => {
    for (const row of rows) if (views[row.id].kind === "setup") queue.recheck(row.id);
    if (topView?.kind === "setup") queue.recheck("top");
  };

  const handleDelete = async (key: string) => {
    const store = useAppStore.getState();
    if (store.pathsBusy) return;
    const state = confirmingRef.current;
    switch (deleteStep(state, key)) {
      case null:
        return;
      case "arm":
        setError(null);
        setConfirming({ ...NO_DELETE, armed: key });
        return;
      case "acknowledge":
        setConfirming({ ...state, acknowledged: true });
        return;
      case "check_usage": {
        // First click on a model: arm its confirmation, naming the setups that use it.
        const request = ++usageRequest.current;
        const revision = store.pathsRevision;
        setError(null);
        setConfirming({ ...NO_DELETE, checking: key });
        try {
          const uses = await api.modelUsage(key.slice("model:".length));
          if (request !== usageRequest.current || revision !== useAppStore.getState().pathsRevision || useAppStore.getState().pathsBusy) return;
          setConfirming({ ...NO_DELETE, armed: key, uses });
        } catch (e) {
          if (request === usageRequest.current) {
            setError(`Could not check what uses this model. ${errorText(e, "Try Delete again.")}`);
            setConfirming(NO_DELETE);
          }
        }
        return;
      }
      case "delete":
        await performDelete(key);
    }
  };

  const performDelete = async (key: string) => {
    setConfirming({ ...NO_DELETE, deleting: key });
    try {
      if (key.startsWith("setup:")) {
        await api.deletePreset(key.slice("setup:".length));
      } else {
        await api.deleteModel(key.slice("model:".length));
      }
      onChanged();
    } catch (e) {
      setError(key.startsWith("setup:")
        ? `Could not delete the setup. ${errorText(e, "Try Delete again.")}`
        : `Could not delete the model. ${errorText(e, "Try Delete again.")}`);
    } finally {
      if (confirmingRef.current.deleting === key) setConfirming(NO_DELETE);
    }
  };

  const handleSetDefault = async (rowId: string) => {
    if (useAppStore.getState().pathsBusy || !rowId.startsWith("setup:")) return;
    setError(null);
    try {
      await api.setDefaultPreset(rowId.slice("setup:".length));
      onChanged();
    } catch (e) {
      setError(`Could not set the sign-in default. ${errorText(e, "Try again.")}`);
    }
  };

  return (
    <section aria-label="Your models">
      <div className="flex items-center justify-between gap-3">
        <h2 className="text-sm font-semibold">
          <button ref={toggleRef} type="button" aria-expanded={!props.collapsed} aria-controls="home-models-content"
            onClick={props.onToggle} className="flex items-center gap-2 rounded py-1 hover:text-sky-300">
            <span aria-hidden="true" className="text-zinc-500">{props.collapsed ? "▸" : "▾"}</span>
            Your models
          </button>
        </h2>
        <button type="button" hidden={props.collapsed} onClick={() => setShowDownload((open) => !open)} aria-expanded={showDownload}
          className="px-3 py-1.5 text-xs bg-sky-500 hover:bg-sky-400 text-zinc-950 font-semibold rounded-lg">
          + Download
        </button>
      </div>
      <div id="home-models-content" hidden={props.collapsed} className="mt-3 space-y-3">
        {error && (
          <div role="alert" className="bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3">{error}</div>
        )}
        {showDownload && <DownloadPanel onClose={() => setShowDownload(false)} />}
        <DownloadStatus />
        <ModelListView
          rows={rows}
          views={views}
          selected={selected}
          runningRowId={runningRowId}
          switching={switching}
          engine={engine}
          badges={badges}
          setupBanner={banner}
          incomplete={incomplete}
          totalBytes={totalBytes}
          onSelect={(id) => { onSelect(id); toggleRef.current?.focus({ preventScroll: true }); }}
          onMeasure={(id) => setMeasuring((open) => (open === id ? null : id))}
          onRecheck={(id) => queue.recheck(id)}
          onRecheckSetup={recheckSetup}
          measuring={measuring}
          confirming={confirming}
          pathsBusy={pathsBusy}
          bannerPending={bannerPending}
          onSetDefault={handleSetDefault}
          onEdit={(id) => { onEdit(id); toggleRef.current?.focus({ preventScroll: true }); }}
          onDelete={handleDelete}
          onCancelDelete={() => setConfirming(NO_DELETE)}
        />
      </div>
    </section>
  );
}
