// @vitest-environment jsdom
// Save as preset… and Save as new…: once the new preset is saved and read back, the panel moves to it
// if it still shows the row the save was made on. A row chosen meanwhile stays, and the new preset is
// listed either way. A click that waits on the unsaved changes goes on once a preset holds them. A save
// whose network access question comes when another row is shown says that the preset was not saved.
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
const contextField = () => container.querySelector<HTMLInputElement>("#ctx_size")!;
const hostField = () => container.querySelector<HTMLInputElement>("#top-card-host")!;
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
/** The shown row's context size edited, once the edit has reached Home. */
const editContext = (value = "4096") => edit(contextField(), value);
const editHost = (value: string) => edit(hostField(), value);
async function edit(input: HTMLInputElement, value: string) {
  await type(input, value);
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

type Held = ReturnType<typeof heldCreate>;
const needsConfirmation = { status: "confirm_nonloopback" } as Created;
/** Model rows launch on an address other machines can reach, so an unedited row's save asks first. */
function openDefaults() {
  vi.mocked(api.getSettings).mockImplementation(async () => ({ default_host: "0.0.0.0", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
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

for (const [label, row] of [["Save as preset…", A], ["Save as new…", CODING]] as const) {
  it(`${label} takes a click that waits on the unsaved changes on to its row once the preset holds them`, async () => {
    const before = row === A ? "" : "32768";
    await renderHome(row);
    await editContext();
    const held = heldCreate();
    await saveAs(label);
    await choose(B);
    expect(selectedId()).toBe(row);
    expect(notice("unsaved")).not.toBeNull();
    await held.made();
    expect(selectedId()).toBe(B);
    expect(notice("unsaved")).toBeNull();
    expect(listed(MADE)).toBe(true);
    // The edits are in the new preset, and in no other row.
    await choose(row);
    expect(contextField().value).toBe(before);
    expect(container.querySelector("[data-unsaved-count]")).toBeNull();
    await choose(MADE);
    expect(contextField().value).toBe("4096");
  });
}

it("goes on to the row clicked last when two rows were clicked during the save", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await choose(CODING);
  expect(selectedId()).toBe(A);
  await held.made();
  expect(selectedId()).toBe(CODING);
  expect(notice("unsaved")).toBeNull();
});

it("moves to the new preset when the click that waited was cancelled during the save", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await press(noticeButton("unsaved", "Cancel"));
  await held.made();
  expect(selectedId()).toBe(MADE);
});

it("goes on with a click made on the edited row after the save, before the presets are read back", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  const readBack = deferred<PresetStore>();
  vi.mocked(api.listPresets).mockImplementationOnce(() => readBack.promise);
  await held.made();
  expect(selectedId()).toBe(A);
  await choose(B);
  expect(selectedId()).toBe(B);
  await act(async () => readBack.resolve({ ...store }));
  await flush();
  expect(selectedId()).toBe(B);
  expect(listed(MADE)).toBe(true);
});

it("stays on a first row chosen again after the waiting click went on, before the presets are read back", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  const readBack = deferred<PresetStore>();
  vi.mocked(api.listPresets).mockImplementationOnce(() => readBack.promise);
  await held.made();
  expect(selectedId()).toBe(B);
  await choose(A);
  await act(async () => readBack.resolve({ ...store }));
  await flush();
  expect(selectedId()).toBe(A);
  expect(listed(MADE)).toBe(true);
});

it("still asks about an edit made after the save, which the new preset does not hold", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  const readBack = deferred<PresetStore>();
  vi.mocked(api.listPresets).mockImplementationOnce(() => readBack.promise);
  await held.made();
  await editContext("2048");
  await choose(B);
  expect(notice("unsaved")).not.toBeNull();
  await act(async () => readBack.resolve({ ...store }));
  await flush();
  expect(selectedId()).toBe(A);
  expect(notice("unsaved")).not.toBeNull();
  expect(contextField().value).toBe("2048");
});

it("goes on with a click after the save when the presets could not be read back", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  vi.mocked(api.listPresets).mockRejectedValueOnce(new Error("unreadable"));
  await held.made();
  expect(selectedId()).toBe(A);
  await choose(B);
  expect(selectedId()).toBe(B);
});

it("asks about the edits again once the presets were read and the panel stayed on the row", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  // The read after the save is overtaken by a newer one, so the panel does not move.
  const slow = deferred<PresetStore>();
  vi.mocked(api.listPresets).mockImplementationOnce(() => slow.promise);
  await act(async () => useAppStore.getState().setPage("doctor"));
  await held.made();
  await act(async () => useAppStore.getState().setPage("home"));
  await flush();
  expect(selectedId()).toBe(A);
  expect(listed(MADE)).toBe(true);
  await choose(B);
  expect(selectedId()).toBe(A);
  expect(notice("unsaved")).not.toBeNull();
});

