// @vitest-environment jsdom
// The download form in the server panel and the download status pinned above Your models, as
// rendered: whatever grows with data (catalog entries, a repo's quants, the whole-repo
// confirmation, errors) is paged or held to its lines, so the panel is as high for a long catalog
// as for a short one. jsdom lays nothing out: these check structure and reach; the fit is measured
// in a browser against Home's TOP_ROW_MIN.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type CatalogEntry, type DownloadOutcome, type OfferedPicture, type WholeRepoPlan } from "../api/tauri";
import { useAppStore, type DownloadState } from "../store/appStore";
import { DownloadPanel, DownloadStatus } from "./DownloadPanel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: () => new Promise(() => {}) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: Root;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(initialStore);
  vi.restoreAllMocks();
});

const entry = (i: number, quants = ["Q4_K_M", "Q8_0"]): CatalogEntry => ({
  repo_id: `owner/model-${i}-GGUF`, display_name: `Model ${i}`, size_estimate: `~${i} GB`,
  description: `Description of model ${i}.`, quants, context_length: 32768,
});
const all = <T extends Element>(selector: string) => [...container.querySelectorAll<T>(selector)];
const button = (text: string) => all<HTMLButtonElement>("button").find((b) => b.textContent === text);
const pick = (select: HTMLSelectElement, value: number) => act(async () => {
  select.value = String(value);
  select.dispatchEvent(new Event("change", { bubbles: true }));
});
const llama = (catalog: CatalogEntry[], extra: Partial<ReturnType<typeof useAppStore.getState>> = {}) => useAppStore.setState({
  catalog, hfAuthed: false, platform: { engine: "llamacpp" } as ReturnType<typeof useAppStore.getState>["platform"], ...extra,
});

it("fills the server panel and pages a long catalog, one line a card", async () => {
  llama(Array.from({ length: 23 }, (_, i) => entry(i + 1)));
  await act(async () => root.render(<DownloadPanel onClose={() => {}} />));
  const panel = container.querySelector("section[aria-label='Download a new model']")!;
  expect(panel.className).toMatch(/\bh-full\b/);
  expect(panel.className).toMatch(/\boverflow-hidden\b/);
  const cards = () => all<HTMLButtonElement>("[data-catalog-card]");
  expect(cards()).toHaveLength(10);
  const picker = container.querySelector<HTMLSelectElement>("select[aria-label='Model shown']")!;
  expect([...picker.options].map((o) => o.textContent)).toEqual(["Models 1–10 of 23", "Models 11–20 of 23", "Models 21–23 of 23"]);
  await pick(picker, 2);
  expect(cards().map((c) => c.textContent)).toEqual(["Model 21~21 GB", "Model 22~22 GB", "Model 23~23 GB"]);
  // A card holds its name and size; the selected entry's description and context show on one line.
  await act(async () => cards()[1].click());
  expect(cards()[1].getAttribute("aria-pressed")).toBe("true");
  expect(cards()[1].textContent).not.toMatch(/Description/);
  expect(cards()[1].title).toMatch(/Description of model 22\.[\s\S]*Model context: 32,768 tokens/);
  const detail = container.querySelector("[data-catalog-detail] [data-full-text]")!;
  expect(detail.className).toMatch(/\btruncate\b/);
  expect(detail.textContent).toBe("Description of model 22. Model context: 32,768 tokens.");
});

it("pages a repo's quants and holds the token notice to one line", async () => {
  llama([entry(1, ["Q2_K", "Q3_K_M", "Q4_K_M", "Q4_K_XL", "Q5_K_M", "Q6_K", "Q8_0", "BF16", "F16"])]);
  await act(async () => root.render(<DownloadPanel onClose={() => {}} />));
  const quants = () => all<HTMLButtonElement>("[data-quant]").map((b) => b.textContent);
  expect(quants()).toEqual(["Q2_K", "Q3_K_M", "Q4_K_M", "Q4_K_XL"]);
  const picker = container.querySelector<HTMLSelectElement>("select[aria-label='Quant shown']")!;
  expect(picker.options).toHaveLength(3);
  await pick(picker, 2);
  expect(quants()).toEqual(["F16"]);
  const notice = all("[data-full-text]").find((el) => /Public models can be downloaded without a token/.test(el.textContent ?? ""));
  expect(notice?.className).toMatch(/\btruncate\b/);
});

