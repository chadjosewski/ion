# Product Analytics for Shell Scripts

## When to use
When tracking which features are used, how often setup completes, and where users abandon flows — without network telemetry. All analytics are local, file-based counters.

## Patterns

**Increment a run counter on each model launch:**
```bash
increment_counter() {
    local file="$SCRIPT_DIR/.$1-count"
    local n
    n=$(cat "$file" 2>/dev/null || echo 0)
    echo $(( n + 1 )) > "$file"
}
increment_counter "run"
```

**Log feature usage to a plain-text analytics file:**
```bash
echo "$(date '+%Y-%m-%d %H:%M:%S') action=preset_saved preset=$preset_name" >> "$LOG_DIR/usage.log"
```

**Doctor summary for operator review:**
```bash
echo "Setup attempts: $(cat "$SCRIPT_DIR/.setup-count" 2>/dev/null || echo 0)"
echo "Model runs: $(cat "$SCRIPT_DIR/.run-count" 2>/dev/null || echo 0)"
echo "Presets saved: $(ls "$PRESET_DIR"/*.env 2>/dev/null | wc -l)"
```

## Pitfalls
- Counter files in `$SCRIPT_DIR` are lost on clean/reset (option 8). If longitudinal data matters, write counters to `$LOG_DIR` which is preserved across resets, or explicitly exclude counter files from the clean step.