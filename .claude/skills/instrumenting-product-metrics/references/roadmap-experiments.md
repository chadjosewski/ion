# Roadmap & Experiments Reference

## When to use
When deciding which features to invest in next based on usage signals, or when designing A/B experiments within the TUI.

## Patterns

**Use preset adoption rate to prioritize preset UX improvements**
If `[EVENT] preset_loaded` events are rare relative to `[EVENT] server_started` events, users are re-selecting models manually each session — invest in preset discoverability (e.g., prompt to save on first run completion).

**Use `start-referee.*` frequency to justify non-interactive improvements**
High `referee_start source=cli` counts indicate power users who would benefit from additional CLI flags (e.g., `--profile` to load a named preset non-interactively). Gate new flags behind a `--experimental` flag and log usage:
```bash
log_info "[EVENT] experimental_flag flag=profile value=$PROFILE_NAME"
```

**Track Traveller AI launch rate as integration funnel health**
Option 12 (`do_launch_traveller`) being rarely invoked despite server starts suggests the client integration path has friction. Log launch attempts and failures separately:
```bash
log_info "[EVENT] traveller_launch status=success"
log_warn "[EVENT] traveller_launch status=failed reason=npm_not_found"
```

## Pitfalls
These are local scripts with no telemetry backend — all experiment data is opt-in log analysis, not automatic. Frame roadmap decisions as "patterns we observed in shared log samples" rather than statistically significant A/B results. Collect user-shared logs explicitly; never instrument silent remote reporting.