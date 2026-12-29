//! The policy stop that the auto-start launcher recorded, for Settings.

use serde::Serialize;
use tokio::time::Instant;

use std::collections::BTreeSet;

use crate::launch_policy::decision::shown_text;
use crate::launch_policy::pipeline::{call_each, Call};
use crate::launch_policy::stop_record::{clear_at, launch_fingerprint, read_at, record_path};
use crate::launch_policy::{
    ControlDescriptor, ControlScope, Extensions, PolicyStop, PROVIDER_TIMEOUT,
};
use crate::state::AppState;
use crate::{IonError, IonResult};

/// The most valid controls one extension's group may hold.
const MAX_CONTROLS: usize = 32;

/// The most invalid controls a group's problem names one by one.
const MAX_NAMED_INVALID: usize = 8;

/// Whether the recorded stop matches the installed auto-start preset as it
/// resolves now. Unknown never claims that the launch is safe to restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopApplicability {
    /// The read-only configured launch has the stopped fingerprint.
    Matches,
    /// The read-only configured launch has a different fingerprint.
    Differs,
    /// No bound preset was resolved, or comparison failed or timed out.
    Unknown,
}

/// A retained policy stop with advisory applicability for Settings. These
/// extra fields are not written to the stop record or used by admission.
#[derive(Debug, Serialize)]
pub struct PolicyStopStatus {
    /// The unchanged stop, flattened for compatibility with existing clients.
    #[serde(flatten)]
    pub stop: PolicyStop,
    /// Advisory comparison as resolved now, not a future sign-in guarantee.
    pub applicability: StopApplicability,
}

/// Compare the installed launch without advisors, just as the launcher does.
/// No binding (including a legacy unit) or an unresolved launch is unknown.
fn stop_applicability(stop: &PolicyStop, fingerprint: Option<&str>) -> StopApplicability {
    match fingerprint {
        Some(current) if current == stop.fingerprint => StopApplicability::Matches,
        Some(_) => StopApplicability::Differs,
        None => StopApplicability::Unknown,
    }
}

fn current_autostart_fingerprint(
    root: &crate::paths::DataRoot,
    want_grammar: bool,
) -> IonResult<Option<String>> {
    use crate::engine::launch::{ResolveMode, ResolveOptions};
    use crate::engine::{ActiveEngine, InferenceEngine};
    let Some(id) = super::settings::autostart_bound_preset_id(root)? else {
        return Ok(None);
    };
    let store = super::presets::list_presets_readonly(root)?;
    let Some(preset) = store.presets.into_iter().find(|preset| preset.id == id) else {
        return Ok(None);
    };
    let config = preset.server_config();
    let settings = super::settings::get_settings_sync(root)?;
    let grammar_required = ActiveEngine::KIND == "llamacpp"
        && (want_grammar || settings.launch_reads_help(&config.host));
    // Check neither creates a key nor calls an extension. The key's path is
    // redacted in the record identically to Start, including when it is absent.
    let resolved = ActiveEngine::resolve_launch(
        &config,
        ResolveOptions {
            mode: ResolveMode::Check,
            want_grammar,
            root: root.clone(),
            deadline: None,
        },
    )?;
    Ok(resolved_fingerprint(
        &resolved,
        &config.extensions,
        grammar_required,
    ))
}

fn resolved_fingerprint(
    resolved: &crate::engine::launch::Resolved,
    extensions: &crate::launch_policy::ExtensionValues,
    grammar_required: bool,
) -> Option<String> {
    // llama.cpp deliberately continues without Recommended flags or --metrics
    // after a failed help probe. That fallback is not evidence that a saved stop no
    // longer applies. MLX has no help grammar, and an intentionally unprobed
    // loopback llama.cpp launch remains comparable.
    if resolved.engine == "llamacpp" && grammar_required && resolved.grammar.is_none() {
        return None;
    }
    Some(launch_fingerprint(
        &crate::engine::launch::assemble(resolved).record,
        extensions,
        &resolved.settings_extensions,
    ))
}

async fn stop_status_by(
    stop: PolicyStop,
    fingerprint: impl std::future::Future<Output = IonResult<Option<String>>>,
    deadline: Instant,
) -> PolicyStopStatus {
    let fingerprint = tokio::time::timeout_at(deadline, fingerprint)
        .await
        .ok()
        .and_then(Result::ok)
        .flatten();
    let applicability = stop_applicability(&stop, fingerprint.as_deref());
    PolicyStopStatus {
        stop,
        applicability,
    }
}

