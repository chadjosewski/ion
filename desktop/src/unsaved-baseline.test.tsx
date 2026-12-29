// @vitest-environment jsdom
// What a card naming a preset counts as unsaved, and what a start does to the panel's edits: the
// list is measured against the preset's saved configuration, so Save to "name" writes exactly what
// it names and nothing is left after it; a start launches what the panel shows and keeps the
// edits listed against the preset until they are saved or discarded.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type Preset, type PresetStore, type ServerConfig } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const launch = (patch: Partial<ServerConfig> = {}): ServerConfig => ({
  model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, n_gpu_layers: null, threads: null, extra_args: null, preset_id: "p1", ...patch,
});

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
let store: PresetStore;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  store = { presets: [coding], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ ...store, presets: [...store.presets] }));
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

/** `update_preset` as the backend answers it: the preset is written over. */
function mockUpdate() {
  return vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, model_path, host, port, options = {}) => {
    const written: Preset = {
      id, name, model_path, host, port, created_at: 1, ctx_size: options.ctx_size ?? null, n_gpu_layers: options.n_gpu_layers ?? null, extra_args: options.extra_args ?? null,
    };
    store = { ...store, presets: store.presets.map((p) => (p.id === id ? written : p)) };
    return written;
  });
}

const wait = (ms: number) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
const flush = () => wait(0);
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label)!;
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
const unsavedCount = () => container.querySelector("[data-unsaved-count]")?.textContent ?? null;
const unsavedNames = () => container.querySelector("[data-unsaved]")?.textContent ?? null;
async function type(id: string, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field(id), value);
    field(id).dispatchEvent(new Event("input", { bubbles: true }));
  });
  // The edit reaches Home once its check delay has passed.
  await wait(450);
}
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const extraArgs = () => container.querySelector<HTMLInputElement>('input[placeholder^="e.g. --chat-template-file"]')!;
async function typeExtraArgs(value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(extraArgs(), value);
    extraArgs().dispatchEvent(new Event("input", { bubbles: true }));
  });
  await wait(450);
}

it("lists nothing on a Last used card whose launch is its preset, and Save to waits for a change", async () => {
  store = { ...store, last_used: { config: launch(), preset_id: "p1", per_model: {} } };
  await act(async () => root.render(<Home />));
  await flush();
  expect(field("ctx_size").value).toBe("32768");
  expect(unsavedCount()).toBeNull();
  expect(buttonNamed('Save to "coding-32k"').disabled).toBe(true);
});

it("empties the list after Save to on a Last used card, and moves on without asking", async () => {
  store = { ...store, last_used: { config: launch(), preset_id: "p1", per_model: {} } };
  const update = mockUpdate();
  await act(async () => root.render(<Home />));
  await flush();
  await type("n_gpu_layers", "10");
  expect(unsavedCount()).toBe("1 unsaved");
  await click(buttonNamed('Save to "coding-32k"'));
  await flush();
  expect(update.mock.calls.map((call) => [call[5]?.ctx_size, call[5]?.n_gpu_layers])).toEqual([[32768, 10]]);
  expect(unsavedCount()).toBeNull();
  // Nothing is left to ask about: another row opens at once.
  await click(rowButton("model:/m/b.gguf"));
  expect(container.querySelector('[data-notice="unsaved"]')).toBeNull();
});

it("lists what a Last used card's launch changes from its preset, and Save to writes only what it lists", async () => {
  // The preset holds 32768; its last launch used 8192.
  store = { ...store, last_used: { config: launch({ ctx_size: 8192 }), preset_id: "p1", per_model: {} } };
  const update = mockUpdate();
  await act(async () => root.render(<Home />));
  await flush();
  expect(field("ctx_size").value).toBe("8192");
  expect(unsavedCount()).toBe("1 unsaved");
  expect(unsavedNames()).toBe("Context size");
  await type("n_gpu_layers", "10");
  expect(unsavedNames()).toBe("Context size, GPU layers");
  await click(buttonNamed('Save to "coding-32k"'));
  await flush();
  expect(update.mock.calls.map((call) => [call[5]?.ctx_size, call[5]?.n_gpu_layers])).toEqual([[8192, 10]]);
  expect(unsavedCount()).toBeNull();
});

for (const edits of [1, 2]) {
  it(`starts with ${edits} unsaved edit${edits === 1 ? "" : "s"}: the launch uses them, and the running card keeps them listed until saved`, async () => {
    const start = vi.spyOn(api, "startServer").mockResolvedValue({ status: "started" } as never);
    const update = mockUpdate();
    await act(async () => root.render(<Home />));
    await flush();
    await click(rowButton("setup:p1"));
    await type("ctx_size", "4096");
    if (edits === 2) await type("n_gpu_layers", "10");
    expect(unsavedCount()).toBe(`${edits} unsaved`);
    await click(buttonNamed("Start server"));
    await flush();
    const launched = start.mock.calls[0][0];
    expect([launched.ctx_size, launched.n_gpu_layers ?? null]).toEqual([4096, edits === 2 ? 10 : null]);
    // The server the start made is under way, then ready.
    await act(async () => { useAppStore.setState({ server: { id: 7, phase: "ready", config: launched, pid: 70, stop_error: null } }); });
    await flush();
    expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
    await click([...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === "Basics")!);
    expect(field("ctx_size").value).toBe("4096");
    expect(field("n_gpu_layers").value).toBe(edits === 2 ? "10" : "");
    expect(unsavedCount()).toBe(`${edits} unsaved`);
    // The edits reached the running card's check: it previews them, it does not wait on them.
    const checked = vi.mocked(api.checkLaunch).mock.calls.map((call) => call[0].ctx_size);
    expect(checked.at(-1)).toBe(4096);
    await click(buttonNamed('Save to "coding-32k"'));
    await flush();
    expect(update.mock.calls.map((call) => [call[5]?.ctx_size, call[5]?.n_gpu_layers ?? null])).toEqual([[4096, edits === 2 ? 10 : null]]);
    expect(unsavedCount()).toBeNull();
  });
}

