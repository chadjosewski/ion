// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type AutostartInstall, type AutostartStatus, type Decision, type EnvironmentInfo, type PresetRemoval, type UnitState } from "../api/tauri";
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
const task: AutostartStatus = {
  kind: "scheduledtask",
  installed: true,
  path: "ion Server (fixture)",
  label: "ion Server (fixture)",
  loaded: false,
  task_running: false,
  bound_preset_name: "New",
  bound_preset_id: "new",
  unit: null,
  conflict: null,
  file_wait_secs: 300,
  recovery: true,
  failed_exit_code: null,
};
const presets = {
  presets: [
    { id: "old", name: "Old" },
    { id: "new", name: "New" },
  ],
  default_id: "new",
} as unknown as Awaited<ReturnType<typeof api.listPresets>>;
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

const badge = () =>
  Array.from(container.querySelectorAll("span")).find((span) => span.className.includes("uppercase"))?.textContent;

it("shows a scheduled task whose last run failed as failed, not as not running", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, failed_exit_code: 1 });
  await act(async () => { root.render(<Settings />); });

  expect(badge()).toBe("failed (exit 1)");
  expect(container.textContent).toContain("The last auto-start run failed (exit code 1)");
});

it("keeps not running for a task that stopped normally or never ran", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(task);
  await act(async () => { root.render(<Settings />); });

  expect(badge()).toBe("not running");
  expect(container.textContent).not.toContain("failed");
});

it("shows running over an earlier failure", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, kind: "launchagent", task_running: true, failed_exit_code: 1 });
  await act(async () => { root.render(<Settings />); });

  expect(badge()).toBe("running");
});

it("re-binds an installed auto-start to the saved default from the mismatch warning", async () => {
  const status = vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "Old", bound_preset_id: "old" });
  const rebind = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({
    rebound: false,
    note: "Auto-start still launches the previous default. Choose Stop task in Settings first.",
  });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain('Auto-start is bound to "Old" but the default preset is now "New"');
  expect(container.textContent).not.toContain("Remove and re-install");
  const button = Array.from(container.querySelectorAll("button")).find((b) => b.textContent === "Re-bind to default");
  expect(button).toBeDefined();
  await act(async () => { button!.click(); });

  expect(rebind).toHaveBeenCalledWith("new");
  expect(status).toHaveBeenCalledTimes(2);
  expect(container.textContent).toContain("Choose Stop task in Settings first.");
});

it("says a run refused before start (exit 6) stays refused, without promising a serve", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, failed_exit_code: 6 });
  await act(async () => { root.render(<Settings />); });

  expect(badge()).toBe("failed (exit 6)");
  expect(container.textContent).toContain("A launch policy refused the last auto-start run before it started (exit code 6)");
  expect(container.textContent).toContain("Fit check");
  expect(container.textContent).not.toContain("until your next sign-in");
  const note = Array.from(container.querySelectorAll("[data-full-text]")).find((el) => el.textContent?.includes("exit code 6"));
  expect(note?.textContent).not.toMatch(/\b(?:starts|serves|next sign-in)\b/);
});

it("says a run a launch policy stopped (exit 7) stays refused, without promising the next sign-in serves", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, failed_exit_code: 7 });
  await act(async () => { root.render(<Settings />); });

  expect(badge()).toBe("failed (exit 7)");
  expect(container.textContent).toContain("A launch policy stopped the last auto-start run (exit code 7)");
  expect(container.textContent).toContain("Fit check");
  expect(container.textContent).not.toContain("until your next sign-in");
});

for (const [button, call] of [["Stop task", "stopAutostartServer"], ["Refresh status", "getAutostartStatus"]] as const) {
  it(`clears the re-bind note on ${button}`, async () => {
    vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "Old", bound_preset_id: "old" });
    vi.spyOn(api, "setDefaultPreset").mockResolvedValue({
      rebound: false,
      note: "Auto-start still launches the previous default. Choose Stop task in Settings first.",
    });
    vi.spyOn(api, "stopAutostartServer").mockResolvedValue(undefined);
    await act(async () => { root.render(<Settings />); });
    const click = async (label: string) => {
      const target = Array.from(container.querySelectorAll("button")).find((b) => b.textContent === label)!;
      await act(async () => { target.click(); });
    };
    await click("Re-bind to default");
    expect(container.textContent).toContain("Choose Stop task in Settings first.");

    await click(button);
    expect(vi.mocked(api[call])).toHaveBeenCalled();
    expect(container.textContent).not.toContain("Choose Stop task in Settings first.");
  });
}

