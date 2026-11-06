use serde::Serialize;
#[cfg(not(target_os = "macos"))]
use std::io;
#[cfg(not(target_os = "macos"))]
use std::process::{Command, Output, Stdio};
#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex};
#[cfg(not(target_os = "macos"))]
use std::time::{Duration, Instant};
use sysinfo::System;

#[cfg(target_os = "linux")]
use self::vulkan::{VulkanDevice, VulkanProbe};
use crate::engine::{ActiveEngine, InferenceEngine};
use crate::{HerdError, HerdResult};

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod nvidia;
pub use nvidia::GpuInfo;

#[derive(Debug, Serialize)]
pub struct HardwareInfo {
    /// NVIDIA cards on Windows; empty on other platforms and on CIM fallback.
    pub gpus: Vec<GpuInfo>,
    /// Full CPU / SoC brand string.
    pub cpu_name: String,
    /// Short headline: Apple chip family ("M4 Max") or the CPU name on other platforms.
    pub platform_family: String,
    /// "macOS" or the distro name from /etc/os-release.
    pub os_name: String,
    pub os_version: String,
    pub memory_bandwidth: Option<String>,
    pub gpu_name: Option<String>,
    /// Dedicated VRAM (all NVIDIA cards on Windows; amdgpu on Linux).
    pub gpu_memory_bytes: Option<u64>,
    /// GPU-addressable system memory (amdgpu mem_info_gtt_total).
    pub gpu_gtt_bytes: Option<u64>,
    /// From the GPU's Vulkan deviceType: true for an integrated GPU, false for
    /// a discrete card, None when unknown.
    pub gpu_integrated: Option<bool>,
    /// Unified memory on Apple Silicon. Elsewhere system RAM, plus
    /// `gpu_carveout_gb` when that is set.
    pub total_memory_gb: u64,
    pub used_memory_gb: u64,
    pub free_memory_gb: u64,
    /// RAM the OS sees (MemTotal on Linux).
    pub system_memory_gb: u64,
    /// VRAM carve-out of an integrated GPU, counted in the totals above.
    pub gpu_carveout_gb: Option<u64>,
    /// From system RAM use alone: that is what swapping and the OOM killer act on.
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
    gpus: Vec<GpuInfo>,
    cpu_name: String,
    platform_family: String,
    os_name: String,
    os_version: String,
    memory_bandwidth: Option<String>,
    gpu_name: Option<String>,
    gpu_memory_bytes: Option<u64>,
    /// amdgpu mem_info_vram_used.
    gpu_memory_used_bytes: Option<u64>,
    gpu_gtt_bytes: Option<u64>,
    gpu_integrated: Option<bool>,
}

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    PlatformInfo {
        os: std::env::consts::OS.to_string(),
        engine: ActiveEngine::KIND.to_string(),
    }
}

#[tauri::command]
pub async fn get_hardware_info() -> HerdResult<HardwareInfo> {
    // vulkaninfo (Linux) and sysctl (macOS) block. Tauri runs synchronous
    // commands on the main thread, so this one is async and blocks elsewhere.
    tokio::task::spawn_blocking(hardware_info)
        .await
        .map_err(|e| HerdError::System(format!("hardware detection stopped: {e}")))?
}

/// Blocking: the doctor calls it from its own blocking task.
pub(crate) fn hardware_info() -> HerdResult<HardwareInfo> {
    let mut sys = System::new_all();
    sys.refresh_memory();
    let total_bytes = sys.total_memory();
    let used_bytes = sys.used_memory();

    let details = platform_details(&sys);
    let memory = memory_figures(
        total_bytes,
        used_bytes,
        details.gpu_integrated,
        details.gpu_memory_bytes,
        details.gpu_memory_used_bytes,
    );
    let pressure = classify_pressure(used_bytes, total_bytes);

    Ok(HardwareInfo {
        gpus: details.gpus,
        cpu_name: details.cpu_name,
        platform_family: details.platform_family,
        os_name: details.os_name,
        os_version: details.os_version,
        memory_bandwidth: details.memory_bandwidth,
        gpu_name: details.gpu_name,
        gpu_memory_bytes: details.gpu_memory_bytes,
        gpu_gtt_bytes: details.gpu_gtt_bytes,
        gpu_integrated: details.gpu_integrated,
        total_memory_gb: memory.total_gb,
        used_memory_gb: memory.used_gb,
        free_memory_gb: memory.free_gb,
        system_memory_gb: memory.system_gb,
        gpu_carveout_gb: memory.carveout_gb,
        memory_pressure: pressure,
    })
}

