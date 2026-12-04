# Herd macOS handoff for the AI Accelerator capstone

As of **November 8, 2026**. This handoff covers the additional work in Herd's
Tauri desktop application, `desktop/`, on Apple Silicon. It supplements the
[platform parity record](platform-parity.md) and the detailed
[November 7 usability checkpoint](ui-ux-follow-ups.md). The legacy `mac/` shell
application is outside this change set.

The implementation was uncommitted at review; the commit containing this handoff
records the reviewed change set. Its Git baseline is
`aefdeaccb2d0b40e0d21d5eb6968c770d65305a0` (desktop platform adapters and startup
ownership). That commit alone does not contain the changes described here:
both modified tracked files and new source and regression scripts form this
change set. No release, notarization or complete native platform acceptance is
claimed.

The [source manifest](mac-capstone-source-manifest.sha256) identifies 78 files
after the November 8 automated checks. The manifest's SHA-256 is
`cef751dbf0bbed87682aac9c33cc2c9fc1b9afede92c521da01363416f37a8ee`.
It covers frontend/backend source, capabilities, regression scripts and main
configuration/lockfiles; it excludes documentation, `.omc/`, generated outputs
and icons. This is a post-test identifier, not a before/after source-freeze
comparison. Its scope differs from the earlier 74-file parity manifest, so
their hashes are not directly comparable. The commit containing this
document provides the Git identity for the full handoff.

## Capstone summary

Herd manages local language-model inference through a shared desktop interface
with native engine adapters. The Mac implementation uses MLX on Apple Silicon.
This increment addresses practical barriers between acquiring a model and
using it: ambiguous download outcomes, unclear local-access guidance, missing
chat-client connection information, native window dragging, and uncertainty
about model context capacity.

The work adds persistent download feedback tied to individual requests,
connection panels that identify the model used to start the managed MLX server,
and separate displays for a model's declared context, the server's context
behavior, and estimated memory fit. These changes preserve MLX's loopback-only
access contract and distinguish Hugging Face download credentials from server
access. The engineering contribution is an observable local inference workflow
with explicit uncertainty and regression coverage.

The November 7 installed Mac checkpoint demonstrated download-result persistence,
recoverable error feedback, correct connection fields, and a successful local
chat completion using the displayed model identifier. On November 8, the current
working tree passed the frontend build, five regression scripts and 187 Rust
tests. Native checks for the newer context display and several service and
process-lifetime scenarios remain outstanding. These results establish specific
functional outcomes; they do not establish measured productivity gains,
inference performance improvements, model quality or universal client compatibility.

## Changes and implementation map

All paths below are relative to the repository root.