it("offers no re-bind while the bound preset is the default", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(task);
  await act(async () => { root.render(<Settings />); });

  expect(Array.from(container.querySelectorAll("button")).some((b) => b.textContent === "Re-bind to default")).toBe(false);
});

const rebindOffered = () => Array.from(container.querySelectorAll("button")).some((b) => b.textContent === "Re-bind to default");
const renamed = {
  presets: [
    { id: "old", name: "Old" },
    { id: "new", name: "Renamed" },
  ],
  default_id: "new",
} as unknown as Awaited<ReturnType<typeof api.listPresets>>;

it("sees a renamed default as still bound: no mismatch and no re-bind while the ids match", async () => {
  vi.mocked(api.listPresets).mockResolvedValue(renamed);
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "New", bound_preset_id: "new" });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).not.toContain("Auto-start is bound to");
  expect(rebindOffered()).toBe(false);
});

it("names the bound preset by its current name, not the name stored when it was bound", async () => {
  vi.mocked(api.listPresets).mockResolvedValue(renamed);
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "New", bound_preset_id: "new" });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Bound to preset: Renamed");
  expect(container.textContent).not.toContain("Bound to preset: New");
});

it("falls back to the stored name when no preset has the bound id, or the status carries none", async () => {
  vi.mocked(api.listPresets).mockResolvedValue(renamed);
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "Gone", bound_preset_id: "deleted" });
  await act(async () => { root.render(<Settings />); });
  expect(container.textContent).toContain("Bound to preset: Gone");

  await act(async () => root.unmount());
  root = createRoot(container);
  vi.mocked(api.getAutostartStatus).mockResolvedValue({ ...task, bound_preset_name: "New", bound_preset_id: null });
  await act(async () => { root.render(<Settings />); });
  expect(container.textContent).toContain("Bound to preset: New");
});

it("offers a re-bind when the bound id is another preset's, even under the default's name, and names it by its current name", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "New", bound_preset_id: "old" });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Bound to preset: Old");
  expect(container.textContent).toContain('Auto-start is bound to "Old" but the default preset is now "New".');
  expect(container.textContent).not.toContain("another preset named");
  expect(rebindOffered()).toBe(true);
});

it("says another preset shares the default's name when the bound preset's current name is the default's", async () => {
  vi.mocked(api.listPresets).mockResolvedValue({
    presets: [
      { id: "old", name: "New" },
      { id: "new", name: "New" },
    ],
    default_id: "new",
  } as unknown as Awaited<ReturnType<typeof api.listPresets>>);
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "Old", bound_preset_id: "old" });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("Bound to preset: New");
  expect(container.textContent).toContain('Auto-start is bound to another preset named "New", not the default.');
  expect(rebindOffered()).toBe(true);
});

it("compares by name when the status carries no bound id (an older binding)", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_name: "Old", bound_preset_id: null });
  await act(async () => { root.render(<Settings />); });
  expect(rebindOffered()).toBe(true);

  await act(async () => root.unmount());
  root = createRoot(container);
  vi.mocked(api.getAutostartStatus).mockResolvedValue({ ...task, bound_preset_name: "New", bound_preset_id: null });
  await act(async () => { root.render(<Settings />); });
  expect(rebindOffered()).toBe(false);
});

const buttonsNamed = (label: string) => Array.from(container.querySelectorAll("button")).filter((b) => b.textContent === label);
const press = async (button: HTMLButtonElement) => { await act(async () => { button.click(); }); };
const orphan = { ...task, bound_preset_name: "Gone", bound_preset_id: "deleted" };
const ORPHAN = 'Auto-start is bound to "Gone", a preset that no longer exists, so it will not start a server.';

