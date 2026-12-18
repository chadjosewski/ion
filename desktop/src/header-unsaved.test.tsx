// @vitest-environment jsdom
// The header's unsaved changes: an orange count that never shrinks, and after it the changed fields'
// names, which may be cut short and show whole on focus. No box in the header clips the count.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ServerConfig } from "./api/tauri";
import { TopCardView, type RunningServer, type TopCardViewProps } from "./components/home/TopCard";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const config: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, extensions: {} };
const view = { kind: "fits" as const, text: "", context: null, rechecking: false, pending: false, checkedAt: null };
const running: RunningServer = { owner: "managed", model: "a.gguf", endpoint: "127.0.0.1:8080", context: 16384, engine: "llamacpp", keyStatus: null, phase: "ready" };
const longName = "Qwen3 30B Instruct long context for coding agents and tools";

function props(extra: Partial<TopCardViewProps>): TopCardViewProps {
  return {
    card: { kind: "config", rowId: "setup:p1", config, label: "Selected", setupName: longName }, kind: "preset", view, decision: null, canStart: true,
    format: "GGUF", badge: null, fields: { basics: <div>BASICS</div>, runtime: null, generation: null, placement: null },
    tab: "basics", onTab() {}, menu: [], running: null, switchCheck: null, stopping: null, previous: null,
    onStart() {}, onStop() {}, onRecheck() {}, onAction() {}, onStartPrevious() {}, onUpdate() {}, onCreate() {}, onCopyKey() {}, onClearSelection() {},
    ...extra,
  };
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
});

const cards: [string, Partial<TopCardViewProps>][] = [
  ["a preset's configuration card", {}],
  ["a model's configuration card", { kind: "model", card: { kind: "config", rowId: "model:/m/a.gguf", config, label: "Selected", setupName: null } }],
  ["the running card", { card: { kind: "running", owner: "managed", rowId: "setup:p1", config, setupName: longName }, running, live: <div>LIVE</div> }],
];

it.each(cards)("keeps the unsaved count whole on %s, with the changed fields after it", async (_name, extra) => {
  await act(async () => { root.render(<TopCardView {...props({ ...extra, unsaved: ["Context size", "Temperature"] })} />); });
  const section = container.querySelector("section")!;
  const count = container.querySelector<HTMLElement>("[data-unsaved-count]")!;
  expect(count.textContent).toBe("2 unsaved");
  // It never shrinks or wraps, in orange, and its title holds the whole sentence for the pointer.
  expect([...count.classList]).toEqual(expect.arrayContaining(["shrink-0", "whitespace-nowrap", "text-orange-300"]));
  expect(count.title).toBe("2 unsaved changes: Context size, Temperature");
  // No box inside the card clips it: the nearest box that hides overflow is the card itself.
  expect(count.parentElement!.closest(".overflow-hidden")).toBe(section);
  // The changed fields follow it on the same line, cut short when the line is narrow, and whole on focus.
  const list = container.querySelector<HTMLElement>("[data-unsaved]")!;
  expect(list.previousElementSibling).toBe(count);
  expect(list.classList).toContain("min-w-0");
  const names = list.querySelector<HTMLElement>("[data-full-text]")!;
  expect(names.textContent).toBe("Context size, Temperature");
  expect(names.title).toBe("2 unsaved changes: Context size, Temperature");
  expect(names.tabIndex).toBe(0);
  expect(names.classList).toContain("text-orange-300");
});

it("counts one change as 1 unsaved, and shows nothing without changes", async () => {
  await act(async () => { root.render(<TopCardView {...props({ unsaved: ["Context size"] })} />); });
  expect(container.querySelector("[data-unsaved-count]")?.textContent).toBe("1 unsaved");
  expect(container.querySelector("[data-unsaved] [data-full-text]")?.getAttribute("title")).toBe("1 unsaved change: Context size");
  await act(async () => { root.render(<TopCardView {...props({ unsaved: [] })} />); });
  expect(container.querySelector("[data-unsaved-count], [data-unsaved]")).toBeNull();
});

it("lets a configuration card's named save button and name field narrow in a narrow header, so the count keeps its room", async () => {
  await act(async () => { root.render(<TopCardView {...props({ unsaved: ["Context size"] })} />); });
  const header = container.querySelector<HTMLElement>("[data-unsaved-count]")!.closest<HTMLElement>(".\\@container\\/header")!;
  expect(header).not.toBeNull();
  const saveTo = [...header.querySelectorAll("button")].find((b) => b.textContent === `Save to "${longName}"`)!;
  expect([...saveTo.classList]).toEqual(expect.arrayContaining(["max-w-[10rem]", "truncate", "@max-[40rem]/header:max-w-[5rem]"]));
  // The crumb, name and file name give way in a box of their own, before the kind and the format.
  const spans = [...header.querySelectorAll("span")];
  const names = spans.find((s) => s.textContent === longName)!.parentElement!;
  expect(names.classList).toContain("overflow-hidden");
  expect(names.contains(spans.find((s) => s.textContent === "Selected")!)).toBe(true);
  expect(names.contains(spans.find((s) => s.textContent === "GGUF")!)).toBe(false);
  expect(names.contains(spans.find((s) => s.textContent === "PRESET")!)).toBe(false);
  await act(async () => { [...header.querySelectorAll("button")].find((b) => b.textContent === "Save as new…")!.click(); });
  expect(header.querySelector<HTMLInputElement>('input[aria-label="Preset name"]')!.classList).toContain("@max-[40rem]/header:w-24");
});
