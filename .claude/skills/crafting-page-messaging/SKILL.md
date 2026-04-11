---
name: crafting-page-messaging
description: Writes conversion-focused messaging for pages and key CTAs in Llama Manager across macOS, Linux, and Windows platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Crafting-page-messaging Skill

Crafts clear, action-oriented messaging for Llama Manager's user-facing surfaces — TUI banners, menu labels, setup prompts, doctor output, README sections, and CTA text. Messaging is grounded in the technical reality of each platform (MLX on Apple Silicon, Vulkan on AMD, CUDA on NVIDIA) and tuned to the audience: developers who want local LLM inference running fast with minimal friction.

## Quick Start

1. Identify the surface: TUI menu, README, banner string, doctor output, or setup prompt
2. Read the relevant script to understand the current wording and context
3. Rewrite to lead with the user outcome, not the mechanism
4. Keep CTAs imperative and specific (`Run a 70B model now` > `Start inference`)
5. Match tone to platform conventions (Zsh/macOS: concise; Bash/Linux: direct; Batch/Windows: plain)

## Key Concepts

- **Outcome-first framing:** Lead with what the user gains (`Run 70B models in full GPU memory`) before how it works
- **Platform specificity:** Name the hardware benefit explicitly — "Metal GPU", "Vulkan AMD", "CUDA NVIDIA" — to build trust with technical users
- **Progressive disclosure:** Banner and menu labels are terse; README sections and doctor output can elaborate
- **CTA clarity:** Every prompt that asks the user to act should name the action and the result (`Press 1 to install dependencies and build llama.cpp`)
- **Error messaging:** Doctor and setup failure messages should state what failed, why it matters, and the next step — never just an error code

## Common Patterns

### TUI Banner Tagline
```
Local LLM inference. Full GPU memory. No cloud required.
```

### Menu Option Labels
Lead with the verb, follow with the object:
- `Run model` not `Model runner`
- `Download model` not `Model download`
- `View logs` not `Logs viewer`

### Setup CTA (first-run)
```
Run setup once to install dependencies and compile the inference engine for your hardware.
```

### Doctor Success/Failure
- Success: `GPU detected: AMD RX 7900 XTX — Vulkan ready`
- Failure: `Vulkan driver not found. Install with: sudo dnf install vulkan-tools`

### README Section Opening
Start with the concrete capability, then the constraint it removes:
```
Llama Manager runs 70B–120B parameter models fully in GPU memory on hardware you already own — no cloud subscription, no quantization compromise on Apple Silicon.
```

### Preset/Config Prompt
Be explicit about what gets saved and where:
```
Save current settings as a preset? This stores model path, context size, and GPU layers to presets/<name>.env for one-command reuse.
```