use serde_json::json;

use super::*;
use crate::net::GuardDecision;

fn config(host: &str) -> ServerConfig {
    serde_json::from_value(json!({"model_path": "/m/x.gguf", "host": host, "port": 8080})).unwrap()
}

/// What a launch with `grants` turns on, each by an option of its own.
fn needs(grants: &[&str]) -> Needs {
    Needs {
        options: grants
            .iter()
            .map(|grant| TurnedOn {
                option: grant.split(['=', '#']).next().unwrap().into(),
                value: None,
                place: "Extra arguments of this setup".into(),
                allows: "Example.".into(),
            })
            .collect(),
        grants: grants.iter().map(|grant| grant.to_string()).collect(),
        unreadable: None,
    }
}

fn answer(host: &str, grants: &[&str]) -> OptionsAnswer {
    OptionsAnswer {
        confirmed_at: "2026-01-02T03:04:05Z".into(),
        host: host.into(),
        grants: needs(grants).grants,
    }
}

fn preset(host: &str, extra_args: Option<&str>, answer: Option<OptionsAnswer>) -> Preset {
    serde_json::from_value(json!({
        "id": "fixture", "name": "Fixture", "model_path": "/m/x.gguf", "host": host,
        "port": 8080, "created_at": 0, "extra_args": extra_args, "options_confirmed": answer,
    }))
    .unwrap()
}

/// `admission_of` where the network needs no confirmation.
fn local(
    needs: &Needs,
    config: &ServerConfig,
    confirmed: bool,
    saved: Option<&OptionsAnswer>,
    asked: &Asked,
) -> Admission {
    admission_of(
        needs,
        GuardDecision::Allowed,
        config,
        confirmed,
        saved,
        asked,
    )
    .unwrap()
}

#[test]
fn confirmed_answers_what_was_asked_about_this_launch_and_no_more() {
    let (asked, here) = (Asked::default(), config("127.0.0.1"));
    let media = needs(&["--media-path=/a"]);
    // Without a question there is nothing to confirm.
    let question = Admission::ConfirmOptions(question(&here, &media));
    assert_eq!(
        local(&media, &here, true, None, &Asked::default()),
        question
    );
    assert_eq!(local(&media, &here, false, None, &asked), question);
    assert_eq!(
        local(&media, &here, true, None, &asked),
        Admission::Allowed(media.grants.clone())
    );
    // Settings allow more by now, or it is another launch.
    let more = needs(&["--media-path=/a", "--path=/b"]);
    assert!(matches!(
        local(&more, &here, true, None, &asked),
        Admission::ConfirmOptions(question) if question.options.len() == 2
    ));
    let mut other = here.clone();
    other.port = 8081;
    assert!(matches!(
        local(&media, &other, true, None, &asked),
        Admission::ConfirmOptions(_)
    ));
    // Which setup it is saved as makes no difference.
    let mut saved = here.clone();
    saved.preset_id = Some("fixture".into());
    assert!(matches!(
        local(&more, &saved, true, None, &asked),
        Admission::Allowed(_)
    ));
    // A start without the answer asks again: nothing is confirmed for good.
    assert!(matches!(
        local(&more, &here, false, None, &asked),
        Admission::ConfirmOptions(_)
    ));
}

#[test]
fn only_the_questions_asked_last_are_remembered() {
    let (asked, media) = (Asked::default(), needs(&["--media-path=/a"]));
    for port in 0..=REMEMBERED as u16 {
        let mut config = config("127.0.0.1");
        config.port = port;
        asked.ask(&config, &media);
    }
    let about = |port| {
        let mut config = config("127.0.0.1");
        config.port = port;
        asked.about(&config)
    };
    assert!(about(0).is_empty());
    assert_eq!(about(1), media.grants);
}

#[test]
fn the_saved_answer_holds_for_its_host_and_for_what_was_confirmed() {
    let here = config("127.0.0.1");
    let asks = |needs: &Needs, config: &ServerConfig, answer: &OptionsAnswer| {
        !matches!(
            local(needs, config, false, Some(answer), &Asked::default()),
            Admission::Allowed(_)
        )
    };
    let confirmed = answer("127.0.0.1", &["--tools=read_file", "--tools-runtime="]);
    let reads = needs(&["--tools=read_file", "--tools-runtime="]);
    assert!(!asks(&reads, &here, &confirmed));
    assert!(!asks(&Needs::default(), &here, &confirmed));
    let mut other_port = here.clone();
    other_port.port = 9000;
    assert!(!asks(&reads, &other_port, &confirmed));
    let writes = needs(&[
        "--tools=read_file",
        "--tools=write_file",
        "--tools-runtime=",
    ]);
    assert!(asks(&writes, &here, &confirmed));
    assert!(asks(&reads, &config("127.0.0.2"), &confirmed));
    let undated = OptionsAnswer {
        confirmed_at: "yes".into(),
        ..confirmed
    };
    assert!(asks(&reads, &here, &undated));
}

