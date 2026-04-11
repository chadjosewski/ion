# Llama Manager

A cross-platform local LLM inference server manager supporting Windows (NVIDIA CUDA), Linux (AMD Vulkan), and macOS (Apple Silicon MLX). Each platform is optimized for unified memory architectures with 128GB+ capacity, enabling large models (70B–120B parameters) to run fully in GPU memory with 32K+ context windows.

## Tech Stack

| Component | Technology | Platform | Purpose |
|-----------|-----------|----------|---------|
| Runtime | Bash / Zsh / Batch | Linux / macOS / Windows | Cross-platform script execution |
| Inference Engine | MLX (mlx-lm) | macOS | Native Apple Silicon GPU via Metal, no compilation |
| Inference Engine | llama.cpp | Linux, Windows | GGUF quantization support, Vulkan (AMD) & CUDA (NVIDIA) |
| Fallback Engine | Ollama | macOS (optional) | Dockerized inference for GGUF models on Apple Silicon |
| Model Format | MLX (4-bit native) | macOS | Apple Silicon optimized, full precision without conversion loss |
| Model Format | GGUF (4-bit, 5-bit, 8-bit) | Linux, Windows | Quantized format compatible with llama.cpp |
| Package Manager | Homebrew | macOS | Dependency installation |
| Package Manager | dnf / pip | Linux | Dependency installation |
| Build System | CMake + Ninja | Linux, Windows | llama.cpp compilation |
| Build System | Visual Studio Build Tools | Windows | C++ compiler toolchain (MSVC 14.50+) |
| API Interface | OpenAI-compatible /v1/chat/completions | All platforms | Standardized inference endpoint |
| Configuration | Preset env files | All platforms | Saved model + server configurations |
| Logging | Plain text timestamped logs | All platforms | Execution history in `{platform}/logs/` |
| Client Integration | Traveller AI | All platforms | Client app for interacting with inference server |

## Project Structure

```
Llama-Manager/
├── mac/                          # Apple Silicon / MLX
│   ├── llama-manager.zsh         # Main TUI menu
│   ├── common.zsh                # Shared functions library
│   ├── setup.zsh                 # Environment setup, MLX install
│   ├── download-model.zsh        # Model download via huggingface_hub
│   ├── run-model.zsh             # Model selection and server launch
│   ├── start-referee.zsh         # Non-interactive server launcher
│   ├── README.md                 # Platform-specific docs
│   ├── logs/                     # Timestamped execution logs
│   ├── presets/                  # Saved model configurations (env format)
│   └── model-inventory.csv       # Discovered models metadata
│
├── Linux-AMD/                    # Fedora / AMD Vulkan
│   ├── llama-manager.sh          # Main TUI menu
│   ├── common.sh                 # Shared functions library
│   ├── setup.sh                  # Environment setup, llama.cpp build
│   ├── download-model.sh         # Model download via huggingface_hub
│   ├── run-model.sh              # Model selection and server launch
│   ├── start-referee.sh          # Non-interactive server launcher
│   ├── README.md                 # Platform-specific docs
│   ├── logs/                     # Timestamped execution logs
│   ├── presets/                  # Saved model configurations (env format)
│   ├── model-inventory.csv       # Discovered models metadata
│   └── llama.cpp/                # Cloned llama.cpp repo (created by setup)
│
├── Windows-Nvidia/               # Windows / NVIDIA CUDA
│   ├── llama-manager.bat         # Main TUI menu
│   ├── common.bat                # Standalone utilities (limited env propagation)
│   ├── setup.bat                 # Environment setup, llama.cpp build
│   ├── download-model.bat        # Model download via Python API
│   ├── run-model.bat             # Model selection and server launch
│   ├── start-referee.bat         # Non-interactive server launcher
│   ├── doctor.bat                # Dependency verification
│   ├── presets.bat               # Preset management
│   ├── inventory.bat             # Model discovery
│   ├── README-WINDOWS.md         # Platform-specific docs
│   ├── logs/                     # Timestamped execution logs
│   └── presets/                  # Saved model configurations (env format)
│
├── docs/
│   └── history.md                # Development timeline and known issues
│
├── desktop/                      # Reserved for future GUI application
│
└── README.md                     # Project overview (placeholder)
```

## Architecture Overview

