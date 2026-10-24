use serde::Serialize;
use std::process::Command;
use sysinfo::System;

use crate::engine::{ActiveEngine, InferenceEngine};
use crate::{HerdError, HerdResult};

#[derive(Debug, Serialize)]
pub struct HardwareInfo {
    pub chip_name: String,
    pub chip_family: String,
    pub memory_bandwidth: String,
    pub total_memory_gb: u64,
    pub used_memory_gb: u64,
    pub free_memory_gb: u64,
    pub macos_version: String,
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

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    PlatformInfo {
        os: std::env::consts::OS.to_string(),
        engine: ActiveEngine::KIND.to_string(),
    }
}

#[tauri::command]
pub fn get_hardware_info() -> HerdResult<HardwareInfo> {
    let chip_name = sysctl_string("machdep.cpu.brand_string")
        .unwrap_or_else(|_| "Unknown".to_string());

    let (chip_family, memory_bandwidth) = classify_chip(&chip_name);

    let mut sys = System::new_all();
    sys.refresh_memory();
    let total_bytes = sys.total_memory();
    let used_bytes = sys.used_memory();
    let free_bytes = total_bytes.saturating_sub(used_bytes);

    let total_gb = bytes_to_gb(total_bytes);
    let used_gb = bytes_to_gb(used_bytes);
    let free_gb = bytes_to_gb(free_bytes);

    let macos_version = sw_vers_product_version()
        .unwrap_or_else(|_| "Unknown".to_string());

    let pressure = classify_pressure(used_bytes, total_bytes);

    Ok(HardwareInfo {
        chip_name,
        chip_family: chip_family.to_string(),
        memory_bandwidth: memory_bandwidth.to_string(),
        total_memory_gb: total_gb,
        used_memory_gb: used_gb,
        free_memory_gb: free_gb,
        macos_version,
        memory_pressure: pressure,
    })
}

fn sysctl_string(key: &str) -> HerdResult<String> {
    let output = Command::new("sysctl")
        .args(["-n", key])
        .output()
        .map_err(|e| HerdError::System(format!("sysctl {key}: {e}")))?;
    if !output.status.success() {
        return Err(HerdError::System(format!("sysctl {key} failed")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn sw_vers_product_version() -> HerdResult<String> {
    let output = Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .map_err(|e| HerdError::System(format!("sw_vers: {e}")))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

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
