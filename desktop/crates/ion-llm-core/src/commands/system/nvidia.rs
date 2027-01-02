//! NVIDIA inventory parsing is platform-neutral; Windows and Linux run nvidia-smi.
//! CIM (Windows) names adapters but never supplies memory capacity.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GpuInfo {
    pub index: u32,
    pub name: String,
    pub uuid: String,
    pub pci_bus_id: String,
    pub driver_version: String,
    pub memory_total_bytes: Option<u64>,
    pub memory_used_bytes: Option<u64>,
    pub memory_free_bytes: Option<u64>,
    pub compute_capability: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub name: String,
    pub nvidia_driver_missing: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NvidiaProbe {
    pub gpus: Vec<GpuInfo>,
    pub adapters: Vec<Adapter>,
    pub error: Option<String>,
}

impl NvidiaProbe {
    pub fn gpu_name(&self) -> Option<String> {
        let names: Vec<&str> = if self.gpus.is_empty() {
            self.adapters
                .iter()
                .map(|adapter| adapter.name.as_str())
                .collect()
        } else {
            self.gpus.iter().map(|gpu| gpu.name.as_str()).collect()
        };
        let first = *names.first()?;
        Some(
            if names.len() > 1 && names.iter().all(|name| *name == first) {
                format!("{} × {first}", names.len())
            } else {
                names.join(" + ")
            },
        )
    }

    pub fn memory_total_bytes(&self) -> Option<u64> {
        if self.gpus.is_empty() {
            return None;
        }
        self.gpus
            .iter()
            .try_fold(0u64, |sum, gpu| sum.checked_add(gpu.memory_total_bytes?))
    }
}

fn available(value: &str) -> Option<&str> {
    let value = value.trim();
    // nvidia-smi puts the reason for a missing value in brackets: [N/A], [GPU is lost],
    // [Insufficient Permissions]. One such value must not cost the other cards their rows.
    let reason = value.starts_with('[') && value.ends_with(']');
    (!value.is_empty() && !reason && !matches!(value, "N/A" | "Not Supported")).then_some(value)
}

fn memory_bytes(value: &str) -> Result<Option<u64>, String> {
    available(value)
        .map(|value| {
            value
                .parse::<u64>()
                .ok()
                .and_then(|mib| mib.checked_mul(1024 * 1024))
                .ok_or_else(|| "invalid memory value".to_string())
        })
        .transpose()
}

/// A small CSV record parser supporting quoted names and escaped quotes.
fn csv_fields(line: &str) -> Result<Vec<String>, String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                fields.push(field.trim().to_string());
                field.clear();
            }
            _ => field.push(ch),
        }
    }
    if quoted {
        return Err("unclosed CSV quote".into());
    }
    fields.push(field.trim().to_string());
    Ok(fields)
}

