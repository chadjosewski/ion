# Feedback & Insights Collection

## When to use
After a model run completes, after a failed doctor check, or when a user exits without running a model — capturing what went wrong or what the user skipped.

## Patterns

**Post-run satisfaction prompt (optional, gated by flag):**
```bash
if [[ "${LLAMA_COLLECT_FEEDBACK:-0}" == "1" ]]; then
    read -r "rating?  Rate this session (1–5, or Enter to skip): "
    [[ -n "$rating" ]] && echo "$(date '+%Y-%m-%d %H:%M:%S') rating=$rating model=$MODEL_NAME" >> "$LOG_DIR/feedback.log"
fi
```

**Doctor failure capture:**
```bash
check_vulkan() {
    if ! vulkaninfo &>/dev/null; then
        echo "$(date '+%Y-%m-%d %H:%M:%S') doctor_fail=vulkan" >> "$LOG_DIR/feedback.log"
        c_red; echo "  [MISSING] Vulkan not found — install: sudo dnf install vulkan-tools mesa-vulkan-drivers"; c_reset
    fi
}
```

**Exit without run detection:**
```bash
# In main menu exit handler
if [[ "$(cat "$SCRIPT_DIR/.run-count" 2>/dev/null || echo 0)" == "0" ]]; then
    echo "$(date '+%Y-%m-%d %H:%M:%S') exited_without_run=true" >> "$LOG_DIR/feedback.log"
fi
```

## Pitfalls
- Never make feedback prompts blocking or required. Always provide an Enter-to-skip path. A mandatory prompt before exit will frustrate users running scripts non-interactively via `start-referee` and break automation flows.