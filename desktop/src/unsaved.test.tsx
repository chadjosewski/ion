// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type ServerConfig } from "./api/tauri";
import { unsavedChanges } from "./lib/unsaved";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const config: ServerConfig = {
  model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {},
};

it("names each changed field by its label, in tab order, and nothing for an equal configuration", () => {
  expect(unsavedChanges(config, { ...config, advanced: { temperature: 0.2 }, ctx_size: 4096 })).toEqual(["Context size", "Temperature"]);
  expect(unsavedChanges(config, { ...config })).toEqual([]);
});

it("counts a value set and then cleared again as no change", () => {
  const blankish: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, preset_id: "p1", advanced: {}, extra_args: "", extensions: { "example.policy": {} } };
  expect(unsavedChanges(config, blankish)).toEqual([]);
  expect(unsavedChanges(config, { ...config, advanced: null })).toEqual([]);
  // The model is not a field of the panel.
  expect(unsavedChanges(config, { ...config, model_path: "/m/other.gguf" })).toEqual([]);
});

it("names placement and launch policy control edits too", () => {
  expect(unsavedChanges(config, { ...config, port: 9090, advanced: { tensor_split: [1, 1], main_gpu: 1 }, extensions: { "example.policy": { level: 2 } } }))
    .toEqual(["Port", "Tensor split weights", "Main GPU index", "Launch policy controls"]);
  expect(unsavedChanges({ ...config, advanced: { stop_strings: ["a"] } }, { ...config, advanced: { stop_strings: ["a", "b"] } })).toEqual(["Stop strings"]);
});

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false });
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

const rowButton = (name: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="model:/m/${name}"] button[aria-pressed]`)!;
const selectedRow = () => container.querySelector('button[aria-pressed="true"]')?.textContent;
const prompt = () => container.querySelector('[data-notice="unsaved"]')?.textContent ?? null;
const button = (label: string) => [...container.querySelectorAll<HTMLButtonElement>('[data-notice-actions="unsaved"] button')].find((b) => b.textContent === label)!;
async function type(id: string, value: string) {
  const input = container.querySelector<HTMLInputElement>(`#${id}`)!;
  await act(async () => {
    input.value = value;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); };

it("asks before an edit is dropped by selecting another row: Cancel keeps it, Discard drops it", async () => {
  await act(async () => { root.render(<Home />); });
  await click(rowButton("a.gguf"));
  expect(selectedRow()).toBe("a.gguf");
  // At once, before the edit reaches Home's check (its delay), and then a second change.
  await type("ctx_size", "4096");
  await click(rowButton("b.gguf"));
  expect(prompt()).toContain("1 unsaved change to a.gguf");
  expect(selectedRow()).toBe("a.gguf");
  await click(button("Cancel"));
  expect(prompt()).toBeNull();
  expect(selectedRow()).toBe("a.gguf");
  // Cancel keeps the edit.
  expect(container.querySelector<HTMLInputElement>("#ctx_size")!.value).toBe("4096");

  await type("n_gpu_layers", "10");
  await click(rowButton("b.gguf"));
  expect(prompt()).toContain("2 unsaved changes to a.gguf");
  await click(button("Discard"));
  expect(prompt()).toBeNull();
  expect(selectedRow()).toBe("b.gguf");
  await click(rowButton("a.gguf"));
  // Discard dropped the edit.
  expect(container.querySelector<HTMLInputElement>("#ctx_size")!.value).toBe("");
});

it("lets the same row be selected again without asking, and lists the changes in the panel's header", async () => {
  await act(async () => { root.render(<Home />); });
  await click(rowButton("a.gguf"));
  await type("ctx_size", "4096");
  await click(rowButton("a.gguf"));
  expect(prompt()).toBeNull();
  expect(container.querySelector('[data-unsaved]')?.textContent).toBe("1 unsaved change: Context size");
});
