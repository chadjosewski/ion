// @vitest-environment jsdom
// A server ion does not manage on the configured port: the running card offers a way to another port.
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
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: true, endpoint: "127.0.0.1:8080", model_id: "other", autostart: null });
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
const button = (text: string) => [...container.querySelectorAll("button")].find((b) => b.textContent === text);

async function renderApp() {
  await act(async () => root.render(<App />));
  await flush();
  await flush();
}

it("opens a configuration at its Port field from the card of a server ion does not manage", async () => {
  await renderApp();
  expect(container.querySelector('[aria-label="Running server"]')).not.toBeNull();
  expect(button("Stop")).toBeUndefined();
  const another = button("Use another port");
  expect(another).toBeDefined();

  await act(async () => another!.click());
  await flush();

  expect(container.querySelector('[aria-label="Running server"]')).toBeNull();
  expect(container.querySelector('[aria-label="Top card"]')!.textContent).toContain("Running: other · 127.0.0.1:8080");
  const port = container.querySelector<HTMLInputElement>("#top-card-port")!;
  expect(port).not.toBeNull();
  expect(port.disabled).toBe(false);
  expect(port.value).toBe("8080");
  expect(document.activeElement).toBe(port);

  await act(async () => button("Back to the running server")!.click());
  await flush();
  expect(container.querySelector('[aria-label="Running server"]')).not.toBeNull();
  expect(button("Use another port")).toBeDefined();
});

it("opens the last used launch as ion would start it", async () => {
  // Started at 16384 from the preset saved at 32768: the card is that launch, not the preset.
  const launched = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 16384, n_gpu_layers: null, threads: null, extra_args: null, preset_id: "p1" };
  vi.mocked(api.listPresets).mockResolvedValue({ presets: [coding], default_id: null, last_used: { config: launched, preset_id: "p1", per_model: {} } });
  await renderApp();
  await act(async () => button("Use another port")!.click());
  await flush();

  const card = container.querySelector('[aria-label="Top card"]')!;
  expect(card.textContent).toContain("Last used");
  expect(card.textContent).toContain("coding-32k");
  expect(container.querySelector<HTMLInputElement>("#ctx_size")!.value).toBe("16384");
  expect(document.activeElement).toBe(container.querySelector("#top-card-port"));

  // The launch differs from the preset it was started from, so Back asks first, as it does for any
  // Last used card with unsaved changes; Discard then returns to the outside server.
  await act(async () => button("Back to the running server")!.click());
  await flush();
  expect(container.querySelector('[data-notice="unsaved"]')?.textContent).toBe("1 unsaved change to coding-32k");
  expect(container.querySelector('[aria-label="Running server"]')).toBeNull();
  await act(async () => button("Discard")!.click());
  await flush();
  expect(container.querySelector('[aria-label="Running server"]')).not.toBeNull();
  expect(button("Use another port")).toBeDefined();
});

it("keeps the configuration when the poll moves to its host and finds the outside server again", async () => {
  // The poll was on 0.0.0.0:8080; the Last used card is 127.0.0.1:8080, so the poll moves there,
  // drops its answer for a moment, and then sees the same outside server.
  const launched = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, n_gpu_layers: null, threads: null, extra_args: null, preset_id: "p1" };
  vi.mocked(api.listPresets).mockResolvedValue({ presets: [coding], default_id: null, last_used: { config: launched, preset_id: "p1", per_model: {} } });
  useAppStore.setState({ serverConfig: { ...useAppStore.getState().serverConfig, host: "0.0.0.0", port: 8080 } });
  await renderApp();
  await act(async () => button("Use another port")!.click());
  await flush();
  await flush();

  expect(vi.mocked(api.checkServerStatus).mock.calls.map(([host]) => host)).toContain("127.0.0.1");
  expect(container.querySelector('[aria-label="Running server"]')).toBeNull();
  expect(container.querySelector("#top-card-port")).not.toBeNull();
});

it("offers no other port when there is no model to start", async () => {
  vi.mocked(api.listAllModels).mockResolvedValue([]);
  vi.mocked(api.listPresets).mockResolvedValue({ presets: [], default_id: null, last_used: null });
  await renderApp();
  expect(container.querySelector('[aria-label="Running server"]')).not.toBeNull();
  expect(button("Use another port")).toBeUndefined();
});
