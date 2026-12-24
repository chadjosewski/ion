//! Native per-user services launch ion by preset ID. Engine configuration is
//! resolved by the common launcher at every start, never embedded in a service.
use serde::{Deserialize, Serialize};

use crate::commands::settings::unit;
use crate::{IonError, IonResult};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Platform {
    Linux,
    Macos,
}

// Used by the Linux and macOS services; tests build this module everywhere.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
impl Platform {
    fn label(self) -> &'static str {
        match self {
            Self::Linux => "ion-llm.service",
            Self::Macos => "com.ion-llm.app",
        }
    }
    fn kind(self) -> &'static str {
        match self {
            Self::Linux => "systemd",
            Self::Macos => "launchagent",
        }
    }
}

/// Manager commands that register the service. Registering never starts it:
/// the service starts at the next sign-in (macOS loads the plist then).
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn registration_commands(platform: Platform) -> Vec<Vec<&'static str>> {
    match platform {
        Platform::Linux => vec![vec!["daemon-reload"], vec!["enable", platform.label()]],
        Platform::Macos => Vec::new(),
    }
}

/// What a re-bind does with the native job before it replaces the pair.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
enum RebindStep {
    /// The server runs: nothing is changed under it.
    Refuse,
    /// launchd keeps the arguments it loaded, so a loaded job whose launcher
    /// has exited is unloaded first (this starts nothing; the new plist
    /// loads at the next sign-in).
    UnloadThenReplace,
    Replace,
}

#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn rebind_step(platform: Platform, exists: bool, running: bool) -> RebindStep {
    match (platform, exists, running) {
        (_, _, true) => RebindStep::Refuse,
        (Platform::Macos, true, false) => RebindStep::UnloadThenReplace,
        _ => RebindStep::Replace,
    }
}

/// The `last exit code` that `launchctl print` reports for the job; None
/// when it never exited, or the text has no single numeric answer.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn launchd_last_exit(details: &str) -> Option<i64> {
    let mut codes = details
        .lines()
        .filter_map(|line| line.trim().strip_prefix("last exit code = "));
    let code = codes.next()?;
    if codes.next().is_some() {
        return None;
    }
    code.trim().parse().ok()
}

fn xml(value: &str) -> IonResult<String> {
    if value.chars().any(char::is_control) {
        return Err(IonError::validation(
            "Service values cannot contain control characters. Remove those characters and retry."
                .into(),
        ));
    }
    Ok(value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;"))
}

/// The executable a re-bind records: the bound one, except on macOS when the
/// running executable is the same file under a path that differs only in
/// letter case. v0.1.0 installed Ion.app, which is now ion.app; the default
/// APFS volume ignores case, so the bound path still runs, and the re-bind
/// records the current one. Another copy of ion is changed only by Remove and
/// Install; Linux paths are case-sensitive and kept exactly.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn rebound_executable(
    platform: Platform,
    bound: &str,
    current: Option<&str>,
    same_file: impl FnOnce(&str, &str) -> bool,
) -> String {
    match current {
        Some(current)
            if platform == Platform::Macos
                && current != bound
                && current.eq_ignore_ascii_case(bound)
                && same_file(bound, current) =>
        {
            current.to_owned()
        }
        _ => bound.to_owned(),
    }
}

/// True when the unit text asks systemd to restart the service itself. ion's
/// launcher owns restarts now; only v0.1.0-era units carry this.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn native_restart_in_unit(definition: &str) -> bool {
    definition.contains("Restart=on-failure")
}

/// Exact previous definitions remain owned: the v0.1.0 Linux unit (native
/// restarts), Linux before policy exit handling, and macOS before
/// application-class scheduling. Other changes still fail closed.
fn previous_definitions(
    platform: Platform,
    executable: &str,
    preset: &str,
) -> IonResult<Vec<String>> {
    let current = definition(platform, executable, preset)?;
    Ok(match platform {
        Platform::Linux => {
            let v010 = current.replace(
                "KillMode=control-group",
                "Restart=on-failure\nRestartSec=60\nRestartPreventExitStatus=2 4 5 6 7\n\
                 KillMode=control-group",
            );
            let older = v010.replace("2 4 5 6 7\n", "2 4 5\n");
            vec![v010, older]
        }
        Platform::Macos => vec![current.replace(
            "<key>ProcessType</key><string>Interactive</string>",
            "<key>ProcessType</key><string>Background</string>",
        )],
    })
}

