// @vitest-environment jsdom
// The server panel's saves of a preset, on the panel alone. One save runs at a time, whichever button
// asks for it, and writes the configuration of the click. A save that ends late speaks of the row and
// the edits it was made on, not of those shown by then. Home hears of the save before the click that
// waited goes on. The note of a new auto-start default ends with its row, or with the next press.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type LaunchCheck, type Preset, type ServerConfig } from "./api/tauri";
import { TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import type { TopCard } from "./lib/homeModel";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 8192, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const open: ServerConfig = { ...cfg, host: "0.0.0.0" };
const rowCard = (rowId: string, setupName: string | null, config: ServerConfig = cfg): TopCard => ({ kind: "config", rowId, config, label: "Selected", setupName });
const FIRST = rowCard("setup:p1", "coding");
// Another preset with the very same configuration, so only the row tells the two apart.
const SECOND = rowCard("setup:p2", "coding copy");
const MODEL = rowCard("model:/m/a.gguf", null);
const preset = (id: string, name: string, config: ServerConfig = cfg): Preset => ({ id, name, model_path: config.model_path, host: config.host, port: config.port, ctx_size: config.ctx_size ?? null, created_at: 1 });
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const asks = { status: "confirm_nonloopback" } as const;
const queue: CheckQueue = {
  setConfigs() {}, setRevision() {}, stop() {}, subscribe: () => () => {}, hold() {}, idle: async () => {}, recheck() {},
  revision: () => "r1", pending: () => false,
  answer: (id) => (id === "top" ? { check: admit, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}
type Written = Awaited<ReturnType<typeof api.updatePreset>>;
type DefaultSet = Awaited<ReturnType<typeof api.setDefaultPreset>>;

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
type CardProps = Parameters<typeof TopCardContainer>[0];
let shown: CardProps;
/** What the panel told Home, in order. */
let told: string[];

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, presets: [preset("p1", "coding"), preset("p2", "coding copy")], defaultPresetId: null });
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  told = [];
  shown = {
    // The fields differ from what is saved, so Save to "name" has something to write.
    card: FIRST, saved: { ...cfg, ctx_size: 4096 }, queue, groups: [], signIn: null, signInConfig: null, tab: "basics",
    onConfigChange() {}, onClearSelection() {}, onServersChanged() {},
    onSaved: () => told.push("saved"), onCreated: (id, from) => told.push(`created ${id} from ${from}`),
  };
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
/** Renders the panel; again with other props is Home passing them. */
async function show(props: Partial<CardProps> = {}) {
  shown = { ...shown, ...props };
  await act(async () => root.render(<TopCardContainer {...shown} />));
  await flush();
}
/** A click on another row that waits on the unsaved changes. */
const leaving = () => ({ onProceed: () => { told.push("went on"); }, onCancel: () => { told.push("cancelled"); }, onEditsSaved: () => { told.push("went on, edits saved"); } });
const settle = async (run: () => void) => { await act(async () => run()); await flush(); };
/** The enabled button `label`, in the notice `id`'s actions when given. */
function button(label: string, id?: string): HTMLButtonElement {
  const found = [...container.querySelectorAll<HTMLButtonElement>(id ? `[data-notice-actions="${id}"] button` : "button")].find((b) => b.textContent === label);
  if (!found || found.disabled) throw new Error(`${label} is ${found ? "disabled" : "not shown"}`);
  return found;
}
const disabled = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label)?.disabled;
const press = (label: string, id?: string) => settle(() => button(label, id).click());
const notice = (id: string) => container.querySelector(`[data-notice="${id}"]`)?.textContent ?? null;
function typeInto(selector: string, value: string) {
  const input = container.querySelector<HTMLInputElement>(selector)!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
/** Opens Save as new… and names the preset; its Save is still to be pressed. */
async function nameNew(name: string) {
  await press("Save as new…");
  await settle(() => typeInto('input[aria-label="Preset name"]', name));
}
const SAVE = 'Save to "coding"';
const DEFAULT = "Set as auto-start default";

describe("a save that ends after another row was chosen", () => {
  it("does not ask for network access there, even when that row has the same configuration, and says that nothing was saved", async () => {
    const answer = deferred<Written>();
    const update = vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
    await show({ card: rowCard("setup:p1", "coding", open) });
    await press(SAVE);
    await show({ card: rowCard("setup:p2", "coding copy", open) });
    await settle(() => answer.resolve(asks));
    expect(notice("bind")).toBeNull();
    expect(notice("not-saved")).toBe('Not saved: saving "coding" with network access (0.0.0.0:8080) needs your confirmation. Select coding and save it again.');
    expect(update).toHaveBeenCalledTimes(1);
    expect(told).toEqual([]);
  });

  it("takes no click on from that row, whose own edits are as unsaved as before", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
    await show();
    await press(SAVE);
    await show({ card: SECOND });
    await settle(() => answer.resolve(preset("p1", "coding")));
    expect(told).toEqual(["saved"]);
    await show({ leaving: leaving() });
    expect(told).toEqual(["saved"]);
    expect(notice("unsaved")).toContain("coding copy");
    // Back on the saved row, whose edits the preset holds, a waiting click goes on.
    await show({ card: FIRST });
    expect(told).toEqual(["saved", "went on, edits saved"]);
  });

  it("names the row it was made on when it tells Home of the new preset", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "createPreset").mockReturnValue(answer.promise);
    await show();
    await nameNew("coding 2");
    await press("Save");
    await show({ card: SECOND });
    await settle(() => answer.resolve(preset("p9", "coding 2")));
    expect(told).toEqual(["created p9 from setup:p1"]);
  });

  it("keeps its refusal under its own row, for Home to clear or select by", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
    await show();
    await press(SAVE);
    await show({ card: SECOND });
    await settle(() => answer.resolve({ status: "refused", decision: { ...admit, outcome: "refuse", headline: "Context too large." } } as Written));
    const { rowId, refusal } = useAppStore.getState().startOutcome;
    expect([rowId, refusal?.fromStart]).toEqual(["setup:p1", false]);
    expect(told).toEqual([]);
  });

  it("shows its refusal for now as the check of the configuration it was made with, not of another row's", async () => {
    const refusal = { status: "refused", decision: { ...admit, outcome: "refuse", transient: true, headline: "Still reading the model." } } as Written;
    const answer = deferred<Written>();
    vi.spyOn(api, "updatePreset").mockResolvedValueOnce(refusal).mockReturnValue(answer.promise);
    await show();
    await press(SAVE);
    expect(container.textContent).toContain("Still reading the model.");
    expect(disabled("Checking…")).toBe(true);
    // A newer answer ends it.
    const newer: CheckQueue = { ...queue, answer: (id) => { const a = queue.answer(id); return a && { ...a, checkedAt: 2 }; } };
    await show({ queue: newer });
    expect(disabled("Start server")).toBe(false);
    await press(SAVE);
    await show({ card: rowCard("setup:p3", "coding 16k", { ...cfg, ctx_size: 16384 }) });
    await settle(() => answer.resolve(refusal));
    expect(notice("late")).toBe('coding: "coding" was not saved: Still reading the model.');
    expect(disabled("Start server")).toBe(false);
  });

  it("keeps its failure for its own row", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
    await show();
    await press(SAVE);
    await show({ card: SECOND });
    await settle(() => answer.reject(new Error("disk full")));
    await show({ card: FIRST });
    expect(notice("error")).toBe("disk full");
    expect(told).toEqual([]);
  });
});

