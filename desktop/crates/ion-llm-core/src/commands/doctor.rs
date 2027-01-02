use serde::Serialize;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "macos"))]
use std::time::Duration;

use crate::commands::{models, presets, server, settings, system};
#[cfg(not(target_os = "macos"))]
use crate::engine::llamacpp::ServerBinary;
use crate::paths::DataRoot;
use crate::{paths, IonError, IonResult};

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

pub async fn run_doctor_checks(state: crate::AppState) -> IonResult<DoctorReport> {
    // Store reads, vulkaninfo, llama-server probes and model scans can block.
    let root = state.data_root.clone();
    let (app_settings, storage, hardware, dependencies, models) =
        tokio::task::spawn_blocking(move || {
            let (app_settings, storage) = inspect_storage(&root);
            // One fresh vulkaninfo run feeds both the hardware and the Vulkan checks.
            #[cfg(target_os = "linux")]
            system::refresh_vulkan_probe();
            #[cfg(any(windows, target_os = "linux"))]
            system::nvidia::cached(true);
            let dependencies = check_dependencies(&root, app_settings.as_ref());
            #[cfg(not(target_os = "macos"))]
            let dependencies = match &app_settings {
                Some(settings) => with_unused_engine_path(
                    dependencies,
                    settings::unused_engine_path_sync(&root)
                        .ok()
                        .flatten()
                        .as_deref(),
                    settings.llama_server_path.as_deref(),
                ),
                None => dependencies,
            };
            let models = check_models(&root, app_settings.as_ref());
            (
                app_settings,
                storage,
                check_hardware(),
                dependencies,
                models,
            )
        })
        .await
        .map_err(|e| {
            IonError::internal(format!(
                "Doctor checks stopped: {e}. Run Doctor again or restart ion."
            ))
        })?;

    let server = check_server(
        &state.data_root,
        app_settings.as_ref(),
        state.server.clone(),
    )
    .await;
    Ok(doctor_report(
        storage,
        hardware,
        dependencies,
        models,
        server,
    ))
}

fn doctor_report(
    storage: Vec<CheckResult>,
    hardware: Vec<CheckResult>,
    dependencies: Vec<CheckResult>,
    models: Vec<CheckResult>,
    server: Vec<CheckResult>,
) -> DoctorReport {
    let mut sections = vec![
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
            checks: server,
        },
    ];

    if !storage.is_empty() {
        sections.insert(
            0,
            CheckSection {
                title: "Storage".into(),
                checks: storage,
            },
        );
    }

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

    DoctorReport {
        sections,
        pass_count: pass,
        warn_count: warn,
        fail_count: fail,
    }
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

/// The same prefix-free message used by command failures.
#[cfg(not(target_os = "macos"))]
fn error_text(e: &IonError) -> String {
    e.detail()
}

// ========================================================================
// Storage
// ========================================================================

type StoreInspection = (Option<settings::Settings>, Vec<CheckResult>);

fn inspect_storage(root: &DataRoot) -> StoreInspection {
    let inspection = inspect_storage_with(
        paths::storage_mutex(),
        root,
        || paths::configured(root),
        inspect_stores_at,
    );
    match inspection {
        Ok(stores) => stores,
        Err(error) => (None, vec![check(
            "store_paths",
            "Store locations",
            false,
            CheckStatus::Fail,
            error.detail(),
            "Check access to ion's configuration directory. If paths.json is damaged, close ion and restore it from a backup.",
        )]),
    }
}

fn inspect_storage_with(
    storage: &std::sync::Mutex<()>,
    root: &DataRoot,
    resolve: impl FnOnce() -> IonResult<Option<paths::PathSettings>>,
    inspect: impl FnOnce(&Path, &Path, Option<&paths::PathSettings>) -> StoreInspection,
) -> IonResult<StoreInspection> {
    // Keep selection, reads, and scans together across an in-app Paths save.
    // The strict at-path readers do not acquire this mutex or repair files.
    let _storage = storage.lock().map_err(|_| {
        IonError::internal("Store inspection is unavailable. Restart ion and rerun Doctor.".into())
    })?;
    let configured = resolve()?;
    let (settings_path, presets_path) = match &configured {
        Some(paths) => (
            PathBuf::from(&paths.settings_path),
            PathBuf::from(&paths.presets_path),
        ),
        None => {
            let directory = root.config_dir()?;
            (
                directory.join("settings.json"),
                directory.join("presets.json"),
            )
        }
    };
    Ok(inspect(&settings_path, &presets_path, configured.as_ref()))
}

fn inspect_stores_at(
    settings_path: &Path,
    presets_path: &Path,
    configured: Option<&paths::PathSettings>,
) -> StoreInspection {
    let settings = settings::load_settings_at(settings_path, configured);
    let presets = presets::load_store_at(presets_path, configured.is_none());
    let rows = [
        store_issue(
            "settings_store",
            "Settings store",
            "Settings",
            settings_path,
            settings.as_ref().err(),
        ),
        store_issue(
            "presets_store",
            "Presets store",
            "Home",
            presets_path,
            presets.as_ref().err(),
        ),
    ];
    (settings.ok(), rows.into_iter().flatten().collect())
}

fn store_issue(
    id: &str,
    label: &str,
    page: &str,
    path: &Path,
    read_error: Option<&IonError>,
) -> Option<CheckResult> {
    let mut details = Vec::new();
    let mut hints = Vec::new();
    if let Some(error) = read_error {
        details.push(format!(
            "Could not read {}. {}",
            path.display(),
            error.detail()
        ));
        hints.push(format!(
            "Open {page} to recover a readable, corrupt file. If the file is unavailable, reconnect its drive or restore a known-good copy."
        ));
    }
    match paths::recovery::archives_at(path) {
        Ok(archives) if !archives.is_empty() => {
            let names = archives
                .iter()
                .map(|archive| archive.display().to_string())
                .collect::<Vec<_>>();
            details.push(format!("Retained copies found: {}", names.join(", ")));
            hints.push("Keep these copies for review. Close ion before you restore a known-good or repaired file.".into());
        }
        Err(error) => {
            details.push(format!(
                "Could not check for retained copies beside {}. {}",
                path.display(),
                error.detail()
            ));
            hints.push("Check access to the store's directory, then rerun Doctor.".into());
        }
        Ok(_) => {}
    }
    if details.is_empty() {
        return None;
    }
    Some(CheckResult {
        id: id.into(),
        label: label.into(),
        status: CheckStatus::Fail,
        detail: details.join(" "),
        hint: Some(hints.join(" ")),
    })
}

