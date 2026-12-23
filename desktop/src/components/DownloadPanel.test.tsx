// @vitest-environment jsdom
// The download form in the server panel and the download status pinned above Your models, as
// rendered: whatever grows with data (catalog entries, a repo's quants, the whole-repo
// confirmation, errors) is paged or held to its lines, so the panel is as high for a long catalog
// as for a short one. jsdom lays nothing out: these check structure and reach; the fit is measured
// in a browser against Home's TOP_ROW_MIN.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type CatalogEntry, type WholeRepoPlan } from "../api/tauri";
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
