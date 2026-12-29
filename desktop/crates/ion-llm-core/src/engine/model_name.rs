//! The model name clients see (`--alias`). llama-server adds each name it is
//! given to those it has, splits a name at its commas, and calls the model by
//! the first name in letter order. So a launch with a Model name must hold
//! exactly that one: a variable's names are taken out, and a `config.ini`
//! that names the model is refused, as ion cannot take that one out.
use super::launch::{EnvChange, Resolved};
use crate::commands::server::ServerConfig;
use crate::launch_policy::{Decision, Finding};
use serde::{Deserialize, Deserializer};
use std::path::{Path, PathBuf};

/// The field as `RecordedPreset` and the desktop name it.
const FIELD: &str = "advanced/model_alias";
const VARIABLE: &str = "LLAMA_ARG_ALIAS";

/// The saved name without the spaces around it, which llama-server drops too;
/// a blank one is no name.
pub(super) fn given<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let name = Option::<String>::deserialize(from)?;
    Ok(name
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty()))
}

/// Why `name` would not reach clients as the one name it is, phrased to
/// follow the option's key.
pub(super) fn check(name: &str) -> Result<(), &'static str> {
    if name.contains(',') {
        return Err("holds a comma, which the engine reads as several names. Remove the comma.");
    }
    if name.contains(char::is_control) {
        return Err(
            "holds a tab, a line break or another control character. Remove the character.",
        );
    }
    Ok(())
}

fn named(config: &ServerConfig) -> bool {
    config
        .advanced
        .as_deref()
        .is_some_and(|options| options.model_alias.is_some())
}

/// Takes the names an inherited variable holds out of a launch with a Model
/// name. For any other option the argument would replace the variable.
#[cfg_attr(target_os = "macos", allow(dead_code))] // only llama-server has names
pub(super) fn own(
    config: &ServerConfig,
    env: &mut Vec<EnvChange>,
    inherited: &mut Vec<(String, String)>,
) {
    let before = inherited.len();
    if named(config) {
        inherited.retain(|(name, _)| name != VARIABLE);
    }
    if inherited.len() < before {
        env.push(EnvChange::Remove(VARIABLE.into()));
    }
}

/// Refuses a launch whose Model name would join one from llama.cpp's own
/// configuration files. A file not read by `deadline` is left to the engine.
pub(crate) async fn validate(
    resolved: &Resolved,
    config: &ServerConfig,
    deadline: tokio::time::Instant,
) -> Result<(), Decision> {
    if !named(config) {
        return Ok(());
    }
    let files: Vec<PathBuf> = resolved
        .config_files
        .iter()
        .filter(|(_, present)| *present)
        .map(|(file, _)| file.clone())
        .collect();
    let search =
        tokio::task::spawn_blocking(move || files.into_iter().find(|file| names_the_model(file)));
    let Ok(Ok(Some(file))) = tokio::time::timeout_at(deadline, search).await else {
        return Ok(());
    };
    let text = format!(
        "{} names the model too, so clients would see two names. Remove its alias line, or clear Model name.",
        file.display()
    );
    Err(Decision::refuse(text.clone()).with_finding(Finding::new(FIELD, text)))
}

/// Whether llama-server takes a model name from the `config.ini` at `file`:
/// under any of the option's names, above the first section or in `[*]` or
/// `[default]`.
fn names_the_model(file: &Path) -> bool {
    let Ok(bytes) = std::fs::read(file) else {
        return false;
    };
    let mut applies = true;
    String::from_utf8_lossy(&bytes).lines().any(|line| {
        let line = line.trim();
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            applies = matches!(section.trim(), "*" | "default");
        }
        applies
            && line.split_once('=').is_some_and(|(key, value)| {
                matches!(key.trim(), "alias" | "a" | VARIABLE) && !value.trim().is_empty()
            })
    })
}

#[cfg(test)]
mod tests {
    use super::super::launch::{assemble, test_resolved};
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::launch_policy::{stop_record::launch_fingerprint, EnvAction, Provenance};

    fn config(advanced: serde_json::Value) -> ServerConfig {
        serde_json::from_value(serde_json::json!({
            "model_path": "/m/x.gguf", "host": "127.0.0.1", "port": 8080, "advanced": advanced,
        }))
        .unwrap()
    }

