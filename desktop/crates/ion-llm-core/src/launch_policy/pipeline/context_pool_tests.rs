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
        .retain(|group| group.provenance == Provenance::Ion);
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
        confirmed: Default::default(),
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

struct TensorPlacement;

struct QuantizedV;
impl Provider for QuantizedV {
    fn extension_id(&self) -> &str {
        "example.quantized-v"
    }
    fn surface_version(&self) -> u32 {
        3
    }
}
impl LaunchAdvisor for QuantizedV {
    fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
        vec![Proposal::new(
            "--cache-type-v",
            vec!["q8_0".into()],
            "Quantized V",
        )]
    }
}

#[tokio::test]
async fn quantized_v_flash_conflicts_are_checked_after_advisor_and_extra_overrides() {
    let plain = Extensions::none().without_machine_policy();
    let advised = Extensions::none()
        .without_machine_policy()
        .with_advisor(Arc::new(QuantizedV));
    for advisor in [false, true] {
        for (extra, refused) in [
            (vec![], true),
            (vec!["-fa", "on"], false),
            (vec!["--flash-attn", "auto"], false),
            (vec!["--alias", "--flash-attn"], true),
        ] {
            let mut launch = resolved(0, None);
            let mutable = Arc::get_mut(&mut launch).unwrap();
            mutable
                .inherited
                .push(("LLAMA_ARG_FLASH_ATTN".into(), "off".into()));
            if !advisor {
                mutable
                    .inherited
                    .push(("LLAMA_ARG_CACHE_TYPE_V".into(), "q8_0".into()));
            }
            mutable.extra_at = mutable.groups.len();
            mutable.groups.push(ArgGroup {
                provenance: Provenance::ExtraArgsLaunch,
                words: extra.iter().map(|word| (*word).into()).collect(),
                shown: None,
                note: None,
            });
            let ext = if advisor { &advised } else { &plain };
            for purpose in [Purpose::Check, Purpose::Save] {
                let decision =
                    check_by(ext, launch.clone(), request(purpose, 0, None), deadline()).await;
                assert_eq!(decision.is_refusal(), refused, "{}", decision.headline);
                if refused {
                    assert!(decision
                        .headline
                        .contains("quantized V cache requires Flash Attention"));
                }
            }
            let verdict = admit_by(ext, launch, request(Purpose::Start, 0, None), deadline()).await;
            assert_eq!(matches!(verdict, Verdict::Refused(_)), refused);
        }
    }
}

#[test]
fn quantized_v_guard_observes_effective_environment_and_later_cache_type() {
    use crate::engine::launch::{assemble, EnvChange};
    let mut launch = resolved(0, None);
    let mutable = Arc::get_mut(&mut launch).unwrap();
    mutable.inherited.extend([
        ("LLAMA_ARG_CACHE_TYPE_V".into(), "q8_0".into()),
        ("LLAMA_ARG_FLASH_ATTN".into(), "disabled".into()),
    ]);
    let check = |r: &Resolved| crate::engine::advanced::validate_placement_command(r, &assemble(r));
    assert!(check(mutable).is_err());
    mutable.env.push(EnvChange::Set(
        "LLAMA_ARG_CACHE_TYPE_V".into(),
        "f16".into(),
    ));
    assert!(check(mutable).is_ok());
    mutable
        .env
        .push(EnvChange::Remove("LLAMA_ARG_CACHE_TYPE_V".into()));
    assert!(check(mutable).is_ok());
    mutable.groups.push(ArgGroup {
        provenance: Provenance::ExtraArgsLaunch,
        words: vec!["-ctv".into(), "q4_0".into()],
        shown: None,
        note: None,
    });
    assert!(check(mutable).is_err());
    mutable
        .groups
        .last_mut()
        .unwrap()
        .words
        .extend(["--cache-type-v".into(), "bf16".into()]);
    assert!(check(mutable).is_ok());
}

impl Provider for TensorPlacement {
    fn extension_id(&self) -> &str {
        "example.tensor-placement"
    }
    fn surface_version(&self) -> u32 {
        3
    }
}
impl LaunchAdvisor for TensorPlacement {
    fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
        vec![Proposal::new(
            "--split-mode",
            vec!["tensor".into()],
            "Tensor placement",
        )]
    }
}

