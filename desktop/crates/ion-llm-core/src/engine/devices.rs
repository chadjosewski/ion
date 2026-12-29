//! Names reported by the selected engine, never OS GPU indices or admission data.
#![cfg_attr(target_os = "macos", allow(dead_code, unused_imports))]
use super::launch::{EnvChange, PreparedLaunch, Resolved};
use crate::commands::server::ServerConfig;
use crate::{IonError, IonResult};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub(crate) struct EngineDevice {
    pub name: String,
    pub description: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct EngineDevices {
    pub(crate) devices: Vec<EngineDevice>,
}

fn error(message: &str) -> IonError {
    IonError::validation(message.into())
}

fn discovery_failure(message: &str, retryable: bool) -> IonError {
    let action = if retryable {
        "Retry device discovery. If it fails again, run Doctor."
    } else {
        "Run Doctor to check the selected engine and its runtime."
    };
    IonError::upstream(format!("{message} {action}"), retryable)
}

const OUTPUT_LIMIT: usize = 64 * 1024;

/// Diagnostic process: hidden, bounded, and deliberately outside engine jobs.
#[cfg(any(not(target_os = "macos"), test))]
fn diagnostic(command: &mut Command, timeout: Duration) -> IonResult<String> {
    use std::io::Read;
    fn read(
        pipe: impl Read + Send + 'static,
    ) -> std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let result = pipe
                .take((OUTPUT_LIMIT + 1) as u64)
                .read_to_end(&mut bytes)
                .map(|_| bytes);
            let _ = tx.send(result);
        });
        rx
    }
    crate::process::hide_console(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| {
            use std::io::ErrorKind;
            let retryable = matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
                || (cfg!(unix) && error.raw_os_error() == Some(26)); // ETXTBSY
            discovery_failure("Cannot run the engine device diagnostic.", retryable)
        })?;
    let stdout = read(child.stdout.take().unwrap());
    let stderr = read(child.stderr.take().unwrap());
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            outcome => {
                let _ = child.kill();
                let _ = child.wait();
                let message = if outcome.is_ok() {
                    "The engine device diagnostic timed out."
                } else {
                    "The engine device diagnostic could not finish."
                };
                return Err(discovery_failure(message, true));
            }
        }
    };
    let collect = |rx: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>| -> IonResult<Vec<u8>> {
        let bytes = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|error| {
                use std::sync::mpsc::RecvTimeoutError;
                let message = match error {
                    RecvTimeoutError::Timeout => "The engine device diagnostic timed out.",
                    RecvTimeoutError::Disconnected => "Cannot read the engine device diagnostic.",
                };
                discovery_failure(message, true)
            })?
            .map_err(|_| discovery_failure("Cannot read the engine device diagnostic.", true))?;
        if bytes.len() > OUTPUT_LIMIT {
            return Err(discovery_failure(
                "Engine device diagnostic output is too large.",
                false,
            ));
        }
        Ok(bytes)
    };
    let mut bytes = collect(stdout)?;
    bytes.push(b'\n');
    bytes.extend(collect(stderr)?);
    if !status.success() {
        return Err(discovery_failure(
            "The engine device diagnostic failed.",
            false,
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| discovery_failure("The engine device diagnostic is not valid text.", false))
}

fn parse(text: &str) -> IonResult<EngineDevices> {
    let malformed = || {
        discovery_failure(
            "The engine returned a malformed or ambiguous device inventory.",
            false,
        )
    };
    let mut lines = text.lines();
    let mut found = false;
    let mut devices = Vec::new();
    let mut names = BTreeSet::new();
    let mut empty = false;
    while let Some(line) = lines.next() {
        if line.trim() != "Available devices:" {
            continue;
        }
        if found {
            return Err(malformed());
        }
        found = true;
        for line in lines.by_ref() {
            if !line.starts_with([' ', '\t']) {
                if line.trim() == "Available devices:" {
                    return Err(malformed());
                }
                break;
            }
            let line = line.trim();
            if line == "(none)" {
                if empty || !devices.is_empty() {
                    return Err(malformed());
                }
                empty = true;
                continue;
            }
            let (name, description) = line.split_once(": ").ok_or_else(malformed)?;
            if empty || !valid_name(name) || name == "none" || !names.insert(name.to_owned()) {
                return Err(malformed());
            }
            // Pinned output appends volatile memory totals; do not expose them.
            let (description, memory) = description.rsplit_once(" (").ok_or_else(malformed)?;
            let memory = memory.strip_suffix(" MiB free)").ok_or_else(malformed)?;
            let (total, free) = memory.split_once(" MiB, ").ok_or_else(malformed)?;
            if total.parse::<u64>().is_err()
                || free.parse::<u64>().is_err()
                || description.is_empty()
                || description.chars().any(char::is_control)
            {
                return Err(malformed());
            }
            devices.push(EngineDevice {
                name: name.into(),
                description: description.into(),
            });
        }
    }
    if !found || (!empty && devices.is_empty()) {
        return Err(malformed());
    }
    Ok(EngineDevices { devices })
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, ',' | '='))
}

