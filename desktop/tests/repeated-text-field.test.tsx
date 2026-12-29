// @vitest-environment jsdom
// Runtime's Repeated text: when it shows, what it takes, and what Live says about the server that runs with it.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api, type AdvancedCapabilities, type AdvancedOptions, type LaunchRecord, type RequestObservations, type ServerConfig } from "../src/api/tauri";
import { TopCardContainer } from "../src/components/home/TopCard";
import type { CheckQueue } from "../src/lib/checkQueue";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

let container: HTMLDivElement;
let root: Root;
const changed = vi.fn<(config: ServerConfig) => void>();
const capabilities = vi.spyOn(api, "getAdvancedCapabilities");
const OFFERED: AdvancedCapabilities = { load_mode: ["mmap"], spec_type: ["ngram-mod"] };
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  changed.mockClear();
  capabilities.mockReset().mockResolvedValue(OFFERED);
  const detail = (server_default: string) => ({ description: "The engine's own words.", server_default, source: "engine_default" as const, needs_restart: true });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({ load_mode: detail("mmap"), spec_type: detail("none") });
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

async function render(advanced: AdvancedOptions | null = null, engine: "llamacpp" | "mlx" = "llamacpp", tab: "runtime" | "live" = "runtime") {
  useAppStore.setState({ platform: { os: engine === "mlx" ? "macos" : "windows", engine } });
  const config: ServerConfig = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, advanced };
  await act(async () => root.render(
    <TopCardContainer card={{ kind: "config", rowId: "model:/m/a.gguf", config, label: "Selected", setupName: null }} queue={queue} signIn={null} signInConfig={null}
      tab={tab} onConfigChange={changed} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />,
  ));
  await settle();
}
const field = () => container.querySelector<HTMLSelectElement | HTMLInputElement>("#advanced-spec_type");
async function pick(value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(field()!, value);
    field()!.dispatchEvent(new Event("change", { bubbles: true }));
  });
}
/** The options the card hands on, once its edits have settled. */
async function handedOn() {
  await settle(450);
  return changed.mock.lastCall?.[0].advanced;
}

it("offers no override and On, and hands on what is set until it is cleared", async () => {
  await render({ load_mode: "mmap" });
  expect([...(field() as HTMLSelectElement).options].map((option) => [option.value, option.textContent, option.disabled]))
    .toEqual([["", "No preset override", false], ["ngram-mod", "On", false]]);
  await pick("ngram-mod");
  expect(await handedOn()).toEqual({ load_mode: "mmap", spec_type: "ngram-mod" });
  await pick("");
  expect(await handedOn()).toEqual({ load_mode: "mmap" });
});

it("explains itself in ion's words: what it speeds up, what it costs, and where to see that it is used", async () => {
  await render();
  const help = document.getElementById(field()!.getAttribute("aria-describedby")!.split(" ")[0])!.textContent!;
  expect(help).not.toContain("The engine's own words.");
  for (const part of ["repeat text of the conversation", "can be slower", "more memory", "Observed request values"]) expect(help).toContain(part);
});

it("keeps a saved value it does not know until another is chosen", async () => {
  await render({ spec_type: "later-kind" });
  expect(field()!.value).toBe("later-kind");
  expect(field()!.textContent).toContain("later-kind (unavailable)");
});

it("shows only where the engine lists it, except for a saved value, which can then only be cleared", async () => {
  capabilities.mockResolvedValue({ load_mode: ["mmap"] });
  await render();
  expect(field()).toBeNull();
  await act(async () => root.render(null));
  await render({ spec_type: "ngram-mod" });
  expect([field()!.value, field()!.disabled]).toEqual(["On", true]);
  await act(async () => { [...container.querySelectorAll("button")].find((button) => button.textContent === "Clear unsupported overrides")!.click(); });
  expect(field()).toBeNull();
  expect(await handedOn()).toBeNull();
});

it("holds its place on llama.cpp while the engine's options are read, and never appears on MLX", async () => {
  capabilities.mockReturnValue(new Promise(() => {}));
  await render();
  expect(field()!.disabled).toBe(true);
  await act(async () => root.render(null));
  await render(null, "mlx");
  expect(field()).toBeNull();
});

describe("what Live says about the running server", () => {
  const launch = (words: string[]): LaunchRecord => ({
    preset: null, engine: "llamacpp", program: "/bin/llama-server", program_source: null, config_files: [], env: [], notes: [], applied: [],
    args: [{ provenance: "ion", words: ["--port", "8080"], note: null }, { provenance: "launch", words, note: null }],
  } as unknown as LaunchRecord);
  const ON = ["--batch-size", "512", "--spec-type", "ngram-mod"];
  async function live(words: string[], answer: Partial<RequestObservations>, setup: AdvancedOptions | null = null) {
    vi.spyOn(api, "getRequestObservations").mockResolvedValue({ status: "available", server_id: 7, slots: [{ id: 0, context_size: 4096, state: "unused", values: {} }], ...answer } as RequestObservations);
    useAppStore.setState({ server: { ...useAppStore.getState().server, running: true, managed: true, ownership: "managed", phase: "ready", id: 7, launch: launch(words) } });
    await render(setup, "llamacpp", "live");
    const details = [...container.querySelectorAll("details")].find((each) => each.textContent!.startsWith("Observed request values"))!;
    await act(async () => { details.open = true; await new Promise((resolve) => setTimeout(resolve, 0)); });
    await settle();
    return [...details.querySelectorAll('[role="status"]')].map((each) => each.textContent).filter((text) => text!.startsWith("Repeated text"));
  }

  it.each([
    ["the engine uses it", { speculative: true }, "Repeated text: on"],
    ["the engine runs without it", { speculative: false }, "Repeated text: engine runs without it"],
    ["the engine does not say", { speculative: null }, "Repeated text: not known"],
    ["an answer without the field", {}, "Repeated text: not known"],
    ["no answer", { status: "unavailable", reason: "No slots endpoint." }, "Repeated text: not known"],
  ] as const)("says it when %s", async (_, answer, line) => {
    expect(await live(ON, answer as Partial<RequestObservations>)).toEqual([line]);
  });

  it("goes by what the server was started with, not by the setup as it is edited", async () => {
    expect(await live(["--spec-type", "ngram-simple"], { speculative: true }, { spec_type: "ngram-mod" })).toEqual([]);
    await act(async () => root.render(null));
    expect(await live([], { speculative: false }, { spec_type: "ngram-mod" })).toEqual([]);
  });
});
