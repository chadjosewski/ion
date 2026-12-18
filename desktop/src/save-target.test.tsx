// @vitest-environment jsdom
// Where a save leaves the panel (Ruling 13): a new preset is selected once it is made, and a model's
// auto-start preset is reused rather than made again.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type Preset, type PresetStore } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
// The preset store the backend holds: a create or an update writes it, and Home reads it back.
let store: PresetStore;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  store = { presets: [], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ ...store, presets: [...store.presets] }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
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

/** `create_preset` as the backend answers it: the new preset joins the store. */
function mockCreate() {
  return vi.spyOn(api, "createPreset").mockImplementation(async (name, model_path, host, port, options = {}) => {
    const made: Preset = { id: `p${store.presets.length + 10}`, name, model_path, host, port, created_at: 2, ctx_size: options.ctx_size ?? null };
    store = { ...store, presets: [...store.presets, made] };
    return made;
  });
}
/** `update_preset` as the backend answers it: the preset is written over. */
function mockUpdate() {
  return vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, model_path, host, port, options = {}) => {
    const written: Preset = { id, name, model_path, host, port, created_at: 1, ctx_size: options.ctx_size ?? null };
    store = { ...store, presets: store.presets.map((p) => (p.id === id ? written : p)) };
    return written;
  });
}

