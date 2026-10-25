#!/usr/bin/env bash
# ============================================================================
# common.sh — Shared function library for Llama Manager (Fedora / AMD Vulkan)
#
# Target hardware: ASUS ROG Flow Z13 2025
#   - AMD Ryzen AI MAX+ 395
#   - Radeon 8060S (gfx1151)
#   - 128 GB unified LPDDR5X
#
# Target OS: Fedora 42
# Backend:   llama.cpp with Vulkan (RADV)
#
# Usage: source this file from other scripts; do not execute directly.
# ============================================================================

# Guard against direct execution
if [[ "${BASH_SOURCE[0]}" == "${0}" ]]; then
    echo "ERROR: common.sh must be sourced, not executed directly."
    exit 1
fi

# ============================================================================
# Section A: Constants and defaults
# ============================================================================

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BUILD_DIR="${BUILD_DIR:-$SCRIPT_DIR/build}"
MODEL_DIR="${MODEL_DIR:-$SCRIPT_DIR/models}"
PRESET_DIR="${PRESET_DIR:-$SCRIPT_DIR/presets}"
LOG_DIR="${LOG_DIR:-$SCRIPT_DIR/logs}"
LAST_SELECTION_FILE="${LAST_SELECTION_FILE:-$SCRIPT_DIR/last-selection.env}"
DEFAULT_PRESET_FILE="${DEFAULT_PRESET_FILE:-$SCRIPT_DIR/default-preset.env}"
INVENTORY_CSV="${INVENTORY_CSV:-$SCRIPT_DIR/model-inventory.csv}"
# Runtime state is written next to the scripts, not into the caller's CWD
RUNTIME_ENV_FILE="${RUNTIME_ENV_FILE:-$SCRIPT_DIR/runtime.env}"
RUNTIME_JSON_FILE="${RUNTIME_JSON_FILE:-$SCRIPT_DIR/runtime-config.json}"
RUN_SCRIPT_FILE="${RUN_SCRIPT_FILE:-$SCRIPT_DIR/run-selected-model.sh}"
SERVER_HOST="${SERVER_HOST:-127.0.0.1}"
SERVER_PORT="${SERVER_PORT:-8080}"
OPEN_BROWSER="${OPEN_BROWSER:-1}"
ENABLE_LOGGING="${ENABLE_LOGGING:-1}"
LLAMA_REPO="${LLAMA_REPO:-https://github.com/ggml-org/llama.cpp}"
# RAM left to the OS when sizing the GPU memory pool (ttm.pages_limit)
OS_MEM_RESERVE_GB="${OS_MEM_RESERVE_GB:-8}"
# PID and start time of each llama-server this TUI launched (one line each), so
# referee-stop can stop them without matching by name (Herd runs its own llama-server)
SERVER_PID_FILE="${SERVER_PID_FILE:-${XDG_RUNTIME_DIR:-$SCRIPT_DIR}/llama-manager-server.pid}"

# Flag file for idempotent setup (kernel parameters are checked from their effective value)
# v3: package list gained spirv-headers-devel (llama.cpp's ggml-vulkan has required
# SPIRV-Headers since 2026-05) and openssl-devel replaced libcurl-devel, so older
# setups re-run the install
DEPS_FLAG_FILE="${SCRIPT_DIR}/.deps-installed-v3"

# AMD Vulkan ICD — force RADV driver
export AMD_VULKAN_ICD=RADV

# ============================================================================
# Section B: Colors and logging
# ============================================================================

_HAS_COLOR=0
if [[ -t 1 ]]; then
    _HAS_COLOR=1
fi

c_green()  { [[ "$_HAS_COLOR" -eq 1 ]] && printf '\033[0;32m' || true; }
c_yellow() { [[ "$_HAS_COLOR" -eq 1 ]] && printf '\033[0;33m' || true; }
c_red()    { [[ "$_HAS_COLOR" -eq 1 ]] && printf '\033[0;31m' || true; }
c_cyan()   { [[ "$_HAS_COLOR" -eq 1 ]] && printf '\033[0;36m' || true; }
c_bold()   { [[ "$_HAS_COLOR" -eq 1 ]] && printf '\033[1m' || true; }
c_reset()  { [[ "$_HAS_COLOR" -eq 1 ]] && printf '\033[0m' || true; }

# The LOG_FILE test is written "[[ -z ]] || ..." so a helper still returns 0 when
# logging is off; "[[ -n ]] && ..." would return 1 and stop a set -e caller.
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
    read -rp "Press Enter to continue..."
}

confirm_yes_no() {
    local prompt="${1:-Continue?}"
    local answer
    read -rp "$prompt [y/N]: " answer
    [[ "$answer" =~ ^[Yy]$ ]]
}

confirm_keyword() {
    local keyword="${1:-YES}"
    local prompt="${2:-Type $keyword to continue: }"
    local answer
    read -rp "$prompt" answer
    [[ "${answer^^}" == "${keyword^^}" ]]
}

# ============================================================================
# Section C: Repository catalog
# ============================================================================

REPO_CATALOG=(
    "bartowski/Llama-3.3-70B-Instruct-GGUF"
    "bartowski/Qwen2.5-14B-Instruct-GGUF"
    "bartowski/Qwen2.5-Coder-14B-Instruct-GGUF"
    "lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF"
    "TheBloke/Mistral-7B-Instruct-v0.2-GGUF"
    "unsloth/Nemotron-3-Nano-30B-A3B-GGUF"
    "unsloth/NVIDIA-Nemotron-3-Super-120B-A12B-GGUF"
)

list_repo_catalog() {
    local i
    for i in "${!REPO_CATALOG[@]}"; do
        printf "  %d) %s\n" "$((i + 1))" "${REPO_CATALOG[$i]}"
    done
    printf "  %d) Enter custom repo\n" "$(( ${#REPO_CATALOG[@]} + 1 ))"
}

resolve_repo_choice() {
    local choice="$1"
    local max="${#REPO_CATALOG[@]}"
    local custom_idx=$(( max + 1 ))

    if [[ "$choice" -ge 1 && "$choice" -le "$max" ]] 2>/dev/null; then
        MODEL_REPO="${REPO_CATALOG[$((choice - 1))]}"
    elif [[ "$choice" -eq "$custom_idx" ]] 2>/dev/null; then
        read -rp "Enter Hugging Face repo (owner/name): " MODEL_REPO
    else
        log_error "Invalid repo selection: $choice"
        return 1
    fi
    [[ -n "${MODEL_REPO:-}" ]] || return 1
}

# ============================================================================
# Section D: Quantization menu
# ============================================================================

list_quant_menu() {
    echo "  1) all GGUF files"
    echo "  2) Q4_K_M"
    echo "  3) Q4_K_S"
    echo "  4) Q5_K_M"
    echo "  5) Q6_K"
    echo "  6) Q8_0"
    echo "  7) IQ4_XS"
    echo "  8) custom pattern"
}

resolve_quant_choice() {
    local choice="$1"
    case "$choice" in
        1) MODEL_PATTERN="*.gguf" ;;
        2) MODEL_PATTERN="*Q4_K_M*.gguf" ;;
        3) MODEL_PATTERN="*Q4_K_S*.gguf" ;;
        4) MODEL_PATTERN="*Q5_K_M*.gguf" ;;
        5) MODEL_PATTERN="*Q6_K*.gguf" ;;
        6) MODEL_PATTERN="*Q8_0*.gguf" ;;
        7) MODEL_PATTERN="*IQ4_XS*.gguf" ;;
        8) read -rp "Enter filename pattern (example *Q4_K_M*.gguf): " MODEL_PATTERN ;;
        *) log_error "Invalid quant selection: $choice"; return 1 ;;
    esac
    [[ -n "${MODEL_PATTERN:-}" ]] || return 1
}

# ============================================================================
# Section E: Dependency checks
# ============================================================================

check_python() {
    banner "Checking Python"
    if ! command -v python3 &>/dev/null; then
        log_error "python3 is not on PATH."
        return 1
    fi
    python3 --version
    log_info "Python OK"
}

check_hf() {
    banner "Checking huggingface_hub"
    if ! python3 -c "import huggingface_hub" &>/dev/null; then
        log_warn "huggingface_hub not installed. Installing..."
        python3 -m pip install --user -U huggingface_hub || { log_error "Failed to install huggingface_hub"; return 1; }
    fi
    log_info "huggingface_hub OK"
}

check_cmake() {
    banner "Checking CMake"
    if ! command -v cmake &>/dev/null; then
        log_error "cmake is not on PATH."
        return 1
    fi
    cmake --version | head -n1
    log_info "CMake OK"
}

# llama.cpp's ggml-vulkan runs find_package(SPIRV-Headers CONFIG REQUIRED) (since
# 2026-05), so configure fails without this CMake package (Fedora: spirv-headers-devel)
spirv_headers_installed() {
    local prefix dir
    for prefix in ${VULKAN_SDK:+"$VULKAN_SDK"} /usr /usr/local; do
        for dir in share/cmake lib64/cmake lib/cmake; do
            [[ -f "$prefix/$dir/SPIRV-Headers/SPIRV-HeadersConfig.cmake" ]] && return 0
        done
    done
    return 1
}

