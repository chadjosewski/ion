import { useEffect, useState, type RefObject } from "react";
import { api, type DecisionAction, type ServerConfig } from "../../api/tauri";
import { errorText } from "../../lib/errorText";
import { changedExtensions } from "../../lib/extensionChanges";
import { applyAction, applyPatches, stableKey } from "../../lib/launchPolicy";
import { conflictKey, patchConflictKey, settingsConflict, type FieldConflict } from "../../lib/settingsEdits";
import { useAppStore, type StartOutcome } from "../../store/appStore";

/** A decision's action on the panel's configuration, and the question it asks when another window or
 *  program changed a Settings field it sets (`settingsConflictState`, whose `open` fields each wait on
 *  `chooseSettingsConflict`). A failure goes to `setError` as it was at the click. */
export function useDecisionAction({ current, currentKey, currentRef, rowId, editConfig, setError, patchOutcome }: {
  /** The panel's configuration, its `stableKey`, and the ref that holds the newest one, all of `useConfigDraft`. */
  current: ServerConfig | null;
  currentKey: string;
  currentRef: RefObject<ServerConfig | null>;
  rowId: string | null;
  /** `useConfigDraft`'s: it edits the newest configuration. */
  editConfig(patch: Partial<ServerConfig>): void;
  setError(text: string | null): void;
  patchOutcome(patch: Partial<StartOutcome>): void;
}) {
  const setServerBusy = useAppStore((s) => s.setServerBusy);
  const bumpSettingsRevision = useAppStore((s) => s.bumpSettingsRevision);
  // A decision action whose Settings write met another writer's change to a field it sets: the
  // fields still to choose for, and those whose other value is kept.
  const [settingsConflictState, setSettingsConflict] = useState<{ action: DecisionAction; open: FieldConflict[]; theirs: string[] } | null>(null);
  // A pending Settings conflict belongs to the row it was met on: Use mine must not apply that
  // row's action to another one.
  useEffect(() => { setSettingsConflict(null); }, [rowId]);
  // A pending Settings conflict holds an action worked out for this configuration: once the
  // configuration changes, Use mine must not apply it over the change.
  useEffect(() => { setSettingsConflict(null); }, [currentKey]);

  // A decision action patches the configuration and, through Settings, the defaults it falls back to.
  const handleAction = async (action: DecisionAction) => {
    const st = useAppStore.getState();
    if (st.serverBusy || st.pathsBusy || current === null) return;
    const from = current;
    const revisionAtStart = st.pathsRevision;
    const applied = applyAction(from, action);
    setServerBusy(true);
    setError(null);
    setSettingsConflict(null);
    try {
      if (applied.settings.length > 0) {
        // Only the extension ids the patches change are sent; the save keeps the others as stored.
        const stored = await api.getSettings();
        const next = applyPatches(stored, applied.settings);
        await api.updateSettings({ ...next, extensions: changedExtensions(next.extensions, stored.extensions) },
          applied.settings.map((p) => p.field));
        bumpSettingsRevision();
      }
      // A failed Settings write must not partially apply the local patches;
      // a newer edit made while saving must not be overwritten either.
      const latest = useAppStore.getState();
      if (!latest.pathsBusy && latest.pathsRevision === revisionAtStart && currentRef.current !== null
        && stableKey(currentRef.current) === stableKey(from)) {
        editConfig(applied.config);
        patchOutcome({ refusal: null });
      }
    } catch (e) {
      // Another window or program changed a field this action sets: nothing was written, and
      // each such field asks which value to keep.
      const conflict = settingsConflict(e);
      if (conflict) setSettingsConflict({ action, open: conflict.conflicts, theirs: [] });
      else setError(errorText(e, "ion could not apply this change."));
    } finally {
      setServerBusy(false);
    }
  };

  /** Keep theirs or Use mine for one field of a decision action's Settings conflict. Once every
   *  field has a choice, the action applies again without the Settings patches of the fields
   *  whose other value is kept. */
  const chooseSettingsConflict = (field: FieldConflict, choice: "theirs" | "mine") => {
    const pending = settingsConflictState;
    if (pending === null) return;
    // The action would not run now: the choice waits, and the notice stays.
    const st = useAppStore.getState();
    if (st.serverBusy || st.pathsBusy) return;
    const theirs = choice === "theirs" ? [...pending.theirs, conflictKey(field)] : pending.theirs;
    const open = pending.open.filter((other) => conflictKey(other) !== conflictKey(field));
    if (open.length > 0) {
      setSettingsConflict({ ...pending, open, theirs });
      return;
    }
    setSettingsConflict(null);
    const patch = pending.action.patch.filter((p) => !p.field.startsWith("settings/")
      || !theirs.includes(patchConflictKey(p.field.slice("settings/".length))));
    void handleAction({ ...pending.action, patch });
  };

  return { settingsConflictState, handleAction, chooseSettingsConflict };
}
