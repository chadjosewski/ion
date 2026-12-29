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
  "ctx_size": null, "n_gpu_layers": null, "threads": null, "extra_args": null, "recommended_flags": false, "allowed_web_pages": null, "metrics": false,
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

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

// What the fixture's file holds, and each copy it served, by revision. As the
// backend does, a save from a served copy writes the fields that copy changed and
// replaces each extension id it sends; a field changed on disk since the copy was
// read, and changed by the save to another value, conflicts, and nothing is
// written. Every reply is what the file then holds, with its revision.
let stored: AppSettings;
let revision = 0;
const served = new Map<string, AppSettings>();
const SAVED = ["default_host", "default_port", "ctx_size", "n_gpu_layers", "threads", "extra_args", "recommended_flags", "allowed_web_pages", "metrics"] as const;
function serve(): AppSettings {
  const copy = { ...clone(stored), revision: `r${revision}` };
  served.set(copy.revision, clone(stored));
  return copy;
}
/** Another window or program writes `patch` to the file. */
function writeElsewhere(patch: Partial<AppSettings>) {
  stored = { ...stored, ...patch };
  revision += 1;
}
function storeSave(args: Record<string, unknown> | undefined): AppSettings {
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
    throw { error: { code: "conflict", retryable: true, message: "Settings changed in another window or program since this page read them, so nothing was saved.",
      details: { kind: "settings_conflict", revision: `r${revision}`, current: serve(), base_known: base !== undefined, conflicts } } };
  }
  stored = { ...(next as unknown as AppSettings), extensions: { ...stored.extensions, ...sent.extensions } };
  revision += 1;
  return serve();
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
const portField = () => container.querySelector<HTMLInputElement>("input[type=number]")!;
const threadsField = () => [...container.querySelectorAll("label")].find((label) => label.textContent === "Threads")!
  .parentElement!.querySelector<HTMLInputElement>("input")!;
const conflictNotice = () => container.querySelector<HTMLElement>('[aria-label="Settings changed elsewhere"]');
const noticeButton = (label: string) => [...conflictNotice()!.querySelectorAll("button")].find((b) => b.textContent === label)!;
const saveDefaults = () => [...container.querySelectorAll("button")].find((b) => b.textContent === "Save defaults" || b.textContent === "Saving…")!;

async function renderSettings() {
  await act(async () => { root.render(<Settings />); });
  expect(modeInput().value).toBe("fast");
}

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  ipc.calls.length = 0;
  ipc.handlers = {
    get_settings: serve,
    list_controls: () => controls,
    update_settings: storeSave,
  };
  stored = JSON.parse(storedText);
  revision = 0;
  served.clear();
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
      stored = clone(args!.settings) as AppSettings;
      delete stored.revision;
      revision += 1;
      return serve();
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
    writeElsewhere({ extensions: { ...stored.extensions, "opaque.a": { big: 1 } } });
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

