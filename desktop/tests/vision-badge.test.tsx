// @vitest-environment jsdom
// The Vision mark on a model for which ion found a picture file.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import type { LocalModel, PictureFiles } from "../src/api/tauri";
import { ModelListView } from "../src/components/home/ModelList";
import { homeRows } from "../src/lib/homeModel";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

it("marks a model that has a picture file, not its presets nor a model without one", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const container = document.createElement("div");
  const root = createRoot(container);
  const path = "D:\\m\\mmproj.gguf";
  const found: PictureFiles = { files: [{ name: "mmproj.gguf", path, size_bytes: 1, fits: false }], guess: null };
  const named = (name: string, picture_files?: PictureFiles): LocalModel => ({ name, path: `D:\\m\\${name}`, size_bytes: 1, context_length: null, picture_files });
  const models = [named("with.gguf", found), named("without.gguf", { files: [], guess: null }), named("unknown.gguf")];
  const preset = { id: "p1", name: "Pictures", model_path: models[0].path, host: "127.0.0.1", port: 8080, created_at: 0 };
  const rows = homeRows(models, { presets: [preset], default_id: null, last_used: null } as never, { host: "127.0.0.1", port: 8080 });
  await act(async () => root.render(
    <ModelListView rows={rows} views={{}} selected={null} runningRowId={null} switching={false} badges={{}} setupBanner={null} incomplete={[]} totalBytes={0}
      onSelect={() => {}} onMeasure={() => {}} onRecheck={() => {}} onRecheckSetup={() => {}} />,
  ));
  const marks = [...container.querySelectorAll<HTMLElement>("[data-row-id]")].map((each) => [each.dataset.rowId, each.querySelector("[data-vision]")?.textContent ?? null]);
  expect(marks).toEqual([["model:D:\\m\\with.gguf", "Vision"], ["setup:p1", null], ["model:D:\\m\\without.gguf", null], ["model:D:\\m\\unknown.gguf", null]]);
  expect(container.querySelector<HTMLElement>("[data-vision]")!.title).toContain("ion has not tried the pair");
  await act(async () => root.unmount());
});
