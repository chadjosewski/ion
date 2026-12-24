// @vitest-environment jsdom
// The top card's server control, as Home drives it: a check answer for a configuration the panel has
// since edited never enables Start; a Start clears the log before its launch, and a switch only once
// its replacing check has let it stop the running server; a Start's outcome belongs to the row it was
// made on; Stop goes to the server's owner; a card's effect cleaned up hears no more exits; and a Start holds
// the check queue, waits for it, launches, releases it and checks the card again, in that order.
import { act, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type ExitEvent, type LaunchCheck, type LocalModel, type Preset, type ServerConfig, type ServerState } from "./api/tauri";
import { LAST_START_REFUSED, TopCardContainer } from "./components/home/TopCard";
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
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const refuse = { ...admit, outcome: "refuse", headline: "Not enough memory for this context." } as unknown as LaunchCheck;
const ready: ServerState = {
  id: 3, phase: "ready", pid: 42, stop_error: null,
  config: { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080 },
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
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
  vi.useRealTimers();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const topCard = () => container.querySelector<HTMLElement>('section[aria-label="Top card"]');
const START_LABELS = ["Start server", "Checking…", "Switch to this", "Switching…"];
const startButton = () => [...(topCard()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => START_LABELS.includes(b.textContent ?? ""));
const button = (text: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === text);
const rowButton = (name: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="model:/m/${name}"] button[aria-pressed]`)!;
const fitTab = () => [...container.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find((b) => b.textContent?.replace(/!$/, "") === "Fit check")!;
const errorNotice = () => container.querySelector('[data-notice="error"]')?.textContent ?? null;
async function type(id: string, value: string) {
  const input = container.querySelector<HTMLInputElement>(`#${id}`)!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function renderHome() {
  await act(async () => root.render(<Home />));
  await flush();
  await flush();
}
/** Waits until the card can start: its check has answered. */
async function startReady(label = "Start server") {
  await vi.waitFor(async () => { await flush(); expect(startButton()?.textContent).toBe(label); expect(startButton()?.disabled).toBe(false); }, 5000);
}

// ---- A late answer for an old configuration ----

it("never lets an answer for the configuration before an edit enable Start, inside or after the edit's delay", async () => {
  vi.useFakeTimers();
  const advance = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  // Every check of a.gguf's card waits for the test; other rows are admitted at once.
  const topChecks: { config: ServerConfig; answer: ReturnType<typeof deferred<LaunchCheck>> }[] = [];
  vi.mocked(api.checkLaunch).mockImplementation((config) => {
    if (config.model_path !== "/m/a.gguf") return Promise.resolve(admit);
    const answer = deferred<LaunchCheck>();
    topChecks.push({ config, answer });
    return answer.promise;
  });
  await act(async () => root.render(<Home />));
  await advance(0);
  await advance(0);
  await act(async () => rowButton("a.gguf").click());
  await advance(0);
  expect(topChecks.map((c) => c.config.ctx_size ?? null)).toEqual([null]);
  expect(startButton()?.textContent).toBe("Checking…");

  // Inside the edit's delay the queue still checks the configuration before the edit: its answer
  // lands, and Start waits for the edited configuration's own.
  await type("ctx_size", "4096");
  await act(async () => topChecks[0].answer.resolve(admit));
  await advance(0);
  expect(startButton()?.disabled).toBe(true);
  expect(startButton()?.textContent).toBe("Checking…");

  // After the delay the edit reaches the queue; another answer for the old configuration, a
  // recheck's, arriving late, enables nothing either.
  await advance(CHECK_DELAY_MS + 10);
  expect(topChecks.map((c) => c.config.ctx_size ?? null)).toEqual([null, 4096]);
  expect(startButton()?.disabled).toBe(true);
  await type("ctx_size", "8192");
  await advance(CHECK_DELAY_MS + 10);
  await act(async () => topChecks[1].answer.resolve(admit));
  await advance(0);
  expect(topChecks.map((c) => c.config.ctx_size ?? null)).toEqual([null, 4096, 8192]);
  expect(startButton()?.disabled).toBe(true);
  expect(startButton()?.textContent).toBe("Checking…");

  // The answer for what the panel shows enables Start.
  await act(async () => topChecks[2].answer.resolve(admit));
  await advance(0);
  expect(startButton()?.textContent).toBe("Start server");
  expect(startButton()?.disabled).toBe(false);
});

// ---- The log clear before a launch ----

it("clears the server log before a loopback Start launches", async () => {
  const calls: string[] = [];
  vi.spyOn(api, "clearServerLog").mockImplementation(async () => { calls.push("clearServerLog"); });
  const start = vi.spyOn(api, "startServer").mockImplementation(async () => { calls.push("startServer"); return { status: "started", server_id: 1 }; });
  await renderHome();
  await startReady();
  await act(async () => startButton()!.click());
  await vi.waitFor(async () => { await flush(); expect(start).toHaveBeenCalledTimes(1); });
  expect(calls).toEqual(["clearServerLog", "startServer"]);
});

it("still starts when the log clear fails, with no error shown", async () => {
  const clear = vi.spyOn(api, "clearServerLog").mockRejectedValue("the log is locked");
  const start = vi.spyOn(api, "startServer").mockResolvedValue({ status: "started", server_id: 1 });
  await renderHome();
  await startReady();
  await act(async () => startButton()!.click());
  await vi.waitFor(async () => { await flush(); expect(start).toHaveBeenCalledTimes(1); });
  expect(clear).toHaveBeenCalledTimes(1);
  await flush();
  expect(useAppStore.getState().serverBusy).toBe(false);
  expect(errorNotice()).toBeNull();
  expect(useAppStore.getState().startOutcome.error).toBeNull();
});

/** Opens b.gguf's card while a.gguf's server runs, and holds Switch to this at its replacing check. */
async function switchHeld() {
  useAppStore.setState({ server: ready });
  await renderHome();
  await act(async () => rowButton("b.gguf").click());
  await startReady("Switch to this");
  const calls: string[] = [];
  const check = deferred<LaunchCheck>();
  vi.mocked(api.checkLaunch).mockImplementation((_config, replacing) => {
    calls.push(replacing ? "checkLaunch(replacing)" : "checkLaunch");
    return replacing ? check.promise : Promise.resolve(admit);
  });
  vi.spyOn(api, "clearServerLog").mockImplementation(async () => { calls.push("clearServerLog"); });
  vi.spyOn(api, "stopServer").mockImplementation(async () => { calls.push("stopServer"); });
  vi.spyOn(api, "startServer").mockImplementation(async () => { calls.push("startServer"); return { status: "started", server_id: 4 }; });
  await act(async () => startButton()!.click());
  await vi.waitFor(async () => { await flush(); expect(calls).toContain("checkLaunch(replacing)"); });
  return { calls, check };
}

it("clears the log on a switch only once its replacing check lets it stop the running server", async () => {
  const { calls, check } = await switchHeld();
  // The running server's log stays while the switch is only being checked.
  expect(calls).toEqual(["checkLaunch(replacing)"]);
  await act(async () => check.resolve(admit));
  await vi.waitFor(async () => { await flush(); expect(calls).toContain("startServer"); });
  // The queue's own previews resume after the launch; the switch's calls come first.
  expect(calls.slice(0, calls.indexOf("startServer") + 1)).toEqual(["checkLaunch(replacing)", "clearServerLog", "stopServer", "startServer"]);
});

it("leaves the running server's log alone when its replacing check refuses the switch", async () => {
  const { calls, check } = await switchHeld();
  await act(async () => check.resolve(refuse));
  await vi.waitFor(async () => { await flush(); expect(useAppStore.getState().serverBusy).toBe(false); });
  expect(calls.filter((c) => c !== "checkLaunch" && c !== "checkLaunch(replacing)")).toEqual([]);
});

// ---- A late start outcome belongs to the Start's row ----

it("shows a Start's late failure on the row it was made on, not on the row chosen meanwhile", async () => {
  const launch = deferred<never>();
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined);
  vi.spyOn(api, "startServer").mockReturnValue(launch.promise);
  await renderHome();
  await act(async () => rowButton("a.gguf").click());
  await startReady();
  await act(async () => startButton()!.click());
  await vi.waitFor(async () => { await flush(); expect(api.startServer).toHaveBeenCalledTimes(1); });
  await act(async () => rowButton("b.gguf").click());
  await flush();
  expect(topCard()!.textContent).toContain("b.gguf");
  await act(async () => launch.reject("the engine could not load a.gguf"));
  await vi.waitFor(async () => { await flush(); expect(useAppStore.getState().serverBusy).toBe(false); });
  expect(errorNotice()).toBeNull();
  await act(async () => rowButton("a.gguf").click());
  await flush();
  expect(errorNotice()).toContain("the engine could not load a.gguf");
});

