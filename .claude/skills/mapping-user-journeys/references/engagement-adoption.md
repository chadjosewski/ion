# Engagement & Feature Adoption

## When to use
When auditing which menu options users are likely to discover and use repeatedly versus features that exist but are never surfaced during normal use.

## Patterns

**Default preset fast path**
Option 4 (run default preset) is the fastest return path for repeat users. Trace whether setup or run-model ever prompts the user to save a preset, or if option 4 silently no-ops when no default exists.

**Preset save prompt surfacing**
After a successful option 3 (run model) session, check whether the scripts offer to save the configuration as a preset. If not, users must discover option 5 independently — a common adoption gap.

**Traveller AI integration discoverability**
Option 12 (launch Traveller AI) depends on npm and a sibling repo. Trace whether the menu communicates this dependency at selection time or only fails after the user chooses the option.

## Pitfalls
- Options 8 (clean/reset) and 10 (LaunchAgent/systemd) are destructive or system-modifying but appear in the same numbered list as safe options. No visual distinction or confirmation prompt guards them in some platforms.
- Repeat users who skip option 7 (doctor) may not notice when a dependency silently degrades (e.g., Vulkan driver update breaks detection).