// @vitest-environment jsdom
// The models pane's one-line rows and their menu: a right-click opens it at the pointer, Delete
// confirms in the server panel for the row it selects, Rename writes the preset's saved
// configuration under the new name, and Set as auto-start default goes through the panel's own path.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type DeletePlan, type LocalModel, type ModelUsage, type Preset, type PresetStore } from "./api/tauri";
import { CONFIRM_DELAY_MS } from "./components/home/TopCard";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const GIB = 1024 ** 3;
const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 4.9 * GIB, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 2 * GIB, context_length: null },
];
const unused: ModelUsage = { presets: [], settings_extra_args: false, autostart: false, serving: [] };
/** What uses the model, as the next delete plan reports it. */
let usageNow: ModelUsage = unused;
/** The delete plan of a model alone in its folder: its own file goes, nothing else is there. */
async function planOf(path: string): Promise<DeletePlan> {
  const bytes = [...models, partial].find((m) => m.path === path)?.size_bytes ?? 0;
  return { model: path, remove: [{ path: path.slice(path.lastIndexOf("/") + 1), bytes, kind: "file" }], optional: [], keep: [], keep_count: 0, keep_bytes: 0, keep_folders: 0, keep_unreadable: 0, id: `plan:${path}`, usage: usageNow, review: `review:${path}` };
}
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
let store: PresetStore;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  store = { presets: [coding], default_id: null, last_used: null };
  usageNow = unused;
  vi.spyOn(api, "modelUsage").mockRejectedValue(new Error("Home reads the typed usage the plan carries"));
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ ...store, presets: [...store.presets] }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "deletePlan").mockImplementation(planOf);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false });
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

