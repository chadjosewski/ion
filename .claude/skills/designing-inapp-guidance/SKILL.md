---
name: designing-inapp-guidance
description: Builds tooltips, tours, and contextual guidance for Llama Manager TUI menus and scripts across macOS, Linux, and Windows platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Designing-inapp-guidance Skill

This skill designs and implements in-app guidance — inline help text, contextual tips, guided tours, and menu-level tooltips — within the Llama Manager TUI shell scripts. Guidance lives inside the shell scripts themselves as printed text, help flags, and contextual prompts surfaced at the right moment in each platform's workflow.

## Quick Start

1. Read the target platform's main menu script and common library to understand existing UI patterns (`mac/llama-manager.zsh`, `Linux-AMD/llama-manager.sh`, or `Windows-Nvidia/llama-manager.bat`).
2. Identify where users get stuck: first-run setup, model selection, preset management, GPU layer tuning.
3. Add guidance at the point of friction — not as a separate help screen, but inline where the action occurs.
4. Follow the platform's existing color and logging conventions (`c_cyan`, `c_yellow`, `log_info`).

## Key Concepts

**Contextual over modal** — Guidance should appear at the moment of decision, not require a separate help menu visit. Print a tip before a destructive action, not after.

**Platform-aware copy** — Each platform has different hardware (Metal vs Vulkan vs CUDA), different commands (`pkill` vs `systemctl` vs Task Manager), and different paths. Guidance must reflect the actual platform, not generic advice.

**Progressive disclosure** — First-run flows (option 1 setup) warrant fuller explanation. Repeat users running option 3 (run model) should see minimal output. Use flag files (`.setup-complete`, `.first-run-done`) to track state and suppress repeated guidance.

**Help flags on every subscript** — Every feature script (`setup.sh`, `run-model.zsh`, `start-referee.bat`) should respond to `-h` / `--help` with a compact usage block matching the style in CLAUDE.md's command tables.

## Common Patterns

**Inline tip before a slow operation:**
```bash
# Bash/Zsh
log_info "Building llama.cpp with Vulkan support. This takes 10–20 minutes on first run."
log_info "Subsequent builds are skipped if the binary already exists."
```

**First-run banner guidance:**
```bash
if [[ ! -f "$SCRIPT_DIR/.setup-complete" ]]; then
    c_cyan; echo "  First time here? Start with option 1 (Setup) to install dependencies."; c_reset
fi
```

**Contextual GPU layer tip during model selection:**
```bash
log_info "GPU layers set to 999 — all layers offloaded to GPU ($(get_vram_gb)GB available)."
log_info "Reduce this value if you see out-of-memory errors at startup."
```

**Help block for subscripts (`-h` / `--help`):**
```bash
show_help() {
    echo "Usage: ./start-referee.sh [OPTIONS]"
    echo ""
    echo "  -m PATH     Model file (.gguf)"
    echo "  -c SIZE     Context window size (default: 16384)"
    echo "  -ngl N      GPU layers to offload (default: 999)"
    echo "  -p PORT     Server port (default: 8080)"
    echo "  --nano      Use the Nano (smaller/faster) model preset"
    echo "  -h          Show this help"
}
```

**Preset tour on first preset save:**
```bash
log_info "Preset saved to: $PRESET_DIR/$preset_name.env"
log_info "Load it next time with option 4 (Run default preset) or from option 5 (Manage presets)."
```

**Doctor output as guided checklist:**
Each doctor check should print its status clearly so users know exactly what to fix:
```bash
check_vulkan() {
    if vulkaninfo &>/dev/null; then
        c_green; echo "  [OK] Vulkan detected"; c_reset
    else
        c_red; echo "  [MISSING] Vulkan not found"; c_reset
        log_warn "Install with: sudo dnf install vulkan-tools mesa-vulkan-drivers"
    fi
}
```