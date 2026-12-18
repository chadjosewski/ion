// Field states and their wording: a user value, an Ion default, a value chosen automatically
// with its reason, and the engine's choice; Ion-default marks, Keep and the notice appear only
// when a registered advisor may replace Ion defaults.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
// `entry` is a file, or { source } for an entry written here; each load is a fresh module.
async function load(entry) {
  const result = await build({
    absWorkingDir: root, bundle: true, write: false,
    ...(typeof entry === "string" ? { entryPoints: [entry] } : { stdin: { contents: entry.source, resolveDir: root, loader: "ts" } }),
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
  const filename = typeof entry === "string" ? entry : "fixture-entry.ts";
  vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename })(module, module.exports, require);
  return module.exports;
}
// Answers by command; every call is recorded.
const answers = {};
const calls = [];
globalThis.fixtureInvoke = async (command, args) => { calls.push({ command, args }); return answers[command] ?? null; };
const read = (f) => readFileSync(new URL(f, import.meta.url), "utf8");

const fields = await load("src/lib/fieldStates.ts");
const { reasonLine, proposalText, proposalHints, showsIonDefaults, showsDefaultsNotice, ionDefaultState,
  blankFieldsNote, restartDiff, ION_DEFAULT_LABEL, CHOSEN_LABEL, ENGINE_SELECTED } = fields;
const { serverContext } = await load("src/lib/contextCapacity.ts");
const { PROVENANCE_LABEL } = await load("src/lib/launchPolicy.ts");

// Wording.
assert.equal(ION_DEFAULT_LABEL, "Ion default");
assert.equal(PROVENANCE_LABEL.ion_default, ION_DEFAULT_LABEL, "the mark and the finding label agree");
assert.equal(CHOSEN_LABEL, `Chosen by a ${PROVENANCE_LABEL.extension}`);
assert.equal(ENGINE_SELECTED, "Engine-selected at startup");
const chosen = { extension_id: "example.advisor", option: "--ctx-size", values: ["4096"], reason: "fits the example budget", replaces: ["--ctx-size", "8192"], field: "ctx_size" };
assert.equal(proposalText(chosen), "Chosen by a launch policy extension: 4096 — fits the example budget");
assert.equal(proposalText({ ...chosen, values: [], reason: "" }), "Chosen by a launch policy extension: --ctx-size");

// A reason stays one line of at most 300 characters.
assert.equal(reasonLine("two\nlines here\u0007"), "two lines here");
const long = reasonLine("x".repeat(500));
assert.equal(Array.from(long).length, 300);
assert.ok(long.endsWith("…"));
assert.equal(reasonLine("y".repeat(300)), "y".repeat(300), "a reason at the limit is kept whole");

// Hints go to the field a proposal sets, the first one winning; other options set no field.
const other = { ...chosen, option: "--parallel", values: ["2"], field: null };
assert.deepEqual(proposalHints([chosen, other, { ...chosen, values: ["2048"] }]), { ctx_size: proposalText(chosen) });
assert.deepEqual(proposalHints(undefined), {});

// Gating: free Ion (no advisor that may replace defaults) shows nothing new.
const defaults = { fields: { ctx_size: 8192 }, shipped: { ctx_size: 8192, n_gpu_layers: 99 }, notice: true };
const on = { replaces_ion_defaults: true };
const off = { replaces_ion_defaults: false };
for (const features of [null, undefined, off]) {
  assert.equal(showsIonDefaults(features), false);
  assert.equal(showsDefaultsNotice(defaults, features), false, "no notice without such an advisor");
  assert.equal(ionDefaultState("ctx_size", 8192, defaults, features), null, "no mark or Keep without such an advisor");
  assert.equal(blankFieldsNote("Blank fields use the defaults from Settings.", features), "Blank fields use the defaults from Settings.");
}
assert.equal(showsDefaultsNotice(defaults, on), true);
assert.equal(showsDefaultsNotice({ ...defaults, notice: false }, on), false, "the notice shows once");
assert.equal(showsDefaultsNotice(null, on), false);
assert.match(blankFieldsNote("Blank fields use the defaults from Settings.", on), /^Blank fields use the defaults from Settings\. A launch policy extension may choose a value in place of an Ion default\.$/);

// Field states in Settings.
assert.deepEqual(ionDefaultState("ctx_size", 8192, defaults, on), { kind: "ion_default", value: 8192 });
assert.deepEqual(ionDefaultState("ctx_size", 4096, defaults, on), { kind: "user", shipped: 8192 }, "an edited value is the user's; Use Ion default restores");
assert.deepEqual(ionDefaultState("ctx_size", null, defaults, on), { kind: "user", shipped: 8192 });
assert.deepEqual(ionDefaultState("n_gpu_layers", 99, defaults, on), { kind: "user", shipped: 99 }, "an unmarked value equal to the shipped one is still the user's");
assert.equal(ionDefaultState("threads", 4, defaults, on), null, "a field with no Ion default shows nothing");

