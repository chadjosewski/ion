import type { JSX, ReactNode } from "react";
import { HelpTip } from "../../components/ui/HelpTip";

/** One Settings section's card: its heading, with its help behind a "?" when it has some, and its
 *  action at the heading's end, over its content. */
export function SectionCard({ title, help, action, danger = false, children }: {
  title: string;
  help?: ReactNode;
  /** The section's own button, such as Save defaults: on the heading's line, so content that grows
   *  never pushes it out of the window. */
  action?: ReactNode;
  /** Reset's rose edge and heading. */
  danger?: boolean;
  children: ReactNode;
}): JSX.Element {
  return (
    <div className={`max-w-3xl bg-zinc-800/40 border rounded-xl p-4 short:p-3 ${danger ? "border-rose-500/20" : "border-zinc-800"}`}>
      <div className="mb-3 flex items-center gap-2 short:mb-1.5">
        <h2 className={`text-xs uppercase tracking-wider ${danger ? "text-rose-400/80" : "text-zinc-500"}`}>{title}</h2>
        {help && <HelpTip label={title}>{help}</HelpTip>}
        {action && <div className="ml-auto shrink-0">{action}</div>}
      </div>
      {children}
    </div>
  );
}
