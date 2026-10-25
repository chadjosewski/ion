#!/bin/zsh
# ============================================================================
# common.zsh — Shared function library for Llama Manager (macOS / Apple Silicon)
#
# Target hardware: MacBook Pro M4 Max / M4 Ultra, 128 GB unified memory
# Target OS:       macOS Sequoia or later
# Framework:       MLX (mlx-lm) primary, Ollama fallback
#
# Usage: source this file from other scripts; do not execute directly.
# ============================================================================

# Guard against direct execution
if [[ "${ZSH_EVAL_CONTEXT}" != *:file* ]]; then
    echo "ERROR: common.zsh must be sourced, not executed directly."
    exit 1
fi

# ============================================================================
# Section A: Constants and defaults
# ============================================================================

SCRIPT_DIR="${0:A:h}"

# Ensure Homebrew and standard system paths are available in all subprocess contexts
export PATH="/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:$PATH"

BUILD_DIR="${BUILD_DIR:-build}"
MODEL_DIR="${MODEL_DIR:-$HOME/models}"
PRESET_DIR="${PRESET_DIR:-presets}"
LOG_DIR="${LOG_DIR:-logs}"
LAST_SELECTION_FILE="${LAST_SELECTION_FILE:-last-selection.env}"
DEFAULT_PRESET_FILE="${DEFAULT_PRESET_FILE:-default-preset.env}"
INVENTORY_CSV="${INVENTORY_CSV:-model-inventory.csv}"
SERVER_HOST="${SERVER_HOST:-127.0.0.1}"
SERVER_PORT="${SERVER_PORT:-8080}"
OPEN_BROWSER="${OPEN_BROWSER:-1}"
ENABLE_LOGGING="${ENABLE_LOGGING:-1}"
VENV_DIR="${VENV_DIR:-$HOME/traveller-referee-env}"

# Flag files for idempotent setup
BREW_FLAG_FILE="${SCRIPT_DIR}/.brew-installed"
DEPS_FLAG_FILE="${SCRIPT_DIR}/.deps-installed"
VENV_FLAG_FILE="${SCRIPT_DIR}/.venv-created"

# ============================================================================
# Section B: Colors and logging
# ============================================================================

_HAS_COLOR=0
[[ -t 1 ]] && _HAS_COLOR=1

c_green()  { (( _HAS_COLOR )) && printf '\033[0;32m'; }
c_yellow() { (( _HAS_COLOR )) && printf '\033[0;33m'; }
c_red()    { (( _HAS_COLOR )) && printf '\033[0;31m'; }
c_cyan()   { (( _HAS_COLOR )) && printf '\033[0;36m'; }
c_bold()   { (( _HAS_COLOR )) && printf '\033[1m'; }
c_reset()  { (( _HAS_COLOR )) && printf '\033[0m'; }

# The LOG_FILE test is written "[[ -z ]] || ..." so a helper still returns 0 when
# logging is off; "[[ -n ]] && ..." would return 1 and stop an ERR_EXIT caller.
log_info() {
    printf "%s[INFO]%s %s\n" "$(c_green)" "$(c_reset)" "$*"
    [[ -z "${LOG_FILE:-}" ]] || printf "[INFO] %s\n" "$*" >> "$LOG_FILE"
}

log_warn() {
    printf "%s[WARN]%s %s\n" "$(c_yellow)" "$(c_reset)" "$*" >&2
    [[ -z "${LOG_FILE:-}" ]] || printf "[WARN] %s\n" "$*" >> "$LOG_FILE"
}

log_error() {
    printf "%s[ERROR]%s %s\n" "$(c_red)" "$(c_reset)" "$*" >&2
    [[ -z "${LOG_FILE:-}" ]] || printf "[ERROR] %s\n" "$*" >> "$LOG_FILE"
}

timestamp() {
    date +'%Y%m%d_%H%M%S'
}

start_log() {
    local label="${1:-session}"
    if [[ "$ENABLE_LOGGING" != "1" ]]; then
        LOG_FILE=""
        return 0
    fi
    ensure_dir "$LOG_DIR"
    LOG_FILE="${LOG_DIR}/${label}_$(timestamp).log"
    printf "[%s] Starting %s\n" "$(date)" "$label" > "$LOG_FILE"
    log_info "Logging to: $LOG_FILE"
}

banner() {
    local text="$1"
    echo ""
    printf "%s--------------------------------------------------%s\n" "$(c_cyan)" "$(c_reset)"
    printf "%s%s%s\n" "$(c_bold)" "$text" "$(c_reset)"
    printf "%s--------------------------------------------------%s\n" "$(c_cyan)" "$(c_reset)"
    [[ -z "${LOG_FILE:-}" ]] || printf "\n--------------------------------------------------\n%s\n--------------------------------------------------\n" "$text" >> "$LOG_FILE"
}

ensure_dir() {
    local dir="$1"
    if [[ ! -d "$dir" ]]; then
        mkdir -p "$dir" || { log_error "Failed to create directory: $dir"; return 1; }
    fi
}

clean_dir() {
    local dir="$1"
    if [[ -d "$dir" ]]; then
        rm -rf "$dir" || { log_error "Failed to remove directory: $dir"; return 1; }
        if [[ -d "$dir" ]]; then
            log_error "Directory still exists after removal: $dir"
            return 1
        fi
    fi
}

pause_prompt() {
    read -r "?Press Enter to continue..."
}

confirm_yes_no() {
    local prompt="${1:-Continue?}"
    local answer
    read -r "answer?$prompt [y/N]: "
    [[ "$answer" =~ ^[Yy]$ ]]
}

confirm_keyword() {
    local keyword="${1:-YES}"
    local prompt="${2:-Type $keyword to continue: }"
    local answer
    read -r "answer?$prompt"
    [[ "${(U)answer}" == "${(U)keyword}" ]]
}

# ============================================================================
# Section C: Apple Silicon detection
# ============================================================================

CHIP_NAME="Unknown"
CHIP_FAMILY="Unknown"
MEM_TOTAL_GB=0
MEM_TOTAL_MB=0
MEM_BANDWIDTH="Unknown"
MACOS_VERSION="Unknown"

detect_chip() {
    CHIP_NAME="Unknown"
    CHIP_FAMILY="Unknown"
    MEM_BANDWIDTH="Unknown"

    # Verify macOS
    if [[ "$(uname -s)" != "Darwin" ]]; then
        log_error "This script requires macOS."
        return 1
    fi

    # Verify Apple Silicon
    if [[ "$(uname -m)" != "arm64" ]]; then
        log_error "This script requires Apple Silicon (arm64). Intel Macs are not supported."
        return 1
    fi

    # Chip name
    CHIP_NAME="$(sysctl -n machdep.cpu.brand_string 2>/dev/null)" || CHIP_NAME="Unknown Apple Silicon"

    # Determine family and bandwidth
    case "$CHIP_NAME" in
        *"M4 Ultra"*) CHIP_FAMILY="M4 Ultra"; MEM_BANDWIDTH="~800 GB/s" ;;
        *"M4 Max"*)   CHIP_FAMILY="M4 Max";   MEM_BANDWIDTH="~546 GB/s" ;;
        *"M4 Pro"*)   CHIP_FAMILY="M4 Pro";   MEM_BANDWIDTH="~273 GB/s" ;;
        *"M4"*)       CHIP_FAMILY="M4";       MEM_BANDWIDTH="~120 GB/s" ;;
        *"M3 Ultra"*) CHIP_FAMILY="M3 Ultra"; MEM_BANDWIDTH="~800 GB/s" ;;
        *"M3 Max"*)   CHIP_FAMILY="M3 Max";   MEM_BANDWIDTH="~400 GB/s" ;;
        *"M3 Pro"*)   CHIP_FAMILY="M3 Pro";   MEM_BANDWIDTH="~150 GB/s" ;;
        *"M3"*)       CHIP_FAMILY="M3";       MEM_BANDWIDTH="~100 GB/s" ;;
        *"M2 Ultra"*) CHIP_FAMILY="M2 Ultra"; MEM_BANDWIDTH="~800 GB/s" ;;
        *"M2 Max"*)   CHIP_FAMILY="M2 Max";   MEM_BANDWIDTH="~400 GB/s" ;;
        *"M2 Pro"*)   CHIP_FAMILY="M2 Pro";   MEM_BANDWIDTH="~200 GB/s" ;;
        *"M2"*)       CHIP_FAMILY="M2";       MEM_BANDWIDTH="~100 GB/s" ;;
        *"M1 Ultra"*) CHIP_FAMILY="M1 Ultra"; MEM_BANDWIDTH="~800 GB/s" ;;
        *"M1 Max"*)   CHIP_FAMILY="M1 Max";   MEM_BANDWIDTH="~400 GB/s" ;;
        *"M1 Pro"*)   CHIP_FAMILY="M1 Pro";   MEM_BANDWIDTH="~200 GB/s" ;;
        *"M1"*)       CHIP_FAMILY="M1";       MEM_BANDWIDTH="~68 GB/s" ;;
        *)            CHIP_FAMILY="Apple Silicon"; MEM_BANDWIDTH="Unknown" ;;
    esac

    log_info "Chip: $CHIP_NAME ($CHIP_FAMILY, $MEM_BANDWIDTH)"
}