it("writes the fields as they were at the click, and asks about an edit made in the same moment", async () => {
  const answer = deferred<Written>();
  const update = vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
  await show();
  await settle(() => { button(SAVE).click(); typeInto("#ctx_size", "2048"); });
  expect(update.mock.calls.map((call) => call[5]?.ctx_size)).toEqual([8192]);
  await settle(() => answer.resolve(preset("p1", "coding")));
  await show({ leaving: leaving() });
  expect(told).toEqual(["saved"]);
  expect(notice("unsaved")).not.toBeNull();
});

describe("one save at a time", () => {
  const second = { save: () => button(SAVE).click(), default: () => button(DEFAULT).click() };
  for (const [first, label] of [["save", SAVE], ["default", DEFAULT]] as const) for (const then of ["save", "default"] as const) {
    it(`sends only the first of two clicks in one moment: ${first}, then ${then}; the next click after it is sent`, async () => {
      const written = deferred<Written>();
      const set = deferred<DefaultSet>();
      const update = vi.spyOn(api, "updatePreset").mockReturnValue(written.promise);
      const setDefault = vi.spyOn(api, "setDefaultPreset").mockReturnValue(set.promise);
      const sent = () => [update.mock.calls.length, setDefault.mock.calls.length];
      await show();
      await settle(() => { button(label).click(); second[then](); });
      expect(sent()).toEqual(first === "save" ? [1, 0] : [0, 1]);
      // Both, and the fields, wait until it has ended.
      const waiting = () => [disabled(SAVE), disabled(DEFAULT), container.querySelector<HTMLInputElement>("#top-card-host")?.disabled];
      expect(waiting()).toEqual([true, true, true]);
      await settle(() => { written.resolve(preset("p1", "coding")); set.resolve({ rebound: true, note: null }); });
      expect(waiting()).toEqual([false, false, false]);
      await press(then === "save" ? SAVE : DEFAULT);
      expect(sent()[then === "save" ? 0 : 1]).toBe(first === then ? 2 : 1);
    });
  }

  it("sends a confirmed save once when Confirm save is clicked twice in one moment", async () => {
    const answer = deferred<Written>();
    const update = vi.spyOn(api, "updatePreset").mockResolvedValueOnce(asks).mockReturnValue(answer.promise);
    await show({ card: rowCard("setup:p1", "coding", open) });
    await press(SAVE);
    await settle(() => { button("Confirm save", "bind").click(); button("Confirm save", "bind").click(); });
    expect(update.mock.calls.map((call) => call[6])).toEqual([false, true]);
    await settle(() => answer.resolve(preset("p1", "coding", open)));
    expect(told).toEqual(["saved"]);
  });

  it("keeps the question on the panel, its buttons busy, until the confirmed save has ended", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "updatePreset").mockResolvedValueOnce(asks).mockReturnValue(answer.promise);
    await show({ card: rowCard("setup:p1", "coding", open) });
    await press(SAVE);
    const asked = () => [notice("bind") !== null, disabled("Confirm save"), disabled("Cancel")];
    expect(asked()).toEqual([true, false, false]);
    await press("Confirm save", "bind");
    expect(asked()).toEqual([true, true, true]);
    await settle(() => answer.resolve(preset("p1", "coding", open)));
    expect(asked()).toEqual([false, undefined, undefined]);
    expect(told).toEqual(["saved"]);
  });

  for (const [label, name] of [[SAVE, "Save"], [DEFAULT, "Set as auto-start default"]] as const) for (const [what, patch] of [["starts to change the folders", { pathsBusy: true }], ["has changed the folders", { pathsRevision: 7 }]] as const) {
    if (label === SAVE && "pathsRevision" in patch) continue;
    it(`${name} sends nothing when another part of ion ${what} in the moment of the click`, async () => {
      const update = vi.spyOn(api, "updatePreset");
      const setDefault = vi.spyOn(api, "setDefaultPreset");
      await show();
      await settle(() => { const pressed = button(label); useAppStore.setState(patch); pressed.click(); });
      expect(update).not.toHaveBeenCalled();
      expect(setDefault).not.toHaveBeenCalled();
      expect(notice("error")).toBeNull();
    });
  }
});