check_vulkan_sdk() {
    banner "Checking Vulkan SDK"
    local missing=()

    command -v vulkaninfo &>/dev/null || missing+=("vulkaninfo (vulkan-tools)")
    command -v glslangValidator &>/dev/null || command -v glslang &>/dev/null || missing+=("glslang")
    command -v glslc &>/dev/null || missing+=("glslc")

    # Check for Vulkan headers
    if [[ ! -f /usr/include/vulkan/vulkan.h ]]; then
        missing+=("vulkan-headers")
    fi
    spirv_headers_installed || missing+=("SPIRV-Headers (spirv-headers-devel)")

    if [[ ${#missing[@]} -gt 0 ]]; then
        log_error "Missing Vulkan components: ${missing[*]}"
        log_error "Run setup.sh to install dependencies, or manually:"
        log_error "  sudo dnf install vulkan-headers vulkan-loader-devel spirv-headers-devel vulkan-tools mesa-vulkan-drivers glslang glslc"
        return 1
    fi
    log_info "Vulkan SDK OK"
}

# ============================================================================
# Section F: GPU detection (AMD / Vulkan)
# ============================================================================

GPU_NAME="Unknown"
GPU_DRIVER="Unknown"
GPU_DRIVER_INFO="Unknown"  # Vulkan driverInfo = driver version (RADV: "Mesa 25.2.7")
GPU_ARCH="Unknown"         # GPU ISA target, e.g. gfx1151
GPU_VRAM_MB=0
GPU_GTT_MB=0        # GTT = system RAM the GPU may map (large on APUs)
GPU_POOL_MB=0       # usable GPU memory = VRAM + GTT
GPU_TYPE="Unknown"  # Vulkan deviceType (INTEGRATED_GPU on APUs)
SYS_RAM_MB=0
UNIFIED_MEM=0

detect_gpu() {
    GPU_NAME="Unknown"
    GPU_DRIVER="Unknown"
    GPU_DRIVER_INFO="Unknown"
    GPU_ARCH="Unknown"
    GPU_TYPE="Unknown"
    GPU_VRAM_MB=0
    GPU_GTT_MB=0
    GPU_POOL_MB=0

    if ! command -v vulkaninfo &>/dev/null; then
        log_warn "vulkaninfo not found — cannot detect GPU."
        return 0
    fi

    local vk_summary=""
    vk_summary="$(vulkaninfo --summary 2>/dev/null)" || {
        log_warn "vulkaninfo failed — cannot detect GPU."
        return 0
    }

    # Parse device name
    local name_line=""
    name_line="$(echo "$vk_summary" | grep -i "deviceName" | head -n1)" || true
    if [[ -n "$name_line" ]]; then
        GPU_NAME="$(echo "$name_line" | sed 's/.*=\s*//')"
    fi

    # Parse driver name
    local driver_line=""
    driver_line="$(echo "$vk_summary" | grep -i "driverName" | head -n1)" || true
    if [[ -n "$driver_line" ]]; then
        GPU_DRIVER="$(echo "$driver_line" | sed 's/.*=\s*//')"
    fi

    # Parse driverInfo: the driver's version string (RADV reports "Mesa 25.2.7"), not the GPU ISA
    local info_line=""
    info_line="$(echo "$vk_summary" | grep -i "driverInfo" | head -n1)" || true
    if [[ -n "$info_line" ]]; then
        GPU_DRIVER_INFO="$(echo "$info_line" | sed 's/.*=\s*//')"
    fi

    # GPU ISA target. RADV's device name ends in "(RADV GFX1151)" up to Mesa 25.x but
    # in "(RADV STRIX_HALO)" from Mesa 26, so fall back to the amdkfd topology, whose
    # gfx_target_version 110501 means gfx1151 (CPU nodes report 0).
    local radv_arch_re='\(RADV[[:space:]]+GFX([0-9A-Fa-f]+)\)'
    if [[ "$GPU_NAME" =~ $radv_arch_re ]]; then
        GPU_ARCH="gfx${BASH_REMATCH[1],,}"
    else
        local gtv=""
        gtv="$(awk '$1 == "gfx_target_version" && $2 > 0 { print $2; exit }' \
            /sys/class/kfd/kfd/topology/nodes/*/properties 2>/dev/null)" || true
        if [[ "$gtv" =~ ^[0-9]+$ ]]; then
            GPU_ARCH="$(printf 'gfx%d%x%x' $(( gtv / 10000 )) $(( gtv / 100 % 100 )) $(( gtv % 100 )))"
        fi
    fi

    # Parse device type (INTEGRATED_GPU on APUs)
    local type_line=""
    type_line="$(echo "$vk_summary" | grep -i "deviceType" | head -n1)" || true
    if [[ -n "$type_line" ]]; then
        GPU_TYPE="$(echo "$type_line" | sed 's/.*=\s*//')"
    fi

    # Read VRAM and GTT from the amdgpu sysfs device dir. On an APU (Strix Halo)
    # VRAM is only the BIOS carve-out; GTT is the system RAM the GPU can map, so
    # the usable pool is VRAM + GTT.
    local vram_path="" dev_dir=""
    vram_path="$(find /sys/class/drm/card*/device/ -name "mem_info_vram_total" 2>/dev/null | head -n1)" || true
    if [[ -n "$vram_path" && -f "$vram_path" ]]; then
        local vram_bytes gtt_bytes
        vram_bytes="$(cat "$vram_path")"
        GPU_VRAM_MB=$(( vram_bytes / 1024 / 1024 ))
        dev_dir="$(dirname "$vram_path")"
        if [[ -f "$dev_dir/mem_info_gtt_total" ]]; then
            gtt_bytes="$(cat "$dev_dir/mem_info_gtt_total")"
            GPU_GTT_MB=$(( gtt_bytes / 1024 / 1024 ))
        fi
    fi

    # Fallback: try nvidia-smi for NVIDIA systems
    if [[ "$GPU_NAME" == "Unknown" ]] && command -v nvidia-smi &>/dev/null; then
        local nv_line=""
        nv_line="$(nvidia-smi --query-gpu=name,memory.total --format=csv,noheader,nounits 2>/dev/null | head -n1)" || true
        if [[ -n "$nv_line" ]]; then
            GPU_NAME="$(echo "$nv_line" | cut -d',' -f1 | xargs)"
            GPU_VRAM_MB="$(echo "$nv_line" | cut -d',' -f2 | xargs)"
        fi
    fi

    GPU_POOL_MB=$(( GPU_VRAM_MB + GPU_GTT_MB ))

    log_info "GPU: $GPU_NAME | Driver: $GPU_DRIVER ($GPU_DRIVER_INFO) | Arch: $GPU_ARCH"
    [[ "$GPU_POOL_MB" -gt 0 ]] && log_info "GPU memory: VRAM ${GPU_VRAM_MB} MB + GTT $GPU_GTT_MB MB = ${GPU_POOL_MB} MB usable"
    return 0
}

detect_system_ram() {
    SYS_RAM_MB=0
    if [[ -f /proc/meminfo ]]; then
        SYS_RAM_MB="$(awk '/MemTotal/ { printf "%d", $2 / 1024 }' /proc/meminfo)"
    fi
    log_info "System RAM: ${SYS_RAM_MB} MB"
}

detect_unified_memory() {
    UNIFIED_MEM=0
    # RADV on an APU (Ryzen AI MAX) = unified memory. Only an integrated GPU is:
    # Vulkan's deviceType INTEGRATED_GPU decides, and a DISCRETE_GPU never is (on a
    # discrete Radeon, GTT > VRAM is normal because amdgpu's default GTT is about half
    # of RAM). MemTotal alone is not reliable either: the BIOS may carve most of the
    # 128 GB out as VRAM. Only when the device type is unknown, fall back to the
    # memory shape: GTT above VRAM (small carve-out + big shared pool) or, with no
    # GTT reading, system RAM + VRAM together reaching 32 GB.
    if [[ "$GPU_DRIVER" =~ [Rr][Aa][Dd][Vv] ]]; then
        if [[ "$GPU_TYPE" =~ INTEGRATED ]]; then
            UNIFIED_MEM=1
        elif [[ ! "$GPU_TYPE" =~ DISCRETE ]] \
            && { [[ "$GPU_GTT_MB" -gt "$GPU_VRAM_MB" ]] \
                || [[ "$GPU_GTT_MB" -eq 0 && $(( SYS_RAM_MB + GPU_VRAM_MB )) -ge 32768 ]]; }; then
            UNIFIED_MEM=1
        fi
    fi
    if [[ "$UNIFIED_MEM" -eq 1 ]]; then
        log_info "Unified memory detected (RAM ${SYS_RAM_MB} MB, GPU pool ${GPU_POOL_MB} MB, APU shared pool)"
    fi
}

get_free_memory_mb() {
    # MemAvailable already counts reclaimable cache
    awk '/^MemAvailable/ { printf "%d", $2 / 1024 }' /proc/meminfo 2>/dev/null || echo 0
}

get_disk_free_gb() {
    local target_dir="${1:-$HOME}"
    df -BG --output=avail "$target_dir" 2>/dev/null | awk 'NR==2 { gsub(/G/, "", $1); print $1 }'
}

check_memory_pressure() {
    # Prefer kernel PSI: "some avg10" = % of the last 10 s in which a task stalled on memory
    local psi_avg10=""
    if [[ -r /proc/pressure/memory ]]; then
        psi_avg10="$(awk '/^some/ { for (i = 2; i <= NF; i++) if ($i ~ /^avg10=/) { sub(/avg10=/, "", $i); print $i } }' /proc/pressure/memory)" || true
    fi

    if [[ -n "$psi_avg10" ]]; then
        if awk -v v="$psi_avg10" 'BEGIN { exit !(v >= 10) }'; then
            log_warn "High memory pressure detected (PSI some avg10 = ${psi_avg10}%)."
            log_warn "Consider closing memory-hungry apps (browsers, IDEs) for best performance."
            return 1
        fi
        return 0
    fi

    # No PSI: fall back to swap usage as the pressure signal
    local swap_used_mb=0
    swap_used_mb="$(awk '/^SwapTotal/ { t = $2 } /^SwapFree/ { f = $2 } END { printf "%d", (t - f) / 1024 }' /proc/meminfo 2>/dev/null)" || swap_used_mb=0
    if [[ "$swap_used_mb" -gt 4096 ]]; then
        log_warn "High memory pressure detected (${swap_used_mb} MB swap in use)."
        log_warn "Consider closing memory-hungry apps (browsers, IDEs) for best performance."
        return 1
    fi
    return 0
}

# ============================================================================
# Section G: Kernel parameters (Z13 / AMD specific)
# ============================================================================
#
# Setup applies one parameter, ttm.pages_limit. It caps TTM's system-RAM
# allocations, and amdgpu sizes GTT (the RAM the GPU can map) from it. The default
# is about half of RAM, which starves large models on a unified-memory APU. Older
# versions also added ttm.page_pool_size (it only sizes TTM's cache of freed pages,
# not GTT) and amdgpu.sg_display=0 / amdgpu.noretry=0, which AMD's Strix Halo
# guidance does not use; the doctor warns while any of them is still set.

# Kernel parameters setup applied, or found configured, that wait for a reboot
KERNEL_REBOOT_PENDING=()

# MemTotal in KiB (0 if unreadable)
get_mem_total_kb() {
    local v=""
    v="$(awk '/^MemTotal:/ { print $2 }' /proc/meminfo 2>/dev/null)" || v=""
    [[ "$v" =~ ^[0-9]+$ ]] || v=0
    echo "$v"
}

# Effective TTM page limit (4 KiB pages) from sysfs. 0 means unknown: ttm is not
# loaded, or no GPU driver has initialized it yet (it reads 0 until one does)
get_ttm_pages_limit() {
    local v=""
    v="$(cat /sys/module/ttm/parameters/pages_limit 2>/dev/null)" || v=""
    [[ "$v" =~ ^[0-9]+$ ]] || v=0
    echo "$v"
}

# Succeeds when the TTM limit ($1 pages) is above the kernel default of half of
# RAM ($2 = MemTotal in KiB)
is_ttm_limit_raised() {
    [[ "$2" -gt 0 && $(( $1 * 4 )) -gt $(( $2 * 55 / 100 )) ]]
}

# Succeeds when kernel command line $1 has a word matching glob $2 (e.g. "ttm.pages_limit=*")
_cmdline_has() {
    local word
    local -a words=()
    read -ra words <<< "$1"
    for word in ${words[@]+"${words[@]}"}; do
        [[ "$word" == $2 ]] && return 0
    done
    return 1
}

# Running kernel's command line
_current_cmdline() {
    cat /proc/cmdline 2>/dev/null || true
}

# Next boot's command line: grubby --update-kernel=ALL rewrites /etc/kernel/cmdline
_next_boot_cmdline() {
    cat /etc/kernel/cmdline 2>/dev/null || true
}

# "options ttm ... pages_limit=" in modprobe.d (AMD's amd-ttm writes /etc/modprobe.d/ttm.conf)
ttm_limit_in_modprobe_d() {
    local f
    for f in /etc/modprobe.d/*.conf /run/modprobe.d/*.conf /usr/local/lib/modprobe.d/*.conf /usr/lib/modprobe.d/*.conf; do
        [[ -r "$f" ]] || continue
        grep -qE '^[[:space:]]*options[[:space:]]+ttm[[:space:]](.*[[:space:]])?pages_limit=' "$f" && return 0
    done
    return 1
}

# Succeeds when ttm.pages_limit is set on the current or next-boot command line or in modprobe.d
is_ttm_limit_configured() {
    _cmdline_has "$(_current_cmdline)" "ttm.pages_limit=*" \
        || _cmdline_has "$(_next_boot_cmdline)" "ttm.pages_limit=*" \
        || ttm_limit_in_modprobe_d
}

setup_kernel_params() {
    banner "Kernel Parameters"

    # ttm.pages_limit in 4 KiB pages: (MemTotal - OS_MEM_RESERVE_GB) / 4 KiB
    local total_kb pool_pages ttm_pages cmdline
    total_kb="$(get_mem_total_kb)"
    pool_pages=$(( (total_kb - OS_MEM_RESERVE_GB * 1024 * 1024) / 4 ))
    if [[ "$pool_pages" -le 0 ]]; then
        log_warn "System RAM too small for ttm.pages_limit with ${OS_MEM_RESERVE_GB} GB OS reserve. Skipping."
        return 0
    fi

    # Decide from the limit in effect (sysfs), not from /proc/cmdline alone: AMD's
    # amd-ttm sets it through modprobe.d. A value configured anywhere is kept, since
    # a second copy on the command line would override it (kmod applies those last).
    ttm_pages="$(get_ttm_pages_limit)"
    if is_ttm_limit_raised "$ttm_pages" "$total_kb"; then
        log_info "ttm.pages_limit active: ${ttm_pages} pages ($(( ttm_pages / 262144 )) GB). Nothing to change."
        return 0
    fi
    if is_ttm_limit_configured; then
        cmdline="$(_current_cmdline)"
        if _cmdline_has "$cmdline" "ttm.pages_limit=*" && [[ "$ttm_pages" -gt 0 ]]; then
            log_info "ttm.pages_limit is set on the kernel command line (${ttm_pages} pages active). Keeping it."
        elif _cmdline_has "$cmdline" "ttm.pages_limit=*"; then
            log_info "ttm.pages_limit is set on the kernel command line. Keeping it (the ttm module is not loaded, so the limit in effect cannot be read)."
        else
            log_info "ttm.pages_limit is already configured for the next boot (grubby or modprobe.d). Keeping it."
            KERNEL_REBOOT_PENDING+=("ttm.pages_limit")
        fi
        return 0
    fi

    log_warn "ttm.pages_limit not set: GPU memory (GTT) is capped near half of RAM."
    log_warn "ttm.pages_limit=${pool_pages} (RAM minus ${OS_MEM_RESERVE_GB} GB) gives the Ryzen AI MAX a full-size unified memory pool."
    echo ""

    if ! confirm_yes_no "Apply ttm.pages_limit=${pool_pages} via grubby? (requires sudo)"; then
        log_warn "Skipping kernel parameter setup."
        return 0
    fi

    sudo grubby --update-kernel=ALL --args="ttm.pages_limit=${pool_pages}" || {
        log_error "Failed to update kernel parameters."
        return 1
    }

    KERNEL_REBOOT_PENDING+=("ttm.pages_limit=${pool_pages}")
    log_info "Kernel parameter applied: ttm.pages_limit=${pool_pages}"
    log_warn "A REBOOT is required for kernel parameters to take effect."
}


# ============================================================================
# Section H: System dependency installation
# ============================================================================

install_system_deps() {
    banner "System Dependencies"

    if [[ -f "$DEPS_FLAG_FILE" ]]; then
        log_info "System dependencies already installed (flag file exists). Skipping."
        return 0
    fi

    # spirv-headers-devel: ggml-vulkan's CMake requires SPIRV-Headers.
    # openssl-devel: llama.cpp's HTTPS support (LLAMA_OPENSSL); LLAMA_CURL is
    # deprecated and ignored upstream, so libcurl-devel is no longer needed.
    local packages=(
        git cmake ninja-build gcc-c++ make
        vulkan-headers vulkan-loader-devel spirv-headers-devel
        vulkan-tools mesa-vulkan-drivers
        glslang glslc
        python3 python3-pip
        curl wget openssl-devel
    )

    log_info "Installing: ${packages[*]}"
    sudo dnf install -y "${packages[@]}" || {
        log_error "dnf install failed."
        return 1
    }

    touch "$DEPS_FLAG_FILE"
    log_info "System dependencies installed."
}

# ============================================================================
# Section I: Binary discovery
# ============================================================================

SERVER_EXE=""
CLI_EXE=""
BENCH_EXE=""

find_binaries() {
    SERVER_EXE=""
    CLI_EXE=""
    BENCH_EXE=""

    # BUILD_DIR first (current layout); llama.cpp/build kept for older installs
    local search_dirs=(
        "$BUILD_DIR/bin"
        "$BUILD_DIR/bin/Release"
        "$BUILD_DIR"
        "$SCRIPT_DIR/llama.cpp/build/bin"
        "$SCRIPT_DIR/llama.cpp/build/bin/Release"
        "$SCRIPT_DIR/llama.cpp/build"
    )

    local dir
    for dir in "${search_dirs[@]}"; do
        [[ -x "$dir/llama-server" ]] && [[ -z "$SERVER_EXE" ]] && SERVER_EXE="$dir/llama-server"
        [[ -x "$dir/llama-cli" ]]    && [[ -z "$CLI_EXE" ]]    && CLI_EXE="$dir/llama-cli"
        [[ -x "$dir/llama-bench" ]]  && [[ -z "$BENCH_EXE" ]]  && BENCH_EXE="$dir/llama-bench"
    done

    if [[ -z "$SERVER_EXE" && -z "$CLI_EXE" ]]; then
        log_error "Could not find llama-server or llama-cli under $BUILD_DIR. Run setup.sh to build llama.cpp."
        return 1
    fi

    [[ -z "$SERVER_EXE" ]] || log_info "llama-server: $SERVER_EXE"
    [[ -z "$CLI_EXE" ]]    || log_info "llama-cli:    $CLI_EXE"
}

# ----------------------------------------------------------------------------
# Flag probing. Upstream removed llama-server's --no-mmap and llama-bench's -mmp
# on 2026-09-09 (14a9d09f75); their replacement, --load-mode none (-lm none),
# exists from b10105 on. llama-server's -fa was a switch until b6325, which made
# it take a value ("FA", shown as [on|off|auto] from b6393). So the forms are
# read from each binary's own --help.
# ----------------------------------------------------------------------------

SERVER_LOAD_ARGS=()   # no-mmap form the resolved llama-server accepts
SERVER_FA_ARGS=()     # flash-attention form the resolved llama-server accepts
BENCH_LOAD_ARGS=()    # no-mmap form the resolved llama-bench accepts
_PROBED_SERVER_EXE=""
_PROBED_BENCH_EXE=""

# --help text of binary $1, or nothing if it fails or hangs. Kept in a variable
# and matched with here-strings, so pipefail and SIGPIPE cannot fake a miss.
_binary_help_text() {
    local help=""
    if command -v timeout &>/dev/null; then
        help="$(timeout -k 5 20 "$1" --help 2>&1 < /dev/null)" || true
    else
        help="$("$1" --help 2>&1 < /dev/null)" || true
    fi
    printf '%s\n' "$help"
}

# The --help line that defines option $2 ("-lm,   --load-mode MODE ...",
# "--mmap, --no-mmap ...", "  -mmp, --mmap <0|1> ..."), not a description that
# mentions it: definitions start in the first columns, descriptions are indented
_help_option_line() {
    grep -m1 -E -- "^[[:space:]]{0,4}(-[-[:alnum:]]+,[[:space:]]*)*$2([[:space:],]|\$)" <<< "$1" || true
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
    local fa_line
    SERVER_LOAD_ARGS=()
    SERVER_FA_ARGS=()
    if [[ -n "$(_help_option_line "$1" --load-mode)" ]]; then
        SERVER_LOAD_ARGS=(--load-mode none)
    elif [[ -n "$(_help_option_line "$1" --no-mmap)" ]]; then
        SERVER_LOAD_ARGS=(--no-mmap)
    fi
    # Any value hint means -fa takes a value, and every such build accepts "on"
    fa_line="$(_help_option_line "$1" --flash-attn)"
    if [[ -n "$fa_line" ]]; then
        if _help_line_has_value_hint "$fa_line"; then
            SERVER_FA_ARGS=(-fa on)
        else
            SERVER_FA_ARGS=(-fa)
        fi
    fi
}

# Probe SERVER_EXE once (re-probed only when the resolved path changes)
probe_server_flags() {
    [[ -n "$SERVER_EXE" ]] || return 0
    [[ "$SERVER_EXE" != "$_PROBED_SERVER_EXE" ]] || return 0
    _PROBED_SERVER_EXE="$SERVER_EXE"

    local help
    help="$(_binary_help_text "$SERVER_EXE")"
    _server_flag_forms "$help"
    if [[ -z "${help//[[:space:]]/}" ]]; then
        log_warn "llama-server --help gave no output; launching without load-mode / flash-attention flags."
    fi
    log_info "llama-server flags: ${SERVER_LOAD_ARGS[*]:-(default load mode)} ${SERVER_FA_ARGS[*]:-(default flash attention)}"
}

# Probe BENCH_EXE once; -fa 1 is valid for every llama-bench, so only the load mode varies
probe_bench_flags() {
    [[ -n "$BENCH_EXE" ]] || return 0
    [[ "$BENCH_EXE" != "$_PROBED_BENCH_EXE" ]] || return 0
    _PROBED_BENCH_EXE="$BENCH_EXE"

    local help
    help="$(_binary_help_text "$BENCH_EXE")"
    BENCH_LOAD_ARGS=()
    if [[ -n "$(_help_option_line "$help" --load-mode)" ]]; then
        BENCH_LOAD_ARGS=(-lm none)
    elif [[ -n "$(_help_option_line "$help" --mmap)" ]]; then
        BENCH_LOAD_ARGS=(-mmp 0)
    fi
    log_info "llama-bench flags: ${BENCH_LOAD_ARGS[*]:-(default load mode)}"
}

# ============================================================================
# Section J: Model size detection
# ============================================================================

MODEL_SIZE_BYTES=0
MODEL_SIZE_GB="0"

# Succeeds for a model's entry file: a single-file GGUF or shard 1 of a split set
# (name-00001-of-00003.gguf), from which llama.cpp loads the other shards
is_gguf_entry_file() {
    local bname="${1##*/}"
    if [[ "$bname" =~ -([0-9]+)-of-[0-9]+\.gguf$ ]] && (( 10#${BASH_REMATCH[1]} != 1 )); then
        return 1
    fi
    return 0
}

detect_model_size() {
    local file="$1"
    if [[ ! -f "$file" ]]; then
        log_error "Model file not found: $file"
        return 1
    fi
    local bname
    bname="$(basename "$file")"
    # For split GGUFs (e.g. model-00001-of-00004.gguf), sum all shards
    if [[ "$bname" =~ ^(.*)-[0-9]+-of-([0-9]+)\.gguf$ ]]; then
        local prefix="${BASH_REMATCH[1]}"
        local dir
        dir="$(dirname "$file")"
        MODEL_SIZE_BYTES=0
        while IFS= read -r -d '' shard; do
            local s
            s="$(stat --printf='%s' "$shard" 2>/dev/null)" || s=0
            MODEL_SIZE_BYTES=$(( MODEL_SIZE_BYTES + s ))
        done < <(find -H "$dir" -name "${prefix}-*-of-*.gguf" -print0 2>/dev/null)
    else
        MODEL_SIZE_BYTES="$(stat --printf='%s' "$file" 2>/dev/null)" || MODEL_SIZE_BYTES=0
    fi
    if [[ "$MODEL_SIZE_BYTES" -gt 0 ]]; then
        MODEL_SIZE_GB="$(awk "BEGIN { printf \"%.2f\", $MODEL_SIZE_BYTES / 1073741824 }")"
    else
        MODEL_SIZE_GB="0"
    fi
}

# ============================================================================
# Section K: Runtime profiles (unified memory + discrete VRAM tiers)
# ============================================================================

TRY1_NGL=80;  TRY1_CTX=4096
TRY2_NGL=50;  TRY2_CTX=3072
TRY3_NGL=20;  TRY3_CTX=2048
TRY4_NGL=0;   TRY4_CTX=2048
TRY5_NGL=0;   TRY5_CTX=1536

apply_runtime_profile() {
    if [[ "$UNIFIED_MEM" -eq 1 ]]; then
        _apply_unified_profile
    else
        _apply_vram_profile
    fi
}

_apply_unified_profile() {
    # Tiers are based on headroom = measured GPU pool (VRAM + GTT) minus model size.
    # On a full 128 GB pool this reproduces the old fixed model-size cutoffs
    # (20 / 50 / 80 / 110 GB); a smaller pool (BIOS carve-out, no ttm params)
    # shifts the tiers down automatically.
    local model_gb_int pool_gb headroom_gb
    model_gb_int="${MODEL_SIZE_GB%%.*}"
    [[ -z "$model_gb_int" || "$model_gb_int" -eq 0 ]] && model_gb_int=1

    if [[ "$GPU_POOL_MB" -gt 0 ]]; then
        pool_gb=$(( GPU_POOL_MB / 1024 ))
    elif [[ "$SYS_RAM_MB" -gt 0 ]]; then
        pool_gb=$(( SYS_RAM_MB / 1024 ))
    else
        pool_gb=128
    fi
    headroom_gb=$(( pool_gb - model_gb_int ))

    if [[ "$headroom_gb" -ge 108 ]]; then
        # Small models — fully offloaded, large context
        TRY1_NGL=999; TRY1_CTX=32768
        TRY2_NGL=999; TRY2_CTX=16384
        TRY3_NGL=999; TRY3_CTX=8192
        TRY4_NGL=999; TRY4_CTX=4096
        TRY5_NGL=999; TRY5_CTX=2048
    elif [[ "$headroom_gb" -ge 78 ]]; then
        # Medium models — fully offloaded, moderate context
        TRY1_NGL=999; TRY1_CTX=16384
        TRY2_NGL=999; TRY2_CTX=8192
        TRY3_NGL=999; TRY3_CTX=4096
        TRY4_NGL=999; TRY4_CTX=2048
        TRY5_NGL=999; TRY5_CTX=1024
    elif [[ "$headroom_gb" -ge 48 ]]; then
        # Large models — fully offloaded, conservative context
        TRY1_NGL=999; TRY1_CTX=8192
        TRY2_NGL=999; TRY2_CTX=4096
        TRY3_NGL=999; TRY3_CTX=2048
        TRY4_NGL=999; TRY4_CTX=1024
        TRY5_NGL=999; TRY5_CTX=512
    elif [[ "$headroom_gb" -ge 18 ]]; then
        # XL models — partial offload
        TRY1_NGL=120; TRY1_CTX=4096
        TRY2_NGL=80;  TRY2_CTX=4096
        TRY3_NGL=40;  TRY3_CTX=2048
        TRY4_NGL=0;   TRY4_CTX=2048
        TRY5_NGL=0;   TRY5_CTX=1024
    else
        # Max models (pool nearly full) — heavy partial offload
        TRY1_NGL=80;  TRY1_CTX=2048
        TRY2_NGL=40;  TRY2_CTX=2048
        TRY3_NGL=20;  TRY3_CTX=1024
        TRY4_NGL=0;   TRY4_CTX=1024
        TRY5_NGL=0;   TRY5_CTX=512
    fi
}

_apply_vram_profile() {
    # Discrete VRAM tiers (portable to non-unified AMD/NVIDIA systems)
    if [[ "$GPU_VRAM_MB" -eq 0 ]]; then
        TRY1_NGL=80;  TRY1_CTX=4096
        TRY2_NGL=50;  TRY2_CTX=3072
        TRY3_NGL=20;  TRY3_CTX=2048
        TRY4_NGL=0;   TRY4_CTX=2048
        TRY5_NGL=0;   TRY5_CTX=1536
    elif [[ "$GPU_VRAM_MB" -le 8192 ]]; then
        TRY1_NGL=20;  TRY1_CTX=2048
        TRY2_NGL=10;  TRY2_CTX=2048
        TRY3_NGL=0;   TRY3_CTX=2048
        TRY4_NGL=0;   TRY4_CTX=1536
        TRY5_NGL=0;   TRY5_CTX=1024
    elif [[ "$GPU_VRAM_MB" -le 12288 ]]; then
        TRY1_NGL=40;  TRY1_CTX=3072
        TRY2_NGL=20;  TRY2_CTX=3072
        TRY3_NGL=10;  TRY3_CTX=2048
        TRY4_NGL=0;   TRY4_CTX=2048
        TRY5_NGL=0;   TRY5_CTX=1536
    elif [[ "$GPU_VRAM_MB" -le 24576 ]]; then
        TRY1_NGL=999; TRY1_CTX=4096
        TRY2_NGL=80;  TRY2_CTX=4096
        TRY3_NGL=50;  TRY3_CTX=4096
        TRY4_NGL=20;  TRY4_CTX=3072
        TRY5_NGL=0;   TRY5_CTX=2048
    else
        TRY1_NGL=999; TRY1_CTX=8192
        TRY2_NGL=120; TRY2_CTX=8192
        TRY3_NGL=80;  TRY3_CTX=6144
        TRY4_NGL=50;  TRY4_CTX=4096
        TRY5_NGL=0;   TRY5_CTX=4096
    fi
}

# ============================================================================
# Section L: Server launch with fallbacks
# ============================================================================

SERVER_PID=""
SERVER_LOG_FILE=""           # optional: keep server output here instead of /tmp
SERVER_EXTRA_ARGS=()         # optional: extra llama-server args (e.g. -t, -b)

try_launch_server() {
    local ngl="$1"
    local ctx="$2"
    local logfile="${SERVER_LOG_FILE:-/tmp/llama_server_startup_$$.log}"

    log_info "Trying server with -ngl $ngl -c $ctx"

    [[ -z "$SERVER_EXE" ]] && { log_error "llama-server not found."; return 1; }
    probe_server_flags

    rm -f "$logfile"

    "$SERVER_EXE" \
        -m "$MODEL_FILE" \
        --host "$SERVER_HOST" \
        --port "$SERVER_PORT" \
        -c "$ctx" \
        -ngl "$ngl" \
        ${SERVER_LOAD_ARGS[@]+"${SERVER_LOAD_ARGS[@]}"} \
        ${SERVER_FA_ARGS[@]+"${SERVER_FA_ARGS[@]}"} \
        ${SERVER_EXTRA_ARGS[@]+"${SERVER_EXTRA_ARGS[@]}"} \
        > "$logfile" 2>&1 &
    SERVER_PID=$!
    # Listed from the start, so referee-stop also reaches a server that is still loading
    local listed=0
    add_server_pid "$SERVER_PID" && listed=1

    # Poll health endpoint — large models on NTFS can take 10+ minutes to load
    local deadline=1200
    local elapsed=0
    while [[ "$elapsed" -lt "$deadline" ]]; do
        if ! kill -0 "$SERVER_PID" 2>/dev/null; then
            # stop_tui_server unlists a server before signalling it: a requested stop
            if [[ "$listed" -eq 1 ]] && ! server_pid_listed "$SERVER_PID"; then
                echo ""
                log_info "Server stopped on request (referee-stop) while loading; no further attempts."
                [[ -n "$SERVER_LOG_FILE" ]] || rm -f "$logfile"
                return 2
            fi
            log_warn "Server process exited early."
            break
        fi
        if curl -sf "http://${SERVER_HOST}:${SERVER_PORT}/health" &>/dev/null; then
            log_info "Server launched successfully: http://${SERVER_HOST}:${SERVER_PORT}/"
            if [[ "$OPEN_BROWSER" == "1" ]] && command -v xdg-open &>/dev/null; then
                xdg-open "http://${SERVER_HOST}:${SERVER_PORT}/" &>/dev/null &
            fi
            return 0
        fi
        # Progress indicator every 30 seconds
        if (( elapsed > 0 && elapsed % 30 == 0 )); then
            printf "\r  Loading model... %d seconds elapsed" "$elapsed"
        fi
        sleep 1
        elapsed=$(( elapsed + 1 ))
    done
    echo ""

    # Timeout or early exit — kill and report
    if kill -0 "$SERVER_PID" 2>/dev/null; then
        kill "$SERVER_PID" 2>/dev/null || true
        wait "$SERVER_PID" 2>/dev/null || true
    fi
    remove_server_pid "$SERVER_PID"

    log_warn "Launch failed for -ngl $ngl -c $ctx"
    if [[ -f "$logfile" ]]; then
        log_warn "Last 40 lines of server log:"
        tail -n 40 "$logfile" >&2
    fi
    [[ -z "$SERVER_LOG_FILE" ]] && rm -f "$logfile"
    return 1
}

launch_server_with_fallbacks() {
    find_binaries || return 1

    if [[ -z "$SERVER_EXE" ]]; then
        log_error "llama-server not found."
        return 1
    fi

    # Profiles 1-5 until one comes up; the one that did is kept as TRY1. Status 2
    # (stopped on request while loading) ends the attempts and is passed on.
    local i rc ngl_var ctx_var
    for i in 1 2 3 4 5; do
        ngl_var="TRY${i}_NGL"
        ctx_var="TRY${i}_CTX"
        rc=0
        try_launch_server "${!ngl_var}" "${!ctx_var}" || rc=$?
        if [[ "$rc" -eq 0 ]]; then
            TRY1_NGL="${!ngl_var}"
            TRY1_CTX="${!ctx_var}"
            return 0
        fi
        [[ "$rc" -ne 2 ]] || return 2
    done

    log_error "All server launch attempts failed."
    return 1
}

launch_cli() {
    find_binaries || return 1

    if [[ -z "$CLI_EXE" ]]; then
        log_error "llama-cli not found."
        return 1
    fi

    log_info "Running:"
    log_info "  $CLI_EXE -m $MODEL_FILE -c $TRY1_CTX -ngl $TRY1_NGL -p Hello"

    "$CLI_EXE" -m "$MODEL_FILE" -c "$TRY1_CTX" -ngl "$TRY1_NGL" -p "Hello"
}

# ----------------------------------------------------------------------------
# The TUI's own servers: pidfile and stop. Never stop by process name: that would
# also hit Herd's llama-server.
# ----------------------------------------------------------------------------

# Field 22 of /proc/PID/stat (start time in clock ticks since boot), so a reused
# PID is not mistaken for the server that wrote the pidfile. Empty if unreadable.
_proc_start_time() {
    local stat="" close=') '
    stat="$(cat "/proc/$1/stat" 2>/dev/null)" || return 0
    stat="${stat##*"$close"}"
    local -a fields=()
    read -ra fields <<< "$stat"
    echo "${fields[19]:-}"
}

# SERVER_PID_FILE holds one "PID START_TIME" line per server a launcher started
# (run-model.sh and start-referee.sh can each have one running, on different
# ports). A launcher adds its line when it spawns the server and removes only that
# line. add_server_pid fails when the file cannot be written.
add_server_pid() {
    { printf '%s %s\n' "$1" "$(_proc_start_time "$1")" >> "$SERVER_PID_FILE"; } 2>/dev/null
}

# Drop PID $1's line (and any malformed one); the file goes once no line is left
remove_server_pid() {
    [[ -f "$SERVER_PID_FILE" ]] || return 0
    local rest=""
    rest="$(awk -v pid="$1" '$1 ~ /^[0-9]+$/ && $1 != pid' "$SERVER_PID_FILE" 2>/dev/null)" || return 0
    if [[ -n "$rest" ]]; then
        { printf '%s\n' "$rest" > "$SERVER_PID_FILE"; } 2>/dev/null || true
    else
        rm -f "$SERVER_PID_FILE"
    fi
}

# Succeeds while SERVER_PID_FILE lists PID $1
server_pid_listed() {
    [[ -f "$SERVER_PID_FILE" ]] || return 1
    awk -v pid="$1" '$1 == pid { found = 1 } END { exit !found }' "$SERVER_PID_FILE" 2>/dev/null
}

# Succeeds when PID $1 is still the llama-server that wrote the pidfile (start time $2)
_is_tui_server_pid() {
    local comm=""
    comm="$(cat "/proc/$1/comm" 2>/dev/null)" || return 1
    [[ "$comm" == "llama-server" ]] || return 1
    [[ -z "$2" || "$(_proc_start_time "$1")" == "$2" ]]
}

# Stop the servers this TUI started: the systemd unit when it is running (a plain
# kill would let Restart=on-failure bring it back), then every llama-server listed in
# SERVER_PID_FILE, including one that is still loading. A line is removed before its
# server is signalled, so the launcher waiting on that server knows the stop was
# requested and makes no further attempt.
stop_tui_server() {
    local stopped=0 failed=0
    if systemctl --user is-active --quiet llama-server.service 2>/dev/null; then
        log_info "Stopping llama-server.service..."
        if systemctl --user stop llama-server.service; then
            log_info "llama-server.service stopped."
            stopped=1
        else
            log_error "systemctl --user stop llama-server.service failed."
            failed=1
        fi
    fi

    local -a lines=()
    if [[ -f "$SERVER_PID_FILE" ]]; then
        mapfile -t lines < "$SERVER_PID_FILE" || true
    fi
    local line pid start_time waited
    for line in ${lines[@]+"${lines[@]}"}; do
        pid="" start_time=""
        read -r pid start_time _ <<< "$line" || true
        [[ "$pid" =~ ^[0-9]+$ ]] || continue
        remove_server_pid "$pid"
        _is_tui_server_pid "$pid" "$start_time" || continue

        log_info "Stopping llama-server (PID $pid)..."
        kill "$pid" 2>/dev/null || true
        waited=0
        while kill -0 "$pid" 2>/dev/null && [[ "$waited" -lt 30 ]]; do
            sleep 1
            waited=$(( waited + 1 ))
        done
        if kill -0 "$pid" 2>/dev/null; then
            log_error "llama-server (PID $pid) is still running 30 s after SIGTERM."
            # Listed again, so a later --stop can retry it
            { printf '%s %s\n' "$pid" "$start_time" >> "$SERVER_PID_FILE"; } 2>/dev/null || true
            failed=1
        else
            log_info "llama-server (PID $pid) stopped."
            stopped=1
        fi
    done

    [[ "$failed" -eq 0 ]] || return 1
    if [[ "$stopped" -eq 0 ]]; then
        log_info "No server started by Llama Manager is running."
    fi
    return 0
}

# Succeeds while something listens on TCP port $1 (ss output is captured, not piped
# into grep -q, which pipefail could misreport)
port_in_use() {
    [[ -n "$(ss -ltnH "( sport = :$1 )" 2>/dev/null)" ]]
}

# Wait up to $2 seconds (default 30) for TCP port $1 to be free; 1 if it never frees
wait_for_port_free() {
    local timeout_s="${2:-30}" waited=0
    while port_in_use "$1"; do
        if [[ "$waited" -ge "$timeout_s" ]]; then
            return 1
        fi
        sleep 1
        waited=$(( waited + 1 ))
    done
    return 0
}

# ============================================================================
# Section M: State file I/O
# ============================================================================

load_env_file() {
    local file="$1"
    if [[ ! -f "$file" ]]; then
        return 1
    fi
    while IFS='=' read -r key value; do
        # Skip empty lines and comments
        [[ -z "$key" || "$key" =~ ^# ]] && continue
        export "$key=$value"
    done < "$file"
}

write_runtime_env() {
    cat > "$RUNTIME_ENV_FILE" <<EOF
MODEL_FILE=$MODEL_FILE
MODEL_SIZE_GB=$MODEL_SIZE_GB
RUN_MODE=$RUN_MODE
GPU_NAME=$GPU_NAME
GPU_VRAM_MB=$GPU_VRAM_MB
SYS_RAM_MB=$SYS_RAM_MB
SERVER_HOST=$SERVER_HOST
SERVER_PORT=$SERVER_PORT
TRY1_NGL=$TRY1_NGL
TRY1_CTX=$TRY1_CTX
EOF
}

write_runtime_json() {
    cat > "$RUNTIME_JSON_FILE" <<EOF
{
  "model_file": "$MODEL_FILE",
  "model_size_gb": $MODEL_SIZE_GB,
  "run_mode": "$RUN_MODE",
  "gpu_name": "$GPU_NAME",
  "gpu_vram_mb": $GPU_VRAM_MB,
  "sys_ram_mb": $SYS_RAM_MB,
  "server_host": "$SERVER_HOST",
  "server_port": $SERVER_PORT,
  "ngl": $TRY1_NGL,
  "ctx": $TRY1_CTX
}
EOF
}

write_run_script() {
    # Values are written %q-quoted. The flag probe is embedded (same functions as
    # try_launch_server) and runs each time, so a later llama.cpp rebuild that
    # changes the accepted flags cannot break the script.
    {
        echo '#!/usr/bin/env bash'
        echo 'set -euo pipefail'
        echo 'export AMD_VULKAN_ICD=RADV'
        printf 'MODEL_FILE=%q\n' "$MODEL_FILE"
        printf 'RUN_MODE=%q\n' "$RUN_MODE"
        printf 'SERVER_HOST=%q\n' "$SERVER_HOST"
        printf 'SERVER_PORT=%q\n' "$SERVER_PORT"
        printf 'NGL=%q\n' "$TRY1_NGL"
        printf 'CTX=%q\n' "$TRY1_CTX"
        printf 'SERVER_EXE=%q\n' "${SERVER_EXE:-}"
        printf 'CLI_EXE=%q\n' "${CLI_EXE:-}"
        declare -f _binary_help_text _help_option_line _help_line_has_value_hint _server_flag_forms
        cat <<'SCRIPT'
if [[ "$RUN_MODE" == "server" ]]; then
    _server_flag_forms "$(_binary_help_text "$SERVER_EXE")"
    "$SERVER_EXE" -m "$MODEL_FILE" --host "$SERVER_HOST" --port "$SERVER_PORT" -c "$CTX" -ngl "$NGL" \
        ${SERVER_LOAD_ARGS[@]+"${SERVER_LOAD_ARGS[@]}"} ${SERVER_FA_ARGS[@]+"${SERVER_FA_ARGS[@]}"}
else
    "$CLI_EXE" -m "$MODEL_FILE" -c "$CTX" -ngl "$NGL" -p "Hello"
fi
SCRIPT
    } > "$RUN_SCRIPT_FILE"
    chmod +x "$RUN_SCRIPT_FILE"
}

save_last_selection() {
    cat > "$LAST_SELECTION_FILE" <<EOF
LAST_MODEL_FILE=$MODEL_FILE
LAST_RUN_MODE=$RUN_MODE
LAST_SERVER_HOST=$SERVER_HOST
LAST_SERVER_PORT=$SERVER_PORT
LAST_TRY1_NGL=$TRY1_NGL
LAST_TRY1_CTX=$TRY1_CTX
EOF
}

load_last_selection() {
    if [[ -f "$LAST_SELECTION_FILE" ]]; then
        load_env_file "$LAST_SELECTION_FILE"
    fi
    return 0
}

# ============================================================================
# Section N: Preset manager
# ============================================================================

list_presets() {
    banner "Preset list"
    local count=0
    if [[ -d "$PRESET_DIR" ]]; then
        local f
        for f in "$PRESET_DIR"/*.env; do
            [[ -f "$f" ]] || continue
            count=$(( count + 1 ))
            printf "  %d) %s\n" "$count" "$(basename "${f%.env}")"
        done
    fi
    [[ "$count" -ne 0 ]] || echo "No presets found."
}

show_preset() {
    local name
    read -rp "Enter preset name: " name
    [[ -z "$name" ]] && return 1
    local file="$PRESET_DIR/${name}.env"
    if [[ ! -f "$file" ]]; then
        log_error "Preset not found: $name"
        return 1
    fi
    cat "$file"
}

save_preset_from_current() {
    if [[ ! -f "$RUNTIME_ENV_FILE" ]]; then
        log_error "runtime.env not found. Run a model first."
        return 1
    fi
    local name
    read -rp "Enter preset name: " name
    [[ -z "$name" ]] && return 1
    ensure_dir "$PRESET_DIR"
    cp -f "$RUNTIME_ENV_FILE" "$PRESET_DIR/${name}.env"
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
    if [[ ! -f "$MODEL_FILE" ]]; then
        log_error "Preset model file not found: $MODEL_FILE"
        return 1
    fi
    if [[ "${RUN_MODE:-}" != "server" && "${RUN_MODE:-}" != "cli" ]]; then
        log_error "Preset RUN_MODE must be 'server' or 'cli'."
        return 1
    fi
    TRY1_NGL="${TRY1_NGL:-80}"
    TRY1_CTX="${TRY1_CTX:-4096}"
    SERVER_HOST="${SERVER_HOST:-127.0.0.1}"
    SERVER_PORT="${SERVER_PORT:-8080}"
    find_binaries || return 1
}

run_preset() {
    local name
    read -rp "Enter preset name: " name
    [[ -z "$name" ]] && return 1
    load_preset_env "$name" || { log_error "Preset not found."; return 1; }
    validate_loaded_preset || return 1
    log_info "Running preset: $name"
    log_info "Model: $MODEL_FILE"
    log_info "Mode:  $RUN_MODE"
    if [[ "$RUN_MODE" == "server" ]]; then
        launch_server_with_fallbacks
    else
        launch_cli
    fi
}

clone_preset() {
    local source_name dest_name
    read -rp "Enter source preset name: " source_name
    [[ -z "$source_name" ]] && return 1
    local source_file="$PRESET_DIR/${source_name}.env"
    if [[ ! -f "$source_file" ]]; then
        log_error "Source preset not found."
        return 1
    fi
    read -rp "Enter new preset name: " dest_name
    [[ -z "$dest_name" ]] && return 1
    local dest_file="$PRESET_DIR/${dest_name}.env"
    cp -f "$source_file" "$dest_file"
    sed -i "s/^PRESET_NAME=.*/PRESET_NAME=$dest_name/" "$dest_file"
    log_info "Cloned preset to: $dest_name"
}

edit_preset() {
    local name
    read -rp "Enter preset name to edit: " name
    [[ -z "$name" ]] && return 1
    load_preset_env "$name" || { log_error "Preset not found."; return 1; }

    echo "Leave a field blank to keep the current value."

    local new_val
    echo "Current MODEL_FILE: ${MODEL_FILE:-}"
    read -rp "New MODEL_FILE: " new_val
    [[ -n "$new_val" ]] && MODEL_FILE="$new_val"

    echo "Current RUN_MODE: ${RUN_MODE:-}"
    read -rp "New RUN_MODE [server/cli]: " new_val
    [[ -n "$new_val" ]] && RUN_MODE="$new_val"

    echo "Current SERVER_HOST: ${SERVER_HOST:-}"
    read -rp "New SERVER_HOST: " new_val
    [[ -n "$new_val" ]] && SERVER_HOST="$new_val"

    echo "Current SERVER_PORT: ${SERVER_PORT:-}"
    read -rp "New SERVER_PORT: " new_val
    [[ -n "$new_val" ]] && SERVER_PORT="$new_val"

    echo "Current TRY1_NGL: ${TRY1_NGL:-}"
    read -rp "New TRY1_NGL: " new_val
    [[ -n "$new_val" ]] && TRY1_NGL="$new_val"

    echo "Current TRY1_CTX: ${TRY1_CTX:-}"
    read -rp "New TRY1_CTX: " new_val
    [[ -n "$new_val" ]] && TRY1_CTX="$new_val"

    local file="$PRESET_DIR/${name}.env"
    cat > "$file" <<EOF
PRESET_NAME=$name
MODEL_FILE=$MODEL_FILE
RUN_MODE=$RUN_MODE
SERVER_HOST=$SERVER_HOST
SERVER_PORT=$SERVER_PORT
TRY1_NGL=$TRY1_NGL
TRY1_CTX=$TRY1_CTX
EOF
    log_info "Preset updated."
}

set_default_preset() {
    local name
    read -rp "Enter preset name to set as default: " name
    [[ -z "$name" ]] && return 1
    if [[ ! -f "$PRESET_DIR/${name}.env" ]]; then
        log_error "Preset not found."
        return 1
    fi
    echo "DEFAULT_PRESET=$name" > "$DEFAULT_PRESET_FILE"
    log_info "Default preset set to: $name"
}

run_default_preset() {
    if [[ ! -f "$DEFAULT_PRESET_FILE" ]]; then
        log_error "No default preset set."
        return 1
    fi
    local default_name=""
    while IFS='=' read -r key value; do
        [[ "$key" == "DEFAULT_PRESET" ]] && default_name="$value"
    done < "$DEFAULT_PRESET_FILE"

    if [[ -z "$default_name" ]]; then
        log_error "default-preset.env is empty."
        return 1
    fi

    load_preset_env "$default_name" || { log_error "Default preset not found: $default_name"; return 1; }
    validate_loaded_preset || return 1
    log_info "Running default preset: $default_name"

    if [[ "$RUN_MODE" == "server" ]]; then
        launch_server_with_fallbacks
    else
        launch_cli
    fi
}

delete_preset() {
    local name
    read -rp "Enter preset name: " name
    [[ -z "$name" ]] && return 1
    local file="$PRESET_DIR/${name}.env"
    if [[ ! -f "$file" ]]; then
        log_error "Preset not found."
        return 1
    fi
    if ! confirm_keyword "DELETE"; then
        return 0
    fi
    rm -f "$file"
    log_info "Preset deleted: $name"
}

preset_manager() {
    banner "Preset manager"
    ensure_dir "$PRESET_DIR"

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
        local choice
        read -rp "Enter selection [1-10]: " choice

        case "$choice" in
            1)  list_presets ;;
            2)  show_preset ;;
            3)  save_preset_from_current ;;
            4)  run_preset ;;
            5)  clone_preset ;;
            6)  edit_preset ;;
            7)  set_default_preset ;;
            8)  delete_preset ;;
            9)  if command -v xdg-open &>/dev/null; then
                    xdg-open "$PRESET_DIR" &>/dev/null &
                else
                    log_info "Presets directory: $PRESET_DIR"
                fi ;;
            10) return 0 ;;
            *)  echo "Invalid selection." ;;
        esac
    done
}