detect_system_ram() {
    MEM_TOTAL_MB=0
    MEM_TOTAL_GB=0

    local mem_bytes
    mem_bytes="$(sysctl -n hw.memsize 2>/dev/null)" || mem_bytes=0
    if [[ "$mem_bytes" -gt 0 ]]; then
        MEM_TOTAL_MB=$(( mem_bytes / 1024 / 1024 ))
        MEM_TOTAL_GB=$(( mem_bytes / 1024 / 1024 / 1024 ))
    fi
    log_info "System RAM: ${MEM_TOTAL_GB} GB (${MEM_TOTAL_MB} MB)"
}

detect_macos_version() {
    MACOS_VERSION="$(sw_vers -productVersion 2>/dev/null)" || MACOS_VERSION="Unknown"
    log_info "macOS: $MACOS_VERSION"
}

get_free_memory_mb() {
    # Parse vm_stat for approximate free memory
    local page_size pages_free pages_inactive pages_speculative
    page_size="$(sysctl -n hw.pagesize 2>/dev/null)" || page_size=16384
    pages_free="$(vm_stat | awk '/Pages free/ { gsub(/\./,"",$3); print $3 }')" || pages_free=0
    pages_inactive="$(vm_stat | awk '/Pages inactive/ { gsub(/\./,"",$3); print $3 }')" || pages_inactive=0
    pages_speculative="$(vm_stat | awk '/Pages speculative/ { gsub(/\./,"",$3); print $3 }')" || pages_speculative=0
    local free_bytes=$(( (pages_free + pages_inactive + pages_speculative) * page_size ))
    echo $(( free_bytes / 1024 / 1024 ))
}

get_disk_free_gb() {
    local target_dir="${1:-$HOME}"
    df -g "$target_dir" 2>/dev/null | awk 'NR==2 { print $4 }'
}

check_memory_pressure() {
    # Check if macOS is under memory pressure. vm_stat prints "Pages occupied by
    # compressor:  N.", so the count is field 5 (field 4 is "compressor:", which the
    # arithmetic below rejects with a math error that ends the script).
    local compressor_pages
    compressor_pages="$(vm_stat | awk '/occupied by compressor/ { gsub(/\./,"",$5); print $5 }')" || compressor_pages=0
    local page_size
    page_size="$(sysctl -n hw.pagesize 2>/dev/null)" || page_size=16384
    local compressed_mb=$(( compressor_pages * page_size / 1024 / 1024 ))

    if [[ "$compressed_mb" -gt 4096 ]]; then
        log_warn "High memory pressure detected (${compressed_mb} MB compressed)."
        log_warn "Consider closing memory-hungry apps (browsers, Xcode) for best performance."
        return 1
    fi
    return 0
}

# ============================================================================
# Section D: Repository catalog
# ============================================================================

# MLX-native models (preferred on Apple Silicon)
typeset -a REPO_CATALOG_MLX=(
    "mlx-community/NVIDIA-Nemotron-3-Super-120B-A12B-5bit"
    "mlx-community/NVIDIA-Nemotron-3-Nano-30B-A3B-4bit"
    "mlx-community/Meta-Llama-3.1-8B-Instruct-4bit"
    "mlx-community/Qwen2.5-14B-Instruct-4bit"
    "mlx-community/Mistral-7B-Instruct-v0.3-4bit"
    "mlx-community/Llama-3.3-70B-Instruct-4bit"
    "mlx-community/Qwen2.5-Coder-14B-Instruct-4bit"
)

# GGUF models (fallback for Ollama or llama.cpp)
typeset -a REPO_CATALOG_GGUF=(
    "bartowski/Nemotron-3-Super-120B-A12B-GGUF"
    "bartowski/Nemotron-3-Nano-30B-A3B-GGUF"
    "lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF"
    "bartowski/Qwen2.5-14B-Instruct-GGUF"
    "TheBloke/Mistral-7B-Instruct-v0.2-GGUF"
    "bartowski/Llama-3.3-70B-Instruct-GGUF"
    "bartowski/Qwen2.5-Coder-14B-Instruct-GGUF"
)

list_repo_catalog() {
    local format="${1:-mlx}"
    local -a catalog
    if [[ "$format" == "mlx" ]]; then
        catalog=("${REPO_CATALOG_MLX[@]}")
    else
        catalog=("${REPO_CATALOG_GGUF[@]}")
    fi

    local i
    for (( i = 1; i <= ${#catalog[@]}; i++ )); do
        printf "  %d) %s\n" "$i" "${catalog[$i]}"
    done
    printf "  %d) Enter custom repo\n" "$(( ${#catalog[@]} + 1 ))"
}

resolve_repo_choice() {
    local choice="$1"
    local format="${2:-mlx}"
    local -a catalog
    if [[ "$format" == "mlx" ]]; then
        catalog=("${REPO_CATALOG_MLX[@]}")
    else
        catalog=("${REPO_CATALOG_GGUF[@]}")
    fi

    local max=${#catalog[@]}
    local custom_idx=$(( max + 1 ))

    if [[ "$choice" -ge 1 && "$choice" -le "$max" ]] 2>/dev/null; then
        MODEL_REPO="${catalog[$choice]}"
    elif [[ "$choice" -eq "$custom_idx" ]] 2>/dev/null; then
        read -r "MODEL_REPO?Enter Hugging Face repo (owner/name): "
    else
        log_error "Invalid repo selection: $choice"
        return 1
    fi
    [[ -n "${MODEL_REPO:-}" ]] || return 1
}

# ============================================================================
# Section E: Quantization / format menu
# ============================================================================

list_format_menu() {
    echo "  1) MLX 4-bit (recommended, smallest)"
    echo "  2) MLX 8-bit (higher quality, larger)"
    echo "  3) GGUF Q4_K_M (for Ollama/llama.cpp)"
    echo "  4) GGUF Q5_K_M"
    echo "  5) GGUF Q6_K"
    echo "  6) GGUF Q8_0"
    echo "  7) All files"
    echo "  8) Custom pattern"
}

resolve_format_choice() {
    local choice="$1"
    case "$choice" in
        1) MODEL_FORMAT="mlx"; MODEL_PATTERN="*4bit*" ;;
        2) MODEL_FORMAT="mlx"; MODEL_PATTERN="*8bit*" ;;
        3) MODEL_FORMAT="gguf"; MODEL_PATTERN="*Q4_K_M*.gguf" ;;
        4) MODEL_FORMAT="gguf"; MODEL_PATTERN="*Q5_K_M*.gguf" ;;
        5) MODEL_FORMAT="gguf"; MODEL_PATTERN="*Q6_K*.gguf" ;;
        6) MODEL_FORMAT="gguf"; MODEL_PATTERN="*Q8_0*.gguf" ;;
        7) MODEL_FORMAT="any"; MODEL_PATTERN="*" ;;
        8) read -r "MODEL_PATTERN?Enter filename pattern: "; MODEL_FORMAT="custom" ;;
        *) log_error "Invalid format selection: $choice"; return 1 ;;
    esac
    [[ -n "${MODEL_PATTERN:-}" ]] || return 1
}

