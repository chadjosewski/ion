import { useEffect, useRef, useState } from "react";
import type { ServerConfig } from "../../api/tauri";
import { stableKey } from "../../lib/launchPolicy";

/** What a save writes: the selected preset, or `preset` when it names one (`update`), or a new
 *  preset named `name`; `asDefault` then makes the preset written the auto-start default, `proceed`
 *  then takes the click that waited on the unsaved changes on to its row. */
export type SaveTarget = { kind: "update"; preset?: { id: string; name: string }; asDefault?: boolean; proceed?: boolean }
  | { kind: "create"; name: string; asDefault?: boolean; proceed?: boolean };

/** A Start, a Start of the previous configuration, or a save (`save`) that waits on the user to
 *  allow network access for `config`, asked at the paths `revision`. */
type Confirmation = { action: "start" | "save" | "previous"; config: ServerConfig; save: SaveTarget | null; revision: number };

/** The network access question. `current` is the question while it still holds, else null: nothing
 *  may be started or saved as confirmed without it. It holds for the configuration it was asked for
 *  only: the panel's, without an invalid value (`hasInvalid`), or the `previous` one on offer; and
 *  while the paths stay as they were. */
export function useBindConfirmation({ currentKey, hasInvalid, previous, pathsBusy, pathsRevision }: {
  /** `stableKey` of the panel's configuration. */
  currentKey: string;
  hasInvalid: boolean;
  previous: { config: ServerConfig } | null;
  pathsBusy: boolean;
  pathsRevision: number;
}) {
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  useEffect(() => { setConfirmation(null); }, [currentKey, pathsRevision, pathsBusy]);
  const current = confirmation && !pathsBusy && confirmation.revision === pathsRevision
    && (confirmation.action === "previous"
      ? previous !== null && stableKey(confirmation.config) === stableKey(previous.config)
      : !hasInvalid && stableKey(confirmation.config) === currentKey)
    ? confirmation : null;
  return { current, ask: (c: Confirmation) => setConfirmation(c), clear: () => setConfirmation(null) };
}

/** Tells `onAsking` whether the question waits on a click, whenever that changes, and false once the
 *  card unmounts. Apart from `useBindConfirmation` so that the card calls it after its own resets. */
export function useAskingReport(asking: boolean, onAsking?: (asking: boolean) => void): void {
  const onAskingRef = useRef(onAsking);
  onAskingRef.current = onAsking;
  useEffect(() => { onAskingRef.current?.(asking); }, [asking]);
  useEffect(() => () => onAskingRef.current?.(false), []);
}
