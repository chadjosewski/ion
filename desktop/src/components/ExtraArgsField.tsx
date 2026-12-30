import { useEffect, useState } from "react";
import { api, type ExtraArgsCheck, type Resplit } from "../api/tauri";
import { formatError } from "../lib/errorText";
import { useShortWindow } from "../lib/shortWindow";
import { FullText } from "./ui/FullText";

export const QUOTING_HINT =
  "Split like a shell command line: quote a value with spaces, and put JSON in single quotes.";

/** A placeholder that shows both kinds of quoting. */
export const EXTRA_ARGS_EXAMPLE =
  `e.g. --chat-template-file "my template.jinja" --chat-template-kwargs '{"reasoning_effort":"low"}'`;

/** The backend's answer for this input, or null while a check is pending. */
function useExtraArgsCheck(text: string) {
  const [result, setResult] = useState<{ text: string } & ({ check: ExtraArgsCheck } | { error: string }) | null>(null);

  useEffect(() => {
    setResult(null);
    if (text.trim() === "") return;
    let current = true;
    api
      .checkExtraArgs(text)
      .then((check) => {
        if (current) setResult({ text, check });
      })
      .catch((e) => {
        if (current) setResult({ text, error: formatError(e, "ion checks these arguments at Start.") });
      });
    return () => {
      current = false;
    };
  }, [text]);

  return result?.text === text ? result : null;
}

interface Props {
  value: string | null | undefined;
  onChange: (value: string | null) => void;
  /** Told when the field starts and stops holding something Start would refuse. */
  onValidity: (name: string, valid: boolean) => void;
  placeholder: string;
  disabled?: boolean;
  /** A launch check finding on this field; shown when the field has no problem of its own. */
  mark?: string | null;
  /** How `mark` is drawn: "error" (the default) in rose, "note" as neutral text (IntField). */
  tone?: "error" | "note";
  /** Leave the quoting hint out because the caller shows it elsewhere, such as in a help tip.
   *  A problem with the arguments still shows. */
  hideHint?: boolean;
  /** Hold each message to two lines (one in a short window), with the whole text on focus: for a
   *  field on a page that does not scroll, outside a FieldRow, which cuts its messages short itself. */
  clamp?: boolean;
  /** The field in Settings, whose arguments count for every setup: say so when they turn on options
   *  ion asks about, on the label's line, or beside the control in a FieldRow, which has the label. */
  everySetup?: boolean;
  /** The label over the field; none in a FieldRow. */
  label?: string;
}

/** What the options ion asks about mean when Settings turn them on. */
function allowsNote(options: string[]): string {
  return `${options.join(", ")} ${options.length === 1 ? "lets" : "let"} models or clients act on this computer, for every setup. `
    + "ion asks once for each setup, and starts none at sign-in without that answer.";
}

/** llama-server extra arguments. Start splits them shell-style, so the field
 *  asks the backend what it would refuse (an unclosed quote, JSON outside
 *  single quotes, a flag ion sets) and says why under it. A saved value is
 *  checked as soon as it shows, so one that worked before quotes counted
 *  (bare JSON) is flagged before a launch fails, and one Start now splits
 *  into other words than at whitespace alone shows both splits. */
export function ExtraArgsField({ value, onChange, onValidity, placeholder, disabled, mark, tone = "error", hideHint, clamp = false, everySetup = false, label }: Props) {
  const text = value ?? "";
  // What the field opened with: the saved value, which may predate quotes counting.
  const [saved] = useState(text);
  const result = useExtraArgsCheck(text);
  const check = result && "check" in result ? result.check : null;
  const validationError = result && "error" in result ? result.error : null;
  const problem = check?.problem ?? null;
  const markedError = !!mark && tone === "error";
  const short = useShortWindow();

  useEffect(() => {
    if (problem === null) return;
    onValidity("extra_args", false);
    return () => onValidity("extra_args", true);
  }, [problem, onValidity]);

  // Settings' own text turns these on for every setup, so its field says what that means.
  const allows = everySetup && !problem && check?.allows?.length ? allowsNote(check.allows) : null;
  const resplit = !problem && text === saved ? check?.resplit : null;
  // Held to its lines, the resplit warning also holds the quoting hint, which then takes no line of its own.
  const joined = clamp && !!resplit;

  // On a page that does not scroll, each message is held to its lines, its whole text on focus.
  const held = (message: string) => (clamp ? <FullText lines={short ? 1 : 2} text={message} /> : message);

  return (
    <>
      {label !== undefined && (
        <div className="mb-1.5 flex items-baseline gap-2 text-[11px] short:mb-0.5">
          <label className="shrink-0 text-zinc-400">{label}</label>
          {allows && <span role="status" className="min-w-0 text-[10px] text-orange-400"><FullText text={allows} /></span>}
        </div>
      )}
      <input
        type="text"
        value={text}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value || null)}
        disabled={disabled}
        aria-invalid={problem !== null || markedError}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs mono disabled:opacity-50 ${
          problem || markedError ? "border-rose-500/50" : "border-zinc-800"
        }`}
      />
      {(problem || (!hideHint && !joined)) && (
        <div data-field-alert={problem ? true : undefined} className={`text-[10px] mt-1 short:mt-0.5 ${problem ? "text-rose-400" : "text-zinc-600"}`}>
          {held(problem ? `These arguments ${problem}` : QUOTING_HINT)}
        </div>
      )}
      {label === undefined && allows && <div role="status" data-field-alert className="text-[10px] text-orange-400"><FullText text={allows} /></div>}
      {validationError && <div data-field-alert className="mt-1 short:mt-0.5 text-[10px] text-orange-400" role="status">{held(`Argument validation unavailable. ${validationError}`)}</div>}
      {!problem && mark && <div data-field-alert={markedError || undefined} className={`text-[10px] mt-1 short:mt-0.5 ${markedError ? "text-rose-400" : "text-zinc-400"}`}>{held(mark)}</div>}
      {resplit && (
        <ResplitWarning subject="this saved value" resplit={resplit} hint={joined && !hideHint ? QUOTING_HINT : null} />
      )}
    </>
  );
}

/** Both splits of a value Start reads otherwise than ion used to. The whole warning is held to one
 *  line, as no page it shows on scrolls: the chips inline, its whole text (each word bracketed) on
 *  focus, with `hint` after it. */
function ResplitWarning({ subject, resplit, hint }: { subject: string; resplit: Resplit; hint: string | null }) {
  const lead = `Start reads ${subject} differently now. It passes:`;
  const middle = "Split at whitespace alone, as ion used to, they were:";
  const close = "Edit them if the old words are what you meant.";
  const bracketed = (words: string[]) => words.map((word) => `[${word}]`).join(" ");
  return (
    <div data-field-block className="min-w-0 text-[10px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded px-2 py-0.5 mt-0.5">
      <FullText lines={1} text={`${lead} ${bracketed(resplit.now)} ${middle} ${bracketed(resplit.before)} ${close}${hint ? ` ${hint}` : ""}`}>
        {lead} <Words words={resplit.now} /> {middle} <Words words={resplit.before} /> {close}{hint && ` ${hint}`}
      </FullText>
    </div>
  );
}

/** One chip per argument, so spaces inside a word show. */
function Words({ words }: { words: string[] }) {
  return words.map((word, i) => (
    <span key={i} className="mono whitespace-pre px-1 mr-1 rounded bg-zinc-900 border border-zinc-800 text-zinc-300">
      {word}
    </span>
  ));
}
