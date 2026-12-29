//! The picture file ion downloaded, offered when the last model of its folder
//! is deleted. Through the command's own functions, on real files.

use std::fs;
use std::time::{Duration, Instant, SystemTime};

use super::test_dirs::TempDir;
use super::*;
use crate::error::ConflictKind;
use crate::model_context::picture::fixtures::{model, projector};

const REPO: &str = "owner__Owl-GGUF";
const MODEL: &str = "Owl-Q4_K_M.gguf";
const PICTURE: &str = "mmproj-Owl-f16.gguf";

const TICKED: Also = Also {
    optional: false,
    picture: true,
};

fn later() -> Instant {
    Instant::now() + Duration::from_secs(600)
}

/// A data root whose models folder is inside a temporary folder.
struct Place {
    _dir: TempDir,
    root: DataRoot,
    models: PathBuf,
}

impl Place {
    fn new(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let root = crate::paths::root_tests::fixed(dir.path());
        let config = root.config_dir().unwrap();
        let models = dir.path().join("models");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(&models).unwrap();
        let paths = serde_json::json!({
            "models_dir": models,
            "venv_path": null, "llama_server_path": null,
            "presets_path": config.join("presets.json"),
            "settings_path": config.join("settings.json"),
        });
        fs::write(config.join("paths.json"), paths.to_string()).unwrap();
        fs::write(config.join("presets.json"), r#"{"presets":[]}"#).unwrap();
        Self {
            _dir: dir,
            root,
            models,
        }
    }

    /// A model, its picture file and a readme, as ion's download leaves them.
    fn downloaded(tag: &str) -> Self {
        let place = Self::new(tag);
        place.put(MODEL, &model(8));
        place.put(PICTURE, &projector(8));
        place.put("README.md", b"about");
        place.record(&[MODEL, PICTURE, "README.md"]);
        place
    }

    fn at(&self, name: &str) -> PathBuf {
        self.models.join(REPO).join(name)
    }

    /// Writes `name` in the download folder.
    fn put(&self, name: &str, content: &[u8]) {
        fs::create_dir_all(self.at(name).parent().unwrap()).unwrap();
        fs::write(self.at(name), content).unwrap();
    }

    /// Adds `names` to the folder's manifest, as they are now.
    fn record(&self, names: &[&str]) {
        self.edit(|manifest| {
            for name in names {
                let id = verify::git_blob_id(&self.at(name)).unwrap();
                manifest.files.insert(name.to_string(), id);
                let stamp = Stamp::at(&self.at(name)).unwrap();
                manifest.checked.insert(name.to_string(), stamp);
            }
        });
    }

    fn edit(&self, change: impl FnOnce(&mut Manifest)) {
        let repo = self.models.join(REPO);
        let mut manifest = match Manifest::load(&repo).unwrap() {
            Loaded::Found(manifest) => manifest,
            _ => Manifest::default(),
        };
        change(&mut manifest);
        manifest.save(&repo).unwrap();
    }

    fn preset(&self, id: &str, model: &Path, picture: &Path) {
        let store = serde_json::json!({"presets": [{
            "id": id, "name": format!("Preset {id}"), "model_path": model, "host": "127.0.0.1",
            "port": 8080, "created_at": 0, "advanced": {"mmproj": picture}
        }]});
        let presets = self.root.config_dir().unwrap().join("presets.json");
        fs::write(presets, store.to_string()).unwrap();
    }

    fn review_with(&self, name: &str, ion: &ManagedModels) -> DeletePlan {
        let path = self.at(name).to_string_lossy().into_owned();
        delete_plan_sync(&self.root, &path, ion, later()).unwrap()
    }

    fn review(&self, name: &str) -> DeletePlan {
        self.review_with(name, &ManagedModels::default())
    }

    fn delete_with(&self, plan: &DeletePlan, also: Also, ion: &ManagedModels) -> IonResult<()> {
        // A delete is refused while a test's download is registered.
        let _registry = hold_download_registry();
        let (id, review) = (&plan.id, Some(plan.review.as_str()));
        delete_model_sync(&self.root, &plan.model, ion, id, review, also, later())
    }

    fn delete(&self, plan: &DeletePlan, also: Also) -> IonResult<()> {
        self.delete_with(plan, also, &ManagedModels::default())
    }

    /// The names left in the download folder, ion's records aside.
    fn left(&self) -> Vec<String> {
        let mut walk = delete_plan::Walk::default();
        let repo = self.models.join(REPO);
        if repo.exists() {
            delete_plan::collect_leftovers(&repo, 9, &mut walk);
        }
        let name = |path: &Path| {
            let below = path.strip_prefix(&repo).unwrap();
            below.to_string_lossy().replace('\\', "/")
        };
        let mut names: Vec<String> = walk.found.iter().map(|(path, _)| name(path)).collect();
        names.retain(|name| !name.starts_with(".ion-llm-"));
        names.sort();
        names
    }
}

/// The offered picture files and what goes along, by name in their folder.
fn offered(plan: &DeletePlan) -> (Vec<&str>, Vec<&str>) {
    fn names(files: &[PlanFile]) -> Vec<&str> {
        let name = |file: &'_ PlanFile| -> usize { file.path.find('/').unwrap() + 1 };
        files.iter().map(|file| &file.path[name(file)..]).collect()
    }
    plan.picture
        .as_ref()
        .map(|picture| (names(&picture.files), names(&picture.along)))
        .unwrap_or_default()
}

/// A server of ion's that loads `files`.
fn serving(files: &[&Path]) -> ManagedModels {
    ManagedModels {
        pid: None,
        files: files.iter().map(|file| file.to_path_buf()).collect(),
    }
}

fn changed(error: &IonError) -> serde_json::Value {
    let kind = error.conflict_kind();
    assert_eq!(kind, Some(ConflictKind::ReviewChanged), "{error:?}");
    serde_json::to_value(error).unwrap()["error"]["details"]["changed"].clone()
}

#[test]
fn the_last_model_offers_its_picture_file_which_stays_unless_ticked() {
    let place = Place::downloaded("picture-offer");
    let plan = place.review(MODEL);
    assert_eq!(offered(&plan), (vec![PICTURE], vec!["README.md"]));
    let file = &plan.picture.as_ref().unwrap().files[0];
    let size = fs::metadata(place.at(PICTURE)).unwrap().len();
    assert_eq!((file.bytes, file.kind), (Some(size), PlanKind::File));
    // It is in no other list, and the metadata's tick does not take it.
    assert_eq!((plan.remove.len(), plan.optional.len()), (1, 0));
    assert_eq!(plan.keep_count, 0);
    let metadata = Also {
        optional: true,
        picture: false,
    };
    place.delete(&plan, metadata).unwrap();
    assert_eq!(place.left(), ["README.md", PICTURE]);

    let place = Place::downloaded("picture-ticked");
    place.delete(&place.review(MODEL), TICKED).unwrap();
    assert!(!place.models.join(REPO).exists());
    assert!(place.models.exists());
}

#[test]
fn every_picture_file_ion_fetched_goes_with_one_tick_and_its_folder_too() {
    let place = Place::downloaded("picture-several");
    place.put("vision/Owl.mmproj-Q8_0.gguf", &projector(8));
    place.record(&["vision/Owl.mmproj-Q8_0.gguf"]);
    // The user's own files keep the folder.
    place.put("notes.txt", b"mine");
    let plan = place.review(MODEL);
    let both = vec![PICTURE, "vision/Owl.mmproj-Q8_0.gguf"];
    assert_eq!(offered(&plan), (both, vec!["README.md"]));
    place.delete(&plan, TICKED).unwrap();
    assert_eq!(place.left(), ["notes.txt"]);
    assert!(!place.at("vision").exists());
}

/// What the folder must hold for the offer: in doubt the file stays.
#[test]
fn a_picture_file_in_doubt_is_not_offered() {
    type Change = fn(&Place);
    let cases: &[(&str, Change)] = &[
        ("another quant", |p| p.put("Owl-Q8_0.gguf", &model(8))),
        ("another quant, below", |p| {
            p.put("Q8/Owl-Q8_0.gguf", &model(8))
        }),
        ("another model, cut off", |p| {
            p.put("Owl-Q8_0.gguf.part", b"GGUF")
        }),
        ("a weight ion cannot read", |p| p.put("x.gguf", b"?")),
        ("a weight of another kind", |p| p.put("x.safetensors", b"?")),
        ("a projector listed as a model", |p| {
            p.put("vision-f16.gguf", &projector(8))
        }),
        ("the model an update set aside", |p| {
            p.put(&format!("{MODEL}.before-update"), &model(8))
        }),
        ("the second one set aside, below", |p| {
            p.put("Q8/Owl-Q8_0.gguf.before-update-2", &model(8))
        }),
        ("another model an update moved out", |p| {
            p.put("Owl-Q8_0.gguf.ion-old", &model(8))
        }),
        ("a projector listed as a model, set aside", |p| {
            p.put("vision-f16.gguf.before-update", &projector(8))
        }),
        ("a folder a delete left behind", |p| {
            p.put(".ion-llm-delete-1-0/0", &model(8))
        }),
        ("no manifest", |p| fs::remove_file(p.at(MANIFEST)).unwrap()),
        ("a damaged manifest", |p| p.put(MANIFEST, b"{")),
        ("not in the manifest", |p| {
            p.edit(|m| m.files.retain(|name, _| name != PICTURE))
        }),
        ("no size and time in the manifest", |p| {
            p.edit(|m| m.checked.retain(|name, _| name != PICTURE))
        }),
        ("another size", |p| {
            let time = fs::metadata(p.at(PICTURE)).unwrap().modified().unwrap();
            p.put(PICTURE, &projector(9));
            touch(&p.at(PICTURE), time);
        }),
        ("another time", |p| {
            touch(
                &p.at(PICTURE),
                SystemTime::now() + Duration::from_secs(3600),
            )
        }),
        ("no projector", |p| {
            p.put(PICTURE, &model(8));
            p.record(&[PICTURE]);
        }),
        ("one shard of several", |p| {
            let shard = "mmproj-Owl-00001-of-00002.gguf";
            fs::rename(p.at(PICTURE), p.at(shard)).unwrap();
            p.record(&[shard]);
        }),
        ("an update that could not be settled", |p| {
            p.put(".ion-llm-update.json", b"{")
        }),
        ("folders too deep to look into", |p| {
            p.put("a/b/c/d/e/f.txt", b"?")
        }),
    ];
    for (what, change) in cases {
        let place = Place::downloaded("picture-doubt");
        change(&place);
        let plan = place.review(MODEL);
        assert_eq!(plan.picture, None, "{what}");
        assert!(plan.keep_count > 0, "{what}");
        let error = place.delete(&plan, TICKED).unwrap_err();
        assert_eq!(error.conflict_kind(), None, "{what}");
        assert!(
            place.at(MODEL).exists(),
            "{what}: a refusal deletes nothing"
        );
        let before = place.left();
        place.delete(&plan, Also::default()).unwrap();
        let gone = |name: &String| name != MODEL;
        let expected: Vec<String> = before.into_iter().filter(gone).collect();
        assert_eq!(place.left(), expected, "{what}");
    }
}

fn touch(path: &Path, time: SystemTime) {
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

/// Files an update set aside that are no models do not stand in the way.
#[test]
fn a_picture_file_or_readme_set_aside_does_not_stop_the_offer() {
    for name in [
        "README.md.before-update",
        "mmproj-Owl-f32.gguf.before-update",
        "mmproj-Owl-f32.gguf.before-update-2",
        "mmproj-Owl-f32.gguf.ion-old",
        // The header tells that it is one.
        "Owl.mmproj-f32.gguf.before-update",
        // Not a name ion gives.
        "Owl-Q8_0.gguf.before-update-mine",
    ] {
        let place = Place::downloaded("picture-aside");
        place.put(name, &projector(8));
        let plan = place.review(MODEL);
        assert_eq!(offered(&plan).0, [PICTURE], "{name}");
        place.delete(&plan, TICKED).unwrap();
        assert_eq!(place.left(), [name]);
    }
}

/// Without a picture file, what was set aside or left behind keeps only
/// itself: the metadata ion fetched goes with the last model.
#[test]
fn a_model_set_aside_keeps_no_metadata() {
    for name in [
        "Owl-Q4_K_M.gguf.before-update",
        "Owl-Q8_0.gguf.ion-old",
        ".ion-llm-delete-1-0/0",
    ] {
        let place = Place::new("aside-metadata");
        place.put(MODEL, &model(8));
        place.put("README.md", b"about");
        place.record(&[MODEL, "README.md"]);
        place.put(name, &model(8));
        let plan = place.review(MODEL);
        assert_eq!((plan.remove.len(), plan.keep_count), (2, 1), "{name}");
        place.delete(&plan, Also::default()).unwrap();
        assert!(!place.at("README.md").exists(), "{name}");
        assert!(place.at(name).exists(), "{name}");
    }
}

/// Outside a folder ion downloads into nothing is offered, whatever lies there.
#[test]
fn a_folder_of_the_users_offers_no_picture_file() {
    let place = Place::downloaded("picture-foreign");
    let mine = place.models.join("mine");
    fs::rename(place.models.join(REPO), &mine).unwrap();
    let path = mine.join(MODEL).to_string_lossy().into_owned();
    let ion = ManagedModels::default();
    let plan = delete_plan_sync(&place.root, &path, &ion, later()).unwrap();
    assert_eq!(plan.picture, None);
}

/// Pairing finds a picture file in a download folder for a model in the models
/// folder by name. A whole model or a cut off one: both may need it.
#[test]
fn a_picture_file_another_model_may_need_is_not_offered() {
    for (other, content, needed) in [
        ("Owl-Q8_0.gguf", model(8), true),
        ("Owl-Q8_0.gguf.part", b"GGUF".to_vec(), true),
        ("Owl-Q8_0-00002-of-00002.gguf", model(8), true),
        // Another name, and one whose width is another than the file's.
        ("Else-Q8_0.gguf", model(8), false),
        ("Owl-Q8_0.gguf", model(16), false),
    ] {
        let place = Place::downloaded("picture-needed");
        fs::write(place.models.join(other), content).unwrap();
        let plan = place.review(MODEL);
        assert_eq!(plan.picture.is_none(), needed, "{other}");
        if needed {
            place.delete(&plan, Also::default()).unwrap();
            assert_eq!(place.left(), ["README.md", PICTURE], "{other}");
        }
    }
}

/// A picture file of the user's is no model, so it does not stand in the way;
/// it keeps the folder and what belongs to it.
#[test]
fn a_picture_file_of_the_users_stays_with_the_folder() {
    let place = Place::downloaded("picture-own");
    place.put("mmproj-mine-f16.gguf", &projector(8));
    let plan = place.review(MODEL);
    assert_eq!(offered(&plan), (vec![PICTURE], vec![]));
    place.delete(&plan, TICKED).unwrap();
    assert_eq!(place.left(), ["README.md", "mmproj-mine-f16.gguf"]);
}

/// A picture file's partial download has a row of its own: it stands in no
/// model's way, and its own delete is about nothing else.
#[test]
fn a_picture_files_partial_download_is_deleted_on_its_own() {
    let place = Place::downloaded("picture-part");
    let part = format!("{PICTURE}.part");
    place.put(&part, b"GGUF");
    assert_eq!(offered(&place.review(MODEL)), (vec![PICTURE], vec![]));

    fs::remove_file(place.at(MODEL)).unwrap();
    let plan = place.review(&part);
    assert_eq!(plan.picture, None);
    place.delete(&plan, Also::default()).unwrap();
    assert_eq!(place.left(), ["README.md", PICTURE]);
}

/// The tick takes the file that was reviewed and no other.
#[test]
fn a_picture_file_replaced_after_review_refuses_the_delete() {
    let place = Place::downloaded("picture-replaced");
    let plan = place.review(MODEL);
    // Another file of the same size, recorded as ion's own.
    let mut other = projector(8);
    *other.last_mut().unwrap() = 1;
    let time = fs::metadata(place.at(PICTURE)).unwrap().modified().unwrap();
    place.put(PICTURE, &other);
    touch(&place.at(PICTURE), time + Duration::from_secs(1));
    place.record(&[PICTURE]);
    for also in [TICKED, Also::default()] {
        let error = place.delete(&plan, also).unwrap_err();
        assert_eq!(changed(&error), serde_json::json!(["files"]));
    }
    assert_eq!(place.left().len(), 3);
    let again = place.review(MODEL);
    assert_ne!(again.id, plan.id);
    place.delete(&again, TICKED).unwrap();
    assert!(!place.models.join(REPO).exists());
}

/// What uses the picture file is told apart from what uses the model, and is
/// part of the review.
#[test]
fn a_preset_that_names_the_picture_file_is_reviewed() {
    let place = Place::downloaded("picture-preset");
    let before = place.review(MODEL);
    let picture = |plan: &DeletePlan| plan.picture.clone().unwrap().usage;
    assert_eq!(picture(&before), ModelUsage::default());

    let elsewhere = place.models.join("Else-Q8_0.gguf");
    fs::write(&elsewhere, model(8)).unwrap();
    place.preset("p", &elsewhere, &place.at(PICTURE));
    let error = place.delete(&before, TICKED).unwrap_err();
    assert_eq!(changed(&error), serde_json::json!(["usage"]));
    assert_eq!(place.left().len(), 3);

    let plan = place.review(MODEL);
    assert_eq!(plan.usage, ModelUsage::default());
    assert_eq!(picture(&plan).presets[0].name, "Preset p");
    // One that uses both is named for both.
    place.preset("p", &place.at(MODEL), &place.at(PICTURE));
    let both = place.review(MODEL);
    assert_eq!(both.usage.presets, picture(&both).presets);
    place.delete(&both, TICKED).unwrap();
    assert!(!place.models.join(REPO).exists());
}

/// A server that runs another model with the picture file: the file cannot go,
/// the model can.
#[test]
fn a_picture_file_a_server_uses_is_never_deleted() {
    let place = Place::downloaded("picture-served");
    let before = place.review(MODEL);
    let elsewhere = place.models.join("Else-Q8_0.gguf");
    fs::write(&elsewhere, model(8)).unwrap();
    let ion = serving(&[&elsewhere, &place.at(PICTURE)]);
    let error = place.delete_with(&before, TICKED, &ion).unwrap_err();
    assert_eq!(changed(&error), serde_json::json!(["usage"]));

    let plan = place.review_with(MODEL, &ion);
    assert!(plan.usage.serving.is_empty());
    let usage = &plan.picture.as_ref().unwrap().usage;
    assert_eq!(usage.serving, [ServingUse::Ion]);
    let error = place.delete_with(&plan, TICKED, &ion).unwrap_err();
    assert_eq!(error.conflict_kind(), None, "the review saw the server");
    let message = error.detail();
    assert_eq!(
        message,
        "Stop the server before deleting its picture file: ion's server is running it"
    );
    assert_eq!(place.left().len(), 3);

    let kept = place.delete_with(&plan, Also::default(), &ion);
    kept.unwrap();
    assert_eq!(place.left(), ["README.md", PICTURE]);
}

/// One tick takes all picture files, so what uses any of them counts.
#[test]
fn each_of_several_picture_files_is_looked_at_for_its_uses() {
    let place = Place::downloaded("picture-each");
    let second = "mmproj-Owl-f32.gguf";
    place.put(second, &projector(8));
    place.record(&[second]);
    let elsewhere = place.models.join("Else-Q8_0.gguf");
    fs::write(&elsewhere, model(8)).unwrap();
    for name in [PICTURE, second] {
        place.preset("p", &elsewhere, &place.at(name));
        let ion = serving(&[&elsewhere, &place.at(name)]);
        let picture = place.review_with(MODEL, &ion).picture.unwrap();
        assert_eq!(picture.files.len(), 2);
        assert_eq!(picture.usage.presets.len(), 1, "{name}");
        assert_eq!(picture.usage.serving, [ServingUse::Ion], "{name}");
    }
}

/// A server ion did not start, with another model and the picture file on its
/// command line, uses the picture file and not the model.
#[test]
fn a_server_ion_did_not_start_uses_the_picture_file_too() {
    let place = Place::downloaded("picture-outside");
    let elsewhere = place.models.join("Else-Q8_0.gguf");
    let paths = [&elsewhere, &place.at(PICTURE)].map(|path| path.to_string_lossy().into_owned());
    let [other, picture] = paths;
    let words = ["llama-server".into(), "-m".into(), other];
    let cmd = [&words[..], &["--mmproj".into(), picture]].concat();
    let ion = ManagedModels::default();
    let mut users = ModelUsers::now(&place.root, &ion, None).unwrap();
    users.processes = vec![ModelProcess {
        name: "llama-server".into(),
        pid: 7,
        files: loaded_files(&cmd, None),
    }];
    let listed = ActiveEngine::discover_all(&place.models).unwrap();
    let path = place.at(MODEL).to_string_lossy().into_owned();
    let planned = delete_plan::plan(&place.models, &path, &listed).unwrap();
    let outside = ServingUse::External {
        name: "llama-server".into(),
        pid: 7,
    };
    assert_eq!(picture_usage(&planned, &users).unwrap().serving, [outside]);
    assert!(users.of(&[path.into()]).serving.is_empty());
}

/// A server that runs the model blocks it all, and its review still counts.
#[test]
fn a_served_model_with_a_picture_file_is_refused_as_served() {
    let place = Place::downloaded("picture-model-served");
    let ion = serving(&[&place.at(MODEL), &place.at(PICTURE)]);
    let plan = place.review_with(MODEL, &ion);
    for also in [Also::default(), TICKED] {
        let error = place.delete_with(&plan, also, &ion).unwrap_err();
        assert_eq!(error.conflict_kind(), None, "the review saw the server");
    }
    assert_eq!(place.left().len(), 3);
}

/// A plan without the offer has no word of it, as before.
#[test]
fn the_offer_is_in_the_answer_only_when_there_is_one() {
    let place = Place::downloaded("picture-wire");
    let answer = serde_json::to_value(place.review(MODEL)).unwrap();
    let size = fs::metadata(place.at(PICTURE)).unwrap().len();
    assert_eq!(
        answer["picture"],
        serde_json::json!({
            "files": [{"path": format!("{REPO}/{PICTURE}"), "bytes": size, "kind": "file"}],
            "along": [{"path": format!("{REPO}/README.md"), "bytes": 5, "kind": "file"}],
            "usage": {
                "presets": [], "settings_extra_args": false, "autostart": false, "serving": []
            }
        })
    );
    fs::remove_file(place.at(PICTURE)).unwrap();
    let answer = serde_json::to_value(place.review(MODEL)).unwrap();
    assert!(answer.get("picture").is_none());
}

/// The command: what its two boxes take, each on its own. A caller that does
/// not know the picture file's leaves it out.
#[test]
fn the_command_takes_the_picture_file_only_when_told_to() {
    let _registry = hold_download_registry();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for (optional, picture, left) in [
        (true, None, &["README.md", PICTURE][..]),
        (true, Some(false), &["README.md", PICTURE]),
        (false, Some(true), &[]),
    ] {
        let place = Place::downloaded("picture-command");
        let plan = place.review(MODEL);
        let state = AppState::with_data_root(crate::Extensions::none(), place.root.clone())
            .with_path_wait(Duration::from_secs(600));
        let (path, review) = (plan.model, Some(plan.review));
        let deleted = delete_model(state, path, plan.id, optional, review, picture);
        runtime.block_on(deleted).unwrap();
        assert_eq!(place.left(), left, "{optional} {picture:?}");
    }
}
