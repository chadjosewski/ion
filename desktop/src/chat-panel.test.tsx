// @vitest-environment jsdom
// A running MLX server's chat client connection on a running card with tabs: one of Fit check's
// panels, after the decisions and the restart preview. Each click on Connect a chat client shows it,
// whichever panel the picker showed; a refusal or a restart preview that comes later shows first.
import { act, useRef, useState, type JSX } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type LaunchCheck, type ServerConfig } from "./api/tauri";
import { RESTART_CONTEXT } from "./components/DecisionPanel";
import { chatClicked, TopCardView, type RunningServer, type ServerTab, type TopCardViewProps } from "./components/home/TopCard";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const config: ServerConfig = { model_path: "/m/qwen-4bit", host: "127.0.0.1", port: 8080, extensions: {} };
const running: RunningServer = { owner: "managed", model: "qwen-4bit", endpoint: "127.0.0.1:8080", context: null, engine: "mlx", keyStatus: null, phase: "ready" };
const view = { kind: "fits" as const, text: "", context: null, rechecking: false, pending: false, checkedAt: null };
const refusal: LaunchCheck = {
  outcome: "refuse", transient: false, blocks_save: false, headline: "Needs more memory.", findings: [], working: [],
  actions: [{ label: "Use 8,192 tokens and recheck", patch: [{ field: "ctx_size", value: 8192 }] }],
};

/** What a test changes from outside: the card's decision, its restart preview, a remount, and the running server. */
let outer: { decision(d: LaunchCheck | null): void; restart(on: boolean): void; remount(): void; server(id: number): void };

/** The running card as the container holds it: the open tab, the chat clicks and how many of them
 *  Fit check has shown are state that outlives the card's own remount. */
