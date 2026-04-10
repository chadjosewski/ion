#!/bin/zsh
# ============================================================================
# setup.zsh — One-time setup: Homebrew, Python venv, MLX, model environment
#
# Target hardware: MacBook Pro M4 Max / M4 Ultra, 128 GB unified memory
# Target OS:       macOS Sequoia or later (Apple Silicon required)
# Framework:       MLX (mlx-lm)
#
# Usage: ./setup.zsh
# Safe to re-run — idempotent steps are skipped automatically.
# ============================================================================
setopt ERR_EXIT PIPE_FAIL

SCRIPT_DIR="${0:A:h}"
source "$SCRIPT_DIR/common.zsh"

start_log setup

# ──────────────────────────────────────────────────────────────────────
# Step 1: System check
# ──────────────────────────────────────────────────────────────────────
banner "[1/8] System Check"

detect_chip || exit 1
detect_system_ram
detect_macos_version

local disk_free
disk_free="$(get_disk_free_gb "$HOME")"

cat <<EOF

$(c_cyan)===========================================================$(c_reset)
  $(c_bold)Mac Llama Manager Setup$(c_reset)
$(c_cyan)===========================================================$(c_reset)

  Chip:        $CHIP_NAME
  Memory:      $MEM_TOTAL_GB GB unified
  Bandwidth:   $MEM_BANDWIDTH
  Disk free:   ${disk_free} GB
  macOS:       $MACOS_VERSION

$(c_cyan)===========================================================$(c_reset)
EOF

if [[ "$MEM_TOTAL_GB" -lt 64 ]]; then
    log_warn "64 GB+ recommended for large models. Smaller models will still work."
fi

if [[ "${disk_free:-0}" -lt 80 ]]; then
    log_warn "Less than 80 GB disk free. Large model downloads may not fit."
fi

confirm_yes_no "Proceed with setup?" || { echo "Aborted."; exit 0; }

# ──────────────────────────────────────────────────────────────────────
# Step 2: Homebrew
# ──────────────────────────────────────────────────────────────────────
banner "[2/8] Homebrew"

if check_homebrew 2>/dev/null; then
    log_info "Homebrew already installed. Skipping."
else
    install_homebrew || exit 1
fi

# ──────────────────────────────────────────────────────────────────────
# Step 3: System dependencies
# ──────────────────────────────────────────────────────────────────────
banner "[3/8] System Dependencies"

if [[ -f "$DEPS_FLAG_FILE" ]]; then
    log_info "Dependencies already installed (flag file exists). Skipping."
else
    # Xcode CLI tools
    check_xcode_cli || install_xcode_cli

    # Brew packages
    local -a brew_packages=(python@3.12 cmake git)
    local pkg
    for pkg in "${brew_packages[@]}"; do
        if brew list "$pkg" &>/dev/null; then
            log_info "$pkg already installed."
        else
            log_info "Installing $pkg..."
            brew install "$pkg" || { log_error "Failed to install $pkg"; exit 1; }
        fi
    done

    touch "$DEPS_FLAG_FILE"
    log_info "System dependencies installed."
fi

# ──────────────────────────────────────────────────────────────────────
# Step 4: Python virtual environment + MLX
# ──────────────────────────────────────────────────────────────────────
banner "[4/8] Python Virtual Environment"

if [[ -f "$VENV_FLAG_FILE" ]] && check_venv 2>/dev/null; then
    log_info "Virtual environment already configured (flag file exists). Skipping."
else
    log_info "Creating virtual environment at $VENV_DIR..."

    # Prefer Homebrew python3.12, fall back to system python3
    local python_bin="python3"
    if command -v python3.12 &>/dev/null; then
        python_bin="python3.12"
    fi

    "$python_bin" -m venv "$VENV_DIR" || { log_error "Failed to create venv."; exit 1; }

    source "$VENV_DIR/bin/activate"

    log_info "Installing MLX packages..."
    pip install --upgrade pip || true
    pip install mlx mlx-lm huggingface-hub || { log_error "Failed to install MLX packages."; exit 1; }

    touch "$VENV_FLAG_FILE"
    log_info "Virtual environment created and MLX installed."
fi

# ──────────────────────────────────────────────────────────────────────
# Step 5: Verify MLX
# ──────────────────────────────────────────────────────────────────────
banner "[5/8] Verify MLX"

activate_venv || exit 1

local mlx_device
mlx_device="$(python3 -c "import mlx.core as mx; print(mx.default_device())" 2>/dev/null)" || mlx_device="FAILED"

if [[ "$mlx_device" == *"gpu"* ]]; then
    log_info "MLX backend: $mlx_device"
else
    log_warn "MLX reports: $mlx_device (expected gpu). Performance may be degraded."
fi

# ──────────────────────────────────────────────────────────────────────
# Step 6: Create model directory
# ──────────────────────────────────────────────────────────────────────
banner "[6/8] Model Directory"

ensure_dir "$MODEL_DIR"
log_info "Model directory: $MODEL_DIR"

echo ""
echo "Models can be downloaded now or later via download-model.zsh."
echo "The main menu (llama-manager.zsh) provides option 2 for downloads."

# ──────────────────────────────────────────────────────────────────────
# Step 7: Create launch script
# ──────────────────────────────────────────────────────────────────────
banner "[7/8] Launch Script"

if [[ -f "$SCRIPT_DIR/start-referee.zsh" ]]; then
    chmod +x "$SCRIPT_DIR/start-referee.zsh"
    log_info "start-referee.zsh is ready."
else
    log_warn "start-referee.zsh not found — expected at $SCRIPT_DIR/start-referee.zsh"
fi

# ──────────────────────────────────────────────────────────────────────
# Step 8: Optional extras
# ──────────────────────────────────────────────────────────────────────
banner "[8/8] Optional Extras"

# Ollama
echo ""
if ! check_ollama 2>/dev/null; then
    if confirm_yes_no "Install Ollama as a fallback inference engine?"; then
        brew install ollama || log_warn "Ollama install failed (non-fatal)."
    fi
else
    log_info "Ollama already installed."
fi

# Shell aliases
echo ""
install_aliases

# ──────────────────────────────────────────────────────────────────────
# Done
# ──────────────────────────────────────────────────────────────────────
cat <<EOF

$(c_cyan)===========================================================$(c_reset)
  $(c_bold)Mac Llama Manager Setup Complete$(c_reset)
$(c_cyan)===========================================================$(c_reset)

  Chip:         $CHIP_NAME ($MEM_TOTAL_GB GB, $MEM_BANDWIDTH)
  Framework:    MLX (mlx-lm)
  Python env:   $VENV_DIR
  Models dir:   $MODEL_DIR
  Launch:       $SCRIPT_DIR/start-referee.zsh
  Endpoint:     http://localhost:8080

  Quick test:   $SCRIPT_DIR/start-referee.zsh --nano  (uses Nano)
  Full model:   $SCRIPT_DIR/start-referee.zsh          (uses Super)

  NEXT STEPS:
  1. Download a model:  $SCRIPT_DIR/download-model.zsh
  2. Run the server:    $SCRIPT_DIR/start-referee.zsh
  3. In game settings, set Local Server -> http://localhost:8080
  4. Play.

  TIPS:
  - Keep the Mac plugged in during inference
  - Quit memory-hungry apps (browsers, Xcode) for best speed
  - Monitor memory: Activity Monitor -> Memory -> Memory Pressure
  - Expected speed: 12-25 tok/s (Super), 60-80 tok/s (Nano)

$(c_cyan)===========================================================$(c_reset)
EOF
