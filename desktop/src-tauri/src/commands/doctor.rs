use serde::Serialize;
use std::path::PathBuf;

use crate::commands::{models, server, settings, system};
use crate::HerdResult;

#[derive(Debug, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Serialize)]
pub struct CheckResult {
    pub id: String,
    pub label: String,
    pub status: CheckStatus,
    pub detail: String,
    pub hint: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CheckSection {
    pub title: String,
    pub checks: Vec<CheckResult>,
}

#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub sections: Vec<CheckSection>,
    pub pass_count: u32,
    pub warn_count: u32,
    pub fail_count: u32,
}

#[tauri::command]
pub async fn run_doctor_checks() -> HerdResult<DoctorReport> {
    let app_settings = settings::get_settings().unwrap_or_default();

    let sections = vec![
        CheckSection {
            title: "Hardware".to_string(),
            checks: check_hardware(),
        },
        CheckSection {
            title: "Dependencies".to_string(),
            checks: check_dependencies(),
        },
        CheckSection {
            title: "Models".to_string(),
            checks: check_models(),
        },
        CheckSection {
            title: "Server".to_string(),
            checks: check_server(&app_settings).await,
        },
        CheckSection {
            title: "Integrations".to_string(),
            checks: check_integrations(),
        },
    ];

    let (mut pass, mut warn, mut fail) = (0u32, 0u32, 0u32);
    for section in &sections {
        for check in &section.checks {
            match check.status {
                CheckStatus::Pass => pass += 1,
                CheckStatus::Warn => warn += 1,
                CheckStatus::Fail => fail += 1,
            }
        }
    }

    Ok(DoctorReport {
        sections,
        pass_count: pass,
        warn_count: warn,
        fail_count: fail,
    })
}

// ========================================================================
// Helpers
// ========================================================================

/// Pass when `ok`, otherwise `bad` with the hint.
fn check(
    id: &str,
    label: &str,
    ok: bool,
    bad: CheckStatus,
    detail: String,
    hint: &str,
) -> CheckResult {
    CheckResult {
        id: id.into(),
        label: label.into(),
        status: if ok { CheckStatus::Pass } else { bad },
        detail,
        hint: if ok { None } else { Some(hint.into()) },
    }
}

/// Search PATH for an executable.
fn which(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
}

// ========================================================================
// Hardware
// ========================================================================

fn check_hardware() -> Vec<CheckResult> {
    let info = match system::get_hardware_info() {
        Ok(i) => i,
        Err(e) => {
            return vec![CheckResult {
                id: "hardware".into(),
                label: "Hardware detection".into(),
                status: CheckStatus::Fail,
                detail: format!("Failed: {e}"),
                hint: None,
            }];
        }
    };

    let mut checks = Vec::new();
    platform_hardware_checks(&info, &mut checks);

    // Memory: unified on Apple Silicon / Strix Halo, system RAM elsewhere
    let ram_status = if info.total_memory_gb >= 64 {
        CheckStatus::Pass
    } else if info.total_memory_gb >= 32 {
        CheckStatus::Warn
    } else {
        CheckStatus::Fail
    };
    checks.push(CheckResult {
        id: "ram".into(),
        label: if cfg!(target_os = "macos") {
            "Unified memory".into()
        } else {
            "System memory".into()
        },
        status: ram_status,
        detail: format!("{} GB", info.total_memory_gb),
        hint: match ram_status {
            CheckStatus::Pass => None,
            CheckStatus::Warn => Some("64 GB+ recommended for 70B models and larger.".into()),
            CheckStatus::Fail => Some("Under 32 GB — stick to small models (7B–14B).".into()),
        },
    });

    checks
}

#[cfg(target_os = "macos")]
fn platform_hardware_checks(info: &system::HardwareInfo, checks: &mut Vec<CheckResult>) {
    // Chip family
    let known_chip = !matches!(info.platform_family.as_str(), "Apple Silicon" | "Unknown");
    checks.push(check(
        "chip",
        "Apple Silicon chip",
        known_chip,
        CheckStatus::Warn,
        format!(
            "{} · {}",
            info.platform_family,
            info.memory_bandwidth.as_deref().unwrap_or("Unknown")
        ),
        "Herd is optimized for Apple Silicon M1–M4 Macs.",
    ));

    // macOS version — 15+ (Sequoia) for full Metal GPU support
    let major: u32 = info
        .os_version
        .split('.')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    checks.push(check(
        "macos",
        "macOS version",
        major >= 15,
        CheckStatus::Warn,
        info.os_version.clone(),
        "macOS 15 Sequoia or later recommended for full MLX GPU support.",
    ));
}

