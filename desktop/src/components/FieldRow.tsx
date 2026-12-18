import { useLayoutEffect, useRef, type JSX, type ReactNode } from "react";
import { HelpTip } from "./ui/HelpTip";

interface Props {
  /** The visible label text; also names the help tip. */
  label: string;
  /** Extra text after the label inside the label element. */
  labelSuffix?: ReactNode;
  /** The input's id, for the label's htmlFor. */
  htmlFor?: string;
  /** What used to be the help paragraph; shown in the tip. */
  help: ReactNode;
  /** When set, `help` is also kept in the page for screen readers under this id, so the input
   *  can name it in aria-describedby. */
  descriptionId?: string;
  /** Muted notes after the control: engine default, override source. One line, truncated, with
   *  the full text as its tooltip; a message of the control's own takes its place. */
  meta?: ReactNode;
  /** The row's Reset button, kept visible after the notes whatever they show. */
  reset?: ReactNode;
  /** The control, then any message of its own (an error, a check's mark, a hint), shown in place of
   *  the notes; an element marked `data-field-block` takes a line of its own below instead. */
  children: ReactNode;
}

/** One field on one line: label and help tip, the control, then muted notes and Reset. Long labels
 *  and notes are cut short with their full text as a tooltip; a control's own message (an error,
 *  a check's mark, a hint) shows where the notes were. index.css lays the row out. */
export function FieldRow({ label, labelSuffix, htmlFor, help, descriptionId, meta, reset, children }: Props): JSX.Element {
  const metaRef = useRef<HTMLDivElement>(null);
  const controlRef = useRef<HTMLDivElement>(null);
  // The notes and the control's messages are cut to one line; their whole text is the tooltip.
  useLayoutEffect(() => {
    const meta = metaRef.current;
    if (meta) {
      const title = [...meta.children].map((child) => child.textContent?.trim() ?? "").filter(Boolean).join(" · ");
      if (meta.title !== title) meta.title = title;
    }
    for (const message of [...(controlRef.current?.children ?? [])].slice(1)) {
      const title = message.textContent?.trim() ?? "";
      if (!(message as HTMLElement).hasAttribute("data-field-block") && (message as HTMLElement).title !== title) (message as HTMLElement).title = title;
    }
  });
  return (
    <div data-field-row className="relative flex min-w-0 items-center gap-x-3">
      <div className="flex w-36 shrink-0 items-center gap-1.5">
        <label htmlFor={htmlFor} title={label} className="min-w-0 truncate text-[11px] text-zinc-400">{label}{labelSuffix}</label>
        <HelpTip label={label}>{help}</HelpTip>
      </div>
      <div ref={controlRef} data-field-control className="flex min-w-[7rem] flex-1 basis-0 flex-wrap items-center gap-x-2 gap-y-1">{children}</div>
      <div ref={metaRef} data-field-meta className="min-w-0 flex-1 basis-0 truncate text-[11px] text-zinc-500">{meta}</div>
      {reset && <div className="shrink-0">{reset}</div>}
      {descriptionId && <span id={descriptionId} className="sr-only">{help}</span>}
    </div>
  );
}
