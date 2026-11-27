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
// live lines that arrive while the backlog loads are held, so each line shows once and in order
const { holdLiveLog } = await load("src/lib/serverLog.ts");
const ev = (message, id = null) => ({ id, stream: "stdout", message });
const backlogOf = (lines) => ({ serverLog: async () => lines });
let shown = [];
const record = (line) => shown.push(line);
const messages = () => shown.map((l) => l.message);
let clock = 100;
const tick = () => clock++;
let live = holdLiveLog(record, tick);
live.log(ev("b")); // reached the backend before its snapshot, so the backlog has it too
live.log(ev("c")); // after the snapshot
const loading = loadLogBacklog(backlogOf([ev("a"), ev("b")]), record, tick, live);
live.log(ev("d")); // while the backlog read is in flight
await loading;
assert.deepEqual(messages(), ["a", "b", "c", "d"], "the overlapping line shows once, after the older history");
live.log(ev("e"));
assert.deepEqual(messages(), ["a", "b", "c", "d", "e"], "once the backlog is in, live lines append as they arrive");
assert.deepEqual(shown.map((l) => l.ts), [100, 100, 101, 102, 103], "held lines keep their arrival time, and older lines are no later");
// held lines the backlog already ends with add nothing, also when more were held than the backlog keeps
shown = [];
live = holdLiveLog(record, tick);
for (const m of ["x", "y", "z"]) live.log(ev(m));
await loadLogBacklog(backlogOf([ev("w"), ev("x"), ev("y"), ev("z")]), record, tick, live);
assert.deepEqual(messages(), ["w", "x", "y", "z"]);
shown = [];
live = holdLiveLog(record, tick);
for (const m of ["p", "q", "r"]) live.log(ev(m));
await loadLogBacklog(backlogOf([ev("q"), ev("r")]), record, tick, live);
assert.deepEqual(messages(), ["p", "q", "r"], "a backlog past its capacity lies wholly in the held lines");
// lines match on server id and stream as well as text
shown = [];
live = holdLiveLog(record, tick);
live.log(ev("[herd] stopping server", 2));
live.log({ id: 2, stream: "stderr", message: "E boom" });
await loadLogBacklog(backlogOf([ev("[herd] stopping server", 1), ev("E boom", 2)]), record, tick, live);
assert.deepEqual(messages(), ["[herd] stopping server", "E boom", "[herd] stopping server", "E boom"]);
assert.deepEqual(shown.map((l) => l.server_id), [1, 2, 2, 2]);
// a clear while the backlog loads drops the held lines and that backlog: the lines after it are the log
shown = [];
live = holdLiveLog(record, tick);
live.log(ev("old"));
live.cleared();
live.log(ev("new"));
await loadLogBacklog(backlogOf([ev("older"), ev("old")]), record, tick, live);
assert.deepEqual(messages(), ["new"]);
live.cleared();
live.log(ev("next"));
assert.deepEqual(messages(), ["new", "next"], "a clear after the backlog is the store's alone");
// a failed backlog read still lets the held lines through, and later lines append directly
shown = [];
live = holdLiveLog(record, tick);
live.log(ev("held"));
await assert.rejects(loadLogBacklog({ serverLog: async () => { throw new Error("no backlog"); } }, record, tick, live));
live.log(ev("after"));
assert.deepEqual(messages(), ["held", "after"]);
// a release without a backlog lets the held lines through once
shown = [];
live = holdLiveLog(record, tick);
live.log(ev("only"));
live.release([]);
live.release([ev("ignored")]);
assert.deepEqual(messages(), ["only"]);
// both windows route live lines through the hold and release it whatever the backlog read does
for (const file of ["../src/App.tsx", "../src/pages/LogWindow.tsx"]) {
  const source = read(file);
  assert.doesNotMatch(source, /onLog\(\s*\(evt\)\s*=>\s*appendLog/, `${file}: live lines wait for the backlog`);
  assert.match(source, /onLog\(\s*\(evt\)\s*=>\s*live\.log\(evt\)\)/, file);
  assert.match(source, /onLogCleared\(\s*\(\)\s*=>\s*live\.cleared\(\)\)/, file);
  assert.match(source, /loadLogBacklog\(api,[^)]*,\s*live\)/, file);
  assert.match(source, /\.finally\(\(\)\s*=>\s*live\.release\(\[\]\)\)/, file);
}
console.log("log panel: ok");
