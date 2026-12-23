// Home's top card: what Start will launch or what runs, its check line, the switch candidate,
// the running server's chat controls, neutral marks for an admitted decision, and the exit view.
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

// The container and the store it reads come from one bundle, built from an entry written here;
// otherwise as `load`.
async function loadTogether(source) {
  const result = await build({
    absWorkingDir: root, stdin: { contents: source, resolveDir: root, loader: "ts" }, bundle: true, write: false,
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
  vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: "top-card-entry.ts" })(module, module.exports, require);
  return module.exports;
}

const { TopCardView, cardGate } = await load("src/components/home/TopCard.tsx");
const { exitView } = await load("src/components/home/StartProgress.tsx");
const { LlamaOptionsFields } = await load("src/components/LlamaOptionsFields.tsx");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const cfg = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const card = { kind: "config", rowId: "setup:p1", config: cfg, label: "Last used", setupName: "Long context" };
const view = (kind, extra = {}) => ({ kind, text: "", context: 32768, rechecking: false, pending: false, checkedAt: null, ...extra });
const fields = { basics: createElement("div", null, "BASICS"), runtime: createElement("div", null, "RUNTIME"), generation: createElement("div", null, "GENERATION"), placement: createElement("div", null, "PLACEMENT") };
const props = (extra = {}) => ({ card, kind: "preset", view: view("fits"), decision: null, canStart: true, format: "GGUF", badge: null, fields, tab: "basics", onTab() {}, menu: [], running: null, switchCheck: null, stopping: null, previous: null,
  onStart() {}, onStop() {}, onRecheck() {}, onAction() {}, onStartPrevious() {}, onUpdate() {}, onCreate() {}, onCopyKey() {}, onClearSelection() {}, ...extra });
const html = (extra) => renderToStaticMarkup(createElement(TopCardView, props(extra)));
const startButton = (markup) => markup.match(/<button[^>]*>(?:Start server|Switch to this|Checking…|Switching…)<\/button>/)?.[0] ?? null;
// The server panel: a kind label, the fit line, then tabs; Live only while the panel shows the running server.
const { serverTabs } = await load("src/components/home/TopCard.tsx");
assert.deepEqual(serverTabs("llamacpp", false), ["basics", "runtime", "generation", "placement", "fit"]);
assert.deepEqual(serverTabs("llamacpp", true), ["live", "basics", "runtime", "generation", "placement", "fit"]);
assert.deepEqual(serverTabs("mlx", false), ["basics", "runtime", "generation", "fit"]);
assert.equal(serverTabs("mlx", true)[0], "live");
assert.match(html(), /role="tablist"/);
assert.match(html(), />Basics<[\s\S]*>Runtime<[\s\S]*>Generation<[\s\S]*>Placement<[\s\S]*>Fit check</);
assert.doesNotMatch(html({ format: "MLX" }), />Placement</, "MLX has no placement tab");
assert.match(html(), />PRESET</, "a setup row's panel says PRESET");
const modelCard = { ...card, rowId: "model:/m/a.gguf", setupName: null };
assert.match(html({ card: modelCard, kind: "model" }), />MODEL</, "a model row's panel says MODEL");
assert.doesNotMatch(html({ card: modelCard, kind: "model" }), />PRESET</);
// Saving names where it goes: a preset's Save to "name" and Save as new…, a model's Save as preset…
{ const coding = html({ card: { ...card, setupName: "coding-32k" } });
  assert.match(coding, /<button[^>]*>Save to &quot;coding-32k&quot;<\/button>/);
  assert.match(coding, /<button[^>]*>Save as new…<\/button>/);
  assert.doesNotMatch(coding, /Save as preset…/);
  const modelSaves = html({ card: modelCard, kind: "model" });
  assert.match(modelSaves, /<button[^>]*>Save as preset…<\/button>/);
  assert.doesNotMatch(modelSaves, /Save to |Save as new…/);
  assert.doesNotMatch(html({ canSave: false }), /<button(?![^>]*disabled)[^>]*>Save (?:to|as)/, "an invalid field or a refusal disables every save");
  // the unsaved changes, on one line of the header
  // an orange count that never shrinks, then the changed fields, cut short and whole on focus
  assert.match(html({ unsaved: ["Context size", "Temperature"] }), /<span data-unsaved-count="true" title="2 unsaved changes: Context size, Temperature" class="[^"]*shrink-0 whitespace-nowrap[^"]*text-orange-300[^"]*">2 unsaved<\/span><span data-unsaved[^>]*><span[^>]*title="2 unsaved changes: Context size, Temperature"[^>]*text-orange-300[^>]*>Context size, Temperature<\/span><\/span>/);
  assert.match(html({ unsaved: ["Context size"] }), />1 unsaved<\/span><span data-unsaved[^>]*><span[^>]*title="1 unsaved change: Context size"[^>]*>Context size</);
  assert.doesNotMatch(html({ unsaved: [] }), /unsaved/); }
assert.doesNotMatch(html(), /<details/, "no collapsible sections");
assert.match(html(), /BASICS/);
assert.doesNotMatch(html(), /GENERATION|PLACEMENT/, "a tab's content mounts when it first opens");
assert.match(html(), /<div inert="" data-tab="runtime" class="[^"]*\binvisible absolute\b[^"]*">[\s\S]*RUNTIME/, "Runtime is laid out unseen from the start: the log may come up to its bottom");
assert.match(html({ tab: "runtime" }), /RUNTIME/);
assert.match(html({ tab: "placement", format: "MLX" }), /BASICS/, "a tab the engine lacks shows the first tab");
assert.doesNotMatch(html(), /aria-haspopup="menu"/, "no ⋯ menu without items");
assert.match(html({ menu: [{ id: "rename", label: "Rename", onSelect() {} }] }), /aria-haspopup="menu"/);
// the header's actions: Open chat, Copy API key and Stop on the running server; Switch to this on another row while it runs
const managed = { owner: "managed", model: "a.gguf", endpoint: "127.0.0.1:8080", context: 16384, engine: "llamacpp", keyStatus: null, phase: "ready" };
const runningPanel = html({ card: { kind: "running", owner: "managed", rowId: "setup:p1" }, running: managed, tab: "live", live: createElement("div", null, "LIVE") });
assert.match(runningPanel, /Open chat[\s\S]*Copy API key[\s\S]*<button[^>]*>Stop<\/button>/);
assert.match(runningPanel, />Live<[\s\S]*LIVE/);
assert.match(html({ card: { kind: "running", owner: "managed", rowId: "setup:p1" }, running: managed, tab: "basics", live: "LIVE" }), /aria-selected="true"[^>]*>Live</, "the running card has no fields: Live shows");
assert.doesNotMatch(html({ card: { kind: "running", owner: "managed", rowId: "setup:p1" }, running: managed }), /role="tablist"/, "no live content, no tabs");
assert.match(html({ running: managed }), /<button[^>]*>Switch to this<\/button>/);
assert.doesNotMatch(html({ running: managed }), /Start server/);
// a value invalid in a hidden panel or control row marks the picker option that holds it
{ const controlsFit = html({ tab: "fit", controls: createElement("div", null, "CONTROLS"), controlsInvalid: true, restart: createElement("div", null, "RESTART") });
  assert.match(controlsFit, /<option value="1">Panel 2 of 2: Launch policy controls · invalid value<\/option>/);
  const { ExtensionControlsView: Controls } = await load("src/components/ExtensionControls.tsx");
  const many = [{ extension_id: "example.policy", problem: null, controls: ["a", "b", "c", "d"].map((key) => ({ key, label: key, help: "", kind: { type: "integer", min: 0, max: 9 }, default: null, restart: "next_request", provenance: null })) }];
  const rows = renderToStaticMarkup(createElement(Controls, { bounded: true, groups: many, values: {}, onChange() {}, onValidity() {}, invalid: new Set(["ext:example.policy/d"]) }));
  assert.match(rows, /<option value="0" selected="">Controls 1–3 of 4: example\.policy<\/option><option value="1">Control 4 of 4: example\.policy · invalid value<\/option>/);
  // a long preset name is cut short on its button, and whole in its title
  assert.match(html({ card: { ...card, setupName: "a very long preset name for coding" }, unsaved: ["Context size"] }), /<button type="button" title="Save to &quot;a very long preset name for coding&quot;"[^>]*max-w-\[10rem\] truncate[^>]*>/);
  // Save to "name" waits for a change to save: with none it is disabled.
  assert.match(html({ card: { ...card, setupName: "coding" } }), /<button type="button" disabled=""[^>]*title="Save to &quot;coding&quot;"/); }
