// @vitest-environment jsdom
// Basics' Model name: when it shows, what it takes, and how it is cleared.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type AdvancedOptions, type LocalModel, type ServerConfig } from "../src/api/tauri";
import { TopCardContainer } from "../src/components/home/TopCard";
import type { CheckQueue } from "../src/lib/checkQueue";
import { homeRows, topCard } from "../src/lib/homeModel";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

let container: HTMLDivElement;
let root: Root;
const changed = vi.fn<(config: ServerConfig) => void>();
const capabilities = vi.spyOn(api, "getAdvancedCapabilities");
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  changed.mockClear();
  capabilities.mockReset().mockResolvedValue({ model_alias: [], batch_size: [] });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({});
  vi.spyOn(api, "listControls").mockResolvedValue([]);
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
});
afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
});

const queue: CheckQueue = {
  setConfigs() {}, setRevision() {}, revision: () => "r1", recheck() {}, hold() {}, idle: async () => {},
  answer: () => null, pending: () => false, subscribe: () => () => {}, stop() {},
};
const settle = (ms = 0) => act(async () => { await new Promise((resolve) => setTimeout(resolve, ms)); });

async function render(advanced: AdvancedOptions | null = null, engine: "llamacpp" | "mlx" = "llamacpp") {
  useAppStore.setState({ platform: { os: engine === "mlx" ? "macos" : "windows", engine } });
  const config: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, advanced };
  await act(async () => root.render(
    <TopCardContainer card={{ kind: "config", rowId: "model:/m/a.gguf", config, label: "Selected", setupName: null }} queue={queue} signIn={null} signInConfig={null}
      tab="basics" onConfigChange={changed} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />,
  ));
  await settle();
}
const field = () => container.querySelector<HTMLInputElement>("#advanced-model_alias");
const row = () => field()!.closest("[data-field-row]")!;
const button = (name: string, scope: ParentNode = container) => [...scope.querySelectorAll("button")].find((b) => (b.getAttribute("aria-label") ?? b.textContent) === name);
const alertText = () => row().querySelector("[data-field-alert]")?.textContent ?? null;
const invalidNotice = () => container.querySelector('[data-notice="invalid"]')?.textContent ?? null;
async function type(text: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(field()!, text);
    field()!.dispatchEvent(new Event("input", { bubbles: true }));
  });
}
/** The options the card hands on, once its edits have settled. */
async function handedOn() {
  await settle(450);
  return changed.mock.lastCall?.[0].advanced;
}

it("keeps a typed name with the other options and drops the key when it is cleared", async () => {
  await render({ batch_size: 64 });
  expect([field()!.value, field()!.disabled, field()!.placeholder]).toEqual(["", false, "the file\u2019s path"]);
  await type("Llama 3.3 70B");
  expect(await handedOn()).toEqual({ batch_size: 64, model_alias: "Llama 3.3 70B" });
  await type("");
  expect(await handedOn()).toEqual({ batch_size: 64 });
  expect(alertText()).toBeNull();
});

it("drops the spaces around a name when the field is left", async () => {
  await render();
  await type("  my model ");
  await act(async () => { field()!.focus(); field()!.blur(); });
  expect(await handedOn()).toEqual({ model_alias: "my model" });
  await type("   ");
  await act(async () => { field()!.focus(); field()!.blur(); });
  expect(await handedOn()).toBeNull();
});

it.each([["a,b", "comma"], ["a\tb", "control character"]])("refuses %j beside the field and holds Start and saves", async (name, why) => {
  await render();
  await type(name);
  expect(alertText()).toContain(why);
  expect(field()!.getAttribute("aria-invalid")).toBe("true");
  expect(invalidNotice()).toBe("Start and saving wait for a valid value: Model name (Basics)");
  await type("a b/c:d \"e\" é");
  expect([alertText(), invalidNotice(), field()!.getAttribute("aria-invalid")]).toEqual([null, null, "false"]);
});

it("shows no row for an engine that takes no name, unless one is set, which Reset clears", async () => {
  capabilities.mockResolvedValue({ batch_size: [] });
  await render();
  expect(field()).toBeNull();
  await render({ batch_size: 64, model_alias: "short" });
  expect([field()!.value, field()!.disabled]).toEqual(["short", true]);
  expect(alertText()).toBe("This engine cannot give the model a name. Reset the field.");
  await act(async () => button("Reset Model name")!.click());
  expect(field()).toBeNull();
  expect(await handedOn()).toEqual({ batch_size: 64 });
});

it("holds the row still while the engine's options are read, and offers Retry when that fails", async () => {
  let fail!: (reason: Error) => void;
  capabilities.mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }));
  await render({ model_alias: "short" });
  expect([field()!.value, field()!.disabled, alertText()]).toEqual(["short", true, null]);
  await act(async () => { fail(new Error("no")); });
  expect(row().textContent).toContain("Could not read the engine\u2019s supported options.");
  await act(async () => button("Retry", row())!.click());
  expect([field()!.disabled, button("Retry", row())]).toEqual([false, undefined]);
});

it("shows no row on MLX and does not read the engine's options there", async () => {
  await render({ model_alias: "short" }, "mlx");
  expect(container.querySelector("#top-card-port")).not.toBeNull();
  expect(field()).toBeNull();
  expect(capabilities).not.toHaveBeenCalled();
});

it("keeps a name with its own model, and finds the running row by the model's file", () => {
  const models: LocalModel[] = ["a", "b"].map((name) => ({ name: `${name}.gguf`, path: `/m/${name}.gguf`, size_bytes: 1, context_length: null }));
  const options = { ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, advanced: { model_alias: "short" } };
  const last: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ...options };
  const store = { presets: [], default_id: null, last_used: { config: last, preset_id: null, per_model: { "/m/a.gguf": options } } } as never;
  const rows = homeRows(models, store, { host: "127.0.0.1", port: 8080 });
  expect(rows.map((r) => [r.id, r.config.advanced?.model_alias])).toEqual([["model:/m/a.gguf", "short"], ["model:/m/b.gguf", undefined]]);
  const server = { id: 1, phase: "ready" as const, pid: 1, stop_error: null, config: last };
  const status = { running: true, endpoint: "127.0.0.1:8080", model_id: "short", autostart: null };
  expect(topCard(rows, store, server, status as never, null)).toMatchObject({ kind: "running", owner: "managed", rowId: "model:/m/a.gguf" });
});
