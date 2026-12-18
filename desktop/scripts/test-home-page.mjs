// Home: the store's pages, the sidebar, what Home queues and when it checks again, the selection
// after a start, and Doctor's System section.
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
          contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {};",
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

const { useAppStore } = await load("src/store/appStore.ts");
useAppStore.getState().setPage("models");
assert.equal(useAppStore.getState().page, "home");
const { Sidebar } = await load("src/components/Sidebar.tsx");
const side = renderToStaticMarkup(createElement(Sidebar));
assert.deepEqual([...side.matchAll(/>(Home|Doctor|Settings|Dashboard|Models|Server|Presets)</g)].map((m) => m[1]), ["Home", "Doctor", "Settings"]);
// The sidebar shows the phase Home's card shows: stopped only when no server is starting, running or stopping.
// The sidebar and the store it reads come from one bundle.
assert.match(side, /Server stopped[\s\S]*Not listening/);
const sideBundle = await build({
  absWorkingDir: root, bundle: true, write: false, platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
  stdin: { contents: 'export { Sidebar } from "./src/components/Sidebar.tsx"; export { useAppStore } from "./src/store/appStore.ts";', resolveDir: root, loader: "ts" },
  plugins: [{ name: "stub-tauri-ipc", setup(builder) {
    builder.onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "fixture" }));
    builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({ contents: "export const invoke = async () => null; export const listen = async () => () => {};" }));
  } }],
});
const sideModule = { exports: {} };
vm.runInThisContext(`(function (module, exports, require) {${sideBundle.outputFiles[0].text}\n})`, { filename: "sidebar-entry.ts" })(sideModule, sideModule.exports, require);
const sideStore = sideModule.exports.useAppStore;
// A static render reads the initial state, so a patch goes there too.
const setSide = (patch) => { sideStore.setState(patch); Object.assign(sideStore.getInitialState(), patch); };
const sidebar = () => renderToStaticMarkup(createElement(sideModule.exports.Sidebar));
const sideServer = { id: 3, config: { model_path: "/m/a.gguf", host: "::1", port: 8099 }, pid: 42, stop_error: null };
setSide({ server: { ...sideServer, phase: "starting" }, serverStatus: { running: false, endpoint: "127.0.0.1:8080" } });
const starting = sidebar();
assert.match(starting, /bg-orange-400[\s\S]*text-orange-400[^>]*>Server starting<[\s\S]*\[::1\]:8099/);
assert.doesNotMatch(starting, /Server stopped|Not listening/);
setSide({ server: { ...sideServer, phase: "stopping" }, serverStatus: { running: true, endpoint: "[::1]:8099" } });
assert.match(sidebar(), />Server stopping</);
setSide({ server: { ...sideServer, phase: "ready" }, serverStatus: { running: true, endpoint: "127.0.0.1:8080" } });
assert.match(sidebar(), /text-cyan-400[^>]*>Server running<[\s\S]*\[::1\]:8099/, "Ion's ready server names its own endpoint, not a stale poll's");
setSide({ server: { id: 3, phase: "stopped", config: sideServer.config, pid: null, stop_error: null }, serverStatus: { running: true, endpoint: "127.0.0.1:8080", autostart: null } });
assert.match(sidebar(), /Server running<[\s\S]*127\.0\.0\.1:8080/, "another server shows the polled endpoint");
setSide({ server: { id: 3, phase: "stopped", config: null, pid: null, stop_error: null }, serverStatus: null });
assert.match(sidebar(), /Server stopped/);
const { queueEntries, homeRevision, serverKey, selectionAfter, previewing, signInShown, focusRechecks } = await load("src/pages/Home.tsx");
const cfg = (model) => ({ model_path: model, host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} });
const rows = [{ id: "model:/m/a.gguf", kind: "model", config: cfg("/m/a.gguf") }, { id: "setup:p1", kind: "setup", config: cfg("/m/a.gguf") }];
const card = { kind: "config", rowId: "model:/m/a.gguf", config: cfg("/m/a.gguf"), label: "Selected", setupName: null };
assert.deepEqual(queueEntries(card, rows, false).map((e) => e.id), ["top"], "free Ion checks only the top card");
assert.deepEqual(queueEntries(card, rows, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
assert.deepEqual(queueEntries({ kind: "running", owner: "managed", rowId: null }, rows, false), []);
// a switch candidate is a config card, so it has its "top" entry; whether it is checked as a replacement is the queue's revision flag
assert.deepEqual(queueEntries({ ...card, rowId: "setup:p1" }, rows, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
// a row on a missing or incomplete model file is not checked
const goneModel = { name: "/m/x.gguf", path: "/m/x.gguf", size_bytes: 0, context_length: null, incomplete: "model file not found" };
const withGone = [...rows, { id: "model:/m/x.gguf", kind: "model", model: goneModel, config: cfg("/m/x.gguf") }, { id: "setup:p9", kind: "setup", model: goneModel, config: cfg("/m/x.gguf") }];
assert.deepEqual(queueEntries(card, withGone, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
const stopped = { id: 0, phase: "stopped", config: null, pid: null };
// rows are previews only while a switch target runs; Ion's own slot server hides the sign-in server
const signInSeen = { endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" };
assert.equal(previewing(stopped, null), false, "an external server or an auto-start job is no switch target");
assert.equal(previewing(stopped, signInSeen), true);
assert.equal(previewing({ ...stopped, id: 2, phase: "ready" }, null), true);
assert.equal(signInShown({ ...stopped, id: 2, phase: "starting" }, signInSeen), null, "while Ion's own slot holds a server");
assert.deepEqual(signInShown(stopped, signInSeen), signInSeen);
// on focus: the top card and every row showing a setup problem are checked again; rows only with a provider
const setupAnswer = { check: null, error: "port taken", revision: "r1", transientSince: null, checkedAt: 1 };
const fitsAnswer = { check: { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] }, error: null, revision: "r1", transientSince: null, checkedAt: 1 };
const answers = { "model:/m/a.gguf": fitsAnswer, "setup:p1": setupAnswer };
const focusOpts = { checksLaunches: true, revision: "r1", now: 2 };
assert.deepEqual(focusRechecks((id) => answers[id] ?? null, rows, "setup", focusOpts), ["top", "setup:p1"]);
assert.deepEqual(focusRechecks((id) => answers[id] ?? null, rows, "fits", focusOpts), ["setup:p1"], "a row's setup problem is checked again on its own");
assert.deepEqual(focusRechecks((id) => answers[id] ?? null, rows, "setup", { ...focusOpts, checksLaunches: false }), ["top"], "free Ion checks no rows");
assert.equal(selectionAfter(stopped, { ...stopped, id: 4, phase: "starting" }, "setup:p1"), null, "a start clears the selection");
assert.equal(selectionAfter({ ...stopped, id: 4, phase: "ready" }, { ...stopped, id: 4, phase: "ready" }, "setup:p1"), "setup:p1", "a selection while a server runs stays");
assert.notEqual(homeRevision("k", 1, 1, "s"), homeRevision("k", 1, 2, "s"), "a Settings save checks again");
assert.notEqual(homeRevision("k", 1, 1, "s"), homeRevision("k", 2, 1, "s"), "a paths save checks again");
assert.notEqual(homeRevision("k", 1, 1, "s", [{ id: "p", name: "Before", ctx_size: 4096 }]),
  homeRevision("k", 1, 1, "s", [{ id: "p", name: "After", ctx_size: 4096 }]), "a preset rename rechecks display provenance");
assert.notEqual(homeRevision("k", 1, 1, "s", [{ id: "p", name: "P", ctx_size: 4096 }]),
  homeRevision("k", 1, 1, "s", [{ id: "p", name: "P", ctx_size: 8192 }]), "changed saved values recheck a last-used configuration even if its fields are unchanged");
// a sign-in server change checks again
const signIn = { endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" };
const external = { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: null };
assert.notEqual(serverKey(stopped, external, signIn), serverKey(stopped, external, null), "the sign-in server is recognised, or stops being");
assert.notEqual(serverKey(stopped, external, signIn), serverKey(stopped, external, { ...signIn, since: "8" }), "a restarted sign-in server checks again");
assert.notEqual(serverKey(stopped, external, null), serverKey(stopped, null, null), "a server Home does not manage starts or stops");
assert.notEqual(serverKey(stopped, null, null), serverKey({ ...stopped, id: 4, phase: "starting" }, null, null), "Ion's own server starts");
assert.notEqual(homeRevision("k", 1, 1, serverKey(stopped, external, signIn)), homeRevision("k", 1, 1, serverKey(stopped, null, null)));
const { SystemSection } = await load("src/pages/Doctor.tsx");
const hardware = { gpus: [], cpu_name: "Example CPU", platform_family: "windows", os_name: "Example OS", os_version: "1.0", memory_bandwidth: null, gpu_name: null, gpu_memory_bytes: null, gpu_gtt_bytes: null, gpu_integrated: null,
  total_memory_gb: 80, used_memory_gb: 20, free_memory_gb: 60, system_memory_gb: 64, gpu_carveout_gb: 16, memory_pressure: "normal" };
const system = renderToStaticMarkup(createElement(SystemSection, { hardware, engine: "llamacpp" }));
assert.match(system, />System</);
assert.match(system, /Example CPU/);
assert.match(system, /Example OS/);
assert.match(system, /16 GB GPU carve-out/);
assert.match(system, /64 GB system RAM \+ 16 GB GPU carve-out/);
assert.doesNotMatch(renderToStaticMarkup(createElement(SystemSection, { hardware: { ...hardware, gpu_carveout_gb: null }, engine: "llamacpp" })), /carve-out/,
  "no carve-out line where the system reserves none");

// Home's wiring: what it reads, how often, and what it hands its parts.
const { SIGN_IN_POLL_MS } = await load("src/pages/Home.tsx");
assert.equal(SIGN_IN_POLL_MS, 3000);
const home = read("../src/pages/Home.tsx");
assert.doesNotMatch(home, /setInterval/, "the sign-in poll waits for each answer before it asks again");
assert.match(home, /await readSignIn\(\);\s*if \(!cancelled\) timer = setTimeout\(\(\) => void poll\(\), SIGN_IN_POLL_MS\);/);
assert.match(home, /if \(request !== signInRequest\.current\) return;/, "an overtaken sign-in answer is dropped");
assert.equal(home.match(/loadControls\(/g)?.length, 1, "the controls are listed once");
assert.match(home, /<TopCardContainer[\s\S]*?groups=\{groups\}/, "the top card gets Home's controls, so it lists none itself");
assert.match(home, /badges=\{setupBadges\(rows, groups\)\}/);
assert.match(home, /api\.listAllModels\(\)/, "incomplete models are read too");
assert.match(home, /Promise\.allSettled\(\[api\.listModelCatalog\(\), api\.checkHfAuth\(\)\]\)[\s\S]*?\}, \[settingsRevision/, "the catalog and token state load on open and after a Settings save");
assert.match(home, /onSaved=\{\(\) => void reload\(\)\}/, "a start or a save reads the setups and the last used again");
assert.match(home, /onChanged=\{\(\) => void reload\(\)\}/);
assert.match(home, /useLayoutEffect\(\(\) => \{\s*queue\?\.setConfigs\(entriesRef\.current\);/, "the top entry changes before the new card is painted");
assert.match(home, /onPopOut=\{api\.openLogWindow\}/);
assert.match(home, /useLayoutEffect\(\(\) => \{\s*queue\?\.hold\(serverBusy\);\s*\}, \[queue, serverBusy\]\);[\s\S]*queue\?\.setRevision/,
  "a Home opened again during a Start holds its new queue, before any check is queued");
assert.match(home, /useState<string \| null>\(\(\) => restoredSelection\(useAppStore\.getState\(\)\.startOutcome\)\)/);
assert.match(home, /const autostart = serverDisplay\(server, status\) === "autostart" \|\| signIn !== null;/);
assert.match(home, /for \(const id of ids\) queue\.recheck\(id\);/, "a setup problem is checked again when the window regains focus");
const app = read("../src/App.tsx");
assert.match(app, /page === "home" && <Home \/>/);
assert.doesNotMatch(app, /Dashboard|Models|Presets|<Server/);
console.log("home page: ok");
