import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import ts from "typescript";

const require = createRequire(import.meta.url);
function load(path) {
  const module = { exports: {} };
  const code = ts.transpileModule(readFileSync(path, "utf8"), {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  vm.runInNewContext(code, { module, exports: module.exports,
    require: name => name.startsWith(".") ? load(resolve(dirname(path), name + ".ts")) : require(name),
  });
  return module.exports;
}
const { emptyServingDiagnostics, updateServingDiagnostics } = load(fileURLToPath(new URL("../src/lib/servingDiagnostics.ts", import.meta.url)));
const empty = emptyServingDiagnostics();
let diagnostic = updateServingDiagnostics(empty, "load_tensors: offloaded 50/81 layers to GPU", 1);
assert.equal(diagnostic.offloadedLayers, 50);
assert.equal(diagnostic.totalLayers, 81);
diagnostic = updateServingDiagnostics(diagnostic, "49.34.587.138 I slot print_timing: id 1 | task 284 | n_gen = 202, tg = 2.44 t/s, tg_3s = 2.41 t/s", 2);
assert.equal(diagnostic.tokensPerSecond, 2.44);
assert.equal(diagnostic.measuredAt, 2);
for (const line of [
  "slot print_timing: prompt processing, n_tokens = 2048, t = 6.35 s / 322.69 tokens per second",
  "prompt eval time = 12 ms / 12 tokens (1 ms per token, 1000 tokens per second)",
  "prompt    eval time = 12 ms / 12 tokens (1 ms per token, 1000 tokens per second)",
  "load_tensors: offloaded 99/81 layers to GPU",
  "load_tensors: offloaded 0/0 layers to GPU",
  "slot print_timing: n_gen = 10, tg = 0 t/s",
  "unrecognized model log format",
]) assert.equal(updateServingDiagnostics(diagnostic, line, 3), diagnostic);
diagnostic = updateServingDiagnostics(diagnostic, "llama_perf_context_print: eval time = 4000 ms / 20 runs (200 ms per token, 5.00 tokens per second)", 4);
assert.equal(diagnostic.tokensPerSecond, 5);
diagnostic = updateServingDiagnostics(diagnostic, "50.11.480.776 W srv stop: cancel task, id_task = 284", 5);
assert.equal(diagnostic.cancellationCount, 1);
assert.equal(diagnostic.lastCancellationAt, 5);
assert.equal(diagnostic.tokensPerSecond, 5, "cancellation does not erase a valid measurement or fabricate a failure");

// Exercise the production store, including lifecycle/event races and log eviction.
const { useAppStore: store } = load(fileURLToPath(new URL("../src/store/appStore.ts", import.meta.url)));
const server = (id, phase) => ({ id, phase, config: null, pid: null, stop_error: null });
store.getState().setPlatform({ engine: "llamacpp", os: "windows" });
store.getState().applyServerState(server(1, "starting"));
const log = (id, message) => store.getState().appendLog({ server_id: id, ts: 100, stream: "stderr", message });
log(1, "load_tensors: offloaded 50/81 layers to GPU");
store.getState().applyServerState(server(1, "ready"));
log(1, "slot print_timing: n_gen = 202, tg = 2.44 t/s");
for (let i = 0; i < 510; i++) log(1, `ordinary line ${i}`);
assert.equal(store.getState().logs.length, 500);
assert.equal(store.getState().servingDiagnostics.offloadedLayers, 50, "evicting startup logs must retain the offload measurement");
store.getState().clearLogs();
assert.equal(store.getState().servingDiagnostics.tokensPerSecond, 2.44, "clearing the console must not erase current serving diagnostics");
log(0, "load_tensors: offloaded 81/81 layers to GPU");
log(2, "load_tensors: offloaded 81/81 layers to GPU");
assert.equal(store.getState().logs.length, 0, "only the current engine may append owned output");
assert.equal(store.getState().servingDiagnostics.offloadedLayers, 50);
log(undefined, "load_tensors: offloaded 81/81 layers to GPU");
assert.equal(store.getState().servingDiagnostics.offloadedLayers, 50, "unowned notes never become measurements");
store.getState().applyServerExit({ id: 1 });
assert.equal(store.getState().servingDiagnostics.tokensPerSecond, null);
log(1, "fatal: failed to allocate model memory");
assert.equal(store.getState().logs.at(-1).message, "fatal: failed to allocate model memory", "buffered fatal stderr must survive the exit event");
log(1, "slot print_timing: n_gen = 100, tg = 20 t/s");
assert.equal(store.getState().servingDiagnostics.tokensPerSecond, null, "late output cannot revive an exited engine");
store.getState().applyServerState(server(2, "starting"));
const logsAfterRestart = store.getState().logs.length;
log(1, "fatal: replaced engine output");
assert.equal(store.getState().logs.length, logsAfterRestart, "replaced engine output must still be rejected");
log(2, "load_tensors: offloaded 81/81 layers to GPU");
assert.equal(store.getState().applyServerState(server(1, "ready")), false);
assert.equal(store.getState().servingDiagnostics.offloadedLayers, 81);
store.getState().applyServerState(server(2, "ready"));
assert.equal(store.getState().servingDiagnostics.offloadedLayers, 81);
store.getState().applyServerExit({ id: 2 });
store.getState().setPlatform({ engine: "mlx", os: "macos" });
store.getState().applyServerState(server(3, "starting"));
log(3, "slot print_timing: n_gen = 100, tg = 20 t/s");
assert.equal(store.getState().servingDiagnostics.tokensPerSecond, null, "llama log parser must not interpret MLX output");
console.log("Serving diagnostics passed: actual offload, generation/prefill distinction, cancellation, log eviction and stale engine ownership.");