for (const [name, answer, shows] of [
  ["fails", (held: Held) => held.failed(new Error("disk full")), "disk full"],
  ["is refused", (held: Held) => held.answered({ status: "refused", decision: { ...admit, outcome: "refuse", headline: "Context too large." } } as Created), "Context too large."],
] as const) {
  it(`keeps the edits, the question and the click when the save ${name}`, async () => {
    await renderHome(A);
    await editContext();
    const held = heldCreate();
    await saveAs("Save as preset…");
    await choose(B);
    await answer(held);
    expect(selectedId()).toBe(A);
    expect(notice("unsaved")?.textContent).toBe("1 unsaved change to a.gguf");
    expect(contextField().value).toBe("4096");
    expect(listed(MADE)).toBe(false);
    // Fit check lists every notice: the reason is there too.
    await press([...container.querySelectorAll<HTMLButtonElement>("[data-notice-more]")][0]);
    const picker = container.querySelector<HTMLSelectElement>('select[aria-label="Notice shown"]');
    await act(async () => { picker!.value = "1"; picker!.dispatchEvent(new Event("change", { bubbles: true })); });
    expect(container.textContent).toContain(shows);
    await press(noticeButton("unsaved", "Discard"));
    expect(selectedId()).toBe(B);
  });
}

it("asks for network access on the row while a click waits, and goes on once the confirmed save made the preset", async () => {
  await renderHome(A);
  await editHost("0.0.0.0");
  const first = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await first.answered(needsConfirmation);
  expect(selectedId()).toBe(A);
  expect(notice("bind")).not.toBeNull();
  expect(notice("not-saved")).toBeNull();
  // Cancel leaves the edits and the first question.
  await press(noticeButton("bind", "Cancel"));
  expect(notice("unsaved")?.textContent).toBe("1 unsaved change to a.gguf");
  expect(hostField().value).toBe("0.0.0.0");

  const again = heldCreate();
  await saveAs("Save as preset…");
  await again.answered(needsConfirmation);
  const second = heldCreate();
  await press(noticeButton("bind", "Confirm save"));
  expect(second.create.mock.lastCall![5]).toBe(true);
  expect(selectedId()).toBe(A);
  await second.made();
  expect(selectedId()).toBe(B);
  expect(notice("unsaved")).toBeNull();
  expect(listed(MADE)).toBe(true);
});

it('takes a waiting click on to its row once Save to "name" wrote the edits', async () => {
  await renderHome(CODING);
  await editContext();
  const answer = deferred<Created>();
  const update = vi.spyOn(api, "updatePreset").mockImplementationOnce(() => answer.promise);
  await press(buttonNamed('Save to "coding-32k"'));
  expect(update).toHaveBeenCalledTimes(1);
  await choose(B);
  expect(notice("unsaved")).not.toBeNull();
  const written = { ...coding, ctx_size: 4096 };
  store = { ...store, presets: [written] };
  await act(async () => answer.resolve(written));
  await flush();
  expect(selectedId()).toBe(B);
  expect(notice("unsaved")).toBeNull();
  await choose(CODING);
  expect(contextField().value).toBe("4096");
  expect(container.querySelector("[data-unsaved-count]")).toBeNull();
});

it("takes a waiting click on once Set as auto-start default made the preset and set it, and still shows its note", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockImplementation(async (id) => {
    store = { ...store, default_id: id };
    return { rebound: false, note: "Bind the sign-in task again in Settings." };
  });
  await press(buttonNamed("Set as auto-start default"));
  await choose(B);
  expect(notice("unsaved")).not.toBeNull();
  await held.made();
  expect(setDefault.mock.calls).toEqual([["p10"]]);
  expect(selectedId()).toBe(B);
  expect(notice("unsaved")).toBeNull();
  expect(notice("default-saved")?.textContent).toContain("Bind the sign-in task again in Settings.");
  // The note is over once the next row is chosen.
  await choose(CODING);
  expect(notice("default-saved")).toBeNull();
});

it("keeps the question and the click when the preset was made but could not be set as the default", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  vi.spyOn(api, "setDefaultPreset").mockRejectedValue(new Error("disk full"));
  await press(buttonNamed("Set as auto-start default"));
  await choose(B);
  await held.made();
  expect(selectedId()).toBe(A);
  expect(notice("unsaved")).not.toBeNull();
  expect(contextField().value).toBe("4096");
  await press(noticeButton("unsaved", "Cancel"));
  expect(notice("error")?.textContent).toContain("Could not set the auto-start default.");
});

