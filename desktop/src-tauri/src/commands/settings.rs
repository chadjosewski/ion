use serde::{Deserialize, Serialize};
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::time::Duration;
use tauri::State;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use tokio::process::Command;

use crate::commands::presets;
use crate::paths::{self, PathSettings};
use crate::state::AppState;
use crate::{HerdError, HerdResult};

#[cfg(target_os = "macos")]
const LAUNCHAGENT_LABEL: &str = "com.herd.app";
#[cfg(target_os = "macos")]
const LAUNCHAGENT_FILE: &str = "com.herd.app.plist";

#[cfg(target_os = "linux")]
const SYSTEMD_UNIT: &str = "herd-server.service";

// ========================================================================
// Types
// ========================================================================

/// Missing keys fall back to `Settings::default()`, so older settings.json files load.
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub default_host: String,
    pub default_port: u16,
    /// Explicit llama-server binary; None searches PATH and the build trees.
    pub llama_server_path: Option<String>,
    /// llama.cpp defaults, used when a preset/config leaves them unset. Ignored by MLX.
    pub ctx_size: Option<u32>,
    pub n_gpu_layers: Option<i32>,
    pub threads: Option<u32>,
    pub extra_args: Option<String>,
    /// Add flash attention, mmap off (--load-mode none or --no-mmap) and
    /// --log-prefix, each in the form the llama-server binary's --help shows
    /// it accepts. Off adds none of them and runs no --help. Ignored by MLX.
    pub recommended_flags: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_host: "127.0.0.1".into(),
            default_port: 8080,
            llama_server_path: None,
            ctx_size: Some(if cfg!(windows) { 16384 } else { 32768 }),
            n_gpu_layers: if cfg!(windows) { None } else { Some(999) },
            threads: None,
            extra_args: None,
            recommended_flags: true,
        }
    }
}

/// Login auto-start state: LaunchAgent, systemd user unit or Windows scheduled task.
#[derive(Debug, Serialize)]
pub struct AutostartStatus {
    pub kind: String, // "launchagent" | "systemd" | "scheduledtask" | "unsupported"
    pub installed: bool,
    pub path: String,
    pub label: String,
    /// launchctl list succeeds (macOS) / the unit's ActiveState is active (Linux).
    pub loaded: bool,
    /// Windows launcher state, distinct from an engine endpoint becoming ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_running: Option<bool>,
    pub bound_preset_name: Option<String>,
    /// systemd: the installed unit as `systemctl --user show` reports it; None
    /// when the user manager cannot be reached.
    pub unit: Option<unit::UnitState>,
    /// systemd: why the Linux-AMD TUI's llama-server.service conflicts with
    /// Herd's unit, when it is enabled or running.
    pub conflict: Option<String>,
    /// systemd: how long each start of the unit waits for llama-server and
    /// the model to appear, in seconds.
    pub file_wait_secs: Option<u64>,
}

/// What `install_autostart` did.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AutostartInstall {
    /// Installed. `note` says when the server starts if it did not start now.
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux", windows)), allow(dead_code))]
    Installed {
        autostart: AutostartStatus,
        note: Option<String>,
    },
    /// Nothing changed: the Linux-AMD TUI's llama-server.service is enabled or
    /// running. Install again with `confirm_conflict` to go ahead anyway.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    ConfirmConflict {
        autostart: AutostartStatus,
        conflict: String,
    },
}

/// Herd's auto-start job, found serving on a port.
#[derive(Debug, Serialize)]
pub struct AutostartServer {
    /// "herd-server.service" (Linux) or "com.herd.app" (macOS).
    pub label: String,
    pub preset_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EnvironmentInfo {
    pub models_dir: String,
    /// Python venv used by mlx_lm (macOS only).
    pub venv_path: Option<String>,
    /// Resolved llama-server binary (llama.cpp platforms only).
    pub llama_server_path: Option<String>,
    pub presets_path: String,
    pub settings_path: String,
    pub app_version: String,
}

// ========================================================================
// Storage helpers
// ========================================================================

fn load_settings_internal() -> HerdResult<Settings> {
    let configured = paths::configured()?;
    let path = paths::settings_path()?;
    let mut settings = match fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && configured.is_none() => Settings::default(),
        Err(e) => return Err(HerdError::System(format!("Cannot read settings at {}: {e}", path.display()))),
        Ok(contents) if contents.trim().is_empty() && configured.is_none() => Settings::default(),
        Ok(contents) => serde_json::from_str(&contents)
            .map_err(|e| HerdError::System(format!("settings parse error: {e}")))?,
    };
    if let Some(configured) = configured {
        settings.llama_server_path = configured.llama_server_path;
    }
    Ok(settings)
}

fn save_settings_internal(s: &Settings) -> HerdResult<()> {
    let configured = paths::configured()?;
    if s.llama_server_path != load_settings_internal()?.llama_server_path {
        return Err(HerdError::System("The engine path changed. Reload Settings and use Save paths to change it.".into()));
    }
    if configured.is_none() {
        fs::create_dir_all(paths::default_config_dir()?)?;
    }
    let path = paths::settings_path()?;
    let previous = match fs::read_to_string(&path) {
        Ok(contents) => Some(contents),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && configured.is_none() => None,
        Err(e) => return Err(e.into()),
    };
    paths::atomic_write(&path, &merge_settings(previous.as_deref(), s)?)
}

fn merge_settings(previous: Option<&str>, settings: &Settings) -> HerdResult<Vec<u8>> {
    let mut document = match previous.filter(|s| !s.trim().is_empty()) {
        Some(json) => serde_json::from_str::<serde_json::Value>(json)
            .map_err(|e| HerdError::System(format!("settings parse error: {e}")))?,
        None => serde_json::json!({}),
    };
    let object = document.as_object_mut()
        .ok_or_else(|| HerdError::System("settings must contain a JSON object".into()))?;
    let updates = serde_json::to_value(settings)
        .map_err(|e| HerdError::System(format!("settings serialization: {e}")))?;
    if let Some(updates) = updates.as_object() {
        object.extend(updates.clone());
    }
    serde_json::to_vec_pretty(&document)
        .map_err(|e| HerdError::System(format!("settings serialization: {e}")))
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn default_preset_config() -> HerdResult<presets::Preset> {
    let store = presets::list_presets_sync()?;
    let default_id = store
        .default_id
        .ok_or_else(|| HerdError::System("no default preset set".into()))?;
    store
        .presets
        .into_iter()
        .find(|p| p.id == default_id)
        .ok_or_else(|| HerdError::System("default preset not found".into()))
}

/// Read back the preset name embedded as a `<marker> name` comment line.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn read_bound_preset(path: &PathBuf, marker: &str, suffix: &str) -> Option<String> {
    fs::read_to_string(path).ok().and_then(|s| {
        s.lines().find(|l| l.contains(marker)).map(|l| {
            let rest = l.trim().trim_start_matches(marker);
            let rest = if suffix.is_empty() {
                rest
            } else {
                rest.trim_end_matches(suffix)
            };
            rest.trim().to_string()
        })
    })
}

// ========================================================================
// Settings commands
// ========================================================================

pub fn get_settings_sync() -> HerdResult<Settings> {
    let _storage = paths::storage_mutex().lock()
        .map_err(|_| HerdError::System("storage lock unavailable".into()))?;
    load_settings_internal()
}

#[tauri::command]
pub async fn get_settings() -> HerdResult<Settings> {
    blocking(get_settings_sync).await
}

#[tauri::command]
pub async fn update_settings(settings: Settings) -> HerdResult<Settings> {
    blocking(move || {
        let _storage = paths::storage_mutex().lock()
            .map_err(|_| HerdError::System("storage lock unavailable".into()))?;
        save_settings_internal(&settings)?;
        Ok(settings)
    }).await
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> HerdResult<T> + Send + 'static) -> HerdResult<T> {
    tokio::task::spawn_blocking(work).await
        .map_err(|e| HerdError::System(format!("settings operation failed: {e}")))?
}

