//! Bind admission shared by the desktop and unattended launcher.
//!
//! A confirmation authorizes a specific non-loopback host. It is not an
//! authentication substitute, and it never authorizes a later edited host.

use std::net::{IpAddr, Ipv6Addr};

use crate::commands::presets::Preset;
use crate::commands::server::ServerConfig;
use crate::engine::option_grammar::OptionGrammar;
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardDecision {
    Allowed,
    ConfirmNonloopback,
}

/// Classify addresses without DNS, whitespace normalization or URL parsing.
pub(crate) fn is_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Some(inner) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().is_ok_and(|ip| ip.is_loopback());
    }
    host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn admission(host: &str, confirmed: bool, mlx: bool) -> IonResult<GuardDecision> {
    if is_loopback(host) {
        return Ok(GuardDecision::Allowed);
    }
    if mlx {
        return Err(IonError::validation(
            "MLX serving is limited to loopback because its server has no engine API-key option. Set the host to localhost or a loopback IP address."
                .into(),
        ));
    }
    Ok(if confirmed {
        GuardDecision::Allowed
    } else {
        GuardDecision::ConfirmNonloopback
    })
}

/// This must precede state changes, port probes and command preparation.
/// An unconfirmed request reads no settings and creates no key or files.
pub(crate) fn validate_launch(
    root: &DataRoot,
    config: &ServerConfig,
    confirmed: bool,
) -> IonResult<GuardDecision> {
    let decision = admission(&config.host, confirmed, cfg!(target_os = "macos"))?;
    if decision == GuardDecision::ConfirmNonloopback || is_loopback(&config.host) {
        return Ok(decision);
    }
    #[cfg(target_os = "macos")]
    let _ = root;
    #[cfg(not(target_os = "macos"))]
    {
        let settings = crate::commands::settings::get_settings_sync(root)?;
        if let Some(args) = explicit_key_args(config, settings.extra_args.as_deref())? {
            require_key(&args, None)?;
        }
    }
    Ok(GuardDecision::Allowed)
}

/// The words a remote launch's key check reads: `settings_extra`, Settings'
/// extra arguments, then the launch's own. `None` when the check has nothing
/// to verify: on Windows and Linux, words without a key option.
#[cfg(not(target_os = "macos"))]
pub(crate) fn explicit_key_args(
    config: &ServerConfig,
    settings_extra: Option<&str>,
) -> IonResult<Option<Vec<String>>> {
    let mut args =
        crate::engine::llamacpp::parse_extra_args(settings_extra.unwrap_or(""), "Settings")?;
    args.extend(crate::engine::llamacpp::parse_extra_args(
        config.extra_args.as_deref().unwrap_or(""),
        "Home's Options or a saved setup",
    )?);
    // llama.cpp injects a protected canonical file if the explicit arguments
    // are absent or ambiguous. The prepared command is checked again before
    // spawn, after that injection and after any intervening Settings edit,
    // with the binary's option grammar when ion read one. This check runs
    // before any --help, so ion's built-in option table applies.
    #[cfg(any(windows, target_os = "linux"))]
    if !has_key_argument(&args) {
        return Ok(None);
    }
    Ok(Some(args))
}

/// Why ion never serves on `host`, if it does not: MLX serves on loopback
/// only, so on macOS every other address is a problem.
pub(crate) fn bind_problem(host: &str) -> Option<String> {
    admission(host, true, cfg!(target_os = "macos"))
        .err()
        .map(|e| e.detail())
}

