# Legacy shell TUIs

The shell TUIs in `mac/`, `Linux-AMD/` and `Windows-Nvidia/` are the original
Llama Manager. They are historical reference and get no new work. Herd desktop
(`desktop/`) is the current implementation. macOS and Linux retain their own
shell workflows. The Windows batch implementation has known dispatch failures
and is not the Windows desktop implementation. Carry nothing over from
`Windows-Nvidia/*.bat`: `call common.bat :label` never reaches the label.

Each platform README covers hardware-specific configuration:
[macOS](../mac/README.md), [Linux](../Linux-AMD/README.md) and
[Windows](../Windows-Nvidia/README-WINDOWS.md). See [history](history.md) for the
development timeline, known issues and architectural decisions.

## Tech stack

| Component | Technology | Platform | Purpose |
|-----------|-----------|----------|---------|
| Runtime | Bash / Zsh / Batch | Linux / macOS / Windows | Cross-platform script execution |
| Inference Engine | MLX (mlx-lm) | macOS | Native Apple Silicon GPU via Metal, no compilation |
| Inference Engine | llama.cpp | Linux, Windows | GGUF quantization support, Vulkan (AMD) & CUDA (NVIDIA) |
| Fallback Engine | Ollama | macOS (optional) | Native `ollama serve` (Homebrew) for GGUF models on Apple Silicon |
| Model Format | MLX (4-bit native) | macOS | Apple Silicon optimized, full precision without conversion loss |
| Model Format | GGUF (4-bit, 5-bit, 8-bit) | Linux, Windows | Quantized format compatible with llama.cpp |
| Package Manager | Homebrew | macOS | Dependency installation |
| Package Manager | dnf / pip | Linux | Dependency installation |
| Build System | CMake + Ninja | Linux, Windows | llama.cpp compilation |
| Build System | Visual Studio Build Tools | Windows | C++ compiler toolchain (MSVC 14.50+) |
| API Interface | OpenAI-compatible /v1/chat/completions | All platforms | Standardized inference endpoint |
| Configuration | Preset env files | All platforms | Saved model + server configurations |
| Logging | Plain text timestamped logs | macOS, Linux | Execution history in `logs/` (`Linux-AMD/logs/`; macOS: under the working directory). Windows writes none: `call common.bat :start_log` never reaches the label |
| Client Integration | Traveller AI | Legacy scripts only | Historical client launch integration; removed from Herd desktop |

The legacy macOS scripts share `~/models/`, the `~/traveller-referee-env/`
Python venv and the Hugging Face token file with Herd's macOS defaults.

## Project structure

```
aia-herd/
├── mac/                          # Apple Silicon / MLX
│   ├── llama-manager.zsh         # Main TUI menu
│   ├── common.zsh                # Shared functions library
│   ├── setup.zsh                 # Environment setup, MLX install
│   ├── download-model.zsh        # Model download via huggingface_hub
│   ├── run-model.zsh             # Model selection and server launch
│   ├── start-referee.zsh         # Non-interactive server launcher
│   ├── README.md                 # Platform-specific docs
│   ├── logs/                     # Timestamped execution logs (logs/, presets/ and the CSV are cwd-relative: run from mac/)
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
└── Windows-Nvidia/               # Windows / NVIDIA CUDA
    ├── llama-manager.bat         # Main TUI menu
    ├── common.bat                # Shared labels, incl. doctor/presets/inventory (`call common.bat :label` never reaches them)
    ├── setup.bat                 # Environment setup, llama.cpp build
    ├── download-model.bat        # Model download via the huggingface_hub CLI
    ├── run-model.bat             # Model selection and server launch
    ├── start-referee.bat         # Non-interactive server launcher
    ├── README-WINDOWS.md         # Platform-specific docs
    ├── logs/                     # Opened by menu option 9; no script writes logs (`:start_log` is never reached)
    └── presets/                  # Saved model configurations (env format)
```

## Architecture

### Multi-platform design

Each platform directory contains a complete, standalone implementation of Llama Manager:
- **Shared pattern:** Main menu script → Feature subscripts (setup, download, run, etc.) → Common library (sourced)
- **Platform-specific optimization:** Backend choice (MLX vs llama.cpp), driver setup (Metal, Vulkan, CUDA), build system (pip/cmake vs Visual Studio)
- **Unified interface:** Same menu structure, same preset format, same API endpoint across all platforms (Windows has 12 options, macOS/Linux have 13)

### Core architecture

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
└─────────────────────────────────────────────────────────┘
            ↓
┌─────────────────────────────────────────────────────────┐
│  Common Library (common.{sh/zsh/bat})                   │
│  - Logging: log_info, log_warn, log_error               │
│  - UI: banner, pause_prompt, menu selection            │
│  - Hardware: chip detection, memory profiling           │
│  - File I/O: ensure_dir, preset load/save              │
│  - Menus: doctor, preset manager, inventory manager     │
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

### Key design decisions

**Why separate implementations per platform?**
- Shell scripting syntax differs (bash vs zsh vs batch) — no cross-platform shell code reuse
- Hardware detection is fundamentally different (sysctl vs /proc + sysfs vs nvidia-smi + PowerShell CIM)
- Build systems are incompatible (pip vs cmake vs Visual Studio Build Tools)
- Driver setup varies (Metal metal-cpp vs Vulkan RADV vs CUDA SDK)

**Why MLX instead of llama.cpp on macOS?**
- MLX uses Metal GPU natively — significantly faster than llama.cpp on the same hardware
- No build step required — `pip install mlx-lm` instead of `cmake --build`
- Automatic GPU offloading via unified memory — no layer count tuning needed

