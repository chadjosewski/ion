# Activation & Onboarding

## When to use
When tracing first-run journeys — from a user cloning the repo to successfully launching an inference server for the first time.

## Patterns

**Setup completion gate**
Map option 1 (setup) to the `.X-installed` flag file it writes. If the flag is absent, every other journey is blocked. Verify the flag is checked before options 3, 4, and 11.

**Doctor-first onboarding**
Option 7 (doctor) is the recommended first step on any platform. Trace whether the TUI surfaces this recommendation to new users or leaves them to discover it after a failed option 1.

**Dependency install sequencing (Linux)**
`setup.sh` installs packages, builds llama.cpp, and sets kernel parameters — in that order. A failure at any stage may not roll back prior steps, leaving the system in a partial state with no recovery guidance shown.

## Pitfalls
- On Windows, setup finds VS Build Tools dynamically at runtime. If detection fails mid-setup, the error may appear deep in batch output with no `pause` to keep it visible.
- macOS venv creation (`~/traveller-referee-env`) is silently skipped if Python is missing. The user lands back at the menu with no indication that setup is incomplete.