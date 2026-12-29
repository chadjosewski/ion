//! Downloads that offer and fetch a picture file, against the stub Hub.

use std::fs;

use super::download_tests::{
    already_present, body, error_json, exists, installed, manifest, put_stored, read, tree,
};
use super::stub_hub::{Fault, Home, Hub, REPO};
use super::*;
use crate::events::RecordingSink;
use crate::model_context::picture::fixtures::{model, projector};

const MODEL: &str = "Model-Q4_K_M.gguf";
const OTHER: &str = "Model-Q8_0.gguf";
const PICTURE: &str = "mmproj-F16.gguf";
/// Wide enough that a file is some 10 KB and can be cut.
const WIDTH: u32 = 1024;

fn picture() -> Vec<u8> {
    projector(WIDTH.into())
}

/// Two quants, a readme and `pictures`.
async fn hub_with(pictures: &[&str]) -> Hub {
    let hub = Hub::start().await;
    put_stored(&hub, MODEL, &model(WIDTH));
    put_stored(&hub, OTHER, &model(WIDTH));
    hub.put("README.md", b"about");
    for path in pictures {
        put_stored(&hub, path, &picture());
    }
    hub
}

/// Download the files of `REPO` tagged `quant`, with `choice`.
async fn download(
    hub: &Hub,
    home: &Home,
    sink: &dyn EventSink,
    quant: &str,
    choice: Option<&PictureChoice>,
) -> IonResult<DownloadOutcome> {
    let env = Env {
        picture: choice,
        ..home.env(hub)
    };
    let cancel = Arc::new(AtomicBool::new(false));
    do_download(&env, sink, REPO, Some(quant), None, None, &cancel).await
}

/// What a call that only asks answers.
async fn ask(hub: &Hub, home: &Home, quant: &str) -> PictureOffer {
    let sink = RecordingSink::default();
    let outcome = download(hub, home, &sink, quant, Some(&PictureChoice::Ask)).await;
    assert!(sink.take().is_empty(), "nothing started");
    let (offer, changed) = offered(outcome.unwrap());
    assert!(!changed);
    offer
}

fn offered(outcome: DownloadOutcome) -> (PictureOffer, bool) {
    match outcome {
        DownloadOutcome::ChoosePicture { offer, changed } => (offer, changed),
        other => panic!("{other:?}"),
    }
}

fn take(offer: &PictureOffer, path: Option<&str>) -> PictureChoice {
    PictureChoice::Reviewed {
        path: path.map(str::to_owned),
        only: false,
        plan_id: offer.plan_id.clone(),
    }
}

fn only(offer: &PictureOffer, path: &str) -> PictureChoice {
    PictureChoice::Reviewed {
        path: Some(path.into()),
        only: true,
        plan_id: offer.plan_id.clone(),
    }
}

/// Ask, then take what is preselected.
async fn accept(hub: &Hub, home: &Home, quant: &str) -> IonResult<DownloadOutcome> {
    let offer = ask(hub, home, quant).await;
    let choice = take(&offer, offer.chosen.as_deref());
    download(hub, home, &RecordingSink::default(), quant, Some(&choice)).await
}

/// Each picture file offered, with what is there under its name.
fn states(offer: &PictureOffer) -> Vec<(&str, PictureState)> {
    let state = |file: &'_ OfferedPicture| file.state;
    let files = offer.files.iter();
    files.map(|file| (&file.path[..], state(file))).collect()
}

/// The path of the picture file the model list would choose for the model of
/// that file name. macOS lists no GGUF models, so there only the choice is
/// looked at.
fn paired(home: &Home, model: &str) -> Option<PathBuf> {
    let files = if cfg!(target_os = "macos") {
        let names = tree(home).into_iter().map(|(name, _)| name);
        let mut paths = names.filter(|name| name.ends_with(model));
        let path = at(home, &paths.next().expect("the model is there"));
        let entry = ModelEntry::ready(LocalModel {
            name: model.into(),
            path: path.to_string_lossy().into_owned(),
            size_bytes: 1,
        });
        let dir = models_dir(&home.state.data_root).unwrap();
        picture_files::find(&dir, &[entry]).remove(0)
    } else {
        let models = list_models_sync(&home.state.data_root).unwrap();
        let entry = models.into_iter().find(|entry| entry.path.ends_with(model));
        let entry = entry.unwrap_or_else(|| panic!("{model} is not listed"));
        assert_eq!(entry.incomplete, None);
        entry.picture_files
    };
    files.unwrap().guess.map(PathBuf::from)
}

fn at(home: &Home, path: &str) -> PathBuf {
    home.target().join(path)
}

/// The requests of a download, as one that never heard of picture files
/// makes them.
fn requests_for(files: &[&str]) -> Vec<String> {
    let commit = "a".repeat(40);
    let api = format!("/api/models/{REPO}");
    let mut requests = vec![
        format!("{api}/revision/main?expand%5B%5D=sha"),
        format!("{api}/tree/{commit}?recursive=true"),
    ];
    requests.extend(
        files
            .iter()
            .map(|f| format!("/{REPO}/resolve/{commit}/{f}")),
    );
    requests
}