/// index,name,uuid,pci.bus_id,driver_version,memory.total,memory.used,compute_cap[,memory.free]
/// Numeric memory fields are MiB (`--format=csv,noheader,nounits`).
pub fn parse_csv(text: &str) -> Result<Vec<GpuInfo>, String> {
    let mut gpus = Vec::new();
    let mut indices = BTreeSet::new();
    for (line_number, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let invalid = |reason: &str| format!("nvidia-smi row {}: {reason}", line_number + 1);
        let fields = csv_fields(line).map_err(|_| invalid("invalid CSV"))?;
        if fields.len() != 8 && fields.len() != 9 {
            return Err(invalid("expected eight or nine fields"));
        }
        let index = fields[0]
            .parse::<u32>()
            .map_err(|_| invalid("invalid GPU index"))?;
        if !indices.insert(index) {
            return Err(invalid("duplicate GPU index"));
        }
        let name = match available(&fields[1]) {
            Some(name) => name,
            None if fields[1].is_empty() => return Err(invalid("missing GPU name")),
            None => "NVIDIA GPU",
        };
        let reported_total =
            memory_bytes(&fields[5]).map_err(|_| invalid("invalid total memory"))?;
        // A zero capacity is an unavailable measurement, not a usable GPU.
        // Keep a valid total if only the usage sample is contradictory.
        let memory_total_bytes = reported_total.filter(|total| *total > 0);
        let memory_used_bytes = memory_bytes(&fields[6])
            .map_err(|_| invalid("invalid used memory"))?
            .filter(|used| reported_total.is_none_or(|total| total > 0 && *used <= total));
        let memory_free_bytes = match fields.get(8) {
            Some(field) => memory_bytes(field)
                .map_err(|_| invalid("invalid free memory"))?
                .filter(|free| reported_total.is_none_or(|total| total > 0 && *free <= total)),
            None => None,
        };
        gpus.push(GpuInfo {
            index,
            name: name.to_string(),
            uuid: available(&fields[2]).unwrap_or_default().to_string(),
            pci_bus_id: available(&fields[3]).unwrap_or_default().to_string(),
            driver_version: available(&fields[4]).unwrap_or_default().to_string(),
            memory_total_bytes,
            memory_used_bytes,
            memory_free_bytes,
            compute_capability: available(&fields[7]).map(String::from),
        });
    }
    if gpus.is_empty() {
        return Err("nvidia-smi returned no GPUs".into());
    }
    gpus.sort_by_key(|gpu| gpu.index);
    Ok(gpus)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct CimAdapter {
    name: Option<String>,
    #[serde(rename = "PNPDeviceID")]
    pnp_device_id: Option<String>,
    driver_version: Option<String>,
    config_manager_error_code: Option<u32>,
}

/// Accept PowerShell's one-object, array, null and empty-output forms.
pub fn parse_cim(text: &str) -> Result<Vec<Adapter>, String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| "invalid CIM JSON")?;
    let values = match value {
        serde_json::Value::Null => Vec::new(),
        serde_json::Value::Array(values) => values,
        value @ serde_json::Value::Object(_) => vec![value],
        _ => return Err("invalid CIM adapter response".into()),
    };
    let mut adapters = Vec::new();
    for value in values {
        let adapter: CimAdapter =
            serde_json::from_value(value).map_err(|_| "invalid CIM adapter fields")?;
        let id = adapter
            .pnp_device_id
            .unwrap_or_default()
            .to_ascii_uppercase();
        let name = adapter.name.unwrap_or_default().trim().to_string();
        let lower = name.to_ascii_lowercase();
        if !id.starts_with("PCI\\")
            || name.is_empty()
            || [
                "virtual",
                "remote",
                "vmware",
                "hyper-v",
                "parallels",
                "indirect",
                "spacedesk",
            ]
            .iter()
            .any(|word| lower.contains(word))
        {
            continue;
        }
        let nvidia_driver_missing = id.contains("VEN_10DE")
            && (adapter
                .driver_version
                .as_deref()
                .and_then(available)
                .is_none()
                || adapter
                    .config_manager_error_code
                    .is_some_and(|code| code != 0)
                || !lower.contains("nvidia"));
        adapters.push(Adapter {
            name,
            nvidia_driver_missing,
        });
    }
    Ok(adapters)
}

/// Where Linux has nvidia-smi: on PATH, or in the folder WSL2 shares with Windows, which a PATH
/// without the login shell's additions leaves out.
#[cfg(any(target_os = "linux", test))]
const LINUX_TOOLS: [&str; 2] = ["nvidia-smi", "/usr/lib/wsl/lib/nvidia-smi"];

/// What one nvidia-smi run gave: whether it succeeded, and its text.
#[cfg(any(target_os = "linux", test))]
struct SmiRun {
    success: bool,
    text: String,
}

/// The first of `LINUX_TOOLS` that starts decides; `run` starts one, and None means it timed out.
/// Without a working tool the cards' names still come from /sys/class/drm.
#[cfg(any(target_os = "linux", test))]
fn detect_linux(run: impl Fn(&str) -> std::io::Result<Option<SmiRun>>) -> NvidiaProbe {
    let mut refused = None;
    let found = LINUX_TOOLS.iter().find_map(|tool| match run(tool) {
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                refused.get_or_insert(error);
            }
            None
        }
        Ok(answer) => Some(answer),
    });
    let gpus = match found {
        None => Err(match refused {
            Some(error) => format!("nvidia-smi could not run: {error}"),
            None => "nvidia-smi is not installed".to_string(),
        }),
        Some(None) => Err("nvidia-smi did not answer in time".to_string()),
        Some(Some(run)) if run.success => parse_csv(&run.text),
        // It says on stdout why it cannot reach the driver.
        Some(Some(run)) => Err(
            match run.text.lines().map(str::trim).find(|l| !l.is_empty()) {
                Some(line) => format!("nvidia-smi failed: {line}"),
                None => "nvidia-smi failed".to_string(),
            },
        ),
    };
    match gpus {
        Ok(gpus) => NvidiaProbe {
            gpus,
            ..Default::default()
        },
        Err(error) => NvidiaProbe {
            error: Some(error),
            ..Default::default()
        },
    }
}

