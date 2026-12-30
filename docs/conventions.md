# ion desktop conventions

The primary application is `desktop/`. The legacy shell TUIs are reference
surfaces with their own behavior and defects; their conventions do not apply to
desktop implementation. User instructions and the accepted milestone plan
control scope. Present implementation plans for approval before new milestones;
once the user approves proceeding, finish the authorized work and verification.
Codex may commit and push reviewed changes and milestone baseline tags within
approved task scope. Run relevant checks and update GitHub issues at meaningful
checkpoints. Preserve unrelated changes and private source boundaries. Do not
force-push, delete remote refs, publish releases, spend money, or run the deferred
Windows/macOS sweep without explicit authorization.
Preserve unrelated local changes.

## Application contracts

- Use zinc for neutral surfaces, sky for navigation/actions, cyan for healthy or
  running states, orange for warnings/transitions, and rose for destructive/error
  states. Confirmations use two explicit inline actions, backed by Rust
  `confirm_*` responses; do not use `window.confirm`.
- Keep the Tauri IPC seam in `src/api/tauri.ts`, one Zustand store and page
  selection through state. Payload fields use snake_case; invoke arguments use
  camelCase. Native Windows decorations remain native; custom drag regions apply
  only on macOS.
- Thin Rust commands return `IonResult`. Move blocking work off async executors.
  Keep decision logic pure and test it across operating systems. Bound every
  external diagnostic tool by a timeout. Prefer small OS shims for isolated
  native calls. Errors should identify a useful next action.
- Classify logs by content, not stdout/stderr origin. ion's own engine-lifecycle
  lines start `[ion]`. Only the exit watcher clears the managed server slot,
  and only once it has seen the process end;
  lifecycle events carry the server generation. A separate launcher reads
  settings and presets without rewriting them.
- Resolve and validate the effective bind before starting. Loopback includes
  127/8, `::1`, `[::1]` and case-insensitive `localhost`. Remote binding requires
  explicit confirmation and effective engine authentication; MLX remains on
  loopback. A saved approval is tied to the host that was confirmed.
- Options with which a model or a client can run programs, change files, reach
  other servers or open this computer to others need a confirmation too, on
  every start and save (`engine/risky_options.rs` lists them, `option_guard.rs`
  asks). The final command is what counts, with launch policy extensions'
  additions. Read a new engine release's options for more of this kind, and add
  them to that list. ion's question, launch record and log never hold a value that can hold keys.
- A download never writes to a model file's own name. Bytes go to
  `<name>.part`, count only once their content is checked
  (`commands/models/checked.rs`), and move into place in one rename or, when
  several names change, through the journal in `commands/models/switch.rs`. A
  file ion cannot prove it wrote is renamed, never deleted. llama.cpp starts
  no split set with a shard missing; MLX starts no model folder without a
  `config.json` or a weight file, or in the middle of a switch. Neither check
  reads the files.
- A download runs in the backend and outlives a reload of the window. Its
  registration keeps its state, which `get_download_state` reports; a
  terminal event ends that state before it leaves. Once its listeners are
  in, the window reads the state and adopts a running download it did not
  start (`adoptDownload` in `store/appStore.ts`), so progress and **Cancel
  download** come back, and Cancel names only that request. Events that
  arrive during a read follow its answer. Whether a download ends with an
  event is never inferred from its request: the window reads again when an
  event names a download it does not show, and slowly while an adopted
  download is still preparing or is no longer reported, or while the
  backend reports another download than the one shown. A failed read is
  tried again slowly until one has answered, and later while an adopted
  download is shown.

## Launch policy extensions

- **Provider contracts stay stable.** The launch policy surface is what
  `ion_llm_core::launch_policy` exports (`launch_policy/mod.rs`) and
  `ion_llm_lib::run_with` accepts: the provider traits (`Provider`,
  `LaunchAdvisor`, `Admission`, `RuntimeWatch`, `ControlCatalog`,
  `ExtensionCommands`, `LaunchLifecycle` with `PreparedStart`), their
  `Extensions::with_*` registration and the types they pass. Change it only
  by addition, under the `SURFACE_VERSION` rules in `launch_policy/mod.rs`:
  a provider built for an earlier version keeps that version's behavior.
  `src-tauri/tests/reexports.rs` and the conformance providers that
  `scripts/check-launch-policy.sh` runs
  (`src-tauri/examples/launch_policy_conformance_v2` to `_v4`) keep passing
  unchanged.
