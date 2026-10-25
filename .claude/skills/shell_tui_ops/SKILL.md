---
name: shell_tui_ops
description: Environment variables and per-platform deployment notes for the legacy shell TUIs
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Shell TUI Ops Skill

Load when configuring the legacy shell TUIs, troubleshooting install/deployment, or answering env-var questions. For Herd (`desktop/`), settings live in `com.herd.app/settings.json` under the user config dir instead (`~/Library/Application Support` on macOS, `~/.config` on Linux) — see the Herd runtime file locations in the main CLAUDE.md.

## Runtime Environment Variables (User-configurable)

The macOS and Linux scripts read these from the environment; the Windows scripts set their own values at the top of each `.bat`, so an environment value there is overwritten.

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `MODEL_DIR` | No | `~/models` (macOS) or `models/` next to the scripts (Linux/Windows) | Where to store downloaded models |
| `PRESET_DIR` | No | `presets/` next to the scripts (macOS: in the working directory) | Where to save model configurations |
| `LOG_DIR` | No | `logs/` next to the scripts (macOS: in the working directory) | Where to write execution logs |
| `SERVER_HOST` | No | `127.0.0.1` | Bind address for inference server (`start-referee` takes `--host` instead) |
| `SERVER_PORT` | No | `8080` | Listen port for inference server (`start-referee` takes `--port` instead) |
| `OPEN_BROWSER` | No | `1` | Auto-open browser on server start (Linux only; `start-referee.sh` turns it off, macOS never reads it) |
| `ENABLE_LOGGING` | No | `1` | Write log files (set to 0 to disable) |

## Platform-Specific Variables

**macOS only:**
| Variable | Default | Description |
|----------|---------|-------------|
| `VENV_DIR` | `~/traveller-referee-env` | Python virtual environment location |

**Linux only:**
| Variable | Default | Description |
|----------|---------|-------------|
| `AMD_VULKAN_ICD` | `RADV` | Picks RADV over AMDVLK when AMDVLK is installed; no effect on RADV-only systems and never decides GPU vs CPU |

**Windows only:**
| Variable | Default | Description |
|----------|---------|-------------|
| `LLAMA_SRC` | `C:\llama.cpp` | llama.cpp repository location (set at the top of each script that uses it; edit it there) |
| `BUILD_DIR` | `C:\llama.cpp\build` | llama.cpp build output directory (`%LLAMA_SRC%\build`) |

## Example Usage

```bash
# macOS: Use custom model directory
export MODEL_DIR="/Volumes/ExternalDrive/models"
./llama-manager.zsh

# Linux: Increase context window for a single run
export LOG_DIR="/tmp/llama-logs"
./start-referee.sh -c 32768

# Windows: Run non-interactively on port 8081
start-referee.bat --port 8081
```

## Deployment Notes

### macOS
- Run setup once: `./setup.zsh` creates `~/traveller-referee-env`
- Setup (menu option 1) ends by offering shell aliases for daily use (`referee`, `referee-nano`, `referee-stop`, ...)
- Optional LaunchAgent for auto-start at login (menu option 10)
- Logs stored in `logs/` under the working directory (`mac/logs/` when started from `mac/`; the scripts never `cd`), accessible via menu option 9
- npm required for Traveller AI integration (install via `brew install node`)

### Linux
- Run setup once: `./setup.sh` compiles llama.cpp (takes 10–20 minutes)
- Setup offers one kernel parameter, `ttm.pages_limit`, when the limit in effect is still the default (reboot required)
- Optional systemd user service for auto-start (menu option 10)
- Logs stored in `Linux-AMD/logs/`
- npm required for Traveller AI integration (install via `sudo dnf install nodejs npm`)

### Windows
- Run setup once: `setup.bat` finds VS Build Tools and compiles
- Requires VS Build Tools 2022 (14.40+) or Visual Studio Community with C++ workload
- Presets stored relative to script location (no expansion of %USERPROFILE%)
- No log files are written (`call common.bat :start_log` never reaches the label), so menu option 9 has nothing to show
- npm required for Traveller AI integration (install from nodejs.org)
