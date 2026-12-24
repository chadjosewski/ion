// @vitest-environment jsdom
// The server panel's small workflows, on the panel itself: the check queue's answers read again
// as time passes (the model list's rows too), Copy API key and what it says, Retry on a server of
// unknown readiness, the chat client details' clicks, and which row a late failure belongs to.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type CopyKeyStatus, type LaunchCheck, type LaunchRecord, type Preset, type ServerConfig, type ServerState } from "./api/tauri";
import { RESTART_CONTEXT } from "./components/DecisionPanel";
import { ModelList } from "./components/home/ModelList";
import { TopCardContainer } from "./components/home/TopCard";
import type { CheckQueue } from "./lib/checkQueue";
import { homeRows, type TopCard } from "./lib/homeModel";
import { TRANSIENT_GIVE_UP_MS, type CheckAnswer } from "./lib/rowState";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const cfg: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const configCard: TopCard = { kind: "config", rowId: "setup:p1", config: cfg, label: "Selected", setupName: "coding-32k" };
const runningCard: TopCard = { kind: "running", owner: "managed", rowId: "setup:p1", config: cfg, setupName: "coding-32k" };
const ready: ServerState = { id: 3, phase: "ready", pid: 42, stop_error: null, config: cfg };
const unknown: ServerState = { ...ready, phase: "starting", readiness: { attempt: 1, unknown: "deadline" } };
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const stillReading: LaunchCheck = { ...admit, outcome: "refuse", transient: true, headline: "Still reading the GPU." };
const failure = (code: string, message: string) => ({ error: { code, message, retryable: true } });

/** A check queue whose one answer, for every row, a test sets. It never checks by itself. */
function stubQueue(answer: CheckAnswer) {
  const listeners = new Set<() => void>();
  const queue: CheckQueue = {
    setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
    answer: () => answer, pending: () => false, stop() {},
    subscribe: (listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
  };
  return { queue, listeners, change(next: CheckAnswer) { answer = next; for (const listener of [...listeners]) listener(); } };
}
const answered = (check: LaunchCheck): CheckAnswer => ({ check, error: null, revision: "r1", transientSince: check.transient ? Date.now() : null, checkedAt: Date.now() });

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  // Read once and kept for the whole file: every test here has a launch policy that checks launches.
  vi.spyOn(api, "getLaunchPolicyFeatures").mockResolvedValue({ checks_launches: true, replaces_ion_defaults: false });
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: true, endpoint: "127.0.0.1:8080", model_id: "a", autostart: null });
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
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

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const buttonNamed = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label);
const press = async (label: string) => { await act(async () => buttonNamed(label)!.click()); await flush(); };
const notice = (id: string) => container.querySelector(`[data-notice="${id}"]`)?.textContent ?? null;
const setServer = (server: ServerState) => act(async () => { useAppStore.setState({ server }); });

/** Renders the panel; rendering it again with another card is Home passing it another row. */
const renderCard = (card: TopCard, queue: CheckQueue = stubQueue(answered(admit)).queue) => act(async () => {
  root.render(<TopCardContainer card={card} queue={queue} signIn={null} signInConfig={null}
    onConfigChange={() => {}} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />);
});
const renderList = (queue: CheckQueue) => act(async () => {
  const rows = homeRows([{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 1, context_length: null }],
    { presets: [coding], default_id: null, last_used: null }, { host: "127.0.0.1", port: 8080 });
  root.render(<ModelList rows={rows} queue={queue} checksLaunches selected={null} badges={{}} topView={null} runningRowId={null} switching={false}
    incomplete={[]} totalBytes={0} onSelect={() => {}} onChanged={() => {}} />);
});

const COULD_NOT_CHECK = "Couldn't check: Still reading the GPU.";
const views = [
  ["the server panel", (queue: CheckQueue) => renderCard(configCard, queue), () => container.textContent ?? ""],
  ["a model list row", renderList, () => container.querySelector('[data-row-id="setup:p1"]')?.textContent ?? ""],
] as const;

it.each(views)("turns a transient answer into Can't check on time in %s, with no change of the queue", async (_, render, shown) => {
  vi.useFakeTimers();
  const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  await render(stubQueue(answered(stillReading)).queue);
  await pass(0);
  expect(shown()).toContain("Still reading the GPU.");
  await pass(TRANSIENT_GIVE_UP_MS - 1);
  expect(shown()).toContain("Still reading the GPU.");
  expect(shown()).not.toContain(COULD_NOT_CHECK);
  // The views are read again within five seconds of the give-up time.
  await pass(5000);
  expect(shown()).toContain(COULD_NOT_CHECK);
});

it.each(views)("shows the queue's next answer in %s when the queue changes, and stops listening once it goes", async (_, render, shown) => {
  vi.useFakeTimers();
  const { queue, listeners, change } = stubQueue(answered(stillReading));
  await render(queue);
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(shown()).not.toMatch(/fits/i);
  await act(async () => change(answered(admit)));
  expect(shown()).toMatch(/✓ fits/i);
  expect(listeners.size).toBe(1);
  await act(async () => root.render(null));
  expect(listeners.size).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
});

const COPIED = "Key copied. Paste it into the chat page's key prompt.";

it("says what Copy API key did, for the endpoint it was copied for only", async () => {
  vi.spyOn(api, "copyEngineKey").mockResolvedValue({ status: "copied" });
  await setServer(ready);
  await renderCard(runningCard);
  await flush();
  expect(notice("key")).toBeNull();
  await press("Copy API key");
  expect(notice("key")).toContain(COPIED);
  await setServer({ ...ready, config: { ...cfg, port: 8081 } });
  expect(notice("key")).toBeNull();
  await setServer(ready);
  expect(notice("key")).toContain(COPIED);
});