#[cfg(not(target_os = "macos"))]
fn probe(
    bin: &Path,
    changes: &[EnvChange],
    inherited: Option<&[(String, String)]>,
    timeout: Duration,
) -> IonResult<EngineDevices> {
    let mut command = Command::new(bin);
    super::llamacpp::apply_platform_env(&mut command);
    if let Some(inherited) = inherited {
        // Do not let an environment change between resolution and this probe
        // change the engine's GPU visibility.
        for (name, _) in std::env::vars_os() {
            if relevant_env(&name.to_string_lossy()) {
                command.env_remove(name);
            }
        }
        for (name, value) in inherited {
            command.env(name, value);
        }
    }
    for change in changes {
        change.apply(&mut command);
    }
    command.arg("--list-devices");
    parse(&diagnostic(&mut command, timeout)?)
}

fn relevant_env(name: &str) -> bool {
    !super::launch::inherited_env("llamacpp", [(name.into(), "".into())]).is_empty()
}

/// The build number `bin --version` prints.
#[cfg(not(target_os = "macos"))]
pub(super) fn engine_build(bin: &Path) -> IonResult<u32> {
    let mut command = Command::new(bin);
    super::llamacpp::apply_platform_env(&mut command);
    command.arg("--version");
    let text = diagnostic(&mut command, Duration::from_secs(3))?;
    crate::commands::doctor::engine_build_number(&text).ok_or_else(|| {
        discovery_failure(
            "Cannot identify the engine build for device placement.",
            false,
        )
    })
}

#[cfg(not(target_os = "macos"))]
pub(super) fn qualified_tensor_split(bin: &Path) -> IonResult<bool> {
    Ok(engine_build(bin)? == 12110)
}

pub async fn get_engine_devices(state: crate::AppState) -> IonResult<EngineDevices> {
    #[cfg(target_os = "macos")]
    {
        let _ = state;
        Err(error(
            "Engine device selection is unavailable for MLX. Use MLX's automatic device placement.",
        ))
    }
    #[cfg(not(target_os = "macos"))]
    let root = state.data_root.clone();
    #[cfg(not(target_os = "macos"))]
    tokio::task::spawn_blocking(move || {
        let settings = crate::commands::settings::get_settings_sync(&root)?;
        let binary =
            super::llamacpp::resolve_llama_server(&root, settings.llama_server_path.as_deref())?;
        probe(&binary.path, &[], None, Duration::from_secs(5))
    })
    .await
    .map_err(|_| {
        IonError::internal(
            "Engine device discovery stopped. Retry discovery or restart ion.".into(),
        )
    })?
}

fn effective_env<'a>(resolved: &'a Resolved, expected: &str) -> Option<&'a str> {
    let matches = |name: &str| {
        if cfg!(windows) {
            name.eq_ignore_ascii_case(expected)
        } else {
            name == expected
        }
    };
    let mut value = resolved
        .inherited
        .iter()
        .find(|(name, _)| matches(name))
        .map(|(_, value)| value.as_str());
    for change in &resolved.env {
        match change {
            EnvChange::Set(name, next) if matches(name) => value = Some(next),
            EnvChange::Remove(name) if matches(name) => value = None,
            _ => {}
        }
    }
    value
}

fn validate_inventory(
    resolved: &Resolved,
    words: &[String],
    grammar: &super::option_grammar::OptionGrammar,
    options: &super::advanced::AdvancedOptions,
    inventory: &EngineDevices,
) -> IonResult<()> {
    validate_values(
        words,
        grammar,
        options,
        Some(inventory),
        [
            effective_env(resolved, "LLAMA_ARG_DEVICE"),
            effective_env(resolved, "LLAMA_ARG_TENSOR_SPLIT"),
            effective_env(resolved, "LLAMA_ARG_MAIN_GPU"),
            effective_env(resolved, "LLAMA_ARG_SPLIT_MODE"),
        ],
        resolved.config_files.iter().any(|(_, present)| *present),
    )
}

