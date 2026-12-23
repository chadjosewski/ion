// @vitest-environment jsdom
// A server whose readiness checks ended without an answer: Home says readiness is unknown, Retry checks the
// same server again (never a new start), Stop still ends it, and the store keeps the newest checks.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { LogWindow } from "./pages/LogWindow";
import { api, type ServerState } from "./api/tauri";
import { useAppStore } from "./store/appStore";

// Handlers by event name, as Tauri delivers them: a test sends an event by its name, so the name in
// tauri.ts and the subscriptions in App and the log window are under test.
const listeners = vi.hoisted(() => new Map<string, ((event: { payload: unknown }) => void)[]>());
vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, handler: (event: { payload: unknown }) => void) => {
    listeners.set(name, [...(listeners.get(name) ?? []), handler]);
    return () => listeners.set(name, (listeners.get(name) ?? []).filter((h) => h !== handler));
  },
}));
vi.mock("./pages/Doctor", () => ({ Doctor: () => <p>Doctor page</p> }));
vi.mock("./pages/Settings", () => ({ Settings: () => <p>Settings page</p> }));

const starting: ServerState = {
  id: 3, phase: "starting", pid: 42, stop_error: null,
  config: { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080 },
};
const unknown: ServerState = { ...starting, readiness: { attempt: 1, unknown: "deadline" } };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  listeners.clear();
  vi.spyOn(api, "getPlatformInfo").mockResolvedValue({ os: "windows", engine: "llamacpp" });
  vi.spyOn(api, "getServerState").mockResolvedValue(unknown);
  vi.spyOn(api, "serverLog").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null });
  vi.spyOn(api, "listAllModels").mockResolvedValue(["a.gguf"].map((name) => ({ name, path: `/m/${name}`, size_bytes: 1, context_length: null })));
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  useAppStore.setState({ page: "home", serverBusy: false, pathsBusy: false });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
const button = (text: string) => [...container.querySelectorAll("button")].find((b) => b.textContent === text);
const send = (name: string, state: ServerState) => act(async () => (listeners.get(name) ?? []).forEach((handler) => handler({ payload: state })));

async function open() {
  await act(async () => root.render(<App />));
  await flush();
  await flush();
}

it("shows unknown readiness with Retry and Stop, and Retry checks the same server again", async () => {
  let answer: () => void = () => {};
  const recheck = vi.spyOn(api, "recheckServerReadiness").mockImplementation(() => new Promise<void>((resolve) => { answer = resolve; }));
  const start = vi.spyOn(api, "startServer");
  await open();
  expect(container.textContent).toContain("Readiness unknown · a.gguf");
  expect(container.textContent).toContain("ion stopped checking after 30 minutes");
  expect(container.textContent).not.toContain("Loading model");
  expect(button("Stop")).toBeDefined();

  await act(async () => button("Retry")!.click());
  expect(button("Retry")!.disabled).toBe(true);
  await act(async () => button("Retry")!.click());
  expect(recheck).toHaveBeenCalledTimes(1);
  expect(recheck).toHaveBeenLastCalledWith(3);
  await act(async () => answer());
  await flush();

  // The Retry's checks run, then the server answers.
  await send("server://readiness", { ...starting, readiness: { attempt: 2, unknown: null } });
  expect(container.textContent).toContain("Starting · a.gguf");
  expect(button("Retry")).toBeUndefined();
  await send("server://ready", { ...starting, phase: "ready" });
  expect(container.textContent).toContain("Running · a.gguf");
  expect(start).not.toHaveBeenCalled();
});

it("shows unknown readiness when server://readiness reaches an open window", async () => {
  vi.mocked(api.getServerState).mockResolvedValue(starting);
  await open();
  expect(container.textContent).toContain("Loading model");
  await send("server://readiness", unknown);
  expect(container.textContent).toContain("Readiness unknown · a.gguf");
  expect(container.textContent).not.toContain("Loading model");
  expect(button("Retry")).toBeDefined();
});

it("keeps the log window's server state on server://readiness", async () => {
  vi.mocked(api.getServerState).mockResolvedValue(starting);
  await act(async () => root.render(<LogWindow />));
  await flush();
  await flush();
  expect(useAppStore.getState().server.readiness ?? null).toBeNull();
  await send("server://readiness", unknown);
  expect(useAppStore.getState().server.readiness).toEqual({ attempt: 1, unknown: "deadline" });
});

it("stops a server whose readiness is unknown", async () => {
  const stop = vi.spyOn(api, "stopServer").mockResolvedValue(undefined);
  await open();
  await act(async () => button("Stop")!.click());
  await flush();
  expect(stop).toHaveBeenCalledWith(3);
});

it("shows a refused Retry inline, with no window.confirm", async () => {
  const confirm = vi.fn(() => true);
  vi.stubGlobal("confirm", confirm);
  vi.spyOn(api, "recheckServerReadiness").mockRejectedValue({
    error: { code: "conflict", message: "This server's readiness is not waiting for a Retry.", retryable: true },
  });
  await open();
  await act(async () => button("Retry")!.click());
  await flush();
  const note = [...container.querySelectorAll("[data-notice]")].find((n) => n.textContent?.includes("not waiting for a Retry"));
  expect(note).toBeDefined();
  expect(note!.innerHTML).toContain("text-orange-300");
  expect(note!.innerHTML).not.toContain("rose-");
  expect(confirm).not.toHaveBeenCalled();
  vi.unstubAllGlobals();
  // the note answers that Retry only: newer checks that end unknown again do not keep it
  await send("server://readiness", { ...starting, readiness: { attempt: 2, unknown: null } });
  await send("server://readiness", { ...starting, readiness: { attempt: 2, unknown: "deadline" } });
  expect(container.textContent).toContain("Readiness unknown · a.gguf");
  expect(container.textContent).not.toContain("not waiting for a Retry");
});

it("shows a Retry that fails for another reason as an error, not a note", async () => {
  vi.spyOn(api, "recheckServerReadiness").mockRejectedValue({
    error: { code: "internal", message: "The server slot could not be read.", retryable: false },
  });
  await open();
  await act(async () => button("Retry")!.click());
  await flush();
  expect(container.textContent).toContain("The server slot could not be read.");
  const notices = [...container.querySelectorAll("[data-notice]")];
  expect(notices.some((n) => n.textContent?.startsWith("Retry"))).toBe(false);
  expect(container.innerHTML).toMatch(/rose-[^"]*"[^>]*>[^<]*The server slot could not be read\./);
});

it("keeps the newest readiness checks of a starting server", () => {
  const store = useAppStore.getState();
  store.applyServerState({ ...starting, readiness: { attempt: 2, unknown: null } });
  expect(useAppStore.getState().applyServerState(unknown)).toBe(false);
  expect(useAppStore.getState().server.readiness).toEqual({ attempt: 2, unknown: null });
  expect(useAppStore.getState().applyServerState(starting)).toBe(false);
  expect(useAppStore.getState().applyServerState({ ...starting, readiness: { attempt: 2, unknown: "deadline" } })).toBe(true);
  expect(useAppStore.getState().server.readiness).toEqual({ attempt: 2, unknown: "deadline" });
  expect(useAppStore.getState().applyServerState({ ...starting, phase: "ready" })).toBe(true);
});