# ============================================================================
# Section F: Dependency checks
# ============================================================================

check_homebrew() {
    banner "Checking Homebrew"
    if command -v brew &>/dev/null; then
        log_info "Homebrew found: $(brew --prefix)"
        return 0
    fi
    log_warn "Homebrew not found."
    return 1
}

install_homebrew() {
    banner "Installing Homebrew"
    /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)" || {
        log_error "Homebrew installation failed."
        return 1
    }
    # Configure shell path
    if [[ -f /opt/homebrew/bin/brew ]]; then
        eval "$(/opt/homebrew/bin/brew shellenv)"
        # Add to .zprofile if not already there
        if ! grep -q 'brew shellenv' "$HOME/.zprofile" 2>/dev/null; then
            echo 'eval "$(/opt/homebrew/bin/brew shellenv)"' >> "$HOME/.zprofile"
            log_info "Added Homebrew to ~/.zprofile"
        fi
    fi
    log_info "Homebrew installed."
}

check_xcode_cli() {
    banner "Checking Xcode Command Line Tools"
    if xcode-select -p &>/dev/null; then
        log_info "Xcode CLI tools installed."
        return 0
    fi
    log_warn "Xcode CLI tools not found."
    return 1
}

install_xcode_cli() {
    log_info "Installing Xcode Command Line Tools..."
    xcode-select --install 2>/dev/null || true
    log_warn "A system dialog may have appeared. Complete the install and re-run this script."
}

check_python() {
    banner "Checking Python"
    if command -v python3 &>/dev/null; then
        log_info "Python: $(python3 --version)"
        return 0
    fi
    log_error "python3 not found on PATH."
    return 1
}

check_venv() {
    banner "Checking Python virtual environment"
    if [[ -d "$VENV_DIR" && -f "$VENV_DIR/bin/activate" ]]; then
        log_info "Virtual environment found: $VENV_DIR"
        return 0
    fi
    log_warn "Virtual environment not found: $VENV_DIR"
    return 1
}

activate_venv() {
    if [[ -f "$VENV_DIR/bin/activate" ]]; then
        source "$VENV_DIR/bin/activate"
        log_info "Activated venv: $VENV_DIR"
        return 0
    fi
    log_error "Cannot activate venv — not found: $VENV_DIR/bin/activate"
    return 1
}

check_mlx() {
    banner "Checking MLX"
    activate_venv || return 1
    if python3 -c "import mlx.core as mx; print(f'MLX backend: {mx.default_device()}')" 2>/dev/null; then
        log_info "MLX OK"
        return 0
    fi
    log_error "MLX not working."
    return 1
}

check_ollama() {
    if command -v ollama &>/dev/null; then
        log_info "Ollama found: $(ollama --version 2>/dev/null || echo 'unknown version')"
        return 0
    fi
    return 1
}

check_hf_auth() {
    python3 - 2>/dev/null <<'PYEOF'
from huggingface_hub import whoami
try:
    whoami()
except Exception:
    import sys
    sys.exit(1)
PYEOF
}

# ============================================================================
# Section G: Framework detection and model discovery
# ============================================================================

# Detected framework: mlx, ollama, or none
DETECTED_FRAMEWORK="none"
MODEL_FILE=""
MODEL_FORMAT=""

detect_framework() {
    DETECTED_FRAMEWORK="none"

    # Priority 1: MLX model directory. (N) drops a pattern with no match; without it
    # zsh reports "no matches found" and ends the script, whatever the caller does.
    if [[ -d "$MODEL_DIR" ]]; then
        local mlx_dir
        for mlx_dir in "$MODEL_DIR"/*mlx*(N) "$MODEL_DIR"/*MLX*(N) "$MODEL_DIR"/*bit*(N); do
            if [[ -d "$mlx_dir" ]] && [[ -f "$mlx_dir/config.json" || -f "$mlx_dir/weights.npz" ]]; then
                DETECTED_FRAMEWORK="mlx"
                log_info "Framework: MLX (found model at $mlx_dir)"
                return 0
            fi
        done
    fi

    # Priority 2: GGUF files (for llama.cpp if built)
    if [[ -d "$MODEL_DIR" ]]; then
        local gguf_file
        gguf_file="$(find "$MODEL_DIR" -name "*.gguf" -type f 2>/dev/null | head -n1)"
        if [[ -n "$gguf_file" ]]; then
            DETECTED_FRAMEWORK="gguf"
            log_info "Framework: GGUF (found $gguf_file)"
            return 0
        fi
    fi

    # Priority 3: Ollama
    if check_ollama 2>/dev/null; then
        DETECTED_FRAMEWORK="ollama"
        log_info "Framework: Ollama"
        return 0
    fi

    log_warn "No inference framework or model detected."
    return 1
}

find_mlx_model() {
    # Find the best MLX model directory — prefer Super, then largest, then any
    local target="${1:-}"
    local result=""

    if [[ -n "$target" && -d "$target" ]]; then
        echo "$target"
        return 0
    fi

    # Search for MLX model directories
    if [[ -d "$MODEL_DIR" ]]; then
        # Prefer Super
        for d in "$MODEL_DIR"/*[Ss]uper*(N); do
            [[ -d "$d" && -f "$d/config.json" ]] && { echo "$d"; return 0; }
        done
        # Then any MLX model (has config.json)
        for d in "$MODEL_DIR"/*/(N); do
            [[ -f "${d}config.json" ]] && { echo "${d%/}"; return 0; }
        done
    fi
    return 1
}

find_gguf_model() {
    # Find the largest GGUF file
    local target="${1:-}"

    if [[ -n "$target" && -f "$target" ]]; then
        echo "$target"
        return 0
    fi

    if [[ -d "$MODEL_DIR" ]]; then
        # Find largest GGUF
        local largest
        largest="$(find "$MODEL_DIR" -name "*.gguf" -type f -exec stat -f '%z %N' {} + 2>/dev/null | sort -rn | head -n1 | cut -d' ' -f2-)"
        [[ -n "$largest" ]] && { echo "$largest"; return 0; }
    fi
    return 1
}

