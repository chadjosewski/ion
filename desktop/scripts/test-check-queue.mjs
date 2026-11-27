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

const { createCheckQueue, RECHECK_TRANSIENT_MS } = await load("src/lib/checkQueue.ts");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const cfg = (model) => ({ model_path: model, host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} });
function harness(priority) {
  const calls = [], timers = [];
  let t = 0;
  const api = { check: (config, replacingCurrent) => new Promise((resolve, reject) => calls.push({ config, replacingCurrent, resolve, reject })) };
  const q = createCheckQueue(api, () => t, priority, { set: (run, ms) => { timers.push({ run, ms }); return timers.length; }, clear() {} });
  const settle = () => new Promise((r) => setImmediate(r));
  return { q, calls, timers, settle, at: (ms) => { t = ms; }, fire: () => timers.splice(0).forEach(({ run }) => run()) };
}
const entries = (...ids) => ids.map((id) => ({ id, config: cfg(`/m/${id}.gguf`) }));
// one check at a time
{ const h = harness(); h.q.setConfigs(entries("A", "B", "C"));
  assert.equal(h.calls.length, 1); h.calls[0].resolve(base); await h.settle(); assert.equal(h.calls.length, 2); }
// priority first
{ const h = harness("top"); h.q.setConfigs([...entries("A"), { id: "top", config: cfg("/m/top.gguf") }]);
  assert.equal(h.calls[0].config.model_path, "/m/top.gguf"); }
// setConfigs drops removed and queues added
{ const h = harness(); h.q.setConfigs(entries("B")); const seen = []; h.q.subscribe(() => seen.push(h.q.answer("B")));
  h.q.setConfigs(entries("D")); h.calls[0].resolve(base); await h.settle();
  assert.equal(h.q.answer("B"), null); assert.ok(seen.every((a) => a === null));
  assert.equal(h.calls.at(-1).config.model_path, "/m/D.gguf");
  assert.equal(seen.length, 0, "B's dropped answer notifies nobody"); assert.equal(h.q.answer("D"), null, "D is not answered yet");
  h.calls[1].resolve(base); await h.settle();
  assert.equal(seen.length, 1, "D's answer notifies"); assert.equal(seen[0], null, "never an answer under B");
  assert.equal(h.q.answer("D").check.outcome, "admit"); }
// revision keeps answers
{ const h = harness(); h.q.setRevision("r1", false); h.q.setConfigs(entries("A")); h.calls[0].resolve(base); await h.settle();
  h.q.setRevision("r2", false); assert.equal(h.q.answer("A").revision, "r1");
  h.calls[1].resolve(base); await h.settle(); assert.equal(h.q.answer("A").revision, "r2"); }
// a replacing check is a different answer
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].resolve(base); await h.settle();
  h.q.setRevision("r2", true); assert.equal(h.q.answer("A"), null, "a preview answer is kept apart");
  assert.equal(h.calls[1].replacingCurrent, true); }
// errors are stored, without String(e)
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].reject(new Error("check failed")); await h.settle();
  assert.equal(h.q.answer("A").error, "check failed"); }
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].reject({ code: 1 }); await h.settle();
  assert.equal(h.q.answer("A").error, "Herd could not check this launch."); }
// transient keeps its first time and is checked again after 2 s
{ const h = harness(); h.q.setConfigs(entries("A")); const tr = { ...base, outcome: "refuse", transient: true, headline: "h" };
  h.at(100); h.calls[0].resolve(tr); await h.settle(); assert.equal(h.timers[0].ms, RECHECK_TRANSIENT_MS);
  h.at(2100); h.fire(); h.calls[1].resolve(tr); await h.settle(); assert.equal(h.q.answer("A").transientSince, 100); }
// checking files resets the give-up clock
{ const h = harness(); h.q.setConfigs(entries("A"));
  const files = { ...base, outcome: "refuse", transient: true, headline: "Checking the model file", findings: [{ field: "model_path", value: null, provenance: null, limit: "checking_files", text: "t" }] };
  const tr = { ...base, outcome: "refuse", transient: true, headline: "h" };
  h.at(100); h.calls[0].resolve(tr); await h.settle();
  h.at(2100); h.fire(); h.calls[1].resolve(files); await h.settle(); assert.equal(h.q.answer("A").transientSince, null);
  h.at(90000); h.fire(); h.calls[2].resolve(tr); await h.settle(); assert.equal(h.q.answer("A").transientSince, 90000, "the 30 s start again"); }
