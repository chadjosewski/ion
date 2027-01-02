use serde::Serialize;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io;
use std::process::{Child, Command, Output, Stdio};
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

#[cfg(target_os = "linux")]
use self::vulkan::VulkanProbe;
use crate::engine::{ActiveEngine, InferenceEngine};
use crate::{IonError, IonResult};

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod nvidia;
pub use nvidia::GpuInfo;

#[derive(Debug, Serialize)]
pub struct HardwareInfo {
    /// NVIDIA cards as nvidia-smi reports them, in its order, then on Linux the other DRM cards.
    /// `index` is nvidia-smi's number or the DRM card's. Empty on macOS (unified Apple memory)
    /// and for Windows' names-only fallback.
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
    /// Dedicated VRAM: all NVIDIA cards, or on Linux the primary DRM GPU when one reports its own.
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
    /// Linux: a GPU ion does not support; None elsewhere.
    pub gpu_notice: Option<String>,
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
    gpu_notice: Option<String>,
}

pub fn get_platform_info() -> PlatformInfo {
    PlatformInfo {
        os: std::env::consts::OS.to_string(),
        engine: ActiveEngine::KIND.to_string(),
    }
}

pub async fn get_hardware_info() -> IonResult<HardwareInfo> {
    // vulkaninfo (Linux) and sysctl (macOS) block. Tauri runs synchronous
    // commands on the main thread, so this one is async and blocks elsewhere.
    tokio::task::spawn_blocking(hardware_info)
        .await
        .map_err(|e| {
            IonError::internal(format!(
                "Hardware detection stopped: {e}. Run Doctor again or restart ion."
            ))
        })?
}

/// Blocking: the doctor calls it from its own blocking task.
pub(crate) fn hardware_info() -> IonResult<HardwareInfo> {
    let sys = memory_and_cpu();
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
        gpu_notice: details.gpu_notice,
    })
}

/// This computer's RAM and processors, and nothing about the programs that
/// run on it: Home asks again every few seconds.
fn memory_and_cpu() -> System {
    // The processors' names come with any CPU refresh; their load and clock
    // speed are not used.
    System::new_with_specifics(
        RefreshKind::new()
            .with_memory(MemoryRefreshKind::new().with_ram())
            .with_cpu(CpuRefreshKind::new()),
    )
}

/// Memory as Home and Doctor count it, in whole GB.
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
        gpu_notice: None,
    }
}

