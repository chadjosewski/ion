import { useEffect, useState } from "react";
import { api, type ExtraArgsCheck, type Resplit } from "../api/tauri";
import { formatError } from "../lib/errorText";

export const QUOTING_HINT =
  "Split like a shell command line: quote a value with spaces, and put JSON in single quotes.";

/** A placeholder that shows both kinds of quoting. */
export const EXTRA_ARGS_EXAMPLE =
  `e.g. --alias "Llama 3.3 70B" --chat-template-kwargs '{"enable_thinking":false}'`;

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
        if (current) setResult({ text, error: formatError(e, "Ion checks these arguments at Start.") });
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
}

/** llama-server extra arguments. Start splits them shell-style, so the field
 *  asks the backend what it would refuse (an unclosed quote, JSON outside
 *  single quotes, a flag Ion sets) and says why under it. A saved value is
 *  checked as soon as it shows, so one that worked before quotes counted
 *  (bare JSON) is flagged before a launch fails, and one Start now splits
 *  into other words than at whitespace alone shows both splits. */
export function ExtraArgsField({ value, onChange, onValidity, placeholder, disabled, mark, tone = "error", hideHint }: Props) {
  const text = value ?? "";
  // What the field opened with: the saved value, which may predate quotes counting.
  const [saved] = useState(text);
  const result = useExtraArgsCheck(text);
  const check = result && "check" in result ? result.check : null;
  const validationError = result && "error" in result ? result.error : null;
  const problem = check?.problem ?? null;
  const markedError = !!mark && tone === "error";

  useEffect(() => {
    if (problem === null) return;
    onValidity("extra_args", false);
    return () => onValidity("extra_args", true);
  }, [problem, onValidity]);

  return (
    <>
      <input
        type="text"
        value={text}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value || null)}
        disabled={disabled}
        aria-invalid={problem !== null || markedError}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 text-xs mono disabled:opacity-50 ${
          problem || markedError ? "border-rose-500/50" : "border-zinc-800"
        }`}
      />
      {(problem || !hideHint) && (
        <div data-field-alert={problem ? true : undefined} className={`text-[10px] mt-1 ${problem ? "text-rose-400" : "text-zinc-600"}`}>
          {problem ? `These arguments ${problem}` : QUOTING_HINT}
        </div>
      )}
      {validationError && <div data-field-alert className="mt-1 text-[10px] text-orange-400" role="status">Argument validation unavailable. {validationError}</div>}
      {!problem && mark && <div data-field-alert={markedError || undefined} className={`text-[10px] mt-1 ${markedError ? "text-rose-400" : "text-zinc-400"}`}>{mark}</div>}
      {!problem && text === saved && check?.resplit && (
        <ResplitWarning subject="this saved value" resplit={check.resplit} />
      )}
    </>
  );
}

/** Both splits of a value Start reads otherwise than Ion used to. */
function ResplitWarning({ subject, resplit }: { subject: string; resplit: Resplit }) {
  return (
    <div data-field-block className="text-[10px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mt-1.5 space-y-1">
      <div>Start reads {subject} differently now. It passes:</div>
      <Words words={resplit.now} />
      <div>Split at whitespace alone, as Ion used to, they were:</div>
      <Words words={resplit.before} />
      <div>Edit them if the old words are what you meant.</div>
    </div>
  );
}

/** One chip per argument, so spaces inside a word show. */
function Words({ words }: { words: string[] }) {
  return (
    <div className="flex flex-wrap gap-1">
      {words.map((word, i) => (
        <span
          key={i}
          className="mono whitespace-pre px-1 rounded bg-zinc-900 border border-zinc-800 text-zinc-300"
        >
          {word}
        </span>
      ))}
    </div>
  );
}
