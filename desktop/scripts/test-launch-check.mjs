import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const calls = [];
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
async function load(entry) {
  const result = await build({
    absWorkingDir: root, entryPoints: [entry], bundle: true, write: false,
    platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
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
  const module = { exports: {} };
  // Run in this realm, not a new context, so deepStrictEqual sees the same prototypes.
  const run = vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: entry });
  globalThis.fixtureInvoke = async (command, args) => { calls.push({ command, args }); return admit; };
  run(module, module.exports, require);
  return module.exports;
}

import { readFileSync } from "node:fs";
const read = (f) => readFileSync(new URL(f, import.meta.url), "utf8");

const { createLaunchChecker, checkKey, CHECK_DELAY_MS } = await load("src/lib/launchCheck.ts");
function fakeTimers() { let queue = []; const delays = []; return { delays, set(run, ms) { delays.push(ms); const h = {}; queue.push([h, run]); return h; },
  clear(h) { queue = queue.filter(([x]) => x !== h); }, flush() { const due = queue; queue = []; for (const [, run] of due) run(); } }; }
const settle = () => new Promise((resolve) => setImmediate(resolve));
const refusal = (headline) => ({ outcome: "refuse", transient: false, blocks_save: false, headline, findings: [], actions: [], working: [] });
{
  const timers = fakeTimers(); const runs = []; const results = [];
  const checker = createLaunchChecker((key, d) => results.push([key, d?.headline ?? null]), 400, timers);
  for (const n of [1, 2, 3]) checker.request(`k${n}`, async () => { runs.push(n); return refusal(`r${n}`); });
  timers.flush(); await settle();
  assert.deepEqual(runs, [3], "rapid edits run one check, for the latest config");
  let release; checker.request("k4", () => new Promise((r) => { release = () => r(refusal("r4")); })); timers.flush();
  checker.request("k5", async () => { runs.push(5); return refusal("r5"); }); timers.flush(); await settle();
  assert.deepEqual(runs, [3], "one check in flight at a time");
  release(); await settle(); await settle();
  assert.deepEqual(results.map(([k]) => k), ["k3", "k4", "k5"]);
  checker.request("k6", async () => refusal("r6")); checker.cancel(); timers.flush(); await settle();
  assert.equal(results.length, 3, "cancel drops pending work");
  checker.request("k7", async () => { throw new Error("check failed"); }); timers.flush(); await settle();
  assert.deepEqual(results.at(-1), ["k7", null], "a failed check reports no decision");
  let finishCancelled;
  checker.request("cancelled", () => new Promise((resolve) => { finishCancelled = resolve; }));
  timers.flush(); checker.cancel();
  finishCancelled(refusal("must not appear")); await settle();
  assert.deepEqual(results.at(-1), ["k7", null], "cancel ignores a response already in flight");
}
{ // The app's checker, built without a delay, waits 400 ms after each edit.
  const timers = fakeTimers();
  const checker = createLaunchChecker(() => {}, undefined, timers);
  for (const n of [1, 2]) checker.request(`k${n}`, async () => refusal(`r${n}`));
  assert.equal(CHECK_DELAY_MS, 400);
  assert.deepEqual(timers.delays, [400, 400], "each request waits CHECK_DELAY_MS");
}
assert.notEqual(checkKey({ model_path: "/m", host: "h", port: 1 }, "0:0"), checkKey({ model_path: "/m", host: "h", port: 1 }, "0:0", true));
const { IntField, PORT } = await load("src/components/IntField.tsx");
assert.match(renderToStaticMarkup(createElement(IntField, { name: "port", bounds: PORT, value: 8080, onChange() {}, onValidity() {}, mark: "Example finding." })),
  /aria-invalid="true"[\s\S]*Example finding\./);
