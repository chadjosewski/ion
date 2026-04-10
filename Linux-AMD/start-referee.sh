#!/usr/bin/env bash
# ============================================================================
# start-referee.sh — Non-interactive CLI launch script for llama-server
#
# Target hardware: ASUS ROG Flow Z13 2025 (Ryzen AI MAX+, Radeon 8060S)
# Target OS:       Fedora 42
# Backend:         llama.cpp with Vulkan (RADV)
#
# Usage: ./start-referee.sh [OPTIONS]
#   -m, --model PATH       Path to GGUF model file (default: auto-detect)
#   -c, --context SIZE     Context window size (default: auto from profile)
#   -ngl, --ngl LAYERS     GPU layers to offload (default: auto from profile)
#   -t, --threads NUM      CPU threads (default: nproc)
#   -p, --port PORT        Server port (default: 8080)
#   --host HOST            Bind address (default: 127.0.0.1)
#   --nano                 Use Nano model instead of Super
#   -h, --help             Show this help
#
# Designed for: direct terminal use, systemd services, automation.
# ============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=common.sh
source "$SCRIPT_DIR/common.sh"

# ──────────────────────────────────────────────────────────────────────
# Defaults
# ──────────────────────────────────────────────────────────────────────
MODEL=""
CTX=""
NGL=""
THREADS="$(nproc)"
HOST="127.0.0.1"
PORT="8080"
NANO_MODE=0

# ──────────────────────────────────────────────────────────────────────
# Parse arguments
# ──────────────────────────────────────────────────────────────────────
usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Options:
  -m, --model PATH       Path to GGUF model file (default: auto-detect)
  -c, --context SIZE     Context window size (default: auto from profile)
  -ngl, --ngl LAYERS     GPU layers to offload (default: auto from profile)
  -t, --threads NUM      CPU threads (default: $(nproc))
  -p, --port PORT        Server port (default: 8080)
  --host HOST            Bind address (default: 127.0.0.1)
  --nano                 Use Nano model instead of Super
  -h, --help             Show this help
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        -m|--model)   MODEL="$2"; shift 2 ;;
        -c|--context) CTX="$2"; shift 2 ;;
        -ngl|--ngl)   NGL="$2"; shift 2 ;;
        -t|--threads) THREADS="$2"; shift 2 ;;
        -p|--port)    PORT="$2"; shift 2 ;;
        --host)       HOST="$2"; shift 2 ;;
        --nano)       NANO_MODE=1; shift ;;
        -h|--help)    usage; exit 0 ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

# ──────────────────────────────────────────────────────────────────────
# Auto-detect model if not specified
# ──────────────────────────────────────────────────────────────────────
if [[ -z "$MODEL" ]]; then
    if [[ "$NANO_MODE" -eq 1 ]]; then
        # Look for Nano model specifically
        MODEL="$(find "$MODEL_DIR" -name "*Nano*" -name "*.gguf" -type f 2>/dev/null | head -n1)" || true
        if [[ -z "$MODEL" ]]; then
            log_error "Nano model not found in $MODEL_DIR"
            log_error "Download it first: ./download-model.sh (choose Nemotron Nano)"
            exit 1
        fi
    else
        # Try last selection
        if [[ -f "$LAST_SELECTION_FILE" ]]; then
            load_last_selection 2>/dev/null || true
            MODEL="${LAST_MODEL_FILE:-}"
        fi

        # Try default preset
        if [[ -z "$MODEL" && -f "$DEFAULT_PRESET_FILE" ]]; then
            default_preset=""
            while IFS='=' read -r key value; do
                [[ "$key" == "DEFAULT_PRESET" ]] && default_preset="$value"
            done < "$DEFAULT_PRESET_FILE"
            if [[ -n "$default_preset" && -f "$PRESET_DIR/${default_preset}.env" ]]; then
                load_env_file "$PRESET_DIR/${default_preset}.env"
                MODEL="${MODEL_FILE:-}"
            fi
        fi

        # Fallback: largest GGUF file
        if [[ -z "$MODEL" ]]; then
            MODEL="$(find "$MODEL_DIR" -name "*.gguf" -type f -printf '%s %p\n' 2>/dev/null | sort -rn | head -n1 | cut -d' ' -f2-)" || true
        fi

        if [[ -z "$MODEL" ]]; then
            log_error "No model found. Specify with -m or run download-model.sh first."
            exit 1
        fi
    fi
fi