#[tokio::test]
async fn a_download_without_a_picture_file_makes_the_same_requests_as_before() {
    let ask = Some(&PictureChoice::Ask);
    for choice in [None, ask] {
        let (hub, home) = (hub_with(&[]).await, Home::new("pic-none"));
        let sink = RecordingSink::default();
        let outcome = download(&hub, &home, &sink, "Q4_K_M", choice).await;
        assert!(!already_present(&outcome.unwrap()));
        assert_eq!(hub.take_requests(), requests_for(&[MODEL, "README.md"]));
    }
    // Every file of a repository, its picture file among them: the review
    // is the whole repository's.
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-all"));
    let (sink, cancel) = (RecordingSink::default(), Arc::new(AtomicBool::new(false)));
    let env = Env {
        picture: ask,
        ..home.env(&hub)
    };
    let outcome = do_download(&env, &sink, REPO, None, None, None, &cancel).await;
    match outcome.unwrap() {
        DownloadOutcome::ConfirmAll { plan, .. } => assert_eq!(plan.total_files, 4),
        other => panic!("{other:?}"),
    }
    assert_eq!(hub.take_requests(), requests_for(&[]));
}

#[tokio::test]
async fn an_mlx_download_never_offers_a_picture_file() {
    for choice in [None, Some(&PictureChoice::Ask)] {
        let (hub, home) = (Hub::start().await, Home::new("pic-mlx"));
        hub.put("config.json", b"{}");
        hub.put("model.safetensors", b"weights");
        hub.put(PICTURE, &picture());
        let env = Env {
            whole_folder: true,
            picture: choice,
            ..home.env(&hub)
        };
        let (sink, cancel) = (RecordingSink::default(), Arc::new(AtomicBool::new(false)));
        // An MLX call sends no quant; one that did would change nothing.
        let outcome = do_download(&env, &sink, REPO, None, None, None, &cancel).await;
        assert!(!already_present(&outcome.unwrap()));
        let files = ["config.json", PICTURE, "model.safetensors"];
        let mut requests = hub.take_requests();
        requests[2..].sort();
        assert_eq!(requests, requests_for(&files));
    }
}

/// An older window, or another program, does not send a choice.
#[tokio::test]
async fn a_call_that_does_not_ask_leaves_picture_files_out() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-silent"));
    let sink = RecordingSink::default();
    let outcome = download(&hub, &home, &sink, "Q4_K_M", None).await.unwrap();
    assert!(!already_present(&outcome));
    assert_eq!(hub.take_requests(), requests_for(&[MODEL, "README.md"]));
    assert!(!exists(&home, PICTURE));
}

#[tokio::test]
async fn the_picture_files_are_offered_before_anything_is_downloaded() {
    let pictures = ["mmproj-BF16.gguf", PICTURE, "mmproj-F32.gguf"];
    let (hub, home) = (hub_with(&pictures).await, Home::new("pic-offer"));
    hub.put("mmproj-split-00001-of-00002.gguf", &picture());
    let offer = ask(&hub, &home, "Q4_K_M").await;
    let size = picture().len() as u64;
    let expected = |path: &str, precision: &str| OfferedPicture {
        path: path.into(),
        size_bytes: size,
        bytes_left: size,
        precision: Some(precision.into()),
        state: PictureState::New,
    };
    // The nearest precision first, and f16 before bf16.
    assert_eq!(
        offer.files,
        [
            expected(PICTURE, "F16"),
            expected("mmproj-BF16.gguf", "BF16"),
            expected("mmproj-F32.gguf", "F32"),
        ]
    );
    assert_eq!(offer.chosen.as_deref(), Some(PICTURE));
    assert_eq!(offer.model_bytes, model(WIDTH).len() as u64 + 5);
    assert!(!offer.installed);
    assert_eq!(hub.take_requests(), requests_for(&[]));
    assert!(!home.target().exists());
}