/// Why the launch's own key option fails the key check a remote start makes
/// (`validate_launch`), with `settings_extra` as Settings' extra arguments.
/// `Ok(None)` on loopback, on macOS (`bind_problem` covers it), and on
/// Windows and Linux when the arguments carry no key option, since ion then
/// adds its own key file. Arguments that cannot be split stay an error.
pub(crate) fn remote_key_problem(
    config: &ServerConfig,
    settings_extra: Option<&str>,
) -> IonResult<Option<String>> {
    if is_loopback(&config.host) {
        return Ok(None);
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(args) = explicit_key_args(config, settings_extra)? {
        return Ok(require_key(&args, None).err().map(|e| e.detail()));
    }
    #[cfg(target_os = "macos")]
    let _ = settings_extra;
    Ok(None)
}

/// The final command, rather than a previous Settings snapshot, must carry
/// authentication. Call immediately before spawning any remote-bound engine,
/// with the option grammar of the binary it runs (`PreparedLaunch::grammar`);
/// without one, ion's built-in option table applies.
pub(crate) fn validate_prepared_command(
    config: &ServerConfig,
    command: &tokio::process::Command,
    grammar: Option<&OptionGrammar>,
) -> IonResult<()> {
    if is_loopback(&config.host) {
        return Ok(());
    }
    admission(&config.host, true, cfg!(target_os = "macos"))?;
    let args = command
        .as_std()
        .get_args()
        .map(|arg| {
            arg.to_str().map(str::to_owned).ok_or_else(|| {
                IonError::validation(
                    "Cannot verify authentication for non-UTF-8 engine arguments. Use valid UTF-8 for paths and launch options.".into(),
                )
            })
        })
        .collect::<IonResult<Vec<_>>>()?;
    require_key(&args, grammar)
}

/// Autostart cannot ask a user at sign-in. Re-read the preset and require its
/// persisted confirmation to match the host being launched on every run. What
/// its options turn on needs an answer too (`option_guard`).
pub(crate) fn validate_preset_for_autostart(
    root: &DataRoot,
    preset: &Preset,
    config: &ServerConfig,
) -> IonResult<()> {
    validate_preset_binding(root, preset, config)?;
    crate::option_guard::validate_for_autostart(root, preset)
}

/// The network part alone, for the launcher: it checks the options on the
/// prepared command, once the drives with its files are there.
pub(crate) fn validate_preset_binding(
    root: &DataRoot,
    preset: &Preset,
    config: &ServerConfig,
) -> IonResult<()> {
    if preset.host != config.host {
        return Err(IonError::validation(
            "The launch host differs from its bound preset. Open the preset in ion and save it with the intended host.".into(),
        ));
    }
    if !is_loopback(&config.host) && !preset_confirmation_matches(preset) {
        return Err(IonError::validation(
            "Non-loopback preset has no confirmation for this host. Open the preset in ion and confirm the bind before enabling autostart.".into(),
        ));
    }
    match validate_launch(root, config, true)? {
        GuardDecision::Allowed => Ok(()),
        GuardDecision::ConfirmNonloopback => Err(IonError::validation(
            "Non-loopback confirmation is required. Open the preset in ion and confirm its host."
                .into(),
        )),
    }
}

pub(crate) fn preset_confirmation_matches(preset: &Preset) -> bool {
    preset.nonloopback_confirmed_host.as_deref() == Some(preset.host.as_str())
        && preset
            .nonloopback_confirmed_at
            .as_deref()
            .is_some_and(|timestamp| chrono::DateTime::parse_from_rfc3339(timestamp).is_ok())
}

fn require_key(args: &[String], grammar: Option<&OptionGrammar>) -> IonResult<()> {
    use std::io::Read;
    const MAX_KEY_FILE: u64 = 1024 * 1024;
    let missing = || {
        IonError::dependency(
            "Non-loopback serving requires a verifiable engine API key. Configure --api-key-file with a readable key file containing at least one nonblank line that does not start with '#', or use a loopback host.".into(),
        )
    };
    // Name the option the binary refuses, never a value: a value may be a key.
    let keys = scan_keys(args, grammar).map_err(|error| match error {
        KeyScanError::Unknown { option, inline_value: false } => IonError::validation(format!(
            "Cannot verify the engine key: this llama-server does not accept {option}. Review the engine version and launch options."
        )),
        KeyScanError::Unknown { option, inline_value: true } => IonError::validation(format!(
            "Cannot verify the engine key: this llama-server does not accept {option}=... Write the option and its value as two words."
        )),
        KeyScanError::Incomplete => IonError::validation(
            "Cannot verify the engine key with incomplete or unsupported launch options. Check that every option is supported and has its required value.".into(),
        ),
    })?;
    // Restrict remote admission to one authentication option. A CSV literal
    // still supports multiple keys; mixed/repeated file or literal options
    // otherwise need engine-version-specific precedence guarantees.
    if keys.is_empty() {
        return Err(missing());
    }
    if keys.len() > 1 {
        return Err(IonError::validation(
            "Non-loopback serving requires one authentication option. Keep a single --api-key or --api-key-file in the launch options.".into(),
        ));
    }
    for (option, value) in keys {
        if option == "--api-key" {
            return Ok(());
        }
        // Do not include the key or the command line in an error message.
        let file = std::fs::File::open(value).map_err(|_| missing())?;
        if !file.metadata().map_err(|_| missing())?.is_file() {
            return Err(missing());
        }
        let mut content = Vec::new();
        file.take(MAX_KEY_FILE + 1)
            .read_to_end(&mut content)
            .map_err(|_| missing())?;
        if content.len() as u64 > MAX_KEY_FILE || content.contains(&0) {
            return Err(missing());
        }
        // llama-server keeps a line as a key only when it is not empty and
        // does not start with '#', a comment; with no key left it serves
        // without authentication.
        if std::str::from_utf8(&content)
            .map_err(|_| missing())?
            .lines()
            .any(|line| !line.trim().is_empty() && !line.starts_with('#'))
        {
            return Ok(());
        }
    }
    Err(missing())
}

/// Whether `args` carry their own key option (`scan_keys`): a value named
/// --api-key is not a flag.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server takes a key option
pub(crate) fn has_key_argument_with(args: &[String], grammar: Option<&OptionGrammar>) -> bool {
    scan_keys(args, grammar).is_ok_and(|keys| !keys.is_empty())
}

/// `has_key_argument_with` on ion's built-in option table, for a check made
/// before the binary's `--help` is read.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server takes a key option
pub(crate) fn has_key_argument(args: &[String]) -> bool {
    has_key_argument_with(args, None)
}

/// The key options the key check knows, as llama-server names them. Its
/// messages also cut a word glued to a secret option
/// (`engine::launch::SECRET_OPTIONS`, see `shown_unknown`), and the launch
/// record never takes one of these for a secret option with a value glued on.
pub(crate) const KEY_OPTIONS: [&str; 2] = ["--api-key", "--api-key-file"];

/// Why `scan_keys` cannot list the key options in the arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyScanError {
    /// A word the binary's grammar does not know stands where an option
    /// belongs. `option` is the word, with the user information of its URLs
    /// redacted first (a password may hold `=`), up to any `=`, as
    /// `shown_unknown` shows it, or "a value with no option before it" for a
    /// word that does not start with `-`; `inline_value` is set for an option
    /// written `option=value`.
    Unknown { option: String, inline_value: bool },
    /// An option ion's built-in table does not know, a missing value, or a
    /// key value that proves no key.
    Incomplete,
}

