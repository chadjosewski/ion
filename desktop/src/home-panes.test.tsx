// @vitest-environment jsdom
// Home's panes: the server panel over the server log on the left, Your models the full height on
// the right, each split by a movable divider.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { api, events, type HardwareInfo, type LocalModel, type Preset } from "./api/tauri";
import { SHORT_WINDOW } from "./lib/shortWindow";
import { TOP_ROW_MIN, TOP_ROW_TALL } from "./pages/Home";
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
  vi.spyOn(api, "getHardwareInfo").mockResolvedValue({ gpus: [], total_memory_gb: 16, free_memory_gb: 8 } as unknown as HardwareInfo);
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
  // The hardware reading is the status bar's: Home shows none.
  expect(container.textContent).toContain("RAM 8.0/16.0 GB free");
  expect(container.querySelector("[data-page='home']")!.textContent).not.toContain("RAM");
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

/** Lays Home out: 1000 px (or `total`) for the left side, a 700 px server panel whose tab body is 550 px of it
 *  (so 150 px of header, tabs and padding), and each tab's content as high as `heights` says. The download
 *  form's parts end 13 px over the bottom its `form` height gives it, as they start 13 px under its top. */
function layOut(heights: Record<string, number>, total = 1000) {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const tab = this.dataset.tab;
    const form = this.closest('[aria-label="Download a new model"]');
    if (form && !this.closest("[hidden]")) {
      return (this === form ? { top: 0, height: 700 } : { top: 13, bottom: (heights.form ?? 0) - 13, height: 1 }) as DOMRect;
    }
    const height = this.closest("[hidden]") ? 0 : tab ? heights[tab] ?? 0
      : this.getAttribute("role") === "tabpanel" ? 550
      : this.getAttribute("aria-label") === "Top card" ? 700 : total;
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

it("leaves a usable log over a Runtime that is not shown, less under an open one, and comes back to its stored height", async () => {
  layOut({ basics: 200, runtime: 440 }, 700);
  localStorage.setItem("ion.layout.v1.home-log", "260");
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  const height = () => Number(divider("horizontal").getAttribute("aria-valuenow"));
  // 696 px beside the divider: Runtime's 590 would leave the log 106, so it keeps 120 until Runtime opens.
  expect(highestLog()).toBe(120);
  expect(height()).toBe(120);
  await openTab("Runtime");
  expect(highestLog()).toBe(106);
  expect(height()).toBe(106);
  await openTab("Basics");
  expect(highestLog()).toBe(120);
  expect(height()).toBe(120);
  // The log gave way without losing the height it was set to.
  expect(localStorage.getItem("ion.layout.v1.home-log")).toBe("260");
});

const download = () => act(async () => { [...container.querySelectorAll("button")].find((b) => b.textContent === "+ Download")!.click(); });

it("never asks for more than the server panel's budget, and keeps only what the download form needs", async () => {
  layOut({ basics: 900, runtime: 300, form: 280 });
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  expect(highestLog()).toBe(1000 - 4 - TOP_ROW_TALL);
  await openTab("Runtime");
  expect(highestLog()).toBe(546);
  await download();
  expect(highestLog()).toBe(1000 - 4 - 280);
});

it("gives the log what a running server's card without tabs leaves", async () => {
  vi.mocked(api.checkServerStatus).mockResolvedValue({ running: true, endpoint: "127.0.0.1:8080", model_id: "other", autostart: null });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const card = this.closest('[aria-label="Running server"]');
    return (card === this ? { top: 0, height: 700 } : card ? { top: 13, bottom: 87, height: 74 } : { width: 1840, height: 1000 }) as unknown as DOMRect;
  });
  useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  expect(container.querySelector('[aria-label="Running server"] [role="tab"]')).toBeNull();
  expect(highestLog()).toBe(1000 - 4 - 100);
});

it("asks for no more than the lower budget in a short window", async () => {
  vi.stubGlobal("matchMedia", (media: string) => ({ media, matches: media === SHORT_WINDOW, addEventListener() {}, removeEventListener() {} }));
  try {
    layOut({ basics: 900, runtime: 300, form: 700 });
    useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
    await act(async () => root.render(<App />));
    await flush();
    await flush();
    expect(highestLog()).toBe(1000 - 4 - TOP_ROW_MIN);
    await download();
    expect(highestLog()).toBe(1000 - 4 - TOP_ROW_MIN);
  } finally {
    vi.unstubAllGlobals();
  }
});

it("keeps the log's limit and height while Home is hidden under another page", async () => {
  const observers = new Set<() => void>();
  vi.stubGlobal("ResizeObserver", class {
    constructor(private readonly report: () => void) {}
    observe() { observers.add(this.report); }
    disconnect() { observers.delete(this.report); }
  });
  try {
    // Runtime is not shown and needs more than leaves the log 120 px, so the limit follows Home's own height.
    layOut({ basics: 200, runtime: 440 }, 700);
    useAppStore.setState({ logs: [{ ts: 1, stream: "stderr", message: "line" }] as never });
    await act(async () => root.render(<App />));
    await flush();
    await flush();
    const now = () => [highestLog(), Number(divider("horizontal").getAttribute("aria-valuenow"))];
    const report = () => act(async () => { for (const each of [...observers]) each(); });
    expect(now()).toEqual([120, 120]);
    await act(async () => useAppStore.setState({ page: "doctor" }));
    await report();
    expect(now()).toEqual([120, 120]);
    await act(async () => useAppStore.setState({ page: "home" }));
    expect(now()).toEqual([120, 120]);
    await report();
    expect(now()).toEqual([120, 120]);
  } finally {
    vi.unstubAllGlobals();
  }
});

it("builds the Runtime tab out of reach, without asking the engine for its options", async () => {
  // MLX's Basics needs none; llama.cpp's reads them for Model name.
  vi.mocked(api.getPlatformInfo).mockResolvedValue({ os: "macos", engine: "mlx" });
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
