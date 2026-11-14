import { useCallback, useEffect, useRef, useState } from "react";
import { api, type Decision, type ServerConfig } from "../api/tauri";
import { checkKey, createLaunchChecker, type LaunchChecker } from "../lib/launchCheck";

/** The launch check of `config`, rerun a moment after it changes. The decision
 *  shows only while it answers the current config. */
export function useLaunchCheck(
  config: ServerConfig | null,
  opts: { enabled: boolean; revision: string; replacingCurrent?: boolean },
): { decision: Decision | null; recheck: () => void } {
  const [result, setResult] = useState<{ key: string; decision: Decision | null } | null>(null);
  const checker = useRef<LaunchChecker | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    const made = createLaunchChecker((key, decision) => setResult({ key, decision }));
    checker.current = made;
    return () => {
      made.cancel();
      checker.current = null;
    };
  }, []);

  const { enabled, revision, replacingCurrent } = opts;
  const active = enabled && !!config && !!config.model_path;
  const key = config && active ? checkKey(config, revision, replacingCurrent) : null;

  useEffect(() => {
    if (!config || key === null) {
      checker.current?.cancel();
      return;
    }
    checker.current?.request(key, () => api.checkLaunch(config, !!replacingCurrent));
    // The key stands for config, revision and replacingCurrent.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, attempt]);

  const recheck = useCallback(() => setAttempt((n) => n + 1), []);
  return { decision: key !== null && result?.key === key ? result.decision : null, recheck };
}
