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

const { ModelListView, setupBanner } = await load("src/components/home/ModelList.tsx");
const gb = 1024 ** 3;
const model = (name, size = 4.9 * gb) => ({ name, path: `/m/${name}`, size_bytes: size, context_length: 131072, incomplete: null });
const row = (id, kind, m, extra = {}) => ({ id, kind, model: m, preset: kind === "setup" ? { id: id.slice(6), name: "Long context" } : null, config: {}, isDefault: false, ...extra });
const a = model("a.gguf"), b = model("b.gguf", 12.1 * gb), c = model("c.gguf"), d = model("d.gguf"), e = model("e.gguf"), g = model("g.gguf");
const rows = [row("model:/m/a.gguf", "model", a), row("setup:p1", "setup", a), row("model:/m/b.gguf", "model", b), row("model:/m/c.gguf", "model", c), row("model:/m/d.gguf", "model", d), row("model:/m/e.gguf", "model", e), row("model:/m/g.gguf", "model", g)];
const v = (kind, extra = {}) => ({ kind, text: "", context: 32768, rechecking: false, pending: false, checkedAt: null, ...extra });
const views = { "model:/m/a.gguf": v("fits"), "setup:p1": v("doesnt_fit", { text: "needs about 6 GB more GPU memory" }), "model:/m/b.gguf": v("not_measured"),
  "model:/m/c.gguf": v("tight", { context: 8192 }), "model:/m/d.gguf": v("cant_check", { text: "Still checking." }), "model:/m/e.gguf": v("checking"), "model:/m/g.gguf": v("fits", { rechecking: true }) };
