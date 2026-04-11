---
name: mapping-conversion-events
description: Defines funnel events, tracking, and success signals for Llama Manager's setup, model download, and inference launch flows across macOS, Linux, and Windows platforms.
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Mapping-conversion-events Skill

This skill maps the key conversion events across Llama Manager's user funnel — from first run through successful inference — identifying where users succeed, stall, or drop off in the setup, download, and server launch flows on each platform.

## Quick Start

1. Identify the target platform (mac/, Linux-AMD/, Windows-Nvidia/)
2. Trace the menu flow from `llama-manager.*` through feature subscripts
3. Locate `log_info` / `log_warn` / `log_error` calls that mark stage transitions
4. Map each stage to a funnel event and define its success signal
5. Note blocking conditions (missing deps, build failures, no models found) as drop-off points

## Key Concepts

**Funnel stages** — The core conversion path is:
1. First launch (TUI renders) → 2. Setup complete (deps installed, engine built) → 3. Model downloaded (inventory populated) → 4. Server started (API responds on port 8080) → 5. Client connected (Traveller AI reaches `/v1/chat/completions`)

**Success signals** — Each stage has a concrete, observable outcome:
- Setup: presence of `.mlx-installed` / `.llama-built` flag files or exit code 0 from setup script
- Download: new entry written to `model-inventory.csv`
- Server start: HTTP 200 from `GET http://localhost:8080/v1/models`
- Client connection: successful `POST /v1/chat/completions` response with token output

**Drop-off signals** — `log_error` calls followed by `pause_prompt` in common.sh/zsh indicate a hard stop; `|| true` guards indicate a soft failure the user may not notice.

**Log evidence** — Timestamped entries in `{platform}/logs/` are the authoritative event record; each function that calls `log_info` at entry and exit produces a traceable breadcrumb.

## Common Patterns

**Locating stage-entry log calls:**
```bash
grep -n "log_info\|log_warn\|log_error" Linux-AMD/setup.sh | head -40
grep -n "log_info\|log_warn\|log_error" mac/setup.zsh | head -40
```

**Finding hard drop-off points (error + pause):**
```bash
grep -n -A2 "log_error" Linux-AMD/common.sh | grep -B1 "pause_prompt"
```

**Identifying silent failures (soft drop-offs):**
```bash
grep -n "|| true" Linux-AMD/run-model.sh mac/run-model.zsh
```

**Checking inventory write as download conversion signal:**
```bash
grep -n "model-inventory.csv" Linux-AMD/download-model.sh mac/download-model.zsh
```

**Verifying server-ready signal in run scripts:**
```bash
grep -n "v1/models\|8080\|SERVER_PORT" Linux-AMD/run-model.sh mac/run-model.zsh
```

**Mapping preset save as repeat-use conversion:**
```bash
grep -rn "PRESET_DIR\|\.env" Linux-AMD/common.sh mac/common.zsh --include="*.sh" --include="*.zsh"
```