// the running row's tabs stay editable: its fields and Fit check beside Live, and its save buttons beside Open chat, Copy API key and Stop
{ const editable = html({ card: { kind: "running", owner: "managed", rowId: "setup:p1", config: cfg, setupName: "Long context" }, running: managed, tab: "basics", live: "LIVE",
    unsaved: ["Context size"] });
  assert.match(editable, />Live<[\s\S]*>Basics<[\s\S]*>Fit check</);
  assert.match(editable, /BASICS/);
  assert.match(editable, /Open chat[\s\S]*Copy API key[\s\S]*>Stop<\/button>[\s\S]*>Save to &quot;Long context&quot;<\/button>[\s\S]*>Save as new…<\/button>/);
  assert.match(editable, />1 unsaved<\/span><span data-unsaved[^>]*><span[^>]*title="1 unsaved change: Context size"[^>]*>Context size</);
  assert.doesNotMatch(editable, /Start server|Switch to this/);
  // above full tabs, a stop and the key's status are notice lines; the stop's panel is one of Fit check's
  const stop = { source: "ion", headline: "Example stop.", findings: [], working: [], immediate: false };
  const editableCard = { kind: "running", owner: "sign_in", rowId: "setup:p1", config: cfg, setupName: "Long context" };
  const stopped = html({ card: editableCard, running: { ...managed, owner: "sign_in", phase: null, keyStatus: { status: "copied" } }, stopReason: stop, tab: "basics" });
  assert.match(stopped, /<div data-notice="policy-stop"[^>]*>[\s\S]*?Example stop\.[\s\S]*?<button[^>]*>1 more<\/button>/);
  assert.doesNotMatch(stopped, /data-decision-panel|<p role="status"/, "no block above the tabs");
  const stoppedFit = html({ card: editableCard, running: { ...managed, owner: "sign_in", phase: null }, stopReason: stop, tab: "fit" });
  assert.match(stoppedFit, /data-tab="fit"[\s\S]*Example stop\./);
  // the running card's address and owner lines are one line each, whole on focus
  const lines = html({ card: editableCard, running: { ...managed, owner: "sign_in", phase: null } });
  assert.match(lines, /<span[^>]*data-full-text[^>]*title="127\.0\.0\.1:8080 · context 16,384"[^>]*block truncate/);
  assert.match(lines, /<span[^>]*data-full-text[^>]*title="Started by ion(?:'|&#x27;)s sign-in task"[^>]*block truncate/);
  // MLX: on a running card with tabs, the chat client connection is a Fit check panel, so it adds no
  // height above the tabs; its button stays the one line above them. A running card without tabs keeps it inline.
  const mlx = { ...managed, engine: "mlx" };
  const mlxCard = { kind: "running", owner: "managed", rowId: "setup:p1", config: cfg, setupName: "Long context" };
  // Its button shows the details there (each click shows them again), so it is not a disclosure.
  const closed = html({ card: mlxCard, running: mlx, format: "MLX", tab: "basics" });
  assert.match(closed, /<button type="button" aria-controls="running-chat-connection"[^>]*>Connect a chat client<\/button>/);
  assert.doesNotMatch(closed, /aria-expanded="(?:true|false)"[^>]*>Connect a chat client/);
  assert.doesNotMatch(html({ card: mlxCard, running: mlx, format: "MLX", tab: "fit", restart: "RESTART" }), /Chat client connection/, "before a click: no panel");
  const opened = html({ card: mlxCard, running: mlx, format: "MLX", tab: "fit", restart: "RESTART", chatShown: 1 });
  assert.match(opened, /<option value="0">Panel 1 of 2: If you restart the server now<\/option><option value="1" selected="">Panel 2 of 2: Chat client connection<\/option>/,
    "the details follow the restart preview, and a click shows them");
  assert.match(read("../src/components/home/TopCard.tsx"), /hasFit \? <MlxChatButton[\s\S]*?: <MlxChatConnection className="shrink-0" \/>/, "the running card without tabs keeps the inline disclosure"); }