const props = (extra = {}) => ({ rows, views, selected: null, runningRowId: null, switching: false, engine: "llamacpp", badges: {}, setupBanner: null, incomplete: [], totalBytes: 40 * gb, onSelect() {}, onMeasure() {}, onRecheck() {}, onRecheckSetup() {}, ...extra });
const html = (extra) => renderToStaticMarkup(createElement(ModelListView, props(extra)));
const rowHtml = (markup, id) => markup.split(`data-row-id="${id}"`)[1].split("data-row-id=")[0];
const all = html();
assert.match(rowHtml(all, "model:/m/a.gguf"), /✓ fits · context 32,768/);
assert.match(rowHtml(all, "model:/m/c.gguf"), /◐ tight · context 8,192/);
assert.match(rowHtml(all, "model:/m/b.gguf"), /○ not measured yet[\s\S]*Measure/);
assert.match(rowHtml(all, "model:/m/d.gguf"), /Couldn(?:'|&#x27;)t check: Still checking\.[\s\S]*Try again/);
assert.match(rowHtml(all, "model:/m/e.gguf"), /checking fit…/);
assert.match(rowHtml(all, "model:/m/g.gguf"), /rechecking/);
// The recheck label has its own fixed slot on every row, so showing it never moves the row's text or controls.
const slot = (markup) => markup.match(/<span[^>]*data-recheck-slot[^>]*>([^<]*)<\/span>/);
for (const id of ["model:/m/a.gguf", "setup:p1", "model:/m/b.gguf", "model:/m/c.gguf", "model:/m/d.gguf", "model:/m/e.gguf", "model:/m/g.gguf"]) {
  assert.notEqual(slot(rowHtml(all, id)), null, `${id} reserves the recheck slot`);
}
assert.equal(slot(rowHtml(all, "model:/m/g.gguf"))[1], "rechecking");
assert.equal(slot(rowHtml(all, "model:/m/a.gguf"))[1], "", "an idle slot stays empty");
assert.equal(slot(rowHtml(all, "model:/m/e.gguf"))[1], "", "a checking row shows its spinner, not the label");
assert.equal(slot(rowHtml(all, "model:/m/a.gguf"))[0].replace(/>[^<]*</, "><"), slot(rowHtml(all, "model:/m/g.gguf"))[0].replace(/>[^<]*</, "><"), "the slot is the same element whether or not it is rechecking");
assert.equal((rowHtml(all, "model:/m/g.gguf").match(/rechecking/g) ?? []).length, 1, "the label appears once, in its slot");
const recheckViews = { ...views, "model:/m/g.gguf": v("fits", { rechecking: true }) };
assert.equal(slot(rowHtml(html({ views: recheckViews, runningRowId: "model:/m/g.gguf" }), "model:/m/g.gguf"))[1], "", "a running row never shows the label");
const lost = { ...g, incomplete: "model file not found" };
const lostRows = rows.map((r) => r.id === "model:/m/g.gguf" ? { ...r, model: lost } : r);
assert.equal(slot(rowHtml(html({ rows: lostRows, views: recheckViews }), "model:/m/g.gguf"))[1], "", "a row whose file is missing never shows the label");
assert.equal(slot(rowHtml(html({ views: { ...views, "model:/m/e.gguf": v("checking", { rechecking: true }) } }), "model:/m/e.gguf"))[1], "", "a checking row never shows the label");
assert.match(slot(rowHtml(all, "model:/m/a.gguf"))[0], /\bh-4\b/, "the slot has a fixed height, so wrapping alone never changes the row's height");
assert.match(rowHtml(all, "model:/m/b.gguf"), /12\.1 GB/);
assert.match(rowHtml(html({ views: { ...views, "model:/m/e.gguf": v("checking", { text: "Checked 7.4 GB of 18.6 GB so far." }) } }), "model:/m/e.gguf"), /Checked 7\.4 GB of 18\.6 GB so far\./, "a checking row shows the provider's progress");
assert.match(rowHtml(html({ views: { ...views, "model:/m/a.gguf": v("fits", { checkedAt: Date.UTC(2026, 10, 25, 12, 0, 5) }) } }), "model:/m/a.gguf"), /title="Checked \d\d:\d\d:\d\d"/, "every answer has its time");
// if you switch only with a switch target
assert.match(rowHtml(html({ runningRowId: "model:/m/a.gguf", switching: true }), "model:/m/a.gguf"), /Running/);
assert.match(rowHtml(html({ runningRowId: "model:/m/a.gguf", switching: true }), "model:/m/c.gguf"), /if you switch/);
assert.doesNotMatch(html({ runningRowId: null, switching: false }), /if you switch/, "no switch target: no preview label");
// the recognised sign-in server: its bound setup's row runs, and rows on its port fit if you switch
const recognised = html({ views: { ...views, "model:/m/a.gguf": v("fits") }, runningRowId: "setup:p1", switching: true, setupBanner: null });
assert.match(rowHtml(recognised, "setup:p1"), /Running/);
assert.match(rowHtml(recognised, "model:/m/a.gguf"), /✓ fits · context 32,768[\s\S]*if you switch/);
assert.doesNotMatch(recognised, /already in use/);
// one setup banner
const setupViews = Object.fromEntries(rows.map((r) => [r.id, v("setup", { text: "llama-server not found" })]));
const banner = html({ views: setupViews, setupBanner: "llama-server not found" });
assert.equal(banner.split("llama-server not found").length - 1, 1);
assert.equal(banner.split("—").length - 1, rows.length);
assert.match(banner, /Check again/);
assert.equal(setupBanner(Object.values(setupViews), null, true), "llama-server not found");
assert.equal(setupBanner([v("fits"), v("setup", { text: "x" })], null, true), "x", "rows that fit do not hide a shared setup problem");
assert.equal(setupBanner([v("setup", { text: "a" }), v("setup", { text: "b" })], null, true), null, "different setup problems get no banner");
assert.equal(setupBanner([v("fits")], null, true), null);
// a setup row the banner does not cover shows its own text
const lone = html({ views: { ...views, "setup:p1": v("setup", { text: "port taken" }) }, setupBanner: null });
assert.match(rowHtml(lone, "setup:p1"), /Setup problem: port taken[\s\S]*Try again/);
assert.doesNotMatch(rowHtml(lone, "setup:p1"), />Check again</);
// an unrecognised server's port is a setup problem: one banner, no "if you switch"
const port = "127.0.0.1:8080 is already in use, probably by Herd's sign-in task or another app.";
const signIn = html({ views: { ...views, "model:/m/a.gguf": v("setup", { text: port }), "setup:p1": v("setup", { text: port }) }, setupBanner: port, runningRowId: null, switching: false });
assert.equal(signIn.split("already in use").length - 1, 1);
assert.match(rowHtml(signIn, "model:/m/c.gguf"), /◐ tight · context 8,192/, "rows on other ports show their fit");
assert.doesNotMatch(signIn, /if you switch/);
assert.equal(setupBanner([], v("setup", { text: "port taken" }), false), "port taken", "free Herd: the top card's setup problem");
// format tag
for (const r of rows) assert.match(rowHtml(all, r.id), /GGUF/);
assert.match(rowHtml(html({ engine: "mlx" }), "model:/m/a.gguf"), /MLX/);
// badges: on their setup row only, under any state, neutral
const badged = html({ badges: { "setup:p1": "Bold" } });
assert.equal(badged.split("data-badge").length - 1, 1);
assert.match(rowHtml(badged, "setup:p1"), /<span data-badge[^>]*>Bold<\/span>/);
assert.doesNotMatch(all, /data-badge/);
assert.doesNotMatch(badged.match(/<span data-badge[^>]*>/)[0], /rose-|orange-|cyan-/);
// moved from Models: incomplete downloads, the folder total, deletion with its model reference check
assert.match(html({ incomplete: [{ ...model("h.gguf"), incomplete: "missing shard 2 of 3" }] }), /missing shard 2 of 3/);
assert.match(all, /40\.0 GB total/);
assert.doesNotMatch(all, /Estimated memory fit|bytes/);
assert.match(read("../src/components/home/ModelList.tsx"), /api\.modelUsage\(/, "deleting a model still asks about setups that name it");

// ---- The Measure panel, the row actions and deletion ----
// One bundle per load: the container renders this bundle's ModelListView.
const { ModelList, ModelListView: ContainerView, deleteStep, NO_DELETE } = await load("src/components/home/ModelList.tsx");
const source = read("../src/components/home/ModelList.tsx");

/** Every element the view renders, with function components expanded (the view is hook-free). */
function elements(node, found = []) {
  if (node === null || node === undefined || typeof node !== "object") return found;
  if (Array.isArray(node)) {
    for (const child of node) elements(child, found);
    return found;
  }
  if (typeof node.type === "function") return elements(node.type(node.props), found);
  found.push(node);
  elements(node.props?.children, found);
  return found;
}
const textOf = (node) => (node === null || node === undefined || typeof node === "boolean" ? "" : typeof node !== "object" ? String(node)
  : Array.isArray(node) ? node.map(textOf).join("") : typeof node.type === "function" ? textOf(node.type(node.props)) : textOf(node.props?.children));
/** The tree of the row with this id, and a click on one of its buttons by label. */
function rowTree(extra, id) {
  const tree = elements(ModelListView(props(extra)));
  const element = tree.find((el) => el.props?.["data-row-id"] === id);
  assert.ok(element, `row ${id} rendered`);
  return element;
}
function click(element, label) {
  const button = elements(element).find((el) => el.type === "button" && textOf(el) === label);
  assert.ok(button, `button ${label}`);
  let stopped = false;
  button.props.onClick({ stopPropagation() { stopped = true; } });
  return stopped;
}

// A refusal belongs to its own card, even when several rows have the same verdict.
const setupId = "setup:p1";
const baseId = "model:/m/a.gguf";
const refusalViews = { ...views, [baseId]: v("doesnt_fit", { text: "The base model exceeds the available memory." }) };
const refusalRows = { views: refusalViews, badges: { [setupId]: "Personal" } };
const refusalMarkup = html(refusalRows);
// Native layout measurements are checked in the browser. Guard the fixed-height
// contract here so a content-sized setup or an indented card is caught by CI.
const cardClasses = rows.map((r) => rowTree(refusalRows, r.id).props.className.split(/\s+/));
const height = cardClasses[0].find((token) => /^h-\d+$/.test(token));
assert.ok(height, "model cards declare a fixed height");
for (const classes of cardClasses) {
  assert.ok(classes.includes(height) && classes.includes("w-full"), "every card shares the same height and uses the list width");
  assert.ok(!classes.some((token) => /^m[lr]-[1-9]/.test(token)), "setup cards align with the model card edges");
}
const dialogIds = new Set();
for (const id of [baseId, setupId]) {
  const card = rowTree(refusalRows, id);
  const nodes = elements(card);
  const button = nodes.find((el) => el.type === "button" && textOf(el).includes("doesn't fit"));
  assert.ok(button, `the refusal on ${id} is a button`);
  assert.equal(button.props["aria-haspopup"], "dialog");
  const target = button.props["aria-controls"];
  assert.ok(target, "the refusal button identifies its dialog");
  assert.ok(!dialogIds.has(target), "each card controls its own explanation");
  dialogIds.add(target);
  const dialog = nodes.find((el) => el.type === "dialog" && el.props.id === target);
  assert.ok(dialog, "the linked dialog exists");
  assert.ok(dialog.props["aria-label"] || dialog.props["aria-labelledby"], "the explanation dialog has an accessible name");
  assert.ok(elements(dialog).some((el) => el.type === "button" && textOf(el) === "Close"), "the dialog has a keyboard-operable close button");
  assert.ok(!dialog.props.open, "the explanation starts closed");
  assert.ok(textOf(dialog).includes(refusalViews[id].text), "the dialog contains the provider’s complete reason");
  const outsideDialog = rowHtml(refusalMarkup, id).replace(/<dialog\b[^>]*>[\s\S]*?<\/dialog>/g, "");
  assert.ok(!outsideDialog.includes(refusalViews[id].text), "the reason is hidden from the resting card");
}
assert.match(rowHtml(refusalMarkup, setupId), /Personal[\s\S]*GGUF[\s\S]*✕ doesn(?:'|&#x27;)t fit/, "the badges precede the refusal control");
for (const extra of [
  { ...refusalRows, runningRowId: setupId },
  { ...refusalRows, rows: [row(setupId, "setup", { ...a, incomplete: "model file not found" })] },
  { views: { [setupId]: v("doesnt_fit") } },
]) {
  const card = rowTree(extra, setupId);
  assert.ok(!elements(card).some((el) => el.type === "button" && textOf(el).includes("doesn't fit")),
    "a refusal button requires a current verdict with an explanation");
}

// Measure panel: Measure opens the row's panel with the fixed public text, then the unmeasured finding's text.
const calls = [];
const record = { onSelect: (id) => calls.push(["select", id]), onMeasure: (id) => calls.push(["measure", id]), onRecheck: (id) => calls.push(["recheck", id]),
  onRecheckSetup: () => calls.push(["recheck setup"]), onEdit: (id) => calls.push(["edit", id]),
  onDelete: (id) => calls.push(["delete", id]), onCancelDelete: () => calls.push(["cancel"]) };
assert.equal(click(rowTree(record, "model:/m/b.gguf"), "Measure"), true, "Measure does not also select the row");
assert.deepEqual(calls.splice(0), [["measure", "model:/m/b.gguf"]]);
assert.doesNotMatch(all, /Herd can only promise a fit/, "the panel is closed until Measure is clicked");
const measureViews = { ...views, "model:/m/b.gguf": v("not_measured", { text: "Your provider's documentation says how to measure a model." }) };
const measured = html({ views: measureViews, measuring: "model:/m/b.gguf" });
assert.match(rowHtml(measured, "model:/m/b.gguf"),
  /Herd can only promise a fit for models your launch policy provider has measured\. This model hasn(?:'|&#x27;)t been measured yet\.[\s\S]*Your provider(?:'|&#x27;)s documentation says how to measure a model\./);
assert.equal(measured.split("Herd can only promise a fit").length - 1, 1, "only the measured row has the panel");
assert.doesNotMatch(html({ measuring: "model:/m/a.gguf" }), /Herd can only promise a fit/, "a row that fits has no Measure panel");
assert.match(source, /<MeasurePanel text=\{view\.text\} \/>/, "the panel shows the row's unmeasured finding text");

// The card retries its own row. The shared banner retries all affected rows.
rowTree(record, "model:/m/a.gguf").props.onClick();
assert.deepEqual(calls.splice(0), [["select", "model:/m/a.gguf"]]);
assert.equal(click(rowTree(record, "model:/m/d.gguf"), "Try again"), true);
assert.deepEqual(calls.splice(0), [["recheck", "model:/m/d.gguf"]]);
assert.equal(click(rowTree({ ...record, views: { ...views, "setup:p1": v("setup", { text: "port taken" }) } }, "setup:p1"), "Try again"), true);
assert.deepEqual(calls.splice(0), [["recheck", "setup:p1"]]);
const bannerButton = elements(ModelListView(props({ ...record, views: setupViews, setupBanner: "llama-server not found" }))).find((el) => el.type === "button" && textOf(el) === "Check again");
bannerButton.props.onClick({ stopPropagation() {} });
assert.deepEqual(calls.splice(0), [["recheck setup"]]);
const longWarning = "The provider could not finish checking this model. ".repeat(8).trim();
const warningNodes = elements(rowTree({ views: { "model:/m/d.gguf": v("cant_check", { text: longWarning }) } }, "model:/m/d.gguf"));
const warning = warningNodes.find((el) => el.type === "span" && textOf(el).includes(longWarning));
assert.ok(warning, "the full warning is available inline");
assert.equal(warning.props.tabIndex, 0, "keyboard users can scroll the full warning");
assert.match(warning.props.className, /text-(?:orange|yellow|amber)-/);
assert.match(warning.props.className, /whitespace-nowrap/);
const retry = warningNodes.find((el) => el.type === "button" && textOf(el) === "Try again");
assert.ok(retry && !retry.props.disabled, "a failed check has an enabled retry button");
assert.match(retry.props.className, /text-(?:sky|blue)-/);
function primaryButtons(card) {
  const group = elements(card).find((el) => el.props.role === "group" && el.props["aria-label"] === "Card actions");
  assert.ok(group, "each card has a primary action group");
  return elements(group).filter((el) => el.type === "button");
}
function checkActions(card, kind, retryDisabled) {
  const buttons = primaryButtons(card);
  const labels = kind === "setup" ? ["Edit", "Try again", "Delete"] : ["Try again", "Delete"];
  assert.deepEqual(buttons.map(textOf), labels, "primary action labels and order stay stable");
  assert.equal(Boolean(buttons.at(-2).props.disabled), retryDisabled);
  assert.equal(elements(card).filter((el) => el.type === "button" && textOf(el) === "Try again").length, 1);
  return buttons;
}
for (const item of [rows[0], rows[1]]) {
  for (const kind of ["fits", "tight", "doesnt_fit", "not_measured", "setup", "cant_check", "checking", "no_info"]) {
    const card = rowTree({ ...record, views: { [item.id]: v(kind) } }, item.id);
    const disabled = kind === "checking" || kind === "no_info";
    checkActions(card, item.kind, disabled);
    if (!disabled) {
      assert.equal(click(card, "Try again"), true, "retry leaves the selection alone");
      assert.deepEqual(calls.splice(0), [["recheck", item.id]]);
    }
  }
  checkActions(rowTree({ views: { [item.id]: v("fits", { pending: true }) } }, item.id), item.kind, true);
  checkActions(rowTree({ runningRowId: item.id }, item.id), item.kind, true);
}

// Presets expose Edit and Delete directly, including when no retry is available.
assert.doesNotMatch(rowHtml(all, "setup:p1"), /<details|<summary|⋯/);
assert.doesNotMatch(all, /Set as sign-in default/, "the default-setting action belongs to the selected editor");
assert.equal(click(rowTree(record, "setup:p1"), "Edit"), true);
assert.equal(click(rowTree(record, "setup:p1"), "Delete"), true);
assert.deepEqual(calls.splice(0), [["edit", "setup:p1"], ["delete", "setup:p1"]]);
const defaultRows = rows.map((r) => (r.id === "setup:p1" ? { ...r, isDefault: true } : r));
assert.match(rowHtml(html({ rows: defaultRows }), "setup:p1"), /Sign-in default/);

// The setup's two-step inline Delete. The first click only arms it; the second deletes.
assert.equal(deleteStep(NO_DELETE, "setup:p1"), "arm");
assert.equal(deleteStep({ ...NO_DELETE, armed: "setup:p1" }, "setup:p1"), "delete");
assert.equal(deleteStep({ ...NO_DELETE, armed: "model:/m/a.gguf" }, "setup:p1"), "arm", "another row's Delete arms that row");
const armedSetup = html({ confirming: { ...NO_DELETE, armed: "setup:p1" } });
assert.match(rowHtml(armedSetup, "setup:p1"), /Confirm delete[\s\S]*Cancel|Cancel[\s\S]*Confirm delete/);
assert.doesNotMatch(all, />Cancel<|Confirm delete/);
assert.equal(checkActions(rowTree({ confirming: { ...NO_DELETE, armed: "setup:p1" } }, "setup:p1"), "setup", false).at(-1).props.disabled, true);
assert.equal(click(rowTree({ ...record, confirming: { ...NO_DELETE, armed: "setup:p1" } }, "setup:p1"), "Cancel"), true);
assert.deepEqual(calls.splice(0), [["cancel"]]);
assert.doesNotMatch(source, /window\.confirm|\bconfirm\(/, "confirmations are inline, never window.confirm");

// The model deletion's DeleteControls. The first click asks what names the model; a model
// that setups name takes one more click, which names them.
assert.equal(deleteStep(NO_DELETE, "model:/m/a.gguf"), "check_usage");
const armedModel = { ...NO_DELETE, armed: "model:/m/a.gguf", uses: ["Long context"] };
assert.equal(deleteStep(armedModel, "model:/m/a.gguf"), "acknowledge");
assert.equal(deleteStep({ ...armedModel, acknowledged: true }, "model:/m/a.gguf"), "delete");
assert.equal(deleteStep({ ...NO_DELETE, armed: "model:/m/a.gguf" }, "model:/m/a.gguf"), "delete", "a model nothing names takes two clicks");
assert.equal(deleteStep({ ...NO_DELETE, checking: "model:/m/c.gguf" }, "model:/m/a.gguf"), null, "nothing starts while a usage check runs");
assert.equal(deleteStep({ ...NO_DELETE, deleting: "setup:p1" }, "setup:p1"), null, "nothing starts while a delete runs");
const modelRow = (confirming) => rowHtml(html({ confirming }), "model:/m/a.gguf").split("data-row-id")[0];
assert.match(modelRow(NO_DELETE), />Delete</);
const checkingDelete = rowTree({ confirming: { ...NO_DELETE, checking: baseId } }, baseId);
const checkingButton = checkActions(checkingDelete, "model", false).at(-1);
assert.equal(checkingButton.props.title, "Checking use...");
assert.equal(checkingButton.props["aria-busy"], true);
assert.equal(checkingButton.props.disabled, true);
assert.match(modelRow(armedModel), /In use: Long context\. Deleting breaks it\./);
assert.match(modelRow(armedModel), />Delete anyway</);
assert.equal(checkActions(rowTree({ confirming: armedModel }, baseId), "model", false).at(-1).props.disabled, true);
assert.equal(click(rowTree({ ...record, confirming: armedModel }, baseId), "Cancel"), true);
assert.deepEqual(calls.splice(0), [["cancel"]]);
assert.match(modelRow({ ...armedModel, acknowledged: true }), /Confirm delete/);
assert.match(modelRow({ ...NO_DELETE, armed: "model:/m/a.gguf" }), /Confirm delete/);
assert.equal(click(rowTree(record, "model:/m/a.gguf"), "Delete"), true);
assert.deepEqual(calls.splice(0), [["delete", "model:/m/a.gguf"]]);
assert.match(source, /api\.deleteModel\(/);
assert.match(source, /api\.deletePreset\(/);
assert.doesNotMatch(source, /String\(e\)/, "catches use errorText");
// An incomplete model is deleted the same way, under its `model:<path>` key.
const partial = { ...model("h.gguf"), incomplete: "missing shard 2 of 3" };
const incompleteTree = elements(ModelListView(props({ ...record, incomplete: [partial] })));
const incompleteItem = incompleteTree.find((el) => el.props?.["data-incomplete"] === "/m/h.gguf");
checkActions(incompleteItem, "model", true);
click(incompleteItem, "Delete");
assert.deepEqual(calls.splice(0), [["delete", "model:/m/h.gguf"]]);
assert.match(html({ incomplete: [{ ...partial, downloading: true }] }), /It can be loaded or deleted once the download has finished/);
const downloadingItem = elements(ModelListView(props({ incomplete: [{ ...partial, downloading: true }] })))
  .find((el) => el.props["data-incomplete"] === partial.path);
assert.equal(checkActions(downloadingItem, "model", true).at(-1).props.disabled, true);
// Missing files keep the action row while the missing-file reason replaces the check.
const gone = { name: "/m/x.gguf", path: "/m/x.gguf", size_bytes: 0, context_length: null, incomplete: "model file not found" };
const goneRows = [...rows, row("model:/m/x.gguf", "model", gone), row("setup:p9", "setup", gone)];
const goneHtml = html({ rows: goneRows, views: { ...views, "model:/m/x.gguf": v("setup", { text: "the model file is missing" }), "setup:p9": v("checking") } });
assert.match(rowHtml(goneHtml, "model:/m/x.gguf"), /model file not found/);
assert.doesNotMatch(rowHtml(goneHtml, "model:/m/x.gguf"), /Setup problem/);
for (const item of goneRows.slice(-2)) {
  const buttons = checkActions(rowTree({ rows: goneRows }, item.id), item.kind, true);
  assert.equal(Boolean(buttons.at(-1).props.disabled), item.kind === "model", "only the missing model file cannot be deleted");
}
assert.match(rowHtml(goneHtml, "setup:p9"), /model file not found/, "its setups carry the file's reason too, and no check state");
assert.doesNotMatch(rowHtml(goneHtml, "setup:p9"), /checking fit/);
// A row without a view yet shows size and format only.
assert.match(rowHtml(html({ views: {} }), "model:/m/a.gguf"), /GGUF[\s\S]*4\.9 GB/);
assert.match(html({ rows: [], incomplete: [] }), /No models yet/);

// ModelList: views from the queue, the banner from them and the top card, and the download status.
const launch = (ctx) => ({ args: [{ words: ["--ctx-size", String(ctx)] }] });
const admit = { outcome: "admit", transient: false, blocks_save: false, headline: "", findings: [], actions: [], working: [], launch: launch(16384) };
const setupRefusal = { ...admit, outcome: "refuse", launch: undefined, headline: "Setup", findings: [{ limit: "setup", text: "llama-server not found" }] };
const answer = (check) => ({ check, error: null, revision: "r1", transientSince: null, checkedAt: 1 });
const answers = { "model:/m/a.gguf": answer(admit), "setup:p1": answer(setupRefusal) };
const queue = {
  revision: () => "r1", answer: (id) => answers[id] ?? null, pending: () => false, subscribe: () => () => {},
  recheck() {}, setConfigs() {}, setRevision() {}, hold() {}, idle: async () => {}, stop() {},
};
const listProps = (extra = {}) => ({ rows, queue, checksLaunches: true, selected: null, badges: {}, topView: null, runningRowId: null, switching: false,
  incomplete: [], totalBytes: 40 * gb, collapsed: false, onToggle() {}, onSelect() {}, onEdit() {}, onChanged() {}, ...extra });
const list = renderToStaticMarkup(createElement(ModelList, listProps()));
assert.match(rowHtml(list, "model:/m/a.gguf"), /✓ fits · context 16,384/);
assert.match(rowHtml(list, "model:/m/b.gguf"), /checking fit…/, "a row with no answer yet is Checking");
assert.equal(list.split("llama-server not found").length - 1, 1, "the one setup problem is the banner");
assert.match(list, /\+ Download/);
const topSetup = v("setup", { text: "port taken" });
const mixed = renderToStaticMarkup(createElement(ModelList, listProps({ topView: topSetup })));
assert.match(rowHtml(mixed, "setup:p1"), /Setup problem: llama-server not found/, "a top card with another setup problem leaves no banner");
const free = renderToStaticMarkup(createElement(ModelList, listProps({ checksLaunches: false, topView: topSetup })));
assert.doesNotMatch(free, /fits|checking fit|llama-server not found/, "free Herd rows show size and format only");
assert.equal(free.split("port taken").length - 1, 1, "free Herd shows the top card's setup problem once");
assert.match(source, /\r?\n\s*<DownloadStatus \/>\r?\n/, "the download status is always mounted, with + Download closed or open");
// The banner's Check again reads Checking again… while the top card it came from rechecks.
const topPending = renderToStaticMarkup(createElement(ModelList, listProps({ checksLaunches: false, topView: topSetup, queue: { ...queue, pending: (id) => id === "top" } })));
assert.match(topPending, /Checking again…/);
assert.doesNotMatch(free, /Checking again…/);

// The container's handlers, called from the tree it renders, with every IPC call recorded.
const ipc = [];
let usage = [];
globalThis.fixtureInvoke = async (command, args) => {
  ipc.push({ command, args });
  return command === "model_usage" ? usage : null;
};
/** Search the container's rendered tree without expanding components that use hooks. */
function findElement(node, matches) {
  if (Array.isArray(node)) return node.map((child) => findElement(child, matches)).find(Boolean);
  if (!node || typeof node !== "object") return undefined;
  return matches(node) ? node : findElement(node.props?.children, matches);
}
const listView = (tree) => findElement(tree, (node) => node.type === ContainerView)?.props;
let changed = 0;
let listTree = null;
function Probe(extra) {
  listTree = ModelList(listProps({ onChanged: () => { changed += 1; }, ...extra }));
  return listTree;
}
for (const collapsed of [false, true]) {
  let toggles = 0;
  renderToStaticMarkup(createElement(Probe, { collapsed, onToggle: () => { toggles += 1; } }));
  const toggle = findElement(listTree, (el) => el.type === "button" && (el.props["aria-label"] ?? textOf(el)).includes("Your models"));
  assert.ok(toggle, "the list heading is a keyboard-operable toggle");
  assert.equal(toggle.props["aria-expanded"], !collapsed);
  const bodyId = toggle.props["aria-controls"];
  assert.ok(bodyId, "the heading toggle identifies the list it controls");
  const body = findElement(listTree, (el) => el.props.id === bodyId);
  assert.ok(body && listView(body), "the list remains mounted when the heading is toggled");
  assert.equal(Boolean(body.props.hidden), collapsed);
  toggle.props.onClick();
  assert.equal(toggles, 1, "activating the heading requests the other state");
}
renderToStaticMarkup(createElement(Probe, {}));
const viewProps = listView(listTree);
// A model that setups name: the first click asks what names it, the second only acknowledges, the third deletes.
usage = ["Long context"];
await viewProps.onDelete("model:/m/a.gguf");
assert.deepEqual(ipc.splice(0), [{ command: "model_usage", args: { path: "/m/a.gguf" } }], "the first click deletes nothing");
await viewProps.onDelete("model:/m/a.gguf");
assert.deepEqual(ipc.splice(0), [], "the additional confirmation for setups that name the model");
assert.equal(changed, 0);
await viewProps.onDelete("model:/m/a.gguf");
assert.deepEqual(ipc.splice(0), [{ command: "delete_model", args: { path: "/m/a.gguf" } }]);
assert.equal(changed, 1, "Home reloads after a delete");
// A model nothing names takes two clicks.
usage = [];
await viewProps.onDelete("model:/m/c.gguf");
await viewProps.onDelete("model:/m/c.gguf");
assert.deepEqual(ipc.splice(0).map((c) => c.command), ["model_usage", "delete_model"]);
assert.equal(changed, 2);
// A setup's first click only arms the inline confirmation; the second deletes it.
await viewProps.onDelete("setup:p1");
assert.deepEqual(ipc.splice(0), [], "the first click shows the inline confirmation");
await viewProps.onDelete("setup:p1");
assert.deepEqual(ipc.splice(0), [{ command: "delete_preset", args: { id: "p1" } }]);
assert.equal(changed, 3);
// A failed delete reloads nothing.
globalThis.fixtureInvoke = async (command) => { ipc.push({ command }); throw "the preset store is locked"; };
await viewProps.onDelete("setup:p1");
await viewProps.onDelete("setup:p1");
assert.deepEqual(ipc.splice(0).map((c) => c.command), ["delete_preset"]);
assert.equal(changed, 3);
// A late model-usage answer never arms a Delete: not after a paths save, nor during a paths
// operation. The list and its store come from one bundle.
{
  const together = await build({
    absWorkingDir: root, stdin: { contents: 'export { ModelList, ModelListView } from "./src/components/home/ModelList.tsx"; export { useAppStore } from "./src/store/appStore.ts";', resolveDir: root, loader: "ts" },
    bundle: true, write: false, platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
    plugins: [{ name: "stub-tauri-ipc", setup(builder) {
      builder.onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "fixture" }));
      builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
        contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {}; export const open = async () => {};",
      }));
    } }],
  });
  const mod = { exports: {} };
  vm.runInThisContext(`(function (module, exports, require) {${together.outputFiles[0].text}\n})`, { filename: "model-list-entry.ts" })(mod, mod.exports, require);
  const { ModelList: List, ModelListView: ListView, useAppStore: listStore } = mod.exports;
  const findView = (node) => {
    if (Array.isArray(node)) return node.map(findView).find(Boolean);
    if (!node || typeof node !== "object") return undefined;
    if (node.type === ListView) return node.props;
    return findView(node.props?.children);
  };
  const pressable = () => {
    let tree = null;
    const P = () => { tree = List(listProps({ onChanged() {} })); return tree; };
    renderToStaticMarkup(createElement(P));
    return findView(tree);
  };
  const seen = [];
  const pendingUsage = [];
  globalThis.fixtureInvoke = (command, args) => {
    seen.push(command);
    if (command === "model_usage") return new Promise((resolve) => pendingUsage.push({ path: args.path, resolve }));
    return Promise.resolve(null);
  };
  // a paths save while the answer is on its way
  let viewP = pressable();
  const first = viewP.onDelete("model:/m/a.gguf");
  listStore.setState({ pathsRevision: listStore.getState().pathsRevision + 1 });
  pendingUsage.shift().resolve([]);
  await first;
  await viewP.onDelete("model:/m/a.gguf");
  assert.ok(!seen.includes("delete_model"), "an answer from before the paths save arms nothing");
  // a paths operation under way when the answer comes
  seen.length = 0;
  viewP = pressable();
  const during = viewP.onDelete("model:/m/c.gguf");
  listStore.setState({ pathsBusy: true });
  pendingUsage.shift().resolve([]);
  await during;
  listStore.setState({ pathsBusy: false });
  await viewP.onDelete("model:/m/c.gguf");
  pendingUsage.splice(0).forEach((p) => p.resolve([]));
  assert.ok(!seen.includes("delete_model"), "an answer that lands during a paths operation arms nothing");
  globalThis.fixtureInvoke = async () => null;
}
// Rechecks go to the queue: a row, and every setup problem with the top card's.
const rechecked = [];
const recheckQueue = { ...queue, recheck: (id) => rechecked.push(id) };
renderToStaticMarkup(createElement(Probe, { queue: recheckQueue, topView: v("setup", { text: "llama-server not found" }) }));
const recheckProps = listView(listTree);
recheckProps.onRecheck("model:/m/d.gguf");
recheckProps.onRecheckSetup();
assert.deepEqual(rechecked, ["model:/m/d.gguf", "setup:p1", "top"]);
console.log("model list: ok");
