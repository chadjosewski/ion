// @vitest-environment jsdom
// The model list's delete review, by what it does: a review read after its Cancel, or after a paths
// change or while paths are busy, arms nothing; a list that goes away tells Home no delete waits;
// a partial download's delete sends the review the user confirmed; a click, an answer or a failure
// that belongs to a dropped delete changes nothing in the one asked next; and a structured failure
// shows its message, not the object, for the delete and for every other action of the list.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type AutostartQuestion, type DeletePlan, type LaunchCheck, type LocalModel, type ModelUsage, type Preset, type PresetRemoval, type PresetStore } from "./api/tauri";
import { ModelList, type DeleteConfirmation } from "./components/home/ModelList";
import { createCheckQueue } from "./lib/checkQueue";
import { homeRows } from "./lib/homeModel";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const GIB = 1024 ** 3;
const models: LocalModel[] = [{ name: "b.gguf", path: "/m/b.gguf", size_bytes: 2 * GIB, context_length: null }];
const partial: LocalModel = { name: "c.gguf", path: "/m/c.gguf", size_bytes: GIB, context_length: null, incomplete: "missing shard 2 of 3" };
const coding: Preset = { id: "p1", name: "coding-32k", model_path: "/m/b.gguf", host: "127.0.0.1", port: 8080, ctx_size: 32768, created_at: 1 };
const unused: ModelUsage = { presets: [], settings_extra_args: false, autostart: false, serving: [] };
const planFor = (path: string): DeletePlan => ({
  model: path, remove: [{ path: path.slice("/m/".length), bytes: GIB, kind: "file" }], optional: [], keep: [], keep_count: 0, keep_bytes: 0, keep_folders: 0, keep_unreadable: 0,
  id: `plan:${path}`, usage: unused, review: `review:${path}`,
});
const admit: LaunchCheck = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const failure = (message: string) => ({ error: { code: "fixture", retryable: false, message, detail: "diagnostic only" } });

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let planned: MockInstance<typeof api.deletePlan>;
let remove: MockInstance<typeof api.deleteModel>;
const store: PresetStore = { presets: [coding], default_id: null, last_used: null };

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.spyOn(api, "listAllModels").mockResolvedValue([...models, partial]);
  vi.spyOn(api, "listPresets").mockImplementation(async () => ({ ...store, presets: [...store.presets] }));
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(false);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "modelUsage").mockRejectedValue(new Error("Home reads the typed usage the plan carries"));
  planned = vi.spyOn(api, "deletePlan").mockImplementation(async (path) => planFor(path));
  remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
  vi.spyOn(events, "onExited").mockResolvedValue(() => {});
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.restoreAllMocks();
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const notice = () => container.querySelector<HTMLElement>('[data-notice="delete"]');
const slotButton = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")].find((b) => b.textContent === label);
const alerts = () => [...container.querySelectorAll<HTMLElement>('section[aria-label="Your models"] [role="alert"]')].map((a) => a.textContent);
async function menu(target: HTMLElement, label: string) {
  await act(async () => { target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  await click([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === label)!);
}
async function renderHome() {
  await act(async () => { root.render(<Home />); });
  await flush();
}
/** Delete model… on b.gguf's row, with the plan read held until `answer` resolves. */
async function askWithHeldPlan() {
  const answer = deferred<DeletePlan>();
  planned.mockReturnValueOnce(answer.promise);
  await renderHome();
  await menu(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!, "Delete model…");
  expect(notice()?.textContent).toBe("Checking what uses b.gguf…");
  return answer;
}

it("arms nothing with a review that arrives after its Cancel", async () => {
  const answer = await askWithHeldPlan();
  await click(slotButton("Cancel")!);
  expect(notice()).toBeNull();
  await act(async () => { answer.resolve(planFor("/m/b.gguf")); });
  await flush();
  expect(notice()).toBeNull();
  expect(remove).not.toHaveBeenCalled();
});

it.each([
  ["a paths change", () => { useAppStore.getState().invalidatePathData(); }],
  ["paths busy", () => { useAppStore.getState().setPathsBusy(true); }],
])("arms nothing with a review that arrives after %s", async (_, change) => {
  const answer = await askWithHeldPlan();
  await act(async () => { change(); });
  await flush();
  await act(async () => { answer.resolve(planFor("/m/b.gguf")); });
  await flush();
  expect(notice()).toBeNull();
  await act(async () => { useAppStore.getState().setPathsBusy(false); });
  await flush();
  expect(notice()).toBeNull();
  expect(planned).toHaveBeenCalledTimes(1);
});

it("tells Home no delete waits once the list goes away", async () => {
  const onDeletion = vi.fn<(deletion: DeleteConfirmation | null) => void>();
  const rows = homeRows(models, store, { host: "127.0.0.1", port: 8080 });
  const queue = createCheckQueue({ check: async () => admit }, Date.now);
  await act(async () => {
    root.render(<ModelList rows={rows} queue={queue} checksLaunches={false} selected={null} badges={{}} topView={null} runningRowId={null} switching={false}
      incomplete={[]} totalBytes={0} onSelect={() => {}} onChanged={() => {}} onDeletion={onDeletion} />);
  });
  await menu(container.querySelector<HTMLElement>('[data-row-id="setup:p1"]')!, "Delete preset");
  expect(onDeletion.mock.lastCall?.[0]).toMatchObject({ key: "setup:p1", step: "armed" });
  await act(async () => { root.render(null); });
  expect(onDeletion.mock.lastCall).toEqual([null]);
  queue.stop();
});

it("sends a partial download's reviewed plan id and review with its delete", async () => {
  await renderHome();
  await menu(container.querySelector<HTMLElement>('[data-incomplete="/m/c.gguf"]')!, "Delete partial download");
  expect(planned.mock.calls).toEqual([["/m/c.gguf"]]);
  expect(notice()?.textContent).toMatch(/^Delete the partial download c\.gguf \(1\.0 GB\) from \/m\?/);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/c.gguf", "plan:/m/c.gguf", "review:/m/c.gguf", false, false]]);
});

it("shows a structured failure's message, for the review and for the delete", async () => {
  planned.mockRejectedValueOnce(failure("The models folder cannot be read."));
  await renderHome();
  const row = () => container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!;
  await menu(row(), "Delete model…");
  expect(alerts()).toEqual(["Could not prepare the delete. The models folder cannot be read."]);
  expect(notice()).toBeNull();

  remove.mockRejectedValueOnce(failure("The model file is read-only."));
  await menu(row(), "Delete model…");
  await click(slotButton("Delete")!);
  expect(alerts()).toEqual(["Could not delete the model. The model file is read-only."]);
  expect(container.textContent).not.toContain("[object Object]");
  expect(container.textContent).not.toContain("diagnostic only");
});

it("shows a structured failure's message when a rename fails", async () => {
  vi.spyOn(api, "updatePreset").mockRejectedValueOnce(failure("The presets file is read-only."));
  await renderHome();
  const row = () => container.querySelector<HTMLElement>('[data-row-id="setup:p1"]')!;
  await menu(row(), "Rename");
  const input = row().querySelector<HTMLInputElement>('input[aria-label="New name for coding-32k"]')!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "coding-64k");
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  });
  await flush();
  expect(alerts()).toEqual(["Could not rename coding-32k. The presets file is read-only."]);
  expect(container.textContent).not.toContain("[object Object]");
  expect(container.textContent).not.toContain("diagnostic only");
});