# ============================================================================
# Section O: Inventory manager
# ============================================================================

# Stores inventory data for the current session
declare -a _INV_PATHS=()
declare -a _INV_SIZES=()
declare -a _INV_DATES=()

inventory_core() {
    local sort_mode="${1:-newest}"

    _INV_PATHS=()
    _INV_SIZES=()
    _INV_DATES=()

    if [[ ! -d "$MODEL_DIR" ]]; then
        log_error "Model directory not found: $MODEL_DIR"
        return 1
    fi

    # Gather GGUF files
    local tmpfile="/tmp/llama_inventory_$$.txt"
    case "$sort_mode" in
        newest)
            find -H "$MODEL_DIR" -name "*.gguf" -type f -printf '%T@ %s %p\n' 2>/dev/null | sort -rn > "$tmpfile"
            ;;
        largest)
            find -H "$MODEL_DIR" -name "*.gguf" -type f -printf '%s %T@ %p\n' 2>/dev/null | sort -rn > "$tmpfile"
            ;;
        name)
            find -H "$MODEL_DIR" -name "*.gguf" -type f -printf '%p %s %T@\n' 2>/dev/null | sort > "$tmpfile"
            ;;
    esac

    if [[ ! -s "$tmpfile" ]]; then
        echo "No GGUF files found."
        rm -f "$tmpfile"
        return 2
    fi

    load_last_selection 2>/dev/null || true
    local last_model="${LAST_MODEL_FILE:-}"

    echo ""
    printf "%-4s %-3s %10s  %-19s  %s\n" "Idx" "Cur" "Size(GB)" "Modified" "Path"
    printf "%-4s %-3s %10s  %-19s  %s\n" "---" "---" "--------" "-------------------" "----"

    local idx=0
    local total_bytes=0
    while read -r col1 col2 col3; do
        local fpath fsize ftime
        case "$sort_mode" in
            newest)  ftime="$col1"; fsize="$col2"; fpath="$col3" ;;
            largest) fsize="$col1"; ftime="$col2"; fpath="$col3" ;;
            name)    fpath="$col1"; fsize="$col2"; ftime="$col3" ;;
        esac

        idx=$(( idx + 1 ))
        local size_gb
        size_gb="$(awk "BEGIN { printf \"%.2f\", $fsize / 1073741824 }")"
        local mod_date
        mod_date="$(date -d "@${ftime%.*}" +'%Y-%m-%d %H:%M:%S' 2>/dev/null)" || mod_date="unknown"
        local mark=""
        [[ "$fpath" == "$last_model" ]] && mark="*"

        printf "%3d  %3s  %8s  %s  %s\n" "$idx" "$mark" "$size_gb" "$mod_date" "$fpath"

        _INV_PATHS+=("$fpath")
        _INV_SIZES+=("$fsize")
        _INV_DATES+=("$mod_date")
        total_bytes=$(( total_bytes + fsize ))
    done < "$tmpfile"

    rm -f "$tmpfile"

    local total_gb
    total_gb="$(awk "BEGIN { printf \"%.2f\", $total_bytes / 1073741824 }")"
    echo ""
    echo "GGUF count : $idx"
    echo "Total size : $total_gb GB"
    echo ""
    echo "* in Cur column = remembered model"
}

