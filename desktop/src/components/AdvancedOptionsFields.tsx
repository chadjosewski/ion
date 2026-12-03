import { useEffect, useState } from "react";
import { api, type AdvancedCapabilities, type AdvancedOptions } from "../api/tauri";
import { IntField, type IntBounds } from "./IntField";

type Key = keyof AdvancedOptions;
interface Field {
  key: Key;
  label: string;
  bounds?: IntBounds;
}

const I32_MAX = 2147483647;
const U32_MAX = 4294967295;
const probability = { min: 0, max: 1, allowFraction: true };
const nonnegative = { min: 0, max: 3.4028234663852886e38, allowFraction: true };
const groups: { title: string; fields: Field[] }[] = [
  {
    title: "Runtime",
    fields: [
      { key: "batch_size", label: "Batch size", bounds: { min: 1, max: I32_MAX } },
      { key: "ubatch_size", label: "Micro-batch size", bounds: { min: 1, max: I32_MAX } },
      { key: "flash_attention", label: "Flash attention" },
      { key: "cache_type_k", label: "K cache type" },
      { key: "cache_type_v", label: "V cache type" },
      { key: "parallel", label: "Parallel slots", bounds: { min: -1, max: I32_MAX, excludeZero: true } },
      { key: "load_mode", label: "Load mode" },
    ],
  },
  {
    title: "Sampling defaults",
    fields: [
      { key: "temperature", label: "Temperature", bounds: nonnegative },
      { key: "top_p", label: "Top P", bounds: probability },
      { key: "top_k", label: "Top K", bounds: { min: 0, max: I32_MAX } },
      { key: "min_p", label: "Min P", bounds: probability },
      { key: "repeat_penalty", label: "Repeat penalty", bounds: nonnegative },
      { key: "seed", label: "Seed", bounds: { min: -1, max: U32_MAX } },
      { key: "max_tokens", label: "Max tokens", bounds: { min: -1, max: I32_MAX } },
    ],
  },
];

interface Props {
  value?: AdvancedOptions | null;
  onChange: (value: AdvancedOptions | null) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
}

export function AdvancedOptionsFields({ value, onChange, onValidity, disabled }: Props) {
  const [requested, setRequested] = useState(false);
  const [capabilities, setCapabilities] = useState<AdvancedCapabilities | null>(null);
  const [error, setError] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (!requested) return;
    let active = true;
    setError(false);
    api.getAdvancedCapabilities().then((fields) => {
      if (active) setCapabilities(fields);
    }).catch(() => {
      if (active) setError(true);
    });
    return () => { active = false; };
  }, [requested, attempt]);

  function change(key: Key, next: string | number | null) {
    const fields = { ...value };
    if (next === null) delete fields[key];
    else Object.assign(fields, { [key]: next });
    onChange(Object.keys(fields).length ? fields : null);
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
            for (const key of unsupported) delete remaining[key];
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
      ) : Object.keys(capabilities).length === 0 ? (
        <p className="mt-3 text-xs text-zinc-400">No supported advanced options found for this engine.</p>
      ) : (
        groups.map(({ title, fields }) => {
          const supported = fields.filter(({ key }) => Object.hasOwn(capabilities, key));
          if (!supported.length) return null;
          return (
            <fieldset key={title} className="mt-3" disabled={disabled}>
              <legend className="mb-2 text-xs text-zinc-300">{title}</legend>
              <div className="grid grid-cols-2 gap-3">
                {supported.map(({ key, label, bounds }) => {
                  const id = `advanced-${key}`;
                  const current = value?.[key];
                  return (
                    <div key={key}>
                      <label htmlFor={id} className="mb-1.5 block text-[11px] text-zinc-400">{label}</label>
                      {bounds ? (
                        <IntField id={id} name={id} bounds={bounds} value={typeof current === "number" ? current : null}
                          onChange={next => change(key, next)} onValidity={onValidity} disabled={disabled}
                          placeholder="No preset override" />
                      ) : (
                        <select id={id} value={current ?? ""} disabled={disabled}
                          onChange={event => change(key, event.currentTarget.value || null)}
                          className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs">
                          <option value="">No preset override</option>
                          {typeof current === "string" && current && !capabilities[key]?.includes(current) && (
                            <option value={current} disabled>{current} (unavailable)</option>
                          )}
                          {capabilities[key]?.map(option => <option key={option} value={option}>{option}</option>)}
                        </select>
                      )}
                    </div>
                  );
                })}
              </div>
            </fieldset>
          );
        })
      )}
    </details>
  );
}
