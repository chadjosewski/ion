# Herd (formerly Llama Manager)

A cross-platform local LLM inference server manager supporting Windows (NVIDIA CUDA), Linux (AMD Vulkan), and macOS (Apple Silicon MLX). Model size, context capacity and offload settings depend on the machine's RAM and GPU memory; the Linux unified-memory tuning is not a Windows hardware assumption.

**Current development surface:**
- **Herd** — the primary Tauri 2 desktop app at `desktop/`, with Dashboard, Models, Server, Presets, Doctor and Settings. The `InferenceEngine` abstraction supports MLX and llama.cpp. The Linux desktop improvements through `a22d2fc` are carried onto the Windows branch; see [Linux feature parity](docs/linux-feature-parity.md) for scope and remaining work.
- **Legacy shell TUIs** in `mac/`, `Linux-AMD/`, `Windows-Nvidia/` — historical reference. macOS and Linux retain their own workflows; the Windows batch implementation has known dispatch failures and is not the Windows desktop implementation.

When extending local-LLM management features, default to **Herd (`desktop/`)** unless the user is explicitly working on a shell script.

Read [AGENTS.md](AGENTS.md), [Windows process lifecycle](docs/windows-process-lifecycle.md), [Windows serving](docs/windows-serving.md), [Windows autostart and installation](docs/windows-autostart.md) and [Settings, paths and Hugging Face access](docs/settings-and-paths.md) for current desktop contracts. Windows GPU/Doctor checks pass the workstation walkthrough. The windowless preset launcher, per-user scheduled task and NSIS configuration are implemented; their release, real sign-in and installer acceptance checks are not yet complete. Historical shell notes below do not establish their completion.

## Tech Stack

### Herd desktop app (primary interface)

| Component | Technology | Purpose |
|-----------|-----------|---------|
| App framework | Tauri 2 | Native window shell with Rust backend |
| Backend language | Rust (edition 2021) | Orchestration, subprocess management, HF downloads |
| Frontend language | TypeScript + React 19 | UI components and state |
| Styling | Tailwind CSS v4 (`@tailwindcss/vite`) | Utility-first styling with sky/cyan/orange palette |
| State | Zustand v5 | App store (page, serverConfig, models, logs, presets, download) |
| Subprocess mgmt | `tokio::process::Command`, platform process helpers | Supervises MLX or llama.cpp; Windows engines use Job Object containment |
| HF downloads | `reqwest` streaming + `futures-util` | Shared Settings token, optional auth for public repos, GGUF resume, cancellation and progress events |
| Hardware detect | `sysinfo`, platform probes, Windows NVIDIA CSV/CIM | CPU/system RAM and separate discrete GPU capacity; bounded cached NVIDIA probe, names-only CIM fallback |
| IPC events | Tauri `emit()` | `server://log`, `server://started`, `server://exited`, `download://*` |

### Legacy shell TUIs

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

