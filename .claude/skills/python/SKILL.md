---
name: python
description: Handles Python runtime and model management setup for Llama Manager across macOS (MLX/mlx-lm), Linux (huggingface_hub), and Windows (huggingface_hub) platforms.
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Python Skill

Manages Python environment setup, virtual environment configuration, and model download tooling for Llama Manager. On macOS, Python drives the MLX inference engine (`mlx_lm.server`) via a dedicated venv. On Linux and Windows, Python is used exclusively for model downloads via `huggingface_hub`.

## Quick Start

- **macOS:** Python venv lives at `~/traveller-referee-env`; activate with `source ~/traveller-referee-env/bin/activate` before running `mlx_lm.server`
- **Linux:** Uses system Python with `pip install huggingface_hub` for model downloads; no venv required
- **Windows:** Uses system Python from PATH; `download-model.bat` calls Python directly for HuggingFace downloads
- Setup is handled by `{platform}/setup.{zsh,sh,bat}` — menu option 1 installs the Python dependencies on macOS and Linux; `setup.bat` installs none (its `call common.bat :check_python` / `:check_hf` lines never reach the labels), so on Windows install `huggingface_hub` yourself

## Key Concepts

- **venv isolation (macOS only):** MLX and mlx-lm are installed inside `~/traveller-referee-env` to avoid polluting system Python; `setup.zsh` creates and populates this venv
- **huggingface_hub:** Used on all platforms to authenticate with HuggingFace and download GGUF or MLX model files; requires HF token for private/gated models
- **mlx_lm.server:** The macOS inference engine is a Python subprocess launched from within the venv; it exposes an OpenAI-compatible API on `localhost:8080`
- **No Python on inference path (Linux/Windows):** After download, llama-server (compiled C++ binary) handles all inference — Python is not involved at runtime

## Common Patterns

**Check venv exists and activate (macOS):**
```zsh
if [[ ! -d "$VENV_DIR" ]]; then
    log_error "venv not found at $VENV_DIR — run setup first"
    return 1
fi
source "$VENV_DIR/bin/activate"
```

**Install mlx dependencies into venv (macOS setup.zsh):**
```zsh
pip install --upgrade pip || true
pip install mlx mlx-lm huggingface-hub
```

**Download model via huggingface_hub (Linux; Windows runs `python -m huggingface_hub.cli download` instead):**
```bash
# Values go through the environment (quoted heredoc), never into the Python source
MODEL_REPO="$MODEL_REPO" MODEL_INCLUDE="$MODEL_INCLUDE" TARGET_DIR="$TARGET_DIR" python3 - <<'PYEOF'
import os
from huggingface_hub import snapshot_download
snapshot_download(
    repo_id=os.environ["MODEL_REPO"],
    allow_patterns=[os.environ["MODEL_INCLUDE"]],
    local_dir=os.environ["TARGET_DIR"],
)
PYEOF
```

**Launch mlx_lm.server subprocess (macOS common.zsh):**
```zsh
activate_venv || return 1
mlx_lm.server \
    --model "$model_path" \
    --port "$port" \
    --host "$host" &
```