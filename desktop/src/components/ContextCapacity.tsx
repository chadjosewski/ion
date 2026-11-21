import { useEffect, useState } from "react";
import { api, type AppliedProposal, type HardwareInfo, type LocalModel, type PlatformInfo, type ServerConfig, type Settings } from "../api/tauri";
import { estimateContext, serverContext, weightFitWarning } from "../lib/contextCapacity";
import { proposedValue, showsHerdDefaults } from "../lib/fieldStates";
import { useHerdDefaults, useLaunchPolicyFeatures } from "./HerdDefaults";
import { useAppStore } from "../store/appStore";

/** One snapshot per page, not one hardware probe per model row. */
export function useContextCapacity() {
  const [hardware, setHardware] = useState<HardwareInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const platform = useAppStore((s) => s.platform);
  const phase = useAppStore((s) => s.server.phase);
  const externalRunning = useAppStore((s) => s.serverStatus?.running === true);
  const revision = useAppStore((s) => s.pathsRevision);
  useEffect(() => {
    let current = true;
    let timer: ReturnType<typeof setTimeout>;
    setHardware(null);
    setSettings(null);
    async function refresh() {
      const results = await Promise.allSettled([api.getHardwareInfo(), api.getSettings()]);
      if (!current) return;
      setHardware(results[0].status === "fulfilled" ? results[0].value : null);
      setSettings(results[1].status === "fulfilled" ? results[1].value : null);
      timer = setTimeout(refresh, 15000);
    }
    void refresh();
    return () => { current = false; clearTimeout(timer); };
  }, [phase, externalRunning, revision]);
  return { hardware, settings, platform, running: phase !== "stopped" || externalRunning };
}

interface Props {
  model: LocalModel;
  hardware: HardwareInfo | null;
  platform: PlatformInfo | null;
  running: boolean;
  /** A launch policy extension chose the context, so this estimate does not apply. */
  chosen?: boolean;
}

export function MemoryContextEstimate(props: Props) {
  if (props.chosen) {
    return <div className="text-[11px] text-zinc-400 mt-1">
      <span className="text-zinc-300">Estimated memory fit: </span>Not used
      <div className="text-[10px] text-zinc-500 mt-0.5">A launch policy extension chose the server context above; its reason is shown under the context field.</div>
    </div>;
  }
  const estimate = estimateContext(props.model, props.hardware, props.platform, props.running);
  const warning = weightFitWarning(props.model, props.hardware, props.platform);
  return <div className="text-[11px] text-zinc-400 mt-1">
    <span className="text-zinc-300">Estimated memory fit: </span>
    {estimate.tokens === null ? "Unavailable" : estimate.tokens === 0 ? "Insufficient headroom" : `~${estimate.tokens.toLocaleString()} tokens`}
    <div className="text-[10px] text-zinc-500 mt-0.5">{estimate.detail}</div>
    {warning && <p className="mt-2 rounded border border-orange-500/30 bg-orange-500/10 p-2 text-orange-300" role="status">{warning}</p>}
  </div>;
}

export function ServerContextSummary({ model, config, applied }: { model: LocalModel; config: ServerConfig; applied?: AppliedProposal[] }) {
  const capacity = useContextCapacity();
  const features = useLaunchPolicyFeatures();
  const defaults = useHerdDefaults(showsHerdDefaults(features));
  const herdDefault = showsHerdDefaults(features) && capacity.settings?.ctx_size != null
    && defaults?.fields.ctx_size === capacity.settings.ctx_size;
  const chosen = config.ctx_size == null ? proposedValue(applied, "ctx_size") : null;
  const context = serverContext(config, capacity.settings, capacity.platform, { chosen, herdDefault });
  return <div className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3 space-y-2">
    <div className="text-[11px] text-zinc-400">Model context: <span className="text-zinc-200">{model.context_length ? `${model.context_length.toLocaleString()} tokens` : "Unknown"}</span></div>
    <div className="text-[11px] text-zinc-400">Server context: <span className="text-zinc-200">{context}</span></div>
    <MemoryContextEstimate model={model} {...capacity} chosen={!!chosen} />
    <p className="text-[10px] text-zinc-500">Context includes the prompt and reply. Model context comes from metadata; optional extensions are not included. {capacity.platform?.engine === "mlx" ? "MLX does not reserve a fixed context from free memory. Output-token limits do not set the context window." : "The engine’s final allocation can differ with offload, parallel requests, cache options and available memory."}</p>
  </div>;
}