### Multi-Platform Design
Each platform directory contains a complete, standalone implementation of Llama Manager:
- **Shared pattern:** Main menu script → Feature subscripts (setup, download, run, etc.) → Common library (sourced)
- **Platform-specific optimization:** Backend choice (MLX vs llama.cpp), driver setup (Metal, Vulkan, CUDA), build system (pip/cmake vs Visual Studio)
- **Unified interface:** Same menu structure, same preset format, same API endpoint across all platforms (Windows has 12 options, macOS/Linux have 13)

### Core Architecture
```
┌─────────────────────────────────────────────────────────┐
│  Platform TUI Menu (llama-manager.{sh/zsh/bat})          │
│  - Options 1-13 (macOS/Linux) or 1-12 (Windows)         │
│  - Setup, Download, Run, Presets, Logs, etc.            │
└─────────────────────────────────────────────────────────┘
            ↓
┌─────────────────────────────────────────────────────────┐
│  Feature Scripts                                         │
│  setup.sh/zsh/bat          → Install deps, build engine │
│  download-model.sh/zsh/bat → Fetch model from HF        │
│  run-model.sh/zsh/bat      → Select model, launch       │
│  start-referee.sh/zsh/bat  → Non-interactive launcher   │
│  doctor.sh/zsh/bat         → Verify dependencies        │
│  presets.sh/zsh/bat        → Save/load configurations   │
└─────────────────────────────────────────────────────────┘
            ↓
┌─────────────────────────────────────────────────────────┐
│  Common Library (common.{sh/zsh/bat})                   │
│  - Logging: log_info, log_warn, log_error               │
│  - UI: banner, pause_prompt, menu selection            │
│  - Hardware: chip detection, memory profiling           │
│  - File I/O: ensure_dir, preset load/save              │
│  - Execution: run inference engine with configured args │
└─────────────────────────────────────────────────────────┘
            ↓
┌─────────────────────────────────────────────────────────┐
│  Inference Engines                                       │
│  macOS:        mlx_lm.server (Python subprocess)         │
│  Linux/Windows: llama-server (compiled binary)          │
└─────────────────────────────────────────────────────────┘
            ↓
┌─────────────────────────────────────────────────────────┐
│  OpenAI-Compatible API (localhost:8080)                 │
│  GET  /v1/models                                        │
│  POST /v1/chat/completions                             │
└─────────────────────────────────────────────────────────┘
```

### Key Design Decisions

**Why separate implementations per platform?**
- Shell scripting syntax differs (bash vs zsh vs batch) — no cross-platform shell code reuse
- Hardware detection is fundamentally different (sysctl vs /proc vs wmic)
- Build systems are incompatible (pip vs cmake vs Visual Studio Build Tools)
- Driver setup varies (Metal metal-cpp vs Vulkan RADV vs CUDA SDK)

**Why MLX instead of llama.cpp on macOS?**
- MLX uses Metal GPU natively — significantly faster than llama.cpp on the same hardware
- No build step required — `pip install mlx-lm` instead of `cmake --build`
- Automatic GPU offloading via unified memory — no layer count tuning needed

**Why common.zsh/sh but limited common.bat?**
- Bash/Zsh `source` naturally propagates environment to the caller
- Batch `call file.bat :label` does NOT propagate env vars back — architectural limitation
- Solution: Windows scripts inline their logic instead of calling common.bat; common.bat only used for internal label-to-label calls

**Why env files for presets instead of JSON/TOML?**
- Shell scripts cannot parse JSON natively without external tools
- Env files are shell-compatible — can be sourced directly (`source presets/my-preset.env`)
- Format: `MODEL_PATH=/path/to/model.gguf`, `CONTEXT_SIZE=16384`, etc.

### Inference Flow

1. **User starts TUI** → `./llama-manager.{sh/zsh/bat}`
2. **User selects model** → run-model script queries local inventory or downloads new
3. **Common library detects hardware** → CPU count, RAM, GPU memory
4. **Runtime profile applied** → GPU layers calculated based on available unified memory
5. **Inference engine launched** → mlx_lm.server or llama-server subprocess
6. **Server ready** → listens on localhost:8080 with OpenAI-compatible API
7. **Client connects** → POST /v1/chat/completions → inference → response

## Development Guidelines

### Code Style

