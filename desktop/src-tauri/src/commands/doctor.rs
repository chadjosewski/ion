use serde::Serialize;
#[cfg(not(target_os = "macos"))]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(not(target_os = "macos"))]
use std::time::Duration;

use crate::commands::{models, server, settings, system};
#[cfg(not(target_os = "macos"))]
use crate::engine::llamacpp::ServerBinary;
use crate::{HerdError, HerdResult};

#[cfg_attr(not(windows), allow(dead_code))]
mod windows_engine;

#[cfg(not(target_os = "macos"))]
pub(crate) fn engine_build_number(text: &str) -> Option<u32> {
    windows_engine::build_number(text)
}
#[cfg_attr(not(windows), allow(dead_code))]
mod windows_hardware;

#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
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
pub async fn run_doctor_checks(
    state: tauri::State<'_, crate::AppState>,
) -> HerdResult<DoctorReport> {
    let app_settings = tokio::task::spawn_blocking(settings::get_settings_sync)
        .await
        .map_err(|e| HerdError::System(format!("doctor settings read stopped: {e}")))??;

    // vulkaninfo, the llama-server probes and the model scan block, so they
    // run off the async workers.
    let blocking_settings = app_settings.clone();
    let (hardware, dependencies, models) = tokio::task::spawn_blocking(move || {
        // One fresh vulkaninfo run feeds both the hardware and the Vulkan checks.
        #[cfg(target_os = "linux")]
        system::refresh_vulkan_probe();
        #[cfg(windows)]
        system::nvidia::cached(true);
        let dependencies = check_dependencies(&blocking_settings);
        // The settings were read above; a read failure now only skips the line.
        #[cfg(not(target_os = "macos"))]
        let dependencies = with_unused_engine_path(
            dependencies,
            settings::unused_engine_path_sync().ok().flatten().as_deref(),
            blocking_settings.llama_server_path.as_deref(),
        );
        (check_hardware(), dependencies, check_models())
    })
    .await
    .map_err(|e| HerdError::System(format!("doctor checks stopped: {e}")))?;

    let sections = vec![
        CheckSection {
            title: "Hardware".to_string(),
            checks: hardware,
        },
        CheckSection {
            title: "Dependencies".to_string(),
            checks: dependencies,
        },
        CheckSection {
            title: "Models".to_string(),
            checks: models,
        },
        CheckSection {
            title: "Server".to_string(),
            checks: check_server(&app_settings, state.server.clone()).await,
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
#[cfg(target_os = "linux")]
fn which(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
}

/// An error's message without the variant's prefix ("server request failed: ").
#[cfg(not(target_os = "macos"))]
fn error_text(e: &HerdError) -> String {
    match e {
        HerdError::System(msg) | HerdError::Server(msg) => msg.clone(),
        other => other.to_string(),
    }
}

// ========================================================================
// Hardware
// ========================================================================

fn check_hardware() -> Vec<CheckResult> {
    let info = match system::hardware_info() {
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

    // Memory: unified on Apple Silicon. Elsewhere system RAM, plus the VRAM
    // carve-out of an integrated GPU (Strix Halo), which MemTotal leaves out.
    let ram_status = if info.total_memory_gb >= 64 {
        CheckStatus::Pass
    } else if info.total_memory_gb >= 32 {
        CheckStatus::Warn
    } else {
        CheckStatus::Fail
    };
    let (label, detail) = memory_label_and_detail(&info);
    checks.push(CheckResult {
        id: "ram".into(),
        label,
        status: ram_status,
        detail,
        hint: match ram_status {
            CheckStatus::Pass => None,
            CheckStatus::Warn => Some("64 GB+ recommended for 70B models and larger.".into()),
            CheckStatus::Fail => Some("Under 32 GB — stick to small models (7B–14B).".into()),
        },
    });

    checks
}

/// The memory check's label and detail, naming what the total counts.
fn memory_label_and_detail(info: &system::HardwareInfo) -> (String, String) {
    match info.gpu_carveout_gb {
        Some(carveout) => (
            "Memory (system RAM + GPU carve-out)".into(),
            format!(
                "{} GB: {} GB system RAM + {carveout} GB GPU carve-out",
                info.total_memory_gb, info.system_memory_gb
            ),
        ),
        None if cfg!(target_os = "macos") => (
            "Unified memory".into(),
            format!("{} GB", info.total_memory_gb),
        ),
        None => (
            "System memory".into(),
            format!("{} GB", info.total_memory_gb),
        ),
    }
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

    // Kernel params — the TTM limit sizes GTT, the RAM the iGPU can map
    checks.push(linux::ttm_check(read_ttm_verdict()));
}

/// The TTM limit in effect (sysfs, which also reflects amd-ttm's modprobe.d
/// setting) against the one Linux-AMD's setup_kernel_params sets.
#[cfg(target_os = "linux")]
fn read_ttm_verdict() -> linux::TtmVerdict {
    use std::fs;

    let active = fs::read_to_string("/sys/module/ttm/parameters/pages_limit")
        .ok()
        .and_then(|s| s.trim().parse().ok());
    let mem_total_kib = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| linux::meminfo_kib(&m, "MemTotal"))
        .unwrap_or(0);
    // The next boot's value: grubby --update-kernel=ALL also rewrites
    // /etc/kernel/cmdline, and a command-line value beats modprobe.d (kmod
    // applies it last).
    let next_boot = fs::read_to_string("/etc/kernel/cmdline")
        .ok()
        .and_then(|c| linux::cmdline_ttm_limit(&c))
        .or_else(modprobe_d_ttm_limit);
    linux::ttm_verdict(active, mem_total_kib, next_boot)
}

/// `options ttm … pages_limit=N` in modprobe.d (AMD's amd-ttm writes
/// /etc/modprobe.d/ttm.conf). Like kmod: a file in an earlier directory hides
/// one of the same name in a later one, files are read in name order, and the
/// last value wins.
#[cfg(target_os = "linux")]
fn modprobe_d_ttm_limit() -> Option<u64> {
    let dirs = [
        "/etc/modprobe.d",
        "/run/modprobe.d",
        "/usr/local/lib/modprobe.d",
        "/usr/lib/modprobe.d",
    ];
    let mut files = std::collections::BTreeMap::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if Path::new(&name).extension().is_some_and(|x| x == "conf") {
                files.entry(name).or_insert_with(|| entry.path());
            }
        }
    }
    files
        .values()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|text| linux::modprobe_ttm_limit(&text))
        .next_back()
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
    #[cfg(windows)]
    checks.extend(windows_hardware::checks(&system::nvidia::cached(false)));
}

// ========================================================================
// Dependencies
// ========================================================================