it("starts one copy for clicks made while a copy waits, and another once it has ended", async () => {
  const waiting = deferred<CopyKeyStatus>();
  const copy = vi.spyOn(api, "copyEngineKey").mockReturnValueOnce(waiting.promise).mockResolvedValue({ status: "unconfirmed" });
  await setServer(ready);
  await renderCard(runningCard);
  await flush();
  await act(async () => { buttonNamed("Copy API key")!.click(); buttonNamed("Copy API key")!.click(); });
  await press("Copy API key");
  expect(copy).toHaveBeenCalledTimes(1);
  await act(async () => waiting.resolve({ status: "copied" }));
  expect(notice("key")).toContain(COPIED);
  await press("Copy API key");
  expect(copy).toHaveBeenCalledTimes(2);
  expect(notice("key")).toContain("ion could not confirm the copy.");
});

it("shows a failed copy as the card's error, which the next click clears", async () => {
  const copy = vi.spyOn(api, "copyEngineKey").mockRejectedValueOnce(failure("internal", "The key file could not be read."));
  await setServer(ready);
  await renderCard(runningCard);
  await flush();
  await press("Copy API key");
  expect(notice("error")).toContain("The key file could not be read.");
  expect(notice("key")).toBeNull();
  copy.mockReturnValue(new Promise(() => {}));
  await press("Copy API key");
  expect(copy).toHaveBeenCalledTimes(2);
  expect(notice("error")).toBeNull();
});

const REFUSED = "This server's readiness is not waiting for a Retry.";

it.each<[string, ServerState]>([
  ["the server reports a new attempt", { ...unknown, readiness: { attempt: 2, unknown: "deadline" } }],
  ["another server is under way", { ...unknown, id: 4 }],
  ["the server is ready", { ...unknown, phase: "ready" }],
])("drops a refused Retry's note once %s", async (_, next) => {
  vi.spyOn(api, "recheckServerReadiness").mockRejectedValue(failure("conflict", REFUSED));
  await setServer(unknown);
  await renderCard(runningCard);
  await flush();
  await press("Retry");
  expect(notice("retry")).toContain(REFUSED);
  await setServer({ ...unknown });
  expect(notice("retry")).toContain(REFUSED);
  await setServer(next);
  expect(notice("retry")).toBeNull();
});

it("sends one Retry for two clicks at once", async () => {
  const recheck = vi.spyOn(api, "recheckServerReadiness").mockReturnValue(new Promise(() => {}));
  await setServer(unknown);
  await renderCard(runningCard);
  await flush();
  await act(async () => { buttonNamed("Retry")!.click(); buttonNamed("Retry")!.click(); });
  expect(recheck.mock.calls).toEqual([[3]]);
});

it.each<[string, ServerState, "copyEngineKey" | "recheckServerReadiness"]>([
  ["Copy API key", ready, "copyEngineKey"],
  ["Retry", unknown, "recheckServerReadiness"],
])("keeps a late failure of %s on the running card, where it was clicked", async (label, server, command) => {
  const waiting = deferred<never>();
  vi.spyOn(api, command).mockReturnValue(waiting.promise);
  await setServer(server);
  await renderCard(runningCard);
  await flush();
  await press(label);
  await renderCard(configCard);
  await act(async () => waiting.reject(failure("internal", "It failed late.")));
  await flush();
  expect(notice("error")).toBeNull();
  await renderCard(runningCard);
  expect(notice("error")).toContain("It failed late.");
});

it("shows the chat client details for the running server's own clicks, and not again for a click already shown", async () => {
  useAppStore.setState({ platform: { os: "macos", engine: "mlx" } });
  const launch = (words: string[]): LaunchRecord => ({ engine: "mlx", program: "mlx_lm.server", program_source: null, args: [{ provenance: "ion", words, note: null }], env: [], config_files: [] });
  const serving: ServerState = { ...ready, launch: launch(["--port", "8080"]) };
  // The check differs from the running launch, so Fit check has the restart preview as its first panel.
  const { queue } = stubQueue(answered({ ...admit, launch: launch(["--port", "9090"]) }));
  const details = () => container.querySelector('[data-tab="fit"] section[aria-label="Chat client connection"]');
  const panelShown = () => container.querySelector<HTMLSelectElement>('[data-tab="fit"] select[aria-label="Panel shown"]')?.selectedOptions[0].textContent;
  const openTab = (label: string) => act(async () => [...container.querySelectorAll<HTMLElement>('[role="tab"]')].find((t) => t.textContent === label)!.click());
  await setServer(serving);
  await renderCard(runningCard, queue);
  await flush();
  await openTab("Fit check");
  expect(container.querySelector('[data-tab="fit"]')!.textContent).toContain(RESTART_CONTEXT);
  expect(details()).toBeNull();
  await press("Connect a chat client");
  expect(details()).not.toBeNull();

  // Another row, then the running server again: the click was shown already.
  await renderCard(configCard, queue);
  await renderCard(runningCard, queue);
  await openTab("Fit check");
  expect(panelShown()).toBe(`Panel 1 of 2: ${RESTART_CONTEXT}`);
  expect(details()).toBeNull();
  await press("Connect a chat client");
  expect(details()).not.toBeNull();

  // Another server under the same card: its details wait for its own first click.
  await setServer({ ...serving, id: 4 });
  expect(details()).toBeNull();
  expect(panelShown()).toBeUndefined();
  await press("Connect a chat client");
  expect(details()).not.toBeNull();
});
