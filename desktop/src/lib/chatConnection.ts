import type { ServerState, ServerStatus } from "../api/tauri";
import { formatEndpoint, readinessUnknown } from "../store/appStore";
import { isLoopbackHost } from "./bindGuard";

export interface ConnectionTarget {
  host: string;
  port: number;
  baseUrl: string;
}

/** Parse an actual MLX endpoint, without accepting paths, credentials or remote hosts. */
export function mlxConnectionTarget(endpoint: string): ConnectionTarget | null {
  const match = /^(\[[^\]]+\]|[^:/?#@\s]+):(\d+)$/.exec(endpoint);
  if (!match || !isLoopbackHost(match[1])) return null;
  const port = Number(match[2]);
  if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
  try {
    const url = new URL(`http://${endpoint}/`);
    return { host: url.hostname.replace(/^\[(.*)\]$/, "$1"), port, baseUrl: `${url.origin}/v1` };
  } catch {
    return null;
  }
}

export function mlxConnectionState(server: ServerState, status: ServerStatus | null) {
  const phase = server.phase !== "stopped" ? server.phase : status?.running ? "ready" : "stopped";
  const external = server.phase === "stopped" && Boolean(status?.running && !status.autostart);
  // Editable serverConfig is deliberately excluded: it is only a future launch.
  const endpoint = server.phase !== "stopped" && server.config
    ? formatEndpoint(server.config.host, server.config.port)
    : server.phase === "stopped" && status?.running ? status.endpoint : null;
  const target = endpoint ? mlxConnectionTarget(endpoint) : null;
  const unavailable = phase !== "stopped" && !target;
  const message = unavailable
    ? "Connection details are unavailable. Check the host and port in Home's Options."
    : phase === "stopped"
      ? "Choose a model on Home and start the server. Connection details appear here once it starts."
      : readinessUnknown(server) !== null
        ? "ion stopped checking whether the model is ready. Choose Retry or Stop on Home before connecting a client."
      : phase === "starting"
        ? "The model is loading. Wait for the server to be ready before connecting a client."
        : phase === "stopping"
          ? "The server is stopping. Start it again before connecting a client."
          : external
            ? "A server outside ion is responding. Confirm its connection and authentication settings with the app that started it."
            : "Choose an OpenAI-compatible provider in your chat client and use these connection details.";
  return { phase, target, message, unavailable, external };
}

/** A fresh response must confirm the retained launch model, never a cached catalog entry. */
export function connectionModelId(target: ConnectionTarget, status: ServerStatus | null, server: ServerState): string | null {
  if (server.phase !== "ready" || !server.config?.model_path || !status?.running
      || mlxConnectionTarget(status.endpoint)?.baseUrl !== target.baseUrl
      || mlxConnectionTarget(formatEndpoint(server.config.host, server.config.port))?.baseUrl !== target.baseUrl) return null;
  return status.model_id === server.config.model_path ? server.config.model_path : null;
}

export function connectionSnapshotKey(server: ServerState, status: ServerStatus | null, statusEpoch = 0): string {
  const connection = mlxConnectionState(server, status);
  return JSON.stringify([server.id, server.phase, readinessUnknown(server), connection.phase, connection.target?.baseUrl, status?.model_id, statusEpoch]);
}

export async function copyConnectionValue(value: string, clipboard?: Pick<Clipboard, "writeText">) {
  try {
    if (!clipboard) throw new Error("Clipboard unavailable");
    await clipboard.writeText(value);
    return { copied: true, message: "Copied." };
  } catch {
    return { copied: false, message: "Could not copy. Select the field and press ⌘C to copy it manually." };
  }
}
