---
name: cmake
description: Configures CMake build system for llama.cpp compilation on Linux (AMD Vulkan) and Windows (NVIDIA CUDA) platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Cmake Skill

Manages CMake configuration and build logic for llama.cpp within the Llama Manager project. Applies to `Linux-AMD/setup.sh` and `Windows-Nvidia/setup.bat`, where llama.cpp is compiled with platform-specific GPU backends (Vulkan for AMD, CUDA for NVIDIA). `setup.sh` also clones it; `setup.bat` expects an existing clone at `%LLAMA_SRC%` and exits with clone instructions when there is none.

## Quick Start

When the user asks to fix, update, or modify the CMake build:
1. Read the relevant setup script (`Linux-AMD/setup.sh` or `Windows-Nvidia/setup.bat`)
2. Locate the `cmake` configure and `cmake --build` invocations
3. Apply the requested change following platform conventions
4. Validate bash syntax with `bash -n` (Linux) — no pre-check available for batch

## Key Concepts

- **Build directory:** Linux uses `BUILD_DIR` (default `Linux-AMD/build/`; older installs built into `Linux-AMD/llama.cpp/build/`); Windows uses `%BUILD_DIR%` (`%LLAMA_SRC%\build`, default `C:\llama.cpp\build`)
- **Linux flags:** `-DGGML_VULKAN=ON -DBUILD_SHARED_LIBS=OFF` — Vulkan backend; static linking avoids NTFS issues
- **Windows flags:** `-DGGML_CUDA=ON` with MSVC toolchain discovered by `setup.bat`
- **Generator:** Ninja on both (`-G Ninja`); on Windows `setup.bat` passes MSVC's `cl.exe` (found after `vcvars64.bat`) as `CMAKE_C_COMPILER`/`CMAKE_CXX_COMPILER`
- **Output binary:** `llama-server` (Linux) or `llama-server.exe` (Windows) — left in the build tree (`bin/`); `find_binaries` locates it there, nothing is copied
- **Idempotency:** No build flag file — `setup.sh` pulls and re-runs the (incremental) build every time; its only flag file, `.deps-installed-v3`, skips the `dnf` install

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
Remove the build directory (menu option 8 → 1 removes both locations), then re-run setup:
```bash
rm -rf Linux-AMD/build
rm -rf Linux-AMD/llama.cpp/build   # legacy location
```

**Windows — adding a CMake flag:**
```batch
cmake -S "%LLAMA_SRC%" -B "%BUILD_DIR%" -G Ninja -DGGML_CUDA=ON -DNEW_FLAG=ON
cmake --build "%BUILD_DIR%" -j
```

**Locating existing cmake calls:**
```bash
grep -n "cmake" Linux-AMD/setup.sh
grep -n "cmake" Windows-Nvidia/setup.bat
```