use std::cell::RefCell;

use super::*;
use crate::commands::presets::{delete_preset_at, load_store_at, save_store_at};

fn preset(id: &str) -> Preset {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id.to_uppercase(), "model_path": "missing.gguf",
        "host": "127.0.0.1", "port": 8080, "created_at": 0
    }))
    .unwrap()
}

fn store(ids: &[&str], default_id: Option<&str>) -> PresetStore {
    PresetStore {
        presets: ids.iter().map(|id| preset(id)).collect(),
        default_id: default_id.map(str::to_owned),
        ..PresetStore::default()
    }
}

fn bound(id: &str) -> Bound {
    Bound::Yes {
        id: id.into(),
        running: Some(false),
    }
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// The outcomes of the three steps, and what was done, in order.
struct Fake {
    rebind: IonResult<bool>,
    uninstall: IonResult<()>,
    delete: IonResult<()>,
    done: RefCell<Vec<String>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            rebind: Ok(true),
            uninstall: Ok(()),
            delete: Ok(()),
            done: RefCell::default(),
        }
    }

    fn run(
        &self,
        store: &PresetStore,
        target: Target<'_>,
        bound: Bound,
        answer: Option<AutostartAnswer>,
    ) -> IonResult<PresetRemoval> {
        let step = |what: String| self.done.borrow_mut().push(what);
        block_on(remove_presets(
            store,
            target,
            bound,
            answer,
            |preset| async move {
                step(format!("rebind {}", preset.id));
                self.rebind.clone()
            },
            || async {
                step("uninstall".into());
                self.uninstall.clone()
            },
            |chosen| async move {
                step(format!("delete, bound to {chosen:?}"));
                self.delete.clone()
            },
        ))
    }

    fn done(&self) -> Vec<String> {
        self.done.take()
    }
}

fn question(outcome: IonResult<PresetRemoval>) -> AutostartQuestion {
    match outcome.unwrap() {
        PresetRemoval::ConfirmAutostart(question) => question,
        PresetRemoval::Deleted => panic!("deleted without asking"),
    }
}

fn deleted(outcome: IonResult<PresetRemoval>) {
    assert!(matches!(outcome.unwrap(), PresetRemoval::Deleted));
}

fn rebind_to(id: &str) -> AutostartChoice {
    AutostartChoice::Rebind {
        preset_id: id.into(),
    }
}

fn answer(question: &AutostartQuestion, choice: AutostartChoice) -> Option<AutostartAnswer> {
    Some(AutostartAnswer {
        review: question.review.clone(),
        choice,
    })
}

fn ids(question: &AutostartQuestion) -> Vec<&str> {
    question.presets.iter().map(|p| p.id.as_str()).collect()
}

#[test]
fn a_preset_auto_start_does_not_start_is_deleted_at_once() {
    let fake = Fake::new();
    deleted(fake.run(&store(&["a", "b"], None), Target::One("a"), Bound::No, None));
    assert_eq!(fake.done(), ["delete, bound to None"]);
}

#[test]
fn the_bound_preset_asks_and_offers_the_others() {
    let fake = Fake::new();
    let asked = question(fake.run(
        &store(&["a", "b", "c"], Some("b")),
        Target::One("a"),
        bound("a"),
        None,
    ));
    assert_eq!(asked.autostart, AutostartUse::Bound);
    assert_eq!(asked.preset_name.as_deref(), Some("A"));
    assert_eq!(ids(&asked), ["b", "c"]);
    assert_eq!(asked.default_id.as_deref(), Some("b"));
    assert!(!asked.becomes_default);
    assert!(fake.done().is_empty());

    // The deleted preset is the default: no default to offer, and the choice becomes it.
    let asked = question(fake.run(
        &store(&["a", "b", "c"], Some("a")),
        Target::One("a"),
        bound("a"),
        None,
    ));
    assert_eq!(
        (asked.default_id.as_deref(), asked.becomes_default),
        (None, true)
    );
    // Without a default, a re-bind sets none.
    let asked = question(fake.run(
        &store(&["a", "b"], None),
        Target::One("a"),
        bound("a"),
        None,
    ));
    assert_eq!(
        (asked.default_id.as_deref(), asked.becomes_default),
        (None, false)
    );
    assert!(fake.done().is_empty());
}

