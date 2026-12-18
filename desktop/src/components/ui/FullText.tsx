import { useEffect, useId, useLayoutEffect, useRef, useState, type JSX, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";

const CLAMP: Record<1 | 2 | 3 | 4, string> = { 1: "block truncate", 2: "line-clamp-2", 3: "line-clamp-3", 4: "line-clamp-4" };

function isCut(el: HTMLElement): boolean {
  return el.scrollWidth > el.clientWidth + 1 || el.scrollHeight > el.clientHeight + 1;
}

/** Where the whole text shows: under the cut text, inside the window. */
interface Place { left: number; top: number; width: number; anchorTop: number }

/** A text held to `lines` lines, so its box is as high for a long text as for a short one. It takes
 *  keyboard focus, and while it is focused or under the pointer and its text is cut short, the whole
 *  text shows in a tooltip over the page, which also describes it. Escape closes the tooltip. The
 *  tooltip is fixed to the window and takes no room in the layout, so no box grows or scrolls. In a
 *  dialog it is placed inside that dialog, as a modal dialog covers the rest of the page.
 *  `stop="cut"` is for a text among many short ones, such as a table's cells: it takes focus only
 *  while it is cut short, so the others are not all tab stops. */
export function FullText({ text, lines = 1, className = "", stop = "always", children }: {
  /** The whole text: what the tooltip shows. */
  text: string;
  lines?: 1 | 2 | 3 | 4;
  className?: string;
  stop?: "always" | "cut";
  /** What shows in the box, when it is marked-up text and not `text` itself. */
  children?: ReactNode;
}): JSX.Element {
  const id = useId();
  const box = useRef<HTMLSpanElement>(null);
  const tip = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState<Place | null>(null);

  const [cut, setCut] = useState(false);
  // Whether the text is cut short now: read after each render, and when the box changes size.
  useLayoutEffect(() => {
    if (stop === "cut" && box.current) setCut(isCut(box.current));
  });
  useEffect(() => {
    const el = box.current;
    if (stop !== "cut" || !el || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => setCut(isCut(el)));
    observer.observe(el);
    return () => observer.disconnect();
  }, [stop]);

  const open = () => {
    const el = box.current;
    if (!el || !isCut(el)) return;
    const at = el.getBoundingClientRect();
    const width = Math.min(Math.max(at.width, 420), window.innerWidth - 16);
    setPlace({ left: Math.max(8, Math.min(at.left, window.innerWidth - width - 8)), top: at.bottom + 4, width, anchorTop: at.top });
  };
  const close = () => setPlace(null);
  // Below the text when it fits there, else above it, else from the top of the window.
  useLayoutEffect(() => {
    const el = tip.current;
    if (!el || !place) return;
    const height = el.getBoundingClientRect().height;
    if (place.top + height <= window.innerHeight - 8) return;
    const top = Math.max(8, place.anchorTop - 4 - height >= 8 ? place.anchorTop - 4 - height : window.innerHeight - 8 - height);
    if (top !== place.top) setPlace({ ...place, top });
  }, [place]);

  return (
    <>
      <span ref={box} tabIndex={stop === "always" || cut ? 0 : undefined} data-full-text title={place ? undefined : text} aria-describedby={place ? id : undefined}
        onFocus={open} onBlur={close} onMouseEnter={open} onMouseLeave={close}
        onKeyDown={(e: KeyboardEvent) => { if (e.key === "Escape") close(); }}
        className={`${CLAMP[lines]} min-w-0 rounded-sm focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-sky-500 ${className}`}>
        {children ?? text}
      </span>
      {place && createPortal(
        <div ref={tip} role="tooltip" id={id} style={{ position: "fixed", left: place.left, top: place.top, width: place.width, maxHeight: window.innerHeight - 16 }}
          className="pointer-events-none z-50 overflow-hidden whitespace-pre-wrap break-words rounded-md border border-zinc-700 bg-zinc-900 p-2 text-xs font-normal text-zinc-200 shadow-lg">
          {text}
        </div>, box.current?.closest("dialog") ?? document.body)}
    </>
  );
}
