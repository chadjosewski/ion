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

const { hardwareLine } = await load("src/components/HardwareLine.tsx");
const gib = 1024 ** 3;
const gpu = (index, total, free) => ({ index, name: `GPU ${index}`, uuid: "", pci_bus_id: "", driver_version: "", memory_total_bytes: total, memory_used_bytes: null, memory_free_bytes: free, compute_capability: null });
const hw = (gpus) => ({ gpus, total_memory_gb: 64, used_memory_gb: 23, free_memory_gb: 41 });
assert.equal(hardwareLine(hw([gpu(0, 16 * gib, 8 * gib), gpu(1, 24 * gib, 21.25 * gib)])), "GPU 0 8.0/16.0 GB free · GPU 1 21.3/24.0 GB free · RAM 41.0/64.0 GB free");
assert.equal(hardwareLine(hw([gpu(0, null, null), gpu(1, 24 * gib, 21.25 * gib)])), "GPU 1 21.3/24.0 GB free · RAM 41.0/64.0 GB free", "a GPU with unknown memory is left out");
assert.equal(hardwareLine(null), "Reading hardware…");
console.log("hardware line: ok");
