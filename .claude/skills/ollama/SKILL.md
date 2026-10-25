---
name: ollama
description: Manages Ollama as optional fallback inference engine for macOS Apple Silicon when MLX is unavailable or GGUF models are preferred
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Ollama Skill

Handles integration of Ollama as an optional fallback inference backend on macOS. The primary engine is `mlx_lm.server` (MLX via Metal), but Ollama provides a GGUF-compatible alternative when MLX is unavailable or the user passes `--ollama` to `start-referee.zsh`. Ollama exposes an OpenAI-compatible API on `localhost:11434` by default; Llama Manager starts it with a plain `ollama serve` and does not re-bind it, so it stays on 11434 rather than the `localhost:8080` the other backends use.

## Quick Start

- Check if Ollama is installed: `which ollama` or `ollama --version`
- Install via Homebrew: `brew install ollama`
- Force Ollama backend in `start-referee.zsh`: `./start-referee.zsh --ollama`
- Relevant files: `mac/common.zsh`, `mac/run-model.zsh`, `mac/start-referee.zsh`

## Key Concepts

- **Backend selection:** `start-referee.zsh` checks for the `--ollama` flag; without it, MLX is preferred
- **GGUF vs MLX:** Ollama runs GGUF-quantized models from its own store (`ollama pull` / `ollama create`); MLX runs native 4-bit MLX format — different model directories apply. The scripts never hand a `.gguf` file to Ollama: `launch_ollama_server` only runs `ollama serve`
- **API compatibility:** Ollama serves `/v1/chat/completions` at port 11434; the scripts set no `OLLAMA_HOST`, so it stays there and does not follow `SERVER_PORT` (default 8080) — clients must use 11434
- **Detection functions:** `mac/common.zsh` contains helper logic for detecting installed backends and available models
- **No Linux/Windows:** Ollama integration is macOS-only; Linux uses llama.cpp+Vulkan, Windows uses llama.cpp+CUDA

## Common Patterns

**Detect Ollama availability in zsh:**
```zsh
if command -v ollama &>/dev/null; then
    log_info "Ollama available: $(ollama --version)"
else
    log_warn "Ollama not found — falling back to MLX"
fi
```

**Launch Ollama server (as `launch_ollama_server` in `mac/common.zsh` does):**
```zsh
ollama serve &>/dev/null &   # no OLLAMA_HOST: listens on 11434, not SERVER_PORT
```

**Pull a GGUF model via Ollama:**
```zsh
ollama pull "$model_name"
```

**Check running Ollama process:**
```zsh
if pgrep -x ollama &>/dev/null; then
    log_info "Ollama server already running"
fi
```

**Stop Ollama server:**
```zsh
pkill -x ollama || true
```

**Key flag in `start-referee.zsh`:**
```zsh
./start-referee.zsh --ollama          # Force Ollama backend (serves on 11434; -p does not move it)
```