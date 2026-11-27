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

const { rowState, startEnabled, contextOf, launchContext, RESERVED_LIMITS, TRANSIENT_GIVE_UP_MS } = await load("src/lib/rowState.ts");
const { markTone } = await load("src/lib/launchPolicy.ts");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const f = (limit, text = "t", field = "engine") => ({ field, value: null, provenance: null, limit, text });
const ans = (check, extra = {}) => ({ check, error: null, revision: "r1", transientSince: null, checkedAt: 500, ...extra });
const o = { checksLaunches: true, revision: "r1", now: 1000 };
const free = { ...o, checksLaunches: false };
const kindText = (v) => [v.kind, v.text];
// fits / tight / not measured / doesnt fit
assert.equal(rowState(ans(base), o).kind, "fits");
assert.equal(rowState(ans({ ...base, findings: [f("reduced_context", "why")] }), o).kind, "tight");
assert.equal(rowState(ans({ ...base, outcome: "admit_watched" }), o).kind, "fits");
assert.equal(rowState(ans({ ...base, outcome: "admit_watched", findings: [f("reduced_context", "why")] }), o).kind, "tight");
assert.equal(startEnabled(ans({ ...base, outcome: "admit_watched" }), o), true);
assert.equal(rowState(ans({ ...base, findings: [f("example_limit")] }), o).kind, "fits", "a provider's own limit name has no category");
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f("unmeasured")] }), o).kind, "not_measured");
assert.deepEqual(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f(null, "needs 6.0 GB more")] }), o).text, "needs 6.0 GB more");
// core categories: setup refusals and check errors are a setup problem
const port = { ...base, outcome: "refuse", headline: "Something else already uses this port, so Herd cannot start a server on it.", findings: [f("setup", "127.0.0.1:8080 is already in use", "port")] };
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "h", findings: [f("provider_failure")] }), o).kind, "cant_check");
assert.deepEqual(kindText(rowState(ans(port), o)), ["setup", "127.0.0.1:8080 is already in use"]);
assert.equal(rowState(ans(null, { error: "Herd could not finish checking the engine, the key and the address in time." }), o).kind, "setup");
// transient: checking, then can't check after 30 s
const tr = ans({ ...base, outcome: "refuse", transient: true, headline: "still checking" }, { transientSince: 0 });
assert.equal(rowState(tr, { ...o, now: TRANSIENT_GIVE_UP_MS - 1 }).kind, "checking");
assert.equal(rowState(tr, { ...o, now: TRANSIENT_GIVE_UP_MS }).kind, "cant_check");
assert.equal(TRANSIENT_GIVE_UP_MS, 30000, "the 30 s the constraints fix");
// checking files stays checking, with the progress, past the give-up
const files = ans({ ...base, outcome: "refuse", transient: true, headline: "Checking the model file: 7.4 of 18.6 GB", findings: [f("checking_files", "t", "model_path")] });
assert.deepEqual(kindText(rowState(files, { ...o, now: 10 * TRANSIENT_GIVE_UP_MS })), ["checking", "Checking the model file: 7.4 of 18.6 GB"]);
assert.equal(startEnabled(files, o), false);
// free Herd: no fit information, but a setup refusal or another refusal shows and disables Start
assert.equal(rowState(null, free).kind, "no_info");
assert.equal(startEnabled(null, free), true);
assert.equal(rowState(ans(base), free).kind, "no_info");
assert.deepEqual(kindText(rowState(ans(port), free)), ["setup", "127.0.0.1:8080 is already in use"]);
assert.equal(startEnabled(ans(port), free), false);
assert.equal(rowState(ans(null, { error: "e" }), free).kind, "setup");
assert.equal(rowState(ans({ ...base, outcome: "refuse", headline: "Refused by machine policy." }), free).kind, "doesnt_fit");
assert.equal(rowState(ans({ ...base, outcome: "refuse", transient: true, headline: "h" }), free).kind, "no_info", "free Herd shows no transient refusal");
// kept answer never enables Start
const kept = ans(base, { revision: "r0" });
assert.equal(rowState(kept, o).rechecking, true);
assert.equal(startEnabled(kept, o), false);
assert.equal(startEnabled(ans(base), o), true);
// a manual recheck is visible and every answer has a time
assert.equal(rowState(ans(base), { ...o, pending: true }).pending, true);
assert.equal(rowState(ans(base), o).checkedAt, 500);
// context from the launch record
assert.equal(contextOf({ ...base, launch: { args: [{ provenance: "settings", words: ["--ctx-size", "32768"], note: null }] } }), 32768);
assert.equal(contextOf({ ...base, applied: [{ field: "ctx_size", values: ["8192"] }] }), 8192);
// --ctx-size 0 takes the model's own context, which the record does not hold: no figure is shown
const ctxArgs = (...values) => ({ args: values.map((v) => ({ provenance: "settings", words: ["--ctx-size", v], note: null })) });
assert.equal(launchContext(ctxArgs("0")), null);
assert.equal(launchContext(ctxArgs("4096", "0")), null, "a last 0 wins over an earlier figure");
assert.equal(contextOf({ ...base, launch: ctxArgs("0") }), null);
assert.equal(contextOf({ ...base, applied: [{ field: "ctx_size", values: ["0"] }] }), null);
assert.equal(contextOf({ ...base, launch: { args: [{ provenance: "settings", words: ["--ctx-size", "4096"], note: null }, { provenance: "extra_args", words: ["--ctx-size", "16384"], note: null }] } }), 16384, "the last --ctx-size wins");
// tone: rose only for a refusal that is not transient
assert.equal(markTone({ ...base, findings: [f("reduced_context", "t", "ctx_size")] }), "note");
assert.equal(markTone({ ...base, outcome: "refuse" }), "error");
assert.equal(markTone({ ...base, outcome: "refuse", transient: true }), "note");
assert.deepEqual([...RESERVED_LIMITS], ["unmeasured", "reduced_context", "checking_files", "provider_failure", "setup"]);
// DecisionPanel prints no limit name
const { DecisionPanel } = await load("src/components/DecisionPanel.tsx");
for (const name of [...RESERVED_LIMITS, "example_limit"]) {
  const html = renderToStaticMarkup(createElement(DecisionPanel, { decision: { ...base, outcome: "refuse", headline: "h", findings: [f(name, "words")] } }));
  assert.match(html, /words/);
  assert.doesNotMatch(html, new RegExp(name), name);
}
console.log("row state: ok");
