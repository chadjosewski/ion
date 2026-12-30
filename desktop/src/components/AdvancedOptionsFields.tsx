import { useEffect, useState, type JSX, type ReactNode } from "react";
import { api, type AdvancedCapabilities, type AdvancedOptions, type RecordedPreset } from "../api/tauri";
import { GENERATION_LABELS, generationKeys, placementKeys, REPEATED_TEXT, RUNTIME_LABELS, type GenerationKey, type RuntimeKey } from "../lib/fieldLabels";
import { FieldRow } from "./FieldRow";
import { IntField, type IntBounds } from "./IntField";
import { PlacementFields } from "./PlacementFields";
import { FullText } from "./ui/FullText";
import { ValueOrigin } from "./ValueOrigin";

type Key = keyof AdvancedOptions;
interface Field {
  key: Key;
  label: string;
  bounds?: IntBounds;
  help: string;
}

const I32_MAX = 2147483647;
const U32_MAX = 4294967295;
const probability = { min: 0, max: 1, allowFraction: true, float32: true };
const nonnegative = { min: 0, max: 3.4028234663852886e38, allowFraction: true, float32: true };
const signedFloat = { ...nonnegative, min: -nonnegative.max };
const repeatPenalty = { ...nonnegative, min: 2 ** -128 + 2 ** -149 };
const machineDependent = new Set<Key>([
  "batch_size", "ubatch_size", "flash_attention", "cache_type_k", "cache_type_v",
  "cache_ram_mib", "parallel", "kv_unified", "kv_unified_per_slot", "load_mode", "split_mode", "cpu_moe", "n_cpu_moe",
]);
/** The thinking limit's help. An engine build without a Thinking switch (`hasSwitch`) is not sent to
 *  it, and one that takes only -1 and 0 (`onlyOffOrNone`) uses 0 as that switch. */
function limitHelp(hasSwitch: boolean, onlyOffOrNone: boolean): string {
  const zero = `0 should end thinking at once, but some models ignore it or think in their answer instead${hasSwitch ? "; to avoid thinking, set Thinking to Off, or this to 1 if the model ignores Off" : ""}.`;
  return onlyOffOrNone
    ? "This engine build takes only 0 or -1 here. 0 asks the model not to think. Some older builds follow 0 only with --jinja in Extra arguments. -1 is no limit. Blank changes nothing: the engine sets no limit. It does nothing for a model that cannot think, and some models think even with 0. Clients can override this per request."
    : `The most tokens the model may think for before it must answer. It does nothing for a model that does not think. Blank changes nothing: the engine sets no limit. -1 is no limit. ${zero} Thinking also counts towards Max tokens. Clients can override this per request.`;
}

