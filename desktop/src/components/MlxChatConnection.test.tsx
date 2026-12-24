// @vitest-environment jsdom
// A running MLX server's chat client connection details: what the read of its model ID shows, and
// that an answer for a server, endpoint or read that is no longer current shows nothing.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type ServerConfig, type ServerStatus } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { MlxConnectionDetails } from "./MlxChatConnection";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

// React draws a store change in a microtask. Holding those lets a test put an answer between the
// change and its drawing, where only the panel's own look at the store can tell that it is late.
const drawing = vi.hoisted(() => {
  const now = globalThis.queueMicrotask;
  const state: { held: (() => void)[] | null } = { held: null };
  globalThis.queueMicrotask = (run) => { if (state.held) state.held.push(run); else now(run); };
  return state;
});

const CHECKING = "Checking the server’s model ID…";
const NOT_ANSWERING = "The endpoint is not answering. Check the running server on Home, then refresh these details.";

const config: ServerConfig = { model_path: "/models/current", host: "127.0.0.1", port: 8080, extensions: {} };
const status: ServerStatus = { running: true, endpoint: "127.0.0.1:8080", model_id: "/models/current", autostart: null };
type State = ReturnType<typeof useAppStore.getState>;
const running: Partial<State> = {
  platform: { os: "macos", engine: "mlx" },
  server: { id: 2, phase: "ready", config, pid: 10, stop_error: null },
  serverStatus: status,
  statusEpoch: 0,
};

interface Read { host?: string; port?: number; resolve(value: ServerStatus): void; reject(error: unknown): void }
let reads: Read[];
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState(running);
  reads = [];
  vi.spyOn(api, "checkServerStatus").mockImplementation((host, port) =>
    new Promise((resolve, reject) => { reads.push({ host, port, resolve, reject }); }));
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
  await act(async () => { root.render(<MlxConnectionDetails id="connection" />); });
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  drawing.held = null;
  vi.restoreAllMocks();
});

const press = (label: string) => act(async () => {
  [...container.querySelectorAll("button")].find((b) => b.textContent === label)!.click();
});
/** The value of a labelled field, or null when it does not show. */
const field = (label: string) => {
  const found = [...container.querySelectorAll("label")].find((l) => l.textContent === label);
  return found ? container.querySelector<HTMLInputElement>(`[id="${found.htmlFor}"]`)!.value : null;
};
/** The line shown in place of the model ID. */
const line = () => container.querySelector('p[role="status"]')?.textContent ?? null;
type Outcome = "answers" | "fails";
const settle = (read: Read, outcome: Outcome) => outcome === "answers" ? read.resolve(status) : read.reject(new Error("offline"));

it("reads the running server's own address and shows the model ID it answers", async () => {
  expect(reads.map(({ host, port }) => [host, port])).toEqual([["127.0.0.1", 8080]]);
  expect(line()).toBe(CHECKING);
  await act(async () => { settle(reads[0], "answers"); });
  expect(field("Model ID")).toBe("/models/current");
  expect(line()).toBeNull();
});

it("says the endpoint is not answering when the read fails, and reads again on Refresh", async () => {
  await act(async () => { settle(reads[0], "fails"); });
  expect(line()).toBe(NOT_ANSWERING);
  expect(field("Model ID")).toBeNull();
  await press("Refresh connection details");
  expect(line()).toBe(CHECKING);
  await act(async () => { settle(reads[1], "answers"); });
  expect(field("Model ID")).toBe("/models/current");
});

it.each<Outcome>(["answers", "fails"])("keeps the refreshed details when the read before the refresh %s late", async (outcome) => {
  await press("Refresh connection details");
  await act(async () => { settle(reads[1], "answers"); });
  expect(field("Model ID")).toBe("/models/current");
  await act(async () => { settle(reads[0], outcome); });
  expect(field("Model ID")).toBe("/models/current");
});

/** What can change under a read. */
const changes: Record<string, Partial<State>> = {
  "server id": { server: { ...running.server!, id: 3 } },
  endpoint: { server: { ...running.server!, config: { ...config, port: 9000 } } },
  // The process exited; the last poll still says a server answers there.
  phase: { server: { ...running.server!, phase: "stopped", pid: null } },
  engine: { platform: { os: "macos", engine: "llamacpp" } },
  "status epoch": { statusEpoch: 1 },
};
const cases = Object.keys(changes).flatMap((change) => (["answers", "fails"] as const).map((outcome) => [change, outcome] as const));

it.each(cases)("shows nothing from a read whose %s changed before it %s", async (change, outcome) => {
  await act(async () => {
    drawing.held = [];
    useAppStore.setState(changes[change]);
    settle(reads[0], outcome);
    for (let turn = 0; turn < 10; turn += 1) await Promise.resolve();
    expect(drawing.held.length, "the change is not drawn yet").toBeGreaterThan(0);
    const draw = drawing.held;
    drawing.held = null;
    draw.forEach((run) => run());
  });
  expect(field("Model ID")).toBeNull();
  expect(container.textContent).not.toContain(NOT_ANSWERING);
  // Were the answer kept, it would show as soon as the panel is back where the read began.
  await act(async () => { useAppStore.setState(running); });
  expect(line()).toBe(CHECKING);
  expect(field("Model ID")).toBeNull();
  await act(async () => { settle(reads[reads.length - 1], "answers"); });
  expect(field("Model ID")).toBe("/models/current");
});

it.each(["server id", "status epoch"])("reads the model ID again after the %s changes", async (change) => {
  await act(async () => { settle(reads[0], "answers"); });
  expect(field("Model ID")).toBe("/models/current");
  await act(async () => { useAppStore.setState(changes[change]); });
  expect(reads).toHaveLength(2);
  expect(line()).toBe(CHECKING);
  expect(field("Model ID")).toBeNull();
});
