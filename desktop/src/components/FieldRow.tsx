import { useId, useLayoutEffect, useRef, type JSX, type ReactNode } from "react";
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
  /** The control takes three times the notes' share of the line, for a control made of several
   *  parts, such as the stop strings' picker, editor, Add and Remove. */
  wide?: boolean;
  /** The control, then any message of its own (an error, a check's mark, a hint). A message marked
   *  `data-field-alert` (an error or a warning) is shown in place of the notes; any other shares
   *  the line with them. An element marked `data-field-block` takes a line of its own below. */
  children: ReactNode;
}

/** One field on one line: label and help tip, the control, then muted notes and Reset. Long labels,
 *  notes and messages are cut short with their full text as a tooltip, and the notes and messages
 *  also describe the control (aria-describedby), so its whole text is read with it. An error or a
 *  warning of the control's own shows where the notes were. index.css lays the row out. */
export function FieldRow({ label, labelSuffix, htmlFor, help, descriptionId, meta, reset, wide = false, children }: Props): JSX.Element {
  const metaRef = useRef<HTMLDivElement>(null);
  const controlRef = useRef<HTMLDivElement>(null);
  const metaId = useId();
  // The ids this row added to the control's aria-describedby, to take back when they change.
  const added = useRef<string[]>([]);
  useLayoutEffect(() => {
    const described: string[] = [];
    const meta = metaRef.current;
    if (meta) {
      const title = [...meta.children].map((child) => child.textContent?.trim() ?? "").filter(Boolean).join(" · ");
      if (meta.title !== title) meta.title = title;
      if (title) described.push(meta.id);
    }
    const messages = [...(controlRef.current?.children ?? [])].slice(1) as HTMLElement[];
    messages.forEach((message, index) => {
      if (message.hasAttribute("data-field-block")) return;
      const text = message.textContent?.trim() ?? "";
      // A FullText shows its whole text itself: a second tooltip would lie over it.
      const title = message.querySelector("[data-full-text]") ? "" : text;
      if (message.title !== title) message.title = title;
      if (!text) return;
      if (!message.id) message.id = `${metaId}-message-${index}`;
      described.push(message.id);
    });
    // The control: the element the label names, else the row's first form control.
    const row = controlRef.current;
    const named = htmlFor ? row?.ownerDocument.getElementById(htmlFor) : null;
    const control = named && row?.contains(named) ? named : row?.querySelector("input,select,textarea") ?? null;
    if (!control) return;
    const own = (control.getAttribute("aria-describedby") ?? "").split(/\s+/).filter((id) => id && !added.current.includes(id));
    const ours = described.filter((id) => !own.includes(id));
    added.current = ours;
    const next = [...own, ...ours].join(" ");
    if (next === "") control.removeAttribute("aria-describedby");
    else if (control.getAttribute("aria-describedby") !== next) control.setAttribute("aria-describedby", next);
  });
  return (
    <div data-field-row className="relative flex min-w-0 items-center gap-x-3">
      <div className="flex w-36 shrink-0 items-center gap-1.5">
        <label htmlFor={htmlFor} title={label} className="min-w-0 truncate text-[11px] text-zinc-400">{label}{labelSuffix}</label>
        <HelpTip label={label}>{help}</HelpTip>
      </div>
      <div ref={controlRef} data-field-control className={`flex min-w-[7rem] ${wide ? "flex-[3_1_0%]" : "flex-1 basis-0"} flex-wrap items-center gap-x-2 gap-y-1`}>{children}</div>
      <div ref={metaRef} id={metaId} data-field-meta className="min-w-0 flex-1 basis-0 truncate text-[11px] text-zinc-500">{meta}</div>
      {reset && <div className="shrink-0">{reset}</div>}
      {descriptionId && <span id={descriptionId} className="sr-only">{help}</span>}
    </div>
  );
}
