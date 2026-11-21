// Recheck triggers: the token poll stops when every provider answers no token, a key is
// reported only when it changes, and hardware and server revisions ignore what does not matter.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const calls = [];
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
  vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: entry })(module, module.exports, require);
  return module.exports;
}
globalThis.fixtureInvoke = async (command, args) => { calls.push({ command, args }); return { key: "", poll: false }; };

const { createRecheckPoller, createHardwareWatch, hardwareRevision, serverRevision, RECHECK_INTERVAL_MS, HARDWARE_INTERVAL_MS } = await load("src/lib/recheck.ts");
const { checkKey } = await load("src/lib/launchCheck.ts");
const { api } = await load("src/api/tauri.ts");
const settle = () => new Promise((resolve) => setImmediate(resolve));
function fakeTimers() {
  let queue = []; const delays = [];
  return { delays, pending: () => queue.length, set(run, ms) { delays.push(ms); const h = {}; queue.push([h, run]); return h; },
    clear(h) { queue = queue.filter(([x]) => x !== h); }, flush() { const due = queue; queue = []; for (const [, run] of due) run(); } };
}

// The IPC wrapper sends the command the Rust side registers.
await api.launchRecheck();
await api.getLaunchPolicyFeatures();
assert.deepEqual(calls.map((c) => c.command), ["launch_recheck", "get_launch_policy_features"]);

assert.ok(RECHECK_INTERVAL_MS >= 3000 && RECHECK_INTERVAL_MS <= 10000, "a bounded interval of a few seconds");
assert.ok(HARDWARE_INTERVAL_MS >= RECHECK_INTERVAL_MS);

{ // Free Herd: the first answer says there is nothing to poll, so it asks once and never again.
  const timers = fakeTimers(); const keys = []; let asks = 0;
  const poller = createRecheckPoller(async () => { asks++; return { key: "", poll: false }; }, (k) => keys.push(k), 5000, timers);
  poller.start(); await settle();
  assert.equal(asks, 1);
  assert.equal(timers.pending(), 0, "no further poll is scheduled");
  timers.flush(); await settle();
  assert.equal(asks, 1);
  assert.deepEqual(keys, [""]);
}
{ // With a token: poll on the interval, report a key only when it changes, stop when every answer is None.
  const timers = fakeTimers(); const keys = [];
  const answers = [{ key: "a", poll: true }, { key: "a", poll: true }, { key: "b", poll: true }, { key: "b", poll: false }];
  let asks = 0;
  const poller = createRecheckPoller(async () => answers[Math.min(asks++, answers.length - 1)], (k) => keys.push(k), 5000, timers);
  poller.start(); await settle();
  for (let i = 0; i < 5; i++) { timers.flush(); await settle(); }
  assert.equal(asks, 4, "polling stops once the answer says no provider has a token");
  assert.deepEqual(keys, ["a", "b"], "the key moves only when the token does");
  assert.ok(timers.delays.every((d) => d === 5000));
}
{ // A failed ask keeps the key; it asks again only if the last answer said to.
  const timers = fakeTimers(); const keys = [];
  const script = [async () => ({ key: "a", poll: true }), async () => { throw new Error("slow"); }, async () => ({ key: "a", poll: true })];
  let asks = 0;
  const poller = createRecheckPoller(() => script[Math.min(asks++, script.length - 1)](), (k) => keys.push(k), 5000, timers);
  poller.start(); await settle();
  timers.flush(); await settle();
  timers.flush(); await settle();
  assert.equal(asks, 3);
  assert.deepEqual(keys, ["a"], "a failure does not move the key");
  poller.stop();
  assert.equal(timers.pending(), 0, "stop cancels the next poll");
}
{ // Once polling stops, only a wake (the window regaining focus) asks again; a wake that finds a
  // token resumes the poll, and a wake while an ask is on its way asks nothing more.
  const timers = fakeTimers(); const keys = []; const polls = [];
  const script = [{ key: "a", poll: false }, { key: "b", poll: true }, { key: "b", poll: false }];
  let asks = 0; let release = null;
  const fetch = () => {
    const answer = script[Math.min(asks++, script.length - 1)];
    return asks === 2 ? new Promise((r) => { release = () => r(answer); }) : Promise.resolve(answer);
  };
  const poller = createRecheckPoller(fetch, (k) => keys.push(k), 5000, timers, (p) => polls.push(p));
  poller.start(); await settle();
  assert.equal(timers.pending(), 0, "no poll without a token");
  poller.wake(); poller.wake(); await settle();
  assert.equal(asks, 2, "a wake while one ask is on its way asks nothing more");
  release(); await settle();
  assert.deepEqual(keys, ["a", "b"], "a rebuilt engine or a new token found on focus moves the key");
  assert.equal(timers.pending(), 1, "a token resumes the poll");
  timers.flush(); await settle();
  assert.equal(timers.pending(), 0, "and it stops again once every answer is None");
  assert.deepEqual(polls, [true, false]);
  poller.wake(); await settle();
  assert.equal(asks, 4);
  poller.stop(); poller.wake(); await settle();
  assert.equal(asks, 4, "a stopped poller asks nothing");
  assert.equal(timers.pending(), 0);
}
{ // Stop drops an answer still on its way.
  const timers = fakeTimers(); const keys = []; let release;
  const poller = createRecheckPoller(() => new Promise((r) => { release = () => r({ key: "late", poll: true }); }), (k) => keys.push(k), 5000, timers);
  poller.start(); poller.stop(); release(); await settle();
  assert.deepEqual(keys, []);
  assert.equal(timers.pending(), 0);
}