fn unavailable_settings_check(id: &str, label: &str) -> CheckResult {
    check(
        id,
        label,
        false,
        CheckStatus::Warn,
        "Unavailable because ion could not read Settings.".into(),
        "Resolve the Storage issue, then rerun Doctor.",
    )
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
        "ion is optimized for Apple Silicon M1–M4 Macs.",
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

    // A GPU ion for Linux does not support, before the rows that assume AMD.
    checks.extend(linux::gpu_support_check(info.gpu_notice.as_deref()));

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
        "ion's Linux build is tested on Fedora; other distros may need different packages.",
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
fn check_dependencies(
    root: &DataRoot,
    _app_settings: Option<&settings::Settings>,
) -> Vec<CheckResult> {
    use std::path::Path;

    let mut checks = Vec::new();
    let (venv, venv_error) = match crate::engine::mlx::try_venv_dir(root) {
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
        "Check the Python environment path in Settings, or create it as docs/install.md describes.",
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
        "Install the versions docs/install.md names into this environment: pip install 'mlx-lm==0.31.2' 'mlx==0.31.1'",
    ));

    checks
}

#[cfg(target_os = "linux")]
fn check_dependencies(
    root: &DataRoot,
    app_settings: Option<&settings::Settings>,
) -> Vec<CheckResult> {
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
        "ion's Linux setup hints assume Fedora (dnf). Install equivalents with your package manager.",
    ));

    // Vulkan: vulkaninfo, and the device list of the llama-server Start launches
    let probe = system::vulkan_probe();
    let Some(app_settings) = app_settings else {
        checks.extend(linux::checks_without_settings(&probe));
        return checks;
    };
    let server = resolve_server(root, app_settings);
    let listed = match &server {
        Ok(bin) => list_server_devices(&bin.path),
        Err(_) => linux::ServerDevices::NotRun,
    };
    checks.push(linux::vulkan_check(&probe, &listed));
    // RADV — ion launches llama-server with AMD_VULKAN_ICD=RADV
    checks.push(linux::radv_check(&probe, &listed));

    checks.push(llama_server_check(app_settings, &server));
    checks.push(windows_engine::credential_check(root, app_settings));
    checks
}