it("shows a structured failure's message when Show in folder fails", async () => {
  vi.spyOn(api, "openModelFolder").mockRejectedValueOnce(failure("No file manager answered."));
  await renderHome();
  await menu(container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!, "Show in folder");
  expect(alerts()).toEqual(["Could not open the folder. No file manager answered."]);
  expect(container.textContent).not.toContain("[object Object]");
  expect(container.textContent).not.toContain("diagnostic only");
});

it("shows a structured failure's message when the question about auto-start cannot be read again", async () => {
  const asked: AutostartQuestion = {
    review: "r1", autostart: "bound", preset_name: "coding-32k", running: false, reason: null, presets: [], default_id: null, becomes_default: false,
  };
  const removePreset = vi.spyOn(api, "deletePreset")
    .mockResolvedValueOnce({ status: "confirm_autostart", ...asked })
    .mockRejectedValueOnce(failure("The task scheduler did not answer."));
  await renderHome();
  await menu(container.querySelector<HTMLElement>('[data-row-id="setup:p1"]')!, "Delete preset");
  expect(notice()?.textContent).toBe("Delete coding-32k?");
  await click(slotButton("Delete")!);
  expect(removePreset.mock.calls).toEqual([["p1", undefined]]);
  // Another page, then Home again: the list reads the question again.
  await act(async () => { useAppStore.getState().setPage("settings"); });
  await act(async () => { useAppStore.getState().setPage("home"); });
  await flush();
  expect(removePreset.mock.calls[1]).toEqual(["p1", { choice: "ask", review: "r1" }]);
  expect(alerts()).toEqual(["Could not read auto-start again. The task scheduler did not answer."]);
  expect(container.textContent).not.toContain("[object Object]");
  expect(container.textContent).not.toContain("diagnostic only");
});

