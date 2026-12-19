// @vitest-environment jsdom
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type AdvancedCapabilities, type AdvancedOptions } from "../src/api/tauri";
import { AdvancedOptionsFields, RuntimeFields } from "../src/components/AdvancedOptionsFields";
import { useInvalidFields } from "../src/components/IntField";

let container: HTMLDivElement;
let root: Root;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(() => {
  act(() => root.unmount());
  container.remove();
  vi.restoreAllMocks();
});

async function renderFields(caps: AdvancedCapabilities, initial?: AdvancedOptions) {
  const get = vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue(caps);
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({
    temperature: { description: "Controls randomness.", server_default: "0.8", source: "engine_default", needs_restart: true },
    kv_unified: { description: "Use a shared context cache.", server_default: null, source: "engine_default", needs_restart: true },
  });
  const changed = vi.fn();
  function Form() {
    const [values, setValues] = useState<AdvancedOptions | null>(initial ?? null);
    const [invalid, report] = useInvalidFields();
    return <>
      <AdvancedOptionsFields value={values} onChange={next => { changed(next); setValues(next); }} onValidity={report} />
      <button data-save disabled={invalid}>Save</button>
    </>;
  }
  await act(async () => root.render(<Form />));
  expect(get).toHaveBeenCalledTimes(1);
  return changed;
}