find_nano_model() {
    # Look for Nano model specifically
    if [[ -d "$MODEL_DIR" ]]; then
        for d in "$MODEL_DIR"/*[Nn]ano*(N); do
            [[ -d "$d" && -f "$d/config.json" ]] && { echo "$d"; return 0; }
        done
        # GGUF nano
        local nano_gguf
        nano_gguf="$(find "$MODEL_DIR" -name "*Nano*" -name "*.gguf" -type f 2>/dev/null | head -n1)"
        [[ -n "$nano_gguf" ]] && { echo "$nano_gguf"; return 0; }
    fi
    return 1
}

# ============================================================================
# Section H: Model size detection
# ============================================================================

MODEL_SIZE_BYTES=0
MODEL_SIZE_GB="0"

detect_model_size() {
    # Named model_path: a local "path" is zsh's array tied to PATH, and would hide
    # find, stat and awk from this function.
    local model_path="$1"
    MODEL_SIZE_BYTES=0
    MODEL_SIZE_GB="0"

    if [[ -f "$model_path" ]]; then
        # Single file (GGUF)
        MODEL_SIZE_BYTES="$(stat -f '%z' "$model_path" 2>/dev/null)" || MODEL_SIZE_BYTES=0
    elif [[ -d "$model_path" ]]; then
        # Directory (MLX) — sum all weight files
        MODEL_SIZE_BYTES="$(find "$model_path" \( -name "*.safetensors" -o -name "*.npz" -o -name "*.bin" \) -exec stat -f '%z' {} + 2>/dev/null | awk '{ s += $1 } END { print s+0 }')"
    else
        log_error "Model path not found: $model_path"
        return 1
    fi

    if [[ "$MODEL_SIZE_BYTES" -gt 0 ]]; then
        MODEL_SIZE_GB="$(awk "BEGIN { printf \"%.2f\", $MODEL_SIZE_BYTES / 1073741824 }")"
    fi
}

# ============================================================================
# Section I: Runtime profiles (Apple Silicon unified memory)
# ============================================================================

# MLX manages GPU offloading automatically — profiles control context size
TRY1_CTX=65536
TRY2_CTX=32768
TRY3_CTX=16384
TRY4_CTX=8192
TRY5_CTX=4096

# NGL only matters for llama.cpp/GGUF path
TRY1_NGL=999
TRY2_NGL=999
TRY3_NGL=999
TRY4_NGL=999
TRY5_NGL=999

apply_runtime_profile() {
    local model_gb_int="${MODEL_SIZE_GB%%.*}"
    [[ -z "$model_gb_int" || "$model_gb_int" -eq 0 ]] && model_gb_int=1

    # On Apple Silicon, all memory is GPU-accessible
    # Profiles are model-size-relative, context is the main lever
    local headroom_gb=$(( MEM_TOTAL_GB - model_gb_int ))

    if [[ "$headroom_gb" -gt 60 ]]; then
        # Plenty of room — large contexts
        TRY1_CTX=65536; TRY2_CTX=32768; TRY3_CTX=16384; TRY4_CTX=8192; TRY5_CTX=4096
    elif [[ "$headroom_gb" -gt 30 ]]; then
        # Moderate room
        TRY1_CTX=32768; TRY2_CTX=16384; TRY3_CTX=8192; TRY4_CTX=4096; TRY5_CTX=2048
    elif [[ "$headroom_gb" -gt 15 ]]; then
        # Tight
        TRY1_CTX=16384; TRY2_CTX=8192; TRY3_CTX=4096; TRY4_CTX=2048; TRY5_CTX=1024
    elif [[ "$headroom_gb" -gt 5 ]]; then
        # Very tight
        TRY1_CTX=8192; TRY2_CTX=4096; TRY3_CTX=2048; TRY4_CTX=1024; TRY5_CTX=512
    else
        # Barely fits
        TRY1_CTX=4096; TRY2_CTX=2048; TRY3_CTX=1024; TRY4_CTX=512; TRY5_CTX=256
    fi

    # For GGUF/llama.cpp, always offload everything (unified memory)
    TRY1_NGL=999; TRY2_NGL=999; TRY3_NGL=999; TRY4_NGL=999; TRY5_NGL=999
}

# ============================================================================
# Section J: Server launch
# ============================================================================

SERVER_PID=""

launch_mlx_server() {
    local model_path="$1"
    local port="${2:-$SERVER_PORT}"
    local host="${3:-$SERVER_HOST}"

    activate_venv || return 1

    if ! command -v mlx_lm.server &>/dev/null; then
        log_error "mlx_lm.server not found. Run setup.zsh first."
        return 1
    fi

    log_info "Starting MLX server..."
    mlx_lm.server \
        --model "$model_path" \
        --port "$port" \
        --host "$host" &
    SERVER_PID=$!

    # Poll health endpoint
    local deadline=30
    local elapsed=0
    while [[ "$elapsed" -lt "$deadline" ]]; do
        if ! kill -0 "$SERVER_PID" 2>/dev/null; then
            log_warn "MLX server process exited early."
            break
        fi
        if curl -sf "http://${host}:${port}/v1/models" &>/dev/null; then
            log_info "MLX server launched: http://${host}:${port}/"
            return 0
        fi
        sleep 1
        elapsed=$(( elapsed + 1 ))
    done

    if kill -0 "$SERVER_PID" 2>/dev/null; then
        kill "$SERVER_PID" 2>/dev/null
        wait "$SERVER_PID" 2>/dev/null
    fi
    log_error "MLX server failed to start within ${deadline}s."
    return 1
}

launch_ollama_server() {
    local model_name="${1:-nemotron-3-super}"
    local port="${2:-11434}"

    if ! command -v ollama &>/dev/null; then
        log_error "Ollama not found. Install with: brew install ollama"
        return 1
    fi

    log_info "Starting Ollama server..."
    ollama serve &>/dev/null &
    SERVER_PID=$!

    # Wait for Ollama API
    local deadline=15
    local elapsed=0
    while [[ "$elapsed" -lt "$deadline" ]]; do
        if curl -sf "http://localhost:${port}/v1/models" &>/dev/null; then
            log_info "Ollama server ready on port $port"
            return 0
        fi
        sleep 1
        elapsed=$(( elapsed + 1 ))
    done

    log_error "Ollama server failed to start."
    return 1
}

# llama-server flag forms are read from the binary's own --help, with the rules of
# Linux-AMD/common.sh. Upstream removed --no-mmap on 2026-09-09 (14a9d09f75); its
# replacement, --load-mode none, exists from b10105 on. -fa was a switch until
# b6325, which made it take a value ("FA", shown as [on|off|auto] from b6393).
typeset -a SERVER_LOAD_ARGS=()   # no-mmap form the probed llama-server accepts
typeset -a SERVER_FA_ARGS=()     # flash-attention form the probed llama-server accepts
_PROBED_SERVER_EXE=""

# PIDs of process $1 and of every process below it, from one ps snapshot, in reply
# (no command substitution, so Ctrl-\ stays ignored in the probe below). timeout(1)
# signals its own process group, but a job here stays in the script's group, so the
# tree is walked instead; that also reaches what a wrapper script runs without exec.
_process_tree() {
    local -A children
    local p pp i
    reply=("$1")
    ps -A -o pid= -o ppid= 2>/dev/null | while read -r p pp; do
        children[$pp]+=" $p"
    done || true
    for (( i = 1; i <= ${#reply[@]}; i++ )); do
        reply+=(${=children[${reply[$i]}]:-})
    done
    return 0
}

# --help text of binary $1, or nothing if it fails. macOS has no timeout(1), so the
# binary runs as a background job writing to a temp file, polled every 0.1 s. As with
# timeout -k 5 20, it and the processes below it get SIGTERM at 20 s and SIGKILL 5 s
# later, and the function then returns 1. Background jobs ignore Ctrl-C, so the trap
# stops them on an interrupt. Ctrl-\ is ignored throughout, as zsh itself ignores it;
# a command substitution would reset that, so mktemp's output is read from a pipe, in
# one NUL-delimited read so a TMPDIR with leading spaces or newlines survives intact.
_binary_help_text() {
    setopt local_options local_traps
    local out pid ticks=0 rc=0
    local -a tree reply
    trap '' QUIT
    mktemp "${TMPDIR:-/tmp}/llama-help.XXXXXX" | IFS= read -r -d '' out || true
    out=${out%$'\n'}
    [[ -n "$out" && -f "$out" ]] || return 0
    "$1" --help > "$out" 2>&1 < /dev/null &
    pid=$!
    trap 'rm -f "$out"; _process_tree "$pid"; kill -9 "${reply[@]}" 2>/dev/null; exit 130' HUP INT TERM
    while kill -0 "$pid" 2>/dev/null; do
        if (( ticks == 200 )); then
            rc=1
            _process_tree "$pid"
            tree=("${reply[@]}")
            kill "${tree[@]}" 2>/dev/null || true
        elif (( ticks == 250 )); then
            _process_tree "$pid"
            kill -9 "${tree[@]}" "${reply[@]}" 2>/dev/null || true
            break
        fi
        sleep 0.1
        ticks=$(( ticks + 1 ))
    done
    printf '%s\n' "$(<"$out")"
    rm -f "$out"
    return "$rc"
}

# The --help line that defines option $2 ("-lm,   --load-mode MODE ...",
# "--mmap, --no-mmap ..."), not a description that mentions it: definitions start
# in the first columns, descriptions are indented. Set in REPLY, empty if there is
# none. Builtins only: a grep in a command substitution would not ignore Ctrl-\.
_help_option_line() {
    local line re="^[[:space:]]{0,4}(-[-[:alnum:]]+,[[:space:]]*)*$2([[:space:],]|\$)"
    REPLY=""
    for line in "${(@f)1}"; do
        if [[ "$line" =~ $re ]]; then
            REPLY="$line"
            return 0
        fi
    done
    return 0
}

# Succeeds when definition line $1 names a value after its options ("--flash-attn FA",
# "--flash-attn [on|off|auto]"). llama.cpp prints the value hint one space after the
# last option name, and pads a line without one to its description with 3+ spaces
# (or ends the line there when the names are long).
_help_line_has_value_hint() {
    local re='^[[:space:]]*(-[-[:alnum:]]+,[[:space:]]*)*-[-[:alnum:]]+ [^[:space:]]'
    [[ "$1" =~ $re ]]
}

# Set SERVER_LOAD_ARGS / SERVER_FA_ARGS from llama-server --help text $1 (empty when
# the help text has no known form, so the server's defaults apply)
_server_flag_forms() {
    local REPLY load_line nommap_line
    SERVER_LOAD_ARGS=()
    SERVER_FA_ARGS=()
    _help_option_line "$1" --load-mode
    load_line="$REPLY"
    _help_option_line "$1" --no-mmap
    nommap_line="$REPLY"
    if [[ -n "$load_line" ]]; then
        SERVER_LOAD_ARGS=(--load-mode none)
    elif [[ -n "$nommap_line" ]]; then
        SERVER_LOAD_ARGS=(--no-mmap)
    fi
    # Any value hint means -fa takes a value, and every such build accepts "on"
    _help_option_line "$1" --flash-attn
    if [[ -n "$REPLY" ]]; then
        if _help_line_has_value_hint "$REPLY"; then
            SERVER_FA_ARGS=(-fa on)
        else
            SERVER_FA_ARGS=(-fa)
        fi
    fi
}

# Probe SERVER_EXE once per binary. The key is the symlink-resolved path, so a brew
# upgrade that re-points /opt/homebrew/bin/llama-server is probed again.
probe_server_flags() {
    [[ -n "${SERVER_EXE:-}" ]] || return 0
    [[ "${SERVER_EXE:A}" != "$_PROBED_SERVER_EXE" ]] || return 0
    _PROBED_SERVER_EXE="${SERVER_EXE:A}"

    local help
    if ! help="$(_binary_help_text "$SERVER_EXE")"; then
        log_warn "llama-server --help did not exit within 20s and was stopped."
    fi
    _server_flag_forms "$help"
    if [[ -z "${help//[[:space:]]/}" ]]; then
        log_warn "llama-server --help gave no output; launching without load-mode / flash-attention flags."
    fi
    log_info "llama-server flags: ${SERVER_LOAD_ARGS[*]:-(default load mode)} ${SERVER_FA_ARGS[*]:-(default flash attention)}"
}

launch_server_with_fallbacks() {
    local model_path="$1"
    local framework="${2:-mlx}"

    case "$framework" in
        mlx)
            launch_mlx_server "$model_path" "$SERVER_PORT" "$SERVER_HOST" && return 0
            log_warn "MLX server failed. Trying Ollama fallback..."
            if check_ollama 2>/dev/null; then
                launch_ollama_server && return 0
            fi
            ;;
        ollama)
            launch_ollama_server && return 0
            ;;
        gguf)
            # If llama.cpp is built, use it
            if [[ -n "${SERVER_EXE:-}" && -x "${SERVER_EXE:-}" ]]; then
                probe_server_flags
                log_info "Starting llama-server..."
                "$SERVER_EXE" \
                    -m "$model_path" \
                    --host "$SERVER_HOST" \
                    --port "$SERVER_PORT" \
                    -c "$TRY1_CTX" \
                    -ngl "$TRY1_NGL" \
                    "${SERVER_LOAD_ARGS[@]}" \
                    "${SERVER_FA_ARGS[@]}" &
                SERVER_PID=$!

                local deadline=30 elapsed=0
                while [[ "$elapsed" -lt "$deadline" ]]; do
                    if curl -sf "http://${SERVER_HOST}:${SERVER_PORT}/health" &>/dev/null; then
                        log_info "llama-server launched: http://${SERVER_HOST}:${SERVER_PORT}/"
                        return 0
                    fi
                    sleep 1
                    elapsed=$(( elapsed + 1 ))
                done
            fi
            # Fallback to Ollama with GGUF
            if check_ollama 2>/dev/null; then
                launch_ollama_server && return 0
            fi
            ;;
    esac

    log_error "All server launch attempts failed."
    return 1
}

# ============================================================================
# Section K: State file I/O
# ============================================================================

load_env_file() {
    local file="$1"
    [[ -f "$file" ]] || return 1
    while IFS='=' read -r key value; do
        [[ -z "$key" || "$key" == \#* ]] && continue
        export "$key=$value"
    done < "$file"
}

write_runtime_env() {
    cat > runtime.env <<EOF
MODEL_FILE=$MODEL_FILE
MODEL_SIZE_GB=$MODEL_SIZE_GB
MODEL_FORMAT=$MODEL_FORMAT
FRAMEWORK=$DETECTED_FRAMEWORK
CHIP_NAME=$CHIP_NAME
MEM_TOTAL_GB=$MEM_TOTAL_GB
SERVER_HOST=$SERVER_HOST
SERVER_PORT=$SERVER_PORT
TRY1_CTX=$TRY1_CTX
EOF
}

write_runtime_json() {
    cat > runtime-config.json <<EOF
{
  "model_file": "$MODEL_FILE",
  "model_size_gb": $MODEL_SIZE_GB,
  "model_format": "$MODEL_FORMAT",
  "framework": "$DETECTED_FRAMEWORK",
  "chip_name": "$CHIP_NAME",
  "mem_total_gb": $MEM_TOTAL_GB,
  "server_host": "$SERVER_HOST",
  "server_port": $SERVER_PORT,
  "ctx": $TRY1_CTX
}
EOF
}

save_last_selection() {
    cat > "$LAST_SELECTION_FILE" <<EOF
LAST_MODEL_FILE=$MODEL_FILE
LAST_MODEL_FORMAT=$MODEL_FORMAT
LAST_FRAMEWORK=$DETECTED_FRAMEWORK
LAST_SERVER_HOST=$SERVER_HOST
LAST_SERVER_PORT=$SERVER_PORT
LAST_TRY1_CTX=$TRY1_CTX
EOF
}

load_last_selection() {
    [[ -f "$LAST_SELECTION_FILE" ]] && load_env_file "$LAST_SELECTION_FILE"
    return 0
}

# ============================================================================
# Section L: Preset manager
# ============================================================================

list_presets() {
    banner "Preset list"
    local count=0
    if [[ -d "$PRESET_DIR" ]]; then
        for f in "$PRESET_DIR"/*.env(N); do
            count=$(( count + 1 ))
            printf "  %d) %s\n" "$count" "${${f:t}%.env}"
        done
    fi
    [[ "$count" -eq 0 ]] && echo "No presets found."
}

show_preset() {
    local name
    read -r "name?Enter preset name: "
    [[ -z "$name" ]] && return 1
    local file="$PRESET_DIR/${name}.env"
    if [[ ! -f "$file" ]]; then
        log_error "Preset not found: $name"
        return 1
    fi
    cat "$file"
}

save_preset_from_current() {
    if [[ ! -f "runtime.env" ]]; then
        log_error "runtime.env not found. Run a model first."
        return 1
    fi
    local name
    read -r "name?Enter preset name: "
    [[ -z "$name" ]] && return 1
    ensure_dir "$PRESET_DIR"
    cp -f "runtime.env" "$PRESET_DIR/${name}.env"
    echo "PRESET_NAME=$name" >> "$PRESET_DIR/${name}.env"
    log_info "Saved preset: $name"
}

load_preset_env() {
    local name="$1"
    [[ -z "$name" ]] && return 1
    local file="$PRESET_DIR/${name}.env"
    [[ -f "$file" ]] || return 1
    load_env_file "$file"
}

validate_loaded_preset() {
    if [[ -z "${MODEL_FILE:-}" ]]; then
        log_error "Preset missing MODEL_FILE."
        return 1
    fi
    if [[ ! -e "$MODEL_FILE" ]]; then
        log_error "Preset model not found: $MODEL_FILE"
        return 1
    fi
    SERVER_HOST="${SERVER_HOST:-127.0.0.1}"
    SERVER_PORT="${SERVER_PORT:-8080}"
    TRY1_CTX="${TRY1_CTX:-32768}"
}

run_preset() {
    local name
    read -r "name?Enter preset name: "
    [[ -z "$name" ]] && return 1
    load_preset_env "$name" || { log_error "Preset not found."; return 1; }
    validate_loaded_preset || return 1
    log_info "Running preset: $name"
    local fw="${FRAMEWORK:-mlx}"
    launch_server_with_fallbacks "$MODEL_FILE" "$fw"
}

clone_preset() {
    local source_name dest_name
    read -r "source_name?Enter source preset name: "
    [[ -z "$source_name" ]] && return 1
    local source_file="$PRESET_DIR/${source_name}.env"
    [[ -f "$source_file" ]] || { log_error "Source preset not found."; return 1; }
    read -r "dest_name?Enter new preset name: "
    [[ -z "$dest_name" ]] && return 1
    cp -f "$source_file" "$PRESET_DIR/${dest_name}.env"
    sed -i '' "s/^PRESET_NAME=.*/PRESET_NAME=$dest_name/" "$PRESET_DIR/${dest_name}.env"
    log_info "Cloned preset to: $dest_name"
}

