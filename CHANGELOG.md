# Changelog

All notable changes to ion are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and ion uses
[Semantic Versioning](https://semver.org/) from its first release, v0.1.0.

## [Unreleased]

### Added

- When a server ion does not manage holds ion's port, its card on Home has
  **Use another port**. It opens the configuration ion would start, on Basics,
  with the Port field ready to change. Before, that card had no control, and
  another port could only be set by picking a model in Your models first.
- Each release has a `qualification.md` beside its installers. It lists every
  installer's SHA-256 and the smoke test result for exactly that file in each
  required environment: a clean Windows PC without developer tools or the
  VC++ runtime, a Windows standard account, a Windows administrator, Ubuntu
  GNOME, Fedora and macOS.

### Changed

- A model file counts as downloaded only when its content is what Hugging Face
  lists for it, where the listing names a hash of the content. Before, a file
  of the right size counted, so a changed or damaged file could be reported as
  up to date. The first download of a repo into a folder from an earlier
  version of ion reads the files already there once; later ones do not. A
  download with wrong bytes is discarded and never replaces the installed file.
- A newer version of a split GGUF replaces the installed one only when all its
  shards are downloaded and checked, and not while the model is in use. If ion
  or the computer stops during the change, ion puts the old version back, or
  finishes the new one, the next time it lists or starts the model.
- MLX downloads come from one fixed commit and resume, as GGUF downloads do. A
  newer version of an MLX model replaces the installed one only as a whole,
  once every file is downloaded and checked, and not while the model is in
  use. Before, files were written over the installed ones as they came, so an
  interrupted update broke a working model. An unfinished MLX download is
  listed under Your models, where it can be deleted; an unfinished update has
  its own row beside the installed version. ion does not start a model folder
  without a `config.json` or a weight file, or in the middle of an update.
- An MLX model folder in which an earlier version of ion left weight files of
  two versions is put right by the next download: the weight files that do
  not belong to the repository's set are kept aside as `.before-update`.
- After an update, an MLX model folder no longer holds weight files of the
  earlier version that `mlx_lm` would load with the new ones.
- When a download replaces a file that ion cannot confirm as its own, such as
  one you changed, ion keeps the old file beside the new one with
  `.before-update` added to its name, and the finished message names it with
  its size. ion never deletes such a file. Once this version of ion has checked
  a folder, a README or other small file you edit there stays in use as long as
  the repository does not change it. The first download into a folder from an
  earlier version may set a file you had already edited aside as
  `.before-update`. The first update of an MLX model from an earlier version
  keeps its old weights this way, once, because ion had no record of them.
  Delete them when you no longer need them.
- A download ends before it changes anything when the repository lists only
  some of the numbered files of a split GGUF, or two weights whose names differ
  only in upper and lower case and the disk cannot hold both. When a quant
  filter also matches a complete GGUF, ion downloads that one, and the finished
  message names the incomplete set it left out. On a Mac it also ends when the
  repository is no MLX model ion can run, or lacks some of its numbered weight
  files. Weight files with irregular numbers are accepted when the repository's
  index names exactly those files.
- On Linux, ion's windows have the desktop's own title bar and buttons, which
  follow the desktop's settings; ion no longer adds minimize, maximize and close
  buttons of its own. KDE draws them with the window decoration you chose. Under
  Wayland on GNOME, GTK draws the buttons the desktop's button layout names:
  Ubuntu's layout shows minimize, maximize and close, but GNOME's own default,
  as on Fedora Workstation, shows only Close. To get minimize and maximize
  there, turn them on under Titlebar Buttons in GNOME Tweaks, or set the
  `org.gnome.desktop.wm.preferences` key `button-layout`, for example to
  `appmenu:minimize,maximize,close`. GTK's title bar also follows the system's
  light or dark style; the page inside the window stays dark.
- Building ion from source needs Rust 1.92 or newer.
- The install guide explains why Ubuntu's App Center can show a greyed
  **Installed** button for ion's deb, and how to install or upgrade anyway.

### Fixed

- ion starts on a Windows PC without the Microsoft Visual C++ runtime. Before,
  ion needed that runtime's `MSVCP140.dll`, which the installer does not
  include: without it ion did not open, and the installer and uninstaller
  could not restore, end or remove the sign-in task.
- A download stops when Hugging Face sends more bytes than it lists for a GGUF
  file, instead of writing them all to disk.
- Deleting an MLX model also removes the small files ion downloaded with it when
  it can prove them unchanged. A file Hugging Face keeps in large storage, as
  many `tokenizer.json` files are, cannot be proven: ion offers it up to 10 MB
  and keeps it above that, and the folder then stays. When nothing is left in
  the folder, it goes too.
- Doctor no longer counts an unfinished download as a model.
- A repository whose file listing comes in several pages is read whole.
  Before, only the files on the first page were downloaded.
- Deleting a model removes only what the confirmation lists. It names every file
  it deletes (the numbered shards of one set as one entry) with their total
  size. For an ion download folder or an MLX model folder it also says what
  stays there, and offers, unticked, the small files that came with the model
  but may have been changed since (an MLX model's config and tokenizer files, or
  the README and license of a download from before ion recorded what it
  fetched). In a download folder that also holds another model's weights or
  partial download, those small files all stay. A README or other file edited
  after the download, the user's own files and subfolders, and other models'
  files stay. ion's own record of a download is not listed, and goes with the
  folder once nothing else is left in it. Deleting an MLX model no longer
  removes its whole folder, and a folder with a `config.json` but no
  `.safetensors` weights is no longer listed as a model. When the files change
  between the confirmation and the delete, ion deletes nothing and asks to
  review the delete again. A file whose name ends in `.ion-llm-delete` is no
  longer replaced by a delete.
- A model cannot be deleted while a running server uses it as a draft model or
  as another extra file: a vision projector, extra shards, a LoRA adapter, a
  control vector, or `mlx_lm.server`'s draft model or adapter. Before, ion knew
  only the main model of its own server. That server's files are the ones it was
  started with, through `LLAMA_ARG_*` variables too, also after Settings
  change. For a server ion did not start, the check read no command line and so
  never found its model, not even the main one; now it does, also for
  `mlx_lm.server` started through its installed script. An MLX model folder is
  protected while a server uses a weight at its top level. Presets, the
  auto-start preset included, and Settings that name the model in their Extra
  arguments are named before the delete.
- Two sets of GGUF shards in one folder with the same base name but different
  shard counts are two models: a server that uses one no longer blocks deleting
  the other. A partial download of a set in use is now protected with it.
- On Windows, a port in one of Windows' excluded port ranges is refused before
  the start, by Home's launch check, by Start and by the sign-in launcher,
  which logs why it stopped. The message gives the PowerShell command that
  lists the ranges (`netsh int ipv4 show excludedportrange protocol=tcp`, or
  `ipv6` for an IPv6 host). Before, ion treated such a port as free, and
  llama-server then failed to start on it.
- On Linux, **Copy API key** writes through the window's own GTK clipboard
  instead of the clipboard plugin, which on GNOME under Wayland did not reach
  other apps. A copy that cannot start within 5 seconds is cancelled and
  never reaches the clipboard later. One that started but did not finish in
  time says it could not be confirmed, and asks to paste to check.
- On Linux, auto-start **Install** creates missing folders such as
  `~/.config/systemd/user` without group write, so Ubuntu's umask no longer
  makes it refuse a folder it has just created. A folder that already exists
  and that other users can write to, for example one an earlier version
  created, is still refused; the message now gives the `chmod go-w` command
  that fixes it.
- On Linux, ion finds a `llama-server` in `~/.local/bin` also when it is
  started from the applications menu or at sign-in, whose `PATH` lacks that
  folder. When `PATH` has no `~/.local/bin`, ion looks there after its known
  build trees and before `PATH`, as a login shell does; otherwise `PATH`'s
  order decides.
- ion reports a server as stopped only once it has seen its process end. Before,
  when waiting for the process or ending it failed, ion said the server had
  stopped and let another one start, although the first could still hold the
  port and the GPU memory. Now the status bar says that the stop is not
  confirmed, and Home says why, with the process id. ion keeps checking and
  starts no other server until the process has ended, and **Stop** tries again
  each time.
- The Windows installer and uninstaller look at the registered sign-in task
  before they stop, remove or restore it, and change it only when it is the one
  ion installed. A task under ion's name that somebody changed, or that cannot
  be read, stays as it is, and the installer's details say what to do. Before,
  they went by ion's saved files alone. The uninstallers of v0.1.0 and v0.2.0,
  which run first in an upgrade from those versions, still do.
- **Settings → Auto-start on login** says when the task under ion's name is not
  the one ion installed, or when it is gone from Task Scheduler although ion
  had installed it, and how to fix it. Before, the first showed an error and
  a section that kept loading, and the second looked as if auto-start had
  never been installed. After a failed status read it offers **Refresh status**.
- Deleting a preset no longer leaves auto-start pointing at nothing. When the
  installed auto-start starts that preset, ion asks what it should do instead:
  start another preset (the default is offered first) or be removed. **Clear
  all presets** offers to remove it. ion changes auto-start first and keeps the
  presets when that fails, for example a re-bind while its server runs. When
  the deleted preset was the default, the chosen one becomes the default. If
  ion cannot tell what auto-start starts, for example because somebody changed
  the task or service to run a script, it says so before it deletes. When
  auto-start is no longer installed but ion still has a record for that preset,
  ion clears the record first, without asking, so that a later install over
  this version does not bring it back.
- **Settings → Auto-start on login** says when auto-start is bound to a preset
  that no longer exists, which made every sign-in start fail, and offers
  **Re-bind to default** and **Remove**. This also covers a presets file chosen
  in Settings → Paths that lacks the preset.

## [0.2.0] - 2026-12-20

### Changed

- The product name is now written "ion", lowercase, including the window
  title, the installed app's name and the Windows machine policy folder
  (`%ProgramFiles%\ion`). The Windows sign-in task is now named
  "ion Server (<user>)"; a task an older install created as
  "Ion Server (<user>)" keeps working, installs, upgrades and uninstalls find
  it, and installing or re-binding auto-start registers it again under the
  new name. Some names keep the capital for now: the Linux auto-start unit's
  description, the macOS machine policy folder
  (`/Library/Application Support/Ion`) and the MLX engine's exit message when
  ion's process group changes.
- A new app icon with a transparent background. The Windows installer makes the
  taskbar show it right away.
- A new layout in which no page scrolls. A status bar across the top is the
  one place that states the server's status, with the hardware line at its
  right end; an icon rail (Home, Doctor, Settings) replaces the sidebar. Only
  the model list and the server log scroll, each inside its own box with a
  scroll bar that is always in view.
- Home has three panes with movable dividers: the server panel with the server
  log under it, and **Your models** down the whole right side. ion remembers
  the divider positions, and double-clicking a divider resets it. The log can be
  dragged up to the bottom of the **Runtime** tab's fields, and collapses to its
  header bar. In a low window it makes room for the open tab or the download
  form, down to its header bar, then returns to the height it was set to.
- Selecting a model or preset row loads it into the server panel, where its
  settings are edited in place; the separate **Options** and **Edit** are
  gone. The panel's tabs are Basics, Runtime, Generation, Placement (not on
  MLX), Fit check and, for the running server, Live. Fit check shows one
  panel at a time with a **Panel n of N** picker, launch policy controls show
  one row at a time, and stop strings one string at a time.