#[cfg(windows)]
fn check_dependencies(
    root: &DataRoot,
    app_settings: Option<&settings::Settings>,
) -> Vec<CheckResult> {
    match app_settings {
        Some(settings) => windows_engine::checks(root, settings),
        None => vec![unavailable_settings_check(
            "configured_engine",
            "Configured llama-server and credentials",
        )],
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn check_dependencies(
    root: &DataRoot,
    app_settings: Option<&settings::Settings>,
) -> Vec<CheckResult> {
    match app_settings {
        Some(settings) => vec![llama_server_check(
            settings,
            &resolve_server(root, settings),
        )],
        None => vec![unavailable_settings_check(
            "configured_engine",
            "Configured llama-server",
        )],
    }
}

/// settings.json holds an engine path that paths.json overrides with
/// `in_effect`, so Start does not use it. Settings → Paths can adopt it.
#[cfg(not(target_os = "macos"))]
fn unused_engine_path_check(stored: &str, in_effect: Option<&str>) -> CheckResult {
    let instead = match in_effect {
        Some(path) => format!("sets {path}"),
        None => "sets no engine path, so ion detects one".into(),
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
fn resolve_server(root: &DataRoot, app_settings: &settings::Settings) -> IonResult<ServerBinary> {
    crate::engine::llamacpp::resolve_llama_server(root, app_settings.llama_server_path.as_deref())
}

#[cfg(not(target_os = "macos"))]
#[cfg_attr(windows, allow(dead_code))] // Windows uses the CUDA-specific checks.
fn llama_server_check(
    app_settings: &settings::Settings,
    found: &IonResult<ServerBinary>,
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
    found: &IonResult<ServerBinary>,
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
                " docs/install.md lists the build packages: sudo dnf install vulkan-headers \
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
    let skipped = [("Not usable", &bin.unusable), ("Passed over", &bin.skipped)]
        .into_iter()
        .filter(|(_, notes)| !notes.is_empty())
        .map(|(what, notes)| format!("{what}: {}.", notes.join("; ")))
        .reduce(|all, next| format!("{all} {next}"));
    let rebuild = "Start runs this binary too. Rebuild it as docs/install.md describes, or set \
                   another binary in Settings.";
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

fn check_models(root: &DataRoot, app_settings: Option<&settings::Settings>) -> Vec<CheckResult> {
    let mut checks = Vec::new();

    match models::model_inventory(root) {
        Ok((models_dir, mut list)) => {
            // An unfinished download is no model, and an unfinished update is
            // listed beside the model it is for.
            list.retain(|m| m.incomplete.is_none());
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

    // A presets file that cannot be read has its own line in Storage.
    #[cfg(not(target_os = "macos"))]
    if let Ok(store) = presets::list_presets_readonly(root) {
        // Without a readable option list this conflict is not looked for.
        let options = |settings: &settings::Settings| {
            let engine = resolve_server(root, settings).ok()?;
            crate::engine::llamacpp::advanced_catalog(&engine.path).ok()
        };
        let around = crate::engine::picture_file::Surroundings::read();
        checks.extend(picture_files_check(
            &store.presets,
            app_settings,
            options,
            PICTURE_FILES_TIMEOUT,
            move |file, model, words| {
                crate::engine::picture_file::refusal_of_setup(file, model, words, &around)
            },
        ));
    }
    #[cfg(target_os = "macos")]
    let _ = app_settings; // MLX has no picture file

    checks
}

/// How long Doctor waits for all picture files together: enough for a drive
/// that has to wake up, while one on an unreachable network can take longer
/// than anyone waits for a report.
#[cfg(not(target_os = "macos"))]
const PICTURE_FILES_TIMEOUT: Duration = Duration::from_secs(10);

/// The picture files that `presets` name; None when none does. It says what
/// the check before a start would refuse; that check runs for one preset at a
/// time, on Home and at sign-in. `look` judges a file for a model beside Extra
/// arguments (`refusal_of_setup`), and `options` reads the engine's. Each file
/// gets a thread, so that one on a dead drive holds up neither the others nor,
/// past `limit`, the report.
#[cfg(not(target_os = "macos"))]
fn picture_files_check(
    presets: &[presets::Preset],
    settings: Option<&settings::Settings>,
    options: impl FnOnce(&settings::Settings) -> Option<crate::engine::advanced::Catalog>,
    limit: Duration,
    look: impl Fn(&str, &str, Option<&[String]>) -> Option<String> + Send + Sync + 'static,
) -> Option<CheckResult> {
    use std::{sync::mpsc, time::Instant};
    let words = |text: Option<&str>| {
        crate::engine::llamacpp::parse_extra_args(text.unwrap_or(""), "Extra arguments").ok()
    };
    let shared = settings.and_then(|settings| words(settings.extra_args.as_deref()));
    let names_one =
        |preset: &presets::Preset| preset.advanced.as_ref().is_some_and(|o| o.mmproj.is_some());
    // The engine is asked for its options only for a preset that needs them.
    let catalog = settings
        .filter(|_| presets.iter().any(names_one))
        .and_then(options);
    let look = std::sync::Arc::new(look);
    let mut asked = Vec::new();
    for preset in presets {
        let file = preset.advanced.as_ref().and_then(|o| o.mmproj.as_deref());
        let Some(file) = file else {
            continue;
        };
        let extra = shared.as_ref().zip(words(preset.extra_args.as_deref()));
        let refused = catalog.as_ref().zip(extra.as_ref());
        let refused = refused.and_then(|(catalog, (shared, own))| {
            crate::engine::advanced::picture_file_refusal(file, catalog, [shared, own])
        });
        let extra = extra.map(|(shared, own)| [shared.as_slice(), &own].concat());
        let (answer, answered) = mpsc::channel();
        let (look, path, model) = (look.clone(), file.to_string(), preset.model_path.clone());
        std::thread::spawn(move || {
            // Nobody listens any more once the time is up.
            let _ = answer.send(refused.or_else(|| look(&path, &model, extra.as_deref())));
        });
        asked.push((&preset.name, file, answered));
    }
    if asked.is_empty() {
        return None;
    }
    let named = asked.len();
    let until = Instant::now() + limit;
    // Each problem once, with the presets that have it.
    let mut problems: Vec<(String, Vec<&str>)> = Vec::new();
    for (name, file, answered) in asked {
        let left = until.saturating_duration_since(Instant::now());
        let answer = answered.recv_timeout(left);
        let Some(problem) =
            answer.unwrap_or_else(|_| Some(crate::engine::picture_file::not_in_time(file)))
        else {
            continue;
        };
        match problems.iter_mut().find(|(text, _)| *text == problem) {
            Some((_, names)) => names.push(name),
            None => problems.push((problem, vec![name])),
        }
    }
    let detail = if problems.is_empty() {
        format!(
            "{named} preset{} one; ion found nothing wrong with {}",
            if named == 1 { " names" } else { "s name" },
            if named == 1 { "it" } else { "them" }
        )
    } else {
        let lines = problems.iter().map(|(text, names)| {
            let quoted: Vec<String> = names.iter().map(|name| format!("“{name}”")).collect();
            format!("{}: {text}", some_of(&quoted, ", "))
        });
        some_of(&lines.collect::<Vec<_>>(), " ")
    };
    Some(check(
        "picture_files",
        "Picture files",
        problems.is_empty(),
        CheckStatus::Warn,
        detail,
        "ion does not start such a preset. Fix the cause, or clear its Picture file on Basics.",
    ))
}

/// The first three of `items`, and how many more there are.
#[cfg(not(target_os = "macos"))]
fn some_of(items: &[String], between: &str) -> String {
    let shown = items[..items.len().min(3)].join(between);
    match items.len().saturating_sub(3) {
        0 => shown,
        more => format!("{shown}{between}and {more} more"),
    }
}

// ========================================================================
// Server
// ========================================================================

async fn check_server_endpoint(
    root: &DataRoot,
    app_settings: Option<&settings::Settings>,
    managed: std::sync::Arc<tokio::sync::Mutex<crate::state::ServerSlot>>,
) -> CheckResult {
    let Some(app_settings) = app_settings else {
        return unavailable_settings_check("server_health", "Server endpoint");
    };
    // Server endpoint health (via HTTP probe — doesn't require managed child).
    // The endpoint is host:port as server.rs formats it, IPv6 bracketed.
    let host = app_settings.default_host.clone();
    let port = app_settings.default_port;
    match server::probe_server(root, host.clone(), port, false, Some(managed)).await {
        Ok(s) if s.running => CheckResult {
            id: "server_health".into(),
            label: "Server endpoint".into(),
            status: CheckStatus::Pass,
            detail: format!("Responding at {}", s.endpoint),
            hint: None,
        },
        probe => {
            let detail = match probe {
                Ok(s) => format!("Not running on {}", s.endpoint),
                Err(e) => format!(
                    "{} answers, but not with a model list: {e}",
                    server::server_url(&host, port)
                ),
            };
            CheckResult {
                id: "server_health".into(),
                label: "Server endpoint".into(),
                status: CheckStatus::Warn,
                detail,
                hint: Some("Open Home and click Start server.".into()),
            }
        }
    }
}

async fn check_server(
    root: &DataRoot,
    app_settings: Option<&settings::Settings>,
    managed: std::sync::Arc<tokio::sync::Mutex<crate::state::ServerSlot>>,
) -> Vec<CheckResult> {
    let mut checks = vec![check_server_endpoint(root, app_settings, managed.clone()).await];

    // Auto-start is reported by the platform's installed job mechanism.
    match settings::autostart_status(root).await {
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
    if let Some(problem) = status.problem {
        return CheckResult {
            id: "autostart".into(),
            label: "Task Scheduler (auto-start)".into(),
            status: CheckStatus::Warn,
            detail: match problem {
                settings::AutostartProblem::NotIons => {
                    "The task under ion's name is not the one ion installed"
                }
                settings::AutostartProblem::Missing => {
                    "Installed according to ion's record, but the task is missing"
                }
            }
            .into(),
            hint: Some("Open Settings → Auto-start on login, which says how to fix it.".into()),
        };
    }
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
    use super::{unavailable_settings_check, CheckResult, CheckStatus};
    use crate::commands::settings::AutostartStatus;
    use crate::commands::system::vulkan::VulkanProbe;

    // --------------------------------------------------------------------
    // GPU support
    // --------------------------------------------------------------------

    /// A warning row when the hardware report carries a GPU notice: the GPU is not supported, though
    /// a Vulkan build may still run on it.
    pub fn gpu_support_check(notice: Option<&str>) -> Option<CheckResult> {
        notice.map(|notice| CheckResult {
            id: "gpu_support".into(),
            label: "GPU support".into(),
            status: CheckStatus::Warn,
            detail: notice.into(),
            hint: Some(
                "ion for Linux is tested only on AMD GPUs through Vulkan. NVIDIA support on \
                 Linux is planned; a Vulkan build of llama.cpp may run, but ion does not test it."
                    .into(),
            ),
        })
    }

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
                    "This llama-server was built without Vulkan. Build llama.cpp with Vulkan as \
                     docs/install.md describes, or set a Vulkan build's path in Settings.",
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

    pub fn checks_without_settings(probe: &VulkanProbe) -> Vec<CheckResult> {
        let mut vulkan = vulkan_check(probe, &ServerDevices::NotRun);
        vulkan.label.push_str(" (vulkaninfo)");
        let mut radv = radv_check(probe, &ServerDevices::NotRun);
        radv.label.push_str(" (vulkaninfo)");
        vec![
            vulkan,
            radv,
            unavailable_settings_check(
                "configured_engine",
                "Configured llama-server and credentials",
            ),
        ]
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
                Some("sudo dnf install mesa-vulkan-drivers (ion sets AMD_VULKAN_ICD=RADV for the server)."),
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
        let logs = "See journalctl --user -u ion-llm.service, then re-install it from \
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
                Some("Is a systemd user session running? Check: systemctl --user status ion-llm.service".into()),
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
                     -u ion-llm.service names the missing file."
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
                     gives up. journalctl --user -u ion-llm.service says what it waits for."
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

    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    const VALID_PRESETS: &[u8] = br#"{"presets":[]}"#;

    struct DoctorStoresFixture(PathBuf);

    impl DoctorStoresFixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "ion-llm-doctor-stores-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn inspect(&self) -> (Option<settings::Settings>, Vec<CheckResult>) {
            inspect_stores_at(
                &self.0.join("settings.json"),
                &self.0.join("presets.json"),
                None,
            )
        }

        fn inspect_paths(
            &self,
            settings: &Path,
            presets: &Path,
        ) -> (Option<settings::Settings>, Vec<CheckResult>) {
            let configured = paths::PathSettings {
                models_dir: self.0.display().to_string(),
                venv_path: None,
                llama_server_path: Some(self.0.join("configured-engine").display().to_string()),
                settings_path: settings.display().to_string(),
                presets_path: presets.display().to_string(),
            };
            inspect_stores_at(settings, presets, Some(&configured))
        }

        fn entries(&self) -> Vec<PathBuf> {
            let mut entries = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect::<Vec<_>>();
            entries.sort();
            entries
        }
    }

    impl Drop for DoctorStoresFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn store_row<'a>(checks: &'a [CheckResult], id: &str) -> &'a CheckResult {
        let row = checks
            .iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("missing {id} row: {checks:?}"));
        assert_eq!(row.status, CheckStatus::Fail);
        row
    }

    #[cfg(unix)]
    #[test]
    fn fr11_doctor_refuses_each_fifo_and_continues() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::{symlink, FileTypeExt};
        use std::process::Command;
        use std::time::{Duration, Instant};

        const DIR: &str = "ION_TEST_DOCTOR_FIFO_DIR";
        const STORE: &str = "ION_TEST_DOCTOR_FIFO_STORE";
        if let Some(dir) = std::env::var_os(DIR) {
            let dir = PathBuf::from(dir);
            let store = std::env::var(STORE).unwrap();
            let active = dir.join(format!("{store}.json"));
            let configured = paths::PathSettings {
                models_dir: dir.display().to_string(),
                venv_path: None,
                llama_server_path: None,
                settings_path: dir.join("settings.json").display().to_string(),
                presets_path: dir.join("presets.json").display().to_string(),
            };
            let mutex = paths::storage_mutex();
            let root = crate::paths::root_tests::fixed(&dir);
            let (settings, rows) =
                inspect_storage_with(mutex, &root, || Ok(Some(configured)), inspect_stores_at)
                    .unwrap();
            assert!(
                mutex.try_lock().is_ok(),
                "Doctor released the storage mutex"
            );
            assert_eq!(settings.is_some(), store == "presets");
            let report = doctor_report(
                rows,
                vec![check(
                    "cpu",
                    "CPU",
                    true,
                    CheckStatus::Pass,
                    "Detected".into(),
                    "",
                )],
                vec![],
                vec![],
                vec![],
            );
            assert_eq!(report.fail_count, 1);
            let checks: Vec<_> = report
                .sections
                .into_iter()
                .flat_map(|section| section.checks)
                .collect();
            assert!(checks.iter().any(|row| row.id == "cpu"));
            let row = store_row(&checks, &format!("{store}_store"));
            assert!(row.detail.contains(&active.display().to_string()));
            assert!(row.detail.contains("regular file"));
            assert!(fs::symlink_metadata(&active).unwrap().file_type().is_fifo());
            assert!(paths::recovery::archives_at(&active).unwrap().is_empty());
            return;
        }

        for store in ["settings", "presets"] {
            let fixture = DoctorStoresFixture::new();
            let active = fixture.0.join(format!("{store}.json"));
            let (other, bytes) = if store == "settings" {
                ("presets.json", VALID_PRESETS)
            } else {
                ("settings.json", b"{}".as_slice())
            };
            let target = fixture.0.join("regular-target.json");
            fs::write(&target, bytes).unwrap();
            symlink(target, fixture.0.join(other)).unwrap();
            let name = CString::new(active.as_os_str().as_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            let before = fixture.entries();
            let _forks = crate::commands::server::FORKS.blocking_read();
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "commands::doctor::tests::fr11_doctor_refuses_each_fifo_and_continues",
                ])
                .env(DIR, &fixture.0)
                .env(STORE, store)
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(status) = child.try_wait().unwrap() {
                    assert!(status.success(), "{store} fixture failed");
                    break;
                }
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("Doctor blocked on a writerless {store} FIFO");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(fixture.entries(), before);
            assert!(fs::symlink_metadata(&active).unwrap().file_type().is_fifo());
        }
    }

    #[test]
    fn fr11_doctor_storage_inspects_one_locked_location_snapshot() {
        let fixture = DoctorStoresFixture::new();
        let settings = fixture.0.join("selected-settings.json");
        let presets = fixture.0.join("selected-presets.json");
        let archive = fixture
            .0
            .join("selected-presets.json.corrupt-20261203T123456Z");
        let decoy_archive = fixture.0.join("presets.json.corrupt-20261203T123456Z");
        fs::write(&settings, br#"{"default_port":8641}"#).unwrap();
        fs::write(&presets, b"[").unwrap();
        fs::write(&archive, b"{").unwrap();
        fs::write(&decoy_archive, b"]").unwrap();
        fs::write(fixture.0.join("settings.json"), b"{}").unwrap();
        fs::write(fixture.0.join("presets.json"), VALID_PRESETS).unwrap();
        let before = fixture.entries();
        let configured = paths::PathSettings {
            models_dir: fixture.0.display().to_string(),
            venv_path: None,
            llama_server_path: Some(fixture.0.join("configured-engine").display().to_string()),
            settings_path: settings.display().to_string(),
            presets_path: presets.display().to_string(),
        };
        let mutex = std::sync::Mutex::new(());
        let assert_locked = || {
            assert!(matches!(
                mutex.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ));
        };
        let mut location_reads = 0;

        let root = crate::paths::root_tests::fixed(&fixture.0);
        let (loaded, rows) = inspect_storage_with(
            &mutex,
            &root,
            || {
                assert_locked();
                location_reads += 1;
                Ok(Some(configured.clone()))
            },
            |settings_path, presets_path, configured| {
                assert_locked();
                let stores = inspect_stores_at(settings_path, presets_path, configured);
                assert_locked();
                stores
            },
        )
        .unwrap();

        assert!(mutex.try_lock().is_ok());
        assert_eq!(location_reads, 1);
        let loaded = loaded.unwrap();
        assert_eq!(loaded.default_port, 8641);
        assert_eq!(loaded.llama_server_path, configured.llama_server_path);
        let row = store_row(&rows, "presets_store");
        assert!(row.detail.contains("Could not read"));
        assert!(row.detail.contains(&presets.display().to_string()));
        assert!(row.detail.contains(&archive.display().to_string()));
        assert!(!row.detail.contains(&decoy_archive.display().to_string()));
        assert_eq!(fixture.entries(), before);
        assert_eq!(fs::read(presets).unwrap(), b"[");
        assert_eq!(fs::read(archive).unwrap(), b"{");
    }

    #[test]
    fn fr11_doctor_linux_reports_vulkaninfo_when_settings_are_unreadable() {
        let rows = checks_without_settings(&VulkanProbe::Devices(vec![radv_gpu()]));
        let ids = rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids, ["vulkan", "radv", "configured_engine"]);
        for row in &rows[..2] {
            assert_eq!(row.status, CheckStatus::Pass);
            assert!(row.label.contains("vulkaninfo"));
        }
        assert_eq!(rows[2].status, CheckStatus::Warn);
        assert!(rows[2].detail.contains("Unavailable"));

        let missing = checks_without_settings(&VulkanProbe::Missing);
        assert!(missing.iter().all(|row| row.status == CheckStatus::Warn));
        assert!(missing[..2]
            .iter()
            .all(|row| row.label.contains("vulkaninfo")));
    }

    #[test]
    fn fr11_doctor_reports_both_corrupt_files_without_repairing_them() {
        let fixture = DoctorStoresFixture::new();
        let settings = fixture.0.join("settings.json");
        let presets = fixture.0.join("presets.json");
        fs::write(&settings, b"{\xff").unwrap();
        fs::write(&presets, b"[").unwrap();
        let before = fixture.entries();

        let (settings_result, rows) = fixture.inspect();

        assert!(settings_result.is_none());
        for (id, path, page) in [
            ("settings_store", &settings, "Settings"),
            ("presets_store", &presets, "Home"),
        ] {
            let row = store_row(&rows, id);
            assert!(row.detail.contains("Could not read"));
            assert!(row.detail.contains(&path.display().to_string()));
            assert!(row
                .hint
                .as_deref()
                .unwrap()
                .contains(&format!("Open {page}")));
        }
        assert_eq!(fixture.entries(), before);
        assert_eq!(fs::read(settings).unwrap(), b"{\xff");
        assert_eq!(fs::read(presets).unwrap(), b"[");
    }

    #[test]
    fn fr11_doctor_names_retained_archives_after_replacement_and_later_save() {
        let fixture = DoctorStoresFixture::new();
        let settings = fixture.0.join("settings.json");
        let presets = fixture.0.join("presets.json");
        fs::write(&settings, b"{}").unwrap();
        fs::write(&presets, VALID_PRESETS).unwrap();

        for (name, id, active, other_id) in [
            ("settings", "settings_store", &settings, "presets_store"),
            ("presets", "presets_store", &presets, "settings_store"),
        ] {
            let mut replacement = fs::read(active).unwrap();
            let corrupt = b"{\xff";
            let archive = fixture
                .0
                .join(format!("{name}.json.corrupt-20261203T123456Z"));
            fs::write(active, corrupt).unwrap();
            fs::rename(active, &archive).unwrap();
            fs::write(active, &replacement).unwrap();

            let (loaded, rows) = fixture.inspect();
            assert!(loaded.is_some());
            let row = store_row(&rows, id);
            assert!(row.detail.contains(&archive.display().to_string()));
            assert!(row.hint.as_deref().unwrap().contains("restore"));
            assert!(rows.iter().all(|row| row.id != other_id));

            replacement.push(b'\n');
            fs::write(active, &replacement).unwrap();
            let before = fixture.entries();
            let (loaded, fresh_rows) = fixture.inspect();

            assert!(loaded.is_some());
            assert_eq!(store_row(&fresh_rows, id).detail, row.detail);
            assert_eq!(fixture.entries(), before);
            assert_eq!(fs::read(&archive).unwrap(), corrupt);
            assert_eq!(fs::read(active).unwrap(), replacement);
            fs::remove_file(archive).unwrap();
        }
    }

    #[test]
    fn fr11_doctor_archive_does_not_mask_a_missing_custom_store() {
        let fixture = DoctorStoresFixture::new();
        let active = fixture.0.join("selected-settings.json");
        let archive = fixture
            .0
            .join("selected-settings.json.corrupt-20261203T123456Z");
        let presets = fixture.0.join("presets.json");
        fs::write(&archive, b"[").unwrap();
        fs::write(&presets, VALID_PRESETS).unwrap();
        let before = fixture.entries();

        let (loaded, rows) = fixture.inspect_paths(&active, &presets);

        assert!(loaded.is_none());
        let row = store_row(&rows, "settings_store");
        assert!(row.detail.contains("Could not read"));
        assert!(row.detail.contains(&archive.display().to_string()));
        assert_eq!(fixture.entries(), before);
        assert_eq!(fs::read(archive).unwrap(), b"[");
        assert!(!active.exists());
    }

    #[test]
    fn fr11_doctor_surfaces_archive_scan_errors() {
        let fixture = DoctorStoresFixture::new();
        let blocked = fixture.0.join("regular-file");
        fs::write(&blocked, b"fixture").unwrap();
        let settings = fixture.0.join("settings.json");
        fs::write(&settings, b"{}").unwrap();

        let (loaded, rows) = fixture.inspect_paths(&settings, &blocked.join("presets.json"));

        assert_eq!(
            loaded.unwrap().llama_server_path,
            Some(fixture.0.join("configured-engine").display().to_string())
        );
        let row = store_row(&rows, "presets_store");
        assert!(row.detail.contains("Could not check for retained copies"));
        assert!(row.detail.contains(&blocked.display().to_string()));
        assert_eq!(fs::read(blocked).unwrap(), b"fixture");
    }

    #[test]
    fn fr11_doctor_does_not_create_missing_default_store_directories() {
        let fixture = DoctorStoresFixture::new();
        let directory = fixture.0.join("missing");
        let (loaded, rows) = inspect_stores_at(
            &directory.join("settings.json"),
            &directory.join("presets.json"),
            None,
        );

        assert!(loaded.is_some());
        assert!(rows.is_empty());
        assert!(!directory.exists());
    }

    #[tokio::test]
    async fn fr11_doctor_report_keeps_independent_checks_after_a_store_failure() {
        let fixture = DoctorStoresFixture::new();
        fs::write(fixture.0.join("settings.json"), b"[").unwrap();
        fs::write(fixture.0.join("presets.json"), VALID_PRESETS).unwrap();
        let (settings, rows) = fixture.inspect();
        assert!(settings.is_none());
        let root = crate::paths::root_tests::fixed(&fixture.0);
        let endpoint = check_server_endpoint(&root, settings.as_ref(), Default::default()).await;
        assert_eq!(endpoint.status, CheckStatus::Warn);
        assert!(endpoint.detail.contains("Unavailable"));
        #[cfg(windows)]
        let dependencies = check_dependencies(&root, settings.as_ref());
        #[cfg(not(windows))]
        let dependencies: Vec<CheckResult> = vec![];
        assert!(dependencies
            .iter()
            .all(|row| row.status == CheckStatus::Warn));

        let report = doctor_report(
            rows,
            vec![check(
                "cpu",
                "CPU",
                true,
                CheckStatus::Warn,
                "Detected".into(),
                "",
            )],
            dependencies,
            vec![check(
                "model_inventory",
                "Model inventory",
                true,
                CheckStatus::Warn,
                "Detected".into(),
                "",
            )],
            vec![endpoint],
        );
        let checks = report
            .sections
            .iter()
            .flat_map(|section| &section.checks)
            .collect::<Vec<_>>();

        assert_eq!(report.pass_count, 2);
        assert_eq!(report.fail_count, 1);
        assert_eq!(report.warn_count, if cfg!(windows) { 2 } else { 1 });
        for id in ["cpu", "model_inventory", "settings_store", "server_health"] {
            assert!(checks.iter().any(|row| row.id == id));
        }
    }

    #[test]
    fn unfinished_downloads_are_not_counted_as_models() {
        let (temp, root) = crate::paths::root_tests::temp_root("doctor-models");
        let models = temp.path().join("models");
        let config = root.config_dir().unwrap();
        fs::create_dir_all(&config).unwrap();
        let paths = serde_json::json!({
            "models_dir": &models, "venv_path": null, "llama_server_path": null,
            "presets_path": config.join("presets.json"),
            "settings_path": config.join("settings.json"),
        });
        fs::write(config.join("paths.json"), paths.to_string()).unwrap();
        let recorded = r#"{"files":{"config.json.part":"o"}}"#;
        let write = |name: &str, content: &str| {
            let path = models.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        let detail = || check_models(&root, None).swap_remove(0).detail;
        // What each engine lists: GGUF files, or MLX folders on a Mac.
        write("gguf/b.gguf.part", "x");
        write("owner__first/config.json.part", "x");
        write("owner__first/.ion-llm-download.json", recorded);
        assert!(detail().starts_with("No models found in"), "{}", detail());
        write("gguf/a.gguf", "x");
        for file in ["config.json", "model.safetensors", "config.json.part"] {
            write(&format!("owner__repo/{file}"), "x");
        }
        write("owner__repo/.ion-llm-download.json", recorded);
        assert_eq!(detail(), "1 model · 0 GB total");
    }

    #[cfg(not(target_os = "macos"))] // MLX has no picture file
    #[test]
    fn doctor_says_which_presets_name_a_picture_file_ion_would_refuse() {
        use crate::model_context::picture::fixtures::{model, projector};
        let fixture = DoctorStoresFixture::new();
        let file = |name: &str, content: &[u8]| {
            let path = fixture.0.join(name);
            fs::write(&path, content).unwrap();
            path.to_string_lossy().into_owned()
        };
        let own = file("model.gguf", &model(8));
        let good = file("mmproj.gguf", &projector(8));
        let other = file("mmproj-other.gguf", &projector(16));
        let gone = fixture.0.join("gone.gguf").to_string_lossy().into_owned();
        let preset = |name: &str, picture: Option<&str>, extra: &str| -> presets::Preset {
            serde_json::from_value(serde_json::json!({
                "id": name, "name": name, "model_path": own, "host": "127.0.0.1", "port": 8080,
                "created_at": 0, "extra_args": extra, "advanced": { "mmproj": picture },
            }))
            .unwrap()
        };
        let row = |presets: &[presets::Preset], settings: Option<&str>| {
            let settings = settings.map(|extra| settings::Settings {
                extra_args: Some(extra.into()),
                ..Default::default()
            });
            let quiet = crate::engine::picture_file::Surroundings::of_nothing();
            let look = move |file: &str, model: &str, words: Option<&[String]>| {
                crate::engine::picture_file::refusal_of_setup(file, model, words, &quiet)
            };
            let options = |_: &settings::Settings| {
                let help = include_str!("../engine/fixtures/llama-server-help-master.txt");
                let grammar = crate::engine::option_grammar::OptionGrammar::from_help(help)?;
                let grammar = std::sync::Arc::new(grammar);
                Some(crate::engine::advanced::Catalog::llama(help, grammar))
            };
            let limit = Duration::from_secs(30);
            picture_files_check(presets, settings.as_ref(), options, limit, look)
        };
        // No row without a preset that names one, whatever lies in the folder.
        assert!(row(&[], Some("")).is_none());
        assert!(row(&[preset("plain", None, "")], Some("")).is_none());

        let fine = row(
            &[preset("a", Some(&good), ""), preset("plain", None, "")],
            Some(""),
        )
        .unwrap();
        assert_eq!(
            (fine.id.as_str(), fine.status, &fine.hint),
            ("picture_files", CheckStatus::Pass, &None)
        );
        assert_eq!(
            fine.detail,
            "1 preset names one; ion found nothing wrong with it"
        );
        let two = [preset("a", Some(&good), ""), preset("b", Some(&good), "")];
        assert!(row(&two, Some(""))
            .unwrap()
            .detail
            .starts_with("2 presets name one;"));

        // A problem names its presets once; the file and the reason are the start's own words.
        let bad = [
            preset("a", Some(&good), ""),
            preset("b", Some(&gone), ""),
            preset("c", Some(&other), ""),
            preset("d", Some(&gone), ""),
        ];
        let found = row(&bad, Some("")).unwrap();
        assert_eq!(found.status, CheckStatus::Warn);
        // Another file is no way out of each problem; none is.
        let hint = found.hint.unwrap();
        assert!(hint.contains("clear its Picture file"), "{hint}");
        assert!(!hint.contains("another"), "{hint}");
        let detail = found.detail;
        assert!(
            detail.starts_with(&format!("“b”, “d”: The picture file is missing: {gone}.")),
            "{detail}"
        );
        assert!(
            detail.contains("“c”: The picture file belongs to another model"),
            "{detail}"
        );
        assert!(!detail.contains("“a”"), "{detail}");

        // Another model may be loaded by Extra arguments, of the preset or of
        // Settings, which may also be unreadable.
        let c = |extra: &str| [preset("c", Some(&other), extra)];
        for (presets, settings) in [
            (c("-hf o/r"), Some("")),
            (c(""), Some("-hf o/r")),
            (c("\""), Some("")),
            (c(""), None),
        ] {
            assert_eq!(row(&presets, settings).unwrap().status, CheckStatus::Pass);
        }

        // A second source in Extra arguments is refused like at a start, which
        // knows an option from another one's value.
        let g = |extra: &str| [preset("g", Some(&good), extra)];
        for (presets, settings, source) in [
            (g("--mmproj=/m/p.gguf"), "", "this launch"),
            (g("--no_mmproj"), "", "this launch"),
            (g(""), "--mmproj-url https://h.invalid/x", "Settings"),
        ] {
            let found = row(&presets, Some(settings)).unwrap();
            assert_eq!(found.status, CheckStatus::Warn);
            let says = format!(
                "“g”: Advanced option Picture file also appears in Extra arguments in {source}."
            );
            assert!(found.detail.starts_with(&says), "{}", found.detail);
        }
        for extra in ["--alias --mmproj", "--no-mmproj-offload", "--port 1"] {
            assert_eq!(
                row(&g(extra), Some("")).unwrap().status,
                CheckStatus::Pass,
                "{extra}"
            );
        }
        let relative = row(&[preset("r", Some("mmproj.gguf"), "")], Some("")).unwrap();
        assert!(
            relative.detail.contains("It is \"mmproj.gguf\"."),
            "{}",
            relative.detail
        );

        // Many presets do not make a text no tooltip can hold.
        let many: Vec<_> = (0..5)
            .map(|n| preset(&format!("p{n}"), Some(&gone), ""))
            .collect();
        assert!(row(&many, Some(""))
            .unwrap()
            .detail
            .starts_with("“p0”, “p1”, “p2”, and 2 more: "));
    }

    /// As on an unreachable network drive, where a look can take most of a minute.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_picture_file_that_gives_no_answer_is_named_in_time_beside_the_answers_of_the_others() {
        let preset = |name: &str, picture: &str| -> presets::Preset {
            serde_json::from_value(serde_json::json!({
                "id": name, "name": name, "model_path": "/m/x.gguf", "host": "127.0.0.1", "port": 8080,
                "created_at": 0, "advanced": { "mmproj": picture },
            }))
            .unwrap()
        };
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let (seen, looked) = std::sync::mpsc::channel();
        // It ends by itself after a while, so that a missing limit fails and does not hang.
        let look = move |file: &str, _: &str, _: Option<&[String]>| {
            if file == "/dead" {
                let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(20));
                return None;
            }
            seen.send(()).unwrap();
            (file == "/bad").then(|| "It is bad.".to_string())
        };
        let presets = [
            preset("a", "/dead"),
            preset("b", "/bad"),
            preset("c", "/good"),
            preset("d", "/dead"),
        ];
        let found =
            picture_files_check(&presets, None, |_| None, Duration::from_secs(2), look).unwrap();
        assert_eq!(found.status, CheckStatus::Warn);
        assert_eq!(
            found.detail,
            "“a”, “d”: The picture file could not be read in time: /dead. Check its drive and try again. “b”: It is bad."
        );
        assert_eq!(looked.try_iter().count(), 2);
        drop(release);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn doctors_models_have_a_line_for_picture_files_only_when_a_saved_preset_names_one() {
        let (temp, root) = crate::paths::root_tests::temp_root("doctor-pictures");
        let config = root.config_dir().unwrap();
        fs::create_dir_all(&config).unwrap();
        let store = config.join("presets.json");
        let paths = serde_json::json!({
            "models_dir": temp.path(), "venv_path": null, "llama_server_path": null,
            "presets_path": store, "settings_path": config.join("settings.json"),
        });
        fs::write(config.join("paths.json"), paths.to_string()).unwrap();
        let ids = |presets: serde_json::Value| {
            fs::write(&store, presets.to_string()).unwrap();
            // No engine there, so none of this computer's is asked for its options.
            let settings = settings::Settings {
                llama_server_path: Some(temp.path().join("none").to_string_lossy().into_owned()),
                ..Default::default()
            };
            let rows = check_models(&root, Some(&settings));
            rows.into_iter().map(|row| row.id).collect::<Vec<_>>()
        };
        let preset = |advanced| {
            serde_json::json!({ "presets": [{
                "id": "a", "name": "a", "model_path": temp.path().join("m.gguf"), "host": "127.0.0.1",
                "port": 8080, "created_at": 0, "advanced": advanced,
            }] })
        };
        let rows = ["model_inventory", "hf_auth", "picture_files"];
        assert_eq!(ids(preset(serde_json::json!({ "seed": 1 }))), rows[..2]);
        let picture = temp.path().join("mmproj.gguf");
        assert_eq!(ids(preset(serde_json::json!({ "mmproj": picture }))), rows);
        assert_eq!(ids(serde_json::json!("no presets")), rows[..2]);
    }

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
    fn gpu_support_row_warns_only_with_a_notice() {
        assert!(gpu_support_check(None).is_none());
        let notice = "NVIDIA GPUs are not supported on Linux yet; ion for Linux supports AMD GPUs";
        let row = gpu_support_check(Some(notice)).expect("a notice gives a row");
        assert_eq!(row.id, "gpu_support");
        assert_eq!(row.label, "GPU support");
        assert_eq!(row.status, CheckStatus::Warn);
        assert_eq!(row.detail, notice);
        let hint = row.hint.expect("the row says what ion tests");
        assert!(hint.contains("AMD GPUs through Vulkan"), "{hint}");
        assert!(
            !hint.contains("vLLM") && !hint.contains("will not work"),
            "{hint}"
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
        let hint = c.hint.unwrap();
        assert!(hint.contains("built without Vulkan"), "{hint}");
        assert!(hint.contains("docs/install.md"), "{hint}");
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
            path: "/home/u/.config/systemd/user/ion-llm.service".into(),
            label: "ion-llm.service".into(),
            loaded: unit.as_ref().is_some_and(|u| u.active_state == "active"),
            task_running: None,
            bound_preset_name: Some("Big".into()),
            bound_preset_id: Some("big".into()),
            unit,
            conflict: conflict.map(String::from),
            file_wait_secs: Some(300),
            recovery: false,
            failed_exit_code: None,
            problem: None,
            unconfirmed_options: Vec::new(),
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

        for (problem, detail) in [
            (settings::AutostartProblem::NotIons, "not the one ion"),
            (settings::AutostartProblem::Missing, "missing"),
        ] {
            status.problem = Some(problem);
            let check = scheduled_task_check(&status);
            assert_eq!(check.status, CheckStatus::Warn);
            assert!(check.detail.contains(detail), "{}", check.detail);
            assert!(check.hint.unwrap().contains("Auto-start on login"));
        }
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
            .starts_with("See journalctl --user -u ion-llm.service"));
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
            gpu_notice: None,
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

        fn found(skipped: Vec<String>) -> IonResult<ServerBinary> {
            Ok(ServerBinary {
                path: std::path::PathBuf::from(
                    "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server",
                ),
                source: ServerSource::LlamaManager,
                skipped,
                unusable: Vec::new(),
            })
        }

        #[test]
        fn a_settings_path_start_refuses_fails() {
            let err = Err(IonError::dependency(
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
            let err = Err(IonError::dependency(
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
                "/home/u/Llama-Manager/Linux-AMD/build/bin/llama-server (legacy build tree) · \
                 version: 8702 (c5ce4bc22)"
            );
            assert_eq!(c.hint, None);

            let skipped =
                vec!["/tmp/Linux-AMD/build/bin/llama-server: /tmp is world-writable".to_string()];
            let v = VersionProbe::Version("version: 1".into());
            let c = server_binary_check(false, &found(skipped), Some(v));
            assert_eq!(c.status, CheckStatus::Pass);
            assert!(c.hint.unwrap().starts_with("Passed over: /tmp/"));

            let mut both = found(vec!["/b: loose".into()]).unwrap();
            both.unusable = vec!["/a: too deep".into()];
            let v = VersionProbe::Version("version: 1".into());
            let c = server_binary_check(false, &Ok(both), Some(v));
            assert_eq!(
                c.hint.as_deref(),
                Some("Not usable: /a: too deep. Passed over: /b: loose.")
            );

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
        assert_eq!(
            (other.id.as_str(), other.status),
            ("engine_path_unused", CheckStatus::Warn)
        );
        assert!(other.detail.contains(stored));
        let hint = other.hint.unwrap();
        assert!(
            hint.contains(in_effect) && hint.contains("Use this path"),
            "{hint}"
        );
        assert!(
            hint.contains("Forget stored path") && hint.contains("Settings → Paths"),
            "{hint}"
        );
        let none = unused_engine_path_check(stored, None);
        assert_eq!(none.status, CheckStatus::Warn);
        assert!(none.hint.unwrap().contains("no engine path"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn doctor_adds_the_stored_engine_path_line_only_when_one_is_unused() {
        let existing = || {
            vec![CheckResult {
                id: "llama_server".into(),
                label: "llama-server".into(),
                status: CheckStatus::Pass,
                detail: String::new(),
                hint: None,
            }]
        };
        let stored = r"D:\e\llama-server.exe";
        let in_effect = r"D:\f\llama-server.exe";
        let with = with_unused_engine_path(existing(), Some(stored), Some(in_effect));
        let ids: Vec<&str> = with.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["llama_server", "engine_path_unused"]);
        assert!(
            with[1].detail.contains(stored) && with[1].hint.as_deref().unwrap().contains(in_effect)
        );
        let without = with_unused_engine_path(existing(), None, Some(in_effect));
        let ids: Vec<&str> = without.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["llama_server"]);
    }
}
