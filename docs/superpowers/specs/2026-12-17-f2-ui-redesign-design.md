# F2 UI redesign and F3 auto-start rework: design

Date: 2026-12-17. Part of the v0.1.0 fix round. Approved by the owner from HTML mockups of Home (layout and a selected preset), Doctor and Settings, which are not kept in this repository. The section **As built** at the end records where the build differs.

## Intent

The owner's requirement (F2): "The UI needs to be redesigned. You shouldn't have to scroll for anything. Ever. This is a server grade application." ion is an operator's tool for a machine that serves models. Every control and every piece of status should be on screen at once, the way an operator's console is, and the window should shrink only to a size where every element is still available. A hands-on macOS test found content cut off at the 960 × 640 minimum, the running card covering the catalog, and the model list and download progress reachable only by scrolling.

F3 (owner): auto-start on login is confusing. The controls were close; the behaviour was wrong: installing started a server at once, and there was no deliberate recovery option.

## Goals

1. **No page scrolls** (owner's rule A). Every page fits its window. The only regions that may scroll are those whose content has no fixed size, each inside its own fixed box: the model list and the server log. Everything else fits.
2. **Design size about 1840 × 1000** (logical pixels), just under 1920 × 1080. ion opens at that size, or at the screen's work area if that is smaller.
3. **A smaller floor** (owner's choice "design size, smaller floor"): the window may shrink below the design size, down to the sum of the panes' minimum sizes, in a tighter layout, so laptops at 150% scaling and MacBooks still work. Below the floor the window does not shrink.
4. **Home**: layout A's frame with layout B's server panel (owner's choice), detailed below.
5. **Doctor**: as drawn (owner approved).
6. **Settings**: option B, one section at a time beside a section list (owner's choice).
7. **F3**: Install never starts a server; recovery after a crash or a restart is an option, off by default; recovery happens at sign-in (owner chose A).
8. Fold in the fix round's UI items this layout settles: F1 (download progress out of view), sidebar status lagging the server card, "Try again" on every model row with no explanation, and updating a preset versus saving a new one.

## Non-goals

- **Start at boot before anyone signs in** (owner's option B). Deferred to the server-version work (the daemon). This round keeps the per-user, unelevated sign-in trigger.
- New engine features, new option fields, or changes to what any option does. Every existing field keeps its meaning, validation and override-source behaviour; only where it is shown changes.
- Port-conflict wording, the fix round's Linux items and macOS documentation items: separate work, except where noted under "Touches".
- Showing the engine key in the UI. The owner kept the convention: keys never reach the webview (`docs/conventions.md`). **Copy API key** stays the only way out.

## Anti-goals (a failure even if it works)

- A page, panel or tab that scrolls, other than the model list and the log.
- Hiding a control at the floor size. Tighter is acceptable; missing is not.
- A dialog or overlay that covers the fit result while options are edited (why layout C lost).
- `window.confirm`, or any browser dialog, for confirmations (project rule: inline confirmation).
- Two places that state the server's status and can disagree.
- An Install click that starts a server.

## Constraints

- Project rules (CLAUDE.md, AGENTS.md, `docs/conventions.md`): sky/cyan/orange palette only (zinc neutrals, rose for danger as today); inline delete confirmation plus an additional confirmation for named model references; inline `WebkitAppRegion` style for drag regions; content-based log classification; an active model or a running download is a backend deletion blocker, not a dismissible warning.
- Stack: React 19, Tailwind v4, Zustand v5, Tauri 2. macOS keeps its overlay title bar and drag strip.
- Window size is set in `src-tauri/tauri.conf.json` (today 1280 × 800, minimum 960 × 640).
- The floor must fit a 1920 × 1080 display at 150% scaling with the Windows taskbar (about 1280 × 690 logical for the outer window) and a 13-inch MacBook Air (1440 × 900 logical, less the menu bar and Dock). If the sum of pane minimums cannot meet that, report it rather than letting a control disappear.
- Checks: `cargo test --locked --workspace`, `npm run build`, `npm test` (the `scripts/test-*.mjs` renders, including `test-top-card.mjs`), clippy; the IPC golden (`desktop/golden/ipc-surface.json`) changes only if a command changes.

## Approaches considered (Home)

- **A · Dashboard panes**: status bar on top, icon rail, server card and model list side by side, log along the bottom; Options in a tabbed dialog over Home.
- **B · Master-detail**: model list on the left, the selected model's settings in tabs on the right, log at the bottom.
- **C · Today's stack, tightened**: same sidebar and stack with fixed boxes; Options in a tabbed dialog. Smallest change, but the dialog covers the fit result.

**Chosen: A's frame with B's server panel.** The owner liked A's overall arrangement and B's tabbed, always-visible server panel. No dialog covers anything.

## The design

### Frame (every page)

- **Status bar** across the top, the only place the server's state is summarised. It reads from one source, the store's server status, and shows each phase: stopped ("Server stopped · not listening"), starting, running ("Running · model · endpoint · ctx N"), stopping, sign-in/auto-start server, and an external server. It replaces the sidebar footer, which fixes the lag the fix round reported. The hardware line (GPU and RAM free) moves to the right end of the bar, including its "Reading hardware…" and failure states.
- **Icon rail** replaces the 220 px sidebar: Home, Doctor, Settings icons with tooltips; the active item marked as today. The logo and "Local LLM manager" subtitle go.
- App-level error banners (platform, server, status, download errors) appear in a fixed strip under the status bar, not in a scrolling area.
- The main area no longer has `overflow-y-auto`.

### Home

Three panes under the status bar: the **server panel** (left), **Your models** (right) and the **server log** (bottom, full width).

**Movable dividers.** A vertical divider between the server panel and Your models; a horizontal divider above the log. Each pane has a minimum size: the server panel no narrower than its header buttons and two field columns need, Your models at least its header plus a few rows, the log down to its header bar alone (which replaces today's open/close toggle). ion remembers divider positions across restarts; double-clicking a divider resets it. The window floor is the sum of these minimums plus the status bar and rail.

**Server panel.** Header: a kind label (**MODEL** or **PRESET**), the name, the model file and format tag, then the actions on the right. Under the header, the fit line exactly as today ("✓ Fits · context N", "◐ Tight", "✕ Doesn't fit…", "○ Not measured yet", "Setup problem…", "Couldn't check…", the checking spinner), with "Check again" and the "Checked HH:MM:SS" time. Then tabs:

- **Basics**: Host, Port, Context size, GPU layers, Threads, Extra arguments (MLX: Host, Port, Extra arguments), "Set as auto-start default" where it appears today, and the non-loopback warning.
- **Runtime**: the 14 Advanced runtime fields.
- **Generation**: the 10 generation fields, including the Stop strings list.
- **Placement**: the device placement fields (device list with Earlier/Later/Remove, Add engine device, Use CPU only, Tensor split, Main GPU).
- **Fit check**: the decision panel, the measure text, the last-start-refused panel, the restart preview, and launch policy extension controls.
- **Live** (only while this panel shows the running server): GPU layers offloaded, last tokens per second, serving notes, per-slot request observations, and the start progress (Checking fit → Starting engine → Loading model → Ready) while starting.

Each field is one row: label, value or control, and the engine default or override source in muted text, with the help text behind a "?" beside the label (tooltip on hover or focus, also reachable by keyboard). Changed values show in orange, with a per-field Reset as today. Each tab's content must fit the panel at the floor size without scrolling; if a tab cannot, split it.

**Selecting.** Clicking a model or preset row loads it into the server panel. Clicking the running server's row shows it with the Live tab. While a server runs and another row is selected, the panel shows that row's setup and its primary button reads **Switch to this** in place of **Start server**; the status bar still names the running server.

**Header actions by state:**

| Selected | Buttons |
|---|---|
| Model, nothing running | Start server · Save as preset… · ⋯ |
| Preset, nothing running | Start server · Save to "name" · Save as new… · ⋯ |
| Running server | Open chat · Copy API key · Stop · save buttons as above · ⋯ (MLX: its chat connection in place of Open chat / Copy API key; external servers: no Stop, no Copy, as today) |
| Another row while running | Switch to this · save buttons as above · ⋯ |

**Unsaved edits** (*Claude's call*). There is one draft at a time, as today. Selecting another row while the panel has unsaved changes shows an inline prompt in the panel header: "2 unsaved changes to name" with **Save**, **Discard** and **Cancel** (for a model: **Save as preset…**, Discard, Cancel). No per-row drafts.

**The running server's settings** (*Claude's call*). On the running row the tabs are editable. Changes apply at the next start, and the existing restart preview ("If you restart the server now", old/new diff) shows in Fit check. The header gains the save buttons for the running preset or model next to Open chat, Copy API key and Stop.

**Presets (update versus save new).** A preset header reads "PRESET name", lists unsaved changes ("2 unsaved changes: Context size, Temperature"), and the preset's row gets a dot. **Save to "name"** updates that preset. **Save as new…** asks for a name inline and creates another. There is no name-matching rule any more (today Save Preset updates when the typed name matches, `TopCard.tsx:921`). Saving works while a server runs and applies at the next start.

**⋯ menu**, also opened by **right-clicking a row** in Your models (owner):
- Model: Delete model…, Show in folder.
- Preset: Rename, Delete preset, Set as auto-start default.
- Incomplete download: Delete partial download.
- "Try again" moves here, only for rows where a retry means something, labelled by what it retries (for example "Check fit again"), with the reason shown. It no longer appears on every row.

**Delete model.** Inline in the server panel, never a browser dialog: "Delete name (size) from folder?" with Cancel and Delete. When presets use the model, the panel lists them and the button says how many break ("Delete model and break 2 presets"). While the model is running or a download is writing it, Delete is disabled with the reason; the backend refuses it too. Delete preset removes only the preset entry.

**Your models.** One-line rows: name, size, fit mark (✓ ◐ ✕ ○, or "● running"), "Auto-start default" chip when it applies (renamed from "Sign-in default"). Presets are indented under their model. The pane scrolls inside itself. The footer keeps "{size} total · in the configured models folder". The empty state and the setup-problem banner stay, inside the pane.

**Download (F1).** **+ Download** opens the catalog (recommended models, custom repo id, quant filter, Start download, the whole-repo confirmation) in the server panel, with Close. Download progress (repo, file i of n, bytes, percent, bar, Cancel or Dismiss, follow-up hint) is pinned at the top of Your models, outside its scrolling list, so it stays in view after the catalog closes.

**Server log.** Full width along the bottom, header with Clear and Pop out (and "From the auto-start log file" when it applies), body scrolls inside itself. Dragged down to its header bar it is collapsed. It still opens by itself while a server runs or lines exist, unless the owner has collapsed it.

**Empty and loading states.** "No model to start yet. Download one below, or check the models folder in Settings" goes in the server panel; "Loading…" in each pane.

### Doctor (as drawn, approved)

- Summary strip on top: the status ("ion is healthy" / "Minor issues — ion will still work" / "Attention required"), "N passed · N warnings · N failures", "Last run HH:MM:SS", and Re-run checks.
- Below it, one column per checkpoint (Storage when present, Hardware, Dependencies, Models, Server) and a System column (CPU or Chip, GPU, OS, Memory used / free / total and the carve-out). Each check is one row, label and mono detail; its hint sits under it.
- At the floor size the columns may wrap into two rows of cards; nothing scrolls.

### Settings (option B)

- A section list on the left: Server defaults, Auto-start on login, Paths, Hugging Face, Reset, About. One section shows at a time beside it.
- Each section's content fits the page at the floor size without scrolling, using the one-row field style with help behind "?". Server defaults keeps its Recommended flags toggle and explanation (explanation behind "?").
- Reset keeps its rose treatment and inline confirmation.

### F3: Auto-start on login

The controls stay close to today's: the bound default (preset), Install / Remove, state badge, Refresh status, Stop service or Stop task, the unit or task path, journal and policy notes.

Changes:

1. **Install never starts a server.** It only registers the sign-in task (Windows), user unit (Linux) or LaunchAgent (macOS). Today all three start at once: Windows runs the task after creating it (`task.rs`, the `/run` after install), Linux runs `systemctl --user start --no-block`, macOS loads the agent with `RunAtLoad`. After this change the server first starts at the next sign-in. The confirmation reads that way (for example "Installed. It starts at your next sign-in.").
2. **Auto-start stays off by default.** Nothing is registered until the user installs it.
3. **Recovery option**, off by default: "Restart the server after a crash" (wording the builder may tune). It covers **only the server the installed auto-start runs** (owner). It sits in Settings → Auto-start and is available once auto-start is installed; changing it updates the installed task or unit. It covers an engine or launcher crash while signed in; after a restart or power failure the server comes back at the next sign-in, which the sign-in trigger already does. A server started from the ion window is not restarted.
   - *Claude's call, mechanism:* the requirement is the behaviour, not a particular scheduler setting. macOS `KeepAlive` and the Windows task's `RestartOnFailure` cannot exclude exit codes, so the builder may implement recovery as a bounded relaunch loop in the launcher, the same on all three platforms, with the scheduler's own restart settings removed. Whatever the mechanism: exit codes that mean refusal, invalid configuration or policy stop (today 2, 4, 5, 6, 7; SDD-01 FR-16) never restart, and the loop must not stack on top of the launcher's existing startup retries.
   - *Claude's call, limit:* restarts are bounded: at most 3 tries, one minute apart, then the server stays stopped and the failure is logged and shown in Settings' state badge. The count resets after the server has run for 10 minutes.
4. **Default saved note.** When a model or preset is chosen as the auto-start default, the confirmation reads exactly **"Auto-Start Default Saved"** (owner). The chip and menu item use "Auto-start default" to match. **Set as auto-start default** is on the ⋯ menu for models as well as presets.
   - **A model as the default** (owner): ion saves the model's current settings as a preset behind the scenes and binds that preset; the user never has to create a preset first. The implicit preset is visible in Your models under its model (builder picks a clear name, for example "model · auto-start"), and editing it works like any preset.
   - *Claude's call, installed task follows the default:* choosing a new default while auto-start is installed re-registers the task or unit to the new preset (safe now that registering never starts a server), so the note is true. Today the installed task keeps its old preset and Settings warns "bound to X"; that warning goes.
5. Saving a preset no longer requires the server to be stopped (see Presets).
6. *Claude's call, existing v0.1.0 installs:* v0.1.0 tasks and units restart on failure today. On upgrade, ion shows them with recovery **on**, matching what they actually do, and leaves them working; turning recovery off rewrites them. Nothing changes silently.

## Touches (other fix-round items this design settles)

- Sidebar status lag: fixed by the single status bar.
- "Try again" on every row: replaced by the ⋯ menu entry described above.
- Update a preset versus save a new one: two named save buttons.
- F1: progress pinned in Your models.
- Linux with NVIDIA (unsupported): its notice belongs in Doctor's Hardware column and, as a one-line warning, in the status bar's hardware area. The detection itself is not part of this design.
- After F2 lands, re-run the earlier macOS checks of start progress, the minimum window and context on the new UI.

## Left to the builder

- Component structure, the splitter implementation (a small library or hand-written), and where divider sizes are stored (the existing settings file or local storage).
- Exact pane minimums and the resulting window floor, within the constraint above; the opening size when the screen is smaller than the design size.
- Icons for the rail, the ⋯ menu's styling, tooltip behaviour for "?".
- How each tab's fields are arranged into columns, provided nothing scrolls at the floor.
- Wording of new status and recovery strings, except the owner-fixed "Auto-Start Default Saved".
- Test updates for the render tests that assert on today's layout.

## As built

Where the build differs from this design, and why.

- **Six tabs kept; the floor raised to 1100 × 978.** The design allowed splitting a tab that did not fit and capped the floor at about 1280 × 690. Measured with every field on one line, the tallest tabs still needed about twice the floor's height, and splitting Runtime and Generation was set aside in favour of the six approved tabs. The server panel's content is bounded instead (below), and the window's minimum height follows from a fixed budget for Home's top row: `TOP_ROW_MIN` = 793 px, at most 815, so the minimum stays under the 1000 px design height (status bar 37 + padding 24 + 793 + divider 4 + a 120 px log = 978). That floor does not fit a 1920 × 1080 display at 125% or 150% scaling, nor a 13-inch MacBook Air's screen of about 900 logical pixels in height. There ion opens maximized, as on any screen smaller than the design size, but the window cannot shrink below the floor.
- **The log sits under the server panel, not across the bottom.** The owner asked for it on 2026-12-18, after using the build: the log and the server panel share the left side, and Your models takes the full height of the right side. The same two dividers apply and the window's floor does not change. The log can be dragged up to the bottom of the Runtime tab's fields, or of the open tab's when those reach lower, rather than stopping at the panel's fixed 793 px.
- **One notice slot above the tabs.** In place of several status lines under the header, one line shows the most urgent notice (an open question first, so a waiting Confirm or Cancel never hides behind an error), with a **Notice n of N** picker for the rest. Every notice and its actions stay reachable through it.
- **Fit check one panel at a time.** Its decision, measure text, refused start, restart preview and launch policy controls show one at a time, chosen with a **Panel n of N** picker; long headlines and findings are held to a few lines with the whole text on focus.
- **Launch policy controls paged.** They are Fit check's last panel and show one row (up to three controls) at a time; twelve controls together did not fit the budget.
- **Stop strings one at a time.** One string editor shows, with a **String n of N** picker and add and remove buttons, so the row is as high for one string as for many.
- **No separate Edit.** Selecting a row loads it into the server panel, whose tabs are the editor. Rows show name, size, fit mark, chip and dot, without the GGUF or MLX tag.
- **Two-step delete for a model that presets use.** The project rule requires an additional confirmation for named model references, so a single "Delete model and break 2 presets" button was not enough. The first step names the presets that break, with **Cancel** and **Continue…**, which deletes nothing. The second step shows **Delete model and break n presets** with **Cancel** in Continue…'s place; the delete button is a new button, disabled for a moment as it appears, and focus that was on Continue… moves to Cancel, so a double-click or a held key cannot answer both steps. A model nothing names keeps one step (**Cancel** or **Delete**).
- **+ Download waits for an answer.** While the server panel asks a question (a delete, unsaved changes, network access), **+ Download** is disabled and says why: "Answer the question in the server panel first."
- **Settings keeps its "bound to" warning.** Item 4 said the warning goes once choosing a default re-registers the task. A re-registration can still fail or wait for a running auto-start server, so Settings keeps the warning when the installed task names another preset, with **Re-bind to default** beside it.
- **Long lists are paged.** Doctor shows a section's checks a page at a time, not one row per check in wrapping columns. Live shows one request slot at a time, with a picker. Decision findings, actions and tables, and the download form's catalog and quant list, are paged too. Each of them otherwise grew past the floor with a long list.
- **MLX chat connection in Fit check.** On a running MLX server the header's chat button opens the connection details as one of Fit check's panels, rather than showing them in the header, which has room for one line.
- **Empty-state copy.** The server panel says "No model to start yet. Use + Download in Your models, or check the models folder in Settings": the download form opens from Your models' header, not below.
- **Unsaved count first in the header.** The header shows "n unsaved" before the changed fields' names, and the names give way when the header is narrow; the whole list is on the count's tooltip and shows on focus.
- **Unsaved changes are counted against the saved preset.** On a card that names a preset, Last used included, the unsaved list compares the panel with that preset's saved configuration. **Save to "name"** writes exactly what the list names and is disabled while the list is empty. Starting a server launches what the panel shows and keeps the edits listed until they are saved or discarded.
- **Home stays mounted behind Doctor and Settings.** Leaving Home hides it rather than closing it, so the panel's edits, the unsaved list and the download form are there on return; Home reads its models, presets and the auto-start server again when it shows again.
- **The header's ⋯ is not wired.** The ⋯ on each row of Your models and a right-click on a row carry every action in the table above; the server panel's header has no ⋯ of its own.
- **Deletes the backend refuses show as blocked.** While a download runs, every model's Delete is disabled and says to wait for it or cancel it. A model a server is serving gets a notice with **Cancel** only, saying to stop the server first, rather than the two-step confirmation.
- **The floor lowered to 1100 × 696 (2026-12-19).** The owner asked for a window that goes lower than 978 px, after using the build. `TOP_ROW_MIN` is now 599 px and the log under it may shrink to its 32 px title bar (37 + 24 + 599 + 4 + 32 = 696). The earlier budget of 793 px stays as `TOP_ROW_TALL` for windows of 978 px and more, which keep their spacing. Lower windows are denser: tighter rows and cards, texts held to fewer lines, shorter pages in Fit check's lists, two fields to a line in Settings > Paths, and Home's error banner over Your models instead of over the server panel. The floor still does not fit a 1920 × 1080 display at 150% scaling.
- **A Runtime that is not shown never takes the log under 120 px.** The server panel always holds its open tab. Of an unseen Runtime's height it keeps as much as leaves the log 120 px, which in a low window is not all of it. The download form and a card without tabs count as the open tab. The log moves when a tall tab opens, returns to its stored height afterwards, and keeps its newest lines in view.
- **The scroll bars always show.** The owner asked for them on the server log and Your models. Both lists, and the pop-out log, show a 10 px bar whose track stays when nothing overflows.
- **The status bar keeps naming an outside server after Port moves.** When a server ion does not manage answers on the port and Home's configuration moves to another one (Use another port and a new Port, or a row on another port), the bar reads "Server stopped · External server on 127.0.0.1:8080", in the external server's sky tone, rather than "Server stopped · not listening". ion keeps asking that server every 3 seconds, and the line goes once it stops answering, once ion's own server starts, or once the configuration returns to its port. A server that holds the port but does not answer the status check still reads as not listening.
- **An extra-arguments warning holds its quoting hint.** When saved extra arguments now split differently, the hint about quotes stands in the warning's own line and tooltip, at every window height.
