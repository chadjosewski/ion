// @vitest-environment jsdom
// Answers that come once the server panel shows another row. An answer belongs to the row it was asked
// on: on another row, also one with the very same configuration, it asks nothing, changes nothing and
// takes nothing away, and what did not happen is said there under the name of its own row, which shows
// it as it would have once it is chosen again.
import { act, StrictMode, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type Decision, type DecisionAction, type LaunchCheck, type Preset, type ServerConfig, type ServerState, type Settings } from "./api/tauri";
import { LAST_START_REFUSED, TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import type { TopCard } from "./lib/homeModel";
import { CHECK_DELAY_MS } from "./lib/launchCheck";
import { Home } from "./pages/Home";
import { NO_START_OUTCOME, useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 8192, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const open: ServerConfig = { ...cfg, host: "0.0.0.0" };
/** What ran before: another model on another port. */
const before: ServerConfig = { ...cfg, model_path: "/m/b.gguf", port: 9000 };
const rowCard = (rowId: string, setupName: string | null, config: ServerConfig = cfg): TopCard => ({ kind: "config", rowId, config, label: "Selected", setupName });
const FIRST = rowCard("setup:p1", "coding");
// Another preset with the very same configuration, so only the row tells the two apart.
const SECOND = rowCard("setup:p2", "coding copy");
const OPEN = rowCard("setup:p1", "coding", open);
const OPEN_TWIN = rowCard("setup:p2", "coding copy", open);
const running = (config: ServerConfig = cfg, rowId = "setup:p1", setupName = "coding"): TopCard => ({ kind: "running", owner: "external", rowId, config, setupName });
/** A server ion does not manage, which no row matches. */
const OUTSIDE: TopCard = { kind: "running", owner: "external", rowId: null };
const own: ServerState = { id: 3, phase: "ready", pid: 42, stop_error: null, config: before };
const preset = (id: string, name: string): Preset => ({ id, name, model_path: cfg.model_path, host: cfg.host, port: cfg.port, ctx_size: 8192, created_at: 1 });
const apply: DecisionAction = { label: "Use 4,096 tokens", patch: [{ field: "ctx_size", value: 4096 }, { field: "settings/ctx_size", value: 4096 }] };
const settingsOnly: DecisionAction = { label: "Only in Settings", patch: [{ field: "settings/ctx_size", value: 4096 }] };
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const tight = { ...admit, outcome: "refuse", headline: "Needs less.", actions: [apply, settingsOnly] } as unknown as LaunchCheck;
const tooLarge: Decision = { ...admit, outcome: "refuse", headline: "Not enough memory." };
const reading: Decision = { ...tooLarge, transient: true, headline: "Still reading the model." };
type Answer = Awaited<ReturnType<typeof api.startServer>>;
type Written = Awaited<ReturnType<typeof api.updatePreset>>;
type DefaultSet = Awaited<ReturnType<typeof api.setDefaultPreset>>;
const started = { status: "started", server_id: 4 } as Answer;
const asks = { status: "confirm_nonloopback" } as Answer & Written;
const refused = (decision: Decision) => ({ status: "refused", decision }) as Answer & Written;
const settings = { default_host: "127.0.0.1", default_port: 8080, ctx_size: 8192, revision: "r0", extensions: {} } as unknown as Settings;
const settingsConflict = { error: { code: "conflict", retryable: true, message: "Settings changed elsewhere.", details: {
  kind: "settings_conflict", revision: "r1", current: { ctx_size: 9000, revision: "r1" }, base_known: true,
  conflicts: [{ field: "ctx_size", base: 8192, theirs: 9000, yours: 4096 }],
} } };

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
type CardProps = Parameters<typeof TopCardContainer>[0];
let shown: CardProps;
/** What the panel told Home, in order. */
let told: string[];
let start: MockInstance<typeof api.startServer>;
let update: MockInstance<typeof api.updatePreset>;
let setDefault: MockInstance<typeof api.setDefaultPreset>;
let updateSettings: MockInstance<typeof api.updateSettings>;

const queueOf = (check: LaunchCheck = admit): CheckQueue => ({
  setConfigs() {}, setRevision() {}, stop() {}, subscribe: () => () => {}, hold() {}, idle: async () => {}, recheck() {},
  revision: () => "r1", pending: () => false,
  answer: (id) => (id === "top" ? { check, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
});

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, presets: [preset("p1", "coding"), preset("p2", "coding copy")], defaultPresetId: null });
  told = [];
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "stopServer").mockResolvedValue(undefined);
  vi.spyOn(api, "stopSignInServer").mockResolvedValue(undefined);
  vi.spyOn(api, "getSettings").mockResolvedValue(settings);
  start = vi.spyOn(api, "startServer").mockResolvedValue(started);
  update = vi.spyOn(api, "updatePreset").mockResolvedValue(preset("p1", "coding"));
  setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
  updateSettings = vi.spyOn(api, "updateSettings").mockImplementation(async (value) => value);
  shown = {
    card: FIRST, saved: { ...cfg, ctx_size: 4096 }, queue: queueOf(), groups: [], signIn: null, signInConfig: null, tab: "basics",
    onConfigChange: (config) => told.push(`context ${config.ctx_size}`), onSaved: () => told.push("saved"),
    onClearSelection: () => told.push("cleared"), onServersChanged() {},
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

const store = () => useAppStore.getState();
const set = (state: Partial<ReturnType<typeof useAppStore.getState>>) => useAppStore.setState(state);
const wait = (ms: number) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
/** Renders the panel; again with other props is Home passing them. */
async function show(props: Partial<CardProps> = {}) {
  shown = { ...shown, ...props };
  await act(async () => root.render(<TopCardContainer {...shown} />));
  await wait(0);
}
const settle = async (run: () => void) => { await act(async () => run()); await wait(0); };
const named = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
async function press(label: string) {
  const button = named(label);
  if (!button || button.disabled) throw new Error(`${label} is ${button ? "disabled" : "not shown"}`);
  await settle(() => button.click());
}
/** Home choosing another row, which ends what the last start left there (`outcomeAfterSelect`). */
async function choose(card: TopCard) {
  const { error, refusal, previous, rowId } = store().startOutcome;
  if ((error !== null || refusal !== null || previous !== null) && rowId !== (card.kind === "config" ? card.rowId : card.kind)) await settle(() => store().patchStartOutcome(NO_START_OUTCOME));
  await show({ card });
}
const notice = (id: string) => container.querySelector(`[data-notice="${id}"]`)?.textContent ?? null;
/** Every notice the panel holds: the one on its line, and those Fit check lists. */
async function notices(): Promise<string> {
  const { tab } = shown;
  const texts = [...container.querySelectorAll("[data-notice]")].map((n) => n.textContent);
  await show({ tab: "fit" });
  const values = [...container.querySelectorAll<HTMLOptionElement>('select[aria-label="Notice shown"] option')].map((o) => o.value);
  for (const value of values) {
    const picker = container.querySelector<HTMLSelectElement>('select[aria-label="Notice shown"]')!;
    await settle(() => { picker.value = value; picker.dispatchEvent(new Event("change", { bubbles: true })); });
    texts.push(container.querySelector("[data-notice-detail]")?.textContent ?? "");
  }
  await show({ tab });
  return texts.join("\n");
}

const START = "Start server";
const PREVIOUS = "Start the previous configuration";
const SAVE = 'Save to "coding"';
const DEFAULT = "Set as auto-start default";
/** The call that `label` makes on `card`, answered once `other` is shown. */
async function late<T>(mock: MockInstance, label: string, other: TopCard, answer: (at: ReturnType<typeof deferred<T>>) => void, card: TopCard = FIRST) {
  const at = deferred<T>();
  mock.mockReturnValueOnce(at.promise);
  await show({ card });
  await press(label);
  await choose(other);
  await settle(() => answer(at));
}
const offer = (config = before) => settle(() => store().patchStartOutcome({ ...NO_START_OUTCOME, rowId: "setup:p1", previous: { config, presetId: "p7", decision: null } }));

const NOT_STARTED = "Not started: starting coding with network access (0.0.0.0:8080) needs your confirmation. Select coding and start it again.";

describe("the network access question", () => {
  it("of a Start is not asked on another row with the same configuration, which says that nothing was started", async () => {
    await late<Answer>(start, START, OPEN_TWIN, (at) => at.resolve(asks), OPEN);
    expect(notice("bind")).toBeNull();
    expect(notice("not-started")).toBe(NOT_STARTED);
    expect(named("Confirm start")).toBeUndefined();
    // The row it was asked on says so too, where the next Start asks.
    await choose(OPEN);
    expect(notice("bind")).toBeNull();
    expect(notice("not-started")).toBe(NOT_STARTED);
    start.mockResolvedValueOnce(asks);
    await press(START);
    expect(notice("not-started")).toBeNull();
    await press("Confirm start");
    expect(start.mock.calls.map((call) => [call[1], call[2]])).toEqual([[undefined, "p1"], [undefined, "p1"], [true, "p1"]]);
  });

  for (const [what, label, mock] of [["Start", START, () => start], ["save", SAVE, () => update]] as [string, string, () => MockInstance][]) {
    it(`of a ${what} goes when a row with the same configuration is chosen, and does not come back`, async () => {
      mock().mockResolvedValueOnce(asks);
      await show({ card: OPEN });
      await press(label);
      expect(notice("bind")).toContain("0.0.0.0:8080");
      await choose(OPEN_TWIN);
      expect(notice("bind")).toBeNull();
      await choose(OPEN);
      expect(notice("bind")).toBeNull();
      expect(mock()).toHaveBeenCalledTimes(1);
    });
  }

  it("is not even drawn once on another row with the same configuration", async () => {
    const drawn: boolean[] = [];
    // Runs as the panel is drawn, before anything the panel does after that.
    const Probe = ({ card }: { card: TopCard }) => { useLayoutEffect(() => { drawn.push(named("Confirm start") !== undefined); }, [card]); return null; };
    const both = (card: TopCard) => act(async () => root.render(<><TopCardContainer {...shown} card={card} /><Probe card={card} /></>));
    await both(OPEN);
    await wait(0);
    start.mockResolvedValueOnce(asks);
    await press(START);
    expect(named("Confirm start")).toBeDefined();
    drawn.length = 0;
    await both(OPEN_TWIN);
    expect(drawn).toEqual([false]);
  });

  it("of a Start goes once the card is the running server's, where it could not be confirmed, and does not come back", async () => {
    start.mockResolvedValueOnce(asks);
    await show({ card: OPEN });
    await press(START);
    expect(notice("bind")).not.toBeNull();
    await show({ card: running(open) });
    expect(notice("bind")).toBeNull();
    await show({ card: OPEN });
    expect(notice("bind")).toBeNull();
  });

  for (const card of [running(open), OUTSIDE]) {
    it(`of a Start is not asked on the running server's card, ${card === OUTSIDE ? "of another server" : "also of the same row"}, which says that nothing was started`, async () => {
      await late<Answer>(start, START, card, (at) => at.resolve(asks), OPEN);
      expect(notice("bind")).toBeNull();
      expect(notice("not-started")).toBe(NOT_STARTED);
    });
  }

  it("of a save is still asked, and answered, once its row is the running server's", async () => {
    await late<Written>(update, SAVE, running(open), (at) => at.resolve(asks), OPEN);
    expect(notice("bind")).toContain("0.0.0.0:8080");
    await press("Confirm save");
    expect(update.mock.calls.map((call) => [call[0], call[6]])).toEqual([["p1", false], ["p1", true]]);
  });

  it("another row asks meanwhile stays when the start is refused or made", async () => {
    for (const answer of [started, refused(tooLarge)]) {
      const at = deferred<Answer>();
      start.mockReturnValueOnce(at.promise);
      // The row's menu can ask during a start: it saves the model's own auto-start preset.
      vi.spyOn(api, "createPreset").mockResolvedValue(asks);
      await show({ card: FIRST });
      await press(START);
      const n = (shown.setDefault?.n ?? 0) + 1;
      await show({ card: rowCard("model:/m/b.gguf", null, { ...before, host: "0.0.0.0" }), setDefault: { rowId: "model:/m/b.gguf", n } });
      expect(notice("bind")).toContain("0.0.0.0:9000");
      await settle(() => at.resolve(answer));
      expect(notice("bind")).toContain("0.0.0.0:9000");
      await press("Cancel");
    }
  });
});

describe("a refusal", () => {
  it("of a Start shows on its own row only; a row with the same configuration can start, and says what was not", async () => {
    await late<Answer>(start, START, SECOND, (at) => at.resolve(refused(tooLarge)));
    expect(notice("late")).toBe("coding: The server was not started: Not enough memory.");
    expect(named(START)?.disabled).toBe(false);
    await show({ tab: "fit" });
    expect(container.textContent).not.toContain(LAST_START_REFUSED);
    await choose(FIRST);
    expect(notice("late")).toBeNull();
    expect(container.textContent).toContain(LAST_START_REFUSED);
    expect(named(START)?.disabled).toBe(true);
  });

  it("of a Start without a headline still says who refused it", async () => {
    await late<Answer>(start, START, SECOND, (at) => at.resolve(refused({ ...tooLarge, headline: "" })));
    expect(notice("late")).toBe("coding: The server was not started: a launch policy refused it.");
  });

  it("of a Start for now is no check of another row, and its own row says it as an error", async () => {
    await late<Answer>(start, START, SECOND, (at) => at.resolve(refused(reading)));
    expect(named(START)?.disabled).toBe(false);
    expect(notice("late")).toBe("coding: The server was not started: Still reading the model.");
    await choose(FIRST);
    expect(notice("late")).toBeNull();
    expect(notice("error")).toBe("The server was not started: Still reading the model.");
  });

  it("of a save shows on its own row only, and is said on a row with the same configuration", async () => {
    await late<Written>(update, SAVE, SECOND, (at) => at.resolve(refused(tooLarge)));
    expect(notice("save-refused")).toBeNull();
    expect(notice("late")).toBe('coding: "coding" was not saved: Not enough memory.');
    await choose(FIRST);
    expect(notice("late")).toBeNull();
    expect(notice("save-refused")).toBe("Not saved: Not enough memory.");
  });

  it("of a save for now is no check of another row, and its own row says it as an error", async () => {
    await late<Written>(update, SAVE, SECOND, (at) => at.resolve(refused(reading)));
    expect(named(START)?.disabled).toBe(false);
    expect(notice("late")).toBe('coding: "coding" was not saved: Still reading the model.');
    await choose(FIRST);
    expect(notice("error")).toBe('"coding" was not saved: Still reading the model.');
  });

  it("of a save shows as ever when its row has become the running server's", async () => {
    await late<Written>(update, SAVE, running(), (at) => at.resolve(refused(tooLarge)));
    expect(notice("save-refused")).toBe("Not saved: Not enough memory.");
    expect(await notices()).not.toContain("coding:");
  });

  it("kept for its row does not turn into the refusal of the row shown when that has an error of its own", async () => {
    await late<Answer>(start, START, SECOND, (at) => at.resolve(refused(tooLarge)));
    setDefault.mockRejectedValueOnce("the presets file is locked");
    await press(DEFAULT);
    expect(notice("error")).toContain("the presets file is locked");
    expect(named(START)?.disabled).toBe(false);
    await show({ tab: "fit" });
    expect(container.textContent).not.toContain(LAST_START_REFUSED);
  });
});

describe("a failure", () => {
  const THIRD = rowCard("model:/m/b.gguf", null, before);
  it("of a save is said on the row shown, under its row's name, until its own row has shown it as its error", async () => {
    await late<Written>(update, SAVE, SECOND, (at) => at.reject("disk full"));
    expect([notice("error"), notice("late")]).toEqual([null, "coding: disk full"]);
    await choose(FIRST);
    expect([notice("error"), notice("late")]).toEqual(["disk full", null]);
    await choose(SECOND);
    expect(await notices()).not.toContain("disk full");
  });

  const kinds: [string, (at: ReturnType<typeof deferred<Written>>) => void, string][] = [
    ["a failure", (at) => at.reject("disk full"), "coding: disk full"],
    ["a refusal", (at) => at.resolve(refused(tooLarge)), 'coding: "coding" was not saved: Not enough memory.'],
  ];
  for (const [kind, answer, text] of kinds) {
    it(`of a save, ${kind}, is said on its own row too when choosing a third row has ended its error, and ends there`, async () => {
      await late<Written>(update, SAVE, SECOND, answer);
      await choose(THIRD);
      expect(notice("late")).toBe(text);
      await choose(FIRST);
      expect(await notices()).toBe(text);
      await choose(SECOND);
      expect(await notices()).toBe("");
    });
  }

  it("shown as its own row's refusal is not said again there once an edit has ended that", async () => {
    await late<Written>(update, SAVE, SECOND, (at) => at.resolve(refused(tooLarge)));
    await choose(FIRST);
    expect(notice("save-refused")).toBe("Not saved: Not enough memory.");
    await settle(() => store().patchStartOutcome({ refusal: null }));
    expect(await notices()).toBe("");
  });

  it("is said on its own row when that no longer holds the configuration that was refused", async () => {
    const edited = rowCard("setup:p1", "coding", { ...cfg, ctx_size: 2048 });
    await late<Written>(update, SAVE, SECOND, (at) => at.resolve(refused(tooLarge)), edited);
    await choose(FIRST);
    expect(notice("save-refused")).toBeNull();
    expect(notice("late")).toBe('coding: "coding" was not saved: Not enough memory.');
  });

  it("shows once on its own row, as its error", async () => {
    await late<Written>(update, SAVE, SECOND, (at) => at.reject("disk full"));
    await choose(FIRST);
    expect(await notices()).toMatch(/^disk full$/);
  });

  it("names a model row by its file", async () => {
    vi.spyOn(api, "createPreset").mockRejectedValue("disk full");
    const at = deferred<Written>();
    vi.mocked(api.createPreset).mockReturnValueOnce(at.promise as ReturnType<typeof api.createPreset>);
    await show({ card: rowCard("model:/m/a.gguf", null) });
    await press(DEFAULT);
    await choose(SECOND);
    await settle(() => at.reject("disk full"));
    expect(notice("late")).toBe("a.gguf: disk full");
  });

  it("of a Start is said on the running server's card, which its row has become", async () => {
    await late<Answer>(start, START, running(), (at) => at.reject("the engine did not start"));
    expect(notice("late")).toBe("coding: the engine did not start");
    await show({ card: FIRST });
    expect([notice("error"), notice("late")]).toEqual(["the engine did not start", null]);
  });

  it("leaves an error of the row shown, and its own row still says it", async () => {
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    setDefault.mockRejectedValueOnce("the presets file is locked");
    await show();
    await press(START);
    await choose(SECOND);
    await press(DEFAULT);
    await settle(() => at.reject("the engine did not start"));
    expect(await notices()).toContain("the presets file is locked");
    expect(await notices()).toContain("coding: the engine did not start");
    // Also when the card comes back to it by itself, which ends no other row's error.
    for (const back of [() => show({ card: FIRST }), () => choose(FIRST)]) {
      await back();
      expect(notice("late")).toBe("coding: the engine did not start");
    }
  });

  it("takes the place of an error of a row that is no longer shown", async () => {
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    await show();
    await press(START);
    await settle(() => store().patchStartOutcome({ rowId: "setup:p3", error: "an old error" }));
    await show({ card: SECOND });
    await settle(() => at.reject("the engine did not start"));
    await choose(FIRST);
    expect(notice("error")).toBe("the engine did not start");
  });

  it("of a switch leaves what ran before on offer, whatever the row shown has said", async () => {
    set({ server: own });
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    setDefault.mockRejectedValueOnce("the presets file is locked");
    await show();
    await press("Switch to this");
    await choose(SECOND);
    await press(DEFAULT);
    await settle(() => at.reject("the engine did not start"));
    expect(store().startOutcome).toMatchObject({ rowId: "setup:p2", previous: { config: before } });
    expect(named(PREVIOUS)).toBeDefined();
  });

  it("of a Stop is said on another row until that server has ended", async () => {
    set({ server: own });
    const at = deferred<void>();
    vi.mocked(api.stopServer).mockReturnValueOnce(at.promise);
    await show();
    await press("Stop");
    await choose(SECOND);
    await settle(() => at.reject("no answer"));
    expect(notice("late")).toBe("coding: no answer");
    await settle(() => store().applyServerExit({ id: 3, code: 0, signal: null, message: "" }));
    expect(notice("late")).toBeNull();
  });

  it("of a Stop is not said twice when the server itself reports it", async () => {
    set({ server: own });
    const at = deferred<void>();
    vi.mocked(api.stopServer).mockReturnValueOnce(at.promise);
    await show();
    await press("Stop");
    await choose(SECOND);
    await settle(() => { set({ server: { ...own, phase: "stopping", stop_error: "not confirmed" } }); at.reject("not confirmed"); });
    expect(notice("error")).toBe("not confirmed");
    expect(await notices()).not.toContain("coding:");
  });

  it("is said no more once something is saved, started or stopped", async () => {
    for (const act of [SAVE.replace("coding", "coding copy"), START]) {
      await late<Written>(update, SAVE, SECOND, (at) => at.reject("disk full"));
      expect(notice("late")).toBe("coding: disk full");
      await press(act);
      expect(notice("late")).toBeNull();
      await settle(() => set({ server: useAppStore.getInitialState().server }));
    }
  });
});

it("says on another row that a preset was not saved, though its own row became the running server's first", async () => {
  const at = deferred<Written>();
  update.mockReturnValueOnce(at.promise);
  await show({ card: OPEN });
  await press(SAVE);
  await settle(() => set({ pathsRevision: store().pathsRevision + 1 }));
  await settle(() => at.resolve(asks));
  expect(notice("not-saved")).toContain('saving "coding" with network access');
  await show({ card: running(open) });
  await show({ card: SECOND });
  expect(notice("not-saved")).toContain('saving "coding" with network access');
});

describe("an answer on its own row, chosen again after another one had dropped the edit it is of,", () => {
  const edited = (config: ServerConfig) => rowCard("setup:p1", "coding", { ...config, ctx_size: 2048 });
  async function dropped<T>(mock: MockInstance, label: string, config: ServerConfig, value: T) {
    const at = deferred<T>();
    mock.mockReturnValueOnce(at.promise);
    await show({ card: edited(config) });
    await press(label);
    await choose(SECOND);
    await choose(config === open ? OPEN : FIRST);
    await settle(() => at.resolve(value));
  }

  it("says that a Start was not made when it needs a confirmation", async () => {
    await dropped<Answer>(start, START, open, asks);
    expect(notice("bind")).toBeNull();
    expect(notice("not-started")).toBe(NOT_STARTED);
  });

  for (const decision of [tooLarge, reading]) {
    const kind = decision.transient ? "for now" : "for good";
    it(`says a Start's refusal ${kind}, which the row can no longer show`, async () => {
      await dropped<Answer>(start, START, cfg, refused(decision));
      expect(await notices()).toBe(`The server was not started: ${decision.headline}`);
      expect(named(START)?.disabled).toBe(false);
    });

    it(`says a save's refusal ${kind}, which the row can no longer show`, async () => {
      await dropped<Written>(update, SAVE, cfg, refused(decision));
      expect(await notices()).toBe(`"coding" was not saved: ${decision.headline}`);
      expect(named(START)?.disabled).toBe(false);
    });
  }
});

it("says that a preset was not saved though the server is being stopped as its network access question comes", async () => {
  set({ server: own });
  const saved = deferred<Written>();
  const stopped = deferred<void>();
  update.mockReturnValueOnce(saved.promise);
  await show({ card: OPEN });
  await press(SAVE);
  await choose(OPEN_TWIN);
  await settle(() => set({ serverBusy: true }));
  await settle(() => saved.resolve(asks));
  expect(notice("not-saved")).toContain('saving "coding" with network access');
  await settle(() => { set({ serverBusy: false }); stopped.resolve(); });
  expect(notice("not-saved")).toContain('saving "coding" with network access');
});

describe("Start the previous configuration", () => {
  it("that is refused brings no offer back on a row whose choice had ended it", async () => {
    await offer();
    await late<Answer>(start, PREVIOUS, SECOND, (at) => at.resolve(refused(tooLarge)));
    expect(named(PREVIOUS)).toBeUndefined();
    expect(store().startOutcome.previous).toBeNull();
    expect(notice("late")).toBe("coding: The previous configuration was not started: Not enough memory.");
  });

  it("that needs a confirmation once its offer has ended says that it was not started, and asks nothing", async () => {
    for (const card of [SECOND, OUTSIDE]) {
      await offer({ ...before, host: "0.0.0.0" });
      await late<Answer>(start, PREVIOUS, card, (at) => at.resolve(asks));
      expect(notice("bind")).toBeNull();
      expect(notice("not-started")).toBe("Not started: starting the previous configuration (b.gguf) with network access (0.0.0.0:9000) needs your confirmation. Select its row and start it there.");
    }
  });

  it("that needs a confirmation says that it was not started on its own row too, once choosing another row between has ended the offer", async () => {
    await offer({ ...before, host: "0.0.0.0" });
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    await show();
    await press(PREVIOUS);
    await choose(SECOND);
    await choose(FIRST);
    await settle(() => at.resolve(asks));
    expect(notice("bind")).toBeNull();
    expect(notice("not-started")).toContain("Not started: starting the previous configuration (b.gguf) with network access (0.0.0.0:9000)");
    expect(start).toHaveBeenCalledTimes(1);
  });

  it("that is refused is on offer again on its own row, chosen again before the answer", async () => {
    await offer();
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    await show();
    await press(PREVIOUS);
    await choose(SECOND);
    await choose(FIRST);
    await settle(() => at.resolve(refused(tooLarge)));
    expect(notice("previous")).toContain("Not enough memory.");
    expect(named(PREVIOUS)?.disabled).toBe(false);
  });

  it("stays on offer with its refusal when the card became the running server's by itself", async () => {
    await offer();
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    await show();
    await press(PREVIOUS);
    await show({ card: OUTSIDE });
    await settle(() => at.resolve(refused(tooLarge)));
    await show({ card: FIRST });
    expect(notice("previous")).toContain("Not enough memory.");
  });
});

describe("a start that is made", () => {
  for (const label of [START, PREVIOUS]) {
    it(`by ${label} leaves a row chosen since, and what that row has said`, async () => {
      if (label === PREVIOUS) await offer();
      const at = deferred<Answer>();
      start.mockReturnValueOnce(at.promise);
      await show();
      await press(label);
      await choose(SECOND);
      setDefault.mockRejectedValueOnce("the presets file is locked");
      await press(DEFAULT);
      told = [];
      await settle(() => at.resolve(started));
      await settle(() => set({ server: { ...own, id: 4, phase: "starting" } }));
      expect(told).toEqual(["saved"]);
      expect(await notices()).toContain("the presets file is locked");
    });

    it(`by ${label} clears the selection on its own row and once the running server shows`, async () => {
      for (const card of [FIRST, running(), OUTSIDE]) {
        if (label === PREVIOUS) await offer();
        const at = deferred<Answer>();
        start.mockReturnValueOnce(at.promise);
        await show({ card: FIRST });
        await press(label);
        await show({ card });
        told = [];
        await settle(() => at.resolve(started));
        expect(told).toEqual(["saved", "cleared"]);
        expect(store().startOutcome.previous).toBeNull();
      }
    });
  }

  it("ends the offer it was made from when the card shows another row by itself", async () => {
    await offer();
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    await show();
    await press(PREVIOUS);
    await show({ card: SECOND });
    await settle(() => at.resolve(started));
    expect(store().startOutcome.previous).toBeNull();
  });

  it("does not keep what a row says from a server that comes later", async () => {
    await show();
    await press(START);
    await settle(() => set({ server: { ...own, id: 4, phase: "starting" } }));
    await show({ card: SECOND });
    await settle(() => store().patchStartOutcome({ ...NO_START_OUTCOME, rowId: "setup:p2", error: "an old error" }));
    await settle(() => set({ server: { ...own, id: 5, phase: "starting" } }));
    expect(store().startOutcome.error).toBeNull();
  });

  it("does not keep the words of a later start's row: a server from elsewhere still ends what the last start left", async () => {
    start.mockRejectedValueOnce("the engine did not start");
    await show();
    await press(START);
    await show({ card: SECOND });
    await settle(() => store().patchStartOutcome({ ...NO_START_OUTCOME, rowId: "setup:p2", error: "an old error" }));
    await settle(() => set({ server: { ...own, id: 4, phase: "starting" } }));
    expect(notice("error")).toBeNull();
  });
});

describe("a change of an action", () => {
  const ACTION = "Use 4,096 tokens";
  const context = async () => { await show({ tab: "basics" }); const value = container.querySelector<HTMLInputElement>("#ctx_size")!.value; await show({ tab: "fit" }); return value; };
  beforeEach(() => { shown = { ...shown, queue: queueOf(tight), tab: "fit" }; });

  it("that ends on another row with the same configuration leaves that row's form, and says what is missing", async () => {
    await late<Settings>(updateSettings, ACTION, SECOND, (at) => at.resolve(settings));
    const text = 'Settings hold the change, but this configuration does not: another row was chosen first. Choose "Use 4,096 tokens" again.';
    expect(notice("late")).toBe(`coding: ${text}`);
    expect(await context()).toBe("8192");
    await wait(CHECK_DELAY_MS + 50);
    expect(told).toEqual([]);
    await choose(FIRST);
    expect(notice("error")).toBe(text);
    expect(await context()).toBe("8192");
  });

  it("that ends on another row which holds it by itself is still missing on its own", async () => {
    await late<Settings>(updateSettings, ACTION, rowCard("setup:p2", "coding copy", { ...cfg, ctx_size: 4096 }), (at) => at.resolve(settings));
    expect(notice("late")).toContain("coding: Settings hold the change, but this configuration does not");
  });

  it("that only sets Settings leaves nothing to say", async () => {
    await late<Settings>(updateSettings, "Only in Settings", SECOND, (at) => at.resolve(settings));
    expect([notice("late"), notice("error")]).toEqual([null, null]);
  });

  for (const other of [SECOND, rowCard("setup:p3", "other", { ...cfg, ctx_size: 2048, port: 9999 }), OUTSIDE]) {
    it(`that met another change in Settings asks nothing on ${other === SECOND ? "a row with the same configuration" : other === OUTSIDE ? "the running server's card" : "another row"}, and says that nothing was changed`, async () => {
      await late<Settings>(updateSettings, ACTION, other, (at) => at.reject(settingsConflict));
      expect(named("Use mine")).toBeUndefined();
      expect(notice("late")).toBe('coding: Nothing was changed: another window or program changed Context size in Settings. Choose "Use 4,096 tokens" again.');
      await choose(FIRST);
      expect(named("Use mine")).toBeUndefined();
      expect(updateSettings).toHaveBeenCalledTimes(1);
      await wait(CHECK_DELAY_MS + 50);
      expect(told).toEqual([]);
    });
  }

  describe("of an edit that was dropped by choosing another row before its own row was chosen again", () => {
    const edited = rowCard("setup:p1", "coding", { ...cfg, ctx_size: 2048 });
    async function dropped(answer: (at: ReturnType<typeof deferred<Settings>>) => void, back: TopCard = FIRST, label = ACTION) {
      const at = deferred<Settings>();
      updateSettings.mockReturnValueOnce(at.promise);
      await show({ card: edited });
      await press(label);
      await choose(SECOND);
      await choose(back);
      await settle(() => answer(at));
    }

    it("says that only Settings hold it", async () => {
      await dropped((at) => at.resolve(settings));
      expect(notice("error")).toBe('Settings hold the change, but this configuration does not: another row was chosen first. Choose "Use 4,096 tokens" again.');
      expect(await context()).toBe("8192");
    });

    it("says nothing when it only sets Settings, or the row holds the change by itself", async () => {
      await dropped((at) => at.resolve(settings), FIRST, "Only in Settings");
      expect(await notices()).toBe("");
      await dropped((at) => at.resolve(settings), rowCard("setup:p1", "coding", { ...cfg, ctx_size: 4096 }));
      expect(await notices()).toBe("");
    });

    it("asks nothing when it met another change in Settings, and says that nothing was changed", async () => {
      await dropped((at) => at.reject(settingsConflict));
      expect(named("Use mine")).toBeUndefined();
      expect(notice("error")).toBe('Nothing was changed: another window or program changed Context size in Settings. Choose "Use 4,096 tokens" again.');
    });
  });

  it("applies on its own row, chosen again before the answer with the same configuration", async () => {
    const at = deferred<Settings>();
    updateSettings.mockReturnValueOnce(at.promise);
    await show();
    await press(ACTION);
    await choose(SECOND);
    await choose(FIRST);
    await settle(() => at.resolve(settings));
    expect(await context()).toBe("4096");
    expect(await notices()).toBe("");
  });

  it("tells Home of no edit once the panel is gone", async () => {
    const at = deferred<Settings>();
    updateSettings.mockReturnValueOnce(at.promise);
    await show();
    await press(ACTION);
    await act(async () => root.render(null));
    await settle(() => at.resolve(settings));
    await wait(CHECK_DELAY_MS + 50);
    expect(told).toEqual([]);
    expect(store().serverBusy).toBe(false);
  });

  it("still reaches Home when React has run the panel's effects twice", async () => {
    await act(async () => root.render(<StrictMode><TopCardContainer {...shown} /></StrictMode>));
    await wait(0);
    await press(ACTION);
    await wait(CHECK_DELAY_MS + 50);
    expect(told).toEqual(["context 4096"]);
  });
});

describe("a new auto-start default", () => {
  const note = "The auto-start task is running.";

  it("set for a row that was left leaves no note on another one", async () => {
    await late<DefaultSet>(setDefault, DEFAULT, SECOND, (at) => at.resolve({ rebound: true, note: null }));
    expect([notice("default-saved"), notice("late")]).toEqual([null, null]);
  });

  it("set for a row that was left says there, under that row's name, what is left to do", async () => {
    await late<DefaultSet>(setDefault, DEFAULT, SECOND, (at) => at.resolve({ rebound: true, note }));
    expect(notice("default-saved")).toBeNull();
    expect(notice("late")).toBe(`coding is the auto-start default. ${note}`);
  });

  it("made from a model row that was left leaves no note on another one either", async () => {
    vi.spyOn(api, "createPreset").mockResolvedValue(preset("p9", "a · auto-start"));
    await late<DefaultSet>(setDefault, DEFAULT, SECOND, (at) => at.resolve({ rebound: true, note }), rowCard("model:/m/a.gguf", null));
    expect(notice("default-saved")).toBeNull();
    expect(notice("late")).toBe(`a.gguf is the auto-start default. ${note}`);
  });

  it("asked for in the menu of another row than the one shown is not set for that one", async () => {
    await show({ card: FIRST });
    await show({ setDefault: { rowId: "setup:p2", n: 1 } });
    expect(setDefault).not.toHaveBeenCalled();
  });

  it("asked for in a row's menu while something is being saved is not set, and the row says so", async () => {
    const at = deferred<Written>();
    update.mockReturnValueOnce(at.promise);
    await show();
    await press(SAVE);
    await show({ card: SECOND, setDefault: { rowId: "setup:p2", n: 1 } });
    const text = "coding copy was not set as the auto-start default: ion was still saving. Choose it again.";
    expect(notice("error")).toBe(text);
    // The save's own failure does not take its place.
    await settle(() => at.reject("disk full"));
    expect(await notices()).toContain(text);
    expect(await notices()).toContain("coding: disk full");
    expect(setDefault).not.toHaveBeenCalled();
    await show({ setDefault: { rowId: "setup:p2", n: 2 } });
    expect(setDefault.mock.calls).toEqual([["p2"]]);
    expect(notice("error")).toBeNull();
  });
});

describe("in Home, a row chosen while a start is made", () => {
  const A = "setup:p1", B = "setup:p2";
  const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
  const chosen = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
  const pick = async (id: string) => { await settle(() => rowButton(id).click()); await wait(0); };
  const appears = (config: ServerState["config"] = { ...cfg, preset_id: "p1" }) => settle(() => { store().applyServerState({ id: 4, phase: "starting", pid: 1, stop_error: null, config }); });

  /** Home on row A. */
  async function opened() {
    vi.spyOn(api, "listAllModels").mockResolvedValue([{ name: "a.gguf", path: cfg.model_path, size_bytes: 1, context_length: null }]);
    vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [preset("p1", "coding"), preset("p2", "coding copy")], default_id: null, last_used: null });
    vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
    vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
    vi.spyOn(api, "signInServer").mockResolvedValue(null);
    vi.spyOn(api, "readAutostartLog").mockResolvedValue([]);
    await act(async () => root.render(<Home />));
    await wait(0);
    await wait(0);
    await pick(A);
    await vi.waitFor(async () => { await wait(0); expect(named(START)?.disabled).toBe(false); }, 5000);
  }
  /** The same with A's Start under way. */
  async function starting() {
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    await opened();
    await press(START);
    await vi.waitFor(async () => { await wait(0); expect(start).toHaveBeenCalledTimes(1); }, 5000);
    return { answered: () => settle(() => at.resolve(started)) };
  }

  for (const first of ["event", "answer"] as const) {
    it(`stays when the server's ${first} comes first`, async () => {
      const { answered } = await starting();
      await pick(B);
      if (first === "event") await appears();
      await answered();
      if (first === "answer") await appears();
      expect(chosen()).toBe(B);
      expect(named("Switch to this")).toBeDefined();
    });

    it(`gives way to the running server when it is the started one, or none, and the server's ${first} comes first`, async () => {
      const { answered } = await starting();
      await pick(B);
      await pick(A);
      // Started with an edit, so no row is the running server's: A, had it stayed, would show itself.
      const edited = { ...cfg, ctx_size: 4096, preset_id: null };
      if (first === "event") await appears(edited);
      await answered();
      if (first === "answer") await appears(edited);
      expect(chosen()).toBeNull();
      expect(named("Switch to this")).toBeUndefined();
      expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
    });
  }

  it("and another one after it still end with the failed start said on its own row", async () => {
    const at = deferred<Answer>();
    start.mockReturnValueOnce(at.promise);
    await opened();
    await press(START);
    await vi.waitFor(async () => { await wait(0); expect(start).toHaveBeenCalledTimes(1); }, 5000);
    await pick(B);
    await settle(() => at.reject("the engine did not start"));
    for (const row of [B, "model:/m/a.gguf", A]) {
      if (row !== B) await pick(row);
      expect(chosen()).toBe(row);
      expect(notice("late")).toBe("coding: the engine did not start");
    }
    await pick(B);
    expect(notice("late")).toBeNull();
  });

  it("gives way to a server that no Start here made", async () => {
    await opened();
    await pick(B);
    await appears();
    expect(chosen()).toBeNull();
  });

  it("stays during a second start too, whatever row the first one was made from", async () => {
    const { answered } = await starting();
    await pick(B);
    await appears();
    await answered();
    await vi.waitFor(async () => { await wait(0); expect(named("Switch to this")?.disabled).toBe(false); }, 5000);
    start.mockReturnValueOnce(deferred<Answer>().promise);
    await press("Switch to this");
    await pick(A);
    await settle(() => { store().applyServerState({ id: 5, phase: "starting", pid: 2, stop_error: null, config: { ...cfg, preset_id: "p2" } }); });
    expect(chosen()).toBe(A);
  });

  it("does not keep the row of the next start", async () => {
    const { answered } = await starting();
    await pick(B);
    await appears();
    await answered();
    await vi.waitFor(async () => { await wait(0); expect(named("Switch to this")?.disabled).toBe(false); }, 5000);
    start.mockReturnValueOnce(deferred<Answer>().promise);
    await press("Switch to this");
    await settle(() => { store().applyServerState({ id: 5, phase: "starting", pid: 2, stop_error: null, config: { ...cfg, preset_id: "p2" } }); });
    expect(chosen()).toBeNull();
    expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  });
});
