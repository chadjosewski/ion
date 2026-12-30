import { useEffect, useRef, useState } from "react";
import { api, type AutostartChoice, type AutostartQuestion, type DeletePlan, type LocalModel, type ModelUsage } from "../../api/tauri";
import { firstChoice, keptChoice } from "../../lib/autostartQuestion";
import { conflictKind } from "../../lib/conflictKind";
import { errorText } from "../../lib/errorText";
import { filesSize } from "../../lib/format";
import type { HomeRow } from "../../lib/homeModel";
import { useAppStore } from "../../store/appStore";

/** Where a model or setup Delete stands. `armed` is the key whose Delete waits for its second
 *  click: a setup row's id, or `model:<path>` for a model (a row or an incomplete download).
 *  `plan` is what an armed model's delete removes, offers and keeps, what uses the model, and the
 *  review token the delete sends back. While its usage names anything the delete breaks, the
 *  confirmation names it and one more click (`acknowledged`, the panel's Continue…) comes before
 *  the delete; a server serving the model leaves only Cancel. `includeOptional` is whether the
 *  offered files go too (the confirmation's box, unticked at first), `includePicture` whether the
 *  offered picture files do (a box of their own): what uses them counts only while it is ticked.
 *  `note` says why the confirmation shows again: what it reviews changed, or earlier work kept the
 *  delete from running. `autostart` is what the backend asked back about a preset auto-start starts, and the choice made
 *  so far.
 *  `checking` is the model whose usage is being read, `deleting` the key being deleted. */
export interface DeleteState {
  armed: string | null;
  plan: DeletePlan | null;
  note: DeleteNote | null;
  includeOptional: boolean;
  includePicture: boolean;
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

export const NO_DELETE: DeleteState = { armed: null, plan: null, note: null, includeOptional: false, includePicture: false, acknowledged: false, autostart: null, checking: null, deleting: null };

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
  const usage = isModel ? reviewedUsage(state) : undefined;
  if (usage && usage.serving.length > 0) return null;
  if (usage && breaks(usage) > 0) {
    if (from === "menu") return null;
    if (!state.acknowledged) return "acknowledge";
  }
  if (state.autostart !== null && (from === "menu" || state.autostart.choice === null)) return null;
  return "delete";
}

/** How many references deleting a model with `usage` breaks: each preset that loads it, Settings'
 *  Extra arguments, auto-start, and the models whose picture file it may be. A server serving it is not one: it blocks the delete. */
export function breaks(usage: ModelUsage): number {
  return usage.presets.length + (usage.settings_extra_args ? 1 : 0) + (usage.autostart ? 1 : 0) + (usage.picture_for?.length ? 1 : 0);
}

/** What uses all that the delete waiting in `state` takes: the model, and the picture files while
 *  their box is ticked. */
export function reviewedUsage({ plan, includePicture }: { plan?: DeletePlan | null; includePicture?: boolean }): ModelUsage | undefined {
  const picture = includePicture ? plan?.picture?.usage : undefined;
  if (!plan || !picture) return plan?.usage;
  const { usage } = plan;
  return {
    ...usage,
    presets: [...usage.presets, ...picture.presets.filter((p) => !usage.presets.some((q) => q.id === p.id))],
    settings_extra_args: usage.settings_extra_args || picture.settings_extra_args,
    autostart: usage.autostart || picture.autostart,
  };
}

/** Up to three of `names`, and how many more there are. */
function someNames(names: string[]): string {
  const more = names.length - 3;
  return more > 0 ? `${names.slice(0, 3).join(", ")} and ${more} more` : names.join(", ");
}

/** What uses a model, as the confirmation names it: the presets that load it, by name (the default
 *  one marked), the servers serving it, and the other references (Settings, auto-start, and the
 *  models a picture file may belong to). */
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
      !!usage.picture_for?.length && `it may be the picture file of ${someNames(usage.picture_for)}`,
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
  /** What uses the offered picture files, and what uses all that the ticked boxes take; absent for a
   *  preset and while no picture file is offered. */
  pictureUses?: ModelUses;
  allUses?: ModelUses;
  /** Why the confirmation shows again (`DeleteNote`); absent or null the first time. */
  note?: DeleteNote | null;
  /** What a model's delete removes, offers and keeps; absent for a preset and while it is read. */
  plan?: DeletePlan | null;
  /** Whether the offered files go too. */
  includeOptional?: boolean;
  /** Whether the offered picture files go too. */
  includePicture?: boolean;
  /** Reading what uses it, waiting on the click, its breaks acknowledged, or deleting. */
  step: "checking" | "armed" | "acknowledged" | "deleting";
  /** The backend's question about auto-start, on a preset it starts. */
  autostart?: AutostartDecision | null;
  onAutostartChoice?(choice: AutostartChoice): void;
  /** The box that offers the files that came with the model. */
  onIncludeOptional?(include: boolean): void;
  /** The box that offers the picture files. */
  onIncludePicture?(include: boolean): void;
  /** Continue…: acknowledges what the delete breaks, on a model something names; it never deletes. */
  onAcknowledge(): void;
  /** The delete button: deletes one that breaks nothing, or one whose breaks are acknowledged. */
  onConfirmDelete(): void;
  onCancel(): void;
}