/// Does not access the selected model directory, so an offline share remains editable.
fn get_paths_internal() -> HerdResult<PathSettings> {
    if let Some(configured) = paths::configured()? {
        return Ok(configured);
    }
    let home = dirs::home_dir().ok_or_else(|| HerdError::System("no home dir".into()))?;
    let defaults = paths::default_config_dir()?;
    // Preserve first-run creation of the fixed bootstrap parent only.
    fs::create_dir_all(&defaults)?;
    Ok(PathSettings {
        models_dir: home.join("models").to_string_lossy().into_owned(),
        venv_path: None,
        llama_server_path: load_settings_internal()?.llama_server_path,
        presets_path: defaults.join("presets.json").to_string_lossy().into_owned(),
        settings_path: defaults.join("settings.json").to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn get_paths() -> HerdResult<PathSettings> {
    blocking(|| {
        let _storage = paths::storage_mutex().lock()
            .map_err(|_| HerdError::System("storage lock unavailable".into()))?;
        get_paths_internal()
    }).await
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PathsUpdate {
    Saved { paths: PathSettings },
    ConfirmMigration { paths: PathSettings },
}

#[tauri::command]
pub async fn update_paths(paths: PathSettings, confirm_migration: bool, state: State<'_, AppState>) -> HerdResult<PathsUpdate> {
    let admission = state.path_change_lock.clone().lock_owned().await;
    if state.server.lock().await.start_blocker().is_some() {
        return Err(HerdError::System("Stop the server before changing paths.".into()));
    }
    blocking(move || {
        // Keep admission locked even if the invoking window disappears during I/O.
        let _admission = admission;
        let _storage = crate::paths::storage_mutex().lock()
            .map_err(|_| HerdError::System("storage lock unavailable".into()))?;
        if crate::commands::models::any_download_active() {
            return Err(HerdError::System("Wait for downloads to finish before changing paths.".into()));
        }
        let paths = crate::paths::validate_paths(paths)?;
        if !confirm_migration && crate::paths::migration_required(&paths)? {
            return Ok(PathsUpdate::ConfirmMigration { paths });
        }
        Ok(PathsUpdate::Saved { paths: crate::paths::save_paths(paths)? })
    }).await
}

#[tauri::command]
pub async fn get_environment_info() -> HerdResult<EnvironmentInfo> {
    blocking(|| {
        let _storage = paths::storage_mutex().lock()
            .map_err(|_| HerdError::System("storage lock unavailable".into()))?;
        let paths = get_paths_internal()?;
        #[cfg(target_os = "macos")]
        let venv_path = paths.venv_path.clone().or_else(|| dirs::home_dir()
            .map(|h| h.join("traveller-referee-env").to_string_lossy().into_owned()));
        #[cfg(not(target_os = "macos"))]
        let venv_path = None;
        #[cfg(target_os = "macos")]
        let llama_server_path = None;
        #[cfg(not(target_os = "macos"))]
        let llama_server_path = crate::engine::llamacpp::find_llama_server(paths.llama_server_path.as_deref())
            .map(|p| p.to_string_lossy().into_owned());
        Ok(EnvironmentInfo {
            models_dir: paths.models_dir,
            venv_path,
            llama_server_path,
            presets_path: paths.presets_path,
            settings_path: paths.settings_path,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        })
    }).await
}

/// How Start reads an extra-arguments value (`check_extra_args`).
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct ExtraArgsCheck {
    /// Why Start would refuse it, phrased to follow "These arguments", e.g.
    /// "have an unclosed quote."; None when it would not.
    pub problem: Option<String>,
    /// Set when Start splits it into other words than at whitespace alone,
    /// as Herd split extra arguments before quotes counted.
    pub resplit: Option<Resplit>,
}

/// The words of a value that splits otherwise since quotes count.
#[cfg_attr(target_os = "macos", allow(dead_code))]
#[derive(Debug, PartialEq, Serialize)]
pub struct Resplit {
    /// The words Start passes now.
    pub now: Vec<String>,
    /// The words of the whitespace split.
    pub before: Vec<String>,
}

/// How Start reads this extra-arguments value. The forms check what is
/// typed and what was saved, so a value that worked before quotes were
/// honoured (bare JSON) is flagged before a launch fails, and a saved one
/// that splits otherwise now is pointed out.
#[tauri::command]
pub fn check_extra_args(value: String) -> ExtraArgsCheck {
    extra_args_check(&value)
}

#[cfg(not(target_os = "macos"))]
fn extra_args_check(value: &str) -> ExtraArgsCheck {
    use crate::engine::llamacpp::{extra_args_words, resplit};
    match extra_args_words(value) {
        Err(why) => ExtraArgsCheck {
            problem: Some(why),
            resplit: None,
        },
        Ok(_) => ExtraArgsCheck {
            problem: None,
            resplit: resplit(value).map(|(now, before)| Resplit { now, before }),
        },
    }
}

/// MLX takes no extra arguments.
#[cfg(target_os = "macos")]
fn extra_args_check(_value: &str) -> ExtraArgsCheck {
    ExtraArgsCheck::default()
}

#[tauri::command]
pub async fn get_hf_auth_status() -> HerdResult<crate::hf_auth::AuthStatus> {
    blocking(crate::hf_auth::status).await
}

#[tauri::command]
pub async fn save_hf_token(token: String) -> HerdResult<crate::hf_auth::AuthStatus> {
    blocking(move || crate::hf_auth::save_token(&token)).await
}

#[tauri::command]
pub async fn clear_hf_token() -> HerdResult<crate::hf_auth::AuthStatus> {
    blocking(crate::hf_auth::clear_token).await
}

#[tauri::command]
pub async fn clear_all_presets() -> HerdResult<()> {
    blocking(presets::clear_store).await
}

// ========================================================================
// Auto-start commands
// ========================================================================
//
// Async, because systemctl and launchctl block: Tauri runs synchronous
// commands on the main thread.

#[tauri::command]
pub async fn get_autostart_status(state: State<'_, AppState>) -> HerdResult<AutostartStatus> {
    #[cfg(windows)]
    {
        let mut status = autostart_status().await?;
        if state.server.lock().await.snapshot().phase != crate::state::ServerPhase::Stopped {
            status.loaded = false;
        }
        Ok(status)
    }
    #[cfg(not(windows))]
    {
        let _ = state;
        autostart_status().await
    }
}

#[tauri::command]
pub async fn install_autostart(
    state: State<'_, AppState>,
    confirm_conflict: bool,
) -> HerdResult<AutostartInstall> {
    // Every platform applies the persisted bind confirmation before writing or
    // registering an auto-start job. The Windows launcher repeats it at sign-in.
    tokio::time::timeout(std::time::Duration::from_secs(10), blocking(|| {
        let store = presets::list_presets_readonly()?;
        let id = store.default_id.ok_or_else(|| HerdError::System("no default preset set".into()))?;
        let preset = store.presets.into_iter().find(|preset| preset.id == id)
            .ok_or_else(|| HerdError::System("default preset not found".into()))?;
        crate::net::validate_preset_for_autostart(&preset, &preset.server_config())
    })).await.map_err(|_| HerdError::System("auto-start bind check timed out; no job was changed".into()))??;
    install_autostart_impl(&state, confirm_conflict).await
}

#[tauri::command]
pub async fn uninstall_autostart() -> HerdResult<AutostartStatus> {
    uninstall_autostart_impl().await
}

/// Stop the auto-start job's server. It stays installed, so it starts again
/// at the next login.
#[tauri::command]
pub async fn stop_autostart_server() -> HerdResult<()> {
    stop_autostart_impl().await
}

/// Herd's auto-start job when it is what listens at `peer`. Matched by the
/// job's main process, so another server on the port (the TUI's unit, another
/// app) is never taken for it.
pub(crate) async fn autostart_serving(peer: SocketAddr) -> Option<AutostartServer> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let pid = autostart_main_pid().await?;
        if !pid_listens_on(pid, peer).await {
            return None;
        }
        #[cfg(target_os = "linux")]
        let (path, marker, suffix, label) =
            (systemd_unit_path().ok()?, "# herd-preset:", "", SYSTEMD_UNIT);
        #[cfg(target_os = "macos")]
        let (path, marker, suffix, label) = (
            launchagent_plist_path().ok()?,
            "<!-- herd-preset:",
            "-->",
            LAUNCHAGENT_LABEL,
        );
        Some(AutostartServer {
            label: label.to_string(),
            preset_name: read_bound_preset(&path, marker, suffix),
        })
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = peer;
        None
    }
}

// ------------------------------------------------------------------------
// macOS: LaunchAgent
// ------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn launchagent_plist_path() -> HerdResult<PathBuf> {
    let dir = dirs::home_dir()
        .ok_or_else(|| HerdError::System("no home dir".into()))?
        .join("Library/LaunchAgents");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(LAUNCHAGENT_FILE))
}

#[cfg(target_os = "macos")]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(target_os = "macos")]
pub(crate) async fn autostart_status() -> HerdResult<AutostartStatus> {
    let plist_path = launchagent_plist_path()?;
    let installed = plist_path.exists();

    // Check launchctl list for the label
    let loaded = if installed {
        Command::new("launchctl")
            .args(["list", LAUNCHAGENT_LABEL])
            .output()
            .await
            .map(|o| o.status.success())
            .unwrap_or(false)
    } else {
        false
    };

    // Read the bound preset name out of the plist (we embed it as a comment)
    let bound_preset_name = if installed {
        read_bound_preset(&plist_path, "<!-- herd-preset:", "-->")
    } else {
        None
    };

    Ok(AutostartStatus {
        kind: "launchagent".into(),
        installed,
        path: plist_path.to_string_lossy().into_owned(),
        label: LAUNCHAGENT_LABEL.to_string(),
        loaded,
        task_running: None,
        bound_preset_name,
        unit: None,
        conflict: None,
        file_wait_secs: None,
    })
}

