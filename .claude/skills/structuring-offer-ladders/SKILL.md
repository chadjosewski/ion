---
name: structuring-offer-ladders
description: Frames plan tiers, value ladders, and upgrade logic for Llama Manager across macOS, Linux, and Windows platforms
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Structuring-offer-ladders Skill

This skill frames plan tiers, value ladders, and upgrade logic for Llama Manager — mapping hardware capability levels (entry GGUF, mid-range quantization, large unified-memory) to setup complexity, model size, and feature access so users understand what they get at each tier and what motivates moving up.

## Quick Start

1. Identify the user's hardware tier (GPU VRAM / unified memory size)
2. Map that tier to appropriate model sizes and quantization levels (4-bit GGUF vs 8-bit vs MLX native)
3. Define what features unlock at each tier (context window size, GPU layers, concurrent sessions)
4. Frame the upgrade path: what hardware or configuration change moves them to the next tier
5. Express each tier as a preset configuration users can save and load

## Key Concepts

**Hardware tiers drive the ladder** — Llama Manager's value tiers are determined by available unified memory: entry (~16–24GB), mid (~48–64GB), and large (128GB+). Each tier enables progressively larger models and longer context windows.

**Presets are tier artifacts** — Each tier corresponds to a saved `.env` preset in `{platform}/presets/`. A tier upgrade means switching or creating a new preset with higher `CONTEXT_SIZE`, `GPU_LAYERS`, or a larger model path.

**Quantization is the lever** — Within a tier, users can trade quality for speed by choosing 4-bit, 5-bit, or 8-bit GGUF (Linux/Windows) or MLX 4-bit native (macOS). Higher tiers unlock higher-quality quantizations at the same speed.

**Platform shapes the ceiling** — macOS (MLX/Metal) and Linux (Vulkan) both support 128GB unified memory, but Windows (CUDA) is bounded by discrete VRAM. The upgrade logic differs per platform.

## Common Patterns

**Tier table for a platform:**
```
Tier     | Memory  | Model Size | Quant  | Context | Preset flag
---------|---------|------------|--------|---------|------------
Nano     | 16GB    | 7B–13B     | Q4_K_M | 8K      | --nano
Standard | 48GB    | 34B–70B    | Q5_K_M | 16K     | (default)
Large    | 128GB   | 70B–120B   | Q8_0   | 32K+    | (custom preset)
```

**Upgrade trigger messaging** — When doctor (menu option 7) detects available memory, surface which tier the user is on and what the next tier requires. Use `log_info` for current tier, `log_warn` if headroom is tight.

**Preset-as-tier pattern** — Name presets to signal tier: `nano.env`, `standard.env`, `large-32k.env`. Users load a higher preset to "upgrade" without reinstalling anything.

**start-referee flags map to tiers** — `--nano` is the entry tier shortcut. Standard and large tiers are invoked via `-m`, `-c`, and `-ngl` flags or by loading a named preset.