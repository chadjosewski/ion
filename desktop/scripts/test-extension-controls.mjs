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

const { controlValue, withControlValue } = await load("src/lib/extensionControls.ts");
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
console.log("extension control checks passed");
