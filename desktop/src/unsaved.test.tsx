// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type Preset, type ServerConfig } from "./api/tauri";
import { fieldPlace, unsavedChanges } from "./lib/unsaved";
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

it("names the model name with Basics' fields, where its row is", () => {
  expect(unsavedChanges(config, { ...config, port: 9090, ctx_size: 4096, advanced: { batch_size: 64, model_alias: "short" } }))
    .toEqual(["Port", "Model name", "Context size", "Batch size"]);
  expect(unsavedChanges(config, { ...config, advanced: { model_alias: " " } })).toEqual([]);
  expect(fieldPlace("advanced-model_alias")).toEqual({ tab: "basics", label: "Model name" });
});

it("names the thinking options after Generation's other fields, a limit of 0 too", () => {
  expect(unsavedChanges(config, { ...config, advanced: { reasoning_budget: 0, reasoning: "off", seed: 1 } }))
    .toEqual(["Seed", "Thinking", "Thinking limit (tokens)"]);
  expect(fieldPlace("advanced-reasoning_budget")).toEqual({ tab: "generation", label: "Thinking limit (tokens)" });
});

it("names Repeated text with Runtime's fields", () => {
  expect(unsavedChanges(config, { ...config, advanced: { spec_type: "ngram-mod", seed: 1, load_mode: "mmap" } }))
    .toEqual(["Load mode", "Repeated text", "Seed"]);
  expect(fieldPlace("advanced-spec_type")).toEqual({ tab: "runtime", label: "Repeated text" });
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
  expect(container.querySelector("[data-unsaved-count]")?.textContent).toBe("1 unsaved");
  expect(container.querySelector("[data-unsaved]")?.textContent).toBe("Context size");
  expect(container.querySelector("[data-unsaved] [data-full-text]")?.getAttribute("title")).toBe("1 unsaved change: Context size");
});

const preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const setupButton = () => container.querySelector<HTMLButtonElement>('[data-row-id="setup:p1"] button[aria-pressed]')!;
const slotButton = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")].filter((b) => b.textContent === label);

it("marks the preset row and saves to it from the prompt, then moves on", async () => {
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [preset], default_id: null, last_used: null });
  const update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name) => ({ ...preset, id, name, ctx_size: 4096 }));
  await act(async () => { root.render(<Home />); });
  await click(setupButton());
  await type("ctx_size", "4096");
  expect(container.querySelector('[data-row-id="setup:p1"] [aria-label="Unsaved changes"]')).not.toBeNull();
  expect(container.querySelector('[data-row-id="model:/m/a.gguf"] [aria-label="Unsaved changes"]')).toBeNull();
  await click(rowButton("b.gguf"));
  expect(prompt()).toContain("1 unsaved change to coding-32k");
  await click(button("Save"));
  expect(update).toHaveBeenCalledTimes(1);
  expect(update.mock.calls[0].slice(0, 2)).toEqual(["p1", "coding-32k"]);
  expect(update.mock.calls[0][5]).toMatchObject({ ctx_size: 4096 });
  expect(selectedRow()).toBe("b.gguf");
});

it("repeats the same save when a non-loopback bind is confirmed", async () => {
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [preset], default_id: null, last_used: null });
  const update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, _m, _h, _p, _o, confirmed) =>
    (confirmed ? { ...preset, id, name, host: "0.0.0.0" } : { status: "confirm_nonloopback" }));
  const create = vi.spyOn(api, "createPreset");
  await act(async () => { root.render(<Home />); });
  await click(setupButton());
  const host = container.querySelector<HTMLInputElement>("#top-card-host")!;
  await act(async () => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(host, "0.0.0.0");
    host.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click([...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === 'Save to "coding-32k"')!);
  await click(slotButton("Confirm save")[0]);
  expect(update.mock.calls.map((call) => [call[0], call[1], call[6]])).toEqual([["p1", "coding-32k", false], ["p1", "coding-32k", true]]);
  expect(create).not.toHaveBeenCalled();
});

