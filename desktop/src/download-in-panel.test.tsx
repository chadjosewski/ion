// @vitest-environment jsdom
// + Download opens the download form in the server panel, in place of the row's content, which
// stays mounted under it. Close, a row chosen in the list, or a delete the panel must confirm shows
// the row's content again; the download's status stays pinned above Your models' list body.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type Preset, type PresetStore } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const GIB = 1024 ** 3;
const models: LocalModel[] = [
  { name: "a.gguf", path: "/m/a.gguf", size_bytes: 4.9 * GIB, context_length: null },
  { name: "b.gguf", path: "/m/b.gguf", size_bytes: 2 * GIB, context_length: null },
  { name: "c.gguf", path: "/m/c.gguf", size_bytes: 1 * GIB, context_length: null, incomplete: "missing shard 2 of 3" },
];

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
let store: PresetStore;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  store = { presets: [], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => store);
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(true);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "deletePlan").mockImplementation(async (path) => ({ model: path, remove: [], optional: [], keep: [], keep_count: 0, keep_bytes: 0, keep_folders: 0, keep_unreadable: 0, id: `plan:${path}`,
    usage: { presets: [], settings_extra_args: false, autostart: false, serving: [] }, review: `review:${path}` }));
  vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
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

/** A scroll class, as scripts/test-no-scroll.mjs counts them. */
const SCROLL = /\boverflow-(?:y-|x-)?(?:auto|scroll)\b/;
const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const button = (text: string, scope: ParentNode = container) => [...scope.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim() === text);
const form = () => container.querySelector<HTMLElement>('section[aria-label="Download a new model"]');
/** The form shows: it stays mounted, hidden, while the panel asks something over it. */
const formShown = () => form() !== null && form()!.closest("[hidden]") === null;
/** The row's content (the configuration card), and whether it shows: it stays mounted under the form. */
const card = () => container.querySelector<HTMLElement>('section[aria-label="Top card"]');
const cardShown = () => card() !== null && card()!.closest("[hidden]") === null;
const models_ = () => container.querySelector<HTMLElement>('section[aria-label="Your models"]')!;
async function render() {
  await act(async () => { root.render(<Home />); });
  await flush();
}
async function openDownload() {
  await click(button("+ Download", models_())!);
  expect(formShown()).toBe(true);
}
async function type(input: HTMLInputElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
async function menu(target: HTMLElement, label: string) {
  await act(async () => { target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  await click([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === label)!);
}
const slotButton = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")].find((b) => b.textContent === label);

it("opens the download form in the server panel, over the row's content, until Close", async () => {
  await render();
  await click(container.querySelector<HTMLElement>('[data-row-id="model:/m/a.gguf"]')!);
  expect(cardShown()).toBe(true);
  await openDownload();
  expect(models_().contains(form())).toBe(false);
  expect(card()).not.toBeNull();
  expect(cardShown()).toBe(false);
  expect(button("+ Download", models_())!.getAttribute("aria-pressed")).toBe("true");
  await click(button("Close", form()!)!);
  expect(form()).toBeNull();
  expect(cardShown()).toBe(true);
  expect(button("+ Download", models_())!.getAttribute("aria-pressed")).toBe("false");
});

it("shows a row chosen in the list in place of the form", async () => {
  await render();
  await openDownload();
  await click(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!);
  expect(form()).toBeNull();
  expect(cardShown()).toBe(true);
});

it("shows a partial download's delete confirmation over the form, and the same form again once it is cancelled", async () => {
  vi.spyOn(api, "downloadModel").mockResolvedValue({ status: "confirm_all", total_files: 214, total_bytes: 9 * GIB, revision: "a".repeat(40), plan_id: "p".repeat(40) });
  await render();
  await openDownload();
  // A typed repo, a cleared quant filter and the whole-repo confirmation its Start asked for.
  const [repo, quant] = [...form()!.querySelectorAll<HTMLInputElement>("input[type=text]")];
  await type(repo, "owner/big-repo");
  await type(quant, "");
  await click(button("Start download", form()!)!);
  expect(form()!.querySelector("[data-whole-repo]")?.textContent).toMatch(/every file in owner\/big-repo, 214 files/);
  await menu(container.querySelector<HTMLElement>('[data-incomplete="/m/c.gguf"]')!, "Delete partial download");
  expect(formShown()).toBe(false);
  const notice = container.querySelector<HTMLElement>('[data-notice="delete"]');
  expect(notice?.textContent).toMatch(/^Delete the partial download c\.gguf/);
  await click(slotButton("Cancel")!);
  expect(formShown()).toBe(true);
  const [repoAfter, quantAfter] = [...form()!.querySelectorAll<HTMLInputElement>("input[type=text]")];
  expect([repoAfter.value, quantAfter.value]).toEqual(["owner/big-repo", ""]);
  expect(form()!.querySelector("[data-whole-repo]")).not.toBeNull();
  expect(button("Confirm: download all 9.0 GB", form()!) ?? button("Confirm: download all 9 GB", form()!)).toBeDefined();
});

it("closes the form on a second + Download, as its Close does", async () => {
  await render();
  await openDownload();
  const plus = button("+ Download", models_())!;
  expect(plus.getAttribute("aria-pressed")).toBe("true");
  await click(plus);
  expect(form()).toBeNull();
  expect(plus.getAttribute("aria-pressed")).toBe("false");
  await click(plus);
  expect(formShown()).toBe(true);
});

/** A model row whose own auto-start preset needs the non-loopback bind confirmed: Set as auto-start
 *  default from its menu asks the server panel's question once `answer` resolves. */
function bindOnSave() {
  const own: Preset = { id: "p5", name: "a · auto-start", model_path: "/m/a.gguf", host: "0.0.0.0", port: 8080, created_at: 1 };
  store = { presets: [own], default_id: null, last_used: null };
  let answer: (value: { status: "confirm_nonloopback" }) => void = () => {};
  vi.spyOn(api, "updatePreset").mockImplementation(() => new Promise((resolve) => { answer = resolve as typeof answer; }));
  return { answer: () => answer({ status: "confirm_nonloopback" }) };
}
const bind = () => container.querySelector<HTMLElement>('[data-notice="bind"]');
const bindShown = () => bind() !== null && bind()!.closest("[hidden]") === null;

it("shows a bind confirmation that arrives while the form is open, and the same form once it is answered", async () => {
  const save = bindOnSave();
  await render();
  await menu(container.querySelector<HTMLElement>('[data-row-id="model:/m/a.gguf"]')!, "Set as auto-start default");
  await openDownload();
  await type(form()!.querySelector<HTMLInputElement>("input[type=text]")!, "owner/kept");
  await act(async () => { save.answer(); });
  await flush();
  expect(bindShown()).toBe(true);
  expect(formShown()).toBe(false);
  await click(slotButton("Cancel")!);
  expect(bind()).toBeNull();
  expect(formShown()).toBe(true);
  expect(form()!.querySelector<HTMLInputElement>("input[type=text]")!.value).toBe("owner/kept");
});

/** + Download, and whether it waits on the panel: marked disabled (aria-disabled, so it stays in
 *  the tab order and its reason is read), dimmed, with the reason as its title and description. */
const plus = () => button("+ Download", models_())!;
const WAIT = "Answer the question in the server panel first.";
const DELETING = "Wait for the delete under way to finish.";
function waits(reason = WAIT): boolean {
  const b = plus();
  const described = b.getAttribute("aria-describedby");
  const text = described ? document.getElementById(described)?.textContent : null;
  if (b.getAttribute("aria-disabled") !== "true") return false;
  expect(b.disabled).toBe(false);
  expect(b.className).toMatch(/aria-disabled:opacity-50/);
  expect(b.title).toBe(reason);
  expect(text).toBe(reason);
  return true;
}
function ready(): boolean {
  const b = plus();
  return !b.disabled && b.getAttribute("aria-disabled") === null && b.title === "" && b.getAttribute("aria-describedby") === null;
}
/** Enter on + Download with keyboard focus: it takes focus, and the key activates it as a browser does. */
async function enterOnPlus() {
  const b = plus();
  b.focus();
  expect(document.activeElement).toBe(b);
  await act(async () => {
    b.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    b.click();
  });
  await flush();
}

it("disables + Download while a bind confirmation waits, and opens nothing once it is answered", async () => {
  const save = bindOnSave();
  await render();
  expect(ready()).toBe(true);
  await menu(container.querySelector<HTMLElement>('[data-row-id="model:/m/a.gguf"]')!, "Set as auto-start default");
  await act(async () => { save.answer(); });
  await flush();
  expect(bindShown()).toBe(true);
  expect(waits()).toBe(true);
  await click(plus());
  expect(bindShown()).toBe(true);
  expect(form()).toBeNull();
  await click(slotButton("Cancel")!);
  expect(bind()).toBeNull();
  // Nothing was remembered: the form does not open on its own once the question is answered.
  expect(form()).toBeNull();
  expect(cardShown()).toBe(true);
  expect(ready()).toBe(true);
  await openDownload();
});

it("disables + Download while the panel asks about a delete, which stays until it is answered", async () => {
  await render();
  await menu(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!, "Delete model…");
  expect(container.querySelector('[data-notice="delete"]')).not.toBeNull();
  expect(waits()).toBe(true);
  await click(plus());
  // It stays in the tab order, and Enter on it does nothing either.
  await enterOnPlus();
  expect(form()).toBeNull();
  expect(form()).toBeNull();
  expect(container.querySelector('[data-notice="delete"]')).not.toBeNull();
  await click(slotButton("Cancel")!);
  expect(container.querySelector('[data-notice="delete"]')).toBeNull();
  expect(form()).toBeNull();
  expect(ready()).toBe(true);
  await openDownload();
  expect(api.deleteModel).not.toHaveBeenCalled();
});

it("says to wait for the delete, not to answer a question, while a delete is under way", async () => {
  let finish = () => {};
  vi.spyOn(api, "deleteModel").mockImplementation(() => new Promise<void>((resolve) => { finish = resolve; }));
  await render();
  await menu(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!, "Delete model…");
  expect(waits()).toBe(true);
  await click(slotButton("Delete")!);
  expect(container.querySelector('[data-notice="delete"]')!.textContent).toBe("Deleting b.gguf…");
  expect(waits(DELETING)).toBe(true);
  await enterOnPlus();
  expect(form()).toBeNull();
  await act(async () => { finish(); });
  await flush();
  expect(container.querySelector('[data-notice="delete"]')).toBeNull();
  expect(ready()).toBe(true);
});

it("keeps + Download in the tab order while it waits, with its reason read from it", async () => {
  await render();
  await menu(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!, "Delete model…");
  const b = plus();
  b.focus();
  expect(document.activeElement).toBe(b);
  expect(b.tabIndex).toBe(0);
  expect(b.getAttribute("aria-disabled")).toBe("true");
  expect(document.getElementById(b.getAttribute("aria-describedby")!)!.textContent).toBe(WAIT);
});

it("disables + Download while a click waits on the panel's unsaved changes", async () => {
  await render();
  await click(container.querySelector<HTMLElement>('[data-row-id="model:/m/a.gguf"] button[aria-pressed]')!);
  await type(container.querySelector<HTMLInputElement>("#ctx_size")!, "4096");
  expect(ready()).toBe(true);
  await click(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"] button[aria-pressed]')!);
  expect(container.querySelector('[data-notice="unsaved"]')).not.toBeNull();
  expect(waits()).toBe(true);
  await click(plus());
  expect(form()).toBeNull();
  expect(container.querySelector('[data-notice="unsaved"]')).not.toBeNull();
  await click(slotButton("Discard")!);
  expect(container.querySelector('[data-notice="unsaved"]')).toBeNull();
  expect(form()).toBeNull();
  expect(ready()).toBe(true);
});

it("disables + Download while a question shows over the open form, which returns once it is answered", async () => {
  await render();
  await openDownload();
  await menu(container.querySelector<HTMLElement>('[data-incomplete="/m/c.gguf"]')!, "Delete partial download");
  expect(formShown()).toBe(false);
  expect(waits()).toBe(true);
  expect(plus().getAttribute("aria-pressed")).toBe("false");
  await click(plus());
  expect(container.querySelector('[data-notice="delete"]')).not.toBeNull();
  await click(slotButton("Cancel")!);
  expect(formShown()).toBe(true);
  expect(ready()).toBe(true);
  expect(plus().getAttribute("aria-pressed")).toBe("true");
});

it("pins the download's status above the list body, outside it", async () => {
  useAppStore.setState({ download: { request_id: "r1", repo_id: "owner/model", current_file: "", file_index: 0, total_files: 0, bytes_done: 0, bytes_total: 0,
    overall_bytes_done: 0, overall_bytes_total: 0, status: "downloading", stage: "preparing" } });
  await render();
  const status = models_().querySelector("[data-download-status]")!;
  const body = models_().querySelector("[data-list-body]")!;
  expect(status).not.toBeNull();
  expect(body.className).toMatch(SCROLL);
  expect(body.contains(status)).toBe(false);
  expect(status.compareDocumentPosition(body) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect([...models_().querySelectorAll("*")].filter((el) => SCROLL.test(el.getAttribute("class") ?? ""))).toEqual([body]);
});

it("points the empty panel to + Download in Your models, which opens the form in its place", async () => {
  vi.spyOn(api, "listAllModels").mockResolvedValue([]);
  await render();
  const empty = container.querySelector<HTMLElement>("section")!;
  expect(empty.textContent).toBe("No model to start yet. Use + Download in Your models, or check the models folder in Settings.");
  await openDownload();
  expect(models_().contains(form())).toBe(false);
});

it("opens the form again to ask a whole-repo confirmation that comes after a row was chosen", async () => {
  let answer: (outcome: Awaited<ReturnType<typeof api.downloadModel>>) => void = () => {};
  vi.spyOn(api, "downloadModel").mockImplementation(() => new Promise((resolve) => { answer = resolve; }));
  await render();
  await openDownload();
  const [repo, quant] = [...form()!.querySelectorAll<HTMLInputElement>("input[type=text]")];
  await type(repo, "owner/big-repo");
  await type(quant, "");
  await click(button("Start download", form()!)!);
  // Preparing: a row chosen shows its content in place of the form.
  await click(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!);
  expect(formShown()).toBe(false);
  expect(cardShown()).toBe(true);
  // The size check asks for a confirmation: the form shows again, with the question.
  await act(async () => answer({ status: "confirm_all", total_files: 214, total_bytes: 9 * GIB, revision: "a".repeat(40), plan_id: "p".repeat(40) }));
  await flush();
  expect(formShown()).toBe(true);
  expect(form()!.querySelector("[data-whole-repo]")?.textContent).toMatch(/every file in owner\/big-repo, 214 files/);
});
