#!/usr/bin/env bash
# ============================================================================
# llama-manager.sh — Main TUI menu for Llama Manager (Fedora / AMD Vulkan)
#
# Target hardware: ASUS ROG Flow Z13 2025 (Ryzen AI MAX+, Radeon 8060S)
# Target OS:       Fedora 42
# Backend:         llama.cpp with Vulkan (RADV)
#
# Usage: ./llama-manager.sh
# ============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=common.sh
source "$SCRIPT_DIR/common.sh"

start_log llama_manager
banner "Fedora Local Model Manager v1.0"

# ──────────────────────────────────────────────────────────────────────
# Main menu
# ──────────────────────────────────────────────────────────────────────
main_menu() {
    while true; do
        echo ""
        echo "=================================================="
        echo "llama.cpp Manager"
        echo "=================================================="
        echo "   1) Build / Setup"
        echo "   2) Download Model"
        echo "   3) Run Model"
        echo "   4) Run Default Preset"
        echo "   5) Presets"
        echo "   6) Inventory"
        echo "   7) Doctor"
        echo "   8) Clean / Reset"
        echo "   9) Logs"
        echo "  10) Systemd Service"
        echo "  11) Quick Launch"
        echo "  12) Launch Traveller AI"
        echo "  13) Exit"
        echo "=================================================="
        local choice
        read -rp "Enter selection [1-13]: " choice

        case "$choice" in
            1)  do_setup ;;
            2)  do_download ;;
            3)  do_run ;;
            4)  do_run_default ;;
            5)  do_presets ;;
            6)  do_inventory ;;
            7)  do_doctor ;;
            8)  do_reset_menu ;;
            9)  do_logs ;;
            10) do_systemd_menu ;;
            11) do_quick_launch ;;
            12) do_launch_traveller ;;
            13) exit 0 ;;
            *)  echo "Invalid selection." ;;
        esac
    done
}

# ──────────────────────────────────────────────────────────────────────
# Menu actions
# ──────────────────────────────────────────────────────────────────────

do_setup() {
    bash "$SCRIPT_DIR/setup.sh" || true
    echo ""
    pause_prompt
}

do_download() {
    bash "$SCRIPT_DIR/download-model.sh" || true
    echo ""
    pause_prompt
}

do_run() {
    bash "$SCRIPT_DIR/run-model.sh" || true
    echo ""
    pause_prompt
}

do_run_default() {
    start_log run_default_preset
    run_default_preset || true
    echo ""
    pause_prompt
}

do_presets() {
    start_log presets
    preset_manager || true
    echo ""
    pause_prompt
}

do_inventory() {
    start_log inventory
    inventory_manager || true
    echo ""
    pause_prompt
}

do_doctor() {
    start_log doctor
    doctor || true
    echo ""
    pause_prompt
}

do_logs() {
    ensure_dir "$LOG_DIR"
    if command -v xdg-open &>/dev/null; then
        xdg-open "$LOG_DIR" &>/dev/null &
    else
        log_info "Log directory: $LOG_DIR"
        ls -lt "$LOG_DIR" | head -n 20
    fi
}

do_quick_launch() {
    bash "$SCRIPT_DIR/start-referee.sh" || true
    echo ""
    pause_prompt
}

do_launch_traveller() {
    local traveller_dir
    traveller_dir="$(cd "$SCRIPT_DIR/../../Traveller_AI" 2>/dev/null && pwd)" || {
        log_error "Traveller AI repo not found at $SCRIPT_DIR/../../Traveller_AI"
        log_error "Make sure Llama-Manager and Traveller_AI are in the same parent directory."
        echo ""
        pause_prompt
        return
    }
    if [[ ! -f "$traveller_dir/package.json" ]]; then
        log_error "package.json not found in $traveller_dir — is this the right repo?"
        echo ""
        pause_prompt
        return
    fi
    if ! command -v npm &>/dev/null; then
        log_error "npm not found. Install Node.js: sudo dnf install nodejs"
        echo ""
        pause_prompt
        return
    fi
    if [[ ! -d "$traveller_dir/node_modules" ]]; then
        log_info "node_modules not found — running npm install..."
        ( cd "$traveller_dir" && npm install ) || {
            log_error "npm install failed."
            echo ""
            pause_prompt
            return
        }
    fi

    banner "Traveller AI Dev Server"
    log_info "Directory : $traveller_dir"
    log_info "URL       : http://localhost:5173"
    log_info "Press Ctrl+C to stop and return to menu."
    echo ""
    ( cd "$traveller_dir" && npm run dev )
    echo ""
    pause_prompt
}

# ──────────────────────────────────────────────────────────────────────
# Clean / Reset sub-menu
# ──────────────────────────────────────────────────────────────────────
do_reset_menu() {
    while true; do
        echo ""
        echo "=================================================="
        echo "Clean / Reset"
        echo "=================================================="
        echo "  1) Clean build artifacts only"
        echo "  2) Clean runtime state only"
        echo "  3) Full reset (build + runtime state)"
        echo "  4) Delete logs only"
        echo "  5) Delete one GGUF model"
        echo "  6) Purge all GGUF models"
        echo "  7) Back"
        echo "=================================================="
        local choice
        read -rp "Enter selection [1-7]: " choice

        case "$choice" in
            1)
                echo "This will remove the build directory: $BUILD_DIR"
                if confirm_keyword "YES"; then
                    reset_build_only
                fi
                ;;
            2)
                echo "This will remove runtime state files."
                if confirm_keyword "YES"; then
                    reset_runtime_only
                fi
                ;;
            3)
                echo "This will remove build artifacts and runtime state."
                if confirm_keyword "YES"; then
                    reset_full
                fi
                ;;
            4)
                echo "This will remove the logs folder."
                if confirm_keyword "YES"; then
                    reset_logs_only
                fi
                ;;
            5)
                delete_one_model
                ;;
            6)
                echo "This will delete all GGUF files under $MODEL_DIR"
                if confirm_keyword "YES"; then
                    delete_all_models
                fi
                ;;
            7)
                return 0
                ;;
            *)
                echo "Invalid selection."
                ;;
        esac
        echo ""
        pause_prompt
    done
}

# ──────────────────────────────────────────────────────────────────────
# Systemd Service sub-menu
# ──────────────────────────────────────────────────────────────────────
do_systemd_menu() {
    while true; do
        echo ""
        echo "=================================================="
        echo "Systemd Service"
        echo "=================================================="
        echo "  1) Install / Enable service"
        echo "  2) Remove service"
        echo "  3) Service status"
        echo "  4) View recent journal logs"
        echo "  5) Back"
        echo "=================================================="
        local choice
        read -rp "Enter selection [1-5]: " choice

        case "$choice" in
            1) install_systemd_service ;;
            2) remove_systemd_service ;;
            3) systemd_service_status ;;
            4) systemd_service_journal ;;
            5) return 0 ;;
            *) echo "Invalid selection." ;;
        esac
        echo ""
        pause_prompt
    done
}

# ──────────────────────────────────────────────────────────────────────
# Entry point
# ──────────────────────────────────────────────────────────────────────
main_menu
