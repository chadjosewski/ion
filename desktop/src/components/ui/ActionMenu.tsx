import { useEffect, useLayoutEffect, useRef, useState, type JSX } from "react";
import { createPortal } from "react-dom";

export interface MenuItem {
  id: string;
  label: string;
  /** When set the item is disabled and this text is shown beside it. */
  disabledReason?: string;
  danger?: boolean;
  onSelect(): void;
}

/** The gap a menu keeps from the window's edges. */
const EDGE = 8;

/** Where a menu of `size` sits for its anchor: its left edge at `x`, or its right edge there
 *  (`alignRight`), its top at `y`; moved back inside the window (`view`) when it would leave it. */
export function menuPlace(anchor: { x: number; y: number; alignRight: boolean }, size: { width: number; height: number },
  view: { width: number; height: number }): { left: number; top: number } {
  const left = anchor.alignRight ? anchor.x - size.width : anchor.x;
  return {
    left: Math.max(EDGE, Math.min(left, view.width - size.width - EDGE)),
    top: Math.max(EDGE, Math.min(anchor.y, view.height - size.height - EDGE)),
  };
}

/** A "⋯" button that opens a menu of actions under it. `open` opens it at a point (a right-click)
 *  instead. Either way the menu is laid over the page, fixed to the window and kept inside it, so no
 *  box it sits in cuts it off or places it. */
export function ActionMenu({ items, label, open = null, onClose }: {
  items: MenuItem[];
  label: string;
  open?: { x: number; y: number } | null;
  onClose?(): void;
}): JSX.Element {
  // The point the ⋯ button opened the menu at: under the button, the menu's right edge at its right.
  const [local, setLocal] = useState<{ x: number; y: number } | null>(null);
  const wrap = useRef<HTMLSpanElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const shown = local !== null || open != null;
  const [size, setSize] = useState({ width: 0, height: 0 });

  const close = () => {
    setLocal(null);
    onClose?.();
  };

  useEffect(() => {
    if (!shown) return;
    const onDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (!wrap.current?.contains(target) && !menu.current?.contains(target)) close();
    };
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") close(); };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  });
  // The menu's size, read before it is painted, so it is placed inside the window from the start.
  useLayoutEffect(() => {
    const at = menu.current?.getBoundingClientRect();
    if (at && (at.width !== size.width || at.height !== size.height)) setSize({ width: at.width, height: at.height });
  });

  const anchor = local !== null ? { ...local, alignRight: true } : open ? { ...open, alignRight: false } : null;
  const place = anchor && menuPlace(anchor, size, { width: window.innerWidth, height: window.innerHeight });

  return (
    <span ref={wrap} className="relative inline-flex">
      <button type="button" aria-label={label} aria-haspopup="menu" aria-expanded={shown}
        onClick={(e) => {
          if (shown) return close();
          const at = e.currentTarget.getBoundingClientRect();
          setLocal({ x: at.right, y: at.bottom + 4 });
        }}
        className="rounded px-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500">
        ⋯
      </button>
      {place && createPortal(
        <div ref={menu} role="menu" aria-label={label} style={{ position: "fixed", left: place.left, top: place.top }}
          onContextMenu={(e) => {
            e.preventDefault();
            e.stopPropagation();
          }}
          className="z-30 min-w-40 rounded-md border border-zinc-700 bg-zinc-900 py-1 text-sm shadow-lg">
          {items.map((item) => {
            const disabled = item.disabledReason !== undefined;
            return (
              <button key={item.id} type="button" role="menuitem" aria-disabled={disabled}
                onClick={() => {
                  if (disabled) return;
                  close();
                  item.onSelect();
                }}
                className={`block w-full px-3 py-1.5 text-left ${
                  disabled ? "cursor-not-allowed text-zinc-500"
                    : item.danger ? "text-rose-400 hover:bg-zinc-800" : "text-zinc-200 hover:bg-zinc-800"}`}>
                {item.label}
                {disabled && <span className="block text-xs text-zinc-500">{item.disabledReason}</span>}
              </button>
            );
          })}
        </div>, document.body)}
    </span>
  );
}
