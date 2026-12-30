//! Per-user Windows Task Scheduler contract. XML and argument construction are
//! pure. ion reads the current user's name and SID itself; every operation on
//! a task uses hidden, bounded System32 tools only.
use crate::{IonError, IonResult};

fn internal_problem(message: &str) -> IonError {
    IonError::internal(format!(
        "Windows auto-start: {message}. Check Task Scheduler and try again."
    ))
}

pub(crate) fn task_name(username: &str) -> IonResult<String> {
    if username.trim().is_empty()
        || username.len() > 128
        || username
            .chars()
            .any(|c| c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?'))
    {
        return Err(IonError::internal(
            "Windows auto-start: invalid current-user name. Check Task Scheduler and try again."
                .into(),
        ));
    }
    Ok(format!("ion Server ({username})"))
}

/// Whether two task names name the same task. Task Scheduler ignores case,
/// so "Ion Server (<user>)", the name v0.1.0 registered and recorded, is the
/// task now named "ion Server (<user>)".
#[cfg_attr(not(windows), allow(dead_code))]
fn same_task_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn xml_escape(text: &str) -> IonResult<String> {
    if text.chars().any(|c| c.is_control()) {
        return Err(IonError::validation("Windows auto-start: task fields cannot contain control characters. Check Task Scheduler and try again.".into()));
    }
    Ok(text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;"))
}

/// Windows CommandLineToArgvW quoting; only the preset ID is an argument.
fn quote_argument(value: &str) -> String {
    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for ch in value.chars() {
        if ch == '\\' {
            backslashes += 1;
            continue;
        }
        quoted.extend(std::iter::repeat_n(
            '\\',
            if ch == '"' {
                backslashes * 2 + 1
            } else {
                backslashes
            },
        ));
        quoted.push(ch);
        backslashes = 0;
    }
    quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
    quoted.push('"');
    quoted
}

pub(crate) fn launcher_arguments(preset_id: &str) -> IonResult<String> {
    if !crate::launcher::valid_preset_id(preset_id) {
        return Err(IonError::validation(
            "Windows auto-start: invalid preset identifier. Check Task Scheduler and try again."
                .into(),
        ));
    }
    Ok(format!("--serve-preset {}", quote_argument(preset_id)))
}

pub(crate) fn xml_unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The arguments a task definition passes its one program; None without any,
/// and for a definition with more than one action, which is never ion's.
#[cfg_attr(not(windows), allow(dead_code))]
fn arguments_in_xml(xml: &str) -> Option<String> {
    // Not "<Exec" alone, which <ExecutionTimeLimit> starts with too.
    let programs = xml.matches("<Exec>").count() + xml.matches("<Exec ").count();
    let others = ["<ComHandler", "<SendEmail", "<ShowMessage"];
    if programs != 1 || others.iter().any(|action| xml.contains(action)) {
        return None;
    }
    let (_, rest) = xml.split_once("<Arguments>")?;
    let (arguments, _) = rest.split_once("</Arguments>")?;
    Some(xml_unescape(arguments.trim()))
}

/// The preset a task definition starts, when its one program gets nothing but
/// `--serve-preset` and an id. Characters ion's ids do not have give None: they
/// can be a variable Task Scheduler fills in, or a further argument.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn preset_in_xml(xml: &str) -> Option<String> {
    let arguments = arguments_in_xml(xml)?;
    let id = arguments.strip_prefix("--serve-preset ")?.trim();
    let quoted = id.strip_prefix('"').and_then(|id| id.strip_suffix('"'));
    let id = quoted.unwrap_or(id);
    let plain = |ch: char| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_';
    (crate::launcher::valid_preset_id(id) && id.chars().all(plain)).then(|| id.to_owned())
}

/// The task registered under ion's name, as far as `schtasks` tells.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Registered {
    Absent,
    /// It exists, or may exist, but its definition could not be read.
    Unreadable,
    Definition(String),
}

/// Whether ion's record alone says what auto-start starts: the saved
/// definition and the task Task Scheduler has both launch `recorded`, or
/// there is none of the three. `saved` is the arguments the saved definition
/// launches with, and None without one.
#[cfg_attr(not(windows), allow(dead_code))]
fn record_settled(recorded: Option<&str>, saved: Option<&str>, registered: &Registered) -> bool {
    let expected = recorded.and_then(|id| launcher_arguments(id).ok());
    let registered = match registered {
        Registered::Absent => None,
        Registered::Unreadable => return false,
        Registered::Definition(xml) => Some(arguments_in_xml(xml).unwrap_or_default()),
    };
    recorded.is_some() == expected.is_some()
        && saved == expected.as_deref()
        && registered == expected
}

/// True when a task definition still asks Task Scheduler to restart it; the
/// launcher owns restarts, so only v0.1.0-era tasks carry this.
pub(crate) fn native_restart_in_xml(xml: &str) -> bool {
    xml.contains("<RestartOnFailure>")
}

pub(crate) fn xml(executable: &str, preset_id: &str, sid: &str) -> IonResult<String> {
    if !sid.starts_with("S-1-")
        || sid
            .split('-')
            .skip(1)
            .any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(IonError::internal(
            "Windows auto-start: invalid current-user SID. Check Task Scheduler and try again."
                .into(),
        ));
    }
    // This builder is also exercised on Unix; Windows drive/UNC paths are
    // checked by the caller from current_exe, not using the host's Path rules.
    let executable = xml_escape(executable)?;
    let arguments = xml_escape(&launcher_arguments(preset_id)?)?;
    let sid = xml_escape(sid)?;
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>ion per-user model server</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate><StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable><AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled><ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author"><Exec><Command>{executable}</Command><Arguments>{arguments}</Arguments></Exec></Actions>
</Task>
"#
    ))
}

fn utf16_file(text: &str) -> Vec<u8> {
    std::iter::once(0xfeffu16)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

pub(crate) const GRACEFUL_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(12);
pub(crate) const END_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopPath {
    Graceful,
    Ended,
}

/// Asks the launcher to stop and waits for the task to leave Queued or
/// Running; ends the task when no launcher was signalled or it did not stop.
pub(crate) fn stop_in_order(
    signal: impl FnOnce() -> IonResult<bool>,
    mut stopped_within: impl FnMut(std::time::Duration) -> IonResult<bool>,
    end: impl FnOnce() -> IonResult<()>,
) -> IonResult<StopPath> {
    if matches!(signal(), Ok(true)) && stopped_within(GRACEFUL_STOP_WAIT)? {
        return Ok(StopPath::Graceful);
    }
    end()?;
    if stopped_within(END_WAIT)? {
        return Ok(StopPath::Ended);
    }
    Err(IonError::conflict("Windows auto-start: the task has not stopped within five seconds; its binding was retained. Refresh status before retrying.".into()))
}

const TOOL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
pub(crate) const POLL_FLOOR: std::time::Duration = std::time::Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TaskPoll {
    Stopped,
    Running,
    NotOwned,
}

/// Polls until the task stops or `within` passes. Each poll may run for at
/// least POLL_FLOOR; a poll that fails after the deadline counts as running.
pub(crate) fn poll_until_stopped(
    within: std::time::Duration,
    mut now: impl FnMut() -> std::time::Instant,
    mut sleep: impl FnMut(std::time::Duration),
    mut query: impl FnMut(std::time::Duration) -> IonResult<TaskPoll>,
) -> IonResult<bool> {
    let deadline = now() + within;
    loop {
        let remaining = deadline.saturating_duration_since(now());
        if remaining.is_zero() {
            return Ok(false);
        }
        match query(remaining.max(POLL_FLOOR).min(TOOL_TIMEOUT)) {
            Ok(TaskPoll::Stopped) => return Ok(true),
            Ok(TaskPoll::Running) => {}
            Ok(TaskPoll::NotOwned) => {
                return Err(IonError::conflict("Windows auto-start: the task ownership changed while stopping; inspect Task Scheduler before retrying.".into()));
            }
            Err(_) if now() >= deadline => return Ok(false),
            Err(error) => return Err(error),
        }
        sleep(std::time::Duration::from_millis(100).min(deadline.saturating_duration_since(now())));
    }
}

/// What writing the task for a binding may do, given the registered task.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BindingChange {
    /// Create or replace the task and its binding.
    Write,
    /// No task is registered and the caller only changes an installed one:
    /// nothing is written, so nothing is registered without an Install.
    NotInstalled,
}

/// The rule `install_binding` applies before it writes. Install creates a
/// missing task; a re-bind (`must_exist`) never does, because a binding file
/// can outlive its task. An unowned task, and ion's own while it is queued
/// (2) or running (4), are never changed.
pub(crate) fn binding_change(
    exists: bool,
    owned: bool,
    state: u32,
    must_exist: bool,
) -> IonResult<BindingChange> {
    if !exists {
        return Ok(if must_exist {
            BindingChange::NotInstalled
        } else {
            BindingChange::Write
        });
    }
    if !owned {
        return Err(IonError::conflict("Windows auto-start: a task with ion's name exists without a matching ownership record; inspect it in Task Scheduler first.".into()));
    }
    if matches!(state, 2 | 4) {
        return Err(IonError::conflict("Windows auto-start: the auto-start server is running. Choose Stop task in Settings first.".into()));
    }
    Ok(BindingChange::Write)
}

/// Writes the task `name` over the task Task Scheduler has `registered`, if any. A registered name
/// that differs from `name` only in case (v0.1.0's "Ion Server (<user>)") is kept by a `/create /f`,
/// so that task is deleted and `name` created afresh; if that create fails, the saved definition is
/// registered again under its old name (`restore`). Anything else is written in place. True when the
/// task was renamed.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn write_task(
    registered: Option<&str>,
    name: &str,
    mut delete: impl FnMut(&str) -> IonResult<()>,
    mut create: impl FnMut(&str) -> IonResult<()>,
    mut restore: impl FnMut(&str) -> IonResult<()>,
) -> IonResult<bool> {
    let Some(old) = registered.filter(|old| *old != name && same_task_name(old, name)) else {
        return create(name).map(|_| false);
    };
    delete(old)?;
    match create(name) {
        Ok(()) => Ok(true),
        Err(error) => match restore(old) {
            Ok(()) => Err(error),
            Err(_) => Err(internal_problem(
                "the task was deleted to rename it and could not be restored; install auto-start again in Settings",
            )),
        },
    }
}

#[cfg(windows)]
pub(crate) mod windows {
    use super::*;
    use crate::commands::presets::{self, Preset};
    use crate::commands::settings::{
        AutostartInstall, AutostartProblem, AutostartRecord, AutostartStatus,
    };
    use crate::paths::DataRoot;
    use crate::state::AppState;
    use serde::{Deserialize, Serialize};
    use std::ffi::OsString;
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Output};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};

    static MUTATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static IDENTITY: OnceLock<Identity> = OnceLock::new();

    #[derive(Clone)]
    struct Identity {
        username: String,
        sid: String,
    }

    #[derive(Clone, Serialize, Deserialize)]
    pub(crate) struct Binding {
        pub task_name: String,
        pub preset_id: String,
        pub preset_name: String,
        pub exe_path: String,
        pub installed_at: String,
    }

    #[derive(Default, Deserialize)]
    struct TaskInfo {
        exists: bool,
        #[serde(default)]
        state: u32,
        #[serde(default)]
        command: String,
        #[serde(default)]
        arguments: String,
        #[serde(default)]
        user_id: String,
        #[serde(default)]
        action_count: u32,
        /// The process of each running instance, read only on request
        /// (`query_with(.., true)`); None when not read or unreadable.
        #[serde(default)]
        engine_pids: Option<Vec<u32>>,
        /// Task Scheduler's LastTaskResult: the launcher's exit code, or one
        /// of the scheduler's own values (running, never run, terminated).
        #[serde(default)]
        last_result: Option<i64>,
        #[serde(default)]
        xml: String,
        /// The name Task Scheduler holds the task under, which can differ from the
        /// name asked for in case (v0.1.0's "Ion Server (<user>)"). Read from the
        /// folder's list: a task looked up by name reports the name asked for.
        #[serde(default)]
        name: String,
    }

    async fn blocking<T: Send + 'static>(
        work: impl FnOnce() -> IonResult<T> + Send + 'static,
    ) -> IonResult<T> {
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|_| internal_problem("helper worker stopped"))?
    }

    fn run(tool: &str, args: &[&str]) -> IonResult<Output> {
        run_timed(tool, args, TOOL_TIMEOUT)
    }

    fn run_timed(tool: &str, args: &[&str], timeout: Duration) -> IonResult<Output> {
        let executable = crate::process::system32(tool).map_err(|_| IonError::dependency("Cannot resolve Windows System32 tools. Check the Windows installation and restart ion.".into()))?;
        let mut command = Command::new(&executable);
        command.args(args);
        crate::commands::system::run_with_timeout(&mut command, timeout)
            .map_err(|e| IonError::io(&executable, e))?
            .ok_or_else(|| {
                internal_problem("System32 helper timed out; check Task Scheduler service")
            })
    }

    #[cfg(test)]
    fn powershell(script: &str) -> IonResult<Vec<u8>> {
        powershell_timed(script, TOOL_TIMEOUT)
    }

    fn powershell_timed(script: &str, timeout: Duration) -> IonResult<Vec<u8>> {
        let output = run_timed(
            "WindowsPowerShell/v1.0/powershell.exe",
            &[
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                script,
            ],
            timeout,
        )?;
        if !output.status.success() || output.stdout.len() > 1024 * 1024 {
            return Err(internal_problem(
                "cannot query the current-user Task Scheduler state",
            ));
        }
        Ok(output.stdout)
    }

    /// The current user's name and SID. Only a read that succeeds is kept, so
    /// one that failed is made again next time.
    fn identity() -> IonResult<Identity> {
        kept_identity(&IDENTITY, || read_identity(std::env::var_os("USERNAME")))
            .map_err(|message| internal_problem(&message))
    }

    /// The identity of the user this process runs as. `username` is the
    /// USERNAME variable, never an account lookup: registered tasks, and the
    /// installer's hooks, are named after the variable, and an account's name
    /// can differ from it. Nothing here waits for a domain controller.
    fn read_identity(username: Option<OsString>) -> Result<Identity, String> {
        let username = username.ok_or("the USERNAME environment variable is not set")?;
        let username = username.to_string_lossy().into_owned();
        task_name(&username).map_err(|e| e.to_string())?;
        let sid = crate::engine_key::CurrentUser::get()
            .and_then(|user| user.sid_text())
            .map_err(|e| e.to_string())?;
        if !sid.starts_with("S-1-") {
            return Err("invalid current-user SID".into());
        }
        Ok(Identity { username, sid })
    }

    /// The identity kept in `cell`, or `read`'s, which is kept only when it
    /// succeeds.
    fn kept_identity(
        cell: &OnceLock<Identity>,
        read: impl FnOnce() -> Result<Identity, String>,
    ) -> Result<Identity, String> {
        if let Some(identity) = cell.get() {
            return Ok(identity.clone());
        }
        let identity = read()?;
        Ok(cell.get_or_init(|| identity).clone())
    }

    fn query(name: &str) -> IonResult<TaskInfo> {
        query_timed(name, TOOL_TIMEOUT)
    }

    // Task Scheduler can return an account name even when registration XML
    // contains a SID. Resolve through Windows, never compare account-name text
    // or substitute the current user when the principal cannot be resolved.
    const PRINCIPAL_SID_SCRIPT: &str = r#"