    fn name_of(saved: serde_json::Value) -> Option<String> {
        let config = config(serde_json::json!({ "model_alias": saved }));
        config.advanced.unwrap().model_alias
    }

    #[test]
    fn a_saved_name_loses_the_spaces_around_it_and_a_blank_one_is_none() {
        assert_eq!(name_of("  my model\t".into()).as_deref(), Some("my model"));
        for blank in ["".into(), " \t ".into(), serde_json::Value::Null] {
            assert_eq!(name_of(blank), None);
        }
        // A blank name leaves the options as unset ones, which add nothing to a launch.
        assert_eq!(
            *config(serde_json::json!({"model_alias": " "}))
                .advanced
                .unwrap(),
            Default::default()
        );
    }

    #[test]
    fn only_a_comma_or_a_control_character_makes_a_name_unusable() {
        for bad in ["a,b", ",", "a\tb", "a\nb", "a\0b", "a\u{85}b"] {
            assert!(check(bad).is_err(), "{bad:?}");
        }
        let long = "x".repeat(20_000);
        for good in [
            "Llama 3.3 70B",
            "org/model:Q4_K_M",
            r"C:\m\x",
            r#"say "hi""#,
            "it's",
            "-m",
            "--model=x",
            "модель-日本-é",
            "50%",
            &long,
        ] {
            assert_eq!(check(good), Ok(()), "{good}");
        }
    }

    #[test]
    fn a_named_launch_drops_the_variables_names_and_any_other_keeps_them() {
        let launch = |advanced| {
            let mut resolved = test_resolved();
            resolved.inherited.push((VARIABLE.into(), "other".into()));
            own(
                &config(advanced),
                &mut resolved.env,
                &mut resolved.inherited,
            );
            let prepared = assemble(&resolved);
            let removed = prepared
                .command
                .as_std()
                .get_envs()
                .any(|(name, value)| name == VARIABLE && value.is_none());
            let recorded: Vec<EnvAction> = prepared
                .record
                .env
                .iter()
                .filter(|var| var.name == VARIABLE)
                .map(|var| var.action.clone())
                .collect();
            (removed, recorded)
        };
        assert_eq!(
            launch(serde_json::json!({"model_alias": "x"})),
            (true, vec![EnvAction::Removed])
        );
        for advanced in [serde_json::Value::Null, serde_json::json!({"seed": 1})] {
            assert_eq!(launch(advanced), (false, vec![EnvAction::Inherited]));
        }
        // Without the variable a name changes no other part of the launch.
        let mut resolved = test_resolved();
        own(
            &config(serde_json::json!({"model_alias": "x"})),
            &mut resolved.env,
            &mut resolved.inherited,
        );
        let before = test_resolved();
        assert_eq!(
            (resolved.env, resolved.inherited),
            (before.env, before.inherited)
        );
    }

    #[test]
    fn a_config_ini_names_the_model_where_the_engine_reads_one() {
        let dir = TempDir::new("model-name-ini");
        let file = dir.path().join("config.ini");
        let names = |text: &str| {
            std::fs::write(&file, text).unwrap();
            names_the_model(&file)
        };
        for text in [
            "alias = other",
            "alias=other\r\n",
            "a = other",
            "LLAMA_ARG_ALIAS = other",
            "ctx-size = 512\n[*]\nalias = other",
            "[m]\nctx-size = 1\n[default]\nalias = other",
        ] {
            assert!(names(text), "{text:?}");
        }
        for text in [
            "",
            "# alias = other\n; alias = other",
            "alias =",
            "ALIAS = other",
            "ctx-size = 512",
            "[m]\nalias = other",
            "model-alias = other",
        ] {
            assert!(!names(text), "{text:?}");
        }
        assert!(!names_the_model(&dir.path().join("absent.ini")));
    }

    #[test]
    fn a_name_gives_the_launch_another_fingerprint_as_any_argument_does() {
        let print = |name: Option<&str>| {
            let mut resolved = test_resolved();
            if let Some(name) = name {
                resolved.groups[1].provenance = Provenance::Launch;
                resolved.groups[1].words = vec!["--alias".into(), name.into()];
            }
            launch_fingerprint(
                &assemble(&resolved).record,
                &Default::default(),
                &Default::default(),
            )
        };
        assert_ne!(print(Some("one")), print(Some("two")));
        assert_ne!(print(Some("one")), print(None));
        assert_eq!(print(Some("one")), print(Some("one")));
    }
}
