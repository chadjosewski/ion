import { type LlamaOptions, type RecordedPreset } from "../api/tauri";
import { ExtraArgsField } from "./ExtraArgsField";
import { ValueOrigin } from "./ValueOrigin";

interface Props {
  options: LlamaOptions;
  onChange: (patch: LlamaOptions) => void;
  onValidity: (name: string, valid: boolean) => void;
  disabled?: boolean;
  defaults?: boolean;
  /** Launch check findings by field name. */
  marks?: Record<string, string>;
  /** How the marks are drawn (IntField). */
  tone?: "error" | "note";
  preset?: RecordedPreset | null;
  sourcePending?: boolean;
  presetSelected?: boolean;
}

export function MlxOptionsFields({ options, onChange, onValidity, disabled, defaults, marks, tone, preset, sourcePending, presetSelected }: Props) {
  return (
    <div className="pt-3 border-t border-zinc-800/60 space-y-3">
      <div className="text-[11px] uppercase tracking-wider text-zinc-500">MLX options · needs restart</div>
      <div>
        <label className="text-[11px] text-zinc-400 block mb-1.5">Extra arguments</label>
        <ExtraArgsField value={options.extra_args} placeholder="e.g. --max-tokens 1024 --temp 0.7"
          onChange={(extra_args) => onChange({ extra_args })} onValidity={onValidity} disabled={disabled} mark={marks?.extra_args} tone={tone} />
        {!defaults && <ValueOrigin field="extra_args" configured={options.extra_args != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />}
      </div>
      <p className="text-[10px] text-zinc-500">
        {defaults ? "Applied before each preset’s options. " : "Added after Settings; later options take precedence. "}
        Use MLX options supported by your installed version. Context, GPU-layer and thread controls for llama.cpp do not apply to MLX.
      </p>
    </div>
  );
}
