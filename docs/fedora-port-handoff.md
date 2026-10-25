# Fedora port: handoff to the Linux box

_Prepared 2026-10-25 on the Windows desktop. Delete this file once `fedora-port` is merged._

## Where things stand

Branch **`fedora-port`** sits on top of `main` (59ee800) and is **not merged**.

What it contains:
- **Herd (`desktop/`), Phase 6:**
  - `InferenceEngine` abstraction: MLX on macOS, llama.cpp everywhere else.
  - Linux hardware detection, including the GPU carve-out.
  - systemd user autostart (`herd-server.service`) and Linux Doctor checks.
  - GGUF models: quant-filtered and resumable downloads, and a delete that only removes the model's own files.
  - llama.cpp launch options.
  - Server lifecycle: Starting/Ready/Stopping states, a port check, and stop-on-quit.
  - Engine-aware UI.
- **`Linux-AMD/` TUI:**
  - Build dir fix.
  - Fedora deps: `vulkan-tools`, `spirv-headers-devel`, `openssl-devel`.
  - `ttm.pages_limit`-only kernel setup, checked against the value in effect.
  - VRAM+GTT memory sizing.
  - `--help` flag probing: `--load-mode none` or `--no-mmap`, and the right `-fa` form.
  - Logging that survives `set -e`.
  - systemd unit escaping and start limits.
  - Mac-parity features.
- **`mac/` TUI:** the same flag probe. The log helpers and 8 other normal-path aborts are fixed.
- **`Windows-Nvidia/start-referee.bat`:** the same flag probe (but see the open items below).
- **Docs:** `CLAUDE.md`, the agent docs and the skills were corrected against the code.

**Verified** on the Windows desktop and in WSL Ubuntu 26.04:
- `cargo check` and `cargo test`: 112 tests on Windows and 130 on Linux, with repeated parallel runs green.
- A simulated macOS cfg compile.
- `npm run build`, `bash -n` and `zsh -n`.
- Behaviour tests with fake llama.cpp binaries and stubbed macOS tools.
- Herd's systemd unit on real systemd 259.
- Every emitted llama.cpp flag checked against upstream source.
- Independent adversarial reviews.

**Not verified anywhere yet:**
- real Fedora on the Radeon 8060S (Vulkan, kernel parameters, reboot)
- a real llama.cpp run
- the Herd window on Linux
- anything on a real Mac

## 1. Get the branch onto the Z13

```bash
cd /run/media/cjosewski/DATA/_Repos/Llama-Manager
git status              # commit or stash anything local first
git fetch origin
git switch fedora-port  # creates the local branch tracking origin/fedora-port
```

The branch doesn't change `Linux-AMD/presets/traveller-70b.env` or `Linux-AMD/default-preset.env`.

## 2. Share the models folder with Herd

Herd reads `~/models`, while the TUI reads `Linux-AMD/models`. The decision was a symlink, with no Herd setting:

```bash
ls -ld ~/models   # if it already exists, move its contents into Linux-AMD/models and remove it
ln -s /run/media/cjosewski/DATA/_Repos/Llama-Manager/Linux-AMD/models ~/models
```

## 3. Shell TUI test (`Linux-AMD/`)

```bash
cd /run/media/cjosewski/DATA/_Repos/Llama-Manager/Linux-AMD
./llama-manager.sh      # then 1) Build / Setup
```

Setup now does the following:
- **Dependencies:** it reinstalls the dnf deps, because the flag file is now `.deps-installed-v3`. The list now includes `vulkan-tools`, `spirv-headers-devel` and `openssl-devel`.
- **Build:** it clones or fast-forwards llama.cpp master and builds it with Vulkan into `Linux-AMD/build/bin`. An old binary in `Linux-AMD/llama.cpp/build/bin` is still found as a fallback.
- **Kernel parameter:** it offers `ttm.pages_limit` via grubby (needs sudo) when the limit in effect is still the default. **Reboot afterwards.**
- **Parameters it no longer adds:** `amdgpu.sg_display=0`, `amdgpu.noretry=0` and `ttm.page_pool_size`. If an earlier run added them, Doctor warns and prints the `grubby --remove-args` command. Removing them is optional.