- A one-line notice slot above the tabs shows the most urgent notice, with a
  **Notice n of N** picker for the rest.
- Two save buttons replace Save Preset's name matching: on a preset,
  **Save to "name"** updates it and **Save as new…** creates another; on a
  model, **Save as preset…**. Saving works while a server runs and applies
  at the next start.
- Selecting another row while the panel has unsaved changes asks first, in
  the panel: **Save**, **Discard** or **Cancel**.
- Each row has a **⋯** menu, also opened by right-clicking the row: **Delete
  model…** and **Show in folder** for a model; **Rename**, **Delete preset**
  and **Set as auto-start default** for a preset; **Delete partial download**
  for an incomplete download. **Check fit again** appears only where a
  retry means something. **Set as auto-start default** on a model saves its
  current settings as a "model · auto-start" preset and binds that.
- Deleting a model asks in the server panel. When presets use the model, the
  question names them and needs two steps: **Continue…**, then **Delete
  model and break n presets**, which is disabled for a moment after it
  appears so one gesture cannot answer both.
- **+ Download** opens the download form in the server panel. Download
  progress is pinned at the top of Your models, so it stays in view after
  the form closes. **+ Download** is disabled while the panel waits for an
  answer to a question.
- Doctor shows a summary strip and one column per checkpoint, plus a System
  column; long lists show a page at a time.