assert.match(read("../src/pages/Server.tsx"), /createPreset\([\s\S]*?isRefused\(outcome\)/, "a refused save is shown, not treated as saved");
const pinned = { model_path: "/m.gguf", host: "127.0.0.1", port: 8080 };
assert.notEqual(checkKey(pinned, "0:0"), checkKey(pinned, "0:1"), "a Settings save changes the check key");
assert.match(read("../src/pages/Server.tsx"), /useLaunchCheck\([\s\S]*?settingsRevision/, "the Server page keys its check on Settings saves");
assert.match(read("../src/pages/Settings.tsx"), /bumpSettingsRevision\(\)/, "a Settings save bumps the revision");
// Execute the actual page handlers and render-time decision selection. These
// checks catch ordering/stale-result failures that source-pattern tests cannot.
const ts = require("typescript");
const page = read("../src/pages/Server.tsx");
const compile = code => ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2022 },
}).outputText;
const section = (start, end) => {
  const begin = page.indexOf(start), finish = page.indexOf(end, begin + start.length);
  assert.ok(begin >= 0 && finish > begin, `${start} remains testable`);
  return page.slice(begin, finish);
};
const decisionSelection = section("const decisionKey", "const managed");
for (const [config, revision, visible] of [
  [pinned, "0:0", true], [{ ...pinned, port: 9000 }, "0:0", false], [pinned, "0:1", false],
]) {
  const [pathsRevision, settingsRevision] = revision.split(":");
  const result = vm.runInNewContext(compile(`${decisionSelection}\nstartDecision;`), {
    config, pathsRevision, settingsRevision, checkKey,
    useState: () => [{ key: checkKey(pinned, "0:0"), decision: refusal("old") }, () => {}],
  });
  assert.equal(result?.headline ?? null, visible ? "old" : null, "stale refusal is hidden before effects run");
}
const startHandler = section("const handleStart", "const handleStop =");
for (const outcome of [{ status: "started" }, { status: "refused", decision: refusal("fresh") }]) {
  const decisions = [], busy = [];
  await vm.runInNewContext(compile(`${startHandler}\nhandleStart();`), {
    useAppStore: { getState: () => ({ serverBusy: false, pathsBusy: false, server: { phase: "stopped" } }) },
    config: pinned, pathsRevision: 0, currentConfirmation: null,
    setStartError() {}, setStartDecision: d => decisions.push(d), setServerBusy: b => busy.push(b),
    clearLogs() {}, setConfirmation() {}, isLoopbackHost: () => true,
    isBindConfirmation: o => o.status === "confirm_nonloopback", isRefused: o => o.status === "refused",
    api: { async startServer() { assert.equal(decisions[0], null, "a retry clears the previous refusal before IPC"); return outcome; } },
  });
  assert.equal(decisions.at(-1), outcome.status === "refused" ? outcome.decision : null);
  assert.deepEqual(busy, [true, false]);
}
const saveHandler = section("const handleSavePreset", "const selectedModel");
{
  const decisions = [], busy = [], stored = [];
  const outcome = { status: "refused", decision: refusal("Save refused") };
  const operation = { current: false };
  await vm.runInNewContext(compile(`${saveHandler}\nhandleSavePreset();`), {
    config: pinned, savePresetName: "Example", currentConfirmation: null, presetSaveOperation: operation,
    useAppStore: { getState: () => ({ pathsBusy: false, pathsRevision: 0 }) },
    setStartError() {}, setStartDecision: d => decisions.push(d), setSavingPreset: b => busy.push(b),
    setConfirmation() {}, setSavePresetName() {}, setPresetStore: s => stored.push(s),
    isBindConfirmation: o => o.status === "confirm_nonloopback", isRefused: o => o.status === "refused",
    api: { async createPreset() { assert.equal(decisions[0], null); return outcome; }, async listPresets() { throw new Error("refused save must not reload presets"); } },
  });
  assert.equal(decisions.at(-1), outcome.decision);
  assert.deepEqual(stored, []);
  assert.deepEqual(busy, [true, false]);
  assert.equal(operation.current, false);
}
const actionHandler = section("const onAction", "useEffect(() => { setConfirmation");
const { applyAction, applyPatches, fieldMarks } = await load("src/lib/launchPolicy.ts");
const { proposalHints, showsRestartPreview } = await load("src/lib/fieldStates.ts");
const managedSection = section("const managed", "const onAction");
const chosen = { extension_id: "example.advisor", option: "--ctx-size", values: ["4096"], reason: "example reason", replaces: [], field: "ctx_size" };
const checks = { replaces_herd_defaults: false, checks_launches: true };
const free = { replaces_herd_defaults: false, checks_launches: false };
const managedScope = (extra) => ({ config: pinned, pathsBusy: false, pathsRevision: 0, settingsRevision: 0, fieldMarks, proposalHints, showsRestartPreview, ...extra });
const actualMarks = vm.runInNewContext(compile(`${managedSection}\n({ marks, hints });`), managedScope({
  server: { phase: "stopped" }, features: checks,
  startDecision: { ...refusal("Start"), findings: [{ field: "ctx_size", text: "Start finding" }] },
  useLaunchCheck: () => ({ decision: { ...refusal("Preview"), findings: [{ field: "ctx_size", text: "Preview finding" }], applied: [chosen] } }),
}));
assert.equal(actualMarks.marks.ctx_size, "Start finding", "actual Server field marks prefer the authoritative Start refusal");
assert.match(actualMarks.hints.ctx_size, /^Chosen by a launch policy extension: 4096 — example reason$/, "a chosen value is shown with its reason");
// While Herd runs a server a provider that checks launches previews a restart; free Herd checks
// nothing then, as before; with no server it checks a start.
for (const [phase, features, enabled] of [["stopped", free, true], ["stopped", checks, true], ["ready", checks, true], ["ready", free, false], ["ready", null, false]]) {
  const seen = [];
  vm.runInNewContext(compile(`${managedSection}\n0;`), managedScope({
    server: { phase }, features, startDecision: null,
    useLaunchCheck: (_config, opts) => { seen.push(opts); return { decision: null }; },
  }));
  assert.deepEqual([seen[0].enabled, seen[0].replacingCurrent], [enabled, phase !== "stopped"], `the check while ${phase} with ${JSON.stringify(features)}`);
}
// A restart preview marks no field of the running server, adds no chosen value under it, and
// blocks no save: the backend's save check counts no running server as replaced.
const preview = vm.runInNewContext(compile(`${managedSection}\n({ marks, hints, startCheck });`), managedScope({
  server: { phase: "ready" }, features: checks, startDecision: null,
  useLaunchCheck: () => ({ decision: { ...refusal("Restart"), blocks_save: true, findings: [{ field: "ctx_size", text: "Restart finding" }], applied: [chosen] } }),
}));
assert.deepEqual([preview.marks, preview.hints, preview.startCheck], [{}, {}, null]);
assert.match(page, /blocksSave\(startCheck\)\}[\s\S]*blocksSave\(startCheck\)\}/, "both preset saves ignore a restart preview");
assert.doesNotMatch(page, /blocksSave\(policy\.decision\)/);
assert.match(page, /<ServerContextSummary model=\{selectedModel\} config=\{config\} applied=\{startCheck\?\.applied\} \/>/,
  "the context summary describes no restart preview as the running server's context");
