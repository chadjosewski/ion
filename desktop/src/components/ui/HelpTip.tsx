import { useId, useLayoutEffect, useRef, useState, type JSX, type ReactNode } from "react";

/** The least gap in px between a tip and the edge of the tab panel or section around it. */
const EDGE = 4;

/** A small "?" button whose children show in a tooltip on hover and on focus; Escape closes it.
 *  The tip stands level with the button, or higher where the bottom of the tab panel or section
 *  around it would cut it off. */
export function HelpTip({ label, children }: { label: string; children: ReactNode }): JSX.Element {
  const [hover, setHover] = useState(false);
  const [focus, setFocus] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const id = useId();
  const visible = (hover || focus) && !dismissed;
  const tip = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const el = tip.current;
    const around = el?.closest('[role="tabpanel"], section');
    if (!el || !around) return;
    const place = () => {
      el.style.marginTop = "";
      const { top, bottom } = el.getBoundingClientRect();
      const edges = around.getBoundingClientRect();
      const up = Math.min(bottom - (edges.bottom - EDGE), top - (edges.top + EDGE));
      if (up > 0) el.style.marginTop = `${-up}px`;
    };
    place();
    // The panel can change height under an open tip: the divider under it moves.
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(place);
    observer.observe(around);
    return () => observer.disconnect();
  }, [visible]);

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
        <span ref={tip} role="tooltip" id={id}
          className="absolute left-5 top-1/2 z-20 w-56 -translate-y-1/2 rounded-md border border-zinc-700 bg-zinc-900 p-2 text-xs font-normal text-zinc-200 shadow-lg">
          {children}
        </span>
      )}
    </span>
  );
}
