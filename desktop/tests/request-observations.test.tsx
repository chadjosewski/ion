// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "../src/api/tauri";
import { RequestObservations, shownSlot } from "../src/components/home/RequestObservations";

vi.mock("../src/api/tauri", () => ({ api: { getRequestObservations: vi.fn() } }));
type Answer = Awaited<ReturnType<typeof api.getRequestObservations>>;
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let pending: { serverId: number; finish: (answer: Answer) => void; fail: (error: Error) => void }[];
const available = (serverId = 1): Answer => ({ status: "available", server_id: serverId, slots: [
  { id: 0, context_size: 4096, state: "active", values: { temperature: 0.73, top_p: 0.91, top_k: 40, min_p: 0.05, repeat_penalty: 1.1, presence_penalty: 0, frequency_penalty: 0, seed: 123, max_tokens: 64 } },
  { id: 1, context_size: 2048, state: "previous", values: { temperature: 0.42, seed: 4294967295 } },
  { id: 2, context_size: 2048, state: "unused", values: {} },
] });
const render = async (serverId = 1) => { await act(async () => { root.render(<RequestObservations serverId={serverId} />); }); };
const toggle = async (open: boolean) => { await act(async () => {
  const details = container.querySelector("details")!;
  const toggled = new Promise<void>(resolve => details.addEventListener("toggle", () => resolve(), { once: true }));
  details.open = open;
  await toggled;
}); };
const pick = async (id: string) => { await act(async () => {
  const picker = container.querySelector("select[aria-label='Slot']") as HTMLSelectElement;
  picker.value = id;
  picker.dispatchEvent(new Event("change", { bubbles: true }));
}); };
const refresh = async () => { await act(async () => { container.querySelector("button")!.click(); }); };
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  pending = [];
  vi.mocked(api.getRequestObservations).mockImplementation(serverId => new Promise((finish, fail) => pending.push({ serverId, finish, fail })));
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => { root.unmount(); });
  container.remove();
  vi.resetAllMocks();
});

it("fetches only on opening or Refresh and distinguishes active, previous and unused slots", async () => {
  await render();
  expect(pending).toHaveLength(0);
  expect(container.textContent).toBe("Observed request values");
  await render(2);
  expect(pending).toHaveLength(0);
  await toggle(true);
  expect(pending).toHaveLength(1);
  expect(pending[0].serverId).toBe(2);
  expect(container.textContent).toContain("Reading request values");
  await act(async () => { pending[0].finish(available(2)); });
  // One slot at a time, the active one first; the picker names every slot.
  const picker = container.querySelector("select[aria-label='Slot']") as HTMLSelectElement;
  expect([...picker.options].map(option => option.textContent)).toEqual([
    "Slot 0: Active request", "Slot 1: Previous request (idle)", "Slot 2: Unused — no request values",
  ]);
  expect(container.querySelectorAll("section")).toHaveLength(1);
  let slot = container.querySelector("section[aria-label='Slot 0']")!;
  expect(slot.textContent).toContain("Active request");
  expect(slot.textContent).toContain("4096 tokens");
  expect([...slot.querySelectorAll("dd")].map(node => node.textContent)).toEqual(["0.73", "0.91", "40", "0.05", "1.1", "0", "0", "123", "64"]);
  await pick("1");
  expect(container.querySelectorAll("section")).toHaveLength(1);
  slot = container.querySelector("section[aria-label='Slot 1']")!;
  expect(slot.textContent).toContain("Previous request (idle)");
  expect(slot.textContent).toContain("2048 tokens");
  expect(slot.textContent).toContain("0.42");
  expect(slot.textContent).toContain("4294967295 (random-seed marker)");
  await pick("2");
  slot = container.querySelector("section[aria-label='Slot 2']")!;
  expect(slot.textContent).toContain("Unused — no request values");
  expect(slot.querySelector("dl")).toBeNull();
  expect(container.textContent).toContain("may inherit server defaults");
  await render(2);
  expect(pending).toHaveLength(1);
  await toggle(false);
  expect(container.querySelector("section")).toBeNull();
  expect(pending).toHaveLength(1);
  await toggle(true);
  expect(pending).toHaveLength(2);
  expect(container.querySelector("section")).toBeNull();
});