it("does not ask for network access after the folders have changed meanwhile, and says that nothing was saved", async () => {
  const answer = deferred<Written>();
  vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
  await show({ card: rowCard("setup:p1", "coding", open) });
  await press(SAVE);
  await settle(() => useAppStore.setState((s) => ({ pathsRevision: s.pathsRevision + 1 })));
  await settle(() => answer.resolve(asks));
  expect(notice("bind")).toBeNull();
  expect(notice("not-saved")).toContain('saving "coding" with network access');
});

it("stops saying that nothing was saved once a server is started or stopped", async () => {
  const answer = deferred<Written>();
  vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
  await show({ card: rowCard("setup:p1", "coding", open) });
  await press(SAVE);
  await show({ card: SECOND });
  await settle(() => answer.resolve(asks));
  expect(notice("not-saved")).not.toBeNull();
  await settle(() => useAppStore.setState({ serverBusy: true }));
  await settle(() => useAppStore.setState({ serverBusy: false }));
  expect(notice("not-saved")).toBeNull();
});

describe("what Home is told", () => {
  it("hears of the save, then of the click that goes on with it, once", async () => {
    vi.spyOn(api, "updatePreset").mockResolvedValue(preset("p1", "coding"));
    await show();
    await press(SAVE);
    await show({ leaving: leaving() });
    expect(told).toEqual(["saved", "went on, edits saved"]);
    // Another click waits before the presets are read again: it is asked about.
    await show({ leaving: leaving() });
    expect(told).toEqual(["saved", "went on, edits saved"]);
  });

  it("hears of a save through what it gave the panel at the click, whatever it gives while the save runs", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "createPreset").mockReturnValue(answer.promise);
    await show({ card: MODEL, leaving: leaving() });
    await press("Save as preset…", "unsaved");
    await settle(() => typeInto('[data-notice-actions="unsaved"] input[aria-label="Preset name"]', "a 8k"));
    await press("Save", "unsaved");
    const late = { onProceed: () => { told.push("late"); }, onCancel() {}, onEditsSaved: () => { told.push("late"); } };
    await show({ leaving: late, onSaved: () => told.push("late"), onCreated: () => told.push("late") });
    await settle(() => answer.resolve(preset("p9", "a 8k")));
    expect(told).toEqual(["saved", "went on"]);
  });

  it("hears of a new preset through what it gave the panel at the click", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "createPreset").mockReturnValue(answer.promise);
    await show();
    await nameNew("coding 2");
    await press("Save");
    await show({ onSaved: () => told.push("late"), onCreated: () => told.push("late") });
    await settle(() => answer.resolve(preset("p9", "coding 2")));
    expect(told).toEqual(["created p9 from setup:p1"]);
  });

  it("goes on before the panel is drawn with the question", async () => {
    vi.spyOn(api, "updatePreset").mockResolvedValue(preset("p1", "coding"));
    await show();
    await press(SAVE);
    // The panel subscribes to a queue it is given only once it has been drawn.
    await show({ leaving: leaving(), queue: { ...queue, subscribe: () => { told.push("drawn"); return () => {}; } } });
    expect(told).toEqual(["saved", "went on, edits saved", "drawn"]);
  });

  it("asks about the edits again once the presets have been read", async () => {
    vi.spyOn(api, "updatePreset").mockResolvedValue(preset("p1", "coding"));
    await show();
    await press(SAVE);
    await settle(() => useAppStore.setState((s) => ({ presets: [...s.presets] })));
    await show({ leaving: leaving() });
    expect(told).toEqual(["saved"]);
    expect(notice("unsaved")).not.toBeNull();
  });

  it("hears of the unsaved changes' own save first, then the click goes on", async () => {
    vi.spyOn(api, "updatePreset").mockResolvedValue(preset("p1", "coding"));
    await show({ leaving: leaving() });
    await press("Save", "unsaved");
    expect(told).toEqual(["saved", "went on"]);
  });

  it("hears only that the presets changed when a new preset was made for a click that waited", async () => {
    vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "a 8k"));
    await show({ card: MODEL, leaving: leaving() });
    await press("Save as preset…", "unsaved");
    await settle(() => typeInto('[data-notice-actions="unsaved"] input[aria-label="Preset name"]', "a 8k"));
    await press("Save", "unsaved");
    expect(told).toEqual(["saved", "went on"]);
  });

  it("hears that the click goes on when its new preset was saved only after the network access question", async () => {
    const create = vi.spyOn(api, "createPreset").mockResolvedValueOnce(asks).mockResolvedValue(preset("p9", "a 8k", open));
    await show({ card: rowCard("model:/m/a.gguf", null, open), leaving: leaving() });
    await press("Save as preset…", "unsaved");
    await settle(() => typeInto('[data-notice-actions="unsaved"] input[aria-label="Preset name"]', "a 8k"));
    await press("Save", "unsaved");
    expect(told).toEqual([]);
    await press("Confirm save", "bind");
    expect(create.mock.calls.map((call) => call[5])).toEqual([false, true]);
    expect(told).toEqual(["saved", "went on"]);
  });

  it("hears only that the presets changed when a new preset was made as the auto-start default", async () => {
    vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "a · auto-start"));
    const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
    await show({ card: MODEL });
    await press(DEFAULT);
    expect(setDefault.mock.calls).toEqual([["p9"]]);
    expect(told).toEqual(["saved"]);
  });

  it("hears that the presets changed when a new preset was made but not set as the default", async () => {
    vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "a · auto-start"));
    vi.spyOn(api, "setDefaultPreset").mockRejectedValue({});
    await show({ card: MODEL });
    await press(DEFAULT);
    expect(notice("error")).toBe("Could not set the auto-start default. Try again.");
    expect(notice("default-saved")).toBeNull();
    expect(told).toEqual(["saved"]);
    // The save itself counts for no click: the edits are asked about.
    await show({ leaving: leaving() });
    expect(told).toEqual(["saved"]);
  });

  it("hears that the presets changed when it takes no new preset", async () => {
    vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "coding 2"));
    await show({ onCreated: undefined });
    await nameNew("coding 2");
    await press("Save");
    expect(told).toEqual(["saved"]);
  });
});

