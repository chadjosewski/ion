// @vitest-environment jsdom
// A server whose end ion could not confirm: Home says so, and Stop can be used again.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { api, events, type ExitEvent, type LaunchCheck, type ServerState } from "./api/tauri";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("./pages/Doctor", () => ({ Doctor: () => <p>Doctor page</p> }));
vi.mock("./pages/Settings", () => ({ Settings: () => <p>Settings page</p> }));

const UNCONFIRMED = "ion could not confirm that the server process (pid 42) has ended: example. Choose Stop to try again.";
const pending: ServerState = {
  id: 3, phase: "stopping", pid: 42, stop_error: UNCONFIRMED,
  config: { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080 },
};

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let exitHandlers: ((event: ExitEvent) => void)[];
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  exitHandlers = [];
  vi.spyOn(api, "getPlatformInfo").mockResolvedValue({ os: "windows", engine: "llamacpp" });
  vi.spyOn(api, "getServerState").mockResolvedValue(pending);
  vi.spyOn(api, "serverLog").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null });
  vi.spyOn(api, "listAllModels").mockResolvedValue(["a.gguf", "b.gguf"].map((name) => ({ name, path: `/m/${name}`, size_bytes: 1, context_length: null })));
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockImplementation(async (handler) => { exitHandlers.push(handler); return () => {}; });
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
const exit = () => act(async () => exitHandlers.forEach((handler) => handler({ id: 3, code: 1, signal: null, message: "exited with code 1" })));
const stop = () => [...container.querySelectorAll("button")].find((b) => b.textContent === "Stop")!;

it("shows the unconfirmed stop, takes Stop again and forgets it once the server has ended", async () => {
  const stopServer = vi.spyOn(api, "stopServer").mockRejectedValue(UNCONFIRMED);
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  expect(container.textContent).toContain(UNCONFIRMED);
  expect(container.textContent).toContain("Stop not confirmed · a.gguf");

  // Each click asks again; a failure keeps the state and the button.
  for (const calls of [1, 2]) {
    expect(stop().disabled).toBe(false);
    await act(async () => stop().click());
    await flush();
    expect(stopServer).toHaveBeenCalledTimes(calls);
    expect(stopServer).toHaveBeenLastCalledWith(3);
    expect(container.textContent).toContain(UNCONFIRMED);
  }

  await exit();
  await flush();
  expect(container.textContent).not.toContain("could not confirm");
  expect(container.textContent).toContain("Server stopped · not listening");
});

it("forgets the failed Stop of the strip on another model's card too", async () => {
  vi.spyOn(api, "stopServer").mockRejectedValue(UNCONFIRMED);
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  const row = [...container.querySelectorAll("button")].find((b) => b.textContent?.includes("b.gguf"))!;
  await act(async () => row.click());
  await flush();
  expect(container.querySelector('[aria-label="Top card"]')!.textContent).toContain("Running: a.gguf");
  await act(async () => stop().click());
  await flush();
  expect(container.textContent).toContain(UNCONFIRMED);

  await exit();
  await flush();
  expect(container.querySelector('[aria-label="Top card"]')!.textContent).toContain("b.gguf");
  expect(container.textContent).not.toContain("could not confirm");
});

const ready: ServerState = { ...pending, phase: "ready", stop_error: null };
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], applied: [] } as unknown as LaunchCheck;
const topCard = () => container.querySelector('[aria-label="Top card"]')!;
const button = (text: string) => [...container.querySelectorAll("button")].find((b) => b.textContent === text)!;

/** Opens b.gguf's card while a.gguf's server runs, and waits until it can switch. */
async function openOther() {
  vi.mocked(api.getServerState).mockResolvedValue(ready);
  vi.mocked(api.checkLaunch).mockResolvedValue(admit);
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  await act(async () => [...container.querySelectorAll("button")].find((b) => b.textContent?.includes("b.gguf"))!.click());
  await vi.waitFor(async () => { await flush(); expect(button("Switch to this").disabled).toBe(false); }, 5000);
}

it("forgets a switch's failed stop once that server has ended", async () => {
  await openOther();
  vi.spyOn(api, "stopServer").mockRejectedValue(UNCONFIRMED);
  const start = vi.spyOn(api, "startServer");
  await act(async () => button("Switch to this").click());
  await vi.waitFor(async () => { await flush(); expect(topCard().textContent).toContain("nothing was started"); }, 5000);
  expect(start).not.toHaveBeenCalled();
  // An older server's late exit says nothing about this one.
  await act(async () => { useAppStore.getState().applyServerExit({ id: 2, code: 0, signal: null, message: "exited with code 0" }); });
  expect(topCard().textContent).toContain("nothing was started");
  await exit();
  await flush();
  expect(topCard().textContent).not.toContain("could not confirm");
});

for (const control of ["Switch to this", "Stop"]) {
  it(`keeps no failed stop of a server that has already ended (${control})`, async () => {
    await openOther();
    const stopServer = vi.spyOn(api, "stopServer").mockImplementation(async () => {
      exitHandlers.forEach((handler) => handler({ id: 3, code: 1, signal: null, message: "exited with code 1" }));
      throw UNCONFIRMED;
    });
    await act(async () => button(control).click());
    await vi.waitFor(async () => { await flush(); expect(stopServer).toHaveBeenCalled(); expect(useAppStore.getState().serverBusy).toBe(false); }, 5000);
    expect(container.textContent).not.toContain("could not confirm");
  });
}

it("leaves a newer, unrelated error when the server ends late", async () => {
  await openOther();
  vi.spyOn(api, "stopServer").mockRejectedValue(UNCONFIRMED);
  await act(async () => button("Stop").click());
  await flush();
  expect(topCard().textContent).toContain(UNCONFIRMED);
  await act(async () => { useAppStore.getState().patchStartOutcome({ error: "ion could not save this preset." }); });
  await exit();
  await flush();
  expect(topCard().textContent).toContain("ion could not save this preset.");
});
