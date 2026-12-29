// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { IonDefaults, Settings as AppSettings } from "./api/tauri";
import { Settings } from "./pages/Settings";
import { useAppStore } from "./store/appStore";

type Handler = (args: Record<string, unknown> | undefined) => unknown;

// Each command the page sends reaches this dispatcher; a command without a
// handler stays pending, as an unrelated read would while the page renders.
const ipc = vi.hoisted(() => ({
  handlers: {} as Record<string, Handler>,
  calls: [] as { command: string; args: Record<string, unknown> | undefined }[],
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args?: Record<string, unknown>) => {
    ipc.calls.push({ command, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
    const handler = ipc.handlers[command];
    return handler ? Promise.resolve().then(() => handler(args)) : new Promise(() => {});
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

// The file and each copy served, by revision. A save from a served copy writes the
// fields it changed; one changed on disk since, to another value, conflicts.
let stored: AppSettings;
let revision = 0;
const served = new Map<string, AppSettings>();
const SAVED = ["default_host", "default_port", "ctx_size", "n_gpu_layers", "threads", "extra_args", "recommended_flags"] as const;
const clone = <T,>(value: T): T => JSON.parse(JSON.stringify(value)) as T;
function serve(): AppSettings {
  const copy = { ...clone(stored), revision: `r${revision}` };
  served.set(copy.revision, clone(stored));
  return copy;
}
function save(args: Record<string, unknown> | undefined): AppSettings {
  const sent = clone(args!.settings) as AppSettings;
  const base = sent.revision === undefined ? undefined : served.get(sent.revision);
  const next = clone(stored) as unknown as Record<string, unknown>;
  const conflicts: unknown[] = [];
  for (const field of SAVED) {
    const mine = sent[field], theirs = stored[field], was = base?.[field];
    if ((base && mine === was) || mine === theirs) continue;
    if (base && theirs === was) next[field] = mine;
    else conflicts.push({ field, base: base ? was : null, theirs, yours: mine });
  }
  if (conflicts.length > 0) {
    throw { error: { code: "conflict", retryable: true, message: "Settings changed elsewhere.",
      details: { kind: "settings_conflict", revision: `r${revision}`, current: serve(), base_known: base !== undefined, conflicts } } };
  }
  stored = next as unknown as AppSettings;
  revision += 1;
  return serve();
}

const shipped = 16384;
const defaults = (): IonDefaults => ({ fields: stored.ctx_size === shipped ? { ctx_size: shipped } : {}, shipped: { ctx_size: shipped }, notice: false });
const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

function type(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
const button = (label: string) => [...container.querySelectorAll("button")].find((b) => b.textContent === label)!;
// Port, then Context size: the Server defaults section's first number fields.
const contextField = () => container.querySelectorAll<HTMLInputElement>("input[type=number]")[1];

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  stored = { default_host: "127.0.0.1", default_port: 8080, llama_server_path: null, ctx_size: 4096, n_gpu_layers: null,
    threads: null, extra_args: null, recommended_flags: true, allowed_web_pages: null, metrics: false };
  revision = 0;
  served.clear();
  ipc.calls.length = 0;
  ipc.handlers = {
    get_settings: serve,
    update_settings: save,
    list_controls: () => [],
    get_launch_policy_features: () => ({ replaces_ion_defaults: true, checks_launches: false }),
    get_ion_defaults: defaults,
    use_ion_default: () => {
      // The backend writes the shipped value itself.
      stored = { ...stored, ctx_size: shipped };
      revision += 1;
      return defaults();
    },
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

it("reads Settings again after Use ion default, so a later edit of that field is no conflict with itself", async () => {
  await act(async () => { root.render(<Settings />); });
  expect(contextField().value).toBe("4096");
  await act(async () => { button(`Use ion default (${shipped.toLocaleString()})`).click(); });
  await act(async () => { button("Confirm").click(); });
  expect(contextField().value).toBe(String(shipped));

  await act(async () => { type(contextField(), "9000"); });
  await act(async () => { button("Save defaults").click(); });
  expect(container.querySelector('[aria-label="Settings changed elsewhere"]')).toBeNull();
  expect(stored.ctx_size).toBe(9000);
});
