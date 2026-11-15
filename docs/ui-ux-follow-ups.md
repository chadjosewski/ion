# UI/UX follow-ups

This document tracks requested improvements and implementation evidence.
Implemented items have automated validation and native macOS spot-checks
recorded below; remaining acceptance checks are explicit.

## REQUESTED — engine settings — 2026-11-12

**Owner direction:** Make Herd's engine settings easier to understand and set.

**Status:** Requirement recorded; scope and acceptance checks remain to be
defined in the applicable milestone plan. Typed fields for common settings are
planned in [SDD-02](sdd/SDD-02-herd-release-hardening.md) FR-32.

For the newer context-capacity guidance, November 8 automated results and the
AI Accelerator handoff, see [Mac capstone handoff](mac-capstone-handoff.md).
The November 7 results below do not validate that later feature or the full
November 8 working tree.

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
opens the engine's built-in browser chat. Herd uses MLX on macOS; the installed
MLX server exposes an API and has no browser chat page at its root URL. Simply
enabling the existing button would open a missing page.

**Implementation:** Dashboard and Server now show **Connect a chat client** for
MLX. Its inline panel uses the retained running endpoint and offers selectable
fields with copy success/failure feedback. **Model ID** selects the model used
to start the managed server; a fresh response must confirm that model. Stopped,
loading and unavailable states give explicit guidance. Server changes and
invalidated service status discard stale probes.
API-key placeholder guidance applies to Herd's MLX server; unrelated external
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