#[cfg(target_os = "macos")]
async fn install_autostart_impl(
    _state: &AppState,
    _confirm_conflict: bool,
) -> HerdResult<AutostartInstall> {
    let preset = tokio::time::timeout(std::time::Duration::from_secs(10), blocking(|| {
        let preset = default_preset_config()?;
        crate::net::validate_preset_for_autostart(&preset, &preset.server_config())?;
        Ok(preset)
    })).await.map_err(|_| HerdError::System("auto-start bind check timed out; no job was changed".into()))??;

    let python = blocking(autostart_python).await?;

    let plist_path = launchagent_plist_path()?;

    // Build plist with embedded comment so we can read back which preset is bound
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- herd-preset: {preset_name} -->
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{python}</string>
        <string>-m</string>
        <string>mlx_lm.server</string>
        <string>--model</string>
        <string>{model}</string>
        <string>--host</string>
        <string>{host}</string>
        <string>--port</string>
        <string>{port}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>/tmp/herd-server.log</string>
    <key>StandardErrorPath</key>
    <string>/tmp/herd-server.err</string>
</dict>
</plist>
"#,
        preset_name = xml_escape(&preset.name),
        label = LAUNCHAGENT_LABEL,
        python = xml_escape(&python.to_string_lossy()),
        model = xml_escape(&preset.model_path),
        host = xml_escape(&preset.host),
        port = preset.port,
    );

    fs::write(&plist_path, plist)?;

    // Try to load it with launchctl. Use `bootstrap gui/<uid>` on newer macOS,
    // fall back to plain `load` on older versions.
    let uid = unsafe { libc_getuid() };
    let domain = format!("gui/{uid}");

    let bootstrap_ok = Command::new("launchctl")
        .args(["bootstrap", &domain, plist_path.to_string_lossy().as_ref()])
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false);

    if !bootstrap_ok {
        // Ignore failure silently here; some macOS versions return non-zero if already loaded
        let _ = Command::new("launchctl")
            .args(["load", plist_path.to_string_lossy().as_ref()])
            .status()
            .await;
    }

    Ok(AutostartInstall::Installed {
        autostart: autostart_status().await?,
        note: None,
    })
}

/// The configured environment may live on a network share.
#[cfg(target_os = "macos")]
fn autostart_python() -> HerdResult<PathBuf> {
    let python = crate::engine::mlx::try_venv_dir()?
        .ok_or_else(|| HerdError::System("no home dir".into()))?
        .join("bin/python");
    if !python.exists() {
        return Err(HerdError::System(format!(
            "venv python not found at {}. Run setup first.",
            python.display()
        )));
    }
    Ok(python)
}

#[cfg(target_os = "macos")]
async fn uninstall_autostart_impl() -> HerdResult<AutostartStatus> {
    let plist_path = launchagent_plist_path()?;

    if plist_path.exists() {
        let uid = unsafe { libc_getuid() };
        let domain = format!("gui/{uid}");
        // bootout (modern) then fallback to unload
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("{domain}/{LAUNCHAGENT_LABEL}")])
            .status()
            .await;
        let _ = Command::new("launchctl")
            .args(["unload", plist_path.to_string_lossy().as_ref()])
            .status()
            .await;
        fs::remove_file(&plist_path)?;
    }

    autostart_status().await
}

/// How long launchctl or lsof may take during the port poll.
#[cfg(target_os = "macos")]
const LAUNCHD_QUERY_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a stop waits for the booted-out server to exit.
#[cfg(target_os = "macos")]
const AUTOSTART_EXIT_WAIT: Duration = Duration::from_secs(15);

/// `program args` with its output, or None when it fails to run in time.
#[cfg(target_os = "macos")]
async fn query_output(program: &str, args: &[&str]) -> Option<std::process::Output> {
    let run = Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    tokio::time::timeout(LAUNCHD_QUERY_TIMEOUT, run).await.ok()?.ok()
}

/// The job's PID, from `launchctl list <label>`; None when it is not running.
#[cfg(target_os = "macos")]
async fn autostart_main_pid() -> Option<u32> {
    let out = query_output("launchctl", &["list", LAUNCHAGENT_LABEL]).await?;
    if !out.status.success() {
        return None;
    }
    serving::launchctl_pid(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(target_os = "macos")]
async fn pid_listens_on(pid: u32, peer: SocketAddr) -> bool {
    let pid = pid.to_string();
    let family = if peer.is_ipv4() { 4 } else { 6 };
    let selector = format!("-i{family}TCP:{}", peer.port());
    query_output("lsof", &["-nP", "-a", "-p", &pid, &selector, "-sTCP:LISTEN", "-Fn"])
        .await
        .is_some_and(|o| o.status.success() && serving::lsof_listens_on(&String::from_utf8_lossy(&o.stdout), peer))
}

/// The job has KeepAlive, so `launchctl stop` would only restart it: boot it
/// out instead. The plist stays and loads again at the next login.
#[cfg(target_os = "macos")]
async fn stop_autostart_impl() -> HerdResult<()> {
    let pid = autostart_main_pid().await;
    booted_out().await?;
    // bootout returns once the job is unloaded, while the server may still
    // hold the port: until it exits, the poll would show it as external.
    if let Some(pid) = pid {
        let deadline = tokio::time::Instant::now() + AUTOSTART_EXIT_WAIT;
        while unsafe { kill(pid as i32, 0) } == 0 && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
async fn booted_out() -> HerdResult<()> {
    let uid = unsafe { libc_getuid() };
    let booted_out = Command::new("launchctl")
        .args(["bootout", &format!("gui/{uid}/{LAUNCHAGENT_LABEL}")])
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false);
    if booted_out {
        return Ok(());
    }
    let plist_path = launchagent_plist_path()?;
    let unloaded = Command::new("launchctl")
        .args(["unload", plist_path.to_string_lossy().as_ref()])
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false);
    if unloaded {
        Ok(())
    } else {
        Err(HerdError::System(format!(
            "launchctl could not stop {LAUNCHAGENT_LABEL}. Check /tmp/herd-server.err"
        )))
    }
}

// Minimal libc shims — avoid adding the libc crate for two calls.
#[cfg(target_os = "macos")]
extern "C" {
    fn getuid() -> u32;
    fn kill(pid: i32, sig: i32) -> i32;
}

#[cfg(target_os = "macos")]
unsafe fn libc_getuid() -> u32 {
    getuid()
}

// ------------------------------------------------------------------------
// Linux: systemd user unit
// ------------------------------------------------------------------------

/// The Linux-AMD TUI's unit (common.sh install_systemd_service). It runs its
/// own llama-server, on port 8080 by default like Herd's.
#[cfg(target_os = "linux")]
const TUI_UNIT: &str = "llama-server.service";

/// How long one `systemctl --user` call may take.
#[cfg(target_os = "linux")]
const SYSTEMCTL_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a freshly started unit runs before its state is read, so a
/// server that fails at once shows as failed rather than running.
#[cfg(target_os = "linux")]
const START_SETTLE: Duration = Duration::from_secs(1);

/// The installed auto-start file's text, or None when none is installed.
pub(crate) fn autostart_text() -> Option<String> {
    #[cfg(target_os = "linux")]
    let path = systemd_unit_path().ok()?;
    #[cfg(target_os = "macos")]
    let path = launchagent_plist_path().ok()?;
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let path = PathBuf::new();
    fs::read_to_string(path).ok()
}

#[cfg(target_os = "linux")]
fn systemd_unit_path() -> HerdResult<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or_else(|| HerdError::System("no config dir".into()))?
        .join("systemd/user");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(SYSTEMD_UNIT))
}

/// `systemctl --user <args>` with its output captured, or why it did not run.
#[cfg(target_os = "linux")]
async fn systemctl_user(args: &[&str]) -> Result<std::process::Output, String> {
    let run = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(SYSTEMCTL_TIMEOUT, run).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(format!("systemctl --user {}: {e}", args.join(" "))),
        Err(_) => Err(format!(
            "systemctl --user {} did not finish within {} s",
            args.join(" "),
            SYSTEMCTL_TIMEOUT.as_secs()
        )),
    }
}

/// `systemctl --user <args>`, which must succeed. The error carries
/// systemctl's own message, then `hint`.
#[cfg(target_os = "linux")]
async fn systemctl_ok(args: &[&str], hint: &str) -> HerdResult<()> {
    let out = systemctl_user(args)
        .await
        .map_err(|e| HerdError::System(format!("{e}. {hint}")))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let why = match stderr.trim() {
        "" => String::new(),
        msg => format!(": {msg}"),
    };
    Err(HerdError::System(format!(
        "systemctl --user {} failed{why}. {hint}",
        args.join(" ")
    )))
}

/// Herd's unit and the TUI's, as `systemctl --user show` reports them. Empty
/// when the user manager cannot be reached.
#[cfg(target_os = "linux")]
async fn unit_states() -> std::collections::BTreeMap<String, unit::UnitState> {
    let show = [
        "show",
        SYSTEMD_UNIT,
        TUI_UNIT,
        "--property=Id,LoadState,ActiveState,SubState,Result,UnitFileState,ExecMainPID",
    ];
    match systemctl_user(&show).await {
        Ok(out) if out.status.success() => unit::parse_show(&String::from_utf8_lossy(&out.stdout)),
        _ => Default::default(),
    }
}

/// The unit's main process; None when it is not running.
#[cfg(target_os = "linux")]
async fn autostart_main_pid() -> Option<u32> {
    let out = systemctl_user(&["show", SYSTEMD_UNIT, "--property=MainPID", "--value"])
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .ok()
        .filter(|&pid| pid != 0)
}

