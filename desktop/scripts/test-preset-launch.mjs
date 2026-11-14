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
    async stopServer() { order.push(["stop"]); }, async startServer(c, confirmed) { order.push(["start", confirmed]); return start; } } };
}
const config = presetConfig({ id: "p1", name: "P", model_path: "/m.gguf", host: "127.0.0.1", port: 8080, created_at: 1 });
const previous = { model_path: "/old.gguf", host: "127.0.0.1", port: 8080 };
{ const { api, order } = fake({ check: refuse });
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, running: true, previous })).kind, "refused");
  assert.deepEqual(order, [["check", true]], "a refusal stops nothing"); }
{ const { api, order } = fake({ start: { status: "refused", decision: refuse } });
  const out = await launchPreset(api, config, { confirmed: false, loopback: true, running: true, previous });
  assert.deepEqual(order, [["check", true], ["stop"], ["start", false]]);
  assert.deepEqual(out.previous, previous, "a late refusal offers the previous configuration back"); }
{ const { api, order } = fake();
  assert.equal((await launchPreset(api, config, { confirmed: false, loopback: true, running: false, previous: null })).kind, "started");
  assert.deepEqual(order, [["stop"], ["start", false]], "nothing running: no replacement check"); }
{ const { api } = fake({ start: { status: "confirm_nonloopback" } });
  assert.equal((await launchPreset(api, { ...config, host: "0.0.0.0" }, { confirmed: false, loopback: false, running: true, previous })).kind, "confirm"); }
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
assert.match(handleLaunch, /\} catch \(e\) \{\s*(?:\/\/[^\n]*\n\s*)*setServerConfig\(config\);\s*setError\(String\(e\)\);/, "a failed start loads the preset");
const refusedBranch = handleLaunch.slice(handleLaunch.indexOf('outcome.kind === "refused"'), handleLaunch.indexOf('outcome.kind === "stop_failed"'));
assert.ok(refusedBranch.length > 0 && !/setServerConfig/.test(refusedBranch), "a refused launch loads nothing");
console.log("preset launch checks passed");
