//! MLX options are not llama.cpp options. Only exact supported names are
//! accepted so argparse abbreviations cannot override ion's model/bind fields.
use crate::{IonError, IonResult};

const VALUE_FLAGS: &[&str] = &[
    "--adapter-path",
    "--allowed-origins",
    "--draft-model",
    "--num-draft-tokens",
    "--log-level",
    "--chat-template",
    "--temp",
    "--top-p",
    "--top-k",
    "--min-p",
    "--max-tokens",
    "--chat-template-args",
    "--decode-concurrency",
    "--prompt-concurrency",
    "--prefill-step-size",
    "--prompt-cache-size",
    "--prompt-cache-bytes",
    "--kv-bits",
    "--kv-group-size",
    "--quantized-kv-start",
];
const SWITCHES: &[&str] = &[
    "--trust-remote-code",
    "--use-default-chat-template",
    "--pipeline",
];

/// How many values follow `option` when MLX takes it: 1 for an option with
/// a value, 0 for a switch; None for any other word.
pub(crate) fn arity(option: &str) -> Option<u8> {
    if VALUE_FLAGS.contains(&option) {
        Some(1)
    } else if SWITCHES.contains(&option) {
        Some(0)
    } else {
        None
    }
}

pub(crate) fn words(value: &str) -> Result<Vec<String>, String> {
    let args = super::arguments::split_posix(value).ok_or_else(|| {
        "have an unclosed quote or a trailing backslash. Close the quote or correct the escape."
            .to_string()
    })?;
    if super::arguments::bare_json(value).is_some() {
        return Err("have JSON outside single quotes. Wrap JSON values in single quotes.".into());
    }
    let mut i = 0;
    while i < args.len() {
        let (flag, inline) = args[i]
            .split_once('=')
            .map_or((args[i].as_str(), None), |(key, value)| (key, Some(value)));
        if SWITCHES.contains(&flag) && inline.is_none() {
            i += 1;
        } else if VALUE_FLAGS.contains(&flag) {
            if let Some(value) = inline {
                if value.is_empty() {
                    return Err(format!("need a value for {flag}."));
                }
                i += 1;
            } else {
                if args
                    .get(i + 1)
                    .is_none_or(|value| value.is_empty() || value.starts_with("--"))
                {
                    return Err(format!("need a value for {flag}."));
                }
                i += 2;
            }
        } else {
            // Do not echo unknown argument text: it may be a misplaced secret.
            return Err("contain an unsupported MLX option. Model, host and port are managed by ion; use complete MLX option names, not llama.cpp flags.".into());
        }
    }
    Ok(args)
}

/// The Extra arguments in Settings and those of Home's Options or a saved setup,
/// each checked on its own, so an error names where it was set.
pub(crate) fn split(
    settings: Option<&str>,
    preset: Option<&str>,
) -> IonResult<(Vec<String>, Vec<String>)> {
    let settings = words(settings.unwrap_or_default())
        .map_err(|why| IonError::validation(format!("Extra arguments in Settings {why}")))?;
    let preset = words(preset.unwrap_or_default()).map_err(|why| {
        IonError::validation(format!(
            "Extra arguments in Home's Options or a saved setup {why}"
        ))
    })?;
    Ok((settings, preset))
}

/// Both lists of `split`, Settings first.
#[cfg(test)]
pub(crate) fn merge(settings: Option<&str>, preset: Option<&str>) -> IonResult<Vec<String>> {
    let (settings, preset) = split(settings, preset)?;
    Ok([settings, preset].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_mlx_options_reach_the_engine_in_settings_then_preset_order() {
        assert_eq!(
            merge(
                Some("--max-tokens 100 --chat-template 'a b'"),
                Some("--max-tokens=200 --chat-template-args '{\"enable_thinking\":false}'")
            )
            .unwrap(),
            [
                "--max-tokens",
                "100",
                "--chat-template",
                "a b",
                "--max-tokens=200",
                "--chat-template-args",
                "{\"enable_thinking\":false}"
            ]
        );
    }
    #[test]
    fn managed_bind_and_argparse_abbreviations_cannot_be_overridden() {
        for value in [
            "--host 0.0.0.0",
            "--host=0.0.0.0",
            "--ho 0.0.0.0",
            "--model elsewhere",
            "--port=90",
            "--po 90",
            "--api-key secret",
            "--ctx-size 16384",
            "--n-gpu-layers 99",
            "--help",
            "--",
        ] {
            assert!(words(value).is_err(), "{value}");
        }
    }
    /// Every option of `mlx_lm.server --help` in mlx-lm 0.31.2, apart from
    /// `--help` and the model, host and port that ion sets, and three that
    /// 0.32.2 has: `--kv-bits`, `--kv-group-size` and `--quantized-kv-start`.
    /// An mlx-lm without them refuses them itself.
    #[test]
    fn the_accepted_options_are_those_of_the_engine() {
        let mut accepted = [VALUE_FLAGS, SWITCHES].concat();
        accepted.sort_unstable();
        assert_eq!(
            accepted,
            [
                "--adapter-path",
                "--allowed-origins",
                "--chat-template",
                "--chat-template-args",
                "--decode-concurrency",
                "--draft-model",
                "--kv-bits",
                "--kv-group-size",
                "--log-level",
                "--max-tokens",
                "--min-p",
                "--num-draft-tokens",
                "--pipeline",
                "--prefill-step-size",
                "--prompt-cache-bytes",
                "--prompt-cache-size",
                "--prompt-concurrency",
                "--quantized-kv-start",
                "--temp",
                "--top-k",
                "--top-p",
                "--trust-remote-code",
                "--use-default-chat-template",
            ]
        );
    }
    #[test]
    fn invalid_values_fail_instead_of_becoming_another_flag() {
        for value in [
            "--temp",
            "--temp --host 0.0.0.0",
            "--temp=",
            "--temp 'open",
            "--chat-template-args {\"x\":1}",
            "--pipeline=value",
        ] {
            assert!(words(value).is_err(), "{value}");
        }
        assert_eq!(
            words("--pipeline --temp -0.5").unwrap(),
            ["--pipeline", "--temp", "-0.5"]
        );
    }
}
