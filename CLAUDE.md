# ion

A cross-platform local LLM inference server manager supporting Windows (NVIDIA CUDA), Linux (AMD Vulkan), and macOS (Apple Silicon MLX). Model size, context capacity and offload settings depend on the machine's RAM and GPU memory; the Linux unified-memory tuning is not a Windows hardware assumption.

**Current development surface:**
- **ion** — the primary Tauri 2 desktop app at `desktop/`, with Home, Doctor and Settings. The `InferenceEngine` abstraction supports MLX and llama.cpp. The Linux desktop improvements through `a22d2fc` are part of `main`; see [Linux feature parity](docs/linux-feature-parity.md) for scope, source history, user workflows and remaining work.
- **Legacy shell TUIs** in `mac/`, `Linux-AMD/`, `Windows-Nvidia/` — historical reference, described in [Legacy shell TUIs](docs/legacy-shell-tuis.md). macOS and Linux retain their own workflows; the Windows batch implementation has known dispatch failures and is not the Windows desktop implementation.

When extending local-LLM management features, default to **ion (`desktop/`)** unless the user is explicitly working on a shell script.

Read [AGENTS.md](AGENTS.md), [ion desktop conventions](docs/conventions.md), [Windows process lifecycle](docs/windows-process-lifecycle.md), [Windows serving](docs/windows-serving.md), [Windows autostart and installation](docs/windows-autostart.md) and [Settings, paths and Hugging Face access](docs/settings-and-paths.md) for current desktop contracts. Windows GPU/Doctor checks pass the workstation walkthrough. The windowless preset launcher, per-user scheduled task and NSIS installer ship in the Windows release; the README's status table says which Windows smoke tests ([P5-04 checklists](docs/gates/P5-04/)) each release passed, and [outstanding native checks](docs/platform-parity.md#outstanding-native-checks) lists what remains unverified. Legacy shell notes in [Legacy shell TUIs](docs/legacy-shell-tuis.md) do not establish their completion.

## Tech Stack

| Component | Technology | Purpose |
|-----------|-----------|---------|
| App framework | Tauri 2 | Native window shell with Rust backend |
| Backend language | Rust (edition 2021) | Orchestration, subprocess management, HF downloads |
| Frontend language | TypeScript + React 19 | UI components and state |
| Styling | Tailwind CSS v4 (`@tailwindcss/vite`) | Utility-first styling: zinc neutrals, sky/cyan/orange accents, rose only for destructive and error states |
| State | Zustand v5 | App store (page, serverConfig, models, logs, presets, download) |
| Subprocess mgmt | `tokio::process::Command`, platform process helpers | Supervises MLX or llama.cpp; Windows engines use Job Object containment |
| HF downloads | `reqwest` streaming + `futures-util` | Shared Settings token, optional auth for public repos, one pinned commit, content checks, resume, cancellation and progress events |
| Hardware detect | `sysinfo`, platform probes, Windows NVIDIA CSV/CIM | CPU/system RAM and separate discrete GPU capacity; bounded cached NVIDIA probe, names-only CIM fallback |
| IPC events | Tauri `emit()` | `server://log`, `server://log-cleared { through }`, `server://started`, `server://ready`, `server://readiness`, `server://stopping`, `server://exited`, `download://*` |

## Project Structure

