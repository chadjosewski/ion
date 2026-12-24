import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

// src/pages/Settings.presets.test.tsx tests how Settings loads the saved presets. Two parts of that
// effect stay here because no render can show them. Its answer guard compares the paths revision,
// though the effect's cleanup ends the read first and the reload clears its error before a paint. Its
// dependencies name setPresetStore, though the store never replaces that function.
const source = ts.createSourceFile("Settings.tsx", readFileSync(new URL("../src/pages/Settings.tsx", import.meta.url), "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const effects = [];
function visit(node) {
  if (ts.isCallExpression(node) && node.expression.getText(source) === "useEffect"
      && node.arguments[0]?.getText(source).includes("api.listPresets()")) effects.push(node);
  ts.forEachChild(node, visit);
}
visit(source);
assert.equal(effects.length, 1, "Settings must load saved presets in a mount effect");
const [effect] = effects;
assert.ok(effect.arguments[1].elements.some((node) => node.getText(source) === "setPresetStore"), "missing reload dependency: setPresetStore");
const body = ts.transpileModule(`(${effect.arguments[0].getText(source)})`, {
  compilerOptions: { target: ts.ScriptTarget.ES2022 },
}).outputText;

// A read that fails after the paths revision moved, before the effect is cleaned up.
const state = { pathsRevision: 1 };
const errors = [];
let fail;
vm.runInNewContext(body, {
  formatError: (e) => e.message,
  pathsBusy: false,
  pathsRevision: 1,
  api: { listPresets: () => new Promise((_, reject) => { fail = reject; }) },
  useAppStore: { getState: () => state },
  setPresetsLoaded() {},
  setPresetError: (value) => errors.push(value),
  setPresetStore: () => assert.fail("a failed read stores no presets"),
})();
state.pathsRevision += 1;
fail(new Error("stale failure"));
await new Promise((resolve) => setImmediate(resolve));
assert.deepEqual(errors, [null], "a failure from before the paths revision moved is not shown");
console.log("Settings preset read guard passed: paths revision, store dependency.");
