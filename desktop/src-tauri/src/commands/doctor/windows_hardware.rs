//! Pure Windows hardware verdicts. Engine/key checks are owned separately.
use super::{CheckResult, CheckStatus};
use crate::commands::system::nvidia::NvidiaProbe;

fn driver_status(version: &str) -> CheckStatus {
    if !version.split('.').all(|part| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && part.parse::<u32>().is_ok()
    }) {
        return CheckStatus::Warn;
    }
    match version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
    {
        Some(major) if major < 580 => CheckStatus::Fail,
        Some(major) if major < 615 => CheckStatus::Warn,
        Some(_) => CheckStatus::Pass,
        None => CheckStatus::Warn,
    }
}

fn capability_status(capability: Option<&str>) -> CheckStatus {
    let parsed = capability
        .and_then(|value| value.split_once('.'))
        .and_then(|(major, minor)| Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?)))
        .filter(|(_, minor)| *minor < 10);
    match parsed {
        Some(capability) if capability < (7, 5) => CheckStatus::Fail,
        Some(_) => CheckStatus::Pass,
        None => CheckStatus::Warn,
    }
}

pub(super) fn checks(probe: &NvidiaProbe) -> Vec<CheckResult> {
    const DRIVER_HINT: &str = "Install or update the NVIDIA driver. Version 580 is the minimum; 615 or newer is recommended for the pinned CUDA engine.";
    if probe.gpus.is_empty() {
        let mut detail = probe
            .error
            .clone()
            .unwrap_or_else(|| "No NVIDIA GPUs were reported".into());
        if !probe.adapters.is_empty() {
            let names = probe
                .adapters
                .iter()
                .map(|adapter| {
                    if adapter.nvidia_driver_missing {
                        format!("{} (NVIDIA driver missing or unavailable)", adapter.name)
                    } else {
                        adapter.name.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join("; ");
            detail.push_str(&format!(
                ". PCI display adapters: {names}. VRAM is unknown."
            ));
        }
        return vec![CheckResult {
            id: "nvidia_driver".into(),
            label: "NVIDIA driver".into(),
            status: CheckStatus::Fail,
            detail,
            hint: Some(DRIVER_HINT.into()),
        }];
    }
    let driver_statuses = probe
        .gpus
        .iter()
        .map(|gpu| driver_status(&gpu.driver_version))
        .collect::<Vec<_>>();
    let status = if driver_statuses.contains(&CheckStatus::Fail) {
        CheckStatus::Fail
    } else if driver_statuses.contains(&CheckStatus::Warn) {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };
    let versions = probe
        .gpus
        .iter()
        .map(|gpu| {
            if gpu.driver_version.is_empty() {
                "unknown"
            } else {
                gpu.driver_version.as_str()
            }
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    let mut checks = vec![CheckResult {
        id: "nvidia_driver".into(),
        label: "NVIDIA driver".into(),
        status,
        detail: format!("Driver {versions}; {} NVIDIA GPU(s)", probe.gpus.len()),
        hint: (status != CheckStatus::Pass).then(|| DRIVER_HINT.into()),
    }];
    checks.extend(probe.gpus.iter().map(|gpu| {
        let capability = capability_status(gpu.compute_capability.as_deref());
        let status = if capability == CheckStatus::Pass && gpu.memory_total_bytes.is_none() {
            CheckStatus::Warn
        } else { capability };
        let memory = gpu.memory_total_bytes.map(|bytes| format!("{} MiB", bytes / 1024 / 1024))
            .unwrap_or_else(|| "unknown".into());
        CheckResult {
            id: format!("gpu_{}", gpu.index), label: format!("GPU {}: {}", gpu.index, gpu.name), status,
            detail: format!("Compute capability {} · VRAM {memory}", gpu.compute_capability.as_deref().unwrap_or("unknown")),
            hint: match status {
                CheckStatus::Fail => Some("The pinned CUDA engine requires compute capability 7.5 or newer.".into()),
                CheckStatus::Warn => Some("nvidia-smi could not report all GPU capabilities; unknown VRAM is not a capacity failure.".into()),
                CheckStatus::Pass => None,
            },
        }
    }));
    checks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::system::nvidia::{parse_cim, parse_csv};

    #[test]
    fn driver_thresholds_match_the_supported_and_recommended_ranges() {
        for (version, expected) in [
            ("579", CheckStatus::Fail),
            ("580", CheckStatus::Warn),
            ("614", CheckStatus::Warn),
            ("615", CheckStatus::Pass),
            ("616.92", CheckStatus::Pass),
            ("616.92.1", CheckStatus::Pass),
            ("", CheckStatus::Warn),
            ("615.garbage", CheckStatus::Warn),
            ("615.", CheckStatus::Warn),
            ("615..2", CheckStatus::Warn),
            ("615.+2", CheckStatus::Warn),
            ("615.4294967296", CheckStatus::Warn),
            ("579.malformed", CheckStatus::Warn),
        ] {
            assert_eq!(driver_status(version), expected, "{version}");
        }
    }

    #[test]
    fn capability_and_unknown_memory_are_separate_verdicts() {
        for (value, expected) in [
            (Some("6.1"), CheckStatus::Fail),
            (Some("7.5"), CheckStatus::Pass),
            (Some("12.0"), CheckStatus::Pass),
            (None, CheckStatus::Warn),
        ] {
            assert_eq!(capability_status(value), expected);
        }
        let gpus = parse_csv(
            "0, NVIDIA Example GPU, GPU-fixture, 00000000:01:00.0, 616.92, [N/A], [N/A], 12.0",
        )
        .unwrap();
        let checks = checks(&NvidiaProbe {
            gpus,
            ..Default::default()
        });
        assert_eq!(checks[0].id, "nvidia_driver");
        assert_eq!(checks[0].status, CheckStatus::Pass);
        assert_eq!(checks[1].id, "gpu_0");
        assert_eq!(checks[1].status, CheckStatus::Warn);
        assert!(checks[1].detail.contains("VRAM unknown"));
    }

    #[test]
    fn zero_reported_capacity_warns_instead_of_passing() {
        let gpus =
            parse_csv("0, NVIDIA Example GPU, GPU-fixture, 00000000:01:00.0, 616.92, 0, 0, 12.0")
                .unwrap();
        let checks = checks(&NvidiaProbe {
            gpus,
            ..Default::default()
        });
        assert_eq!(checks[0].status, CheckStatus::Pass);
        assert_eq!(checks[1].status, CheckStatus::Warn);
        assert!(checks[1].detail.contains("VRAM unknown"));
        assert!(!checks[1].detail.contains("0 MiB"));
    }

    #[test]
    fn missing_probe_names_fallback_adapters_without_inventing_capacity() {
        let adapters = parse_cim(r#"{"Name":"Microsoft Basic Display Adapter","PNPDeviceID":"PCI\\VEN_10DE&DEV_FAKE","DriverVersion":null,"ConfigManagerErrorCode":28}"#).unwrap();
        let checks = checks(&NvidiaProbe {
            adapters,
            error: Some("nvidia-smi unavailable".into()),
            ..Default::default()
        });
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].status, CheckStatus::Fail);
        assert!(checks[0].detail.contains("Microsoft Basic Display Adapter"));
        assert!(checks[0].detail.contains("NVIDIA driver missing"));
        assert!(!checks[0].detail.contains("0 GB"));
    }
}
