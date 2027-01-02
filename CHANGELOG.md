# Changelog

All notable changes to ion are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and ion uses
[Semantic Versioning](https://semver.org/) from its first release, v0.1.0.

## [Unreleased]

### Added

- On Linux, ion also finds a llama-server in its own engines folder,
  `~/.local/share/com.ion-llm.app/engines/llama.cpp/b<number>…/`, before the
  other places it searches.
- On Linux, ion reads NVIDIA cards with `nvidia-smi`, also in WSL2: Doctor names
  each model and gives the cards' memory. Serving on NVIDIA cards is still not
  supported on Linux.

### Fixed

- On Linux, a diagnostic program that hangs in a broken graphics driver no longer
  stops ion's memory display and Doctor until ion is restarted.
- One NVIDIA card that cannot report a value no longer hides the other cards.

## [0.4.0] - 2027-01-02

This release lets clients send pictures to models that can look at them, brings
more of llama.cpp's options to Home, limits which web pages can read a server's
answers, and asks before a model or a client may act on this computer. The main
changes:

- Other web pages can no longer read a server's answers unless you allow them.
- With llama.cpp, a setup can name its model's picture file, so that clients can
  send pictures. ion offers that file with the download of a model.
- Also for llama.cpp, Home has fields for the name clients see, for a model's
  thinking, and for faster answers that repeat text.
- ion asks before it starts a setup with engine options that let a model or a
  client act on this computer.
- A monitoring tool can read a llama-server's usage figures, and a guide says how
  to use Claude Code and Codex CLI with a local model.
- The answer to a start or a save stays with the row it belongs to.

### Before you update

- **Setups with options that act on this computer** need your confirmation once.
  Until then such a setup is **not started at sign-in**. The options are
  llama-server's `--tools`, `--agent`, `--mcp-servers-config` and the others
  listed under Security, and mlx-lm's `--trust-remote-code`. **Settings →
  Auto-start on login** names the setup auto-start uses when it needs one: choose
  it on Home, press **Start server** and confirm. See
  [Setups that need an answer first](docs/windows-autostart.md#setups-that-need-an-answer-first).
- **Chat clients that run in a web browser**, and desktop apps and extensions that
  name an address of their own, may get no answers until you allow them once and
  start the server again. **Open chat** and command-line clients at `127.0.0.1` or
  `localhost` work as before. The last entry under Security says what to enter.
- **Going back to an earlier version loses the new options.** Go back to v0.3.1 on
  macOS and Linux, and to v0.3.0 on Windows, where v0.3.1 was not released. First
  close ion and copy `presets.json`. The earlier version starts your presets
  without their Model name, Thinking, Thinking limit, Repeated text and Picture
  file, at sign-in too, and says nothing about it. The first time you start a
  server from Home there, save, change or delete a preset, or choose another
  default, it also removes these values from every preset and from the options
  last used with each model. It does not limit which web pages may read a
  server's answers, does not ask about options that act on this computer, and
  ignores **Usage figures**. On a Mac, do not go back further than v0.3.1:
  v0.3.0 and earlier have the problem that v0.3.1 fixes.

### Added

- **Picture file** on Basics in Home's server panel (llama.cpp): the second file
  (multimodal projector) of a model that can look at pictures, so that clients can
  send them. The list has the files ion found near the model; ion never chooses
  one by itself. Home marks the models that have such a file with **Vision**, ion
  checks the file before a start, and Doctor names the presets whose file is
  missing or refused. See [Picture file](docs/configuration.md#picture-file).
- A download of one quant of a GGUF model offers the picture file when the
  repository has one for it: with its size, before anything starts, and also later
  for a model that is already there. Downloading it does not turn pictures on.
  See [Downloading the picture file](docs/configuration.md#downloading-the-picture-file).
- Deleting the last model of a folder that ion downloaded also offers the picture
  file ion downloaded there, with its size. It stays unless you tick it, and the
  question names the presets, Extra arguments and auto-start that use it. See
  [Deleting the picture file](docs/configuration.md#deleting-the-picture-file).
- **Model name** on Basics (llama.cpp): the name clients see for the model. Left
  blank, they see the model file's path, as before.
- **Thinking** and **Thinking limit (tokens)** on Generation (llama.cpp): turn a
  model's thinking on or off, and limit how long it thinks. Left blank, nothing
  changes.
- **Repeated text** on Runtime (llama.cpp), in place of the unavailable Draft
  model row: can speed up answers that repeat text of the conversation, such as
  code copied with one change. While other requests repeat text, the remaining
  answers can be slower, by up to half. It takes some more memory. Left blank,
  nothing changes. See
  [Repeated text](docs/configuration.md#repeated-text).
- **Settings → Server defaults → Allowed web pages** names the web pages that may
  read a server's answers; the last entry under Security says who needs it.
- **Settings → Server defaults → Usage figures** lets a monitoring tool such as
  Prometheus read how much a llama-server is used and how fast it answers, at
  `/metrics` and with the API key (`--metrics`). Off by default; not on MLX. See
  [Usage figures for monitoring tools](docs/configuration.md#usage-figures-for-monitoring-tools).
- A guide to using Claude Code and Codex CLI with a server ion starts, with the
  settings that worked and their limits; llama.cpp only. See
  [Claude Code and Codex CLI with a local model](docs/configuration.md#claude-code-and-codex-cli-with-a-local-model).

### Changed

- In Home's server panel, Host and Port on Basics are laid out like the fields
  below them: one line each, with a help button.
- Once complete, a picture file with `mmproj` further in its name, such as
  `Model.mmproj-f16.gguf`, is no longer listed as a model, as `mmproj-….gguf`
  never was: no engine can start it. ion therefore no longer offers to delete it
  on its own; one that ion downloaded can go with the last model of its folder. A
  quant that only such files match is refused; a blank quant filter still
  downloads every file.
- ion's log names the version in the line that says that ion, or the launcher
  behind auto-start, started.
- For the memory figures, ion no longer reads details of every running program
  every few seconds. On Windows it reads your user name and account ID itself,
  no longer through a hidden PowerShell.

### Fixed

- In the server panel, the answer to a start or a save stays with the row you
  clicked, also when you choose another row before it comes, or choose another and
  then come back. "Auto-Start Default Saved" no longer shows on another row, and
  when the start or save did not happen, the panel says so and names its row.
  Before, a failure or a question about network access could go missing. "Not
  saved" also no longer goes missing while a server is being started or stopped.
- A row you choose while a server starts stays chosen when that start succeeds.
- **Set as auto-start default** in a row's menu, chosen while ion is still saving,
  now says that the default was not set. Before, nothing happened and nothing was
  said.
- In a build with a launch policy extension, a decision action that comes to its
  end after you chose another row, or dropped the edit it was made for, no longer
  changes or asks about another configuration. The panel says what was not done.
- Basics no longer cuts off its last fields. A launch policy's long message
  about the model, Host or Port, or the warning that Start reads a saved Extra
  arguments value differently, could push them out of the server panel. Each now
  takes one line; point at it, or move to it with the Tab key, to read all of it.
- A server whose model name looks like an option, such as `--alias -m`, no
  longer hides its model file from the check that keeps a model in use from
  being deleted.

### Security

- ion asks before it starts or saves a setup with engine options that let a
  model or a client run programs, change or read files, reach other servers or
  open this computer to others: llama-server's `--tools`, `--agent`,
  `--mcp-servers-config`, `--mcp-servers-json`, `--ui-mcp-proxy`, `--connect`,
  `--media-path`, `--path` and `--slot-save-path`, and mlx-lm's
  `--trust-remote-code`. Before, Extra arguments, a variable or a `config.ini`
  turned them on without a word. The answer is saved with the setup and asked for
  again when the setup would allow more, or when its host or its MCP servers
  change. **Settings → Server defaults** says beside **Extra arguments** when they
  turn such an option on for every setup. See
  [Options that act on this computer](docs/configuration.md#options-that-act-on-this-computer).
- The JSON of `--mcp-servers-json` and the code of `--connect-code`, which can
  hold keys, no longer show in the launch arguments on Home.
- Other web pages can no longer read a server's answers. Both engines let any
  page open in your browser read them unless told otherwise, and MLX has no API
  key that would stop one. ion now names the server's own address as the only
  one (`--allowed-origins` for MLX, `--cors-origins` for llama-server) whenever
  it starts a server, at sign-in too. **Open chat** works as before, and so does
  a client that calls the server at `127.0.0.1` or `localhost` and sends no
  `Origin`, as command-line clients do. These must be allowed once, and the
  server started again:
  - A chat client that runs in the browser from another address, also from
    another port on this computer. Name its address, for example
    `http://localhost:3000`, in the new **Settings → Server defaults → Allowed
    web pages**.
  - A desktop app or an extension that sends an `Origin` of its own, such as
    `app://…` or `tauri://localhost`. Settings takes only `http` and `https`
    addresses, so give the engine's option in Extra arguments.
  - With llama-server b12311 and later, a client whose requests arrive on a
    loopback address (`127.0.0.1`) under another name, such as the computer's
    own name or that of a reverse proxy. In Settings, name the address the
    client opens, for example `http://<that name>:8080`, or
    `https://<that name>` for a proxy with HTTPS on its usual port.

  A llama-server before b12963, so also the recommended b12110, takes only one
  address: with more, none of the pages can read the answers. While your own
  arguments, variables or `config.ini` turn on llama-server's tools or MCP
  servers, ion does not pass on the addresses in Settings; only the engine's
  option in Extra arguments then allows a page.
  If you already give that option, nothing changes. An mlx-lm before 0.31.2 or a
  llama-server before b10010 does not have it; it starts as before, and the log
  says that web pages are not limited. See
  [Web pages that may read the answers](docs/configuration.md#web-pages-that-may-read-the-answers).

## [0.3.1] - 2026-12-29

A security fix for ion on macOS. **If you use ion on a Mac, install this version
and start your server again.** On Windows and Linux nothing changes: ion runs
llama.cpp there, not MLX.

### Security

- A request to the MLX server can no longer make it download a model. The
  server loads whatever model a request names. In v0.3.0 and earlier it
  downloaded one that was not on the disk, and with mlx-lm before 0.32, which
  includes the recommended 0.31.2, a model can run Python code of its own as it
  loads. A program on the Mac could use that, and so could a web page where the
  browser lets it send the request. Other computers could not reach it directly,
  because ion never lets the MLX server listen beyond the Mac; a port you forward
  yourself is the exception. ion now starts the server without
  downloads (`HF_HUB_OFFLINE=1`), at sign-in too. A server that is already
  running gets this when it is started again.
  - A client that names another model now gets an error unless that model is on
    the disk. Download it in ion, then give the client its folder.
  - A `--draft-model` in Extra arguments must be a folder, or be in the Hugging
    Face cache already. With `--trust-remote-code`, so must tokenizer code that
    a model takes from another repository.
  - A model that is already on the disk is still loaded when a request names it,
    and its Python code can still run with mlx-lm before 0.32, or with any
    version under `--trust-remote-code`. Keep only model folders whose source
    you trust.

  See [MLX runs without downloads](docs/configuration.md#mlx-runs-without-downloads)
  and [SECURITY.md](SECURITY.md).

## [0.3.0] - 2026-12-28

This release makes downloads, deletes, server starts and auto-start more
reliable. The main changes:

- Downloads are checked against the hashes Hugging Face lists, and a new
  version replaces an installed MLX model or split GGUF only as a whole.
- An interrupted MLX download continues where it stopped.
- Deleting a model removes only the files its confirmation lists, and a model
  a running server uses cannot be deleted.
- When ion cannot confirm that a server is ready or has stopped, it says so and
  lets you try again.
- ion starts on a Windows PC without the Microsoft Visual C++ runtime. Its
  installer now checks the registered sign-in task and changes only the one ion
  installed; an upgrade from v0.1.0 or v0.2.0 still runs the old uninstaller
  first.
- Deleting the preset that auto-start uses asks what auto-start should do.
- On Linux, **Copy API key**, auto-start **Install** and the search for
  `llama-server` change to fix three problems found on Ubuntu.

Before going back to v0.2.0, remove auto-start on Linux and stop MLX servers on
a Mac; the entries on the "ion" spelling under Changed say why.

### Added

- When a server ion does not manage holds ion's port, its card on Home has
  **Use another port**. It opens the configuration ion would start, on Basics,
  with the Port field ready to change. Before, that card had no control, and
  another port could only be set by picking a model in Your models first.
- On Linux, a PC with an NVIDIA GPU and no AMD GPU, such as a laptop with
  Intel graphics and an NVIDIA GPU, shows one orange line in the status bar
  and a **GPU support** warning in Doctor's Hardware column: "NVIDIA GPUs are
  not supported on Linux yet; ion for Linux supports AMD GPUs". Doctor adds
  that ion for Linux is tested only on AMD GPUs through Vulkan, and that a
  Vulkan build of llama.cpp may run but ion does not test it. ion reads each
  GPU's vendor from `/sys/class/drm` or from `vulkaninfo`; when neither gives
  the NVIDIA GPU's vendor, no notice shows.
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
- MLX downloads come from one fixed commit and resume, as GGUF downloads do. A
  newer version of an MLX model replaces the installed one only as a whole,
  once every file is downloaded and checked, and not while the model is in
  use. Before, files were written over the installed ones as they came, so an
  interrupted update broke a working model. An unfinished MLX download is
  listed under Your models, where it can be deleted; an unfinished update has
  its own row beside the installed version. ion does not start a model folder
  without a `config.json` or a weight file, or in the middle of an update.
- A newer version of a split GGUF replaces the installed one only when all its
  shards are downloaded and checked, and not while the model is in use.
- If ion or the computer stops while a new version of an MLX model or a split
  GGUF replaces the old one, ion puts the old version back, or finishes the new
  one, the next time it lists or starts the model.
- When a download replaces a file that ion cannot confirm as its own, such as
  one you changed, ion keeps the old file beside the new one with
  `.before-update` added to its name, and the finished message names it with
  its size. ion never deletes such a file; delete it when you no longer need
  it. Once this version of ion has checked a folder, a README or other small
  file you edit there stays in use as long as the repository does not change
  it. The first download into a folder from an earlier version may set a file
  you had already edited aside as `.before-update`.
- The first update of an MLX model from an earlier version of ion keeps its old
  weights as `.before-update` files, once, because ion had no record of them.
  Until you delete them they take up disk space beside the new ones.
- An MLX update leaves no weight files of the earlier version that `mlx_lm`
  would load with the new ones. A folder in which an earlier version of ion
  left weight files of two versions is put right by the next download: the
  weight files that do not belong to the repository's set are kept aside as
  `.before-update`.
- A download ends before it changes anything when the repository lists only
  some of the numbered files of a split GGUF, or two weights whose names differ
  only in upper and lower case and the disk cannot hold both. When a quant
  filter also matches a complete GGUF, ion downloads that one, and the finished
  message names the incomplete set it left out. On a Mac it also ends when the
  repository is no MLX model ion can run, or lacks some of its numbered weight
  files. Weight files with irregular numbers are accepted when the repository's
  index names exactly those files.
- The installers have a "v" before the version in their names, for example
  `ion_v0.3.0_x64-setup.exe` and `ion-llm_v0.3.0_amd64.deb`. The version ion
  and the packages report has none. A script that downloads an installer by its
  name needs the new one.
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
- The Windows setup file and its uninstaller show the ion icon instead of the
  generic installer icon.
- The Windows installer and uninstaller find and close a running ion through
  Windows' Restart Manager, and count only the copy in the install folder.
  Before, they ended every running `ion-llm.exe` of the user. The uninstallers
  of v0.1.0 and v0.2.0, which run first in an upgrade from those versions,
  still do. When the installer may not close ion, for example because ion runs
  as administrator, it stops and tells you to close ion and try again.
- On Linux, the auto-start unit ion writes is now described in lowercase, as
  "ion preset launcher". A unit an earlier version of ion installed stays
  recognized as ion's. It keeps its "Ion preset launcher" description until
  ion re-binds the service, for example for a new auto-start default, or it
  is removed and installed again. v0.2.0 does not accept the new unit and
  reports its binding as invalid, so remove auto-start before going back to
  v0.2.0.
- On a Mac, the message an MLX engine prints when its parent or process group
  changed before startup now begins with "ion", lowercase. v0.2.0 does not
  recognize an MLX server that this version started, so it would not protect
  that server's model from being deleted: stop MLX servers before going back
  to v0.2.0.
- The server log that ion keeps for windows opened during a run, such as
  **Pop out**, holds at most 1 MiB of text as well as at most 500 lines, and
  drops the oldest lines first. Before, only the number of lines was limited.
  A single line of ion's own longer than 32 KiB is cut, ending in
  `… [cut by ion]`.
- The install guide explains why Ubuntu's App Center can show a greyed
  **Installed** button for ion's deb, and how to install or upgrade anyway.
- Building ion from source needs Rust 1.92 or newer.

### Fixed

- ion starts on a Windows PC without the Microsoft Visual C++ runtime. Before,
  ion needed that runtime's `MSVCP140.dll`, which the installer does not
  include: without it ion did not open.
- Deleting a model removes only what the confirmation lists. Before, deleting
  an MLX model removed its whole folder, your own files included, and deleting
  a GGUF model could remove a README you had edited. The confirmation names
  every file it deletes (the numbered shards of one set as one entry) with
  their total size; small files ion downloaded with the model are among them
  when ion can prove them unchanged. For an ion download folder or an MLX model
  folder it also says what stays there, and offers, unticked, small files that
  came with the model but that ion cannot prove unchanged: an MLX model's
  config and tokenizer files, or the README and license of a download from
  before ion recorded what it fetched. In an MLX model folder, a tokenizer file
  that Hugging Face keeps in large storage, as many `tokenizer.json` files are,
  can never be proven: it is offered up to 10 MB, and above that it stays, and
  the folder with it. In a download folder that also holds another model's
  weights or partial download, all these small files stay. Other files edited
  after the download, your own files and subfolders, and other models' files
  stay too. ion's own record of the download is not listed; it goes with the
  folder once nothing else is left in it.
- ion checks a delete again right before it runs. When the files changed after
  the confirmation opened, or what uses the model did (which presets load it
  and whether one of them is the default, Settings' Extra arguments,
  auto-start, or a running server), ion deletes nothing, and Home shows the
  confirmation again, saying that it changed and what uses the model now. When
  a server started using the model, the confirmation names the server and offers
  only **Cancel**. Before, a preset or Settings entry added after the
  confirmation opened was broken without being named. Renaming a preset alone
  does not ask again.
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
- A folder with a `config.json` but no `.safetensors` weights is no longer
  listed as a model, and Doctor no longer counts an unfinished download as one.
- A file whose name ends in `.ion-llm-delete` is no longer replaced by a delete.
- ion reports a server as stopped only once it has seen its process end. Before,
  when waiting for the process or ending it failed, ion said the server had
  stopped and let another one start, although the first could still hold the
  port and the GPU memory. Now the status bar says that the stop is not
  confirmed, and Home says why, with the process id. ion keeps checking and
  starts no other server until the process has ended, and **Stop** tries again
  each time. On Windows, a rare error while waiting for the engine no longer
  crashes the sign-in launcher.
- When a starting server's readiness checks end without an answer, after 30
  minutes or because ion could not set up its check, Home and the status bar
  say **Readiness unknown**, and Home offers **Retry** beside **Stop**. Retry
  checks the same engine process again and starts nothing, so the model does
  not load again. On Windows, a Retry counts an answer only when it comes from
  the engine process ion started. Before, ion only wrote a line in the server
  log, Home kept showing the server as starting, and the only way on was to
  stop the server and start it again, which loaded the model again.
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
- The Windows installer and uninstaller look at the registered sign-in task
  before they stop, remove or restore it, and change it only when it is the one
  ion installed. A task under ion's name that runs another program, has other
  arguments, runs as another user or has more than one action, or that cannot
  be read, stays as it is, and the installer's details say what to do. Other
  changes to the task, such as a start delay or disabling it, are not kept: the
  installer registers it as ion saved it. Before, the installer and uninstaller
  went by ion's saved files alone.
  The uninstallers of v0.1.0 and v0.2.0, which run first in an upgrade from
  those versions, still do.
- On Windows, **Settings → Auto-start on login** says when the task under ion's
  name is not the one ion installed, or when it is gone from Task Scheduler
  although ion had installed it, and how to fix it. Before, the first showed an
  error and a section that kept loading, and the second looked as if auto-start
  had never been installed. On every platform, the section offers **Refresh
  status** after a failed status read.
- The sign-in launcher waits at most 10 seconds for its recovery setting and
  then serves once, and a stop during that read ends it at once. When the
  preset binding check cannot finish in time or cannot read Settings, the
  launcher now exits with 1, a failure it may restart, instead of 4, a refused
  binding.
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
- A model download that is running when ion's window reloads, for example
  after Ctrl+R or F5, shows again within a second or two, with its progress
  and **Cancel download**, and Cancel stops that download. Before, the
  download went on in the background, but the reloaded window showed nothing
  of it and offered no way to cancel it; starting another download only said
  that one was already active. A reload just as a download ends shows its
  result or nothing, never a download stuck in progress.
- A download of every file in a repository, with no quant filter, goes ahead
  only for what its confirmation showed, and fetches the files as they were
  then. If the repository changed after the size was shown, or the models
  folder is another one, ion downloads nothing. It says the download changed
  since you reviewed it and shows the new file count and size to confirm
  again. Before, the confirming click downloaded whatever the repository held
  at that moment, even files added after you reviewed it.
- A repository whose file listing comes in several pages is read whole.
  Before, only the files on the first page were downloaded.
- A download stops when Hugging Face sends more bytes than it lists for a GGUF
  file, instead of writing them all to disk.
- Saving Settings no longer undoes a change made elsewhere after the page read
  them: in another ion window, by **Use ion default** or an auto-start action,
  or by hand in `settings.json`. **Save defaults** writes only the fields you
  changed, and the page then shows the others as the file now holds them. When
  a field you changed was also changed elsewhere to another value, nothing is
  saved. Server defaults then lists each such field with the other value and
  yours, offers **Keep theirs** and **Use mine**, and saves again once every
  field has a choice. Before, a save wrote every field from the copy the page
  had read, so it silently put back older values. The same holds for a Settings
  change that a launch policy extension offers on Home, which asks on Home's
  notice line.
- Start, deleting a model and **Save paths** no longer wait indefinitely when
  earlier model or path work stalls, for example a read of a settings or
  presets file on a network share that stopped answering. After 5 seconds they
  say that ion is still finishing an earlier model or path change and that
  nothing was changed; the switch to a downloaded model's new version does so
  after 30 seconds. An open delete or copy confirmation stays open, so the same
  click can be tried again. ion cannot interrupt a read that has already
  begun, so the message comes back until the share answers again or ion is
  restarted.
- A Start that reports that engine preparation timed out makes no further
  change afterwards. Before, its stalled preparation could still create ion's
  own API key file after the message.
- Choosing another row on Home while a preset is still being saved takes the
  server panel to that row, and a new preset is still added to the list. When
  the row you leave has unsaved changes, the panel asks about them as before,
  and goes on to the row you chose by itself once the save has stored them. If
  the save fails, is refused or needs your confirmation for network access, the
  question stays. Before, the panel could jump to the new preset when **Save as
  preset…** or **Save as new…** finished, and a click that waited on unsaved
  changes was lost, also after **Save to "name"**.
- When saving a preset needs your confirmation for network access, for example
  with Host `0.0.0.0`, and the server panel already shows another row by then,
  the panel says that the preset was not saved and why, and which row to select
  to save it again. Before, the preset was not saved either, but the question
  never showed and nothing said so.
- When the **Port** in Home's configuration moves off the port of a server ion
  does not manage, the status bar keeps naming that server, for example
  "Server stopped · External server on 127.0.0.1:8080". Before, it said
  "Server stopped · not listening" while that server still answered. The line
  stays until that server stops answering, ion's own server starts, a server
  answers on the new port, or **Port** goes back to that server's port.
- A line of engine output longer than 8 KiB shows in the server log cut,
  ending in `… [cut by ion]`, as soon as it passes that length; ion reads the
  rest of the line and drops it. Before, ion kept a line in memory until it
  ended, so an engine that printed one very long line, or a line that never
  ended, made ion's memory grow without limit. A cut line keeps the log level
  its start shows. Long single-line output, such as a verbose request dump,
  now arrives cut, and progress written with `\r` alone no longer shows its
  final status once it passes 8 KiB. This applies to a server started from
  ion's window.
- The server log on Home shows its newest line again when you come back from
  another page. Before, lines that came while Doctor or Settings showed could
  stay out of view until the next line came. A log you scrolled up is not
  moved to its end.
- In a build of ion that includes a launch policy extension, which ion's own
  installers do not, **Settings → Auto-start on login** shows why the extension
  refused an **Install** also when ion could not read the auto-start status
  afterwards, and offers **Refresh status**. Before, the section showed only
  "Loading…".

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
