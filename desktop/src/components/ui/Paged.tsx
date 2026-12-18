import { useState, type JSX, type ReactNode } from "react";

/** A list shown `size` items at a time. With more than one page a picker names which of how many
 *  show ("Finding 2 of 5", "Lines 5–8 of 11"), so the list is as high for five items as for fifty.
 *  Every item stays reachable through the picker; nothing scrolls. When `size` changes (a resize), the
 *  page shown is the one holding the first item the user's chosen page began with, so their place stays. */
export function Paged<T>({ items, size = 1, noun, nouns = `${noun}s`, name, className = "", children }: {
  items: T[];
  size?: number;
  /** What one item is called, in the picker and its label: "Finding". */
  noun: string;
  /** Several of them: "Findings". */
  nouns?: string;
  /** With one item a page, what follows its number in the picker: "Notice 2 of 3: Error". */
  name?(item: T, index: number): string;
  className?: string;
  /** Renders one page: its items and the index of its first. */
  children(page: T[], start: number): ReactNode;
}): JSX.Element | null {
  // The first item of the page the user chose, not the page's number, which a new size would move.
  const [anchor, setAnchor] = useState(0);
  if (items.length === 0) return null;
  const pages = Math.ceil(items.length / size);
  const at = Math.min(Math.floor(anchor / size), pages - 1);
  const start = at * size;
  const option = (page: number): string => {
    const first = page * size;
    const last = Math.min(first + size, items.length);
    if (size === 1) return `${noun} ${first + 1} of ${items.length}${name ? `: ${name(items[first], first)}` : ""}`;
    return last - first === 1 ? `${noun} ${last} of ${items.length}` : `${nouns} ${first + 1}–${last} of ${items.length}`;
  };
  return (
    <div data-paged={noun} className={`min-w-0 space-y-1 ${className}`}>
      {pages > 1 && (
        <select aria-label={`${noun} shown`} value={at} onChange={(e) => setAnchor(Number(e.currentTarget.value) * size)}
          className="block max-w-full truncate rounded border border-zinc-700 bg-zinc-900 px-2 py-0.5 text-xs text-zinc-300">
          {Array.from({ length: pages }, (_, page) => <option key={page} value={page}>{option(page)}</option>)}
        </select>
      )}
      {children(items.slice(start, start + size), start)}
    </div>
  );
}