async function edit(name: string, text: string) {
  const el = container.querySelector<HTMLInputElement | HTMLSelectElement>(`#advanced-${name}`)!;
  await act(async () => {
    el.value = text;
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
}

it("shows supported controls and binary-specific choices, preserving other configured values", async () => {
  const changed = await renderFields({ load_mode: ["mmap", "direct"], top_p: [] }, { top_p: 0.75 });
  expect(container.querySelector<HTMLInputElement>("#advanced-temperature")!.disabled).toBe(true);
  expect(container.querySelector<HTMLInputElement>("#advanced-top_p")!.placeholder).toBe("No preset override");
  expect(container.querySelector("#advanced-load_mode option")!.textContent).toBe("No preset override");
  expect([...container.querySelectorAll<HTMLSelectElement>("#advanced-load_mode option")].map(el => el.value))
    .toEqual(["", "mmap", "direct"]);
  expect(container.querySelector<HTMLInputElement>("#advanced-top_p")!.value).toBe("0.75");
  await edit("load_mode", "direct");
  expect(changed).toHaveBeenLastCalledWith({ top_p: 0.75, load_mode: "direct" });
  await edit("top_p", "");
  expect(changed).toHaveBeenLastCalledWith({ load_mode: "direct" });
  await edit("load_mode", "");
  expect(changed).toHaveBeenLastCalledWith(null);
});

it("retains invalid drafts, gates saving and accepts zero or decimal values within bounds", async () => {
  const changed = await renderFields({ batch_size: [], temperature: [], top_p: [], parallel: [] });
  for (const [key, input] of [["batch_size", "0"], ["batch_size", "2.5"], ["top_p", "1.1"], ["parallel", "0"]]) {
    await edit(key, input);
    expect(container.querySelector(`#advanced-${key}`)?.getAttribute("aria-invalid")).toBe("true");
    expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(true);
    await edit(key, "");
    expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
  }
  await edit("temperature", "0");
  await edit("top_p", "0.9");
  await edit("parallel", "-1");
  expect(changed).toHaveBeenLastCalledWith({ temperature: 0, top_p: 0.9, parallel: -1 });
  await edit("parallel", "-2147483648");
  expect(changed).toHaveBeenLastCalledWith({ temperature: 0, top_p: 0.9, parallel: -2147483648 });
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
});

it("can clear saved overrides unsupported by the current engine without losing its supported values", async () => {
  const changed = await renderFields({ temperature: [] }, { temperature: 0, load_mode: "mmap" });
  expect(container.querySelector<HTMLInputElement>("#advanced-load_mode")!.disabled).toBe(true);
  const clear = [...container.querySelectorAll("button")].find(button => button.textContent === "Clear unsupported overrides")!;
  await act(async () => clear.click());
  expect(changed).toHaveBeenLastCalledWith({ temperature: 0 });
  expect(container.textContent).not.toContain("Clear unsupported overrides");
});

it("says Runtime has unsupported options beside its title, where it takes no height: the text whole on focus, the button never cut", async () => {
  vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue({ batch_size: [] });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  await act(async () => root.render(<RuntimeFields value={{ load_mode: "mmap" }} onChange={() => {}} onValidity={() => {}} placement={false} />));
  const clear = [...container.querySelectorAll("button")].find(button => button.textContent === "Clear unsupported overrides")!;
  expect(clear.className).toContain("shrink-0");
  expect(clear.parentElement!.className).toContain("absolute right-0 top-0");
  const text = clear.previousElementSibling as HTMLElement;
  expect(text.title).toBe("This setup contains options the current engine cannot use.");
  expect(text.tabIndex).toBe(0);
});

it("says a failed read beside Runtime's title, over the rows it leaves blank, and reads again on Retry", async () => {
  const get = vi.spyOn(api, "getAdvancedCapabilities").mockRejectedValueOnce(new Error("no engine")).mockResolvedValue({ batch_size: [] });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  await act(async () => root.render(<RuntimeFields value={{ load_mode: "mmap" }} onChange={() => {}} onValidity={() => {}} placement={false} />));
  const status = container.querySelector<HTMLElement>('[role="status"]')!;
  expect(status.className).toContain("absolute right-0 top-0");
  expect(status.querySelector<HTMLElement>("[title]")!.title).toBe("Could not read the engine’s supported options.");
  // The title and the rows give the box its height, and no second line stands in the same place.
  expect(container.querySelector("legend")!.textContent).toContain("Runtime");
  expect(container.querySelector<HTMLInputElement>("#advanced-batch_size")!.disabled).toBe(true);
  expect(container.textContent).not.toContain("Clear unsupported overrides");
  await act(async () => status.querySelector("button")!.click());
  expect(get).toHaveBeenCalledTimes(2);
  expect(container.textContent).not.toContain("Could not read");
  expect(container.textContent).toContain("Clear unsupported overrides");
});

it("resets invalid drafts even when no override has been committed", async () => {
  const changed = await renderFields({ top_p: [] });
  await edit("top_p", "1.5");
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(true);
  const reset = container.querySelector<HTMLButtonElement>('[aria-label="Reset Top P override"]')!;
  await act(async () => reset.click());
  expect(container.querySelector<HTMLInputElement>("#advanced-top_p")!.value).toBe("");
  expect(container.querySelector("#advanced-top_p")!.getAttribute("aria-invalid")).toBe("false");
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
  expect(changed).toHaveBeenLastCalledWith(null);
});

it("keeps an empty catalog visible with disabled controls and clears unsupported invalid values", async () => {
  const changed = await renderFields({}, { top_p: 2 });
  expect(container.querySelectorAll("fieldset")).toHaveLength(2);
  expect(container.textContent).toContain("Generation");
  expect(container.textContent).toContain("Runtime");
  expect(container.textContent).toContain("needs restart");
  expect(container.querySelectorAll("input:disabled")).toHaveLength(27);
  expect(container.querySelector("#advanced-top_p-help")!.textContent).toContain("does not advertise support");
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
  await act(async () => container.querySelector<HTMLButtonElement>('[aria-label="Reset Top P override"]')!.click());
  expect(changed).toHaveBeenLastCalledWith(null);
  expect(container.querySelector<HTMLInputElement>("#advanced-top_p")!.value).toBe("");
});

it("resets a valid override while preserving other fields and explains each supported field", async () => {
  const changed = await renderFields({ temperature: [], top_p: [] }, { temperature: 0.5, top_p: 0.8 });
  expect(container.querySelector("#advanced-temperature")!.getAttribute("aria-describedby")).toContain("advanced-temperature-help");
  expect(container.querySelector("#advanced-temperature-help")!.textContent).toContain("randomness");
  expect(container.textContent).toContain("Engine default: 0.8");
  expect(container.querySelector<HTMLInputElement>("#advanced-temperature")!.value).toBe("0.5");
  expect(container.textContent).toContain("Engine default: unavailable");
  await act(async () => container.querySelector<HTMLButtonElement>('[aria-label="Reset Temperature override"]')!.click());
  expect(changed).toHaveBeenLastCalledWith({ top_p: 0.8 });
});

it("rejects a zero repeat penalty and accepts the smallest reciprocal-safe float", async () => {
  const changed = await renderFields({ repeat_penalty: [] });
  await edit("repeat_penalty", "0");
  expect(container.querySelector("#advanced-repeat_penalty")!.getAttribute("aria-invalid")).toBe("true");
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(true);
  const minimum = 2 ** -128 + 2 ** -149;
  await edit("repeat_penalty", String(minimum));
  expect(changed).toHaveBeenLastCalledWith({ repeat_penalty: minimum });
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
});

it("retains signed penalties and prompt-cache overrides together", async () => {
  const changed = await renderFields({
    presence_penalty: [], frequency_penalty: [], cache_ram_mib: [], context_checkpoints: [],
  });
  await edit("presence_penalty", "-0.75");
  await edit("frequency_penalty", "0.5");
  await edit("cache_ram_mib", "-1");
  await edit("context_checkpoints", "-1");
  expect(changed).toHaveBeenLastCalledWith({
    presence_penalty: -0.75, frequency_penalty: 0.5, cache_ram_mib: -1, context_checkpoints: -1,
  });
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
});

it("refuses penalties outside the float range and invalid cache counts", async () => {
  const changed = await renderFields({
    presence_penalty: [], frequency_penalty: [], cache_ram_mib: [], context_checkpoints: [],
  });
  for (const [key, value] of [
    ["presence_penalty", "-3.5e38"], ["frequency_penalty", "3.5e38"],
    ["presence_penalty", "1e-300"], ["frequency_penalty", "-1e-300"],
    ["cache_ram_mib", "-2"], ["cache_ram_mib", "1.5"],
    ["context_checkpoints", "-2147483649"], ["context_checkpoints", "2147483648"],
  ]) {
    await edit(key, value);
    expect(container.querySelector(`#advanced-${key}`)!.getAttribute("aria-invalid")).toBe("true");
    expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(true);
    await edit(key, "");
  }
  expect(changed.mock.calls.every(([value]) => value === null)).toBe(true);
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
});

it("keeps unavailable penalty and cache controls disabled with their saved overrides visible", async () => {
  await renderFields({ temperature: [] }, { presence_penalty: -0.5, cache_ram_mib: 1024 });
  for (const key of ["presence_penalty", "frequency_penalty", "cache_ram_mib", "context_checkpoints"]) {
    expect(container.querySelector<HTMLInputElement>(`#advanced-${key}`)!.disabled).toBe(true);
    expect(container.querySelector(`#advanced-${key}-help`)!.textContent).toContain("does not advertise support");
  }
  expect(container.querySelector<HTMLInputElement>("#advanced-presence_penalty")!.value).toBe("-0.5");
  expect(container.querySelector<HTMLInputElement>("#advanced-cache_ram_mib")!.value).toBe("1024");
});

it("preserves exact stop strings while adding, removing and resetting overrides", async () => {
  const changed = await renderFields({ stop_strings: [], temperature: [] }, { temperature: 0.5, stop_strings: [" first "] });
  const button = (label: string) => container.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!;
  const picker = () => container.querySelector<HTMLSelectElement>('select[aria-label="Stop string shown"]')!;
  expect([...picker().options].map(option => option.textContent)).toEqual(["String 1 of 1"]);
  await act(async () => button("Add stop string").click());
  // Add shows the new string: one editor at a time, the picker names which.
  expect(container.querySelectorAll("textarea")).toHaveLength(1);
  expect([...picker().options].map(option => option.textContent)).toEqual(["String 1 of 2", "String 2 of 2"]);
  const second = container.querySelector<HTMLTextAreaElement>('textarea[aria-label="Stop string 2"]')!;
  await act(async () => {
    second.value = " line 1\nline 2 ";
    second.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(changed).toHaveBeenLastCalledWith({ temperature: 0.5, stop_strings: [" first ", " line 1\nline 2 "] });
  await act(async () => {
    picker().value = "0";
    picker().dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(container.querySelector<HTMLTextAreaElement>('textarea[aria-label="Stop string 1"]')!.value).toBe(" first ");
  await act(async () => button("Remove stop string 1").click());
  expect(changed).toHaveBeenLastCalledWith({ temperature: 0.5, stop_strings: [" line 1\nline 2 "] });
  await act(async () => container.querySelector<HTMLButtonElement>('button[aria-label="Reset Stop strings override"]')!.click());
  expect(changed).toHaveBeenLastCalledWith({ temperature: 0.5 });
});

it("keeps the stop strings' row the same for any number of strings", async () => {
  const shape = () => {
    const row = container.querySelector("#advanced-stop_strings")!.closest("[data-field-row]")!;
    return [...row.querySelectorAll("textarea,select,button")].map(element => element.tagName);
  };
  await renderFields({ stop_strings: [] }, {});
  const none = shape();
  expect(container.querySelector<HTMLSelectElement>('select[aria-label="Stop string shown"]')!.disabled).toBe(true);
  expect(container.querySelector<HTMLButtonElement>('button[aria-label="Remove stop string 1"]')!.disabled).toBe(true);
  await act(async () => root.unmount());
  vi.restoreAllMocks();
  root = createRoot(container);
  const many = Array.from({ length: 12 }, (_, index) => `stop ${index}\nsecond line`);
  const changed = await renderFields({ stop_strings: [] }, { stop_strings: many });
  expect(shape()).toEqual(none);
  expect(container.querySelectorAll("textarea")).toHaveLength(1);
  expect(container.querySelector("textarea")!.getAttribute("rows")).toBe("1");
  expect(container.querySelector<HTMLSelectElement>('select[aria-label="Stop string shown"]')!.options).toHaveLength(12);
  // Removing the last string leaves an empty list, as before.
  await act(async () => root.unmount());
  vi.restoreAllMocks();
  root = createRoot(container);
  const last = await renderFields({ stop_strings: [] }, { stop_strings: ["only"] });
  await act(async () => container.querySelector<HTMLButtonElement>('button[aria-label="Remove stop string 1"]')!.click());
  expect(last).toHaveBeenLastCalledWith({ stop_strings: [] });
  expect(changed).not.toHaveBeenCalled();
});

it("keeps unified cache inheritance distinct from explicit off and resets only that override", async () => {
  const changed = await renderFields({ kv_unified: ["true", "false"], kv_unified_per_slot: [] }, { kv_unified_per_slot: 4096 });
  expect(container.querySelector<HTMLSelectElement>("#advanced-kv_unified")!.value).toBe("");
  expect(container.textContent).toContain("Use a shared context cache.");
  expect(container.textContent).toContain("Automatic slot selection can enable the unified cache even when Off is requested.");
  await edit("kv_unified", "false");
  expect(changed).toHaveBeenLastCalledWith({ kv_unified: false, kv_unified_per_slot: 4096 });
  await edit("kv_unified", "true");
  expect(changed).toHaveBeenLastCalledWith({ kv_unified: true, kv_unified_per_slot: 4096 });
  await act(async () => container.querySelector<HTMLButtonElement>('[aria-label="Reset Unified context cache override"]')!.click());
  expect(changed).toHaveBeenLastCalledWith({ kv_unified_per_slot: 4096 });
  expect(container.querySelector<HTMLSelectElement>("#advanced-kv_unified")!.value).toBe("");
});

it("preserves signed per-slot sentinels and rejects values outside the engine integer range", async () => {
  const changed = await renderFields({ kv_unified_per_slot: [] });
  for (const value of ["-2147483648", "0", "2147483647"]) {
    await edit("kv_unified_per_slot", value);
    expect(changed).toHaveBeenLastCalledWith({ kv_unified_per_slot: Number(value) });
    expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
  }
  for (const value of ["-2147483649", "2147483648", "1.5"]) {
    await edit("kv_unified_per_slot", value);
    expect(container.querySelector("#advanced-kv_unified_per_slot")!.getAttribute("aria-invalid")).toBe("true");
    expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(true);
  }
});

it("shows unsupported explicit false without dropping its value", async () => {
  const changed = await renderFields({}, { kv_unified: false, kv_unified_per_slot: 4096 });
  expect(container.querySelector<HTMLInputElement>("#advanced-kv_unified")!.disabled).toBe(true);
  expect(container.querySelector<HTMLInputElement>("#advanced-kv_unified")!.value).toBe("Off");
  await act(async () => container.querySelector<HTMLButtonElement>('[aria-label="Reset Context per slot override"]')!.click());
  expect(changed).toHaveBeenLastCalledWith({ kv_unified: false });
});

it("offers only advertised split modes and preserves/reset their override", async () => {
  const changed = await renderFields({ split_mode: ["none", "layer", "row", "tensor"] });
  const select = container.querySelector<HTMLSelectElement>("#advanced-split_mode")!;
  expect([...select.options].map(option => option.value)).toEqual(["", "none", "layer", "row", "tensor"]);
  await edit("split_mode", "tensor");
  expect(changed).toHaveBeenLastCalledWith({ split_mode: "tensor" });
  expect(select.value).toBe("tensor");
  expect(select.closest("[data-field-row]")!.textContent).toContain("machine dependent");
  expect(select.closest("[data-field-row]")!.textContent).toContain("Override source: this launch");
  expect(select.closest("[data-field-row]")!.textContent).toContain("does not establish that the model fits");
  expect(select.closest("fieldset")!.querySelector("legend")!.textContent).toContain("needs restart");
  await act(async () => { container.querySelector<HTMLButtonElement>('[aria-label="Reset Split mode override"]')!.click(); });
  expect(changed).toHaveBeenLastCalledWith(null);
  expect(select.value).toBe("");
});

it("offers CPU MoE inheritance or enable only, and resets without emitting false", async () => {
  const changed = await renderFields({ cpu_moe: [] });
  const select = container.querySelector<HTMLSelectElement>("#advanced-cpu_moe")!;
  expect([...select.options].map(option => option.value)).toEqual(["", "true"]);
  await edit("cpu_moe", "true");
  expect(changed).toHaveBeenLastCalledWith({ cpu_moe: true });
  expect(select.closest("[data-field-row]")!.textContent).toContain("Override source: this launch");
  expect(select.closest("[data-field-row]")!.textContent).toContain("machine dependent");
  expect(select.closest("[data-field-row]")!.textContent).toContain("does not force GPU placement");
  await edit("cpu_moe", "");
  expect(changed).toHaveBeenLastCalledWith(null);
  await edit("cpu_moe", "true");
  await act(async () => { container.querySelector<HTMLButtonElement>('[aria-label="Reset CPU MoE weights override"]')!.click(); });
  expect(changed).toHaveBeenLastCalledWith(null);
  expect(select.value).toBe("");
});

it("keeps unsupported placement controls visible and preserves unavailable saved choices", async () => {
  await renderFields({ split_mode: ["none", "layer"] }, { split_mode: "tensor", cpu_moe: true });
  const split = container.querySelector<HTMLSelectElement>("#advanced-split_mode")!;
  expect(split.value).toBe("tensor");
  expect([...split.options].find(option => option.value === "tensor")?.disabled).toBe(true);
  const cpu = container.querySelector<HTMLInputElement>("#advanced-cpu_moe")!;
  expect(cpu.disabled).toBe(true);
  expect(cpu.value).toBe("On");
  expect(cpu.closest("[data-field-row]")!.textContent).toContain("does not advertise support");
});


it("keeps first-N CPU expert placement within 0..512 and distinguishes zero from inheritance", async () => {
  const changed = await renderFields({ n_cpu_moe: [] }, { cpu_moe: true });
  const input = container.querySelector<HTMLInputElement>("#advanced-n_cpu_moe")!;
  expect(input.value).toBe("");
  await edit("n_cpu_moe", "0");
  expect(changed).toHaveBeenLastCalledWith({ cpu_moe: true, n_cpu_moe: 0 });
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
  expect(input.closest("[data-field-row]")!.textContent).toContain("zero does not undo inherited CPU placement");
  expect(input.closest("[data-field-row]")!.textContent).toContain("N counts model layers, not MoE layers");
  expect(input.closest("[data-field-row]")!.textContent).toContain("Override source: this launch");
  expect(input.closest("[data-field-row]")!.textContent).toContain("machine dependent");
  expect(input.closest("fieldset")!.querySelector("legend")!.textContent).toContain("needs restart");
  await edit("n_cpu_moe", "512");
  expect(changed).toHaveBeenLastCalledWith({ cpu_moe: true, n_cpu_moe: 512 });
  for (const invalid of ["513", "-1", "1.5"]) {
    changed.mockClear();
    await edit("n_cpu_moe", invalid);
    expect(changed).not.toHaveBeenCalled();
    expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(true);
  }
  await act(async () => { container.querySelector<HTMLButtonElement>('[aria-label="Reset CPU expert placement: first N layers override"]')!.click(); });
  expect(changed).toHaveBeenLastCalledWith({ cpu_moe: true });
  expect(container.querySelector<HTMLInputElement>("#advanced-n_cpu_moe")!.value).toBe("");
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
});

it("retains an unavailable saved first-N override with a build qualification explanation", async () => {
  const changed = await renderFields({}, { n_cpu_moe: 0 });
  const input = container.querySelector<HTMLInputElement>("#advanced-n_cpu_moe")!;
  expect(input.disabled).toBe(true);
  expect(input.value).toBe("0");
  expect(input.closest("[data-field-row]")!.textContent).toContain("support or build qualification has not been established");
  expect(changed).not.toHaveBeenCalled();
});

it.each([{}, { temperature: [] }])("shows Draft model as unavailable without changing configuration for catalog %j", async caps => {
  const changed = await renderFields(caps, { temperature: 0.5 });
  const input = container.querySelector<HTMLInputElement>("#advanced-draft-model");
  expect(input).not.toBeNull();
  expect(input!.disabled).toBe(true);
  expect(input!.readOnly).toBe(true);
  expect(container.querySelector('label[for="advanced-draft-model"]')!.textContent).toBe("Draft model");
  expect(input!.closest("fieldset")!.querySelector("legend")!.textContent).toBe("Runtime · needs restart");
  const help = document.getElementById(input!.getAttribute("aria-describedby")!);
  expect(help!.textContent).toContain("cannot yet verify that the target and draft models are compatible");
  expect(help!.textContent).toContain("enough memory to run together");
  await act(async () => {
    input!.click();
    input!.dispatchEvent(new Event("input", { bubbles: true }));
    input!.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(changed).not.toHaveBeenCalled();
  expect(container.querySelector<HTMLInputElement>("#advanced-temperature")!.value).toBe("0.5");
  expect(container.querySelector<HTMLButtonElement>("[data-save]")!.disabled).toBe(false);
});
