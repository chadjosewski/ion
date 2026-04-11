use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use crate::commands::presets;
use crate::{HerdError, HerdResult};

const LAUNCHAGENT_LABEL: &str = "com.herd.app";
const LAUNCHAGENT_FILE: &str = "com.herd.app.plist";

// ========================================================================
// Types
// ========================================================================

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Settings {
    pub default_host: String,
    pub default_port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_host: "127.0.0.1".into(),
            default_port: 8080,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct LaunchAgentStatus {
    pub installed: bool,
    pub plist_path: String,
    pub label: String,
    pub loaded: bool,
    pub bound_preset_name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EnvironmentInfo {
    pub models_dir: String,
    pub venv_path: String,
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

fn launchagent_plist_path() -> HerdResult<PathBuf> {
    let dir = dirs::home_dir()
        .ok_or_else(|| HerdError::System("no home dir".into()))?
        .join("Library/LaunchAgents");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(LAUNCHAGENT_FILE))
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

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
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
        venv_path: home.join("traveller-referee-env").to_string_lossy().into_owned(),
        presets_path: config_dir()?.join("presets.json").to_string_lossy().into_owned(),
        settings_path: settings_path()?.to_string_lossy().into_owned(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    })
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
// LaunchAgent commands
// ========================================================================

#[tauri::command]
pub fn get_launchagent_status() -> HerdResult<LaunchAgentStatus> {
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

    // Try to read the bound preset name out of the plist (if we embedded it)
    let bound_preset_name = if installed {
        fs::read_to_string(&plist_path)
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.contains("<!-- herd-preset:"))
                    .and_then(|l| {
                        l.trim()
                            .trim_start_matches("<!-- herd-preset:")
                            .trim_end_matches("-->")
                            .trim()
                            .to_string()
                            .into()
                    })
            })
    } else {
        None
    };

    Ok(LaunchAgentStatus {
        installed,
        plist_path: plist_path.to_string_lossy().into_owned(),
        label: LAUNCHAGENT_LABEL.to_string(),
        loaded,
        bound_preset_name,
    })
}

#[tauri::command]
pub fn install_launchagent() -> HerdResult<LaunchAgentStatus> {
    let preset = default_preset_config()?;

    let home = dirs::home_dir().ok_or_else(|| HerdError::System("no home dir".into()))?;
    let python = home.join("traveller-referee-env/bin/python");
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

    get_launchagent_status()
}

#[tauri::command]
pub fn remove_launchagent() -> HerdResult<LaunchAgentStatus> {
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

    get_launchagent_status()
}

// ========================================================================
// Minimal libc getuid shim — avoid adding the libc crate for one call.
// ========================================================================

extern "C" {
    fn getuid() -> u32;
}

unsafe fn libc_getuid() -> u32 {
    getuid()
}
