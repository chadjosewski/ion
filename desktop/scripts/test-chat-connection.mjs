import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import ts from "typescript";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
async function load(entry) {
  const result = await build({
    absWorkingDir: root, entryPoints: [entry], bundle: true, write: false,
    platform: "node", format: "cjs", external: ["react", "react-dom", "react/jsx-runtime"],
  });
  const module = { exports: {} };
  vm.runInNewContext(result.outputFiles[0].text, { module, exports: module.exports, require, URL, console }, { filename: entry });
  return module.exports;
}
const { mlxConnectionTarget, mlxConnectionState, connectionModelId, connectionSnapshotKey, copyConnectionValue } = await load("src/lib/chatConnection.ts");
for (const [endpoint, expected] of [
  ["127.0.0.1:8080", "http://127.0.0.1:8080/v1"],
  ["127.2.3.4:8081", "http://127.2.3.4:8081/v1"],
  ["LOCALHOST:9000", "http://localhost:9000/v1"],
  ["[::1]:8080", "http://[::1]:8080/v1"],
  ["[0:0:0:0:0:0:0:1]:8080", "http://[::1]:8080/v1"],
]) assert.equal(mlxConnectionTarget(endpoint)?.baseUrl, expected);
for (const endpoint of ["", "localhost", "localhost:0", "localhost:65536", "localhost:-1", "localhost:1.5", "user@localhost:8080", "localhost:8080/path", "localhost:8080?key=x", "localhost:8080#fragment", "127.1:8080", "0.0.0.0:8080", "[::]:8080", "192.0.2.1:8080", "example.test:8080", " localhost:8080", "::1:8080"]) {
  assert.equal(mlxConnectionTarget(endpoint), null, endpoint);
}

