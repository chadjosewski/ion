---
name: orchestrating-feature-adoption
description: Plans feature discovery, nudges, and adoption flows for Llama Manager across macOS, Linux, and Windows platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Orchestrating-feature-adoption Skill

This skill guides planning and implementing feature discovery, in-TUI nudges, and adoption flows within Llama Manager's cross-platform shell scripts. It covers surfacing underused menu options (presets, doctor, LaunchAgent/systemd), prompting first-time users toward key setup steps, and tracking adoption state via flag files — all within the constraints of Bash, Zsh, and Batch scripting.

## Quick Start

1. Identify the feature to promote (e.g., presets, doctor, Traveller AI integration).
2. Determine which platform(s) are in scope (`mac/`, `Linux-AMD/`, `Windows-Nvidia/`).
3. Add a nudge or discovery prompt in the relevant TUI menu script (`llama-manager.{zsh,sh,bat}`) or common library.
4. Gate the nudge on a flag file (e.g., `.presets-nudged`) so it fires once, not every run.
5. Verify syntax: `zsh -n mac/llama-manager.zsh` or `bash -n Linux-AMD/llama-manager.sh`.

## Key Concepts

**Flag files for adoption state** — Presence of a dotfile (e.g., `.setup-complete`, `.presets-nudged`) signals a step has been completed or a nudge has been shown. Use `[[ -f "$SCRIPT_DIR/.flag-name" ]]` to check; `touch "$SCRIPT_DIR/.flag-name"` to set.

**Menu banner hooks** — The `banner` function in `common.{zsh,sh}` runs on every TUI launch. Insert adoption hints here for high-visibility nudges without blocking the menu.

**First-run detection** — Check for the absence of flag files set by `setup.{zsh,sh,bat}` (e.g., `.mlx-installed`, `.vulkan-applied`) to detect first-run state and prompt users toward option 1 (Setup).

**Platform scope** — Nudges must be implemented separately per platform. Zsh and Bash scripts can share logic patterns but not code. Windows Batch scripts inline all logic due to env var propagation limits.

**Non-blocking nudges** — Use `log_info` or a brief `echo` before the menu prompt rather than `pause_prompt`, so power users aren't gated.

## Common Patterns

**One-time nudge after setup completes:**
```bash
# In setup.zsh / setup.sh, after successful install:
touch "$SCRIPT_DIR/.setup-complete"

# In llama-manager.zsh, in the banner or before menu loop:
if [[ -f "$SCRIPT_DIR/.setup-complete" && ! -f "$SCRIPT_DIR/.preset-nudged" ]]; then
    log_info "Tip: Save your model config as a preset (option 5) for fast reuse."
    touch "$SCRIPT_DIR/.preset-nudged"
fi
```

**Doctor adoption nudge (prompt if never run):**
```bash
if [[ ! -f "$SCRIPT_DIR/.doctor-run" ]]; then
    log_warn "Doctor check not yet run. Select option 7 to verify your environment."
fi
# Set flag inside doctor.zsh / doctor.sh on successful completion:
touch "$SCRIPT_DIR/.doctor-run"
```

**Traveller AI discovery (check for node_modules absence):**
```bash
traveller_dir="$(find_traveller_dir)"  # existing helper in common.zsh
if [[ -n "$traveller_dir" && ! -d "$traveller_dir/node_modules" ]]; then
    log_info "Traveller AI found but not installed. Select option 12 to set it up."
fi
```

**Windows Batch equivalent (inline, no common.bat sourcing):**
```batch
IF NOT EXIST "%~dp0.preset-nudged" (
    IF EXIST "%~dp0.setup-complete" (
        echo [INFO] Tip: Save your config as a preset ^(option 5^) for fast reuse.
        type NUL > "%~dp0.preset-nudged"
    )
)
```

**Adoption flow sequencing** — Guide users through the canonical first-run path by checking flags in order: setup → doctor → download → run → preset. Surface only the next unfinished step to avoid overwhelming new users.