import { useEffect, useRef, useState, type JSX, type MouseEvent, type ReactNode } from "react";
import { api, type AutostartChoice, type AutostartQuestion, type DeletePlan, type LocalModel, type ModelUsage } from "../../api/tauri";
import { BindActions, bindText } from "../BindConfirmation";
import { DownloadStatus } from "../DownloadPanel";
import { ActionMenu, type MenuItem } from "../ui/ActionMenu";
import { FullText } from "../ui/FullText";
import { isBindConfirmation } from "../../lib/bindGuard";
import { firstChoice, keptChoice } from "../../lib/autostartQuestion";
import type { CheckQueue } from "../../lib/checkQueue";
import { conflictKind } from "../../lib/conflictKind";
import { errorText } from "../../lib/errorText";
import { filesSize, formatBytes } from "../../lib/format";
import { ownAutoStartPreset, type HomeRow } from "../../lib/homeModel";
import { isRefused } from "../../lib/launchPolicy";
import { rowState, type RowView } from "../../lib/rowState";
import { useAppStore } from "../../store/appStore";
import { MeasurePanel } from "./MeasurePanel";
import { RecheckSlot } from "./RecheckSlot";

/** Where a model or setup Delete stands. `armed` is the key whose Delete waits for its second
 *  click: a setup row's id, or `model:<path>` for a model (a row or an incomplete download).
 *  `plan` is what an armed model's delete removes, offers and keeps, what uses the model, and the
 *  review token the delete sends back. While its usage names anything the delete breaks, the
 *  confirmation names it and one more click (`acknowledged`, the panel's Continue…) comes before
 *  the delete; a server serving the model leaves only Cancel. `includeOptional` is whether the
 *  offered files go too (the confirmation's box, unticked at first). `note` says why the
 *  confirmation shows again: what it reviews changed, or earlier work kept the delete from running.
 *  `autostart` is what the backend asked back about a preset auto-start starts, and the choice made
 *  so far.
 *  `checking` is the model whose usage is being read, `deleting` the key being deleted. */
export interface DeleteState {
  armed: string | null;
  plan: DeletePlan | null;
  note: DeleteNote | null;
  includeOptional: boolean;
  acknowledged: boolean;
  autostart: AutostartDecision | null;
  checking: string | null;
  deleting: string | null;
}

/** Why a model's confirmation shows again: `changed`, the backend found the files or what uses the
 *  model changed since the review, and this is the new review; `busy`, earlier model or path work
 *  held the locks, so nothing was deleted and the same confirmation can be sent again. */
export type DeleteNote = "changed";

/** What auto-start does instead of a preset being deleted: the question, and the choice so far. */
export interface AutostartDecision {
  question: AutostartQuestion;
  choice: AutostartChoice | null;
}

export const NO_DELETE: DeleteState = { armed: null, plan: null, note: null, includeOptional: false, acknowledged: false, autostart: null, checking: null, deleting: null };

/** A delete's error line: earlier model or path work that still holds the paths (busy) is said as
 *  the backend says it, since nothing was changed and the same click works later; any other error
 *  follows `what` failed. */
function deleteError(e: unknown, what: string): string {
  return conflictKind(e) === "paths_busy"
    ? errorText(e, "ion is still finishing an earlier model or path change. Try again in a moment.")
    : `${what} ${errorText(e, "Try Delete again.")}`;
}

/** What a click on Delete for `key` does: arm a setup's confirmation, read what names a model
 *  first, acknowledge what names it, or delete; nothing while a check or delete runs, nor on a model
 *  a server serves. A row menu's Delete (`from` "menu") only asks: on a model something names, armed
 *  already, it does nothing, so only the server panel's buttons acknowledge the breaks and delete;
 *  nor does it on a preset whose auto-start question stands. */
export function deleteStep(state: DeleteState, key: string, from: "menu" | "panel" = "panel"): "arm" | "check_usage" | "acknowledge" | "delete" | null {
  if (state.checking !== null || state.deleting !== null) return null;
  const isModel = key.startsWith("model:");
  if (state.armed !== key) return isModel ? "check_usage" : "arm";
  const usage = isModel ? state.plan?.usage : undefined;
  if (usage && usage.serving.length > 0) return null;
  if (usage && breaks(usage) > 0) {
    if (from === "menu") return null;
    if (!state.acknowledged) return "acknowledge";
  }
  if (state.autostart !== null && (from === "menu" || state.autostart.choice === null)) return null;
  return "delete";
}

/** Why a control waits while a delete is checked or under way: the rows' Delete items, and + Download while a delete runs. */
export const DELETE_UNDER_WAY = "Wait for the delete under way to finish.";

/** Why no Delete can start now, or null when one can: a Delete during a models folder change, or
 *  while another delete is checked or under way, would do nothing. */
export function deleteWaitReason(pathsBusy: boolean, state: DeleteState): string | null {
  if (pathsBusy) return "Wait for the models folder change to finish.";
  return state.checking !== null || state.deleting !== null ? DELETE_UNDER_WAY : null;
}

/** Why no model can be deleted while a download runs: the backend refuses every model delete then. */
export const DOWNLOAD_UNDER_WAY = "Wait for the download under way to finish, or cancel it.";

/** How many references deleting a model with `usage` breaks: each preset that loads it, Settings'
 *  Extra arguments and auto-start. A server serving it is not one: it blocks the delete. */
export function breaks(usage: ModelUsage): number {
  return usage.presets.length + (usage.settings_extra_args ? 1 : 0) + (usage.autostart ? 1 : 0);
}

/** What uses a model, as the confirmation names it: the presets that load it, by name (the default
 *  one marked), the servers serving it, and the other references (Settings, auto-start). */
