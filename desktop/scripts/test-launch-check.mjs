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
assert.match(read("../src/pages/Home.tsx"), /homeRevision\([^\n]*settingsRevision/, "Home keys its checks on Settings saves");
assert.match(read("../src/pages/Settings.tsx"), /bumpSettingsRevision\(\)/, "a Settings save bumps the revision");
// Execute the top card's handlers and render-time decision selection. These checks catch
// ordering and stale-result failures that source-pattern tests cannot.
const ts = require("typescript");
const card = read("../src/components/home/TopCard.tsx");
const compile = code => ts.transpileModule(code, {
  compilerOptions: { target: ts.ScriptTarget.ES2022 },
}).outputText;
const section = (start, end) => {
  const begin = card.indexOf(start), finish = card.indexOf(end, begin + start.length);
  assert.ok(begin >= 0 && finish > begin, `${start} remains testable`);
  return card.slice(begin, finish);
};
const decisionSelection = section("const decisionKey", "const giveUpShown");
const refusalApplies = vm.runInNewContext(compile(`${section("function refusalApplies", "/** While a Start")}
refusalApplies;`));
for (const fromStart of [false, true]) {
  for (const [config, revision, visible] of [
    [pinned, "0:0", true], [{ ...pinned, port: 9000 }, "0:0", false], [pinned, "0:1", false],
  ]) {
    const [pathsRevision, settingsRevision] = revision.split(":");
    const result = vm.runInNewContext(compile(`${decisionSelection}\n({ startDecision, lastStartRefusal });`), {
      current: config, pathsRevision, settingsRevision, checkKey, refusalApplies, editPending: false, answer: null,
      kept: { refusal: { key: checkKey(pinned, "0:0"), decision: refusal("old"), after: null, at: 1, fromStart } },
    });
    assert.equal(result.startDecision?.headline ?? null, visible ? "old" : null, "stale refusal is hidden before effects run");
    assert.equal(result.lastStartRefusal?.headline ?? null, visible && fromStart ? "old" : null, "only a Start's refusal is kept under its heading");
  }
}
assert.match(card, /createPreset\([\s\S]*?isRefused\(outcome\)/, "a refused save is shown, not treated as saved");
const saveHandler = section("const writePreset", "const handleSetDefault");
{
  const patches = [], saving = [], saved = [];
  const outcome = { status: "refused", decision: refusal("Save refused") };
  const savingRef = { current: false };
  await vm.runInNewContext(compile(`${saveHandler}\nhandleCreate("Example");`), {
    rowId: "model:/m.gguf", setupName: null, current: pinned, currentConfirmation: null, savingRef, setupId: () => null, props: {}, setDefaultNote() {},
    useAppStore: { getState: () => ({ pathsBusy: false, pathsRevision: 0 }) }, decisionKey: "k", currentKey: "c", cardRow: "model:/m.gguf",
    setError() {}, errorText: (e) => { throw e; }, patchOutcome: p => patches.push(p), setSaving: b => saving.push(b),
    setConfirmation() {}, setGiveUp() { throw new Error("a refusal that is not transient is no give-up"); }, giveUpOf() {},
    queue: { answer: () => null, recheck() { throw new Error("no recheck"); } }, onSaved: () => saved.push(true),
    isBindConfirmation: o => o.status === "confirm_nonloopback", isRefused: o => o.status === "refused",
    api: { async createPreset() { assert.deepEqual([patches[0].refusal, patches[0].error], [null, null], "a retry clears the previous refusal before IPC"); return outcome; } },
  });
  const shownRefusal = patches.at(-1).refusal;
  assert.deepEqual([shownRefusal.decision, shownRefusal.key, shownRefusal.fromStart], [outcome.decision, "k", false], "a save's refusal is no Start's");
  assert.deepEqual(saved, [], "a refused save does not reload the setups");
  assert.deepEqual(saving, [true, false]);
  assert.equal(savingRef.current, false);
}
// Save to "name" writes the selected preset under its own name; a saved write reloads the presets
// and takes a click that waited on the unsaved changes on to its row.
{
  const updates = [], order = [];
  const savingRef = { current: false };
  const saved = await vm.runInNewContext(compile(`${saveHandler}\nhandleUpdate(true);`), {
    rowId: "setup:p1", setupName: "coding-32k", current: pinned, currentConfirmation: null, savingRef, setupId: (id) => id.slice("setup:".length),
    props: { leaving: { onProceed: () => order.push("proceed") } }, setDefaultNote() {},
    useAppStore: { getState: () => ({ pathsBusy: false, pathsRevision: 0 }) }, decisionKey: "k", currentKey: "c", cardRow: "setup:p1",
    setError() {}, errorText: (e) => { throw e; }, patchOutcome() {}, setSaving() {}, setConfirmation() {}, setGiveUp() {}, giveUpOf() {},
    queue: { answer: () => null, recheck() {} }, onSaved: () => order.push("reload"),
    isBindConfirmation: o => o.status === "confirm_nonloopback", isRefused: o => o.status === "refused",
    api: { async updatePreset(...args) { updates.push(args.slice(0, 2)); return { id: "p1" }; }, async createPreset() { throw new Error("Save to never creates"); } },
  });
  assert.equal(saved, true);
  assert.deepEqual(updates, [["p1", "coding-32k"]]);
  assert.deepEqual(order, ["reload", "proceed"]);
}
// While ion's own server runs, the switch candidate's check is shown beside the running launch.
assert.match(card, /const restartShown = cardConfig !== null && target === "managed" && check !== null && restartDiff\(server\.launch, check\.launch\) !== null;/,
  "the restart preview is built only for a card that edits a configuration (a selected row, or the running row) while ion's own server runs (how Fit check shows it is checked as rendered in tests/panel-bounds.test.tsx)");
// While a server Home can switch from runs, the top card's check is a replacing check: a preview
// of a switch. It marks no Options field as an error and blocks no save, because a save's own check
// counts no server as replaced; its findings still show, in the neutral tone. A Start's or a save's
// own refusal is no preview and still marks the fields as errors.
const { optionsGate, fieldMarks } = await load("src/lib/launchPolicy.ts");
const switchRefusal = { ...refusal("Switch"), blocks_save: true, findings: [{ field: "ctx_size", text: "Switch finding" }] };
assert.deepEqual(optionsGate(null, switchRefusal, true), { tone: "note", blocksSave: false }, "a refused preview marks no field as an error and blocks no save");
assert.deepEqual(optionsGate(null, switchRefusal, false), { tone: "error", blocksSave: true }, "the same refusal of a plain start marks the fields and blocks a save");
assert.deepEqual(optionsGate(refusal("Start"), switchRefusal, true), { tone: "error", blocksSave: false }, "a Start's own refusal outranks the preview");
assert.deepEqual(optionsGate(null, { ...switchRefusal, transient: true }, false), { tone: "note", blocksSave: true });
assert.deepEqual(optionsGate(null, null, false), { tone: "note", blocksSave: false });
// The top card's own selection, executed: ion's own server or the recognised sign-in server is
// a switch target; any other running server, or none, is not, so its refusal marks and blocks.
const gateSection = section("const target = switchTarget", "const currentConfirmation");
for (const [owner, startDecision, expected] of [
  ["managed", null, { tone: "note", saveBlocked: false, preview: true }],
  ["sign_in", null, { tone: "note", saveBlocked: false, preview: true }],
  [null, null, { tone: "error", saveBlocked: true, preview: false }],
  ["managed", refusal("Start"), { tone: "error", saveBlocked: false, preview: true }],
]) {
  const result = vm.runInNewContext(compile(`${gateSection}\n({ marks, tone, saveBlocked: gate.blocksSave, preview });`), {
    server: { phase: owner === "managed" ? "ready" : "stopped" }, signIn: null, switchTarget: () => owner,
    card: { kind: "config" }, answer: { error: null, check: switchRefusal }, editPending: false, startDecision, kept: { previous: null },
    saveRefused: false, startRefused: startDecision !== null, refusal: null,
    fieldMarks, optionsGate, proposalHints: () => ({}),
  });
  assert.deepEqual({ tone: result.tone, saveBlocked: result.saveBlocked, preview: result.preview }, expected,
    `the top card's gate with ${owner} and ${startDecision ? "a Start refusal" : "no Start refusal"}`);
  assert.equal(result.marks.ctx_size, startDecision ? undefined : "Switch finding", "the preview's findings still show");
}
assert.match(card, /const canSave = [^\n]*!gate\.blocksSave;/, "the save buttons follow the gate, not the preview");
assert.doesNotMatch(card, /blocksSave\(check\)/, "no preview blocks a save");
assert.match(card, /context=\{preview && startDecision === null \? RESTART_CONTEXT : undefined\}/, "a refused preview says that it concerns a restart");
const actionHandler = section("const handleAction", "const writePreset");
const { applyAction, applyPatches, stableKey } = await load("src/lib/launchPolicy.ts");
const { changedExtensions } = await load("src/lib/extensionChanges.ts");
const { conflictKey, patchConflictKey, settingsConflict } = await load("src/lib/settingsEdits.ts");
const conflictBindings = { conflictKey, patchConflictKey, settingsConflict, setSettingsConflict() {} };
const action = { label: "Apply", patch: [{ field: "ctx_size", value: 4096 }, { field: "settings/ctx_size", value: 4096 }] };
for (const mode of ["success", "failure", "newer-edit"]) {
  const order = [], errors = [], changes = [];
  const state = { serverBusy: false, pathsBusy: false, pathsRevision: 0 };
  const currentRef = { current: pinned };
  await vm.runInNewContext(compile(`${actionHandler}\nhandleAction(action);`), {
    action, current: pinned, currentRef, useAppStore: { getState: () => state }, applyAction, applyPatches, stableKey, changedExtensions, ...conflictBindings,
    setServerBusy: b => { state.serverBusy = b; }, setError: e => errors.push(e), errorText: (e, fallback) => e instanceof Error ? e.message : fallback,
    editConfig: c => { order.push("config"); changes.push(c); }, patchOutcome() {},
    bumpSettingsRevision: () => order.push("revision"),
    api: {
      async getSettings() { return { ctx_size: 8192 }; },
      async updateSettings(value, dropMarkers) {
        assert.equal(value.ctx_size, 4096);
        assert.deepEqual(dropMarkers, ["ctx_size"], "an action's Settings patch drops its fields' ion-default record");
        order.push("settings");
        if (mode === "failure") throw new Error("write failed");
        if (mode === "newer-edit") currentRef.current = { ...pinned, port: 9000 };
      },
    },
  });
  assert.equal(state.serverBusy, false);
  if (mode === "success") {
    assert.deepEqual(order, ["settings", "revision", "config"]);
    assert.equal(changes[0].ctx_size, 4096);
  } else {
    assert.equal(changes.length, 0, `${mode} does not overwrite the form`);
    if (mode === "failure") assert.match(errors.at(-1), /write failed/);
  }
}
// A Settings save replaces each extension id it sends, so an action sends only the ids its
// patch changes: an untouched id, whose numbers were rounded when Settings were read, stays
// as stored. A patched id goes whole, its other fields kept, with the same marker argument.
for (const [patch, sent, markers] of [
  [[{ field: "settings/ctx_size", value: 4096 }], {}, ["ctx_size"]],
  [[{ field: "settings/extensions/edit.b/mode", value: "slow" }], { "edit.b": { mode: "slow", level: 1 } }, ["extensions/edit.b/mode"]],
]) {
  const payloads = [];
  const state = { serverBusy: false, pathsBusy: false, pathsRevision: 0 };
  await vm.runInNewContext(compile(`${actionHandler}\nhandleAction(action);`), {
    action: { label: "Apply", patch }, current: pinned, currentRef: { current: pinned }, useAppStore: { getState: () => state },
    applyAction, applyPatches, stableKey, changedExtensions, ...conflictBindings,
    setServerBusy: b => { state.serverBusy = b; }, setError() {}, errorText: (e) => { throw e; },
    editConfig() {}, patchOutcome() {}, bumpSettingsRevision() {},
    api: {
      async getSettings() {
        return { ctx_size: 8192, extensions: JSON.parse('{"opaque.a":{"big":12345678901234567890,"ratio":0.1},"edit.b":{"mode":"fast","level":1}}') };
      },
      async updateSettings(value, dropMarkers) { payloads.push({ value, dropMarkers }); },
    },
  });
  assert.equal(payloads.length, 1);
  const [{ value, dropMarkers }] = payloads;
  assert.deepEqual({ ...value.extensions }, sent, `${patch[0].field} sends only the extension ids it changes`);
  assert.equal(value.ctx_size, patch[0].field === "settings/ctx_size" ? 4096 : 8192);
  assert.deepEqual([...dropMarkers], markers, "the marker argument is the action's Settings fields");
}
// Another window or program changed a Settings field the action sets: nothing of the action is
// applied and no error line shows; the field asks which value to keep. Use mine applies the action
// again; Keep theirs applies it without that field's Settings patch.
const conflictError = { error: { code: "conflict", retryable: true, message: "Settings changed elsewhere.", details: {
  kind: "settings_conflict", revision: "r1", current: { ctx_size: 9000, revision: "r1" }, base_known: true,
  conflicts: [{ field: "ctx_size", base: 8192, theirs: 9000, yours: 4096 }],
} } };
for (const choice of ["mine", "theirs"]) {
  const errors = [], changes = [], payloads = [];
  const state = { serverBusy: false, pathsBusy: false, pathsRevision: 0 };
  const context = vm.createContext({
    action, current: pinned, currentRef: { current: pinned }, useAppStore: { getState: () => state },
    applyAction, applyPatches, stableKey, changedExtensions, conflictKey, patchConflictKey, settingsConflict,
    settingsConflictState: null, setSettingsConflict: (value) => { context.settingsConflictState = value; },
    setServerBusy: b => { state.serverBusy = b; }, setError: e => { if (e !== null) errors.push(e); }, errorText: (e, fallback) => fallback,
    editConfig: c => changes.push(c), patchOutcome() {}, bumpSettingsRevision() {},
    api: {
      async getSettings() { return { ctx_size: payloads.length === 0 ? 8192 : 9000, revision: `r${payloads.length}` }; },
      async updateSettings(value, dropMarkers) {
        payloads.push({ value, dropMarkers });
        if (payloads.length === 1) throw conflictError;
      },
    },
  });
  await vm.runInContext(compile(`${actionHandler}\nhandleAction(action);`), context);
  assert.deepEqual(errors, [], "a Settings conflict is no error line");
  assert.equal(changes.length, 0, "a Settings conflict applies none of the action");
  assert.deepEqual(context.settingsConflictState.open.map(conflictKey), ["ctx_size"]);
  // A choice while paths are busy is refused and keeps the conflict, never dropping the action.
  state.pathsBusy = true;
  vm.runInContext(`chooseSettingsConflict(settingsConflictState.open[0], ${JSON.stringify(choice)});`, context);
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(context.settingsConflictState?.open.map(conflictKey), ["ctx_size"], "a busy choice keeps the conflict");
  assert.equal(payloads.length, 1);
  state.pathsBusy = false;
  vm.runInContext(`chooseSettingsConflict(settingsConflictState.open[0], ${JSON.stringify(choice)});`, context);
  for (let i = 0; i < 5; i++) await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(context.settingsConflictState, null, `${choice} settles the conflict`);
  if (choice === "mine") {
    assert.equal(payloads.length, 2);
    assert.equal(payloads[1].value.ctx_size, 4096);
    assert.equal(payloads[1].value.revision, "r1", "Use mine saves again from a fresh copy");
  } else {
    assert.equal(payloads.length, 1, "Keep theirs sends no Settings patch for the field");
  }
  assert.equal(changes.length, 1, `${choice} applies the action's own patch`);
  assert.equal(state.serverBusy, false);
}
console.log("launch check checks passed");