const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label)!;
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const selectedId = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
async function type(input: HTMLInputElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
async function saveAsNew(label: string, name: string) {
  await click(buttonNamed(label));
  const input = container.querySelector<HTMLInputElement>('input[aria-label="Preset name"]')!;
  await type(input, name);
  await act(async () => { input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
  await flush();
}

it("selects the new preset after Save as preset… on a model row, with nothing left unsaved", async () => {
  const create = mockCreate();
  await act(async () => { root.render(<Home />); });
  await click(rowButton("model:/m/a.gguf"));
  await type(field("ctx_size"), "4096");
  expect(container.querySelector("[data-unsaved]")).not.toBeNull();
  await saveAsNew("Save as preset…", "a 4k");
  expect(create.mock.calls.map((call) => [call[0], call[4]?.ctx_size])).toEqual([["a 4k", 4096]]);
  expect(selectedId()).toBe("setup:p10");
  expect(container.querySelector("[data-unsaved]")).toBeNull();
  expect(field("ctx_size").value).toBe("4096");
  expect(buttonNamed('Save to "a 4k"')).toBeDefined();
  // The model row the edit was made on shows its own configuration again.
  await click(rowButton("model:/m/a.gguf"));
  expect(container.querySelector('[data-notice="unsaved"]')).toBeNull();
  expect(field("ctx_size").value).toBe("");
});

it("selects the new preset after Save as new… on a preset, and leaves the first preset as it was", async () => {
  store = { presets: [coding], default_id: null, last_used: null };
  const create = mockCreate();
  const update = mockUpdate();
  await act(async () => { root.render(<Home />); });
  await click(rowButton("setup:p1"));
  await type(field("ctx_size"), "4096");
  await saveAsNew("Save as new…", "coding-4k");
  expect(create).toHaveBeenCalledTimes(1);
  expect(update).not.toHaveBeenCalled();
  expect(selectedId()).toBe("setup:p11");
  expect(container.querySelector("[data-unsaved]")).toBeNull();
  expect(container.querySelector('[data-row-id="setup:p1"] [aria-label="Unsaved changes"]')).toBeNull();
  await click(rowButton("setup:p1"));
  expect(container.querySelector('[data-notice="unsaved"]')).toBeNull();
  expect(field("ctx_size").value).toBe("32768");
});

it("selects the new preset after Save as new… on the running card", async () => {
  store = { presets: [coding], default_id: null, last_used: null };
  const create = mockCreate();
  const running = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, n_gpu_layers: null, threads: null, extra_args: null, preset_id: "p1" };
  useAppStore.setState({ server: { id: 1, phase: "ready", config: running, pid: 1, stop_error: null } });
  await act(async () => { root.render(<Home />); });
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  await click([...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === "Basics")!);
  await type(field("ctx_size"), "4096");
  await saveAsNew("Save as new…", "coding-4k");
  expect(create).toHaveBeenCalledTimes(1);
  // The panel shows the new preset, beside the server that still runs coding-32k.
  expect(container.querySelector('section[aria-label="Top card"]')).not.toBeNull();
  expect(selectedId()).toBe("setup:p11");
  expect(container.querySelector("[data-unsaved]")).toBeNull();
  expect(container.querySelector('[data-row-id="setup:p1"]')?.textContent ?? "").toContain("● running");
});

const autoStart: Preset = { id: "p5", name: "a · auto-start", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 2048, created_at: 1 };

it("reuses a model's auto-start preset: Set as auto-start default updates it and makes it the default", async () => {
  store = { presets: [autoStart], default_id: null, last_used: null };
  const create = mockCreate();
  const update = mockUpdate();
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockImplementation(async (id) => {
    store = { ...store, default_id: id };
    return { rebound: false, note: "Bind the sign-in task again in Settings." };
  });
  await act(async () => { root.render(<Home />); });
  await click(rowButton("model:/m/a.gguf"));
  await type(field("ctx_size"), "4096");
  await click(buttonNamed("Set as auto-start default"));
  expect(create).not.toHaveBeenCalled();
  expect(update.mock.calls.map((call) => [call[0], call[1], call[2], call[5]?.ctx_size, call[6]])).toEqual([["p5", "a · auto-start", "/m/a.gguf", 4096, false]]);
  expect(setDefault.mock.calls).toEqual([["p5"]]);
  const saved = container.querySelector('[data-notice="default-saved"]')!;
  expect(saved.textContent).toContain("Auto-Start Default Saved");
  expect(saved.textContent).toContain("Bind the sign-in task again in Settings.");
  // The model's own auto-start preset is the default now: the row offers it no more, so a second
  // click cannot write the model row's options over a default tuned by hand.
  expect(buttonNamed("Set as auto-start default")).toBeUndefined();
  expect(create).not.toHaveBeenCalled();
  expect(update).toHaveBeenCalledTimes(1);
});

it("offers no Set as auto-start default on a model whose own auto-start preset is the default", async () => {
  store = { presets: [{ ...autoStart, ctx_size: 32768 }], default_id: "p5", last_used: null };
  const update = mockUpdate();
  await act(async () => { root.render(<Home />); });
  await click(rowButton("model:/m/a.gguf"));
  expect(buttonNamed("Set as auto-start default")).toBeUndefined();
  // Another model still offers it.
  await click(rowButton("model:/m/b.gguf"));
  expect(buttonNamed("Set as auto-start default")).toBeDefined();
  expect(update).not.toHaveBeenCalled();
});

it("makes the auto-start preset when the model has none, even when another model's preset has the name", async () => {
  store = { presets: [{ ...autoStart, model_path: "/other/a.gguf" }], default_id: null, last_used: null };
  const create = mockCreate();
  const update = mockUpdate();
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
  await act(async () => { root.render(<Home />); });
  await click(rowButton("model:/m/a.gguf"));
  await click(buttonNamed("Set as auto-start default"));
  expect(update).not.toHaveBeenCalled();
  expect(create.mock.calls.map((call) => call[0])).toEqual(["a · auto-start"]);
  expect(setDefault.mock.calls).toEqual([["p11"]]);
  expect(container.querySelector('[data-notice="default-saved"]')?.textContent).toBe("Auto-Start Default Saved");
});

it("repeats the auto-start preset's update when a non-loopback bind is confirmed, then sets the default", async () => {
  store = { presets: [{ ...autoStart, host: "0.0.0.0" }], default_id: null, last_used: null };
  const create = mockCreate();
  const update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, model_path, host, port, _options, confirmed) =>
    (confirmed ? { id, name, model_path, host, port, created_at: 1 } : { status: "confirm_nonloopback" }));
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: false, note: null });
  await act(async () => { root.render(<Home />); });
  await click(rowButton("model:/m/a.gguf"));
  await type(field("top-card-host"), "0.0.0.0");
  await click(buttonNamed("Set as auto-start default"));
  expect(setDefault).not.toHaveBeenCalled();
  await click([...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")].find((b) => b.textContent === "Confirm save")!);
  expect(update.mock.calls.map((call) => [call[0], call[1], call[6]])).toEqual([["p5", "a · auto-start", false], ["p5", "a · auto-start", true]]);
  expect(create).not.toHaveBeenCalled();
  expect(setDefault.mock.calls).toEqual([["p5"]]);
});
