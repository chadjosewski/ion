// @vitest-environment jsdom
// Save as preset… and Save as new…: once the new preset is saved and read back, the panel moves to it
// if it still shows the row the save was made on. A row chosen meanwhile stays, and the new preset is
// listed either way.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LaunchCheck, type LocalModel, type Preset, type PresetStore } from "./api/tauri";
import { CHECK_DELAY_MS } from "./lib/launchCheck";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const A = "model:/m/a.gguf";
const B = "model:/m/b.gguf";
const CODING = "setup:p1";
const MADE = "setup:p10";
const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
type Created = Awaited<ReturnType<typeof api.createPreset>>;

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
  store = { presets: [coding], default_id: null, last_used: null };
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
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const press = async (button: HTMLButtonElement | null | undefined) => {
  expect(button).toBeTruthy();
  expect(button!.disabled).toBe(false);
  await act(async () => { button!.click(); });
  await flush();
};
const choose = (id: string) => press(container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`));
const selectedId = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
const listed = (id: string) => container.querySelector(`[data-row-id="${id}"]`) !== null;
const notice = (id: string) => container.querySelector(`[data-notice="${id}"]`);
/** A button beside the notice `id`, which can share its label with one in the panel's header. */
const noticeButton = (id: string, label: string) => [...container.querySelectorAll<HTMLButtonElement>(`[data-notice-actions="${id}"] button`)].find((b) => b.textContent === label);
async function type(input: HTMLInputElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function renderHome(row: string) {
  await act(async () => root.render(<Home />));
  await flush();
  await flush();
  await choose(row);
  expect(selectedId()).toBe(row);
}
async function saveAs(label: string) {
  await press(buttonNamed(label));
  await type(container.querySelector<HTMLInputElement>('input[aria-label="Preset name"]')!, "a new one");
  await press(buttonNamed("Save"));
}
/** The shown row's context size edited, once the edit has reached Home. */
async function editContext() {
  await type(container.querySelector<HTMLInputElement>("#ctx_size")!, "4096");
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, CHECK_DELAY_MS + 50)); });
  await flush();
}

/** `create_preset` held until the test answers it. `made` writes the new preset and answers with it. */
function heldCreate() {
  const answer = deferred<Created>();
  const create = vi.spyOn(api, "createPreset").mockImplementationOnce(() => answer.promise);
  const settle = async (run: () => void) => { await act(async () => run()); await flush(); };
  return {
    create,
    made: () => settle(() => {
      const [name, model_path, host, port, options = {}] = create.mock.lastCall!;
      const preset: Preset = { id: "p10", name, model_path, host, port, created_at: 2, ctx_size: options.ctx_size ?? null };
      store = { ...store, presets: [...store.presets, preset] };
      answer.resolve(preset);
    }),
    answered: (outcome: Created) => settle(() => answer.resolve(outcome)),
    failed: (error: unknown) => settle(() => answer.reject(error)),
  };
}

for (const [label, row] of [["Save as preset…", A], ["Save as new…", CODING]] as const) {
  it(`${label} leaves the panel on a row chosen while the preset is saved, and lists the preset`, async () => {
    await renderHome(row);
    const held = heldCreate();
    await saveAs(label);
    expect(held.create).toHaveBeenCalledTimes(1);
    await choose(B);
    await held.made();
    expect(selectedId()).toBe(B);
    expect(listed(MADE)).toBe(true);
  });

  it(`${label} moves the panel to the new preset when no other row was chosen`, async () => {
    await renderHome(row);
    const held = heldCreate();
    await saveAs(label);
    expect(selectedId()).toBe(row);
    await held.made();
    expect(selectedId()).toBe(MADE);
  });
}

it("moves to the new preset when the row it was made from was left and chosen again before the save answered", async () => {
  await renderHome(A);
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await choose(A);
  await held.made();
  expect(selectedId()).toBe(MADE);
});

it("stays when another row was shown as the save answered, also when the first row is chosen again before the read-back", async () => {
  await renderHome(A);
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  const readBack = deferred<PresetStore>();
  vi.mocked(api.listPresets).mockImplementationOnce(() => readBack.promise);
  await held.made();
  await choose(A);
  await act(async () => readBack.resolve({ ...store }));
  await flush();
  expect(selectedId()).toBe(A);
  expect(listed(MADE)).toBe(true);
});

it("stays on a row chosen while the new preset is read back", async () => {
  await renderHome(A);
  const held = heldCreate();
  await saveAs("Save as preset…");
  const readBack = deferred<PresetStore>();
  vi.mocked(api.listPresets).mockImplementationOnce(() => readBack.promise);
  await held.made();
  await choose(B);
  await act(async () => readBack.resolve({ ...store }));
  await flush();
  expect(selectedId()).toBe(B);
  expect(listed(MADE)).toBe(true);
});

for (const [name, other, end] of [["stays on a row chosen", true, B], ["moves to the new preset", false, MADE]] as const) {
  it(`${name} while a save confirmed for network access is under way`, async () => {
    await renderHome(A);
    const first = heldCreate();
    await saveAs("Save as preset…");
    await first.answered({ status: "confirm_nonloopback" } as Created);
    expect(notice("bind")).not.toBeNull();
    const second = heldCreate();
    await press(noticeButton("bind", "Confirm save"));
    expect(second.create.mock.lastCall![5]).toBe(true);
    if (other) await choose(B);
    await second.made();
    expect(selectedId()).toBe(end);
    expect(listed(MADE)).toBe(true);
  });
}

it("stays on the row a click went on to once the unsaved changes were discarded during the save", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  expect(selectedId()).toBe(A);
  expect(notice("unsaved")).not.toBeNull();
  await press(noticeButton("unsaved", "Discard"));
  expect(selectedId()).toBe(B);
  await held.made();
  expect(selectedId()).toBe(B);
  expect(store.presets.find((p) => p.id === "p10")?.ctx_size).toBe(4096);
  expect(listed(MADE)).toBe(true);
});

it("moves to the new preset, which holds the edits, while a click still waits on the unsaved changes", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  expect(notice("unsaved")).not.toBeNull();
  await held.made();
  expect(selectedId()).toBe(MADE);
  expect(notice("unsaved")).toBeNull();
});

it("goes on to the clicked row when the unsaved changes' own Save makes the preset", async () => {
  await renderHome(A);
  await editContext();
  await choose(B);
  const held = heldCreate();
  await press(noticeButton("unsaved", "Save as preset…"));
  await type(container.querySelector<HTMLInputElement>('[data-notice-actions="unsaved"] input[aria-label="Preset name"]')!, "a 4k");
  await press(noticeButton("unsaved", "Save"));
  expect(selectedId()).toBe(A);
  await held.made();
  expect(selectedId()).toBe(B);
  expect(listed(MADE)).toBe(true);
});

it("changes neither the row nor the list when the save fails or is refused after another row was chosen", async () => {
  await renderHome(A);
  const failing = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await failing.failed(new Error("disk full"));
  expect(selectedId()).toBe(B);
  expect(container.textContent).not.toContain("disk full");

  await choose(A);
  const refused = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await refused.answered({ status: "refused", decision: { ...admit, outcome: "refuse", headline: "Context too large." } } as Created);
  expect(selectedId()).toBe(B);
  expect(container.textContent).not.toContain("Context too large.");
  expect(listed(MADE)).toBe(false);
});

it("stays on the row, unlisted, and says why when the save is refused or fails there", async () => {
  await renderHome(A);
  const refused = heldCreate();
  await saveAs("Save as preset…");
  await refused.answered({ status: "refused", decision: { ...admit, outcome: "refuse", headline: "Context too large." } } as Created);
  expect(selectedId()).toBe(A);
  expect(container.textContent).toContain("Context too large.");

  const failing = heldCreate();
  await saveAs("Save as preset…");
  await failing.failed(new Error("disk full"));
  expect(selectedId()).toBe(A);
  expect(container.textContent).toContain("disk full");
  expect(listed(MADE)).toBe(false);
});