it("says auto-start is bound to a deleted preset, and re-binds it to the default", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValueOnce(orphan).mockResolvedValue(task);
  const rebind = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain(ORPHAN);
  expect(container.textContent).not.toContain("but the default preset is now");
  expect(buttonsNamed("Re-bind to default")).toHaveLength(1);
  await press(buttonsNamed("Re-bind to default")[0]);
  expect(rebind).toHaveBeenCalledWith("new");
  expect(container.textContent).not.toContain(ORPHAN);
});

it("offers only Remove for a deleted preset when there is no default", async () => {
  vi.mocked(api.listPresets).mockResolvedValue({ ...presets, default_id: null });
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(orphan);
  const uninstall = vi.spyOn(api, "uninstallAutostart").mockResolvedValue({ ...task, installed: false, bound_preset_name: null, bound_preset_id: null });
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain(ORPHAN);
  expect(rebindOffered()).toBe(false);
  const notice = Array.from(container.querySelectorAll<HTMLElement>("[data-autostart-orphan] button"));
  expect(notice.map((b) => b.textContent)).toEqual(["Remove"]);
  await press(notice[0] as HTMLButtonElement);
  expect(uninstall).toHaveBeenCalledTimes(1);
  expect(container.textContent).not.toContain(ORPHAN);
});

it("does not call a preset deleted when the presets could not be read, or auto-start is not installed", async () => {
  vi.mocked(api.listPresets).mockRejectedValue(new Error("unreadable"));
  const status = vi.spyOn(api, "getAutostartStatus").mockResolvedValue(orphan);
  await act(async () => { root.render(<Settings />); });
  expect(container.textContent).toContain("Could not load saved presets");
  expect(container.textContent).not.toContain("no longer exists");

  await act(async () => root.unmount());
  root = createRoot(container);
  vi.mocked(api.listPresets).mockResolvedValue(presets);
  status.mockResolvedValue({ ...orphan, installed: false });
  await act(async () => { root.render(<Settings />); });
  expect(container.textContent).not.toContain("no longer exists");
});

const clearQuestion: PresetRemoval = {
  status: "confirm_autostart", review: "r1", autostart: "bound", preset_name: "New", running: false, reason: null,
  presets: [], default_id: null, becomes_default: false,
};
const armed = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 650)); }); };
const askClear = async () => {
  await act(async () => { root.render(<Settings />); });
  await press(buttonsNamed("Clear all presets")[0]);
  await press(buttonsNamed("Confirm clear")[0]);
};

it("asks about auto-start before it clears the presets it starts one of, then removes and clears", async () => {
  const status = vi.spyOn(api, "getAutostartStatus").mockResolvedValue(task);
  const clear = vi.spyOn(api, "clearAllPresets").mockResolvedValueOnce(clearQuestion).mockResolvedValue({ status: "deleted" });
  await askClear();
  expect(clear.mock.calls).toEqual([[undefined]]);
  expect(container.textContent).toContain("Auto-start is removed first: it starts New at sign-in now.");
  const clearButton = buttonsNamed("Remove auto-start and clear")[0];
  expect(clearButton.disabled).toBe(true);
  await armed();
  vi.mocked(api.listPresets).mockResolvedValue({ presets: [], default_id: null });
  status.mockResolvedValue({ ...task, installed: false, bound_preset_name: null, bound_preset_id: null });
  await press(clearButton);
  expect(clear.mock.calls[1]).toEqual([{ review: "r1", choice: "remove" }]);
  expect(buttonsNamed("Clear all presets")).toHaveLength(1);
  expect(container.textContent).toContain("Not installed");
});

it("clears nothing on Cancel", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(task);
  const clear = vi.spyOn(api, "clearAllPresets").mockResolvedValue(clearQuestion);
  await askClear();
  await press(buttonsNamed("Cancel")[0]);
  expect(clear).toHaveBeenCalledTimes(1);
  expect(buttonsNamed("Clear all presets")).toHaveLength(1);
});

