#!/bin/zsh
# ============================================================================
# llama-manager.zsh — Main TUI menu for Llama Manager (macOS / Apple Silicon)
#
# Target hardware: MacBook Pro M4 Max / M4 Ultra, 128 GB unified memory
# Target OS:       macOS Sequoia or later
# Framework:       MLX primary, Ollama fallback
#
# Usage: ./llama-manager.zsh
# ============================================================================
setopt ERR_EXIT PIPE_FAIL

SCRIPT_DIR="${0:A:h}"
source "$SCRIPT_DIR/common.zsh"

start_log llama_manager
banner "Mac Local Model Manager v1.0"

# ──────────────────────────────────────────────────────────────────────
# Main menu
# ──────────────────────────────────────────────────────────────────────
main_menu() {
    # Before the loop: zsh's "local x", run again in the same function, prints x=value
    local choice
    while true; do
        echo ""
        echo "=================================================="
        echo "llama.cpp Manager (macOS / MLX)"
        echo "=================================================="
        echo "   1) Setup (Homebrew, MLX, venv)"
        echo "   2) Download Model"
        echo "   3) Run Model"
        echo "   4) Run Default Preset"
        echo "   5) Presets"
        echo "   6) Inventory"
        echo "   7) Doctor"
        echo "   8) Clean / Reset"
        echo "   9) Logs"
        echo "  10) LaunchAgent (auto-start)"
        echo "  11) Quick Launch"
        echo "  12) Launch Traveller AI"
        echo "  13) Exit"
        echo "=================================================="
        read -r "choice?Enter selection [1-13]: "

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
            10) do_launchagent_menu ;;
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
    zsh "$SCRIPT_DIR/setup.zsh" || true
    echo ""
    pause_prompt
}

do_download() {
    zsh "$SCRIPT_DIR/download-model.zsh" || true
    echo ""
    pause_prompt
}

do_run() {
    zsh "$SCRIPT_DIR/run-model.zsh" || true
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
    open "$LOG_DIR" 2>/dev/null || { log_info "Log directory: $LOG_DIR"; ls -lt "$LOG_DIR" | head -n 20; }
}

do_quick_launch() {
    # Ctrl+C stops the server, but the terminal sends it to this shell too, and a
    # non-interactive zsh dies of SIGINT. A no-op trap keeps the menu running; '' would
    # not do, as the child would inherit SIGINT ignored.
    trap ':' INT
    zsh "$SCRIPT_DIR/start-referee.zsh" || true
    trap - INT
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
    local npm_cmd=""
    if command -v npm &>/dev/null; then
        npm_cmd="npm"
    elif [[ -x "/opt/homebrew/bin/npm" ]]; then
        npm_cmd="/opt/homebrew/bin/npm"
    elif [[ -x "/usr/local/bin/npm" ]]; then
        npm_cmd="/usr/local/bin/npm"
    else
        log_error "npm not found. Install Node.js: brew install node"
        echo ""
        pause_prompt
        return
    fi
    if [[ ! -d "$traveller_dir/node_modules" ]]; then
        log_info "node_modules not found — running npm install..."
        ( cd "$traveller_dir" && "$npm_cmd" install ) || {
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
    # The no-op INT trap of do_quick_launch: Ctrl+C stops the dev server, not the menu
    trap ':' INT
    ( cd "$traveller_dir" && "$npm_cmd" run dev ) || true
    trap - INT
    echo ""
    pause_prompt
}

# ──────────────────────────────────────────────────────────────────────
# Clean / Reset sub-menu
# ──────────────────────────────────────────────────────────────────────
do_reset_menu() {
    local choice
    while true; do
        echo ""
        echo "=================================================="
        echo "Clean / Reset"
        echo "=================================================="
        echo "  1) Remove Python venv"
        echo "  2) Clean runtime state only"
        echo "  3) Full reset (venv + runtime state)"
        echo "  4) Delete logs only"
        echo "  5) Delete one model"
        echo "  6) Purge all models"
        echo "  7) Back"
        echo "=================================================="
        read -r "choice?Enter selection [1-7]: "

        case "$choice" in
            1)
                echo "This will remove the Python venv: $VENV_DIR"
                confirm_keyword "YES" && reset_venv
                ;;
            2)
                echo "This will remove runtime state files."
                confirm_keyword "YES" && reset_runtime_only
                ;;
            3)
                echo "This will remove the venv and runtime state."
                confirm_keyword "YES" && reset_full
                ;;
            4)
                echo "This will remove the logs folder."
                confirm_keyword "YES" && reset_logs_only
                ;;
            5)
                delete_one_model || true
                ;;
            6)
                echo "This will delete ALL models under $MODEL_DIR"
                confirm_keyword "YES" && delete_all_models || true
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
# LaunchAgent sub-menu
# ──────────────────────────────────────────────────────────────────────
do_launchagent_menu() {
    local choice
    while true; do
        echo ""
        echo "=================================================="
        echo "LaunchAgent (Auto-Start on Login)"
        echo "=================================================="
        echo "  1) Install / Enable"
        echo "  2) Remove"
        echo "  3) Status"
        echo "  4) View recent logs"
        echo "  5) Back"
        echo "=================================================="
        read -r "choice?Enter selection [1-5]: "

        case "$choice" in
            1) install_launchagent ;;
            2) remove_launchagent ;;
            3) launchagent_status ;;
            4) launchagent_logs ;;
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
