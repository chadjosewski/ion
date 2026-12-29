//! Typed per-launch engine options. An absent field emits no argument.
use super::option_grammar::definition;
use super::option_grammar::OptionGrammar;
use crate::{IonError, IonResult};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AdvancedOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ubatch_size: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flash_attention: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_type_k: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_type_v: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parallel: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_penalty: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_ram_mib: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_checkpoints: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_strings: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kv_unified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kv_unified_per_slot: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_moe: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n_cpu_moe: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tensor_split: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_gpu: Option<i32>,
    /// The model name clients see. Blank is no name.
    #[serde(
        default,
        deserialize_with = "super::model_name::given",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_alias: Option<String>,
    /// Whether the model thinks before it answers: "on" or "off".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// The most tokens it may think for; -1 is no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_budget: Option<i32>,
    /// How the engine guesses ahead while it answers: "ngram-mod", from text
    /// already in the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_type: Option<String>,
    /// The full path of the picture file (multimodal projector) that belongs
    /// to the model, which lets clients send it pictures. Blank is none.
    #[serde(
        default,
        deserialize_with = "super::model_name::given",
        skip_serializing_if = "Option::is_none"
    )]
    pub mmproj: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Catalog {
    fields: BTreeMap<&'static str, Parameter>,
    llama_grammar: Option<Arc<OptionGrammar>>,
    details: BTreeMap<&'static str, AdvancedDetail>,
    /// Whether an MLX server's `--help` lists `--allowed-origins`.
    #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
    pub(super) lists_allowed_origins: bool,
    #[cfg(any(not(target_os = "macos"), test))]
    pub(super) placement_failure: Option<IonError>,
}

#[cfg(any(not(target_os = "macos"), test))]
pub(super) const QUALIFIED_PLACEMENT_OPTIONS: [(&str, &str); 4] = [
    ("devices", "--device"),
    ("tensor_split", "--tensor-split"),
    ("main_gpu", "--main-gpu"),
    ("n_cpu_moe", "--n-cpu-moe"),
];

#[derive(Debug, Clone, Serialize)]
pub struct AdvancedDetail {
    description: String,
    server_default: Option<String>,
    source: &'static str,
    needs_restart: bool,
}

fn detail(help: &str, flag: &str) -> AdvancedDetail {
    let lines = description(help, flag);
    let first = lines
        .first()
        .and_then(|line| definition(line))
        .map(|(_, rest)| rest.trim());
    let text = first
        .map(|rest| {
            rest.split_once("  ")
                .map_or("", |(_, description)| description.trim())
        })
        .into_iter()
        .chain(lines.iter().skip(1).map(|line| line.trim()))
        .filter(|line| !line.is_empty() && !line.starts_with("(env:"))
        .collect::<Vec<_>>()
        .join(" ");
    let candidates = text
        .split('(')
        .skip(1)
        .filter_map(|part| {
            // A remark in parentheses of its own may follow the value.
            let parenthesis = part.split_once(')').map_or(part, |(inside, _)| inside);
            let value = parenthesis
                .strip_prefix("default:")
                .or_else(|| {
                    parenthesis
                        .split_once(", default:")
                        .and_then(|(choices, value)| {
                            choices
                                .split(',')
                                .all(|choice| {
                                    let choice =
                                        choice.trim().strip_prefix("or ").unwrap_or(choice.trim());
                                    choice.starts_with('\'')
                                        && choice.ends_with('\'')
                                        && choice.len() > 2
                                })
                                .then_some(value)
                        })
                })?
                .trim();
            let value = match value.split_once(',') {
                Some((value, explanation))
                    if explanation.trim().split_once(" = ").is_some_and(
                        |(sentinel, meaning)| {
                            sentinel.parse::<f64>().is_ok_and(|n| n.is_finite())
                                && matches!(meaning, "disabled" | "auto" | "infinity")
                        },
                    ) || explanation.trim()
                        == format!("use random seed for {}", value.trim()) =>
                {
                    value.trim()
                }
                Some(_) => return None,
                None => value,
            };
            let value = value
                .strip_prefix('\'')
                .and_then(|value| value.strip_suffix('\''))
                .unwrap_or(value);
            (!value.is_empty()
                && !value.contains(char::is_whitespace)
                && value
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".+-_".contains(c)))
            .then(|| value.to_owned())
        })
        .collect::<Vec<_>>();
    let server_default = if text.matches("default:").count() == 1 && candidates.len() == 1 {
        Some(candidates[0].clone())
    } else {
        None
    };
    AdvancedDetail {
        description: text,
        server_default,
        source: "engine_default",
        needs_restart: true,
    }
}

#[derive(Debug, Clone)]
struct Parameter {
    flag: String,
    aliases: Vec<String>,
    values: Vec<String>,
    switch: bool,
}

#[cfg(any(not(target_os = "macos"), test))]
const LLAMA_PARAMS: &[(&str, &str)] = &[
    ("batch_size", "--batch-size"),
    ("ubatch_size", "--ubatch-size"),
    ("flash_attention", "--flash-attn"),
    ("cache_type_k", "--cache-type-k"),
    ("cache_type_v", "--cache-type-v"),
    ("parallel", "--parallel"),
    ("load_mode", "--load-mode"),
    ("temperature", "--temp"),
    ("top_p", "--top-p"),
    ("top_k", "--top-k"),
    ("min_p", "--min-p"),
    ("repeat_penalty", "--repeat-penalty"),
    ("seed", "--seed"),
    ("max_tokens", "--predict"),
    ("presence_penalty", "--presence-penalty"),
    ("frequency_penalty", "--frequency-penalty"),
    ("cache_ram_mib", "--cache-ram"),
    ("context_checkpoints", "--ctx-checkpoints"),
    ("stop_strings", "--reverse-prompt"),
    ("kv_unified_per_slot", "--kv-unified-per-slot"),
    ("split_mode", "--split-mode"),
    ("cpu_moe", "--cpu-moe"),
    ("model_alias", "--alias"),
    ("reasoning", "--reasoning"),
    ("reasoning_budget", "--reasoning-budget"),
    ("spec_type", "--spec-type"),
    ("mmproj", "--mmproj"),
];

/// What a refusal calls the option `field`: for the newer ones the name on
/// screen (desktop/src/lib/fieldLabels.ts), for the others still the key.
fn shown(field: &str) -> &str {
    match field {
        "model_alias" => "Model name",
        "reasoning" => "Thinking",
        "reasoning_budget" => "Thinking limit (tokens)",
        "spec_type" => "Repeated text",
        "mmproj" => "Picture file",
        other => other,
    }
}

fn invalid(field: &str, message: &str) -> IonError {
    IonError::validation(format!("Advanced option {} {message}", shown(field)))
}

/// Only inspect the definition and its wrapped description. Examples in other
/// parts of --help are not evidence that a value is available here.
fn description<'a>(help: &'a str, flag: &str) -> Vec<&'a str> {
    let mut lines = help.lines();
    let Some(first) =
        lines.find(|line| definition(line).is_some_and(|(names, _)| names.contains(&flag)))
    else {
        return Vec::new();
    };
    std::iter::once(first)
        .chain(lines.take_while(|line| line.starts_with("     ")))
        .collect()
}

impl Catalog {
    /// Device storage and tensor-split bounds are qualified for observed b12110.
    #[cfg(any(not(target_os = "macos"), test))]
    pub(super) fn qualify_tensor_split(&mut self, help: &str, qualified: bool) {
        if !qualified {
            return;
        }
        for (key, flag) in QUALIFIED_PLACEMENT_OPTIONS {
            let Some(spec) = self
                .llama_grammar
                .as_ref()
                .and_then(|grammar| grammar.lookup(flag))
                .filter(|spec| spec.arity == 1)
            else {
                continue;
            };
            self.fields.insert(
                key,
                Parameter {
                    flag: flag.into(),
                    aliases: spec.names.clone(),
                    values: Vec::new(),
                    switch: false,
                },
            );
            self.details.insert(key, detail(help, flag));
            if key == "n_cpu_moe" {
                self.details.get_mut(key).unwrap().description.push_str(" Expert weights in the first N model layers. Zero appends no mappings and does not undo inherited CPU placement. Positive values require a verified model layer count.");
            }
        }
    }