#[tokio::test]
async fn the_chosen_picture_file_comes_last_from_the_same_commit_and_is_paired() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-take"));
    let outcome = accept(&hub, &home, "Q4_K_M").await.unwrap();
    match &outcome {
        DownloadOutcome::Finished {
            already_present: false,
            note: None,
            picture_file: Some(file),
            ..
        } => assert_eq!(file, PICTURE),
        other => panic!("{other:?}"),
    }
    assert_eq!(hub.take_fetched(), [MODEL, "README.md", PICTURE]);
    assert_eq!(hub.take_fetched_at(), vec!["a".repeat(40); 3]);
    assert_eq!(read(&home, PICTURE), picture());
    assert_eq!(paired(&home, MODEL), Some(at(&home, PICTURE)));

    // The other quant shares it: no request, and it is what is preselected.
    let offer = ask(&hub, &home, "Q8_0").await;
    assert_eq!(states(&offer), [(PICTURE, PictureState::InPlace)]);
    assert_eq!(offer.files[0].bytes_left, 0);
    assert_eq!(offer.chosen.as_deref(), Some(PICTURE));
    accept(&hub, &home, "Q8_0").await.unwrap();
    assert_eq!(hub.take_fetched(), [OTHER]);
    assert_eq!(paired(&home, OTHER), Some(at(&home, PICTURE)));

    // With both in place there is nothing to do.
    let again = accept(&hub, &home, "Q4_K_M").await.unwrap();
    assert!(already_present(&again));
    assert!(hub.take_fetched().is_empty());
}

/// One that is there is preselected before one of a nearer precision.
#[tokio::test]
async fn a_picture_file_already_there_is_shared_by_a_quant_nearer_to_another() {
    let q8 = "mmproj-Q8_0.gguf";
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-share"));
    accept(&hub, &home, "Q4_K_M").await.unwrap();
    put_stored(&hub, q8, &picture());
    let offer = ask(&hub, &home, "Q8_0").await;
    assert_eq!(
        states(&offer),
        [(q8, PictureState::New), (PICTURE, PictureState::InPlace)]
    );
    assert_eq!(offer.chosen.as_deref(), Some(PICTURE));
}

#[tokio::test]
async fn a_declined_picture_file_is_not_fetched() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-decline"));
    let offer = ask(&hub, &home, "Q4_K_M").await;
    let sink = RecordingSink::default();
    let none = take(&offer, None);
    let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&none)).await;
    match outcome.unwrap() {
        DownloadOutcome::Finished { picture_file, .. } => assert_eq!(picture_file, None),
        other => panic!("{other:?}"),
    }
    assert_eq!(hub.take_fetched(), [MODEL, "README.md"]);
    assert!(!exists(&home, PICTURE));
}

#[tokio::test]
async fn a_choice_from_another_version_is_asked_again() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-moved"));
    let sink = RecordingSink::default();
    let offer = ask(&hub, &home, "Q4_K_M").await;
    hub.move_main(&"c".repeat(40));
    let mut now = None;
    for choice in [take(&offer, Some(PICTURE)), take(&offer, None)] {
        let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
        let (again, changed) = offered(outcome.unwrap());
        assert!(changed);
        assert_ne!(again.plan_id, offer.plan_id);
        now = Some(again);
    }
    // A file the offer does not name, or only a picture file for a model
    // that is not there.
    let now = now.unwrap();
    for choice in [take(&now, Some("mmproj-F32.gguf")), only(&now, PICTURE)] {
        let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
        assert!(offered(outcome.unwrap()).1, "{choice:?}");
    }
    // The picture file is gone: whoever chose it is told, and nobody else.
    hub.remove(PICTURE);
    let choice = take(&now, Some(PICTURE));
    let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
    let (empty, changed) = offered(outcome.unwrap());
    assert_eq!((empty.files, empty.chosen, changed), (vec![], None, true));
    assert!(sink.take().is_empty());
    assert!(hub.take_fetched().is_empty());
    assert!(!home.target().exists());
    let none = take(&now, None);
    let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&none)).await;
    assert!(!already_present(&outcome.unwrap()));
}

/// The model is complete, listed and paired with nothing, and the commit is
/// on record, as after a download without a picture file.
fn assert_model_is_usable(home: &Home) {
    assert_eq!(read(home, MODEL), model(WIDTH));
    assert_eq!(paired(home, MODEL), None);
    assert_eq!(manifest(home).commit, Some("a".repeat(40)));
}

#[tokio::test]
async fn a_failed_picture_file_leaves_the_model_usable_and_is_fetched_later() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-cut"));
    hub.fault(PICTURE, Fault::Cut(3000));
    let error = accept(&hub, &home, "Q4_K_M").await.unwrap_err();
    let error = error_json(error);
    assert_eq!(error["retryable"], true);
    let message = error["message"].as_str().unwrap();
    assert!(
        message.starts_with("The model is ready to use. Missing: its picture file mmproj-F16.gguf. The Hugging Face download"),
        "{message}"
    );
    assert_model_is_usable(&home);

    // Later, the same dialog fetches only the rest of it.
    hub.fault(PICTURE, None);
    hub.take_fetched();
    let offer = ask(&hub, &home, "Q4_K_M").await;
    let kept = fs::metadata(home.target().join(format!("{PICTURE}.part")));
    let kept = kept.unwrap().len();
    assert!(kept > 0);
    assert_eq!((offer.model_bytes, offer.installed), (0, true));
    assert_eq!(offer.files[0].bytes_left, picture().len() as u64 - kept);
    accept(&hub, &home, "Q4_K_M").await.unwrap();
    assert_eq!(hub.take_fetched(), [format!("{PICTURE} bytes={kept}-")]);
    assert_eq!(read(&home, PICTURE), picture());
    assert_eq!(paired(&home, MODEL), Some(at(&home, PICTURE)));
}

