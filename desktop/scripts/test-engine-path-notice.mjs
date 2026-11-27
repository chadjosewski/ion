// The Paths notice for an engine path that paths.json overrides: shown only when
// the stored path differs from the one in effect. Use this path saves the Paths
// form with that path; Forget stored path asks inline, then removes it from the
// settings file. Fixtures stub IPC; no native settings or paths are read.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import ts from "typescript";
import { renderToStaticMarkup } from "react-dom/server";

const require = createRequire(import.meta.url);
const read = (file) => readFileSync(new URL(file, import.meta.url), "utf8");
const compilerOptions = { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX };
const compile = (code) => ts.transpileModule(code, { compilerOptions }).outputText;
function loadModule(code, scope = {}) {
  const module = { exports: {} };
  vm.runInNewContext(compile(code), { ...scope, module, exports: module.exports, require });
  return module.exports;
}
const count = (text, pattern) => (text.match(pattern) ?? []).length;

// The notice renders only for a stored path that is not the one in effect.
const { UnusedEnginePathNotice } = loadModule(read("../src/components/UnusedEnginePathNotice.tsx"));
const noticeProps = { disabled: false, note: null, onUse: () => {}, confirmingForget: false, forgetting: false, forgetError: null,
  onForget: () => {}, onConfirmForget: () => {}, onCancelForget: () => {} };
