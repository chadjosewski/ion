import { useEffect } from "react";
import { MODEL_NAME_LABEL } from "../lib/fieldLabels";
import type { AdvancedFieldsProps, AdvancedState } from "./AdvancedOptionsFields";
import { FieldRow } from "./FieldRow";
import { FullText } from "./ui/FullText";
import { ValueOrigin } from "./ValueOrigin";

const KEY = "model_alias";
const ID = `advanced-${KEY}`;

/** Why clients would not get `name` as the one name it is, or null: ion-llm-core's rule
 *  (engine/model_name.rs). The spaces around a name are dropped. */
export function modelNameProblem(name: string): string | null {
  const kept = name.trim();
  if (kept.includes(",")) return "The engine reads a comma as the start of another name. Remove the comma.";
  if (/\p{Cc}/u.test(kept)) return "The name holds a tab or another control character. Remove the character.";
  return null;
}

/** The name clients see for the model, on Basics, for llama.cpp. An engine that takes no name has
 *  no row, unless a name is set, which can then only be cleared. `advanced` is the panel's read of
 *  the engine's options; while it is under way the row stands disabled, so the rows hold still. */
export function ModelNameField({ value, onValidity, disabled, preset, sourcePending, presetSelected, advanced, mark, tone = "error" }: AdvancedFieldsProps & {
  advanced: AdvancedState;
  /** A launch check finding on this field; shown when the name has no problem of its own. */
  mark?: string;
  /** How `mark` is drawn (IntField). */
  tone?: "error" | "note";
}) {
  const { capabilities, error, retry, change, reset } = advanced;
  const name = value?.[KEY] ?? "";
  const supported = capabilities !== null && Object.hasOwn(capabilities, KEY);
  const problem = supported ? modelNameProblem(name) : null;

  useEffect(() => {
    if (problem === null) return;
    onValidity(ID, false);
    return () => onValidity(ID, true);
  }, [problem, onValidity]);

  if (capabilities !== null && !supported && name === "") return null;
  const refusal = problem ?? (capabilities !== null && !supported ? "This engine cannot give the model a name. Reset the field." : null);
  const failed = capabilities === null && error ? "Could not read the engine’s supported options." : null;
  const message = refusal ?? failed ?? mark ?? null;
  const marked = refusal !== null || (failed === null && !!mark && tone === "error");
  const action = "text-[11px] text-zinc-400 underline disabled:opacity-50";
  return (
    <FieldRow label={MODEL_NAME_LABEL} htmlFor={ID} wide={message !== null && !marked}
      help="The name clients see for this model. Blank shows them the model file’s path, with its folders."
      meta={<ValueOrigin field={`advanced/${KEY}`} configured={name !== ""} preset={preset} pending={sourcePending} presetSelected={presetSelected} />}
      reset={failed !== null ? <button type="button" onClick={retry} className={action}>Retry</button>
        : name !== "" && <button type="button" aria-label={`Reset ${MODEL_NAME_LABEL}`} disabled={disabled} onClick={() => reset(KEY)} className={action}>Reset</button>}>
      <input
        id={ID}
        type="text"
        value={name}
        title={name || undefined}
        placeholder="the file’s path"
        onChange={(e) => change(KEY, e.target.value || null)}
        onBlur={() => { if (name !== name.trim()) change(KEY, name.trim() || null); }}
        disabled={disabled || !supported}
        aria-invalid={marked}
        className={`w-full bg-zinc-900 border rounded-lg px-3 py-2 short:py-1 text-xs mono disabled:opacity-50 ${marked ? "border-rose-500/50" : "border-zinc-800"}`}
      />
      {message !== null && (
        <div data-field-alert={marked || undefined} className={marked ? "text-rose-400" : "text-zinc-400"}>
          <FullText text={message} stop="cut" />
        </div>
      )}
    </FieldRow>
  );
}
