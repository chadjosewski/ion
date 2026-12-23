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
async function bundle(entry) {
  const result = await build({
    absWorkingDir: fileURLToPath(new URL("../", import.meta.url)), entryPoints: [entry], bundle: true, write: false,
    platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
  });
  const module = { exports: {} };
  vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: entry })(module, module.exports, require);
  return module.exports;
}

// The notice renders only for a stored path that is not the one in effect.
// Bundled, so its own imports (FullText) resolve.
const { UnusedEnginePathNotice } = await bundle("src/components/UnusedEnginePathNotice.tsx");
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
assert.match(asking, /bg-rose-500 hover:bg-rose-400[^"]*">Confirm forget/, "Confirm forget is the rose destructive action");
// A refusal or failure of any length is held to two lines, its whole text on focus (FullText), so Paths
// is as high for a long message as for a short one.
const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const clamped = (markup, text) => new RegExp(`role="alert"[^>]*><span [^>]*data-full-text="true" title="${escapeRegExp(text)}"[^>]*class="line-clamp-2 [^"]*">${escapeRegExp(text)}</span>`).test(markup);
const refusedMarkup = render({ stored, inEffect: other, forgetError: "The paths file now sets this engine path. Nothing was changed." });
assert.ok(clamped(refusedMarkup, "The paths file now sets this engine path. Nothing was changed."), refusedMarkup);
// A refusal stays visible after the notice goes, with no action left, held to two lines the same way.
for (const inEffect of [stored, other]) {
  const gone = render({ stored: inEffect === stored ? stored : null, inEffect, forgetError: "Refused. Nothing was changed." });
  assert.match(gone, /^<div class="text-\[11px\] text-rose-400 short:col-span-2" role="alert"><span [^>]*>Refused\. Nothing was changed\.<\/span><\/div>$/);
  assert.ok(clamped(gone, "Refused. Nothing was changed."), gone);
  assert.doesNotMatch(gone, /<button/);
}
// Once used or forgotten, the notice gives way to the cyan note that says what happened.
const used = render({ stored: null, inEffect: stored, note: `Save paths set the engine path to ${stored}.` });
assert.match(used, /text-cyan-300/);
assert.match(used, /Save paths set the engine path/);
assert.doesNotMatch(used, /Use this path/);

// Each button calls its own callback: Forget stored path only asks, and only Confirm forget forgets.
function buttons(element) {
  const found = new Map();
  const visit = (node) => {
    if (Array.isArray(node)) return node.forEach(visit);
    if (!node || typeof node !== "object") return;
    if (node.type === "button") {
      const label = [].concat(node.props.children).filter((child) => typeof child === "string").join("");
      assert.ok(!found.has(label), `one ${label} button`);
      found.set(label, node.props.onClick);
    }
    visit(node.props?.children);
  };
  visit(element);
  return found;
}
const callbacks = { onUse: () => "use", onForget: () => "forget", onConfirmForget: () => "confirm", onCancelForget: () => "cancel" };
const offered = buttons(UnusedEnginePathNotice({ ...noticeProps, ...callbacks, stored, inEffect: other }));
assert.deepEqual([...offered.keys()], ["Use this path", "Forget stored path"]);
assert.equal(offered.get("Use this path"), callbacks.onUse);
assert.equal(offered.get("Forget stored path"), callbacks.onForget);
for (const onClick of offered.values()) {
  assert.notEqual(onClick, callbacks.onConfirmForget, "no button forgets before the confirmation");
  assert.notEqual(onClick, callbacks.onCancelForget);
}
const confirming = buttons(UnusedEnginePathNotice({ ...noticeProps, ...callbacks, stored, inEffect: other, confirmingForget: true }));
assert.deepEqual([...confirming.keys()], ["Confirm forget", "Cancel"]);
assert.equal(confirming.get("Confirm forget"), callbacks.onConfirmForget);
assert.equal(confirming.get("Cancel"), callbacks.onCancelForget);
for (const onClick of confirming.values()) {
  assert.notEqual(onClick, callbacks.onUse);
  assert.notEqual(onClick, callbacks.onForget);
}

// Refusals are shown without the IonError prefix.
const { ionErrorDetail } = loadModule(read("../src/lib/errorText.ts"), { Error });
for (const prefix of ["system detection failed: ", "server request failed: ", "io error: ", "tauri error: "]) {
  assert.equal(ionErrorDetail(`${prefix}No. Nothing was changed.`, "fallback"), "No. Nothing was changed.");
}
assert.equal(ionErrorDetail("No prefix.", "fallback"), "No prefix.");
assert.equal(ionErrorDetail("", "fallback"), "fallback");
assert.equal(ionErrorDetail(undefined, "fallback"), "fallback");
assert.equal(ionErrorDetail(new Error("io error: disk full"), "fallback"), "disk full");
const policyNotice = read("../src/components/PolicyStopNotice.tsx");
assert.match(policyNotice, /import \{ ionErrorDetail \} from "\.\.\/lib\/errorText";/);
assert.doesNotMatch(policyNotice, /ION_ERROR_PREFIXES =/, "the prefixes have one home");

// Settings: the production handlers run against stubbed state and IPC. Settings holds them; its Paths
// section shows the notice and Save paths, under the same names.
const settingsSource = read("../src/pages/Settings.tsx");
const pathsSource = read("../src/pages/settings/Paths.tsx");
assert.doesNotMatch(settingsSource, /window\.confirm/);
assert.doesNotMatch(pathsSource, /window\.confirm/);
const page = ts.createSourceFile("Settings.tsx", settingsSource, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const section = ts.createSourceFile("Paths.tsx", pathsSource, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
function findAll(predicate, file = page) {
  const found = [];
  function visit(node) { if (predicate(node)) found.push(node); ts.forEachChild(node, visit); }
  visit(file);
  return found;
}
function find(predicate, file = page) {
  const found = findAll(predicate, file);
  assert.equal(found.length, 1, "expected one production node");
  return found[0];
}
const initializer = (name) => find((node) => ts.isVariableDeclaration(node) && node.name.getText(page) === name).initializer.getText(page);
const notice = find((node) => ts.isJsxSelfClosingElement(node) && node.tagName.getText(section) === "UnusedEnginePathNotice", section);
const attribute = (name) => notice.attributes.properties.find((p) => p.name?.getText(section) === name)?.initializer?.getText(section);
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
const savePathsButton = find((node) => ts.isJsxOpeningElement(node) && node.tagName.getText(section) === "button"
  && node.attributes.properties.some((p) => p.initializer?.getText(section) === "{() => void handleSavePaths()}"), section);
const saveGates = savePathsButton.attributes.properties.find((p) => p.name?.getText(section) === "disabled").initializer.getText(section)
  .replace(/^\{|\}$/g, "").split(" || ").filter((gate) => gate !== "!pathsChanged");
for (const gate of saveGates) assert.ok(attribute("disabled").includes(gate), `the notice is disabled when ${gate}`);
// Only the llama.cpp engine has an engine path to show.
const gate = notice.parent;
assert.ok(ts.isBinaryExpression(gate) && gate.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken
  && gate.left.getText(section) === "isLlama", "the notice is gated by isLlama");
// Settings hands the section its own handlers and the gates under their names.
const pathsElement = find((node) => ts.isJsxSelfClosingElement(node) && node.tagName.getText(page) === "Paths");
const passed = (name) => pathsElement.attributes.properties.find((p) => p.name?.getText(page) === name)?.initializer?.getText(page);
for (const gate of ["pathsInvalid", "pathsBusy", "savingDefaults", "busy", "forgetting", "pathBlockReason", "engine", "unusedEngine", "engineNote",
  "confirmForget", "forgetError", "savedPaths", "isLlama", "pathsChanged"]) {
  assert.equal(passed(gate), `{${gate}}`, `Settings passes ${gate}`);
}
for (const handler of ["handleUseStoredEnginePath", "handleConfirmForget"]) assert.equal(passed(handler), `{() => void ${handler}()}`);
for (const handler of ["handleForgetStoredEnginePath", "handleCancelForget"]) assert.equal(passed(handler), `{${handler}}`);
assert.equal(passed("handleSavePaths"), "{() => handleSavePaths()}");

function fixture({ stopped = true, result = "saved", invalid = false, forget = async () => {}, now = async () => stored } = {}) {
  const saved = { models_dir: "/m", venv_path: null, llama_server_path: other, presets_path: "/p.json", settings_path: "/s.json" };
  // The draft has an unsaved Models folder edit: Use this path saves the whole form.
  const view = { paths: { ...saved, models_dir: "/draft-models" }, savedPaths: saved, confirmPaths: null, unusedEngine: stored,
    pathError: null, pathNote: null, engineNote: null, confirmForget: false, forgetting: false, forgetError: null };
  const calls = [];
  const forgets = [];
  const asked = [];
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
    ionErrorDetail,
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
      getUnusedEnginePath: async () => { asked.push(true); return now(); },
    },
  });
  vm.runInContext(`var handleSavePaths = ${compile(`(${initializer("handleSavePaths")})`)}`, context);
  const handler = (name) => vm.runInContext(compile(`(${initializer(name)})`), context);
  const renderView = () => render({ stored: view.unusedEngine, inEffect: view.savedPaths.llama_server_path, note: view.engineNote,
    confirmingForget: view.confirmForget, forgetting: view.forgetting, forgetError: view.forgetError });
  return { view, calls, forgets, asked, renderView, use: handler("handleUseStoredEnginePath"), ask: handler("handleForgetStoredEnginePath"),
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
assert.deepEqual(forgot.asked, [], "a forget that succeeded needs no new answer");
assert.equal(forgot.view.unusedEngine, null);
assert.equal(forgot.view.confirmForget, false);
assert.equal(forgot.view.forgetError, null);
assert.match(forgot.view.engineNote, /was forgotten/);
const afterForget = forgot.renderView();
assert.doesNotMatch(afterForget, /Use this path|Forget stored path/, "the notice is gone");
assert.match(afterForget, /text-cyan-300[^>]*>The stored engine path .* was forgotten/);

// A refusal shows why, without the IonError prefix, and asks again what the file holds:
// the same path keeps the notice.
const why = "The settings file now holds another engine path; the notice now names it. Nothing was changed.";
const refused = fixture({ forget: async () => { throw `system detection failed: ${why}`; } });
refused.ask();
await refused.confirm();
assert.deepEqual(refused.forgets, [stored]);
assert.equal(refused.view.forgetError, why);
assert.equal(refused.asked.length, 1, "the refusal asks for the current answer");
assert.equal(refused.view.unusedEngine, stored);
assert.equal(refused.view.engineNote, null);
assert.equal(refused.view.forgetting, false);
const refusedView = refused.renderView();
assert.match(refusedView, /Forget stored path/);
assert.ok(refusedView.includes(why), refusedView);
assert.doesNotMatch(refusedView, /system detection failed/);
// Another stored path now: the notice names it, the refusal stays.
const third = String.raw`D:\g\llama-server.exe`;
const moved = fixture({ forget: async () => { throw `system detection failed: ${why}`; }, now: async () => third });
moved.ask();
await moved.confirm();
assert.equal(moved.view.unusedEngine, third);
const movedView = moved.renderView();
assert.ok(movedView.includes(third) && movedView.includes(why), movedView);
// Nothing left to forget: the notice goes and the refusal stays visible.
const inUse = "The paths file now sets this engine path, so it is in use. Nothing was changed.";
const vanished = fixture({ forget: async () => { throw `system detection failed: ${inUse}`; }, now: async () => null });
vanished.ask();
await vanished.confirm();
assert.equal(vanished.view.unusedEngine, null);
assert.equal(vanished.view.forgetError, inUse);
const vanishedView = vanished.renderView();
assert.doesNotMatch(vanishedView, /Use this path|Forget stored path|Confirm forget/);
assert.match(vanishedView, /role="alert"><span [^>]*>The paths file now sets this engine path, so it is in use\. Nothing was changed\.<\/span>/);
// A failed new answer keeps the notice as it was.
const unanswered = fixture({ forget: async () => { throw "refused"; }, now: async () => { throw "unreadable"; } });
unanswered.ask();
await unanswered.confirm();
assert.equal(unanswered.view.unusedEngine, stored);
assert.equal(unanswered.view.forgetError, "refused");
assert.equal(unanswered.view.forgetting, false);

// The Settings effect asks for the unused engine path and keeps the answer; a failure hides the notice.
const effect = find((node) => ts.isCallExpression(node) && node.expression.getText(page) === "useEffect"
  && node.arguments[0].getText(page).includes("getUnusedEnginePath"));
assert.equal(effect.arguments[1].getText(page), "[pathsBusy]");
async function runEffect(answer) {
  // A Forget confirmation and a refusal left open from before.
  const state = { unusedEngine: "before", asked: 0, confirmForget: true, forgetError: "earlier refusal" };
  const store = { pathsRevision: 1 };
  const resolved = (value) => async () => value;
  const context = vm.createContext({
    pathsBusy: false, useAppStore: { getState: () => store }, base: { current: null },
    setSettings: () => {}, setError: () => {}, setEnv: () => {}, setPathError: () => {}, setRefreshFailed: () => {},
    setAgent: () => {}, setPaths: () => {}, setSavedPaths: () => {}, setLoggingStatus: () => {},
    setUnusedEngine: (value) => { state.unusedEngine = value; },
    setConfirmForget: (value) => { state.confirmForget = value; },
    setForgetError: (value) => { state.forgetError = value; },
    api: {
      getSettings: resolved({}), getEnvironmentInfo: resolved({ log_dir: "/fixture/logs", file_log: true }),
      getAutostartStatus: resolved({}), getPaths: resolved({}),
      getUnusedEnginePath: async () => { state.asked += 1; return answer(); },
    },
  });
  vm.runInContext(compile(`(${effect.arguments[0].getText(page)})`), context)();
  await new Promise((resolve) => setTimeout(resolve, 0));
  return state;
}
// Each answer also closes the confirmation and clears the refusal, so a returning notice never opens asking.
const reset = { confirmForget: false, forgetError: null };
assert.deepEqual(await runEffect(() => stored), { unusedEngine: stored, asked: 1, ...reset });
assert.deepEqual(await runEffect(() => null), { unusedEngine: null, asked: 1, ...reset });
assert.deepEqual(await runEffect(() => { throw "no settings"; }), { unusedEngine: null, asked: 1, ...reset });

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
assert.match(lib, /ipc::settings::get_unused_engine_path,/);
assert.match(lib, /ipc::settings::forget_unused_engine_path,/);

console.log("engine path notice checks passed");
