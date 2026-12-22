//! Whole downloads against the stub Hub.

use std::fs;

use super::stub_hub::{Fault, Home, Hub};
use super::*;
use crate::events::RecordingSink;

const MODEL: &str = "Model-Q4_K_M.gguf";

/// Bytes that differ from place to place, so a wrong offset shows.
fn body(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i % 251) as u8 ^ (i / 251) as u8 ^ seed)
        .collect()
}

fn already_present(outcome: &DownloadOutcome) -> bool {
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
fn tree(home: &Home) -> Vec<(String, Option<Vec<u8>>)> {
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
