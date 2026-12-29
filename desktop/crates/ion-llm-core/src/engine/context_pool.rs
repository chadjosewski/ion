//! Validate the typed per-slot context before llama.cpp sizes its shared pool.
use super::launch::{EnvChange, PreparedLaunch, Resolved};
use super::option_grammar::OptionGrammar;
use crate::commands::server::ServerConfig;
use crate::{IonError, IonResult};

fn environment_name(name: &str, expected: &str) -> bool {
    if cfg!(windows) {
        name.eq_ignore_ascii_case(expected)
    } else {
        name == expected
    }
}

fn refusal() -> IonError {
    IonError::validation("The per-slot context could overflow the engine's shared context pool. Set an explicit positive Context size, or choose a smaller per-slot context and explicit Parallel slots.".into())
}

pub(crate) fn validate(
    resolved: &Resolved,
    prepared: &PreparedLaunch,
    config: &ServerConfig,
) -> IonResult<()> {
    if resolved.engine != "llamacpp" {
        return Ok(());
    }
    let Some(per_slot) = config
        .advanced
        .as_deref()
        .and_then(|v| v.kv_unified_per_slot)
        .filter(|v| *v > 0)
    else {
        return Ok(());
    };
    let grammar = prepared.grammar.as_deref().ok_or_else(refusal)?;
    let args = prepared
        .command
        .as_std()
        .get_args()
        .map(|word| word.to_str().ok_or_else(refusal))
        .collect::<IonResult<Vec<_>>>()?;
    // INI precedence and contents are owned by the engine. A present file
    // prevents assuming a default slot count; an explicit CLI count resolves it.
    let context = environment(resolved, "LLAMA_ARG_CTX_SIZE").and_then(|v| v.parse().ok());
    // The engine applies context before fit-ctx while processing environment
    // options, then applies CLI options in command order.
    let full_context = match environment(resolved, "LLAMA_ARG_FIT_CTX") {
        Some(value) => value.parse::<i32>() == Ok(-1),
        None => context == Some(0),
    };
    validate_args(
        per_slot,
        &args,
        grammar,
        inherited_parallel(resolved),
        context,
        full_context,
    )
}

/// The value `expected` has in the engine's environment.
pub(super) fn environment<'a>(resolved: &'a Resolved, expected: &str) -> Option<&'a str> {
    let mut value = resolved
        .inherited
        .iter()
        .find(|(name, _)| environment_name(name, expected))
        .map(|(_, value)| value.as_str());
    for change in &resolved.env {
        match change {
            EnvChange::Set(name, next) if environment_name(name, expected) => value = Some(next),
            EnvChange::Remove(name) if environment_name(name, expected) => value = None,
            _ => {}
        }
    }
    value
}

fn inherited_parallel(resolved: &Resolved) -> Option<i32> {
    // Environment follows INI. A valid environment value resolves the
    // multiplier even when a configuration file is present.
    match environment(resolved, "LLAMA_ARG_N_PARALLEL") {
        Some(value) => value.parse().ok(),
        None if resolved.config_files.iter().any(|(_, present)| *present) => None,
        None => Some(-1),
    }
}