/** Each Runtime and Generation field's help and bounds; its label and place come from fieldLabels. */
const specs: Record<RuntimeKey | GenerationKey, Omit<Field, "key" | "label">> = {
  batch_size: { help: "Tokens processed together during prompt evaluation.", bounds: { min: 1, max: I32_MAX } },
  ubatch_size: { help: "Tokens processed in each physical micro-batch.", bounds: { min: 1, max: I32_MAX } },
  flash_attention: { help: "Attention implementation used while processing tokens." },
  cache_type_k: { help: "Storage format for cached attention keys." },
  cache_type_v: { help: "Storage format for cached attention values." },
  cache_ram_mib: { help: "Memory available for cached prompts, in MiB. Use -1 for unlimited cache memory.", bounds: { min: -1, max: I32_MAX } },
  context_checkpoints: { help: "Maximum context checkpoints retained for prompt reuse. Zero or negative values disable checkpoints.", bounds: { min: -2147483648, max: I32_MAX } },
  parallel: { help: "Concurrent slots. Negative values select automatic concurrency; the usual automatic value is -1.", bounds: { min: -2147483648, max: I32_MAX, excludeZero: true } },
  kv_unified: { help: "Shares the context cache across conversations. Automatic slot selection can enable this even when Off is requested." },
  kv_unified_per_slot: { help: "Maximum context for each conversation. Positive values cap each slot; zero or negative values leave this cap unset. Actual capacity also depends on the context pool and model.", bounds: { min: -2147483648, max: I32_MAX } },
  split_mode: { help: "How model work is split across devices." },
  n_cpu_moe: { help: "Place expert weights within the first N model layers on the CPU.", bounds: { min: 0, max: 512 } },
  cpu_moe: { help: "Keep mixture-of-experts weights on the CPU. Leaving this unset inherits existing settings; it does not force GPU placement." },
  load_mode: { help: "How model weights are read into memory." },
  spec_type: { help: "On can make answers that repeat text of the conversation faster, such as code copied with one change: the engine guesses the next words from text it has seen, and the model checks them. Other answers gain nothing, and can be slower, by up to half, while another request on the server repeats text. It takes more memory, more so with several parallel slots. Blank changes nothing. While the server runs, Observed request values on Live says whether the engine uses it." },
  temperature: { help: "Controls randomness. Lower values make output more predictable.", bounds: nonnegative },
  top_p: { help: "Keeps likely tokens up to this combined probability.", bounds: probability },
  top_k: { help: "Limits sampling to this many likely tokens. Zero disables this limit.", bounds: { min: 0, max: I32_MAX } },
  min_p: { help: "Filters tokens relative to the most likely token.", bounds: probability },
  repeat_penalty: { help: "Adjusts repeated tokens. Must be greater than zero. One leaves them unchanged.", bounds: repeatPenalty },
  presence_penalty: { help: "Adjusts a token's score when it has already appeared. Positive values discourage reuse; negative values encourage it.", bounds: signedFloat },
  frequency_penalty: { help: "Adjusts a token's score according to how often it appears. Positive values discourage repetition; negative values encourage it.", bounds: signedFloat },
  seed: { help: "Random seed for sampling. Use -1 for a random seed.", bounds: { min: -1, max: U32_MAX } },
  max_tokens: { help: "Default output token limit. Clients can override it per request.", bounds: { min: -1, max: I32_MAX } },
  stop_strings: { help: "Stop generation when one of these exact strings appears. Spaces and line breaks are preserved. Clients can override these defaults." },
  reasoning: { help: "Some models think before they answer. The answer can be better, but it takes more time and tokens. On or Off asks the model to think or not. It does nothing for a model that cannot think, and some models think even when Off. Blank leaves it to the engine, which lets a model that can think do so. Clients can override this per request." },
  reasoning_budget: { help: limitHelp(true, false), bounds: { min: -1, max: I32_MAX } },
};
/** The fields only llama.cpp has. An engine build without the option has no row for it, unless a value
 *  is set, which can then only be cleared. Their help is ion's own: the engine's assumes its flags. */
const llamaKeys: ReadonlySet<Key> = new Set<Key>(["reasoning", "reasoning_budget", "spec_type"]);

/** A saved value as a disabled field shows it. */
function savedText(key: Key, current: AdvancedOptions[Key] | null): string | number {
  if (key === "spec_type" && current === REPEATED_TEXT) return "On";
  if (typeof current === "boolean") return current ? "On" : "Off";
  return Array.isArray(current) ? current.join(", ") : current ?? "";
}

/** What a thinking limit does beside the Thinking choice when that is not what the two fields seem to
 *  say. The words that matter come first: a narrow panel cuts the rest until the note has the focus. */
function limitNote({ reasoning, reasoning_budget: limit }: AdvancedOptions): string | null {
  if (limit === undefined) return null;
  if (reasoning === "off") return "Unused with Off, unless a model thinks anyway.";
  if (limit !== 0) return null;
  return reasoning === "on" ? "Contradicts On: 0 asks to end thinking at once." : "Use Off instead: some models ignore 0.";
}

const groups: { title: string; fields: Field[] }[] = [
  { title: "Runtime", fields: RUNTIME_LABELS.map(([key, label]) => ({ key, label, ...specs[key] })) },
  { title: "Generation", fields: GENERATION_LABELS.map(([key, label]) => ({ key, label, ...specs[key] })) },
];

interface Props {
  value?: AdvancedOptions | null;
  onChange: (value: AdvancedOptions | null) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  preset?: RecordedPreset | null;
  sourcePending?: boolean;
  presetSelected?: boolean;
  /** The engine is llama.cpp: the rows only it has keep their place while its options are read. */
  llama?: boolean;
}
export type AdvancedFieldsProps = Props;