pub(super) fn validate_portable(
    words: &[String],
    grammar: &super::option_grammar::OptionGrammar,
    options: &super::advanced::AdvancedOptions,
) -> IonResult<()> {
    validate_values(words, grammar, options, None, [None; 4], true)
}

fn validate_values(
    words: &[String],
    grammar: &super::option_grammar::OptionGrammar,
    options: &super::advanced::AdvancedOptions,
    inventory: Option<&EngineDevices>,
    inherited: [Option<&str>; 4],
    has_ini: bool,
) -> IonResult<()> {
    let [mut selected, mut weights, mut main, mut mode] = inherited;
    let mut at = 0;
    while at < words.len() {
        let Some(spec) = grammar.lookup(&words[at]) else {
            if inventory.is_none() {
                break;
            }
            return Err(error(
                "Cannot verify device placement through an unknown engine option. Review Extra arguments for options supported by this engine.",
            ));
        };
        let end = at + 1 + usize::from(spec.arity);
        if end > words.len() {
            return Err(error(
                "Cannot verify incomplete device placement arguments. Supply the required option values.",
            ));
        }
        if spec.arity == 1 {
            let value = Some(words[at + 1].as_str());
            if spec.names.iter().any(|name| name == "--device") {
                selected = value;
            }
            if spec.names.iter().any(|name| name == "--tensor-split") {
                weights = value;
            }
            if spec.names.iter().any(|name| name == "--main-gpu") {
                main = value;
            }
            if spec.names.iter().any(|name| name == "--split-mode") {
                mode = value;
            }
        }
        at = end;
    }
    if options.tensor_split.is_some() && mode == Some("none") {
        return Err(error(
            "Tensor split weights are not used in split mode none. Clear the weights or choose another split mode.",
        ));
    }
    if options.main_gpu.is_some() && mode.is_some_and(|mode| mode != "none") {
        return Err(error("Select split mode none before setting Main GPU; other modes are not qualified for this control."));
    }
    if options.main_gpu.is_some() && options.tensor_split.is_some() {
        return Err(error("Main GPU requires split mode none, which does not use Tensor split weights. Choose one placement control."));
    }
    let Some(selected) = selected else {
        if mode == Some("none")
            && options.tensor_split.is_none()
            && main
                .and_then(|value| value.parse::<i32>().ok())
                .is_some_and(|index| index < 0)
        {
            // Negative main GPU clears even the automatic device list.
            return Ok(());
        }
        if inventory.is_none() {
            return Ok(());
        }
        return Err(error("Select an explicit ordered engine device list before setting Tensor split or Main GPU; automatic device order is not verified."));
    };
    let selected = selected.split(',').collect::<Vec<_>>();
    let cpu = selected == ["none"];
    let mut unique = BTreeSet::new();
    if selected.is_empty()
        || selected.len() > 16
        || selected
            .iter()
            .any(|name| !valid_name(name) || !unique.insert(*name))
    {
        return Err(error(
            "Select a nonempty ordered list of distinct engine device names.",
        ));
    }
    if !cpu
        && inventory.is_some_and(|inventory| {
            selected
                .iter()
                .any(|name| !inventory.devices.iter().any(|device| device.name == *name))
        })
    {
        return Err(error(
            "A selected engine device is no longer available. Refresh the engine device list.",
        ));
    }
    let mode = mode.or(if has_ini { None } else { Some("layer") });
    if inventory.is_some() && has_ini {
        if mode.is_none() {
            return Err(error("Set an explicit Split mode to verify device placement with inherited engine configuration."));
        }
        if !cpu && mode == Some("none") && main.is_none() {
            return Err(error("Set an explicit Main GPU to verify the selected device order with inherited engine configuration."));
        }
        if !cpu && mode != Some("none") && weights.is_none() {
            return Err(error("Set explicit Tensor split weights to verify device placement with inherited engine configuration; all zero weights retain automatic distribution."));
        }
    }
    if cpu && mode == Some("tensor") {
        return Err(error("Tensor split mode requires at least one offload device. Select an offload device or change the split mode."));
    }
    if options.tensor_split.is_some() || (weights.is_some() && !cpu && mode != Some("none")) {
        if cpu || mode == Some("none") {
            return Err(error(
                "Tensor split needs offload devices and a split mode that uses multiple devices. Select compatible devices and a split mode, or clear the weights.",
            ));
        }
        if mode.is_none() && inventory.is_some() {
            return Err(error("Set an explicit split mode to verify Tensor split with inherited engine configuration."));
        }
        let weights = weights
            .ok_or_else(|| {
                error("Cannot verify the final Tensor split. Set explicit Tensor split weights.")
            })?
            .split([',', '/'])
            .filter(|part| !part.is_empty())
            .map(str::parse::<f64>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| {
                error("Cannot verify the final Tensor split. Enter numeric Tensor split weights.")
            })?;
        let mut sum = 0.0f32;
        if weights.is_empty()
            || weights.len() >= 16
            || weights.len() > selected.len()
            || weights.iter().any(|weight| {
                let scalar = *weight as f32;
                sum += scalar;
                !weight.is_finite()
                    || !scalar.is_finite()
                    || *weight < 0.0
                    || (*weight != 0.0 && scalar == 0.0)
                    || !sum.is_finite()
            })
        {
            return Err(error("Tensor split must contain at most one finite nonnegative weight per selected device, with fewer than 16 weights and a finite sum."));
        }
    }
    if options.main_gpu.is_some() || (!cpu && main.is_some() && mode == Some("none")) {
        let index = main
            .and_then(|value| value.parse::<i32>().ok())
            .ok_or_else(|| {
                error("Cannot verify the final Main GPU. Enter an integer device index.")
            })?;
        if mode != Some("none") && (mode.is_some() || inventory.is_some()) {
            return Err(error("Select split mode none before setting Main GPU; other modes are not qualified for this control."));
        }
        if index < 0 {
            if mode != Some("none") && (mode.is_some() || inventory.is_some()) {
                return Err(error(
                    "A negative Main GPU selects CPU-only placement only in split mode none. Select split mode none or choose a device index.",
                ));
            }
            if options.tensor_split.is_some() {
                return Err(error(
                    "Tensor split cannot be combined with CPU-only Main GPU placement. Clear the weights or select an offload device.",
                ));
            }
        } else if cpu || index as usize >= selected.len() {
            return Err(error(
                "Main GPU must index the selected engine device list. Choose an index from that list.",
            ));
        }
    }
    Ok(())
}

