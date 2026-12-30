use super::*;
use crate::engine::option_grammar::OptionGrammar;
use crate::launch_policy::{LaunchAdvisor, Provider};
use std::time::Duration;

/// Proposes template values: a JSON object for `--chat-template-kwargs`.
struct TemplateValues(&'static str);

impl Provider for TemplateValues {
    fn extension_id(&self) -> &str {
        "example.template"
    }
    fn surface_version(&self) -> u32 {
        3
    }
}

impl LaunchAdvisor for TemplateValues {
    fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
        vec![Proposal::new(
            "--chat-template-kwargs",
            vec![self.0.into()],
            "Example values",
        )]
    }
}

/// The template's own switch comes after `--reasoning` on the command line,
/// so the engine would follow it and not the Thinking field.
#[tokio::test]
async fn an_extension_cannot_switch_thinking_behind_the_field() {
    let mut resolved = crate::engine::launch::test_resolved();
    resolved.grammar = Some(Arc::new(
        OptionGrammar::from_help(include_str!(
            "../../engine/fixtures/llama-server-help-master.txt"
        ))
        .unwrap(),
    ));
    let resolved = Arc::new(resolved);
    for (values, thinking, refused) in [
        (r#"{"enable_thinking":true}"#, Some("off"), true),
        (r#"{"enable_thinking":true}"#, None, false),
        (r#"{"other":true}"#, Some("off"), false),
    ] {
        let ext = Extensions::none()
            .without_machine_policy()
            .with_advisor(Arc::new(TemplateValues(values)));
        for purpose in [Purpose::Check, Purpose::Save] {
            let mut config = LaunchView::for_test().config;
            config.advanced = Some(Box::new(crate::engine::advanced::AdvancedOptions {
                seed: Some(1),
                reasoning: thinking.map(String::from),
                ..Default::default()
            }));
            let request = Request {
                config,
                purpose,
                replacing: None,
                confirmed: Default::default(),
            };
            let deadline = Instant::now() + Duration::from_secs(5);
            let decision = check_by(&ext, Arc::clone(&resolved), request, deadline).await;
            assert_eq!(decision.is_refusal(), refused, "{values} {thinking:?}");
            if refused {
                assert!(decision.headline.contains("enable_thinking"));
            }
        }
    }
}
