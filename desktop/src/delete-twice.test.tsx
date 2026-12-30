// @vitest-environment jsdom
// A model something names asks twice before it is deleted, and one gesture never answers both
// steps: Continue… only acknowledges, the second step's delete button stands where Continue… did
// not, and it stays disabled for a moment after it appears, so a double-click or a held Enter on
// Continue… deletes nothing. Focus goes from Continue… to the second step's Cancel, so a keyboard
// user keeps their place and a held Enter only cancels.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type DeletePlan, type LocalModel, type PresetStore } from "./api/tauri";
import { CONFIRM_DELAY_MS, deleteNotice } from "./components/home/TopCard";
import type { DeleteConfirmation } from "./components/home/ModelList";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const GIB = 1024 ** 3;
const models: LocalModel[] = [{ name: "a.gguf", path: "/m/a.gguf", size_bytes: 4.9 * GIB, context_length: null }];
const BREAK = "Delete model and break 1 preset";
/** The delete plan of a model alone in its folder: its own file goes, nothing else is there. */
async function planOf(path: string): Promise<DeletePlan> {
  const bytes = models.find((m) => m.path === path)?.size_bytes ?? 0;
  // A preset loads it, so its delete asks twice.
  const usage = { presets: [{ id: "p1", name: "coding-32k", is_default: false }], settings_extra_args: false, autostart: false, serving: [] };
  return { model: path, remove: [{ path: path.slice(path.lastIndexOf("/") + 1), bytes, kind: "file" }], optional: [], keep: [], keep_count: 0, keep_bytes: 0, keep_folders: 0, keep_unreadable: 0, id: `plan:${path}`, usage, review: `review:${path}` };
}


let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
let remove: MockInstance<typeof api.deleteModel>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const store: PresetStore = { presets: [], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockImplementation(async () => store);
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "modelUsage").mockRejectedValue(new Error("Home reads the typed usage the plan carries"));
  vi.spyOn(api, "deletePlan").mockImplementation(planOf);
  remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" }, serverBusy: false, pathsBusy: false });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  vi.useRealTimers();
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(previous);
  vi.restoreAllMocks();
});

const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
/** Fake time passing, with React's updates and the mocks' answers applied. */
const pass = async (ms: number) => { await act(async () => { await vi.advanceTimersByTimeAsync(ms); }); };
const slotButtons = () => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")];
const slotButton = (label: string) => slotButtons().find((b) => b.textContent === label);
const notice = () => container.querySelector<HTMLElement>('[data-notice="delete"]');

/** Home with the model's step 1 shown (Cancel, Continue…), then fake timers from here on. */
async function stepOne(): Promise<HTMLButtonElement> {
  await act(async () => { root.render(<Home />); });
  await flush();
  const row = container.querySelector<HTMLElement>('[data-row-id="model:/m/a.gguf"]')!;
  await act(async () => { row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  const item = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === "Delete model…")!;
  await act(async () => { item.click(); });
  await flush();
  expect(slotButtons().map((b) => b.textContent)).toEqual(["Cancel", "Continue…"]);
  vi.useFakeTimers();
  return slotButton("Continue…")!;
}

/** A held key on the focused element, as a browser repeats it: every `every` ms the key goes down
 *  again on whatever has focus now, and Enter activates a focused, enabled button. */
async function holdEnter(ms: number, every = 33) {
  for (let t = 0; t < ms; t += every) {
    const target = document.activeElement as HTMLElement | null;
    await act(async () => {
      target?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat: t > 0, bubbles: true, cancelable: true }));
      if (target instanceof HTMLButtonElement && !target.disabled) target.click();
      await vi.advanceTimersByTimeAsync(every);
    });
  }
}