#### Bash/Zsh (.sh / .zsh files)
- **Shebang:** `#!/usr/bin/env bash` (Linux) or `#!/bin/zsh` (macOS)
- **File naming:** kebab-case (`setup.sh`, `download-model.sh`)
- **Function naming:** snake_case with descriptive verb prefix
  - `do_setup()`, `do_download()`, `run_inference()` (main menu actions)
  - `check_dependencies()`, `detect_chip()` (validation/detection)
  - `log_info()`, `ensure_dir()` (utility functions)
- **Variable naming:** 
  - Constants: `SCREAMING_SNAKE_CASE` (exported environment)
  - Local vars: `snake_case` (lowercase, descriptive)
  - Function locals: Declare with `local` keyword
- **Special names:**
  - Color functions: `c_green()`, `c_yellow()`, `c_red()`, `c_cyan()`, `c_bold()`, `c_reset()`
  - Logging: `log_info()`, `log_warn()`, `log_error()`
  - Menu prompts: Use `read -r "var?prompt: "` (zsh) or `read -p "prompt: " var` (bash)
- **Error handling:** Scripts use `|| true` to prevent menu exit on non-critical failures

#### Batch (.bat files)
- **File naming:** kebab-case with .bat extension (`setup.bat`, `start-referee.bat`)
- **Variable naming:** `%VAR_NAME%` follows SCREAMING_SNAKE_CASE convention
- **Label naming:** `:label_name_here` in lowercase with underscores
- **String prefixes:** Use `setlocal enabledelayedexpansion` when variables change mid-block
- **Comments:** `REM comment` or `:: comment` at start of line
- **Note:** Avoid `call :label` for variable propagation — inline logic instead

### Import/Sourcing Order (Bash/Zsh)

```bash
#!/bin/bash
# 1. Guard against direct execution
if [[ "${BASH_SOURCE[0]}" == "${0}" ]]; then
    exit 1
fi

# 2. Set script directory and source common library
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "$SCRIPT_DIR/common.sh"

# 3. Call functions from common.sh
ensure_dir "$LOG_DIR"
log_info "Starting setup"
```

### Function Structure

Prefer early returns and clear error handling:
```bash
my_function() {
    local arg="$1"
    
    # Input validation
    if [[ -z "$arg" ]]; then
        log_error "my_function: missing argument"
        return 1
    fi
    
    # Main logic
    if some_check; then
        log_info "Success"
        return 0
    fi
    
    log_error "Failed"
    return 1
}
```

### Configuration and State Files

- **Presets:** `{platform}/presets/{name}.env` — sourced directly by scripts
  ```bash
  export MODEL_PATH="$HOME/models/model.gguf"
  export CONTEXT_SIZE="16384"
  export GPU_LAYERS="999"
  ```
- **Flags:** `.{name}-installed`, `.{name}-applied` — presence indicates completion (for idempotent setup)
- **Inventory:** `model-inventory.csv` — comma-separated, headers: `name,path,size_gb,quantization,type`
- **Logs:** `logs/{function}_YYYYmmdd_HHMMSS.log` — appended to, timestamped

### Error Handling

- **Bash:** Use `set -euo pipefail` or `set -e` with explicit `|| true` for non-fatal failures
- **Exit codes:** 0 = success, 1 = general error, use `return 1` in functions, `exit 1` in main
- **Logging:** Always `log_error` before returning failure
- **User feedback:** Pause with `pause_prompt` before exiting on error so user sees message
- **Script chaining:** Use `|| true` when calling scripts from menu to prevent menu exit

### Naming Conventions Summary

| What | Convention | Example | Location |
|------|-----------|---------|----------|
| Shell scripts | kebab-case | `setup.sh`, `run-model.zsh` | File names |
| Functions | snake_case + prefix | `do_setup()`, `check_deps()`, `log_info()` | Code |
| Constants | SCREAMING_SNAKE | `MODEL_DIR`, `SERVER_PORT`, `BUILD_DIR` | Exported vars |
| Local variables | snake_case | `model_path`, `gpu_layers`, `is_running` | Code |
| Boolean variables | is/has/should prefix | `is_valid`, `has_deps`, `should_skip` | Code |
| Data files | snake_case.ext | `model-inventory.csv`, `last-selection.env` | File names |
| Directories | kebab-case or lowercase | `Linux-AMD/`, `presets/`, `logs/` | Directory names |

