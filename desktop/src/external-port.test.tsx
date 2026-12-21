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
});

it("offers no other port when there is no model to start", async () => {
  vi.mocked(api.listAllModels).mockResolvedValue([]);
  vi.mocked(api.listPresets).mockResolvedValue({ presets: [], default_id: null, last_used: null });
  await renderApp();
  expect(container.querySelector('[aria-label="Running server"]')).not.toBeNull();
  expect(button("Use another port")).toBeUndefined();
});
