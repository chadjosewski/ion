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

const { checkKey, CHECK_DELAY_MS } = await load("src/lib/launchCheck.ts");
const refusal = (headline) => ({ outcome: "refuse", transient: false, blocks_save: false, headline, findings: [], actions: [], working: [] });
// An Options edit reaches the queue once no edit follows for 400 ms.
assert.equal(CHECK_DELAY_MS, 400);
assert.notEqual(checkKey({ model_path: "/m", host: "h", port: 1 }, "0:0"), checkKey({ model_path: "/m", host: "h", port: 1 }, "0:0", true));
const { IntField, PORT } = await load("src/components/IntField.tsx");
assert.match(renderToStaticMarkup(createElement(IntField, { name: "port", bounds: PORT, value: 8080, onChange() {}, onValidity() {}, mark: "Example finding." })),
  /aria-invalid="true"[\s\S]*Example finding\./);
const pinned = { model_path: "/m.gguf", host: "127.0.0.1", port: 8080 };
assert.notEqual(checkKey(pinned, "0:0"), checkKey(pinned, "0:1"), "a Settings save changes the check key");
// While ion's own server runs, the switch candidate's check is shown beside the running launch.
// src/card-check.test.tsx renders the preview; the switch target term stays pinned here, as no
// rendered state tells it apart: the sign-in server is a switch target only while ion's own server
// is stopped, and a stopped server carries no launch record.
const card = read("../src/components/home/TopCard.tsx");
assert.match(card, /const restartShown = cardConfig !== null && target === "managed" && check !== null && restartDiff\(server\.launch, check\.launch\) !== null;/,
  "the restart preview is built only for a card that edits a configuration (a selected row, or the running row) while ion's own server runs (how Fit check shows it is checked as rendered in tests/panel-bounds.test.tsx)");
// While a server Home can switch from runs, the top card's check is a replacing check: a preview
// of a switch. It marks no Options field as an error and blocks no save, because a save's own check
// counts no server as replaced; its findings still show, in the neutral tone. A Start's or a save's
// own refusal is no preview and still marks the fields as errors.
const { optionsGate } = await load("src/lib/launchPolicy.ts");
const switchRefusal = { ...refusal("Switch"), blocks_save: true, findings: [{ field: "ctx_size", text: "Switch finding" }] };
assert.deepEqual(optionsGate(null, switchRefusal, true), { tone: "note", blocksSave: false }, "a refused preview marks no field as an error and blocks no save");
assert.deepEqual(optionsGate(null, switchRefusal, false), { tone: "error", blocksSave: true }, "the same refusal of a plain start marks the fields and blocks a save");
assert.deepEqual(optionsGate(refusal("Start"), switchRefusal, true), { tone: "error", blocksSave: false }, "a Start's own refusal outranks the preview");
assert.deepEqual(optionsGate(null, { ...switchRefusal, transient: true }, false), { tone: "note", blocksSave: true });
assert.deepEqual(optionsGate(null, null, false), { tone: "note", blocksSave: false });
console.log("launch check checks passed");
