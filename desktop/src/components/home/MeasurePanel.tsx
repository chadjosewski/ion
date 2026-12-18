import type { JSX } from "react";
import { FullText } from "../ui/FullText";

/** Fixed public text: ion promises a fit only for what a launch policy provider has measured. */
export const MEASURE_TEXT =
  "ion can only promise a fit for models your launch policy provider has measured. This model hasn't been measured yet.";

/** What **Measure this model** opens until the in-app measuring run exists: the fixed text, then
 *  the provider's `unmeasured` finding text (`text`), which may say how measuring is done, on up to
 *  three lines with the whole text on focus. */
export function MeasurePanel({ text }: { text: string }): JSX.Element {
  return (
    <div role="note" data-decision-panel className="text-xs rounded-lg border border-zinc-700 bg-zinc-900/60 p-3 space-y-1">
      <p className="text-zinc-300">{MEASURE_TEXT}</p>
      {text && <FullText lines={3} text={text} className="text-zinc-400" />}
    </div>
  );
}
