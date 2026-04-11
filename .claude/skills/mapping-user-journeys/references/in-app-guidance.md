# In-App Guidance

## When to use
When identifying where users need contextual help — prompts, defaults, inline feedback — and where that guidance is absent or misleading.

## Patterns

**Prompt default display**
Grep for `read -r` (zsh) and `read -p` (bash) calls. Each should show a default value in brackets (e.g., `[16384]`). Flag any prompt that accepts freeform input without a default or validation feedback.

**`pause_prompt` coverage after errors**
Every `return 1` or `exit 1` path should be preceded by `log_error` and `pause_prompt`. Run:
```
Grep pattern: "return 1" across platform scripts
Check each: is there a pause_prompt within 3 lines above?
```
Missing pauses cause the menu to redraw immediately, hiding the error.

**Context size guidance**
When users enter context window size manually, scripts should display the detected RAM and recommended maximum. Trace `run-model` and `start-referee` to verify this guidance is shown before the prompt, not after a failed launch.

## Pitfalls
- On Windows, `pause` behaves differently from `pause_prompt` in zsh/bash — it waits for any key but does not print a message. Batch scripts that use `pause` without a preceding `echo` leave users with a blank prompt and no explanation.
- `start-referee.*` scripts are non-interactive by design, but they should still write errors to stderr and exit with code 1 so calling processes can detect failure.