/// Memory as the Dashboard and the doctor count it, in whole GB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MemoryFigures {
    total_gb: u64,
    used_gb: u64,
    free_gb: u64,
    system_gb: u64,
    carveout_gb: Option<u64>,
}

/// System RAM, plus the VRAM carve-out when the GPU is integrated. The BIOS
/// takes the carve-out out of RAM before the OS starts, so MemTotal leaves
/// it out, yet llama.cpp loads models into it. The carve-out's used part
/// counts as used. A discrete card's VRAM, and the VRAM of a GPU whose type
/// is unknown, are not counted.
fn memory_figures(
    ram_total: u64,
    ram_used: u64,
    integrated: Option<bool>,
    vram_total: Option<u64>,
    vram_used: Option<u64>,
) -> MemoryFigures {
    let system_gb = bytes_to_gb(ram_total);
    let carveout = vram_total.filter(|&v| integrated == Some(true) && bytes_to_gb(v) > 0);
    let Some(vram) = carveout else {
        return MemoryFigures {
            total_gb: system_gb,
            used_gb: bytes_to_gb(ram_used),
            free_gb: bytes_to_gb(ram_total.saturating_sub(ram_used)),
            system_gb,
            carveout_gb: None,
        };
    };
    let carveout_gb = bytes_to_gb(vram);
    let total_gb = system_gb + carveout_gb;
    let used = ram_used.saturating_add(vram_used.unwrap_or(0).min(vram));
    let used_gb = bytes_to_gb(used).min(total_gb);
    MemoryFigures {
        total_gb,
        used_gb,
        free_gb: total_gb - used_gb,
        system_gb,
        carveout_gb: Some(carveout_gb),
    }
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
        gpus: Vec::new(),
        cpu_name: chip_name.clone(),
        platform_family: chip_family.to_string(),
        os_name: "macOS".into(),
        os_version: macos_version,
        memory_bandwidth: Some(memory_bandwidth.to_string()),
        gpu_name: Some(format!("{chip_family} GPU")),
        gpu_memory_bytes: None,
        gpu_memory_used_bytes: None,
        gpu_gtt_bytes: None,
        gpu_integrated: None,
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
// Linux: /proc/cpuinfo, /etc/os-release, /sys/class/drm, vulkaninfo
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
        gpus: Vec::new(),
        platform_family: short_cpu_name(&cpu_name),
        cpu_name,
        os_name,
        os_version,
        memory_bandwidth,
        gpu_name: gpu.name,
        gpu_memory_bytes: gpu.vram_bytes,
        gpu_memory_used_bytes: gpu.vram_used_bytes,
        gpu_gtt_bytes: gpu.gtt_bytes,
        gpu_integrated: gpu.integrated,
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
struct DrmGpu {
    name: Option<String>,
    vram_bytes: Option<u64>,
    vram_used_bytes: Option<u64>,
    gtt_bytes: Option<u64>,
    integrated: Option<bool>,
}

/// Pick the DRM card with the most VRAM (amdgpu exposes mem_info_* in sysfs),
/// then find it in vulkaninfo's device list by its PCI ids: that gives its
/// type and, on APUs (no product_name), its name.
#[cfg(target_os = "linux")]
fn read_drm_gpu() -> DrmGpu {
    use std::fs;
    use std::path::PathBuf;

    let read = |p: PathBuf| fs::read_to_string(p).ok();
    let read_u64 = |p: PathBuf| read(p).and_then(|s| s.trim().parse::<u64>().ok());

    let mut best = DrmGpu::default();
    let mut best_device: Option<PathBuf> = None;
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
            if best_device.is_none() || vram.unwrap_or(0) > best.vram_bytes.unwrap_or(0) {
                best.vram_bytes = vram;
                best.vram_used_bytes = read_u64(device.join("mem_info_vram_used"));
                best.gtt_bytes = read_u64(device.join("mem_info_gtt_total"));
                best_device = Some(device);
            }
        }
    }

    let sysfs = |file: &str| best_device.as_ref().and_then(|d| read(d.join(file)));
    let vendor = sysfs("vendor").and_then(|s| vulkan::parse_hex(s.trim()));
    let device_id = sysfs("device").and_then(|s| vulkan::parse_hex(s.trim()));
    let product = sysfs("product_name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    // vulkaninfo only when it can tell something: whether VRAM is a carve-out,
    // or the name of a GPU sysfs does not name.
    let probe = (best.vram_bytes.unwrap_or(0) > 0 || product.is_none()).then(vulkan_probe);
    let devices: &[VulkanDevice] = match probe.as_deref() {
        Some(VulkanProbe::Devices(d)) => d,
        _ => &[],
    };
    let matched = match (vendor, device_id) {
        (Some(v), Some(d)) => vulkan::find_device(devices, v, d),
        _ => None,
    };
    best.integrated = matched.and_then(VulkanDevice::integrated);
    best.name = product
        .or_else(|| matched.map(|d| d.name.clone()).filter(|n| !n.is_empty()))
        .or_else(|| {
            devices
                .iter()
                .find(|d| !d.is_software() && !d.name.is_empty())
                .map(|d| d.name.clone())
        })
        .or_else(|| match vendor {
            Some(0x1002) => Some("AMD GPU".to_string()),
            Some(0x10de) => Some("NVIDIA GPU".to_string()),
            Some(0x8086) => Some("Intel GPU".to_string()),
            _ => None,
        });
    best
}

