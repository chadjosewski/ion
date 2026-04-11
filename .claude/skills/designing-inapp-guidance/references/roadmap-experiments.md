# Roadmap & Experiments

## When to use
When testing guidance copy variations, new menu options, or flow changes before committing them across all three platforms. Use flag files or environment variables to gate experimental behavior.

## Patterns

**Feature flag via environment variable:**
```bash
if [[ "${LLAMA_EXPERIMENTAL_TOUR:-0}" == "1" ]]; then
    do_guided_tour
fi
```

**A/B guidance copy via flag file:**
```bash
if [[ -f "$SCRIPT_DIR/.guidance-v2" ]]; then
    log_info "Tip: GPU layers auto-detected from available VRAM — no tuning needed."
else
    log_info "Set GPU layers to 999 to offload the full model to GPU."
fi
```

**Staged rollout — macOS first, then Linux:**
Implement on `mac/` scripts first. Once validated, port identical logic to `Linux-AMD/` using `bash` equivalents (`read -p` vs `read -r "var?"`), then to `Windows-Nvidia/` batch scripts.

## Pitfalls
- Batch scripts cannot `source` flag files. Windows experiments must be gated via `IF EXIST .flag-file` checks or environment variables set before calling the script. Do not design an experiment that relies on sourcing a flag file — it will break the Windows platform silently.