# Desktop platform parity

**November 8 documentation update:** Native macOS spot-checks were recorded on
November 7, followed by a fresh Mac frontend build, five regression scripts and
187 Rust tests on November 8. See the [Mac capstone handoff](mac-capstone-handoff.md)
for their exact scope and source identity. These later results supersede the
blanket Mac-unavailable status below only for the checks they cover. They do not
complete native service, forced-exit, packaging or cross-platform qualification.
The November 6 snapshot and its pending checks below remain a historical record.

The owner requires macOS and Linux to receive the completed Windows desktop
features before the next platform test passes. This applies to the shared
`desktop/` application, including its native adapters. The legacy shell TUIs
are separate products and are not substituted for desktop updates.

## Update sequence

1. Audit Windows baseline `29857a4` against both Unix targets.
2. Complete the source changes below and review their integration.
3. Freeze one source revision, then run Windows regression and Linux/macOS builds
   and tests against that revision. Native installation/model/service testing
   uses the corresponding package from that revision.

Earlier Linux results remain historical regression evidence. They do not accept
this new parity requirement. Actual macOS execution remains pending access to a
Mac or suitable CI; source changes are still required before that test.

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
| Packaging | Keep common application identity and preserved `com.herd.app` configuration; use native packages, not the Windows NSIS configuration on Unix. |

## Source gate

**Source complete and reviewed; automated Windows and WSL Linux checks passed.
Native platform qualification remains pending.** All implementation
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
service binds the installed Herd executable and that preset's ID. Editing the
bound preset takes effect on its next start. To bind a different preset or move
the executable, remove the owned service and install it again. Linux AppImage
temporary mounts are not persistent executable locations.

Linux uses the current user's `herd-server.service`; macOS uses
`~/Library/LaunchAgents/com.herd.app.plist`. The executable and preset arguments
are checked against an owner-only binding record. Ambiguous older definitions,
modified service files or Linux drop-ins are preserved with an inspection error;
they are never silently adopted or removed. Review and remove an old definition
with its native service manager before using the new install control.

Stop service retains its login registration. Remove stops the owned service,
verifies that it stopped, and removes only its matching definition and binding.
If the selected endpoint is already occupied during installation, immediate
startup is skipped and the saved registration waits for the next login.
Service-running status is separate from model/API readiness.

The launcher waits up to 300 seconds for its configured model and engine, and
writes `logs/autostart.log` beneath the platform's local `com.herd.app` data
directory. macOS permits four total attempts, 60 seconds apart, with launchd
KeepAlive disabled. Stop, invalid configuration, refused binding and uncertain
engine cleanup prevent retries. Linux uses systemd's bounded restart policy;
Windows keeps its Task Scheduler policy.

Linux llama.cpp receives a generated owner-only engine key unless an explicit
user authentication option is present. Existing invalid or unsafe key files are
preserved and reported. Status credentials are sent only over a connection
verified against the retained engine identity; kernels or process permissions
that prevent verification leave the probe anonymous.

## Native qualification still required

On macOS and native Fedora, run the package from the completed source revision. Confirm editable
paths and HF access, download/cancel/resume and capacity refusal, safe model
deletion, saved options, model serving, stop, window close and forced parent
exit. Then verify native service install, login, retry, stop and removal, including
refusal to mutate an unrelated service. Test macOS parent-death cleanup during
MLX inference; the Python watcher does not establish a scheduling guarantee by
source inspection. Linux validation in WSL cannot certify Fedora's GUI or Vulkan
driver. Record unavailable native runs as pending.
