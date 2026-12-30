# SDD-01 — Herd: Windows port

**Technical owner:** `aia-herd`. **Ownership migration:** November 7, 2026.

This file is the authoritative component contract for goals, requirements, design, tests, risks and acceptance. Section numbers and requirement identifiers are retained for cross-component references. Work breakdown estimates, owner decision records, course/calendar context and historical checkpoints are maintained by the private program documentation owner; they are not duplicated here. Moving this document does not accept proposed decisions, implement a feature, rerun tests or change a release status. Version-specific findings retain their original investigation context and must be rechecked when implementation begins.

Program integration references such as SDD-00 and SDD-05–16 identify external contracts; they are named rather than linked to unpublished private files. Obtain the applicable integration contract from the program owner before changing those interfaces. Peer Herd contracts are linked locally.

## 1. Scope and implementation status

Windows Core MS-1 through MS-5 was accepted at product source `aefdeaccb2d0b40e0d21d5eb6968c770d65305a0`. The accepted configuration/path and cross-platform parity amendments take precedence over superseded original design assumptions. Full/Extended features and broader native Fedora/MLX/service qualification are separate. See [platform parity](../platform-parity.md), [settings and paths](../settings-and-paths.md), [Windows process lifecycle](../windows-process-lifecycle.md), [serving](../windows-serving.md) and [autostart](../windows-autostart.md) for implemented contracts. No merge or publication is inferred.

**Accepted amendments:** preserve the fixed path locator, chosen settings/preset locations and originals during migration; the original instruction to delete Roaming configuration is superseded. Hugging Face credentials stay in their separate shared token file. macOS/Linux source parity precedes native qualification, with MLX/Vulkan/CUDA differences explicit. The sign-in acceptance used direct owner observation plus saved task/process/API/log evidence instead of a short recording; this changes only evidence format. FR-19 remains permitted pending GAP-00.5, not passed by WSL test counts. After acceptance, FR-16's exit codes changed (SDD-02 FR-34): an engine exit other than 0 now gives 1, and 5, 6 and 7 are listed; the sign-in test is re-run on Windows to confirm.

## 2. Goals

### 2.1 Goals
Each goal names its tier and what it serves: a Demo Day outcome (plan-analysis §1), the buyer, Gate 3 or the Herd roadmap (`aia-herd/README.md:75-81`).
- **G-1 (Core; outcome 3; roadmap item 1)** Herd on the workstation starts, monitors and stops a CUDA `llama-server` that uses both GPUs without spilling into system memory, from a per-user install that never asks for elevation.
- **G-2 (Core)** Windows supervision matches Linux: the engine never outlives Herd, and no process Herd spawns shows a console window.
- **G-3 (Core)** The Dashboard and Doctor describe two discrete GPUs correctly; nothing on Windows assumes unified memory; without `nvidia-smi`, CIM still names the adapters (the program integration agreement).
- **G-4 (Core; roadmap item 1)** A sign-in task serves the bound preset without Herd's window.
- **G-5 (Core; Gate 3 through SDD-10)** The workstation runs one pinned, hash-checked engine build behind an engine key. SDD-00's registry and P3-04 can name it (`engine_build: b12110`), and Herd warns when anything else runs.
- **G-6 (Core)** macOS and Linux behave as before, with two approved exceptions: the identifier of D-01.9, if the maintainer takes it, and FR-13's rule, on every OS, that a 401 or 403 answer means a running server.
- **G-7 (Full; outcome 5; the buyer)** A stranger installs the pinned engine from Herd, online or from two zips offline, and Herd can show that the files it runs are the ones it installed and that no other user can replace them.
- **G-8 (Full; outcome 3; the buyer)** Herd keeps every card inside its real free VRAM, a display card included, and says so before Start when a model will not fit and after Ready when a card is overcommitted.
- **G-9 (Full; the buyer)** Autostart reports its last run, detects a stale binding and repairs it in one action; Windows ports, wording and stop messages read as native.
- **G-10 (Extended; outcome 3)** An unattended workstation node recovers from a hung engine and from sleep without a person, and its key can be rotated.

### 2.2 Non-goals

