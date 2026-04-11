# Measurement and Testing

## When to use
When evaluating whether a messaging change improved user outcomes — reduced setup abandonment, increased preset adoption, or clearer doctor output.

## Patterns

### Proxy signals for TUI messaging
No analytics in shell scripts, so measure indirectly:
- **Setup completion rate:** Presence of `.mlx-installed` / `.llama-built` flag files after first run
- **Preset adoption:** Count of files in `presets/` after N sessions
- **Doctor invocation:** Log entries from `do_doctor()` calls in `logs/`

### Before/after copy comparison method
When changing a prompt or label, document the original wording in `docs/history.md` alongside the rationale for the change. This creates a lightweight audit trail for what was tried and why.

### Validate copy against the actual script path
Before finalizing any messaging, read the script it lives in to confirm the described behavior matches:
```bash
zsh -n mac/setup.zsh   # syntax check
bash -n Linux-AMD/setup.sh
```
If the copy says "installs MLX and creates a venv" — verify that's what `do_setup()` actually does.

## Pitfalls
- Don't treat lack of support requests as proof copy is clear — users may abandon silently rather than ask for help.
- Avoid changing multiple strings at once; if drop-off changes, you won't know which edit caused it.