#[test]
fn the_last_preset_offers_only_removal() {
    let fake = Fake::new();
    let store = store(&["a"], Some("a"));
    let asked = question(fake.run(&store, Target::One("a"), bound("a"), None));
    assert!(asked.presets.is_empty() && !asked.becomes_default);
    deleted(fake.run(
        &store,
        Target::One("a"),
        bound("a"),
        answer(&asked, AutostartChoice::Remove),
    ));
    assert_eq!(fake.done(), ["uninstall", "delete, bound to None"]);
}

#[test]
fn auto_start_is_re_bound_before_the_delete() {
    let fake = Fake::new();
    let store = store(&["a", "b"], Some("a"));
    let asked = question(fake.run(&store, Target::One("a"), bound("a"), None));
    deleted(fake.run(
        &store,
        Target::One("a"),
        bound("a"),
        answer(&asked, rebind_to("b")),
    ));
    assert_eq!(fake.done(), ["rebind b", "delete, bound to Some(\"b\")"]);
}

#[test]
fn clear_all_offers_removal_and_no_preset() {
    let fake = Fake::new();
    let store = store(&["a", "b"], Some("a"));
    let asked = question(fake.run(&store, Target::All, bound("b"), None));
    assert_eq!(asked.preset_name.as_deref(), Some("B"));
    assert!(asked.presets.is_empty() && asked.default_id.is_none() && !asked.becomes_default);
    // A re-bind is no answer to it.
    question(fake.run(
        &store,
        Target::All,
        bound("b"),
        answer(&asked, rebind_to("a")),
    ));
    assert!(fake.done().is_empty());
    deleted(fake.run(
        &store,
        Target::All,
        bound("b"),
        answer(&asked, AutostartChoice::Remove),
    ));
    assert_eq!(fake.done(), ["uninstall", "delete, bound to None"]);
}

#[test]
fn a_failed_change_to_auto_start_keeps_the_preset() {
    let store = store(&["a", "b"], Some("b"));
    let mut fake = Fake::new();
    fake.rebind = Err(IonError::conflict(
        "The auto-start server is running.".into(),
    ));
    fake.uninstall = Err(IonError::internal("schtasks failed.".into()));
    let asked = question(fake.run(&store, Target::One("a"), bound("a"), None));

    let error = fake
        .run(
            &store,
            Target::One("a"),
            bound("a"),
            answer(&asked, rebind_to("b")),
        )
        .unwrap_err();
    let message = error.detail();
    assert!(
        message.contains("\"A\" was not deleted")
            && message.contains("\"B\"")
            && message.contains("The auto-start server is running."),
        "{message}"
    );
    assert_eq!(
        serde_json::to_value(&error).unwrap()["error"]["code"],
        "conflict"
    );
    assert_eq!(fake.done(), ["rebind b"]);

    let message = fake
        .run(
            &store,
            Target::One("a"),
            bound("a"),
            answer(&asked, AutostartChoice::Remove),
        )
        .unwrap_err()
        .detail();
    assert!(message.contains("\"A\" was not deleted") && message.contains("schtasks failed."));
    assert_eq!(fake.done(), ["uninstall"]);
}

#[test]
fn a_failed_delete_says_what_auto_start_does_now() {
    let mut fake = Fake::new();
    fake.delete = Err(IonError::internal("The disk is full.".into()));
    let store = store(&["a", "b"], Some("b"));
    let asked = question(fake.run(&store, Target::One("a"), bound("a"), None));
    let message = fake
        .run(
            &store,
            Target::One("a"),
            bound("a"),
            answer(&asked, rebind_to("b")),
        )
        .unwrap_err()
        .detail();
    assert!(
        message.contains("now starts \"B\"")
            && message.contains("could not delete \"A\"")
            && message.contains("The disk is full."),
        "{message}"
    );
    let message = fake
        .run(
            &store,
            Target::One("a"),
            bound("a"),
            answer(&asked, AutostartChoice::Remove),
        )
        .unwrap_err()
        .detail();
    assert!(message.contains("Auto-start was removed"), "{message}");
    // The job was gone already: nothing was re-bound, so the message does not say so.
    fake.rebind = Ok(false);
    let message = fake
        .run(
            &store,
            Target::One("a"),
            bound("a"),
            answer(&asked, rebind_to("b")),
        )
        .unwrap_err()
        .detail();
    assert_eq!(message, "The disk is full.");
}

