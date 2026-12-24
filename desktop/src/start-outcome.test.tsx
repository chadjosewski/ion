// @vitest-environment jsdom
// What a Start or a save leaves on the top card: a refused Start shows under its own heading until a
// Settings save, a refused save fills the card's refusal panel in place of the live check, and a
// Start that fails keeps its reason, with the previous configuration offered back after a switch.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LaunchCheck, type LocalModel, type Preset, type ServerConfig } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const refusal = (headline: string, findingText: string): LaunchCheck => ({
  outcome: "refuse", transient: false, blocks_save: true, headline, actions: [], working: [],
  findings: [{ field: "", value: null, provenance: null, limit: null, text: findingText }],
});

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ presets: [coding], default_id: null, last_used: null }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined as never);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false, server: previous.server });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
});

const wait = (ms: number) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
const flush = () => wait(0);
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const tab = (name: string) => [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === name)!;
const fitPanels = () => container.querySelector<HTMLElement>("[data-fit-panels]");
/** The names Fit check's picker lists, or the one panel's text when it shows only one. */
const panelNames = () => [...(fitPanels()?.querySelectorAll<HTMLOptionElement>('select[aria-label="Panel shown"] option') ?? [])].map((o) => o.textContent ?? "");
const errorNotice = () => container.querySelector('[data-notice="error"]')?.textContent ?? null;
async function type(id: string, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(id), value);
    field(id).dispatchEvent(new Event("input", { bubbles: true }));
  });
  // The edit reaches Home once its check delay has passed.
  await wait(450);
}
async function openSetup() {
  await act(async () => root.render(<Home />));
  await flush();
  await click(rowButton("setup:p1"));
  await wait(450);
}

it("keeps a refused Start under its own heading until a Settings save", async () => {
  vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: refusal("Needs more memory.", "Close other programs.") } as never);
  await openSetup();
  await click(buttonNamed("Start server")!);
  await flush();
  await click(tab("Fit check"));
  expect(fitPanels()?.textContent).toContain("The last start was refused");
  expect(fitPanels()?.textContent).toContain("Close other programs.");

  await act(async () => { useAppStore.getState().bumpSettingsRevision(); });
  await wait(450);
  expect(container.textContent).not.toContain("The last start was refused");
  expect(container.textContent).not.toContain("Close other programs.");
});

it("shows a refused Start only under its own heading, never also as the card's check", async () => {
  vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: refusal("Needs more memory.", "Close other programs.") } as never);
  await openSetup();
  // The check the refusal makes the card ask again stays unanswered, so the refusal is the card's newest answer.
  vi.mocked(api.checkLaunch).mockImplementation(() => new Promise(() => {}));
  await click(buttonNamed("Start server")!);
  await flush();
  await click(tab("Fit check"));
  expect(fitPanels()?.textContent).toContain("The last start was refused");
  expect(panelNames().some((name) => name.includes("This configuration"))).toBe(false);
});

it("shows a refused save's panel in Fit check in place of the live check", async () => {
  vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: refusal("Saves are paused on this computer.", "Ask the owner of this computer.") } as never);
  await openSetup();
  await type("ctx_size", "4096");
  await click(buttonNamed('Save to "coding-32k"')!);
  await flush();
  expect(container.querySelector('[data-notice="save-refused"]')?.textContent).toBe("Not saved: Saves are paused on this computer.");
  await click(tab("Fit check"));
  expect(fitPanels()?.textContent).toContain("Ask the owner of this computer.");
});

it("keeps the reason and offers the previous configuration back when the switch's Start fails after the stop", async () => {
  const running: ServerConfig = { model_path: "/m/b.gguf", host: "127.0.0.1", port: 8080 };
  useAppStore.setState({ server: { id: 7, phase: "ready", config: running, pid: 70, stop_error: null } });
  const stop = vi.spyOn(api, "stopServer").mockImplementation(async () => {
    useAppStore.setState({ server: { id: 7, phase: "stopped", config: null, pid: null, stop_error: null } });
  });
  const start = vi.spyOn(api, "startServer").mockRejectedValue(new Error("llama-server exited during startup."));
  await openSetup();
  await click(buttonNamed("Switch to this")!);
  await wait(50);
  expect(stop).toHaveBeenCalledWith(7);
  expect(start).toHaveBeenCalledTimes(1);
  expect(errorNotice()).toContain("llama-server exited during startup.");
  expect(buttonNamed("Start the previous configuration")).toBeDefined();
});

it("says the server could not be started when a plain Start throws", async () => {
  vi.spyOn(api, "startServer").mockRejectedValue({});
  await openSetup();
  await click(buttonNamed("Start server")!);
  await flush();
  expect(errorNotice()).toBe("The server could not be started.");
});
