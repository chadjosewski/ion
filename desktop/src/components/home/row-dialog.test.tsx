// @vitest-environment jsdom
// A row's dialog holds its text to a few lines, with the whole text on focus. It opens with focus on
// Close, so a long text's tooltip does not open over the dialog by itself.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ServerConfig } from "../../api/tauri";
import type { HomeRow } from "../../lib/homeModel";
import type { RowView } from "../../lib/rowState";
import { ModelListView } from "./ModelList";

vi.mock("@tauri-apps/api/core", () => ({ invoke: async () => null }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

let container: HTMLDivElement;
let root: Root;
const realShowModal = HTMLDialogElement.prototype.showModal;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  // jsdom opens no modal dialog: open it as a modal would, focusing its first focusable element.
  HTMLDialogElement.prototype.showModal = function (this: HTMLDialogElement) {
    this.setAttribute("open", "");
    this.querySelector<HTMLElement>("[tabindex='0'], button")?.focus();
  };
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  HTMLDialogElement.prototype.showModal = realShowModal;
});

const model = { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1024 ** 3, context_length: null };
const row: HomeRow = { id: "model:/m/a.gguf", kind: "model", model, preset: null, config: {} as ServerConfig, isDefault: false };
const view = (kind: RowView["kind"], text: string): RowView => ({ kind, text, context: null, rechecking: false, pending: false, checkedAt: null });
const props = (views: Record<string, RowView>, measuring: string | null = null) => ({
  rows: [row], views, selected: null, runningRowId: null, switching: false, badges: {}, setupBanner: null, incomplete: [], totalBytes: 0,
  onSelect() {}, onMeasure() {}, onRecheck() {}, onRecheckSetup() {}, measuring,
});

it("opens Why this doesn't fit on Close, with the reason held to four lines", async () => {
  await act(async () => root.render(<ModelListView {...props({ [row.id]: view("doesnt_fit", "Needs 31.2 GB of GPU memory; 24.0 GB is free. ".repeat(20)) })} />));
  await act(async () => container.querySelector<HTMLButtonElement>('button[aria-label="Doesn\'t fit: show reason"]')!.click());
  const dialog = container.querySelector<HTMLDialogElement>('dialog[aria-label="Why this doesn\'t fit"]')!;
  expect(dialog.open).toBe(true);
  expect(dialog.querySelector("[data-full-text]")?.className).toMatch(/\bline-clamp-4\b/);
  expect(document.activeElement?.textContent).toBe("Close");
});

it("opens Measure this model on Close", async () => {
  await act(async () => root.render(<ModelListView {...props({ [row.id]: view("not_measured", "Run the provider's measuring tool. ".repeat(20)) }, row.id)} />));
  const dialog = container.querySelector<HTMLDialogElement>('dialog[aria-label="Measure this model"]')!;
  expect(dialog.open).toBe(true);
  expect(document.activeElement?.textContent).toBe("Close");
});
