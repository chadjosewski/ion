// @vitest-environment jsdom
// Home's panes: the server panel over the server log on the left, Your models the full height on
// the right, each split by a movable divider.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { api, events, type LocalModel, type Preset } from "./api/tauri";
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
