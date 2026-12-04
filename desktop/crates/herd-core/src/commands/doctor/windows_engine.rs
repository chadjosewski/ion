//! Windows engine diagnostics. Verdicts are pure and tested on every OS;
//! the Windows adapter runs only bounded probes and never creates a key.
use super::{CheckResult, CheckStatus};

enum Probe {
    Text(String),
    Failed(String),
    TimedOut,
}

fn result(
    id: &str,
    label: &str,
    status: CheckStatus,
    detail: String,
    hint: Option<String>,
) -> CheckResult {
    CheckResult {
        id: id.into(),
        label: label.into(),
        status,
        detail,
        hint,
    }
}

/// Upstream reports either a numeric/b-prefixed build or a semantic version
/// followed by `(build N, commit hash)`. Only inspect a `version:` line, never
/// a directory, driver number or an unrelated line of diagnostic output.
pub(super) fn build_number(text: &str) -> Option<u32> {
    let version = text
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("version:"))?;
    let word = version.split_whitespace().next()?;
    let digits = word.strip_prefix('b').unwrap_or(word);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return digits.parse().ok();
    }

    // Newer output starts with a release such as 0.9.0-dev; the build
    // identifier lives in the following explicit metadata field.
    let release = word.split(['-', '+']).next()?;
    let parts: Vec<_> = release.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }
    let metadata = version.trim_start().strip_prefix(word)?.trim_start();
    let metadata = metadata.strip_prefix("(build ")?;
    let end = metadata.find([',', ')'])?;
    let digits = metadata[..end].trim();
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn build_check(source: &str, probe: Probe, pin: u32, installed_build: Option<u32>) -> CheckResult {
    let hint = format!("Use the verified b{pin} CUDA asset pair in Herd's engines folder, or select its executable in Settings. Start uses this same resolved binary.");
    let (status, detail) = match probe {
        Probe::Text(version) => match build_number(&version) {
            Some(build) if build == pin && installed_build.is_some_and(|folder| folder != pin) => (
                CheckStatus::Warn,
                format!(
                    "{source} · {version}; the pinned b{pin} installation folder is unavailable"
                ),
            ),
            Some(build) if build == pin => (CheckStatus::Pass, format!("{source} · {version}")),
            Some(build) => (
                CheckStatus::Warn,
                format!("{source} · {version}; expected b{pin}, found b{build}"),
            ),
            None => (
                CheckStatus::Warn,
                format!("{source} · cannot identify the build from --version"),
            ),
        },
        Probe::Failed(error) => (CheckStatus::Fail, format!("{source}: {error}")),
        Probe::TimedOut => (CheckStatus::Warn, format!("{source}: --version timed out")),
    };
    result(
        "llama_server",
        "llama-server binary",
        status,
        detail,
        (status != CheckStatus::Pass).then_some(hint),
    )
}

fn cuda_devices(text: &str) -> Vec<String> {
    let mut devices = std::collections::BTreeMap::new();
    for line in text.lines().map(str::trim) {
        let Some((number, _)) = line
            .strip_prefix("CUDA")
            .and_then(|tail| tail.split_once(':'))
        else {
            continue;
        };
        if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(index) = number.parse::<u32>() {
                devices.entry(index).or_insert_with(|| line.to_string());
            }
        }
    }
    devices.into_values().collect()
}

fn cuda_check(probe: Probe) -> CheckResult {
    let (status, detail) = match probe {
        Probe::Text(text) => {
            let devices = cuda_devices(&text);
            if devices.is_empty() {
                (
                    CheckStatus::Fail,
                    "llama-server listed no CUDA devices".into(),
                )
            } else {
                (CheckStatus::Pass, devices.join("; "))
            }
        }
        Probe::Failed(error) => (CheckStatus::Fail, error),
        Probe::TimedOut => (
            CheckStatus::Fail,
            "llama-server --list-devices timed out".into(),
        ),
    };
    result("cuda_devices", "llama-server CUDA devices", status, detail,
        (status != CheckStatus::Pass).then(|| "Check the NVIDIA driver and the CUDA engine installation. A Vulkan-only build does not satisfy the Windows CUDA requirement.".into()))
}

