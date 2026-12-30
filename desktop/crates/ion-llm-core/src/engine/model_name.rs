//! The model name clients see (`--alias`). llama-server adds each name it is
//! given to those it has, splits a name at its commas, and calls the model by
//! the first name in letter order. So a launch with a Model name must hold
//! exactly that one: a variable's names are taken out, and a `config.ini`
//! that names the model is refused, as ion cannot take that one out.
use super::launch::{EnvChange, Resolved};
use crate::commands::server::ServerConfig;
use crate::launch_policy::{Decision, Finding};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The field as `RecordedPreset` and the desktop name it.
const FIELD: &str = "advanced/model_alias";
const VARIABLE: &str = "LLAMA_ARG_ALIAS";
const BLANKS: [char; 2] = [' ', '\t'];

/// A saved text without the spaces around it; a blank one is none. For a model
/// name llama-server drops those spaces too.
pub(super) fn given<'de, D: Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    let name = Option::<String>::deserialize(from)?;
    Ok(name
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty()))
}

/// Why `name` would not reach clients as the one name it is, phrased to
/// follow the option's name.
pub(super) fn check(name: &str) -> Result<(), &'static str> {
    if name.contains(',') {
        return Err("holds a comma, which the engine reads as several names. Remove the comma.");
    }
    if name.contains('\0') {
        return Err("holds a null character, which no program can be given. Remove the character.");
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
        "config.ini names the model too, so clients would see two names. Remove its alias line, or clear Model name. The file is {}.",
        file.display()
    );
    Err(Decision::refuse(text.clone()).with_finding(Finding::new(FIELD, text)))
}

/// Whether llama-server takes a model name from the `config.ini` at `file`.
fn names_the_model(file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|bytes| holds_a_name(&String::from_utf8_lossy(&bytes)))
}

/// Reads a `config.ini` by llama.cpp's rules. The lines above the first
/// section belong to `[default]`; it and `[*]` each apply. A section's name
/// runs to the first `]`, even on a later line, and a section given again
/// starts empty. A value ends at `;` or `#`. A line in any other form makes
/// the engine stop, so it does not matter how that one is read.
///
/// The value each of the two sections gives the option with the names
/// `names`, last in letter order first: the engine applies a section's keys
/// in letter order, so the last one there counts, even when blank.
pub(super) fn config_values<'a>(text: &'a str, names: &[&str]) -> Vec<&'a str> {
    let mut section = "default";
    let mut sections: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some((name, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            section = name.trim_start_matches(BLANKS);
            sections.remove(section);
            rest = after;
        }
        let (line, after) = rest.split_once(['\r', '\n']).unwrap_or((rest, ""));
        rest = after;
        if let Some((key, value)) = line.split_once('=') {
            let value = value.split([';', '#']).next().unwrap_or_default();
            sections
                .entry(section)
                .or_default()
                .insert(key.trim_end_matches(BLANKS), value.trim_matches(BLANKS));
        }
    }
    ["default", "*"]
        .iter()
        .filter_map(|section| sections.get(section))
        .filter_map(|keys| names.iter().find_map(|name| keys.get(name)).copied())
        .collect()
}

fn holds_a_name(text: &str) -> bool {
    config_values(text, &["alias", "a", VARIABLE])
        .iter()
        .any(|names| {
            names
                .split(',')
                .any(|name| !name.trim_matches(BLANKS).is_empty())
        })
}

#[cfg(test)]
mod tests {
    use super::super::launch::{assemble, test_resolved};
    use super::*;
    use crate::commands::models::test_dirs::TempDir;
    use crate::launch_policy::EnvAction;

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
    fn only_a_comma_or_a_null_character_makes_a_name_unusable() {
        for bad in ["a,b", ",", "a\0b"] {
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
            "a\tb",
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

    /// Each text as llama-server b12110 reads it.
    #[test]
    fn a_config_ini_names_the_model_where_the_engine_reads_one() {
        for text in [
            "alias = other",
            "alias=other\r\n",
            "a = other",
            "LLAMA_ARG_ALIAS = other",
            "ctx-size = 512\n[*]\nalias = other",
            "[m]\nctx-size = 1\n[default]\nalias = other",
            // A comment after the value, or after a section's name.
            "alias = other ; note",
            "alias = other#note",
            // The engine drops only ASCII blanks around a name.
            "alias = \u{a0}",
            "[m]\nctx-size = 1\n[*] ; every model\nalias = other",
            "[*] ; not [m]\nalias = other",
            // Any line ending, and blanks before a section's name.
            "ctx-size = 512\ralias = other\r",
            "[ *]\nalias = other",
            // The last value of one key counts, and `alias` over `a`.
            "alias =\nalias = other",
            "alias = other\na =",
            // `[default]` here is part of another section's name.
            "alias = other\n[x\n[default]",
            // Each of the two sections adds its own.
            "alias = other\n[*]\nalias =",
        ] {
            assert!(holds_a_name(text), "{text:?}");
        }
        for text in [
            "",
            "# alias = other\n; alias = other",
            "alias =",
            "ALIAS = other",
            "ctx-size = 512",
            "[m]\nalias = other",
            "model-alias = other",
            "alias = ; none",
            "alias =#none",
            "alias = , ,",
            "[m] ; my coder model\nalias = other",
            "[m] ; [*]\nalias = other",
            "[m;x]\nalias = other",
            "[x\nalias = other\n]",
            "[* ]\nalias = other",
            "alias = other\nalias =",
            "alias =\na = other",
            "a =\nLLAMA_ARG_ALIAS = other",
            // A section given again starts empty.
            "[*]\nalias = other\n[*]\nctx-size = 512",
            "alias = other\n[default]\nctx-size = 512",
        ] {
            assert!(!holds_a_name(text), "{text:?}");
        }
        let dir = TempDir::new("model-name-ini");
        assert!(!names_the_model(&dir.path().join("absent.ini")));
    }
}
