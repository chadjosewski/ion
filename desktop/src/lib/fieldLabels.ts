// The labels of the server panel's configuration fields, which the fields render and the unsaved
// changes are named by, and which tab holds each one.
import type { AdvancedOptions } from "../api/tauri";

type Key = keyof AdvancedOptions;

/** The Runtime fields' keys and labels, in the order the Runtime tab shows them. */
export const RUNTIME_LABELS = [
  ["batch_size", "Batch size"],
  ["ubatch_size", "Micro-batch size"],
  ["flash_attention", "Flash attention"],
  ["cache_type_k", "K cache type"],
  ["cache_type_v", "V cache type"],
  ["cache_ram_mib", "Prompt cache memory (MiB)"],
  ["context_checkpoints", "Context checkpoints"],
  ["parallel", "Parallel slots"],
  ["kv_unified", "Unified context cache"],
  ["kv_unified_per_slot", "Context per slot"],
  ["split_mode", "Split mode"],
  ["n_cpu_moe", "CPU expert placement: first N layers"],
  ["cpu_moe", "CPU MoE weights"],
  ["load_mode", "Load mode"],
  ["spec_type", "Repeated text"],
] as const satisfies readonly (readonly [Key, string])[];

/** The Generation fields' keys and labels, in the order the Generation tab shows them. */
export const GENERATION_LABELS = [
  ["temperature", "Temperature"],
  ["top_p", "Top P"],
  ["top_k", "Top K"],
  ["min_p", "Min P"],
  ["repeat_penalty", "Repeat penalty"],
  ["presence_penalty", "Presence penalty"],
  ["frequency_penalty", "Frequency penalty"],
  ["seed", "Seed"],
  ["max_tokens", "Max tokens"],
  ["stop_strings", "Stop strings"],
  ["reasoning", "Thinking"],
  ["reasoning_budget", "Thinking limit (tokens)"],
] as const satisfies readonly (readonly [Key, string])[];

/** The value of `spec_type` that Repeated text's On stands for. */
export const REPEATED_TEXT = "ngram-mod";

/** The one of these options that Basics shows, between Port and the launch options. */
export const MODEL_NAME_LABEL = "Model name";

/** Another one, stored with Basics' fields. The panel has no row for it yet: a value from a preset
 *  or settings file is kept and named among the unsaved changes. */
export const PICTURE_FILE_LABEL = "Picture file";

export type RuntimeKey = (typeof RUNTIME_LABELS)[number][0];
export type GenerationKey = (typeof GENERATION_LABELS)[number][0];

/** The Runtime and Generation fields' labels, in the order their tabs show them. */
export const ADVANCED_LABELS: readonly (readonly [Key, string])[] = [...RUNTIME_LABELS, ...GENERATION_LABELS];

export const generationKeys: ReadonlySet<Key> = new Set<Key>(GENERATION_LABELS.map(([key]) => key));
export const placementKeys: ReadonlySet<Key> = new Set<Key>(["devices", "tensor_split", "main_gpu"]);

/** The placement fields' labels, in the order the Placement tab shows them. */
export const PLACEMENT_LABELS = { devices: "Device placement", tensor_split: "Tensor split weights", main_gpu: "Main GPU index" } as const;