/// The retained stop and whether it matches the installed auto-start launch;
/// None when no record exists. Reads and diagnostics have bounded waits. A
/// failed comparison keeps the record visible and reports Unknown.
pub async fn get_policy_stop(state: AppState) -> IonResult<Option<PolicyStopStatus>> {
    let root = state.data_root.clone();
    let stop = tokio::time::timeout(std::time::Duration::from_secs(5),
        tokio::task::spawn_blocking(move || {
            let path = record_path(&root)?;
            read_at(&path).map_err(|_| IonError::internal(format!("Cannot read the policy stop record at {}. Inspect the file before acknowledging the stop in Settings.", path.display())))
        }))
        .await.map_err(|_| IonError::internal("Reading the policy stop record timed out. Check the data folder and refresh Settings.".into()))?
        .map_err(|_| IonError::internal("Reading the policy stop record stopped. Refresh Settings or restart ion.".into()))??;
    let Some(stop) = stop else { return Ok(None) };
    let want_grammar = state.extensions.wants_grammar();
    let deadline = Instant::now() + super::server::PREPARE_TIMEOUT;
    let root = state.data_root.clone();
    Ok(Some(
        stop_status_by(
            stop,
            async move {
                tokio::task::spawn_blocking(move || {
                    current_autostart_fingerprint(&root, want_grammar)
                })
                .await
                .map_err(|_| {
                    IonError::internal(
                        "Comparing the auto-start launch stopped. Refresh Settings and try again."
                            .into(),
                    )
                })?
            },
            deadline,
        )
        .await,
    ))
}

/// Acknowledges the policy stop, so the auto-start launcher starts that
/// launch again. It succeeds when there is no stop to acknowledge.
pub async fn acknowledge_policy_stop(state: AppState) -> IonResult<()> {
    let root = state.data_root.clone();
    tokio::task::spawn_blocking(move || clear_at(&record_path(&root)?).map(|_| ()))
        .await
        .map_err(|_| IonError::internal("Removing the policy stop record stopped. Refresh Settings and retry acknowledgement.".into()))?
}

/// One extension's controls for a scope.
#[derive(Debug, Serialize)]
pub struct ControlGroup {
    pub extension_id: String,
    pub controls: Vec<ControlDescriptor>,
    /// What went wrong listing the controls; None when nothing did.
    pub problem: Option<String>,
}

/// The controls of every extension that registered a catalog, each group
/// holding at most 32 valid descriptors in catalog order, with unique keys.
/// The problem names at most 8 invalid or repeated controls, each key as
/// `shown_text` shows it, and counts the rest.
pub(crate) async fn controls_for(
    ext: &Extensions,
    scope: ControlScope,
    deadline: Instant,
) -> Vec<ControlGroup> {
    let answers = call_each(&ext.catalogs, deadline, move |p| p.controls(scope)).await;
    answers
        .into_iter()
        .map(|(extension_id, call)| {
            let mut problems = Vec::new();
            let mut controls = Vec::new();
            match call {
                Call::Done(descriptors) => {
                    let mut keys = BTreeSet::new();
                    let (mut invalid, mut dropped) = (0usize, 0usize);
                    for descriptor in descriptors {
                        let why = match descriptor.validate() {
                            Err(why) => Some(why),
                            // The page keys its rows and ids by the key.
                            Ok(()) if keys.contains(&descriptor.key) => {
                                Some("the key is already used by an earlier control".to_string())
                            }
                            Ok(()) => None,
                        };
                        match why {
                            Some(why) => {
                                invalid += 1;
                                if invalid <= MAX_NAMED_INVALID {
                                    problems.push(format!("Control {}: {why}.", quoted_key(&descriptor.key)));
                                }
                            }
                            None if controls.len() < MAX_CONTROLS => {
                                keys.insert(descriptor.key.clone());
                                controls.push(descriptor);
                            }
                            None => dropped += 1,
                        }
                    }
                    if invalid > MAX_NAMED_INVALID {
                        problems.push(format!(
                            "{} more controls were invalid.",
                            invalid - MAX_NAMED_INVALID
                        ));
                    }
                    if dropped > 0 {
                        problems.push(format!(
                            "{dropped} more controls were left out; the limit is {MAX_CONTROLS}."
                        ));
                    }
                }
                Call::Panicked => problems
                    .push("The launch policy extension failed while listing its controls.".into()),
                Call::TimedOut => problems
                    .push("The launch policy extension did not list its controls in time.".into()),
                Call::DeadlineElapsed => problems
                    .push("The deadline passed before the launch policy extension could be asked for its controls.".into()),
                Call::Cancelled => problems
                    .push("Listing controls was cancelled before the launch policy extension could run.".into()),
                Call::Busy => problems
                    .push("The launch policy extension is still busy with an earlier request. Try again shortly.".into()),
            }
            let problem = (!problems.is_empty()).then(|| problems.join(" "));
            ControlGroup { extension_id, controls, problem }
        })
        .collect()
}

