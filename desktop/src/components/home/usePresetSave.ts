import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { api, type ServerConfig } from "../../api/tauri";
import { bindNotSavedText } from "../BindConfirmation";
import { isBindConfirmation } from "../../lib/bindGuard";
import { giveUpOf, type GiveUp } from "../../lib/cardCheck";
import type { CheckQueue } from "../../lib/checkQueue";
import { errorText } from "../../lib/errorText";
import { autoStartName, fileName, ownAutoStartPreset, setupId } from "../../lib/homeModel";
import { isRefused, stableKey } from "../../lib/launchPolicy";
import { useAppStore, type StartOutcome } from "../../store/appStore";
import type { SaveTarget, useBindConfirmation } from "./useBindConfirmation";

/** The panel's saves of a preset and its Set as auto-start default, one at a time (`saving`), and
 *  what they leave to say: the note of a new default, and a save that was not made. A save writes the
 *  configuration of the click, and Home hears of it before the click that waited goes on. */
export function usePresetSave({
  current, currentKey, currentRef, rowId, rowRef, presetId, setupName, cardRow, decisionKey, queue, bind,
  setError, patchOutcome, showGiveUp, leaving, setDefault, onSaved, onCreated,
}: {
  /** The panel's configuration, its `stableKey`, and the refs that hold the newest one and its row,
   *  all of `useConfigDraft`. */
  current: ServerConfig | null;
  currentKey: string;
  currentRef: RefObject<ServerConfig | null>;
  rowId: string | null;
  rowRef: RefObject<string | null>;
  /** The preset the row stands for, or null, and its name. */
  presetId: string | null;
  setupName: string | null;
  /** The row the card's errors belong to. */
  cardRow: string;
  /** What a kept refusal answers, from `cardCheck`. */
  decisionKey: string;
  queue: CheckQueue;
  bind: ReturnType<typeof useBindConfirmation>;
  setError(text: string | null): void;
  patchOutcome(patch: Partial<StartOutcome>): void;
  showGiveUp(giveUp: GiveUp): void;
  /** The card's own `leaving`, `setDefault`, `onSaved` and `onCreated`. */
  leaving: { onProceed(): void; onEditsSaved(): void } | null;
  setDefault?: { rowId: string; n: number } | null;
  onSaved(): void;
  onCreated?(id: string, from: string): void;
}) {
  const pathsRevision = useAppStore((s) => s.pathsRevision);
  const serverBusy = useAppStore((s) => s.serverBusy);
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  // `follows`: it was set for a click that waited, and goes on with it to the clicked row.
  const [defaultNote, setDefaultNote] = useState<{ note: string | null; follows?: boolean } | null>(null);
  // The note of a new default belongs to the row it was set on.
  useEffect(() => { setDefaultNote((n) => (n?.follows ? { note: n.note } : null)); }, [rowId]);
  // A save made on the row `from` whose bind confirmation came when it could no longer be asked there:
  // said on whichever row shows, until the user has been back on that row (`back`) and left it, or
  // saves, starts or stops anything.
  const [notSaved, setNotSaved] = useState<{ text: string; from: string; back: boolean } | null>(null);
  useEffect(() => {
    setNotSaved((n) => (n === null ? null : n.from === rowId ? { ...n, back: true } : n.back ? null : n));
  }, [rowId]);
  useEffect(() => { if (saving || serverBusy) setNotSaved(null); }, [saving, serverBusy]);
  // The configuration `key` of the row `rowId`, which a preset just saved holds, until the presets are
  // read again. A click that waits on those edits, from during the save or since, goes on: nothing is
  // lost. An edit made since is in no preset, so it is asked about.
  const [savedEdits, setSavedEdits] = useState<{ rowId: string; key: string; asDefault: boolean } | null>(null);
  useLayoutEffect(() => {
    if (savedEdits === null || leaving === null || savedEdits.rowId !== rowId || savedEdits.key !== currentKey) return;
    setSavedEdits(null);
    if (savedEdits.asDefault) setDefaultNote((n) => n && { ...n, follows: true });
    leaving.onEditsSaved();
  }, [savedEdits, leaving, rowId, currentKey]);
  const presetsRead = useAppStore((s) => s.presets);
  useEffect(() => { setSavedEdits(null); }, [presetsRead]);

  /** Writes the panel's configuration as `target` says. True once it is saved (and, for a new
   *  default, set); false when it waits on a bind confirmation, was refused or failed. A confirmation
   *  the panel can no longer ask, as it shows another row or configuration, is not kept for later: the
   *  panel says that nothing was saved. */
  const writePreset = async (target: SaveTarget, confirmed = false): Promise<boolean> => {
    if (current === null || rowId === null) return false;
    const st = useAppStore.getState();
    if (st.pathsBusy || savingRef.current) return false;
    if (confirmed && bind.current?.action !== "save") return false;
    const name = target.kind === "update" ? target.preset?.name ?? setupName ?? "" : target.name.trim();
    if (!name) {
      setError("A preset needs a name.");
      return false;
    }
    const id = target.kind === "update" && target.preset ? target.preset.id : setupId(rowId);
    if (target.kind === "update" && id === null) return false;
    const config = current;
    const key = decisionKey;
    const configKey = currentKey;
    savingRef.current = true;
    setSaving(true);
    patchOutcome({ refusal: null, error: null });
    if (target.asDefault) setDefaultNote(null);
    try {
      const outcome = target.kind === "update"
        ? await api.updatePreset(id!, name, config.model_path, config.host, config.port, config, confirmed)
        : await api.createPreset(name, config.model_path, config.host, config.port, config, confirmed);
      if (isBindConfirmation(outcome)) {
        const now = useAppStore.getState();
        if (rowRef.current === rowId && currentRef.current !== null && stableKey(currentRef.current) === configKey
          && !now.pathsBusy && now.pathsRevision === st.pathsRevision) {
          bind.ask({ action: "save", config: { ...config }, save: target, revision: st.pathsRevision });
        } else {
          setNotSaved({ text: bindNotSavedText(name, config.host, config.port, setupName ?? fileName(config.model_path), target.asDefault), from: rowId, back: false });
        }
        return false;
      }
      if (isRefused(outcome)) {
        const after = queue.answer("top")?.checkedAt ?? null;
        if (outcome.decision.transient) {
          showGiveUp(giveUpOf(outcome.decision, after, configKey));
          queue.recheck("top");
        } else {
          patchOutcome({ rowId: cardRow, refusal: { key, decision: outcome.decision, after, at: Date.now(), fromStart: false } });
        }
        bind.clear();
        return false;
      }
      bind.clear();
      if (target.asDefault) {
        try {
          const saved = await api.setDefaultPreset(target.kind === "create" ? outcome.id : id!);
          setDefaultNote({ note: saved.note });
        } catch (e) {
          setError(`Could not set the auto-start default. ${errorText(e, "Try again.")}`);
          onSaved();
          return false;
        }
      }
      // A new preset holds the configuration of the row it was saved from (`rowId`, as at the click):
      // the panel moves to it while it shows that row, unless a click waits.
      if (target.kind === "create" && !target.asDefault && !target.proceed && onCreated) onCreated(outcome.id, rowId);
      else onSaved();
      if (target.proceed) leaving?.onProceed();
      else setSavedEdits({ rowId, key: configKey, asDefault: target.asDefault === true });
      return true;
    } catch (e) {
      setError(errorText(e, "ion could not save this preset."));
      return false;
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };
  /** Save to "name": always the selected preset. */
  const handleUpdate = (proceed = false) => writePreset({ kind: "update", proceed });
  /** Save as new… or Save as preset…: always a new preset. */
  const handleCreate = (name: string, proceed = false) => writePreset({ kind: "create", name, proceed });

  const handleSetDefault = async () => {
    const st = useAppStore.getState();
    if (st.pathsBusy || st.pathsRevision !== pathsRevision || savingRef.current) return;
    if (presetId === null) {
      // A model row: its configuration becomes the default as the model's auto-start preset, written
      // over when the model has one, else made.
      if (current === null) return;
      const own = ownAutoStartPreset(st.presets, current.model_path);
      if (own && st.defaultPresetId === own.id) return;
      await writePreset(own ? { kind: "update", preset: { id: own.id, name: own.name }, asDefault: true } : { kind: "create", name: autoStartName(current.model_path), asDefault: true });
      return;
    }
    if (st.defaultPresetId === presetId || !st.presets.some((p) => p.id === presetId)) return;
    savingRef.current = true;
    setSaving(true);
    setError(null);
    setDefaultNote(null);
    try {
      const saved = await api.setDefaultPreset(presetId);
      setDefaultNote({ note: saved.note });
      onSaved();
    } catch (e) {
      setError(`Could not set the auto-start default. ${errorText(e, "Try again.")}`);
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  // A row menu's Set as auto-start default runs the panel's own. Home selects the row in the same
  // update that asks, so the first render with the request shows that row, or the request lapses.
  // A panel mounted anew takes the request it finds as done.
  const defaultsDone = useRef(setDefault?.n ?? 0);
  useEffect(() => {
    const request = setDefault;
    if (!request || request.n === defaultsDone.current) return;
    defaultsDone.current = request.n;
    if (request.rowId === rowId) void handleSetDefault();
  });

  return { saving, defaultNote, notSaved, writePreset, handleUpdate, handleCreate, handleSetDefault };
}
