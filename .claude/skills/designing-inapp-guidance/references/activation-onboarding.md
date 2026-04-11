# Activation & Onboarding Guidance

## When to use
When a user runs a platform script for the first time and hasn't completed setup. Detect via absence of flag files (`.setup-complete`, `.first-run-done`).

## Patterns

**First-run banner in main menu:**
```bash
if [[ ! -f "$SCRIPT_DIR/.setup-complete" ]]; then
    c_cyan; echo "  Welcome! Start with option 1 (Setup) to install dependencies and build the inference engine."; c_reset
    echo ""
fi
```

**Post-setup completion marker:**
```bash
touch "$SCRIPT_DIR/.setup-complete"
log_info "Setup complete. Run option 2 to download a model, then option 3 to launch the server."
```

**First download guidance (model selection):**
```bash
if [[ ! -f "$SCRIPT_DIR/model-inventory.csv" ]]; then
    log_info "No models found yet. Option 2 downloads models from Hugging Face Hub."
    log_info "Recommended starting point: a 4-bit quantized 7B or 13B GGUF model."
fi
```

## Pitfalls
- Do not show first-run guidance on every launch — write the flag file immediately after setup completes, not after a separate confirmation step. Delayed writes cause repeated banners on interrupted setups.