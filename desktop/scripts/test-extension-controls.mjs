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

const { controlValue, withControlValue, numberError, numberInputError, loadControls, badgeLabel } = await load("src/lib/extensionControls.ts");
const values = { "example.policy": { level: 2 }, other: { keep: true } };
assert.equal(controlValue(values, "example.policy", "level"), 2);
assert.equal(controlValue(undefined, "example.policy", "level"), undefined);
assert.deepEqual(withControlValue(values, "example.policy", "flavor", "plain"), { "example.policy": { level: 2, flavor: "plain" }, other: { keep: true } });
assert.deepEqual(withControlValue(values, "example.policy", "level", null), { "example.policy": {}, other: { keep: true } });
assert.deepEqual(values["example.policy"], { level: 2 }, "the input is not changed");
const { ExtensionControlsView } = await load("src/components/ExtensionControls.tsx");
assert.equal(renderToStaticMarkup(createElement(ExtensionControlsView, { groups: [], values, onChange() {}, onValidity() {} })), "");
const groups = [{ extension_id: "example.policy", problem: "Control \"Bad Key\": invalid key", controls: [
  { key: "level", label: "Level", help: "Example level.", kind: { type: "integer", min: 0, max: 3 }, default: 1, restart: "needs_restart", provenance: "settings" },
  { key: "flavor", label: "Flavor", help: "", kind: { type: "choice", options: [{ value: "plain", label: "Plain" }] }, default: null, restart: "next_request", provenance: null }] }];
const html = renderToStaticMarkup(createElement(ExtensionControlsView, { groups, values, onChange() {}, onValidity() {} }));
for (const text of [/Example level\./, /\(Settings\)/, /needs restart/, /next request/, /Plain/, /invalid key/, /value="2"/]) assert.match(html, text);
assert.match(html, /<label for="ext-example\.policy-level"/);
assert.match(html, /<input id="ext-example\.policy-level" aria-describedby="ext-example\.policy-level-help"/);
assert.match(html, /<div id="ext-example\.policy-level-help"/);
assert.match(html, /role="group" aria-label="example.policy"/);
assert.match(html, /role="alert"/);
const defaultChoice = structuredClone(groups);
defaultChoice[0].controls[1].default = "plain";
const defaultHtml = renderToStaticMarkup(createElement(ExtensionControlsView, { groups: defaultChoice, values, onChange() {}, onValidity() {} }));
assert.match(defaultHtml, /<option value="" selected="">Plain<\/option>/, "the default uses the choice label");

// Number, Toggle, Choice and Text markup.
const more = [{ extension_id: "example.policy", problem: null, controls: [
  { key: "ratio", label: "Ratio", help: "", kind: { type: "number", min: 0.5, max: 2.5 }, default: 1.5, restart: "next_request", provenance: null },
  { key: "enabled", label: "Enabled", help: "", kind: { type: "toggle" }, default: true, restart: "next_request", provenance: null },
  { key: "note", label: "Note", help: "", kind: { type: "text", max_len: 12 }, default: null, restart: "next_request", provenance: null }] }];
const moreHtml = renderToStaticMarkup(createElement(ExtensionControlsView, { groups: more, values: { "example.policy": { ratio: 2, enabled: false, note: "hi" } }, onChange() {}, onValidity() {} }));
assert.match(moreHtml, /type="number" step="any" min="0\.5" max="2\.5" placeholder="1\.5" aria-invalid="false"[^>]*value="2"/);
assert.match(moreHtml, /type="checkbox"/);
assert.match(moreHtml, /aria-label="Use default for Enabled"/, "an explicit toggle can return to its default");
const unsetHtml = renderToStaticMarkup(createElement(ExtensionControlsView, { groups: more, values: {}, onChange() {}, onValidity() {} }));
assert.doesNotMatch(unsetHtml, /Use default for Enabled/, "an unset toggle already uses its default");
assert.doesNotMatch(moreHtml, /checked=""/, "an explicit false stays unchecked despite a true default");
assert.match(moreHtml, /maxLength="12"[^>]*value="hi"/);
assert.doesNotMatch(moreHtml, /rose-400/, "valid values show no error");

// A launch check finding marks the control it names, and only that one.
const marked = renderToStaticMarkup(createElement(ExtensionControlsView, { groups, values, onChange() {}, onValidity() {},
  marks: { "extensions/example.policy/level": "Example finding.", "extensions/other/level": "Another extension's finding." } }));
assert.match(marked, /<input id="ext-example\.policy-level" aria-describedby="ext-example\.policy-level-help ext-example\.policy-level-message"[^>]*aria-invalid="true"/);
assert.match(marked, /<div id="ext-example\.policy-level-message" class="[^"]*rose-400[^"]*">Example finding\.<\/div>/);
assert.equal(marked.match(/aria-invalid="true"/g)?.length, 1, "only the marked control");
assert.doesNotMatch(marked, /Another extension/);
const allKinds = [{ extension_id: "example.policy", problem: null, controls: [...more[0].controls, groups[0].controls[1]] }];
const markAll = Object.fromEntries(allKinds[0].controls.map((c) => [`extensions/example.policy/${c.key}`, `Finding on ${c.key}.`]));
const allMarked = renderToStaticMarkup(createElement(ExtensionControlsView, { groups: allKinds,
  values: { "example.policy": { ratio: 2, enabled: false, note: "hi" } }, onChange() {}, onValidity() {}, marks: markAll }));