export interface ModelUses {
  presets: string[];
  serving?: string[];
  other: string[];
}

/** The confirmation's words for the typed `usage` of a model; nothing for a preset or an unread plan. */
export function modelUses(usage: ModelUsage | undefined): ModelUses {
  if (!usage) return { presets: [], serving: [], other: [] };
  return {
    presets: usage.presets.map((p) => `${p.name}${p.is_default ? " (the default)" : ""}`),
    serving: usage.serving.map((s) => (s.kind === "ion" ? "ion's server is running it" : `${s.name} (pid ${s.pid}) is serving it`)),
    other: [
      usage.settings_extra_args && "Settings' Extra arguments name it",
      usage.autostart && "auto-start loads it at sign-in",
    ].filter((use): use is string => use !== false),
  };
}

/** A delete the server panel confirms on its notice line: what it deletes, where it stands, and
 *  the buttons' actions. */
export interface DeleteConfirmation {
  key: string;
  kind: "model" | "preset" | "partial";
  name: string;
  /** The size of what the delete removes (the model's own until the plan is read), null for a preset
   *  and when it is not known; and the folder the model is in, null for a preset. */
  size: string | null;
  folder: string | null;
  uses: ModelUses;
  /** Why the confirmation shows again (`DeleteNote`); absent or null the first time. */
  note?: DeleteNote | null;
  /** What a model's delete removes, offers and keeps; absent for a preset and while it is read. */
  plan?: DeletePlan | null;
  /** Whether the offered files go too. */
  includeOptional?: boolean;
  /** Reading what uses it, waiting on the click, its breaks acknowledged, or deleting. */
  step: "checking" | "armed" | "acknowledged" | "deleting";
  /** The backend's question about auto-start, on a preset it starts. */
  autostart?: AutostartDecision | null;
  onAutostartChoice?(choice: AutostartChoice): void;
  /** The box that offers the files that came with the model. */
  onIncludeOptional?(include: boolean): void;
  /** Continue…: acknowledges what the delete breaks, on a model something names; it never deletes. */
  onAcknowledge(): void;
  /** The delete button: deletes one that breaks nothing, or one whose breaks are acknowledged. */
  onConfirmDelete(): void;
  onCancel(): void;
}

/** The size a row shows: 4.9 GB. */
function gb(bytes: number): string {
  return `${(bytes / GIB).toFixed(1)} GB`;
}

/** The folder `path` is in, as the path writes it. */
function folderOf(path: string): string {
  const at = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return at > 0 ? path.slice(0, at) : path.slice(0, at + 1) || path;
}

/** The delete `state` waits on, as the server panel names it; null when none waits. */
function deleteConfirmation(state: DeleteState, rows: HomeRow[], incomplete: LocalModel[]): Omit<DeleteConfirmation, "onAutostartChoice" | "onIncludeOptional" | "onAcknowledge" | "onConfirmDelete" | "onCancel"> | null {
  const key = state.deleting ?? state.checking ?? state.armed;
  if (key === null) return null;
  const step = state.deleting !== null ? "deleting" : state.checking !== null ? "checking" : state.acknowledged ? "acknowledged" : "armed";
  const uses = modelUses(state.plan?.usage);
  const row = rows.find((r) => r.id === key);
  if (row?.kind === "setup") return { key, kind: "preset", name: row.preset?.name ?? "", size: null, folder: null, uses, autostart: state.autostart, step };
  const { plan, includeOptional, note } = state;
  const size = (m: LocalModel) => (plan ? filesSize(plan.remove) : gb(m.size_bytes));
  if (row) return { key, kind: "model", name: row.model.name, size: size(row.model), folder: folderOf(row.model.path), uses, plan, includeOptional, note, step };
  const partial = incomplete.find((m) => `model:${m.path}` === key);
  return partial ? { key, kind: isInterruptedUpdate(partial) ? "model" : "partial", name: partial.name, size: size(partial), folder: folderOf(partial.path), uses, plan, includeOptional, note, step } : null;
}

/** The items of a row's ⋯ menu, which a right-click on the row also opens. Check fit again is there
 *  only when the row has a check result to repeat, disabled with `retryTitle` while it cannot run. */
export function rowMenuItems(row: HomeRow, view: RowView, ctx: {
  running: boolean;
  downloading: boolean;
  retryTitle?: string;
  /** Why the model file cannot be loaded (it is missing or incomplete): it is not deleted either. */
  missing?: string | null;
  /** Why no Delete can start now (`deleteWaitReason`). */
  deleteWait?: string | null;
  /** A model row whose own auto-start preset (`autoStartName`) is already the default. */
  autoStartDefault?: boolean;
  /** A download runs: no model can be deleted until it ends. */
  downloadActive?: boolean;
  onDelete(): void;
  onRename(): void;
  onSetDefault(): void;
  onRecheck(): void;
  onShowInFolder(): void;
}): MenuItem[] {
  const again: MenuItem[] = view.kind === "no_info" || view.kind === "checking" ? []
    : [{ id: "recheck", label: "Check fit again", disabledReason: ctx.retryTitle, onSelect: ctx.onRecheck }];
  const asDefault: MenuItem = {
    id: "default", label: "Set as auto-start default", onSelect: ctx.onSetDefault,
    disabledReason: (row.kind === "setup" ? row.isDefault : ctx.autoStartDefault) ? "This preset is the auto-start default." : undefined,
  };
  const wait = ctx.deleteWait ?? undefined;
  if (row.kind === "setup") {
    return [
      { id: "rename", label: "Rename", onSelect: ctx.onRename },
      { id: "delete", label: "Delete preset", danger: true, disabledReason: wait, onSelect: ctx.onDelete },
      asDefault,
      ...again,
    ];
  }
  const deleteBlocked = ctx.running ? "This model is running." : ctx.downloading ? "A download is writing this model."
    : ctx.downloadActive ? DOWNLOAD_UNDER_WAY : ctx.missing ?? wait;
  return [
    { id: "delete", label: "Delete model…", danger: true, disabledReason: deleteBlocked, onSelect: ctx.onDelete },
    { id: "folder", label: "Show in folder", onSelect: ctx.onShowInFolder },
    asDefault,
    ...again,
  ];
}

