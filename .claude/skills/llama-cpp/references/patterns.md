# llama.cpp Patterns

## When to use
Applying these patterns when modifying `setup.sh`, `run-model.sh`, `start-referee.sh`, or their Windows `.bat` equivalents for llama.cpp build or server launch logic.

## Binary Discovery
```bash
local llama_bin="$BUILD_DIR/bin/llama-server"   # BUILD_DIR defaults to Linux-AMD/build
if [[ ! -x "$llama_bin" ]]; then
    log_error "llama-server not found — run setup first"
    return 1
fi
```
Windows: `set LLAMA_BIN=%LLAMA_BUILD%\bin\llama-server.exe`

## Server Launch (Linux)
```bash
export AMD_VULKAN_ICD=RADV
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/radeon_icd.x86_64.json

"$llama_bin" \
    --model "$MODEL_PATH" \
    --ctx-size "$CONTEXT_SIZE" \
    --n-gpu-layers "$GPU_LAYERS" \
    --host "$SERVER_HOST" \
    --port "$SERVER_PORT" \
    --log-disable
```

To disable mmap pass `--load-mode none` (b10105 and later). `--no-mmap` was removed upstream on 2026-09-09 (b10875), and llama-server exits 1 on it. Linux-AMD picks the form from the binary's own help (`probe_server_flags` in `common.sh`, which also picks `-fa on` or a bare `-fa`):
```bash
probe_server_flags   # sets SERVER_LOAD_ARGS / SERVER_FA_ARGS from "$SERVER_EXE" --help
"$SERVER_EXE" -m "$MODEL_FILE" --host "$SERVER_HOST" --port "$SERVER_PORT" \
    ${SERVER_LOAD_ARGS[@]+"${SERVER_LOAD_ARGS[@]}"} ${SERVER_FA_ARGS[@]+"${SERVER_FA_ARGS[@]}"}
```

## CMake Build (Linux Vulkan)
```bash
cmake -S "$LLAMA_SRC" -B "$LLAMA_BUILD" \
    -DGGML_VULKAN=ON \
    -DBUILD_SHARED_LIBS=OFF \
    -G Ninja
cmake --build "$LLAMA_BUILD" --config Release -j"$(nproc)"
```
Windows uses `-DGGML_CUDA=ON` and MSVC toolchain instead of Ninja.
The Linux Vulkan configure needs `spirv-headers-devel` (SPIRV-Headers, required since 2026-05) besides `vulkan-headers`, `vulkan-loader-devel`, `glslc` and `glslang`.

## Pitfalls
- **`AMD_VULKAN_ICD=RADV`:** only matters when AMDVLK is installed. Without it an installed AMDVLK hides RADV and llama-server runs on the GPU through AMDVLK; it never decides GPU versus CPU. On RADV-only Fedora it does nothing. A CPU run means no usable Vulkan GPU (only llvmpipe listed: check `mesa-vulkan-drivers` and the amdgpu driver) or an `-ngl 0` fallback attempt
- **`--no-mmap` / `-mmp 0`:** removed upstream on 2026-09-09 (b10875). Use `--load-mode none` / `-lm none` (b10105 and later), or probe `--help` when older builds must keep working
- **Missing `spirv-headers-devel`:** the Vulkan CMake configure fails at `find_package(SPIRV-Headers CONFIG REQUIRED)`
- **Kernel parameters:** Strix Halo needs only `ttm.pages_limit`. `ttm.page_pool_size` does not raise the GPU memory limit, and `amdgpu.sg_display=0` / `amdgpu.noretry=0` are not recommended
- **`BUILD_SHARED_LIBS=ON`:** Causes build failures on NTFS-mounted paths; always set `OFF`
- **Windows env propagation:** Do not use `call common.bat :label` expecting env vars to return — inline logic instead