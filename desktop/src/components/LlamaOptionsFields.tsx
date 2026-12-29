import { useEffect, useState } from "react";
import { api, type LlamaOptions, type Settings, type RecordedPreset } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { EXTRA_ARGS_EXAMPLE, ExtraArgsField, QUOTING_HINT } from "./ExtraArgsField";
import { FieldRow } from "./FieldRow";
import { CTX_SIZE, GPU_LAYERS, IntField, THREADS } from "./IntField";
import { FullText } from "./ui/FullText";
import { ValueOrigin } from "./ValueOrigin";

interface Props {
  options: LlamaOptions;
  onChange: (patch: LlamaOptions) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  /** Shown under the fields, on one line. */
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
    <div className="grid items-start gap-x-6 gap-y-1 border-t border-zinc-800/60 pt-2 short:gap-y-px short:pt-1 @4xl:grid-cols-2">
      <div className="col-span-full text-[11px] uppercase tracking-wider text-zinc-500">llama.cpp options · needs restart</div>
      <FieldRow label="Context size" htmlFor="ctx_size" help="Tokens of conversation the model can hold. 0 takes the size from the model. Depends on this machine."
        meta={<ValueOrigin field="ctx_size" configured={options.ctx_size != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />}>
        <IntField
          id="ctx_size"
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
      </FieldRow>
      <FieldRow label="GPU layers" htmlFor="n_gpu_layers" help="Model layers placed on the GPU. 0 keeps every layer on the CPU. Depends on this machine."
        meta={<ValueOrigin field="n_gpu_layers" configured={options.n_gpu_layers != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />}>
        <IntField
          id="n_gpu_layers"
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
      </FieldRow>
      <FieldRow label="Threads" htmlFor="threads" help="CPU threads used for generation. Blank lets the engine choose. Depends on this machine."
        meta={<ValueOrigin field="threads" configured={options.threads != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />}>
        <IntField
          id="threads"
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
      </FieldRow>
      <FieldRow label="Extra arguments" help={QUOTING_HINT}
        meta={<ValueOrigin field="extra_args" configured={options.extra_args != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />}>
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
          hideHint
        />
      </FieldRow>
      <div className="col-span-full min-w-0 text-[10px] text-zinc-600"><FullText text={note} stop="cut" /></div>
    </div>
  );
}