After the reboot:
1. **`7) Doctor`:** expect the Radeon 8060S (RADV GFX1151), driver `radv` (not `llvmpipe`), the TTM limit in effect reported as OK, and both binaries found.
2. **`./start-referee.sh`** (or `./start-referee.sh -m <file.gguf>`): check the log for the probed flags. A fresh master build should get `--load-mode none` and `-fa on`. Then run `curl http://127.0.0.1:8080/v1/models`.
3. **`./start-referee.sh --benchmark`:** a quick llama-bench run.
4. **`./start-referee.sh --stop`.**
5. Optional: **`10) Systemd Service`** → install, then run `systemctl --user status llama-server.service`.

Worth watching, because none of these were tested on hardware:
- the flag probe against your actual build
- the memory-pressure warning (its 10% PSI threshold is a guess)
- the port-in-use check when another user owns the port
- the systemd unit
- the `~/.bashrc` aliases block that Setup offers

## 4. Herd on Fedora

Install the toolchain. These are Tauri v2's official Fedora prerequisites, plus Rust and Node; every package name was checked against Fedora 43:

```bash
sudo dnf check-update
sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file \
  libappindicator-gtk3-devel librsvg2-devel libxdo-devel
sudo dnf group install c-development
sudo dnf install rustup nodejs nodejs-npm
rustup-init               # or: curl --proto '=https' --tlsv1.2 https://sh.rustup.rs -sSf | sh
```

Run Herd from the repo, so it finds `Linux-AMD/build/bin/llama-server` by itself:

```bash
cd /run/media/cjosewski/DATA/_Repos/Llama-Manager/desktop
npm ci                 # if it complains about optional deps: rm -rf node_modules && npm install
npm run tauri dev      # the first run compiles the Rust side (a few minutes)
```