/** The files of an installed model, its update cut off halfway, not of a download: the backend
 *  says "update interrupted" (`mlx_entries`). */
function isInterruptedUpdate(model: LocalModel): boolean {
  return model.incomplete?.startsWith("update interrupted") ?? false;
}

/** The ⋯ menu of an incomplete download; `deleteWait` is why no Delete can start now, and
 *  `downloadActive` that a download runs, which no model delete waits out. */
export function partialMenuItems(model: LocalModel, onDelete: () => void, deleteWait: string | null = null, downloadActive = false): MenuItem[] {
  return [{
    id: "delete", label: isInterruptedUpdate(model) ? "Delete model…" : "Delete partial download", danger: true, onSelect: onDelete,
    disabledReason: model.downloading ? "A download is writing this model." : downloadActive ? DOWNLOAD_UNDER_WAY : deleteWait ?? undefined,
  }];
}

/** The row (its id, or `model:<path>` for an incomplete download) whose menu a right-click opened, and where. */
export interface MenuAt {
  id: string;
  x: number;
  y: number;
}

/** The preset row whose name is being edited: the name being written while `pending`, and the
 *  network access it waits on (`confirm`) when its preset listens beyond this computer. */
export interface Renaming {
  id: string;
  name: string;
  confirm: { host: string; port: number } | null;
  pending: boolean;
}

/** The setup problem the list shows once above its rows. With a provider: the text shared by
 *  every setup problem among the rows and the top card, null when they differ or there is none.
 *  In free ion, where rows run no checks: the top card's. */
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
  /** A recheck the banner's Check again asked for is pending; by default, any setup row's. */
  bannerPending?: boolean;
  /** The preset row whose edits in the server panel are not saved: it gets a dot. */
  unsaved?: string | null;
  /** Why no Delete can start now (`deleteWaitReason`): every delete item is disabled with it. */
  deleteWait?: string | null;
  /** A download runs: every model's Delete waits for it, which the backend would refuse. */
  downloadActive?: boolean;
  /** Delete from a row's menu (its id) or an incomplete download's (`model:<path>`): the server
   *  panel confirms it. */
  onDelete?(id: string): void;
  onRename?(id: string): void;
  onSetDefault?(id: string): void;
  onShowInFolder?(path: string): void;
  menuAt?: MenuAt | null;
  onMenu?(at: MenuAt | null): void;
  renaming?: Renaming | null;
  /** The name typed for the row `id`, or null when the name field is left without one. */
  onRenamed?(id: string, name: string | null): void;
  /** The network access a rename waits on is confirmed, or declined. */
  onRenameConfirmed?(confirmed: boolean): void;
}

const LINK_BUTTON = "text-xs text-sky-400 hover:text-sky-300 disabled:opacity-50";
const MENU_BUTTON = "px-2 py-1 text-xs bg-zinc-800 hover:bg-zinc-700 disabled:opacity-50 text-zinc-300 rounded border border-zinc-700";
const CHIP = "shrink-0 whitespace-nowrap px-1.5 rounded border text-[10px]";
/** Every row and incomplete download is one line, of one height. */
const ROW = "group flex h-7 w-full min-w-0 shrink-0 items-center gap-2 rounded px-2 text-xs @max-md/list:gap-1.5";
/** A row's dialog: its content is held to a few lines, so it never needs to scroll. */
const DIALOG = "m-auto w-96 max-w-[90vw] rounded-lg border border-zinc-700 bg-zinc-900 p-4 text-xs text-zinc-200 shadow-lg backdrop:bg-black/60";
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

/** Opens a row's dialog on its Close: a cut text, the first thing in it that takes focus, would
 *  otherwise open its whole text over the dialog as it opens. */
function openDialog(dialog: HTMLDialogElement): void {
  dialog.showModal();
  dialog.querySelector<HTMLButtonElement>("button[data-dialog-close]")?.focus();
}

function Spinner() {
  return <span aria-hidden className="w-2 h-2 shrink-0 rounded-full bg-orange-400 animate-pulse" />;
}

/** A status on a row's one line, cut short when the row is narrow: the whole text, with the time
 *  it was checked, shows on focus or hover. A status that is a warning is always a tab stop; the
 *  others only while they are cut short. */
function Cut({ text, title, className, stop = "cut" }: { text: string; title?: string; className: string; stop?: "always" | "cut" }): JSX.Element {
  return <FullText stop={stop} text={[text, title].filter(Boolean).join("\n")} className={className}>{text}</FullText>;
}

/** How far a row's status gives way to the row's name: a button, and a status that is never cut
 *  short, keep their width, so nothing after them lies over them; Measure keeps some of its text, and
 *  any other status its first word or so ("✓ fits"). */
function statusWidth(view: RowView, running: boolean): string {
  if (running || (view.kind === "checking" && !view.text) || (view.kind === "doesnt_fit" && view.text)) return "shrink-0";
  return view.kind === "not_measured" ? "min-w-28" : "min-w-9";
}

