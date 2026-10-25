---
name: shell_tui_conventions
description: Code style, function structure, and naming conventions for the legacy bash/zsh/batch shell TUIs in mac/, Linux-AMD/, and Windows-Nvidia/
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Shell TUI Conventions Skill

Extracted from the historic `CLAUDE.md` Development Guidelines section. Load this skill when editing any file in `mac/`, `Linux-AMD/`, or `Windows-Nvidia/`. For Herd (`desktop/`) development, these conventions do NOT apply — use the Rust/React patterns from the Herd memory files instead.

## Code Style

### Bash/Zsh (.sh / .zsh files)
- **Shebang:** `#!/usr/bin/env bash` (Linux) or `#!/bin/zsh` (macOS)
- **File naming:** kebab-case (`setup.sh`, `download-model.sh`)
- **Function naming:** snake_case with descriptive verb prefix
  - `do_setup()`, `do_download()`, `do_run()` (main menu actions)
  - `check_python()`, `detect_chip()` (validation/detection)
  - `log_info()`, `ensure_dir()` (utility functions)
- **Variable naming:**
  - Constants: `SCREAMING_SNAKE_CASE` (script globals, overridable from the environment; most are not exported)
  - Local vars: `snake_case` (lowercase, descriptive)
  - Function locals: Declare with `local` keyword
- **Special names:**
  - Color functions: `c_green()`, `c_yellow()`, `c_red()`, `c_cyan()`, `c_bold()`, `c_reset()`
  - Logging: `log_info()`, `log_warn()`, `log_error()`
  - Menu prompts: Use `read -r "var?prompt: "` (zsh) or `read -p "prompt: " var` (bash)
- **Error handling:** Scripts use `|| true` to prevent menu exit on non-critical failures

### Batch (.bat files)
- **File naming:** kebab-case with .bat extension (`setup.bat`, `start-referee.bat`)
- **Variable naming:** `%VAR_NAME%` follows SCREAMING_SNAKE_CASE convention
- **Label naming:** `:label_name_here` in lowercase with underscores
- **String prefixes:** Use `setlocal enabledelayedexpansion` when variables change mid-block
- **Comments:** `REM comment` or `:: comment` at start of line
- **Note:** `call :label` inside one file works (its `set`s persist; `common.bat` relies on this), but `call common.bat :label` from another script never reaches the label — `common.bat` opens with `goto :eof`. Inline logic instead.

## Import/Sourcing Order (Bash/Zsh)

```bash
#!/usr/bin/env bash
# 1. Strict mode (the guard against direct execution lives in common.sh)
set -euo pipefail

# 2. Set script directory and source common library
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$SCRIPT_DIR/common.sh"

# 3. Call functions from common.sh
ensure_dir "$LOG_DIR"
log_info "Starting setup"
```

Zsh variant uses `setopt ERR_EXIT PIPE_FAIL` and `SCRIPT_DIR="${0:A:h}"` instead; `common.zsh` guards with `[[ "${ZSH_EVAL_CONTEXT}" != *:file* ]]` (`common.sh` with `[[ "${BASH_SOURCE[0]}" == "${0}" ]]`).

## Function Structure

Prefer early returns and clear error handling:
```bash
my_function() {
    local arg="$1"

    # Input validation
    if [[ -z "$arg" ]]; then
        log_error "my_function: missing argument"
        return 1
    fi

    # Main logic
    if some_check; then
        log_info "Success"
        return 0
    fi

    log_error "Failed"
    return 1
}
```

## Configuration and State Files

- **Presets:** `presets/{name}.env` — next to the scripts on Linux and Windows, under the working directory on macOS — plain `KEY=value` lines read by `load_env_file`, which exports each one (never sourced; no `export`, no quotes). Linux's `validate_loaded_preset` requires an existing `MODEL_FILE` and `RUN_MODE=server` or `cli`
  ```bash
  MODEL_FILE=/home/user/models/model.gguf
  RUN_MODE=server
  TRY1_CTX=16384
  TRY1_NGL=999
  ```
- **Flags:** `.{name}-installed`, `.{name}-created`, with a `-vN` suffix when the step changes (`.deps-installed-v3`) — presence indicates completion (for idempotent setup); kernel parameters are read from their effective value, not flagged
- **Inventory:** `model-inventory.csv` — comma-separated export (never read back), headers: `Index,SizeGB,Modified,Path` (Linux), `Index,Type,SizeGB,Path` (macOS), `"Index","Mark","SizeGB","Modified","Path","Bytes"` (Windows `common.bat`, in a label `call common.bat` never reaches, so Windows writes none)
- **Logs:** `logs/{label}_YYYYmmdd_HHMMSS.log` (one per `start_log <label>` call) — appended to, timestamped

## Error Handling

- **Bash:** Use `set -euo pipefail` or `set -e` with explicit `|| true` for non-fatal failures
- **Exit codes:** 0 = success, 1 = general error, use `return 1` in functions, `exit 1` in main
- **Logging:** Always `log_error` before returning failure
- **User feedback:** Pause with `pause_prompt` before exiting on error so user sees message
- **Script chaining:** Use `|| true` when calling scripts from menu to prevent menu exit. **This is critical** — without it, a sub-script failure (e.g. `run-model.sh` exiting 1 on an invalid selection) triggers ERR_EXIT in the parent menu and exits the whole TUI.
- **Functions that legitimately have no-op / nothing-found paths should `return 0` explicitly** so they don't trip ERR_EXIT in their callers. See `load_last_selection()` in `mac/common.zsh` and `Linux-AMD/common.sh` for the pattern.

## Naming Conventions Summary

| What | Convention | Example | Location |
|------|-----------|---------|----------|
| Shell scripts | kebab-case | `setup.sh`, `run-model.zsh` | File names |
| Functions | snake_case + prefix | `do_setup()`, `check_python()`, `log_info()` | Code |
| Constants | SCREAMING_SNAKE | `MODEL_DIR`, `SERVER_PORT`, `BUILD_DIR` | Globals (env-overridable) |
| Local variables | snake_case | `model_path`, `gpu_layers`, `is_running` | Code |
| Boolean variables | is/has/should prefix | `is_valid`, `has_deps`, `should_skip` | Code |
| Data files | kebab-case.ext | `model-inventory.csv`, `last-selection.env` | File names |
| Directories | kebab-case or lowercase | `Linux-AMD/`, `presets/`, `logs/` | Directory names |

## Known ERR_EXIT Gotchas

- `source common.zsh` in zsh scripts — guard the common file with `if [[ "${ZSH_EVAL_CONTEXT}" != *:file* ]]; then exit 1; fi` (NOT `*:file:*` which only matches when there's content after `:file:` — breaks top-level sourcing).
- `load_last_selection` must `return 0` at the end even when the file doesn't exist.
- Menu dispatchers: every `zsh sub-script.zsh` / `bash sub-script.sh` call in `llama-manager.{sh,zsh}` needs `|| true` appended.
- PATH in spawned subprocesses may lack `/usr/bin` and `/opt/homebrew/bin` — `common.zsh` Section A explicitly exports a known-good PATH to work around this.
