// @vitest-environment jsdom
// A switch away from ion's own server shows the switch's own steps while that server still runs: the
// replaced server's phase and readiness are not the new start's.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { api, type LaunchCheck, type ServerState } from "./api/tauri";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("./pages/Doctor", () => ({ Doctor: () => <p>Doctor page</p> }));
vi.mock("./pages/Settings", () => ({ Settings: () => <p>Settings page</p> }));

const ready: ServerState = {
  id: 3, phase: "ready", pid: 42, stop_error: null,
  config: { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080 },
};
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "getPlatformInfo").mockResolvedValue({ os: "windows", engine: "llamacpp" });
  vi.spyOn(api, "getServerState").mockResolvedValue(ready);
  vi.spyOn(api, "serverLog").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null });
  vi.spyOn(api, "listAllModels").mockResolvedValue(["a.gguf", "b.gguf"].map((name) => ({ name, path: `/m/${name}`, size_bytes: 1, context_length: null })));
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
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
const button = (text: string) => [...container.querySelectorAll("button")].find((b) => b.textContent === text);
const steps = () => container.querySelector('[aria-label="Start progress"]');

/** Opens b.gguf's card while `server` runs, presses Switch to this, and holds the switch at its replacing check. */
async function switchFrom(server: ServerState) {
  vi.mocked(api.getServerState).mockResolvedValue(server);
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  await act(async () => [...container.querySelectorAll("button")].find((b) => b.textContent?.includes("b.gguf"))!.click());
  await vi.waitFor(async () => { await flush(); expect(button("Switch to this")?.disabled).toBe(false); }, 5000);
  const start = vi.spyOn(api, "startServer");
  const stop = vi.spyOn(api, "stopServer");
  vi.mocked(api.checkLaunch).mockImplementation((_config, replacing) => (replacing ? new Promise(() => {}) : Promise.resolve(admit)));
  await act(async () => button("Switch to this")!.click());
  await vi.waitFor(async () => { await flush(); expect(steps()).not.toBeNull(); }, 5000);
  expect(useAppStore.getState().server.id).toBe(3);
  expect(stop).not.toHaveBeenCalled();
  expect(start).not.toHaveBeenCalled();
}

/** The step under way: the one drawn orange. */
const current = () => [...steps()!.querySelectorAll("li")].find((li) => li.className.includes("text-orange-300"))?.textContent;

it("shows the switch's check while the ready server it replaces still runs", async () => {
  await switchFrom(ready);
  expect(useAppStore.getState().server.phase).toBe("ready");
  expect(current()).toContain("Checking fit");
});

it("shows the switch's check, not the replaced server's unknown readiness", async () => {
  await switchFrom({ ...ready, phase: "starting", readiness: { attempt: 1, unknown: "deadline" } });
  expect(useAppStore.getState().server.readiness?.unknown).toBe("deadline");
  expect(current()).toContain("Checking fit");
  expect(steps()!.textContent).not.toContain("Readiness unknown");
});