| Non-goal | Where it goes |
| --- | --- |
| Code signing, the updater, MSI and the offline WebView2 installer | SDD-02 Full MS-7, Extended MS-8 and MS-10 |
| The NSIS uninstall hook, the installer upgrade test, the `Llama-Manager` strings (v0.2's GAP-01.1 c, h and part of e) | SDD-02 Core: FR-15, FR-18, FR-8 |
| A models-directory setting, the paste-token field, the standard-account run (v0.2's GAP-01.2, GAP-01.5, GAP-01.6) | SDD-02 Full MS-6: FR-22, FR-19, FR-24 |
| A `disallowed-methods` lint for `Command::new` | SDD-02 FR-20 (Full), which owns clippy on three OSes |
| vLLM on the workstation | SDD-04, under a Linux Herd inside WSL2: vLLM does not run on native Windows (gpu-env-vllm BL) |
| Per-GPU pinning in the UI, router mode, several models per node | SDD-04 (P5-01, P5-07) |
| Headless daemon, Windows Service | SDD-03 (P5-05; FR-32, Extended) |
| Wiring the parser and Doctor rows on Linux + NVIDIA | SDD-04 MS-1 |
| Graceful Ctrl+C stop | Roadmap: llama-server handles only `CTRL_C_EVENT`, which cannot be limited to one process group, and persists nothing on shutdown (windows-platform §3) |
| The CUDA 12.4 asset for pre-Turing cards; Vulkan or CPU builds as supported Windows backends | Roadmap: no such hardware here to test on (windows-platform §1) |
| Changes to the legacy `Windows-Nvidia/` scripts | None; requirements input only (the program integration agreement). Deleting the folder is the maintainer's call |
| Endpoint conformance probe | SDD-00 GAP-00.8 (SDD-10), run by hand after MS-2 |
| `.wslconfig` and WSL2 plumbing | SDD-00 GAP-00.5 (the environment session) |

### 2.3 Failure conditions
P1-02 fails, even if Herd runs, when any of these holds:
- A `llama-server.exe` survives a hard kill of Herd or of the launcher and keeps the port and VRAM.
- A console window appears during normal use of a release build.
- Any step (install, autostart, start, uninstall; in Full, engine install and repair) raises a UAC prompt in the maintainer's unelevated session.
- The default bind leaves loopback, the engine answers `/v1/models` without the key, or Windows Firewall prompts during acceptance.
- VRAM is shown or graded from CIM `AdapterRAM`, a `uint32` that reports 4,293,918,720 bytes for each 16 GB card (windows-platform §2).
- The dual-GPU run passes while the display card is overcommitted into system memory.
- A test that passes on `main` on macOS or Linux fails on the branch, or a macOS or Linux default changes beyond G-6's two exceptions.
- Herd runs any build other than the pin without a Doctor warning.
- (Full) A digest mismatch, a cancel or a failed check leaves a build folder behind, or the installer reaches a host other than the configured mirror.
- (Full) A heuristic (FR-24's overcommit check, FR-27's trust rule) stops a serving engine. Both warn; the trust rule only skips search candidates. A stop that a launch policy extension requests (SDD-02 FR-34) is not this failure: it is recorded with its reason and never restarted.

## 3. Requirements

### 3.1 Functional

| ID | Requirement | Acceptance criterion | Scope | Source |
| --- | --- | --- | --- | --- |
| FR-1 | On Windows, `llama-server` resolves in this order. (1) The Settings path. (2) Under `%LOCALAPPDATA%\com.herd.app\engines\llama.cpp\`, the folder of the pinned build (`b12110-*`, constant `PINNED_BUILD`), else the highest `b<N>` folder, with a Doctor Warn. (3) Absolute `PATH` entries. (4) `%USERPROFILE%\llama.cpp\build\bin`. On Windows neither `~/Llama-Manager` (`rs/engine/llamacpp.rs:134`) nor any ancestor of the executable or working directory is searched | Resolver tests with temp folders and per-OS expectations. On Windows, a pinned folder beats a higher one, and a planted `Linux-AMD\build\bin\llama-server.exe` in an ancestor is not chosen. On the workstation, Doctor names the engines-folder binary and its source | Core | the program integration agreement; herd-backend-map §7, D7; `rs/engine/llamacpp.rs:124-207`; SDD-02 FR-9 |
| FR-2 | On Windows, the not-found and hint texts name the pinned asset pair and the engines folder instead of `Linux-AMD/llama-manager.sh`; with FR-22 (Full) they also offer Install and Import | Unit test on the message; Doctor hint on a machine with no engine | Core | `rs/engine/llamacpp.rs:196-199`; herd-windows-legacy §6 |
| FR-3 | Doctor reads build and commit from `--version`. It warns on any build other than the pin (12110) and fails when `--list-devices` lists no `CUDA<n>:` device | Verdict tests: 8702 Warn, 12110 Pass, 12128 Warn, a Vulkan-only list Fail. On the workstation, Doctor shows Pass on `b12110` | Core | local-engine-agent-protocol default A; windows-platform §2 |
| FR-4 | An `nvidia-smi` CSV probe (5 s timeout, 60 s cache) fills a `gpus` list and the aggregate fields, reading `memory.free` per card as well | Parser tests on this host's output, `[N/A]` fields and CRLF. The Dashboard shows `2 × NVIDIA GeForce RTX 5070 Ti` and `VRAM 32 GB` (32,606 MiB; the card rounds GiB and labels them GB, `ui/components/HardwareCard.tsx:5`) | Core | herd-backend-map §4; windows-platform §2 |
| FR-5 | When `nvidia-smi` is missing or fails, a PowerShell CIM query names the PCI display adapters, drops virtual ones, flags an NVIDIA vendor id (`VEN_10DE`) that has no driver, and never supplies VRAM; Doctor's `nvidia_driver` row names them | Parser tests: one object, an array, virtual adapters dropped. A unit test maps a missing probe to named adapters and no VRAM | Core | the program integration agreement; herd-backend-map D3-D; windows-platform §2 |
| FR-6 | The Windows UI says CUDA, lists each GPU, and shows model file names for `\` paths | `npm run build` passes; screenshots of Dashboard and Presets; `ui/components/HardwareCard.tsx:43`, `ui/pages/Dashboard.tsx:11,62` and `ui/pages/Presets.tsx:177` changed | Core | herd-windows-legacy §4 rows 1–2, 13 |
| FR-7 | Doctor on Windows adds four checks. NVIDIA driver: Fail below 580, Warn 580–614, Pass from 615. One row per GPU, with compute capability (Fail below 7.5) and VRAM. CUDA devices, with the build check of FR-3. `engine_key`: Pass when the key file exists and launches carry it; Warn when it is missing or a preset passes `--api-key` with a literal value. Each Doctor run refreshes the GPU probe | Verdict tests on driver 579, 580, 614, 615 and 616.92, and on capability 6.1, 7.5 and 12.0. On the workstation, Doctor shows every row Pass | Core | windows-platform §1–§2; SDD-00 D-00.5 |
| FR-8 | Windows `Settings::default()` sets `ctx_size` 16384 and leaves `n_gpu_layers` unset. When GPU layers resolve to unset and the binary's `--help` probe (`rs/engine/llamacpp.rs:765-798`) did not list `--fit` (probe off, failed, or an older build), the Windows launch passes `--n-gpu-layers 999`. macOS and Linux values are unchanged | Per-OS unit tests, including help text without `--fit`. The FR-9 run uses these defaults | Core | D-01.6; herd-backend-map fact-check (`--fit` condition) |
| FR-9 | `unsloth/Qwen3-30B-A3B-GGUF` Q4_K_M (18,556,686,912 bytes, larger than one card) serves across both GPUs with no system-memory spill | Two runs. Run 1 uses default settings. Run 2 uses `--tensor-split` weighted by `nvidia-smi` free memory (about `16,10` today). A run passes when all of these hold: (a) the startup log reports every layer offloaded; (b) after load, the display card's `memory.used` ≤ `memory.total` − 512 MiB; (c) `/health` returns 200; (d) one chat completion returns. Record tokens per second for both runs. If run 1 fails (a) or (b), run 2's split becomes the documented Windows dual-GPU preset. FR-9 passes when one run passes | Core | G-1; C-2; Hugging Face API, 2026-11-05 |
| FR-10 | Every process Herd spawns on Windows uses `CREATE_NO_WINDOW`. `nvidia-smi`, `powershell`, `schtasks` and `icacls` run from `%SystemRoot%\System32` by absolute path | A saved `git grep -n "Command::new"` listing has every hit annotated: through the helper, or behind a `cfg` that excludes Windows. The listing is re-run in the merge check. The release-build walkthrough shows no console | Core | herd-backend-map BL 6; windows-platform §3; §4.6 binary planting |
| FR-11 | The engine child joins a process-wide Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, both in the window and in launcher mode. If job creation or assignment fails, Herd kills the child and refuses Start with a message (fail-closed) | Windows-only test: closing a job ends its child. `Stop-Process -Id <herd pid> -Force` (no tree kill) while the engine serves leaves no `llama-server.exe` within 5 s. The same command on `main` leaves it running (negative control). The launcher passes the same check on its own pid | Core | D-01.8; §4.1 (why a graceful close proves nothing); `rs/commands/server.rs:575-583` |
| FR-12 | A requested stop on Windows reads "stopped (exit code N)"; an unrequested exit keeps "exited with code N" | Unit tests on `describe_exit` | Full | `rs/commands/server.rs:530-541`; v0.2 GAP-01.1 i |
| FR-13 | On Windows, Herd creates `%LOCALAPPDATA%\com.herd.app\engine.key` on first Start if absent, and restricts it to the current user. It adds `--api-key-file <absolute path>` to every engine launch (window and launcher), unless the preset or Settings extra arguments already set `--api-key` or `--api-key-file`. The status probe sends the key as a bearer token when the file exists. On every OS, a 401 or 403 from `/v1/models` counts as a running server whose model id Herd does not know (a pure rule that SDD-03 FR-21 and SDD-04 reuse) | Unit tests: key format; injection is skipped when the extra args carry a key; the 401 rule against a stub, run on Windows and in WSL2. `icacls engine.key` lists only the current user. At `b12110`, `curl http://127.0.0.1:8080/v1/models` returns 401 without the key and 200 with it. The checklist-8 autostart run answers 401 without the key. The Dashboard shows the server running with its model id; with `--alias test-alias` in a preset's extra args it shows the alias (SDD-00 §11.3) | Core | SDD-00 D-00.5, C-8; `rs/commands/server.rs:98-104`; `rs/engine/llamacpp.rs:302,414-435` |
| FR-14 | Settings, presets, logs, engines and the key live under `%LOCALAPPDATA%\com.herd.app`; macOS and Linux paths are unchanged | A Windows-only path test. Settings shows the Local paths. `%APPDATA%\com.herd.app` is absent after acceptance | Core | D-01.4 |
| FR-15 | Settings installs, reports and removes a per-user logon task that runs the launcher for the default preset. Install starts it at once (`schtasks /run`), unless the port is taken or Herd's own server runs; then it says so. Status shows installed, running and the bound preset. This covers herd-backend-map §5 parity rows 1, 2, 3 (binding only), 6, 11 and 12; FR-16 covers rows 4, 7 and 9, C-6 covers row 8, and FR-21 (Full) covers row 10 and drift | Checklist items 8–9 (§8) | Core | D-01.2; the program integration agreement |
| FR-16 | `herd.exe --serve-preset <id>` runs without a window and waits up to 300 s for the binary and the model. It appends engine output to `logs\autostart.log`; at launcher start, a log above 10 MB becomes `autostart.1.log`, replacing the old one. It exits with 0 when stopped; 1 for a failure, including any engine exit other than 0, whose own code or signal goes into Herd's log (SDD-02 FR-13); 2 when the preset is not found or the arguments are invalid; 3 when files are still missing; 4 as below; 5 when engine cleanup cannot be confirmed; 6 when the launch is refused before start (SDD-02 FR-34); and 7 when a launch policy extension stopped the engine. After a 7 it records that launch in `policy-stop.json` and exits 6 for it until the stop is acknowledged in Settings or with `herd.exe --acknowledge-policy-stop`, or the configuration changes; a record left by another build counts too, also in a build with no launch policy extension. The launcher never retries 0, 2, 4, 5, 6 or 7. It reads `settings.json` and `presets.json` and writes neither (SDD-02 FR-11); besides `autostart.log` and Herd's log it creates only the engine key and `policy-stop.json`. Its own lines go into `autostart.log` prefixed `[herd]`, as the window's notes do (`rs/commands/server.rs:161-168`), until SDD-02's logging facade exists; then they go to Herd's log and `autostart.log` holds engine lines only (SDD-00 C-25). At every launch apply SDD-02 FR-7's loopback predicate; a non-loopback preset without its persisted confirmation exits 4 and logs the refusal; so does a preset with options that act on this computer and that nobody has confirmed. The added bind-guard work is the 4.25 h SDD-02 MS-2 slice, scheduled live after this MS-1/MS-2 interfaces are ready and before MS-4 acceptance; it is not added to this SDD’s hours. | Unit tests on argument parsing, exit mapping (engine exits 2, 4, 5 and 23 give 1), retry rules and rotation; the sign-in test. Editing the installed preset to a non-loopback host without a new confirm causes exit 4 and no engine. | Core | D-01.2; SDD-02 FR-34 |
| FR-17 | An NSIS installer with the identifier of D-01.9 installs per user. Install, launch, uninstall and reinstall need no elevation and keep settings. Under D-01.9 B, uninstalling with "Delete the application data" ticked leaves `%LOCALAPPDATA%\com.herd.app` intact | Checklist item 10 | Core | the program integration agreement; windows-platform §6; tauri-cli v2.10.1 `installer.nsi` |
| FR-18 | Repo hygiene. `Cargo.toml` description names Windows. `docs/conventions.md` holds: §3.3 C-11; the still-true facts of `docs/fedora-port-handoff.md` §5–§6; its 2026-10-25 verification record (`:31-36`, `:148`); the working rule at `:173`; and the Windows facts (C-3, C-4, C-6, spike results, merge rule, the FR-9 preset). `CLAUDE.md` gains only an appended Windows section and a pointer to that file; if SDD-02 D-02.9's cleanup has rewritten `CLAUDE.md` or created `docs/conventions.md`, MS-5 appends to the new files. `docs/fedora-port-handoff.md` is deleted. The README Windows row is updated. The port-in-use message names the task | Diff review (checklist item 13) | Core | the program integration agreement step 4; E-09, E-10; SDD-02 §4.8 |
| FR-19 | From WSL2 with mirrored networking (SDD-00 GAP-00.5), `curl` to `http://127.0.0.1:8080/health` prints 200, and `/v1/models` prints 401 without the key and 200 with the key read from `/mnt/c/Users/<user>/AppData/Local/com.herd.app/engine.key`, the read that SDD-10 D-10.4's import makes | Output saved. Until `.wslconfig` sets mirrored networking (absent today [observed]), the item reads "pending GAP-00.5" and runs when that lands | Core | SDD-00 D-00.15, D-00.5; SDD-10 D-10.4 |
| FR-20 | The disk-space check before a download resolves a `\\?\` verbatim path to its volume and refuses a download that does not fit. Today no mount matches such a path, so the check passes and a download can fill `C:` (`rs/commands/models.rs:1374-1407`) | A Windows test on a temp folder: the volume is found through a verbatim path, and a request above its free space is refused before any file is created | Core | herd-backend-map risk 1; v0.2 GAP-01.1 d |
| FR-21 | Autostart reports and repairs itself. The launcher writes `autostart-last.json` at start and at exit. Settings and the Doctor `autostart` row show the last run, the log path and one state, read from `schtasks /query /tn <name> /xml` by the pure `task` module: in sync; bound preset is not the default; the task's command is not this `herd.exe`; task missing while `autostart.json` exists; task present without it. Repair (two-click) reinstalls the task for the current default preset and this executable | Parser tests on an exported UTF-16LE fixture and on each state. On the workstation, changing the default preset and moving the install each show their state, and Repair clears it; a sign-in run leaves a record with its exit code | Full | herd-backend-map §5 rows 3 and 10; windows-platform §4 (drift); v0.2 GAP-01.1 b |
| FR-22 | Herd installs the pinned pair itself. Download: from `<mirror>/b12110/<asset>`, the mirror defaulting to `https://github.com/ggml-org/llama.cpp/releases/download` and settable for a firm's mirror; each asset's size and SHA-256 are compiled into Herd and checked while streaming; no API call and no `latest` lookup. Import: from a folder holding the two zips, with the same checks. Both unpack into `engines\llama.cpp\.staging-<build>\`, require `--version` to report the pinned build and `--list-devices` to list a `CUDA<n>:` device, then rename into place and write `herd-manifest.json`. Each action starts from a two-click confirm that names the size and the host | Stub-server tests: a good pair installs; a changed byte, a truncated file, a cancel and a failing verify step each leave no build folder and no staging folder; the import refuses a tampered zip. On the workstation, an install from GitHub and an import from the saved zips both end with Doctor Pass on FR-3's rows | Full | D-01.3 C; herd-backend-map D7-C; herd-windows-legacy D1-B; windows-platform §1; SDD-00 §2.2 item 3; reused by SDD-02 FR-28 |
| FR-23 | Doctor's `engine_integrity` row re-hashes the resolved build's files against `herd-manifest.json` (cached by path, size and modified time): Pass when all match; Fail naming the first changed or missing file; Warn "installed by hand: integrity unknown" when the build has no manifest | Tests: match, a changed byte, a missing DLL, no manifest; an unchanged file is not re-hashed | Full | v0.2 GAP-01.4; windows-platform §7 |
| FR-24 | VRAM fit and overcommit. Before Start, the Server page and a Doctor `vram_fit` row warn that layers will run on the CPU when the model file plus 1 GiB per card [choice] exceeds the summed `memory.total − memory.used` of the cards. After Ready, Herd re-reads `nvidia-smi`; a card with `memory.used > memory.total − 512 MiB` (FR-9 (b)) gets a `[herd]` line and a Dashboard warning naming the card, and the engine keeps serving. The Dashboard shows used and total per card | Pure verdict tests (fits, warn, overcommitted card). On the workstation, the FR-9 model with `--tensor-split 1,1 --fit off --n-gpu-layers 999` raises the warning on index 1, and FR-9 run 2's weighted split does not | Full | v0.2 GAP-01.1 a; herd-windows-legacy D6-D; windows-platform §7 |
| FR-25 | Desktop-aware placement. On Windows launches where GPU layers are unset and `--fit` is on (FR-8), Herd sets `CUDA_DEVICE_ORDER=PCI_BUS_ID` and passes `--fit-target` with one margin per device: 1,024 MiB plus that card's `memory.used`, read just before launch. A preset that sets `--fit-target`, `--fit off` or `--tensor-split` keeps its own values. `docs/multi-gpu.md` explains the margins, the weighted split and pinning with `--device` | Unit tests on the arguments per card and on the preset override. On the workstation at `b12110`, the FR-9 model with default settings passes FR-9 (a) to (d) with the desktop active, within 10% of run 2's tokens per second [choice]; `--device CUDA1` loads on `nvidia-smi` index 1 | Full | D-01.6; C-2; local llama.cpp source at `c5ce4bc22` [observed]; v0.2 GAP-01.1 g |
| FR-26 | Windows correctness. (a) A bind that fails with `PermissionDenied` counts as not bindable, and the message names Windows' excluded port ranges and `netsh int ipv4 show excludedportrange protocol=tcp`. (b) Hugging Face hints name PowerShell (and SDD-02's token field once it exists) instead of "Terminal"; deleting a model the running server holds says to stop it first; the Settings path placeholder shows Windows paths. (c) On Windows the catalog lists models that fit total VRAM first, descriptions unchanged | (a) A pure test on the error kind; (b) and (c) unit tests and screenshots | Full | v0.2 GAP-01.1 e and f; `rs/commands/server.rs:443`; herd-backend-map risks 4 and 9; windows-platform §3, §7 |
| FR-27 | Binary trust on Windows. A pure verdict over access-control entries marks a build untrusted when a principal other than the current user, SYSTEM, Administrators or TrustedInstaller may write the binary, add or replace files in its folder, or rename or re-permission a folder on its path. The resolver skips untrusted search candidates with a note, as the Unix rule does (`rs/engine/llamacpp.rs:209-266`); a Settings path or `PATH` hit that fails gets a Doctor `engine_trust` Warn naming the principal and the right | Verdict tests on synthetic entries; a Windows test on a temp folder after `icacls` grants `Users` write. On the workstation, the engines-folder build is trusted and `C:\llama.cpp\build\bin` (`Authenticated Users:(I)(M)` [observed]) is flagged | Full | v0.2 GAP-01.4; herd-windows-legacy D2-C; herd-release-readiness §4; SDD-03 FR-32 waits for it |
| FR-28 | Launcher watchdog. In launcher mode Herd polls `/health` every 30 s [choice]. Three failures in a row while the engine lives, or a failed one-token completion after a resume (the wall clock jumping more than 60 s between polls [choice]), end the job and exit with code 1, so the task's restart policy (C-6) starts a fresh engine. Each event writes a record in Herd's log (SDD-02 FR-13) and `autostart-last.json` | Tests with a fake engine that stops answering; on the workstation, a sleep and resume ends with a serving engine, or with a recorded exit 1 and a restart | Extended | windows-platform §7 (sleep); R-01.8 |
| FR-29 | Settings rotates `engine.key` (two-click): a new key goes to a temporary file with the owner-only ACL and is renamed over the old one; a running managed engine restarts with it; Settings then shows the `aia-gateway keys engine <id> --import <path>` command | After rotation the old key gets 401 and the new one 200; no screen shows a key value | Extended | SDD-00 D-00.5, C-7; SDD-16 NFR-6 |
| FR-30 | When `wsl.exe` exists in System32, a Doctor `wsl_networking` row reads `%USERPROFILE%\.wslconfig`: Pass with `networkingMode=mirrored`; Warn otherwise, saying WSL2 clients cannot reach the engine on `127.0.0.1` (SDD-00 §7.4); no row without WSL | Parser tests: no file, section and key case, comments, NAT | Extended | SDD-00 D-00.15, R-00.6; windows-platform §7 |

### 3.2 Non-functional

| ID | Requirement | Acceptance criterion | Scope | Source |
| --- | --- | --- | --- | --- |
| NFR-1 | Least privilege | No UAC prompt during install, autostart install, start, stop and uninstall, and in Full during engine install and repair. The tests run in the maintainer's unelevated session, a split-token administrator (`whoami /groups`: Administrators "Group used for deny only" [observed]); the standard-account run is SDD-02 FR-18 | Core | windows-platform §4, §6 |
| NFR-2 | Loopback by default | The default host stays `127.0.0.1` (`rs/commands/settings.rs:48-49`); no firewall prompt during acceptance | Core | SDD-00 C-8 |
| NFR-3 | Bounded probe cost | Dashboard visits start `nvidia-smi` at most once per 60 s. Each `nvidia-smi` run is killed at 5 s and each CIM run at 10 s [choice]. In Full, FR-23 re-hashes only changed files | Core; Full | pattern of `rs/commands/system.rs:386-392` |
| NFR-4 | No regression elsewhere | Under the §6 merge rule, the macOS and Linux results on the branch add no failure or compiler error that `main` lacks. The Windows count is at least the MS-1 baseline plus new tests, with zero failures | Core | herd-backend-map risk 12 |
| NFR-5 | Orphan cleanup | Within 5 s of Herd or the launcher ending, `Get-Process llama-server` returns nothing. GPU 0 `memory.used` returns within ±256 MiB of its pre-start value. On the display card (index 1 today), the drop after the end is at least the load increase minus 256 MiB. Readings are taken within 60 s of each other | Core | G-2; C-2 (index 1 moves by up to about 860 MiB with desktop use alone) |
| NFR-6 | No unasked network destination | Core adds no network call; the engine is installed by hand. Full's FR-22 contacts only `<mirror>/b12110/<asset>` and the host it redirects to, and only after a confirm. Check: every new `reqwest` URL is built from the mirror setting, and `Get-NetTCPConnection` during the FR-22 run lists only those hosts | Core; Full | ground rule 8; SDD-00 §2.2 item 3 |

### 3.3 Constraints
- **C-1 Build baseline:** Windows 11, native Rust/Node build. Version pins recorded during investigation:  `tauri/Cargo.lock`: tauri 2.10.3, dirs 5.0.1, sysinfo 0.32.1, `windows-sys` 0.61.2 (`:5173-5174`), `sha2` 0.10.9 (transitive, `:3454-3455`); `@tauri-apps/cli` 2.10.1 (herd-release-readiness §3). The owner-approved `rust-version = "1.88"` (`desktop/src-tauri/Cargo.toml`) was verified against the unchanged lockfile on Linux on 2026-11-15: all-target tests and release binaries/examples passed; 1.87 rejected dependency minimums. SDD-02 C-1 records the owner's 2026-12-04 raise to 1.89. Native Windows/macOS qualification remains deferred to the milestone sweep. The future CI toolchain pin is tracked separately in SDD-02 C-1; `windows-sys` 0.61.2 itself declares 1.71.
- **C-2 GPU qualification class:** dual NVIDIA RTX 5070 Ti, 16,303 MiB per card, compute capability 12.0. A display-attached GPU may have substantially less usable VRAM than CUDA reports. Use physical free-memory measurements and FR-9 margins; never assume an even split fits. Other PCI/display adapters must not be mistaken for inference-capable NVIDIA devices.
- **C-3 Engine pin**: llama.cpp `b12110`, the binaries of stable release `v0.9.0`, published 2026-11-04T12:52:04Z. Assets from the GitHub releases API, opened 2026-11-05:
  - `llama-b12110-bin-win-cuda-13.4-x64.zip`: 169,175,655 bytes, `sha256:dc910a969190b5d42e189afd73117f6bbdd8dd8ed6586342c5e0b82cab62c673`.
  - `cudart-llama-bin-win-cuda-13.4-x64.zip`: 423,535,356 bytes, `sha256:738f8c251ac22b70c3ae6f83a10cf222725df0395246a2cf58f32bdb85fbe668`.

  Extract both into one folder, `%LOCALAPPDATA%\com.herd.app\engines\llama.cpp\b12110-win-cuda-13.4-x64\`. The code names it by `PINNED_BUILD = 12110`, and in Full compiles these sizes and digests in (FR-22). Of the two Windows CUDA assets (12.4 and 13.4), only 13.4 carries Blackwell kernels; `winget` installs the Vulkan build (windows-platform §1). An older engine requires explicit compatibility qualification before use.
- **C-4 Paths**: `%LOCALAPPDATA%\com.herd.app\` holds `settings.json`, `presets.json`, `logs\`, `engines\`, `engine.key`, `autostart.json` and `autostart-task.xml`; Full adds `autostart-last.json` and a `herd-manifest.json` in each build folder. The folder name stays `com.herd.app` whatever the Tauri identifier becomes; it is hard-coded at `rs/commands/settings.rs:119` and `rs/commands/presets.rs:40`. Models: `%USERPROFILE%\models` (D-01.7). Hugging Face token: `HF_TOKEN`, else `%USERPROFILE%\.cache\huggingface\token` (`rs/commands/models.rs:457-468`).
- **C-5 Network**: Herd always passes `--port` (current llama-server builds default to 9931: windows-platform §1). The default bind is `127.0.0.1:8080`, never a `0.0.0.0` default. WSL2 reaches the engine per SDD-00 D-00.15 and §7.4.
- **C-6 Task definition**:
  - `LogonTrigger` with `UserId` = the current user.
  - Principal `InteractiveToken`, `LeastPrivilege`.
  - `ExecutionTimeLimit` `PT0S`.
  - `DisallowStartIfOnBatteries` false.
  - `StopIfGoingOnBatteries` false, set explicitly because its documented default contradicts itself.
  - `MultipleInstancesPolicy` `IgnoreNew`.
  - `RestartOnFailure` with both `Count` 3 and `Interval` `PT1M` [choice].
  - Task name `Herd Server (<USERNAME>)` in the root folder, because the task namespace is machine-wide.

  Sources: windows-platform §4; [RestartOnFailure](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskschedulerschema-restartonfailure-settingstype-element). Why: left at their defaults, a task stops 72 h after it starts and does not start on battery. Only an own-user logon trigger may be registered without elevation.
- **C-7 Shared-code rule**: types compiled on macOS or Linux change only additively. New Windows behavior goes into new `cfg(windows)` functions with a non-Windows fallback, never into the macOS and Linux struct literals that this machine cannot compile (`rs/commands/system.rs:181`, `:249`). macOS and Linux `Settings::default()` values stay byte-identical. The only shared-behavior exceptions are D-01.9's identifier, if the maintainer chooses B, and FR-13's OS-neutral 401 rule. Why: those branches are tested only at the merge check (§6) or in CI.
- **C-8 Legacy**: nothing from `Windows-Nvidia/*.bat` is carried over (the program integration agreement: `call common.bat :label` never reached its labels); the folder stays untouched.
- **C-9 Working rules**:
  - Branch `windows-port`; use the repository contribution identity and owner-controlled push rules.
  - Plan-mode approval per milestone. After presenting a plan, wait for an explicit "proceed" (`aia-herd/docs/fedora-port-handoff.md:173`).
  - Pushes are the maintainer's.
  - The repo's 6 agents and 23 skills target the legacy shell TUIs or marketing (herd-release-readiness §6). Until SDD-02 D-02.9's cleanup removes the per-prompt hook (`aia-herd/.claude/hooks/skill-instructions-hook.sh`), answer SKIP for every skill it lists.
- **C-10** The the program integration agreement exclusion applies to fixtures, catalog text and examples. Herd stays "All rights reserved" (the program constraints); the installer bundles neither llama.cpp nor NVIDIA DLLs, and Full's FR-22 downloads them only on the user's action.
- **C-11 Herd desktop conventions.** E-09: the memory files are not on this machine. These are derived from code by herd-release-readiness §6 and re-checked here; they are the same conventions as SDD-02 §3.3 C-7 to C-12, and MS-5 writes them once into `docs/conventions.md`. Recovered memory files supersede this list where they differ.
  - Palette: zinc (neutral), sky (primary action, navigation), cyan (running, healthy), orange (warning, starting, stopping) and rose (error, destructive) only. A count over `ui/` finds 321, 46, 34, 52 and 73 class uses, and none of green, amber, yellow, red or emerald [observed].
  - Confirmation is a two-click inline confirm, never `window.confirm` (none in `ui/` [observed]); the backend mirrors it with `confirm_*` statuses.
  - Drag regions are inline `WebkitAppRegion` styles rendered only on macOS (`ui/App.tsx:192-200`); Windows keeps native decorations.
  - Log lines are classified by content, never by stream; Herd's own lines start `[herd]` (`rs/commands/server.rs:161-168`).
  - Rust:
    - Thin commands return `HerdResult`.
    - Blocking work in async commands goes through `spawn_blocking`.
    - Decision logic sits in pure modules compiled and tested on every OS (`system::vulkan`, `doctor::linux`, `settings::unit`).
    - Every external tool runs with a timeout.
    - One-off OS calls go through a minimal shim (`rs/commands/server.rs:599-603`), `windows-sys` on Windows.
    - Error text says what to do next.
    - Only the exit watcher empties the server slot, and every lifecycle event carries the server id.
    - A second process (the launcher, later the daemon) only reads `settings.json` and `presets.json` (SDD-02 FR-11).
  - Frontend: one IPC seam, `ui/api/tauri.ts` (the only importer of `@tauri-apps` [observed]); one Zustand store; pages switched by a field, no router; payload fields snake_case, `invoke` arguments camelCase.
- **C-12 Effort ownership:** tier estimates, actual effort and program scheduling belong to the private program ledger; scope outside these tiers remains assigned to its owning component.

## 4. Design

### 4.1 Overview
Herd keeps one engine implementation. Windows already compiles `LlamaCpp` and names `llama-server.exe` (`rs/engine/mod.rs:13-16,53-54`; `rs/engine/llamacpp.rs:24-28`). The earlier implementation pointer "start at `engine/`" therefore leads to the module that needs the least change. Core's work sits in the platform layer:
- the six `cfg(not(any(macos, linux)))` stubs (`rs/commands/system.rs:606-626`; `rs/commands/doctor.rs:344-354`, `:458-464`; `rs/commands/settings.rs:1039-1067`);
- the two process fallbacks Windows reaches (`rs/commands/server.rs:580-583`, `:675-678`);
- engine discovery, the engine key and the disk-space check;
- the UI labels and the bundle.

No older Windows build of the desktop app exists, and the legacy batch TUI never launched a server (`aia-herd/docs/fedora-port-handoff.md:134-136`). Only `README.md` changed after the recorded Windows test run (`git diff --stat 9b35e77 HEAD`).

A graceful close already stops the engine: `RunEvent::Exit` runs `stop_on_exit` (`rs/lib.rs:44-48`, `rs/commands/server.rs:219-232`), and with no SIGTERM on Windows (`:675-678`) `stop_managed` kills the child at once. The Job Object exists for the hard cases that skip this path: a crash, `panic = "abort"`, `Stop-Process -Force`, and the end of a task. FR-11 therefore tests a hard kill, not End Task.

Full builds four capabilities on that core, each with its own tests: autostart that reports and repairs itself (FR-21); an OS-neutral installer that downloads or imports the pinned pair and records per-file digests (FR-22, FR-23), which SDD-02's MS-9 reuses on Linux; placement that budgets each card's real free VRAM (FR-24, FR-25); and Windows correctness with a binary trust rule (FR-12, FR-26, FR-27). Extended lets an unattended node recover by itself and rotate its key (FR-28 to FR-30).

```mermaid
flowchart LR
  ts[Task Scheduler logon task] --> la[herd.exe launcher mode]
  ui[Herd window] --> sv[Server commands]
  sv --> sp[Spawn helper with no console window]
  la --> sp
  sp --> key[engine.key owner only, passed by file path]
  sp --> job[Process wide kill on close Job Object]
  job --> eng[llama-server b12110 CUDA on 127.0.0.1 port 8080]
  eng --> g0[GPU 0]
  eng --> g1[GPU 1 also drives the desktop]
  ui --> hw[Hardware card and Doctor]
  hw --> smi[nvidia-smi CSV probe]
  hw --> cim[PowerShell CIM adapter names]
  hw --> ld[llama-server list devices]
  wsl[WSL2 clients and the gateway] -->|mirrored loopback with the key| eng
  ui --> fs[LocalAppData com.herd.app]
  la --> fs
  ui --> inst[Full engine installer with digest check]
  inst --> fs
```

**Sharing the GPUs with WSL2.** Python and agent work run in WSL2 on the same two cards, and nothing partitions VRAM between the host and WSL2 (windows-platform §7). The setup is SDD-00's: mirrored networking so WSL2 reaches `127.0.0.1:8080` (D-00.15; verify the host networking prerequisites), and one owner per GPU per mode (§7.4). Herd's part:
1. Herd's engine, started from the window or by the logon task, is the `serve`-mode owner of the cards it loads.
2. Before a WSL2 job in `train`, `vllm-dev` or `index` mode, stop the engine. Use `schtasks /end /tn "Herd Server (<USERNAME>)"` for a task-started engine, and `taskkill.exe /IM llama-server.exe /F` for one started from the window (the exit watcher reports it as an unrequested exit). Then confirm on the Doctor's per-GPU rows. SDD-00 §7.4 records both commands (CR-02).
3. To share in `serve` mode, pin the engine to one card with `--device CUDA0` in the preset's extra arguments, after MS-2 has confirmed which `nvidia-smi` index `CUDA0` is; FR-25 fixes the order in Full.
4. Judge free VRAM from `nvidia-smi` `memory.used`, never from CUDA's free figure (C-2; SDD-00 §7.1, CR-01).

Under the NAT fallback, the preset's host becomes the host's WSL address, with the engine key and a scoped firewall rule (SDD-00 §7.4), never `0.0.0.0`. The Herd window does not stop a server the task started. It shows a server Herd does not manage, and the port-in-use message names `schtasks /end`, as Linux does (`rs/commands/server.rs:463-483`).

```mermaid
sequenceDiagram
  participant TS as Task Scheduler
  participant L as herd.exe launcher
  participant P as presets.json
  participant E as llama-server
  participant G as Herd window
  TS->>L: sign-in trigger runs serve-preset with the bound id
  L->>P: read the preset by id
  L->>L: wait up to 300 s for the binary and the model
  L->>E: spawn with no console window inside the job and with the key file
  E-->>L: output appended to autostart.log
  G->>E: status probe on the preset port with the key
  E-->>G: answers, so the window shows a server Herd does not manage
  TS->>L: schtasks end
  L-->>E: job closes and the engine exits
```

### 4.2 Design decisions

**D-01.2 Autostart design** (resolves research-conflicts item 3).

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. The task runs `llama-server.exe <args>` directly, as macOS and Linux do (`rs/commands/settings.rs:408-419`, `:677-722`) | About 2 h (herd-backend-map work list). Arguments are frozen in the task, so drift needs a rebuild-and-compare. Needs `--log-file`. A console window appears, and closing it kills the server [unverified] | A visible console |
| B. The task runs `herd.exe --serve-preset <id>`, a launcher mode in Herd's GUI-subsystem executable (`rs/main.rs:1`) | The launcher is 3.0 h of MS-4 (argument parsing before Tauri, its own tokio runtime, the file wait, log rotation and exit codes), about 2.5 h more than A [estimate]. Reuses MS-1's spawn helper, the job and the key. No argument drift by construction | No console. `schtasks /end` ends the engine through the job. One place builds the command |
| C. `conhost.exe --headless llama-server.exe <args>` | No Herd code | Rests on an undocumented switch [unverified] |
| D. HKCU Run key or `tauri-plugin-autostart` | About 1 h; no status, no restart, starts the app window | Not Task Scheduler, which the program integration agreement names |

**Recommendation (PROPOSED): B, with A as the fallback** if the spike or MS-4 shows that the launcher cannot run from the task. D applies only if the spike shows a non-elevated logon task cannot be registered; that is a deviation from the program integration agreement that the maintainer approves. Registration is `schtasks.exe /create /xml <file> /tn <name> /f` with the C-6 settings. `schtasks /sc onlogon` means "any user" and should be refused without elevation (inferred from MS-TSCH, windows-platform §4). Why: B is the only option with no console window that rests on documented behavior, and it removes preset drift instead of detecting it; Full's FR-21 then reports the drift that remains (a changed default preset, a moved `herd.exe`).

**D-01.3 Engine build and provenance** (SDD-00 §7.1 leaves the pin to SDD-01).

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. Keep `b8702` at `C:\llama.cpp\build\bin` | Zero work. Predates the Qwen3 tool-call handler that P3-04 needs (local-engine-agent-protocol Contradicts 3), and serves `/v1/models` without the key | Every authenticated user can modify the folder (`Authenticated Users:(I)(M)` [observed]) |
| B. Pin `b12110` (= `v0.9.0`), CUDA 13.4 pair, installed by hand into the engines folder and hash-checked (C-3); Herd prefers the pinned folder and warns on any other build (FR-1, FR-3) | 0.5 h by hand, plus the resolver work in MS-2 | A named stable release in a folder only the user, SYSTEM and Administrators can write [observed] |
| C. B, plus Herd's own install: the pinned pair downloaded with sizes and digests compiled in, a mirror setting, an offline import, per-file digests recorded (FR-22, FR-23) | 9.5 h in Full MS-7 [estimate; herd-windows-legacy D1-B 6–10 h, herd-backend-map D7-C 4–6 h, plus the manifest]. It must name a `b<N>` tag, because `releases/latest` carries no binaries | A first run without a terminal; air-gapped sites import the same files; the digest, not the host, is the authority |
| D. Bundle the engine in the installer | About 593 MB per installer; the CUDA EULA's redistribution conditions apply (windows-platform §6) | Air-gapped installs |

**Recommendation (PROPOSED): B in Core, C in Full.** Why: B gives P3-04 and SDD-00's registry a named build (`engine_build: b12110`) at no network cost, and the 13.4 asset is the only Windows CUDA asset with Blackwell kernels (windows-platform §1). Pin-first resolution keeps the registry and the EvalManifest honest when a newer build is unzipped beside it. C spares a stranger the manual download, unzip and hash check without weakening provenance: with the digests compiled in, the pin moves only with a Herd release, which matches "move to a later build only for a named fix" (local-engine-agent-protocol default A), and the import keeps air-gapped sites equal (SDD-00 §2.2 item 3). D stays out for its size and the EULA paperwork.

**D-01.4 Settings, presets and logs folder** (resolves research-conflicts item 1; same choice as SDD-02 D-02.8).

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. Roaming `%APPDATA%\com.herd.app`, as coded (`dirs::config_dir()`, `rs/commands/settings.rs:117`, `rs/commands/presets.rs:38`) | Zero work | Absolute, machine-specific paths (engine path, model paths) roam to machines that lack them |
| B. Local `%LOCALAPPDATA%\com.herd.app` via `dirs::config_local_dir()` | Two call sites, about 0.5 h, and free now because no Windows data exists [observed]. On Linux and macOS, `config_local_dir()` returns `config_dir()` (`dirs-5.0.1/src/lin.rs:10`, `mac.rs:10-11` in the local cargo registry) | Machine-bound settings stay on the machine; settings, logs, engines and the key sit in one folder IT can find |
| C. Settings Roaming, logs and engines Local (windows-platform paths table) | Zero code for settings; two folders | Roamed settings point at Local engines that other machines lack |

**Recommendation (PROPOSED): B.** Why: it is the only option where nothing machine-specific roams, it changes no macOS or Linux path, and it costs nothing before the first Windows run. Consequence: Tauri's WebView2 profile and the uninstaller's optional data deletion both use `%LOCALAPPDATA%\<identifier>`. While the identifier is `com.herd.app`, that is Herd's folder too; D-01.9 separates them.

**D-01.5 Multi-GPU data shape and detection source** (resolves research-conflicts item 2). Author's recommendation, PROPOSED; the maintainer may overrule.

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. Aggregate into the existing single-GPU fields only (herd-windows-legacy D5-A) | About 1 h; P5-01 must add the list later (4 h instead of 1 h: herd-vllm-multimodel-worklist V10) | Hides the card that drives the desktop |
| B. Additive `gpus` list plus aggregates, OS-neutral parser (herd-backend-map D2-B) | About 1.25 h of data work and 1 h of UI; macOS and Linux return an empty list | Per-card view; the same shape serves 4–8 GPU nodes |
| C. Replace the single fields with the list | Touches macOS and Linux code untestable here | As B |

Detection uses `nvidia-smi` CSV for every NVIDIA fact. CIM only names PCI adapters when `nvidia-smi` is missing or fails (FR-5; herd-backend-map D3-D). NVML through `nvml-wrapper` adds FFI for no gain here. **Recommendation: B with `nvidia-smi`.** Why: `nvidia-smi` is the only verified VRAM source on this machine, and the OS-neutral parser saves P5-01 about 3 h.

**D-01.6 Launch defaults on discrete VRAM.** Author's recommendation, PROPOSED; the maintainer may overrule. Herd's defaults `ctx_size 32768` and `n_gpu_layers 999` (`rs/commands/settings.rs:51-52`) switch off llama-server's `--fit` for both values.

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. Keep 32768 and 999 | Zero work; a model larger than VRAM fails or spills into system memory [unverified] | Catalog entries 1 and 2 look broken |
| B. Both unset | About 0.5 h. On a tight fit the context drops silently to the 4096 floor before any layer leaves the GPU (herd-windows-legacy D6) | Unknown context for clients |
| B2. GPU layers unset, context 16384 explicit; `-ngl 999` when the binary lacks `--fit` [choice] | About 0.5 h; `--fit` moves layers, never context (verified at `b8702`; re-checked at `b12110` in MS-2) | Known context; layers fitted to the cards |
| C. Port the legacy five-attempt ladder | A new start-and-retry lifecycle | No gain over B2 |

**Recommendation: B2 on Windows only.** Why: clients need a known context, and the engine is better than Herd at placing layers. The `-ngl 999` fallback honors the fact-check condition that layers may be left unset only when `--help` lists `--fit`. Because `--fit` budgets against CUDA's free figure, FR-9 checks the display card directly (C-2). The gateway's agent preset (`--parallel 4 --no-kv-unified --fit off`, local-engine-agent-protocol option E) belongs to SDD-10 and is not a Settings default.

**Full extension (FR-25).** At `c5ce4bc22`, `--fit` budgets each device's reported free memory minus a per-device `--fit-target` margin (local checkout: `common/arg.cpp:2424-2447`; `src/llama.cpp:184-277`, `:514` [observed]). The reported figure leaves out the desktop's share (C-2), so a margin of 1,024 MiB (the default) plus each card's `nvidia-smi` `memory.used` puts it back, and `CUDA_DEVICE_ORDER=PCI_BUS_ID` makes `CUDA<n>` match `nvidia-smi` index n. The alternatives are nothing beyond FR-9's documented preset (a stranger's display card then spills without notice) or a weighted `--tensor-split` suggested for the user to apply (it ages as desktop use changes). Automatic margins follow the desktop at every launch; presets that turn `--fit` off keep FR-9 run 2's weighted split and SDD-10 FR-18's step-down. MS-8 re-checks the semantics at `b12110`.

**What waits** (the rest of the single-GPU, unified-memory assumptions):
- Per-GPU pinning in the UI and multi-model placement: SDD-04 (FR-3; P5-07).
- A warning when a model exceeds free VRAM, and the fits-first catalog order: FR-24 and FR-26 (Full).
- Filling `gpus` on Linux + NVIDIA: SDD-04 MS-1.

The Doctor's RAM thresholds (64 and 32 GB, `rs/commands/doctor.rs:170-188`) stay, because they grade system RAM, which on Windows is what they claim to grade.

**D-01.7 Models folder** (resolves research-conflicts item 4). Author's recommendation, PROPOSED; the maintainer may overrule.

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. `%USERPROFILE%\models` as coded (`rs/commands/models.rs:229-245`) | Zero work; `C:` has 230 GiB free [observed] | Models on the system drive |
| B. A, plus a documented junction (`mklink /J`) to another local volume and one junction test | About 0.25 h in MS-2; mirrors the settled Linux choice, "a symlink, with no Herd setting" (`aia-herd/docs/fedora-port-handoff.md:59,152`) | A manual step; fine for one workstation |
| C. A models-directory setting | SDD-02 D-02.13 (Full MS-6, its FR-22, 2.5 h), which SDD-03's daemon reads; it touches all three OSes and reopens the Linux decision | What a service-account node needs |

**Recommendation: B for P1-02; C is SDD-02's decision for the maintainer.** Why: no code churn here, it keeps the choice the maintainer made for Linux, and one models resolver for every OS belongs to the component that owns all three.

**D-01.8 Supervision primitive.** Author's recommendation, PROPOSED; the maintainer may overrule.

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. `windows-sys` 0.61 (already locked): `CreateJobObjectW`, `SetInformationJobObject` with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, `AssignProcessToJobObject`; `CREATE_NO_WINDOW` | About 40 lines of `unsafe` in one module, plus a test | No new crate; Microsoft-maintained; MIT OR Apache-2.0 |
| B. `win32job` 2.0.3 | About 20 lines; one more crate, last released 2025-05-15; dropping its `Job` early kills the server (windows-platform §3) | One more crate to vet |
| C. `process-wrap` 10.0.1 | Race-free suspended spawn; replaces the `Child` that the exit watcher owns | Best for engines that spawn children at once |

**Recommendation: A, with one job created at the first engine spawn and held in a static for Herd's lifetime.** The OS then closes it, and kills the engine, whenever Herd ends. Only engine children join it, never Herd itself, so a future updater's installer cannot die with it. Children of a process in a job join it by default (windows-platform §3), so a router's model processes (SDD-04 FR-18) die with it too. If creation or assignment fails, Start fails closed (FR-11). Stop stays `TerminateProcess` (`child.kill()`, `rs/commands/server.rs:297`), because llama-server persists nothing on shutdown (windows-platform §3). Why: it matches the repo's shim-not-crate convention (C-11) and adds no crate. It is Herd's first target-specific dependency (`tauri/Cargo.toml:16-26` has none). SDD-04 revisits C if an engine spawns children before assignment.

**D-01.9 Identifier for the first installer** (the same question as SDD-02 D-02.4; one registration in `DECISIONS.md`).

| Option | Implementation effort | On-prem buyer |
| --- | --- | --- |
| A. Keep `com.herd.app` (SDD-02 E1) | 0 h; a build warning about the `.app` suffix | The uninstaller's "Delete the application data" box is unticked by default. Ticked, it runs `RmDir /r "$LOCALAPPDATA\${BUNDLEID}"` and `"$APPDATA\${BUNDLEID}"` ([tauri-cli-v2.10.1 `installer.nsi`](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.10.1/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi), Section Uninstall). With this identifier that is Herd's own folder: settings, presets, the 593 MB of engines and `engine.key`. The logon task stays registered |
| B. `io.github.cjosewski.herd`, set in `tauri.conf.json` in MS-4 with `publisher` explicit (SDD-02 E2) | Minutes. Herd's folder stays `com.herd.app` because the code hard-codes it (C-4), so the box removes only the WebView2 profile. The identifier is shared by every OS, so the macOS bundle id and the Linux package metadata change too, before any release (the C-7 exception) | A stable id from the first installer; uninstall cannot take the engine or the key |

**Recommendation (PROPOSED): B.** Why: it is a one-line change now and a migration after the first release, and it keeps a ticked checkbox from deleting a hash-checked engine and the key. **Default if no answer: B**; SDD-02 v0.3 registers the same default, so `DECISIONS.md` holds one.

**D-01.16 Core delivery ordering.** Program schedule choices are maintained by the private program owner. Technical ordering is MS-1 through MS-3 for serving, then MS-4 and MS-5 for autostart, packaging and regression; downstream work must wait for its required evidence. Windows Core is accepted as recorded in §1.

### 4.3 Data model owned by this component
These are Herd-internal shapes, not SDD-00 contracts.

| Shape | Fields (type) | Notes |
| --- | --- | --- |
| `GpuInfo` (Rust in `rs/commands/system.rs`, mirrored in `ui/api/tauri.ts`) | `index` (u32), `name` (String), `uuid` (String), `pci_bus_id` (String), `driver_version` (String), `memory_total_bytes` (u64), `memory_used_bytes` (Option u64), `memory_free_bytes` (Option u64, from `memory.free`; unknown when above the total), `compute_capability` (Option String, as printed, e.g. `"12.0"`) | From one `nvidia-smi` row; `[N/A]` becomes None |
| `HardwareInfo.gpus` | Vec of `GpuInfo` | New field, filled in the shared constructor (`rs/commands/system.rs:95-124`) from a new `platform_gpus()`, empty off Windows. Windows also sets `gpu_name` (`2 × <name>` when the names match, else joined with ` + `), `gpu_memory_bytes` (the sum) and `gpu_integrated` `Some(false)` |
| `AutostartStatus.kind` | adds `"scheduledtask"` (Rust, and the TS union at `ui/api/tauri.ts:223`) | `path` and `label` = the task name. `loaded` = the bound preset's port answers while Herd's own slot is empty. `file_wait_secs` = 300. `unit` and `conflict` None. Full adds `last_run` (the record below) and `drift` (`in_sync`, `preset_changed`, `exe_moved`, `task_missing`, `record_missing`) |
| `autostart.json` | `task_name`, `preset_id`, `preset_name`, `exe_path`, `installed_at` (RFC 3339) | Written only after `schtasks /create` succeeds. Status reads the binding from it; FR-21 compares `exe_path` with the running executable |
| `autostart-last.json` (Full) | `started_at`, `ended_at` (RFC 3339), `engine_pid` (u32), `build` (u32), `preset_id` (String), `exit_code` (Option i32), `reason` (`exited`, `preset_missing`, `files_missing`, `watchdog`, `refused`, `policy_stop`) | Written by the launcher at start and at exit (FR-21, FR-28) |
| `engine.key` | One line: 64 lowercase hex characters (32 bytes from `BCryptGenRandom`), ACL: the current user only | Created on first Windows Start; never logged, never on a command line |
| `herd-manifest.json` (Full), one per build folder | `build` (u32), `variant` (`win-cuda-13.4-x64`), `source` (`download` with the mirror URL, or `import` with the folder), `assets[]` `{name, size, sha256}`, `files[]` `{path, size, sha256}`, `installed_at` | Written last, after the rename; FR-23 reads it. It detects change, not a determined attacker: whoever can write the folder can rewrite it, which is why FR-27 guards the folder |
| `PINNED_ASSETS` (Full, a code constant) | Per asset: file name, size, SHA-256 (C-3) | One table per OS variant; SDD-02 MS-9 adds the Linux rows |
| Settings on Windows | `Settings::default()`: `ctx_size` Some(16384), `n_gpu_layers` None, all else as today. Full adds `engine_mirror_url` (Option String; unset means the GitHub release download base) on every OS | A `cfg(windows)` default; macOS and Linux keep `rs/commands/settings.rs:45-58` |

Illustrative `GpuInfo` (synthetic identity): `{"index":1,"name":"NVIDIA GeForce RTX 5070 Ti","uuid":"GPU-example-…","pci_bus_id":"00000000:04:00.0","driver_version":"616.92","memory_total_bytes":17094934528,"memory_used_bytes":5664407552,"memory_free_bytes":null,"compute_capability":"12.0"}` (16,303 MiB and 5,402 MiB [observed]).

### 4.4 Interfaces
**Consumes.**
- SDD-00 §5.13: the workstation entry must be able to say `engine: llama.cpp`, `engine_build: "b12110"` (D-01.3), `models[].readiness` `{path: "/health", expect: http_2xx}` (`rs/engine/llamacpp.rs:1051-1053`) and `auth.kind: bearer`, with the secret imported from `engine.key` by `aia-gateway keys engine <endpoint_id> --import <path>` (SDD-00 D-00.5 as merged by CR-03; SDD-10 D-10.4).
- SDD-00 D-00.5 (an engine key on every llama.cpp engine), D-00.15 and §7.4 (networking and GPU modes), C-25 (logging).
- SDD-02 D-02.4 (identifier, as D-01.9); SDD-02 FR-13's `logging::init` for the launcher once P5-04 MS-3 lands.
- From the OS, by absolute path under `%SystemRoot%\System32`: `nvidia-smi.exe`, `WindowsPowerShell\v1.0\powershell.exe` 5.1, `schtasks.exe`, `icacls.exe`.

**Produces.**

| Interface | Signature or shape | Consumers |
| --- | --- | --- |
| Launcher mode | `herd.exe --serve-preset <preset-id>`; 0 = stopped; 1 = failure, including any engine exit other than 0 (its code logged; FR-28's watchdog also exits 1); 2 = preset not found or invalid arguments; 3 = binary or model still missing after 300 s; 4 = a non-loopback preset without confirmation or a verifiable key (SDD-02 FR-7), or a preset whose engine options act on this computer and nobody has confirmed; 5 = engine cleanup not confirmed; 6 = refused before start; 7 = stopped by a launch policy extension (SDD-02 FR-34). `herd.exe --acknowledge-policy-stop` clears the policy-stop record | The logon task; SDD-03 until its daemon owns boot-time start |
| IPC `get_hardware_info` | adds `gpus` | Dashboard; SDD-03's admin API later |
| IPC `get_autostart_status`, `install_autostart`, `uninstall_autostart` | `kind: "scheduledtask"` on Windows; Full adds `repair_autostart()` and the status fields `last_run` and `drift` | Settings page, Doctor |
| IPC `run_doctor_checks` | Core row ids `nvidia_driver`, `gpu_<index>`, `cuda_devices`, `engine_key`, and the pin check in `llama_server`; Full `vram_fit`, `engine_integrity`, `engine_trust`; Extended `wsl_networking` | Doctor page |
| IPC engine install (Full) | `install_engine({confirm})`, `import_engine({folder, confirm})`, `cancel_engine_install()`; events `engine://progress {asset, bytes_done, bytes_total}`, `engine://finished {build, path}`, `engine://error {message}` [choice] | Doctor and Settings pages |
| Rust `engine::install` (Full) | `install_pinned(assets: &[PinnedAsset], source: Source, dest: &Path, verify: impl Fn(&Path) -> HerdResult<()>, progress: impl Fn(Progress), cancel: &CancelToken) -> HerdResult<InstalledBuild>` [proposed signature]; OS-neutral apart from the `verify` hook | SDD-02 FR-28 (the Linux asset) |
| IPC `rotate_engine_key({confirm})` (Extended) | Returns the import command to show | Settings page |
| Status probe | Sends `Authorization: Bearer <engine.key>` when the file exists; on every OS, 401 or 403 means running with an unknown model id | Dashboard; SDD-02 §4.4; SDD-03 FR-21; SDD-04 |
| Files | `%LOCALAPPDATA%\com.herd.app\engine.key`; `logs\autostart.log` (rotated to `autostart.1.log` above 10 MB at launcher start [choice]); `autostart.json`; `autostart-task.xml`; Full `autostart-last.json` and `herd-manifest.json` | The gateway's import (SDD-10); the maintainer; SDD-02's logging and support bundle |
| Task | `Herd Server (<USERNAME>)` in the Task Scheduler root | Task Scheduler; the SDD-00 §7.4 mode switch |
| HTTP | Unchanged: the engine's OpenAI-compatible API on `127.0.0.1:8080`, behind the key except `/health`; Herd has no listener (SDD-00 §3.1) | The gateway (SDD-10), WSL2 clients |

### 4.5 Failure handling

| Failure | Behavior |
| --- | --- |
| `nvidia-smi` missing | `gpus` empty. CIM names the adapters (FR-5). Doctor `nvidia_driver` Fail: install the NVIDIA driver (580 or newer) |
| `nvidia-smi` times out or exits non-zero | Probe `Failed(reason)`; Doctor Warn with the reason; the Dashboard shows no VRAM |
| Driver below 580 | Doctor Fail: the CUDA 13.4 build needs 580 or newer; R615 is the matching branch |
| No `llama-server` | Start refused; Start and Doctor name the C-3 assets and the engines folder; Full offers Install and Import |
| A build other than the pin is resolved | Doctor Warn naming `b12110` and the resolved build. With GPU layers unset and no `--fit` in `--help`, the launch passes `-ngl 999` (FR-8) |
| No `CUDA<n>:` line from `--list-devices` | Doctor Fail: a Vulkan or CPU build, or the `cudart` DLLs are missing beside `llama-server.exe` |
| Job creation or assignment fails | The child is killed; Start is refused with the OS error and "Herd cannot guarantee the engine stops with it" (FR-11) |
| `engine.key` cannot be created or restricted | Start is refused with the path and the `icacls` exit code; a half-written key file is deleted |
| Port taken | Start refused. On Windows the message names `Herd Server (<USERNAME>)` and `schtasks /end` (`rs/commands/server.rs:463-483`); Full also names excluded port ranges (FR-26) |
| Download larger than the free disk space | Refused before any file is created (FR-20) |
| Model larger than free VRAM | Core: `--fit` moves layers to the CPU (slow), with no warning; FR-9 covers the display card's hidden share at acceptance. Full: FR-24 warns before Start, and FR-25's margins keep the desktop's share free |
| A card overcommitted after Ready (Full) | A `[herd]` line and a Dashboard warning naming the card; the engine keeps serving |
| Herd crashes or is hard-killed | The job closes and the engine dies (FR-11) |
| Stop | `TerminateProcess`; the exit reads "exited with code N" until FR-12 (Full) |
| Launcher: preset gone, files missing, engine exits | Exit 2, exit 3, or exit 1 when the engine exits with any code but 0 (its code in the `Engine exited.` record); each recorded in Herd's log (SDD-02 FR-13), not in `autostart.log` |
| Launcher: a launch policy extension refuses, times out, fails or returns a decision Herd cannot read | No engine starts. A transient refusal is checked again every 10 s for up to the re-check window (120 s unless the composition root sets another, SDD-02 FR-34); then exit 6 with a `Launch refused.` record in Herd's log |
| Launcher: a launch policy extension stops the engine | The engine is killed; exit 7 with an `Engine stopped by launch policy.` record in Herd's log, while the reason stays in `policy-stop.json`; the next start of the same launch exits 6 until the stop is acknowledged or the configuration changes |
| A required extension is missing, or the machine's launch policy file cannot be trusted | Every start is refused: Start shows the decision, and the launcher exits 6 before it reads the preset |
| `schtasks` fails (access denied, bad XML) | Install returns its exit code and a hint; `autostart.json` is not written, so nothing is half-installed |
| Herd uninstalled while the task is installed | The NSIS script's `CheckIfAppIsRunning` ends a running launcher, and the job takes the engine with it. Until SDD-02 FR-15's pre-uninstall hook lands, the task stays registered and points at a deleted `herd.exe`; checklist item 10 records `schtasks /query` after uninstall, and FR-21 (Full) reports the state |
| Herd reinstalled elsewhere | The task still points at the old `herd.exe`; Remove and Install refresh it; FR-21 (Full) detects it and offers Repair |
| Resume from sleep or hibernate | A logon task does not fire on resume, and CUDA state after S3 or S4 is unknown (windows-platform §7). Core: the status probe shows what answers; run Doctor before relying on the engine. Extended: FR-28 checks with a completion and restarts the engine |
| Status probe gets 401 or 403 | Counted as a running server with an unknown model id (FR-13) |
| Engine download blocked or unreachable (Full) | Install fails with the host and the status; the message names Import and the mirror setting; nothing is left in `engines\` |
| Size or digest mismatch, a cancel, or no CUDA device after unpack (Full) | The staging folder is deleted; the error names the asset and both digests, or the driver floor |
| Integrity mismatch (Full) | Doctor `engine_integrity` Fail naming the first changed file. Start still runs [choice]: the trust rule decides what may run, and a reinstall restores the files |
| Untrusted candidate (Full) | Skipped with a note, as on Unix; a Settings or `PATH` hit gets an `engine_trust` Warn |

### 4.6 Governance and security
- **Engine port.** Loopback by default (NFR-2), and an engine key on every Windows launch, per SDD-00 D-00.5 and C-8 (FR-13).
  - Herd passes the key by absolute path (`%USERPROFILE%\AppData\Local\com.herd.app\engine.key`). Extra arguments are split without expanding environment variables (`rs/engine/llamacpp.rs:414-435`), so a `%LOCALAPPDATA%` form would reach llama-server literally.
  - Never `--api-key <value>`: a command line is visible in Task Manager and in a task definition (windows-platform §1).
  - The key file needs its own ACL because `%LOCALAPPDATA%` grants inherited read to a local sandbox-accounts group used by a coding-agent tool [observed]. Those accounts are exactly the "other local processes" D-00.5 means; under mirrored networking, every WSL2 process shares the loopback too.
  - `/health` stays public, so readiness is unaffected. The gateway imports its copy of the key (SDD-10 D-10.4).
- **Binary planting.** The Windows trust check is a no-op (`rs/engine/llamacpp.rs:252-255`), and the resolver walks every ancestor of the executable and working directory (`:124-143`). `C:\` lets any authenticated user create folders [observed], so FR-1 searches no ancestor roots on Windows, and FR-10 runs system tools by absolute path. Full's FR-27 adds the ACL trust rule; SDD-03's Windows service waits for it.
- **Engine provenance (Full).** FR-22 downloads only the compiled-in pair, from the configured mirror, after a confirm, and checks size and SHA-256 before any file reaches a build folder; the import applies the same checks. `herd-manifest.json` records per-file digests (FR-23). It detects accidental or casual change only: whoever can write the build folder can rewrite the manifest, so FR-27 is what keeps other principals out of that folder.
- **Least privilege.** A per-user NSIS install, a `LeastPrivilege` task, and engine children alone in the job.
- **Audit and routing.** P1-02 writes no audit record; Herd's audit log is P5-06 (SDD-03). Models are reached only through the gateway (SDD-00 C-8); Herd stays out of the request path.
- **Logs.** `autostart.log` holds engine output, labeled as an engine log (SDD-00 C-25). llama-server logs the last four characters of a configured key at startup (`tools/server/server-http.cpp:131` at `c5ce4bc22` [observed]), which reveals 16 of 256 bits. Presets should not raise llama-server's log verbosity, which may write request content [unverified]. The logging facade is SDD-02's.
- **Key rotation (Extended).** FR-29 sets the ACL on the temporary file before the rename, so the key is never readable by others, and the gateway re-imports it (SDD-00 D-00.5).
- **Licensing.** llama.cpp is MIT and installed by hand in Core; in Full, Herd downloads it and NVIDIA's `cudart` and `cublas` DLLs at the user's request and bundles neither, so the CUDA EULA's distribution conditions do not arise (windows-platform §6). `windows-sys`, dirs and `sha2` are MIT OR Apache-2.0, tauri Apache-2.0 OR MIT, sysinfo MIT (local cargo registry manifests). The unzip crate is chosen at MS-7 under SDD-00 C-15 [unverified].

### 4.7 Technology choices

| Dependency | Version floor (verified) | License | Why this one |
| --- | --- | --- | --- |
| llama.cpp `llama-server`, prebuilt `win-cuda-13.4-x64` plus `cudart` | `b12110` = `v0.9.0`, 2026-11-04 (C-3) | MIT | Blackwell kernels, Qwen3 tool-call handler, `/v1/models` behind the key, stable release |
| `windows-sys` | 0.61.2, already in `Cargo.lock`; Core features `Win32_Foundation`, `Win32_Security`, `Win32_Security_Cryptography`, `Win32_System_JobObjects`, `Win32_System_Threading`; Full adds `Win32_Security_Authorization` (`GetNamedSecurityInfoW`) for FR-27 (all in 0.61.2's manifest [observed]) | MIT OR Apache-2.0 | Job Object, creation flags, `BCryptGenRandom` and ACL reads without a new crate (D-01.8) |
| dirs | 5.0.1 (locked) | MIT OR Apache-2.0 | `config_local_dir()` (D-01.4) |
| `sha2` (Full) | 0.10.9, locked as a transitive dependency; becomes a direct one | MIT OR Apache-2.0 | Streaming SHA-256 for FR-22 and FR-23 |
| An unzip crate (Full) | Chosen at MS-7 [unverified] | Must be MIT or Apache-2.0 (SDD-00 C-15) | OS-neutral unpack, so SDD-02 MS-9 reuses the module |
| Tauri NSIS bundler | tauri 2.10.3, CLI 2.10.1 (locked) | Apache-2.0 OR MIT | Per-user install with no WiX. Configured in `tauri/tauri.windows.conf.json`, which Tauri merges into `tauri.conf.json` by JSON Merge Patch, replacing arrays whole ([configuration files](https://v2.tauri.app/develop/configuration-files/)) |
| `nvidia-smi` | Ships with the driver; qualify the installed version at `C:\Windows\System32\nvidia-smi.exe` [observed] | NVIDIA driver terms; not redistributed | The only verified VRAM source (D-01.5) |
| `schtasks.exe`, `icacls.exe`, PowerShell 5.1 CIM | Inbox | Inbox | Per-user logon task; key ACL; adapter names |

### 4.8 Repository shape
Where the work lands; the conventions are in C-7 and C-11.
- **New `rs/process.rs`:** `hide_console(&mut std::process::Command)`, a no-op off Windows (tokio commands pass `as_std_mut()`, already used at `rs/commands/server.rs:612`); `system32(name)` for absolute tool paths; a `cfg(windows)` job module.
- **New `rs/launcher.rs`:** called from `rs/lib.rs` `run()` before the Tauri builder when `--serve-preset` is present. It builds its own `ServerConfig` from the preset instead of refactoring the Linux unit code (C-7); SDD-03 MS-1 later moves this code into `herd-core`. Full adds the run record; Extended the watchdog.
- **New `cfg(windows)` `engine_key` module:** creates and restricts the key and decides whether to inject it; the decision is a pure function over the extra-args words, tested on every OS. It is called from `LlamaCpp::build_command` (`rs/engine/llamacpp.rs:865-874`), the one builder that both the window and the launcher use, and from the status probe, whose 401 rule is OS-neutral.
- **`rs/commands/system.rs`:** a pure `nvidia` module beside `vulkan`, the Windows probe, `platform_gpus()`, the CIM fallback; Full adds the pure `vram` verdicts of FR-24.
- **`rs/commands/doctor.rs`:** a pure `windows` module beside `linux`, plus the Windows rows; a `"scheduledtask"` arm before the systemd fallback (`:734-751`); `list_server_devices` widened from Linux to `not(macos)`.
- **`rs/commands/settings.rs`:** a pure `task` module beside `unit` (XML text, escaping, task name; Full adds the export parser for drift); the Windows autostart, replacing `:1039-1067`; the per-OS default.
- **`rs/commands/models.rs`:** the verbatim-path volume match of FR-20.
- **`rs/engine/llamacpp.rs`:** the Windows search order with `PINNED_BUILD`, a new `ServerSource` variant and the not-found text; `AMD_VULKAN_ICD` set on Linux only (`:677`, `:873`; also `rs/commands/doctor.rs:504`); a `fit` field on `HelpFlags`; Full adds FR-25's margins in `build_command` and the Windows `untrusted()` behind a pure `acl` verdict module.
- **New `rs/engine/install.rs` (Full):** the OS-neutral installer, the Windows rows of `PINNED_ASSETS`, the manifest writer and verifier.
- **Pure modules** carry `#[cfg_attr(not(windows), allow(dead_code))]`, as `vulkan` does for Linux.
- **`rs/commands/server.rs`:** the spawn helper, job assignment, the port message, and the key and 401 rule in the probe; Full adds `PermissionDenied` handling (`:443`).
- **`rs/commands/presets.rs`:** `config_local_dir()`.
- **`tauri/Cargo.toml`:** the description and `[target.'cfg(windows)'.dependencies]`; Full adds `sha2` and the unzip crate.
- **`tauri/tauri.conf.json`:** the identifier and `publisher` per D-01.9.
- **New `tauri/tauri.windows.conf.json`:** sets `bundle.targets: ["nsis"]` and `bundle.windows.nsis.installMode: "currentUser"`; it must not touch `app.windows`, an array that a platform file would replace whole; it keeps `tauri build` on Windows from attempting an MSI, which needs WiX 3 and the VBSCRIPT feature (windows-platform §6).
- **`ui/`:** `api/tauri.ts`, `components/HardwareCard.tsx`, `pages/{Dashboard,Presets,Settings}.tsx`; Full adds the install and drift controls in `pages/{Doctor,Settings}.tsx`.
- **Docs:** new `docs/conventions.md` (appended to instead if SDD-02 D-02.9's cleanup created it first); an appended Windows section and a pointer in `CLAUDE.md`; `README.md`; `docs/fedora-port-handoff.md` deleted; Full adds `docs/multi-gpu.md`.

## 5. Program-owned work breakdown

Milestone identifiers (MS, CT and L), tier estimates, funding caps, prerequisite checklists and allocation records are maintained in the private program companion with this SDD identifier. References to §5 and its subsections mean that ledger. Obtain its approved prerequisites before implementation or paid qualification; this file alone does not authorize spending.

## 6. Test and evaluation plan
- **Unit, every OS** (pure modules):
  - The `nvidia` parser: this host's two rows, `[N/A]`, CRLF, trailing spaces, empty output, a malformed row.
  - The CIM JSON parser: one object, an array, virtual adapters dropped, an NVIDIA adapter without a driver.
  - `doctor::windows` verdicts at the FR-3 and FR-7 boundaries.
  - The `task` XML builder: the C-6 elements are present; `&`, `<`, `>` and quotes are escaped in paths and preset names; only the preset id appears in arguments. Full: the export parser and the five drift states.
  - Per-OS `Settings::default()`; the `--fit` fallback against help text with and without `--fit`.
  - The key-injection decision: no key in the extra args, `--api-key`, `--api-key-file`, and `--api-key=` forms; the 401 rule against a local stub socket (the pattern of the Range-resume tests, herd-release-readiness §2).
  - Resolver order with temp folders and per-OS expectations. The existing `resolver_order_settings_builds_path_home` test expects `Linux-AMD` builds and needs a Windows variant, including pinned-beats-higher and a planted ancestor binary.
  - Launcher argument parsing, exit mapping and log rotation.
  - Full: FR-24's fit and overcommit verdicts; FR-25's margin builder and the preset override; FR-27's ACL verdict on synthetic entries; `engine::install` against a stub HTTP server (a good pair, a changed byte, a truncated file, a cancel, a failing verify hook) and the manifest verifier. Extended: the watchdog against a fake engine; the `.wslconfig` parser.
- **Unit, Windows only:**
  - Closing a job ends its child (`cmd /c ping -n 30 127.0.0.1`, child gone within 2 s).
  - The path test of FR-14; FR-20's verbatim-path volume match.
  - Key creation in a temp folder, followed by `icacls` showing one grant.
  - Full: the ACL reader on a temp folder after `icacls` grants `Users` write.
- **Integration on the workstation:** the §8 checklist, on a release build wherever console behavior matters (a debug build keeps its own console: `rs/main.rs:1`).
- **Merge check (PROPOSED rule).** Before `windows-port` merges, run these:
  - `cargo test` on Windows.
  - `cargo test` on `main` and on the branch on Linux and macOS. If SDD-02 D-02.10 A has put `ci.yml` on the branch, its `ubuntu-22.04` and `macos-26` runners supply both. Otherwise: inside WSL2 Ubuntu from `git clone --branch <b> <workspace>/aia-herd ~/aia-herd-check`, which takes committed state onto ext4 without a push (the 2026-10-25 run recorded 130 green there, `aia-herd/docs/fedora-port-handoff.md:31-32`), and on the macOS qualification host from `origin` after the maintainer pushes the branch.
  - The `git grep` spawn listing, re-run and compared.

  Pass conditions:
  - Windows: zero failures.
  - Linux and macOS: the branch's failures are a subset of `main`'s.
  - If `main` does not compile on macOS (it never has been: `aia-herd/docs/fedora-port-handoff.md:33,148`), the branch adds no compiler error. Diff the `cargo build` error lists, and record macOS as not verified.

  Under D-01.12, if no macOS run exists within two days of MS-5, merge with macOS recorded as pending; CI runs it first.
- **Baselines and thresholds:** the Windows test count is at least the MS-1 baseline (expected 112) plus the new tests. NFR-5 governs cleanup and FR-9 (a) and (b) govern the split. FR-9's tokens per second for both runs become the baseline for P5-04 and for FR-25, whose default-settings run must come within 10% of run 2 [choice].

**Failure modes most likely to bite**
1. Engine orphaned after a Herd crash. Pinned by the Windows job test and FR-11's hard kill, whose `main` negative control shows the job is what removes the engine.
2. A console window from a missed spawn site. Pinned by the single helper, the saved and re-run `git grep` listing, and the release walkthrough recording.
3. A task that never fires, stops after 72 h, or refuses to start on battery. Pinned by the MS-1 spike, the `task` XML tests (C-6) and the sign-out-and-in check.
4. The wrong engine: the `winget` Vulkan build on `PATH`, the old `b8702`, or a newer unzipped build. Pinned by the resolver-order tests and the `cuda_devices` and pin rows; in Full, also by the integrity manifest and the trust rule.
5. Silent overcommit of the display card, because CUDA's free figure misses the desktop's 5.3 to 6.1 GiB (C-2). Pinned by FR-9 (a) and (b) and the weighted-split run; in Full, also by FR-24's post-Ready check and FR-25's margins.

## 7. Risks

| ID | Risk | Likelihood | Impact | Early signal | Mitigation | Fallback |
| --- | --- | --- | --- | --- | --- | --- |
| R-01.1 | A non-elevated logon task cannot be registered, or its XML is refused | Medium | No autostart on Windows | The MS-1 spike fails | Spike first; XML per C-6 | HKCU Run key launching `herd.exe --serve-preset`, recorded as a deviation from the program integration agreement for the maintainer |
| R-01.2 | The default split overcommits the display card, because CUDA does not see the desktop's VRAM | High when the display GPU has less than the required 512 MiB margin (C-2) | Slow generation through the driver's system-memory fallback | FR-9 (a) or (b) fails on run 1 | FR-9's weighted split becomes the Windows preset; FR-25's margins in Full. Optionally, set the NVIDIA "CUDA - Sysmem Fallback Policy" to "Prefer No Sysmem Fallback" for `llama-server.exe`, so overcommit fails at load [unverified, windows-platform §7] | Pin to `CUDA0` for models under 15 GiB; move displays to the iGPU [unverified that its outputs are wired] |
| R-01.3 | A shared-type change breaks macOS or Linux | Medium | Regression on machines untestable here | The merge check or CI fails on the branch only | C-7; additive fields; pure modules; CI on the branch (SDD-02 D-02.10) | Fix before merge; macOS pending under D-01.12 |
| R-01.4 | Core work competes with other prerequisite work | Program-owned capacity risk | Serving readiness or downstream delivery slips | The approved milestone allocation no longer covers remaining work | Preserve all technical acceptance requirements; program owner re-sequences work | Record the revised delivery plan without treating deferred scope as passed |
| R-01.5 | The `b12110` 13.4 pair does not run on driver 616.92 | Low | No pinned engine | `--list-devices` lists no CUDA device | Doctor rows | Point Settings at the `C:\llama.cpp` `b8702` build for P1-02 acceptance. Check the key on `/v1/chat/completions`, because `/v1/models` is public at `b8702` (`server-http.cpp:141-149` at `c5ce4bc22` [observed]), so FR-13's probe rule goes unexercised. Record that P3-04's build need is open |
| R-01.6 | A junction breaks discovery, download or delete [unverified] | Low | Models stay on `C:` | The junction test fails | Test with a small model first | Keep models on `C:` until SDD-02's models folder (D-02.13) |
| R-01.7 | Program availability delays required qualification | Program-owned capacity risk | Delivery slips | Qualification has no allocated slot | Complete spikes and engine preparation early | Program owner records revised sequencing while retaining acceptance requirements |
| R-01.8 | Task Scheduler does not restart the launcher after a non-zero exit [unverified] | Medium | No automatic restart, unlike Linux `Restart=on-failure`; FR-28's exit 1 then restarts nothing; exits 6 and 7 are safe either way, because `policy-stop.json` turns a restarted policy stop into exit 6 | Spike result | Record in `docs/conventions.md` | Accept in Core; in Extended, FR-28 restarts the engine inside the launcher instead of exiting |
| R-01.9 | The pinned nightly's assets move or vanish upstream, or a firm blocks GitHub (Full) | Low | FR-22 cannot download | A 404 or a TLS block during MS-7 | Keep the two C-3 zips on the NAS; the mirror setting; the import path | Import from the saved zips |
| R-01.10 | A Full heuristic misfires: FR-25's margins starve a card, FR-24 warns falsely, or FR-27 flags a folder IT considers safe | Medium | Slower serving or ignored warnings | MS-8's run is more than 10% slower than Core's run 2; the trust row flags the engines folder | Presets override every margin; outside the search the trust rule warns instead of refusing; tests on synthetic and real ACLs | Turn the margin off per preset with an explicit `--fit-target`; record exceptions in `docs/conventions.md` |

## 8. Acceptance checklist
Evidence goes under `<workspace>\docs\gates\P1-02\` (plan-analysis §11; SDD-00 C-30, with its P1-02 exception). The milestone that saves each item is given in brackets. Items 1 to 16 are Core and decide P1-02's completion; 17 to 21 are Full; 22 and 23 are Extended.
1. [MS-1, MS-5] `cargo test` on Windows: output saved, zero failures, a count at least the baseline plus new tests.
2. [MS-5] Merge check (§6): the Linux and macOS outputs for `main` and the branch (CI runs, or WSL2 and the macOS qualification host), with the comparison and the re-run `git grep` listing.
3. [MS-2] Engine pin: `Get-FileHash` output matching C-3; a Doctor screenshot showing `b12110`, the engines-folder source and the `cuda_devices` row.
4. [MS-3] Doctor screenshot: driver, both GPUs at capability 12.0, `engine_key`, every row Pass; the CIM parser and missing-probe test output (FR-5).
5. [MS-3] Dashboard screenshot: CUDA label, two GPU lines, `2 × NVIDIA GeForce RTX 5070 Ti`.
6. [MS-2] FR-9:
   - `nvidia-smi --query-gpu=index,memory.used,memory.total --format=csv` before load, after load and after Stop, each pair within 60 s;
   - the startup log excerpt showing every layer offloaded;
   - the display card's margin of at least 512 MiB;
   - the chat completion JSON;
   - tokens per second for runs 1 and 2;
   - the `CUDA0` mapping.
7. [MS-1, MS-4] Orphan check: `Get-Process llama-server` output after `Stop-Process -Force` on Herd and on the launcher, and the same command's output on `main` (negative control). End Task is an extra check only.
8. [MS-4] Autostart install from the maintainer's unelevated session:
   - `schtasks /query /tn "Herd Server (<USERNAME>)"` exit code 0;
   - a Settings screenshot (Installed, bound preset);
   - after sign-out and sign-in, `curl http://127.0.0.1:8080/health` returns 200 with no window visible (short recording), and `/v1/models` returns 401 without the key;
   - an `autostart.log` excerpt.
   - **Owner evidence-format amendment, 2026-11-07:** the owner accepted their direct no-window observation plus the saved task, process, API and startup-log evidence in place of the short recording for this sign-in run. The functional requirements are unchanged; no visual recording is claimed. See SIGNIN-REVIEW.md.
9. [MS-4] Removal: Remove leaves `schtasks /query` with exit code 1 and deletes `autostart.json`.
10. [MS-5] Installer:
    - install, launch, uninstall and reinstall with no UAC prompt (recording);
    - settings survive the reinstall;
    - `schtasks /query` after an uninstall with the task installed, recorded;
    - one uninstall with "Delete the application data" ticked. Under D-01.9 B, `%LOCALAPPDATA%\com.herd.app\settings.json` and `engines\` still exist afterwards; under A, record what was deleted.
11. [MS-4] Release walkthrough recording: Doctor run, Start, Stop, with no console window.
12. [MS-2] Engine key:
    - `icacls engine.key` shows one grant;
    - the Task Manager command line shows `--api-key-file <path>` and no key value;
    - `curl http://127.0.0.1:8080/v1/models` returns 401 without the key and 200 with it (`b12110`);
    - the Dashboard shows the server running with its model id, and the alias when a preset passes `--alias`;
    - the 401-rule test output on Windows and in WSL2.
13. [MS-5] Repo: diffs of `Cargo.toml`, `tauri.conf.json`, `README.md` and `CLAUDE.md` (append only); `docs/conventions.md` present with the FR-18 contents; `docs/fedora-port-handoff.md` deleted; `%APPDATA%\com.herd.app` absent and `%LOCALAPPDATA%\com.herd.app\settings.json` present.
14. [MS-2] WSL2 (FR-19): the `curl` outputs, including the key read through `/mnt/c`, or "pending GAP-00.5" until mirrored networking exists.
15. [MS-2] Disk space (FR-20): the Windows test output.
16. [MS-5] No placeholder, `TODO`, skipped or `.only` test in the diff (`git diff main | Select-String`); actual hours recorded in the `SCHEDULE.md` tracking table (plan-analysis §11; D-PLAN.11 is OPEN).
17. [MS-6] Autostart drift and repair: screenshots of the "default changed" and "moved `herd.exe`" states and of Repair clearing them; an `autostart-last.json` from a sign-in run; FR-21's test output.
18. [MS-7] Engine install: an install from GitHub with the existing build folder renamed aside, and an import from the saved zips, each ending with Doctor Pass on FR-3's rows; the `herd-manifest.json`; the tamper-test output; `Get-NetTCPConnection` during the download (NFR-6).
19. [MS-7] Integrity: FR-23's test output (match, changed byte, missing file, no manifest) and a Doctor `engine_integrity` Pass on the installed build.
20. [MS-8] Placement: with default settings at `b12110` and the desktop active, `nvidia-smi` before and after load, the startup log line with the margins, the display card's margin of at least 512 MiB, and tokens per second against Core's run 2; a screenshot of the overcommit warning under `--tensor-split 1,1 --fit off --n-gpu-layers 999`; `docs/multi-gpu.md` present.
21. [MS-9] Correctness and trust: Doctor `engine_trust` Pass on the engines folder and Warn on `C:\llama.cpp\build\bin`; test output for FR-12, FR-26 and FR-27; screenshots of the Windows wording.
22. [MS-10] Watchdog: the Herd log records and `autostart-last.json` from one sleep-and-resume cycle and one forced hang.
23. [MS-10] Rotation and WSL2: 401 with the old key and 200 with the new; a Doctor screenshot of the `wsl_networking` row.

## 9. Integration and build-time verification

Program decisions and scheduling records are maintained separately by the program owner. Their status is not changed by this document migration.

### 9.3 To verify at build time
- **MS-1 spike:** non-elevated XML registration; the encoding `schtasks` accepts (UTF-16LE with BOM is the first try); the `UserId` form for this account; whether `RestartOnFailure` fires on a non-zero exit, and for exits 6 and 7 (SDD-02 FR-34); whether an unelevated administrator counts as non-admin for MS-TSCH (windows-platform §4); whether `schtasks /end` ends the task's whole process tree.
- **MS-1:** the `cargo test` count at HEAD on Windows (recorded 112, not re-run).
- **MS-2:**
  - the `b12110` pair on driver 616.92;
  - which `nvidia-smi` index `CUDA0` is;
  - llama.cpp's "offloaded N/N layers" wording at `b12110`;
  - that `/v1/models` answers 401 without a key at `b12110` (verified on `master` only, herd-release-readiness §4);
  - that `--fit` keeps an explicit context at `b12110` (verified at `b8702` source only, herd-windows-legacy verification log);
  - that Extra Args pass `--api-key-file` and `--alias` through and the alias becomes the served model id (SDD-00 §11.3);
  - that a WSL2 process can read the owner-only `engine.key` through `/mnt/c` (SDD-10 D-10.4).
- **FR-9:** the NVIDIA "CUDA - Sysmem Fallback Policy" setting and its effect (third-party sources only, windows-platform §7).
- **MS-2, if a junction is made:** junction behavior in discovery, download and delete (herd-backend-map risk 13).
- **MS-3:** `sysinfo` OS strings on Windows; PowerShell 5.1 output encoding with `[Console]::OutputEncoding`.
- **MS-5:** NSIS tooling downloads on the first `tauri build`; the installer file name; without CI, that WSL2 Ubuntu still has cargo and the Tauri Linux packages.
- **MS-6:** that `schtasks /query /xml` writes UTF-16LE (windows-platform §4, [unverified] there).
- **MS-7:** the host that release-asset URLs redirect to; the unzip crate's version and license; whether old nightly tags stay downloadable (windows-platform risks).
- **MS-8:** `--fit-target` semantics at `b12110` (read at `c5ce4bc22` only); that `CUDA_DEVICE_ORDER=PCI_BUS_ID` maps `CUDA<n>` to `nvidia-smi` index n.
- **MS-9:** which principals and rights the trust rule must accept on a stock Windows 11 (TrustedInstaller, `CREATOR OWNER`, inherited entries).
- **MS-10:** CUDA state after S3 and S4, and whether the wall clock jumps across sleep as FR-28 assumes (windows-platform §7).
- **Before anyone shares `autostart.log`:** whether llama-server writes request content to its log at default verbosity.

### 9.4 Shared-contract integration

SDD-00 v0.4 Appendix E integrates the completion-round ownership requests below. They remain as traceability; build-time verification rows remain unresolved until measured. SDD-03 v0.5 adopts the new command/event roles and keeps the lifecycle test, while SDD-02 owns engine run files and cancellation. No software completion is implied.
v0.2's five requests were disposed of in SDD-00 v0.3 Appendix D and are applied here: CR-01 (free VRAM from `nvidia-smi`) and CR-02 (the mode-switch commands) in §4.1; CR-03, merged with CR-10 and CR-72, as the key Herd creates and `aia-gateway keys engine --import` copies (FR-13, §4.4); CR-04 (SDD-01 owns the Windows boot-time owner of the engine port until SDD-03 decides) in SDD-00 §6; CR-05 (the merge check stands in for CI) in C-30. New:
1. **§9.4:** in the list of component gaps, replace "SDD-01 GAP-01.1 to GAP-01.6" with "none: retired, each item has an owner and a tier (SDD-01 §9.5)".
2. **§6, SDD-01 row:** add "the OS-neutral engine installer and its pinned asset table (Full), which SDD-02 MS-9 reuses" and "the status rule, on every OS, that 401 or 403 means a running server".
3. **§11.3:** the row on Extra Args passing `--api-key-file` and an alias is checked in MS-2 (§8 item 12); record the result there.

Requests to other SDDs (not contracts): SDD-03 FR-32 and its §9.5 cite GAP-01.4, which is now FR-27 (Full MS-9). SDD-02 FR-28 reuses `engine::install` with the signature in §4.4. SDD-10 D-10.4's WSL2 read of `engine.key` is checked by FR-19.


## 10. Program-owned implementation handoff

The private companion owns the implementation preconditions and decision ledger (§9.1), external review questions (§9.2), workbook reconciliation (§9.5) and session handoff (§10). Existing references to those sections retain that external meaning. Their relocation does not relax a technical precondition.

Program-only decision references retained by the private companion: D-01.13. Their original discussions remain in the immutable source archive; this migration does not accept or withdraw them.
