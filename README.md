# Herd

**A cross-platform manager for local LLM inference servers.** Herd downloads models, supervises the inference engine, checks the hardware, keeps presets, autostarts on login, and exposes an OpenAI-compatible API on `localhost:8080`. It is the serving and operations layer for running open models on hardware you control.

Formerly *Llama Manager*. Built with Tauri 2, Rust, React 19, Tailwind v4 and Zustand.

## Status

| Platform | Engine | State |
| --- | --- | --- |
| macOS (Apple Silicon) | MLX via `mlx_lm.server` | Working; Home, Doctor, Settings (Home's native macOS checks are open); LaunchAgent autostart |
| Linux (AMD, Vulkan) | llama.cpp via `llama-server` | Ported; tested on a 128 GB unified-memory laptop; systemd user-service autostart |
| Windows (NVIDIA, CUDA) | llama.cpp | Windows Core accepted for the revision recorded in SDD-01; serving, lifecycle, Task Scheduler launcher and per-user NSIS packaging verified within that scope |
| Linux (NVIDIA) | vLLM | Planned: tensor-parallel serving on multi-GPU nodes |

Herd is personal-use quality today. Release hardening (packaging, installers, tests, docs) is in progress.

The [technical design index](docs/sdd/README.md) owns the Windows Core, release
hardening, headless/auth and vLLM/multi-model contracts. Full/Extended work and
broader native-platform qualification remain separate from Windows Core acceptance.

Usability improvements and outstanding native validation are tracked in [UI/UX follow-ups](docs/ui-ux-follow-ups.md).

The [Mac capstone handoff](docs/mac-capstone-handoff.md) records the November 7–8
desktop additions, source manifest, verification evidence and remaining acceptance
work for the AI Accelerator project.

The [Windows/Linux build checkpoint](docs/platform-parity.md#windowslinux-build-checkpoint--november-8-2026)
tracks the same shared increment on CUDA and Vulkan targets, with native-runtime
qualification kept explicit.

The Windows branch includes the later Linux desktop improvements. See [Linux feature parity](docs/linux-feature-parity.md) for their source history, user workflows and the remaining Windows milestones.

See [Windows serving](docs/windows-serving.md) for the pinned CUDA engine,
engine API key and hardware checks, [process lifecycle](docs/windows-process-lifecycle.md)
for shutdown behavior, and [Windows autostart and installation](docs/windows-autostart.md)
for the launcher, task controls and qualification boundaries.

## What it does

- **Home** — one screen: a hardware line, the top card with the configuration **Start server** launches (the last one started, or the server that runs) and its engine-specific launch fields under **Options**, and your models with their saved setups below. With a launch policy provider, every row is checked in the background and says whether it fits before you click; selecting a row while a server runs shows what a switch would start. The engine runs as a supervised subprocess with Starting/Ready/Stopping states, a port check and stop-on-quit. The server log is a panel on Home and a pop-out window.
- **Models** — **+ Download** on Home browses a catalog, filters quantizations, cancels downloads and resumes retained GGUF partials. Preparing, progress and final results stay visible above the model list. Deletion names saved setup and autostart references, and refuses models currently serving or any deletion during a download. Configurable models folder (default `~/models`).
- **Context** — without a launch policy provider, the top card shows the model's own context length. With one, the context comes from the launch check's record, so no separate memory estimate can contradict the check.
- **Saved setups** — saved model and server configurations, listed under their model on Home, with a sign-in default and **Start server** from the top card.
- **Doctor** — hardware detection (chip or GPU, memory, bandwidth), driver and dependency checks, organized by the setup journey.
- **Settings** — edit model, engine, settings and preset locations; save or clear the shared Hugging Face token. See [Settings, paths and Hugging Face access](docs/settings-and-paths.md) for migration and recovery behavior.
- **Autostart** — a LaunchAgent on macOS, a systemd user service on Linux, and a per-user Windows scheduled task. Windows runs a saved preset without a Herd window; Settings can install, inspect, stop and remove its task. Task status does not establish that the model endpoint is ready.
- **API** — `GET /v1/models` and `POST /v1/chat/completions`, so any OpenAI-compatible client can connect.
- **Chat access** — **Open chat** opens llama-server's built-in browser chat. On Mac, **Connect a chat client** shows the actual MLX API endpoint and a confirmed model ID for the model used to start the server, with copyable fields and connection guidance. Both actions are on Home's running card; Herd does not require Traveller AI.

## Architecture

```
Clients (any OpenAI-compatible client)
        │
        ▼
Herd (Tauri desktop app)
  React UI ── Tauri IPC ── Rust backend
                              │  InferenceEngine trait
                              ├── MLX (macOS)
                              └── llama.cpp (Linux, Windows)
                              │
                              ▼
                     engine subprocess → http://localhost:8080/v1
```

The `InferenceEngine` abstraction (`desktop/crates/herd-core/src/engine/`) is the seam for new engines; vLLM is next.

## Repository layout

```
desktop/          Herd — the Tauri 2 desktop app (primary interface)
  src/            React frontend: pages, components, Zustand store, typed IPC wrappers
  src-tauri/      Tauri shell: IPC command wrappers, event sink and window setup
  crates/         herd-core (shared logic, no Tauri) and herd-daemon (headless server shell)
  Cargo.toml      Cargo workspace root, with Cargo.lock beside it
mac/              Legacy zsh TUI for Apple Silicon (reference and fallback)
Linux-AMD/        Legacy bash TUI for Fedora / AMD Vulkan
Windows-Nvidia/   Legacy batch TUI for Windows / NVIDIA CUDA
docs/             Development history and handoff notes
patches/          Optional upstream engine patches; see their qualification notes
CLAUDE.md         Working notes for agentic development on this repo
```

The shell TUIs predate the desktop app and are kept for reference; new work goes into `desktop/`.

## Running from source

Requirements: Node 20+, Rust 1.89 or newer, and the Tauri 2 prerequisites for your platform. macOS additionally needs Python 3 with `mlx-lm`; Linux and Windows need a built `llama-server` on the path or in the location Herd's Doctor reports.

```bash
cd desktop
npm install
npm run tauri dev      # Vite on :1420, Rust backend with hot reload
npm run tauri build    # platform bundle
```

Rust tests: `cd desktop && cargo test --workspace`.

Windows builds use the NSIS `currentUser` installer configuration. Run the
installed Herd executable before enabling autostart so its task points at the
installed location. **Remove the task in Settings before uninstalling Herd**;
the current installer does not remove scheduled tasks. Existing settings,
presets, model locations and logs retain their separate paths. See the
[Windows guide](docs/windows-autostart.md) before installing or upgrading.

## Roadmap

1. Windows port of the current build (CUDA `llama-server`, hardware detection, Task Scheduler autostart, installer)
2. Release hardening: error handling, packaging, tests, docs
3. vLLM engine for Linux + NVIDIA, tensor-parallel across multi-GPU nodes
4. Headless daemon mode with a web admin UI; the desktop app becomes one client
5. Application user authentication, multi-user access and an audit trail
6. Multi-model serving: several models pinned to GPUs on one node, routed by task
7. **Werd** — a thin client for people, over Herd's API

Herd is the serving layer of a larger project: governed agentic tooling for engineering codebases (AEC, GIS, modeling & simulation), built during the newline AI Accelerator.

## License

All rights reserved
