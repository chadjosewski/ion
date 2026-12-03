use super::*;
use crate::engine::launch::ArgGroup;
use crate::launch_policy::{LaunchAdvisor, Provenance, Provider};
use std::time::Duration;

fn resolved(per_slot: i32, explicit_context: Option<i32>) -> Arc<Resolved> {
    let mut resolved = crate::engine::launch::test_resolved();
    resolved.grammar = Some(Arc::new(
        crate::engine::option_grammar::OptionGrammar::from_help(include_str!(
            "../../engine/fixtures/llama-server-help-master.txt"
        ))
        .unwrap(),
    ));
    resolved
        .groups
        .retain(|group| group.provenance == Provenance::Herd);
    resolved.inherited.clear();
    resolved.groups.push(ArgGroup {
        provenance: Provenance::Launch,
        words: vec!["--kv-unified-per-slot".into(), per_slot.to_string()],
        shown: None,
        note: None,
    });
    if let Some(context) = explicit_context {
        resolved.groups.push(ArgGroup {
            provenance: Provenance::Launch,
            words: vec!["--ctx-size".into(), context.to_string()],
            shown: None,
            note: None,
        });
    }
    resolved.extra_at = resolved.groups.len();
    Arc::new(resolved)
}

fn request(purpose: Purpose, per_slot: i32, context: Option<i32>) -> Request {
    let mut config = LaunchView::for_test().config;
    config.ctx_size = context.map(|value| value as u32);
    config.advanced = Some(Box::new(crate::engine::advanced::AdvancedOptions {
        kv_unified_per_slot: Some(per_slot),
        ..Default::default()
    }));
    Request {
        config,
        purpose,
        replacing: None,
    }
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

#[tokio::test]
async fn typed_pool_overflow_is_refused_without_any_advisor_for_check_save_and_start() {
    let extensions = Extensions::none().without_machine_policy();
    for purpose in [Purpose::Check, Purpose::Save] {
        let decision = check_by(
            &extensions,
            resolved(i32::MAX, None),
            request(purpose, i32::MAX, None),
            deadline(),
        )
        .await;
        assert!(decision.is_refusal(), "overflow must refuse in {purpose:?}");
        assert!(
            decision.headline.contains("could overflow"),
            "{}",
            decision.headline
        );
    }
    let verdict = admit_by(
        &extensions,
        resolved(i32::MAX, None),
        request(Purpose::Start, i32::MAX, None),
        deadline(),
    )
    .await;
    assert!(
        matches!(verdict, Verdict::Refused(_)),
        "overflow must never yield an admitted token"
    );
}

#[tokio::test]
async fn explicit_context_bypasses_automatic_pool_multiplication_including_zero() {
    let extensions = Extensions::none().without_machine_policy();
    for context in [0, 4096] {
        for purpose in [Purpose::Check, Purpose::Save] {
            let decision = check_by(
                &extensions,
                resolved(i32::MAX, Some(context)),
                request(purpose, i32::MAX, Some(context)),
                deadline(),
            )
            .await;
            assert!(
                !decision.is_refusal(),
                "{purpose:?}, context {context}: {}",
                decision.headline
            );
        }
        let verdict = admit_by(
            &extensions,
            resolved(i32::MAX, Some(context)),
            request(Purpose::Start, i32::MAX, Some(context)),
            deadline(),
        )
        .await;
        assert!(
            matches!(verdict, Verdict::Admitted(_)),
            "explicit context {context} is safe"
        );
    }
}

#[tokio::test]
async fn inherited_context_and_fit_settings_follow_engine_precedence() {
    let extensions = Extensions::none().without_machine_policy();
    for (context, fit, refused) in [
        (Some("4096"), None, false),
        (Some("0"), None, false),
        (Some("0"), Some("4096"), true),
        (None, Some("-1"), false),
        (None, None, true),
    ] {
        let mut launch = resolved(i32::MAX, None);
        let mutable = Arc::get_mut(&mut launch).unwrap();
        mutable
            .config_files
            .push(("/example/config.ini".into(), true));
        if let Some(value) = context {
            mutable
                .inherited
                .push(("LLAMA_ARG_CTX_SIZE".into(), value.into()));
        }
        if let Some(value) = fit {
            mutable
                .inherited
                .push(("LLAMA_ARG_FIT_CTX".into(), value.into()));
        }
        let decision = check_by(
            &extensions,
            launch,
            request(Purpose::Check, i32::MAX, None),
            deadline(),
        )
        .await;
        assert_eq!(
            decision.is_refusal(),
            refused,
            "context={context:?}, fit={fit:?}: {}",
            decision.headline
        );
    }
}

struct MoreSlots;
impl Provider for MoreSlots {
    fn extension_id(&self) -> &str {
        "example.pool-slots"
    }
    fn surface_version(&self) -> u32 {
        3
    }
}
impl LaunchAdvisor for MoreSlots {
    fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
        vec![Proposal::new(
            "--parallel",
            vec!["8".into()],
            "Example concurrency",
        )]
    }
}

#[tokio::test]
async fn advisor_proposal_cannot_make_a_safe_pool_overflow_after_base_validation() {
    let plain = Extensions::none().without_machine_policy();
    let per_slot = 500_000_000;
    let before = check_by(
        &plain,
        resolved(per_slot, None),
        request(Purpose::Check, per_slot, None),
        deadline(),
    )
    .await;
    assert!(
        !before.is_refusal(),
        "automatic four-slot baseline is representable"
    );
    let advised = Extensions::none()
        .without_machine_policy()
        .with_advisor(Arc::new(MoreSlots));
    for purpose in [Purpose::Check, Purpose::Save] {
        let decision = check_by(
            &advised,
            resolved(per_slot, None),
            request(purpose, per_slot, None),
            deadline(),
        )
        .await;
        assert!(
            decision.is_refusal(),
            "unsafe advisor pool must refuse in {purpose:?}"
        );
        assert!(
            decision.headline.contains("could overflow"),
            "{}",
            decision.headline
        );
    }
    let verdict = admit_by(
        &advised,
        resolved(per_slot, None),
        request(Purpose::Start, per_slot, None),
        deadline(),
    )
    .await;
    assert!(matches!(verdict, Verdict::Refused(_)));
}