it("shows why the presets were kept, and reads auto-start again", async () => {
  const status = vi.spyOn(api, "getAutostartStatus").mockResolvedValue(task);
  vi.spyOn(api, "clearAllPresets").mockResolvedValueOnce(clearQuestion)
    .mockRejectedValue({ error: { code: "internal", message: "Auto-start could not be removed, so the presets were not deleted. schtasks failed.", retryable: false } });
  await askClear();
  await armed();
  const reads = status.mock.calls.length;
  await press(buttonsNamed("Remove auto-start and clear")[0]);
  expect(container.querySelector('[role="alert"]')?.textContent).toContain("so the presets were not deleted. schtasks failed.");
  expect(status.mock.calls.length).toBe(reads + 1);
  expect(buttonsNamed("Clear all presets")).toHaveLength(1);
});

it("no longer says the task is missing after a clear that dropped ion's record of it without a question", async () => {
  const status = vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, installed: false, problem: "missing" });
  vi.spyOn(api, "clearAllPresets").mockImplementation(async () => {
    vi.mocked(api.listPresets).mockResolvedValue({ presets: [], default_id: null });
    status.mockResolvedValue({ ...task, installed: false, bound_preset_name: null, bound_preset_id: null });
    return { status: "deleted" };
  });
  await askClear();
  expect(container.querySelector('[role="alert"]')).toBeNull();
  expect(buttonsNamed("Keep off")).toHaveLength(0);
});

const button = (label: string) => Array.from(container.querySelectorAll("button")).find((b) => b.textContent === label);

it("names a task that is not ion's, says how to fix it, and offers no change to it", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, installed: false, bound_preset_id: "old", problem: "not_ions" });
  await act(async () => { root.render(<Settings />); });

  const note = container.querySelector('[role="alert"]')?.textContent;
  expect(note).toContain('The task "ion Server (fixture)" in Task Scheduler is not the one ion installed');
  expect(note).toContain("delete that task in Task Scheduler (choose Export there first to keep a copy)");
  expect(button("Install")!.disabled).toBe(true);
  for (const label of ["Remove", "Stop task", "Re-bind to default"]) expect(button(label)).toBeUndefined();

  // The user deleted it in Task Scheduler.
  vi.mocked(api.getAutostartStatus).mockResolvedValue({ ...task, installed: false, bound_preset_id: null, bound_preset_name: null });
  await act(async () => { button("Refresh status")!.click(); });
  expect(container.querySelector('[role="alert"]')).toBeNull();
  expect(button("Install")!.disabled).toBe(false);
});

it("offers to register or forget a task that is gone while ion's record says installed", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, installed: false, problem: "missing" });
  const remove = vi.spyOn(api, "uninstallAutostart").mockResolvedValue({ ...task, installed: false, bound_preset_id: null, bound_preset_name: null });
  await act(async () => { root.render(<Settings />); });

  expect(container.querySelector('[role="alert"]')?.textContent).toContain('its task "ion Server (fixture)" is no longer in Task Scheduler');
  expect(button("Install")!.disabled).toBe(false);
  await act(async () => { button("Keep off")!.click(); });
  expect(remove).toHaveBeenCalledTimes(1);
  expect(container.querySelector('[role="alert"]')).toBeNull();
});

it("shows a task's problem alone, not that its preset is gone or not the default", async () => {
  for (const problem of ["not_ions", "missing"] as const) {
    vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...orphan, installed: false, problem });
    for (const default_id of ["new", null]) {
      vi.mocked(api.listPresets).mockResolvedValue({ ...presets, default_id });
      await act(async () => { root.render(<Settings />); });
      const section = container.querySelector<HTMLElement>('[data-settings-section="autostart"]')!;
      expect(section.querySelectorAll('[role="alert"]')).toHaveLength(1);
      expect(section.textContent).not.toContain("no longer exists");
      expect(section.textContent).not.toContain("but the default preset is now");
      expect(section.textContent).not.toContain("Set a default preset first");
      expect(rebindOffered()).toBe(false);
      // Install is off without a default, so the notice says what it waits for.
      if (problem === "missing") {
        expect(section.textContent!.includes("Set a default preset, then choose Install to register it again")).toBe(default_id === null);
        expect(button("Install")!.disabled).toBe(default_id === null);
      }
      await act(async () => root.unmount());
      root = createRoot(container);
    }
  }
});

it("offers Refresh status when the first status read failed", async () => {
  vi.spyOn(api, "getAutostartStatus").mockRejectedValueOnce(new Error("no answer")).mockResolvedValue(task);
  await act(async () => { root.render(<Settings />); });

  expect(container.textContent).toContain("The auto-start status could not be read.");
  await act(async () => { button("Refresh status")!.click(); });
  expect(badge()).toBe("not running");
});

