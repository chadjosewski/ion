import { expect, it } from "vitest";
import type { Settings } from "../api/tauri";
import { SAVED_FIELDS, conflictValue, keepTheirs, patchConflictKey, rebase, settingsConflict } from "./settingsEdits";

const settings = (patch: Partial<Settings> = {}): Settings => ({
  default_host: "127.0.0.1", default_port: 8080, llama_server_path: null, ctx_size: 16384, n_gpu_layers: null,
  threads: null, extra_args: null, recommended_flags: true, allowed_web_pages: null, metrics: false, extensions: {}, revision: "r0", ...patch,
});

it("moves a draft onto a newer copy: untouched fields and extension ids follow it, edited ones stay", () => {
  const since = settings({ extensions: { "edit.a": { level: 1, mode: "fast" }, "edit.d": { v: 1 } } });
  // edit.a is untouched (key order aside), edit.b edited, edit.d one the newer copy lacks.
  const draft = settings({ threads: 7, extensions: { "edit.a": { mode: "fast", level: 1 }, "edit.b": { mode: "slow" }, "edit.d": { v: 1 } } });
  const now = settings({ default_port: 9123, threads: 2, llama_server_path: "/e/llama-server", revision: "r2",
    extensions: { "edit.a": { mode: "eco", level: 1 }, "edit.b": { mode: "fast" }, "edit.e": { v: 2 } } });
  expect(rebase(draft, since, now)).toEqual({
    ...now, threads: 7,
    extensions: { "edit.a": { mode: "eco", level: 1 }, "edit.b": { mode: "slow" }, "edit.d": { v: 1 }, "edit.e": { v: 2 } },
  });
});

it("keeps the other value of a conflicting field or extension id, and an id the file lacks is dropped", () => {
  const current = settings({ default_port: 9123, extensions: { "edit.b": { mode: "fast" } } });
  const draft = settings({ default_port: 9200, extensions: { "edit.b": { mode: "eco" }, "edit.c": { v: 1 } } });
  expect(keepTheirs(draft, { field: "default_port", base: 8080, theirs: 9123, yours: 9200 }, current).default_port).toBe(9123);
  expect(keepTheirs(draft, { field: "extension", extension_id: "edit.b", base: null, theirs: null, yours: null }, current).extensions)
    .toEqual({ "edit.b": { mode: "fast" }, "edit.c": { v: 1 } });
  expect(keepTheirs(draft, { field: "extension", extension_id: "edit.c", base: null, theirs: null, yours: null }, current).extensions)
    .toEqual({ "edit.b": { mode: "eco" } });
});

it("reads a Settings conflict by its kind, and nothing else", () => {
  const details = { kind: "settings_conflict", revision: "r1", current: settings(), base_known: true, conflicts: [] };
  expect(settingsConflict({ error: { code: "conflict", message: "m", retryable: true, details } })?.revision).toBe("r1");
  expect(settingsConflict({ error: { code: "conflict", message: "m", retryable: true, details: { ...details, kind: "paths_busy" } } })).toBeNull();
  expect(settingsConflict({ error: { code: "conflict", message: "m", retryable: true, details: { ...details, kind: undefined } } })).toBeNull();
  expect(settingsConflict({ error: { code: "conflict", message: "m", retryable: true } })).toBeNull();
  expect(settingsConflict(new Error("settings_conflict"))).toBeNull();
});

it("names a decision patch's field as its conflict does, and shows values plainly", () => {
  expect(patchConflictKey("ctx_size")).toBe("ctx_size");
  expect(patchConflictKey("extensions/acme.limits/max")).toBe("extension:acme.limits");
  expect([null, true, false, "", "--flag", 9123, { b: 1, a: 2 }].map(conflictValue))
    .toEqual(["not set", "on", "off", "empty", "--flag", "9123", '{"a":2,"b":1}']);
});

it("lists every Settings field but those with their own writer as a saved field", () => {
  // Typed over every Settings key: a new field fails to compile here until it is listed.
  const every: Record<keyof Settings, "saved" | "own"> = {
    default_host: "saved", default_port: "saved", llama_server_path: "own", ctx_size: "saved", n_gpu_layers: "saved",
    threads: "saved", extra_args: "saved", recommended_flags: "saved", allowed_web_pages: "saved", metrics: "saved", autostart_recovery: "own", extensions: "own", revision: "own",
  };
  expect(Object.entries(every).filter(([, kind]) => kind === "saved").map(([key]) => key).sort()).toEqual([...SAVED_FIELDS].sort());
});
