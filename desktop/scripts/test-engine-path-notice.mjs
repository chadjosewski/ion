// The Paths notice for an engine path that paths.json overrides: shown only when
// the stored path differs from the one in effect, and its button saves paths
// with that path. Fixtures stub IPC; no native settings or paths are read.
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

// The notice renders only for a stored path that is not the one in effect.
const { UnusedEnginePathNotice } = loadModule(read("../src/components/UnusedEnginePathNotice.tsx"));
const render = (props) => renderToStaticMarkup(UnusedEnginePathNotice({ disabled: false, note: null, onUse: () => {}, ...props }));
const stored = String.raw`D:\e\llama-server.exe`;
const other = String.raw`D:\f\llama-server.exe`;
const shown = render({ stored, inEffect: other });
assert.match(shown, /llama-server\.exe/);
assert.ok(shown.includes(stored) && shown.includes(other), shown);
assert.match(shown, /not in use/);
assert.match(shown, /Use this path/);
assert.match(shown, /text-orange-400/, "a warning uses the orange style");
assert.match(shown, /bg-sky-500/, "the action uses the sky style");
assert.match(render({ stored, inEffect: null }), /sets none/);
assert.equal(render({ stored, inEffect: stored }), "", "the same path shows nothing");
assert.equal(render({ stored: null, inEffect: other }), "", "no stored path shows nothing");
assert.match(render({ stored, inEffect: other, disabled: true }), /disabled=""/);
// Once used, the notice gives way to the note that says what was saved.
const used = render({ stored: null, inEffect: stored, note: `Save paths set the engine path to ${stored}.` });
assert.match(used, /Save paths set the engine path/);
assert.doesNotMatch(used, /Use this path/);

// Settings: the button runs the production handler, which fills the engine field
// and saves through the Save paths handler with that value.
const settingsSource = read("../src/pages/Settings.tsx");
assert.doesNotMatch(settingsSource, /window\.confirm/);
const page = ts.createSourceFile("Settings.tsx", settingsSource, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
function find(predicate) {
  const found = [];
  function visit(node) { if (predicate(node)) found.push(node); ts.forEachChild(node, visit); }
  visit(page);
  assert.equal(found.length, 1, "expected one production node");
  return found[0];
}
const initializer = (name) => find((node) => ts.isVariableDeclaration(node) && node.name.getText(page) === name).initializer.getText(page);
const notice = find((node) => ts.isJsxSelfClosingElement(node) && node.tagName.getText(page) === "UnusedEnginePathNotice");
const attribute = (name) => notice.attributes.properties.find((p) => p.name?.getText(page) === name)?.initializer?.getText(page);
assert.equal(attribute("onUse"), "{handleUseStoredEnginePath}");
assert.equal(attribute("stored"), "{unusedEngine}");
assert.equal(attribute("inEffect"), "{savedPaths?.llama_server_path ?? null}");

function fixture({ stopped = true, result = "saved" } = {}) {
  const saved = { models_dir: "/m", venv_path: null, llama_server_path: other, presets_path: "/p.json", settings_path: "/s.json" };
  const view = { paths: { ...saved, models_dir: "/m" }, savedPaths: saved, confirmPaths: null, unusedEngine: stored,
    pathError: null, pathNote: null, engineNote: null };
  const calls = [];
  const store = {
    server: { phase: stopped ? "stopped" : "running" }, serverBusy: false, download: null, pathsBusy: false, pathsRevision: 1,
    serverConfig: { model_path: "" },
    setPathsBusy: (value) => { store.pathsBusy = value; }, invalidatePathData: () => ++store.pathsRevision,
  };
  const context = vm.createContext({
    useAppStore: { getState: () => store },
    pathOperation: { current: false }, savingDefaults: false,
    get paths() { return view.paths; }, get confirmPaths() { return view.confirmPaths; }, get unusedEngine() { return view.unusedEngine; },
    invalidPaths: () => false,
    setPaths: (value) => { view.paths = typeof value === "function" ? value(view.paths) : value; },
    setSavedPaths: (value) => { view.savedPaths = value; },
    setConfirmPaths: (value) => { view.confirmPaths = value; },
    setPathsCommitted: () => {}, setEnv: () => {}, setSettings: () => {},
    setPathError: (value) => { view.pathError = value; }, setPathNote: (value) => { view.pathNote = value; },
    setEngineNote: (value) => { view.engineNote = value; },
    setUnusedEngine: (value) => { view.unusedEngine = value; },
    refreshPathData: async () => {},
    api: { updatePaths: async (paths, confirmMigration) => {
      calls.push({ paths, confirmMigration });
      return { status: result, paths };
    } },
  });
  vm.runInContext(`var handleSavePaths = ${compile(`(${initializer("handleSavePaths")})`)}`, context);
  const use = vm.runInContext(compile(`(${initializer("handleUseStoredEnginePath")})`), context);
  return { view, calls, use };
}

const f = fixture();
await f.use();
// The handlers run in another realm: compare plain copies.
const plain = (value) => JSON.parse(JSON.stringify(value));
assert.deepEqual(plain(f.calls), [{ paths: { ...f.view.savedPaths, llama_server_path: stored }, confirmMigration: false }]);
assert.equal(f.calls[0].paths.llama_server_path, stored, "Save paths gets the stored engine path");
assert.equal(f.view.paths.llama_server_path, stored, "the form's engine field holds the stored path");
assert.equal(f.view.unusedEngine, null, "the notice clears once paths.json uses it");
assert.match(f.view.engineNote, /Save paths set the engine path to/);

// A running server blocks the save: nothing is sent and the reason is shown.
const blocked = fixture({ stopped: false });
await blocked.use();
assert.deepEqual(blocked.calls, []);
assert.match(blocked.view.pathError, /Stop the managed server/);
assert.equal(blocked.view.engineNote, null);
assert.equal(blocked.view.unusedEngine, stored, "the notice stays until a save succeeds");

// A save that needs the copy confirmation first is not yet a saved path.
const confirm = fixture({ result: "confirm_migration" });
await confirm.use();
assert.equal(confirm.calls.length, 1);
assert.notEqual(confirm.view.confirmPaths, null);
assert.equal(confirm.view.engineNote, null);

// The wrapper sends the command the backend registers.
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
assert.deepEqual(ipc, [{ command: "get_unused_engine_path", args: undefined }]);
assert.match(read("../src-tauri/src/lib.rs"), /commands::settings::get_unused_engine_path,/);

console.log("engine path notice checks passed");
