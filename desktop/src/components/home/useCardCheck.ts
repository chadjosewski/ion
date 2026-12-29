import { useEffect, useState } from "react";
import { giveUpApplies, type GiveUp } from "../../lib/cardCheck";
import type { TopCard } from "../../lib/homeModel";
import type { CheckAnswer } from "../../lib/rowState";

/** The card's refusal for now: `giveUp` while it shows, else null. One that no longer shows is
 *  dropped, so it never comes back. `cardCheck` reads the card's state from it. */
export function useCardCheck({ card, editPending, currentKey, answer }: {
  card: TopCard;
  editPending: boolean;
  /** `stableKey` of the panel's configuration. */
  currentKey: string;
  /** The queue's answer for "top". */
  answer: CheckAnswer | null;
}) {
  // A transient refusal of a Start (a switch that gave up included) or a save: shown until the
  // next answer for "top" arrives.
  const [giveUp, setGiveUp] = useState<GiveUp | null>(null);
  const giveUpShown = card.kind === "config" && !editPending && giveUpApplies(giveUp, currentKey, answer);
  useEffect(() => { if (giveUp !== null && !giveUpShown) setGiveUp(null); }, [giveUp, giveUpShown]);

  return { giveUp: giveUpShown ? giveUp : null, showGiveUp: (next: GiveUp) => setGiveUp(next), clearGiveUp: () => setGiveUp(null) };
}