fn definition(platform: Platform, executable: &str, preset: &str) -> IonResult<String> {
    if !executable.starts_with('/') || !crate::launcher::valid_preset_id(preset) {
        return Err(IonError::validation(
            "Auto-start requires an absolute ion executable path and a valid preset ID. Check the ion installation and default preset, then retry.".into(),
        ));
    }
    match platform {
        Platform::Linux => {
            let executable = unit::exec_program(executable)?;
            let preset = unit::systemd_quote(preset)?;
            Ok(format!(
                "# Generated by Ion; configuration is read at each start.\n\
                 [Unit]\nDescription=Ion preset launcher\n\
                 StartLimitIntervalSec=3600\nStartLimitBurst=4\n\n\
                 [Service]\nType=simple\n\
                 ExecStart={executable} --serve-preset {preset}\n\
                 KillMode=control-group\nTimeoutStopSec=5\nSendSIGKILL=yes\n\
                 UMask=0077\n\n[Install]\nWantedBy=default.target\n"
            ))
        }
        Platform::Macos => {
            let executable = xml(executable)?;
            let preset = xml(preset)?;
            Ok(format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                 <plist version=\"1.0\"><dict>\n\
                 <key>Label</key><string>com.ion-llm.app</string>\n\
                 <key>ProgramArguments</key><array><string>{executable}</string>\
                 <string>--serve-preset</string><string>{preset}</string></array>\n\
                 <key>RunAtLoad</key><true/>\n\
                 <key>KeepAlive</key><false/>\n\
                 <key>ExitTimeOut</key><integer>5</integer>\n\
                 <key>AbandonProcessGroup</key><false/>\n\
                 <key>ProcessType</key><string>Interactive</string>\n\
                 <key>Umask</key><integer>63</integer>\n\
                 </dict></plist>\n"
            ))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    version: u8,
    platform: Platform,
    uid: u32,
    executable: String,
    preset_id: String,
    preset_name: String,
    installed_at: String,
    definition: String,
}

impl Binding {
    fn validate(&self, platform: Platform, uid: u32) -> IonResult<()> {
        if self.version != 1
            || self.platform != platform
            || self.uid != uid
            || self.preset_name.len() > 4096
            || self.preset_name.chars().any(char::is_control)
            || (self.definition != definition(platform, &self.executable, &self.preset_id)?
                && !previous_definitions(platform, &self.executable, &self.preset_id)?
                    .contains(&self.definition))
        {
            return Err(IonError::conflict(
                "The saved service binding is invalid or belongs to another user. Inspect the binding before changing the service.".into(),
            ));
        }
        Ok(())
    }
}

/// launchctl print's explicit path, program and argument block. Unknown output
/// fails closed; the label or a PID alone is never considered ownership.
fn launchd_matches(text: &str, service_path: &str, binding: &Binding) -> bool {
    let mut path = None;
    let mut program = None;
    let mut arguments = None;
    let mut block = None::<Vec<String>>;
    for line in text.lines().map(str::trim) {
        if let Some(args) = block.as_mut() {
            if line == "}" {
                if arguments.is_some() {
                    return false;
                }
                arguments = block.take();
            } else {
                args.push(line.to_owned());
            }
        } else if let Some(value) = line.strip_prefix("path = ") {
            if path.replace(value).is_some() {
                return false;
            }
        } else if let Some(value) = line.strip_prefix("program = ") {
            if program.replace(value).is_some() {
                return false;
            }
        } else if line == "arguments = {" {
            if arguments.is_some() {
                return false;
            }
            block = Some(Vec::new());
        }
    }
    block.is_none()
        && path == Some(service_path)
        && program == Some(binding.executable.as_str())
        && arguments
            == Some(vec![
                binding.executable.clone(),
                "--serve-preset".into(),
                binding.preset_id.clone(),
            ])
}

/// Root-owned directories whose drop-ins systemd applies to user services,
/// such as Fedora's `service.d/10-timeout-abort.conf`, which the systemd
/// package applies to every user service and which stays listed even when
/// masked. The user cannot write here, so these cannot change what the owned
/// unit runs. A drop-in anywhere else (~/.config, /run/user, a transient
/// one) is a change ion did not make.
const VENDOR_DROP_IN_DIRS: [&str; 3] = [
    "/etc/systemd/user/",
    "/usr/local/lib/systemd/user/",
    "/usr/lib/systemd/user/",
];

/// Whether `systemctl show`'s space-separated DropInPaths names only vendor
/// drop-ins; an empty value passes. A path with whitespace splits into a
/// token outside these directories and fails closed.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn vendor_drop_ins_only(value: &str) -> bool {
    value.split_whitespace().all(|path| {
        VENDOR_DROP_IN_DIRS.iter().any(|dir| path.starts_with(dir))
            && !path.split('/').any(|part| part == "..")
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod runtime {
    use super::*;
    use crate::commands::presets;
    use crate::commands::settings::{
        AutostartInstall, AutostartRecord, AutostartStatus, INSTALLED_NOTE,
    };
    use crate::paths::DataRoot;
    use crate::state::AppState;
    use std::fs::{self, OpenOptions};
    use std::io::{Read, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};
    use std::process::{Output, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;
    use tokio::process::Command;

    static MUTATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static STAGING_ID: AtomicU64 = AtomicU64::new(1);
    const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
    const MAX_CONFIG: u64 = 1024 * 1024;
    const LEGACY: &str = "an existing service has no matching ion ownership record or was changed externally. Preserve it, inspect it with the native service manager, and remove the old service explicitly before installing this version";

    fn platform() -> Platform {
        if cfg!(target_os = "linux") {
            Platform::Linux
        } else {
            Platform::Macos
        }
    }
    fn uid() -> u32 {
        // getuid has no failure or pointer arguments.
        unsafe { libc::getuid() }
    }
    fn binding_path(root: &DataRoot) -> IonResult<PathBuf> {
        Ok(root.local_data_dir()?.join("autostart-unix.json"))
    }
    /// The OS service definition, outside the data root: read-only lookups
    /// reachable from status, serving and model_usage; writes only on install
    /// and uninstall; not ion's folders. T3.6 never calls them, and the
    /// harness redirects HOME/XDG_CONFIG_HOME.
    fn service_path() -> IonResult<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            Ok(dirs::config_dir()
                .ok_or_else(|| IonError::internal("The configuration directory is unavailable. Check your user profile and retry.".into()))?
                .join("systemd/user/ion-llm.service"))
        }
        #[cfg(target_os = "macos")]
        {
            Ok(dirs::home_dir()
                .ok_or_else(|| {
                    IonError::internal(
                        "The home directory is unavailable. Check your user profile and retry."
                            .into(),
                    )
                })?
                .join("Library/LaunchAgents/com.ion-llm.app.plist"))
        }
    }

    fn read_file(path: &Path) -> IonResult<Option<Vec<u8>>> {
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) if error.raw_os_error() == Some(libc::ELOOP) => return Err(IonError::conflict(format!(
                "The service file {} is a symlink or contains a symlink loop. Inspect its ownership before changing the service.", path.display()
            ))),
            Err(error) => return Err(IonError::io(path, error)),
        };
        let meta = file.metadata().map_err(|error| IonError::io(path, error))?;
        if !meta.is_file()
            || meta.uid() != uid()
            || meta.mode() & 0o022 != 0
            || meta.len() > MAX_CONFIG
        {
            return Err(IonError::conflict(format!(
                "The service file {} must be a regular file within the size limit, owned by the current user and protected from writes by others. Inspect it before changing the service.",
                path.display()
            )));
        }
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| IonError::io(path, error))?;
        if bytes.len() as u64 > MAX_CONFIG {
            return Err(IonError::conflict(format!(
                "The service file {} exceeds the size limit. Inspect it before changing the service.",
                path.display()
            )));
        }
        Ok(Some(bytes))
    }
    fn read_binding(root: &DataRoot) -> IonResult<Option<Binding>> {
        let path = binding_path(root)?;
        read_file(&path)?.map(|bytes| {
            let binding: Binding = serde_json::from_slice(&bytes).map_err(|_| IonError::conflict(format!(
                "The saved service binding at {} is invalid. Inspect the file before changing the service.", path.display()
            )))?;
            binding.validate(platform(), uid()).map_err(|_| IonError::conflict(format!(
                "The saved service binding at {} is invalid or belongs to another user. Inspect the file before changing the service.", path.display()
            )))?;
            if binding_bytes(&binding)? != bytes {
                return Err(IonError::conflict(format!(
                    "The service binding at {} was edited externally. Inspect the preserved file before changing the service.", path.display()
                )));
            }
            Ok(binding)
        }).transpose()
    }
    fn binding_bytes(binding: &Binding) -> IonResult<Vec<u8>> {
        serde_json::to_vec_pretty(binding)
            .map_err(|error| IonError::internal(format!(
                "Cannot serialize the service binding for autostart-unix.json: {error}. Reopen ion and retry."
            )))
    }

    pub(crate) fn bound_preset_id(root: &DataRoot) -> IonResult<Option<String>> {
        Ok(read_binding(root)?.map(|binding| binding.preset_id))
    }
    /// Records auto-start as bound to `preset_id` under `root`, as an install
    /// does, with no service file or manager call: for tests of what reads it.
    /// Linux only: macOS lists MLX folders alone, so no delete test uses it.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn plant_binding(root: &DataRoot, preset_id: &str) {
        use std::os::unix::fs::PermissionsExt;
        let executable = "/opt/ion/ion-llm".to_owned();
        let binding = Binding {
            version: 1,
            platform: platform(),
            uid: uid(),
            definition: definition(platform(), &executable, preset_id).unwrap(),
            executable,
            preset_id: preset_id.into(),
            preset_name: "Fixture".into(),
            installed_at: "2026-01-01T00:00:00Z".into(),
        };
        let path = binding_path(root).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, binding_bytes(&binding).unwrap()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    /// The preset ion's record names, and whether the unit or plist agrees
    /// with it. Without that file nothing starts at sign-in.
    pub(crate) fn record(root: &DataRoot) -> IonResult<AutostartRecord> {
        record_with(root, &service_path()?)
    }
    fn record_with(root: &DataRoot, service: &Path) -> IonResult<AutostartRecord> {
        let binding = read_binding(root)?;
        let service = read_file(service)?;
        Ok(AutostartRecord {
            settled: service.as_deref() == binding.as_ref().map(|b| b.definition.as_bytes()),
            presets: binding.into_iter().map(|b| b.preset_id).collect(),
            other_task: None,
            definition: None,
            defined_preset: None,
        })
    }
    /// Whether the stored binding's unit still carries a native restart.
    #[cfg(target_os = "linux")]
    pub(crate) fn native_restarts(root: &DataRoot) -> bool {
        matches!(read_binding(root), Ok(Some(binding)) if super::native_restart_in_unit(&binding.definition))
    }
    pub(crate) fn legacy_text() -> Option<String> {
        let bytes = read_file(&service_path().ok()?).ok()??;
        let text = String::from_utf8(bytes).ok()?;
        let recognized = match platform() {
            Platform::Linux => {
                text.starts_with("# ion-llm-preset:")
                    && text.contains("Description=Ion inference server")
            }
            Platform::Macos => {
                text.contains("<!-- ion-llm-preset:")
                    && text.contains("<string>mlx_lm.server</string>")
            }
        };
        recognized.then_some(text)
    }

    async fn blocking<T: Send + 'static>(
        work: impl FnOnce() -> IonResult<T> + Send + 'static,
    ) -> IonResult<T> {
        tokio::task::spawn_blocking(work).await.map_err(|_| {
            IonError::internal(
                "The service file operation stopped unexpectedly. Reopen ion and retry.".into(),
            )
        })?
    }

    async fn run(program: &str, args: &[&str]) -> IonResult<Output> {
        let output = tokio::time::timeout(
            COMMAND_TIMEOUT,
            Command::new(program)
                .args(args)
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| IonError::internal(format!(
            "The service manager {program} timed out. Inspect the retained configuration before retrying."
        )))?
        .map_err(|error| IonError::io(Path::new(program), error))?;
        if output.stdout.len() > MAX_CONFIG as usize || output.stderr.len() > MAX_CONFIG as usize {
            return Err(IonError::internal(format!(
                "Output from the service manager {program} exceeded the limit. Inspect the native user service before retrying."
            )));
        }
        Ok(output)
    }
    async fn manager(args: &[&str]) -> IonResult<Output> {
        #[cfg(target_os = "linux")]
        {
            let mut all = vec!["--user", "--no-pager"];
            all.extend_from_slice(args);
            run("/usr/bin/systemctl", &all).await
        }
        #[cfg(target_os = "macos")]
        {
            run("/bin/launchctl", args).await
        }
    }
    async fn manager_ok(args: &[&str]) -> IonResult<()> {
        if manager(args).await?.status.success() {
            Ok(())
        } else {
            Err(IonError::internal("The service manager refused the operation. Inspect the user service and its permissions before retrying.".into()))
        }
    }

    struct Native {
        exists: bool,
        running: bool,
        unit: Option<unit::UnitState>,
        conflict: Option<String>,
        details: String,
    }

    #[cfg(target_os = "linux")]
    async fn query() -> IonResult<Native> {
        let output = manager(&["show", platform().label(), "--property=Id,LoadState,ActiveState,SubState,Result,UnitFileState,ExecMainPID,MainPID,FragmentPath,DropInPaths,NeedDaemonReload"]).await?;
        let text = String::from_utf8(output.stdout)
            .map_err(|_| IonError::internal("The service manager returned invalid text. Inspect the user service with systemctl before retrying.".into()))?;
        let state = unit::parse_show(&text)
            .remove(platform().label())
            .ok_or_else(|| {
                IonError::internal("Cannot inspect the user service. Check that the systemd user manager is running and retry.".into())
            })?;
        if !output.status.success() && state.load_state != "not-found" {
            return Err(IonError::internal(
                "Cannot inspect the user service. Check its state with systemctl and retry.".into(),
            ));
        }
        let other = manager(&[
            "show",
            "llama-server.service",
            "--property=Id,LoadState,ActiveState,SubState,Result,UnitFileState,ExecMainPID",
        ])
        .await?;
        let conflict = unit::parse_show(&String::from_utf8_lossy(&other.stdout))
            .remove("llama-server.service")
            .and_then(|other| unit::tui_conflict(&other));
        Ok(Native {
            exists: state.load_state != "not-found",
            running: state.running() || state.active_state == "deactivating",
            unit: Some(state),
            conflict,
            details: text,
        })
    }

    #[cfg(target_os = "macos")]
    async fn query() -> IonResult<Native> {
        // Listing first distinguishes an absent job from a failed/unavailable
        // user domain. A failed print is never silently reported as absence.
        let listing = manager(&["list"]).await?;
        if !listing.status.success() {
            return Err(IonError::internal("Cannot reach the current user's launchd domain. Check the user's macOS session and retry.".into()));
        }
        let exists = String::from_utf8_lossy(&listing.stdout)
            .lines()
            .any(|line| line.split_whitespace().nth(2) == Some(platform().label()));
        if !exists {
            return Ok(Native {
                exists: false,
                running: false,
                unit: None,
                conflict: None,
                details: String::new(),
            });
        }
        let target = format!("gui/{}/{}", uid(), platform().label());
        let output = manager(&["print", &target]).await?;
        if !output.status.success() {
            return Err(IonError::internal("Cannot inspect the registered LaunchAgent. Check its state with launchctl and retry.".into()));
        }
        let details =
            String::from_utf8(output.stdout).map_err(|_| IonError::internal("launchd returned invalid text. Inspect the LaunchAgent with launchctl before retrying.".into()))?;
        let running = details.lines().any(|line| {
            line.trim()
                .strip_prefix("pid = ")
                .and_then(|pid| pid.parse::<u32>().ok())
                .is_some_and(|pid| pid > 0)
        });
        Ok(Native {
            exists: true,
            running,
            unit: None,
            conflict: None,
            details,
        })
    }

    fn native_matches(native: &Native, binding: &Binding, path: &Path) -> bool {
        if !native.exists {
            return true;
        }
        match platform() {
            Platform::Linux => {
                let value = |key: &str| {
                    native
                        .details
                        .lines()
                        .find_map(|line| line.strip_prefix(key))
                };
                value("FragmentPath=") == path.to_str()
                    && value("DropInPaths=").is_some_and(vendor_drop_ins_only)
                    && value("NeedDaemonReload=") == Some("no")
            }
            Platform::Macos => path
                .to_str()
                .is_some_and(|path| launchd_matches(&native.details, path, binding)),
        }
    }

    async fn snapshot(root: &DataRoot) -> IonResult<(Option<Binding>, Native)> {
        let root = root.clone();
        let (binding, file, path) = blocking(move || {
            Ok((
                read_binding(&root)?,
                read_file(&service_path()?)?,
                service_path()?,
            ))
        })
        .await?;
        let native = query().await?;
        match (&binding, &file) {
            (Some(binding), Some(file))
                if file == binding.definition.as_bytes()
                    && native_matches(&native, binding, &path) => {}
            (None, None) if !native.exists => {}
            (Some(_), None) if !native.exists => return Err(IonError::not_found(format!(
                "The owned service definition at {} is missing. Use Remove to clear its stale binding before reinstalling.",
                path.display()
            ))),
            _ => return Err(IonError::conflict(LEGACY.into())),
        }
        Ok((binding, native))
    }

    fn make_status(
        binding: Option<&Binding>,
        native: Option<&Native>,
    ) -> IonResult<AutostartStatus> {
        Ok(AutostartStatus {
            kind: platform().kind().into(),
            installed: binding.is_some(),
            path: service_path()?.to_string_lossy().into_owned(),
            label: platform().label().into(),
            loaded: false,
            task_running: native.map(|native| native.running),
            bound_preset_name: binding.map(|binding| binding.preset_name.clone()),
            bound_preset_id: binding.map(|binding| binding.preset_id.clone()),
            unit: native.and_then(|native| native.unit.clone()),
            conflict: native.and_then(|native| native.conflict.clone()),
            file_wait_secs: Some(crate::launcher::FILE_WAIT_SECS),
            recovery: false,
            // macOS: the loaded job's last launcher exit, while it is not
            // running. Linux reports a failed run through the unit state.
            failed_exit_code: native
                .filter(|native| platform() == Platform::Macos && native.exists && !native.running)
                .and_then(|native| launchd_last_exit(&native.details))
                .and_then(crate::launcher::failed_exit_code),
            problem: None,
        })
    }

    pub(crate) async fn status(root: &DataRoot) -> IonResult<AutostartStatus> {
        let (binding, native) = snapshot(root).await?;
        make_status(binding.as_ref(), Some(&native))
    }

    /// The owned, running unit is serving `peer` only when a process of the
    /// current user inside the unit's cgroup holds the listening socket. The
    /// main PID is the launcher; its engine child owns the socket.
    #[cfg(target_os = "linux")]
    pub(crate) async fn serving(
        root: &DataRoot,
        peer: std::net::SocketAddr,
    ) -> Option<crate::commands::settings::AutostartServer> {
        let (binding, native) = snapshot(root).await.ok()?;
        let binding = binding?;
        if !native.running {
            return None;
        }
        let owned = blocking(move || Ok(unit_listens_on(peer))).await.ok()?;
        owned.then(|| crate::commands::settings::AutostartServer {
            label: platform().label().into(),
            preset_name: Some(binding.preset_name),
        })
    }

    #[cfg(target_os = "linux")]
    fn unit_listens_on(peer: std::net::SocketAddr) -> bool {
        use crate::commands::settings::serving::{cgroup_in_unit, listen_inodes, socket_inode};
        let table = if peer.is_ipv4() {
            "/proc/net/tcp"
        } else {
            "/proc/net/tcp6"
        };
        let Ok(text) = fs::read_to_string(table) else {
            return false;
        };
        let inodes = listen_inodes(&text, peer);
        if inodes.is_empty() {
            return false;
        }
        let Ok(processes) = fs::read_dir("/proc") else {
            return false;
        };
        processes.flatten().any(|entry| {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                return false;
            };
            // Only this user's processes; another user's fds are unreadable anyway.
            if entry.metadata().map(|meta| meta.uid()).ok() != Some(uid()) {
                return false;
            }
            let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
                return false;
            };
            let holds = fds.flatten().any(|fd| {
                fs::read_link(fd.path())
                    .ok()
                    .and_then(|link| link.to_str().and_then(socket_inode))
                    .is_some_and(|inode| inodes.contains(&inode))
            });
            holds
                && fs::read_to_string(format!("/proc/{pid}/cgroup"))
                    .is_ok_and(|text| cgroup_in_unit(&text, platform().label()))
        })
    }

    /// `path` in single quotes for a shell command the user copies.
    fn shell_quoted(path: &Path) -> String {
        format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
    }

    /// Atomically publish a new complete file without replacing an existing
    /// path. Hard-link publication and temporary cleanup stay in one directory.
    fn write_new(path: &Path, bytes: &[u8]) -> IonResult<()> {
        let parent = path.parent().ok_or_else(|| {
            IonError::validation(format!(
                "The service path {} has no parent directory. Check your user profile and retry.",
                path.display()
            ))
        })?;
        // An explicit mode, so a umask of 002 (Ubuntu's) does not create the
        // folders group-writable and fail the check below.
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(parent)
            .map_err(|error| IonError::io(parent, error))?;
        let meta = fs::metadata(parent).map_err(|error| IonError::io(parent, error))?;
        if !meta.is_dir() || meta.uid() != uid() {
            return Err(IonError::conflict(format!(
                "The service directory {} must be a folder owned by the current user. Inspect it before retrying.", parent.display()
            )));
        }
        if meta.mode() & 0o022 != 0 {
            return Err(IonError::conflict(format!(
                "The service directory {} can be written by other users. Run chmod go-w {}, then try again.",
                parent.display(),
                shell_quoted(parent)
            )));
        }
        let temporary = parent.join(format!(
            ".ion-llm-autostart-{}-{}",
            std::process::id(),
            STAGING_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&temporary)
            .map_err(|error| IonError::io(&temporary, error))?;
        let result = file.write_all(bytes).and_then(|_| file.sync_all())
            .map_err(|error| IonError::io(&temporary, error))
            .and_then(|_| fs::hard_link(&temporary, path).map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    IonError::conflict(format!(
                        "The service path {} already exists. Inspect the existing file before retrying.", path.display()
                    ))
                } else {
                    IonError::io(path, error)
                }
            }));
        let _ = fs::remove_file(temporary);
        result
    }
    fn remove_matching(path: &Path, expected: &[u8]) -> IonResult<()> {
        match read_file(path)? {
            Some(bytes) if bytes == expected => fs::remove_file(path).map_err(|error| IonError::io(path, error)),
            None => Ok(()),
            _ => Err(IonError::conflict(format!(
                "The service file {} changed during the operation. Inspect the preserved file before retrying.", path.display()
            ))),
        }
    }

    fn publish_service_pair(
        service: &Path,
        definition: &[u8],
        resolve_binding: impl FnOnce() -> IonResult<PathBuf>,
        bytes: &[u8],
        remove_service: impl FnOnce(&Path, &[u8]) -> IonResult<()>,
    ) -> IonResult<()> {
        let binding = resolve_binding()?;
        write_new(service, definition)?;
        if let Err(error) = write_new(&binding, bytes) {
            if let Err(rollback) = remove_service(service, definition) {
                return Err(IonError::internal(format!(
                    "Could not publish the service binding {}: {error} Could not roll back the service definition {}: {rollback} Before retrying installation, remove the file only if you can verify it still matches ion's original service definition. Leave the file in place if it changed or you cannot verify it.",
                    binding.display(), service.display()
                )));
            }
            return Err(error);
        }
        Ok(())
    }

    /// Writes `bytes` to `path` only when it is missing: a file still in
    /// place was not removed, and is never replaced.
    fn put_back(path: &Path, bytes: &[u8]) -> IonResult<()> {
        match read_file(path)? {
            None => write_new(path, bytes),
            Some(_) => Ok(()),
        }
    }

    /// Replaces the owned definition and binding: each old file is removed
    /// only while it still holds the old bytes, then the new pair is
    /// published. On a failure the old pair is put back.
    fn replace_service_pair(
        service: &Path,
        (old_definition, definition): (&[u8], &[u8]),
        binding: &Path,
        (old_bytes, bytes): (&[u8], &[u8]),
    ) -> IonResult<()> {
        remove_matching(service, old_definition)?;
        let replaced = remove_matching(binding, old_bytes).and_then(|_| {
            publish_service_pair(
                service,
                definition,
                || Ok(binding.to_path_buf()),
                bytes,
                remove_matching,
            )
        });
        let Err(error) = replaced else {
            return Ok(());
        };
        if let Err(rollback) =
            put_back(service, old_definition).and_then(|_| put_back(binding, old_bytes))
        {
            return Err(IonError::internal(format!(
                "Could not replace the service definition {} and binding {}: {error} Could not put the previous pair back: {rollback} Inspect both files before retrying.",
                service.display(), binding.display()
            )));
        }
        Err(error)
    }

    /// Rewrites the owned definition and binding with today's definition for
    /// `preset`, keeping the bound executable (on macOS under its current
    /// letter case, `rebound_executable`); Linux then registers the unit
    /// again. Never starts it, and is refused while it runs. False, with
    /// nothing changed, when auto-start is not installed.
    pub(crate) async fn rebind(state: &AppState, preset: &presets::Preset) -> IonResult<bool> {
        let _mutation = MUTATION.lock().await;
        let root = &state.data_root;
        let (before, native) = snapshot(root).await?;
        // Not installed: a re-bind never installs auto-start.
        let Some(before) = before else {
            return Ok(false);
        };
        match rebind_step(platform(), native.exists, native.running) {
            RebindStep::Refuse => {
                return Err(IonError::conflict(
                    "The auto-start server is running. Choose Stop service in Settings first."
                        .into(),
                ))
            }
            // Boots the idle job out and verifies it is gone.
            RebindStep::UnloadThenReplace => stop_locked(root).await?,
            RebindStep::Replace => {}
        }
        let current = std::env::current_exe().ok();
        let executable = rebound_executable(
            platform(),
            &before.executable,
            current.as_deref().and_then(Path::to_str),
            same_file,
        );
        let binding = Binding {
            definition: definition(platform(), &executable, &preset.id)?,
            executable,
            preset_id: preset.id.clone(),
            preset_name: preset.name.clone(),
            installed_at: chrono::Utc::now().to_rfc3339(),
            ..before.clone()
        };
        binding.validate(platform(), uid())?;
        let (old_bytes, bytes) = (binding_bytes(&before)?, binding_bytes(&binding)?);
        let root = root.clone();
        blocking(move || {
            replace_service_pair(
                &service_path()?,
                (before.definition.as_bytes(), binding.definition.as_bytes()),
                &binding_path(&root)?,
                (&old_bytes, &bytes),
            )
        })
        .await?;
        for command in registration_commands(platform()) {
            manager_ok(&command).await?;
        }
        Ok(true)
    }

    /// Whether both paths name one file (same device and inode).
    fn same_file(a: &str, b: &str) -> bool {
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }

    async fn save_new(root: &DataRoot, binding: Binding) -> IonResult<Binding> {
        let root = root.clone();
        blocking(move || {
            let bytes = binding_bytes(&binding)?;
            let service = service_path()?;
            publish_service_pair(
                &service,
                binding.definition.as_bytes(),
                || binding_path(&root),
                &bytes,
                remove_matching,
            )?;
            Ok(binding)
        })
        .await
    }

    async fn verify_stopped(root: &DataRoot) -> IonResult<()> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let (_, native) = tokio::time::timeout_at(deadline, snapshot(root)).await
                .map_err(|_| IonError::conflict("The owned service did not stop within five seconds. Check the native service before retrying.".into()))??;
            if !native.running && (platform() == Platform::Linux || !native.exists) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn stop_locked(root: &DataRoot) -> IonResult<()> {
        let (binding, native) = snapshot(root).await?;
        if binding.is_none() || !native.exists {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        manager_ok(&["stop", platform().label()]).await?;
        #[cfg(target_os = "macos")]
        manager_ok(&["bootout", &format!("gui/{}/{}", uid(), platform().label())]).await?;
        verify_stopped(root).await
    }
    pub(crate) async fn stop(root: &DataRoot) -> IonResult<()> {
        let _mutation = MUTATION.lock().await;
        stop_locked(root).await
    }

    async fn remove_locked(root: &DataRoot) -> IonResult<()> {
        // A previous removal may have deleted the definition and verified the
        // native job absent, then failed to remove its metadata. Permit a retry
        // to clear only that exact owned metadata; never adopt an unbound job.
        let orphan_root = root.clone();
        let orphan = blocking(move || {
            if read_file(&service_path()?)?.is_none() {
                read_binding(&orphan_root)
            } else {
                Ok(None)
            }
        })
        .await?;
        if let Some(binding) = orphan {
            if !query().await?.exists {
                let bytes = binding_bytes(&binding)?;
                let root = root.clone();
                return blocking(move || {
                    let path = service_path()?;
                    if read_file(&path)?.is_some() {
                        return Err(IonError::conflict(format!(
                            "The service definition at {} reappeared. Inspect it and the retained binding before retrying.", path.display()
                        )));
                    }
                    remove_matching(&binding_path(&root)?, &bytes)
                })
                .await;
            }
        }
        let (binding, _) = snapshot(root).await?;
        let Some(binding) = binding else {
            return Ok(());
        };
        stop_locked(root).await?;
        #[cfg(target_os = "linux")]
        manager_ok(&["disable", platform().label()]).await?;
        let removal = binding.clone();
        blocking(move || remove_matching(&service_path()?, removal.definition.as_bytes())).await?;
        #[cfg(target_os = "linux")]
        {
            let removed = if manager_ok(&["daemon-reload"]).await.is_ok() {
                query().await.is_ok_and(|native| !native.exists)
            } else {
                false
            };
            if !removed {
                // Restore the exact file on removal failure; do not report a
                // deleted binding while the native manager still has its job.
                let restore = binding.clone();
                blocking(move || write_new(&service_path()?, restore.definition.as_bytes()))
                    .await?;
                return Err(IonError::internal("Service removal could not be verified. Its definition and binding were retained, and the service may now be disabled. Inspect the native user service before retrying.".into()));
            }
        }
        let bytes = binding_bytes(&binding)?;
        let root = root.clone();
        blocking(move || remove_matching(&binding_path(&root)?, &bytes)).await
    }
    pub(crate) async fn uninstall(root: &DataRoot) -> IonResult<AutostartStatus> {
        let _mutation = MUTATION.lock().await;
        remove_locked(root).await?;
        status(root).await
    }

    pub(crate) async fn install(
        state: &AppState,
        confirm_conflict: bool,
    ) -> IonResult<AutostartInstall> {
        let _mutation = MUTATION.lock().await;
        let root = state.data_root.clone();
        let preset = tokio::time::timeout(
            Duration::from_secs(10),
            blocking(move || {
                let store = presets::list_presets_readonly(&root)?;
                let id = store
                    .default_id
                    .ok_or_else(|| IonError::not_found("There is no default preset. Choose one before installing auto-start.".into()))?;
                let preset = store
                    .presets
                    .into_iter()
                    .find(|preset| preset.id == id)
                    .ok_or_else(|| IonError::not_found("The default preset was not found. Choose an existing preset and retry.".into()))?;
                crate::net::validate_preset_for_autostart(&root, &preset, &preset.server_config())?;
                Ok(preset)
            }),
        )
        .await
        .map_err(|_| IonError::internal("Preset validation timed out. Check that the preset's model and engine paths are available, then retry.".into()))??;
        let root = &state.data_root;
        let (before, native) = snapshot(root).await?;
        if let Some(binding) = before.as_ref() {
            return Ok(AutostartInstall::Installed { autostart: make_status(Some(binding), Some(&native))?, note: Some("Already installed. To serve the current default preset, choose Re-bind to default; to change the executable, Remove it and install again.".into()) });
        }
        if let Some(conflict) = native.conflict.clone().filter(|_| !confirm_conflict) {
            return Ok(AutostartInstall::ConfirmConflict {
                autostart: make_status(None, Some(&native))?,
                conflict,
            });
        }
        let executable = std::env::current_exe()
            .map_err(|error| IonError::io(Path::new("ion executable"), error))?;
        let executable = executable
            .to_str()
            .ok_or_else(|| IonError::validation(format!(
                "ion's executable path {} is not valid UTF-8. Move ion to a path with a valid UTF-8 name and retry.", executable.display()
            )))?
            .to_owned();
        if !Path::new(&executable).is_absolute()
            || !Path::new(&executable).is_file()
            || executable.contains("/.mount_")
        {
            return Err(IonError::validation("Install ion at a persistent native path before enabling auto-start. Auto-start cannot use a temporary AppImage mount.".into()));
        }
        let binding = Binding {
            version: 1,
            platform: platform(),
            uid: uid(),
            definition: definition(platform(), &executable, &preset.id)?,
            executable,
            preset_id: preset.id,
            preset_name: preset.name,
            installed_at: chrono::Utc::now().to_rfc3339(),
        };
        binding.validate(platform(), uid())?;
        let binding = save_new(root, binding).await?;
        let registered = async {
            for command in registration_commands(platform()) {
                manager_ok(&command).await?;
            }
            Ok::<(), IonError>(())
        }
        .await;
        if let Err(error) = registered {
            if remove_locked(root).await.is_err() {
                return Err(IonError::internal("Auto-start registration and rollback could not be verified. Inspect the retained definition and binding before retrying.".into()));
            }
            return Err(error);
        }
        let mut note = INSTALLED_NOTE.to_owned();
        let autostart = match status(root).await {
            Ok(status) => status,
            Err(_) => {
                note.push_str(" Native status could not be refreshed; inspect it before changing the service.");
                make_status(Some(&binding), None)?
            }
        };
        Ok(AutostartInstall::Installed {
            autostart,
            note: Some(note),
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::commands::models::test_dirs::TempDir;
        use std::os::unix::fs::{symlink, PermissionsExt};

        #[test]
        fn the_binding_read_finds_a_planted_binding_under_a_fixed_root() {
            let (dir, root) = crate::paths::root_tests::temp_root("root-unix-binding");
            let state = AppState::with_data_root(crate::Extensions::none(), root);
            assert_eq!(bound_preset_id(&state.data_root).unwrap(), None);
            let executable = "/opt/ion/ion-llm".to_owned();
            let binding = Binding {
                version: 1,
                platform: platform(),
                uid: uid(),
                definition: definition(platform(), &executable, "preset-1").unwrap(),
                executable,
                preset_id: "preset-1".into(),
                preset_name: "Fixture".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let path = binding_path(&state.data_root).unwrap();
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, binding_bytes(&binding).unwrap()).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(
                bound_preset_id(&state.data_root).unwrap().as_deref(),
                Some("preset-1")
            );
            assert_eq!(
                crate::paths::root_tests::files(dir.path()),
                ["local/autostart-unix.json"]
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
                ["local/autostart-unix.json"]
            );
        }

        #[test]
        fn a_record_the_service_file_does_not_match_is_not_settled() {
            let (dir, root) = crate::paths::root_tests::temp_root("root-unix-record");
            let service = dir.path().join("service/fixture.service");
            let read = || {
                let record = record_with(&root, &service).unwrap();
                (record.presets, record.settled)
            };
            assert_eq!(read(), (vec![], true));
            write_new(&service, b"another definition").unwrap();
            assert_eq!(read(), (vec![], false));
            let executable = "/opt/ion/ion-llm".to_owned();
            let binding = Binding {
                version: 1,
                platform: platform(),
                uid: uid(),
                definition: definition(platform(), &executable, "preset-1").unwrap(),
                executable,
                preset_id: "preset-1".into(),
                preset_name: "Fixture".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let bytes = binding_bytes(&binding).unwrap();
            write_new(&binding_path(&root).unwrap(), &bytes).unwrap();
            let named = vec!["preset-1".to_owned()];
            assert_eq!(read(), (named.clone(), false));
            fs::remove_file(&service).unwrap();
            assert_eq!(read(), (named.clone(), false));
            write_new(&service, binding.definition.as_bytes()).unwrap();
            assert_eq!(read(), (named, true));
        }

        #[test]
        fn the_status_carries_the_bound_preset_id_beside_its_name() {
            let executable = "/opt/ion/ion-llm".to_owned();
            let binding = Binding {
                version: 1,
                platform: platform(),
                uid: uid(),
                definition: definition(platform(), &executable, "preset-1").unwrap(),
                executable,
                preset_id: "preset-1".into(),
                preset_name: "Fixture".into(),
                installed_at: "2026-01-01T00:00:00Z".into(),
            };
            let bound = serde_json::to_value(make_status(Some(&binding), None).unwrap()).unwrap();
            assert_eq!(bound["bound_preset_id"], "preset-1");
            assert_eq!(bound["bound_preset_name"], "Fixture");
            let none = serde_json::to_value(make_status(None, None).unwrap()).unwrap();
            assert!(none["bound_preset_id"].is_null() && none.get("bound_preset_id").is_some());
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn native_restarts_reads_the_saved_binding_definition() {
            let (_dir, root) = crate::paths::root_tests::temp_root("root-unix-restarts");
            let state = AppState::with_data_root(crate::Extensions::none(), root);
            let root = &state.data_root;
            assert!(!native_restarts(root));
            let executable = "/opt/ion/ion-llm".to_owned();
            let path = binding_path(root).unwrap();
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let current = definition(platform(), &executable, "preset-1").unwrap();
            let v010 = previous_definitions(platform(), &executable, "preset-1")
                .unwrap()
                .into_iter()
                .find(|d| native_restart_in_unit(d))
                .expect("v0.1.0 unit accepted");
            for (definition, expected) in [(current, false), (v010, true)] {
                let binding = Binding {
                    version: 1,
                    platform: platform(),
                    uid: uid(),
                    definition,
                    executable: executable.clone(),
                    preset_id: "preset-1".into(),
                    preset_name: "Fixture".into(),
                    installed_at: "2026-01-01T00:00:00Z".into(),
                };
                let _ = fs::remove_file(&path);
                fs::write(&path, binding_bytes(&binding).unwrap()).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
                assert_eq!(native_restarts(root), expected);
                assert_eq!(
                    crate::commands::settings::autostart_native_restarts(root),
                    expected
                );
            }
        }

        #[test]
        fn fr10_final_service_path_failure_publishes_nothing() {
            let dir = TempDir::new("unix-service-path-error");
            let service = dir.path().join("fixture.service");
            let result = publish_service_pair(
                &service,
                b"definition",
                || Err(IonError::internal("fixture binding path error".into())),
                b"binding",
                remove_matching,
            );
            assert!(result
                .unwrap_err()
                .detail()
                .contains("fixture binding path error"));
            assert!(!service.exists());
        }

        #[test]
        fn fr10_final_service_rollback_preserves_both_failures() {
            let dir = TempDir::new("unix-service-rollback-error");
            let service = dir.path().join("fixture.service");
            let binding = dir.path().join("binding.json");
            write_new(&binding, b"existing binding").unwrap();
            let error = publish_service_pair(
                &service,
                b"definition",
                || Ok(binding.clone()),
                b"binding",
                |path, expected| {
                    fs::write(path, b"changed definition").unwrap();
                    remove_matching(path, expected)
                },
            )
            .unwrap_err();
            let payload = serde_json::to_value(&error).unwrap();
            assert_eq!(payload["error"]["code"], "internal");
            assert_eq!(payload["error"]["retryable"], false);
            let message = error.detail();
            for text in [
                "changed during the operation",
                "already exists",
                "fixture.service",
                "binding.json",
                "remove the file only if you can verify it still matches ion's original service definition",
                "Leave the file in place if it changed or you cannot verify it",
            ] {
                assert!(message.contains(text), "{message}");
            }
            assert_eq!(fs::read(service).unwrap(), b"changed definition");
            assert_eq!(fs::read(binding).unwrap(), b"existing binding");
        }

        #[test]
        fn native_error_service_publication_conflicts_name_the_path() {
            let dir = TempDir::new("unix-service-error");
            let path = dir.path().join("fixture.service");
            write_new(&path, b"owned definition").unwrap();
            for error in [
                write_new(&path, b"new definition").unwrap_err(),
                remove_matching(&path, b"another definition").unwrap_err(),
            ] {
                let value = serde_json::to_value(error).unwrap();
                assert_eq!(value["error"]["code"], "conflict");
                assert!(value["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("fixture.service"));
            }
            assert_eq!(fs::read(path).unwrap(), b"owned definition");
        }

        #[test]
        fn rebind_replaces_the_owned_pair() {
            let dir = TempDir::new("unix-service-rebind");
            let (service, binding) = (dir.path().join("service"), dir.path().join("binding"));
            write_new(&service, b"old definition").unwrap();
            write_new(&binding, b"old binding").unwrap();
            replace_service_pair(
                &service,
                (b"old definition", b"new definition"),
                &binding,
                (b"old binding", b"new binding"),
            )
            .unwrap();
            assert_eq!(read_file(&service).unwrap().unwrap(), b"new definition");
            assert_eq!(read_file(&binding).unwrap().unwrap(), b"new binding");
            assert_eq!(fs::metadata(&binding).unwrap().mode() & 0o777, 0o600);
        }

        #[test]
        fn a_failed_rebind_puts_the_old_pair_back() {
            let dir = TempDir::new("unix-service-rebind-error");
            let (service, binding) = (dir.path().join("service"), dir.path().join("binding"));
            // The binding changed since it was read: nothing new is published.
            write_new(&service, b"old definition").unwrap();
            write_new(&binding, b"edited binding").unwrap();
            let error = replace_service_pair(
                &service,
                (b"old definition", b"new definition"),
                &binding,
                (b"old binding", b"new binding"),
            )
            .unwrap_err();
            assert_eq!(
                serde_json::to_value(&error).unwrap()["error"]["code"],
                "conflict"
            );
            assert_eq!(fs::read(&service).unwrap(), b"old definition");
            assert_eq!(fs::read(&binding).unwrap(), b"edited binding");
            // A changed definition is refused before anything is removed.
            let error = replace_service_pair(
                &service,
                (b"other definition", b"new definition"),
                &binding,
                (b"edited binding", b"new binding"),
            )
            .unwrap_err();
            assert_eq!(
                serde_json::to_value(&error).unwrap()["error"]["code"],
                "conflict"
            );
            assert_eq!(fs::read(&service).unwrap(), b"old definition");
            assert_eq!(fs::read(&binding).unwrap(), b"edited binding");
        }

        #[test]
        fn service_publication_is_complete_and_never_replaces_existing_content() {
            let dir = TempDir::new("unix-service-publication");
            let path = dir.path().join("service");
            write_new(&path, b"owned definition").unwrap();
            assert_eq!(read_file(&path).unwrap().unwrap(), b"owned definition");
            assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
            assert!(write_new(&path, b"replacement").is_err());
            assert!(remove_matching(&path, b"replacement").is_err());
            assert_eq!(fs::read(&path).unwrap(), b"owned definition");
            remove_matching(&path, b"owned definition").unwrap();
            assert!(!path.exists());
        }

        #[test]
        fn ownership_reader_refuses_symlinks_and_group_writable_files() {
            let dir = TempDir::new("unix-service-ownership");
            let path = dir.path().join("service");
            write_new(&path, b"owned").unwrap();
            let link = dir.path().join("alias");
            symlink(&path, &link).unwrap();
            assert!(read_file(&link).is_err());
            fs::set_permissions(&path, fs::Permissions::from_mode(0o660)).unwrap();
            assert!(read_file(&path).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"owned");
        }

        /// Ubuntu's umask is 002. The umask is process-wide, so the test
        /// runs itself again in a child process that sets it.
        #[test]
        fn missing_service_folders_are_created_without_group_write() {
            const CHILD: &str = "ION_TEST_UMASK_002_CHILD";
            const NAME: &str =
                "unix_autostart::runtime::tests::missing_service_folders_are_created_without_group_write";
            if std::env::var_os(CHILD).is_some() {
                unsafe { libc::umask(0o002) };
                let dir = TempDir::new("unix-service-umask");
                let service = dir.path().join("config/systemd/user/fixture.service");
                write_new(&service, b"owned definition").unwrap();
                for folder in ["config", "config/systemd", "config/systemd/user"] {
                    let mode = fs::metadata(dir.path().join(folder)).unwrap().mode() & 0o777;
                    assert_eq!(mode, 0o755, "{folder}");
                }
                return;
            }
            let _forks = crate::commands::server::FORKS.blocking_read();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([NAME, "--exact", "--test-threads=1", "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        #[test]
        fn a_group_writable_service_folder_is_refused_with_the_fix() {
            let dir = TempDir::new("unix-service-group-write");
            let folder = dir.path().join("user");
            fs::create_dir(&folder).unwrap();
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o775)).unwrap();
            let error = write_new(&folder.join("fixture.service"), b"definition").unwrap_err();
            let value = serde_json::to_value(error).unwrap();
            assert_eq!(value["error"]["code"], "conflict");
            let message = value["error"]["message"].as_str().unwrap();
            assert!(
                message.contains(&format!("chmod go-w '{}'", folder.display())),
                "{message}"
            );
            assert!(!folder.join("fixture.service").exists());
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) use runtime::plant_binding;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use runtime::{
    bound_preset_id, install, legacy_text, rebind, record, status, stop, uninstall,
};
#[cfg(target_os = "linux")]
pub(crate) use runtime::{native_restarts, serving};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rebind_unloads_an_idle_launch_agent_first() {
        // launchd keeps the arguments it loaded: a job loaded at sign-in
        // whose launcher has exited must be unloaded before its plist changes,
        // or the job and its binding disagree until the next sign-in.
        assert_eq!(
            rebind_step(Platform::Macos, true, false),
            RebindStep::UnloadThenReplace
        );
        assert_eq!(
            rebind_step(Platform::Macos, false, false),
            RebindStep::Replace
        );
        // systemd reads the new unit at daemon-reload.
        assert_eq!(
            rebind_step(Platform::Linux, true, false),
            RebindStep::Replace
        );
        assert_eq!(
            rebind_step(Platform::Linux, false, false),
            RebindStep::Replace
        );
        // A running server is never changed under it.
        for platform in [Platform::Linux, Platform::Macos] {
            for exists in [false, true] {
                assert_eq!(rebind_step(platform, exists, true), RebindStep::Refuse);
            }
        }
    }

    #[test]
    fn the_last_exit_code_comes_from_launchd_print() {
        let print = "gui/501/com.ion-llm.app = {\n\tactive count = 0\n\tpath = /Users/a/Library/LaunchAgents/com.ion-llm.app.plist\n\tstate = not running\n\truns = 1\n\tlast exit code = 6\n}\n";
        assert_eq!(launchd_last_exit(print), Some(6));
        assert_eq!(launchd_last_exit("\tlast exit code = 0\n"), Some(0));
        assert_eq!(
            launchd_last_exit("\tlast exit code = (never exited)\n"),
            None
        );
        assert_eq!(launchd_last_exit("\tstate = running\n\tpid = 42\n"), None);
        // Two answers are no answer.
        assert_eq!(
            launchd_last_exit("\tlast exit code = 1\n\tlast exit code = 2\n"),
            None
        );
    }

    #[test]
    fn registering_never_starts_the_server() {
        for platform in [Platform::Linux, Platform::Macos] {
            let commands = registration_commands(platform);
            assert!(commands
                .iter()
                .flatten()
                .all(|word| !matches!(*word, "start" | "restart" | "bootstrap" | "kickstart")));
        }
        assert_eq!(registration_commands(Platform::Linux)[1][0], "enable");
        assert_eq!(
            registration_commands(Platform::Linux)[1][1],
            "ion-llm.service"
        );
    }

    #[test]
    fn native_error_service_definition_validates_user_input() {
        let error = definition(Platform::Linux, "relative/ion-llm", "preset-1").unwrap_err();
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], "validation.failed");
    }

    fn binding(platform: Platform) -> Binding {
        let executable = "/opt/ion/ion-llm".to_owned();
        let preset_id = "preset-1".to_owned();
        Binding {
            version: 1,
            platform,
            uid: 501,
            definition: definition(platform, &executable, &preset_id).unwrap(),
            executable,
            preset_id,
            preset_name: "Big".into(),
            installed_at: "2026-01-01T00:00:00Z".into(),
        }
    }
    /// v0.1.0's app was Ion.app; it is now ion.app. On the default
    /// case-insensitive APFS volume the bound path still names the running
    /// file, so the LaunchAgent keeps working, and a re-bind records the
    /// current path in the plist and the binding. Any other difference is
    /// another copy of ion and is kept, as is every Linux path.
    #[test]
    fn a_macos_rebind_records_the_app_path_whose_case_changed() {
        let old = "/Applications/Ion.app/Contents/MacOS/ion-llm";
        let new = "/Applications/ion.app/Contents/MacOS/ion-llm";
        let same = |_: &str, _: &str| true;
        assert_eq!(
            rebound_executable(Platform::Macos, old, Some(new), same),
            new
        );
        assert_eq!(
            rebound_executable(Platform::Macos, old, Some(new), |_, _| false),
            old,
            "a case-sensitive volume holding both apps keeps the bound one"
        );
        assert_eq!(
            rebound_executable(Platform::Linux, old, Some(new), same),
            old
        );
        assert_eq!(
            rebound_executable(
                Platform::Macos,
                old,
                Some("/Users/u/Applications/ion.app/Contents/MacOS/ion-llm"),
                same
            ),
            old,
            "another copy changes only through Remove and Install"
        );
        assert_eq!(rebound_executable(Platform::Macos, old, None, same), old);
        assert_eq!(
            rebound_executable(Platform::Macos, new, Some(new), same),
            new
        );

        // The rewrite: the new plist and binding run the current path.
        let executable = rebound_executable(Platform::Macos, old, Some(new), same);
        let rebound = Binding {
            definition: definition(Platform::Macos, &executable, "preset-1").unwrap(),
            executable,
            ..binding(Platform::Macos)
        };
        assert!(rebound.validate(Platform::Macos, 501).is_ok());
        assert!(rebound
            .definition
            .contains("<array><string>/Applications/ion.app/Contents/MacOS/ion-llm</string>"));
        let launchctl = format!(
            "gui/501/com.ion-llm.app = {{\npath = /p.plist\nprogram = {new}\narguments = {{\n{new}\n--serve-preset\npreset-1\n}}\n}}\n"
        );
        assert!(launchd_matches(&launchctl, "/p.plist", &rebound));
    }

    #[test]
    fn native_definitions_launch_only_ion_and_preset_id() {
        let linux = definition(Platform::Linux, "/opt/ion/ion-llm", "a$b%p").unwrap();
        assert!(linux.contains("ExecStart=/opt/ion/ion-llm --serve-preset \"a$$b%%p\""));
        assert!(linux.contains("KillMode=control-group"));
        assert!(linux.contains("TimeoutStopSec=5"));
        assert!(!linux.contains("ExecStartPre="));
        assert!(!linux.contains("--model"));
        let mac = definition(
            Platform::Macos,
            "/Applications/ion & Tools.app/Contents/MacOS/ion-llm",
            "x<&\"'",
        )
        .unwrap();
        assert!(mac.contains("ion &amp; Tools.app"));
        assert!(mac.contains("x&lt;&amp;&quot;&apos;"));
        assert!(mac.contains("<key>AbandonProcessGroup</key><false/>"));
        assert!(mac.contains("<key>KeepAlive</key><false/>"));
        assert!(mac.contains("<key>ProcessType</key><string>Interactive</string>"));
        assert!(!mac.contains("mlx_lm"));
        assert!(!mac.contains("--api-key"));
        for platform in [Platform::Linux, Platform::Macos] {
            assert!(definition(platform, "relative/ion-llm", "p1").is_err());
            assert!(definition(platform, "/opt/ion-llm", "bad\nvalue").is_err());
        }
    }
    /// The unit v0.1.0 wrote for `/usr/bin/ion-llm` and preset `p1`, frozen
    /// independently of the derivation.
    const V010_UNIT: &str = concat!(
        "# Generated by Ion; configuration is read at each start.\n",
        "[Unit]\nDescription=Ion preset launcher\n",
        "StartLimitIntervalSec=3600\nStartLimitBurst=4\n\n",
        "[Service]\nType=simple\n",
        "ExecStart=/usr/bin/ion-llm --serve-preset \"p1\"\n",
        "Restart=on-failure\nRestartSec=60\nRestartPreventExitStatus=2 4 5 6 7\n",
        "KillMode=control-group\nTimeoutStopSec=5\nSendSIGKILL=yes\n",
        "UMask=0077\n\n[Install]\nWantedBy=default.target\n",
    );
    /// The unit v0.2.0 wrote for the same executable and preset.
    const V020_UNIT: &str = concat!(
        "# Generated by Ion; configuration is read at each start.\n",
        "[Unit]\nDescription=Ion preset launcher\n",
        "StartLimitIntervalSec=3600\nStartLimitBurst=4\n\n",
        "[Service]\nType=simple\n",
        "ExecStart=/usr/bin/ion-llm --serve-preset \"p1\"\n",
        "KillMode=control-group\nTimeoutStopSec=5\nSendSIGKILL=yes\n",
        "UMask=0077\n\n[Install]\nWantedBy=default.target\n",
    );
    fn released_binding(definition: &str) -> Binding {
        Binding {
            version: 1,
            platform: Platform::Linux,
            uid: 501,
            executable: "/usr/bin/ion-llm".into(),
            preset_id: "p1".into(),
            preset_name: "Big".into(),
            installed_at: "2026-01-01T00:00:00Z".into(),
            definition: definition.into(),
        }
    }
    #[test]
    fn released_capital_units_stay_owned() {
        for unit in [V020_UNIT, V010_UNIT] {
            let saved = released_binding(unit);
            assert!(saved.validate(Platform::Linux, 501).is_ok(), "{unit}");
            assert!(saved.validate(Platform::Linux, 502).is_err(), "{unit}");
            let edited = released_binding(&unit.replace("TimeoutStopSec=5", "TimeoutStopSec=6"));
            assert_ne!(edited.definition, unit);
            assert!(edited.validate(Platform::Linux, 501).is_err(), "{unit}");
            let mut other_preset = released_binding(unit);
            other_preset.preset_id = "p2".into();
            assert!(
                other_preset.validate(Platform::Linux, 501).is_err(),
                "{unit}"
            );
        }
    }
    #[test]
    fn v010_capital_unit_keeps_native_restarts() {
        let saved = released_binding(V010_UNIT);
        assert!(saved.validate(Platform::Linux, 501).is_ok());
        let native = native_restart_in_unit(&saved.definition);
        assert!(native);
        // The launcher serves once and leaves restarts to systemd.
        assert_eq!(crate::launcher::recovery_limit(Some(true), native), 1);
        let current = released_binding(V020_UNIT);
        assert!(current.validate(Platform::Linux, 501).is_ok());
        assert!(!native_restart_in_unit(&current.definition));
    }
    #[test]
    fn the_unit_leaves_restarts_to_the_launcher_and_v010_units_stay_owned() {
        let unit = definition(Platform::Linux, "/usr/bin/ion-llm", "p1").unwrap();
        assert!(!unit.contains("Restart="));
        assert!(!native_restart_in_unit(&unit));
        let previous = previous_definitions(Platform::Linux, "/usr/bin/ion-llm", "p1").unwrap();
        let v010 = previous
            .iter()
            .find(|d| d.as_str() == V010_UNIT)
            .expect("v0.1.0 unit accepted");
        assert!(native_restart_in_unit(v010));
        assert!(previous
            .iter()
            .any(|d| d.contains("RestartPreventExitStatus=2 4 5\n")));
    }
    #[test]
    fn older_and_v010_units_validate_but_edits_do_not() {
        let mut saved = binding(Platform::Linux);
        for definition in
            previous_definitions(Platform::Linux, "/opt/ion/ion-llm", "preset-1").unwrap()
        {
            saved.definition = definition.clone();
            assert!(saved.validate(Platform::Linux, 501).is_ok());
            // An edit every form contains, so none of them passes unchanged.
            saved.definition = definition.replace("TimeoutStopSec=5", "TimeoutStopSec=6");
            assert_ne!(saved.definition, definition);
            assert!(saved.validate(Platform::Linux, 501).is_err());
        }
        saved.definition = saved.definition.replace("2 4 5\n", "2 4\n");
        assert!(saved.validate(Platform::Linux, 501).is_err());
    }
    #[test]
    fn macos_current_and_exact_previous_scheduling_definitions_stay_owned() {
        let current = binding(Platform::Macos);
        // Freeze the previous generated plist independently of the migration helper.
        let previous = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n",
            "<plist version=\"1.0\"><dict>\n",
            "<key>Label</key><string>com.ion-llm.app</string>\n",
            "<key>ProgramArguments</key><array><string>/opt/ion/ion-llm</string>",
            "<string>--serve-preset</string><string>preset-1</string></array>\n",
            "<key>RunAtLoad</key><true/>\n",
            "<key>KeepAlive</key><false/>\n",
            "<key>ExitTimeOut</key><integer>5</integer>\n",
            "<key>AbandonProcessGroup</key><false/>\n",
            "<key>ProcessType</key><string>Background</string>\n",
            "<key>Umask</key><integer>63</integer>\n",
            "</dict></plist>\n",
        );
        assert_eq!(
            previous_definitions(Platform::Macos, &current.executable, &current.preset_id).unwrap(),
            vec![previous.to_string()]
        );
        for definition in [current.definition.as_str(), previous] {
            let mut saved = current.clone();
            saved.definition = definition.into();
            assert!(saved.validate(Platform::Macos, 501).is_ok());
            assert!(saved.validate(Platform::Macos, 502).is_err());
            assert!(saved.validate(Platform::Linux, 501).is_err());
            for (original, replacement) in [
                ("/opt/ion/ion-llm", "/opt/Other/ion-llm"),
                ("preset-1", "preset-2"),
                (
                    "<key>KeepAlive</key><false/>",
                    "<key>KeepAlive</key><true/>",
                ),
                (
                    "<key>AbandonProcessGroup</key><false/>",
                    "<key>AbandonProcessGroup</key><true/>",
                ),
                (
                    "<key>Umask</key><integer>63</integer>",
                    "<key>Umask</key><integer>0</integer>",
                ),
            ] {
                saved.definition = definition.replace(original, replacement);
                assert!(saved.validate(Platform::Macos, 501).is_err(), "{original}");
            }
            saved.definition = definition
                .replace("Background", "Adaptive")
                .replace("Interactive", "Adaptive");
            assert!(saved.validate(Platform::Macos, 501).is_err());
            saved.definition = definition.replace(
                "</dict></plist>",
                "<key>EnvironmentVariables</key><dict/></dict></plist>",
            );
            assert!(saved.validate(Platform::Macos, 501).is_err());
        }
    }

    #[test]
    fn only_vendor_drop_ins_leave_the_unit_owned() {
        assert!(vendor_drop_ins_only(""));
        assert!(vendor_drop_ins_only(
            "/usr/lib/systemd/user/service.d/10-timeout-abort.conf"
        ));
        assert!(vendor_drop_ins_only(
            "/etc/systemd/user/service.d/10-timeout-abort.conf /usr/local/lib/systemd/user/service.d/x.conf"
        ));
        for refused in [
            "/home/u/.config/systemd/user/ion-llm.service.d/override.conf",
            "/run/user/1000/systemd/transient/ion-llm.service.d/50-x.conf",
            "/usr/lib/systemd/user/service.d/a.conf /home/u/.config/systemd/user/ion-llm.service.d/b.conf",
            "/etc/systemd/user/../../../home/u/x.conf",
            "/home/u/.config/systemd/user/ion-llm.service.d/a /etc/systemd/user/b.conf",
            "/usr/lib/systemd/user-x/service.d/a.conf",
        ] {
            assert!(!vendor_drop_ins_only(refused), "{refused}");
        }
    }
    #[test]
    fn binding_refuses_other_owner_platform_or_changed_command() {
        let mut saved = binding(Platform::Linux);
        assert!(saved.validate(Platform::Linux, 501).is_ok());
        assert!(saved.validate(Platform::Linux, 502).is_err());
        assert!(saved.validate(Platform::Macos, 501).is_err());
        saved.definition.push_str("ExecStartPost=/bin/other\n");
        assert!(saved.validate(Platform::Linux, 501).is_err());
    }
    #[test]
    fn launchd_ownership_requires_exact_program_path_and_argument_block() {
        let saved = binding(Platform::Macos);
        let text = "gui/501/com.ion-llm.app = {\npath = /Users/test/Library/LaunchAgents/com.ion-llm.app.plist\nprogram = /opt/ion/ion-llm\narguments = {\n/opt/ion/ion-llm\n--serve-preset\npreset-1\n}\nstate = running\npid = 123\n}\n";
        let path = "/Users/test/Library/LaunchAgents/com.ion-llm.app.plist";
        assert!(launchd_matches(text, path, &saved));
        assert!(!launchd_matches(
            &text.replace("preset-1", "different"),
            path,
            &saved
        ));
        assert!(!launchd_matches(
            &text.replace("program = /opt/ion/ion-llm", "program = /bin/other"),
            path,
            &saved
        ));
        assert!(!launchd_matches(
            text,
            "/elsewhere/com.ion-llm.app.plist",
            &saved
        ));
        assert!(!launchd_matches(
            &format!("{text}program = /opt/ion/ion-llm\n"),
            path,
            &saved
        ));
    }
}