#[test]
fn an_answer_to_changed_facts_asks_again() {
    let fake = Fake::new();
    let before = store(&["a", "b", "c"], Some("b"));
    let asked = question(fake.run(&before, Target::One("a"), bound("a"), None));
    let again = |store: &PresetStore, target, bound, choice| {
        question(fake.run(store, target, bound, answer(&asked, choice)))
    };
    // Re-bound or removed meanwhile, unreadable now, or other presets.
    let now = again(
        &before,
        Target::One("a"),
        Bound::No,
        AutostartChoice::Remove,
    );
    assert_eq!(now.autostart, AutostartUse::Unbound);
    let now = again(
        &before,
        Target::One("a"),
        Bound::Unknown("unreadable".into()),
        rebind_to("b"),
    );
    assert_eq!(now.autostart, AutostartUse::Unknown);
    for changed in [
        store(&["a", "c"], None),
        store(&["a", "b", "c"], Some("c")),
        store(&["a", "b", "c", "d"], Some("b")),
    ] {
        again(&changed, Target::One("a"), bound("a"), rebind_to("c"));
    }
    // The answer for one preset is none for another, nor for all.
    again(
        &before,
        Target::One("b"),
        bound("b"),
        AutostartChoice::Remove,
    );
    again(&before, Target::All, bound("a"), AutostartChoice::Remove);
    // Answers that do not fit the question.
    again(
        &before,
        Target::One("a"),
        bound("a"),
        AutostartChoice::Leave,
    );
    again(&before, Target::One("a"), bound("a"), rebind_to("a"));
    again(&before, Target::One("a"), bound("a"), rebind_to("gone"));
    assert!(fake.done().is_empty());

    // The question asked again after a change is answered like any other.
    let now = question(fake.run(
        &before,
        Target::One("a"),
        Bound::No,
        answer(&asked, AutostartChoice::Remove),
    ));
    deleted(fake.run(
        &before,
        Target::One("a"),
        Bound::No,
        answer(&now, AutostartChoice::Leave),
    ));
    assert_eq!(fake.done(), ["delete, bound to None"]);
}

#[test]
fn an_unknown_binding_is_said_and_the_user_decides() {
    let fake = Fake::new();
    let store = store(&["a", "b"], None);
    let unknown = || Bound::Unknown("autostart.json is invalid".into());
    let asked = question(fake.run(&store, Target::One("a"), unknown(), None));
    assert_eq!(asked.autostart, AutostartUse::Unknown);
    assert_eq!(asked.reason.as_deref(), Some("autostart.json is invalid"));
    assert!(asked.presets.is_empty());
    question(fake.run(
        &store,
        Target::One("a"),
        unknown(),
        answer(&asked, AutostartChoice::Remove),
    ));
    assert!(fake.done().is_empty());
    deleted(fake.run(
        &store,
        Target::One("a"),
        unknown(),
        answer(&asked, AutostartChoice::Leave),
    ));
    assert_eq!(fake.done(), ["delete, bound to None"]);
}

fn status(installed: bool, id: Option<&str>) -> AutostartStatus {
    AutostartStatus {
        kind: "fixture".into(),
        installed,
        path: String::new(),
        label: String::new(),
        loaded: false,
        task_running: Some(true),
        bound_preset_name: None,
        bound_preset_id: id.map(str::to_owned),
        unit: None,
        conflict: None,
        file_wait_secs: None,
        recovery: false,
        failed_exit_code: None,
    }
}