```
ion/
├── desktop/                      # ion — Tauri 2 desktop app (PRIMARY INTERFACE)
│   ├── package.json              # React 19 + Tailwind v4 + Zustand + Tauri CLI
│   ├── vite.config.ts            # Vite dev on port 1420, strict, HMR; ignores src-tauri, crates, target
│   ├── Cargo.toml                # Cargo workspace root: members, release and daemon profiles
│   ├── Cargo.lock                # The workspace lock
│   ├── tsconfig.json
│   ├── index.html
│   ├── wireframes.html           # Clickable HTML wireframes from design phase
│   ├── src/                      # React frontend
│   │   ├── main.tsx
│   │   ├── App.tsx               # Routes Home, Doctor and Settings, subscribes to Tauri events
│   │   ├── index.css             # Tailwind imports + pulse-dot animation
│   │   ├── api/tauri.ts          # Typed invoke wrappers and event helpers
│   │   ├── store/appStore.ts     # Zustand store (all app state)
│   │   ├── components/           # IconRail, StatusBar, HardwareLine, LogPanel, home/ (TopCard, ModelList)
│   │   └── pages/                # Home, Doctor, Settings, LogWindow (pop-out log)
│   ├── crates/
│   │   ├── ion-llm-core/         # Shared Rust logic, no Tauri: reqwest, sysinfo, dirs, futures-util, tokio
│   │   │   ├── build.rs          # Builds the draft-vocab bridge (native/draft-vocab)
│   │   │   ├── tests/lifecycle.rs # Process lifecycle harness
│   │   │   └── src/
│   │   │       ├── lib.rs, error.rs, state.rs, events.rs
│   │   │       ├── launch_policy/ # Launch policy extension surface: slots, decisions, admission
│   │   │       ├── engine/       # InferenceEngine: llama.cpp and MLX launch, arguments, options
│   │   │       ├── launcher.rs   # Shared --serve-preset dispatch before Tauri
│   │   │       ├── task.rs       # Per-user Windows Task Scheduler ownership and controls
│   │   │       └── commands/     # system, server, server_log, models, model_memory, doctor, presets, settings, chat_key, policy, open_url
│   │   └── ion-llm-daemon/       # Headless server shell (refuses `serve` before MS-4)
│   └── src-tauri/                # Tauri desktop package (ion-llm)
│       ├── Cargo.toml            # tauri, tauri-plugin-clipboard-manager, ion-llm-core, tokio; gtk on Linux
│       ├── tauri.conf.json       # io.github.cjosewski.ion-llm bundle id, overlay title bar
│       ├── tauri.windows.conf.json # NSIS currentUser installer and its hooks
│       ├── tauri.macos.conf.json # app and dmg targets, ad-hoc signed, macOS 11.0 minimum
│       ├── tauri.linux.conf.json # deb and rpm targets
│       ├── windows/hooks.nsh     # NSIS hooks: end, delete and restore the sign-in task
│       ├── capabilities/default.json
│       ├── icons/                # ion icon: icon-source.svg, the other sizes generated from it by tauri icon
│       ├── tests/reexports.rs    # The desktop reexports name ion-llm-core's single definitions
│       └── src/
│           ├── main.rs, lib.rs   # Composition root: run, run_with
│           ├── tauri_sink.rs     # Tauri event emission for core events
│           └── ipc/              # Tauri command wrappers over ion-llm-core commands
│
├── .github/workflows/            # ci.yml (pull requests, main); release.yml (v* tags, draft release)
├── docs/                         # Desktop contracts, SDDs (sdd/), history.md (timeline, known issues)
│                                 # install.md (per-OS install), configuration.md (every setting and file)
├── mac/                          # Legacy Apple Silicon / MLX shell TUI (docs/legacy-shell-tuis.md)
├── Linux-AMD/                    # Legacy Fedora / AMD Vulkan shell TUI (same page)
├── Windows-Nvidia/               # Legacy Windows / NVIDIA CUDA batch TUI (same page)
└── README.md                     # Project overview and current platform status
```

## Paths, preset launcher and packaging

Default locations, relocation and the Hugging Face token are in [Settings, paths and Hugging Face access](docs/settings-and-paths.md). The `--serve-preset` launcher, the Windows task, NSIS packaging, logs and uninstall order are in [Windows autostart and installation](docs/windows-autostart.md); Linux and macOS services are in [platform parity](docs/platform-parity.md); launcher exit codes are in SDD-01 FR-16 ([SDD-01](docs/sdd/SDD-01-herd-windows-port.md)). Facts those pages do not state:

