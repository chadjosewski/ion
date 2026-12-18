import type { JSX, ReactNode } from "react";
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
  /** Muted text after the control: engine default, override source, Reset. */
  meta?: ReactNode;
  /** The control, with any message under it. */
  children: ReactNode;
}

/** One field on one row: label and help tip, the control, then muted notes. */
export function FieldRow({ label, labelSuffix, htmlFor, help, descriptionId, meta, children }: Props): JSX.Element {
  return (
    <div data-field-row className="flex flex-wrap items-start gap-x-3 gap-y-1">
      <div className="flex w-52 shrink-0 items-center gap-1.5 pt-1.5">
        <label htmlFor={htmlFor} className="text-[11px] text-zinc-400">{label}{labelSuffix}</label>
        <HelpTip label={label}>{help}</HelpTip>
      </div>
      <div className="min-w-[10rem] flex-1">{children}</div>
      {meta && <div className="flex flex-wrap items-center gap-x-2 pt-1.5 text-[11px] text-zinc-500 [&>p]:mt-0">{meta}</div>}
      {descriptionId && <span id={descriptionId} className="sr-only">{help}</span>}
    </div>
  );
}
