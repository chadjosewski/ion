import { useEffect, useState } from "react";
import { api, type AdvancedCapabilities, type AdvancedOptions, type RecordedPreset } from "../api/tauri";
import { IntField, type IntBounds } from "./IntField";
import { PlacementFields } from "./PlacementFields";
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
const groups: { title: string; fields: Field[] }[] = [
  {
    title: "Runtime",
    fields: [
      { key: "batch_size", help: "Tokens processed together during prompt evaluation.", label: "Batch size", bounds: { min: 1, max: I32_MAX } },
      { key: "ubatch_size", help: "Tokens processed in each physical micro-batch.", label: "Micro-batch size", bounds: { min: 1, max: I32_MAX } },
      { key: "flash_attention", help: "Attention implementation used while processing tokens.", label: "Flash attention" },
      { key: "cache_type_k", help: "Storage format for cached attention keys.", label: "K cache type" },
      { key: "cache_type_v", help: "Storage format for cached attention values.", label: "V cache type" },
      { key: "cache_ram_mib", help: "Memory available for cached prompts, in MiB. Use -1 for unlimited cache memory.", label: "Prompt cache memory (MiB)", bounds: { min: -1, max: I32_MAX } },
      { key: "context_checkpoints", help: "Maximum context checkpoints retained for prompt reuse. Zero or negative values disable checkpoints.", label: "Context checkpoints", bounds: { min: -2147483648, max: I32_MAX } },
      { key: "parallel", help: "Concurrent slots. Negative values select automatic concurrency; the usual automatic value is -1.", label: "Parallel slots", bounds: { min: -2147483648, max: I32_MAX, excludeZero: true } },
      { key: "kv_unified", help: "Shares the context cache across conversations. Automatic slot selection can enable this even when Off is requested.", label: "Unified context cache" },
      { key: "kv_unified_per_slot", help: "Maximum context for each conversation. Positive values cap each slot; zero or negative values leave this cap unset. Actual capacity also depends on the context pool and model.", label: "Context per slot", bounds: { min: -2147483648, max: I32_MAX } },
      { key: "split_mode", help: "How model work is split across devices.", label: "Split mode" },
      { key: "n_cpu_moe", help: "Place expert weights within the first N model layers on the CPU.", label: "CPU expert placement: first N layers", bounds: { min: 0, max: 512 } },
      { key: "cpu_moe", help: "Keep mixture-of-experts weights on the CPU. Leaving this unset inherits existing settings; it does not force GPU placement.", label: "CPU MoE weights" },
      { key: "load_mode", help: "How model weights are read into memory.", label: "Load mode" },
    ],
  },
  {
    title: "Generation",
    fields: [
      { key: "temperature", help: "Controls randomness. Lower values make output more predictable.", label: "Temperature", bounds: nonnegative },
      { key: "top_p", help: "Keeps likely tokens up to this combined probability.", label: "Top P", bounds: probability },
      { key: "top_k", help: "Limits sampling to this many likely tokens. Zero disables this limit.", label: "Top K", bounds: { min: 0, max: I32_MAX } },
      { key: "min_p", help: "Filters tokens relative to the most likely token.", label: "Min P", bounds: probability },
      { key: "repeat_penalty", help: "Adjusts repeated tokens. Must be greater than zero. One leaves them unchanged.", label: "Repeat penalty", bounds: repeatPenalty },
      { key: "presence_penalty", help: "Adjusts a token's score when it has already appeared. Positive values discourage reuse; negative values encourage it.", label: "Presence penalty", bounds: signedFloat },
      { key: "frequency_penalty", help: "Adjusts a token's score according to how often it appears. Positive values discourage repetition; negative values encourage it.", label: "Frequency penalty", bounds: signedFloat },
      { key: "seed", help: "Random seed for sampling. Use -1 for a random seed.", label: "Seed", bounds: { min: -1, max: U32_MAX } },
      { key: "max_tokens", help: "Default output token limit. Clients can override it per request.", label: "Max tokens", bounds: { min: -1, max: I32_MAX } },
      { key: "stop_strings", help: "Stop generation when one of these exact strings appears. Spaces and line breaks are preserved. Clients can override these defaults.", label: "Stop strings" },
    ],
  },
];