/// One that was begun is preselected before a likelier one.
#[tokio::test]
async fn a_picture_file_that_was_begun_is_preselected() {
    let (f32, pictures) = ("mmproj-F32.gguf", [PICTURE, "mmproj-F32.gguf"]);
    let (hub, home) = (hub_with(&pictures).await, Home::new("pic-begun"));
    // Its name fits, which a file that names no model does not say.
    let offer = ask(&hub, &home, "Q4_K_M").await;
    assert_eq!(offer.chosen.as_deref(), Some(PICTURE));
    hub.fault(f32, Fault::Cut(3000));
    let choice = take(&offer, Some(f32));
    let sink = RecordingSink::default();
    let cut = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
    cut.unwrap_err();
    let offer = ask(&hub, &home, "Q4_K_M").await;
    assert_eq!(offer.chosen.as_deref(), Some(f32));

    // One that is whole goes before one that was begun, likelier or not.
    hub.fault(f32, None);
    accept(&hub, &home, "Q4_K_M").await.unwrap();
    hub.fault(PICTURE, Fault::Cut(3000));
    let choice = take(&ask(&hub, &home, "Q4_K_M").await, Some(PICTURE));
    let cut = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
    cut.unwrap_err();
    let offer = ask(&hub, &home, "Q4_K_M").await;
    assert_eq!(offer.files[0].path, PICTURE);
    assert!(offer.files[0].bytes_left < offer.files[0].size_bytes);
    assert_eq!(offer.chosen.as_deref(), Some(f32));
}

#[tokio::test]
async fn a_picture_file_with_wrong_content_is_discarded_and_the_model_stays() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-flip"));
    hub.fault(PICTURE, Fault::Flip(3000));
    let error = error_json(accept(&hub, &home, "Q4_K_M").await.unwrap_err());
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("does not match what Hugging Face lists"));
    assert!(
        message.starts_with("The model is ready to use. Missing: "),
        "{message}"
    );
    assert!(error["details"]["expected"].is_string());
    assert!(!exists(&home, PICTURE) && !exists(&home, &format!("{PICTURE}.part")));
    assert_model_is_usable(&home);
}

#[tokio::test]
async fn a_cancelled_picture_file_leaves_the_model_usable_and_says_what_is_missing() {
    static DOWNLOADS_HERE: Mutex<Option<ActiveDownload>> = Mutex::new(None);
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-cancel"));
    // It stalls after a first part, so only the cancel ends it.
    hub.fault(PICTURE, Fault::Stall(3000));
    let offer = ask(&hub, &home, "Q4_K_M").await;
    let sink = Arc::new(RecordingSink::default());
    let source = Source {
        hub: &hub.origin,
        token: || Ok(None),
        whole_folder: false,
        available: |_| Ok(u64::MAX / 2),
        downloads: &DOWNLOADS_HERE,
    };
    let request = DownloadRequest {
        repo_id: REPO.into(),
        quant: Some("Q4_K_M".into()),
        confirm_all: None,
        request_id: Some("r1".into()),
        plan: None,
        picture: Some(take(&offer, Some(PICTURE))),
    };
    let part = home.target().join(format!("{PICTURE}.part"));
    let stop = async {
        while fs::metadata(&part).map_or(0, |meta| meta.len()) < 3000 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        request_cancel(&DOWNLOADS_HERE, Some("r1"));
    };
    let run = download_from(&source, home.state.clone(), sink.clone(), request);
    let both = async { tokio::join!(run, stop) };
    let (outcome, ()) = tokio::time::timeout(Duration::from_secs(20), both)
        .await
        .unwrap();
    let said = "The model is ready to use. Missing: its picture file mmproj-F16.gguf.";
    match outcome {
        Ok(DownloadOutcome::Cancelled { note: Some(note) }) => assert_eq!(note, said),
        other => panic!("{other:?}"),
    }
    match sink.take().last() {
        Some(IonEvent::DownloadCancelled(sent)) => assert_eq!(sent.note.as_deref(), Some(said)),
        other => panic!("{other:?}"),
    }
    assert_model_is_usable(&home);
}