export_inventory_csv() {
    local sort_mode="${1:-newest}"
    inventory_core "$sort_mode" || return 1

    {
        echo "Index,SizeGB,Modified,Path"
        local i
        for i in "${!_INV_PATHS[@]}"; do
            local size_gb
            size_gb="$(awk "BEGIN { printf \"%.2f\", ${_INV_SIZES[$i]} / 1073741824 }")"
            printf "%d,%s,%s,%s\n" "$(( i + 1 ))" "$size_gb" "${_INV_DATES[$i]}" "${_INV_PATHS[$i]}"
        done
    } > "$INVENTORY_CSV"

    log_info "Exported inventory to: $INVENTORY_CSV"
}

delete_model_by_inventory_index() {
    local sort_mode="${1:-newest}"
    inventory_core "$sort_mode" || return 1

    if [[ ${#_INV_PATHS[@]} -eq 0 ]]; then
        return 1
    fi

    local idx
    read -rp "Enter inventory index to delete: " idx
    [[ -z "$idx" ]] && return 1

    local array_idx=$(( idx - 1 ))
    if [[ "$array_idx" -lt 0 || "$array_idx" -ge "${#_INV_PATHS[@]}" ]]; then
        log_error "Invalid inventory index."
        return 1
    fi

    local target="${_INV_PATHS[$array_idx]}"
    [[ "$target" == "${LAST_MODEL_FILE:-}" ]] && log_warn "This is the remembered current model."
    echo "Selected:"
    echo "  $target"

    if ! confirm_keyword "DELETE"; then
        return 0
    fi

    rm -f "$target"
    if [[ -f "$target" ]]; then
        log_error "Failed to delete model."
        return 1
    fi
    remove_empty_model_dirs
    log_info "Model deleted."
}

inventory_manager() {
    banner "Model inventory manager"
    load_last_selection 2>/dev/null || true
    local inv_mode="newest"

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
        local choice
        read -rp "Enter selection [1-6]: " choice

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
# Section P: Doctor diagnostics
# ============================================================================

DOCTOR_WARN=0
DOCTOR_FAIL=0

doctor_ok()   { printf "%s[OK]%s   %s\n" "$(c_green)" "$(c_reset)" "$1"; }
doctor_warn() { printf "%s[WARN]%s %s\n" "$(c_yellow)" "$(c_reset)" "$1"; DOCTOR_WARN=$(( DOCTOR_WARN + 1 )); }
doctor_fail() { printf "%s[FAIL]%s %s\n" "$(c_red)" "$(c_reset)" "$1"; DOCTOR_FAIL=$(( DOCTOR_FAIL + 1 )); }

doctor_python() {
    if command -v python3 &>/dev/null; then
        local ver
        ver="$(python3 --version 2>&1)"
        doctor_ok "Python detected: $ver"
    else
        doctor_fail "python3 not found on PATH"
    fi
}

doctor_hf() {
    if python3 -c "import huggingface_hub" &>/dev/null; then
        doctor_ok "huggingface_hub installed"
    else
        doctor_warn "huggingface_hub not installed"
    fi
}

doctor_cmake() {
    if command -v cmake &>/dev/null; then
        local ver
        ver="$(cmake --version | head -n1)"
        doctor_ok "CMake detected: $ver"
    else
        doctor_fail "cmake not found on PATH"
    fi
}

doctor_vulkan() {
    if command -v vulkaninfo &>/dev/null; then
        doctor_ok "vulkaninfo available"
    else
        doctor_fail "vulkaninfo not found (install vulkan-tools)"
    fi

    if [[ -f /usr/include/vulkan/vulkan.h ]]; then
        doctor_ok "Vulkan headers present"
    else
        doctor_warn "Vulkan headers not found (install vulkan-headers)"
    fi

    if spirv_headers_installed; then
        doctor_ok "SPIRV-Headers present"
    else
        doctor_warn "SPIRV-Headers not found (install spirv-headers-devel)"
    fi

    if command -v glslc &>/dev/null; then
        doctor_ok "glslc available"
    else
        doctor_warn "glslc not found (install glslc)"
    fi
}

doctor_kernel_params() {
    local cmdline boot_cmdlines
    cmdline="$(_current_cmdline)"
    # Current and next-boot command lines: a parameter counts until it is gone from both
    boot_cmdlines="$cmdline $(_next_boot_cmdline)"

    # Added by older setup.sh versions; none of them is recommended for Strix Halo
    if _cmdline_has "$boot_cmdlines" "amdgpu.sg_display=0"; then
        doctor_warn "amdgpu.sg_display=0 is set: a display-flicker workaround that can cause framebuffer pin failures with a small VRAM carve-out"
        echo "       Remove it, then reboot: sudo grubby --update-kernel=ALL --remove-args=amdgpu.sg_display=0"
    fi
    if _cmdline_has "$boot_cmdlines" "amdgpu.noretry=0"; then
        doctor_warn "amdgpu.noretry=0 is set: it overrides this GPU's default (retry off), so page faults hang instead of being reported"
        echo "       Remove it, then reboot: sudo grubby --update-kernel=ALL --remove-args=amdgpu.noretry=0"
    fi
    if _cmdline_has "$boot_cmdlines" "ttm.page_pool_size=*"; then
        doctor_warn "ttm.page_pool_size is set: it only sizes TTM's cache of freed pages, not the GPU memory limit"
        echo "       Remove it, then reboot: sudo grubby --update-kernel=ALL --remove-args=ttm.page_pool_size"
    fi

    # The TTM limit in effect (sysfs), which also reflects amd-ttm's modprobe.d setting
    local total_kb ttm_pages
    total_kb="$(get_mem_total_kb)"
    ttm_pages="$(get_ttm_pages_limit)"
    if [[ "$ttm_pages" -eq 0 ]]; then
        doctor_warn "GPU memory limit unknown: the ttm module is not loaded or not in use (is the amdgpu driver running?)"
        if is_ttm_limit_configured; then
            echo "       ttm.pages_limit is configured (kernel command line or modprobe.d)."
        else
            echo "       ttm.pages_limit is not configured either; run setup.sh."
        fi
    elif is_ttm_limit_raised "$ttm_pages" "$total_kb"; then
        doctor_ok "ttm.pages_limit active: ${ttm_pages} pages ($(( ttm_pages / 262144 )) GB)"
    elif _cmdline_has "$cmdline" "ttm.pages_limit=*"; then
        doctor_warn "ttm.pages_limit on the kernel command line only allows ${ttm_pages} pages ($(( ttm_pages / 262144 )) GB)"
    elif is_ttm_limit_configured; then
        doctor_warn "ttm.pages_limit configured but not active (${ttm_pages} pages in effect) - reboot"
    else
        doctor_warn "ttm.pages_limit not set - GPU memory capped near half of RAM (run setup.sh)"
    fi
}

doctor_gpu() {
    detect_gpu
    if [[ "$GPU_NAME" != "Unknown" ]]; then
        doctor_ok "GPU detected: $GPU_NAME ($GPU_DRIVER $GPU_DRIVER_INFO, $GPU_ARCH)"
    else
        doctor_warn "GPU not detected"
    fi
    if [[ "$GPU_POOL_MB" -gt 0 ]]; then
        doctor_ok "GPU memory pool: ${GPU_POOL_MB} MB (VRAM ${GPU_VRAM_MB} + GTT ${GPU_GTT_MB})"
    fi
}

doctor_binaries() {
    find_binaries 2>/dev/null
    if [[ -n "$SERVER_EXE" ]]; then
        doctor_ok "llama-server found: $SERVER_EXE"
    else
        doctor_warn "llama-server not found under $BUILD_DIR"
    fi
    if [[ -n "$CLI_EXE" ]]; then
        doctor_ok "llama-cli found: $CLI_EXE"
    else
        doctor_warn "llama-cli not found under $BUILD_DIR"
    fi
}

doctor_models() {
    if [[ ! -d "$MODEL_DIR" ]]; then
        doctor_warn "Model directory not found: $MODEL_DIR"
        return
    fi
    local count
    count="$(find -H "$MODEL_DIR" -name "*.gguf" -type f 2>/dev/null | wc -l)"
    if [[ "$count" -gt 0 ]]; then
        doctor_ok "GGUF files found: $count"
    else
        doctor_warn "No GGUF files found under $MODEL_DIR"
    fi
}

doctor_state() {
    [[ -f "$LAST_SELECTION_FILE" ]] && doctor_ok "$LAST_SELECTION_FILE found" || doctor_warn "$LAST_SELECTION_FILE not found"
    [[ -f "$RUNTIME_ENV_FILE" ]] && doctor_ok "runtime.env found" || doctor_warn "runtime.env not found"
    [[ -f "$RUNTIME_JSON_FILE" ]] && doctor_ok "runtime-config.json found" || doctor_warn "runtime-config.json not found"

    if [[ -f "$DEFAULT_PRESET_FILE" ]]; then
        local default_name=""
        while IFS='=' read -r key value; do
            [[ "$key" == "DEFAULT_PRESET" ]] && default_name="$value"
        done < "$DEFAULT_PRESET_FILE"
        if [[ -n "$default_name" ]]; then
            if [[ -f "$PRESET_DIR/${default_name}.env" ]]; then
                doctor_ok "Default preset valid: $default_name"
            else
                doctor_warn "Default preset missing: $default_name"
            fi
        else
            doctor_warn "default-preset.env exists but is empty"
        fi
    else
        doctor_warn "default-preset.env not found"
    fi
}

doctor_memory_pressure() {
    check_memory_pressure 2>/dev/null && doctor_ok "Memory pressure: normal" || doctor_warn "Memory pressure: elevated"
}

doctor_systemd() {
    local unit="$HOME/.config/systemd/user/llama-server.service"
    if [[ -f "$unit" ]]; then
        doctor_ok "Systemd user service installed"
        if systemctl --user is-enabled llama-server &>/dev/null; then
            doctor_ok "Systemd service enabled"
        else
            doctor_warn "Systemd service not enabled"
        fi
    else
        doctor_warn "Systemd user service not installed"
    fi
}

doctor() {
    banner "Doctor / Diagnostics"
    DOCTOR_WARN=0
    DOCTOR_FAIL=0

    doctor_python
    doctor_hf
    doctor_cmake
    doctor_vulkan
    doctor_kernel_params
    doctor_gpu
    doctor_binaries
    doctor_models
    doctor_state
    doctor_memory_pressure
    doctor_systemd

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
    if [[ "$DOCTOR_FAIL" -eq 0 && "$DOCTOR_WARN" -eq 0 ]]; then
        echo "Next step: Build or run your preferred preset."
    elif [[ "$DOCTOR_FAIL" -gt 0 ]]; then
        echo "Next step: Resolve failures first, then rerun Doctor."
    fi
}

# ============================================================================
# Section Q: Reset functions
# ============================================================================

reset_build_only() {
    clean_dir "$BUILD_DIR"
    clean_dir "$SCRIPT_DIR/llama.cpp/build"  # legacy location from older installs
    log_info "Build artifacts removed."
}

reset_runtime_only() {
    rm -f "$RUNTIME_ENV_FILE" "$RUNTIME_JSON_FILE" "$RUN_SCRIPT_FILE" "$LAST_SELECTION_FILE"
    log_info "Runtime state removed."
}

reset_logs_only() {
    if [[ -d "$LOG_DIR" ]]; then
        rm -rf "$LOG_DIR"
    fi
    log_info "Logs removed."
}

reset_full() {
    reset_build_only
    reset_runtime_only
    log_info "Full reset complete."
}

delete_one_model() {
    if [[ ! -d "$MODEL_DIR" ]]; then
        log_error "Model directory not found: $MODEL_DIR"
        return 1
    fi

    local -a models=()
    while IFS= read -r -d '' f; do
        models+=("$f")
    done < <(find -H "$MODEL_DIR" -name "*.gguf" -type f -print0 2>/dev/null)

    if [[ ${#models[@]} -eq 0 ]]; then
        log_error "No GGUF files found."
        return 1
    fi

    local i
    for i in "${!models[@]}"; do
        printf "  %d) %s\n" "$(( i + 1 ))" "${models[$i]}"
    done

    local choice
    read -rp "Enter selection [1-${#models[@]}]: " choice
    local idx=$(( choice - 1 ))
    if [[ "$idx" -lt 0 || "$idx" -ge "${#models[@]}" ]]; then
        log_error "Invalid selection."
        return 1
    fi

    local target="${models[$idx]}"
    echo "Selected:"
    echo "  $target"

    if ! confirm_keyword "DELETE"; then
        return 0
    fi

    rm -f "$target"
    if [[ -f "$target" ]]; then
        log_error "Failed to delete model."
        return 1
    fi
    remove_empty_model_dirs
    log_info "Model deleted."
}

delete_all_models() {
    if [[ ! -d "$MODEL_DIR" ]]; then
        log_error "Model directory not found: $MODEL_DIR"
        return 1
    fi
    find -H "$MODEL_DIR" -name "*.gguf" -type f -delete
    remove_empty_model_dirs
    log_info "All GGUF files removed."
}

remove_empty_model_dirs() {
    find -H "$MODEL_DIR" -type d -empty -delete 2>/dev/null || true
}

# ============================================================================
# Section R: Systemd service management
# ============================================================================

# Escape % as %% (systemd specifiers). This is all WorkingDirectory= needs: it is
# not unquoted and not $-expanded.
_systemd_escape_percent() {
    local s="$1" pct='%'
    printf '%s' "${s//"$pct"/"$pct$pct"}"
}

# One double-quoted ExecStart= argument per systemd.syntax(7): \ and " are
# backslash-escaped, % becomes %% and $ becomes $$ (arguments are env-expanded).
# The patterns are quoted variables because bash 5.2's patsub_replacement would
# otherwise eat the backslashes in the replacement.
_systemd_exec_quote() {
    local s="$1" bs='\' dq='"' dl='$'
    s="${s//"$bs"/"$bs$bs"}"
    s="${s//"$dq"/"$bs$dq"}"
    s="$(_systemd_escape_percent "$s")"
    s="${s//"$dl"/"$dl$dl"}"
    printf '"%s"' "$s"
}

# The llama-server user unit. It runs start-referee.sh through bash, so it does
# not depend on the exec bit (lost on a noexec mount or by a copy that drops it).
# The server binds loopback, so no network ordering is needed
# (network-online.target is system-only anyway). RestartSec=5 never trips
# systemd's default 5-starts-in-10s limit, hence the explicit one: a broken
# setup stops after 5 failed starts in 5 minutes.
systemd_unit_text() {
    cat <<EOF
[Unit]
Description=Llama Manager — Local LLM Server (llama.cpp Vulkan/RADV)
StartLimitIntervalSec=300
StartLimitBurst=5

[Service]
Type=simple
WorkingDirectory=$(_systemd_escape_percent "$SCRIPT_DIR")
Environment=AMD_VULKAN_ICD=RADV
ExecStart=/bin/bash $(_systemd_exec_quote "$SCRIPT_DIR/start-referee.sh")
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
EOF
}

install_systemd_service() {
    banner "Install Systemd Service"

    local unit_dir="$HOME/.config/systemd/user"
    local unit_file="$unit_dir/llama-server.service"
    local start_script="$SCRIPT_DIR/start-referee.sh"

    if [[ ! -f "$start_script" ]]; then
        log_error "start-referee.sh not found at $start_script"
        return 1
    fi
    if [[ "$SCRIPT_DIR" == *$'\n'* ]]; then
        log_error "The Llama Manager path contains a newline, which a systemd unit cannot hold."
        return 1
    fi

    # Herd's autostart unit runs its own llama-server, on port 8080 by default too
    if systemctl --user is-enabled --quiet herd-server.service 2>/dev/null \
        || systemctl --user is-active --quiet herd-server.service 2>/dev/null; then
        log_warn "Herd's herd-server.service is enabled or running. It uses the same port as this"
        log_warn "service (8080 by default), so the two will fight over it. Keep only one: turn off"
        log_warn "Herd's start-at-login, or run: systemctl --user disable --now herd-server.service"
    fi

    ensure_dir "$unit_dir"
    systemd_unit_text > "$unit_file"

    systemctl --user daemon-reload
    systemctl --user enable llama-server.service

    log_info "Systemd service installed and enabled."
    log_info "Start with: systemctl --user start llama-server"
    log_info "View logs:  journalctl --user -u llama-server -f"
}

remove_systemd_service() {
    banner "Remove Systemd Service"

    local unit_file="$HOME/.config/systemd/user/llama-server.service"

    if [[ ! -f "$unit_file" ]]; then
        log_warn "Systemd service not installed."
        return 0
    fi

    systemctl --user stop llama-server.service 2>/dev/null || true
    systemctl --user disable llama-server.service 2>/dev/null || true
    rm -f "$unit_file"
    systemctl --user daemon-reload

    log_info "Systemd service removed."
}

systemd_service_status() {
    banner "Systemd Service Status"
    local unit_file="$HOME/.config/systemd/user/llama-server.service"
    if [[ ! -f "$unit_file" ]]; then
        log_warn "Systemd service not installed."
        return 0
    fi
    systemctl --user status llama-server.service || true
}

systemd_service_journal() {
    local unit_file="$HOME/.config/systemd/user/llama-server.service"
    if [[ ! -f "$unit_file" ]]; then
        log_warn "Systemd service not installed."
        return 0
    fi
    journalctl --user -u llama-server.service -n 50 --no-pager
}

# ============================================================================
# Section S: Shell aliases
# ============================================================================

# Markers of the ~/.bashrc block (unchanged from earlier versions, whose block
# install_aliases replaces)
ALIAS_BLOCK_START="# --- Llama Manager aliases ---"
ALIAS_BLOCK_END="# --- end Llama Manager ---"

# $1 as one double-quoted shell word (\ " $ and ` escaped)
_shell_dquote() {
    local s="$1" bs='\' dq='"' dl='$' bt='`'
    s="${s//"$bs"/"$bs$bs"}"
    s="${s//"$dq"/"$bs$dq"}"
    s="${s//"$dl"/"$bs$dl"}"
    s="${s//"$bt"/"$bs$bt"}"
    printf '"%s"' "$s"
}

# $1 as one single-quoted shell word (each ' written as '\'')
_shell_squote() {
    local s="$1" q="'" bs='\'
    printf "'%s'" "${s//"$q"/"$q$bs$q$q"}"
}

# Copy stdin to stdout without each block from line $1 through line $2, and
# without the blank line just before it. An unterminated block is kept.
_strip_marked_block() {
    awk -v start="$1" -v end="$2" '
        { line[NR] = $0 }
        END {
            n = 0
            for (i = 1; i <= NR; i++) {
                if (line[i] == start) {
                    for (j = i + 1; j <= NR && line[j] != end; j++) { }
                    if (j <= NR) {
                        if (n > 0 && out[n] == "") n--
                        i = j
                        continue
                    }
                }
                out[++n] = line[i]
            }
            for (i = 1; i <= n; i++) print out[i]
        }'
}

install_aliases() {
    banner "Shell Aliases"

    local port="$SERVER_PORT"
    if [[ ! "$port" =~ ^[0-9]+$ ]]; then
        log_error "SERVER_PORT must be a number (got: $port)."
        return 1
    fi

    # start-referee.sh runs through bash (no exec bit needed). Its path is quoted
    # as a word of the alias command, which is quoted again for the alias itself.
    # referee-stop stops only the TUI's own servers (unit or pidfile), never Herd's.
    local script aliases_block
    script="$(_shell_dquote "$SCRIPT_DIR/start-referee.sh")"
    aliases_block="$(cat <<ALIASES
$ALIAS_BLOCK_START
alias referee=$(_shell_squote "bash $script --port $port")
alias referee-nano=$(_shell_squote "bash $script --nano --port $port")
alias referee-stop=$(_shell_squote "bash $script --stop")
alias referee-status=$(_shell_squote "curl -s http://127.0.0.1:$port/health")
alias referee-bench=$(_shell_squote "bash $script --benchmark")
$ALIAS_BLOCK_END
ALIASES
)"

    echo "The following block will be written to ~/.bashrc (replacing an earlier Llama Manager block):"
    echo "$aliases_block"
    echo ""

    if ! confirm_yes_no "Write these aliases to ~/.bashrc?"; then
        echo ""
        echo "You can add them manually later:"
        echo "$aliases_block"
        return 0
    fi

    # Rewrite in place (cat >, not mv) so a symlinked ~/.bashrc and its mode survive
    local bashrc="$HOME/.bashrc" tmp had_block=0
    tmp="$(mktemp)" || { log_error "Could not create a temporary file."; return 1; }
    if [[ -f "$bashrc" ]]; then
        grep -qxF "$ALIAS_BLOCK_START" "$bashrc" && had_block=1
        _strip_marked_block "$ALIAS_BLOCK_START" "$ALIAS_BLOCK_END" < "$bashrc" > "$tmp"
    fi
    printf '\n%s\n' "$aliases_block" >> "$tmp"
    if ! cat "$tmp" > "$bashrc"; then
        log_error "Could not write $bashrc"
        rm -f "$tmp"
        return 1
    fi
    rm -f "$tmp"

    if [[ "$had_block" -eq 1 ]]; then
        log_info "Replaced the Llama Manager aliases in ~/.bashrc"
    else
        log_info "Aliases added to ~/.bashrc"
    fi
    log_info "Run 'source ~/.bashrc' or open a new terminal to use them."
}