it("goes back to the running server when Back was clicked during the save", async () => {
  const config = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null };
  useAppStore.setState({ server: { id: 1, phase: "ready", config, pid: 1, stop_error: null } });
  await renderHome(CODING);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as new…");
  await press(buttonNamed("Back to the running server"));
  expect(notice("unsaved")).not.toBeNull();
  await held.made();
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  expect(container.querySelector("[data-unsaved-count]")).toBeNull();
  expect(notice("unsaved")).toBeNull();
  expect(listed(MADE)).toBe(true);
});

for (const page of ["settings", "doctor"] as const) {
  it(`goes on with the waiting click while the ${page} page shows, also when coming back reads the presets again`, async () => {
    await renderHome(A);
    await editContext();
    const held = heldCreate();
    await saveAs("Save as preset…");
    await choose(B);
    await act(async () => useAppStore.getState().setPage(page));
    // The read after the save is overtaken by the one Home makes when it shows again.
    const slow = deferred<PresetStore>();
    vi.mocked(api.listPresets).mockImplementationOnce(() => slow.promise);
    await held.made();
    await act(async () => useAppStore.getState().setPage("home"));
    await flush();
    await act(async () => slow.resolve({ ...store }));
    await flush();
    expect(selectedId()).toBe(B);
    expect(notice("unsaved")).toBeNull();
    expect(listed(MADE)).toBe(true);
  });
}

it("keeps keyboard focus on the clicked row, and moves it there from the question that goes", async () => {
  await renderHome(A);
  for (const from of ["row", "question"]) {
    await editContext();
    const held = heldCreate();
    await saveAs("Save as preset…");
    rowButton(B).focus();
    await choose(B);
    if (from === "question") noticeButton("unsaved", "Discard")!.focus();
    expect(document.activeElement).not.toBe(document.body);
    await held.made();
    expect(selectedId()).toBe(B);
    expect(document.activeElement).toBe(rowButton(B));
    await choose(A);
  }
});

it("leaves the focus alone when it is neither on the row nor on the question", async () => {
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  rowButton(CODING).focus();
  await held.made();
  expect(selectedId()).toBe(B);
  expect(document.activeElement).toBe(rowButton(CODING));
});

it("takes the saved preset after the panel is gone without an error or another save", async () => {
  const errors = vi.spyOn(console, "error").mockImplementation(() => {});
  await renderHome(A);
  await editContext();
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await act(async () => root.render(null));
  await held.made();
  expect(held.create).toHaveBeenCalledTimes(1);
  expect(errors).not.toHaveBeenCalled();
});

it("takes the network access question after the panel is gone without an error or a save", async () => {
  const errors = vi.spyOn(console, "error").mockImplementation(() => {});
  openDefaults();
  await renderHome(A);
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await act(async () => root.render(null));
  await held.answered(needsConfirmation);
  expect(held.create).toHaveBeenCalledTimes(1);
  expect(errors).not.toHaveBeenCalled();
});

it("keeps the network access question when a row is clicked under it, and goes on once it is confirmed", async () => {
  await renderHome(A);
  await editHost("0.0.0.0");
  const first = heldCreate();
  await saveAs("Save as preset…");
  await first.answered(needsConfirmation);
  await choose(B);
  expect(selectedId()).toBe(A);
  expect(notice("bind")).not.toBeNull();
  const second = heldCreate();
  await press(noticeButton("bind", "Confirm save"));
  await second.made();
  expect(selectedId()).toBe(B);
  expect(notice("unsaved")).toBeNull();
  await choose(A);
  expect(hostField().value).toBe("127.0.0.1");
  expect(container.querySelector("[data-unsaved-count]")).toBeNull();
});

const LOST = 'Not saved: saving "a new one" with network access (0.0.0.0:8080) needs your confirmation. Select a.gguf and save it again.';

it("says on the row shown that the preset was not saved when its network access question comes after another row was chosen", async () => {
  openDefaults();
  await renderHome(A);
  const first = heldCreate();
  await saveAs("Save as preset…");
  rowButton(B).focus();
  await choose(B);
  await first.answered(needsConfirmation);
  expect(selectedId()).toBe(B);
  expect(document.activeElement).toBe(rowButton(B));
  expect(notice("bind")).toBeNull();
  expect(notice("not-saved")?.textContent).toBe(LOST);
  expect(notice("not-saved")?.getAttribute("role")).toBe("alert");
  // A third row chosen at once does not hide it, and the row it was saved from shows it too.
  await choose(CODING);
  expect(notice("not-saved")?.textContent).toBe(LOST);
  await choose(A);
  expect(notice("bind")).toBeNull();
  expect(notice("not-saved")?.textContent).toBe(LOST);
  expect(first.create).toHaveBeenCalledTimes(1);
  expect(listed(MADE)).toBe(false);

  // Saved again there, it asks, and only the confirmed save makes the preset.
  const again = heldCreate();
  await saveAs("Save as preset…");
  expect(notice("not-saved")).toBeNull();
  await again.answered(needsConfirmation);
  expect(notice("bind")).not.toBeNull();
  const confirmed = heldCreate();
  await press(noticeButton("bind", "Confirm save"));
  await confirmed.made();
  expect(confirmed.create.mock.lastCall![5]).toBe(true);
  expect(selectedId()).toBe(MADE);
  expect(notice("not-saved")).toBeNull();
});

