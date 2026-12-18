import { useEffect, useRef, useState, type JSX } from "react";

export interface MenuItem {
  id: string;
  label: string;
  /** When set the item is disabled and this text is shown beside it. */
  disabledReason?: string;
  danger?: boolean;
  onSelect(): void;
}

/** A "⋯" button that opens a menu of actions under it. `open` opens it at a point (a right-click)
 *  instead. Either way the menu is fixed to the window, so no box it sits in cuts it off. */
export function ActionMenu({ items, label, open = null, onClose }: {
  items: MenuItem[];
  label: string;
  open?: { x: number; y: number } | null;
  onClose?(): void;
}): JSX.Element {
  // Where the menu the ⋯ button opened sits: its right edge and top, from the window's.
  const [local, setLocal] = useState<{ right: number; top: number } | null>(null);
  const wrap = useRef<HTMLSpanElement>(null);
  const shown = local !== null || open != null;

  const close = () => {
    setLocal(null);
    onClose?.();
  };

  useEffect(() => {
    if (!shown) return;
    const onDown = (e: MouseEvent) => { if (!wrap.current?.contains(e.target as Node)) close(); };
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") close(); };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  });

  const placement = local !== null
    ? { position: "fixed" as const, right: local.right, top: local.top }
    : open ? { position: "fixed" as const, left: open.x, top: open.y } : undefined;

  return (
    <span ref={wrap} className="relative inline-flex">
      <button type="button" aria-label={label} aria-haspopup="menu" aria-expanded={shown}
        onClick={(e) => {
          if (shown) return close();
          const at = e.currentTarget.getBoundingClientRect();
          setLocal({ right: window.innerWidth - at.right, top: at.bottom + 4 });
        }}
        className="rounded px-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500">
        ⋯
      </button>
      {shown && (
        <div role="menu" aria-label={label} style={placement}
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
        </div>
      )}
    </span>
  );
}