edit_preset() {
    local name
    read -r "name?Enter preset name to edit: "
    [[ -z "$name" ]] && return 1
    load_preset_env "$name" || { log_error "Preset not found."; return 1; }

    echo "Leave a field blank to keep the current value."

    local new_val
    echo "Current MODEL_FILE: ${MODEL_FILE:-}"
    read -r "new_val?New MODEL_FILE: "
    [[ -n "$new_val" ]] && MODEL_FILE="$new_val"

    echo "Current FRAMEWORK: ${FRAMEWORK:-mlx}"
    read -r "new_val?New FRAMEWORK [mlx/ollama/gguf]: "
    [[ -n "$new_val" ]] && FRAMEWORK="$new_val"

    echo "Current SERVER_HOST: ${SERVER_HOST:-}"
    read -r "new_val?New SERVER_HOST: "
    [[ -n "$new_val" ]] && SERVER_HOST="$new_val"

    echo "Current SERVER_PORT: ${SERVER_PORT:-}"
    read -r "new_val?New SERVER_PORT: "
    [[ -n "$new_val" ]] && SERVER_PORT="$new_val"

    echo "Current TRY1_CTX: ${TRY1_CTX:-}"
    read -r "new_val?New TRY1_CTX: "
    [[ -n "$new_val" ]] && TRY1_CTX="$new_val"

    local file="$PRESET_DIR/${name}.env"
    cat > "$file" <<EOF
PRESET_NAME=$name
MODEL_FILE=$MODEL_FILE
MODEL_FORMAT=${MODEL_FORMAT:-mlx}
FRAMEWORK=${FRAMEWORK:-mlx}
SERVER_HOST=$SERVER_HOST
SERVER_PORT=$SERVER_PORT
TRY1_CTX=$TRY1_CTX
EOF
    log_info "Preset updated."
}

