# Engagement & Feature Adoption

## When to use
When surfacing lesser-known features (presets, doctor, start-referee) to users who have completed setup but haven't used them. Track adoption via presence of files in `presets/` or `.preset-intro-shown`.

## Patterns

**Preset nudge after third manual model run:**
```bash
local run_count
run_count=$(cat "$SCRIPT_DIR/.run-count" 2>/dev/null || echo 0)
if (( run_count == 3 )) && [[ ! -d "$PRESET_DIR" || -z "$(ls -A "$PRESET_DIR" 2>/dev/null)" ]]; then
    log_info "Tip: Save this configuration as a preset (option 5) to relaunch with one keypress next time."
fi
```

**Doctor reminder after failed server start:**
```bash
log_warn "Server failed to start. Run option 7 (Doctor) to verify GPU drivers and dependencies."
```

**start-referee discovery after 5 interactive runs:**
```bash
log_info "Tip: Use ./start-referee.sh to launch the last preset non-interactively — ideal for scripts and auto-start."
```

## Pitfalls
- Nudges shown too early (before the user has a working setup) create noise. Gate all adoption prompts behind `.setup-complete` existing and at least one successful model run recorded.