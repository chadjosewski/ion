// @vitest-environment jsdom
// Home stays mounted, hidden, while Doctor or Settings shows: the panel's edits, its unsaved list
// and the download form survive a page change, and Home reads its models and presets again when it
// shows again.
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
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
const homeShown = () => container.querySelector<HTMLElement>("[data-page='home']")!;

it("keeps the panel's unsaved edits across Settings and Doctor, and reads the presets again on return", async () => {
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  await act(async () => { container.querySelector<HTMLButtonElement>('[data-row-id="setup:p1"] button[aria-pressed]')!.click(); });
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field("ctx_size"), "4096");
    field("ctx_size").dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(container.querySelector("[data-unsaved-count]")?.textContent).toBe("1 unsaved");
  const reads = vi.mocked(api.listPresets).mock.calls.length;

  for (const page of ["settings", "doctor"] as const) {
    await act(async () => { useAppStore.getState().setPage(page); });
    await flush();
    expect(homeShown().hidden).toBe(true);
    expect(container.textContent).toContain(page === "settings" ? "Settings page" : "Doctor page");
    await act(async () => { useAppStore.getState().setPage("home"); });
    await flush();
    expect(homeShown().hidden).toBe(false);
    expect(field("ctx_size").value).toBe("4096");
    expect(container.querySelector("[data-unsaved-count]")?.textContent).toBe("1 unsaved");
  }
  // Settings can change the presets: Home read them again each time it showed again.
  expect(vi.mocked(api.listPresets).mock.calls.length).toBe(reads + 2);
});

it("reads the models again when a download starts, so its incomplete row says a download writes it", async () => {
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  const reads = vi.mocked(api.listAllModels).mock.calls.length;
  await act(async () => {
    useAppStore.getState().setDownload({
      request_id: "r1", repo_id: "org/repo", current_file: "a.gguf", file_index: 1, total_files: 1, bytes_done: 0, bytes_total: 1,
      overall_bytes_done: 0, overall_bytes_total: 1, status: "downloading", stage: "preparing",
    });
  });
  await flush();
  expect(vi.mocked(api.listAllModels).mock.calls.length).toBe(reads + 1);
});