#[tokio::test]
async fn final_tensor_flash_combination_is_checked_after_advisor_and_extra_overrides() {
    let plain = Extensions::none().without_machine_policy();
    let advised = Extensions::none()
        .without_machine_policy()
        .with_advisor(Arc::new(TensorPlacement));
    for advisor in [false, true] {
        for (extra, refused) in [
            (vec![], true),
            (vec!["-fa", "on"], false),
            (vec!["--flash-attn", "auto"], false),
            (vec!["-sm", "layer"], false),
            (vec!["--alias", "--flash-attn"], true),
        ] {
            // The existing advisor contract refuses proposing a setting already
            // present in Extras before the compatibility guard runs.
            if advisor && extra.first() == Some(&"-sm") {
                continue;
            }
            let mut launch = resolved(0, None);
            let mutable = Arc::get_mut(&mut launch).unwrap();
            mutable
                .inherited
                .push(("LLAMA_ARG_FLASH_ATTN".into(), "off".into()));
            if !advisor {
                mutable.groups.push(ArgGroup {
                    provenance: Provenance::Launch,
                    words: vec!["-sm".into(), "tensor".into()],
                    shown: None,
                    note: None,
                });
            }
            mutable.extra_at = mutable.groups.len();
            if !extra.is_empty() {
                mutable.groups.push(ArgGroup {
                    provenance: Provenance::ExtraArgsLaunch,
                    words: extra.iter().map(|word| (*word).into()).collect(),
                    shown: None,
                    note: None,
                });
            }
            let ext = if advisor { &advised } else { &plain };
            let decision = check_by(
                ext,
                launch.clone(),
                request(Purpose::Check, 0, None),
                deadline(),
            )
            .await;
            assert_eq!(
                decision.is_refusal(),
                refused,
                "advisor={advisor}, extra={extra:?}: {}",
                decision.headline
            );
            if refused {
                assert!(
                    decision.headline.contains("requires Flash Attention"),
                    "{}",
                    decision.headline
                );
                let saved = check_by(
                    ext,
                    launch.clone(),
                    request(Purpose::Save, 0, None),
                    deadline(),
                )
                .await;
                assert!(saved.is_refusal());
                assert!(saved.headline.contains("requires Flash Attention"));
                let verdict =
                    admit_by(ext, launch, request(Purpose::Start, 0, None), deadline()).await;
                assert!(matches!(verdict, Verdict::Refused(_)));
            }
        }
    }
}

#[tokio::test]
async fn inherited_tensor_mappings_refuse_typed_cpu_moe_before_check_save_and_start() {
    let extensions = Extensions::none().without_machine_policy();
    let mut launch = resolved(0, None);
    Arc::get_mut(&mut launch)
        .unwrap()
        .inherited
        .push(("LLAMA_ARG_OVERRIDE_TENSOR".into(), ".*=CPU".into()));
    let proposed = |purpose| {
        let mut request = request(purpose, 0, None);
        request.config.advanced.as_mut().unwrap().cpu_moe = Some(true);
        request
    };
    for purpose in [Purpose::Check, Purpose::Save] {
        let decision = check_by(&extensions, launch.clone(), proposed(purpose), deadline()).await;
        assert!(decision.is_refusal());
        assert!(decision
            .headline
            .contains("overlaps inherited tensor buffer overrides"));
    }
    let verdict = admit_by(&extensions, launch, proposed(Purpose::Start), deadline()).await;
    assert!(matches!(verdict, Verdict::Refused(_)));
}

#[test]
fn final_placement_guard_observes_environment_changes_and_legacy_switch() {
    use crate::engine::launch::{assemble, EnvChange};
    let mut launch = resolved(0, None);
    let mutable = Arc::get_mut(&mut launch).unwrap();
    mutable.inherited.extend([
        ("LLAMA_ARG_SPLIT_MODE".into(), "tensor".into()),
        ("LLAMA_ARG_FLASH_ATTN".into(), "off".into()),
    ]);
    let check = |r: &Resolved| crate::engine::advanced::validate_placement_command(r, &assemble(r));
    assert!(check(mutable).is_err());
    mutable
        .env
        .push(EnvChange::Set("LLAMA_ARG_FLASH_ATTN".into(), "auto".into()));
    assert!(check(mutable).is_ok());
    mutable
        .env
        .push(EnvChange::Remove("LLAMA_ARG_FLASH_ATTN".into()));
    assert!(check(mutable).is_ok()); // absent: engine default, not a proven off
    mutable
        .config_files
        .push(("/example/config.ini".into(), true));
    assert!(check(mutable).is_err()); // cannot inspect inherited Flash Attention
    let help = include_str!("../../engine/fixtures/llama-server-help-master.txt");
    let legacy_help = format!("-fa, --flash-attn  Enable Flash Attention\n{help}");
    mutable.grammar = Some(Arc::new(
        crate::engine::option_grammar::OptionGrammar::from_help(&legacy_help).unwrap(),
    ));
    mutable.groups.push(ArgGroup {
        provenance: Provenance::ExtraArgsLaunch,
        words: vec!["-fa".into()],
        shown: None,
        note: None,
    });
    assert!(check(mutable).is_ok());
}

