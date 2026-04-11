# Feedback & Insights Reference

## When to use
When collecting user feedback signals, interpreting error patterns as product signals, or triaging which pain points to address first.

## Patterns

**Error log clustering reveals the highest-friction setup steps**
Run across all platforms to find where errors concentrate:
```bash
grep '\[ERROR\]' {mac,Linux-AMD}/logs/*.log | sed 's/.*\[ERROR\] //' | sort | uniq -c | sort -rn | head -20
```
The top error strings are your feedback backlog — each represents a user who hit a wall.

**`log_warn` before server start indicates unmet expectations**
Warnings emitted during `run-model.*` before `[EVENT] server_started` — such as GPU layer count fallback or context size reduction — are silent product failures that users may not notice until inference is slow. Surface these as explicit user-facing messages, not just log entries.

**Doctor failure categories map directly to support burden**
Tag `[EVENT] doctor_finding` with a `severity=` field to distinguish blockers from warnings:
```bash
log_info "[EVENT] doctor_finding type=missing dep=cmake severity=blocker"
log_info "[EVENT] doctor_finding type=suboptimal dep=vulkan_version severity=warning"
```
Blocker findings with no subsequent `[EVENT] setup_complete` in the session confirm the user was stopped by that dependency.

## Pitfalls
Users running into setup errors rarely file issues — they silently drop off. Log evidence is the only feedback signal available without an explicit reporting mechanism. Treat any `log_error` in `do_setup` that is not followed by `setup_complete` as an implicit bug report worth investigating.