## Available Commands

### macOS / Apple Silicon (Zsh)

| Menu Option | Command | Description |
|-------------|---------|-------------|
| 1 | `./setup.zsh` | Install Homebrew, MLX, create venv |
| 2 | `./download-model.zsh` | Interactive model selection + download |
| 3 | `./run-model.zsh` | Select downloaded model + launch server |
| 4 | (Menu option) | Run default preset if configured |
| 5 | (Menu option) | Manage saved presets |
| 6 | (Menu option) | View or refresh model inventory |
| 7 | (Menu option) | Doctor: verify dependencies and hardware |
| 8 | (Menu option) | Clean / Reset (remove builds, presets, etc.) |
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
./start-referee.zsh                # Use default preset or auto-detect
./start-referee.zsh --nano         # Use Nano model (smaller/faster)
./start-referee.zsh -m /path/to/model-dir    # Override model path
./start-referee.zsh -c 32768       # Context window size
./start-referee.zsh -p 8080        # Server port (default: 8080)
./start-referee.zsh --host 127.0.0.1          # Bind address
./start-referee.zsh --ollama       # Force Ollama backend (if available)
./start-referee.zsh --benchmark    # Run benchmark and exit
./start-referee.zsh -h             # Show help
```

### Linux / AMD Vulkan (Bash)

| Menu Option | Command | Description |
|-------------|---------|-------------|
| 1 | `./setup.sh` | Install deps, compile llama.cpp with Vulkan |
| 2 | `./download-model.sh` | Interactive model selection + download |
| 3 | `./run-model.sh` | Select downloaded model + launch server |
| 4 | (Menu option) | Run default preset if configured |
| 5 | (Menu option) | Manage saved presets |
| 6 | (Menu option) | View or refresh model inventory |
| 7 | (Menu option) | Doctor: verify dependencies and hardware |
| 8 | (Menu option) | Clean / Reset (remove builds, presets, etc.) |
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
./start-referee.sh                           # Use default preset or auto-detect
./start-referee.sh --nano                   # Use Nano model (smaller/faster)
./start-referee.sh -m /path/to/model.gguf   # Override model file
./start-referee.sh -c 16384                 # Context window size
./start-referee.sh -ngl 999                 # GPU layers (999 = all)
./start-referee.sh -t 16                    # CPU threads (default: nproc)
./start-referee.sh -p 8080                  # Server port (default: 8080)
./start-referee.sh --host 127.0.0.1         # Bind address
./start-referee.sh -h                       # Show help
```

### Windows / NVIDIA CUDA (Batch)

| Menu Option | Command | Description |
|-------------|---------|-------------|
| 1 | `setup.bat` | Find VS Build Tools, compile llama.cpp |
| 2 | `download-model.bat` | Interactive model selection + download |
| 3 | `run-model.bat` | Select downloaded model + launch server |
| 4 | (Menu option) | Run default preset if configured |
| 5 | (Menu option) | Manage saved presets |
| 6 | (Menu option) | View or refresh model inventory |
| 7 | (Menu option) | Doctor: verify dependencies and hardware |
| 8 | (Menu option) | Clean / Reset (remove builds, presets, etc.) |
| 9 | (Menu option) | View execution logs |
| 10 | `start-referee.bat` | Quick launch without menu (non-interactive) |
| 11 | (Menu option) | Launch Traveller AI client |
| 12 | (Menu option) | Exit menu |

**Direct usage:**
```batch
llama-manager.bat                   REM Interactive TUI menu
start-referee.bat [OPTIONS]         REM Non-interactive server launch
```

**start-referee.bat flags:**
```batch
start-referee.bat                    REM Use default preset or auto-detect
start-referee.bat --nano             REM Use Nano model (smaller/faster)
start-referee.bat -m C:\path\to\model.gguf  REM Override model file
start-referee.bat -c 16384           REM Context window
start-referee.bat -ngl 999           REM GPU layers (999 = all)
start-referee.bat -t 8               REM CPU threads (default: %NUMBER_OF_PROCESSORS%)
start-referee.bat --host 127.0.0.1   REM Bind address
start-referee.bat --port 8080        REM Server port (default: 8080)
start-referee.bat --no-browser       REM Don't open browser on launch
start-referee.bat -h                 REM Show help
```