#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn device_gate_uses_fresh_engine_inventory_before_admission() {
    let path = std::env::temp_dir().join(format!(
        "ion-llm-device-fixture-{}-{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        if cfg!(windows) { "cmd" } else { "sh" }
    ));
    struct Remove(std::path::PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _remove = Remove(path.clone());
    let write_inventory = |name: &str| {
        #[cfg(windows)]
        let script = format!("@echo off\r\necho Available devices:\r\necho   {name}: Fixture GPU ^(8192 MiB, 7000 MiB free^)\r\n");
        #[cfg(unix)]
        let script = format!("#!/bin/sh\nprintf 'Available devices:\\n  {name}: Fixture GPU (8192 MiB, 7000 MiB free)\\n'\n");
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    };
    write_inventory("CUDA0");
    let mut launch = resolved(0, None);
    let mutable = Arc::get_mut(&mut launch).unwrap();
    mutable.program = path.clone();
    mutable.groups.push(ArgGroup {
        provenance: Provenance::Launch,
        words: vec!["--device".into(), "CUDA0".into()],
        shown: None,
        note: None,
    });
    mutable.extra_at = mutable.groups.len();
    let make_request = |purpose| {
        let mut request = request(purpose, 0, None);
        request.config.advanced.as_mut().unwrap().devices = Some(vec!["CUDA0".into()]);
        request
    };
    let ext = Extensions::none().without_machine_policy();
    let decision = check_by(
        &ext,
        launch.clone(),
        make_request(Purpose::Check),
        deadline(),
    )
    .await;
    assert!(!decision.is_refusal(), "{}", decision.headline);
    // The earlier discovery must not let a removed device reach admission.
    write_inventory("CUDA1");
    let verdict = admit_by(&ext, launch, make_request(Purpose::Start), deadline()).await;
    match verdict {
        Verdict::Refused(decision) => assert!(
            decision.headline.contains("no longer available"),
            "{}",
            decision.headline
        ),
        _ => panic!("a stale engine device reached admission"),
    }
}

#[tokio::test]
async fn n_cpu_moe_rechecks_changed_model_metadata_before_admission_and_zero_needs_none() {
    let path = std::env::temp_dir().join(format!(
        "ion-llm-moe-fixture-{}-{}.gguf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    struct Remove(std::path::PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _remove = Remove(path.clone());
    let write_layers = |layers: u32| {
        let string = |text: &str| {
            [
                (text.len() as u64).to_le_bytes().to_vec(),
                text.as_bytes().to_vec(),
            ]
            .concat()
        };
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3u32.to_le_bytes());
        bytes.extend(0u64.to_le_bytes());
        bytes.extend(2u64.to_le_bytes());
        bytes.extend(string("general.architecture"));
        bytes.extend(8u32.to_le_bytes());
        bytes.extend(string("llama"));
        bytes.extend(string("llama.block_count"));
        bytes.extend(4u32.to_le_bytes());
        bytes.extend(layers.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
    };
    write_layers(2);
    let make_launch = |count: i32| {
        let mut launch = resolved(0, None);
        let mutable = Arc::get_mut(&mut launch).unwrap();
        let model_at = mutable.groups[0]
            .words
            .iter()
            .position(|word| word == "--model")
            .unwrap()
            + 1;
        mutable.groups[0].words[model_at] = path.to_string_lossy().into_owned();
        mutable.groups.push(ArgGroup {
            provenance: Provenance::Launch,
            words: vec!["--n-cpu-moe".into(), count.to_string()],
            shown: None,
            note: None,
        });
        mutable.extra_at = mutable.groups.len();
        launch
    };
    let make_request = |purpose, count| {
        let mut request = request(purpose, 0, None);
        request.config.model_path = path.to_string_lossy().into_owned();
        request.config.advanced.as_mut().unwrap().n_cpu_moe = Some(count);
        request
    };
    let ext = Extensions::none().without_machine_policy();
    let checked = check_by(
        &ext,
        make_launch(2),
        make_request(Purpose::Check, 2),
        deadline(),
    )
    .await;
    assert!(!checked.is_refusal(), "{}", checked.headline);
    write_layers(1);
    match admit_by(
        &ext,
        make_launch(2),
        make_request(Purpose::Start, 2),
        deadline(),
    )
    .await
    {
        Verdict::Refused(decision) => assert!(
            decision.headline.contains("exceeds the selected model"),
            "{}",
            decision.headline
        ),
        _ => panic!("changed model layers were not rechecked"),
    }
    std::fs::write(&path, b"truncated").unwrap();
    let checked = check_by(
        &ext,
        make_launch(2),
        make_request(Purpose::Check, 2),
        deadline(),
    )
    .await;
    assert!(checked.is_refusal());
    std::fs::remove_file(&path).unwrap();
    let mut zero = make_launch(0);
    Arc::get_mut(&mut zero)
        .unwrap()
        .config_files
        .push(("/example/config.ini".into(), true));
    let checked = check_by(&ext, zero, make_request(Purpose::Check, 0), deadline()).await;
    assert!(
        !checked.is_refusal(),
        "zero must not require model metadata: {}",
        checked.headline
    );
}
