# Mac Local Model Manager — Apple Silicon

**Hardware:** MacBook Pro M4 Max / M4 Ultra · 128 GB unified memory  
**OS:** macOS Sequoia (15) or later  
**Backend:** MLX (mlx-lm) primary, Ollama fallback

---

## Why Apple Silicon is exceptional for local LLMs

Apple Silicon uses **unified memory** — the CPU, GPU, and Neural Engine share the same memory pool.
There is no discrete VRAM limit. Every byte of RAM is available to the GPU at full bandwidth.

In practice this means:
- A 70B 4-bit model (~40 GB) fits entirely in GPU memory with room to spare
- MLX manages GPU offloading automatically — no `-ngl` tuning needed
- Context windows of 32K+ tokens are practical on mid-sized models
- M4 Max delivers ~12–25 tok/s on 70B models; Nano models hit 60–80 tok/s

---

## Prerequisites

These are installed automatically by `setup.zsh` (option 1 in the menu):

```
Homebrew
Xcode Command Line Tools
python@3.12
cmake
git
mlx
mlx-lm
huggingface-hub
```

You also need:
- A Hugging Face account if downloading gated models
- macOS 15 (Sequoia) or later — required for MLX GPU support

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
| 2 | **1 Setup** | Installs packages, creates Python venv, installs MLX |
| 3 | **2 Download Model** | Downloads an MLX model from Hugging Face |
| 4 | **3 Run Model** | Detects hardware and launches the server |
| 5 | **5 Presets → Save → Set Default** | Saves your working config for daily use |

Setup takes 5–15 minutes on first run (pip install of MLX packages).
It is safe to re-run — each step is skipped if already complete.

---

## Recommended models for 128 GB unified memory

| Model | Format | Size | Notes |
|-------|--------|------|-------|
| Nemotron Super 120B | MLX 4-bit | ~60 GB | Best all-round large model |
| Llama 3.3 70B Instruct | MLX 4-bit | ~40 GB | Excellent quality, fully GPU |
| Qwen 2.5 14B Instruct | MLX 4-bit | ~8 GB | Fast, high quality at this size |
| Qwen 2.5 Coder 14B | MLX 4-bit | ~8 GB | Best for code |
| Mistral 7B Instruct | MLX 4-bit | ~4 GB | Fastest, lowest latency |
| Nemotron Nano 30B | MLX 5-bit | ~20 GB | Strong reasoning, fast |

MLX 4-bit is the recommended default — native Apple Silicon format, no quality loss vs
running GGUF on equivalent hardware, and the fastest inference path on macOS.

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
./start-referee.zsh
```

Optional flags for `start-referee.zsh`:
```
-m /path/to/model/dir      Override model directory (MLX) or file (GGUF)
-c 32768                   Context window size
-p 8080                    Server port
--host 127.0.0.1           Bind address
--nano                     Use Nano model instead of Super
--ollama                   Force Ollama backend
--benchmark                Run a quick benchmark then exit
```

The server exposes an OpenAI-compatible API at `http://127.0.0.1:8080`.

---

## Architecture notes

| Component | Detail |
|-----------|--------|
| Primary backend | MLX (mlx-lm) — Apple's ML framework, GPU-native |
| Fallback backend | Ollama (optional, install separately) |
| Python environment | `~/traveller-referee-env` (created by setup) |
| Models location | `~/models/` |
| Logs location | `mac/logs/` |
| Presets location | `mac/presets/` |
| Flash attention | Managed internally by MLX |
| Context sizing | Auto-scaled by `apply_runtime_profile` based on free memory |

### MLX vs GGUF/Ollama

MLX is strongly preferred on Apple Silicon:
- Native ARM GPU kernels — significantly faster than llama.cpp on macOS
- Automatic memory management — no `-ngl` layers to tune
- Direct integration with the Metal GPU runtime

GGUF + Ollama is available as a fallback if you need a specific model that doesn't have an MLX port.

---

## Shell aliases (optional)

During setup (step 8), you can install shell aliases to `~/.zshrc`:

```zsh
alias referee          # start server with default model
alias referee-nano     # start server with Nano model
alias referee-stop     # kill running MLX server
alias referee-status   # check /v1/models endpoint
alias referee-bench    # run benchmark and exit
```

Aliases are installed with the absolute path to your `mac/` directory, so they work from anywhere.

---

## Auto-start on login (LaunchAgent)

To have the server start automatically when you log in:

```
Menu → 10 LaunchAgent → 1 Install / Enable
```

The LaunchAgent runs `start-referee.zsh` at login and keeps it alive.
Logs are written to `/tmp/llama-manager-server.log`.

To remove it: `Menu → 10 LaunchAgent → 2 Remove`

---

## Troubleshooting

**`mlx_lm.server` not found**  
Run setup (option 1) to create the venv and install MLX:
```zsh
./setup.zsh
```

**Model runs on CPU instead of GPU**  
Run Doctor (option 7) to check MLX status. If MLX reports `cpu`, ensure you are on macOS 15+ and Apple Silicon (arm64). Intel Macs are not supported.

**Server won't start — port in use**
```zsh
./start-referee.zsh --port 8081
```
Or kill the existing process: `alias referee-stop` or `pkill -f mlx_lm.server`

**Download fails or is slow**  
Hugging Face downloads can be slow on first run. The `huggingface-cli` caches files, so interrupted downloads can be resumed by re-running download-model.zsh and choosing the same model.

**Memory pressure warning**  
Close memory-hungry apps (browsers, Xcode, Docker) before running large models.
Monitor in Activity Monitor → Memory → Memory Pressure.

**`confirm_yes_no` prompts not appearing**  
Ensure you are running the scripts directly in a terminal, not piped or via SSH without a TTY.
