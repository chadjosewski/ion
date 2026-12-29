import { useEffect, useRef, useState } from "react";
import type { ServerConfig } from "../../api/tauri";
import { CHECK_DELAY_MS } from "../../lib/launchCheck";
import { stableKey } from "../../lib/launchPolicy";
import { unsavedChanges } from "../../lib/unsaved";

/** The card's configuration with the panel's Options edits. An edit shows at once and reaches
 *  `onConfigChange` once no other follows for `CHECK_DELAY_MS`; `editPending` until the card comes
 *  back with it. An edit applies while the card shows the row it was made on, and the configuration
 *  it was made from or the one last passed to `onConfigChange`. `onEdit` runs on each edit, before
 *  it applies. `currentRef` holds the newest configuration, for handlers that waited on
 *  something. */
export function useConfigDraft({ cardConfig, cardKey, rowId, onConfigChange, onEdit }: {
  cardConfig: ServerConfig | null;
  /** `stableKey` of `cardConfig`, or "" without one. */
  cardKey: string;
  rowId: string | null;
  onConfigChange(config: ServerConfig): void;
  onEdit(): void;
}) {
  const [edit, setEdit] = useState<{ rowId: string; from: string; config: ServerConfig } | null>(null);
  const sent = useRef<string | null>(null);
  const editApplies = edit !== null && edit.rowId === rowId && (edit.from === cardKey || sent.current === cardKey);
  const current = editApplies ? edit.config : cardConfig;
  const currentKey = current ? stableKey(current) : "";
  const editPending = current !== null && currentKey !== cardKey;
  const currentRef = useRef(current);
  currentRef.current = current;
  const rowRef = useRef(rowId);
  rowRef.current = rowId;
  const editTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => { if (edit !== null && !editApplies) setEdit(null); }, [edit, editApplies]);
  // An answer can come once the panel is gone: Home is told of no edit by then.
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      if (editTimer.current !== null) clearTimeout(editTimer.current);
    };
  }, []);
  useEffect(() => {
    if (editTimer.current !== null) clearTimeout(editTimer.current);
    editTimer.current = null;
  }, [rowId]);

  const editConfig = (patch: Partial<ServerConfig>) => {
    const base = currentRef.current;
    const at = rowRef.current;
    if (base === null || at === null || gone.current) return;
    const next = { ...base, ...patch };
    onEdit();
    setEdit({ rowId: at, from: cardKey, config: next });
    currentRef.current = next;
    if (editTimer.current !== null) clearTimeout(editTimer.current);
    editTimer.current = setTimeout(() => {
      editTimer.current = null;
      if (rowRef.current !== at) return;
      sent.current = stableKey(next);
      onConfigChange(next);
    }, CHECK_DELAY_MS);
  };

  /** Drops the panel's own draft, and an edit still waiting to reach Home, then goes on: the row it
   *  goes to can be the running card of the same row, which would otherwise keep the draft. */
  const discardDraft = (then: () => void) => {
    if (editTimer.current !== null) clearTimeout(editTimer.current);
    editTimer.current = null;
    sent.current = null;
    currentRef.current = cardConfig;
    setEdit(null);
    then();
  };

  return { current, currentKey, editPending, currentRef, editConfig, discardDraft };
}

/** The labels of what `current` changes from `saved`, told to `onUnsaved` with their row whenever
 *  either changes. Apart from `useConfigDraft` so that the card calls it after its own resets. */
export function useUnsavedReport(
  rowId: string | null, saved: ServerConfig | null, current: ServerConfig | null, onUnsaved?: (rowId: string, changes: string[]) => void,
): string[] {
  const unsaved = saved && current ? unsavedChanges(saved, current) : [];
  const unsavedKey = JSON.stringify([rowId, unsaved]);
  const onUnsavedRef = useRef(onUnsaved);
  onUnsavedRef.current = onUnsaved;
  useEffect(() => {
    const [row, changes] = JSON.parse(unsavedKey) as [string | null, string[]];
    if (row !== null) onUnsavedRef.current?.(row, changes);
  }, [unsavedKey]);
  return unsaved;
}
