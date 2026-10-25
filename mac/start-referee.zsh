#!/bin/zsh
# ============================================================================
# start-referee.zsh — Non-interactive CLI launch script for local LLM server
#
# Target hardware: MacBook Pro M4 (Apple Silicon, 128 GB unified)
# Target OS:       macOS Sequoia or later
# Framework:       MLX primary, Ollama fallback
#
# Usage: ./start-referee.zsh [OPTIONS]
#   -m, --model PATH       Path to model dir (MLX) or file (GGUF)
#   -c, --context SIZE     Context window size (default: auto from profile)
#   -p, --port PORT        Server port (default: 8080)
#   --host HOST            Bind address (default: 127.0.0.1)
#   --nano                 Use Nano model instead of Super
#   --ollama               Force Ollama backend
#   --benchmark            Run a quick benchmark then exit
#   -h, --help             Show this help
#
# Designed for: direct terminal use, LaunchAgent, automation.
# ============================================================================
setopt ERR_EXIT PIPE_FAIL

SCRIPT_DIR="${0:A:h}"
source "$SCRIPT_DIR/common.zsh"

# ──────────────────────────────────────────────────────────────────────
# Defaults
# ──────────────────────────────────────────────────────────────────────
MODEL=""
CTX=""
HOST="127.0.0.1"
PORT="8080"
NANO_MODE=0
FORCE_OLLAMA=0
BENCHMARK_MODE=0

# ──────────────────────────────────────────────────────────────────────
# Parse arguments
# ──────────────────────────────────────────────────────────────────────
usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Options:
  -m, --model PATH       Path to model dir (MLX) or file (GGUF)
  -c, --context SIZE     Context window size (default: auto)
  -p, --port PORT        Server port (default: 8080)
  --host HOST            Bind address (default: 127.0.0.1)
  --nano                 Use Nano model instead of Super
  --ollama               Force Ollama backend
  --benchmark            Run a quick benchmark then exit
  -h, --help             Show this help
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        -m|--model)     MODEL="$2"; shift 2 ;;
        -c|--context)   CTX="$2"; shift 2 ;;
        -p|--port)      PORT="$2"; shift 2 ;;
        --host)         HOST="$2"; shift 2 ;;
        --nano)         NANO_MODE=1; shift ;;
        --ollama)       FORCE_OLLAMA=1; shift ;;
        --benchmark)    BENCHMARK_MODE=1; shift ;;
        -h|--help)      usage; exit 0 ;;
        *)
            echo "Unknown option: $1" >&2
            usage >&2
            exit 1
            ;;
    esac
done

# ──────────────────────────────────────────────────────────────────────
# Detect hardware
# ──────────────────────────────────────────────────────────────────────
detect_chip || exit 1
detect_system_ram

# ──────────────────────────────────────────────────────────────────────
# Auto-detect model if not specified
# ──────────────────────────────────────────────────────────────────────
if [[ -z "$MODEL" ]]; then
    if [[ "$NANO_MODE" -eq 1 ]]; then
        MODEL="$(find_nano_model)" || true
        if [[ -z "$MODEL" ]]; then
            log_error "Nano model not found in $MODEL_DIR"
            log_error "Download it: ./download-model.zsh (choose Nemotron Nano)"
            exit 1
        fi
    else
        # Try last selection
        if [[ -f "$LAST_SELECTION_FILE" ]]; then
            load_last_selection 2>/dev/null
            MODEL="${LAST_MODEL_FILE:-}"
        fi

        # Try default preset
        if [[ -z "$MODEL" && -f "$DEFAULT_PRESET_FILE" ]]; then
            local default_preset=""
            while IFS='=' read -r key value; do
                [[ "$key" == "DEFAULT_PRESET" ]] && default_preset="$value"
            done < "$DEFAULT_PRESET_FILE"
            if [[ -n "$default_preset" && -f "$PRESET_DIR/${default_preset}.env" ]]; then
                load_env_file "$PRESET_DIR/${default_preset}.env"
                MODEL="${MODEL_FILE:-}"
            fi
        fi

        # Fallback: find best MLX model, then GGUF
        if [[ -z "$MODEL" ]]; then
            MODEL="$(find_mlx_model)" || true
        fi
        if [[ -z "$MODEL" ]]; then
            MODEL="$(find_gguf_model)" || true
        fi

        if [[ -z "$MODEL" ]]; then
            log_error "No model found. Specify with -m or run download-model.zsh first."
            exit 1
        fi
    fi