it("keeps a Start's late refusal for the row it was made on", async () => {
  const launch = deferred<{ status: "refused"; decision: LaunchCheck }>();
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined);
  vi.spyOn(api, "startServer").mockReturnValue(launch.promise as ReturnType<typeof api.startServer>);
  await renderHome();
  await act(async () => rowButton("a.gguf").click());
  await startReady();
  await act(async () => startButton()!.click());
  await vi.waitFor(async () => { await flush(); expect(api.startServer).toHaveBeenCalledTimes(1); });
  await act(async () => rowButton("b.gguf").click());
  await flush();
  await act(async () => launch.resolve({ status: "refused", decision: refuse }));
  await vi.waitFor(async () => { await flush(); expect(useAppStore.getState().serverBusy).toBe(false); });
  await act(async () => fitTab().click());
  expect(topCard()!.textContent).toContain("b.gguf");
  expect(topCard()!.textContent).not.toContain(LAST_START_REFUSED);
  await act(async () => rowButton("a.gguf").click());
  await flush();
  await act(async () => fitTab().click());
  expect(topCard()!.textContent).toContain(LAST_START_REFUSED);
  expect(topCard()!.textContent).toContain(refuse.headline);
});

// ---- Stop by owner ----

const signInPreset: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const runningPanel = () => container.querySelector<HTMLElement>('section[aria-label="Running server"]');
const stopButton = () => [...(runningPanel()?.querySelectorAll<HTMLButtonElement>("button") ?? [])].find((b) => b.textContent === "Stop");

