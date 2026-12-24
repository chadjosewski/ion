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
    absWorkingDir: root, stdin: { contents: `export * from "./${entry}"; export { useAppStore as fixtureStore } from "./src/store/appStore";`, resolveDir: root }, bundle: true, write: false,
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

const { useAppStore } = loadModule(read("../src/store/appStore.ts"), {}, {
  "../lib/servingDiagnostics": loadModule(read("../src/lib/servingDiagnostics.ts")),
});
const reason = { headline: "Example stop.", findings: [], working: [], immediate: false };
useAppStore.getState().applyServerState({ id: 1, phase: "ready", config: null, pid: 1, stop_error: null });
assert.equal(useAppStore.getState().applyServerExit({ id: 1, code: null, signal: 15, message: "stopped by signal 15 (SIGTERM)", stop_reason: reason }), true);
assert.deepEqual(useAppStore.getState().server.stop_reason, reason);
const { lastLauncherRefusal } = await load("src/lib/launchPolicy.ts");
assert.equal(lastLauncherRefusal(["[ion] Engine started; launcher owns its lifetime.", "[ion] Refused before start: No."]), "No.");
assert.equal(lastLauncherRefusal(["[ion] Refused before start: Old.", "[ion] Engine started; launcher owns its lifetime."]), null);
const { PolicyStopNotice } = await load("src/components/PolicyStopNotice.tsx");
const stop = { version: 1, fingerprint: "00ff", stopped_at: "2026-11-13T10:00:00Z", reason, applicability: "matches" };
const render = (props) => renderToStaticMarkup(createElement(PolicyStopNotice, { busy: false, onAcknowledge() {}, ...props }));
assert.match(render({ stop, error: null }), /Auto-start stopped by policy[\s\S]*Example stop\.[\s\S]*Acknowledge stop/);
assert.match(render({ stop, error: null }), /This stop applies to the current auto-start configuration/);
const historical = render({ stop: { ...stop, applicability: "differs" }, error: null });
assert.match(historical, /does not apply to the current auto-start configuration/);
assert.match(historical, /will apply again if the stopped configuration returns/);
assert.doesNotMatch(historical, /Auto-start stopped by policy|It blocks that launch/);
const unknown = render({ stop: { ...stop, applicability: "unknown" }, error: null, onRefresh() {} });
assert.match(unknown, /could not determine whether this stop applies/);
assert.match(unknown, /Refresh status/);
assert.doesNotMatch(unknown, /Auto-start stopped by policy/);
const refreshing = render({ stop, error: null, refreshing: true });
assert.match(refreshing, /Checking whether this stop applies/);
assert.doesNotMatch(refreshing, /Auto-start stopped by policy|It blocks that launch/);
assert.match(render({ stop, error: null, acknowledgeError: "permission denied" }), /role="alert"[^>]*><span[^>]*data-full-text[^>]*>Could not acknowledge the stop: permission denied/);
assert.match(render({ stop: null, error: "the policy stop record cannot be read" }), /cannot be read[\s\S]*Acknowledge stop/, "an unreadable record can still be cleared");
assert.equal(render({ stop: null, error: null }), "");
// An IonError prefix is stripped, so the record's own sentence is not doubled.
const doubled = render({ stop: null, error: "system detection failed: the policy stop record cannot be read" });
assert.match(doubled, /The policy stop record cannot be read\./);
assert.doesNotMatch(doubled, /cannot be read: /);
assert.match(render({ stop: null, error: "io error: permission denied" }), /The policy stop record cannot be read: permission denied/);
// Home's top card shows a launch policy's stop from the store, in Fit check, so it survives a reload.
const stoppedServer = { id: 1, phase: "stopped", config: null, pid: null, stop_error: null, stop_reason: reason };
const topCard = await load("src/components/home/TopCard.tsx");
// Zustand's SSR snapshot is isolated to this bundled fixture.
topCard.fixtureStore.getInitialState().server = stoppedServer;
const config = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const card = { kind: "config", rowId: "model:/m/a.gguf", config, label: "Last used", setupName: null };
const queue = { subscribe: () => () => {}, revision: () => "", pending: () => false, hold() {}, idle: async () => {}, recheck() {}, answer: () => null };
const cardHtml = renderToStaticMarkup(createElement(topCard.TopCardContainer, { card, queue, signIn: null, signInConfig: null, tab: "fit",
  onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {} }));
// In Fit check the stop's panel shows; above the tabs, on every tab, the notice slot names it.
assert.match(cardHtml, /data-notice="policy-stop"[\s\S]*role="tablist"[\s\S]*<div data-decision-panel="true"[^>]*role="status"><div class="font-semibold">Stopped by a launch policy extension<\/div><span[^>]*>Example stop\./);
const basicsHtml = renderToStaticMarkup(createElement(topCard.TopCardContainer, { card, queue, signIn: null, signInConfig: null, tab: "basics",
  onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {} }));
assert.match(basicsHtml, /<div data-notice-slot="true"[^>]*><div data-notice="policy-stop"[^>]*><span[^>]*>Stopped by a launch policy extension: Example stop\.<\/span><\/div><button type="button" data-notice-more="true" aria-label="Open Fit check"[^>]*>Fit check<\/button><\/div>[\s\S]*?role="tablist"/,
  "a config card on Basics with a stop reason names the stop in the notice slot, which opens Fit check");
assert.doesNotMatch(basicsHtml, /data-decision-panel/, "the panel itself is in Fit check");
// A card with no Fit check (another server running, or no model) still shows it.
for (const other of [{ kind: "running", owner: "external", rowId: null }, { kind: "empty" }]) {
  const otherHtml = renderToStaticMarkup(createElement(topCard.TopCardContainer, { card: other, queue, signIn: null, signInConfig: null,
    onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {} }));
  assert.match(otherHtml, /Stopped by a launch policy extension[\s\S]*Example stop\./, other.kind);
}
console.log("policy status checks passed");
