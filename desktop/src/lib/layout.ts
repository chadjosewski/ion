const PREFIX = "ion.layout.v1.";

/** The first pane's size, clamped so both panes keep their minimums. When the space cannot hold
 *  both minimums, the first pane keeps its own. */
export function clampSplit(size: number, total: number, minA: number, minB: number): number {
  if (total < minA + minB) return minA;
  return Math.min(Math.max(size, minA), total - minB);
}

/** The heights in px the server panel needs to show its open tab whole, and Runtime whole. */
export interface PanelNeed { open: number; runtime: number }

/** The least height in px of a log worth reading. */
export const USABLE_LOG = 120;

/** The least height the server panel keeps over the log in `space` px, the divider taken off (null:
 *  not measured yet): its open tab's, and as much of Runtime's as leaves a usable log, so the log
 *  holds still from tab to tab; never more than `cap`, which is all it keeps while `need` is
 *  unknown. A window made higher never makes the log's greatest height less. Nothing here depends on
 *  where the log is, so moving it never changes the answer. */
export function serverPanelMin(need: PanelNeed | null, space: number | null, cap: number): number {
  if (need === null) return cap;
  const both = Math.min(Math.max(need.open, need.runtime), cap);
  return space === null ? both : Math.max(Math.min(need.open, cap), Math.min(both, space - USABLE_LOG));
}

/** A stored split size, or `fallback` when nothing usable is stored or storage is unreadable. */
export function loadSplit(key: string, fallback: number): number {
  try {
    const raw = localStorage.getItem(PREFIX + key);
    if (raw === null) return fallback;
    const value = Number(raw);
    return Number.isFinite(value) ? value : fallback;
  } catch {
    return fallback;
  }
}

export function saveSplit(key: string, size: number): void {
  try {
    localStorage.setItem(PREFIX + key, String(size));
  } catch {
    // Storage may be unavailable; the split then simply is not remembered.
  }
}