#[tokio::test]
async fn only_the_picture_file_can_be_fetched_for_an_older_model() {
    let (hub, home) = (hub_with(&[]).await, Home::new("pic-only"));
    let sink = RecordingSink::default();
    let first = download(&hub, &home, &sink, "Q4_K_M", None).await;
    first.unwrap();
    let old = read(&home, MODEL);
    hub.move_main(&"c".repeat(40));
    let new = [model(WIDTH), vec![0; 32]].concat();
    put_stored(&hub, MODEL, &new);
    put_stored(&hub, PICTURE, &picture());
    hub.take_fetched();
    let offer = ask(&hub, &home, "Q4_K_M").await;
    assert_eq!(
        (offer.model_bytes, offer.installed),
        (new.len() as u64, true)
    );
    // Nothing at all is no choice of the picture file alone.
    let nothing = PictureChoice::Reviewed {
        path: None,
        only: true,
        plan_id: offer.plan_id.clone(),
    };
    let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&nothing)).await;
    assert!(offered(outcome.unwrap()).1);

    // Cut off, it says that the model was left alone.
    hub.fault(PICTURE, Fault::Cut(3000));
    let choice = only(&offer, PICTURE);
    let error = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
    let message = error.unwrap_err().detail();
    let start = "Your model is unchanged. Missing: its picture file mmproj-F16.gguf.";
    assert!(message.starts_with(start), "{message}");
    hub.fault(PICTURE, None);
    hub.take_fetched();
    sink.take();

    let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
    assert!(!already_present(&outcome.unwrap()));
    assert!(matches!(&hub.take_fetched()[..], [one] if one.starts_with(PICTURE)));
    match &sink.take()[0] {
        IonEvent::DownloadStarted(started) => {
            let expected = (1, picture().len() as u64);
            assert_eq!((started.total_files, started.overall_bytes_total), expected);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(read(&home, MODEL), old);
    assert_eq!(paired(&home, MODEL), Some(at(&home, PICTURE)));

    // Without `only` the same choice updates the model too.
    let choice = take(&ask(&hub, &home, "Q4_K_M").await, Some(PICTURE));
    let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
    outcome.unwrap();
    assert_eq!(hub.take_fetched(), [MODEL]);
    assert_eq!(read(&home, MODEL), new);
}

#[tokio::test]
async fn a_file_ion_did_not_download_is_never_replaced() {
    let same_size = body(picture().len(), 7);
    for (mine, state) in [
        (&b"mine"[..], PictureState::Taken),
        // Only its content can tell, which the download finds out.
        (&same_size, PictureState::InPlace),
    ] {
        let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-taken"));
        installed(&home, &[(PICTURE, mine)], None);
        let offer = ask(&hub, &home, "Q4_K_M").await;
        assert_eq!(states(&offer), [(PICTURE, state)]);
        let chosen = (state == PictureState::InPlace).then_some(PICTURE);
        assert_eq!(offer.chosen.as_deref(), chosen);
        let sink = RecordingSink::default();
        let choice = take(&offer, Some(PICTURE));
        let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
        let error = error_json(outcome.unwrap_err());
        assert_eq!(error["code"], "conflict");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.starts_with(
                "The model is ready to use. mmproj-F16.gguf in the model's folder is not the file Hugging Face lists"
            ),
            "{message}"
        );
        // Found out before anything of it is fetched.
        assert_eq!(hub.take_fetched(), [MODEL, "README.md"]);
        assert_eq!(read(&home, PICTURE), mine);
        assert_eq!(read(&home, MODEL), model(WIDTH));
        let names: Vec<String> = tree(&home).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, [MANIFEST, MODEL, "README.md", PICTURE]);
    }
}

/// Who fetched it by hand before has it already: nothing to download.
#[tokio::test]
async fn the_right_file_put_there_by_hand_is_taken_as_it_is() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-byhand"));
    installed(&home, &[(PICTURE, &picture())], None);
    let offer = ask(&hub, &home, "Q4_K_M").await;
    assert_eq!(states(&offer), [(PICTURE, PictureState::InPlace)]);
    let outcome = accept(&hub, &home, "Q4_K_M").await.unwrap();
    match outcome {
        DownloadOutcome::Finished {
            picture_file: Some(file),
            note: None,
            ..
        } => assert_eq!(file, PICTURE),
        other => panic!("{other:?}"),
    }
    assert_eq!(hub.take_fetched(), [MODEL, "README.md"]);
    assert_eq!(read(&home, PICTURE), picture());
    assert_eq!(paired(&home, MODEL), Some(at(&home, PICTURE)));
}

/// Runs `act` when the picture file's transfer is reported.
struct AtPicture<F: Fn()>(F);

impl<F: Fn() + Send + Sync> EventSink for AtPicture<F> {
    fn emit(&self, event: IonEvent) {
        if matches!(event, IonEvent::DownloadProgress(p) if p.current_file == PICTURE) {
            (self.0)();
        }
    }
}

#[tokio::test]
async fn a_file_put_there_while_the_picture_file_comes_in_stays() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-race"));
    let offer = ask(&hub, &home, "Q4_K_M").await;
    let path = home.target().join(PICTURE);
    let sink = AtPicture(|| fs::write(&path, b"mine").unwrap());
    let choice = take(&offer, Some(PICTURE));
    let outcome = download(&hub, &home, &sink, "Q4_K_M", Some(&choice)).await;
    assert_eq!(error_json(outcome.unwrap_err())["code"], "conflict");
    assert_eq!(read(&home, PICTURE), b"mine");
    let names = tree(&home).into_iter().map(|(name, _)| name);
    assert!(!names.into_iter().any(|name| name.contains("before-update")));
}