interface Props {
  value?: AdvancedOptions | null;
  onChange: (value: AdvancedOptions | null) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  preset?: RecordedPreset | null;
  sourcePending?: boolean;
  presetSelected?: boolean;
}

export function AdvancedOptionsFields({ value, onChange, onValidity, disabled, preset, sourcePending, presetSelected }: Props) {
  const [resetCounts, setResetCounts] = useState<Partial<Record<Key, number>>>({});
  const [requested, setRequested] = useState(false);
  const [capabilities, setCapabilities] = useState<AdvancedCapabilities | null>(null);
  const [details, setDetails] = useState<Awaited<ReturnType<typeof api.getAdvancedDetails>>>({});
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (!requested) return;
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
  }, [requested, attempt]);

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

  const unsupported = value && capabilities
    ? (Object.keys(value) as Key[]).filter(key => !Object.hasOwn(capabilities, key))
    : [];

  return (
    <details className="border-t border-zinc-800 pt-3"
      onToggle={(event) => { if (event.currentTarget.open) setRequested(true); }}>
      <summary className="cursor-pointer text-xs text-zinc-300">Advanced</summary>
      {unsupported.length > 0 && (
        <div className="mt-3 text-xs text-orange-300">
          This setup contains options the current engine cannot use.{" "}
          <button type="button" disabled={disabled} className="underline" onClick={() => {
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
        <div className="mt-3 text-xs text-zinc-400" role="status">
          Could not read the engine’s supported options.{" "}
          <button type="button" className="underline" onClick={() => setAttempt(n => n + 1)}>Retry</button>
        </div>
      ) : !capabilities ? (
        <p className="mt-3 text-xs text-zinc-400" role="status">Reading supported options…</p>
      ) : (
        <>
        {groups.map(({ title, fields }) => {
          return (
            <fieldset key={title} className="mt-3" disabled={disabled}>
              <legend className="mb-2 text-xs text-zinc-300">{title} · needs restart</legend>
              {title === "Generation" && <p className="mb-2 text-[11px] text-zinc-400">Server defaults. Clients can supply their own values in each request.</p>}
              <div className="grid grid-cols-2 gap-3">
                {fields.map(({ key, label, bounds, help }) => {
                  const id = `advanced-${key}`;
                  const current = value?.[key];
                  const supported = Object.hasOwn(capabilities, key);
                  const descriptionId = `${id}-help`;
                  return (
                    <div key={key}>
                      <label htmlFor={id} className="mb-1.5 block text-[11px] text-zinc-400">
                        {label}{machineDependent.has(key) && <span className="text-zinc-500"> · machine dependent</span>}
                      </label>
                      {!supported ? (
                        <input id={id} value={typeof current === "boolean" ? (current ? "On" : "Off") : Array.isArray(current) ? current.join(", ") : current ?? ""} disabled readOnly aria-describedby={descriptionId}
                          className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs opacity-50" />
                      ) : key === "stop_strings" ? (
                        <div id={id} role="group" aria-label={label} aria-describedby={descriptionId}>
                          {(value?.stop_strings ?? []).map((stop, index, stops) => (
                            <div key={index} className="mb-2 flex items-start gap-2">
                              <textarea aria-label={`Stop string ${index + 1}`} value={stop} disabled={disabled}
                                onInput={event => change(key, stops.map((value, at) => at === index ? event.currentTarget.value : value))}
                                className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs" />
                              <button type="button" disabled={disabled} aria-label={`Remove stop string ${index + 1}`}
                                onClick={() => change(key, stops.filter((_, at) => at !== index))}
                                className="text-xs text-zinc-400 underline">Remove</button>
                            </div>
                          ))}
                          <button type="button" disabled={disabled}
                            onClick={() => change(key, [...(value?.stop_strings ?? []), ""])}
                            className="text-xs text-zinc-400 underline">Add stop string</button>
                        </div>
                      ) : key === "cpu_moe" ? (
                        <select id={id} aria-describedby={descriptionId} value={current == null ? "" : String(current)} disabled={disabled}
                          onChange={event => change(key, event.currentTarget.value === "true" ? true : null)}
                          className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs">
                          <option value="">Inherit (no override)</option>
                          <option value="true">Enable CPU MoE weights</option>
                          {current === false && <option value="false" disabled>Off (unsupported)</option>}
                        </select>
                      ) : key === "kv_unified" ? (
                        <select id={id} aria-describedby={descriptionId} value={current === undefined ? "" : String(current)} disabled={disabled}
                          onChange={event => change(key, event.currentTarget.value === "" ? null : event.currentTarget.value === "true")}
                          className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs">
                          <option value="">No preset override</option>
                          <option value="true">On</option>
                          <option value="false">Off</option>
                        </select>
                      ) : bounds ? (
                        <IntField key={resetCounts[key] ?? 0} id={id} name={id} describedBy={descriptionId} bounds={bounds} value={typeof current === "number" ? current : null}
                          onChange={next => change(key, next)} onValidity={onValidity} disabled={disabled}
                          placeholder="No preset override" />
                      ) : (
                        <select id={id} aria-describedby={descriptionId} value={typeof current === "string" || typeof current === "number" ? current : ""} disabled={disabled}
                          onChange={event => change(key, event.currentTarget.value || null)}
                          className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs">
                          <option value="">No preset override</option>
                          {typeof current === "string" && current && !capabilities[key]?.includes(current) && (
                            <option value={current} disabled>{current} (unavailable)</option>
                          )}
                          {capabilities[key]?.map(option => <option key={option} value={option}>{option}</option>)}
                        </select>
                      )}
                      <p id={descriptionId} className="mt-1 text-[11px] text-zinc-400">
                        {supported ? (details[key]?.description || help) : key === "n_cpu_moe" ? "Unavailable for this engine build; support or build qualification has not been established." : "The selected engine does not advertise support for this setting."}
                      </p>
                      {supported && key === "split_mode" && <p className="mt-1 text-[11px] text-zinc-400">
                        Row and tensor modes depend on engine capabilities and measured resource coverage. Selecting a mode does not establish that the model fits.
                      </p>}
                      {supported && key === "n_cpu_moe" && <p className="mt-1 text-[11px] text-zinc-400">
                        N counts model layers, not MoE layers. Blank inherits existing settings; zero does not undo inherited CPU placement. Check and Start verify positive N against the model’s layer count. This does not establish memory fit.
                      </p>}
                      {supported && key === "cpu_moe" && <p className="mt-1 text-[11px] text-zinc-400">
                        Enable only. Reset inherits existing settings; it does not force GPU placement. CPU placement still needs sufficient memory.
                      </p>}
                      {supported && key === "kv_unified" && <p className="mt-1 text-[11px] text-zinc-400">
                        Automatic slot selection can enable the unified cache even when Off is requested.
                      </p>}
                      {supported && <p className="mt-1 text-[11px] text-zinc-500">
                        Engine default: {details[key]?.server_default ?? "unavailable"}
                      </p>}
                      <ValueOrigin field={`advanced/${key}`} configured={current != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />
                      <button type="button" aria-label={`Reset ${label} override`} disabled={disabled}
                        onClick={() => reset(key)} className="mt-1 text-[11px] text-zinc-400 underline">
                        Reset override
                      </button>
                    </div>
                  );
                })}
                {title === "Runtime" && (
                  <div>
                    <label htmlFor="advanced-draft-model" className="mb-1.5 block text-[11px] text-zinc-400">Draft model</label>
                    <input id="advanced-draft-model" value="Unavailable" disabled readOnly aria-describedby="advanced-draft-model-help"
                      className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs opacity-50" />
                    <p id="advanced-draft-model-help" className="mt-1 text-[11px] text-zinc-400">
                      Herd cannot yet verify that the target and draft models are compatible and have enough memory to run together.
                    </p>
                  </div>
                )}
              </div>
            </fieldset>
          );
        })}
        <PlacementFields value={value} onChange={onChange} onValidity={onValidity} disabled={disabled}
          capabilities={capabilities} details={details} preset={preset} sourcePending={sourcePending} presetSelected={presetSelected} />
        </>
      )}
    </details>
  );
}