// Server context wording: chosen automatically, Ion default, user value, engine-selected.
const llama = { os: "windows", engine: "llamacpp" };
const config = { model_path: "/m.gguf", host: "127.0.0.1", port: 8080 };
assert.equal(serverContext(config, { ctx_size: 8192 }, llama, { chosen: "4096" }), "4,096 tokens chosen by a launch policy extension");
assert.equal(serverContext(config, { ctx_size: 8192 }, llama, { ionDefault: true }), "8,192 tokens requested (Ion default)");
assert.equal(serverContext(config, { ctx_size: 8192 }, llama, { ionDefault: false }), "8,192 tokens requested");
assert.equal(serverContext({ ...config, ctx_size: 2048 }, { ctx_size: 8192 }, llama, { ionDefault: true }), "2,048 tokens requested", "a launch value is the user's");
assert.equal(serverContext(config, { ctx_size: null }, llama), ENGINE_SELECTED);
assert.equal(serverContext(config, { ctx_size: 8192 }, { os: "macos", engine: "mlx" }, { chosen: "4096" }), "Grows with the conversation (MLX)");

// Restart preview: what a restart would change, line by line.
const record = (ctx, provenance) => ({ engine: "llamacpp", program: "/e/llama-server", program_source: null,
  args: [{ provenance: "ion", words: ["--model", "/m.gguf"], note: null }, { provenance, words: ["--ctx-size", ctx], note: null }], env: [], config_files: [] });
assert.deepEqual(restartDiff(record("8192", "ion_default"), record("8192", "ion_default")), { same: true, added: [], removed: [] });
assert.deepEqual(restartDiff(record("8192", "ion_default"), record("4096", "extension")),
  { same: false, added: ["launch policy extension: --ctx-size 4096"], removed: ["Ion default: --ctx-size 8192"] });
assert.equal(restartDiff(undefined, record("8192", "settings")), null);
assert.equal(restartDiff(record("8192", "settings"), undefined), null, "no preview without a provider's check");
// The engine sees words, not sources: a kept Ion default now from Settings is the same launch.
for (const [from, to] of [["ion_default", "settings"], ["settings", "ion_default"], ["extension", "settings"]]) {
  assert.deepEqual(restartDiff(record("8192", from), record("8192", to)), { same: true, added: [], removed: [] }, `${from} to ${to}`);
}
assert.deepEqual(restartDiff(record("8192", "ion_default"), { ...record("8192", "ion_default"), program: "/e/other" }),
  { same: false, added: ["Program: /e/other"], removed: ["Program: /e/llama-server"] });

// Rendering: the restart preview and the chosen-value hint.
const { RestartPreview } = await load("src/components/DecisionPanel.tsx");
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [] };
const preview = renderToStaticMarkup(createElement(RestartPreview, { check: { ...admit, applied: [chosen], launch: record("4096", "extension") }, running: record("8192", "ion_default") }));
assert.match(preview, /If you restart the server now/);
assert.match(preview, /Ion default: --ctx-size 8192/);
assert.match(preview, /launch policy extension: --ctx-size 4096/);
assert.match(preview, /Chosen by a launch policy extension: 4096 — fits the example budget/);
assert.match(preview, /running server keeps its settings/);
assert.equal(renderToStaticMarkup(createElement(RestartPreview, { check: { ...admit, applied: [] }, running: record("8192", "settings") })), "",
  "free Ion: no provider checked the launch, so no preview");
assert.match(renderToStaticMarkup(createElement(RestartPreview, { check: { ...admit, applied: [], launch: record("8192", "settings") }, running: record("8192", "ion_default") })),
  /A restart would start the same launch as the running server/, "a kept default is no change");
// A refusal of a restart says what it is about.
const { DecisionPanel, RESTART_CONTEXT } = await load("src/components/DecisionPanel.tsx");
const refused = { ...admit, outcome: "refuse", headline: "Example refusal." };
assert.match(renderToStaticMarkup(createElement(DecisionPanel, { decision: refused, context: RESTART_CONTEXT })),
  /If you restart the server now<\/div><span[^>]*font-semibold[^>]*>Example refusal\./);
