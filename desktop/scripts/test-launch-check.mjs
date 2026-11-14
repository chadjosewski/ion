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
console.log("launch check checks passed");
