import { useEffect, useState } from "react";
import { api, type AdvancedCapabilities, type AdvancedDetails, type AdvancedOptions, type EngineDevice, type RecordedPreset } from "../api/tauri";
import { FieldRow } from "./FieldRow";
import { IntField } from "./IntField";
import { ValueOrigin } from "./ValueOrigin";
import { HelpTip } from "./ui/HelpTip";

/** The placement fields' labels, in the order the Placement tab shows them. */
export const PLACEMENT_LABELS = { devices: "Device placement", tensor_split: "Tensor split weights", main_gpu: "Main GPU index" } as const;

const INPUT = "w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs";
const BUTTON = "text-xs text-zinc-400 underline disabled:opacity-50";
const RESET = "text-[11px] text-zinc-400 underline disabled:opacity-50";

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
    <p id="advanced-tensor_split-error" data-field-alert className="text-xs text-rose-400">{parsed.error}</p>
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

/** Device placement: ordered devices, tensor split and main GPU. Reads the engine's devices when
 *  it appears and when refreshed. */
export function PlacementFields({ value, onChange, onValidity, disabled, capabilities, details, preset, sourcePending, presetSelected }: Props) {
  const [refresh, setRefresh] = useState(0);
  const [inventory, setInventory] = useState<EngineDevice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [resetWeights, setResetWeights] = useState(0);
  const [resetMain, setResetMain] = useState(0);
  const devicesSupported = Object.hasOwn(capabilities, "devices");
  useEffect(() => {
    if (!devicesSupported) return;
    let current = true;
    setInventory(null);
    setError(null);
    api.getEngineDevices().then(answer => { if (current) setInventory(answer.devices); })
      .catch(() => { if (current) setError("Could not read engine devices. Saved selections are retained; refresh to retry."); });
    return () => { current = false; };
  }, [refresh, devicesSupported]);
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
  return <div role="group" aria-label={PLACEMENT_LABELS.devices} className="space-y-3 text-xs text-zinc-400">
    <div className="mb-2 flex items-center gap-1.5 text-xs text-zinc-300">
      {PLACEMENT_LABELS.devices} · machine dependent · needs restart
      <HelpTip label={PLACEMENT_LABELS.devices}>
        These are engine device names. Their order determines placement indices; operating-system GPU numbers are not interchangeable. Device discovery does not establish memory fit.
      </HelpTip>
    </div>
    <div>
      <div className="flex flex-wrap items-center gap-2">
        <span>Ordered devices</span>
        {devicesSupported && <button type="button" className={BUTTON} disabled={disabled} onClick={() => { setInventory(null); setError(null); setRefresh(n => n + 1); }}>Refresh engine devices</button>}
        <button type="button" className={BUTTON} disabled={disabled || !devicesSupported} onClick={() => change("devices", ["none"])}>Use CPU only</button>
        <button type="button" className={BUTTON} disabled={disabled} onClick={() => change("devices", null)}>Reset devices override</button>
        {metadata("devices")}{origin("devices")}
      </div>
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
      <FieldRow label="Add engine device" htmlFor="advanced-devices"
        help="Choose a device to append to the ordered list. Order determines placement indices.">
        <select id="advanced-devices" className={INPUT} value="" disabled={disabled || !devicesSupported || inventory === null} onChange={event => {
          const name = event.currentTarget.value;
          if (inventory?.some(device => device.name === name)) change("devices", [...(cpuOnly ? [] : selected ?? []), name]);
        }}>
          <option value="">Choose a device to append</option>
          {inventory?.filter(device => !selected?.includes(device.name)).map(device => <option key={device.name} value={device.name}>{device.name}{device.description ? ` — ${device.description}` : ""}</option>)}
        </select>
      </FieldRow>
    </div>
    <FieldRow label={PLACEMENT_LABELS.tensor_split} htmlFor="advanced-tensor_split" descriptionId="advanced-tensor_split-help"
      help="Comma-separated weights in the effective device order, up to 15. All zeros select automatic distribution. Select an explicit device list here or supply one through engine options; the launch check verifies the effective count."
      meta={<>{metadata("tensor_split")}{origin("tensor_split")}</>}
      reset={<button type="button" className={RESET} disabled={disabled} aria-label="Reset tensor split override" title="Reset tensor split override"
        onClick={() => { setResetWeights(n => n + 1); onValidity("advanced-tensor_split", true); change("tensor_split", null); }}>Reset</button>}>
      <TensorWeights key={resetWeights} value={value?.tensor_split} disabled={disabled || !supported("tensor_split")}
        onChange={next => change("tensor_split", next)} onValidity={onValidity} />
    </FieldRow>
    <FieldRow label={PLACEMENT_LABELS.main_gpu} htmlFor="advanced-main_gpu" descriptionId="advanced-main_gpu-help"
      help="Index into the effective ordered engine-device list. Negative values select CPU placement in split mode none. Mode and device-count constraints are checked before launch."
      meta={<>{metadata("main_gpu")}{origin("main_gpu")}</>}
      reset={<button type="button" className={RESET} disabled={disabled} aria-label="Reset main GPU override" title="Reset main GPU override"
        onClick={() => { setResetMain(n => n + 1); onValidity("advanced-main_gpu", true); change("main_gpu", null); }}>Reset</button>}>
      <IntField key={resetMain} id="advanced-main_gpu" name="advanced-main_gpu" value={value?.main_gpu ?? null}
        bounds={{ min: -2147483648, max: 2147483647 }} disabled={disabled || !supported("main_gpu")}
        describedBy="advanced-main_gpu-help" placeholder="Inherit (no override)" onValidity={onValidity} onChange={next => change("main_gpu", next)} />
    </FieldRow>
  </div>;
}
