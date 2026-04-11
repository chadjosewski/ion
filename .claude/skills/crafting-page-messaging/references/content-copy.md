# Content Copy

## When to use
When writing or editing any user-visible string: banner taglines, menu option labels, doctor output, README section openers, or preset save prompts.

## Patterns

### TUI surface hierarchy
Match verbosity to surface area:
- **Banner:** One line, outcome-first — `Local LLM inference. Full GPU memory. No cloud required.`
- **Menu label:** Verb + object — `Download model`, `View logs`, `Run default preset`
- **Inline prompt:** Full sentence with result — `Save these settings to presets/<name>.env for one-command reuse?`

### Platform-specific copy signals trust
Name the hardware stack explicitly in setup and doctor output:
```
# macOS
MLX installed — Metal GPU acceleration active on Apple Silicon.

# Linux
Vulkan driver detected: RADV. AMD GPU ready for inference.

# Windows
CUDA toolkit found. NVIDIA GPU layers enabled.
```

### Error copy: state, impact, fix
Three parts, one line each:
```
Vulkan driver not found.
Without it, inference runs on CPU — ~10x slower.
Fix: sudo dnf install vulkan-tools
```

## Pitfalls
- Don't use passive voice in error messages (`was not detected`) — use active (`not found`) and follow with a fix.
- Avoid platform-generic copy when platform-specific copy is possible; "GPU acceleration enabled" is weaker than "Metal GPU active."