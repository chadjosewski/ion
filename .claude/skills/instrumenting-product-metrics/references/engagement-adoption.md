# Engagement & Adoption Metrics

## When to use
When measuring whether users return to Llama Manager after activation and which features they use repeatedly.

## Patterns

**Non-interactive referee invocations signal automation adoption**
`start-referee.*` called directly (outside the TUI menu) is the strongest retention signal — it means the user has integrated Llama Manager into their workflow:
```bash
log_info "[EVENT] referee_start context=$CONTEXT_SIZE port=$SERVER_PORT model=$(basename "$MODEL_PATH") source=cli"
```
Compare `source=cli` vs `source=menu` to distinguish power users from guided users.

**Preset load frequency indicates habit formation**
In `run-model.*` when a preset file is sourced instead of manual selection:
```bash
log_info "[EVENT] preset_loaded name=$(basename "$preset_file" .env)"
```
High preset load counts relative to manual selections indicate users have settled on a preferred configuration.

**Doctor runs indicate health-check habits**
Log option 7 dispatch in `llama-manager.*`:
```bash
log_info "[EVENT] menu_action option=doctor"
```

## Pitfalls
Menu option numbers differ by platform (Windows has 12 options; macOS/Linux have 13). Do not hardcode option numbers in event names — use descriptive labels (`option=doctor`, not `option=7`) so cross-platform log aggregation is consistent.