- Settings shows one section at a time beside a section list: Server
  defaults, Auto-start on login, Paths, Hugging Face, Reset and About.
  Auto-start names the bound preset by its current name after a rename.
- ion opens at 1320 × 740, and maximizes on a screen whose work area is
  smaller. The window cannot shrink below 1100 × 696. Under 978
  pixels of height the pages close up, so that everything still fits.
- Install registers auto-start without starting the server. It first starts at
  the next sign-in, and the result says so.
- The Windows task and the Linux unit no longer restart the server natively.
  The launcher restarts a crashed auto-start server on every platform: at most
  3 restarts, 60 seconds apart, with the count reset after 600 seconds of
  running, and never after exit codes 0, 2, 4, 5, 6 or 7.
- Choosing a new auto-start default re-binds an installed auto-start. If it
  cannot, for example while the server runs, the default is saved and a note
  says auto-start still launches the previous default; Settings' warning then
  offers **Re-bind to default**. A re-bind never registers a task or service
  that is not installed.
- On Windows and macOS, the auto-start badge reads **failed (exit N)** when
  the launcher's last run failed and it is not running, for example after
  recovery used up its restarts. The launcher logs when recovery stops. The
  badge and the macOS re-bind (which first unloads an idle LaunchAgent) are
  implemented and unit-tested; native acceptance on Windows and macOS is
  pending.