it("says on the panel's notice line that a save a launch policy refused was not saved", async () => {
  const refused = { outcome: "refuse" as const, transient: false, blocks_save: true, headline: "Saves are paused on this computer.", findings: [], actions: [], working: [] };
  vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: refused } as never);
  await act(async () => root.render(<Home />));
  await flush();
  await click(rowButton("setup:p1"));
  await type("ctx_size", "4096");
  await click(buttonNamed('Save to "coding-32k"'));
  await flush();
  const notice = container.querySelector('[data-notice="save-refused"]');
  expect(notice?.textContent).toBe("Not saved: Saves are paused on this computer.");
  expect(unsavedCount()).toBe("1 unsaved");
  // The notice line opens Fit check, where the refusal's panel is.
  expect(container.querySelector("[data-notice-more]")).not.toBeNull();
});

// The last started configuration is recorded without the engine API key (`without_api_key` in
// presets.rs), so a preset whose Extra arguments hold its own key comes back to the Last used card
// without it. That removal is no change of the user's, and no save drops the preset's key for it.
for (const [form, own] of [["--api-key <key>", "--api-key s3cret -fa on"], ["--api-key=<key>", "--api-key=s3cret -fa on"]] as const) {
  it(`lists nothing on a Last used card whose launch only lost the preset's ${form}, and moves on without asking`, async () => {
    store = { presets: [{ ...coding, extra_args: own }], default_id: null, last_used: { config: launch({ extra_args: "-fa on" }), preset_id: "p1", per_model: {} } };
    await act(async () => root.render(<Home />));
    await flush();
    expect(unsavedCount()).toBeNull();
    expect(buttonNamed('Save to "coding-32k"').disabled).toBe(true);
    await click(rowButton("model:/m/b.gguf"));
    expect(container.querySelector('[data-notice="unsaved"]')).toBeNull();
  });

  it(`keeps the preset's ${form} when Save to on a Last used card writes another field`, async () => {
    store = { presets: [{ ...coding, extra_args: own }], default_id: null, last_used: { config: launch({ extra_args: "-fa on" }), preset_id: "p1", per_model: {} } };
    const update = mockUpdate();
    await act(async () => root.render(<Home />));
    await flush();
    await type("n_gpu_layers", "10");
    expect(unsavedNames()).toBe("GPU layers");
    await click(buttonNamed('Save to "coding-32k"'));
    await flush();
    expect(update.mock.calls.map((call) => [call[5]?.n_gpu_layers, call[5]?.extra_args])).toEqual([[10, own]]);
    expect(unsavedCount()).toBeNull();
  });
}

it("saves the user's own Extra arguments from a Last used card, without the key when they leave it out", async () => {
  store = { presets: [{ ...coding, extra_args: "--api-key s3cret -fa on" }], default_id: null, last_used: { config: launch({ extra_args: "-fa on" }), preset_id: "p1", per_model: {} } };
  const update = mockUpdate();
  await act(async () => root.render(<Home />));
  await flush();
  await typeExtraArgs("-fa off");
  expect(unsavedNames()).toBe("Extra arguments");
  await click(buttonNamed('Save to "coding-32k"'));
  await flush();
  expect(update.mock.calls.map((call) => call[5]?.extra_args)).toEqual(["-fa off"]);
  expect(unsavedCount()).toBeNull();
});

it("lists a Last used launch whose other Extra arguments differ from the preset, and Save to keeps the preset's key", async () => {
  store = { presets: [{ ...coding, extra_args: "-fa on --api-key s3cret" }], default_id: null, last_used: { config: launch({ extra_args: "-fa off" }), preset_id: "p1", per_model: {} } };
  const update = mockUpdate();
  await act(async () => root.render(<Home />));
  await flush();
  expect(unsavedNames()).toBe("Extra arguments");
  await click(buttonNamed('Save to "coding-32k"'));
  await flush();
  expect(update.mock.calls.map((call) => call[5]?.extra_args)).toEqual(["--api-key s3cret -fa off"]);
  expect(unsavedCount()).toBeNull();
});

it("lists nothing on a Last used card whose record still holds the preset's key, as one written before keys were dropped", async () => {
  store = { presets: [{ ...coding, extra_args: "--api-key s3cret -fa on" }], default_id: null, last_used: { config: launch({ extra_args: "--api-key s3cret -fa on" }), preset_id: "p1", per_model: {} } };
  await act(async () => root.render(<Home />));
  await flush();
  expect(extraArgs().value).toBe("--api-key s3cret -fa on");
  expect(unsavedCount()).toBeNull();
});