const row = (id: string) => container.querySelector<HTMLElement>(`[data-row-id="${id}"]`)!;
const partialRow = () => container.querySelector<HTMLElement>('[data-incomplete="/m/c.gguf"]')!;
const conflict = (kind: string) => ({ error: { code: "conflict", retryable: true, message: "Nothing was deleted.", details: { kind } } });
const question: AutostartQuestion = {
  review: "r1", autostart: "bound", preset_name: "coding-32k", running: false, reason: null, presets: [{ id: "p2", name: "chat-8k" }], default_id: null, becomes_default: false,
};
const named: ModelUsage = { ...unused, presets: [{ id: "p1", name: "coding-32k", is_default: false }] };

it.each<[string, () => Promise<() => void>]>([
  ["Delete", async () => {
    await menu(row("model:/m/b.gguf"), "Delete model…");
    const button = slotButton("Delete")!;
    return () => button.click();
  }],
  ["Continue…", async () => {
    planned.mockResolvedValueOnce({ ...planFor("/m/b.gguf"), usage: named });
    await menu(row("model:/m/b.gguf"), "Delete model…");
    const button = slotButton("Continue…")!;
    return () => button.click();
  }],
  ["the offered files' box", async () => {
    planned.mockResolvedValueOnce({ ...planFor("/m/b.gguf"), optional: [{ path: "README.md", bytes: 5, kind: "file" }] });
    await menu(row("model:/m/b.gguf"), "Delete model…");
    const box = container.querySelector<HTMLInputElement>('[data-notice-actions] input[type="checkbox"]')!;
    return () => box.click();
  }],
  ["a choice about auto-start", async () => {
    vi.spyOn(api, "deletePreset").mockResolvedValueOnce({ status: "confirm_autostart", ...question });
    await menu(row("setup:p1"), "Delete preset");
    await click(slotButton("Delete")!);
    const select = container.querySelector<HTMLSelectElement>("[data-notice-actions] select")!;
    return () => {
      select.value = "remove";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    };
  }],
])("keeps a delete cancelled when %s is used right after Cancel, before the panel shows it", async (_, ask) => {
  await renderHome();
  const use = await ask();
  expect(notice()).not.toBeNull();
  await act(async () => { slotButton("Cancel")!.click(); use(); });
  await flush();
  expect(notice()).toBeNull();
  expect(remove).not.toHaveBeenCalled();
});

it.each<[string, (answer: ReturnType<typeof deferred<DeletePlan>>) => void]>([
  ["review", (answer) => answer.resolve({ ...planFor("/m/b.gguf"), usage: named })],
  ["failure", (answer) => answer.reject(failure("The models folder cannot be read."))],
])("keeps the delete asked next as it was reviewed when a cancelled one's %s arrives", async (_, settle) => {
  const answer = await askWithHeldPlan();
  await click(slotButton("Cancel")!);
  await menu(partialRow(), "Delete partial download");
  const asked = notice()!.textContent;
  expect(asked).toMatch(/^Delete the partial download c\.gguf/);
  await act(async () => { settle(answer); });
  await flush();
  expect(notice()?.textContent).toBe(asked);
  expect(alerts()).toEqual([]);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/c.gguf", "plan:/m/c.gguf", "review:/m/c.gguf", false, false]]);
});

it("drops a review still being read when another row is chosen", async () => {
  const answer = await askWithHeldPlan();
  await click(row("setup:p1"));
  expect(notice()).toBeNull();
  await act(async () => { answer.resolve(planFor("/m/b.gguf")); });
  await flush();
  expect(notice()).toBeNull();
});

