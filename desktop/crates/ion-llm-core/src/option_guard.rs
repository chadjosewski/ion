//! The question before a launch that turns on options with which a model or a
//! client can run programs, change files, reach other servers or open this
//! computer to others (`engine::risky_options`).
//!
//! Like the network confirmation (`net`), the answer is given in ion and kept
//! with the saved setup, and the sign-in launcher refuses a setup without it.
//! It holds for one host and for what was allowed then: a launch that allows
//! more asks again.

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::commands::presets::Preset;
use crate::commands::server::ServerConfig;
use crate::engine::launch::{PreparedLaunch, Resolved};
use crate::engine::option_grammar::OptionGrammar;
use crate::engine::risky_options::{llama_needs, mlx_needs, names_any, Needs, TurnedOn};
use crate::launch_policy::Provenance;
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

/// What the user confirmed for a saved setup, and for which host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OptionsAnswer {
    pub(crate) confirmed_at: String,
    pub(crate) host: String,
    /// `Needs::grants` as they were confirmed.
    pub(crate) grants: BTreeSet<String>,
}

/// An answer this version cannot read counts as none, so it never fails the
/// presets file's load.
pub(crate) fn lenient<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<OptionsAnswer>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

/// The question as the desktop shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OptionsQuestion {
    /// Whether the same question is about network access on `host` too.
    pub network: bool,
    pub host: String,
    pub options: Vec<TurnedOn>,
}

/// The question as an IPC answer.
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum OptionsConfirmation {
    ConfirmOptions(OptionsQuestion),
}

/// What a start or a save may do.
#[derive(Debug, PartialEq)]
pub(crate) enum Admission {
    /// Go on; these grants are confirmed.
    Allowed(BTreeSet<String>),
    /// Ask about network access alone.
    ConfirmNonloopback,
    /// Ask about the options, and about network access when it says so.
    ConfirmOptions(OptionsQuestion),
}

/// The questions asked last, so that `confirmed` answers what was asked and
/// not what a changed Settings value allows by then. The caller gets no part
/// of it to send back.
#[derive(Debug, Default)]
pub(crate) struct Asked(Mutex<VecDeque<([u8; 32], BTreeSet<String>)>>);

/// How many questions are remembered.
const REMEMBERED: usize = 16;

impl Asked {
    /// The launch options and the address; not which setup they are saved as.
    fn key(config: &ServerConfig) -> [u8; 32] {
        let config = ServerConfig {
            preset_id: None,
            ..config.clone()
        };
        Sha256::digest(serde_json::to_vec(&config).unwrap_or_default()).into()
    }

    /// Asks about `needs`: what the question shows, remembered for `config`.
    pub(crate) fn ask(&self, config: &ServerConfig, needs: &Needs) -> OptionsQuestion {
        self.remember(config, needs.grants.clone());
        question(config, needs)
    }

    /// `config` was asked about last with `grants` in the question; none when
    /// it was about network access alone.
    fn remember(&self, config: &ServerConfig, grants: BTreeSet<String>) {
        let key = Self::key(config);
        let mut asked = self.0.lock().unwrap_or_else(|e| e.into_inner());
        asked.retain(|(other, _)| *other != key);
        asked.push_front((key, grants));
        asked.truncate(REMEMBERED);
    }

    /// Whether `confirmed` answers all of `open`: the question asked last
    /// about `config` held it.
    pub(crate) fn answers(&self, config: &ServerConfig, open: &BTreeSet<String>) -> bool {
        let needs = Needs {
            grants: open.clone(),
            ..Needs::default()
        };
        needs.covered(&self.about(config))
    }

    fn about(&self, config: &ServerConfig) -> BTreeSet<String> {
        let key = Self::key(config);
        let asked = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let found = asked.iter().find(|(other, _)| *other == key);
        found.map(|(_, grants)| grants.clone()).unwrap_or_default()
    }
}

/// The question about `needs`, asked of nobody yet.
pub(crate) fn question(config: &ServerConfig, needs: &Needs) -> OptionsQuestion {
    OptionsQuestion {
        network: !crate::net::is_loopback(&config.host),
        host: config.host.clone(),
        options: needs.options.clone(),
    }
}

/// The grants `answer` confirms on `host`.
pub(crate) fn confirmed_on(answer: Option<&OptionsAnswer>, host: &str) -> BTreeSet<String> {
    let valid = |answer: &&OptionsAnswer| {
        answer.host == host && chrono::DateTime::parse_from_rfc3339(&answer.confirmed_at).is_ok()
    };
    let answer = answer.filter(valid);
    answer
        .map(|answer| answer.grants.clone())
        .unwrap_or_default()
}

/// `llama_needs` with the engine's option `list`, so that everything ion says
/// before a launch reads the arguments as the launch does. Getting the list
/// can run the engine's `--help`, so only arguments it matters for ask for it.
fn llama_needs_with(
    config_files: &[(PathBuf, bool)],
    inherited: &[(String, String)],
    words: &[(Provenance, &str)],
    list: impl FnOnce() -> Option<Arc<OptionGrammar>>,
) -> Needs {
    let list = names_any(words).then(list).flatten();
    llama_needs(config_files, inherited, words, list.as_deref())
}

