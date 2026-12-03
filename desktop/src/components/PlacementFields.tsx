import { useEffect, useState } from "react";
import { api, type AdvancedCapabilities, type AdvancedDetails, type AdvancedOptions, type EngineDevice, type RecordedPreset } from "../api/tauri";
import { IntField } from "./IntField";
import { ValueOrigin } from "./ValueOrigin";

const INPUT = "w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs";
const BUTTON = "text-xs text-zinc-400 underline disabled:opacity-50";

function weights(text: string): { value: number[] | null; error: string | null } {
  if (!text.trim()) return { value: null, error: null };
  const parts = text.split(",").map(part => part.trim());
  if (parts.length > 15) return { value: null, error: "Use at most 15 weights." };
  let sum = 0;
  const values: number[] = [];
  for (const part of parts) {
    const value = Number(part);
    const rounded = Math.fround(value);
    if (!/^[+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i.test(part) || !Number.isFinite(rounded) || value < 0 || (value !== 0 && rounded === 0)) {
      return { value: null, error: "Use comma-separated nonnegative numbers representable by the engine." };
    }
    sum = Math.fround(sum + rounded);
    if (!Number.isFinite(sum)) return { value: null, error: "The combined weights are too large for the engine." };
    values.push(value);
  }
  return { value: values, error: null };
}

function TensorWeights({ value, onChange, onValidity, disabled }: {
  value?: number[]; onChange: (value: number[] | null) => void;
  onValidity: (name: string, valid: boolean) => void; disabled?: boolean;
}) {
  const saved = value?.join(", ") ?? "";
  const [shown, setShown] = useState(saved);
  const [text, setText] = useState(saved);
  if (saved !== shown) { setShown(saved); setText(saved); }
  const parsed = weights(text);
  useEffect(() => {
    onValidity("advanced-tensor_split", parsed.error === null);
    return () => onValidity("advanced-tensor_split", true);
  }, [parsed.error, onValidity]);
  return <>
    <input id="advanced-tensor_split" className={INPUT} value={text} disabled={disabled}
      aria-invalid={parsed.error !== null} aria-describedby="advanced-tensor_split-help advanced-tensor_split-error"
      placeholder="Inherit (no override)" onInput={event => {
        const next = event.currentTarget.value;
        setText(next);
        const result = weights(next);
        if (!result.error) onChange(result.value);
      }} />
    <p id="advanced-tensor_split-error" className="text-xs text-rose-400">{parsed.error}</p>
  </>;
}

interface Props {
  value?: AdvancedOptions | null;
  onChange: (value: AdvancedOptions | null) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  capabilities: AdvancedCapabilities;
  details: AdvancedDetails;
  preset?: RecordedPreset | null;
  sourcePending?: boolean;
  presetSelected?: boolean;
}

export function PlacementFields({ value, onChange, onValidity, disabled, capabilities, details, preset, sourcePending, presetSelected }: Props) {
  const [open, setOpen] = useState(false);
  const [requested, setRequested] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [inventory, setInventory] = useState<EngineDevice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [resetWeights, setResetWeights] = useState(0);
  const [resetMain, setResetMain] = useState(0);
  const devicesSupported = Object.hasOwn(capabilities, "devices");
  useEffect(() => {
    if (!open || !devicesSupported) return;
    let current = true;
    setInventory(null);
    setError(null);
    api.getEngineDevices().then(answer => { if (current) setInventory(answer.devices); })
      .catch(() => { if (current) setError("Could not read engine devices. Saved selections are retained; refresh to retry."); });
    return () => { current = false; };
  }, [open, refresh, devicesSupported]);
  const selected = value?.devices;
  const cpuOnly = selected?.length === 1 && selected[0] === "none";
  const change = (key: "devices" | "tensor_split" | "main_gpu", next: string[] | number[] | number | null) => {
    const fields = { ...value };
    if (next === null) delete fields[key];
    else Object.assign(fields, { [key]: next });
    onChange(Object.keys(fields).length ? fields : null);
  };
  const origin = (key: "devices" | "tensor_split" | "main_gpu") => <ValueOrigin field={`advanced/${key}`}
    configured={value?.[key] != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />;
  const supported = (key: keyof AdvancedOptions) => Object.hasOwn(capabilities, key);
  const metadata = (key: keyof AdvancedOptions) => <p className="text-[11px] text-zinc-500">
    {supported(key) ? `Engine default: ${details[key]?.server_default ?? "unavailable"}` : "Unavailable for this engine build; support or build qualification has not been established."}
  </p>;
  return <details className="mt-3 border-t border-zinc-800 pt-3" onToggle={event => {
    setOpen(event.currentTarget.open);
    if (event.currentTarget.open) setRequested(true);
  }}>
    <summary className="cursor-pointer text-xs text-zinc-300">Device placement · machine dependent · needs restart</summary>
    {requested && <div className="mt-3 space-y-4 text-xs text-zinc-400">
      <p>These are engine device names. Their order determines placement indices; operating-system GPU numbers are not interchangeable. Device discovery does not establish memory fit.</p>
      <div>
        <p>Ordered devices</p>
        {devicesSupported && <button type="button" className={BUTTON} disabled={disabled} onClick={() => { setInventory(null); setError(null); setRefresh(n => n + 1); }}>Refresh engine devices</button>}
        {devicesSupported && !inventory && !error && <p role="status">Reading engine devices…</p>}
        {error && <p role="status">{error}</p>}
        {inventory?.length === 0 && <p>The engine reported no GPU devices.</p>}
        {selected == null && <p>Inherited device selection; no ordered override.</p>}
        {cpuOnly ? <p>CPU only (none)</p> : <ol>
          {selected?.map((name, index) => <li key={`${index}:${name}`}>
            <span>Index {index}: {name}{inventory && !inventory.some(device => device.name === name) ? " (unavailable in this inventory)" : ""}</span>{" "}
            <button type="button" className={BUTTON} disabled={disabled || !devicesSupported || index === 0} aria-label={`Move ${name} earlier`} onClick={() => {
              const next = [...selected]; [next[index - 1], next[index]] = [next[index], next[index - 1]]; change("devices", next);
            }}>Earlier</button>{" "}
            <button type="button" className={BUTTON} disabled={disabled || !devicesSupported || index === selected.length - 1} aria-label={`Move ${name} later`} onClick={() => {
              const next = [...selected]; [next[index], next[index + 1]] = [next[index + 1], next[index]]; change("devices", next);
            }}>Later</button>{" "}
            <button type="button" className={BUTTON} disabled={disabled} aria-label={`Remove ${name}`} onClick={() => {
              const next = selected.filter((_, at) => at !== index); change("devices", next.length ? next : null);
            }}>Remove</button>
          </li>)}
        </ol>}
        <label htmlFor="advanced-devices">Add engine device</label>
        <select id="advanced-devices" className={INPUT} value="" disabled={disabled || !devicesSupported || inventory === null} onChange={event => {
          const name = event.currentTarget.value;
          if (inventory?.some(device => device.name === name)) change("devices", [...(cpuOnly ? [] : selected ?? []), name]);
        }}>
          <option value="">Choose a device to append</option>
          {inventory?.filter(device => !selected?.includes(device.name)).map(device => <option key={device.name} value={device.name}>{device.name}{device.description ? ` — ${device.description}` : ""}</option>)}
        </select>
        <button type="button" className={BUTTON} disabled={disabled || !devicesSupported} onClick={() => change("devices", ["none"])}>Use CPU only</button>{" "}
        <button type="button" className={BUTTON} disabled={disabled} onClick={() => change("devices", null)}>Reset devices override</button>
        {metadata("devices")}{origin("devices")}
      </div>
      <div>
        <label htmlFor="advanced-tensor_split">Tensor split weights</label>
        <TensorWeights key={resetWeights} value={value?.tensor_split} disabled={disabled || !supported("tensor_split")}
          onChange={next => change("tensor_split", next)} onValidity={onValidity} />
        <p id="advanced-tensor_split-help">Comma-separated weights in the effective device order, up to 15. All zeros select automatic distribution. Select an explicit device list here or supply one through engine options; the launch check verifies the effective count.</p>
        {metadata("tensor_split")}{origin("tensor_split")}
        <button type="button" className={BUTTON} disabled={disabled} onClick={() => { setResetWeights(n => n + 1); onValidity("advanced-tensor_split", true); change("tensor_split", null); }}>Reset tensor split override</button>
      </div>
      <div>
        <label htmlFor="advanced-main_gpu">Main GPU index</label>
        <IntField key={resetMain} id="advanced-main_gpu" name="advanced-main_gpu" value={value?.main_gpu ?? null}
          bounds={{ min: -2147483648, max: 2147483647 }} disabled={disabled || !supported("main_gpu")}
          describedBy="advanced-main_gpu-help" placeholder="Inherit (no override)" onValidity={onValidity} onChange={next => change("main_gpu", next)} />
        <p id="advanced-main_gpu-help">Index into the effective ordered engine-device list. Negative values select CPU placement in split mode none. Mode and device-count constraints are checked before launch.</p>
        {metadata("main_gpu")}{origin("main_gpu")}
        <button type="button" className={BUTTON} disabled={disabled} onClick={() => { setResetMain(n => n + 1); onValidity("advanced-main_gpu", true); change("main_gpu", null); }}>Reset main GPU override</button>
      </div>
    </div>}
  </details>;
}
