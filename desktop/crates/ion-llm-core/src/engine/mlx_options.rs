//! MLX options are not llama.cpp options. Only exact supported names are
//! accepted so argparse abbreviations cannot override ion's model/bind fields.
use std::ffi::OsString;
use std::path::Path;

use super::launch::{flatten, EnvChange, Resolved};
use crate::launch_policy::{EnvAction, RecordedEnv};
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

/// huggingface_hub, which mlx-lm and transformers download with, then only
/// reads what is already on the disk.
const OFFLINE: &str = "HF_HUB_OFFLINE";
/// `true` makes mlx-lm download through ModelScope, which `OFFLINE` does not stop.
const MODELSCOPE: &str = "MLXLM_USE_MODELSCOPE";

const DRAFT_NOT_ON_DISK: &str = "--draft-model names no folder on this computer. ion starts the MLX engine without downloads, so this start works only if that model is already in the Hugging Face cache. If it fails, download the model into a folder and name the folder. HF_HUB_OFFLINE=0 does not help: ion sets that variable itself.";
const OFFLINE_REPLACED: &str = "HF_HUB_OFFLINE in your environment is not used. ion sets it to 1, so that a request cannot make the MLX engine download a model.";
const MODELSCOPE_REMOVED: &str = "Removed MLXLM_USE_MODELSCOPE from the engine environment, so that a request cannot make the MLX engine download a model.";

/// Starts the engine without downloads. It loads the model or draft model a
/// request names, fetches one that is not on the disk, and before mlx-lm 0.32
/// runs the Python file that model may bring. No setting turns this off; a
/// note says when it changes what the user set up. A model already on the
/// disk is still loaded. `var` reads ion's own environment.
pub(crate) fn stop_downloads(resolved: &mut Resolved, var: impl Fn(&str) -> Option<OsString>) {
    let mut note = |text: &str| resolved.notes.push(text.into());
    let words = flatten(&resolved.groups);
    // argparse keeps the last one.
    let draft = words.iter().enumerate().rev().find_map(|(at, word)| {
        let value = word.strip_prefix("--draft-model")?;
        match value.strip_prefix('=') {
            Some(value) => Some(value),
            None if value.is_empty() => words.get(at + 1).map(String::as_str),
            None => None,
        }
    });
    if draft.is_some_and(|draft| !Path::new(draft).exists()) {
        note(DRAFT_NOT_ON_DISK);
    }
    // As huggingface_hub reads it; an empty value counts as unset there.
    let on = ["", "1", "ON", "YES", "TRUE"];
    if (resolved.inherited.iter())
        .any(|(name, value)| name == OFFLINE && !on.contains(&value.to_uppercase().as_str()))
    {
        note(OFFLINE_REPLACED);
    }
    if var(MODELSCOPE).is_some_and(|value| value.eq_ignore_ascii_case("true")) {
        note(MODELSCOPE_REMOVED);
    }
    resolved.inherited.retain(|(name, _)| name != OFFLINE);
    resolved.env.extend([
        EnvChange::Set(OFFLINE.into(), "1".into()),
        EnvChange::Remove(MODELSCOPE.into()),
    ]);
}

/// The notes of `stop_downloads` among `notes`, as the fixed texts ion's own
/// log takes.
pub(crate) fn download_notes(notes: &[String]) -> impl Iterator<Item = &'static str> + '_ {
    [DRAFT_NOT_ON_DISK, OFFLINE_REPLACED, MODELSCOPE_REMOVED]
        .into_iter()
        .filter(|text| notes.iter().any(|note| note == text))
}