| Area | Implemented behavior | Main files |
| --- | --- | --- |
| Mac window interaction | Overlay spacers use Tauri drag-region attributes and an explicit dragging capability; the main spacer stays outside the scrolling content. | [App.tsx](../desktop/src/App.tsx), [Sidebar.tsx](../desktop/src/components/Sidebar.tsx), [default.json](../desktop/src-tauri/capabilities/default.json), [index.css](../desktop/src/index.css) |
| Download feedback | Preparing, progress, cancellation, errors and completion stay visible beside the action. Request IDs reject stale events and prevent a delayed cancellation from cancelling a different tracked request. | [Models.tsx](../desktop/src/pages/Models.tsx), [appStore.ts](../desktop/src/store/appStore.ts), [App.tsx](../desktop/src/App.tsx), [models.rs](../desktop/crates/herd-core/src/commands/models.rs), [tauri.ts](../desktop/src/api/tauri.ts) |
| MLX access guidance | Server, Settings and the connection panel explain same-Mac access and separate download-token use from inbound server access. | [MlxChatConnection.tsx](../desktop/src/components/MlxChatConnection.tsx), [Server.tsx](../desktop/src/pages/Server.tsx), [Settings.tsx](../desktop/src/pages/Settings.tsx), [MlxOptionsFields.tsx](../desktop/src/components/MlxOptionsFields.tsx) |
| Chat-client connection | Dashboard and Server offer **Connect a chat client**, with the retained endpoint, confirmed launch-model ID, copy feedback and stopped/loading/unavailable states. | [MlxChatConnection.tsx](../desktop/src/components/MlxChatConnection.tsx), [chatConnection.ts](../desktop/src/lib/chatConnection.ts), [StatusHero.tsx](../desktop/src/components/StatusHero.tsx), [server.rs](../desktop/crates/herd-core/src/commands/server.rs) |
| Context metadata | Installed MLX and GGUF models expose best-effort context metadata; catalog entries also carry declared default context values. Invalid or unsupported metadata remains unknown. | [model_context.rs](../desktop/crates/herd-core/src/model_context.rs), [models.rs](../desktop/crates/herd-core/src/commands/models.rs), [mlx.rs](../desktop/crates/herd-core/src/engine/mlx.rs), [llamacpp.rs](../desktop/crates/herd-core/src/engine/llamacpp.rs) |
| Context and memory guidance | Models and Server distinguish model context, server context and a pre-load memory-fit estimate, with explanations and unavailable states. | [ContextCapacity.tsx](../desktop/src/components/ContextCapacity.tsx), [contextCapacity.ts](../desktop/src/lib/contextCapacity.ts), [model_memory.rs](../desktop/crates/herd-core/src/commands/model_memory.rs), [Models.tsx](../desktop/src/pages/Models.tsx), [Server.tsx](../desktop/src/pages/Server.tsx) |

### Design choices that the next maintainer must preserve

**Download completion is a bounded claim.** “Already downloaded” means the
selected repository files passed the downloader's file-size/manifest checks.
It is not a content-hash check or proof that an inference engine can load the
model. The original reported click's outcome remains unproven; the observed
feedback problem and its correction are documented separately.

**A model listing is not proof of the loaded model.** MLX can list unrelated
cached models first. The connection probe matches the retained launch path or
its resolved path against the response, returns the original launch identifier,
and discards results when the server generation, endpoint or model changes.
Unmatched or unowned servers do not receive a confirmed model ID. Herd does not
provide an integrated MLX browser chat; llama.cpp retains its separate **Open
chat** action.

**Context capacity has three meanings.** Model context comes from metadata
without applying optional context-extension multipliers. The server summary
explains that MLX context grows with the conversation; output-token limits do
not set its context window. Memory fit is advisory and never changes the server
configuration or acts as a launch limit.

The estimate assumes one conversation and full model offload. It subtracts
model file size and a reserve of the larger of 4 GiB or 10% of total memory,
then divides by estimated per-token KV-cache size, rounds down to 1,024-token
steps and caps the result at model context. MLX uses available unified memory;
the supported discrete-GPU path uses GPU memory separately from system RAM.
Unknown placement, unsupported layouts and running-server states suppress the
estimate. Multi-GPU capacities are not simply summed. Cache compression,
sliding windows, parallel requests and runtime allocations can change actual fit.

MLX cache sizing accounts for attention blocks in Nemotron hybrid configurations
and nested text configurations such as Llama 4. This is metadata support, not
evidence that every such model has been tested end to end. GGUF parsing is
bounded and avoids loading tensor data. The pure calculation and metadata
parsers are independently testable.

## Evidence and its limits

| Checkpoint | Evidence | What it does not establish |
| --- | --- | --- |
| November 6 platform baseline | The [parity record](platform-parity.md) records the frozen source manifest, Windows and WSL Linux checks. | Acceptance of these later Mac changes or native Fedora/Mac qualification. |
| November 7 automated checkpoint | The [UI/UX record](ui-ux-follow-ups.md) records frontend and Mac application builds, 178 passing Rust tests and four regression scripts. | Verification of the newer context-capacity files or an exact match to today's working tree. |
| November 7 installed Mac checkpoint | Persistent already-downloaded and failure/retry feedback; neutral access guidance; stopped/loading/ready connection states; correct retained model ID; successful copy feedback; HTTP 200 chat completion; stopped-state reset. Models were preserved and configuration hashes matched across installation. | Broad client certification, a full chat workload, new context-display behavior, notarization or completion of native service acceptance. |
| November 8 current working tree | On Darwin arm64, `npm run build` passed; all five scripts below passed; `cargo test --locked` passed with **187 tests, 0 failures, 0 ignored**. Main-binary and doc-test targets each contained 0 tests. Verification used Node.js 26.0.0 and rustc 1.94.1, approximately 11:59 EST. | A new package build, installed-app run, model-serving test or Windows/Linux regression of this working tree. |