const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const row = (id: string) => container.querySelector<HTMLElement>(`[data-row-id="${id}"]`)!;
const selectedId = () => container.querySelector('button[aria-pressed="true"]')?.closest("[data-row-id]")?.getAttribute("data-row-id") ?? null;
const notice = () => container.querySelector<HTMLElement>('[data-notice="delete"]');
/** The second step's delete button takes clicks once it has been shown for a moment. */
const ready = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, CONFIRM_DELAY_MS + 50)); }); };
const slotButton = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")].find((b) => b.textContent === label);
async function rightClick(element: HTMLElement) {
  await act(async () => { element.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
}
async function choose(label: string) {
  const item = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === label);
  expect(item, label).toBeDefined();
  await click(item!);
}
async function render() {
  await act(async () => { root.render(<Home />); });
  await flush();
}

it("opens the row's menu at the pointer on a right-click, without selecting the row", async () => {
  await render();
  await rightClick(row("model:/m/b.gguf"));
  const menu = document.querySelector<HTMLElement>('[role="menu"]')!;
  expect(menu).not.toBeNull();
  expect(menu.style.position).toBe("fixed");
  expect([menu.style.left, menu.style.top]).toEqual(["40px", "50px"]);
  expect([...menu.querySelectorAll('[role="menuitem"]')].map((b) => b.firstChild?.textContent))
    .toEqual(["Delete model…", "Show in folder", "Set as auto-start default"]);
  expect(selectedId()).not.toBe("model:/m/b.gguf");
});

it("selects the row on Delete model…, confirms in the server panel and deletes on Delete", async () => {
  const planned = vi.spyOn(api, "deletePlan");
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  await rightClick(row("model:/m/b.gguf"));
  await choose("Delete model…");
  expect(selectedId()).toBe("model:/m/b.gguf");
  expect(planned.mock.calls).toEqual([["/m/b.gguf"]]);
  expect(notice()?.textContent).toBe("Delete b.gguf (2.0 GB) from /m? Deletes 1 file (2.0 GB): b.gguf.");
  expect(remove).not.toHaveBeenCalled();
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/b.gguf", "plan:/m/b.gguf", "review:/m/b.gguf", false, false]]);
});

it("names the presets a model's deletion breaks, and deletes only on a second confirmation that says so", async () => {
  usageNow = { ...unused, presets: [{ id: "p1", name: "coding-32k", is_default: false }, { id: "p2", name: "chat-8k", is_default: true }] };
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  await rightClick(row("model:/m/a.gguf"));
  await choose("Delete model…");
  // Step 1 names what the delete breaks; its Continue… deletes nothing.
  expect(notice()?.textContent).toBe("Delete a.gguf (4.9 GB) from /m? 2 presets use it: coding-32k, chat-8k (the default). Deleting breaks them. Deletes 1 file (4.9 GB): a.gguf.");
  expect([...container.querySelectorAll("[data-notice-actions] button")].map((b) => b.textContent)).toEqual(["Cancel", "Continue…"]);
  await click(slotButton("Continue…")!);
  expect(remove).not.toHaveBeenCalled();
  // Step 2: the button that deletes says what it breaks.
  expect(notice()?.textContent).toBe("Delete a.gguf anyway? It breaks 2 presets: coding-32k, chat-8k (the default). Deletes 1 file (4.9 GB): a.gguf.");
  expect([...container.querySelectorAll("[data-notice-actions] button")].map((b) => b.textContent)).toEqual(["Delete model and break 2 presets", "Cancel"]);
  await ready();
  await click(slotButton("Delete model and break 2 presets")!);
  expect(remove.mock.calls).toEqual([["/m/a.gguf", "plan:/m/a.gguf", "review:/m/a.gguf", false, false]]);
});

it("never lets the row menu's Delete skip a referenced model's second confirmation", async () => {
  usageNow = { ...unused, presets: [{ id: "p1", name: "coding-32k", is_default: false }] };
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  for (let i = 0; i < 3; i++) {
    await rightClick(row("model:/m/a.gguf"));
    await choose("Delete model…");
  }
  expect(remove).not.toHaveBeenCalled();
  expect(slotButton("Continue…")).toBeDefined();
  await click(slotButton("Continue…")!);
  await rightClick(row("model:/m/a.gguf"));
  await choose("Delete model…");
  expect(remove).not.toHaveBeenCalled();
  expect(slotButton("Delete model and break 1 preset")).toBeDefined();
  await ready();
  await click(slotButton("Delete model and break 1 preset")!);
  expect(remove.mock.calls).toEqual([["/m/a.gguf", "plan:/m/a.gguf", "review:/m/a.gguf", false, false]]);
});

it("asks twice for a model only auto-start names", async () => {
  usageNow = { ...unused, autostart: true };
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  await rightClick(row("model:/m/b.gguf"));
  await choose("Delete model…");
  expect(notice()?.textContent).toBe("Delete b.gguf (2.0 GB) from /m? Auto-start loads it at sign-in. Deleting breaks it. Deletes 1 file (2.0 GB): b.gguf.");
  await click(slotButton("Continue…")!);
  expect(remove).not.toHaveBeenCalled();
  expect(notice()?.textContent).toBe("Delete b.gguf anyway? Auto-start loads it at sign-in. Deletes 1 file (2.0 GB): b.gguf.");
  await ready();
  await click(slotButton("Delete anyway")!);
  expect(remove.mock.calls).toEqual([["/m/b.gguf", "plan:/m/b.gguf", "review:/m/b.gguf", false, false]]);
});

it("asks twice for a model Settings' Extra arguments name", async () => {
  usageNow = { ...unused, settings_extra_args: true };
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  await rightClick(row("model:/m/b.gguf"));
  await choose("Delete model…");
  expect(notice()?.textContent).toContain("Settings' Extra arguments name it. Deleting breaks it.");
  expect(slotButton("Delete")).toBeUndefined();
  await click(slotButton("Continue…")!);
  await ready();
  await click(slotButton("Delete anyway")!);
  expect(remove.mock.calls).toEqual([["/m/b.gguf", "plan:/m/b.gguf", "review:/m/b.gguf", false, false]]);
});

it("a serving model offers only Cancel", async () => {
  usageNow = { ...unused, presets: [{ id: "p1", name: "coding-32k", is_default: false }], serving: [{ kind: "external", name: "llama-server", pid: 4120 }] };
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  await rightClick(row("model:/m/b.gguf"));
  await choose("Delete model…");
  expect(notice()?.textContent).toContain("Stop the server before deleting b.gguf");
  expect(notice()?.textContent).toContain("llama-server");
  expect(notice()?.textContent).toContain("4120");
  expect([...container.querySelectorAll("[data-notice-actions] button")].map((b) => b.textContent)).toEqual(["Cancel"]);
  await rightClick(row("model:/m/b.gguf"));
  await choose("Delete model…");
  expect(remove).not.toHaveBeenCalled();
});

it("cancels the confirmation from the panel, and when another row is selected", async () => {
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  await rightClick(row("model:/m/b.gguf"));
  await choose("Delete model…");
  await click(slotButton("Cancel")!);
  expect(notice()).toBeNull();
  await rightClick(row("setup:p1"));
  await choose("Delete preset");
  expect(notice()?.textContent).toBe("Delete coding-32k?");
  await click(row("model:/m/b.gguf").querySelector<HTMLButtonElement>("button[aria-pressed]")!);
  expect(notice()).toBeNull();
  expect(remove).not.toHaveBeenCalled();
});

it("drops a Delete from another row's menu while the panel asks about its unsaved changes", async () => {
  await render();
  await click(row("model:/m/a.gguf").querySelector<HTMLButtonElement>("button[aria-pressed]")!);
  const ctx = container.querySelector<HTMLInputElement>("#ctx_size")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(ctx, "4096");
    ctx.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await rightClick(row("model:/m/b.gguf"));
  await choose("Delete model…");
  expect(container.querySelector('[data-notice="unsaved"]')).not.toBeNull();
  expect(notice()).toBeNull();
  expect(selectedId()).toBe("model:/m/a.gguf");
  // Discard goes on to the row; the Delete is not asked behind the user's back.
  await click(slotButton("Discard")!);
  expect(selectedId()).toBe("model:/m/b.gguf");
  expect(notice()).toBeNull();
});

it("shows a model's folder", async () => {
  const open = vi.spyOn(api, "openModelFolder").mockResolvedValue(undefined);
  await render();
  await rightClick(row("model:/m/a.gguf"));
  await choose("Show in folder");
  expect(open.mock.calls).toEqual([["/m/a.gguf"]]);
});

it("renames a preset inline: its saved configuration under the new name", async () => {
  const update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, model_path, host, port, options = {}) => {
    const written: Preset = { id, name, model_path, host, port, created_at: 1, ctx_size: options.ctx_size ?? null };
    store = { ...store, presets: [written] };
    return written;
  });
  await render();
  await rightClick(row("setup:p1"));
  await choose("Rename");
  const input = row("setup:p1").querySelector<HTMLInputElement>('input[aria-label="New name for coding-32k"]')!;
  expect(input.value).toBe("coding-32k");
  // In a narrow list the field takes the place of the row's status, or little of the name would show.
  expect(row("setup:p1").querySelector(".ml-auto")!.className).toContain("@max-xl/list:hidden");
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "coding-64k");
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  });
  await flush();
  expect(update.mock.calls.map((c) => [c[0], c[1], c[2], c[3], c[4], c[5]?.ctx_size, c[6]])).toEqual([["p1", "coding-64k", "/m/a.gguf", "127.0.0.1", 8080, 32768, false]]);
  expect(row("setup:p1").textContent).toContain("coding-64k");
  expect(row("setup:p1").querySelector("input")).toBeNull();
  expect(row("setup:p1").querySelector(".ml-auto")!.className).not.toContain("hidden");
});

