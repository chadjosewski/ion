# UI/UX follow-ups

This document tracks requested improvements and implementation evidence.
Implemented items have automated validation and native macOS spot-checks
recorded below; remaining acceptance checks are explicit.

## IMPLEMENTED — native checks open: engine settings — requested 2026-11-12

**Owner direction:** Make ion's engine settings easier to understand and set.

**Status:** The typed llama.cpp fields planned in
[SDD-02](sdd/SDD-02-herd-release-hardening.md) FR-32 are implemented: they are
set from the **Runtime** and **Generation** tabs of Home's server panel
(`advanced` in [configuration](configuration.md)). The release that shipped
them is not recorded here, and no native check of them is recorded here; the
open one is in [outstanding native checks](platform-parity.md#outstanding-native-checks).

The November 7 results below do not validate that later feature or the full
November 8 working tree.

## IMPLEMENTED — native checks open: Home screen — 2026-11-26

**Superseded in part (2026-12-18):** the no-scroll layout has since replaced
the sidebar with an icon rail, moved the hardware line into the status bar and
replaced the top card's **Options** with the server panel's tabs. This entry's
description of those parts records the earlier Home; the design and its As
built section are in
[the F2 UI redesign](superpowers/specs/2026-12-17-f2-ui-redesign-design.md).

**Observed:** Starting a model took three tabs: **Select** on Models quietly set
the server's model, and **Launch** on Presets jumped to Server by another route.
Between clicks it was unclear what was happening, a refused launch check looked
like a frozen page, and budgets were shown as raw byte counts.

**Implementation:** One **Home** screen replaces Dashboard, Models, Server and
Presets; the sidebar has Home, Doctor and Settings, and an old page value opens
Home. Home shows a hardware line, the top card with what **Start server**
launches (the last started configuration, or the server that runs) and its
**Options**, the model list with saved setups under their model, and the server
log panel with **Pop out**. With a launch policy provider, every row is checked
in the background, one check at a time, and shows Checking, Fits, Tight,
Doesn't fit, Not measured, Can't check or Setup problem; free ion checks only
the top card. While ion's own server, or the sign-in task's server ion
recognises, runs, rows read "if you switch" and Start on another row checks,
stops, then starts. Doctor gains a System section with the processor,
operating system, memory and GPU carve-out. Closing the main window also closes
the log window, so the managed server stops as ion exits.

Native acceptance, still open, on the Windows workstation:

- Open ion: the last started model is on top; **Start server** starts it, and
  the progress steps appear in order.
- Pick another model: it moves to the top, its row's state matches the top
  card's fresh check, and Start starts it.
- An unmeasured model with no proven shortfall shows "not measured yet" and
  **Measure**, never a red banner with no way out.
- A model whose file is verified for the first time shows Checking with the
  provider's progress for as long as the verification runs, and then its real
  state.
- With ion's own server running, rows read "if you switch"; selecting another
  row puts it in the top card with the running server still shown, and Start
  there checks, stops, then starts it, and the card shows the values the Start
  chose. A switch whose Start is refused after the stop offers **Start the
  previous configuration**, and nothing restarts by itself.
- With the sign-in task's server running, Home opens on the Running card, owned
  by ion's sign-in task, and rows read "if you switch", those on its port
  included. Start on another row checks, shows "Stopping the sign-in server…",
  ends the task, waits for the port, then starts the row and shows the values
  the Start chose; the Running card then shows ion's own server, and the task
  stays stopped until the next sign-in or until it is run from Task Scheduler.
  **Stop** on the sign-in server's Running card ends the task. A switch whose
  replacing check refuses leaves the sign-in server running. This check waits
  for the launch policy provider side that releases a stopped launch's
  reservations in its end-of-launch work: until it has landed, the Start after
  Stop task can be refused because the stopped launch still holds its
  reservation, and the switch then ends with **Start the previous
  configuration**, which will probably be refused for the same reason.
- With a server on the bound preset's port that ion does not recognise as the
  sign-in task's (for example a llama-server started by hand, from another
  folder or from the same engine program), rows on that port show the one Setup
  banner naming the port, rows on other ports show their fit, and no row reads
  "if you switch".
