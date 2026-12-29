// @vitest-environment jsdom
// The picture file a preset or settings file names: it has no row yet, so the panel keeps it through
// other edits, a refusal about it shows as text, and deleting one says which models may need it.
import { act, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type LaunchCheck, type LocalModel, type ModelUsage, type Preset, type ServerConfig } from "../src/api/tauri";
import { TopCardContainer } from "../src/components/home/TopCard";
import { breaks, modelUses } from "../src/components/home/useDeleteReview";
import type { CheckQueue } from "../src/lib/checkQueue";
import { homeRows } from "../src/lib/homeModel";
import { fieldPlace, unsavedChanges } from "../src/lib/unsaved";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

const FILE = "/m/mmproj-a.gguf";
const config: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, advanced: { batch_size: 64, mmproj: FILE } };
let container: HTMLDivElement;
let root: Root;
const changed = vi.fn<(config: ServerConfig) => void>();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  changed.mockClear();
  vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue({ model_alias: [], batch_size: [], mmproj: [] });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  vi.spyOn(api, "getLaunchPolicyFeatures").mockResolvedValue({ checks_launches: true, replaces_ion_defaults: false });
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
});

const settle = (ms = 0) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });
async function render(check: LaunchCheck | null = null, tab: ComponentProps<typeof TopCardContainer>["tab"] = "basics") {
  const queue: CheckQueue = {
    setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
    answer: () => (check ? { check, error: null, revision: "r1", transientSince: null, checkedAt: Date.now() } : null),
    pending: () => false, subscribe: () => () => {}, stop() {},
  };
  await act(async () => root.render(
    <TopCardContainer card={{ kind: "config", rowId: "model:/m/a.gguf", config, label: "Selected", setupName: null }} queue={queue} signIn={null} signInConfig={null}
      tab={tab} onConfigChange={changed} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />,
  ));
  await settle();
}

it("keeps the picture file through edits of other options, and shows no row for it", async () => {
  await render();
  expect(container.querySelector("#advanced-mmproj")).toBeNull();
  const name = container.querySelector<HTMLInputElement>("#advanced-model_alias")!;
  for (const [typed, advanced] of [
    ["short", { batch_size: 64, mmproj: FILE, model_alias: "short" }],
    ["", { batch_size: 64, mmproj: FILE }],
  ] as const) {
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(name, typed);
      name.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle(450);
    expect(changed.mock.lastCall?.[0].advanced).toEqual(advanced);
  }
});

it("keeps the picture file through edits and Reset on the tabs with typed options", async () => {
  vi.spyOn(api, "getAdvancedCapabilities").mockResolvedValue({ model_alias: [], batch_size: [], temperature: [], mmproj: [] });
  const reset = (label: string) => container.querySelector<HTMLButtonElement>(`button[aria-label="Reset ${label} override"]`)!;
  const edit = (key: string, typed: string) => act(async () => {
    const input = container.querySelector<HTMLInputElement>(`#advanced-${key}`)!;
    input.value = typed;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await render(null, "generation");
  await edit("temperature", "0.5");
  await render(null, "runtime");
  await edit("batch_size", "128");
  await settle(450);
  expect(changed.mock.lastCall?.[0].advanced).toEqual({ batch_size: 128, temperature: 0.5, mmproj: FILE });
  await act(async () => { reset("Batch size").click(); });
  await render(null, "generation");
  await act(async () => { reset("Temperature").click(); });
  await settle(450);
  expect(changed.mock.lastCall?.[0].advanced).toEqual({ mmproj: FILE });
});

it("names it after the model name among the unsaved changes", () => {
  const plain = { ...config, advanced: { batch_size: 64 } };
  expect(unsavedChanges(plain, { ...config, ctx_size: 4096, advanced: { ...config.advanced, model_alias: "a" } })).toEqual(["Model name", "Picture file", "Context size"]);
  expect(unsavedChanges(config, plain)).toEqual(["Picture file"]);
  expect(unsavedChanges(plain, { ...plain, advanced: { ...plain.advanced, mmproj: " " } })).toEqual([]);
  expect(fieldPlace("advanced-mmproj")).toEqual({ tab: "basics", label: "Picture file" });
});

it("shows a refusal about it, though no field is there to mark", async () => {
  const text = `The picture file is missing: ${FILE}. Put it back, or take it out of this setup.`;
  await render({ outcome: "refuse", transient: false, blocks_save: false, headline: text, findings: [{ field: "advanced/mmproj", text }], actions: [], working: [] } as unknown as LaunchCheck);
  expect(container.textContent).toContain(text);
});

it("stays with its own model and preset", () => {
  const model = (name: string): LocalModel => ({ name, path: `/m/${name}`, size_bytes: 1, context_length: null });
  const preset: Preset = { id: "p1", name: "Pictures", model_path: "/m/b.gguf", host: "127.0.0.1", port: 8080, created_at: 0, advanced: { mmproj: "/m/mmproj-b.gguf" } };
  const rows = homeRows([model("a.gguf"), model("b.gguf")], {
    presets: [preset], default_id: null, last_used: { config, preset_id: null, per_model: { "/m/a.gguf": { advanced: { mmproj: FILE } } } },
  }, config);
  expect(rows.map((row) => row.config.advanced?.mmproj)).toEqual([FILE, undefined, "/m/mmproj-b.gguf"]);
});

it("says which models may need a picture file before it is deleted, which takes a second confirmation", () => {
  const unused: ModelUsage = { presets: [], settings_extra_args: false, autostart: false, serving: [] };
  expect([breaks(unused), modelUses(unused).other]).toEqual([0, []]);
  const needed = { ...unused, picture_for: ["a", "b"] };
  expect([breaks(needed), modelUses(needed).other]).toEqual([1, ["it may be the picture file of a, b"]]);
  expect(modelUses({ ...unused, picture_for: ["a", "b", "c", "d", "e"] }).other).toEqual(["it may be the picture file of a, b, c and 2 more"]);
});
