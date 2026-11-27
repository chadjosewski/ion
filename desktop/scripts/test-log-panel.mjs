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

const { panelOpen, LogPanel } = await load("src/components/LogPanel.tsx");
const { LogWindow } = await load("src/pages/LogWindow.tsx");
const { classifyLine } = await load("src/lib/logClass.ts");
const { loadLogBacklog } = await load("src/lib/serverLog.ts");
const { useAppStore } = await load("src/store/appStore.ts");
const server = (phase) => ({ id: 2, phase, config: null, pid: null });
// the panel opens while a server starts or runs, keeps lines after a stop, and a user collapse wins
assert.equal(panelOpen(server("starting"), 0, null), true);
assert.equal(panelOpen(server("ready"), 0, null), true);
assert.equal(panelOpen(server("stopped"), 3, null), true);
assert.equal(panelOpen(server("stopped"), 0, null), false);
assert.equal(panelOpen(server("ready"), 3, false), false);
// the backlog loads into the store
useAppStore.getState().clearLogs();
const append = useAppStore.getState().appendLog;
await loadLogBacklog({ serverLog: async () => [{ id: null, stream: "stdout", message: "[herd] server ready" }, { id: null, stream: "stderr", message: "E failed" }] }, append, () => 7);
assert.equal(useAppStore.getState().logs.length, 2);
assert.equal(useAppStore.getState().logs[0].ts, 7);
// a cleared log empties the store, and App.tsx wires the event to it
useAppStore.getState().clearLogs();
assert.equal(useAppStore.getState().logs.length, 0);
assert.match(read("../src/App.tsx"), /onLogCleared\(\s*\(\)\s*=>\s*clearLogs\(\)/);
assert.match(read("../src/App.tsx"), /loadLogBacklog\(/);
assert.match(read("../src/components/LogPanel.tsx"), /api\.clearServerLog\(/, "Clear clears the backend buffer");
// markup
const panel = renderToStaticMarkup(createElement(LogPanel, { collapsed: false, onToggle() {}, onPopOut() {}, autostart: false }));
for (const text of [/Server log/, /Clear/, /Pop out/]) assert.match(panel, text);
assert.doesNotMatch(renderToStaticMarkup(createElement(LogWindow)), /Pop out/);
// classification stays content-based
assert.equal(classifyLine("[herd] server ready", "llamacpp"), "ok");
assert.equal(classifyLine("E failed to load model", "llamacpp"), "error");
assert.doesNotMatch(read("../src/App.tsx"), /\[herd\]/, "lifecycle lines come from the backend");
assert.match(read("../src/components/LogPanel.tsx"), /readAutostartLog/);
console.log("log panel: ok");