#[cfg(target_os = "macos")]
fn sysctl_string(key: &str) -> Option<String> {
    let mut command = Command::new("/usr/sbin/sysctl");
    command.args(["-n", key]);
    let output = run_with_timeout(&mut command, Duration::from_secs(5)).ok()??;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
fn sw_vers_product_version() -> Option<String> {
    let mut command = Command::new("/usr/bin/sw_vers");
    command.arg("-productVersion");
    let output = run_with_timeout(&mut command, Duration::from_secs(5)).ok()??;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(target_os = "macos")]
fn classify_chip(brand: &str) -> (&'static str, &'static str) {
    match brand {
        s if s.contains("M4 Ultra") => ("M4 Ultra", "~800 GB/s"),
        s if s.contains("M4 Max") => ("M4 Max", "~546 GB/s"),
        s if s.contains("M4 Pro") => ("M4 Pro", "~273 GB/s"),
        s if s.contains("M4") => ("M4", "~120 GB/s"),
        s if s.contains("M3 Ultra") => ("M3 Ultra", "~800 GB/s"),
        s if s.contains("M3 Max") => ("M3 Max", "~400 GB/s"),
        s if s.contains("M3 Pro") => ("M3 Pro", "~150 GB/s"),
        s if s.contains("M3") => ("M3", "~100 GB/s"),
        s if s.contains("M2 Ultra") => ("M2 Ultra", "~800 GB/s"),
        s if s.contains("M2 Max") => ("M2 Max", "~400 GB/s"),
        s if s.contains("M2 Pro") => ("M2 Pro", "~200 GB/s"),
        s if s.contains("M2") => ("M2", "~100 GB/s"),
        s if s.contains("M1 Ultra") => ("M1 Ultra", "~800 GB/s"),
        s if s.contains("M1 Max") => ("M1 Max", "~400 GB/s"),
        s if s.contains("M1 Pro") => ("M1 Pro", "~200 GB/s"),
        s if s.contains("M1") => ("M1", "~68 GB/s"),
        _ => ("Apple Silicon", "Unknown"),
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
    let detected = read_drm_gpus();
    let nvidia = nvidia::cached(false);
    let gpus = linux_inventory(&detected, &nvidia.gpus);
    let gpu = linux_gpu_memory(&detected, &nvidia);
    let probe = vulkan_probe();
    let devices = match probe.as_ref() {
        VulkanProbe::Devices(devices) => devices.as_slice(),
        _ => &[],
    };
    let gpu_name = gpu_summary(&gpus).or_else(|| {
        devices
            .iter()
            .find(|device| !device.is_software() && !device.name.is_empty())
            .map(|device| device.name.clone())
    });
    let vendors = linux_vendors(&detected, &nvidia.gpus);
    let gpu_notice = linux_gpu_notice(&vendors, devices).map(str::to_owned);

    // Strix Halo (Ryzen AI Max) is the unified-memory part ion targets on Linux.
    let memory_bandwidth = if cpu_name.to_ascii_uppercase().contains("RYZEN AI MAX") {
        Some("~256 GB/s".to_string())
    } else {
        None
    };

    PlatformDetails {
        gpus,
        platform_family: short_cpu_name(&cpu_name),
        cpu_name,
        os_name,
        os_version,
        memory_bandwidth,
        gpu_name,
        gpu_memory_bytes: gpu.vram_bytes,
        gpu_memory_used_bytes: gpu.vram_used_bytes,
        gpu_gtt_bytes: gpu.gtt_bytes,
        gpu_integrated: gpu.integrated,
        gpu_notice,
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

/// NVIDIA's PCI vendor id.
#[cfg(any(target_os = "linux", test))]
const NVIDIA_VENDOR: u32 = 0x10de;

#[cfg(any(target_os = "linux", test))]
#[derive(Clone, Default)]
struct DrmGpu {
    index: u32,
    /// The PCI vendor id: 0x1002 AMD, 0x10de NVIDIA, 0x8086 Intel.
    vendor: u32,
    pci_bus_id: String,
    name: Option<String>,
    vram_bytes: Option<u64>,
    vram_used_bytes: Option<u64>,
    // Read only by the Linux hardware report; tests build it everywhere.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    gtt_bytes: Option<u64>,
    integrated: Option<bool>,
}

#[cfg(any(target_os = "linux", test))]
impl DrmGpu {
    fn inventory_entry(&self) -> GpuInfo {
        GpuInfo {
            index: self.index,
            name: self.name.clone().unwrap_or_else(|| "Unknown GPU".into()),
            // DRM does not supply these NVIDIA-specific values. Empty means
            // unavailable; never manufacture a UUID, CUDA capability or version.
            uuid: String::new(),
            pci_bus_id: self.pci_bus_id.clone(),
            driver_version: String::new(),
            memory_total_bytes: self.vram_bytes,
            memory_used_bytes: self.vram_used_bytes,
            memory_free_bytes: None,
            compute_capability: None,
        }
    }
}

/// Keep the existing primary-GPU memory contract for the totals. Prefer a
/// positively identified APU carve-out over discrete VRAM; other cards are
/// listed separately and never added to system RAM.
#[cfg(any(target_os = "linux", test))]
fn primary_drm_gpu(gpus: &[DrmGpu]) -> Option<&DrmGpu> {
    gpus.iter().max_by_key(|gpu| {
        (
            gpu.integrated == Some(true) && gpu.vram_bytes.unwrap_or(0) > 0,
            gpu.vram_bytes.unwrap_or(0),
        )
    })
}

/// Every card once: nvidia-smi's rows first, which carry memory, driver and capability, then the
/// DRM cards it does not list. The two are matched by PCI address. An NVIDIA card whose driver
/// does not answer stays listed by its DRM entry.
#[cfg(any(target_os = "linux", test))]
fn linux_inventory(detected: &[DrmGpu], nvidia: &[GpuInfo]) -> Vec<GpuInfo> {
    let known: Vec<_> = nvidia
        .iter()
        .filter_map(|gpu| nvidia::pci_address(&gpu.pci_bus_id))
        .collect();
    let others = detected.iter().filter(|gpu| {
        nvidia::pci_address(&gpu.pci_bus_id).is_none_or(|address| !known.contains(&address))
    });
    nvidia
        .iter()
        .cloned()
        .chain(others.map(DrmGpu::inventory_entry))
        .collect()
}

/// The PCI vendors of all cards. WSL2 has no DRM card for an NVIDIA GPU; nvidia-smi alone
/// names it there.
#[cfg(any(target_os = "linux", test))]
fn linux_vendors(detected: &[DrmGpu], nvidia: &[GpuInfo]) -> Vec<u32> {
    let listed = detected.iter().map(|gpu| gpu.vendor);
    listed
        .chain((!nvidia.is_empty()).then_some(NVIDIA_VENDOR))
        .collect()
}

/// The GPU whose memory the report's totals give: the primary DRM card when a card's driver
/// reports its memory there (amdgpu), else the NVIDIA cards together, whose memory is not taken
/// for a part of RAM.
#[cfg(any(target_os = "linux", test))]
fn linux_gpu_memory(detected: &[DrmGpu], nvidia: &nvidia::NvidiaProbe) -> DrmGpu {
    let primary = primary_drm_gpu(detected).cloned().unwrap_or_default();
    if primary.vram_bytes.is_some() || nvidia.gpus.is_empty() {
        return primary;
    }
    DrmGpu {
        vendor: NVIDIA_VENDOR,
        vram_bytes: nvidia.memory_total_bytes(),
        integrated: Some(false),
        ..DrmGpu::default()
    }
}

/// The cards' names, equal ones counted: "2 × NVIDIA GeForce RTX 5070 Ti + Intel GPU".
#[cfg(any(target_os = "linux", test))]
fn gpu_summary(gpus: &[GpuInfo]) -> Option<String> {
    let mut names: Vec<(&str, usize)> = Vec::new();
    for gpu in gpus {
        match names.iter_mut().find(|(name, _)| *name == gpu.name) {
            Some((_, count)) => *count += 1,
            None => names.push((&gpu.name, 1)),
        }
    }
    let parts: Vec<String> = names
        .into_iter()
        .map(|(name, count)| match count {
            1 => name.to_owned(),
            _ => format!("{count} × {name}"),
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(" + "))
}

/// What the status bar and Doctor say on a Linux host whose GPUs ion does not support.
#[cfg(any(target_os = "linux", test))]
pub(crate) const LINUX_NVIDIA_NOTICE: &str =
    "NVIDIA GPUs are not supported on Linux yet; ion for Linux supports AMD GPUs";

/// The notice for a host with an NVIDIA GPU and no AMD GPU, from the DRM cards' PCI vendor ids
/// and the Vulkan devices; software devices such as llvmpipe do not count. The one place that
/// decides it, so it is retired with one change when Linux supports NVIDIA.
#[cfg(any(target_os = "linux", test))]
fn linux_gpu_notice(drm_vendors: &[u32], vulkan: &[vulkan::VulkanDevice]) -> Option<&'static str> {
    const AMD: u32 = 0x1002;
    let vendors: Vec<u32> = drm_vendors
        .iter()
        .copied()
        .chain(
            vulkan
                .iter()
                .filter(|device| !device.is_software())
                .filter_map(|device| device.vendor_id),
        )
        .collect();
    (vendors.contains(&NVIDIA_VENDOR) && !vendors.contains(&AMD)).then_some(LINUX_NVIDIA_NOTICE)
}

/// Read every DRM card once. Connector and render-node entries are not GPUs,
/// nor are cards without a PCI vendor id (DisplayLink's evdi, simpledrm).
/// Canonical device paths identify duplicates; Vulkan adds names/type only
/// when the device's PCI ids match rather than assigning another GPU's name.
#[cfg(target_os = "linux")]
fn read_drm_gpus() -> Vec<DrmGpu> {
    let probe = vulkan_probe();
    let devices = match probe.as_ref() {
        VulkanProbe::Devices(devices) => devices.as_slice(),
        _ => &[],
    };
    read_drm_gpus_at(std::path::Path::new("/sys/class/drm"), devices)
}

#[cfg(any(target_os = "linux", test))]
fn read_drm_gpus_at(root: &std::path::Path, devices: &[vulkan::VulkanDevice]) -> Vec<DrmGpu> {
    use std::fs;
    use std::path::PathBuf;

    let read = |p: PathBuf| fs::read_to_string(p).ok();
    let read_u64 = |p: PathBuf| read(p).and_then(|s| s.trim().parse::<u64>().ok());
    let mut cards: Vec<(u32, PathBuf)> = fs::read_dir(root)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let index = name.to_str()?.strip_prefix("card")?;
            if index.is_empty() || !index.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            Some((index.parse().ok()?, entry.path().join("device")))
        })
        .collect();
    cards.sort_by_key(|(index, _)| *index);
    let mut seen = BTreeSet::new();
    cards
        .into_iter()
        .filter_map(|(index, device)| {
            let device = fs::canonicalize(device).ok()?;
            if !device.is_dir() || !seen.insert(device.clone()) {
                return None;
            }
            // A real GPU is a PCI device with a vendor id. Virtual display cards
            // (DisplayLink's evdi, simpledrm) are platform devices without one.
            let vendor = read(device.join("vendor")).and_then(|s| vulkan::parse_hex(s.trim()))?;
            let device_id = read(device.join("device")).and_then(|s| vulkan::parse_hex(s.trim()));
            let matched = device_id.and_then(|d| vulkan::find_device(devices, vendor, d));
            let name = read(device.join("product_name"))
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .or_else(|| matched.map(|d| d.name.clone()).filter(|n| !n.is_empty()))
                .unwrap_or_else(|| match vendor {
                    0x1002 => "AMD GPU".into(),
                    0x10de => "NVIDIA GPU".into(),
                    0x8086 => "Intel GPU".into(),
                    _ => "Unknown GPU".into(),
                });
            Some(DrmGpu {
                index,
                vendor,
                pci_bus_id: device
                    .file_name()
                    .and_then(|n| n.to_str())
                    .filter(|n| n.contains(':'))
                    .unwrap_or_default()
                    .to_owned(),
                name: Some(name),
                vram_bytes: read_u64(device.join("mem_info_vram_total")),
                vram_used_bytes: read_u64(device.join("mem_info_vram_used")),
                gtt_bytes: read_u64(device.join("mem_info_gtt_total")),
                integrated: matched.and_then(vulkan::VulkanDevice::integrated),
            })
        })
        .collect()
}

/// How long vulkaninfo may run before it is killed.
#[cfg(target_os = "linux")]
const VULKANINFO_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a vulkaninfo result is reused; Home's hardware line asks every few seconds.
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
    // ion starts llama-server with this, so the probe sees the driver it gets.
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
        devices.iter().find(|d| {
            !d.is_software() && d.vendor_id == Some(vendor) && d.device_id == Some(device)
        })
    }
}

