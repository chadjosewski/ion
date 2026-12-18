// @vitest-environment jsdom
// A running MLX server's chat client connection on a running card with tabs: Fit check's first
// panel, which each click on Connect a chat client shows again, whichever panel the picker showed.
import { act, useState, type JSX } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type ServerConfig } from "./api/tauri";
import { TopCardView, type RunningServer, type ServerTab, type TopCardViewProps } from "./components/home/TopCard";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const config: ServerConfig = { model_path: "/m/qwen-4bit", host: "127.0.0.1", port: 8080, extensions: {} };
const running: RunningServer = { owner: "managed", model: "qwen-4bit", endpoint: "127.0.0.1:8080", context: null, engine: "mlx", keyStatus: null, phase: "ready" };
const view = { kind: "fits" as const, text: "", context: null, rechecking: false, pending: false, checkedAt: null };

/** The running card as the container holds it: the open tab and the chat clicks are state. */
function Card(): JSX.Element {
  const [tab, setTab] = useState<ServerTab>("basics");
  const [clicks, setClicks] = useState(0);
  const props: TopCardViewProps = {
    card: { kind: "running", owner: "managed", rowId: "setup:p1", config, setupName: "qwen" }, kind: "preset", view, decision: null, canStart: true,
    format: "MLX", badge: null, fields: { basics: <div>BASICS</div>, runtime: null, generation: null, placement: null }, restart: <div>RESTART</div>,
    tab, onTab: setTab, menu: [], running, switchCheck: null, stopping: null, previous: null, chatShown: clicks, onChat: () => setClicks((n) => n + 1),
    onStart() {}, onStop() {}, onRecheck() {}, onAction() {}, onStartPrevious() {}, onUpdate() {}, onCreate() {}, onCopyKey() {}, onClearSelection() {},
  };
  return <TopCardView {...props} />;
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: true, endpoint: "127.0.0.1:8080", model_id: "qwen-4bit", autostart: null });
  useAppStore.setState({
    platform: { os: "macos", engine: "mlx" },
    server: { id: 1, phase: "ready", config, pid: 1, stop_error: null },
    serverStatus: { running: true, endpoint: "127.0.0.1:8080", model_id: "qwen-4bit", autostart: null },
  });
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

const click = async (element: Element) => { await act(async () => { (element as HTMLElement).click(); }); };
const connect = () => [...container.querySelectorAll("button")].find((b) => b.textContent === "Connect a chat client")!;
const picker = () => container.querySelector<HTMLSelectElement>('[data-tab="fit"] select[aria-label="Panel shown"]');
const details = () => container.querySelector('[data-tab="fit"] section[aria-label="Chat client connection"]');

it("shows the connection details in Fit check, and shows them again after the picker moved on", async () => {
  await act(async () => { root.render(<Card />); });
  expect(details()).toBeNull();
  await click(connect());
  // Fit check opens on the details, the first of its panels.
  expect(container.querySelector('[role="tab"][aria-selected="true"]')?.textContent).toBe("Fit check");
  expect(picker()!.value).toBe("0");
  expect(details()).not.toBeNull();
  // Another panel, then another tab: a click on the button shows the details again, not the other panel.
  await act(async () => {
    const select = picker()!;
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(select, "1");
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(details()).toBeNull();
  await click([...container.querySelectorAll('[role="tab"]')].find((t) => t.textContent === "Basics")!);
  await click(connect());
  expect(container.querySelector('[role="tab"][aria-selected="true"]')?.textContent).toBe("Fit check");
  expect(picker()!.value).toBe("0");
  expect(details()).not.toBeNull();
  // The details sit in the tab, not above it: the only thing above the tabs is the button.
  expect(container.querySelector('section[aria-label="Running server"] > section[aria-label="Chat client connection"]')).toBeNull();
});
