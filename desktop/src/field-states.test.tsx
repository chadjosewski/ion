// @vitest-environment jsdom
// Settings' Server defaults shows each field's ion-default control and the notice that ion recorded
// its defaults; the llama.cpp options read Settings again for their placeholders after a Settings save.
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type IonDefaults, type Settings as AppSettings } from "./api/tauri";
import { LlamaOptionsFields } from "./components/LlamaOptionsFields";
import { Settings } from "./pages/Settings";
import { useAppStore } from "./store/appStore";

type Handler = (args: Record<string, unknown> | undefined) => unknown;

// Each command the page sends reaches this dispatcher; a command without a
// handler stays pending, as an unrelated read would while the page renders.
const ipc = vi.hoisted(() => ({ handlers: {} as Record<string, Handler> }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args?: Record<string, unknown>) => {
    const handler = ipc.handlers[command];
    return handler ? Promise.resolve().then(() => handler(args)) : new Promise(() => {});
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

const settings: AppSettings = { default_host: "127.0.0.1", default_port: 8080, llama_server_path: null, ctx_size: 16384, n_gpu_layers: 20,
  threads: null, extra_args: null, recommended_flags: true, allowed_web_pages: null, metrics: false } as AppSettings;
// Context size holds ion's shipped value; GPU layers holds the user's own.
const defaults: IonDefaults = { fields: { ctx_size: 16384 }, shipped: { ctx_size: 16384, n_gpu_layers: 99 }, notice: true };
const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  ipc.handlers = {
    get_settings: () => ({ ...settings, revision: "r0" }),
    list_controls: () => [],
    get_launch_policy_features: () => ({ replaces_ion_defaults: true, checks_launches: false }),
    get_ion_defaults: () => defaults,
  };
  useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
});

afterEach(async () => {
  await act(async () => root.unmount());
  container.remove();
  useAppStore.setState(initialStore);
  vi.restoreAllMocks();
});

const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });
/** The Settings section under the heading `title`. */
const section = (title: string) => [...container.querySelectorAll("h2")].find((h) => h.textContent === title)?.parentElement?.parentElement ?? null;
const buttons = (element: Element | null) => [...(element?.querySelectorAll("button") ?? [])].map((b) => b.textContent);
/** The field `input` sits in, with its ion-default control. */
const fieldBox = (input: HTMLInputElement) => input.parentElement!;

it("shows Server defaults' ion-default controls for Context size and GPU layers, and the notice", async () => {
  await act(async () => { root.render(<Settings />); });
  await flush();
  const server = section("Server defaults");
  expect(server).not.toBeNull();
  const numbers = [...server!.querySelectorAll<HTMLInputElement>("input[type=number]")];
  const context = numbers.find((n) => n.value === "16384")!;
  const layers = numbers.find((n) => n.value === "20")!;
  expect(buttons(fieldBox(context))).toContain("Keep");
  expect(buttons(fieldBox(layers))).toContain(`Use ion default (${(99).toLocaleString()})`);
  expect(server!.textContent).toContain("ion now marks its own defaults");
});

it("reads Settings again for the placeholders after a Settings save", async () => {
  let served = { ...settings, ctx_size: 4096 };
  const read = vi.spyOn(api, "getSettings").mockImplementation(async () => ({ ...served }));
  await act(async () => {
    root.render(<LlamaOptionsFields options={{ ctx_size: null }} onChange={() => {}} onValidity={() => {}} note="" />);
  });
  await flush();
  const context = () => container.querySelector<HTMLInputElement>("#ctx_size")!;
  expect(context().placeholder).toBe("4096");
  served = { ...settings, ctx_size: 8192 };
  await act(async () => { useAppStore.getState().bumpSettingsRevision(); });
  await flush();
  expect(read).toHaveBeenCalledTimes(2);
  expect(context().placeholder).toBe("8192");
});
