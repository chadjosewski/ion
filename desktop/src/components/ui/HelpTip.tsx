import { useId, useState, type JSX, type ReactNode } from "react";

/** A small "?" button whose children show in a tooltip on hover and on focus; Escape closes it. */
export function HelpTip({ label, children }: { label: string; children: ReactNode }): JSX.Element {
  const [hover, setHover] = useState(false);
  const [focus, setFocus] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const id = useId();
  const visible = (hover || focus) && !dismissed;

  return (
    <span className="relative inline-flex"
      onMouseEnter={() => { setHover(true); setDismissed(false); }}
      onMouseLeave={() => setHover(false)}>
      <button type="button" aria-label={`Help: ${label}`} aria-describedby={visible ? id : undefined}
        onFocus={() => { setFocus(true); setDismissed(false); }}
        onBlur={() => setFocus(false)}
        onKeyDown={(e) => { if (e.key === "Escape") setDismissed(true); }}
        className="inline-flex h-4 w-4 items-center justify-center rounded-full border border-zinc-600 text-[10px] leading-none text-zinc-400 hover:border-sky-500 hover:text-sky-300 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500">
        ?
      </button>
      {visible && (
        <span role="tooltip" id={id}
          className="absolute left-5 top-1/2 z-20 w-56 -translate-y-1/2 rounded-md border border-zinc-700 bg-zinc-900 p-2 text-xs font-normal text-zinc-200 shadow-lg">
          {children}
        </span>
      )}
    </span>
  );
}
