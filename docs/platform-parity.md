# Desktop platform parity

The dated checkpoints and plans below (November 2026, before the first
release) are a historical record. [Native startup and migration](#native-startup-and-migration)
and [Readiness Retry on Linux and macOS](#readiness-retry-on-linux-and-macos)
describe current behavior. For current status see the
[README status table](../README.md#status) and the
[outstanding native checks](#outstanding-native-checks) at the end of this page.

**November 8 documentation update:** Native macOS spot-checks were recorded on
November 7, followed by a fresh Mac frontend build, five regression scripts and
187 Rust tests on November 8. These later results supersede the
blanket Mac-unavailable status below only for the checks they cover. They do not
complete native service, forced-exit, packaging or cross-platform qualification.
The November 6 snapshot and its pending checks below remain a historical record.

The owner requires shared desktop updates to reach the other supported platform
builds. The November 6 direction carried Windows features to macOS/Linux; the
November 8 direction also carries the Mac usability/context increment into
Windows/Linux builds. This applies to the shared `desktop/` application,
including its native adapters. The legacy shell TUIs remain separate.

## November 8 shared workflow coverage

The Mac increment `b0d7efd7fd8d04006c8f3959a01b4dcdcbcc8ac3` already includes the
applicable Windows/Linux implementation in shared frontend and Rust code. The
documentation merge `075c10a7da1a5d53bfb0ee0d0ae5bf6b018fe9eb` retains that product
source unchanged. Both platforms must build and validate those inputs rather
than qualify the earlier Windows Core revision as evidence for the new work.

| Workflow | Windows and Linux coverage |
| --- | --- |
| Download feedback | Shared request IDs, persistent preparing/progress/final states, failure/retry guidance and cancellation isolation apply through Models, IPC, event handling and the Rust downloader. |
| Context metadata | Shared GGUF parsing supplies model context and supported cache metadata; Models and Server show model context, configured server context and advisory memory fit separately. (Home has since replaced both pages and shows no memory-fit estimate.) |
| Memory guidance | Supported single-discrete-GPU configurations use GPU memory separately from system RAM. Unknown, integrated-GPU and multi-GPU placement remains explicitly unavailable; capacities are not summed to invent an estimate. Active-server states suppress the pre-load estimate. |
| Chat access | Windows/Linux preserve llama.cpp's **Open chat** action. The MLX connection panel and same-Mac/no-inbound-key guidance apply only to MLX. |
| Window interaction | Windows/Linux retain native decorations and dragging. On Linux the title bar and its buttons are the desktop's own and follow its settings: the window manager draws them under X11, and under Wayland the compositor where it offers server-side decorations (KDE) or GTK's own title bar where it does not (GNOME). GTK shows the buttons the desktop's `org.gnome.desktop.wm.preferences` `button-layout` names: Ubuntu's default has minimize, maximize and close, upstream GNOME's and Fedora Workstation's only Close (GNOME Tweaks, Titlebar Buttons, adds the others). GTK's title bar follows the system's light or dark style (tao asks the desktop portal), while the page stays dark. ion adds no buttons of its own; this is not yet checked by eye on each desktop. The overlay spacers and custom drag regions apply only to macOS. |
| Native engines and services | CUDA/Task Scheduler and Vulkan/systemd retain their existing authentication, ownership and process-lifetime contracts. |

The source review found no additional platform-copy or adapter change required
for this increment. Build results and remaining native checks are recorded
separately; source coverage does not establish installed-app acceptance.

## Windows/Linux build checkpoint — November 8, 2026

Both targets use revision `075c10a7da1a5d53bfb0ee0d0ae5bf6b018fe9eb`, whose
product inputs match the Mac increment and its committed 78-file manifest
(`cef751dbf0bbed87682aac9c33cc2c9fc1b9afede92c521da01363416f37a8ee`).
No source, dependency lockfile or declared toolchain change was needed to apply
the shared features to these builds. Later documentation edits do not change
the tested product inputs.

| Check | Native Windows x64 | WSL2 Ubuntu Linux x86_64 |
| --- | --- | --- |
| Frontend production build | Passed | Passed after fresh `npm ci` |
| Five regression scripts | All passed | All passed |
| Locked Rust test suite | 260 passed, 0 failed, 0 ignored | 258 passed, 0 failed, 0 ignored |
| Main-binary and doc-test targets | Passed; 0 tests each | Passed; 0 tests each |
| Application build | Release build passed | Locked debug and release builds passed |
| Packages | Per-user x64 NSIS installer built | x86_64 RPM, amd64 DEB and AppImage built |

The five scripts cover bind guard, Settings/presets, download feedback, chat
connection and context capacity. Windows used existing Node 24.14.0 and
Rust/Cargo 1.99.1. Linux used an isolated source snapshot, checksum-verified
portable Node 26.0.0/npm 11.12.1 and Rust/Cargo 1.99.1 on Ubuntu 26.04 LTS,
glibc 2.43. These versions identify the verification environments, not a change
to the declared product toolchain. Recorded unused/dead-code and Node DEP0205
warnings did not fail the checks.

| Package | Bytes | SHA-256 |
| --- | ---: | --- |
| Windows x64 NSIS | 2,135,544 | `3d63252b46bb5dbf378bb522a5f85f78a5611c84b6e2b6dafc78a95b31ea51c9` |
| Linux x86_64 RPM | 2,989,026 | `ffa04aa25220aa41c461350982caa3b010e2dbf831379a4593bc90a32fcaeef5` |
| Linux amd64 DEB | 2,987,602 | `81ed8dc568b1e50792d91bbb5ab5d3940b5b4378d46532e9c1a22f7a55f01d1d` |
| Linux amd64 AppImage | 85,457,400 | `24dd838c74462851046a077720aadb2cef9011098bbc58d009f042063b605a71` |

All 78 product inputs matched before and after the checks on both targets.
Raw command logs, source snapshots and immutable package copies remain outside
this repository.

The packages were not installed and no inference engine or user service was
started in this build checkpoint. Installed-app download/context workflows,
real model serving and native Fedora GUI/Vulkan/systemd qualification remain
pending. WSL build/test results do not certify those native behaviors, and the
Linux host's library versions do not establish compatibility with every older
distribution. Windows Core's earlier acceptance remains scoped to its recorded
revision and evidence.

## Update sequence (November 2026 plan)

1. Audit Windows baseline `29857a4` against both Unix targets.
2. Complete the source changes below and review their integration.
3. Freeze one source revision, then run Windows regression and Linux/macOS builds
   and tests against that revision. Native installation/model/service testing
   uses the corresponding package from that revision.

As planned in November 2026, before the first release: earlier Linux results
remain historical regression evidence. They do not accept this new parity
requirement. Actual macOS execution remained pending access to a Mac or
suitable CI; macOS has since been released and smoke-tested (see the
[README status table](../README.md#status)).

| Capability | Source update and intended parity |
| --- | --- |
| Paths, settings/preset relocation, HF credentials, downloads and model controls | Already shared; preserve existing bootstrap locations and original files. |
| Preset launcher | Make `--serve-preset` available before the webview on all targets; reread current saved preset/settings, repeat bind admission, bound file waits and rotate logs. |
| Login startup | Native Task Scheduler/systemd/launchd registrations bind an executable and preset ID; verify ownership, bound tool calls, preserve state after failed mutations and distinguish service state from endpoint readiness. |
| Engine process lifetime | Preserve Windows Job Object and Linux parent-death containment; add macOS supervision and retain bounded normal shutdown. Native forced-exit evidence is required. |
| llama.cpp authentication | Extend protected canonical key creation and exact-connected-peer credential probes to Linux. Preserve explicit user key overrides. |
| MLX capabilities | Remain loopback-only because upstream MLX lacks inbound authentication. Support applicable MLX extra arguments; do not present CUDA/Vulkan layer or thread controls as MLX options. |
| Download admission | Query available space for the destination on every OS; unknown space or timeout refuses the download before target creation. |
| Hardware diagnostics | Bound macOS commands; enumerate Linux GPU devices without double-counting unified memory or inventing CUDA metrics. |
| Packaging | Keep common application identity and the shared `com.ion-llm.app` configuration folder; use native packages, not the Windows NSIS configuration on Unix. |

## Source gate (November 2026, before v0.1.0)

**Source complete and reviewed; automated Windows and WSL Linux checks passed.
Native platform qualification remained pending at this gate**; the
[README status table](../README.md#status) says which release each platform's
smoke test last passed on. All implementation
rows were reviewed together before opening the platform test gate. Review fixes
include MLX disk admission, bounded download payloads and recognition of the new
MLX launcher by active-model deletion protection. Testing a partially updated
target cannot certify feature parity. Service-file migration preserves ambiguous
existing services and explains required reinstall; it never overwrites or stops
an unrelated job.

MLX's engine limitation is documented in its
[upstream server guide](https://github.com/ml-explore/mlx-lm/blob/main/mlx_lm/SERVER.md).
An authenticated remote MLX service would require a separate proxy/backend; this
parity change does not pretend unsupported engine flags provide authentication.

## Verification checkpoint — November 6, 2026

The current, third frozen source snapshot is
`2dca5d1d60d25ab0242f09a094d12a85dd623cabf47c5b53452a39fb9c0d156f`
(74 source/configuration/asset files). This identifies the tested working tree,
not a new Git commit. Independent manifest comparison found no changed files
between the gate and the Windows-after and Linux-before/after snapshots.
The product manifest excludes documentation, generated outputs and
`desktop/scripts`; regression script hashes are recorded separately.

| Check | Result on this snapshot |
| --- | --- |
| Windows Rust suite | 246 passed; no failures or ignored tests. |
| WSL Linux Rust library suite | 244 passed; no failures or ignored tests. |
| Frontend production build | TypeScript and Vite build passed. |
| Bind confirmation regression script | Loopback cases, additive IPC defaults and warning/confirmation rendering passed. |
| Settings preset-loading regression script | Executed the production effect's async load, failure/retry, cleanup and path-revision cancellation; saved default and confirmed absence cases passed. |

The first native Windows task attempt exposed an ownership-query defect:
Task Scheduler returned an account name where the comparison expected a SID.
The correction resolves the principal through Windows identity translation and
retains strict SID ownership checks. A native translation regression covers the
current account, invalid identities and refusal of an unrelated account; its
source review and automated checks passed in the second snapshot.

The second snapshot,
`fe83b6983866dae33b5aa3f634456672fe58e2bed49bd0f557fa01ae8c3bff8b`,
remains a historical checkpoint. Its installed Windows release correctly
recognized the existing task and removed it through Settings. That run then
exposed a separate issue: a fresh Settings visit had not loaded saved presets
and incorrectly reported no default. The third snapshot loads that data on
mount, reports loading/errors separately and rejects stale results after path
changes. It does not change the saved default.

At this November 6 checkpoint, the final installed release's fresh Settings and
service-lifecycle checks remained pending, as did real macOS execution and Fedora GUI/Vulkan behavior. The earlier
native Windows task mismatch and unsuccessful window-close recording remain failed evidence;
they are not replaced by the automated passes. Release/package and native
acceptance results must identify their corresponding source/build separately.

## Core closeout — November 7, 2026

Windows Core acceptance is complete on the product source committed as
`aefdeaccb2d0b40e0d21d5eb6968c770d65305a0`, with the same 74-file manifest above.
The installed release passed fresh Settings, owned task Install/Stop/Remove,
actual sign-in serving, loaded window close, weighted model Stop and interactive
uninstall/data-deletion/reinstall preservation. The owner accepted direct
no-window observation plus the technical sign-in record in place of a recording;
no visual recording is claimed for that sign-in.

Native Apple Silicon regression now passes on both the baseline `7aaecf7`
(71 tests) and completed parity revision `aefdeacc` (172 tests), with zero failed,
ignored or filtered tests. Both frontend and locked Rust builds pass; source and
lockfiles remain unchanged. Cargo explicitly targeted `aarch64-apple-darwin` and
ran directly. An inherited SDK mismatch initially blocked both revisions; the
successful run selected the existing Xcode-matched SDK only for its process.
No global toolchain setting or product source changed.

The branch meets the Core merge comparison alongside the Windows and WSL
results above. This is not native MLX inference, launchd login/lifetime or
Fedora GUI/Vulkan/systemd qualification; those checks remain below. Detailed
workstation evidence stays in the private planning workspace. Temporary Windows
test state was restored and temporary Mac SSH authorization removed. Repository
publication remains the owner's step.

## Native startup and migration

Choose and save a default preset before installing auto-start in Settings. Each
service binds the installed ion executable and that preset's ID. Editing the
bound preset takes effect on its next start. Choosing a new auto-start default
re-binds an installed service; if the re-bind cannot happen, for example
because the service is running, the default is saved and auto-start keeps
launching the previous default; stop the service, then choose **Re-bind to
default** in Settings' warning. Deleting the bound preset, or all presets, asks
about the service first, as on Windows ([details](windows-autostart.md)). On
macOS a re-bind first unloads a LaunchAgent that is loaded but no longer running, because launchd keeps the arguments it
loaded; the new plist loads at the next sign-in (implemented, not yet run on
macOS). To move the executable, remove the owned
service and install it again. The macOS app was `Ion.app` before it became
`ion.app`: a LaunchAgent installed then still runs, because the default APFS
volume ignores case, and a re-bind records the new path when it names the same
file (implemented, not yet run on macOS). Linux AppImage
temporary mounts are not persistent executable locations.

Linux uses the current user's `ion-llm.service`; macOS uses
`~/Library/LaunchAgents/com.ion-llm.app.plist`. The executable and preset arguments
are checked against an owner-only binding record. Ambiguous older definitions,
modified service files or Linux drop-ins are preserved with an inspection error;
they are never silently adopted or removed. Review and remove an old definition
with its native service manager before using the new install control.

A new Linux unit reads `Description=ion preset launcher`. A unit v0.1.0 or
v0.2.0 installed keeps its `Ion` description and stays ion's: ion does not
rewrite an installed unit by itself. The new text reaches it the next time
ion re-binds the service, for example for a new auto-start default or
**Re-bind to default**, or when it is removed and installed again. v0.2.0 does
not accept a unit with the lowercase description and reports its binding as
invalid, so remove auto-start before downgrading to v0.2.0.

New macOS registrations use launchd `ProcessType=Interactive` for the
user-facing inference service. Apple's [launchd property-list reference](https://github.com/apple-oss-distributions/launchd/blob/main/man/launchd.plist.5)
places this class under application resource limits; `Background` applies
background resource limits. Existing registrations with ion's exact previous
`Background` definition and matching owner binding remain recognized for Stop
and Remove. Remove and reinstall the owned service to apply the new definition;
modified definitions remain refused. The scheduling class alone does not
establish API readiness.
Remove an Interactive registration with the new application before downgrading
to a version that recognizes only Background registrations.

The November 16 scheduling change passed Rust 1.88 tests on Windows (398),
macOS ARM64 (324), and Ubuntu under WSL2 (406), with zero failures. The frontend
build and all 11 frontend test scripts also passed. These checks cover source
regression and exact previous-definition compatibility. The installed release
app recognized an existing stopped Background binding, accepted an idempotent
Stop and removed it. A new Interactive registration completed an inference
response; Stop ended its launcher, engine and listener while retaining the
binding, and Remove cleared the registration. Original settings and presets
were preserved. A subsequent owner-performed restart and login passed: a new
boot/session identity and unchanged installed executable/configuration were
verified, and the expected service and owned engine returned a completed HTTP
200 inference response. The bounded request reached its token limit with
nonempty content; exact prompt wording was not an acceptance requirement.
This establishes the restart-and-login route, not a separate logout-only test.
Native scheduled policy refusal also passed with exit 6 and exact restoration.
After acceptance, UI Remove cleared the temporary service, the engine/listener
ended, and the original configuration and log were restored.

Stop service retains its login registration. Remove stops the owned service,
verifies that it stopped, and removes only its matching definition and binding.
Install registers the service without starting the server; it first starts at
the next login.
Service-running status is separate from model/API readiness.

The launcher waits up to 300 seconds for its configured engine and model, and
the picture file the preset names, and writes the engine's output to
`logs/autostart.log` beneath the platform's local
`com.ion-llm.app` data directory. Its own messages go to ion's JSON log, in
`~/Library/Logs/com.ion-llm.app` on macOS and `$XDG_STATE_HOME/com.ion-llm.app/logs`
(or `~/.local/state/com.ion-llm.app/logs`) on Linux. On every platform the launcher, not the scheduler or service manager, restarts
a crashed server: launchd KeepAlive is disabled, and the systemd unit and
Windows task XML do not restart. It does so only while **Restart the server
after a crash** is on (`autostart_recovery`; off for a new install), at most 3
restarts 60 seconds apart, and the count resets after 600 seconds of running.
Stop, invalid configuration, refused binding, uncertain engine cleanup, a
refusal before start (exit 6) and a stop by policy (exit 7) prevent restarts;
any other engine exit is reported as exit 1 and restarted within the bounded
policy. A Windows task or Linux unit installed by v0.1.0 keeps its scheduler
restart rule and is shown with recovery on; the launcher then serves once and
leaves restarts to the scheduler. On Windows, whether Task Scheduler honours
that rule after a non-zero exit is unverified. Changing the setting rewrites
the definition and is refused while the service is running, so stop it first.
The launcher reads the recovery setting for at most 10 seconds, without waiting
on its own storage lock, so a read that never returns cannot hold up its later
reads; Settings files are replaced whole, so a read sees the old or the new
file. A read that does not answer in time means one serve, and a stop (systemd
stop, launchd unload, **Stop task**) during the read ends the launcher at once.
A binding check that cannot finish in time, or cannot read Settings, exits 1,
not 4. On every platform, a preset that turns on [options that act on this
computer](configuration.md#options-that-act-on-this-computer) without a saved
answer is refused with code 4, as a non-loopback preset without its confirmation
is; Settings' auto-start section names the options.
When recovery has used up its restarts the launcher logs that it stopped; the
Windows and macOS badge then reads **failed (exit N)**, from Task Scheduler's
last run result or launchd's last exit code, and Linux shows the unit as
failed. The Windows and macOS badges are implemented but unverified until
native acceptance.

Linux llama.cpp receives a generated owner-only engine key unless an explicit
user authentication option is present. Existing invalid or unsafe key files are
preserved and reported. Status credentials are sent only over a connection
verified against the retained engine identity; kernels or process permissions
that prevent verification leave the probe anonymous.

## Readiness Retry on Linux and macOS

When a start's readiness checks end without an answer, Home offers Retry and
Stop ([Windows process lifecycle](windows-process-lifecycle.md#readiness-unknown-and-retry)).
On Linux and macOS a Retry runs no owner check: ion trusts whatever answers on
the port, as the first checks of a start do, although another process may hold
the port by then. On macOS the MLX check sends its one-token completion,
which names the model path, to that port, and if the port's holder answers
`GET /health` with 503, ion stops its own engine as unable to serve. Linux could
reuse its existing connection-owner check for a Retry; that is not built yet.

## Outstanding native checks

The one list of native checks that no release smoke test
([P5-04 checklists](gates/P5-04/README.md)) covers yet, or that a checklist
row covers but whose result the repository does not record. Filled checklists
are kept outside this repository, so a row that a checklist covers stays here
until the owner confirms the release results. The
[README status table](../README.md#status) says which release each platform's
smoke test last passed on. Usability items keep their own native checks in
[UI/UX follow-ups](ui-ux-follow-ups.md).

| Check | Platform | Open since | Described in |
| --- | --- | --- | --- |
| Real sign-out and sign-in start the auto-start server. Passed for v0.3.0 on Windows with an administrator account, across a restart. Checklist rows exist for the rest (`windows-standard-account.md` §5, `macos.md` §7, `fedora.md` §7), and a macOS restart-and-login run is recorded under [native startup and migration](#native-startup-and-migration); owner to confirm the release results | Windows (standard account), macOS, Fedora | 2026-11-06 | [Windows autostart](windows-autostart.md) |
| macOS regression of the Windows autostart work. macOS is smoke-tested for v0.2.0 (README table); owner to confirm | macOS | 2026-11-06 | [Windows autostart](windows-autostart.md) |
| Settings' task controls on an installed build: **Stop task** and the other controls. Install and Remove have checklist rows; Stop task has none | Windows | 2026-11-06 | [Windows autostart: status, stop and removal](windows-autostart.md#status-stop-and-removal) |
| Release-console observation: no console window shows for a release build's launcher or engine | Windows | 2026-11-06 | [conventions: Windows](conventions.md#windows) |
| Uninstall with **delete application data** ticked. The workstation checklist records one of ticked or not ticked per run | Windows | 2026-11-06 | [Windows autostart: upgrade and uninstall](windows-autostart.md#upgrade-and-uninstall) |
| Engine, listener and GPU memory are released when the packaged launcher stops. Forced launcher exit passed at the Core wrap-up ([Windows serving](windows-serving.md#verification-checkpoints--november-2026)); the checklists check processes, not GPU memory | Windows | 2026-11-06 | [Windows autostart: status, stop and removal](windows-autostart.md#status-stop-and-removal) |
| Task Scheduler honours the restart rule of a task installed by v0.1.0 after a non-zero exit | Windows | v0.2.0 | [Windows autostart: restart after a crash](windows-autostart.md#restart-after-a-crash), [scheduler spike](windows-process-lifecycle.md#scheduler-spike) |
| The task's last run result is the launcher's exit code, so the badge reads **failed (exit N)**; on macOS, launchd's last exit code | Windows, macOS | v0.2.0 | [Windows autostart: status, stop and removal](windows-autostart.md#status-stop-and-removal), [native startup and migration](#native-startup-and-migration) |
| Re-bind unloads a loaded LaunchAgent that is no longer running, and records the `ion.app` path for a LaunchAgent installed as `Ion.app` | macOS | v0.2.0 | [native startup and migration](#native-startup-and-migration) |
| How a maximized window is shown on a work area smaller than the 1100 × 696 floor | Windows, macOS, Linux | v0.2.0 | [conventions: layout](conventions.md#layout-no-page-scrolls) |
| Download cancellation and real payload progress in an installed build | Windows, macOS, Linux | 2026-11-07 | [UI/UX follow-ups: installed macOS checkpoint](ui-ux-follow-ups.md#installed-macos-checkpoint--2026-11-07) |
| From the installed package, with no checklist row: editable paths and Hugging Face token access, download resume and capacity refusal, safe model deletion, saved options, window close (the checklists have a quit row) and forced parent exit | macOS, Fedora | 2026-11-06 | [update sequence](#update-sequence-november-2026-plan) |
| Service stop and retry, and refusal to change an unrelated service. A macOS service Stop and Remove are recorded under [native startup and migration](#native-startup-and-migration) | macOS, Fedora | 2026-11-06 | [native startup and migration](#native-startup-and-migration) |
| Parent-death cleanup during MLX inference; the Python watcher does not establish a scheduling guarantee by source inspection | macOS | 2026-11-06 | [update sequence](#update-sequence-november-2026-plan) |
| A llama.cpp preset with non-default typed engine options shows them in the launch log | Windows | 2026-12-13 | [SDD-02](sdd/SDD-02-herd-release-hardening.md) FR-32, [UI/UX follow-ups: engine settings](ui-ux-follow-ups.md#implemented--native-checks-open-engine-settings--requested-2026-11-12) |
| WSL2 access to the engine endpoint | Windows (WSL2) | 2026-11-06 | [Windows serving](windows-serving.md#verification-checkpoints--november-2026) |
| **Copy API key** reaches another app in a Wayland session on Ubuntu GNOME. A checklist row exists (`ubuntu-gnome.md`); owner to confirm the release results | Linux (Ubuntu GNOME) | v0.3.0 | [Installing ion: on Ubuntu](install.md#on-ubuntu) |
| ion started from the applications menu finds a `llama-server` in `~/.local/bin`, with no path set in Settings. No checklist row: the install guide builds the engine in `~/llama.cpp` | Linux (Ubuntu GNOME) | v0.3.0 | [Installing ion: on Ubuntu](install.md#on-ubuntu) |
| An update with auto-start on, under Microsoft Defender at its normal settings, on a PC that never had ion. Checklist rows exist (`windows-clean.md` §3) | Windows | v0.4.0 | [Installing ion: known issues](install.md#known-issues) |
| A request with a picture, to a model with its picture file, on a graphics card. A checklist row exists for CUDA (`windows-workstation.md` §6), none for Vulkan; the evidence so far is from Windows on the CPU | Windows (CUDA), Linux (Vulkan) | v0.4.0 | [Picture file](configuration.md#picture-file) |
| **Repeated text** on a graphics card: speed of repeated and of ordinary text, and memory. Measured on a CPU and with CUDA on Windows, not with Vulkan | Linux (Vulkan) | v0.4.0 | [Repeated text](configuration.md#repeated-text) |
| Only an allowed web page can read the answers, in an installed build, and **Open chat** still works. Checklist rows exist (`windows-workstation.md` §6, `fedora.md` §5, `ubuntu-gnome.md`, `macos.md` §5); at sign-in, and with a real chat client in a browser, there is none | Windows, macOS, Linux | v0.4.0 | [Web pages that may read the answers](configuration.md#web-pages-that-may-read-the-answers) |
| A setup with an option that acts on this computer asks before its start in an installed build, and is not started at sign-in without the answer. The question on Home has a checklist row on Windows (`windows-workstation.md` §6); the refusal at sign-in has none | Windows, macOS, Linux | v0.4.0 | [Options that act on this computer](configuration.md#options-that-act-on-this-computer), [setups that need an answer first](windows-autostart.md#setups-that-need-an-answer-first) |
| The optional MCP image patch with a qualified engine, vision model and projector | llama.cpp engines (optional) | 2026-11-06 | [Linux feature parity: optional MCP image patch](linux-feature-parity.md#optional-mcp-image-patch) |

Linux validation in WSL cannot certify Fedora's GUI or Vulkan driver. Record
unavailable native runs as pending.