it("says that a save failed without a reason, tells Home nothing, and saves again", async () => {
  const update = vi.spyOn(api, "updatePreset").mockRejectedValueOnce({}).mockResolvedValue(preset("p1", "coding"));
  await show();
  await press(SAVE);
  expect(notice("error")).toBe("ion could not save this preset.");
  expect(told).toEqual([]);
  await press(SAVE);
  expect(update).toHaveBeenCalledTimes(2);
  expect(notice("error")).toBeNull();
  expect(told).toEqual(["saved"]);
});

it("says that a preset could not be set as the default, tells Home nothing, and sets it again", async () => {
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockRejectedValueOnce({}).mockResolvedValue({ rebound: true, note: null });
  await show();
  await press(DEFAULT);
  expect(notice("error")).toBe("Could not set the auto-start default. Try again.");
  expect(notice("default-saved")).toBeNull();
  expect(told).toEqual([]);
  await press(DEFAULT);
  expect(setDefault.mock.calls).toEqual([["p1"], ["p1"]]);
  expect(notice("error")).toBeNull();
  expect(told).toEqual(["saved"]);
});

describe("the note of a new auto-start default", () => {
  const note = "Bind the sign-in task again in Settings.";
  let setDefault: MockInstance<typeof api.setDefaultPreset>;
  beforeEach(() => { setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: false, note }); });

  it("ends when the row changes, and does not come back", async () => {
    await show();
    await press(DEFAULT);
    expect(notice("default-saved")).toContain(note);
    await show({ card: SECOND });
    expect(notice("default-saved")).toBeNull();
    await show({ card: FIRST });
    expect(notice("default-saved")).toBeNull();
  });

  it("ends when the row changes on a model row too, whose preset was made and set", async () => {
    vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "a · auto-start"));
    await show({ card: MODEL });
    await press(DEFAULT);
    expect(notice("default-saved")).toContain(note);
    await show({ card: SECOND });
    expect(notice("default-saved")).toBeNull();
  });

  for (const card of [FIRST, MODEL]) {
    it(`ends with the next press on a ${card === FIRST ? "preset" : "model"} row, as does an error, before that is sent`, async () => {
      const written = vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "a · auto-start"));
      await show({ card });
      await press(DEFAULT);
      expect(notice("default-saved")).not.toBeNull();
      await settle(() => useAppStore.setState({ startOutcome: { ...useAppStore.getState().startOutcome, rowId: card.kind === "config" ? card.rowId : null, error: "An error from before." } }));
      expect(notice("error")).toBe("An error from before.");
      const never = new Promise<never>(() => {});
      if (card === FIRST) setDefault.mockReturnValue(never); else written.mockReturnValue(never);
      await press(DEFAULT);
      expect(notice("default-saved")).toBeNull();
      expect(notice("error")).toBeNull();
    });
  }

  it("stays while another save is made, and does not follow that save's click to its row", async () => {
    vi.spyOn(api, "updatePreset").mockResolvedValue(preset("p1", "coding"));
    await show();
    await press(DEFAULT);
    await press(SAVE);
    expect(notice("default-saved")).toContain(note);
    await show({ leaving: leaving() });
    expect(told).toEqual(["saved", "saved", "went on, edits saved"]);
    await show({ card: SECOND, leaving: null });
    expect(notice("default-saved")).toBeNull();
  });

  it("shows on a row whose menu asked for it, chosen in the same moment", async () => {
    await show({ setDefault: null });
    await press(DEFAULT);
    expect(notice("default-saved")).toContain(note);
    setDefault.mockResolvedValue({ rebound: true, note: "The second row's note." });
    await show({ card: SECOND, setDefault: { rowId: "setup:p2", n: 1 } });
    expect(setDefault.mock.calls).toEqual([["p1"], ["p2"]]);
    expect(notice("default-saved")).toContain("The second row's note.");
  });
});

