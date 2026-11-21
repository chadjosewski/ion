// The Herd-default IPC wrappers send the commands and arguments the Rust side takes.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

const require = createRequire(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const calls = [];
const result = await build({
  absWorkingDir: root, entryPoints: ["src/api/tauri.ts"], bundle: true, write: false,
  platform: "node", format: "cjs",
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
globalThis.fixtureInvoke = async (command, args) => { calls.push({ command, args }); return null; };
vm.runInThisContext(`(function (module, exports, require) {${result.outputFiles[0].text}\n})`, { filename: "tauri.ts" })(module, module.exports, require);
const { api } = module.exports;

const settings = { default_host: "127.0.0.1", default_port: 8123, llama_server_path: null, ctx_size: 1234,
  n_gpu_layers: null, threads: null, extra_args: null, recommended_flags: true };
await api.updateSettings(settings);
await api.updateSettings(settings, ["ctx_size"]);
await api.getHerdDefaults();
await api.keepSettingValue("ctx_size");
await api.restoreHerdDefault("ctx_size");
await api.dismissDefaultsNotice();
assert.deepEqual(calls, [
  // A page Save sends no list: the backend drops the record of each field it changes.
  { command: "update_settings", args: { settings } },
  { command: "update_settings", args: { settings, dropMarkers: ["ctx_size"] } },
  { command: "get_herd_defaults", args: undefined },
  { command: "keep_setting_value", args: { field: "ctx_size" } },
  { command: "use_herd_default", args: { field: "ctx_size" } },
  { command: "dismiss_defaults_notice", args: undefined },
]);
console.log("Herd default checks passed");
