use super::*;
use crate::commands::models::test_dirs::TempDir;
use std::time::Duration;

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

fn request(purpose: Purpose, name: Option<&str>) -> Request {
    let mut config = LaunchView::for_test().config;
    config.advanced = Some(Box::new(crate::engine::advanced::AdvancedOptions {
        seed: Some(1),
        model_alias: name.map(String::from),
        ..Default::default()
    }));
    Request {
        config,
        purpose,
        replacing: None,
        confirmed: Default::default(),
    }
}

#[tokio::test]
async fn a_name_beside_one_from_config_ini_is_refused_at_its_field_but_not_at_a_save() {
    let dir = TempDir::new("model-name-pipeline");
    let file = dir.path().join("config.ini");
    std::fs::write(&file, "alias = other\n").unwrap();
    let ext = Extensions::none().without_machine_policy();
    let resolved = |present: bool| {
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.config_files = vec![(file.clone(), present)];
        Arc::new(resolved)
    };
    let check = |present, purpose, name| {
        check_by(&ext, resolved(present), request(purpose, name), deadline())
    };
    let refused = check(true, Purpose::Check, Some("x")).await;
    assert!(refused.is_refusal());
    assert_eq!(refused.findings[0].field, "advanced/model_alias");
    // The narrowest panel shows only the first words beside the field, so the
    // problem comes before the file's path.
    let text = &refused.findings[0].text;
    assert!(text.starts_with("config.ini names the model"), "{text}");
    assert!(text.contains(&file.display().to_string()), "{text}");
    for (present, purpose, name) in [
        (true, Purpose::Save, Some("x")),
        (true, Purpose::Check, None),
        (false, Purpose::Check, Some("x")),
    ] {
        let decision = check(present, purpose, name).await;
        assert!(!decision.is_refusal(), "{present} {purpose:?} {name:?}");
    }
    let start = admit_by(
        &ext,
        resolved(true),
        request(Purpose::Start, Some("x")),
        deadline(),
    );
    assert!(matches!(start.await, Verdict::Refused(_)));
}