## Project Structure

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
├── Windows-Nvidia/               # Windows / NVIDIA CUDA
│   ├── llama-manager.bat         # Main TUI menu
│   ├── common.bat                # Shared labels, incl. doctor/presets/inventory (`call common.bat :label` never reaches them)
│   ├── setup.bat                 # Environment setup, llama.cpp build
│   ├── download-model.bat        # Model download via the huggingface_hub CLI
│   ├── run-model.bat             # Model selection and server launch
│   ├── start-referee.bat         # Non-interactive server launcher
│   ├── README-WINDOWS.md         # Platform-specific docs
│   ├── logs/                     # Opened by menu option 9; no script writes logs (`:start_log` is never reached)
│   └── presets/                  # Saved model configurations (env format)
│
├── docs/
│   └── history.md                # Development timeline and known issues
│
├── desktop/                      # Herd — Tauri 2 desktop app (PRIMARY INTERFACE)
│   ├── package.json              # React 19 + Tailwind v4 + Zustand + Tauri CLI
│   ├── vite.config.ts            # Vite dev on port 1420, strict, HMR, src-tauri ignore
│   ├── tsconfig.json
│   ├── index.html
│   ├── wireframes.html           # Clickable HTML wireframes from design phase
│   ├── src/                      # React frontend
│   │   ├── main.tsx
│   │   ├── App.tsx               # Routes 6 pages, subscribes to Tauri events
│   │   ├── index.css             # Tailwind imports + pulse-dot animation
│   │   ├── api/tauri.ts          # Typed invoke wrappers and event helpers
│   │   ├── store/appStore.ts     # Zustand store (all app state)
│   │   ├── components/           # Sidebar, HardwareCard, StatusHero
│   │   └── pages/                # Dashboard, Models, Server, Presets, Doctor, Settings
│   └── src-tauri/                # Rust backend
│       ├── Cargo.toml            # tauri, tokio, reqwest, sysinfo, dirs, futures-util
│       ├── tauri.conf.json       # io.github.cjosewski.herd bundle id, overlay title bar
│       ├── tauri.windows.conf.json # NSIS currentUser installer
│       ├── capabilities/default.json
│       ├── icons/                # RGBA sky-blue placeholder icons (color type 6)
│       └── src/
│           ├── main.rs, lib.rs, error.rs, state.rs
│           ├── launch_policy/    # Launch policy extension surface: slots, decisions, admission
│           ├── launcher.rs       # Shared --serve-preset dispatch before Tauri
│           ├── task.rs           # Per-user Windows Task Scheduler ownership and controls
│           └── commands/         # system, server, models, doctor, presets, settings
│
└── README.md                     # Project overview and current platform status
```

### Herd runtime defaults (macOS)

Paths can be overridden in Settings. Settings and preset relocation use the bootstrap record described in [the path guide](docs/settings-and-paths.md); these are defaults, not hard-coded runtime locations.

| What | Where |
|------|-------|
| Settings | `~/Library/Application Support/com.herd.app/settings.json` |
| Presets | `~/Library/Application Support/com.herd.app/presets.json` |
| LaunchAgent plist | `~/Library/LaunchAgents/com.herd.app.plist` (label `com.herd.app`) |
| LaunchAgent logs | `~/Library/Application Support/com.herd.app/logs/autostart.log` (one rotated predecessor) |
| Models (shared) | `~/models/` |
| Python venv (shared) | `~/traveller-referee-env/` |
| HF token (shared) | `~/.cache/huggingface/token` by default; save or clear it in Settings |
| Vite dev port (Herd) | 1420 |
| mlx_lm.server default | 8080 |

### Chat client history

Traveller AI was an earlier sibling client with its own Tauri wrapper. Herd desktop no longer launches it, checks for it in Doctor, or requires it. The Dashboard and Server page instead offer **Open chat** for llama-server's built-in browser client. MLX and other clients connect through the OpenAI-compatible API. Legacy shell Traveller launch entries remain historical and were not imported as part of the desktop feature transfer.

### Preset launcher and Windows packaging

The preset launcher is shared by Windows, Linux and macOS. Native user services
invoke Herd with a saved preset ID and reread the current configuration at each
start. See [platform parity](docs/platform-parity.md) for the source gate, native
service behavior and platform validation still required.

`herd.exe --serve-preset <id>` dispatches before Tauri creates a window. It reads
the current settings and preset stores through the existing path locator and
uses the same authenticated engine preparation and Job Object containment as
desktop serving. Its exit codes, including 6 (refused before start) and 7
(stopped by policy), are listed in SDD-01 FR-16. It is the sign-in launcher, not
the future general headless daemon or web admin interface.

Settings installs a current-user `Herd Server (<username>)` task bound to the
current executable and default preset ID. `task_running` reports scheduler
state only; absent status means unknown. Windows `loaded` stays false because
task state does not prove ownership or readiness of an HTTP listener. Stop task
retains the sign-in trigger; Remove stops and unregisters the owned task.

The Windows bundle is NSIS in `currentUser` mode. The bundle identifier is
`io.github.cjosewski.herd`; existing runtime data deliberately stays under
`com.herd.app`. No migration is implied by the identifier change. Remove the
scheduled task before uninstalling or moving the executable: the current
uninstaller has no task-removal hook. Logs and preservation behavior are
documented in [the Windows guide](docs/windows-autostart.md). Real sign-in,
release/installer acceptance and the final macOS regression remain outstanding.

## Architecture Overview

### Legacy shell multi-platform design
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

### Key Design Decisions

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

### Inference Flow

1. **User starts TUI** → `./llama-manager.{sh/zsh/bat}`
2. **User selects model** → run-model script lists the models under `MODEL_DIR` (new ones come from download-model)
3. **Common library detects hardware** → CPU count, RAM, GPU memory
4. **Runtime profile applied** → GPU layers calculated based on available unified memory
5. **Inference engine launched** → mlx_lm.server or llama-server subprocess
6. **Server ready** → listens on localhost:8080 with OpenAI-compatible API
7. **Client connects** → POST /v1/chat/completions → inference → response

## Development Guidelines

- **Shell TUIs (`mac/`, `Linux-AMD/`, `Windows-Nvidia/`):** see skill `shell_tui_conventions` for full bash/zsh/batch code style, function structure, naming, and ERR_EXIT gotchas. Load that skill any time you edit a `.sh`, `.zsh`, or `.bat` file in this repo.
- **Herd desktop (`desktop/`):** follow `AGENTS.md` and the current desktop code. Key rules: sky/cyan/orange palette only, inline delete confirmation (never `window.confirm`), an additional confirmation for named model references, inline `WebkitAppRegion` style for drag regions, content-based log classification (never stream-based). Active model use and downloads are backend deletion blockers, not dismissible warnings.

## Shell TUI Menus, Env Vars, Deployment

Legacy shell TUI menu option tables, `start-referee` CLI flags, user-configurable environment variables, and per-platform deployment notes have been extracted to dedicated skills to keep this file lean:

- **skill `shell_tui_menus`** — all 3 menu option tables (mac/Linux/Windows) and `start-referee` flag references
- **skill `shell_tui_ops`** — environment variables, example usage, and macOS/Linux/Windows deployment notes

Load those skills when the user is actively working on or asking about the legacy shell interfaces. Herd development does not need them.

## Testing Strategy

Herd desktop changes are checked with `cargo test --locked` in `desktop/src-tauri/`
and `npm run build` in `desktop/`. `npm test` in `desktop/` runs every
`scripts/test-*.mjs` frontend check. On Linux and macOS,
`desktop/scripts/check-launch-policy.sh` runs the auto-start launcher end to end
with conformance launch policy providers, in debug and release builds; run it
after changing the launcher or launch policy code (it takes several minutes).
Hardware, process-lifecycle and model-serving
acceptance also require native evidence; see [Windows serving](docs/windows-serving.md)
and [Windows process lifecycle](docs/windows-process-lifecycle.md).

The following manual and script-focused checks apply to the legacy shell TUIs:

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

## Chat and API clients

Herd exposes an OpenAI-compatible inference API, normally at `http://localhost:8080/v1/chat/completions`. Clients should use the configured endpoint. **Open chat** opens llama-server's built-in page at that endpoint; it is absent on MLX, which has no built-in page. Traveller AI is not a Herd desktop dependency.

