#!/usr/bin/env bash
# ============================================================================
# run-model.sh — Interactive model runner with auto-detection and fallback
#
# Target hardware: ASUS ROG Flow Z13 2025 (Ryzen AI MAX+, Radeon 8060S)
# Target OS:       Fedora 42
# Backend:         llama.cpp with Vulkan (RADV)
#
# Usage: ./run-model.sh
# ============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=common.sh
source "$SCRIPT_DIR/common.sh"

start_log run_model
banner "Run Model"

# ──────────────────────────────────────────────────────────────────────
# Detect hardware
# ──────────────────────────────────────────────────────────────────────
find_binaries || exit 1
detect_gpu
detect_system_ram
detect_unified_memory
load_last_selection 2>/dev/null || true

echo ""
echo "Hardware detected:"
echo "  GPU        : $GPU_NAME"
echo "  Driver     : $GPU_DRIVER ($GPU_DRIVER_INFO)"
echo "  Arch       : $GPU_ARCH"
echo "  System RAM : $SYS_RAM_MB MB"
[[ "$UNIFIED_MEM" -eq 1 ]] && echo "  Memory     : Unified (shared GPU/CPU)"

# ──────────────────────────────────────────────────────────────────────
# Choose run mode
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Choose run mode:"
echo "  1) Auto"
echo "  2) Force server"
echo "  3) Force CLI"
[[ -n "${LAST_RUN_MODE:-}" ]] && echo "  4) Reuse last run mode ($LAST_RUN_MODE)"
read -rp "Enter selection: " MODE_CHOICE

REQUESTED_MODE=""
case "$MODE_CHOICE" in
    1) REQUESTED_MODE="auto" ;;
    2) REQUESTED_MODE="server" ;;
    3) REQUESTED_MODE="cli" ;;
    4) [[ -n "${LAST_RUN_MODE:-}" ]] && REQUESTED_MODE="$LAST_RUN_MODE" ;;
esac

if [[ -z "$REQUESTED_MODE" ]]; then
    log_error "Invalid mode selection."
    exit 1
fi

# ──────────────────────────────────────────────────────────────────────
# Choose model
# ──────────────────────────────────────────────────────────────────────
if [[ ! -d "$MODEL_DIR" ]]; then
    log_error "Model directory not found: $MODEL_DIR"
    exit 1
fi

USE_LAST_MODEL=0
MODEL_FILE="${MODEL_FILE:-}"

if [[ -n "${LAST_MODEL_FILE:-}" && -f "${LAST_MODEL_FILE:-}" ]]; then
    echo ""
    echo "Last selected model:"
    echo "  $LAST_MODEL_FILE"
    echo "  1) Reuse last selected model"
    echo "  2) Choose a different model"
    read -rp "Enter selection [1-2]: " LAST_MODEL_CHOICE
    if [[ "$LAST_MODEL_CHOICE" == "1" ]]; then
        USE_LAST_MODEL=1
        MODEL_FILE="$LAST_MODEL_FILE"
        TRY1_NGL="${LAST_TRY1_NGL:-$TRY1_NGL}"
        TRY1_CTX="${LAST_TRY1_CTX:-$TRY1_CTX}"
        SERVER_HOST="${LAST_SERVER_HOST:-$SERVER_HOST}"
        SERVER_PORT="${LAST_SERVER_PORT:-$SERVER_PORT}"
    fi
fi

if [[ "$USE_LAST_MODEL" -eq 0 ]]; then
    echo ""
    echo "Available GGUF files:"

    declare -a GGUF_LIST=()
    while IFS= read -r -d '' f; do
        bname="$(basename "$f")"
        # For split GGUFs (e.g. model-00002-of-00004.gguf), skip all but the first shard
        if [[ "$bname" =~ -([0-9]+)-of-[0-9]+\.gguf$ ]]; then
            (( 10#${BASH_REMATCH[1]} == 1 )) || continue
        fi
        GGUF_LIST+=("$f")
    done < <(find -H "$MODEL_DIR" -name "*.gguf" -type f -print0 2>/dev/null | sort -z)

    if [[ ${#GGUF_LIST[@]} -eq 0 ]]; then
        log_error "No GGUF files found."
        exit 1
    fi

    gguf_idx=0
    for f in "${GGUF_LIST[@]}"; do
        gguf_idx=$(( gguf_idx + 1 ))
        printf "  %d) %s\n" "$gguf_idx" "$f"
    done

    read -rp "Enter selection [1-${#GGUF_LIST[@]}]: " MODEL_CHOICE
    model_idx=$(( MODEL_CHOICE - 1 ))
    if [[ "$model_idx" -lt 0 || "$model_idx" -ge "${#GGUF_LIST[@]}" ]]; then
        log_error "Invalid model selection."
        exit 1
    fi
    MODEL_FILE="${GGUF_LIST[$model_idx]}"
fi

# ──────────────────────────────────────────────────────────────────────
# Detect model size and apply runtime profile
# ──────────────────────────────────────────────────────────────────────
detect_model_size "$MODEL_FILE" || exit 1
apply_runtime_profile

# ──────────────────────────────────────────────────────────────────────
# Determine final run mode (auto logic)
# ──────────────────────────────────────────────────────────────────────
RUN_MODE="server"

case "$REQUESTED_MODE" in
    server) RUN_MODE="server" ;;
    cli)    RUN_MODE="cli" ;;
    auto)
        model_size_int="${MODEL_SIZE_GB%%.*}"
        [[ -z "$model_size_int" || "$model_size_int" -eq 0 ]] && model_size_int=1

        min_server_mb=$(( model_size_int * 2200 ))
        min_cli_mb=$(( model_size_int * 1600 ))

        if [[ "$SYS_RAM_MB" -lt "$min_cli_mb" ]]; then
            RUN_MODE="cli"
        elif [[ "$SYS_RAM_MB" -lt "$min_server_mb" ]]; then
            RUN_MODE="cli"
        elif [[ "$GPU_VRAM_MB" -eq 0 && "$UNIFIED_MEM" -eq 0 && "$SYS_RAM_MB" -lt 65536 ]]; then
            RUN_MODE="cli"
        fi
        ;;
esac

# ──────────────────────────────────────────────────────────────────────
# Launch
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Selected model : $MODEL_FILE"
echo "Model size GB  : $MODEL_SIZE_GB"
echo "Run mode       : $RUN_MODE"
echo "NGL            : $TRY1_NGL"
echo "Context        : $TRY1_CTX"
echo ""

if [[ "$RUN_MODE" == "server" ]]; then
    launch_server_with_fallbacks || exit 1
else
    launch_cli || exit 1
fi

# ──────────────────────────────────────────────────────────────────────
# Write state files
# ──────────────────────────────────────────────────────────────────────
write_runtime_env
write_runtime_json
write_run_script
save_last_selection

echo ""
echo "=========================================="
echo "RUN COMPLETE"
echo "=========================================="
