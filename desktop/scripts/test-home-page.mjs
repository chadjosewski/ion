// Home: the store's pages, the icon rail, what Home queues and when it checks again, the selection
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
const { IconRail } = await load("src/components/IconRail.tsx");
const rail = renderToStaticMarkup(createElement(IconRail));
assert.deepEqual([...rail.matchAll(/aria-label="([^"]*)"/g)].map((m) => m[1]), ["Home", "Doctor", "Settings"]);
assert.match(rail, /aria-current="page"/, "the open page is marked");
const { queueEntries, homeRevision, serverKey, selectionAfter, previewing, signInShown, focusRechecks } = await load("src/pages/Home.tsx");
const cfg = (model) => ({ model_path: model, host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} });
const rows = [{ id: "model:/m/a.gguf", kind: "model", config: cfg("/m/a.gguf") }, { id: "setup:p1", kind: "setup", config: cfg("/m/a.gguf") }];
const card = { kind: "config", rowId: "model:/m/a.gguf", config: cfg("/m/a.gguf"), label: "Selected", setupName: null };
assert.deepEqual(queueEntries(card, rows, false).map((e) => e.id), ["top"], "free ion checks only the top card");
assert.deepEqual(queueEntries(card, rows, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
assert.deepEqual(queueEntries({ kind: "running", owner: "managed", rowId: null }, rows, false), []);
// a switch candidate is a config card, so it has its "top" entry; whether it is checked as a replacement is the queue's revision flag
assert.deepEqual(queueEntries({ ...card, rowId: "setup:p1" }, rows, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
// a row on a missing or incomplete model file is not checked
const goneModel = { name: "/m/x.gguf", path: "/m/x.gguf", size_bytes: 0, context_length: null, incomplete: "model file not found" };
const withGone = [...rows, { id: "model:/m/x.gguf", kind: "model", model: goneModel, config: cfg("/m/x.gguf") }, { id: "setup:p9", kind: "setup", model: goneModel, config: cfg("/m/x.gguf") }];
assert.deepEqual(queueEntries(card, withGone, true).map((e) => e.id), ["top", "model:/m/a.gguf", "setup:p1"]);
const stopped = { id: 0, phase: "stopped", config: null, pid: null };
// rows are previews only while a switch target runs; ion's own slot server hides the sign-in server
const signInSeen = { endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" };
assert.equal(previewing(stopped, null), false, "an external server or an auto-start job is no switch target");
assert.equal(previewing(stopped, signInSeen), true);
assert.equal(previewing({ ...stopped, id: 2, phase: "ready" }, null), true);
assert.equal(signInShown({ ...stopped, id: 2, phase: "starting" }, signInSeen), null, "while ion's own slot holds a server");
assert.deepEqual(signInShown(stopped, signInSeen), signInSeen);
// on focus: the top card and every row showing a setup problem are checked again; rows only with a provider
const setupAnswer = { check: null, error: "port taken", revision: "r1", transientSince: null, checkedAt: 1 };
const fitsAnswer = { check: { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] }, error: null, revision: "r1", transientSince: null, checkedAt: 1 };
const answers = { "model:/m/a.gguf": fitsAnswer, "setup:p1": setupAnswer };
const focusOpts = { checksLaunches: true, revision: "r1", now: 2 };
assert.deepEqual(focusRechecks((id) => answers[id] ?? null, rows, "setup", focusOpts), ["top", "setup:p1"]);
assert.deepEqual(focusRechecks((id) => answers[id] ?? null, rows, "fits", focusOpts), ["setup:p1"], "a row's setup problem is checked again on its own");
assert.deepEqual(focusRechecks((id) => answers[id] ?? null, rows, "setup", { ...focusOpts, checksLaunches: false }), ["top"], "free ion checks no rows");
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
assert.notEqual(serverKey(stopped, null, null), serverKey({ ...stopped, id: 4, phase: "starting" }, null, null), "ion's own server starts");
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
// The server panel shows the download form after + Download, until its Close, a row chosen in the
// list, or anything the panel must ask about: a delete's confirmation, a click waiting on unsaved
// changes. The row's content stays mounted under the form, so its drafts and a Start under way keep.
const { shownPanel } = await load("src/pages/Home.tsx");
assert.equal(shownPanel("download", false), "download");
assert.equal(shownPanel("download", true), "row", "the panel's question shows over the form");
assert.equal(shownPanel("row", false), "row");
assert.match(home, /const leave = \(to: Leave\) => \{\s*setPanelMode\("row"\);/, "a row chosen in the list shows its content");
assert.match(home, /<div hidden=\{panelMode === "download"\}[^>]*>\s*<TopCardContainer/, "the row's content stays mounted under the form");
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
// Home stays mounted, hidden while another page shows (src/home-kept.test.tsx renders it).
assert.match(app, /<div data-page="home" hidden=\{page !== "home"\}[^>]*>\s*<Home \/>/);
assert.doesNotMatch(app, /Dashboard|Models|Presets|<Server/);
assert.doesNotMatch(app, /overflow-y-auto/, "no page scrolls");
console.log("home page: ok");

// Home lays out resizable panes: the server panel over the log on the left, Your models the full height on
// the right; no collapsing models, no scrolling wrappers (src/home-panes.test.tsx renders them)
const homePanes = read("../src/pages/Home.tsx");
assert.match(homePanes, /<Splitter id="home-log" direction="column" fixed="b" defaultSize=\{260\} minA=\{serverPanelMin\} minB=\{32\} collapsedB=\{!logOpen\}>/);
assert.match(homePanes, /<Splitter id="home-main" direction="row" defaultSize=\{1100\} minA=\{560\} minB=\{300\}>/);
assert.doesNotMatch(homePanes, /modelsCollapsed/);
assert.doesNotMatch(homePanes, /max-h-\[60%\]/);
assert.doesNotMatch(homePanes, /HardwareLine/);
assert.doesNotMatch(homePanes, /overflow-(?:y-|x-)?(?:auto|scroll)/, "Home's pane wrappers do not scroll");

// The window's minimum holds the server panel's budget in a short window over the log's 32 px title
// bar: status bar 37, Home's vertical padding 24 and the 4 px divider; and the 560 px panel beside the
// 300 px models pane: rail 48, Home's horizontal padding 32 and the divider. A window is short until
// it holds the taller budget over a 120 px log.
const topRowMin = Number(/export const TOP_ROW_MIN = (\d+);/.exec(homePanes)?.[1]);
const mainWindow = JSON.parse(read("../src-tauri/tauri.conf.json")).app.windows[0];
assert.equal(mainWindow.minHeight, 37 + 24 + topRowMin + 4 + 32, `minHeight ${mainWindow.minHeight} is the server panel ${topRowMin} over the log's title bar`);
assert.equal(mainWindow.minHeight, 696, "the floor is 696 px high");
const topRowTall = Number(/export const TOP_ROW_TALL = (\d+);/.exec(homePanes)?.[1]);
const shortBelow = Number(/export const SHORT_WINDOW = "\(max-height: ([\d.]+)px\)";/.exec(read("../src/lib/shortWindow.ts"))?.[1]);
assert.equal(Math.ceil(shortBelow), 37 + 24 + topRowTall + 4 + 120, `a window under ${shortBelow} px cannot hold the server panel's ${topRowTall} over a 120 px log`);
assert.ok(mainWindow.minHeight < 1000, `minHeight ${mainWindow.minHeight} is under the 1000 px the app is designed at`);
assert.ok(mainWindow.minWidth >= 48 + 32 + 560 + 4 + 300, `minWidth ${mainWindow.minWidth} holds the 560 px panel and the 300 px models pane`);
assert.ok(mainWindow.width >= mainWindow.minWidth && mainWindow.height >= mainWindow.minHeight, "the default size is not below the minimum");
// The default size is the design size, 1840 x 1000; on a smaller screen lib.rs maximizes the window.
assert.equal(mainWindow.width, 1840, "the window opens at the 1840 px design width");
assert.equal(mainWindow.height, 1000, "the window opens at the 1000 px design height");
assert.equal(mainWindow.minWidth, 1100, "the floor is 1100 px wide");
// lib.rs decides whether to maximize from the same design size, then shows the window it created
// hidden and centred, so it never opens past the screen's edge.
const designSize = /const DESIGN_SIZE: \(f64, f64\) = \(([\d.]+), ([\d.]+)\);/.exec(read("../src-tauri/src/lib.rs"));
assert.ok(designSize, "lib.rs declares DESIGN_SIZE");
assert.deepEqual([Number(designSize[1]), Number(designSize[2])], [mainWindow.width, mainWindow.height], "lib.rs DESIGN_SIZE is tauri.conf.json's window size");
assert.equal(mainWindow.center, true, "the window opens centred");
assert.equal(mainWindow.visible, false, "the window is created hidden and shown once the maximize decision is made");
// A window created hidden that lib.rs cannot find by its label never shows: the label lib.rs looks
// up is the config's (Tauri's default "main" when the config names none).
const mainLabel = /const MAIN_WINDOW: &str = "([^"]+)";/.exec(read("../src-tauri/src/lib.rs"));
assert.ok(mainLabel, "lib.rs names the window it shows");
assert.equal(mainLabel[1], mainWindow.label ?? "main", "lib.rs shows the window tauri.conf.json creates hidden");
console.log("home window floor: ok");