The optional [MCP image patch](patches/llama.cpp/mcp-images.patch) is a separate engine source artifact. It requires a compatible engine, a vision model and matching projector; the chat button does not enable those capabilities. See the qualification boundary in [Linux feature parity](docs/linux-feature-parity.md#optional-mcp-image-patch).

## Key Files to Understand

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

### Legacy shell workflows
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

## Additional Resources

- **Platform docs:** See `{platform}/README.md` for hardware-specific configuration
- **Development history:** See `docs/history.md` for known issues and architectural decisions
- **Client integration:** Use llama-server's built-in chat or an OpenAI-compatible API client
- **Desktop transfer:** See `docs/linux-feature-parity.md` for source history, user workflows and unfinished Windows milestones
- **Model sources:** Models downloaded from Hugging Face Hub (require authentication for private models)


## Skill Usage Guide

Auto-loaded context lives in skills instead of inline in this file. Load the relevant skill when working on a given surface:

### Llama Manager core reference (newly extracted)
| Skill | Invoke When |
|-------|-------------|
| shell_tui_menus | Need the macOS/Linux/Windows menu option tables or `start-referee` CLI flag reference |
| shell_tui_conventions | Editing any `.sh`, `.zsh`, or `.bat` file in `mac/`, `Linux-AMD/`, or `Windows-Nvidia/` |
| shell_tui_ops | Configuring env vars (`MODEL_DIR`, `VENV_DIR`, etc.) or following per-platform deployment steps |

### Historical external client (Traveller AI repository only)
| Skill | Invoke When |
|-------|-------------|
| TAI_desktop_wrap | Working in the separate Traveller AI repository; consult that repository's current instructions, not the Herd desktop workflow |

### Legacy per-language skills (shell TUIs)
| Skill | Invoke When |
|-------|-------------|
| bash | Bash shell scripts for Linux-AMD |
| zsh | Zsh shell scripts for mac |
| batch | Windows batch scripts |
| mlx | MLX inference engine integration on Apple Silicon |
| llama-cpp | llama.cpp inference for AMD Vulkan and NVIDIA CUDA |
| python | Python runtime + huggingface_hub model management |
| node | Legacy script client tooling; Herd itself uses Node.js for Vite and frontend development |
| cmake | CMake build configuration for llama.cpp |
| ollama | Ollama as optional fallback inference engine |

### Product/UX skills (apply to any surface)
| Skill | Invoke When |
|-------|-------------|
| mapping-user-journeys | Tracing user flows and identifying friction points |
| designing-onboarding-paths | First-run experiences and checklists |
| designing-inapp-guidance | Tooltips, tours, contextual guidance |
| crafting-page-messaging | Writing CTA copy, banners, help text |
| orchestrating-feature-adoption | Feature discovery and adoption flows |
| instrumenting-product-metrics | Events, funnels, activation metrics |
| mapping-conversion-events | Funnel events, tracking, success signals |
| structuring-offer-ladders | Plan tiers, value ladders |
| tuning-landing-journeys | Landing page flow and hierarchy |
| inspecting-search-coverage | Technical and on-page search coverage |
| adding-structured-signals | Structured data for rich results |

### Local memory

Some development environments retain historical memory files such as `project_herd_desktop.md`, `feedback_herd_design.md` and `reference_herd_paths.md`. Do not assume they are installed or current. Repository instructions and the linked desktop contracts govern shared development.
