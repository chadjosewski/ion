// @vitest-environment jsdom
// The top card's preset saves, as Home drives them: a save a launch policy refuses for now checks the
// card again, a new preset whose read-back lands after another row was chosen leaves the panel on that
// row, and a row menu's Set as auto-start default runs only on the row it was asked for.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LaunchCheck, type LocalModel, type Preset, type PresetStore, type ServerConfig } from "./api/tauri";
import { TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import { CHECK_DELAY_MS } from "./lib/launchCheck";
import type { TopCard } from "./lib/homeModel";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const refusal = (transient: boolean) => ({ ...admit, outcome: "refuse", transient, headline: transient ? "The policy service is starting." : "Context too large for this machine." }) as unknown as LaunchCheck;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
// The preset store the backend holds: a create writes it, and Home reads it back.
let store: PresetStore;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  store = { presets: [], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ ...store, presets: [...store.presets] }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "readAutostartLog").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const topCard = () => container.querySelector<HTMLElement>('section[aria-label="Top card"]');
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const selectedId = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
const START_LABELS = ["Start server", "Checking…", "Switch to this", "Switching…"];
const startButton = () => [...(topCard()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => START_LABELS.includes(b.textContent ?? ""));
async function type(input: HTMLInputElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
const field = (id: string) => container.querySelector<HTMLInputElement>(`#${id}`)!;
async function renderHome() {
  await act(async () => root.render(<Home />));
  await flush();
  await flush();
}
async function saveAsNew(label: string, name: string) {
  await click(buttonNamed(label)!);
  const input = container.querySelector<HTMLInputElement>('input[aria-label="Preset name"]')!;
  await type(input, name);
  await act(async () => { input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
  await flush();
}

// ---- A refused save ----

/** coding-32k's card with ctx_size edited to 4096, once that edit's own check has answered. */
async function editedPreset() {
  store = { presets: [coding], default_id: null, last_used: null };
  await renderHome();
  await click(rowButton("setup:p1"));
  await type(field("ctx_size"), "4096");
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, CHECK_DELAY_MS + 50)); });
  await vi.waitFor(async () => { await flush(); expect(startButton()?.textContent).toBe("Start server"); }, 5000);
}
/** The checks made since `from` of the edited configuration. */
const editedChecks = (from: number) => vi.mocked(api.checkLaunch).mock.calls.slice(from).filter(([config]) => config.ctx_size === 4096);

it("checks the card again when a save is refused for now, and reads Checking until that answer", async () => {
  await editedPreset();
  const save = vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: refusal(true) });
  const before = vi.mocked(api.checkLaunch).mock.calls.length;
  const recheck = deferred<LaunchCheck>();
  vi.mocked(api.checkLaunch).mockReturnValue(recheck.promise);
  await click(buttonNamed('Save to "coding-32k"')!);
  expect(save).toHaveBeenCalledTimes(1);
  await vi.waitFor(async () => { await flush(); expect(editedChecks(before)).toHaveLength(1); });
  expect(startButton()?.textContent).toBe("Checking…");
  expect(startButton()?.disabled).toBe(true);
  await act(async () => recheck.resolve(admit));
  await flush();
  expect(startButton()?.textContent).toBe("Start server");
});

it("keeps a save's lasting refusal without checking the card again", async () => {
  await editedPreset();
  vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "refused", decision: refusal(false) });
  const before = vi.mocked(api.checkLaunch).mock.calls.length;
  await click(buttonNamed('Save to "coding-32k"')!);
  await flush();
  expect(container.querySelector('[data-notice="save-refused"]')?.textContent).toContain("Context too large for this machine.");
  expect(editedChecks(before)).toHaveLength(0);
});

// ---- A new preset read back after another row was chosen ----

/** `create_preset` as the backend answers it: the new preset joins the store. */
function mockCreate() {
  return vi.spyOn(api, "createPreset").mockImplementation(async (name, model_path, host, port, options = {}) => {
    const made: Preset = { id: `p${store.presets.length + 10}`, name, model_path, host, port, created_at: 2, ctx_size: options.ctx_size ?? null };
    store = { ...store, presets: [...store.presets, made] };
    return made;
  });
}

it("leaves the panel on a row chosen while a new preset is read back", async () => {
  const create = mockCreate();
  await renderHome();
  await click(rowButton("model:/m/a.gguf"));
  // The read after the create waits until the other row is chosen.
  const readBack = deferred<PresetStore>();
  const reads = vi.mocked(api.listPresets);
  const readsBefore = reads.mock.calls.length;
  reads.mockImplementationOnce(() => readBack.promise);
  await saveAsNew("Save as preset…", "a 4k");
  expect(create).toHaveBeenCalledTimes(1);
  expect(reads.mock.calls.length).toBe(readsBefore + 1);
  await click(rowButton("model:/m/b.gguf"));
  expect(selectedId()).toBe("model:/m/b.gguf");
  await act(async () => readBack.resolve({ ...store, presets: [...store.presets] }));
  await flush();
  expect(selectedId()).toBe("model:/m/b.gguf");
  expect(topCard()!.textContent).toContain("b.gguf");
  // The new preset is listed, and the panel moves to it only when asked.
  expect(container.querySelector('[data-row-id="setup:p10"]')).not.toBeNull();
});

it("moves the panel to a new preset read back while its row is still shown", async () => {
  mockCreate();
  await renderHome();
  await click(rowButton("model:/m/a.gguf"));
  await saveAsNew("Save as preset…", "a 4k");
  expect(selectedId()).toBe("setup:p10");
});

// ---- A row menu's Set as auto-start default ----

const p2: Preset = { ...coding, id: "p2", name: "chat-8k", model_path: "/m/b.gguf", ctx_size: 8192 };
const cfg = (preset: Preset): ServerConfig => ({ model_path: preset.model_path, host: preset.host, port: preset.port, ctx_size: preset.ctx_size ?? null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {}, preset_id: preset.id });
const cardOf = (preset: Preset): TopCard => ({ kind: "config", rowId: `setup:${preset.id}`, config: cfg(preset), label: "Selected", setupName: preset.name });
const queue: CheckQueue = {
  setConfigs() {}, setRevision() {}, stop() {}, subscribe: () => () => {}, hold() {}, idle: async () => {}, recheck() {},
  revision: () => "r1", pending: () => false,
  answer: (id) => (id === "top" ? { check: admit, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
};

it("runs a row menu's Set as auto-start default only on the row it names, once per request", async () => {
  useAppStore.setState({ presets: [coding, p2], defaultPresetId: null });
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
  const panel = (preset: Preset, request: { rowId: string; n: number }) => (
    <TopCardContainer card={cardOf(preset)} queue={queue} groups={[]} signIn={null} signInConfig={null} setDefault={request}
      onConfigChange={() => {}} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />
  );
  // The panel already shows the request it mounts with as done.
  await act(async () => root.render(panel(coding, { rowId: "setup:p1", n: 1 })));
  await flush();
  expect(setDefault).not.toHaveBeenCalled();
  // A request for a row the panel does not show lapses, also once the panel shows that row.
  await act(async () => root.render(panel(coding, { rowId: "setup:p2", n: 2 })));
  await flush();
  expect(setDefault).not.toHaveBeenCalled();
  await act(async () => root.render(panel(p2, { rowId: "setup:p2", n: 2 })));
  await flush();
  expect(setDefault).not.toHaveBeenCalled();
  // A new request for the row shown runs.
  await act(async () => root.render(panel(p2, { rowId: "setup:p2", n: 3 })));
  await flush();
  expect(setDefault.mock.calls).toEqual([["p2"]]);
});
