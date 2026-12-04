import { useEffect, useState, type JSX } from "react";
import { api, type HardwareInfo } from "../api/tauri";
import { formatError } from "../lib/errorText";
import { serverDisplay, useAppStore } from "../store/appStore";

export const HARDWARE_POLL_MS = 5000;

const GIB = 1024 ** 3;

/** Free and total memory on one line: each GPU whose memory is known, then RAM, in GB. */
export function hardwareLine(hw: HardwareInfo | null): string {
  if (!hw) return "Reading hardware…";
  const parts: string[] = [];
  for (const gpu of hw.gpus) {
    if (gpu.memory_free_bytes === null || gpu.memory_total_bytes === null) continue;
    parts.push(`GPU ${gpu.index} ${(gpu.memory_free_bytes / GIB).toFixed(1)}/${(gpu.memory_total_bytes / GIB).toFixed(1)} GB free`);
  }
  parts.push(`RAM ${hw.free_memory_gb.toFixed(1)}/${hw.total_memory_gb.toFixed(1)} GB free`);
  return parts.join(" · ");
}

/** The hardware line, read again every few seconds and when the server starts, stops or
 *  another one appears. A failed read labels the last reading as stale. */
export function HardwareLine(): JSX.Element {
  const display = useAppStore((s) => serverDisplay(s.server, s.serverStatus));
  const [hardware, setHardware] = useState<HardwareInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    let inFlight = false;
    const read = () => {
      if (inFlight) return;
      inFlight = true;
      api
        .getHardwareInfo()
        .then((info) => {
          if (cancelled) return;
          setHardware(info);
          setError(null);
        })
        .catch((e) => {
          if (!cancelled) setError(formatError(e, "Herd will retry shortly."));
        })
        .finally(() => {
          inFlight = false;
        });
    };
    read();
    const timer = setInterval(read, HARDWARE_POLL_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [display]);

  return (
    <div className="text-xs text-zinc-400 mono">
      {error && <div className="text-orange-400" role="status">Hardware reading unavailable. {error}</div>}
      {hardware && error && <span>Last reading · </span>}
      {(hardware || !error) && hardwareLine(hardware)}
    </div>
  );
}