    #[cfg(any(not(target_os = "macos"), test))]
    pub(crate) fn llama(help: &str, grammar: Arc<OptionGrammar>) -> Self {
        let mut catalog = Self::default();
        for &(key, flag) in LLAMA_PARAMS {
            let Some(spec) = grammar.lookup(flag) else {
                continue;
            };
            let lines = description(help, flag);
            let mut values = Vec::new();
            match key {
                "flash_attention" if spec.arity == 0 => values.push("on".into()),
                "flash_attention" | "reasoning" => {
                    if let Some(hint) = lines
                        .first()
                        .and_then(|l| definition(l))
                        .and_then(|(_, r)| r.split_whitespace().next())
                    {
                        values.extend(
                            hint.trim_matches(['[', ']', '{', '}'])
                                .split('|')
                                .filter(|v| matches!(*v, "auto" | "on" | "off"))
                                .map(String::from),
                        );
                    }
                }
                "cache_type_k" | "cache_type_v" => {
                    let mut collecting = false;
                    for line in lines {
                        let trimmed = line.trim();
                        let text = if let Some(list) = trimmed.strip_prefix("allowed values:") {
                            list
                        } else if collecting {
                            trimmed
                        } else {
                            continue;
                        };
                        values.extend(
                            text.split(',')
                                .map(str::trim)
                                .filter(|v| {
                                    !v.is_empty()
                                        && v.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                                })
                                .map(String::from),
                        );
                        collecting = text.trim_end().ends_with(',');
                    }
                }
                // llama-server builds without --reasoning take only -1 and 0 as the limit,
                // and say so: "currently only one of: -1 for ..., or 0 to ... (default: -1)".
                "reasoning_budget" => {
                    let text = detail(help, flag).description;
                    if let Some((_, list)) = text.split_once("only one of:") {
                        values.extend(
                            list.split_whitespace()
                                .filter(|word| word.parse::<i32>().is_ok())
                                .map(String::from),
                        );
                    }
                }
                "spec_type" => {
                    values.extend(super::repeated_text::offered(&grammar, &lines).map(String::from))
                }
                "cpu_moe" => values.push("true".into()),
                "split_mode" => {
                    if let Some(hint) = lines
                        .first()
                        .and_then(|line| definition(line))
                        .and_then(|(_, rest)| rest.split_whitespace().next())
                        .and_then(|hint| hint.strip_prefix('{'))
                        .and_then(|hint| hint.strip_suffix('}'))
                    {
                        values.extend(
                            hint.split(',')
                                .filter(|value| {
                                    matches!(*value, "none" | "layer" | "row" | "tensor")
                                })
                                .map(String::from),
                        );
                    }
                }
                "load_mode" => {
                    values.extend(lines.iter().filter_map(|line| {
                        line.trim()
                            .strip_prefix("- ")?
                            .split_once(':')
                            .map(|(v, _)| v.to_owned())
                    }));
                }
                _ => (),
            }
            if matches!(
                key,
                "flash_attention"
                    | "cache_type_k"
                    | "cache_type_v"
                    | "load_mode"
                    | "split_mode"
                    | "reasoning"
                    | "spec_type"
            ) && values.is_empty()
            {
                continue;
            }
            if (key == "cpu_moe" && spec.arity != 0)
                || (spec.arity != 1
                    && !(matches!(key, "flash_attention" | "cpu_moe") && spec.arity == 0))
            {
                continue;
            }
            catalog.fields.insert(
                key,
                Parameter {
                    flag: flag.into(),
                    aliases: spec.names.clone(),
                    values,
                    switch: spec.arity == 0,
                },
            );
        }
        if !catalog.fields.contains_key("load_mode") && grammar.lookup("--load-mode").is_none() {
            let mut aliases = Vec::new();
            let mut values = Vec::new();
            for flag in ["--mlock", "--no-mmap"] {
                if let Some(spec) = grammar.lookup(flag).filter(|s| s.arity == 0) {
                    aliases.extend(spec.names.iter().cloned());
                    values.push(flag.trim_start_matches('-').into());
                }
            }
            if !values.is_empty() {
                catalog.fields.insert(
                    "load_mode",
                    Parameter {
                        flag: String::new(),
                        aliases,
                        values,
                        switch: true,
                    },
                );
            }
        }
        if let (Some(enabled), Some(disabled)) = (
            grammar
                .lookup("--kv-unified")
                .filter(|spec| spec.arity == 0),
            grammar
                .lookup("--no-kv-unified")
                .filter(|spec| spec.arity == 0),
        ) {
            let mut aliases = enabled.names.clone();
            aliases.extend(disabled.names.iter().cloned());
            aliases.sort();
            aliases.dedup();
            catalog.fields.insert(
                "kv_unified",
                Parameter {
                    flag: "--kv-unified".into(),
                    aliases,
                    values: vec!["true".into(), "false".into()],
                    switch: true,
                },
            );
        }
        catalog.details = catalog
            .fields
            .iter()
            .map(|(&key, parameter)| (key, detail(help, &parameter.flag)))
            .collect();
        if let Some(metadata) = catalog.details.get_mut("cpu_moe") {
            metadata.description.push_str(" Enable only: leaving this unset preserves inherited engine settings. There is no disable switch. Tensor buffer overrides are applied in order; the first matching override wins.");
        }
        catalog.llama_grammar = Some(grammar);
        catalog
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn mlx(help: &str) -> Self {
        // argparse's usage section also contains flags; only accept option definitions.
        let defines = |flag: &str| {
            help.lines()
                .any(|line| line.split_whitespace().next() == Some(flag))
        };
        let mut catalog = Self {
            lists_allowed_origins: defines(super::origins::MLX.name),
            ..Self::default()
        };
        for (key, flag) in [
            ("temperature", "--temp"),
            ("top_p", "--top-p"),
            ("top_k", "--top-k"),
            ("min_p", "--min-p"),
            ("repeat_penalty", "--repeat-penalty"),
            ("seed", "--seed"),
            ("max_tokens", "--max-tokens"),
        ] {
            if defines(flag) {
                catalog.fields.insert(
                    key,
                    Parameter {
                        flag: flag.into(),
                        aliases: vec![flag.into()],
                        values: Vec::new(),
                        switch: false,
                    },
                );
            }
        }
        catalog.details = catalog
            .fields
            .iter()
            .map(|(&key, parameter)| (key, detail(help, &parameter.flag)))
            .collect();
        catalog
    }

    /// Consume option values with the active engine's grammar. A quoted value
    /// may itself spell an option, e.g. --alias "--temp".
    fn extra_flags(&self, list: &[String]) -> Vec<String> {
        let mut flags = Vec::new();
        let mut words = list.iter();
        while let Some(word) = words.next() {
            let inline = word.split_once('=');
            let name = inline.map_or(word.as_str(), |(name, _)| name);
            let normalized = if self.llama_grammar.is_some() && name.starts_with("--") {
                name.replace('_', "-")
            } else {
                name.to_string()
            };
            let arity = match &self.llama_grammar {
                Some(g) => g.lookup(&normalized).map(|s| s.arity),
                None => super::mlx_options::arity(&normalized),
            }
            .unwrap_or(0);
            if inline.is_none() {
                for _ in 0..arity {
                    words.next();
                }
            }
            flags.push(normalized);
        }
        flags
    }

    fn public_fields(self) -> BTreeMap<&'static str, Vec<String>> {
        self.fields
            .into_iter()
            .map(|(name, p)| (name, p.values))
            .collect()
    }
}

pub(super) fn load_option(name: &str) -> bool {
    matches!(
        name,
        "--load-mode" | "-lm" | "--no-mmap" | "--mmap" | "--mlock"
    )
}

fn tensor_override_option(catalog: &Catalog, flag: &str) -> bool {
    matches!(flag, "--override-tensor" | "-ot")
        || catalog
            .llama_grammar
            .as_ref()
            .and_then(|grammar| grammar.lookup("--override-tensor"))
            .is_some_and(|spec| spec.names.iter().any(|name| name == flag))
}

/// CPU MoE appends a tensor mapping. Earlier inherited mappings win, so
/// do not promise the typed placement when their effect cannot be established.
pub(crate) fn validate_placement_inheritance(
    resolved: &super::launch::Resolved,
    config: &crate::commands::server::ServerConfig,
) -> IonResult<()> {
    use super::launch::EnvChange;
    if resolved.engine != "llamacpp"
        || config
            .advanced
            .as_deref()
            .and_then(|options| options.cpu_moe)
            != Some(true)
    {
        return Ok(());
    }
    if resolved.config_files.iter().any(|(_, present)| *present) {
        return Err(invalid("cpu_moe", "cannot verify earlier tensor mappings in an inherited engine configuration file. Leave CPU MoE unset to retain the engine's own placement precedence."));
    }
    let matches = |name: &str| {
        if cfg!(windows) {
            name.eq_ignore_ascii_case("LLAMA_ARG_OVERRIDE_TENSOR")
        } else {
            name == "LLAMA_ARG_OVERRIDE_TENSOR"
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
    if value.is_some_and(|value| !value.is_empty()) {
        return Err(invalid("cpu_moe", "overlaps inherited tensor buffer overrides. Leave CPU MoE unset or remove the inherited tensor overrides."));
    }
    Ok(())
}

/// Check the final assembled argv, including advisor proposals and later Extra
/// arguments. This guard diagnoses a proven incompatible combination; it does
/// not rewrite options or pretend to resolve engine-owned INI contents.
pub(crate) fn validate_placement_command(
    resolved: &super::launch::Resolved,
    prepared: &super::launch::PreparedLaunch,
) -> IonResult<()> {
    use super::launch::EnvChange;
    if resolved.engine != "llamacpp" {
        return Ok(());
    }
    let Some(grammar) = prepared.grammar.as_deref() else {
        return Ok(());
    };
    let environment = |expected: &str| {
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
                EnvChange::Set(name, next) if matches(name) => value = Some(next.as_str()),
                EnvChange::Remove(name) if matches(name) => value = None,
                _ => {}
            }
        }
        value
    };
    let Some(words) = prepared
        .command
        .as_std()
        .get_args()
        .map(|word| word.to_str())
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(());
    };
    validate_placement_words(
        grammar,
        &words,
        environment("LLAMA_ARG_SPLIT_MODE"),
        environment("LLAMA_ARG_FLASH_ATTN"),
        environment("LLAMA_ARG_CACHE_TYPE_V"),
        resolved.config_files.iter().any(|(_, present)| *present),
    )
}

/// Engine input order is INI, environment, then argv. A portable saved option
/// check supplies no machine inheritance; the final launch check supplies its
/// captured environment and marks uninspected INI files.
fn validate_placement_words(
    grammar: &OptionGrammar,
    words: &[&str],
    split: Option<&str>,
    flash: Option<&str>,
    cache_v: Option<&str>,
    unknown_ini: bool,
) -> IonResult<()> {
    // Keep states owned because argv and inherited values have separate lifetimes.
    let mut split_value = split.map(str::to_owned);
    let mut flash_value = flash.map(str::to_owned);
    let mut cache_v_value = cache_v.map(str::to_owned);
    let mut at = 0;
    while at < words.len() {
        let Some(spec) = grammar.lookup(words[at]) else {
            // Unknown arity prevents interpreting later words, but must not
            // erase an already established incompatibility.
            break;
        };
        let after = at + 1 + usize::from(spec.arity);
        if after > words.len() {
            break;
        }
        if spec.names.iter().any(|name| name == "--split-mode") && spec.arity == 1 {
            split_value = Some(words[at + 1].to_owned());
        }
        if spec.names.iter().any(|name| name == "--flash-attn") {
            flash_value = if spec.arity == 0 {
                Some("on".into())
            } else if spec.arity == 1 {
                Some(words[at + 1].to_owned())
            } else {
                None
            };
        }
        if spec.names.iter().any(|name| name == "--cache-type-v") && spec.arity == 1 {
            cache_v_value = Some(words[at + 1].to_owned());
        }
        at = after;
    }
    let tensor = split_value.as_deref() == Some("tensor");
    let disabled = flash_value
        .as_deref()
        .is_some_and(|value| matches!(value, "off" | "disabled" | "false" | "0"));
    if tensor && disabled {
        return Err(invalid("split_mode", "tensor requires Flash Attention on or auto. Change the final Flash Attention setting or use another split mode."));
    }
    let quantized_v = cache_v_value.as_deref().is_some_and(|value| {
        matches!(value, "q8_0" | "q4_0" | "q4_1" | "iq4_nl" | "q5_0" | "q5_1")
    });
    if quantized_v && disabled {
        return Err(invalid("cache_type_v", "quantized V cache requires Flash Attention on or auto. Change the final Flash Attention setting or use a non-quantized V cache type."));
    }
    if unknown_ini && ((tensor && flash_value.is_none()) || (disabled && split_value.is_none())) {
        return Err(invalid("split_mode", "cannot verify tensor split and Flash Attention compatibility in inherited engine configuration. Set an explicit split mode and Flash Attention value."));
    }
    Ok(())
}

fn representable_float(value: f64) -> bool {
    value.is_finite() && (value as f32).is_finite() && (value == 0.0 || value as f32 != 0.0)
}

