# llama.cpp Workflows

## When to use
Referencing these workflows when implementing or debugging the full setup → download → run flow for Linux-AMD or Windows-Nvidia platforms.

## Setup Flow (Linux)
1. `setup.sh` offers one kernel parameter, `ttm.pages_limit` (via `grubby`), when the limit in effect (`/sys/module/ttm/parameters/pages_limit`) is still the default of about half of RAM. It adds nothing else: no `ttm.page_pool_size`, `amdgpu.sg_display=0` or `amdgpu.noretry=0`
2. Installs the build dependencies via `dnf`, including `vulkan-tools`, `cmake`, `ninja-build`, `python3-pip` and `spirv-headers-devel` (required by the Vulkan backend since 2026-05); the `.deps-installed-v3` flag file skips this step on later runs
3. Clones llama.cpp into `Linux-AMD/llama.cpp/` if not present (otherwise pulls master)
4. Runs CMake with `-DGGML_VULKAN=ON -DBUILD_SHARED_LIBS=OFF -G Ninja` into `Linux-AMD/build/`
5. Doctor (option 7) verifies `llama-server` binary exists and GPU is detected

## Model Download → Run Flow
1. `download-model.sh` fetches GGUF files into `MODEL_DIR` with the `huggingface_hub` Python API (`snapshot_download`); `download-model.bat` runs its CLI (`python -m huggingface_hub.cli download`)
2. `run-model.sh/bat` lists the `.gguf` files under `MODEL_DIR` (`find` / `dir /s`; `run-model.sh` shows a split model by its first shard only). `model-inventory.csv` is only an export (Inventory → Export; header `Index,SizeGB,Modified,Path` on Linux; Windows' `"Index","Mark","SizeGB","Modified","Path","Bytes"` export is in a `common.bat` label that is never reached) and is never read
3. User selects model; `apply_runtime_profile` sets the `TRY1`–`TRY5` `-ngl`/`-c` profiles from GPU memory and model size
4. `llama-server` launched with resolved flags; server ready at `http://127.0.0.1:8080` (Linux; `run-model.bat` does neither step 3 nor 4, since its `call common.bat :apply_runtime_profile` and `:launch_server_with_fallbacks` lines never reach the labels)

## Non-Interactive Launch (start-referee)
```bash
# Parse flags, then launch
while [[ $# -gt 0 ]]; do
    case "$1" in
        -ngl|--ngl)   NGL="$2"; shift 2 ;;
        -c|--context) CTX="$2"; shift 2 ;;
        -m|--model)   MODEL="$2"; shift 2 ;;
        -p|--port)    PORT="$2"; shift 2 ;;
        --host)       HOST="$2"; shift 2 ;;
        *)            echo "Unknown option: $1" >&2; usage >&2; exit 1 ;;
    esac
done
# Without -m: last selection, then the default preset (default-preset.env names it), then the largest GGUF
[[ -n "$MODEL" ]] || { load_last_selection; MODEL="${LAST_MODEL_FILE:-}"; }
```

## Pitfalls
- **Override order:** CLI flags must override preset values — the preset (read with `load_env_file`) only supplies the model; `-c`/`-ngl` are applied after `apply_runtime_profile`, and `--host`/`--port` always replace the preset's values
- **No fixed GPU layer default:** `apply_runtime_profile` uses `-ngl 999` (all layers) only where memory allows it (unified headroom of 48 GB or more, or a first try on more than 12 GB of VRAM); other tiers start at 120 or 80 (unified), 20 or 40 (up to 8 / 12 GB VRAM) and 80 without a VRAM reading, and a preset without `TRY1_NGL` gets 80. Use `-ngl 0` for CPU-only testing
- **Windows path quoting:** Always quote `%MODEL_FILE%` in batch — paths with spaces will break the command without quotes