// @vitest-environment jsdom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type AdvancedCapabilities, type AdvancedOptions, type EngineDevices } from "../src/api/tauri";
import { AdvancedOptionsFields } from "../src/components/AdvancedOptionsFields";
import { useInvalidFields } from "../src/components/IntField";

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let changed: ReturnType<typeof vi.fn>;
const inventory: EngineDevices = { devices: [{ name: "CUDA3", description: "Engine device A" }, { name: "Vulkan0", description: "Engine device B" }] };
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div"); document.body.append(container); root = createRoot(container); changed = vi.fn();
});
afterEach(async () => { await act(async () => root.unmount()); container.remove(); vi.restoreAllMocks(); });
async function mount(initial?: AdvancedOptions, caps: AdvancedCapabilities = { devices: [], tensor_split: [], main_gpu: [] }) {
  vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue(caps);
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  const get = vi.spyOn(api, "getEngineDevices").mockResolvedValue(inventory);
  function Harness() {
    const [value, setValue] = useState<AdvancedOptions | null>(initial ?? null);
    const [invalid, report] = useInvalidFields();
    return <><AdvancedOptionsFields value={value} onChange={next => { changed(next); setValue(next); }} onValidity={report}
      preset={{ id: "p", name: "Work", fields: ["advanced/devices"] }} presetSelected />
      <button data-start disabled={invalid}>Start</button></>;
  }
  await act(async () => { root.render(<Harness />); });
  await toggle("Advanced", true);
  expect(get).not.toHaveBeenCalled();
  return get;
}
async function toggle(label: string, open: boolean) {
  await act(async () => { const details = [...container.querySelectorAll("details")].find(node => node.querySelector("summary")?.textContent?.startsWith(label))!;
    details.open = open; details.dispatchEvent(new Event("toggle")); });
}
async function click(label: string) {
  await act(async () => { [...container.querySelectorAll("button")].find(button => button.textContent === label)!.click(); });
}
async function edit(id: string, value: string) {
  await act(async () => { const field = container.querySelector<HTMLInputElement | HTMLSelectElement>(`#advanced-${id}`)!;
    field.value = value; field.dispatchEvent(new Event(field instanceof HTMLSelectElement ? "change" : "input", { bubbles: true })); });
}
const blocked = () => container.querySelector<HTMLButtonElement>("[data-start]")!.disabled;

it("discovers only on open/refresh and preserves explicit device order, CPU only and inheritance", async () => {
  const get = await mount({ top_p: 0.8 });
  await toggle("Device placement", true);
  expect(get).toHaveBeenCalledTimes(1);
  await edit("devices", "Vulkan0");
  await edit("devices", "CUDA3");
  expect(changed).toHaveBeenLastCalledWith({ top_p: 0.8, devices: ["Vulkan0", "CUDA3"] });
  expect(container.textContent).toContain("Index 0: Vulkan0");
  expect(container.textContent).toContain("Index 1: CUDA3");
  await act(async () => { container.querySelector<HTMLButtonElement>('[aria-label="Move CUDA3 earlier"]')!.click(); });
  expect(changed).toHaveBeenLastCalledWith({ top_p: 0.8, devices: ["CUDA3", "Vulkan0"] });
  expect(container.textContent).toContain("Override source: preset “Work”");
  expect(get).toHaveBeenCalledTimes(1);
  await click("Use CPU only");
  expect(changed).toHaveBeenLastCalledWith({ top_p: 0.8, devices: ["none"] });
  await edit("devices", "CUDA3");
  expect(changed).toHaveBeenLastCalledWith({ top_p: 0.8, devices: ["CUDA3"] });
  await click("Reset devices override");
  expect(changed).toHaveBeenLastCalledWith({ top_p: 0.8 });
  await click("Refresh engine devices");
  expect(get).toHaveBeenCalledTimes(2);
  expect(container.textContent).toContain("operating-system GPU numbers are not interchangeable");
  expect(container.textContent).toContain("does not establish memory fit");
});

it("keeps missing saved devices through failed refresh and ignores a superseded inventory", async () => {
  const get = await mount({ devices: ["CUDA9"] });
  await toggle("Device placement", true);
  expect(container.textContent).toContain("CUDA9 (unavailable in this inventory)");
  let finish!: (answer: EngineDevices) => void;
  get.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  await click("Refresh engine devices");
  expect(container.querySelector<HTMLSelectElement>("#advanced-devices")!.disabled).toBe(true);
  get.mockRejectedValueOnce(new Error("private diagnostic"));
  await click("Refresh engine devices");
  expect(container.textContent).toContain("Could not read engine devices");
  await act(async () => { finish(inventory); });
  expect(container.textContent).toContain("Could not read engine devices");
  expect(container.textContent).toContain("Index 0: CUDA9");
  expect(changed).not.toHaveBeenCalled();
});

it("gates invalid tensor drafts, retains them when collapsed, and resets while preserving other overrides", async () => {
  await mount({ devices: ["CUDA3", "Vulkan0"], main_gpu: -1 });
  await toggle("Device placement", true);
  await edit("tensor_split", "0, 0");
  expect(changed).toHaveBeenLastCalledWith({ devices: ["CUDA3", "Vulkan0"], main_gpu: -1, tensor_split: [0, 0] });
  expect(blocked()).toBe(false);
  for (const text of ["-1, 2", "NaN", "1,,2", "1e-50", "3e38,3e38", Array(16).fill("1").join(",")]) {
    changed.mockClear();
    await edit("tensor_split", text);
    expect(blocked(), text).toBe(true);
    expect(changed, text).not.toHaveBeenCalled();
  }
  await toggle("Device placement", false);
  expect(blocked()).toBe(true);
  await toggle("Device placement", true);
  await click("Reset tensor split override");
  expect(blocked()).toBe(false);
  expect(changed).toHaveBeenLastCalledWith({ devices: ["CUDA3", "Vulkan0"], main_gpu: -1 });
  await edit("tensor_split", "1.5, 0");
  expect(blocked()).toBe(false);
  expect(changed).toHaveBeenLastCalledWith({ devices: ["CUDA3", "Vulkan0"], main_gpu: -1, tensor_split: [1.5, 0] });
});

it("preserves negative main-GPU sentinels and rejects non-i32 values", async () => {
  await mount({ devices: ["CUDA3"], main_gpu: -1 });
  await toggle("Device placement", true);
  expect(container.querySelector<HTMLInputElement>("#advanced-main_gpu")!.value).toBe("-1");
  await edit("main_gpu", "-2147483648");
  expect(changed).toHaveBeenLastCalledWith({ devices: ["CUDA3"], main_gpu: -2147483648 });
  await edit("main_gpu", "2147483648");
  expect(blocked()).toBe(true);
  await click("Reset main GPU override");
  expect(blocked()).toBe(false);
  expect(changed).toHaveBeenLastCalledWith({ devices: ["CUDA3"] });
});

it("retains unsupported saved placement values without starting discovery", async () => {
  const get = await mount({ devices: ["CUDA3"], tensor_split: [1], main_gpu: 0 }, {});
  await toggle("Device placement", true);
  expect(get).not.toHaveBeenCalled();
  expect(container.textContent).toContain("Index 0: CUDA3");
  for (const id of ["devices", "tensor_split", "main_gpu"]) expect(container.querySelector<HTMLInputElement>(`#advanced-${id}`)!.disabled).toBe(true);
  expect(container.textContent).toContain("support or build qualification has not been established");
  expect(changed).not.toHaveBeenCalled();
});