## Environment Variables

### Runtime (User-configurable)

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `MODEL_DIR` | No | `~/models` (macOS) or `./models` (Linux/Windows) | Where to store downloaded models |
| `PRESET_DIR` | No | `./presets` | Where to save model configurations |
| `LOG_DIR` | No | `./logs` | Where to write execution logs |
| `SERVER_HOST` | No | `127.0.0.1` | Bind address for inference server |
| `SERVER_PORT` | No | `8080` | Listen port for inference server |
| `OPEN_BROWSER` | No | `1` | Auto-open browser on server start |
| `ENABLE_LOGGING` | No | `1` | Write log files (set to 0 to disable) |

### Platform-Specific

**macOS only:**
| Variable | Default | Description |
|----------|---------|-------------|
| `VENV_DIR` | `~/traveller-referee-env` | Python virtual environment location |

**Linux only:**
| Variable | Default | Description |
|----------|---------|-------------|
| `AMD_VULKAN_ICD` | `RADV` | Force AMD Vulkan driver (required) |

**Windows only:**
| Variable | Default | Description |
|----------|---------|-------------|
| `LLAMA_SRC` | `C:\llama.cpp` | llama.cpp repository location |
| `LLAMA_BUILD` | `C:\llama.cpp\build` | llama.cpp build output directory |

### Example Usage

```bash
# macOS: Use custom model directory
export MODEL_DIR="/Volumes/ExternalDrive/models"
./llama-manager.zsh

# Linux: Increase context window for a single run
export LOG_DIR="/tmp/llama-logs"
./start-referee.sh -c 32768

# Windows: Run non-interactively on port 8081
set SERVER_PORT=8081
start-referee.bat
```

## Testing Strategy

This is primarily a shell script project, so testing is manual and script-focused:

**Syntax validation:**
- Bash scripts: `bash -n script.sh` (syntax check)
- Zsh scripts: `zsh -n script.zsh`
- Batch scripts: Validated by execution (no pre-check tool available)

**Integration testing:**
- Full setup flow: `./llama-manager.sh` → option 7 (doctor) → option 1 (setup) → option 2 (download) → option 3 (run)
- Server startup: Verify API responds to `GET /v1/models`
- Model inference: Send test prompt to `POST /v1/chat/completions`

**Hardware-specific testing:**
- GPU detection: Run option 7 (doctor) to verify GPU is detected
- Memory profiling: Doctor should report available unified memory correctly
- Driver detection: Verify correct backend is used (Metal, Vulkan, CUDA)

## Deployment Notes

### macOS Deployment
- Run setup once: `./setup.zsh` creates `~/traveller-referee-env`
- Recommend installing shell aliases for daily use (menu option 8)
- Optional LaunchAgent for auto-start at login (menu option 10)
- Logs stored in `mac/logs/`, accessible via menu option 9
- npm required for Traveller AI integration (install via `brew install node`)

### Linux Deployment
- Run setup once: `./setup.sh` compiles llama.cpp (takes 10–20 minutes)
- Kernel parameters applied by setup (reboot required)
- Optional systemd user service for auto-start (menu option 10)
- Logs stored in `Linux-AMD/logs/`
- npm required for Traveller AI integration (install via `sudo dnf install nodejs npm`)

### Windows Deployment
- Run setup once: `setup.bat` finds VS Build Tools and compiles
- Requires VS Build Tools 2022 (14.40+) or Visual Studio Community with C++ workload
- Presets stored relative to script location (no expansion of %USERPROFILE%)
- Logs stored in `Windows-Nvidia\logs\`
- npm required for Traveller AI integration (install from nodejs.org)

## Integration with Traveller AI

Llama Manager exposes an OpenAI-compatible inference API that Traveller AI can connect to:
- **Default endpoint:** `http://localhost:8080/v1/chat/completions`
- **Menu integration:** Menu option 12 launches Traveller AI dev server (requires `npm install`)
- **Port binding:** Use `--port` flag or `SERVER_PORT` env var to change default port (8080)

The `do_launch_traveller` function:
1. Checks for Traveller AI directory (looks in common locations)
2. Detects npm location (can be in `/opt/homebrew/bin`, `/usr/local/bin`, or in PATH)
3. Auto-installs npm dependencies if `node_modules` doesn't exist
4. Starts dev server on `http://localhost:5173`