it("stops the sign-in task's server through its own Stop", async () => {
  vi.mocked(api.listPresets).mockResolvedValue({ presets: [signInPreset], default_id: "p1", last_used: null });
  vi.mocked(api.signInServer).mockResolvedValue({ endpoint: "127.0.0.1:8080", preset_id: "p1", since: "" });
  const signInStop = vi.spyOn(api, "stopSignInServer").mockResolvedValue(undefined);
  const ownStop = vi.spyOn(api, "stopServer").mockResolvedValue(undefined);
  const autostartStop = vi.spyOn(api, "stopAutostartServer").mockResolvedValue(undefined);
  await renderHome();
  await vi.waitFor(async () => { await flush(); expect(stopButton()).toBeDefined(); });
  await act(async () => stopButton()!.click());
  await vi.waitFor(async () => { await flush(); expect(signInStop).toHaveBeenCalledTimes(1); });
  expect(ownStop).not.toHaveBeenCalled();
  expect(autostartStop).not.toHaveBeenCalled();
});

it("stops the auto-start server through its service and forgets its status", async () => {
  useAppStore.setState({ serverStatus: { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: { label: "ion auto-start", preset_name: "coding-32k" } } });
  const autostartStop = vi.spyOn(api, "stopAutostartServer").mockResolvedValue(undefined);
  const ownStop = vi.spyOn(api, "stopServer").mockResolvedValue(undefined);
  const signInStop = vi.spyOn(api, "stopSignInServer").mockResolvedValue(undefined);
  await renderHome();
  expect(runningPanel()?.textContent).toContain("coding-32k");
  await act(async () => stopButton()!.click());
  await vi.waitFor(async () => { await flush(); expect(autostartStop).toHaveBeenCalledTimes(1); });
  expect(useAppStore.getState().serverStatus).toBeNull();
  expect(ownStop).not.toHaveBeenCalled();
  expect(signInStop).not.toHaveBeenCalled();
});

it("offers no Stop for a server ion does not manage", async () => {
  useAppStore.setState({ serverStatus: { running: true, endpoint: "127.0.0.1:8080", model_id: "other-model", autostart: null } });
  await renderHome();
  expect(runningPanel()?.textContent).toContain("other-model");
  expect(stopButton()).toBeUndefined();
  expect(button("Stop")).toBeUndefined();
});

