import { useSyncExternalStore } from "react";

/** A window less than 978 px high, where the pages are denser: the same height as index.css's
 *  `short` variant. Taller windows have room for the pages' usual spacing. */
export const SHORT_WINDOW = "(max-height: 977.98px)";

const media = () => (typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia(SHORT_WINDOW) : null);

function subscribe(onChange: () => void): () => void {
  const query = media();
  query?.addEventListener("change", onChange);
  return () => query?.removeEventListener("change", onChange);
}

/** Whether the window is short, for what the `short` variant cannot do: how many lines or rows show,
 *  and where a message stands. It reads the window's height only, never a part's own, so a layout
 *  that follows it cannot change it back. Known from the first render. */
export function useShortWindow(): boolean {
  return useSyncExternalStore(subscribe, () => media()?.matches ?? false, () => false);
}
