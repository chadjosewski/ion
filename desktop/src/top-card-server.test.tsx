// @vitest-environment jsdom
// The top card's server control, seen from Home: what a new server ends, a switch's steps while the
// server it replaces stops, the offer a refused switch leaves on its row, Stop on the sign-in task's
// server, Open chat's failure as the card's notice, and the running MLX card without tabs.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type Decision, type ExitEvent, type LocalModel, type Preset, type ServerConfig, type ServerState } from "./api/tauri";
import { TopCardView, type RunningServer } from "./components/home/TopCard";
import { Home } from "./pages/Home";
import { NO_START_OUTCOME, useAppStore, type StartOutcome } from "./store/appStore";
import { TRANSIENT_GIVE_UP_MS } from "./lib/rowState";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 1, context_length: null },
];
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const aConfig: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, preset_id: null };
/** ion's own server, running a.gguf: b.gguf's card is a switch from it. */
const ready: ServerState = { id: 3, phase: "ready", config: aConfig, pid: 30, stop_error: null };
const admit: Decision = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const busyPort = "127.0.0.1:8080 is already in use.";
/** What a Start on b.gguf's row left: its error, and the offer of the configuration it replaced. */
const leftOnB: StartOutcome = { ...NO_START_OUTCOME, rowId: "model:/m/b.gguf", error: busyPort, previous: { config: aConfig, presetId: null, decision: null } };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
/** Every `server://exited` handler registered: the `listen` mock never fires one. */
let exited: ((evt: ExitEvent) => void)[];

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  exited = [];
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [coding], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockResolvedValue(admit);
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "clearServerLog").mockResolvedValue(undefined as never);
  vi.spyOn(events, "onExited").mockImplementation(async (handler) => { exited.push(handler); return () => {}; });
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false, server: previous.server, startOutcome: NO_START_OUTCOME });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const rowButton = (id: string) => container.querySelector<HTMLButtonElement>(`[data-row-id="${id}"] button[aria-pressed]`)!;
const selectedRow = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
const errorShown = () => container.querySelector('[data-notice="error"]')?.textContent ?? null;
const offerShown = () => buttonNamed("Start the previous configuration") !== undefined;
const steps = () => container.querySelector('[aria-label="Start progress"]');
/** The step under way: the one drawn orange. */
const currentStep = () => [...steps()!.querySelectorAll("li")].find((li) => li.className.includes("text-orange-300"))?.textContent;

async function renderHome() {
  await act(async () => root.render(<Home />));
  await flush();
  await flush();
}

/** Opens b.gguf's card beside the running server and waits for Switch to this to be enabled. */
async function switchCard() {
  useAppStore.setState({ server: ready });
  await renderHome();
  await click(rowButton("model:/m/b.gguf"));
  await vi.waitFor(async () => { await flush(); expect(buttonNamed("Switch to this")?.disabled).toBe(false); }, 5000);
}

it("ends what the last Start left once a new server is under way, so the Start's row shows none of it again", async () => {
  useAppStore.setState({ server: ready, startOutcome: leftOnB });
  await renderHome();
  expect(selectedRow()).toBe("model:/m/b.gguf");
  expect(errorShown()).toBe(busyPort);
  expect(offerShown()).toBe(true);

  // A late server://started: ion's slot holds a new server, under way.
  await act(async () => { useAppStore.setState({ server: { id: 4, phase: "starting", config: aConfig, pid: 40, stop_error: null } }); });
  await flush();
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();

  await click(rowButton("model:/m/b.gguf"));
  expect(selectedRow()).toBe("model:/m/b.gguf");
  expect(errorShown()).toBeNull();
  expect(offerShown()).toBe(false);
});

it("keeps what the last Start left while the same server stops", async () => {
  useAppStore.setState({ server: ready, startOutcome: leftOnB });
  await renderHome();
  expect(errorShown()).toBe(busyPort);
  await act(async () => { useAppStore.setState({ server: { ...ready, phase: "stopping" } }); });
  await flush();
  expect(selectedRow()).toBe("model:/m/b.gguf");
  expect(errorShown()).toBe(busyPort);
  expect(offerShown()).toBe(true);
});

it("ends a started Start's steps once its server is under way, so they do not come back when it ends", async () => {
  vi.spyOn(api, "startServer").mockResolvedValue({ status: "started", server_id: 1 } as never);
  await renderHome();
  await click(rowButton("setup:p1"));
  await vi.waitFor(async () => { await flush(); expect(buttonNamed("Start server")?.disabled).toBe(false); }, 5000);
  await click(buttonNamed("Start server")!);
  await flush();
  // Started: the card shows Starting engine until the server reports itself.
  expect(currentStep()).toContain("Starting engine");

  await act(async () => { useAppStore.setState({ server: { id: 1, phase: "starting", config: aConfig, pid: 10, stop_error: null } }); });
  await flush();
  expect(container.querySelector('section[aria-label="Running server"]')).not.toBeNull();
  // The server ends before its exit is reported: the card it leaves shows no Start under way.
  await act(async () => { useAppStore.setState({ server: { id: 1, phase: "stopped", config: aConfig, pid: null, stop_error: null } }); });
  await flush();
  expect(container.querySelector('section[aria-label="Top card"]')).not.toBeNull();
  expect(steps()).toBeNull();
});