impl AdvancedOptions {
    pub(crate) fn needs_placement_check(&self) -> bool {
        self.n_cpu_moe.is_some_and(|value| value > 0)
            || self.cache_type_v.is_some()
            || self.flash_attention.is_some()
            || self.devices.is_some()
            || self.tensor_split.is_some()
            || self.main_gpu.is_some()
            || self.split_mode.is_some()
            || self.cpu_moe.is_some()
    }

    pub(crate) fn words(
        &self,
        catalog: &Catalog,
        extras: [&[String]; 2],
    ) -> IonResult<Vec<String>> {
        let extra_flags = extras.map(|list| catalog.extra_flags(list));
        if self.n_cpu_moe.is_some_and(|value| value > 0) {
            if self.cpu_moe == Some(true) {
                return Err(invalid(
                    "n_cpu_moe",
                    "overlaps CPU MoE; select one expert placement control.",
                ));
            }
            if extra_flags.iter().flatten().any(|flag| {
                tensor_override_option(catalog, flag)
                    || super::moe::alternate_model_source(flag)
                    || matches!(flag.as_str(), "--cpu-moe" | "-cmoe" | "--override-kv")
            }) {
                return Err(invalid("n_cpu_moe", "conflicts with Extra arguments placement, metadata overrides, or alternate model sources. Remove the overlapping arguments or clear this option."));
            }
        }

        let mut words = Vec::new();
        let mut add = |key: &str, value: String, valid: bool| -> IonResult<()> {
            let param = catalog
                .fields
                .get(key)
                .ok_or_else(|| {
                    #[cfg(any(not(target_os = "macos"), test))]
                    if let (Some(error), Some(grammar)) =
                        (&catalog.placement_failure, &catalog.llama_grammar)
                    {
                        if QUALIFIED_PLACEMENT_OPTIONS.iter().any(|(field, flag)| {
                            *field == key && grammar.lookup(flag).is_some_and(|spec| spec.arity == 1)
                        }) {
                            return error.clone();
                        }
                    }
                    invalid(key, "is unavailable for this engine build. Clear the option or select a compatible engine build.")
                })?;
            if !valid || (!param.values.is_empty() && !param.values.contains(&value)) {
                return Err(invalid(
                    key,
                    "has an unsupported value. Choose a value offered by this engine build.",
                ));
            }
            for (source, list) in ["Settings", "this launch"].into_iter().zip(&extra_flags) {
                for flag in list {
                    if param.aliases.contains(flag)
                        || (key == "load_mode" && load_option(flag))
                        || (key == "cpu_moe" && tensor_override_option(catalog, flag))
                        || (key == "mmproj" && super::picture_file::source_option(flag))
                    {
                        return Err(invalid(
                            key,
                            &format!("also appears in Extra arguments in {source}. Remove one of the settings."),
                        ));
                    }
                }
            }
            if key == "kv_unified" {
                words.push(
                    if value == "true" {
                        "--kv-unified"
                    } else {
                        "--no-kv-unified"
                    }
                    .into(),
                );
            } else if param.flag.is_empty() {
                words.push(format!("--{value}"));
            } else {
                words.push(param.flag.clone());
                if !param.switch {
                    words.push(value);
                }
            }
            Ok(())
        };
        if let Some(count) = self.n_cpu_moe {
            add("n_cpu_moe", count.to_string(), (0..=512).contains(&count))?;
        }
        if let Some(devices) = &self.devices {
            let mut unique = std::collections::BTreeSet::new();
            let valid = !devices.is_empty()
                && devices.len() <= 16
                && devices
                    .iter()
                    .all(|name| super::devices::valid_name(name) && unique.insert(name))
                && (!devices.iter().any(|name| name == "none") || devices.len() == 1);
            add("devices", devices.join(","), valid)?;
        }
        if let Some(weights) = &self.tensor_split {
            let mut sum = 0.0f32;
            let valid = !weights.is_empty()
                && weights.len() < 16
                && weights.iter().all(|value| {
                    sum += *value as f32;
                    *value >= 0.0 && representable_float(*value) && sum.is_finite()
                });
            add(
                "tensor_split",
                weights
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
                valid,
            )?;
        }
        if let Some(index) = self.main_gpu {
            add("main_gpu", index.to_string(), true)?;
        }
        if let Some(v) = &self.split_mode {
            add("split_mode", v.clone(), true)?;
        }
        if let Some(v) = self.cpu_moe {
            add("cpu_moe", v.to_string(), v)?;
        }
        if let Some(v) = self.batch_size {
            add("batch_size", v.to_string(), v > 0 && v <= i32::MAX as u32)?;
        }
        if let Some(v) = self.ubatch_size {
            add("ubatch_size", v.to_string(), v > 0 && v <= i32::MAX as u32)?;
        }
        if let Some(v) = &self.flash_attention {
            add("flash_attention", v.clone(), true)?;
        }
        if let Some(v) = &self.cache_type_k {
            add("cache_type_k", v.clone(), true)?;
        }
        if let Some(v) = &self.cache_type_v {
            add("cache_type_v", v.clone(), true)?;
        }
        if let Some(v) = self.parallel {
            add("parallel", v.to_string(), v != 0)?;
        }
        if let Some(v) = &self.load_mode {
            add("load_mode", v.clone(), true)?;
        }
        if let Some(v) = self.temperature {
            add(
                "temperature",
                v.to_string(),
                representable_float(v) && v >= 0.0,
            )?;
        }
        if let Some(v) = self.top_p {
            add(
                "top_p",
                v.to_string(),
                representable_float(v) && (0.0..=1.0).contains(&v),
            )?;
        }
        if let Some(v) = self.top_k {
            add("top_k", v.to_string(), v >= 0)?;
        }
        if let Some(v) = self.min_p {
            add(
                "min_p",
                v.to_string(),
                representable_float(v) && (0.0..=1.0).contains(&v),
            )?;
        }
        if let Some(v) = self.repeat_penalty {
            add(
                "repeat_penalty",
                v.to_string(),
                representable_float(v) && v > 0.0 && (1.0 / v as f32).is_finite(),
            )?;
        }
        if let Some(v) = self.seed {
            add("seed", v.to_string(), (-1..=u32::MAX as i64).contains(&v))?;
        }
        if let Some(v) = self.max_tokens {
            add("max_tokens", v.to_string(), v >= -1)?;
        }
        if let Some(v) = self.presence_penalty {
            add("presence_penalty", v.to_string(), representable_float(v))?;
        }
        if let Some(v) = self.frequency_penalty {
            add("frequency_penalty", v.to_string(), representable_float(v))?;
        }
        if let Some(v) = self.cache_ram_mib {
            add("cache_ram_mib", v.to_string(), v >= -1)?;
        }
        if let Some(v) = self.context_checkpoints {
            add("context_checkpoints", v.to_string(), true)?;
        }
        if let Some(stops) = &self.stop_strings {
            for stop in stops {
                add("stop_strings", stop.clone(), !stop.contains('\0'))?;
            }
        }
        if let Some(value) = self.kv_unified {
            add("kv_unified", value.to_string(), true)?;
        }
        if let Some(value) = self.kv_unified_per_slot {
            add("kv_unified_per_slot", value.to_string(), true)?;
        }
        if let Some(name) = &self.model_alias {
            super::model_name::check(name).map_err(|why| invalid("model_alias", why))?;
            add("model_alias", name.clone(), true)?;
        }
        if let Some(choice) = &self.reasoning {
            add("reasoning", choice.clone(), true)?;
            for (source, list) in ["Settings", "this launch"].into_iter().zip(extras) {
                if super::thinking::switched(catalog.llama_grammar.as_deref(), list) {
                    return Err(invalid("reasoning", &format!("is also set by enable_thinking in --chat-template-kwargs in Extra arguments in {source}, which the engine would follow instead. Remove one of the settings.")));
                }
            }
        }
        if let Some(limit) = self.reasoning_budget {
            add("reasoning_budget", limit.to_string(), limit >= -1)?;
        }
        if let Some(kind) = &self.spec_type {
            add("spec_type", kind.clone(), true)?;
            for (source, flags) in ["Settings", "this launch"].into_iter().zip(&extra_flags) {
                if flags
                    .iter()
                    .any(|flag| flag == super::repeated_text::DEFAULTS)
                {
                    return Err(invalid("spec_type", &format!("is also set by --spec-default in Extra arguments in {source}. Remove one of the settings.")));
                }
                let names = super::repeated_text::DRAFT_MODEL.names;
                if let Some(flag) = flags.iter().find(|flag| names.contains(&flag.as_str())) {
                    return Err(invalid("spec_type", &format!("does not go with {flag} in Extra arguments in {source}: newer llama.cpp builds do not use a draft model with it. Remove one of the settings.")));
                }
            }
        }
        if let Some(file) = &self.mmproj {
            super::picture_file::check(file).map_err(|why| invalid("mmproj", why))?;
            add("mmproj", file.clone(), true)?;
        }
        if let Some(grammar) = &catalog.llama_grammar {
            let ordered = words
                .iter()
                .chain(extras[0])
                .chain(extras[1])
                .map(String::as_str)
                .collect::<Vec<_>>();
            validate_placement_words(grammar, &ordered, None, None, None, false)?;
            if self.spec_type.is_some() {
                super::repeated_text::check_batch(grammar, &ordered, |_| None)?;
            }
            if self.needs_placement_check() {
                let ordered = ordered.into_iter().map(str::to_owned).collect::<Vec<_>>();
                super::devices::validate_portable(&ordered, grammar, self)?;
            }
        }
        Ok(words)
    }
}

/// Why this engine build refuses the picture file `file` beside the Extra
/// arguments `extras` (Settings' and the setup's), in the start's words. None
/// too when those arguments are refused by themselves, and for a path that is
/// no full one, which `picture_file::refusal_of_setup` names.
#[cfg(not(target_os = "macos"))]
pub(crate) fn picture_file_refusal(
    file: &str,
    catalog: &Catalog,
    extras: [&[String]; 2],
) -> Option<String> {
    super::picture_file::check(file).ok()?;
    AdvancedOptions::default().words(catalog, extras).ok()?;
    let options = AdvancedOptions {
        mmproj: Some(file.into()),
        ..Default::default()
    };
    let refused = options.words(catalog, extras).err()?;
    Some(refused.to_string())
}

pub(crate) fn validate_saved(
    root: &crate::paths::DataRoot,
    config: &crate::commands::server::ServerConfig,
) -> IonResult<()> {
    let Some(options) = config
        .advanced
        .as_deref()
        .filter(|o| **o != AdvancedOptions::default())
    else {
        return Ok(());
    };
    let settings = crate::commands::settings::get_settings_sync(root)?;
    #[cfg(not(target_os = "macos"))]
    let (catalog, extras) = {
        let bin =
            super::llamacpp::resolve_llama_server(root, settings.llama_server_path.as_deref())?;
        (
            super::llamacpp::advanced_catalog(&bin.path)?,
            super::llamacpp::extra_lists(&settings, config)?,
        )
    };
    #[cfg(target_os = "macos")]
    let (catalog, extras) = (
        super::mlx::advanced_catalog(&super::mlx::venv_python(root)?)?,
        super::mlx_options::split(settings.extra_args.as_deref(), config.extra_args.as_deref())?,
    );
    validate_saved_options(options, &catalog, [&extras.0, &extras.1])
}

