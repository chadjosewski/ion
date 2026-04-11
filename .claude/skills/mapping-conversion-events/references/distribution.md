# Distribution

## When to use
When planning how users discover, install, or share Llama Manager across platforms — including first-run paths, shell alias setup, systemd/LaunchAgent auto-start, and Traveller AI integration.

## Patterns

**Shell alias as distribution surface**
Menu option 8 (macOS) installs a shell alias so users type `llama` instead of navigating to the repo. Measure alias installation rate as a leading indicator of retained users — users who set an alias are far more likely to return.

**Auto-start as top-of-funnel for always-on use**
LaunchAgent (macOS option 10) and systemd user service (Linux option 10) convert one-time users into persistent ones. Track presence of the service config file as a "committed user" signal.

**Traveller AI launch as cross-product funnel entry**
Menu option 12 bridges Llama Manager to the Traveller AI client. If npm or `node_modules` is missing, this fails silently. Log the failure and surface the remediation (`brew install node` / `sudo dnf install nodejs npm`) — this is a high-value conversion point.

## Pitfalls
- The `start-referee.*` non-interactive launcher is the primary distribution path for automated or scripted environments. Flags must remain stable — breaking `--nano` or `-m` breaks downstream automation users silently.
- Windows lacks a native auto-start option in the current menu (12 options vs 13). Users on Windows have no equivalent to LaunchAgent — document this gap rather than overpromising.