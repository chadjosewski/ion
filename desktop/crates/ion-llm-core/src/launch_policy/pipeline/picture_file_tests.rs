use super::*;
use crate::commands::models::test_dirs::TempDir;
use crate::engine::option_grammar::OptionGrammar;
use crate::launch_policy::{LaunchAdvisor, Provenance, Provider};
use crate::model_context::picture::fixtures::{model, projector};
use std::path::Path;
use std::time::Duration;

const FIELD: &str = "advanced/mmproj";

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

fn request(purpose: Purpose, model: &Path, picture: Option<&Path>) -> Request {
    let mut config = LaunchView::for_test().config;
    config.model_path = model.to_string_lossy().into_owned();
    config.advanced = Some(Box::new(crate::engine::advanced::AdvancedOptions {
        seed: Some(1),
        mmproj: picture.map(|file| file.to_string_lossy().into_owned()),
        ..Default::default()
    }));
    Request {
        config,
        purpose,
        replacing: None,
        confirmed: Default::default(),
    }
}

fn write(dir: &TempDir, name: &str, content: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, content).unwrap();
    path
}

#[tokio::test]
async fn an_unusable_picture_file_is_refused_at_check_and_start_but_not_at_a_save() {
    let dir = TempDir::new("picture-pipeline");
    let text_model = write(&dir, "model.gguf", &model(8));
    let good = write(&dir, "good.gguf", &projector(8));
    let narrow = write(&dir, "narrow.gguf", &projector(4));
    let gone = dir.path().join("gone.gguf");
    let ext = Extensions::none().without_machine_policy();
    let resolved = || Arc::new(crate::engine::launch::test_resolved());
    for (picture, refused) in [
        (None, false),
        (Some(&good), false),
        (Some(&gone), true),
        (Some(&narrow), true),
    ] {
        let request = |purpose| request(purpose, &text_model, picture.map(|file| &**file));
        let check = check_by(&ext, resolved(), request(Purpose::Check), deadline()).await;
        assert_eq!(check.is_refusal(), refused, "{picture:?}");
        assert_eq!(crate::engine::picture_file::refused(&check), refused);
        if let Some(finding) = check.findings.first() {
            assert_eq!(finding.field, FIELD);
            let file = picture.unwrap().display().to_string();
            assert!(finding.text.contains(&file), "{}", finding.text);
        }
        let start = admit_by(&ext, resolved(), request(Purpose::Start), deadline()).await;
        assert_eq!(matches!(start, Verdict::Refused(_)), refused, "{picture:?}");
        // A save is for any computer.
        let save = check_by(&ext, resolved(), request(Purpose::Save), deadline()).await;
        assert!(!save.is_refusal());
    }
}

#[tokio::test]
async fn a_picture_file_is_not_compared_with_a_model_the_launch_may_replace_or_change() {
    let dir = TempDir::new("picture-other-model");
    let text_model = write(&dir, "model.gguf", &model(8));
    let narrow = write(&dir, "narrow.gguf", &projector(4));
    let ini = write(&dir, "config.ini", b"ctx-size = 512\n");
    let ext = Extensions::none().without_machine_policy();
    let plain = crate::engine::launch::test_resolved();
    let mut by_option = plain.clone();
    by_option.groups[2]
        .words
        .extend(["-hf".into(), "a/b".into()]);
    let mut by_metadata = plain.clone();
    by_metadata.groups[2].words.extend([
        "--override-kv".into(),
        "gemma3.embedding_length=int:4".into(),
    ]);
    // llama.cpp reads `_` as `-` in an option's name.
    let mut by_option_with_underscore = plain.clone();
    by_option_with_underscore.groups[2]
        .words
        .extend(["--hf_repo".into(), "a/b".into()]);
    let mut by_metadata_with_underscore = plain.clone();
    by_metadata_with_underscore.groups[2].words.extend([
        "--override_kv".into(),
        "gemma3.embedding_length=int:4".into(),
    ]);
    let mut by_variable = plain.clone();
    by_variable
        .inherited
        .push(("LLAMA_ARG_HF_REPO".into(), "a/b".into()));
    let mut by_file = plain.clone();
    by_file.config_files = vec![(ini, true)];
    for (resolved, refused) in [
        (plain, true),
        (by_option, false),
        (by_metadata, false),
        (by_option_with_underscore, false),
        (by_metadata_with_underscore, false),
        (by_variable, false),
        (by_file, false),
    ] {
        let request = request(Purpose::Check, &text_model, Some(&narrow));
        let check = check_by(&ext, Arc::new(resolved), request, deadline()).await;
        assert_eq!(check.is_refusal(), refused);
    }
}

#[tokio::test]
async fn a_config_ini_that_would_download_over_the_picture_file_is_refused() {
    let dir = TempDir::new("picture-address");
    let text_model = write(&dir, "model.gguf", &model(8));
    let good = write(&dir, "good.gguf", &projector(8));
    let ini = write(&dir, "config.ini", b"mmproj-url = https://h.invalid/x\n");
    let ext = Extensions::none().without_machine_policy();
    for (picture, refused) in [(Some(good.as_path()), true), (None, false)] {
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.config_files = vec![(ini.clone(), true)];
        let request = request(Purpose::Check, &text_model, picture);
        let check = check_by(&ext, Arc::new(resolved), request, deadline()).await;
        assert_eq!(check.is_refusal(), refused);
        if refused {
            assert_eq!(check.findings[0].field, FIELD);
            assert!(check.headline.contains(&ini.display().to_string()));
        }
    }
}

struct Proposes(&'static str);

impl Provider for Proposes {
    fn extension_id(&self) -> &str {
        "example.pictures"
    }
    fn surface_version(&self) -> u32 {
        3
    }
}

impl LaunchAdvisor for Proposes {
    fn propose(&self, _: &LaunchView) -> Vec<Proposal> {
        vec![Proposal::new(
            "--mmproj-url",
            vec![self.0.into()],
            "Example address",
        )]
    }
}

/// The engine would download what the address names into the setup's file.
#[tokio::test]
async fn an_extension_cannot_have_the_picture_file_overwritten() {
    let dir = TempDir::new("picture-extension");
    let text_model = write(&dir, "model.gguf", &model(8));
    let good = write(&dir, "good.gguf", &projector(8));
    let ext = Extensions::none()
        .without_machine_policy()
        .with_advisor(Arc::new(Proposes("https://h.invalid/x")));
    for (picture, refused) in [(Some(&good), true), (None, false)] {
        let mut resolved = crate::engine::launch::test_resolved();
        resolved.grammar = Some(Arc::new(
            OptionGrammar::from_help(include_str!(
                "../../engine/fixtures/llama-server-help-master.txt"
            ))
            .unwrap(),
        ));
        resolved
            .groups
            .extend(picture.map(|file| crate::engine::launch::ArgGroup {
                provenance: Provenance::Launch,
                words: vec!["--mmproj".into(), file.to_string_lossy().into_owned()],
                shown: None,
                note: None,
            }));
        let resolved = Arc::new(resolved);
        for purpose in [Purpose::Check, Purpose::Save] {
            let request = request(purpose, &text_model, picture.map(|file| file.as_path()));
            let check = check_by(&ext, Arc::clone(&resolved), request, deadline()).await;
            assert_eq!(
                check.is_refusal(),
                refused,
                "{purpose:?} {}",
                check.headline
            );
        }
    }
}