- With the sign-in task's server running, read ion's real task from the
  desktop user's standard (not elevated) token: its principal uses
  `InteractiveToken` and `LeastPrivilege`, `GetInstances(0)` returns exactly one
  instance, and that instance's `EnginePID` is the launcher's process id, the
  parent of the engine listening on the bound preset's address, running the
  binding's `exe_path` with `--serve-preset "<bound id>"`. Record the Windows
  build number, and whether a task with a raised run level is hidden from that
  token.
- While ion's task runs but its launcher does not hold the bound preset's port,
  ion's launcher program started by hand with `--serve-preset` for another
  saved setup on that address leaves rows on that port the one Setup banner
  naming the port, no row reads "if you switch", and the task is not stopped.
- With another program on ion's port, the top card and the banner show one
  Setup problem with the program's port, and **Check again** clears it once the
  port is free.
- **Open chat** on a running llama.cpp server, then **Copy API key**: the key
  pasted into the chat page's prompt is accepted.
- The log panel opens when a start begins. **Pop out** opens one log window
  with the recent history, a second click focuses it, **Clear** in either
  window clears both, and **Stop** shows Stopped, not a failure.
- With the log window open, closing the main window closes the log window too,
  ion exits, and the managed server stops.
- No raw byte counts anywhere; "Chosen automatically" and the marks inside
  Options are not rose.
- A missing engine program, and an unverifiable key on a non-loopback launch,
  each show as one Setup problem with its fix, before Start is clicked.
- **Check again** or **Try again** shows "Checking again…" until the answer
  arrives, and the top card shows the time of its answer.
- Every model row and saved setup shows its GGUF or MLX tag.
- After a refusal's action changes a Settings value, the Options fields'
  placeholders show the new Settings value without reopening Home.
- With a provider that marks a badge control, saved setups and the top card
  show the chosen option's label as a neutral badge, under every row state;
  free ion shows none. No provider marks a badge control yet, so this stays
  open until one does.
- Background checks for every row do not make the app laggy; how long a full
  pass takes is recorded.
- macOS and Linux: Home's native checks have not been run.

## IMPLEMENTED — native checks partial: Download status and action clarity — 2026-11-07

**Observed:** The user reported that **Start download** for Nemotron Super
appeared to do nothing; the model was listed as installed.

**Inference, not a verified request outcome:** The MLX downloader can skip files
whose sizes match the repository listing, and the previous UI hid the finished state.
This could explain the impression of no response. The outcome of the user's
specific clicked request has not been proven.

**Implementation:** Preparing, progress, errors, cancellation and the final
result remain visible beside the download action. A completed request reports
that files were already downloaded only when the backend verifies all selected
files are present under its repository-file-size checks. The result explains
that selecting the installed model and starting its server are separate steps.
Request identifiers prevent late events from replacing a newer request's state.

Acceptance:

- Show preparing, progress and the final result adjacent to the download action.
- Show “already installed” or “up to date” only after verifying that condition;
  a successful request needing no new files still receives visible confirmation.
- Keep errors and cancellation visible, with a clear, recoverable next action.
- Distinguish downloading a model from selecting it and starting its server.

## IMPLEMENTED — macOS notice checked: MLX local-access notice comprehension — 2026-11-07

**Observed:** The MLX loopback notice was confused with the apparent download
failure. These describe different parts of the workflow.

**Implementation:** Neutral local-access guidance now sits with the Server and
Settings connection controls and in the chat-client panel. It explains same-Mac
access, the lack of incoming MLX API-key authentication, and the separate role
of Hugging Face download tokens. The generic orange notice was removed from
advanced options; real non-loopback validation errors and restrictions remain.

Acceptance:

- Explain that compatible clients on the same Mac can use the running MLX
  server, and show its actual configured loopback endpoint.
