import { useEffect, useRef, useState } from "react";
import type { TopCard } from "../../lib/homeModel";
import { NO_START_OUTCOME, serverEnded, useAppStore, type StartOutcome } from "../../store/appStore";

/** What did not happen on a row that the card no longer showed when the answer came, said on whichever
 *  row shows. `from`: the card it was asked on, with the configuration `key` then. `kept`: that card
 *  shows it itself. `stopOf`: the server whose failed stop it tells of. */
interface LateWord {
  id: "late" | "not-saved" | "not-started";
  label: string;
  text: string;
  from: { cardRow: string; rowId: string | null; key: string };
  kept: boolean;
  back: boolean;
  stopOf: number | null;
}

/** What the last Start left, and the card's error on the card row `cardRow`. The error, the Start's
 *  refusal and the previous configuration are the store's, so Home opened again after a page change,
 *  even during the Start, shows them. The error belongs to the card row it was made on, and shows
 *  only there.
 *
 *  An answer belongs to the row it was asked on. Everything returned here is of the render it came
 *  from, so a handler that kept it knows the row of its click, whatever shows once it has waited: an
 *  answer that comes on another row is kept for its own, takes nothing from the row shown, and what
 *  did not happen is said there too, under the name of its row (`lateWord`). */
export function useCardOutcome({ card, cardRow, rowId, currentKey, name }: {
  card: TopCard;
  cardRow: string;
  /** The row whose configuration the card edits, and the `stableKey` of that, of `useConfigDraft`. */
  rowId: string | null;
  currentKey: string;
  /** What the user knows the row by. */
  name: string;
}) {
  const kept: StartOutcome = useAppStore((s) => s.startOutcome);
  const patchOutcome = useAppStore((s) => s.patchStartOutcome);
  const server = useAppStore((s) => s.server);
  const serverBusy = useAppStore((s) => s.serverBusy);
  const now = { cardRow, rowId, key: currentKey, startable: card.kind === "config" };
  const shown = useRef({ ...now, visit: 0 });
  // `visit` counts the rows shown: a row that was left and chosen again is on another one.
  const here = { ...now, visit: shown.current.visit + (shown.current.rowId === rowId ? 0 : 1) };
  shown.current = here;

  const [word, setWord] = useState<LateWord | null>(null);
  // A configuration that turns into the running server's card stays the same row, but not the same card.
  const sameCard = (a: LateWord["from"], b: LateWord["from"]) => a.cardRow === b.cardRow && (a.rowId === b.rowId || a.rowId === null || b.rowId === null);
  const onOwn = word !== null && (word.kept ? sameCard(word.from, here) : word.from.rowId === rowId);
  // Whether the store still holds it for the row shown: choosing a third row on the way back has ended
  // that, and a refusal shows only with the configuration it is of.
  const held = kept.rowId === cardRow && (kept.error !== null || (kept.refusal !== null && word?.from.key === currentKey));
  // Said until the user has been back on its row and left it, or saves, starts or stops anything. One
  // first said on its own row is also said on the row chosen next. Its
  // row, once back, shows it itself or, when that is no longer held, has it said there too.
  const passOn = (ownShows: boolean) => setWord((w) => (w === null || w.kept !== ownShows ? w : onOwn ? { ...w, back: true, kept: ownShows && held } : w.back ? null : w));
  useEffect(() => passOn(true), [cardRow, rowId]);
  useEffect(() => passOn(false), [rowId]);
  useEffect(() => { if (serverBusy) setWord(null); }, [serverBusy]);
  const stopSaid = word !== null && word.stopOf !== null && (serverEnded(server, word.stopOf) || server.stop_error !== null);
  const lateWord = word !== null && !stopSaid && !(word.kept && onOwn) ? word : null;

  /** Whether the card still shows the row of this render, as a configuration or as the running server. */
  const sameRow = () => shown.current.rowId === rowId;
  /** Whether it does, and has not lost the configuration of this render on the way: choosing another
   *  row drops an edit, so the row chosen again can show nothing that is of that edit only. */
  const sameConfig = () => sameRow() && (shown.current.visit === here.visit || shown.current.key === currentKey);
  /** Whether it still shows that configuration, which can be started. */
  const startsHere = () => shown.current.startable && sameConfig();
  /** Whether it shows another card, the same row's as the running server included. */
  const moved = () => !sameCard(shown.current, here);
  /** Whether it shows another row's configuration by now: the user chose it, or it became the default. */
  const elsewhere = () => shown.current.startable && !sameRow();

  /** Says on whichever row shows what this row no longer can. */
  const tell = (id: LateWord["id"], label: string, text: string, more: Partial<LateWord> = {}) =>
    setWord({ id, label, text, from: here, kept: false, back: false, stopOf: null, ...more });

  /** Keeps what an answer left for this row. When the card shows another one, `says` is said there. A
   *  refusal of a configuration the row has no more is its error. */
  const report = (patch: Partial<StartOutcome>, says: string | null = patch.error ?? null) => {
    if (patch.refusal && sameRow() && !sameConfig()) { report({ error: says }); return; }
    const now = shown.current;
    const held = useAppStore.getState().startOutcome;
    const told = patch.refusal ? !sameRow() : moved();
    // What the row shown has said since stays; of an older row only the offer does.
    const taken = told && held.rowId === now.cardRow && (held.error !== null || held.refusal !== null);
    const other = told ? held.rowId !== null && held.rowId !== cardRow : held.late !== undefined && held.late !== rowId;
    if (taken) { if (patch.previous) patchOutcome({ previous: patch.previous }); }
    else patchOutcome({ ...(other ? { error: null, refusal: null } : {}), rowId: cardRow, ...(told && rowId !== null ? { late: rowId } : {}), ...patch });
    if (told && says !== null) tell("late", "Earlier action", `${name}: ${says}`, { kept: true, stopOf: patch.stopOf ?? null });
  };
  const setError = (text: string | null) => { if (text === null) patchOutcome({ error: null }); else report({ error: text }); };

  // ion's own server `id` could not be stopped: said until that server has ended.
  const setStopError = (id: number, text: string) => {
    if (!serverEnded(useAppStore.getState().server, id)) report({ error: text, stopOf: id });
  };
  /** Ends what the last Start left, but not what a row chosen since the click has said itself. */
  const endOutcome = () => {
    if (elsewhere() && useAppStore.getState().startOutcome.rowId === shown.current.cardRow) return;
    patchOutcome(NO_START_OUTCOME);
  };

  const error = kept.error !== null && kept.rowId === cardRow ? kept.error : null;
  const refusal = kept.late === undefined || kept.late === rowId ? kept.refusal : null;
  return { kept, patchOutcome, error, refusal, setError, setStopError, report, tell, sameRow, sameConfig, startsHere, elsewhere, moved, endOutcome, lateWord, clearLateWord: () => setWord(null) };
}

/** What a late answer is reported through: `useCardOutcome`'s, of the render of the click. */
export type CardOutcome = ReturnType<typeof useCardOutcome>;