#[tokio::test]
async fn an_older_picture_file_ion_downloaded_is_updated() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-older"));
    accept(&hub, &home, "Q4_K_M").await.unwrap();
    hub.move_main(&"c".repeat(40));
    let new = [picture(), vec![0; 32]].concat();
    put_stored(&hub, PICTURE, &new);
    let offer = ask(&hub, &home, "Q4_K_M").await;
    assert_eq!(states(&offer), [(PICTURE, PictureState::Older)]);
    assert_eq!(offer.chosen.as_deref(), Some(PICTURE));

    // Cut off, the older one is still there, and that is what is said.
    hub.fault(PICTURE, Fault::Cut(3000));
    let message = accept(&hub, &home, "Q4_K_M").await.unwrap_err().detail();
    assert!(
        message.contains("Not updated, the older one stays: its picture file mmproj-F16.gguf."),
        "{message}"
    );
    assert_eq!(read(&home, PICTURE), picture());
    hub.fault(PICTURE, None);
    accept(&hub, &home, "Q4_K_M").await.unwrap();
    assert_eq!(read(&home, PICTURE), new);
    assert!(!exists(&home, &format!("{PICTURE}.before-update")));

    // Changed by somebody since, it is theirs.
    hub.move_main(&"d".repeat(40));
    put_stored(&hub, PICTURE, &picture());
    let theirs = body(new.len(), 9);
    fs::write(home.target().join(PICTURE), &theirs).unwrap();
    let past = std::time::SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options()
        .write(true)
        .open(home.target().join(PICTURE));
    file.unwrap().set_modified(past).unwrap();
    let error = accept(&hub, &home, "Q4_K_M").await.unwrap_err();
    assert_eq!(error_json(error)["code"], "conflict");
    assert_eq!(read(&home, PICTURE), theirs);
}

/// `X.mmproj-Q8_0.gguf`, as many repositories name it, carries a quant's tag.
#[tokio::test]
async fn a_picture_file_with_the_quants_tag_is_offered_and_not_taken_for_a_weight() {
    let tagged = "Model.mmproj-Q8_0.gguf";
    let half = "Model.mmproj-f16.gguf";
    let (hub, home) = (hub_with(&[half, tagged]).await, Home::new("pic-tagged"));
    let offer = ask(&hub, &home, "Q8_0").await;
    let state = PictureState::New;
    assert_eq!(states(&offer), [(tagged, state), (half, state)]);
    let sink = RecordingSink::default();
    let choice = take(&offer, Some(half));
    let outcome = download(&hub, &home, &sink, "Q8_0", Some(&choice)).await;
    outcome.unwrap();
    assert_eq!(hub.take_fetched(), [OTHER, "README.md", half]);
    assert_eq!(paired(&home, OTHER), Some(at(&home, half)));
    // Alone with the tag it is no model, and nothing is fetched as one.
    hub.remove(OTHER);
    let outcome = download(&hub, &home, &sink, "Q8_0", Some(&PictureChoice::Ask)).await;
    let error = outcome.unwrap_err().to_string();
    assert!(error.contains("Only picture files match Q8_0"), "{error}");
    assert!(hub.take_fetched().is_empty());
}

/// The name and state of each row of the model list.
#[cfg(not(target_os = "macos"))]
fn rows(home: &Home) -> Vec<(String, Option<String>)> {
    let models = list_models_sync(&home.state.data_root).unwrap();
    let mut rows: Vec<_> = models
        .into_iter()
        .map(|entry| (entry.model.name, entry.incomplete))
        .collect();
    rows.sort();
    rows
}

/// Half of the names have the model's first. The file is no model there
/// either: nothing to start, and called what it is while it is not whole.
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn a_picture_file_named_after_its_model_is_not_listed_as_a_model() {
    for name in ["Model.mmproj-f16.gguf", "Model-mmproj-F16.gguf"] {
        let (hub, home) = (hub_with(&[name]).await, Home::new("pic-row"));
        let model = ("Model-Q4_K_M".to_string(), None);
        hub.fault(name, Fault::Cut(3000));
        accept(&hub, &home, "Q4_K_M").await.unwrap_err();
        let stem = name.strip_suffix(".gguf").unwrap().to_string();
        let cut = Some("vision projector, download cut off".to_string());
        assert_eq!(rows(&home), [model.clone(), (stem, cut)]);
        hub.fault(name, None);
        accept(&hub, &home, "Q4_K_M").await.unwrap();
        assert_eq!(rows(&home), [model]);
        assert_eq!(paired(&home, MODEL), Some(at(&home, name)));
    }
}

