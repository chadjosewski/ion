import { useEffect, useState } from "react";
import { api, type LlamaOptions, type Settings } from "../api/tauri";
import { CTX_SIZE, GPU_LAYERS, IntField, THREADS } from "./IntField";

interface Props {
  options: LlamaOptions;
  onChange: (patch: LlamaOptions) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  /** Shown under the fields. */
  note: string;
}

/** Per-launch llama.cpp options for the Server page and presets. Blank fields
 *  fall back to Settings, whose values show as placeholders. */
export function LlamaOptionsFields({ options, onChange, onValidity, disabled, note }: Props) {
  const [defaults, setDefaults] = useState<Settings | null>(null);

  useEffect(() => {
    api.getSettings().then(setDefaults).catch(() => {});
  }, []);

  return (
    <div className="pt-3 border-t border-zinc-800/60 space-y-3">
      <div className="text-[11px] uppercase tracking-wider text-zinc-500">llama.cpp options</div>
      <div className="grid grid-cols-3 gap-3">
        <div>
          <label className="text-[11px] text-zinc-400 block mb-1.5">Context size</label>
          <IntField
            name="ctx_size"
            bounds={CTX_SIZE}
            value={options.ctx_size ?? null}
            placeholder={String(defaults?.ctx_size ?? "default")}
            onChange={(ctx_size) => onChange({ ctx_size })}
            onValidity={onValidity}
            disabled={disabled}
          />
        </div>
        <div>
          <label className="text-[11px] text-zinc-400 block mb-1.5">GPU layers</label>
          <IntField
            name="n_gpu_layers"
            bounds={GPU_LAYERS}
            value={options.n_gpu_layers ?? null}
            placeholder={String(defaults?.n_gpu_layers ?? "default")}
            onChange={(n_gpu_layers) => onChange({ n_gpu_layers })}
            onValidity={onValidity}
            disabled={disabled}
          />
        </div>
        <div>
          <label className="text-[11px] text-zinc-400 block mb-1.5">Threads</label>
          <IntField
            name="threads"
            bounds={THREADS}
            value={options.threads ?? null}
            placeholder={defaults?.threads != null ? String(defaults.threads) : "auto"}
            onChange={(threads) => onChange({ threads })}
            onValidity={onValidity}
            disabled={disabled}
          />
        </div>
      </div>
      <div>
        <label className="text-[11px] text-zinc-400 block mb-1.5">Extra arguments</label>
        <input
          type="text"
          value={options.extra_args ?? ""}
          placeholder={
            defaults?.extra_args
              ? `Settings adds: ${defaults.extra_args}`
              : 'e.g. --batch-size 512 --alias "Llama 3.3 70B"'
          }
          onChange={(e) => onChange({ extra_args: e.target.value || null })}
          disabled={disabled}
          className="w-full bg-zinc-900 border border-zinc-800 rounded-lg px-3 py-2 text-xs mono disabled:opacity-50"
        />
      </div>
      <div className="text-[10px] text-zinc-600">{note}</div>
    </div>
  );
}
