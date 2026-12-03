import { useEffect, useState } from "react";
import { api, type LlamaOptions, type Settings, type RecordedPreset } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { EXTRA_ARGS_EXAMPLE, ExtraArgsField } from "./ExtraArgsField";
import { CTX_SIZE, GPU_LAYERS, IntField, THREADS } from "./IntField";
import { ValueOrigin } from "./ValueOrigin";

interface Props {
  options: LlamaOptions;
  onChange: (patch: LlamaOptions) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  /** Shown under the fields. */
  note: string;
  /** Launch check findings by field name. */
  marks?: Record<string, string>;
  /** Values a launch policy extension chose for blank fields, with their reasons, by field name. */
  hints?: Record<string, string>;
  /** How the marks are drawn (IntField). */
  tone?: "error" | "note";
  preset?: RecordedPreset | null;
  sourcePending?: boolean;
  presetSelected?: boolean;
}

/** A value chosen for a blank field, under it: one line, the full text on hover. */
function Hint({ text }: { text?: string }) {
  if (!text) return null;
  return <div className="text-[10px] text-cyan-400 mt-1 truncate" title={text}>{text}</div>;
}

/** Per-launch llama.cpp options for Home's Options. Blank fields
 *  fall back to Settings, whose values show as placeholders; they are read again after a
 *  Settings or paths save, such as a refusal's action that patched Settings. */
export function LlamaOptionsFields({ options, onChange, onValidity, disabled, note, marks, hints, tone, preset, sourcePending, presetSelected }: Props) {
  const [defaults, setDefaults] = useState<Settings | null>(null);
  const settingsRevision = useAppStore((s) => s.settingsRevision);
  const pathsRevision = useAppStore((s) => s.pathsRevision);

  useEffect(() => {
    let current = true;
    api.getSettings().then((settings) => { if (current) setDefaults(settings); }).catch(() => {
      // Use generic placeholders when Settings cannot be read. Start still resolves blank fields.
      if (current) setDefaults(null);
    });
    return () => { current = false; };
  }, [settingsRevision, pathsRevision]);

  return (
    <div className="pt-3 border-t border-zinc-800/60 space-y-3">
      <div className="text-[11px] uppercase tracking-wider text-zinc-500">llama.cpp options · needs restart</div>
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
            mark={marks?.ctx_size}
            tone={tone}
          />
          {options.ctx_size == null && <Hint text={hints?.ctx_size} />}
          <ValueOrigin field="ctx_size" configured={options.ctx_size != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />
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
            mark={marks?.n_gpu_layers}
            tone={tone}
          />
          {options.n_gpu_layers == null && <Hint text={hints?.n_gpu_layers} />}
          <ValueOrigin field="n_gpu_layers" configured={options.n_gpu_layers != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />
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
            mark={marks?.threads}
            tone={tone}
          />
          {options.threads == null && <Hint text={hints?.threads} />}
          <ValueOrigin field="threads" configured={options.threads != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />
        </div>
      </div>
      <p className="text-[11px] text-zinc-500">Context size, GPU layers and threads depend on this machine.</p>
      <div>
        <label className="text-[11px] text-zinc-400 block mb-1.5">Extra arguments</label>
        <ExtraArgsField
          value={options.extra_args}
          placeholder={
            defaults?.extra_args ? `Settings adds: ${defaults.extra_args}` : EXTRA_ARGS_EXAMPLE
          }
          onChange={(extra_args) => onChange({ extra_args })}
          onValidity={onValidity}
          disabled={disabled}
          mark={marks?.extra_args}
          tone={tone}
        />
        <ValueOrigin field="extra_args" configured={options.extra_args != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />
      </div>
      <div className="text-[10px] text-zinc-600">{note}</div>
    </div>
  );
}