const card = (free) => ({ index: 0, name: "Example GPU", uuid: "GPU-example", pci_bus_id: "00000000:01:00.0", driver_version: "1",
  memory_total_bytes: 8 * 1024 ** 3, memory_used_bytes: 0, memory_free_bytes: free, compute_capability: null });
const hardware = (free, gpus = [card(free)]) => ({ gpus, cpu_name: "Example CPU", platform_family: "x", os_name: "x", os_version: "1",
  memory_bandwidth: null, gpu_name: null, gpu_memory_bytes: null, gpu_gtt_bytes: null, gpu_integrated: null,
  total_memory_gb: 32, used_memory_gb: 32 - free / 1024 ** 3, free_memory_gb: free / 1024 ** 3, system_memory_gb: 32, gpu_carveout_gb: null, memory_pressure: "normal" });
assert.equal(hardwareRevision(hardware(1e9)), hardwareRevision(hardware(5e9)), "free memory does not move the hardware revision");
assert.notEqual(hardwareRevision(hardware(1e9)), hardwareRevision(hardware(1e9, [])), "a card that goes away does");
assert.notEqual(hardwareRevision(hardware(1e9)), hardwareRevision(hardware(1e9, [card(1e9), { ...card(1e9), uuid: "GPU-other" }])), "a new card does");
assert.equal(hardwareRevision(null), "");
assert.equal(serverRevision({ id: 3, phase: "starting" }), serverRevision({ id: 3, phase: "ready" }), "loading to ready is not a start or stop");
assert.notEqual(serverRevision({ id: 3, phase: "ready" }), serverRevision({ id: 3, phase: "stopped" }));
assert.notEqual(serverRevision({ id: 3, phase: "ready" }), serverRevision({ id: 4, phase: "ready" }));

{ // The hardware is read once, then on an interval only while polling, and on a wake.
  const timers = fakeTimers(); const revisions = []; let reads = 0; let free = 1e9; let cards = [card(1e9)];
  const watch = createHardwareWatch(async () => { reads++; return hardware(free, cards); }, (r) => revisions.push(r), 15000, timers);
  watch.start(); await settle();
  assert.equal(reads, 1);
  assert.equal(timers.pending(), 0, "no hardware poll while no provider answers a token");
  watch.setPolling(true);
  assert.equal(timers.pending(), 1);
  free = 3e9; timers.flush(); await settle();
  assert.equal(reads, 2);
  assert.equal(revisions.length, 1, "free memory alone reports nothing");
  assert.equal(timers.pending(), 1, "polling goes on while the recheck poll runs");
  watch.setPolling(false);
  assert.equal(timers.pending(), 0, "polling stops with the recheck poll");
  cards = [];
  watch.wake(); await settle();
  assert.equal(reads, 3);
  assert.equal(revisions.length, 2, "a card that went away is found on focus");
  watch.stop(); watch.setPolling(true); watch.wake(); timers.flush(); await settle();
  assert.equal(reads, 3, "a stopped watch reads nothing");
  assert.equal(timers.pending(), 0);
}

// The trigger revision joins the check key, so a moved token reruns the check for the same form.
const config = { model_path: "/m.gguf", host: "127.0.0.1", port: 8080 };
assert.equal(checkKey(config, "0:0|1:stopped|h|a"), checkKey(config, "0:0|1:stopped|h|a"));
assert.notEqual(checkKey(config, "0:0|1:stopped|h|a"), checkKey(config, "0:0|1:stopped|h|b"));
const hook = readFileSync(new URL("../src/components/useLaunchCheck.ts", import.meta.url), "utf8");
assert.match(hook, /const triggers = useRecheckRevision\(active\)/, "every launch check takes the recheck triggers");
assert.match(hook, /checkKey\(config, `\$\{revision\}\|\$\{triggers\}`, replacingCurrent\)/);
assert.match(hook, /if \(!active\) return;[\s\S]*?const poller = createRecheckPoller/, "polling runs only while a launch form is open");
assert.match(hook, /if \(key !== "" && !hardwareRead\) \{\s*hardwareRead = true;\s*hardwareWatch\.start\(\);/,
  "with no provider checking launches (an empty key) the hardware is not read");
assert.match(hook, /\(poll\) => hardwareWatch\.setPolling\(poll\)/, "the hardware is polled only while the recheck poll runs");
assert.match(hook, /window\.addEventListener\("focus", wake\)/, "focus asks again once polling has stopped");
assert.match(hook, /window\.removeEventListener\("focus", wake\);[\s\S]*poller\.stop\(\);\s*hardwareWatch\.stop\(\);/, "closing the form stops both");
console.log("recheck checks passed");
