use serde::Serialize;
use sysinfo::System;

use crate::engine::{ActiveEngine, InferenceEngine};
use crate::HerdResult;

#[derive(Debug, Serialize)]
pub struct HardwareInfo {
    /// Full CPU / SoC brand string.
    pub cpu_name: String,
    /// Short headline: Apple chip family ("M4 Max") or the CPU name on other platforms.
    pub platform_family: String,
    /// "macOS" or the distro name from /etc/os-release.
    pub os_name: String,
    pub os_version: String,
    pub memory_bandwidth: Option<String>,
    pub gpu_name: Option<String>,
    /// Dedicated VRAM (amdgpu mem_info_vram_total). None on Apple Silicon.
    pub gpu_memory_bytes: Option<u64>,
    /// GPU-addressable system memory (amdgpu mem_info_gtt_total).
    pub gpu_gtt_bytes: Option<u64>,
    pub total_memory_gb: u64,
    pub used_memory_gb: u64,
    pub free_memory_gb: u64,
    pub memory_pressure: MemoryPressure,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryPressure {
    Normal,
    Warn,
    Critical,
}

#[derive(Debug, Serialize)]
pub struct PlatformInfo {
    pub os: String,     // std::env::consts::OS — "macos" | "linux" | ...
    pub engine: String, // "mlx" | "llamacpp"
}

/// OS-specific half of HardwareInfo.
struct PlatformDetails {
    cpu_name: String,
    platform_family: String,
    os_name: String,
    os_version: String,
    memory_bandwidth: Option<String>,
    gpu_name: Option<String>,
    gpu_memory_bytes: Option<u64>,
    gpu_gtt_bytes: Option<u64>,
}

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    PlatformInfo {
        os: std::env::consts::OS.to_string(),
        engine: ActiveEngine::KIND.to_string(),
    }
}

#[tauri::command]
pub fn get_hardware_info() -> HerdResult<HardwareInfo> {
    let mut sys = System::new_all();
    sys.refresh_memory();
    let total_bytes = sys.total_memory();
    let used_bytes = sys.used_memory();
    let free_bytes = total_bytes.saturating_sub(used_bytes);

    let details = platform_details(&sys);
    let pressure = classify_pressure(used_bytes, total_bytes);

    Ok(HardwareInfo {
        cpu_name: details.cpu_name,
        platform_family: details.platform_family,
        os_name: details.os_name,
        os_version: details.os_version,
        memory_bandwidth: details.memory_bandwidth,
        gpu_name: details.gpu_name,
        gpu_memory_bytes: details.gpu_memory_bytes,
        gpu_gtt_bytes: details.gpu_gtt_bytes,
        total_memory_gb: bytes_to_gb(total_bytes),
        used_memory_gb: bytes_to_gb(used_bytes),
        free_memory_gb: bytes_to_gb(free_bytes),
        memory_pressure: pressure,
    })
}

// ========================================================================
// macOS: sysctl + sw_vers
// ========================================================================

#[cfg(target_os = "macos")]
fn platform_details(_sys: &System) -> PlatformDetails {
    let chip_name = sysctl_string("machdep.cpu.brand_string").unwrap_or_else(|| "Unknown".into());
    let (chip_family, memory_bandwidth) = classify_chip(&chip_name);
    let macos_version = sw_vers_product_version().unwrap_or_else(|| "Unknown".into());

    PlatformDetails {
        cpu_name: chip_name.clone(),
        platform_family: chip_family.to_string(),
        os_name: "macOS".into(),
        os_version: macos_version,
        memory_bandwidth: Some(memory_bandwidth.to_string()),
        gpu_name: Some(format!("{chip_family} GPU")),
        gpu_memory_bytes: None,
        gpu_gtt_bytes: None,
    }
}