/// A control's key in quotes, as `shown_text` shows it: an escaped key
/// already comes quoted.
fn quoted_key(key: &str) -> String {
    let shown = shown_text(key);
    if shown == key {
        format!("\"{key}\"")
    } else {
        shown
    }
}

/// Whether `name` is `ext.` followed by two or more dot-separated parts of
/// `[a-z0-9_]`, none empty.
#[cfg_attr(not(test), allow(dead_code))]
fn valid_command_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("ext.") else {
        return false;
    };
    let mut parts = 0;
    for part in rest.split('.') {
        if part.is_empty()
            || !part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return false;
        }
        parts += 1;
    }
    parts >= 2
}

/// Runs the extension command `name` on the first provider that declares
/// it. A name that does not match the pattern, or that no provider declares,
/// calls no provider's `invoke`. When no provider that answered declares
/// it, a provider that did not answer in time or failed may: the error says
/// so, and calls the name unknown only when every provider answered.
// Reserved for a future command transport; no desktop IPC endpoint exposes it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn invoke_ext(
    ext: &Extensions,
    name: &str,
    args: serde_json::Value,
    deadline: Instant,
) -> IonResult<serde_json::Value> {
    let unknown = || {
        IonError::not_found(format!(
            "Unknown extension command {name}. Refresh the available controls."
        ))
    };
    let late = || {
        IonError::upstream(format!("The launch policy extension did not answer {name} in time. Check its status before retrying."), true)
    };
    let failed = || {
        IonError::upstream(format!("The launch policy extension failed while running {name}. Check its status before retrying."), false)
    };
    let not_called = || {
        IonError::upstream(format!("The deadline passed before the launch policy extension could be called for {name}. Try again."), true)
    };
    let cancelled = || {
        IonError::internal(format!(
            "The task for extension command {name} was cancelled before it ran. Try again."
        ))
    };
    if !valid_command_name(name) {
        return Err(IonError::validation(
            "Invalid extension command name. Refresh the available controls.".into(),
        ));
    }
    let declared = call_each(&ext.commands, deadline, |p| p.commands()).await;
    let Some(index) = declared.iter().position(
        |(_, call)| matches!(call, Call::Done(specs) if specs.iter().any(|spec| spec.name == name)),
    ) else {
        if declared
            .iter()
            .any(|(_, call)| matches!(call, Call::TimedOut | Call::Busy))
        {
            return Err(late());
        }
        if declared
            .iter()
            .any(|(_, call)| matches!(call, Call::DeadlineElapsed))
        {
            return Err(not_called());
        }
        if declared
            .iter()
            .any(|(_, call)| matches!(call, Call::Cancelled))
        {
            return Err(cancelled());
        }
        if declared
            .iter()
            .any(|(_, call)| matches!(call, Call::Panicked))
        {
            return Err(failed());
        }
        return Err(unknown());
    };
    let owner = [ext.commands[index].clone()];
    let command = name.to_string();
    let mut answers = call_each(&owner, deadline, move |p| p.invoke(&command, args.clone())).await;
    match answers.pop().map(|(_, call)| call) {
        Some(Call::Done(answer)) => answer.map_err(|message| IonError::upstream(message, false)),
        Some(Call::TimedOut | Call::Busy) => Err(late()),
        Some(Call::DeadlineElapsed) => Err(not_called()),
        Some(Call::Cancelled) => Err(cancelled()),
        _ => Err(failed()),
    }
}

