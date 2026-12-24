// @vitest-environment jsdom
// The server log on Home: when it opens by itself, how long the user's own toggle holds, and its Clear.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type ServerState } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const config = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080 };
const server = (id: number, phase: ServerState["phase"]): ServerState => ({ id, phase, config, pid: 42, stop_error: null });

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.spyOn(api, "listAllModels").mockResolvedValue([{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null }]);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "readAutostartLog").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

const open = () => act(async () => root.render(<Home />));
const show = (patch: Partial<ReturnType<typeof useAppStore.getState>>) => act(async () => useAppStore.setState(patch));
const toggle = () => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.includes("Server log"))!;
const logOpen = () => toggle().getAttribute("aria-expanded") === "true";
const kept = [{ ts: 1, stream: "stdout" as const, message: "kept line", seq: 1 }];

it("keeps the log the user closed closed while that server runs, and opens it again for a new server", async () => {
  await open();
  await show({ server: server(1, "ready"), logs: kept });
  expect(logOpen()).toBe(true);
  await act(async () => toggle().click());
  expect(logOpen()).toBe(false);
  await show({ server: server(1, "stopping") });
  expect(logOpen()).toBe(false);
  // A server that ended before ion showed it is not one under way.
  await show({ server: server(2, "stopped") });
  expect(logOpen()).toBe(false);
  await show({ server: server(3, "starting") });
  expect(logOpen()).toBe(true);
});

it("opens the log for a server under way, and keeps it open after the stop while lines remain", async () => {
  await open();
  expect(logOpen()).toBe(false);
  await show({ server: server(1, "starting") });
  expect(logOpen()).toBe(true);
  await show({ server: server(1, "stopped") });
  expect(logOpen()).toBe(false);
  await show({ logs: kept });
  expect(logOpen()).toBe(true);
});

it("opens the log while the auto-start server answers on the port, with no line of ion's own", async () => {
  await open();
  await show({ serverStatus: { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: null } });
  expect(logOpen()).toBe(false);
  await show({ serverStatus: { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: { label: "ion", preset_name: null } } });
  expect(logOpen()).toBe(true);
  expect(container.textContent).toContain("From the auto-start log file");
});

it("clears ion's log with Clear, and drops no line itself before ion says it is cleared", async () => {
  const clear = vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined);
  await open();
  await show({ server: server(1, "ready"), logs: kept });
  await act(async () => [...container.querySelectorAll("button")].find((b) => b.textContent === "Clear")!.click());
  expect(clear).toHaveBeenCalledTimes(1);
  expect(useAppStore.getState().logs).toEqual(kept);
});