it("asks before renaming a preset with network access, and writes it confirmed", async () => {
  store = { ...store, presets: [{ ...coding, host: "0.0.0.0" }] };
  const update = vi.spyOn(api, "updatePreset").mockImplementation(async (id, name, model_path, host, port, _options, confirmed) =>
    (confirmed ? { id, name, model_path, host, port, created_at: 1 } : { status: "confirm_nonloopback" }));
  await render();
  await rightClick(row("setup:p1"));
  await choose("Rename");
  const input = row("setup:p1").querySelector<HTMLInputElement>("input")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "lan");
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  });
  await flush();
  expect(row("setup:p1").textContent).toContain("0.0.0.0:8080");
  await click([...row("setup:p1").querySelectorAll("button")].find((b) => b.textContent === "Confirm save")!);
  expect(update.mock.calls.map((c) => [c[1], c[6]])).toEqual([["lan", false], ["lan", true]]);
});

it("asks before renaming a preset with options that act on this computer, naming them", async () => {
  const options = [{ option: "--tools", value: "all", place: "Extra arguments in Settings", allows: "Example." }];
  vi.spyOn(api, "updatePreset").mockResolvedValue({ status: "confirm_options", network: false, host: "127.0.0.1", options });
  await render();
  await rightClick(row("setup:p1"));
  await choose("Rename");
  const input = row("setup:p1").querySelector<HTMLInputElement>("input")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "lan");
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  });
  await flush();
  expect(row("setup:p1").textContent).toContain("Save a preset with --tools?\nExample: --tools all (Extra arguments in Settings).");
});