**Why common.zsh/sh but limited common.bat?**
- Bash/Zsh `source` naturally propagates environment to the caller
- Batch has no `source`, and `call file.bat :label` does NOT jump to the label: it runs the file from line 1 with `:label` as `%1`. `common.bat` opens with `goto :eof`, so `call common.bat :label` returns without running anything (variables a called batch file does set persist in the caller)
- Solution: Windows scripts inline their logic instead of calling common.bat; the `call common.bat :label` lines the current scripts still use (logging, detection, presets, launch) do nothing

**Why env files for presets instead of JSON/TOML?**
- Shell scripts cannot parse JSON natively without external tools
- Env files need no parser — `load_env_file` (bash/zsh) and a `for /f "tokens=1,* delims=="` loop (batch) read one `KEY=value` per line, split at the first `=`; they are never `source`d (a saved value such as `GPU_NAME=Radeon 8060S Graphics (RADV GFX1151)` is not valid shell)
- Format: `MODEL_FILE=/path/to/model.gguf`, `TRY1_CTX=16384`, etc.

### Inference flow

1. **User starts TUI** → `./llama-manager.{sh/zsh/bat}`
2. **User selects model** → run-model script lists the models under `MODEL_DIR` (new ones come from download-model)
3. **Common library detects hardware** → CPU count, RAM, GPU memory
4. **Runtime profile applied** → GPU layers calculated based on available unified memory
5. **Inference engine launched** → mlx_lm.server or llama-server subprocess
6. **Server ready** → listens on localhost:8080 with OpenAI-compatible API
7. **Client connects** → POST /v1/chat/completions → inference → response

## Menus, environment variables and deployment

The macOS and Linux READMEs cover the legacy menus, `start-referee` flags and
environment variables. The fuller tables, including the Windows menu, were in
the `shell_tui_*` skills removed on 2026-11-18; recover them from git history
(`git show 1294b21:.claude/skills/shell_tui_menus/SKILL.md`). Herd development
does not need them.

## Testing

These manual and script-focused checks apply to the legacy shell TUIs.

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

## Key files

| File | Lines | Purpose |
|------|-------|---------|
| `mac/common.zsh` | 1531+ | Logging, color output, chip detection, hardware profiling |
| `Linux-AMD/common.sh` | 1530+ | Logging, Vulkan detection, kernel parameter setup |
| `Windows-Nvidia/common.bat` | 600+ | Labels for the batch scripts (unreachable from them: `call common.bat :label` stops at its `goto :eof`) |
| `{platform}/llama-manager.*` | 200–300 | Main TUI loop and menu dispatch |
| `{platform}/setup.*` | 120–220 | Dependency install and compilation orchestration |
| `{platform}/run-model.*` | 130–190 | Model inventory, selection, and server launch |
| `{platform}/start-referee.*` | 210–330 | Non-interactive server launcher with argument parsing |

## Troubleshooting

### All platforms
- **Commands fail silently:** Check logs with menu option 9, or manually: `tail -f {platform}/logs/*.log` (macOS: `logs/` of the directory you ran from; Windows writes no logs)
- **Port already in use:** Kill existing server (`pkill -f mlx_lm.server` on macOS, or use `--port 8081`)
- **Stale cache:** Run menu option 8 (clean/reset) to remove build artifacts (macOS: the venv) or runtime state files; presets are kept. On Windows its `call common.bat :reset_*` / `:delete_*` lines remove nothing
- **npm not found for Traveller AI:** Install Node.js (macOS: `brew install node`, Linux: `sudo dnf install nodejs npm`, Windows: nodejs.org)

### macOS
- **mlx_lm.server not found:** Run setup (option 1) to create venv and install MLX
- **Slow inference (CPU warning):** Ensure macOS 15+ for full Metal GPU support
- **Path issues with npm:** Script automatically checks `/opt/homebrew/bin/npm` and `/usr/local/bin/npm`

### Linux
- **Vulkan not detected:** Run doctor (option 7). `sudo dnf install vulkan-tools` only adds the `vulkaninfo` tool, not a driver; if `vulkaninfo --summary` lists only `llvmpipe`, RADV is not working: `sudo dnf install mesa-vulkan-drivers` (and check that the `amdgpu` kernel driver is loaded)
- **Build fails with NTFS error:** Already handled by setup with `BUILD_SHARED_LIBS=OFF`
- **Model runs on CPU instead of GPU:** `AMD_VULKAN_ICD=RADV` (exported by the scripts) only picks RADV over AMDVLK when AMDVLK is installed; it never decides GPU vs CPU. Check `vulkaninfo --summary` (driverName `radv`, not `llvmpipe`) and `llama-server --list-devices`

### Windows
- **VS Build Tools not found:** Install from Microsoft, ensure C++ workload is selected
- **cl.exe missing:** Run `setup.bat` to re-detect and configure VS Build Tools path
- **GPU not detected:** Verify NVIDIA drivers are installed and CUDA Toolkit is available
- **npm path issues:** Add Node.js (`C:\Program Files\nodejs\` by default) to PATH: `llama-manager.bat` finds npm only with `where npm`

## Traveller AI history

Traveller AI was an earlier sibling client with its own Tauri wrapper. Herd
desktop no longer launches it, checks for it in Doctor, or requires it. The
Dashboard and Server page instead offer **Open chat** for llama-server's
built-in browser client. MLX and other clients connect through the
OpenAI-compatible API. Legacy shell Traveller launch entries remain historical
and were not imported as part of the desktop feature transfer.
