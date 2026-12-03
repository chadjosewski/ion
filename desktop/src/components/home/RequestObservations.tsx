import { useEffect, useState } from "react";
import { api } from "../../api/tauri";

type Observations = Awaited<ReturnType<typeof api.getRequestObservations>>;
const LABELS = {
  temperature: "Temperature", top_p: "Top P", top_k: "Top K", min_p: "Min P",
  repeat_penalty: "Repeat penalty", presence_penalty: "Presence penalty",
  frequency_penalty: "Frequency penalty", seed: "Seed", max_tokens: "Maximum output tokens",
} as const;

export function RequestObservations({ serverId }: { serverId: number }) {
  const [open, setOpen] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [snapshot, setSnapshot] = useState<{ serverId: number; result?: Observations; error?: string } | null>(null);
  useEffect(() => {
    if (!open) return;
    let current = true;
    setSnapshot(null);
    api.getRequestObservations(serverId).then(result => {
      if (!current) return;
      setSnapshot(result.server_id === serverId
        ? { serverId, result }
        : { serverId, error: "The server changed. Refresh to read its request values." });
    }).catch(() => {
      if (current) setSnapshot({ serverId, error: "Could not read request values. Try refreshing." });
    });
    return () => { current = false; };
  }, [open, serverId, refresh]);
  const shown = snapshot?.serverId === serverId ? snapshot : null;
  const result = shown?.result;
  const unavailable = shown?.error ?? (result?.status === "unavailable" ? result.reason : null);
  return <details open={open} onToggle={event => {
    const nextOpen = event.currentTarget.open;
    if (nextOpen === open) return;
    setSnapshot(null);
    setOpen(nextOpen);
  }} className="rounded-lg border border-zinc-800 p-3">
    <summary className="cursor-pointer text-xs text-zinc-300">Observed request values</summary>
    {open && <div className="mt-3 space-y-3 text-xs text-zinc-400">
      <p>Request parameters reported by the running server; they may inherit server defaults. They are independent of candidate edits and do not change your editable launch defaults.</p>
      <p>Maximum output tokens of -1 means the server default; seed 4294967295 is the random-seed marker.</p>
      <p>Active slots show the current request. Idle slots show the previous request; unused slots have no request values.</p>
      <button type="button" onClick={() => { setSnapshot(null); setRefresh(value => value + 1); }}
        className="rounded border border-zinc-700 px-3 py-1 text-zinc-300">Refresh</button>
      {!shown && <p role="status">Reading request values…</p>}
      {unavailable && <p role="status">Request values unavailable: {unavailable}</p>}
      {result?.status === "available" && <div className="space-y-3">
        {result.slots.length === 0 && <p>No request slots were reported.</p>}
        {result.slots.map(slot => <section key={slot.id} aria-label={`Slot ${slot.id}`} className="rounded border border-zinc-800 p-2">
          <p className="text-zinc-300">Slot {slot.id}: {slot.state === "active" ? "Active request" : slot.state === "previous" ? "Previous request (idle)" : "Unused — no request values"}</p>
          <p>Context size: {slot.context_size} tokens</p>
          {slot.state !== "unused" && <dl className="mt-2 grid grid-cols-2 gap-x-3 gap-y-1">
            {Object.entries(LABELS).map(([key, label]) => {
              const value = slot.values[key as keyof typeof LABELS];
              return value == null ? null : <div key={key} className="contents"><dt>{label}</dt><dd>{value}{key === "seed" && value === 4294967295 ? " (random-seed marker)" : ""}</dd></div>;
            })}
          </dl>}
        </section>)}
      </div>}
    </div>}
  </details>;
}