/// The option list of the llama-server that a start runs with `settings`;
/// None when there is no engine or its `--help` cannot be read.
#[cfg(not(target_os = "macos"))]
fn option_list(
    root: &DataRoot,
    settings: &crate::commands::settings::Settings,
) -> Option<Arc<OptionGrammar>> {
    use crate::engine::llamacpp;
    let configured = settings.llama_server_path.as_deref();
    llamacpp::option_list(&llamacpp::find_llama_server(root, configured)?)
}

/// What `config` turns on by itself: with Settings, the variables and
/// config.ini, but without what launch policy extensions add. An error means
/// that its arguments or Settings cannot be read. It can run the engine's
/// `--help`, so call it on a blocking thread.
pub(crate) fn needs_of(root: &DataRoot, config: &ServerConfig) -> IonResult<Needs> {
    let settings = crate::commands::settings::get_settings_sync(root)?;
    #[cfg(target_os = "macos")]
    let (shared, own) = crate::engine::mlx_options::split(
        settings.extra_args.as_deref(),
        config.extra_args.as_deref(),
    )?;
    #[cfg(not(target_os = "macos"))]
    let (shared, own) = {
        use crate::engine::arguments::parse_extra_args;
        (
            parse_extra_args(settings.extra_args.as_deref().unwrap_or(""), "Settings")?,
            parse_extra_args(
                config.extra_args.as_deref().unwrap_or(""),
                "Home's Options or a saved setup",
            )?,
        )
    };
    let from = |provenance: Provenance| move |word| (provenance, word);
    let words: Vec<(Provenance, &str)> = shared
        .iter()
        .map(String::as_str)
        .map(from(Provenance::ExtraArgsSettings))
        .chain(
            own.iter()
                .map(String::as_str)
                .map(from(Provenance::ExtraArgsLaunch)),
        )
        .collect();
    #[cfg(target_os = "macos")]
    let needs = mlx_needs(&words);
    #[cfg(not(target_os = "macos"))]
    let needs = llama_needs_with(
        &crate::engine::launch::llama_config_files(),
        &crate::engine::launch::inherited_env("llamacpp", std::env::vars_os()),
        &words,
        || option_list(root, &settings),
    );
    Ok(needs)
}

/// What the options in `extra`, the text of Settings' Extra arguments, turn
/// on by themselves. None that ion can name when the text cannot be read. It
/// can run the engine's `--help`, as `needs_of` can.
#[cfg_attr(target_os = "macos", allow(unused_variables))] // MLX has no option list
pub(crate) fn turned_on_by(root: &DataRoot, extra: &str) -> Vec<String> {
    #[cfg(target_os = "macos")]
    let words = crate::engine::mlx_options::words(extra);
    #[cfg(not(target_os = "macos"))]
    let words = crate::engine::arguments::extra_args_words(extra);
    let words = words.unwrap_or_default();
    let words: Vec<_> = words
        .iter()
        .map(|word| (Provenance::ExtraArgsSettings, word.as_str()))
        .collect();
    #[cfg(target_os = "macos")]
    let needs = mlx_needs(&words);
    #[cfg(not(target_os = "macos"))]
    let needs = llama_needs_with(&[], &[], &words, || {
        let settings = crate::commands::settings::get_settings_sync(root).ok()?;
        option_list(root, &settings)
    });
    needs.names()
}

/// What the launch ion is about to start turns on, launch policy extensions
/// included. A launch that carries no option list of its own (Recommended
/// flags off) is read with the engine's all the same, as `needs_of` reads it.
/// It reads files, so call it on a blocking thread.
pub(crate) fn needs_of_launch(resolved: &Resolved, prepared: &PreparedLaunch) -> Needs {
    let words: Vec<(Provenance, &str)> = prepared
        .words
        .iter()
        .map(|(provenance, word)| (*provenance, word.as_str()))
        .collect();
    if resolved.engine == "mlx" {
        return mlx_needs(&words);
    }
    #[cfg(target_os = "macos")]
    let engines = || None; // no llama-server runs here
    #[cfg(not(target_os = "macos"))]
    let engines = || crate::engine::llamacpp::option_list(&resolved.program);
    llama_needs_with(&resolved.config_files, &resolved.inherited, &words, || {
        resolved.grammar.clone().or_else(engines)
    })
}

/// Why ion cannot tell what a launch allows.
pub(crate) fn unreadable(needs: &Needs) -> Option<IonError> {
    needs.unreadable.clone().map(IonError::validation)
}

