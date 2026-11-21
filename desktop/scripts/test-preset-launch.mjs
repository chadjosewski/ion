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

const { launchPreset, startPreviousConfig } = await load("src/lib/presetLaunch.ts");
const { presetForm, formConfig, presetConfig } = await load("src/lib/launchPolicy.ts");
const { api } = await load("src/api/tauri.ts");
const refuse = { ...admit, outcome: "refuse", headline: "Refused by policy: example." };
function fake({ check = admit, start = { status: "started" } } = {}) {
  const order = [];
  return { order, api: { async checkLaunch(c, replacing) { order.push(["check", replacing]); return check; },
    async stopServer(id) { order.push(["stop", id]); }, async startServer(c, confirmed) { order.push(["start", confirmed]); return start; } } };
}
const config = presetConfig({ id: "p1", name: "P", model_path: "/m.gguf", host: "127.0.0.1", port: 8080, created_at: 1 });
const previous = { model_path: "/old.gguf", host: "127.0.0.1", port: 8080 };
{ const { api, order } = fake();
  api.stopServer = async (id) => { order.push(["stop", id]); throw new Error("stop failed"); };
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous });
  assert.equal(out.kind, "stop_failed");
  assert.match(out.error, /stop failed/);
  assert.deepEqual(order, [["check", true], ["stop", 7]], "a failed stop starts nothing"); }
{ const { api, order } = fake();
  api.checkLaunch = async () => { order.push(["check"]); throw new Error("check failed"); };
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous });
  assert.deepEqual(out, { kind: "check_failed", error: "check failed" });
  assert.deepEqual(order, [["check"]], "a failed replacement check preserves the running engine"); }
{ const { api, order } = fake({ check: null });
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous });
  assert.equal(out.kind, "check_failed");
  assert.deepEqual(order, [["check", true]]); }
{ const decision = { ...refuse, transient: true };
  const { api, order } = fake({ check: decision });
  const out = await launchPreset(api, config, { confirmed: true, loopback: false, runningId: 7, previous });
  assert.deepEqual(out, { kind: "refused", decision, previous: null });
  assert.deepEqual(order, [["check", true]], "a temporary refusal preserves the running engine"); }
{ const { api, order } = fake({ start: { status: "refused", decision: refuse } });
  const out = await launchPreset(api, { ...config, host: "0.0.0.0" }, { confirmed: false, loopback: false, runningId: 7, previous });
  assert.deepEqual(out, { kind: "refused", decision: refuse, previous: null });
  assert.deepEqual(order, [["start", undefined]], "a refused remote preview stops nothing"); }
{ const { api, order } = fake({ check: refuse });
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous })).kind, "refused");
  assert.deepEqual(order, [["check", true]], "a refusal stops nothing"); }
{ const { api, order } = fake({ start: { status: "refused", decision: refuse } });
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, runningId: 7, previous });
  assert.deepEqual(order, [["check", true], ["stop", 7], ["start", false]]);
  assert.deepEqual(out.previous, previous, "a late refusal offers the previous configuration back"); }
{ const { api, order } = fake();
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, runningId: null, previous: null })).kind, "started");
  assert.deepEqual(order, [["start", false]], "an idle snapshot never stops a newly launched server"); }
{ const { api } = fake({ start: { status: "confirm_nonloopback" } });
  assert.equal((await launchPreset(api, { ...config, host: "0.0.0.0" }, { confirmed: false, loopback: false, runningId: 7, previous })).kind, "confirm"); }
{ const { api, order } = fake({ start: { status: "confirm_nonloopback" } });
  const lan = { ...previous, host: "0.0.0.0" };
  assert.equal((await startPreviousConfig(api, lan, false)).kind, "confirm", "a non-loopback previous asks first");
  assert.deepEqual(order, [["start", false]], "nothing more starts"); }
{ const { api, order } = fake();
  assert.equal((await startPreviousConfig(api, previous, true)).kind, "started");
  assert.deepEqual(order, [["start", true]]); }
{ const { api } = fake({ start: { status: "refused", decision: refuse } });
  assert.equal((await startPreviousConfig(api, previous, false)).kind, "refused"); }
assert.deepEqual(config, { model_path: "/m.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} });
assert.match(read("../src/pages/Presets.tsx"), /useLaunchCheck\([\s\S]*?settingsRevision/, "the preset form keys its check on Settings saves");

const stored = { id: "p1", name: "P", model_path: "/m.gguf", host: "127.0.0.1", port: 8080, created_at: 1, extensions: { "example.policy": { flavor: "plain" } } };
assert.deepEqual(formConfig(presetForm(stored)).extensions, stored.extensions);
await api.updatePreset("p1", "P", stored.model_path, stored.host, stored.port, presetForm(stored));
assert.deepEqual(calls.at(-1).args.extensions, stored.extensions, "an edit sends the stored values back");
assert.match(read("../src/pages/Presets.tsx"), /setForm\(presetForm\(/);
assert.match(read("../src/pages/Presets.tsx"), /saveDecision \?\? formCheck\.decision/, "a refused save outranks the live check");
// As before launch policy checks, a start that fails leaves the preset on the Server page, ready to fix; a refusal does not.
const presetsPage = read("../src/pages/Presets.tsx");
const handleLaunch = presetsPage.slice(presetsPage.indexOf("const handleLaunch"), presetsPage.indexOf("const startPrevious"));
assert.match(handleLaunch, /const config = presetConfig\(p\);\s*try \{/, "the config is built before the try");
const { isLoopbackHost } = await load("src/lib/bindGuard.ts");
const ts = require("typescript");
for (const [host, confirmed, shouldLoad] of [["0.0.0.0", false, false], ["0.0.0.0", true, true], ["127.0.0.1", false, true]]) {
  const loaded = [], errors = [], busy = [];
  const p = { ...stored, host };
  const context = {
    useAppStore: { getState: () => ({ serverBusy: false, pathsBusy: false, server: { phase: "stopped" } }) },
    currentConfirmation: { action: "start", preset: p },
    setServerBusy: value => busy.push(value), setError: value => errors.push(value),
    setServerConfig: value => loaded.push(value), presetConfig, isLoopbackHost, api: {},
    launchPreset: async () => { throw new Error("preview or start failed"); }, p, confirmed,
  };
  const script = ts.transpileModule(`${handleLaunch}\nhandleLaunch(p, confirmed);`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022 },
  }).outputText;
  await vm.runInNewContext(script, context);
  assert.equal(loaded.length, shouldLoad ? 1 : 0, `${host}, confirmed=${confirmed}: failed preview requires approval`);
  if (shouldLoad) assert.deepEqual(loaded[0], presetConfig(p));
  assert.match(errors.at(-1), /preview or start failed/);
  assert.deepEqual(busy, [true, false]);
}
const refusedBranch = handleLaunch.slice(handleLaunch.indexOf('outcome.kind === "refused"'), handleLaunch.indexOf('outcome.kind === "stop_failed"'));
assert.ok(refusedBranch.length > 0 && !/setServerConfig/.test(refusedBranch), "a refused launch loads nothing");
console.log("preset launch checks passed");
