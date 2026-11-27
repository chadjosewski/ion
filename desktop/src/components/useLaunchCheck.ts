import { useEffect, useState } from "react";
import { api } from "../api/tauri";
import { BROWSER_TIMERS } from "../lib/launchCheck";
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