it("saves a model's changes as a new preset from the prompt, one Cancel at a time", async () => {
  const create = vi.spyOn(api, "createPreset").mockImplementation(async (name, model_path, host, port) => ({ id: "p2", name, model_path, host, port, created_at: 2 }));
  await act(async () => { root.render(<Home />); });
  await click(rowButton("a.gguf"));
  await type("ctx_size", "4096");
  await click(rowButton("b.gguf"));
  await click(button("Save as preset…"));
  // While the name is asked for, the prompt's own Discard and Cancel step aside.
  expect(slotButton("Cancel")).toHaveLength(1);
  expect(slotButton("Discard")).toHaveLength(0);
  const name = container.querySelector<HTMLInputElement>('[data-notice-actions="unsaved"] input[aria-label="Preset name"]')!;
  await act(async () => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(name, "a 4k");
    name.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await click(slotButton("Save")[0]);
  expect(create.mock.calls.map((call) => [call[0], call[4]?.ctx_size])).toEqual([["a 4k", 4096]]);
  expect(selectedRow()).toBe("b.gguf");
});

it("lists what a Last used card's launch changes from its saved preset, and asks before leaving it", async () => {
  // Started at 32768, then saved to 4096: the card shows the launch, which differs from the preset
  // that Save to "coding-32k" writes, so the list names it.
  const launched = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, n_gpu_layers: null, threads: null, extra_args: null, preset_id: "p1" };
  vi.spyOn(api, "listPresets").mockResolvedValue({
    presets: [{ ...preset, ctx_size: 4096 }], default_id: null, last_used: { config: launched, preset_id: "p1", per_model: {} },
  });
  const update = vi.spyOn(api, "updatePreset");
  await act(async () => { root.render(<Home />); });
  expect(container.querySelector<HTMLInputElement>("#ctx_size")!.value).toBe("32768");
  expect(container.querySelector("[data-unsaved]")?.textContent).toBe("Context size");
  await click(rowButton("b.gguf"));
  expect(prompt()).toBe("1 unsaved change to coding-32k");
  await click(button("Discard"));
  expect(selectedRow()).toBe("b.gguf");
  expect(update).not.toHaveBeenCalled();
});

it("keeps the running card on its preset after Save to it changes the preset", async () => {
  const running = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, n_gpu_layers: null, threads: null, extra_args: null, preset_id: "p1" };
  // The model row would match the launch too: its last-used options are the launch's.
  const lastUsed = { config: running, preset_id: "p1", per_model: { "/m/a.gguf": { ctx_size: 32768, n_gpu_layers: null, threads: null, extra_args: null } } };
  let saved: Preset = { ...preset };
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ presets: [saved], default_id: null, last_used: lastUsed }));
  const update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, _m, _h, _p, options) => {
    saved = { ...preset, id, name, ctx_size: options?.ctx_size ?? null };
    return saved;
  });
  useAppStore.setState({ server: { id: 1, phase: "ready", config: running, pid: 1, stop_error: null } });
  await act(async () => { root.render(<Home />); });
  const runningRow = () => container.querySelector('[data-row-id="setup:p1"]')?.textContent ?? "";
  expect(runningRow()).toContain("● running");
  await click([...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === "Basics")!);
  await type("ctx_size", "4096");
  await click([...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === 'Save to "coding-32k"')!);
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
  expect(update).toHaveBeenCalledTimes(1);
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  expect(runningRow()).toContain("● running");
  expect(container.querySelector('[data-row-id="model:/m/a.gguf"]')?.textContent ?? "").not.toContain("● running");
  // The panel still saves to the preset.
  expect([...container.querySelectorAll<HTMLButtonElement>("button")].some((b) => b.textContent === 'Save to "coding-32k"')).toBe(true);
  expect(container.querySelector("[data-unsaved]")).toBeNull();
});
