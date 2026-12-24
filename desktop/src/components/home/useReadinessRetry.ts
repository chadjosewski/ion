import { useRef, useState } from "react";
import { api, type ServerState } from "../../api/tauri";
import { errorCode, errorText } from "../../lib/errorText";
import { readinessUnknown, useAppStore } from "../../store/appStore";

/** Retry checks ion's own server again once its readiness is unknown: the same process, so it never
 *  starts one. A refusal (its readiness is no longer unknown) is a note, kept only while the server
 *  reports the same checks; any other failure an error, which goes to `setError` as it was at the
 *  click. */
export function useReadinessRetry(setError: (text: string | null) => void) {
  const [retrying, setRetrying] = useState(false);
  const [retryNote, setRetryNote] = useState<{ id: number; attempt: number; text: string } | null>(null);
  const retryingNow = useRef(false);
  const retry = async () => {
    const st = useAppStore.getState();
    if (retryingNow.current || st.serverBusy || readinessUnknown(st.server) === null) return;
    const id = st.server.id;
    const attempt = st.server.readiness?.attempt ?? 1;
    retryingNow.current = true;
    setRetrying(true);
    setRetryNote(null);
    setError(null);
    try {
      await api.recheckServerReadiness(id);
    } catch (e) {
      const text = errorText(e, "ion could not check the server again.");
      if (errorCode(e) === "conflict") setRetryNote({ id, attempt, text });
      else setError(text);
    } finally {
      retryingNow.current = false;
      setRetrying(false);
    }
  };
  /** The refusal's text while `server` still reports the checks it answered, else null. */
  const note = (server: ServerState): string | null =>
    retryNote !== null && retryNote.id === server.id && retryNote.attempt === (server.readiness?.attempt ?? 1) && server.phase === "starting"
      ? retryNote.text : null;
  return { retrying, retry, note };
}
