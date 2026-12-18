import { type LlamaOptions, type RecordedPreset } from "../api/tauri";
import { ExtraArgsField, QUOTING_HINT } from "./ExtraArgsField";
import { FieldRow } from "./FieldRow";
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
    <div className="space-y-1 border-t border-zinc-800/60 pt-2">
      <div className="text-[11px] uppercase tracking-wider text-zinc-500">MLX options · needs restart</div>
      <FieldRow label="Extra arguments"
        help={<>
          {QUOTING_HINT}{" "}
          {defaults ? "Applied before each preset’s options. " : "Added after Settings; later options take precedence. "}
          Use MLX options supported by your installed version. Context, GPU-layer and thread controls for llama.cpp do not apply to MLX.
        </>}
        meta={!defaults && <ValueOrigin field="extra_args" configured={options.extra_args != null} preset={preset} pending={sourcePending} presetSelected={presetSelected} />}>
        <ExtraArgsField value={options.extra_args} placeholder="e.g. --max-tokens 1024 --temp 0.7"
          onChange={(extra_args) => onChange({ extra_args })} onValidity={onValidity} disabled={disabled} mark={marks?.extra_args} tone={tone} hideHint
            clampResplit={defaults} />
      </FieldRow>
    </div>
  );
}
