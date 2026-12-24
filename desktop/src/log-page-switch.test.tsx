// @vitest-environment jsdom
// Home stays mounted, hidden, while Doctor or Settings shows: the server log that was following its
// newest line shows it again when Home comes back, though lines came while it was hidden.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { api, events } from "./api/tauri";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("./pages/Doctor", () => ({ Doctor: () => <p>Doctor page</p> }));
vi.mock("./pages/Settings", () => ({ Settings: () => <p>Settings page</p> }));

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "getPlatformInfo").mockResolvedValue({ os: "windows", engine: "llamacpp" });
  vi.spyOn(api, "getServerState").mockResolvedValue(previous.server);
  vi.spyOn(api, "serverLog").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null });
  vi.spyOn(api, "listAllModels").mockResolvedValue([]);
  vi.spyOn(api, "listPresets").mockResolvedValue({ presets: [], default_id: null, last_used: null });
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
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
const line = (ts: number) => ({ ts, stream: "stderr" as const, message: `line ${ts}` });

/** The server log's body, laid out as a browser would: under a hidden page it has no layout box, so
 *  its heights and offset read 0 and offset writes are lost, and its offset comes back when it shows.
 *  Its lines are 100 px each in a box 300 px high. */
function logBody(): HTMLElement {
  const toggle = [...container.querySelectorAll("button")].find((b) => b.textContent?.includes("Server log"))!;
  const body = toggle.closest("section")!.querySelector<HTMLElement>(".scroll-shown")!;
  const hidden = () => body.closest("[hidden]") !== null;
  let top = 0;
  Object.defineProperty(body, "scrollHeight", { configurable: true, get: () => (hidden() ? 0 : useAppStore.getState().logs.length * 100) });
  Object.defineProperty(body, "clientHeight", { configurable: true, get: () => (hidden() ? 0 : 300) });
  Object.defineProperty(body, "scrollTop", {
    configurable: true,
    get: () => (hidden() ? 0 : top),
    set: (value: number) => { if (!hidden()) top = value; },
  });
  return body;
}

it("the log is at its newest line after Settings and back", async () => {
  await act(async () => root.render(<App />));
  await flush();
  await flush();
  await act(async () => { useAppStore.setState({ logs: Array.from({ length: 10 }, (_, i) => line(i)) as never }); });
  const body = logBody();
  // At its end, following.
  await act(async () => {
    body.scrollTop = 1000;
    body.dispatchEvent(new Event("scroll", { bubbles: true }));
  });

  await act(async () => { useAppStore.getState().setPage("settings"); });
  await flush();
  expect(container.querySelector<HTMLElement>("[data-page='home']")!.hidden).toBe(true);
  await act(async () => { useAppStore.setState((s) => ({ logs: [...s.logs, line(10), line(11)] as never })); });
  await act(async () => { useAppStore.getState().setPage("home"); });
  await flush();

  expect(body.scrollHeight).toBe(1200);
  expect(body.scrollTop).toBe(1200);
});