/// Whether a start or a save of `config` may go on, before anything is
/// stopped, started or written. `confirmed` answers the question asked last
/// about this same `config`; `saved` is the answer kept with its setup.
/// Arguments ion cannot read are no question: the launch fails with them, and
/// the prepared command is checked again (`pipeline`).
pub(crate) fn admission(
    root: &DataRoot,
    config: &ServerConfig,
    confirmed: bool,
    saved: Option<&OptionsAnswer>,
    asked: &Asked,
) -> IonResult<Admission> {
    let network = crate::net::validate_launch(root, config, confirmed)?;
    let needs = needs_of(root, config).unwrap_or_default();
    admission_of(&needs, network, config, confirmed, saved, asked)
}

/// `admission` for a launch that turns on `needs`.
pub(crate) fn admission_of(
    needs: &Needs,
    network: crate::net::GuardDecision,
    config: &ServerConfig,
    confirmed: bool,
    saved: Option<&OptionsAnswer>,
    asked: &Asked,
) -> IonResult<Admission> {
    if let Some(error) = unreadable(needs) {
        return Err(error);
    }
    let mut allowed = confirmed_on(saved, &config.host);
    if confirmed {
        allowed.extend(asked.about(config));
    }
    Ok(if !needs.covered(&allowed) {
        Admission::ConfirmOptions(asked.ask(config, needs))
    } else if network == crate::net::GuardDecision::ConfirmNonloopback {
        // An earlier question about options, which the user may have
        // cancelled, is not what this one's answer confirms.
        asked.remember(config, BTreeSet::new());
        Admission::ConfirmNonloopback
    } else {
        Admission::Allowed(allowed)
    })
}

/// The answer a setup keeps when it is saved with `needs`, all confirmed, on
/// `host`: `before`, less what the setup turned on until now (`replaced`),
/// with what it turns on from now on. What is left of `before` was confirmed
/// at a start, for what a launch policy extension adds.
pub(crate) fn saved_answer(
    before: Option<&OptionsAnswer>,
    replaced: &Needs,
    host: &str,
    needs: &Needs,
) -> Option<OptionsAnswer> {
    let known = confirmed_on(before, host);
    let mut grants: BTreeSet<String> = known.difference(&replaced.grants).cloned().collect();
    grants.extend(needs.grants.iter().cloned());
    if grants.is_empty() {
        return None;
    }
    let at = before.filter(|_| needs.covered(&known));
    Some(OptionsAnswer {
        confirmed_at: at.map_or_else(now, |before| before.confirmed_at.clone()),
        host: host.to_string(),
        grants,
    })
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// The answer the setup `preset` keeps after a confirmed start that turned on
/// `launched`; None when it changes nothing. It gets what its saved form
/// turns on (`saved`) and what an extension added, which is neither in the
/// started configuration (`started`) nor there, but nothing that only an
/// unsaved change turned on.
pub(crate) fn started_answer(
    preset: &Preset,
    host: &str,
    launched: &Needs,
    started: &Needs,
    saved: &Needs,
) -> Option<OptionsAnswer> {
    if preset.host != host {
        return None;
    }
    let mut confirmed = Needs {
        grants: &launched.grants - &started.grants,
        ..Needs::default()
    };
    for grant in &saved.grants {
        let one = Needs {
            grants: BTreeSet::from([grant.clone()]),
            ..Needs::default()
        };
        if one.covered(&launched.grants) {
            confirmed.grants.insert(grant.clone());
        }
    }
    let before = preset.options_confirmed.as_ref();
    if confirmed.covered(&confirmed_on(before, host)) {
        return None;
    }
    saved_answer(before, &Needs::default(), host, &confirmed)
}

/// What `preset` turns on without the answer for it; None when there is
/// nothing to ask. Arguments ion cannot read are no question.
pub(crate) fn unanswered(root: &DataRoot, preset: &Preset) -> IonResult<Option<Needs>> {
    let needs = needs_of(root, &preset.server_config()).unwrap_or_default();
    if let Some(error) = unreadable(&needs) {
        return Err(error);
    }
    let confirmed = confirmed_on(preset.options_confirmed.as_ref(), &preset.host);
    Ok((!needs.covered(&confirmed)).then_some(needs))
}

/// Auto-start has nobody to ask, so its setup needs the answer beforehand.
pub(crate) fn validate_for_autostart(root: &DataRoot, preset: &Preset) -> IonResult<()> {
    match unanswered(root, preset)? {
        None => Ok(()),
        Some(needs) => Err(IonError::validation(format!(
            "\"{}\" turns on {}, which nobody has confirmed yet. Choose the setup on Home, press Start and confirm, then try again.",
            crate::launch_policy::decision::plain_inline(&preset.name),
            needs.names().join(", ")
        ))),
    }
}

/// The answer kept with the setup `preset_id`.
pub(crate) fn kept_with(root: &DataRoot, preset_id: Option<&str>) -> Option<OptionsAnswer> {
    let id = preset_id?;
    let store = crate::commands::presets::list_presets_readonly(root).ok()?;
    let preset = store.presets.into_iter().find(|preset| preset.id == id)?;
    preset.options_confirmed
}

#[cfg(test)]
mod tests;
