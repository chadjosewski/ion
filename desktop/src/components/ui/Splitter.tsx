import { useCallback, useLayoutEffect, useRef, useState, type JSX, type PointerEvent, type ReactNode } from "react";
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

  // Hidden under another page the panes read 0: the size they last had stands, so they come back as they were.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => {
      const rect = el.getBoundingClientRect();
      const length = row ? rect.width : rect.height;
      if (length > 0) setTotal(length);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [row]);

  // Before the first measurement the total is unknown (0), so nothing is clamped yet. The panes
  // share what the divider leaves, so both minimums hold beside it. When the space cannot hold
  // both, a fixed pane B keeps its minimum (never less than nothing) and pane A takes the rest.
  const space = total - (collapsedB ? COLLAPSED_DIVIDER_PX : DIVIDER_PX);
  const fit = useCallback((value: number) => {
    if (total <= 0) return value;
    if (!bFixed) return clampSplit(value, space, minA, minB);
    if (space < minA + minB) return Math.max(0, Math.min(minB, space));
    return space - clampSplit(space - value, space, minA, minB);
  }, [total, space, minA, minB, bFixed]);
  const shown = fit(size);
  // The divider's value is the fixed pane's size, so its bounds are that pane's.
  const [valueMin, valueMax] = bFixed ? [minB, Math.max(minB, space - minA)] : [minA, Math.max(minA, space - minB)];

  // Nothing moved when the size that fits is the one shown as the action began (`from`): the size stays
  // the one before (`kept`), which can be more than fits for now.
  const commit = (value: number, from: number, kept: number) => {
    const next = fit(value);
    if (next === from) {
      setSize(kept);
      return;
    }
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
      commit(start + sign * ((row ? e.clientX : e.clientY) - origin), start, size);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
    target.addEventListener("pointercancel", up);
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (collapsedB) return;
    const grow = row ? "ArrowRight" : "ArrowDown";
    const shrink = row ? "ArrowLeft" : "ArrowUp";
    if (event.key === grow) commit(shown + sign * KEY_STEP, shown, size);
    else if (event.key === shrink) commit(shown - sign * KEY_STEP, shown, size);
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
        aria-valuenow={Math.round(shown)} aria-valuemin={valueMin} aria-valuemax={total > 0 ? Math.round(valueMax) : undefined}
        aria-label="Resize panes"
        onPointerDown={onPointerDown} onKeyDown={onKeyDown}
        onDoubleClick={() => {
          if (collapsedB) return;
          setSize(defaultSize);
          saveSplit(id, defaultSize);
        }}
        className={`shrink-0 bg-zinc-800 transition-colors hover:bg-sky-500/60 focus-visible:bg-sky-500/60 focus-visible:outline-none ${
          collapsedB ? "" : row ? "w-1 cursor-col-resize" : "h-1 cursor-row-resize"} ${collapsedB ? (row ? "w-px" : "h-px") : ""}`}
        style={{ touchAction: "none" }} />
      <div className="min-h-0 min-w-0" style={paneB}>{children[1]}</div>
    </div>
  );
}
