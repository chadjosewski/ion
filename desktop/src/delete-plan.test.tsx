// @vitest-environment jsdom
// A model's delete confirmation says what it deletes, offers and keeps, file by file, and the
// delete sends the review the user confirmed: the plan's id, its review token, and whether the
// offered files go too, which they do only when the user ticks the box. A review the backend finds
// changed is shown again.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type DeletePlan, type IonErrorEnvelope, type LocalModel, type ModelUsage, type PlanFile, type PresetStore } from "./api/tauri";
import { CONFIRM_DELAY_MS } from "./components/ui/DelayedButton";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const GIB = 1024 ** 3;
const models: LocalModel[] = [{ name: "b.gguf", path: "/m/o__r/b.gguf", size_bytes: 2 * GIB, context_length: null }];
const file = (path: string, bytes: number): PlanFile => ({ path, bytes, kind: "file" });
const unused: ModelUsage = { presets: [], settings_extra_args: false, autostart: false, serving: [] };
const plan: DeletePlan = {
  model: "/m/o__r/b.gguf",
  remove: [file("o__r/b.gguf", 2 * GIB)],
  optional: [file("o__r/README.md", 4856), file("o__r/LICENSE", 1100)],
  keep: [file("o__r/notes.txt", 10)],
  keep_count: 1,
  keep_bytes: 10,
  keep_folders: 0,
  keep_unreadable: 0,
  id: "plan-1",
  usage: unused,
  review: "r1",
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
  vi.spyOn(api, "modelUsage").mockRejectedValue(new Error("Home reads the typed usage the plan carries"));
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

it("sends the reviewed plan's id and review, and keeps the offered files unless the box is ticked", async () => {
  await askToDelete();
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/b.gguf", "plan-1", "r1", false, false]]);

  remove.mockClear();
  await askToDelete();
  await click(optionalBox()!);
  expect(optionalBox()!.checked).toBe(true);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/b.gguf", "plan-1", "r1", true, false]]);
});

const none = { optional: [], keep: [], keep_count: 0, keep_bytes: 0 };

it("names every file beside one set's shards, sizes the question by what goes, and offers nothing when nothing qualifies", async () => {
  const shards = Array.from({ length: 6 }, (_, i) => file(`o__r/model-0000${i + 1}-of-00006.safetensors`, GIB));
  planned.mockResolvedValue({ ...plan, ...none, remove: [...shards, file("o__r/my-lora.safetensors", GIB)] });
  await askToDelete();
  expect(notice()?.textContent).toBe(
    "Delete b.gguf (7.0 GB) from /m/o__r? Deletes 7 files (7.0 GB): model-00001-of-00006.safetensors (6 shards), my-lora.safetensors.",
  );
  // The tooltip has the whole text too.
  expect(notice()?.querySelector("[data-full-text]")?.getAttribute("title")).toBe(notice()?.textContent);
  expect(optionalBox()).toBeNull();
});

it("leaves out no name of unrelated files", async () => {
  const names = ["adapter.pt", "b.gguf", "c.bin", "d.bin", "e.bin", "optimizer.pt", "zeta.safetensors"];
  planned.mockResolvedValue({ ...plan, ...none, remove: names.map((n) => file(`o__r/${n}`, GIB)) });
  await askToDelete();
  expect(notice()?.textContent).toContain(`Deletes 7 files (7.0 GB): ${names.join(", ")}.`);
});

it("shares an entry only among the shards of one set", async () => {
  const names = ["a-00001-of-00002.gguf", "a-00001-of-00003.gguf", "a-00002-of-00002.gguf", "a-00003-of-00003.gguf.part", "a-00009-of-00003.gguf", "b-00001-of-00002.gguf"];
  planned.mockResolvedValue({ ...plan, ...none, remove: names.map((n) => file(`o__r/${n}`, GIB)) });
  await askToDelete();
  expect(notice()?.textContent).toContain(
    ": a-00001-of-00002.gguf (2 shards), a-00001-of-00003.gguf, a-00003-of-00003.gguf.part, a-00009-of-00003.gguf, b-00001-of-00002.gguf.",
  );
});

it("says one offered file as one", async () => {
  planned.mockResolvedValue({ ...plan, ...none, optional: [file("o__r/README.md", 5)] });
  await askToDelete();
  expect(notice()?.textContent).toContain(" 1 file came with it and stays unless ticked: README.md.");
  expect(optionalBox()!.closest("label")!.textContent).toBe("Also remove 1 file that came with this model");
});

it("names kept folders as folders, with no size of their own", async () => {
  const old: PlanFile = { path: "o__r/old", bytes: null, kind: "folder" };
  const odd: PlanFile = { path: "o__r/odd", bytes: null, kind: "unreadable" };
  planned.mockResolvedValue({ ...plan, ...none, keep: [file("o__r/notes.txt", 10), odd, old], keep_count: 3, keep_bytes: 10, keep_folders: 1, keep_unreadable: 1 });
  await askToDelete();
  expect(notice()?.textContent).toContain(
    " Keeps 1 other file, 1 folder and 1 unreadable item (at least 10.0 B) in this folder: notes.txt, odd (unreadable), old (folder).",
  );

  await click(slotButton("Cancel")!);
  planned.mockResolvedValue({ ...plan, ...none, keep: [old], keep_count: 1, keep_folders: 1 });
  await askToDelete();
  expect(notice()?.textContent).toContain(" Keeps 1 folder in this folder: old (folder).");
});

it("says that only the link goes when the model's folder is one", async () => {
  planned.mockResolvedValue({ ...plan, ...none, remove: [{ path: "linked", bytes: null, kind: "folder" }] });
  await askToDelete();
  expect(notice()?.textContent).toBe("Delete b.gguf from /m/o__r? Deletes only the link to a folder: linked.");
});

it("never says only a link goes when a file goes too", async () => {
  planned.mockResolvedValue({ ...plan, ...none, remove: [{ path: "m/extra.safetensors", bytes: null, kind: "folder" }, file("m/model.safetensors", 5 * GIB)] });
  await askToDelete();
  expect(notice()?.textContent).toContain(" Deletes 2 files (at least 5.0 GB): extra.safetensors, model.safetensors.");
  expect(notice()?.textContent).not.toContain("only the link");
});

it("names a shard whose name differs in case on its own", async () => {
  planned.mockResolvedValue({ ...plan, ...none, remove: ["m-00001-of-00002.gguf", "m-00002-OF-00002.gguf", "m-00002-of-00002.gguf"].map((n) => file(`o__r/${n}`, GIB)) });
  await askToDelete();
  expect(notice()?.textContent).toContain(": m-00001-of-00002.gguf (2 shards), m-00002-OF-00002.gguf.");
});

/** A message the UI never shows for a typed conflict: it acts on the kind, never on these words. */
const UNREAD = "Refused for a reason only the kind tells.";
const conflict = (message: string, details?: Record<string, unknown>): IonErrorEnvelope => ({ error: { code: "conflict", message, retryable: true, details } });

it("a plain conflict closes; a review change asks again with the box unticked", async () => {
  remove.mockRejectedValueOnce({ error: { code: "conflict", message: "Wait for the active download to finish or cancel before deleting a model.", retryable: false } });
  await askToDelete();
  await click(optionalBox()!);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/b.gguf", "plan-1", "r1", true, false]]);
  expect(container.textContent).toContain("Wait for the active download to finish");
  expect(notice()).toBeNull();

  // The files changed: the backend refuses with the typed kind, and the review shows again.
  remove.mockRejectedValueOnce(conflict(UNREAD, { kind: "review_changed", changed: ["files"] }));
  planned.mockResolvedValue({ ...plan, id: "plan-2", review: "r2" });
  await askToDelete();
  await click(optionalBox()!);
  await click(slotButton("Delete")!);
  expect(planned).toHaveBeenCalledTimes(3);
  expect(notice()?.textContent).toMatch(/^This changed since you reviewed it\. Delete b\.gguf/);
  expect(container.textContent).not.toContain(UNREAD);
  expect(optionalBox()!.checked).toBe(false);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls[2]).toEqual(["/m/o__r/b.gguf", "plan-2", "r2", false, false]);
});

