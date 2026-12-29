//! Whole downloads against the stub Hub.

use std::fs;

use super::stub_hub::{self, Fault, Home, Hub, REPO};
use super::*;
use crate::events::RecordingSink;

const MODEL: &str = "Model-Q4_K_M.gguf";

/// Bytes that differ from place to place, so a wrong offset shows.
pub(super) fn body(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i % 251) as u8 ^ (i / 251) as u8 ^ seed)
        .collect()
}

pub(super) fn already_present(outcome: &DownloadOutcome) -> bool {
    match outcome {
        DownloadOutcome::Finished {
            already_present, ..
        } => *already_present,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_quant_downloads_and_a_second_run_finds_it_present() {
    let (hub, home) = (Hub::start().await, Home::new("dl-basic"));
    let weights = body(300_000, 1);
    hub.put(MODEL, &weights);
    hub.put("README.md", b"about");
    hub.put("Model-Q8_0.gguf", b"another quant");
    let sink = RecordingSink::default();
    assert!(!already_present(&home.download(&hub, &sink).await.unwrap()));
    assert_eq!(fs::read(home.target().join(MODEL)).unwrap(), weights);
    assert_eq!(fs::read(home.target().join("README.md")).unwrap(), b"about");
    assert!(!home.target().join("Model-Q8_0.gguf").exists());
    let names: Vec<_> = sink.take().iter().map(|event| event.name()).collect();
    assert_eq!(names.first(), Some(&"download://started"));
    assert_eq!(names.last(), Some(&"download://finished"));

    hub.take_fetched();
    assert!(already_present(&home.download(&hub, &sink).await.unwrap()));
    assert!(hub.take_fetched().is_empty());
}

#[tokio::test]
async fn a_cut_connection_resumes_by_range() {
    let (hub, home) = (Hub::start().await, Home::new("dl-cut"));
    let weights = body(300_000, 1);
    hub.put(MODEL, &weights);
    hub.fault(MODEL, Fault::Cut(120_000));
    let sink = RecordingSink::default();
    let error = home.download(&hub, &sink).await.unwrap_err();
    assert!(error.detail().contains("interrupted"), "{error}");
    let part = home.target().join(format!("{MODEL}.part"));
    let kept = fs::read(&part).unwrap();
    assert!(!kept.is_empty() && weights.starts_with(&kept));
    assert!(!home.target().join(MODEL).exists());

    hub.fault(MODEL, None);
    hub.take_fetched();
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(
        hub.take_fetched(),
        [format!("{MODEL} bytes={}-", kept.len())]
    );
    assert_eq!(fs::read(home.target().join(MODEL)).unwrap(), weights);
    assert!(!part.exists());
}

/// Every file and folder below the model folder, with the files' bytes.
pub(super) fn tree(home: &Home) -> Vec<(String, Option<Vec<u8>>)> {
    fn walk(base: &Path, dir: &Path, found: &mut Vec<(String, Option<Vec<u8>>)>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let rel = path.strip_prefix(base).unwrap().to_string_lossy();
            found.push((rel.replace('\\', "/"), fs::read(&path).ok()));
            if path.is_dir() {
                walk(base, &path, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(&home.target(), &home.target(), &mut found);
    found.sort();
    found
}

#[tokio::test]
async fn a_manifest_that_cannot_be_read_stops_the_download() {
    let (hub, home) = (Hub::start().await, Home::new("dl-manifest"));
    hub.put(MODEL, &body(1000, 1));
    fs::create_dir_all(home.target().join(MANIFEST)).unwrap();
    let before = tree(&home);
    let result = home.download(&hub, &RecordingSink::default()).await;
    result.unwrap_err();
    assert_eq!(tree(&home), before);
    assert!(hub.take_fetched().is_empty());
}

/// The tree fields of a file in large storage: the hash of its content, and
/// as oid that of the pointer git holds.
pub(super) fn stored(body: &[u8]) -> serde_json::Value {
    let mut hasher = verify::Hasher::new();
    hasher.update(body);
    let any = verify::Digest::Sha256(String::new());
    let content = hasher.finish();
    let sha256 = content.like(&any);
    let pointer = format!(
        "version https://git-lfs.github.com/spec/v1\noid sha256:{sha256}\nsize {}\n",
        body.len()
    );
    serde_json::json!({ "oid": verify::blob_id(pointer.as_bytes()), "lfs": { "oid": sha256 } })
}

pub(super) fn put_stored(hub: &Hub, path: &str, body: &[u8]) {
    hub.put_listed(path, body, stored(body));
}

/// Runs `act` once the download has planned its files.
pub(super) struct OnStart<F: Fn()>(pub F);

impl<F: Fn() + Send + Sync> EventSink for OnStart<F> {
    fn emit(&self, event: IonEvent) {
        if matches!(event, IonEvent::DownloadStarted(_)) {
            self.0();
        }
    }
}

pub(super) fn read(home: &Home, name: &str) -> Vec<u8> {
    fs::read(home.target().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

pub(super) fn exists(home: &Home, name: &str) -> bool {
    home.target().join(name).exists()
}

pub(super) fn manifest(home: &Home) -> Manifest {
    match Manifest::load(&home.target()).unwrap() {
        Loaded::Found(manifest) => manifest,
        other => panic!("{other:?}"),
    }
}

/// Write `files` into the model folder as an earlier download left them.
pub(super) fn installed(home: &Home, files: &[(&str, &[u8])], manifest: Option<&str>) {
    fs::create_dir_all(home.target()).unwrap();
    for (name, body) in files {
        fs::write(home.target().join(name), body).unwrap();
    }
    if let Some(manifest) = manifest {
        fs::write(home.target().join(MANIFEST), manifest).unwrap();
    }
}

pub(super) fn error_json(error: IonError) -> serde_json::Value {
    serde_json::to_value(error).unwrap()["error"].take()
}

pub(super) fn note(outcome: &DownloadOutcome) -> Option<&str> {
    match outcome {
        DownloadOutcome::Finished { note, .. } => note.as_deref(),
        other => panic!("{other:?}"),
    }
}

/// How many files the events since the last call say were hashed.
pub(super) fn hashed(sink: &RecordingSink) -> usize {
    let started = |event: &IonEvent| matches!(event, IonEvent::DownloadProgress(p) if p.current_file.starts_with("checking ") && p.current_file.ends_with("(0%)"));
    sink.take().iter().filter(|event| started(event)).count()
}

#[tokio::test]
async fn old_bytes_of_the_same_length_are_never_taken_for_the_new_version() {
    let (old, new) = (body(50_000, 1), body(50_000, 2));
    let oid = stored(&new)["oid"].as_str().unwrap().to_string();
    let recorded = serde_json::json!({ "files": { MODEL: oid } }).to_string();
    for record in [None, Some("{ not json"), Some(recorded.as_str())] {
        let (hub, home) = (Hub::start().await, Home::new("dl-same-length"));
        put_stored(&hub, MODEL, &new);
        installed(&home, &[(MODEL, &old)], record);
        // Not even a failing download may count or lose the old file.
        hub.fault(MODEL, Fault::Cut(20_000));
        let sink = RecordingSink::default();
        home.download(&hub, &sink).await.unwrap_err();
        assert_eq!(read(&home, MODEL), old, "{record:?}");
        assert!(!manifest(&home).checked.contains_key(MODEL), "{record:?}");

        hub.fault(MODEL, None);
        let outcome = home.download(&hub, &sink).await.unwrap();
        assert!(!already_present(&outcome), "{record:?}");
        assert_eq!(read(&home, MODEL), new, "{record:?}");
        let kept = format!("{MODEL}.before-update");
        assert_eq!(read(&home, &kept), old, "{record:?}");
        assert_eq!(
            note(&outcome),
            Some(format!("ion kept files it could not confirm as its own download: {kept} (50 KB). They are in the model folder. The new version does not use them: copy any changes you need into the new files, or delete them.").as_str())
        );
        assert_eq!(manifest(&home).commit, Some("a".repeat(40)));
    }
}

#[tokio::test]
async fn a_file_from_an_earlier_version_of_ion_is_credited_by_its_content() {
    let (hub, home) = (Hub::start().await, Home::new("dl-adopt"));
    let weights = body(50_000, 1);
    put_stored(&hub, MODEL, &weights);
    installed(&home, &[(MODEL, &weights)], None);
    let sink = RecordingSink::default();
    let outcome = home.download(&hub, &sink).await.unwrap();
    assert!(already_present(&outcome) && note(&outcome).is_none());
    assert!(hub.take_fetched().is_empty());
    assert_eq!(hashed(&sink), 1);
    // The second run neither fetches nor hashes.
    assert!(already_present(&home.download(&hub, &sink).await.unwrap()));
    assert!(hub.take_fetched().is_empty());
    assert_eq!(hashed(&sink), 0);
}

#[tokio::test]
async fn a_proven_old_file_is_replaced_and_leaves_nothing_behind() {
    let (hub, home) = (Hub::start().await, Home::new("dl-replace"));
    let (old, new) = (body(50_000, 1), body(60_000, 2));
    // As 0.2.0 recorded it: the oid alone.
    let recorded = serde_json::json!({ "files": { MODEL: stored(&old)["oid"] } });
    installed(&home, &[(MODEL, &old)], Some(&recorded.to_string()));
    put_stored(&hub, MODEL, &new);
    let outcome = home.download(&hub, &RecordingSink::default()).await;
    assert_eq!(note(&outcome.unwrap()), None);
    assert_eq!(read(&home, MODEL), new);
    let names: Vec<_> = tree(&home).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [MANIFEST, MODEL]);
}

#[tokio::test]
async fn an_edited_small_file_stays_while_the_repo_keeps_its_version() {
    let (hub, home) = (Hub::start().await, Home::new("dl-edit"));
    put_stored(&hub, MODEL, &body(1000, 1));
    hub.put("README.md", b"about");
    let sink = RecordingSink::default();
    home.download(&hub, &sink).await.unwrap();
    fs::write(home.target().join("README.md"), b"my own notes").unwrap();
    let outcome = home.download(&hub, &sink).await.unwrap();
    assert!(already_present(&outcome));
    assert_eq!(read(&home, "README.md"), b"my own notes");
    // One of the same length needs reading to tell.
    let readme = home.target().join("README.md");
    fs::write(&readme, b"ABOUT").unwrap();
    let file = fs::File::options().write(true).open(&readme).unwrap();
    let earlier = std::time::SystemTime::now() - Duration::from_secs(60);
    file.set_modified(earlier).unwrap();
    drop(file);
    let outcome = home.download(&hub, &sink).await.unwrap();
    assert!(already_present(&outcome));
    assert_eq!(read(&home, "README.md"), b"ABOUT");
    // The repo's own change replaces it, and the edit is kept.
    hub.put("README.md", b"about version 2");
    let outcome = home.download(&hub, &sink).await.unwrap();
    assert!(note(&outcome).unwrap().contains("README.md.before-update"));
    assert_eq!(read(&home, "README.md"), b"about version 2");
    assert_eq!(read(&home, "README.md.before-update"), b"ABOUT");
}

#[tokio::test]
async fn a_file_that_vanishes_or_changes_during_the_download_is_not_credited() {
    let other = "Other-Q4_K_M.gguf";
    for vanish in [true, false] {
        let (hub, home) = (Hub::start().await, Home::new("dl-vanish"));
        put_stored(&hub, MODEL, &body(50_000, 1));
        put_stored(&hub, other, &body(50_000, 2));
        hub.fault(other, Fault::Cut(20_000));
        let sink = RecordingSink::default();
        home.download(&hub, &sink).await.unwrap_err();
        let before = (manifest(&home), read(&home, &format!("{other}.part")));

        hub.fault(other, None);
        let model = home.target().join(MODEL);
        let act = OnStart(|| {
            if vanish {
                fs::remove_file(&model).unwrap();
            } else {
                fs::write(&model, b"something else").unwrap();
            }
        });
        let error = error_json(home.download(&hub, &act).await.unwrap_err());
        assert_eq!(error["code"], "conflict");
        assert_eq!(
            error["message"],
            format!("{MODEL} changed after ion checked it. Start the download again.")
        );
        let after = (manifest(&home), read(&home, &format!("{other}.part")));
        assert_eq!(before, after);
    }
}

#[tokio::test]
async fn wrong_bytes_are_discarded_and_both_hashes_reported() {
    let (hub, home) = (Hub::start().await, Home::new("dl-digest"));
    let (old, new) = (body(50_000, 1), body(60_000, 2));
    let sink = RecordingSink::default();
    put_stored(&hub, MODEL, &old);
    home.download(&hub, &sink).await.unwrap();
    put_stored(&hub, MODEL, &new);
    let part = format!("{MODEL}.part");

    let check = |error: IonError| {
        let error = error_json(error);
        assert_eq!(error["code"], "upstream.unavailable");
        assert_eq!(error["retryable"], true);
        assert_eq!(error["message"], format!("{MODEL} does not match what Hugging Face lists, so ion discarded it. Start the download again."));
        assert_eq!(error["details"]["expected"], stored(&new)["lfs"]["oid"]);
        let actual = error["details"]["actual"].as_str().unwrap();
        assert!(actual.len() == 64 && error["details"]["expected"] != actual);
        assert_eq!(read(&home, MODEL), old);
        assert!(!exists(&home, &part));
        assert!(!manifest(&home).files.contains_key(&part));
    };
    // One byte changed on the way.
    hub.fault(MODEL, Fault::Flip(30_000));
    check(home.download(&hub, &sink).await.unwrap_err());

    // One byte changed in what an earlier run had fetched.
    hub.fault(MODEL, Fault::Cut(40_000));
    home.download(&hub, &sink).await.unwrap_err();
    let mut kept = read(&home, &part);
    kept[10] ^= 1;
    fs::write(home.target().join(&part), &kept).unwrap();
    hub.fault(MODEL, None);
    check(home.download(&hub, &sink).await.unwrap_err());

    home.download(&hub, &sink).await.unwrap();
    assert_eq!(read(&home, MODEL), new);
}

#[tokio::test]
async fn without_a_listed_hash_only_a_part_ion_stopped_itself_resumes() {
    let (hub, home) = (Hub::start().await, Home::new("dl-no-hash"));
    let weights = body(50_000, 1);
    let listing = serde_json::json!({ "oid": "o1", "xetHash": "x" });
    hub.put_listed(MODEL, &weights, listing);
    hub.fault(MODEL, Fault::Cut(20_000));
    let sink = RecordingSink::default();
    home.download(&hub, &sink).await.unwrap_err();
    hub.take_fetched();
    home.download(&hub, &sink).await.unwrap_err();
    assert_eq!(hub.take_fetched(), [format!("{MODEL} bytes=20000-")]);

    // As after a power loss: nothing says that ion wrote these bytes.
    let mut unknown = manifest(&home);
    unknown.checked.clear();
    unknown.save(&home.target()).unwrap();
    hub.fault(MODEL, None);
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(hub.take_fetched(), [MODEL]);
    assert_eq!(read(&home, MODEL), weights);
}

/// Cancel a running download of `home` once `name` has `len` bytes, after a
/// call of `look`.
pub(super) async fn cancel_at(
    home: &Home,
    env: &Env<'_>,
    quant: Option<&str>,
    name: &str,
    len: u64,
    look: impl FnOnce(),
) {
    let cancel = Arc::new(AtomicBool::new(false));
    let path = home.target().join(name);
    let sink = RecordingSink::default();
    let stop = async {
        while fs::metadata(&path).map_or(0, |meta| meta.len()) < len {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        look();
        cancel.store(true, Ordering::Release);
    };
    let run = do_download(env, &sink, REPO, quant, None, None, &cancel);
    let both = async { tokio::join!(run, stop) };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(20), both)
        .await
        .unwrap();
    assert!(matches!(result, Err(IonError::Cancelled)));
}

#[tokio::test]
async fn a_cancel_after_the_last_byte_does_not_vouch_for_the_file() {
    let (hub, home) = (Hub::start().await, Home::new("dl-late-stop"));
    let (old, new) = (body(50_000, 1), body(60_000, 2));
    let sink = RecordingSink::default();
    put_stored(&hub, MODEL, &old);
    home.download(&hub, &sink).await.unwrap();
    put_stored(&hub, MODEL, &new);
    hub.fault(MODEL, Fault::FlipAndHold(30_000));
    let part = format!("{MODEL}.part");
    cancel_at(&home, &home.env(&hub), Some("Q4_K_M"), &part, 60_000, || ()).await;
    hub.fault(MODEL, None);
    hub.take_fetched();
    let error = error_json(home.download(&hub, &sink).await.unwrap_err());
    assert_eq!(error["details"]["expected"], stored(&new)["lfs"]["oid"]);
    assert!(hub.take_fetched().is_empty());
    assert_eq!(read(&home, MODEL), old);
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(read(&home, MODEL), new);
}

#[tokio::test]
async fn a_cancelled_download_resumes_where_it_stopped() {
    let (hub, home) = (Hub::start().await, Home::new("dl-cancel"));
    let weights = body(50_000, 1);
    let listing = serde_json::json!({ "oid": "o1", "xetHash": "x" });
    hub.put_listed(MODEL, &weights, listing);
    hub.fault(MODEL, Fault::Stall(20_000));
    let part = format!("{MODEL}.part");
    cancel_at(&home, &home.env(&hub), Some("Q4_K_M"), &part, 20_000, || ()).await;
    let sink = RecordingSink::default();
    hub.fault(MODEL, None);
    hub.take_fetched();
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(hub.take_fetched(), [format!("{MODEL} bytes=20000-")]);
    assert_eq!(read(&home, MODEL), weights);
}

#[tokio::test]
async fn a_cancel_after_the_last_file_is_in_place_changes_nothing() {
    struct Cancel(Arc<AtomicBool>);
    impl EventSink for Cancel {
        fn emit(&self, event: IonEvent) {
            if matches!(event, IonEvent::DownloadProgress(p) if p.current_file.starts_with("B-")) {
                self.0.store(true, Ordering::Release);
            }
        }
    }
    let (hub, home) = (Hub::start().await, Home::new("dl-late-cancel"));
    for name in ["A-Q4_K_M.gguf", "B-Q4_K_M.gguf", "C-Q4_K_M.gguf"] {
        put_stored(&hub, name, name.as_bytes());
    }
    home.download(&hub, &RecordingSink::default())
        .await
        .unwrap();
    put_stored(&hub, "A-Q4_K_M.gguf", b"a new version");
    let cancel = Arc::new(AtomicBool::new(false));
    let (sink, env) = (Cancel(cancel.clone()), home.env(&hub));
    let run = do_download(&env, &sink, REPO, Some("Q4_K_M"), None, None, &cancel);
    assert!(!already_present(&run.await.unwrap()));
    assert_eq!(read(&home, "A-Q4_K_M.gguf"), b"a new version");
}

#[tokio::test]
async fn no_more_is_written_than_the_repo_lists() {
    let weights = body(50_000, 1);
    let part = format!("{MODEL}.part");
    let sink = RecordingSink::default();
    for declared in [true, false] {
        for resume in [false, true] {
            let what = format!("declared {declared}, resume {resume}");
            let (hub, home) = (Hub::start().await, Home::new("dl-budget"));
            put_stored(&hub, MODEL, &weights);
            if resume {
                hub.fault(MODEL, Fault::Cut(20_000));
                home.download(&hub, &sink).await.unwrap_err();
            }
            let extra = 40_000;
            hub.fault(MODEL, Fault::Oversize { extra, declared });
            sink.take();
            let error = home.download(&hub, &sink).await.unwrap_err();
            assert_eq!(error_json(error)["code"], "upstream.unavailable", "{what}");
            assert!(!exists(&home, MODEL), "{what}");
            // A declared length that differs is refused before any byte.
            let seen = progress_stays_within(&sink, 50_000, &what);
            assert!(declared || seen > 0, "{what}: progress was reported");
            let written = fs::metadata(home.target().join(&part)).map_or(0, |m| m.len());
            assert!(written <= 50_000, "{what}: {written} bytes");
            if declared {
                assert_eq!(written, if resume { 20_000 } else { 0 }, "{what}");
            }
            hub.fault(MODEL, None);
            home.download(&hub, &sink).await.unwrap();
            assert_eq!(read(&home, MODEL), weights, "{what}");
        }
    }
}

/// Checks that every progress event in `sink` stays within `size`, the one
/// file's size, and returns how many there were.
fn progress_stays_within(sink: &RecordingSink, size: u64, what: &str) -> usize {
    let mut seen = 0;
    for event in sink.take() {
        if let IonEvent::DownloadProgress(p) = event {
            assert!(p.bytes_done <= p.bytes_total, "{what}: {p:?}");
            assert!(p.overall_bytes_done <= size, "{what}: {p:?}");
            seen += 1;
        }
    }
    seen
}

/// A server that answers a resume's Range with the whole file and more is
/// held to the file's size.
#[tokio::test]
async fn an_oversized_whole_file_in_reply_to_a_range_stops_at_the_file_size() {
    let (hub, home) = (Hub::start().await, Home::new("dl-no-range-over"));
    let weights = body(50_000, 1);
    put_stored(&hub, MODEL, &weights);
    hub.fault(MODEL, Fault::Cut(20_000));
    let sink = RecordingSink::default();
    home.download(&hub, &sink).await.unwrap_err();
    let part = home.target().join(format!("{MODEL}.part"));
    let kept = fs::metadata(&part).unwrap().len();
    hub.fault(MODEL, Fault::IgnoreRangeOversize(40_000));
    sink.take();
    hub.take_fetched();
    let error = home.download(&hub, &sink).await.unwrap_err();
    assert_eq!(
        hub.take_fetched(),
        [format!("{MODEL} bytes={kept}-")],
        "the second run resumed by Range"
    );
    assert_eq!(error_json(error)["code"], "upstream.unavailable");
    assert!(!exists(&home, MODEL));
    let written = fs::metadata(&part).map_or(0, |m| m.len());
    assert!(written <= 50_000, "{written} bytes");
    assert!(progress_stays_within(&sink, 50_000, "a whole file and more") > 0);
    hub.fault(MODEL, None);
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(read(&home, MODEL), weights);
}

#[tokio::test]
async fn a_whole_file_in_reply_to_a_range_starts_the_file_over() {
    let (hub, home) = (Hub::start().await, Home::new("dl-no-range"));
    let weights = body(50_000, 1);
    put_stored(&hub, MODEL, &weights);
    hub.fault(MODEL, Fault::Cut(20_000));
    let sink = RecordingSink::default();
    home.download(&hub, &sink).await.unwrap_err();
    hub.fault(MODEL, Fault::IgnoreRange);
    sink.take();
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(read(&home, MODEL), weights);
    for event in sink.take() {
        if let IonEvent::DownloadProgress(p) = event {
            assert!(p.overall_bytes_done <= 50_000, "{p:?}");
        }
    }
}

#[tokio::test]
async fn a_listing_in_pages_is_read_whole_or_not_at_all() {
    let (hub, home) = (Hub::start().await, Home::new("dl-pages"));
    let names = ["A-Q4_K_M.gguf", "B-Q4_K_M.gguf", "C-Q4_K_M.gguf"];
    for name in names {
        hub.put(name, name.as_bytes());
    }
    let sink = RecordingSink::default();
    hub.pages(1, Some(2));
    home.download(&hub, &sink).await.unwrap_err();
    assert!(!home.target().exists() && hub.take_fetched().is_empty());
    hub.pages(1, None);
    home.download(&hub, &sink).await.unwrap();
    for name in names {
        assert_eq!(read(&home, name), name.as_bytes());
    }
}

#[test]
fn a_link_header_names_the_next_page() {
    let next = |value: &str| {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("link", value.parse().unwrap());
        next_page(&headers)
    };
    let url = "https://hub/api?cursor=2";
    assert_eq!(next(&format!("<{url}>; rel=\"next\"")), Some(url.into()));
    let both = format!("<https://hub/first>; rel=\"first\", <{url}>; rel=\"next\"");
    assert_eq!(next(&both), Some(url.into()));
    assert_eq!(next("<https://hub/first>; rel=\"first\""), None);
    assert_eq!(next("nonsense"), None);
}

#[tokio::test]
async fn the_next_page_is_followed_on_the_same_server_only() {
    let (hub, home) = (Hub::start().await, Home::new("dl-origin"));
    let origin = stub_hub::serve_requests(move |head| {
        let body = match stub_hub::request_path(head).contains("/revision/") {
            true => format!(r#"{{"sha":"{}"}}"#, "a".repeat(40)),
            false => "[]".into(),
        };
        let link = format!("Link: <{}/api/next>; rel=\"next\"\r\n", hub.origin);
        Some(stub_hub::reply("200 OK", &link, &body))
    })
    .await;
    let elsewhere = Hub::start().await;
    let env = Env {
        hub: origin.trim_end_matches("/file"),
        ..home.env(&elsewhere)
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let sink = RecordingSink::default();
    let result = do_download(&env, &sink, REPO, Some("Q4_K_M"), None, None, &cancel).await;
    let error = result.unwrap_err();
    assert!(
        error.detail().contains("listing could not be read"),
        "{error}"
    );
}

const SHARDS: [&str; 3] = [
    "Big-Q4_K_M-00001-of-00003.gguf",
    "Big-Q4_K_M-00002-of-00003.gguf",
    "Big-Q4_K_M-00003-of-00003.gguf",
];

fn put_shards(hub: &Hub, seed: u8) {
    for (i, name) in SHARDS.iter().enumerate() {
        put_stored(hub, name, &body(40_000, seed + i as u8));
    }
}

fn shards(home: &Home) -> Vec<Vec<u8>> {
    SHARDS.iter().map(|name| read(home, name)).collect()
}

#[tokio::test]
async fn a_split_set_changes_only_as_a_whole() {
    let (hub, home) = (Hub::start().await, Home::new("dl-split"));
    let sink = RecordingSink::default();
    put_shards(&hub, 1);
    home.download(&hub, &sink).await.unwrap();
    let old = shards(&home);
    // An unrelated single file of the same download is not held back.
    put_shards(&hub, 11);
    put_stored(&hub, "A-Q4_K_M.gguf", b"a small model");
    hub.fault(SHARDS[1], Fault::Cut(10_000));
    home.download(&hub, &sink).await.unwrap_err();
    assert_eq!(shards(&home), old);
    assert_eq!(read(&home, "A-Q4_K_M.gguf"), b"a small model");

    hub.fault(SHARDS[1], None);
    hub.take_fetched();
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(
        hub.take_fetched(),
        [format!("{} bytes=10000-", SHARDS[1]), SHARDS[2].into()]
    );
    let new = shards(&home);
    assert!(new.iter().zip(&old).all(|(new, old)| new != old));
    let names: Vec<_> = tree(&home).into_iter().map(|(name, _)| name).collect();
    let mut expected = vec![MANIFEST, "A-Q4_K_M.gguf"];
    expected.extend(SHARDS);
    assert_eq!(names, expected);
    hashed(&sink);
    assert!(already_present(&home.download(&hub, &sink).await.unwrap()));
    assert_eq!(hashed(&sink), 0);
}

#[tokio::test]
async fn a_set_the_repo_lists_incompletely_is_refused_before_anything_changes() {
    for missing in [3, 1] {
        let (hub, home) = (Hub::start().await, Home::new("dl-incomplete"));
        let sink = RecordingSink::default();
        put_shards(&hub, 1);
        home.download(&hub, &sink).await.unwrap();
        let before = tree(&home);
        put_shards(&hub, 11);
        let name = SHARDS[missing - 1];
        hub.remove(name);
        hub.take_fetched();
        let error = home.download(&hub, &sink).await.unwrap_err();
        assert_eq!(
            error.detail(),
            format!("owner/repo is missing {name} (weight file {missing} of 3) on Hugging Face. Your installed model is unchanged. Try again later.")
        );
        assert_eq!(tree(&home), before);
        assert!(hub.take_fetched().is_empty());

        // Nothing is installed here. A whole-repo download is refused even
        // with a complete model beside the set.
        let empty = Home::new("dl-incomplete-first");
        let cancel = Arc::new(AtomicBool::new(false));
        put_stored(&hub, "Big-Q8_0.gguf", b"a complete model");
        for quant in [Some("Q4_K_M"), None] {
            let env = empty.env(&hub);
            let result = do_download(&env, &sink, REPO, quant, None, None, &cancel).await;
            let more = match quant {
                Some(_) => "",
                None => ", or enter a quant to download a complete set",
            };
            assert_eq!(
                result.unwrap_err().detail(),
                format!("owner/repo is missing {name} (weight file {missing} of 3) on Hugging Face. Try again later{more}.")
            );
        }
        assert!(!empty.target().exists());
    }
}

#[tokio::test]
async fn a_quant_download_leaves_an_incomplete_set_out() {
    let (hub, home) = (Hub::start().await, Home::new("dl-left-out"));
    let sink = RecordingSink::default();
    put_shards(&hub, 1);
    home.download(&hub, &sink).await.unwrap();
    let before = shards(&home);

    // The repo moves to two shards; two of the old three are left behind,
    // with other content.
    put_shards(&hub, 11);
    hub.remove(SHARDS[0]);
    let new = [
        "Big-Q4_K_M-00001-of-00002.gguf",
        "Big-Q4_K_M-00002-of-00002.gguf",
    ];
    for (name, seed) in new.iter().zip([21, 22]) {
        put_stored(&hub, name, &body(40_000, seed));
    }
    for present in [false, true] {
        hub.take_fetched();
        let outcome = home.download(&hub, &sink).await.unwrap();
        assert_eq!(
            note(&outcome),
            Some("Big-Q4_K_M-00002-of-00003.gguf is part of an incomplete set on Hugging Face, so ion did not download it.")
        );
        assert_eq!(already_present(&outcome), present);
        let fetched = if present { Vec::new() } else { new.to_vec() };
        assert_eq!(hub.take_fetched(), fetched);
        assert_eq!(read(&home, new[0]), body(40_000, 21));
        assert_eq!(read(&home, new[1]), body(40_000, 22));
        assert_eq!(shards(&home), before);
        assert!(!tree(&home).iter().any(|(name, _)| name.ends_with(".part")));
    }

    // The note about kept files is still there.
    fs::write(home.target().join("x.gguf.before-update"), "old").unwrap();
    let outcome = home.download(&hub, &sink).await.unwrap();
    let text = note(&outcome).unwrap();
    assert!(text.starts_with("Big-Q4_K_M-00002-of-00003.gguf is part of"));
    assert!(
        text.contains(" ion kept files it could not confirm"),
        "{text}"
    );
}

#[tokio::test]
async fn names_that_differ_only_in_case_never_share_a_file() {
    let (hub, home) = (Hub::start().await, Home::new("dl-case"));
    let models = home.dir.path().join("models");
    let one_name = checked::ignores_case(&models).unwrap();
    if cfg!(windows) {
        assert!(one_name);
    }
    if cfg!(target_os = "linux") {
        assert!(!one_name);
    }
    assert_eq!(fs::read_dir(&models).unwrap().count(), 0);

    let sink = RecordingSink::default();
    put_stored(&hub, MODEL, b"weights");
    hub.put("README.md", b"about");
    hub.put("readme.md", b"about this too");
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(read(&home, "README.md"), b"about");
    let names = tree(&home).len();
    assert_eq!(names, if one_name { 3 } else { 4 });
    assert!(already_present(&home.download(&hub, &sink).await.unwrap()));

    put_stored(&hub, "model-q4_k_m.gguf", b"other weights");
    hub.take_fetched();
    let result = home.download(&hub, &sink).await;
    if one_name {
        let error = result.unwrap_err();
        assert_eq!(
            error.detail(),
            format!("owner/repo lists {MODEL} and model-q4_k_m.gguf, whose names differ only in upper and lower case. This disk cannot hold both. Choose a models folder on a disk that tells them apart, or another repository.")
        );
        assert!(hub.take_fetched().is_empty());
        assert_eq!(read(&home, MODEL), b"weights");
    } else {
        result.unwrap();
    }
}

#[tokio::test]
async fn a_set_whose_first_shard_stays_the_same_is_switched_too() {
    let (hub, home) = (Hub::start().await, Home::new("dl-held"));
    let sink = RecordingSink::default();
    put_shards(&hub, 1);
    home.download(&hub, &sink).await.unwrap();
    let old = shards(&home);
    put_stored(&hub, SHARDS[1], &body(40_000, 12));
    put_stored(&hub, SHARDS[2], &body(40_000, 13));
    // It leaves its name meanwhile, so something in the way stops the switch.
    let way = home.target().join(format!("{}.ion-old", SHARDS[0]));
    fs::create_dir(&way).unwrap();
    home.download(&hub, &sink).await.unwrap_err();
    assert_eq!(shards(&home), old);
    fs::remove_dir(&way).unwrap();
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(
        shards(&home),
        [old[0].clone(), body(40_000, 12), body(40_000, 13)]
    );
    assert_eq!(tree(&home).len(), 4);
}

/// Make ion's own server one that loads `model` as its draft, or none.
pub(super) async fn serve_model(home: &Home, model: Option<&Path>) {
    let handle = model.map(|model| crate::state::ServerHandle {
        id: 1,
        pid: None,
        windows_creation_time: None,
        #[cfg(target_os = "linux")]
        process_pin: None,
        config: serde_json::from_value(serde_json::json!({
            "model_path": "/models/main.gguf", "host": "127.0.0.1", "port": 8080
        }))
        .unwrap(),
        launch: None,
        model_files: vec!["/models/main.gguf".into(), model.into()],
        phase: crate::state::ServerPhase::Ready,
        stop_error: None,
        kill_tx: None,
        stop_requested: false,
        stop_reason: None,
        exited: tokio::sync::watch::channel(false).1,
        readiness: Default::default(),
    });
    home.state.server.lock().await.current = handle;
}

#[tokio::test]
async fn a_model_in_use_keeps_its_files_and_the_checked_new_ones_wait() {
    let (hub, home) = (Hub::start().await, Home::new("dl-served"));
    let sink = RecordingSink::default();
    put_shards(&hub, 1);
    home.download(&hub, &sink).await.unwrap();
    let old = shards(&home);
    put_shards(&hub, 11);
    serve_model(&home, Some(&home.target().join(SHARDS[0]))).await;
    let error = error_json(home.download(&hub, &sink).await.unwrap_err());
    assert_eq!(error["code"], "conflict");
    let message = error["message"].as_str().unwrap();
    assert!(
        message.starts_with("The new version of owner/repo is downloaded and checked, but the model is in use: ")
            && message.ends_with(". Your current model is unchanged. Stop the server, then start the download again to switch to it."),
        "{message}"
    );
    assert_eq!(shards(&home), old);

    serve_model(&home, None).await;
    hub.take_fetched();
    hashed(&sink);
    home.download(&hub, &sink).await.unwrap();
    assert!(hub.take_fetched().is_empty());
    assert_eq!(hashed(&sink), 0);
    assert_ne!(shards(&home), old);
}

/// The server keeps the old file open; its name goes to the new one.
#[cfg(unix)]
#[tokio::test]
async fn a_served_single_file_is_still_updated() {
    use std::io::Read;
    let (hub, home) = (Hub::start().await, Home::new("dl-served-single"));
    let sink = RecordingSink::default();
    let (old, new) = (body(50_000, 1), body(50_000, 2));
    put_stored(&hub, MODEL, &old);
    home.download(&hub, &sink).await.unwrap();
    let mut open = fs::File::open(home.target().join(MODEL)).unwrap();
    serve_model(&home, Some(&home.target().join(MODEL))).await;
    put_stored(&hub, MODEL, &new);
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(read(&home, MODEL), new);
    let mut served = Vec::new();
    open.read_to_end(&mut served).unwrap();
    assert_eq!(served, old);
}

/// As a program that lets others read the file but not replace it.
#[cfg(windows)]
#[tokio::test]
async fn a_file_open_in_another_app_stays_and_the_new_one_waits() {
    use std::os::windows::fs::OpenOptionsExt;
    let (hub, home) = (Hub::start().await, Home::new("dl-open"));
    let sink = RecordingSink::default();
    let old = body(50_000, 1);
    put_stored(&hub, MODEL, &old);
    home.download(&hub, &sink).await.unwrap();
    put_stored(&hub, MODEL, &body(50_000, 2));
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
        .open(home.target().join(MODEL))
        .unwrap();
    let error = error_json(home.download(&hub, &sink).await.unwrap_err());
    assert_eq!(error["code"], "conflict");
    assert_eq!(error["message"], format!("{MODEL} is in use by another app. Your current model is unchanged and the new files are kept. Close that app, then start the download again."));
    drop(held);
    assert_eq!(read(&home, MODEL), old);
    hub.take_fetched();
    home.download(&hub, &sink).await.unwrap();
    assert!(hub.take_fetched().is_empty());
    assert_eq!(read(&home, MODEL), body(50_000, 2));
}

#[tokio::test]
async fn a_failed_check_needs_room_before_anything_is_fetched() {
    let (hub, home) = (Hub::start().await, Home::new("dl-disk"));
    put_stored(&hub, MODEL, &body(50_000, 2));
    installed(&home, &[(MODEL, &body(50_000, 1))], None);
    let env = Env {
        // Room for nothing beyond what ion leaves free.
        available: |_| Ok(DISK_HEADROOM),
        ..home.env(&hub)
    };
    let (sink, cancel) = (RecordingSink::default(), Arc::new(AtomicBool::new(false)));
    let result = do_download(&env, &sink, REPO, Some("Q4_K_M"), None, None, &cancel).await;
    assert!(result.unwrap_err().detail().contains("disk"));
    assert_eq!(hashed(&sink), 1);
    assert!(hub.take_fetched().is_empty());
    assert_eq!(read(&home, MODEL), body(50_000, 1));
}

#[tokio::test]
async fn parts_no_download_can_continue_are_deleted_and_others_stay() {
    let (hub, home) = (Hub::start().await, Home::new("dl-parts"));
    put_stored(&hub, MODEL, &body(50_000, 1));
    put_stored(&hub, "Model-Q8_0.gguf", &body(50_000, 2));
    let recorded = serde_json::json!({ "files": {
        "Model-Q8_0.gguf.part": stored(&body(50_000, 2))["oid"],
        "Model-Q2_K.gguf.part": "gone from the repo",
    }});
    installed(
        &home,
        &[
            ("Model-Q8_0.gguf.part", b"started"),
            ("Model-Q2_K.gguf.part", b"started"),
            ("mine.gguf.part", b"not ion's"),
        ],
        Some(&recorded.to_string()),
    );
    let sink = RecordingSink::default();
    home.download(&hub, &sink).await.unwrap();
    assert_eq!(read(&home, "Model-Q8_0.gguf.part"), b"started");
    assert_eq!(read(&home, "mine.gguf.part"), b"not ion's");
    assert!(!exists(&home, "Model-Q2_K.gguf.part"));
}

/// Leave `dir` as a crash does in the middle of an update of a two-shard
/// model: the first shard is out, the second was not reached.
pub(crate) fn interrupted_update(dir: &Path) -> PathBuf {
    let first = dir.join("M-00001-of-00002.gguf");
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("M-00001-of-00002.gguf.ion-old"), b"one").unwrap();
    fs::write(dir.join("M-00002-of-00002.gguf"), b"two").unwrap();
    let moves = |to: &str| {
        let shard = |n| format!("M-0000{n}-of-00002.gguf");
        [1, 2].map(|n| serde_json::json!({"from": shard(n), "to": shard(n) + to}))
    };
    let journal = serde_json::json!({
        "version": 1, "take_out": moves(".ion-old"), "put_in": [], "manifest": {"files": {}}
    });
    fs::write(dir.join(".ion-llm-update.json"), journal.to_string()).unwrap();
    first
}

#[test]
fn listing_the_models_puts_an_interrupted_update_right() {
    let home = Home::new("dl-list");
    let first = interrupted_update(&home.target());
    list_models_sync(&home.state.data_root).unwrap();
    assert_eq!(fs::read(first).unwrap(), b"one");
    assert!(!exists(&home, ".ion-llm-update.json"));
}

/// The set is incomplete, so no engine can start here.
#[tokio::test]
async fn a_start_reports_an_update_that_cannot_be_put_right() {
    let home = Home::new("dl-start");
    let first = interrupted_update(&home.target());
    fs::remove_file(with_suffix(&first, ".ion-old")).unwrap();
    // Another test can take the port between its release and the start.
    for _ in 0..20 {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let config = serde_json::from_value(serde_json::json!({
            "model_path": first, "host": "127.0.0.1", "port": port
        }))
        .unwrap();
        let sink = Arc::new(RecordingSink::default());
        let state = home.state.clone();
        let result = crate::commands::server::start_server(state, sink, config, None, None).await;
        let error = result.unwrap_err().detail();
        if !error.contains(&format!("{port}")) {
            assert!(error.contains("stopped partway"), "{error}");
            return;
        }
    }
    panic!("no port stayed free");
}

/// The plan a whole-repo answer asks to confirm, and whether it says the
/// confirmed one changed.
fn asked(outcome: DownloadOutcome) -> (WholeRepoPlan, bool) {
    match outcome {
        DownloadOutcome::ConfirmAll { plan, changed } => (plan, changed),
        other => panic!("{other:?}"),
    }
}

/// The `download://started` payloads since the last call.
fn started(sink: &RecordingSink) -> Vec<DownloadStarted> {
    let started = |event| match event {
        IonEvent::DownloadStarted(payload) => Some(payload),
        _ => None,
    };
    sink.take().into_iter().filter_map(started).collect()
}

/// Two quants and a readme, 80,005 bytes in all.
fn put_whole_repo(hub: &Hub) {
    hub.put(MODEL, &body(30_000, 1));
    hub.put("Model-Q8_0.gguf", &body(50_000, 2));
    hub.put("README.md", b"about");
}

#[tokio::test]
async fn a_whole_repo_download_needs_the_reviewed_plan() {
    let (hub, home) = (Hub::start().await, Home::new("dl-plan-needed"));
    put_whole_repo(&hub);
    let sink = RecordingSink::default();
    let (plan, changed) = asked(home.download_all(&hub, &sink, None).await.unwrap());
    assert!(!changed);
    assert_eq!(plan.revision, "a".repeat(40));
    assert_eq!((plan.total_files, plan.total_bytes), (3, 80_005));
    assert_eq!(plan.plan_id.len(), 40);

    // `confirm_all` alone, or the plan without it, confirms nothing.
    for (confirm_all, sent) in [
        (Some(true), None),
        (None, Some(&plan)),
        (Some(false), Some(&plan)),
    ] {
        let confirm = confirmed_plan(confirm_all, sent);
        let again = home.download_all(&hub, &sink, confirm).await.unwrap();
        assert_eq!(asked(again), (plan.clone(), false));
    }
    assert!(started(&sink).is_empty());
    assert!(hub.take_fetched().is_empty());
    assert!(!home.target().exists());
}

#[tokio::test]
async fn a_moved_main_asks_again_with_the_new_revision() {
    let (hub, home) = (Hub::start().await, Home::new("dl-plan-moved"));
    put_whole_repo(&hub);
    let sink = RecordingSink::default();
    let (reviewed, _) = asked(home.download_all(&hub, &sink, None).await.unwrap());

    // The same files at another commit.
    hub.move_main(&"b".repeat(40));
    let (moved, changed) = asked(
        home.download_all(&hub, &sink, Some(&reviewed))
            .await
            .unwrap(),
    );
    assert!(changed);
    assert_eq!(moved.revision, "b".repeat(40));
    assert_eq!(
        (moved.total_files, moved.total_bytes),
        (reviewed.total_files, reviewed.total_bytes)
    );
    assert_ne!(moved.plan_id, reviewed.plan_id);

    // Another commit with another file.
    hub.put("Extra-Q2_K.gguf", &body(7_000, 3));
    hub.move_main(&"c".repeat(40));
    let (now, changed) = asked(home.download_all(&hub, &sink, Some(&moved)).await.unwrap());
    assert!(changed);
    assert_eq!(now.revision, "c".repeat(40));
    assert_eq!((now.total_files, now.total_bytes), (4, 87_005));
    assert!(started(&sink).is_empty());
    assert!(hub.take_fetched().is_empty());
    assert!(!home.target().exists());

    let outcome = home.download_all(&hub, &sink, Some(&now)).await.unwrap();
    assert!(!already_present(&outcome));
    assert_eq!(manifest(&home).commit, Some("c".repeat(40)));
    assert_eq!(read(&home, "Extra-Q2_K.gguf"), body(7_000, 3));
}

#[tokio::test]
async fn a_changed_listing_at_the_same_commit_asks_again() {
    let (hub, home) = (Hub::start().await, Home::new("dl-plan-listing"));
    put_whole_repo(&hub);
    let sink = RecordingSink::default();
    let (reviewed, _) = asked(home.download_all(&hub, &sink, None).await.unwrap());

    hub.put("Extra-Q2_K.gguf", &body(7_000, 3));
    let (more, changed) = asked(
        home.download_all(&hub, &sink, Some(&reviewed))
            .await
            .unwrap(),
    );
    assert!(changed);
    assert_eq!(more.revision, reviewed.revision);
    assert_eq!((more.total_files, more.total_bytes), (4, 87_005));
    assert_ne!(more.plan_id, reviewed.plan_id);

    // The same names and sizes with other content: only the plan id differs.
    hub.remove("Extra-Q2_K.gguf");
    hub.put("Model-Q8_0.gguf", &body(50_000, 9));
    let (other, changed) = asked(
        home.download_all(&hub, &sink, Some(&reviewed))
            .await
            .unwrap(),
    );
    assert!(changed);
    assert_eq!(
        (&other.revision, other.total_files, other.total_bytes),
        (
            &reviewed.revision,
            reviewed.total_files,
            reviewed.total_bytes
        )
    );
    assert_ne!(other.plan_id, reviewed.plan_id);
    assert!(started(&sink).is_empty());
    assert!(hub.take_fetched().is_empty());
    assert!(!home.target().exists());
}

#[tokio::test]
async fn another_models_folder_asks_again() {
    let (hub, home) = (Hub::start().await, Home::new("dl-plan-folder"));
    put_whole_repo(&hub);
    let sink = RecordingSink::default();
    let (reviewed, _) = asked(home.download_all(&hub, &sink, None).await.unwrap());

    let elsewhere = home.dir.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let config = home.state.data_root.config_dir().unwrap();
    let paths = config.join("paths.json");
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&paths).unwrap()).unwrap();
    json["models_dir"] = serde_json::json!(elsewhere);
    fs::write(&paths, json.to_string()).unwrap();

    let (now, changed) = asked(
        home.download_all(&hub, &sink, Some(&reviewed))
            .await
            .unwrap(),
    );
    assert!(changed);
    assert_eq!(
        (&now.revision, now.total_files, now.total_bytes),
        (
            &reviewed.revision,
            reviewed.total_files,
            reviewed.total_bytes
        )
    );
    assert_ne!(now.plan_id, reviewed.plan_id);
    assert!(started(&sink).is_empty());
    assert!(!elsewhere.join("owner__repo").exists());
    assert!(!home.target().exists());
}

#[tokio::test]
async fn the_reviewed_plan_downloads_from_its_commit() {
    let (hub, home) = (Hub::start().await, Home::new("dl-plan-commit"));
    put_whole_repo(&hub);
    let sink = RecordingSink::default();
    let (plan, _) = asked(home.download_all(&hub, &sink, None).await.unwrap());

    let outcome = home.download_all(&hub, &sink, Some(&plan)).await.unwrap();
    assert!(!already_present(&outcome));
    let started = started(&sink);
    assert_eq!(started.len(), 1);
    assert_eq!(
        (started[0].total_files, started[0].overall_bytes_total),
        (plan.total_files, plan.total_bytes)
    );
    assert_eq!(manifest(&home).commit, Some(plan.revision.clone()));
    let commits = hub.take_fetched_at();
    assert_eq!(commits.len(), 3);
    assert!(commits.iter().all(|commit| *commit == plan.revision));
    assert_eq!(read(&home, "Model-Q8_0.gguf"), body(50_000, 2));
}

#[test]
fn listing_order_does_not_change_the_plan_id() {
    let target = Path::new("models").join("owner__repo");
    let file = |path: &'static str, oid: &'static str, size: u64| PlannedFile {
        repo_path: path,
        local: target.join(path),
        size: Some(size),
        oid: Some(oid),
        digest: Some(verify::Digest::GitBlob(oid.into())),
    };
    let listed = || {
        vec![
            file("Model-Q4_K_M.gguf", "1111", 30),
            file("sub/Model-Q8_0.gguf", "2222", 50),
            file("README.md", "3333", 5),
        ]
    };
    let mut other_order = listed();
    other_order.reverse();
    let commit = "a".repeat(40);
    assert_eq!(
        whole_repo_plan_id(REPO, &target, &commit, &listed()),
        whole_repo_plan_id(REPO, &target, &commit, &other_order)
    );
}

/// `download_model` from the stub Hub, with no token and room on every disk.
async fn download_model_at(
    hub: &Hub,
    home: &Home,
    sink: &Arc<RecordingSink>,
    confirm_all: Option<bool>,
    plan: Option<WholeRepoPlan>,
) -> DownloadOutcome {
    let source = Source {
        hub: &hub.origin,
        token: || Ok(None),
        whole_folder: false,
        available: |_| Ok(u64::MAX / 2),
        downloads: &DOWNLOADS,
    };
    let request = DownloadRequest {
        repo_id: REPO.into(),
        quant: None,
        confirm_all,
        request_id: None,
        plan,
        picture: None,
    };
    let sink: Arc<dyn EventSink> = sink.clone();
    download_from(&source, home.state.clone(), sink, request)
        .await
        .unwrap()
}

/// It registers in the process-wide `DOWNLOADS`, so it holds the registry for
/// its whole run; its own runtime keeps that guard out of async code.
#[test]
fn a_matching_plan_without_confirm_all_downloads_nothing() {
    let _registry = hold_download_registry();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(a_matching_plan_without_confirm_all_downloads_nothing_run());
}

async fn a_matching_plan_without_confirm_all_downloads_nothing_run() {
    let (hub, home) = (Hub::start().await, Home::new("dl-plan-unclicked"));
    put_whole_repo(&hub);
    let sink = Arc::new(RecordingSink::default());
    let (plan, _) = asked(download_model_at(&hub, &home, &sink, None, None).await);
    for confirm_all in [None, Some(false)] {
        let again = download_model_at(&hub, &home, &sink, confirm_all, Some(plan.clone())).await;
        assert_eq!(asked(again), (plan.clone(), false));
    }
    assert!(started(&sink).is_empty());
    assert!(hub.take_fetched().is_empty());
    assert!(!home.target().exists());

    let confirmed = download_model_at(&hub, &home, &sink, Some(true), Some(plan.clone())).await;
    assert!(!already_present(&confirmed));
    assert_eq!(manifest(&home).commit, Some(plan.revision));
}

/// What a window that read the download state as each event left would
/// have seen: the event, the snapshot, and whether the download still held
/// its slot. With `cancel_at_start`, it cancels its request on
/// `download://started`.
struct ReadsTheState {
    downloads: &'static Mutex<Option<ActiveDownload>>,
    cancel_at_start: bool,
    seen: Mutex<Vec<(IonEvent, Option<DownloadSnapshot>, bool)>>,
}

impl ReadsTheState {
    fn new(downloads: &'static Mutex<Option<ActiveDownload>>, cancel_at_start: bool) -> Arc<Self> {
        Arc::new(Self {
            downloads,
            cancel_at_start,
            seen: Mutex::new(Vec::new()),
        })
    }

    fn take(&self) -> Vec<(IonEvent, Option<DownloadSnapshot>, bool)> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

impl EventSink for ReadsTheState {
    fn emit(&self, event: IonEvent) {
        let snapshot = snapshot_of(self.downloads);
        let held = self.downloads.lock().unwrap().is_some();
        if self.cancel_at_start && matches!(event, IonEvent::DownloadStarted(_)) {
            request_cancel(self.downloads, Some("r1"));
        }
        self.seen.lock().unwrap().push((event, snapshot, held));
    }
}

/// `download_model` of `REPO` from the stub Hub as request `r1`, registered
/// in `downloads`.
async fn download_tracked(
    hub: &Hub,
    home: &Home,
    downloads: &'static Mutex<Option<ActiveDownload>>,
    sink: Arc<ReadsTheState>,
    quant: Option<&str>,
) -> IonResult<DownloadOutcome> {
    let source = Source {
        hub: &hub.origin,
        token: || Ok(None),
        whole_folder: false,
        available: |_| Ok(u64::MAX / 2),
        downloads,
    };
    let request = DownloadRequest {
        repo_id: REPO.into(),
        quant: quant.map(str::to_owned),
        confirm_all: None,
        request_id: Some("r1".into()),
        plan: None,
        picture: None,
    };
    download_from(&source, home.state.clone(), sink, request).await
}

/// The snapshot each event saw: `None` for the terminal event, while the
/// slot is still held; the download's own progress for the others.
fn assert_ends_before_its_terminal_event(
    seen: &[(IonEvent, Option<DownloadSnapshot>, bool)],
    terminal: &str,
) {
    let (last, rest) = seen.split_last().expect("a terminal event");
    assert_eq!(last.0.name(), terminal);
    assert_eq!(
        last.1, None,
        "{terminal} left while the download was reported"
    );
    assert!(last.2, "the slot is still held when {terminal} leaves");
    for (event, snapshot, _) in rest {
        let snapshot = snapshot
            .as_ref()
            .unwrap_or_else(|| panic!("{} saw no snapshot", event.name()));
        assert_eq!(snapshot.request_id.as_deref(), Some("r1"));
        assert_eq!(snapshot.kind, DownloadKind::Quant);
        assert_eq!(snapshot.stage, DownloadStage::Transferring);
        match event {
            IonEvent::DownloadStarted(started) => {
                assert_eq!(snapshot.total_files, started.total_files);
                assert_eq!(snapshot.overall_bytes_total, started.overall_bytes_total);
            }
            IonEvent::DownloadProgress(progress) => {
                assert_eq!(snapshot.current_file, progress.current_file);
                assert_eq!(snapshot.overall_bytes_done, progress.overall_bytes_done);
            }
            other => panic!("{} before the terminal event", other.name()),
        }
    }
}

#[tokio::test]
async fn the_snapshot_ends_before_a_terminal_event_leaves() {
    static DOWNLOADS_HERE: Mutex<Option<ActiveDownload>> = Mutex::new(None);
    let downloads = &DOWNLOADS_HERE;
    let (hub, home) = (Hub::start().await, Home::new("dl-state-terminal"));
    hub.put(MODEL, &body(300_000, 3));
    hub.put("README.md", b"about");

    // Cancelled once it started: download://cancelled.
    let sink = ReadsTheState::new(downloads, true);
    let outcome = download_tracked(&hub, &home, downloads, sink.clone(), Some("Q4_K_M")).await;
    assert!(
        matches!(outcome, Ok(DownloadOutcome::Cancelled { note: None })),
        "{outcome:?}"
    );
    assert_ends_before_its_terminal_event(&sink.take(), "download://cancelled");
    assert!(downloads.lock().unwrap().is_none());

    // Finished: download://finished.
    let sink = ReadsTheState::new(downloads, false);
    let outcome = download_tracked(&hub, &home, downloads, sink.clone(), Some("Q4_K_M")).await;
    assert!(
        matches!(outcome, Ok(DownloadOutcome::Finished { .. })),
        "{outcome:?}"
    );
    let seen = sink.take();
    assert!(seen
        .iter()
        .any(|(event, ..)| event.name() == "download://progress"));
    assert_ends_before_its_terminal_event(&seen, "download://finished");
    assert!(downloads.lock().unwrap().is_none());

    // Failed while preparing (no file has the quant): download://error.
    let sink = ReadsTheState::new(downloads, false);
    let outcome = download_tracked(&hub, &home, downloads, sink.clone(), Some("Q9_9")).await;
    assert!(outcome.is_err(), "{outcome:?}");
    assert_ends_before_its_terminal_event(&sink.take(), "download://error");
    assert!(downloads.lock().unwrap().is_none());

    // A whole-repo answer to review sends no event, and leaves nothing reported.
    let sink = ReadsTheState::new(downloads, false);
    let outcome = download_tracked(&hub, &home, downloads, sink.clone(), None).await;
    assert!(
        matches!(outcome, Ok(DownloadOutcome::ConfirmAll { .. })),
        "{outcome:?}"
    );
    assert!(sink.take().is_empty());
    assert_eq!(snapshot_of(downloads), None);
    assert!(downloads.lock().unwrap().is_none());
}

/// The names of the events since the last call.
fn events(sink: &RecordingSink) -> Vec<&'static str> {
    sink.take().iter().map(|event| event.name()).collect()
}

/// The files, and nothing else, in the models folder of `home`.
fn in_models(home: &Home) -> Vec<std::ffi::OsString> {
    let entries = fs::read_dir(home.dir.path().join("models")).unwrap();
    entries.map(|entry| entry.unwrap().file_name()).collect()
}

#[tokio::test]
async fn a_path_that_leaves_the_folder_is_refused_before_anything_is_written() {
    let mut unsafe_paths = vec![
        "../evil-Q4_K_M.gguf",
        "sub/../../evil-Q4_K_M.gguf",
        "/evil-Q4_K_M.gguf",
    ];
    if cfg!(windows) {
        // Elsewhere these are plain names.
        unsafe_paths.extend([
            r"C:\evil-Q4_K_M.gguf",
            "C:evil-Q4_K_M.gguf",
            r"..\evil-Q4_K_M.gguf",
        ]);
    }
    for path in unsafe_paths {
        let (hub, home) = (Hub::start().await, Home::new("dl-unsafe"));
        put_whole_repo(&hub);
        hub.put("config.json", b"{}");
        hub.put("model.safetensors", b"w");
        hub.put(path, b"evil");
        let sink = RecordingSink::default();
        for result in [
            home.download(&hub, &sink).await,
            home.download_all(&hub, &sink, None).await,
            home.download_mlx(&hub, &sink).await,
        ] {
            let error = error_json(result.unwrap_err());
            assert_eq!(error["code"], "upstream.unavailable", "{path}");
            assert_eq!(
                error["message"],
                "Hugging Face lists an unsafe file path in owner/repo. Choose another repository.",
                "{path}"
            );
        }
        assert!(in_models(&home).is_empty(), "{path}");
        assert!(events(&sink).is_empty(), "{path}");
        assert!(hub.take_fetched().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn files_named_as_ions_own_records_are_never_fetched() {
    let (hub, home) = (Hub::start().await, Home::new("dl-own-names"));
    put_whole_repo(&hub);
    for own in [
        ".ion-llm-download.json",
        ".ion-llm-download.json.tmp",
        ".ion-llm-update.json",
        ".ion-llm-update.json.tmp",
        ".ion-llm-update-done.json",
        ".ion-llm-update-clean.json",
    ] {
        hub.put(own, b"{\"files\": {\"theirs\": \"1\"}}");
    }
    let sink = RecordingSink::default();
    // The review does not count them either.
    let (plan, _) = asked(home.download_all(&hub, &sink, None).await.unwrap());
    assert_eq!((plan.total_files, plan.total_bytes), (3, 80_005));

    home.download(&hub, &sink).await.unwrap();
    assert_eq!(hub.take_fetched(), [MODEL, "README.md"]);
    let started = started(&sink);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].total_files, 2);
    let names: Vec<_> = tree(&home).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [MANIFEST, MODEL, "README.md"]);
    let recorded: Vec<_> = manifest(&home).files.into_keys().collect();
    assert_eq!(recorded, [MODEL, "README.md"]);
}

#[tokio::test]
async fn sizes_too_large_to_add_up_are_refused_before_anything_is_written() {
    // All of it is still to be fetched.
    let (hub, home) = (Hub::start().await, Home::new("dl-overflow"));
    let huge = |body: &[u8]| {
        let mut listing = stored(body);
        listing["size"] = u64::MAX.into();
        listing
    };
    hub.put(MODEL, b"weights");
    hub.put_listed("Huge-Q4_K_M.gguf", b"huge", huge(b"huge"));
    let sink = RecordingSink::default();
    for result in [
        home.download(&hub, &sink).await,
        home.download_all(&hub, &sink, None).await,
    ] {
        assert_eq!(
            result.unwrap_err().detail(),
            "The repository's remaining download size is too large to verify. Choose a smaller download."
        );
    }
    assert!(in_models(&home).is_empty());

    // The huge file is in place, edited by the user, so the rest would fit
    // and only the total is too large.
    let (hub, home) = (Hub::start().await, Home::new("dl-overflow-total"));
    hub.put(MODEL, b"weights");
    let listing = huge(b"about");
    let recorded = serde_json::json!({
        "files": { "README.md": listing["oid"], "Model-Q2_K.gguf.part": "gone from the repo" },
        "checked": { "README.md": { "size": 5, "modified_ns": 0 } },
    });
    hub.put_listed("README.md", b"about", listing);
    installed(
        &home,
        &[
            ("README.md", b"my own notes"),
            ("Model-Q2_K.gguf.part", b"started"),
        ],
        Some(&recorded.to_string()),
    );
    let before = tree(&home);
    let error = home.download_all(&hub, &sink, None).await.unwrap_err();
    let error = error_json(error);
    assert_eq!(error["code"], "upstream.unavailable");
    assert_eq!(
        error["message"],
        "The repository's total download size is too large to verify. Choose a smaller download."
    );
    assert_eq!(tree(&home), before);
    assert!(events(&sink).is_empty());
    assert!(hub.take_fetched().is_empty());
}

/// `download_model` of the files of `REPO` tagged `quant`, or of all of them,
/// from the stub Hub as request `r1`, with `available` bytes free.
async fn requested(
    hub: &Hub,
    home: &Home,
    downloads: &'static Mutex<Option<ActiveDownload>>,
    sink: &Arc<RecordingSink>,
    quant: Option<&str>,
    available: fn(&Path) -> IonResult<u64>,
) -> IonResult<DownloadOutcome> {
    let source = Source {
        hub: &hub.origin,
        token: || Ok(None),
        whole_folder: false,
        available,
        downloads,
    };
    let request = DownloadRequest {
        repo_id: REPO.into(),
        quant: quant.map(str::to_owned),
        confirm_all: None,
        request_id: Some("r1".into()),
        plan: None,
        picture: None,
    };
    let sink: Arc<dyn EventSink> = sink.clone();
    download_from(&source, home.state.clone(), sink, request).await
}

#[tokio::test]
async fn a_quant_no_weight_carries_is_reported_and_downloads_nothing() {
    static DOWNLOADS_HERE: Mutex<Option<ActiveDownload>> = Mutex::new(None);
    let (hub, home) = (Hub::start().await, Home::new("dl-no-match"));
    put_whole_repo(&hub);
    hub.put("Model-UD-Q5_K_XL.gguf", b"dynamic");
    // Metadata and projectors are no match.
    hub.put("notes-Q9_9.md", b"about");
    hub.put("mmproj-Q9_9.gguf", b"projector");
    let sink = Arc::new(RecordingSink::default());
    for (quant, hint) in [
        (
            "Q5_K_XL",
            "Unsloth Dynamic files need the prefix: try UD-Q5_K_XL",
        ),
        (
            "Q9_9",
            "Check the available quants on the Hugging Face model page.",
        ),
    ] {
        let room = |_: &Path| Ok(u64::MAX / 2);
        let result = requested(&hub, &home, &DOWNLOADS_HERE, &sink, Some(quant), room).await;
        let message = format!("No .gguf files matching {quant} in owner/repo. {hint}");
        let error = error_json(result.unwrap_err());
        assert_eq!(error["code"], "not_found");
        assert_eq!(error["message"], message);
        match &sink.take()[..] {
            [IonEvent::DownloadError(sent)] => {
                assert_eq!(sent.request_id.as_deref(), Some("r1"));
                assert_eq!(sent.repo_id, REPO);
                assert_eq!(sent.message, message);
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(hub.take_fetched().is_empty());
    assert!(in_models(&home).is_empty());
}

#[tokio::test]
async fn a_review_deletes_no_partial_download() {
    let (hub, home) = (Hub::start().await, Home::new("dl-review-parts"));
    put_whole_repo(&hub);
    let recorded = serde_json::json!({ "files": { "Model-Q2_K.gguf.part": "gone from the repo" }});
    installed(
        &home,
        &[("Model-Q2_K.gguf.part", b"started")],
        Some(&recorded.to_string()),
    );
    let before = tree(&home);
    let sink = RecordingSink::default();
    let (plan, _) = asked(home.download_all(&hub, &sink, None).await.unwrap());
    assert_eq!(tree(&home), before);
    assert!(events(&sink).is_empty());

    // The confirmed download deletes it: nothing can continue it.
    home.download_all(&hub, &sink, Some(&plan)).await.unwrap();
    assert!(!exists(&home, "Model-Q2_K.gguf.part"));
}

#[tokio::test]
async fn a_review_needs_room_for_the_download() {
    let (hub, home) = (Hub::start().await, Home::new("dl-review-room"));
    put_whole_repo(&hub);
    let (sink, cancel) = (RecordingSink::default(), Arc::new(AtomicBool::new(false)));
    let review = async |available: fn(&Path) -> IonResult<u64>| {
        let env = Env {
            available,
            ..home.env(&hub)
        };
        do_download(&env, &sink, REPO, None, None, None, &cancel).await
    };
    // The files hold 80,005 bytes.
    for available in [(|_| Ok(0)) as fn(&Path) -> IonResult<u64>, |_| {
        Ok(DISK_HEADROOM + 80_004)
    }] {
        let error = review(available).await.unwrap_err().detail();
        assert!(error.starts_with("Not enough disk space"), "{error}");
    }
    let (plan, changed) = asked(review(|_| Ok(DISK_HEADROOM + 80_005)).await.unwrap());
    assert_eq!((plan.total_bytes, changed), (80_005, false));
    assert!(events(&sink).is_empty());
    assert!(hub.take_fetched().is_empty());
    assert!(in_models(&home).is_empty());
}

/// The disk is asked for its room last before the folder is created, or
/// before the plan is reported for review.
#[tokio::test]
async fn a_cancel_before_the_folder_is_created_leaves_none() {
    static DOWNLOADS_HERE: Mutex<Option<ActiveDownload>> = Mutex::new(None);
    fn cancelled_meanwhile(_: &Path) -> IonResult<u64> {
        assert!(request_cancel(&DOWNLOADS_HERE, Some("r1")));
        Ok(u64::MAX / 2)
    }
    let (hub, home) = (Hub::start().await, Home::new("dl-cancel-early"));
    put_whole_repo(&hub);
    let sink = Arc::new(RecordingSink::default());
    for quant in [Some("Q4_K_M"), None] {
        let available = cancelled_meanwhile;
        let outcome = requested(&hub, &home, &DOWNLOADS_HERE, &sink, quant, available).await;
        assert!(
            matches!(outcome, Ok(DownloadOutcome::Cancelled { note: None })),
            "{quant:?}: {outcome:?}"
        );
        match &sink.take()[..] {
            [IonEvent::DownloadCancelled(sent)] => {
                assert_eq!(sent.request_id.as_deref(), Some("r1"));
                assert_eq!(sent.repo_id, REPO);
            }
            other => panic!("{quant:?}: {other:?}"),
        }
        assert!(in_models(&home).is_empty(), "{quant:?}");
        assert!(DOWNLOADS_HERE.lock().unwrap().is_none(), "{quant:?}");
    }
    assert!(hub.take_fetched().is_empty());
}
