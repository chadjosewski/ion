---
name: adding-structured-signals
description: Adds structured data signals (exit codes, log fields, CSV metadata, env flags) to Llama Manager scripts for rich, machine-readable results across macOS, Linux, and Windows platforms.
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Adding-structured-signals Skill

This skill adds structured data to Llama Manager shell scripts so that operations emit machine-readable signals alongside human-readable output. It covers exit codes, timestamped log fields, CSV inventory metadata, preset env values, and completion flag files — enabling downstream tools (systemd, LaunchAgent, Traveller AI, CI) to consume rich results without screen-scraping.

## Quick Start

1. Identify the script and function where a signal is missing (`Grep` for `log_info`/`log_error` patterns).
2. Determine the signal type: exit code, log field, CSV row, env var, or flag file.
3. Add the signal at the correct scope — function `return`, script `exit`, or file write — without breaking the existing TUI flow.
4. Validate with `bash -n` (Linux) or `zsh -n` (macOS) and confirm the signal appears in `logs/` or the relevant output file.

## Key Concepts

- **Exit codes** — `return 0`/`return 1` in functions; `exit 0`/`exit 1` at script level. Menu scripts use `|| true` on subscript calls to prevent menu exit on non-fatal failures.
- **Structured log lines** — `log_info`, `log_warn`, `log_error` from `common.sh`/`common.zsh` write timestamped entries to `logs/{function}_YYYYmmdd_HHMMSS.log`. Add key=value pairs inside the message for parseable fields (e.g., `log_info "gpu_layers=$GPU_LAYERS context=$CONTEXT_SIZE"`).
- **CSV inventory rows** — `model-inventory.csv` uses headers `name,path,size_gb,quantization,type`. Append rows with tab-safe quoting; never break the header.
- **Preset env signals** — Completion state stored as `export LAST_MODEL_PATH=...` in `.env` files under `presets/`. Sourced directly by scripts — no JSON parsing needed.
- **Flag files** — Presence of `.{name}-installed` or `.{name}-applied` signals idempotent setup completion. Create with `touch`; remove with `rm -f` on reset.
- **Windows limitation** — `common.bat` cannot propagate env vars back to callers via `call`. Signals on Windows must be written to files or read from `%ERRORLEVEL%` after subprocess exit.

## Common Patterns

**Emit a structured log field on inference launch:**
```bash
log_info "server_start model=$MODEL_PATH port=$SERVER_PORT gpu_layers=$GPU_LAYERS context=$CONTEXT_SIZE"
```

**Write a completion flag after setup:**
```bash
touch "$SCRIPT_DIR/.llama-cpp-built"
log_info "build complete — flag written"
```

**Append a model entry to CSV inventory:**
```bash
echo "${model_name},${model_path},${size_gb},${quant},gguf" >> "$SCRIPT_DIR/model-inventory.csv"
```

**Return a structured exit code from a function:**
```bash
run_server() {
    if [[ ! -f "$MODEL_PATH" ]]; then
        log_error "run_server: model not found model_path=$MODEL_PATH"
        return 1
    fi
    # launch...
    return 0
}
```

**Read a signal flag in a menu guard:**
```bash
if [[ ! -f "$SCRIPT_DIR/.llama-cpp-built" ]]; then
    log_warn "llama.cpp not built — run setup first"
    pause_prompt
    return 1
fi
```

**Windows: capture exit signal via ERRORLEVEL:**
```batch
llama-server.exe %LLAMA_ARGS%
if %ERRORLEVEL% NEQ 0 (
    echo [ERROR] server exited with code %ERRORLEVEL% >> "%LOG_FILE%"
)
```