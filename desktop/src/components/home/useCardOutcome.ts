import { serverEnded, useAppStore, type StartOutcome } from "../../store/appStore";

/** What the last Start left, and the card's error on the card row `cardRow`. The error, the Start's
 *  refusal and the previous configuration are the store's, so Home opened again after a page change,
 *  even during the Start, shows them. The error belongs to the card row it was made on, and shows
 *  only there. */
export function useCardOutcome(cardRow: string) {
  const kept: StartOutcome = useAppStore((s) => s.startOutcome);
  const patchOutcome = useAppStore((s) => s.patchStartOutcome);
  const error = kept.error !== null && kept.rowId === cardRow ? kept.error : null;
  const setError = (text: string | null) => patchOutcome(text === null ? { error: null } : { error: text, rowId: cardRow });

  // ion's own server `id` could not be stopped: said until that server has ended.
  const setStopError = (id: number, text: string) => {
    if (!serverEnded(useAppStore.getState().server, id)) patchOutcome({ rowId: cardRow, error: text, stopOf: id });
  };

  return { kept, patchOutcome, error, setError, setStopError };
}
