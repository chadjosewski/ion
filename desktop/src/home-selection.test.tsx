// @vitest-environment jsdom
// What Home's selection does to the top card: choosing another row, or Back to the running server,
// clears what the last Start left, so the Start's own row shows none of it again; and the server
// panel's tab is kept per card.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type Preset, type ServerConfig, type ServerState } from "./api/tauri";
import { Home } from "./pages/Home";
import { NO_START_OUTCOME, useAppStore, type StartOutcome } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const bConfig: ServerConfig = { model_path: "/m/b.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, preset_id: null };
/** ion's own server, running b.gguf: a.gguf's rows are switch candidates beside it. */
const runningB: ServerState = { id: 3, phase: "ready", config: bConfig, pid: 30, stop_error: null };
const busyPort = "127.0.0.1:8080 is already in use.";
/** What a Start on coding-32k left: its error, and the offer of the configuration it replaced. */
const leftOnCoding: StartOutcome = {
  ...NO_START_OUTCOME, rowId: "setup:p1", error: busyPort,
  previous: { config: { ...bConfig, ctx_size: 4096 }, presetId: null, decision: null },
};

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
  vi.spyOn(api, "checkLaunch").mockResolvedValue({ outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] });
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
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const selectedRow = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
const errorShown = () => container.querySelector('[data-notice="error"]')?.textContent ?? null;
const offerShown = () => buttonNamed("Start the previous configuration") !== undefined;
const activeTab = () => container.querySelector('[role="tab"][aria-selected="true"]')?.textContent?.replace(/!$/, "") ?? null;
const tabNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === label)!;

async function renderHome() {
  await act(async () => root.render(<Home />));
  await flush();
  await flush();
}

it("clears what the last Start left when another row is selected, so the Start's row shows none of it again", async () => {
  useAppStore.setState({ startOutcome: leftOnCoding });
  await renderHome();
  // Home opened again selects the Start's row, which shows the error and the offer.
  expect(selectedRow()).toBe("setup:p1");
  expect(errorShown()).toBe(busyPort);
  expect(offerShown()).toBe(true);

  // The offer shows on every row; once another row is selected it is gone there too.
  await click(rowButton("model:/m/b.gguf"));
  expect(selectedRow()).toBe("model:/m/b.gguf");
  expect(offerShown()).toBe(false);
  expect(errorShown()).toBeNull();

  await click(rowButton("setup:p1"));
  expect(selectedRow()).toBe("setup:p1");
  expect(errorShown()).toBeNull();
  expect(offerShown()).toBe(false);
});

it("keeps what the last Start left while its own row is selected again", async () => {
  useAppStore.setState({ startOutcome: leftOnCoding });
  await renderHome();
  await click(rowButton("setup:p1"));
  expect(errorShown()).toBe(busyPort);
  expect(offerShown()).toBe(true);
});

it("clears what the last Start left on Back to the running server, so the Start's row shows none of it again", async () => {
  useAppStore.setState({ server: runningB, startOutcome: leftOnCoding });
  await renderHome();
  expect(selectedRow()).toBe("setup:p1");
  expect(errorShown()).toBe(busyPort);
  expect(offerShown()).toBe(true);

  await click(buttonNamed("Back to the running server")!);
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  expect(offerShown()).toBe(false);
  expect(errorShown()).toBeNull();

  await click(rowButton("setup:p1"));
  expect(container.querySelector('section[aria-label="Top card"]')).not.toBeNull();
  expect(errorShown()).toBeNull();
  expect(offerShown()).toBe(false);
});

it("keeps the server panel's tab per card: a new card opens on Basics, the running server on Live", async () => {
  useAppStore.setState({ server: runningB });
  await renderHome();
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  expect(activeTab()).toBe("Live");

  await click(rowButton("setup:p1"));
  expect(activeTab()).toBe("Basics");
  await click(tabNamed("Runtime"));
  expect(activeTab()).toBe("Runtime");

  // Another card opens on Basics, not on the tab the last one showed.
  await click(rowButton("model:/m/a.gguf"));
  expect(selectedRow()).toBe("model:/m/a.gguf");
  expect(activeTab()).toBe("Basics");

  await click(buttonNamed("Back to the running server")!);
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  expect(activeTab()).toBe("Live");
});