it("asks again, with the second confirmation, when a preset appeared after review", async () => {
  remove.mockRejectedValueOnce(conflict(UNREAD, { kind: "review_changed", changed: ["usage"] }));
  await askToDelete();
  expect(slotButton("Delete")).toBeDefined();
  planned.mockResolvedValue({ ...plan, usage: { ...unused, presets: [{ id: "p", name: "coding-32k", is_default: false }] }, review: "r2" });
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/b.gguf", "plan-1", "r1", false, false]]);
  // Nothing was deleted, and the review shows again with the preset it now breaks: Continue…, not Delete.
  expect(notice()?.textContent).toContain("This changed since you reviewed it.");
  expect(notice()?.textContent).toContain("coding-32k");
  expect(slotButton("Delete")).toBeUndefined();
  await click(slotButton("Continue…")!);
  await act(async () => { await new Promise((resolve) => setTimeout(resolve, CONFIRM_DELAY_MS + 50)); });
  await click(slotButton("Delete model and break 1 preset")!);
  expect(remove.mock.calls[1]).toEqual(["/m/o__r/b.gguf", "plan-1", "r2", false, false]);
});

it("shows a refused plan as the delete's error and deletes nothing", async () => {
  planned.mockRejectedValue({ error: { code: "conflict", message: "x.gguf is still downloading. Let the download finish, then delete the model.", retryable: false } });
  await askToDelete();
  expect(notice()).toBeNull();
  expect(container.textContent).toContain("x.gguf is still downloading.");
  expect(remove).not.toHaveBeenCalled();
});

