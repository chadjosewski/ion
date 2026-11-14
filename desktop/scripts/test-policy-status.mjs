import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import ts from "typescript";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const read = (file) => readFileSync(new URL(file, import.meta.url), "utf8");
const compilerOptions = { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX };
const compile = (code) => ts.transpileModule(code, { compilerOptions }).outputText;
function loadModule(code, scope = {}, mocks = {}) {
  const module = { exports: {} };
  vm.runInNewContext(compile(code), { ...scope, module, exports: module.exports, require: (id) => mocks[id] ?? require(id) });
  return module.exports;
}
async function load(entry) {
  const result = await build({
    absWorkingDir: root, entryPoints: [entry], bundle: true, write: false,
    platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
    plugins: [{
      name: "stub-tauri-ipc",
      setup(builder) {
        builder.onResolve({ filter: /^@tauri-apps\/api\// }, ({ path }) => ({ path, namespace: "fixture" }));
        builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
          contents: "export const invoke = async () => null; export const listen = async () => () => {};",
        }));
      },
    }],
  });
  const module = { exports: {} };
  // Run in this realm, not a new context, so deepStrictEqual sees the same prototypes.
  const run = vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: entry });
  run(module, module.exports, require);
  return module.exports;
}

const { useAppStore } = loadModule(read("../src/store/appStore.ts"));
const reason = { headline: "Example stop.", findings: [], working: [], immediate: false };
useAppStore.getState().applyServerState({ id: 1, phase: "ready", config: null, pid: 1, stop_error: null });
assert.equal(useAppStore.getState().applyServerExit({ id: 1, code: null, signal: 15, message: "stopped by signal 15 (SIGTERM)", stop_reason: reason }), true);
assert.deepEqual(useAppStore.getState().server.stop_reason, reason);
const { lastLauncherRefusal } = await load("src/lib/launchPolicy.ts");
assert.equal(lastLauncherRefusal(["[herd] Engine started; launcher owns its lifetime.", "[herd] Refused before start: No."]), "No.");
assert.equal(lastLauncherRefusal(["[herd] Refused before start: Old.", "[herd] Engine started; launcher owns its lifetime."]), null);
const { PolicyStopNotice } = await load("src/components/PolicyStopNotice.tsx");
const stop = { version: 1, fingerprint: "00ff", preset_id: "p1", stopped_at: "2026-11-13T10:00:00Z", reason };
const render = (props) => renderToStaticMarkup(createElement(PolicyStopNotice, { busy: false, onAcknowledge() {}, ...props }));
assert.match(render({ stop, error: null }), /Auto-start stopped by policy[\s\S]*Example stop\.[\s\S]*Acknowledge stop/);
assert.match(render({ stop: null, error: "the policy stop record cannot be read" }), /cannot be read[\s\S]*Acknowledge stop/, "an unreadable record can still be cleared");
assert.equal(render({ stop: null, error: null }), "");
// A HerdError prefix is stripped, so the record's own sentence is not doubled.
const doubled = render({ stop: null, error: "system detection failed: the policy stop record cannot be read" });
assert.match(doubled, /The policy stop record cannot be read\./);
assert.doesNotMatch(doubled, /cannot be read: /);
assert.match(render({ stop: null, error: "io error: permission denied" }), /The policy stop record cannot be read: permission denied/);
console.log("policy status checks passed");
