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

const { homeRows, topCard, slotHasServer, switchTarget, setupBadges, ownAutoStartPreset } = await load("src/lib/homeModel.ts");
const gb = 1024 ** 3;
const model = (name, extra = {}) => ({ name, path: `/m/${name}`, size_bytes: 5 * gb, context_length: null, incomplete: null, ...extra });
const preset = (id, name, model_path, extra = {}) => ({ id, name, model_path, host: "127.0.0.1", port: 8080, created_at: 1, extensions: {}, ...extra });
const models = [model("a.gguf"), model("b.gguf"), model("c.gguf", { incomplete: "missing shard 2 of 3" })];
const store = { presets: [preset("p2", "Zeta", "/m/a.gguf"), preset("p1", "Alpha", "/m/a.gguf"), preset("p3", "Gone", "/m/x.gguf")], default_id: "p1",
  last_used: { config: { model_path: "/m/b.gguf", host: "127.0.0.1", port: 8080 }, preset_id: null, per_model: { "/m/a.gguf": { ctx_size: 8192, n_gpu_layers: null, threads: null, extra_args: null, extensions: {} } } } };
const defaults = { host: "127.0.0.1", port: 8080 };
const stopped = { id: 0, phase: "stopped", config: null, pid: null };
const rows = homeRows(models, store, defaults);
// rows group setups under their model
assert.deepEqual(rows.map((r) => r.id), ["model:/m/a.gguf", "setup:p1", "setup:p2", "model:/m/b.gguf", "model:/m/x.gguf", "setup:p3"]);
assert.deepEqual(rows.filter((r) => r.isDefault).map((r) => r.id), ["setup:p1"]);
// model row uses its last options
assert.equal(rows[0].config.ctx_size, 8192);
assert.equal(rows[3].config.ctx_size, null);
// running server owns the top card
assert.deepEqual(topCard(rows, store, { ...stopped, id: 3, phase: "ready", config: rows[3].config }, null, null), { kind: "running", owner: "managed", rowId: "model:/m/b.gguf" });
const ready = { ...stopped, id: 3, phase: "ready", config: rows[3].config };
assert.equal(topCard(rows, store, ready, null, "setup:p2").kind, "config", "a selection while ion's own server runs is a switch candidate");
assert.deepEqual([topCard(rows, store, ready, null, "setup:p2").rowId, topCard(rows, store, ready, null, "setup:p2").label], ["setup:p2", "Selected"]);
assert.equal(topCard(rows, store, ready, null, "model:/m/b.gguf").kind, "running", "selecting the running row shows the running card");
const jobStatus = { running: true, endpoint: "127.0.0.1:8080", model_id: null, autostart: { label: "sign-in", preset_name: null } };
assert.equal(topCard(rows, store, stopped, jobStatus, null).owner, "autostart", "an auto-start job Home cannot switch from");
assert.equal(topCard(rows, store, stopped, { ...jobStatus, autostart: null }, null).owner, "external");
// the sign-in task's server, recognised: it owns the card from its bound setup's row, and a selection is a switch candidate
const signIn = { endpoint: "127.0.0.1:8080", preset_id: "p1", since: "7" };
assert.deepEqual(topCard(rows, store, stopped, { ...jobStatus, autostart: null }, null, signIn), { kind: "running", owner: "sign_in", rowId: "setup:p1" });
assert.deepEqual(topCard(rows, store, stopped, null, null, signIn), { kind: "running", owner: "sign_in", rowId: "setup:p1" }, "before the status poll catches up");
assert.equal(topCard(rows, store, stopped, null, "model:/m/b.gguf", signIn).kind, "config");
assert.equal(topCard(rows, store, stopped, null, "setup:p1", signIn).kind, "running", "selecting the sign-in server's row shows the running card");
assert.equal(topCard(rows, store, stopped, null, "setup:p1", signIn, true).kind, "config", "Edit opens Options on the running preset");
assert.equal(topCard(rows, store, ready, null, null, signIn).owner, "managed", "after a switch ion's own server owns the card");
// only a switch target makes rows previews
assert.equal(slotHasServer(stopped), false, "the sign-in task's server is not in the slot");
assert.equal(slotHasServer({ ...stopped, phase: "starting" }), true);
assert.equal(switchTarget(stopped, null), null, "an external server or an auto-start job Home cannot switch from");
assert.equal(switchTarget(stopped, signIn), "sign_in");
assert.equal(switchTarget({ ...stopped, phase: "starting" }, signIn), "managed", "ion's own slot server comes first");
// last used, then selection
assert.equal(topCard(rows, store, stopped, null, null).rowId, "model:/m/b.gguf");
assert.equal(topCard(rows, store, stopped, null, "setup:p2").rowId, "setup:p2", "selection wins over last used");
// a setup id that names no preset is ignored
assert.equal(topCard(rows, { ...store, last_used: { ...store.last_used, preset_id: "deleted" } }, stopped, null, null).setupName, null);
// missing last-used model falls back
const lost = { ...store, last_used: { ...store.last_used, config: { ...store.last_used.config, model_path: "/m/gone.gguf" } } };
assert.deepEqual([topCard(rows, lost, stopped, null, null).rowId, topCard(rows, lost, stopped, null, null).label], ["setup:p1", "Auto-start default"]);
assert.deepEqual([topCard(rows, { ...lost, default_id: null }, stopped, null, null).rowId, topCard(rows, { ...lost, default_id: null }, stopped, null, null).label], ["model:/m/a.gguf", "Selected"]);
assert.deepEqual(topCard([], { presets: [], default_id: null }, stopped, null, null), { kind: "empty" });
// setup rows carry their badge
const groups = [{ extension_id: "example.policy", problem: null, controls: [{ key: "flavor", label: "Flavor", help: "", kind: { type: "choice", options: [{ value: "plain", label: "Plain" }, { value: "bold", label: "Bold" }] }, default: "plain", restart: "needs_restart", provenance: null, badge: true }] }];
const badgeRows = [
  { id: "model:a.gguf", kind: "model", config: { extensions: { "example.policy": { flavor: "bold" } } } },
  { id: "setup:p1", kind: "setup", config: { extensions: { "example.policy": { flavor: "bold" } } } },
  { id: "setup:p2", kind: "setup", config: { extensions: {} } },
];
assert.deepEqual(setupBadges(badgeRows, groups), { "setup:p1": "Bold", "setup:p2": "Plain" });
assert.deepEqual(setupBadges(badgeRows, []), {}, "free ion: no badge");

