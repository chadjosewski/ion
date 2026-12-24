import { useRef, useState } from "react";
import { api, type CopyKeyStatus } from "../../api/tauri";
import { errorText } from "../../lib/errorText";

/** Copy API key: what the last copy did, shown only for the endpoint it was made for. A failure goes
 *  to `setError` as it was at the click. */
export function useCopyKey(setError: (text: string | null) => void) {
  const [keyStatus, setKeyStatus] = useState<{ endpoint: string; status: CopyKeyStatus } | null>(null);
  // A copy can wait up to ten seconds for the clipboard; clicks meanwhile start no second copy.
  const copyingKey = useRef(false);
  const copy = async (endpoint: string) => {
    if (copyingKey.current) return;
    copyingKey.current = true;
    setError(null);
    try {
      setKeyStatus({ endpoint, status: await api.copyEngineKey() });
    } catch (e) {
      setError(errorText(e, "ion could not copy the API key."));
    } finally {
      copyingKey.current = false;
    }
  };
  return { copy, statusFor: (endpoint: string) => (keyStatus?.endpoint === endpoint ? keyStatus.status : null) };
}
