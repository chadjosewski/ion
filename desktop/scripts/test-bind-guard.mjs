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

const { isLoopbackHost, isConfirmation, optionsQuestion } = await load("src/lib/bindGuard.ts");
for (const host of ["localhost", "LOCALHOST", "127.0.0.1", "127.1.2.3", "127.255.255.255", "::1", "[::1]", "0:0:0:0:0:0:0:1", "[0000:0:0:0:0:0:0:0001]", "0::1"]) {
  assert.equal(isLoopbackHost(host), true, host);
}
for (const host of ["", " ", "localhost.", " localhost", "127.0.0.1\n", "localhost\r", "127.0.0.01", "127.1", "127.256.0.1", "128.0.0.1", "0.0.0.0", "192.0.2.1", "example.test", "::", "::ffff:127.0.0.1", "[127.0.0.1]", "[::1]:8080", ":::1", "::1%lo", "0:0:0:0:0:0:0::1"]) {
  assert.equal(isLoopbackHost(host), false, host);
}
const options = [{ option: "--tools", value: "read_file", place: "Extra arguments in Settings", allows: "Example." }];
for (const network of [true, false]) {
  const asked = { status: "confirm_options", network, host: "0.0.0.0", options };
  assert.equal(isConfirmation(asked), true);
  assert.deepEqual(JSON.parse(JSON.stringify(optionsQuestion(asked))), { network, host: "0.0.0.0", options });
}
assert.equal(isConfirmation({ status: "confirm_nonloopback" }), true);
assert.equal(optionsQuestion({ status: "confirm_nonloopback" }), null);
for (const value of [null, undefined, {}, { status: "started" }, { id: "preset" }]) {
  assert.equal(isConfirmation(value), false);
}

const { api } = await load("src/api/tauri.ts");
const config = { model_path: "fixture.gguf", host: "0.0.0.0", port: 18081 };
assert.equal(isConfirmation(await api.startServer(config)), true);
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

const { NonLoopbackWarning, BindActions, bindText } = await load("src/components/BindConfirmation.tsx");
assert.equal(renderToStaticMarkup(createElement(NonLoopbackWarning, { host: "127.0.0.1" })), "");
assert.match(renderToStaticMarkup(createElement(NonLoopbackWarning, { host: "0.0.0.0" })), /requires confirmation/);
assert.match(renderToStaticMarkup(createElement(NonLoopbackWarning, { host: "0.0.0.0", isMlx: true })), /MLX can serve only/);
for (const action of ["start", "save"]) {
  // The confirmation is a notice of the server panel: its text, and its two buttons.
  assert.match(bindText(action, "0.0.0.0", 18081), /0\.0\.0\.0:18081\. Other machines may reach this endpoint where the network permits it\. Requests require the engine API key\.$/);
  const html = renderToStaticMarkup(createElement(BindActions, { action, busy: false, onConfirm() {}, onCancel() {} }));
  assert.match(html, new RegExp(`^<button type="button"[^>]*>Confirm ${action}</button><button type="button"[^>]*>Cancel</button>$`));
  assert.match(renderToStaticMarkup(createElement(BindActions, { action, busy: true, onConfirm() {}, onCancel() {} })), /^<button type="button" disabled=""[^>]*>Confirm [a-z]+<\/button><button type="button" disabled=""/);
}
// With options, their names come first, then what each allows before its value and place, and network access joins the same question when it needs one.
const question = { network: true, host: "0.0.0.0", options: [...options, { option: "--connect", value: null, place: "the variable LLAMA_ARG_CONNECT", allows: "Second." }] };
assert.match(bindText("start", "0.0.0.0", 18081, question), /^Allow --tools, --connect and network access\?\nExample: --tools read_file \(Extra arguments in Settings\)\.\nSecond: --connect \(the variable LLAMA_ARG_CONNECT\)\.\nNetwork access: The server will listen on 0\.0\.0\.0:18081\. /);
assert.doesNotMatch(bindText("save", "127.0.0.1", 18081, { ...question, network: false }), /network|18081/i);
console.log("Bind guard checks passed: strict loopback cases, additive IPC confirmation defaults, and warning/confirmation rendering.");
