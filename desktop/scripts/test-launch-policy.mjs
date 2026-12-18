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

const refusal = { ...admit, outcome: "refuse", blocks_save: true, headline: "Refused by policy: example.",
  findings: [{ field: "ctx_size", value: "65536", provenance: "launch", limit: "example_limit", text: "Example finding." },
             { field: "extensions/example.policy/flavor", value: null, provenance: null, limit: null, text: "Flavor finding." }],
  actions: [{ label: "Use 4,096", patch: [{ field: "ctx_size", value: 4096 }, { field: "extensions/example.policy/flavor", value: "plain" }] }],
  working: [{ title: "Working", rows: [{ label: "Example", value: "1" }] }] };
const { isRefused, blocksStart, blocksSave, showsDecision, fieldMarks, applyAction, applyPatches, stableKey, PROVENANCE_LABEL } = await load("src/lib/launchPolicy.ts");
assert.ok(isRefused({ status: "refused", decision: refusal }) && blocksStart(refusal) && blocksSave(refusal));
assert.equal(blocksStart({ ...refusal, transient: true, blocks_save: false }), false, "a transient refusal leaves Start enabled");
assert.equal(blocksSave({ ...refusal, blocks_save: false }), false);
assert.equal(showsDecision(admit), false);
assert.deepEqual(fieldMarks(refusal), { ctx_size: "Example finding.", "extensions/example.policy/flavor": "Flavor finding." });
const config = { model_path: "/m.gguf", host: "127.0.0.1", port: 8080, ctx_size: 65536, extensions: { other: { keep: true } } };
assert.deepEqual(applyAction(config, refusal.actions[0]),
  { config: { ...config, ctx_size: 4096, extensions: { other: { keep: true }, "example.policy": { flavor: "plain" } } }, settings: [] });
assert.deepEqual(applyAction(config, { label: "In Settings", patch: [{ field: "settings/ctx_size", value: 8192 }] }),
  { config, settings: [{ field: "ctx_size", value: 8192 }] }, "a value from Settings is written to Settings");
assert.deepEqual(applyPatches({ ctx_size: 1 }, [{ field: "extensions/example.policy/flavor", value: "plain" }]), { ctx_size: 1, extensions: { "example.policy": { flavor: "plain" } } });
const original = { extensions: { "example.policy": { keep: true } } };
const snapshot = structuredClone(original);
const patched = applyPatches(original, [{ field: "extensions/example.policy/__proto__", value: { polluted: true } }]);
assert.deepEqual(original, snapshot, "patching leaves nested input untouched");
assert.equal(Object.getPrototypeOf(patched.extensions["example.policy"]), Object.prototype);
assert.equal(Object.hasOwn(patched.extensions["example.policy"], "__proto__"), true);
assert.equal({}.polluted, undefined, "a valid key named __proto__ is data, not a prototype change");
assert.deepEqual(fieldMarks({ ...refusal, findings: [
  ...refusal.findings, { field: "ctx_size", text: "Second" }, { field: "unrecognized", text: "Ignored" },
] }), fieldMarks(refusal), "first field finding wins and unknown fields are ignored");
// Only what Ion's decision validation lets an action patch: never the host or the model, and Settings has no port.
const forbidden = { label: "Not allowed", patch: [{ field: "host", value: "0.0.0.0" }, { field: "model_path", value: "/other.gguf" },
  { field: "settings/port", value: 9090 }, { field: "settings/host", value: "0.0.0.0" }] };
assert.deepEqual(applyAction(config, forbidden), { config, settings: [] }, "the config and Settings stay as they are");
const settingsBefore = { ctx_size: 4096, threads: null };
assert.deepEqual(applyPatches(settingsBefore, [{ field: "host", value: "0.0.0.0" }, { field: "model_path", value: "/other.gguf" }]), settingsBefore);
assert.deepEqual(applyAction(config, { label: "Both", patch: [{ field: "port", value: 9090 }, { field: "settings/threads", value: 4 }] }),
  { config: { ...config, port: 9090 }, settings: [{ field: "threads", value: 4 }] });
assert.equal(stableKey({ b: 1, a: [1, { d: 2, c: 3 }] }), stableKey({ a: [1, { c: 3, d: 2 }], b: 1 }));
assert.equal(PROVENANCE_LABEL.extra_args_launch, "Extra arguments");
assert.equal(PROVENANCE_LABEL.ion_default, "Ion default");
// A finding on an Ion default marks its field and writes its action to Settings, as for Settings.
const ionDefault = { ...refusal, findings: [{ ...refusal.findings[0], field: "ctx_size", provenance: "ion_default" }],
  actions: [{ label: "Use 8,192", patch: [{ field: "settings/ctx_size", value: 8192 }] }] };
assert.deepEqual(fieldMarks(ionDefault), fieldMarks({ ...ionDefault, findings: [{ ...ionDefault.findings[0], provenance: "settings" }] }));
assert.deepEqual(applyAction(config, ionDefault.actions[0]), { config, settings: [{ field: "ctx_size", value: 8192 }] });
const { api } = await load("src/api/tauri.ts");
await api.checkLaunch(config, true);
assert.equal(calls.at(-1).command, "check_launch");
assert.deepEqual(Object.keys(calls.at(-1).args).sort(), ["config", "replacingCurrent"]);
await api.createPreset("p", config.model_path, config.host, config.port, config);
assert.deepEqual(calls.at(-1).args.extensions, config.extensions);
const { DecisionPanel, StopReasonPanel } = await load("src/components/DecisionPanel.tsx");
const html = renderToStaticMarkup(createElement(DecisionPanel, { decision: refusal, onAction() {} }));
for (const text of [/role="alert"/, /Refused by policy: example\./, /ctx_size/, /this launch/, /Use 4,096/, /<caption[^>]*><div class="w-0 min-w-full"><span[^>]*>Working/]) assert.match(html, text);
assert.doesNotMatch(html, /example_limit/, "limit names are not printed");
assert.doesNotMatch(html, /Confirm/);
assert.doesNotMatch(renderToStaticMarkup(createElement(DecisionPanel, { decision: refusal })), /Use 4,096/, "no action buttons without onAction");
assert.match(renderToStaticMarkup(createElement(DecisionPanel, { decision: { ...refusal, transient: true, blocks_save: false }, onRecheck() {} })), /role="status"[\s\S]*Check again/);
// A refusal that is not transient (an untrusted machine policy file) may be fixed outside Ion, so it can be checked again too.
assert.match(renderToStaticMarkup(createElement(DecisionPanel, { decision: refusal, onRecheck() {} })), /role="alert"[\s\S]*Check again/);
assert.doesNotMatch(renderToStaticMarkup(createElement(DecisionPanel, { decision: refusal })), /Check again/, "no re-check without onRecheck");
assert.equal(renderToStaticMarkup(createElement(DecisionPanel, { decision: admit })), "");
for (const outcome of ["admit", "admit_watched"]) {
  assert.match(renderToStaticMarkup(createElement(DecisionPanel, { decision: { ...admit, outcome, headline: "Ready" } })), /role="status"/);
}
assert.match(renderToStaticMarkup(createElement(StopReasonPanel, { reason: { headline: "Example stop.", findings: [], working: [], immediate: false } })), /Stopped by a launch policy extension[\s\S]*Example stop\./);
assert.match(renderToStaticMarkup(createElement(StopReasonPanel, { reason: { headline: "x", findings: [], working: [], immediate: false, source: "ion" } })), /Stopped by Ion/,
  "Ion's own stop (MLX /health 503) never blames an extension");
console.log("launch policy UI checks passed");