it("hides stale values during Refresh, unavailable replies and errors, then permits retry", async () => {
  await render();
  await toggle(true);
  await act(async () => { pending[0].finish(available()); });
  expect(container.querySelectorAll("section")).toHaveLength(1);
  await refresh();
  expect(container.querySelector("section")).toBeNull();
  expect(container.textContent).toContain("Reading request values");
  await act(async () => { pending[1].finish({ status: "unavailable", server_id: 1, reason: "Slots disabled" }); });
  expect(container.textContent).toContain("Slots disabled");
  expect(container.querySelector("section")).toBeNull();
  await refresh();
  expect(container.textContent).not.toContain("Slots disabled");
  await act(async () => { pending[2].fail(new Error("private endpoint detail")); });
  expect(container.textContent).toContain("Could not read request values");
  expect(container.textContent).not.toContain("private endpoint detail");
  expect(container.querySelector("section")).toBeNull();
  await refresh();
  await act(async () => { pending[3].finish(available()); });
  expect(container.querySelectorAll("section")).toHaveLength(1);
});

it("keeps loaded observations when an already-open details sends another toggle", async () => {
  await render();
  await toggle(true);
  await act(async () => { pending[0].finish(available()); });
  await act(async () => {
    container.querySelector("details")!.dispatchEvent(new Event("toggle"));
  });
  expect(container.querySelectorAll("section")).toHaveLength(1);
  expect(pending).toHaveLength(1);
});

it("clears values on generation change and ignores late requests and mismatched server identities", async () => {
  await render();
  await toggle(true);
  await act(async () => { pending[0].finish(available()); });
  await render(2);
  expect(container.querySelector("section")).toBeNull();
  expect(pending[1].serverId).toBe(2);
  await render(3);
  expect(pending[2].serverId).toBe(3);
  await act(async () => { pending[1].finish(available(2)); });
  expect(container.querySelector("section")).toBeNull();
  expect(container.textContent).toContain("Reading request values");
  await act(async () => { pending[2].finish(available(99)); });
  expect(container.querySelector("section")).toBeNull();
  expect(container.textContent).toContain("The server changed");
  await refresh();
  await refresh();
  await act(async () => { pending[3].finish(available(3)); });
  expect(container.querySelector("section")).toBeNull();
  await act(async () => { pending[4].finish(available(3)); });
  expect(container.querySelectorAll("section")).toHaveLength(1);
});

it("keeps the chosen slot across Refresh while the server reports it, else shows the active one", async () => {
  await render();
  await toggle(true);
  await act(async () => { pending[0].finish(available()); });
  await pick("1");
  await refresh();
  await act(async () => { pending[1].finish(available()); });
  expect(container.querySelector("section")?.getAttribute("aria-label")).toBe("Slot 1");
  const slots = (available() as Extract<Answer, { status: "available" }>).slots;
  expect(shownSlot(slots, 2)?.id).toBe(2);
  expect(shownSlot(slots, 9)?.id).toBe(0);
  expect(shownSlot(slots.slice(1), null)?.id).toBe(1);
  expect(shownSlot(slots.slice(2), null)?.id).toBe(2);
  expect(shownSlot([], null)).toBeNull();
});

it("has no slot picker for a single slot", async () => {
  await render();
  await toggle(true);
  const one = available() as Extract<Answer, { status: "available" }>;
  await act(async () => { pending[0].finish({ ...one, slots: one.slots.slice(0, 1) }); });
  expect(container.querySelector("select")).toBeNull();
  expect(container.querySelector("section")?.getAttribute("aria-label")).toBe("Slot 0");
});
