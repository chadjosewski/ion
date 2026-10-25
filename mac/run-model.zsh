#!/bin/zsh
# ============================================================================
# run-model.zsh — Interactive model runner with auto-detection
#
# Target hardware: MacBook Pro M4 (Apple Silicon, 128 GB unified)
# Target OS:       macOS Sequoia or later
# Framework:       MLX primary, Ollama fallback
#
# Usage: ./run-model.zsh
# ============================================================================
setopt ERR_EXIT PIPE_FAIL

SCRIPT_DIR="${0:A:h}"
source "$SCRIPT_DIR/common.zsh"

start_log run_model
banner "Run Model"

# ──────────────────────────────────────────────────────────────────────
# Detect hardware
# ──────────────────────────────────────────────────────────────────────
detect_chip || exit 1
detect_system_ram
load_last_selection 2>/dev/null

local free_mb
free_mb="$(get_free_memory_mb)"

echo ""
echo "Hardware detected:"
echo "  Chip       : $CHIP_NAME ($CHIP_FAMILY)"
echo "  Memory     : $MEM_TOTAL_GB GB unified ($MEM_BANDWIDTH)"
echo "  Free mem   : $(( free_mb / 1024 )) GB"

# ──────────────────────────────────────────────────────────────────────
# Choose framework
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Choose framework:"
echo "  1) MLX (recommended)"
echo "  2) Ollama"
echo "  3) Auto-detect"
[[ -n "${LAST_FRAMEWORK:-}" ]] && echo "  4) Reuse last ($LAST_FRAMEWORK)"
local fw_choice
read -r "fw_choice?Enter selection: "

local requested_fw=""
case "$fw_choice" in
    1) requested_fw="mlx" ;;
    2) requested_fw="ollama" ;;
    3) detect_framework 2>/dev/null || true; requested_fw="$DETECTED_FRAMEWORK" ;;
    4) [[ -n "${LAST_FRAMEWORK:-}" ]] && requested_fw="$LAST_FRAMEWORK" ;;
esac

if [[ -z "$requested_fw" || "$requested_fw" == "none" ]]; then
    log_error "No framework selected or detected."
    exit 1
fi

DETECTED_FRAMEWORK="$requested_fw"

# ──────────────────────────────────────────────────────────────────────
# Choose model
# ──────────────────────────────────────────────────────────────────────
[[ -d "$MODEL_DIR" ]] || { log_error "Model directory not found: $MODEL_DIR"; exit 1; }

MODEL_FILE=""
local use_last=0

if [[ -n "${LAST_MODEL_FILE:-}" && -e "${LAST_MODEL_FILE:-}" ]]; then
    echo ""
    echo "Last selected model:"
    echo "  $LAST_MODEL_FILE"
    echo "  1) Reuse last selected model"
    echo "  2) Choose a different model"
    local last_choice
    read -r "last_choice?Enter selection [1-2]: "
    if [[ "$last_choice" == "1" ]]; then
        use_last=1
        MODEL_FILE="$LAST_MODEL_FILE"
        SERVER_HOST="${LAST_SERVER_HOST:-$SERVER_HOST}"
        SERVER_PORT="${LAST_SERVER_PORT:-$SERVER_PORT}"
        TRY1_CTX="${LAST_TRY1_CTX:-$TRY1_CTX}"
    fi
fi

if [[ "$use_last" -eq 0 ]]; then
    echo ""
    echo "Available models:"

    local -a model_list=()

    # MLX directories
    for d in "$MODEL_DIR"/*(N/); do
        if [[ -f "$d/config.json" || -f "$d/weights.npz" ]]; then
            model_list+=("$d")
        fi
    done

    # GGUF files
    while IFS= read -r f; do
        [[ -n "$f" ]] && model_list+=("$f")
    done < <(find "$MODEL_DIR" -name "*.gguf" -type f 2>/dev/null)

    if [[ ${#model_list[@]} -eq 0 ]]; then
        log_error "No models found. Run download-model.zsh first."
        exit 1
    fi

    for (( i = 1; i <= ${#model_list[@]}; i++ )); do
        local mtype="mlx"
        [[ "${model_list[$i]}" == *.gguf ]] && mtype="gguf"
        printf "  %d) [%s] %s\n" "$i" "$mtype" "${model_list[$i]}"
    done

    local model_choice
    read -r "model_choice?Enter selection [1-${#model_list[@]}]: "
    if [[ "$model_choice" -lt 1 || "$model_choice" -gt "${#model_list[@]}" ]] 2>/dev/null; then
        log_error "Invalid selection."
        exit 1
    fi
    MODEL_FILE="${model_list[$model_choice]}"

    # Auto-detect format
    if [[ -d "$MODEL_FILE" ]]; then
        MODEL_FORMAT="mlx"
        [[ "$requested_fw" == "ollama" ]] && log_warn "MLX model selected but Ollama framework chosen. Switching to MLX."
        DETECTED_FRAMEWORK="mlx"
    else
        MODEL_FORMAT="gguf"
        [[ "$requested_fw" == "mlx" ]] && { log_warn "GGUF model selected. Switching framework to Ollama/GGUF."; DETECTED_FRAMEWORK="gguf"; }
    fi
fi

# ──────────────────────────────────────────────────────────────────────
# Detect model size and apply profile
# ──────────────────────────────────────────────────────────────────────
detect_model_size "$MODEL_FILE" || exit 1
apply_runtime_profile

echo ""
echo "Selected model : $MODEL_FILE"
echo "Model size     : $MODEL_SIZE_GB GB"
echo "Framework      : $DETECTED_FRAMEWORK"
echo "Context        : $TRY1_CTX"
echo ""

# ──────────────────────────────────────────────────────────────────────
# Launch
# ──────────────────────────────────────────────────────────────────────
launch_server_with_fallbacks "$MODEL_FILE" "$DETECTED_FRAMEWORK" || exit 1

# ──────────────────────────────────────────────────────────────────────
# Write state files
# ──────────────────────────────────────────────────────────────────────
write_runtime_env
write_runtime_json
save_last_selection

echo ""
echo "=========================================="
echo "RUN COMPLETE"
echo "=========================================="
