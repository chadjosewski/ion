# Content Copy

## When to use
When writing or revising the in-terminal text that users read during setup, download, model selection, and server launch — banners, prompts, log messages, and error strings.

## Patterns

**Mirror the user's mental model at each stage**
At setup, users are thinking about hardware prerequisites — mention GPU/driver detection in the banner, not just "installing dependencies." At server start, they want confirmation the API is reachable — print the curl command to verify, not just "server started."

**Error messages must name the fix, not just the problem**
`log_error "No Vulkan GPU found"` leaves users stuck. Append the remediation: `log_error "No Vulkan GPU found — run: sudo dnf install mesa-vulkan-drivers vulkan-tools, then check vulkaninfo --summary"`. This pattern is consistent with the doctor output style already in `common.sh`.

**Prompt text sets expected input format**
Prompts like `read -p "Model path: " model_path` give no hint whether to enter a full path, a filename, or a number. Use `read -p "Model path (e.g. ~/models/gemma-3.gguf): "` to reduce invalid input drop-off.

## Pitfalls
- Avoid wrapping error text in color codes before it is written to the log file — ANSI codes in log entries make `grep` painful.
- Keep `pause_prompt` messages under 2 lines; multiline pauses after an error get skipped when users hit Enter reflexively.