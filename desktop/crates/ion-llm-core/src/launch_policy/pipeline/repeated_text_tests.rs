use super::*;
use crate::commands::models::test_dirs::TempDir;
use crate::engine::option_grammar::OptionGrammar;
use crate::launch_policy::{LaunchAdvisor, Provider};
use std::time::Duration;

/// Proposes one option.
struct Propose(&'static str, &'static [&'static str]);

impl Provider for Propose {
    fn extension_id(&self) -> &str {
        "example.speed"
    }
    fn surface_version(&self) -> u32 {
        3
    }
}

impl LaunchAdvisor for Propose {
    fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
        let values = self.1.iter().map(|value| value.to_string()).collect();
        vec![Proposal::new(self.0, values, "Example option")]
    }
}

fn resolved() -> Resolved {
    let mut resolved = crate::engine::launch::test_resolved();
    resolved.grammar = Some(Arc::new(
        OptionGrammar::from_help(include_str!(
            "../../engine/fixtures/llama-server-help-master.txt"
        ))
        .unwrap(),
    ));
    resolved.inherited.clear();
    resolved.env.clear();
    resolved.config_files.clear();
    resolved
}

fn request(purpose: Purpose, on: bool) -> Request {
    let mut config = LaunchView::for_test().config;
    config.advanced = Some(Box::new(crate::engine::advanced::AdvancedOptions {
        seed: Some(1),
        spec_type: on.then(|| "ngram-mod".into()),
        ..Default::default()
    }));
    Request {
        config,
        purpose,
        replacing: None,
        confirmed: Default::default(),
    }
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

async fn check(ext: &Extensions, resolved: &Resolved, purpose: Purpose, on: bool) -> Decision {
    let resolved = Arc::new(resolved.clone());
    check_by(ext, resolved, request(purpose, on), deadline()).await
}

async fn starts(ext: &Extensions, resolved: &Resolved, on: bool) -> bool {
    let resolved = Arc::new(resolved.clone());
    let verdict = admit_by(ext, resolved, request(Purpose::Start, on), deadline()).await;
    !matches!(verdict, Verdict::Refused(_))
}

/// llama-server adds the values up, so the launch would guess in two ways.
#[tokio::test]
async fn repeated_text_is_refused_beside_a_variable_or_a_config_ini_that_sets_one_too() {
    let dir = TempDir::new("repeated-text-pipeline");
    let file = dir.path().join("config.ini");
    let ext = Extensions::none().without_machine_policy();
    let ini = |text: &str| {
        std::fs::write(&file, text).unwrap();
        let mut resolved = resolved();
        resolved.config_files = vec![(file.clone(), true)];
        resolved
    };
    let setup = {
        let mut resolved = resolved();
        let taken = ("LLAMA_ARG_SPEC_TYPE".into(), "none".into());
        resolved.inherited.push(taken);
        resolved
    };
    let refused = check(&ext, &setup, Purpose::Check, true).await;
    assert!(refused.is_refusal());
    let text = &refused.headline;
    assert!(text.contains("variable LLAMA_ARG_SPEC_TYPE"), "{text}");
    assert!(!check(&ext, &setup, Purpose::Check, false)
        .await
        .is_refusal());
    assert!(!check(&ext, &setup, Purpose::Save, true).await.is_refusal());
    for text in [
        "spec-type = ngram-simple\n",
        "spec-default = true\n",
        "LLAMA_ARG_SPEC_TYPE = ngram-mod\n",
    ] {
        let setup = ini(text);
        let refused = check(&ext, &setup, Purpose::Check, true).await;
        assert!(refused.is_refusal(), "{text}");
        assert!(
            refused.headline.contains("config.ini"),
            "{}",
            refused.headline
        );
        assert!(!check(&ext, &setup, Purpose::Check, false)
            .await
            .is_refusal());
        assert!(!check(&ext, &setup, Purpose::Save, true).await.is_refusal());
    }
    let other = ini("temp = 1\n");
    assert!(!check(&ext, &other, Purpose::Check, true).await.is_refusal());
}

/// Without a kind asked for, a newer llama-server picks the one the draft
/// model is for; with this one it would only load the model.
#[tokio::test]
async fn repeated_text_is_refused_beside_a_draft_model_from_a_variable_or_a_config_ini() {
    let dir = TempDir::new("repeated-text-draft");
    let file = dir.path().join("config.ini");
    let ext = Extensions::none().without_machine_policy();
    for (place, value) in [
        ("LLAMA_ARG_SPEC_DRAFT_MODEL", "x.gguf"),
        ("LLAMA_ARG_SPEC_DRAFT_HF_REPO", "org/repo"),
        ("config.ini", "spec-draft-model = x.gguf\n"),
        ("config.ini", "md = x.gguf\n"),
        ("config.ini", "hf-repo-draft = org/repo\n"),
        ("config.ini", "LLAMA_ARG_SPEC_DRAFT_HF_REPO = org/repo\n"),
    ] {
        let mut setup = resolved();
        if place == "config.ini" {
            std::fs::write(&file, value).unwrap();
            setup.config_files = vec![(file.clone(), true)];
        } else {
            setup.inherited.push((place.into(), value.into()));
        }
        let refused = check(&ext, &setup, Purpose::Check, true).await;
        assert!(refused.is_refusal(), "{place} {value}");
        let text = &refused.headline;
        assert!(
            [place, "names a draft model", "Repeated text"]
                .iter()
                .all(|part| text.contains(part)),
            "{text}"
        );
        assert!(!starts(&ext, &setup, true).await, "{place} {value}");
        assert!(starts(&ext, &setup, false).await, "{place} {value}");
        assert!(!check(&ext, &setup, Purpose::Save, true).await.is_refusal());
    }
    let mut empty = resolved();
    let unnamed = ("LLAMA_ARG_SPEC_DRAFT_MODEL".into(), String::new());
    empty.inherited.push(unnamed);
    assert!(!check(&ext, &empty, Purpose::Check, true).await.is_refusal());
}

#[tokio::test]
async fn an_inherited_batch_or_slot_count_counts_and_the_launch_comes_before_it() {
    let ext = Extensions::none().without_machine_policy();
    let mut small = resolved();
    small.inherited = vec![
        ("LLAMA_ARG_N_PARALLEL".into(), "1".into()),
        ("LLAMA_ARG_BATCH".into(), "64".into()),
    ];
    let refused = check(&ext, &small, Purpose::Check, true).await;
    assert!(refused.is_refusal());
    assert!(
        refused
            .headline
            .contains("at least 65 with Parallel slots at 1:"),
        "{}",
        refused.headline
    );
    assert!(!check(&ext, &small, Purpose::Save, true).await.is_refusal());
    assert!(!check(&ext, &small, Purpose::Check, false)
        .await
        .is_refusal());
    assert!(!starts(&ext, &small, true).await);
    assert!(starts(&ext, &small, false).await);
    small.groups[1].words = vec!["--batch-size".into(), "65".into()];
    assert!(!check(&ext, &small, Purpose::Check, true).await.is_refusal());
    assert!(starts(&ext, &small, true).await);
    // A variable can turn the engine's embedding mode on, with its batch of 512.
    let mut embeds = resolved();
    embeds.inherited = vec![
        ("LLAMA_ARG_N_PARALLEL".into(), "8".into()),
        ("LLAMA_ARG_EMBEDDINGS".into(), "1".into()),
    ];
    let refused = check(&ext, &embeds, Purpose::Check, true).await;
    let text = &refused.headline;
    assert!(text.contains("Micro-batch size of at least 520"), "{text}");
    embeds.inherited[1].1 = "0".into();
    assert!(!check(&ext, &embeds, Purpose::Check, true)
        .await
        .is_refusal());
}

#[tokio::test]
async fn an_extension_cannot_add_a_second_choice_or_a_batch_that_stops_the_engine() {
    let resolved = resolved();
    for (option, values, refused) in [
        ("--spec-default", &[][..], true),
        ("--spec-draft-model", &["x.gguf"], true),
        ("--spec-draft-hf", &["org/repo"], true),
        ("--batch-size", &["259"], true),
        ("--batch-size", &["260"], false),
        ("--parallel", &["32"], true),
        ("--parallel", &["31"], false),
        ("--spec-ngram-mod-n-max", &["512"], true),
        ("--spec-ngram-mod-n-max", &["32"], false),
    ] {
        let ext = Extensions::none()
            .without_machine_policy()
            .with_advisor(Arc::new(Propose(option, values)));
        for purpose in [Purpose::Check, Purpose::Save] {
            let decision = check(&ext, &resolved, purpose, true).await;
            assert_eq!(decision.is_refusal(), refused, "{option} {values:?}");
            let without = check(&ext, &resolved, purpose, false).await;
            assert!(!without.is_refusal(), "{option} {values:?}");
        }
    }
}
