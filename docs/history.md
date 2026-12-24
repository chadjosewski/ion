# Llama Manager Development History

Herd was renamed ion on 2026-12-14 (before the first public release).

## 2026-11-08: Mac desktop capstone handoff

A Mac capstone handoff, since removed from the repository, documented the November 7–8
Herd desktop work: native drag regions, persistent download feedback, MLX
connection guidance and confirmed chat-client model identity, plus model-context
metadata and advisory memory-fit estimates. It included a source manifest and
maintainer verification instructions. These are changes to `desktop/`, not the
legacy `mac/` shell interface.

The November 8 frontend build, five regression scripts and 187 Rust tests passed.
The earlier installed-app observations remain separately attributed to November 7;
native validation of the newer context display and broader platform acceptance
remained pending (as of that date).

## 2026-04-08: Initial Build Session

### What was built
Ported the Windows-Nvidia batch file architecture (5 files: llama-manager.bat, common.bat, setup.bat, download-model.bat, run-model.bat) to two new platforms:

**Fedora/AMD Vulkan (Windows-AMD/)** — 6 bash scripts:
- common.sh (1530 lines), llama-manager.sh, setup.sh, download-model.sh, run-model.sh, start-referee.sh
- Targets: ASUS ROG Flow Z13 2025 (Ryzen AI MAX+ 395, Radeon 8060S gfx1151, 128GB unified LPDDR5X)
- Backend: llama.cpp with Vulkan (RADV)
- New features: kernel param setup (grubby), unified memory runtime profiles, systemd user service, colored output

**Mac/Apple Silicon (mac/)** — 6 zsh scripts:
- common.zsh (1531 lines), llama-manager.zsh, setup.zsh, download-model.zsh, run-model.zsh, start-referee.zsh
- Targets: MacBook Pro M4 Max/Ultra, 128GB unified
- Backend: MLX (mlx-lm) primary, Ollama fallback
- New features: chip bandwidth detection, LaunchAgent, venv management, benchmark mode, shell aliases

**Windows-Nvidia additions:**
- start-referee.bat — non-interactive CLI launcher with arg parsing (was missing)
- Added to main menu as option 10 "Quick Launch"

### Bugs discovered during live testing

**1. `call common.bat :label` doesn't propagate environment variables back to caller**
- Root cause: batch `call file.bat :label` runs in common.bat's context; variables set there (GPU_NAME, SYS_RAM_MB, SERVER_EXE, etc.) don't survive back to the calling script
- Impact: broke GPU detection, RAM detection, binary discovery, model size detection, runtime profiles, presets, inventory, doctor — basically everything
- Fix: rewrote all Windows-Nvidia scripts to inline logic instead of calling common.bat. Created standalone doctor.bat, presets.bat, inventory.bat

**2. VS Build Tools version conflict**
- User has VS 18 Build Tools (MSVC 14.50) AND VS 2022 Community (MSVC 14.44)
- VS 2022 Community has broken/incomplete install (missing rc.exe, mt.exe)
- cmake auto-detected VS 2022 Community instead of VS 18 Build Tools
- Fix: setup.bat now runs vcvars64 directly (not via common.bat) and passes `-DCMAKE_C_COMPILER="%CL_PATH%"` to cmake

**3. vcvars64 environment not surviving cross-file calls**
- check_vs_x64 in common.bat called vcvars64, but env vars (INCLUDE, LIB, PATH) didn't propagate back to setup.bat
- Fix: inlined the vswhere + vcvars64 logic directly in setup.bat

**4. Git safe directory error**
- C:\llama.cpp owned by BUILTIN\Administrators, not by the account running setup.bat
- Fix: setup.bat auto-adds safe.directory via `git config --global --add`

**5. Stale cmake build cache**
- C:\llama.cpp\build had a cmake cache from a previous configure without vcvars64 active
- cl.exe was cached but INCLUDE/LIB paths weren't, so builds always failed with missing stdbool.h
- Fix: setup.bat detects stale builds (missing Windows SDK paths in build.ninja) and auto-cleans