// a started setup is the running row, not its model row with the same options
const started = { ...store, last_used: { config: rows[1].config, preset_id: "p1", per_model: { "/m/a.gguf": {} } } };
const startedRows = homeRows(models, started, defaults);
const { preset_id: selectedPreset, ...startedOptions } = startedRows[1].config;
assert.equal(selectedPreset, "p1", "a preset row selects its saved origin");
assert.deepEqual(startedRows[0].config, startedOptions, "the model row holds the same options without inheriting a preset selector");
const fromRust = { model_path: "/m/a.gguf", host: "127.0.0.1", port: 8080, ctx_size: null, n_gpu_layers: null, threads: null, extra_args: null };
assert.equal(topCard(startedRows, started, { ...ready, config: fromRust }, null, null).rowId, "setup:p1", "the setup last started wins among matching rows");
assert.equal(topCard(startedRows, { ...started, last_used: { ...started.last_used, preset_id: null } }, { ...ready, config: fromRust }, null, null).rowId,
  "model:/m/a.gguf", "else the first matching row");
assert.equal(topCard(rows, store, { ...ready, config: { ...fromRust, model_path: "/m/other.gguf" } }, null, null).rowId, null, "no row matches");
// extension values match whatever their key order
const extRows = homeRows([model("a.gguf")], { presets: [], default_id: null, last_used: { config: fromRust, preset_id: null,
  per_model: { "/m/a.gguf": { extensions: { "example.policy": { flavor: "bold", level: 2 } } } } } }, defaults);
assert.equal(topCard(extRows, store, { ...ready, config: { ...fromRust, extensions: { "example.policy": { level: 2, flavor: "bold" } } } }, null, null).rowId, "model:/m/a.gguf");
// the last-used card keeps the configuration last started and names its setup when it is listed
const lastSetup = topCard(rows, { ...store, last_used: { ...store.last_used, config: { ...rows[1].config, ctx_size: 4096 }, preset_id: "p1" } }, stopped, null, null);
assert.deepEqual([lastSetup.rowId, lastSetup.label, lastSetup.setupName, lastSetup.config.ctx_size], ["setup:p1", "Last used", "Alpha", 4096]);
// a last-used model that is only a missing file's setup row falls back too
assert.equal(topCard(rows, { ...store, last_used: { ...store.last_used, config: rows[5].config } }, stopped, null, null).label, "Auto-start default");
// an unrecognised selection is ignored
assert.equal(topCard(rows, store, stopped, null, "setup:deleted").label, "Last used");
// a setup on a model that is still incomplete stays listed, with that model's own reason
const partial = homeRows(models, { presets: [preset("p4", "Half", "/m/c.gguf")], default_id: null }, defaults);
assert.deepEqual(partial.map((r) => r.id), ["model:/m/a.gguf", "model:/m/b.gguf", "model:/m/c.gguf", "setup:p4"]);
assert.equal(partial[2].model.incomplete, "missing shard 2 of 3");
assert.equal(rows[4].model.incomplete, "model file not found");
assert.equal(rows[4].model.name, "/m/x.gguf");
// the fallbacks never land on a model file that is missing or incomplete
assert.equal(topCard(rows, { ...lost, default_id: "p3" }, stopped, null, null).rowId, "model:/m/a.gguf", "an auto-start default on a missing file is skipped");
assert.equal(topCard(partial, { presets: [preset("p4", "Half", "/m/c.gguf")], default_id: "p4" }, stopped, null, null).rowId, "model:/m/a.gguf");
const onlyMissing = homeRows([], { presets: [preset("p3", "Gone", "/m/x.gguf")], default_id: "p3" }, defaults);
assert.deepEqual(topCard(onlyMissing, { presets: [preset("p3", "Gone", "/m/x.gguf")], default_id: "p3" }, stopped, null, null), { kind: "empty" });
// A model's own auto-start preset: the first preset with its auto-start name on that model file,
// as Set as auto-start default writes over (TopCard) and the row menu reads (ModelList).
{
  const own = (id, name, path) => ({ id, name, model_path: path, host: "127.0.0.1", port: 8080, created_at: 1 });
  const presets = [own("x", "a · auto-start", "/m/other/a.gguf"), own("p1", "Long context", "/m/a.gguf"), own("p2", "a · auto-start", "/m/a.gguf"), own("p3", "a · auto-start", "/m/a.gguf")];
  assert.equal(ownAutoStartPreset(presets, "/m/a.gguf")?.id, "p2", "the first with its name and file");
  assert.equal(ownAutoStartPreset(presets, "/m/b.gguf"), undefined);
  assert.equal(ownAutoStartPreset([own("m", "Qwen3-MLX · auto-start", "/m/Qwen3-MLX")], "/m/Qwen3-MLX")?.id, "m");
}
console.log("home model: ok");
