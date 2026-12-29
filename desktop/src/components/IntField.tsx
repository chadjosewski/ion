import { useCallback, useEffect, useState } from "react";
import { FullText } from "./ui/FullText";

/** Blank means "unset" unless `required`. Whole numbers are the default. */
export interface IntBounds {
  min: number;
  max: number;
  required?: boolean;
  allowFraction?: boolean;
  float32?: boolean;
  excludeZero?: boolean;
}

// llama.cpp reads its integer flags with std::stoi, so stay within an int.
const INT_MAX = 2147483647;

export const PORT: IntBounds = { min: 1, max: 65535, required: true };
/** 0 makes llama.cpp take the context size from the model. */
export const CTX_SIZE: IntBounds = { min: 0, max: INT_MAX };
/** 0 keeps every layer on the CPU. */
export const GPU_LAYERS: IntBounds = { min: 0, max: INT_MAX };
export const THREADS: IntBounds = { min: 1, max: INT_MAX };

const NOT_WHOLE = "Whole numbers only";

/** Why `value` cannot be saved, or null when it can. */
function boundsError(value: number | null, { min, max, required, allowFraction, excludeZero, float32 }: IntBounds): string | null {
  if (value === null) return required ? "Required" : null;
  if (!Number.isFinite(value)) return "Enter a finite number";
  if (float32 && value !== 0 && Math.fround(value) === 0) return "Value is too small for this engine";
  if (excludeZero && value === 0) return "Use −1 or a positive number";
  if (!allowFraction && !Number.isInteger(value)) return NOT_WHOLE;
  if (value < min) return `At least ${min}`;
  if (value > max) return `At most ${max}`;
  return null;
}

function parse(text: string): number | null {
  return text.trim() === "" ? null : Number(text);
}

function format(value: number | null): string {
  return value === null ? "" : String(value);
}

interface Props {
  /** Passed to onValidity; unique within the form. */
  name: string;
  bounds: IntBounds;
  value: number | null;
  /** Gets only values within `bounds` (null for a blank optional field). */
  onChange: (value: number | null) => void;
  /** Told when the field starts and stops holding something it cannot save. */
  onValidity: (name: string, valid: boolean) => void;
  placeholder?: string;
  disabled?: boolean;
  /** A launch check finding on this field; shown when the field has no error of its own. */
  mark?: string | null;
  /** How `mark` is drawn: "error" (the default) in rose and marking the field invalid, "note" as
   *  neutral text, for a finding of a decision that does not refuse for good (`markTone`). */
  tone?: "error" | "note";
  /** The input's id, for a label's htmlFor. */
  id?: string;
  /** Id of the element that describes the input. */
  describedBy?: string;
  /** Hold the message to one line, its whole text on focus: for a page that does not scroll. */
  clamp?: boolean;
}

/** Keeps the draft locally and passes only valid numbers or an optional blank to the caller. */
export function IntField({ name, bounds, value, onChange, onValidity, placeholder, disabled, mark, tone = "error", id, describedBy, clamp = false }: Props) {
  const [text, setText] = useState(() => format(value));
  const [error, setError] = useState(() => boundsError(value, bounds));
  const [shown, setShown] = useState(value);

  // A value set elsewhere (a preset launch, a resync) replaces the text.
  if (value !== shown) {
    setShown(value);
    if (value !== parse(text)) {
      setText(format(value));
      setError(boundsError(value, bounds));
    }
  }

  useEffect(() => {
    if (error === null) return;
    onValidity(name, false);
    return () => onValidity(name, true);
  }, [name, error, onValidity]);

  // onInput, not onChange: a number input reports "" for text it cannot read,
  // such as "12-", and React skips onChange while the value stays "".
  const handleInput = (e: React.FormEvent<HTMLInputElement>) => {
    const input = e.currentTarget;
    const next = input.value;
    const problem = input.validity.badInput ? (bounds.allowFraction ? "Enter a number" : NOT_WHOLE) : boundsError(parse(next), bounds);
    setText(next);
    setError(problem);
    if (problem === null) onChange(parse(next));
  };

  const message = error ?? (mark || null);
  // The field's own error always reads as one; a mark only in the error tone.
  const invalid = error !== null || (!!mark && tone === "error");
  // With an id, the message under the field also describes the input.
  const messageId = id && message !== null ? `${id}-message` : undefined;
  const described = [describedBy, messageId].filter(Boolean).join(" ") || undefined;
  return (
    <>
      <input
        id={id}
        aria-describedby={described}
        type="number"
        min={bounds.min}
        max={bounds.max}
        step={bounds.allowFraction ? "any" : 1}
        required={bounds.required}
        value={text}
        placeholder={placeholder}
        onInput={handleInput}
        disabled={disabled}
        aria-invalid={invalid}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs mono disabled:opacity-50 ${
          invalid ? "border-rose-500/50" : "border-zinc-800"
        }`}
      />
      {message !== null && (
        <div id={messageId} data-field-alert={invalid || undefined} className={`text-[10px] mt-1 short:mt-0.5 ${invalid ? "text-rose-400" : "text-zinc-400"}`}>
          {clamp ? <FullText text={message} stop="cut" /> : message}
        </div>
      )}
    </>
  );
}

/** Whether any IntField of a form holds something it cannot save, the onValidity callback those
 *  fields report to, and the names of the fields that do. */
export function useInvalidFields(): [boolean, (name: string, valid: boolean) => void, ReadonlySet<string>] {
  const [invalid, setInvalid] = useState<ReadonlySet<string>>(() => new Set());
  const report = useCallback((name: string, valid: boolean) => {
    setInvalid((cur) => {
      if (cur.has(name) !== valid) return cur;
      const next = new Set(cur);
      if (valid) next.delete(name);
      else next.add(name);
      return next;
    });
  }, []);
  return [invalid.size > 0, report, invalid];
}
