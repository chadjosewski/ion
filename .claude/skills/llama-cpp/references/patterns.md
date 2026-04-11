# llama.cpp Patterns

## When to use
Applying these patterns when modifying `setup.sh`, `run-model.sh`, `start-referee.sh`, or their Windows `.bat` equivalents for llama.cpp build or server launch logic.

## Binary Discovery
```bash
local llama_bin="$SCRIPT_DIR/llama.cpp/build/bin/llama-server"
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

## CMake Build (Linux Vulkan)
```bash
cmake -S "$LLAMA_SRC" -B "$LLAMA_BUILD" \
    -DGGML_VULKAN=ON \
    -DBUILD_SHARED_LIBS=OFF \
    -G Ninja
cmake --build "$LLAMA_BUILD" --config Release -j"$(nproc)"
```
Windows uses `-DGGML_CUDA=ON` and MSVC toolchain instead of Ninja.

## Pitfalls
- **Missing `AMD_VULKAN_ICD=RADV`:** llama-server will fall back to CPU silently on AMD Linux — always export before launch
- **`BUILD_SHARED_LIBS=ON`:** Causes build failures on NTFS-mounted paths; always set `OFF`
- **Windows env propagation:** Do not use `call common.bat :label` expecting env vars to return — inline logic instead