// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type AutostartStatus, type Decision, type EnvironmentInfo } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { Settings } from "./Settings";

// Unrelated IPC reads stay pending while the Settings view renders.
vi.mock("@tauri-apps/api/core", () => ({ invoke: () => new Promise(() => {}) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const paths = {
  models_dir: "/fixture/models",
  venv_path: null,
  llama_server_path: null,
  presets_path: "/fixture/presets.json",
  settings_path: "/fixture/settings.json",
};
const environment: EnvironmentInfo = { ...paths, app_version: "0.1.0", log_dir: "/fixture/logs", file_log: true };
const absent: AutostartStatus = {
  kind: "scheduledtask",
  installed: false,
  path: "ion Server (fixture)",
  label: "ion Server (fixture)",
  loaded: false,
  task_running: false,
  bound_preset_name: null,
  bound_preset_id: null,
  unit: null,
  conflict: null,
  file_wait_secs: 300,
  recovery: false,
  failed_exit_code: null,
};
/** Installed, and bound to another preset than the default, so Re-bind is offered too. */
const installed: AutostartStatus = { ...absent, installed: true, bound_preset_name: "Old", bound_preset_id: "old" };
const presets = {
  presets: [
    { id: "old", name: "Old" },
    { id: "new", name: "New" },
  ],
  default_id: "new",
} as unknown as Awaited<ReturnType<typeof api.listPresets>>;
const refusal: Decision = {
  outcome: "refuse", transient: false, blocks_save: false, headline: "This launch is refused.", findings: [], actions: [], working: [],
};
const NOTE = "Auto-start status could not be read. Refresh Settings to check it; no job was changed.";
const UNREAD = "The auto-start status could not be read.";
const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  root = createRoot(container);
  vi.spyOn(api, "getEnvironmentInfo").mockResolvedValue(environment);
  vi.spyOn(api, "getPaths").mockResolvedValue(paths);
  vi.spyOn(api, "listPresets").mockResolvedValue(presets);
});

afterEach(async () => {
  await act(async () => root.unmount());
  useAppStore.setState(initialStore);
  vi.restoreAllMocks();
});

const section = () => container.querySelector<HTMLElement>('[data-settings-section="autostart"]')!;
const buttons = () => Array.from(section().querySelectorAll("button"), (b) => b.textContent);
const button = (label: string) => Array.from(section().querySelectorAll("button")).find((b) => b.textContent === label)!;
const press = (label: string) => act(async () => { button(label).click(); });
/** The error beside the page's title. */
const pageError = () => container.querySelector("h1")!.parentElement!.querySelector('[role="alert"]');

/** Opens Settings and has an install refused by an answer that carries no service status. */
async function refuseUnread() {
  const status = vi.spyOn(api, "getAutostartStatus").mockResolvedValue(absent);
  vi.spyOn(api, "installAutostart").mockResolvedValue({ status: "refused", autostart: null, status_error: NOTE, decision: refusal });
  await act(async () => { root.render(<Settings />); });
  await press("Install");
  return status;
}

/** The refusal, its note and Refresh status show, and nothing that acts on a status ion does not know. */
function expectUnreadRefusal() {
  const text = section().textContent!;
  expect(text).toContain("This launch is refused.");
  expect(text).toContain(NOTE);
  expect(text).toContain(UNREAD);
  expect(text).not.toContain("Loading…");
  expect(text).not.toContain("Not installed");
  expect(buttons()).toEqual(["Refresh status"]);
  expect(section().querySelector("input")).toBeNull();
}

it("shows a refused install at once when the service status could not be read with it", async () => {
  await refuseUnread();

  expectUnreadRefusal();
  expect(button("Refresh status").disabled).toBe(false);
  expect(pageError()).toBeNull();
});

it("reads the status again on Refresh status, and offers Install once it is known", async () => {
  const status = await refuseUnread();
  let answer!: (status: AutostartStatus) => void;
  status.mockReturnValueOnce(new Promise((resolve) => { answer = resolve; }));
  await press("Refresh status");

  expect(status).toHaveBeenCalledTimes(2);
  expectUnreadRefusal();
  expect(button("Refresh status").disabled).toBe(true);

  await act(async () => { answer(absent); });
  expect(section().textContent).toContain("Not installed");
  expect(section().textContent).toContain("This launch is refused.");
  expect(section().textContent).not.toContain(UNREAD);
  expect(button("Install").disabled).toBe(false);
});

it("keeps the refusal and Refresh status when the status cannot be read again", async () => {
  const status = await refuseUnread();
  status.mockRejectedValue(new Error("no answer"));
  await press("Refresh status");

  expectUnreadRefusal();
  expect(button("Refresh status").disabled).toBe(false);
  expect(pageError()?.textContent).toContain("no answer");
});

it("keeps the refusal through a path change, while its status read is pending and when it fails", async () => {
  const status = await refuseUnread();
  let fail!: (error: Error) => void;
  status.mockReturnValueOnce(new Promise((_, reject) => { fail = reject; }));
  await act(async () => { useAppStore.getState().setPathsBusy(true); });
  expectUnreadRefusal();
  expect(button("Refresh status").disabled).toBe(true);

  await act(async () => { useAppStore.getState().setPathsBusy(false); });
  expect(status).toHaveBeenCalledTimes(2);
  expectUnreadRefusal();

  await act(async () => { fail(new Error("no answer")); });
  expectUnreadRefusal();
  expect(button("Refresh status").disabled).toBe(false);
});

it("says Loading, not that the status could not be read, until the first status read answers", async () => {
  let answer!: (status: AutostartStatus) => void;
  vi.spyOn(api, "getAutostartStatus").mockReturnValue(new Promise((resolve) => { answer = resolve; }));
  await act(async () => { root.render(<Settings />); });
  expect(section().textContent).toContain("Loading…");
  expect(section().textContent).not.toContain(UNREAD);

  await act(async () => { answer(absent); });
  expect(section().textContent).toContain("Not installed");
});

// The other actions answer with a status or fail; a failure keeps the status shown before it.
const failure = new Error("no answer");
const others: [string, () => void, () => Promise<void>][] = [
  ["Remove fails", () => vi.spyOn(api, "uninstallAutostart").mockRejectedValue(failure), () => press("Remove")],
  ["the restart choice fails", () => vi.spyOn(api, "setAutostartRecovery").mockRejectedValue(failure),
    () => act(async () => { section().querySelector("input")!.click(); })],
  ["the read after a re-bind fails", () => {
    vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
    vi.mocked(api.getAutostartStatus).mockRejectedValue(failure);
  }, () => press("Re-bind to default")],
  ["Refresh status fails", () => vi.mocked(api.getAutostartStatus).mockRejectedValue(failure), () => press("Refresh status")],
  ["the read after a path change fails", () => vi.mocked(api.getAutostartStatus).mockRejectedValue(failure), async () => {
    await act(async () => { useAppStore.getState().setPathsBusy(true); });
    await act(async () => { useAppStore.getState().setPathsBusy(false); });
  }],
];
it.each(others)("keeps the known status and its controls when %s", async (_, arrange, run) => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(installed);
  await act(async () => { root.render(<Settings />); });
  arrange();
  await run();

  expect(pageError()?.textContent).toContain("no answer");
  expect(section().textContent).toContain("Bound to preset: Old");
  expect(section().textContent).not.toContain("Loading…");
  expect(section().textContent).not.toContain(UNREAD);
  expect(button("Refresh status").disabled).toBe(false);
});
