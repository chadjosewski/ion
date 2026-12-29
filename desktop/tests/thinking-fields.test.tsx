// @vitest-environment jsdom
// Generation's Thinking and Thinking limit: when they show, what they take, and what they say together.
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type AdvancedCapabilities, type AdvancedOptions, type ServerConfig } from "../src/api/tauri";
import { TopCardContainer } from "../src/components/home/TopCard";
import type { CheckQueue } from "../src/lib/checkQueue";
import { useAppStore } from "../src/store/appStore";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn().mockResolvedValue(null) }));

let container: HTMLDivElement;
let root: Root;
const changed = vi.fn<(config: ServerConfig) => void>();
const capabilities = vi.spyOn(api, "getAdvancedCapabilities");
const BOTH: AdvancedCapabilities = { seed: [], reasoning: ["on", "off", "auto"], reasoning_budget: [] };
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useAppStore.setState(useAppStore.getInitialState(), true);
  changed.mockClear();
  capabilities.mockReset().mockResolvedValue(BOTH);
  const detail = (server_default: string) => ({ description: "The engine's own words.", server_default, source: "engine_default" as const, needs_restart: true });
  vi.spyOn(api, "getAdvancedDetails").mockResolvedValue({ seed: detail("-1"), reasoning: detail("auto"), reasoning_budget: detail("-1") });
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
      tab="generation" onConfigChange={changed} onSaved={() => {}} onClearSelection={() => {}} onServersChanged={() => {}} />,
  ));
  await settle();
}
const choice = () => container.querySelector<HTMLSelectElement>("#advanced-reasoning");
const limit = () => container.querySelector<HTMLInputElement>("#advanced-reasoning_budget");
const shown = () => [choice() !== null, limit() !== null];
/** What stands under the limit, and whether it is an error. */
const message = () => {
  const text = document.getElementById("advanced-reasoning_budget-message");
  return text && [text.textContent, text.hasAttribute("data-field-alert")];
};
async function put(el: HTMLInputElement | HTMLSelectElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")!.set!.call(el, value);
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
}
/** The options the card hands on, once its edits have settled. */
async function handedOn() {
  await settle(450);
  return changed.mock.lastCall?.[0].advanced;
}

it("offers no override, On and Off, and hands on what is set until it is cleared", async () => {
  await render({ seed: 1 });
  expect([...choice()!.options].map((option) => [option.value, option.textContent, option.disabled]))
    .toEqual([["", "No preset override", false], ["on", "On", false], ["off", "Off", false]]);
  await put(choice()!, "off");
  expect(await handedOn()).toEqual({ seed: 1, reasoning: "off" });
  await put(limit()!, "0");
  expect(await handedOn()).toEqual({ seed: 1, reasoning: "off", reasoning_budget: 0 });
  await put(choice()!, "");
  await put(limit()!, "");
  expect(await handedOn()).toEqual({ seed: 1 });
});

it("takes a whole limit of -1 or more, and keeps the last one it could take", async () => {
  await render({ reasoning_budget: 5 });
  for (const [text, problem] of [["-2", "At least -1"], ["1.5", "Whole numbers only"], ["2147483648", "At most 2147483647"]]) {
    await put(limit()!, text);
    expect([text, ...message()!]).toEqual([text, problem, true]);
  }
  expect(await handedOn()).toBeUndefined();
  await put(limit()!, "-1");
  expect(message()).toBeNull();
  expect(await handedOn()).toEqual({ reasoning_budget: -1 });
});

it("says beside the limit when it does not do what the two fields seem to say", async () => {
  await render({ reasoning: "off", reasoning_budget: 20 });
  expect(message()).toEqual(["Unused with Off, unless a model thinks anyway.", false]);
  await put(choice()!, "on");
  expect(message()).toBeNull();
  await put(limit()!, "0");
  expect(message()).toEqual(["Contradicts On: 0 asks to end thinking at once.", false]);
  await put(choice()!, "");
  expect(message()).toEqual(["Use Off instead: some models ignore 0.", false]);
  await put(limit()!, "");
  expect(message()).toBeNull();
  // Without a limit there is nothing to say about one.
  await put(choice()!, "off");
  expect(message()).toBeNull();
});

it("shows each row only for an engine that lists its option", async () => {
  capabilities.mockResolvedValue({ seed: [], reasoning_budget: [] });
  await render();
  expect(shown()).toEqual([false, true]);
  await act(async () => root.render(null));
  capabilities.mockResolvedValue({ seed: [], reasoning: ["on", "off", "auto"] });
  await render();
  expect(shown()).toEqual([true, false]);
});

