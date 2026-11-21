import type { Decision, ServerConfig, StartStatus } from "../api/tauri";
import { isBindConfirmation } from "./bindGuard";
import { isRefused } from "./launchPolicy";

export interface PresetLaunchApi {
  checkLaunch(config: ServerConfig, replacingCurrent: boolean): Promise<Decision>;
  stopServer(serverId: number): Promise<void>;
  startServer(config: ServerConfig, confirmed?: boolean): Promise<StartStatus>;
}

export type PresetLaunchOutcome =
  | { kind: "started" }
  | { kind: "confirm" }
  | { kind: "refused"; decision: Decision; previous: ServerConfig | null }
  | { kind: "check_failed"; error: string }
  | { kind: "stop_failed"; error: string };

/** Launches a preset: checks first, so a refusal leaves the running server alone. */
export async function launchPreset(
  api: PresetLaunchApi,
  config: ServerConfig,
  opts: { confirmed: boolean; loopback: boolean; runningId: number | null; previous: ServerConfig | null },
): Promise<PresetLaunchOutcome> {
  // Ask before stopping an existing model. The backend's unconfirmed
  // remote-bind path has no process or server-state side effects.
  if (!opts.confirmed && !opts.loopback) {
    const preview = await api.startServer(config);
    if (isBindConfirmation(preview)) return { kind: "confirm" };
    if (isRefused(preview)) return { kind: "refused", decision: preview.decision, previous: null };
    return { kind: "started" };
  }
  if (opts.runningId != null) {
    try {
      const decision = await api.checkLaunch(config, true);
      if (decision?.outcome === "refuse") return { kind: "refused", decision, previous: null };
      if (decision?.outcome !== "admit" && decision?.outcome !== "admit_watched") {
        return { kind: "check_failed", error: "The launch check returned no usable decision." };
      }
    } catch (error) {
      const detail = error instanceof Error ? error.message : typeof error === "string" ? error : "";
      return { kind: "check_failed", error: detail };
    }
    try {
      await api.stopServer(opts.runningId);
    } catch (e) {
      return { kind: "stop_failed", error: String(e) };
    }
  }
  const outcome = await api.startServer(config, opts.confirmed);
  if (isBindConfirmation(outcome)) return { kind: "confirm" };
  if (isRefused(outcome)) {
    return { kind: "refused", decision: outcome.decision, previous: opts.runningId != null ? opts.previous : null };
  }
  return { kind: "started" };
}

/** Starts the previous configuration. A non-loopback bind asks first (`confirm`) unless confirmed. */
export async function startPreviousConfig(
  api: Pick<PresetLaunchApi, "startServer">,
  previous: ServerConfig,
  confirmed: boolean,
): Promise<{ kind: "started" } | { kind: "confirm" } | { kind: "refused"; decision: Decision }> {
  const outcome = await api.startServer(previous, confirmed);
  if (isBindConfirmation(outcome)) return { kind: "confirm" };
  if (isRefused(outcome)) return { kind: "refused", decision: outcome.decision };
  return { kind: "started" };
}