assert.doesNotMatch(renderToStaticMarkup(createElement(DecisionPanel, { decision: refused })), /restart/);
const { LlamaOptionsFields } = await load("src/components/LlamaOptionsFields.tsx");
const fieldsHtml = (options) => renderToStaticMarkup(createElement(LlamaOptionsFields, { options, onChange() {}, onValidity() {}, note: "Note.", hints: proposalHints([chosen]) }));
assert.match(fieldsHtml({}), /Chosen by a launch policy extension: 4096 — fits the example budget/);
assert.doesNotMatch(fieldsHtml({ ctx_size: 2048 }), /Chosen by/, "a field the user set shows no chosen value");
// One row per field: the help sits behind a tip, not in a paragraph under the field.
assert.match(fieldsHtml({}), /aria-label="Help: Context size"/);
assert.match(fieldsHtml({}), /aria-label="Help: Extra arguments"/);
assert.doesNotMatch(fieldsHtml({}), /Tokens of conversation the model can hold/, "the field help shows only in its tip");
assert.doesNotMatch(fieldsHtml({}), /Split like a shell command line/, "the quoting help shows only in its tip");
const { RuntimeFields, GenerationFields, AdvancedOptionsFields } = await load("src/components/AdvancedOptionsFields.tsx");
const advancedProps = { value: null, onChange() {}, onValidity() {} };
const runtimeHtml = renderToStaticMarkup(createElement(RuntimeFields, advancedProps));
const generationHtml = renderToStaticMarkup(createElement(GenerationFields, advancedProps));
for (const html of [runtimeHtml, generationHtml, renderToStaticMarkup(createElement(AdvancedOptionsFields, advancedProps))]) {
  assert.doesNotMatch(html, /<details/, "the groups are plain rows, not collapsible");
}
assert.match(runtimeHtml, /Batch size/);
assert.match(runtimeHtml, /Load mode/);
assert.match(runtimeHtml, /aria-label="Help: Batch size"/);
assert.doesNotMatch(runtimeHtml, /Stop strings/);
assert.match(generationHtml, /Stop strings/);
assert.doesNotMatch(generationHtml, /Batch size/);

// The Ion-default controls, with the providers' features and the shared Ion-default state
// already known, as when a page opens after the app asked.
const ionDefaults = async (features) => {
  const module = await load({ source: 'export * from "./src/components/IonDefaults.tsx"; export { useAppStore } from "./src/store/appStore.ts";' });
  answers.get_launch_policy_features = features;
  if (features) await module.loadLaunchPolicyFeatures();
  // Server rendering reads a store's initial state, so the shared state is set there.
  Object.assign(module.useAppStore.getInitialState(), { ionDefaults: defaults });
  const control = (value) => renderToStaticMarkup(createElement(module.IonDefaultControl, { field: "ctx_size", value, onValue() {} }));
  return { module, notice: renderToStaticMarkup(createElement(module.IonDefaultsNotice)), control };
};
{ // Before the features are known, and in free Ion, nothing new shows.
  for (const features of [null, off, { ...off, checks_launches: true }]) {
    const { notice, control } = await ionDefaults(features);
    assert.equal(notice, "", "no notice");
    assert.equal(control(8192), "", "no mark or Keep");
    assert.equal(control(4096), "", "no Use Ion default");
  }
}
const v3 = await ionDefaults({ ...on, checks_launches: true });
assert.match(v3.notice, /Ion now marks its own defaults[\s\S]*Dismiss/);
assert.match(v3.control(8192), /Ion default<\/span><button[^>]*>Keep<\/button>/, "an Ion default shows its mark and Keep");
assert.doesNotMatch(v3.control(8192), /Use Ion default/);
assert.match(v3.control(4096), /<button[^>]*>Use Ion default \(8,192\)<\/button>/, "a user value offers Use Ion default");
assert.doesNotMatch(v3.control(4096), /Keep|Confirm/, "restoring asks first, inline");
Object.assign(v3.module.useAppStore.getInitialState(), { ionDefaults: { ...defaults, notice: false } });
assert.equal(renderToStaticMarkup(createElement(v3.module.IonDefaultsNotice)), "", "a dismissed notice stays away");

// The control's buttons: Keep acts at once; Use Ion default asks inline, then Confirm or Cancel.
const { IonDefaultControlView, IonDefaultsNoticeView, keepIonDefault, restoreIonDefault, dismissDefaultsNotice } = v3.module;
const buttons = (element, found = []) => {
  if (Array.isArray(element)) { for (const child of element) buttons(child, found); return found; }
  if (!element || typeof element !== "object") return found;
  if (element.type === "button") found.push({ text: [element.props.children].flat().join(""), props: element.props });
  buttons(element.props?.children, found);
  return found;
};
const pressed = [];
const handlers = { onKeep: () => pressed.push("keep"), onAsk: () => pressed.push("ask"), onConfirm: () => pressed.push("confirm"), onCancel: () => pressed.push("cancel") };
const view = (props) => buttons(IonDefaultControlView({ busy: false, error: null, confirming: false, ...handlers, ...props }));
const press = (list, text) => { const button = list.find((b) => b.text === text); assert.ok(button, `${text} is offered`); button.props.onClick(); };
press(view({ state: { kind: "ion_default", value: 8192 } }), "Keep");
press(view({ state: { kind: "user", shipped: 8192 } }), "Use Ion default (8,192)");
const asking = view({ state: { kind: "user", shipped: 8192 }, confirming: true });
assert.deepEqual(asking.map((b) => b.text), ["Confirm", "Cancel"]);
press(asking, "Confirm");
press(asking, "Cancel");
assert.deepEqual(pressed, ["keep", "ask", "confirm", "cancel"]);
assert.match(renderToStaticMarkup(createElement(IonDefaultControlView, { state: { kind: "user", shipped: 8192 }, confirming: true, busy: false, error: null, ...handlers })),
  /Replace this value with 8,192\?/);
