//! Model-bounded, append-only expert placement for the qualified engine.
use super::{
    launch::{EnvChange, PreparedLaunch, Resolved},
    option_grammar::OptionGrammar,
};
use crate::{commands::server::ServerConfig, HerdError, HerdResult};
fn invalid(message: &str) -> HerdError {
    HerdError::Server(format!("N CPU MoE {message}"))
}

/// Qualified b12110 inputs that can select/download a different primary model,
/// or introduce uninspected router presets. Draft-only sources are separate.
pub(super) fn alternate_model_source(flag: &str) -> bool {
    matches!(
        flag,
        "-mu"
            | "--model-url"
            | "-dr"
            | "--docker-repo"
            | "-hf"
            | "-hfr"
            | "--hf-repo"
            | "-hff"
            | "--hf-file"
            | "--models-dir"
            | "--models-preset"
            | "--embd-gemma-default"
            | "--fim-qwen-1.5b-default"
            | "--fim-qwen-3b-default"
            | "--fim-qwen-7b-default"
            | "--fim-qwen-7b-spec"
            | "--fim-qwen-14b-spec"
            | "--fim-qwen-30b-default"
            | "--gpt-oss-20b-default"
            | "--gpt-oss-120b-default"
            | "--vision-gemma-4b-default"
            | "--vision-gemma-12b-default"
    )
}

fn inherited<'a>(resolved: &'a Resolved, expected: &str) -> Option<&'a str> {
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

fn inputs(
    resolved: &Resolved,
    words: &[String],
    grammar: &OptionGrammar,
    count: i32,
) -> HerdResult<String> {
    if resolved.config_files.iter().any(|(_, present)| *present) {
        return Err(invalid("cannot verify earlier mappings or model metadata in inherited engine configuration. Leave this override unset or remove that configuration."));
    }
    if inherited(resolved, "LLAMA_ARG_CPU_MOE")
        .is_some_and(|value| matches!(value, "on" | "enabled" | "true" | "1"))
        || inherited(resolved, "LLAMA_ARG_N_CPU_MOE")
            .is_some_and(|value| value.parse::<i32>() != Ok(0))
        || inherited(resolved, "LLAMA_ARG_OVERRIDE_TENSOR").is_some_and(|value| !value.is_empty())
    {
        return Err(invalid(
            "overlaps inherited expert or tensor mappings. Zero does not undo those mappings.",
        ));
    }
    for name in [
        "LLAMA_ARG_MODEL_URL",
        "LLAMA_ARG_DOCKER_REPO",
        "LLAMA_ARG_HF_REPO",
        "LLAMA_ARG_HF_FILE",
        "LLAMA_ARG_MODELS_DIR",
        "LLAMA_ARG_MODELS_PRESET",
    ] {
        if inherited(resolved, name).is_some_and(|value| !value.is_empty()) {
            return Err(invalid("cannot verify the selected local model while alternate model sources or router presets are inherited."));
        }
    }
    let mut model = None;
    let mut seen = 0;
    let mut at = 0;
    while at < words.len() {
        let spec = grammar
            .lookup(&words[at])
            .ok_or_else(|| invalid("cannot verify unknown option boundaries."))?;
        let end = at + 1 + usize::from(spec.arity);
        if end > words.len() {
            return Err(invalid("cannot verify incomplete option values."));
        }
        let has = |flag: &str| spec.names.iter().any(|name| name == flag);
        if spec.names.iter().any(|name| alternate_model_source(name)) {
            return Err(invalid("cannot verify the selected local model with alternate model sources or router presets. Use only the selected local GGUF for this control."));
        }
        if has("--cpu-moe") || has("--override-tensor") || has("--override-kv") {
            return Err(invalid(
                "overlaps final CPU/tensor mappings or unverified model metadata overrides.",
            ));
        }
        if has("--n-cpu-moe") {
            seen += 1;
            if spec.arity != 1 || words[at + 1].parse::<i32>() != Ok(count) {
                return Err(invalid("cannot verify the final layer count."));
            }
        }
        if has("--model") && spec.arity == 1 {
            model = Some(words[at + 1].clone());
        }
        at = end;
    }
    if seen != 1 {
        return Err(invalid(
            "requires one unambiguous expert placement mapping.",
        ));
    }
    model.ok_or_else(|| invalid("requires an explicit selected GGUF model."))
}

