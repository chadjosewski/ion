use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::Command;

use crate::commands::presets;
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
    /// Add mmap-off and flash-attention flags in the form the llama-server
    /// binary's --help shows it accepts. Ignored by MLX.
    pub recommended_flags: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_host: "127.0.0.1".into(),
            default_port: 8080,
            llama_server_path: None,
            ctx_size: Some(32768),
            n_gpu_layers: Some(999),
            threads: None,
            extra_args: None,
            recommended_flags: true,
        }
    }
}

/// Login auto-start state. macOS uses a LaunchAgent, Linux a systemd user unit.
#[derive(Debug, Serialize)]
pub struct AutostartStatus {
    pub kind: String, // "launchagent" | "systemd" | "unsupported"
    pub installed: bool,
    pub path: String,
    pub label: String,
    /// launchctl list succeeds (macOS) / systemctl --user is-active (Linux).
    pub loaded: bool,
    pub bound_preset_name: Option<String>,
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

fn config_dir() -> HerdResult<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or_else(|| HerdError::System("no config dir".into()))?
        .join("com.herd.app");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn settings_path() -> HerdResult<PathBuf> {
    Ok(config_dir()?.join("settings.json"))
}

fn load_settings_internal() -> HerdResult<Settings> {
    let path = settings_path()?;
    if !path.exists() {
        return Ok(Settings::default());
    }
    let contents = fs::read_to_string(&path)?;
    if contents.trim().is_empty() {
        return Ok(Settings::default());
    }
    serde_json::from_str(&contents)
        .map_err(|e| HerdError::System(format!("settings parse error: {e}")))
}

fn save_settings_internal(s: &Settings) -> HerdResult<()> {
    let path = settings_path()?;
    let json = serde_json::to_string_pretty(s)
        .map_err(|e| HerdError::System(format!("settings serialization: {e}")))?;
    fs::write(&path, json)?;
    Ok(())
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn default_preset_config() -> HerdResult<presets::Preset> {
    let store = presets::list_presets()?;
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

#[tauri::command]
pub fn get_settings() -> HerdResult<Settings> {
    load_settings_internal()
}

#[tauri::command]
pub fn update_settings(settings: Settings) -> HerdResult<Settings> {
    save_settings_internal(&settings)?;
    Ok(settings)
}

#[tauri::command]
pub fn get_environment_info() -> HerdResult<EnvironmentInfo> {
    let home = dirs::home_dir().ok_or_else(|| HerdError::System("no home dir".into()))?;
    Ok(EnvironmentInfo {
        models_dir: home.join("models").to_string_lossy().into_owned(),
        venv_path: venv_path_display(),
        llama_server_path: llama_server_display(),
        presets_path: config_dir()?.join("presets.json").to_string_lossy().into_owned(),
        settings_path: settings_path()?.to_string_lossy().into_owned(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

#[cfg(target_os = "macos")]
fn venv_path_display() -> Option<String> {
    crate::engine::mlx::venv_dir().map(|p| p.to_string_lossy().into_owned())
}

#[cfg(not(target_os = "macos"))]
fn venv_path_display() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn llama_server_display() -> Option<String> {
    None
}

#[cfg(not(target_os = "macos"))]
fn llama_server_display() -> Option<String> {
    let configured = load_settings_internal().ok().and_then(|s| s.llama_server_path);
    crate::engine::llamacpp::find_llama_server(configured.as_deref())
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn clear_hf_token() -> HerdResult<()> {
    let home = dirs::home_dir().ok_or_else(|| HerdError::System("no home dir".into()))?;
    let path = home.join(".cache/huggingface/token");
    if path.exists() {
        fs::remove_file(&path)?;
    }
    Ok(())
}

#[tauri::command]
pub fn clear_all_presets() -> HerdResult<()> {
    let path = config_dir()?.join("presets.json");
    if path.exists() {
        fs::remove_file(&path)?;
    }
    Ok(())
}

// ========================================================================
// Auto-start commands
// ========================================================================

#[tauri::command]
pub fn get_autostart_status() -> HerdResult<AutostartStatus> {
    autostart_status()
}

#[tauri::command]
pub fn install_autostart() -> HerdResult<AutostartStatus> {
    install_autostart_impl()
}

#[tauri::command]
pub fn uninstall_autostart() -> HerdResult<AutostartStatus> {
    uninstall_autostart_impl()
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
pub(crate) fn autostart_status() -> HerdResult<AutostartStatus> {
    let plist_path = launchagent_plist_path()?;
    let installed = plist_path.exists();

    // Check launchctl list for the label
    let loaded = if installed {
        Command::new("launchctl")
            .args(["list", LAUNCHAGENT_LABEL])
            .output()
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
        bound_preset_name,
    })
}

#[cfg(target_os = "macos")]
fn install_autostart_impl() -> HerdResult<AutostartStatus> {
    let preset = default_preset_config()?;

    let python = crate::engine::mlx::venv_dir()
        .ok_or_else(|| HerdError::System("no home dir".into()))?
        .join("bin/python");
    if !python.exists() {
        return Err(HerdError::System(format!(
            "venv python not found at {}. Run setup first.",
            python.display()
        )));
    }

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
        .map(|s| s.success())
        .unwrap_or(false);

    if !bootstrap_ok {
        // Ignore failure silently here; some macOS versions return non-zero if already loaded
        let _ = Command::new("launchctl")
            .args(["load", plist_path.to_string_lossy().as_ref()])
            .status();
    }

    autostart_status()
}

#[cfg(target_os = "macos")]
fn uninstall_autostart_impl() -> HerdResult<AutostartStatus> {
    let plist_path = launchagent_plist_path()?;

    if plist_path.exists() {
        let uid = unsafe { libc_getuid() };
        let domain = format!("gui/{uid}");
        // bootout (modern) then fallback to unload
        let _ = Command::new("launchctl")
            .args(["bootout", &format!("{domain}/{LAUNCHAGENT_LABEL}")])
            .status();
        let _ = Command::new("launchctl")
            .args(["unload", plist_path.to_string_lossy().as_ref()])
            .status();
        fs::remove_file(&plist_path)?;
    }

    autostart_status()
}

// Minimal libc getuid shim — avoid adding the libc crate for one call.
#[cfg(target_os = "macos")]
extern "C" {
    fn getuid() -> u32;
}

#[cfg(target_os = "macos")]
unsafe fn libc_getuid() -> u32 {
    getuid()
}

// ------------------------------------------------------------------------
// Linux: systemd user unit
// ------------------------------------------------------------------------

#[cfg(target_os = "linux")]
fn systemd_unit_path() -> HerdResult<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or_else(|| HerdError::System("no config dir".into()))?
        .join("systemd/user");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(SYSTEMD_UNIT))
}

/// Quote one ExecStart/Environment word for systemd: double quotes, escape
/// backslash and quote, and double `%` / `$` so specifiers are not expanded.
#[cfg(target_os = "linux")]
fn systemd_quote(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    format!("\"{escaped}\"")
}

#[cfg(target_os = "linux")]
fn systemctl_user(args: &[&str]) -> bool {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
pub(crate) fn autostart_status() -> HerdResult<AutostartStatus> {
    let unit_path = systemd_unit_path()?;
    let installed = unit_path.exists();

    let loaded = installed
        && Command::new("systemctl")
            .args(["--user", "is-active", "--quiet", SYSTEMD_UNIT])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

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
        loaded,
        bound_preset_name,
    })
}

#[cfg(target_os = "linux")]
fn install_autostart_impl() -> HerdResult<AutostartStatus> {
    use crate::commands::server::ServerConfig;
    use crate::engine::{ActiveEngine, InferenceEngine};

    let preset = default_preset_config()?;
    let config = ServerConfig {
        model_path: preset.model_path.clone(),
        host: preset.host.clone(),
        port: preset.port,
        ctx_size: preset.ctx_size,
        n_gpu_layers: preset.n_gpu_layers,
        threads: preset.threads,
        extra_args: preset.extra_args.clone(),
    };

    // Reuse the engine's command so the unit matches what the Server page launches.
    let cmd = ActiveEngine::build_command(&config)?;
    let std_cmd = cmd.as_std();

    let mut exec = vec![systemd_quote(&std_cmd.get_program().to_string_lossy())];
    for arg in std_cmd.get_args() {
        exec.push(systemd_quote(&arg.to_string_lossy()));
    }

    let mut env_lines = String::new();
    for (key, value) in std_cmd.get_envs() {
        if let Some(value) = value {
            let pair = format!("{}={}", key.to_string_lossy(), value.to_string_lossy());
            env_lines.push_str(&format!("Environment={}\n", systemd_quote(&pair)));
        }
    }

    let preset_name = preset.name.replace(['\r', '\n'], " ");
    let unit = format!(
        "# herd-preset: {preset_name}\n\
         [Unit]\n\
         Description=Herd inference server\n\
         After=network.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         {env_lines}\
         ExecStart={exec}\n\
         Restart=on-failure\n\
         RestartSec=5\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        exec = exec.join(" "),
    );

    let unit_path = systemd_unit_path()?;
    fs::write(&unit_path, unit)?;

    if !systemctl_user(&["daemon-reload"]) {
        return Err(HerdError::System(
            "systemctl --user daemon-reload failed. Is a systemd user session running?".into(),
        ));
    }
    if !systemctl_user(&["enable", "--now", SYSTEMD_UNIT]) {
        return Err(HerdError::System(format!(
            "systemctl --user enable --now {SYSTEMD_UNIT} failed. Check: journalctl --user -u {SYSTEMD_UNIT}"
        )));
    }

    autostart_status()
}

#[cfg(target_os = "linux")]
fn uninstall_autostart_impl() -> HerdResult<AutostartStatus> {
    let unit_path = systemd_unit_path()?;

    if unit_path.exists() {
        let _ = systemctl_user(&["disable", "--now", SYSTEMD_UNIT]);
        fs::remove_file(&unit_path)?;
        let _ = systemctl_user(&["daemon-reload"]);
    }

    autostart_status()
}

// ------------------------------------------------------------------------
// Other platforms: not supported
// ------------------------------------------------------------------------

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) fn autostart_status() -> HerdResult<AutostartStatus> {
    Ok(AutostartStatus {
        kind: "unsupported".into(),
        installed: false,
        path: String::new(),
        label: String::new(),
        loaded: false,
        bound_preset_name: None,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn install_autostart_impl() -> HerdResult<AutostartStatus> {
    Err(HerdError::System(
        "Auto-start is not supported on this platform.".into(),
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn uninstall_autostart_impl() -> HerdResult<AutostartStatus> {
    autostart_status()
}