type Details = Awaited<ReturnType<typeof api.getAdvancedDetails>>;

/** Whether `key` belongs to the shown group; with no group, to any. Runtime includes placement. */
const inGroup = (title: string | null, key: Key) => title === null
  || (title === "Generation" ? generationKeys.has(key) : title === "Placement" ? placementKeys.has(key) : !generationKeys.has(key));

/** The engine's supported options and their metadata, read once `enabled` (by default when the
 *  fields appear), and read again, with resets forgotten, when `reload` changes. One state can
 *  serve the Runtime, Generation and Placement fields together, so they share one read. */
export function useAdvanced({ value, onChange, onValidity }: Props, { enabled = true, reload = "" }: { enabled?: boolean; reload?: string } = {}) {
  const [resetCounts, setResetCounts] = useState<Partial<Record<Key, number>>>({});
  const [capabilities, setCapabilities] = useState<AdvancedCapabilities | null>(null);
  const [details, setDetails] = useState<Details>({});
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const [loaded, setLoaded] = useState(reload);
  if (loaded !== reload) {
    setLoaded(reload);
    setResetCounts({});
    setCapabilities(null);
    setDetails({});
    setError(false);
  }
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    setError(false);
    Promise.all([api.getAdvancedCapabilities(), api.getAdvancedDetails()]).then(([fields, metadata]) => {
      if (active) {
        setCapabilities(fields);
        setDetails(metadata);
      }
    }).catch(() => {
      if (active) setError(true);
    });
    return () => { active = false; };
  }, [attempt, enabled, reload]);

  function change(key: Key, next: string | number | boolean | string[] | number[] | null) {
    const fields = { ...value };
    if (next === null) delete fields[key];
    else Object.assign(fields, { [key]: next });
    onChange(Object.keys(fields).length ? fields : null);
  }

  function reset(key: Key) {
    onValidity(`advanced-${key}`, true);
    setResetCounts(counts => ({ ...counts, [key]: (counts[key] ?? 0) + 1 }));
    change(key, null);
  }

  return { capabilities, details, error, retry: () => setAttempt(n => n + 1), resetCounts, change, reset };
}
type Advanced = ReturnType<typeof useAdvanced>;
export type AdvancedState = Advanced;

/** A state the caller shares between field groups; without one, the fields read their own. */
type Shared = { advanced?: AdvancedState };

/** The shared state, or the fields' own, which reads only when no state is shared. */
function useShared(shared: AdvancedState | undefined, props: Props): AdvancedState {
  const own = useAdvanced(props, { enabled: shared === undefined });
  return shared ?? own;
}

/** What blocks the fields: options this engine cannot use, a failed read, or the read in flight. With
 *  `aside` it takes no height of its own: it stands at the right of the group's title, its text cut
 *  short there when it must be, and whole on focus. */
function Status({ advanced, title, props, aside = false }: { advanced: Advanced; title: string | null; props: Props; aside?: boolean }): JSX.Element {
  const { value, onChange, onValidity, disabled } = props;
  const asideClass = aside ? "absolute right-0 top-0 flex max-w-[65%] items-baseline gap-2" : "";
  const line = (text: string) => (aside ? <FullText text={text} /> : <>{text}{" "}</>);
  const { capabilities, error, retry } = advanced;
  const unsupported = value && capabilities
    ? (Object.keys(value) as Key[]).filter(key => !Object.hasOwn(capabilities, key) && inGroup(title, key))
    : [];
  return (
    <>
      {unsupported.length > 0 && (
        <div className={`text-xs text-orange-300 ${asideClass}`}>
          {line("This setup contains options the current engine cannot use.")}
          <button type="button" disabled={disabled} className={`underline ${aside ? "shrink-0" : ""}`} onClick={() => {
            const remaining = { ...value };
            for (const key of unsupported) {
              delete remaining[key];
              onValidity(`advanced-${key}`, true);
            }
            onChange(Object.keys(remaining).length ? remaining : null);
          }}>Clear unsupported overrides</button>
        </div>
      )}
      {error ? (
        <div className={`text-xs text-zinc-400 ${asideClass}`} role="status">
          {line("Could not read the engine’s supported options.")}
          <button type="button" className={`underline ${aside ? "shrink-0" : ""}`} onClick={retry}>Retry</button>
        </div>
      ) : !capabilities && (
        <p className={`text-xs text-zinc-400 ${aside ? "absolute right-0 top-0" : ""}`} role="status">Reading supported options…</p>
      )}
    </>
  );
}

