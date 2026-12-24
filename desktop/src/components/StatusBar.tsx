import type { JSX } from "react";
import type { ServerState, ServerStatus } from "../api/tauri";
import { useShortWindow } from "../lib/shortWindow";
import { launchContext } from "../lib/rowState";
import { formatEndpoint, readinessUnknown, useAppStore } from "../store/appStore";
import { HardwareLine } from "./HardwareLine";
import { FullText } from "./ui/FullText";
import { fileName } from "./home/TopCard";

export type StatusTone = "stopped" | "busy" | "unknown" | "running" | "external";

/** What the bar says about the server. It reads only the server state and the status poll, so it
 *  names the running server whatever row Home has selected. `held` is the answer of a server ion
 *  does not manage on the port the poll followed before Home's configuration moved elsewhere. */
export function statusSummary(
  server: ServerState,
  status: ServerStatus | null,
  autostart: boolean,
  held: ServerStatus | null = null,
): { tone: StatusTone; text: string } {
  if (server.phase !== "stopped") {
    const model = server.config ? fileName(server.config.model_path) : "";
    if (server.phase === "stopping") return { tone: "busy", text: server.stop_error === null ? "Stopping…" : `Stop not confirmed · ${model}` };
    // Readiness checks that ended without an answer leave nothing under way: no pulse.
    if (readinessUnknown(server) !== null) return { tone: "unknown", text: `Readiness unknown · ${model}` };
    if (server.phase === "starting") return { tone: "busy", text: `Starting · ${model}` };
    // ion's own server names its configured endpoint; the status poll can still hold an older one.
    const endpoint = server.config ? formatEndpoint(server.config.host, server.config.port) : status?.endpoint ?? "";
    const context = launchContext(server.launch);
    return { tone: "running", text: `Running · ${model} · ${endpoint}${context !== null ? ` · ctx ${context}` : ""}` };
  }
  if (!status?.running && held?.running && !held.autostart) {
    return { tone: "external", text: `Server stopped · External server on ${held.endpoint}` };
  }
  if (!status?.running) return { tone: "stopped", text: "Server stopped · not listening" };
  if (autostart || status.autostart) {
    const model = status.autostart?.preset_name ?? status.model_id ?? "auto-start preset";
    return { tone: "running", text: `Auto-start server · ${model} · ${status.endpoint}` };
  }
  return { tone: "external", text: `External server · ${status.endpoint}` };
}

const DOT: Record<StatusTone, string> = {
  stopped: "w-2.5 h-2.5 rounded-full bg-zinc-700",
  busy: "w-2.5 h-2.5 rounded-full bg-orange-400 animate-pulse",
  unknown: "w-2.5 h-2.5 rounded-full bg-orange-400",
  running: "pulse-dot",
  external: "w-2.5 h-2.5 rounded-full bg-sky-400",
};
const TEXT: Record<StatusTone, string> = {
  stopped: "text-zinc-500",
  busy: "text-orange-400",
  unknown: "text-orange-400",
  running: "text-cyan-400",
  external: "text-sky-400",
};

interface StatusBarProps {
  /** App-level failures to show beneath the bar. */
  errors?: string[];
  /** A server ion does not manage that still answers on the port Home's configuration moved off. */
  held?: ServerStatus | null;
}

/** The top bar: the server's state on the left, the hardware line on the right, app errors beneath.
 *  On macOS the bar is the overlay title bar's drag region. */
export function StatusBar({ errors = [], held = null }: StatusBarProps): JSX.Element {
  const server = useAppStore((s) => s.server);
  const status = useAppStore((s) => s.serverStatus);
  const platform = useAppStore((s) => s.platform);
  const platformError = useAppStore((s) => s.platformError);
  const overlayTitleBar = platform?.os === "macos";
  const short = useShortWindow();
  const summary = statusSummary(server, status, status?.autostart != null, held);
  const dragStyle = overlayTitleBar ? ({ WebkitAppRegion: "drag" } as React.CSSProperties) : undefined;

  const lines = [
    platformError && `ion could not detect the platform, so engine-specific labels and options are hidden. Restart ion to try again. (${platformError})`,
    ...errors,
  ].filter((line): line is string => !!line);

  return (
    <header className="shrink-0 border-b border-zinc-800 bg-zinc-950">
      <div
        data-tauri-drag-region={overlayTitleBar ? true : undefined}
        style={dragStyle}
        className={`flex h-9 items-center justify-between gap-4 pr-4 ${overlayTitleBar ? "pl-20" : "pl-4"}`}
      >
        <div className="flex min-w-0 items-center gap-2" role="status">
          <span className={DOT[summary.tone]} />
          <span className={`truncate text-xs font-medium ${TEXT[summary.tone]}`}>{summary.text}</span>
        </div>
        <HardwareLine />
      </div>
      {lines.length > 0 && (
        <div className="space-y-1 border-t border-zinc-800/50 px-4 py-1.5 text-xs text-rose-400 short:py-0" role="status">
          {/* One line each, or one for all in a short window, whole on focus: the strip's height is
              bounded, as the panel under it counts on. */}
          {(short ? [lines.join(" ")] : lines).map((line) => <FullText key={line} text={line} />)}
        </div>
      )}
    </header>
  );
}