/// The portable saved-options validation also used by free Check. Discovery is
/// separate so deterministic option failures can be exercised without a model.
fn validate_saved_options(
    options: &AdvancedOptions,
    catalog: &Catalog,
    extras: [&[String]; 2],
) -> IonResult<()> {
    options.words(catalog, extras)?;
    Ok(())
}

async fn active_catalog(root: crate::paths::DataRoot) -> IonResult<Catalog> {
    tokio::task::spawn_blocking(move || {
        #[cfg(not(target_os = "macos"))]
        let catalog = {
            let settings = crate::commands::settings::get_settings_sync(&root)?;
            let bin = super::llamacpp::resolve_llama_server(
                &root,
                settings.llama_server_path.as_deref(),
            )?;
            super::llamacpp::advanced_catalog(&bin.path)?
        };
        #[cfg(target_os = "macos")]
        let catalog = super::mlx::advanced_catalog(&super::mlx::venv_python(&root)?)?;
        Ok(catalog)
    })
    .await
    .map_err(|error| {
        let message = "Engine option discovery stopped. Retry discovery or restart ion.".into();
        if error.is_cancelled() {
            IonError::upstream(message, true)
        } else {
            IonError::internal(message)
        }
    })?
}

pub async fn get_advanced_capabilities(
    state: crate::AppState,
) -> IonResult<BTreeMap<&'static str, Vec<String>>> {
    Ok(active_catalog(state.data_root.clone())
        .await?
        .public_fields())
}

pub async fn get_advanced_details(
    state: crate::AppState,
) -> IonResult<BTreeMap<&'static str, AdvancedDetail>> {
    Ok(active_catalog(state.data_root.clone()).await?.details)
}

#[cfg(test)]
mod tests {

    #[test]
    fn portable_saved_options_refuse_quantized_v_with_flash_off() {
        let catalog = llama_catalog(HELP);
        let options = AdvancedOptions {
            cache_type_v: Some("q8_0".into()),
            flash_attention: Some("off".into()),
            ..Default::default()
        };
        let error = super::validate_saved_options(&options, &catalog, [&[], &[]])
            .expect_err("quantized V cannot start with Flash Attention off");
        assert!(error
            .to_string()
            .contains("quantized V cache requires Flash Attention"));
        for value in ["q8_0", "q4_0", "q4_1", "iq4_nl", "q5_0", "q5_1"] {
            let options = AdvancedOptions {
                cache_type_v: Some(value.into()),
                ..Default::default()
            };
            let off = vec!["-fa".into(), "off".into()];
            assert!(super::validate_saved_options(&options, &catalog, [&off, &[]]).is_err());
            for enabled in ["on", "auto"] {
                let later = vec!["--flash-attn".into(), enabled.into()];
                assert!(super::validate_saved_options(&options, &catalog, [&off, &later]).is_ok());
            }
        }
        let off = AdvancedOptions {
            flash_attention: Some("off".into()),
            ..Default::default()
        };
        let quantized = vec!["-ctv".into(), "q8_0".into()];
        for value in ["f32", "f16", "bf16"] {
            let later = vec!["--cache-type-v".into(), value.into()];
            assert!(super::validate_saved_options(&off, &catalog, [&quantized, &later]).is_ok());
        }
        let opaque = vec!["--alias".into(), "--cache-type-v".into()];
        assert!(super::validate_saved_options(&off, &catalog, [&[], &opaque]).is_ok());
    }

    #[test]
    fn portable_saved_options_reject_known_tensor_flash_conflicts() {
        let catalog = llama_catalog(HELP);
        let tensor = AdvancedOptions {
            split_mode: Some("tensor".into()),
            ..Default::default()
        };
        let off = AdvancedOptions {
            flash_attention: Some("off".into()),
            ..Default::default()
        };
        let both = AdvancedOptions {
            flash_attention: Some("off".into()),
            ..tensor.clone()
        };
        assert!(super::validate_saved_options(&both, &catalog, [&[], &[]]).is_err());
        assert!(super::validate_saved_options(
            &both,
            &catalog,
            [&[], &["--unknown-option".into()]]
        )
        .is_err());
        for slot in 0..2 {
            let flash = vec!["-fa".into(), "off".into()];
            let split = vec!["-sm".into(), "tensor".into()];
            let mut extras: [&[String]; 2] = [&[], &[]];
            extras[slot] = &flash;
            assert!(super::validate_saved_options(&tensor, &catalog, extras).is_err());
            extras[slot] = &split;
            assert!(super::validate_saved_options(&off, &catalog, extras).is_err());
        }
        for later in ["on", "auto"] {
            let settings = vec!["-fa".into(), "off".into()];
            let launch = vec!["--flash-attn".into(), later.into()];
            assert!(super::validate_saved_options(&tensor, &catalog, [&settings, &launch]).is_ok());
        }
        let settings = vec!["-sm".into(), "tensor".into()];
        let launch = vec!["--split-mode".into(), "layer".into()];
        assert!(super::validate_saved_options(&off, &catalog, [&settings, &launch]).is_ok());
        // Portable save does not invent inherited host values.
        assert!(super::validate_saved_options(&tensor, &catalog, [&[], &[]]).is_ok());
        assert!(super::validate_saved_options(&off, &catalog, [&[], &[]]).is_ok());
    }

    #[test]
    fn device_fields_are_optional_qualified_and_preserve_order() {
        let mut catalog = llama_catalog(HELP);
        let options = AdvancedOptions {
            devices: Some(vec!["CUDA1".into(), "CUDA0".into()]),
            tensor_split: Some(vec![3.0, 1.0]),
            ..Default::default()
        };
        assert!(options.words(&catalog, [&[], &[]]).is_err());
        catalog.qualify_tensor_split(HELP, true);
        for (count, accepted) in [(16, true), (17, false)] {
            let device_list = AdvancedOptions {
                devices: Some((0..count).map(|i| format!("CUDA{i}")).collect()),
                ..Default::default()
            };
            assert_eq!(device_list.words(&catalog, [&[], &[]]).is_ok(), accepted);
        }

        assert_eq!(
            options.words(&catalog, [&[], &[]]).unwrap(),
            ["--device", "CUDA1,CUDA0", "--tensor-split", "3,1"]
        );
        assert_eq!(
            serde_json::from_value::<AdvancedOptions>(serde_json::to_value(&options).unwrap())
                .unwrap(),
            options
        );
        for weights in [
            vec![],
            vec![-1.0],
            vec![1e-300],
            vec![f32::MAX as f64, f32::MAX as f64],
            vec![1.0; 16],
        ] {
            let options = AdvancedOptions {
                tensor_split: Some(weights),
                ..Default::default()
            };
            assert!(options.words(&catalog, [&[], &[]]).is_err());
        }
        for devices in [
            vec![],
            vec!["none", "CUDA0"],
            vec!["CUDA0", "CUDA0"],
            vec!["CUDA0,CUDA1"],
            vec![""],
        ] {
            let options = AdvancedOptions {
                devices: Some(devices.into_iter().map(String::from).collect()),
                ..Default::default()
            };
            assert!(options.words(&catalog, [&[], &[]]).is_err());
        }
        for alias in ["-dev", "--device", "-ts", "--tensor-split"] {
            assert!(options
                .words(&catalog, [&[alias.into(), "value".into()], &[]])
                .is_err());
        }
        let main = AdvancedOptions {
            main_gpu: Some(-1),
            ..Default::default()
        };
        assert_eq!(
            main.words(&catalog, [&[], &[]]).unwrap(),
            ["--main-gpu", "-1"]
        );
        for alias in ["-mg", "--main-gpu"] {
            assert!(main
                .words(&catalog, [&[alias.into(), "0".into()], &[]])
                .is_err());
        }
        assert!(options.words(&Catalog::mlx(HELP), [&[], &[]]).is_err());
        let mut unqualified = llama_catalog(HELP);
        unqualified.qualify_tensor_split(HELP, false);
        assert!(!unqualified.fields.contains_key("tensor_split"));
    }

    #[test]
    fn portable_device_contradictions_fail_without_hardware_or_inherited_assumptions() {
        let mut catalog = llama_catalog(HELP);
        catalog.qualify_tensor_split(HELP, true);
        for (fields, extra, accepted) in [
            (
                serde_json::json!({"tensor_split":[1.0],"split_mode":"none"}),
                vec![],
                false,
            ),
            (
                serde_json::json!({"main_gpu":0,"split_mode":"layer"}),
                vec![],
                false,
            ),
            (
                serde_json::json!({"devices":["none"],"split_mode":"tensor","flash_attention":"auto"}),
                vec![],
                false,
            ),
            (
                serde_json::json!({"main_gpu":-1,"split_mode":"row"}),
                vec![],
                false,
            ),
            (
                serde_json::json!({"devices":["CUDA0"],"main_gpu":1,"split_mode":"none"}),
                vec![],
                false,
            ),
            (
                serde_json::json!({"devices":["CUDA0"]}),
                vec!["-mg", "1", "-sm", "none"],
                false,
            ),
            (
                serde_json::json!({"devices":["CUDA0"]}),
                vec!["-mg", "1", "-sm", "none", "-mg", "0"],
                true,
            ),
            (serde_json::json!({"devices":["CUDA0"]}), vec![], true),
            (serde_json::json!({"main_gpu":0}), vec![], true),
            (serde_json::json!({"tensor_split":[0.0]}), vec![], true),
        ] {
            let options: AdvancedOptions = serde_json::from_value(fields).unwrap();
            let extra = extra.into_iter().map(String::from).collect::<Vec<_>>();
            assert_eq!(
                super::validate_saved_options(&options, &catalog, [&[], &extra]).is_ok(),
                accepted,
                "{options:?} {extra:?}"
            );
        }
        for options in [
            AdvancedOptions {
                devices: Some(vec!["none".into()]),
                ..Default::default()
            },
            AdvancedOptions {
                tensor_split: Some(vec![0.0]),
                ..Default::default()
            },
            AdvancedOptions {
                main_gpu: Some(0),
                ..Default::default()
            },
            AdvancedOptions {
                split_mode: Some("layer".into()),
                ..Default::default()
            },
            AdvancedOptions {
                cpu_moe: Some(true),
                ..Default::default()
            },
        ] {
            assert!(options.needs_placement_check());
        }
        assert!(!AdvancedOptions::default().needs_placement_check());
        assert!(!AdvancedOptions {
            temperature: Some(0.7),
            ..Default::default()
        }
        .needs_placement_check());
    }

