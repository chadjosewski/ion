#!/usr/bin/env bash
# ============================================================================
# setup.sh — One-time setup: kernel params, dependencies, build llama.cpp
#
# Target hardware: ASUS ROG Flow Z13 2025 (Ryzen AI MAX+, Radeon 8060S)
# Target OS:       Fedora 42
# Backend:         llama.cpp with Vulkan (RADV)
#
# Usage: ./setup.sh
# Safe to re-run — idempotent steps are skipped automatically.
# ============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=common.sh
source "$SCRIPT_DIR/common.sh"

start_log setup
banner "Build / Setup"

log_info "Disk free: $(get_disk_free_gb "$SCRIPT_DIR") GB | Memory available: $(get_free_memory_mb) MB"

# ──────────────────────────────────────────────────────────────────────
# Step 1: Kernel parameters (idempotent — re-checks the limit in effect each run)
# ──────────────────────────────────────────────────────────────────────
setup_kernel_params

# ──────────────────────────────────────────────────────────────────────
# Step 2: System dependencies (idempotent — skips if flag file exists)
# ──────────────────────────────────────────────────────────────────────
install_system_deps

# ──────────────────────────────────────────────────────────────────────
# Step 3: Verify toolchain
# ──────────────────────────────────────────────────────────────────────
check_python || exit 1
check_hf || exit 1
check_cmake || exit 1
check_vulkan_sdk || exit 1

# ──────────────────────────────────────────────────────────────────────
# Step 4: Clone or update llama.cpp
# ──────────────────────────────────────────────────────────────────────
banner "llama.cpp Source"

LLAMA_SRC="$SCRIPT_DIR/llama.cpp"

if [[ -d "$LLAMA_SRC/.git" ]]; then
    log_info "llama.cpp already cloned. Pulling latest..."
    git -C "$LLAMA_SRC" pull --ff-only || log_warn "git pull failed — using existing source."
else
    log_info "Cloning llama.cpp..."
    git clone "$LLAMA_REPO" "$LLAMA_SRC" || { log_error "git clone failed."; exit 1; }
fi

# ──────────────────────────────────────────────────────────────────────
# Step 5: Configure and build with Vulkan backend
# ──────────────────────────────────────────────────────────────────────
banner "Configuring CMake (Vulkan)"

# Build output goes to BUILD_DIR (absolute, default $SCRIPT_DIR/build) so that
# find_binaries, doctor, start-referee, the systemd unit and reset all agree.
BUILD_PATH="$BUILD_DIR"
[[ "$BUILD_PATH" = /* ]] || BUILD_PATH="$SCRIPT_DIR/$BUILD_PATH"

# Wipe stale cache if the source path or generator has changed
if [[ -f "$BUILD_PATH/CMakeCache.txt" ]]; then
    cached_src="$(grep -m1 "^CMAKE_HOME_DIRECTORY" "$BUILD_PATH/CMakeCache.txt" | cut -d= -f2)" || true
    cached_gen="$(grep -m1 "^CMAKE_GENERATOR:" "$BUILD_PATH/CMakeCache.txt" | cut -d= -f2)" || true
    if [[ -n "$cached_src" && "$cached_src" != "$LLAMA_SRC" ]]; then
        log_warn "Stale cmake cache (was: $cached_src). Cleaning build dir..."
        rm -rf "$BUILD_PATH"
    elif [[ -n "$cached_gen" && "$cached_gen" != "Ninja" ]]; then
        log_warn "Stale cmake cache (generator was: $cached_gen). Cleaning build dir..."
        rm -rf "$BUILD_PATH"
    fi
fi

cmake -S "$LLAMA_SRC" -B "$BUILD_PATH" -G Ninja \
    -DGGML_VULKAN=ON \
    -DCMAKE_BUILD_TYPE=Release \
    -DBUILD_SHARED_LIBS=OFF || {
    log_error "CMake configure failed."
    exit 1
}

banner "Building llama.cpp"

cmake --build "$BUILD_PATH" --config Release -j "$(nproc)" || {
    log_error "Build failed."
    exit 1
}

# Point BUILD_DIR at the actual build output so find_binaries works
BUILD_DIR="$BUILD_PATH"

# ──────────────────────────────────────────────────────────────────────
# Step 6: Verify build output
# ──────────────────────────────────────────────────────────────────────
banner "Verifying Build"

find_binaries || { log_error "Build verification failed — binaries not found."; exit 1; }

# Write build info
cat > "$BUILD_PATH/build-info.env" <<EOF
BUILT_AT=$(date -Iseconds)
VULKAN_BACKEND=1
SERVER_EXE=$SERVER_EXE
CLI_EXE=$CLI_EXE
EOF

# ──────────────────────────────────────────────────────────────────────
# Step 7: Verify GPU detection
# ──────────────────────────────────────────────────────────────────────
banner "GPU Detection"

detect_gpu

if [[ -n "$CLI_EXE" ]]; then
    log_info "Checking device list..."
    "$CLI_EXE" --list-devices 2>&1 || log_warn "Device list check failed (non-fatal)."
fi

# ──────────────────────────────────────────────────────────────────────
# Done
# ──────────────────────────────────────────────────────────────────────
echo ""
echo "=========================================="
echo "BUILD COMPLETE"
echo "=========================================="
echo ""
echo "  llama-server: $SERVER_EXE"
echo "  llama-cli:    $CLI_EXE"
echo "  GPU:          $GPU_NAME ($GPU_DRIVER)"
echo ""

# Every parameter setup_kernel_params applied (or found configured) that the
# running kernel does not use yet
if [[ "${#KERNEL_REBOOT_PENDING[@]}" -gt 0 ]]; then
    log_warn "Remember to REBOOT for kernel parameters to take effect: ${KERNEL_REBOOT_PENDING[*]}"
fi

# Shell aliases (prompts before touching ~/.bashrc)
install_aliases || true

echo "Next: Run download-model.sh to fetch a model."