- **No new extension-command abstractions before a transport needs them.**
  `ExtensionCommands`, `ExtCommandSpec`, `MinRole` and the reserved
  `invoke_ext` (`commands/policy.rs`) declare commands for a future
  authenticated command transport (SDD-03, "Extension commands"); neither
  the desktop nor `ion-llm-daemon` exposes them. Add no further command
  roles, metadata, dispatch layers or IPC endpoints for them until a
  transport can carry authorization, invocation and errors end to end; the
  abstraction lands with that transport and its tests. This rule does not
  cover the desktop's own launch policy commands (`check_launch`,
  `launch_recheck`, `list_controls`, `get_policy_stop`,
  `acknowledge_policy_stop`, `get_launch_policy_features`), which follow the
  IPC rules above.
- **Check external consumers before retiring a surface.** Providers are
  built outside this repository against these traits. Before removing or
  narrowing a public launch policy item, a slot or a reserved entry point,
  obtain the applicable integration contract from the program owner (see
  [the technical design index](sdd/README.md)) and say in the pull request
  that this was done. Until then, leave the item in place.

## Layout: no page scrolls

- **Opening size and floor.** ion opens at 1320 × 740 logical pixels, the
  default window size in `src-tauri/tauri.conf.json`, which opens it centred
  and hidden. That is under 978 px, so it opens in the closed-up layout; the
  roomier one is designed at 1840 × 1000. Before showing it, `src-tauri/src/lib.rs` maximizes the
  window when the monitor's work area cannot hold its outer size (the opening
  size plus the frame and title bar) in either dimension; `OPENING_SIZE` there
  must match the config's width and height, which
  `scripts/test-home-page.mjs` checks. The window cannot be resized below its floor,
  1100 × 696 (`minWidth`, `minHeight`). How each platform shows a maximized
  window on a work area smaller than the floor has not been verified
  natively.