describe("a row menu's Set as auto-start default", () => {
  it("is over when a save is under way: it is not done later", async () => {
    const answer = deferred<Written>();
    vi.spyOn(api, "updatePreset").mockReturnValue(answer.promise);
    const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
    await show();
    await press(SAVE);
    await show({ card: SECOND, setDefault: { rowId: "setup:p2", n: 1 } });
    await settle(() => answer.resolve(preset("p1", "coding")));
    await show();
    expect(setDefault).not.toHaveBeenCalled();
    await show({ setDefault: { rowId: "setup:p2", n: 2 } });
    expect(setDefault.mock.calls).toEqual([["p2"]]);
  });

  it("is over, too, when a preset just made is still being set as the default", async () => {
    const set = deferred<DefaultSet>();
    vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "a · auto-start"));
    const setDefault = vi.spyOn(api, "setDefaultPreset").mockReturnValueOnce(set.promise).mockResolvedValue({ rebound: true, note: null });
    await show({ card: MODEL });
    await press(DEFAULT);
    expect(setDefault.mock.calls).toEqual([["p9"]]);
    await show({ card: SECOND, setDefault: { rowId: "setup:p2", n: 1 } });
    expect(setDefault.mock.calls).toEqual([["p9"]]);
    expect(notice("error")).toBe("coding copy was not set as the auto-start default: ion was still saving. Choose it again.");
    await settle(() => set.resolve({ rebound: true, note: null }));
    expect(setDefault.mock.calls).toEqual([["p9"]]);
    await show({ setDefault: { rowId: "setup:p2", n: 2 } });
    expect(setDefault.mock.calls).toEqual([["p9"], ["p2"]]);
  });

  it("writes the model row it names, whose own auto-start preset it reuses", async () => {
    useAppStore.setState({ presets: [preset("p5", "a · auto-start", { ...cfg, ctx_size: 1024 })] });
    const update = vi.spyOn(api, "updatePreset").mockResolvedValue(preset("p5", "a · auto-start"));
    const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
    await show();
    await show({ card: MODEL, setDefault: { rowId: "model:/m/a.gguf", n: 1 } });
    expect(update.mock.calls.map((call) => [call[0], call[1], call[5]?.ctx_size])).toEqual([["p5", "a · auto-start", 8192]]);
    expect(setDefault.mock.calls).toEqual([["p5"]]);
  });

  for (const [what, patch] of [["is the default already", { defaultPresetId: "p2" }], ["is no longer there", { presets: [preset("p1", "coding")] }]] as [string, Partial<ReturnType<typeof useAppStore.getState>>][]) {
    it(`does nothing when the preset ${what}`, async () => {
      const setDefault = vi.spyOn(api, "setDefaultPreset");
      await show();
      await settle(() => useAppStore.setState(patch));
      await show({ card: SECOND, setDefault: { rowId: "setup:p2", n: 1 } });
      expect(setDefault).not.toHaveBeenCalled();
      expect(notice("error")).toBeNull();
    });
  }

  it("does nothing on a model whose own auto-start preset is the default already", async () => {
    useAppStore.setState({ presets: [preset("p5", "a · auto-start")], defaultPresetId: "p5" });
    const update = vi.spyOn(api, "updatePreset");
    const setDefault = vi.spyOn(api, "setDefaultPreset");
    await show();
    await show({ card: MODEL, setDefault: { rowId: "model:/m/a.gguf", n: 1 } });
    expect(update).not.toHaveBeenCalled();
    expect(setDefault).not.toHaveBeenCalled();
  });
});
