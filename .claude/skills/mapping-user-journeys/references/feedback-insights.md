# Feedback & Insights

## When to use
When collecting signals from log files, error paths, and user-facing prompts to understand where journeys break down most often.

## Patterns

**Error path frequency in logs**
`grep "ERROR" {platform}/logs/*.log | sort | uniq -c | sort -rn` surfaces the most common failure points across sessions. Map each top error back to its script location to prioritize fixes.

**`pause_prompt` as implicit feedback gate**
Every `pause_prompt` call is a point where the user must acknowledge a state change. Trace these across all platforms — they mark the boundaries of discrete journey stages and are the natural collection points for in-app feedback prompts if the TUI ever adds one.

**Doctor output as structured feedback**
Option 7 (doctor) already assembles a dependency and hardware report. This output could serve as a structured diagnostic artifact. Trace `do_doctor()` in each platform's common library to see what it reports vs what it silently skips.

## Pitfalls
- Log files record what the script did, not what the user intended. A user who selects option 3, gets a silent failure, and immediately selects option 3 again appears in logs as two separate run attempts with no indication that the first was unexpected.
- On Windows, batch error output goes to stdout by default. `2>nul` suppression in setup scripts hides errors that would be valuable diagnostic signals. Audit all `2>nul` uses before assuming Windows logs are complete.