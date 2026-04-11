# Conversion Optimization

## When to use
When rewriting TUI prompts, menu labels, or setup CTAs to reduce drop-off at key decision points — first-run setup, model download, or server launch.

## Patterns

### Lead with the outcome, gate on the action
Instead of describing what a step does, state what the user will have when it's done:
```
Press 1 to build the inference engine — takes 10–20 minutes, runs once.
```
Not: `Option 1: Setup (installs dependencies and compiles llama.cpp)`

### Reduce perceived cost at friction points
When a step is long or requires a reboot, frame the cost as bounded and one-time:
```
Setup compiles llama.cpp with Vulkan support. This runs once and unlocks all GPU-accelerated inference.
```

### Make the default choice obvious
When presenting options, highlight the recommended path inline:
```
[1] Run default preset (recommended — Mistral 7B, 16K context)
[2] Select a different model
```

## Pitfalls
- Don't bury the time cost — if setup takes 20 minutes, say so upfront or users will Ctrl-C mid-build.
- Avoid vague CTAs like "Continue" or "Proceed" — always name what happens next.