/// `pid` holds a socket listening at `peer`: the listeners' inodes from
/// /proc/net/tcp{,6}, matched against the process's fds.
#[cfg(target_os = "linux")]
async fn pid_listens_on(pid: u32, peer: SocketAddr) -> bool {
    tokio::task::spawn_blocking(move || {
        let inodes: Vec<u64> = ["/proc/net/tcp", "/proc/net/tcp6"]
            .iter()
            .filter_map(|table| fs::read_to_string(table).ok())
            .flat_map(|text| serving::listen_inodes(&text, peer))
            .collect();
        if inodes.is_empty() {
            return false;
        }
        let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
            return false;
        };
        fds.flatten()
            .filter_map(|fd| fs::read_link(fd.path()).ok())
            .filter_map(|link| serving::socket_inode(&link.to_string_lossy()))
            .any(|inode| inodes.contains(&inode))
    }).await.unwrap_or(false)
}

/// The unit stays enabled, so it starts again at the next login.
#[cfg(target_os = "linux")]
async fn stop_autostart_impl() -> HerdResult<()> {
    systemctl_ok(
        &["stop", SYSTEMD_UNIT],
        &format!("Check: journalctl --user -u {SYSTEMD_UNIT}"),
    )
    .await
}

#[cfg(target_os = "linux")]
pub(crate) async fn autostart_status() -> HerdResult<AutostartStatus> {
    let unit_path = systemd_unit_path()?;
    let installed = unit_path.exists();

    let mut states = unit_states().await;
    let unit = states.remove(SYSTEMD_UNIT).filter(|_| installed);
    let conflict = states
        .remove(TUI_UNIT)
        .and_then(|tui| unit::tui_conflict(&tui));

    let bound_preset_name = if installed {
        read_bound_preset(&unit_path, "# herd-preset:", "")
    } else {
        None
    };

    Ok(AutostartStatus {
        kind: "systemd".into(),
        installed,
        path: unit_path.to_string_lossy().into_owned(),
        label: SYSTEMD_UNIT.to_string(),
        loaded: unit.as_ref().is_some_and(|u| u.active_state == "active"),
        task_running: None,
        bound_preset_name,
        unit,
        conflict,
        file_wait_secs: Some(unit::FILE_WAIT_SECS),
    })
}

#[cfg(target_os = "linux")]
async fn install_autostart_impl(
    state: &AppState,
    confirm_conflict: bool,
) -> HerdResult<AutostartInstall> {
    use crate::commands::server::{host_port, port_in_use};
    use crate::state::ServerPhase;

    let preset = blocking(default_preset_config).await?;
    let (host, port) = (preset.host.clone(), preset.port);
    // Building the engine's command can probe llama-server --help, which blocks.
    let unit = tokio::time::timeout(Duration::from_secs(15), tokio::task::spawn_blocking(move || herd_unit_text(&preset)))
        .await.map_err(|_| HerdError::System("auto-start command preparation timed out; no unit was changed".into()))?
        .map_err(|e| HerdError::System(format!("building the unit stopped: {e}")))??;

    let before = autostart_status().await?;
    if let Some(conflict) = before.conflict.clone().filter(|_| !confirm_conflict) {
        return Ok(AutostartInstall::ConfirmConflict {
            autostart: before,
            conflict,
        });
    }

    // Started now, the unit could only fail to bind a port that is taken and
    // restart until its start limit, so it is enabled for the next login. The
    // port check is Start's: connect, then bind.
    let herd_server = state.server.lock().await.snapshot().phase != ServerPhase::Stopped;
    let taken = !herd_server && port_in_use(&host, port).await;

    let unit_path = systemd_unit_path()?;
    fs::write(&unit_path, unit)?;
    systemctl_ok(&["daemon-reload"], "Is a systemd user session running?").await?;
    // systemd keeps a failed result across daemon-reload; the status read
    // below would show the old unit's failure as the new one's.
    let _ = systemctl_user(&["reset-failed", SYSTEMD_UNIT]).await;

    let logs = format!("Check: journalctl --user -u {SYSTEMD_UNIT}");
    systemctl_ok(&["enable", SYSTEMD_UNIT], &logs).await?;
    let note = if herd_server || taken {
        let why = if herd_server {
            "Herd's own server is running".to_string()
        } else {
            format!("{} is already in use", host_port(&host, port))
        };
        Some(format!(
            "Enabled without starting it now: {why}. It starts at your next login. To start \
             it sooner, stop that server, then run: systemctl --user start {SYSTEMD_UNIT}"
        ))
    } else {
        // --no-block: the start job lasts while ExecStartPre waits for files
        // that are missing (up to unit::FILE_WAIT_SECS); the state read after
        // START_SETTLE shows that wait.
        systemctl_ok(&["start", "--no-block", SYSTEMD_UNIT], &logs).await?;
        tokio::time::sleep(START_SETTLE).await;
        None
    };

    Ok(AutostartInstall::Installed {
        autostart: autostart_status().await?,
        note,
    })
}

/// The unit for `preset`, from the engine's own command so it runs what the
/// Server page launches. Blocking: building the command can probe the binary.
#[cfg(target_os = "linux")]
fn herd_unit_text(preset: &presets::Preset) -> HerdResult<String> {
    use crate::commands::server::ServerConfig;
    use crate::engine::{ActiveEngine, InferenceEngine};

    let config = ServerConfig {
        model_path: preset.model_path.clone(),
        host: preset.host.clone(),
        port: preset.port,
        ctx_size: preset.ctx_size,
        n_gpu_layers: preset.n_gpu_layers,
        threads: preset.threads,
        extra_args: preset.extra_args.clone(),
    };
    crate::net::validate_preset_for_autostart(preset, &config)?;
    let cmd = ActiveEngine::build_command(&config)?;
    crate::net::validate_prepared_command(&config, &cmd)?;
    let std_cmd = cmd.as_std();

    // systemd needs an absolute program path. A relative Settings path is
    // relative to Herd's working directory, as when Start launches it.
    let program = std::path::Path::new(std_cmd.get_program());
    let program = if program.is_absolute() {
        program.to_path_buf()
    } else {
        std::env::current_dir()?.join(program)
    };
    let args = std_cmd
        .get_args()
        .map(|a| utf8(a, "llama-server argument"))
        .collect::<HerdResult<Vec<_>>>()?;
    let envs = std_cmd
        .get_envs()
        .filter_map(|(key, value)| Some((key, value?)))
        .map(|(key, value)| {
            Ok((
                utf8(key, "environment variable")?,
                utf8(value, "environment variable")?,
            ))
        })
        .collect::<HerdResult<Vec<_>>>()?;
    unit::unit_text(
        &preset.name,
        &utf8(program.as_os_str(), "llama-server path")?,
        &args,
        &envs,
        &preset.model_path,
    )
}

/// `s` as UTF-8. A unit file is text, and a lossy conversion would point the
/// unit at another file.
#[cfg(target_os = "linux")]
fn utf8(s: &std::ffi::OsStr, what: &str) -> HerdResult<String> {
    s.to_str().map(String::from).ok_or_else(|| {
        HerdError::System(format!(
            "Auto-start cannot write this {what} into a systemd unit, because it is not valid \
             UTF-8: {}",
            s.to_string_lossy()
        ))
    })
}

#[cfg(target_os = "linux")]
async fn uninstall_autostart_impl() -> HerdResult<AutostartStatus> {
    let unit_path = systemd_unit_path()?;

    if unit_path.exists() {
        let _ = systemctl_user(&["disable", "--now", SYSTEMD_UNIT]).await;
        // A stop that timed out leaves the unit failed, and that outlives the file.
        let _ = systemctl_user(&["reset-failed", SYSTEMD_UNIT]).await;
        fs::remove_file(&unit_path)?;
        let _ = systemctl_user(&["daemon-reload"]).await;
    }

    autostart_status().await
}