#[test]
fn one_question_covers_the_network_and_the_options() {
    let everyone = config("0.0.0.0");
    let media = needs(&["--media-path=/a"]);
    let by = |needs: &Needs, confirmed, asked: &Asked| {
        let network = match confirmed {
            true => GuardDecision::Allowed,
            false => GuardDecision::ConfirmNonloopback,
        };
        admission_of(needs, network, &everyone, confirmed, None, asked).unwrap()
    };
    let asked = Asked::default();
    assert!(matches!(
        by(&media, false, &asked),
        Admission::ConfirmOptions(OptionsQuestion { network: true, host, .. }) if host == "0.0.0.0"
    ));
    assert!(matches!(by(&media, true, &asked), Admission::Allowed(_)));
    assert_eq!(
        by(&Needs::default(), false, &asked),
        Admission::ConfirmNonloopback
    );
    assert!(!question(&config("localhost"), &media).network);
}

/// The answer to a question about network access alone confirms no options, not
/// even those of an earlier question that the user cancelled.
#[test]
fn a_question_about_the_network_alone_confirms_no_options() {
    let everyone = config("0.0.0.0");
    let media = needs(&["--media-path=/a"]);
    let asked = Asked::default();
    asked.ask(&everyone, &media);
    assert!(asked.answers(&everyone, &media.grants));
    let by = |network, confirmed| {
        let none = Needs::default();
        admission_of(&none, network, &everyone, confirmed, None, &asked).unwrap()
    };
    assert_eq!(
        by(GuardDecision::ConfirmNonloopback, false),
        Admission::ConfirmNonloopback
    );
    assert_eq!(
        by(GuardDecision::Allowed, true),
        Admission::Allowed(BTreeSet::new())
    );
    assert!(!asked.answers(&everyone, &media.grants));
}

#[test]
fn a_launch_ion_cannot_judge_fails_and_is_no_question() {
    let unknown = Needs {
        unreadable: Some("ion cannot check the file.".into()),
        ..needs(&["--mcp-servers-config=/a#1"])
    };
    let here = config("127.0.0.1");
    let error = admission_of(
        &unknown,
        GuardDecision::Allowed,
        &here,
        true,
        None,
        &Asked::default(),
    )
    .unwrap_err();
    assert_eq!(error.detail(), "ion cannot check the file.");
}

#[test]
fn a_save_keeps_what_it_turns_on_and_what_an_extension_adds() {
    let host = "127.0.0.1";
    let kept = |before: Option<&OptionsAnswer>, replaced: &[&str], host: &str, now: &[&str]| {
        saved_answer(before, &needs(replaced), host, &needs(now))
    };
    let grants = |answer: Option<OptionsAnswer>| answer.unwrap().grants;
    assert_eq!(kept(None, &[], host, &[]), None);
    let first = kept(None, &[], host, &["--path=/a"]).unwrap();
    assert_eq!(
        (first.host.as_str(), &first.grants),
        (host, &needs(&["--path=/a"]).grants)
    );
    // `--path=/a` gave way to `/b`; `--connect#` came from an extension.
    let before = answer(host, &["--path=/a", "--connect#"]);
    assert_eq!(
        grants(kept(Some(&before), &["--path=/a"], host, &["--path=/b"])),
        needs(&["--path=/b", "--connect#"]).grants
    );
    // Another host starts anew.
    assert_eq!(
        grants(kept(
            Some(&before),
            &["--path=/a"],
            "0.0.0.0",
            &["--path=/a"]
        )),
        needs(&["--path=/a"]).grants
    );
    // Nothing new was confirmed, so the time stays.
    let same = kept(Some(&before), &["--path=/a"], host, &["--path=/a"]);
    assert_eq!(same, Some(before));
}

