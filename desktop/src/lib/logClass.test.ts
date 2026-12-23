// A line the backend cut at its byte cap shows its head and then a marker.
// The line's class is that of its head, so a cut error still reads as an error.
import { expect, it } from "vitest";
import cut from "../../golden/log-line-cut.json";
import { classifyLine, type LogLevel } from "./logClass";

const heads: [string, "llamacpp" | "mlx", LogLevel][] = [
  ["E llama_model_load: error loading model: tensor data is not within the file bounds", "llamacpp", "error"],
  ["W load: special_eos_id is not in special_eog_ids - the tokenizer config may be incorrect", "llamacpp", "warn"],
  ["I srv  log_server_r: request: POST /v1/chat/completions 127.0.0.1 500", "llamacpp", "error"],
  ["srv  log_server_r: request: GET /v1/models 127.0.0.1 200", "llamacpp", "access"],
  ["main: model loaded", "llamacpp", "ok"],
  ["load_tensors: warn", "llamacpp", "warn"],
  ["llama_model_loader: - kv  12: tokenizer.ggml.tokens arr[str,151936] = [\"!\", \"\\\"\", \"#\"", "llamacpp", "info"],
  ["warning: failed to mlock 4096-byte buffer", "llamacpp", "warn"],
  ["2026-12-22 10:00:00,123 - ERROR - generation failed", "mlx", "error"],
  ["2026-12-22 10:00:00,123 - WARNING - the prompt is longer than", "mlx", "warn"],
  ["2026-12-22 10:00:00,123 - INFO - Starting httpd at 127.0.0.1 on port 8080", "mlx", "info"],
  ["Traceback (most recent call last):", "mlx", "error"],
  ["ValueError: Model type qwen3_next not supported", "mlx", "error"],
  ["/usr/lib/python3/site-packages/transformers/x.py:12: UserWarning: a long note", "mlx", "warn"],
  ['127.0.0.1 - - [22/Dec/2026 10:00:00] "POST /v1/chat/completions HTTP/1.1" 500 -', "mlx", "error"],
  // The head ends at the status code: the rule wants a space after it, and the marker brings none.
  ['127.0.0.1 - - [22/Dec/2026 10:00:00] "POST /v1/chat/completions HTTP/1.1" 500', "mlx", "info"],
  ['127.0.0.1 - - [22/Dec/2026 10:00:00] "GET /v1/models HTTP/1.1" 200', "mlx", "access"],
  ["[ion] server ready", "llamacpp", "ok"],
  ["xxxxxxxxxxxxxxxx", "llamacpp", "info"],
];

it.each(heads)("a cut line keeps the class of its head: %s", (head, engine, level) => {
  expect(classifyLine(head, engine)).toBe(level);
  expect(classifyLine(head + cut.marker, engine)).toBe(level);
});
