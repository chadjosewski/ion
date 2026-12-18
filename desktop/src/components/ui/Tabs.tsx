import { useId, type JSX, type KeyboardEvent, type ReactNode } from "react";

/** `mark`: why a tab wants attention, such as an invalid value on it. The tab shows a "!" after its
 *  label and says the reason in its name. */
export function Tabs<T extends string>({ tabs, active, onChange, children }: {
  tabs: { id: T; label: string; mark?: string }[];
  active: T;
  onChange(id: T): void;
  children: ReactNode;
}): JSX.Element {
  const base = useId();
  const index = Math.max(0, tabs.findIndex((t) => t.id === active));

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    let next = index;
    if (event.key === "ArrowRight") next = (index + 1) % tabs.length;
    else if (event.key === "ArrowLeft") next = (index - 1 + tabs.length) % tabs.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = tabs.length - 1;
    else return;
    event.preventDefault();
    onChange(tabs[next].id);
    document.getElementById(`${base}-tab-${tabs[next].id}`)?.focus();
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div role="tablist" onKeyDown={onKeyDown} className="flex shrink-0 gap-1 border-b border-zinc-800">
        {tabs.map((tab) => {
          const selected = tab.id === active;
          return (
            <button key={tab.id} id={`${base}-tab-${tab.id}`} type="button" role="tab"
              aria-selected={selected} aria-controls={`${base}-panel`} tabIndex={selected ? 0 : -1}
              aria-label={tab.mark ? `${tab.label} (${tab.mark})` : undefined} title={tab.mark}
              onClick={() => onChange(tab.id)}
              className={`-mb-px border-b-2 px-3 py-1.5 text-sm transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-sky-500 ${
                selected ? "border-sky-500 text-sky-300" : "border-transparent text-zinc-400 hover:text-zinc-200"}`}>
              {tab.label}
              {tab.mark && <span aria-hidden className="ml-1 font-semibold text-rose-400">!</span>}
            </button>
          );
        })}
      </div>
      <div role="tabpanel" id={`${base}-panel`} aria-labelledby={`${base}-tab-${active}`} className="min-h-0 flex-1">
        {children}
      </div>
    </div>
  );
}