const render = (props) => renderToStaticMarkup(UnusedEnginePathNotice({ ...noticeProps, ...props }));
const stored = String.raw`D:\e\llama-server.exe`;
const other = String.raw`D:\f\llama-server.exe`;
const shown = render({ stored, inEffect: other });
assert.match(shown, /llama-server\.exe/);
assert.ok(shown.includes(stored) && shown.includes(other), shown);
assert.match(shown, /not in use/);
assert.match(shown, /Use this path/);
assert.match(shown, /Forget stored path/);
assert.match(shown, /Use this path saves the whole Paths form with this engine path\./);
assert.match(shown, /text-orange-400/, "a warning uses the orange style");
assert.match(shown, /bg-sky-500[^"]*">Use this path/, "Use this path is the sky primary");
assert.match(shown, /bg-zinc-700[^"]*">Forget stored path/, "Forget stored path is neutral");
assert.equal(count(shown, /disabled=""/g), 0, "both actions are enabled");
assert.match(render({ stored, inEffect: null }), /sets none/);
assert.equal(render({ stored, inEffect: stored }), "", "the same path shows nothing");
assert.equal(render({ stored: null, inEffect: other }), "", "no stored path shows nothing");
const disabled = render({ stored, inEffect: other, disabled: true });
assert.equal(count(disabled, /<button[^>]*disabled=""[^>]*>(Use this path|Forget stored path)</g), 2, "both actions are disabled");
// Forget stored path asks inline: the stored path, a confirm and a cancel button, no other action.
const asking = render({ stored, inEffect: other, confirmingForget: true });
assert.ok(asking.split(stored).length - 1 >= 2, "the confirmation names the stored path");
assert.match(asking, /Remove .* from the settings file\?/);
assert.match(asking, /<button[^>]*>Confirm forget<\/button>/);
assert.match(asking, /<button[^>]*>Cancel<\/button>/);
assert.doesNotMatch(asking, /Use this path|Forget stored path/);
assert.match(render({ stored, inEffect: other, confirmingForget: true, disabled: true }), /<button[^>]*disabled=""[^>]*>Confirm forget/);
assert.match(render({ stored, inEffect: other, confirmingForget: true, forgetting: true }), /Forgetting…/);
const refusedMarkup = render({ stored, inEffect: other, forgetError: "The paths file now sets this engine path. Nothing was changed." });
assert.match(refusedMarkup, /role="alert"[^>]*>The paths file now sets this engine path\. Nothing was changed\./);
// Once used or forgotten, the notice gives way to the cyan note that says what happened.
const used = render({ stored: null, inEffect: stored, note: `Save paths set the engine path to ${stored}.` });
assert.match(used, /text-cyan-300/);
assert.match(used, /Save paths set the engine path/);
assert.doesNotMatch(used, /Use this path/);

// Settings: the production handlers run against stubbed state and IPC.
const settingsSource = read("../src/pages/Settings.tsx");
assert.doesNotMatch(settingsSource, /window\.confirm/);
const page = ts.createSourceFile("Settings.tsx", settingsSource, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
function findAll(predicate) {
  const found = [];
  function visit(node) { if (predicate(node)) found.push(node); ts.forEachChild(node, visit); }
  visit(page);
  return found;
}
function find(predicate) {
  const found = findAll(predicate);
  assert.equal(found.length, 1, "expected one production node");
  return found[0];
}
const initializer = (name) => find((node) => ts.isVariableDeclaration(node) && node.name.getText(page) === name).initializer.getText(page);
const notice = find((node) => ts.isJsxSelfClosingElement(node) && node.tagName.getText(page) === "UnusedEnginePathNotice");
const attribute = (name) => notice.attributes.properties.find((p) => p.name?.getText(page) === name)?.initializer?.getText(page);
assert.equal(attribute("onUse"), "{handleUseStoredEnginePath}");
assert.equal(attribute("onForget"), "{handleForgetStoredEnginePath}");
assert.equal(attribute("onConfirmForget"), "{handleConfirmForget}");
assert.equal(attribute("onCancelForget"), "{handleCancelForget}");
assert.equal(attribute("confirmingForget"), "{confirmForget}");
assert.equal(attribute("forgetting"), "{forgetting}");
assert.equal(attribute("forgetError"), "{forgetError}");
assert.equal(attribute("stored"), "{unusedEngine}");
assert.equal(attribute("note"), "{engineNote}");
assert.equal(attribute("inEffect"), "{savedPaths?.llama_server_path ?? null}");
// Both actions follow Save paths' gates, invalid paths included, and wait for a forget in flight.
assert.equal(attribute("disabled"),
  "{pathsInvalid || pathsBusy || savingDefaults || busy || forgetting || pathBlockReason !== null || !engine}");
const savePathsButton = find((node) => ts.isJsxOpeningElement(node) && node.tagName.getText(page) === "button"
  && node.attributes.properties.some((p) => p.initializer?.getText(page) === "{() => void handleSavePaths()}"));
const saveGates = savePathsButton.attributes.properties.find((p) => p.name?.getText(page) === "disabled").initializer.getText(page)
  .replace(/^\{|\}$/g, "").split(" || ").filter((gate) => gate !== "!pathsChanged");
for (const gate of saveGates) assert.ok(attribute("disabled").includes(gate), `the notice is disabled when ${gate}`);
// Only the llama.cpp engine has an engine path to show.
const gate = notice.parent;
assert.ok(ts.isBinaryExpression(gate) && gate.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken
  && gate.left.getText(page) === "isLlama", "the notice is gated by isLlama");

function fixture({ stopped = true, result = "saved", invalid = false, forget = async () => {} } = {}) {
  const saved = { models_dir: "/m", venv_path: null, llama_server_path: other, presets_path: "/p.json", settings_path: "/s.json" };
  // The draft has an unsaved Models folder edit: Use this path saves the whole form.
  const view = { paths: { ...saved, models_dir: "/draft-models" }, savedPaths: saved, confirmPaths: null, unusedEngine: stored,
    pathError: null, pathNote: null, engineNote: null, confirmForget: false, forgetting: false, forgetError: null };
  const calls = [];
  const forgets = [];
  const store = {
    server: { phase: stopped ? "stopped" : "running" }, serverBusy: false, download: null, pathsBusy: false, pathsRevision: 1,
    serverConfig: { model_path: "" },
    setPathsBusy: (value) => { store.pathsBusy = value; }, invalidatePathData: () => ++store.pathsRevision,
  };
  const context = vm.createContext({
    useAppStore: { getState: () => store },
    pathOperation: { current: false }, savingDefaults: false,
    get paths() { return view.paths; }, get confirmPaths() { return view.confirmPaths; }, get unusedEngine() { return view.unusedEngine; },
    invalidPaths: () => invalid,
    errorText: (e, fallback) => (typeof e === "string" && e ? e : fallback),
    setPaths: (value) => { view.paths = typeof value === "function" ? value(view.paths) : value; },
    setSavedPaths: (value) => { view.savedPaths = value; },
    setConfirmPaths: (value) => { view.confirmPaths = value; },
    setPathsCommitted: () => {}, setEnv: () => {}, setSettings: () => {},
    setPathError: (value) => { view.pathError = value; }, setPathNote: (value) => { view.pathNote = value; },
    setEngineNote: (value) => { view.engineNote = value; },
    setUnusedEngine: (value) => { view.unusedEngine = value; },
    setConfirmForget: (value) => { view.confirmForget = value; },
    setForgetting: (value) => { view.forgetting = value; },
    setForgetError: (value) => { view.forgetError = value; },
    refreshPathData: async () => {},
    api: {
      updatePaths: async (paths, confirmMigration) => {
        calls.push({ paths, confirmMigration });
        return { status: result, paths };
      },
      forgetUnusedEnginePath: async (path) => { forgets.push(path); return forget(path); },
    },
  });
  vm.runInContext(`var handleSavePaths = ${compile(`(${initializer("handleSavePaths")})`)}`, context);
  const handler = (name) => vm.runInContext(compile(`(${initializer(name)})`), context);
  const renderView = () => render({ stored: view.unusedEngine, inEffect: view.savedPaths.llama_server_path, note: view.engineNote,
    confirmingForget: view.confirmForget, forgetting: view.forgetting, forgetError: view.forgetError });
  return { view, calls, forgets, renderView, use: handler("handleUseStoredEnginePath"), ask: handler("handleForgetStoredEnginePath"),
    cancel: handler("handleCancelForget"), confirm: handler("handleConfirmForget") };
}

// The handlers run in another realm: compare plain copies.
const plain = (value) => JSON.parse(JSON.stringify(value));
const f = fixture();
// What Use this path must send: the whole draft, its unsaved Models folder included, with the stored engine path.
const expected = { models_dir: "/draft-models", venv_path: null, llama_server_path: stored, presets_path: "/p.json", settings_path: "/s.json" };
assert.notEqual(f.view.paths.models_dir, f.view.savedPaths.models_dir);
await f.use();
assert.deepEqual(plain(f.calls), [{ paths: expected, confirmMigration: false }]);
assert.equal(f.view.paths.llama_server_path, stored, "the form's engine field holds the stored path");
assert.equal(f.view.unusedEngine, null, "the notice clears once paths.json uses it");
assert.match(f.view.engineNote, /Save paths set the engine path to/);
assert.deepEqual(f.forgets, [], "Use this path never forgets");

// A running server blocks the save: nothing is sent and the reason is shown.
const blocked = fixture({ stopped: false });
await blocked.use();
assert.deepEqual(blocked.calls, []);
assert.match(blocked.view.pathError, /Stop the managed server/);
assert.equal(blocked.view.engineNote, null);
assert.equal(blocked.view.unusedEngine, stored, "the notice stays until a save succeeds");
assert.equal(blocked.view.paths.llama_server_path, stored, "the form's engine field holds the stored path");

// An invalid path in the form: nothing is sent, the field is filled and the reason is shown.
const invalid = fixture({ invalid: true });
await invalid.use();
assert.deepEqual(invalid.calls, []);
assert.equal(invalid.view.pathError, "Fix the marked path before saving paths.");
assert.equal(invalid.view.paths.llama_server_path, stored);
assert.equal(invalid.view.unusedEngine, stored);

// A save that needs the copy confirmation first is not yet a saved path.
const confirm = fixture({ result: "confirm_migration" });
await confirm.use();
assert.equal(confirm.calls.length, 1);
assert.notEqual(confirm.view.confirmPaths, null);
assert.equal(confirm.view.engineNote, null);

// Forget stored path: asking shows the inline confirmation and sends nothing.
const forgot = fixture();
forgot.ask();
assert.equal(forgot.view.confirmForget, true);
assert.deepEqual(forgot.forgets, []);
assert.match(forgot.renderView(), /Confirm forget/);
// Cancel closes it and sends nothing.
forgot.cancel();
assert.equal(forgot.view.confirmForget, false);
assert.deepEqual(forgot.forgets, []);
assert.match(forgot.renderView(), /Forget stored path/);
// Only the confirmation sends the request, with the path it named.
forgot.ask();
await forgot.confirm();
assert.deepEqual(forgot.forgets, [stored]);
assert.deepEqual(forgot.calls, [], "forget never saves paths");
assert.equal(forgot.view.unusedEngine, null);
assert.equal(forgot.view.confirmForget, false);
assert.equal(forgot.view.forgetError, null);
assert.match(forgot.view.engineNote, /was forgotten/);
const afterForget = forgot.renderView();
assert.doesNotMatch(afterForget, /Use this path|Forget stored path/, "the notice is gone");
assert.match(afterForget, /text-cyan-300[^>]*>The stored engine path .* was forgotten/);

// A refusal keeps the notice and shows why.
const why = "system detection failed: The paths file now sets this engine path, so it is in use. Nothing was changed.";
const refused = fixture({ forget: async () => { throw why; } });
refused.ask();
await refused.confirm();
assert.deepEqual(refused.forgets, [stored]);
assert.equal(refused.view.forgetError, why);
assert.equal(refused.view.unusedEngine, stored);
assert.equal(refused.view.engineNote, null);
assert.equal(refused.view.forgetting, false);
const refusedView = refused.renderView();
assert.match(refusedView, /Forget stored path/);
assert.ok(refusedView.includes(why), refusedView);

// The Settings effect asks for the unused engine path and keeps the answer; a failure hides the notice.
const effect = find((node) => ts.isCallExpression(node) && node.expression.getText(page) === "useEffect"
  && node.arguments[0].getText(page).includes("getUnusedEnginePath"));
assert.equal(effect.arguments[1].getText(page), "[pathsBusy]");
async function runEffect(answer) {
  const state = { unusedEngine: "before", asked: 0 };
  const store = { pathsRevision: 1 };
  const resolved = (value) => async () => value;
  const context = vm.createContext({
    pathsBusy: false, useAppStore: { getState: () => store },
    setSettings: () => {}, setError: () => {}, setEnv: () => {}, setPathError: () => {}, setRefreshFailed: () => {},
    setAgent: () => {}, setPaths: () => {}, setSavedPaths: () => {},
    setUnusedEngine: (value) => { state.unusedEngine = value; },
    api: {
      getSettings: resolved({}), getEnvironmentInfo: resolved({}), getAutostartStatus: resolved({}), getPaths: resolved({}),
      getUnusedEnginePath: async () => { state.asked += 1; return answer(); },
    },
  });
  vm.runInContext(compile(`(${effect.arguments[0].getText(page)})`), context)();
  await new Promise((resolve) => setTimeout(resolve, 0));
  return state;
}
assert.deepEqual(await runEffect(() => stored), { unusedEngine: stored, asked: 1 });
assert.deepEqual(await runEffect(() => null), { unusedEngine: null, asked: 1 });
assert.deepEqual(await runEffect(() => { throw "no settings"; }), { unusedEngine: null, asked: 1 });

// The wrappers send the commands the backend registers.
const root = fileURLToPath(new URL("../", import.meta.url));
const bundled = await build({
  absWorkingDir: root, entryPoints: ["src/api/tauri.ts"], bundle: true, write: false, platform: "node", format: "cjs",
  plugins: [{
    name: "stub-tauri-ipc",
    setup(builder) {
      builder.onResolve({ filter: /^@tauri-apps\/api\// }, ({ path }) => ({ path, namespace: "fixture" }));
      builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
        contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {};",
      }));
    },
  }],
});
const ipc = [];
globalThis.fixtureInvoke = async (command, args) => { ipc.push({ command, args }); return null; };
const module = { exports: {} };
vm.runInThisContext(`(function (module, exports, require) {${bundled.outputFiles[0].text}\n})`, { filename: "tauri.ts" })(module, module.exports, require);
await module.exports.api.getUnusedEnginePath();
await module.exports.api.forgetUnusedEnginePath(stored);
assert.deepEqual(ipc, [
  { command: "get_unused_engine_path", args: undefined },
  { command: "forget_unused_engine_path", args: { stored } },
]);
const lib = read("../src-tauri/src/lib.rs");
assert.match(lib, /commands::settings::get_unused_engine_path,/);
assert.match(lib, /commands::settings::forget_unused_engine_path,/);

console.log("engine path notice checks passed");