/// The key options in `args`, `--api-key` or `--api-key-file` each with its
/// value, found by walking the words by arity: the binary's own when
/// `grammar` is given (llama.cpp's token rules: `_` counts as `-` in a word
/// that starts with `--`, and there is no `--option=value`), else ion's
/// built-in table. Scanning every word is unsafe: `--alias "--api-key"`
/// contains a value, not an authentication option.
pub(crate) fn scan_keys<'a>(
    args: &'a [String],
    grammar: Option<&OptionGrammar>,
) -> Result<Vec<(&'a str, &'a str)>, KeyScanError> {
    let Some(grammar) = grammar else {
        return key_arguments(args).ok_or(KeyScanError::Incomplete);
    };
    let mut index = 0;
    let mut found = Vec::new();
    while let Some(word) = args.get(index) {
        let Some(spec) = grammar.lookup(word) else {
            let dashed = word.starts_with('-');
            // `[redacted]` holds no '=', so no cut at '=' falls inside a URL's
            // user information.
            let redacted = crate::engine::launch::without_url_credentials(word);
            return Err(KeyScanError::Unknown {
                option: if dashed {
                    shown_unknown(
                        redacted
                            .split_once('=')
                            .map_or(redacted.as_str(), |(option, _)| option),
                    )
                } else {
                    "a value with no option before it".into()
                },
                inline_value: dashed && redacted.contains('='),
            });
        };
        let values = args
            .get(index + 1..index + 1 + usize::from(spec.arity))
            .ok_or(KeyScanError::Incomplete)?;
        index += 1 + values.len();
        // The grammar reads `--api_key` as `--api-key`, so compare its names.
        let key = KEY_OPTIONS
            .into_iter()
            .find(|key| spec.names.iter().any(|name| name == key));
        if let Some(option) = key {
            match values {
                [value] if proves_key(option, value) => found.push((option, value.as_str())),
                _ => return Err(KeyScanError::Incomplete),
            }
        }
    }
    Ok(found)
}