it("holds the whole-repo confirmation and the form's error to their lines", async () => {
  llama([]);
  const download = vi.spyOn(api, "downloadModel").mockResolvedValue({ status: "confirm_all", total_files: 214, total_bytes: 512 * 1024 ** 3, revision: "a".repeat(40), plan_id: "p".repeat(40) });
  await act(async () => root.render(<DownloadPanel onClose={() => {}} />));
  await act(async () => button("Start download")!.click());
  const error = container.querySelector("[role=alert]")!;
  expect(error.textContent).toBe("Pick a catalog entry or enter a custom repo id");
  expect(error.querySelector("[data-full-text]")?.className).toMatch(/\bline-clamp-2\b/);
  const [repo, quant] = all<HTMLInputElement>("input[type=text]");
  await act(async () => {
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    set.call(repo, "owner/a-very-long-repository-name-with-many-files-GGUF");
    repo.dispatchEvent(new Event("input", { bubbles: true }));
    set.call(quant, "");
    quant.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => button("Start download")!.click());
  expect(download).toHaveBeenCalledWith("owner/a-very-long-repository-name-with-many-files-GGUF", null, false, expect.any(String));
  const confirmation = container.querySelector("[data-whole-repo] [data-full-text]")!;
  expect(confirmation.className).toMatch(/\bline-clamp-2\b/);
  expect(confirmation.textContent).toMatch(/every file in owner\/a-very-long-repository-name-with-many-files-GGUF, 214 files totalling 512\.0 GB/);
  expect(button("Confirm: download all 512.0 GB")).toBeDefined();
  expect(button("Cancel")).toBeDefined();
});

const GIB = 1024 ** 3;
/** A custom repo with a blank quant filter, which downloads every file. */
const wholeRepo = (repo: string) => act(async () => {
  const [repoInput, quantInput] = all<HTMLInputElement>("input[type=text]");
  const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  set.call(repoInput, repo);
  repoInput.dispatchEvent(new Event("input", { bubbles: true }));
  set.call(quantInput, "");
  quantInput.dispatchEvent(new Event("input", { bubbles: true }));
});

it("the confirm click sends the reviewed plan", async () => {
  llama([]);
  const plan: WholeRepoPlan = { total_files: 214, total_bytes: 9 * GIB, revision: "a".repeat(40), plan_id: "1".repeat(40) };
  const download = vi.spyOn(api, "downloadModel")
    .mockResolvedValueOnce({ status: "confirm_all", ...plan })
    .mockReturnValueOnce(new Promise(() => {}));
  await act(async () => root.render(<DownloadPanel onClose={() => {}} />));
  await wholeRepo("owner/big-repo");
  await act(async () => button("Start download")!.click());
  expect(download).toHaveBeenNthCalledWith(1, "owner/big-repo", null, false, expect.any(String));
  await act(async () => button("Confirm: download all 9.0 GB")!.click());
  expect(download).toHaveBeenNthCalledWith(2, "owner/big-repo", null, true, expect.any(String), plan);
  expect(download).toHaveBeenCalledTimes(2);
});

it("a changed repository asks again with the new size", async () => {
  llama([]);
  const reviewed: WholeRepoPlan = { total_files: 214, total_bytes: 9 * GIB, revision: "a".repeat(40), plan_id: "1".repeat(40) };
  const now: WholeRepoPlan = { total_files: 300, total_bytes: 12 * GIB, revision: "b".repeat(40), plan_id: "2".repeat(40) };
  const download = vi.spyOn(api, "downloadModel")
    .mockResolvedValueOnce({ status: "confirm_all", ...reviewed })
    .mockResolvedValueOnce({ status: "confirm_all", ...now, changed: true })
    .mockReturnValueOnce(new Promise(() => {}));
  await act(async () => root.render(<DownloadPanel onClose={() => {}} />));
  await wholeRepo("owner/big-repo");
  await act(async () => button("Start download")!.click());
  expect(container.querySelector("[data-whole-repo-changed]")).toBeNull();
  await act(async () => button("Confirm: download all 9.0 GB")!.click());
  // Nothing downloads: the new plan is shown and waits for another click.
  expect(download).toHaveBeenCalledTimes(2);
  expect(container.querySelector("[data-whole-repo-changed]")?.textContent).toMatch(/^The download changed since you reviewed it/);
  expect(container.querySelector("[data-whole-repo-changed] [data-full-text]")?.className).toMatch(/\bline-clamp-2\b/);
  expect(container.querySelector("[data-whole-repo]")?.textContent).toMatch(/300 files totalling 12\.0 GB/);
  expect(button("Confirm: download all 9.0 GB")).toBeUndefined();
  await act(async () => button("Confirm: download all 12.0 GB")!.click());
  expect(download).toHaveBeenNthCalledWith(3, "owner/big-repo", null, true, expect.any(String), now);
});

it("shows the download's status in held lines, without scrolling the window to it", async () => {
  const gib = 1024 ** 3;
  const state: DownloadState = {
    request_id: "r1", repo_id: "owner/a-very-long-repository-name-GGUF", current_file: "model-00001-of-00009.gguf", file_index: 1, total_files: 9,
    bytes_done: 5 * gib, bytes_total: 10 * gib, overall_bytes_done: 5 * gib, overall_bytes_total: 90 * gib, status: "downloading", stage: "transferring",
    error: "Could not cancel the download. The download is still preparing. Try Cancel download again. ".repeat(4),
  };
  useAppStore.setState({ download: state, platform: { engine: "llamacpp" } as ReturnType<typeof useAppStore.getState>["platform"] });
  // jsdom has no scrollIntoView: a status that scrolled the window to itself would throw here.
  await act(async () => root.render(<DownloadStatus />));
  const status = container.querySelector("[data-download-status]")!;
  expect(status.textContent).toMatch(/Downloading and checking model files…/);
  expect(status.textContent).toMatch(/File 1 of 9/);
  expect(status.textContent).toMatch(/5\.0 GB \/ 90\.0 GB \(6%\)/);
  const held = [...status.querySelectorAll("[data-full-text]")].map((el) => el.textContent ?? "");
  expect(held.some((t) => t.includes("owner/a-very-long-repository-name-GGUF"))).toBe(true);
  expect(held.some((t) => t.includes("model-00001-of-00009.gguf"))).toBe(true);
  expect(held.some((t) => t.startsWith("Could not cancel the download."))).toBe(true);
  expect(status.querySelector(".break-all")).toBeNull();
  await act(async () => useAppStore.setState({ download: { ...state, status: "error", error: "Disk full. ".repeat(30) } }));
  expect([...status.querySelectorAll("[data-full-text]")].some((el) => el.textContent?.startsWith("Disk full.") && /line-clamp-2/.test(el.className))).toBe(true);
  await act(async () => useAppStore.setState({ download: { ...state, status: "finished", error: undefined, note: "ion kept files. ".repeat(30) } }));
  expect([...status.querySelectorAll("[data-full-text]")].some((el) => el.textContent?.startsWith("ion kept files.") && /line-clamp-2/.test(el.className))).toBe(true);
});

const MODEL = "owner/model-1-GGUF";
const picture = (precision: string, extra: Partial<OfferedPicture> = {}): OfferedPicture => ({
  path: `mmproj-${precision}.gguf`, size_bytes: GIB, bytes_left: GIB, precision, state: "new", ...extra,
});
/** What download_model answers when it is asked for a repository's picture files. */
const offer = (extra: Partial<Extract<DownloadOutcome, { status: "choose_picture" }>> = {}): DownloadOutcome => ({
  status: "choose_picture", files: [picture("F16"), picture("F32", { size_bytes: 2 * GIB, bytes_left: 2 * GIB })],
  chosen: "mmproj-F16.gguf", model_bytes: 4 * GIB, installed: false, plan_id: "1".repeat(40), ...extra,
});
const offerBox = () => container.querySelector("[data-picture-offer]");
const pictures = () => offerBox()!.querySelector<HTMLSelectElement>("select")!;
const choose = (path: string) => act(async () => {
  pictures().value = path;
  pictures().dispatchEvent(new Event("change", { bubbles: true }));
});
/** The form on a catalog entry, with `answers` for the clicks to come; the last click's stays open. */
const quantForm = async (...answers: DownloadOutcome[]) => {
  llama([entry(1)]);
  const download = vi.spyOn(api, "downloadModel");
  answers.forEach((answer) => download.mockResolvedValueOnce(answer));
  download.mockReturnValueOnce(new Promise(() => {}));
  await act(async () => root.render(<DownloadPanel onClose={() => {}} />));
  await act(async () => button("Start download")!.click());
  return download;
};
const reviewed = (path: string | null, only = false, plan_id = "1".repeat(40)) => ({ choice: "reviewed", path, only, plan_id });

it("offers a repository's picture files with their sizes and the sum before anything starts", async () => {
  const download = await quantForm(offer());
  expect(download).toHaveBeenCalledTimes(1);
  expect(download).toHaveBeenCalledWith(MODEL, "Q4_K_M", false, expect.any(String), undefined, { choice: "ask" });
  expect(useAppStore.getState().download).toBeNull();
  expect([...pictures().options].map((o) => o.textContent)).toEqual([
    "No picture file", "F16 · 1.0 GB · mmproj-F16.gguf", "F32 · 2.0 GB · mmproj-F32.gguf",
  ]);
  expect(container.querySelector(`label[for="${pictures().id}"]`)?.textContent).toBe("Picture file");
  expect(pictures().value).toBe("mmproj-F16.gguf");
  const sum = () => offerBox()!.querySelector("[data-picture-sum]")!.textContent;
  expect(sum()).toBe("To download: 5.0 GB, about 7 minutes at 100 Mbit/s (model 4.0 GB, picture file 1.0 GB).");
  await choose("mmproj-F32.gguf");
  expect(sum()).toBe("To download: 6.0 GB, about 9 minutes at 100 Mbit/s (model 4.0 GB, picture file 2.0 GB).");
  expect(button("Download 6.0 GB")).toBeDefined();
  await choose("");
  expect(sum()).toBe("To download: 4.0 GB, about 6 minutes at 100 Mbit/s (model 4.0 GB, no picture file).");
  await act(async () => button("Cancel")!.click());
  expect(offerBox()).toBeNull();
  expect(button("Start download")).toBeDefined();
});

it.each([
  ["the preselected file", null, "Download 5.0 GB", "mmproj-F16.gguf"],
  ["another one", "mmproj-F32.gguf", "Download 6.0 GB", "mmproj-F32.gguf"],
  ["none", "", "Download 4.0 GB", null],
])("the click sends back %s", async (_, choice, label, path) => {
  const download = await quantForm(offer());
  if (choice !== null) await choose(choice);
  await act(async () => button(label)!.click());
  expect(download).toHaveBeenCalledTimes(2);
  expect(download).toHaveBeenLastCalledWith(MODEL, "Q4_K_M", false, expect.any(String), undefined, reviewed(path));
});

it("says what is there under each picture file's name, and a foreign file cannot be chosen", async () => {
  await quantForm(offer({ chosen: null, files: [
    picture("F16", { state: "taken" }), picture("BF16", { state: "in_place", bytes_left: 0 }),
    picture("F32", { state: "older" }), picture("Q8_0", { bytes_left: GIB / 2 }),
  ] }));
  expect([...pictures().options].map((o) => [o.textContent, o.disabled])).toEqual([
    ["No picture file", false],
    ["F16 · 1.0 GB · another file here has this name · mmproj-F16.gguf", true],
    ["BF16 · 1.0 GB · already here · mmproj-BF16.gguf", false],
    ["F32 · 1.0 GB · replaces the older one here · mmproj-F32.gguf", false],
    ["Q8_0 · 1.0 GB · 512.0 MB left · mmproj-Q8_0.gguf", false],
  ]);
  // Nothing says which one belongs to the model: the user decides.
  expect(pictures().value).toBe("");
  expect(button("Download 4.0 GB")).toBeDefined();
});

it("fetches only the picture file for a model that is there", async () => {
  // Up to date: the one button does it.
  const download = await quantForm(offer({ installed: true, model_bytes: 0 }));
  expect(offerBox()!.textContent).toMatch(/To download: 1\.0 GB, about 1 minute at 100 Mbit\/s \(model already here, picture file 1\.0 GB\)\./);
  expect(button("Only the picture file (1.0 GB)")).toBeUndefined();
  expect(button("Download 1.0 GB")).toBeDefined();
  await choose("");
  expect(button("Check files")).toBeDefined();
  expect(download).toHaveBeenCalledTimes(1);
});

it("can leave an installed model with a newer version as it is", async () => {
  const download = await quantForm(offer({ installed: true }));
  expect(offerBox()!.textContent).toMatch(/update of the model 4\.0 GB, picture file 1\.0 GB/);
  await choose("");
  expect(button("Only the picture file (1.0 GB)")).toBeUndefined();
  await choose("mmproj-F16.gguf");
  await act(async () => button("Only the picture file (1.0 GB)")!.click());
  expect(download).toHaveBeenLastCalledWith(MODEL, "Q4_K_M", false, expect.any(String), undefined, reviewed("mmproj-F16.gguf", true));
});

it("asks again when the repository changed, and keeps the choice while it is offered", async () => {
  const again = { changed: true, plan_id: "2".repeat(40) };
  const download = await quantForm(offer(), offer(again), offer({ ...again, files: [picture("F16")] }));
  expect(offerBox()!.textContent).not.toMatch(/changed/);
  await choose("mmproj-F32.gguf");
  await act(async () => button("Download 6.0 GB")!.click());
  expect(offerBox()!.textContent).toMatch(/The repository changed since you reviewed it\. Nothing was downloaded\./);
  expect(pictures().value).toBe("mmproj-F32.gguf");
  await act(async () => button("Download 6.0 GB")!.click());
  expect(download).toHaveBeenLastCalledWith(MODEL, "Q4_K_M", false, expect.any(String), undefined, reviewed("mmproj-F32.gguf", false, "2".repeat(40)));
  // The chosen one is gone: what ion would take shows instead.
  expect(pictures().value).toBe("mmproj-F16.gguf");
});

it("an offer for a catalog entry takes the custom repo's place until it is cancelled; one for a custom repo does not", async () => {
  const download = await quantForm(offer());
  const inputs = () => all<HTMLInputElement>("input[type=text]");
  expect(inputs()).toHaveLength(0);
  await act(async () => button("Cancel")!.click());
  expect(inputs().map((input) => input.value)).toEqual(["", "Q4_K_M"]);
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(inputs()[0], "owner/custom");
    inputs()[0].dispatchEvent(new Event("input", { bubbles: true }));
  });
  download.mockReset().mockResolvedValueOnce(offer());
  await act(async () => button("Start download")!.click());
  expect(offerBox()).not.toBeNull();
  expect(inputs().map((input) => input.value)).toEqual(["owner/custom", "Q4_K_M"]);
});

