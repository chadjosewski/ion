import { useLayoutEffect, useRef, type RefObject } from "react";
import type { PanelNeed } from "./layout";

/** Told the heights in px the server panel needs to show the open tab whole, and Runtime whole,
 *  whenever they change; null once the panel has no tabs. */
export type OnNeed = (need: PanelNeed | null) => void;

/** Tells `onNeed` the height a panel without tabs needs: its parts, one under another, between its own
 *  edges, which are alike above and below. Goes on the panel, whose parts must not follow its height. */
export function usePanelNeed(onNeed: OnNeed | undefined): RefObject<HTMLElement | null> {
  const panel = useRef<HTMLElement>(null);
  // After every render, as the parts come and go with it.
  useLayoutEffect(() => {
    const el = panel.current;
    const [first, last] = [el?.firstElementChild, el?.lastElementChild];
    if (!onNeed || !el || !first || !last) return;
    const measure = () => {
      const { top, height } = el.getBoundingClientRect();
      // Hidden, it has no height: what it last needed stands.
      if (height === 0) return;
      // The tolerance keeps rounding noise at a fractional display scale from asking for 1 px more.
      const need = Math.ceil(last.getBoundingClientRect().bottom - top + (first.getBoundingClientRect().top - top) - 0.01);
      onNeed({ open: need, runtime: need });
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    for (const part of [el, ...el.children]) observer.observe(part);
    return () => observer.disconnect();
  });
  return panel;
}