#[test]
fn a_confirmed_start_records_nothing_that_only_an_unsaved_change_turned_on() {
    let host = "127.0.0.1";
    let setup = preset(host, None, None);
    let launched = needs(&["--path=/saved", "--media-path=/unsaved", "--connect#"]);
    let started = needs(&["--path=/saved", "--media-path=/unsaved"]);
    let saved = needs(&["--path=/saved", "--slot-save-path=/not-started"]);
    let kept = started_answer(&setup, host, &launched, &started, &saved).unwrap();
    assert_eq!(kept.grants, needs(&["--path=/saved", "--connect#"]).grants);
    // Started on another address than the setup has, or all known already.
    assert_eq!(
        started_answer(&setup, "0.0.0.0", &launched, &started, &saved),
        None
    );
    let knows = preset(host, None, Some(kept));
    assert_eq!(
        started_answer(&knows, host, &launched, &started, &saved),
        None
    );
}

#[test]
fn an_answer_ion_cannot_read_counts_as_none_and_costs_no_preset() {
    for answer in [json!("yes"), json!({"host": "127.0.0.1"}), json!(null)] {
        let preset: Preset = serde_json::from_value(json!({
            "id": "a", "name": "A", "model_path": "/m/x.gguf", "host": "127.0.0.1",
            "port": 8080, "created_at": 0, "options_confirmed": answer,
        }))
        .unwrap();
        assert_eq!(preset.options_confirmed, None);
        assert!(serde_json::to_value(&preset)
            .unwrap()
            .get("options_confirmed")
            .is_none());
    }
    let kept = answer("127.0.0.1", &["--path=/a"]);
    let again: Preset = serde_json::from_value(
        serde_json::to_value(preset("127.0.0.1", None, Some(kept.clone()))).unwrap(),
    )
    .unwrap();
    assert_eq!(again.options_confirmed, Some(kept));
}

/// Settings that hold `engine` and `extra`, and what else `more` names.
#[cfg(not(target_os = "macos"))]
fn save_settings(root: &DataRoot, engine: &std::path::Path, extra: &str, more: serde_json::Value) {
    let mut settings = json!({ "llama_server_path": engine, "extra_args": extra });
    let more = more.as_object().unwrap().clone();
    settings.as_object_mut().unwrap().extend(more);
    let config_dir = root.config_dir().unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("settings.json"), settings.to_string()).unwrap();
}

/// What ion says before a launch is what it finds in the launch itself, also
/// when the launch reads no option list of its own: with it, a switch that
/// stands before `--no-agent` does not hide it.
#[cfg(not(target_os = "macos"))]
#[test]
fn what_is_asked_before_a_launch_is_what_the_launch_turns_on() {
    use crate::engine::launch::{assemble, ResolveMode, ResolveOptions};
    use crate::engine::{ActiveEngine, InferenceEngine};
    let (dir, root) = crate::paths::root_tests::temp_root("options-agree");
    let engine = crate::engine::llamacpp::plant_b12110(dir.path());
    let model = dir.path().join("model.gguf");
    std::fs::write(&model, b"fixture").unwrap();
    let mut config = config("127.0.0.1");
    config.model_path = model.to_string_lossy().into_owned();
    for (settings, extra, expected) in [
        ("--agent", "--metrics --no-agent", &[][..]),
        ("--agent", "--no-ui --no-agent", &[]),
        ("--agent --metrics", "--no-agent --path /p", &["--path"]),
        ("--agent", "--alias --no-agent", &["--agent"]),
        ("", "--alias --agent", &[]),
        (
            "--tools get_datetime",
            "--metrics --path /p",
            &["--tools", "--path"],
        ),
    ] {
        for flags in [true, false] {
            let more = json!({ "recommended_flags": flags, "metrics": false });
            save_settings(&root, &engine, settings, more);
            config.extra_args = Some(extra.into());
            let resolved = ActiveEngine::resolve_launch(
                &config,
                ResolveOptions {
                    mode: ResolveMode::Check,
                    want_grammar: false,
                    root: root.clone(),
                    deadline: None,
                },
            )
            .unwrap();
            assert_eq!(resolved.grammar.is_some(), flags);
            let before = needs_of(&root, &config).unwrap();
            assert_eq!(before.names(), expected, "{settings} {extra}");
            assert_eq!(before, needs_of_launch(&resolved, &assemble(&resolved)));
        }
    }
    // Without a list ion cannot tell, so the option counts.
    let unread = dir.path().join("other-engine.exe");
    std::fs::write(&unread, b"not a program").unwrap();
    save_settings(&root, &unread, "--agent", json!({}));
    config.extra_args = Some("--metrics --no-agent".into());
    assert_eq!(needs_of(&root, &config).unwrap().names(), ["--agent"]);
}