/// A PCI address in one form: nvidia-smi writes the domain with eight digits (00000000:02:00.0),
/// Linux with four (0000:02:00.0). None when `text` is not an address.
#[cfg(any(target_os = "linux", test))]
pub(super) fn pci_address(text: &str) -> Option<(u32, u8, u8, u8)> {
    let mut parts = text.trim().split(':');
    let (domain, bus, rest) = (parts.next()?, parts.next()?, parts.next()?);
    let (device, function) = rest.split_once('.')?;
    if parts.next().is_some() {
        return None;
    }
    Some((
        u32::from_str_radix(domain, 16).ok()?,
        u8::from_str_radix(bus, 16).ok()?,
        u8::from_str_radix(device, 16).ok()?,
        u8::from_str_radix(function, 16).ok()?,
    ))
}

#[cfg(any(windows, target_os = "linux"))]
mod probe {
    use super::*;
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const CACHE_TTL: Duration = Duration::from_secs(60);
    const SMI_TIMEOUT: Duration = Duration::from_secs(5);
    #[cfg(windows)]
    const CIM_TIMEOUT: Duration = Duration::from_secs(10);
    const QUERY: &str = "--query-gpu=index,name,uuid,pci.bus_id,driver_version,memory.total,memory.used,compute_cap,memory.free";
    #[cfg(windows)]
    const CIM: &str = "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=New-Object System.Text.UTF8Encoding($false); Get-CimInstance -ClassName Win32_VideoController -Property Name,PNPDeviceID,DriverVersion,ConfigManagerErrorCode | Select-Object Name,PNPDeviceID,DriverVersion,ConfigManagerErrorCode | ConvertTo-Json -Compress";
    static CACHE: Mutex<Option<(Instant, Arc<NvidiaProbe>)>> = Mutex::new(None);