function Resolve-IonPrincipalSid([string]$userId) {
  if ([string]::IsNullOrWhiteSpace($userId)) { throw 'Task principal is empty' }
  if ($userId.StartsWith('S-1-', [StringComparison]::OrdinalIgnoreCase)) {
    return [Security.Principal.SecurityIdentifier]::new($userId).Value
  }
  return [Security.Principal.NTAccount]::new($userId).Translate([Security.Principal.SecurityIdentifier]).Value
}
"#;

    // The program and arguments of a task's one action; empty for any other task.
    // Task Scheduler gives null for arguments that are not set, hence the casts.
    const ACTION_SCRIPT: &str = r#"$command=''; $arguments=''; if ($actions.Count -eq 1 -and $actions.Item(1).Type -eq 0) { $command=[string]$actions.Item(1).Path; $arguments=[string]$actions.Item(1).Arguments }"#;

    // The SID the task runs as. A task that runs as a group names no user: its
    // SID reads as empty, which `owned` never accepts. A name that cannot be
    // resolved stays an error, because it could be ion's own user.
    const PRINCIPAL_SCRIPT: &str = r#"$principalSid=''; if (-not [string]::IsNullOrWhiteSpace($definition.Principal.UserId)) { $principalSid=Resolve-IonPrincipalSid $definition.Principal.UserId }"#;

    // The running instances' processes, for a task in state 4: an instance
    // with no process is skipped, and a failed read is null (unread), never an
    // empty list. Inserted as a format argument, so its braces are single.
    const INSTANCES_SCRIPT: &str = r#"if ($state -eq 4) { try { $enginePids=@($task.GetInstances(0) | ForEach-Object { if ($null -ne $_) { [int]$_.EnginePID } }) } catch { $enginePids=$null } } else { $enginePids=@() }"#;

    fn query_timed(name: &str, timeout: Duration) -> IonResult<TaskInfo> {
        query_with(name, timeout, false)
    }

    /// Reads the task; with `instances`, also its running instances'
    /// processes (`engine_pids`). Only `owned_task_engine` asks for them.
    fn query_with(name: &str, timeout: Duration, instances: bool) -> IonResult<TaskInfo> {
        let instances = if instances { INSTANCES_SCRIPT } else { "" };
        // Name is data quoted for a PowerShell single-quoted literal, never
        // appended as executable script syntax.
        let name = name.replace('\'', "''");
        let script = format!(
            r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); $ErrorActionPreference='Stop';
{PRINCIPAL_SID_SCRIPT}
$service=New-Object -ComObject Schedule.Service; $service.Connect();
try {{ $task=$service.GetFolder('\').GetTask('{name}') }} catch {{
  $failure=$_.Exception; while ($null -ne $failure.InnerException) {{ $failure=$failure.InnerException }}
  if ($failure.HResult -eq -2147024894 -or $failure.HResult -eq -2147024893) {{ @{{exists=$false}}|ConvertTo-Json -Compress; exit 0 }}
  throw
}}
$definition=$task.Definition; $actions=$definition.Actions;
{ACTION_SCRIPT}
{PRINCIPAL_SCRIPT}
$state=[int]$task.State; $enginePids=$null;
$registered=''; foreach ($listed in $service.GetFolder('\').GetTasks(1)) {{ if ($listed.Name -ieq '{name}') {{ $registered=$listed.Name; break }} }}
{instances}
@{{exists=$true;state=$state;command=$command;arguments=$arguments;user_id=$principalSid;action_count=[int]$actions.Count;engine_pids=$enginePids;last_result=[int64]$task.LastTaskResult;xml=$task.Xml;name=$registered}}|ConvertTo-Json -Compress
"#
        );
        serde_json::from_slice(&powershell_timed(&script, timeout)?)
            .map_err(|_| internal_problem("invalid Task Scheduler response"))
    }

    fn data_dir(root: &DataRoot) -> IonResult<PathBuf> {
        root.local_data_dir()
    }

    fn read_binding(root: &DataRoot) -> IonResult<Option<Binding>> {
        let path = data_dir(root)?.join("autostart.json");
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|_| {
                internal_problem("autostart.json is invalid; inspect it before changing the task")
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(IonError::io(&path, e)),
        }
    }

    /// Whether the saved task definition still carries a native restart.
    pub(crate) fn native_restarts(root: &DataRoot) -> bool {
        data_dir(root)
            .ok()
            .and_then(|dir| fs::read(dir.join("autostart-task.xml")).ok())
            .and_then(|bytes| decode_utf16_file(&bytes))
            .is_some_and(|xml| super::native_restart_in_xml(&xml))
    }

    /// Decodes a file written by `utf16_file`: BOM, then UTF-16LE. Anything
    /// else (no BOM, odd length, bad surrogates) is unreadable.
    fn decode_utf16_file(bytes: &[u8]) -> Option<String> {
        let body = bytes.strip_prefix(&[0xff, 0xfe])?;
        if body.len() % 2 != 0 {
            return None;
        }
        String::from_utf16(
            &body
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        )
        .ok()
    }

    /// Advisory model-use lookup; never performs a Task Scheduler mutation.
    pub(crate) fn bound_preset_id(root: &DataRoot) -> IonResult<Option<String>> {
        Ok(read_binding(root)?.map(|binding| binding.preset_id))
    }

    /// Records auto-start as bound to `preset_id` under `root`, as an install
    /// does, with no task created: for tests of what reads it.
    #[cfg(test)]
    pub(crate) fn plant_binding(root: &DataRoot, preset_id: &str) {
        let binding = Binding {
            task_name: "ion Server (Fixture)".into(),
            preset_id: preset_id.into(),
            preset_name: "Fixture".into(),
            exe_path: r"C:\ion\ion-llm.exe".into(),
            installed_at: "2026-01-01T00:00:00Z".into(),
        };
        let dir = data_dir(root).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("autostart.json"),
            serde_json::to_vec(&binding).unwrap(),
        )
        .unwrap();
    }

    /// The presets ion's record and its saved definition name, and whether
    /// the record can be taken at its word. Costs one short read of the task's
    /// definition, not a full status.
    pub(crate) fn record(root: &DataRoot) -> IonResult<AutostartRecord> {
        // The name `snapshot` looks the task up under.
        let name = std::env::var("USERNAME")
            .ok()
            .and_then(|user| task_name(&user).ok());
        record_with(root, name.as_deref(), || match &name {
            Some(name) => registered(|| task_absent(name), || registered_xml(name)),
            None => Registered::Unreadable,
        })
    }

    fn record_with(
        root: &DataRoot,
        name: Option<&str>,
        registered: impl FnOnce() -> Registered,
    ) -> IonResult<AutostartRecord> {
        let binding = read_binding(root)?;
        let other_task = binding
            .as_ref()
            .map(|binding| binding.task_name.clone())
            .filter(|task| !name.is_some_and(|name| super::same_task_name(name, task)));
        let recorded = binding.map(|binding| binding.preset_id);
        let path = data_dir(root)?.join("autostart-task.xml");
        let saved = match fs::read(&path) {
            // Unreadable text agrees with no record, so the status is asked.
            Ok(bytes) => Some(
                decode_utf16_file(&bytes)
                    .and_then(|xml| super::arguments_in_xml(&xml))
                    .unwrap_or_default(),
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(IonError::io(&path, error)),
        };
        let registered = registered();
        let settled = super::record_settled(recorded.as_deref(), saved.as_deref(), &registered);
        let saved_id = saved
            .as_deref()
            .and_then(|arguments| arguments.strip_prefix("--serve-preset "))
            .map(|id| id.trim_matches('"').to_owned());
        let definition = match registered {
            Registered::Definition(xml) => Some(xml),
            Registered::Absent | Registered::Unreadable => None,
        };
        Ok(AutostartRecord {
            presets: recorded.into_iter().chain(saved_id).collect(),
            settled,
            other_task,
            defined_preset: definition.as_deref().and_then(super::preset_in_xml),
            definition: definition.as_deref().map(super::xml_unescape),
        })
    }

    /// `query` gives None for any refusal of `schtasks`, which names no reason
    /// that does not depend on the display language: only `absent` proves that
    /// there is no task.
    fn registered(
        absent: impl FnOnce() -> bool,
        query: impl FnOnce() -> IonResult<Option<String>>,
    ) -> Registered {
        if absent() {
            return Registered::Absent;
        }
        match query() {
            Ok(Some(xml)) => Registered::Definition(xml),
            Ok(None) | Err(_) => Registered::Unreadable,
        }
    }

    /// The definition `schtasks` gives for the task `name`.
    fn registered_xml(name: &str) -> IonResult<Option<String>> {
        let output = run("schtasks.exe", &["/query", "/tn", name, "/xml"])?;
        Ok(output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned()))
    }

    /// Whether Task Scheduler certainly holds no task `name`, from its registry
    /// tree. A user may not open the keys there, but Windows says "not found"
    /// only for one that does not exist. Costs microseconds.
    fn task_absent(name: &str) -> bool {
        use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
        };
        const TREE: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree";
        let missing = |path: &str| {
            let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let mut key = std::ptr::null_mut();
            // SAFETY: `path` ends in a zero and `key` outlives the call.
            let opened = unsafe {
                RegOpenKeyExW(
                    HKEY_LOCAL_MACHINE,
                    path.as_ptr(),
                    0,
                    KEY_QUERY_VALUE,
                    &mut key,
                )
            };
            if opened == ERROR_SUCCESS {
                // SAFETY: the call above opened it.
                unsafe { RegCloseKey(key) };
            }
            opened == ERROR_FILE_NOT_FOUND
        };
        // Without the tree itself, a missing key under it proves nothing.
        missing(&format!(r"{TREE}\{name}")) && !missing(TREE)
    }

    /// The bound preset's id and the launcher program the task runs, from
    /// the binding file. Asks no scheduler and changes nothing.
    pub(crate) fn bound_launcher(root: &DataRoot) -> IonResult<Option<(String, String)>> {
        Ok(read_binding(root)?.map(|binding| (binding.preset_id, binding.exe_path)))
    }

    /// The process of the one running instance of ion's own task: the
    /// task's launcher, not its engine. `Ok(None)` when the task is not
    /// running, is not the one its binding records, or has no instance or
    /// more than one; an error when its instances could not be read.
    fn task_engine(
        info: &TaskInfo,
        binding: Option<&Binding>,
        identity: &Identity,
    ) -> IonResult<Option<u32>> {
        if info.state != 4 || !binding.is_some_and(|binding| owned(info, binding, identity)) {
            return Ok(None);
        }
        match info.engine_pids.as_deref() {
            None => Err(internal_problem("cannot read the task's running instance")),
            Some([pid]) if *pid != 0 => Ok(Some(*pid)),
            Some(_) => Ok(None),
        }
    }

    /// `task_engine` for the registered task, read from the scheduler within
    /// `timeout`. Changes nothing.
    pub(crate) fn owned_task_engine(root: &DataRoot, timeout: Duration) -> IonResult<Option<u32>> {
        let identity = identity()?;
        let name = task_name(&identity.username)?;
        let info = query_with(&name, timeout, true)?;
        let binding = read_binding(root)?;
        task_engine(&info, binding.as_ref(), &identity)
    }

    /// Whether two paths are the same to Windows: ordinal, without regard to
    /// the case of any letter, not only ASCII ones.
    fn same_path(a: &str, b: &str) -> bool {
        let wide = |path: &str| -> Vec<u16> { path.replace('/', "\\").encode_utf16().collect() };
        let (a, b) = (wide(a), wide(b));
        let (Ok(a_len), Ok(b_len)) = (i32::try_from(a.len()), i32::try_from(b.len())) else {
            return false;
        };
        // SAFETY: each pointer is valid for its length for the whole call.
        unsafe { CompareStringOrdinal(a.as_ptr(), a_len, b.as_ptr(), b_len, 1) == CSTR_EQUAL }
    }

    fn owned(info: &TaskInfo, binding: &Binding, identity: &Identity) -> bool {
        info.exists
            && info.action_count == 1
            && same_path(&info.command, &binding.exe_path)
            && launcher_arguments(&binding.preset_id)
                .is_ok_and(|arguments| arguments == info.arguments)
            && info.user_id.eq_ignore_ascii_case(&identity.sid)
            && task_name(&identity.username)
                .is_ok_and(|name| super::same_task_name(&name, &binding.task_name))
    }

    fn task_ok(args: &[&str]) -> IonResult<()> {
        let output = run("schtasks.exe", args)?;
        if output.status.success() {
            return Ok(());
        }
        // Do not return arbitrary tool output, which can include account paths.
        Err(internal_problem(&format!("schtasks failed with exit code {:?}; check Task Scheduler permissions and the task configuration", output.status.code())))
    }

    fn snapshot(root: &DataRoot) -> IonResult<(Identity, String, TaskInfo, Option<Binding>)> {
        let identity = identity()?;
        let name = task_name(&identity.username)?;
        let info = query(&name)?;
        let binding = read_binding(root)?;
        Ok((identity, name, info, binding))
    }

    /// The launcher's failed exit code from the task's last run, while the
    /// task is neither queued nor running.
    fn failed_run(info: &TaskInfo) -> Option<i32> {
        if !info.exists || matches!(info.state, 2 | 4) {
            return None;
        }
        info.last_result.and_then(crate::launcher::failed_exit_code)
    }

    pub(crate) async fn status(root: &DataRoot) -> IonResult<AutostartStatus> {
        let root = root.clone();
        let (identity, name, info, binding) = blocking(move || snapshot(&root)).await?;
        Ok(make_status(name, &info, binding, &identity))
    }

    /// The status of the task `name` (this user's), as `info` and the stored
    /// binding describe it. A binding written for another task name binds
    /// nothing, and a task the binding does not own is not ion's auto-start:
    /// only its presence is reported.
    fn make_status(
        name: String,
        info: &TaskInfo,
        binding: Option<Binding>,
        identity: &Identity,
    ) -> AutostartStatus {
        let binding = binding.filter(|binding| super::same_task_name(&binding.task_name, &name));
        let installed = binding
            .as_ref()
            .is_some_and(|binding| owned(info, binding, identity));
        let problem = match (info.exists, &binding) {
            (true, _) if !installed => Some(AutostartProblem::NotIons),
            (false, Some(_)) => Some(AutostartProblem::Missing),
            _ => None,
        };
        AutostartStatus {
            kind: "scheduledtask".into(),
            installed,
            path: name.clone(),
            label: name,
            // Task state proves the launcher's scheduler state, not ownership
            // of an arbitrary HTTP listener. Keep endpoint attribution separate.
            loaded: false,
            task_running: Some(installed && info.state == 4),
            bound_preset_id: binding.as_ref().map(|b| b.preset_id.clone()),
            bound_preset_name: binding.map(|b| b.preset_name),
            unit: None,
            conflict: None,
            file_wait_secs: Some(crate::launcher::FILE_WAIT_SECS),
            recovery: false,
            failed_exit_code: failed_run(info).filter(|_| installed),
            problem,
            unconfirmed_options: Vec::new(),
        }
    }

    fn default_preset(root: &DataRoot) -> IonResult<Preset> {
        let store = presets::list_presets_readonly(root)?;
        let id = store.default_id.ok_or_else(|| {
            IonError::validation(
                "Windows auto-start: choose a default preset in ion before enabling auto-start."
                    .into(),
            )
        })?;
        store
            .presets
            .into_iter()
            .find(|preset| preset.id == id)
            .ok_or_else(|| IonError::not_found("Windows auto-start: default preset was not found. Choose an existing preset in ion.".into()))
    }

    /// Writes the task and its binding for `preset`. With `must_exist`, a
    /// missing task is left missing and `Ok(None)` returned.
    fn install_binding(
        root: &DataRoot,
        preset: &Preset,
        must_exist: bool,
    ) -> IonResult<Option<String>> {
        let (identity, name, before, previous_binding) = snapshot(root)?;
        let owned_before = previous_binding
            .as_ref()
            .is_some_and(|binding| owned(&before, binding, &identity));
        if super::binding_change(before.exists, owned_before, before.state, must_exist)?
            == super::BindingChange::NotInstalled
        {
            return Ok(None);
        }
        let executable = std::env::current_exe().map_err(|e| IonError::internal(format!("Cannot resolve the running ion executable: {e}. Reopen the installed app and try again.")))?;
        if !executable.is_absolute() || !executable.is_file() {
            return Err(internal_problem(
                "current executable is not an absolute file",
            ));
        }
        let xml = xml(&executable.to_string_lossy(), &preset.id, &identity.sid)?;
        let binding = Binding {
            task_name: name.clone(),
            preset_id: preset.id.clone(),
            preset_name: preset.name.clone(),
            exe_path: executable.to_string_lossy().into_owned(),
            installed_at: chrono::Utc::now().to_rfc3339(),
        };
        let bytes = serde_json::to_vec_pretty(&binding)
            .map_err(|_| internal_problem("cannot serialize task binding"))?;
        let directory = data_dir(root)?;
        fs::create_dir_all(&directory).map_err(|e| IonError::io(&directory, e))?;
        let saved_xml = directory.join("autostart-task.xml");
        let previous_xml = match fs::read(&saved_xml) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(IonError::io(&saved_xml, error)),
        };
        let staging = directory.join(format!(".autostart-task-{}.xml", std::process::id()));
        // The name Task Scheduler holds the task under: v0.1.0's differs in case, and is renamed.
        let registered = before.exists.then(|| {
            if before.name.is_empty() {
                previous_binding
                    .as_ref()
                    .map_or_else(|| name.clone(), |binding| binding.task_name.clone())
            } else {
                before.name.clone()
            }
        });
        let create_from = |definition: &str, task: &str| {
            crate::paths::atomic_write(&staging, &utf16_file(definition))?;
            task_ok(&[
                "/create",
                "/xml",
                &staging.to_string_lossy(),
                "/tn",
                task,
                "/f",
            ])
        };
        let written = super::write_task(
            registered.as_deref(),
            &name,
            |task| task_ok(&["/delete", "/tn", task, "/f"]),
            |task| create_from(&xml, task),
            |task| create_from(&before.xml, task),
        );
        let renamed = match written {
            Ok(renamed) => renamed,
            Err(error) => {
                let _ = fs::remove_file(&staging);
                return Err(error);
            }
        };
        let persist = crate::paths::atomic_write(&saved_xml, &utf16_file(&xml))
            .and_then(|_| crate::paths::atomic_write(&directory.join("autostart.json"), &bytes));
        if let Err(error) = persist {
            // Roll back the exact task changed above. Existing binding JSON is
            // atomically replaced last, so a failed replacement keeps the old one.
            // A renamed task goes back under the name it had.
            let rollback = if before.exists {
                let old = registered.as_deref().unwrap_or(&name);
                let cleared = if renamed {
                    task_ok(&["/delete", "/tn", &name, "/f"])
                } else {
                    Ok(())
                };
                cleared.and_then(|_| create_from(&before.xml, old))
            } else {
                task_ok(&["/delete", "/tn", &name, "/f"])
            };
            let restore_xml = match previous_xml {
                Some(bytes) => crate::paths::atomic_write(&saved_xml, &bytes),
                None => match fs::remove_file(&saved_xml) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(IonError::io(&saved_xml, error)),
                },
            };
            let _ = fs::remove_file(&staging);
            if rollback.is_err() || restore_xml.is_err() {
                return Err(internal_problem("binding write and task rollback failed; inspect the named ion task before retrying"));
            }
            return Err(error);
        }
        let _ = fs::remove_file(&staging);
        Ok(Some(name))
    }

    pub(crate) async fn install(state: &AppState) -> IonResult<AutostartInstall> {
        let _mutation = MUTATION.lock().await;
        let root = state.data_root.clone();
        let preset = tokio::time::timeout(
            crate::commands::server::PREPARE_TIMEOUT,
            blocking(move || {
                let preset = default_preset(&root)?;
                crate::net::validate_preset_for_autostart(&root, &preset, &preset.server_config())?;
                Ok(preset)
            }),
        )
        .await
        .map_err(|_| internal_problem("preset check timed out; no task was changed"))??;
        let preset_name = preset.name.clone();
        let preset_id = preset.id.clone();
        let root = state.data_root.clone();
        let name = blocking(move || {
            install_binding(&root, &preset, false)?
                .ok_or_else(|| internal_problem("the task was not written"))
        })
        .await?;
        let mut note = crate::commands::settings::INSTALLED_NOTE.to_owned();
        let autostart = match status(&state.data_root).await {
            Ok(status) => status,
            Err(_) => {
                note.push_str(" Task status could not be refreshed; the task and its binding were saved. Refresh status to check its current state.");
                AutostartStatus {
                    kind: "scheduledtask".into(),
                    installed: true,
                    path: name.clone(),
                    label: name,
                    loaded: false,
                    task_running: None,
                    bound_preset_name: Some(preset_name),
                    bound_preset_id: Some(preset_id),
                    unit: None,
                    conflict: None,
                    file_wait_secs: Some(crate::launcher::FILE_WAIT_SECS),
                    recovery: false,
                    failed_exit_code: None,
                    problem: None,
                    unconfirmed_options: Vec::new(),
                }
            }
        };
        Ok(AutostartInstall::Installed {
            autostart,
            note: Some(note),
        })
    }

    /// Rewrites the task and its binding with today's definition for
    /// `preset`. Never starts it; refused while it runs, like any rebinding.
    /// False, with nothing changed, when no task is registered, even if a
    /// binding file outlived it: a re-bind never installs auto-start.
    pub(crate) async fn rebind(state: &AppState, preset: &Preset) -> IonResult<bool> {
        let _mutation = MUTATION.lock().await;
        let root = state.data_root.clone();
        let preset = preset.clone();
        blocking(move || install_binding(&root, &preset, true))
            .await
            .map(|name| name.is_some())
    }

    fn end_and_wait(name: &str, binding: &Binding, identity: &Identity) -> IonResult<()> {
        stop_in_order(
            || {
                crate::launcher_stop::current_event_name()
                    .and_then(|event| crate::launcher_stop::signal(&event))
                    .map(|sent| sent == crate::launcher_stop::Signalled::Sent)
            },
            |within| stopped_within(name, binding, identity, within),
            || task_ok(&["/end", "/tn", name]),
        )
        .map(|_| ())
    }

    fn stopped_within(
        name: &str,
        binding: &Binding,
        identity: &Identity,
        within: Duration,
    ) -> IonResult<bool> {
        poll_until_stopped(within, Instant::now, std::thread::sleep, |timeout| {
            let info = query_timed(name, timeout)?;
            Ok(if !info.exists {
                TaskPoll::Stopped
            } else if !owned(&info, binding, identity) {
                TaskPoll::NotOwned
            } else if !matches!(info.state, 2 | 4) {
                TaskPoll::Stopped
            } else {
                TaskPoll::Running
            })
        })
    }

    fn stop_owned(root: &DataRoot) -> IonResult<()> {
        let (identity, name, info, binding) = snapshot(root)?;
        if !info.exists || !matches!(info.state, 2 | 4) {
            return Ok(());
        }
        if !binding
            .as_ref()
            .is_some_and(|binding| owned(&info, binding, &identity))
        {
            return Err(IonError::conflict("Windows auto-start: refusing to end a task without a matching ion ownership record. Check Task Scheduler and try again.".into()));
        }
        end_and_wait(
            &name,
            binding.as_ref().expect("ownership was checked"),
            &identity,
        )
    }

    pub(crate) async fn stop(root: &DataRoot) -> IonResult<()> {
        let _mutation = MUTATION.lock().await;
        let root = root.clone();
        blocking(move || stop_owned(&root)).await
    }

    /// Removes what ion saved about the task. The record goes last: while it
    /// is there, the removal is not done and can be tried again.
    fn forget(root: &DataRoot) -> IonResult<()> {
        let directory = data_dir(root)?;
        for filename in ["autostart-task.xml", "autostart.json"] {
            match fs::remove_file(directory.join(filename)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(IonError::io(&directory.join(filename), e)),
            }
        }
        Ok(())
    }

    /// Clears ion's record without a look at any task: the caller knows that
    /// the task it was written for is gone or is not ion's any more.
    pub(crate) async fn clear_record(root: &DataRoot) -> IonResult<()> {
        let _mutation = MUTATION.lock().await;
        let root = root.clone();
        blocking(move || forget(&root)).await
    }

    pub(crate) async fn uninstall(root: &DataRoot) -> IonResult<AutostartStatus> {
        let _mutation = MUTATION.lock().await;
        let blocking_root = root.clone();
        blocking(move || {
            let root = &blocking_root;
            let (identity, name, info, binding) = snapshot(root)?;
            if info.exists {
                if !binding
                    .as_ref()
                    .is_some_and(|binding| owned(&info, binding, &identity))
                {
                    return Err(IonError::conflict("Windows auto-start: refusing to remove a task without a matching ion ownership record. Check Task Scheduler and try again.".into()));
                }
                if matches!(info.state, 2 | 4) {
                    end_and_wait(
                        &name,
                        binding.as_ref().expect("ownership was checked"),
                        &identity,
                    )?;
                }
                task_ok(&["/delete", "/tn", &name, "/f"])?;
                if query(&name)?.exists {
                    return Err(IonError::conflict("Windows auto-start: task still exists after removal. Check Task Scheduler and try again.".into()));
                }
            }
            forget(root)
        })
        .await?;
        status(root).await
    }

    /// The hidden mode the installer's hooks run (`windows/hooks.nsh`).
    const INSTALLER_MODE: &str = "--installer-task";

    /// What an installer hook asks of ion's sign-in task.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum InstallerOperation {
        End,
        Remove,
        Restore,
    }

    /// The answer to an installer hook, which reads it as the exit code.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum InstallerOutcome {
        /// ion's own task was ended, removed or registered.
        Changed = 0,
        /// This copy of ion has no task to change.
        Nothing = 10,
        /// The task under ion's name is not ion's: left as it is.
        NotIons = 11,
        /// The record or the task could not be read: nothing was changed.
        Unread = 12,
        /// Task Scheduler did not make the change, or there is no saved
        /// definition to register.
        Failed = 13,
    }

    /// Runs the installer's hidden mode, when `args` ask for it. It opens no
    /// log, prints nothing and takes no task name or file: only what to do
    /// and which ion-llm.exe is being installed or uninstalled.
    pub(crate) fn installer_dispatch(args: impl IntoIterator<Item = OsString>) -> Option<i32> {
        let args: Vec<OsString> = args.into_iter().collect();
        let outcome = match installer_args(&args)? {
            Some((operation, executable)) => installer_task(
                operation,
                executable,
                &DataRoot::KnownFolders,
                || {
                    let identity = identity()?;
                    let info = query(&task_name(&identity.username)?)?;
                    Ok((identity, info))
                },
                task_ok,
            ),
            None => InstallerOutcome::Unread,
        };
        Some(outcome as i32)
    }

    /// None when `args` are another mode's; Some(None) when they are this
    /// mode's but malformed, which must not open ion's window.
    fn installer_args(args: &[OsString]) -> Option<Option<(InstallerOperation, &str)>> {
        if args.first()? != INSTALLER_MODE {
            return None;
        }
        let [_, operation, executable] = args else {
            return Some(None);
        };
        let operation = match operation.to_str() {
            Some("end") => InstallerOperation::End,
            Some("remove") => InstallerOperation::Remove,
            Some("restore") => InstallerOperation::Restore,
            _ => return Some(None),
        };
        Some(
            executable
                .to_str()
                .map(|executable| (operation, executable)),
        )
    }

    /// One change the installer asks for, made only to the task `owned`
    /// accepts and only when its record names `executable`. `read` and
    /// `schtasks` are Task Scheduler's, each bounded by TOOL_TIMEOUT.
    fn installer_task(
        operation: InstallerOperation,
        executable: &str,
        root: &DataRoot,
        read: impl FnOnce() -> IonResult<(Identity, TaskInfo)>,
        schtasks: impl FnOnce(&[&str]) -> IonResult<()>,
    ) -> InstallerOutcome {
        let binding = match read_binding(root) {
            Ok(Some(binding)) if same_path(&binding.exe_path, executable) => binding,
            Ok(_) => return InstallerOutcome::Nothing,
            Err(_) => return InstallerOutcome::Unread,
        };
        let Ok((identity, info)) = read() else {
            return InstallerOutcome::Unread;
        };
        if info.exists && !owned(&info, &binding, &identity) {
            return InstallerOutcome::NotIons;
        }
        let Ok(name) = task_name(&identity.username) else {
            return InstallerOutcome::Unread;
        };
        let running = info.exists && matches!(info.state, 2 | 4);
        let changed = match operation {
            // Not by the launchers' stop event, which another copy's shares.
            InstallerOperation::End if running => schtasks(&["/end", "/tn", &name]),
            InstallerOperation::Remove if info.exists => schtasks(&["/delete", "/tn", &name, "/f"]),
            InstallerOperation::Restore if !running => {
                let Ok(directory) = data_dir(root) else {
                    return InstallerOutcome::Unread;
                };
                let saved = directory.join("autostart-task.xml");
                if !super::same_task_name(&binding.task_name, &name)
                    || !saved_by_ion(&saved, &binding, &identity.sid)
                {
                    return if info.exists {
                        InstallerOutcome::Nothing
                    } else {
                        InstallerOutcome::Failed
                    };
                }
                let saved = saved.to_string_lossy();
                let create = ["/create", "/xml", &saved, "/tn", &name, "/f"];
                // Without /f, schtasks refuses to replace a task that was
                // registered since the read, or that this user cannot see.
                schtasks(&create[..if info.exists { 6 } else { 5 }])
            }
            _ => return InstallerOutcome::Nothing,
        };
        match changed {
            Ok(()) => InstallerOutcome::Changed,
            Err(_) => InstallerOutcome::Failed,
        }
    }

    /// Whether `path` holds, to the letter, a definition a released ion saves
    /// for this record and user. An edited one is not registered. A change to
    /// `xml` needs the form it had before added here, or upgrades lose the task.
    fn saved_by_ion(path: &std::path::Path, binding: &Binding, sid: &str) -> bool {
        let Ok(current) = xml(&binding.exe_path, &binding.preset_id, sid) else {
            return false;
        };
        // v0.2.0 saved today's form. v0.1.0 wrote the brand with a capital and
        // left restarts to Task Scheduler.
        let v010 = current
            .replace("<Description>ion ", "<Description>Ion ")
            .replace("  </Settings>", "    <RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure>\n  </Settings>");
        fs::read(path)
            .ok()
            .and_then(|bytes| decode_utf16_file(&bytes))
            .is_some_and(|saved| saved == current || saved == v010)
    }

    #[cfg(test)]
    mod tests {
        use super::super::tests::{hook_define, hook_lines};
        use super::*;
        use std::collections::BTreeSet;

        const INSTALLED_EXE: &str = r"C:\Users\O'Neil & Co\AppData\Local\ion\ion-llm.exe";

        /// A stand-in for Task Scheduler that holds one task. It answers and
        /// changes only this value: no scheduled task is read or changed.
        struct Scheduler {
            task: Option<TaskInfo>,
            unreadable: bool,
            fails: bool,
            calls: Vec<String>,
        }

        impl Scheduler {
            fn identity() -> Identity {
                Identity {
                    username: "Fixture".into(),
                    sid: "S-1-5-21-1-2-3-1001".into(),
                }
            }

            fn task(state: u32) -> TaskInfo {
                TaskInfo {
                    exists: true,
                    state,
                    command: INSTALLED_EXE.into(),
                    arguments: launcher_arguments("p1").unwrap(),
                    user_id: Self::identity().sid,
                    action_count: 1,
                    ..TaskInfo::default()
                }
            }

            fn with(task: Option<TaskInfo>) -> Self {
                Self {
                    task,
                    unreadable: false,
                    fails: false,
                    calls: Vec::new(),
                }
            }

            /// Runs `operation` for `executable` and returns its outcome.
            fn run(
                &mut self,
                operation: InstallerOperation,
                executable: &str,
                root: &DataRoot,
            ) -> InstallerOutcome {
                let live = self.task.as_ref().map(|task| TaskInfo {
                    exists: true,
                    state: task.state,
                    command: task.command.clone(),
                    arguments: task.arguments.clone(),
                    user_id: task.user_id.clone(),
                    action_count: task.action_count,
                    ..TaskInfo::default()
                });
                let unreadable = self.unreadable;
                installer_task(
                    operation,
                    executable,
                    root,
                    move || {
                        if unreadable {
                            return Err(internal_problem("unreadable"));
                        }
                        Ok((Self::identity(), live.unwrap_or_default()))
                    },
                    |args| {
                        self.calls.push(args.join(" "));
                        if self.fails {
                            return Err(internal_problem("schtasks failed"));
                        }
                        match args[0] {
                            "/end" => self.task.as_mut().unwrap().state = 3,
                            "/delete" => self.task = None,
                            "/create" => self.task = Some(Self::task(3)),
                            other => panic!("unexpected schtasks {other}"),
                        }
                        Ok(())
                    },
                )
            }
        }

        /// A temporary root holding what an install of auto-start saved for
        /// `INSTALLED_EXE`, under the task name `name`.
        fn installed_root(name: &str) -> (impl Sized, DataRoot) {
            let (dir, root) = crate::paths::root_tests::temp_root("installer-task");
            let local = root.local_data_dir().unwrap();
            fs::create_dir_all(&local).unwrap();
            let binding = Binding {
                task_name: name.into(),
                preset_id: "p1".into(),
                preset_name: "Fixture".into(),
                exe_path: INSTALLED_EXE.into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            fs::write(
                local.join("autostart.json"),
                serde_json::to_vec_pretty(&binding).unwrap(),
            )
            .unwrap();
            let definition = xml(INSTALLED_EXE, "p1", &Scheduler::identity().sid).unwrap();
            fs::write(local.join("autostart-task.xml"), utf16_file(&definition)).unwrap();
            (dir, root)
        }

        const OPERATIONS: [InstallerOperation; 3] = [
            InstallerOperation::End,
            InstallerOperation::Remove,
            InstallerOperation::Restore,
        ];

        #[test]
        fn the_installer_leaves_a_task_that_is_not_ions_as_it_is() {
            let (_dir, root) = installed_root("ion Server (Fixture)");
            type Change = fn(&mut TaskInfo);
            let changes: [(&str, Change); 5] = [
                ("executable", |task| {
                    task.command = r"C:\Tools\other.exe".into()
                }),
                ("arguments", |task| task.arguments.push_str(" --extra")),
                ("principal", |task| task.user_id = "S-1-5-18".into()),
                ("group principal", |task| task.user_id = String::new()),
                ("additional action", |task| {
                    task.action_count = 2;
                    task.command = String::new();
                    task.arguments = String::new();
                }),
            ];
            for operation in OPERATIONS {
                for state in [3, 4] {
                    for (what, change) in changes {
                        let mut task = Scheduler::task(state);
                        change(&mut task);
                        let mut scheduler = Scheduler::with(Some(task));
                        assert_eq!(
                            scheduler.run(operation, INSTALLED_EXE, &root),
                            InstallerOutcome::NotIons,
                            "{operation:?}, changed {what}"
                        );
                        assert_eq!(scheduler.calls, [""; 0], "{operation:?}, changed {what}");
                    }
                }
            }
        }

        #[test]
        fn the_installer_changes_nothing_when_the_task_or_its_record_cannot_be_read() {
            let (_dir, root) = installed_root("ion Server (Fixture)");
            for operation in OPERATIONS {
                let mut scheduler = Scheduler::with(Some(Scheduler::task(4)));
                scheduler.unreadable = true;
                assert_eq!(
                    scheduler.run(operation, INSTALLED_EXE, &root),
                    InstallerOutcome::Unread
                );
                assert_eq!(scheduler.calls, [""; 0], "{operation:?}");
            }
            let record = root.local_data_dir().unwrap().join("autostart.json");
            fs::write(record, "{ not json").unwrap();
            for operation in OPERATIONS {
                let mut scheduler = Scheduler::with(Some(Scheduler::task(4)));
                assert_eq!(
                    scheduler.run(operation, INSTALLED_EXE, &root),
                    InstallerOutcome::Unread
                );
                assert_eq!(scheduler.calls, [""; 0], "{operation:?}");
            }
        }

        #[test]
        fn an_upgrade_ends_removes_and_restores_ions_own_task() {
            // v0.1.0 recorded the capital; Task Scheduler ignores case.
            for recorded in ["ion Server (Fixture)", "Ion Server (Fixture)"] {
                let (_dir, root) = installed_root(recorded);
                let saved = root.local_data_dir().unwrap().join("autostart-task.xml");
                let mut scheduler = Scheduler::with(Some(Scheduler::task(4)));
                // The upgrade kept v0.1.0's folder, whose name differs in case.
                let folder = INSTALLED_EXE.replace(r"\ion\", r"\Ion\");
                for (operation, call) in [
                    (
                        InstallerOperation::End,
                        "/end /tn ion Server (Fixture)".to_owned(),
                    ),
                    (
                        InstallerOperation::Remove,
                        "/delete /tn ion Server (Fixture) /f".to_owned(),
                    ),
                    // None is registered now, so nothing is replaced: no /f.
                    (
                        InstallerOperation::Restore,
                        format!("/create /xml {} /tn ion Server (Fixture)", saved.display()),
                    ),
                ] {
                    assert_eq!(
                        scheduler.run(operation, &folder, &root),
                        InstallerOutcome::Changed
                    );
                    assert_eq!(scheduler.calls.pop(), Some(call));
                }
                assert_eq!(scheduler.task.as_ref().unwrap().state, 3, "never started");
                // Installing over it without uninstalling replaces ion's own.
                assert_eq!(
                    scheduler.run(InstallerOperation::Restore, &folder, &root),
                    InstallerOutcome::Changed
                );
                assert!(scheduler.calls.pop().unwrap().ends_with(" /f"));
            }
        }

        #[test]
        fn the_installer_has_nothing_to_do_without_a_task_of_this_copy() {
            let nothing =
                |scheduler: &mut Scheduler, operation, executable: &str, root: &DataRoot| {
                    assert_eq!(
                        scheduler.run(operation, executable, root),
                        InstallerOutcome::Nothing,
                        "{operation:?}"
                    );
                    assert_eq!(scheduler.calls, [""; 0], "{operation:?}");
                };
            let (_dir, empty) = crate::paths::root_tests::temp_root("installer-task-none");
            let (_dir, root) = installed_root("ion Server (Fixture)");
            for operation in OPERATIONS {
                // No record: Task Scheduler is not even asked.
                let mut scheduler = Scheduler::with(None);
                scheduler.unreadable = true;
                nothing(&mut scheduler, operation, INSTALLED_EXE, &empty);
                // The record is another copy's, whose task keeps running.
                let mut scheduler = Scheduler::with(Some(Scheduler::task(4)));
                nothing(&mut scheduler, operation, r"D:\build\ion-llm.exe", &root);
            }
            // No task to end or remove, and one that is not running to end.
            nothing(
                &mut Scheduler::with(None),
                InstallerOperation::End,
                INSTALLED_EXE,
                &root,
            );
            nothing(
                &mut Scheduler::with(None),
                InstallerOperation::Remove,
                INSTALLED_EXE,
                &root,
            );
            let mut ready = Scheduler::with(Some(Scheduler::task(3)));
            nothing(&mut ready, InstallerOperation::End, INSTALLED_EXE, &root);
            // ion's own task is registered and running: it stays as it is.
            let mut running = Scheduler::with(Some(Scheduler::task(4)));
            nothing(
                &mut running,
                InstallerOperation::Restore,
                INSTALLED_EXE,
                &root,
            );
        }

        #[test]
        fn the_installer_registers_only_a_definition_ion_would_own() {
            let (_dir, root) = installed_root("ion Server (Fixture)");
            let saved = root.local_data_dir().unwrap().join("autostart-task.xml");
            let good = xml(INSTALLED_EXE, "p1", &Scheduler::identity().sid).unwrap();
            for v010 in [false, true] {
                fs::write(&saved, utf16_file(&released_definition(v010))).unwrap();
                let mut scheduler = Scheduler::with(None);
                assert_eq!(
                    scheduler.run(InstallerOperation::Restore, INSTALLED_EXE, &root),
                    InstallerOutcome::Changed,
                    "v0.1.0: {v010}"
                );
            }
            // A record made under another user name binds nothing here.
            let (_dir, renamed) = installed_root("ion Server (Other)");
            assert_eq!(
                Scheduler::with(None).run(InstallerOperation::Restore, INSTALLED_EXE, &renamed),
                InstallerOutcome::Failed
            );
            let second = "<Exec><Command >calc.exe</Command ></Exec></Actions>";
            let system =
                "<Principal id=\"Other\"><UserId >S-1-5-18</UserId ></Principal></Principals>";
            for bad in [
                good.replace("ion-llm.exe", "other.exe"),
                good.replace("&quot;p1&quot;", "&quot;p2&quot;"),
                good.replace("S-1-5-21-1-2-3-1001", "S-1-5-18"),
                good.replace("</Actions>", second),
                good.replace("</Triggers>", "<BootTrigger></BootTrigger></Triggers>"),
                good.replace("</Principals>", system),
                good.replace("LeastPrivilege", "HighestAvailable"),
                String::new(),
            ] {
                fs::write(&saved, utf16_file(&bad)).unwrap();
                let mut scheduler = Scheduler::with(None);
                assert_eq!(
                    scheduler.run(InstallerOperation::Restore, INSTALLED_EXE, &root),
                    InstallerOutcome::Failed,
                    "{bad}"
                );
                assert_eq!(scheduler.calls, [""; 0]);
                // ion's own registered task needs no saved definition.
                let mut scheduler = Scheduler::with(Some(Scheduler::task(3)));
                assert_eq!(
                    scheduler.run(InstallerOperation::Restore, INSTALLED_EXE, &root),
                    InstallerOutcome::Nothing
                );
            }
        }

        #[test]
        fn a_record_cleared_with_its_preset_is_never_restored() {
            let (_dir, root) = installed_root("ion Server (Fixture)");
            let restore = |outcome| {
                let mut scheduler = Scheduler::with(None);
                let restored = scheduler.run(InstallerOperation::Restore, INSTALLED_EXE, &root);
                assert_eq!(restored, outcome);
                assert_eq!(scheduler.calls, [""; 0]);
            };
            // Clearing stopped halfway: the definition goes first.
            let saved = root.local_data_dir().unwrap().join("autostart-task.xml");
            fs::remove_file(saved).unwrap();
            restore(InstallerOutcome::Failed);
            forget(&root).unwrap();
            restore(InstallerOutcome::Nothing);
        }

        #[test]
        fn ions_own_task_in_another_case_is_settled_and_owned_alike() {
            let (_dir, root) = installed_root("Ion Server (Fixture)");
            let sid = Scheduler::identity().sid;
            let read = |command: &str, arguments: &str| {
                let xml = xml(command, "p1", &sid).unwrap();
                let xml = xml.replace("--serve-preset &quot;p1&quot;", arguments);
                let name = Some("ion Server (Fixture)");
                record_with(&root, name, || Registered::Definition(xml)).unwrap()
            };
            let own = read(&INSTALLED_EXE.to_uppercase(), "--serve-preset \"p1\"");
            assert!(own.settled && own.other_task.is_none());
            // Other arguments contradict the record, and `owned` refuses them too.
            let changed = read(INSTALLED_EXE, "--serve-preset \"p1\" --extra");
            assert!(!changed.settled);
            assert_eq!(changed.defined_preset, None);
            assert!(changed
                .definition
                .unwrap()
                .contains("--serve-preset \"p1\" --extra"));
        }

        #[test]
        fn a_change_task_scheduler_refuses_is_reported() {
            let (_dir, root) = installed_root("ion Server (Fixture)");
            for operation in OPERATIONS {
                let state = if operation == InstallerOperation::Restore {
                    3
                } else {
                    4
                };
                let mut scheduler = Scheduler::with(Some(Scheduler::task(state)));
                scheduler.fails = true;
                assert_eq!(
                    scheduler.run(operation, INSTALLED_EXE, &root),
                    InstallerOutcome::Failed
                );
            }
        }

        #[test]
        fn the_installer_mode_takes_an_operation_and_an_executable_only() {
            let parse = |args: &[&str]| {
                let args: Vec<OsString> = args.iter().map(OsString::from).collect();
                installer_args(&args)
                    .map(|mode| mode.map(|(operation, exe)| (operation, exe.to_owned())))
            };
            assert_eq!(
                parse(&["--installer-task", "remove", INSTALLED_EXE]),
                Some(Some((InstallerOperation::Remove, INSTALLED_EXE.to_owned())))
            );
            // Another mode's arguments, and the desktop's none.
            assert_eq!(parse(&[]), None);
            assert_eq!(parse(&["--serve-preset", "p1"]), None);
            // Malformed: answered, so ion's window does not open.
            for args in [
                &["--installer-task"][..],
                &["--installer-task", "end"],
                &["--installer-task", "run", INSTALLED_EXE],
                &["--installer-task", "end", INSTALLED_EXE, "/tn"],
            ] {
                assert_eq!(parse(args), Some(None), "{args:?}");
            }
            assert_eq!(
                installer_dispatch(["--installer-task".into(), "run".into(), "x".into()]),
                Some(12)
            );
        }

        /// `hooks.nsh` runs one command. Its words, as Windows splits them, are
        /// what this mode reads, for each operation a hook asks for.
        #[test]
        fn the_installer_mode_answers_every_command_the_hooks_run() {
            let commands: Vec<&str> = hook_lines()
                .filter(|line| line.starts_with("nsExec::"))
                .map(|line| line.split('\'').nth(1).expect("a quoted command"))
                .collect();
            let [command] = commands[..] else {
                panic!("the hooks run {commands:?}");
            };
            let asked: BTreeSet<&str> = hook_lines()
                .filter_map(|line| line.strip_prefix("!insertmacro ION_TASK "))
                .map(|call| call.rsplit(' ').next().unwrap())
                .collect();
            let known = [
                ("end", InstallerOperation::End),
                ("remove", InstallerOperation::Remove),
                ("restore", InstallerOperation::Restore),
            ];
            assert_eq!(asked, known.map(|(word, _)| word).into());
            let folder = INSTALLED_EXE.strip_suffix(r"\ion-llm.exe").unwrap();
            for (word, operation) in known {
                let command = command
                    .replace("${EXE}", INSTALLED_EXE)
                    .replace("${OPERATION}", word)
                    .replace("$INSTDIR", folder)
                    .replace("${MAINBINARYNAME}", "ion-llm");
                let mut quoted = false;
                let mut words = command
                    .split(|c| {
                        quoted ^= c == '"';
                        c == ' ' && !quoted
                    })
                    .map(|word| OsString::from(word.trim_matches('"')));
                assert_eq!(words.next().unwrap(), INSTALLED_EXE);
                // Only read as arguments: running the mode asks the real task.
                assert_eq!(
                    installer_args(&words.collect::<Vec<_>>()),
                    Some(Some((operation, INSTALLED_EXE))),
                    "{command}"
                );
            }
        }

        #[test]
        fn the_installer_outcomes_are_the_exit_codes_the_hooks_read() {
            // The hooks name no code for Unread: they treat any other answer so.
            for (name, outcome) in [
                ("ION_TASK_CHANGED", InstallerOutcome::Changed),
                ("ION_TASK_NOTHING", InstallerOutcome::Nothing),
                ("ION_TASK_NOT_IONS", InstallerOutcome::NotIons),
                ("ION_TASK_FAILED", InstallerOutcome::Failed),
            ] {
                assert_eq!(hook_define(name), (outcome as i32).to_string(), "{name}");
            }
        }

        #[test]
        fn the_hooks_look_for_the_record_ion_reads() {
            let looked_for: BTreeSet<&str> = hook_lines()
                .filter_map(|line| line.strip_prefix("${If} ${FileExists} "))
                .map(|path| path.trim_matches('"'))
                .collect();
            assert_eq!(looked_for.len(), 1, "{looked_for:?}");
            let path = looked_for.first().unwrap();
            let file = path.strip_prefix(r"${ION_DATA_DIR}\").unwrap();
            let (_dir, root) = installed_root("ion Server (Fixture)");
            assert!(read_binding(&root).unwrap().is_some());
            fs::remove_file(data_dir(&root).unwrap().join(file)).unwrap();
            assert!(read_binding(&root).unwrap().is_none(), "ion reads {file}");
        }

        #[test]
        fn the_hooks_look_in_the_folder_ion_keeps_its_data_in() {
            // A run that denies known folders cannot look this one up.
            if std::env::var_os("ION_DENY_KNOWN_FOLDERS").is_some() {
                return;
            }
            // Resolved only: nothing in the user's own folder is touched.
            let local = std::env::var("LOCALAPPDATA").unwrap();
            let hooks = hook_define("ION_DATA_DIR").replace("$LOCALAPPDATA", &local);
            let ion = data_dir(&DataRoot::KnownFolders).unwrap();
            assert!(
                same_path(&hooks, &ion.to_string_lossy()),
                "the hooks look in {hooks}, ion in {}",
                ion.display()
            );
        }

        #[test]
        fn the_binding_read_finds_a_planted_binding_under_a_fixed_root() {
            let (dir, root) = crate::paths::root_tests::temp_root("root-task-binding");
            let state = AppState::with_data_root(crate::Extensions::none(), root);
            assert_eq!(bound_preset_id(&state.data_root).unwrap(), None);
            let local = state.data_root.local_data_dir().unwrap();
            fs::create_dir_all(&local).unwrap();
            let binding = Binding {
                task_name: "ion fixture".into(),
                preset_id: "preset-1".into(),
                preset_name: "Fixture".into(),
                exe_path: r"C:\ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            fs::write(
                local.join("autostart.json"),
                serde_json::to_vec_pretty(&binding).unwrap(),
            )
            .unwrap();
            assert_eq!(
                bound_preset_id(&state.data_root).unwrap().as_deref(),
                Some("preset-1")
            );
            assert_eq!(
                bound_launcher(&state.data_root).unwrap(),
                Some(("preset-1".into(), r"C:\ion\ion-llm.exe".into()))
            );
            assert_eq!(
                crate::paths::root_tests::files(dir.path()),
                ["local/autostart.json"]
            );
            // An existing install keeps a never-set recovery choice: nothing is written.
            tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(crate::commands::settings::record_new_install_recovery(
                    &state,
                ))
                .unwrap();
            assert_eq!(
                crate::paths::root_tests::files(dir.path()),
                ["local/autostart.json"]
            );
        }

        #[test]
        fn only_the_registry_proves_that_there_is_no_task() {
            // Reads the registry alone, for a name that is not there and for
            // the folder of Windows' own tasks.
            assert!(task_absent("ion no such task (fixture)"));
            assert!(!task_absent("Microsoft"));
            assert_eq!(registered(|| true, || panic!("asked")), Registered::Absent);
            for refused in [Ok(None), Err(internal_problem("timed out"))] {
                assert_eq!(registered(|| false, || refused), Registered::Unreadable);
            }
            assert_eq!(
                registered(|| false, || Ok(Some("<Task/>".into()))),
                Registered::Definition("<Task/>".into())
            );
        }

        #[test]
        fn the_record_says_when_it_was_written_for_another_task() {
            let (_dir, root) = crate::paths::root_tests::temp_root("root-task-renamed");
            let local = root.local_data_dir().unwrap();
            fs::create_dir_all(&local).unwrap();
            let binding = Binding {
                task_name: "Ion Server (Old)".into(),
                preset_id: "p1".into(),
                preset_name: "Fixture".into(),
                exe_path: r"C:\ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let bytes = serde_json::to_vec(&binding).unwrap();
            fs::write(local.join("autostart.json"), bytes).unwrap();
            let other = |name| {
                record_with(&root, name, || Registered::Absent)
                    .unwrap()
                    .other_task
            };
            assert_eq!(other(Some("ion Server (old)")), None);
            for name in [Some("ion Server (New)"), None] {
                assert_eq!(other(name).as_deref(), Some("Ion Server (Old)"));
            }
        }

        #[test]
        fn the_record_is_removed_last() {
            let (dir, root) = crate::paths::root_tests::temp_root("root-task-forget");
            let local = root.local_data_dir().unwrap();
            // A folder in the definition's place cannot be removed as a file.
            fs::create_dir_all(local.join("autostart-task.xml")).unwrap();
            fs::write(local.join("autostart.json"), b"{}").unwrap();
            assert!(forget(&root).is_err());
            assert!(local.join("autostart.json").is_file(), "the record stays");
            fs::remove_dir(local.join("autostart-task.xml")).unwrap();
            fs::write(local.join("autostart-task.xml"), b"x").unwrap();
            forget(&root).unwrap();
            assert!(crate::paths::root_tests::files(dir.path()).is_empty());
            forget(&root).unwrap();
        }

        #[test]
        fn the_record_names_the_presets_of_both_saved_files() {
            let (_dir, root) = crate::paths::root_tests::temp_root("root-task-record");
            let read = |registered: Option<&str>| {
                let found = registered.map_or(Registered::Absent, |id| {
                    let exe = r"C:\ion\ion-llm.exe";
                    Registered::Definition(super::super::xml(exe, id, "S-1-5-21-1").unwrap())
                });
                let record = record_with(&root, Some("ion fixture"), || found).unwrap();
                assert_eq!(record.definition.is_some(), registered.is_some());
                assert_eq!(record.defined_preset.as_deref(), registered);
                (record.presets, record.settled)
            };
            assert_eq!(read(None), (vec![], true));
            assert_eq!(read(Some("p1")), (vec![], false));
            let local = root.local_data_dir().unwrap();
            fs::create_dir_all(&local).unwrap();
            let definition = super::super::xml(r"C:\ion\ion-llm.exe", "p2", "S-1-5-21-1").unwrap();
            let saved = local.join("autostart-task.xml");
            fs::write(&saved, utf16_file(&definition)).unwrap();
            assert_eq!(read(None), (vec!["p2".to_owned()], false));
            let binding = |id: &str| Binding {
                task_name: "ion fixture".into(),
                preset_id: id.into(),
                preset_name: "Fixture".into(),
                exe_path: r"C:\ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            for (id, settled) in [("p1", false), ("p2", true)] {
                let bytes = serde_json::to_vec(&binding(id)).unwrap();
                fs::write(local.join("autostart.json"), bytes).unwrap();
                assert_eq!(
                    read(Some("p2")),
                    (vec![id.to_owned(), "p2".to_owned()], settled)
                );
            }
            // A definition that cannot be read contradicts the record.
            fs::write(&saved, b"not utf-16").unwrap();
            assert!(!read(Some("p2")).1);
        }

        #[test]
        fn the_status_carries_the_bound_preset_id_beside_its_name() {
            let binding = |task_name: &str| Binding {
                task_name: task_name.into(),
                preset_id: "preset-1".into(),
                preset_name: "Fixture".into(),
                exe_path: r"C:\ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let identity = Identity {
                username: "fixture".into(),
                sid: "S-1-5-21-1-2-3-1001".into(),
            };
            let info = TaskInfo {
                exists: true,
                ..TaskInfo::default()
            };
            let status = |binding: Option<Binding>| {
                serde_json::to_value(make_status(
                    "ion Server (fixture)".into(),
                    &info,
                    binding,
                    &identity,
                ))
                .unwrap()
            };
            let bound = status(Some(binding("ion Server (fixture)")));
            assert_eq!(bound["bound_preset_id"], "preset-1");
            assert_eq!(bound["bound_preset_name"], "Fixture");
            // A binding written for another task binds neither.
            let other = status(Some(binding("ion Server (other)")));
            assert!(other["bound_preset_id"].is_null() && other["bound_preset_name"].is_null());
            let none = status(None);
            assert!(none["bound_preset_id"].is_null() && none.get("bound_preset_id").is_some());
        }

        #[test]
        fn the_status_names_a_task_that_is_not_ions_and_one_that_is_gone() {
            let (_dir, root) = installed_root("ion Server (Fixture)");
            let status = |info: &TaskInfo, recorded: bool| {
                let binding = read_binding(&root).unwrap().filter(|_| recorded);
                let name = "ion Server (Fixture)".to_owned();
                serde_json::to_value(make_status(name, info, binding, &Scheduler::identity()))
                    .unwrap()
            };
            let own = status(&Scheduler::task(4), true);
            assert!(own["installed"] == true && own["task_running"] == true);
            assert!(own["problem"].is_null());
            // Somebody changed the task, or it was there without a record.
            let changed = TaskInfo {
                command: r"C:\Tools\other.exe".into(),
                last_result: Some(1),
                ..Scheduler::task(3)
            };
            for stranger in [status(&changed, true), status(&Scheduler::task(4), false)] {
                assert_eq!(stranger["problem"], "not_ions");
                assert_eq!(stranger["label"], "ion Server (Fixture)");
                assert!(stranger["installed"] == false && stranger["task_running"] == false);
                assert!(stranger["failed_exit_code"].is_null());
            }
            let gone = status(&TaskInfo::default(), true);
            assert_eq!(gone["problem"], "missing");
            assert!(gone["installed"] == false && gone["bound_preset_id"] == "p1");
            let never = status(&TaskInfo::default(), false);
            assert!(never["installed"] == false && never["problem"].is_null());
        }

        #[test]
        fn native_restarts_reads_the_saved_utf16_task_xml() {
            let (_dir, root) = crate::paths::root_tests::temp_root("root-task-restarts");
            let state = AppState::with_data_root(crate::Extensions::none(), root);
            let root = &state.data_root;
            assert!(!native_restarts(root));
            let local = root.local_data_dir().unwrap();
            fs::create_dir_all(&local).unwrap();
            let path = local.join("autostart-task.xml");
            let v010 = "<Task><Settings><RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure></Settings></Task>";
            fs::write(&path, super::super::utf16_file(v010)).unwrap();
            assert!(native_restarts(root));
            assert!(crate::commands::settings::autostart_native_restarts(root));
            let current = super::super::xml(r"C:\ion\ion-llm.exe", "p1", "S-1-5-21-1").unwrap();
            fs::write(&path, super::super::utf16_file(&current)).unwrap();
            assert!(!native_restarts(root));
            fs::write(&path, v010.as_bytes()).unwrap();
            assert!(!native_restarts(root), "UTF-8 without a BOM is unreadable");
            let mut odd = super::super::utf16_file(v010);
            odd.pop();
            fs::write(&path, odd).unwrap();
            assert!(!native_restarts(root));
        }

        #[test]
        fn native_account_principals_resolve_to_sid_without_accepting_another_user() {
            // Exercise the exact production resolver against Windows identity
            // translation, without reading or mutating any scheduled task.
            let script = format!(
                r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); $ErrorActionPreference='Stop';
{PRINCIPAL_SID_SCRIPT}
$current=[Security.Principal.WindowsIdentity]::GetCurrent();
$account=$current.User.Translate([Security.Principal.NTAccount]).Value;
$other='S-1-5-18'; if ($current.User.Value -eq $other) {{ $other='S-1-5-19' }}
$otherAccount=[Security.Principal.SecurityIdentifier]::new($other).Translate([Security.Principal.NTAccount]).Value;
$unknownRejected=$false; try {{ $null=Resolve-IonPrincipalSid ('ion-NoSuchPrincipal-' + [Guid]::NewGuid().ToString('N')) }} catch {{ $unknownRejected=$true }}
$emptyRejected=$false; try {{ $null=Resolve-IonPrincipalSid '' }} catch {{ $emptyRejected=$true }}
$badSidRejected=$false; try {{ $null=Resolve-IonPrincipalSid 'S-1-invalid' }} catch {{ $badSidRejected=$true }}
@{{current_sid=$current.User.Value;account_sid=(Resolve-IonPrincipalSid $account);bare_sid=(Resolve-IonPrincipalSid ($account.Split('\')[-1]));sid=(Resolve-IonPrincipalSid $current.User.Value);other_sid=(Resolve-IonPrincipalSid $otherAccount);unknown_rejected=$unknownRejected;empty_rejected=$emptyRejected;bad_sid_rejected=$badSidRejected}}|ConvertTo-Json -Compress
"#
            );
            #[derive(Deserialize)]
            struct Resolved {
                current_sid: String,
                account_sid: String,
                bare_sid: String,
                sid: String,
                other_sid: String,
                unknown_rejected: bool,
                empty_rejected: bool,
                bad_sid_rejected: bool,
            }
            let resolved: Resolved = serde_json::from_slice(
                &powershell(&script).expect("native principal fixture failed"),
            )
            .expect("invalid native principal fixture response");
            assert!(resolved.account_sid == resolved.current_sid);
            assert!(resolved.bare_sid == resolved.current_sid);
            assert!(resolved.sid == resolved.current_sid);
            assert!(
                resolved.unknown_rejected && resolved.empty_rejected && resolved.bad_sid_rejected
            );
            let identity = Identity {
                username: "Fixture".into(),
                sid: resolved.current_sid,
            };
            let binding = Binding {
                task_name: task_name(&identity.username).unwrap(),
                preset_id: "p1".into(),
                preset_name: "Test".into(),
                exe_path: r"C:\Apps\ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let mut info = TaskInfo {
                exists: true,
                state: 4,
                command: binding.exe_path.clone(),
                arguments: launcher_arguments("p1").unwrap(),
                user_id: resolved.account_sid,
                action_count: 1,
                engine_pids: None,
                last_result: None,
                xml: String::new(),
                name: String::new(),
            };
            assert!(owned(&info, &binding, &identity));
            info.user_id = resolved.other_sid;
            assert!(!owned(&info, &binding, &identity));
        }

        #[test]
        fn an_action_without_arguments_is_read_and_is_not_ions() {
            // The production fragment against a stand-in `$actions`; no
            // scheduled task is read. Task Scheduler gives null for what an
            // action does not have.
            let read = |action: &str| -> IonResult<TaskInfo> {
                let output = powershell(&format!(
                    r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); $ErrorActionPreference='Stop';
$actions=New-Object psobject -Property @{{Count=1}}; $actions|Add-Member ScriptMethod Item {{ param($index) [pscustomobject]@{{Type=0;{action}}} }};
{ACTION_SCRIPT}
@{{exists=$true;state=3;command=$command;arguments=$arguments;user_id='S-1-5-21-1-2-3-1001';action_count=1}}|ConvertTo-Json -Compress
"#
                ))?;
                serde_json::from_slice(&output)
                    .map_err(|_| internal_problem("invalid Task Scheduler response"))
            };
            let (_dir, root) = installed_root("ion Server (Fixture)");
            let binding = read_binding(&root).unwrap().unwrap();
            let ions = |info: &TaskInfo| owned(info, &binding, &Scheduler::identity());
            let path = INSTALLED_EXE.replace('\'', "''");
            let own = read(&format!(r#"Path='{path}';Arguments='--serve-preset "p1"'"#)).unwrap();
            assert!(ions(&own));
            let bare = read(&format!("Path='{path}';Arguments=$null")).unwrap();
            assert!(bare.arguments.is_empty() && !ions(&bare));
            let empty = read("Path=$null;Arguments=$null").unwrap();
            assert!(empty.command.is_empty() && !ions(&empty));
        }

        #[test]
        fn paths_compare_as_windows_does_for_every_letter() {
            assert!(same_path(
                r"C:\Users\JOSÉ Ñandú\Žlutý\ion",
                r"c:/users/josé ñANDÚ/žLUTÝ/ION"
            ));
            assert!(same_path(r"C:\Пользователи\ion", r"C:\ПОЛЬЗОВАТЕЛИ\ion"));
            // Other letters, and spellings Windows keeps apart.
            assert!(!same_path(r"C:\José\ion", r"C:\Jose\ion"));
            assert!(!same_path(r"C:\Straße\ion", r"C:\STRASSE\ion"));
            assert!(!same_path(r"C:\ion", r"C:\ion\"));
        }

        /// The definition v0.2.0 saved, and v0.1.0 with its two differences,
        /// written out here so a change to `xml` cannot change them too.
        fn released_definition(v010: bool) -> String {
            let (brand, restart) = if v010 {
                ("Ion", "    <RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure>\n")
            } else {
                ("ion", "")
            };
            format!(
                r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{brand} per-user model server</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>S-1-5-21-1-2-3-1001</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>S-1-5-21-1-2-3-1001</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate><StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable><AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled><ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
{restart}  </Settings>
  <Actions Context="Author"><Exec><Command>C:\Users\O&apos;Neil &amp; Co\AppData\Local\ion\ion-llm.exe</Command><Arguments>--serve-preset &quot;p1&quot;</Arguments></Exec></Actions>
</Task>
"#
            )
        }

        #[test]
        fn a_task_that_runs_as_a_group_reads_as_nobodys_and_an_unknown_user_as_unread() {
            // The production fragment against a stand-in `$definition`; no
            // scheduled task is read.
            let read = |user: &str| {
                powershell(&format!(
                    r#"$ErrorActionPreference='Stop';
{PRINCIPAL_SID_SCRIPT}
$definition=[pscustomobject]@{{Principal=[pscustomobject]@{{UserId={user}}}}};
{PRINCIPAL_SCRIPT}
[Console]::Out.Write("[$principalSid]")
"#
                ))
                .map(|bytes| String::from_utf8(bytes).unwrap())
            };
            assert_eq!(read("$null").unwrap(), "[]");
            assert_eq!(read("''").unwrap(), "[]");
            assert_eq!(read("'S-1-5-18'").unwrap(), "[S-1-5-18]");
            assert!(read("'ion-no-such-user-fixture'").is_err());
        }

        #[test]
        fn a_failed_last_run_is_read_from_the_scheduler_answer() {
            let info = |json: &str| serde_json::from_str::<TaskInfo>(json).unwrap();
            // Ready (3) after the launcher exited 1: recovery used up, or off.
            assert_eq!(
                failed_run(&info(r#"{"exists":true,"state":3,"last_result":1}"#)),
                Some(1)
            );
            assert_eq!(
                failed_run(&info(r#"{"exists":true,"state":3,"last_result":6}"#)),
                Some(6)
            );
            // A normal stop, never run (0x41303), terminated by /end (0x41306).
            for last in [0, 267011, 267014] {
                let json = format!(r#"{{"exists":true,"state":3,"last_result":{last}}}"#);
                assert_eq!(failed_run(&info(&json)), None, "{last}");
            }
            // Queued or running: the last run is not the current state.
            assert_eq!(
                failed_run(&info(r#"{"exists":true,"state":4,"last_result":1}"#)),
                None
            );
            assert_eq!(
                failed_run(&info(r#"{"exists":true,"state":2,"last_result":1}"#)),
                None
            );
            // An older answer without the field, and no task.
            assert_eq!(failed_run(&info(r#"{"exists":true,"state":3}"#)), None);
            assert_eq!(failed_run(&info(r#"{"exists":false}"#)), None);
        }

        #[test]
        fn ownership_requires_exact_command_arguments_and_current_user() {
            let identity = Identity {
                username: "Fixture".into(),
                sid: "S-1-5-21-1-2-3-1001".into(),
            };
            let binding = Binding {
                task_name: task_name(&identity.username).unwrap(),
                preset_id: "p1".into(),
                preset_name: "Test".into(),
                exe_path: r"C:\Apps\ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let mut info = TaskInfo {
                exists: true,
                state: 4,
                command: binding.exe_path.clone(),
                arguments: launcher_arguments("p1").unwrap(),
                user_id: identity.sid.clone(),
                action_count: 1,
                engine_pids: None,
                last_result: None,
                xml: String::new(),
                name: String::new(),
            };
            assert!(owned(&info, &binding, &identity));
            info.arguments.push_str(" --unexpected");
            assert!(!owned(&info, &binding, &identity));
            info.arguments = launcher_arguments("p1").unwrap();
            info.command = r"C:\Other\ion-llm.exe".into();
            assert!(!owned(&info, &binding, &identity));
            info.command = binding.exe_path.clone();
            info.user_id = "S-1-5-18".into();
            assert!(!owned(&info, &binding, &identity));
        }

        /// v0.1.0 registered and recorded "Ion Server (<user>)". Task
        /// Scheduler names are not case-sensitive, so that is the task named
        /// "ion Server (<user>)": its binding still owns it, so status, Stop
        /// task, Remove, re-bind and the sign-in server check all find it.
        #[test]
        fn a_v0_1_0_task_named_ion_with_a_capital_is_still_owned() {
            let identity = Identity {
                username: "Fixture User".into(),
                sid: "S-1-5-21-1-2-3-1001".into(),
            };
            let v010 = Binding {
                task_name: "Ion Server (Fixture User)".into(),
                preset_id: "p1".into(),
                preset_name: "Test".into(),
                exe_path: r"C:\Users\Fixture User\AppData\Local\Ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            assert_ne!(task_name(&identity.username).unwrap(), v010.task_name);
            let info = TaskInfo {
                exists: true,
                state: 4,
                // The upgrade kept the install folder; NTFS ignores its case.
                command: r"C:\Users\Fixture User\AppData\Local\ion\ion-llm.exe".into(),
                arguments: launcher_arguments("p1").unwrap(),
                user_id: identity.sid.clone(),
                action_count: 1,
                engine_pids: Some(vec![30]),
                ..TaskInfo::default()
            };
            assert!(owned(&info, &v010, &identity), "found and owned");
            assert_eq!(
                task_engine(&info, Some(&v010), &identity).ok(),
                Some(Some(30)),
                "its running launcher is the sign-in server"
            );
            let status = serde_json::to_value(make_status(
                task_name(&identity.username).unwrap(),
                &info,
                Some(v010.clone()),
                &identity,
            ))
            .unwrap();
            assert_eq!(status["label"], "ion Server (Fixture User)");
            assert_eq!(status["bound_preset_id"], "p1");
            assert_eq!(status["bound_preset_name"], "Test");
            assert!(status["installed"] == true && status["problem"].is_null());
            // Stop task, Remove and re-bind act on an owned task; a running
            // one is stopped before a re-bind.
            let stopped = TaskInfo { state: 3, ..info };
            assert!(owned(&stopped, &v010, &identity));
            assert_eq!(
                super::super::binding_change(
                    true,
                    owned(&stopped, &v010, &identity),
                    stopped.state,
                    true
                )
                .ok(),
                Some(super::super::BindingChange::Write)
            );
            // Another user's task is still not this binding's.
            let other = Binding {
                task_name: "Ion Server (Other User)".into(),
                ..v010
            };
            assert!(!owned(&stopped, &other, &identity));
        }

        #[test]
        fn the_task_engine_is_the_single_running_instance_of_ions_own_task() {
            let identity = Identity {
                username: "Fixture".into(),
                sid: "S-1-5-21-1-2-3-1001".into(),
            };
            let binding = Binding {
                task_name: task_name(&identity.username).unwrap(),
                preset_id: "p1".into(),
                preset_name: "Test".into(),
                exe_path: r"C:\Apps\ion\ion-llm.exe".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let running = |engine_pids: Option<Vec<u32>>| TaskInfo {
                exists: true,
                state: 4,
                command: binding.exe_path.clone(),
                arguments: launcher_arguments("p1").unwrap(),
                user_id: identity.sid.clone(),
                action_count: 1,
                engine_pids,
                ..TaskInfo::default()
            };
            assert_eq!(
                task_engine(&running(Some(vec![30])), Some(&binding), &identity).ok(),
                Some(Some(30)),
                "the one running instance's process"
            );
            assert_eq!(
                task_engine(&running(Some(vec![30, 31])), Some(&binding), &identity).ok(),
                Some(None),
                "more than one instance"
            );
            assert_eq!(
                task_engine(&running(Some(Vec::new())), Some(&binding), &identity).ok(),
                Some(None),
                "no instance"
            );
            assert_eq!(
                task_engine(&running(Some(vec![0])), Some(&binding), &identity).ok(),
                Some(None),
                "an instance with no process id"
            );
            assert!(
                task_engine(&running(None), Some(&binding), &identity).is_err(),
                "a running task whose instances could not be read is unread, never not running"
            );
            assert_eq!(
                task_engine(
                    &TaskInfo {
                        state: 3,
                        ..running(Some(vec![30]))
                    },
                    Some(&binding),
                    &identity
                )
                .ok(),
                Some(None),
                "ready, not running"
            );
            let mut changed = running(Some(vec![30]));
            changed.arguments.push_str(" --unexpected");
            assert_eq!(
                task_engine(&changed, Some(&binding), &identity).ok(),
                Some(None),
                "a task whose action ion did not register"
            );
            assert_eq!(
                task_engine(&running(Some(vec![30])), None, &identity).ok(),
                Some(None),
                "no binding"
            );
        }

        #[test]
        fn a_task_reading_lists_its_instances_and_defaults_to_none() {
            let none: TaskInfo =
                serde_json::from_str(r#"{"exists":true,"state":3,"engine_pids":[]}"#).unwrap();
            assert_eq!(
                none.engine_pids,
                Some(Vec::new()),
                "a task with no running instance reads an empty list"
            );
            let unread: TaskInfo =
                serde_json::from_str(r#"{"exists":true,"state":4,"engine_pids":null}"#).unwrap();
            assert_eq!(
                unread.engine_pids, None,
                "instances that could not be read stay unread, never empty"
            );
            let absent: TaskInfo = serde_json::from_str(r#"{"exists":false}"#).unwrap();
            assert_eq!(
                absent.engine_pids, None,
                "a reading without instances, or a task that does not exist, has none read"
            );
            let one: TaskInfo =
                serde_json::from_str(r#"{"exists":true,"state":4,"engine_pids":[30]}"#).unwrap();
            assert_eq!(one.engine_pids, Some(vec![30]));
            // The name Task Scheduler holds the task under is read as it is, case and all.
            let v010: TaskInfo =
                serde_json::from_str(r#"{"exists":true,"state":3,"name":"Ion Server (u)"}"#)
                    .unwrap();
            assert_eq!(v010.name, "Ion Server (u)");
            assert_eq!(absent.name, "");
        }

        #[test]
        fn the_instance_fragment_reads_what_windows_powershell_emits() {
            // Runs the production fragment against a stand-in `$task` whose
            // GetInstances returns `instances`; no scheduled task is read.
            let read = |state: u32, instances: &str| -> TaskInfo {
                let script = format!(
                    r#"[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); $ErrorActionPreference='Stop';
$task=New-Object psobject; $task|Add-Member ScriptMethod GetInstances {{ param($flags) {instances} }};
$state={state}; $enginePids=$null;
{INSTANCES_SCRIPT}
@{{exists=$true;state=$state;engine_pids=$enginePids}}|ConvertTo-Json -Compress
"#
                );
                serde_json::from_slice(
                    &powershell(&script).expect("native instance fixture failed"),
                )
                .expect("invalid native instance fixture response")
            };
            let one = "@([pscustomobject]@{EnginePID=30})";
            assert_eq!(
                read(4, one).engine_pids,
                Some(vec![30]),
                "one instance is a list of one, never a bare number"
            );
            assert_eq!(
                read(
                    4,
                    "@([pscustomobject]@{EnginePID=30},[pscustomobject]@{EnginePID=31})"
                )
                .engine_pids,
                Some(vec![30, 31])
            );
            assert_eq!(
                read(4, "@()").engine_pids,
                Some(Vec::new()),
                "no instance is an empty list, never null"
            );
            assert_eq!(
                read(4, "@($null)").engine_pids,
                Some(Vec::new()),
                "a null instance is skipped"
            );
            assert_eq!(
                read(4, "throw 'unreadable'").engine_pids,
                None,
                "a failed read is unread, never an empty list"
            );
            assert_eq!(
                read(3, one).engine_pids,
                Some(Vec::new()),
                "a task that is not running has no instance read"
            );
        }

        /// ion up to 0.3.1 asked Windows PowerShell for the identity, with this
        /// script. Tasks on users' PCs carry the name it gave, so ion's own read
        /// must give the same one, whatever USERNAME holds.
        #[test]
        fn the_identity_is_the_one_windows_powershell_gave() {
            use std::os::windows::ffi::OsStringExt;
            const SCRIPT: &str = "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); $ErrorActionPreference='Stop'; $i=[Security.Principal.WindowsIdentity]::GetCurrent(); @{username=$env:USERNAME;sid=$i.User.Value}|ConvertTo-Json -Compress";
            #[derive(Deserialize)]
            struct Answer {
                username: Option<String>,
                sid: String,
            }
            let shell = crate::process::system32("WindowsPowerShell/v1.0/powershell.exe").unwrap();
            let own = std::env::var_os("USERNAME");
            let kept = identity().unwrap();
            let read = read_identity(own.clone()).unwrap();
            assert!(kept.username == read.username && kept.sid == read.sid);
            let half_a_pair = OsString::from_wide(&[0x61, 0xD800, 0x62]);
            for (case, username, accepted) in [
                ("this process's own", own, true),
                ("mixed case", Some("mIxEd CaSe".into()), true),
                (
                    "letters beyond ASCII",
                    Some("J\u{f6}rg \u{5c71}\u{7530} \u{1f600}".into()),
                    true,
                ),
                (
                    "signs a shell or XML reads",
                    Some("O'Neil & $x `n \"q\" <a>".into()),
                    true,
                ),
                ("a computer account", Some("FIXTURE$".into()), true),
                ("a domain", Some("DOMAIN\\user".into()), false),
                ("no valid UTF-16", Some(half_a_pair), true),
                ("not set", None, false),
            ] {
                let mut command = Command::new(&shell);
                command.args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    SCRIPT,
                ]);
                match &username {
                    Some(username) => command.env("USERNAME", username),
                    None => command.env_remove("USERNAME"),
                };
                let output = crate::commands::system::run_with_timeout(
                    &mut command,
                    Duration::from_secs(60),
                )
                .unwrap()
                .expect("Windows PowerShell did not answer");
                assert!(output.status.success(), "{case}");
                let answer: Answer = serde_json::from_slice(&output.stdout).expect(case);
                let expected = answer
                    .username
                    .filter(|username| task_name(username).is_ok());
                assert_eq!(expected.is_some(), accepted, "{case}: PowerShell's name");
                // No value is printed: the first case is the real account.
                match (read_identity(username), expected) {
                    (Ok(read), Some(expected)) => {
                        assert!(read.username == expected, "{case}: another name");
                        assert!(read.sid == answer.sid, "{case}: another SID");
                    }
                    (Err(_), None) => {}
                    (read, _) => panic!("{case}: read {}", read.is_ok()),
                }
            }
        }

        #[test]
        fn only_an_identity_that_was_read_is_kept() {
            let cell = OnceLock::new();
            assert_eq!(
                kept_identity(&cell, || Err("not read".into()))
                    .err()
                    .as_deref(),
                Some("not read")
            );
            assert!(
                cell.get().is_none(),
                "a failed read is not kept, so the next call reads again"
            );
            let fixture = || {
                Ok(Identity {
                    username: "Fixture".into(),
                    sid: "S-1-5-21-1-2-3-1001".into(),
                })
            };
            assert_eq!(
                kept_identity(&cell, fixture).unwrap().sid,
                "S-1-5-21-1-2-3-1001"
            );
            let unread =
                || -> Result<Identity, String> { panic!("a kept identity is not read again") };
            assert_eq!(kept_identity(&cell, unread).unwrap().username, "Fixture");
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fr10_lifecycle_stop_timeout_is_conflict() {
        let error = super::stop_in_order(|| Ok(false), |_| Ok(false), || Ok(())).unwrap_err();
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], "conflict");
        assert_eq!(value["error"]["retryable"], true);
    }

    use super::*;

    /// The lines of the installer's hooks, trimmed, without the comments.
    pub(super) fn hook_lines() -> impl Iterator<Item = &'static str> {
        include_str!("../../../src-tauri/windows/hooks.nsh")
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with(';'))
    }

    /// What the installer's hooks define `name` as, without its quotes.
    pub(super) fn hook_define(name: &str) -> &'static str {
        let values: Vec<&str> = hook_lines()
            .filter_map(|line| line.strip_prefix("!define ")?.split_once(' '))
            .filter(|(defined, _)| *defined == name)
            .map(|(_, value)| value.trim_matches('"'))
            .collect();
        let [value] = values[..] else {
            panic!("the hooks define {name} as {values:?}");
        };
        value
    }

    // The hidden mode runs two tools, a query and a change; the hooks leave
    // room for a third.
    #[test]
    fn the_installer_hooks_outwait_the_tools_the_hidden_mode_runs() {
        let waits: u128 = hook_define("ION_TASK_TIMEOUT").parse().unwrap();
        assert!(waits > 3 * TOOL_TIMEOUT.as_millis(), "{waits} ms");
    }

    #[test]
    fn the_installer_hooks_name_the_task_as_ion_does() {
        let names: Vec<String> = hook_lines()
            .filter_map(|line| line.strip_prefix("StrCpy $R1 "))
            .map(|name| name.trim_matches('"').replace("$R1", "Fixture User"))
            .collect();
        assert_eq!(names, [task_name("Fixture User").unwrap()]);
    }

    #[test]
    fn a_record_is_taken_at_its_word_only_when_nothing_contradicts_it() {
        let arguments = |id: &str| launcher_arguments(id).unwrap();
        let definition = xml(r"C:\ion & co\ion-llm.exe", "p1", "S-1-5-21-1").unwrap();
        assert_eq!(arguments_in_xml(&definition), Some(arguments("p1")));
        assert_eq!(arguments_in_xml("<Exec><Command>x</Command></Exec>"), None);

        let definition = |id: &str| {
            Registered::Definition(xml(r"C:\ion & co\ion-llm.exe", id, "S-1-5-21-1").unwrap())
        };
        let settled = |recorded: Option<&str>, saved: Option<&str>, registered: Option<&str>| {
            let registered = registered.map_or(Registered::Absent, definition);
            record_settled(recorded, saved.map(arguments).as_deref(), &registered)
        };
        assert!(settled(None, None, None));
        assert!(settled(Some("p1"), Some("p1"), Some("p1")));
        for (recorded, saved, registered) in [
            // A task or a definition without a record.
            (None, None, Some("p1")),
            (None, Some("p1"), None),
            // One that names another preset than the record.
            (Some("p1"), Some("p1"), Some("p2")),
            (Some("p1"), Some("p2"), Some("p1")),
            // A record without its task or its definition.
            (Some("p1"), Some("p1"), None),
            (Some("p1"), None, Some("p1")),
        ] {
            assert!(
                !settled(recorded, saved, registered),
                "{recorded:?} {saved:?} {registered:?}"
            );
        }
        // A task that could not be read, or with a second action, agrees with nothing.
        assert!(!record_settled(None, None, &Registered::Unreadable));
        let Registered::Definition(one) = definition("p1") else {
            unreachable!()
        };
        let second = "<Exec id=\"b\"><Command>x</Command></Exec></Actions>";
        let two = Registered::Definition(one.replace("</Actions>", second));
        assert!(!record_settled(Some("p1"), Some(&arguments("p1")), &two));
    }

    #[test]
    fn a_rebind_never_registers_a_task_that_is_not_there() {
        // A binding file can outlive its task (deleted in Task Scheduler,
        // or an uninstall that kept autostart.json): a re-bind changes nothing.
        assert_eq!(
            binding_change(false, false, 0, true).unwrap(),
            BindingChange::NotInstalled
        );
        // Install creates the task when it is missing.
        assert_eq!(
            binding_change(false, false, 0, false).unwrap(),
            BindingChange::Write
        );
        // An owned, idle task is rewritten either way.
        for must_exist in [false, true] {
            assert_eq!(
                binding_change(true, true, 3, must_exist).unwrap(),
                BindingChange::Write
            );
        }
        // An unowned task, and an owned one that is queued or running, are refused.
        for must_exist in [false, true] {
            assert!(binding_change(true, false, 3, must_exist).is_err());
            for state in [2, 4] {
                let error = binding_change(true, true, state, must_exist).unwrap_err();
                assert!(error.detail().contains("Stop task"), "{}", error.detail());
            }
        }
    }

    /// What `write_task` asked of Task Scheduler, in order.
    fn written(
        registered: Option<&str>,
        create_fails: bool,
        restore_fails: bool,
    ) -> (IonResult<bool>, Vec<String>) {
        let calls = std::cell::RefCell::new(Vec::new());
        let result = write_task(
            registered,
            "ion Server (u)",
            |name| {
                calls.borrow_mut().push(format!("delete {name}"));
                Ok(())
            },
            |name| {
                calls.borrow_mut().push(format!("create {name}"));
                if create_fails {
                    Err(IonError::internal("create failed".into()))
                } else {
                    Ok(())
                }
            },
            |name| {
                calls.borrow_mut().push(format!("restore {name}"));
                if restore_fails {
                    Err(IonError::internal("restore failed".into()))
                } else {
                    Ok(())
                }
            },
        );
        (result, calls.into_inner())
    }

    #[test]
    fn a_task_registered_under_another_case_is_created_again_under_todays_name() {
        // v0.1.0 registered "Ion Server (u)": /create /f would keep that name, so it is deleted and
        // created again, and Task Scheduler then shows "ion Server (u)".
        let (result, calls) = written(Some("Ion Server (u)"), false, false);
        assert!(result.unwrap(), "the task was renamed");
        assert_eq!(calls, ["delete Ion Server (u)", "create ion Server (u)"]);
        // A task already under today's name, or none, is written in place, as before.
        for registered in [Some("ion Server (u)"), None] {
            let (result, calls) = written(registered, false, false);
            assert!(!result.unwrap());
            assert_eq!(calls, ["create ion Server (u)"]);
        }
    }

    #[test]
    fn a_failed_create_after_the_delete_restores_the_saved_definition() {
        let (result, calls) = written(Some("Ion Server (u)"), true, false);
        assert_eq!(result.unwrap_err().detail(), "create failed");
        assert_eq!(
            calls,
            [
                "delete Ion Server (u)",
                "create ion Server (u)",
                "restore Ion Server (u)"
            ]
        );
        // When the restore fails too, the error says the task is gone.
        let (result, _) = written(Some("Ion Server (u)"), true, true);
        assert!(
            result
                .unwrap_err()
                .detail()
                .contains("could not be restored"),
            "the error names the lost task"
        );
        // A failed in-place write deletes and restores nothing.
        let (result, calls) = written(Some("ion Server (u)"), true, false);
        assert!(result.is_err());
        assert_eq!(calls, ["create ion Server (u)"]);
    }

    #[test]
    fn task_xml_has_all_logon_lifetime_settings_and_no_model_arguments() {
        let text = xml(
            r"C:\Program Files\ion & Tools\ion-llm.exe",
            "p1",
            "S-1-5-21-1-2-3-1001",
        )
        .unwrap();
        for item in [
            "<LogonTrigger>",
            "<LogonType>InteractiveToken</LogonType>",
            "<RunLevel>LeastPrivilege</RunLevel>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
        ] {
            assert!(text.contains(item), "{item}");
        }
        assert!(text.contains("ion &amp; Tools"));
        assert!(text.contains("--serve-preset &quot;p1&quot;"));
        assert!(!text.contains("--model"));
        assert!(!text.contains("--api-key"));
        assert_eq!(text.matches("S-1-5-21-1-2-3-1001").count(), 2);
        let bytes = utf16_file(&text);
        assert_eq!(&bytes[..2], &[0xff, 0xfe]);
        let decoded = String::from_utf16(
            &bytes[2..]
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(decoded, text);
    }
    #[test]
    fn task_xml_leaves_restarts_to_the_launcher() {
        let xml = xml("C:\\ion\\ion-llm.exe", "preset-1", "S-1-5-21-1").unwrap();
        assert!(!xml.contains("RestartOnFailure"));
        assert!(xml.contains("<LogonTrigger>") && xml.contains("IgnoreNew"));
        assert!(!native_restart_in_xml(&xml));
        assert!(native_restart_in_xml(
            "<RestartOnFailure><Interval>PT1M</Interval><Count>3</Count></RestartOnFailure>"
        ));
    }
    #[test]
    fn task_fields_are_data_and_windows_quotes_cover_trailing_slashes() {
        assert_eq!(
            task_name("Fixture User").unwrap(),
            "ion Server (Fixture User)"
        );
        assert!(same_task_name(
            "Ion Server (Fixture User)",
            "ion Server (Fixture User)"
        ));
        assert!(!same_task_name(
            "ion Server (Fixture User)",
            "ion Server (Other User)"
        ));
        assert!(task_name("wrong\\user").is_err());
        assert!(task_name("").is_err());
        assert_eq!(quote_argument("p\"x\\"), "\"p\\\"x\\\\\"");
        let text = xml("C:\\a<b>\"'&\\ion-llm.exe", "p<&\"x", "S-1-5-21-1").unwrap();
        assert!(text.contains("&lt;b&gt;&quot;&apos;&amp;"));
        assert!(text.contains("p&lt;&amp;\\&quot;x"));
        assert!(xml("C:\\ion-llm.exe\n", "p1", "S-1-5-21-1").is_err());
        assert!(xml("C:\\ion-llm.exe", "p1", "bad-sid").is_err());
    }
    fn stop_with(
        signal: IonResult<bool>,
        stops: &[bool],
        end: IonResult<()>,
    ) -> (IonResult<StopPath>, Vec<std::time::Duration>, bool) {
        let (mut waits, mut ended, mut answers) = (Vec::new(), false, stops.iter().copied());
        let path = stop_in_order(
            || signal,
            |d| {
                waits.push(d);
                Ok(answers.next().unwrap_or(false))
            },
            || {
                ended = true;
                end
            },
        );
        (path, waits, ended)
    }
    const S12: std::time::Duration = std::time::Duration::from_secs(12);
    const S5: std::time::Duration = std::time::Duration::from_secs(5);
    #[test]
    fn stop_asks_the_launcher_first_and_never_ends_a_task_that_stopped() {
        assert_eq!((GRACEFUL_STOP_WAIT, END_WAIT), (S12, S5));
        let (path, waits, ended) = stop_with(Ok(true), &[true], Ok(()));
        assert_eq!(path.unwrap(), StopPath::Graceful);
        assert_eq!(waits, [S12]);
        assert!(!ended);
    }
    #[test]
    fn a_launcher_that_does_not_stop_in_twelve_seconds_is_ended() {
        let (path, waits, ended) = stop_with(Ok(true), &[false, true], Ok(()));
        assert_eq!(path.unwrap(), StopPath::Ended);
        assert_eq!(waits, [S12, S5]);
        assert!(ended);
    }
    #[test]
    fn no_event_or_a_failed_signal_ends_the_task_at_once() {
        for signal in [Ok(false), Err(internal_problem("x"))] {
            let (path, waits, ended) = stop_with(signal, &[true], Ok(()));
            assert_eq!(path.unwrap(), StopPath::Ended);
            assert_eq!(waits, [S5]);
            assert!(ended);
        }
    }
    #[test]
    fn an_ownership_change_while_waiting_is_an_error_and_ends_nothing() {
        let mut ended = false;
        let path = stop_in_order(
            || Ok(true),
            |_| {
                Err(IonError::conflict("Windows auto-start: the task ownership changed while stopping; inspect Task Scheduler before retrying.".into()))
            },
            || {
                ended = true;
                Ok(())
            },
        );
        assert!(path.unwrap_err().to_string().contains("ownership changed"));
        assert!(!ended);
    }
    #[test]
    fn a_failed_end_or_a_task_that_never_stops_keeps_todays_errors() {
        let (path, waits, _) = stop_with(
            Ok(true),
            &[false],
            Err(internal_problem("schtasks failed with exit code Some(1)")),
        );
        assert!(path.unwrap_err().to_string().contains("schtasks failed"));
        assert_eq!(waits, [S12]);
        let (path, waits, ended) = stop_with(Ok(false), &[false], Ok(()));
        assert!(path
            .unwrap_err()
            .to_string()
            .contains("has not stopped within five seconds; its binding was retained"));
        assert_eq!(waits, [S5]);
        assert!(ended);
    }

    /// A fake clock: each query answers after the time its closure reports,
    /// and every sleep moves the clock on by the time asked for.
    struct Clock(std::cell::Cell<std::time::Instant>);

    impl Clock {
        fn new() -> Self {
            Self(std::cell::Cell::new(std::time::Instant::now()))
        }

        fn wait(
            &self,
            within: std::time::Duration,
            mut query: impl FnMut(std::time::Duration) -> (std::time::Duration, IonResult<TaskPoll>),
        ) -> IonResult<bool> {
            poll_until_stopped(
                within,
                || self.0.get(),
                |d| self.0.set(self.0.get() + d),
                |timeout| {
                    let (took, answer) = query(timeout);
                    self.0.set(self.0.get() + took);
                    answer
                },
            )
        }
    }

    fn timed_out() -> IonResult<TaskPoll> {
        Err(internal_problem(
            "System32 helper timed out; check Task Scheduler service",
        ))
    }

    fn ms(millis: u64) -> std::time::Duration {
        std::time::Duration::from_millis(millis)
    }

    #[test]
    fn a_query_that_fails_after_the_deadline_still_ends_the_task() {
        // The first poll uses its whole twelve seconds and times out at the
        // deadline; the second wait sees the ended task stop.
        let (clock, ended) = (Clock::new(), std::cell::Cell::new(false));
        let path = stop_in_order(
            || Ok(true),
            |within| {
                clock.wait(within, |timeout| {
                    if ended.get() {
                        (ms(200), Ok(TaskPoll::Stopped))
                    } else {
                        (timeout, timed_out())
                    }
                })
            },
            || {
                ended.set(true);
                Ok(())
            },
        );
        assert_eq!(path.unwrap(), StopPath::Ended);
        assert!(ended.get());

        // A late poll started near the deadline fails after it.
        let (clock, ended, mut timeouts) = (Clock::new(), std::cell::Cell::new(false), Vec::new());
        let path = stop_in_order(
            || Ok(true),
            |within| {
                clock.wait(within, |timeout| {
                    timeouts.push(timeout);
                    match (ended.get(), timeouts.len()) {
                        (true, _) => (ms(200), Ok(TaskPoll::Stopped)),
                        (false, 1) => (ms(11_800), Ok(TaskPoll::Running)),
                        (false, _) => (timeout, timed_out()),
                    }
                })
            },
            || {
                ended.set(true);
                Ok(())
            },
        );
        assert_eq!(path.unwrap(), StopPath::Ended);
        assert_eq!(timeouts, [S12, POLL_FLOOR, S5]);

        // After the end, polls that fail past five seconds keep today's error.
        let (clock, mut ended) = (Clock::new(), false);
        let path = stop_in_order(
            || Ok(false),
            |within| clock.wait(within, |timeout| (timeout, timed_out())),
            || {
                ended = true;
                Ok(())
            },
        );
        assert!(path
            .unwrap_err()
            .to_string()
            .contains("has not stopped within five seconds; its binding was retained"));
        assert!(ended);
    }

    #[test]
    fn a_query_error_before_the_deadline_or_an_ownership_change_ends_nothing() {
        let wait = |answer: fn() -> IonResult<TaskPoll>, took| {
            let (clock, mut ended) = (Clock::new(), false);
            let path = stop_in_order(
                || Ok(true),
                |within| clock.wait(within, |_| (took, answer())),
                || {
                    ended = true;
                    Ok(())
                },
            );
            (path.unwrap_err().to_string(), ended)
        };
        let (error, ended) = wait(timed_out, ms(500));
        assert!(error.contains("System32 helper timed out"));
        assert!(!ended);
        for took in [ms(500), S12, ms(14_000)] {
            let (error, ended) = wait(|| Ok(TaskPoll::NotOwned), took);
            assert!(error.contains("ownership changed"), "{error}");
            assert!(!ended);
        }
    }

    #[test]
    fn a_poll_started_with_little_time_left_gets_the_floor_and_none_exceeds_the_tool_timeout() {
        let clock = Clock::new();
        let mut timeouts = Vec::new();
        let stopped = clock.wait(S12, |timeout| {
            timeouts.push(timeout);
            if timeouts.len() == 1 {
                (ms(11_800), Ok(TaskPoll::Running))
            } else {
                (ms(2_000), Ok(TaskPoll::Running))
            }
        });
        assert!(!stopped.unwrap());
        assert_eq!(timeouts, [S12, POLL_FLOOR]);

        let mut timeouts = Vec::new();
        let stopped = Clock::new().wait(std::time::Duration::from_secs(20), |timeout| {
            timeouts.push(timeout);
            (ms(200), Ok(TaskPoll::Stopped))
        });
        assert!(stopped.unwrap());
        assert_eq!(timeouts, [TOOL_TIMEOUT]);
        assert_eq!(TOOL_TIMEOUT, std::time::Duration::from_secs(15));
    }
}