fi

if [[ ! -e "$MODEL" ]]; then
    log_error "Model not found: $MODEL"
    exit 1
fi

# Determine framework from model type
local framework="mlx"
if [[ "$FORCE_OLLAMA" -eq 1 ]]; then
    framework="ollama"
elif [[ -f "$MODEL" && "$MODEL" == *.gguf ]]; then
    framework="gguf"
elif [[ -d "$MODEL" ]]; then
    framework="mlx"
fi

DETECTED_FRAMEWORK="$framework"
MODEL_FILE="$MODEL"

# ──────────────────────────────────────────────────────────────────────
# Apply runtime profile
# ──────────────────────────────────────────────────────────────────────
detect_model_size "$MODEL_FILE"
apply_runtime_profile

# Apply CLI overrides
[[ -n "$CTX" ]] && TRY1_CTX="$CTX"
SERVER_HOST="$HOST"
SERVER_PORT="$PORT"

# ──────────────────────────────────────────────────────────────────────
# Pre-flight checks
# ──────────────────────────────────────────────────────────────────────
local free_mb
free_mb="$(get_free_memory_mb)"
local free_gb=$(( free_mb / 1024 ))

if [[ "$NANO_MODE" -eq 0 && "$free_gb" -lt 70 ]]; then
    log_warn "Available memory is ${free_gb} GB (below 70 GB). Large models may be slow or fail."
elif [[ "$NANO_MODE" -eq 1 && "$free_gb" -lt 16 ]]; then
    log_warn "Available memory is ${free_gb} GB (below 16 GB for Nano)."
fi

check_memory_pressure 2>/dev/null || true

# Check if port is in use
if lsof -i ":$PORT" &>/dev/null; then
    log_warn "Port $PORT is already in use."
    local existing_pid
    existing_pid="$(lsof -ti ":$PORT" 2>/dev/null | head -n1)"
    if [[ -n "$existing_pid" ]]; then
        echo "  PID $existing_pid is using port $PORT."
        if confirm_yes_no "Kill existing process?"; then
            kill "$existing_pid" 2>/dev/null
            sleep 1
        else
            log_error "Port $PORT in use. Choose a different port with --port."
            exit 1
        fi
    fi
fi

# ──────────────────────────────────────────────────────────────────────
# Activate venv for MLX
# ──────────────────────────────────────────────────────────────────────
if [[ "$framework" == "mlx" ]]; then
    activate_venv || exit 1
fi

# ──────────────────────────────────────────────────────────────────────
# Benchmark mode
# ──────────────────────────────────────────────────────────────────────
if [[ "$BENCHMARK_MODE" -eq 1 ]]; then
    banner "Benchmark"
    if [[ "$framework" == "mlx" ]]; then
        log_info "Running MLX benchmark (512 prompt tokens, 128 gen tokens)..."
        if command -v mlx_lm.benchmark &>/dev/null; then
            mlx_lm.benchmark --model "$MODEL_FILE" -p 512 -g 128
        else
            # Fallback: use generate with timing
            log_info "mlx_lm.benchmark not found, using generate..."
            mlx_lm.generate \
                --model "$MODEL_FILE" \
                --prompt "Describe the complete history of interstellar travel in the Third Imperium, covering all major events from the founding to the present day." \
                --max-tokens 128
        fi
    else
        log_warn "Benchmark mode only supported with MLX framework."
    fi
    exit 0
fi

# ──────────────────────────────────────────────────────────────────────
# Extract display-friendly model name
# ──────────────────────────────────────────────────────────────────────
local model_display
if [[ -d "$MODEL_FILE" ]]; then
    model_display="${MODEL_FILE:t}"
else
    model_display="${MODEL_FILE:t}"
fi

