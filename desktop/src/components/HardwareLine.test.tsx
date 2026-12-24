// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type HardwareInfo } from "../api/tauri";
import { HardwareLine, HARDWARE_POLL_MS } from "./HardwareLine";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const NOTICE = "NVIDIA GPUs are not supported on Linux yet; ion for Linux supports AMD GPUs";
const hardware: HardwareInfo = {
  gpus: [], cpu_name: "CPU", platform_family: "linux", os_name: "Fedora Linux", os_version: "45",
  memory_bandwidth: null, gpu_name: "NVIDIA GPU", gpu_memory_bytes: null, gpu_gtt_bytes: null, gpu_integrated: null,
  total_memory_gb: 32, used_memory_gb: 8, free_memory_gb: 24, system_memory_gb: 32,
  gpu_carveout_gb: null, memory_pressure: "normal",
};

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const lines = () => [...container.querySelectorAll<HTMLElement>("[data-full-text]")];

it("shows the Linux GPU notice as one orange line above the hardware line", async () => {
  vi.spyOn(api, "getHardwareInfo").mockResolvedValue({ ...hardware, gpu_notice: NOTICE });
  await act(async () => { root.render(<HardwareLine />); });

  expect(lines()).toHaveLength(2);
  expect(lines()[0].textContent).toBe(NOTICE);
  expect(lines()[0].className).toContain("text-orange-400");
  expect(container.querySelector('[role="status"]')!.contains(lines()[0])).toBe(true);
  expect(lines()[1].textContent).toBe("RAM 24.0/32.0 GB free");
  expect(lines()[1].className).not.toContain("text-orange-400");

  // With no notice, null or absent, the bar keeps its one plain line.
  for (const without of [{ ...hardware, gpu_notice: null }, hardware]) {
    await act(async () => root.unmount());
    root = createRoot(container);
    vi.mocked(api.getHardwareInfo).mockResolvedValue(without);
    await act(async () => { root.render(<HardwareLine />); });
    expect(lines()).toHaveLength(0);
    expect(container.textContent).toBe("RAM 24.0/32.0 GB free");
    expect(container.innerHTML).not.toContain("text-orange-400");
  }
});

it("a hardware failure keeps its two lines and drops the GPU notice", async () => {
  vi.useFakeTimers();
  vi.spyOn(api, "getHardwareInfo")
    .mockResolvedValueOnce({ ...hardware, gpu_notice: NOTICE })
    .mockRejectedValue({ error: { code: "internal", retryable: true, message: "Hardware probe failed." } });
  await act(async () => { root.render(<HardwareLine />); });
  await act(async () => { await vi.advanceTimersByTimeAsync(HARDWARE_POLL_MS); });

  expect(lines()).toHaveLength(2);
  expect(lines()[0].textContent).toContain("Hardware probe failed.");
  expect(lines()[1].textContent).toBe("Last reading · RAM 24.0/32.0 GB free");
  expect(container.textContent).not.toContain(NOTICE);
});
