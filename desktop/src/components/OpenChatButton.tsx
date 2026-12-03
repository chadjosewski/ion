import { open } from "@tauri-apps/plugin-shell";
import { useState } from "react";
import { useAppStore } from "../store/appStore";
import { formatError } from "../lib/errorText";

/** The browser URL of a server endpoint (host:port). A wildcard bind address
 *  is not one a browser can reach, so it becomes loopback; `localhost` for
 *  IPv6 loopback, since the shell plugin's default scope accepts hostname URLs. */
export function chatUrl(endpoint: string): string {
  const url = new URL(`http://${endpoint}/`);
  if (url.username || url.password || url.pathname !== "/" || url.search || url.hash) {
    throw new Error("The server endpoint must contain only a host and port.");
  }
  if (url.hostname === "0.0.0.0") url.hostname = "127.0.0.1";
  if (url.hostname === "[::]" || url.hostname === "[::1]") url.hostname = "localhost";
  return url.href;
}

/** Opens llama-server's built-in chat page in the browser. mlx_lm.server
 *  has none, so nothing renders on MLX. `engine` is the running server's;
 *  without it the button reads the platform's from the store. */
export function OpenChatButton({ endpoint, className, engine: given }: { endpoint?: string; className: string; engine?: "mlx" | "llamacpp" }) {
  const platformEngine = useAppStore((s) => s.platform?.engine);
  const engine = given ?? platformEngine;
  const [error, setError] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  if (engine !== "llamacpp" || !endpoint) return null;
  const handleOpen = async () => {
    if (opening) return;
    setError(null);
    setOpening(true);
    try {
      await open(chatUrl(endpoint));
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
