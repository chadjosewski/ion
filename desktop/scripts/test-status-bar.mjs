// The status bar's summary names the running server from server state and status alone, never from Home's selection.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const result = await build({
  absWorkingDir: root, entryPoints: ["src/components/StatusBar.tsx"], bundle: true, write: false,
  platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
  plugins: [{
    name: "stub-tauri-ipc",
    setup(builder) {
      builder.onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "fixture" }));
      builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
        contents: "export const invoke = async () => null; export const listen = async () => () => {};",
      }));
    },
  }],
});
const module = { exports: {} };
vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: "status-bar.ts" })(module, module.exports, require);
const { statusSummary } = module.exports;

const config = { model_path: "/models/a.gguf", host: "::1", port: 8099 };
const launch = { args: [{ words: ["--ctx-size", "8192"] }] };
const server = (phase, extra = {}) => ({ id: 3, phase, config, pid: 42, stop_error: null, launch, ...extra });
const stopped = { id: 3, phase: "stopped", config: null, pid: null, stop_error: null };

assert.deepEqual(statusSummary(stopped, null, false), { tone: "stopped", text: "Server stopped · not listening" });
assert.deepEqual(statusSummary(server("starting"), { running: false, endpoint: "127.0.0.1:8080" }, false), { tone: "busy", text: "Starting · a.gguf" });
// Readiness checks that ended without an answer: nothing is under way, so no busy pulse.
assert.deepEqual(statusSummary(server("starting", { readiness: { attempt: 1, unknown: "deadline" } }), null, false),
  { tone: "unknown", text: "Readiness unknown · a.gguf" });
assert.deepEqual(statusSummary(server("starting", { readiness: { attempt: 2, unknown: null } }), null, false),
  { tone: "busy", text: "Starting · a.gguf" }, "a Retry's checks are under way");
// ion's own ready server names its configured endpoint, not a stale poll's, and its context.
assert.deepEqual(statusSummary(server("ready"), { running: true, endpoint: "127.0.0.1:8080", model_id: "other", autostart: null }, false),
  { tone: "running", text: "Running · a.gguf · [::1]:8099 · ctx 8192" });
assert.deepEqual(statusSummary(server("stopping"), { running: true, endpoint: "[::1]:8099" }, false), { tone: "busy", text: "Stopping…" });
assert.deepEqual(statusSummary(server("stopping", { stop_error: "ion could not end it." }), null, false), { tone: "busy", text: "Stop not confirmed · a.gguf" });
const autostart = { running: true, endpoint: "127.0.0.1:8080", model_id: "m", autostart: { label: "ion", preset_name: "Daily" } };
assert.deepEqual(statusSummary(stopped, autostart, true), { tone: "running", text: "Auto-start server · Daily · 127.0.0.1:8080" });
assert.deepEqual(statusSummary(stopped, { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: null }, false),
  { tone: "external", text: "External server · 127.0.0.1:8080" });
// Without a context in the launch record, the figure is left out.
assert.equal(statusSummary(server("ready", { launch: undefined }), null, false).text, "Running · a.gguf · [::1]:8099");
console.log("test-status-bar ok");
