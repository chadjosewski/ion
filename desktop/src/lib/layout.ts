const PREFIX = "ion.layout.v1.";

/** The first pane's size, clamped so both panes keep their minimums. When the space cannot hold
 *  both minimums, the first pane keeps its own. */
export function clampSplit(size: number, total: number, minA: number, minB: number): number {
  if (total < minA + minB) return minA;
  return Math.min(Math.max(size, minA), total - minB);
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