// ========================================================================
// Bounded diagnostic helper commands
// ========================================================================

/// Helper programs that did not end when they were killed. Linux keeps a process that waits for a
/// broken driver (nvidia-smi, vulkaninfo) until the driver answers, which may be never.
static STUCK: Mutex<BTreeSet<OsString>> = Mutex::new(BTreeSet::new());

/// How long a killed helper may take to end before the caller goes on without it.
const KILL_GRACE: Duration = Duration::from_secs(2);

/// Wait for a killed helper, but no longer than `grace`. After that a thread of its own waits for
/// it, and `run_with_timeout` does not start the program again until it has ended.
fn reap(mut child: Child, program: OsString, grace: Duration) {
    let deadline = Instant::now() + grace;
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let stuck = || STUCK.lock().unwrap_or_else(|error| error.into_inner());
        stuck().insert(program.clone());
        std::thread::spawn(move || {
            let _ = child.wait();
            stuck().remove(&program);
        });
        return;
    }
}

/// Run a helper command with stdin closed and its output captured. It is
/// killed once `timeout` passes, which gives Ok(None), as does a program whose
/// last run is still stuck. Blocking.
pub(crate) fn run_with_timeout(cmd: &mut Command, timeout: Duration) -> io::Result<Option<Output>> {
    run_killed_by(cmd, timeout, KILL_GRACE, |child| {
        let _ = child.kill();
    })
}