- MLX starts with `python -m mlx_lm server`, the form mlx-lm now asks for, so
  ion needs mlx-lm 0.22.4 or later. An MLX engine that v0.1.0 started is still
  recognized.

### Added

- Settings → Auto-start has **Restart the server after a crash**
  (`autostart_recovery`). It is off for a new install. A v0.1.0 task or unit
  still asks its scheduler to restart it and is shown with recovery on; it
  keeps working. Whether the Windows Task Scheduler honours that restart after
  a non-zero exit is unverified; turning the setting off and on once moves it
  to the launcher's recovery. Changing the setting rewrites the task or unit
  and is refused while the auto-start server runs, so stop it first.
- The deb and rpm install AppStream metainfo, so that software centres such as
  Ubuntu's App Center and GNOME Software can list ion.

### Fixed

- On Linux under Wayland, ion's windows have minimize, maximize and close
  buttons that can always be seen. With some KDE window decorations the title
  bar showed only its title.
- Doctor on Linux no longer lists a display adapter that is not a PCI device,
  such as a DisplayLink dock, as an unknown GPU.
- The message for a port in use no longer guesses that ion's own auto-start
  holds it: it says another program does, and names ion's auto-start only as a
  possibility.

### Security

- On Linux and macOS, ion's settings, presets and logs are readable only by
  their owner (mode 600). Logs an older version left readable are tightened
  when ion opens its logs, and the settings and presets files at their next
  save.

## [0.1.0] - 2026-12-13

The first release. It summarizes the work since the first public commit.

Herd was renamed ion on 2026-12-14 (before the first public release). The
launch policy surface version became 4 to mark the provider-visible names
the rename changed; version 4 adds no rule.

### Added

- Herd, a Tauri 2 desktop app (`desktop/`) that manages local llama.cpp and
  MLX inference servers on Windows (NVIDIA CUDA), Linux (AMD Vulkan) and macOS
  (Apple Silicon MLX), with Home, Doctor and Settings pages.
- Hardware detection, Hugging Face model downloads with resume and
  cancellation, saved setups (presets) and a pop-out server log.
- Windows support: process containment with Job Objects, an engine API key,
  the windowless `--serve-preset` launcher, a per-user sign-in task and a
  per-user NSIS installer configuration.
