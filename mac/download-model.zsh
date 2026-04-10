#!/bin/zsh
# ============================================================================
# download-model.zsh — Download MLX or GGUF models from Hugging Face
#
# Target hardware: MacBook Pro M4 (Apple Silicon, 128 GB unified)
# Target OS:       macOS Sequoia or later
# Framework:       MLX primary, GGUF/Ollama fallback
#
# Usage: ./download-model.zsh
# ============================================================================
setopt ERR_EXIT PIPE_FAIL

SCRIPT_DIR="${0:A:h}"
source "$SCRIPT_DIR/common.zsh"

start_log download_model
banner "Download Model"

# ──────────────────────────────────────────────────────────────────────
# Prerequisites
# ──────────────────────────────────────────────────────────────────────
activate_venv || { log_error "Run setup.zsh first to create the virtual environment."; exit 1; }
ensure_dir "$MODEL_DIR" || exit 1

if ! check_hf_auth; then
    log_warn "Not logged in to Hugging Face."
    echo ""
    echo "  Gated models (including Nemotron Super) require authentication."
    echo "  You will also need to accept the model license on huggingface.co."
    echo ""
    if confirm_yes_no "Log in now?"; then
        python3 -c "from huggingface_hub import login; login()"
        if ! check_hf_auth; then
            log_error "Login failed or was skipped. Re-run this script to try again."
            exit 1
        fi
        log_info "Logged in successfully."
    else
        log_error "Cannot download gated models without logging in."
        exit 1
    fi
fi

# ──────────────────────────────────────────────────────────────────────
# Choose format
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Choose model format:"
echo "  1) MLX (recommended for Apple Silicon — fastest)"
echo "  2) GGUF (for Ollama or llama.cpp)"
local format_choice
read -r "format_choice?Enter selection [1-2]: "

local repo_format="mlx"
[[ "$format_choice" == "2" ]] && repo_format="gguf"

# ──────────────────────────────────────────────────────────────────────
# Choose model repo
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Choose model repo ($repo_format):"
list_repo_catalog "$repo_format"
local catalog_size
if [[ "$repo_format" == "mlx" ]]; then
    catalog_size=${#REPO_CATALOG_MLX[@]}
else
    catalog_size=${#REPO_CATALOG_GGUF[@]}
fi
local max_choice=$(( catalog_size + 1 ))
local repo_choice
read -r "repo_choice?Enter selection [1-${max_choice}]: "
resolve_repo_choice "$repo_choice" "$repo_format" || { log_error "No valid repo selected."; exit 1; }

# ──────────────────────────────────────────────────────────────────────
# Build target directory
# ──────────────────────────────────────────────────────────────────────
local model_subdir="${MODEL_REPO//\//__}"
local target_dir="$MODEL_DIR/$model_subdir"

# Check if already downloaded
if [[ -d "$target_dir" ]] && [[ -n "$(ls -A "$target_dir" 2>/dev/null)" ]]; then
    log_info "Model directory already exists and is non-empty: $target_dir"
    if ! confirm_yes_no "Re-download / update?"; then
        log_info "Skipping download."
        exit 0
    fi
fi

ensure_dir "$target_dir" || exit 1

# ──────────────────────────────────────────────────────────────────────
# Handle GGUF quantization filter
# ──────────────────────────────────────────────────────────────────────
local include_filter=""
if [[ "$repo_format" == "gguf" ]]; then
    echo ""
    echo "Choose GGUF quantization:"
    list_format_menu
    local quant_choice
    read -r "quant_choice?Enter selection [1-8]: "
    resolve_format_choice "$quant_choice" || { log_error "Invalid selection."; exit 1; }
    include_filter="$MODEL_PATTERN"
fi

# ──────────────────────────────────────────────────────────────────────
# Download
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Repo          : $MODEL_REPO"
echo "Format        : $repo_format"
[[ -n "$include_filter" ]] && echo "Include       : $include_filter"
echo "Target folder : $target_dir"
echo ""

if [[ -n "$include_filter" ]]; then
    python3 - <<PYEOF || { log_error "Model download failed."; exit 1; }
from huggingface_hub import snapshot_download
snapshot_download(
    repo_id="$MODEL_REPO",
    allow_patterns=["$include_filter"],
    local_dir="$target_dir",
)
PYEOF
else
    python3 - <<PYEOF || { log_error "Model download failed."; exit 1; }
from huggingface_hub import snapshot_download
snapshot_download(
    repo_id="$MODEL_REPO",
    local_dir="$target_dir",
)
PYEOF
fi

# Write download metadata
cat > "$target_dir/download-info.env" <<EOF
MODEL_REPO=$MODEL_REPO
MODEL_FORMAT=$repo_format
INCLUDE_FILTER=${include_filter:-all}
DOWNLOADED_AT=$(date -Iseconds)
EOF

# ──────────────────────────────────────────────────────────────────────
# Verify
# ──────────────────────────────────────────────────────────────────────
banner "Verify Download"

if [[ "$repo_format" == "mlx" ]]; then
    if [[ -f "$target_dir/config.json" ]]; then
        log_info "MLX model verified (config.json present)."
    else
        log_warn "config.json not found — model may be incomplete or in a different format."
    fi
elif [[ "$repo_format" == "gguf" ]]; then
    local gguf_count
    gguf_count="$(find "$target_dir" -name "*.gguf" -type f 2>/dev/null | wc -l | tr -d ' ')"
    if [[ "$gguf_count" -gt 0 ]]; then
        log_info "GGUF files found: $gguf_count"
    else
        log_warn "No GGUF files found in $target_dir"
    fi
fi

# ──────────────────────────────────────────────────────────────────────
# Optional: smoke test for MLX models
# ──────────────────────────────────────────────────────────────────────
if [[ "$repo_format" == "mlx" && -f "$target_dir/config.json" ]]; then
    echo ""
    if confirm_yes_no "Run a quick smoke test? (generates ~50 tokens)"; then
        log_info "Running smoke test..."
        mlx_lm.generate \
            --model "$target_dir" \
            --prompt "You are a helpful assistant. Say hello in one sentence." \
            --max-tokens 50 2>&1 || log_warn "Smoke test failed (non-fatal)."
    fi
fi

echo ""
echo "=========================================="
echo "DOWNLOAD COMPLETE"
echo "=========================================="