assert.match(page, /managed && <RestartPreview check=\{policy\.decision\} running=\{server\.launch\} \/>/, "the restart preview is shown beside the running launch");
assert.match(page, /onAction=\{managed \? undefined : onAction\}/, "a restart preview offers no field patches while the server runs");
assert.match(page, /context=\{managed \? RESTART_CONTEXT : undefined\}/, "a refused restart says that it concerns a restart");
const action = { label: "Apply", patch: [{ field: "ctx_size", value: 4096 }, { field: "settings/ctx_size", value: 4096 }] };
for (const mode of ["success", "failure", "newer-edit"]) {
  const order = [], errors = [], changes = [];
  const state = { serverBusy: false, pathsBusy: false, pathsRevision: 0, serverConfig: pinned };
  await vm.runInNewContext(compile(`${actionHandler}\nonAction(action);`), {
    action, config: pinned, pathsRevision: 0, useAppStore: { getState: () => state }, applyAction, applyPatches,
    setServerBusy: b => { state.serverBusy = b; }, setStartError: e => errors.push(e),
    setConfig: c => { order.push("config"); changes.push(c); }, setStartDecision() {},
    bumpSettingsRevision: () => order.push("revision"),
    api: {
      async getSettings() { return { ctx_size: 8192 }; },
      async updateSettings(value, dropMarkers) {
        assert.equal(value.ctx_size, 4096);
        assert.deepEqual(dropMarkers, ["ctx_size"], "an action's Settings patch drops its fields' Herd-default record");
        order.push("settings");
        if (mode === "failure") throw new Error("write failed");
        if (mode === "newer-edit") state.serverConfig = { ...pinned, port: 9000 };
      },
    },
  });
  assert.equal(state.serverBusy, false);
  if (mode === "success") {
    assert.deepEqual(order, ["settings", "revision", "config"]);
    assert.equal(changes[0].ctx_size, 4096);
  } else {
    assert.equal(changes.length, 0, `${mode} does not overwrite the form`);
    if (mode === "failure") assert.match(errors.at(-1), /write failed/);
  }
}
console.log("launch check checks passed");