- State explicitly that local server access is independent of Hugging Face
  download tokens and repository access.
- Place this contextual information in Server/access settings, where it cannot
  be mistaken for a failed-download message.
- Preserve MLX's loopback safety restriction; do not suggest disabling it.

## IMPLEMENTED — macOS workflow checked: Chat access on macOS — 2026-11-07

**Observed:** The user expected **Open chat** on the Mac Dashboard and Server
pages, but the buttons are absent.

**Confirmed behavior:** The shared button renders only for llama.cpp, where it
opens the engine's built-in browser chat. ion uses MLX on macOS; the installed
MLX server exposes an API and has no browser chat page at its root URL. Simply
enabling the existing button would open a missing page.

**Implementation:** Dashboard and Server now show **Connect a chat client** for
MLX. Its inline panel uses the retained running endpoint and offers selectable
fields with copy success/failure feedback. **Model ID** selects the model used
to start the managed server; a fresh response must confirm that model. Stopped,
loading and unavailable states give explicit guidance. Server changes and
invalidated service status discard stale probes.
API-key placeholder guidance applies to ion's MLX server; unrelated external
servers retain their own authentication requirements. The llama.cpp **Open
chat** action is unchanged.

**Native finding and correction:** MLX lists cached models before appending the
configured model; the first item does not establish the loaded model. The
macOS probe now matches the retained launch path, or its resolved path, against
the full list. It returns the original launch identifier so MLX's default
adapter settings remain effective. A changed server generation, model or
endpoint discards the result. Unmatched or unowned servers have no confirmed
model ID. Regression checks cover the unrelated-cached-model-first case, and
the corrected installed build passed the ready-state checks recorded below.

Acceptance:

- Provide a visible MLX chat-access action on both Dashboard and Server, such
  as **Connect a chat client**, instead of silently omitting the workflow.
- Show a copyable OpenAI-compatible base URL using the actual endpoint plus
  `/v1`, and a confirmed launch-model ID when known; explain how a client uses
  them without treating a cached-model listing as live residency.
- Explain that this connection is for a client on the same Mac and preserve
  the loopback restriction. Do not confuse server access with download tokens.
- Make loading, stopped and unavailable-model states clear, and preserve the
  existing working **Open chat** action for llama.cpp.
- An integrated MLX chat interface remains a separate product decision; this
  follow-up does not claim that chat has been implemented.

## Automated validation checkpoint — 2026-11-07

- Frontend production build and macOS application build passed. The final
  signed app was rebuilt and installed on November 7.
- Rust suite passed: 178 tests, no failures, including the MLX model-list
  matching and generation-change regressions.
- Download-feedback, chat-connection, bind-guard and Settings preset-loading
  regression scripts passed.

## Installed macOS checkpoint — 2026-11-07

- Nemotron Super showed **Already downloaded — checked against repository file
  sizes**. The result persisted after closing the form and navigating away and back.
- An invalid repository ID showed persistent **Download failed** feedback with
  repository/token guidance. Retrying Mistral cleared the error and showed
  **Already downloaded**.
- Server and Settings showed the neutral local-access notice, separate from
  Hugging Face download access.
- Dashboard and Server showed stopped guidance; Server also showed loading
  guidance. On the final installed build, both ready panels showed
  `http://127.0.0.1:8080/v1` and the correct
  retained Mistral launch-model ID, rather than the first unrelated cached entry.
  Both URL and Model ID copy controls showed **Copied**.
- A local `/v1/chat/completions` request using the displayed model ID and
  `max_tokens: 1` returned HTTP 200 with a completion.
- Stopping the test server cleared the connection fields and restored stopped
  guidance. The test server remains stopped and the prior UI model selection
  was restored. Existing models were preserved, and configuration file hashes
  matched before and after installation.
- Native cancellation, real payload progress and minimum-window layout remain
  untested. Windows and Linux native checks remain pending for all three items.

These results do not establish the outcome of the originally reported download
click or close the remaining native acceptance checks above.