/// What the registered launch policy providers can do, so the desktop shows
/// only what applies: with none registered, nothing new appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LaunchPolicyFeatures {
    /// A registered advisor declares a surface version whose proposals may
    /// replace ion defaults: the desktop then marks them, offers Keep and
    /// shows the one-time notice.
    pub replaces_ion_defaults: bool,
    /// A registered provider checks launches, or one failed registration so
    /// that every launch is refused: only then does Home check every row and
    /// preview what a switch from a running server would choose.
    pub checks_launches: bool,
}

pub(crate) fn features_of(ext: &Extensions) -> LaunchPolicyFeatures {
    LaunchPolicyFeatures {
        replaces_ion_defaults: ext.replaces_ion_defaults(),
        checks_launches: ext.wants_grammar() || !ext.problems.is_empty(),
    }
}

pub fn get_launch_policy_features(state: AppState) -> LaunchPolicyFeatures {
    features_of(&state.extensions)
}

/// The controls that launch policy extensions add, for a scope.
pub async fn list_controls(state: AppState, scope: ControlScope) -> IonResult<Vec<ControlGroup>> {
    Ok(controls_for(&state.extensions, scope, Instant::now() + PROVIDER_TIMEOUT).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch_policy::*;
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Duration;
    fn stopped_launch() -> PolicyStop {
        let resolved = crate::engine::launch::test_resolved();
        PolicyStop {
            version: crate::launch_policy::stop_record::RECORD_VERSION,
            fingerprint: launch_fingerprint(
                &crate::engine::launch::assemble(&resolved).record,
                &ExtensionValues::new(),
                &resolved.settings_extensions,
            ),
            stopped_at: "2026-11-15T12:00:00Z".into(),
            reason: StopReason::new("Example stop."),
        }
    }
    #[test]
    fn features_show_nothing_new_without_providers_that_check_launches() {
        use crate::launch_policy::{Admission, LaunchAdvisor, LaunchView, Proposal, Provider};
        struct At(u32);
        impl Provider for At {
            fn extension_id(&self) -> &str {
                "example.policy"
            }
            fn surface_version(&self) -> u32 {
                self.0
            }
        }
        impl LaunchAdvisor for At {
            fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
                Vec::new()
            }
        }
        impl Admission for At {
            fn decide(&self, _: &LaunchView) -> crate::launch_policy::Decision {
                crate::launch_policy::Decision::admit()
            }
        }
        let json = |ext: &Extensions| serde_json::to_value(features_of(ext)).unwrap();
        assert_eq!(
            json(&Extensions::none()),
            json!({"replaces_ion_defaults": false, "checks_launches": false})
        );
        assert_eq!(
            json(&Extensions::none().with_admission(Arc::new(At(2)))),
            json!({"replaces_ion_defaults": false, "checks_launches": true})
        );
        assert_eq!(
            json(&Extensions::none().with_advisor(Arc::new(At(2)))),
            json!({"replaces_ion_defaults": false, "checks_launches": true})
        );
        assert_eq!(
            json(&Extensions::none().with_advisor(Arc::new(At(3)))),
            json!({"replaces_ion_defaults": true, "checks_launches": true})
        );
        assert_eq!(
            json(&Extensions::none().with_advisor(Arc::new(At(4)))),
            json!({"replaces_ion_defaults": true, "checks_launches": true})
        );
        let rejected = Extensions::none().with_admission(Arc::new(At(999)));
        assert!(!rejected.problems.is_empty());
        assert_eq!(
            json(&rejected),
            json!({"replaces_ion_defaults": false, "checks_launches": true}),
            "every launch is refused, so a restart preview says so"
        );
    }
    #[tokio::test]
    async fn stop_status_compares_the_launch_and_retains_old_records() {
        use crate::commands::models::test_dirs::TempDir;
        use crate::launch_policy::stop_record::write_at;
        let stop = stopped_launch();
        let dir = TempDir::new("policy-stop-applicability");
        let path = dir.path().join("policy-stop.json");
        write_at(&path, &stop).unwrap();
        let original = std::fs::read(&path).unwrap();
        let read = || read_at(&path).unwrap().unwrap();
        let matches =
            stop_status_by(read(), async { Ok(Some(stop.fingerprint.clone())) }, soon()).await;
        assert_eq!(matches.applicability, StopApplicability::Matches);
        // The same record becomes applicable again when old settings return.
        let differs = stop_status_by(read(), async { Ok(Some("other".into())) }, soon()).await;
        assert_eq!(differs.applicability, StopApplicability::Differs);
        assert_eq!(differs.stop, stop);
        let again =
            stop_status_by(read(), async { Ok(Some(stop.fingerprint.clone())) }, soon()).await;
        assert_eq!(again.applicability, StopApplicability::Matches);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let json = serde_json::to_value(matches).unwrap();
        assert_eq!(json["applicability"], "matches");
        assert_eq!(json["reason"]["headline"], "Example stop.");
    }
    #[tokio::test]
    async fn stop_status_is_unknown_without_a_resolved_launch_or_when_late() {
        let stop = stopped_launch();
        let missing = stop_status_by(stop.clone(), async { Ok(None) }, soon()).await;
        assert_eq!(missing.applicability, StopApplicability::Unknown);
        let failed = stop_status_by(
            stop.clone(),
            async { Err(IonError::internal("probe failed".into())) },
            soon(),
        )
        .await;
        assert_eq!(failed.applicability, StopApplicability::Unknown);
        let late = tokio::time::timeout(
            Duration::from_secs(1),
            stop_status_by(
                stop.clone(),
                std::future::pending(),
                Instant::now() + Duration::from_millis(5),
            ),
        )
        .await
        .unwrap();
        assert_eq!(late.applicability, StopApplicability::Unknown);
        assert_eq!(late.stop, stop);
    }
    #[test]
    fn stop_status_fingerprint_tracks_configuration_and_both_extension_scopes() {
        let stop = stopped_launch();
        let resolved = crate::engine::launch::test_resolved();
        let base = crate::engine::launch::assemble(&resolved).record;
        let none = ExtensionValues::new();
        let some: ExtensionValues = [("example.policy".into(), json!({"level": 2}))].into();
        for fingerprint in [
            launch_fingerprint(&base, &some, &none),
            launch_fingerprint(&base, &none, &some),
        ] {
            assert_eq!(
                stop_applicability(&stop, Some(&fingerprint)),
                StopApplicability::Differs
            );
        }
        let mut changed = resolved.clone();
        changed.groups[0].words[1] = "/models/other.gguf".into();
        let fingerprint = launch_fingerprint(
            &crate::engine::launch::assemble(&changed).record,
            &none,
            &none,
        );
        assert_eq!(
            stop_applicability(&stop, Some(&fingerprint)),
            StopApplicability::Differs
        );
    }
    #[test]
    fn the_autostart_fingerprint_counts_an_ion_default_as_settings() {
        // The stop was recorded for a Settings context; the same value later
        // read as an ion default is the same launch.
        let stop = stopped_launch();
        let none = ExtensionValues::new();
        let mut resolved = crate::engine::launch::test_resolved();
        assert_eq!(resolved.groups[1].provenance, Provenance::Settings);
        resolved.groups[1].provenance = Provenance::IonDefault;
        assert_eq!(
            stop_applicability(
                &stop,
                resolved_fingerprint(&resolved, &none, false).as_deref()
            ),
            StopApplicability::Matches
        );
        resolved.groups[1].provenance = Provenance::Launch;
        assert_eq!(
            stop_applicability(
                &stop,
                resolved_fingerprint(&resolved, &none, false).as_deref()
            ),
            StopApplicability::Differs
        );
    }
    #[test]
    fn failed_required_help_probe_cannot_report_a_stop_as_different() {
        let stop = stopped_launch();
        let mut resolved = crate::engine::launch::test_resolved();
        // A failed probe can remove flags and change the assembled record.
        resolved
            .groups
            .retain(|group| group.provenance != Provenance::Recommended);
        let none = ExtensionValues::new();
        assert_eq!(
            stop_applicability(
                &stop,
                resolved_fingerprint(&resolved, &none, true).as_deref()
            ),
            StopApplicability::Unknown
        );
        assert!(
            resolved_fingerprint(&resolved, &none, false).is_some(),
            "a deliberately skipped probe is valid"
        );
        resolved.grammar = crate::engine::option_grammar::OptionGrammar::from_help(include_str!(
            "../engine/fixtures/llama-server-help-master.txt"
        ))
        .map(Arc::new);
        assert!(
            resolved_fingerprint(&resolved, &none, true).is_some(),
            "a completed probe is comparable"
        );
        // Each switch that adds options from --help needs the probe.
        for (recommended_flags, metrics, host, needed) in [
            (false, false, "127.0.0.1", false),
            (true, false, "127.0.0.1", true),
            (false, true, "127.0.0.1", true),
            (false, false, "0.0.0.0", true),
        ] {
            let settings = crate::commands::settings::Settings {
                recommended_flags,
                metrics,
                ..Default::default()
            };
            assert_eq!(settings.launch_reads_help(host), needed);
        }
        resolved.engine = "mlx";
        resolved.grammar = None;
        assert!(
            resolved_fingerprint(&resolved, &none, true).is_some(),
            "MLX does not have a help grammar"
        );
    }
    struct Ext(&'static str);
    impl Provider for Ext {
        fn extension_id(&self) -> &str {
            "example.ext"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl ControlCatalog for Ext {
        fn controls(&self, _: ControlScope) -> Vec<ControlDescriptor> {
            if self.0 == "panic" {
                panic!("conformance: catalog panic")
            }
            vec![
                ControlDescriptor::new("level", "Level", ControlKind::Integer { min: 0, max: 3 }),
                ControlDescriptor::new("Bad Key", "Bad", ControlKind::Toggle),
            ]
        }
    }
    impl ExtensionCommands for Ext {
        fn commands(&self) -> Vec<ExtCommandSpec> {
            vec![ExtCommandSpec::new(
                "ext.example.echo",
                MinRole::User,
                false,
            )]
        }
        fn invoke(&self, name: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
            match (self.0, name) {
                ("panic", _) => panic!("conformance: command panic"),
                (_, "ext.example.echo") => Ok(args),
                _ => Err("unexpected".into()),
            }
        }
    }
    /// A deadline for calls whose providers answer at once: no test that
    /// uses it is about a deadline, so a busy machine never reaches it.
    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }
    struct Many;
    impl Provider for Many {
        fn extension_id(&self) -> &str {
            "example.many"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl ControlCatalog for Many {
        fn controls(&self, _: ControlScope) -> Vec<ControlDescriptor> {
            (0..35)
                .map(|i| ControlDescriptor::new(format!("c{i}"), "C", ControlKind::Toggle))
                .collect()
        }
    }
    #[tokio::test]
    async fn a_group_keeps_the_first_32_controls_and_says_so() {
        let groups = controls_for(
            &Extensions::none().with_catalog(Arc::new(Many)),
            ControlScope::Launch,
            soon(),
        )
        .await;
        assert_eq!(groups[0].controls.len(), 32);
        assert_eq!(groups[0].controls[31].key, "c31");
        assert_eq!(
            groups[0].problem.as_deref(),
            Some("3 more controls were left out; the limit is 32.")
        );
    }
    #[test]
    fn command_names_match_the_pattern() {
        for ok in ["ext.a.b", "ext.a_1.b.c"] {
            assert!(valid_command_name(ok), "{ok}");
        }
        for bad in [
            "ext.a",
            "ext.",
            "ext..a",
            "ext.A.b",
            "ext.a.b.",
            "xext.a.b",
            "ext.a-b.c",
        ] {
            assert!(!valid_command_name(bad), "{bad}");
        }
    }
    #[test]
    fn descriptors_are_validated() {
        let ok = |k: ControlKind| ControlDescriptor::new("k", "K", k).validate();
        assert!(ok(ControlKind::Integer { min: 3, max: 1 }).is_err());
        assert!(ok(ControlKind::Number {
            min: 0.0,
            max: f64::NAN
        })
        .is_err());
        assert!(ok(ControlKind::Number { min: 0.0, max: 1.0 }).is_ok());
        assert!(ok(ControlKind::Choice { options: vec![] }).is_err());
        assert!(ok(ControlKind::Choice {
            options: vec![ChoiceOption::new("a", "A"), ChoiceOption::new("a", "B")]
        })
        .is_err());
        assert!(ok(ControlKind::Text { max_len: 0 }).is_err());
        assert!(ok(ControlKind::Text { max_len: 4096 }).is_ok());
        assert!(ControlDescriptor::new("", "K", ControlKind::Toggle)
            .validate()
            .is_err());
        assert!(
            ControlDescriptor::new("k", "x".repeat(81), ControlKind::Toggle)
                .validate()
                .is_err()
        );
    }
    #[tokio::test]
    async fn control_groups_keep_valid_descriptors_and_report_failures() {
        let groups = controls_for(
            &Extensions::none().with_catalog(Arc::new(Ext("ok"))),
            ControlScope::Launch,
            soon(),
        )
        .await;
        assert_eq!(
            groups[0]
                .controls
                .iter()
                .map(|c| c.key.as_str())
                .collect::<Vec<_>>(),
            ["level"]
        );
        assert_eq!(
            serde_json::to_string(&groups[0].controls[0]).unwrap(),
            r#"{"key":"level","label":"Level","help":"","kind":{"type":"integer","min":0,"max":3},"default":null,"restart":"needs_restart","provenance":null}"#
        );
        assert!(groups[0]
            .problem
            .as_deref()
            .is_some_and(|p| p.contains("Bad Key")));
        let failed = controls_for(
            &Extensions::none().with_catalog(Arc::new(Ext("panic"))),
            ControlScope::Launch,
            soon(),
        )
        .await;
        assert!(failed[0].controls.is_empty() && failed[0].problem.is_some());
        assert!(
            controls_for(&Extensions::none(), ControlScope::Settings, soon())
                .await
                .is_empty()
        );
    }
    struct Listed(Vec<ControlDescriptor>);
    impl Provider for Listed {
        fn extension_id(&self) -> &str {
            "example.listed"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl ControlCatalog for Listed {
        fn controls(&self, _: ControlScope) -> Vec<ControlDescriptor> {
            self.0.clone()
        }
    }
    #[tokio::test]
    async fn controls_with_hidden_or_line_breaking_labels_are_not_exposed() {
        let mut descriptors = vec![ControlDescriptor::new(
            "valid",
            "Valid",
            ControlKind::Toggle,
        )];
        for bad in [
            "bad\nlabel",
            "bad\rlabel",
            "bad\u{202e}label",
            "bad\u{200b}label",
            "bad\u{2028}label",
        ] {
            descriptors.push(ControlDescriptor::new("label", bad, ControlKind::Toggle));
            let mut help = ControlDescriptor::new("help", "Help", ControlKind::Toggle);
            help.help = bad.into();
            descriptors.push(help);
            descriptors.push(ControlDescriptor::new(
                "choice",
                "Choice",
                ControlKind::Choice {
                    options: vec![ChoiceOption::new("value", bad)],
                },
            ));
        }
        let groups = controls_for(
            &Extensions::none().with_catalog(Arc::new(Listed(descriptors))),
            ControlScope::Launch,
            soon(),
        )
        .await;
        assert_eq!(
            groups[0]
                .controls
                .iter()
                .map(|c| c.key.as_str())
                .collect::<Vec<_>>(),
            ["valid"]
        );
        let problem = groups[0].problem.as_deref().unwrap();
        assert!(problem
            .chars()
            .all(crate::launch_policy::decision::showable));
        assert!(problem.contains("control or formatting characters"));
    }
    #[tokio::test]
    async fn control_count_boundaries_keep_all_allowed_rows() {
        for count in [0, 1, MAX_CONTROLS, MAX_CONTROLS + 1] {
            let controls = (0..count)
                .map(|i| ControlDescriptor::new(format!("c{i}"), "C", ControlKind::Toggle))
                .collect();
            let groups = controls_for(
                &Extensions::none().with_catalog(Arc::new(Listed(controls))),
                ControlScope::Launch,
                soon(),
            )
            .await;
            assert_eq!(groups[0].controls.len(), count.min(MAX_CONTROLS));
            assert_eq!(groups[0].problem.is_some(), count > MAX_CONTROLS);
        }
    }
    #[tokio::test]
    async fn a_key_used_twice_keeps_the_first_control() {
        let level = |label: &str| {
            ControlDescriptor::new("level", label, ControlKind::Integer { min: 0, max: 3 })
        };
        let groups = controls_for(
            &Extensions::none()
                .with_catalog(Arc::new(Listed(vec![level("First"), level("Second")]))),
            ControlScope::Launch,
            soon(),
        )
        .await;
        assert_eq!(
            groups[0]
                .controls
                .iter()
                .map(|c| c.label.as_str())
                .collect::<Vec<_>>(),
            ["First"]
        );
        assert_eq!(
            groups[0].problem.as_deref(),
            Some("Control \"level\": the key is already used by an earlier control.")
        );
    }
    #[tokio::test]
    async fn invalid_controls_are_named_briefly_on_one_line() {
        let bad = (0..100)
            .map(|i| {
                ControlDescriptor::new(
                    format!("{i}\n{}", "k".repeat(500)),
                    "Bad",
                    ControlKind::Toggle,
                )
            })
            .collect();
        let groups = controls_for(
            &Extensions::none().with_catalog(Arc::new(Listed(bad))),
            ControlScope::Launch,
            soon(),
        )
        .await;
        let problem = groups[0].problem.clone().unwrap();
        assert!(
            !problem.chars().any(char::is_control) && problem.chars().count() < 9 * 160,
            "{problem}"
        );
        assert_eq!(problem.matches("Control ").count(), 8, "{problem}");
        assert!(
            problem.starts_with("Control \"0\\nkkk")
                && problem.ends_with(" 92 more controls were invalid."),
            "{problem}"
        );
    }
    struct SlowCommand(std::sync::Mutex<std::sync::mpsc::Receiver<()>>);
    impl Provider for SlowCommand {
        fn extension_id(&self) -> &str {
            "example.slow"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl ExtensionCommands for SlowCommand {
        fn commands(&self) -> Vec<ExtCommandSpec> {
            vec![ExtCommandSpec::new(
                "ext.example.wait",
                MinRole::User,
                false,
            )]
        }
        fn invoke(&self, _: &str, _: serde_json::Value) -> Result<serde_json::Value, String> {
            let _ = self.0.lock().unwrap().recv();
            Ok(json!(null))
        }
    }
    struct CannotList;
    impl Provider for CannotList {
        fn extension_id(&self) -> &str {
            "example.broken"
        }
        fn surface_version(&self) -> u32 {
            1
        }
    }
    impl ExtensionCommands for CannotList {
        fn commands(&self) -> Vec<ExtCommandSpec> {
            panic!("conformance: command list panic")
        }
        fn invoke(&self, _: &str, _: serde_json::Value) -> Result<serde_json::Value, String> {
            Err("unexpected".into())
        }
    }
    #[tokio::test]
    async fn a_command_of_a_provider_that_did_not_answer_is_not_unknown() {
        let (release, blocked) = std::sync::mpsc::channel();
        let ext =
            Extensions::none().with_commands(Arc::new(SlowCommand(std::sync::Mutex::new(blocked))));
        let late = invoke_ext(
            &ext,
            "ext.example.wait",
            json!(null),
            Instant::now() + Duration::from_millis(100),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(
            late.contains("did not answer ext.example.wait in time"),
            "{late}"
        );
        // Its invoke still runs, so the next listing finds the provider busy.
        let busy = invoke_ext(&ext, "ext.example.wait", json!(null), soon())
            .await
            .unwrap_err()
            .to_string();
        assert!(
            busy.contains("did not answer ext.example.wait in time") && !busy.contains("unknown"),
            "{busy}"
        );
        release.send(()).unwrap();
        let failed = invoke_ext(
            &Extensions::none().with_commands(Arc::new(CannotList)),
            "ext.example.wait",
            json!(null),
            soon(),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(
            failed.contains("failed while running ext.example.wait"),
            "{failed}"
        );
    }
    #[tokio::test]
    async fn extension_commands_dispatch_by_declared_name_only() {
        let ext = Extensions::none().with_commands(Arc::new(Ext("ok")));
        assert_eq!(
            invoke_ext(&ext, "ext.example.echo", json!({"a": 1}), soon())
                .await
                .unwrap(),
            json!({"a": 1})
        );
        for name in ["ext.example.other", "example.echo", "ext."] {
            assert!(
                invoke_ext(&ext, name, json!(null), soon()).await.is_err(),
                "{name}"
            );
        }
        let missing = serde_json::to_value(
            invoke_ext(&ext, "ext.example.other", json!(null), soon())
                .await
                .unwrap_err(),
        )
        .unwrap();
        assert_eq!(missing["error"]["code"], "not_found");
        assert!(missing["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Unknown extension command ext.example.other"));
        let invalid = serde_json::to_value(
            invoke_ext(&ext, "ext.", json!(null), soon())
                .await
                .unwrap_err(),
        )
        .unwrap();
        assert_eq!(invalid["error"]["code"], "validation.failed");
        let failed = invoke_ext(
            &Extensions::none().with_commands(Arc::new(Ext("panic"))),
            "ext.example.echo",
            json!(null),
            soon(),
        )
        .await;
        assert!(failed
            .unwrap_err()
            .to_string()
            .contains("failed while running ext.example.echo"));
    }
}