enum KeyState {
    Present(String),
    Missing,
    Invalid(String),
}

fn has_literal_key(args: &[String]) -> bool {
    args.iter()
        .any(|word| word == "--api-key" || word.starts_with("--api-key="))
}

fn authentication_override(args: &[String]) -> Option<&'static str> {
    if has_literal_key(args) {
        Some("--api-key")
    } else if args
        .iter()
        .any(|word| word == "--api-key-file" || word.starts_with("--api-key-file="))
    {
        Some("--api-key-file (unverified override)")
    } else {
        None
    }
}

fn key_check(state: KeyState, overrides: Result<Vec<String>, String>) -> CheckResult {
    let (status, detail, hint) = match state {
        KeyState::Invalid(error) => (CheckStatus::Fail, error,
            Some("Fix the engine key file or its owner-only permissions before starting the engine. Do not put the key value in command-line arguments.".into())),
        state => match overrides {
            Err(error) => (CheckStatus::Warn, error,
                Some("Correct the settings or preset read error so Doctor can check their authentication arguments.".into())),
            Ok(sources) if !sources.is_empty() => (CheckStatus::Warn,
                format!("Authentication overrides in {}", sources.join(", ")),
                Some("Use --api-key-file with an absolute, owner-only file path. Doctor validates Herd's default key only; custom key-file overrides need separate validation. Literal --api-key values are visible to process inspection tools.".into())),
            Ok(_) => match state {
                KeyState::Present(path) => (CheckStatus::Pass,
                    format!("Owner-only key: {path}. Default llama.cpp launches pass it by file."), None),
                KeyState::Missing => (CheckStatus::Warn, "No Herd engine key has been created".into(),
                    Some("Start a model to create the owner-only key. Explicit authentication arguments override automatic key injection.".into())),
                KeyState::Invalid(_) => unreachable!(),
            },
        },
    };
    result("engine_key", "Engine API key", status, detail, hint)
}

#[cfg(windows)]
pub(super) fn checks(
    root: &crate::paths::DataRoot,
    settings: &crate::commands::settings::Settings,
) -> Vec<CheckResult> {
    use crate::engine::llamacpp::{ServerSource, PINNED_BUILD};

    let found = super::resolve_server(root, settings);
    let (binary, cuda) = match found {
        Ok(binary) => {
            let version = match super::server_version(&binary.path) {
                super::VersionProbe::Version(text) => Probe::Text(text),
                super::VersionProbe::Failed(error) => Probe::Failed(error),
                super::VersionProbe::TimedOut => Probe::TimedOut,
            };
            let installed_build = match binary.source {
                ServerSource::Engines { build } => Some(build),
                _ => None,
            };
            let version_check = build_check(&binary.to_string(), version, PINNED_BUILD, installed_build);
            let mut cmd = std::process::Command::new(&binary.path);
            cmd.arg("--list-devices");
            let listed = match crate::commands::system::run_with_timeout(&mut cmd, super::SERVER_PROBE_TIMEOUT) {
                Ok(Some(out)) if out.status.success() => Probe::Text(format!("{}\n{}",
                    String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))),
                Ok(Some(out)) => Probe::Failed(format!("--list-devices failed ({})", out.status)),
                Ok(None) => Probe::TimedOut,
                Err(error) => Probe::Failed(format!("Cannot run --list-devices: {error}")),
            };
            (version_check, cuda_check(listed))
        }
        Err(error) => (
            result("llama_server", "llama-server binary", CheckStatus::Fail, super::error_text(&error),
                Some("Fix or clear the engine path in Settings, or install the verified pinned CUDA pair in Herd's engines folder.".into())),
            cuda_check(Probe::Failed("Cannot check CUDA devices without a resolved engine".into())),
        ),
    };
    vec![binary, cuda, credential_check(root, settings)]
}

