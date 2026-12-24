// @vitest-environment jsdom
// The main window and the pop-out log window each follow ion's server on their own: the log and
// lifecycle events, then the server state and the log's backlog once every listener is in. Each case
// runs against both windows. Events are sent by name, as Tauri delivers them, and a test decides when
// a registration, the state read and the backlog read settle.
import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";
import { api, type LogEvent, type ServerState } from "./api/tauri";
import { LogWindow } from "./pages/LogWindow";
import { useAppStore } from "./store/appStore";

type Handler = (event: { payload: unknown }) => void;
const bus = vi.hoisted(() => ({
  /** What the window asked for, in order: reads by name, registrations by event name. */
  calls: [] as string[],
  /** Every registration that succeeded, whether or not it is removed since. */
  registered: [] as { name: string; handler: (event: { payload: unknown }) => void; removed: number }[],
  /** Settles a registration: at once unless a test sets it. */
  ready: null as null | ((name: string) => Promise<void>),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: Handler) => {
    bus.calls.push(name);
    await bus.ready?.(name);
    const entry = { name, handler, removed: 0 };
    bus.registered.push(entry);
    return () => { entry.removed += 1; };
  },
}));
vi.mock("./pages/Home", () => ({ Home: () => null }));
vi.mock("./pages/Doctor", () => ({ Doctor: () => null }));
vi.mock("./pages/Settings", () => ({ Settings: () => null }));

const SERVER_EVENTS = [
  "server://log", "server://log-cleared", "server://started", "server://ready",
  "server://readiness", "server://stopping", "server://exited",
];
const DOWNLOAD_EVENTS = [
  "download://started", "download://progress", "download://finished", "download://error", "download://cancelled",
];
const config = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8123 };
const ready: ServerState = { id: 7, phase: "ready", config, pid: 42, stop_error: null };

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let state: ReturnType<typeof deferred<ServerState>>;
let backlog: ReturnType<typeof deferred<LogEvent[]>>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  // Lines are stamped with the time a test sets, and no 3-second poll runs in between.
  vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"], now: 1000 });
  useAppStore.setState(useAppStore.getInitialState(), true);
  bus.calls = [];
  bus.registered = [];
  bus.ready = null;
  state = deferred();
  backlog = deferred();
  const read = <T,>(name: string, answer: () => Promise<T>) => async () => { bus.calls.push(name); return answer(); };
  vi.spyOn(api, "getPlatformInfo").mockImplementation(read("platform", async () => ({ os: "windows", engine: "llamacpp" })));
  vi.spyOn(api, "checkServerStatus").mockImplementation(read("port", async () => ({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null })));
  vi.spyOn(api, "signInServer").mockImplementation(read("sign-in", async () => null));
  vi.spyOn(api, "getDownloadState").mockImplementation(read("download", async () => null));
  vi.spyOn(api, "getServerState").mockImplementation(read("state", () => state.promise));
  vi.spyOn(api, "serverLog").mockImplementation(read("backlog", () => backlog.promise));
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const store = () => useAppStore.getState();
const line = (seq: number, id: number | null = 7): LogEvent => ({ id, stream: "stdout", message: `line ${seq}`, seq, server_id: id ?? 7 });
const seqs = () => store().logs.map((l) => l.seq);
const times = () => store().logs.map((l) => l.ts);
const range = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => from + i);
const settle = (step: () => void) => act(async () => step());
/** Sends an event to the listeners in place, at the time `at` when given. */
const send = (name: string, payload: unknown, at?: number) => act(async () => {
  if (at !== undefined) vi.setSystemTime(at);
  bus.registered.filter((r) => r.name === name && r.removed === 0).forEach((r) => r.handler({ payload }));
});
const log = (evt: LogEvent, at?: number) => send("server://log", evt, at);
/** An event Tauri had already dispatched when its listener was removed: every listener gets it. */
const sendLate = (name: string, payload: unknown) => act(async () => {
  bus.registered.filter((r) => r.name === name).forEach((r) => r.handler({ payload }));
});
const failure = (message: string) => ({ error: { code: "fixture", retryable: true, message, detail: "diagnostic only" } });

