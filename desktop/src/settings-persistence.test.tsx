// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ControlGroup, ExtensionValues, Settings as AppSettings } from "./api/tauri";
import { changedExtensions } from "./lib/extensionChanges";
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
    // Record what crosses the IPC boundary: JSON, as Tauri serializes it.
    ipc.calls.push({ command, args: args === undefined ? undefined : JSON.parse(JSON.stringify(args)) });
    const handler = ipc.handlers[command];
    return handler ? Promise.resolve().then(() => handler(args)) : new Promise(() => {});
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));

// "opaque.a" has no control on this page; its integer was already rounded when
// the stored text was parsed, so writing it back would change the file.
const storedText = `{
  "default_host": "127.0.0.1", "default_port": 8080, "llama_server_path": null,
  "ctx_size": null, "n_gpu_layers": null, "threads": null, "extra_args": null, "recommended_flags": false,
  "extensions": {
    "opaque.a": { "big": 12345678901234567890, "ratio": 0.1 },
    "edit.b": { "mode": "fast", "level": 1 }
  }
}`;
const controls: ControlGroup[] = [{
  extension_id: "edit.b",
  controls: [{ key: "mode", label: "Mode", help: "", kind: { type: "text", max_len: 32 }, default: null, restart: "next_request", provenance: null }],
  problem: null,
}];
const initialStore = useAppStore.getState();
let container: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

// What the fixture's file holds. As the backend does, a save replaces each id it
// sends, keeps the others, and answers with what the file then holds.
let stored: AppSettings;
function storeSave(args: Record<string, unknown> | undefined): AppSettings {
  const sent = JSON.parse(JSON.stringify(args!.settings)) as AppSettings;
  stored = { ...sent, extensions: { ...stored.extensions, ...sent.extensions } };
  return JSON.parse(JSON.stringify(stored));
}

/** The `settings` argument of each update_settings call, as sent. */
function savedPayloads(): AppSettings[] {
  return ipc.calls.filter((c) => c.command === "update_settings").map((c) => c.args!.settings as AppSettings);
}

