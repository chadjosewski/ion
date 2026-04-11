---
name: mlx
description: Integrates MLX inference engine for Apple Silicon in the Llama Manager mac/ platform scripts
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Mlx Skill

This skill assists with developing, debugging, and extending the MLX inference integration in `mac/` — the Apple Silicon platform of Llama Manager. It covers the `mlx_lm.server` subprocess lifecycle, venv management, model configuration, and the OpenAI-compatible API surface exposed on `localhost:8080`.

## Quick Start

- Main entry: `mac/llama-manager.zsh` (TUI menu, options 1–13)
- Shared library: `mac/common.zsh` (sourced by all mac scripts)
- Setup: `mac/setup.zsh` — creates `~/traveller-referee-env`, installs `mlx-lm` via pip
- Run server: `mac/run-model.zsh` or `mac/start-referee.zsh`
- Logs: `mac/logs/` — timestamped plain-text files

## Key Concepts

**MLX vs llama.cpp:** macOS uses `mlx_lm.server` (Metal GPU, no build step, automatic unified memory offload) instead of `llama.cpp`. No GPU layer count tuning is needed — MLX handles it automatically via Apple's unified memory architecture.

**Virtual environment:** All Python dependencies (including `mlx-lm`) live in `~/traveller-referee-env`. Scripts activate this venv before launching the server. If `mlx_lm.server` is not found, setup (option 1) must be run first.

**Model format:** macOS uses native MLX 4-bit models (not GGUF). Models are downloaded from Hugging Face via `huggingface_hub` and stored in `~/models` by default (`MODEL_DIR`).

**Presets:** Saved as `.env` files in `mac/presets/` and sourced directly by zsh scripts. Keys: `MODEL_PATH`, `CONTEXT_SIZE`, `SERVER_PORT`, `SERVER_HOST`.

**API surface:** Server listens on `http://127.0.0.1:8080` with OpenAI-compatible endpoints (`GET /v1/models`, `POST /v1/chat/completions`).

## Common Patterns

**Sourcing common.zsh in a mac script:**
```zsh
#!/bin/zsh
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
source "$SCRIPT_DIR/common.zsh"
```

**Launching mlx_lm.server:**
```zsh
source "$VENV_DIR/bin/activate"
python -m mlx_lm.server \
    --model "$MODEL_PATH" \
    --host "$SERVER_HOST" \
    --port "$SERVER_PORT" \
    --max-tokens 4096
```

**Detecting Apple Silicon chip in common.zsh:**
```zsh
detect_chip()  # returns chip name via sysctl -n machdep.cpu.brand_string
```

**Non-interactive launch with flags:**
```zsh
./start-referee.zsh -m ~/models/my-model -c 32768 -p 8080
./start-referee.zsh --nano       # smaller/faster model preset
./start-referee.zsh --benchmark  # benchmark and exit
```

**Kill a running server:**
```bash
pkill -f mlx_lm.server
```

**Verify server is up:**
```bash
curl -s http://localhost:8080/v1/models
```