/** A row's check state on its one line, with its optional Measure action. */
function RowStatus(props: {
  id: string;
  view: RowView;
  banner: string | null;
  running: boolean;
  ifSwitch: boolean;
  onMeasure(id: string): void;
}): JSX.Element | null {
  const { id, view, banner, running, ifSwitch, onMeasure } = props;
  if (running) return <span className="text-cyan-300">● running</span>;
  const title = view.checkedAt !== null && view.kind !== "checking" ? `Checked ${clockTime(view.checkedAt)}` : undefined;
  const context = view.context !== null ? ` · context ${tokens(view.context)}` : "";
  const suffix = ifSwitch ? " if you switch" : "";
  const fitReasonId = `fit-reason-${encodeURIComponent(id)}`;
  let state: ReactNode;
  switch (view.kind) {
    case "checking":
      state = (
        <span className="flex min-w-0 items-center gap-1.5 text-orange-300">
          <Spinner />{view.text ? <FullText text={view.text} /> : "checking fit…"}
        </span>
      );
      break;
    case "fits":
      state = <Cut text={`✓ fits${context}${suffix}`} title={title} className="text-cyan-300" />;
      break;
    case "tight":
      state = <Cut text={`◐ tight${context}${suffix}`} title={title} className="text-cyan-300" />;
      break;
    case "doesnt_fit":
      state = view.text ? (
        <>
          <button type="button" title={title} aria-label="Doesn't fit: show reason" aria-haspopup="dialog" aria-controls={fitReasonId}
            className="shrink-0 rounded border border-rose-400/40 px-2 text-rose-300 hover:bg-rose-400/10"
            onClick={(event) => {
              event.stopPropagation();
              const dialog = document.getElementById(fitReasonId);
              if (dialog instanceof HTMLDialogElement) openDialog(dialog);
            }}>✕ doesn't fit</button>
          <dialog id={fitReasonId} aria-label="Why this doesn't fit" className={DIALOG} onClick={(event) => event.stopPropagation()}>
            <p className="font-semibold text-rose-300">Why this doesn't fit</p>
            <div className="my-3"><FullText lines={4} className="whitespace-pre-wrap wrap-anywhere" text={view.text} /></div>
            <button type="button" data-dialog-close className={MENU_BUTTON} onClick={(event) => event.currentTarget.closest("dialog")?.close()}>Close</button>
          </dialog>
        </>
      ) : <Cut text="✕ doesn't fit" title={title} className="text-rose-300" />;
      break;
    case "not_measured":
      state = (
        <>
          <Cut text="○ not measured yet" title={title} className="text-zinc-300" />
          <button type="button" onClick={act(() => onMeasure(id))} className={`${LINK_BUTTON} shrink-0`}>Measure</button>
        </>
      );
      break;
    case "cant_check": {
      const warning = `Couldn't check: ${view.text}`;
      state = <Cut text={warning} title={title} className="text-orange-300" stop="always" />;
      break;
    }
    case "setup": {
      const warning = `Setup problem: ${view.text}`;
      state = banner !== null && view.text === banner
        ? <span title={title} className="text-zinc-500">—</span>
        : <Cut text={warning} title={title} className="text-rose-300" stop="always" />;
      break;
    }
    case "no_info":
      return null;
  }
  return <>{state}</>;
}

/** A row's ⋯ menu: shown while the row is selected, hovered or focused, or its menu is open. A
 *  click in it never selects the row. */
function RowMenu({ items, label, shown, open, onClose }: {
  items: MenuItem[];
  label: string;
  shown: boolean;
  open: { x: number; y: number } | null;
  onClose(): void;
}): JSX.Element {
  return (
    <span onClick={(event) => event.stopPropagation()}
      className={`shrink-0 ${shown || open ? "" : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 [&:has([aria-expanded=true])]:opacity-100"}`}>
      <ActionMenu items={items} label={label} open={open} onClose={onClose} />
    </span>
  );
}

/** Home's model list, pure: the setup banner, one line per model with its saved setups under it,
 *  the models still downloading or incomplete, and the models folder's total. The rows are the list
 *  body, the one part that scrolls; the banner and the total stay put. */