// an admit in between also starts the 30 s again
{ const h = harness(); h.q.setConfigs(entries("A")); const tr = { ...base, outcome: "refuse", transient: true, headline: "h" };
  h.at(100); h.calls[0].resolve(tr); await h.settle();
  h.at(2100); h.fire(); h.calls[1].resolve(base); await h.settle();
  h.q.recheck("A"); h.at(5000); h.calls[2].resolve(tr); await h.settle(); assert.equal(h.q.answer("A").transientSince, 5000); }
// idle waits for the check in flight
{ const h = harness(); h.q.setConfigs(entries("A")); h.q.hold(true); let idle = false; const done = h.q.idle().then(() => { idle = true; });
  await h.settle(); assert.equal(idle, false, "a check is still in flight");
  h.calls[0].resolve(base); await done; assert.equal(h.calls.length, 1, "held: nothing new starts");
  let now = false; await h.q.idle().then(() => { now = true; }); assert.equal(now, true); }
// recheck marks pending and keeps the answer; answers carry checkedAt
{ const h = harness(); h.q.setConfigs(entries("A")); h.at(10); h.calls[0].resolve(base); await h.settle();
  assert.equal(h.q.answer("A").checkedAt, 10);
  h.q.recheck("A"); assert.equal(h.q.pending("A"), true); assert.equal(h.q.answer("A").checkedAt, 10);
  h.at(20); h.calls[1].resolve(base); await h.settle(); assert.equal(h.q.pending("A"), false); assert.equal(h.q.answer("A").checkedAt, 20); }
// a held queue starts nothing
{ const h = harness(); h.q.hold(true); h.q.setConfigs(entries("A")); assert.equal(h.calls.length, 0);
  h.q.hold(false); assert.equal(h.calls.length, 1); }

// a string rejection is shown as it is; an empty one, like any other value, gets the fixed text
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].reject("Engine program not found"); await h.settle();
  assert.equal(h.q.answer("A").error, "Engine program not found"); }
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].reject(""); await h.settle();
  assert.equal(h.q.answer("A").error, "Herd could not check this launch."); }
{ const { errorText } = await load("src/lib/errorText.ts");
  assert.equal(errorText(new Error("e"), "fixed"), "e");
  assert.equal(errorText("s", "fixed"), "s");
  assert.equal(errorText("", "fixed"), "fixed");
  assert.equal(errorText(undefined, "fixed"), "fixed");
  assert.equal(errorText({ message: "not an Error" }, "fixed"), "fixed"); }
// a check that throws before returning a promise is stored as an error, and the queue goes on
{ const calls = [];
  const api = { check: (config) => { calls.push(config); if (calls.length === 1) throw new Error("thrown"); return new Promise(() => {}); } };
  const q = createCheckQueue(api, () => 0, undefined, { set: () => 0, clear() {} });
  q.setConfigs(entries("A", "B")); await new Promise((r) => setImmediate(r));
  assert.equal(q.answer("A").error, "thrown"); assert.equal(calls.length, 2); }
// revision() returns what setRevision last received
{ const h = harness(); assert.equal(h.q.revision(), "");
  h.q.setRevision("r1", false); assert.equal(h.q.revision(), "r1");
  h.q.setRevision("r2", true); assert.equal(h.q.revision(), "r2"); }
// an unchanged revision or list queues nothing and notifies nobody
{ const h = harness(); h.q.setRevision("r1", false); h.q.setConfigs(entries("A")); h.calls[0].resolve(base); await h.settle();
  let notes = 0; h.q.subscribe(() => { notes += 1; });
  h.q.setRevision("r1", false); h.q.setConfigs(entries("A")); await h.settle();
  assert.equal(h.calls.length, 1); assert.equal(notes, 0); }
// a subscriber is notified when an answer arrives, on recheck and on setRevision, and sees the new state
{ const h = harness(); h.q.setRevision("r1", false); h.q.setConfigs(entries("A"));
  const seen = []; h.q.subscribe(() => seen.push({ answer: h.q.answer("A"), pending: h.q.pending("A") }));
  h.at(10); h.calls[0].resolve(base); await h.settle();
  assert.equal(seen.length, 1, "an answer notifies"); assert.equal(seen[0].answer.checkedAt, 10);
  h.q.recheck("A"); assert.equal(seen.length, 2, "a recheck notifies"); assert.equal(seen[1].pending, true);
  h.at(20); h.calls[1].resolve(base); await h.settle();
  assert.equal(seen.length, 3); assert.equal(seen[2].pending, false); assert.equal(seen[2].answer.checkedAt, 20);
  h.q.setRevision("r2", false); assert.equal(seen.length, 4, "a new revision notifies"); assert.equal(seen[3].answer.revision, "r1");
  h.q.setRevision("r2", true); assert.equal(seen.length, 5, "a change of replacingCurrent notifies"); assert.equal(seen[4].answer, null); }
