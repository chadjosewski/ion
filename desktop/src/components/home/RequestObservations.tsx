import { useEffect, useState } from "react";
import { api, type LaunchRecord, type ObservedRequestSlot } from "../../api/tauri";
import { REPEATED_TEXT } from "../../lib/fieldLabels";
import { useShortWindow } from "../../lib/shortWindow";
import { FullText } from "../ui/FullText";

type Observations = Awaited<ReturnType<typeof api.getRequestObservations>>;
const LABELS = {
  temperature: "Temperature", top_p: "Top P", top_k: "Top K", min_p: "Min P",
  repeat_penalty: "Repeat penalty", presence_penalty: "Presence penalty",
  frequency_penalty: "Frequency penalty", seed: "Seed", max_tokens: "Maximum output tokens",
} as const;
const EXPLANATION = "Request parameters reported by the running server; they may inherit server defaults. They are independent of candidate edits and do not change your editable launch defaults. Maximum output tokens of -1 means the server default; seed 4294967295 is the random-seed marker. Active slots show the current request. Idle slots show the previous request; unused slots have no request values.";

function stateText(state: ObservedRequestSlot["state"]): string {
  return state === "active" ? "Active request" : state === "previous" ? "Previous request (idle)" : "Unused — no request values";
}

/** Whether a server was started with Repeated text on, whatever its setup says now. */
export function asksForRepeatedText(launch: LaunchRecord | null | undefined): boolean {
  return launch?.args.some(({ words }) => words.some((word, at) => word === "--spec-type" && words[at + 1] === REPEATED_TEXT)) ?? false;
}

/** What the engine says about Repeated text: it can start without it and only write that to its log. */
function repeatedTextLine(uses: boolean | null | undefined): string {
  return uses == null ? "Repeated text: not known" : uses ? "Repeated text: on" : "Repeated text: engine runs without it";
}

/** The slot shown: the chosen one while the server still reports it, else the first active slot,
 *  else the first idle slot with a previous request, else the first slot. */
export function shownSlot(slots: ObservedRequestSlot[], chosen: number | null): ObservedRequestSlot | null {
  return slots.find(slot => slot.id === chosen)
    ?? slots.find(slot => slot.state === "active")
    ?? slots.find(slot => slot.state === "previous")
    ?? slots[0] ?? null;
}

/** The running server's request values, one slot at a time: the height stays the same however
 *  many slots the server has, so the Live tab fits its box without scrolling. With `repeatedText`,
 *  a server started with that choice, the line with Refresh says whether the engine uses it. */
export function RequestObservations({ serverId, repeatedText = false }: { serverId: number; repeatedText?: boolean }) {
  const short = useShortWindow();
  const [open, setOpen] = useState(false);
  const [refresh, setRefresh] = useState(0);
  const [chosen, setChosen] = useState<number | null>(null);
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
  const slots = result?.status === "available" ? result.slots : [];
  const slot = shownSlot(slots, chosen);
  const speedUp = repeatedText && shown ? repeatedTextLine(result?.status === "available" ? result.speculative : null) : null;
  const slotLine = slot && `Slot ${slot.id}: ${stateText(slot.state)} · Context size: ${slot.context_size} tokens`;
  return <details open={open} onToggle={event => {
    const nextOpen = event.currentTarget.open;
    if (nextOpen === open) return;
    setSnapshot(null);
    setOpen(nextOpen);
  }} className="rounded-lg border border-zinc-800 p-3 short:p-2">
    <summary className="cursor-pointer text-xs text-zinc-300">Observed request values</summary>
    {open && <div className="mt-2 space-y-2 text-xs text-zinc-400 short:mt-1 short:space-y-1">
      {short ? <FullText lines={2} text={EXPLANATION} /> : <p>{EXPLANATION}</p>}
      <div className="flex min-w-0 items-center gap-2">
        <button type="button" onClick={() => { setSnapshot(null); setRefresh(value => value + 1); }}
          className="shrink-0 rounded border border-zinc-700 px-3 py-0.5 text-zinc-300">Refresh</button>
        {slots.length > 1 && slot && <select aria-label="Slot" value={slot.id}
          onChange={event => setChosen(Number(event.currentTarget.value))}
          className="min-w-0 truncate rounded border border-zinc-700 bg-zinc-900 px-2 py-0.5 text-zinc-300">
          {slots.map(item => <option key={item.id} value={item.id}>Slot {item.id}: {stateText(item.state)}</option>)}
        </select>}
        {slots.length > 1 && <span className="shrink-0 text-zinc-500">{slots.length} slots</span>}
        {speedUp && <span role="status" className={`shrink-0 ${result?.status === "available" && result.speculative === false ? "text-orange-300" : ""}`}>{speedUp}</span>}
      </div>
      {!shown && <p role="status">Reading request values…</p>}
      {unavailable && <p role="status" title={`Request values unavailable: ${unavailable}`} className="line-clamp-2">Request values unavailable: {unavailable}</p>}
      {result?.status === "available" && slots.length === 0 && <p>No request slots were reported.</p>}
      {slot && <section aria-label={`Slot ${slot.id}`} className="rounded border border-zinc-800 p-2">
        <p title={slotLine ?? undefined} className="truncate text-zinc-300">{slotLine}</p>
        {slot.state !== "unused" && <dl className="mt-1 grid grid-cols-2 gap-x-4 gap-y-0.5">
          {Object.entries(LABELS).map(([key, label]) => {
            const value = slot.values[key as keyof typeof LABELS];
            if (value == null) return null;
            const text = `${value}${key === "seed" && value === 4294967295 ? " (random-seed marker)" : ""}`;
            return <div key={key} className="flex min-w-0 gap-2"><dt className="shrink-0">{label}</dt><dd title={text} className="min-w-0 truncate text-zinc-300">{text}</dd></div>;
          })}
        </dl>}
      </section>}
    </div>}
  </details>;
}
