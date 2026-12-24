// @vitest-environment jsdom
// The model list's delete review, by what it does: a review read after its Cancel, or after a paths
// change or while paths are busy, arms nothing; a list that goes away tells Home no delete waits;
// a partial download's delete sends the review the user confirmed; and a structured failure shows
// its message, not the object, for the delete and for every other action of the list.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type AutostartQuestion, type DeletePlan, type LaunchCheck, type LocalModel, type ModelUsage, type Preset, type PresetStore } from "./api/tauri";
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
  expect(remove.mock.calls).toEqual([["/m/c.gguf", "plan:/m/c.gguf", "review:/m/c.gguf", false]]);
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