#[cfg(target_os = "macos")]
fn check_dependencies(_app_settings: &settings::Settings) -> Vec<CheckResult> {
    use std::path::Path;

    let mut checks = Vec::new();
    let (venv, venv_error) = match crate::engine::mlx::try_venv_dir() {
        Ok(venv) => (venv, None),
        Err(error) => (None, Some(error.to_string())),
    };

    // Homebrew
    let brew_exists =
        Path::new("/opt/homebrew/bin/brew").exists() || Path::new("/usr/local/bin/brew").exists();
    checks.push(check(
        "brew",
        "Homebrew",
        brew_exists,
        CheckStatus::Fail,
        if brew_exists {
            "Installed".into()
        } else {
            "Not found".into()
        },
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
        if let Some(error) = venv_error {
            error
        } else if venv_exists {
            venv.as_ref().unwrap().display().to_string()
        } else {
            "Not created".into()
        },
        "Check the Python environment path in Settings, or run mac/llama-manager.zsh → option 1.",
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
fn check_dependencies(app_settings: &settings::Settings) -> Vec<CheckResult> {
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

    // Vulkan: vulkaninfo, and the device list of the llama-server Start launches
    let probe = system::vulkan_probe();
    let server = resolve_server(app_settings);
    let listed = match &server {
        Ok(bin) => list_server_devices(&bin.path),
        Err(_) => linux::ServerDevices::NotRun,
    };
    checks.push(linux::vulkan_check(&probe, &listed));
    // RADV — Herd launches llama-server with AMD_VULKAN_ICD=RADV
    checks.push(linux::radv_check(&probe, &listed));

    checks.push(llama_server_check(app_settings, &server));
    checks.push(windows_engine::credential_check(app_settings));
    checks
}

#[cfg(windows)]
fn check_dependencies(app_settings: &settings::Settings) -> Vec<CheckResult> {
    windows_engine::checks(app_settings)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn check_dependencies(app_settings: &settings::Settings) -> Vec<CheckResult> {
    vec![llama_server_check(
        app_settings,
        &resolve_server(app_settings),
    )]
}

/// settings.json holds an engine path that paths.json overrides with
/// `in_effect`, so Start does not use it. Settings → Paths can adopt it.
#[cfg(not(target_os = "macos"))]
fn unused_engine_path_check(stored: &str, in_effect: Option<&str>) -> CheckResult {
    let instead = match in_effect {
        Some(path) => format!("sets {path}"),
        None => "sets no engine path, so Herd detects one".into(),
    };
    CheckResult {
        id: "engine_path_unused".into(),
        label: "Stored engine path".into(),
        status: CheckStatus::Warn,
        detail: format!("Not in use: {stored}"),
        hint: Some(format!(
            "The settings file holds this path, but the paths file {instead}. \
             In Settings → Paths, choose Use this path to use it, or Forget stored path to remove it."
        )),
    }
}

/// `dependencies` with the Stored engine path warning added when the settings
/// file holds an engine path (`stored`) that the paths file's `in_effect` overrides.
#[cfg(not(target_os = "macos"))]
fn with_unused_engine_path(
    mut dependencies: Vec<CheckResult>,
    stored: Option<&str>,
    in_effect: Option<&str>,
) -> Vec<CheckResult> {
    if let Some(stored) = stored {
        dependencies.push(unused_engine_path_check(stored, in_effect));
    }
    dependencies
}

/// How long `llama-server --version` and `--list-devices` may run; both load
/// the GPU backends first.
#[cfg(not(target_os = "macos"))]
const SERVER_PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// The llama-server Start would launch, found by the same resolver.
#[cfg(not(target_os = "macos"))]
fn resolve_server(app_settings: &settings::Settings) -> HerdResult<ServerBinary> {
    crate::engine::llamacpp::resolve_llama_server(app_settings.llama_server_path.as_deref())
}

#[cfg(not(target_os = "macos"))]
#[cfg_attr(windows, allow(dead_code))] // Windows uses the CUDA-specific checks.
fn llama_server_check(
    app_settings: &settings::Settings,
    found: &HerdResult<ServerBinary>,
) -> CheckResult {
    let configured = app_settings
        .llama_server_path
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty());
    let version = found.as_ref().ok().map(|bin| server_version(&bin.path));
    server_binary_check(configured, found, version)
}

/// What `<llama-server> --version` gave.
#[cfg(not(target_os = "macos"))]
#[derive(Debug)]
enum VersionProbe {
    /// Its "version: …" line.
    Version(String),
    /// It could not run or exited with an error, and why.
    Failed(String),
    TimedOut,
}

#[cfg(not(target_os = "macos"))]
fn server_version(bin: &Path) -> VersionProbe {
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("--version");
    crate::engine::llamacpp::apply_platform_env(&mut cmd);
    match system::run_with_timeout(&mut cmd, SERVER_PROBE_TIMEOUT) {
        Err(e) => VersionProbe::Failed(format!("cannot run it: {e}")),
        Ok(None) => VersionProbe::TimedOut,
        Ok(Some(out)) => {
            // llama.cpp prints its build info to stderr.
            let mut text = String::from_utf8_lossy(&out.stderr).into_owned();
            text.push('\n');
            text.push_str(&String::from_utf8_lossy(&out.stdout));
            let line = version_line(&text);
            match (out.status.success(), line) {
                (true, Some(line)) => VersionProbe::Version(line),
                (true, None) => VersionProbe::Failed("--version printed nothing".into()),
                (false, line) => VersionProbe::Failed(format!(
                    "--version failed ({}){}",
                    out.status,
                    line.map(|l| format!(": {l}")).unwrap_or_default()
                )),
            }
        }
    }
}

/// The "version: …" line of llama.cpp's build info, else the first line.
#[cfg(not(target_os = "macos"))]
fn version_line(text: &str) -> Option<String> {
    let lines = || text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines()
        .find(|l| l.starts_with("version:"))
        .or_else(|| lines().next())
        .map(String::from)
}

/// The binary check: a Settings path Start refuses fails; otherwise the
/// resolved path, where it came from, and its version.
#[cfg(not(target_os = "macos"))]
#[cfg_attr(windows, allow(dead_code))] // Retained for Unix and pure verdict tests.
fn server_binary_check(
    configured: bool,
    found: &HerdResult<ServerBinary>,
    version: Option<VersionProbe>,
) -> CheckResult {
    const ID: &str = "llama_server";
    const LABEL: &str = "llama-server binary";
    let result = |status, detail: String, hint: Option<String>| CheckResult {
        id: ID.into(),
        label: LABEL.into(),
        status,
        detail,
        hint,
    };
    let bin = match found {
        Ok(bin) => bin,
        Err(e) if configured => {
            return result(
                CheckStatus::Fail,
                error_text(e),
                Some(
                    "Start refuses this path too. Fix it in Settings, or clear it to auto-detect."
                        .into(),
                ),
            );
        }
        Err(e) => {
            let packages = if cfg!(target_os = "linux") {
                " Setup installs the build packages; by hand: sudo dnf install vulkan-headers \
                 vulkan-loader-devel spirv-headers-devel vulkan-tools mesa-vulkan-drivers \
                 glslang glslc"
            } else {
                ""
            };
            return result(
                CheckStatus::Fail,
                "Not found".into(),
                Some(format!("{}{packages}", error_text(e))),
            );
        }
    };
    let found_at = format!("{} ({})", bin.path.display(), bin.source.label());
    let skipped =
        (!bin.skipped.is_empty()).then(|| format!("Passed over: {}.", bin.skipped.join("; ")));
    let rebuild = "Start runs this binary too. Rebuild it via Linux-AMD/llama-manager.sh → setup, \
                   or set another binary in Settings.";
    match version {
        Some(VersionProbe::Version(v)) => {
            result(CheckStatus::Pass, format!("{found_at} · {v}"), skipped)
        }
        Some(VersionProbe::Failed(why)) => result(
            CheckStatus::Fail,
            format!("{found_at}: {why}"),
            Some(rebuild.into()),
        ),
        Some(VersionProbe::TimedOut) => result(
            CheckStatus::Warn,
            format!(
                "{found_at}: --version did not finish within {} s",
                SERVER_PROBE_TIMEOUT.as_secs()
            ),
            Some(rebuild.into()),
        ),
        None => result(CheckStatus::Pass, found_at, skipped),
    }
}

/// `<llama-server> --list-devices`, run as Start runs it (AMD_VULKAN_ICD=RADV).
#[cfg(target_os = "linux")]
fn list_server_devices(bin: &Path) -> linux::ServerDevices {
    use linux::ServerDevices;

    let mut cmd = std::process::Command::new(bin);
    cmd.arg("--list-devices").env("AMD_VULKAN_ICD", "RADV");
    match system::run_with_timeout(&mut cmd, SERVER_PROBE_TIMEOUT) {
        Err(e) => ServerDevices::Failed(format!("cannot run it: {e}")),
        Ok(None) => ServerDevices::Failed(format!(
            "it did not finish within {} s",
            SERVER_PROBE_TIMEOUT.as_secs()
        )),
        Ok(Some(out)) => {
            let listed = linux::parse_list_devices(&String::from_utf8_lossy(&out.stdout))
                .or_else(|| linux::parse_list_devices(&String::from_utf8_lossy(&out.stderr)));
            match listed {
                Some(devices) => ServerDevices::Listed(devices),
                None => ServerDevices::Failed(
                    system::first_line(&out.stderr)
                        .unwrap_or_else(|| format!("it printed no device list ({})", out.status)),
                ),
            }
        }
    }
}

// ========================================================================
// Models
// ========================================================================

fn check_models() -> Vec<CheckResult> {
    let mut checks = Vec::new();

    match models::model_inventory() {
        Ok((models_dir, list)) => {
            let total_gb: u64 = list.iter().map(|m| m.size_bytes).sum::<u64>() / 1024 / 1024 / 1024;
            if list.is_empty() {
                checks.push(CheckResult {
                    id: "model_inventory".into(),
                    label: "Model inventory".into(),
                    status: CheckStatus::Warn,
                    detail: format!("No models found in {}", models_dir.display()),
                    hint: Some("Open Home and click + Download.".into()),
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

    let (authed, detail) = match crate::hf_auth::status() {
        Ok(status) if status.configured => (
            true,
            format!(
                "Token configured via {}; repository access is checked when downloading",
                status.source.unwrap_or("token_file")
            ),
        ),
        Ok(_) => (
            false,
            "No token configured; public models can download anonymously".into(),
        ),
        Err(error) => (false, error.to_string()),
    };
    checks.push(check(
        "hf_auth",
        "Hugging Face auth",
        authed,
        CheckStatus::Warn,
        detail,
        "Save a Hugging Face token in Settings for private or gated models, and accept any required model license on huggingface.co.",
    ));

    checks
}

// ========================================================================
// Server
// ========================================================================

async fn check_server(
    app_settings: &settings::Settings,
    managed: std::sync::Arc<tokio::sync::Mutex<crate::state::ServerSlot>>,
) -> Vec<CheckResult> {
    let mut checks = Vec::new();

    // Server endpoint health (via HTTP probe — doesn't require managed child).
    // The endpoint is host:port as server.rs formats it, IPv6 bracketed.
    let host = app_settings.default_host.clone();
    let port = app_settings.default_port;
    match server::probe_server(host.clone(), port, false, Some(managed.clone())).await {
        Ok(s) if s.running => {
            checks.push(CheckResult {
                id: "server_health".into(),
                label: "Server endpoint".into(),
                status: CheckStatus::Pass,
                detail: format!("Responding at {}", s.endpoint),
                hint: None,
            });
        }
        probe => {
            let detail = match probe {
                Ok(s) => format!("Not running on {}", s.endpoint),
                Err(e) => format!(
                    "{} answers, but not with a model list: {e}",
                    server::server_url(&host, port)
                ),
            };
            checks.push(CheckResult {
                id: "server_health".into(),
                label: "Server endpoint".into(),
                status: CheckStatus::Warn,
                detail,
                hint: Some("Open Home and click Start server.".into()),
            });
        }
    }

    // Auto-start is reported by the platform's installed job mechanism.
    match settings::autostart_status().await {
        Ok(status) => {
            #[cfg(windows)]
            let status = {
                let mut status = status;
                if managed.lock().await.snapshot().phase != crate::state::ServerPhase::Stopped {
                    // The desktop's responding child does not prove task readiness.
                    status.loaded = false;
                }
                status
            };
            match status.kind.as_str() {
                "unsupported" => {}
                "scheduledtask" => checks.push(scheduled_task_check(&status)),
                "launchagent" => checks.push(launchagent_check(&status)),
                _ => checks.push(linux::systemd_autostart_check(&status)),
            }
        }
        Err(error) => checks.push(CheckResult {
            id: "autostart".into(),
            label: if cfg!(windows) {
                "Task Scheduler (auto-start)"
            } else {
                "Login service (auto-start)"
            }
            .into(),
            status: CheckStatus::Warn,
            detail: format!("Unable to verify auto-start: {error}"),
            hint: Some(
                "Open Settings → Auto-start on login and inspect the service before changing it."
                    .into(),
            ),
        }),
    }

    checks
}

fn launchagent_check(status: &settings::AutostartStatus) -> CheckResult {
    let detail = if !status.installed {
        "Not installed — server won't auto-start at login"
    } else {
        match status.task_running {
            Some(true) => "LaunchAgent running; model readiness unverified",
            Some(false) => "Installed, LaunchAgent not running",
            None => "Installed, LaunchAgent state unknown",
        }
    };
    CheckResult {
        id: "autostart".into(), label: "LaunchAgent (auto-start)".into(),
        status: if status.installed && status.task_running.is_some() && status.conflict.is_none() { CheckStatus::Pass } else { CheckStatus::Warn },
        detail: detail.into(),
        hint: Some(status.conflict.clone().unwrap_or_else(||
            "Manage the user LaunchAgent in Settings → Auto-start on login. Service state does not prove endpoint ownership or model readiness.".into())),
    }
}

fn scheduled_task_check(status: &settings::AutostartStatus) -> CheckResult {
    let detail = if status.installed {
        let state = if status.task_running == Some(true) {
            "Task running"
        } else {
            "Installed, task not running"
        };
        match status.bound_preset_name.as_deref() {
            Some(name) => format!("{state} · preset: {name}"),
            None => format!("{state} · bound preset unavailable"),
        }
    } else {
        "Not installed — server won't auto-start at sign-in".into()
    };
    CheckResult {
        id: "autostart".into(),
        label: "Task Scheduler (auto-start)".into(),
        status: if status.installed {
            CheckStatus::Pass
        } else {
            CheckStatus::Warn
        },
        detail,
        hint: if status.installed {
            Some("Manage the per-user task in Settings → Auto-start on login. Task installation does not prove the server is ready.".into())
        } else {
            Some(
                "Choose a default preset, then install from Settings → Auto-start on login.".into(),
            )
        },
    }
}

// ========================================================================
// Linux check logic
// ========================================================================

/// The Linux checks' decisions, free of I/O so they are tested on every platform.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux {
    use super::{CheckResult, CheckStatus};
    use crate::commands::settings::AutostartStatus;
    use crate::commands::system::vulkan::VulkanProbe;

    // --------------------------------------------------------------------
    // TTM limit (kernel parameter ttm.pages_limit)
    // --------------------------------------------------------------------

    /// RAM that Linux-AMD's setup_kernel_params leaves to the OS
    /// (OS_MEM_RESERVE_GB=8 in common.sh), in KiB.
    const TTM_OS_RESERVE_KIB: u64 = 8 * 1024 * 1024;

    /// 4 KiB pages per GiB.
    const PAGES_PER_GIB: u64 = 262_144;

    /// How far below the target a limit may fall and still count. MemTotal
    /// leaves out the kernel image, so it moves by a few pages between kernel
    /// versions, and a limit setup applied would then miss the new target.
    pub const TTM_MARGIN_PAGES: u64 = PAGES_PER_GIB;

    #[derive(Debug, PartialEq, Eq)]
    pub enum TtmVerdict {
        /// No /sys/module/ttm: no GPU driver that uses TTM is loaded.
        NotLoaded,
        /// RAM is not above the OS reserve, so setup raises nothing.
        TooLittleRam,
        /// The limit in effect covers what setup sets.
        Raised { pages: u64 },
        /// A limit that covers it is set for the next boot.
        RebootPending { configured: u64, active: u64 },
        /// Lower than what setup sets; `target` is that value.
        Low { active: u64, target: u64 },
    }

    /// A /proc/meminfo field in KiB ("MemTotal:  131072000 kB").
    pub fn meminfo_kib(meminfo: &str, key: &str) -> Option<u64> {
        meminfo.lines().find_map(|line| {
            line.strip_prefix(key)?
                .strip_prefix(':')?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
    }

    /// setup_kernel_params' ttm.pages_limit: (MemTotal_KiB - reserve_KiB) / 4
    /// KiB pages. None when RAM is not above the reserve.
    pub fn ttm_target_pages(mem_total_kib: u64) -> Option<u64> {
        mem_total_kib
            .checked_sub(TTM_OS_RESERVE_KIB)
            .map(|kib| kib / 4)
            .filter(|&pages| pages > 0)
    }

    /// The value of the last `ttm.pages_limit=` word on a kernel command line
    /// (the kernel applies the last one). Whole words only.
    pub fn cmdline_ttm_limit(cmdline: &str) -> Option<u64> {
        cmdline
            .split_whitespace()
            .filter_map(|word| word.strip_prefix("ttm.pages_limit="))
            .next_back()
            .and_then(|v| v.trim_matches('"').parse().ok())
    }

    /// pages_limit from the `options ttm …` lines of a modprobe.d file; the
    /// last one wins, as when the module parses its options.
    pub fn modprobe_ttm_limit(conf: &str) -> Option<u64> {
        conf.lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                (words.next() == Some("options") && words.next() == Some("ttm")).then_some(words)
            })
            .flatten()
            .filter_map(|word| word.strip_prefix("pages_limit="))
            .next_back()
            .and_then(|v| v.trim_matches('"').parse().ok())
    }

    /// `active`: /sys/module/ttm/parameters/pages_limit. `next_boot`: the value
    /// configured for the next boot, if any. A limit within TTM_MARGIN_PAGES
    /// of the target counts as reaching it.
    pub fn ttm_verdict(
        active: Option<u64>,
        mem_total_kib: u64,
        next_boot: Option<u64>,
    ) -> TtmVerdict {
        let Some(active) = active else {
            return TtmVerdict::NotLoaded;
        };
        let Some(target) = ttm_target_pages(mem_total_kib) else {
            return TtmVerdict::TooLittleRam;
        };
        let covers = |pages: u64| pages >= target.saturating_sub(TTM_MARGIN_PAGES);
        if covers(active) {
            return TtmVerdict::Raised { pages: active };
        }
        match next_boot {
            Some(configured) if covers(configured) => {
                TtmVerdict::RebootPending { configured, active }
            }
            _ => TtmVerdict::Low { active, target },
        }
    }

    pub fn ttm_check(verdict: TtmVerdict) -> CheckResult {
        let gb = |pages: u64| pages / PAGES_PER_GIB;
        let (status, detail, hint) = match verdict {
            TtmVerdict::Raised { pages } => (
                CheckStatus::Pass,
                format!("TTM limit {} GB ({pages} pages)", gb(pages)),
                None,
            ),
            TtmVerdict::TooLittleRam => (
                CheckStatus::Pass,
                "Default TTM limit: RAM is not above the 8 GB OS reserve".into(),
                None,
            ),
            TtmVerdict::RebootPending { configured, active } => (
                CheckStatus::Warn,
                format!(
                    "ttm.pages_limit={configured} ({} GB) is set for the next boot; {} GB in effect",
                    gb(configured),
                    gb(active)
                ),
                Some("Reboot to apply it.".to_string()),
            ),
            TtmVerdict::Low { active, target } => (
                CheckStatus::Warn,
                format!(
                    "TTM limit {} GB, below the {} GB setup sets (RAM minus 8 GB), so GPU \
                     memory stays capped",
                    gb(active),
                    gb(target)
                ),
                Some(format!(
                    "Raise it, then reboot: sudo grubby --update-kernel=ALL \
                     --args=\"ttm.pages_limit={target}\""
                )),
            ),
            TtmVerdict::NotLoaded => (
                CheckStatus::Warn,
                "The ttm module is not loaded, so the GPU memory limit is unknown".into(),
                Some("The amdgpu driver loads ttm; see the GPU check above.".to_string()),
            ),
        };
        CheckResult {
            id: "kernel_params".into(),
            label: "Kernel GPU memory limit".into(),
            status,
            detail,
            hint,
        }
    }

    // --------------------------------------------------------------------
    // Vulkan
    // --------------------------------------------------------------------

    /// What `llama-server --list-devices` printed.
    #[derive(Debug, PartialEq, Eq)]
    pub enum ServerDevices {
        /// llama-server did not resolve.
        NotRun,
        /// It could not run, failed or timed out, and why.
        Failed(String),
        /// Its device lines, e.g. "Vulkan0: AMD Radeon 8060S Graphics (RADV
        /// GFX1151) (98304 MiB, 97000 MiB free)".
        Listed(Vec<String>),
    }

    /// The indented lines after "Available devices:" (llama.cpp
    /// common_print_available_devices); "(none)" means no lines. None when
    /// the output has no such list.
    pub fn parse_list_devices(output: &str) -> Option<Vec<String>> {
        let mut lines = output
            .lines()
            .skip_while(|l| l.trim() != "Available devices:");
        lines.next()?;
        Some(
            lines
                .take_while(|l| l.starts_with([' ', '\t']))
                .map(str::trim)
                .filter(|l| !l.is_empty() && *l != "(none)")
                .map(String::from)
                .collect(),
        )
    }

    /// A ggml Vulkan device line: "Vulkan<n>: …".
    pub fn is_vulkan_device(line: &str) -> bool {
        line.strip_prefix("Vulkan")
            .and_then(|rest| rest.split_once(':'))
            .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    }

    fn vulkan_result(status: CheckStatus, detail: String, hint: Option<String>) -> CheckResult {
        CheckResult {
            id: "vulkan".into(),
            label: "Vulkan device".into(),
            status,
            detail,
            hint,
        }
    }

    /// llama-server's own device list decides when it ran; vulkaninfo
    /// otherwise, and a missing vulkaninfo only means nothing could be checked.
    pub fn vulkan_check(probe: &VulkanProbe, server: &ServerDevices) -> CheckResult {
        let gpu = match probe {
            VulkanProbe::Devices(devices) => devices.iter().find(|d| !d.is_software()),
            _ => None,
        };
        if let ServerDevices::Listed(lines) = server {
            if let Some(device) = lines.iter().find(|l| is_vulkan_device(l)) {
                return vulkan_result(CheckStatus::Pass, device.clone(), None);
            }
            let (detail, hint) = match gpu {
                Some(d) => (
                    format!("llama-server lists no Vulkan device, though vulkaninfo sees {}", d.name),
                    "This llama-server was built without Vulkan. Build llama.cpp via \
                     Linux-AMD/llama-manager.sh → setup, or set a Vulkan build's path in Settings.",
                ),
                None => (
                    "llama-server lists no Vulkan device".to_string(),
                    "sudo dnf install mesa-vulkan-drivers, and check that the amdgpu driver is loaded.",
                ),
            };
            return vulkan_result(CheckStatus::Fail, detail, Some(hint.into()));
        }
        let server_note = match server {
            ServerDevices::Failed(why) => {
                Some(format!("llama-server --list-devices failed: {why}"))
            }
            _ => None,
        };
        match probe {
            VulkanProbe::Missing => vulkan_result(
                CheckStatus::Warn,
                "vulkaninfo not found".into(),
                Some(join_hint(
                    "Install vulkan-tools to verify: sudo dnf install vulkan-tools",
                    server_note,
                )),
            ),
            VulkanProbe::Failed(why) => vulkan_result(
                CheckStatus::Warn,
                format!("vulkaninfo failed: {why}"),
                Some(join_hint(
                    "sudo dnf install vulkan-tools mesa-vulkan-drivers",
                    server_note,
                )),
            ),
            VulkanProbe::Devices(_) => match gpu {
                Some(d) => vulkan_result(CheckStatus::Pass, d.name.clone(), server_note),
                None => vulkan_result(
                    CheckStatus::Fail,
                    "Only software (llvmpipe) device found".into(),
                    Some(join_hint(
                        "sudo dnf install mesa-vulkan-drivers",
                        server_note,
                    )),
                ),
            },
        }
    }

    fn join_hint(hint: &str, note: Option<String>) -> String {
        match note {
            Some(note) => format!("{hint}. {note}."),
            None => hint.to_string(),
        }
    }

    pub fn radv_check(probe: &VulkanProbe, server: &ServerDevices) -> CheckResult {
        let by_vulkaninfo = matches!(probe, VulkanProbe::Devices(devices)
            if devices.iter().any(|d| d.driver_name.to_ascii_lowercase().contains("radv")));
        // RADV names its devices "… (RADV <chip>)", and llama-server lists those names.
        let by_server = matches!(server, ServerDevices::Listed(lines)
            if lines.iter().any(|l| is_vulkan_device(l) && l.contains("(RADV ")));
        let (status, detail, hint) = if by_vulkaninfo || by_server {
            (CheckStatus::Pass, "radv".to_string(), None)
        } else if *probe == VulkanProbe::Missing {
            (
                CheckStatus::Warn,
                "vulkaninfo not found".to_string(),
                Some("Install vulkan-tools to verify: sudo dnf install vulkan-tools"),
            )
        } else {
            (
                CheckStatus::Warn,
                "RADV driver not reported by vulkaninfo".to_string(),
                Some("sudo dnf install mesa-vulkan-drivers (Herd sets AMD_VULKAN_ICD=RADV for the server)."),
            )
        };
        CheckResult {
            id: "radv".into(),
            label: "RADV Vulkan driver".into(),
            status,
            detail,
            hint: hint.map(String::from),
        }
    }

    // --------------------------------------------------------------------
    // Auto-start (systemd user unit)
    // --------------------------------------------------------------------

    /// From the unit's real state (`systemctl --user show`), not just its file.
    pub fn systemd_autostart_check(status: &AutostartStatus) -> CheckResult {
        let logs = "See journalctl --user -u herd-server.service, then re-install it from \
                    Settings → Auto-start on login.";
        let wait_min = crate::commands::settings::unit::FILE_WAIT_SECS / 60;
        let (mut level, detail, mut hint) = match (&status.unit, status.installed) {
            (_, false) => (
                CheckStatus::Warn,
                "Not installed — server won't auto-start at login".to_string(),
                Some("Install from Settings → Auto-start on login.".to_string()),
            ),
            (None, true) => (
                CheckStatus::Warn,
                "Installed, but systemctl --user cannot report its state".to_string(),
                Some("Is a systemd user session running? Check: systemctl --user status herd-server.service".into()),
            ),
            (Some(u), true) if u.load_state != "loaded" => (
                CheckStatus::Warn,
                format!("Installed but not loaded ({})", u.load_state),
                Some("Run systemctl --user daemon-reload, or re-install from Settings.".into()),
            ),
            (Some(u), true) if u.gave_up_on_files() => (
                CheckStatus::Warn,
                format!(
                    "Failed ({}): llama-server or the model did not appear within {wait_min} \
                     min of its starts",
                    u.result
                ),
                Some(
                    "Mount their drive, or point the default preset at a model that exists, \
                     then re-install it from Settings → Auto-start on login. journalctl --user \
                     -u herd-server.service names the missing file."
                        .into(),
                ),
            ),
            (Some(u), true) if u.active_state == "failed" => {
                (CheckStatus::Warn, format!("Failed ({})", u.result), Some(logs.into()))
            }
            // ExecStartPre waits until llama-server and the model exist, or a
            // start that ended before llama-server ran (e.g. one that gave up
            // on them) is about to be retried.
            (Some(u), true) if u.waits_for_files() => (
                CheckStatus::Warn,
                "Waiting for llama-server and the model to appear".to_string(),
                Some(format!(
                    "Their drive may not be mounted yet; the server starts once it is. Each \
                     start waits up to {wait_min} min, and systemd tries a few starts before it \
                     gives up. journalctl --user -u herd-server.service says what it waits for."
                )),
            ),
            (Some(u), true) if u.sub_state == "auto-restart" => (
                CheckStatus::Warn,
                format!("Restarting after a failure ({})", u.result),
                Some(logs.into()),
            ),
            (Some(u), true) if u.active_state == "active" => {
                (CheckStatus::Pass, "Running".to_string(), None)
            }
            (Some(u), true) if u.active_state == "activating" => {
                (CheckStatus::Pass, "Starting".to_string(), None)
            }
            (Some(u), true) if u.enabled() => (
                CheckStatus::Pass,
                "Enabled; starts at the next login".to_string(),
                None,
            ),
            (Some(u), true) => (
                CheckStatus::Warn,
                format!("Installed but {} and not enabled", u.active_state),
                Some("Re-install from Settings → Auto-start on login.".into()),
            ),
        };
        if let (Some(conflict), true) = (&status.conflict, status.installed) {
            level = CheckStatus::Warn;
            hint = Some(match hint {
                Some(h) => format!("{h} {conflict}"),
                None => conflict.clone(),
            });
        }
        if hint.is_none() {
            hint = Some("Service-manager state does not prove endpoint ownership or model readiness. Check the launcher log and serving status separately.".into());
        }
        CheckResult {
            id: "autostart".into(),
            label: "systemd user unit (auto-start)".into(),
            status: level,
            detail,
            hint,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::linux::*;
    use super::*;
    use crate::commands::settings::{unit::UnitState, AutostartStatus};
    use crate::commands::system::vulkan::{VulkanDevice, VulkanProbe};

    const GIB_KIB: u64 = 1024 * 1024;

    #[test]
    fn launchagent_state_does_not_claim_model_readiness() {
        let mut status = systemd_status(None, None);
        status.kind = "launchagent".into();
        status.task_running = Some(true);
        let check = launchagent_check(&status);
        assert_eq!(check.status, CheckStatus::Pass);
        assert!(check.detail.contains("readiness unverified"));
        status.task_running = None;
        assert_eq!(launchagent_check(&status).status, CheckStatus::Warn);
        status.task_running = Some(false);
        status.conflict = Some("The installed definition has changed.".into());
        assert_eq!(launchagent_check(&status).status, CheckStatus::Warn);
    }

    #[test]
    fn meminfo_fields_are_read_in_kib() {
        let meminfo =
            "MemTotal:       131072000 kB\nMemFree:        1000 kB\nMemAvailable:   2000 kB\n";
        assert_eq!(meminfo_kib(meminfo, "MemTotal"), Some(131_072_000));
        assert_eq!(meminfo_kib(meminfo, "MemAvailable"), Some(2000));
        assert_eq!(meminfo_kib(meminfo, "Mem"), None);
        assert_eq!(meminfo_kib("", "MemTotal"), None);
    }

    #[test]
    fn ttm_target_follows_setup_kernel_params() {
        // (MemTotal_KiB - 8 GiB) / 4 KiB: 120 GiB of pages for exactly 128 GiB.
        assert_eq!(ttm_target_pages(128 * GIB_KIB), Some(120 * 262_144));
        // Strix Halo with a 96 GB carve-out: Linux sees about 31.6 GB.
        assert_eq!(
            ttm_target_pages(33_100_000),
            Some((33_100_000 - 8 * GIB_KIB) / 4)
        );
        assert_eq!(ttm_target_pages(8 * GIB_KIB), None);
        assert_eq!(ttm_target_pages(4 * GIB_KIB), None);
        assert_eq!(ttm_target_pages(0), None);
    }

    #[test]
    fn cmdline_values_are_whole_words_and_the_last_wins() {
        let cmdline =
            "BOOT_IMAGE=(hd0,gpt2)/vmlinuz root=UUID=x ro rhgb quiet ttm.pages_limit=31457280";
        assert_eq!(cmdline_ttm_limit(cmdline), Some(31_457_280));
        assert_eq!(
            cmdline_ttm_limit("ttm.pages_limit=1 ttm.pages_limit=2\n"),
            Some(2)
        );
        assert_eq!(
            cmdline_ttm_limit("xttm.pages_limit=5 ttm.pages_limit_x=6"),
            None
        );
        assert_eq!(
            cmdline_ttm_limit("amdgpu.gttsize=1 ttm.page_pool_size=9"),
            None
        );
        assert_eq!(cmdline_ttm_limit("ttm.pages_limit=lots"), None);
        assert_eq!(cmdline_ttm_limit(""), None);
    }

    #[test]
    fn modprobe_options_lines_are_read() {
        // What amd-ttm writes to /etc/modprobe.d/ttm.conf.
        assert_eq!(
            modprobe_ttm_limit("options ttm pages_limit=26214400\n"),
            Some(26_214_400)
        );
        let conf = "# raise GTT\n  options   ttm  page_pool_size=1 pages_limit=\"7\"\noptions ttm pages_limit=9\n";
        assert_eq!(modprobe_ttm_limit(conf), Some(9));
        assert_eq!(modprobe_ttm_limit("#options ttm pages_limit=1\n"), None);
        assert_eq!(modprobe_ttm_limit("options amdgpu pages_limit=1\n"), None);
        assert_eq!(modprobe_ttm_limit("options ttm page_pool_size=1\n"), None);
        assert_eq!(modprobe_ttm_limit("blacklist ttm\n"), None);
    }

    #[test]
    fn ttm_verdicts() {
        let mem = 128 * GIB_KIB;
        let target = 120 * 262_144;
        assert_eq!(ttm_verdict(None, mem, Some(target)), TtmVerdict::NotLoaded);
        assert_eq!(
            ttm_verdict(Some(1), 6 * GIB_KIB, None),
            TtmVerdict::TooLittleRam
        );
        assert_eq!(
            ttm_verdict(Some(target), mem, None),
            TtmVerdict::Raised { pages: target }
        );
        // The kernel default is half of RAM.
        let default = 64 * 262_144;
        assert_eq!(
            ttm_verdict(Some(default), mem, None),
            TtmVerdict::Low {
                active: default,
                target
            }
        );
        assert_eq!(
            ttm_verdict(Some(default), mem, Some(target)),
            TtmVerdict::RebootPending {
                configured: target,
                active: default
            }
        );
        // A next-boot value that still falls short is not a fix ...
        let short = target - TTM_MARGIN_PAGES - 1;
        assert_eq!(
            ttm_verdict(Some(default), mem, Some(short)),
            TtmVerdict::Low {
                active: default,
                target
            }
        );
        assert_eq!(
            ttm_verdict(Some(short), mem, None),
            TtmVerdict::Low {
                active: short,
                target
            }
        );
        // ... but one within the margin is.
        assert_eq!(
            ttm_verdict(Some(default), mem, Some(target - 1)),
            TtmVerdict::RebootPending {
                configured: target - 1,
                active: default
            }
        );
    }

    #[test]
    fn a_limit_setup_applied_survives_memtotal_drift() {
        // setup_kernel_params ran when MemTotal was 131072000 kB ...
        let applied = ttm_target_pages(131_072_000).unwrap();
        assert_eq!(applied, 30_670_848);
        // ... and a later kernel image is smaller, so MemTotal grew by 512 kB.
        assert_eq!(ttm_target_pages(131_072_512), Some(30_670_976));
        assert_eq!(
            ttm_verdict(Some(applied), 131_072_512, None),
            TtmVerdict::Raised { pages: applied }
        );
        assert_eq!(
            ttm_verdict(Some(1), 131_072_512, Some(applied)),
            TtmVerdict::RebootPending {
                configured: applied,
                active: 1
            }
        );
        // A bigger kernel shrinks MemTotal: the old limit is above the target.
        assert_eq!(
            ttm_verdict(Some(applied), 131_071_000, None),
            TtmVerdict::Raised { pages: applied }
        );
    }

    #[test]
    fn ttm_check_gives_the_grubby_command() {
        let target = 120 * 262_144;
        let low = ttm_check(TtmVerdict::Low {
            active: 64 * 262_144,
            target,
        });
        assert_eq!(low.status, CheckStatus::Warn);
        assert!(
            low.detail.contains("64 GB, below the 120 GB"),
            "{}",
            low.detail
        );
        assert_eq!(
            low.hint.as_deref(),
            Some("Raise it, then reboot: sudo grubby --update-kernel=ALL --args=\"ttm.pages_limit=31457280\"")
        );
        let raised = ttm_check(TtmVerdict::Raised { pages: target });
        assert_eq!((raised.status, raised.hint), (CheckStatus::Pass, None));
        assert_eq!(raised.detail, "TTM limit 120 GB (31457280 pages)");
        for verdict in [
            TtmVerdict::Low { active: 1, target },
            TtmVerdict::Raised { pages: target },
            TtmVerdict::RebootPending {
                configured: target,
                active: 1,
            },
            TtmVerdict::NotLoaded,
            TtmVerdict::TooLittleRam,
        ] {
            let c = ttm_check(verdict);
            assert!(!c.detail.contains("page_pool_size"));
            assert!(!c.hint.unwrap_or_default().contains("page_pool_size"));
        }
    }

    fn radv_gpu() -> VulkanDevice {
        VulkanDevice {
            vendor_id: Some(0x1002),
            device_id: Some(0x1586),
            device_type: "PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU".into(),
            name: "AMD Radeon 8060S Graphics (RADV GFX1151)".into(),
            driver_name: "radv".into(),
        }
    }

    fn llvmpipe() -> VulkanDevice {
        VulkanDevice {
            device_type: "PHYSICAL_DEVICE_TYPE_CPU".into(),
            name: "llvmpipe (LLVM 20.1.8, 256 bits)".into(),
            driver_name: "llvmpipe".into(),
            ..VulkanDevice::default()
        }
    }

    const LIST_DEVICES: &str = "Available devices:\n  Vulkan0: AMD Radeon 8060S Graphics (RADV GFX1151) (98304 MiB, 97000 MiB free)\n";

    #[test]
    fn list_devices_output_is_parsed() {
        assert_eq!(
            parse_list_devices(LIST_DEVICES),
            Some(vec![
                "Vulkan0: AMD Radeon 8060S Graphics (RADV GFX1151) (98304 MiB, 97000 MiB free)"
                    .to_string()
            ])
        );
        assert_eq!(
            parse_list_devices("Available devices:\n  (none)\n"),
            Some(vec![])
        );
        assert_eq!(parse_list_devices("Available devices:\n"), Some(vec![]));
        // Lines after the indented list are not devices.
        assert_eq!(
            parse_list_devices("ggml_vulkan: Found 1 Vulkan devices:\nAvailable devices:\n  Vulkan0: GPU (1 MiB, 1 MiB free)\nmain: exiting\n")
                .map(|d| d.len()),
            Some(1)
        );
        assert_eq!(
            parse_list_devices("error: invalid argument: --list-devices"),
            None
        );
        assert!(is_vulkan_device("Vulkan0: x"));
        assert!(is_vulkan_device("Vulkan12: x"));
        assert!(!is_vulkan_device("CUDA0: x"));
        assert!(!is_vulkan_device("Vulkan_Host: x"));
        assert!(!is_vulkan_device("ggml_vulkan: 0 = x"));
    }

    #[test]
    fn llama_servers_device_list_decides_the_vulkan_check() {
        let listed = ServerDevices::Listed(parse_list_devices(LIST_DEVICES).unwrap());
        // Passes on llama-server's list even without vulkaninfo.
        let c = vulkan_check(&VulkanProbe::Missing, &listed);
        assert_eq!(c.status, CheckStatus::Pass);
        assert!(
            c.detail.starts_with("Vulkan0: AMD Radeon 8060S"),
            "{}",
            c.detail
        );
        // A CPU-only build fails even when vulkaninfo sees the GPU.
        let cpu_only = ServerDevices::Listed(vec![]);
        let c = vulkan_check(&VulkanProbe::Devices(vec![radv_gpu()]), &cpu_only);
        assert_eq!(c.status, CheckStatus::Fail);
        assert!(c.hint.unwrap().contains("built without Vulkan"));
        let c = vulkan_check(&VulkanProbe::Missing, &cpu_only);
        assert_eq!(c.status, CheckStatus::Fail);
    }

    #[test]
    fn without_llama_server_vulkaninfo_decides_and_its_absence_only_warns() {
        let c = vulkan_check(&VulkanProbe::Missing, &ServerDevices::NotRun);
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.hint.unwrap().contains("Install vulkan-tools to verify"));
        let c = vulkan_check(
            &VulkanProbe::Devices(vec![radv_gpu(), llvmpipe()]),
            &ServerDevices::NotRun,
        );
        assert_eq!(
            (c.status, c.detail.as_str()),
            (
                CheckStatus::Pass,
                "AMD Radeon 8060S Graphics (RADV GFX1151)"
            )
        );
        let c = vulkan_check(
            &VulkanProbe::Devices(vec![llvmpipe()]),
            &ServerDevices::NotRun,
        );
        assert_eq!(c.status, CheckStatus::Fail);
        let c = vulkan_check(
            &VulkanProbe::Failed("it did not finish within 5 s".into()),
            &ServerDevices::Failed("cannot run it: Permission denied".into()),
        );
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c
            .hint
            .unwrap()
            .contains("--list-devices failed: cannot run it"));
    }

    #[test]
    fn radv_is_seen_by_vulkaninfo_or_in_llama_servers_list() {
        let listed = ServerDevices::Listed(parse_list_devices(LIST_DEVICES).unwrap());
        assert_eq!(
            radv_check(&VulkanProbe::Missing, &listed).status,
            CheckStatus::Pass
        );
        let c = radv_check(
            &VulkanProbe::Devices(vec![radv_gpu()]),
            &ServerDevices::NotRun,
        );
        assert_eq!((c.status, c.detail.as_str()), (CheckStatus::Pass, "radv"));
        let c = radv_check(&VulkanProbe::Missing, &ServerDevices::NotRun);
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.hint.unwrap().contains("Install vulkan-tools to verify"));
        let amdvlk = ServerDevices::Listed(vec![
            "Vulkan0: AMD Radeon 8060S Graphics (1 MiB, 1 MiB free)".into(),
        ]);
        let c = radv_check(&VulkanProbe::Devices(vec![llvmpipe()]), &amdvlk);
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.hint.unwrap().contains("mesa-vulkan-drivers"));
    }

    fn systemd_status(unit: Option<UnitState>, conflict: Option<&str>) -> AutostartStatus {
        AutostartStatus {
            kind: "systemd".into(),
            installed: true,
            path: "/home/u/.config/systemd/user/herd-server.service".into(),
            label: "herd-server.service".into(),
            loaded: unit.as_ref().is_some_and(|u| u.active_state == "active"),
            task_running: None,
            bound_preset_name: Some("Big".into()),
            unit,
            conflict: conflict.map(String::from),
            file_wait_secs: Some(300),
        }
    }

    #[test]
    fn scheduled_task_check_distinguishes_installation_from_running() {
        let mut status = systemd_status(None, None);
        status.kind = "scheduledtask".into();
        let installed = scheduled_task_check(&status);
        assert_eq!(installed.status, CheckStatus::Pass);
        assert_eq!(
            installed.detail,
            "Installed, task not running · preset: Big"
        );
        assert!(installed.hint.unwrap().contains("does not prove"));

        status.task_running = Some(true);
        assert_eq!(
            scheduled_task_check(&status).detail,
            "Task running · preset: Big"
        );
        status.installed = false;
        status.task_running = Some(false);
        assert_eq!(scheduled_task_check(&status).status, CheckStatus::Warn);
        assert!(scheduled_task_check(&status)
            .detail
            .starts_with("Not installed"));
    }

    /// A unit whose server ran in its latest start.
    fn unit(active: &str, sub: &str, result: &str, file: &str) -> Option<UnitState> {
        Some(UnitState {
            load_state: "loaded".into(),
            active_state: active.into(),
            sub_state: sub.into(),
            result: result.into(),
            unit_file_state: file.into(),
            main_started: true,
        })
    }

    /// An enabled unit whose latest start has not run llama-server (yet).
    fn waiting(active: &str, sub: &str, result: &str) -> Option<UnitState> {
        unit(active, sub, result, "enabled").map(|u| UnitState {
            main_started: false,
            ..u
        })
    }

    #[test]
    fn autostart_check_reports_the_units_real_state() {
        let state = |u: Option<UnitState>| {
            let c = systemd_autostart_check(&systemd_status(u, None));
            (c.status, c.detail)
        };
        assert_eq!(
            state(unit("active", "running", "success", "enabled")),
            (CheckStatus::Pass, "Running".into())
        );
        assert_eq!(
            state(unit("inactive", "dead", "success", "enabled")),
            (
                CheckStatus::Pass,
                "Enabled; starts at the next login".into()
            )
        );
        assert_eq!(
            state(unit("failed", "failed", "start-limit-hit", "enabled")),
            (CheckStatus::Warn, "Failed (start-limit-hit)".into())
        );
        assert_eq!(
            state(unit("activating", "auto-restart", "exit-code", "enabled")),
            (
                CheckStatus::Warn,
                "Restarting after a failure (exit-code)".into()
            )
        );
        // ExecStartPre waits; a start that gave up on the files is retried,
        // and once the start limit stops that, the unit failed before
        // llama-server ever ran.
        let waits = (
            CheckStatus::Warn,
            "Waiting for llama-server and the model to appear".to_string(),
        );
        assert_eq!(state(waiting("activating", "start-pre", "success")), waits);
        assert_eq!(
            state(waiting("activating", "auto-restart", "exit-code")),
            waits
        );
        assert_eq!(
            state(waiting("failed", "failed", "exit-code")),
            (
                CheckStatus::Warn,
                "Failed (exit-code): llama-server or the model did not appear within 5 min of \
                 its starts"
                    .into()
            )
        );
        // So did a start whose wait systemd's start timeout cut short. A
        // stop during the wait (systemctl --user stop) also fails the unit
        // before llama-server ran, but with Result=signal: no give-up.
        assert!(state(waiting("failed", "failed", "timeout"))
            .1
            .starts_with("Failed (timeout): llama-server or the model did not appear"));
        let stopped =
            systemd_autostart_check(&systemd_status(waiting("failed", "failed", "signal"), None));
        assert_eq!(
            (stopped.status, stopped.detail.as_str()),
            (CheckStatus::Warn, "Failed (signal)")
        );
        assert!(stopped
            .hint
            .unwrap()
            .starts_with("See journalctl --user -u herd-server.service"));
        let hint = systemd_autostart_check(&systemd_status(
            waiting("activating", "start-pre", "success"),
            None,
        ))
        .hint
        .unwrap();
        assert!(hint.contains("Each start waits up to 5 min"), "{hint}");
        assert_eq!(
            state(waiting("activating", "start", "success")),
            (CheckStatus::Pass, "Starting".into())
        );
        assert_eq!(
            state(unit("inactive", "dead", "success", "disabled")).0,
            CheckStatus::Warn
        );
        let mut not_loaded = unit("inactive", "dead", "success", "").unwrap();
        not_loaded.load_state = "not-found".into();
        assert_eq!(state(Some(not_loaded)).0, CheckStatus::Warn);
        assert_eq!(state(None).0, CheckStatus::Warn);

        let mut absent = systemd_status(None, Some("TUI unit"));
        absent.installed = false;
        let c = systemd_autostart_check(&absent);
        assert_eq!(c.status, CheckStatus::Warn);
        assert!(c.detail.starts_with("Not installed"));
    }

    #[test]
    fn autostart_check_warns_about_the_tui_unit() {
        let c = systemd_autostart_check(&systemd_status(
            unit("active", "running", "success", "enabled"),
            Some("The Linux-AMD TUI's llama-server.service is enabled."),
        ));
        assert_eq!(c.status, CheckStatus::Warn);
        assert_eq!(
            c.hint.as_deref(),
            Some("The Linux-AMD TUI's llama-server.service is enabled.")
        );
    }

    #[test]
    fn memory_detail_names_the_carveout() {
        let mut info = system::HardwareInfo {
            gpus: Vec::new(),
            cpu_name: "AMD RYZEN AI MAX+ 395".into(),
            platform_family: "AMD RYZEN AI MAX+ 395".into(),
            os_name: "Fedora Linux".into(),
            os_version: "44".into(),
            memory_bandwidth: None,
            gpu_name: Some("AMD Radeon 8060S Graphics (RADV GFX1151)".into()),
            gpu_memory_bytes: Some(96u64 << 30),
            gpu_gtt_bytes: Some(15u64 << 30),
            gpu_integrated: Some(true),
            total_memory_gb: 127,
            used_memory_gb: 10,
            free_memory_gb: 117,
            system_memory_gb: 31,
            gpu_carveout_gb: Some(96),
            memory_pressure: system::MemoryPressure::Normal,
        };
        assert_eq!(
            memory_label_and_detail(&info),
            (
                "Memory (system RAM + GPU carve-out)".to_string(),
                "127 GB: 31 GB system RAM + 96 GB GPU carve-out".to_string()
            )
        );
        info.gpu_carveout_gb = None;
        info.total_memory_gb = 31;
        let (label, detail) = memory_label_and_detail(&info);
        assert_eq!(detail, "31 GB");
        if !cfg!(target_os = "macos") {
            assert_eq!(label, "System memory");
        }
    }

    #[cfg(not(target_os = "macos"))]
    mod binary {
        use super::*;
        use crate::engine::llamacpp::ServerSource;

        fn found(skipped: Vec<String>) -> HerdResult<ServerBinary> {
            Ok(ServerBinary {
                path: std::path::PathBuf::from(
                    "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server",
                ),
                source: ServerSource::LlamaManager,
                skipped,
            })
        }

        #[test]
        fn a_settings_path_start_refuses_fails() {
            let err = Err(HerdError::Server(
                "llama-server not found at /opt/x (set in Settings).".into(),
            ));
            let c = server_binary_check(true, &err, None);
            assert_eq!(c.status, CheckStatus::Fail);
            assert_eq!(
                c.detail,
                "llama-server not found at /opt/x (set in Settings)."
            );
            assert!(c.hint.unwrap().contains("Start refuses this path too"));
        }

        #[test]
        fn a_missing_binary_hints_at_the_build_packages() {
            let err = Err(HerdError::Server(
                "llama-server not found. Build it via setup.".into(),
            ));
            let c = server_binary_check(false, &err, None);
            assert_eq!(
                (c.status, c.detail.as_str()),
                (CheckStatus::Fail, "Not found")
            );
            let hint = c.hint.unwrap();
            assert!(
                hint.starts_with("llama-server not found. Build it via setup."),
                "{hint}"
            );
            if cfg!(target_os = "linux") {
                assert!(hint.contains("spirv-headers-devel"), "{hint}");
                assert!(hint.contains("vulkan-tools"), "{hint}");
            }
        }

        #[test]
        fn the_resolved_binary_shows_its_source_and_version() {
            let v = VersionProbe::Version("version: 8702 (c5ce4bc22)".into());
            let c = server_binary_check(false, &found(vec![]), Some(v));
            assert_eq!(c.status, CheckStatus::Pass);
            assert_eq!(
                c.detail,
                "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server (Llama-Manager build) · \
                 version: 8702 (c5ce4bc22)"
            );
            assert_eq!(c.hint, None);

            let skipped =
                vec!["/tmp/Linux-AMD/build/bin/llama-server: /tmp is world-writable".to_string()];
            let v = VersionProbe::Version("version: 1".into());
            let c = server_binary_check(false, &found(skipped), Some(v));
            assert_eq!(c.status, CheckStatus::Pass);
            assert!(c.hint.unwrap().starts_with("Passed over: /tmp/"));

            let v =
                VersionProbe::Failed("--version failed (exit status: 127): libvulkan.so.1".into());
            let c = server_binary_check(false, &found(vec![]), Some(v));
            assert_eq!(c.status, CheckStatus::Fail);
            assert!(c.detail.ends_with("libvulkan.so.1"), "{}", c.detail);
            let c = server_binary_check(false, &found(vec![]), Some(VersionProbe::TimedOut));
            assert_eq!(c.status, CheckStatus::Warn);
        }

        #[test]
        fn version_lines_old_and_new() {
            // b8702 and earlier.
            assert_eq!(
                version_line("version: 8702 (c5ce4bc22)\nbuilt with cc (GCC) 15.2.1 for x86_64-redhat-linux\n").as_deref(),
                Some("version: 8702 (c5ce4bc22)")
            );
            // Master prints the version string with the build number and commit.
            assert_eq!(
                version_line("ggml_vulkan: Found 1 Vulkan devices:\nversion: b11869 (build 11869, commit d327bf1f)\n").as_deref(),
                Some("version: b11869 (build 11869, commit d327bf1f)")
            );
            assert_eq!(
                version_line("\nllama-server: error while loading shared libraries\n").as_deref(),
                Some("llama-server: error while loading shared libraries")
            );
            assert_eq!(version_line(" \n"), None);
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn an_engine_path_the_paths_file_overrides_warns_and_names_use_and_forget() {
        let stored = r"D:\e\llama-server.exe";
        let in_effect = r"D:\f\llama-server.exe";
        let other = unused_engine_path_check(stored, Some(in_effect));
        assert_eq!((other.id.as_str(), other.status), ("engine_path_unused", CheckStatus::Warn));
        assert!(other.detail.contains(stored));
        let hint = other.hint.unwrap();
        assert!(hint.contains(in_effect) && hint.contains("Use this path"), "{hint}");
        assert!(hint.contains("Forget stored path") && hint.contains("Settings → Paths"), "{hint}");
        let none = unused_engine_path_check(stored, None);
        assert_eq!(none.status, CheckStatus::Warn);
        assert!(none.hint.unwrap().contains("no engine path"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn doctor_adds_the_stored_engine_path_line_only_when_one_is_unused() {
        let existing = || vec![CheckResult {
            id: "llama_server".into(),
            label: "llama-server".into(),
            status: CheckStatus::Pass,
            detail: String::new(),
            hint: None,
        }];
        let stored = r"D:\e\llama-server.exe";
        let in_effect = r"D:\f\llama-server.exe";
        let with = with_unused_engine_path(existing(), Some(stored), Some(in_effect));
        let ids: Vec<&str> = with.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["llama_server", "engine_path_unused"]);
        assert!(with[1].detail.contains(stored) && with[1].hint.as_deref().unwrap().contains(in_effect));
        let without = with_unused_engine_path(existing(), None, Some(in_effect));
        let ids: Vec<&str> = without.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["llama_server"]);
    }
}