# Estimate speed based on chip
local est_speed="Unknown"
case "$CHIP_FAMILY" in
    "M4 Ultra"*) est_speed="~20-35 tok/s" ;;
    "M4 Max"*)   est_speed="~12-25 tok/s" ;;
    "M4 Pro"*)   est_speed="~8-15 tok/s" ;;
    "M4"*)       est_speed="~5-10 tok/s" ;;
    *)           est_speed="~10-20 tok/s" ;;
esac
# Nano is much faster
if [[ "$NANO_MODE" -eq 1 ]]; then
    case "$CHIP_FAMILY" in
        "M4 Ultra"*) est_speed="~100-120 tok/s" ;;
        "M4 Max"*)   est_speed="~60-80 tok/s" ;;
        "M4 Pro"*)   est_speed="~40-60 tok/s" ;;
        *)           est_speed="~30-50 tok/s" ;;
    esac
fi

# ──────────────────────────────────────────────────────────────────────
# Print startup banner
# ──────────────────────────────────────────────────────────────────────
cat <<EOF

$(c_cyan)+-------------------------------------------------+$(c_reset)
$(c_cyan)|$(c_reset)  $(c_bold)Llama Manager — Local Server (Mac)$(c_reset)              $(c_cyan)|$(c_reset)
$(c_cyan)|$(c_reset)                                                 $(c_cyan)|$(c_reset)
$(c_cyan)|$(c_reset)  Chip:     $CHIP_NAME (${MEM_TOTAL_GB} GB)
$(c_cyan)|$(c_reset)  Model:    $model_display
$(c_cyan)|$(c_reset)  Size:     $MODEL_SIZE_GB GB
$(c_cyan)|$(c_reset)  Backend:  ${framework} on ${CHIP_FAMILY}
$(c_cyan)|$(c_reset)  Context:  $TRY1_CTX tokens
$(c_cyan)|$(c_reset)  Endpoint: http://${SERVER_HOST}:${SERVER_PORT}
$(c_cyan)|$(c_reset)                                                 $(c_cyan)|$(c_reset)
$(c_cyan)|$(c_reset)  Free mem: ${free_gb} GB
$(c_cyan)|$(c_reset)  Est speed: $est_speed
$(c_cyan)|$(c_reset)                                                 $(c_cyan)|$(c_reset)
$(c_cyan)|$(c_reset)  Press Ctrl+C to stop.                          $(c_cyan)|$(c_reset)
$(c_cyan)+-------------------------------------------------+$(c_reset)

EOF

# ──────────────────────────────────────────────────────────────────────
# Signal handling
# ──────────────────────────────────────────────────────────────────────
cleanup() {
    echo ""
    log_info "Shutting down server..."
    if [[ -n "${SERVER_PID:-}" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
        kill "$SERVER_PID" 2>/dev/null
        wait "$SERVER_PID" 2>/dev/null || true
    fi
    log_info "Server stopped."
    exit 0
}

trap cleanup INT TERM

# ──────────────────────────────────────────────────────────────────────
# Launch server
# ──────────────────────────────────────────────────────────────────────
case "$framework" in
    mlx)
        mlx_lm.server \
            --model "$MODEL_FILE" \
            --port "$SERVER_PORT" \
            --host "$SERVER_HOST" &
        SERVER_PID=$!
        log_info "MLX server started (PID $SERVER_PID)"
        wait "$SERVER_PID"
        ;;
    ollama)
        ollama serve &>/dev/null &
        SERVER_PID=$!
        log_info "Ollama server started (PID $SERVER_PID)"
        # Wait for ready
        local deadline=15 elapsed=0
        while [[ "$elapsed" -lt "$deadline" ]]; do
            curl -sf "http://localhost:11434/v1/models" &>/dev/null && break
            sleep 1
            elapsed=$(( elapsed + 1 ))
        done
        log_info "Ollama serving on http://localhost:11434"
        wait "$SERVER_PID"
        ;;
    gguf)
        log_warn "GGUF without llama-server — attempting Ollama fallback."
        if check_ollama 2>/dev/null; then
            launch_ollama_server || exit 1
            wait "$SERVER_PID"
        else
            log_error "No server available for GGUF models. Install Ollama: brew install ollama"
            exit 1
        fi
        ;;
esac
