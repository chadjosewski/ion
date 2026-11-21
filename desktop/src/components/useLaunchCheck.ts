import { useCallback, useEffect, useRef, useState } from "react";
import { api, type LaunchCheck, type ServerConfig } from "../api/tauri";
import { BROWSER_TIMERS, checkKey, createLaunchChecker, type LaunchChecker } from "../lib/launchCheck";
import { createHardwareWatch, createRecheckPoller, RECHECK_INTERVAL_MS, serverRevision } from "../lib/recheck";
import { useAppStore } from "../store/appStore";

/** While `active`: a key that changes when the launch should be checked again although the
 *  form did not change. It follows the providers' recheck tokens and the engine program, the
 *  hardware, and Herd's server starting or stopping. Tokens, engine and hardware are polled
 *  only while a provider answers a token; once every answer is None they are read again only
 *  when the Herd window regains focus. */
export function useRecheckRevision(active: boolean): string {
  const [recheck, setRecheck] = useState("");
  const [hardware, setHardware] = useState("");
  const server = useAppStore((s) => serverRevision(s.server));

  useEffect(() => {
    if (!active) return;
    // An empty key means no launch policy provider checks launches: then nothing the hardware
    // does can change a check, so it is not read.
    let hardwareRead = false;
    const hardwareWatch = createHardwareWatch(() => api.getHardwareInfo(), setHardware);
    const poller = createRecheckPoller(() => api.launchRecheck(), (key) => {
      setRecheck(key);
      if (key !== "" && !hardwareRead) {
        hardwareRead = true;
        hardwareWatch.start();
      }
    }, RECHECK_INTERVAL_MS, BROWSER_TIMERS, (poll) => hardwareWatch.setPolling(poll));
    poller.start();
    const wake = () => {
      if (document.visibilityState === "hidden") return;
      poller.wake();
      if (hardwareRead) hardwareWatch.wake();
    };
    window.addEventListener("focus", wake);
    document.addEventListener("visibilitychange", wake);
    return () => {
      window.removeEventListener("focus", wake);
      document.removeEventListener("visibilitychange", wake);
      poller.stop();
      hardwareWatch.stop();
    };
  }, [active]);

  return `${server}|${hardware}|${recheck}`;
}

/** The launch check of `config`, rerun a moment after it changes or after a recheck trigger
 *  fires (`useRecheckRevision`). The check shows only while it answers the current config. */
export function useLaunchCheck(
  config: ServerConfig | null,
  opts: { enabled: boolean; revision: string; replacingCurrent?: boolean },
): { decision: LaunchCheck | null; recheck: () => void } {
  const [result, setResult] = useState<{ key: string; decision: LaunchCheck | null } | null>(null);
  // Which form each request answers, so that a check rerun by a trigger alone keeps showing
  // the last answer for the same form until its new answer arrives.
  const forms = useRef(new Map<string, string>());
  const checker = useRef<LaunchChecker<LaunchCheck> | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    const made = createLaunchChecker<LaunchCheck>((key, decision) => setResult({ key, decision }));
    checker.current = made;
    return () => {
      made.cancel();
      checker.current = null;
    };
  }, []);

  const { enabled, revision, replacingCurrent } = opts;
  const active = enabled && !!config && !!config.model_path;
  const triggers = useRecheckRevision(active);
  const form = config && active ? checkKey(config, revision, replacingCurrent) : null;
  const key = config && active ? checkKey(config, `${revision}|${triggers}`, replacingCurrent) : null;

  useEffect(() => {
    if (!config || key === null) {
      checker.current?.cancel();
      return;
    }
    if (forms.current.size > 64) {
      // Keep the entry for the answer on screen, so it stays shown until the new one arrives.
      const shown = result !== null ? forms.current.get(result.key) : undefined;
      forms.current.clear();
      if (result !== null && shown !== undefined) forms.current.set(result.key, shown);
    }
    forms.current.set(key, form ?? "");
    checker.current?.request(key, () => api.checkLaunch(config, !!replacingCurrent));
    // The key stands for config, revision, the recheck triggers and replacingCurrent.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, attempt]);

  const recheck = useCallback(() => setAttempt((n) => n + 1), []);
  const answers = result !== null && key !== null
    && (result.key === key || (form !== null && forms.current.get(result.key) === form));
  return { decision: answers ? result.decision : null, recheck };
}