function Card({ restart: initialRestart = true }: { restart?: boolean }): JSX.Element {
  const [tab, setTab] = useState<ServerTab>("basics");
  const [chat, setChat] = useState<{ id: number; clicks: number } | null>(null);
  const [server, setServer] = useState(1);
  const seen = useRef(0);
  const [decision, setDecision] = useState<LaunchCheck | null>(null);
  const [restart, setRestart] = useState(initialRestart);
  const [generation, setGeneration] = useState(0);
  outer = { decision: setDecision, restart: setRestart, remount: () => { setGeneration((g) => g + 1); setTab("basics"); }, server: setServer };
  const props: TopCardViewProps = {
    card: { kind: "running", owner: "managed", rowId: "setup:p1", config, setupName: "qwen" }, kind: "preset", view, decision, canStart: true,
    format: "MLX", badge: null, fields: { basics: <div>BASICS</div>, runtime: null, generation: null, placement: null }, restart: restart ? <div>RESTART</div> : undefined,
    // As the container: a refusal beside the restart preview is about the restart.
    context: restart && decision ? RESTART_CONTEXT : undefined,
    tab, onTab: setTab, menu: [], running, switchCheck: null, stopping: null, previous: null,
    chatShown: chat?.id === server ? chat.clicks : 0, chatSeen: seen, onChat: () => setChat((c) => chatClicked(c, server)),
    onStart() {}, onStop() {}, onRecheck() {}, onAction() {}, onStartPrevious() {}, onUpdate() {}, onCreate() {}, onCopyKey() {}, onClearSelection() {},
  };
  return <TopCardView key={generation} {...props} />;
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
const shown = () => picker()!.selectedOptions[0].textContent;
const details = () => container.querySelector('[data-tab="fit"] section[aria-label="Chat client connection"]');
const refusalPanel = () => container.querySelector('[data-tab="fit"] [data-decision-panel]');
const fitOpen = () => container.querySelector('[role="tab"][aria-selected="true"]')?.textContent === "Fit check";
const choose = async (value: string) => {
  await act(async () => {
    const select = picker()!;
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(select, value);
    select.dispatchEvent(new Event("change", { bubbles: true }));
  });
};
const toTab = async (label: string) => click([...container.querySelectorAll('[role="tab"]')].find((t) => t.textContent === label)!);

it("shows the connection details in Fit check on the first click, behind the restart preview, and again after the picker moved on", async () => {
  await act(async () => { root.render(<Card />); });
  expect(details()).toBeNull();
  // Fit check was never opened: the click opens it on the details, the restart preview staying first.
  await click(connect());
  expect(fitOpen()).toBe(true);
  expect([...picker()!.options].map((o) => o.textContent)).toEqual(["Panel 1 of 2: If you restart the server now", "Panel 2 of 2: Chat client connection"]);
  expect(shown()).toBe("Panel 2 of 2: Chat client connection");
  expect(details()).not.toBeNull();
  // Another panel, then another tab: a click on the button shows the details again, not the other panel.
  await choose("0");
  expect(details()).toBeNull();
  await toTab("Basics");
  await click(connect());
  expect(fitOpen()).toBe(true);
  expect(shown()).toBe("Panel 2 of 2: Chat client connection");
  expect(details()).not.toBeNull();
  // The details sit in the tab, not above it: the only thing above the tabs is the button.
  expect(container.querySelector('section[aria-label="Running server"] > section[aria-label="Chat client connection"]')).toBeNull();
});

it("shows a refusal that comes after the details were opened first, with its actions, and keeps the details one pick away", async () => {
  await act(async () => { root.render(<Card restart={false} />); });
  await click(connect());
  expect(details()).not.toBeNull();
  await act(async () => { outer.decision(refusal); });
  expect(shown()).toBe("Panel 1 of 2: This configuration");
  expect(refusalPanel()?.textContent).toContain("Needs more memory.");
  expect(refusalPanel()?.textContent).toContain("Use 8,192 tokens and recheck");
  expect(details()).toBeNull();
  expect([...picker()!.options].map((o) => o.textContent)).toContain("Panel 2 of 2: Chat client connection");
  // A click on the button still shows the details.
  await click(connect());
  expect(shown()).toBe("Panel 2 of 2: Chat client connection");
  expect(details()).not.toBeNull();
});

it("shows a restart preview that comes after the details were opened first", async () => {
  await act(async () => { root.render(<Card restart={false} />); });
  await click(connect());
  expect(details()).not.toBeNull();
  await act(async () => { outer.restart(true); });
  expect(shown()).toBe("Panel 1 of 2: If you restart the server now");
  expect(container.querySelector('[data-tab="fit"]')!.textContent).toContain("RESTART");
  expect(details()).toBeNull();
});

it("does not show the details again when the card mounts anew without a click", async () => {
  await act(async () => { root.render(<Card />); });
  await click(connect());
  expect(details()).not.toBeNull();
  // The card mounts anew (another row was shown, then the running server again) and Fit check opens:
  // the restart preview shows first; the details are still one pick away.
  await act(async () => { outer.remount(); });
  await toTab("Fit check");
  expect(shown()).toBe("Panel 1 of 2: If you restart the server now");
  expect(details()).toBeNull();
  await click(connect());
  expect(shown()).toBe("Panel 2 of 2: Chat client connection");
});

it("shows a restart's refusal first when it comes after the details, though it bears the restart preview's name", async () => {
  await act(async () => { root.render(<Card />); });
  await click(connect());
  expect(shown()).toBe("Panel 2 of 2: Chat client connection");
  await act(async () => { outer.decision(refusal); });
  expect(picker()!.value).toBe("0");
  expect(refusalPanel()?.textContent).toContain("Needs more memory.");
  expect(refusalPanel()?.textContent).toContain("Use 8,192 tokens and recheck");
  expect(details()).toBeNull();
  expect([...picker()!.options].map((o) => o.textContent)).toEqual([
    "Panel 1 of 3: If you restart the server now", "Panel 2 of 3: If you restart the server now", "Panel 3 of 3: Chat client connection",
  ]);
});

it("shows a new server's details on its first click, without a remount", async () => {
  await act(async () => { root.render(<Card />); });
  await click(connect());
  expect(details()).not.toBeNull();
  await choose("0");
  // Another server under the same card: its details wait for its own first click.
  await act(async () => { outer.server(2); });
  expect(details()).toBeNull();
  expect(picker()).toBeNull();
  await toTab("Basics");
  await click(connect());
  expect(fitOpen()).toBe(true);
  expect(shown()).toBe("Panel 2 of 2: Chat client connection");
  expect(details()).not.toBeNull();
});
