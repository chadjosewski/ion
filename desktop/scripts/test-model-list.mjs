import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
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
assert.match(rowHtml(all, "model:/m/d.gguf"), /Couldn(?:'|&#x27;)t check: Still checking\./);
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
assert.match(slot(rowHtml(all, "model:/m/a.gguf"))[0], /@max-md\/list:w-2 /, "in a narrow list the slot is as wide as a dot, so the row's name and status have its width");
assert.match(all, /data-list-body="true" class="@container\/list /, "the rows follow the list's own width");
assert.match(rowHtml(all, "model:/m/g.gguf"), /title="Checking fit again"[^>]*><span data-recheck-slot/, "the dot says what it stands for");
assert.doesNotMatch(rowHtml(all, "model:/m/a.gguf"), /Checking fit again/);
// A button and a status that is never cut keep their width: nothing after them may lie over them.
const statusClasses = (markup) => markup.match(/<span class="(ml-auto [^"]*)"/)[1].split(" ");
assert.ok(statusClasses(rowHtml(all, "setup:p1")).includes("shrink-0"), "the doesn't fit button is never covered");
assert.ok(statusClasses(rowHtml(all, "model:/m/e.gguf")).includes("shrink-0"), "nor is checking fit…");
assert.ok(statusClasses(rowHtml(html({ runningRowId: "model:/m/a.gguf" }), "model:/m/a.gguf")).includes("shrink-0"), "nor is running");
assert.ok(statusClasses(rowHtml(all, "model:/m/b.gguf")).includes("min-w-28"), "Measure keeps some of its text beside it");
for (const id of ["model:/m/a.gguf", "model:/m/d.gguf"]) assert.ok(statusClasses(rowHtml(all, id)).includes("min-w-9"), "a status that is cut short gives way to the name, down to its first word");
assert.match(rowHtml(all, "model:/m/b.gguf"), /12\.1 GB/);
assert.match(rowHtml(html({ views: { ...views, "model:/m/e.gguf": v("checking", { text: "Checked 7.4 GB of 18.6 GB so far." }) } }), "model:/m/e.gguf"), /Checked 7\.4 GB of 18\.6 GB so far\./, "a checking row shows the provider's progress");
assert.match(rowHtml(html({ views: { ...views, "model:/m/a.gguf": v("fits", { checkedAt: Date.UTC(2026, 10, 25, 12, 0, 5) }) } }), "model:/m/a.gguf"), /title="✓ fits · context 32,768\nChecked \d\d:\d\d:\d\d"/, "every answer has its time");
// if you switch only with a switch target
assert.match(rowHtml(html({ runningRowId: "model:/m/a.gguf", switching: true }), "model:/m/a.gguf"), /● running/);
assert.match(rowHtml(html({ runningRowId: "model:/m/a.gguf", switching: true }), "model:/m/c.gguf"), /if you switch/);
assert.doesNotMatch(html({ runningRowId: null, switching: false }), /if you switch/, "no switch target: no preview label");
// the recognised sign-in server: its bound setup's row runs, and rows on its port fit if you switch
const recognised = html({ views: { ...views, "model:/m/a.gguf": v("fits") }, runningRowId: "setup:p1", switching: true, setupBanner: null });
assert.match(rowHtml(recognised, "setup:p1"), /● running/);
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
assert.match(rowHtml(lone, "setup:p1"), /Setup problem: port taken/);
assert.doesNotMatch(rowHtml(lone, "setup:p1"), />Check again</);
// an unrecognised server's port is a setup problem: one banner, no "if you switch"
const port = "127.0.0.1:8080 is already in use by another program. Stop that program or choose another port. If it is ion's own auto-start task, stop it in Settings.";
const signIn = html({ views: { ...views, "model:/m/a.gguf": v("setup", { text: port }), "setup:p1": v("setup", { text: port }) }, setupBanner: port, runningRowId: null, switching: false });
assert.equal(signIn.split("already in use").length - 1, 1);
assert.match(rowHtml(signIn, "model:/m/c.gguf"), /◐ tight · context 8,192/, "rows on other ports show their fit");
assert.doesNotMatch(signIn, /if you switch/);
assert.equal(setupBanner([], v("setup", { text: "port taken" }), false), "port taken", "free ion: the top card's setup problem");
// The server panel names the format; a row stays one line without it.
for (const r of rows) assert.doesNotMatch(rowHtml(all, r.id), /GGUF/);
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

// ---- The Measure panel, the row actions and deletion ----
// One bundle per load: the container renders this bundle's ModelListView.
const { ModelList, ModelListView: ContainerView, deleteStep, deleteWaitReason, NO_DELETE, rowMenuItems, partialMenuItems, modelUses } = await load("src/components/home/ModelList.tsx");

/** The view's components that hold state: kept as elements, not expanded (the view itself is hook-free). */
const hooked = (node) => typeof node?.type === "function" && /^(?:ActionMenu|FullText)\d*$/.test(node.type.name);
/** Every element the view renders, with its hook-free function components expanded. */
function elements(node, found = []) {
  if (node === null || node === undefined || typeof node !== "object") return found;
  if (Array.isArray(node)) {
    for (const child of node) elements(child, found);
    return found;
  }
  if (typeof node.type === "function" && !hooked(node)) return elements(node.type(node.props), found);
  found.push(node);
  elements(node.props?.children, found);
  return found;
}
const textOf = (node) => (node === null || node === undefined || typeof node === "boolean" ? "" : typeof node !== "object" ? String(node)
  : Array.isArray(node) ? node.map(textOf).join("") : hooked(node) ? (node.type.name.startsWith("ActionMenu") ? "⋯" : textOf(node.props.children ?? node.props.text))
  : typeof node.type === "function" ? textOf(node.type(node.props)) : textOf(node.props?.children));
/** The items of the row's ⋯ menu. */
function menuOf(element) {
  const menu = elements(element).find((el) => hooked(el) && el.type.name.startsWith("ActionMenu"));
  assert.ok(menu, "the row has its ⋯ menu");
  return menu.props.items;
}
/** Runs the menu item `label`. */
function choose(element, label) {
  const item = menuOf(element).find((i) => i.label === label);
  assert.ok(item, `menu item ${label}`);
  assert.equal(item.disabledReason, undefined, `${label} is enabled`);
  item.onSelect();
}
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
assert.equal(height, "h-7", "each row is one line");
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
assert.match(rowHtml(refusalMarkup, setupId), /Personal[\s\S]*✕ doesn(?:'|&#x27;)t fit/, "the badges precede the refusal control");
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
  onRecheckSetup: () => calls.push(["recheck setup"]), onRename: (id) => calls.push(["rename", id]), onSetDefault: (id) => calls.push(["default", id]),
  onShowInFolder: (path) => calls.push(["folder", path]), onMenu: (at) => calls.push(["menu", at]), onDelete: (id) => calls.push(["delete", id]) };
assert.equal(click(rowTree(record, "model:/m/b.gguf"), "Measure"), true, "Measure does not also select the row");
assert.deepEqual(calls.splice(0), [["measure", "model:/m/b.gguf"]]);
assert.doesNotMatch(all, /ion can only promise a fit/, "the panel is closed until Measure is clicked");
const measureViews = { ...views, "model:/m/b.gguf": v("not_measured", { text: "Your provider's documentation says how to measure a model." }) };
const measured = html({ views: measureViews, measuring: "model:/m/b.gguf" });
assert.match(rowHtml(measured, "model:/m/b.gguf"),
  /ion can only promise a fit for models your launch policy provider has measured\. This model hasn(?:'|&#x27;)t been measured yet\.[\s\S]*Your provider(?:'|&#x27;)s documentation says how to measure a model\./);
assert.equal(measured.split("ion can only promise a fit").length - 1, 1, "only the measured row has the panel");
assert.doesNotMatch(html({ measuring: "model:/m/a.gguf" }), /ion can only promise a fit/, "a row that fits has no Measure panel");

// The card retries its own row. The shared banner retries all affected rows.
rowTree(record, "model:/m/a.gguf").props.onClick();
assert.deepEqual(calls.splice(0), [["select", "model:/m/a.gguf"]]);
choose(rowTree(record, "model:/m/d.gguf"), "Check fit again");
assert.deepEqual(calls.splice(0), [["recheck", "model:/m/d.gguf"]]);
choose(rowTree({ ...record, views: { ...views, "setup:p1": v("setup", { text: "port taken" }) } }, "setup:p1"), "Check fit again");
assert.deepEqual(calls.splice(0), [["recheck", "setup:p1"]]);
const bannerButton = elements(ModelListView(props({ ...record, views: setupViews, setupBanner: "llama-server not found" }))).find((el) => el.type === "button" && textOf(el) === "Check again");
bannerButton.props.onClick({ stopPropagation() {} });
assert.deepEqual(calls.splice(0), [["recheck setup"]]);
const longWarning = "The provider could not finish checking this model. ".repeat(8).trim();
const warningNodes = elements(rowTree({ views: { "model:/m/d.gguf": v("cant_check", { text: longWarning }) } }, "model:/m/d.gguf"));
const warning = warningNodes.find((el) => hooked(el) && el.props.text.includes(longWarning));
assert.ok(warning, "the full warning is a FullText: cut to one line, whole on focus");
assert.match(warning.props.className, /text-(?:orange|yellow|amber)-/);
const retry = menuOf(rowTree({ views: { "model:/m/d.gguf": v("cant_check", { text: longWarning }) } }, "model:/m/d.gguf")).find((i) => i.label === "Check fit again");
assert.ok(retry && retry.disabledReason === undefined, "a failed check has an enabled Check fit again");

// A row is one line: no action buttons on it, its actions are in its ⋯ menu.
for (const r of rows) {
  const element = rowTree({ views: { ...views, "model:/m/d.gguf": v("cant_check", { text: "Still checking." }) } }, r.id);
  assert.ok(element.props.className.split(/\s+/).includes("h-7"), `${r.id} is one line`);
  const labels = elements(element).filter((el) => el.type === "button").map(textOf);
  for (const gone of ["Try again", "Check fit", "Check fit again", "Delete", "Edit"]) assert.ok(!labels.includes(gone), `${r.id} has no ${gone} button`);
}
assert.doesNotMatch(all, /Try again/);

// Check fit again: only when a result exists to repeat; disabled, with its reason, while it cannot run.
for (const item of [rows[0], rows[1]]) {
  for (const kind of ["fits", "tight", "doesnt_fit", "not_measured", "setup", "cant_check", "checking", "no_info"]) {
    const again = menuOf(rowTree({ ...record, views: { [item.id]: v(kind) } }, item.id)).find((i) => i.label === "Check fit again");
    if (kind === "checking" || kind === "no_info") {
      assert.equal(again, undefined, `no Check fit again on a ${kind} row`);
      continue;
    }
    assert.equal(again.disabledReason, undefined);
    again.onSelect();
    assert.deepEqual(calls.splice(0), [["recheck", item.id]]);
  }
  const again = (extra) => menuOf(rowTree({ views: { [item.id]: v("fits") }, ...extra }, item.id)).find((i) => i.label === "Check fit again");
  assert.equal(again({ views: { [item.id]: v("fits", { pending: true }) } }).disabledReason, "A fit check is in progress.");
  assert.equal(again({ runningRowId: item.id }).disabledReason, "This model is running.");
}

// The row menu's items, by kind.
const menuCtx = (extra = {}) => ({ running: false, downloading: false, onDelete() {}, onRename() {}, onSetDefault() {}, onRecheck() {}, onShowInFolder() {}, ...extra });
const deleteModelItem = (extra) => rowMenuItems(rows[0], v("fits"), menuCtx(extra)).find((i) => i.label === "Delete model…");
assert.equal(deleteModelItem({ running: true }).disabledReason, "This model is running.");
assert.equal(deleteModelItem({ downloading: true }).disabledReason, "A download is writing this model.");
assert.equal(deleteModelItem({}).disabledReason, undefined);
// The backend refuses every model delete while a download runs: the items say so instead of asking.
const downloadWait = "Wait for the download under way to finish, or cancel it.";
assert.equal(deleteModelItem({ downloadActive: true }).disabledReason, downloadWait);
assert.equal(rowMenuItems(rows[1], v("fits"), menuCtx({ downloadActive: true })).find((i) => i.label === "Delete preset").disabledReason, undefined, "a preset delete does not wait");
assert.equal(partialMenuItems(model("h.gguf"), () => {}, null, true)[0].disabledReason, downloadWait);
assert.equal(deleteModelItem({}).danger, true, "deleting is the menu's danger item");
// While the models folder changes, or another delete is checked or under way, a Delete would do
// nothing: every delete item says why it waits. A model's own reason comes first.
const folderWait = "Wait for the models folder change to finish.";
assert.equal(deleteWaitReason(true, NO_DELETE), folderWait);
assert.equal(deleteWaitReason(false, { ...NO_DELETE, checking: "model:/m/c.gguf" }), "Wait for the delete under way to finish.");
assert.equal(deleteWaitReason(false, { ...NO_DELETE, deleting: "setup:p1" }), "Wait for the delete under way to finish.");
assert.equal(deleteWaitReason(true, { ...NO_DELETE, deleting: "setup:p1" }), folderWait);
assert.equal(deleteWaitReason(false, { ...NO_DELETE, armed: "setup:p1" }), null, "an armed confirmation leaves the others' Delete enabled");
assert.equal(deleteModelItem({ deleteWait: folderWait }).disabledReason, folderWait);
for (const own of [{ running: true }, { downloading: true }, { missing: "model file not found" }]) {
  assert.notEqual(deleteModelItem({ ...own, deleteWait: folderWait }).disabledReason, folderWait, "the model's own reason first");
}
assert.equal(rowMenuItems(rows[1], v("fits"), menuCtx({ deleteWait: folderWait })).find((i) => i.label === "Delete preset").disabledReason, folderWait);
assert.equal(partialMenuItems(model("h.gguf"), () => {}, folderWait)[0].disabledReason, folderWait);
assert.equal(partialMenuItems({ ...model("h.gguf"), downloading: true }, () => {}, folderWait)[0].disabledReason, "A download is writing this model.");
for (const id of [baseId, setupId]) {
  assert.equal(menuOf(rowTree({ deleteWait: folderWait }, id)).find((i) => i.danger).disabledReason, folderWait, `${id}'s Delete waits`);
}
assert.equal(menuOf(elements(ModelListView(props({ deleteWait: folderWait, incomplete: [{ ...model("h.gguf"), incomplete: "missing shard 2 of 3" }] })))
  .find((el) => el.props?.["data-incomplete"] === "/m/h.gguf"))[0].disabledReason, folderWait, "Delete partial download waits too");
// A model whose own auto-start preset is already the default is not set again.
{
  const auto = (name, isDefault) => row("setup:auto", "setup", a, { preset: { id: "auto", name, model_path: a.path }, isDefault });
  const defaultItem = (setup) => menuOf(rowTree({ rows: [rows[0], setup] }, baseId)).find((i) => i.label === "Set as auto-start default");
  assert.equal(defaultItem(auto("a · auto-start", true)).disabledReason, "This preset is the auto-start default.");
  assert.equal(defaultItem(auto("a · auto-start", false)).disabledReason, undefined, "its auto-start preset is not the default yet");
  assert.equal(defaultItem(auto("Long context", true)).disabledReason, undefined, "another preset on the model is the default");
  // Two presets with its auto-start name: the first is the one Set as auto-start default writes over.
  const pair = (firstDefault) => menuOf(rowTree({ rows: [rows[0], { ...auto("a · auto-start", firstDefault), id: "setup:auto1", preset: { id: "auto1", name: "a · auto-start", model_path: a.path } },
    { ...auto("a · auto-start", !firstDefault), id: "setup:auto2", preset: { id: "auto2", name: "a · auto-start", model_path: a.path } }] }, baseId)).find((i) => i.label === "Set as auto-start default");
  assert.equal(pair(true).disabledReason, "This preset is the auto-start default.");
  assert.equal(pair(false).disabledReason, undefined, "the second is the default; the first would be set");
}
// A model served through one of its presets is running too: its file cannot be deleted.
assert.equal(menuOf(rowTree({ runningRowId: "setup:p1" }, baseId)).find((i) => i.label === "Delete model…").disabledReason, "This model is running.");
assert.equal(menuOf(rowTree({ runningRowId: "setup:p1" }, "model:/m/b.gguf")).find((i) => i.label === "Delete model…").disabledReason, undefined);
assert.deepEqual(rowMenuItems(rows[0], v("fits"), menuCtx()).map((i) => i.label), ["Delete model…", "Show in folder", "Set as auto-start default", "Check fit again"]);
assert.deepEqual(rowMenuItems(rows[1], v("fits"), menuCtx()).map((i) => i.label).slice(0, 3), ["Rename", "Delete preset", "Set as auto-start default"]);
assert.ok(!rowMenuItems(rows[0], v("no_info"), menuCtx()).some((i) => i.label === "Check fit again"), "no Check fit again without a result");
assert.ok(!rowMenuItems(rows[1], v("checking"), menuCtx()).some((i) => i.label === "Check fit again"), "no Check fit again before the first result");
assert.equal(rowMenuItems(rows[0], v("fits"), menuCtx({ retryTitle: "A fit check is in progress." })).find((i) => i.label === "Check fit again").disabledReason, "A fit check is in progress.");
assert.equal(rowMenuItems({ ...rows[1], isDefault: true }, v("fits"), menuCtx()).find((i) => i.label === "Set as auto-start default").disabledReason,
  "This preset is the auto-start default.");
assert.deepEqual(partialMenuItems({ ...model("h.gguf"), incomplete: "missing shard 2 of 3" }, () => {}).map((i) => [i.label, i.disabledReason, i.danger]),
  [["Delete partial download", undefined, true]]);
assert.equal(partialMenuItems({ ...model("h.gguf"), downloading: true }, () => {})[0].disabledReason, "A download is writing this model.");
// What uses a model, from the plan's typed usage: the presets by name (the default marked), the
// servers serving it, then the rest. A server serving it is a blocker: the backend refuses that
// delete, so it is no use to acknowledge.
const noUsage = { presets: [], settings_extra_args: false, autostart: false, serving: [] };
const typedUsage = {
  presets: [{ id: "p1", name: "coding-32k", is_default: false }, { id: "p2", name: "chat-8k", is_default: true }],
  settings_extra_args: true, autostart: true,
  serving: [{ kind: "ion" }, { kind: "external", name: "llama-server", pid: 4120 }],
};
const typedUses = modelUses(typedUsage);
assert.deepEqual(typedUses.presets, ["coding-32k", "chat-8k (the default)"]);
assert.equal(typedUses.serving.length, 2);
assert.match(typedUses.serving[1], /llama-server/);
assert.match(typedUses.serving[1], /4120/);
assert.equal(typedUses.other.length, 2, "Settings and auto-start, one use each");
assert.deepEqual(modelUses(noUsage), { presets: [], serving: [], other: [] });
assert.deepEqual(modelUses(undefined), { presets: [], serving: [], other: [] });

// The menus run their actions; a right-click opens the row's menu at the pointer.
for (const label of ["Rename", "Delete preset", "Set as auto-start default"]) choose(rowTree(record, "setup:p1"), label);
assert.deepEqual(calls.splice(0), [["rename", "setup:p1"], ["delete", "setup:p1"], ["default", "setup:p1"]]);
for (const label of ["Delete model…", "Show in folder", "Set as auto-start default"]) choose(rowTree(record, baseId), label);
assert.deepEqual(calls.splice(0), [["delete", baseId], ["folder", "/m/a.gguf"], ["default", baseId]]);
let prevented = false;
rowTree(record, baseId).props.onContextMenu({ preventDefault() { prevented = true; }, clientX: 12, clientY: 34 });
assert.ok(prevented, "the right-click opens ion's menu, not the webview's");
assert.deepEqual(calls.splice(0), [["menu", { id: baseId, x: 12, y: 34 }]]);
const openAt = (id) => elements(rowTree({ menuAt: { id: baseId, x: 12, y: 34 } }, id)).find((el) => hooked(el) && el.type.name.startsWith("ActionMenu")).props.open;
assert.deepEqual(openAt(baseId), { x: 12, y: 34 }, "the menu opens where the row was right-clicked");
assert.equal(openAt(setupId), null, "only that row's menu");
const defaultRows = rows.map((r) => (r.id === "setup:p1" ? { ...r, isDefault: true } : r));
assert.match(rowHtml(html({ rows: defaultRows }), "setup:p1"), /title="Auto-start default"[^>]*><span[^>]*>Auto-start default<\/span><span aria-hidden="true"[^>]*>Default</, "a narrow list has room for one word of it");
assert.doesNotMatch(rowHtml(all, "setup:p1"), /Auto-start default|Sign-in default/);

// The setup's two-step inline Delete. The first click only arms it; the second deletes.
assert.equal(deleteStep(NO_DELETE, "setup:p1"), "arm");
assert.equal(deleteStep({ ...NO_DELETE, armed: "setup:p1" }, "setup:p1"), "delete");
assert.equal(deleteStep({ ...NO_DELETE, armed: "model:/m/a.gguf" }, "setup:p1"), "arm", "another row's Delete arms that row");
// The confirmation is the server panel's: no row shows one.
const armedSetup = html({ confirming: { ...NO_DELETE, armed: "setup:p1" } });
assert.doesNotMatch(armedSetup, />Cancel<|Confirm delete|Delete anyway|>Delete</);
// Confirmations are inline, never window.confirm: in every file of Home's server panel and list, subfolders too.
for (const name of readdirSync(new URL("../src/components/home/", import.meta.url), { recursive: true }).map((f) => f.replaceAll("\\", "/")).filter((f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f))) {
  assert.doesNotMatch(read(`../src/components/home/${name}`), /window\.confirm|\bconfirm\(/, `${name}: confirmations are inline, never window.confirm`);
}

// A model's deletion. The first click asks what names the model; the confirmation names them.
assert.equal(deleteStep(NO_DELETE, "model:/m/a.gguf"), "check_usage");
const reviewedPlan = (usage) => ({ model: "/m/a.gguf", remove: [], optional: [], keep: [], keep_count: 0, keep_bytes: 0, keep_folders: 0, keep_unreadable: 0, id: "plan-a", usage, review: "r-a" });
const armedModel = { ...NO_DELETE, armed: "model:/m/a.gguf", plan: reviewedPlan({ ...noUsage, presets: [{ id: "p1", name: "Long context", is_default: false }] }) };
// Settings' Extra arguments and auto-start are breaks to acknowledge too; a server serving the
// model leaves nothing to click but Cancel.
for (const usage of [{ ...noUsage, settings_extra_args: true }, { ...noUsage, autostart: true }]) {
  assert.equal(deleteStep({ ...NO_DELETE, armed: "model:/m/a.gguf", plan: reviewedPlan(usage) }, "model:/m/a.gguf"), "acknowledge");
}
const servingModel = { ...NO_DELETE, armed: "model:/m/a.gguf", plan: reviewedPlan({ ...noUsage, serving: [{ kind: "ion" }] }) };
for (const from of ["panel", "menu"]) assert.equal(deleteStep(servingModel, "model:/m/a.gguf", from), null, from);
assert.equal(deleteStep({ ...servingModel, acknowledged: true }, "model:/m/a.gguf"), null);
// A model something names takes an additional confirmation: the panel's Continue… acknowledges the
// breaks, then the button that names them deletes.
assert.equal(deleteStep(armedModel, "model:/m/a.gguf"), "acknowledge");
assert.equal(deleteStep({ ...armedModel, acknowledged: true }, "model:/m/a.gguf"), "delete");
// The row menu's Delete only asks: it neither acknowledges nor deletes a model something names.
assert.equal(deleteStep(armedModel, "model:/m/a.gguf", "menu"), null);
assert.equal(deleteStep({ ...armedModel, acknowledged: true }, "model:/m/a.gguf", "menu"), null);
assert.equal(deleteStep(NO_DELETE, "model:/m/a.gguf", "menu"), "check_usage");
assert.equal(deleteStep({ ...NO_DELETE, armed: "model:/m/a.gguf" }, "model:/m/a.gguf"), "delete", "a model nothing names takes two clicks");
assert.equal(deleteStep({ ...NO_DELETE, armed: "model:/m/a.gguf" }, "model:/m/a.gguf", "menu"), "delete", "from the menu too");
assert.equal(deleteStep({ ...NO_DELETE, checking: "model:/m/c.gguf" }, "model:/m/a.gguf"), null, "nothing starts while a usage check runs");
assert.equal(deleteStep({ ...NO_DELETE, deleting: "setup:p1" }, "setup:p1"), null, "nothing starts while a delete runs");
assert.doesNotMatch(html({ confirming: armedModel }), /In use|Delete anyway|Confirm delete/, "the uses show in the server panel");
// An incomplete model is deleted the same way, under its `model:<path>` key.
const partial = { ...model("h.gguf"), incomplete: "missing shard 2 of 3" };
const incompleteTree = elements(ModelListView(props({ ...record, incomplete: [partial] })));
const incompleteItem = incompleteTree.find((el) => el.props?.["data-incomplete"] === "/m/h.gguf");
assert.ok(incompleteItem.props.className.split(/\s+/).includes("h-7"), "an incomplete download is one line too");
choose(incompleteItem, "Delete partial download");
assert.deepEqual(calls.splice(0), [["delete", "model:/m/h.gguf"]]);
incompleteItem.props.onContextMenu({ preventDefault() {}, clientX: 1, clientY: 2 });
assert.deepEqual(calls.splice(0), [["menu", { id: "model:/m/h.gguf", x: 1, y: 2 }]]);
assert.match(html({ incomplete: [{ ...partial, downloading: true }] }), /missing shard 2 of 3\. It can be deleted once the download has ended\./);
assert.match(html({ incomplete: [partial] }), /missing shard 2 of 3\. Download it again to finish, or delete it\./);
// An MLX model whose update was cut off is listed twice: the installed version, and the new files.
{
  const installed = row("model:/m/owner__repo", "model", { ...model("owner__repo"), path: "/m/owner__repo" });
  const update = { ...model("owner__repo"), path: "/m/owner__repo/config.json.part", incomplete: "update cut off; the installed version still works" };
  const both = html({ rows: [installed], incomplete: [update] });
  assert.match(both, /update cut off; the installed version still works\. Download it again to finish, or delete it\./);
  assert.match(both, /data-incomplete="\/m\/owner__repo\/config\.json\.part"/);
}
const downloadingItem = elements(ModelListView(props({ incomplete: [{ ...partial, downloading: true }] })))
  .find((el) => el.props["data-incomplete"] === partial.path);
assert.equal(menuOf(downloadingItem)[0].disabledReason, "A download is writing this model.");
// Missing files keep the action row while the missing-file reason replaces the check.
const gone = { name: "/m/x.gguf", path: "/m/x.gguf", size_bytes: 0, context_length: null, incomplete: "model file not found" };
const goneRows = [...rows, row("model:/m/x.gguf", "model", gone), row("setup:p9", "setup", gone)];
const goneHtml = html({ rows: goneRows, views: { ...views, "model:/m/x.gguf": v("setup", { text: "the model file is missing" }), "setup:p9": v("checking") } });
assert.match(rowHtml(goneHtml, "model:/m/x.gguf"), /model file not found/);
assert.doesNotMatch(rowHtml(goneHtml, "model:/m/x.gguf"), /Setup problem/);
for (const item of goneRows.slice(-2)) {
  const items = menuOf(rowTree({ rows: goneRows }, item.id));
  const remove = items.find((i) => i.label === (item.kind === "model" ? "Delete model…" : "Delete preset"));
  assert.equal(remove.disabledReason, item.kind === "model" ? "model file not found" : undefined, "only the missing model file cannot be deleted");
  assert.equal(items.find((i) => i.label === "Check fit again")?.disabledReason ?? "model file not found", "model file not found", "a missing file is not checked");
}
assert.match(rowHtml(goneHtml, "setup:p9"), /model file not found/, "its setups carry the file's reason too, and no check state");
assert.doesNotMatch(rowHtml(goneHtml, "setup:p9"), /checking fit/);
// A row without a view yet shows size and format only.
assert.match(rowHtml(html({ views: {} }), "model:/m/a.gguf"), /4\.9 GB/);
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
  incomplete: [], totalBytes: 40 * gb, onSelect() {}, onChanged() {}, ...extra });
const list = renderToStaticMarkup(createElement(ModelList, listProps()));
assert.match(rowHtml(list, "model:/m/a.gguf"), /✓ fits · context 16,384/);
assert.match(rowHtml(list, "model:/m/b.gguf"), /checking fit…/, "a row with no answer yet is Checking");
assert.equal(list.split("llama-server not found").length - 1, 1, "the one setup problem is the banner");
assert.match(list, /\+ Download/);
const topSetup = v("setup", { text: "port taken" });
const mixed = renderToStaticMarkup(createElement(ModelList, listProps({ topView: topSetup })));
assert.match(rowHtml(mixed, "setup:p1"), /Setup problem: llama-server not found/, "a top card with another setup problem leaves no banner");
const free = renderToStaticMarkup(createElement(ModelList, listProps({ checksLaunches: false, topView: topSetup })));
assert.doesNotMatch(free, /fits|checking fit|llama-server not found/, "free ion rows show size and format only");
assert.equal(free.split("port taken").length - 1, 1, "free ion shows the top card's setup problem once");
// The banner's Check again reads Checking again… while the top card it came from rechecks.
const topPending = renderToStaticMarkup(createElement(ModelList, listProps({ checksLaunches: false, topView: topSetup, queue: { ...queue, pending: (id) => id === "top" } })));
assert.match(topPending, /Checking again…/);
assert.doesNotMatch(free, /Checking again…/);

// The container's handlers, called from the tree it renders, with every IPC call recorded.
const ipc = [];
let usage = noUsage;
globalThis.fixtureInvoke = async (command, args) => {
  ipc.push({ command, args });
  return command === "delete_plan" ? planOf(args.path) : command === "delete_preset" ? { status: "deleted" } : null;
};
const planOf = (path) => ({ model: path, remove: [{ path: path.slice(3), bytes: gb, kind: "file" }], optional: [], keep: [], keep_count: 0, keep_bytes: 0, keep_folders: 0, keep_unreadable: 0, id: `plan:${path}`, usage, review: `review:${path}` });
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
renderToStaticMarkup(createElement(Probe, {}));
// The models pane no longer collapses: its heading is a heading, not a toggle.
assert.equal(findElement(listTree, (el) => el.type === "h2")?.props.children, "Your models");
assert.equal(findElement(listTree, (el) => el.props?.["aria-expanded"] !== undefined && el.props?.["aria-controls"] === "home-models-content"), undefined);
const viewProps = listView(listTree);
// A model that setups name: the menu's first click asks what names it and what its delete
// removes; more menu clicks delete nothing, as only the server panel's two confirmations do
// (src/row-menu.test.tsx renders them).
usage = { ...noUsage, presets: [{ id: "p1", name: "Long context", is_default: false }] };
// The row menu's Delete does not wait for the checks it starts: let them answer first.
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
await viewProps.onDelete("model:/m/a.gguf");
await settle();
assert.deepEqual(ipc.splice(0), [{ command: "delete_plan", args: { path: "/m/a.gguf" } }], "the first click reads the review, once, and deletes nothing");
await viewProps.onDelete("model:/m/a.gguf");
await viewProps.onDelete("model:/m/a.gguf");
assert.deepEqual(ipc.splice(0), [], "the menu never skips the confirmations");
assert.equal(changed, 0);
// Another row's Delete moves the confirmation there.
await viewProps.onDelete("setup:p1");
await viewProps.onDelete("setup:p1");
assert.deepEqual(ipc.splice(0), [{ command: "delete_preset", args: { id: "p1" } }]);
assert.equal(changed, 1, "Home reloads after a delete");
// A model nothing names takes two clicks.
usage = noUsage;
await viewProps.onDelete("model:/m/c.gguf");
await settle();
await viewProps.onDelete("model:/m/c.gguf");
assert.deepEqual(ipc.splice(0), [
  { command: "delete_plan", args: { path: "/m/c.gguf" } },
  { command: "delete_model", args: { path: "/m/c.gguf", planId: "plan:/m/c.gguf", review: "review:/m/c.gguf", includeOptional: false } },
], "the delete sends the reviewed plan's id and review, and the box unticked");
{
  // A ticked box reaches the command (src/delete-plan.test.tsx ticks it).
  const { api } = await load("src/api/tauri.ts");
  await api.deleteModel("/m/c.gguf", "plan-1", "r-1", true);
  assert.deepEqual(ipc.splice(0), [{ command: "delete_model", args: { path: "/m/c.gguf", planId: "plan-1", review: "r-1", includeOptional: true } }]);
  // The picture file's box adds its own argument.
  await api.deleteModel("/m/c.gguf", "plan-1", "r-1", false, true);
  assert.deepEqual(ipc.splice(0), [{ command: "delete_model", args: { path: "/m/c.gguf", planId: "plan-1", review: "r-1", includeOptional: false, includePicture: true } }]);
}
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
// A late delete review never arms a Delete: not after a paths save, nor during a paths
// operation. The list and its store come from one bundle.
{
  const together = await build({
    absWorkingDir: root, stdin: { contents: 'export { ModelList, ModelListView } from "./src/components/home/ModelList.tsx"; export { useAppStore } from "./src/store/appStore.ts";', resolveDir: root, loader: "ts" },
    bundle: true, write: false, platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
    plugins: [{ name: "stub-tauri-ipc", setup(builder) {
      builder.onResolve({ filter: /^@tauri-apps\// }, ({ path }) => ({ path, namespace: "fixture" }));
      builder.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({
        contents: "export const invoke = (command, args) => globalThis.fixtureInvoke(command, args); export const listen = async () => () => {};",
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
    if (command === "delete_plan") return new Promise((resolve) => pendingUsage.push({ path: args.path, resolve }));
    return Promise.resolve(null);
  };
  // a paths save while the answer is on its way
  let viewP = pressable();
  const first = viewP.onDelete("model:/m/a.gguf");
  listStore.setState({ pathsRevision: listStore.getState().pathsRevision + 1 });
  pendingUsage.shift().resolve(planOf("/m/a.gguf"));
  await first;
  await viewP.onDelete("model:/m/a.gguf");
  assert.ok(!seen.includes("delete_model"), "an answer from before the paths save arms nothing");
  // a paths operation under way when the answer comes
  seen.length = 0;
  viewP = pressable();
  const during = viewP.onDelete("model:/m/c.gguf");
  listStore.setState({ pathsBusy: true });
  pendingUsage.shift().resolve(planOf("/m/a.gguf"));
  await during;
  listStore.setState({ pathsBusy: false });
  await viewP.onDelete("model:/m/c.gguf");
  pendingUsage.splice(0).forEach((p) => p.resolve(planOf(p.path)));
  assert.ok(!seen.includes("delete_model"), "an answer that lands during a paths operation arms nothing");
  // During a paths operation every delete item says why it waits. Server rendering reads the
  // store's initial state.
  Object.assign(listStore.getInitialState(), { pathsBusy: true });
  assert.equal(pressable().deleteWait, "Wait for the models folder change to finish.");
  Object.assign(listStore.getInitialState(), { pathsBusy: false });
  assert.equal(pressable().deleteWait, null);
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
