# Windows autostart and installation

Windows now has a preset launcher, a current-user Task Scheduler integration,
and an NSIS installer configuration. These describe implemented behavior.
The installed launcher has passed authenticated serving and forced-exit cleanup
with both qualification models. Unelevated silent install, uninstall and reinstall
preserved the existing configuration and engine files. Interactive task controls,
real sign-out/sign-in, loaded-window close, release-console observation and the
optional uninstall data-deletion case remain pending, as does macOS regression.
A successful build or task registration does not complete those checks.

## Install and enable autostart

The Windows bundle uses NSIS with `installMode: currentUser`. Install Ion for
the account that will serve models, then open the installed copy. Its task
records the absolute path of the executable that creates it, so installing a
task from a development build binds it to that development executable.

1. Configure accessible model and engine locations in **Settings → Paths**.
   Run Doctor and verify the intended saved setup starts from Home.
2. Save it with **Save Preset** on Home's top card. In **Your models**,
   click **Edit** on the preset, then **Set as sign-in default** in **Options**. A non-loopback
   host needs explicit confirmation for its current value and engine
   authentication before it can be used by autostart.
3. In **Settings → Auto-start on login**, choose **Install**. Ion registers
   `Ion Server (<username>)` for that user's sign-in, using the interactive
   user token and least privilege. It does not store an account password.
4. Read the result message. Ion requests an immediate task start when its
   managed server is stopped and the preset endpoint is free. If another
   server occupies the endpoint, installation succeeds without starting a
   second server; the sign-in trigger remains installed.
5. Use **Refresh task status** to inspect the scheduler state. Check the
   launcher log and actual API behavior separately before relying on serving.

The task binds a preset ID and executable path. On each launch, Ion reads
that preset's current saved configuration through the current path locator.
Selecting a different default does not retarget an installed task. Remove and
reinstall it to change the binding or executable location; do this around path
relocation as described in [Settings and paths](settings-and-paths.md).

## What the launcher does

The task invokes `ion-llm.exe --serve-preset <id>`. Windows dispatches this mode
before Tauri creates a webview or window. It reads existing configuration
without replacing unavailable custom stores with defaults. This launch mode
serves one saved preset; the planned general headless daemon and web admin UI
remain separate roadmap work.

The launcher waits up to 300 seconds for the engine and model files to become
available. Preset-store loading has its own bounded read. Network paths must
be accessible to the signed-in account; Ion does not establish NAS credentials
or mount a share. Missing files produce a logged failure. Task XML requests up
to three restarts at one-minute intervals, but actual automatic recovery at
sign-in remains unverified. A launcher stopped through **Stop task** normally
exits 0. If it exits with another code (5, or the code of a launch that had
already ended), whether the task's restart-on-failure setting applies has not
been verified. There is no execution time limit for a serving task, and
duplicate task starts use `IgnoreNew`.

Engine preparation uses the existing Windows API-key behavior and Job Object
containment. An occupied endpoint refuses launch. A non-loopback preset whose
current host lacks confirmation or effective authentication is refused. See
[Windows serving](windows-serving.md) and [process lifecycle](windows-process-lifecycle.md)
for the underlying contracts and evidence boundaries.

## Status, stop and removal

The **task running** badge reports Task Scheduler's state. The task can be
running while waiting for files or loading a model. **Task status unknown**
means the state could not be refreshed. Internally, `task_running` is separate
from `loaded`: Windows keeps `loaded` false because scheduler state cannot
prove that an HTTP listener belongs to this launcher or is ready. An endpoint
response alone is not proof of task ownership.

**Stop task** first asks the task's launcher to stop. Each launcher creates a
stop event in the signed-in session's namespace, named for the user's SID. Its
access list grants only that user the right to signal it. Ion signals it and
waits about 12 seconds; a status check that starts just before the 12 seconds
are up may take up to 3 seconds more. A launcher stopped this way ends its
engine, lets launch policy extensions finish their end-of-launch work,
records `Launcher stop requested.` in Ion's log and exits with the code
below, which the `Launcher exited.` record carries. The code is 0, unless the engine's cleanup cannot be confirmed within
five seconds (code 5) or the launch had already ended when the stop arrived
(the code it would have exited with anyway, such as 1 after an engine
failure). Every other `--serve-preset` launcher that the same user runs in
that session shares the event and stops too. Ion ends the task through Task
Scheduler (`schtasks /end`) and waits about five seconds for it to stop, with
the same allowance of up to 3 seconds for a last status check, when:

- no stop event exists (a launcher still starting, one in another session, or
  one from an older build);
- the signal fails;
- the launcher is still running when the 12 seconds are up.

If the task is still running when that wait is up, Ion reports an error
and keeps the task binding. A launcher that cannot set up its stop event records
`Graceful launcher stop is unavailable.` in Ion's log at start; Stop task then
ends it through Task Scheduler. An ended launcher writes no `Launcher exited.`
record, and its extensions get no end-of-launch call. The task stays
registered for the next sign-in. Starting another model or setup on Home
while the task's server runs ends the task by Stop task first, once that
launch's check admits it. The task then stays stopped until the next sign-in.
Stop task is available even when endpoint readiness is unknown, so a launcher
waiting for files can be stopped.
**Remove** stops an active task the same way, unregisters it, and removes
Ion's task binding and saved XML. These operations verify the recorded
executable, arguments and current-user identity before changing an existing
task. A mismatch produces an error for inspection in Task Scheduler; Ion does
not take over an unrelated task with the same name.