const GIB = 1024 ** 3;

/** The size a row shows: 4.9 GB. */
export function gb(bytes: number): string {
  return `${(bytes / GIB).toFixed(1)} GB`;
}

/** The folder `path` is in, as the path writes it. */
function folderOf(path: string): string {
  const at = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return at > 0 ? path.slice(0, at) : path.slice(0, at + 1) || path;
}

/** The files of an installed model, its update cut off halfway, not of a download: the backend
 *  says "update interrupted" (`mlx_entries`). */
export function isInterruptedUpdate(model: LocalModel): boolean {
  return model.incomplete?.startsWith("update interrupted") ?? false;
}

/** The delete `state` waits on, as the server panel names it; null when none waits. */
function deleteConfirmation(state: DeleteState, rows: HomeRow[], incomplete: LocalModel[]): Omit<DeleteConfirmation, "onAutostartChoice" | "onIncludeOptional" | "onIncludePicture" | "onAcknowledge" | "onConfirmDelete" | "onCancel"> | null {
  const key = state.deleting ?? state.checking ?? state.armed;
  if (key === null) return null;
  const step = state.deleting !== null ? "deleting" : state.checking !== null ? "checking" : state.acknowledged ? "acknowledged" : "armed";
  const uses = modelUses(state.plan?.usage);
  const row = rows.find((r) => r.id === key);
  if (row?.kind === "setup") return { key, kind: "preset", name: row.preset?.name ?? "", size: null, folder: null, uses, autostart: state.autostart, step };
  const { plan, includeOptional, includePicture, note } = state;
  const picture = plan?.picture && { includePicture, pictureUses: modelUses(plan.picture.usage), allUses: modelUses(reviewedUsage(state)) };
  const review = { uses, plan, includeOptional, note, step, ...picture } as const;
  const size = (m: LocalModel) => (plan ? filesSize(plan.remove) : gb(m.size_bytes));
  if (row) return { key, kind: "model", name: row.model.name, size: size(row.model), folder: folderOf(row.model.path), ...review };
  const partial = incomplete.find((m) => `model:${m.path}` === key);
  return partial ? { key, kind: isInterruptedUpdate(partial) ? "model" : "partial", name: partial.name, size: size(partial), folder: folderOf(partial.path), ...review } : null;
}

/** The delete of a row, or of an incomplete download, from its menu to the server panel's answer:
 *  what is reviewed, asked and sent. A delete sends the review the user confirmed, and an answer that
 *  comes after the delete was dropped changes nothing. The question goes to Home through
 *  `onDeletion`, which the server panel shows; `setError` shows a failure in the list. */
export function useDeleteReview(props: {
  rows: HomeRow[];
  incomplete: LocalModel[];
  /** The row the server panel shows: a delete waiting on another row is cancelled. */
  shownRow: string | null | undefined;
  onSelect(id: string): void;
  onChanged(): void;
  /** The delete the server panel confirms, whenever it changes; null once none waits. */
  onDeletion?(deletion: DeleteConfirmation | null): void;
  setError(text: string | null): void;
}) {
  const { rows, incomplete, shownRow, onSelect, onChanged, setError } = props;
  const pathsBusy = useAppStore((s) => s.pathsBusy);
  const pathsRevision = useAppStore((s) => s.pathsRevision);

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
    const { plan, includeOptional, includePicture, autostart } = reviewed;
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
        await api.deleteModel(key.slice("model:".length), plan?.id ?? "", plan?.review ?? "", includeOptional, includePicture);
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
  /** The picture files' box. What uses them is acknowledged with them, so a tick asks for that anew. */
  const includePicture = (key: string, include: boolean) => {
    const state = confirmingRef.current;
    if (state.armed === key && state.checking === null && state.deleting === null) setConfirming({ ...state, includePicture: include, acknowledged: false });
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
  const actions = useRef({ acknowledge: acknowledgeDelete, remove: confirmDelete, cancel: cancelDelete, include: includeOptional, picture: includePicture, autostart: chooseAutostart });
  actions.current = { acknowledge: acknowledgeDelete, remove: confirmDelete, cancel: cancelDelete, include: includeOptional, picture: includePicture, autostart: chooseAutostart };
  const onDeletion = useRef(props.onDeletion);
  onDeletion.current = props.onDeletion;
  const deletion = deleteConfirmation(confirming, rows, incomplete);
  const deletionKey = deletion ? JSON.stringify(deletion) : "";
  useEffect(() => {
    onDeletion.current?.(deletion && {
      ...deletion,
      onAutostartChoice: (choice) => actions.current.autostart(deletion.key, choice),
      onIncludeOptional: (include) => actions.current.include(deletion.key, include),
      onIncludePicture: (include) => actions.current.picture(deletion.key, include),
      onAcknowledge: () => actions.current.acknowledge(deletion.key),
      onConfirmDelete: () => void actions.current.remove(deletion.key),
      onCancel: () => actions.current.cancel(),
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [deletionKey]);
  useEffect(() => () => onDeletion.current?.(null), []);

  return { confirming, requestDelete };
}
