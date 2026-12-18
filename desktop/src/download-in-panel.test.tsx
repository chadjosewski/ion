// @vitest-environment jsdom
// + Download opens the download form in the server panel, in place of the row's content, which
// stays mounted under it. Close, a row chosen in the list, or a delete the panel must confirm shows
// the row's content again; the download's status stays pinned above Your models' list body.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, events, type LocalModel, type PresetStore } from "./api/tauri";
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

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const store: PresetStore = { presets: [], default_id: null, last_used: null };
  vi.spyOn(api, "listAllModels").mockResolvedValue(models);
  vi.spyOn(api, "listPresets").mockResolvedValue(store);
  vi.spyOn(api, "getSettings").mockImplementation(async () => ({ default_host: "127.0.0.1", default_port: 8080 }) as Awaited<ReturnType<typeof api.getSettings>>);
  vi.spyOn(api, "listModelCatalog").mockResolvedValue([]);
  vi.spyOn(api, "checkHfAuth").mockResolvedValue(true);
  vi.spyOn(api, "signInServer").mockResolvedValue(null);
  vi.spyOn(api, "checkLaunch").mockImplementation(() => new Promise(() => {}));
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "modelUsage").mockResolvedValue([]);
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

/** A scroll class, as scripts/check-no-scroll.mjs counts them. */
const SCROLL = /\boverflow-(?:y-|x-)?(?:auto|scroll)\b/;
const flush = async () => { await act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); }); };
const click = async (element: HTMLElement) => { await act(async () => { element.click(); }); await flush(); };
const button = (text: string, scope: ParentNode = container) => [...scope.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent?.trim() === text);
const form = () => container.querySelector<HTMLElement>('section[aria-label="Download a new model"]');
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
  expect(form()).not.toBeNull();
}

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

it("shows a partial download's delete confirmation over the form, and the form again once it is cancelled", async () => {
  await render();
  await openDownload();
  const partial = container.querySelector<HTMLElement>('[data-incomplete="/m/c.gguf"]')!;
  await act(async () => { partial.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  const item = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === "Delete partial download")!;
  await click(item);
  expect(form()).toBeNull();
  const notice = container.querySelector<HTMLElement>('[data-notice="delete"]');
  expect(notice?.textContent).toMatch(/^Delete the partial download c\.gguf/);
  await click(button("Cancel", container.querySelector("[data-notice-actions]")!)!);
  expect(form()).not.toBeNull();
});

it("opens the form at once while the panel asks about a delete, dropping that delete", async () => {
  await render();
  const target = container.querySelector<HTMLElement>('[data-row-id="model:/m/b.gguf"]')!;
  await act(async () => { target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 50 })); });
  await click([...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.firstChild?.textContent === "Delete model…")!);
  expect(container.querySelector('[data-notice="delete"]')).not.toBeNull();
  await click(button("+ Download", models_())!);
  expect(form()).not.toBeNull();
  await click(button("Close", form()!)!);
  expect(container.querySelector('[data-notice="delete"]')).toBeNull();
  expect(api.deleteModel).not.toHaveBeenCalled();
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
