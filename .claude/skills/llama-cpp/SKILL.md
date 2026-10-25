---
name: llama-cpp
description: Integrates llama.cpp inference engine for AMD Vulkan (Linux-AMD/) and NVIDIA CUDA (Windows-Nvidia/) platforms in Llama Manager. Handles build configuration, server launch arguments, GPU layer tuning, and GGUF model management.
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Llama-cpp Skill

This skill covers llama.cpp integration across the Linux-AMD (Vulkan/RADV) and Windows-Nvidia (CUDA) platforms. It applies to setup scripts that compile llama.cpp via CMake/Ninja, run-model scripts that launch `llama-server`, and start-referee scripts that accept CLI flags for non-interactive server startup. macOS uses MLX instead — this skill does not apply there.

## Quick Start

- **Linux build:** `setup.sh` clones llama.cpp into `Linux-AMD/llama.cpp/` and compiles it with Vulkan support (`-DGGML_VULKAN=ON`) into `Linux-AMD/build/` (binaries in `build/bin/`). Build dependency: `spirv-headers-devel` — ggml-vulkan's CMake has required SPIRV-Headers (`find_package(SPIRV-Headers CONFIG REQUIRED)`) since 2026-05
- **Windows build:** `setup.bat` detects VS Build Tools and compiles with CUDA support, output in `C:\llama.cpp\build\`
- **Launch server:** `llama-server` binary accepts `--model`, `--ctx-size`, `--n-gpu-layers`, `--host`, `--port`
- **Non-interactive:** Use `start-referee.sh` or `start-referee.bat` with flags instead of the TUI menu

## Key Concepts

- **GGUF format:** Models must be in GGUF (4-bit, 5-bit, or 8-bit quantization); downloaded via `download-model.sh/bat` using `huggingface_hub`
- **GPU layers:** `-ngl 999` offloads all layers to GPU; reduce if VRAM is insufficient
- **Vulkan ICD (Linux):** `AMD_VULKAN_ICD=RADV` only matters when AMDVLK is installed: AMDVLK's switchable-graphics layer then hides RADV unless it is set. Fedora ships RADV only (AMDVLK is not packaged and is discontinued), so there it does nothing; the scripts still export it
- **No mmap:** `--load-mode none` (`-lm none`) replaces `--no-mmap`, and `-lm none` replaces llama-bench's `-mmp 0`. Upstream removed the old flags on 2026-09-09 (commit 14a9d09f75, b10875); `--load-mode` exists from b10105. An unknown flag makes llama-server exit 1 at argument parsing, so Linux-AMD reads the supported form from `--help`. Likewise `-fa on` needs a build where `-fa` takes `on|off|auto`; older builds take a bare `-fa`. llama-bench accepts `-fa 1` in every version
- **Kernel (Strix Halo):** only `ttm.pages_limit` (4 KiB pages; amdgpu sizes GTT from it). Do not add `ttm.page_pool_size` (it only sizes TTM's cache of freed pages), `amdgpu.sg_display=0` or `amdgpu.noretry=0`: AMD's Strix Halo guidance uses none of them
- **BUILD_SHARED_LIBS=OFF:** Required on Linux to avoid NTFS/filesystem compatibility issues during CMake build
- **Context window:** No fixed default — on Linux `apply_runtime_profile` picks it from GPU memory and model size (unified-memory tiers 512–32768, discrete-VRAM tiers 1024–8192); on Windows `call common.bat :apply_runtime_profile` never reaches the label, so only `-c` (or `LAST_TRY1_CTX` in `last-selection.env`) sets it; override with `-c 32768`
- **API endpoint:** Server listens on `http://127.0.0.1:8080/v1/chat/completions` (OpenAI-compatible)
- **Presets:** Saved as `.env` files in `{platform}/presets/`; plain `KEY=value` lines read by `load_env_file` (bash) or `for /f` (batch), not sourced — no JSON parsing needed

## Common Patterns

**Check if llama-server binary exists (Bash):**
```bash
local llama_bin="$BUILD_DIR/bin/llama-server"   # BUILD_DIR defaults to Linux-AMD/build
if [[ ! -x "$llama_bin" ]]; then
    log_error "llama-server not found — run setup first"
    return 1
fi
```

**Launch llama-server with standard flags (Bash):**
```bash
probe_server_flags   # SERVER_LOAD_ARGS / SERVER_FA_ARGS from "$SERVER_EXE" --help
"$SERVER_EXE" \
    -m "$MODEL_FILE" \
    --host "$SERVER_HOST" \
    --port "$SERVER_PORT" \
    -c "$TRY1_CTX" \
    -ngl "$TRY1_NGL" \
    ${SERVER_LOAD_ARGS[@]+"${SERVER_LOAD_ARGS[@]}"} \
    ${SERVER_FA_ARGS[@]+"${SERVER_FA_ARGS[@]}"}
```

**Prefer RADV over an installed AMDVLK (Bash; the only Vulkan variable the scripts set):**
```bash
export AMD_VULKAN_ICD=RADV
```

**CMake build invocation (Bash):**
```bash
cmake -S "$LLAMA_SRC" -B "$BUILD_DIR" \
    -DGGML_VULKAN=ON \
    -DBUILD_SHARED_LIBS=OFF \
    -G Ninja
cmake --build "$BUILD_DIR" --config Release -j"$(nproc)"
```

**Parse -ngl flag in start-referee (Bash):**
```bash
while [[ $# -gt 0 ]]; do
    case "$1" in
        -ngl|--ngl)   NGL="$2"; shift 2 ;;
        -c|--context) CTX="$2"; shift 2 ;;
        -m|--model)   MODEL="$2"; shift 2 ;;
        *)            echo "Unknown option: $1" >&2; usage >&2; exit 1 ;;
    esac
done
```

**Windows: launch llama-server (Batch):**
```batch
set "SERVER_EXE=%BUILD_DIR%\bin\llama-server.exe"
"%SERVER_EXE%" -m "%MODEL_FILE%" --host %SERVER_HOST% --port %SERVER_PORT% -c %TRY1_CTX% -ngl %TRY1_NGL% -t %ARG_THREADS% %LOAD_ARGS% -fa on
```