/// Herd's systemd user unit: its text, the quoting each kind of value needs,
/// and `systemctl show` parsing. Free of I/O, so it is tested on every platform.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod unit {
    use serde::Serialize;
    use std::collections::BTreeMap;

    use crate::{HerdError, HerdResult};

    /// A unit as `systemctl --user show` reports it.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
    pub struct UnitState {
        /// "loaded", or e.g. "not-found" before a daemon-reload.
        pub load_state: String,
        /// "active", "activating" (also between restarts), "inactive", "failed", …
        pub active_state: String,
        /// e.g. "running", "auto-restart", "dead", "failed", or "start-pre"
        /// while ExecStartPre waits for the binary and the model.
        pub sub_state: String,
        /// How the last run ended: "success", "exit-code", "signal", "timeout",
        /// "start-limit-hit", …
        pub result: String,
        /// "enabled", "disabled", "static", …; empty without a unit file.
        pub unit_file_state: String,
        /// The main process (ExecStart) ran in the unit's latest start
        /// (ExecMainPID is set). False until it runs, and after a start that
        /// failed before it, e.g. one that gave up waiting for its files.
        pub main_started: bool,
    }

    impl UnitState {
        /// Starts at login.
        pub fn enabled(&self) -> bool {
            self.unit_file_state.starts_with("enabled")
        }

        /// Running, starting, or waiting to restart after a failure.
        pub fn running(&self) -> bool {
            matches!(
                self.active_state.as_str(),
                "active" | "activating" | "reloading" | "refreshing"
            )
        }

        /// Herd's unit waits for llama-server and the model: in ExecStartPre,
        /// or for its next start after one that ended before llama-server
        /// ran, e.g. one that gave up on them.
        pub fn waits_for_files(&self) -> bool {
            self.sub_state == "start-pre" || (self.sub_state == "auto-restart" && !self.main_started)
        }

        /// Herd's unit failed before llama-server ran: its last start gave
        /// up waiting for llama-server and the model.
        pub fn gave_up_on_files(&self) -> bool {
            self.active_state == "failed" && self.start_gave_up()
        }

        /// The latest start ended before llama-server ran because it gave up
        /// on llama-server and the model: the wait ran out (exit-code) or
        /// systemd's start timeout cut it short (timeout). A start that the
        /// start limit refuses keeps the previous start's result (exit-code
        /// after give-ups, signal after a stop), so start-limit-hit is only
        /// listed for completeness. A stop during the wait (systemctl --user
        /// stop) also ends a start before llama-server runs, with "signal";
        /// that is no give-up.
        fn start_gave_up(&self) -> bool {
            !self.main_started
                && matches!(self.result.as_str(), "exit-code" | "timeout" | "start-limit-hit")
        }
    }

    /// How long one start waits for the program and the model, in seconds;
    /// then it fails and says why in the journal.
    pub const FILE_WAIT_SECS: u64 = 300;

    /// TimeoutStartSec, just above the wait: systemd's own timeout only ends
    /// a wait that hangs, e.g. on a stuck network mount.
    const START_TIMEOUT_SECS: u64 = FILE_WAIT_SECS + 30;

    /// Restart=on-failure starts the unit again after this many seconds.
    const RESTART_SECS: u64 = 5;

    /// At most START_LIMIT_BURST starts per START_LIMIT_INTERVAL_SECS.
    const START_LIMIT_BURST: u64 = 5;
    const START_LIMIT_INTERVAL_SECS: u64 = 3600;

    // A start that waits in vain lasts at most TimeoutStartSec, and the next
    // one comes RestartSec later. START_LIMIT_BURST of them must fit in the
    // window, or files that stay missing would keep the unit waiting without
    // end; and TimeoutStartSec must leave the wait its full time.
    const _: () = assert!(START_TIMEOUT_SECS > FILE_WAIT_SECS);
    const _: () = assert!(
        START_LIMIT_BURST * (START_TIMEOUT_SECS + RESTART_SECS) < START_LIMIT_INTERVAL_SECS
    );

    /// The ExecStartPre script, run as `sh -c WAIT_SCRIPT herd-wait <seconds>
    /// <path>...`: it waits until each path exists, at most <seconds> in all,
    /// and says in the journal what it waits for and finds. When the time is
    /// up it says so and exits 1, which fails that start.
    pub const WAIT_SCRIPT: &str = "limit=$1; shift; waited=0; for f; do [ -e \"$f\" ] && continue; \
                               echo \"herd: waiting up to $limit s for $f (is its drive mounted?)\"; \
                               until [ -e \"$f\" ]; do if [ \"$waited\" -ge \"$limit\" ]; then \
                               echo \"herd: gave up: $f did not appear within $limit s. Mount its \
                               drive, or point Herd's default preset at a model that exists and \
                               install auto-start again.\"; exit 1; fi; sleep 5; \
                               waited=$((waited + 5)); done; echo \"herd: found $f\"; done";

    /// The herd-server.service text; `program` must be absolute.
    ///
    /// There is no After=network.target: that target exists only in the
    /// system manager, and the server binds loopback by default.
    ///
    /// ExecStartPre waits for the program and `model` first: they may sit on
    /// a drive that is mounted after login (~/models linked to a data drive),
    /// and a server started before that would use up its starts at once. The
    /// wait is bounded (FILE_WAIT_SECS), so a start whose files never come,
    /// e.g. for a deleted model, fails with a journal message instead of
    /// holding its start job, and default.target's at login, forever.
    /// TimeoutStartSec is just above it; Type=simple counts the server as
    /// started as soon as ExecStart runs, so it bounds nothing else.
    ///
    /// RestartSec=5 never reaches systemd's default start limit (5 starts in
    /// 10 s), so a failing server would restart forever. systemd counts starts
    /// in fixed windows, so the window has to outlast the failing runs: with
    /// 5 starts per hour, a server that dies within about 12 minutes of each
    /// start, model load included, stops after 5 tries, while a crash now and
    /// then is still restarted. A start that gives up on its files fails and
    /// is restarted too; 5 of those fit in the hour as well, so files that
    /// stay missing stop the unit after about 25 minutes of waiting.
    pub fn unit_text(
        preset_name: &str,
        program: &str,
        args: &[String],
        envs: &[(String, String)],
        model: &str,
    ) -> HerdResult<String> {
        let preset_name = single_line(preset_name, "preset name")?;
        let mut exec = vec![exec_program(program)?];
        for arg in args {
            exec.push(systemd_quote(arg)?);
        }
        let wait_secs = FILE_WAIT_SECS.to_string();
        let mut wait = vec![exec_program("/bin/sh")?];
        for arg in ["-c", WAIT_SCRIPT, "herd-wait", wait_secs.as_str(), program, model] {
            wait.push(systemd_quote(arg)?);
        }
        let mut env_lines = String::new();
        for (key, value) in envs {
            let assignment = systemd_env_quote(&format!("{key}={value}"))?;
            env_lines.push_str(&format!("Environment={assignment}\n"));
        }
        Ok(format!(
            "# herd-preset: {preset_name}\n\
             [Unit]\n\
             Description=Herd inference server\n\
             StartLimitIntervalSec={START_LIMIT_INTERVAL_SECS}\n\
             StartLimitBurst={START_LIMIT_BURST}\n\
             \n\
             [Service]\n\
             Type=simple\n\
             {env_lines}\
             ExecStartPre={wait}\n\
             TimeoutStartSec={START_TIMEOUT_SECS}\n\
             ExecStart={exec}\n\
             Restart=on-failure\n\
             RestartSec={RESTART_SECS}\n\
             \n\
             [Install]\n\
             WantedBy=default.target\n",
            wait = wait.join(" "),
            exec = exec.join(" "),
        ))
    }

    /// The ExecStart program word (argv[0]). systemd expands only
    /// %-specifiers in it, never $VARS, and refuses quotes, backslashes and
    /// control characters there however they are escaped (from v261 also
    /// * ? [). Whitespace is refused as well, so the word is never quoted and
    /// `%` → `%%` is its only escape.
    pub fn exec_program(path: &str) -> HerdResult<String> {
        let refused = path.chars().find_map(|c| match c {
            '"' | '\'' => Some("quotes"),
            '\\' => Some("backslashes"),
            '*' | '?' | '[' => Some("the glob characters * ? ["),
            c if c.is_control() => Some("control characters"),
            c if c.is_whitespace() => Some("whitespace"),
            _ => None,
        });
        if let Some(what) = refused {
            return Err(HerdError::System(format!(
                "Auto-start cannot use {path:?} as the program of a systemd unit: it contains \
                 {what}. Move llama-server to a path without quotes, backslashes, control \
                 characters, whitespace or * ? [, and set that path in Settings."
            )));
        }
        if !path.starts_with('/') {
            return Err(HerdError::System(format!(
                "Auto-start needs an absolute llama-server path, not {path:?}."
            )));
        }
        Ok(path.replace('%', "%%"))
    }

    /// Quote one ExecStart argument (argv[1..]): double quotes, backslash
    /// and quote escaped, `%` doubled against specifier expansion and `$`
    /// doubled against variable expansion.
    pub fn systemd_quote(s: &str) -> HerdResult<String> {
        let s = single_line(s, "llama-server argument")?;
        Ok(format!("\"{}\"", escape(s).replace('$', "$$")))
    }

    /// Quote one Environment= assignment like an argument but leave `$`
    /// alone: there "the "$" character has no special meaning" (systemd.exec(5)).
    pub fn systemd_env_quote(s: &str) -> HerdResult<String> {
        let s = single_line(s, "environment variable")?;
        Ok(format!("\"{}\"", escape(s)))
    }

    /// Backslash and double quote escaped, `%` doubled.
    fn escape(s: &str) -> String {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
    }

    /// systemd ends a unit-file line at a line break and also at a NUL byte,
    /// so one inside a value would start a directive of its own: refuse it.
    fn single_line<'a>(s: &'a str, what: &str) -> HerdResult<&'a str> {
        if s.contains(['\n', '\r', '\0']) {
            return Err(HerdError::System(format!(
                "Auto-start cannot write this {what} into a systemd unit, because it contains \
                 a line break or a NUL byte: {s:?}"
            )));
        }
        Ok(s)
    }

    /// `systemctl show -p Id,…` output for one or more units: a block of
    /// Key=value lines per unit, blocks separated by blank lines. Keyed by Id.
    pub fn parse_show(text: &str) -> BTreeMap<String, UnitState> {
        let mut units = BTreeMap::new();
        for block in text.split("\n\n") {
            let mut id = None;
            let mut state = UnitState::default();
            for line in block.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                let value = value.trim().to_string();
                match key.trim() {
                    "Id" => id = Some(value),
                    "LoadState" => state.load_state = value,
                    "ActiveState" => state.active_state = value,
                    "SubState" => state.sub_state = value,
                    "Result" => state.result = value,
                    "UnitFileState" => state.unit_file_state = value,
                    "ExecMainPID" => state.main_started = !matches!(value.as_str(), "" | "0"),
                    _ => {}
                }
            }
            if let Some(id) = id {
                units.insert(id, state);
            }
        }
        units
    }

    /// Why the Linux-AMD TUI's unit conflicts with Herd's, if it does: it
    /// starts its own llama-server, on port 8080 by default.
    pub fn tui_conflict(tui: &UnitState) -> Option<String> {
        let state = match (tui.enabled(), tui.running()) {
            (true, true) => "enabled and running",
            (true, false) => "enabled",
            (false, true) => "running",
            (false, false) => return None,
        };
        Some(format!(
            "The Linux-AMD TUI's llama-server.service is {state}. It runs its own llama-server, \
             on port 8080 by default, so with both units the two servers fight over the port \
             and the GPU memory. Keep one; to turn the TUI's off: systemctl --user disable \
             --now llama-server.service"
        ))
    }
}

