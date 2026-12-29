import { useEffect, useRef, useState } from "react";
import type { OptionsQuestion, ServerConfig } from "../../api/tauri";
import { stableKey } from "../../lib/launchPolicy";

/** What a save writes: the selected preset, or `preset` when it names one (`update`), or a new
 *  preset named `name`; `asDefault` then makes the preset written the auto-start default, `proceed`
 *  then takes the click that waited on the unsaved changes on to its row. */
export type SaveTarget = { kind: "update"; preset?: { id: string; name: string }; asDefault?: boolean; proceed?: boolean }
  | { kind: "create"; name: string; asDefault?: boolean; proceed?: boolean };

/** A Start, a Start of the previous configuration, or a save (`save`) that waits on the user to
 *  allow what `config` turns on, asked at the paths `revision` on the row `rowId`: the options of
 *  `question`, or network access alone when it is null. */
type Confirmation = {
  action: "start" | "save" | "previous"; rowId: string | null; config: ServerConfig; save: SaveTarget | null;
  question: OptionsQuestion | null; revision: number;
};

/** The question about network access and options. `current` is the question while it still holds, else null: nothing
 *  may be started or saved as confirmed without it. It holds for the configuration it was asked for
 *  only: the panel's, without an invalid value (`hasInvalid`), or the `previous` one on offer; and
 *  while the paths stay as they were. The panel's belongs to its row too, whatever configuration
 *  another row holds, and a Start's to its card in the list: the running server's cannot start it. */
export function useBindConfirmation({ rowId, startable, currentKey, hasInvalid, previous, pathsBusy, pathsRevision }: {
  /** The row whose configuration the panel holds, and whether a Start can be made of it there. */
  rowId: string | null;
  startable: boolean;
  /** `stableKey` of the panel's configuration. */
  currentKey: string;
  hasInvalid: boolean;
  previous: { config: ServerConfig } | null;
  pathsBusy: boolean;
  pathsRevision: number;
}) {
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const onItsCard = (c: Confirmation) => c.action === "previous" || (c.rowId === rowId && (c.action === "save" || startable));
  useEffect(() => { setConfirmation(null); }, [currentKey, pathsRevision, pathsBusy]);
  useEffect(() => { setConfirmation((c) => (c !== null && onItsCard(c) ? c : null)); }, [rowId, startable]);
  const current = confirmation && onItsCard(confirmation) && !pathsBusy && confirmation.revision === pathsRevision
    && (confirmation.action === "previous"
      ? previous !== null && stableKey(confirmation.config) === stableKey(previous.config)
      : !hasInvalid && stableKey(confirmation.config) === currentKey)
    ? confirmation : null;
  return {
    current,
    ask: (c: Omit<Confirmation, "rowId">) => setConfirmation({ ...c, rowId }),
    clear: () => setConfirmation(null),
    /** Drops the question of the row this was read on, not one that another row has asked since. */
    clearOwn: () => setConfirmation((c) => (c !== null && c.action !== "previous" && c.rowId !== rowId ? c : null)),
  };
}

/** Tells `onAsking` whether the question waits on a click, whenever that changes, and false once the
 *  card unmounts. Apart from `useBindConfirmation` so that the card calls it after its own resets. */
export function useAskingReport(asking: boolean, onAsking?: (asking: boolean) => void): void {
  const onAskingRef = useRef(onAsking);
  onAskingRef.current = onAsking;
  useEffect(() => { onAskingRef.current?.(asking); }, [asking]);
  useEffect(() => () => onAskingRef.current?.(false), []);
}
