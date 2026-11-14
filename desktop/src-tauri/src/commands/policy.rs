//! The policy stop that the auto-start launcher recorded, for Settings.

use serde::Serialize;
use tauri::State;
use tokio::time::Instant;

use std::collections::BTreeSet;

use crate::launch_policy::decision::shown_text;
use crate::launch_policy::pipeline::{call_each, Call};
use crate::launch_policy::stop_record::{clear_at, read_at, record_path};
use crate::launch_policy::{ControlDescriptor, ControlScope, Extensions, PolicyStop, PROVIDER_TIMEOUT};
use crate::state::AppState;
use crate::{HerdError, HerdResult};

// Only the tests name these; they reach them through `use super::*`.
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::time::Duration;

/// The most valid controls one extension's group may hold.
const MAX_CONTROLS: usize = 32;

/// The most invalid controls a group's problem names one by one.
const MAX_NAMED_INVALID: usize = 8;

/// The launch that the auto-start launcher refuses because it was stopped
/// by policy; None when there is none.
#[tauri::command]
pub async fn get_policy_stop() -> HerdResult<Option<PolicyStop>> {
    tokio::task::spawn_blocking(|| read_at(&record_path()?).map_err(HerdError::System))
        .await
        .map_err(|_| HerdError::System("reading the policy stop record stopped".into()))?
}