const external = html({ card: { kind: "running", owner: "external", rowId: null }, running: { ...managed, owner: "external", phase: null } });
assert.doesNotMatch(external, />Stop<|Copy API key/, "a server ion does not manage has no Stop and no Copy");
assert.doesNotMatch(read("../src/components/home/TopCard.tsx"), /overflow-(?:y-|x-)?(?:auto|scroll)/, "the server panel never scrolls");
const disabled = / disabled=""/;
assert.match(html(), /Fits · context 32,768/);
assert.doesNotMatch(startButton(html()), disabled);
assert.match(html(), /Long context/, "the card names its setup");
assert.match(html(), /GGUF/);
// The recheck label has a fixed slot on the check line, so Check again and the time never move when it appears.
const slot = (markup) => markup.match(/<span[^>]*data-recheck-slot[^>]*>([^<]*)<\/span>/);
assert.equal(slot(html())[1], "", "an idle slot stays empty");
assert.equal(slot(html({ view: view("fits", { rechecking: true }) }))[1], "rechecking");
assert.equal(slot(html())[0].replace(/>[^<]*</, "><"), slot(html({ view: view("fits", { rechecking: true }) }))[0].replace(/>[^<]*</, "><"), "the slot is the same element either way");
assert.equal(slot(html({ view: view("fits", { rechecking: true }), switchCheck: { headline: "Still checking." } }))?.[1] ?? "", "", "a switch's own check never shows the label");
assert.equal(slot(html({ view: view("checking", { rechecking: true }), canStart: false }))?.[1] ?? "", "", "a checking card never shows the label");
assert.match(slot(html())[0], /aria-live="polite"/, "the top card announces a recheck");
assert.match(startButton(html({ view: view("checking"), canStart: false })), / disabled=""[^>]*>Checking…/);
assert.match(html({ view: view("checking", { text: "Checked 7.4 GB of 18.6 GB so far." }), canStart: false }), /Checked 7\.4 GB of 18\.6 GB so far\./, "a checking card shows the provider's progress");
assert.equal(startButton(html({ view: view("not_measured") })), null);
assert.match(html({ view: view("not_measured") }), /Measure this model/);
assert.match(startButton(html({ canStart: false })), disabled, "a kept answer never enables Start");
// a switch's own transient check, and its give-up
assert.match(html({ switchCheck: { headline: "Still checking." } }), /Still checking\./);
assert.match(startButton(html({ switchCheck: { headline: "Still checking." } })), / disabled=""[^>]*>Checking…/);
assert.match(html({ view: view("cant_check", { text: "Still checking." }), canStart: false }), /Couldn(?:'|&#x27;)t check: Still checking\.[\s\S]*Try again/);
// an Options edit not yet checked never enables Start
assert.deepEqual([cardGate(view("fits"), true, true).view.kind, cardGate(view("fits"), true, true).canStart], ["checking", false]);
assert.deepEqual(cardGate(view("fits"), true, false), { view: view("fits"), canStart: true });
const refusal = { ...base, outcome: "refuse", headline: "Needs more memory.", actions: [{ label: "Use 8,192 tokens and recheck", patch: [{ field: "ctx_size", value: 8192 }] }] };
assert.match(html({ view: view("doesnt_fit"), decision: refusal, canStart: false, tab: "fit" }), /<button[^>]*>Use 8,192 tokens and recheck<\/button>/, "a refusal's actions are buttons");
assert.match(html({ view: view("doesnt_fit", { text: "Needs more memory." }), decision: refusal, canStart: false }), /✕ Doesn(?:'|&#x27;)t fit: Needs more memory\./, "off Fit check, the fit line carries the refusal's text");
assert.match(html({ view: view("fits", { pending: true }) }), /Checking again…/);
assert.match(html({ view: view("fits", { checkedAt: Date.UTC(2026, 10, 25, 12, 0, 5) }) }), /Checked \d\d:\d\d:\d\d/);
assert.match(html({ badge: "Bold" }), /<span data-badge[^>]*>Bold<\/span>/);
assert.doesNotMatch(html({ view: view("doesnt_fit"), badge: null }), /data-badge/);
assert.match(html({ view: view("doesnt_fit"), badge: "Bold" }), /data-badge/, "the badge does not depend on the row state");
const running = { owner: "managed", model: "a.gguf", endpoint: "127.0.0.1:8080", context: 16384, engine: "llamacpp", keyStatus: null };
const runningCard = { kind: "running", owner: "managed", rowId: "setup:p1" };
// a selection while ion's own server runs: the running server stays shown with Stop, and Start is the switch
const candidate = html({ running });
assert.match(candidate, /Running: a\.gguf · 127\.0\.0\.1:8080/);
assert.match(candidate, /<button[^>]*>Stop<\/button>/);
assert.doesNotMatch(startButton(candidate), disabled);
assert.match(candidate, /if you switch/);
assert.match(candidate, /Back to the running server/);
assert.doesNotMatch(html({ running: { ...running, owner: "autostart" } }), /if you switch/, "an auto-start job Home cannot switch from makes no switch");
assert.doesNotMatch(html({ running: { ...running, owner: "external" } }), /if you switch/);
assert.match(html({ running: { ...running, owner: "sign_in" } }), /if you switch/, "the recognised sign-in server is a switch target");
// while a switch stops the running server, the card says so and Start waits
assert.match(html({ running: { ...running, owner: "sign_in" }, stopping: "Stopping the sign-in server…" }), /Stopping the sign-in server…/);
assert.match(startButton(html({ running: { ...running, owner: "sign_in" }, stopping: "Stopping the sign-in server…" })), / disabled=""[^>]*>Switching…/);
// a refused switch preview says that it concerns a restart; a plain refusal carries no such label
const { RESTART_CONTEXT } = await load("src/components/DecisionPanel.tsx");
assert.match(html({ running, view: view("doesnt_fit"), decision: refusal, canStart: false, context: RESTART_CONTEXT, tab: "fit" }), new RegExp(`${RESTART_CONTEXT}[\\s\\S]*Needs more memory\\.`));
assert.doesNotMatch(html({ view: view("doesnt_fit"), decision: refusal, canStart: false }), new RegExp(RESTART_CONTEXT));
const signInCard = { kind: "running", owner: "sign_in", rowId: "setup:p1" };
const signInRunning = { ...running, owner: "sign_in", context: null };
assert.match(html({ card: signInCard, running: signInRunning }), /Started by ion(?:'|&#x27;)s sign-in task/, "the owner line names ion's sign-in task");
assert.match(html({ card: signInCard, running: signInRunning }), /<button[^>]*>Stop<\/button>/, "the sign-in server's stop button reads Stop");
assert.doesNotMatch(html({ card: signInCard, running: signInRunning, view: view("fits", { context: null }) }), /context \d/, "the sign-in task's server has no launch record, so no context");
assert.match(html({ running: signInRunning }), /<button[^>]*>Stop<\/button>/, "the switch candidate's running line has Stop too");
assert.match(read("../src/components/home/TopCard.tsx"), /stopSignInServer\(/, "Stop on a sign-in server ends the task");
assert.match(html({ card: runningCard, running }), /Stop[\s\S]*127\.0\.0\.1:8080|127\.0\.0\.1:8080[\s\S]*Stop/);
assert.match(html({ card: runningCard, running }), /context 16,384/, "values from the running server's launch record");
assert.match(html({ card: runningCard, running }), /Open chat/);
// ion's own server is Running only once it is ready: while it loads or stops the header says so and Open chat waits
const loading = html({ card: runningCard, running: { ...running, phase: "starting" } });
assert.match(loading, />Starting</);
assert.doesNotMatch(loading, />Running<|Open chat|Copy API key/);
assert.match(html({ card: runningCard, running: { ...running, phase: "stopping" } }), />Stopping</);
// readiness checks that ended without an answer: the header says so with no spinner, Retry stands beside Stop,
// and Open chat still waits
{
  const unknown = html({ card: runningCard, running: { ...running, phase: "starting", readiness: "deadline" }, onRetry() {} });
  assert.match(unknown, /<span aria-hidden="true" class="w-2 h-2 rounded-full bg-orange-400"><\/span>Readiness unknown</);
  assert.doesNotMatch(unknown, />Starting<|animate-pulse|Open chat|Copy API key|>Running</);
  assert.match(unknown, /<button[^>]*>Retry<\/button><button[^>]*>Stop<\/button>/);
  assert.match(html({ card: runningCard, running: { ...running, phase: "starting", readiness: "deadline" }, onRetry() {}, retrying: true }), /<button[^>]*disabled=""[^>]*>Retry</, "Retry waits while one runs");
  assert.doesNotMatch(html({ card: runningCard, running: { ...running, phase: "starting" }, onRetry() {} }), />Retry</, "no Retry while checks run");
  assert.match(html({ running: { ...running, phase: "starting", readiness: "deadline" } }), /class="text-orange-300[^"]*"[^>]*>Readiness unknown: a\.gguf · 127\.0\.0\.1:8080/, "the strip above another card says so, in orange");
  assert.match(html({ running: { ...running, phase: "ready" } }), /class="text-cyan-300[^"]*"[^>]*>Running: a\.gguf/, "a running server's strip stays cyan");
}
assert.match(html({ card: runningCard, running: { ...running, phase: "ready" } }), />Running<[\s\S]*Open chat/);
assert.match(html({ card: runningCard, running: { ...running, owner: "sign_in", phase: null } }), />Running<[\s\S]*Open chat/, "a server outside the slot is running");
assert.match(html({ card: runningCard, running }), /Copy API key/);
assert.doesNotMatch(html({ card: runningCard, running: { ...running, engine: "mlx" } }), /Open chat|Copy API key/);
// a server bound to a LAN address is one the backend opener refuses: its address is shown to open by hand
const lan = html({ card: runningCard, running: { ...running, endpoint: "192.0.2.20:8080" } });
assert.doesNotMatch(lan, />Open chat</, "no Open chat button for a LAN bind");
assert.match(lan, /only on a loopback address[\s\S]*http:\/\/192\.0\.2\.20:8080\/[\s\S]*in your browser/);
// Open chat's failure is the card's error notice (one line, whole in Fit check), not a block in the header
assert.match(read("../src/components/home/TopCard.tsx"), /<OpenChatButton [^>]*onError=\{onChatError\}/);
assert.match(read("../src/components/home/TopCard.tsx"), /onChatError=\{\(message\) => setError\(message\)\}/);
// held to three lines in the header, whole on focus
assert.match(lan, /<span[^>]*data-full-text[^>]*title="ion opens the chat page only on a loopback address\. Open http:\/\/192\.0\.2\.20:8080\/ in your browser\."[^>]*line-clamp-3/);
assert.match(html({ card: runningCard, running: { ...running, endpoint: "0.0.0.0:8080" } }), />Open chat</, "a wildcard bind opens on loopback");
// chatUrl's outputs are the loopback URLs the backend's allowlist accepts (open_url.rs tests)
const { chatUrl, opensInIon } = await load("src/components/OpenChatButton.tsx");
for (const [endpoint, url] of [
  ["127.0.0.1:8080", "http://127.0.0.1:8080/"], ["0.0.0.0:8080", "http://127.0.0.1:8080/"],
  ["[::]:8080", "http://localhost:8080/"], ["[::1]:8080", "http://localhost:8080/"],
  ["localhost:9000", "http://localhost:9000/"], ["192.0.2.20:8080", "http://192.0.2.20:8080/"],
]) assert.equal(chatUrl(endpoint), url, endpoint);
for (const url of ["http://127.0.0.1:8080/", "http://127.2.3.4:9000/", "http://localhost:8080/", "http://[::1]:8080/"]) assert.ok(opensInIon(url), url);
for (const url of ["http://192.0.2.20:8080/", "http://10.0.0.5/", "http://example.test:8080/"]) assert.ok(!opensInIon(url), url);
assert.throws(() => chatUrl("127.0.0.1:8080/x"));
assert.match(read("../src/components/OpenChatButton.tsx"), /api\.openExternalUrl\(chatUrl\(endpoint\)\)/, "Open chat opens chatUrl's output");
assert.match(html({ card: runningCard, running: { ...running, keyStatus: { status: "own_key" } } }), /passes its own API key option/);
assert.match(html({ previous: cfg, view: view("doesnt_fit"), decision: refusal, canStart: false }), /Start the previous configuration/);
// neutral marks for an admitted decision, on Basics
const options = { ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null };
const marked = createElement(LlamaOptionsFields, { options, onChange() {}, onValidity() {}, note: "", marks: { ctx_size: "Chosen automatically: 32,768 tokens fit." }, hints: {}, tone: "note" });
const open = html({ fields: { ...fields, basics: marked }, decision: { ...base, findings: [{ field: "ctx_size", value: "32768", provenance: null, limit: null, text: "Chosen automatically: 32,768 tokens fit." }] } });
assert.match(open, /Chosen automatically: 32,768 tokens fit\./);
assert.doesNotMatch(open, /rose-/);
assert.doesNotMatch(open, /aria-invalid="true"/);
const { ExtensionControlsView } = await load("src/components/ExtensionControls.tsx");
const control = (key, kind) => ({ key, label: key, help: "", kind, default: null, restart: "next_request", provenance: null });
const groups = [{ extension_id: "example.policy", problem: null, controls: [control("level", { type: "integer", min: 0, max: 9 }), control("flavor", { type: "choice", options: [{ value: "plain", label: "Plain" }] })] }];
const extensionMarks = { "extensions/example.policy/level": "Chosen automatically.", "extensions/example.policy/flavor": "Chosen automatically." };
const noted = renderToStaticMarkup(createElement(ExtensionControlsView, { groups, values: {}, onChange() {}, onValidity() {}, marks: extensionMarks, tone: "note" }));
assert.equal(noted.split("Chosen automatically.").length - 1, 2);
assert.doesNotMatch(noted, /rose-|aria-invalid="true"/, "extension controls draw an admitted decision's marks as notes");
assert.match(renderToStaticMarkup(createElement(ExtensionControlsView, { groups, values: {}, onChange() {}, onValidity() {}, marks: extensionMarks })), /rose-/, "a refusal's marks stay errors");
// the container: Start is enabled only by an answer for the queue's current revision
const { TopCardContainer } = await load("src/components/home/TopCard.tsx");
const queue = (answerRevision, revision) => ({ subscribe: () => () => {}, revision: () => revision, pending: () => false, hold() {}, idle: async () => {}, recheck() {},
  answer: (id) => (id === "top" ? { check: base, error: null, revision: answerRevision, transientSince: null, checkedAt: 1 } : null) });
const container = (q) => renderToStaticMarkup(createElement(TopCardContainer, { card, queue: q, signIn: null, signInConfig: null, onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {} }));
assert.doesNotMatch(startButton(container(queue("r1", "r1"))), disabled, "a fresh answer enables Start");
assert.match(startButton(container(queue("r1", "r2"))), disabled, "an answer for an older revision is kept, rechecking, and never enables Start");
const unanswered = container({ ...queue("r1", "r1"), answer: () => null });
assert.match(startButton(unanswered), / disabled=""[^>]*>Checking…/, "with no answer yet, free ion included, the card is Checking and Start waits");
// a transient refusal of a plain Start, or of a save, is shown as the card's own check state:
// the container rechecks "top", and until that answer the card is Can't check (or Checking for
// checking_files) with the headline, and Start waits
const { giveUpOf, withGiveUp } = await load("src/components/home/TopCard.tsx");
const later = { ...base, outcome: "refuse", transient: true, headline: "Still checking." };
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
/** Renders the container once and returns the props it gives the card, so a test can press its buttons. */
const pressable = (q) => {
  let captured = null;
  const Probe = () => { const element = TopCardContainer({ card, queue: q, signIn: null, signInConfig: null, onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {} }); captured = element.props; return element; };
  renderToStaticMarkup(createElement(Probe));
  return captured;
};
for (const [press, command] of [[(p) => p.onStart(), "start_server"], [(p) => p.onCreate("Plain"), "create_preset"]]) {
  const steps = [];
  const q = { ...queue("r1", "r1"), hold: (on) => steps.push(["hold", on]), recheck: (id) => steps.push(["recheck", id]) };
  globalThis.fixtureInvoke = async (name) => { steps.push([name]); return name === command ? { status: "refused", decision: later } : null; };
  press(pressable(q));
  for (let i = 0; i < 50 && !steps.some(([s]) => s === "recheck"); i++) await tick();
  assert.ok(steps.some(([s]) => s === command), `${command} ran`);
  assert.deepEqual(steps.filter(([s]) => s === "recheck"), [["recheck", "top"]], `a transient ${command} refusal rechecks the top card`);
  if (command === "start_server") {
    const released = steps.findLastIndex(([s, on]) => s === "hold" && on === false);
    assert.ok(released >= 0 && released < steps.findIndex(([s]) => s === "recheck"), "the hold is released before the recheck");
  }
}
globalThis.fixtureInvoke = async () => null;
assert.deepEqual(giveUpOf(later, 4, "k", true), { key: "k", headline: "Still checking.", checkingFiles: false, after: 4, expired: true });
// a plain Start's, a previous Start's or a save's transient refusal is younger than 30 s: Checking with its headline
const young = withGiveUp(view("fits"), true, giveUpOf(later, 4, "k"));
assert.deepEqual([young.view.kind, young.view.text, young.canStart], ["checking", "Still checking.", false]);
assert.match(startButton(html({ view: young.view, canStart: false })), / disabled=""[^>]*>Checking…/);
// only a switch whose retries used up their window reads Can't check
const shown = withGiveUp(view("fits"), true, giveUpOf(later, 4, "k", true));
assert.deepEqual([shown.view.kind, shown.view.text, shown.canStart], ["cant_check", "Still checking.", false]);
// a give-up lasts until a newer answer: an answer that has gone is none, another configuration's never shows it
const { giveUpApplies } = await load("src/components/home/TopCard.tsx");
const answerAt = (checkedAt) => ({ check: base, error: null, revision: "r1", transientSince: null, checkedAt });
assert.equal(giveUpApplies(giveUpOf(later, 5, "k", true), "k", null), true, "a sign-in switch's answers dropped by the slot change keep it");
assert.equal(giveUpApplies(giveUpOf(later, 5, "k", true), "k", answerAt(5)), true);
assert.equal(giveUpApplies(giveUpOf(later, 5, "k", true), "k", answerAt(9)), false, "a newer answer ends it");
assert.equal(giveUpApplies(giveUpOf(later, 5, "k", true), "other", null), false, "another configuration");
const shownHtml = html({ view: shown.view, canStart: shown.canStart, decision: base });
assert.match(shownHtml, /Couldn(?:'|&#x27;)t check: Still checking\.[\s\S]*Try again/, "the headline is shown, with Try again");
assert.match(startButton(shownHtml), disabled);
assert.doesNotMatch(shownHtml, /rose-/, "a transient refusal is never drawn as an error");
const files = giveUpOf({ ...later, headline: "Checked 1.0 GB of 2.0 GB so far.", findings: [{ field: "model_path", value: null, provenance: null, limit: "checking_files", text: "" }] }, null, "k", true);
assert.match(startButton(html({ view: withGiveUp(view("fits"), true, files).view, canStart: false })), / disabled=""[^>]*>Checking…/);
assert.match(html({ view: withGiveUp(view("fits"), true, files).view, canStart: false }), /Checked 1\.0 GB of 2\.0 GB so far\./);
assert.deepEqual(withGiveUp(view("fits"), true, null), { view: view("fits"), canStart: true });
// a Start's refusal is the card's newest answer: the kept answer that enabled the click no longer shows Fits or enables Start
const { refusalApplies, withStartRefusal, PREVIOUS_CONTEXT } = await load("src/components/home/TopCard.tsx");
const startRefusal = { key: "k", decision: refusal, after: 5, at: 6, fromStart: true };
assert.equal(refusalApplies(startRefusal, "k", answerAt(5)), true);
assert.equal(refusalApplies(startRefusal, "k", null), true, "answers dropped by a switch's stop keep it");
assert.equal(refusalApplies(startRefusal, "k", answerAt(9)), false, "a newer answer replaces it");
assert.equal(refusalApplies(startRefusal, "other", answerAt(5)), false);
assert.equal(refusalApplies({ ...startRefusal, fromStart: false }, "k", answerAt(5)), false, "a save's refusal is never the card's state");
const refusedCard = withStartRefusal(view("fits"), true, startRefusal, { checksLaunches: true, revision: "r1", now: 7 });
assert.deepEqual([refusedCard.view.kind, refusedCard.canStart], ["doesnt_fit", false]);
const refusedHtml = html({ view: refusedCard.view, canStart: refusedCard.canStart, decision: refusal });
assert.doesNotMatch(refusedHtml, /Fits/);
assert.match(startButton(refusedHtml), disabled);
assert.deepEqual(withStartRefusal(view("fits"), true, null, { checksLaunches: true, revision: "r1", now: 7 }), { view: view("fits"), canStart: true });
assert.equal(withStartRefusal(view("fits"), true, startRefusal, { checksLaunches: false, revision: "r1", now: 7 }).view.kind, "doesnt_fit", "free ion too");
// a kept Start refusal shows under its neutral heading, with its actions unless the card's own refusal shows them
const { LAST_START_REFUSED, admittedNotes } = await load("src/components/home/TopCard.tsx");
const keptHtml = html({ lastStartRefusal: refusal, tab: "fit" });
assert.match(keptHtml, new RegExp(`<div class="[^"]*text-zinc-400[^"]*">${LAST_START_REFUSED}</div>[\\s\\S]*Needs more memory\\.`));
assert.match(keptHtml, /<button[^>]*>Use 8,192 tokens and recheck<\/button>/);
{ const both = html({ view: view("doesnt_fit"), decision: refusal, canStart: false, lastStartRefusal: refusal, tab: "fit" });
  // Fit check shows one panel at a time; a picker names which of how many
  assert.match(both, /<select aria-label="Panel shown"[^>]*><option value="0" selected="">Panel 1 of 2: This configuration<\/option><option value="1">Panel 2 of 2: The last start was refused<\/option><\/select>/);
  assert.equal(both.match(/data-decision-panel/g).length, 1, "one panel at a time");
  assert.equal(both.match(/>Use 8,192 tokens and recheck</g).length, 1, "the card's own refusal shows first, with the actions"); }
assert.doesNotMatch(html({ tab: "fit" }), new RegExp(LAST_START_REFUSED));
assert.match(html({ view: view("doesnt_fit", { text: "Needs more memory." }), canStart: false, lastStartRefusal: refusal, tab: "fit" }), /✕ Doesn(?:'|&#x27;)t fit</, "the check line does not repeat the panel's text");
// "Chosen automatically": under an admitted answer's check line, each applied proposal with its reason and each finding
// no Options field shows, in neutral styling
const proposal = { extension_id: "example.advisor", option: "--ctx-size", values: ["8192"], reason: "fits the example budget", replaces: [], field: "ctx_size" };
const admitted = { ...base, applied: [proposal], findings: [
  { field: "", value: null, provenance: null, limit: null, text: "Example note with no field." },
  { field: "ctx_size", value: null, provenance: null, limit: null, text: "Example field mark." },
  { field: "extensions/example.policy/flavor", value: null, provenance: null, limit: null, text: "Example extension mark." },
] };
const chosenLine = "Chosen by a launch policy extension: 8192 — fits the example budget";
assert.deepEqual(admittedNotes(view("fits"), admitted, null), [chosenLine, "Example note with no field."], "marks inside Options stay there");
const tightDecision = { ...admitted, findings: [...admitted.findings, { field: "", value: null, provenance: null, limit: "reduced_context", text: "Example tight text." }] };
assert.deepEqual(admittedNotes(view("tight", { text: "Example tight text." }), tightDecision, null), [chosenLine, "Example note with no field."], "the Tight text is not repeated");
assert.deepEqual(admittedNotes(view("doesnt_fit"), { ...admitted, outcome: "refuse" }, null), [], "none under a refusal");
assert.deepEqual(admittedNotes(view("checking"), admitted, null), [], "none while the card is Checking on a kept admit");
assert.deepEqual(admittedNotes(view("cant_check"), admitted, null), []);
assert.deepEqual(admittedNotes(view("fits"), admitted, { headline: "Still checking." }), [], "none during a switch's own check");
assert.deepEqual(admittedNotes(view("fits"), null, null), []);
assert.deepEqual(admittedNotes(view("fits"), { ...base, outcome: "admit_watched", applied: [proposal] }, null), [chosenLine]);
// Above the tabs the notes are one line that opens Fit check; Fit check lists them whole.
const admittedHtml = html({ decision: admitted });
assert.match(admittedHtml, /✓ Fits · context 32,768<\/span>[\s\S]*<div data-notice-slot="true"[^>]*><div data-notice="note-0"[^>]*><span[^>]*title="Chosen by a launch policy extension: 8192 — fits the example budget"[^>]*text-zinc-400[^>]*>Chosen by a launch policy extension: 8192 — fits the example budget<\/span><\/div><button type="button" data-notice-more="true" aria-label="1 more in Fit check"[^>]*>1 more<\/button><\/div>/);
assert.doesNotMatch(admittedHtml, /data-notice-detail/, "the whole list is in Fit check");
assert.doesNotMatch(admittedHtml, /rose-/, "never error styling");
assert.doesNotMatch(admittedHtml, /Example field mark/);
const admittedFit = html({ decision: admitted, tab: "fit" });
// one notice at a time, with a picker naming which of how many; the slot above stays, and counts the others
assert.match(admittedFit, /<div data-paged="Notice"[^>]*><select aria-label="Notice shown"[^>]*><option value="0" selected="">Notice 1 of 2: Note 1<\/option><option value="1">Notice 2 of 2: Note 2<\/option><\/select><div data-notice-detail="note-0"[^>]*><span[^>]*line-clamp-4[^>]*text-zinc-400[^>]*>Chosen by a launch policy extension: 8192 — fits the example budget<\/span><\/div><\/div>/);
assert.match(admittedFit, /<div data-notice="note-0"[^>]*>[\s\S]*?<span data-notice-more="true"[^>]*>1 more below<\/span>[\s\S]*role="tablist"/, "on Fit check the count is no link");
assert.doesNotMatch(html({ decision: admitted, view: view("checking"), canStart: false }), /data-notice/);
// the Tight text: one line above the tabs, whole in Fit check
{ const tight = html({ view: view("tight", { text: "Example tight text." }), decision: admitted });
  assert.match(tight, /<div data-notice="tight"[^>]*><span[^>]*title="Example tight text\."[^>]*>Example tight text\.<\/span><\/div><button[^>]*>2 more<\/button>/, "Tight comes before the admitted notes");
  const tightFit = html({ view: view("tight", { text: "Example tight text." }), decision: admitted, tab: "fit" });
  assert.match(tightFit, /Notice 1 of 3: Tight<\/option>/);
  assert.match(tightFit, /<div data-notice-detail="tight"[^>]*><span[^>]*line-clamp-4[^>]*text-zinc-400[^>]*>Example tight text\.<\/span>/); }
// one notice slot above the tabs, whatever the notices: every other notice is behind its count
{ const many = html({ view: view("tight", { text: "Example tight text." }), decision: admitted, stopping: "Stopping the running server…", previous: cfg, previousDecision: refusal,
    stopReason: { headline: "Example stop.", findings: [], working: [], immediate: false },
    notices: [{ id: "error", rank: 1, label: "Error", text: "Example error.", tone: "text-rose-400", role: "alert" }] });
  assert.equal(many.match(/data-notice-slot/g).length, 1);
  assert.equal(many.match(/data-notice="/g).length, 1);
  assert.match(many, /<div role="alert" data-notice="error"[^>]*>[\s\S]*?<button[^>]*aria-label="6 more in Fit check"[^>]*>6 more<\/button>/, "the error comes first");
  assert.equal(many.match(/Start the previous configuration/g).length, 1, "with the first notice's buttons, else the first buttons there are"); }

// the last try to start the previous configuration shows beside the offer, framed as such; a transient one is no error
const previousRefused = html({ previous: cfg, previousDecision: refusal });
assert.match(previousRefused, new RegExp(`<div data-notice="previous"[^>]*><span[^>]*title="${PREVIOUS_CONTEXT}: Needs more memory\\."[^>]*text-rose-300[^>]*>[^<]*</span></div><div data-notice-actions="previous"[^>]*><button type="button"[^>]*>Start the previous configuration</button></div><button[^>]*data-notice-more[^>]*>Fit check</button>`),
  "one line: the decision's headline, the offer, and the link to Fit check");
const previousFit = html({ previous: cfg, previousDecision: refusal, tab: "fit" });
assert.match(previousFit, new RegExp(`data-tab="fit"[\\s\\S]*${PREVIOUS_CONTEXT}[\\s\\S]*Needs more memory\\.`), "Fit check shows the whole decision");
assert.match(previousFit, /<div data-notice="previous"[^>]*>[\s\S]*?Start the previous configuration<\/button>[\s\S]*role="tablist"/, "the offer stays on every tab");
const previousTransient = html({ previous: cfg, previousDecision: later });
assert.match(previousTransient, /Still checking\./);
assert.doesNotMatch(previousTransient, /rose-|Couldn(?:'|&#x27;)t check/, "never drawn as an error, nor as the card's own check");
// the Start's steps while a switch replaces ion's own server: the request, not the old server's phase
const { startStage } = await load("src/components/home/StartProgress.tsx");
assert.equal(startStage("ready", "checking"), "ready");
assert.equal(startStage("ready", "checking", true), "checking", "the replacing check shows while the old server still runs");
assert.equal(startStage("stopping", "starting", true), "starting");
assert.equal(startStage("starting", "starting"), "loading", "the new server reports itself");
assert.equal(startStage("starting", null, false, true), "unknown", "checks that ended without an answer");
assert.equal(startStage("starting", "starting", false, false), "loading");
assert.equal(startStage("starting", "checking", true, true), "checking", "a switch away from a server whose readiness is unknown shows the switch");
{
  const { StartProgress } = await load("src/components/home/StartProgress.tsx");
  const unknownSteps = renderToStaticMarkup(createElement(StartProgress, { stage: "unknown" }));
  assert.match(unknownSteps, /text-orange-300[^>]*><span aria-hidden="true">\?<\/span><span>Readiness unknown<\/span>/, "its step, marked and not pulsing");
  assert.doesNotMatch(unknownSteps, /animate-pulse|Loading model/, "nothing is under way");
  assert.match(unknownSteps, /text-cyan-300[^>]*><span aria-hidden="true">✓<\/span><span>Starting engine/);
  assert.match(unknownSteps, /text-zinc-600[^>]*><span aria-hidden="true">·<\/span><span>Ready/);
  assert.match(renderToStaticMarkup(createElement(StartProgress, { stage: "loading" })), /animate-pulse[^>]*><\/span><span>Loading model/);
}
// the container's half: the replaced server's id is recorded (switch-steps.test.tsx shows it reaching the
// stage), only a new server under way ends the Start's steps, the replaced server's exit does not, and
// the steps move on after the stop
const cardSource = read("../src/components/home/TopCard.tsx");
assert.match(cardSource, /replacedId\.current = runningId;/);
assert.match(cardSource, /if \(server\.phase === "stopped" \|\| server\.id === seenServer\.current\) return;\s*seenServer\.current = server\.id;\s*setRequest\(null\);/);
assert.match(cardSource, /if \(!inFlight\.current\) setRequest\(null\);/);
assert.match(cardSource, /onStarting: \(\) => \{\s*setStopping\(null\);\s*setRequest\("starting"\);/);
// no second memory estimate, no bytes
assert.doesNotMatch(html({ view: view("doesnt_fit"), decision: refusal, canStart: false }), /Estimated memory fit/);
for (const k of ["fits", "tight", "checking", "doesnt_fit", "setup"]) assert.doesNotMatch(html({ view: view(k) }), /bytes/);
assert.doesNotMatch(html(), /rose-/);
// an exit after the user's own Stop is no failure
assert.deepEqual(exitView({ id: 3, code: 1, signal: null, message: "exited with code 1" }, true), { kind: "stopped" });
assert.deepEqual(exitView({ id: 3, code: 1, signal: null, message: "exited with code 1" }, false), { kind: "failed", reason: "exited with code 1" });
assert.deepEqual(exitView({ id: 3, code: 0, signal: null, message: "exited", stop_reason: { source: "ion", headline: "h" } }, true), { kind: "policy_stop" });

// ---- The container's Start wiring, with the store it shares one bundle with ----
const { TopCardContainer: Container, useAppStore: cardStore } = await loadTogether([
  'export { TopCardContainer } from "./src/components/home/TopCard.tsx";',
  'export { useAppStore } from "./src/store/appStore.ts";',
].join("\n"));
const noOutcome = { ...cardStore.getState().startOutcome };
/** Server rendering reads the store's initial state, the handlers its current one: both get `patch`. */
const setStore = (patch) => { cardStore.setState(patch); Object.assign(cardStore.getInitialState(), patch); };
const resetStore = () => setStore({ startOutcome: noOutcome, serverBusy: false });
const cardProps = (q, extra = {}) => ({ card, queue: q, signIn: null, signInConfig: null, onConfigChange() {}, onSaved() {}, onClearSelection() {}, onServersChanged() {}, ...extra });
/** Renders the container once and returns the props it gives the card, so a test can press its buttons. */
const pressWith = (q, extra) => {
  let captured = null;
  const Probe = () => { const element = Container(cardProps(q, extra)); captured = element.props; return element; };
  renderToStaticMarkup(createElement(Probe));
  return captured;
};
const until = async (done) => { for (let i = 0; i < 100 && !done(); i++) await tick(); };
// The running card's steps follow the server state: Loading model while its readiness checks run, Readiness
// unknown with its cause and Retry once they ended without an answer.
{
  const starting = { id: 3, phase: "starting", config: cfg, pid: 42, stop_error: null };
  const { server: serverBefore, platform: platformBefore } = cardStore.getState();
  const markup = (server) => {
    setStore({ server, platform: { os: "windows", engine: "llamacpp" } });
    return renderToStaticMarkup(createElement(Container, cardProps(queue("r1", "r1"), { card: runningCard, tab: "live" })));
  };
  const loadingCard = markup(starting);
  assert.match(loadingCard, /animate-pulse[^>]*><\/span><span>Loading model/);
  assert.doesNotMatch(loadingCard, /Readiness unknown|>Retry</);
  const unknownCard = markup({ ...starting, readiness: { attempt: 1, unknown: "deadline" } });
  assert.match(unknownCard, /<span>Readiness unknown<\/span>/);
  assert.doesNotMatch(unknownCard, /Loading model/);
  assert.match(unknownCard, /ion stopped checking after 30 minutes/);
  assert.match(unknownCard, /<button[^>]*>Retry<\/button>/);
  assert.match(markup({ ...starting, readiness: { attempt: 1, unknown: "not_confirmed" } }), /could not confirm that the answer on this port came from the engine it started/);
  assert.match(markup({ ...starting, readiness: { attempt: 2, unknown: null } }), /animate-pulse[^>]*><\/span><span>Loading model/, "a Retry's checks run");
  setStore({ server: serverBefore, platform: platformBefore });
}
const names = (steps, keep) => steps.map(([s]) => s).filter((s) => keep.includes(s));
// Preset Options own the auto-start default action. It addresses the saved preset by ID, even
// when the editor's launch fields have changed.
{
  const calls = [];
  const q = queue("r1", "r1");
  setStore({ presets: [{ id: "p1" }], defaultPresetId: null, pathsBusy: false });
  const findAction = (extra) => pressWith(q, { onSaved: () => calls.push("reload"), ...extra })
    .fields.basics.props.children.find((child) => child?.props?.children === "Set as auto-start default");
  const action = findAction();
  assert.ok(action);
  assert.equal(action.props.disabled, false);
  globalThis.fixtureInvoke = async (name, args) => { calls.push([name, args]); return { rebound: false, note: "Waits." }; };
  await action.props.onClick();
  assert.deepEqual(calls.splice(0), [["set_default_preset", { id: "p1" }], "reload"]);
  setStore({ pathsBusy: true });
  assert.equal(findAction().props.disabled, true);
  await action.props.onClick();
  assert.deepEqual(calls, []);
  setStore({ pathsBusy: false, defaultPresetId: "p1" });
  assert.equal(findAction(), undefined);
  setStore({ defaultPresetId: null });
  globalThis.fixtureInvoke = async () => { throw new Error("Preset was removed."); };
  await action.props.onClick();
  assert.match(cardStore.getState().startOutcome.error, /Could not set the auto-start default.*Preset was removed/);
  assert.deepEqual(calls, []);
  setStore({ presets: [] });
  assert.equal(findAction(), undefined);
  resetStore();
}
// A model row's Set as auto-start default saves the panel's configuration as a preset named after the model file, then
// makes that preset the default; the confirmation is the same fixed text.
{
  const calls = [];
  setStore({ presets: [], defaultPresetId: null, pathsBusy: false });
  const modelRow = { ...card, rowId: "model:/m/a.gguf", setupName: null, config: { ...cfg, ctx_size: 4096 } };
  const action = pressWith(queue("r1", "r1"), { card: modelRow, onSaved: () => calls.push("reload") })
    .fields.basics.props.children.find((child) => child?.props?.children === "Set as auto-start default");
  assert.ok(action, "a model row offers it too");
  globalThis.fixtureInvoke = async (name, args) => { calls.push([name, args]); return name === "create_preset" ? { ...cfg, id: "p9", name: args.name, created_at: 1 } : { rebound: false, note: null }; };
  await action.props.onClick();
  await until(() => calls.includes("reload"));
  assert.deepEqual(calls.map((c) => (Array.isArray(c) ? c[0] : c)), ["create_preset", "set_default_preset", "reload"]);
  assert.deepEqual([calls[0][1].name, calls[0][1].modelPath, calls[0][1].ctxSize], ["a · auto-start", "/m/a.gguf", 4096]);
  assert.deepEqual(calls[1][1], { id: "p9" });
  const { defaultSavedNotice, autoStartName } = await load("src/components/home/TopCard.tsx");
  assert.equal(defaultSavedNotice(null).text, "Auto-Start Default Saved", "the set-default success text, exactly");
  assert.equal(autoStartName("/m/Qwen3-8B.Q4_K_M.gguf"), "Qwen3-8B.Q4_K_M · auto-start");
  assert.equal(autoStartName("/models/mlx-community/Qwen3.5-4B-4bit"), "Qwen3.5-4B-4bit · auto-start", "an MLX model directory keeps its dots");
  resetStore();
}
// Save to "name" always updates the selected preset; Save as new… always creates one, whatever its name
{
  resetStore();
  const calls = [];
  globalThis.fixtureInvoke = async (name, args) => { calls.push([name, args]); return { ...cfg, id: "p1", name: args.name, created_at: 1 }; };
  const p = pressWith(queue("r1", "r1"), { onSaved: () => calls.push("reload") });
  p.onUpdate();
  await until(() => calls.includes("reload"));
  assert.deepEqual([calls[0][0], calls[0][1].id, calls[0][1].name], ["update_preset", "p1", "Long context"]);
  calls.splice(0);
  pressWith(queue("r1", "r1"), { onSaved: () => calls.push("reload") }).onCreate("Long context");
  await until(() => calls.includes("reload"));
  assert.deepEqual([calls[0][0], calls[0][1].name], ["create_preset", "Long context"], "the same name makes a new preset");
  assert.doesNotMatch(cardSource, /trimmed === card\.setupName/, "no name-matching rule");
  resetStore();
}
// Measure this model opens its text in Fit check
{ resetStore(); const tabs = [];
  pressWith(queue("r1", "r1"), { onTab: (t) => tabs.push(t) }).onMeasure();
  assert.deepEqual(tabs, ["fit"]); }
// a Start holds the queue first and makes its own Start only once the check in flight has returned
{ resetStore(); const steps = []; let release = null;
  const q = { ...queue("r1", "r1"), hold: (on) => steps.push(["hold", on]), recheck: (id) => steps.push(["recheck", id]),
    idle: () => { steps.push(["idle"]); return new Promise((resolve) => { release = resolve; }); } };
  globalThis.fixtureInvoke = async (name, args) => { steps.push([name, args]); return name === "start_server" ? { status: "refused", decision: later } : null; };
  pressWith(q).onStart();
  await tick(); await tick();
  assert.deepEqual(steps.slice(0, 2), [["hold", true], ["idle"]]);
  assert.ok(!steps.some(([s]) => s === "start_server"), "no Start while the queue's check is in flight");
  release();
  await until(() => steps.some(([s]) => s === "recheck"));
  assert.deepEqual(names(steps, ["hold", "start_server", "recheck"]), ["hold", "start_server", "hold", "recheck"], "Start, release the hold, then recheck the top card");
  assert.deepEqual(steps.filter(([s]) => s === "hold").map(([, on]) => on), [true, false]);
  assert.equal(steps.find(([s]) => s === "start_server")[1].presetId, "p1", "a setup row's Start records its setup");
  assert.equal(cardStore.getState().serverBusy, false); }
// a server that is stopping is no switch target yet, and not stopped either: Start waits
{ resetStore(); const steps = [];
  globalThis.fixtureInvoke = async (name) => { steps.push(name); return null; };
  const stoppingServer = { id: 3, phase: "stopping", config: cfg, pid: 1, stop_error: null };
  cardStore.setState({ server: stoppingServer });
  pressWith(queue("r1", "r1")).onStart();
  await tick(); await tick();
  assert.deepEqual(steps, []);
  cardStore.setState({ server: { id: 0, phase: "stopped", config: null, pid: null, stop_error: null } }); }
// a model row's Start records no setup; a started server reloads the setups (the last used) and clears the selection
{ resetStore(); const steps = []; const calls = [];
  globalThis.fixtureInvoke = async (name, args) => { steps.push([name, args]); return name === "start_server" ? { status: "started", server_id: 1 } : null; };
  pressWith(queue("r1", "r1"), { card: { ...card, rowId: "model:/m/a.gguf", setupName: null }, onSaved: () => calls.push("saved"), onClearSelection: () => calls.push("cleared") }).onStart();
  await until(() => calls.length >= 2);
  assert.equal(steps.find(([s]) => s === "start_server")[1].presetId, null);
  assert.deepEqual(calls, ["saved", "cleared"]); }
// a switch from the sign-in task's server: a fresh replacing check, Stop task, then the Start
{ resetStore(); const steps = [];
  globalThis.fixtureInvoke = async (name, args) => { steps.push([name, args]);
    return name === "check_launch" ? { ...base, applied: [] } : name === "start_server" ? { status: "started", server_id: 1 } : null; };
  const signIn = { endpoint: "127.0.0.1:8080", preset_id: "p0", since: "7" };
  pressWith(queue("r1", "r1"), { signIn, signInConfig: { ...cfg, model_path: "/m/old.gguf" } }).onStart();
  await until(() => steps.some(([s]) => s === "start_server"));
  assert.deepEqual(names(steps, ["check_launch", "stop_sign_in_server", "start_server"]), ["check_launch", "stop_sign_in_server", "start_server"]);
  assert.equal(steps.find(([s]) => s === "check_launch")[1].replacingCurrent, true, "never a kept row answer"); }
// a Start refused for good: the refusal is the card's newest answer, the top card is checked again, and Start waits;
// once a newer answer arrives the card follows it, and the refusal stays under its own neutral heading
{ resetStore(); const steps = [];
  const q = { ...queue("r1", "r1"), recheck: (id) => steps.push(["recheck", id]) };
  globalThis.fixtureInvoke = async (name) => (name === "start_server" ? { status: "refused", decision: refusal } : null);
  pressWith(q).onStart();
  await until(() => steps.length > 0);
  assert.deepEqual(steps, [["recheck", "top"]]);
  const kept = cardStore.getState().startOutcome.refusal;
  assert.deepEqual([kept.fromStart, kept.after, kept.decision.headline], [true, 1, "Needs more memory."]);
  setStore({ startOutcome: cardStore.getState().startOutcome });
  const refusedMarkup = renderToStaticMarkup(createElement(Container, cardProps(q, { tab: "fit" })));
  assert.doesNotMatch(refusedMarkup, /Fits/, "the kept admit no longer shows");
  assert.match(startButton(refusedMarkup), disabled);
  assert.match(refusedMarkup, new RegExp(`${LAST_START_REFUSED}[\\s\\S]*Needs more memory\\.`));
  assert.equal(refusedMarkup.match(/>Needs more memory\.</g).length, 1, "shown once, not also as the card's check");
  const newer = { ...q, answer: (id) => (id === "top" ? { check: base, error: null, revision: "r1", transientSince: null, checkedAt: 9 } : null) };
  const newerMarkup = renderToStaticMarkup(createElement(Container, cardProps(newer, { tab: "fit" })));
  assert.doesNotMatch(newerMarkup, /✕ Doesn/, "the check line follows the newer answer (free ion here: no fit line)");
  assert.doesNotMatch(startButton(newerMarkup), disabled, "and so does Start");
  assert.match(newerMarkup, new RegExp(`${LAST_START_REFUSED}[\\s\\S]*Needs more memory\\.`), "the refusal stays until the user acts");
  assert.match(newerMarkup, new RegExp(`text-zinc-400[^"]*">${LAST_START_REFUSED}<`), "under a neutral heading");
  const otherConfig = renderToStaticMarkup(createElement(Container, cardProps(newer, { tab: "fit", card: { ...card, config: { ...cfg, port: 9090 } } })));
  assert.doesNotMatch(otherConfig, /Needs more memory/, "only on the configuration it refused");
  // an Options edit is the user acting: it clears the kept refusal
  assert.match(cardSource, /const next = \{ \.\.\.base, \.\.\.patch \};\s*\/\/[^\n]*\s*if \(useAppStore\.getState\(\)\.startOutcome\.refusal !== null\) patchOutcome\(\{ refusal: null \}\);/);
  assert.doesNotMatch(cardSource, /answeredAt !== refusal\.after/, "no newer answer drops it"); }
// Start the previous configuration: its transient refusal shows beside the offer, never as the card's check
{ resetStore(); const steps = [];
  const previousCfg = { ...cfg, model_path: "/m/old.gguf" };
  setStore({ startOutcome: { ...noOutcome, rowId: "setup:p1", previous: { config: previousCfg, presetId: "p0", decision: null } } });
  const q = { ...queue("r1", "r1"), recheck: (id) => steps.push(["recheck", id]) };
  globalThis.fixtureInvoke = async (name, args) => { steps.push([name, args]); return name === "start_server" ? { status: "refused", decision: later } : null; };
  pressWith(q).onStartPrevious();
  await until(() => cardStore.getState().startOutcome.previous?.decision);
  const startCall = steps.find(([s]) => s === "start_server");
  assert.deepEqual([startCall[1].config.model_path, startCall[1].presetId], ["/m/old.gguf", "p0"]);
  assert.equal(cardStore.getState().startOutcome.previous.decision.headline, "Still checking.");
  assert.ok(!steps.some(([s]) => s === "recheck"), "the card's own configuration was not what was refused");
  setStore({ startOutcome: cardStore.getState().startOutcome });
  const previousMarkup = renderToStaticMarkup(createElement(Container, cardProps(q)));
  assert.match(previousMarkup, /Still checking\.[\s\S]*Start the previous configuration/);
  assert.doesNotMatch(startButton(previousMarkup), disabled, "the card keeps its own check, which admits");
  assert.doesNotMatch(previousMarkup, /Couldn(?:'|&#x27;)t check/); }
// what a Start left survives Home closing and opening again: the offer on every row the card shows, the error on its
// own row only; selecting another row in the list clears both (Home's outcomeAfterSelect)
{ resetStore();
  setStore({ startOutcome: { rowId: "setup:p1", error: "127.0.0.1:8080 is already in use.", refusal: null, previous: { config: { ...cfg, model_path: "/m/old.gguf" }, presetId: null, decision: null } } });
  const reopened = renderToStaticMarkup(createElement(Container, cardProps(queue("r1", "r1"))));
  assert.match(reopened, /Start the previous configuration/);
  assert.match(reopened, /127\.0\.0\.1:8080 is already in use\./);
  assert.match(reopened, /<div role="alert" data-notice="error"[^>]*><span[^>]*title="127\.0\.0\.1:8080 is already in use\."[^>]*text-rose-400[^>]*>[^<]*<\/span><\/div><div data-notice-actions="previous"[^>]*><button type="button"[^>]*>Start the previous configuration<\/button><\/div><button[^>]*>1 more<\/button>/,
    "the error is the notice above the tabs, with the offer's button beside it");
  const reopenedFit = renderToStaticMarkup(createElement(Container, cardProps(queue("r1", "r1"), { tab: "fit" })));
  assert.doesNotMatch(reopenedFit, /aria-label="Notice shown"/, "the offer has no text of its own, and its button is in the slot: Fit check lists the error alone");
  assert.match(reopenedFit, /data-tab="fit"[\s\S]*<div data-notice-detail="error"[^>]*><span[^>]*line-clamp-4[^>]*rose-400[^>]*>127\.0\.0\.1:8080 is already in use\.<\/span>/);
  const otherRow = renderToStaticMarkup(createElement(Container, cardProps(queue("r1", "r1"), { card: { ...card, rowId: "model:/m/a.gguf", setupName: null } })));
  assert.doesNotMatch(otherRow, /already in use/, "an error stays with the row it was made on");
  assert.match(otherRow, /Start the previous configuration/);
  const { restoredSelection } = await load("src/pages/Home.tsx");
  assert.equal(restoredSelection(cardStore.getState().startOutcome), "setup:p1", "Home opened again selects the Start's row");
  assert.equal(restoredSelection(noOutcome), null);
  assert.equal(restoredSelection({ ...noOutcome, rowId: "running", error: "e" }), null);
  const { outcomeAfterSelect } = await load("src/pages/Home.tsx");
  const left = cardStore.getState().startOutcome;
  assert.equal(outcomeAfterSelect(left, "setup:p1"), left, "selecting the Start's own row keeps what it left");
  assert.deepEqual(outcomeAfterSelect(left, "model:/m/b.gguf"), noOutcome, "selecting another row clears it");
  assert.equal(restoredSelection(outcomeAfterSelect(left, "model:/m/b.gguf")), null, "so Home opened again does not select the failed row");
  assert.deepEqual(outcomeAfterSelect(left, "running"), noOutcome, "Back to the running server is another row too");
  const refusedOnly = { ...noOutcome, rowId: "setup:p1", refusal: { key: "k", decision: refusal, after: 1, at: 2, fromStart: true } };
  assert.deepEqual(outcomeAfterSelect(refusedOnly, "model:/m/b.gguf"), noOutcome);
  assert.equal(outcomeAfterSelect(noOutcome, "model:/m/b.gguf"), noOutcome);
  const homeSource = read("../src/pages/Home.tsx");
  assert.match(homeSource, /const selectRow = \(id: string\) => \{\s*selectRowOutcome\(id\);/);
  assert.match(homeSource, /const clearSelection = \(\) => \{\s*selectRowOutcome\("running"\);/);
  // a click on another row and Back to the running server first wait on unsaved changes, before anything changes
  assert.match(homeSource, /const onSelect = \(id: string\) => leave\(\{ id \}\);\s*const onClearSelection = \(\) => leave\(\{ id: null \}\);/);
  const { leaveWaits } = await load("src/pages/Home.tsx");
  const changed = { rowId: "setup:p1", changes: ["Context size"] };
  assert.equal(leaveWaits({ id: "model:/m/b.gguf" }, "setup:p1", changed), true);
  assert.equal(leaveWaits({ id: null }, "setup:p1", changed), true, "Back to the running server drops the edits too");
  assert.equal(leaveWaits({ id: "setup:p1" }, "setup:p1", changed), false, "the same row keeps them");
  assert.equal(leaveWaits({ id: "model:/m/b.gguf" }, "setup:p1", { ...changed, changes: [] }), false);
  assert.equal(leaveWaits({ id: "model:/m/b.gguf" }, "setup:p1", { ...changed, rowId: "setup:p2" }), false, "changes another row reported are not the shown row's");
  // the running row's panel edits that row's configuration, which the queue checks as "top" (for the restart preview)
  const { withRunningConfig, queueEntries } = await load("src/pages/Home.tsx");
  const homeRows = [{ id: "setup:p1", kind: "setup", model: { name: "a.gguf", path: "/m/a.gguf", size_bytes: 1 }, preset: { id: "p1", name: "Long context" }, config: cfg, isDefault: false }];
  const runningRow = withRunningConfig({ kind: "running", owner: "managed", rowId: "setup:p1" }, homeRows);
  assert.deepEqual(runningRow, { kind: "running", owner: "managed", rowId: "setup:p1", config: cfg, setupName: "Long context" });
  assert.deepEqual(queueEntries(runningRow, homeRows, false), [{ id: "top", config: cfg }]);
  assert.deepEqual(withRunningConfig({ kind: "running", owner: "autostart", rowId: null }, homeRows), { kind: "running", owner: "autostart", rowId: null }, "no row, Live only");
  // the server panel's tab is kept per card: a new card opens on Basics, the running server on Live
  assert.match(homeSource, /const tab: ServerTab = panelTab\?\.panel === panel \? panelTab\.tab : card\.kind === "running" \? "live" : "basics";/);
  assert.match(homeSource, /<TopCardContainer[\s\S]*?tab=\{tab\}[\s\S]*?onTab=\{\(next\) => setPanelTab\(\{ panel, tab: next \}\)\}[\s\S]*?menu=\{\[\]\}/);
  // the offer a refused switch leaves names the Start's row, so selecting that row again keeps it
  const offerOnly = { ...noOutcome, rowId: "setup:p1", previous: { config: cfg, presetId: null, decision: null } };
  assert.equal(outcomeAfterSelect(offerOnly, "setup:p1"), offerOnly);
  assert.deepEqual(outcomeAfterSelect({ ...offerOnly, rowId: null }, "setup:p1"), noOutcome, "an offer with no row would go on any click");
  assert.match(cardSource, /if \(outcome\.previous\) patchOutcome\(\{ rowId: row, previous: offered\(outcome\.previous\) \}\);/); }
// The owner-fixed confirmation stands alone; a re-bind that has to wait is its own orange note.
{ const { DefaultSavedNote } = await load("src/components/home/TopCard.tsx");
  const saved = renderToStaticMarkup(createElement(DefaultSavedNote, { note: null }));
  assert.match(saved, />Auto-Start Default Saved</);
  assert.doesNotMatch(saved, /orange/);
  const waits = renderToStaticMarkup(createElement(DefaultSavedNote, { note: "Auto-start still launches the previous default." }));
  assert.match(waits, /<p[^>]*>Auto-Start Default Saved<\/p><span[^>]*line-clamp-3[^>]*text-orange-400[^>]*>Auto-start still launches the previous default\.<\/span>/);
  assert.match(cardSource, /setDefaultNote\(\{ note: saved\.note \}\)/); }
// A delete confirms in the server panel, inline, on the notice slot's one line: the question, then
// what it breaks, and Cancel beside the delete button.
{ const { deleteNotice, NOTICE_RANK } = await load("src/components/home/TopCard.tsx");
  const asked = [];
  const deletion = (extra = {}) => ({ key: "model:/m/a.gguf", kind: "model", name: "a.gguf", size: "4.9 GB", folder: "/m", uses: { presets: [], other: [] },
    step: "armed", onAcknowledge: () => asked.push("acknowledge"), onConfirmDelete: () => asked.push("delete"), onCancel: () => asked.push("cancel"), ...extra });
  const slot = (d) => renderToStaticMarkup(createElement(TopCardView, props({ notices: [deleteNotice(d)] }))).match(/<div data-notice-slot[\s\S]*?<\/div><\/div>/)?.[0] ?? "";
  const plain = slot(deletion());
  assert.match(plain, /Delete a\.gguf \(4\.9 GB\) from \/m\?/);
  assert.match(plain, />Cancel<\/button>[\s\S]*>Delete<\/button>|>Delete<\/button>[\s\S]*>Cancel<\/button>/);
  // A model something names asks twice. Step 1 names the uses; its Continue… deletes nothing.
  const two = { presets: ["coding-32k", "chat-8k"], other: [] };
  const breaking = slot(deletion({ uses: two }));
  assert.match(breaking, /2 presets use it: coding-32k, chat-8k\. Deleting breaks them\./);
  assert.match(breaking, />Cancel<\/button>[\s\S]*>Continue…<\/button>/);
  assert.doesNotMatch(breaking, />Delete<\/button>|Delete model and break/, "step 1 deletes nothing");
  assert.match(slot(deletion({ uses: { presets: ["coding-32k"], other: [] } })), /1 preset uses it: coding-32k\. Deleting breaks it\.[\s\S]*>Continue…</);
  // Step 2: the delete button names the break, first on the line, where Continue… was not; one Cancel.
  const confirmed = slot(deletion({ uses: two, step: "acknowledged" }));
  assert.match(confirmed, /Delete a\.gguf anyway\? It breaks 2 presets: coding-32k, chat-8k\./);
  assert.match(confirmed, />Delete model and break 2 presets</);
  assert.doesNotMatch(confirmed, />Delete<\/button>|Continue…/);
  assert.match(confirmed, />Delete model and break 2 presets<\/button>[\s\S]*>Cancel<\/button>/);
  assert.equal(confirmed.split(">Cancel</button>").length - 1, 1);
  assert.match(slot(deletion({ uses: { presets: ["coding-32k"], other: [] }, step: "acknowledged" })), />Delete model and break 1 preset</);
  assert.match(slot(deletion({ uses: { presets: [], other: ["auto-start loads it at login"] } })), /Auto-start loads it at login\. Deleting breaks it\.[\s\S]*>Continue…</);
  assert.match(slot(deletion({ uses: { presets: [], other: ["auto-start loads it at login"] }, step: "acknowledged" })), /Delete a\.gguf anyway\? Auto-start loads it at login\.[\s\S]*>Delete anyway</);
  assert.match(slot(deletion({ kind: "preset", key: "setup:p1", name: "coding-32k", size: null, folder: null })), /Delete coding-32k\?[\s\S]*>Delete</);
  assert.match(slot(deletion({ kind: "partial", key: "model:/m/h.gguf", name: "h.gguf" })), /Delete the partial download h\.gguf \(4\.9 GB\) from \/m\?/);
  // A server serving the model blocks the delete: Cancel only, nothing to acknowledge.
  for (const step of ["armed", "acknowledged"]) {
    const serving = slot(deletion({ uses: { presets: ["coding-32k"], serving: ["ion's server is running it"], other: [] }, step }));
    assert.match(serving, /Stop the server before deleting a\.gguf: ion(?:'|&#x27;)s server is running it\./);
    assert.match(serving, />Cancel<\/button>/);
    assert.doesNotMatch(serving, /Continue…|Delete anyway|Delete model and break|>Delete<\/button>/);
  }
  // A confirmation shown again because what it reviews changed says so first, in orange. The
  // first one does not.
  const again = deleteNotice(deletion({ note: "changed" }));
  assert.notEqual(again.text, deleteNotice(deletion()).text);
  assert.ok(again.text.endsWith(deleteNotice(deletion()).text), "the question follows the note");
  assert.equal(again.tone, "text-orange-300");
  assert.equal(deleteNotice(deletion()).tone, "text-zinc-200");
  const servingAgain = deleteNotice(deletion({ note: "changed", uses: { presets: [], serving: ["ion's server is running it"], other: [] } }));
  assert.ok(servingAgain.text.startsWith(again.text.slice(0, again.text.indexOf("Delete a.gguf"))), "a server that started since says so too");
  assert.match(slot(deletion({ step: "checking" })), /Checking what uses a\.gguf…/);
  assert.match(slot(deletion({ step: "deleting" })), /Deleting a\.gguf…/);
  // It waits on a click, as the bind confirmation does: first in the slot's order.
  assert.equal(deleteNotice(deletion()).rank, NOTICE_RANK.bind);
  assert.equal(deleteNotice(deletion()).role, "alert");
  const notice = deleteNotice(deletion({ uses: { presets: ["coding-32k", "chat-8k"], other: [] }, step: "acknowledged" }));
  const buttons = [];
  const collect = (node) => {
    if (Array.isArray(node)) return node.forEach(collect);
    if (!node || typeof node !== "object") return;
    if (node.type === "button" || typeof node.props?.label === "string") buttons.push(node);
    collect(node.props?.children);
  };
  collect(notice.actions);
  buttons.find((b) => (b.props.label ?? b.props.children) === "Delete model and break 2 presets").props.onClick();
  buttons.find((b) => b.props.children === "Cancel").props.onClick();
  assert.deepEqual(asked, ["delete", "cancel"]);
  assert.doesNotMatch(cardSource, /overflow-(?:y-|x-)?(?:auto|scroll)/, "the panel never scrolls"); }
resetStore();
globalThis.fixtureInvoke = async () => null;
console.log("top card: ok");