- **The floor follows Home's minimums.** `minHeight` is 37 (status bar) + 24
  (Home's vertical padding) + `TOP_ROW_MIN` (the server panel) + 4 (the
  divider) + 32 (the log's title bar) = 696. `TOP_ROW_MIN`
  (`src/pages/Home.tsx`), now 599, is a budget, not a measurement: the most
  the server panel may need in a short window. `TOP_ROW_TALL`, 793, is the same
  budget in a taller one, where the panel has its usual spacing. `minWidth`
  holds the 48 px icon rail, Home's 32 px horizontal padding, the 560 px server
  panel, the 4 px divider and the 300 px models pane.
  `scripts/test-home-page.mjs` checks these sums.
- **Short windows are denser.** A window less than 978 px high is short: it
  cannot hold `TOP_ROW_TALL` over a 120 px log. There the pages have tighter
  spacing, hold some texts to fewer lines and page some lists more finely;
  Settings > Paths puts two fields on a line. From 978 px up they keep their
  usual look. Use the `short:` variant (`src/index.css`) where a class is
  enough, and `useShortWindow` (`src/lib/shortWindow.ts`) where a line count, a
  page size or a place changes. Both read the window's height only, so a
  layout that follows them cannot change them back. Keep the two numbers
  equal, and keep click targets at 24 px where they have it.
- **The log comes up to the server panel's content.** The log can be dragged
  up until the panel just holds its open tab, or Runtime when that is taller,
  and gives way again when either needs more. A Runtime that is not shown never
  takes the log under 120 px: the panel then keeps only the part of Runtime's
  height that leaves that much, and never less than its open tab's. So making
  the window higher never makes the log's greatest height less, except at
  978 px, where the usual spacing starts. Under a tall open tab the log may
  shrink to its 32 px title bar, and it returns to its stored height afterwards
  (`serverPanelMin`, `src/lib/layout.ts`). `PanelTabs`
  (`src/components/home/TopCard.tsx`) measures the tabs, with Runtime laid out
  unseen from the start, so where both fit, opening Runtime moves the log by a
  few pixels at most, unless Runtime has a notice to show. The download form and
  a card without tabs are measured the same way (`usePanelNeed`,
  `src/lib/panelNeed.ts`), so the log gets what they leave. `TOP_ROW_MIN`, or
  `TOP_ROW_TALL` in a taller window, caps it. A divider that cannot move keeps the
  stored height.
- **No page scrolls.** Every page fits its window at every size from the floor
  up, in its worst state too. A scroll class (`overflow-auto`,
  `overflow-y-scroll` and the like) may appear only in the boxes whose content
  has no fixed size: the model list body (`components/home/ModelList.tsx`, once), the log body
  (`components/LogPanel.tsx`, once) and the pop-out log
  (`pages/LogWindow.tsx`). `scripts/test-no-scroll.mjs`, which `npm test`
  runs, fails on any other. Bound the content; do not widen that list.
- **Those bars always show.** The model list and the log (the pop-out log is
  the same `LogPanel`) use `overflow-y-scroll` with `scroll-shown`
  (`src/index.css`): the track stays when nothing overflows, and the thumb
  stands out from it by at least 3:1. Never set `scrollbar-color` or
  `scrollbar-width` anywhere in `src`: either one switches those rules off in
  current Chromium and Safari. The same script checks this.
- **Bounded height in the server panel.** Every region of the server panel
  has a greatest height that fits the panel at its narrowest (560 px): show
  one item at a time with an "n of N" picker, as the notice slot, Fit check's
  panels, the launch policy controls and the stop strings do (`Paged` is the
  shared picker), or hold a text to a fixed number of lines with `FullText`. A new region is
  bounded the same way, to fit `TOP_ROW_MIN` in a short window and
  `TOP_ROW_TALL` in a taller one; neither is raised to fit it. Doctor and
  Settings follow the same rule for their cards and sections.
- **Basics: every field and every text on one line.** Each Basics field, Host
  and Port included, is a `FieldRow`. A launch policy's mark on the model path,
  Host or Port, the warning that Start reads a saved Extra arguments value
  differently, and the note under the options are each held to one line with
  `FullText`, so a longer text never makes the tab higher. Host and Port never
  share a line, and beside a mark that is a note they get more of theirs, so
  any IPv4 address stays readable at the panel's narrowest; Model name and
  Picture file, in the same group, follow them in both. In its worst state with
  the panel at its narrowest, the tab has no room for a further row on
  llama.cpp: it leaves 10 px at 1100 × 696, where a row takes 25, and 11 px at
  1100 × 978, where it takes 34. The second is why Basics' gaps, the warning
  that a host is reachable from other computers and the Extra arguments warning
  are tighter from 978 px up than the usual look there, the two warnings in
  Settings > Server defaults too. Measure at both sizes: at 978 px the panel
  gets less than `TOP_ROW_TALL` while the status bar shows an error.
  `tests/panel-bounds.test.tsx` fails when Basics shows anything that is not a
  field row, a text held to one line or one of the few fixed texts it lists, or
  a row is added on llama.cpp (three on MLX); measure in a browser before
  changing that list or those numbers. It does not render the auto-start button
  or the notice about ion's own defaults, and it cannot see the gaps: a change
  to those needs the browser measurement too.
- **Generation: every field on one line.** The note beside the thinking limit is
  held to its row with `FullText`. In its worst state with the panel at its
  narrowest, llama.cpp's twelve rows leave room for three more: 91 px at
  1100 × 696 and 128 px at 1100 × 978. `tests/panel-bounds.test.tsx` fails when
  a fourth is added or Generation shows anything else that takes height;
  measure in a browser before changing that.
- **Runtime: every field on one line.** In its worst state with the panel at its
  narrowest, llama.cpp's fifteen rows leave room for one more: 36 px at
  1100 × 696 and 47 px at 1100 × 978. A select is 1 px higher than a text field
  from 978 px up; Repeated text's is held to 30 px. `tests/panel-bounds.test.tsx`
  fails when a second row is added or Runtime shows anything else that takes
  height; measure in a browser before changing that.
- **Layout primitives** (`src/components/ui/`):
  - `Splitter`: two panes with a draggable divider and a minimum size for
    each; the position is remembered and a double-click resets it; pane B
    can collapse to its minimum (the log's header bar).
  - `Tabs`: the server panel's tabs and Settings' section list, with a mark
    on a tab that holds an invalid value.
  - `HelpTip`: a "?" button whose help shows on hover or focus; it keeps
    help text out of the layout.
  - `ActionMenu`: the ⋯ menu, also opened at a point by a right-click, laid
    over the page and kept inside the window; a disabled item says why.
  - `FullText`: a text held to one to four lines that takes focus and shows
    the whole text in a tooltip, which takes no room in the layout.
  - `Paged`: a list shown a number of items at a time, with a picker naming
    which of how many show; it keeps the user's place across a resize.

## Windows

Use [Windows process lifecycle](windows-process-lifecycle.md),
[Windows serving](windows-serving.md) and
[settings and paths](settings-and-paths.md) as the implementation contracts.

Engines run through the process-wide kill-on-close Job Object. Diagnostics and
installers do not join it. Hide diagnostic consoles, resolve inbox tools through
`process::system32`, and keep failed child cleanup under retained ownership.
The windowless preset launcher uses the same engine builder and containment.

The qualified llama.cpp build is b12110 with the official CUDA 13.4 engine and
runtime pair. Its preferred folder is
`%LOCALAPPDATA%\com.ion-llm.app\engines\llama.cpp\b12110-win-cuda-13.4-x64`.
Verify archive digests against the upstream release before installing. The
installer bundles neither the inference engine nor NVIDIA runtime DLLs.

Engine keys and runtime data live under `%LOCALAPPDATA%\com.ion-llm.app`.
The existing Roaming `paths.json` bootstrap and user-selected settings/preset
locations remain authoritative. Never remove that bootstrap as a migration
shortcut. Models can remain on UNC storage; mapped drive letters may be absent
at sign-in. Engine keys never travel through IPC, URLs or literal process
arguments. **Copy API key** is the only way a key leaves ion's files: on the
user's click the backend puts ion's own engine key on the system clipboard
and returns only a status; clipboard history tools may keep it. Managed credential probes verify
the same connected engine socket.

The application identifier is `io.github.cjosewski.ion-llm` and publisher is
`Chad Josewski`. Windows packages use NSIS `currentUser` scope. Keeping package
identity separate from `com.ion-llm.app` protects engine/config data when optional
WebView application-data deletion is selected during uninstall.

The per-user logon task uses an interactive token and least privilege, no
execution limit or battery stop, and `IgnoreNew`. It has no scheduler restart
(`RestartOnFailure`): the launcher restarts a crashed auto-start server itself
(see [Windows autostart and installation](windows-autostart.md)). Its action
contains only the installed ion executable and preset ID. Save task XML and binding metadata separately from user settings/presets.
The feasibility spike showed that ending a task can leave descendants alive;
the Job Object is essential. Restart-on-failure was not observed within the
spike's 95-second window and does not establish recovery behavior.

Observed at the Windows Core checkpoint (November 2026): both default fit and
a free-memory-weighted split served Qwen3-30B-A3B Q4_K_M
across two GPUs with every layer offloaded and an explicit 16,384-token context.
Default fit passed the required display-memory margin on the observed workload.
Weights are machine/workload-specific; do not copy recorded workstation values
as universal defaults. Desktop-aware automatic margins remain later work.

From `desktop/`, run `npm run build`, `npm run tauri build` and
`cargo test --locked --workspace`. Keep lockfiles and the declared
Rust version; toolchain changes need separate release-hardening verification.
Hosted CI (`.github/workflows/ci.yml`) runs `npm run build`, `npm test`,
`cargo test --locked --workspace` and
`cargo clippy --locked --workspace --all-targets -- -D warnings` on
Windows, Linux and macOS for every pull request and push to `main` or `release/*`, and
`desktop/scripts/check-launch-policy.sh` on all three, on Windows without the
cases that stop the launcher from outside. A Stop of ion's sign-in launcher
during a Windows run also stops the check's launchers, and fails it.
Console behavior must be observed on a release build. Raw process, account,
model and GPU evidence belongs outside this repository.

## Cross-platform and historical record

Historical (2026-11-06), before the first release; releases now follow the
[P5-04 release checklists](gates/P5-04/README.md). The November 6 owner
direction required macOS/Linux feature updates before their next validation
pass. Complete and review the parity matrix in
[platform parity](platform-parity.md) first, then build and test that same revision
on each target. Earlier regression results do not prove the new parity work.
Platform differences must reflect actual backend capabilities, not silently
ignored UI controls. Native package/run evidence remains necessary after source
review; a pending-Mac exception never substitutes for unfinished parity source.

Historical (November 2026), from the same pre-release planning: before
merging, compare baseline and branch tests on Windows, Linux and macOS,
review Windows spawn sites, and record any pre-existing failures independently.
A simulated macOS cfg build is not macOS runtime evidence. The accepted planning
exception permits a macOS-pending merge only after two days without an available
Mac/CI run; record its actual eligibility and keep the missing run visible.

The superseded Fedora handoff at baseline `7aaecf7` recorded the October 25,
2026 checks: 112 Windows and 130 Linux tests, repeated parallel test runs,
simulated macOS cfg compilation, frontend build and shell syntax checks,
fake-engine/stubbed-tool behavior tests, systemd 259 checks, upstream flag review
and independent reviews. At that checkpoint, real Fedora/Vulkan use, a real
model run, the Linux window and real Mac behavior had not been verified.
Later evidence must identify which gaps it actually closes.

Still-relevant historical facts: Linux probes llama.cpp help for changing flags,
uses Vulkan/RADV and keeps GPU carve-out distinct from system RAM; its Strix Halo
kernel guidance concerns `ttm.pages_limit`. `AMD_VULKAN_ICD=RADV` matters only with
AMDVLK installed and does not select GPU versus CPU. Linux's trusted local-build
search is platform-specific; Windows uses its own pinned resolver.

The original symlink-only model-directory decision was superseded by the user's
editable-path request. The old Windows batch `call common.bat :label` dispatch
defect remains legacy scope; no standalone April rewrite existed. Historical
shell issues included long log/LaunchAgent output, first-run Ctrl+C/trap handling,
and an unterminated final preset line. These are not claims about desktop tests.
The former handoff file was removed during earlier desktop documentation work;
its useful conventions and verification record are retained here.

## Release-hardening details (SDD-02 C-8 to C-12)

These add the details the application contracts above leave out
(SDD-02 C-7). Home replaced the Dashboard and StatusHero the SDD cites; the
rules apply to Home and its components.

- **C-8 Confirmation.** A confirmation is two inline clicks, never
  `window.confirm`, in one of two forms. In Settings (`pages/Settings.tsx`)
  and the server panel's bind confirmation, the first click arms the control
  in place (rose fill, a "Confirm …" label, a Cancel button) and the second
  acts. A delete asks in the server panel's notice slot instead: the row's
  menu item puts a question there with **Cancel** and the named action
  (**Delete**), which acts; its state is in `useDeleteReview`
  (`components/home/useDeleteReview.ts`) and its question in `deleteNotice`
  (`components/home/TopCard.tsx`). A delete
  the backend would refuse (a model a server is serving, any model while a
  download runs) is shown as blocked, never as a question. Deleting a model
  that a preset, Settings' Extra arguments or auto-start names takes a
  further step: **Continue…** acknowledges what it breaks, and only then
  does a new, briefly disabled delete button appear. A model's question
  also names the files the delete removes and, for an ion download folder
  or an MLX model folder, says what stays there, and offers the files that
  came with the model in an unticked box. The picture files ion downloaded
  have a box of their own, with their size: a tick for a small file must
  never take a large one. What uses them asks for the further step only while it is ticked, and
  they have no box while a server uses one of them. One preview (`delete_plan`)
  returns the file plan, what uses the model and the offered picture files as
  typed facts, and a review token over all of it. The delete sends the plan's id and that token back
  (`review`), and the backend refuses it with `review_changed` once the
  files, or what uses the model or the offered picture files, have changed. A call without the token is
  refused too: as `review_changed`, or, for a model a server is serving, as
  served (the plain conflict that says to stop the server). On
  `review_changed`, Home reads the preview again and asks from the first
  step, saying that it changed.
  This applies to confirmations that destroy nothing, too. The backend mirrors
  it with two-phase commands that return a `confirm_*` status or take a
  `confirm_*` argument (`confirm_nonloopback` for a start or a setup save
  beyond loopback, `confirm_options` for one with options that act on this
  computer, which covers network access too when both apply, `confirm_conflict` for autostart, `confirm_migration` for
  path changes, `confirm_all` with the reviewed `plan` for a whole-repository
  download, the `autostart` answer for deleting a preset that auto-start
  starts, which names the reviewed facts); later two-phase commands follow the
  same form. A whole-repository download goes ahead only while the plan it
  sends back still matches: the commit, file count and byte total, and a
  `plan_id` hash of the destination and every file's identity. Otherwise the
  answer is the new plan marked `changed`, and `confirm_all` without a
  matching plan downloads nothing. A download of one quant that asks for picture
  files (`picture`) gets `choose_picture` when the repository has some, and
  sends its choice back with the offer's `plan_id` in the same way; a call
  without `picture` leaves out those whose name starts with `mmproj`. A refusal the UI acts on by its kind is a
  typed conflict: the error envelope's `details.kind` names it (`paths_busy`,
  `review_changed`, `settings_conflict`), facts about it are sibling keys of
  `details`, and the UI reads them through `src/lib/conflictKind.ts`, never
  from the message. `paths_busy` means earlier model or path work still held
  the paths and nothing was changed, so an armed confirmation stays armed.
  `review_changed` means what the user reviewed no longer holds and nothing
  was changed; its `changed` lists `"files"`, `"usage"` or both.
- **C-9 UI details.** Error banner
  `bg-rose-500/10 border border-rose-500/30 text-rose-400 text-xs rounded-lg p-3`;
  section label `text-xs uppercase tracking-wider text-zinc-500`; page title
  `text-2xl font-semibold tracking-tight`; page padding `px-8 py-6`; system UI
  fonts (`index.css`); `.mono` for paths, endpoints and logs; the running
  indicator dot is `#22d3ee` (`index.css`). Drag regions are inline
  `WebkitAppRegion` styles (`components/StatusBar.tsx`,
  `components/IconRail.tsx`), never a CSS
  class, because Tailwind v4's layer ordering drops it.
- **C-10 Log lines.** `classifyLine` (`lib/logClass.ts`) decides a line's
  level from its content, never from stdout or stderr: a level the line
  states wins (llama.cpp's `I`/`W`/`E`/`D` marker, the Python level name of
  `mlx_lm.server`), then content rules, then milestones and HTTP access lines.
  ion passes `--log-prefix` only when the binary's `--help` lists it and
  Recommended flags is on. Engine output is decoded lossily, so bad UTF-8
  never ends the reader (`commands/server.rs`). A line longer than 8 KiB of
  raw bytes is shown as soon as it passes that cap: its head, cut at a
  character boundary, then `… [cut by ion]`; the rest of the line is read
  and dropped. Typical lines are 100 to 200 bytes; verbose request dumps and
  progress written with `\r` only (one line until its final LF) are shown
  cut, so such progress loses its final status. The marker holds no word
  the rules look for, so a cut line keeps the class of its head
  (`golden/log-line-cut.json` holds it for both sides' tests). The backend
  keeps the newest 500 lines and at most 1 MiB of their text
  (`commands/server_log.rs`).
- **C-11 Rust details.** An engine is a trait of associated functions chosen
  at compile time (`engine/mod.rs`, `InferenceEngine`). The engine never
  outlives ion: ion stops it on `RunEvent::Exit` (`src-tauri/src/lib.rs`),
  and on Windows the Job Object ends it with ion's process.
  `panic = "abort"` applies to release builds only (`desktop/Cargo.toml`), so
  a test observes abort behavior only by re-spawning a process. Logs go
  through `tracing` (`logging.rs`), not `println!` or `eprintln!`. Every
  engine process is spawned through the platform spawn helper (`process`);
  other child processes (Doctor probes, system tools) use it too, or carry a
  per-site allow with a reason once SDD-02 FR-20's lint lands.
- **C-12 Frontend details.** Nothing engine-specific renders before the
  platform is known (`App.tsx` waits for it). Errors render only through
  `formatError()` (`lib/errorText.ts`) and the C-9 banner.