#[cfg(any(windows, target_os = "linux"))]
pub(super) fn credential_check(
    root: &crate::paths::DataRoot,
    settings: &crate::commands::settings::Settings,
) -> CheckResult {
    use crate::engine::llamacpp::parse_extra_args;
    let key = match crate::engine_key::inspect_key(root) {
        Ok(Some(path)) => KeyState::Present(path.to_string_lossy().into_owned()),
        Ok(None) => KeyState::Missing,
        Err(error) => KeyState::Invalid(super::error_text(&error)),
    };
    let overrides = (|| {
        let mut sources = Vec::new();
        let settings_args =
            parse_extra_args(settings.extra_args.as_deref().unwrap_or(""), "Settings")
                .map_err(|_| "Cannot inspect the extra arguments in Settings".to_string())?;
        if let Some(option) = authentication_override(&settings_args) {
            sources.push(format!("Settings ({option})"));
        }
        let store = crate::commands::presets::list_presets_readonly(root).map_err(|_| {
            "Cannot read presets to check their authentication arguments".to_string()
        })?;
        for preset in store.presets {
            let args = parse_extra_args(preset.extra_args.as_deref().unwrap_or(""), "preset")
                .map_err(|_| {
                    format!("Cannot inspect extra arguments in preset {:?}", preset.name)
                })?;
            if let Some(option) = authentication_override(&args) {
                sources.push(format!("preset {:?} ({option})", preset.name));
            }
        }
        Ok(sources)
    })();
    key_check(key, overrides)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_verdict_uses_the_reported_build_not_the_folder() {
        for (text, expected) in [
            ("version: 8702 (c5ce4bc22)", CheckStatus::Warn),
            ("version: 12110 (abc123)", CheckStatus::Pass),
            (
                "version: b12110 (build 12110, commit abc123)",
                CheckStatus::Pass,
            ),
            (
                "version: 0.9.0-dev (build 12110, commit abc123)\ncompiler: fixture compiler",
                CheckStatus::Pass,
            ),
            (
                "version: b12128 (build 12128, commit abc123)",
                CheckStatus::Warn,
            ),
            ("CUDA runtime 12110", CheckStatus::Warn),
            ("version: b12110malformed", CheckStatus::Warn),
        ] {
            assert_eq!(
                build_check(
                    "b12110-win-cuda/llama-server.exe",
                    Probe::Text(text.into()),
                    12110,
                    Some(12110),
                )
                .status,
                expected
            );
        }
        assert_eq!(
            build_check("engine", Probe::Failed("cannot start".into()), 12110, None).status,
            CheckStatus::Fail
        );
        assert_eq!(
            build_check("engine", Probe::TimedOut, 12110, None).status,
            CheckStatus::Warn
        );
        assert_eq!(
            build_check(
                "fallback folder",
                Probe::Text("version: 12110 (hash)".into()),
                12110,
                Some(12128)
            )
            .status,
            CheckStatus::Warn
        );
        assert_eq!(
            build_check(
                "explicit Settings",
                Probe::Text("version: 12110 (hash)".into()),
                12110,
                None
            )
            .status,
            CheckStatus::Pass
        );
    }

    #[test]
    fn version_build_parser_handles_release_metadata_without_reading_diagnostics() {
        for text in [
            "version: 12110 (abc123)",
            "version: b12110 (build 12110, commit abc123)",
            "version: 0.9.0-dev (build 12110, commit abc123)",
            "version: 0.9.0 (build 12110)",
            "CUDA driver 99999\r\n  version: 0.9.0-dev (build 12110, commit abc123)\r\ncompiler: 19.40",
        ] {
            assert_eq!(build_number(text), Some(12110), "{text}");
        }
        for text in [
            "CUDA runtime 12110",
            "diagnostic: version: 0.9.0-dev (build 12110, commit abc123)",
            "version: 0.9.0-dev\ncompiler: (build 12110)",
            "version: 0.9.0-dev (driver 12110)",
            "version: unknown (build 12110)",
            "version: 0.9.0-dev (build 12110oops)",
            "version: 0.9.0-dev (build 4294967296)",
            "version: b12110malformed",
        ] {
            assert_eq!(build_number(text), None, "{text}");
        }
    }

    #[test]
    fn cuda_devices_require_real_numbered_cuda_rows() {
        let output = "ggml_cuda: found 2 CUDA devices\r\nAvailable devices:\r\n  CUDA1: Second GPU (16 GiB)\r\n  CUDA0: First GPU (16 GiB)\r\nVulkan0: Other GPU\r\nCUDAx: malformed\r\nCUDA: malformed\r\n  CUDA0: duplicate\r\n";
        assert_eq!(
            cuda_devices(output),
            ["CUDA0: First GPU (16 GiB)", "CUDA1: Second GPU (16 GiB)"]
        );
        assert_eq!(
            cuda_check(Probe::Text(output.into())).status,
            CheckStatus::Pass
        );
        for text in [
            "Vulkan0: GPU",
            "CPU: processor",
            "found 2 CUDA devices",
            "CUDA0 device without colon",
            "",
        ] {
            assert_eq!(
                cuda_check(Probe::Text(text.into())).status,
                CheckStatus::Fail,
                "{text}"
            );
        }
        assert_eq!(
            cuda_check(Probe::Failed("exit 1".into())).status,
            CheckStatus::Fail
        );
        assert_eq!(cuda_check(Probe::TimedOut).status, CheckStatus::Fail);
    }

    #[test]
    fn key_verdict_distinguishes_missing_invalid_and_literal_override() {
        assert_eq!(
            key_check(KeyState::Missing, Ok(vec![])).status,
            CheckStatus::Warn
        );
        assert_eq!(
            key_check(KeyState::Present("engine.key".into()), Ok(vec![])).status,
            CheckStatus::Pass
        );
        assert_eq!(
            key_check(
                KeyState::Invalid("ACL invalid".into()),
                Ok(vec!["Settings".into()])
            )
            .status,
            CheckStatus::Fail
        );
        let row = key_check(
            KeyState::Present("engine.key".into()),
            Ok(vec!["preset example".into()]),
        );
        assert_eq!(row.status, CheckStatus::Warn);
        assert!(row.detail.contains("preset example"));
        assert_eq!(
            key_check(
                KeyState::Present("engine.key".into()),
                Err("presets unreadable".into())
            )
            .status,
            CheckStatus::Warn
        );
    }

    #[test]
    fn literal_key_detection_never_puts_secret_values_in_a_row() {
        for args in [
            vec!["--api-key", "test-secret"],
            vec!["--api-key=test-secret"],
        ] {
            let args: Vec<_> = args.into_iter().map(String::from).collect();
            assert!(has_literal_key(&args));
            let row = key_check(KeyState::Missing, Ok(vec!["Settings".into()]));
            assert!(!format!("{row:?}").contains("test-secret"));
        }
        assert!(!has_literal_key(&[
            "--api-key-file".into(),
            "C:\\keys\\engine.key".into()
        ]));
        assert!(!has_literal_key(&[
            "--api-key-file=C:\\keys\\engine.key".into()
        ]));
    }

    #[test]
    fn custom_key_files_warn_without_disclosing_their_argument_values() {
        for args in [
            vec!["--api-key-file", "C:\\private\\missing.key"],
            vec!["--api-key-file=C:\\private\\missing.key"],
        ] {
            let args: Vec<_> = args.into_iter().map(String::from).collect();
            let option = authentication_override(&args).unwrap();
            let row = key_check(
                KeyState::Present("engine.key".into()),
                Ok(vec![format!("Settings ({option})")]),
            );
            assert_eq!(row.status, CheckStatus::Warn);
            assert!(row.detail.contains("unverified override"));
            assert!(!format!("{row:?}").contains("private"));
        }
    }
}
