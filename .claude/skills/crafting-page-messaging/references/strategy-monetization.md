# Strategy and Monetization

## When to use
When shaping the overall messaging posture of Llama Manager — what the tool stands for, what it's not, and how copy reinforces the positioning across all surfaces.

## Patterns

### Core positioning statement (for README and banners)
Llama Manager's value is hardware you already own, running models without a cloud bill. Anchor all top-level copy to this:
```
Run 70B–120B parameter models fully in GPU memory — on hardware you own, with no subscription.
```

### Anti-cloud framing (use sparingly, only in README)
The "no cloud required" message resonates with the target audience (privacy-conscious developers, air-gapped deployments). Use it in README section openers, not in TUI strings where it reads as defensive.

### Capability ladder: surface what's possible, not just what's available
Copy should reflect the ceiling, not just the floor:
```
Llama Manager is built for 128GB unified memory — run full 120B models without quantization compromise.
```
Even if a user has 32GB, the ceiling copy signals this is a serious tool, not a toy.

## Pitfalls
- Don't position against specific cloud providers by name — the copy ages poorly and narrows the audience.
- Avoid feature-list copy in strategy surfaces (README H1, banner); save feature enumeration for setup and doctor output where specifics matter.