it("an offer is for the quant it was asked for", async () => {
  const download = await quantForm(offer());
  await act(async () => all<HTMLButtonElement>("[data-quant]")[1].click());
  expect(offerBox()).toBeNull();
  await act(async () => button("Start download")!.click());
  expect(download).toHaveBeenLastCalledWith(MODEL, "Q8_0", false, expect.any(String), undefined, { choice: "ask" });
});

it("an MLX download asks for no picture file", async () => {
  llama([entry(1, [])], { platform: { engine: "mlx" } as ReturnType<typeof useAppStore.getState>["platform"] });
  const download = vi.spyOn(api, "downloadModel").mockReturnValue(new Promise(() => {}));
  await act(async () => root.render(<DownloadPanel onClose={() => {}} />));
  await act(async () => button("Start download")!.click());
  expect(download.mock.calls).toEqual([[MODEL, null, false, expect.any(String)]]);
});

it("the result names the picture file and that no setup was changed, or what is missing", async () => {
  const state: DownloadState = {
    request_id: "r1", repo_id: MODEL, current_file: "", file_index: 0, total_files: 0, bytes_done: 0, bytes_total: 0,
    overall_bytes_done: 0, overall_bytes_total: 0, status: "finished", stage: "transferring",
  };
  const show = (extra: Partial<DownloadState>) => act(async () => useAppStore.setState({ download: { ...state, ...extra } }));
  const held = () => all("[data-download-status] [data-full-text]").map((el) => el.textContent ?? "");
  await act(async () => root.render(<DownloadStatus />));
  await show({});
  expect(held().some((t) => /picture/i.test(t))).toBe(false);
  await show({ picture_file: "mmproj-F16.gguf" });
  expect(held()).toContain("No setup was changed. To use pictures, choose this under Picture file on Basics: mmproj-F16.gguf");
  const note = "The model is ready to use. Missing: its picture file mmproj-F16.gguf.";
  await show({ status: "cancelled", note });
  expect(held()).toContain(note);
});

it("the answer's picture file and note reach the download shown", async () => {
  await quantForm(offer(), { status: "finished", local_path: "/m", already_present: false, picture_file: "mmproj-F16.gguf" });
  await act(async () => button("Download 5.0 GB")!.click());
  expect(useAppStore.getState().download).toMatchObject({ status: "finished", picture_file: "mmproj-F16.gguf" });
  await act(async () => root.render(null));
  vi.restoreAllMocks();
  await quantForm({ status: "cancelled", note: "kept" });
  expect(useAppStore.getState().download).toMatchObject({ status: "cancelled", note: "kept" });
});
