use serde::Serialize;
use std::path::Path;

use crate::commands::{models, server, system};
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
            checks: check_server().await,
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
// Individual check groups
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

    // Chip family
    let known_chip = !matches!(info.chip_family.as_str(), "Apple Silicon" | "Unknown");
    checks.push(CheckResult {
        id: "chip".into(),
        label: "Apple Silicon chip".into(),
        status: if known_chip {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: format!("{} · {}", info.chip_family, info.memory_bandwidth),
        hint: if known_chip {
            None
        } else {
            Some("Herd is optimized for Apple Silicon M1–M4 Macs.".into())
        },
    });

    // Unified memory
    let ram_status = if info.total_memory_gb >= 64 {
        CheckStatus::Pass
    } else if info.total_memory_gb >= 32 {
        CheckStatus::Warn
    } else {
        CheckStatus::Fail
    };
    checks.push(CheckResult {
        id: "ram".into(),
        label: "Unified memory".into(),
        status: ram_status,
        detail: format!("{} GB", info.total_memory_gb),
        hint: match ram_status {
            CheckStatus::Pass => None,
            CheckStatus::Warn => Some("64 GB+ recommended for 70B models and larger.".into()),
            CheckStatus::Fail => Some("Under 32 GB — stick to small models (7B–14B).".into()),
        },
    });

    // macOS version — 15+ (Sequoia) for full Metal GPU support
    let major: u32 = info
        .macos_version
        .split('.')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let macos_ok = major >= 15;
    checks.push(CheckResult {
        id: "macos".into(),
        label: "macOS version".into(),
        status: if macos_ok {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: info.macos_version.clone(),
        hint: if macos_ok {
            None
        } else {
            Some("macOS 15 Sequoia or later recommended for full MLX GPU support.".into())
        },
    });

    checks
}

fn check_dependencies() -> Vec<CheckResult> {
    let mut checks = Vec::new();
    let home = dirs::home_dir();

    // Homebrew
    let brew_exists = Path::new("/opt/homebrew/bin/brew").exists()
        || Path::new("/usr/local/bin/brew").exists();
    checks.push(CheckResult {
        id: "brew".into(),
        label: "Homebrew".into(),
        status: if brew_exists {
            CheckStatus::Pass
        } else {
            CheckStatus::Fail
        },
        detail: if brew_exists {
            "Installed".into()
        } else {
            "Not found".into()
        },
        hint: if brew_exists {
            None
        } else {
            Some("Install from https://brew.sh".into())
        },
    });

    // Python venv
    let venv_path = home
        .as_ref()
        .map(|h| h.join("traveller-referee-env/bin/python"));
    let venv_exists = venv_path.as_ref().map(|p| p.exists()).unwrap_or(false);
    checks.push(CheckResult {
        id: "venv".into(),
        label: "Python virtual environment".into(),
        status: if venv_exists {
            CheckStatus::Pass
        } else {
            CheckStatus::Fail
        },
        detail: if venv_exists {
            "~/traveller-referee-env".into()
        } else {
            "Not created".into()
        },
        hint: if venv_exists {
            None
        } else {
            Some("Run the macOS setup script: mac/llama-manager.zsh → option 1.".into())
        },
    });

    // MLX installed in venv (scan site-packages under any python version dir)
    let mlx_found = home
        .as_ref()
        .and_then(|h| {
            let lib = h.join("traveller-referee-env/lib");
            if !lib.exists() {
                return None;
            }
            lib.read_dir().ok().map(|rd| {
                rd.flatten()
                    .any(|e| e.path().join("site-packages/mlx").exists())
            })
        })
        .unwrap_or(false);
    checks.push(CheckResult {
        id: "mlx".into(),
        label: "MLX framework".into(),
        status: if mlx_found {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: if mlx_found {
            "Installed in venv".into()
        } else {
            "Not detected".into()
        },
        hint: if mlx_found {
            None
        } else {
            Some("Activate venv and run: pip install mlx mlx-lm".into())
        },
    });

    checks
}

fn check_models() -> Vec<CheckResult> {
    let mut checks = Vec::new();

    match models::list_mlx_models() {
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
    checks.push(CheckResult {
        id: "hf_auth".into(),
        label: "Hugging Face auth".into(),
        status: if authed {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: if authed {
            "Token found".into()
        } else {
            "Not logged in".into()
        },
        hint: if authed {
            None
        } else {
            Some("Open Terminal and run: hf auth login".into())
        },
    });

    checks
}

async fn check_server() -> Vec<CheckResult> {
    let mut checks = Vec::new();

    // Server endpoint health (via HTTP probe — doesn't require managed child)
    match server::check_server_status("127.0.0.1".into(), 8080).await {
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
                detail: "Not running on 127.0.0.1:8080".into(),
                hint: Some("Open the Server page and click Start server.".into()),
            });
        }
    }

    // LaunchAgent (Phase 5 will install this; for now just report)
    let plist_exists = dirs::home_dir()
        .map(|h| h.join("Library/LaunchAgents/com.herd.app.plist").exists())
        .unwrap_or(false);
    checks.push(CheckResult {
        id: "launchagent".into(),
        label: "LaunchAgent (auto-start)".into(),
        status: if plist_exists {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: if plist_exists {
            "Installed".into()
        } else {
            "Not installed — server won't auto-start at login".into()
        },
        hint: if plist_exists {
            None
        } else {
            Some("Install from Settings (coming in Phase 5).".into())
        },
    });

    checks
}

fn check_integrations() -> Vec<CheckResult> {
    let mut checks = Vec::new();

    // Node.js
    let node_paths = ["/opt/homebrew/bin/node", "/usr/local/bin/node"];
    let node_found = node_paths.iter().find(|p| Path::new(p).exists());
    checks.push(CheckResult {
        id: "node".into(),
        label: "Node.js (for Traveller AI)".into(),
        status: if node_found.is_some() {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail: node_found
            .map(|p| p.to_string())
            .unwrap_or_else(|| "Not found".into()),
        hint: if node_found.is_some() {
            None
        } else {
            Some("Install: brew install node".into())
        },
    });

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