describe("Settings saves beside another writer", () => {
  it("adopts a field another writer changed when a save returns, so a later save keeps it", async () => {
    await renderSettings();
    writeElsewhere({ default_port: 9123 });
    await act(async () => { type(modeInput(), "b1"); });
    await act(async () => { saveDefaults().click(); });
    expect(portField().value).toBe("9123");

    await act(async () => { type(modeInput(), "b2"); });
    await act(async () => { saveDefaults().click(); });
    const [first, second] = savedPayloads();
    expect(first.revision).toBe("r0");
    expect(second).toMatchObject({ default_port: 9123, revision: "r2" });
    expect(stored.default_port).toBe(9123);
    expect(stored.extensions!["edit.b"]).toEqual({ mode: "b2", level: 1 });
  });

  it("adopts an extension value another writer changed when a save returns, so a later save keeps it", async () => {
    await renderSettings();
    writeElsewhere({ extensions: { ...stored.extensions, "edit.b": { mode: "slow", level: 1 } } });
    await act(async () => { type(portField(), "8081"); });
    await act(async () => { saveDefaults().click(); });
    expect(modeInput().value).toBe("slow");

    await act(async () => { type(portField(), "8082"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads().map((payload) => payload.extensions)).toEqual([{}, {}]);
    expect(stored.extensions!["edit.b"]).toEqual({ mode: "slow", level: 1 });

    // Editing it now starts from the value the file holds.
    await act(async () => { type(modeInput(), "eco"); });
    await act(async () => { saveDefaults().click(); });
    expect(savedPayloads()[2].extensions).toEqual({ "edit.b": { mode: "eco", level: 1 } });
  });

  it("asks per field when another writer changed the same one, and Use mine saves again from the copy it returned", async () => {
    const confirm = vi.spyOn(window, "confirm");
    await renderSettings();
    writeElsewhere({ default_port: 9123 });
    await act(async () => { type(portField(), "9200"); });
    await act(async () => { saveDefaults().click(); });

    expect(conflictNotice()?.textContent).toContain("9123");
    expect(conflictNotice()?.textContent).toContain("9200");
    expect(saveDefaults().disabled).toBe(true);
    expect(container.querySelector('[role="alert"]')).toBeNull();
    expect(stored.default_port).toBe(9123);

    await act(async () => { noticeButton("Use mine").click(); });
    const payloads = savedPayloads();
    expect(payloads).toHaveLength(2);
    expect(payloads[1]).toMatchObject({ default_port: 9200, revision: "r1" });
    expect(stored.default_port).toBe(9200);
    expect(conflictNotice()).toBeNull();
    expect(portField().value).toBe("9200");
    expect(confirm).not.toHaveBeenCalled();
  });

  it("Keep theirs takes the other value, and the save that follows keeps the page's other edits", async () => {
    await renderSettings();
    writeElsewhere({ default_port: 9123 });
    await act(async () => { type(portField(), "9200"); });
    await act(async () => { type(modeInput(), "b1"); });
    await act(async () => { saveDefaults().click(); });
    expect(stored.extensions!["edit.b"]).toEqual({ mode: "fast", level: 1 });

    await act(async () => { noticeButton("Keep theirs").click(); });
    expect(portField().value).toBe("9123");
    expect(savedPayloads()[1]).toMatchObject({ default_port: 9123, revision: "r1" });
    expect(stored.default_port).toBe(9123);
    expect(stored.extensions!["edit.b"]).toEqual({ mode: "b1", level: 1 });
    expect(conflictNotice()).toBeNull();
  });

  it("waits for every field to be valid before a choice saves again", async () => {
    useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
    await renderSettings();
    writeElsewhere({ default_port: 9123 });
    await act(async () => { type(portField(), "9200"); });
    await act(async () => { saveDefaults().click(); });
    await act(async () => { type(threadsField(), "0"); });

    expect(noticeButton("Keep theirs").disabled).toBe(true);
    expect(noticeButton("Use mine").disabled).toBe(true);
    await act(async () => { noticeButton("Use mine").click(); });
    expect(savedPayloads()).toHaveLength(1);
    expect(conflictNotice()).not.toBeNull();
  });

  it("asks only about the page's own edits when ion cannot tell which copy is newer", async () => {
    useAppStore.setState({ platform: { os: "windows", engine: "llamacpp" } });
    await renderSettings();
    // The copy this page read is no longer known to the backend.
    served.clear();
    writeElsewhere({ threads: 3 });
    await act(async () => { type(portField(), "9200"); });
    await act(async () => { saveDefaults().click(); });

    expect(conflictNotice()?.textContent).toContain("cannot tell which copy is newer");
    expect(conflictNotice()?.textContent).toContain("Port");
    expect(conflictNotice()?.textContent).not.toContain("Threads");
    expect(threadsField().value).toBe("3");

    await act(async () => { noticeButton("Use mine").click(); });
    expect(savedPayloads()[1]).toMatchObject({ default_port: 9200, threads: 3 });
    expect([stored.default_port, stored.threads]).toEqual([9200, 3]);
    expect(conflictNotice()).toBeNull();
  });

  it("shows a conflict that is no Settings conflict as an error, not as a choice", async () => {
    ipc.handlers.update_settings = () => Promise.reject({ error: { code: "conflict", retryable: true, message: "The engine path changed. Reload Settings and use Save paths to change it." } });
    await renderSettings();
    await act(async () => { type(portField(), "8081"); });
    await act(async () => { saveDefaults().click(); });
    expect(conflictNotice()).toBeNull();
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("The engine path changed.");
  });
});