/// How long vulkaninfo may run before it is killed.
#[cfg(target_os = "linux")]
const VULKANINFO_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a vulkaninfo result is reused; the Dashboard asks on every visit.
#[cfg(target_os = "linux")]
const VULKAN_CACHE_TTL: Duration = Duration::from_secs(60);

#[cfg(target_os = "linux")]
static VULKAN_CACHE: Mutex<Option<(Instant, Arc<VulkanProbe>)>> = Mutex::new(None);

/// `vulkaninfo --summary`, reused for VULKAN_CACHE_TTL. A caller that finds a
/// run in progress waits for its result instead of starting another. Blocking.
#[cfg(target_os = "linux")]
pub(crate) fn vulkan_probe() -> Arc<VulkanProbe> {
    probe_vulkan(VULKAN_CACHE_TTL)
}

/// Run vulkaninfo now and cache the result (the doctor). Blocking.
#[cfg(target_os = "linux")]
pub(crate) fn refresh_vulkan_probe() {
    probe_vulkan(Duration::ZERO);
}

#[cfg(target_os = "linux")]
fn probe_vulkan(max_age: Duration) -> Arc<VulkanProbe> {
    let mut cache = VULKAN_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, probe)) = cache.as_ref() {
        if at.elapsed() < max_age {
            return probe.clone();
        }
    }
    let probe = Arc::new(run_vulkaninfo());
    *cache = Some((Instant::now(), probe.clone()));
    probe
}

#[cfg(target_os = "linux")]
fn run_vulkaninfo() -> VulkanProbe {
    let mut cmd = Command::new("vulkaninfo");
    // Herd starts llama-server with this, so the probe sees the driver it gets.
    cmd.arg("--summary").env("AMD_VULKAN_ICD", "RADV");
    match run_with_timeout(&mut cmd, VULKANINFO_TIMEOUT) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => VulkanProbe::Missing,
        Err(e) => VulkanProbe::Failed(format!("cannot run it: {e}")),
        Ok(None) => VulkanProbe::Failed(format!(
            "it did not finish within {} s",
            VULKANINFO_TIMEOUT.as_secs()
        )),
        Ok(Some(out)) => {
            let devices = vulkan::parse_summary(&String::from_utf8_lossy(&out.stdout));
            if devices.is_empty() && !out.status.success() {
                VulkanProbe::Failed(
                    first_line(&out.stderr).unwrap_or_else(|| out.status.to_string()),
                )
            } else {
                VulkanProbe::Devices(devices)
            }
        }
    }
}

