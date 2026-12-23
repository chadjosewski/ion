// @vitest-environment jsdom
// A Start that earlier model or path work keeps busy started nothing: Home says busy, try again, and
// a non-loopback bind the user is confirming stays asked, so the same confirmation starts it later.
// A regression guard: Start errors already left the question asked.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type Preset } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null }];
const remote: Preset = { id: "p1", name: "lan", model_path: "/m/a.gguf", host: "0.0.0.0", port: 8080, created_at: 1 };
const BUSY = "ion is still finishing an earlier model or path change, so nothing was changed. Try again in a moment.";
const busy = { error: { code: "conflict", message: BUSY, retryable: true, details: { kind: "paths_busy" } } };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ presets: [remote], default_id: null, last_used: null }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue({ outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] });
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

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const bind = () => container.querySelector<HTMLElement>('[data-notice="bind"]');

it("says busy and keeps the bind confirmation asked when the confirmed Start reports busy", async () => {
  const start = vi.spyOn(api, "startServer")
    .mockImplementationOnce(async () => ({ status: "confirm_nonloopback" }))
    .mockRejectedValueOnce(busy)
    .mockResolvedValueOnce({ status: "started" } as never);
  await act(async () => root.render(<Home />));
  await flush();
  await click(container.querySelector<HTMLButtonElement>('[data-row-id="setup:p1"] button[aria-pressed]')!);
  await click(buttonNamed("Start server")!);
  expect(bind()).not.toBeNull();

  await click(buttonNamed("Confirm start")!);
  expect(start.mock.calls[1][1]).toBe(true);
  // The question keeps the notice line; the busy error is the next notice, listed in Fit check.
  expect(bind()).not.toBeNull();
  await click(container.querySelector<HTMLButtonElement>("button[data-notice-more]")!);
  const picker = container.querySelector<HTMLSelectElement>('[data-paged="Notice"] select')!;
  expect([...picker.options].map((o) => o.textContent)).toContain("Notice 2 of 2: Error");
  await act(async () => {
    picker.value = "1";
    picker.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(container.querySelector('[data-notice-detail="error"]')?.textContent).toBe(BUSY);
  expect(bind()).not.toBeNull();

  await click(buttonNamed("Confirm start")!);
  expect(start).toHaveBeenCalledTimes(3);
  expect(start.mock.calls[2][1]).toBe(true);
});
