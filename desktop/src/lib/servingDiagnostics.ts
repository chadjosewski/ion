/** Measurements from supported llama.cpp log formats, not performance predictions.
 * Lifecycle ownership is checked by the store before a line reaches this parser.
 */
export interface ServingDiagnostics {
  offloadedLayers: number | null;
  totalLayers: number | null;
  tokensPerSecond: number | null;
  measuredAt: number | null;
  cancellationCount: number;
  lastCancellationAt: number | null;
}

export function emptyServingDiagnostics(): ServingDiagnostics {
  return { offloadedLayers: null, totalLayers: null, tokensPerSecond: null,
    measuredAt: null, cancellationCount: 0, lastCancellationAt: null };
}

export function updateServingDiagnostics(current: ServingDiagnostics, message: string,
  timestamp: number): ServingDiagnostics {
  const offload = /\boffloaded (\d+)\s*\/\s*(\d+) layers to GPU\b/.exec(message);
  if (offload) {
    const loaded = Number(offload[1]), total = Number(offload[2]);
    if (Number.isSafeInteger(loaded) && Number.isSafeInteger(total) && total > 0 && loaded <= total) {
      return { ...current, offloadedLayers: loaded, totalLayers: total };
    }
  }
  // Periodic slot generation timing and final eval timing. Never use prompt-eval
  // throughput (prefill is a different operation and is usually much faster).
  const periodic = /\bslot print_timing:.*\bn_gen\s*=\s*\d+,\s*tg\s*=\s*([\d.]+) t\/s\b/.exec(message);
  const final = /\beval time\s*=.*\(.*?,\s*([\d.]+) tokens per second\)/.exec(message);
  const rate = periodic?.[1] ?? (!/\bprompt\s+eval\s+time\b/.test(message) ? final?.[1] : undefined);
  if (rate !== undefined) {
    const value = Number(rate);
    if (Number.isFinite(value) && value > 0 && Number.isFinite(timestamp)) {
      return { ...current, tokensPerSecond: value, measuredAt: timestamp };
    }
  }
  if (/\bsrv\s+stop:\s+cancel task,\s*id_task\s*=\s*\d+\b/.test(message) && Number.isFinite(timestamp)) {
    return { ...current, cancellationCount: current.cancellationCount + 1, lastCancellationAt: timestamp };
  }
  return current;
}
