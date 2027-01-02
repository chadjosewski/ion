# Installing ion

This guide installs an ion release on Windows, macOS or Linux, sets up the
inference engine ion starts, and explains what uninstalling leaves behind.
Each release's smoke test follows these steps as written
([checklists](gates/P5-04/)); a step that changes must change here first.

ion manages the engine; it does not include one. The engine serves the
OpenAI-compatible API, normally at `http://127.0.0.1:8080/v1`, and clients
connect to it directly. Every setting and file mentioned here is described in
[Configuration](configuration.md).

## Before you start

1. Open the [GitHub Releases page](https://github.com/chadjosewski/ion/releases)
   and download, for your platform, the installer and `SHA256SUMS.txt` into
   the same folder:

   | Platform | File |
   | --- | --- |
   | Windows 10 or 11, x64 | `ion_v<version>_x64-setup.exe` |
   | macOS, Apple Silicon | `ion_v<version>_aarch64.dmg` |
   | Fedora and other rpm distributions, x86_64 | `ion-llm-v<version>-1.x86_64.rpm` |
   | Debian, Ubuntu and other deb distributions, x86_64 | `ion-llm_v<version>_amd64.deb` |

   v0.2.0 and earlier releases have no `v` in these names, for example
   `ion_0.2.0_x64-setup.exe`; for them, leave it out in the commands below.

2. Check the download against the sums file. Each command prints the
   installer's name followed by `OK`, or a mismatch; do not install a file
   that does not match, and download it again.

   - macOS and Linux, in that folder:
     `sha256sum --ignore-missing -c SHA256SUMS.txt`
     (on macOS without `sha256sum`: `shasum -a 256 --ignore-missing -c SHA256SUMS.txt`)
   - Windows PowerShell, in that folder:

     ```powershell
     $file = Get-Item .\ion_v*_x64-setup.exe
     $expected = (Select-String -Path .\SHA256SUMS.txt -Pattern $file.Name -SimpleMatch).Line.Split(' ')[0]
     if ((Get-FileHash $file -Algorithm SHA256).Hash -eq $expected) { "$($file.Name): OK" } else { "$($file.Name): MISMATCH" }
     ```

3. Decide where models live. ion uses the `models` folder in your home folder
   unless you choose another in **Settings → Paths**. Make sure the disk has
   room for the models you plan to use.
4. Check the screen. ion's window needs at least 1100 × 696 logical pixels
   (the screen's size after display scaling), besides its title bar and the
   taskbar; see Known issues.
5. If you update from an earlier version, first read
   [Before you update](../CHANGELOG.md#before-you-update) in the changelog. It
   names the setups that need a confirmation, the web clients you must allow, and
   what going back to an earlier version loses.

## Windows

ion for Windows serves GGUF models with llama.cpp on NVIDIA GPUs (CUDA).

The current Windows release is [v0.4.0](https://github.com/chadjosewski/ion/releases/tag/v0.4.0). v0.3.1 has no Windows
installer (see [known issues](#known-issues)), so on Windows you update from v0.3.0
or earlier.

### Install

1. Run `ion_v<version>_x64-setup.exe`. The installer is not code-signed, so
   Windows SmartScreen may show **Windows protected your PC**. Choose
   **More info**, check that the app is `ion_v<version>_x64-setup.exe`, then
   choose **Run anyway**. Smart App Control or a company policy can block
   unsigned installers outright; ion cannot be installed on such a machine
   until signed releases are available.
2. The installer installs for your account only, into
   `%LOCALAPPDATA%\ion`, and needs no administrator rights, so no
   elevation (UAC) prompt is expected.
3. Accept the license, keep the default folder, and finish. Start ion from
   the Start menu.

The installer may download the Microsoft Edge WebView2 runtime if Windows
does not have it; Windows 10 (April 2018 or later) and Windows 11 normally do.
ion itself needs no Microsoft Visual C++ runtime (redistributable): it uses
only the Universal C runtime that Windows 10 and 11 include.

### Engine

ion is qualified with llama.cpp build `b12110` and its CUDA 13.4 runtime.

1. From the [llama.cpp b12110 release](https://github.com/ggml-org/llama.cpp/releases/tag/b12110),
   download both archives and check their SHA-256 digests with
   `Get-FileHash <file> -Algorithm SHA256`:

   | Archive | SHA-256 |
   | --- | --- |
   | `llama-b12110-bin-win-cuda-13.4-x64.zip` | `dc910a969190b5d42e189afd73117f6bbdd8dd8ed6586342c5e0b82cab62c673` |
   | `cudart-llama-bin-win-cuda-13.4-x64.zip` | `738f8c251ac22b70c3ae6f83a10cf222725df0395246a2cf58f32bdb85fbe668` |

2. Extract both archives into the same folder:
   `%LOCALAPPDATA%\com.ion-llm.app\engines\llama.cpp\b12110-win-cuda-13.4-x64`.
   `llama-server.exe` must be directly in that folder. ion finds it there
   without any setting.
3. Install a current NVIDIA driver that supports CUDA 13.
4. `llama-server.exe` needs the Microsoft Visual C++ runtime, which its archives
   do not contain. Many PCs already have it. If the engine does not start because
   `MSVCP140.dll` or `VCRUNTIME140.dll` is missing, install
   [Microsoft's x64 package](https://aka.ms/vc14/vc_redist.x64.exe); it asks for
   administrator rights.

### Engine API key

On Windows, ion creates the engine API key itself the first time it starts
a server: `%LOCALAPPDATA%\com.ion-llm.app\engine.key`, readable only by your
account. ion passes it to every llama-server it starts, so every request to
the model needs `Authorization: Bearer <key>`. **Copy API key** in Home's
server panel, while a server runs, puts the key on the clipboard for a client or the browser chat.
For Claude Code and Codex CLI, see
[Claude Code and Codex CLI with a local model](configuration.md#claude-code-and-codex-cli-with-a-local-model).
If the AIA gateway fronts this machine, `aia-gateway keys engine --import`
copies the same key into the gateway.

### Check and start

1. Open **Doctor** and work through any failing row. It shows the engine it
   found, the engine's version and the GPUs it sees.
2. On **Home**, download a small model with **+ Download** (see
   [Hugging Face access](#hugging-face-access)), select it and choose
   **Start server**. Wait until the server panel shows the server running.
3. Send one request from PowerShell, with the key from
   `%LOCALAPPDATA%\com.ion-llm.app\engine.key`:

   ```powershell
   '{"messages":[{"role":"user","content":"Say OK"}],"max_tokens":256}' | Set-Content -Encoding ascii body.json
   $key = (Get-Content "$env:LOCALAPPDATA\com.ion-llm.app\engine.key" -Raw).Trim()
   curl.exe -s http://127.0.0.1:8080/v1/chat/completions -H "Content-Type: application/json" -H "Authorization: Bearer $key" -d "@body.json"
   ```

   The answer is JSON whose `choices[0].message.content` holds text. A
   reasoning model, such as gpt-oss, thinks before it answers; the 256-token
   limit leaves room for both.

### Autostart

**Settings → Auto-start on login → Install** registers the task
`ion Server (<your user name>)`, which serves your auto-start default setup
without opening a window. Install registers the task only; the server first
starts at your next sign-in. See [Windows autostart and installation](windows-autostart.md).

### Upgrade

Run the new installer over the installed one. It asks whether to uninstall
the previous version first; either answer keeps your settings, presets,
models, engine and key. If autostart is installed, the previous version's
uninstaller removes its task and the new installer creates it again from the
definition ion saved, so autostart continues at the next sign-in. This
works when the new version goes into the same folder; after installing into
another folder, install autostart again in Settings. When the task under
ion's name runs another program, has other arguments, runs as another user or
has more than one action, the new installer leaves it as it is and says so in
its details. It does not keep other changes to the task, such as a start delay
or disabling it: it registers the task as ion saved it. The uninstallers of
v0.1.0 and v0.2.0 do not look at the registered task and delete it even if you
changed it. If you changed it, first save it with **Export…** in Task
Scheduler, so that you can make your changes again after the upgrade.

### Uninstall

1. To end autostart for good, first choose
   **Settings → Auto-start on login → Remove** in ion. Otherwise a later
   install of ion restores it (see Upgrade).
2. Quit ion. Open **Settings → Apps → Installed apps**, find **ion** and
   choose **Uninstall**. The uninstaller stops ion's sign-in task if it
   belongs to this installation, and removes the task once ion's files are
   removed. If you cancel when it says ion is running, ion and its task
   stay, and the task's server starts again at the next sign-in. A task
   that runs another program, has other arguments, runs as another user or has
   more than one action, or that Windows does not let ion read, is left as it
   is; the uninstaller's details then say how to remove it in Task Scheduler.
3. The uninstaller offers to delete application data. That box removes only
   the window's WebView2 data (`%APPDATA%\io.github.cjosewski.ion-llm` and
   `%LOCALAPPDATA%\io.github.cjosewski.ion-llm`), never ion's own data. That
   data also keeps where Home's dividers were moved, so the layout returns to
   its defaults after a reinstall.

Uninstalling leaves these, so a reinstall finds your setup again:

| What | Where |
| --- | --- |
| Settings, presets, the path locator and lock files | `%APPDATA%\com.ion-llm.app` |
| Engine, engine API key, autostart record and saved task definition, logs | `%LOCALAPPDATA%\com.ion-llm.app` |
| Models | `%USERPROFILE%\models`, or the folder chosen in Settings |
| Hugging Face token | `%USERPROFILE%\.cache\huggingface\token`, shared with other Hugging Face tools |

To remove them, after uninstalling, in PowerShell:

```powershell
Remove-Item -Recurse -Force "$env:APPDATA\com.ion-llm.app", "$env:LOCALAPPDATA\com.ion-llm.app"
```

Delete the models folder and the token file separately, and only if no other
tool uses them. If `settings.json` or `presets.json` were moved in
**Settings → Paths**, delete those files where they are.

## macOS

ion for macOS serves MLX models with mlx-lm's server, which it starts as
`python -m mlx_lm server`, on Apple Silicon. Intel Macs are not supported.

### Install

1. Open `ion_v<version>_aarch64.dmg`. macOS first shows ion's license
   agreement; choose **Agree**. Then drag **ion** to **Applications**.
2. Open ion from Applications. The app is signed ad hoc, not by an
   identified developer, and not notarized, so macOS refuses the first open
   with a message that it cannot verify ion. Choose **Done** (or **OK**),
   open **System Settings → Privacy & Security**, scroll to the message about
   ion and choose **Open Anyway**, then confirm with your password or Touch
   ID. macOS asks this once per installed version.

### Engine: the MLX environment

MLX runs from a Python virtual environment that you create once.

1. Check that `python3 --version` prints Python 3.10 or later. If macOS
   offers to install the command line developer tools, accept. The tools'
   `python3` is 3.9 on recent macOS releases; if yours is older than 3.10,
   install Python 3.12 or later from [python.org](https://www.python.org/downloads/macos/)
   or Homebrew (`brew install python@3.12`), open a new Terminal window and
   check again. If `python3 --version` still prints 3.9, another `python3`
   comes first on your `PATH` (Homebrew's comes after `/usr/bin`). Check
   that `python3.12 --version` works and use `python3.12` in place of
   `python3` in step 2.
2. Create the environment and install `mlx-lm` and `mlx` at the versions the
   smoke test records (v0.1.0: `mlx-lm` 0.31.2 with `mlx` 0.31.1):

   ```bash
   python3 -m venv ~/.ion-llm/mlx-venv
   ~/.ion-llm/mlx-venv/bin/python -m pip install 'mlx-lm==0.31.2' 'mlx==0.31.1'
   ```

   Pin `mlx` too: on its own, `mlx-lm==0.31.2` installs the newest `mlx`
   (0.32.5 at the time of writing), and with it every chat request fails with
   "There is no Stream(gpu, 0) in current thread" and never answers.

   ion needs `mlx-lm` 0.22.4 or later, the first release with the
   `python -m mlx_lm server` command it uses.

3. ion uses `~/.ion-llm/mlx-venv` while **Settings → Paths → Python venv
   folder** is empty, so leave it empty. If you created the environment
   elsewhere, enter its absolute path there (the field does not expand `~`)
   and choose **Save paths**.

MLX has no API key option, so an MLX server always listens on loopback only.

### Check and start

1. Open **Doctor** and work through any failing row.
2. On **Home**, download a small MLX model with **+ Download**, select it and
   choose **Start server**.
3. Send one request:

   ```bash
   curl -s http://127.0.0.1:8080/v1/chat/completions -H "Content-Type: application/json" \
     -d '{"messages":[{"role":"user","content":"Say OK"}],"max_tokens":256}'
   ```

### Autostart

**Settings → Auto-start on login → Install** writes the LaunchAgent
`~/Library/LaunchAgents/com.ion-llm.app.plist`.

Auto-start serves your **auto-start default** preset, not the model selected
on Home. Set one up before installing:

1. On **Home**, select the model, set its options in the server panel's tabs,
   then choose **Save as preset…**. Saving works while a server runs; a saved
   change applies at the next start.
2. Right-click that preset's row in **Your models** (or open its **⋯** menu)
   and choose **Set as auto-start default**. On a model's row the same item
   saves the model's current settings as a preset and makes that the default.
3. In **Settings → Auto-start on login**, choose **Install**.

Install registers the service only. The server first starts at your next
sign-in, and again at every sign-in after that. Choosing a different auto-start
default re-binds an installed service to it; if the service is running, the
default is saved and auto-start keeps launching the previous default. Settings
then warns that the service is bound to another preset: choose **Stop
service**, then **Re-bind to default** in that warning.

**Restart the server after a crash** is off for a new install. When on, the
launcher restarts a crashed server at most 3 times, 60 seconds apart, and
counts again from zero after 10 minutes of running. It never restarts after a
stop, a refusal or a policy stop.

### Uninstall

1. In ion, choose **Settings → Auto-start on login → Remove** if autostart
   is installed. Deleting the app does not remove the LaunchAgent.
2. Quit ion (the engine stops with it) and drag **ion** from Applications
   to the Trash.

Deleting the app leaves:

| What | Where |
| --- | --- |
| Settings, presets, the path locator, lock files, autostart log | `~/Library/Application Support/com.ion-llm.app` |
| ion's log | `~/Library/Logs/com.ion-llm.app` |
| The window's web data | `~/Library/WebKit/io.github.cjosewski.ion-llm`, `~/Library/Caches/io.github.cjosewski.ion-llm` |
| MLX environment | `~/.ion-llm/mlx-venv`, or the folder you chose |
| Models and the Hugging Face token | `~/models` and `~/.cache/huggingface/token` |

To remove ion's own data: `rm -rf ~/Library/Application\ Support/com.ion-llm.app ~/Library/Logs/com.ion-llm.app ~/Library/WebKit/io.github.cjosewski.ion-llm ~/Library/Caches/io.github.cjosewski.ion-llm`.
Remove the environment, models and token separately if nothing else uses them.

## Linux

ion for Linux serves GGUF models with llama.cpp on AMD GPUs through Vulkan.
NVIDIA GPUs are not supported on Linux yet: on a PC with an NVIDIA GPU and no
AMD GPU, the status bar and Doctor's Hardware column say so. ion reads the
GPU vendors from `/sys/class/drm`, from `vulkaninfo` (vulkan-tools) and from
`nvidia-smi`, which comes with NVIDIA's driver.
The smoke tests ran the rpm on Fedora 45 (v0.1.0 and v0.2.0) and the deb on
Ubuntu 26.04 LTS (v0.1.0), both on an AMD GPU; for v0.3.0 and v0.3.1 neither checklist was run. What was
checked for v0.4.0 is in the release's `qualification.md`. On
Ubuntu, read the [known issues](#on-ubuntu) first.

### Install

Installing a package needs administrator rights; ion itself runs as your
user.

- Fedora: `sudo dnf install ./ion-llm-v<version>-1.x86_64.rpm`
- Debian and Ubuntu: `sudo apt install ./ion-llm_v<version>_amd64.deb`

On Ubuntu, install from a terminal with that command. If ion is already
installed, App Center may show a greyed **Installed** button instead of
upgrading: older App Center versions treat any installed version as installed
([fixed upstream](https://github.com/ubuntu/app-center/pull/2217)), and no
version reinstalls the same one. Close App Center (or use **Quit to update**
on its Manage page), then run `sudo snap refresh snap-store`; if snap still
reports running apps of snap-store, run `pkill -x snap-store` first. Or use
the `apt` command.

The package manager installs the WebKitGTK and GTK libraries ion needs.
Start ion from the applications menu or with `ion-llm`.

### Engine: llama.cpp b12110 with Vulkan

Build llama.cpp `b12110` from source. On Fedora:

```bash
sudo dnf install git cmake ninja-build gcc-c++ vulkan-headers vulkan-loader-devel \
  spirv-headers-devel glslang glslc openssl-devel mesa-vulkan-drivers vulkan-tools
git clone --branch b12110 --depth 1 https://github.com/ggml-org/llama.cpp ~/llama.cpp
cmake -S ~/llama.cpp -B ~/llama.cpp/build -G Ninja -DGGML_VULKAN=ON -DCMAKE_BUILD_TYPE=Release \
  -DLLAMA_BUILD_NUMBER=12110
cmake --build ~/llama.cpp/build --target llama-server
```

`-DLLAMA_BUILD_NUMBER=12110` is needed because the clone above is shallow:
llama.cpp counts commits for its build number, and the build downloads the
web chat page for that number. Without it the build stops at
"Provisioning UI assets". `llama-server --version` then prints
`build 12110`.

On Debian and Ubuntu, install these packages instead (package names checked on
Ubuntu 26.04 LTS) and run the same `git` and `cmake` commands:

```bash
sudo apt install git cmake ninja-build g++ libvulkan-dev spirv-headers glslang-tools glslc \
  libssl-dev mesa-vulkan-drivers vulkan-tools
```

Fedora also ships an older `llama-server` in `/usr/bin`, which ion would
find on `PATH` first. Point ion at your build: in **Settings → Paths**, set
**llama-server binary** to the absolute path that
`echo ~/llama.cpp/build/bin/llama-server` prints, and choose **Save paths**. Doctor shows the resolved binary and its version.

### Engine API key

On Linux, ion creates the engine API key itself the first time it starts
a server: `engine.key` in its local data folder (`~/.local/share/com.ion-llm.app`,
or `$XDG_DATA_HOME/com.ion-llm.app`), readable only by your account. ion passes
it to every llama-server it starts with `--api-key-file`, so every request to
the model needs `Authorization: Bearer <key>`. **Copy API key** in Home's
server panel, while a server runs, puts the key on the clipboard for a client or the browser chat.
For Claude Code and Codex CLI, see
[Claude Code and Codex CLI with a local model](configuration.md#claude-code-and-codex-cli-with-a-local-model).
An `--api-key` or `--api-key-file` in Extra arguments (the setup's or
Settings') replaces ion's key. If the AIA gateway fronts this machine,
`aia-gateway keys engine --import` copies the same key into the gateway.

### Check and start

1. Open **Doctor** and work through any failing row.
2. On **Home**, download a small model with **+ Download**, select it and
   choose **Start server**.
3. Send one request, with the key from ion's `engine.key` (or your own, if
   Extra arguments pass one):

   ```bash
   curl -s http://127.0.0.1:8080/v1/chat/completions -H "Content-Type: application/json" \
     -H "Authorization: Bearer $(cat "${XDG_DATA_HOME:-$HOME/.local/share}/com.ion-llm.app/engine.key")" \
     -d '{"messages":[{"role":"user","content":"Say OK"}],"max_tokens":256}'
   ```

### Autostart

**Settings → Auto-start on login → Install** writes the systemd user unit
`~/.config/systemd/user/ion-llm.service`.

Auto-start serves your **auto-start default** preset, not the model selected
on Home. Set one up before installing:

1. On **Home**, select the model, set its options in the server panel's tabs,
   then choose **Save as preset…**. Saving works while a server runs; a saved
   change applies at the next start.
2. Right-click that preset's row in **Your models** (or open its **⋯** menu)
   and choose **Set as auto-start default**. On a model's row the same item
   saves the model's current settings as a preset and makes that the default.
3. In **Settings → Auto-start on login**, choose **Install**.

Install registers the service only. The server first starts at your next
sign-in, and again at every sign-in after that. Choosing a different auto-start
default re-binds an installed service to it; if the service is running, the
default is saved and auto-start keeps launching the previous default. Settings
then warns that the service is bound to another preset: choose **Stop
service**, then **Re-bind to default** in that warning.

**Restart the server after a crash** is off for a new install. When on, the
launcher restarts a crashed server at most 3 times, 60 seconds apart, and
counts again from zero after 10 minutes of running. It never restarts after a
stop, a refusal or a policy stop.

### Uninstall

1. In ion, choose **Settings → Auto-start on login → Remove** if autostart
   is installed. Removing the package does not remove the user unit.
2. Quit ion (the engine stops with it), then remove the package:
   - Fedora: `sudo dnf remove "$(rpm -qf --qf '%{NAME}' /usr/bin/ion-llm)"`
   - Debian and Ubuntu: `sudo apt remove "$(dpkg -S /usr/bin/ion-llm | cut -d: -f1)"`

Removing the package leaves:

| What | Where |
| --- | --- |
| Settings, presets, the path locator and lock files | `~/.config/com.ion-llm.app` (or `$XDG_CONFIG_HOME/com.ion-llm.app`) |
| Engine key, autostart record and other local data | `~/.local/share/com.ion-llm.app` (or `$XDG_DATA_HOME/com.ion-llm.app`) |
| ion's log | `~/.local/state/com.ion-llm.app/logs` (or `$XDG_STATE_HOME/com.ion-llm.app/logs`) |
| The window's web data | `~/.local/share/io.github.cjosewski.ion-llm`, `~/.cache/io.github.cjosewski.ion-llm` |
| Engine build, models and the Hugging Face token | `~/llama.cpp`, `~/models`, `~/.cache/huggingface/token` |

To remove ion's own data: `rm -rf ~/.config/com.ion-llm.app ~/.local/share/com.ion-llm.app ~/.local/state/com.ion-llm.app ~/.local/share/io.github.cjosewski.ion-llm ~/.cache/io.github.cjosewski.ion-llm`.

## Hugging Face access

Public models download without an account. For a gated or private model,
request access on the model's Hugging Face page, create an access token in
your Hugging Face account settings, then paste it into
**Settings → Hugging Face** and choose **Save token**. ion writes it to the
token file other Hugging Face tools read, and an `HF_TOKEN` environment
variable takes precedence over the file. See
[Settings, paths and Hugging Face access](settings-and-paths.md#hugging-face-tokens).

## Network access

At run time ion connects to loopback and to the hosts your own actions name.
For an egress allowlist:

- Model downloads you start: `huggingface.co` and the Hugging Face download
  host it redirects each file to, under `hf.co`. In the v0.1.0 smoke test a
  public model came from `us.aws.cdn.hf.co`; the host depends on your region
  and the repository, so allow `*.hf.co` rather than one name.
- The Windows installer may fetch the WebView2 runtime from Microsoft.
- Setting up the engine (above) uses GitHub and, on macOS, PyPI; ion itself
  does not.

ion sends no telemetry and has no update check.

## Known issues

- **ion's window needs at least 1100 × 696 logical pixels.** It cannot shrink
  below that size, so that no page scrolls; its title bar and the taskbar come
  on top. Some supported screens have less room: a 1920 × 1080 display at 150%
  scaling (720 logical pixels high) or a 1366 × 768 display. There ion opens
  maximized, and the bottom of Home, the server log and the end of Your models,
  may fall off the screen. At 125% scaling the 1920 × 1080 display has room.
  How each platform shows the window on such a screen has not yet been checked
  on the machines themselves.
- **No VRAM-fit warning on Windows.** ion does not warn before starting a
  model that does not fit in GPU memory. Planned in SDD-01 FR-24.
- **An engine can outlive a crashed ion on macOS.** If ion ends abnormally,
  the MLX engine may keep running and hold port 8080. Find it with
  `lsof -nP -iTCP:8080 -sTCP:LISTEN` and stop it with `kill <pid>`.
- **Microsoft Defender blocked v0.3.1 on Windows.** In our check on a Windows 11
  PC, Defender blocked ion 0.3.1 as `Behavior:Win32/Execution.A!ml` and removed the
  program. We think that is a false alarm and have reported it to Microsoft. It did
  not block v0.3.0 on the same PC. v0.3.1 was therefore released without a Windows
  installer; it fixes a problem on macOS only. If Defender blocks ion on your PC,
  leave the file in quarantine, add no exception, and [open an
  issue](https://github.com/chadjosewski/ion/issues) with ion's version and the
  name of the alert.
- **Unsigned installers.** Windows shows SmartScreen and macOS asks for
  **Open Anyway** (see Install). Signed and notarized builds are planned.
- **Autostart and another install folder.** The Windows installer restores
  autostart only into the folder the task was created for. After installing
  elsewhere, install autostart again in Settings.

### On Ubuntu

v0.1.0 and v0.2.0 have three problems on Ubuntu that v0.3.0 changes:

- **Copy API key** did not reach other apps in a Wayland session. v0.3.0 copies
  the key another way; automated tests do not cover that copy on an Ubuntu
  desktop. If a paste gives nothing, print the key in a terminal and copy it
  from there: `cat ~/.local/share/com.ion-llm.app/engine.key`
- **Settings → Auto-start on login → Install** refused the folder
  `~/.config/systemd/user` that it had just created, because Ubuntu's defaults
  left it writable by your group. v0.3.0 creates it without that permission. A
  folder that is already there and that other users can write to, for example
  one an earlier version created, is still refused: run the `chmod go-w`
  command the message gives, then choose **Install** again.
- ion opened from the applications menu did not find a `llama-server` in
  `~/.local/bin`. v0.3.0 looks there too. A path set in **Settings → Paths →
  llama-server binary** still comes first.