it("counts every kept file, the ones the plan does not name included", async () => {
  const kept = Array.from({ length: 50 }, (_, i) => file(`o__r/notes/${String(i).padStart(2, "0")}.txt`, 2));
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
  expect(remove.mock.calls).toEqual([["/m/o__r/c.gguf", "plan:/m/o__r/c.gguf", "r1", false, false]]);
});

const busy = {
  error: {
    code: "conflict",
    message: "ion is still finishing an earlier model or path change, so nothing was changed. Try again in a moment.",
    retryable: true,
    details: { kind: "paths_busy" },
  },
};

it("keeps the confirmation armed as it was when the delete reports busy, and the same click deletes later", async () => {
  remove.mockRejectedValueOnce(busy);
  await askToDelete();
  await click(optionalBox()!);
  await click(slotButton("Delete")!);
  expect(remove.mock.calls).toEqual([["/m/o__r/b.gguf", "plan-1", "r1", true, false]]);
  expect(notice()).not.toBeNull();
  expect(optionalBox()!.checked).toBe(true);
  expect(container.textContent).toContain("ion is still finishing an earlier model or path change");
  expect(container.textContent).not.toContain("Could not delete the model.");

  await click(slotButton("Delete")!);
  expect(remove.mock.calls[1]).toEqual(["/m/o__r/b.gguf", "plan-1", "r1", true, false]);
  expect(notice()).toBeNull();
  expect(container.textContent).not.toContain("ion is still finishing");
});

it("says a busy plan as busy and deletes nothing", async () => {
  planned.mockRejectedValueOnce(busy);
  await askToDelete();
  expect(notice()).toBeNull();
  expect(container.textContent).toContain("ion is still finishing an earlier model or path change");
  expect(container.textContent).not.toContain("Could not prepare the delete.");
  expect(remove).not.toHaveBeenCalled();
});
