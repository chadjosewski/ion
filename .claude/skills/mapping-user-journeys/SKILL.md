---
name: mapping-user-journeys
description: Maps in-app journeys and identifies friction points in code across Llama Manager's TUI menu flows, setup sequences, and inference pipelines.
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Mapping-user-journeys Skill

This skill traces the end-to-end paths a user takes through Llama Manager — from TUI menu entry to inference server startup — and surfaces friction points such as silent failures, missing dependency guards, unclear prompts, dead-end error paths, and missing `pause_prompt` calls that leave users without feedback.

## Quick Start

To map a journey, identify the starting script and target outcome, then trace the call chain through menu dispatch, feature scripts, and common library functions. Look for points where the user could get stuck, confused, or silently fail.

Example invocation:
```
/mapping-user-journeys trace the Linux setup journey from menu option 1 through server launch
```

## Key Concepts

**Journey entry points** — All journeys begin at the platform TUI menu (`llama-manager.sh`, `llama-manager.zsh`, `llama-manager.bat`). Each numbered option dispatches to a feature script.

**Friction points** — Places where user experience degrades:
- Silent failures (missing `log_error` or `pause_prompt` before `return 1`)
- Ambiguous prompts (no default shown, no validation feedback)
- Unguarded dependencies (calling a binary without checking it exists first)
- Missing state transitions (setup flag `.X-installed` not checked before proceeding)
- Orphaned processes (server already running, port collision not detected)

**Journey checkpoints** — Key decision nodes in every platform's flow:
1. Dependency check (doctor / setup guard)
2. Model availability (inventory CSV populated)
3. Preset loaded or defaults applied
4. Inference engine launched with correct args
5. Server health confirmed (port listening)

**Platform divergence** — Windows inlines logic due to batch env var propagation limits; macOS/Linux source `common.{zsh,sh}`. Friction analysis must account for this — a missing `pause_prompt` in a `.bat` inline block is harder to spot than in a sourced function.

## Common Patterns

**Trace a full journey:**
```
Read mac/llama-manager.zsh → find menu dispatch for option N
→ Read target feature script
→ Grep common.zsh for called functions
→ Note every error path without pause_prompt
```

**Find unguarded dependency calls:**
```bash
Grep pattern: "command -v|which|type " in setup/run scripts
Cross-reference with doctor script to find gaps
```

**Identify missing user feedback on failure:**
```bash
Grep pattern: "return 1" across platform scripts
Check each callsite for preceding log_error + pause_prompt
```

**Map preset load/save flow:**
```
Grep "source.*preset" and "PRESET_DIR" across platform
Trace: preset selected → env sourced → vars consumed by inference engine
Flag: missing file existence checks before source
```

**Audit menu option parity:**
```
Compare option counts: macOS/Linux = 13, Windows = 12
Check that equivalent functionality exists across platforms
Flag missing options or divergent behavior for same option number
```