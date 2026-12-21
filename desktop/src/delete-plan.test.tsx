// @vitest-environment jsdom
// A model's delete confirmation says what it deletes, offers and keeps, file by file, and the
// delete sends the plan the user reviewed: its id, and whether the offered files go too, which
// they do only when the user ticks the box.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type DeletePlan, type LocalModel, type PresetStore } from "./api/tauri";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const GIB = 1024 ** 3;
const models: LocalModel[] = [{ name: "b.gguf", path: "/m/o__r/b.gguf", size_bytes: 2 * GIB, context_length: null }];
const plan: DeletePlan = {
  model: "/m/o__r/b.gguf",
  remove: [{ path: "o__r/b.gguf", bytes: 2 * GIB }],
  optional: [{ path: "o__r/README.md", bytes: 4856 }, { path: "o__r/LICENSE", bytes: 1100 }],
  keep: [{ path: "o__r/notes.txt", bytes: 10 }],
  keep_count: 1,
  keep_bytes: 10,
  id: "plan-1",
};

let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const previous = useAppStore.getState();
let remove: MockInstance<typeof api.deleteModel>;
let planned: MockInstance<typeof api.deletePlan>;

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
  vi.spyOn(api, "modelUsage").mockResolvedValue([]);
  planned = vi.spyOn(api, "deletePlan").mockResolvedValue(plan);
  remove = vi.spyOn(api, "deleteModel").mockResolvedValue(undefined);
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
const notice = () => container.querySelector<HTMLElement>('[data-notice="delete"]');
const slotButton = (label: string) => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")].find((b) => b.textContent === label);
const optionalBox = () => container.querySelector<HTMLInputElement>('[data-notice-actions] input[type="checkbox"]');

/** Home with Delete model… chosen on the row: the confirmation shows in the server panel. */
async function askToDelete(path = "/m/o__r/b.gguf") {
  await act(async () => { root.render(<Home />); });
  await flush();
  const row = container.querySelector<HTMLElement>(`[data-row-id="model:${path}"]`)!;
  await act(async () => { row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  const item = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === "Delete model…")!;
  await click(item);
}

it("lists what the delete removes and keeps, and offers the rest unticked", async () => {
  await askToDelete();
  expect(planned.mock.calls).toEqual([["/m/o__r/b.gguf"]]);
  expect(notice()?.textContent).toBe(
    "Delete b.gguf (2.0 GB) from /m/o__r? Deletes 1 file (2.0 GB): b.gguf. 2 files came with it and stay unless ticked: README.md, LICENSE. Keeps 1 other file (10.0 B) in this folder: notes.txt.",
  );
  const box = optionalBox()!;
  expect(box).not.toBeNull();
  expect(box.checked).toBe(false);
  const label = box.closest("label")!;
  expect(label.textContent).toBe("Also remove 2 files that came with this model");
  expect(label.title).toBe("README.md, LICENSE");
});

it("sends the reviewed plan's id, and keeps the offered files unless the box is ticked", async () => {
  await askToDelete();
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/b.gguf", "plan-1", false]]);

  remove.mockClear();
  await askToDelete();
  await click(optionalBox()!);
  expect(optionalBox()!.checked).toBe(true);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/b.gguf", "plan-1", true]]);
});

it("names the first five files and counts the rest, and offers nothing when nothing qualifies", async () => {
  const shards = Array.from({ length: 7 }, (_, i) => ({ path: `o__r/b-0000${i + 1}-of-00007.gguf`, bytes: GIB }));
  planned.mockResolvedValue({ ...plan, remove: shards, optional: [], keep: [], keep_count: 0, keep_bytes: 0 });
  await askToDelete();
  expect(notice()?.textContent).toBe(
    "Delete b.gguf (2.0 GB) from /m/o__r? Deletes 7 files (7.0 GB): b-00001-of-00007.gguf, b-00002-of-00007.gguf, b-00003-of-00007.gguf, b-00004-of-00007.gguf, b-00005-of-00007.gguf and 2 more.",
  );
  expect(optionalBox()).toBeNull();
});

it("shows a refused plan as the delete's error and deletes nothing", async () => {
  planned.mockRejectedValue({ error: { code: "conflict", message: "x.gguf is still downloading. Let the download finish, then delete the model.", retryable: false } });
  await askToDelete();
  expect(notice()).toBeNull();
  expect(container.textContent).toContain("x.gguf is still downloading.");
  expect(remove).not.toHaveBeenCalled();
});

it("counts every kept file, the ones the plan does not name included", async () => {
  const kept = Array.from({ length: 50 }, (_, i) => ({ path: `o__r/notes/${String(i).padStart(2, "0")}.txt`, bytes: 2 }));
  planned.mockResolvedValue({ ...plan, optional: [], keep: kept, keep_count: 60, keep_bytes: 120 });
  await askToDelete();
  expect(notice()?.textContent).toBe(
    "Delete b.gguf (2.0 GB) from /m/o__r? Deletes 1 file (2.0 GB): b.gguf. Keeps 60 other files (120.0 B) in this folder: notes/00.txt, notes/01.txt, notes/02.txt, notes/03.txt, notes/04.txt and 55 more.",
  );
});

it("starts every model's confirmation with the box unticked", async () => {
  vi.spyOn(api, "listAllModels").mockResolvedValue([...models, { name: "c.gguf", path: "/m/o__r/c.gguf", size_bytes: GIB, context_length: null }]);
  planned.mockImplementation(async (path) => ({ ...plan, model: path, id: `plan:${path}` }));
  await askToDelete();
  await click(optionalBox()!);
  expect(optionalBox()!.checked).toBe(true);

  await askToDelete("/m/o__r/c.gguf");
  expect(notice()?.textContent).toContain("Delete c.gguf");
  expect(optionalBox()!.checked).toBe(false);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/c.gguf", "plan:/m/o__r/c.gguf", false]]);
});