for (const key of ["ratio", "enabled", "note", "flavor"]) {
  const control = new RegExp(`<(?:input|select) id="ext-example\\.policy-${key}"[^>]*>`).exec(allMarked)?.[0] ?? "";
  assert.ok(control.includes(`aria-describedby="ext-example.policy-${key}-message"`) && control.includes('aria-invalid="true"'), `${key}: ${control}`);
  assert.match(allMarked, new RegExp(`<div id="ext-example\\.policy-${key}-message"[^>]*>Finding on ${key}\\.</div>`), key);
}
// Each pin stays inside one element: nothing between the tag and the prop closes it.
const inside = (tag, prop) => new RegExp(`<${tag}(?:(?!/>)[\\s\\S])*?${prop}`);
assert.match(read("../src/pages/Server.tsx"), inside("ExtensionControls", "marks=\\{marks\\}"), "the Server page marks extension controls");
assert.match(read("../src/pages/Server.tsx"), /<select(?:(?!<\/select>)[\s\S])*?aria-invalid=\{!!marks\.model_path\}/, "the Server page marks the model");
assert.match(read("../src/pages/Presets.tsx"), /const formMarks = fieldMarks\(saveDecision \?\? formCheck\.decision\)/, "the preset form computes its marks");
for (const field of [inside("IntField", "mark=\\{formMarks\\.port\\}"), inside("LlamaOptionsFields", "marks=\\{formMarks\\}"),
  inside("MlxOptionsFields", "marks=\\{formMarks\\}"), inside("ExtensionControls", "marks=\\{formMarks\\}"), /aria-invalid=\{!!formMarks\.host\}/]) {
  assert.match(read("../src/pages/Presets.tsx"), field, "the preset form passes its marks on");
}

// What the Number control accepts.
assert.equal(numberError("", 0.5, 2.5), null, "blank is unset");
assert.equal(numberError("1.25", 0.5, 2.5), null);
assert.equal(numberError("0.4", 0.5, 2.5), "At least 0.5");
assert.equal(numberError("3", 0.5, 2.5), "At most 2.5");
assert.equal(numberError("abc", 0.5, 2.5), "Numbers only");
// The input reports "" for text it cannot read, such as "1.5-": that is no number, not a blank.
assert.equal(numberInputError("", true, 0, 1), "Numbers only");
assert.equal(numberInputError("", false, 0, 1), null);
assert.equal(numberInputError("2", false, 0, 1), "At most 1");
assert.match(read("../src/components/ExtensionControls.tsx"), /function NumberControl[\s\S]*?onInput=\{\(e\) => \{[^}]*validity\.badInput/,
  "the Number control reads validity.badInput as it takes input");

// The setup badge: the chosen option's label, from the first control flagged as the badge.
const flavor = (extra = {}) => ({ key: "flavor", label: "Flavor", help: "", kind: { type: "choice", options: [{ value: "plain", label: "Plain" }, { value: "bold", label: "Bold" }] }, default: null, restart: "needs_restart", provenance: null, ...extra });
const badgeGroups = (extra) => [{ extension_id: "example.policy", problem: null, controls: [flavor(extra)] }];
const bold = { "example.policy": { flavor: "bold" } };
assert.equal(badgeLabel([], bold), null, "free Herd shows no badge");
assert.equal(badgeLabel(badgeGroups({}), bold), null, "a choice without the flag is no badge");
assert.equal(badgeLabel(badgeGroups({ badge: true }), bold), "Bold");
assert.equal(badgeLabel(badgeGroups({ badge: true, default: "plain" }), {}), "Plain", "unset shows the default's label");
assert.equal(badgeLabel(badgeGroups({ badge: true }), {}), null, "no value and no default: no badge");
assert.equal(badgeLabel(badgeGroups({ badge: true, default: "plain" }), { "example.policy": { flavor: "gone" } }), null, "an unknown stored value shows nothing");
const two = [...badgeGroups({ badge: true }), { extension_id: "example.other", problem: null, controls: [flavor({ badge: true, default: "plain" })] }];
assert.equal(badgeLabel(two, { ...bold, "example.other": {} }), "Bold", "the first badge control wins");
const notChoice = [{ extension_id: "example.policy", problem: null, controls: [{ ...flavor({ badge: true }), kind: { type: "toggle" } }, flavor({ badge: true, default: "plain" })] }];
assert.equal(badgeLabel(notChoice, {}), null, "a flagged control that is not a choice is no badge, and no later control stands in");
assert.equal(badgeLabel(badgeGroups({ badge: true, default: "plain" }), undefined), "Plain", "no values at all reads as unset");

// The loader asks once per scope and returns none on a failure.
const before = calls.length;
globalThis.fixtureInvoke = async (command, args) => { calls.push({ command, args }); return groups; };
assert.deepEqual(await loadControls("launch"), groups);
assert.deepEqual(calls.slice(before), [{ command: "list_controls", args: { scope: "launch" } }]);
globalThis.fixtureInvoke = async () => { throw new Error("no extension"); };
assert.deepEqual(await loadControls("settings"), []);
console.log("extension control checks passed");
