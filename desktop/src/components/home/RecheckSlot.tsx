import type { JSX } from "react";

/** The "rechecking" label's own slot, fixed in width and height. It is always rendered, empty while
 *  no recheck runs, so a kept answer's recheck never changes a row's height or moves its text and
 *  controls, even when the slot wraps onto a line of its own. In a narrow model list, whose rows need
 *  that width, it is as wide as a dot, which stands for the label. `live` announces it (the top card
 *  only, so a list of rows rechecking at once does not announce each one). */
export function RecheckSlot({ on, live = false }: { on: boolean; live?: boolean }): JSX.Element {
  return (
    <span data-recheck-slot aria-live={live ? "polite" : undefined}
      className="inline-block h-4 w-16 shrink-0 whitespace-nowrap text-right text-[10px] leading-4 text-zinc-500 @max-md/list:h-2 @max-md/list:w-2 @max-md/list:overflow-hidden @max-md/list:rounded-full @max-md/list:indent-4 @max-md/list:not-empty:bg-orange-400">
      {on ? "rechecking" : ""}
    </span>
  );
}