/// `vulkaninfo --summary` parsing, free of I/O so it is tested on every platform.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) mod vulkan {
    /// One device block (GPU0:, GPU1:, …) of `vulkaninfo --summary`.
    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    pub struct VulkanDevice {
        pub vendor_id: Option<u32>,
        pub device_id: Option<u32>,
        /// e.g. PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU
        pub device_type: String,
        pub name: String,
        /// e.g. radv
        pub driver_name: String,
    }

    impl VulkanDevice {
        /// A CPU implementation such as llvmpipe rather than a GPU.
        pub fn is_software(&self) -> bool {
            self.device_type == "PHYSICAL_DEVICE_TYPE_CPU"
                || self.name.to_ascii_lowercase().contains("llvmpipe")
        }

        /// true for an integrated GPU, false for a discrete one, None for any other type.
        pub fn integrated(&self) -> Option<bool> {
            match self.device_type.as_str() {
                "PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU" => Some(true),
                "PHYSICAL_DEVICE_TYPE_DISCRETE_GPU" => Some(false),
                _ => None,
            }
        }
    }

    /// What one vulkaninfo run gave.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum VulkanProbe {
        /// vulkaninfo is not installed (Fedora: vulkan-tools).
        Missing,
        /// It failed or timed out, and why.
        Failed(String),
        Devices(Vec<VulkanDevice>),
    }

    /// The device blocks of `vulkaninfo --summary` text: a "GPU<n>:" line,
    /// then indented "key = value" lines (vulkaninfo.cpp DumpSummaryGPU).
    pub fn parse_summary(text: &str) -> Vec<VulkanDevice> {
        let mut devices: Vec<VulkanDevice> = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            let gpu_header = line
                .strip_prefix("GPU")
                .and_then(|n| n.strip_suffix(':'))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
            if gpu_header {
                devices.push(VulkanDevice::default());
                continue;
            }
            let (Some(device), Some((key, value))) = (devices.last_mut(), line.split_once('='))
            else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "vendorID" => device.vendor_id = parse_hex(value),
                "deviceID" => device.device_id = parse_hex(value),
                "deviceType" => device.device_type = value.to_string(),
                "deviceName" => device.name = value.to_string(),
                "driverName" => device.driver_name = value.to_string(),
                _ => {}
            }
        }
        devices
    }

    /// "0x1002" (vulkaninfo, sysfs) → 0x1002.
    pub fn parse_hex(s: &str) -> Option<u32> {
        let digits = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
        u32::from_str_radix(digits, 16).ok()
    }

    /// The device with these PCI ids.
    pub fn find_device(
        devices: &[VulkanDevice],
        vendor: u32,
        device: u32,
    ) -> Option<&VulkanDevice> {
        devices
            .iter()
            .find(|d| d.vendor_id == Some(vendor) && d.device_id == Some(device))
    }
}

// ========================================================================
// Helper commands (llama.cpp platforms)
// ========================================================================

/// Run a helper command with stdin closed and its output captured. It is
/// killed once `timeout` passes, which gives Ok(None). Blocking.
#[cfg(not(target_os = "macos"))]
pub(crate) fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> io::Result<Option<Output>> {
    use std::io::Read;

    crate::process::hide_console(cmd);

    // Both pipes are read while waiting, so a chatty child cannot fill one and stall.
    fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    }

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
    };
    Ok(Some(Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    }))
}

/// The first non-empty line of a command's output.
#[cfg(target_os = "linux")]
pub(crate) fn first_line(bytes: &[u8]) -> Option<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(String::from)
}

// ========================================================================
// Windows: sysinfo + NVIDIA, with names-only CIM fallback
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
    #[allow(unused_mut)]
    let mut details = PlatformDetails {
        gpus: Vec::new(),
        platform_family: short_cpu_name(&cpu_name),
        cpu_name,
        os_name: System::name().unwrap_or_else(|| std::env::consts::OS.to_string()),
        os_version: System::os_version().unwrap_or_else(|| "Unknown".into()),
        memory_bandwidth: None,
        gpu_name: None,
        gpu_memory_bytes: None,
        gpu_memory_used_bytes: None,
        gpu_gtt_bytes: None,
        gpu_integrated: None,
    };
    #[cfg(windows)]
    {
        let probe = nvidia::cached(false);
        details.gpu_name = probe.gpu_name();
        details.gpu_memory_bytes = probe.memory_total_bytes();
        details.gpu_integrated = (!probe.gpus.is_empty()).then_some(false);
        details.gpus = probe.gpus.clone();
    }
    details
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