**6. `python -m huggingface_hub.cli` broken on Python 3.14**
- Python 3.14 changed module execution; `huggingface_hub.cli` package can't be directly executed
- Fix: switched all download scripts to use `snapshot_download()` Python API directly

**7. `-fa` flag changed in latest llama.cpp**
- Flash attention flag changed from bare `-fa` to `-fa on|off|auto`
- Fix: updated to `-fa on` across all platforms

**8. Speculative HuggingFace repo names were wrong**
- `nvidia/Nemotron-3-Super-120B-A12B-GGUF` doesn't exist → `unsloth/NVIDIA-Nemotron-3-Super-120B-A12B-GGUF`
- `bartowski/Nemotron-3-Nano-30B-A3B-GGUF` doesn't exist → `unsloth/Nemotron-3-Nano-30B-A3B-GGUF`
- MLX repos were also wrong → verified correct names via HuggingFace API
- Fix: verified all 9+ repos against HuggingFace API before committing

**9. Quick Launch kills terminal window**
- `call start-referee.bat` runs server in foreground; Ctrl+C or server exit kills the menu
- Fix: `start "Llama Server" cmd /c "start-referee.bat & pause"` opens server in its own window

**10. setup.bat used relative cmake source path**
- `cmake -S . -B build` tried to build from Windows-Nvidia/ dir, not from C:\llama.cpp
- Fix: added `LLAMA_SRC=C:\llama.cpp` variable, `cmake -S "%LLAMA_SRC%"`, and BUILD_DIR points to `%LLAMA_SRC%\build`

### Key architecture decision
The `call common.bat :label` pattern that the original Windows scripts were built on turned out to be fundamentally broken for variable propagation. The working architecture is:
- **Standalone .bat files** for each feature (setup.bat, download-model.bat, run-model.bat, doctor.bat, presets.bat, inventory.bat, start-referee.bat)
- **Inlined logic** in each script (GPU detection, RAM detection, binary discovery, runtime profiles)
- **common.bat still exists** but is only reliable for internal label-to-label calls within itself, NOT for cross-file variable sharing

**Why:** In bash/zsh, `source common.sh` shares the caller's environment naturally. In batch, `call file.bat :label` does NOT propagate env vars back to the caller.

### User's hardware
- Desktop: Windows 11 Pro, NVIDIA RTX 4070 Super (12GB) + RTX 5070 Ti (16GB) = 28GB total VRAM
- Python 3.14 installed at C:\Python314
- VS 18 Build Tools (MSVC 14.50) + VS 2022 Community (14.44, broken)
- llama.cpp cloned at C:\llama.cpp

### Traveller AI app
- Kept in its own Traveller_AI repository
- React/TypeScript/Vite app on localhost:5173
- Connects to llama-server at localhost:8080 via OpenAI-compatible /v1/chat/completions
- Dual backend: Claude API (cloud) or Local Server (offline)
- Health checks via GET /v1/models every 10 seconds

---

## 2026-04-11: Herd Desktop App + Traveller AI Desktop Wrap

### What was built

**Herd** — a full Tauri 2 + React 19 + TypeScript + Tailwind v4 + Zustand desktop app at
`Llama-Manager/desktop/` that replaces the macOS zsh TUI (`mac/llama-manager.zsh`) with a
native window. Six feature-complete pages, each with real backend commands:

- **Dashboard** — live hardware card (chip family, bandwidth, memory bar, pressure), server
  status hero, quick actions
- **Models** — list from `~/models`, HF catalog of verified repos, `snapshot_download` via
  Rust `reqwest` streaming with per-file resume (skips files with matching size), per-file
  progress events throttled to 250 ms, 2-click delete confirm, auto-select integration with
  Server page
