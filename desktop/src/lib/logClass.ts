import type { PlatformInfo } from "../api/tauri";

export type LogLevel = "info" | "ok" | "access" | "warn" | "error";

// llama.cpp's level marker (common/log.cpp): an optional "M.ss.ms.us" timestamp,
// then I, W, E or D and a space. Printed by default since 2026-05-14; older
// builds print it only with --log-prefix, which Herd passes when --help lists it
// and the Recommended flags toggle is on (without it, the content rules below decide).
// Read on llama.cpp lines only: an MLX line may start with "I " too.
const LLAMA_LEVEL = /^(?:\d+\.\d{2}\.\d{3}\.\d{3} )?([IWED]) /;

// A request llama-server answered with 4xx/5xx. Builds until 2026-06-12 log each
// request (by default only before 2026-05-14, e.g. Fedora 43/44's b5904/b6153):
// "srv  log_server_r: request: POST /v1/chat/completions 127.0.0.1 500", later
// "done request: ...", at the I level when the line has a prefix. /health answers 503
// while the model loads, which is expected. Current builds log no requests; a failed
// one shows as a W "got exception" line.
const FAILED_REQUEST = /request: (?:GET|POST|PUT|DELETE|PATCH|OPTIONS) (?!\/health\b)\S+ \S+ [45]\d{2}\b/;

// mlx_lm.server logs "%(asctime)s - %(levelname)s - %(message)s".
const PYTHON_LEVEL =
  /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2},\d{3} - (DEBUG|INFO|WARNING|ERROR|CRITICAL) - /;

// The line that ends a Python traceback: "ValueError: ...", "KeyError: 'x'",
// "huggingface_hub.errors.RepositoryNotFoundError: ...".
const PYTHON_EXCEPTION = /^(?:[A-Za-z_]\w*\.)*(?:[A-Z]\w*)?(?:Error|Exception)(?::|$)/;

// Milestones: the model is loaded and the server is ready to serve. llama-server
// prints "listening on http://..." after the model loads (older builds: "server is
// listening on http://..."); the pre-load "HTTP server is listening, ..." is no milestone.
const MILESTONE = /model loaded|listening on (?:https?|unix):\/\/|\[herd\] server ready/;

// Classify an mlx_lm.server or llama-server log line by content.
// Both write most output to stderr, so we cannot trust the stream alone.
export function classifyLine(message: string, engine: PlatformInfo["engine"] | undefined): LogLevel {
  // A level the line states outright wins over the words in it, except that
  // llama-server logs a failed request at the I level.
  const llama = engine === "llamacpp" ? LLAMA_LEVEL.exec(message)?.[1] : undefined;
  const python = PYTHON_LEVEL.exec(message)?.[1];
  if (llama === "E" || python === "ERROR" || python === "CRITICAL") return "error";
  if (llama === "W" || python === "WARNING") return "warn";
  if (FAILED_REQUEST.test(message)) return "error";

  // Lines without a level: judge by what they say.
  if (!llama && !python) {
    // Raw fprintf warnings: "warning: failed to mlock ...", "warn: failed to set thread priority".
    if (/^\s*warn(?:ing)?\s*:/i.test(message)) return "warn";

    // Errors: tracebacks and the exception that ends them, CRITICAL/FATAL, HTTP 4xx/5xx.
    if (/Traceback|CRITICAL|FATAL/.test(message)) return "error";
    if (PYTHON_EXCEPTION.test(message)) return "error";
    if (/ "(?:GET|POST|PUT|DELETE|PATCH) [^"]+" [45]\d{2} /.test(message)) return "error";
    // ERROR/Error words, and unmarked llama.cpp errors: "error loading model", "failed to load model".
    if (/\b(error|failed)\b/i.test(message) && !/UserWarning/.test(message)) return "error";

    // Warnings: Python UserWarning, Warning, warnings.warn, or llama.cpp "warn"/"warning".
    if (/UserWarning|Warning:|warnings\.warn/.test(message)) return "warn";
    if (/\bwarn(ing)?\b/i.test(message)) return "warn";
  }

  if (MILESTONE.test(message)) return "ok";

  // HTTP access lines: llama-server's log_server_r (builds before 2026-06-12, as above;
  // Fedora 45's b9840 and later log none), mlx_lm.server's "GET /path HTTP/1.1" 200.
  if (/log_server_r: request:|request: (?:GET|POST|PUT|DELETE|PATCH|OPTIONS) /.test(message)) return "access";
  if (/ "(?:GET|POST|PUT|DELETE|PATCH) [^"]+" [23]\d{2}\b/.test(message)) return "access";

  // Everything else is info — " - INFO - ", load progress, our own [herd] prefixes, etc.
  return "info";
}

export const LEVEL_STYLES: Record<LogLevel, { label: string; color: string }> = {
  info: { label: "INFO", color: "text-cyan-400" },
  ok: { label: "OK  ", color: "text-sky-400" },
  access: { label: "HTTP", color: "text-zinc-500" },
  warn: { label: "WARN", color: "text-orange-400" },
  error: { label: "ERR ", color: "text-rose-400" },
};
