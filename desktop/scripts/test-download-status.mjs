import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const read = (f) => readFileSync(new URL(f, import.meta.url), "utf8");
async function load(entry) {
  const result = await build({
    absWorkingDir: root, entryPoints: [entry], bundle: true, write: false,
    platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
    plugins: [{
      name: "stub-tauri-ipc",
      setup(builder) {
        builder.onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "fixture" }));
        builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
          contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {}; export const open = async () => {};",
        }));
      },
    }],
  });
  const module = { exports: {} };
  const run = vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: entry });
  globalThis.fixtureInvoke ??= async () => null;
  run(module, module.exports, require);
  return module.exports;
}

// The download status, the form and the model list share one store, so they come from one bundle,
// built from an entry written here; otherwise as `load`.
async function loadTogether(source) {
  const result = await build({
    absWorkingDir: root, stdin: { contents: source, resolveDir: root, loader: "ts" }, bundle: true, write: false,
    platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
    plugins: [{
      name: "stub-tauri-ipc",
      setup(builder) {
        builder.onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "fixture" }));
        builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
          contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {}; export const open = async () => {};",
        }));
      },
    }],
  });
  const module = { exports: {} };
  vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: "download-status-entry.ts" })(module, module.exports, require);
  return module.exports;
}

// Every IPC call is recorded; Cancel download is acknowledged at once.
const calls = [];
globalThis.fixtureInvoke = async (command, args) => {
  calls.push({ command, args });
  return command === "cancel_download" ? true : null;
};

const { ModelList, DownloadPanel, DownloadStatus, useAppStore } = await loadTogether([
  'export { ModelList } from "./src/components/home/ModelList.tsx";',
  'export { DownloadPanel, DownloadStatus } from "./src/components/DownloadPanel.tsx";',
  'export { useAppStore } from "./src/store/appStore.ts";',
].join("\n"));

const gib = 1024 ** 3;
const transferring = {
  request_id: "request-1", repo_id: "example/model", current_file: "model-00001.gguf",
  file_index: 1, total_files: 2, bytes_done: 5 * gib, bytes_total: 10 * gib,
  overall_bytes_done: 5 * gib, overall_bytes_total: 10 * gib, status: "downloading", stage: "transferring",
};
// Server rendering reads a store's initial state and the handlers read its current state;
// before any update they are the same object.
Object.assign(useAppStore.getInitialState(), { download: transferring, hfAuthed: false });
assert.equal(useAppStore.getState().download, transferring);

// Home's model list with its download form closed still shows the download's progress and Cancel download.
const queue = { subscribe: () => () => {}, revision: () => "", pending: () => false, recheck() {}, answer: () => null };
const page = renderToStaticMarkup(createElement(ModelList, { rows: [], queue, checksLaunches: false, selected: null, badges: {},
  topView: null, runningRowId: null, switching: false, incomplete: [], totalBytes: 0, onSelect() {}, onEdit() {}, onChanged() {} }));
assert.doesNotMatch(page, /Download a new model/, "the download form is closed");
assert.match(page, />\+ Download</, "the list offers to open the form");
assert.match(page, /Downloading model files…/);
assert.match(page, /File 1 of 2/);
assert.match(page, /5\.0 GB \/ 10\.0 GB \(50%\)/);
assert.match(page, /Cancel download/);
assert.doesNotMatch(page, /Public models can be downloaded without a token/, "the token notice is part of the form");

// The form itself no longer shows the download's feedback, and carries the token notice.
const form = renderToStaticMarkup(createElement(DownloadPanel, { onClose() {} }));
assert.match(form, /Download a new model/);
assert.match(form, /Public models can be downloaded without a token/);
assert.doesNotMatch(form, /Cancel download|Downloading model files|File 1 of 2/);
Object.assign(useAppStore.getInitialState(), { hfAuthed: true });
assert.doesNotMatch(renderToStaticMarkup(createElement(DownloadPanel, { onClose() {} })), /without a token/,
  "a saved token hides the notice");

// Cancel download, pressed on the status alone, asks Herd once to cancel this request.
let tree = null;
function Probe() {
  tree = DownloadStatus();
  return tree;
}
renderToStaticMarkup(createElement(Probe));
const buttons = (element, found = []) => {
  if (Array.isArray(element)) { for (const child of element) buttons(child, found); return found; }
  if (!element || typeof element !== "object") return found;
  if (element.type === "button") found.push({ text: [element.props.children].flat().join(""), props: element.props });
  buttons(element.props?.children, found);
  return found;
};
const cancel = buttons(tree).find((b) => b.text === "Cancel download");
assert.ok(cancel, "Cancel download is offered");
assert.equal(cancel.props.disabled, false);
calls.length = 0;
await cancel.props.onClick();
assert.deepEqual(calls, [{ command: "cancel_download", args: { requestId: "request-1" } }]);

// Without a download there is nothing to show.
useAppStore.setState({ download: null });
Object.assign(useAppStore.getInitialState(), { download: null });
assert.equal(renderToStaticMarkup(createElement(DownloadStatus)), "");

assert.match(read("../src/components/home/ModelList.tsx"), /\r?\n\s*<DownloadStatus \/>\r?\n/, "the list renders the status outside the form's condition");
console.log("download status: ok");