- The macOS LaunchAgent label is `com.ion-llm.app`. Its log is `~/Library/Application Support/com.ion-llm.app/logs/autostart.log`, with one rotated predecessor.
- ion's default engine port is 8080, which is also `mlx_lm.server`'s own default. ion always passes `--port`.
- `task_running` reports scheduler state only; an absent value means unknown.

## Development Guidelines

- **Shell TUIs (`mac/`, `Linux-AMD/`, `Windows-Nvidia/`):** legacy, read-only reference that gets no new work. Their platform READMEs and [Legacy shell TUIs](docs/legacy-shell-tuis.md) describe them. Carry nothing over from `Windows-Nvidia/*.bat`: `call common.bat :label` never reaches the label.
- **ion desktop (`desktop/`):** follow `AGENTS.md` and the current desktop code. Key rules: zinc neutrals with sky/cyan/orange, and rose only for destructive or error states (docs/conventions.md), inline delete confirmation (never `window.confirm`), an additional confirmation for named model references, inline `WebkitAppRegion` style for drag regions, content-based log classification (never stream-based). Active model use and downloads are backend deletion blockers, not dismissible warnings.

## Testing Strategy

ion desktop changes are checked with `cargo test --locked --workspace` and
`npm run build` in `desktop/`, the Cargo workspace root. `npm test` in `desktop/` runs every
`scripts/test-*.mjs` frontend check, then the vitest suites (`*.test.ts` and `*.test.tsx` under `src/` and `tests/`).
`desktop/scripts/check-launch-policy.sh` runs the auto-start launcher end to end
with conformance launch policy providers, in debug and release builds; run it
after changing the launcher or launch policy code (it takes several minutes).
On Windows it runs under Git Bash with a 64-bit Windows Python, in temporary
folders, without the cases that stop the launcher from outside, which would also
stop a running sign-in launcher. A Stop of ion's sign-in launcher during the run
stops the check's launchers too, and fails it.
Hosted CI (`.github/workflows/ci.yml`) runs these checks, plus
`cargo clippy --locked --workspace --all-targets -- -D warnings`, on every pull request and
push to `main` or `release/*`, on Windows, Linux and macOS runners. Hardware, process-lifecycle and model-serving
acceptance also require native evidence; see [Windows serving](docs/windows-serving.md)
and [Windows process lifecycle](docs/windows-process-lifecycle.md).
Legacy shell checks are in [Legacy shell TUIs](docs/legacy-shell-tuis.md#testing).

## Chat and API clients

ion exposes an OpenAI-compatible inference API, normally at `http://localhost:8080/v1/chat/completions`. Clients should use the configured endpoint. **Open chat**, in Home's server panel while a server runs, opens llama-server's built-in page at that endpoint; it is absent on MLX, which has no built-in page. Traveller AI is not an ion desktop dependency; its history is in [Legacy shell TUIs](docs/legacy-shell-tuis.md#traveller-ai-history).

The optional [MCP image patch](patches/llama.cpp/mcp-images.patch) is a separate engine source artifact. It requires a compatible engine, a vision model and matching projector; the chat button does not enable those capabilities. See the qualification boundary in [Linux feature parity](docs/linux-feature-parity.md#optional-mcp-image-patch).

## Agent tooling

This repository carries no project agents or skills. The 6 agents, 23 skills and per-prompt skill-loading hook were removed on 2026-11-18 (SDD-02 D-02.9) and remain in git history. Use the user-level agents.

- `/ion-checks` (`.claude/commands/ion-checks.md`) runs the build, test and repository-hygiene checks before a change is called done or committed.
- `.claude/settings.json` runs the maintainer's local exclusion guard before tool calls and asks before `git push`. The guard is inert on machines without it. When it blocks, rephrase.
- Git ignores `.omc/`, `.omx/`, `.agents/`, `.codex/` and `.claude/settings.local.json`. Add tooling only through a change the maintainer approves; run no kit generator or installer here.

### Local memory

Some development environments retain historical memory files such as `project_herd_desktop.md`, `feedback_herd_design.md` and `reference_herd_paths.md`. Do not assume they are installed or current. Repository instructions and the linked desktop contracts govern shared development.
