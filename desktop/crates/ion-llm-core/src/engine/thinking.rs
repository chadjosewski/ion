//! Whether a model thinks before it answers (`--reasoning`). The chat
//! template's `enable_thinking` is the same switch: llama-server sets it from
//! `--reasoning`, and a later `--chat-template-kwargs` that names it replaces
//! what `--reasoning` said.
use super::launch::{PreparedLaunch, Resolved};
use super::option_grammar::OptionGrammar;
use crate::commands::server::ServerConfig;
use crate::launch_policy::{Decision, Finding};

/// Whether `words` name `enable_thinking` in a `--chat-template-kwargs`.
pub(super) fn switched(grammar: Option<&OptionGrammar>, words: &[String]) -> bool {
    let Some(grammar) = grammar else {
        return false;
    };
    let mut at = 0;
    while let Some(word) = words.get(at) {
        let spec = grammar.lookup(word);
        let named = spec.is_some_and(|spec| {
            spec.names
                .iter()
                .any(|name| name == "--chat-template-kwargs")
        });
        if named && words.get(at + 1).is_some_and(|value| names_it(value)) {
            return true;
        }
        at += 1 + spec.map_or(0, |spec| usize::from(spec.arity));
    }
    false
}

fn names_it(kwargs: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(kwargs)
        .is_ok_and(|value| value.get("enable_thinking").is_some())
}

/// Refuses a launch with a Thinking choice whose applied proposals would
/// replace it. Extra arguments that would are refused with the choice itself.
pub(crate) fn validate(
    resolved: &Resolved,
    prepared: &PreparedLaunch,
    config: &ServerConfig,
) -> Result<(), Decision> {
    let chosen = config
        .advanced
        .as_deref()
        .is_some_and(|options| options.reasoning.is_some());
    if resolved.engine != "llamacpp" || !chosen {
        return Ok(());
    }
    let words: Vec<String> = prepared
        .command
        .as_std()
        .get_args()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    if !switched(prepared.grammar.as_deref(), &words) {
        return Ok(());
    }
    let text = "A launch policy extension sets enable_thinking in --chat-template-kwargs, which the engine would follow instead of Thinking. Clear Thinking, or change the extension.";
    Err(Decision::refuse(text).with_finding(Finding::new("engine", text)))
}
