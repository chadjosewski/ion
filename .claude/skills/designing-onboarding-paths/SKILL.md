---
name: designing-onboarding-paths
description: Designs onboarding paths, checklists, and first-run UI for Llama Manager across macOS, Linux, and Windows platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Designing-onboarding-paths Skill

This skill guides the design and implementation of first-run experiences, onboarding checklists, and setup flows within Llama Manager's TUI shell scripts. It covers detecting whether a platform has been initialized, surfacing actionable next steps to new users, and building idempotent setup guards across Bash (Linux-AMD), Zsh (mac), and Batch (Windows-Nvidia) scripts.

## Quick Start

1. Read the platform's `common.{sh,zsh,bat}` to understand existing detection helpers (`check_dependencies`, `detect_chip`, flag files like `.mlx-installed`)
2. Read `llama-manager.{sh,zsh,bat}` to understand how the main menu dispatches to setup/download/run scripts
3. Identify what "first run" means per platform: missing flag files, absent venv, unbuilt llama.cpp binary, or empty model inventory
4. Add or extend a `do_first_run_check` function in `common.{sh,zsh}` that runs before the menu loop and prints a guided checklist
5. On Windows, inline the equivalent logic directly in `llama-manager.bat` (avoid `call common.bat` for env propagation reasons)

## Key Concepts

**Flag-file gates** — Presence of `.{name}-installed` or `.{name}-applied` files in the platform directory signals a completed step. First-run checks test for their absence.

**Idempotent setup** — Every setup script is safe to re-run. Onboarding paths should invoke existing setup scripts rather than duplicating logic.

**Platform-specific detection** — Hardware and dependency checks differ per platform:
- macOS: `sysctl hw.memsize`, venv at `~/traveller-referee-env`, `mlx_lm` importable
- Linux: `/proc/meminfo`, `vulkaninfo`, llama.cpp binary at `Linux-AMD/llama.cpp/build/bin/llama-server`
- Windows: `wmic`, `cl.exe` presence, `%LLAMA_BUILD%\bin\llama-server.exe`

**Doctor integration** — Menu option 7 (`doctor`) already validates dependencies. Onboarding checklists should mirror and extend this output for new users.

**Logging** — Use `log_info`/`log_warn`/`log_error` from `common.{sh,zsh}` so onboarding messages appear in timestamped logs under `{platform}/logs/`.

## Common Patterns

**Detect first run and show checklist (Bash/Zsh):**
```bash
show_onboarding_checklist() {
    local steps_remaining=0

    echo ""
    c_bold; echo "  Getting Started Checklist"; c_reset
    echo ""

    # Step 1: Setup
    if [[ ! -f "$SCRIPT_DIR/.llama-installed" ]]; then
        c_yellow; echo "  [ ] Step 1: Run Setup (option 1) to install dependencies"; c_reset
        steps_remaining=$((steps_remaining + 1))
    else
        c_green; echo "  [x] Step 1: Setup complete"; c_reset
    fi

    # Step 2: Download a model
    if [[ ! -f "$SCRIPT_DIR/model-inventory.csv" ]] || [[ $(wc -l < "$SCRIPT_DIR/model-inventory.csv") -lt 2 ]]; then
        c_yellow; echo "  [ ] Step 2: Download a model (option 2)"; c_reset
        steps_remaining=$((steps_remaining + 1))
    else
        c_green; echo "  [x] Step 2: Model available"; c_reset
    fi

    # Step 3: Run a model
    if [[ $steps_remaining -eq 0 ]]; then
        c_cyan; echo "  Ready: Select option 3 to launch the inference server"; c_reset
    fi
    echo ""
}
```

**Inline first-run banner in main menu loop:**
```bash
# In llama-manager.sh / llama-manager.zsh, before the menu loop:
if [[ ! -f "$SCRIPT_DIR/.llama-installed" ]]; then
    show_onboarding_checklist
fi
```

**Preserve idempotency — write flag file at end of setup:**
```bash
# At end of do_setup() in setup.sh / setup.zsh:
touch "$SCRIPT_DIR/.llama-installed"
log_info "Setup complete. Flag written."
```

**Windows inline equivalent (no common.bat sourcing):**
```batch
:: In llama-manager.bat, before :menu_loop
IF NOT EXIST "%~dp0.llama-installed" (
    ECHO.
    ECHO   Getting Started Checklist
    ECHO   [ ] Step 1: Run Setup (option 1)
    ECHO   [ ] Step 2: Download a model (option 2)
    ECHO   [ ] Step 3: Run a model (option 3)
    ECHO.
)
```