// ------------------------------------------------------------------------
// Windows: per-user Task Scheduler launcher
// ------------------------------------------------------------------------

#[cfg(windows)]
pub(crate) async fn autostart_status() -> HerdResult<AutostartStatus> {
    crate::task::windows::status().await
}

#[cfg(windows)]
async fn install_autostart_impl(state: &AppState, _confirm_conflict: bool) -> HerdResult<AutostartInstall> {
    crate::task::windows::install(state).await
}

#[cfg(windows)]
async fn uninstall_autostart_impl() -> HerdResult<AutostartStatus> {
    crate::task::windows::uninstall().await
}

#[cfg(windows)]
async fn stop_autostart_impl() -> HerdResult<()> {
    crate::task::windows::stop().await
}

// Other platforms: not supported.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(crate) async fn autostart_status() -> HerdResult<AutostartStatus> {
    Ok(AutostartStatus {
        kind: "unsupported".into(),
        installed: false,
        path: String::new(),
        label: String::new(),
        loaded: false,
        task_running: None,
        bound_preset_name: None,
        unit: None,
        conflict: None,
        file_wait_secs: None,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
async fn install_autostart_impl(
    _state: &AppState,
    _confirm_conflict: bool,
) -> HerdResult<AutostartInstall> {
    Err(HerdError::System(
        "Auto-start is not supported on this platform.".into(),
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
async fn uninstall_autostart_impl() -> HerdResult<AutostartStatus> {
    autostart_status().await
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
async fn stop_autostart_impl() -> HerdResult<()> {
    Err(HerdError::System(
        "Auto-start is not supported on this platform.".into(),
    ))
}

/// Finding the auto-start job's listener: /proc/net/tcp and `launchctl list`
/// parsing. Free of I/O, so it is tested on every platform.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
pub(crate) mod serving {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    /// TCP state LISTEN in /proc/net/tcp.
    const LISTEN: &str = "0A";

    /// Inodes of the sockets listening at `peer` in a /proc/net/tcp or tcp6
    /// table: "sl local_address rem_address st … uid timeout inode …".
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn listen_inodes(table: &str, peer: SocketAddr) -> Vec<u64> {
        table
            .lines()
            .skip(1)
            .filter_map(|line| {
                let fields: Vec<&str> = line.split_whitespace().collect();
                let bound = proc_address(fields.get(1)?)?;
                if *fields.get(3)? != LISTEN || !listener_matches(bound, peer) {
                    return None;
                }
                fields.get(9)?.parse().ok()
            })
            .collect()
    }

    /// /proc prints each address word as a native-endian u32, and the port
    /// as a hexadecimal number. Reject malformed rows instead of guessing.
    fn proc_address(value: &str) -> Option<SocketAddr> {
        let (address, port) = value.rsplit_once(':')?;
        let port = u16::from_str_radix(port, 16).ok()?;
        let ip = match address.len() {
            8 => IpAddr::V4(Ipv4Addr::from(u32::from_str_radix(address, 16).ok()?.to_ne_bytes())),
            32 if address.is_ascii() => {
                let mut bytes = [0u8; 16];
                for (word, chunk) in address.as_bytes().chunks_exact(8).zip(bytes.chunks_exact_mut(4)) {
                    let word = std::str::from_utf8(word).ok()?;
                    chunk.copy_from_slice(&u32::from_str_radix(word, 16).ok()?.to_ne_bytes());
                }
                IpAddr::V6(Ipv6Addr::from(bytes))
            }
            _ => return None,
        };
        Some(SocketAddr::new(ip, port))
    }

    /// An exact bind or a wildcard of the same family accepts this peer.
    /// Do not assume an IPv6 wildcard accepts IPv4: IPV6_V6ONLY varies.
    fn listener_matches(bound: SocketAddr, peer: SocketAddr) -> bool {
        bound.port() == peer.port()
            && (bound.ip() == peer.ip()
                || (bound.is_ipv4() == peer.is_ipv4() && bound.ip().is_unspecified()))
    }

    /// `lsof -nP -a -p PID -i4TCP:PORT/-i6TCP:PORT -sTCP:LISTEN -Fn`.
    /// The query constrains the family, so its `*:port` is unambiguous.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn lsof_listens_on(output: &str, peer: SocketAddr) -> bool {
        output.lines().filter_map(|line| line.strip_prefix('n')).any(|name| {
            let bound = if let Some(port) = name.strip_prefix("*:") {
                let Ok(port) = port.parse::<u16>() else { return false; };
                let wildcard = if peer.is_ipv4() {
                    IpAddr::V4(Ipv4Addr::UNSPECIFIED)
                } else {
                    IpAddr::V6(Ipv6Addr::UNSPECIFIED)
                };
                SocketAddr::new(wildcard, port)
            } else {
                let Ok(bound) = name.parse::<SocketAddr>() else { return false; };
                bound
            };
            listener_matches(bound, peer)
        })
    }

    /// The inode in an fd link such as "socket:[12345]".
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn socket_inode(link: &str) -> Option<u64> {
        link.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
    }

    /// The `"PID" = 1234;` line of `launchctl list <label>`; absent while the
    /// job is loaded but not running.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn launchctl_pid(text: &str) -> Option<u32> {
        text.lines().find_map(|line| {
            line.trim()
                .strip_prefix("\"PID\" = ")?
                .trim_end_matches(';')
                .trim()
                .parse()
                .ok()
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn platform_defaults_preserve_saved_values() {
        let defaults = super::Settings::default();
        assert_eq!(defaults.default_host, "127.0.0.1");
        assert_eq!(defaults.default_port, 8080);
        if cfg!(windows) {
            assert_eq!(defaults.ctx_size, Some(16384));
            assert_eq!(defaults.n_gpu_layers, None);
        } else {
            assert_eq!(defaults.ctx_size, Some(32768));
            assert_eq!(defaults.n_gpu_layers, Some(999));
        }
        let saved: super::Settings = serde_json::from_str(
            r#"{"ctx_size":32768,"n_gpu_layers":999}"#,
        ).unwrap();
        assert_eq!(saved.ctx_size, Some(32768));
        assert_eq!(saved.n_gpu_layers, Some(999));
    }

    #[test]
    fn saving_defaults_preserves_unknown_settings_after_migration() {
        let mut settings = super::Settings::default();
        settings.default_port = 9090;
        let bytes = super::merge_settings(Some(r#"{"default_port":8080,"future_option":{"enabled":true}}"#), &settings).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved["default_port"], 9090);
        assert_eq!(saved["future_option"]["enabled"], true);
        assert!(super::merge_settings(Some("[]"), &settings).is_err());
        assert!(super::merge_settings(Some("broken json"), &settings).is_err());
    }

    use super::serving::{launchctl_pid, listen_inodes, lsof_listens_on, socket_inode};
    use super::unit::{
        exec_program, parse_show, systemd_env_quote, systemd_quote, tui_conflict, unit_text,
        UnitState, WAIT_SCRIPT,
    };

    #[test]
    fn program_word_doubles_percent_and_nothing_else() {
        let bin = "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server";
        assert_eq!(exec_program(bin).unwrap(), bin);
        assert_eq!(
            exec_program("/data/100%/llama-server").unwrap(),
            "/data/100%%/llama-server"
        );
        // systemd never expands $ in the program word, so it is not doubled.
        assert_eq!(
            exec_program("/opt/a$b/llama-server").unwrap(),
            "/opt/a$b/llama-server"
        );
    }

    #[test]
    fn program_word_refuses_what_a_unit_cannot_run() {
        for (path, what) in [
            ("/opt/My Models/llama-server", "whitespace"),
            ("/opt/a\u{a0}b/llama-server", "whitespace"),
            ("/opt/it's/llama-server", "quotes"),
            ("/opt/a\"b/llama-server", "quotes"),
            (r"/opt/a\b/llama-server", "backslashes"),
            ("/opt/a\nb/llama-server", "control characters"),
            ("/opt/a\tb/llama-server", "control characters"),
            ("/opt/a\u{7f}b/llama-server", "control characters"),
            ("/opt/llama-*/llama-server", "glob characters"),
            ("/opt/v?/llama-server", "glob characters"),
            ("/opt/[x]/llama-server", "glob characters"),
            ("bin/llama-server", "absolute"),
        ] {
            let err = exec_program(path).unwrap_err().to_string();
            assert!(err.contains(what), "{path:?}: {err}");
        }
        let err = exec_program("/opt/My Models/llama-server")
            .unwrap_err()
            .to_string();
        assert!(err.contains("Move llama-server to a path without"), "{err}");
    }

    #[test]
    fn arguments_escape_quotes_backslashes_and_double_percent_and_dollar() {
        assert_eq!(
            systemd_quote("/m/My Models/x.gguf").unwrap(),
            r#""/m/My Models/x.gguf""#
        );
        assert_eq!(
            systemd_quote("/m/100%/a$b.gguf").unwrap(),
            r#""/m/100%%/a$$b.gguf""#
        );
        assert_eq!(systemd_quote("$HOME").unwrap(), r#""$$HOME""#);
        assert_eq!(
            systemd_quote(r#"{"a":"b\c"}"#).unwrap(),
            r#""{\"a\":\"b\\c\"}""#
        );
        assert_eq!(systemd_quote("it's").unwrap(), r#""it's""#);
    }

    #[test]
    fn environment_assignments_keep_dollar() {
        assert_eq!(
            systemd_env_quote("AMD_VULKAN_ICD=RADV").unwrap(),
            r#""AMD_VULKAN_ICD=RADV""#
        );
        assert_eq!(systemd_env_quote("FOO=a$b%c").unwrap(), r#""FOO=a$b%%c""#);
        assert_eq!(systemd_env_quote(r#"X=a"b\c"#).unwrap(), r#""X=a\"b\\c""#);
    }

    #[test]
    fn line_breaks_and_nul_are_refused_not_replaced() {
        for s in ["a\nb", "a\rb", "a\r\nb", "\n", "a\0b", "\0"] {
            assert!(systemd_quote(s)
                .unwrap_err()
                .to_string()
                .contains("a line break or a NUL byte"));
            assert!(systemd_env_quote(s)
                .unwrap_err()
                .to_string()
                .contains("a line break or a NUL byte"));
        }
        let bin = "/opt/llama-server";
        let ok = |name: &str, arg: &str, env: &str, model: &str| {
            unit_text(
                name,
                bin,
                &[arg.to_string()],
                &[("V".to_string(), env.to_string())],
                model,
            )
        };
        assert!(ok("Big", "--model", "RADV", "/m/x.gguf").is_ok());
        for (name, arg, env, model) in [
            ("Big\nExecStartPre=/bin/evil", "--model", "RADV", "/m/x.gguf"),
            ("Big", "/m/x.gguf\nExecStartPre=/bin/evil", "RADV", "/m/x.gguf"),
            ("Big", "--model", "RADV\rx", "/m/x.gguf"),
            ("Big", "--model", "RADV", "/m/x.gguf\nExecStartPre=/bin/evil"),
            // systemd also ends a line at NUL: the name is a comment line.
            ("Big\0[Service]\0ExecStartPre=/usr/bin/touch /tmp/x", "--model", "RADV", "/m/x.gguf"),
            ("Big", "--model\0ExecStartPre=/bin/evil", "RADV", "/m/x.gguf"),
            ("Big", "--model", "RADV\0x", "/m/x.gguf"),
        ] {
            let err = ok(name, arg, env, model).unwrap_err().to_string();
            assert!(err.contains("a line break or a NUL byte"), "{err}");
        }
    }

    #[test]
    fn unit_text_waits_a_bounded_time_for_its_files_and_limits_starts_per_hour() {
        let bin = "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server";
        let model = "/home/u/models/My 100% Models/x-Q4_K_M.gguf";
        let text = unit_text(
            "Llama 70B",
            bin,
            &["--model".into(), model.into(), "--alias".into(), "$HOME".into()],
            &[("AMD_VULKAN_ICD".into(), "RADV".into())],
            model,
        )
        .unwrap();
        let wait = format!(
            "ExecStartPre=/bin/sh \"-c\" {} \"herd-wait\" \"300\" \
             \"/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server\" \
             \"/home/u/models/My 100%% Models/x-Q4_K_M.gguf\"",
            systemd_quote(WAIT_SCRIPT).unwrap()
        );
        assert_eq!(
            text,
            format!(
                "# herd-preset: Llama 70B\n\
                 [Unit]\n\
                 Description=Herd inference server\n\
                 StartLimitIntervalSec=3600\n\
                 StartLimitBurst=5\n\
                 \n\
                 [Service]\n\
                 Type=simple\n\
                 Environment=\"AMD_VULKAN_ICD=RADV\"\n\
                 {wait}\n\
                 TimeoutStartSec=330\n\
                 ExecStart=/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server \"--model\" \
                 \"/home/u/models/My 100%% Models/x-Q4_K_M.gguf\" \"--alias\" \"$$HOME\"\n\
                 Restart=on-failure\n\
                 RestartSec=5\n\
                 \n\
                 [Install]\n\
                 WantedBy=default.target\n"
            )
        );
        assert!(!text.contains("network"));
        assert!(!text.contains("infinity"));
        // The script's $ reach sh doubled, so systemd expands none of them.
        assert!(wait.contains(r#"waited=$$((waited + 5)); done; echo \"herd: found $$f\""#), "{wait}");
    }

    /// What systemd makes of one double-quoted ExecStart= word written by
    /// systemd_quote: the quotes go, `\\` and `\"` are its only C-style
    /// escapes (systemd.syntax(7)), `%%` is % and `$$` is $.
    fn systemd_unquote(word: &str) -> String {
        let inner = word.strip_prefix('"').and_then(|w| w.strip_suffix('"')).unwrap();
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => out.push(chars.next().unwrap()),
                '%' | '$' => {
                    assert_eq!(chars.next(), Some(c), "a lone {c} in {word}");
                    out.push(c);
                }
                c => out.push(c),
            }
        }
        out
    }

    #[test]
    fn quoted_words_reach_the_program_unchanged() {
        for word in [WAIT_SCRIPT, "/m/My 100% Models/a$b.gguf", r#"{"a":"b\c"}"#, "it's"] {
            assert_eq!(systemd_unquote(&systemd_quote(word).unwrap()), word);
        }
    }

    #[cfg(unix)]
    mod wait_script {
        use super::WAIT_SCRIPT;
        use crate::commands::models::test_dirs::{write_file, TempDir};
        use crate::commands::server::FORKS;
        use std::io::{BufRead, BufReader, Read};
        use std::process::{Command, Stdio};

        /// `sh -c WAIT_SCRIPT herd-wait <limit> <paths>`, as ExecStartPre runs it.
        fn wait(limit: &str, paths: &[&str]) -> Command {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", WAIT_SCRIPT, "herd-wait", limit]).args(paths);
            cmd
        }

        #[test]
        fn it_returns_at_once_when_its_paths_exist() {
            let _forking = FORKS.blocking_read();
            let out = wait("300", &["/", "/bin/sh"]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
        }

        #[test]
        fn it_gives_up_with_a_message_when_its_time_is_up() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("waitgone");
            let gone = dir.path().join("deleted.gguf");
            let gone = gone.to_str().unwrap();
            let out = wait("0", &["/bin/sh", gone]).output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            let journal = String::from_utf8_lossy(&out.stdout);
            assert_eq!(
                journal.lines().collect::<Vec<_>>(),
                [
                    format!("herd: waiting up to 0 s for {gone} (is its drive mounted?)"),
                    format!(
                        "herd: gave up: {gone} did not appear within 0 s. Mount its drive, or \
                         point Herd's default preset at a model that exists and install \
                         auto-start again."
                    ),
                ]
            );
        }

        #[test]
        fn it_goes_on_once_a_missing_file_appears() {
            let _forking = FORKS.blocking_read();
            let dir = TempDir::new("waitmount");
            let model = dir.path().join("mnt/data/x.gguf");
            let model_arg = model.to_str().unwrap().to_string();
            let mut child = wait("60", &[&model_arg])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut journal = BufReader::new(child.stdout.take().unwrap());
            let mut first = String::new();
            journal.read_line(&mut first).unwrap();
            assert_eq!(
                first.trim_end(),
                format!("herd: waiting up to 60 s for {model_arg} (is its drive mounted?)")
            );
            // The drive turns up while the script sleeps.
            write_file(&model, 1);
            let status = child.wait().unwrap();
            let mut rest = String::new();
            journal.read_to_string(&mut rest).unwrap();
            assert!(status.success(), "{status:?}: {rest}");
            assert_eq!(rest.trim_end(), format!("herd: found {model_arg}"));
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn extra_args_check_names_problems_and_other_splits() {
        use serde_json::json;
        let check = |v: &str| serde_json::to_value(super::extra_args_check(v)).unwrap();
        assert_eq!(check("-b 512 --alias #1"), json!({"problem": null, "resplit": null}));
        assert_eq!(
            check("--alias 'Llama 3'"),
            json!({
                "problem": null,
                "resplit": {"now": ["--alias", "Llama 3"], "before": ["--alias", "'Llama", "3'"]}
            })
        );
        let refused = check("--alias 'x --port 9000");
        assert!(refused["problem"].as_str().unwrap().contains("unclosed quote"), "{refused}");
        assert_eq!(refused["resplit"], serde_json::Value::Null);
        let managed = check("--port 9000");
        assert!(
            managed["problem"].as_str().unwrap().starts_with("set --port, which Herd manages"),
            "{managed}"
        );
    }

    #[test]
    fn show_output_is_split_per_unit() {
        // The layout systemd 259 prints for two units with -p.
        let text = "Id=herd-server.service\nLoadState=loaded\nActiveState=failed\n\
                    SubState=failed\nUnitFileState=enabled\nResult=start-limit-hit\n\
                    ExecMainPID=4242\n\n\
                    Id=llama-server.service\nLoadState=not-found\nActiveState=inactive\n\
                    SubState=dead\nUnitFileState=\nResult=success\nExecMainPID=0\n";
        let units = parse_show(text);
        let herd = &units["herd-server.service"];
        assert_eq!(
            *herd,
            UnitState {
                load_state: "loaded".into(),
                active_state: "failed".into(),
                sub_state: "failed".into(),
                result: "start-limit-hit".into(),
                unit_file_state: "enabled".into(),
                main_started: true,
            }
        );
        assert!(herd.enabled() && !herd.running());
        assert!(!herd.gave_up_on_files() && !herd.waits_for_files());
        let tui = &units["llama-server.service"];
        assert_eq!(
            (tui.load_state.as_str(), tui.unit_file_state.as_str()),
            ("not-found", "")
        );
        assert!(!tui.enabled() && !tui.running() && !tui.main_started);
        assert!(parse_show("").is_empty());
        assert!(parse_show("Failed to connect to bus: No medium found\n").is_empty());
    }

    #[test]
    fn a_wait_for_files_is_told_from_a_server_that_exited() {
        let unit = |active: &str, sub: &str, result: &str, main_started: bool| UnitState {
            load_state: "loaded".into(),
            active_state: active.into(),
            sub_state: sub.into(),
            result: result.into(),
            unit_file_state: "enabled".into(),
            main_started,
        };
        // ExecStartPre is waiting.
        assert!(unit("activating", "start-pre", "success", false).waits_for_files());
        // The last start gave up on its files; systemd starts it again soon ...
        let retry = unit("activating", "auto-restart", "exit-code", false);
        assert!(retry.waits_for_files() && !retry.gave_up_on_files());
        // ... until the start limit: then it failed before llama-server ran.
        let gave_up = unit("failed", "failed", "exit-code", false);
        assert!(gave_up.gave_up_on_files() && !gave_up.waits_for_files());
        // systemd's start timeout cut a wait short: that gave up too.
        // start-limit-hit, listed for completeness, counts as a give-up too.
        assert!(unit("activating", "auto-restart", "timeout", false).waits_for_files());
        assert!(unit("failed", "failed", "timeout", false).gave_up_on_files());
        assert!(unit("failed", "failed", "start-limit-hit", false).gave_up_on_files());
        // A wait killed by a signal outside a stop did not give up, but
        // systemd starts the unit again, and that start waits for them too.
        assert!(unit("activating", "auto-restart", "signal", false).waits_for_files());
        // llama-server itself exited: no file is missing.
        let crashed = unit("activating", "auto-restart", "signal", true);
        assert!(!crashed.waits_for_files() && !crashed.gave_up_on_files());
        assert!(!unit("failed", "failed", "exit-code", true).gave_up_on_files());
        assert!(!unit("active", "running", "success", true).waits_for_files());
    }

    #[test]
    fn a_stop_during_the_wait_is_no_give_up() {
        // What systemd 259 reports after `systemctl --user stop` while
        // ExecStartPre waits for a missing model: the wait is killed, which
        // fails the unit with Result=signal before llama-server ran.
        let text = "Id=herd-server.service\nLoadState=loaded\nActiveState=failed\n\
                    SubState=failed\nUnitFileState=enabled\nResult=signal\nExecMainPID=0\n";
        let stopped = &parse_show(text)["herd-server.service"];
        assert!(!stopped.main_started);
        assert!(!stopped.gave_up_on_files() && !stopped.waits_for_files());
    }

    #[test]
    fn tui_unit_conflicts_when_enabled_or_running() {
        let unit = |active: &str, sub: &str, file: &str| UnitState {
            load_state: "loaded".into(),
            active_state: active.into(),
            sub_state: sub.into(),
            result: "success".into(),
            unit_file_state: file.into(),
            main_started: false,
        };
        assert_eq!(tui_conflict(&unit("inactive", "dead", "")), None);
        assert_eq!(tui_conflict(&unit("inactive", "dead", "disabled")), None);
        assert_eq!(tui_conflict(&unit("failed", "failed", "disabled")), None);
        let enabled = tui_conflict(&unit("inactive", "dead", "enabled")).unwrap();
        assert!(enabled.contains("is enabled."), "{enabled}");
        assert!(enabled.contains("systemctl --user disable --now llama-server.service"));
        // A crash-looping unit waits in activating/auto-restart.
        let looping = tui_conflict(&unit("activating", "auto-restart", "disabled")).unwrap();
        assert!(looping.contains("is running."), "{looping}");
        let both = tui_conflict(&unit("active", "running", "enabled")).unwrap();
        assert!(both.contains("enabled and running"), "{both}");
    }

    #[test]
    fn listen_inodes_match_the_address_and_port_in_the_listen_state_only() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41001 1 0 100 0 0 10 0\n\
   1: 0100007F:1F90 0100007F:D2A4 01 00000000:00000000 00:00000000 00000000  1000        0 41002 1 0 20 4 30 10 -1\n\
   2: 0100007F:2694 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41003 1 0 100 0 0 10 0\n\
   3: 0200007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 41004 1 0 100 0 0 10 0\n";
        assert_eq!(listen_inodes(table, "127.0.0.1:8080".parse().unwrap()), vec![41001]);
        assert_eq!(listen_inodes(table, "127.0.0.2:8080".parse().unwrap()), vec![41004]);
        assert_eq!(listen_inodes(table, "127.0.0.1:9876".parse().unwrap()), vec![41003]);
        assert!(listen_inodes(table, "127.0.0.1:8081".parse().unwrap()).is_empty());
        assert!(listen_inodes(table, "[::1]:8080".parse().unwrap()).is_empty());
        let tcp6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 52001 1 0 100 0 0 10 0\n";
        assert_eq!(listen_inodes(tcp6, "[::1]:8080".parse().unwrap()), vec![52001]);
        assert!(listen_inodes(tcp6, "127.0.0.1:8080".parse().unwrap()).is_empty());
    }

    #[test]
    fn listen_inodes_only_match_wildcards_of_the_peers_family() {
        let tables = "sl local_address rem_address st queue timer retrnsmt uid timeout inode\n\
   0: 00000000:1F90 00000000:0000 0A 0 0 0 1000 0 41001\n\
   1: 00000000000000000000000000000000:1F90 00000000000000000000000000000000:0000 0A 0 0 0 1000 0 41002\n\
   2: invalid:1F90 00000000:0000 0A 0 0 0 1000 0 41003\n\
   3: 00000000:1F90\n";
        assert_eq!(listen_inodes(tables, "127.0.0.1:8080".parse().unwrap()), vec![41001]);
        assert_eq!(listen_inodes(tables, "[::1]:8080".parse().unwrap()), vec![41002]);
        assert!(listen_inodes(tables, "[::1]:8081".parse().unwrap()).is_empty());
    }

    #[test]
    fn lsof_listener_fields_match_the_responding_address() {
        let v4 = "127.0.0.1:8080".parse().unwrap();
        let v6 = "[::1]:8080".parse().unwrap();
        assert!(lsof_listens_on("p812\nf7\nn127.0.0.1:8080\n", v4));
        assert!(!lsof_listens_on("p812\nf7\nn127.0.0.2:8080\n", v4));
        assert!(lsof_listens_on("p812\nf7\nn[::1]:8080\n", v6));
        assert!(!lsof_listens_on("p812\nf7\nn[::2]:8080\n", v6));
        assert!(!lsof_listens_on("p812\nf7\nn[::]:8080\n", v4));
        assert!(!lsof_listens_on("p812\nf7\nn0.0.0.0:8080\n", v6));
        // The lsof invocation has already selected the peer's IP family.
        assert!(lsof_listens_on("p812\nf7\nn*:8080\n", v4));
        assert!(lsof_listens_on("p812\nf7\nn*:8080\n", v6));
        for output in ["p812\n", "n*:9090\n", "nlocalhost:8080\n", "n*:invalid\n", "n127.0.0.1:8080->127.0.0.2:60000\n"] {
            assert!(!lsof_listens_on(output, v4), "{output}");
        }
    }

    #[test]
    fn socket_inode_reads_socket_links_only() {
        assert_eq!(socket_inode("socket:[41001]"), Some(41001));
        assert_eq!(socket_inode("pipe:[41001]"), None);
        assert_eq!(socket_inode("/dev/dri/renderD128"), None);
    }

    #[test]
    fn launchctl_pid_is_read_when_the_job_runs() {
        let running = "{\n\t\"LimitLoadToSessionType\" = \"Aqua\";\n\t\"Label\" = \"com.herd.app\";\n\
                       \t\"PID\" = 812;\n\t\"LastExitStatus\" = 0;\n};\n";
        assert_eq!(launchctl_pid(running), Some(812));
        let loaded = "{\n\t\"Label\" = \"com.herd.app\";\n\t\"LastExitStatus\" = 256;\n};\n";
        assert_eq!(launchctl_pid(loaded), None);
    }
}
