// @vitest-environment jsdom
// The top card's preset saves on Home. A save a launch policy refuses says so on the panel's notice
// line, as no Start's refusal: the setups are not read again, nothing is checked again, and Save
// works again. A save clears what the last one left before it is sent. Save from the unsaved-changes
// prompt writes the selected preset under its own name, reads the setups again, then goes on to the
// row the click waited for.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LaunchCheck, type LocalModel, type Preset, type PresetStore } from "./api/tauri";
import { LAST_START_REFUSED } from "./components/home/TopCard";
import { Home } from "./pages/Home";
import { useAppStore, type StartOutcome } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const paused: LaunchCheck = { ...admit, outcome: "refuse", headline: "Saves are paused on this computer." };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
let store: PresetStore;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  store = { presets: [coding], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ ...store, presets: [...store.presets] }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous, true);
  vi.restoreAllMocks();
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((ok) => { resolve = ok; });
  return { promise, resolve };
}

const wait = (ms: number) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
const flush = () => wait(0);
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label)!;
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const notice = (id: string) => container.querySelector(`[data-notice="${id}"]`)?.textContent ?? null;
function setValue(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
async function type(id: string, value: string) {
  await act(async () => setValue(container.querySelector<HTMLInputElement>(`#${id}`)!, value));
  // The edit reaches Home once its check delay has passed.
  await wait(450);
}
/** Save as new… with the name `name`, from the panel's header. */
async function saveAsNew(name: string) {
  await click(buttonNamed("Save as new…"));
  await act(async () => setValue(container.querySelector<HTMLInputElement>('input[aria-label="Preset name"]')!, name));
  await click(buttonNamed("Save"));
  await flush();
}
const outcome = () => useAppStore.getState().startOutcome;

async function openSetup() {
  await act(async () => root.render(<Home />));
  await flush();
  await click(rowButton("setup:p1"));
  await flush();
}

it("says a refused save was not saved, as no Start's refusal, reads no setups and checks nothing again, and saves again", async () => {
  const create = vi.spyOn(api, "createPreset").mockResolvedValueOnce({ status: "refused", decision: paused } as never);
  await openSetup();
  const reads = vi.mocked(api.listPresets).mock.calls.length;
  const checks = vi.mocked(api.checkLaunch).mock.calls.length;
  await saveAsNew("coding-8k");
  expect(create).toHaveBeenCalledTimes(1);
  expect(notice("save-refused")).toBe("Not saved: Saves are paused on this computer.");
  expect(container.textContent).not.toContain(LAST_START_REFUSED);
  expect(outcome().refusal?.fromStart).toBe(false);
  await wait(50);
  expect(vi.mocked(api.listPresets).mock.calls.length).toBe(reads);
  expect(vi.mocked(api.checkLaunch).mock.calls.length).toBe(checks);
  // The panel stays on the row it saved from.
  expect(rowButton("setup:p1").getAttribute("aria-pressed")).toBe("true");
  expect(buttonNamed("Save as new…").disabled).toBe(false);

  // A second save clears the refusal before it is sent, and works.
  const second = deferred<Preset>();
  const sent: { with?: StartOutcome } = {};
  create.mockImplementationOnce(() => { sent.with = outcome(); return second.promise; });
  await saveAsNew("coding-8k");
  expect(create).toHaveBeenCalledTimes(2);
  expect(sent.with?.refusal).toBeNull();
  expect(notice("save-refused")).toBeNull();
  // While it is sent, the panel's saves wait.
  expect(buttonNamed("Save as new…").disabled).toBe(true);
  store = { ...store, presets: [...store.presets, { ...coding, id: "p2", name: "coding-8k" }] };
  await act(async () => second.resolve({ ...coding, id: "p2", name: "coding-8k" }));
  await flush();
  await flush();
  expect(vi.mocked(api.listPresets).mock.calls.length).toBeGreaterThan(reads);
  expect(rowButton("setup:p2").getAttribute("aria-pressed")).toBe("true");
});

it("clears the last save's error before the next save is sent", async () => {
  const create = vi.spyOn(api, "createPreset").mockRejectedValueOnce(new Error("The presets file is read-only."));
  await openSetup();
  await saveAsNew("coding-8k");
  expect(notice("error")).toContain("The presets file is read-only.");
  const sent: { with?: StartOutcome } = {};
  create.mockImplementationOnce(() => { sent.with = outcome(); return new Promise(() => {}); });
  await saveAsNew("coding-8k");
  expect(create).toHaveBeenCalledTimes(2);
  expect(sent.with?.error).toBeNull();
  expect(notice("error")).toBeNull();
});

it("saves from the unsaved-changes prompt to the selected preset, reads the setups again, then goes on to the row it waited for", async () => {
  // What the last Start left on the preset's row; going on to another row drops it.
  useAppStore.setState({ startOutcome: { rowId: "setup:p1", error: null, refusal: null, previous: { config: { model_path: "/m/old.gguf", host: "127.0.0.1", port: 8080 }, presetId: null, decision: null } } });
  const create = vi.spyOn(api, "createPreset");
  const update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, model_path, host, port, options = {}) => {
    const written: Preset = { ...coding, id, name, model_path, host, port, ctx_size: options.ctx_size ?? null };
    store = { ...store, presets: store.presets.map((p) => (p.id === id ? written : p)) };
    return written;
  });
  await act(async () => root.render(<Home />));
  await flush();
  expect(rowButton("setup:p1").getAttribute("aria-pressed")).toBe("true");
  await type("ctx_size", "4096");
  await click(rowButton("model:/m/b.gguf"));
  expect(notice("unsaved")).not.toBeNull();
  expect(outcome().previous).not.toBeNull();
  // Whether the panel had gone on yet, at each read of the setups.
  const wentOn: boolean[] = [];
  vi.mocked(api.listPresets).mockImplementation(async () => {
    wentOn.push(outcome().previous === null);
    return { ...store, presets: [...store.presets] };
  });
  await click([...container.querySelectorAll<HTMLButtonElement>('[data-notice-actions="unsaved"] button')].find((b) => b.textContent === "Save")!);
  await flush();
  expect(update.mock.calls.map((call) => [call[0], call[1], call[5]?.ctx_size])).toEqual([["p1", "coding-32k", 4096]]);
  expect(create).not.toHaveBeenCalled();
  expect(wentOn[0]).toBe(false);
  expect(rowButton("model:/m/b.gguf").getAttribute("aria-pressed")).toBe("true");
  expect(outcome().previous).toBeNull();
  expect(notice("unsaved")).toBeNull();
});
