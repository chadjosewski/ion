---
name: llama-cpp
description: Integrates llama.cpp inference engine for AMD Vulkan (Linux-AMD/) and NVIDIA CUDA (Windows-Nvidia/) platforms in Llama Manager. Handles build configuration, server launch arguments, GPU layer tuning, and GGUF model management.
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Llama-cpp Skill

This skill covers llama.cpp integration across the Linux-AMD (Vulkan/RADV) and Windows-Nvidia (CUDA) platforms. It applies to setup scripts that compile llama.cpp via CMake/Ninja, run-model scripts that launch `llama-server`, and start-referee scripts that accept CLI flags for non-interactive server startup. macOS uses MLX instead — this skill does not apply there.

## Quick Start

- **Linux build:** `setup.sh` clones llama.cpp and compiles with Vulkan support (`-DGGML_VULKAN=ON`), output in `Linux-AMD/llama.cpp/build/`
- **Windows build:** `setup.bat` detects VS Build Tools and compiles with CUDA support, output in `C:\llama.cpp\build\`
- **Launch server:** `llama-server` binary accepts `--model`, `--ctx-size`, `--n-gpu-layers`, `--host`, `--port`
- **Non-interactive:** Use `start-referee.sh` or `start-referee.bat` with flags instead of the TUI menu

## Key Concepts

- **GGUF format:** Models must be in GGUF (4-bit, 5-bit, or 8-bit quantization); downloaded via `download-model.sh/bat` using `huggingface_hub`
- **GPU layers:** `-ngl 999` offloads all layers to GPU; reduce if VRAM is insufficient
- **Vulkan ICD (Linux):** `AMD_VULKAN_ICD=RADV` must be exported before launching `llama-server`
- **BUILD_SHARED_LIBS=OFF:** Required on Linux to avoid NTFS/filesystem compatibility issues during CMake build
- **Context window:** Default 16384; increase with `-c 32768` for larger models on 128GB unified memory hardware
- **API endpoint:** Server listens on `http://127.0.0.1:8080/v1/chat/completions` (OpenAI-compatible)
- **Presets:** Saved as `.env` files in `{platform}/presets/`; sourced directly by shell scripts — no JSON parsing needed

## Common Patterns

**Check if llama-server binary exists (Bash):**
```bash
local llama_bin="$SCRIPT_DIR/llama.cpp/build/bin/llama-server"
if [[ ! -x "$llama_bin" ]]; then
    log_error "llama-server not found — run setup first"
    return 1
fi
```

**Launch llama-server with standard flags (Bash):**
```bash
"$llama_bin" \
    --model "$MODEL_PATH" \
    --ctx-size "$CONTEXT_SIZE" \
    --n-gpu-layers "$GPU_LAYERS" \
    --host "$SERVER_HOST" \
    --port "$SERVER_PORT" \
    --log-disable
```

**Force AMD Vulkan driver (Bash):**
```bash
export AMD_VULKAN_ICD=RADV
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.x86_64.json
```

**CMake build invocation (Bash):**
```bash
cmake -S "$LLAMA_SRC" -B "$LLAMA_BUILD" \
    -DGGML_VULKAN=ON \
    -DBUILD_SHARED_LIBS=OFF \
    -G Ninja
cmake --build "$LLAMA_BUILD" --config Release -j"$(nproc)"
```

**Parse -ngl flag in start-referee (Bash):**
```bash
while [[ $# -gt 0 ]]; do
    case "$1" in
        -ngl) GPU_LAYERS="$2"; shift 2 ;;
        -c)   CONTEXT_SIZE="$2"; shift 2 ;;
        -m)   MODEL_PATH="$2"; shift 2 ;;
        *)    shift ;;
    esac
done
```

**Windows: launch llama-server (Batch):**
```batch
set LLAMA_BIN=%LLAMA_BUILD%\bin\llama-server.exe
"%LLAMA_BIN%" --model "%MODEL_PATH%" --ctx-size %CONTEXT_SIZE% --n-gpu-layers %GPU_LAYERS% --host %SERVER_HOST% --port %SERVER_PORT%
```