#[test]
fn only_an_installed_job_for_a_deleted_preset_is_bound() {
    let store = store(&["a", "b"], None);
    let read = |target, recorded: IonResult<Option<&str>>, status: IonResult<AutostartStatus>| {
        block_on(bound_to(
            &store,
            target,
            recorded.map(|id| id.map(str::to_owned)),
            async { status },
        ))
    };
    // Nothing recorded, another preset, or one already gone: the scheduler is not asked.
    for (target, recorded) in [
        (Target::One("a"), None),
        (Target::One("a"), Some("b")),
        (Target::All, Some("gone")),
        (Target::One("gone"), Some("gone")),
    ] {
        let found = block_on(bound_to(
            &store,
            target,
            Ok(recorded.map(str::to_owned)),
            async { panic!("asked the scheduler") },
        ));
        assert_eq!(found, Bound::No);
    }
    let yes = Bound::Yes {
        id: "a".into(),
        running: Some(true),
    };
    for target in [Target::One("a"), Target::All] {
        assert_eq!(
            read(target, Ok(Some("a")), Ok(status(true, Some("a")))),
            yes
        );
    }
    // A binding file that outlived its job, as Windows and then as Linux and macOS report it.
    assert_eq!(
        read(
            Target::One("a"),
            Ok(Some("a")),
            Ok(status(false, Some("a")))
        ),
        Bound::No
    );
    assert_eq!(
        read(
            Target::One("a"),
            Ok(Some("a")),
            Err(IonError::not_found("definition missing".into()))
        ),
        Bound::No
    );
    // Re-bound between the two reads.
    assert_eq!(
        read(Target::One("a"), Ok(Some("a")), Ok(status(true, Some("b")))),
        Bound::No
    );
    for (recorded, status) in [
        (
            Err(IonError::internal("invalid".into())),
            Ok(status(true, Some("a"))),
        ),
        (Ok(Some("a")), Err(IonError::conflict("invalid".into()))),
    ] {
        assert_eq!(
            read(Target::One("a"), recorded, status),
            Bound::Unknown("invalid".into())
        );
    }
}

#[test]
fn a_re_bind_is_checked_before_the_scheduler_is_reached() {
    let (_dir, root) = crate::paths::root_tests::temp_root("removal-rebind-check");
    let mut remote = preset("b");
    remote.host = "0.0.0.0".into();
    let error = check_rebind(&root, &remote, |_| panic!("asked launch policy")).unwrap_err();
    assert!(error.detail().contains("no confirmation for this host"));
    let refusal = || Decision::refuse("The model is not allowed.").blocking_save();
    let error = check_rebind(&root, &preset("b"), |_| Ok(Some(refusal()))).unwrap_err();
    assert!(error
        .detail()
        .contains("launch policy refuses it: The model is not allowed."));
    check_rebind(&root, &preset("b"), |_| Ok(None)).unwrap();
}

#[test]
fn the_choice_becomes_the_default_only_in_place_of_a_deleted_one() {
    let (dir, root) = crate::paths::root_tests::temp_root("removal-default");
    let path = dir.path().join("presets.json");
    let run = |default_id: Option<&str>, chosen: Option<&str>| {
        save_store_at(&path, &store(&["a", "b", "c"], default_id)).unwrap();
        delete_preset_at(&root, || Ok((path.clone(), false)), "a", chosen)?;
        IonResult::Ok(load_store_at(&path, false).unwrap().default_id)
    };
    assert_eq!(run(Some("a"), Some("c")).unwrap().as_deref(), Some("c"));
    assert_eq!(run(Some("b"), Some("c")).unwrap().as_deref(), Some("b"));
    assert_eq!(run(None, Some("c")).unwrap(), None);
    assert_eq!(run(Some("a"), None).unwrap().as_deref(), Some("b"));
    // The preset auto-start was just bound to is gone: nothing is deleted.
    assert!(run(Some("a"), Some("gone")).is_err());
    assert_eq!(load_store_at(&path, false).unwrap().presets.len(), 3);
}

#[test]
fn the_wire_forms_are_the_ones_the_page_uses() {
    let fake = Fake::new();
    let asked = fake
        .run(
            &store(&["a", "b"], Some("b")),
            Target::One("a"),
            bound("a"),
            None,
        )
        .unwrap();
    let mut asked = serde_json::to_value(asked).unwrap();
    assert!(asked.as_object_mut().unwrap().remove("review").is_some());
    assert_eq!(
        asked,
        serde_json::json!({
            "status": "confirm_autostart", "autostart": "bound", "preset_name": "A",
            "running": false, "reason": null, "presets": [{"id": "b", "name": "B"}],
            "default_id": "b", "becomes_default": false
        })
    );
    assert_eq!(
        serde_json::to_value(PresetRemoval::Deleted).unwrap(),
        serde_json::json!({"status": "deleted"})
    );
    for (sent, rebinds) in [
        (
            serde_json::json!({"review": "r", "choice": "rebind", "preset_id": "b"}),
            true,
        ),
        (
            serde_json::json!({"review": "r", "choice": "remove"}),
            false,
        ),
        (serde_json::json!({"review": "r", "choice": "leave"}), false),
    ] {
        let read: AutostartAnswer = serde_json::from_value(sent).unwrap();
        assert_eq!(
            matches!(read.choice, AutostartChoice::Rebind { .. }),
            rebinds
        );
    }
}