/// Recheck only requested typed placement against the final advisor-adjusted
/// command and a fresh inventory from that exact resolved executable.
pub(crate) async fn validate(
    resolved: &std::sync::Arc<Resolved>,
    prepared: &PreparedLaunch,
    config: &ServerConfig,
    deadline: Instant,
) -> IonResult<()> {
    let Some(options) = config.advanced.as_deref().filter(|options| {
        options.devices.is_some() || options.tensor_split.is_some() || options.main_gpu.is_some()
    }) else {
        return Ok(());
    };
    if resolved.engine != "llamacpp" {
        return Err(error(
            "Engine device placement is unavailable for this engine. Clear the device placement options.",
        ));
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (prepared, deadline, options);
        Err(error(
            "Engine device placement is unavailable for MLX. Clear the device placement options.",
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let grammar = prepared.grammar.clone().ok_or_else(|| {
            discovery_failure("Cannot verify engine device option grammar.", false)
        })?;
        let words = prepared
            .command
            .as_std()
            .get_args()
            .map(|word| {
                word.to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| error("Cannot verify engine device arguments. Use valid UTF-8 for paths and launch options."))
            })
            .collect::<IonResult<Vec<_>>>()?;
        let resolved = resolved.clone();
        let options = options.clone();
        let timeout = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(5));
        if timeout.is_zero() {
            return Err(discovery_failure(
                "Engine device verification deadline expired.",
                true,
            ));
        }
        tokio::task::spawn_blocking(move || {
            let inventory = probe(
                &resolved.program,
                &resolved.env,
                Some(&resolved.inherited),
                timeout,
            )?;
            validate_inventory(&resolved, &words, &grammar, &options, &inventory)
        })
        .await
        .map_err(|_| {
            IonError::internal(
                "Engine device verification stopped. Retry the launch or restart ion.".into(),
            )
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::super::{advanced::AdvancedOptions, option_grammar::OptionGrammar};
    use super::*;
    const INVENTORY: &str = "backend diagnostic\nAvailable devices:\n  CUDA0: Example GPU (8192 MiB, 7000 MiB free)\n  CUDA1: Other GPU (8192 MiB, 6000 MiB free)\n";
    fn grammar() -> OptionGrammar {
        OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt")).unwrap()
    }
    fn check(options: AdvancedOptions, words: &[&str]) -> IonResult<()> {
        let mut resolved = super::super::launch::test_resolved();
        resolved.inherited.clear();
        resolved.env.clear();
        validate_inventory(
            &resolved,
            &words.iter().map(|word| (*word).into()).collect::<Vec<_>>(),
            &grammar(),
            &options,
            &parse(INVENTORY).unwrap(),
        )
    }

    #[test]
    fn inventory_is_exact_unique_and_excludes_memory_information() {
        let inventory = parse(INVENTORY).unwrap();
        assert_eq!(
            inventory.devices[0],
            EngineDevice {
                name: "CUDA0".into(),
                description: "Example GPU".into()
            }
        );
        assert_eq!(
            parse("Available devices:\n  (none)\n")
                .unwrap()
                .devices
                .len(),
            0
        );
        for malformed in [
            "", "Available devices:\n", "Available devices:\n  CUDA0: GPU\n",
            "Available devices:\n  (none)\n  CUDA0: GPU (1 MiB, 1 MiB free)\n",
            "Available devices:\n  CUDA0: GPU (1 MiB, 1 MiB free)\n  CUDA0: GPU (1 MiB, 1 MiB free)\n",
            "Available devices:\n  (none)\nAvailable devices:\n  (none)\n",
        ] { assert!(parse(malformed).is_err(), "{malformed}"); }
    }

    #[test]
    fn explicit_order_controls_index_and_weight_validation() {
        let options = AdvancedOptions {
            devices: Some(vec!["CUDA1".into(), "CUDA0".into()]),
            tensor_split: Some(vec![3.0, 1.0]),
            ..Default::default()
        };
        assert!(check(options.clone(), &["--device", "CUDA1,CUDA0", "-ts", "3,1"]).is_ok());
        assert!(check(options.clone(), &["--device", "CUDA1", "-ts", "3,1"]).is_err());
        assert!(check(options.clone(), &["--device", "none", "-ts", "0"]).is_err());
        assert!(check(options.clone(), &["--device", "CUDA7", "-ts", "1"]).is_err());
        assert!(check(options.clone(), &["--device", "CUDA1,CUDA1", "-ts", "1,1"]).is_err());
        assert!(check(options.clone(), &["--device", "CUDA1,CUDA0", "-ts", "0,0"]).is_ok());
        assert!(check(
            options.clone(),
            &["--device", "CUDA1,CUDA0", "-ts", "NaN,1"]
        )
        .is_err());
        assert!(check(options.clone(), &["--alias", "--device", "-ts", "1"]).is_err());
        assert!(check(options, &["-ts", "1"]).is_err());
        for index in [-1, i32::MIN, 0, 1] {
            let options = AdvancedOptions {
                main_gpu: Some(index),
                ..Default::default()
            };
            assert!(check(
                options,
                &[
                    "--device",
                    "CUDA1,CUDA0",
                    "-sm",
                    "none",
                    "-mg",
                    &index.to_string()
                ]
            )
            .is_ok());
        }
        assert!(check(
            AdvancedOptions {
                main_gpu: Some(2),
                ..Default::default()
            },
            &["--device", "CUDA1,CUDA0", "-sm", "none", "-mg", "2"]
        )
        .is_err());
    }

    #[test]
    fn typed_devices_recheck_related_effective_extra_settings() {
        let options = AdvancedOptions {
            devices: Some(vec!["CUDA0".into()]),
            ..Default::default()
        };
        assert!(check(
            options.clone(),
            &["-dev", "none", "-sm", "tensor", "-fa", "on"]
        )
        .is_err());
        assert!(check(
            options.clone(),
            &["-dev", "CUDA0", "-sm", "none", "-mg", "1"]
        )
        .is_err());
        assert!(check(
            options.clone(),
            &["-dev", "CUDA0", "-sm", "none", "-mg", "1", "-mg", "0"]
        )
        .is_ok());
        assert!(check(
            options.clone(),
            &["-dev", "CUDA0", "-sm", "none", "-mg", "-2"]
        )
        .is_ok());
        assert!(check(options.clone(), &["-dev", "CUDA0", "-ts", "1,1"]).is_err());
        assert!(check(options, &["-dev", "none", "-sm", "layer"]).is_ok());
    }

    #[test]
    fn negative_main_gpu_needs_no_automatic_device_order() {
        let options = AdvancedOptions {
            main_gpu: Some(-1),
            ..Default::default()
        };
        assert!(check(options.clone(), &["-mg", "-1", "-sm", "none"]).is_ok());
        assert!(check(options.clone(), &["-mg", "-1", "-sm", "none", "-ts", "1,1"]).is_ok());
        assert!(check(
            options.clone(),
            &["-mg", "-1", "-sm", "none", "-dev", "CUDA7"]
        )
        .is_err());
        assert!(check(options.clone(), &["-mg", "-1"]).is_err());
        assert!(check(options, &["-mg", "-1", "-sm", "row"]).is_err());
    }

    #[test]
    fn final_tensor_split_rejects_nonzero_underflow() {
        let options = AdvancedOptions {
            tensor_split: Some(vec![1.0]),
            ..Default::default()
        };
        assert!(check(options, &["-dev", "CUDA0", "-ts", "1e-300"]).is_err());
    }

    #[test]
    fn live_opaque_ini_requires_only_relevant_explicit_dependencies() {
        let mut resolved = super::super::launch::test_resolved();
        resolved.inherited.clear();
        resolved.env.clear();
        resolved
            .config_files
            .push(("/example/config.ini".into(), true));
        let options = AdvancedOptions {
            devices: Some(vec!["CUDA0".into()]),
            ..Default::default()
        };
        for (words, accepted) in [
            (vec!["-dev", "CUDA0"], false),
            (vec!["-dev", "none"], false),
            (vec!["-dev", "CUDA0", "-sm", "none"], false),
            (vec!["-dev", "CUDA0", "-sm", "none", "-mg", "0"], true),
            (vec!["-dev", "none", "-sm", "none"], true),
            (vec!["-dev", "CUDA0", "-sm", "layer", "-ts", "0"], true),
        ] {
            let words = words.into_iter().map(String::from).collect::<Vec<_>>();
            assert_eq!(
                validate_inventory(
                    &resolved,
                    &words,
                    &grammar(),
                    &options,
                    &parse(INVENTORY).unwrap()
                )
                .is_ok(),
                accepted,
                "{words:?}"
            );
        }
    }

    #[test]
    fn device_assignment_observes_environment_ini_and_later_cli() {
        let mut resolved = super::super::launch::test_resolved();
        resolved.inherited = vec![("LLAMA_ARG_DEVICE".into(), "CUDA1,CUDA0".into())];
        resolved.env.clear();
        resolved
            .config_files
            .push(("/example/config.ini".into(), true));
        let options = AdvancedOptions {
            tensor_split: Some(vec![1.0, 1.0]),
            ..Default::default()
        };
        let words = ["-sm", "layer", "-ts", "1,1"].map(String::from);
        assert!(validate_inventory(
            &resolved,
            &words,
            &grammar(),
            &options,
            &parse(INVENTORY).unwrap()
        )
        .is_ok());
        resolved
            .env
            .push(EnvChange::Set("LLAMA_ARG_DEVICE".into(), "none".into()));
        assert!(validate_inventory(
            &resolved,
            &words,
            &grammar(),
            &options,
            &parse(INVENTORY).unwrap()
        )
        .is_err());
        let words = ["-dev", "CUDA0,CUDA1", "-sm", "layer", "-ts", "1,1"].map(String::from);
        assert!(validate_inventory(
            &resolved,
            &words,
            &grammar(),
            &options,
            &parse(INVENTORY).unwrap()
        )
        .is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn diagnostic_bounds_output_and_time_without_engine_process_wrapper() {
        let cmd = || Command::new(crate::process::system32("cmd.exe").unwrap());
        assert!(diagnostic(
            cmd().args(["/D", "/C", "echo inventory"]),
            Duration::from_secs(3)
        )
        .unwrap()
        .contains("inventory"));
        assert!(diagnostic(
            cmd().args([
                "/D",
                "/C",
                "for /L %i in (1,1,20000) do @echo output-output"
            ]),
            Duration::from_secs(3)
        )
        .is_err());
        let start = Instant::now();
        assert!(diagnostic(
            cmd().args(["/D", "/C", "for /L %i in (1,1,10000000) do @rem wait"]),
            Duration::from_millis(30)
        )
        .is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