function type(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

const modeInput = () => document.getElementById("ext-edit.b-mode") as HTMLInputElement;
const portInput = () => [...container.querySelectorAll<HTMLInputElement>("input[type=number]")]
  .find((input) => input.value === "8080" || input.value === "8081" || input.value === "8082")!;
const saveDefaults = () => [...container.querySelectorAll("button")].find((b) => b.textContent === "Save defaults" || b.textContent === "Saving…")!;

async function renderSettings() {
  await act(async () => { root.render(<Settings />); });
  expect(modeInput().value).toBe("fast");
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  ipc.calls.length = 0;
  ipc.handlers = {
    get_settings: () => JSON.parse(storedText),
    list_controls: () => controls,
    update_settings: storeSave,
  };
  stored = JSON.parse(storedText);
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

describe("changedExtensions", () => {
  const baseline: ExtensionValues = { a: { x: 1, y: [1, 2] }, b: { v: 1 } };

  it("omits unchanged ids, comparing values regardless of key order", () => {
    expect(changedExtensions({ a: { y: [1, 2], x: 1 }, b: { v: 1 } }, baseline)).toEqual({});
  });

  it("sends a changed id whole, without merging into the baseline", () => {
    expect(changedExtensions({ a: { x: 1, y: [1, 2] }, b: { w: 2 } }, baseline)).toEqual({ b: { w: 2 } });
    expect(changedExtensions({ a: { x: 1, y: [2, 1] }, b: { v: 1 } }, baseline)).toEqual({ a: { x: 1, y: [2, 1] } });
  });

  it("sends a new id and an explicit null, and omits an id the draft lacks", () => {
    expect(changedExtensions({ a: null, c: { v: 3 } }, baseline)).toEqual({ a: null, c: { v: 3 } });
    expect(changedExtensions({}, baseline)).toEqual({});
    expect(changedExtensions(undefined, baseline)).toEqual({});
    expect(changedExtensions({ b: { v: 1 } }, undefined)).toEqual({ b: { v: 1 } });
  });
});

describe("Settings defaults save", () => {
  it("omits an untouched extension holding an already-rounded number from a port-only save", async () => {
    await renderSettings();
    await act(async () => { type(portInput(), "8081"); });
    await act(async () => { saveDefaults().click(); });

    const [payload] = savedPayloads();
    expect(payload.default_port).toBe(8081);
    expect(payload.extensions).toEqual({});
  });

  it("sends only the id still changed after an in-flight save, and neither id afterwards", async () => {
    const first = deferred<AppSettings>();
    ipc.handlers.update_settings = () => first.promise;
    await renderSettings();

    await act(async () => { type(modeInput(), "b1"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[0].extensions).toEqual({ "edit.b": { mode: "b1", level: 1 } });

    // B changes again before the save completes; the backend then answers
    // with what the file holds, which has B1.
    await act(async () => { type(modeInput(), "b2"); });
    ipc.handlers.update_settings = storeSave;
    await act(async () => { first.resolve(storeSave({ settings: savedPayloads()[0] })); });
    expect(modeInput().value).toBe("b2");

    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[1].extensions).toEqual({ "edit.b": { mode: "b2", level: 1 } });

    await act(async () => { type(portInput(), "8082"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[2].default_port).toBe(8082);
    expect(savedPayloads()[2].extensions).toEqual({});
  });

  it("keeps a failed save's extension change for the retry", async () => {
    ipc.handlers.update_settings = () => Promise.reject({ error: { code: "fixture", retryable: true, message: "Could not write Settings." } });
    await renderSettings();

    await act(async () => { type(modeInput(), "b1"); });
    await act(async () => { saveDefaults().click(); });
    expect(container.textContent).toContain("Could not write Settings.");
    expect(modeInput().value).toBe("b1");

    ipc.handlers.update_settings = storeSave;
    await act(async () => { saveDefaults().click(); });
    const payloads = savedPayloads();
    expect(payloads).toHaveLength(2);
    expect(payloads[1].extensions).toEqual({ "edit.b": { mode: "b1", level: 1 } });
  });

  it("sends every id the file no longer holds after a save recovered it", async () => {
    await renderSettings();
    // The save found the file corrupt and recovered it: the file holds only what was sent.
    ipc.handlers.update_settings = (args) => {
      stored = JSON.parse(JSON.stringify(args!.settings));
      return JSON.parse(JSON.stringify(stored));
    };
    await act(async () => { type(portInput(), "8081"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[0].extensions).toEqual({});

    ipc.handlers.update_settings = storeSave;
    await act(async () => { type(portInput(), "8082"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[1].extensions).toEqual(JSON.parse(storedText).extensions);

    // Once the file holds them again, they are left out.
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[2].extensions).toEqual({});
  });

  it("keeps the loaded baseline when a path save reloads Settings", async () => {
    useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
    const paths = { models_dir: "/fixture/models", venv_path: null, llama_server_path: null, presets_path: "/fixture/presets.json", settings_path: "/fixture/settings.json" };
    ipc.handlers.get_paths = () => paths;
    ipc.handlers.get_environment_info = () => ({ ...paths, app_version: "0.1.0", log_dir: "/fixture/logs", file_log: true });
    ipc.handlers.update_paths = (args) => ({ status: "saved", paths: args!.paths });
    ipc.handlers.list_models = () => [];
    ipc.handlers.list_presets = () => ({ presets: [], default_id: null });
    await renderSettings();

    // The file now holds another A, which the reload after the path save reads; the page
    // keeps its draft, so the baseline it compares against stays the one that draft was
    // loaded with, also once a save's reply carries the file's A.
    stored.extensions!["opaque.a"] = { big: 1 };
    ipc.handlers.get_settings = () => JSON.parse(JSON.stringify(stored));
    const models = container.querySelector<HTMLInputElement>("#path-models_dir")!;
    await act(async () => { type(models, "/fixture/new-models"); });
    await act(async () => { [...container.querySelectorAll("button")].find((b) => b.textContent === "Save paths")!.click(); });
    expect(ipc.calls.filter((c) => c.command === "get_settings").length).toBeGreaterThan(1);

    await act(async () => { type(portInput(), "8081"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[0].extensions).toEqual({});

    // The reply holds the file's A; the page's untouched A must still not be sent.
    await act(async () => { type(portInput(), "8082"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[1].extensions).toEqual({});
    expect(stored.extensions!["opaque.a"]).toEqual({ big: 1 });
  });

  it("omits an extension edited back to its saved value, whatever its key order", async () => {
    await renderSettings();
    // Clearing removes the key; typing it again adds it after "level".
    await act(async () => { type(modeInput(), ""); });
    await act(async () => { type(modeInput(), "fast"); });
    await act(async () => { saveDefaults().click(); });

    expect(savedPayloads()[0].extensions).toEqual({});
  });
});
