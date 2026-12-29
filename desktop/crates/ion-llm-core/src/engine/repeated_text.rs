//! Faster answers that repeat text of the conversation (`--spec-type
//! ngram-mod`): llama-server guesses the next tokens from text it has already
//! seen, and the model checks them together. The option's values add up over
//! the command line, a variable and `config.ini`; none replaces another. So a
//! launch with this choice may not get a second one from elsewhere. Nor may it
//! name a draft model: newer builds (b12110, not b9200) guess with one by
//! themselves only while no kind is asked for, and would load it for nothing.
use super::context_pool::environment;
use super::launch::{PreparedLaunch, Resolved};
use super::option_grammar::{definition, OptionGrammar};
use super::origins::LlamaOptions;
use crate::{commands::server::ServerConfig, IonError, IonResult};
use std::path::PathBuf;

/// The one kind ion offers.
const KIND: &str = "ngram-mod";
/// llama-server's own switch for the same kind.
pub(super) const DEFAULTS: &str = "--spec-default";
const VARIABLE: &str = "LLAMA_ARG_SPEC_TYPE";
const CHOICES: LlamaOptions = LlamaOptions {
    names: &["--spec-type", DEFAULTS],
    variables: &[VARIABLE],
};
/// A second model that guesses, as a file or a Hugging Face repository.
pub(super) const DRAFT_MODEL: LlamaOptions = LlamaOptions {
    names: &[
        "--spec-draft-model",
        "-md",
        "--model-draft",
        "--spec-draft-hf",
        "-hfd",
        "-hfrd",
        "--hf-repo-draft",
    ],
    variables: &["LLAMA_ARG_SPEC_DRAFT_MODEL", "LLAMA_ARG_SPEC_DRAFT_HF_REPO"],
};

/// The kind ion offers, when the lines of `--help` on `--spec-type` list it.
/// A build without the kind's own options (b8600 for one) has other, shorter
/// lengths for it, which ion has not tried, so that one does not count.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn offered(grammar: &OptionGrammar, lines: &[&str]) -> Option<&'static str> {
    grammar.lookup("--spec-ngram-mod-n-match")?;
    let (_, rest) = definition(lines.first()?)?;
    rest.split_whitespace()
        .next()?
        .trim_matches(['[', ']', '{', '}'])
        .split([',', '|'])
        .any(|kind| kind == KIND)
        .then_some(KIND)
}

/// Refuses a batch that cannot hold the guesses of every slot: llama-server
/// adds each slot's last token and its guesses to one batch, and stops in the
/// middle of an answer when they do not fit. `variable` gives the value of an
/// inherited variable. A `config.ini` is not read for these values.
pub(super) fn check_batch<'a>(
    grammar: &OptionGrammar,
    words: &[&'a str],
    variable: impl Fn(&str) -> Option<&'a str>,
) -> IonResult<()> {
    // The word after the option's last use, else its variable's value.
    let given = |option: &str| {
        let spec = grammar.lookup(option)?;
        let mut value = spec.env.as_deref().and_then(&variable);
        let mut at = 0;
        while let Some(found) = words.get(at).and_then(|word| grammar.lookup(word)) {
            if found == spec {
                value = Some(match found.arity {
                    0 => "true",
                    _ => words.get(at + 1).copied().unwrap_or_default(),
                });
            }
            at += 1 + usize::from(found.arity);
        }
        value
    };
    // The engine itself refuses a value that is no number.
    let number = |option: &str, default: i64| {
        given(option)
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    };
    let slots = match number("--parallel", -1) {
        automatic if automatic < 0 => 4,
        slots => slots,
    };
    let guesses = number("--spec-ngram-mod-n-max", 64);
    let needed = slots.saturating_mul(guesses.saturating_add(1));
    let batch = number("--batch-size", 2048);
    // With one of these on, the engine takes the micro-batch as the batch.
    let embeds = ["--embedding", "--rerank"].into_iter().any(|option| {
        given(option).is_some_and(|value| ["on", "enabled", "true", "1"].contains(&value))
    });
    let micro = number("--ubatch-size", 512);
    let (field, why) = if batch < needed {
        ("Batch size", "")
    } else if embeds && micro < needed {
        (
            "Micro-batch size",
            ", because the engine also uses it as the batch with --embedding or --rerank",
        )
    } else {
        return Ok(());
    };
    Err(IonError::validation(format!("Repeated text needs a {field} of at least {needed} with Parallel slots at {slots}{why}: with less, the engine can stop in the middle of an answer. Raise {field}, lower Parallel slots, or clear Repeated text.")))
}

/// Refuses a launch with this choice that a variable, a `config.ini` or a
/// launch policy extension would add another or a draft model to, or whose
/// batch is too small.
/// `here` is whether it starts on this computer; a save is for any. A file
/// not read by `deadline` is left to the engine.
pub(crate) async fn validate(
    resolved: &Resolved,
    prepared: &PreparedLaunch,
    config: &ServerConfig,
    here: bool,
    deadline: tokio::time::Instant,
) -> IonResult<()> {
    let chosen = config
        .advanced
        .as_deref()
        .is_some_and(|options| options.spec_type.is_some());
    let Some(grammar) = prepared.grammar.as_deref().filter(|_| chosen) else {
        return Ok(());
    };
    let refuse = |why: String| Err(IonError::validation(why));
    if here {
        if environment(resolved, VARIABLE).is_some() {
            return refuse(format!("The environment variable {VARIABLE} is set too, and the engine would use both. Remove the variable, or clear Repeated text."));
        }
        // An empty one names no model.
        let named = |name: &&&str| environment(resolved, name).is_some_and(|v| !v.is_empty());
        if let Some(name) = DRAFT_MODEL.variables.iter().find(named) {
            return refuse(format!("The environment variable {name} names a draft model, which newer llama.cpp builds do not use with Repeated text. Remove the variable, or clear Repeated text."));
        }
        let files: Vec<(PathBuf, bool)> = resolved.config_files.clone();
        let search = tokio::task::spawn_blocking(move || {
            [CHOICES, DRAFT_MODEL].map(|options| options.in_config(&files))
        });
        match tokio::time::timeout_at(deadline, search).await {
            Ok(Ok([true, _])) => return refuse("A llama.cpp config.ini sets spec-type or spec-default too, and the engine would use both. Remove that line, or clear Repeated text.".into()),
            Ok(Ok([_, true])) => return refuse("A llama.cpp config.ini names a draft model, which newer llama.cpp builds do not use with Repeated text. Remove that line, or clear Repeated text.".into()),
            _ => {}
        }
    }
    let words: Vec<String> = prepared
        .command
        .as_std()
        .get_args()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    // Extra arguments with it are refused with the choice itself.
    if super::origins::llama_sets(&words, &[DEFAULTS], Some(grammar)) {
        return refuse("A launch policy extension sets --spec-default, which is the same choice as Repeated text. Clear Repeated text, or change the extension.".into());
    }
    if super::origins::llama_sets(&words, DRAFT_MODEL.names, Some(grammar)) {
        return refuse("A launch policy extension names a draft model, which newer llama.cpp builds do not use with Repeated text. Clear Repeated text, or change the extension.".into());
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    check_batch(grammar, &words, |name| {
        environment(resolved, name).filter(|_| here)
    })
}
