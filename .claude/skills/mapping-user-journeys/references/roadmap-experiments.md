# Roadmap & Experiments

## When to use
When evaluating where new features or experiments would fit into existing journeys — and where current friction points represent the highest-value improvement targets.

## Patterns

**Port collision detection gap**
No platform currently checks whether port 8080 is already in use before launching the inference server. An experiment here: add a `lsof -i :$SERVER_PORT` check in `common.{sh,zsh}` before `run_inference()` and surface a prompt to kill the existing process or use an alternate port.

**Menu option parity (Windows)**
Windows has 12 options vs 13 on macOS/Linux. The missing option is LaunchAgent/systemd auto-start (option 10 on other platforms). A Windows Task Scheduler equivalent would close this gap. Trace which common.bat functions would need to be added.

**Model inventory auto-refresh**
Option 6 (view/refresh inventory) is manual. An experiment: auto-refresh the inventory CSV when option 3 (run model) is selected and the CSV is older than 24 hours. Trace the inventory update function in `run-model.*` to find the insertion point.

## Pitfalls
- Windows batch scripts cannot propagate environment variables from called scripts back to the caller. Any experiment involving dynamic configuration (e.g., auto-detected port) must inline the detection logic rather than calling a helper batch file.
- macOS LaunchAgent auto-start (option 10) and manual run (option 3/11) can create two simultaneous server processes on the same port. Any roadmap work on auto-start must address this conflict.