assert.ok(view({ state: { kind: "ion_default", value: 8192 }, busy: true }).every((b) => b.props.disabled), "no second action while one runs");
assert.ok(view({ state: { kind: "ion_default", value: 8192 }, disabled: true }).every((b) => b.props.disabled), "disabled while Settings saves");
let dismissed = 0;
press(buttons(IonDefaultsNoticeView({ busy: false, error: null, onDismiss: () => dismissed++ })), "Dismiss");
assert.equal(dismissed, 1);

// The actions call the Ion-default commands and share their answer.
const updated = { ...defaults, notice: false };
for (const command of ["keep_setting_value", "use_ion_default", "dismiss_defaults_notice"]) answers[command] = updated;
const shared = [], restored = [];
calls.length = 0;
await keepIonDefault("ctx_size", (d) => shared.push(d));
await restoreIonDefault("n_gpu_layers", 99, (d) => shared.push(d), (value) => restored.push(value));
await dismissDefaultsNotice((d) => shared.push(d));
assert.deepEqual(calls, [
  { command: "keep_setting_value", args: { field: "ctx_size" } },
  { command: "use_ion_default", args: { field: "n_gpu_layers" } },
  { command: "dismiss_defaults_notice", args: undefined },
]);
assert.deepEqual(shared, [updated, updated, updated]);
assert.deepEqual(restored, [99], "the form shows the restored value");

// Pages: inline actions only, wired to the Ion-default commands.
const ion = read("../src/components/IonDefaults.tsx");
for (const call of ["api.keepSettingValue(field)", "api.restoreIonDefault(field)", "api.dismissDefaultsNotice()"]) {
  assert.ok(ion.includes(call), `${call} is wired`);
}
for (const file of ["../src/components/IonDefaults.tsx", "../src/pages/Settings.tsx", "../src/pages/settings/ServerDefaults.tsx", "../src/pages/settings/Autostart.tsx",
  "../src/pages/settings/Paths.tsx", "../src/pages/settings/HuggingFace.tsx", "../src/pages/settings/Reset.tsx", "../src/pages/Home.tsx", "../src/components/home/TopCard.tsx",
  "../src/components/home/ModelList.tsx"]) {
  assert.doesNotMatch(read(file), /window\.confirm|\bconfirm\(/, `${file} confirms inline`);
}
// Settings' Server defaults section.
const settingsPage = read("../src/pages/settings/ServerDefaults.tsx");
assert.match(settingsPage, /<IonDefaultControl field="ctx_size"/);
assert.match(settingsPage, /<IonDefaultControl field="n_gpu_layers"/);
assert.match(settingsPage, /<IonDefaultsNotice \/>/);
assert.match(read("../src/components/home/TopCard.tsx"), /const hints = proposalHints\(check\?\.applied\);[\s\S]*<LlamaOptionsFields[^>]*hints=\{hints\}/,
  "the top card shows each value its check chose");

// Settings placeholders reload, and a mark of an admitted decision is a neutral note.
assert.match(read("../src/components/LlamaOptionsFields.tsx"), /useEffect\([\s\S]*?getSettings[\s\S]*?settingsRevision/, "placeholders reload after a Settings change");
const { IntField } = await load("src/components/IntField.tsx");
const note = renderToStaticMarkup(createElement(IntField, { name: "ctx_size", bounds: { min: 0, max: 1048576 }, value: null, onChange() {}, onValidity() {}, mark: "Chosen automatically.", tone: "note" }));
assert.match(note, /Chosen automatically\./);
assert.doesNotMatch(note, /rose-/);
assert.match(note, /aria-invalid="false"/);
const error = renderToStaticMarkup(createElement(IntField, { name: "ctx_size", bounds: { min: 0, max: 1048576 }, value: null, onChange() {}, onValidity() {}, mark: "Too large." }));
assert.match(error, /rose-/);
console.log("field state checks passed");
