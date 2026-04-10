# Linux Local Model Manager — AMD Vulkan

**Hardware:** ASUS ROG Flow Z13 2025 (Ryzen AI MAX+ 395 · Radeon 8060S · 128 GB unified LPDDR5X)
**OS:** Fedora 42
**Backend:** llama.cpp with Vulkan (RADV driver)

---

## Why this machine is exceptional for local LLMs

The Ryzen AI MAX+ uses **unified memory** — the CPU and GPU share the same 128 GB of LPDDR5X.
There is no discrete VRAM limit. Every byte of RAM is available to the GPU.

In practice this means:
- A 70B Q4_K_M model (~40 GB) fits entirely in GPU memory with room to spare
- All layers can be offloaded (`-ngl 999`) for maximum inference speed
- Context windows of 32K+ tokens are practical on mid-sized models

---

## Prerequisites

These are installed automatically by `setup.sh` (option 1 in the menu):

```
git  cmake  ninja-build  gcc-c++  make
vulkan-headers  vulkan-loader-devel  mesa-vulkan-drivers
glslang  glslc
python3  python3-pip
```

You also need:
- `huggingface_hub` Python package (installed automatically)
- A Hugging Face account if downloading gated models

---

## First-time setup

```bash
cd Linux-AMD
./llama-manager.sh
```

Follow this order on first run:

| Step | Menu option | What it does |
|------|-------------|--------------|
| 1 | **7 Doctor** | Checks all dependencies and build state |
| 2 | **1 Build / Setup** | Installs packages, clones llama.cpp, compiles with Vulkan |
| 3 | **2 Download Model** | Downloads a GGUF model from Hugging Face |
| 4 | **3 Run Model** | Detects hardware and launches the server or CLI |
| 5 | **5 Presets** → Save → Set Default | Saves your working config for daily use |

Setup takes 10–20 minutes on first run (compiling llama.cpp).
It is safe to re-run — each step is skipped if already complete.

---

## Recommended models for 128 GB unified memory

| Model | Quant | Size | Notes |
|-------|-------|------|-------|
| Llama 3.3 70B Instruct | Q4_K_M | ~40 GB | Best all-round, fully GPU-offloaded |
| Qwen 2.5 14B Instruct | Q8_0 | ~15 GB | Fast, high quality at this size |
| Qwen 2.5 Coder 14B | Q8_0 | ~15 GB | Best for code |
| Mistral 7B Instruct v0.2 | Q8_0 | ~8 GB | Fastest, lowest latency |
| Nemotron Nano 30B | Q4_K_M | ~18 GB | Strong reasoning |

For 128 GB unified memory, **Q8_0 is the recommended default** — no quality loss vs FP16,
runs fully on GPU, and the memory is there. Only go lower (Q4_K_M) if you need the
extra headroom for very large models (70B+).

---

## Daily workflow

**Option A — Interactive menu:**
```bash
cd Linux-AMD
./llama-manager.sh        # then choose option 11 Quick Launch
```

**Option B — Direct server start (fastest):**
```bash
cd Linux-AMD
./start-referee.sh
```

Optional flags for `start-referee.sh`:
```
-m /path/to/model.gguf   Override model file
-c 16384                  Context window size
-ngl 999                  GPU layers (999 = all, recommended for this machine)
-t 16                     CPU threads
--port 8080               Server port
--no-browser              Don't auto-open browser
```

The server exposes an OpenAI-compatible API at `http://127.0.0.1:8080`.

---

## Kernel parameters (applied automatically by setup)

These AMD kernel parameters improve GPU offloading stability on Ryzen AI MAX:

```
amdgpu.sg_display=0    Disables scatter-gather for display (prevents crashes)
amdgpu.noretry=0       Allows GPU memory retry on allocation failure
```

Setup applies them via `grubby` and prompts you to reboot.
They only need to be set once. A reboot is required for them to take effect.

---

## Architecture notes

| Component | Detail |
|-----------|--------|
| GPU driver | RADV (open-source Mesa Vulkan) |
| GPU compute | Vulkan via `GGML_VULKAN=ON` |
| Flash attention | Enabled (`-fa on`) |
| Shared libraries | Disabled (`BUILD_SHARED_LIBS=OFF`) — required when repo is on NTFS |
| llama.cpp location | `Linux-AMD/llama.cpp/` (cloned by setup) |
| Models location | `Linux-AMD/models/` |
| Logs location | `Linux-AMD/logs/` |
| Presets location | `Linux-AMD/presets/` |

---

## Troubleshooting

**Build fails with "Operation not permitted" / symlink error**
The repo is on an NTFS filesystem. `setup.sh` already handles this with
`-DBUILD_SHARED_LIBS=OFF`. If you see this error, wipe the build dir and re-run setup:
```bash
rm -rf Linux-AMD/llama.cpp/build
# then run option 1 Build/Setup from the menu
```

**vulkaninfo not found**
```bash
sudo dnf install vulkan-tools
```

**Model runs on CPU instead of GPU**
Check that `AMD_VULKAN_ICD=RADV` is exported (set automatically by the scripts).
Run Doctor (option 7) to verify GPU detection.

**Server won't start — port in use**
```bash
./start-referee.sh --port 8081
```

**Kernel parameters not taking effect**
A reboot is required after grubby applies them. Verify with:
```bash
cat /proc/cmdline | grep amdgpu
```
