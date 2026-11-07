import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

// Run the real effect body, including its returned cleanup, with deferred IPC.
// No native settings or services are read or changed by this fixture.
const source = ts.createSourceFile("Settings.tsx", readFileSync(new URL("../src/pages/Settings.tsx", import.meta.url), "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const effects = [];
function visit(node) {
  if (ts.isCallExpression(node) && node.expression.getText(source) === "useEffect"
      && node.arguments[0]?.getText(source).includes("api.listPresets()")) effects.push(node);
  ts.forEachChild(node, visit);
}
visit(source);
assert.equal(effects.length, 1, "Settings must load saved presets in a mount effect");
const [effect] = effects;
const dependencies = effect.arguments[1].elements.map((node) => node.getText(source));
for (const dependency of ["pathsBusy", "pathsRevision", "presetReload", "setPresetStore"]) {
  assert.ok(dependencies.includes(dependency), `missing reload dependency: ${dependency}`);
}
const body = ts.transpileModule(`(${effect.arguments[0].getText(source)})`, {
  compilerOptions: { target: ts.ScriptTarget.ES2022 },
}).outputText;

const persisted = { presets: [{ id: "saved-default", name: "Saved preset" }], default_id: "saved-default" };
const settle = () => new Promise((resolve) => setImmediate(resolve));
function fixture({ busy = false } = {}) {
  let resolve, reject;
  const request = new Promise((ok, fail) => { resolve = ok; reject = fail; });
  const state = { pathsRevision: 1, presets: [], defaultPresetId: null };
  const view = { loaded: true, error: "old error" };
  let calls = 0;
  const cleanup = vm.runInNewContext(body, {
    pathsBusy: busy,
    pathsRevision: 1,
    api: { listPresets: () => { calls += 1; return request; } },
    useAppStore: { getState: () => state },
    setPresetsLoaded: (value) => { view.loaded = value; },
    setPresetError: (value) => { view.error = value; },
    setPresetStore: (presets, defaultId, revision) => {
      if (state.pathsRevision !== revision) return false;
      state.presets = presets;
      state.defaultPresetId = defaultId;
      return true;
    },
  })();
  return { state, view, resolve, reject, cleanup, calls };
}

const fresh = fixture();
assert.equal(fresh.calls, 1);
assert.equal(fresh.view.loaded, false);
assert.equal(fresh.view.error, null);
fresh.resolve(persisted);
await settle();
assert.equal(fresh.state.defaultPresetId, "saved-default");
assert.equal(fresh.state.presets[0].name, "Saved preset");
assert.equal(fresh.view.loaded, true);

const noDefault = fixture();
noDefault.resolve({ presets: [], default_id: null });
await settle();
assert.equal(noDefault.view.loaded, true);
assert.equal(noDefault.state.defaultPresetId, null);
assert.equal(noDefault.view.error, null);

const failed = fixture();
failed.reject(new Error("preset file unavailable"));
await settle();
assert.equal(failed.view.loaded, false);
assert.match(failed.view.error, /preset file unavailable/);
assert.equal(failed.state.defaultPresetId, null);
failed.cleanup();
const retry = fixture();
retry.resolve(persisted);
await settle();
assert.equal(retry.view.loaded, true);
assert.equal(retry.view.error, null);

for (const invalidate of ["cleanup", "revision"]) {
  for (const outcome of ["resolve", "reject"]) {
    const stale = fixture();
    if (invalidate === "cleanup") stale.cleanup();
    else stale.state.pathsRevision += 1;
    if (outcome === "resolve") stale.resolve(persisted);
    else stale.reject(new Error("stale failure"));
    await settle();
    assert.equal(stale.state.defaultPresetId, null);
    assert.equal(stale.view.loaded, false);
    assert.equal(stale.view.error, null);
  }
}
const busy = fixture({ busy: true });
assert.equal(busy.calls, 0);
assert.equal(busy.view.loaded, false);
assert.equal(busy.view.error, null);
assert.equal(busy.cleanup, undefined);
console.log("Settings preset hydration passed: saved default, loading, failure/retry, unmount and path-revision cancellation, migration deferral.");