if [[ ! -f "$MODEL" ]]; then
    log_error "Model file not found: $MODEL"
    exit 1
fi

# ──────────────────────────────────────────────────────────────────────
# Detect hardware and apply profile
# ──────────────────────────────────────────────────────────────────────
export AMD_VULKAN_ICD=RADV

detect_gpu
detect_system_ram
detect_unified_memory

MODEL_FILE="$MODEL"
detect_model_size "$MODEL_FILE"
apply_runtime_profile

# Apply CLI overrides (after profile sets defaults)
[[ -n "$NGL" ]] && TRY1_NGL="$NGL"
[[ -n "$CTX" ]] && TRY1_CTX="$CTX"
SERVER_HOST="$HOST"
SERVER_PORT="$PORT"

# ──────────────────────────────────────────────────────────────────────
# Validate GPU
# ──────────────────────────────────────────────────────────────────────
if [[ "$GPU_NAME" == "Unknown" ]]; then
    log_warn "No GPU detected via vulkaninfo. Server may run CPU-only."
fi

# Memory warning
free_mem_mb=0
free_mem_mb="$(awk '/MemAvailable/ { printf "%d", $2 / 1024 }' /proc/meminfo 2>/dev/null)" || true
if [[ "$free_mem_mb" -gt 0 && "$free_mem_mb" -lt 71680 ]]; then
    log_warn "Available memory is ${free_mem_mb} MB (below 70 GB). Large models may fail."
fi

# ──────────────────────────────────────────────────────────────────────
# Find server binary
# ──────────────────────────────────────────────────────────────────────
find_binaries || exit 1

if [[ -z "$SERVER_EXE" ]]; then
    log_error "llama-server not found. Run setup.sh first."
    exit 1
fi

# ──────────────────────────────────────────────────────────────────────
# Extract display-friendly model name from filename
# ──────────────────────────────────────────────────────────────────────
MODEL_DISPLAY="$(basename "$MODEL_FILE")"

# ──────────────────────────────────────────────────────────────────────
# Print startup info
# ──────────────────────────────────────────────────────────────────────
cat <<EOF

$(c_cyan)┌─────────────────────────────────────────────────┐$(c_reset)
$(c_cyan)│$(c_reset)  $(c_bold)Llama Manager — Local Server$(c_reset)                      $(c_cyan)│$(c_reset)
$(c_cyan)│$(c_reset)                                                 $(c_cyan)│$(c_reset)
$(c_cyan)│$(c_reset)  Model:    $MODEL_DISPLAY
$(c_cyan)│$(c_reset)  Size:     $MODEL_SIZE_GB GB
$(c_cyan)│$(c_reset)  Backend:  Vulkan (${GPU_DRIVER}) on ${GPU_NAME}
$(c_cyan)│$(c_reset)  Context:  $TRY1_CTX tokens
$(c_cyan)│$(c_reset)  NGL:      $TRY1_NGL
$(c_cyan)│$(c_reset)  Threads:  $THREADS
$(c_cyan)│$(c_reset)  Endpoint: http://${SERVER_HOST}:${SERVER_PORT}
$(c_cyan)│$(c_reset)                                                 $(c_cyan)│$(c_reset)
$(c_cyan)│$(c_reset)  Press Ctrl+C to stop.                          $(c_cyan)│$(c_reset)
$(c_cyan)└─────────────────────────────────────────────────┘$(c_reset)

EOF

# ──────────────────────────────────────────────────────────────────────
# Signal handling
# ──────────────────────────────────────────────────────────────────────
cleanup() {
    echo ""
    log_info "Shutting down llama-server..."
    if [[ -n "${SERVER_PID:-}" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
        kill "$SERVER_PID" 2>/dev/null
        wait "$SERVER_PID" 2>/dev/null || true
    fi
    log_info "Server stopped."
    exit 0
}

trap cleanup SIGINT SIGTERM

# ──────────────────────────────────────────────────────────────────────
# Launch server
# ──────────────────────────────────────────────────────────────────────
"$SERVER_EXE" \
    -m "$MODEL_FILE" \
    -ngl "$TRY1_NGL" \
    -t "$THREADS" \
    -c "$TRY1_CTX" \
    -b 512 \
    --no-mmap \
    -fa on \
    --host "$SERVER_HOST" \
    --port "$SERVER_PORT" &
SERVER_PID=$!

# Wait for server process
wait "$SERVER_PID"