- **Server** — model picker, host/port inputs, Start/Stop managed subprocess via
  `tokio::process::Command`, live log pane with `server://log` Tauri events, content-based
  classification (regex-matches HTTP 2xx/4xx/5xx, Traceback, CRITICAL, Warning, UserWarning,
  warnings.warn), auto-scroll, Save-as-preset inline form
- **Presets** — JSON CRUD at `~/Library/Application Support/com.herd.app/presets.json`,
  Launch button that stops any running server then starts the preset's config and navigates
  to Server page, Set default, Edit, 2-click delete
- **Doctor** — 5 sections matching the journey checkpoints from the mapping-user-journeys
  skill (Hardware / Dependencies / Models / Server / Integrations), 11 individual checks,
  pass/warn/fail indicators, per-row hints, dynamic summary banner
- **Settings** — Server defaults (editable host/port), LaunchAgent install/remove with
  `launchctl bootstrap gui/<uid>` modern mode + fallback to `launchctl load` (plist embeds
  an HTML comment `<!-- herd-preset: Name -->` so the app can detect drift when the default
  preset changes after install), read-only paths display, Hugging Face token clear, Reset
  all presets, About

**Rust command modules:** `system` (sysctl + sysinfo), `server` (start/stop/status +
log event streaming), `models` (list/delete/catalog/hf_auth/download), `doctor`
(run_doctor_checks aggregating the other modules + filesystem checks), `presets` (CRUD +
JSON persistence), `settings` (settings CRUD + LaunchAgent + clear commands).

**5 Tauri events** streaming from Rust to the frontend:
`server://log`, `server://started`, `server://exited`, `download://progress`,
`download://finished` (+ `download://started`, `download://error`).

**Traveller AI desktop wrap** — Phase 1+2 applied to the existing Traveller_AI React app
in its own repository:

- New `src-tauri/` alongside the existing `src/` (no move of existing code)
- Bundle id `com.traveller-ai.app`, product name "Traveller AI"
- Custom overlay title bar (same pattern as Herd) + 32 px drag strip at the top of App.tsx
- Amber placeholder icons, RGBA from the start
- Vite dev server moved to port 1421 (Herd uses 1420) with Tauri-friendly config
  (`strictPort`, `clearScreen: false`, HMR config, src-tauri watch ignore)
- **Loose coupling with Herd** via a new `HerdBanner` component that polls
  `check_herd_status` every 3 s, renders nothing in browser dev mode or when Herd is
  running, and when Herd is unreachable shows an amber warning strip with a Launch Herd
  button that invokes `launch_herd` (macOS `open -b com.herd.app`, Linux falls back to
  `herd` on PATH or `xdg-open herd://`)
- `isTauriRuntime()` guard on `HerdBanner` so browser dev mode (`npm run dev`) does not
  spam failing invoke() calls

### Color palette change

Original wireframes used amber-500 (primary) + emerald-500 (running) + amber (warning).
User reviewed and rejected as "too bright yellow and green." Replaced with:

- **sky-500** — primary CTAs, active nav, sliders, brand
- **cyan-400** — running/healthy state, pulse dot, launch buttons, Doctor check icons
- **orange-400** — single warning state (LaunchAgent not installed) held out of the blue
  family so warnings stay visually distinct
- **rose-500** — destructive actions (unchanged)

Traveller AI kept its original amber aesthetic since it is a separate app with its own
sci-fi retro theme.

### Bugs discovered during live testing

**1. `zsh` cannot find Rust toolchain**
- `cargo` installed at `~/.cache/bin/cargo` but `~/.cargo/bin` not on PATH
- Fix: appended `. "$HOME/.cargo/env"` to `~/.zshrc`

**2. Tauri 2 `generate_context!()` rejects RGB PNGs**
- Proc macro panic: `icon 32x32.png is not RGBA`
- Root cause: placeholder Python script wrote PNG color type 2 (RGB, 3 bytes/pixel).
  Tauri requires color type 6 (RGBA, 4 bytes/pixel with alpha)
