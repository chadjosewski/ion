import { useState } from "react";
import { api } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { formatError } from "../lib/errorText";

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
export function opensInHerd(url: string): boolean {
  const host = new URL(url).hostname;
  return host === "localhost" || host === "[::1]" || /^127\.\d+\.\d+\.\d+$/.test(host);
}

/** The chat URL when the endpoint has one Herd will not open, else null. */
function remoteChatUrl(endpoint: string): string | null {
  try {
    const url = chatUrl(endpoint);
    return opensInHerd(url) ? null : url;
  } catch {
    return null;
  }
}

/** Opens llama-server's built-in chat page in the browser. mlx_lm.server
 *  has none, so nothing renders on MLX. A server bound to a LAN address
 *  shows its address to open by hand, since the backend opener refuses it.
 *  `engine` is the running server's; without it the button reads the
 *  platform's from the store. */
export function OpenChatButton({ endpoint, className, engine: given }: { endpoint?: string; className: string; engine?: "mlx" | "llamacpp" }) {
  const platformEngine = useAppStore((s) => s.platform?.engine);
  const engine = given ?? platformEngine;
  const [error, setError] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  if (engine !== "llamacpp" || !endpoint) return null;
  const remote = remoteChatUrl(endpoint);
  if (remote) {
    return (
      <p className="text-xs text-zinc-400 max-w-sm">
        Herd opens the chat page only on a loopback address. Open <span className="font-mono text-zinc-200 select-text">{remote}</span> in your browser.
      </p>
    );
  }
  const handleOpen = async () => {
    if (opening) return;
    setError(null);
    setOpening(true);
    try {
      await api.openExternalUrl(chatUrl(endpoint));
    } catch (e) {
      setError(`Could not open chat: ${formatError(e, "Try opening the server address in your browser.")}`);
    } finally {
      setOpening(false);
    }
  };
  return (
    <div>
      <button onClick={handleOpen} disabled={opening} className={`${className} disabled:opacity-50`}>
        {opening ? "Opening..." : "Open chat"}
      </button>
      {error && <div role="alert" className="mt-2 text-xs text-rose-400 max-w-sm">{error}</div>}
    </div>
  );
}