it("sets a model as the auto-start default from its menu through the panel's own path", async () => {
  const create = vi.spyOn(api, "createPreset").mockImplementation(async (name, model_path, host, port) => {
    const made: Preset = { id: "p9", name, model_path, host, port, created_at: 2 };
    store = { ...store, presets: [...store.presets, made] };
    return made;
  });
  const setDefault = vi.spyOn(api, "setDefaultPreset").mockResolvedValue({ rebound: true, note: null });
  await render();
  await rightClick(row("model:/m/b.gguf"));
  await choose("Set as auto-start default");
  expect(selectedId()).toBe("model:/m/b.gguf");
  expect(create.mock.calls.map((c) => c[0])).toEqual(["b · auto-start"]);
  expect(setDefault.mock.calls).toEqual([["p9"]]);
  expect(container.querySelector('[data-notice="default-saved"]')?.textContent).toBe("Auto-Start Default Saved");
});

const partial: LocalModel = { name: "c.gguf", path: "/m/c.gguf", size_bytes: 1 * GIB, context_length: null, incomplete: "missing shard 2 of 3" };

it("confirms a partial download's delete in the server panel, which no row selection moves", async () => {
  vi.spyOn(api, "listAllModels").mockResolvedValue([...models, partial]);
  const planned = vi.spyOn(api, "deletePlan");
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  await rightClick(container.querySelector<HTMLElement>('[data-incomplete="/m/c.gguf"]')!);
  await choose("Delete partial download");
  expect(planned.mock.calls).toEqual([["/m/c.gguf"]]);
  expect(notice()?.textContent).toBe("Delete the partial download c.gguf (1.0 GB) from /m? Deletes 1 file (1.0 GB): c.gguf.");
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/c.gguf", "plan:/m/c.gguf", "review:/m/c.gguf", false, false]]);
});

it("calls a model whose update was interrupted a model, not a partial download", async () => {
  const stuck: LocalModel = { ...partial, name: "owner__repo", path: "/m/owner__repo", incomplete: "update interrupted; ion could not undo it yet" };
  vi.spyOn(api, "listAllModels").mockResolvedValue([...models, stuck]);
  await render();
  await rightClick(container.querySelector<HTMLElement>('[data-incomplete="/m/owner__repo"]')!);
  await choose("Delete model…");
  expect(notice()?.textContent).toMatch(/^Delete owner__repo from \/m\?/);
});

it("confirms a partial download's delete on the empty panel, with no model to start", async () => {
  vi.spyOn(api, "listAllModels").mockResolvedValue([partial]);
  store = { presets: [], default_id: null, last_used: null };
  const remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  await render();
  expect(container.textContent).toContain("No model to start yet.");
  await rightClick(container.querySelector<HTMLElement>('[data-incomplete="/m/c.gguf"]')!);
  await choose("Delete partial download");
  expect(notice()?.textContent).toBe("Delete the partial download c.gguf (1.0 GB) from /m? Deletes 1 file (1.0 GB): c.gguf.");
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/c.gguf", "plan:/m/c.gguf", "review:/m/c.gguf", false, false]]);
});
