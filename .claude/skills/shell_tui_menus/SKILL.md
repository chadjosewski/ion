---
name: shell_tui_menus
description: Menu option reference and start-referee CLI flags for the legacy shell TUIs (mac, Linux-AMD, Windows-Nvidia)
allowed-tools: Read, Edit, Write, Glob, Grep, Bash
---

# Shell TUI Menu Reference Skill

Load this skill when the user asks about menu options, start-referee flags, or wants to run the shell TUIs directly. For Herd (the Tauri desktop app), menu options have been replaced by sidebar navigation — this reference does not apply.

## macOS / Apple Silicon (Zsh)

| Menu Option | Command | Description |
|-------------|---------|-------------|
| 1 | `./setup.zsh` | Install Homebrew, MLX, create venv |
| 2 | `./download-model.zsh` | Interactive model selection + download |
| 3 | `./run-model.zsh` | Select downloaded model + launch server |
| 4 | (Menu option) | Run default preset if configured |
| 5 | (Menu option) | Manage saved presets |
| 6 | (Menu option) | View or refresh model inventory |
| 7 | (Menu option) | Doctor: verify dependencies and hardware |
| 8 | (Menu option) | Clean / Reset (venv, runtime state, logs, models; presets are kept) |
| 9 | (Menu option) | View execution logs |
| 10 | (Menu option) | Configure LaunchAgent (auto-start at login) |
| 11 | `./start-referee.zsh` | Quick launch without menu (non-interactive) |
| 12 | (Menu option) | Launch Traveller AI client |
| 13 | (Menu option) | Exit menu |

**Direct usage:**
```bash
./llama-manager.zsh                  # Interactive TUI menu
./start-referee.zsh [OPTIONS]        # Non-interactive server launch
```

**start-referee.zsh flags:**
```bash
./start-referee.zsh                # Use last selection, default preset or auto-detect
./start-referee.zsh --nano         # Use Nano model (smaller/faster)
./start-referee.zsh -m /path/to/model-dir    # Override model path
./start-referee.zsh -c 32768       # Context window size
./start-referee.zsh -p 8080        # Server port (default: 8080)
./start-referee.zsh --host 127.0.0.1          # Bind address
./start-referee.zsh --ollama       # Force Ollama backend (must be installed; serves on 11434)
./start-referee.zsh --benchmark    # Run benchmark and exit
./start-referee.zsh -h             # Show help
```

## Linux / AMD Vulkan (Bash)

| Menu Option | Command | Description |
|-------------|---------|-------------|
| 1 | `./setup.sh` | Install deps, compile llama.cpp with Vulkan |
| 2 | `./download-model.sh` | Interactive model selection + download |
| 3 | `./run-model.sh` | Select downloaded model + launch server |
| 4 | (Menu option) | Run default preset if configured |
| 5 | (Menu option) | Manage saved presets |
| 6 | (Menu option) | View or refresh model inventory |
| 7 | (Menu option) | Doctor: verify dependencies and hardware |
| 8 | (Menu option) | Clean / Reset (build, runtime state, logs, GGUF models; presets are kept) |
| 9 | (Menu option) | View execution logs |
| 10 | (Menu option) | Configure systemd user service (auto-start) |
| 11 | `./start-referee.sh` | Quick launch without menu (non-interactive) |
| 12 | (Menu option) | Launch Traveller AI client |
| 13 | (Menu option) | Exit menu |

**Direct usage:**
```bash
./llama-manager.sh                  # Interactive TUI menu
./start-referee.sh [OPTIONS]        # Non-interactive server launch
```

**start-referee.sh flags:**
```bash
./start-referee.sh                           # Use last selection, default preset or auto-detect
./start-referee.sh --nano                   # Use Nano model (smaller/faster)
./start-referee.sh -m /path/to/model.gguf   # Override model file
./start-referee.sh -c 16384                 # Context window size
./start-referee.sh -ngl 999                 # GPU layers (999 = all)
./start-referee.sh -t 16                    # CPU threads (default: nproc)
./start-referee.sh -p 8080                  # Server port (default: 8080)
./start-referee.sh --host 127.0.0.1         # Bind address
./start-referee.sh --benchmark              # Run llama-bench and exit
./start-referee.sh --stop                   # Stop the servers Llama Manager started (never Herd's), then exit
./start-referee.sh -h                       # Show help
```

## Windows / NVIDIA CUDA (Batch)

| Menu Option | Command | Description |
|-------------|---------|-------------|
| 1 | `setup.bat` | Find VS Build Tools, compile llama.cpp |
| 2 | `download-model.bat` | Interactive model selection + download |
| 3 | `run-model.bat` | Select downloaded model + launch server |
| 4 | (Menu option) | Run default preset if configured |
| 5 | (Menu option) | Manage saved presets |
| 6 | (Menu option) | View or refresh model inventory |
| 7 | (Menu option) | Doctor: verify dependencies and hardware |
| 8 | (Menu option) | Clean / Reset (build, runtime state, logs, GGUF models; presets are kept) |
| 9 | (Menu option) | View execution logs |
| 10 | `start-referee.bat` | Quick launch without menu (non-interactive) |
| 11 | (Menu option) | Launch Traveller AI client |
| 12 | (Menu option) | Exit menu |

On the current scripts, options 4–8 only run `call common.bat :label` lines, which never reach the label (`common.bat` opens with `goto :eof`), so their actions never run; option 9 opens `logs\`, which no Windows script writes, and options 3 and 10 cannot start a server (`run-model.bat`'s `:launch_server_with_fallbacks` and `start-referee.bat`'s `:find_binaries` calls never run).

**Direct usage:**
```batch
llama-manager.bat                   REM Interactive TUI menu
start-referee.bat [OPTIONS]         REM Non-interactive server launch
```

**start-referee.bat flags:**
```batch
start-referee.bat                    REM Use last selection, default preset or auto-detect
start-referee.bat -m C:\path\to\model.gguf  REM Override model file
start-referee.bat -c 16384           REM Context window
start-referee.bat -ngl 999           REM GPU layers (999 = all)
start-referee.bat -t 8               REM CPU threads (default: %NUMBER_OF_PROCESSORS%)
start-referee.bat --host 127.0.0.1   REM Bind address
start-referee.bat --port 8080        REM Server port (default: 8080)
start-referee.bat --no-browser       REM Don't open browser on launch
start-referee.bat -h                 REM Show help
```

## Menu count differences

macOS and Linux have 13 options; Windows has 12 (no equivalent of LaunchAgent/systemd for Windows — scheduled task integration not implemented). Menu option numbering is otherwise parallel.