it("takes only no limit or 0 on a build that offers only those, and does not send the user to a row that is not there", async () => {
  capabilities.mockResolvedValue({ seed: [], reasoning_budget: ["-1", "0"] });
  await render({ reasoning_budget: 20 });
  expect(shown()).toEqual([false, true]);
  // A limit saved for another build is refused as it stands, not only once it is edited.
  expect(message()).toEqual(["At most 0", true]);
  for (const [text, problem] of [["1", "At most 0"], ["-2", "At least -1"]]) {
    await put(limit()!, text);
    expect([text, ...message()!]).toEqual([text, problem, true]);
  }
  expect(await handedOn()).toBeUndefined();
  for (const value of [-1, 0]) {
    await put(limit()!, String(value));
    expect(message()).toBeNull();
    expect(await handedOn()).toEqual({ reasoning_budget: value });
  }
  const help = document.getElementById("advanced-reasoning_budget-help")!.textContent!;
  expect(help).toContain("0 asks the model not to think.");
  expect(help).toContain("--jinja");
  expect(help).not.toContain("Thinking to Off");
});

it("sends the user to Thinking only where it is offered", async () => {
  const help = () => document.getElementById("advanced-reasoning_budget-help")!.textContent!;
  await render({ reasoning_budget: 0 });
  expect(help()).toContain("to avoid thinking, set Thinking to Off");
  expect(help()).not.toContain("--jinja");
  await act(async () => root.render(null));
  capabilities.mockResolvedValue({ seed: [], reasoning_budget: [] });
  await render({ reasoning_budget: 0 });
  expect(message()).toBeNull();
  expect(help()).toContain("some models ignore it");
  expect(help()).not.toContain("Thinking to Off");
  await put(limit()!, "20");
  expect(message()).toBeNull();
});

it("keeps a value the engine has no option for visible until it is reset", async () => {
  capabilities.mockResolvedValue({ seed: [] });
  await render({ reasoning: "on", reasoning_budget: 0 });
  expect([choice()!.value, choice()!.matches(":disabled"), limit()!.value, limit()!.matches(":disabled")]).toEqual(["on", true, "0", true]);
  for (const label of ["Thinking", "Thinking limit (tokens)"]) {
    await act(async () => container.querySelector<HTMLButtonElement>(`button[aria-label="Reset ${label} override"]`)!.click());
  }
  expect(await handedOn()).toBeNull();
  expect(shown()).toEqual([false, false]);
});

it("holds the rows' place while llama.cpp's options are read, and never shows them on MLX", async () => {
  let answer!: (caps: AdvancedCapabilities) => void;
  capabilities.mockReturnValue(new Promise((resolve) => { answer = resolve; }));
  await render();
  expect(shown()).toEqual([true, true]);
  expect(choice()!.matches(":disabled")).toBe(true);
  await act(async () => answer(BOTH));
  expect(choice()!.matches(":disabled")).toBe(false);

  await act(async () => root.render(null));
  capabilities.mockReturnValue(new Promise((resolve) => { answer = resolve; }));
  await render(null, "mlx");
  expect(container.querySelector("#advanced-seed")).not.toBeNull();
  expect(shown()).toEqual([false, false]);
  await act(async () => answer({ seed: [] }));
  expect(shown()).toEqual([false, false]);
});

it("keeps a saved Auto, which is not offered, and says what it does", async () => {
  await render({ reasoning: "auto" });
  expect([choice()!.value, choice()!.selectedOptions[0].textContent, choice()!.selectedOptions[0].disabled]).toEqual(["auto", "Auto (same as no override)", true]);
  await put(limit()!, "3");
  expect(await handedOn()).toEqual({ reasoning: "auto", reasoning_budget: 3 });
});

it("explains both rows in ion's words, not the engine's", async () => {
  await render();
  const help = (id: string) => document.getElementById(`advanced-${id}-help`)!.textContent!;
  expect(help("seed")).toContain("The engine's own words.");
  expect(help("reasoning")).toContain("Some models think before they answer.");
  expect(help("reasoning_budget")).toContain("Blank changes nothing");
  for (const id of ["reasoning", "reasoning_budget"]) expect(help(id)).not.toContain("The engine's own words.");
});