set_default_preset() {
    local name
    read -r "name?Enter preset name to set as default: "
    [[ -z "$name" ]] && return 1
    [[ -f "$PRESET_DIR/${name}.env" ]] || { log_error "Preset not found."; return 1; }
    echo "DEFAULT_PRESET=$name" > "$DEFAULT_PRESET_FILE"
    log_info "Default preset set to: $name"
}

run_default_preset() {
    [[ -f "$DEFAULT_PRESET_FILE" ]] || { log_error "No default preset set."; return 1; }
    local default_name=""
    while IFS='=' read -r key value; do
        [[ "$key" == "DEFAULT_PRESET" ]] && default_name="$value"
    done < "$DEFAULT_PRESET_FILE"
    [[ -n "$default_name" ]] || { log_error "default-preset.env is empty."; return 1; }

    load_preset_env "$default_name" || { log_error "Default preset not found: $default_name"; return 1; }
    validate_loaded_preset || return 1
    log_info "Running default preset: $default_name"
    local fw="${FRAMEWORK:-mlx}"
    launch_server_with_fallbacks "$MODEL_FILE" "$fw"
}

delete_preset() {
    local name
    read -r "name?Enter preset name: "
    [[ -z "$name" ]] && return 1
    local file="$PRESET_DIR/${name}.env"
    [[ -f "$file" ]] || { log_error "Preset not found."; return 1; }
    confirm_keyword "DELETE" || return 0
    rm -f "$file"
    log_info "Preset deleted: $name"
}

preset_manager() {
    banner "Preset manager"
    ensure_dir "$PRESET_DIR"

    # Before the loop: zsh's "local x", run again in the same function, prints x=value
    local choice
    while true; do
        echo ""
        echo "=================================================="
        echo "Presets"
        echo "=================================================="
        echo "   1) List presets"
        echo "   2) Show preset details"
        echo "   3) Save current state as preset"
        echo "   4) Run preset"
        echo "   5) Clone preset"
        echo "   6) Edit preset"
        echo "   7) Set default preset"
        echo "   8) Delete preset"
        echo "   9) Open presets folder"
        echo "  10) Back"
        echo "=================================================="
        read -r "choice?Enter selection [1-10]: "

        case "$choice" in
            1)  list_presets ;;
            2)  show_preset ;;
            3)  save_preset_from_current ;;
            4)  run_preset ;;
            5)  clone_preset ;;
            6)  edit_preset ;;
            7)  set_default_preset ;;
            8)  delete_preset ;;
            9)  open "$PRESET_DIR" 2>/dev/null || log_info "Presets: $PRESET_DIR" ;;
            10) return 0 ;;
            *)  echo "Invalid selection." ;;
        esac
    done
}

# ============================================================================
# Section M: Inventory manager
# ============================================================================

typeset -a _INV_PATHS=()
typeset -a _INV_SIZES=()
typeset -a _INV_TYPES=()