    #[cfg(windows)]
    fn run(tool: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
        let path = crate::process::system32(tool)
            .map_err(|_| format!("Cannot resolve {tool} in System32"))?;
        let mut command = Command::new(path);
        command.args(args);
        match super::super::run_with_timeout(&mut command, timeout) {
            Ok(Some(output)) if output.status.success() => String::from_utf8(output.stdout)
                .map_err(|_| format!("{tool} returned invalid UTF-8")),
            Ok(Some(_)) => Err(format!("{tool} failed")),
            Ok(None) => Err(format!(
                "{tool} timed out after {} seconds",
                timeout.as_secs()
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(format!("{tool} is not installed in System32"))
            }
            Err(_) => Err(format!("{tool} could not run")),
        }
    }

    #[cfg(target_os = "linux")]
    fn detect() -> NvidiaProbe {
        detect_linux(|tool| {
            let mut command = Command::new(tool);
            command.args([QUERY, "--format=csv,noheader,nounits"]);
            let output = super::super::run_with_timeout(&mut command, SMI_TIMEOUT)?;
            Ok(output.map(|output| SmiRun {
                success: output.status.success(),
                text: String::from_utf8_lossy(&output.stdout).into_owned(),
            }))
        })
    }

    #[cfg(windows)]
    fn detect() -> NvidiaProbe {
        match run(
            "nvidia-smi.exe",
            &[QUERY, "--format=csv,noheader,nounits"],
            SMI_TIMEOUT,
        )
        .and_then(|text| parse_csv(&text))
        {
            Ok(gpus) => NvidiaProbe {
                gpus,
                ..Default::default()
            },
            Err(error) => match run(
                "WindowsPowerShell\\v1.0\\powershell.exe",
                &["-NoProfile", "-NonInteractive", "-Command", CIM],
                CIM_TIMEOUT,
            )
            .and_then(|text| parse_cim(&text))
            {
                Ok(adapters) => NvidiaProbe {
                    adapters,
                    error: Some(error),
                    ..Default::default()
                },
                Err(cim_error) => NvidiaProbe {
                    error: Some(format!("{error}; {cim_error}")),
                    ..Default::default()
                },
            },
        }
    }

    fn cached_with(
        cache: &Mutex<Option<(Instant, Arc<NvidiaProbe>)>>,
        force: bool,
        detect: impl FnOnce() -> NvidiaProbe,
    ) -> Arc<NvidiaProbe> {
        // All callers are blocking workers. Serialize refreshes so concurrent
        // Home/Doctor requests cannot launch several diagnostic children.
        let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
        if !force {
            if let Some((_, probe)) = cache
                .as_ref()
                .filter(|(when, _)| when.elapsed() < CACHE_TTL)
            {
                return probe.clone();
            }
        }
        let probe = Arc::new(detect());
        *cache = Some((Instant::now(), probe.clone()));
        probe
    }

    pub fn cached(force: bool) -> Arc<NvidiaProbe> {
        cached_with(&CACHE, force, detect)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[test]
        fn nvidia_cache_reuses_failures_and_refreshes_when_forced_or_expired() {
            let cache = Mutex::new(None);
            let calls = AtomicUsize::new(0);
            let detect = || {
                calls.fetch_add(1, Ordering::SeqCst);
                NvidiaProbe {
                    error: Some("fixture failure".into()),
                    ..Default::default()
                }
            };
            let first = cached_with(&cache, false, detect);
            let again = cached_with(&cache, false, detect);
            assert!(Arc::ptr_eq(&first, &again));
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            assert!(!Arc::ptr_eq(&first, &cached_with(&cache, true, detect)));
            assert_eq!(calls.load(Ordering::SeqCst), 2);
            cache.lock().unwrap().as_mut().unwrap().0 = Instant::now() - Duration::from_secs(61);
            cached_with(&cache, false, detect);
            assert_eq!(calls.load(Ordering::SeqCst), 3);
        }

        #[cfg(windows)]
        #[test]
        fn windows_diagnostic_helper_timeout_is_bounded_and_missing_tools_fail() {
            let mut command = Command::new(
                crate::process::system32("WindowsPowerShell\\v1.0\\powershell.exe").unwrap(),
            );
            command.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 30",
            ]);
            let started = Instant::now();
            let output =
                super::super::super::run_with_timeout(&mut command, Duration::from_millis(200))
                    .unwrap();
            assert!(output.is_none());
            assert!(started.elapsed() < Duration::from_secs(5));
            let result = run(
                "ion-llm-nonexistent-fixture.exe",
                &[],
                Duration::from_millis(200),
            );
            assert!(result.unwrap_err().contains("not installed"));
        }
    }
}

#[cfg(any(windows, target_os = "linux"))]
pub use probe::cached;

#[cfg(test)]
mod tests {
    use super::*;
    // Synthetic identities; no workstation UUIDs or PCI addresses are recorded.
    const TWO_GPUS: &str = "0, NVIDIA Example GPU, GPU-fixture-a, 00000000:01:00.0, 616.92, 16303, 512, 12.0\r\n1, NVIDIA Example GPU, GPU-fixture-b, 00000000:03:00.0, 616.92, 16303, 2048, 12.0\r\n";

    #[test]
    fn csv_inventory_counts_every_card_without_adding_vram_to_ram() {
        let probe = NvidiaProbe {
            gpus: parse_csv(TWO_GPUS).unwrap(),
            ..Default::default()
        };
        assert_eq!(probe.gpus.len(), 2);
        assert_eq!(probe.gpus[1].memory_used_bytes, Some(2048 * 1024 * 1024));
        assert_eq!(probe.gpu_name().as_deref(), Some("2 × NVIDIA Example GPU"));
        assert_eq!(probe.memory_total_bytes(), Some(32606 * 1024 * 1024));
    }