// ---- Exits after unmount ----

/** Records each exit listener Home registers, with its registration held until the test answers it. */
function heldRegistrations() {
  const listening = new Set<(event: ExitEvent) => void>();
  const registrations: { handler: (event: ExitEvent) => void; answer(): void }[] = [];
  vi.mocked(events.onExited).mockImplementation((handler) => {
    listening.add(handler);
    const registered = deferred<() => void>();
    registrations.push({ handler, answer: () => registered.resolve(() => { listening.delete(handler); }) });
    return registered.promise;
  });
  return { listening, registrations };
}

it("removes its exit listener when Home unmounts", async () => {
  const { listening, registrations } = heldRegistrations();
  await renderHome();
  expect(registrations).toHaveLength(1);
  await act(async () => registrations[0].answer());
  expect(listening.size).toBe(1);
  await act(async () => root.unmount());
  await flush();
  expect(listening.size).toBe(0);
  root = createRoot(container);
});

it("removes an exit listener whose registration answers only after Home unmounted", async () => {
  const { listening, registrations } = heldRegistrations();
  await renderHome();
  expect(registrations).toHaveLength(1);
  await act(async () => root.unmount());
  await act(async () => registrations[0].answer());
  await flush();
  expect(listening.size).toBe(0);
  root = createRoot(container);
});

it("ignores an exit heard by the listener of an effect already cleaned up", async () => {
  const handlers: ((event: ExitEvent) => void)[] = [];
  vi.mocked(events.onExited).mockImplementation(async (handler) => { handlers.push(handler); return () => {}; });
  // StrictMode runs the card's effects, cleans them up and runs them again: the first listener
  // belongs to the cleaned-up effect.
  await act(async () => root.render(<StrictMode><Home /></StrictMode>));
  await flush();
  await flush();
  expect(handlers).toHaveLength(2);
  const exited: ExitEvent = { id: useAppStore.getState().server.id, code: 1, signal: null, message: "exited with code 1" };
  const exitNotice = () => container.querySelector('[data-notice="exit"]');
  await act(async () => handlers[0](exited));
  await flush();
  expect(exitNotice()).toBeNull();
  await act(async () => handlers[1](exited));
  await flush();
  expect(exitNotice()?.textContent).toContain("The server stopped: exited with code 1.");
});

// ---- The order of a Start's calls ----

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const card: TopCard = { kind: "config", rowId: "setup:p1", config: cfg, label: "Selected", setupName: "coding-32k" };

it("holds the queue, waits for its check in flight, clears the log, launches, releases the queue, then rechecks the card", async () => {
  const steps: string[] = [];
  const idle = deferred<void>();
  const queue: CheckQueue = {
    setConfigs() {}, setRevision() {}, stop() {}, subscribe: () => () => {},
    revision: () => "r1", pending: () => false,
    answer: (id) => (id === "top" ? { check: admit, error: null, revision: "r1", transientSince: null, checkedAt: 1 } : null),
    hold: (held) => { steps.push(`hold(${held})`); },
    idle: () => { steps.push("idle"); return idle.promise; },
    recheck: (id) => { steps.push(`recheck(${id})`); },
  };
  vi.spyOn(api, "clearServerLog").mockImplementation(async () => { steps.push("clearServerLog"); });
  vi.spyOn(api, "startServer").mockImplementation(async () => { steps.push("startServer"); return { status: "refused", decision: refuse }; });
  await act(async () => root.render(
    <TopCardContainer card={card} queue={queue} groups={[]} signIn={null} signInConfig={null}
      onConfigChange={() => {}} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />,
  ));
  await flush();
  expect(startButton()?.disabled).toBe(false);
  await act(async () => startButton()!.click());
  await flush();
  // Nothing launches while the queue's check is still in flight.
  expect(steps).toEqual(["hold(true)", "idle"]);
  await act(async () => idle.resolve());
  await vi.waitFor(async () => { await flush(); expect(useAppStore.getState().serverBusy).toBe(false); });
  expect(steps).toEqual(["hold(true)", "idle", "clearServerLog", "startServer", "hold(false)", "recheck(top)"]);
});
