import { useAppStore } from "../store/appStore";

export function ServingDiagnostics() {
  const phase = useAppStore((s) => s.server.phase);
  const engine = useAppStore((s) => s.platform?.engine);
  const diagnostic = useAppStore((s) => s.servingDiagnostics);
  if (phase === "stopped" || engine !== "llamacpp") return null;
  const { offloadedLayers, totalLayers, tokensPerSecond, measuredAt, cancellationCount } = diagnostic;
  const partial = offloadedLayers !== null && totalLayers !== null && offloadedLayers < totalLayers;
  return <section aria-label="Serving diagnostics" className="rounded-lg border border-zinc-800 bg-zinc-900/50 p-3 text-[11px] text-zinc-400 space-y-1 short:space-y-0.5 short:p-2">
    <div className="text-zinc-300">Serving diagnostics</div>
    <div>GPU layers: {offloadedLayers === null ? "Not yet reported" : `${offloadedLayers} / ${totalLayers} offloaded`}</div>
    {partial && <p className="text-orange-300">Some model layers run on the CPU. Generation can be much slower than full GPU offload.</p>}
    <div>Last measured generation: {tokensPerSecond === null ? "Not yet reported" : `${tokensPerSecond.toFixed(2)} tokens/second`}
      {measuredAt !== null && <span className="text-zinc-500"> at {new Date(measuredAt).toLocaleTimeString()}</span>}
    </div>
    <p className="text-[10px] text-zinc-500">Measured output rate, not prompt processing or a completion-time guarantee. Missing measurements stay unknown; reloading ion’s view clears this summary.</p>
    {cancellationCount > 0 && <p className="text-orange-300">{cancellationCount} request cancellation{cancellationCount === 1 ? "" : "s"} reported. Check the client’s timeout or stop action; cancellation alone does not mean the engine failed.</p>}
  </section>;
}