    #[test]
    fn unavailable_fields_stay_unknown_and_invalidate_aggregate_capacity() {
        let text = "2, \"NVIDIA Example, GPU\", [N/A], [N/A], [N/A], [N/A], [N/A], [N/A]";
        let gpu = parse_csv(text).unwrap().remove(0);
        assert_eq!(gpu.name, "NVIDIA Example, GPU");
        assert_eq!(gpu.memory_total_bytes, None);
        assert_eq!(gpu.memory_used_bytes, None);
        assert_eq!(gpu.compute_capability, None);
        let mut gpus = parse_csv(TWO_GPUS).unwrap();
        gpus.push(gpu);
        assert_eq!(
            NvidiaProbe {
                gpus,
                ..Default::default()
            }
            .memory_total_bytes(),
            None
        );
        assert!(parse_csv("0,bad,row").is_err());
        assert!(parse_csv(&format!("{TWO_GPUS}{TWO_GPUS}")).is_err());
        assert!(parse_csv(&TWO_GPUS.replace("16303", "18446744073709551615")).is_err());
        assert!(parse_csv("").is_err());
    }

    #[test]
    fn zero_capacity_and_impossible_usage_do_not_become_measurements() {
        let zero = parse_csv(&TWO_GPUS.replace("16303, 512", "0, 512")).unwrap();
        assert_eq!(zero[0].memory_total_bytes, None);
        assert_eq!(zero[0].memory_used_bytes, None);
        assert_eq!(
            NvidiaProbe {
                gpus: zero,
                ..Default::default()
            }
            .memory_total_bytes(),
            None,
        );

        let overused = parse_csv(&TWO_GPUS.replace("16303, 512", "16303, 16304")).unwrap();
        assert_eq!(overused[0].memory_total_bytes, Some(16303 * 1024 * 1024));
        assert_eq!(overused[0].memory_used_bytes, None);
        assert_eq!(
            NvidiaProbe {
                gpus: overused,
                ..Default::default()
            }
            .memory_total_bytes(),
            Some(32606 * 1024 * 1024),
        );
        for used in [0, 16303] {
            let gpus =
                parse_csv(&TWO_GPUS.replace("16303, 512", &format!("16303, {used}"))).unwrap();
            assert_eq!(gpus[0].memory_used_bytes, Some(used * 1024 * 1024));
        }
    }

    #[test]
    fn memory_free_is_read_when_present_and_never_above_the_total() {
        let with = |free: &str| TWO_GPUS.replace(", 12.0\r\n", &format!(", 12.0, {free}\r\n"));
        assert_eq!(
            parse_csv(&with("15000")).unwrap()[0].memory_free_bytes,
            Some(15000 * 1024 * 1024)
        );
        assert_eq!(
            parse_csv(TWO_GPUS).unwrap()[0].memory_free_bytes,
            None,
            "eight fields stay valid"
        );
        for unknown in ["20000", "[N/A]"] {
            assert_eq!(
                parse_csv(&with(unknown)).unwrap()[0].memory_free_bytes,
                None,
                "{unknown}"
            );
        }
    }

    #[test]
    fn cim_fallback_names_pci_adapters_and_never_uses_adapter_ram() {
        let single = r#"{"Name":"Microsoft Basic Display Adapter","PNPDeviceID":"PCI\\VEN_10DE&DEV_FAKE","DriverVersion":null,"ConfigManagerErrorCode":28,"AdapterRAM":4293918720}"#;
        let adapters = parse_cim(single).unwrap();
        assert!(adapters[0].nvidia_driver_missing);
        let probe = NvidiaProbe {
            adapters,
            error: Some("nvidia-smi unavailable".into()),
            ..Default::default()
        };
        assert!(probe.gpu_name().is_some());
        assert!(probe.gpus.is_empty());
        assert_eq!(probe.memory_total_bytes(), None);
        let array = format!(
            r#"[{single},{{"Name":"Intel Example Graphics","PNPDeviceID":"PCI\\VEN_8086&DEV_FAKE","DriverVersion":"1.0","ConfigManagerErrorCode":0}},{{"Name":"Remote Display","PNPDeviceID":"ROOT\\DISPLAY"}},{{"Name":"VMware SVGA","PNPDeviceID":"PCI\\VEN_FAKE"}}]"#
        );
        let adapters = parse_cim(&array).unwrap();
        assert_eq!(adapters.len(), 2);
        assert!(!adapters[1].nvidia_driver_missing);
        assert!(parse_cim("null").unwrap().is_empty());
        assert!(parse_cim("not JSON").is_err());
    }

    fn smi(success: bool, text: &str) -> std::io::Result<Option<SmiRun>> {
        Ok(Some(SmiRun {
            success,
            text: text.into(),
        }))
    }

