import type { ServerConfig } from "../api/tauri";
import { stableKey } from "./launchPolicy";

export const CHECK_DELAY_MS = 400;

export interface CheckTimers {
  set(run: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

export const BROWSER_TIMERS: CheckTimers = {
  set: (run, ms) => setTimeout(run, ms),
  clear: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
};

export function checkKey(config: ServerConfig, revision: string, replacingCurrent?: boolean): string {
  return stableKey({ config, revision, replacing: !!replacingCurrent });
}