- Fix: changed IHDR color type byte from `2` to `6` and row layout from `(R,G,B)*w` to
  `(R,G,B,255)*w`. Regenerated all PNG variants + `.icns` via `sips` + `iconutil` and
  `.ico` via `sips -s format ico`. Verified with inline Python IHDR reader.

**3. Window drag not working with Tailwind v4 custom classes**
- Original approach: `.titlebar-drag { -webkit-app-region: drag; }` in index.css
- Tailwind v4's JIT layer ordering was stripping or shadowing the custom property in
  WKWebView
- Fix: switched to inline `style={{ WebkitAppRegion: 'drag' } as CSSProperties}` which
  WKWebView applies reliably. Drag regions placed at top of `<main>` and top of `<Sidebar>`
  above the Herd logo (32 px each, side by side, avoiding the traffic lights).

**4. `window.confirm()` silently returns false in WKWebView**
- First Delete button click appeared to do nothing; root cause was Tauri 2 blocking
  `confirm()` without the dialog plugin
- Fix: replaced with an in-app 2-click pattern. First click arms the row (button turns
  rose-filled, label changes to "Confirm delete", a Cancel button appears). Second click
  commits. Applied to Models delete, Presets delete, Settings clear HF token, Settings
  clear all presets. Bonus UX: you can never accidentally delete a 60 GB model with a
  stray click.

**5. `huggingface-cli` deprecated in new huggingface_hub**
- Error: `huggingface-cli is deprecated and no longer works. Use hf instead.`
- Fix: switched Herd's download path to `reqwest` streaming directly against the HF API
  (`/api/models/{repo}/tree/main?recursive=true` then `/{repo}/resolve/main/{file}`).
  Follows the same approach the Linux `download-model.sh` uses (Python
  `snapshot_download()` API directly). Eliminated the CLI dependency entirely for Herd.

**6. HF auth prompt**
- First download attempt failed with 401 because no token was stored
- Fix: Herd reads `~/.cache/huggingface/token` (and `$HF_TOKEN` env var) written by
  `hf auth login`. `check_hf_auth` Tauri command surfaces this to the UI. The Models page
  shows an orange banner with instructions if not logged in. User must run `hf auth login`
  in Terminal before Herd can download gated models.

**7. Nemotron Super repo name was wrong**
- Tried `mlx-community/Nemotron-3-Super-120B-A12B-4bit` → 404
- Actual repo: `mlx-community/NVIDIA-Nemotron-3-Super-120B-A12B-5bit` (note the `NVIDIA-`
  prefix and `5bit` not `4bit`)
- Nemotron Nano also has the prefix:
  `mlx-community/NVIDIA-Nemotron-3-Nano-30B-A3B-4bit`
- Fix: verified against HuggingFace search, updated the catalog in `commands/models.rs`,
  updated the `REPO_CATALOG_MLX` array in `mac/common.zsh`, and updated README.md

**8. Sub-script ERR_EXIT propagation killed the menu**
- Running `./llama-manager.zsh` option 3 crashed both run-model.zsh AND llama-manager.zsh
- Root cause: `load_last_selection 2>/dev/null` returned 1 when no `last-selection.env`
  existed (the `[[ -f ]] && ...` compound command returned false), triggering ERR_EXIT
  in run-model.zsh. Then `do_run() { zsh ./run-model.zsh; ... }` in the parent saw the
  non-zero exit from the subprocess and ERR_EXIT in llama-manager.zsh also kicked in.
- Fix: two changes. (a) Made `load_last_selection` always return 0 — file-not-found is
  not an error. (b) Added `|| true` to every sub-script call in llama-manager.zsh so the
  menu never exits from a sub-script failure. Applied same fixes to Linux-AMD.

**9. npm not in Herd subprocess PATH**
- Menu option 12 (Launch Traveller AI) failed with `npm not found` even though
  Homebrew-installed Node was present
