# Windows autostart and installation

Windows now has a preset launcher, a current-user Task Scheduler integration,
and an NSIS installer configuration. These describe implemented behavior.
As of the Windows Core checkpoint (November 2026), the installed launcher had
passed authenticated serving and forced-exit cleanup with both qualification
models, and unelevated silent install, uninstall and reinstall preserved the
existing configuration and engine files. The release smoke tests
([P5-04 checklists](gates/P5-04/README.md)) now cover install, upgrade,
sign-in, quit and uninstall; the [README status table](../README.md#status)
says which release each smoke test last passed on. What remains unverified,
among it the task controls, release-console observation and the uninstall
data-deletion case, is listed in
[outstanding native checks](platform-parity.md#outstanding-native-checks).
A successful build or task registration does not complete those checks.

## Install and enable autostart

The Windows bundle uses NSIS with `installMode: currentUser`, and its setup file
and uninstaller carry the ion icon (`icons/icon.ico`). Install ion for
the account that will serve models, then open the installed copy. Its task
records the absolute path of the executable that creates it, so installing a
task from a development build binds it to that development executable.

1. Configure accessible model and engine locations in **Settings → Paths**.
   Run Doctor and verify the intended saved setup starts from Home.
2. Save it with **Save as preset…** on Home's server panel. In **Your models**,
   right-click the preset (or open its **⋯** menu) and choose **Set as
   auto-start default**. A non-loopback
   host needs explicit confirmation for its current value and engine
   authentication before it can be used by autostart. So do options that act
   on this computer; see [Setups that need an answer
   first](#setups-that-need-an-answer-first).
3. In **Settings → Auto-start on login**, choose **Install**. ion registers
   `ion Server (<username>)` for that user's sign-in, using the interactive
   user token and least privilege. It does not store an account password.
   Task Scheduler names are not case-sensitive, so a task an older install
   registered as `Ion Server (<username>)` is the same task: ion and the
   installer find, stop, remove and restore it. Task Scheduler keeps
   showing the old capital until the task is deleted and created again, as
   an upgrade through the installer, or Remove then Install, does.
4. Read the result message. Install registers the task only and does not
   start the server: `Installed. It starts at your next sign-in.` The server
   first starts at the next sign-in. To serve now, start the preset from Home.
5. Use **Refresh task status** to inspect the scheduler state. Check the
   launcher log and actual API behavior separately before relying on serving.

The task binds a preset ID and executable path. On each launch, ion reads
that preset's current saved configuration through the current path locator.
Choosing a new auto-start default re-binds an installed task to it and shows
`Auto-Start Default Saved`. If the re-bind cannot happen, for example because
the auto-start server is running, the default is still saved and a note says
that auto-start is not bound to it: it keeps launching the previous default.
Settings then warns that the task is bound to another preset: choose **Stop task** if it runs, then
**Re-bind to default** in that warning. A re-bind never registers a task that
is not there: when the binding file outlived its task (the task was deleted in
Task Scheduler, or ion was uninstalled), choosing a default changes only the
default, and **Install** registers the task again.

Deleting the preset the task starts asks a second question first: re-bind the
task to another preset, or remove it. **Clear all presets** offers only the
removal. The task changes before anything is deleted; when the change fails or
is refused, the presets stay and the reason is shown. A re-bind passes the same
network, option and launch policy checks as an install, and is refused while
the server runs; a removal stops the server.

For every preset delete, ion compares three things: its record
(`autostart.json`), the saved definition (`autostart-task.xml`) and the
arguments of the task registered under ion's name. The registry says whether
there is such a task, in well under a millisecond; only when there is one does
`schtasks /query` read its arguments, in about 50 ms:

- The record and the definition name other presets and the task agrees, or none
  of the three exists: ion deletes without a question.
- One of them names the preset, or they do not agree: ion reads the task's full
  state. If the task starts the preset, ion asks as above. If it starts another
  preset, ion deletes without a question.
- No task is registered, but the record or the definition still names the
  preset: ion clears both files first, without asking, because the next
  installer run could restore a task from them. The record goes last. If they
  cannot be cleared, the preset stays.
- The task under ion's name is not the one ion installed. The task itself is
  never changed. When its definition cannot be read, ion cannot tell. Otherwise
  it depends on ion's record and the saved definition:
  - Neither names the preset: ion cannot tell if the task's definition names
    it, and deletes without a question if it does not.
  - One of them names it: the task may be ion's own, changed to run a script
    that starts the preset. Only a definition whose one action passes
    `--serve-preset` and another preset's id shows that it does not. ion then
    clears its record and deletes without a question. With any other program or
    arguments, ion cannot tell, and the record stays.
- The files cannot be read, or the record names the preset and is for a task
  under another account name (Windows accounts can be renamed): ion cannot
  tell either. It then clears nothing, says so, and deletes only on **Delete
  anyway**.

On Linux and macOS the unit or LaunchAgent file takes the place of the last two.
A LaunchAgent whose file is gone but which is still loaded is not looked for
when ion has no record of it: it does not start at the next sign-in.

A task that is already bound to a missing preset exits with code 2 at each
sign-in; Settings says so and offers **Re-bind to default** and **Remove**. When
the task itself is missing or not ion's, Settings says only that, as the more
basic problem.

To change the executable location, remove and reinstall the task; do this
around path relocation as described in [Settings and paths](settings-and-paths.md).

### Restart after a crash

The task no longer restarts the server itself. The launcher restarts a
crashed server when **Settings → Auto-start on login → Restart the server
after a crash** is on. The setting is off for a new install. It allows at most
3 restarts, 60 seconds apart; the count resets after the server has run for
600 seconds. The launcher never restarts after exit code 0, 2, 4, 5, 6 or 7
(a normal stop, a missing preset or invalid arguments, a preset without the
confirmation or key it needs, unconfirmed engine cleanup, a refusal before start or a
stop by policy).

A task installed by v0.1.0 still carries the scheduler's own restart setting
(`RestartOnFailure`), and the launcher does not add its own restarts on top of
it. ion shows recovery as on for such a task and the task keeps working, but
whether Task Scheduler actually restarts the launcher after a non-zero exit
remains unverified (see [process lifecycle](windows-process-lifecycle.md)).
To move to the launcher's own recovery, turn the checkbox off and on once.
Changing the checkbox rewrites the task, which is refused while the auto-start
server is running, its normal state after sign-in. Choose **Stop task**, then
change the checkbox.

When recovery has used up its restarts, the launcher logs that recovery
stopped, and the server stays stopped until the next sign-in.

## What the launcher does

The task invokes `ion-llm.exe --serve-preset <id>`. Windows dispatches this mode
before Tauri creates a webview or window. It reads existing configuration
without replacing unavailable custom stores with defaults. This launch mode
serves one saved preset; the planned general headless daemon and web admin UI
remain separate roadmap work.

The launcher waits up to 300 seconds for the engine and model files, and the
[picture file](configuration.md#picture-file) the preset names, to become
available. Preset-store loading has its own bounded read. The recovery setting
is read first, for at most 10 seconds, without waiting on the launcher's own
storage lock, so a read that never returns cannot hold up its later reads;
Settings files are replaced whole, so a read sees the old or the new file. A
read that does not answer in time is logged and the run serves once, without
restarts. **Stop task** during that read ends the launcher at once. A preset
binding check that cannot finish within its 10 seconds, or cannot read
Settings, exits 1, a failure the launcher may restart, rather than 4, the
refusal of a preset without its confirmation. Network paths must
be accessible to the signed-in account; ion does not establish NAS credentials
or mount a share. Missing files produce a logged failure. The task XML does not
restart the launcher; crash recovery is the launcher's own, described under
[Restart after a crash](#restart-after-a-crash). A launcher stopped through
**Stop task** normally exits 0. There is no execution time limit for a
serving task, and duplicate task starts use `IgnoreNew`.

Engine preparation uses the existing Windows API-key behavior and Job Object
containment. An occupied endpoint refuses launch. A non-loopback preset whose
current host lacks confirmation or effective authentication is refused. See
[Windows serving](windows-serving.md) and [process lifecycle](windows-process-lifecycle.md)
for the underlying contracts and evidence boundaries.

### Setups that need an answer first

Some engine options let a model or a client run programs, change files, reach
other servers or open this computer to others: `--tools`, `--agent`,
`--mcp-servers-config`, `--connect` and others, listed under [Options that act on
this computer](configuration.md#options-that-act-on-this-computer). Nobody can
answer a question at sign-in, so the launcher does not start a preset that turns
one on without your saved answer. It exits with code 4 and ion's log says that
nobody has confirmed the options, without their names or values.

**After the update to v0.4.0, this holds for the presets you already have.**
v0.3.1 and earlier did not ask. If your auto-start preset uses such an option, it does not start
at the next sign-in until you confirm once:

1. **Settings → Auto-start on login** names the preset and the options, also
   before the first sign-in that would fail.
2. On Home, choose the preset and press **Start server**. The installer ended the
   auto-start server, so nothing else is running then.
3. Read the question and choose **Confirm start**. The answer stays with the
   preset; you can stop the server again. When you have changes to save anyway,
   **Confirm save** gives the same answer without a start.

A later change of the preset, of Settings, of a `LLAMA_ARG_*` variable, of
`config.ini` or of the file that `--mcp-servers-config` names needs a new answer
when it allows more than you confirmed; any change of the host or of the MCP
servers' file or JSON does too. **Install**, **Re-bind to default** and
**Set as auto-start default** need the answer too; the last one asks for it.

When the launcher cannot read the file that `--mcp-servers-config` names, or a
llama.cpp `config.ini`, it exits with code 1, because the file can be on a drive
that is not there yet; with **Restart the server after a crash** on, it tries
again.

What a launch policy extension adds is seen only at the launch. Settings cannot
name it beforehand: such a preset is refused at sign-in until you confirm a
start of it on Home.

## Status, stop and removal

The **task running** badge reports Task Scheduler's state. The task can be
running while waiting for files or loading a model. **Task status unknown**
means the state could not be refreshed. When the task is not running and its
last run ended with one of the launcher's failure codes (1 to 7, Task
Scheduler's last run result), the badge reads **failed (exit N)**, for
example after recovery used up its restarts or a launch was refused. A normal
stop, a task that never ran and one ended by **Stop task** read **not
running**. That ion's own task reports the launcher's exit code as its last
run result is implemented but unverified until native acceptance. Internally, `task_running` is separate
from `loaded`: Windows keeps `loaded` false because scheduler state cannot
prove that an HTTP listener belongs to this launcher or is ready. An endpoint
response alone is not proof of task ownership.

**Stop task** first asks the task's launcher to stop. Each launcher creates a
stop event in the signed-in session's namespace, named for the user's SID. Its
access list grants only that user the right to signal it. ion signals it and
waits about 12 seconds; a status check that starts just before the 12 seconds
are up may take up to 3 seconds more. A launcher stopped this way ends its
engine, lets launch policy extensions finish their end-of-launch work,
records `Launcher stop requested.` in ion's log and exits with the code
below, which the `Launcher exited.` record carries. The code is 0, unless the engine's cleanup cannot be confirmed within
five seconds (code 5) or the launch had already ended when the stop arrived
(the code it would have exited with anyway, such as 1 after an engine
failure). Every other `--serve-preset` launcher that the same user runs in
that session shares the event and stops too. ion ends the task through Task
Scheduler (`schtasks /end`) and waits about five seconds for it to stop, with
the same allowance of up to 3 seconds for a last status check, when:

- no stop event exists (a launcher still starting, one in another session, or
  one from an older build);
- the signal fails;
- the launcher is still running when the 12 seconds are up.

If the task is still running when that wait is up, ion reports an error
and keeps the task binding. A launcher that cannot set up its stop event records
`Graceful launcher stop is unavailable.` in ion's log at start; Stop task then
ends it through Task Scheduler. An ended launcher writes no `Launcher exited.`
record, and its extensions get no end-of-launch call. The task stays
registered for the next sign-in. Starting another model or setup on Home
while the task's server runs ends the task by Stop task first, once that
launch's check admits it. The task then stays stopped until the next sign-in.
Stop task is available even when endpoint readiness is unknown, so a launcher
waiting for files can be stopped.
**Remove** stops an active task the same way, unregisters it, and removes
ion's task binding and saved XML. These operations verify the recorded
executable, arguments and current-user identity before changing an existing
task. A mismatch produces an error for inspection in Task Scheduler; ion does
not take over an unrelated task with the same name.

Settings also says when the task and ion's record do not fit:

- **The task is not the one ion installed.** A task under ion's name exists,
  but its program, arguments, user or number of actions differ from ion's
  record, or ion has no record of one. ion neither changes nor deletes it.
  Delete it in Task Scheduler (**Export…** there first keeps a copy), choose
  **Refresh status**, then **Install**.
- **The task is gone.** ion's record says auto-start is installed, but no task
  is registered, for example because it was deleted in Task Scheduler.
  **Install** registers it again for the auto-start default; **Keep off**
  deletes ion's record, so a later install of ion does not bring it back.

However the launcher stops, its engine belongs to ion's Windows Job Object.
As of November 2026, release acceptance still had to establish
the engine, listener and GPU-memory outcomes for the packaged build; the
outcome still open is in
[outstanding native checks](platform-parity.md#outstanding-native-checks).
The desktop window is a separate process and
is not the lifetime owner of a task-launched engine.

## Logs and data locations

The bundle identifier is `io.github.cjosewski.ion-llm`. Runtime paths use
`com.ion-llm.app`, deliberately distinct from the bundle identifier: the
uninstaller's "delete application data" box removes only the
bundle-identifier folders, so settings, presets and the autostart record stay.
ion does not read the `com.herd.app` folder of builds released as Herd.

| Data | Location or behavior |
| --- | --- |
| Settings/preset locator | `%APPDATA%\com.ion-llm.app\paths.json` |
| Default settings and presets | `%APPDATA%\com.ion-llm.app\settings.json` and `presets.json`, or the selected relocated files |
| Settings, preset and model lock files | `%APPDATA%\com.ion-llm.app\settings.lock`, `presets.lock` and `models.lock`, also when the stores are relocated; ion never deletes them |
| Task ownership record | `%LOCALAPPDATA%\com.ion-llm.app\autostart.json` |
| Saved task definition | `%LOCALAPPDATA%\com.ion-llm.app\autostart-task.xml` |
| Engine output | `%LOCALAPPDATA%\com.ion-llm.app\logs\autostart.log` |
| Previous engine output | `autostart.1.log` in the same logs folder |
| ion's log, including the launcher's own messages | `ion-llm.YYYY-MM-DD.jsonl` in the same logs folder, one file per UTC day |
| Engine API key | `%LOCALAPPDATA%\com.ion-llm.app\engine.key` by default |
| Models and explicit engine binary | Existing configured locations; they are not bundled or relocated by the installer |

`autostart.log` holds only the engine's own output. At the next launcher
start, a current log larger than 10 MiB replaces the single previous log.
This is rotation at startup, not a size limit on a running engine's output.
Engine output can contain local paths or model output; inspect it locally and
redact private details before sharing.

ion's log holds one JSON record per line, and ion keeps the newest 14 daily
files. Settings shows its folder. The launcher's messages go there: start,
waits, refusals, retries, stops and the engine's numeric exit code or signal.
The start line, of the launcher and of the window, names ion's version.
A `Launch refused.` record names the check that refused the launch (`stage`),
whether it names one launch policy extension as its source and the sources of the values
involved, never the policy's own text or which extension. A refusal by the
preset binding check, of the preset's picture file or for an occupied endpoint
has its own message instead; one for unconfirmed options has its own message and
a `Launch refused.` record with the stage `options`. The launch
arguments record keeps a few reviewed option names, such as `--port` and
`--ctx-size`, and each word's source, and writes every other word as
`[redacted]`. ion's log never holds an API key, a token, a prompt,
a file path or engine output. The Hugging Face token remains separate from
the engine API key and follows the [token settings guide](settings-and-paths.md#hugging-face-tokens).

## Upgrade and uninstall

The NSIS installer carries three hooks (`desktop/src-tauri/windows/hooks.nsh`,
SDD-02 FR-15). When `autostart.json` exists in `%LOCALAPPDATA%\com.ion-llm.app`,
each hook runs `ion-llm.exe` in a hidden mode,
`--installer-task <end|remove|restore> <path of ion-llm.exe>`. It reads the task
that is registered now and makes its one change only when both hold:

- ion's record names the `ion-llm.exe` of the folder being installed or
  uninstalled. The task of another copy of ion, such as a development build,
  is left alone.
- The registered task is the one in ion's record, by the same check that
  Settings uses: program, arguments, user, name and a single action.

A task that is not ion's, or that cannot be read within the time limit, stays
exactly as it is. The install or uninstall goes on, opens its details and says
there what to do. The mode takes no task name or file, opens no window and
writes no log.

- **Uninstall** first ends `ion Server (<username>)` (`schtasks /end`),
  which ends its launcher and, through the Job Object, its engine. The
  uninstaller then checks that ion is not running; once that check passes
  and ion's files are removed, it deletes the task (`schtasks /delete /f`),
  using a temporary copy of `ion-llm.exe` it made before removing it.
  If you cancel at that check, or ion cannot be closed, ion stays
  installed with its task, and the task's server starts again at the next
  sign-in. Uninstall keeps `autostart.json` and `autostart-task.xml`, like
  settings, presets, models, engine files, keys and logs.
- **Install** registers the task from the saved definition
  (`schtasks /create /xml autostart-task.xml`) when none is registered, or
  replaces ion's own when it is not running. It uses the saved definition only
  as ion wrote it for its record: an edited file is not registered. It never
  starts the task.
  Installing over an existing version runs the previous version's
  uninstaller first, unless you choose not to uninstall it, so this is what
  keeps autostart across an upgrade or a reinstall. If the task cannot be
  created, the installer's details say so and installation continues; install
  autostart again in Settings.

The uninstallers of v0.1.0 and v0.2.0 do not look at the registered task: when
you upgrade from one of them and let it uninstall first, it ends and deletes
the task under ion's name even if somebody changed it. If you changed that task,
save it with **Export…** in Task Scheduler before the upgrade, so that you can
make your changes again afterwards.

After every install, with or without a task, the installer also tells Windows
that icons may have changed. Without that, the taskbar button keeps the icon of
the version before until the next sign-in.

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
The upgrade, uninstall and real sign-in walkthroughs are rows of the
[P5-04 workstation checklist](gates/P5-04/windows-workstation.md), run for each
release; the [README status table](../README.md#status) says which release
each smoke test last passed on. This guide does not record their results.
