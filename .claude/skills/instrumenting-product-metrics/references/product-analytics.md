# Product Analytics Reference

## When to use
When setting up log parsing, defining event schemas, or building a post-hoc analytics pipeline from Llama Manager's plaintext logs.

## Patterns

**Consistent `[EVENT]` prefix enables grep-based extraction**
All structured events use the same prefix so a single grep extracts the full funnel across platforms:
```bash
grep '\[EVENT\]' {mac,Linux-AMD}/logs/*.log | sort -t= -k2
```
On Windows, logs land in `Windows-Nvidia\logs\` — aggregate separately then merge.

**Event schema: flat key=value pairs**
Keep all event fields on one line with no quoting unless the value contains spaces:
```bash
log_info "[EVENT] event_name key1=val1 key2=val2 key3=val3"
```
This format parses with `awk -F'[= ]'` without external JSON tooling — critical since these are shell scripts with no JSON dependency.

**Session boundary: log file name is the session ID**
Logs are named `{function}_YYYYmmdd_HHMMSS.log`. Use the timestamp as a session identifier when correlating funnel stages across events in the same file.

## Pitfalls
Log rotation is not implemented — `logs/` will grow unbounded on long-running machines. Analytics pipelines should archive processed log files or filter by date range to avoid reprocessing. Do not rely on log file count as a proxy for session count; a single session can write to multiple log files if multiple subscripts run.