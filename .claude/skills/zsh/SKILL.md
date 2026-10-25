---
name: zsh
description: Manages zsh shell scripts for the macOS platform of Llama Manager, including common.zsh, llama-manager.zsh, and all mac/ subscripts
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Zsh Skill

Handles authoring, editing, and validating zsh scripts under `mac/` for the macOS Apple Silicon platform of Llama Manager. All scripts target `#!/bin/zsh`, use MLX (`mlx_lm.server`) as the inference backend, and source `mac/common.zsh` for shared utilities.

## Quick Start

1. Read the relevant script(s) before editing.
2. Validate syntax with `zsh -n <script>.zsh` after changes.
3. Ensure all functions are declared before use; source order matters in zsh.
4. Test from inside `mac/`: `./llama-manager.zsh` interactively or `./start-referee.zsh` non-interactively (run from the repo root, they keep `logs/`, `presets/` and their state files there).

## Key Concepts

- **Shebang:** Always `#!/bin/zsh` (not bash) for mac/ scripts.
- **Sourcing:** Feature scripts source `common.zsh` using `source "$SCRIPT_DIR/common.zsh"` after computing `SCRIPT_DIR`.
- **Read syntax:** Use `read -r "var?prompt: "` (zsh style), not `read -p`.
- **Function naming:** snake_case with verb prefix — `do_setup`, `check_venv`, `log_info`, `ensure_dir`.
- **Variable scope:** Declare function-local vars with `local`. Constants use `SCREAMING_SNAKE_CASE`.
- **Error handling:** Use `|| true` for non-fatal calls from menu dispatch to prevent menu exit.
- **Presets:** Env files read by `load_env_file`, not sourced; format is plain `KEY=value` (no `export`, no quotes).
- **Logs:** Written to `logs/` under the working directory (`LOG_DIR=logs`; `mac/logs/` only when run from `mac/`, as no script runs `cd`) with timestamp suffix: `logs/{label}_YYYYmmdd_HHMMSS.log`, one per `start_log <label>` call.

## Common Patterns

**Script header with sourcing:**
```zsh
#!/bin/zsh
SCRIPT_DIR="${0:A:h}"
source "$SCRIPT_DIR/common.zsh"
```

**Function with early return:**
```zsh
do_something() {
    local arg="$1"
    if [[ -z "$arg" ]]; then
        log_error "do_something: missing argument"
        return 1
    fi
    log_info "Processing: $arg"
}
```

**Menu dispatch (non-fatal):**
```zsh
3) zsh "$SCRIPT_DIR/run-model.zsh" || true ;;
```

**Syntax check:**
```bash
zsh -n mac/common.zsh
zsh -n mac/llama-manager.zsh
```