    #[test]
    fn review_round_one_qualification_keeps_the_cached_cause_for_affected_fields() {
        let mut catalog = llama_catalog(HELP);
        let settings = [&[][..], &[][..]];
        let fields = [
            serde_json::json!({"devices":["none"]}),
            serde_json::json!({"tensor_split":[1.0]}),
            serde_json::json!({"main_gpu":0}),
            serde_json::json!({"n_cpu_moe":2}),
        ];
        let timeout = "Reading the engine build timed out. Retry discovery.";
        for value in fields {
            let options: AdvancedOptions = serde_json::from_value(value).unwrap();
            catalog.placement_failure = None;
            let unavailable =
                serde_json::to_value(options.words(&catalog, settings).unwrap_err()).unwrap();
            assert_eq!(unavailable["error"]["code"], "validation.failed");
            catalog.placement_failure = Some(IonError::upstream(timeout.into(), true));
            let failed =
                serde_json::to_value(options.words(&catalog, settings).unwrap_err()).unwrap();
            assert_eq!(failed["error"]["code"], "upstream.unavailable");
            assert_eq!(failed["error"]["retryable"], true);
            assert_eq!(failed["error"]["message"], timeout);
        }
        let unaffected = AdvancedOptions {
            flash_attention: Some("auto".into()),
            ..Default::default()
        };
        assert!(unaffected.words(&catalog, settings).is_ok());
    }

    #[test]
    fn n_cpu_moe_is_qualified_bounded_append_only_and_portable() {
        let mut catalog = llama_catalog(HELP);
        let mut options = AdvancedOptions {
            n_cpu_moe: Some(2),
            ..Default::default()
        };
        assert!(options.words(&catalog, [&[], &[]]).is_err());
        catalog.qualify_tensor_split(HELP, true);
        for count in [0, 1, 512] {
            options.n_cpu_moe = Some(count);
            assert_eq!(
                options.words(&catalog, [&[], &[]]).unwrap(),
                ["--n-cpu-moe".to_string(), count.to_string()]
            );
            assert_eq!(
                serde_json::from_value::<AdvancedOptions>(serde_json::to_value(&options).unwrap())
                    .unwrap(),
                options
            );
        }
        for count in [-1, 513, i32::MAX] {
            options.n_cpu_moe = Some(count);
            assert!(options.words(&catalog, [&[], &[]]).is_err());
        }
        options.n_cpu_moe = Some(2);
        for extra in [
            vec!["-cmoe"],
            vec!["-ot", ".*=CPU"],
            vec!["--override-kv", "llama.block_count=int:1"],
            vec!["-ncmoe", "0"],
        ] {
            let extra = extra.into_iter().map(String::from).collect::<Vec<_>>();
            assert!(options.words(&catalog, [&extra, &[]]).is_err());
            assert!(options.words(&catalog, [&[], &extra]).is_err());
        }
        assert!(options
            .words(&catalog, [&[], &["--alias".into(), "-cmoe".into()]])
            .is_ok());
        assert!(options
            .words(&catalog, [&[], &["-hf".into(), "other-model".into()]])
            .is_err());
        options.n_cpu_moe = Some(0);
        assert!(options
            .words(&catalog, [&[], &["-hf".into(), "other-model".into()]])
            .is_ok());
        options.n_cpu_moe = Some(2);
        options.cpu_moe = Some(true);
        assert!(options.words(&catalog, [&[], &[]]).is_err());
        options.n_cpu_moe = Some(0);
        assert!(options.words(&catalog, [&[], &[]]).is_ok());
        options.cpu_moe = None;
        assert!(
            !options.needs_placement_check(),
            "zero needs no model facts"
        );
        assert!(options.words(&Catalog::mlx(HELP), [&[], &[]]).is_err());
    }

    const PLACEMENT_HELP: &str = "-sm, --split-mode {none,layer,row,tensor}  Split placement\n-cmoe, --cpu-moe  Keep experts on CPU\n-ot, --override-tensor PATTERN  Tensor mappings\n--alias NAME  Alias\n";

    #[test]
    fn placement_uses_advertised_choices_and_enable_only_switch() {
        let catalog = llama_catalog(PLACEMENT_HELP);
        for mode in ["none", "layer", "row", "tensor"] {
            let options = AdvancedOptions {
                split_mode: Some(mode.into()),
                cpu_moe: Some(true),
                ..Default::default()
            };
            assert_eq!(
                options.words(&catalog, [&[], &[]]).unwrap(),
                ["--split-mode", mode, "--cpu-moe"]
            );
            let roundtrip: AdvancedOptions =
                serde_json::from_value(serde_json::to_value(&options).unwrap()).unwrap();
            assert_eq!(options, roundtrip);
        }
        assert_eq!(catalog.fields["cpu_moe"].values, ["true"]);
        assert!(catalog.details["cpu_moe"]
            .description
            .contains("first matching override wins"));
        assert_eq!(catalog.details["cpu_moe"].server_default, None);
        assert!(AdvancedOptions::default()
            .words(&catalog, [&[], &[]])
            .unwrap()
            .is_empty());
        let disabled = AdvancedOptions {
            cpu_moe: Some(false),
            ..Default::default()
        };
        assert!(disabled.words(&catalog, [&[], &[]]).is_err());
        let options = AdvancedOptions {
            split_mode: Some("tensor".into()),
            ..Default::default()
        };
        assert!(options
            .words(
                &llama_catalog("-sm, --split-mode {none,layer}  Split"),
                [&[], &[]]
            )
            .is_err());
        assert!(options
            .words(&llama_catalog("-sm, --split-mode MODE  Split"), [&[], &[]])
            .is_err());
        assert!(options
            .words(&Catalog::mlx(PLACEMENT_HELP), [&[], &[]])
            .is_err());
        let enabled = AdvancedOptions {
            cpu_moe: Some(true),
            ..Default::default()
        };
        assert!(enabled
            .words(&llama_catalog("--cpu-moe N  Not a switch"), [&[], &[]])
            .is_err());
        assert!(enabled
            .words(&Catalog::mlx(PLACEMENT_HELP), [&[], &[]])
            .is_err());
    }

    #[test]
    fn placement_conflicts_use_grammar_and_both_extra_sources() {
        let catalog = llama_catalog(PLACEMENT_HELP);
        let options = AdvancedOptions {
            cpu_moe: Some(true),
            split_mode: Some("layer".into()),
            ..Default::default()
        };
        for flag in [
            "-cmoe",
            "--cpu-moe",
            "-ot",
            "--override-tensor",
            "--override_tensor",
            "-sm",
            "--split-mode",
        ] {
            let extra = vec![flag.to_owned(), "value".into()];
            assert!(options.words(&catalog, [&extra, &[]]).is_err(), "{flag}");
            assert!(options.words(&catalog, [&[], &extra]).is_err(), "{flag}");
        }
        // An option-shaped alias value is not a tensor mapping.
        assert!(options
            .words(&catalog, [&["--alias".into(), "-ot".into()], &[]])
            .is_ok());
    }

    #[test]
    fn placement_inheritance_is_checked_without_changing_engine_inputs() {
        use super::super::launch::{test_resolved, EnvChange};
        let mut resolved = test_resolved();
        resolved.engine = "llamacpp";
        resolved.inherited.clear();
        resolved.env.clear();
        resolved.config_files.clear();
        let mut config: crate::commands::server::ServerConfig = serde_json::from_value(
            serde_json::json!({"model_path":"model.gguf","host":"127.0.0.1","port":8080}),
        )
        .unwrap();
        config.advanced = Some(Box::new(AdvancedOptions {
            cpu_moe: Some(true),
            ..Default::default()
        }));
        assert!(super::validate_placement_inheritance(&resolved, &config).is_ok());
        resolved
            .inherited
            .push(("LLAMA_ARG_OVERRIDE_TENSOR".into(), ".*=CPU".into()));
        assert!(super::validate_placement_inheritance(&resolved, &config).is_err());
        resolved
            .env
            .push(EnvChange::Remove("LLAMA_ARG_OVERRIDE_TENSOR".into()));
        assert!(super::validate_placement_inheritance(&resolved, &config).is_ok());
        resolved.env.push(EnvChange::Set(
            "LLAMA_ARG_OVERRIDE_TENSOR".into(),
            ".*=CPU".into(),
        ));
        assert!(super::validate_placement_inheritance(&resolved, &config).is_err());
        resolved.inherited.clear();
        resolved.env.clear();
        resolved
            .config_files
            .push(("/example/config.ini".into(), false));
        assert!(super::validate_placement_inheritance(&resolved, &config).is_ok());
        resolved.config_files[0].1 = true;
        assert!(super::validate_placement_inheritance(&resolved, &config).is_err());
        config.advanced.as_mut().unwrap().cpu_moe = None;
        assert!(super::validate_placement_inheritance(&resolved, &config).is_ok());
        config.advanced.as_mut().unwrap().cpu_moe = Some(true);
        resolved.engine = "mlx";
        assert!(super::validate_placement_inheritance(&resolved, &config).is_ok());
    }
    #[test]
    fn details_keep_wrapped_help_and_only_unambiguous_defaults() {
        let help = "--temp N  Sampling temperature
          for generation (default: 0.8)
--top-p N  Probability
";
        let found = super::detail(help, "--temp");
        assert_eq!(found.server_default.as_deref(), Some("0.8"));
        assert!(found
            .description
            .contains("Sampling temperature for generation"));
        assert!(found.needs_restart);
        for (flag, default, explanation) in [
            ("--top-p", "0.95", "1.0 = disabled"),
            ("--repeat-penalty", "1.0", "1.0 = disabled"),
            ("--predict", "-1", "-1 = infinity"),
            ("--parallel", "-1", "-1 = auto"),
        ] {
            let help = format!("{flag} N  Setting (default: {default}, {explanation})");
            assert_eq!(
                super::detail(&help, flag).server_default.as_deref(),
                Some(default)
            );
        }

        assert_eq!(
            super::detail("--flash-attn [on|off|auto]  set Flash Attention use ('on', 'off', or 'auto', default: 'auto')", "--flash-attn").server_default.as_deref(),
            Some("auto")
        );
        assert_eq!(
            super::detail(
                "--seed SEED  RNG seed (default: -1, use random seed for -1)",
                "--seed"
            )
            .server_default
            .as_deref(),
            Some("-1")
        );
        assert_eq!(
            super::detail("--seed SEED  example default: -1", "--seed").server_default,
            None
        );
        assert_eq!(
            super::detail(
                "--temp N  Temperature (default: 1, if mode = fast)",
                "--temp"
            )
            .server_default,
            None
        );
        assert_eq!(
            super::detail("--top-k N  Top k (default: 40, 0 = disabled)", "--top-k")
                .server_default
                .as_deref(),
            Some("40")
        );
        assert_eq!(
            super::detail(
                "--temp N  Value (default: 8192, 0 for some models)",
                "--temp"
            )
            .server_default,
            None
        );
        assert_eq!(super::detail(help, "--top-p").server_default, None);
        assert_eq!(
            super::detail("--temp N  Value (default: model dependent)", "--temp").server_default,
            None
        );
        assert_eq!(
            super::detail("--temp N  Value (default: 1) (default: 2)", "--temp").server_default,
            None
        );
        for (value, default) in [
            ("'auto' (from the template)", Some("auto")),
            ("model dependent (see below)", None),
        ] {
            let help = format!("--temp N  Value (default: {value})");
            let found = super::detail(&help, "--temp").server_default;
            assert_eq!(found.as_deref(), default, "{value}");
        }
    }

