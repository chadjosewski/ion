import { useCallback, useEffect, useRef, useState, type JSX, type PointerEvent, type ReactNode } from "react";
import { clampSplit, loadSplit, saveSplit } from "../../lib/layout";

const KEY_STEP = 16;
/** The divider's thickness in px: w-1 or h-1, and w-px or h-px while pane B is collapsed. */
const DIVIDER_PX = 4;
const COLLAPSED_DIVIDER_PX = 1;

/** Two panes with a draggable divider. One pane has a fixed size in px (remembered per `id`): pane A, or pane B
 *  when `fixed="b"`, in which case `defaultSize` and the stored size are pane B's. The other pane takes the
 *  rest. `collapsedB` pins pane B to `minB`. Neither pane scrolls here: panes decide their own overflow. */
export function Splitter({ id, direction, defaultSize, minA, minB, collapsedB = false, fixed = "a", children }: {
  id: string;
  direction: "row" | "column";
  defaultSize: number;
  minA: number;
  minB: number;
  collapsedB?: boolean;
  fixed?: "a" | "b";
  children: [ReactNode, ReactNode];
}): JSX.Element {
  const row = direction === "row";
  const bFixed = fixed === "b";
  // Dragging toward the end of the axis grows pane A, which shrinks a fixed pane B.
  const sign = bFixed ? -1 : 1;
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState(() => loadSplit(id, defaultSize));
  const [total, setTotal] = useState(0);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => {
      const rect = el.getBoundingClientRect();
      setTotal(row ? rect.width : rect.height);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [row]);

  // Before the first measurement the total is unknown (0), so nothing is clamped yet. The panes
  // share what the divider leaves, so both minimums hold beside it.
  const fit = useCallback((value: number) => {
    if (total <= 0) return value;
    const space = total - (collapsedB ? COLLAPSED_DIVIDER_PX : DIVIDER_PX);
    return bFixed ? space - clampSplit(space - value, space, minA, minB) : clampSplit(value, space, minA, minB);
  }, [total, minA, minB, bFixed, collapsedB]);
  const shown = fit(size);

  const commit = (value: number) => {
    const next = fit(value);
    setSize(next);
    saveSplit(id, next);
  };

  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (collapsedB) return;
    event.preventDefault();
    const target = event.currentTarget;
    target.setPointerCapture?.(event.pointerId);
    const origin = row ? event.clientX : event.clientY;
    const start = shown;
    const move = (e: globalThis.PointerEvent) => setSize(fit(start + sign * ((row ? e.clientX : e.clientY) - origin)));
    const up = (e: globalThis.PointerEvent) => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
      target.removeEventListener("pointercancel", up);
      commit(start + sign * ((row ? e.clientX : e.clientY) - origin));
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
    target.addEventListener("pointercancel", up);
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (collapsedB) return;
    const grow = row ? "ArrowRight" : "ArrowDown";
    const shrink = row ? "ArrowLeft" : "ArrowUp";
    if (event.key === grow) commit(shown + sign * KEY_STEP);
    else if (event.key === shrink) commit(shown - sign * KEY_STEP);
    else return;
    event.preventDefault();
  };

  const paneA = collapsedB || bFixed ? { flex: "1 1 0%" } : { flex: `0 0 ${shown}px` };
  const paneB = collapsedB ? { flex: `0 0 ${minB}px` } : bFixed ? { flex: `0 0 ${shown}px` } : { flex: "1 1 0%" };

  return (
    <div ref={box} className={`flex h-full min-h-0 w-full min-w-0 ${row ? "flex-row" : "flex-col"}`}>
      <div className="min-h-0 min-w-0" style={paneA}>{children[0]}</div>
      <div role="separator" tabIndex={collapsedB ? -1 : 0}
        aria-orientation={row ? "vertical" : "horizontal"}
        aria-valuenow={Math.round(shown)} aria-valuemin={minA}
        aria-label="Resize panes"
        onPointerDown={onPointerDown} onKeyDown={onKeyDown}
        onDoubleClick={() => { if (!collapsedB) commit(defaultSize); }}
        className={`shrink-0 bg-zinc-800 transition-colors hover:bg-sky-500/60 focus-visible:bg-sky-500/60 focus-visible:outline-none ${
          collapsedB ? "" : row ? "w-1 cursor-col-resize" : "h-1 cursor-row-resize"} ${collapsedB ? (row ? "w-px" : "h-px") : ""}`}
        style={{ touchAction: "none" }} />
      <div className="min-h-0 min-w-0" style={paneB}>{children[1]}</div>
    </div>
  );
}
