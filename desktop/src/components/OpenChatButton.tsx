import { useState } from "react";
import { api } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { formatError } from "../lib/errorText";
import { useShortWindow } from "../lib/shortWindow";
import { FullText } from "./ui/FullText";

/** The browser URL of a server endpoint (host:port). A wildcard bind address
 *  is not one a browser can reach, so it becomes loopback; IPv6 loopback
 *  becomes `localhost`. The backend opener accepts only loopback http:// URLs. */
export function chatUrl(endpoint: string): string {
  const url = new URL(`http://${endpoint}/`);
  if (url.username || url.password || url.pathname !== "/" || url.search || url.hash) {
    throw new Error("The server endpoint must contain only a host and port.");
  }
  if (url.hostname === "0.0.0.0") url.hostname = "127.0.0.1";
  if (url.hostname === "[::]" || url.hostname === "[::1]") url.hostname = "localhost";
  return url.href;
}

/** Whether the backend opener accepts this chat URL: its host is `localhost`,
 *  `[::1]` or in 127.0.0.0/8. A server bound to a LAN address is not one. */
export function opensInIon(url: string): boolean {
  const host = new URL(url).hostname;
  return host === "localhost" || host === "[::1]" || /^127\.\d+\.\d+\.\d+$/.test(host);
}

/** The chat URL when the endpoint has one ion will not open, else null. */
function remoteChatUrl(endpoint: string): string | null {
  try {
    const url = chatUrl(endpoint);
    return opensInIon(url) ? null : url;
  } catch {
    return null;
  }
}

/** Opens llama-server's built-in chat page in the browser. mlx_lm.server
 *  has none, so nothing renders on MLX. A server bound to a LAN address
 *  shows its address to open by hand, since the backend opener refuses it.
 *  `engine` is the running server's; without it the button reads the
 *  platform's from the store. A failure to open goes to `onError` when it is
 *  given, else it shows below the button. */
export function OpenChatButton({ endpoint, className, engine: given, onError }: {
  endpoint?: string; className: string; engine?: "mlx" | "llamacpp"; onError?(message: string): void;
}) {
  const platformEngine = useAppStore((s) => s.platform?.engine);
  const engine = given ?? platformEngine;
  const [error, setError] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const short = useShortWindow();
  if (engine !== "llamacpp" || !endpoint) return null;
  const remote = remoteChatUrl(endpoint);
  if (remote) {
    const address = <span className="font-mono text-zinc-200 select-text">{remote}</span>;
    // One line in a short window, so the address comes first there: the end of the line is what is cut.
    if (short) {
      return (
        <FullText lines={1} text={`Open ${remote} in your browser. ion opens the chat page only on a loopback address.`} className="max-w-sm text-xs text-zinc-400">
          Open {address} in your browser. ion opens the chat page only on a loopback address.
        </FullText>
      );
    }
    // At most three lines beside the running server's buttons; whole on focus.
    return (
      <FullText lines={3} text={`ion opens the chat page only on a loopback address. Open ${remote} in your browser.`} className="max-w-sm text-xs text-zinc-400">
        ion opens the chat page only on a loopback address. Open {address} in your browser.
      </FullText>
    );
  }
  const handleOpen = async () => {
    if (opening) return;
    setError(null);
    setOpening(true);
    try {
      await api.openExternalUrl(chatUrl(endpoint));
    } catch (e) {
      const message = `Could not open chat: ${formatError(e, "Try opening the server address in your browser.")}`;
      if (onError) onError(message);
      else setError(message);
    } finally {
      setOpening(false);
    }
  };
  return (
    <div>
      <button onClick={handleOpen} disabled={opening} className={`${className} disabled:opacity-50`}>
        {opening ? "Opening..." : "Open chat"}
      </button>
      {error && <div role="alert" className="mt-2 max-w-sm"><FullText lines={2} text={error} className="text-xs text-rose-400" /></div>}
    </div>
  );
}