it("keeps a switch's steps when the server it replaces reports its exit", async () => {
  await switchCard();
  // The switch's own check waits, so the switch is under way.
  vi.mocked(api.checkLaunch).mockImplementation((_config, replacing) => (replacing ? new Promise(() => {}) : Promise.resolve(admit)));
  await click(buttonNamed("Switch to this")!);
  await vi.waitFor(async () => { await flush(); expect(steps()).not.toBeNull(); }, 5000);
  expect(currentStep()).toContain("Checking fit");

  expect(exited.length).toBeGreaterThan(0);
  await act(async () => { for (const handler of exited) handler({ id: 3, code: 0, signal: null, message: "exited" }); });
  await flush();
  expect(steps()).not.toBeNull();
  expect(currentStep()).toContain("Checking fit");
});

it("moves a switch's steps to Starting engine once the server it replaces has stopped", async () => {
  await switchCard();
  const stop = vi.spyOn(api, "stopServer").mockResolvedValue(undefined);
  const start = vi.spyOn(api, "startServer").mockImplementation(() => new Promise(() => {}));
  await click(buttonNamed("Switch to this")!);
  await vi.waitFor(async () => { await flush(); expect(start).toHaveBeenCalledTimes(1); }, 5000);
  expect(stop.mock.calls).toEqual([[3]]);
  expect(steps()).not.toBeNull();
  expect(currentStep()).toContain("Starting engine");
});

it("keeps the offer a refused switch leaves on its own row, and drops it once another row is selected", async () => {
  await switchCard();
  // From here the switch's retries wait on fake time.
  vi.useFakeTimers();
  const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  const press = async (element: HTMLElement) => { await act(async () => { element.click(); }); await pass(0); };
  vi.spyOn(api, "stopServer").mockResolvedValue(undefined);
  // After the stop, every Start is refused for now: the switch gives up after its window.
  const stillChecking: Decision = { ...admit, outcome: "refuse", transient: true, headline: "Still checking." };
  const start = vi.spyOn(api, "startServer").mockResolvedValue({ status: "refused", decision: stillChecking } as never);
  await press(buttonNamed("Switch to this")!);
  await pass(TRANSIENT_GIVE_UP_MS + 5000);
  expect(start.mock.calls.length).toBeGreaterThan(1);
  expect(useAppStore.getState().serverBusy).toBe(false);
  expect(offerShown()).toBe(true);

  // The Start's own row selected again keeps it.
  await press(rowButton("model:/m/b.gguf"));
  expect(selectedRow()).toBe("model:/m/b.gguf");
  expect(offerShown()).toBe(true);

  await press(rowButton("setup:p1"));
  expect(selectedRow()).toBe("setup:p1");
  expect(offerShown()).toBe(false);
  await press(rowButton("model:/m/b.gguf"));
  expect(offerShown()).toBe(false);
});

it("stops the sign-in task's server with Stop task, not ion's own Stop", async () => {
  vi.mocked(api.signInServer).mockResolvedValue({ endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" });
  vi.spyOn(api, "readAutostartLog").mockResolvedValue([]);
  const stopTask = vi.spyOn(api, "stopSignInServer").mockResolvedValue(undefined);
  const stopOwn = vi.spyOn(api, "stopServer").mockResolvedValue(undefined);
  await renderHome();
  expect(container.querySelector('section[aria-label="Running server"]')?.textContent).toContain("Started by ion's sign-in task");
  await click(buttonNamed("Stop")!);
  await flush();
  expect(stopTask).toHaveBeenCalledTimes(1);
  expect(stopOwn).not.toHaveBeenCalled();
});

it("shows Open chat's failure as the card's error notice, not as an alert in the header", async () => {
  useAppStore.setState({ server: ready });
  vi.spyOn(api, "openExternalUrl").mockRejectedValue({ error: { code: "fixture", retryable: false, message: "The browser did not open.", detail: "" } });
  await renderHome();
  await click(buttonNamed("Open chat")!);
  await flush();
  expect(errorShown()).toContain("Could not open chat:");
  expect(errorShown()).toContain("The browser did not open.");
  // The only alert is the notice line's.
  const alerts = [...container.querySelectorAll('[role="alert"]')];
  expect(alerts.map((a) => a.getAttribute("data-notice"))).toEqual(["error"]);
});

it("keeps the chat client connection inline, as a disclosure, on a running MLX card without tabs", async () => {
  useAppStore.setState({ platform: { os: "macos", engine: "mlx" } });
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: true, endpoint: "127.0.0.1:8080", model_id: "a", autostart: null });
  const running: RunningServer = { owner: "managed", model: "a", endpoint: "127.0.0.1:8080", context: null, engine: "mlx", keyStatus: null, phase: "ready" };
  const onTab = vi.fn();
  await act(async () => root.render(
    <TopCardView card={{ kind: "running", owner: "managed", rowId: null }} kind="model"
      view={{ kind: "fits", text: "", context: null, rechecking: false, pending: false, checkedAt: null }} decision={null} canStart
      format="MLX" badge={null} fields={{ basics: null, runtime: null, generation: null, placement: null }} tab="live" onTab={onTab} menu={[]}
      running={running} switchCheck={null} stopping={null} previous={null}
      onStart={() => {}} onStop={() => {}} onRecheck={() => {}} onAction={() => {}} onStartPrevious={() => {}} onUpdate={() => {}} onCreate={() => {}}
      onCopyKey={() => {}} onClearSelection={() => {}} />,
  ));
  expect(container.querySelector('[role="tab"]')).toBeNull();
  const chat = buttonNamed("Connect a chat client")!;
  expect(chat.getAttribute("aria-expanded")).toBe("false");
  await click(chat);
  expect(buttonNamed("Connect a chat client")!.getAttribute("aria-expanded")).toBe("true");
  expect(document.getElementById(chat.getAttribute("aria-controls")!)).not.toBeNull();
  expect(onTab).not.toHaveBeenCalled();
});