    use super::*;

    #[test]
    fn repeat_penalty_must_have_a_finite_positive_float_reciprocal() {
        let catalog = llama_catalog(HELP);
        for value in [0.0, -0.1, f64::MIN_POSITIVE, f64::INFINITY] {
            let options = AdvancedOptions {
                repeat_penalty: Some(value),
                ..Default::default()
            };
            assert!(options.words(&catalog, [&[], &[]]).is_err());
        }
        let options = AdvancedOptions {
            repeat_penalty: Some(1.0),
            ..Default::default()
        };
        assert!(options.words(&catalog, [&[], &[]]).is_ok());
    }

    #[test]
    fn penalties_and_prompt_cache_round_trip_and_reject_conflicts() {
        let fields = serde_json::json!({
            "presence_penalty": -0.5, "frequency_penalty": 1.25,
            "cache_ram_mib": -1, "context_checkpoints": -1
        });
        let options: AdvancedOptions = serde_json::from_value(fields.clone()).unwrap();
        assert_eq!(serde_json::to_value(&options).unwrap(), fields);
        let catalog = llama_catalog(HELP);
        assert_eq!(
            options.words(&catalog, [&[], &[]]).unwrap(),
            [
                "--presence-penalty",
                "-0.5",
                "--frequency-penalty",
                "1.25",
                "--cache-ram",
                "-1",
                "--ctx-checkpoints",
                "-1"
            ]
        );
        for extra in [
            "--presence-penalty=0",
            "--frequency-penalty=0",
            "--cache-ram=0",
            "--swa-checkpoints=0",
        ] {
            assert!(
                options.words(&catalog, [&[], &[extra.into()]]).is_err(),
                "{extra}"
            );
        }
        assert!(options
            .words(&Catalog::mlx("  --temp TEMP  Temperature"), [&[], &[]])
            .is_err());
        assert_eq!(
            serde_json::from_str::<AdvancedOptions>("{}").unwrap(),
            AdvancedOptions::default()
        );
        for key in ["presence_penalty", "frequency_penalty"] {
            let mut invalid = fields.clone();
            invalid[key] = serde_json::json!(f64::MAX);
            assert!(serde_json::from_value::<AdvancedOptions>(invalid)
                .unwrap()
                .words(&catalog, [&[], &[]])
                .is_err());
        }
        let invalid = AdvancedOptions {
            cache_ram_mib: Some(-2),
            ..Default::default()
        };
        assert!(invalid.words(&catalog, [&[], &[]]).is_err());
    }

    #[test]
    fn float_controls_reject_underflow_but_accept_zero_and_subnormal_values() {
        let catalog = llama_catalog(HELP);
        for key in [
            "temperature",
            "top_p",
            "min_p",
            "presence_penalty",
            "frequency_penalty",
        ] {
            for value in [1e-300, -1e-300] {
                let options: AdvancedOptions =
                    serde_json::from_value(serde_json::json!({ key: value })).unwrap();
                assert!(
                    options.words(&catalog, [&[], &[]]).is_err(),
                    "{key} {value}"
                );
            }
            for value in [0.0, 1e-40] {
                let options: AdvancedOptions =
                    serde_json::from_value(serde_json::json!({ key: value })).unwrap();
                assert!(options.words(&catalog, [&[], &[]]).is_ok(), "{key} {value}");
            }
        }
        for key in ["presence_penalty", "frequency_penalty"] {
            let options: AdvancedOptions =
                serde_json::from_value(serde_json::json!({ key: -1e-40 })).unwrap();
            assert!(options.words(&catalog, [&[], &[]]).is_ok());
        }
    }

    #[test]
    fn stop_strings_preserve_each_argv_value_and_reject_alias_conflicts() {
        let fields = serde_json::json!({"stop_strings": ["  END\n", "", "  END\n"]});
        let options: AdvancedOptions = serde_json::from_value(fields.clone()).unwrap();
        assert_eq!(serde_json::to_value(&options).unwrap(), fields);
        let catalog = llama_catalog(HELP);
        assert_eq!(
            options.words(&catalog, [&[], &[]]).unwrap(),
            [
                "--reverse-prompt",
                "  END\n",
                "--reverse-prompt",
                "",
                "--reverse-prompt",
                "  END\n"
            ]
        );
        assert!(options
            .words(&catalog, [&["-r".into(), "other".into()], &[]])
            .is_err());
        assert!(options
            .words(&catalog, [&[], &["--reverse-prompt=other".into()]])
            .is_err());
        assert!(options
            .words(&Catalog::mlx("  --temp TEMP  Temperature"), [&[], &[]])
            .is_err());
        let nul = AdvancedOptions {
            stop_strings: Some(vec!["a\0b".into()]),
            ..Default::default()
        };
        assert!(nul.words(&catalog, [&[], &[]]).is_err());
    }

    #[test]
    fn unified_kv_preserves_false_and_requires_both_switches() {
        let catalog = llama_catalog(HELP);
        for (value, flag) in [(true, "--kv-unified"), (false, "--no-kv-unified")] {
            let options = AdvancedOptions {
                kv_unified: Some(value),
                ..Default::default()
            };
            assert_eq!(options.words(&catalog, [&[], &[]]).unwrap(), [flag]);
            assert_eq!(serde_json::to_value(&options).unwrap()["kv_unified"], value);
            for alias in ["--kv-unified", "--no-kv-unified", "-kvu", "-no-kvu"] {
                assert!(options.words(&catalog, [&[], &[alias.into()]]).is_err());
            }
            assert!(options
                .words(&Catalog::mlx("  --temp TEMP  Temperature"), [&[], &[]])
                .is_err());
        }
        let incomplete = HELP.replace(", -no-kvu, --no-kv-unified", "");
        assert!(!llama_catalog(&incomplete).fields.contains_key("kv_unified"));
        assert!(AdvancedOptions::default()
            .words(&catalog, [&[], &[]])
            .unwrap()
            .is_empty());
        for value in [i32::MIN, -1, 0, 1, i32::MAX] {
            let options = AdvancedOptions {
                kv_unified_per_slot: Some(value),
                ..Default::default()
            };
            assert_eq!(
                options.words(&catalog, [&[], &[]]).unwrap(),
                ["--kv-unified-per-slot".to_string(), value.to_string()]
            );
            assert!(options
                .words(&catalog, [&["--kv-unified-per-slot=32".into()], &[]])
                .is_err());
        }
        for value in [i32::MIN, -2, -1, 1, i32::MAX] {
            let options = AdvancedOptions {
                parallel: Some(value),
                ..Default::default()
            };
            assert_eq!(
                options.words(&catalog, [&[], &[]]).unwrap(),
                ["--parallel".to_string(), value.to_string()]
            );
        }
    }

    fn llama_catalog(help: &str) -> Catalog {
        Catalog::llama(
            help,
            Arc::new(
                OptionGrammar::from_help(&format!(
                    "{help}\n--model PATH  Model\n--host HOST  Host\n--port PORT  Port\n"
                ))
                .unwrap(),
            ),
        )
    }
    const HELP: &str = include_str!("fixtures/llama-server-help-master.txt");

    #[test]
    fn installed_definitions_supply_enum_values_and_all_parameters() {
        let catalog = llama_catalog(HELP);
        assert_eq!(catalog.fields.len(), 28);
        assert_eq!(
            catalog.fields["load_mode"].values,
            ["auto", "none", "mmap", "mlock", "mmap+mlock", "dio"]
        );
        assert!(catalog.fields["cache_type_k"]
            .values
            .contains(&"q5_1".to_string()));
        assert_eq!(
            catalog.fields["flash_attention"].values,
            ["on", "off", "auto"]
        );
        assert_eq!(catalog.fields["reasoning"].values, ["on", "off", "auto"]);
        assert_eq!(
            ["reasoning", "reasoning_budget"]
                .map(|key| catalog.details[key].server_default.as_deref()),
            [Some("auto"), Some("-1")]
        );
        let options:AdvancedOptions=serde_json::from_value(serde_json::json!({
            "batch_size":640,"ubatch_size":128,"flash_attention":"off","cache_type_k":"q8_0","cache_type_v":"f16",
            "parallel":2,"load_mode":"none","temperature":0.4,"top_p":0.8,"top_k":30,
            "min_p":0.12,"repeat_penalty":1.15,"seed":37,"max_tokens":100
        })).unwrap();
        assert_eq!(
            options.words(&catalog, [&[], &[]]).unwrap(),
            [
                "--batch-size",
                "640",
                "--ubatch-size",
                "128",
                "--flash-attn",
                "off",
                "--cache-type-k",
                "q8_0",
                "--cache-type-v",
                "f16",
                "--parallel",
                "2",
                "--load-mode",
                "none",
                "--temp",
                "0.4",
                "--top-p",
                "0.8",
                "--top-k",
                "30",
                "--min-p",
                "0.12",
                "--repeat-penalty",
                "1.15",
                "--seed",
                "37",
                "--predict",
                "100"
            ]
        );
        assert!(AdvancedOptions::default()
            .words(&catalog, [&[], &[]])
            .unwrap()
            .is_empty());
    }