fn validate_args(
    per_slot: i32,
    args: &[&str],
    grammar: &OptionGrammar,
    mut parallel: Option<i32>,
    mut context: Option<i32>,
    mut full_context: bool,
) -> IonResult<()> {
    let mut at = 0;
    while at < args.len() {
        // llama.cpp requires separate option values, not --name=value.
        let spec = grammar.lookup(args[at]).ok_or_else(refusal)?;
        let values = usize::from(spec.arity);
        let after = at + 1 + values;
        if after > args.len() {
            return Err(refusal());
        }
        let value = (values > 0).then(|| args[at + 1]);
        if spec.names.iter().any(|name| name == "--ctx-size") {
            let value = value
                .and_then(|v| v.parse::<i32>().ok())
                .ok_or_else(refusal)?;
            context = Some(value);
            if value == 0 {
                full_context = true;
            }
        } else if spec.names.iter().any(|name| name == "--fit-ctx") {
            let value = value
                .and_then(|v| v.parse::<i32>().ok())
                .ok_or_else(refusal)?;
            full_context = value == -1;
        } else if spec.names.iter().any(|name| name == "--parallel") {
            parallel = value.and_then(|v| v.parse::<i32>().ok());
        }
        at = after;
    }
    if context.is_some_and(|v| v > 0) || full_context {
        return Ok(());
    }
    let slots = match parallel {
        Some(n) if n < 0 => 4,
        Some(n) if n > 0 => n,
        _ => return Err(refusal()),
    };
    slots.checked_mul(per_slot).map(|_| ()).ok_or_else(refusal)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(per_slot: i32, args: &[&str], slots: Option<i32>) -> bool {
        let help = "--host HOST  Host
--port PORT  Port
-m, --model FILE  Model
-c, --ctx-size N  Context
-np, --parallel N  Slots
-fitc, --fit-ctx N  Fit
--alias NAME  Alias
";
        validate_args(
            per_slot,
            args,
            &OptionGrammar::from_help(help).unwrap(),
            slots,
            None,
            false,
        )
        .is_ok()
    }
    #[test]
    fn pool_boundary_uses_effective_slots_and_explicit_context() {
        assert!(check(i32::MAX / 4, &[], Some(-1)));
        assert!(!check(i32::MAX / 4 + 1, &[], Some(-1)));
        for automatic in [-2, i32::MIN] {
            assert!(check(i32::MAX / 4, &[], Some(automatic)));
            assert!(!check(i32::MAX / 4 + 1, &[], Some(automatic)));
        }
        assert!(check(i32::MAX, &["-np", "1"], None));
        assert!(!check(i32::MAX, &[], None));
        assert!(check(i32::MAX, &["-c", "4096"], None));
        assert!(!check(
            i32::MAX,
            &["--alias", "--ctx-size", "-np", "4"],
            None
        ));
        assert!(!check(i32::MAX, &["--ctx-size=0"], None));
        assert!(check(i32::MAX, &["--ctx_size", "0"], None));
        assert!(!check(i32::MAX, &["-c", "0", "-fitc", "4096"], Some(4)));
        assert!(check(i32::MAX, &["-fitc", "4096", "-c", "0"], None));
        assert!(!check(1, &[], Some(0)));
        assert!(check(i32::MAX / 2, &[], Some(2)));
    }

    #[test]
    fn environment_overrides_ini_and_explicit_changes_override_inheritance() {
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.inherited.clear();
        resolved.env.clear();
        resolved.config_files.clear();
        assert_eq!(inherited_parallel(&resolved), Some(-1));
        resolved
            .config_files
            .push(("/example/config.ini".into(), true));
        assert_eq!(inherited_parallel(&resolved), None);
        resolved
            .inherited
            .push(("LLAMA_ARG_N_PARALLEL".into(), "8".into()));
        assert_eq!(inherited_parallel(&resolved), Some(8));
        resolved
            .env
            .push(EnvChange::Set("LLAMA_ARG_N_PARALLEL".into(), "2".into()));
        assert_eq!(inherited_parallel(&resolved), Some(2));
        resolved
            .env
            .push(EnvChange::Remove("LLAMA_ARG_N_PARALLEL".into()));
        assert_eq!(inherited_parallel(&resolved), None);
        resolved.config_files.clear();
        assert_eq!(inherited_parallel(&resolved), Some(-1));
    }

    #[test]
    fn unconfigured_nonpositive_and_other_engine_launches_are_unaffected() {
        let mut resolved = crate::engine::launch::test_resolved();
        let mut config = crate::launch_policy::LaunchView::for_test().config;
        for per_slot in [None, Some(0), Some(-1), Some(i32::MIN)] {
            config.advanced = Some(Box::new(super::super::advanced::AdvancedOptions {
                kv_unified_per_slot: per_slot,
                ..Default::default()
            }));
            assert!(validate(
                &resolved,
                &super::super::launch::assemble(&resolved),
                &config
            )
            .is_ok());
        }
        config.advanced.as_mut().unwrap().kv_unified_per_slot = Some(i32::MAX);
        resolved.engine = "mlx";
        assert!(validate(
            &resolved,
            &super::super::launch::assemble(&resolved),
            &config
        )
        .is_ok());
    }
}