/// Acknowledges the policy stop, so the auto-start launcher starts that
/// launch again. It succeeds when there is no stop to acknowledge.
#[tauri::command]
pub async fn acknowledge_policy_stop() -> HerdResult<()> {
    tokio::task::spawn_blocking(|| clear_at(&record_path()?).map(|_| ()))
        .await
        .map_err(|_| HerdError::System("removing the policy stop record stopped".into()))?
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
                Call::TimedOut | Call::Busy => problems
                    .push("The launch policy extension did not list its controls in time.".into()),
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
fn valid_command_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("ext.") else {
        return false;
    };
    let mut parts = 0;
    for part in rest.split('.') {
        if part.is_empty()
            || !part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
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
pub(crate) async fn invoke_ext(
    ext: &Extensions,
    name: &str,
    args: serde_json::Value,
    deadline: Instant,
) -> HerdResult<serde_json::Value> {
    let unknown = || HerdError::Server(format!("unknown extension command {name}"));
    let late = || HerdError::Server(format!("the launch policy extension did not answer {name} in time"));
    let failed = || HerdError::Server(format!("the launch policy extension failed while running {name}"));
    if !valid_command_name(name) {
        return Err(unknown());
    }
    let declared = call_each(&ext.commands, deadline, |p| p.commands()).await;
    let Some(index) = declared.iter().position(|(_, call)| {
        matches!(call, Call::Done(specs) if specs.iter().any(|spec| spec.name == name))
    }) else {
        if declared.iter().any(|(_, call)| matches!(call, Call::TimedOut | Call::Busy)) {
            return Err(late());
        }
        if declared.iter().any(|(_, call)| matches!(call, Call::Panicked)) {
            return Err(failed());
        }
        return Err(unknown());
    };
    let owner = [ext.commands[index].clone()];
    let command = name.to_string();
    let mut answers = call_each(&owner, deadline, move |p| p.invoke(&command, args.clone())).await;
    match answers.pop().map(|(_, call)| call) {
        Some(Call::Done(answer)) => answer.map_err(HerdError::Server),
        Some(Call::TimedOut | Call::Busy) => Err(late()),
        _ => Err(failed()),
    }
}

/// The controls that launch policy extensions add, for a scope.
#[tauri::command]
pub async fn list_controls(
    state: State<'_, AppState>,
    scope: ControlScope,
) -> HerdResult<Vec<ControlGroup>> {
    Ok(controls_for(&state.extensions, scope, Instant::now() + PROVIDER_TIMEOUT).await)
}

/// Runs an extension command by its `ext.` name.
#[tauri::command]
pub async fn ext_invoke(
    state: State<'_, AppState>,
    name: String,
    args: Option<serde_json::Value>,
) -> HerdResult<serde_json::Value> {
    invoke_ext(
        &state.extensions,
        &name,
        args.unwrap_or(serde_json::Value::Null),
        Instant::now() + PROVIDER_TIMEOUT,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch_policy::*;
    use serde_json::json;
    struct Ext(&'static str);
    impl Provider for Ext { fn extension_id(&self) -> &str { "example.ext" } fn surface_version(&self) -> u32 { 1 } }
    impl ControlCatalog for Ext { fn controls(&self, _: ControlScope) -> Vec<ControlDescriptor> {
        if self.0 == "panic" { panic!("conformance: catalog panic") }
        vec![ControlDescriptor::new("level", "Level", ControlKind::Integer { min: 0, max: 3 }), ControlDescriptor::new("Bad Key", "Bad", ControlKind::Toggle)] } }
    impl ExtensionCommands for Ext {
        fn commands(&self) -> Vec<ExtCommandSpec> { vec![ExtCommandSpec::new("ext.example.echo", MinRole::User, false)] }
        fn invoke(&self, name: &str, args: serde_json::Value) -> Result<serde_json::Value, String> {
            match (self.0, name) { ("panic", _) => panic!("conformance: command panic"), (_, "ext.example.echo") => Ok(args), _ => Err("unexpected".into()) } } }
    fn soon() -> Instant { Instant::now() + Duration::from_secs(5) }
    struct Many;
    impl Provider for Many { fn extension_id(&self) -> &str { "example.many" } fn surface_version(&self) -> u32 { 1 } }
    impl ControlCatalog for Many { fn controls(&self, _: ControlScope) -> Vec<ControlDescriptor> {
        (0..35).map(|i| ControlDescriptor::new(format!("c{i}"), "C", ControlKind::Toggle)).collect() } }
    #[tokio::test]
    async fn a_group_keeps_the_first_32_controls_and_says_so() {
        let groups = controls_for(&Extensions::none().with_catalog(Arc::new(Many)), ControlScope::Launch, soon()).await;
        assert_eq!(groups[0].controls.len(), 32);
        assert_eq!(groups[0].controls[31].key, "c31");
        assert_eq!(groups[0].problem.as_deref(), Some("3 more controls were left out; the limit is 32."));
    }
    #[test]
    fn command_names_match_the_pattern() {
        for ok in ["ext.a.b", "ext.a_1.b.c"] { assert!(valid_command_name(ok), "{ok}"); }
        for bad in ["ext.a", "ext.", "ext..a", "ext.A.b", "ext.a.b.", "xext.a.b", "ext.a-b.c"] { assert!(!valid_command_name(bad), "{bad}"); }
    }
    #[test]
    fn descriptors_are_validated() {
        let ok = |k: ControlKind| ControlDescriptor::new("k", "K", k).validate();
        assert!(ok(ControlKind::Integer { min: 3, max: 1 }).is_err());
        assert!(ok(ControlKind::Number { min: 0.0, max: f64::NAN }).is_err());
        assert!(ok(ControlKind::Number { min: 0.0, max: 1.0 }).is_ok());
        assert!(ok(ControlKind::Choice { options: vec![] }).is_err());
        assert!(ok(ControlKind::Choice { options: vec![ChoiceOption::new("a", "A"), ChoiceOption::new("a", "B")] }).is_err());
        assert!(ok(ControlKind::Text { max_len: 0 }).is_err());
        assert!(ok(ControlKind::Text { max_len: 4096 }).is_ok());
        assert!(ControlDescriptor::new("", "K", ControlKind::Toggle).validate().is_err());
        assert!(ControlDescriptor::new("k", "x".repeat(81), ControlKind::Toggle).validate().is_err());
    }
    #[tokio::test]
    async fn control_groups_keep_valid_descriptors_and_report_failures() {
        let groups = controls_for(&Extensions::none().with_catalog(Arc::new(Ext("ok"))), ControlScope::Launch, soon()).await;
        assert_eq!(groups[0].controls.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["level"]);
        assert_eq!(serde_json::to_string(&groups[0].controls[0]).unwrap(),
            r#"{"key":"level","label":"Level","help":"","kind":{"type":"integer","min":0,"max":3},"default":null,"restart":"needs_restart","provenance":null}"#);
        assert!(groups[0].problem.as_deref().is_some_and(|p| p.contains("Bad Key")));
        let failed = controls_for(&Extensions::none().with_catalog(Arc::new(Ext("panic"))), ControlScope::Launch, soon()).await;
        assert!(failed[0].controls.is_empty() && failed[0].problem.is_some());
        assert!(controls_for(&Extensions::none(), ControlScope::Settings, soon()).await.is_empty());
    }
    struct Listed(Vec<ControlDescriptor>);
    impl Provider for Listed { fn extension_id(&self) -> &str { "example.listed" } fn surface_version(&self) -> u32 { 1 } }
    impl ControlCatalog for Listed { fn controls(&self, _: ControlScope) -> Vec<ControlDescriptor> { self.0.clone() } }
    #[tokio::test]
    async fn a_key_used_twice_keeps_the_first_control() {
        let level = |label: &str| ControlDescriptor::new("level", label, ControlKind::Integer { min: 0, max: 3 });
        let groups = controls_for(&Extensions::none().with_catalog(Arc::new(Listed(vec![level("First"), level("Second")]))), ControlScope::Launch, soon()).await;
        assert_eq!(groups[0].controls.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["First"]);
        assert_eq!(groups[0].problem.as_deref(), Some("Control \"level\": the key is already used by an earlier control."));
    }
    #[tokio::test]
    async fn invalid_controls_are_named_briefly_on_one_line() {
        let bad = (0..100).map(|i| ControlDescriptor::new(format!("{i}\n{}", "k".repeat(500)), "Bad", ControlKind::Toggle)).collect();
        let groups = controls_for(&Extensions::none().with_catalog(Arc::new(Listed(bad))), ControlScope::Launch, soon()).await;
        let problem = groups[0].problem.clone().unwrap();
        assert!(!problem.chars().any(char::is_control) && problem.chars().count() < 9 * 160, "{problem}");
        assert_eq!(problem.matches("Control ").count(), 8, "{problem}");
        assert!(problem.starts_with("Control \"0\\nkkk") && problem.ends_with(" 92 more controls were invalid."), "{problem}");
    }
    struct SlowCommand(std::sync::Mutex<std::sync::mpsc::Receiver<()>>);
    impl Provider for SlowCommand { fn extension_id(&self) -> &str { "example.slow" } fn surface_version(&self) -> u32 { 1 } }
    impl ExtensionCommands for SlowCommand {
        fn commands(&self) -> Vec<ExtCommandSpec> { vec![ExtCommandSpec::new("ext.example.wait", MinRole::User, false)] }
        fn invoke(&self, _: &str, _: serde_json::Value) -> Result<serde_json::Value, String> { let _ = self.0.lock().unwrap().recv(); Ok(json!(null)) } }
    struct CannotList;
    impl Provider for CannotList { fn extension_id(&self) -> &str { "example.broken" } fn surface_version(&self) -> u32 { 1 } }
    impl ExtensionCommands for CannotList {
        fn commands(&self) -> Vec<ExtCommandSpec> { panic!("conformance: command list panic") }
        fn invoke(&self, _: &str, _: serde_json::Value) -> Result<serde_json::Value, String> { Err("unexpected".into()) } }
    #[tokio::test]
    async fn a_command_of_a_provider_that_did_not_answer_is_not_unknown() {
        let (release, blocked) = std::sync::mpsc::channel();
        let ext = Extensions::none().with_commands(Arc::new(SlowCommand(std::sync::Mutex::new(blocked))));
        let late = invoke_ext(&ext, "ext.example.wait", json!(null), Instant::now() + Duration::from_millis(100)).await.unwrap_err().to_string();
        assert!(late.contains("did not answer ext.example.wait in time"), "{late}");
        // Its invoke still runs, so the next listing finds the provider busy.
        let busy = invoke_ext(&ext, "ext.example.wait", json!(null), soon()).await.unwrap_err().to_string();
        assert!(busy.contains("did not answer ext.example.wait in time") && !busy.contains("unknown"), "{busy}");
        release.send(()).unwrap();
        let failed = invoke_ext(&Extensions::none().with_commands(Arc::new(CannotList)), "ext.example.wait", json!(null), soon()).await.unwrap_err().to_string();
        assert!(failed.contains("failed while running ext.example.wait"), "{failed}");
    }
    #[tokio::test]
    async fn extension_commands_dispatch_by_declared_name_only() {
        let ext = Extensions::none().with_commands(Arc::new(Ext("ok")));
        assert_eq!(invoke_ext(&ext, "ext.example.echo", json!({"a": 1}), soon()).await.unwrap(), json!({"a": 1}));
        for name in ["ext.example.other", "example.echo", "ext."] { assert!(invoke_ext(&ext, name, json!(null), soon()).await.is_err(), "{name}"); }
        assert!(invoke_ext(&ext, "ext.example.other", json!(null), soon()).await.unwrap_err().to_string().contains("unknown extension command ext.example.other"));
        let failed = invoke_ext(&Extensions::none().with_commands(Arc::new(Ext("panic"))), "ext.example.echo", json!(null), soon()).await;
        assert!(failed.unwrap_err().to_string().contains("failed while running ext.example.echo"));
    }
}
