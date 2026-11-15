import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const code = readFileSync(new URL("../src/lib/contextCapacity.ts", import.meta.url), "utf8");
const module = { exports: {} };
vm.runInNewContext(ts.transpileModule(code, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText, { module, exports: module.exports });
const { estimateContext, serverContext, weightFitWarning } = module.exports;
const GiB = 1024 ** 3;
const model = { name: "fixture", path: "/fixture", size_bytes: 8 * GiB, context_length: 131072, kv_cache_bytes_per_token: 131072 };
const hardware = { free_memory_gb: 16, total_memory_gb: 32, gpus: [] };
const mlx = { engine: "mlx", os: "macos" };
const llama = { engine: "llamacpp", os: "windows" };
const config = { model_path: "/fixture", host: "127.0.0.1", port: 8080 };
assert.equal(estimateContext(model, hardware, mlx, false).tokens, 32768);
assert.equal(estimateContext({ ...model, context_length: 8192 }, hardware, mlx, false).tokens, 8192);
assert.equal(estimateContext(model, { ...hardware, free_memory_gb: 2 }, mlx, false).tokens, 0);
assert.equal(estimateContext(model, hardware, mlx, true).tokens, null, "resident weights must not be subtracted twice");
assert.equal(estimateContext({ ...model, kv_cache_bytes_per_token: null }, hardware, mlx, false).tokens, null);
assert.equal(estimateContext(model, { ...hardware, free_memory_gb: NaN }, mlx, false).tokens, null);
assert.equal(estimateContext(model, hardware, llama, false).tokens, null, "system RAM is not discrete VRAM");
const gpu = { memory_total_bytes: 24 * GiB, memory_used_bytes: 8 * GiB };
assert.equal(estimateContext(model, { ...hardware, gpu_integrated: false, gpus: [gpu] }, llama, false).tokens, 32768);
assert.equal(estimateContext(model, { ...hardware, gpu_integrated: false, gpus: [gpu, gpu] }, llama, false).tokens, null, "multi-GPU placement cannot be inferred from summed capacity");
assert.equal(estimateContext(model, { ...hardware, gpu_integrated: true, gpus: [gpu] }, { ...llama, os: "linux" }, false).tokens, null);
assert.equal(estimateContext(model, { ...hardware, gpu_integrated: null, gpus: [gpu] }, llama, false).tokens, 32768);
assert.match(serverContext({ ...config, ctx_size: 16384 }, { ctx_size: 8192 }, llama), /16,384/);
assert.match(serverContext(config, { ctx_size: 8192 }, llama), /8,192/);
assert.match(serverContext({ ...config, ctx_size: 16384, extra_args: "-c 4096" }, { ctx_size: 8192 }, llama), /override/);
assert.match(serverContext(config, { ctx_size: 8192, extra_args: "--ctx-size=4096" }, llama), /override/);
assert.match(serverContext(config, null, llama), /Waiting/);
assert.match(serverContext(config, { ctx_size: null }, llama), /startup/);
assert.match(serverContext({ ...config, ctx_size: 0 }, { ctx_size: null }, llama), /Model context requested/);
assert.match(serverContext({ ...config, ctx_size: 8192, extra_args: "--max-tokens 100" }, {}, mlx), /Grows with/);
assert.equal(estimateContext(model, { ...hardware, gpus: [{ ...gpu, memory_free_bytes: 14 * GiB }] }, llama, false).tokens, 16384, "Windows uses nvidia-smi memory.free");
assert.equal(estimateContext(model, { ...hardware, gpu_integrated: false, gpus: [{ ...gpu, memory_free_bytes: 14 * GiB }] }, { ...llama, os: "linux" }, false).tokens, 32768, "other platforms keep total minus used");
for (const free of [NaN, Infinity, -1]) {
  const unknown = { ...gpu, memory_used_bytes: null, memory_free_bytes: free };
  assert.equal(estimateContext(model, { ...hardware, gpus: [unknown] }, llama, false).tokens, null, "invalid free and unknown used cannot establish capacity");
  assert.equal(estimateContext(model, { ...hardware, gpus: [{ ...gpu, memory_free_bytes: free }] }, llama, false).tokens, 32768, "invalid free falls back to valid total minus used");
}
assert.equal(estimateContext(model, { ...hardware, gpus: [{ ...gpu, memory_used_bytes: null, memory_free_bytes: 14 * GiB }] }, llama, false).tokens, 16384, "reported free works even when used is unknown");
assert.equal(estimateContext(model, { ...hardware, gpus: [{ ...gpu, memory_used_bytes: null, memory_free_bytes: 0 }] }, llama, false).tokens, 0, "zero free is known exhaustion");
const large = { ...model, size_bytes: 40 * GiB };
const pair = { ...hardware, gpus: [
  { memory_total_bytes: 16 * GiB, memory_used_bytes: 15 * GiB },
  { memory_total_bytes: 16 * GiB, memory_used_bytes: 15 * GiB },
] };
assert.match(weightFitWarning(large, pair, llama), /40.0 GiB.*32.0 GiB.*2 devices/);
assert.match(weightFitWarning(large, pair, llama), /CPU offload is likely/);
assert.equal(weightFitWarning(model, pair, llama), null, "a smaller file does not establish whether the full deployment fits");
assert.equal(weightFitWarning(large, { ...pair, total_memory_gb: 1024 }, llama), weightFitWarning(large, pair, llama), "system RAM does not expand discrete VRAM");
assert.equal(weightFitWarning(large, { ...pair, gpus: pair.gpus.map(g => ({ ...g, memory_used_bytes: 0 })) }, llama), weightFitWarning(large, pair, llama), "resident weights never get subtracted twice");
assert.equal(weightFitWarning(large, { ...pair, gpu_integrated: true }, llama), null);
assert.equal(weightFitWarning(large, pair, mlx), null);
assert.equal(weightFitWarning(large, pair, { engine: "llamacpp", os: "linux" }), null, "unknown memory architecture is not treated as discrete");
assert.match(weightFitWarning(large, { ...pair, gpu_integrated: false }, { engine: "llamacpp", os: "linux" }), /32.0 GiB/);
for (const total of [null, undefined, NaN, -1, Infinity, 0]) {
  assert.equal(weightFitWarning(large, { ...pair, gpus: [pair.gpus[0], { memory_total_bytes: total }] }, llama), null, "partial inventory must not invent aggregate capacity");
}
assert.equal(weightFitWarning({ ...large, size_bytes: NaN }, pair, llama), null);
assert.equal(weightFitWarning(large, { ...pair, gpus: [] }, llama), null);
assert.equal(weightFitWarning(large, null, llama), null);
assert.equal(weightFitWarning(large, pair, null), null);
console.log("context capacity checks passed");
