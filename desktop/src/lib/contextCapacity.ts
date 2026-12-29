// Only tests use this file: Home shows no memory-fit estimate, so nothing in the app imports it.
// It is kept for the memory estimate a later change may bring back. It does not count a picture
// file (`advanced.mmproj`), so it must not say that a setup with one fits.
import type { HardwareInfo, LocalModel, PlatformInfo, ServerConfig, Settings } from "../api/tauri";

const GIB = 1024 ** 3;
const valid = (value: number | null | undefined): value is number =>
  typeof value === "number" && Number.isFinite(value) && value > 0;

export interface ContextEstimate { tokens: number | null; detail: string }

/** Total device capacity is only an upper bound, never a placement guarantee.
 * Use capacity rather than free memory so this warning also works while serving.
 * Model file size is an approximation of weight storage, not measured offload.
 */
export function weightFitWarning(model: LocalModel, hardware: HardwareInfo | null,
  platform: PlatformInfo | null): string | null {
  if (!hardware || !platform || platform.engine !== "llamacpp" ||
      hardware.gpu_integrated === true ||
      (platform.os !== "windows" && hardware.gpu_integrated !== false) ||
      !valid(model.size_bytes)) return null;
  const cards = hardware.gpus ?? [];
  if (!cards.length || cards.some((card) => !valid(card.memory_total_bytes))) return null;
  const total = cards.reduce((sum, card) => sum + card.memory_total_bytes!, 0);
  if (!valid(total) || model.size_bytes < total) return null;
  return `Model files are ${(model.size_bytes / GIB).toFixed(1)} GiB; total GPU memory is ${(total / GIB).toFixed(1)} GiB across ${cards.length} device${cards.length === 1 ? "" : "s"}, before cache, compute and display use. CPU offload is likely and can make generation much slower. This is a storage estimate; check the engine’s actual offload report. Increasing a client timeout allows more time but does not speed up inference.`;
}

/** A pre-load estimate for one conversation with full model offload and unquantized KV.
 * Never add back presumed resident weights: an active server invalidates it.
 * Keep discrete GPU memory separate from system RAM; multi-GPU placement needs
 * the engine's allocator and cannot be inferred by summing card capacities.
 */
export function estimateContext(model: LocalModel, hardware: HardwareInfo | null,
  platform: PlatformInfo | null, running: boolean): ContextEstimate {
  if (running) return { tokens: null, detail: "Available after stopping the server (weights and cache are already in memory)." };
  if (!hardware || !platform) return { tokens: null, detail: "Waiting for available memory." };
  if (!valid(model.context_length) || !valid(model.kv_cache_bytes_per_token)) {
    return { tokens: null, detail: "This model’s cache layout cannot yet be estimated reliably." };
  }
  let free: number, total: number;
  if (platform.engine === "mlx") {
    free = hardware.free_memory_gb * GIB;
    total = hardware.total_memory_gb * GIB;
  } else {
    const cards = hardware.gpus ?? [];
    // Windows cards come from NVIDIA's discrete-device probe; its shared
    // gpu_integrated field is intentionally null (only Vulkan populates it).
    const discrete = platform.os === "windows" || hardware.gpu_integrated === false;
    const card = cards[0];
    // On Windows nvidia-smi's own memory.free is the known free memory.
    const reportedFree = platform.os === "windows" && typeof card?.memory_free_bytes === "number" &&
      Number.isFinite(card.memory_free_bytes) && card.memory_free_bytes >= 0 ? card.memory_free_bytes : null;
    if (cards.length !== 1 || !discrete || !valid(card.memory_total_bytes) ||
        (reportedFree === null && (card.memory_used_bytes === null ||
        !Number.isFinite(card.memory_used_bytes) || card.memory_used_bytes < 0))) {
      return { tokens: null, detail: "GPU placement or free GPU memory is unknown; the engine determines fit at startup." };
    }
    total = card.memory_total_bytes;
    free = reportedFree !== null ? Math.min(reportedFree, total) : Math.max(0, total - card.memory_used_bytes!);
  }
  if (!valid(total) || !Number.isFinite(free) || free < 0 || !valid(model.size_bytes)) {
    return { tokens: null, detail: "Available memory could not be measured." };
  }
  const reserve = Math.max(4 * GIB, total * 0.1);
  const budget = Math.max(0, free - model.size_bytes - reserve);
  const tokens = Math.min(model.context_length,
    Math.floor(budget / model.kv_cache_bytes_per_token / 1024) * 1024);
  const precision = platform.engine === "mlx" ? "model-precision KV cache" : "16-bit KV cache";
  return { tokens, detail: `One conversation, full model offload, ${precision}; subtracts model files and ${ (reserve / GIB).toFixed(1) } GiB runtime headroom from ${ (free / GIB).toFixed(1) } GiB free. Cache compression or sliding windows may fit more; parallel requests, extra models or higher cache precision may fit less. Not applied to the server or guaranteed.` };
}

/** How the server context comes about. `chosen` is the value a launch policy extension's applied
 *  proposal gives the context, which a launch uses in place of a blank field's default;
 *  `ionDefault` says the Settings value still holds ion's shipped default, and is set only
 *  when the page shows ion-default marks. */
export function serverContext(config: ServerConfig, settings: Settings | null,
  platform: PlatformInfo | null, from: { chosen?: string | null; ionDefault?: boolean } = {}): string {
  if (!platform) return "Waiting for engine information";
  if (platform.engine === "mlx") return "Grows with the conversation (MLX)";
  if (from.chosen) {
    const tokens = Number(from.chosen);
    const value = Number.isInteger(tokens) && tokens > 0 ? `${tokens.toLocaleString()} tokens` : from.chosen;
    return `${value} chosen by a launch policy extension`;
  }
  if (!settings) return "Waiting for Settings defaults";
  const context = config.ctx_size ?? settings.ctx_size;
  if (config.ctx_size == null && from.ionDefault && valid(context) && !(settings.extra_args?.trim() || config.extra_args?.trim())) {
    return `${context.toLocaleString()} tokens requested (ion default)`;
  }
  if (config.extra_args?.trim() || settings.extra_args?.trim()) {
    const configured = valid(context) ? `${context.toLocaleString()} tokens configured` : "Engine-selected";
    return `${configured}; extra arguments may override context`;
  }
  if (context === 0) return "Model context requested (engine decides fit)";
  return valid(context) ? `${context.toLocaleString()} tokens requested` : "Engine-selected at startup";
}