it("stops saying so once the row it was saved from was shown and left again", async () => {
  openDefaults();
  await renderHome(A);
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await held.answered(needsConfirmation);
  await choose(A);
  expect(notice("not-saved")).not.toBeNull();
  await choose(B);
  expect(notice("not-saved")).toBeNull();
});

it("says so too when the unsaved changes were discarded before the question came", async () => {
  await renderHome(A);
  await editHost("0.0.0.0");
  const held = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await press(noticeButton("unsaved", "Discard"));
  await held.answered(needsConfirmation);
  expect(selectedId()).toBe(B);
  expect(notice("bind")).toBeNull();
  expect(notice("not-saved")?.textContent).toBe(LOST);
});

it("says so on the same row when its configuration changed before the question came", async () => {
  openDefaults();
  await renderHome(A);
  const held = heldCreate();
  await saveAs("Save as preset…");
  vi.mocked(api.getSettings).mockImplementation(async () => ({ default_host: "0.0.0.0", default_port: 9090 }) as Awaited<ReturnType<typeof api.getSettings>>);
  await act(async () => useAppStore.getState().bumpSettingsRevision());
  await flush();
  await held.answered(needsConfirmation);
  expect(selectedId()).toBe(A);
  expect(notice("bind")).toBeNull();
  expect(notice("not-saved")?.textContent).toBe(LOST);
});

it("says so on whichever row shows after a change of the models folder that was under way", async () => {
  openDefaults();
  await renderHome(CODING);
  await editHost("0.0.0.0");
  const held = heldCreate();
  await saveAs("Save as new…");
  await act(async () => useAppStore.setState({ pathsBusy: true }));
  await held.answered(needsConfirmation);
  await act(async () => useAppStore.setState((s) => ({ pathsBusy: false, pathsRevision: s.pathsRevision + 1 })));
  await flush();
  await flush();
  expect(container.querySelector('section[aria-label="Top card"]')!.textContent).toContain("MODEL");
  expect(notice("bind")).toBeNull();
  expect(notice("not-saved")?.textContent).toBe(LOST.replace("a.gguf", "coding-32k"));
});

it("says so for Set as auto-start default, which sets nothing", async () => {
  openDefaults();
  await renderHome(A);
  const setDefault = vi.spyOn(api, "setDefaultPreset");
  const held = heldCreate();
  await press(buttonNamed("Set as auto-start default"));
  await choose(B);
  await held.answered(needsConfirmation);
  expect(notice("not-saved")?.textContent).toBe(
    'Not saved: saving "a · auto-start" with network access (0.0.0.0:8080) needs your confirmation. Select a.gguf and set it as the auto-start default again.');
  expect(setDefault).not.toHaveBeenCalled();
});

it("asks for network access on the row when only the Settings page was chosen meanwhile", async () => {
  openDefaults();
  await renderHome(A);
  const held = heldCreate();
  await saveAs("Save as preset…");
  await act(async () => useAppStore.getState().setPage("settings"));
  await held.answered(needsConfirmation);
  await act(async () => useAppStore.getState().setPage("home"));
  await flush();
  expect(selectedId()).toBe(A);
  expect(notice("bind")).not.toBeNull();
  expect(notice("not-saved")).toBeNull();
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

it("changes neither the row nor the list, and says why, when the save fails or is refused after another row was chosen", async () => {
  await renderHome(A);
  const failing = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await failing.failed(new Error("disk full"));
  expect(selectedId()).toBe(B);
  expect(notice("error")).toBeNull();
  expect(notice("late")?.textContent).toBe("a.gguf: disk full");

  await choose(A);
  const refused = heldCreate();
  await saveAs("Save as preset…");
  await choose(B);
  await refused.answered({ status: "refused", decision: { ...admit, outcome: "refuse", headline: "Context too large." } } as Created);
  expect(selectedId()).toBe(B);
  expect(notice("save-refused")).toBeNull();
  expect(notice("late")?.textContent).toBe('a.gguf: "a new one" was not saved: Context too large.');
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
