import { useEffect, useState } from "react";
import { api } from "../api/tauri";

const QUOTING_HINT =
  "Split like a shell command line: quote a value with spaces, and put JSON in single quotes.";

/** A placeholder that shows both kinds of quoting. */
export const EXTRA_ARGS_EXAMPLE =
  `e.g. --alias "Llama 3.3 70B" --chat-template-kwargs '{"enable_thinking":false}'`;

interface Props {
  value: string | null | undefined;
  onChange: (value: string | null) => void;
  /** Told when the field starts and stops holding something Start would refuse. */
  onValidity: (name: string, valid: boolean) => void;
  placeholder: string;
  disabled?: boolean;
}

/** llama-server extra arguments. Start splits them shell-style, so the field
 *  asks the backend what it would refuse (an unclosed quote, JSON outside
 *  single quotes, a flag Herd sets) and says why under it. A saved value is
 *  checked as soon as it shows, so one that worked before quotes counted
 *  (bare JSON) is flagged before a launch fails. */
export function ExtraArgsField({ value, onChange, onValidity, placeholder, disabled }: Props) {
  const text = value ?? "";
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (text.trim() === "") {
      setProblem(null);
      return;
    }
    let current = true;
    api
      .checkExtraArgs(text)
      .then((p) => {
        if (current) setProblem(p);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [text]);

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
        aria-invalid={problem !== null}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 text-xs mono disabled:opacity-50 ${
          problem ? "border-rose-500/50" : "border-zinc-800"
        }`}
      />
      <div className={`text-[10px] mt-1 ${problem ? "text-rose-400" : "text-zinc-600"}`}>
        {problem ?? QUOTING_HINT}
      </div>
    </>
  );
}
