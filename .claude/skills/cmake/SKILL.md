---
name: cmake
description: Configures CMake build system for llama.cpp compilation on Linux (AMD Vulkan) and Windows (NVIDIA CUDA) platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Cmake Skill

Manages CMake configuration and build logic for llama.cpp within the Llama Manager project. Applies to `Linux-AMD/setup.sh` and `Windows-Nvidia/setup.bat`, where llama.cpp is cloned and compiled with platform-specific GPU backends (Vulkan for AMD, CUDA for NVIDIA).

## Quick Start

When the user asks to fix, update, or modify the CMake build:
1. Read the relevant setup script (`Linux-AMD/setup.sh` or `Windows-Nvidia/setup.bat`)
2. Locate the `cmake` configure and `cmake --build` invocations
3. Apply the requested change following platform conventions
4. Validate bash syntax with `bash -n` (Linux) — no pre-check available for batch

## Key Concepts

- **Build directory:** Linux uses `Linux-AMD/llama.cpp/build/`; Windows uses `%LLAMA_BUILD%` (default `C:\llama.cpp\build`)
- **Linux flags:** `-DGGML_VULKAN=ON -DBUILD_SHARED_LIBS=OFF` — Vulkan backend; static linking avoids NTFS issues
- **Windows flags:** `-DGGML_CUDA=ON` with MSVC toolchain discovered by `setup.bat`
- **Generator:** Ninja on Linux (`-G Ninja`); Visual Studio or Ninja on Windows depending on detected toolchain
- **Output binary:** `llama-server` (Linux) or `llama-server.exe` (Windows) — copied to platform script directory after build
- **Idempotency:** Setup scripts use flag files (`.llama-built`) to skip recompilation when already complete

## Common Patterns

**Adding a CMake flag (Linux):**
```bash
cmake -S "$LLAMA_SRC" -B "$BUILD_DIR" \
  -G Ninja \
  -DGGML_VULKAN=ON \
  -DBUILD_SHARED_LIBS=OFF \
  -DNEW_FLAG=ON   # add here
```

**Changing build parallelism:**
```bash
cmake --build "$BUILD_DIR" --config Release -- -j"$(nproc)"
```

**Forcing a clean rebuild:**
Remove the flag file and build directory, then re-run setup:
```bash
rm -f Linux-AMD/.llama-built
rm -rf Linux-AMD/llama.cpp/build
```

**Windows — adding a CMake flag:**
```batch
cmake -S "%LLAMA_SRC%" -B "%LLAMA_BUILD%" -DGGML_CUDA=ON -DNEW_FLAG=ON
cmake --build "%LLAMA_BUILD%" --config Release
```

**Locating existing cmake calls:**
```bash
grep -n "cmake" Linux-AMD/setup.sh
grep -n "cmake" Windows-Nvidia/setup.bat
```