const config = { model_path: "/models/current", host: "127.0.0.1", port: 8080 };
const stopped = { id: 2, phase: "stopped", config: null, pid: null, stop_error: null };
const ready = { ...stopped, phase: "ready", config, pid: 10 };
const response = { running: true, endpoint: "127.0.0.1:8080", model_id: "/models/current", autostart: null };
const target = mlxConnectionTarget(response.endpoint);
assert.equal(mlxConnectionState(stopped, null).target, null);
assert.match(mlxConnectionState(stopped, null).message, /Choose a model on Home and start the server\./);
assert.match(mlxConnectionState({ ...ready, config: null }, response).message, /Check the host and port in Home(?:'|’)s Options\./);
for (const file of ["../src/lib/chatConnection.ts", "../src/components/MlxChatConnection.tsx"]) {
  assert.doesNotMatch(readFileSync(new URL(file, import.meta.url), "utf8"), /Server page|Models page|Presets page|Dashboard/, `${file} names only pages ion has`);
}
assert.match(readFileSync(new URL("../src/components/MlxChatConnection.tsx", import.meta.url), "utf8"), /Check the running server on Home, then refresh these details\./);
assert.equal(mlxConnectionState({ ...stopped, config }, { ...response, running: false }).target, null, "old config and failed poll are not an active connection");
assert.match(mlxConnectionState({ ...ready, phase: "starting" }, response).message, /model is loading/);
// Readiness checks that ended without an answer: not ready, and the message says what to do.
{
  const unknown = mlxConnectionState({ ...ready, phase: "starting", readiness: { attempt: 1, unknown: "deadline" } }, response);
  assert.doesNotMatch(unknown.message, /model is loading/);
  assert.match(unknown.message, /Retry or Stop on Home/);
  assert.match(mlxConnectionState({ ...ready, phase: "starting", readiness: { attempt: 2, unknown: null } }, response).message, /model is loading/,
    "a Retry's checks are under way");
  assert.equal(connectionModelId(target, response, { ...ready, phase: "starting", readiness: { attempt: 1, unknown: "deadline" } }), null);
  assert.notEqual(connectionSnapshotKey({ ...ready, phase: "starting" }, response),
    connectionSnapshotKey({ ...ready, phase: "starting", readiness: { attempt: 1, unknown: "deadline" } }, response));
}
assert.match(mlxConnectionState({ ...ready, phase: "stopping" }, response).message, /server is stopping/);
assert.equal(mlxConnectionState(ready, { ...response, endpoint: "localhost:9000" }).target.baseUrl, target.baseUrl, "retained running config wins over a mismatched poll");
assert.equal(mlxConnectionState({ ...ready, config: null }, response).unavailable, true);
assert.equal(connectionModelId(target, response, ready), "/models/current");
for (const status of [null, { ...response, running: false }, { ...response, endpoint: "localhost:9000" }, { ...response, model_id: null }, { ...response, model_id: " " }]) {
  assert.equal(connectionModelId(target, status, ready), null);
}
assert.equal(connectionModelId(target, { ...response, model_id: "cached/unrelated-model" }, ready), null, "a cached first result is not the model used to start this server");
assert.equal(connectionModelId(target, response, stopped), null, "external catalog entries do not identify the configured model");
assert.equal(connectionModelId(target, response, { ...ready, phase: "starting" }), null);
assert.equal(connectionModelId(target, response, { ...ready, config: { ...config, port: 9000 } }), null);
assert.equal(mlxConnectionState(stopped, response).external, true);
assert.equal(mlxConnectionState(stopped, { ...response, autostart: { label: "owned", preset_name: null } }).external, false);
assert.notEqual(connectionSnapshotKey(ready, response), connectionSnapshotKey({ ...ready, phase: "stopped" }, response), "exit invalidates a formerly ready probe even if an old poll still says running");

const { MlxConnectionPanel, MlxAccessNotice } = await load("src/components/MlxChatConnection.tsx");
function render(connection, modelId = null, modelMessage = "Checking the server’s model ID…") {
  return renderToStaticMarkup(createElement(MlxConnectionPanel, { id: "connection", connection, modelId, modelMessage, onRefresh() {} }));
}
const readyHtml = render(mlxConnectionState(ready, response), response.model_id);
assert.match(readyHtml, /aria-label="Chat client connection"/);
assert.match(readyHtml, /API base URL/);
assert.match(readyHtml, /Model ID/);
assert.match(readyHtml, /value="http:\/\/127\.0\.0\.1:8080\/v1"/);
assert.match(readyHtml, /readOnly=""/);
assert.match(readyHtml, /aria-label="Copy Model ID"/);
assert.match(readyHtml, /model ion used to start this server/);
assert.match(readyHtml, /placeholder such as/);
for (const phase of ["starting", "stopping"]) {
  const html = render(mlxConnectionState({ ...ready, phase }, response), "stale-model");
  assert.doesNotMatch(html, /Copy Model ID|stale-model/);
  assert.match(html, /API base URL/);
}
assert.doesNotMatch(render(mlxConnectionState(stopped, null), "stale-model"), /API base URL|Copy Model ID|stale-model/);
assert.match(render(mlxConnectionState(ready, response)), /Checking the server’s model ID/);
assert.match(render(mlxConnectionState(ready, response), null, "The endpoint is not answering."), /role="status"/);
const externalHtml = render(mlxConnectionState(stopped, response), response.model_id);
assert.match(externalHtml, /External servers may require their own API key/);
assert.doesNotMatch(externalHtml, /placeholder such as/);
const notice = renderToStaticMarkup(createElement(MlxAccessNotice));
assert.match(notice, /Hugging Face tokens authorize model downloads/);
assert.doesNotMatch(notice, /text-orange|role="alert"/);

let written;
let release;
const copyPending = copyConnectionValue("http://[::1]:8080/v1", { writeText: (value) => { written = value; return new Promise((resolve) => { release = resolve; }); } });
assert.equal(written, "http://[::1]:8080/v1");
let complete = false;
copyPending.then(() => { complete = true; });
await Promise.resolve();
assert.equal(complete, false, "do not claim copy success before the browser confirms it");
release();
assert.equal((await copyPending).copied, true);
for (const clipboard of [undefined, { writeText: async () => { throw new Error("denied"); } }]) {
  const result = await copyConnectionValue("model", clipboard);
  assert.equal(result.copied, false);
  assert.match(result.message, /Select the field.*manually/);
}

// Execute the actual effect with deferred IPC to cover close and lifecycle races.
const source = ts.createSourceFile("MlxChatConnection.tsx", readFileSync(new URL("../src/components/MlxChatConnection.tsx", import.meta.url), "utf8"), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const effects = [];
function visit(node) {
  if (ts.isCallExpression(node) && node.expression.getText(source) === "useEffect" && node.arguments[0]?.getText(source).includes("api.checkServerStatus")) effects.push(node);
  ts.forEachChild(node, visit);
}
visit(source);
assert.equal(effects.length, 1);
const effect = ts.transpileModule(`(${effects[0].arguments[0].getText(source)})`, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
const settle = () => new Promise((resolve) => setImmediate(resolve));
function fixture() {
  let resolve, reject;
  const request = new Promise((ok, fail) => { resolve = ok; reject = fail; });
  const state = { platform: { engine: "mlx" }, server: ready, serverStatus: response, statusEpoch: 0 };
  const observed = [];
  const cleanup = vm.runInNewContext(effect, {
    engine: "mlx", expanded: true, phase: "ready", target,
    snapshotKey: connectionSnapshotKey(ready, response), key: "request",
    connectionSnapshotKey, useAppStore: { getState: () => state },
    api: { checkServerStatus: (host, port) => { assert.equal(host, target.host); assert.equal(port, target.port); return request; } },
    setProbe: (value) => observed.push(value),
  })();
  return { state, observed, cleanup, resolve, reject };
}
const success = fixture();
success.resolve(response);
await settle();
assert.equal(success.observed[0].status.model_id, response.model_id);
const failure = fixture();
failure.reject(new Error("offline"));
await settle();
assert.equal(failure.observed[0].error, true);
for (const change of ["close", "generation", "endpoint", "phase", "engine", "statusEpoch"]) {
  for (const outcome of ["resolve", "reject"]) {
    const stale = fixture();
    if (change === "close") stale.cleanup();
    else if (change === "generation") stale.state.server = { ...ready, id: ready.id + 1 };
    else if (change === "endpoint") stale.state.server = { ...ready, config: { ...config, port: 9000 } };
    else if (change === "phase") stale.state.server = { ...ready, phase: "stopped" };
    else if (change === "engine") stale.state.platform = { engine: "llamacpp" };
    else stale.state.statusEpoch += 1;
    if (outcome === "resolve") stale.resolve(response);
    else stale.reject(new Error("stale failure"));
    await settle();
    assert.equal(stale.observed.length, 0, `${change} ${outcome} must not publish stale details`);
  }
}
console.log("Chat connection checks passed: local IPv4/IPv6 URLs, actual endpoint selection, readiness/rendering, external authentication guidance, clipboard fallback, and stale probe cancellation.");
