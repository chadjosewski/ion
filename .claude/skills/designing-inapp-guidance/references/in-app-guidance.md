# In-App Guidance Patterns

## When to use
Anywhere a user must make a consequential choice — GPU layer count, context size, model format, preset name — or before a slow/destructive operation.

## Patterns

**GPU layer tip during model launch:**
```bash
log_info "GPU layers: $GPU_LAYERS (VRAM available: $(get_vram_gb)GB)"
log_info "Set -ngl lower if llama-server exits immediately with out-of-memory."
```

**Context window tradeoff note:**
```bash
log_info "Context size: $CONTEXT_SIZE tokens. Larger context uses more VRAM. Reduce if launch fails."
```

**Destructive action warning before clean/reset:**
```bash
c_yellow; echo "  This will remove all presets, logs, and the compiled llama.cpp binary."; c_reset
read -r "confirm?  Continue? [y/N]: "
[[ "$confirm" != "y" ]] && { log_info "Cancelled."; return 0; }
```

## Pitfalls
- Never print guidance only *after* a failure — by then the server process has exited and the terminal may have scrolled. Put tips *before* the long operation so users can act on them before waiting 10–20 minutes for a build.