    #[test]
    fn invalid_field_values_are_refused_by_name() {
        let catalog = llama_catalog(HELP);
        for (field, bad) in [
            ("batch_size", "0"),
            ("ubatch_size", "2147483648"),
            ("temperature", "-0.5"),
            ("top_k", "-1"),
            ("parallel", "0"),
            ("max_tokens", "-3"),
            ("top_p", "1.01"),
            ("min_p", "-0.2"),
            ("seed", "4294967296"),
            ("repeat_penalty", "-0.1"),
            ("flash_attention", r#""yes""#),
            ("cache_type_k", r#""tbd""#),
            ("cache_type_v", r#""future""#),
            ("load_mode", r#""arbitrary""#),
        ] {
            let options: AdvancedOptions =
                serde_json::from_str(&format!(r#"{{"{field}":{bad}}}"#)).unwrap();
            assert!(options
                .words(&catalog, [&[], &[]])
                .unwrap_err()
                .to_string()
                .contains(field));
        }
    }

    #[test]
    fn named_extra_option_conflicts_in_either_source_but_an_option_shaped_value_does_not() {
        let catalog = llama_catalog(HELP);
        let opts = AdvancedOptions {
            batch_size: Some(640),
            temperature: Some(0.6),
            ..Default::default()
        };
        for flag in ["-b", "--batch_size", "--batch-size=1", "--temperature"] {
            let extra = vec![flag.to_string(), "1".into()];
            for (lists, source) in [
                ([extra.as_slice(), &[][..]], "Settings"),
                ([&[][..], extra.as_slice()], "this launch"),
            ] {
                let err = opts.words(&catalog, lists).unwrap_err().to_string();
                assert!(
                    err.contains(source)
                        && err.contains(if flag == "--temperature" {
                            "temperature"
                        } else {
                            "batch_size"
                        })
                );
            }
        }
        let alias = vec!["--alias".into(), "--temp".into()];
        assert!(opts.words(&catalog, [&alias, &[]]).is_ok());
    }

    #[test]
    fn a_model_name_reaches_the_engine_as_one_word_and_is_refused_twice_or_as_a_list() {
        let catalog = llama_catalog(HELP);
        let named = |name: &str| AdvancedOptions {
            model_alias: Some(name.into()),
            ..Default::default()
        };
        for name in [r#"Llama "3.3" 70B"#, "org/model", "-m", "--temp"] {
            assert_eq!(
                named(name).words(&catalog, [&[], &[]]).unwrap(),
                ["--alias", name]
            );
        }
        let refusal = |name: &str| {
            let error = named(name).words(&catalog, [&[], &[]]).unwrap_err();
            error.to_string()
        };
        assert!(refusal("a,b").contains("Model name holds a comma"));
        assert!(refusal("a\0b").contains("Model name holds a null character"));
        for flag in ["--alias", "-a", "--alias=x", "-a=x"] {
            let extra = vec![flag.to_string(), "x".into()];
            for (lists, source) in [
                ([extra.as_slice(), &[][..]], "Settings"),
                ([&[][..], extra.as_slice()], "this launch"),
            ] {
                let error = named("x").words(&catalog, lists).unwrap_err().to_string();
                assert!(
                    error.contains("Model name") && error.contains(source),
                    "{flag}: {error}"
                );
            }
        }
        // The value of another option is not the option.
        let value = vec!["--reverse-prompt".to_string(), "--alias".into()];
        assert!(named("x").words(&catalog, [&value, &[]]).is_ok());
        let without = llama_catalog("--temp N  Temperature\n");
        assert!(!without.fields.contains_key("model_alias"));
        assert!(named("x").words(&without, [&[], &[]]).is_err());
    }

    fn thinking(value: serde_json::Value) -> AdvancedOptions {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn thinking_and_its_limit_reach_the_engine_only_when_set_and_only_as_it_takes_them() {
        let catalog = llama_catalog(HELP);
        let words = |value| thinking(value).words(&catalog, [&[], &[]]);
        for (set, expected) in [
            (serde_json::json!({}), &[][..]),
            (
                serde_json::json!({"reasoning": "off"}),
                &["--reasoning", "off"],
            ),
            (
                serde_json::json!({"reasoning": "on", "reasoning_budget": 0}),
                &["--reasoning", "on", "--reasoning-budget", "0"],
            ),
            (
                serde_json::json!({"reasoning_budget": -1}),
                &["--reasoning-budget", "-1"],
            ),
            (
                serde_json::json!({"reasoning_budget": i32::MAX}),
                &["--reasoning-budget", "2147483647"],
            ),
        ] {
            // What is stored is what was set, so an older file stays as it is.
            assert_eq!(serde_json::to_value(thinking(set.clone())).unwrap(), set);
            assert_eq!(words(set.clone()).unwrap(), expected, "{set}");
        }
        for (refused, key) in [
            (
                serde_json::json!({"reasoning_budget": -2}),
                "Thinking limit (tokens)",
            ),
            (serde_json::json!({"reasoning": "ON"}), "Thinking"),
            (serde_json::json!({"reasoning": ""}), "Thinking"),
        ] {
            let error = words(refused).unwrap_err().to_string();
            assert!(
                error.contains(&format!("{key} has an unsupported")),
                "{error}"
            );
        }
        for not_whole in [serde_json::json!(5.7), serde_json::json!(2147483648u64)] {
            let read = serde_json::from_value::<AdvancedOptions>(
                serde_json::json!({ "reasoning_budget": not_whole }),
            );
            assert!(read.is_err());
        }
        // Each needs its own option of the build, and Thinking a build that says on and off.
        let limit_only = llama_catalog("--reasoning-budget N  limit\n--reasoning MODE  mode\n");
        assert!(thinking(serde_json::json!({"reasoning_budget": 5}))
            .words(&limit_only, [&[], &[]])
            .is_ok());
        assert!(thinking(serde_json::json!({"reasoning": "on"}))
            .words(&limit_only, [&[], &[]])
            .is_err());
        assert!(!limit_only.fields.contains_key("reasoning"));
    }

    /// The limit as llama-server b5904 to b8286 list it, wrapped as they wrap it.
    const EARLY_LIMIT_HELP: &str = r#"----- common params -----

--reasoning-format FORMAT               controls whether thought tags are allowed; one of:
                                        - none: leaves thoughts unparsed in `message.content`
--reasoning-budget N                    controls the amount of thinking allowed; currently only one of: -1 for
                                        unrestricted thinking budget, or 0 to disable thinking (default: -1)
                                        (env: LLAMA_ARG_THINK_BUDGET)
--chat-template JINJA_TEMPLATE          set custom jinja chat template (default: template taken from model's
                                        metadata)
"#;

    #[test]
    fn a_build_that_takes_only_two_limits_is_given_no_other() {
        let early = llama_catalog(EARLY_LIMIT_HELP);
        assert!(!early.fields.contains_key("reasoning"));
        assert_eq!(
            early.clone().public_fields()["reasoning_budget"],
            ["-1", "0"]
        );
        assert_eq!(
            early.details["reasoning_budget"].server_default.as_deref(),
            Some("-1")
        );
        // A build that takes any limit names no values.
        let current = llama_catalog(HELP);
        assert!(current.clone().public_fields()["reasoning_budget"].is_empty());
        for (limit, early_takes_it) in [(-1, true), (0, true), (1, false), (20, false)] {
            let options = thinking(serde_json::json!({ "reasoning_budget": limit }));
            let passed = ["--reasoning-budget".to_string(), limit.to_string()];
            assert_eq!(options.words(&current, [&[], &[]]).unwrap(), passed);
            match options.words(&early, [&[], &[]]) {
                Ok(words) => assert!(early_takes_it && words == passed, "{limit}: {words:?}"),
                Err(error) => assert!(
                    !early_takes_it
                        && error
                            .to_string()
                            .contains("Thinking limit (tokens) has an unsupported value"),
                    "{limit}: {error}"
                ),
            }
        }
    }

    #[test]
    fn thinking_and_its_limit_are_refused_beside_the_same_option_in_extra_arguments() {
        let catalog = llama_catalog(HELP);
        let choice = thinking(serde_json::json!({"reasoning": "on"}));
        let limit = thinking(serde_json::json!({"reasoning_budget": 20}));
        let kwargs = r#"{"a":1,"enable_thinking":true}"#;
        let lists = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        for (options, key, extra) in [
            (&choice, "Thinking", lists(&["--reasoning", "on"])),
            (&choice, "Thinking", lists(&["-rea", "off"])),
            (&choice, "Thinking", lists(&["--reasoning=off"])),
            (&choice, "Thinking", lists(&["-rea=off"])),
            (
                &choice,
                "Thinking",
                lists(&["--chat-template-kwargs", kwargs]),
            ),
            (
                &choice,
                "Thinking",
                lists(&["--temp", "1", "--chat_template_kwargs", kwargs]),
            ),
            (
                &limit,
                "Thinking limit (tokens)",
                lists(&["--reasoning-budget", "5"]),
            ),
            (
                &limit,
                "Thinking limit (tokens)",
                lists(&["--reasoning_budget", "5"]),
            ),
            (
                &limit,
                "Thinking limit (tokens)",
                lists(&["--reasoning-budget=5"]),
            ),
        ] {
            for (lists, source) in [
                ([extra.as_slice(), &[][..]], "Settings"),
                ([&[][..], extra.as_slice()], "this launch"),
            ] {
                let error = options.words(&catalog, lists).unwrap_err().to_string();
                assert!(
                    error.contains(&format!("Advanced option {key} "))
                        && error.contains(&format!("in Extra arguments in {source}")),
                    "{extra:?}: {error}"
                );
            }
        }
        // Each stands beside the other's option, their neighbours, and a value that only looks like one.
        let neighbours = [
            &["--reasoning-effort", "low", "--reasoning-format", "none"][..],
            &["--reasoning-budget-message", "Time is up."],
            &["--chat-template-kwargs", r#"{"a":1}"#],
            &["--alias", "--reasoning"],
            &["--alias", kwargs],
        ];
        for extra in neighbours {
            for options in [&choice, &limit] {
                assert!(
                    options.words(&catalog, [&lists(extra), &[]]).is_ok(),
                    "{extra:?}"
                );
            }
        }
        for (options, extra) in [
            (&limit, lists(&["-rea", "off"])),
            (&limit, lists(&["--chat-template-kwargs", kwargs])),
            (&choice, lists(&["--reasoning-budget", "5"])),
        ] {
            assert!(options.words(&catalog, [&extra, &[]]).is_ok(), "{extra:?}");
        }
    }

    #[test]
    fn repeated_text_reaches_the_engine_only_when_set_and_only_where_the_build_has_it() {
        let set = |value| serde_json::from_value::<AdvancedOptions>(value).unwrap();
        let on = serde_json::json!({"spec_type": "ngram-mod"});
        let current = llama_catalog(HELP);
        assert_eq!(current.fields["spec_type"].values, ["ngram-mod"]);
        // What is stored is what was set, so an older file stays as it is.
        for (stored, expected) in [
            (serde_json::json!({}), &[][..]),
            (on.clone(), &["--spec-type", "ngram-mod"]),
        ] {
            let options = set(stored.clone());
            assert_eq!(serde_json::to_value(&options).unwrap(), stored);
            assert_eq!(options.words(&current, [&[], &[]]).unwrap(), expected);
        }
        for other in ["", "on", "none", "draft-simple", "ngram-mod,none"] {
            let error = set(serde_json::json!({ "spec_type": other }))
                .words(&current, [&[], &[]])
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("Repeated text has an unsupported"),
                "{error}"
            );
        }
        // As the builds before this one listed it, and two that do not have it.
        let lengths = "--spec-ngram-mod-n-match N  match length (default: 24)\n";
        for (kinds, lengths, there) in [
            ("[none|ngram-cache|ngram-mod]", lengths, true),
            ("none,ngram-mod,ngram-cache", lengths, true),
            ("[none|ngram-cache|ngram-mod]", "", false),
            ("[none|ngram-cache|ngram-map-k]", lengths, false),
        ] {
            let help =
                format!("--spec-type {kinds}  type of guessing, for example ngram-mod\n{lengths}");
            let catalog = llama_catalog(&help);
            assert_eq!(catalog.fields.contains_key("spec_type"), there, "{help}");
            let words = set(on.clone()).words(&catalog, [&[], &[]]);
            assert_eq!(words.is_ok(), there, "{help}");
        }
    }

    #[test]
    fn repeated_text_is_refused_beside_another_such_choice_in_extra_arguments() {
        let catalog = llama_catalog(HELP);
        let on = AdvancedOptions {
            spec_type: Some("ngram-mod".into()),
            ..Default::default()
        };
        let lists = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        for extra in [
            &["--spec-type", "ngram-mod"][..],
            &["--temp", "1", "--spec_type", "none"],
            &["--spec-type=ngram-simple"],
            &["--spec-default"],
            &["--spec_default"],
            // A newer llama-server guesses with these by itself only while no
            // kind is asked for.
            &["--spec-draft-model", "x.gguf"],
            &["--spec_draft_model", "x.gguf"],
            &["-md", "x.gguf"],
            &["--model-draft", "x.gguf"],
            &["--spec-draft-hf", "org/repo"],
            &["-hfd", "org/repo"],
            &["-hfrd", "org/repo"],
            &["--hf-repo-draft", "org/repo"],
        ] {
            let extra = lists(extra);
            for (given, source) in [
                ([extra.as_slice(), &[][..]], "Settings"),
                ([&[][..], extra.as_slice()], "this launch"),
            ] {
                let error = on.words(&catalog, given).unwrap_err().to_string();
                assert!(
                    error.contains("Advanced option Repeated text ")
                        && error.contains(&format!("in Extra arguments in {source}")),
                    "{extra:?}: {error}"
                );
                // Without the choice, a setup with its own option stays as it was.
                assert!(AdvancedOptions::default().words(&catalog, given).is_ok());
            }
        }
        for extra in [
            &["--spec-ngram-mod-n-max", "32"][..],
            &["--spec-draft-n-max", "8"],
            &["--alias", "--spec-default"],
            &["--alias", "-md"],
        ] {
            assert!(
                on.words(&catalog, [&lists(extra), &[]]).is_ok(),
                "{extra:?}"
            );
        }
    }

    /// b12110 stopped in the middle of an answer with a batch of 64 and one
    /// slot, 200 and four, and a micro-batch of 64, or eight slots, with
    /// `--embedding`; it answered with 65, 260, 65 and seven slots.
    #[test]
    fn repeated_text_needs_a_batch_that_holds_the_guesses_of_every_slot() {
        let catalog = llama_catalog(HELP);
        let check = |batch: Option<u32>, parallel: Option<i32>, extra: &[&str]| {
            let options = AdvancedOptions {
                spec_type: Some("ngram-mod".into()),
                batch_size: batch,
                parallel,
                ..Default::default()
            };
            let extra: Vec<String> = extra.iter().map(|w| w.to_string()).collect();
            options
                .words(&catalog, [&[], &extra])
                .map(drop)
                .map_err(|error| error.to_string())
        };
        let shorter = ["--spec-ngram-mod-n-max", "31"];
        for (batch, parallel, extra, needed) in [
            (Some(64), Some(1), &[][..], 65),
            (Some(200), Some(4), &[], 260),
            (Some(200), None, &[], 260),
            (Some(31), Some(1), &shorter, 32),
            (None, Some(32), &[], 2080),
            (None, Some(8), &["--embedding"], 520),
            (None, Some(8), &["--reranking"], 520),
            (None, Some(1), &["--embedding", "-ub", "64"], 65),
            (None, None, &["-b", "64", "-np", "1"], 65),
        ] {
            let error = check(batch, parallel, extra).unwrap_err();
            assert!(
                error.contains(&format!("atch size of at least {needed} ")),
                "{error}"
            );
        }
        for (batch, parallel, extra) in [
            (None, None, &[][..]),
            (Some(65), Some(1), &[]),
            (Some(260), Some(4), &[]),
            (Some(260), None, &[]),
            (Some(32), Some(1), &shorter),
            (None, Some(31), &[]),
            (None, Some(7), &["--embedding"]),
            (None, Some(1), &["--embedding", "-ub", "65"]),
            (None, Some(1), &["-ub", "64"]),
            (None, None, &["-b", "64", "-np", "1", "-b", "65"]),
        ] {
            assert_eq!(check(batch, parallel, extra), Ok(()), "{batch:?}");
        }
        let small = AdvancedOptions {
            batch_size: Some(64),
            ..Default::default()
        };
        assert!(small.words(&catalog, [&[], &[]]).is_ok());
    }

    #[test]
    fn a_picture_file_is_passed_as_it_is_and_refused_beside_another_source_of_one() {
        let catalog = llama_catalog(HELP);
        let file = std::env::temp_dir()
            .join("a folder")
            .join("mmproj, x=1.gguf")
            .to_string_lossy()
            .into_owned();
        let options: AdvancedOptions =
            serde_json::from_value(serde_json::json!({ "mmproj": file })).unwrap();
        assert_eq!(
            options.words(&catalog, [&[], &[]]).unwrap(),
            ["--mmproj", file.as_str()]
        );
        assert_eq!(
            AdvancedOptions::default()
                .words(&catalog, [&[], &[]])
                .unwrap(),
            [""; 0]
        );
        let lists = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        for extra in [
            &["--mmproj", "/m/p.gguf"][..],
            &["-mm", "/m/p.gguf"],
            &["--mmproj=/m/p.gguf"],
            &["--mmproj-url", "https://h.invalid/x"],
            &["--mmproj_url", "https://h.invalid/x"],
            &["-mmu", "https://h.invalid/x"],
            &["--mmproj-auto"],
            &["--no-mmproj"],
            &["--no-mmproj-auto"],
        ] {
            let extra = lists(extra);
            for (lists, source) in [
                ([extra.as_slice(), &[][..]], "Settings"),
                ([&[][..], extra.as_slice()], "this launch"),
            ] {
                let error = options.words(&catalog, lists).unwrap_err().to_string();
                assert!(
                    error.contains(
                        "Advanced option Picture file also appears in Extra arguments in "
                    ) && error.contains(source),
                    "{extra:?}: {error}"
                );
                // Without the field the same arguments work as before.
                let others = AdvancedOptions::default();
                assert_eq!(others.words(&catalog, lists).unwrap(), [""; 0]);
            }
        }
        for extra in [
            &["--no-mmproj-offload"][..],
            &["--mmproj-offload"],
            &["--image-min-tokens", "64"],
            &["--alias", "--mmproj"],
        ] {
            assert!(
                options.words(&catalog, [&lists(extra), &[]]).is_ok(),
                "{extra:?}"
            );
        }
        let relative: AdvancedOptions =
            serde_json::from_value(serde_json::json!({ "mmproj": "mmproj.gguf" })).unwrap();
        let error = relative
            .words(&catalog, [&[], &[]])
            .unwrap_err()
            .to_string();
        assert!(error.contains("full path"), "{error}");
        // An engine without the option refuses the field and says so.
        let old = llama_catalog("--port PORT  port\n");
        let error = options.words(&old, [&[], &[]]).unwrap_err().to_string();
        assert!(error.contains("Picture file is unavailable"), "{error}");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn doctor_hears_a_starts_words_on_the_picture_file_and_not_on_the_arguments_alone() {
        let catalog = llama_catalog(HELP);
        let path = std::env::temp_dir().join("mmproj.gguf");
        let file = path.to_str().unwrap();
        let lists = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let twice = lists(&["--mmproj", "/m/p.gguf"]);
        let says = |file: &str, catalog: &Catalog, extra: &[String]| {
            picture_file_refusal(file, catalog, [&[], extra])
        };
        assert_eq!(says(file, &catalog, &[]), None);
        let text = says(file, &catalog, &twice).unwrap();
        assert!(
            text.contains("Picture file also appears in Extra arguments"),
            "{text}"
        );
        let old = llama_catalog("--port PORT  port\n");
        let text = says(file, &old, &[]).unwrap();
        assert!(text.contains("Picture file is unavailable"), "{text}");
        // Refused without a picture file as well.
        let alone = lists(&["--split-mode", "tensor", "--flash-attn", "off"]);
        assert!(AdvancedOptions::default()
            .words(&catalog, [&[], &alone])
            .is_err());
        assert_eq!(says(file, &catalog, &alone), None);
        assert_eq!(says("mmproj.gguf", &catalog, &[]), None);
    }

    #[test]
    fn legacy_load_and_flash_use_only_advertised_bare_switches() {
        let catalog=llama_catalog("--host HOST  bind\n--port PORT  port\n-m, --model PATH  model\n--mlock  lock\n--no-mmap  disable mmap\n-fa, --flash-attn  flash\n");
        assert_eq!(catalog.fields["load_mode"].values, ["mlock", "no-mmap"]);
        let opts = AdvancedOptions {
            flash_attention: Some("on".into()),
            load_mode: Some("no-mmap".into()),
            ..Default::default()
        };
        assert_eq!(
            opts.words(&catalog, [&[], &[]]).unwrap(),
            ["--flash-attn", "--no-mmap"]
        );
        assert!(AdvancedOptions {
            batch_size: Some(2),
            ..Default::default()
        }
        .words(&catalog, [&[], &[]])
        .is_err());
    }

    #[test]
    fn mlx_uses_only_server_sampling_definitions() {
        let cat=Catalog::mlx("usage: server [--seed SEED]\n  --temp TEMP    Temperature\n  --top-p TOP_P    Top p\n  --max-tokens MAX_TOKENS   Limit\n");
        assert_eq!(cat.fields.len(), 3);
        let opts = AdvancedOptions {
            temperature: Some(0.25),
            max_tokens: Some(30),
            ..Default::default()
        };
        assert_eq!(
            opts.words(&cat, [&[], &[]]).unwrap(),
            ["--temp", "0.25", "--max-tokens", "30"]
        );
        assert!(AdvancedOptions {
            seed: Some(1),
            ..Default::default()
        }
        .words(&cat, [&[], &[]])
        .is_err());
        assert!(opts.words(&cat, [&["--temp=0.5".into()], &[]]).is_err());
    }
}
