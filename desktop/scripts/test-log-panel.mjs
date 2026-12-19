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
          contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {};",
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
assert.equal(panelOpen(server("stopped"), 0, null, true), true, "open while the sign-in or auto-start server runs");
assert.equal(panelOpen(server("stopped"), 0, false, true), false, "the user's own toggle still wins");
const homeSource = read("../src/pages/Home.tsx");
assert.match(homeSource, /if \(server\.id !== prev\.id && server\.phase !== "stopped"\) setUserOpen\(null\);/,
  "a new server under way gives the panel back its own opening, after the user collapsed it");
assert.match(homeSource, /panelOpen\(server, logs\.length, userOpen, autostart\)/);
// the backlog loads into the store
useAppStore.getState().clearLogs();
const append = useAppStore.getState().appendLog;
await loadLogBacklog({ serverLog: async () => [{ id: null, stream: "stdout", message: "[ion] server ready", seq: 1 }, { id: null, stream: "stderr", message: "E failed", seq: 2 }] }, append, () => 7);
assert.equal(useAppStore.getState().logs.length, 2);
assert.equal(useAppStore.getState().logs[0].ts, 7);
// a cleared log empties the store, and App.tsx wires the event to it
useAppStore.getState().clearLogs();
assert.equal(useAppStore.getState().logs.length, 0);
assert.match(read("../src/App.tsx"), /loadLogBacklog\(/);
assert.match(read("../src/components/LogPanel.tsx"), /api\.clearServerLog\(/, "Clear clears the backend buffer");
// markup
const panel = renderToStaticMarkup(createElement(LogPanel, { collapsed: false, onToggle() {}, onPopOut() {}, autostart: false }));
for (const text of [/Server log/, /Clear/, /Pop out/]) assert.match(panel, text);
assert.doesNotMatch(renderToStaticMarkup(createElement(LogWindow)), /Pop out/);
for (const markup of [panel, renderToStaticMarkup(createElement(LogWindow))]) assert.match(markup, /class="[^"]*overflow-y-scroll scroll-shown/, "the log's scroll bar always shows, popped out too");
// classification stays content-based
assert.equal(classifyLine("[ion] server ready", "llamacpp"), "ok");
assert.equal(classifyLine("E failed to load model", "llamacpp"), "error");
assert.doesNotMatch(read("../src/App.tsx"), /\[ion\]/, "lifecycle lines come from the backend");
assert.match(read("../src/components/LogPanel.tsx"), /readAutostartLog/);
// live lines that arrive while the backlog loads are held, then merged with it by number
const { holdLiveLog } = await load("src/lib/serverLog.ts");
const ev = (seq, message, id = null) => ({ id, stream: "stdout", message, seq });
const backlogOf = (lines) => ({ serverLog: async () => lines });
const store = () => useAppStore.getState();
const storeAppend = (line) => store().appendLog(line);
const shownMessages = () => store().logs.map((l) => l.message);
let clock = 100;
const tick = () => clock++;
// held [h1, h2], backlog [a, h1, h2, L], then L live: L was recorded before the snapshot and sent after it
store().clearLogs();
let live = holdLiveLog(storeAppend, tick);
live.log(ev(2, "h1"));
live.log(ev(3, "h2"));
await loadLogBacklog(backlogOf([ev(1, "a"), ev(2, "h1"), ev(3, "h2"), ev(4, "L")]), storeAppend, tick, live);
live.log(ev(4, "L"));
assert.deepEqual(shownMessages(), ["a", "h1", "h2", "L"], "each line shows once, in number order");
assert.deepEqual(store().logs.map((l) => l.seq), [1, 2, 3, 4]);
assert.deepEqual(store().logs.map((l) => l.ts), [100, 100, 101, 101], "held lines keep their arrival time and no time runs backwards");
live.log(ev(5, "next"));
assert.deepEqual(shownMessages(), ["a", "h1", "h2", "L", "next"], "once the backlog is in, live lines append as they arrive");
// lines held out of order are placed by number, and so are live lines that arrive out of order
store().clearLogs();
clock = 200;
live = holdLiveLog(storeAppend, tick);
live.log(ev(15, "o"));
live.log(ev(13, "m"));
const loading = loadLogBacklog(backlogOf([ev(11, "k"), ev(12, "l"), ev(13, "m")]), storeAppend, tick, live);
live.log(ev(16, "p")); // while the backlog read is in flight
await loading;
assert.deepEqual(shownMessages(), ["k", "l", "m", "o", "p"]);
const times = store().logs.map((l) => l.ts);
assert.ok(times.every((t, i) => i === 0 || times[i - 1] <= t), `times never run backwards: ${times}`);
live.log(ev(14, "n")); // recorded before o, sent after it
live.log(ev(18, "r"));
live.log(ev(17, "q"));
live.log(ev(16, "p")); // a line shown already
assert.deepEqual(shownMessages(), ["k", "l", "m", "n", "o", "p", "q", "r"], "a late line is placed by its number, a repeat is dropped");
const placedTimes = store().logs.map((l) => l.ts);
assert.ok(placedTimes.every((t, i) => i === 0 || placedTimes[i - 1] <= t), `a placed line takes no later time than the lines after it: ${placedTimes}`);
// the same text twice is two lines, because each has its own number
store().clearLogs();
live = holdLiveLog(storeAppend, tick);
live.log(ev(21, "same"));
await loadLogBacklog(backlogOf([ev(20, "same"), ev(21, "same")]), storeAppend, tick, live);
live.log(ev(22, "same"));
assert.deepEqual(store().logs.map((l) => l.seq), [20, 21, 22]);
// Clear: during the hold it drops the held lines and the backlog lines it covers, after it the shown ones
store().clearLogs();
live = holdLiveLog(storeAppend, tick);
live.log(ev(30, "old"));
live.cleared(31);
live.log(ev(32, "new"));
await loadLogBacklog(backlogOf([ev(29, "older"), ev(30, "old")]), storeAppend, tick, live);
assert.deepEqual(shownMessages(), ["new"]);
store().clearLogs(32);
live.cleared(32);
live.log(ev(33, "after clear"));
live.log(ev(33, "after clear"));
assert.deepEqual(shownMessages(), ["after clear"], "a clear resets the shown lines, and numbers still dedupe after it");
// a line recorded before a clear but delivered after it stays cleared
live.log(ev(32, "late"));
assert.deepEqual(shownMessages(), ["after clear"], "recorded before the clear: never shown again");
// a line recorded after a clear whose event arrives first survives the clear
live.log(ev(35, "recorded after the clear"));
store().clearLogs(34);
live.cleared(34);
assert.deepEqual(shownMessages(), ["recorded after the clear"]);
// during the hold, a backlog read after the clear keeps its newer lines
store().clearLogs();
live = holdLiveLog(storeAppend, tick);
live.log(ev(50, "before"));
live.log(ev(52, "held after"));
live.cleared(51);
await loadLogBacklog(backlogOf([ev(52, "held after"), ev(53, "read after")]), storeAppend, tick, live);
assert.deepEqual(shownMessages(), ["held after", "read after"], "both windows keep the same lines whatever the order");
// a failed backlog read still lets the held lines through, and later lines append directly
store().clearLogs();
live = holdLiveLog(storeAppend, tick);
live.log(ev(41, "held"));
await assert.rejects(loadLogBacklog({ serverLog: async () => { throw new Error("no backlog"); } }, storeAppend, tick, live));
live.log(ev(42, "after"));
assert.deepEqual(shownMessages(), ["held", "after"]);
// a release without a backlog lets the held lines through once
store().clearLogs();
live = holdLiveLog(storeAppend, tick);
live.log(ev(51, "only"));
live.release([]);
live.release([ev(50, "ignored")]);
assert.deepEqual(shownMessages(), ["only"]);
// the store keeps 500 lines: a late line older than all of them is dropped, one inside them is placed
store().clearLogs();
for (let n = 1001; n <= 1501; n += 1) if (n !== 1250) storeAppend({ ts: n, stream: "stdout", message: String(n), seq: n });
assert.equal(store().logs.length, 500);
storeAppend({ ts: 1, stream: "stdout", message: "too old", seq: 1000 });
assert.equal(store().logs[0].message, "1001", "older than every kept line");
storeAppend({ ts: 1, stream: "stdout", message: "1250", seq: 1250 });
assert.equal(store().logs.length, 500);
assert.equal(store().logs[0].message, "1002", "the oldest line makes room");
assert.equal(store().logs.findIndex((l) => l.seq === 1250), 248, "placed between 1249 and 1251");
store().clearLogs();
// both windows route live lines through the hold and release it whatever the backlog read does
for (const file of ["../src/App.tsx", "../src/pages/LogWindow.tsx"]) {
  const source = read(file);
  assert.doesNotMatch(source, /onLog\(\s*\(evt\)\s*=>\s*appendLog/, `${file}: live lines wait for the backlog`);
  assert.match(source, /onLog\(\(evt\) => \{ if \(!disposed\) live\.log\(evt\); \}\)/, file);
  assert.match(source, /onLogCleared\(\(through\) => \{\s*if \(disposed\) return;\s*clearLogs\(through\);\s*live\.cleared\(through\);/, file);
  assert.match(source, /loadLogBacklog\(api,[^)]*,\s*live\)/, file);
  assert.match(source, /\.finally\(\(\)\s*=>\s*live\.release\(\[\]\)\)/, file);
}
console.log("log panel: ok");
