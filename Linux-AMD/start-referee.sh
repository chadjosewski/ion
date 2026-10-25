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
#   --benchmark            Run a quick llama-bench benchmark then exit
#   --stop                 Stop the servers Llama Manager started, then exit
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
BENCHMARK_MODE=0
STOP_MODE=0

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
  --benchmark            Run a quick llama-bench benchmark then exit
  --stop                 Stop the servers Llama Manager started, also one still
                         loading (its systemd unit and pidfile; never Herd's
                         server), then exit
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
        --benchmark)  BENCHMARK_MODE=1; shift ;;
        --stop)       STOP_MODE=1; shift ;;
        -h|--help)    usage; exit 0 ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

# ──────────────────────────────────────────────────────────────────────
# Stop mode (referee-stop): the TUI's own servers only
# ──────────────────────────────────────────────────────────────────────
if [[ "$STOP_MODE" -eq 1 ]]; then
    if stop_tui_server; then
        exit 0
    fi
    exit 1
fi

# ──────────────────────────────────────────────────────────────────────
# Auto-detect model if not specified. A split model is picked by its
# first shard (-00001-of-N), which is the file llama.cpp has to load.
# ──────────────────────────────────────────────────────────────────────
if [[ -z "$MODEL" ]]; then
    if [[ "$NANO_MODE" -eq 1 ]]; then
        # Look for Nano model specifically
        while IFS= read -r -d '' f; do
            if is_gguf_entry_file "$f"; then
                MODEL="$f"
                break
            fi
        done < <(find -H "$MODEL_DIR" -name "*Nano*" -name "*.gguf" -type f -print0 2>/dev/null | sort -z)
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

        # Fallback: largest model (a split set counts with all of its shards)
        if [[ -z "$MODEL" ]]; then
            largest_bytes=0
            while IFS= read -r -d '' f; do
                is_gguf_entry_file "$f" || continue
                detect_model_size "$f" || continue
                if [[ "$MODEL_SIZE_BYTES" -gt "$largest_bytes" ]]; then
                    largest_bytes="$MODEL_SIZE_BYTES"
                    MODEL="$f"
                fi
            done < <(find -H "$MODEL_DIR" -name "*.gguf" -type f -print0 2>/dev/null | sort -z)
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

# ──────────────────────────────────────────────────────────────────────
# Pre-flight checks
# ──────────────────────────────────────────────────────────────────────
free_mb="$(get_free_memory_mb)"
free_gb=$(( free_mb / 1024 ))

if [[ "$NANO_MODE" -eq 0 && "$free_gb" -lt 70 ]]; then
    log_warn "Available memory is ${free_gb} GB (below 70 GB). Large models may be slow or fail."
elif [[ "$NANO_MODE" -eq 1 && "$free_gb" -lt 16 ]]; then
    log_warn "Available memory is ${free_gb} GB (below 16 GB for Nano)."
fi

check_memory_pressure || true

# ──────────────────────────────────────────────────────────────────────
# Find binaries
# ──────────────────────────────────────────────────────────────────────
find_binaries || exit 1

# ──────────────────────────────────────────────────────────────────────
# Benchmark mode
# ──────────────────────────────────────────────────────────────────────
if [[ "$BENCHMARK_MODE" -eq 1 ]]; then
    banner "Benchmark"
    if [[ -z "$BENCH_EXE" ]]; then
        log_error "llama-bench not found. Run setup.sh to rebuild llama.cpp."
        exit 1
    fi
    # -lm none on current builds, -mmp 0 on builds older than b10105
    probe_bench_flags
    log_info "Running llama-bench (512 prompt tokens, 128 gen tokens)..."
    "$BENCH_EXE" -m "$MODEL_FILE" -p 512 -n 128 -ngl "$TRY1_NGL" -t "$THREADS" -fa 1 \
        ${BENCH_LOAD_ARGS[@]+"${BENCH_LOAD_ARGS[@]}"}
    exit 0
fi

if [[ -z "$SERVER_EXE" ]]; then
    log_error "llama-server not found. Run setup.sh first."
    exit 1
fi

# Check if port is in use
if port_in_use "$SERVER_PORT"; then
    log_warn "Port $SERVER_PORT is already in use."
    existing_pid="$(ss -ltnpH "( sport = :$SERVER_PORT )" 2>/dev/null | grep -o 'pid=[0-9]*' | head -n1 | cut -d= -f2)" || true
    if [[ -n "$existing_pid" ]]; then
        existing_name="$(cat "/proc/$existing_pid/comm" 2>/dev/null)" || existing_name="unknown"
        echo "  PID $existing_pid ($existing_name) is using port $SERVER_PORT."
        if confirm_yes_no "Kill existing process?"; then
            kill "$existing_pid" 2>/dev/null || true
            # Relaunch only once the port is actually free (a large model can take a while to unload)
            if ! wait_for_port_free "$SERVER_PORT" 30; then
                log_error "Port $SERVER_PORT is still in use 30 s after stopping PID $existing_pid."
                exit 1
            fi
            log_info "Port $SERVER_PORT is free."
        else
            log_error "Port $SERVER_PORT in use. Choose a different port with --port."
            exit 1
        fi
    else
        log_error "Port $SERVER_PORT in use. Choose a different port with --port."
        exit 1
    fi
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
        kill "$SERVER_PID" 2>/dev/null || true
        wait "$SERVER_PID" 2>/dev/null || true
    fi
    [[ -n "${TAIL_PID:-}" ]] && kill "$TAIL_PID" 2>/dev/null || true
    # Only this launcher's line: the pidfile may also list another launcher's server
    [[ -z "${SERVER_PID:-}" ]] || remove_server_pid "$SERVER_PID"
    log_info "Server stopped."
    exit 0
}

trap cleanup SIGINT SIGTERM

# ──────────────────────────────────────────────────────────────────────
# Launch server (polls /health, retries with smaller profiles on failure)
# ──────────────────────────────────────────────────────────────────────
OPEN_BROWSER=0
ensure_dir "$LOG_DIR"
SERVER_LOG_FILE="$LOG_DIR/llama-server_$(timestamp).log"
SERVER_EXTRA_ARGS=(-t "$THREADS" -b 512)

# Status 2: --stop ended the server while it loaded, which is not a failure
launch_status=0
launch_server_with_fallbacks || launch_status=$?
[[ "$launch_status" -ne 2 ]] || exit 0
[[ "$launch_status" -eq 0 ]] || exit 1

# Stream server output (kept in SERVER_LOG_FILE) to the terminal / journal
tail -n +1 -F "$SERVER_LOG_FILE" 2>/dev/null &
TAIL_PID=$!

# Wait for server process; propagate its exit status (systemd Restart=on-failure)
server_status=0
wait "$SERVER_PID" || server_status=$?
kill "$TAIL_PID" 2>/dev/null || true
remove_server_pid "$SERVER_PID"
exit "$server_status"
