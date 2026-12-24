// @vitest-environment jsdom
// When an open launch form asks whether to check the launch again: which questions it sends, when
// it stops, and what it leaves behind. The poll and the hardware watch it is built from are tested
// on their own in scripts/test-recheck.mjs.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, type HardwareInfo, type LaunchRecheck } from "../api/tauri";
import { HARDWARE_INTERVAL_MS, RECHECK_INTERVAL_MS } from "../lib/recheck";
import { useAppStore } from "../store/appStore";
import { useRecheckRevision } from "./useLaunchCheck";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const hardware: HardwareInfo = {
  gpus: [], cpu_name: "Example CPU", platform_family: "x", os_name: "x", os_version: "1", memory_bandwidth: null,
  gpu_name: null, gpu_memory_bytes: null, gpu_gtt_bytes: null, gpu_integrated: null, total_memory_gb: 32, used_memory_gb: 8,
  free_memory_gb: 24, system_memory_gb: 32, gpu_carveout_gb: null, memory_pressure: "normal",
};

function Form({ active }: { active: boolean }) {
  return <output>{useRecheckRevision(active)}</output>;
}

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
/** What the providers answer from now on. */
let answer: LaunchRecheck;
let asks: MockInstance<typeof api.launchRecheck>;
let reads: MockInstance<typeof api.getHardwareInfo>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  useAppStore.setState(useAppStore.getInitialState(), true);
  answer = { key: "", poll: false };
  asks = vi.spyOn(api, "launchRecheck").mockImplementation(async () => answer);
  reads = vi.spyOn(api, "getHardwareInfo").mockResolvedValue(hardware);
  container = document.createElement("div");
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const show = (active: boolean) => act(async () => { root.render(<Form active={active} />); });
const pass = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const focus = () => act(async () => { window.dispatchEvent(new Event("focus")); });

it("asks nothing until the form is active, then asks again on the interval", async () => {
  answer = { key: "a", poll: true };
  await show(false);
  await pass(HARDWARE_INTERVAL_MS);
  await focus();
  expect(asks).not.toHaveBeenCalled();
  expect(reads).not.toHaveBeenCalled();

  await show(true);
  expect(asks).toHaveBeenCalledTimes(1);
  await pass(RECHECK_INTERVAL_MS);
  expect(asks).toHaveBeenCalledTimes(2);
});

it("reads no hardware while no provider checks launches, not even on focus", async () => {
  answer = { key: "", poll: true };
  await show(true);
  await pass(2 * HARDWARE_INTERVAL_MS);
  await focus();
  expect(asks.mock.calls.length).toBeGreaterThan(2);
  expect(reads).not.toHaveBeenCalled();
});

it("starts reading the hardware with the first key only, not again with each new key", async () => {
  answer = { key: "a", poll: true };
  await show(true);
  expect(reads).toHaveBeenCalledTimes(1);
  answer = { key: "b", poll: true };
  await pass(RECHECK_INTERVAL_MS);
  expect(container.textContent).toMatch(/\|b$/);
  expect(reads).toHaveBeenCalledTimes(1);
});

it("reads the hardware on its interval only while the recheck poll runs", async () => {
  answer = { key: "a", poll: true };
  await show(true);
  await pass(HARDWARE_INTERVAL_MS);
  expect(reads).toHaveBeenCalledTimes(2);

  // The next ask says there is nothing left to poll.
  answer = { key: "a", poll: false };
  await pass(RECHECK_INTERVAL_MS);
  const asked = asks.mock.calls.length;
  await pass(3 * HARDWARE_INTERVAL_MS);
  expect(asks).toHaveBeenCalledTimes(asked);
  expect(reads).toHaveBeenCalledTimes(2);
});

it("asks again when the window regains focus once polling has stopped", async () => {
  answer = { key: "a", poll: false };
  await show(true);
  await pass(2 * HARDWARE_INTERVAL_MS);
  expect(asks).toHaveBeenCalledTimes(1);
  expect(reads).toHaveBeenCalledTimes(1);
  const before = container.textContent;

  answer = { key: "b", poll: false };
  await focus();
  expect(asks).toHaveBeenCalledTimes(2);
  expect(reads).toHaveBeenCalledTimes(2);
  expect(container.textContent).not.toBe(before);
});

it.each(["is no longer active", "is closed"])("stops asking, reading and listening when the form %s", async (end) => {
  const added = vi.spyOn(window, "addEventListener");
  const removed = vi.spyOn(window, "removeEventListener");
  const onFocus = (spy: typeof added | typeof removed) => spy.mock.calls.filter(([type]) => type === "focus").map(([, listener]) => listener);
  answer = { key: "a", poll: true };
  await show(true);
  await pass(HARDWARE_INTERVAL_MS);
  const asked = asks.mock.calls.length;
  const read = reads.mock.calls.length;
  expect(read).toBe(2);
  expect(onFocus(added)).toHaveLength(1);
  expect(onFocus(removed)).toHaveLength(0);

  if (end === "is closed") await act(async () => { root.render(null); });
  else await show(false);
  await pass(3 * HARDWARE_INTERVAL_MS);
  await focus();
  expect(asks).toHaveBeenCalledTimes(asked);
  expect(reads).toHaveBeenCalledTimes(read);
  expect(onFocus(removed)).toEqual(onFocus(added));
});