pub(crate) async fn validate(
    resolved: &Resolved,
    prepared: &PreparedLaunch,
    config: &ServerConfig,
    deadline: tokio::time::Instant,
) -> HerdResult<()> {
    let Some(count) = config
        .advanced
        .as_deref()
        .and_then(|options| options.n_cpu_moe)
        .filter(|count| *count > 0)
    else {
        return Ok(());
    };
    if resolved.engine != "llamacpp" || count > 512 {
        return Err(invalid(
            "is unavailable or exceeds the qualified engine's 512-layer maximum.",
        ));
    }
    let grammar = prepared
        .grammar
        .as_deref()
        .ok_or_else(|| invalid("requires verified engine option grammar."))?;
    let words = prepared
        .command
        .as_std()
        .get_args()
        .map(|word| {
            word.to_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid("cannot verify engine arguments."))
        })
        .collect::<HerdResult<Vec<_>>>()?;
    let model = inputs(resolved, &words, grammar, count)?;
    let layers = tokio::time::timeout_at(
        deadline,
        tokio::task::spawn_blocking(move || {
            crate::model_context::read_gguf_layer_count(std::path::Path::new(&model))
        }),
    )
    .await
    .map_err(|_| invalid("model metadata check timed out."))?
    .map_err(|_| invalid("model metadata check stopped."))?
    .filter(|layers| *layers <= 512)
    .ok_or_else(|| {
        invalid("requires complete, unambiguous GGUF layer metadata for the selected model.")
    })?;
    if count as u32 > layers {
        return Err(invalid(
            "exceeds the selected model's layer count. Choose a smaller count.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Resolved, OptionGrammar, Vec<String>) {
        let mut resolved = super::super::launch::test_resolved();
        resolved.inherited.clear();
        resolved.env.clear();
        resolved.config_files.clear();
        let grammar =
            OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt"))
                .unwrap();
        let words = ["--model", "fixture.gguf", "-ncmoe", "2"]
            .map(String::from)
            .to_vec();
        (resolved, grammar, words)
    }
    #[test]
    fn alternate_primary_sources_never_borrow_local_model_metadata() {
        let (mut resolved, grammar, words) = fixture();
        for flag in [
            "-mu",
            "--model-url",
            "-dr",
            "--docker-repo",
            "-hf",
            "-hfr",
            "--hf-repo",
            "-hff",
            "--hf-file",
            "--models-dir",
            "--models-preset",
            "--embd-gemma-default",
            "--fim-qwen-1.5b-default",
            "--fim-qwen-3b-default",
            "--fim-qwen-7b-default",
            "--fim-qwen-7b-spec",
            "--fim-qwen-14b-spec",
            "--fim-qwen-30b-default",
            "--gpt-oss-20b-default",
            "--gpt-oss-120b-default",
            "--vision-gemma-4b-default",
            "--vision-gemma-12b-default",
        ] {
            let spec = grammar.lookup(flag).unwrap();
            let mut changed = words.clone();
            changed.push(flag.into());
            for _ in 0..spec.arity {
                changed.push("other-model".into());
            }
            assert!(inputs(&resolved, &changed, &grammar, 2).is_err(), "{flag}");
        }
        let mut opaque = words.clone();
        opaque.extend(["--alias".into(), "--hf-repo".into()]);
        assert!(inputs(&resolved, &opaque, &grammar, 2).is_ok());
        for name in [
            "LLAMA_ARG_MODEL_URL",
            "LLAMA_ARG_DOCKER_REPO",
            "LLAMA_ARG_HF_REPO",
            "LLAMA_ARG_HF_FILE",
            "LLAMA_ARG_MODELS_DIR",
            "LLAMA_ARG_MODELS_PRESET",
        ] {
            resolved.inherited = vec![(name.into(), "other-model".into())];
            assert!(inputs(&resolved, &words, &grammar, 2).is_err(), "{name}");
            resolved.env = vec![EnvChange::Remove(name.into())];
            assert!(inputs(&resolved, &words, &grammar, 2).is_ok(), "{name}");
            resolved.env = vec![EnvChange::Set(name.into(), "other-model".into())];
            assert!(inputs(&resolved, &words, &grammar, 2).is_err(), "{name}");
            resolved.env.clear();
        }
    }

    #[test]
    fn append_overlap_checks_follow_grammar_and_effective_environment() {
        let (mut resolved, grammar, words) = fixture();
        assert!(inputs(&resolved, &words, &grammar, 2).is_ok());
        for (flag, value) in [
            ("-cmoe", None),
            ("-ot", Some(".*=CPU")),
            ("--override-kv", Some("llama.block_count=int:1")),
            ("-ncmoe", Some("1")),
        ] {
            let mut changed = words.clone();
            changed.push(flag.into());
            if let Some(value) = value {
                changed.push(value.into());
            }
            assert!(inputs(&resolved, &changed, &grammar, 2).is_err());
        }
        let mut opaque = words.clone();
        opaque.extend(["--alias".into(), "-cmoe".into()]);
        assert!(inputs(&resolved, &opaque, &grammar, 2).is_ok());
        resolved
            .inherited
            .push(("LLAMA_ARG_N_CPU_MOE".into(), "0".into()));
        assert!(inputs(&resolved, &words, &grammar, 2).is_ok());
        resolved
            .env
            .push(EnvChange::Set("LLAMA_ARG_N_CPU_MOE".into(), "1".into()));
        assert!(inputs(&resolved, &words, &grammar, 2).is_err());
        resolved
            .env
            .push(EnvChange::Remove("LLAMA_ARG_N_CPU_MOE".into()));
        assert!(inputs(&resolved, &words, &grammar, 2).is_ok());
        resolved
            .config_files
            .push(("/example/config.ini".into(), true));
        assert!(inputs(&resolved, &words, &grammar, 2).is_err());
    }
}