/// Whether `var` is what `stop_downloads` changes in the environment of every
/// MLX launch.
pub(crate) fn stops_downloads(engine: &str, var: &RecordedEnv) -> bool {
    engine == "mlx"
        && match var.action {
            EnvAction::Set => var.name == OFFLINE,
            EnvAction::Removed => var.name == MODELSCOPE,
            EnvAction::Inherited => false,
        }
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
    use crate::engine::launch::{assemble, test_resolved};

    /// An MLX launch with `args`, started where ion's environment holds `vars`.
    fn launched(args: &[&str], vars: &[(&str, &str)]) -> Resolved {
        let mut resolved = test_resolved();
        resolved.engine = "mlx";
        resolved.notes.clear();
        resolved.env.clear();
        resolved.groups[0].words = args.iter().map(|word| word.to_string()).collect();
        resolved.groups.truncate(1);
        resolved.inherited = vars
            .iter()
            .filter(|(name, _)| name.starts_with("HF_"))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        stop_downloads(&mut resolved, |name| {
            let (_, value) = vars.iter().find(|(var, _)| *var == name)?;
            Some(value.into())
        });
        resolved
    }

    #[test]
    fn no_launch_lets_the_engine_download_and_the_record_says_so() {
        let set = r#"{"name":"HF_HUB_OFFLINE","action":"set","value":"1"}"#;
        let removed = r#"{"name":"MLXLM_USE_MODELSCOPE","action":"removed","value":null}"#;
        let home = r#"{"name":"HF_HOME","action":"inherited","value":"/hf"}"#;
        for vars in [
            &[("HF_HOME", "/hf")][..],
            &[
                ("HF_HOME", "/hf"),
                ("HF_HUB_OFFLINE", "0"),
                ("MLXLM_USE_MODELSCOPE", "True"),
            ],
        ] {
            let launch = assemble(&launched(&["--draft-model", "owner/repo"], vars));
            let env: Vec<_> = launch.command.as_std().get_envs().collect();
            assert!(env.contains(&("HF_HUB_OFFLINE".as_ref(), Some("1".as_ref()))));
            assert!(env.contains(&("MLXLM_USE_MODELSCOPE".as_ref(), None)));
            // The value the engine does not get is not in the record.
            assert_eq!(
                serde_json::to_string(&launch.record.env).unwrap(),
                format!("[{set},{removed},{home}]")
            );
        }
    }

    #[test]
    fn a_note_says_when_starting_without_downloads_changes_what_the_user_set_up() {
        let notes = |args: &[&str], vars: &[(&str, &str)]| {
            let notes = launched(args, vars).notes;
            // The sign-in launcher logs every one of them, and nothing else.
            let mut all = vec!["Another note.".to_string()];
            all.extend(notes.iter().cloned());
            assert_eq!(download_notes(&all).collect::<Vec<_>>(), notes);
            notes
        };
        let here = std::env::temp_dir().display().to_string();
        let inline = format!("--draft-model={here}");
        for quiet in [
            &["--num-draft-tokens", "4", "--adapter-path", "owner/repo"][..],
            &["--draft-model", &here],
            &[&inline],
            &["--draft-model", "owner/repo", &inline],
        ] {
            assert!(notes(quiet, &[]).is_empty(), "{quiet:?}");
        }
        for named in [
            &["--draft-model", "owner/repo"][..],
            &["--draft-model=owner/repo", "--temp", "0.5"],
            &[&inline, "--draft-model", "owner/repo"],
        ] {
            assert_eq!(notes(named, &[]), [DRAFT_NOT_ON_DISK], "{named:?}");
        }
        for (name, value, note) in [
            ("HF_HUB_OFFLINE", "0", Some(OFFLINE_REPLACED)),
            ("HF_HUB_OFFLINE", "false", Some(OFFLINE_REPLACED)),
            ("HF_HUB_OFFLINE", "true", None),
            ("HF_HUB_OFFLINE", "", None),
            ("MLXLM_USE_MODELSCOPE", "True", Some(MODELSCOPE_REMOVED)),
            ("MLXLM_USE_MODELSCOPE", "false", None),
        ] {
            assert_eq!(
                notes(&[], &[(name, value)]),
                Vec::from_iter(note),
                "{name}={value}"
            );
        }
    }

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