// a changed configuration loses its answer and is checked again
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].resolve(base); await h.settle();
  h.q.setConfigs([{ id: "A", config: cfg("/m/other.gguf") }]); assert.equal(h.q.answer("A"), null);
  assert.equal(h.calls[1].config.model_path, "/m/other.gguf"); }
// an answer for the configuration an entry had when its check started is dropped
{ const h = harness(); h.q.setConfigs(entries("A"));
  h.q.setConfigs([{ id: "A", config: cfg("/m/other.gguf") }]); assert.equal(h.calls.length, 1, "the check in flight finishes first");
  h.calls[0].resolve(base); await h.settle(); assert.equal(h.q.answer("A"), null);
  assert.equal(h.calls[1].config.model_path, "/m/other.gguf"); h.calls[1].resolve(base); await h.settle();
  assert.equal(h.q.answer("A").check.outcome, "admit"); }
// a removed entry's check still counts as in flight
{ const h = harness(); h.q.setConfigs(entries("A")); h.q.setConfigs(entries("B"));
  let idle = false; h.q.idle().then(() => { idle = true; }); await h.settle();
  assert.equal(idle, false); assert.equal(h.calls.length, 1, "B waits for A's call to return");
  h.calls[0].resolve(base); await h.settle(); assert.equal(h.calls.length, 2); }
// a recheck made while that entry's check is in flight stays pending until its own answer
{ const h = harness(); h.q.setConfigs(entries("A")); h.q.recheck("A");
  h.calls[0].resolve(base); await h.settle(); assert.equal(h.q.pending("A"), true);
  h.calls[1].resolve(base); await h.settle(); assert.equal(h.q.pending("A"), false); }
// a recheck goes ahead of the queued entries
{ const h = harness(); h.q.setConfigs(entries("A", "B", "C")); h.q.recheck("C");
  h.calls[0].resolve(base); await h.settle(); assert.equal(h.calls[1].config.model_path, "/m/C.gguf"); }
// a transient retry waits while the queue is held
{ const h = harness(); h.q.setConfigs(entries("A")); const tr = { ...base, outcome: "refuse", transient: true, headline: "h" };
  h.calls[0].resolve(tr); await h.settle(); h.q.hold(true); h.fire(); assert.equal(h.calls.length, 1);
  h.q.hold(false); assert.equal(h.calls.length, 2); }
// unheld, idle resolves when the call in flight returns, even with entries still queued
{ const h = harness(); h.q.setConfigs(entries("A", "B")); const done = h.q.idle();
  h.calls[0].resolve(base); await done; assert.equal(h.calls.length, 2); }
// the 2 s retry the constraints fix
assert.equal(RECHECK_TRANSIENT_MS, 2000);
// an answer carries the revision its check started under, not the one current when it returns
{ const h = harness(); h.q.setRevision("r1", false); h.q.setConfigs(entries("A"));
  h.q.setRevision("r2", false); h.calls[0].resolve(base); await h.settle();
  assert.equal(h.q.answer("A").revision, "r1", "a check begun under r1 is never fresh under r2");
  h.calls[1].resolve(base); await h.settle(); assert.equal(h.q.answer("A").revision, "r2"); }
// a plain check in flight when a switch target appears is never stored as the preview answer
{ const h = harness(); h.q.setConfigs(entries("A"));
  h.q.setRevision("r2", true); h.calls[0].resolve(base); await h.settle();
  assert.equal(h.q.answer("A"), null, "the plain answer is dropped");
  assert.equal(h.calls[1].replacingCurrent, true); h.calls[1].resolve(base); await h.settle();
  assert.equal(h.q.answer("A").check.outcome, "admit", "the replacing answer is stored"); }
// while a switch target runs, an unchanged list keeps its preview answers and queues nothing
{ const h = harness(); h.q.setConfigs(entries("A")); h.calls[0].resolve(base); await h.settle();
  h.q.setRevision("r1", true); h.calls[1].resolve(base); await h.settle();
  let notes = 0; h.q.subscribe(() => { notes += 1; });
  h.q.setConfigs(entries("A")); await h.settle();
  assert.equal(h.calls.length, 2); assert.notEqual(h.q.answer("A"), null); assert.equal(notes, 0); }
// stop starts nothing more and drops the answer in flight
{ const h = harness(); h.q.setConfigs(entries("A", "B")); h.q.stop();
  h.calls[0].resolve(base); await h.settle(); assert.equal(h.calls.length, 1); assert.equal(h.q.answer("A"), null); }
console.log("check queue: ok");