/// The folders repositories use: where the file lands, ion finds it.
#[tokio::test]
async fn an_offered_picture_file_is_paired_wherever_the_repository_keeps_it() {
    for (weights, picture_path) in [
        ("Q4_K_M/Big-Q4_K_M.gguf", "mmproj-F16.gguf"),
        ("Big-Q4_K_M.gguf", "mmproj/Big.mmproj.F16.gguf"),
        ("Q4_K_M/Big-Q4_K_M.gguf", "vision/mmproj-Big-F16.gguf"),
        ("new/gguf/Big-Q4_K_M.gguf", "mmproj-Big-BF16.gguf"),
    ] {
        let (hub, home) = (Hub::start().await, Home::new("pic-layout"));
        put_stored(&hub, weights, &model(WIDTH));
        put_stored(&hub, picture_path, &picture());
        let outcome = accept(&hub, &home, "Q4_K_M").await.unwrap();
        assert!(!already_present(&outcome));
        let name = weights.rsplit('/').next().unwrap();
        let guess = paired(&home, name);
        assert_eq!(guess, Some(at(&home, picture_path)), "{picture_path}");
    }
}

/// A disk without room for the model's new version may have room for the
/// picture file alone.
#[tokio::test]
async fn the_offer_for_an_installed_model_needs_no_room_for_its_update() {
    let (hub, home) = (hub_with(&[]).await, Home::new("pic-tight"));
    let sink = RecordingSink::default();
    let first = download(&hub, &home, &sink, "Q4_K_M", None).await;
    first.unwrap();
    hub.move_main(&"c".repeat(40));
    put_stored(&hub, MODEL, &body(4 * picture().len(), 3));
    put_stored(&hub, PICTURE, &picture());
    let room: fn(&Path) -> IonResult<u64> = |_| Ok(DISK_HEADROOM + picture().len() as u64);
    let run = async |choice: &PictureChoice| {
        let env = Env {
            available: room,
            picture: Some(choice),
            ..home.env(&hub)
        };
        let cancel = Arc::new(AtomicBool::new(false));
        do_download(&env, &sink, REPO, Some("Q4_K_M"), None, None, &cancel).await
    };
    let (offer, _) = offered(run(&PictureChoice::Ask).await.unwrap());
    assert!(offer.installed && offer.model_bytes > 0);
    let both = run(&take(&offer, Some(PICTURE))).await;
    let refusal = both.unwrap_err().detail();
    assert!(refusal.starts_with("Not enough disk space"), "{refusal}");
    run(&only(&offer, PICTURE)).await.unwrap();
    assert_eq!(read(&home, PICTURE), picture());
}

#[tokio::test]
async fn the_picture_file_needs_room_too() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-room"));
    let offer = ask(&hub, &home, "Q4_K_M").await;
    let room = |_: &Path| {
        let both = model(WIDTH).len() + 5 + picture().len();
        Ok(DISK_HEADROOM + both as u64 - 1)
    };
    for (path, fits) in [(Some(PICTURE), false), (None, true)] {
        let choice = take(&offer, path);
        let env = Env {
            available: room,
            picture: Some(&choice),
            ..home.env(&hub)
        };
        let (sink, cancel) = (RecordingSink::default(), Arc::new(AtomicBool::new(false)));
        let outcome = do_download(&env, &sink, REPO, Some("Q4_K_M"), None, None, &cancel).await;
        assert_eq!(outcome.is_ok(), fits, "{outcome:?}");
        assert_eq!(home.target().exists(), fits);
    }
}

/// Another file of its name and size looks like the picture file until it is
/// read. It stays, so the model needs no room for the picture file.
#[tokio::test]
async fn a_file_of_the_users_takes_no_room_from_the_model() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-taken-tight"));
    let mine = body(picture().len(), 7);
    installed(&home, &[(PICTURE, &mine)], None);
    let offer = ask(&hub, &home, "Q4_K_M").await;
    let sink = RecordingSink::default();
    let run = async |available: fn(&Path) -> IonResult<u64>| {
        let choice = take(&offer, Some(PICTURE));
        let env = Env {
            available,
            picture: Some(&choice),
            ..home.env(&hub)
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = do_download(&env, &sink, REPO, Some("Q4_K_M"), None, None, &cancel).await;
        outcome.unwrap_err().detail()
    };
    let refusal = run(|_| Ok(DISK_HEADROOM + model(WIDTH).len() as u64 + 4)).await;
    assert!(refusal.starts_with("Not enough disk space"), "{refusal}");
    assert!(!exists(&home, MODEL));

    let refusal = run(|_| Ok(DISK_HEADROOM + model(WIDTH).len() as u64 + 5)).await;
    let start = "The model is ready to use. mmproj-F16.gguf in the model's folder is not the file";
    assert!(refusal.starts_with(start), "{refusal}");
    assert_eq!(hub.take_fetched(), [MODEL, "README.md"]);
    assert_eq!(read(&home, MODEL), model(WIDTH));
    assert_eq!(read(&home, PICTURE), mine);
}

