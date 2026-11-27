import { useEffect, useState } from "react";
import { api, type ExtraArgsCheck, type Resplit } from "../api/tauri";

const QUOTING_HINT =
  "Split like a shell command line: quote a value with spaces, and put JSON in single quotes.";

/** A placeholder that shows both kinds of quoting. */
export const EXTRA_ARGS_EXAMPLE =
  `e.g. --alias "Llama 3.3 70B" --chat-template-kwargs '{"enable_thinking":false}'`;

/** The backend's check of `text`: the last answer, or null for a blank value. */
function useExtraArgsCheck(text: string): ExtraArgsCheck | null {
  const [check, setCheck] = useState<ExtraArgsCheck | null>(null);

  useEffect(() => {
    if (text.trim() === "") {
      setCheck(null);
      return;
    }
    let current = true;
    api
      .checkExtraArgs(text)
      .then((c) => {
        if (current) setCheck(c);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [text]);

  return check;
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
}

/** llama-server extra arguments. Start splits them shell-style, so the field
 *  asks the backend what it would refuse (an unclosed quote, JSON outside
 *  single quotes, a flag Herd sets) and says why under it. A saved value is
 *  checked as soon as it shows, so one that worked before quotes counted
 *  (bare JSON) is flagged before a launch fails, and one Start now splits
 *  into other words than at whitespace alone shows both splits. */
export function ExtraArgsField({ value, onChange, onValidity, placeholder, disabled, mark, tone = "error" }: Props) {
  const text = value ?? "";
  // What the field opened with: the saved value, which may predate quotes counting.
  const [saved] = useState(text);
  const check = useExtraArgsCheck(text);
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
      <div className={`text-[10px] mt-1 ${problem ? "text-rose-400" : "text-zinc-600"}`}>
        {problem ? `These arguments ${problem}` : QUOTING_HINT}
      </div>
      {!problem && mark && <div className={`text-[10px] mt-1 ${markedError ? "text-rose-400" : "text-zinc-400"}`}>{mark}</div>}
      {!problem && text === saved && check?.resplit && (
        <ResplitWarning subject="this saved value" resplit={check.resplit} />
      )}
    </>
  );
}

/** A preset's saved extra arguments on its card, when Start would refuse them
 *  or now splits them into other words than at whitespace alone. */
export function PresetExtraArgsNotice({ value }: { value: string }) {
  const check = useExtraArgsCheck(value);
  if (check?.problem) {
    return (
      <div className="text-[10px] text-rose-400 mt-1.5">
        Start refuses this preset's extra arguments: they {check.problem}
      </div>
    );
  }
  if (check?.resplit) {
    return <ResplitWarning subject="this preset's extra arguments" resplit={check.resplit} />;
  }
  return null;
}

/** Both splits of a value Start reads otherwise than Herd used to. */
function ResplitWarning({ subject, resplit }: { subject: string; resplit: Resplit }) {
  return (
    <div className="text-[10px] text-orange-400 bg-orange-500/5 border border-orange-500/20 rounded p-2 mt-1.5 space-y-1">
      <div>Start reads {subject} differently now. It passes:</div>
      <Words words={resplit.now} />
      <div>Split at whitespace alone, as Herd used to, they were:</div>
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
