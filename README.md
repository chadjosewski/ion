# ion

**A cross-platform manager for local LLM inference servers.** ion downloads models, starts and supervises an inference engine (llama.cpp or MLX), checks the hardware, keeps saved setups and starts a server at sign-in. The engine itself serves the OpenAI-compatible API, normally on `127.0.0.1:8080`; ion is not in the request path.

Formerly *Llama Manager*. Built with Tauri 2, Rust, React 19, Tailwind v4 and Zustand.

## At a glance

| | |
| --- | --- |
| **What it is** | A desktop app that downloads open-weight models, starts and supervises a local inference engine, checks the hardware and starts a saved setup at sign-in |
| **Status** | Released: [v0.4.0](https://github.com/chadjosewski/ion/releases/tag/v0.4.0), January 2, 2027, for Windows, macOS and Linux (see Status) |
| **Engines** | llama.cpp `llama-server` on Windows (NVIDIA, CUDA) and Linux (AMD, Vulkan); MLX `mlx_lm.server` on macOS (Apple Silicon); vLLM planned |
| **Design** | ion is not in the request path: clients call the engine's OpenAI-compatible API directly, and requests and answers do not pass through ion. One `InferenceEngine` seam in Rust per engine |
| **Reliability** | On Windows (Job Object) and Linux (parent-death signal) an engine does not outlive ion; downloads are checked against Hugging Face's hashes and swap a model only when complete; unconfirmed server state is reported, not guessed |
| **Testing** | CI on Windows, Linux and macOS (on the v0.4.0 commit: 1,293, 1,297 and 1,124 Rust tests, 1,106 frontend tests each); written smoke-test checklists on real hardware; a qualification file per release |
| **More** | Project page with screenshots: <https://aia-portfolio.cjosewski.workers.dev/projects/ion> · design study: <https://aia-portfolio.cjosewski.workers.dev/posts/ion> |

![ion's Home screen with a Llama 3.3 70B model running, the server log below and the list of downloaded models on the right](docs/images/home.png)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/ion-tests-dark.svg">
  <img alt="Bar chart of tests CI ran on the v0.3.0 commit: Windows 1,098 Rust and 738 frontend, Linux 1,082 and 738, macOS 957 and 738." src="docs/images/ion-tests-light.svg" width="800">
</picture>

*Test counts from the CI run on the v0.3.0 commit, one hosted runner per platform. Real-hardware smoke tests are separate; see Status.*

## Status

v0.4.0 is the current release for Windows, macOS and Linux; v0.1.0 was the first. The release before it, [v0.3.1](https://github.com/chadjosewski/ion/releases/tag/v0.3.1), had no Windows installer, because Microsoft Defender blocked it in our check (see [known issues](docs/install.md#known-issues)); on Windows v0.4.0 therefore follows [v0.3.0](https://github.com/chadjosewski/ion/releases/tag/v0.3.0). If you update, read [what to know before](CHANGELOG.md#before-you-update). A platform is listed as released only after its smoke test ([checklists](docs/gates/P5-04/)) has passed on real hardware for this release or an earlier one; a platform whose smoke test fails is marked "source build only". The table says which release before v0.4.0 each smoke test last passed on; what was checked for v0.4.0 is in [its `qualification.md`](https://github.com/chadjosewski/ion/releases/download/v0.4.0/qualification.md). No checklist was run in full for v0.3.1: on macOS a short check of installing, starting and stopping took its place, and the Linux packages passed only the automated tests. For v0.3.0 the checklists were run on Windows only, with an administrator account and on a clean PC. The maintainer approved exceptions for the rest, which `qualification.md` of [v0.3.1](https://github.com/chadjosewski/ion/releases/download/v0.3.1/qualification.md) and [v0.3.0](https://github.com/chadjosewski/ion/releases/download/v0.3.0/qualification.md) names.

| Platform | Package | Engine | Current release |
| --- | --- | --- | --- |
| Windows 10 and 11 (NVIDIA, CUDA) | NSIS installer, per user | llama.cpp `llama-server` | v0.4.0; last smoke-tested for v0.3.0, on Windows 11 with an administrator account and on a clean PC (Windows Sandbox), the standard account last for v0.1.0 |
| macOS (Apple Silicon) | dmg, ad-hoc signed | MLX `mlx_lm.server` | v0.4.0; last smoke-tested in full for v0.2.0, on macOS 27 |
| Linux x86_64 (AMD, Vulkan): Fedora | rpm | llama.cpp `llama-server` | v0.4.0; last smoke-tested for v0.2.0, on Fedora 45 |
| Linux x86_64 (AMD, Vulkan): Debian and Ubuntu | deb | llama.cpp `llama-server` | v0.4.0; last smoke-tested for v0.1.0, on Ubuntu 26.04 LTS; see the [known issues](docs/install.md#known-issues) |
| Linux (NVIDIA) | – | vLLM | planned; not in v0.4.0 |

Native checks still open are listed in [outstanding native checks](docs/platform-parity.md#outstanding-native-checks).

The installers are not code-signed (Windows) or notarized (macOS); [docs/install.md](docs/install.md) explains the warnings this causes. ion bundles no inference engine, model or GPU runtime: install the engine as the install guide describes.

The [technical design index](docs/sdd/README.md) owns the Windows Core, release
hardening, headless/auth and vLLM/multi-model contracts. Full/Extended work and
broader native-platform qualification remain separate from Windows Core acceptance.

Usability requests, and the native checks recorded for them, are in [UI/UX follow-ups](docs/ui-ux-follow-ups.md). The no-scroll redesign of Home, Doctor and Settings is described, with where the build differs from its design, in [the F2 UI redesign](docs/superpowers/specs/2026-12-17-f2-ui-redesign-design.md#as-built).

The [Windows/Linux build checkpoint](docs/platform-parity.md#windowslinux-build-checkpoint--november-8-2026)
of November 8, 2026, before the first release, recorded the same shared increment
on CUDA and Vulkan targets; the native checks still open are in
[outstanding native checks](docs/platform-parity.md#outstanding-native-checks).

ion's desktop app includes the later Linux desktop improvements. See [Linux feature parity](docs/linux-feature-parity.md) for their source history, user workflows and the work it still lists.

See [Windows serving](docs/windows-serving.md) for the pinned CUDA engine,
engine API key and hardware checks, [process lifecycle](docs/windows-process-lifecycle.md)
for shutdown behavior, and [Windows autostart and installation](docs/windows-autostart.md)
for the launcher, task controls and qualification boundaries.

## Install

Download the installer for your platform and `SHA256SUMS.txt` from the [GitHub Releases page](https://github.com/chadjosewski/ion/releases), check the download against the sums file, and install it. [docs/install.md](docs/install.md) gives the steps for each operating system, including the engine, the engine API key, Hugging Face access, the first-launch warnings, uninstalling and the known issues. [docs/configuration.md](docs/configuration.md) describes every setting and file ion keeps.

## What it does

- **Home** — one screen with movable dividers, under a status bar that states the server's status and the hardware line: the server panel with the configuration **Start server** launches (the last one started, or the server that runs) and its engine-specific launch fields in tabs, the server log under it, and **Your models** down the whole right side with their saved setups under each model. With llama.cpp, the fields include a model's picture file, the name clients see, and its thinking. Selecting a row loads it into the server panel for editing; **Save to "name"**, **Save as new…** and **Save as preset…** save it, and each row's **⋯** menu (or a right-click) has its other actions. No page scrolls: ion opens at 1320 × 740, maximizes on a smaller screen and does not shrink below 1100 × 696. With a launch policy provider, every row is checked in the background and says whether it fits before you click; selecting a row while a server runs shows what a switch would start. The engine runs as a supervised subprocess with Starting/Ready/Stopping states, a port check and stop-on-quit. The server log is a panel on Home and a pop-out window.
- **Models** — **+ Download** on Home opens a download form in the server panel that browses a catalog, filters quantizations, offers a GGUF model's picture file with it, cancels downloads and resumes what they kept. Files are checked against the hashes Hugging Face lists, and an MLX model or split GGUF is replaced only as a whole. Preparing, progress and final results stay pinned above the model list. Deletion asks in the server panel, names every file it removes, says what else stays in an ion download folder or an MLX model folder, names saved setup and autostart references with an additional confirmation, and refuses models currently serving or any deletion during a download. Configurable models folder (default `~/models`).
- **Context** — without a launch policy provider, the server panel shows the model's own context length. With one, the context comes from the launch check's record, so no separate memory estimate can contradict the check.
- **Saved setups** — saved model and server configurations, listed under their model on Home, with an auto-start default and **Start server** from the server panel.
- **Doctor** — hardware detection (chip or GPU, memory, bandwidth), driver and dependency checks, in one column per checkpoint of the setup journey.
- **Settings** — one section at a time: server defaults (with the web pages that may read a server's answers, and usage figures for monitoring), auto-start, paths, Hugging Face, reset and about. Edit model, engine, settings and preset locations; save or clear the shared Hugging Face token. See [Settings, paths and Hugging Face access](docs/settings-and-paths.md) for migration and recovery behavior.
- **Autostart** — a LaunchAgent on macOS, a systemd user service on Linux, and a per-user Windows scheduled task. Windows runs a saved preset without an ion window; Settings can install, inspect, stop and remove its task. Task status does not establish that the model endpoint is ready.
- **API** — the engine ion starts serves `GET /v1/models` and `POST /v1/chat/completions`, so any OpenAI-compatible client can connect to it directly. With llama.cpp, Claude Code and Codex CLI can use it too: see [Claude Code and Codex CLI with a local model](docs/configuration.md#claude-code-and-codex-cli-with-a-local-model). ion does not proxy, authenticate, audit or route those requests.
- **Chat access** — **Open chat** opens llama-server's built-in browser chat. On Mac, **Connect a chat client** shows the actual MLX API endpoint and a confirmed model ID for the model used to start the server, with copyable fields and connection guidance. Both actions are in the server panel's header while it shows the running server.

## Architecture

```
ion (Tauri desktop app)                ion-llm --serve-preset <id> (sign-in launcher)
  React UI ── Tauri IPC ── Rust backend (ion-llm-core) ──────┘
                              │  InferenceEngine trait, one per OS:
                              │    resolve_launch, discover models, catalog, readiness
                              ├── MLX (macOS)
                              └── llama.cpp (Linux, Windows)
                              │
                              │  launch policy admission, then shared lifecycle code
                              │  spawns the engine process and holds it; the desktop's
                              │  exit watcher, or the sign-in launcher, stops and reaps it;
                              │  ion-llm-core checks its readiness and status
                              ▼
                     engine subprocess ← http://127.0.0.1:8080/v1 ← clients
```

Clients talk to the engine, not to ion.

The `InferenceEngine` abstraction (`desktop/crates/ion-llm-core/src/engine/`) is the seam for new engines; vLLM is next.

## Repository layout

```
desktop/          ion — the Tauri 2 desktop app (primary interface)
  src/            React frontend: pages, components, Zustand store, typed IPC wrappers
  src-tauri/      Tauri shell: IPC command wrappers, event sink and window setup
  crates/         ion-llm-core (shared logic, no Tauri) and ion-llm-daemon (headless server shell)
  Cargo.toml      Cargo workspace root, with Cargo.lock beside it
mac/              Legacy zsh TUI for Apple Silicon (reference and fallback)
Linux-AMD/        Legacy bash TUI for Fedora / AMD Vulkan
Windows-Nvidia/   Legacy batch TUI for Windows / NVIDIA CUDA
docs/             Development history and design records
patches/          Optional upstream engine patches; see their qualification notes
CLAUDE.md         Working notes for agentic development on this repo
```

The shell TUIs predate the desktop app and are kept for reference; new work goes into `desktop/`.

## Running from source

Requirements: Node 24, Rust 1.92 or newer, and the Tauri 2 prerequisites for your platform. macOS additionally needs Python 3 with `mlx-lm`; Linux and Windows need a built `llama-server` on the path or in the location ion's Doctor reports.

```bash
cd desktop
npm install
npm run tauri dev      # Vite on :1420, Rust backend with hot reload
npm run tauri build    # platform bundle
```

On macOS, when the selected Xcode's SDK and the Command Line Tools' SDK differ,
Rust links fail with `tapi error ... unknown architecture arm64e.x1-macos`. Run
`export SDKROOT=$(xcrun --sdk macosx --show-sdk-path)` before building, or select
matching tools with `xcode-select`.

Checks: from `desktop/`, `cargo test --locked --workspace`, `npm run build` and `npm test`.

Windows builds use the NSIS `currentUser` installer configuration. Run the
installed ion executable before enabling autostart so its task points at the
installed location. The installer removes ion's sign-in task when ion is
uninstalled and restores it when ion is installed again into the same folder;
see the [install guide](docs/install.md#windows) and the
[Windows guide](docs/windows-autostart.md#upgrade-and-uninstall).

Release builds come only from `.github/workflows/release.yml`, run by a `v*` tag
on a commit of `main`, or of the version's `release/X.Y` branch, whose CI passed. It stops unless each build produced
exactly its installers, named for the tag's version, gives them their published
names (`ion_v<version>_x64-setup.exe`), and creates a draft release with them,
`SHA256SUMS.txt`, `THIRD-PARTY-NOTICES.md` and `qualification.md`, which
records each installer's SHA-256 and its smoke test result in each required
environment ([checklists](docs/gates/P5-04/README.md#promoting-the-draft)).

## Roadmap

1. Windows port of the current build (CUDA `llama-server`, hardware detection, Task Scheduler autostart, installer)
2. Release hardening: error handling, packaging, tests, docs
3. vLLM engine for Linux + NVIDIA, tensor-parallel across multi-GPU nodes
4. Headless daemon mode with a web admin UI; the desktop app becomes one client
5. Application user authentication, multi-user access and an audit trail
6. Multi-model serving: several models pinned to GPUs on one node, routed by task
7. A thin chat client for people, built into ion, that talks to the engine through its OpenAI-compatible API

ion is the serving layer of a larger project: governed agentic tooling for enterprise codebases.

## Security

ion assumes one trusted user on one machine. The engine binds to `127.0.0.1` by default; binding to any other address needs an explicit confirmation and an engine API key, and MLX always stays on loopback. ion sends no telemetry and contacts only loopback and the hosts your actions name, such as Hugging Face for a download you start. See [SECURITY.md](SECURITY.md) for what is and is not protected and how to report a vulnerability privately.

## License

All rights reserved. [LICENSE](LICENSE) permits downloading, installing and running unmodified release binaries for evaluation and internal use. Third-party components keep their own licenses, listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