What to check:
- **Dashboard:** Vulkan and the Radeon 8060S; memory shown as system RAM plus the GPU carve-out.
- **Doctor:** the Linux checks. These cover dnf, the Vulkan device (via `vulkaninfo` and `llama-server --list-devices`), RADV, the llama-server path and version, and `ttm.pages_limit`.
- **Models:** the GGUF catalog. Pick a quant, download it (downloads resume), then delete it (only the model's own files go).
- **Server:**
  - Start shows "Starting (loading model)", and Stop works during that phase.
  - It then reaches Ready, and the log lines are classified.
  - Quitting Herd stops the server.
- **Settings:**
  - the llama-server path and the Recommended flags toggle
  - autostart install, which writes `~/.config/systemd/user/herd-server.service` and warns if the TUI's `llama-server.service` is enabled, because both use port 8080

Herd keeps its settings in `~/.config/com.herd.app/` (`settings.json`, `presets.json`).

**If Doctor says llama-server was not found or was passed over:** Herd skips a build in a world-writable folder or in one owned by another user. An NTFS or exFAT DATA drive can report every folder as world-writable. In that case set **Settings → llama-server path** to `/run/media/cjosewski/DATA/_Repos/Llama-Manager/Linux-AMD/build/bin/llama-server`. An installed package (rpm or AppImage) needs that setting too, because it doesn't run from the repo.

**Packages:** `npm run tauri build` puts the deb, rpm and AppImage under `desktop/src-tauri/target/release/bundle/`.

## 5. Open items (known, not fixed)

- **The Windows TUI is largely non-functional.** This predates the branch.
  - `call common.bat :label` runs `common.bat` from line 1 with `:label` as `%1`, and `common.bat` starts with `goto :eof`. So its logging, detection, preset and launch calls do nothing, and `start-referee.bat` exits before it launches anything.
  - An April note claimed a rewrite with standalone `doctor.bat`, `presets.bat` and `inventory.bat`. Those files never existed, either in git or on the Windows disk.
- **mac TUI (low severity):**
  - `do_logs` can exit the menu over SSH when `logs/` holds hundreds of files.
  - Doctor can call a loaded LaunchAgent "not loaded" when `launchctl list` output is long.
  - Ctrl+C during the first-run `npm install` still closes the menu.
  - `trap - INT` doesn't restore an inherited "ignore" setting for Ctrl+C.
- **Both shell TUIs (low severity):** `load_env_file` drops a preset's last line when the file has no trailing newline.
- **Docs (low severity):**
  - A few lines still say `{platform}/presets`, but macOS resolves presets relative to the working directory.
  - Some Windows skill text describes code that can't currently run.
  - `CLAUDE.md` still describes Herd as macOS-only with Phase 6 pending. That is left for the merge.
- **Herd autostart (accepted):** systemd keeps restarting the unit if its failures are more than about 12 minutes apart.
- **macOS:** Herd's macOS code was only compile-simulated, and the mac TUI changes were only tested under zsh 5.9 in WSL with stubs.

## 6. Settled decisions and facts (don't re-open)

- **Models:** `~/models` is a symlink, and there is no Herd models-dir setting. All path and delete logic works through the symlink.
- **Scope:** everything from the review and the fact-check was approved and done, polish included.
- **User-approved changes:** the mac TUI changes (flag probe, ERR_EXIT fixes) and the `AMD_VULKAN_ICD` doc corrections.
- **llama.cpp flags:** upstream removed `--no-mmap` and `-mmp` on 2026-09-09. `--load-mode none` (`-lm none`) exists from b10105 onwards, so every launch path probes `--help`.
- **Vulkan build:** ggml-vulkan has needed `spirv-headers-devel` (SPIRV-Headers) since 2026-05.
- **Kernel parameters:** Strix Halo needs only `ttm.pages_limit`. `ttm.page_pool_size` is not a GTT limit, and `amdgpu.sg_display=0` and `amdgpu.noretry=0` are not recommended.
- **`AMD_VULKAN_ICD=RADV`:** it only matters when AMDVLK is installed, and it never decides GPU vs CPU.
- **Binary choice:** Herd prefers Llama-Manager's own build over `PATH`, because Fedora's distro `llama-server` is an old build (b5904/b6153).

## 7. Claude Code on the Linux box

- Claude's project memory doesn't travel, because it's stored per machine and per path. Start the new session in the repo and say: **"Read docs/fedora-port-handoff.md, save Appendix A as project memories, then walk me through sections 3 and 4."**
- The review and fact-check reports (`.omc/reviews/`) stay on the Windows box, untracked. Their conclusions are in this file and in the commit messages.
- Also left on the Windows box are the untracked `AGENTS.md`, `.agents/` and `.codex/`: a Codex-format mirror of the Claude setup, created 2026-10-25 at 04:11, origin unknown.

## Appendix A: memories to restore

1. **user: hardware.**
   - **Z13:** Ryzen AI MAX+ 395, Radeon 8060S (gfx1151), 128 GB unified LPDDR5X, Fedora (42 as of 2026-04), Vulkan/RADV. The repo lives on the DATA drive at `/run/media/cjosewski/DATA/_Repos/Llama-Manager`, and models in `Linux-AMD/models`, with `~/models` symlinked to it.
   - **Windows desktop:** dual NVIDIA (RTX 4070 Super 12 GB + RTX 5070 Ti 16 GB), rustup, and WSL Ubuntu as a Linux/zsh test bed.
   - **Mac:** M4 Max/Ultra, 128 GB unified, MLX.
2. **feedback: no execution before approval.** After presenting a plan, wait for an explicit "proceed" before touching files or running commands. Why: the user was frustrated when implementation started right after a plan was shown.
3. **project: fedora-port.**
   - **State:** see "Where things stand".
   - **Decisions:** see section 6.
   - **Next step:** sections 3 and 4 on the Z13, then the merge.
4. **project: history correction.** The April note about a Windows rewrite (standalone doctor/presets/inventory `.bat` files) is wrong; see section 5.