## Key Files to Understand

| File | Lines | Purpose |
|------|-------|---------|
| `mac/common.zsh` | 1531+ | Logging, color output, chip detection, hardware profiling |
| `Linux-AMD/common.sh` | 1530+ | Logging, Vulkan detection, kernel parameter setup |
| `Windows-Nvidia/common.bat` | 600+ | Utilities for batch scripts (limited scope due to env var propagation issues) |
| `{platform}/llama-manager.*` | 200–300 | Main TUI loop and menu dispatch |
| `{platform}/setup.*` | 300–600 | Dependency install and compilation orchestration |
| `{platform}/run-model.*` | 200–400 | Model inventory, selection, and server launch |
| `{platform}/start-referee.*` | 150–300 | Non-interactive server launcher with argument parsing |

## Troubleshooting

### General
- **Commands fail silently:** Check logs with menu option 9, or manually: `tail -f {platform}/logs/*.log`
- **Port already in use:** Kill existing server (`pkill mlx_lm.server` on macOS, or use `--port 8081`)
- **Stale cache:** Run menu option 8 (clean/reset) to remove build/preset files
- **npm not found for Traveller AI:** Install Node.js (macOS: `brew install node`, Linux: `sudo dnf install nodejs npm`, Windows: nodejs.org)

### macOS
- **mlx_lm.server not found:** Run setup (option 1) to create venv and install MLX
- **Slow inference (CPU warning):** Ensure macOS 15+ for full Metal GPU support
- **Path issues with npm:** Script automatically checks `/opt/homebrew/bin/npm` and `/usr/local/bin/npm`

### Linux
- **Vulkan not detected:** Run doctor (option 7); install missing packages via `sudo dnf install vulkan-tools`
- **Build fails with NTFS error:** Already handled by setup with `BUILD_SHARED_LIBS=OFF`
- **AMD Vulkan ICD not set:** Ensure `AMD_VULKAN_ICD=RADV` is exported

### Windows
- **VS Build Tools not found:** Install from Microsoft, ensure C++ workload is selected
- **cl.exe missing:** Run `setup.bat` to re-detect and configure VS Build Tools path
- **GPU not detected:** Verify NVIDIA drivers are installed and CUDA Toolkit is available
- **npm path issues:** Add Node.js to PATH or ensure npm is in `C:\Program Files\nodejs\`

## Additional Resources

- **Platform docs:** See `{platform}/README.md` for hardware-specific configuration
- **Development history:** See `docs/history.md` for known issues and architectural decisions
- **Traveller AI integration:** Server exposes OpenAI-compatible API — see Traveller AI repo for client usage
- **Model sources:** Models downloaded from Hugging Face Hub (require authentication for private models)


## Skill Usage Guide

When working on tasks involving these technologies, invoke the corresponding skill:

| Skill | Invoke When |
|-------|-------------|
| bash | Manages bash shell scripts for Linux platform |
| zsh | Manages zsh shell scripts for macOS platform |
| mlx | Integrates MLX inference engine for Apple Silicon |
| python | Handles Python runtime and model management setup |
| batch | Manages Windows batch scripts for platform automation |
| node | Integrates Node.js runtime for Traveller AI client |
| cmake | Configures CMake build system for llama.cpp compilation |
| ollama | Manages Ollama as optional fallback inference engine |
| designing-onboarding-paths | Designs onboarding paths, checklists, and first-run UI |
| orchestrating-feature-adoption | Plans feature discovery, nudges, and adoption flows |
| llama-cpp | Integrates llama.cpp inference for AMD and NVIDIA |
| structuring-offer-ladders | Frames plan tiers, value ladders, and upgrade logic |
| mapping-user-journeys | Maps in-app journeys and identifies friction points in code |
| designing-inapp-guidance | Builds tooltips, tours, and contextual guidance |
| tuning-landing-journeys | Improves landing page flow, hierarchy, and conversion paths |
| instrumenting-product-metrics | Defines product events, funnels, and activation metrics |
| inspecting-search-coverage | Audits technical and on-page search coverage |
| adding-structured-signals | Adds structured data for rich results |
| crafting-page-messaging | Writes conversion-focused messaging for pages and key CTAs |
| mapping-conversion-events | Defines funnel events, tracking, and success signals |
