# In-App Guidance Metrics

## When to use
When determining where users need hints, warnings, or nudges inside the TUI to avoid drop-off.

## Patterns

**Log every `log_warn` call that surfaces to the user as a guidance touchpoint**
Warnings in `common.sh` / `common.zsh` are the primary in-app guidance mechanism. Tag high-signal warnings with an event prefix so they appear in aggregation:
```bash
log_warn "[EVENT] guidance_shown type=missing_gpu platform=linux"
```
Guidance events clustered at setup indicate onboarding friction that warrants inline instructions.

**Track pause_prompt exits as guidance failure signals**
When users hit `pause_prompt` after an error and then exit (no subsequent `[EVENT]` in the session), that gap marks a guidance failure:
```bash
log_info "[EVENT] guidance_shown type=error_pause context=setup"
```

**Doctor output is the primary self-service guidance surface**
When `doctor.*` reports a missing dependency, log which dependency so guidance copy can be prioritized:
```bash
log_info "[EVENT] doctor_finding type=missing dep=vulkan-tools"
```

## Pitfalls
The TUI has no persistent state between sessions — users who exit and return start fresh. Guidance events must be inferred from per-session log files. Do not assume a user saw guidance in a prior session when designing nudge copy.