/// `run_with_timeout` with its way to kill the helper and the time the helper then gets to end,
/// so that a test can have one that no kill ends.
fn run_killed_by(
    cmd: &mut Command,
    timeout: Duration,
    grace: Duration,
    kill: impl Fn(&mut Child),
) -> io::Result<Option<Output>> {
    use std::io::Read;

    let program = cmd.get_program().to_owned();
    if STUCK
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .contains(&program)
    {
        return Ok(None);
    }
    crate::process::hide_console(cmd);

    // Both pipes are read while waiting, so a chatty child cannot fill one and stall.
    fn drain(pipe: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<Vec<u8>> {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = send.send(bytes);
        });
        receive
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
                kill(&mut child);
                reap(child, program, grace);
                return Ok(None);
            }
            Err(e) => {
                kill(&mut child);
                reap(child, program, grace);
                return Err(e);
            }
        }
    };
    // A descendant can inherit a pipe after the helper itself exits. Joining
    // the reader would lose the deadline; receive only within the same budget.
    let Some(stdout) = stdout
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
    else {
        return Ok(None);
    };
    let Some(stderr) = stderr
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .ok()
    else {
        return Ok(None);
    };
    Ok(Some(Output {
        status,
        stdout,
        stderr,
    }))
}

/// The first non-empty line of a command's output.
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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
        gpu_notice: None,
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

