import type { JSX, ReactNode } from "react";
import { HelpTip } from "../../components/ui/HelpTip";

/** One Settings section's card: its heading, with its help behind a "?" when it has some, over its content. */
export function SectionCard({ title, help, danger = false, children }: {
  title: string;
  help?: ReactNode;
  /** Reset's rose edge and heading. */
  danger?: boolean;
  children: ReactNode;
}): JSX.Element {
  return (
    <div className={`max-w-3xl bg-zinc-800/40 border rounded-xl p-5 ${danger ? "border-rose-500/20" : "border-zinc-800"}`}>
      <div className="mb-4 flex items-center gap-2">
        <h2 className={`text-xs uppercase tracking-wider ${danger ? "text-rose-400/80" : "text-zinc-500"}`}>{title}</h2>
        {help && <HelpTip label={title}>{help}</HelpTip>}
      </div>
      {children}
    </div>
  );
}
