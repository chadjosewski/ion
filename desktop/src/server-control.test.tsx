// @vitest-environment jsdom
// The server panel's Start, Stop, switch and Start the previous configuration, on the panel alone.
// Only one of them runs at a time. Each works with the configuration, row, server and answers to Home
// of its click, whatever the panel shows by the time it ends, and a failure stays on the row it was
// made on. A start is sent as confirmed only after Confirm. The log is cleared before a launch, and an
// exit heard while a start is under way does not end its steps.
import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type Decision, type ExitEvent, type LaunchCheck, type ServerConfig, type ServerState, type SignInServer } from "./api/tauri";
import { LAST_START_REFUSED, TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import type { TopCard } from "./lib/homeModel";
import { checkKey } from "./lib/launchCheck";
import { SWITCH_RETRY_MS } from "./lib/presetLaunch";
import { TRANSIENT_GIVE_UP_MS } from "./lib/rowState";
import { NO_START_OUTCOME, useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const open: ServerConfig = { ...cfg, host: "0.0.0.0" };
const rowCard = (rowId: string, setupName: string | null, config: ServerConfig = cfg): TopCard => ({ kind: "config", rowId, config, label: "Selected", setupName });
const FIRST = rowCard("setup:p1", "coding");
// Another preset with the very same configuration, so only the row tells the two apart.
const SECOND = rowCard("setup:p2", "coding copy");
/** What the last start left once that has ended. */
const NOTHING_LEFT = { ...NO_START_OUTCOME, stopOf: null };
/** What ran before: another model on another port. */
const before: ServerConfig = { ...cfg, model_path: "/m/b.gguf", port: 9000 };
const own: ServerState = { id: 3, phase: "ready", pid: 42, stop_error: null, config: before };
const ended: ServerState = { id: 3, phase: "stopped", pid: null, stop_error: null, config: null };
const signIn: SignInServer = { endpoint: "127.0.0.1:9000", preset_id: "p7", since: "7" };
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const refusal: Decision = { ...admit, outcome: "refuse", headline: "Not enough memory." };
const reading: Decision = { ...refusal, transient: true, headline: "Still reading the model." };
type Answer = Awaited<ReturnType<typeof api.startServer>>;
const started = { status: "started", server_id: 4 } as Answer;
const asks = { status: "confirm_nonloopback" } as Answer;
const refused = (decision: Decision) => ({ status: "refused", decision }) as Answer;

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
/** What the panel asked of the backend and the check queue, and told Home, in order. */
let did: string[];
let exits: ((event: ExitEvent) => void)[];
let start: MockInstance<typeof api.startServer>;
let check: MockInstance<typeof api.checkLaunch>;
let stop: MockInstance<typeof api.stopServer>;
let stopSignIn: MockInstance<typeof api.stopSignInServer>;
let stopAutostart: MockInstance<typeof api.stopAutostartServer>;
let clear: MockInstance<typeof api.clearServerLog>;

/** A check queue that has admitted "top", its answer numbered `checkedAt`; `named` tells two apart. */
const queueOf = (checkedAt = 1, named = "", idle: () => Promise<void> = async () => {}): CheckQueue => ({
  setConfigs() {}, setRevision() {}, stop() {}, subscribe: () => () => {},
  revision: () => "r1", pending: () => false,
  answer: (id) => (id === "top" ? { check: admit, error: null, revision: "r1", transientSince: null, checkedAt } : null),
  hold: (held) => { did.push(`${named}hold ${held}`); },
  idle, recheck: (id) => { did.push(`${named}recheck ${id}`); },
});
const home = (named = ""): Partial<CardProps> => ({
  onSaved: () => did.push(`${named}saved`), onClearSelection: () => did.push(`${named}cleared`), onServersChanged: () => did.push(`${named}servers`),
});

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  did = [];
  exits = [];
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockImplementation(async (handler) => { exits.push(handler); return () => {}; });
  const says = (what: string) => async () => { did.push(what); };
  start = vi.spyOn(api, "startServer").mockImplementation(async (_config, confirmed) => { did.push(confirmed ? "start confirmed" : "start"); return started; });
  check = vi.spyOn(api, "checkLaunch").mockImplementation(async (_config, replacing) => { did.push(replacing ? "check the switch" : "check"); return admit; });
  stop = vi.spyOn(api, "stopServer").mockImplementation(says("stop"));
  stopSignIn = vi.spyOn(api, "stopSignInServer").mockImplementation(says("stop sign-in"));
  stopAutostart = vi.spyOn(api, "stopAutostartServer").mockImplementation(says("stop auto-start"));
  clear = vi.spyOn(api, "clearServerLog").mockImplementation(says("clear log"));
  shown = { card: FIRST, queue: queueOf(), groups: [], signIn: null, signInConfig: null, tab: "basics", onConfigChange() {}, ...home() } as CardProps;
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.useRealTimers();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

const store = () => useAppStore.getState();
const set = (state: Partial<ReturnType<typeof useAppStore.getState>>) => useAppStore.setState(state);
/** Lets `ms` of fake time pass, once a test has asked for fake timers. */
const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const flush = () => (vi.isFakeTimers() ? pass(0) : act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }));
/** Renders the panel; again with other props is Home passing them. */
async function show(props: Partial<CardProps> = {}) {
  shown = { ...shown, ...props };
  await act(async () => root.render(<TopCardContainer {...shown} />));
  await flush();
}
const settle = async (run: () => void) => { await act(async () => run()); await flush(); };
/** The enabled button `label`. */
function button(label: string): HTMLButtonElement {
  const found = [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
  if (!found || found.disabled) throw new Error(`${label} is ${found ? "disabled" : "not shown"}`);
  return found;
}
const press = (label: string) => settle(() => button(label).click());
const buttons = () => [...container.querySelectorAll<HTMLButtonElement>("button")].map((b) => b.textContent);
const disabled = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label)?.disabled;
const notice = (id: string) => container.querySelector(`[data-notice="${id}"]`)?.textContent ?? null;
/** The start's step under way, the one drawn orange, wherever the panel shows it: on its notice line, or
 *  among Fit check's notices behind another one. Null while no start shows its steps. */