const absent: AutostartStatus = { ...task, installed: false, bound_preset_name: null, bound_preset_id: null };
const refusal: Decision = {
  outcome: "refuse", transient: false, blocks_save: false, headline: "This launch is refused.", findings: [], actions: [], working: [],
};
const GENERIC = "ion could not complete this Settings action. Try again.";
/** The error beside the page's title; a refusal's own panel in the section is no error. */
const pageError = () => container.querySelector("h1")!.parentElement!.querySelector('[role="alert"]');
const autostartSection = () => container.querySelector<HTMLElement>('[data-settings-section="autostart"]')!;

it("shows why an install was refused, with no error, and offers Install again", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(absent);
  let answer!: (outcome: AutostartInstall) => void;
  const install = vi.spyOn(api, "installAutostart").mockReturnValueOnce(new Promise((resolve) => { answer = resolve; }));
  await act(async () => { root.render(<Settings />); });

  await press(button("Install")!);
  expect(button("Installing…")!.disabled).toBe(true);
  expect(install.mock.calls).toEqual([[false]]);

  await act(async () => { answer({ status: "refused", autostart: { ...absent }, status_error: null, decision: refusal }); });
  expect(autostartSection().textContent).toContain("This launch is refused.");
  expect(pageError()).toBeNull();
  expect(button("Install")!.disabled).toBe(false);

  // The refused install is over: the next click asks again, and the old refusal goes while it does.
  install.mockReturnValueOnce(new Promise(() => {}));
  await press(button("Install")!);
  expect(install).toHaveBeenCalledTimes(2);
  expect(autostartSection().textContent).not.toContain("This launch is refused.");
});

it("keeps an install's refusal when the service status could not be read with it", async () => {
  const unread = "The service manager could not be reached.";
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(absent);
  const install = vi.spyOn(api, "installAutostart")
    .mockResolvedValue({ status: "refused", autostart: null, status_error: unread, decision: refusal });
  await act(async () => { root.render(<Settings />); });
  await press(button("Install")!);

  expect(install).toHaveBeenCalledTimes(1);
  // The status read before the install no longer stands, and the unread one is no error of the install.
  expect(autostartSection().textContent).not.toContain("Not installed");
  expect(pageError()).toBeNull();

  // The page reads the status again once a path change ends.
  await act(async () => { useAppStore.getState().setPathsBusy(true); });
  await act(async () => { useAppStore.getState().setPathsBusy(false); });
  expect(autostartSection().textContent).toContain("Not installed");
  expect(autostartSection().textContent).toContain("This launch is refused.");
  expect(autostartSection().textContent).toContain(unread);
  expect(pageError()).toBeNull();
  expect(button("Install")!.disabled).toBe(false);
  await press(button("Install")!);
  expect(install).toHaveBeenCalledTimes(2);
});

it("says an install failed, and offers Install again", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(absent);
  const install = vi.spyOn(api, "installAutostart").mockRejectedValueOnce({}).mockReturnValueOnce(new Promise(() => {}));
  await act(async () => { root.render(<Settings />); });
  await press(button("Install")!);

  expect(pageError()?.textContent).toBe(GENERIC);
  expect(button("Install")!.disabled).toBe(false);

  await press(button("Install")!);
  expect(install).toHaveBeenCalledTimes(2);
  expect(pageError()).toBeNull();
});

// A unit that failed after its server ran: its launcher's log may say it refused the launch.
const failedUnit: UnitState = {
  load_state: "loaded", active_state: "failed", sub_state: "failed", result: "exit-code", unit_file_state: "enabled", main_started: true,
};
const failing: AutostartStatus = { ...task, kind: "systemd", label: "ion-llm.service", task_running: null, unit: failedUnit };
const refusedBecause = (why: string) => `Auto-start refused this launch before starting it: ${why}`;
const FAILED = "The unit failed (exit-code).";