it.each([
  ["the review changed", "review_changed"],
  ["earlier work holds the paths", "paths_busy"],
])("asks nothing again when a model's delete is refused as %s after a paths change dropped it", async (_, kind) => {
  const removed = deferred<undefined>();
  remove.mockReturnValueOnce(removed.promise);
  await renderHome();
  await menu(row("model:/m/b.gguf"), "Delete model…");
  await click(slotButton("Delete")!);
  expect(notice()?.textContent).toBe("Deleting b.gguf…");
  await act(async () => { useAppStore.getState().invalidatePathData(); });
  await flush();
  expect(notice()).toBeNull();
  await act(async () => { removed.reject(conflict(kind)); });
  await flush();
  expect(notice()).toBeNull();
  expect(planned).toHaveBeenCalledTimes(1);
  expect(remove).toHaveBeenCalledTimes(1);
  expect(alerts()).toHaveLength(1);
  expect(alerts()[0]).toContain("Nothing was deleted.");
});

it("says a preset was not deleted when the question about auto-start comes after a models folder change dropped its delete", async () => {
  const outcome = deferred<PresetRemoval>();
  vi.spyOn(api, "deletePreset").mockReturnValueOnce(outcome.promise);
  await renderHome();
  await menu(row("setup:p1"), "Delete preset");
  await click(slotButton("Delete")!);
  // The panel still shows the preset's row, but no delete of it waits any more.
  await act(async () => { useAppStore.getState().setPathsBusy(true); });
  await flush();
  expect(notice()).toBeNull();
  await act(async () => { outcome.resolve({ status: "confirm_autostart", ...question }); });
  await flush();
  expect(notice()).toBeNull();
  expect(alerts()).toEqual(["coding-32k was not deleted: auto-start starts it. Choose Delete preset on it again to decide what auto-start does instead."]);
});

it("deletes nothing on a Delete pressed as a models folder change begins", async () => {
  await renderHome();
  await menu(row("model:/m/b.gguf"), "Delete model…");
  await act(async () => {
    useAppStore.getState().setPathsBusy(true);
    slotButton("Delete")!.click();
  });
  await flush();
  expect(remove).not.toHaveBeenCalled();
  expect(notice()).toBeNull();
});