export function ModelListView(props: ModelListViewProps): JSX.Element {
  const { rows, views, selected, runningRowId, switching, badges, setupBanner: banner, incomplete, totalBytes,
    onSelect, onMeasure, onRecheck, onRecheckSetup, measuring = null,
    bannerPending = rows.some((r) => views[r.id]?.kind === "setup" && views[r.id].pending), unsaved = null, deleteWait = null, downloadActive = false,
    onDelete = () => {}, onRename = () => {}, onSetDefault = () => {}, onShowInFolder = () => {}, menuAt = null, onMenu = () => {},
    renaming = null, onRenamed = () => {}, onRenameConfirmed = () => {} } = props;
  /** A right-click on the row `id` opens its menu where it was clicked. */
  const menuHere = (id: string) => (event: MouseEvent) => {
    event.preventDefault();
    onMenu({ id, x: event.clientX, y: event.clientY });
  };
  const openAt = (id: string) => (menuAt?.id === id ? { x: menuAt.x, y: menuAt.y } : null);
  // The model file the running row serves: a model is running whether its own row or a preset on it runs.
  const runningPath = rows.find((r) => r.id === runningRowId)?.model.path ?? null;
  // The presets the setup rows hold; presets of one name on one model keep the store's order, as ownAutoStartPreset needs.
  const presets = rows.flatMap((r) => (r.kind === "setup" && r.preset ? [r.preset] : []));
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      {banner !== null && (
        <div role="alert" className="shrink-0 rounded-lg border border-rose-500/30 bg-rose-500/10 p-3 text-xs space-y-2">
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
        <div className="shrink-0 rounded-lg border border-zinc-800 bg-zinc-800/40 p-6 text-center text-xs text-zinc-400">
          No models yet. Click + Download above to get started.
        </div>
      )}

      <div data-list-body className="@container/list min-h-0 flex-1 space-y-px overflow-y-scroll scroll-shown">
        {rows.map((row) => {
          const view = views[row.id] ?? NO_INFO;
          const isSelected = selected === row.id;
          const running = runningRowId === row.id;
          // A setup on a missing or incomplete model file carries that file's reason too; neither is checked.
          const missing = row.model.incomplete ? row.model.incomplete : null;
          const name = row.kind === "setup" ? row.preset?.name ?? "" : row.model.name;
          let retryTitle: string | undefined;
          if (missing !== null) retryTitle = missing;
          else if (running) retryTitle = "This model is running.";
          else if (view.pending || view.kind === "checking" || view.rechecking) retryTitle = "A fit check is in progress.";
          else if (view.kind === "no_info") retryTitle = "Fit checks are unavailable.";
          // The model's own auto-start preset is the default already: as Set as auto-start default would find it.
          const own = row.kind === "model" ? ownAutoStartPreset(presets, row.model.path) : undefined;
          const autoStartDefault = own !== undefined && rows.some((r) => r.kind === "setup" && r.isDefault && r.preset?.id === own.id);
          const items = rowMenuItems(row, view, {
            running: running || row.model.path === runningPath, downloading: row.model.downloading === true, retryTitle, missing, deleteWait, autoStartDefault, downloadActive,
            onDelete: () => onDelete(row.id), onRename: () => onRename(row.id), onSetDefault: () => onSetDefault(row.id),
            onRecheck: () => onRecheck(row.id), onShowInFolder: () => onShowInFolder(row.model.path),
          });
          const rechecking = missing === null && !running && view.rechecking && view.kind !== "checking" && view.kind !== "no_info";
          const editing = renaming?.id === row.id ? renaming : null;
          const rowClass = `${ROW} cursor-pointer ${isSelected ? "bg-sky-500/10" : "hover:bg-zinc-800/70"}`;
          if (editing?.confirm) {
            // A rename of a preset that listens beyond this computer waits on that network access.
            return (
              <div key={row.id} data-row-id={row.id} onClick={(event) => event.stopPropagation()} className={rowClass}>
                <FullText text={bindText("save", editing.confirm.host, editing.confirm.port)} className="flex-1 text-orange-200" />
                <BindActions action="save" busy={editing.pending} onConfirm={() => onRenameConfirmed(true)} onCancel={() => onRenameConfirmed(false)} />
              </div>
            );
          }
          // In a narrow list the name being written takes the place of the row's chip and status until it is done.
          return (
            <div key={row.id} data-row-id={row.id} onClick={() => onSelect(row.id)} onContextMenu={menuHere(row.id)} className={rowClass}>
              {editing ? (
                <input type="text" aria-label={`New name for ${name}`} defaultValue={editing.name || name} autoFocus disabled={editing.pending}
                  onClick={(event) => event.stopPropagation()}
                  onBlur={() => onRenamed(row.id, null)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") onRenamed(row.id, event.currentTarget.value);
                    else if (event.key === "Escape") onRenamed(row.id, null);
                  }}
                  className={`h-6 min-w-0 flex-1 rounded border border-sky-500/50 bg-zinc-900 px-1.5 text-xs text-zinc-100 disabled:opacity-50 ${row.kind === "setup" ? "ml-4" : ""}`} />
              ) : (
                <button type="button" onClick={act(() => onSelect(row.id))} aria-pressed={isSelected} title={name}
                  className={`min-w-0 truncate text-left hover:text-sky-300 ${row.kind === "setup" ? "pl-4 text-zinc-200" : "font-semibold text-zinc-100"}`}>
                  {name}
                </button>
              )}
              {unsaved === row.id && <span role="img" aria-label="Unsaved changes" title="Unsaved changes" className="shrink-0 text-orange-400">●</span>}
              {row.kind === "setup" && badges[row.id] !== undefined && (
                <span data-badge title={badges[row.id]} className="min-w-0 max-w-[30%] truncate px-1.5 rounded border border-zinc-700 text-[10px] text-zinc-300">{badges[row.id]}</span>
              )}
              {row.isDefault && (
                <span title="Auto-start default" className={`${CHIP} ${editing ? "@max-xl/list:hidden" : ""} relative border-sky-500/30 bg-sky-500/10 text-sky-400`}>
                  <span className="@max-md/list:sr-only">Auto-start default</span>
                  <span aria-hidden className="hidden @max-md/list:inline">Default</span>
                </span>
              )}
              {row.kind === "model" && row.model.size_bytes > 0 && <span className="shrink-0 whitespace-nowrap text-[11px] text-zinc-400 mono">{gb(row.model.size_bytes)}</span>}
              <span className={`ml-auto flex items-center gap-1.5 whitespace-nowrap ${editing ? "@max-xl/list:hidden" : ""} ${missing === null ? statusWidth(view, running) : "min-w-0"}`}>
                {missing !== null
                  ? <FullText text={missing} className="text-orange-400" />
                  : <RowStatus id={row.id} view={view} banner={banner} running={running}
                      ifSwitch={switching && !running} onMeasure={onMeasure} />}
              </span>
              <span title={rechecking ? "Checking fit again" : undefined} className="inline-flex shrink-0"><RecheckSlot on={rechecking} /></span>
              <RowMenu items={items} label={`Actions for ${name}`} shown={isSelected} open={openAt(row.id)} onClose={() => onMenu(null)} />
              {measuring === row.id && view.kind === "not_measured" && missing === null && !running && (
                <dialog aria-label="Measure this model" className={DIALOG}
                  ref={(dialog) => { if (dialog && !dialog.open) openDialog(dialog); }}
                  onClick={(event) => event.stopPropagation()} onClose={() => onMeasure(row.id)}>
                  <MeasurePanel text={view.text} />
                  <button type="button" data-dialog-close className={`${MENU_BUTTON} mt-3`} onClick={(event) => event.currentTarget.closest("dialog")?.close()}>Close</button>
                </dialog>
              )}
            </div>
          );
        })}

        {incomplete.map((m) => {
          const key = `model:${m.path}`;
          return (
            <div key={m.path} data-incomplete={m.path} onContextMenu={menuHere(key)} className={ROW}>
              <span title={m.name} className="min-w-0 truncate font-semibold text-zinc-200">{m.name}</span>
              <span className={`${CHIP} border-orange-500/30 bg-orange-500/10 uppercase tracking-wider text-orange-400`}>Incomplete</span>
              <FullText className="flex-1 text-[11px] text-orange-400/80" text={m.downloading
                ? `${formatBytes(m.size_bytes)} so far · ${m.incomplete}. It can be deleted once the download has ended.`
                : `${formatBytes(m.size_bytes)} · ${m.incomplete}. Download it again to finish, or delete it.`} />
              <RowMenu items={partialMenuItems(m, () => onDelete(key), deleteWait, downloadActive)} label={`Actions for ${m.name}`} shown={false} open={openAt(key)} onClose={() => onMenu(null)} />
            </div>
          );
        })}
      </div>

      <p className="shrink-0 text-[11px] text-zinc-500">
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
 *  them and the top card's view, + Download (the form opens in the server panel) with the
 *  download's status pinned above the list body, the row Measure panel, the rows' menus, deletion
 *  with its confirmations (which the server panel shows), rename and Show in folder. `onChanged`
 *  means models or presets changed (a delete, a rename): Home reloads them. */
