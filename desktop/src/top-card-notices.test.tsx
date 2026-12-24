// @vitest-environment jsdom
// What the top card's last Start and its saves leave on the panel: a Start's refusal stays under its
// own heading until the user acts on the card, so an Options edit ends it even when the edit is
// typed back; a new auto-start default passes the backend's note on.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type Decision, type LocalModel, type Preset } from "./api/tauri";
import { LAST_START_REFUSED } from "./components/home/TopCard";
import { CHECK_DELAY_MS } from "./lib/launchCheck";
import { Home } from "./pages/Home";
import { NO_START_OUTCOME, useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const admit: Decision = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const refused: Decision = { ...admit, outcome: "refuse", headline: "Needs more memory." };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [coding], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined as never);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false, server: previous.server, startOutcome: NO_START_OUTCOME });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
  vi.useRealTimers();
});

/** Lets `ms` of fake time pass, and the promises and renders it lets run. */
const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const flush = () => pass(0);
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const tabNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === label)!;
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
/** Types into a field at once; the edit reaches Home only after its check delay. */
async function typeNow(id: string, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(id), value);
    field(id).dispatchEvent(new Event("input", { bubbles: true }));
  });
}
const refusalShown = () => container.textContent?.includes(LAST_START_REFUSED) ?? false;

/** Selects coding-32k, presses Start, which the launch policy refuses for good, and opens Fit check. */
async function refusedStart() {
  vi.useFakeTimers();
  const start = vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: refused } as never);
  await act(async () => root.render(<Home />));
  await flush();
  await flush();
  await click(rowButton("setup:p1"));
  await pass(CHECK_DELAY_MS + 50);
  expect(buttonNamed("Start server")?.disabled).toBe(false);
  await click(buttonNamed("Start server")!);
  await pass(50);
  expect(start).toHaveBeenCalledTimes(1);
  await click(tabNamed("Fit check"));
  expect(refusalShown()).toBe(true);
  expect(field("ctx_size").value).toBe("32768");
}

for (const settles of [false, true]) {
  it(`keeps a Start's refusal gone after an Options edit typed back${settles ? ", once the first edit reached Home" : ", before either edit reached Home"}`, async () => {
    await refusedStart();
    await typeNow("ctx_size", "4096");
    expect(refusalShown()).toBe(false);
    if (settles) await pass(CHECK_DELAY_MS + 50);
    // The original value again: the configuration, and with it the refusal's key, are the refused ones.
    await typeNow("ctx_size", "32768");
    expect(refusalShown()).toBe(false);
    await pass(CHECK_DELAY_MS + 50);
    expect(field("ctx_size").value).toBe("32768");
    expect(refusalShown()).toBe(false);
    // A newer answer for the card changes nothing: the user acted on it.
    await pass(1000);
    expect(refusalShown()).toBe(false);
  });
}

it("passes the backend's note on when a preset row becomes the auto-start default", async () => {
  const note = "Auto-start still launches the previous default.";
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: false, note });
  await act(async () => root.render(<Home />));
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
  await act(async () => { rowButton("setup:p1").click(); });
  await act(async () => { buttonNamed("Set as auto-start default")!.click(); });
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
  expect(setDefault.mock.calls).toEqual([["p1"]]);
  const saved = container.querySelector('[data-notice="default-saved"]');
  expect(saved?.textContent).toContain("Auto-Start Default Saved");
  expect(saved?.textContent).toContain(note);
});
