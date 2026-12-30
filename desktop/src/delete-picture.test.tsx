// @vitest-environment jsdom
// The picture file ion downloaded, offered with the delete of the last model of its folder: a box of
// its own, unticked, with its size; what uses it is said before the tick and acknowledged after it;
// one a server uses has no box.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";
import { api, events, type DeletePlan, type LocalModel, type ModelUsage, type PicturePlan, type PlanFile, type PresetStore, type PresetUse } from "./api/tauri";
import { CONFIRM_DELAY_MS } from "./components/ui/DelayedButton";
import { Home } from "./pages/Home";
import { useAppStore } from "./store/appStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const MIB = 1024 ** 2;
const PATH = "/m/o__r/b.gguf";
const models: LocalModel[] = [{ name: "b.gguf", path: PATH, size_bytes: 2048 * MIB, context_length: null }];
const file = (path: string, bytes: number): PlanFile => ({ path, bytes, kind: "file" });
const unused: ModelUsage = { presets: [], settings_extra_args: false, autostart: false, serving: [] };
const preset = (id: string, name: string, is_default = false): PresetUse => ({ id, name, is_default });
const pictures: PicturePlan = { files: [file("o__r/mmproj-f16.gguf", 851 * MIB)], along: [file("o__r/README.md", 4856)], usage: unused };
const plan: DeletePlan = {
  model: PATH, remove: [file("o__r/b.gguf", 2048 * MIB)], optional: [], picture: pictures, keep: [],
  keep_count: 0, keep_bytes: 0, keep_folders: 0, keep_unreadable: 0, id: "plan-1", usage: unused, review: "r1",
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

const wait = async (ms: number) => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); }); };
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await wait(0); };
const text = () => container.querySelector('[data-notice="delete"]')?.textContent;
const buttons = () => [...container.querySelectorAll<HTMLButtonElement>("[data-notice-actions] button")];
const labels = () => buttons().map((b) => b.textContent).filter((label) => label !== "Fit check");
const button = (label: string) => buttons().find((b) => b.textContent === label)!;
/** The confirmation's boxes by the name a screen reader says. */
const boxes = () => new Map([...container.querySelectorAll<HTMLInputElement>('[data-notice-actions] input[type="checkbox"]')]
  .map((box) => [box.getAttribute("aria-label") ?? box.closest("label")!.textContent!, box]));
const PICTURE = "Also remove picture file (851.0 MB)";
const sent = (includeOptional: boolean, includePicture: boolean) => [PATH, "plan-1", "r1", includeOptional, includePicture];