- Root cause: PATH in the subprocess spawned by Tauri didn't include `/opt/homebrew/bin`.
  Same issue with awk (`/usr/bin` missing from subprocess PATH caused `detect_model_size`
  to silently report 0 GB).
- Fix: added `export PATH="/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:$PATH"`
  to the top of `common.zsh` Section A so every sourced script gets a known-good PATH.
  Also added fallback lookup for npm at `/opt/homebrew/bin/npm` in `do_launch_traveller`.

**10. `vite: command not found` in Traveller AI launch**
- `npm run dev` inside `Traveller_AI/` failed because `node_modules` didn't exist
- Fix: `do_launch_traveller` now checks for `node_modules` and runs `npm install`
  automatically before `npm run dev` if the directory is missing.

**11. `-fa` flag wasn't updated in start-referee scripts**
- Earlier commit note said `-fa` → `-fa on` was applied "across all platforms" but it was
  only in `common.sh`. `start-referee.sh`, `start-referee.bat`, and the GGUF path in
  `mac/common.zsh:712` still had the bare flag.
- Fix: updated all 3 remaining locations to `-fa on`.

### Key architecture decisions (Herd)

**Rust orchestration, not zsh shell-out.** Herd spawns `mlx_lm.server` directly via
`tokio::process::Command`, owns the Child handle, streams stdout/stderr via Tauri events.
No `source common.zsh` in the loop. The shell scripts in `mac/` remain as reference and
fallback but are no longer the primary interface.

**Single AppState with `Arc<Mutex<Option<ServerHandle>>>`.** The ServerHandle wraps the
Child + ServerConfig + started_at. `start_server` takes the lock, checks the option is
None (refuses double-start), spawns, pipes streams, stores the handle. `stop_server`
takes the option, kills the child, awaits exit. `kill_on_drop(true)` on the Child so
the subprocess dies if Herd itself crashes.

**Log classification is content-based, not stream-based.** mlx_lm.server writes nearly
everything to stderr — warnings, HTTP access logs, INFO-level status. Marking all
stderr as ERR made a healthy server look broken. Herd's Server page classifies each log
line with regex on the message content: Traceback/CRITICAL/FATAL/HTTP-5xx/HTTP-4xx →
error, UserWarning/Warning/warnings.warn → warn, otherwise → info. Stream metadata is
preserved in the line object but not used for color.

**Doctor maps 1:1 to the journey checkpoints from the mapping-user-journeys skill**:
Hardware → Dependencies → Models → Server → Integrations. Each section has 2-3 checks.
The "journey" mental model from the skill transferred cleanly even though the skill
content itself was zsh-specific.

**Two-click inline delete confirmation replaces `window.confirm()`.** Tauri 2's WKWebView
blocks native confirm() dialogs. The inline pattern is both safer (impossible to
mis-click an expensive delete) and more consistent with the app's own styling.

**Inline `WebkitAppRegion` style replaces custom CSS class.** Tailwind v4's layer
ordering stripped the property when declared via `@layer components`. Inline styles
cast as `CSSProperties` survive reliably on WKWebView.

**Presets stored as JSON, not env files.** Herd uses
`~/Library/Application Support/com.herd.app/presets.json`. The legacy zsh scripts use
`mac/presets/*.env`. The two stores are independent for now — a future migration could
read the legacy format once and import into Herd's JSON.

**LaunchAgent plist embeds the bound preset name in an HTML comment** so Herd can detect
when the default preset has changed since install. The Settings page shows an orange
drift warning and tells the user to remove + reinstall. Cleaner than re-writing the
plist on every default-preset change.

### Phase progress (Herd)

