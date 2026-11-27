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

const { TopCardView, cardGate } = await load("src/components/home/TopCard.tsx");
const { exitView } = await load("src/components/home/StartProgress.tsx");
const { LlamaOptionsFields } = await load("src/components/LlamaOptionsFields.tsx");
const base = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const cfg = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} };
const card = { kind: "config", rowId: "setup:p1", config: cfg, label: "Last used", setupName: "Long context" };
const view = (kind, extra = {}) => ({ kind, text: "", context: 32768, rechecking: false, pending: false, checkedAt: null, ...extra });
const props = (extra = {}) => ({ card, view: view("fits"), decision: null, canStart: true, format: "GGUF", badge: null, options: createElement("div", null, "OPTIONS"), optionsOpen: false, running: null, switchCheck: null, stopping: null, previous: null,
  onStart() {}, onStop() {}, onRecheck() {}, onAction() {}, onStartPrevious() {}, onSaveSetup() {}, onCopyKey() {}, onClearSelection() {}, ...extra });
const html = (extra) => renderToStaticMarkup(createElement(TopCardView, props(extra)));
const startButton = (markup) => markup.match(/<button[^>]*>(?:Start server|Checking…|Switching…)<\/button>/)?.[0] ?? null;
const disabled = / disabled=""/;
assert.match(html(), /Fits · context 32,768/);
assert.doesNotMatch(startButton(html()), disabled);
assert.match(html(), /Long context/, "the card names its setup");
assert.match(html(), /GGUF/);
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
assert.match(html({ view: view("doesnt_fit"), decision: refusal, canStart: false }), /<button[^>]*>Use 8,192 tokens and recheck<\/button>/, "a refusal's actions are buttons");
assert.match(html({ view: view("fits", { pending: true }) }), /Checking again…/);
assert.match(html({ view: view("fits", { checkedAt: Date.UTC(2026, 10, 25, 12, 0, 5) }) }), /Checked \d\d:\d\d:\d\d/);
assert.match(html({ badge: "Bold" }), /<span data-badge[^>]*>Bold<\/span>/);
assert.doesNotMatch(html({ view: view("doesnt_fit"), badge: null }), /data-badge/);
assert.match(html({ view: view("doesnt_fit"), badge: "Bold" }), /data-badge/, "the badge does not depend on the row state");
const running = { owner: "managed", model: "a.gguf", endpoint: "127.0.0.1:8080", context: 16384, engine: "llamacpp", keyStatus: null };
const runningCard = { kind: "running", owner: "managed", rowId: "setup:p1" };
// a selection while Herd's own server runs: the running server stays shown with Stop, and Start is the switch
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
assert.match(html({ running, view: view("doesnt_fit"), decision: refusal, canStart: false, context: RESTART_CONTEXT }), new RegExp(`${RESTART_CONTEXT}[\\s\\S]*Needs more memory\\.`));
assert.doesNotMatch(html({ view: view("doesnt_fit"), decision: refusal, canStart: false }), new RegExp(RESTART_CONTEXT));
const signInCard = { kind: "running", owner: "sign_in", rowId: "setup:p1" };
const signInRunning = { ...running, owner: "sign_in", context: null };
assert.match(html({ card: signInCard, running: signInRunning }), /Started by Herd(?:'|&#x27;)s sign-in task/, "the owner line names Herd's sign-in task");
assert.match(html({ card: signInCard, running: signInRunning }), /<button[^>]*>Stop<\/button>/, "the sign-in server's stop button reads Stop");
assert.doesNotMatch(html({ card: signInCard, running: signInRunning, view: view("fits", { context: null }) }), /context \d/, "the sign-in task's server has no launch record, so no context");
assert.match(html({ running: signInRunning }), /<button[^>]*>Stop<\/button>/, "the switch candidate's running line has Stop too");
assert.match(read("../src/components/home/TopCard.tsx"), /stopSignInServer\(/, "Stop on a sign-in server ends the task");
assert.match(html({ card: runningCard, running }), /Stop[\s\S]*127\.0\.0\.1:8080|127\.0\.0\.1:8080[\s\S]*Stop/);
assert.match(html({ card: runningCard, running }), /context 16,384/, "values from the running server's launch record");
assert.match(html({ card: runningCard, running }), /Open chat/);
assert.match(html({ card: runningCard, running }), /Copy API key/);
assert.doesNotMatch(html({ card: runningCard, running: { ...running, engine: "mlx" } }), /Open chat|Copy API key/);
assert.match(html({ card: runningCard, running: { ...running, keyStatus: { status: "own_key" } } }), /passes its own API key option/);
assert.match(html({ previous: cfg, view: view("doesnt_fit"), decision: refusal, canStart: false }), /Start the previous configuration/);
// neutral marks for an admitted decision, with Options open
const options = { ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null };
const marked = createElement(LlamaOptionsFields, { options, onChange() {}, onValidity() {}, note: "", marks: { ctx_size: "Chosen automatically: 32,768 tokens fit." }, hints: {}, tone: "note" });
const open = html({ optionsOpen: true, options: marked, decision: { ...base, findings: [{ field: "ctx_size", value: "32768", provenance: null, limit: null, text: "Chosen automatically: 32,768 tokens fit." }] } });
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
assert.match(startButton(unanswered), / disabled=""[^>]*>Checking…/, "with no answer yet, free Herd included, the card is Checking and Start waits");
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
for (const [press, command] of [[(p) => p.onStart(), "start_server"], [(p) => p.onSaveSetup("Plain"), "create_preset"]]) {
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
assert.deepEqual(giveUpOf(later, 4), { headline: "Still checking.", checkingFiles: false, after: 4 });
const shown = withGiveUp(view("fits"), true, giveUpOf(later, 4));
assert.deepEqual([shown.view.kind, shown.view.text, shown.canStart], ["cant_check", "Still checking.", false]);
const shownHtml = html({ view: shown.view, canStart: shown.canStart, decision: base });
assert.match(shownHtml, /Couldn(?:'|&#x27;)t check: Still checking\.[\s\S]*Try again/, "the headline is shown, with Try again");
assert.match(startButton(shownHtml), disabled);
assert.doesNotMatch(shownHtml, /rose-/, "a transient refusal is never drawn as an error");
const files = giveUpOf({ ...later, headline: "Checked 1.0 GB of 2.0 GB so far.", findings: [{ field: "model_path", value: null, provenance: null, limit: "checking_files", text: "" }] }, null);
assert.match(startButton(html({ view: withGiveUp(view("fits"), true, files).view, canStart: false })), / disabled=""[^>]*>Checking…/);
assert.match(html({ view: withGiveUp(view("fits"), true, files).view, canStart: false }), /Checked 1\.0 GB of 2\.0 GB so far\./);
assert.deepEqual(withGiveUp(view("fits"), true, null), { view: view("fits"), canStart: true });
// no second memory estimate, no bytes
assert.doesNotMatch(html({ view: view("doesnt_fit"), decision: refusal, canStart: false }), /Estimated memory fit/);
for (const k of ["fits", "tight", "checking", "doesnt_fit", "setup"]) assert.doesNotMatch(html({ view: view(k) }), /bytes/);
assert.doesNotMatch(html(), /rose-/);
// an exit after the user's own Stop is no failure
assert.deepEqual(exitView({ id: 3, code: 1, signal: null, message: "exited with code 1" }, true), { kind: "stopped" });
assert.deepEqual(exitView({ id: 3, code: 1, signal: null, message: "exited with code 1" }, false), { kind: "failed", reason: "exited with code 1" });
assert.deepEqual(exitView({ id: 3, code: 0, signal: null, message: "exited", stop_reason: { source: "herd", headline: "h" } }, true), { kind: "policy_stop" });
console.log("top card: ok");