export function ModelList(props: {
  rows: HomeRow[];
  queue: CheckQueue;
  checksLaunches: boolean;
  selected: string | null;
  /** The preset row whose edits in the server panel are not saved. */
  unsaved?: string | null;
  badges: Record<string, string>;
  topView: RowView | null;
  runningRowId: string | null;
  switching: boolean;
  incomplete: LocalModel[];
  totalBytes: number;
  /** The row the server panel shows: a delete waiting on another row is cancelled. */
  shownRow?: string | null;
  onSelect(id: string): void;
  /** Set as auto-start default from a row's menu: Home selects the row and the panel sets it. */
  onSetDefault?(id: string): void;
  /** The delete the server panel confirms, whenever it changes; null once none waits. */
  onDeletion?(deletion: DeleteConfirmation | null): void;
  onChanged(): void;
  /** + Download: Home opens the download form in the server panel. */
  onDownload?(): void;
  /** The download form is open in the server panel. */
  downloadOpen?: boolean;
  /** Why + Download waits (the server panel asks something first, or a delete is under way), or
   *  null when it can be used. While it waits it stays focusable, marked aria-disabled, and ignores
   *  activation, so its reason is read. */
  downloadWait?: string | null;
}): JSX.Element {
  const { rows, queue, checksLaunches, selected, badges, topView, runningRowId, switching, incomplete, totalBytes, shownRow, onSelect, onChanged } = props;
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const downloadWait = props.downloadWait ?? null;
  const downloadActive = useAppStore((s) => s.download?.status === "downloading");

  // The queue's answers, read again on each of its changes and every few seconds.
  const [, setTick] = useState(0);
  useEffect(() => queue.subscribe(() => setTick((n) => n + 1)), [queue]);
  useEffect(() => {
    const id = setInterval(() => setTick((n) => n + 1), VIEW_TICK_MS);
    return () => clearInterval(id);
  }, []);

  const [measuring, setMeasuring] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [menuAt, setMenuAt] = useState<MenuAt | null>(null);
  const [renaming, setRenamingState] = useState<Renaming | null>(null);
  const renamingRef = useRef(renaming);
  const setRenaming = (next: Renaming | null) => {
    renamingRef.current = next;
    setRenamingState(next);
  };
  const [confirming, setConfirmingState] = useState<DeleteState>(NO_DELETE);
  // Read by the handlers, so a second click before React renders sees the first one's state.
  const confirmingRef = useRef(confirming);
  const setConfirming = (next: DeleteState) => {
    confirmingRef.current = next;
    setConfirmingState(next);
  };
  const shownRowRef = useRef(shownRow);
  shownRowRef.current = shownRow;
  const usageRequest = useRef(0);
  const cancelDelete = () => {
    usageRequest.current += 1;
    setConfirming(NO_DELETE);
  };

  useEffect(() => {
    cancelDelete();
    return () => { usageRequest.current += 1; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pathsRevision, pathsBusy]);

  // A delete waiting on a row the server panel no longer shows is dropped, as when a click on
  // another row moved the panel, or a Delete's selection waits on the panel's unsaved changes.
  useEffect(() => {
    if (shownRow === undefined) return;
    const key = confirming.armed ?? confirming.checking;
    if (key !== null && key !== shownRow && rows.some((r) => r.id === key)) cancelDelete();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [confirming, shownRow]);

  // Free ion runs no row checks: rows show size only.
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

  /** A row menu's Delete: it asks, and deletes on a repeat only what nothing names. */
  const handleDelete = async (key: string) => {
    const store = useAppStore.getState();
    if (store.pathsBusy) return;
    const state = confirmingRef.current;
    switch (deleteStep(state, key, "menu")) {
      case null:
      case "acknowledge":
        return;
      case "arm":
        setError(null);
        setConfirming({ ...NO_DELETE, armed: key });
        return;
      case "check_usage":
        // First click on a model: arm its confirmation, naming what uses it and the files the
        // delete removes, offers and keeps.
        setError(null);
        await reviewDelete(key, null);
        return;
      case "delete":
        await performDelete(key);
    }
  };

  /** Reads what deleting the model at `key` removes, offers, keeps and breaks, and arms its
   *  confirmation with it; `note` says why it shows again. */
  const reviewDelete = async (key: string, note: DeleteNote | null) => {
    const request = ++usageRequest.current;
    const revision = useAppStore.getState().pathsRevision;
    setConfirming({ ...NO_DELETE, checking: key });
    try {
      const plan = await api.deletePlan(key.slice("model:".length));
      if (request !== usageRequest.current || revision !== useAppStore.getState().pathsRevision || useAppStore.getState().pathsBusy) return;
      setConfirming({ ...NO_DELETE, armed: key, plan, note });
    } catch (e) {
      if (request === usageRequest.current) {
        setError(deleteError(e, "Could not prepare the delete."));
        setConfirming(NO_DELETE);
      }
    }
  };

  const performDelete = async (key: string) => {
    // The review the user confirmed: the backend refuses it when the files or what uses the model
    // changed since.
    const reviewed = confirmingRef.current;
    const { plan, includeOptional, autostart } = reviewed;
    setError(null);
    setConfirming({ ...NO_DELETE, deleting: key });
    try {
      if (key.startsWith("setup:")) {
        const outcome = await api.deletePreset(key.slice("setup:".length),
          autostart?.choice ? { ...autostart.choice, review: autostart.question.review } : undefined);
        if (outcome.status === "confirm_autostart") {
          // Nothing was deleted. The panel asks what auto-start does instead, while it still shows the row.
          const shown = shownRowRef.current;
          if (confirmingRef.current.deleting === key && (shown === undefined || shown === key)) {
            setConfirming({ ...NO_DELETE, armed: key, autostart: { question: outcome, choice: firstChoice(outcome) } });
          } else {
            const name = rows.find((r) => r.id === key)?.preset?.name ?? "The preset";
            const why = outcome.autostart === "bound" ? "auto-start starts it" : outcome.autostart === "unknown" ? "ion cannot tell whether auto-start starts it" : "auto-start changed";
            setError(`${name} was not deleted: ${why}. Choose Delete preset on it again to ${outcome.autostart === "bound" ? "decide what auto-start does instead" : "delete it"}.`);
          }
          return;
        }
      } else {
        await api.deleteModel(key.slice("model:".length), plan?.id ?? "", plan?.review ?? "", includeOptional);
      }
      onChanged();
    } catch (e) {
      const kind = conflictKind(e);
      if (kind === "review_changed" && key.startsWith("model:") && confirmingRef.current.deleting === key) {
        // Nothing was deleted: show the review again with what changed, from the first step.
        await reviewDelete(key, "changed");
        return;
      }
      setError(deleteError(e, key.startsWith("setup:") ? "Could not delete the setup." : "Could not delete the model."));
      // Busy deleted nothing: the confirmation stays armed as the user left it, for the same click later.
      if (kind === "paths_busy" && confirmingRef.current.deleting === key) setConfirming(reviewed);
    } finally {
      if (confirmingRef.current.deleting === key) setConfirming(NO_DELETE);
    }
  };

  /** The server panel's buttons, each doing only its own step on the delete waiting now: Continue…
   *  acknowledges and never deletes; the delete button deletes only once nothing is left to
   *  acknowledge. A click meant for the other button (a double-click, a held key) does nothing. */
  const acknowledgeDelete = (key: string) => {
    const state = confirmingRef.current;
    if (!useAppStore.getState().pathsBusy && deleteStep(state, key) === "acknowledge") setConfirming({ ...state, acknowledged: true });
  };
  const confirmDelete = async (key: string) => {
    if (!useAppStore.getState().pathsBusy && deleteStep(confirmingRef.current, key) === "delete") await performDelete(key);
  };
  /** The confirmation's box: whether the files that came with the model go too. */
  const includeOptional = (key: string, include: boolean) => {
    const state = confirmingRef.current;
    if (state.armed === key && state.checking === null && state.deleting === null) setConfirming({ ...state, includeOptional: include });
  };

  /** Reads the question about auto-start again, as its answer can have changed on another page. */
  const refreshQuestion = async () => {
    const { armed: key, autostart } = confirmingRef.current;
    if (key === null || autostart === null) return;
    const standing = () => confirmingRef.current.armed === key && confirmingRef.current.autostart?.question === autostart.question;
    try {
      const outcome = await api.deletePreset(key.slice("setup:".length), { choice: "ask", review: autostart.question.review });
      if (!standing()) return;
      if (outcome.status === "deleted") {
        // The preset is gone already.
        setConfirming(NO_DELETE);
        onChanged();
      } else if (outcome.review !== autostart.question.review) {
        setConfirming({ ...confirmingRef.current, autostart: { question: outcome, choice: keptChoice(outcome, confirmingRef.current.autostart?.choice ?? null) } });
      }
    } catch (e) {
      if (standing()) setError(`Could not read auto-start again. ${errorText(e, "Cancel, then try Delete again.")}`);
    }
  };
  const page = useAppStore((s) => s.page);
  const pageShown = useRef(page);
  useEffect(() => {
    if (page === "home" && pageShown.current !== "home") void refreshQuestion();
    pageShown.current = page;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [page]);

  const chooseAutostart = (key: string, choice: AutostartChoice) => {
    const state = confirmingRef.current;
    if (state.armed === key && state.autostart !== null) setConfirming({ ...state, autostart: { ...state.autostart, choice } });
  };

  /** Delete from a row's menu: the row is selected first, as the server panel confirms it. */
  const requestDelete = (key: string) => {
    if (rows.some((r) => r.id === key)) onSelect(key);
    void handleDelete(key);
  };

  // The server panel's buttons act on the delete this list holds now.
  const actions = useRef({ acknowledge: acknowledgeDelete, remove: confirmDelete, cancel: cancelDelete, include: includeOptional, autostart: chooseAutostart });
  actions.current = { acknowledge: acknowledgeDelete, remove: confirmDelete, cancel: cancelDelete, include: includeOptional, autostart: chooseAutostart };
  const onDeletion = useRef(props.onDeletion);
  onDeletion.current = props.onDeletion;
  const deletion = deleteConfirmation(confirming, rows, incomplete);
  const deletionKey = deletion ? JSON.stringify(deletion) : "";
  useEffect(() => {
    onDeletion.current?.(deletion && {
      ...deletion,
      onAutostartChoice: (choice) => actions.current.autostart(deletion.key, choice),
      onIncludeOptional: (include) => actions.current.include(deletion.key, include),
      onAcknowledge: () => actions.current.acknowledge(deletion.key),
      onConfirmDelete: () => void actions.current.remove(deletion.key),
      onCancel: () => actions.current.cancel(),
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [deletionKey]);
  useEffect(() => () => onDeletion.current?.(null), []);

  /** Writes the preset of the row `id` under `name`: its saved configuration, not the panel's edits. */
  const rename = async (id: string, name: string, confirmed: boolean) => {
    const row = rows.find((r) => r.id === id);
    const preset = row?.preset;
    if (!row || !preset || !name || (name === preset.name && !confirmed)) {
      setRenaming(null);
      return;
    }
    setRenaming({ id, name, confirm: null, pending: true });
    const config = row.config;
    try {
      const outcome = await api.updatePreset(preset.id, name, config.model_path, config.host, config.port, config, confirmed);
      if (isBindConfirmation(outcome)) {
        setRenaming({ id, name, confirm: { host: config.host, port: config.port }, pending: false });
        return;
      }
      setRenaming(null);
      if (isRefused(outcome)) setError(`Could not rename ${preset.name}: ${outcome.decision.headline}`);
      else onChanged();
    } catch (e) {
      setRenaming(null);
      setError(`Could not rename ${preset.name}. ${errorText(e, "Try again.")}`);
    }
  };

  const showInFolder = async (path: string) => {
    setError(null);
    try {
      await api.openModelFolder(path);
    } catch (e) {
      setError(`Could not open the folder. ${errorText(e, "Open it in your file manager yourself.")}`);
    }
  };

  return (
    <section aria-label="Your models" className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex shrink-0 items-center justify-between gap-3">
        <h2 className="text-sm font-semibold">Your models</h2>
        <button type="button" onClick={() => { if (downloadWait === null) props.onDownload?.(); }} aria-pressed={props.downloadOpen === true}
          aria-disabled={downloadWait !== null || undefined} title={downloadWait ?? undefined} aria-describedby={downloadWait !== null ? "download-wait" : undefined}
          className="px-3 py-1.5 text-xs bg-sky-500 hover:bg-sky-400 aria-disabled:opacity-50 aria-disabled:cursor-not-allowed aria-disabled:hover:bg-sky-500 text-zinc-950 font-semibold rounded-lg">
          + Download
        </button>
        {downloadWait !== null && <span id="download-wait" className="sr-only">{downloadWait}</span>}
      </div>
      <div className="flex min-h-0 flex-1 flex-col gap-3">
        {error && (
          <div role="alert" className="shrink-0 bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg px-3 py-2">
            <FullText lines={2} text={error} />
          </div>
        )}
        <DownloadStatus />
        <ModelListView
          rows={rows}
          views={views}
          selected={selected}
          unsaved={props.unsaved ?? null}
          deleteWait={deleteWaitReason(pathsBusy, confirming)}
          downloadActive={downloadActive}
          runningRowId={runningRowId}
          switching={switching}
          badges={badges}
          setupBanner={banner}
          incomplete={incomplete}
          totalBytes={totalBytes}
          onSelect={onSelect}
          onMeasure={(id) => setMeasuring((open) => (open === id ? null : id))}
          onRecheck={(id) => queue.recheck(id)}
          onRecheckSetup={recheckSetup}
          measuring={measuring}
          bannerPending={bannerPending}
          onDelete={requestDelete}
          onRename={(id) => {
            setError(null);
            setRenaming({ id, name: "", confirm: null, pending: false });
          }}
          onSetDefault={(id) => props.onSetDefault?.(id)}
          onShowInFolder={(path) => void showInFolder(path)}
          menuAt={menuAt}
          onMenu={setMenuAt}
          renaming={renaming}
          onRenamed={(id, name) => {
            // Only the name field's own Enter, Escape or blur: not one from a write under way, nor
            // the field leaving as the network access question takes its place.
            const current = renamingRef.current;
            if (current?.id !== id || current.pending || current.confirm) return;
            if (name === null) setRenaming(null);
            else void rename(id, name.trim(), false);
          }}
          onRenameConfirmed={(confirmed) => {
            const current = renamingRef.current;
            if (!current?.confirm || current.pending) return;
            if (confirmed) void rename(current.id, current.name, true);
            else setRenaming(null);
          }}
        />
      </div>
    </section>
  );
}