Phase progress as of 2026-04-08. The Linux port has since shipped (see the
[README status table](../README.md#status)).

| Phase | Feature | Status |
|---|---|---|
| 1 | Scaffold + Dashboard + Sidebar + window drag | Done |
| 2 | Server spawn/kill + live log stream | Done |
| 3 | Models list + catalog + HF download with resume + delete | Done |
| 4a | Doctor with 5 journey-checkpoint sections | Done |
| 4b | Presets CRUD + launch + default + Server integration | Done |
| 5 | Settings + LaunchAgent + reset + about | Done |
| 6 | Linux port (llama.cpp + Vulkan via `InferenceEngine` trait) | Pending |

### Phase progress (Traveller AI desktop)

| Phase | Feature | Status |
|---|---|---|
| 1 | Tauri wrapper, custom overlay, RGBA icons, vite config | Done |
| 2 | Loose coupling with Herd (HerdBanner + launch_herd command) | Done |
| 3 | Provider abstraction — Cloud/Local toggle + optional fallback | Pending (existing `services/model-router.ts` already provides most of it) |
| 4 | Image generation — cloud + local providers, tool-use integration, session gallery | Pending (design round needed) |

### Key files added

**Herd:**
- `desktop/package.json`, `desktop/vite.config.ts`, `desktop/tsconfig.json`,
  `desktop/index.html`
- `desktop/src-tauri/Cargo.toml`, `tauri.conf.json`, `build.rs`,
  `capabilities/default.json`
- `desktop/src-tauri/src/main.rs`, `lib.rs`, `error.rs`, `state.rs`
- `desktop/src-tauri/src/commands/` — `mod.rs`, `system.rs`, `server.rs`, `models.rs`,
  `doctor.rs`, `presets.rs`, `settings.rs`
- `desktop/src-tauri/icons/` — 5 PNG/ICNS/ICO files generated from a Python stdlib PNG
  writer
- `desktop/src/` — `main.tsx`, `App.tsx`, `index.css`
- `desktop/src/api/tauri.ts` — typed IPC wrappers and event helpers
- `desktop/src/store/appStore.ts` — Zustand store (page, serverStatus, serverConfig,
  models, catalog, hfAuthed, download, logs, presets, defaultPresetId)
- `desktop/src/components/` — `Sidebar.tsx`, `HardwareCard.tsx`, `StatusHero.tsx`
- `desktop/src/pages/` — `Dashboard.tsx`, `Models.tsx`, `Server.tsx`, `Presets.tsx`,
  `Doctor.tsx`, `Settings.tsx`
- `desktop/wireframes.html` — the clickable HTML wireframes used during the design
  phase (6 screens + first-run toggle, sidebar nav, real data from the test run)

**Traveller AI desktop:**
- `Traveller_AI/src-tauri/Cargo.toml`, `tauri.conf.json`, `build.rs`,
  `capabilities/default.json`
- `Traveller_AI/src-tauri/src/main.rs`, `lib.rs`, `error.rs`
- `Traveller_AI/src-tauri/src/commands/herd.rs` — `check_herd_status`, `launch_herd`
- `Traveller_AI/src-tauri/icons/` — amber placeholder icons
- `Traveller_AI/src/components/herd/HerdBanner.tsx` — top-of-app banner + launch button
- `Traveller_AI/package.json` and `vite.config.ts` updated with Tauri deps and port 1421

### File locations (macOS)

- Herd settings: `~/Library/Application Support/com.herd.app/settings.json`
- Herd presets: `~/Library/Application Support/com.herd.app/presets.json`
- LaunchAgent: `~/Library/LaunchAgents/com.herd.app.plist` (label `com.herd.app`)
- LaunchAgent stdout/stderr: `/tmp/herd-server.log`, `/tmp/herd-server.err`
- Models: `~/models/` (shared with legacy zsh scripts)
- Venv: `~/traveller-referee-env/` (shared with legacy, legacy name)
- HF token: `~/.cache/huggingface/token` (written by `hf auth login`, read by Herd)
- Vite dev port (Herd): 1420
- Vite dev port (Traveller AI): 1421
- mlx_lm.server default: 8080
- Traveller AI (browser dev): 5173

---