it("reviews nothing on a menu's Delete chosen as a models folder change begins", async () => {
  await renderHome();
  await act(async () => { row("model:/m/b.gguf").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  const item = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === "Delete model…")!;
  await act(async () => {
    useAppStore.getState().setPathsBusy(true);
    item.click();
  });
  await flush();
  expect(planned).not.toHaveBeenCalled();
  expect(notice()).toBeNull();
});

it.each<[string, (answer: ReturnType<typeof deferred<PresetRemoval>>) => void]>([
  ["is gone", (answer) => answer.resolve({ status: "deleted" })],
  ["cannot be read", (answer) => answer.reject(failure("The task scheduler did not answer."))],
])("keeps the delete asked next when a cancelled question about auto-start, read again, %s", async (_, settle) => {
  const again = deferred<PresetRemoval>();
  vi.spyOn(api, "deletePreset").mockResolvedValueOnce({ status: "confirm_autostart", ...question }).mockReturnValueOnce(again.promise);
  await renderHome();
  await menu(row("setup:p1"), "Delete preset");
  await click(slotButton("Delete")!);
  await act(async () => { useAppStore.getState().setPage("settings"); });
  await act(async () => { useAppStore.getState().setPage("home"); });
  await click(slotButton("Cancel")!);
  await menu(row("model:/m/b.gguf"), "Delete model…");
  const asked = notice()!.textContent;
  expect(asked).toMatch(/^Delete b\.gguf/);
  await act(async () => { settle(again); });
  await flush();
  expect(notice()?.textContent).toBe(asked);
  expect(alerts()).toEqual([]);
});

it("closes the question about auto-start and reads the presets again when its preset is gone", async () => {
  vi.spyOn(api, "deletePreset").mockResolvedValueOnce({ status: "confirm_autostart", ...question }).mockResolvedValueOnce({ status: "deleted" });
  await renderHome();
  await menu(row("setup:p1"), "Delete preset");
  await click(slotButton("Delete")!);
  expect(notice()?.textContent).toMatch(/^Choose what auto-start does instead/);
  const reads = vi.mocked(api.listPresets).mock.calls.length;
  await act(async () => { useAppStore.getState().setPage("settings"); });
  await act(async () => { useAppStore.getState().setPage("home"); });
  await flush();
  expect(notice()).toBeNull();
  expect(alerts()).toEqual([]);
  expect(vi.mocked(api.listPresets).mock.calls.length).toBeGreaterThan(reads);
});

it.each([
  ["a model", () => menu(row("model:/m/b.gguf"), "Delete model…")],
  ["a preset", () => menu(row("setup:p1"), "Delete preset")],
])("clears the last delete's failure when the delete of %s is asked", async (_, ask) => {
  planned.mockRejectedValueOnce(failure("The models folder cannot be read."));
  await renderHome();
  await menu(partialRow(), "Delete partial download");
  expect(alerts()).toHaveLength(1);
  await ask();
  expect(notice()).not.toBeNull();
  expect(alerts()).toEqual([]);
});

/** The list on its own, with what it hands Home; `show` renders it with these handlers. */
async function listAlone() {
  const rows = homeRows(models, store, { host: "127.0.0.1", port: 8080 });
  const queue = createCheckQueue({ check: async () => admit }, Date.now);
  const show = async (onDeletion: (deletion: DeleteConfirmation | null) => void, onChanged: () => void) => {
    await act(async () => {
      root.render(<ModelList rows={rows} queue={queue} checksLaunches={false} selected={null} badges={{}} topView={null} runningRowId={null} switching={false}
        incomplete={[partial]} totalBytes={0} onSelect={() => {}} onChanged={onChanged} onDeletion={onDeletion} />);
    });
  };
  return { show, stop: () => queue.stop() };
}

it("does nothing to the delete waiting now on the buttons of an earlier one", async () => {
  const optional: DeletePlan["optional"] = [{ path: "README.md", bytes: 5, kind: "file" }];
  const picture: DeletePlan["picture"] = { files: [{ path: "mmproj.gguf", bytes: 5, kind: "file" }], along: [], usage: { ...named, presets: [] } };
  planned.mockImplementation(async (path) => ({ ...planFor(path), optional, picture, usage: named }));
  const onDeletion = vi.fn<(deletion: DeleteConfirmation | null) => void>();
  const { show, stop } = await listAlone();
  await show(onDeletion, () => {});
  const last = () => onDeletion.mock.lastCall![0];
  await menu(row("model:/m/b.gguf"), "Delete model…");
  const earlier = last()!;
  expect(earlier).toMatchObject({ key: "model:/m/b.gguf", step: "armed", includeOptional: false });
  await menu(partialRow(), "Delete partial download");
  expect(last()).toMatchObject({ key: "model:/m/c.gguf", step: "armed", includeOptional: false });
  await act(async () => {
    earlier.onIncludeOptional!(true);
    earlier.onIncludePicture!(true);
    earlier.onAcknowledge();
    earlier.onConfirmDelete();
  });
  await flush();
  expect(last()).toMatchObject({ key: "model:/m/c.gguf", step: "armed", includeOptional: false, includePicture: false });
  // A picture file ticked by a stale click asks again for what uses it.
  await act(async () => { last()!.onAcknowledge(); });
  await act(async () => { last()!.onIncludePicture!(true); });
  expect(last()).toMatchObject({ key: "model:/m/c.gguf", step: "armed" });
  await act(async () => { last()!.onIncludePicture!(false); });
  // The one waiting now takes its own.
  await act(async () => { last()!.onIncludeOptional!(true); });
  await act(async () => { last()!.onAcknowledge(); });
  expect(last()).toMatchObject({ key: "model:/m/c.gguf", step: "acknowledged", includeOptional: true });
  expect(remove).not.toHaveBeenCalled();
  await act(async () => { last()!.onConfirmDelete(); });
  await flush();
  expect(remove.mock.calls).toEqual([["/m/c.gguf", "plan:/m/c.gguf", "review:/m/c.gguf", true, false]]);
  stop();
});

it("tells Home through the handlers it has now, not those of when the delete was asked", async () => {
  const first = { deletion: vi.fn<(deletion: DeleteConfirmation | null) => void>(), changed: vi.fn() };
  const now = { deletion: vi.fn<(deletion: DeleteConfirmation | null) => void>(), changed: vi.fn() };
  const { show, stop } = await listAlone();
  await show(first.deletion, first.changed);
  await menu(row("model:/m/b.gguf"), "Delete model…");
  const waiting = first.deletion.mock.lastCall![0]!;
  first.deletion.mockClear();
  await show(now.deletion, now.changed);
  expect(now.deletion).not.toHaveBeenCalled();
  await act(async () => { waiting.onConfirmDelete(); });
  await flush();
  expect(remove).toHaveBeenCalledTimes(1);
  expect(now.deletion.mock.lastCall).toEqual([null]);
  expect(now.changed).toHaveBeenCalledTimes(1);
  expect(first.deletion).not.toHaveBeenCalled();
  expect(first.changed).not.toHaveBeenCalled();
  stop();
});