/// The CPU name Doctor shows, from a CPU brand string: "AMD RYZEN AI MAX+ 395 w/ Radeon 8060S"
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
    let mut cleaned = base
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "");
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
    fn the_hardware_reading_has_ram_and_processors_and_no_programs() {
        let sys = memory_and_cpu();
        assert!(
            sys.processes().is_empty(),
            "no running program is looked at"
        );
        assert!(sys.used_memory() > 0 && sys.used_memory() <= sys.total_memory());

        // What a reading of everything says of the same computer.
        let all = System::new_all();
        let processors = |sys: &System| -> Vec<String> {
            let brand = |cpu: &sysinfo::Cpu| cpu.brand().to_owned();
            sys.cpus().iter().map(brand).collect()
        };
        assert_eq!(sys.total_memory(), all.total_memory());
        assert_eq!(processors(&sys), processors(&all));
        assert!(!processors(&sys).is_empty());
    }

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

    #[test]
    fn drm_inventory_lists_each_card_without_connector_or_foreign_name_matches() {
        use crate::commands::models::test_dirs::TempDir;
        use std::fs;
        let root = TempDir::new("drm-inventory");
        for (card, vendor, device, vram) in [
            ("card2", "0x1002", "0x1586", 4 * GIB),
            ("card10", "0x10de", "0x1234", 24 * GIB),
            ("card2-DP-1", "0x1002", "0x1586", 80 * GIB),
            ("renderD128", "0x1002", "0x1586", 80 * GIB),
        ] {
            let device_path = root.path().join(card).join("device");
            fs::create_dir_all(&device_path).unwrap();
            fs::write(device_path.join("vendor"), vendor).unwrap();
            fs::write(device_path.join("device"), device).unwrap();
            fs::write(device_path.join("mem_info_vram_total"), vram.to_string()).unwrap();
            fs::write(device_path.join("mem_info_vram_used"), GIB.to_string()).unwrap();
        }
        let gpus = read_drm_gpus_at(root.path(), &parse_summary(STRIX_HALO_SUMMARY));
        assert_eq!(
            gpus.iter().map(|gpu| gpu.index).collect::<Vec<_>>(),
            [2, 10]
        );
        assert!(gpus[0].name.as_deref().unwrap().contains("8060S"));
        assert_eq!(gpus[1].name.as_deref(), Some("NVIDIA GPU"));
        assert_eq!(gpus[1].integrated, None);
        assert_eq!(gpus[1].inventory_entry().compute_capability, None);
        assert!(gpus[1].inventory_entry().uuid.is_empty());
        // Listing a larger card must not add its discrete/unknown VRAM to RAM.
        let primary = primary_drm_gpu(&gpus).unwrap();
        assert_eq!(primary.index, 2);
        let figures = memory_figures(
            28 * GIB,
            3 * GIB,
            primary.integrated,
            primary.vram_bytes,
            primary.vram_used_bytes,
        );
        assert_eq!((figures.total_gb, figures.used_gb), (32, 4));
        let listed = linux_inventory(&gpus, &[]);
        assert!(gpu_summary(&listed).unwrap().contains("NVIDIA GPU"));
        // Each card keeps its PCI vendor; with an AMD card present there is no notice.
        assert_eq!(
            gpus.iter().map(|gpu| gpu.vendor).collect::<Vec<_>>(),
            [0x1002, 0x10de]
        );
        let vendors: Vec<u32> = gpus.iter().map(|gpu| gpu.vendor).collect();
        assert_eq!(linux_gpu_notice(&vendors, &[]), None);
        assert_eq!(
            linux_gpu_notice(&vendors[1..], &[]),
            Some(LINUX_NVIDIA_NOTICE)
        );
    }

    fn drm(index: u32, vendor: u32, address: &str, name: &str) -> DrmGpu {
        DrmGpu {
            index,
            vendor,
            pci_bus_id: address.into(),
            name: Some(name.into()),
            ..DrmGpu::default()
        }
    }

    fn two_nvidia_cards() -> nvidia::NvidiaProbe {
        let text = "0, NVIDIA GeForce RTX 5070 Ti, GPU-a, 00000000:02:00.0, 621.47, 16303, 0, 12.0, 15995\n\
                    1, NVIDIA GeForce RTX 5070 Ti, GPU-b, 00000000:04:00.0, 621.47, 16303, 3609, 12.0, 12387\n";
        nvidia::NvidiaProbe {
            gpus: nvidia::parse_csv(text).unwrap(),
            ..Default::default()
        }
    }

    #[test]
    fn linux_lists_an_nvidia_card_once_with_nvidia_smis_figures() {
        let probe = two_nvidia_cards();
        // The kernel numbers the cards another way round than nvidia-smi.
        let detected = [
            drm(0, 0x8086, "0000:00:02.0", "Intel GPU"),
            drm(1, 0x10de, "0000:04:00.0", "NVIDIA GPU"),
            drm(2, 0x10de, "0000:02:00.0", "NVIDIA GPU"),
        ];
        let gpus = linux_inventory(&detected, &probe.gpus);
        assert_eq!(gpus[..2], probe.gpus[..]);
        assert_eq!(gpus.len(), 3);
        assert_eq!(gpus[2].name, "Intel GPU");
        assert_eq!(
            gpu_summary(&gpus).unwrap(),
            "2 × NVIDIA GeForce RTX 5070 Ti + Intel GPU"
        );
        // WSL2 has no DRM card at all.
        assert_eq!(linux_inventory(&[], &probe.gpus), probe.gpus);
        assert_eq!(linux_vendors(&[], &probe.gpus), [0x10de]);
        assert_eq!(linux_vendors(&detected[..1], &[]), [0x8086]);
        // A card whose driver does not answer keeps its name from the kernel's list.
        let gpus = linux_inventory(&detected, &probe.gpus[..1]);
        assert_eq!(
            gpus.iter().map(|gpu| gpu.name.as_str()).collect::<Vec<_>>(),
            ["NVIDIA GeForce RTX 5070 Ti", "Intel GPU", "NVIDIA GPU"]
        );
        // Without a PCI address nothing is taken for the same card.
        let unplaced = [drm(0, 0x1002, "", "AMD GPU")];
        assert_eq!(linux_inventory(&unplaced, &probe.gpus).len(), 3);
    }

    #[test]
    fn linux_counts_nvidia_memory_as_graphics_memory_and_never_as_ram() {
        let probe = two_nvidia_cards();
        let ram = |gpu: &DrmGpu| {
            memory_figures(
                64 * GIB,
                8 * GIB,
                gpu.integrated,
                gpu.vram_bytes,
                gpu.vram_used_bytes,
            )
        };
        let mut intel = drm(0, 0x8086, "0000:00:02.0", "Intel GPU");
        intel.integrated = Some(true);
        let gpu = linux_gpu_memory(&[intel], &probe);
        assert_eq!(gpu.vram_bytes, Some(2 * 16303 * 1024 * 1024));
        assert_eq!(gpu.integrated, Some(false));
        assert_eq!(ram(&gpu).total_gb, 64);

        // An AMD processor's graphics keep their share of RAM in the total.
        let mut amd = drm(0, 0x1002, "0000:c4:00.0", "AMD GPU");
        (amd.integrated, amd.vram_bytes) = (Some(true), Some(4 * GIB));
        let gpu = linux_gpu_memory(&[amd], &probe);
        assert_eq!(gpu.vendor, 0x1002);
        assert_eq!(ram(&gpu).total_gb, 68);

        // No card at all, and one that reports nothing.
        let none = nvidia::NvidiaProbe::default();
        assert_eq!(linux_gpu_memory(&[], &none).vram_bytes, None);
        let silent = [drm(0, 0x10de, "0000:02:00.0", "NVIDIA GPU")];
        assert_eq!(linux_gpu_memory(&silent, &none).integrated, None);
    }

    #[test]
    fn linux_gpu_notice_needs_an_nvidia_gpu_and_no_amd_gpu() {
        let device = |vendor: u32, device_type: &str, name: &str| VulkanDevice {
            vendor_id: Some(vendor),
            device_type: device_type.into(),
            name: name.into(),
            ..VulkanDevice::default()
        };
        let nvidia = device(
            0x10de,
            "PHYSICAL_DEVICE_TYPE_DISCRETE_GPU",
            "NVIDIA GeForce RTX 4070",
        );
        let radv = device(
            0x1002,
            "PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU",
            "AMD Radeon 8060S Graphics (RADV GFX1151)",
        );
        let llvmpipe = device(
            0x10005,
            "PHYSICAL_DEVICE_TYPE_CPU",
            "llvmpipe (LLVM 20.1.8)",
        );
        let notice = Some(LINUX_NVIDIA_NOTICE);

        // From the DRM cards' vendor files.
        assert_eq!(linux_gpu_notice(&[0x10de], &[]), notice);
        assert_eq!(linux_gpu_notice(&[0x8086, 0x10de], &[]), notice);
        assert_eq!(linux_gpu_notice(&[0x1002, 0x10de], &[]), None);
        assert_eq!(linux_gpu_notice(&[0x1002], &[]), None);
        assert_eq!(linux_gpu_notice(&[0x8086], &[]), None);
        assert_eq!(linux_gpu_notice(&[], &[]), None);
        // From vulkaninfo when no DRM card names a vendor; llvmpipe is no GPU.
        assert_eq!(linux_gpu_notice(&[], std::slice::from_ref(&nvidia)), notice);
        assert_eq!(linux_gpu_notice(&[], std::slice::from_ref(&llvmpipe)), None);
        assert_eq!(linux_gpu_notice(&[], &[nvidia.clone(), llvmpipe]), notice);
        // An AMD GPU from either source means a supported GPU is present.
        assert_eq!(
            linux_gpu_notice(&[0x10de], std::slice::from_ref(&radv)),
            None
        );
        assert_eq!(
            linux_gpu_notice(&[0x1002], std::slice::from_ref(&nvidia)),
            None
        );
        // A software device that claims AMD's vendor id does not count as an AMD GPU.
        let software_amd = device(0x1002, "PHYSICAL_DEVICE_TYPE_CPU", "llvmpipe");
        assert_eq!(linux_gpu_notice(&[0x10de], &[software_amd]), notice);
        // The wording states the support boundary, nothing more.
        assert!(!LINUX_NVIDIA_NOTICE.contains("will not work"));
        assert!(!LINUX_NVIDIA_NOTICE.contains("vLLM"));
    }

    #[test]
    fn hardware_info_serializes_gpu_notice() {
        let mut info = HardwareInfo {
            gpus: Vec::new(),
            cpu_name: "CPU".into(),
            platform_family: "CPU".into(),
            os_name: "Fedora Linux".into(),
            os_version: "45".into(),
            memory_bandwidth: None,
            gpu_name: Some("NVIDIA GPU".into()),
            gpu_memory_bytes: None,
            gpu_gtt_bytes: None,
            gpu_integrated: None,
            total_memory_gb: 32,
            used_memory_gb: 8,
            free_memory_gb: 24,
            system_memory_gb: 32,
            gpu_carveout_gb: None,
            memory_pressure: MemoryPressure::Normal,
            gpu_notice: None,
        };
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json.get("gpu_notice"), Some(&serde_json::Value::Null));
        info.gpu_notice = Some(LINUX_NVIDIA_NOTICE.into());
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["gpu_notice"], LINUX_NVIDIA_NOTICE);
    }

    #[test]
    fn drm_inventory_skips_virtual_display_cards_without_a_pci_vendor() {
        use crate::commands::models::test_dirs::TempDir;
        use std::fs;
        let root = TempDir::new("drm-evdi");
        let apu = root.path().join("card1").join("device");
        fs::create_dir_all(&apu).unwrap();
        fs::write(apu.join("vendor"), "0x1002").unwrap();
        fs::write(apu.join("device"), "0x1586").unwrap();
        // DisplayLink's evdi cards are platform devices: no PCI vendor or device id.
        for card in ["card2", "card3", "card4", "card5"] {
            let evdi = root.path().join(card).join("device");
            fs::create_dir_all(&evdi).unwrap();
            fs::write(evdi.join("modalias"), "platform:evdi").unwrap();
            fs::write(evdi.join("uevent"), "DRIVER=evdi\n").unwrap();
        }
        let gpus = read_drm_gpus_at(root.path(), &parse_summary(STRIX_HALO_SUMMARY));
        assert_eq!(gpus.iter().map(|gpu| gpu.index).collect::<Vec<_>>(), [1]);
        assert!(gpus[0].name.as_deref().unwrap().contains("8060S"));
        assert!(!gpu_summary(&linux_inventory(&gpus, &[]))
            .unwrap()
            .contains("Unknown GPU"));
    }

    #[cfg(unix)]
    #[test]
    fn drm_device_aliases_do_not_duplicate_a_physical_gpu() {
        use crate::commands::models::test_dirs::TempDir;
        use std::{fs, os::unix::fs::symlink};
        let root = TempDir::new("drm-alias");
        let device = root.path().join("physical-gpu");
        fs::create_dir(&device).unwrap();
        fs::write(device.join("vendor"), "0x1002").unwrap();
        fs::write(device.join("device"), "0x1586").unwrap();
        for card in ["card4", "card1"] {
            let card_path = root.path().join(card);
            fs::create_dir(&card_path).unwrap();
            symlink(&device, card_path.join("device")).unwrap();
        }
        let gpus = read_drm_gpus_at(root.path(), &parse_summary(STRIX_HALO_SUMMARY));
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].index, 1);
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

    #[cfg(unix)]
    #[test]
    fn helper_commands_are_captured_and_timed_out() {
        let _forking = crate::commands::server::FORKS.blocking_read();
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "echo out; echo err >&2"]);
        let out = run_with_timeout(&mut cmd, Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"out\n");
        assert_eq!(first_line(&out.stderr).as_deref(), Some("err"));

        let started = Instant::now();
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "exec sleep 30"]);
        assert!(run_with_timeout(&mut cmd, Duration::from_millis(300))
            .unwrap()
            .is_none());
        assert!(started.elapsed() < Duration::from_secs(10));

        let mut cmd = Command::new("ion-llm-test-no-such-binary");
        let err = run_with_timeout(&mut cmd, Duration::from_secs(1)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_outlives_its_kill_holds_nobody_up_and_is_not_started_twice() {
        use crate::commands::models::test_dirs::TempDir;
        let _forking = crate::commands::server::FORKS.blocking_read();
        // A name of its own: other tests run /bin/sh at the same time.
        let root = TempDir::new("stuck-helper");
        let program = root.path().join("sh");
        std::os::unix::fs::symlink("/bin/sh", &program).unwrap();
        let mut cmd = Command::new(&program);
        cmd.args(["-c", "exec sleep 2"]);
        let started = Instant::now();
        // Stands for a process that a signal cannot end: it is simply not sent one.
        let moment = Duration::from_millis(50);
        assert!(run_killed_by(&mut cmd, moment, moment, |_| ())
            .unwrap()
            .is_none());
        let again = || {
            let mut cmd = Command::new(&program);
            cmd.args(["-c", "echo ran"]);
            run_with_timeout(&mut cmd, Duration::from_secs(10)).unwrap()
        };
        assert!(again().is_none(), "the first one still runs");
        assert!(started.elapsed() < Duration::from_millis(1500));

        // Once it has ended, the program is available again.
        let output = loop {
            if let Some(output) = again() {
                break output;
            }
            assert!(started.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(output.stdout, b"ran\n");
        assert!(started.elapsed() >= Duration::from_millis(1500));
    }

    #[cfg(unix)]
    #[test]
    fn helper_pipe_collection_obeys_the_original_deadline() {
        let _forking = crate::commands::server::FORKS.blocking_read();
        let mut cmd = Command::new("/bin/sh");
        // The helper exits, but its short-lived child retains stdout/stderr.
        // Waiting unconditionally for EOF would defeat the helper deadline.
        cmd.args(["-c", "sleep 0.5 & printf out"]);
        let started = Instant::now();
        assert!(run_with_timeout(&mut cmd, Duration::from_millis(50))
            .unwrap()
            .is_none());
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