/// One ion downloaded, of the new version's size and with another time since,
/// is only told by its content. It is replaced, which needs its room.
#[tokio::test]
async fn an_older_picture_file_of_the_same_size_needs_room_for_its_update() {
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-older-tight"));
    accept(&hub, &home, "Q4_K_M").await.unwrap();
    hub.move_main(&"c".repeat(40));
    let mut new = picture();
    *new.last_mut().unwrap() ^= 1;
    put_stored(&hub, PICTURE, &new);
    let past = std::time::SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options().write(true).open(at(&home, PICTURE));
    file.unwrap().set_modified(past).unwrap();
    let offer = ask(&hub, &home, "Q4_K_M").await;
    assert_eq!(states(&offer), [(PICTURE, PictureState::InPlace)]);
    let choice = take(&offer, Some(PICTURE));
    let run = async |available: fn(&Path) -> IonResult<u64>| {
        let env = Env {
            available,
            picture: Some(&choice),
            ..home.env(&hub)
        };
        let (sink, cancel) = (RecordingSink::default(), Arc::new(AtomicBool::new(false)));
        do_download(&env, &sink, REPO, Some("Q4_K_M"), None, None, &cancel).await
    };
    let room = |_: &Path| Ok(DISK_HEADROOM + picture().len() as u64 - 1);
    let refusal = run(room).await.unwrap_err().detail();
    assert!(refusal.starts_with("Not enough disk space"), "{refusal}");
    run(|_| Ok(DISK_HEADROOM + picture().len() as u64))
        .await
        .unwrap();
    assert_eq!(read(&home, PICTURE), new);
}

/// What a download records is what the delete of the last model asks for, and
/// a tick there leaves nothing of the download.
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn a_downloaded_picture_file_is_offered_with_the_delete_of_the_last_model() {
    use super::delete_plan::{apply_reviewed, plan, Also};
    for name in [PICTURE, "vision/Model.mmproj-f16.gguf"] {
        let (hub, home) = (hub_with(&[name]).await, Home::new("pic-delete"));
        accept(&hub, &home, "Q4_K_M").await.unwrap();
        download(&hub, &home, &RecordingSink::default(), "Q8_0", None)
            .await
            .unwrap();
        let dir = models_dir(&home.state.data_root).unwrap();
        let row = |model: &str| {
            let listed = ActiveEngine::discover_all(&dir).unwrap();
            let row = listed.iter().find(|row| row.path.ends_with(model));
            plan(&dir, &row.unwrap().path, &listed).unwrap()
        };
        let one = row(OTHER);
        assert_eq!(one.plan.picture, None);
        apply_reviewed(&one, Also::default()).unwrap();
        // Kept at first, it is offered again with a model downloaded later.
        apply_reviewed(&row(MODEL), Also::default()).unwrap();
        assert!(exists(&home, name));
        download(&hub, &home, &RecordingSink::default(), "Q4_K_M", None)
            .await
            .unwrap();
        let last = row(MODEL);
        let offer = last.plan.picture.as_ref().unwrap();
        assert!(offer.files[0].path.ends_with(name));
        assert_eq!(offer.along.len(), 1);
        let also = Also {
            optional: false,
            picture: true,
        };
        apply_reviewed(&last, also).unwrap();
        assert!(!home.target().exists());
    }
}

/// The user's own model under the repository's name leaves its name to the
/// download and stays: the picture file is for it too once it is taken back.
/// macOS lists MLX folders only, so there no GGUF model is deleted.
#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn a_model_the_download_set_aside_keeps_the_picture_file() {
    use super::delete_plan::{apply_reviewed, plan, Also};
    let (hub, home) = (hub_with(&[PICTURE]).await, Home::new("pic-aside"));
    let mine = [model(WIDTH), b"mine".to_vec()].concat();
    installed(&home, &[(MODEL, &mine)], None);
    accept(&hub, &home, "Q4_K_M").await.unwrap();
    let aside = format!("{MODEL}.before-update");
    assert_eq!(read(&home, &aside), mine);

    let dir = models_dir(&home.state.data_root).unwrap();
    let listed = ActiveEngine::discover_all(&dir).unwrap();
    let row = listed.iter().find(|row| row.path.ends_with(MODEL));
    let last = plan(&dir, &row.unwrap().path, &listed).unwrap();
    assert_eq!(last.plan.picture, None);
    let kept = |name: &str| last.plan.keep.iter().any(|file| file.path.ends_with(name));
    assert!(kept(&aside) && kept(PICTURE));
    apply_reviewed(&last, Also::default()).unwrap();
    assert!(!exists(&home, MODEL));
    fs::rename(home.target().join(&aside), home.target().join(MODEL)).unwrap();
    assert_eq!(paired(&home, MODEL), Some(at(&home, PICTURE)));
}
