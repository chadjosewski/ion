# Growth Engineering

## When to use
When adding messaging that nudges users toward higher-value behaviors: saving presets, enabling auto-start, launching Traveller AI, or upgrading context window size.

## Patterns

### Post-success nudge (inline, after a completed action)
Surface the next logical step immediately after a win:
```
Model running on port 8080.
Tip: Save this configuration as a preset — press 5 from the main menu.
```

### Capability unlock framing
When a feature requires prior setup (e.g., Traveller AI requires npm), show the locked state with a clear unlock path rather than hiding it:
```
[12] Launch Traveller AI  (requires: npm — brew install node)
```

### Preset as retention mechanic
Presets reduce friction for returning users. Prompt for preset save at the end of a successful model run, not before:
```
Server stopped. Save these settings as a preset for next time? [y/N]
```

## Pitfalls
- Don't surface growth nudges during error states — if setup failed, a "try Traveller AI" prompt is noise.
- Avoid stacking multiple nudges in one screen; one next-step CTA per surface is the limit.