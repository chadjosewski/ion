// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type CheckResult, type DoctorReport, type HardwareInfo } from "../api/tauri";
import { checksPerPage, Doctor } from "./Doctor";

vi.mock("@tauri-apps/api/core", () => ({ invoke: () => new Promise(() => {}) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const check = (section: string, i: number, status: CheckResult["status"]): CheckResult => ({
  id: `${section}-${i}`, label: `${section} check ${i + 1}`, status, detail: `${section} detail ${i + 1}`,
  hint: status === "pass" ? null : `${section} hint ${i + 1}: ${"what to do about it, at length. ".repeat(8)}`,
});
const titles = ["Storage", "Hardware", "Dependencies", "Models", "Server"];
const report: DoctorReport = {
  sections: titles.map((title, s) => ({
    title, checks: Array.from({ length: s === 1 ? 9 : 2 }, (_, i) => check(title, i, i === 0 ? "fail" : i === 1 ? "warn" : "pass")),
  })),
  pass_count: 7, warn_count: 5, fail_count: 5,
};
const hardware: HardwareInfo = {
  gpus: [], cpu_name: "Example CPU", platform_family: "windows", os_name: "Example OS", os_version: "1.0", memory_bandwidth: null,
  gpu_name: null, gpu_memory_bytes: null, gpu_gtt_bytes: null, gpu_integrated: null,
  total_memory_gb: 64, used_memory_gb: 20, free_memory_gb: 44, system_memory_gb: 64, gpu_carveout_gb: null, memory_pressure: "normal",
} as unknown as HardwareInfo;

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
  vi.spyOn(api, "runDoctorChecks").mockResolvedValue(report);
  vi.spyOn(api, "getHardwareInfo").mockResolvedValue(hardware);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  vi.restoreAllMocks();
});

it("lays every checkpoint and System out as columns of one grid, with nothing that scrolls", async () => {
  await act(async () => { root.render(<Doctor />); });

  const grid = container.querySelector<HTMLElement>("[data-doctor-grid]");
  expect(grid).not.toBeNull();
  expect(grid!.style.gridTemplateColumns).toBe("repeat(auto-fit, minmax(240px, 1fr))");
  const columns = Array.from(grid!.children) as HTMLElement[];
  const headings = columns.map((column) => column.querySelector("h2")?.textContent);
  expect(headings).toEqual(["1. Storage", "2. Hardware", "3. Dependencies", "4. Models", "5. Server", "System"]);
  expect(container.innerHTML).not.toMatch(/overflow-(?:y-|x-)?(?:auto|scroll)/);
});

it("pages a long section's checks with a picker that names which show, every check reachable", async () => {
  await act(async () => { root.render(<Doctor />); });

  const hardwareColumn = Array.from(container.querySelectorAll<HTMLElement>("[data-doctor-grid] > section"))
    .find((column) => column.querySelector("h2")?.textContent === "2. Hardware")!;
  const picker = hardwareColumn.querySelector<HTMLSelectElement>("select[aria-label='Check shown']")!;
  expect(picker).not.toBeNull();
  const shown = () => Array.from(hardwareColumn.querySelectorAll("[data-check]")).map((row) => row.getAttribute("data-check"));
  const first = shown();
  expect(first.length).toBeGreaterThan(0);
  expect(first.length).toBeLessThan(9);
  const seen = new Set(first);
  for (let page = 1; page < picker.options.length; page++) {
    await act(async () => {
      picker.value = String(page);
      picker.dispatchEvent(new Event("change", { bubbles: true }));
    });
    for (const id of shown()) seen.add(id);
  }
  expect(seen.size).toBe(9);
});

it("keeps the summary strip's status, counts and Re-run checks together", async () => {
  await act(async () => { root.render(<Doctor />); });

  const strip = container.querySelector<HTMLElement>("[data-doctor-summary]")!;
  expect(strip.textContent).toContain("Attention required");
  expect(strip.textContent).toContain("7 passed");
  expect(strip.textContent).toContain("5 warnings");
  expect(strip.textContent).toContain("5 failures");
  expect(strip.textContent).toContain("Last run");
  expect(Array.from(strip.querySelectorAll("button")).some((b) => b.textContent === "Re-run checks")).toBe(true);
});

it("holds a long hint to its lines, the whole text kept for focus", async () => {
  await act(async () => { root.render(<Doctor />); });

  const hint = Array.from(container.querySelectorAll<HTMLElement>("[data-full-text]"))
    .find((el) => el.textContent?.startsWith("Storage hint 1"))!;
  expect(hint).toBeDefined();
  expect(hint.getAttribute("title")).toBe(report.sections[0].checks[0].hint);
});

it("fits more checks on a page when they carry no hint, and every page of the size fits", () => {
  const passing = Array.from({ length: 6 }, (_, i) => check("Hardware", i + 2, "pass"));
  const failing = Array.from({ length: 6 }, (_, i) => check("Hardware", i, "fail"));
  expect(checksPerPage(passing, 330)).toBe(5);
  expect(checksPerPage(passing.slice(0, 5), 330)).toBe(5);
  expect(checksPerPage(failing, 330)).toBe(3);
  expect(checksPerPage(failing.slice(0, 1), 40)).toBe(1);
});

it("keeps the first check shown in view when a resize changes how many checks a page holds", async () => {
  let height = 300;
  const observers: (() => void)[] = [];
  vi.stubGlobal("ResizeObserver", class {
    constructor(private read: () => void) { observers.push(() => this.read()); }
    observe() {}
    disconnect() {}
  });
  vi.spyOn(Element.prototype, "clientHeight", "get").mockImplementation(() => height);
  try {
    await act(async () => { root.render(<Doctor />); });
    const hardwareColumn = Array.from(container.querySelectorAll<HTMLElement>("[data-doctor-grid] > section"))
      .find((column) => column.querySelector("h2")?.textContent === "2. Hardware")!;
    const shown = () => Array.from(hardwareColumn.querySelectorAll("[data-check]")).map((row) => row.getAttribute("data-check"));
    const picker = () => hardwareColumn.querySelector<HTMLSelectElement>("select[aria-label='Check shown']")!;
    expect(shown()).toEqual(["Hardware-0", "Hardware-1", "Hardware-2"]);
    await act(async () => {
      picker().value = "2";
      picker().dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(shown()).toEqual(["Hardware-6", "Hardware-7", "Hardware-8"]);

    height = 240;
    await act(async () => { observers.forEach((read) => read()); });
    expect(shown()).toEqual(["Hardware-6", "Hardware-7"]);
    expect(picker().selectedOptions[0].textContent).toBe("Checks 7–8 of 9");
  } finally {
    vi.unstubAllGlobals();
  }
});

it("shows a gpu_support warning in the Hardware column, orange, and counts it in the summary", async () => {
  const notice = "NVIDIA GPUs are not supported on Linux yet; ion for Linux supports AMD GPUs";
  const gpuSupport: CheckResult = {
    id: "gpu_support", label: "GPU support", status: "warn", detail: notice,
    hint: "ion for Linux is tested only on AMD GPUs through Vulkan.",
  };
  const linux: DoctorReport = {
    sections: [
      { title: "Hardware", checks: [gpuSupport, check("Hardware", 1, "pass")] },
      { title: "Dependencies", checks: [check("Dependencies", 0, "pass")] },
    ],
    pass_count: 2, warn_count: 1, fail_count: 0,
  };
  vi.spyOn(api, "runDoctorChecks").mockResolvedValue(linux);
  await act(async () => { root.render(<Doctor />); });

  const hardwareColumn = Array.from(container.querySelectorAll<HTMLElement>("[data-doctor-grid] > section"))
    .find((column) => column.querySelector("h2")?.textContent?.endsWith(". Hardware"))!;
  const row = hardwareColumn.querySelector<HTMLElement>('[data-check="gpu_support"]')!;
  expect(row).not.toBeNull();
  expect(row.textContent).toContain("GPU support");
  const detail = Array.from(row.querySelectorAll<HTMLElement>("[data-full-text]")).find((el) => el.textContent === notice)!;
  expect(detail.className).toContain("text-orange-400");
  const strip = container.querySelector<HTMLElement>("[data-doctor-summary]")!;
  expect(strip.textContent).toContain("Minor issues");
  expect(strip.textContent).toContain("1 warning");
});
