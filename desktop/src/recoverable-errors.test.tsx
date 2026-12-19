// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import App from "./App";
import { api, events, type HardwareInfo, type IonDefaults, type LogEvent, type ServerStatus, type SignInServer } from "./api/tauri";
import { ExtraArgsField } from "./components/ExtraArgsField";
import { HardwareLine, HARDWARE_POLL_MS } from "./components/HardwareLine";
import { loadLaunchPolicyFeatures, useIonDefaults } from "./components/IonDefaults";
import { LogWindow } from "./pages/LogWindow";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("./pages/Home", () => ({ Home: () => null }));
vi.mock("./pages/Doctor", () => ({ Doctor: () => null }));
vi.mock("./pages/Settings", () => ({ Settings: () => null }));

const previous = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  useAppStore.setState(previous);
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function failure(message: string) {
  return { error: { code: "fixture", retryable: true, message, detail: "diagnostic only" } };
}

function mockAppReads() {
  vi.spyOn(api, "getPlatformInfo").mockResolvedValue({ os: "windows", engine: "llamacpp" });
  vi.spyOn(api, "getServerState").mockResolvedValue(previous.server);
  vi.spyOn(api, "serverLog").mockResolvedValue([]);
  vi.spyOn(api, "checkServerStatus").mockResolvedValue({ running: false, endpoint: "127.0.0.1:8080", model_id: null, autostart: null });
}

it("surfaces a failed server listener and removes the listeners that succeeded", async () => {
  mockAppReads();
  let clear!: (through: number) => void;
  const unlisten = vi.fn();
  const clearLogs = vi.fn();
  useAppStore.setState({ clearLogs });
  vi.spyOn(events, "onLogCleared").mockImplementationOnce((handler) => {
    clear = handler;
    return Promise.resolve(unlisten);
  });
  vi.spyOn(events, "onStarted").mockRejectedValue(failure("Failed to subscribe to Start events."));
  await act(async () => { root.render(<App />); });

  // Removing the app also protects against callbacks already dispatched by Tauri.
  const feedback = container.textContent;
  await act(async () => { root.render(null); });
  clear(9);
  expect(unlisten).toHaveBeenCalledOnce();
  expect(clearLogs).not.toHaveBeenCalled();
  expect(feedback).toContain("Failed to subscribe to Start events.");
  expect(feedback).not.toContain("diagnostic only");
});

it("reports download-listener failure while mounted and cleans up late registrations", async () => {
  mockAppReads();
  let register!: (unlisten: () => void) => void;
  const unlisten = vi.fn();
  vi.spyOn(events, "onDownloadFinished").mockImplementation(() => new Promise((resolve) => { register = resolve; }));
  vi.spyOn(events, "onDownloadProgress").mockRejectedValue(failure("Could not subscribe to download progress."));
  await act(async () => { root.render(<App />); });

  expect(container.textContent).toContain("Could not subscribe to download progress.");
  await act(async () => { root.render(null); });
  await act(async () => { register(unlisten); });
  expect(unlisten).toHaveBeenCalledOnce();
});