async function step(): Promise<string | null> {
  const { tab } = shown;
  await show({ tab: "fit" });
  const picker = container.querySelector<HTMLSelectElement>('[data-paged="Notice"] select');
  const at = [...picker?.options ?? []].find((option) => option.textContent?.endsWith("Start progress"));
  if (picker && at) await settle(() => { picker.value = at.value; picker.dispatchEvent(new Event("change", { bubbles: true })); });
  const steps = [...container.querySelectorAll('[aria-label="Start progress"] li')];
  await show({ tab });
  return steps.find((li) => li.className.includes("text-orange-300"))?.textContent?.replace("→", "") ?? null;
}
function typeContext(value: string) {
  const input = container.querySelector<HTMLInputElement>("#ctx_size")!;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
const exitOf = (id: number, message = "exited with code 1"): ExitEvent => ({ id, code: 1, signal: null, message });
/** The server's exit reaches the store and the panel, as in the app. */
const exit = (id: number) => settle(() => { store().applyServerExit(exitOf(id)); for (const heard of exits) heard(exitOf(id)); });

const START = "Start server";
const SWITCH = "Switch to this";
const PREVIOUS = "Start the previous configuration";
const offer = (config = before) => settle(() => set({ startOutcome: { ...NO_START_OUTCOME, rowId: "setup:p1", previous: { config, presetId: "p7", decision: null } } }));
/** What is left of `did` without the check queue's part. */
const calls = () => did.filter((d) => !/^(hold|recheck)/.test(d));

describe("one at a time", () => {
  /** Clicks `first`, then `second`, before the panel is drawn busy. */
  const clicks = (first: string, second = first) => settle(() => { const [a, b] = [button(first), button(second)]; a.click(); b.click(); });

  it("takes a double click on Start as one", async () => {
    await show();
    await clicks(START);
    expect(start.mock.calls).toEqual([[cfg, false, "p1"]]);
    expect(did).toEqual(["hold true", "clear log", "start", "saved", "cleared", "servers", "hold false"]);
  });

  it("takes a double click on Switch to this as one", async () => {
    set({ server: own });
    await show();
    await clicks(SWITCH);
    expect(calls()).toEqual(["check the switch", "clear log", "stop", "start", "servers", "saved", "cleared", "servers"]);
  });

  it("takes a double click on Start the previous configuration as one", async () => {
    await offer();
    await show();
    await clicks(PREVIOUS);
    expect(start.mock.calls).toEqual([[before, false, "p7"]]);
  });

  it("takes a double click on Stop as one", async () => {
    set({ server: own });
    await show();
    await clicks("Stop");
    expect(stop.mock.calls).toEqual([[3]]);
    expect(did).toEqual(["stop", "servers"]);
  });

  it("runs the first of two different clicks only", async () => {
    await offer();
    await show();
    await clicks(START, PREVIOUS);
    expect(start.mock.calls).toEqual([[cfg, false, "p1"]]);
    start.mockClear();
    await offer();
    await clicks(PREVIOUS, START);
    expect(start.mock.calls).toEqual([[before, false, "p7"]]);
  });

  it("starts nothing in the tick of a Stop", async () => {
    set({ server: own });
    await offer();
    await show();
    await clicks("Stop", SWITCH);
    await clicks("Stop", PREVIOUS);
    expect(did).toEqual(["stop", "servers", "stop", "servers"]);
  });

  it("starts nothing once the model folders change, or while the server is stopping, though the button is not drawn so yet", async () => {
    await offer();
    await show();
    await settle(() => { const both = [button(START), button(PREVIOUS)]; set({ pathsBusy: true }); for (const b of both) b.click(); });
    expect(did).toEqual([]);
    await settle(() => set({ pathsBusy: false, server: own }));
    await settle(() => { const b = button(SWITCH); set({ server: { ...own, phase: "stopping" } }); b.click(); });
    expect(did).toEqual([]);
  });

  it("goes by the server there is at the click, not by the one last drawn", async () => {
    await show();
    await settle(() => { const b = button(START); set({ server: own }); b.click(); });
    expect(calls()).toEqual(["check the switch", "clear log", "stop", "start", "servers", "saved", "cleared", "servers"]);
    stop.mockClear();
    await settle(() => { const b = button("Stop"); set({ server: { ...own, id: 4 } }); b.click(); });
    expect(stop.mock.calls).toEqual([[4]]);
  });

  it("lets the next one run once the last has ended, whatever came of it", async () => {
    await show();
    start.mockRejectedValueOnce("the engine did not start");
    await press(START);
    expect(notice("error")).toBe("the engine did not start");
    start.mockRejectedValueOnce("the engine did not start");
    await offer();
    await press(PREVIOUS);
    expect(notice("error")).toBe("the engine did not start");
    await press(START);
    expect(start).toHaveBeenCalledTimes(3);
    // The queue is free again after each.
    expect(did.filter((d) => d.startsWith("hold"))).toEqual(["hold true", "hold false", "hold true", "hold false", "hold true", "hold false"]);
    expect(did.some((d) => d.startsWith("recheck"))).toBe(false);
  });
});

describe("while a start waits for the check in flight", () => {
  for (const [label, first] of [[START, "Starting engine"], [SWITCH, "Checking fit"], [PREVIOUS, "Starting engine"]]) {
    it(`${label} is busy and shows its first step, asks nothing yet, and has ended what the last start left`, async () => {
      const idle = deferred<void>();
      if (label === SWITCH) set({ server: own });
      if (label === PREVIOUS) await offer();
      await show({ queue: queueOf(1, "", () => idle.promise) });
      if (label !== SWITCH) await settle(() => { set({ server: ended }); for (const heard of exits) heard(exitOf(3)); });
      if (label !== SWITCH) expect(notice("exit")).toContain("exited with code 1");
      await settle(() => store().patchStartOutcome({ rowId: "setup:p1", error: "an old error", refusal: { key: "k", decision: refusal, after: 1, at: 1, fromStart: true } }));
      await press(label);
      expect(await step()).toBe(first);
      expect(notice("exit")).toBeNull();
      expect(store().serverBusy).toBe(true);
      const { error, refusal: left, previous } = store().startOutcome;
      expect([error, left]).toEqual([null, null]);
      expect(previous?.config ?? null).toEqual(label === PREVIOUS ? before : null);
      expect(did).toEqual(["hold true"]);
      await settle(() => idle.resolve());
      expect(calls()).toContain("start");
      expect(store().serverBusy).toBe(false);
    });
  }

  it("a switch still stops the server it was made for, not one that took its place, and starts its own row", async () => {
    const idle = deferred<void>();
    set({ server: own });
    await show({ queue: queueOf(1, "", () => idle.promise) });
    await press(SWITCH);
    await settle(() => set({ server: { ...own, id: 5 } }));
    await show({ card: rowCard("setup:p3", "other", { ...cfg, port: 9090 }) });
    await settle(() => idle.resolve());
    expect(stop.mock.calls).toEqual([[3]]);
    expect(start.mock.calls).toEqual([[cfg, false, "p1"]]);
  });

  it("a switch still offers back what ion's own server ran, though that server has ended by itself since", async () => {
    const idle = deferred<void>();
    start.mockRejectedValueOnce("the engine did not start");
    set({ server: own });
    await show({ queue: queueOf(1, "", () => idle.promise) });
    await press(SWITCH);
    await exit(3);
    expect(store().server.config).not.toEqual(before);
    await settle(() => idle.resolve());
    expect(start.mock.calls).toEqual([[cfg, false, "p1"]]);
    expect(store().startOutcome.previous).toEqual({ config: before, presetId: null, decision: null });
  });

  const gone: [string, () => Promise<void>][] = [
    ["another row was chosen", async () => { await settle(() => store().patchStartOutcome(NO_START_OUTCOME)); await show({ card: SECOND }); }],
    ["a new server appeared", () => settle(() => set({ server: { ...own, id: 5 } }))],
  ];
  for (const [why, clearOffer] of gone) {
    it(`Start the previous configuration still sends the one it was pressed on, though ${why} and the offer has gone since`, async () => {
      const idle = deferred<void>();
      await offer();
      await show({ queue: queueOf(1, "", () => idle.promise) });
      await press(PREVIOUS);
      await clearOffer();
      expect(store().startOutcome.previous).toBeNull();
      await settle(() => idle.resolve());
      expect(calls().slice(0, 2)).toEqual(["clear log", "start"]);
      expect(start.mock.calls).toEqual([[before, false, "p7"]]);
    });
  }
});

describe("what Home sees of the sign-in server while a switch from it waits", () => {
  it("does not change what the switch stops and offers back", async () => {
    const idle = deferred<void>();
    start.mockRejectedValueOnce("the engine did not start");
    await show({ signIn, signInConfig: before, queue: queueOf(1, "", () => idle.promise) });
    await press(SWITCH);
    await show({ signIn: { ...signIn, preset_id: "p8" }, signInConfig: open });
    await settle(() => idle.resolve());
    expect(calls()).toEqual(["check the switch", "clear log", "stop sign-in", "servers"]);
    expect(store().startOutcome.previous).toEqual({ config: before, presetId: "p7", decision: null });
  });
});

describe("the log", () => {
  it("is cleared before a launch asks for the server, which waits for it", async () => {
    await offer();
    await show();
    for (const label of [START, PREVIOUS]) {
      const cleared = deferred<void>();
      clear.mockReturnValueOnce(cleared.promise);
      did = [];
      await offer();
      await press(label);
      expect(clear).toHaveBeenCalled();
      expect(did).toEqual(["hold true"]);
      await settle(() => cleared.resolve());
      expect(calls()[0]).toBe("start");
    }
  });

  it("stays while a start only asks about network access, and is cleared once it is confirmed", async () => {
    start.mockImplementation(async (_config, confirmed) => { did.push(confirmed ? "start confirmed" : "start"); return confirmed ? started : asks; });
    await show({ card: rowCard("setup:p1", "coding", open) });
    await press(START);
    expect(calls()).toEqual(["start"]);
    await press("Confirm start");
    expect(calls()).toEqual(["start", "clear log", "start confirmed", "saved", "cleared", "servers"]);
    did = [];
    await offer({ ...before, host: "0.0.0.0" });
    await press(PREVIOUS);
    expect(calls()).toEqual(["start"]);
    await press("Confirm start");
    expect(calls()).toEqual(["start", "clear log", "start confirmed", "saved", "cleared", "servers"]);
    // It goes by the address of what is started, not by the panel's.
    did = [];
    await offer();
    await press(PREVIOUS);
    expect(calls()).toEqual(["clear log", "start"]);
  });
});

describe("network access", () => {
  const card = rowCard("setup:p1", "coding", open);

  it("is asked before a switch checks or stops anything, and Cancel sends nothing", async () => {
    set({ server: own });
    start.mockImplementation(async (_config, confirmed) => { did.push(confirmed ? "start confirmed" : "start"); return confirmed ? started : asks; });
    await show({ card });
    await press(SWITCH);
    expect(calls()).toEqual(["start", "servers"]);
    expect(start.mock.calls).toEqual([[open, undefined, "p1"]]);
    expect(notice("bind")).toContain("0.0.0.0:8080");
    await press("Cancel");
    expect(notice("bind")).toBeNull();
    expect(calls()).toEqual(["start", "servers"]);

    await press(SWITCH);
    did = [];
    await press("Confirm start");
    expect(calls()).toEqual(["check the switch", "clear log", "stop", "start confirmed", "servers", "saved", "cleared", "servers"]);
    expect(start.mock.calls.map((call) => call[1] === true)).toEqual([false, false, true]);
    expect(notice("bind")).toBeNull();
  });

  it("takes a double click on Confirm start as one", async () => {
    start.mockResolvedValueOnce(asks);
    await show({ card });
    await press(START);
    start.mockClear();
    await settle(() => { const b = button("Confirm start"); b.click(); b.click(); });
    expect(start.mock.calls).toEqual([[open, true, "p1"]]);
  });

  it("stays, its buttons busy, while the confirmed start is under way", async () => {
    await show({ card });
    for (const label of [START, PREVIOUS]) {
      const answer = deferred<Answer>();
      start.mockResolvedValueOnce(asks).mockReturnValueOnce(answer.promise);
      await offer({ ...before, host: "0.0.0.0" });
      await press(label);
      await press("Confirm start");
      expect(notice("bind")).not.toBeNull();
      expect(disabled("Confirm start")).toBe(true);
      await settle(() => answer.resolve(started));
      expect(notice("bind")).toBeNull();
    }
  });

  for (const [what, fail] of [["be checked", () => check], ["stop the running server", () => stop], ["start", () => start]] as [string, () => MockInstance][]) {
    it(`stays asked after a confirmed switch that could not ${what}, to be confirmed again`, async () => {
      set({ server: own });
      start.mockResolvedValueOnce(asks);
      await show({ card });
      await press(SWITCH);
      fail().mockRejectedValueOnce("it did not work");
      await press("Confirm start");
      expect(store().startOutcome.error).toContain("it did not work");
      expect(notice("bind")).toContain("0.0.0.0:8080");
      expect(disabled("Confirm start")).toBe(false);
    });
  }

  it("stays asked after a confirmed Start of the previous configuration that failed, too", async () => {
    await offer({ ...before, host: "0.0.0.0" });
    start.mockResolvedValueOnce(asks).mockRejectedValueOnce("it did not work");
    await show();
    await press(PREVIOUS);
    await press("Confirm start");
    expect(store().startOutcome.error).toBe("it did not work");
    expect(notice("bind")).toContain("0.0.0.0:9000");
    await press("Confirm start");
    expect(start.mock.calls.map((call) => call[1])).toEqual([false, true, true]);
  });

  it("goes by the address of the click, not by that of the row shown once the check in flight has ended", async () => {
    const idle = deferred<void>();
    await show({ card, queue: queueOf(1, "", () => idle.promise) });
    await press(START);
    await show({ card: SECOND });
    await settle(() => idle.resolve());
    // The row chosen since stays: only what Home reads is read again.
    expect(calls()).toEqual(["start", "saved", "servers"]);
    expect(start.mock.calls).toEqual([[open, undefined, "p1"]]);
  });

  it("is not asked for the fields edited since the click", async () => {
    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    await show({ card });
    await settle(() => { button(START).click(); typeContext("4096"); });
    await settle(() => answer.resolve(asks));
    expect(start.mock.calls).toEqual([[open, undefined, "p1"]]);
    expect(notice("bind")).toBeNull();
  });

  it("is not asked once the model folders have changed since the click", async () => {
    await show({ card });
    for (const label of [START, PREVIOUS]) {
      const answer = deferred<Answer>();
      start.mockReturnValueOnce(answer.promise);
      await offer({ ...before, host: "0.0.0.0" });
      await press(label);
      await settle(() => set({ pathsRevision: store().pathsRevision + 1 }));
      await settle(() => answer.resolve(asks));
      expect(notice("bind")).toBeNull();
    }
    expect(start).toHaveBeenCalledTimes(2);
  });
});

describe("what a start leaves on the row it was made on, when another row with the same configuration is shown by then", () => {
  type Ends = { check: ReturnType<typeof deferred<LaunchCheck>>; stop: ReturnType<typeof deferred<void>>; start: ReturnType<typeof deferred<Answer>> };
  const ours = { server: own }, beside = { signIn, signInConfig: before };
  const notStopped = "ion could not stop the running server, so nothing was started: no answer";
  /** What it is, its button, what runs beside, the call it ends at and how, its error, and whether it offers what ran. */
  const cases: [string, string, { server?: ServerState } & Partial<CardProps>, keyof Ends, (at: Ends) => void, string | null, boolean][] = [
    ["a Start that throws", START, {}, "start", (at) => at.start.reject("the engine did not start"), "the engine did not start", false],
    ["a refused Start", START, {}, "start", (at) => at.start.resolve(refused(refusal)), null, false],
    ["a refused switch", SWITCH, ours, "check", (at) => at.check.resolve({ ...admit, ...refusal } as LaunchCheck), null, false],
    ["a switch that could not be checked", SWITCH, ours, "check", (at) => at.check.reject("the check broke"), "ion could not check the switch, so nothing was stopped. the check broke", false],
    ["a switch whose server could not be stopped", SWITCH, ours, "stop", (at) => at.stop.reject("no answer"), notStopped, false],
    ["a switch whose sign-in server could not be stopped", SWITCH, beside, "stop", (at) => at.stop.reject("no answer"), notStopped, false],
    ["a switch refused after the stop", SWITCH, ours, "start", (at) => at.start.resolve(refused(refusal)), null, true],
    ["a switch whose Start failed after the stop", SWITCH, ours, "start", (at) => at.start.reject("the engine did not start"), "the engine did not start", true],
  ];
  for (const [what, label, { server, ...props }, at, end, error, offers] of cases) {
    it(what, async () => {
      const ends: Ends = { check: deferred(), stop: deferred(), start: deferred() };
      if (server) set({ server });
      check.mockReturnValue(ends.check.promise);
      for (const stops of [stop, stopSignIn]) stops.mockReturnValue(ends.stop.promise);
      start.mockReturnValue(ends.start.promise);
      await show(props);
      await press(label);
      await show({ card: SECOND });
      if (at !== "check") await settle(() => ends.check.resolve(admit));
      if (at === "start") await settle(() => ends.stop.resolve());
      expect(store().serverBusy).toBe(true);
      await settle(() => end(ends));
      expect(store().serverBusy).toBe(false);
      const left = store().startOutcome;
      expect([left.rowId, left.error, left.refusal?.decision.headline ?? null]).toEqual(["setup:p1", error, error === null ? refusal.headline : null]);
      expect(left.previous).toEqual(offers ? { config: before, presetId: null, decision: null } : null);
      expect(notice("error")).toBeNull();
      await show({ card: FIRST });
      expect(notice("error")).toBe(error);
    });
  }

  it("a Start of the previous configuration that throws, which stays on offer", async () => {
    const answer = deferred<Answer>();
    start.mockReturnValue(answer.promise);
    await offer();
    await settle(() => store().patchStartOutcome({ rowId: null }));
    await show();
    await press(PREVIOUS);
    await show({ card: SECOND });
    await settle(() => answer.reject({}));
    expect(notice("error")).toBeNull();
    expect(store().startOutcome).toMatchObject({ rowId: "setup:p1", error: "The previous configuration could not be started.", previous: { config: before, presetId: "p7" } });
    await show({ card: FIRST });
    expect(notice("error")).toBe("The previous configuration could not be started.");
    expect(buttons()).toContain(PREVIOUS);
  });
});

describe("a refused Start", () => {
  it("is kept for the configuration it was made with, not for the fields edited since the click", async () => {
    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    await show({ tab: "basics" });
    await settle(() => { button(START).click(); typeContext("4096"); });
    await settle(() => answer.resolve(refused(refusal)));
    expect(start.mock.calls[0][0]).toEqual(cfg);
    expect(store().startOutcome.refusal).toMatchObject({ key: checkKey(cfg, "0:0"), fromStart: true, decision: refusal });
  });

  it("waits, with Start off, for an answer newer than the one the card held when it came", async () => {
    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    vi.useFakeTimers();
    vi.setSystemTime(5_000);
    await show({ tab: "fit" });
    // An answer that arrives during the Start is older than the refusal.
    let checkedAt = 1;
    const queue = queueOf();
    await show({ queue: { ...queue, answer: (id) => { const a = queue.answer(id); return a && { ...a, checkedAt }; } } });
    await press(START);
    checkedAt = 2;
    await settle(() => answer.resolve(refused(refusal)));
    expect(store().startOutcome.refusal).toMatchObject({ after: 2, at: 5_000 });
    expect(container.textContent).toContain(LAST_START_REFUSED);
    expect(disabled(START)).toBe(true);
    // The queue is released before it is asked again.
    expect(did.slice(-2)).toEqual(["hold false", "recheck top"]);
    checkedAt = 3;
    await show();
    expect(disabled(START)).toBe(false);
  });

  it("for now reads Checking until a newer answer, on the configuration of the click only", async () => {
    start.mockResolvedValueOnce(refused(reading));
    await show();
    await press(START);
    expect(container.textContent).toContain("Still reading the model.");
    expect(disabled("Checking…")).toBe(true);
    expect(store().startOutcome.refusal).toBeNull();
    expect(did.at(-1)).toBe("recheck top");
    await show({ queue: queueOf(2) });
    expect(disabled(START)).toBe(false);

    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    await settle(() => { button(START).click(); });
    await show({ card: rowCard("setup:p3", "other", { ...cfg, port: 9090 }) });
    await settle(() => answer.resolve(refused(reading)));
    expect(disabled(START)).toBe(false);
    expect(notice("late")).toBe("coding: The server was not started: Still reading the model.");
  });
});

describe("a switch", () => {
  /** What the panel shows of it: the button, the step, and the stop. */
  const seen = async () => [buttons().find((b) => ["Start server", "Switch to this", "Checking…", "Switching…"].includes(b ?? "")), await step(), notice("stopping")];

  for (const owner of ["ion's own server", "the sign-in server"]) {
    it(`from ${owner} shows its check, the stop, then the start, and what makes it wait, in order`, async () => {
      vi.useFakeTimers();
      const ours = owner === "ion's own server";
      const stopping = ours ? "Stopping the running server…" : "Stopping the sign-in server…";
      if (ours) set({ server: own });
      const at = { check: deferred<LaunchCheck>(), stop: deferred<void>(), start: deferred<Answer>() };
      check.mockResolvedValueOnce({ ...admit, ...reading } as LaunchCheck).mockReturnValueOnce(at.check.promise);
      (ours ? stop : stopSignIn).mockReturnValueOnce(at.stop.promise);
      const first = deferred<Answer>();
      start.mockReturnValueOnce(first.promise).mockReturnValueOnce(at.start.promise);
      await show(ours ? {} : { signIn, signInConfig: before });
      const busy = () => { expect(store().serverBusy).toBe(true); expect(did.filter((d) => d.startsWith("hold"))).toEqual(["hold true"]); expect(container.querySelector<HTMLInputElement>("#top-card-host")!.disabled).toBe(true); };
      await press(SWITCH);
      expect(await seen()).toEqual(["Checking…", "Checking fit", null]);
      expect(container.textContent).toContain("Still reading the model.");
      busy();
      await pass(SWITCH_RETRY_MS);
      expect(clear).not.toHaveBeenCalled();
      await settle(() => at.check.resolve(admit));
      expect(await seen()).toEqual(["Switching…", "Checking fit", stopping]);
      expect(container.textContent).not.toContain("Still reading the model.");
      expect(clear).toHaveBeenCalledTimes(1);
      expect(start).not.toHaveBeenCalled();
      busy();
      // The stop has answered, and the server it ended has not reported itself yet.
      await settle(() => at.stop.resolve());
      expect(await seen()).toEqual([SWITCH, "Starting engine", null]);
      expect(disabled(SWITCH)).toBe(true);
      busy();
      await settle(() => first.resolve(refused({ ...reading, headline: "Another start is ending." })));
      expect(await seen()).toEqual(["Checking…", "Starting engine", null]);
      expect(container.textContent).toContain("Another start is ending.");
      busy();
      await pass(SWITCH_RETRY_MS);
      expect(start).toHaveBeenCalledTimes(2);
      busy();
      await settle(() => at.start.reject("the engine did not start"));
      expect(await seen()).toEqual([SWITCH, null, null]);
      expect(notice("error")).toBe("the engine did not start");
      expect(container.textContent).not.toContain("Another start is ending.");
      expect(did.filter((d) => d === "servers")).toEqual(["servers"]);
      expect(did.at(-1)).toBe("hold false");
      expect(check.mock.calls).toEqual([[cfg, true], [cfg, true]]);
      expect((ours ? stopSignIn : stop)).not.toHaveBeenCalled();
    });
  }

  it("from the sign-in server offers what that ran, though Home no longer sees it once it has stopped", async () => {
    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    await show({ signIn, signInConfig: before });
    await press(SWITCH);
    await show({ signIn: null, signInConfig: null });
    await settle(() => answer.reject("the engine did not start"));
    expect(store().startOutcome.previous).toEqual({ config: before, presetId: "p7", decision: null });
    await press(PREVIOUS);
    expect(start.mock.calls.at(-1)).toEqual([before, false, "p7"]);
  });

  it("from ion's own server offers what that ran under no preset's name, even beside a sign-in server", async () => {
    set({ server: own });
    start.mockRejectedValueOnce("the engine did not start");
    await show({ signIn, signInConfig: cfg });
    await press(SWITCH);
    expect(stop.mock.calls).toEqual([[3]]);
    expect(store().startOutcome.previous).toEqual({ config: before, presetId: null, decision: null });
  });

  it("that waited too long says that it could not check, and offers the previous configuration, whose start ends that", async () => {
    vi.useFakeTimers();
    set({ server: own });
    start.mockResolvedValue(refused(reading));
    await show();
    await press(SWITCH);
    await pass(TRANSIENT_GIVE_UP_MS + SWITCH_RETRY_MS);
    expect(store().serverBusy).toBe(false);
    expect(disabled("Checking…")).toBeUndefined();
    expect(container.textContent).toContain("Still reading the model.");
    expect(store().startOutcome).toMatchObject({ rowId: "setup:p1", refusal: null, previous: { config: before } });
    const answer = deferred<Answer>();
    start.mockReturnValue(answer.promise);
    await press(PREVIOUS);
    expect(container.textContent).not.toContain("Still reading the model.");
    await settle(() => answer.reject("the engine did not start"));
    expect(container.textContent).not.toContain("Still reading the model.");
  });
});

describe("Start the previous configuration", () => {
  it("confirmed on a running server's card says there that it failed, and not on that server's row", async () => {
    await offer({ ...before, host: "0.0.0.0" });
    start.mockResolvedValueOnce(asks).mockRejectedValueOnce("the engine did not start");
    await show();
    await press(PREVIOUS);
    await show({ card: { kind: "running", owner: "external", rowId: "setup:p2", config: cfg, setupName: "coding copy" } });
    await press("Confirm start");
    // The question stays, and is the one notice shown until it is answered.
    await press("Cancel");
    expect(notice("error")).toBe("the engine did not start");
    await show({ card: SECOND });
    expect(notice("error")).toBeNull();
  });

  it("sends the configuration that ran before and its preset, not the panel's, and ends as a Start does", async () => {
    await offer();
    await show();
    await press(PREVIOUS);
    expect(start.mock.calls).toEqual([[before, false, "p7"]]);
    expect(did).toEqual(["hold true", "clear log", "start", "saved", "cleared", "servers", "hold false"]);
    expect(store().startOutcome).toEqual(NOTHING_LEFT);
    // Its steps stay until the server reports itself.
    expect(await step()).toBe("Starting engine");
  });

  it("shows its refusal beside the offer, forgets it at the next try, and asks for no new check", async () => {
    await offer();
    await show();
    start.mockResolvedValueOnce(refused(refusal));
    await press(PREVIOUS);
    expect(store().startOutcome).toEqual({ ...NOTHING_LEFT, rowId: "setup:p1", previous: { config: before, presetId: "p7", decision: refusal } });
    expect(notice("previous")).toContain("Not enough memory.");
    expect(await step()).toBeNull();
    expect(did.at(-1)).toBe("hold false");
    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    await press(PREVIOUS);
    expect(store().startOutcome.previous).toEqual({ config: before, presetId: "p7", decision: null });
    await settle(() => answer.resolve(started));
  });
});

describe("an exit", () => {
  for (const label of [START, SWITCH, PREVIOUS]) {
    it(`heard while ${label} is under way leaves its steps`, async () => {
      const answer = deferred<Answer>();
      start.mockReturnValueOnce(answer.promise);
      if (label === SWITCH) set({ server: own });
      if (label === PREVIOUS) await offer();
      await show();
      await press(label);
      expect(await step()).toBe("Starting engine");
      await exit(3);
      expect(await step()).toBe("Starting engine");
      expect(store().serverBusy).toBe(true);
      expect(did.filter((d) => d.startsWith("hold"))).toEqual(["hold true"]);
      await settle(() => answer.reject("the engine did not start"));
      expect(await step()).toBeNull();
    });
  }

  it("heard once a start has been made ends its steps", async () => {
    await show();
    await press(START);
    expect(await step()).toBe("Starting engine");
    // The store hears of it late: the panel's own listener ends the steps.
    await settle(() => { for (const heard of exits) heard(exitOf(4)); });
    expect(await step()).toBeNull();
    await offer();
    await press(PREVIOUS);
    expect(await step()).toBe("Starting engine");
    await settle(() => { for (const heard of exits) heard(exitOf(5)); });
    expect(await step()).toBeNull();
  });

  for (const label of [START, PREVIOUS]) {
    it(`of the very server ${label} made, heard before that has answered, leaves no steps after it`, async () => {
      const answer = deferred<Answer>();
      start.mockReturnValueOnce(answer.promise);
      await offer();
      await show();
      await press(label);
      await exit(4);
      expect(await step()).toBe("Starting engine");
      await settle(() => answer.resolve(started));
      expect(await step()).toBeNull();
      expect(notice("exit")).toContain("exited with code 1");
    });
  }

  it("is the user's own only for the server Stop was pressed on, also when it comes before Stop has answered", async () => {
    const answer = deferred<void>();
    stop.mockReturnValueOnce(answer.promise);
    set({ server: own });
    await show();
    await press("Stop");
    await exit(3);
    expect(notice("exit")).toBeNull();
    await settle(() => answer.resolve());
    expect(notice("stopped")).toBe("Stopped.");
    // The next server ends by itself.
    await settle(() => set({ server: { ...own, id: 4 } }));
    await exit(4);
    expect(notice("stopped")).toBeNull();
    expect(notice("exit")).toContain("The server stopped: exited with code 1.");
  });

  it("of the server a switch stopped is the user's own; the failure of one that had ended by itself is not", async () => {
    set({ server: own });
    await show();
    start.mockResolvedValueOnce(refused({ ...refusal, headline: "" }));
    await press(SWITCH);
    await exit(3);
    expect(notice("exit")).toBeNull();
    expect([...container.querySelectorAll("[data-notice]")].length).toBeGreaterThan(0);
    await settle(() => set({ server: { ...own, id: 4 }, startOutcome: NO_START_OUTCOME }));
    // This switch was still being checked when its server ended.
    const checked = deferred<LaunchCheck>();
    check.mockReturnValueOnce(checked.promise);
    await press(SWITCH);
    await exit(4);
    await settle(() => checked.reject("the check broke"));
    await settle(() => store().patchStartOutcome({ error: null }));
    expect(notice("exit")).toContain("The server stopped: exited with code 1.");
  });

  it("of an older server says nothing of the one that has ended since", async () => {
    set({ server: { ...ended, id: 4 } });
    await show();
    await settle(() => { for (const heard of exits) heard(exitOf(3)); });
    expect(notice("exit")).toBeNull();
    await settle(() => { for (const heard of exits) heard(exitOf(4)); });
    expect(notice("exit")).toContain("exited with code 1");
  });

  it("that comes late is still the user's own, though a switch from the sign-in server has been made since", async () => {
    set({ server: own });
    await show();
    await press("Stop");
    await settle(() => set({ server: ended }));
    await show({ signIn, signInConfig: before });
    start.mockRejectedValueOnce({});
    await press(SWITCH);
    expect(stopSignIn).toHaveBeenCalledTimes(1);
    await settle(() => { store().patchStartOutcome({ error: null, previous: null }); for (const heard of exits) heard(exitOf(3)); });
    expect(notice("exit")).toBeNull();
    expect(notice("stopped")).toBe("Stopped.");
  });

  it("says why the exits cannot be heard, or how to hear them again", async () => {
    vi.mocked(events.onExited).mockRejectedValueOnce("the event bridge is closed");
    await show();
    expect(notice("error")).toBe("Server exit details unavailable. the event bridge is closed");
    await act(async () => root.unmount());
    root = createRoot(container);
    vi.mocked(events.onExited).mockRejectedValueOnce({});
    await show();
    expect(notice("error")).toBe("Server exit details unavailable. Open Home again to reconnect.");
  });

  it("does not speak of a listener that was already given up", async () => {
    const first = deferred<() => void>();
    vi.mocked(events.onExited).mockReturnValueOnce(first.promise);
    // StrictMode runs the panel's effects, cleans them up and runs them again.
    await act(async () => root.render(<StrictMode><TopCardContainer {...shown} /></StrictMode>));
    await settle(() => first.reject("the event bridge is closed"));
    expect(exits).toHaveLength(1);
    expect(notice("error")).toBeNull();
  });
});

describe("a new server", () => {
  it("under way ends what the last start left once, and nothing said since", async () => {
    await offer();
    await show();
    await settle(() => set({ server: { ...own, id: 4, phase: "starting" } }));
    expect(store().startOutcome).toEqual(NOTHING_LEFT);
    stop.mockRejectedValueOnce("no answer");
    await press("Stop");
    expect(notice("error")).toBe("no answer");
    await settle(() => set({ server: { ...own, id: 4, phase: "ready" } }));
    expect(notice("error")).toBe("no answer");
  });

  it("that had already ended when it was first heard of leaves the failure of its start", async () => {
    await show();
    start.mockRejectedValueOnce("the engine did not start");
    await press(START);
    await settle(() => set({ server: { ...ended, id: 4 } }));
    expect(notice("error")).toBe("the engine did not start");
  });

  it("that takes the place of a ready one ends it too", async () => {
    set({ server: own });
    await offer();
    await show();
    await settle(() => set({ server: { ...own, id: 4 } }));
    expect(store().startOutcome.previous).toBeNull();
  });
});

describe("Stop", () => {
  const autostart = { running: true, endpoint: "127.0.0.1:9000", model_id: null, autostart: { label: "ion auto-start", preset_name: "coding" } };
  const owners: [string, () => Promise<void>, () => MockInstance, string][] = [
    ["ion's own server", async () => { set({ server: own }); await show(); }, () => stop, "Stopping the server…"],
    ["the sign-in server", () => show({ signIn, signInConfig: before }), () => stopSignIn, "Stopping the sign-in server…"],
    ["the auto-start server", async () => { set({ serverStatus: autostart }); await show(); }, () => stopAutostart, "Stopping the server…"],
  ];
  for (const [owner, beside, api, text] of owners) {
    it(`of ${owner} says so while it runs, clears the last error, and reads the servers again`, async () => {
      await beside();
      await settle(() => store().patchStartOutcome({ rowId: "setup:p1", error: "an old error" }));
      const answer = deferred<void>();
      api().mockReturnValueOnce(answer.promise);
      await press("Stop");
      expect(notice("stop-note")).toBe(text);
      expect(store().startOutcome.error).toBeNull();
      expect(store().serverBusy).toBe(true);
      expect(disabled("Stop")).toBe(true);
      expect(did).toEqual([]);
      await settle(() => answer.resolve());
      expect(notice("stop-note")).toBeNull();
      expect(store().serverBusy).toBe(false);
      expect(store().serverStatus).toBeNull();
      expect(did).toEqual(["servers"]);
      for (const other of [stop, stopSignIn, stopAutostart]) expect(other).toHaveBeenCalledTimes(other === api() ? 1 : 0);
    });

    it(`of ${owner} that fails says why on the row it was pressed on, and can be pressed again`, async () => {
      await beside();
      const answer = deferred<void>();
      api().mockReturnValueOnce(answer.promise);
      await press("Stop");
      await show({ card: SECOND });
      // The poll no longer sees the auto-start or sign-in server by then.
      if (owner === "the sign-in server") await show({ signIn: null, signInConfig: null });
      await settle(() => answer.reject({}));
      expect(notice("error")).toBeNull();
      expect(store().serverBusy).toBe(false);
      expect(did).toEqual(["servers"]);
      expect(store().startOutcome.stopOf ?? null).toBe(owner === "ion's own server" ? 3 : null);
      if (owner === "the auto-start server") expect(store().serverStatus).toEqual(autostart);
      await show({ card: FIRST, ...(owner === "the sign-in server" ? { signIn, signInConfig: before } : {}) });
      expect(notice("error")).toBe("ion could not stop the server.");
      await press("Stop");
      expect(api()).toHaveBeenCalledTimes(2);
      expect(notice("error")).toBeNull();
    });
  }

  it("is taken while the server starts, and while a stop is not confirmed, but not while it is stopping", async () => {
    await show();
    for (const [state, times] of [[{ phase: "starting" }, 1], [{ phase: "stopping" }, 1], [{ phase: "stopping", stop_error: "not confirmed" }, 2]] as [Partial<ServerState>, number][]) {
      await settle(() => set({ server: { ...own, ...state } }));
      await press("Stop");
      expect(stop).toHaveBeenCalledTimes(times);
    }
  });

  it("of the sign-in server that fails says so though ion's own server runs by then", async () => {
    await show({ signIn, signInConfig: before });
    const answer = deferred<void>();
    stopSignIn.mockReturnValueOnce(answer.promise);
    await press("Stop");
    await settle(() => set({ server: own }));
    await settle(() => answer.reject("no answer"));
    expect(notice("error")).toBe("no answer");
  });

  it("that fails once another server has taken the place says nothing of the one that has gone", async () => {
    set({ server: own });
    await show();
    const answer = deferred<void>();
    stop.mockReturnValueOnce(answer.promise);
    await press("Stop");
    await settle(() => set({ server: { ...own, id: 4 } }));
    await settle(() => answer.reject("no answer"));
    expect(store().startOutcome.error).toBeNull();
  });
});

describe("what Home gave the panel at the click is what hears of its end", () => {
  const other = () => ({ ...home("new "), queue: queueOf(7, "new ") });

  it("of a Start and of a switch", async () => {
    for (const state of [ended, own]) {
      const answer = deferred<Answer>();
      start.mockReturnValueOnce(answer.promise);
      await settle(() => set({ server: state }));
      await show({ ...home(), queue: queueOf() });
      await press(state === own ? SWITCH : START);
      did = [];
      await show(other());
      await settle(() => answer.resolve(started));
      expect(did).toEqual([...(state === own ? ["servers"] : []), "saved", "cleared", "servers", "hold false"]);
      await settle(() => set({ server: { ...own, id: 4, phase: "stopped" } }));
    }
  });

  it("and a start that was made clears the selection, which asks about no unsaved changes as Back does", async () => {
    await offer();
    await show({ onBack: () => did.push("back") });
    for (const label of [PREVIOUS, START]) {
      did = [];
      await press(label);
      expect(calls()).toEqual(["clear log", "start", "saved", "cleared", "servers"]);
    }
  });

  it("of a refused Start, which is older than that queue's next answer", async () => {
    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    await show();
    await press(START);
    did = [];
    await show(other());
    await settle(() => answer.resolve(refused(refusal)));
    expect(did).toEqual(["hold false", "recheck top"]);
    expect(store().startOutcome.refusal?.after).toBe(1);
  });

  it("of a Start of the previous configuration, and of a Stop", async () => {
    const answer = deferred<Answer>();
    start.mockReturnValueOnce(answer.promise);
    await offer();
    await show();
    await press(PREVIOUS);
    did = [];
    await show(other());
    await settle(() => answer.resolve(started));
    expect(did).toEqual(["saved", "cleared", "servers", "hold false"]);

    const stopped = deferred<void>();
    stop.mockReturnValueOnce(stopped.promise);
    await settle(() => set({ server: own }));
    await show(home());
    did = [];
    await press("Stop");
    await show(other());
    await settle(() => stopped.resolve());
    expect(did).toEqual(["servers"]);
  });
});