const CONTROL = "w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-1.5 text-xs";

/** Extra help for a field, after its description. */
function extraHelp(key: Key): string | null {
  switch (key) {
    case "split_mode": return "Row and tensor modes depend on engine capabilities and measured resource coverage. Selecting a mode does not establish that the model fits.";
    case "n_cpu_moe": return "N counts model layers, not MoE layers. Blank inherits existing settings; zero does not undo inherited CPU placement. Check and Start verify positive N against the model’s layer count. This does not establish memory fit.";
    case "cpu_moe": return "Enable only. Reset inherits existing settings; it does not force GPU placement. CPU placement still needs sufficient memory.";
    case "kv_unified": return "Automatic slot selection can enable the unified cache even when Off is requested.";
    default: return null;
  }
}

/** Stop strings, one at a time: a picker names which string of how many the editor shows, so the
 *  row is as high for no string as for twenty. A string keeps its spaces and line breaks. */
function StopStrings({ id, label, describedBy, value, disabled, onChange }: {
  id: string; label: string; describedBy: string; value: string[]; disabled?: boolean; onChange(next: string[]): void;
}): JSX.Element {
  const [chosen, setChosen] = useState(0);
  const at = Math.min(chosen, Math.max(value.length - 1, 0));
  const shown = value.length > 0;
  return (
    <div id={id} role="group" aria-label={label} aria-describedby={describedBy} className="flex min-w-0 items-center gap-2">
      <select aria-label="Stop string shown" value={shown ? at : ""} disabled={disabled || !shown}
        onChange={event => setChosen(Number(event.currentTarget.value))}
        className="min-w-0 shrink rounded-lg border border-zinc-800 bg-zinc-900 px-1 py-1 short:h-6 short:py-0 text-[11px] text-zinc-300 disabled:opacity-50">
        {shown ? value.map((_, index) => <option key={index} value={index}>{`String ${index + 1} of ${value.length}`}</option>)
          : <option value="">No strings</option>}
      </select>
      <textarea aria-label={shown ? `Stop string ${at + 1}` : "Stop string"} rows={1} value={shown ? value[at] : ""}
        placeholder={shown ? undefined : "None"} disabled={disabled || !shown}
        onInput={event => onChange(value.map((stop, index) => index === at ? event.currentTarget.value : stop))}
        className="min-w-[3rem] flex-1 resize-none rounded-lg border border-zinc-800 bg-zinc-900 px-2 py-1 short:h-6 short:py-[3px] text-xs leading-4 disabled:opacity-50" />
      <button type="button" disabled={disabled} aria-label="Add stop string" title="Add stop string"
        onClick={() => { onChange([...value, ""]); setChosen(value.length); }}
        className="shrink-0 text-[11px] text-zinc-400 underline disabled:opacity-50">Add</button>
      <button type="button" disabled={disabled || !shown} aria-label={`Remove stop string ${at + 1}`} title={`Remove stop string ${at + 1}`}
        onClick={() => { onChange(value.filter((_, index) => index !== at)); setChosen(Math.max(at - 1, 0)); }}
        className="shrink-0 text-[11px] text-zinc-400 underline disabled:opacity-50">Remove</button>
    </div>
  );
}