/// Dashboard headline from a CPU brand string: "AMD RYZEN AI MAX+ 395 w/ Radeon 8060S"
/// becomes "Ryzen AI MAX+ 395". Drops the integrated-graphics suffix, the vendor,
/// (R)/(TM) marks, "N-Core Processor" and "CPU @ clock", and title-cases shouted words.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn short_cpu_name(brand: &str) -> String {
    let mut base = brand;
    for sep in [" w/ ", " with "] {
        if let Some(i) = base.find(sep) {
            base = &base[..i];
        }
    }
    let mut cleaned = base.replace("(R)", "").replace("(TM)", "").replace("(tm)", "");
    if let Some(i) = cleaned.find(" CPU @") {
        cleaned.truncate(i);
    }
    let mut words: Vec<&str> = cleaned
        .split_whitespace()
        .filter(|w| !w.ends_with("-Core") && *w != "Processor" && *w != "CPU")
        .collect();
    if words.len() > 1 {
        words.retain(|w| !matches!(*w, "AMD" | "Intel"));
    }
    let short = words
        .iter()
        .map(|w| {
            if w.len() > 3 && w.chars().all(|c| c.is_ascii_uppercase()) {
                let mut t = w[..1].to_string();
                t.push_str(&w[1..].to_ascii_lowercase());
                t
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if short.is_empty() {
        brand.trim().to_string()
    } else {
        short
    }
}

fn bytes_to_gb(bytes: u64) -> u64 {
    bytes / 1024 / 1024 / 1024
}

#[cfg(test)]
mod tests {
    use super::vulkan::{find_device, parse_hex, parse_summary, VulkanDevice};
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn short_cpu_name_trims_brand_strings() {
        assert_eq!(
            short_cpu_name("AMD RYZEN AI MAX+ 395 w/ Radeon 8060S"),
            "Ryzen AI MAX+ 395"
        );
        assert_eq!(
            short_cpu_name("AMD Ryzen 9 7950X 16-Core Processor"),
            "Ryzen 9 7950X"
        );
        assert_eq!(
            short_cpu_name("AMD Ryzen 7 7840U w/ Radeon 780M Graphics"),
            "Ryzen 7 7840U"
        );
        assert_eq!(
            short_cpu_name("12th Gen Intel(R) Core(TM) i7-12700H"),
            "12th Gen Core i7-12700H"
        );
        assert_eq!(
            short_cpu_name("Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz"),
            "Xeon E5-2680 v4 @ 2.40GHz"
        );
        assert_eq!(short_cpu_name("Unknown CPU"), "Unknown");
        assert_eq!(short_cpu_name(""), "");
    }

    #[test]
    fn integrated_gpu_adds_its_carveout() {
        // Strix Halo with a 96 GB BIOS carve-out: Linux sees about 31 GB.
        let ram_total = 31 * GIB + 600 * 1024 * 1024;
        let m = memory_figures(
            ram_total,
            6 * GIB,
            Some(true),
            Some(96 * GIB),
            Some(60 * GIB),
        );
        assert_eq!(
            m,
            MemoryFigures {
                total_gb: 127,
                used_gb: 66,
                free_gb: 61,
                system_gb: 31,
                carveout_gb: Some(96),
            }
        );
        // An unreadable mem_info_vram_used counts none of it as used.
        let m = memory_figures(ram_total, 6 * GIB, Some(true), Some(96 * GIB), None);
        assert_eq!((m.total_gb, m.used_gb, m.free_gb), (127, 6, 121));
        // A bogus used figure cannot exceed the carve-out.
        let m = memory_figures(
            ram_total,
            6 * GIB,
            Some(true),
            Some(96 * GIB),
            Some(500 * GIB),
        );
        assert_eq!((m.used_gb, m.free_gb), (102, 25));
    }

    #[test]
    fn discrete_unknown_or_tiny_vram_keeps_system_ram() {
        let system_only = MemoryFigures {
            total_gb: 64,
            used_gb: 10,
            free_gb: 53,
            system_gb: 64,
            carveout_gb: None,
        };
        let (total, used) = (64 * GIB, 10 * GIB + GIB / 2);
        // A discrete card's VRAM is not system memory.
        assert_eq!(
            memory_figures(total, used, Some(false), Some(24 * GIB), Some(GIB)),
            system_only
        );
        // Unknown GPU type (no vulkaninfo): no carve-out.
        assert_eq!(
            memory_figures(total, used, None, Some(24 * GIB), Some(GIB)),
            system_only
        );
        // No VRAM figure, or a carve-out under 1 GB (512 MB BIOS default).
        assert_eq!(
            memory_figures(total, used, Some(true), None, None),
            system_only
        );
        assert_eq!(
            memory_figures(total, used, Some(true), Some(GIB / 2), Some(0)),
            system_only
        );
        // macOS and other platforms pass no GPU data.
        assert_eq!(memory_figures(total, used, None, None, None), system_only);
    }

    const STRIX_HALO_SUMMARY: &str = "==========
VULKANINFO
==========

Vulkan Instance Version: 1.4.313


Instance Extensions: count = 24
-------------------------------
VK_EXT_acquire_drm_display             : extension revision 1
VK_KHR_surface                         : extension revision 25

Instance Layers: count = 1
--------------------------
VK_LAYER_MESA_device_select Linux device selection layer 1.4.303  version 1

Devices:
========
GPU0:
\tapiVersion         = 1.4.311
\tdriverVersion      = 25.2.7
\tvendorID           = 0x1002
\tdeviceID           = 0x1586
\tdeviceType         = PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU
\tdeviceName         = AMD Radeon 8060S Graphics (RADV GFX1151)
\tdriverID           = DRIVER_ID_MESA_RADV
\tdriverName         = radv
\tdriverInfo         = Mesa 25.2.7
\tconformanceVersion = 1.4.0.0
GPU1:
\tapiVersion         = 1.4.311
\tvendorID           = 0x10005
\tdeviceID           = 0x0000
\tdeviceType         = PHYSICAL_DEVICE_TYPE_CPU
\tdeviceName         = llvmpipe (LLVM 20.1.8, 256 bits)
\tdriverName         = llvmpipe
";

    #[test]
    fn summary_devices_are_parsed() {
        let devices = parse_summary(STRIX_HALO_SUMMARY);
        assert_eq!(
            devices,
            [
                VulkanDevice {
                    vendor_id: Some(0x1002),
                    device_id: Some(0x1586),
                    device_type: "PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU".into(),
                    name: "AMD Radeon 8060S Graphics (RADV GFX1151)".into(),
                    driver_name: "radv".into(),
                },
                VulkanDevice {
                    vendor_id: Some(0x10005),
                    device_id: Some(0),
                    device_type: "PHYSICAL_DEVICE_TYPE_CPU".into(),
                    name: "llvmpipe (LLVM 20.1.8, 256 bits)".into(),
                    driver_name: "llvmpipe".into(),
                },
            ]
        );
        assert!(!devices[0].is_software() && devices[1].is_software());
        assert_eq!(devices[0].integrated(), Some(true));
        assert_eq!(devices[1].integrated(), None);
        assert!(parse_summary("").is_empty());
        assert!(
            parse_summary("ERROR: [Loader Message] Code 0 : vkCreateInstance failed").is_empty()
        );
    }

    #[test]
    fn sysfs_ids_find_the_vulkan_device() {
        let devices = parse_summary(STRIX_HALO_SUMMARY);
        // sysfs writes "0x1002\n"; the caller trims it.
        assert_eq!(parse_hex("0x1002"), Some(0x1002));
        assert_eq!(parse_hex("0X1586"), Some(0x1586));
        assert_eq!(parse_hex("1002"), None);
        assert_eq!(parse_hex("0xzz"), None);
        let found = find_device(&devices, 0x1002, 0x1586).unwrap();
        assert_eq!(found.integrated(), Some(true));
        // A card vulkaninfo does not list stays unknown.
        assert!(find_device(&devices, 0x1002, 0x744c).is_none());
        let discrete = VulkanDevice {
            device_type: "PHYSICAL_DEVICE_TYPE_DISCRETE_GPU".into(),
            ..VulkanDevice::default()
        };
        assert_eq!(discrete.integrated(), Some(false));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn helper_commands_are_captured_and_timed_out() {
        let _forking = crate::commands::server::FORKS.blocking_read();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo out; echo err >&2"]);
        let out = run_with_timeout(&mut cmd, Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"out\n");
        assert_eq!(first_line(&out.stderr).as_deref(), Some("err"));

        let started = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "exec sleep 30"]);
        assert!(run_with_timeout(&mut cmd, Duration::from_millis(300))
            .unwrap()
            .is_none());
        assert!(started.elapsed() < Duration::from_secs(10));

        let mut cmd = Command::new("herd-test-no-such-binary");
        let err = run_with_timeout(&mut cmd, Duration::from_secs(1)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }
}
