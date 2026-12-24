// @vitest-environment jsdom
// Settings reads the saved presets when it opens, after a path change and on Retry, and shows only
// the answer that belongs to the presets file in use. A refresh of the paths names every read that failed.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type AutostartStatus, type EnvironmentInfo } from "../api/tauri";
import { useAppStore } from "../store/appStore";
import { Settings } from "./Settings";

// Unrelated IPC reads stay pending while the Settings view renders.
vi.mock("@tauri-apps/api/core", () => ({ invoke: () => new Promise(() => {}) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

type PresetStore = Awaited<ReturnType<typeof api.listPresets>>;

const paths = {
  models_dir: "/fixture/models",
  venv_path: null,
  llama_server_path: null,
  presets_path: "/fixture/presets.json",
  settings_path: "/fixture/settings.json",
};
const environment: EnvironmentInfo = { ...paths, app_version: "0.1.0", log_dir: "/fixture/logs", file_log: true };
const notInstalled: AutostartStatus = {
  kind: "scheduledtask", installed: false, path: "ion Server (fixture)", label: "ion Server (fixture)", loaded: false, task_running: false,
  bound_preset_name: null, bound_preset_id: null, unit: null, conflict: null, file_wait_secs: 300, recovery: true, failed_exit_code: null,
};
const saved = { presets: [{ id: "saved-default", name: "Saved preset" }], default_id: "saved-default" } as unknown as PresetStore;
const LOADING = "Loading saved presets…";
const FAILED = "Could not load saved presets";
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  root = createRoot(container);
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  vi.spyOn(api, "getEnvironmentInfo").mockResolvedValue(environment);
  vi.spyOn(api, "getPaths").mockResolvedValue(paths);
  vi.spyOn(api, "getAutostartStatus").mockResolvedValue(notInstalled);
});

afterEach(async () => {
  await act(async () => root.unmount());
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

const button = (label: string) => [...container.querySelectorAll("button")].find((b) => b.textContent === label);
const click = async (label: string) => { await act(async () => { button(label)!.click(); }); };
const show = async () => { await act(async () => { root.render(<Settings />); }); };
const section = (name: string) => container.querySelector<HTMLElement>(`[data-settings-section="${name}"]`)!;
const setPathsBusy = async (busy: boolean) => { await act(async () => { useAppStore.getState().setPathsBusy(busy); }); };

/** Each read of the presets, answered by the test. */
function deferredPresetReads() {
  const reads: { answer: (store: PresetStore) => Promise<void>; fail: (reason: unknown) => Promise<void> }[] = [];
  vi.spyOn(api, "listPresets").mockImplementation(() => new Promise((resolve, reject) => {
    reads.push({
      answer: (store) => act(async () => { resolve(store); }),
      fail: (reason) => act(async () => { reject(reason); }),
    });
  }));
  return reads;
}

describe("the saved presets", () => {
  it("are loading until they are read, then give auto-start the default to install", async () => {
    const reads = deferredPresetReads();
    await show();
    expect(reads).toHaveLength(1);
    expect(section("autostart").textContent).toContain(LOADING);
    expect(section("autostart").textContent).not.toContain(FAILED);
    expect(button("Install")!.disabled).toBe(true);

    await reads[0].answer(saved);
    expect(useAppStore.getState().presets).toEqual(saved.presets);
    expect(useAppStore.getState().defaultPresetId).toBe("saved-default");
    expect(section("autostart").textContent).not.toContain(LOADING);
    expect(button("Install")!.disabled).toBe(false);
  });

  it("without a default are loaded all the same, and ask for one", async () => {
    const reads = deferredPresetReads();
    await show();
    await reads[0].answer({ presets: [], default_id: null });
    expect(section("autostart").textContent).not.toContain(LOADING);
    expect(section("autostart").textContent).not.toContain(FAILED);
    expect(section("autostart").textContent).toContain("Set a default preset first");
    expect(button("Install")!.disabled).toBe(true);
  });

  it("that could not be read say why, and Retry reads them again", async () => {
    const reads = deferredPresetReads();
    await show();
    await reads[0].fail(new Error("preset file unavailable"));
    expect(section("autostart").textContent).toContain(`${FAILED}: preset file unavailable`);
    expect(useAppStore.getState().defaultPresetId).toBeNull();
    expect(button("Install")!.disabled).toBe(true);

    await click("Retry presets");
    expect(reads).toHaveLength(2);
    expect(section("autostart").textContent).not.toContain(FAILED);
    expect(section("autostart").textContent).toContain(LOADING);

    await reads[1].fail({ error: { code: "internal", message: "Check the presets file, then try again.", retryable: false } });
    expect(section("autostart").textContent).toContain(`${FAILED}: Check the presets file, then try again.`);

    await click("Retry presets");
    await reads[2].answer(saved);
    expect(section("autostart").textContent).not.toContain(FAILED);
    expect(section("autostart").textContent).not.toContain(LOADING);
    expect(useAppStore.getState().defaultPresetId).toBe("saved-default");
    expect(button("Install")!.disabled).toBe(false);
  });

  it("read after Settings closed change nothing", async () => {
    const reads = deferredPresetReads();
    await show();
    await act(async () => root.unmount());
    await reads[0].answer(saved);
    expect(useAppStore.getState().presets).toEqual([]);
    expect(useAppStore.getState().defaultPresetId).toBeNull();
    root = createRoot(container);
  });

  for (const outcome of ["answer", "failure"] as const) {
    const late = (read: ReturnType<typeof deferredPresetReads>[number]) =>
      outcome === "answer" ? read.answer(saved) : read.fail(new Error("stale failure"));

    it(`ignore the ${outcome} of a read a path change overtook while it is under way`, async () => {
      const reads = deferredPresetReads();
      await show();
      await setPathsBusy(true);
      await late(reads[0]);
      expect(reads).toHaveLength(1);
      expect(useAppStore.getState().defaultPresetId).toBeNull();
      expect(section("autostart").textContent).toContain(LOADING);
      expect(section("autostart").textContent).not.toContain(FAILED);
    });

    it(`ignore the ${outcome} of a read from the presets file used before`, async () => {
      const reads = deferredPresetReads();
      await show();
      await act(async () => { useAppStore.getState().invalidatePathData(); });
      expect(reads).toHaveLength(2);
      await late(reads[0]);
      expect(useAppStore.getState().defaultPresetId).toBeNull();
      expect(section("autostart").textContent).toContain(LOADING);
      expect(section("autostart").textContent).not.toContain(FAILED);

      await reads[1].answer({ ...saved, default_id: null });
      expect(useAppStore.getState().presets).toEqual(saved.presets);
      expect(section("autostart").textContent).toContain("Set a default preset first");
    });
  }

  it("are not read while a path change is under way, and are read again after it", async () => {
    const reads = deferredPresetReads();
    useAppStore.setState({ pathsBusy: true });
    await show();
    expect(reads).toHaveLength(0);

    await setPathsBusy(false);
    expect(reads).toHaveLength(1);
    await reads[0].fail(new Error("preset file unavailable"));
    expect(section("autostart").textContent).toContain(FAILED);

    // The next path change drops what the last read said, and reads nothing itself.
    await setPathsBusy(true);
    expect(reads).toHaveLength(1);
    expect(section("autostart").textContent).not.toContain(FAILED);
    expect(section("autostart").textContent).toContain(LOADING);

    await setPathsBusy(false);
    await reads[1].answer(saved);
    expect(section("autostart").textContent).not.toContain(LOADING);

    await setPathsBusy(true);
    expect(reads).toHaveLength(2);
    expect(section("autostart").textContent).toContain(LOADING);
  });
});

describe("a refresh of the paths whose reads all fail", () => {
  const refreshed = { getEnvironmentInfo: "environment", getSettings: "settings", listModels: "models", listPresets: "presets" } as const;
  const methods = Object.keys(refreshed) as (keyof typeof refreshed)[];
  // The reads the refresh makes once it starts. The page's own reads, before and after it, stay pending.
  const toFail = new Set<keyof typeof refreshed>();
  const refreshStarts = () => methods.forEach((method) => toFail.add(method));

  beforeEach(() => {
    toFail.clear();
    for (const method of methods) {
      vi.spyOn(api, method).mockImplementation((): Promise<never> => toFail.delete(method)
        ? Promise.reject({ error: { code: "internal", message: `${method} failed. Try again.`, retryable: false } })
        : new Promise(() => {}));
    }
  });

  const expectEveryFailure = (what: string) => {
    expect(toFail.size).toBe(0);
    const failures = methods.map((method) => `${refreshed[method]}: ${method} failed. Try again.`).join("; ");
    expect(section("paths").querySelector('[role="alert"]')?.textContent).toBe(`${what} ${failures}`);
    // No read of the log folder ever answered, so its status is unknown, not still loading.
    expect(section("paths").textContent).toContain("Log folder status could not be read.");
    expect(section("paths").textContent).not.toContain("lists refreshed.");
    expect(button("Retry refresh")).toBeDefined();
  };

  it("says the paths were saved when it follows a save, and names every failure", async () => {
    vi.spyOn(api, "updatePaths").mockImplementation(async (request) => { refreshStarts(); return { status: "saved", paths: request }; });
    await show();
    expect(section("paths").textContent).toContain("Loading log folder…");
    const field = container.querySelector<HTMLInputElement>("#path-models_dir")!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field, "/fixture/new-models");
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await click("Save paths");
    expectEveryFailure("Paths saved, but refreshing failed.");
  });

  it("does not say paths were saved when Retry refresh ran it, and names every failure", async () => {
    vi.mocked(api.getPaths).mockRejectedValueOnce(new Error("paths file unavailable"));
    await show();
    expect(section("paths").querySelector('[role="alert"]')?.textContent).toBe("paths file unavailable");
    vi.mocked(api.getPaths).mockImplementationOnce(async () => { refreshStarts(); return paths; });
    await click("Retry refresh");
    expectEveryFailure("Refreshing paths failed.");
  });
});
