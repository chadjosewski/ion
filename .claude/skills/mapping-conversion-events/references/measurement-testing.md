# Measurement & Testing

## When to use
When defining what success looks like at each funnel stage and how to verify it — both during development and in production log review.

## Patterns

**Flag files as binary setup metrics**
Check for `.mlx-installed` (macOS) and `.llama-built` (Linux) to confirm setup conversion without re-running the full script. Absence after setup = drop-off. Presence without a working binary = false positive — pair with `mlx_lm.server --help` or `llama-server --version`.

**HTTP probe as server-start metric**
The authoritative server-ready signal is `curl -s http://localhost:${SERVER_PORT:-8080}/v1/models`. A 200 response with a model list = converted. Timeout or connection refused = failed launch. Add this probe to the doctor check so users can self-diagnose.

**Log grep as funnel reconstruction**
Reconstruct any session from `{platform}/logs/`:
```bash
grep -h "log_info\|log_error" Linux-AMD/logs/*.log | sort
```
Each `log_info` at function entry/exit produces a breadcrumb. Gaps in the breadcrumb sequence identify where the session ended.

## Pitfalls
- Logs are only written if `ENABLE_LOGGING=1` (the default). Users who set `ENABLE_LOGGING=0` produce no evidence — measure opt-out rate before relying on logs as the sole source of truth.
- Context window and GPU layer counts in presets are not validated at load time. A preset with an impossible `CONTEXT_SIZE` fails at server launch, not at preset selection — the log blame will point to the wrong stage.