it("reports a pop-out backlog failure and releases held live log events", async () => {
  mockAppReads();
  let rejectBacklog!: (error: unknown) => void;
  let log!: (event: LogEvent) => void;
  vi.spyOn(api, "serverLog").mockImplementation(() => new Promise((_, reject) => { rejectBacklog = reject; }));
  vi.spyOn(events, "onLog").mockImplementation((handler) => {
    log = handler;
    return Promise.resolve(() => {});
  });
  await act(async () => { root.render(<LogWindow />); });

  const line: LogEvent = { id: null, stream: "stdout", message: "live after backlog failure", seq: 1, server_id: 1 };
  await act(async () => { log(line); });
  expect(useAppStore.getState().logs).toHaveLength(0);
  await act(async () => { rejectBacklog(failure("Could not read prior log lines.")); });
  expect(container.textContent).toContain("Could not read prior log lines.");
  expect(useAppStore.getState().logs[0]?.message).toBe(line.message);
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

it.each(["sign-in", "port"])("lets the other pop-out probe run while the %s probe is pending", async (slowProbe) => {
  vi.useFakeTimers();
  mockAppReads();
  const signIn = deferred<SignInServer | null>();
  const port = deferred<ServerStatus>();
  const getSignIn = vi.spyOn(api, "signInServer").mockResolvedValue(null);
  const getStatus = vi.mocked(api.checkServerStatus);
  vi.spyOn(api, "readAutostartLog").mockResolvedValue(["Auto-start fixture"]);
  if (slowProbe === "sign-in") getSignIn.mockReturnValueOnce(signIn.promise);
  else getStatus.mockReturnValueOnce(port.promise);

  await act(async () => { root.render(<LogWindow />); });
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  const [slow, fast] = slowProbe === "sign-in" ? [getSignIn, getStatus] : [getStatus, getSignIn];
  expect(slow).toHaveBeenCalledTimes(1);
  expect(fast).toHaveBeenCalledTimes(2);

  await act(async () => {
    if (slowProbe === "sign-in") signIn.resolve({ endpoint: "127.0.0.1:8080", preset_id: "fixture", since: "" });
    else port.resolve({ running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: { label: "fixture", preset_name: null } });
  });
  expect(container.textContent).toContain("Auto-start fixture");
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(slow).toHaveBeenCalledTimes(2);
  expect(fast).toHaveBeenCalledTimes(3);
});

function DefaultsReader() {
  useIonDefaults(true);
  return null;
}

it("shares an in-flight defaults read and refreshes on a later mount in the same revision", async () => {
  const old = deferred<IonDefaults>();
  const current = deferred<IonDefaults>();
  const verified: IonDefaults = { fields: { ctx_size: 4096 }, shipped: { ctx_size: 4096 }, notice: true };
  const readDefaults = vi.spyOn(api, "getIonDefaults")
    .mockReturnValueOnce(old.promise)
    .mockReturnValueOnce(current.promise)
    .mockRejectedValueOnce(failure("Defaults file is unavailable."));

  await act(async () => { root.render(<><DefaultsReader /><DefaultsReader /></>); });
  expect(readDefaults).toHaveBeenCalledTimes(1);

  await act(async () => { useAppStore.getState().bumpSettingsRevision(); });
  expect(readDefaults).toHaveBeenCalledTimes(2);

  await act(async () => { old.reject(failure("Older defaults read failed.")); });
  await act(async () => { root.render(<><DefaultsReader /><DefaultsReader /><DefaultsReader /></>); });
  expect(readDefaults).toHaveBeenCalledTimes(2);
  await act(async () => { current.resolve(verified); });
  expect(useAppStore.getState().ionDefaults).toEqual(verified);

  await act(async () => { root.render(null); });
  await act(async () => { root.render(<DefaultsReader />); });
  expect(readDefaults).toHaveBeenCalledTimes(3);
  expect(useAppStore.getState().ionDefaults).toBeNull();
});

it("keeps a newer mutation result when a same-revision defaults read fails", async () => {
  const read = deferred<IonDefaults>();
  const revised: IonDefaults = { fields: {}, shipped: { ctx_size: 4096 }, notice: false };
  vi.spyOn(api, "getIonDefaults").mockReturnValueOnce(read.promise);
  await act(async () => { root.render(<DefaultsReader />); });
  await act(async () => { useAppStore.getState().setIonDefaults(revised); });
  await act(async () => { read.reject(failure("Defaults read failed.")); });
  expect(useAppStore.getState().ionDefaults).toBe(revised);
});

it("retries failed launch-policy capability reads and caches the successful answer", async () => {
  const features = { checks_launches: true, replaces_ion_defaults: false };
  const getFeatures = vi.spyOn(api, "getLaunchPolicyFeatures")
    .mockRejectedValueOnce(failure("Capability lookup failed."))
    .mockResolvedValueOnce(features);
  const first = loadLaunchPolicyFeatures();
  expect(loadLaunchPolicyFeatures()).toBe(first);
  await expect(first).resolves.toBeNull();
  await expect(loadLaunchPolicyFeatures()).resolves.toEqual(features);
  await expect(loadLaunchPolicyFeatures()).resolves.toEqual(features);
  expect(getFeatures).toHaveBeenCalledTimes(2);
});

it("reports an unavailable status check and recovers on the next poll", async () => {
  vi.useFakeTimers();
  mockAppReads();
  const status = { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: null };
  vi.spyOn(api, "checkServerStatus")
    .mockRejectedValueOnce(failure("Status probe failed."))
    .mockResolvedValue(status);
  await act(async () => { root.render(<App />); });

  expect(useAppStore.getState().serverStatus).toBeNull();
  expect(container.textContent).toContain("Status probe failed.");
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(useAppStore.getState().serverStatus).toEqual(status);
  expect(container.textContent).not.toContain("Status probe failed.");
});

it("clears an old extra-arguments verdict while checking new input and reports the failed check separately", async () => {
  vi.spyOn(api, "checkExtraArgs")
    .mockResolvedValueOnce({ problem: "contain an unclosed quote.", resplit: null })
    .mockRejectedValueOnce(failure("Argument checker is unavailable."));
  const onChange = vi.fn();
  const onValidity = vi.fn();
  const render = async (value: string) => {
    await act(async () => {
      root.render(<ExtraArgsField value={value} placeholder="" onChange={onChange} onValidity={onValidity} />);
    });
  };

  await render("--alias '");
  expect(container.textContent).toContain("contain an unclosed quote");
  expect(onValidity).toHaveBeenLastCalledWith("extra_args", false);
  await render("--alias ion");
  expect(container.textContent).not.toContain("contain an unclosed quote");
  expect(container.textContent).toContain("Argument checker is unavailable.");
  expect(container.querySelector("input")?.getAttribute("aria-invalid")).toBe("false");
  expect(onValidity).toHaveBeenLastCalledWith("extra_args", true);
});

it("shows an initial hardware failure, recovers, and labels a retained reading as stale", async () => {
  vi.useFakeTimers();
  const hardware: HardwareInfo = {
    cpu_name: "CPU", platform_family: "windows", os_name: "Windows", os_version: "",
    memory_bandwidth: null, gpu_name: null, gpu_memory_bytes: null, gpu_gtt_bytes: null, gpu_integrated: null,
    total_memory_gb: 16, used_memory_gb: 8, free_memory_gb: 8, system_memory_gb: 16,
    gpu_carveout_gb: null, memory_pressure: "normal", gpus: [],
  };
  vi.spyOn(api, "getHardwareInfo")
    .mockRejectedValueOnce(failure("Hardware probe failed."))
    .mockResolvedValueOnce(hardware)
    .mockRejectedValueOnce(new Error());
  await act(async () => { root.render(<HardwareLine />); });

  expect(container.textContent).toContain("Hardware probe failed.");
  expect(container.textContent).not.toContain("Reading hardware");
  await act(async () => { await vi.advanceTimersByTimeAsync(HARDWARE_POLL_MS); });
  expect(container.textContent).toContain("RAM 8.0/16.0 GB free");
  expect(container.textContent).not.toContain("Hardware probe failed.");
  await act(async () => { await vi.advanceTimersByTimeAsync(HARDWARE_POLL_MS); });
  expect(container.textContent).toContain("RAM 8.0/16.0 GB free");
  expect(container.textContent).toContain("Last reading");
});

it("holds a long hardware failure and the last reading to one line each, whole on focus", async () => {
  vi.useFakeTimers();
  const long = "The hardware probe ended early. ".repeat(12).trim();
  vi.spyOn(api, "getHardwareInfo").mockResolvedValueOnce({ gpus: [], total_memory_gb: 16, free_memory_gb: 8 } as unknown as HardwareInfo).mockRejectedValue(failure(long));
  await act(async () => { root.render(<HardwareLine />); });
  await act(async () => { await vi.advanceTimersByTimeAsync(HARDWARE_POLL_MS); });
  const lines = [...container.querySelectorAll<HTMLElement>("[data-full-text]")];
  expect(lines).toHaveLength(2);
  expect(lines[0].title).toContain(long);
  expect(lines[1].title).toBe("Last reading · RAM 8.0/16.0 GB free");
  for (const line of lines) expect([line.className.includes("truncate"), line.tabIndex]).toEqual([true, 0]);
  expect(container.querySelector('[role="status"]')!.contains(lines[0])).toBe(true);
});
