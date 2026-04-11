# Distribution

## When to use
When deciding where messaging should appear in the user journey — which script surfaces a message, at what point in the flow, and how persistently.

## Patterns

### First-run gate: setup.zsh / setup.sh / setup.bat
The highest-leverage moment. Users have committed to the tool but haven't seen results yet. Use this surface for:
- One-time orientation (`This runs once and builds the inference engine for your hardware.`)
- Expectation setting (time, reboot requirements)
- Clear confirmation on success (`Setup complete. Run option 3 to launch your first model.`)

### Recurring surface: main TUI menu banner
Shown every session. Keep it static and identity-affirming — not instructional. Tagline should reinforce the value proposition without repeating setup instructions.

### Exit surface: doctor output and logs
Users who reach doctor or logs are debugging. Copy here should be diagnostic, not promotional. Lead with status, follow with actionable fix — no taglines.

## Pitfalls
- Don't repeat setup instructions in the main menu — users who've completed setup will see them every run and learn to ignore everything in that region.
- Don't put time-sensitive copy (version numbers, download sizes) in hardcoded banner strings — it will go stale.