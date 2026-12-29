import { useEffect, useId, useState } from "react";
import { api, type ServerStatus } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { connectionModelId, connectionSnapshotKey, copyConnectionValue, mlxConnectionState } from "../lib/chatConnection";

export function MlxAccessNotice() {
  return (
    <p className="text-[11px] leading-relaxed text-zinc-400">
      <span className="font-medium text-zinc-300">Local access:</span> Chat clients on this Mac can connect to MLX.
      Connections from other computers are not supported because MLX has no incoming API-key authentication.
      Hugging Face tokens authorize model downloads; they do not protect this server.
    </p>
  );
}

function CopyableValue({ label, value }: { label: string; value: string }) {
  const id = useId();
  const [copying, setCopying] = useState(false);
  const [notice, setNotice] = useState<{ copied: boolean; message: string } | null>(null);
  const copy = async () => {
    if (copying) return;
    setCopying(true);
    setNotice(null);
    const result = await copyConnectionValue(value, navigator.clipboard);
    setNotice(result);
    setCopying(false);
  };
  return (
    <div className="min-w-0">
      <label htmlFor={id} className="mb-1 block text-[11px] text-zinc-400">{label}</label>
      <div className="flex min-w-0 gap-2">
        <input id={id} value={value} readOnly onFocus={(event) => event.currentTarget.select()}
          className="mono min-w-0 flex-1 rounded border border-zinc-700 bg-zinc-950 px-2 py-1.5 text-xs text-zinc-200" />
        <button type="button" onClick={copy} disabled={copying} aria-label={`Copy ${label}`}
          className="shrink-0 rounded border border-zinc-700 px-2 py-1.5 text-xs text-sky-300 hover:bg-zinc-800 disabled:opacity-50">
          {copying ? "Copying…" : "Copy"}
        </button>
      </div>
      {notice && <p role="status" className={`mt-1 text-[11px] ${notice.copied ? "text-cyan-300" : "text-zinc-400"}`}>{notice.message}</p>}
    </div>
  );
}

/** MLX supplies an API, so show connection help instead of opening its 404 root URL: a button,
 *  and the connection details below it while it is expanded. */
export function MlxChatConnection({ className = "" }: { className?: string }) {
  const engine = useAppStore((state) => state.platform?.engine);
  const [expanded, setExpanded] = useState(false);
  const panelId = useId();
  if (engine !== "mlx") return null;
  return (
    <div className={`min-w-0 ${className}`}>
      <MlxChatButton expanded={expanded} controls={panelId} onClick={() => setExpanded(!expanded)} />
      {expanded && <MlxConnectionDetails id={panelId} className="mt-3" />}
    </div>
  );
}

/** The button that shows the chat client connection details (`controls` is their id): a disclosure
 *  when `expanded` is given, else it shows them where they are kept. */
export function MlxChatButton({ expanded, controls, onClick, className = "" }: { expanded?: boolean; controls: string; onClick(): void; className?: string }) {
  return (
    <button type="button" aria-expanded={expanded} aria-controls={controls} onClick={onClick}
      className={`rounded-lg border border-zinc-700 bg-zinc-800 px-4 py-2 short:py-1 text-xs text-zinc-200 hover:bg-zinc-700 ${className}`}>
      Connect a chat client
    </button>
  );
}

/** The chat client connection details of the running MLX server. The server's model ID is read
 *  while they show, and again on Refresh. */
export function MlxConnectionDetails({ id, className = "" }: { id: string; className?: string }) {
  const engine = useAppStore((state) => state.platform?.engine);
  const server = useAppStore((state) => state.server);
  const status = useAppStore((state) => state.serverStatus);
  const statusEpoch = useAppStore((state) => state.statusEpoch);
  const [refresh, setRefresh] = useState(0);
  const [probe, setProbe] = useState<{ key: string; status: ServerStatus | null; error: boolean } | null>(null);
  const connection = mlxConnectionState(server, status);
  const { target, phase } = connection;
  const snapshotKey = connectionSnapshotKey(server, status, statusEpoch);
  const key = JSON.stringify([snapshotKey, refresh]);

  useEffect(() => {
    if (engine !== "mlx" || phase !== "ready" || !target) return;
    let current = true;
    const isCurrent = () => {
      const latest = useAppStore.getState();
      return current && latest.platform?.engine === "mlx"
        && connectionSnapshotKey(latest.server, latest.serverStatus, latest.statusEpoch) === snapshotKey;
    };
    api.checkServerStatus(target.host, target.port)
      .then((result) => { if (isCurrent()) setProbe({ key, status: result, error: false }); })
      .catch(() => { if (isCurrent()) setProbe({ key, status: null, error: true }); });
    return () => { current = false; };
  }, [engine, phase, target?.host, target?.port, snapshotKey, key]);

  if (engine !== "mlx") return null;
  const currentProbe = probe?.key === key ? probe : null;
  const modelId = phase === "ready" && target && currentProbe
    ? connectionModelId(target, currentProbe.status, server) : null;
  const modelMessage = !currentProbe
    ? "Checking the server’s model ID…"
    : currentProbe.error || !currentProbe.status?.running
      ? "The endpoint is not answering. Check the running server on Home, then refresh these details."
      : "The model ID is unavailable. Check the model used to start this server; a list of cached models does not identify it.";
  return <MlxConnectionPanel id={id} className={className} connection={connection} modelId={modelId}
    modelMessage={modelMessage} onRefresh={() => setRefresh((value) => value + 1)} />;
}

export function MlxConnectionPanel({ id, className = "", connection, modelId, modelMessage, onRefresh }: {
  id: string;
  className?: string;
  connection: ReturnType<typeof mlxConnectionState>;
  modelId: string | null;
  modelMessage: string;
  onRefresh: () => void;
}) {
  const { target, phase, external } = connection;
  return (
    <section id={id} aria-label="Chat client connection" className={`space-y-3 rounded-lg border border-zinc-700 bg-zinc-900/70 p-3 ${className}`}>
      <p className="text-xs leading-relaxed text-zinc-300">{connection.message}</p>
      {target && <CopyableValue key={`url-${target.baseUrl}`} label="API base URL" value={target.baseUrl} />}
      {phase === "ready" && target && (modelId
        ? <div className="space-y-1"><CopyableValue key={`model-${modelId}`} label="Model ID" value={modelId} />
            <p className="text-[11px] text-zinc-400">This selects the model ion used to start this server.</p></div>
        : <p role="status" className="text-xs text-zinc-400">{modelMessage}</p>)}
      {phase === "ready" && target && <button type="button" onClick={onRefresh}
        className="text-xs text-sky-300 hover:text-sky-200">Refresh connection details</button>}
      <p className="text-[11px] leading-relaxed text-zinc-400">
        MLX has no built-in browser chat page. Use a chat client installed on this Mac.{" "}
        {external ? "External servers may require their own API key."
          : <>ion’s MLX server requires no API key; if your client requires a value, use a placeholder such as <span className="mono">local</span>.</>}
      </p>
      {!external && <p className="text-[11px] leading-relaxed text-zinc-400">
        A client that runs in a web browser cannot read the answers until you allow its address: add{" "}
        <span className="mono">--allowed-origins http://localhost:3000</span>, with the client’s own address, to Extra arguments and start the server again.
      </p>}
      <MlxAccessNotice />
    </section>
  );
}