inventory_core() {
    local sort_mode="${1:-newest}"

    _INV_PATHS=()
    _INV_SIZES=()
    _INV_TYPES=()

    [[ -d "$MODEL_DIR" ]] || { log_error "Model directory not found: $MODEL_DIR"; return 1; }

    # Gather MLX model directories
    local -a items=()
    local dir_size dir_date
    for d in "$MODEL_DIR"/*(N/); do
        if [[ -f "$d/config.json" || -f "$d/weights.npz" ]]; then
            dir_size="$(find "$d" \( -name "*.safetensors" -o -name "*.npz" -o -name "*.bin" \) -exec stat -f '%z' {} + 2>/dev/null | awk '{ s += $1 } END { print s+0 }')"
            dir_date="$(stat -f '%m' "$d" 2>/dev/null)" || dir_date=0
            items+=("${dir_date} ${dir_size} mlx ${d}")
        fi
    done

    # Gather GGUF files
    local fdate fsize fpath
    while IFS= read -r line; do
        [[ -z "$line" ]] && continue
        fdate="$(echo "$line" | awk '{ print $1 }')"
        fsize="$(echo "$line" | awk '{ print $2 }')"
        fpath="$(echo "$line" | cut -d' ' -f3-)"
        items+=("${fdate} ${fsize} gguf ${fpath}")
    done < <(find "$MODEL_DIR" -name "*.gguf" -type f -exec stat -f '%m %z %N' {} + 2>/dev/null)

    if [[ ${#items[@]} -eq 0 ]]; then
        echo "No models found."
        return 2
    fi

    # Sort
    local -a sorted=()
    case "$sort_mode" in
        newest)  sorted=("${(@f)$(printf '%s\n' "${items[@]}" | sort -rn)}") ;;
        largest) sorted=("${(@f)$(printf '%s\n' "${items[@]}" | sort -t' ' -k2 -rn)}") ;;
        name)    sorted=("${(@f)$(printf '%s\n' "${items[@]}" | sort -t' ' -k4)}") ;;
    esac

    load_last_selection 2>/dev/null
    local last_model="${LAST_MODEL_FILE:-}"

    echo ""
    printf "%-4s %-3s %-4s %10s  %s\n" "Idx" "Cur" "Type" "Size(GB)" "Path"
    printf "%-4s %-3s %-4s %10s  %s\n" "---" "---" "----" "--------" "----"

    local idx=0 total_bytes=0
    local edate esize etype epath size_gb
    for entry in "${sorted[@]}"; do
        edate="$(echo "$entry" | awk '{ print $1 }')"
        esize="$(echo "$entry" | awk '{ print $2 }')"
        etype="$(echo "$entry" | awk '{ print $3 }')"
        epath="$(echo "$entry" | cut -d' ' -f4-)"

        idx=$(( idx + 1 ))
        size_gb="$(awk "BEGIN { printf \"%.2f\", $esize / 1073741824 }")"
        local mark=""
        [[ "$epath" == "$last_model" ]] && mark="*"

        printf "%3d  %3s  %-4s %8s  %s\n" "$idx" "$mark" "$etype" "$size_gb" "$epath"

        _INV_PATHS+=("$epath")
        _INV_SIZES+=("$esize")
        _INV_TYPES+=("$etype")
        total_bytes=$(( total_bytes + esize ))
    done

    local total_gb
    total_gb="$(awk "BEGIN { printf \"%.2f\", $total_bytes / 1073741824 }")"
    echo ""
    echo "Model count : $idx"
    echo "Total size  : $total_gb GB"
    echo ""
    echo "* in Cur column = remembered model"
}

export_inventory_csv() {
    local sort_mode="${1:-newest}"
    inventory_core "$sort_mode" || return 1

    # Before the loop: zsh's "local x", run again in the same function, prints x=value,
    # and here that output would go into the CSV
    local size_gb
    {
        echo "Index,Type,SizeGB,Path"
        for (( i = 1; i <= ${#_INV_PATHS[@]}; i++ )); do
            size_gb="$(awk "BEGIN { printf \"%.2f\", ${_INV_SIZES[$i]} / 1073741824 }")"
            printf "%d,%s,%s,%s\n" "$i" "${_INV_TYPES[$i]}" "$size_gb" "${_INV_PATHS[$i]}"
        done
    } > "$INVENTORY_CSV"

    log_info "Exported inventory to: $INVENTORY_CSV"
}

delete_model_by_inventory_index() {
    local sort_mode="${1:-newest}"
    inventory_core "$sort_mode" || return 1
    [[ ${#_INV_PATHS[@]} -eq 0 ]] && return 1

    local idx
    read -r "idx?Enter inventory index to delete: "
    [[ -z "$idx" ]] && return 1

    if [[ "$idx" -lt 1 || "$idx" -gt "${#_INV_PATHS[@]}" ]]; then
        log_error "Invalid inventory index."
        return 1
    fi

    local target="${_INV_PATHS[$idx]}"
    [[ "$target" == "${LAST_MODEL_FILE:-}" ]] && log_warn "This is the remembered current model."
    echo "Selected:"
    echo "  $target"

    confirm_keyword "DELETE" || return 0

    rm -rf "$target"
    if [[ -e "$target" ]]; then
        log_error "Failed to delete model."
        return 1
    fi
    log_info "Model deleted."
}

inventory_manager() {
    banner "Model inventory manager"
    load_last_selection 2>/dev/null
    local inv_mode="newest"
    local choice

    while true; do
        echo ""
        echo "=================================================="
        echo "Model inventory"
        echo "=================================================="
        echo "  1) View newest first"
        echo "  2) View largest first"
        echo "  3) View path/name order"
        echo "  4) Export current inventory to CSV"
        echo "  5) Delete model by index"
        echo "  6) Back"
        echo "=================================================="
        read -r "choice?Enter selection [1-6]: "

        case "$choice" in
            1) inv_mode="newest";  inventory_core newest ;;
            2) inv_mode="largest"; inventory_core largest ;;
            3) inv_mode="name";    inventory_core name ;;
            4) export_inventory_csv "$inv_mode" ;;
            5) delete_model_by_inventory_index "$inv_mode" ;;
            6) return 0 ;;
            *) echo "Invalid selection." ;;
        esac
    done
}

# ============================================================================
# Section N: Doctor diagnostics
# ============================================================================

DOCTOR_WARN=0
DOCTOR_FAIL=0

doctor_ok()   { printf "%s[OK]%s   %s\n" "$(c_green)" "$(c_reset)" "$1"; }
doctor_warn() { printf "%s[WARN]%s %s\n" "$(c_yellow)" "$(c_reset)" "$1"; DOCTOR_WARN=$(( DOCTOR_WARN + 1 )); }
doctor_fail() { printf "%s[FAIL]%s %s\n" "$(c_red)" "$(c_reset)" "$1"; DOCTOR_FAIL=$(( DOCTOR_FAIL + 1 )); }

doctor_chip() {
    detect_chip 2>/dev/null
    if [[ "$CHIP_NAME" != "Unknown" ]]; then
        doctor_ok "Chip: $CHIP_NAME ($CHIP_FAMILY, $MEM_BANDWIDTH)"
    else
        doctor_fail "Apple Silicon not detected"
    fi
}

doctor_ram() {
    detect_system_ram
    if [[ "$MEM_TOTAL_GB" -ge 64 ]]; then
        doctor_ok "RAM: ${MEM_TOTAL_GB} GB"
    elif [[ "$MEM_TOTAL_GB" -ge 32 ]]; then
        doctor_warn "RAM: ${MEM_TOTAL_GB} GB (64GB+ recommended for large models)"
    else
        doctor_warn "RAM: ${MEM_TOTAL_GB} GB (may only support small models)"
    fi
}

doctor_macos() {
    detect_macos_version
    doctor_ok "macOS: $MACOS_VERSION"
}

doctor_homebrew() {
    if command -v brew &>/dev/null; then
        doctor_ok "Homebrew installed"
    else
        doctor_fail "Homebrew not installed"
    fi
}

doctor_python() {
    if command -v python3 &>/dev/null; then
        doctor_ok "Python: $(python3 --version 2>&1)"
    else
        doctor_fail "python3 not found"
    fi
}

doctor_venv() {
    if [[ -d "$VENV_DIR" && -f "$VENV_DIR/bin/activate" ]]; then
        doctor_ok "Virtual environment: $VENV_DIR"
    else
        doctor_warn "Virtual environment not found: $VENV_DIR"
    fi
}

doctor_mlx() {
    if [[ -f "$VENV_DIR/bin/activate" ]]; then
        source "$VENV_DIR/bin/activate" 2>/dev/null
        if python3 -c "import mlx.core" &>/dev/null; then
            local backend
            backend="$(python3 -c "import mlx.core as mx; print(mx.default_device())" 2>/dev/null)"
            if [[ "$backend" == *"gpu"* ]]; then
                doctor_ok "MLX: GPU backend active"
            else
                doctor_warn "MLX: CPU backend (expected GPU)"
            fi
        else
            doctor_warn "MLX not installed in venv"
        fi
    else
        doctor_warn "Cannot check MLX (venv not found)"
    fi
}

doctor_ollama() {
    if command -v ollama &>/dev/null; then
        doctor_ok "Ollama installed"
    else
        doctor_warn "Ollama not installed (optional fallback)"
    fi
}

doctor_models() {
    [[ -d "$MODEL_DIR" ]] || { doctor_warn "Model directory not found: $MODEL_DIR"; return; }

    local mlx_count=0 gguf_count=0
    for d in "$MODEL_DIR"/*(N/); do
        [[ -f "$d/config.json" || -f "$d/weights.npz" ]] && mlx_count=$(( mlx_count + 1 ))
    done
    gguf_count="$(find "$MODEL_DIR" -name "*.gguf" -type f 2>/dev/null | wc -l | tr -d ' ')"

    if [[ "$mlx_count" -gt 0 || "$gguf_count" -gt 0 ]]; then
        doctor_ok "Models found: $mlx_count MLX, $gguf_count GGUF"
    else
        doctor_warn "No models found under $MODEL_DIR"
    fi
}

doctor_state() {
    [[ -f "$LAST_SELECTION_FILE" ]] && doctor_ok "$LAST_SELECTION_FILE found" || doctor_warn "$LAST_SELECTION_FILE not found"
    [[ -f "runtime.env" ]] && doctor_ok "runtime.env found" || doctor_warn "runtime.env not found"

    if [[ -f "$DEFAULT_PRESET_FILE" ]]; then
        local default_name=""
        while IFS='=' read -r key value; do
            [[ "$key" == "DEFAULT_PRESET" ]] && default_name="$value"
        done < "$DEFAULT_PRESET_FILE"
        if [[ -n "$default_name" && -f "$PRESET_DIR/${default_name}.env" ]]; then
            doctor_ok "Default preset valid: $default_name"
        else
            doctor_warn "Default preset missing or invalid"
        fi
    else
        doctor_warn "default-preset.env not found"
    fi
}

doctor_launchagent() {
    local plist="$HOME/Library/LaunchAgents/com.llama-manager.server.plist"
    if [[ -f "$plist" ]]; then
        doctor_ok "LaunchAgent installed"
        if launchctl list | grep -q "com.llama-manager.server" 2>/dev/null; then
            doctor_ok "LaunchAgent loaded"
        else
            doctor_warn "LaunchAgent not loaded"
        fi
    else
        doctor_warn "LaunchAgent not installed"
    fi
}

doctor_memory_pressure() {
    check_memory_pressure 2>/dev/null && doctor_ok "Memory pressure: normal" || doctor_warn "Memory pressure: elevated"
}

doctor() {
    banner "Doctor / Diagnostics"
    DOCTOR_WARN=0
    DOCTOR_FAIL=0

    doctor_chip
    doctor_ram
    doctor_macos
    doctor_memory_pressure
    doctor_homebrew
    doctor_python
    doctor_venv
    doctor_mlx
    doctor_ollama
    doctor_models
    doctor_state
    doctor_launchagent

    echo ""
    echo "=================================================="
    echo "Doctor summary"
    echo "=================================================="
    echo "Warnings : $DOCTOR_WARN"
    echo "Failures : $DOCTOR_FAIL"
    if [[ "$DOCTOR_FAIL" -eq 0 ]]; then
        printf "Status   : %sPASS%s\n" "$(c_green)" "$(c_reset)"
    else
        printf "Status   : %sCHECK ISSUES ABOVE%s\n" "$(c_red)" "$(c_reset)"
    fi
    echo "=================================================="
}

# ============================================================================
# Section O: Reset functions
# ============================================================================

reset_venv() {
    clean_dir "$VENV_DIR"
    rm -f "$VENV_FLAG_FILE"
    log_info "Virtual environment removed."
}

reset_runtime_only() {
    rm -f runtime.env runtime-config.json "$LAST_SELECTION_FILE"
    log_info "Runtime state removed."
}

reset_logs_only() {
    [[ -d "$LOG_DIR" ]] && rm -rf "$LOG_DIR"
    # The session log was in LOG_DIR: appending to it now would fail and stop the menu
    LOG_FILE=""
    log_info "Logs removed."
}

reset_full() {
    reset_venv
    reset_runtime_only
    log_info "Full reset complete."
}

delete_one_model() {
    [[ -d "$MODEL_DIR" ]] || { log_error "Model directory not found: $MODEL_DIR"; return 1; }

    local -a models=()

    # MLX directories
    for d in "$MODEL_DIR"/*(N/); do
        [[ -f "$d/config.json" || -f "$d/weights.npz" ]] && models+=("$d")
    done

    # GGUF files
    while IFS= read -r f; do
        [[ -n "$f" ]] && models+=("$f")
    done < <(find "$MODEL_DIR" -name "*.gguf" -type f 2>/dev/null)

    [[ ${#models[@]} -eq 0 ]] && { log_error "No models found."; return 1; }

    for (( i = 1; i <= ${#models[@]}; i++ )); do
        printf "  %d) %s\n" "$i" "${models[$i]}"
    done

    local choice
    read -r "choice?Enter selection [1-${#models[@]}]: "
    if [[ "$choice" -lt 1 || "$choice" -gt "${#models[@]}" ]] 2>/dev/null; then
        log_error "Invalid selection."
        return 1
    fi

    local target="${models[$choice]}"
    echo "Selected:"
    echo "  $target"
    confirm_keyword "DELETE" || return 0

    rm -rf "$target"
    [[ -e "$target" ]] && { log_error "Failed to delete model."; return 1; }
    log_info "Model deleted."
}

delete_all_models() {
    [[ -d "$MODEL_DIR" ]] || { log_error "Model directory not found: $MODEL_DIR"; return 1; }
    rm -rf "$MODEL_DIR"/*(N)
    log_info "All models removed."
}

# ============================================================================
# Section P: LaunchAgent management (macOS equivalent of systemd)
# ============================================================================

LAUNCHAGENT_LABEL="com.llama-manager.server"
LAUNCHAGENT_PLIST="$HOME/Library/LaunchAgents/${LAUNCHAGENT_LABEL}.plist"

install_launchagent() {
    banner "Install LaunchAgent"

    local start_script="$SCRIPT_DIR/start-referee.zsh"
    if [[ ! -f "$start_script" ]]; then
        log_error "start-referee.zsh not found at $start_script"
        return 1
    fi

    ensure_dir "$HOME/Library/LaunchAgents"

    cat > "$LAUNCHAGENT_PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>${LAUNCHAGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>/bin/zsh</string>
        <string>${start_script}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>/tmp/llama-manager-server.log</string>
    <key>StandardErrorPath</key>
    <string>/tmp/llama-manager-server.err</string>
</dict>
</plist>
EOF

    launchctl load "$LAUNCHAGENT_PLIST" 2>/dev/null || true

    log_info "LaunchAgent installed and loaded."
    log_info "Server will auto-start on login."
    log_info "View logs: tail -f /tmp/llama-manager-server.log"
}

remove_launchagent() {
    banner "Remove LaunchAgent"

    if [[ ! -f "$LAUNCHAGENT_PLIST" ]]; then
        log_warn "LaunchAgent not installed."
        return 0
    fi

    launchctl unload "$LAUNCHAGENT_PLIST" 2>/dev/null || true
    rm -f "$LAUNCHAGENT_PLIST"
    log_info "LaunchAgent removed."
}

launchagent_status() {
    banner "LaunchAgent Status"
    if [[ ! -f "$LAUNCHAGENT_PLIST" ]]; then
        log_warn "LaunchAgent not installed."
        return 0
    fi
    launchctl list | grep "$LAUNCHAGENT_LABEL" || log_warn "LaunchAgent not running."
}

launchagent_logs() {
    local logfile="/tmp/llama-manager-server.log"
    local errfile="/tmp/llama-manager-server.err"
    if [[ -f "$logfile" ]]; then
        echo "=== stdout (last 50 lines) ==="
        tail -n 50 "$logfile"
    fi
    if [[ -f "$errfile" ]]; then
        echo ""
        echo "=== stderr (last 20 lines) ==="
        tail -n 20 "$errfile"
    fi
    [[ -f "$logfile" || -f "$errfile" ]] || log_warn "No log files found."
}

# ============================================================================
# Section Q: Shell aliases
# ============================================================================

install_aliases() {
    banner "Shell Aliases"

    local start_script="$SCRIPT_DIR/start-referee.zsh"
    local aliases_block
    aliases_block="$(cat <<ALIASES

# --- Llama Manager aliases ---
alias referee='${start_script}'
alias referee-nano='${start_script} --nano'
alias referee-stop='pkill -f mlx_lm.server'
alias referee-status='curl -s http://localhost:8080/v1/models | python3 -m json.tool'
alias referee-bench='${start_script} --benchmark'
# --- end Llama Manager ---
ALIASES
)"

    echo "The following aliases will be added to ~/.zshrc:"
    echo "$aliases_block"
    echo ""

    if ! confirm_yes_no "Add these aliases to ~/.zshrc?"; then
        echo ""
        echo "You can add them manually later:"
        echo "$aliases_block"
        return 0
    fi

    if grep -q "Llama Manager aliases" "$HOME/.zshrc" 2>/dev/null; then
        log_info "Aliases already present in ~/.zshrc"
    else
        echo "$aliases_block" >> "$HOME/.zshrc"
        log_info "Aliases added to ~/.zshrc"
        log_info "Run 'source ~/.zshrc' or open a new terminal to use them."
    fi
}