#[cfg(target_os = "macos")]
fn sysctl_string(key: &str) -> Option<String> {
    let output = std::process::Command::new("sysctl")
        .args(["-n", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
fn sw_vers_product_version() -> Option<String> {
    let output = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
fn classify_chip(brand: &str) -> (&'static str, &'static str) {
    match brand {
        s if s.contains("M4 Ultra") => ("M4 Ultra", "~800 GB/s"),
        s if s.contains("M4 Max")   => ("M4 Max",   "~546 GB/s"),
        s if s.contains("M4 Pro")   => ("M4 Pro",   "~273 GB/s"),
        s if s.contains("M4")       => ("M4",       "~120 GB/s"),
        s if s.contains("M3 Ultra") => ("M3 Ultra", "~800 GB/s"),
        s if s.contains("M3 Max")   => ("M3 Max",   "~400 GB/s"),
        s if s.contains("M3 Pro")   => ("M3 Pro",   "~150 GB/s"),
        s if s.contains("M3")       => ("M3",       "~100 GB/s"),
        s if s.contains("M2 Ultra") => ("M2 Ultra", "~800 GB/s"),
        s if s.contains("M2 Max")   => ("M2 Max",   "~400 GB/s"),
        s if s.contains("M2 Pro")   => ("M2 Pro",   "~200 GB/s"),
        s if s.contains("M2")       => ("M2",       "~100 GB/s"),
        s if s.contains("M1 Ultra") => ("M1 Ultra", "~800 GB/s"),
        s if s.contains("M1 Max")   => ("M1 Max",   "~400 GB/s"),
        s if s.contains("M1 Pro")   => ("M1 Pro",   "~200 GB/s"),
        s if s.contains("M1")       => ("M1",       "~68 GB/s"),
        _                            => ("Apple Silicon", "Unknown"),
    }
}

// ========================================================================
// Linux: /proc/cpuinfo, /etc/os-release, /sys/class/drm
// ========================================================================

#[cfg(target_os = "linux")]
fn platform_details(_sys: &System) -> PlatformDetails {
    use std::fs;

    let cpu_name = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "Unknown CPU".into());

    let (os_name, os_version) = read_os_release();
    let gpu = read_drm_gpu();

    // Strix Halo (Ryzen AI Max) is the unified-memory part Herd targets on Linux.
    let memory_bandwidth = if cpu_name.to_ascii_uppercase().contains("RYZEN AI MAX") {
        Some("~256 GB/s".to_string())
    } else {
        None
    };

    PlatformDetails {
        platform_family: cpu_name.clone(),
        cpu_name,
        os_name,
        os_version,
        memory_bandwidth,
        gpu_name: gpu.name,
        gpu_memory_bytes: gpu.vram_bytes,
        gpu_gtt_bytes: gpu.gtt_bytes,
    }
}

/// Returns (NAME, VERSION_ID) from /etc/os-release.
#[cfg(target_os = "linux")]
fn read_os_release() -> (String, String) {
    let contents = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let field = |key: &str| -> Option<String> {
        contents.lines().find_map(|l| {
            l.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
                .map(|v| v.trim().trim_matches('"').to_string())
        })
    };
    (
        field("NAME").unwrap_or_else(|| "Linux".into()),
        field("VERSION_ID")
            .or_else(|| field("VERSION"))
            .unwrap_or_else(|| "Unknown".into()),
    )
}

#[cfg(target_os = "linux")]
#[derive(Default)]
pub(crate) struct DrmGpu {
    pub name: Option<String>,
    pub vram_bytes: Option<u64>,
    pub gtt_bytes: Option<u64>,
}

/// Pick the DRM card with the most VRAM (amdgpu exposes mem_info_* in sysfs).
#[cfg(target_os = "linux")]
pub(crate) fn read_drm_gpu() -> DrmGpu {
    use std::fs;

    let read_u64 = |p: std::path::PathBuf| -> Option<u64> {
        fs::read_to_string(p).ok().and_then(|s| s.trim().parse().ok())
    };

    let mut best = DrmGpu::default();
    let mut best_device: Option<std::path::PathBuf> = None;
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // card0, card1 … — skip connector entries like card0-DP-1
            let is_card = name
                .strip_prefix("card")
                .map(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or(false);
            if !is_card {
                continue;
            }
            let device = entry.path().join("device");
            let vram = read_u64(device.join("mem_info_vram_total"));
            let gtt = read_u64(device.join("mem_info_gtt_total"));
            if best_device.is_none() || vram.unwrap_or(0) > best.vram_bytes.unwrap_or(0) {
                best.vram_bytes = vram;
                best.gtt_bytes = gtt;
                best_device = Some(device);
            }
        }
    }

    best.name = best_device
        .as_ref()
        .and_then(|d| fs::read_to_string(d.join("product_name")).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(vulkan_device_name)
        .or_else(|| {
            let vendor = best_device
                .as_ref()
                .and_then(|d| fs::read_to_string(d.join("vendor")).ok())?;
            match vendor.trim() {
                "0x1002" => Some("AMD GPU".to_string()),
                "0x10de" => Some("NVIDIA GPU".to_string()),
                "0x8086" => Some("Intel GPU".to_string()),
                _ => None,
            }
        });
    best
}

/// First non-software deviceName from `vulkaninfo --summary`.
#[cfg(target_os = "linux")]
pub(crate) fn vulkan_device_name() -> Option<String> {
    let output = std::process::Command::new("vulkaninfo")
        .arg("--summary")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            l.strip_prefix("deviceName")
                .and_then(|rest| rest.split_once('='))
                .map(|(_, v)| v.trim().to_string())
        })
        .find(|n| !n.to_ascii_lowercase().contains("llvmpipe"))
}

// ========================================================================
// Other platforms: sysinfo only
// ========================================================================

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn platform_details(sys: &System) -> PlatformDetails {
    let cpu_name = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".into());
    PlatformDetails {
        platform_family: cpu_name.clone(),
        cpu_name,
        os_name: System::name().unwrap_or_else(|| std::env::consts::OS.to_string()),
        os_version: System::os_version().unwrap_or_else(|| "Unknown".into()),
        memory_bandwidth: None,
        gpu_name: None,
        gpu_memory_bytes: None,
        gpu_gtt_bytes: None,
    }
}

fn classify_pressure(used: u64, total: u64) -> MemoryPressure {
    if total == 0 {
        return MemoryPressure::Normal;
    }
    let ratio = used as f64 / total as f64;
    if ratio < 0.75 {
        MemoryPressure::Normal
    } else if ratio < 0.9 {
        MemoryPressure::Warn
    } else {
        MemoryPressure::Critical
    }
}

fn bytes_to_gb(bytes: u64) -> u64 {
    bytes / 1024 / 1024 / 1024
}