it("deletes nothing on a double-click of Continue…", async () => {
  const proceed = await stepOne();
  await act(async () => { proceed.click(); proceed.click(); });
  await act(async () => { proceed.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
  await pass(0);
  expect(remove).not.toHaveBeenCalled();
  expect(notice()?.textContent).toBe("Delete a.gguf anyway? It breaks 1 preset: coding-32k. Deletes 1 file (4.9 GB): a.gguf.");
  // Continue… acknowledged once; clicked again, even after the delay, it never deletes.
  await pass(CONFIRM_DELAY_MS * 2);
  await act(async () => { proceed.click(); });
  await pass(0);
  expect(remove).not.toHaveBeenCalled();
});

/** The elements Tab and Shift+Tab move between, in document order: focusable, enabled, shown. */
function tabbable(): HTMLElement[] {
  return [...document.querySelectorAll<HTMLElement>("button, input, select, textarea, a[href], [tabindex]")]
    .filter((el) => !(el as HTMLButtonElement).disabled && el.tabIndex >= 0 && el.closest("[hidden], [inert]") === null);
}
/** Where Shift+Tab from the focused element goes. */
const before = () => { const order = tabbable(); return order[order.indexOf(document.activeElement as HTMLElement) - 1]; };

/** Enter once on the focused element, as a browser does: the key goes down and activates a button. */
async function enter() {
  const target = document.activeElement as HTMLElement | null;
  await act(async () => {
    target?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
    if (target instanceof HTMLButtonElement && !target.disabled) target.click();
  });
  await pass(0);
}

it("moves focus from Continue… to the second step's Cancel", async () => {
  const proceed = await stepOne();
  proceed.focus();
  await enter();
  expect(notice()?.textContent).toBe("Delete a.gguf anyway? It breaks 1 preset: coding-32k. Deletes 1 file (4.9 GB): a.gguf.");
  expect(document.activeElement).toBe(slotButton("Cancel"));
  expect(document.activeElement).not.toBe(document.body);
});

it("moves focus to the second step's Cancel after a click on Continue… left it on the page", async () => {
  const proceed = await stepOne();
  // The menu's pick gave focus back to the row's ⋯; a click elsewhere then left it on the page.
  expect(document.activeElement?.getAttribute("aria-haspopup")).toBe("menu");
  (document.activeElement as HTMLElement).blur();
  expect(document.activeElement).toBe(document.body);
  await act(async () => { proceed.click(); });
  await pass(0);
  expect(document.activeElement).toBe(slotButton("Cancel"));
});

it("leaves focus where it is when it was outside the notice", async () => {
  const proceed = await stepOne();
  const field = document.createElement("input");
  document.body.append(field);
  field.focus();
  await act(async () => { proceed.click(); });
  await pass(0);
  expect(slotButtons().map((b) => b.textContent)).toEqual([BREAK, "Cancel"]);
  expect(document.activeElement).toBe(field);
  field.remove();
});

it("cancels, and deletes nothing, while Enter is held on Continue… past the delay", async () => {
  const proceed = await stepOne();
  proceed.focus();
  expect(document.activeElement).toBe(proceed);
  const focused: (Element | null)[] = [];
  for (let t = 0; t < 2000; t += 200) {
    await holdEnter(200);
    focused.push(document.activeElement);
  }
  expect(remove).not.toHaveBeenCalled();
  // The repeat landed on the second step's Cancel: the delete was cancelled, not answered.
  expect(notice()).toBeNull();
  expect(slotButtons()).toEqual([]);
  expect(focused.some((el) => el instanceof HTMLButtonElement && el.textContent === BREAK)).toBe(false);
});

it("reaches the second step's delete button from Cancel with Shift+Tab once it is enabled", async () => {
  const proceed = await stepOne();
  proceed.focus();
  await enter();
  const cancel = slotButton("Cancel")!;
  expect(document.activeElement).toBe(cancel);
  // Disabled, it is skipped; Cancel comes right after it on the line.
  expect(before()).not.toBe(slotButton(BREAK));
  await pass(CONFIRM_DELAY_MS);
  expect(document.activeElement).toBe(cancel);
  expect(before()).toBe(slotButton(BREAK));
  before().focus();
  expect(document.activeElement).toBe(slotButton(BREAK));
  await enter();
  expect(remove.mock.calls).toEqual([["/m/a.gguf", "plan:/m/a.gguf", "review:/m/a.gguf", false, false]]);
});

it("puts the second step's delete button where Continue… was not, disabled for a moment, then deletes once", async () => {
  const proceed = await stepOne();
  const before = slotButtons().indexOf(proceed);
  await act(async () => { proceed.click(); });
  await pass(0);
  expect(slotButtons().map((b) => b.textContent)).toEqual([BREAK, "Cancel"]);
  const confirm = slotButton(BREAK)!;
  expect(slotButtons().indexOf(confirm)).not.toBe(before);
  expect(proceed.isConnected).toBe(false);
  // Visibly disabled as it appears: a click lands on nothing that deletes.
  expect(confirm.disabled).toBe(true);
  expect(confirm.getAttribute("aria-disabled")).toBe("true");
  expect(confirm.className).toMatch(/disabled:opacity-50/);
  await act(async () => { confirm.click(); });
  await pass(CONFIRM_DELAY_MS - 1);
  expect(confirm.disabled).toBe(true);
  expect(remove).not.toHaveBeenCalled();
  await pass(1);
  expect(confirm.disabled).toBe(false);
  expect(confirm.getAttribute("aria-disabled")).not.toBe("true");
  await act(async () => { confirm.click(); confirm.click(); });
  await pass(0);
  expect(remove.mock.calls).toEqual([["/m/a.gguf", "plan:/m/a.gguf", "review:/m/a.gguf", false, false]]);
});

it("acknowledges on Continue… and deletes only from the second step's button", async () => {
  const calls: string[] = [];
  const deletion = (step: DeleteConfirmation["step"]): DeleteConfirmation => ({
    key: "model:/m/a.gguf", kind: "model", name: "a.gguf", size: "4.9 GB", folder: "/m", uses: { presets: ["coding-32k"], other: [] }, step,
    onAcknowledge: () => calls.push("acknowledge"), onConfirmDelete: () => calls.push("delete"), onCancel: () => calls.push("cancel"),
  });
  const show = async (d: DeleteConfirmation) => { await act(async () => { root.render(<div data-notice-actions>{deleteNotice(d).actions}</div>); }); };
  await show(deletion("armed"));
  for (let i = 0; i < 3; i++) await act(async () => { slotButton("Continue…")!.click(); });
  expect(calls).toEqual(["acknowledge", "acknowledge", "acknowledge"]);
  calls.length = 0;
  vi.useFakeTimers();
  await show(deletion("acknowledged"));
  await pass(CONFIRM_DELAY_MS);
  await act(async () => { slotButton(BREAK)!.click(); });
  await act(async () => { slotButton("Cancel")!.click(); });
  expect(calls).toEqual(["delete", "cancel"]);
});

/** Step 1 with one offered file, its box ticked, then Continue… and the delay. */
async function tickAndContinue(): Promise<HTMLInputElement> {
  vi.spyOn(api, "deletePlan").mockImplementation(async (path) => ({ ...(await planOf(path)), optional: [{ path: "README.md", bytes: 5, kind: "file" }] }));
  const proceed = await stepOne();
  const box = () => container.querySelector<HTMLInputElement>('[data-notice-actions] input[type="checkbox"]')!;
  await act(async () => { box().click(); });
  await pass(0);
  await act(async () => { proceed.click(); });
  await pass(CONFIRM_DELAY_MS);
  expect(notice()?.textContent).toMatch(/^Delete a\.gguf anyway\?/);
  return box();
}

it("keeps a ticked box through Continue…, and sends it", async () => {
  expect((await tickAndContinue()).checked).toBe(true);
  await act(async () => { slotButton(BREAK)!.click(); });
  await pass(0);
  expect(remove.mock.calls).toEqual([["/m/a.gguf", "plan:/m/a.gguf", "review:/m/a.gguf", true, false]]);
});

it("sends a box unticked on the second step as unticked", async () => {
  const box = await tickAndContinue();
  await act(async () => { box.click(); });
  await pass(0);
  await act(async () => { slotButton(BREAK)!.click(); });
  await pass(0);
  expect(remove.mock.calls).toEqual([["/m/a.gguf", "plan:/m/a.gguf", "review:/m/a.gguf", false, false]]);
});
