# Windows process lifecycle

This document began with the first implementation milestone of the Windows
port, process containment. Engine pinning, authentication and GPU diagnostics
are implemented; see [Windows serving](windows-serving.md). The installer and
the sign-in task ship in each Windows release (see the
[README status table](../README.md#status)). Full and Extended Windows work
keeps its own requirements in the [technical design index](sdd/README.md).
Native checks still open are in [outstanding native checks](platform-parity.md#outstanding-native-checks).

## Engine ownership

A switch on Home checks the proposed launch while the current engine is running.
The check receives the current generation, PID and available Windows creation time
from the owned child handle. A replacement Stop accepts only that generation.
Once the exit watcher has seen the child end, Start checks the new launch again. If this
check refuses, Home's server panel offers to start the previous configuration on request.

The exit watcher empties the server slot only after it has seen the engine's
process end: an exit status, or proof that the process ion started is gone when
its status cannot be read. A failed wait or kill is no such proof. The server
then stays in its slot as Stopping, with an error that names the PID, and ion
keeps checking, at most five seconds apart. Until the end is seen, ion starts
no other server, protects the model files from deletion and reports no exit.
Each Stop sends another kill. The proof never rests on the PID alone: Windows uses the child's
own handle, Linux a pidfd (the start time where a kernel has none), and macOS
the PID with its start time.

Quit makes one more Stop within its 12-second limit. If that Stop cannot be
confirmed either, ion logs it and exits; closing ion's Job Object then ends the
engine. Linux ends the engine through its parent-death signal, and macOS
through the watcher in the MLX bootstrap.

An attached launch extension can request a readiness notification on Windows.
For desktop and sign-in launches, ion sends an unauthenticated `GET /health`
on a loopback connection whose server-side TCP owner matches the live
llama.cpp child. ion checks the PID and creation time against the original
child handle. A successful response lets ion notify that launch's extension.
It can retry an unacknowledged notification after another successful response,
for up to 30 minutes after attachment. A missing or unverifiable endpoint
leaves the extension unnotified.

`desktop/crates/ion-llm-core/src/process.rs` creates one unnamed, non-inheritable Windows
Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. The process keeps its handle
for its lifetime. Only inference engines join it; ion itself, diagnostic tools
and installers do not. Windows closes the handle even if ion is force-killed.
Descendants created after assignment inherit job membership.

The server command routes Windows launches through `spawn_engine` before
publishing a running server. Initialization failures can be retried. Assignment
failures refuse Start and attempt to kill and reap the child within five seconds.
An unconfirmed child stays owned in a separate quarantine, including if cleanup
is cancelled. Another Start is refused until its exit is confirmed; the error
identifies the process to stop. The server slot is not held indefinitely by a
cleanup wait.

The current implementation assigns immediately after spawning. It does not claim
to eliminate the interval between spawn and assignment. A future engine that
creates descendants during that interval needs suspended creation or assignment
at process creation before it can use this contract.

`hide_console` applies `CREATE_NO_WINDOW` to the engine and the current Windows
probe paths. `system32` resolves inbox tools beneath an absolute Windows system
root and rejects rooted or traversing tool paths. RADV's `AMD_VULKAN_ICD` override
is set only on Linux. Linux's existing parent-death handling and macOS's existing
process path are unchanged.

The draft-vocabulary diagnostic uses a separate child and a separate, parent-owned
kill-on-close Job with a 256 MiB committed-memory limit. Native model inspection
waits for a start message after Job assignment; trusted application startup
precedes that assignment. The parent allows three seconds for the diagnostic,
followed by at most two seconds for cleanup, and accepts only the fixed protocol
with bounded output. Diagnostic modes dispatch before the launcher or desktop.

This diagnostic is qualified only for the exact Windows x64 b12110 server and
library bytes recorded with its native bridge. Other targets report unavailable.
A vocabulary match does not establish model readiness, memory fit or admission.
File locks cover comparison only; they do not protect a later engine launch.
The diagnostic currently has no connection to launch admission or draft controls.

## Readiness unknown and Retry

A started server stays Starting until its readiness checks get an answer:
`GET /health` for llama.cpp, a one-token completion for MLX. The checks stop
after 30 minutes, or at once when ion cannot build their HTTP client. The server
then stays Starting, and ion keeps its process, its port and its model files.
Its state carries `readiness` with the cause (`deadline` or
`client_unavailable`), and `server://readiness` sends that state. Home's server
card and the status bar show Readiness unknown instead of Loading model, and the
card offers Retry and Stop. The chat panel says to choose Retry or Stop on Home.
The server is not ready: Open chat and Copy API key stay hidden.

Retry calls `recheck_server_readiness` for that server. It checks the same
process again for another 30 minutes. It starts no engine, takes no new
generation and runs no free-port check. It is refused unless that server's
readiness is unknown, so a second Retry while checks run is refused. Each Retry
counts an attempt, and a late end of an earlier attempt changes nothing.

By the time of a Retry, another process could hold the port. On Windows, a
Retry's answer counts only when ion confirms it comes from the process ion
started. That process must be alive with its original creation time, be the
server side of a loopback connection to the port, and answer `GET /health` on
that connection within two seconds. When ion cannot confirm this, readiness
stays unknown with the cause `not_confirmed`. The cause says only that ion could
not confirm the answer: another process may hold the port, or the check itself
may have failed or timed out. A server bound to a wildcard address (`0.0.0.0` or
`::`) is checked on loopback. A server bound to any other address that is not
loopback cannot be checked this way, so on Windows its Retry always ends as
`not_confirmed`; Stop it and start it on loopback or a wildcard address. On
Linux and macOS ion runs no such check for a Retry: it trusts the answer on the
port, as the first checks of a start do.

Retry does not restart the extension readiness notification described above.
That notification keeps its own 30 minutes from attachment. After a successful
Retry, an attached extension that has not yet been notified may never be.

## Verification

Run from `desktop/`:

```powershell
cargo test --locked --workspace
cargo test --locked -p ion-llm-core --lib process:: -- --nocapture
```

The Windows tests use short-lived fixtures, real process handles and bounded
waits. They check job membership, child/descendant termination, console hiding,
assignment-failure cleanup, retryable initialization and System32 path handling.
The supervisor hard-kill test includes an unmanaged negative control. These are
process-layer tests; they do not substitute for an actual model-serving/VRAM run.

The baseline frontend production build uses `npm run build` in `desktop/`.

## Scheduler spike

`tools/windows/task-scheduler-spike.ps1` is an explicit, isolated probe, not the
production autostart installer. It requires an unelevated, medium-integrity user
session and an evidence directory outside the repository. It registers
uniquely named test tasks and removes only its own tasks and processes.

```powershell
& "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" `
  -NoProfile -File .\tools\windows\task-scheduler-spike.ps1 `
  -Execute -EvidenceDirectory <private-evidence-directory>
```

The initial workstation probe on 2026-11-06 accepted UTF-16LE XML with a BOM and
the current user's SID in both the principal and logon trigger. Registration,
manual run, query, end and deletion succeeded without elevation. After deletion,
queries returned exit code 1. Raw account and process records remain private.

Two limitations were observed:

- `schtasks /end` ended the task's parent but left its child and grandchild alive.
  The probe then cleaned up those exact owned processes. Production autostart
  must retain the Job Object protection.
- A helper exited with code 23, but no restart was observed within 95 seconds
  with `RestartOnFailure` set to three attempts at a one-minute interval. This
  does not establish behavior outside that observation window or at sign-in.
  Automatic recovery remains unverified before autostart acceptance.

The real-model hard-kill check passed on November 6, 2026. A saved baseline
build left its CUDA engine and model allocation alive after ion was killed;
the patched build ended its engine in 173 ms, closed its listener and returned
the model GPU to its pre-load memory baseline. Both runs served the same
Llama 3.1 8B Q4_K_M model before the kill. A native owner-PID socket collector
was independently checked with IPv4 and IPv6 fixtures; earlier failed or
interrupted collection attempts are excluded. Detailed evidence remains private.

This verifies the windowed application's forced-exit behavior. As of
November 6, 2026, a windowless release walkthrough, launcher containment and
the sign-out/sign-in cycle remained separate acceptance checks; launcher
containment has since passed at the Core wrap-up
([Windows serving](windows-serving.md#verification-checkpoints--november-2026)),
and the checks still open are in [outstanding native checks](platform-parity.md#outstanding-native-checks).