/** The unit's log, read once per status, each read answered by the test. */
function deferredLogReads() {
  const reads: { answer: (lines: string[]) => void; fail: (reason: unknown) => void }[] = [];
  vi.spyOn(api, "readAutostartLog").mockImplementation(() => new Promise((answer, fail) => { reads.push({ answer, fail }); }));
  return reads;
}

it("reads the log again for each status of a failing unit, and ignores an earlier read that answers late", async () => {
  vi.spyOn(api, "getAutostartStatus").mockImplementation(async () => ({ ...failing }));
  const reads = deferredLogReads();
  await act(async () => { root.render(<Settings />); });
  expect(reads).toHaveLength(1);
  await press(button("Refresh status")!);
  expect(reads).toHaveLength(2);

  await act(async () => { reads[0].answer(["[ion] Refused before start: Old."]); });
  expect(autostartSection().textContent).toContain(FAILED);
  expect(autostartSection().textContent).not.toContain("Old.");

  await act(async () => { reads[1].answer(["[ion] Refused before start: Current."]); });
  expect(autostartSection().textContent).toContain(refusedBecause("Current."));
});

for (const [how, late] of [
  ["answers", (read: ReturnType<typeof deferredLogReads>[number]) => read.answer(["[ion] Refused before start: Old."])],
  ["fails", (read: ReturnType<typeof deferredLogReads>[number]) => read.fail(new Error("unreadable"))],
] as const) {
  it(`keeps the current refusal when an earlier log read ${how} after it`, async () => {
    vi.spyOn(api, "getAutostartStatus").mockImplementation(async () => ({ ...failing }));
    const reads = deferredLogReads();
    await act(async () => { root.render(<Settings />); });
    await press(button("Refresh status")!);
    await act(async () => { reads[1].answer(["[ion] Refused before start: Current."]); });

    await act(async () => { late(reads[0]); });
    expect(autostartSection().textContent).toContain(refusedBecause("Current."));
  });
}

it("drops the refusal, not the unit's failure, when its log can no longer be read", async () => {
  vi.spyOn(api, "getAutostartStatus").mockImplementation(async () => ({ ...failing }));
  const reads = deferredLogReads();
  await act(async () => { root.render(<Settings />); });
  await act(async () => { reads[0].answer(["[ion] Refused before start: Old."]); });
  expect(autostartSection().textContent).toContain(refusedBecause("Old."));

  await press(button("Refresh status")!);
  await act(async () => { reads[1].fail(new Error("unreadable")); });
  expect(autostartSection().textContent).not.toContain("Old.");
  expect(autostartSection().textContent).toContain(FAILED);
  expect(pageError()).toBeNull();
});

it("says which options keep the bound preset from starting at sign-in, once, and what to do", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, failed_exit_code: 4, unconfirmed_options: ["--tools", "--path"] });
  await act(async () => { root.render(<Settings />); });

  const note = container.querySelector("[data-autostart-unconfirmed]");
  expect(note?.textContent).toBe('ion does not start "New" at sign-in: it turns on --tools, --path, and nobody has confirmed that. Choose it on Home, press Start and confirm once.');
  expect(container.textContent).not.toContain("exit code 4");
});

it("says a run ion refused for its preset (exit 4) is refused again, not that the next sign-in serves", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, failed_exit_code: 4 });
  await act(async () => { root.render(<Settings />); });

  expect(container.querySelector("[data-autostart-unconfirmed]")).toBeNull();
  expect(container.textContent).toContain("ion refused the last auto-start run before it started (exit code 4)");
  expect(container.textContent).not.toContain("until your next sign-in");
});

it("does not re-bind to a default whose options nobody has confirmed, and says how to confirm", async () => {
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue({ ...task, bound_preset_id: "old", bound_preset_name: "Old" });
  const options = [{ option: "--tools", value: "all", place: "Extra arguments in Settings", allows: "Example." }];
  const set = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ status: "confirm_options", network: false, host: "127.0.0.1", options });
  await act(async () => { root.render(<Settings />); });
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
  await act(async () => { Array.from(container.querySelectorAll("button")).find((b) => b.textContent === "Re-bind to default")!.click(); });
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });

  expect(set).toHaveBeenCalledWith("new");
  expect(container.textContent).toContain("Not re-bound: the default preset turns on --tools, and nobody has confirmed that.");
});