/// Options that Settings turn on and the setup switches off again are asked
/// about nowhere.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_setup_that_switches_an_option_of_settings_off_needs_no_answer() {
    let (dir, root) = crate::paths::root_tests::temp_root("options-off");
    let engine = crate::engine::llamacpp::plant_b12110(dir.path());
    save_settings(&root, &engine, "--agent", json!({}));
    let setup = preset("127.0.0.1", Some("--metrics --no-agent"), None);
    assert_eq!(unanswered(&root, &setup).unwrap(), None);
    assert!(validate_for_autostart(&root, &setup).is_ok());
    let asked = Asked::default();
    assert_eq!(
        admission(&root, &setup.server_config(), false, None, &asked).unwrap(),
        Admission::Allowed(BTreeSet::new())
    );
    // The text of Settings alone, as the note beside it reads it.
    assert_eq!(turned_on_by(&root, "--agent --metrics"), ["--agent"]);
    assert_eq!(turned_on_by(&root, "--agent --metrics --no-agent"), [""; 0]);
}

/// Settings' options count for every setup, so a change there asks again.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_value_from_settings_that_changes_asks_again_and_stops_auto_start() {
    let (_dir, root) = crate::paths::root_tests::temp_root("options-settings");
    let config_dir = root.config_dir().unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    let settings = |extra: &str| {
        let text = json!({ "extra_args": extra }).to_string();
        std::fs::write(config_dir.join("settings.json"), text).unwrap();
    };
    settings("--tools get_datetime");
    let mut setup = preset("127.0.0.1", Some("--temp 0.5"), None);
    let unanswered_names = |setup: &Preset| {
        let open = unanswered(&root, setup).unwrap();
        open.map(|needs| needs.names()).unwrap_or_default()
    };
    assert_eq!(unanswered_names(&setup), ["--tools"]);
    let error = validate_for_autostart(&root, &setup).unwrap_err().detail();
    assert!(
        error.contains("--tools") && error.contains("Fixture"),
        "{error}"
    );
    assert!(!error.contains("get_datetime"), "{error}");
    let found = needs_of(&root, &setup.server_config()).unwrap();
    assert_eq!(found.options[0].place, "Extra arguments in Settings");
    setup.options_confirmed = saved_answer(None, &Needs::default(), "127.0.0.1", &found);
    assert!(validate_for_autostart(&root, &setup).is_ok());
    setup.extra_args = Some("--temp 0.9".into());
    assert!(validate_for_autostart(&root, &setup).is_ok());
    settings("--tools get_datetime,exec_shell_command");
    assert_eq!(unanswered_names(&setup), ["--tools"]);
    settings("");
    assert!(validate_for_autostart(&root, &setup).is_ok());
    // Arguments ion cannot read turn on nothing it could ask about.
    settings("--tools \"get_datetime");
    assert_eq!(unanswered_names(&setup), [""; 0]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_note_beside_settings_names_what_its_own_text_turns_on() {
    let (_dir, root) = crate::paths::root_tests::temp_root("options-note");
    let turned_on_by = |text| turned_on_by(&root, text);
    assert_eq!(
        turned_on_by("--temp 0.5 --tools 'a,b' --connect"),
        ["--tools", "--connect"]
    );
    assert_eq!(turned_on_by("--tools get_datetime --no-agent"), [""; 0]);
    assert_eq!(turned_on_by("--tools \"get"), [""; 0]);
}

/// On a Mac the one option is found in Settings and in the setup, each named
/// as its place, and in the text beside Settings' field.
#[cfg(target_os = "macos")]
#[test]
fn code_from_a_model_folder_is_asked_about_wherever_it_is_set() {
    let (_dir, root) = crate::paths::root_tests::temp_root("option-guard-mlx");
    let settings = root.config_dir().unwrap().join("settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let mut config: ServerConfig = serde_json::from_value(serde_json::json!({
        "model_path": "m", "host": "127.0.0.1", "port": 8080
    }))
    .unwrap();
    std::fs::write(&settings, r#"{"extra_args":"--trust-remote-code"}"#).unwrap();
    let needs = needs_of(&root, &config).unwrap();
    assert_eq!(needs.names(), ["--trust-remote-code"]);
    assert_eq!(needs.options[0].place, "Extra arguments in Settings");
    std::fs::write(&settings, "{}").unwrap();
    assert_eq!(needs_of(&root, &config).unwrap(), Needs::default());
    config.extra_args = Some("--temp 0.5 --trust-remote-code".into());
    let needs = needs_of(&root, &config).unwrap();
    assert_eq!(needs.options[0].place, "Extra arguments of this setup");
    assert_eq!(
        turned_on_by(&root, "--temp 1 --trust-remote-code"),
        ["--trust-remote-code"]
    );
    assert!(turned_on_by(&root, "--temp 1").is_empty());
}