async function chooseDelete() {
  const row = container.querySelector<HTMLElement>(`[data-row-id="model:${PATH}"]`)!;
  await act(async () => { row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  await click([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === "Delete model…")!);
}
/** Home with Delete model… chosen on the row, and what the backend then plans. */
async function ask(change: Partial<DeletePlan> = {}) {
  planned.mockResolvedValue({ ...plan, ...change });
  await act(async () => { root.render(<Home />); });
  await wait(0);
  await chooseDelete();
}

it("offers the picture file unticked, by name and size, and keeps it unless ticked", async () => {
  await ask();
  expect(text()).toBe("Delete b.gguf (2.0 GB) from /m/o__r? Deletes 1 file (2.0 GB): b.gguf. "
    + "Its picture file mmproj-f16.gguf (851.0 MB) stays unless ticked. 1 file that came with the model goes or stays with it: README.md.");
  expect([...boxes().keys()]).toEqual([PICTURE]);
  const box = boxes().get(PICTURE)!;
  expect(box.checked).toBe(false);
  expect(box.getAttribute("aria-description")).toBe("mmproj-f16.gguf");
  await click(button("Delete"));
  expect(remove.mock.calls).toEqual([sent(false, false)]);
});

it("deletes the picture file with its tick", async () => {
  await ask();
  await click(boxes().get(PICTURE)!);
  expect(boxes().get(PICTURE)!.checked).toBe(true);
  // Nothing uses either file, so the tick asks for no second confirmation.
  expect(labels()).toEqual(["Cancel", "Delete"]);
  await click(button("Delete"));
  expect(remove.mock.calls).toEqual([sent(false, true)]);
});

it("keeps the tick for other files apart from the picture file's", async () => {
  const optional = [file("o__r/LICENSE", 1100), file("o__r/NOTICE", 20)];
  const OTHER = "Also remove 2 files that came with this model";
  for (const [ticked, args] of [[OTHER, sent(true, false)], [PICTURE, sent(false, true)]] as const) {
    remove.mockClear();
    await ask({ optional });
    expect([...boxes().keys()]).toEqual([OTHER, PICTURE]);
    // Two boxes fit beside the buttons only with short labels; the picture file's keeps its size.
    expect([...boxes().values()].map((box) => box.closest("label")!.textContent)).toEqual(["2 files", "picture file (851.0 MB)"]);
    await click(boxes().get(ticked)!);
    expect([...boxes()].filter(([, box]) => box.checked).map(([label]) => label)).toEqual([ticked]);
    await click(button("Delete"));
    expect(remove.mock.calls).toEqual([args]);
  }
});

it("offers several picture files with one tick, each named with its size", async () => {
  const files = [file("o__r/mmproj-f16.gguf", 851 * MIB), file("o__r/mmproj-f32.gguf", 1701 * MIB)];
  await ask({ picture: { files, along: [], usage: unused } });
  expect(text()).toContain("Its picture files mmproj-f16.gguf (851.0 MB), mmproj-f32.gguf (1.7 GB) stay unless ticked.");
  const box = boxes().get("Also remove 2 picture files (2.5 GB)")!;
  expect(box.getAttribute("aria-description")).toBe("mmproj-f16.gguf, mmproj-f32.gguf");
});

it("says what uses the picture file, and asks a second time only when it is ticked", async () => {
  const usage = { ...unused, presets: [preset("v", "Vision", true)], settings_extra_args: true };
  await ask({ picture: { ...pictures, usage } });
  const warning = /Deleting the picture file breaks what uses it: 1 preset \(Vision \(the default\)\); /;
  expect(text()).toMatch(warning);
  expect(labels()).toEqual(["Cancel", "Delete"]);
  await click(boxes().get(PICTURE)!);
  expect(text()).toMatch(warning);
  expect(labels()).toEqual(["Cancel", "Continue…"]);
  // The row menu's Delete does not skip the second step.
  await chooseDelete();
  expect(remove).not.toHaveBeenCalled();
  await click(boxes().get(PICTURE)!);
  expect(labels()).toEqual(["Cancel", "Delete"]);
  await click(boxes().get(PICTURE)!);
  await click(button("Continue…"));
  expect(text()).toMatch(/^Delete b\.gguf and its picture file anyway\? It breaks 1 preset: Vision \(the default\)\. /);
  expect(text()).toContain("Also deletes its picture file mmproj-f16.gguf (851.0 MB). 1 file that came with the model goes with it: README.md.");
  expect(labels()).toEqual(["Delete both and break 1 preset", "Cancel"]);
  await wait(CONFIRM_DELAY_MS + 50);
  await click(button("Delete both and break 1 preset"));
  expect(remove.mock.calls).toEqual([sent(false, true)]);
});

it("counts a preset that uses both once, and says in the second step that an unticked picture file stays", async () => {
  const both = { ...unused, presets: [preset("v", "Vision")] };
  await ask({ usage: both, picture: { ...pictures, usage: { ...unused, presets: [...both.presets, preset("w", "Wide")] } } });
  expect(text()).toContain("1 preset uses it: Vision. Deleting breaks it.");
  await click(button("Continue…"));
  expect(text()).toMatch(/^Delete b\.gguf anyway\? It breaks 1 preset: Vision\. /);
  expect(text()).toContain("Its picture file mmproj-f16.gguf (851.0 MB) stays. 1 file that came with the model stays with it: README.md.");
  expect(labels()).toEqual(["Delete model and break 1 preset", "Cancel"]);
  await click(button("Cancel"));
  await chooseDelete();
  await click(boxes().get(PICTURE)!);
  // The model's own uses stay apart from the picture file's.
  expect(text()).toContain("1 preset uses it: Vision. Deleting breaks it.");
  await click(button("Continue…"));
  expect(text()).toContain("It breaks 2 presets: Vision, Wide.");
  expect(labels()).toEqual(["Delete both and break 2 presets", "Cancel"]);
});

it("offers no tick for a picture file a server uses, and deletes the model alone", async () => {
  const usage: ModelUsage = { ...unused, presets: [preset("v", "Vision")], serving: [{ kind: "ion" }] };
  await ask({ picture: { ...pictures, usage } });
  expect(boxes().size).toBe(0);
  expect(text()).toContain("Its picture file mmproj-f16.gguf (851.0 MB) stays: ion's server is running it. 1 file that came with the model stays with it: README.md.");
  expect(text()).not.toContain("breaks");
  await click(button("Delete"));
  expect(remove.mock.calls).toEqual([sent(false, false)]);
});

it("keeps the tick when the delete reports busy, and drops it when the review changed", async () => {
  const refusal = (kind: string) => ({ error: { code: "conflict", message: "Refused.", retryable: true, details: { kind, changed: ["files"] } } });
  await ask();
  await click(boxes().get(PICTURE)!);
  remove.mockRejectedValueOnce(refusal("paths_busy"));
  await click(button("Delete"));
  expect(boxes().get(PICTURE)!.checked).toBe(true);
  remove.mockRejectedValueOnce(refusal("review_changed"));
  await click(button("Delete"));
  expect(text()).toMatch(/^This changed since you reviewed it\. /);
  expect(boxes().get(PICTURE)!.checked).toBe(false);
});