/// A word the key check names in a message, as the message shows it: with
/// the user information of its URLs redacted first
/// (`engine::launch::without_url_credentials`), so no cut can leave part of
/// one; then only up to its first whitespace or character that is not
/// `decision::showable`, so the message stays on one line and nothing in it
/// reorders or hides what it shows, and only up to the end of the longest key or
/// secret option it starts with (`KEY_OPTIONS`,
/// `engine::launch::SECRET_OPTIONS`), so a value glued to that option stays
/// hidden (`_` counts as `-` in a word that starts with `--`, as llama.cpp
/// reads it); with `…` added when anything was cut, then as
/// `decision::shown_text` writes it, which bounds its length.
fn shown_unknown(word: &str) -> String {
    use crate::launch_policy::decision::{showable, shown_text};
    let word = crate::engine::launch::without_url_credentials(word);
    let mut end = word
        .find(|c: char| c.is_whitespace() || !showable(c))
        .unwrap_or(word.len());
    let read = if word.starts_with("--") {
        word.replace('_', "-")
    } else {
        word.to_string()
    };
    // `read` has `word`'s length: '_' and '-' are one byte each.
    if let Some(key) = KEY_OPTIONS
        .into_iter()
        .chain(crate::engine::launch::SECRET_OPTIONS)
        .filter(|key| read.starts_with(key))
        .max_by_key(|key| key.len())
    {
        end = end.min(key.len());
    }
    let shown = if end < word.len() {
        format!("{}…", &word[..end])
    } else {
        word.to_string()
    };
    shown_text(&shown)
}

/// Whether `value`, given to the key option `option`, can hold a key: it is
/// not blank, does not start with `-` and holds no NUL. llama.cpp parses a
/// literal --api-key as CSV and ignores empty fields, so commas, quotes and
/// whitespace alone cannot prove one.
fn proves_key(option: &str, value: &str) -> bool {
    if value.trim().is_empty() || value.starts_with('-') || value.contains('\0') {
        return false;
    }
    option != "--api-key"
        || value
            .chars()
            .any(|c| c != ',' && c != '"' && !c.is_whitespace())
}