function Group({ title, advanced, props }: { title: "Runtime" | "Generation"; advanced: Advanced; props: Props }): JSX.Element {
  const { value, onValidity, disabled, preset, sourcePending, presetSelected, llama = false } = props;
  const { capabilities, details, resetCounts, change, reset } = advanced;
  const fields = groups.find(group => group.title === title)!.fields;
  return (
    <fieldset className="grid items-start gap-x-6 gap-y-1 short:gap-y-px @4xl:grid-cols-2">
      <legend className="mb-1.5 short:mb-0 text-xs text-zinc-300">
        {title} · needs restart
        {title === "Generation" && <span className="ml-2 text-[11px] text-zinc-400">Server defaults; clients can supply their own in each request.</span>}
      </legend>
      {fields.map(({ key, label, bounds, help }) => {
        const id = `advanced-${key}`;
        const current = value?.[key];
        // Until the engine answers, the rows show as disabled blanks so the layout holds still.
        const known = capabilities !== null;
        const supported = known && Object.hasOwn(capabilities, key);
        const llamaOnly = llamaKeys.has(key);
        const hasSwitch = !known || Object.hasOwn(capabilities, "reasoning");
        const note = key === "reasoning_budget" && hasSwitch ? limitNote(value ?? {}) : null;
        // The only limits an older build takes; none are named by one that takes any.
        const limits = key === "reasoning_budget" ? (capabilities?.[key] ?? []).map(Number) : [];
        const range = bounds && limits.length > 0 ? { ...bounds, min: Math.min(...limits), max: Math.max(...limits) } : bounds;
        const own = key === "reasoning_budget" ? limitHelp(hasSwitch, limits.length > 0) : help;
        if (llamaOnly && current == null && !(known ? supported : llama)) return null;
        const descriptionId = `${id}-help`;
        const helpText: ReactNode = !known ? own
          : supported ? ((!llamaOnly && details[key]?.description) || own)
          : key === "n_cpu_moe" ? "Unavailable for this engine build; support or build qualification has not been established." : "The selected engine does not advertise support for this setting.";
        const extra = supported ? extraHelp(key) : null;
        const tip = extra ? <>{helpText}<br /><br />{extra}</> : helpText;
        const control = !known || !supported ? (
          <input id={id} value={savedText(key, current)} disabled readOnly aria-describedby={descriptionId}
            className={`${CONTROL} opacity-50`} />
        ) : key === "stop_strings" ? (
          <StopStrings key={resetCounts[key] ?? 0} id={id} label={label} describedBy={descriptionId} value={value?.stop_strings ?? []}
            disabled={disabled} onChange={next => change(key, next)} />
        ) : key === "cpu_moe" ? (
          <select id={id} aria-describedby={descriptionId} value={current == null ? "" : String(current)} disabled={disabled}
            onChange={event => change(key, event.currentTarget.value === "true" ? true : null)}
            className={CONTROL}>
            <option value="">Inherit (no override)</option>
            <option value="true">Enable CPU MoE weights</option>
            {current === false && <option value="false" disabled>Off (unsupported)</option>}
          </select>
        ) : key === "kv_unified" ? (
          <select id={id} aria-describedby={descriptionId} value={current === undefined ? "" : String(current)} disabled={disabled}
            onChange={event => change(key, event.currentTarget.value === "" ? null : event.currentTarget.value === "true")}
            className={CONTROL}>
            <option value="">No preset override</option>
            <option value="true">On</option>
            <option value="false">Off</option>
          </select>
        ) : key === "reasoning" ? (
          <select id={id} aria-describedby={descriptionId} value={value?.reasoning ?? ""} disabled={disabled}
            onChange={event => change(key, event.currentTarget.value || null)}
            className={CONTROL}>
            <option value="">No preset override</option>
            {value?.reasoning && !["on", "off"].includes(value.reasoning) && (
              <option value={value.reasoning} disabled>{value.reasoning === "auto" ? "Auto (same as no override)" : `${value.reasoning} (unavailable)`}</option>
            )}
            <option value="on">On</option>
            <option value="off">Off</option>
          </select>
        ) : key === "spec_type" ? (
          <select id={id} aria-describedby={descriptionId} value={value?.spec_type ?? ""} disabled={disabled}
            onChange={event => change(key, event.currentTarget.value || null)}
            className={`${CONTROL} max-h-[30px]`}>{/* as high as a text field, so Runtime keeps its height */}
            <option value="">No preset override</option>
            {value?.spec_type && value.spec_type !== REPEATED_TEXT && (
              <option value={value.spec_type} disabled>{value.spec_type} (unavailable)</option>
            )}
            <option value={REPEATED_TEXT}>On</option>
          </select>
        ) : range ? (
          <IntField key={resetCounts[key] ?? 0} id={id} name={id} describedBy={descriptionId} bounds={range} value={typeof current === "number" ? current : null}
            onChange={next => change(key, next)} onValidity={onValidity} disabled={disabled}
            mark={note} tone="note" clamp={llamaOnly}
            placeholder="No preset override" />
        ) : (
          <select id={id} aria-describedby={descriptionId} value={typeof current === "string" || typeof current === "number" ? current : ""} disabled={disabled}
            onChange={event => change(key, event.currentTarget.value || null)}
            className={CONTROL}>
            <option value="">No preset override</option>
            {typeof current === "string" && current && !capabilities[key]?.includes(current) && (
              <option value={current} disabled>{current} (unavailable)</option>
            )}
            {capabilities[key]?.map(option => <option key={option} value={option}>{option}</option>)}
          </select>
        );
        return (
          <FieldRow key={key} label={label} htmlFor={id} help={tip} descriptionId={known && !supported ? undefined : descriptionId}
            wide={(key === "stop_strings" && supported) || note !== null}
            meta={known && <>
              {!supported && <span id={descriptionId}>{helpText}</span>}
              {machineDependent.has(key) && <span>machine dependent</span>}
              {supported && <span>Engine default: {details[key]?.server_default ?? "unavailable"}</span>}
              <ValueOrigin field={`advanced/${key}`} configured={current != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />
            </>}
            reset={known && (
              <button type="button" aria-label={`Reset ${label} override`} title={`Reset ${label} override`} disabled={disabled}
                onClick={() => reset(key)} className="text-[11px] text-zinc-400 underline disabled:opacity-50">
                Reset
              </button>
            )}>
            {control}
          </FieldRow>
        );
      })}
    </fieldset>
  );
}

/** The Runtime group, with device placement unless `placement` is false (a panel that shows
 *  placement on its own). */
export function RuntimeFields({ advanced: shared, placement = true, ...props }: AdvancedFieldsProps & Shared & { placement?: boolean }): JSX.Element {
  const advanced = useShared(shared, props);
  return <RuntimeBody advanced={advanced} props={props} placement={placement} />;
}

function RuntimeBody({ advanced, props, status = true, placement = true }: { advanced: Advanced; props: Props; status?: boolean; placement?: boolean }): JSX.Element {
  return (
    <div className="relative space-y-3 short:space-y-1">
      {status && <Status advanced={advanced} title="Runtime" props={props} aside />}
      <Group title="Runtime" advanced={advanced} props={props} />
      {placement && <Placement advanced={advanced} props={props} />}
    </div>
  );
}

function Placement({ advanced, props }: { advanced: Advanced; props: Props }): JSX.Element | null {
  const { value, onChange, onValidity, disabled, preset, sourcePending, presetSelected } = props;
  if (!advanced.capabilities) return null;
  return (
    <PlacementFields value={value} onChange={onChange} onValidity={onValidity} disabled={disabled}
      capabilities={advanced.capabilities} details={advanced.details} preset={preset} sourcePending={sourcePending} presetSelected={presetSelected} />
  );
}

/** Device placement on its own, once the engine's supported options are known. */
export function PlacementGroupFields({ advanced: shared, ...props }: AdvancedFieldsProps & Shared): JSX.Element {
  const advanced = useShared(shared, props);
  return (
    <div className="space-y-3">
      <Status advanced={advanced} title="Placement" props={props} />
      <Placement advanced={advanced} props={props} />
    </div>
  );
}

/** The Generation group: server defaults for sampling and output. */
export function GenerationFields({ advanced: shared, ...props }: AdvancedFieldsProps & Shared): JSX.Element {
  const advanced = useShared(shared, props);
  return <GenerationBody advanced={advanced} props={props} />;
}

function GenerationBody({ advanced, props, status = true }: { advanced: Advanced; props: Props; status?: boolean }): JSX.Element {
  return (
    <div className="space-y-3 short:space-y-1">
      {status && <Status advanced={advanced} title="Generation" props={props} />}
      <Group title="Generation" advanced={advanced} props={props} />
    </div>
  );
}

/** Both groups together. */
export function AdvancedOptionsFields(props: AdvancedFieldsProps): JSX.Element {
  const advanced = useAdvanced(props);
  return (
    <div className="space-y-4 border-t border-zinc-800 pt-3">
      <Status advanced={advanced} title={null} props={props} />
      <RuntimeBody advanced={advanced} props={props} status={false} />
      <GenerationBody advanced={advanced} props={props} status={false} />
    </div>
  );
}
