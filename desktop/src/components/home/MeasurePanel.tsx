import type { JSX } from "react";

/** Fixed public text: Herd promises a fit only for what a launch policy provider has measured. */
export const MEASURE_TEXT =
  "Herd can only promise a fit for models your launch policy provider has measured. This model hasn't been measured yet.";

/** What **Measure this model** opens until the in-app measuring run exists: the fixed text, then
 *  the provider's `unmeasured` finding text (`text`), which may say how measuring is done. */
export function MeasurePanel({ text }: { text: string }): JSX.Element {
  return (
    <div role="note" className="text-xs rounded-lg border border-zinc-700 bg-zinc-900/60 p-3 space-y-1">
      <p className="text-zinc-300">{MEASURE_TEXT}</p>
      {text && <p className="text-zinc-400">{text}</p>}
    </div>
  );
}