#[cfg(target_os = "linux")]
fn platform_hardware_checks(info: &system::HardwareInfo, checks: &mut Vec<CheckResult>) {
    let gb = |b: u64| b / 1024 / 1024 / 1024;

    // GPU via /sys/class/drm
    let gpu_detail = match &info.gpu_name {
        Some(name) => {
            let mut d = name.clone();
            if let Some(v) = info.gpu_memory_bytes {
                d.push_str(&format!(" · VRAM {} GB", gb(v)));
            }
            if let Some(g) = info.gpu_gtt_bytes {
                d.push_str(&format!(" · GTT {} GB", gb(g)));
            }
            d
        }
        None => "No GPU found in /sys/class/drm".into(),
    };
    checks.push(check(
        "gpu",
        "GPU",
        info.gpu_name.is_some(),
        CheckStatus::Fail,
        gpu_detail,
        "Install the amdgpu driver and mesa-vulkan-drivers.",
    ));

    // Distro
    let is_fedora = info.os_name.to_ascii_lowercase().contains("fedora");
    checks.push(check(
        "distro",
        "Linux distribution",
        is_fedora,
        CheckStatus::Warn,
        format!("{} {}", info.os_name, info.os_version),
        "Herd's Linux build is tested on Fedora; other distros may need different packages.",
    ));

    // Kernel params — large GTT pool so the iGPU can address most of system RAM
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    let has_ttm = cmdline.contains("ttm.pages_limit=");
    checks.push(check(
        "kernel_params",
        "Kernel GPU memory limit",
        has_ttm,
        CheckStatus::Warn,
        if has_ttm {
            "ttm.pages_limit set".into()
        } else {
            "ttm.pages_limit not set — GPU limited to default GTT size".into()
        },
        "Run Linux-AMD/llama-manager.sh → setup to apply kernel parameters via grubby, then reboot.",
    ));
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn platform_hardware_checks(info: &system::HardwareInfo, checks: &mut Vec<CheckResult>) {
    checks.push(check(
        "cpu",
        "CPU",
        true,
        CheckStatus::Warn,
        format!("{} · {} {}", info.cpu_name, info.os_name, info.os_version),
        "",
    ));
}

// ========================================================================
// Dependencies
// ========================================================================

#[cfg(target_os = "macos")]
fn check_dependencies() -> Vec<CheckResult> {
    use std::path::Path;

    let mut checks = Vec::new();
    let venv = crate::engine::mlx::venv_dir();

    // Homebrew
    let brew_exists = Path::new("/opt/homebrew/bin/brew").exists()
        || Path::new("/usr/local/bin/brew").exists();
    checks.push(check(
        "brew",
        "Homebrew",
        brew_exists,
        CheckStatus::Fail,
        if brew_exists { "Installed".into() } else { "Not found".into() },
        "Install from https://brew.sh",
    ));

    // Python venv
    let venv_exists = venv
        .as_ref()
        .map(|v| v.join("bin/python").exists())
        .unwrap_or(false);
    checks.push(check(
        "venv",
        "Python virtual environment",
        venv_exists,
        CheckStatus::Fail,
        if venv_exists {
            "~/traveller-referee-env".into()
        } else {
            "Not created".into()
        },
        "Run the macOS setup script: mac/llama-manager.zsh → option 1.",
    ));

    // MLX installed in venv (scan site-packages under any python version dir)
    let mlx_found = venv
        .as_ref()
        .and_then(|v| {
            let lib = v.join("lib");
            if !lib.exists() {
                return None;
            }
            lib.read_dir().ok().map(|rd| {
                rd.flatten()
                    .any(|e| e.path().join("site-packages/mlx").exists())
            })
        })
        .unwrap_or(false);
    checks.push(check(
        "mlx",
        "MLX framework",
        mlx_found,
        CheckStatus::Warn,
        if mlx_found {
            "Installed in venv".into()
        } else {
            "Not detected".into()
        },
        "Activate venv and run: pip install mlx mlx-lm",
    ));

    checks
}

#[cfg(target_os = "linux")]
fn check_dependencies() -> Vec<CheckResult> {
    let mut checks = Vec::new();

    // dnf
    let dnf = which("dnf");
    checks.push(check(
        "dnf",
        "dnf package manager",
        dnf.is_some(),
        CheckStatus::Warn,
        dnf.map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Not found".into()),
        "Herd's Linux setup hints assume Fedora (dnf). Install equivalents with your package manager.",
    ));

    // Vulkan: one vulkaninfo --summary run feeds the device and driver checks
    let summary = std::process::Command::new("vulkaninfo")
        .arg("--summary")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let values = |key: &str| -> Vec<String> {
        summary
            .as_deref()
            .unwrap_or("")
            .lines()
            .filter_map(|l| {
                l.trim()
                    .strip_prefix(key)
                    .and_then(|rest| rest.split_once('='))
                    .map(|(_, v)| v.trim().to_string())
            })
            .collect()
    };

    match &summary {
        None => checks.push(check(
            "vulkan",
            "Vulkan device",
            false,
            CheckStatus::Fail,
            "vulkaninfo not found".into(),
            "sudo dnf install vulkan-tools mesa-vulkan-drivers",
        )),
        Some(_) => {
            let device = values("deviceName")
                .into_iter()
                .find(|n| !n.to_ascii_lowercase().contains("llvmpipe"));
            checks.push(check(
                "vulkan",
                "Vulkan device",
                device.is_some(),
                CheckStatus::Fail,
                device.unwrap_or_else(|| "Only software (llvmpipe) device found".into()),
                "sudo dnf install mesa-vulkan-drivers",
            ));
        }
    }

    // RADV — Herd launches llama-server with AMD_VULKAN_ICD=RADV
    let env_radv = std::env::var("AMD_VULKAN_ICD")
        .map(|v| v.eq_ignore_ascii_case("RADV"))
        .unwrap_or(false);
    let driver_radv = values("driverName")
        .iter()
        .any(|d| d.to_ascii_lowercase().contains("radv"));
    checks.push(check(
        "radv",
        "RADV Vulkan driver",
        driver_radv,
        CheckStatus::Warn,
        if driver_radv {
            if env_radv {
                "radv · AMD_VULKAN_ICD=RADV".into()
            } else {
                "radv".into()
            }
        } else {
            "RADV driver not reported by vulkaninfo".into()
        },
        "sudo dnf install mesa-vulkan-drivers (Herd sets AMD_VULKAN_ICD=RADV for the server).",
    ));

    checks.push(llama_server_check());
    checks
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn check_dependencies() -> Vec<CheckResult> {
    vec![llama_server_check()]
}

#[cfg(not(target_os = "macos"))]
fn llama_server_check() -> CheckResult {
    let configured = settings::get_settings().ok().and_then(|s| s.llama_server_path);
    let found = crate::engine::llamacpp::find_llama_server(configured.as_deref());
    check(
        "llama_server",
        "llama-server binary",
        found.is_some(),
        CheckStatus::Fail,
        found
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Not found".into()),
        "Build llama.cpp via Linux-AMD/llama-manager.sh → setup, or set the binary path in Settings.",
    )
}

// ========================================================================
// Models
// ========================================================================

fn check_models() -> Vec<CheckResult> {
    let mut checks = Vec::new();

    match models::list_models() {
        Ok(list) => {
            let total_gb: u64 = list.iter().map(|m| m.size_bytes).sum::<u64>() / 1024 / 1024 / 1024;
            if list.is_empty() {
                checks.push(CheckResult {
                    id: "model_inventory".into(),
                    label: "Model inventory".into(),
                    status: CheckStatus::Warn,
                    detail: "No models found in ~/models".into(),
                    hint: Some("Open the Models page and click Download model.".into()),
                });
            } else {
                checks.push(CheckResult {
                    id: "model_inventory".into(),
                    label: "Model inventory".into(),
                    status: CheckStatus::Pass,
                    detail: format!(
                        "{} model{} · {} GB total",
                        list.len(),
                        if list.len() == 1 { "" } else { "s" },
                        total_gb
                    ),
                    hint: None,
                });
            }
        }
        Err(e) => {
            checks.push(CheckResult {
                id: "model_inventory".into(),
                label: "Model inventory".into(),
                status: CheckStatus::Fail,
                detail: format!("Failed: {e}"),
                hint: None,
            });
        }
    }

    let authed = models::check_hf_auth();
    checks.push(check(
        "hf_auth",
        "Hugging Face auth",
        authed,
        CheckStatus::Warn,
        if authed {
            "Token found".into()
        } else {
            "Not logged in".into()
        },
        "Open Terminal and run: hf auth login",
    ));

    checks
}

// ========================================================================
// Server
// ========================================================================

async fn check_server(app_settings: &settings::Settings) -> Vec<CheckResult> {
    let mut checks = Vec::new();

    // Server endpoint health (via HTTP probe — doesn't require managed child)
    let host = app_settings.default_host.clone();
    let port = app_settings.default_port;
    match server::check_server_status(host.clone(), port).await {
        Ok(s) if s.running => {
            checks.push(CheckResult {
                id: "server_health".into(),
                label: "Server endpoint".into(),
                status: CheckStatus::Pass,
                detail: format!("Responding at {}", s.endpoint),
                hint: None,
            });
        }
        _ => {
            checks.push(CheckResult {
                id: "server_health".into(),
                label: "Server endpoint".into(),
                status: CheckStatus::Warn,
                detail: format!("Not running on {host}:{port}"),
                hint: Some("Open the Server page and click Start server.".into()),
            });
        }
    }

    // Auto-start (LaunchAgent on macOS, systemd user unit on Linux)
    if let Ok(status) = settings::autostart_status() {
        if status.kind != "unsupported" {
            let label = if status.kind == "launchagent" {
                "LaunchAgent (auto-start)"
            } else {
                "systemd user unit (auto-start)"
            };
            checks.push(check(
                "autostart",
                label,
                status.installed,
                CheckStatus::Warn,
                if status.installed {
                    "Installed".into()
                } else {
                    "Not installed — server won't auto-start at login".into()
                },
                "Install from Settings → Auto-start on login.",
            ));
        }
    }

    checks
}

// ========================================================================
// Integrations
// ========================================================================

fn check_integrations() -> Vec<CheckResult> {
    let mut checks = Vec::new();

    // Node.js — PATH first; GUI apps on macOS get a minimal PATH, so also try Homebrew
    let mut node = which("node");
    if node.is_none() && cfg!(target_os = "macos") {
        node = ["/opt/homebrew/bin/node", "/usr/local/bin/node"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.exists());
    }
    let node_hint = if cfg!(target_os = "macos") {
        "Install: brew install node"
    } else if cfg!(target_os = "linux") {
        "Install: sudo dnf install nodejs npm"
    } else {
        "Install Node.js from https://nodejs.org"
    };
    checks.push(check(
        "node",
        "Node.js (for Traveller AI)",
        node.is_some(),
        CheckStatus::Warn,
        node.map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Not found".into()),
        node_hint,
    ));

    // Traveller AI repo — try a few common spots
    if let Some(home) = dirs::home_dir() {
        let candidates = [
            home.join("Documents/_Repos/Traveller_AI/package.json"),
            home.join("_Repos/Traveller_AI/package.json"),
            home.join("Traveller_AI/package.json"),
        ];
        let found = candidates.iter().find(|p| p.exists());
        if let Some(pkg) = found {
            let dir = pkg.parent().unwrap().to_string_lossy().into_owned();
            checks.push(CheckResult {
                id: "traveller_ai".into(),
                label: "Traveller AI repo".into(),
                status: CheckStatus::Pass,
                detail: dir,
                hint: None,
            });
        } else {
            checks.push(CheckResult {
                id: "traveller_ai".into(),
                label: "Traveller AI repo".into(),
                status: CheckStatus::Warn,
                detail: "Not found in common locations".into(),
                hint: Some("Configure the path in Settings (coming in Phase 5).".into()),
            });
        }
    }

    checks
}