The November 8 run emitted Rust unused/dead-code warnings and a Node DEP0205
warning about `module.register`; these did not fail the commands. The observed
Rust version describes the verification environment, not an approved change to
the declared project toolchain.

The window-drag change is supported by source inspection in this handoff; the
November 7 detailed UI/UX record does not contain a dedicated drag acceptance
record. Record a repeatable installed-app check before marking that item accepted.

Session recollections of Scout downloads, presets or third-party clients are
not substituted for source/build-linked evidence here. Zeus/Traveller client
tests belong to their own project and must not be included in Herd's test count.

## Reproducing automated checks

Use the existing lockfiles. On a fresh checkout, run `npm ci` in `desktop/`
before the commands below. The November 8 pass used the existing installed
dependencies; it did not repeat installation or change the toolchain.

From `desktop/`:

```sh
npm run build
node scripts/test-bind-guard.mjs
node scripts/test-settings-presets.mjs
node scripts/test-download-feedback.mjs
node scripts/test-chat-connection.mjs
node scripts/test-context-capacity.mjs
```

From `desktop/` (the Cargo workspace root since MS-1):

```sh
cargo test --workspace --locked
```

From the repository root, verify the documented source snapshot:

```sh
shasum -a 256 -c docs/mac-capstone-source-manifest.sha256
```

For the subsequent native package checkpoint, run `npm run tauri build` from
`desktop/` and identify the resulting source revision and package separately.
Do not replace current runtime settings, presets or models with test fixtures.
Follow the [settings/path contract](settings-and-paths.md) and
[desktop conventions](conventions.md).

## Remaining acceptance and maintainer handoff

1. Use the commit containing this handoff for the reviewed source change set,
   including the files linked above and all three new regression scripts:
   download feedback, chat connection and context capacity. Use that commit and
   the manifest above, plus a package identity, for subsequent native checks.
   For follow-up changes, review selected paths before
   staging; do not use a blanket `git add` that includes `.omc/` session records
   or unrelated working directories. Commit as
   `Chad Josewski <cjosewski@gmail.com>`; pushes remain the owner's step.
2. Build and run that same revision on Mac. Check titlebar dragging while pages
   scroll, minimum-window layout, real payload progress, cancellation and retry.
   Validate context metadata, unavailable states and memory guidance in Models
   and Server, including behavior while an engine is active. Estimates require
   native observation before any accuracy claim.
3. Complete the remaining [native parity checks](platform-parity.md): editable
   paths and credentials, capacity refusal, safe deletion, saved options,
   serving/stop/window-close behavior, forced parent exit during MLX inference,
   and launchd install/login/retry/stop/removal with unrelated-service refusal.
   Existing spot-checks close only their named cases.
4. Run Windows and Linux regressions for the shared UI, IPC, download and
   metadata changes. WSL results do not qualify Fedora GUI/Vulkan behavior.
   Keep MLX, Vulkan and CUDA capabilities distinct while preserving shared
   workflows and safety contracts.
5. Assemble the capstone evidence package using this summary, the source
   revision, sanitized test results and recordings of the accepted workflows.
   Keep raw workstation evidence outside this repository: no tokens,
   account/group details, GPU identifiers, private documents or model payloads.
   Record remaining checks as pending rather than converting planned tests
   into results.

The next milestone is a reproducible source/package checkpoint with the
remaining native evidence. This document is a technical handoff and reusable
capstone narrative; it does not assert that a particular course rubric or final
submission format has been supplied or satisfied.