/// `scan_keys` on ion's built-in table. Recognize an explicit override only
/// when option boundaries are unambiguous. Unknown arities deliberately
/// retain the canonical key injection. This is a bounded supported grammar,
/// not a llama.cpp parser.
fn key_arguments(args: &[String]) -> Option<Vec<(&str, &str)>> {
    let mut index = 0;
    let mut found = Vec::new();
    while let Some(word) = args.get(index) {
        let (option, inline) = word
            .split_once('=')
            .map_or((word.as_str(), None), |(name, value)| (name, Some(value)));
        let key_option = KEY_OPTIONS.contains(&option);
        let arity = if key_option {
            Some(1)
        } else {
            match option {
                // ion's generated options, current recommendations, and common
                // single-value server options. Arity changes must be reviewed.
                "-m"
                | "--model"
                | "--host"
                | "--port"
                | "-c"
                | "--ctx-size"
                | "-ngl"
                | "--gpu-layers"
                | "--n-gpu-layers"
                | "-t"
                | "--threads"
                | "--threads-batch"
                | "--load-mode"
                | "-fa"
                | "--flash-attn"
                | "-fit"
                | "--fit"
                | "--fit-target"
                | "--fit-ctx"
                | "-a"
                | "--alias"
                | "--chat-template"
                | "--chat-template-file"
                | "--chat-template-kwargs"
                | "-ctk"
                | "--cache-type-k"
                | "-ctv"
                | "--cache-type-v"
                | "-np"
                | "--parallel"
                | "-b"
                | "--batch-size"
                | "-ub"
                | "--ubatch-size"
                | "--device"
                | "--main-gpu"
                | "--split-mode"
                | "--tensor-split"
                | "--mmproj"
                | "--mcp-servers-config"
                | "--cors-origins" => Some(1),
                "--log-prefix" | "--mlock" | "--mmap" | "--no-mmap" | "--jinja" | "--no-jinja"
                | "-cb" | "--cont-batching" | "-nocb" | "--no-cont-batching"
                | "--context-shift" | "--no-context-shift" | "--metrics" | "--slots"
                | "--no-slots" | "--webui" | "--no-webui" => Some(0),
                _ => None,
            }
        };
        match arity {
            Some(0) if inline.is_none() => index += 1,
            Some(1) => {
                let value = if let Some(value) = inline {
                    index += 1;
                    value
                } else {
                    let value = args.get(index + 1)?;
                    index += 2;
                    value.as_str()
                };
                if key_option {
                    if !proves_key(option, value) {
                        return None;
                    }
                    found.push((option, value));
                }
            }
            _ => return None,
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    fn config(host: &str) -> ServerConfig {
        ServerConfig {
            preset_id: None,
            model_path: "missing-test-model.gguf".into(),
            host: host.into(),
            port: 8080,
            ctx_size: None,
            n_gpu_layers: None,
            threads: None,
            extra_args: None,
            advanced: None,
            extensions: crate::launch_policy::ExtensionValues::new(),
        }
    }

    fn words(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).into()).collect()
    }

    #[test]
    fn loopback_is_numeric_or_exact_localhost_without_dns_or_trimming() {
        for host in [
            "127.0.0.1",
            "127.1.2.3",
            "127.255.255.255",
            "::1",
            "[::1]",
            "0:0:0:0:0:0:0:1",
            "[0:0:0:0:0:0:0:1]",
            "localhost",
            "LOCALHOST",
        ] {
            assert!(is_loopback(host), "{host}");
        }
        for host in [
            "",
            " ",
            " localhost",
            "localhost ",
            "localhost.",
            "127.1",
            "127.00.0.1",
            "127.0.0.256",
            "0.0.0.0",
            "::",
            "[::]",
            "192.0.2.15",
            "[127.0.0.1]",
            "localhost:8080",
            "127.0.0.1:8080",
            "::ffff:127.0.0.1",
            "local.example",
        ] {
            assert!(!is_loopback(host), "{host}");
        }
    }

    #[test]
    fn admission_refuses_remote_mlx_and_requires_explicit_llama_confirmation() {
        assert_eq!(
            admission("127.1.2.3", false, true).unwrap(),
            GuardDecision::Allowed
        );
        assert_eq!(
            admission("0.0.0.0", false, false).unwrap(),
            GuardDecision::ConfirmNonloopback
        );
        assert_eq!(
            admission("0.0.0.0", true, false).unwrap(),
            GuardDecision::Allowed
        );
        assert!(admission("0.0.0.0", false, true).is_err());
        assert!(admission("0.0.0.0", true, true).is_err());
    }

    #[test]
    fn first_remote_launch_is_rejected_before_reading_settings_or_model_files() {
        let (dir, root) = crate::paths::root_tests::temp_root("first-remote-launch");
        let result = validate_launch(&root, &config("0.0.0.0"), false);
        #[cfg(not(target_os = "macos"))]
        assert_eq!(result.unwrap(), GuardDecision::ConfirmNonloopback);
        #[cfg(target_os = "macos")]
        assert!(result.is_err());
        assert_eq!(
            validate_launch(&root, &config("127.0.0.1"), false).unwrap(),
            GuardDecision::Allowed
        );
        assert!(crate::paths::root_tests::files(dir.path()).is_empty());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_confirmed_remote_launch_reads_settings_under_a_fixed_root() {
        let (dir, root) = crate::paths::root_tests::temp_root("root-validate-launch");
        let state = crate::AppState::with_data_root(crate::Extensions::none(), root);
        let root = &state.data_root;
        assert_eq!(
            validate_launch(root, &config("0.0.0.0"), true).unwrap(),
            GuardDecision::Allowed
        );
        let missing = dir.path().join("missing.key");
        std::fs::create_dir_all(root.config_dir().unwrap()).unwrap();
        let extra = format!("--api-key-file {}", missing.display());
        std::fs::write(
            crate::paths::settings_path(root).unwrap(),
            serde_json::to_vec(&serde_json::json!({ "extra_args": extra })).unwrap(),
        )
        .unwrap();
        let error = validate_launch(root, &config("0.0.0.0"), true).unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap()["error"]["code"],
            "dependency.missing"
        );
        assert_eq!(
            crate::paths::root_tests::files(dir.path()),
            ["config/settings.json"]
        );
    }

    #[test]
    fn key_boundary_validation_does_not_accept_option_like_values_or_unknown_arity() {
        for args in [
            words(&["--alias", "--api-key"]),
            words(&["--api-key", ""]),
            words(&["--api-key= ,\"\" "]),
            words(&["--unknown", "--api-key", "synthetic-only"]),
            words(&["--api-key-file"]),
            words(&["--api-key", "synthetic-only", "--api-key="]),
        ] {
            assert!(!has_key_argument(&args));
            assert!(require_key(&args, None).is_err());
        }
        assert!(has_key_argument(&words(&[
            "--alias",
            "--api-key",
            "--api-key=synthetic-only"
        ])));
        assert!(require_key(&words(&["--api-key=synthetic-only"]), None).is_ok());
        // ion's own option before the user's key does not hide the key.
        assert!(has_key_argument(&words(&[
            "--cors-origins",
            "http://127.0.0.1:8080",
            "--api-key",
            "synthetic-only"
        ])));
    }

    #[test]
    fn remote_key_file_must_be_readable_nonempty_and_bounded() {
        let dir = TempDir::new("bind-key");
        let path = dir.path().join("key.txt");
        let args = words(&["--api-key-file", path.to_str().unwrap()]);
        let envelope = serde_json::to_value(require_key(&args, None).unwrap_err()).unwrap();
        assert_eq!(envelope["error"]["code"], "dependency.missing");
        let message = envelope["error"]["message"].as_str().unwrap();
        assert!(!message.contains(path.to_str().unwrap()));
        std::fs::write(&path, "\n \n").unwrap();
        assert!(require_key(&args, None).is_err());
        std::fs::write(&path, "synthetic-only\n").unwrap();
        assert!(require_key(&args, None).is_ok());
        std::fs::write(&path, "synthetic\0value").unwrap();
        assert!(require_key(&args, None).is_err());
        std::fs::write(&path, vec![b'x'; 1024 * 1024 + 1]).unwrap();
        assert!(require_key(&args, None).is_err());
    }

    #[test]
    fn a_key_file_of_comments_holds_no_key() {
        // llama-server skips empty lines and lines that start with '#', and
        // with no key left it serves without authentication.
        let dir = TempDir::new("bind-key-comments");
        let path = dir.path().join("key.txt");
        let args = words(&["--api-key-file", path.to_str().unwrap()]);
        let mut command = tokio::process::Command::new("does-not-exist-test-engine");
        command
            .args(["--host", "0.0.0.0", "--port", "8080"])
            .args(&args);
        std::fs::write(&path, "# only a comment\n\n").unwrap();
        let err = require_key(&args, None).unwrap_err().to_string();
        assert!(
            err.contains("requires a verifiable engine API key"),
            "{err}"
        );
        assert!(
            err.contains("nonblank line that does not start with '#'"),
            "{err}"
        );
        assert!(validate_prepared_command(&config("0.0.0.0"), &command, None).is_err());
        for content in ["# note\nsk-example\n", " #x"] {
            std::fs::write(&path, content).unwrap();
            assert!(require_key(&args, None).is_ok(), "{content:?}");
            #[cfg(not(target_os = "macos"))]
            assert!(
                validate_prepared_command(&config("0.0.0.0"), &command, None).is_ok(),
                "{content:?}"
            );
        }
    }

    #[test]
    fn remote_auth_rejects_multiple_key_options_before_accepting_any_key() {
        let dir = TempDir::new("bind-multiple-keys");
        let empty = dir.path().join("empty.key");
        let valid = dir.path().join("valid.key");
        std::fs::write(&empty, "").unwrap();
        std::fs::write(&valid, "synthetic-only\n").unwrap();
        for args in [
            words(&[
                "--api-key",
                "synthetic-only",
                "--api-key-file",
                empty.to_str().unwrap(),
            ]),
            words(&[
                "--api-key-file",
                valid.to_str().unwrap(),
                "--api-key-file",
                empty.to_str().unwrap(),
            ]),
            words(&["--api-key=synthetic-one", "--api-key=synthetic-two"]),
        ] {
            let envelope = serde_json::to_value(require_key(&args, None).unwrap_err()).unwrap();
            assert_eq!(envelope["error"]["code"], "validation.failed");
            assert!(!envelope["error"]["message"]
                .as_str()
                .unwrap()
                .contains("synthetic"));
        }
        assert!(require_key(&words(&["--api-key=synthetic-one,synthetic-two"]), None).is_ok());
    }

    #[test]
    fn prepared_command_checks_actual_auth_and_never_spawns() {
        let mut command = tokio::process::Command::new("does-not-exist-test-engine");
        command.args(["--host", "0.0.0.0", "--port", "8080"]);
        assert!(validate_prepared_command(&config("0.0.0.0"), &command, None).is_err());
        command.args(["--api-key", "synthetic-only"]);
        #[cfg(not(target_os = "macos"))]
        assert!(validate_prepared_command(&config("0.0.0.0"), &command, None).is_ok());
        #[cfg(target_os = "macos")]
        assert!(validate_prepared_command(&config("0.0.0.0"), &command, None).is_err());
        assert!(validate_prepared_command(&config("127.0.0.1"), &command, None).is_ok());
    }

    #[test]
    fn remote_key_checks_use_the_binary_grammar() {
        let grammar = crate::engine::option_grammar::OptionGrammar::from_help(include_str!(
            "engine/fixtures/llama-server-help-master.txt"
        ))
        .unwrap();
        let dir = crate::commands::models::test_dirs::TempDir::new("grammar-key");
        let key = dir.path().join("engine.key");
        std::fs::write(&key, "test-key\n").unwrap();
        let key = key.to_string_lossy().into_owned();
        let args = words(&[
            "--model",
            "m.gguf",
            "--host",
            "0.0.0.0",
            "--port",
            "8080",
            "--temp",
            "0.7",
            "--cache-ram",
            "4096",
            "--api-key-file",
            &key,
        ]);
        assert!(
            require_key(&args, None).is_err(),
            "the built-in table still refuses unlisted options"
        );
        assert!(require_key(&args, Some(&grammar)).is_ok());
        assert!(
            has_key_argument_with(&words(&["--api_key", "k"]), Some(&grammar))
                && !has_key_argument_with(&words(&["--api-key=k"]), Some(&grammar))
        );
        let err = require_key(
            &words(&["--tempp", "0.7", "--api-key-file", &key]),
            Some(&grammar),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--tempp") && !err.contains("0.7"), "{err}");
        assert!(
            !require_key(&words(&["--api-key=secret-value"]), Some(&grammar))
                .unwrap_err()
                .to_string()
                .contains("secret-value")
        );
    }

    #[test]
    fn a_word_the_key_check_names_shows_on_one_line_without_a_glued_key() {
        let grammar = crate::engine::option_grammar::OptionGrammar::from_help(include_str!(
            "engine/fixtures/llama-server-help-master.txt"
        ))
        .unwrap();
        let (long, run) = (format!("--{}", "x".repeat(200)), "x".repeat(65));
        // Extra arguments, what the message shows and what it must not.
        let cases = [
            // A value glued to a key option shows only up to the longest one.
            (
                "--api-keysk-example",
                "does not accept --api-key….",
                &["sk-example", "keysk"][..],
            ),
            (
                "--api_keysk-example",
                "does not accept --api_key….",
                &["sk-example", "keysk"],
            ),
            (
                "--api-key-filesecret",
                "does not accept --api-key-file….",
                &["filesecret"],
            ),
            (
                "--api_key_filex",
                "does not accept --api_key_file….",
                &["filex"],
            ),
            (
                "--api-keysk-example=x",
                "does not accept --api-key…=...",
                &["sk-example", "keysk"],
            ),
            // So does a token glued to a secret option the launch record hides.
            (
                "--hf-tokenhf_x",
                "does not accept --hf-token….",
                &["hf_x", "tokenhf"],
            ),
            ("-hfthf_x", "does not accept -hft….", &["hf_x", "hfthf"]),
            // URL user information is redacted before anything is cut.
            (
                "--model-url:https://u:p@h.invalid/m.gguf",
                "does not accept --model-url:https://[redacted]@h.invalid/m.gguf.",
                &["u:p@"],
            ),
            (
                "--hf-repohttps://u:p@h",
                "does not accept --hf-repohttps://[redacted]@h.",
                &["u:p@"],
            ),
            (
                "-xhttps://u:p@h",
                "does not accept -xhttps://[redacted]@h.",
                &["u:p@"],
            ),
            // Also when the user information holds '=', as base64 padding does.
            (
                "--model-url:https://u:p=@h.invalid/m",
                "does not accept --model-url:https://[redacted]@h.invalid/m.",
                &["//u", "u:p"],
            ),
            (
                "-xhttps://u:dG9r==@h",
                "does not accept -xhttps://[redacted]@h.",
                &["//u", "dG9r"],
            ),
            (
                "--hf-repohttps://u=x:p@h",
                "does not accept --hf-repohttps://[redacted]@h.",
                &["//u", "x:p"],
            ),
            // So does one with a bidirectional, zero-width or line separator
            // character, which could reorder or hide what the message shows.
            ("'--x\u{202e}y'", "does not accept --x….", &["\u{202e}"]),
            ("'--x\u{200b}y'", "does not accept --x….", &["\u{200b}"]),
            ("'--x\u{2028}y'", "does not accept --x….", &["\u{2028}"]),
            (
                "'--\u{202e}yek-ipa--'",
                "does not accept --….",
                &["\u{202e}", "yek-ipa"],
            ),
            // And any other format character: a soft hyphen, a deprecated
            // format control or a tag character.
            ("'--x\u{ad}y'", "does not accept --x….", &["\u{ad}"]),
            ("'--x\u{206a}y'", "does not accept --x….", &["\u{206a}"]),
            ("'--x\u{e0041}y'", "does not accept --x….", &["\u{e0041}"]),
            // A quoted word with a line break shows only up to it.
            (
                "'--example\n[ion] Engine started; launcher owns its lifetime.'",
                "does not accept --example….",
                &["[ion]"],
            ),
            // A long word is cut.
            (long.as_str(), "…", &[run.as_str()]),
        ];
        // A character Rust's `{:?}` would escape: a control, format or line
        // separator character, among others; quotes and backslashes aside.
        let raw = |c: char| !matches!(c, '"' | '\'' | '\\') && c.escape_debug().nth(1).is_some();
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|&(extra, shown, hidden)| {
                let args = crate::engine::arguments::parse_extra_args(extra, "Settings").unwrap();
                let err = require_key(&args, Some(&grammar)).unwrap_err().to_string();
                let bad = !err.contains(shown)
                    || hidden.iter().any(|value| err.contains(value))
                    || err.chars().any(char::is_control)
                    || err.chars().any(raw);
                bad.then(|| format!("{extra:?} gives {err:?}"))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn persisted_confirmation_is_bound_to_host_and_valid_timestamp() {
        let mut preset: Preset = serde_json::from_value(serde_json::json!({
            "id":"fixture", "name":"fixture", "model_path":"missing.gguf",
            "host":"0.0.0.0", "port":8080, "created_at":0
        }))
        .unwrap();
        let (_dir, root) = crate::paths::root_tests::temp_root("persisted-confirmation");
        assert!(!preset_confirmation_matches(&preset));
        assert!(validate_preset_for_autostart(&root, &preset, &preset.server_config()).is_err());
        preset.nonloopback_confirmed_at = Some("2026-11-06T12:00:00Z".into());
        assert!(!preset_confirmation_matches(&preset));
        preset.nonloopback_confirmed_host = Some(preset.host.clone());
        assert!(preset_confirmation_matches(&preset));
        // Confirmed, it passes on Windows and Linux, where ion adds its own
        // key; MLX never leaves loopback.
        assert_eq!(
            validate_preset_for_autostart(&root, &preset, &preset.server_config()).is_ok(),
            !cfg!(target_os = "macos")
        );
        preset.host = "192.0.2.15".into();
        assert!(!preset_confirmation_matches(&preset));
        assert!(validate_preset_for_autostart(&root, &preset, &preset.server_config()).is_err());
        preset.nonloopback_confirmed_host = Some(preset.host.clone());
        preset.nonloopback_confirmed_at = Some("not-a-timestamp".into());
        assert!(!preset_confirmation_matches(&preset));
    }

    #[test]
    fn only_mlx_has_an_address_it_never_serves_on() {
        assert_eq!(bind_problem("127.0.0.1"), None);
        assert_eq!(bind_problem("0.0.0.0").is_some(), cfg!(target_os = "macos"));
    }

    #[test]
    fn a_remote_key_the_check_cannot_verify_is_a_problem_and_bad_quoting_an_error() {
        let dir = TempDir::new("setup-key");
        let key = dir.path().join("remote.key");
        let mut remote = config("192.0.2.15");
        remote.extra_args = Some(format!("--api-key-file \"{}\"", key.display()));
        #[cfg(not(target_os = "macos"))]
        {
            let problem = remote_key_problem(&remote, None)
                .unwrap()
                .expect("an unreadable key file is a problem");
            assert!(problem.contains("verifiable engine API key"), "{problem}");
            assert!(
                problem.starts_with("Non-loopback"),
                "the text carries no error prefix: {problem}"
            );
            assert!(
                !problem.contains(key.to_str().unwrap()),
                "the text names no path"
            );
            std::fs::write(&key, "synthetic-only\n").unwrap();
            assert_eq!(remote_key_problem(&remote, None).unwrap(), None);
            remote.extra_args = Some("--api-key \"unclosed".into());
            assert!(
                remote_key_problem(&remote, None).is_err(),
                "a split error is no setup problem"
            );
        }
        #[cfg(target_os = "macos")]
        assert_eq!(
            remote_key_problem(&remote, None).unwrap(),
            None,
            "bind_problem covers macOS"
        );
        let mut local = config("127.0.0.1");
        local.extra_args = Some(format!(
            "--api-key-file \"{}\"",
            dir.path().join("none").display()
        ));
        assert_eq!(
            remote_key_problem(&local, None).unwrap(),
            None,
            "loopback needs no key check"
        );
        #[cfg(any(windows, target_os = "linux"))]
        assert_eq!(
            remote_key_problem(&config("192.0.2.15"), None).unwrap(),
            None,
            "ion adds its own key"
        );
    }
}
