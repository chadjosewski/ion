---
name: instrumenting-product-metrics
description: Defines product events, funnels, and activation metrics for Llama Manager across macOS, Linux, and Windows platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Instrumenting-product-metrics Skill

This skill defines product events, funnels, and activation metrics for Llama Manager. It identifies the key user actions across all three platform scripts (Zsh/Bash/Batch) that constitute meaningful product signals — from first setup through active inference use — and guides instrumentation decisions grounded in the existing logging and script architecture.

## Quick Start

1. Read the common library for the target platform (`mac/common.zsh`, `Linux-AMD/common.sh`, or `Windows-Nvidia/common.bat`) to understand existing `log_info`/`log_warn`/`log_error` call sites.
2. Identify which menu options and function calls map to activation events (see Key Concepts).
3. Add structured event entries to the existing timestamped log output using `log_info` with a consistent `[EVENT]` prefix so logs can be parsed post-hoc.
4. Verify logs land in `{platform}/logs/` with correct timestamps using `bash -n` (Linux) or `zsh -n` (macOS) for syntax validation.

## Key Concepts

**Activation event** — The first time a user successfully completes a critical action that delivers core value:
- Setup complete: `do_setup` returns 0 (llama.cpp compiled or MLX venv created)
- First model downloaded: `do_download` completes with a model written to `MODEL_DIR`
- First server started: inference engine process spawned and `/v1/models` responds
- First preset saved: a `.env` file written to `presets/`

**Funnel stages** — Ordered progression through the TUI menu:
1. Script launched (`llama-manager.*` main entry)
2. Setup completed (option 1)
3. Model downloaded (option 2)
4. Model run / server started (option 3)
5. Preset saved (option 5)
6. Traveller AI launched (option 12)

**Engagement events** — Repeated-use signals worth tracking:
- `start-referee.*` invoked non-interactively (automation signal)
- Preset loaded vs. manual model selection
- Doctor (option 7) run (health-check habit)
- Log viewed (option 9)

**Drop-off signals** — Log entries that indicate friction:
- `log_error` in setup before activation
- `log_warn` on missing GPU/driver detection
- Script exit before server start

## Common Patterns

**Add a structured event log line** inside any function in `common.sh` / `common.zsh`:
```bash
log_info "[EVENT] setup_complete platform=linux model_dir=$MODEL_DIR"
```

**Log funnel entry at menu dispatch** in `llama-manager.sh` / `.zsh`:
```bash
log_info "[EVENT] menu_action option=$choice"
```

**Track preset usage** in `run-model.*` when a preset is loaded:
```bash
log_info "[EVENT] preset_loaded name=$(basename "$preset_file" .env)"
```

**Parse events from logs** for aggregation:
```bash
grep '\[EVENT\]' Linux-AMD/logs/*.log | sort | uniq -c
```

**Non-interactive activation signal** — `start-referee.*` is the strongest automation indicator; log its invocation with flags:
```bash
log_info "[EVENT] referee_start context=$CONTEXT_SIZE port=$SERVER_PORT model=$(basename "$MODEL_PATH")"
```