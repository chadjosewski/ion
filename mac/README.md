# Mac Local Model Manager — Apple Silicon

**Hardware:** MacBook Pro M4 Max / M4 Ultra · 128 GB unified memory  
**OS:** macOS Sequoia (15) or later  
**Backend:** MLX (mlx-lm) — Apple's native ML framework

---

## Why Apple Silicon is exceptional for local LLMs

Apple Silicon uses **unified memory** — the CPU, GPU, and Neural Engine share the same pool.
There is no discrete VRAM limit. Every byte of RAM is addressable by the GPU at full bandwidth.

In practice on a 128 GB machine:
- **Nemotron Super 120B** (~60 GB) fits entirely in GPU memory with 68 GB to spare
- MLX manages GPU offloading automatically — no layer count tuning needed
- Context windows of 32K+ tokens are practical even on the largest models
- No compilation step — MLX is a pip package, not a build-from-source engine

---

## Prerequisites

These are installed automatically by `setup.zsh` (option 1 in the menu):

```
Homebrew (if not already installed)
Xcode Command Line Tools
python@3.12
mlx
mlx-lm
huggingface-hub
```

You also need:
- A Hugging Face account (free) if downloading gated models
- macOS 15 (Sequoia) or later — required for full MLX GPU support

---

## First-time setup

```zsh
cd mac
chmod +x *.zsh
./llama-manager.zsh
```

Follow this order on first run:

| Step | Menu option | What it does |
|------|-------------|--------------|
| 1 | **7 Doctor** | Checks all dependencies and current state |
| 2 | **1 Setup** | Creates Python venv, installs MLX and huggingface-hub |
| 3 | **2 Download Model** | Choose MLX → Nemotron Super 120B (option 1) |
| 4 | **3 Run Model** | Select the downloaded model and launch the server |
| 5 | **5 Presets → Save → Set Default** | Save your working config for daily use |

Setup takes 5–10 minutes on first run (pip install of MLX packages).
It is safe to re-run — each step is skipped if already complete.

---

## Primary model: Nemotron Super 120B

For a 128 GB machine, **Nemotron Super 120B** is the recommended default:

```
Repo:   mlx-community/NVIDIA-Nemotron-3-Super-120B-A12B-5bit
Size:   ~60 GB
Speed:  ~12–20 tok/s on M4 Max, ~20–35 tok/s on M4 Ultra
```

This model fits fully in GPU memory with room for a 32K+ context window.
No other local model at this size runs well on CPU-based systems — this is an Apple Silicon advantage.

---

## All available models

| Model | Format | Size | Notes |
|-------|--------|------|-------|
| **Nemotron Super 120B** | MLX 4-bit | ~60 GB | **Primary target for this machine** |
| Nemotron Nano 30B | MLX 5-bit | ~20 GB | Fast reasoning; use `--nano` flag |
| Llama 3.3 70B Instruct | MLX 4-bit | ~40 GB | Broad instruction following |
| Qwen 2.5 14B Instruct | MLX 4-bit | ~8 GB | Fast, high quality at this size |
| Qwen 2.5 Coder 14B | MLX 4-bit | ~8 GB | Best for code tasks |
| Mistral 7B Instruct | MLX 4-bit | ~4 GB | Lowest latency |

MLX 4-bit is the native Apple Silicon format — no GGUF conversion, no quality compromise,
and significantly faster than llama.cpp on macOS.

---

## Daily workflow

**Option A — Interactive menu:**
```zsh
cd mac
./llama-manager.zsh        # then choose option 11 Quick Launch
```

**Option B — Direct server start (fastest):**
```zsh
cd mac
./start-referee.zsh              # Nemotron Super (default)
./start-referee.zsh --nano       # Nemotron Nano (faster, smaller)
```

Optional flags:
```
-m /path/to/model/dir      Override model directory
-c 32768                   Context window size (default: auto)
-p 8080                    Server port
--host 127.0.0.1           Bind address
--ollama                   Force Ollama backend
--benchmark                Run a quick benchmark then exit
```

The server exposes an OpenAI-compatible API at `http://127.0.0.1:8080`.

---

## Architecture notes

| Component | Detail |
|-----------|--------|
| Inference engine | MLX (mlx-lm) — pip-installed, no compilation |
| Fallback engine | Ollama (optional, `brew install ollama`) |
| Python environment | `~/traveller-referee-env` (created by setup) |
| Models location | `~/models/` |
| Logs location | `mac/logs/` |
| Presets location | `mac/presets/` |
| Flash attention | Handled internally by MLX |
| Context sizing | Auto-scaled by `apply_runtime_profile` based on available memory |

### Why MLX, not llama.cpp

On Apple Silicon, MLX is the right choice:
- Uses Metal GPU natively — no Vulkan, no CUDA emulation layer
- Significantly faster than llama.cpp on the same hardware
- No build step — `pip install mlx-lm` is the entire install

GGUF + Ollama is available as a fallback for models without an MLX port.

---

## Shell aliases (optional)

During setup (step 8), you can install shell aliases to `~/.zshrc`:

```zsh
alias referee          # start server with default/last model
alias referee-nano     # start server with Nano model
alias referee-stop     # kill running MLX server
alias referee-status   # check /v1/models endpoint
alias referee-bench    # run benchmark and exit
```

Aliases are installed with the absolute path to your `mac/` directory.

---

## Auto-start on login (LaunchAgent)

To have the server start automatically when you log in:

```
Menu → 10 LaunchAgent → 1 Install / Enable
```

The LaunchAgent runs `start-referee.zsh` at login and keeps it alive.  
Logs: `/tmp/llama-manager-server.log` and `/tmp/llama-manager-server.err`

To remove: `Menu → 10 LaunchAgent → 2 Remove`

---

## Troubleshooting

**`mlx_lm.server` not found**  
Run setup (option 1) to create the venv and install MLX:
```zsh
./setup.zsh
```

**Model runs slow / CPU warning**  
Run Doctor (option 7). If MLX reports `cpu` backend, ensure you are on macOS 15+.
Intel Macs are not supported.

**Server won't start — port in use**
```zsh
./start-referee.zsh --port 8081
```
Or kill the existing server: `pkill -f mlx_lm.server`

**Download is slow or interrupted**  
Downloads use the `huggingface_hub` Python API which resumes interrupted downloads automatically.
Re-run download-model.zsh and choose the same model — it will pick up where it left off.

**Memory pressure warning before launch**  
Close browsers, Xcode, and Docker before running Nemotron Super.
Monitor in: Activity Monitor → Memory → Memory Pressure.