However the launcher stops, its engine belongs to Ion's Windows Job Object.
Release acceptance must still establish the engine, listener and GPU-memory
outcomes for the packaged build. The desktop window is a separate process and
is not the lifetime owner of a task-launched engine.

## Logs and data locations

The bundle identifier is `io.github.cjosewski.ion-llm`. Runtime paths use
`com.ion-llm.app`, deliberately distinct from the bundle identifier: the
uninstaller's "delete application data" box removes only the
bundle-identifier folders, so settings, presets and the autostart record stay.
Ion does not read the `com.herd.app` folder of builds released as Herd.

| Data | Location or behavior |
| --- | --- |
| Settings/preset locator | `%APPDATA%\com.ion-llm.app\paths.json` |
| Default settings and presets | `%APPDATA%\com.ion-llm.app\settings.json` and `presets.json`, or the selected relocated files |
| Settings and preset lock files | `%APPDATA%\com.ion-llm.app\settings.lock` and `presets.lock`, also when the stores are relocated; Ion never deletes them |
| Task ownership record | `%LOCALAPPDATA%\com.ion-llm.app\autostart.json` |
| Saved task definition | `%LOCALAPPDATA%\com.ion-llm.app\autostart-task.xml` |
| Engine output | `%LOCALAPPDATA%\com.ion-llm.app\logs\autostart.log` |
| Previous engine output | `autostart.1.log` in the same logs folder |
| Ion's log, including the launcher's own messages | `ion-llm.YYYY-MM-DD.jsonl` in the same logs folder, one file per UTC day |
| Engine API key | `%LOCALAPPDATA%\com.ion-llm.app\engine.key` by default |
| Models and explicit engine binary | Existing configured locations; they are not bundled or relocated by the installer |

`autostart.log` holds only the engine's own output. At the next launcher
start, a current log larger than 10 MiB replaces the single previous log.
This is rotation at startup, not a size limit on a running engine's output.
Engine output can contain local paths or model output; inspect it locally and
redact private details before sharing.

Ion's log holds one JSON record per line, and Ion keeps the newest 14 daily
files. Settings shows its folder. The launcher's messages go there: start,
waits, refusals, retries, stops and the engine's numeric exit code or signal.
A `Launch refused.` record names the check that refused the launch (`stage`),
whether it names one launch policy extension as its source and the sources of the values
involved, never the policy's own text or which extension. A refusal by the
preset binding check or an occupied endpoint has its own message instead. The launch
arguments record keeps a few reviewed option names, such as `--port` and
`--ctx-size`, and each word's source, and writes every other word as
`[redacted]`. Ion's log never holds an API key, a token, a prompt,
a file path or engine output. The Hugging Face token remains separate from
the engine API key and follows the [token settings guide](settings-and-paths.md#hugging-face-tokens).

## Upgrade and uninstall

The NSIS installer carries three hooks (`desktop/src-tauri/windows/hooks.nsh`,
SDD-02 FR-15). They act only when `autostart.json` and `autostart-task.xml`
exist in `%LOCALAPPDATA%\com.ion-llm.app` and the saved definition runs the
`ion-llm.exe` of the folder being installed or uninstalled; a task bound to
another copy of Ion, such as a development build, is left alone.

- **Uninstall** first ends `Ion Server (<username>)` (`schtasks /end`),
  which ends its launcher and, through the Job Object, its engine. The
  uninstaller then checks that Ion is not running; once that check passes
  and Ion's files are removed, it deletes the task (`schtasks /delete /f`).
  If you cancel at that check, or Ion cannot be closed, Ion stays
  installed with its task, and the task's server starts again at the next
  sign-in. Uninstall keeps `autostart.json` and `autostart-task.xml`, like
  settings, presets, models, engine files, keys and logs.
- **Install** re-creates the task from the saved definition
  (`schtasks /create /xml autostart-task.xml /f`) when those files exist.
  Installing over an existing version runs the previous version's
  uninstaller first, unless you choose not to uninstall it, so this is what
  keeps autostart across an upgrade or a reinstall. If the task cannot be
  created, the installer's details say so and installation continues; install
  autostart again in Settings.

To end autostart for good, choose **Settings → Auto-start on login → Remove**
before uninstalling; that also deletes the two files, so a later install does
not restore the task. Builds before v0.1.0 were released as Herd and had no
hooks: uninstalling one of those leaves its `Herd Server (<username>)` task in
place. If that has already happened, inspect that task in Windows Task
Scheduler and remove it only after checking that it belongs to the removed
Herd installation.

The saved definition holds the absolute path of the `ion-llm.exe` that created
it. After installing into another folder, the installer does not restore it;
remove and install autostart again in Settings so the task runs the new
executable. Installer packaging does not migrate the existing runtime paths or
include model files; reopen the installed app to check the selected paths.
The upgrade, uninstall and real sign-in walkthroughs still require native
acceptance evidence ([P5-04 checklists](gates/P5-04/)); this guide does not
claim those checks have passed.
