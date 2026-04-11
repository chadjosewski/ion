---
name: inspecting-search-coverage
description: Audits technical and on-page search coverage across Llama Manager's shell scripts, menus, and documentation to identify gaps in discoverability, missing error messages, and incomplete help text.
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Inspecting-search-coverage Skill

This skill audits how well Llama Manager surfaces information to users — covering in-script help text, menu option descriptions, error messages, log output, and cross-platform consistency of searchable terms. It checks that every feature, flag, and error path is discoverable by a user reading output, grepping the codebase, or scanning the TUI menu.

## Quick Start

1. Identify the scope: single platform (`mac/`, `Linux-AMD/`, `Windows-Nvidia/`) or all three
2. Grep for help/usage blocks and verify flags match `start-referee.*` implementations
3. Check menu option labels in `llama-manager.*` match their dispatched subscript behavior
4. Audit `log_info`/`log_warn`/`log_error` call density in each feature script
5. Confirm `doctor.*` output covers every dependency the setup scripts install
6. Check `README.md` and platform READMEs reference all menu options and flags

## Key Concepts

**Help text coverage** — Each `start-referee.*` script accepts CLI flags (`-m`, `-c`, `-p`, `--host`, `--nano`, `-h`). The `-h` output must enumerate every accepted flag with a description.

**Menu label fidelity** — Menu options in `llama-manager.*` dispatch to subscripts. The displayed label must match what the subscript actually does (e.g., option 7 = doctor, option 9 = logs).

**Log density** — Feature scripts (`setup.*`, `download-model.*`, `run-model.*`) should emit `log_info` at each major step so users can trace failures via `logs/` without re-running interactively.

**Doctor completeness** — `doctor.*` scripts are the canonical dependency check. Every tool installed by `setup.*` (cmake, ninja, vulkan-tools, mlx-lm, pip, etc.) should be verified by doctor.

**Cross-platform parity** — macOS and Linux expose 13 menu options; Windows exposes 12. Flags accepted by `start-referee.*` differ per platform. Coverage gaps appear when one platform documents a flag the others silently ignore.

**Preset discoverability** — Preset `.env` files in `presets/` are sourced directly. Variable names (`MODEL_PATH`, `CONTEXT_SIZE`, `GPU_LAYERS`) must match what the run scripts actually read.

## Common Patterns

**Find all flag definitions across start-referee scripts:**
```bash
grep -n "\-\-\|getopts\|\-[a-z] " mac/start-referee.zsh Linux-AMD/start-referee.sh Windows-Nvidia/start-referee.bat
```

**Check help text completeness:**
```bash
grep -A 40 "\-h\|--help\|show_help\|usage" mac/start-referee.zsh
```

**Audit log call density in a feature script:**
```bash
grep -c "log_info\|log_warn\|log_error" Linux-AMD/setup.sh
```

**Verify doctor checks match setup installs:**
```bash
grep "install\|dnf\|pip install\|cmake" Linux-AMD/setup.sh
grep "command -v\|which\|vulkaninfo\|check" Linux-AMD/doctor.sh 2>/dev/null || grep "doctor\|check_dep" Linux-AMD/common.sh
```

**Find menu labels and their dispatch targets:**
```bash
grep -n "^\s*[0-9]\+)" mac/llama-manager.zsh
```

**Check preset variable names are consistent:**
```bash
grep -h "^export\|^MODEL_PATH\|^CONTEXT_SIZE\|^GPU_LAYERS" Linux-AMD/presets/*.env mac/presets/*.env 2>/dev/null | sort -u
```

**Identify undocumented error paths (errors without log_error):**
```bash
grep -n "exit 1\|return 1" Linux-AMD/run-model.sh | grep -v "log_error"
```