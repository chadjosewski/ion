---
name: bash
description: Manages bash shell scripts for the Linux-AMD platform of Llama Manager
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Bash Skill

Handles creation, editing, and maintenance of Bash scripts in the `Linux-AMD/` platform directory. Scripts follow the project's conventions: `#!/usr/bin/env bash` shebang, snake_case functions with verb prefixes, SCREAMING_SNAKE_CASE constants, and `local` declarations for function variables. All scripts source `common.sh` for shared utilities (logging, UI, hardware detection).

## Quick Start

To work on a Linux-AMD script:
1. Read `Linux-AMD/common.sh` to understand available utility functions
2. Read the target script to understand existing patterns
3. Follow established conventions before editing

## Key Concepts

- **Sourcing:** Scripts source `common.sh` using `SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"` then `source "$SCRIPT_DIR/common.sh"`
- **Logging:** Use `log_info`, `log_warn`, `log_error` from common.sh — never raw `echo` for status output
- **Error handling:** Use `set -euo pipefail` or `|| true` for non-fatal failures; always `log_error` before `return 1`
- **Presets:** Env files in `Linux-AMD/presets/` are read by `load_env_file`, not sourced — keep them one plain `KEY=value` per line (no `export`, no quotes)
- **Guards:** Library files (`common.sh`) guard against direct execution with `[[ "${BASH_SOURCE[0]}" == "${0}" ]]`

## Common Patterns

**Function structure:**
```bash
do_something() {
    local arg="$1"
    if [[ -z "$arg" ]]; then
        log_error "do_something: missing argument"
        return 1
    fi
    log_info "Doing something with $arg"
}
```

**Syntax validation:**
```bash
bash -n Linux-AMD/script.sh
```

**Script chaining from menu (prevent menu exit on failure):**
```bash
bash "$SCRIPT_DIR/setup.sh" || true
```

**Hardware-aware GPU layer calculation** uses `common.sh` functions — call `detect_gpu`, `detect_system_ram`, `detect_unified_memory` and `detect_model_size`, then `apply_runtime_profile` (sets `TRY1_NGL`/`TRY1_CTX` through `TRY5_*`) rather than hardcoding values.