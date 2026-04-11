# Growth Engineering

## When to use
When designing mechanics that improve activation, retention, or expansion within Llama Manager — preset reuse, model discovery, repeat server launches, and multi-model workflows.

## Patterns

**Preset save as retention signal**
A user who saves a preset (writes to `presets/*.env`) has completed a full cycle: setup → download → run → configure. Treat preset count as a retention depth metric. Users with zero presets are single-session risks.

**Model inventory as expansion surface**
`model-inventory.csv` grows with each download. Surface the inventory count in the TUI banner (`3 models available`) to encourage exploration. Users who have downloaded multiple models are less likely to churn — they have invested in the tool.

**Non-interactive launcher as power-user signal**
`start-referee.*` usage (bypassing the TUI) indicates a user who has internalized the tool and is automating it. Flag this in logs (`log_info "Non-interactive launch"`) so power-user behavior is distinguishable from menu-driven behavior in log analysis.

## Pitfalls
- Growth mechanics built on the TUI menu (tooltips, inventory counts) have no effect on `start-referee.*` users who never see the menu. Ensure non-interactive paths also log enough context to measure.
- Preset proliferation without cleanup produces stale entries that reference deleted models. A preset that fails on load is a retention risk — add existence checks in the preset loader.