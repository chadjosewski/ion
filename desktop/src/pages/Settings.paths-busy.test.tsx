// @vitest-environment jsdom
// Save paths that earlier model or path work keeps busy changed nothing: the copy the user is
// confirming stays offered, and the same confirmation saves once the work is done.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type EnvironmentInfo } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { Settings } from "./Settings";

vi.mock("@tauri-apps/api/core", () => ({ invoke: () => new Promise(() => {}) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const paths = {
  models_dir: "/fixture/models",
  venv_path: null,
  llama_server_path: null,
  presets_path: "/fixture/presets.json",
  settings_path: "/fixture/settings.json",
};
const moved = { ...paths, settings_path: "/fixture/moved/settings.json" };
const environment: EnvironmentInfo = { ...paths, app_version: "0.1.0", log_dir: "/fixture/logs", file_log: true };
const busy = {
  error: {
    code: "conflict",
    retryable: true,
    message: "ion is still finishing an earlier model or path change, so nothing was changed. Try again in a moment.",
    details: { kind: "paths_busy" },
  },
};
const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  root = createRoot(container);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  vi.spyOn(api, "getEnvironmentInfo").mockResolvedValue(environment);
  vi.spyOn(api, "getPaths").mockResolvedValue(paths);
  vi.spyOn(api, "listModels").mockResolvedValue([]);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null });
});

afterEach(async () => {
  await act(async () => root.unmount());
  useAppStore.setState(initialStore);
  vi.restoreAllMocks();
});

const button = (label: string) => [...container.querySelectorAll("button")].find((b) => b.textContent === label);
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); };

it("keeps the copy confirmation offered when Save paths reports busy, and saves on the next confirm", async () => {
  const save = vi.spyOn(api, "updatePaths")
    .mockResolvedValueOnce({ status: "confirm_migration", paths: moved })
    .mockRejectedValueOnce(busy)
    .mockResolvedValueOnce({ status: "saved", paths: moved });
  await act(async () => { root.render(<Settings />); });
  const field = container.querySelector<HTMLInputElement>("#path-settings_path")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, moved.settings_path);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click(button("Save paths")!);
  expect(save.mock.calls).toEqual([[moved, false]]);

  await click(button("Confirm copy and save paths")!);
  expect(save.mock.calls[1]).toEqual([moved, true]);
  expect(container.querySelector('[role="alert"]')?.textContent).toContain("ion is still finishing an earlier model or path change");
  expect(button("Confirm copy and save paths")).toBeDefined();
  expect(button("Cancel confirmation")).toBeDefined();

  await click(button("Confirm copy and save paths")!);
  expect(save.mock.calls[2]).toEqual([moved, true]);
  expect(button("Confirm copy and save paths")).toBeUndefined();
});

it("closes the copy confirmation on any other refusal", async () => {
  vi.spyOn(api, "updatePaths")
    .mockResolvedValueOnce({ status: "confirm_migration", paths: moved })
    .mockRejectedValueOnce({ error: { code: "conflict", retryable: true, message: "Wait for downloads to finish before changing paths." } });
  await act(async () => { root.render(<Settings />); });
  const field = container.querySelector<HTMLInputElement>("#path-settings_path")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, moved.settings_path);
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click(button("Save paths")!);
  await click(button("Confirm copy and save paths")!);
  expect(container.textContent).toContain("Wait for downloads to finish before changing paths.");
  expect(button("Confirm copy and save paths")).toBeUndefined();
});