    fn missing() -> std::io::Result<Option<SmiRun>> {
        Err(std::io::ErrorKind::NotFound.into())
    }

    #[test]
    fn a_card_that_gives_reasons_for_its_values_leaves_the_other_cards_alone() {
        let text = "0, [Unknown Error], [GPU is lost], 00000000:02:00.0, 621.47, [GPU is lost], \
                    [Insufficient Permissions], [GPU is lost], [GPU is lost]\n\
                    1, NVIDIA GeForce RTX 5070 Ti, GPU-b, 00000000:04:00.0, 621.47, 16303, 3609, 12.0, 12387\n";
        let gpus = parse_csv(text).unwrap();
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].name, "NVIDIA GPU");
        assert_eq!(gpus[0].uuid, "");
        assert_eq!(gpus[0].memory_total_bytes, None);
        assert_eq!(gpus[0].memory_used_bytes, None);
        assert_eq!(gpus[0].memory_free_bytes, None);
        assert_eq!(gpus[0].compute_capability, None);
        assert_eq!(gpus[1].name, "NVIDIA GeForce RTX 5070 Ti");
        assert_eq!(gpus[1].memory_free_bytes, Some(12387 * 1024 * 1024));
    }

    #[test]
    fn linux_takes_nvidia_smi_from_path_and_otherwise_from_wsls_folder() {
        let asked = std::cell::RefCell::new(Vec::new());
        let on_path = detect_linux(|tool| {
            asked.borrow_mut().push(tool.to_owned());
            smi(true, TWO_GPUS)
        });
        assert_eq!(on_path.gpus.len(), 2);
        assert_eq!(on_path.error, None);
        assert_eq!(*asked.borrow(), ["nvidia-smi"], "one answer is enough");

        let in_wsl = detect_linux(|tool| match tool {
            "/usr/lib/wsl/lib/nvidia-smi" => smi(true, TWO_GPUS),
            _ => missing(),
        });
        assert_eq!(in_wsl.gpus, on_path.gpus);
    }

    #[test]
    fn linux_says_why_nvidia_smi_gave_no_cards() {
        let error = |run: &dyn Fn(&str) -> std::io::Result<Option<SmiRun>>| {
            let probe = detect_linux(run);
            assert!(probe.gpus.is_empty());
            probe.error.expect("a reason")
        };
        assert_eq!(error(&|_| missing()), "nvidia-smi is not installed");
        assert_eq!(error(&|_| Ok(None)), "nvidia-smi did not answer in time");
        assert_eq!(
            error(&|_| {
                smi(
                false,
                "\nNVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.\nMore.\n"
            )
            }),
            "nvidia-smi failed: NVIDIA-SMI has failed because it couldn't communicate with the \
             NVIDIA driver."
        );
        assert_eq!(error(&|_| smi(false, "")), "nvidia-smi failed");
        assert_eq!(
            error(&|_| smi(true, "")),
            "nvidia-smi returned no GPUs",
            "a run without cards is no answer"
        );
        // One that may not run leaves the next its turn, and is named when there is none.
        let denied = |tool: &str| match tool {
            "nvidia-smi" => Err(std::io::ErrorKind::PermissionDenied.into()),
            _ => missing(),
        };
        let reason = error(&denied);
        assert!(reason.starts_with("nvidia-smi could not run: "), "{reason}");
        let next = detect_linux(|tool| match tool {
            "nvidia-smi" => denied(tool),
            _ => smi(true, TWO_GPUS),
        });
        assert_eq!((next.gpus.len(), next.error), (2, None));
    }

    #[test]
    fn pci_addresses_of_nvidia_smi_and_linux_compare_equal() {
        assert_eq!(pci_address("00000000:02:00.0"), pci_address("0000:02:00.0"));
        assert_eq!(pci_address("0000:C4:00.1"), Some((0, 0xc4, 0, 1)));
        assert_ne!(pci_address("0000:02:00.0"), pci_address("0000:04:00.0"));
        assert_ne!(pci_address("0001:02:00.0"), pci_address("0000:02:00.0"));
        for bad in [
            "",
            "0000",
            "02:00.0",
            "0000:02:00",
            "0000:02:00.0:1",
            "0000:zz:00.0",
        ] {
            assert_eq!(pci_address(bad), None, "{bad}");
        }
    }
}