- An owner-only engine API key on Linux too, which Herd creates at the first
  start and passes to every llama-server it starts.
- A launch policy extension surface: advisors, admission checks, runtime
  watches, extra controls and commands, with setup checks before every start.
- Advanced llama.cpp launch and sampling controls on Home.
- A shared `herd-core` crate without Tauri, a `herd-daemon` package that
  does not serve yet, structured JSON logging, and cross-process locks on the
  settings and preset files.
- Hosted CI on Windows, Linux and macOS runners.
- Repository baseline (SDD-02 MS-1): CI on pinned runner images
  (`ubuntu-22.04`, `windows-2025`, `macos-26`) with a formatting check; a
  dependency policy (`desktop/deny.toml`) checked by `cargo deny` and
  `npm audit` on runtime packages in a separate "Dependency policy" CI job;
  a root `rust-toolchain.toml` that selects Rust 1.89.0, the version CI uses;
  a root `LICENSE`; `THIRD-PARTY-NOTICES.md` generated by `scripts/notices`,
  which reads the vendored llama.cpp pin from its `provenance.json`; license,
  repository and homepage fields in the manifests; and this changelog.
- Packaging and release (SDD-02 MS-4): bundle metadata; the license page in
  the NSIS installer and the dmg, and `THIRD-PARTY-NOTICES.md` in all four
  packages (the deb and rpm carry no license file); per-OS targets (NSIS per
  user on Windows, an ad-hoc signed Apple Silicon dmg, deb and rpm); NSIS
  hooks that remove Herd's Windows sign-in task on uninstall and restore it
  on the next install into the same folder; `.github/workflows/release.yml`,
  which builds a draft release with `SHA256SUMS.txt` from a `v*` tag on a
  green `main`; and a CI check that the version fields agree.
- User documents: `docs/install.md`, `docs/configuration.md`, `SECURITY.md`,
  and the smoke-test checklists in `docs/gates/P5-04/`.

### Changed

- The project, formerly Llama Manager, is now Herd. The legacy shell TUIs in
  `mac/`, `Linux-AMD/` and `Windows-Nvidia/` remain for reference only.
- The VS Code workspace file is now `aia-herd.code-workspace` and names only
  this repository.
- The Rust code is formatted with `cargo fmt`, and the minimum Rust version is
  1.89.
- Linux no longer searches `~/Llama-Manager` for llama-server; the
  folders above Herd's executable and working directory are still searched,
  and Doctor names such a binary's source "legacy build tree". Setup hints
  point at `docs/install.md` instead of the legacy shell scripts (SDD-02 FR-8).
- MLX's default Python environment is `~/.herd/mlx-venv`; Herd uses the
  legacy `~/traveller-referee-env` while it is the only one with `bin/python`
  (SDD-02 FR-8).
- The version is set once, in `[workspace.package]` of `desktop/Cargo.toml`;
  `tauri.conf.json` no longer sets its own.
- The README says the engine, not Herd, serves the API on port 8080, and
  gives the install and security summaries.

### Removed

- The Tauri shell plugin (`tauri-plugin-shell`, `@tauri-apps/plugin-shell`)
  and its `shell:allow-open` permission (SDD-02 FR-6). **Open chat** opens the
  browser through a backend command that accepts only `https://huggingface.co/`
  pages and loopback `http://` addresses. A server bound to a specific LAN
  address is not opened; Home's card shows its address to open in a browser.

### Fixed

- A Hugging Face 401 without an error code, to a request that sent a token,
  is checked once against `/api/whoami-v2`. When that also answers 401, Herd
  says the token was refused (`dependency.missing`) instead of "not found,
  private or gated", because the Hub stopped sending its invalid-credentials
  message on 2026-12-12 (SDD-02 D-02.7).

### Security

- The webview runs under a Content Security Policy (SDD-02 C-6) in release
  builds, and under a development policy that also allows the Vite dev server
  on port 1420 for `tauri dev`.
- `plist` 1.10.5 replaces 1.8.0 on macOS, so `quick-xml` 0.38.4 and its
  advisories RUSTSEC-2026-0194 and RUSTSEC-2026-0195 leave the lock file.
