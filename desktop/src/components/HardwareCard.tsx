import type { HardwareInfo } from "../api/tauri";
import { useAppStore } from "../store/appStore";

function gb(bytes: number | null): string | null {
  return bytes === null ? null : `${Math.round(bytes / 1024 / 1024 / 1024)} GB`;
}

interface Props {
  hardware: HardwareInfo | null;
}

export function HardwareCard({ hardware }: Props) {
  // Unset when the platform could not be detected: no engine label then.
  const platform = useAppStore((s) => s.platform);
  const engine = platform?.engine;
  const isLlama = engine === "llamacpp";
  const backend = platform?.os === "windows" ? "CUDA" : platform?.os === "linux" ? "Vulkan" : "llama.cpp";

  if (!hardware) {
    return (
      <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5 animate-pulse">
        <div className="text-xs uppercase tracking-wider text-zinc-500 mb-3">Hardware</div>
        <div className="h-5 w-32 bg-zinc-800 rounded mb-2" />
        <div className="h-3 w-48 bg-zinc-800 rounded" />
      </div>
    );
  }

  const usedPct = hardware.total_memory_gb > 0
    ? Math.round((hardware.used_memory_gb / hardware.total_memory_gb) * 100)
    : 0;
  const gpus = hardware.gpus ?? [];

  const pressureColor =
    hardware.memory_pressure === "normal"
      ? "text-cyan-400"
      : hardware.memory_pressure === "warn"
      ? "text-orange-400"
      : "text-rose-400";

  return (
    <div className="bg-zinc-800/40 border border-zinc-800 rounded-xl p-5">
      <div className="flex items-center justify-between mb-3">
        <div className="text-xs uppercase tracking-wider text-zinc-500">Hardware</div>
        {engine && (
          <div className="text-[10px] text-cyan-400">{isLlama ? backend : "Metal"}</div>
        )}
      </div>
      <div className="text-lg font-semibold mb-1 truncate">{hardware.platform_family}</div>
      <div className="text-xs text-zinc-400 mb-4 truncate">
        {hardware.memory_bandwidth
          ? `${hardware.memory_bandwidth} unified bandwidth`
          : hardware.gpu_name ?? "No GPU detected"}
      </div>
      {isLlama && (gpus.length === 0 || hardware.gpu_gtt_bytes !== null) && (hardware.gpu_memory_bytes !== null || hardware.gpu_gtt_bytes !== null) && (
        <div className="text-[10px] text-zinc-500 mono -mt-3 mb-4 truncate">
          {[
            gpus.length === 0 && gb(hardware.gpu_memory_bytes) && `VRAM ${gb(hardware.gpu_memory_bytes)}`,
            gb(hardware.gpu_gtt_bytes) && `GTT ${gb(hardware.gpu_gtt_bytes)}`,
          ]
            .filter(Boolean)
            .join(" · ")}
        </div>
      )}
      {gpus.length > 0 && (
        <div className="space-y-1 mb-4 text-[11px] text-zinc-400">
          {gpus.map((gpu) => (
            <div key={gpu.index}>
              <span className="text-zinc-300">GPU {gpu.index}: {gpu.name}</span>
              <div className="mono text-zinc-500">
                VRAM {gb(gpu.memory_total_bytes) ?? "unknown"}
                {gpu.memory_used_bytes !== null && ` · ${gb(gpu.memory_used_bytes)} used`}
                {platform?.os === "windows" && gpu.compute_capability && ` · compute ${gpu.compute_capability}`}
              </div>
            </div>
          ))}
        </div>
      )}
      <div className="text-xs text-zinc-500 mb-1.5">
        {platform?.os === "macos" ? "Unified memory used" : hardware.gpu_carveout_gb === null ? "System memory used" : "Memory used"}
      </div>
      <div className="h-1.5 bg-zinc-800 rounded-full overflow-hidden mb-1">
        <div className="h-full bg-sky-500 transition-all" style={{ width: `${usedPct}%` }} />
      </div>
      <div className="flex justify-between text-[10px] text-zinc-500 mono">
        <span>
          {hardware.used_memory_gb} / {hardware.total_memory_gb} GB
        </span>
        <span className={pressureColor}>
          {hardware.gpu_carveout_gb !== null ? "RAM pressure" : "Pressure"}:{" "}
          {hardware.memory_pressure}
        </span>
      </div>
      {hardware.gpu_carveout_gb !== null && (
        <div className="text-[10px] text-zinc-600 mono mt-1 truncate">
          {hardware.system_memory_gb} GB system RAM + {hardware.gpu_carveout_gb} GB GPU carve-out
        </div>
      )}
    </div>
  );
}
