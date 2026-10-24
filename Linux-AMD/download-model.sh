#!/usr/bin/env bash
# ============================================================================
# download-model.sh — Download GGUF models from Hugging Face
#
# Target hardware: ASUS ROG Flow Z13 2025 (Ryzen AI MAX+, Radeon 8060S)
# Target OS:       Fedora 42
#
# Usage: ./download-model.sh
# ============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=common.sh
source "$SCRIPT_DIR/common.sh"

start_log download_model
banner "Download Model"

# ──────────────────────────────────────────────────────────────────────
# Prerequisites
# ──────────────────────────────────────────────────────────────────────
check_python || exit 1
check_hf || exit 1
ensure_dir "$MODEL_DIR" || exit 1

# ──────────────────────────────────────────────────────────────────────
# Choose model repo
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Choose model repo:"
list_repo_catalog
max_choice=$(( ${#REPO_CATALOG[@]} + 1 ))
read -rp "Enter selection [1-${max_choice}]: " REPO_CHOICE
resolve_repo_choice "$REPO_CHOICE" || { log_error "No valid repo selected."; exit 1; }

# ──────────────────────────────────────────────────────────────────────
# Choose quantization filter
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Choose GGUF include filter:"
list_quant_menu
read -rp "Enter selection [1-8]: " QUANT_CHOICE
resolve_quant_choice "$QUANT_CHOICE" || { log_error "No valid include filter selected."; exit 1; }

MODEL_INCLUDE="$MODEL_PATTERN"

# Build target subdirectory from repo name (owner/name → owner__name)
MODEL_SUBDIR="${MODEL_REPO//\//__}"
TARGET_DIR="$MODEL_DIR/$MODEL_SUBDIR"
ensure_dir "$TARGET_DIR" || exit 1

# ──────────────────────────────────────────────────────────────────────
# Download
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "Repo          : $MODEL_REPO"
echo "Include       : $MODEL_INCLUDE"
echo "Target folder : $TARGET_DIR"
echo ""

# Values are passed via the environment (quoted heredoc) so they are never parsed as Python code
if ! MODEL_REPO="$MODEL_REPO" MODEL_INCLUDE="$MODEL_INCLUDE" TARGET_DIR="$TARGET_DIR" python3 - <<'PYEOF'
import os
from huggingface_hub import snapshot_download
snapshot_download(
    repo_id=os.environ["MODEL_REPO"],
    allow_patterns=[os.environ["MODEL_INCLUDE"]],
    local_dir=os.environ["TARGET_DIR"],
)
PYEOF
then
    log_error "Model download failed."
    exit 1
fi

# Write download metadata
cat > "$TARGET_DIR/download-info.env" <<EOF
MODEL_REPO=$MODEL_REPO
MODEL_INCLUDE=$MODEL_INCLUDE
DOWNLOADED_AT=$(date -Iseconds)
EOF

echo ""
echo "=========================================="
echo "DOWNLOAD COMPLETE"
echo "=========================================="