describe.each([
  { window: "main window", Host: App, prefix: "Server updates may be incomplete.", hint: "Quit and reopen ion to reconnect.", order: ["platform", "port", ...SERVER_EVENTS, ...DOWNLOAD_EVENTS] },
  { window: "log window", Host: LogWindow, prefix: "Server log updates may be incomplete.", hint: "Close and reopen the log window to reconnect.", order: ["platform", ...SERVER_EVENTS, "sign-in", "port"] },
])("$window", ({ Host, prefix, hint, order }) => {
  const mount = () => act(async () => root.render(<Host />));

  it("subscribes after its earlier reads and before its later ones, then reads the state, then the backlog", async () => {
    await mount();
    expect(bus.calls.slice(0, order.length)).toEqual(order);
    expect(bus.calls).toContain("state");
    expect(bus.calls).not.toContain("backlog");
    await settle(() => state.resolve(ready));
    expect(bus.calls.filter((call) => call === "backlog")).toHaveLength(1);
    expect(bus.calls.filter((call) => call.startsWith("server://"))).toEqual(SERVER_EVENTS);
  });

  it("holds lines that arrive while the backlog is read, then shows each line once, in order", async () => {
    await mount();
    await settle(() => state.resolve(ready));
    await log(line(5), 2000);
    await log(line(6), 3000);
    expect(seqs()).toEqual([]);
    vi.setSystemTime(9000);
    await settle(() => backlog.resolve(range(1, 6).map((seq) => line(seq))));
    expect(seqs()).toEqual(range(1, 6));
    // Held lines keep the time they came; the older ones take no later time.
    expect(times()).toEqual([2000, 2000, 2000, 2000, 2000, 3000]);
    await log(line(7), 9500);
    expect(seqs()).toEqual(range(1, 7));
    expect(times().at(-1)).toBe(9500);
  });

  it("shows a line once whether the backlog, the hold or a later event brings it", async () => {
    await mount();
    await settle(() => state.resolve(ready));
    await log(line(20), 2000);
    await log(line(21), 2500);
    vi.setSystemTime(4000);
    await settle(() => backlog.resolve(range(19, 22).map((seq) => line(seq))));
    await log(line(22), 5000);
    await log(line(23), 6000);
    expect(seqs()).toEqual(range(19, 23));
    expect(times()).toEqual([2000, 2000, 2500, 2500, 6000]);
  });

  it.each(["state", "backlog"])("drops what a clear covers while the %s is read, and keeps what came after it", async (pending) => {
    await mount();
    if (pending === "backlog") await settle(() => state.resolve(ready));
    await log(line(10), 2000);
    await log(line(11), 2100);
    await send("server://log-cleared", { through: 11 }, 2200);
    await log(line(13), 3000);
    vi.setSystemTime(4000);
    if (pending === "state") await settle(() => state.resolve(ready));
    await settle(() => backlog.resolve(range(9, 12).map((seq) => line(seq))));
    expect(seqs()).toEqual([12, 13]);
    // Line 12 came after the clear, so it takes no time from the lines the clear dropped.
    expect(times()).toEqual([3000, 3000]);
    expect(store().logClearedThrough).toBe(11);
    await log(line(11));
    expect(seqs()).toEqual([12, 13]);
  });

  it("clears the lines a clear covers once the backlog is in, and keeps a newer line that came first", async () => {
    await mount();
    await settle(() => state.resolve(ready));
    await settle(() => backlog.resolve(range(1, 3).map((seq) => line(seq))));
    await log(line(5));
    await send("server://log-cleared", { through: 4 });
    expect(seqs()).toEqual([5]);
    await log(line(4));
    expect(seqs()).toEqual([5]);
  });

  it("applies the server state before it lets the held lines through", async () => {
    await mount();
    await log(line(1, null));
    await log(line(2, 7));
    await log(line(3, 6));
    await settle(() => state.resolve(ready));
    await settle(() => backlog.resolve([]));
    // Line 3 is from the server before this one.
    expect(seqs()).toEqual([1, 2]);
    expect(store().server).toEqual(ready);
    expect(store().serverConfig).toEqual({ advanced: null, ...config });
  });

  it("keeps a server that started while an older state was read", async () => {
    await mount();
    const newer: ServerState = { ...ready, id: 8, phase: "starting" };
    const before = store().serverConfig;
    await send("server://started", newer);
    await log(line(4, 8));
    await settle(() => state.resolve(ready));
    await settle(() => backlog.resolve([line(3, 7), line(4, 8)]));
    expect(store().server).toEqual(newer);
    expect(store().serverConfig).toEqual(before);
    expect(seqs()).toEqual([4]);
  });

  it("follows the server's lifecycle events and writes no log line of its own", async () => {
    await mount();
    await settle(() => state.resolve({ ...ready, id: 6, phase: "stopped", config: null, pid: null }));
    await settle(() => backlog.resolve([line(1, 6)]));
    const phases: string[] = [];
    const starting: ServerState = { ...ready, phase: "starting" };
    for (const [name, payload] of [
      ["server://started", starting],
      ["server://readiness", { ...starting, readiness: { attempt: 1, unknown: "deadline" } }],
      ["server://ready", ready],
      ["server://stopping", { ...ready, phase: "stopping" }],
      ["server://exited", { id: 7, code: 0, signal: null, message: "exited with code 0" }],
    ] as const) {
      await send(name, payload);
      phases.push(`${store().server.id} ${store().server.phase}${store().server.readiness?.unknown ? " unknown" : ""}`);
    }
    expect(phases).toEqual(["7 starting", "7 starting unknown", "7 ready", "7 stopping", "7 stopped"]);
    expect(store().logs.map((l) => l.message)).toEqual(["line 1"]);
  });

  it.each(["registrations", "state", "backlog"])("writes nothing when it closes with the %s still pending", async (pending) => {
    const registration = deferred<void>();
    if (pending === "registrations") bus.ready = () => registration.promise;
    await mount();
    if (pending === "backlog") {
      await settle(() => state.resolve(ready));
      await log(line(1));
    }
    await act(async () => root.render(null));
    const written = vi.fn();
    const unsubscribe = useAppStore.subscribe(written);

    await settle(() => registration.resolve());
    expect(api.getServerState).toHaveBeenCalledTimes(pending === "registrations" ? 0 : 1);
    await settle(() => state.resolve(ready));
    expect(api.serverLog).toHaveBeenCalledTimes(pending === "backlog" ? 1 : 0);
    await settle(() => backlog.resolve([line(1), line(2)]));
    await sendLate("server://log", line(3));
    await sendLate("server://log-cleared", { through: 9 });
    for (const [name, phase] of [["started", "starting"], ["readiness", "starting"], ["ready", "ready"], ["stopping", "stopping"]]) {
      await sendLate(`server://${name}`, { ...ready, id: 8, phase });
    }
    await sendLate("server://exited", { id: 8, code: 0, signal: null, message: "" });
    unsubscribe();

    expect(written).not.toHaveBeenCalled();
    const removals = bus.registered.filter((r) => r.name.startsWith("server://")).map((r) => [r.name, r.removed]);
    expect(removals).toEqual(SERVER_EVENTS.map((name) => [name, 1]));
  });

  it("reads and shows everything once when React mounts it twice", async () => {
    await act(async () => root.render(<StrictMode><Host /></StrictMode>));
    await settle(() => state.resolve(ready));
    await log(line(2));
    await settle(() => backlog.resolve([line(1), line(2)]));
    await log(line(3));
    expect(api.getServerState).toHaveBeenCalledTimes(1);
    expect(api.serverLog).toHaveBeenCalledTimes(1);
    expect(seqs()).toEqual([1, 2, 3]);
    const live = bus.registered.filter((r) => r.name.startsWith("server://") && r.removed === 0).map((r) => r.name);
    expect(live).toEqual(SERVER_EVENTS);
  });

  it("shows no failure of a subscription it has already replaced", async () => {
    let first = true;
    bus.ready = (name) => {
      if (name !== "server://started" || !first) return Promise.resolve();
      first = false;
      return Promise.reject(failure("The discarded listener failed."));
    };
    await act(async () => root.render(<StrictMode><Host /></StrictMode>));
    await settle(() => state.resolve(ready));
    await settle(() => backlog.resolve([line(1)]));
    expect(first).toBe(false);
    expect(container.textContent).not.toContain("The discarded listener failed.");
    expect(seqs()).toEqual([1]);
  });

  it("reports a listener that cannot be registered, lets the held lines through and removes the others", async () => {
    const registration = deferred<void>();
    bus.ready = (name) => (name === "server://started" ? registration.promise : Promise.resolve());
    await mount();
    await log(line(1, null));
    expect(seqs()).toEqual([]);
    await settle(() => registration.reject(failure("Could not follow the server's start.")));
    expect(container.textContent).toContain(`${prefix} Could not follow the server's start.`);
    expect(container.textContent).not.toContain("diagnostic only");
    expect(seqs()).toEqual([1]);
    expect(api.getServerState).not.toHaveBeenCalled();
    expect(api.serverLog).not.toHaveBeenCalled();
    await log(line(2, null));
    expect(seqs()).toEqual([1, 2]);

    await act(async () => root.render(null));
    const removals = bus.registered.filter((r) => r.name.startsWith("server://")).map((r) => [r.name, r.removed]);
    expect(removals).toEqual(SERVER_EVENTS.filter((name) => name !== "server://started").map((name) => [name, 1]));
  });

  it("reports a state that cannot be read, and shows the held notes without a server's lines", async () => {
    await mount();
    await log(line(1, null));
    await log(line(2, 7));
    await settle(() => state.reject(failure("Could not read the server's state.")));
    expect(container.textContent).toContain(`${prefix} Could not read the server's state.`);
    expect(container.textContent).not.toContain("diagnostic only");
    expect(api.serverLog).not.toHaveBeenCalled();
    // No server is known, so its line has no place.
    expect(seqs()).toEqual([1]);
  });

  it("reports a backlog that cannot be read, and shows the held lines", async () => {
    await mount();
    await settle(() => state.resolve(ready));
    await log(line(4));
    await settle(() => backlog.reject(failure("Could not read the earlier lines.")));
    expect(container.textContent).toContain(`${prefix} Could not read the earlier lines.`);
    expect(container.textContent).not.toContain("diagnostic only");
    expect(seqs()).toEqual([4]);
    await log(line(5));
    expect(seqs()).toEqual([4, 5]);
  });

  it("says how to reconnect when a failure gives no message", async () => {
    await mount();
    await settle(() => state.reject(new Error("")));
    expect(container.textContent).toContain(`${prefix} ${hint}`);
  });
});

it("opens the log window on a full log: the newest 500 lines, in order", async () => {
  await act(async () => root.render(<LogWindow />));
  await settle(() => state.resolve(ready));
  for (const seq of [601, 602, 603]) await log(line(seq), 2000 + seq);
  // 500 lines with a note among every 50, and line 350 still on its way.
  const kept = range(100, 600).filter((seq) => seq !== 350);
  vi.setSystemTime(9000);
  await settle(() => backlog.resolve(kept.map((seq) => line(seq, seq % 50 === 0 ? null : 7))));
  expect(seqs()).toEqual([...range(103, 603).filter((seq) => seq !== 350)]);
  expect(times()).toEqual([...times()].sort((a, b) => a - b));
  expect(times().slice(-3)).toEqual([2601, 2602, 2603]);
  expect(container.textContent).toContain("line 603");
  // Older than every kept line: dropped. Inside them: placed by its number, and the oldest makes room.
  await log(line(102));
  expect(seqs()[0]).toBe(103);
  await log(line(350));
  expect(seqs()).toEqual(range(104, 603));
});
