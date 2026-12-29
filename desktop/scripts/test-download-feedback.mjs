import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import vm from "node:vm";
import ts from "typescript";
import { renderToStaticMarkup } from "react-dom/server";

// Execute production handlers, store updates, event listeners and JSX with
// deferred IPC. Fixtures never read credentials or download actual model files.
const require = createRequire(import.meta.url);
const read = (file) => readFileSync(new URL(file, import.meta.url), "utf8");
const compilerOptions = { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX };
const compile = (code) => ts.transpileModule(code, { compilerOptions }).outputText;
function loadModule(code, scope = {}, mocks = {}) {
  const module = { exports: {} };
  vm.runInNewContext(compile(code), { ...scope, module, exports: module.exports, require: (id) => mocks[id] ?? require(id) });
  return module.exports;
}
const panel = ts.createSourceFile("DownloadPanel.tsx", read("../src/components/DownloadPanel.tsx"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const format = ts.createSourceFile("format.ts", read("../src/lib/format.ts"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
const app = ts.createSourceFile("App.tsx", read("../src/App.tsx"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
function find(source, predicate) {
  const found = [];
  function visit(node) { if (predicate(node)) found.push(node); ts.forEachChild(node, visit); }
  visit(source);
  assert.equal(found.length, 1, "expected one production node");
  return found[0];
}
const initializer = (name) => find(panel, (node) => ts.isVariableDeclaration(node) && node.name.getText(panel) === name).initializer.getText(panel);
const handler = (name, context) => vm.runInContext(compile(`(${initializer(name)})`), context);
const downloadEffect = find(app, (node) => ts.isCallExpression(node) && node.expression.getText(app) === "useEffect" && node.arguments[0]?.getText(app).includes("events.onDownloadStarted"));
const confirmEffect = find(panel, (node) => ts.isCallExpression(node) && node.expression.getText(panel) === "useEffect" && node.arguments[0]?.getText(panel).includes("confirmationRevision.current += 1"));
const confirmDependencies = confirmEffect.arguments[1].elements.map((node) => node.getText(panel));
assert.ok(confirmDependencies.includes("pathsRevision") && confirmDependencies.includes("pathsBusy"));
const bytesFunction = find(format, (node) => ts.isFunctionDeclaration(node) && node.name?.text === "formatBytes").getText(format);
// The status holds its texts to their lines with FullText: the real one renders them here.
const { FullText } = loadModule(read("../src/components/ui/FullText.tsx"));
assert.doesNotMatch(read("../src/components/DownloadPanel.tsx"), /Server page/);

// Resolves once the App effect's first get_download_state read, and the events held for it, are done.
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
async function fixture({ llama = false } = {}) {
  const { useAppStore } = loadModule(read("../src/store/appStore.ts"), {}, {
    "../lib/servingDiagnostics": loadModule(read("../src/lib/servingDiagnostics.ts")),
  });
  const requests = [], cancels = [], cancelResults = [], listeners = {};
  const context = vm.createContext({
    useAppStore,
    nextDownloadRequest: 0,
    customRepo: "", selectedRepo: "owner/model", customQuant: "", selectedQuant: "",
    isLlama: llama, pendingAll: null, pendingPicture: null, cancelling: false, error: null,
    downloadRequest: { current: null }, confirmationRevision: { current: 0 },
    setDownload: useAppStore.getState().setDownload,
    // One Error class for the fixtures, the handlers and errorText, so `instanceof Error` holds.
    Error, ...(({ errorText, formatError }) => ({ errorText, formatError }))(loadModule(read("../src/lib/errorText.ts"), { Error })),
    adoptDownload: useAppStore.getState().adoptDownload,
    setDownloadError: (value) => { context.downloadError = value; },
    downloadError: null,
    clearTimeout: () => {},
    Date,
    setError: (value) => { context.error = value; },
    setPendingAll: (value) => { context.pendingAll = value; },
    setPendingPicture: (value) => { context.pendingPicture = value; },
    setCancelling: (value) => { context.cancelling = value; },
    setTimeout: (fn) => { queueMicrotask(fn); return 0; },
    api: {
      downloadModel: (...args) => new Promise((resolve, reject) => requests.push({ args, resolve, reject })),
      // No download runs in the backend unless a case says so.
      getDownloadState: async () => null,
      cancelDownload: async (id) => {
        cancels.push(id);
        const result = cancelResults.length ? cancelResults.shift() : true;
        if (result instanceof Error) throw result;
        return result;
      },
    },
    patchDownload: useAppStore.getState().patchDownload,
    events: new Proxy({}, { get: (_, name) => (fn) => { listeners[name] = fn; return Promise.resolve(() => {}); } }),
  });
  const cleanup = vm.runInContext(compile(`(${downloadEffect.arguments[0].getText(app)})`), context)();
  const start = handler("handleStartDownload", context);
  const cancel = handler("handleCancelDownload", context);
  const invalidateConfirmation = vm.runInContext(compile(`(${confirmEffect.arguments[0].getText(panel)})`), context);
  await settle();
  const state = () => useAppStore.getState().download;
  function render() {
    const download = state();
    return renderToStaticMarkup(loadModule(`${bytesFunction}\nmodule.exports = (${initializer("downloadFeedback")});`, {
      download, downloadPct: 0, FullText,
      cancelling: context.cancelling,
      handleCancelDownload: cancel, setDownload: context.setDownload,
    }));
  }
  return { context, useAppStore, requests, cancels, cancelResults, listeners, start, cancel, state, render, cleanup, invalidateConfirmation };
}
const finished = (already_present = false) => ({ status: "finished", local_path: "/models/owner__model", already_present });

for (const [present, llama] of [[false, true], [true, true], [true, false]]) {
  const f = await fixture({ llama });
  const work = f.start();
  assert.equal(f.state().status, "downloading");
  assert.equal(f.state().stage, "preparing");
  assert.match(f.render(), /Preparing download/);
  assert.match(f.render(), /Cancel download/);
  assert.equal(f.requests[0].args[3], f.state().request_id);
  await f.start();
  assert.equal(f.requests.length, 1, "duplicate clicks must not start another request");
  // Deliberately omit every native event: IPC must finish the state itself.
  f.requests[0].resolve(finished(present));
  await work;
  assert.equal(f.state().status, "finished");
  assert.equal(f.context.downloadRequest.current, null);
  assert.match(f.render(), present ? /Already downloaded and up to date\./ : /Download complete/);
  assert.match(f.render(), /Select the installed model/);
  assert.doesNotMatch(f.render(), /Cancel download/);
  f.cleanup();
}

{
  const f = await fixture();
  const work = f.start();
  f.requests[0].resolve({ ...finished(), note: "ion kept files it could not confirm as its own download: a.before-update (1 KB)." });
  await work;
  assert.match(f.render(), /ion kept files it could not confirm/);
  f.cleanup();
}

const failure = await fixture();
let work = failure.start();
failure.requests[0].reject(new Error("repository access denied"));
await work;
assert.equal(failure.state().status, "error");
assert.match(failure.render(), /Download stopped\..*repository access denied/);
assert.match(failure.render(), /Start download to retry/);
// The status stays shown with the form closed, so it names + Download, the control that opens it.
assert.match(failure.render(), /open \+ Download and use Start download to retry/);
const failedId = failure.state().request_id;
work = failure.start();
assert.notEqual(failure.state().request_id, failedId);
failure.requests[1].resolve(finished());
await work;
assert.equal(failure.state().status, "finished");

for (const llama of [false, true]) {
  const f = await fixture({ llama });
  const pending = f.start();
  f.cancelResults.push(false, true); // first click arrives before registration
  await f.cancel();
  assert.equal(f.cancels.length, 2);
  assert.ok(f.cancels.every((id) => id === f.state().request_id));
  f.requests[0].resolve({ status: "cancelled" });
  await pending;
  assert.equal(f.state().status, "cancelled");
  assert.match(f.render(), /What was downloaded is kept\./);
  assert.match(f.render(), /Open \+ Download and start the download again/);
}
const unregistered = await fixture();
work = unregistered.start();
unregistered.cancelResults.push(...Array(20).fill(false));
await unregistered.cancel();
assert.equal(unregistered.cancels.length, 20);
assert.equal(unregistered.context.cancelling, false);
assert.equal(unregistered.state().status, "downloading");
assert.match(unregistered.render(), /The download is still preparing\. Try Cancel download again/);
unregistered.requests[0].resolve({ status: "cancelled" });
await work;
assert.doesNotMatch(unregistered.render(), /Try Cancel download again/);

for (const outcome of [{ status: "cancelled" }, finished()]) {
  const f = await fixture();
  const pending = f.start();
  f.cancelResults.push(new Error("temporary IPC failure"));
  await f.cancel();
  assert.match(f.render(), /Could not cancel.*temporary IPC failure/);
  assert.equal(f.context.cancelling, false);
  await f.cancel();
  assert.equal(f.state().error, undefined, "retry clears the previous cancellation error");
  f.requests[0].resolve(outcome);
  await pending;
  assert.equal(f.state().error, undefined);
  assert.doesNotMatch(f.render(), /Could not cancel/);
}

for (const resolve of [true, false]) {
  const f = await fixture();
  const old = f.start();
  const oldId = f.state().request_id;
  f.useAppStore.getState().setDownload({ ...f.state(), request_id: "new-request" });
  if (resolve) f.requests[0].resolve(finished(true));
  else f.requests[0].reject(new Error("old error"));
  await old;
  for (const request_id of [oldId, null, undefined]) {
    for (const event of Object.values(f.listeners)) event({ request_id, repo_id: "old/repo", message: "old error", already_present: true });
  }
  assert.equal(f.state().request_id, "new-request");
  assert.equal(f.state().status, "downloading");
  assert.equal(f.state().repo_id, "owner/model");
  assert.equal(f.context.error, null);
}
for (const llama of [false, true]) {
  const f = await fixture({ llama });
  const pending = f.start();
  f.listeners.onDownloadStarted({ request_id: f.state().request_id, repo_id: "owner/model", total_files: 1, overall_bytes_total: 10 });
  assert.match(f.render(), /Downloading and checking model files…/);
  f.requests[0].resolve(finished());
  await pending;
}
const order = await fixture();
work = order.start();
const request_id = order.state().request_id;
order.listeners.onDownloadProgress({ request_id, current_file: "weights", file_index: 1, total_files: 1, bytes_done: 5, bytes_total: 10, overall_bytes_done: 5, overall_bytes_total: 10 });
order.listeners.onDownloadStarted({ request_id, repo_id: "owner/model", total_files: 1, overall_bytes_total: 10 });
assert.equal(order.state().overall_bytes_done, 5, "late started must not erase progress");
order.listeners.onDownloadFinished({ request_id, already_present: false });
for (const name of ["onDownloadStarted", "onDownloadProgress", "onDownloadError", "onDownloadCancelled"]) order.listeners[name]({ request_id, message: "late" });
assert.equal(order.state().status, "finished");
order.requests[0].resolve(finished());
await work;

const all = await fixture({ llama: true });
work = all.start();
assert.equal(all.requests[0].args[2], false);
const plan = { total_files: 3, total_bytes: 42, revision: "a".repeat(40), plan_id: "b".repeat(40) };
all.requests[0].resolve({ status: "confirm_all", ...plan });
await work;
assert.equal(all.state(), null);
assert.deepEqual({ ...all.context.pendingAll.plan }, plan);
work = all.start();
assert.equal(all.requests[1].args[2], true);
assert.deepEqual({ ...all.requests[1].args[4] }, plan);
all.requests[1].resolve(finished());
await work;
for (const change of ["selection", "path"]) {
  const f = await fixture({ llama: true });
  const pending = f.start();
  if (change === "path") f.useAppStore.setState({ pathsRevision: 2 });
  f.invalidateConfirmation();
  f.requests[0].resolve({ status: "confirm_all", ...plan });
  await pending;
  assert.equal(f.context.pendingAll, null);
  assert.equal(f.state(), null);
}

// Exercise the actual IPC wrapper so request IDs cross both command boundaries.
const invocations = [];
const { api } = loadModule(read("../src/api/tauri.ts"), {}, {
  "@tauri-apps/api/core": { invoke: (...args) => { invocations.push(args); return Promise.resolve(); } },
  "@tauri-apps/api/event": { listen: () => Promise.resolve(() => {}) },
});
await api.downloadModel("owner/model", null, false, "request-id");
await api.cancelDownload("request-id");
assert.equal(invocations[0][0], "download_model");
assert.equal(invocations[0][1].requestId, "request-id");
assert.equal(invocations[1][0], "cancel_download");
assert.equal(invocations[1][1].requestId, "request-id");
console.log("Download feedback passed: preparation, success/no-op, rejected IPC, retry, cancellation admission race, stale responses/events, missing terminal event, GGUF confirmation and visible recovery copy.");
