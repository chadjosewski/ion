# Product Analytics

## When to use
When identifying what user behavior signals exist (or should exist) in logs, and where instrumentation gaps make it impossible to know if a feature is working in production.

## Patterns

**Log coverage per menu option**
Each feature script should write a timestamped log entry at start and end. Grep for `log_info` in each subscript's entry function. Options with no log entries are invisible in `logs/` and cannot be audited.

**Error rate proxy via log files**
`log_error` calls are the closest proxy to an error rate. Grep `log_error` across all platform scripts and confirm each has a corresponding log file write — not just terminal output.

**Setup flag as activation signal**
The `.X-installed` flag file (e.g., `.mlx-installed`, `.llama-built`) is the only persistent signal that setup completed. If these flags are missing or not consistently named, it is impossible to determine whether a given machine ever completed setup.

## Pitfalls
- Log files in `{platform}/logs/` are append-only and never rotated. On long-running machines, logs grow unbounded. There is no built-in log size warning or rotation mechanism to trace.
- `start-referee.*` launched as a systemd service or LaunchAgent may write to a different log path than the TUI logs, making it difficult to correlate session start with setup history.