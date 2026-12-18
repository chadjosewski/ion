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
  vm.runInNewContext(result.outputFiles[0].text, {
    module, exports: module.exports, require, console,
    fixtureInvoke: async (command, args) => { calls.push({ command, args }); return { status: "confirm_nonloopback" }; },
  }, { filename: entry });
  return module.exports;
}

const { isLoopbackHost, isBindConfirmation } = await load("src/lib/bindGuard.ts");
for (const host of ["localhost", "LOCALHOST", "127.0.0.1", "127.1.2.3", "127.255.255.255", "::1", "[::1]", "0:0:0:0:0:0:0:1", "[0000:0:0:0:0:0:0:0001]", "0::1"]) {
  assert.equal(isLoopbackHost(host), true, host);
}
for (const host of ["", " ", "localhost.", " localhost", "127.0.0.1\n", "localhost\r", "127.0.0.01", "127.1", "127.256.0.1", "128.0.0.1", "0.0.0.0", "192.0.2.1", "example.test", "::", "::ffff:127.0.0.1", "[127.0.0.1]", "[::1]:8080", ":::1", "::1%lo", "0:0:0:0:0:0:0::1"]) {
  assert.equal(isLoopbackHost(host), false, host);
}
assert.equal(isBindConfirmation({ status: "confirm_nonloopback" }), true);
for (const value of [null, undefined, {}, { status: "started" }, { id: "preset" }]) {
  assert.equal(isBindConfirmation(value), false);
}

const { api } = await load("src/api/tauri.ts");
const config = { model_path: "fixture.gguf", host: "0.0.0.0", port: 18081 };
assert.equal(isBindConfirmation(await api.startServer(config)), true);
assert.equal(calls.at(-1).args.confirmed, false);
await api.startServer(config, true);
assert.equal(calls.at(-1).args.confirmed, true);
await api.createPreset("fixture", config.model_path, config.host, config.port);
assert.equal(calls.at(-1).args.confirmed, false);
await api.createPreset("fixture", config.model_path, config.host, config.port, {}, true);
assert.equal(calls.at(-1).args.confirmed, true);
await api.updatePreset("id", "fixture", config.model_path, config.host, config.port);
assert.equal(calls.at(-1).args.confirmed, false);
await api.updatePreset("id", "fixture", config.model_path, config.host, config.port, {}, true);
assert.equal(calls.at(-1).args.confirmed, true);

const { NonLoopbackWarning, BindConfirmation } = await load("src/components/BindConfirmation.tsx");
assert.equal(renderToStaticMarkup(createElement(NonLoopbackWarning, { host: "127.0.0.1" })), "");
assert.match(renderToStaticMarkup(createElement(NonLoopbackWarning, { host: "0.0.0.0" })), /requires confirmation/);
assert.match(renderToStaticMarkup(createElement(NonLoopbackWarning, { host: "0.0.0.0", isMlx: true })), /MLX can serve only/);
for (const action of ["start", "save"]) {
  const html = renderToStaticMarkup(createElement(BindConfirmation, {
    host: "0.0.0.0", port: 18081, action, busy: false, onConfirm() {}, onCancel() {},
  }));
  assert.match(html, /0\.0\.0\.0:18081/);
  assert.match(html, new RegExp(`Confirm ${action}`));
  assert.match(html, /Cancel/);
  // one line: the whole text is the tooltip and takes keyboard focus; the buttons stay on the line
  assert.match(html, /^<div role="alert" class="flex min-w-0 shrink-0 items-center[^"]*"><span tabindex="0" title="[^"]*0\.0\.0\.0:18081\. Other machines may reach this endpoint where the network permits it\. Requests require the engine API key\." class="min-w-0 flex-1 truncate">/);
}
assert.match(renderToStaticMarkup(createElement(BindConfirmation, { host: "0.0.0.0", port: 1, action: "start", busy: false, onConfirm() {}, onCancel() {}, onDetails() {} })),
  /<button type="button" title="Allow network access to the model\?[^"]*"[^>]*><span class="min-w-0 truncate">[^<]*<\/span><span[^>]*>Fit check<\/span><\/button>/);
console.log("Bind guard checks passed: strict loopback cases, additive IPC confirmation defaults, and warning/confirmation rendering.");
