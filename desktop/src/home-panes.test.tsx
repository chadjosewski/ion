// @vitest-environment jsdom
// Home's panes: the server panel over the server log on the left, Your models the full height on
// the right, each split by a movable divider.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { api, events, type LocalModel, type Preset } from "./api/tauri";
import { TOP_ROW_MIN } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("./pages/Doctor", () => ({ Doctor: () => <p>Doctor page</p> }));
vi.mock("./pages/Settings", () => ({ Settings: () => <p>Settings page</p> }));

const models: LocalModel[] = [{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null }];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "getPlatformInfo").mockResolvedValue({ os: "windows", engine: "llamacpp" });
  vi.spyOn(api, "getServerState").mockResolvedValue(previous.server);
  vi.spyOn(api, "serverLog").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null });
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [coding], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ page: "home", serverBusy: false, pathsBusy: false });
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

const divider = (orientation: "vertical" | "horizontal") =>
  container.querySelector<HTMLElement>(`[data-page='home'] [role="separator"][aria-orientation="${orientation}"]`)!;
const logToggle = () => [...container.querySelectorAll("button")].find((b) => b.textContent?.includes("Server log"))!;

it("splits the left side between the server panel and the log, and gives Your models the whole right side", async () => {
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  const [left, right] = [divider("vertical").previousElementSibling!, divider("vertical").nextElementSibling!];
  const models = container.querySelector('[data-row-id="setup:p1"]')!;
  expect(right.contains(models)).toBe(true);
  expect(right.querySelector('[role="separator"]')).toBeNull();
  expect(left.contains(divider("horizontal"))).toBe(true);
  expect(divider("horizontal").previousElementSibling!.querySelector('[role="tablist"]')).not.toBeNull();
  expect(divider("horizontal").nextElementSibling!.contains(logToggle())).toBe(true);
});

it("keeps the log in place while the models and presets are still being read", async () => {
  let finish!: (value: LocalModel[]) => void;
  vi.mocked(api.listAllModels).mockImplementation(() => new Promise((resolve) => { finish = resolve; }));
  await act(async () => root.render(<App />));
  await flush();
  expect(container.querySelector("[data-page='home']")!.textContent).toContain("Loading…");
  const log = logToggle();
  expect(divider("horizontal").nextElementSibling!.contains(log)).toBe(true);
  await act(async () => { finish(models); });
  await flush();
  expect(container.querySelector('[data-row-id="setup:p1"]')).not.toBeNull();
  expect(logToggle()).toBe(log);
});

/** Lays Home out: 1000 px for the left side, a 700 px server panel whose tab body is 550 px of it
 *  (so 150 px of header, tabs and padding), and each tab's content as high as `heights` says. */
function layOut(heights: Record<string, number>) {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const tab = this.dataset.tab;
    const height = this.closest("[hidden]") ? 0 : tab ? heights[tab] ?? 0
      : this.getAttribute("role") === "tabpanel" ? 550
      : this.getAttribute("aria-label") === "Top card" ? 700 : 1000;
    return { width: 1840, height } as DOMRect;
  });
}
const highestLog = () => Number(divider("horizontal").getAttribute("aria-valuemax"));
const openTab = (name: string) => act(async () => {
  [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((t) => t.textContent === name)!.click();
});

it("lets the log up to the bottom of the Runtime tab, from any tab no taller", async () => {
  layOut({ basics: 200, runtime: 300, generation: 250 });
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  // 1000 less the divider's 4, the panel's 150 and Runtime's 300, before Runtime was ever opened.
  expect(highestLog()).toBe(546);
  for (const name of ["Runtime", "Generation", "Basics"]) {
    await openTab(name);
    expect(highestLog()).toBe(546);
  }
});

it("keeps the log's limit when another row is chosen", async () => {
  layOut({ basics: 200, runtime: 300 });
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  for (const row of ["setup:p1", "model:/m/a.gguf"]) {
    await act(async () => { container.querySelector<HTMLButtonElement>(`[data-row-id="${row}"] button[aria-pressed]`)!.click(); });
    expect(highestLog()).toBe(546);
  }
});

it("gives way when the open tab grows, and comes back to its stored height", async () => {
  const observers = new Set<() => void>();
  vi.stubGlobal("ResizeObserver", class {
    constructor(private readonly report: () => void) {}
    observe() { observers.add(this.report); }
    disconnect() { observers.delete(this.report); }
  });
  try {
    const heights = { basics: 200, runtime: 300 };
    layOut(heights);
    localStorage.setItem("ion.layout.v1.home-log", "500");
    useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
    await act(async () => root.render(<App />));
    await flush();
    await flush();
    const height = () => divider("horizontal").getAttribute("aria-valuenow");
    expect(height()).toBe("500");
    heights.basics = 450;
    await act(async () => { for (const report of [...observers]) report(); });
    expect(height()).toBe("396");
    heights.basics = 200;
    await act(async () => { for (const report of [...observers]) report(); });
    expect(height()).toBe("500");
  } finally {
    vi.unstubAllGlobals();
  }
});

it("stops the log at the open tab's bottom when that is lower than Runtime's", async () => {
  layOut({ basics: 400, runtime: 300, generation: 250 });
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  expect(highestLog()).toBe(446);
  await openTab("Runtime");
  expect(highestLog()).toBe(546);
});

it("never asks for more than the server panel's budget, and keeps all of it for the download form", async () => {
  layOut({ basics: 900, runtime: 300 });
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  expect(highestLog()).toBe(1000 - 4 - TOP_ROW_MIN);
  await openTab("Runtime");
  expect(highestLog()).toBe(546);
  await act(async () => { [...container.querySelectorAll("button")].find((b) => b.textContent === "+ Download")!.click(); });
  expect(highestLog()).toBe(1000 - 4 - TOP_ROW_MIN);
});

it("builds the Runtime tab out of reach, without asking the engine for its options", async () => {
  const capabilities = vi.spyOn(api, "getAdvancedCapabilities");
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  const runtime = container.querySelector<HTMLElement>('[data-tab="runtime"]')!;
  expect(runtime.hasAttribute("inert")).toBe(true);
  expect(runtime.className).toContain("invisible");
  expect(capabilities).not.toHaveBeenCalled();
  await openTab("Runtime");
  expect(container.querySelector('[data-tab="runtime"]')).toBe(runtime);
  expect(runtime.hasAttribute("inert")).toBe(false);
  expect(runtime.className).not.toContain("invisible");
  expect(capabilities).toHaveBeenCalled();
});
