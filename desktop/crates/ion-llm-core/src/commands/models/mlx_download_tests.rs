//! Whole MLX downloads against the stub Hub. They run on every system: only
//! listing and starting MLX models is for macOS.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use super::download_tests::*;
use super::stub_hub::{Fault, Home, Hub};
use super::*;
use crate::events::RecordingSink;

const SMALL: [&str; 3] = ["config.json", "tokenizer.json", "README.md"];

/// The names of `count` weight files.
fn weights(count: usize) -> Vec<String> {
    let name = |i| format!("model-{i:05}-of-{count:05}.safetensors");
    (1..=count).map(name).collect()
}

/// List version `seed` of an MLX model with `count` weight files, and nothing
/// of an earlier one.
fn put_model(hub: &Hub, count: usize, seed: u8) {
    for old in 1..=5 {
        for name in weights(old) {
            hub.remove(&name);
        }
    }
    for name in SMALL {
        hub.put(name, format!("{name} {seed}").as_bytes());
    }
    for (i, name) in weights(count).iter().enumerate() {
        put_stored(hub, name, &body(40_000, seed + i as u8));
    }
}

/// The model folder's files without ion's manifest.
fn model(home: &Home) -> Vec<(String, Option<Vec<u8>>)> {
    let mut files = tree(home);
    files.retain(|(name, _)| name != MANIFEST);
    files
}

fn names(home: &Home) -> Vec<String> {
    model(home).into_iter().map(|(name, _)| name).collect()
}

fn sorted(names: &[&str]) -> Vec<String> {
    let names: BTreeSet<String> = names.iter().map(|name| name.to_string()).collect();
    names.into_iter().collect()
}

/// The names of a model with `count` weight files and `more`.
fn model_names(count: usize, more: &[&str]) -> Vec<String> {
    let shards = weights(count);
    let mut all: Vec<&str> = shards.iter().map(String::as_str).collect();
    all.extend(SMALL);
    all.extend(more);
    sorted(&all)
}

async fn download(hub: &Hub, home: &Home) -> DownloadOutcome {
    let result = home.download_mlx(hub, &RecordingSink::default()).await;
    result.unwrap_or_else(|error| failed(hub, &error))
}

async fn fails(hub: &Hub, home: &Home) -> IonError {
    match home.download_mlx(hub, &RecordingSink::default()).await {
        Err(error) => error,
        Ok(outcome) => panic!(
            "the download did not fail: {outcome:?}\nhub trouble: {:?}\nfiles fetched: {:?}",
            hub.trouble(),
            hub.take_fetched()
        ),
    }
}

/// Fails the test with the error and what the hub saw: whether the request
/// reached it, and what went wrong with its connections.
fn failed(hub: &Hub, error: &IonError) -> ! {
    panic!(
        "the download failed: {}\nhub trouble: {:?}\nfiles fetched: {:?}",
        error.detail(),
        hub.trouble(),
        hub.take_fetched()
    )
}

#[tokio::test]
async fn a_first_download_is_no_model_until_all_of_it_is_there() {
    let hub = Hub::start().await;
    put_model(&hub, 2, 1);
    for cut in model_names(2, &[]) {
        let home = Home::new("mlx-first");
        hub.fault(&cut, Fault::Cut(5));
        fails(&hub, &home).await;
        assert!(!is_mlx_model_dir(&home.target()), "{cut}");
        assert!(
            names(&home).iter().all(|name| name.ends_with(".part")),
            "{cut}: {:?}",
            names(&home)
        );
        hub.fault(&cut, None);
        hub.take_fetched();
        assert!(!already_present(&download(&hub, &home).await));
        assert!(hub.take_fetched().contains(&format!("{cut} bytes=5-")));
        assert!(is_mlx_model_dir(&home.target()));
        assert_eq!(names(&home), model_names(2, &[]));
        assert_eq!(manifest(&home).commit, Some("a".repeat(40)));
        // Nothing is fetched or hashed again.
        let sink = RecordingSink::default();
        assert!(already_present(
            &home.download_mlx(&hub, &sink).await.unwrap()
        ));
        assert!(hub.take_fetched().is_empty());
        assert_eq!(hashed(&sink), 0);
    }
}

#[tokio::test]
async fn an_update_cut_short_leaves_the_old_model_and_resumes() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-update"));
    put_model(&hub, 3, 1);
    download(&hub, &home).await;
    let old = model(&home);
    put_model(&hub, 3, 11);
    let second = &weights(3)[1];
    hub.fault(second, Fault::Cut(10_000));
    fails(&hub, &home).await;
    let now = model(&home);
    assert!(old.iter().all(|file| now.contains(file)));
    let new = now.iter().filter(|file| !old.contains(file));
    assert!(new.into_iter().all(|(name, _)| name.ends_with(".part")));
    assert!(is_mlx_model_dir(&home.target()));

    hub.fault(second, None);
    hub.take_fetched();
    let outcome = download(&hub, &home).await;
    assert!(!already_present(&outcome) && note(&outcome).is_none());
    assert_eq!(
        hub.take_fetched(),
        [
            &format!("{second} bytes=10000-"),
            &weights(3)[2],
            "tokenizer.json"
        ]
    );
    assert_eq!(names(&home), model_names(3, &[]));
    assert_eq!(read(&home, "config.json"), b"config.json 11");
    assert_eq!(read(&home, second), body(40_000, 12));
}

#[tokio::test]
async fn every_file_comes_from_the_commit_the_download_began_with() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-moving"));
    put_model(&hub, 2, 1);
    let shards = weights(2);
    // main moves on while the download runs.
    let moves = OnStart(|| {
        hub.move_main(&"b".repeat(40));
        put_model(&hub, 2, 11);
    });
    home.download_mlx(&hub, &moves).await.unwrap();
    assert_eq!(read(&home, "config.json"), b"config.json 1");
    assert_eq!(read(&home, &shards[1]), body(40_000, 2));
    assert_eq!(manifest(&home).commit, Some("a".repeat(40)));

    // It moves between two runs: a part the repo still has goes on, one it
    // has replaced starts over.
    hub.fault(&shards[1], Fault::Cut(10_000));
    fails(&hub, &home).await;
    hub.move_main(&"c".repeat(40));
    put_stored(&hub, &shards[1], &body(40_000, 30));
    hub.take_fetched();
    download(&hub, &home).await;
    // tokenizer.json comes after the weights that were cut.
    assert_eq!(hub.take_fetched(), [shards[1].as_str(), "tokenizer.json"]);
    assert_eq!(read(&home, &shards[0]), body(40_000, 11));
    assert_eq!(read(&home, &shards[1]), body(40_000, 30));
    assert_eq!(manifest(&home).commit, Some("c".repeat(40)));
}

#[tokio::test]
async fn another_number_of_weight_files_leaves_none_of_the_old_ones() {
    for (before, after) in [(5, 3), (3, 5)] {
        let (hub, home) = (Hub::start().await, Home::new("mlx-shards"));
        put_model(&hub, before, 1);
        // Several repos ship an index that names other files.
        hub.put(
            "model.safetensors.index.json",
            b"{\"weight_map\":{\"a\":\"gone.safetensors\"}}",
        );
        download(&hub, &home).await;
        put_model(&hub, after, 11);
        hub.fault(&weights(after)[2], Fault::Cut(10_000));
        fails(&hub, &home).await;
        let mut now = names(&home);
        now.retain(|name| !name.ends_with(".part"));
        assert_eq!(now, model_names(before, &[INDEX]));
        hub.fault(&weights(after)[2], None);
        let outcome = download(&hub, &home).await;
        assert_eq!(note(&outcome), None);
        assert_eq!(names(&home), model_names(after, &[INDEX]));
        let recorded: Vec<_> = manifest(&home).files.into_keys().collect();
        assert_eq!(recorded, names(&home));
    }
}

#[tokio::test]
async fn a_repo_that_is_no_whole_mlx_model_is_refused_before_anything_is_written() {
    let hub = Hub::start().await;
    put_model(&hub, 3, 1);
    let (home, empty) = (Home::new("mlx-refused"), Home::new("mlx-refused-first"));
    download(&hub, &home).await;
    let before = tree(&home);
    let refused = async |message: &str, installed: &str| {
        for (home, more) in [(&home, installed), (&empty, "")] {
            let error = fails(&hub, home).await;
            assert_eq!(error.detail(), message.replace("{installed}", more));
        }
        assert_eq!(tree(&home), before);
        assert!(!empty.target().exists());
        hub.take_fetched();
    };

    let unchanged = " Your installed model is unchanged.";
    for missing in [1, 3] {
        put_model(&hub, 3, 11);
        let name = &weights(3)[missing - 1];
        hub.remove(name);
        let message = format!("owner/repo is missing {name} (weight file {missing} of 3) on Hugging Face.{{installed}} Try again later.");
        refused(&message, unchanged).await;
    }

    put_model(&hub, 3, 11);
    hub.put("readme.md", b"another");
    refused("owner/repo lists README.md and readme.md, whose names differ only in upper and lower case. ion cannot keep both in an MLX model. Choose another repository.", "").await;
    hub.remove("readme.md");

    hub.remove("config.json");
    hub.put("original/config.json", b"{}");
    refused(
        "owner/repo is not an MLX model ion can run: it has no config.json at its top level.",
        "",
    )
    .await;
    hub.put("config.json", b"{}");
    for name in weights(3) {
        hub.remove(&name);
        put_stored(&hub, &format!("original/{name}"), b"elsewhere");
    }
    refused(
        "owner/repo is not an MLX model ion can run: it has no .safetensors file at its top level.",
        "",
    )
    .await;
}

/// List an index that names `files`.
fn put_index(hub: &Hub, files: &[&str]) {
    let map: BTreeMap<_, _> = files.iter().enumerate().collect();
    let index = serde_json::json!({ "metadata": {}, "weight_map": map });
    hub.put(INDEX, index.to_string().as_bytes());
}

const INDEX: &str = "model.safetensors.index.json";

#[tokio::test]
async fn an_index_explains_a_gap_only_when_it_names_exactly_the_weights() {
    // One weight file more than the names of the others say.
    let (hub, home) = (Hub::start().await, Home::new("mlx-odd-set"));
    put_model(&hub, 2, 1);
    let odd = "model-00003-of-00003.safetensors";
    put_stored(&hub, odd, &body(40_000, 3));
    let shards = weights(2);
    let missing = "is missing model-00001-of-00003.safetensors (weight file 1 of 3)";
    let refused = async |home: &Home| {
        let error = fails(&hub, home).await.detail();
        assert!(error.contains(missing), "{error}");
    };
    refused(&home).await;
    let inexact: [&[&str]; 4] = [
        &[&shards[0], &shards[1]],
        &[&shards[0], &shards[1], odd, "extra.safetensors"],
        &[odd],
        &[],
    ];
    for named in inexact {
        put_index(&hub, named);
        refused(&home).await;
    }
    // Every weight is there, but mlx_lm would not load them all.
    hub.put("extra.safetensors", b"x");
    put_index(&hub, inexact[1]);
    let error = error_json(fails(&hub, &home).await);
    assert_eq!(error["code"], "validation.failed");
    let text = "owner/repo keeps part of its weights in extra.safetensors, which MLX does not load. Choose another version of the model.";
    assert_eq!(error["message"], text);
    // A weight it leaves out may belong to another upload.
    put_index(&hub, &[&shards[0], "extra.safetensors"]);
    refused(&home).await;
    hub.remove("extra.safetensors");
    assert!(!home.target().exists());
    let exact = [&shards[0], &shards[1], odd];
    put_index(&hub, &exact);
    // An index that cannot be read says nothing about the weights.
    let unreadable = async || {
        let error = error_json(fails(&hub, &home).await);
        assert_eq!(error["code"], "upstream.unavailable");
        let text = "The weight index of owner/repo could not be read from Hugging Face. Check your connection and retry the download.";
        assert_eq!(error["message"], text);
    };
    hub.put(INDEX, b"<html>");
    unreadable().await;
    put_index(&hub, &exact);
    hub.fault(INDEX, Fault::Cut(5));
    unreadable().await;
    hub.fault(INDEX, None);
    download(&hub, &home).await;
    assert_eq!(names(&home), model_names(2, &[odd, INDEX]));
    assert!(already_present(&download(&hub, &home).await));
}

/// The old set is whole and indexed, and half of a new one is there already:
/// mlx_lm would load both.
#[tokio::test]
async fn a_repo_in_the_middle_of_an_upload_is_refused() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-upload"));
    put_model(&hub, 3, 1);
    let old = weights(3);
    put_index(&hub, &[&old[0], &old[1], &old[2]]);
    download(&hub, &home).await;
    let before = tree(&home);
    for name in &weights(5)[..2] {
        put_stored(&hub, name, &body(40_000, 11));
    }
    let error = fails(&hub, &home).await.detail();
    assert_eq!(error, "owner/repo is missing model-00003-of-00005.safetensors (weight file 3 of 5) on Hugging Face. Your installed model is unchanged. Try again later.");
    assert_eq!(tree(&home), before);
}

#[tokio::test]
async fn weight_files_numbered_from_zero_and_sets_in_subfolders_are_no_gap() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-zero"));
    hub.put("config.json", b"{}");
    for i in 0..3 {
        put_stored(&hub, &format!("model-0000{i}-of-00003.safetensors"), b"w");
    }
    put_stored(&hub, "extra/x-00001-of-00002.safetensors", b"x");
    // mlx_lm loads no file of such a name.
    put_stored(&hub, "consolidated-00001-of-00002.safetensors", b"x");
    download(&hub, &home).await;
    hub.remove("model-00001-of-00003.safetensors");
    let error = fails(&hub, &home).await.detail();
    assert!(
        error.contains("missing model-00001-of-00003.safetensors (weight file 2 of 3)"),
        "{error}"
    );
}

#[tokio::test]
async fn the_users_files_survive_an_update() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-users"));
    put_model(&hub, 2, 1);
    download(&hub, &home).await;
    let mine: [(&str, &[u8]); 4] = [
        ("notes.txt", b"my notes"),
        ("adapters/adapters.safetensors", b"my adapter"),
        ("adapters.safetensors", b"my other adapter"),
        ("config.json.before-update", b"from an earlier update"),
    ];
    fs::create_dir(home.target().join("adapters")).unwrap();
    installed(&home, &mine, None);
    fs::write(home.target().join("config.json"), b"my own configuration").unwrap();

    // The repo changes everything else: the edited file stays in use.
    put_model(&hub, 2, 11);
    hub.put("config.json", b"config.json 1");
    let outcome = download(&hub, &home).await;
    assert_eq!(read(&home, "config.json"), b"my own configuration");
    assert_eq!(read(&home, &weights(2)[0]), body(40_000, 11));
    assert!(note(&outcome)
        .unwrap()
        .contains(": config.json.before-update (1 KB)."));

    // The repo changes it too: it is kept aside.
    put_model(&hub, 2, 11);
    let outcome = download(&hub, &home).await;
    assert_eq!(read(&home, "config.json"), b"config.json 11");
    let aside = "config.json.before-update-2";
    assert_eq!(read(&home, aside), b"my own configuration");
    assert!(note(&outcome).unwrap().contains(aside));
    for (name, content) in mine {
        assert_eq!(read(&home, name), content, "{name}");
    }
    let mut more: Vec<&str> = mine.iter().map(|(name, _)| *name).collect();
    more.extend([aside, "adapters"]);
    assert_eq!(names(&home), model_names(2, &more));
}

#[tokio::test]
async fn a_model_from_before_this_version_keeps_what_ion_cannot_prove() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-before"));
    put_model(&hub, 2, 11);
    let (same, changed) = (&weights(2)[0], &weights(2)[1]);
    // One weight and the tokenizer are what the repo has now.
    let (new, old) = (body(40_000, 11), body(40_000, 1));
    let folder: [(&str, &[u8]); 7] = [
        ("config.json", b"config.json 1"),
        ("tokenizer.json", b"tokenizer.json 11"),
        (same, &new),
        (changed, &old),
        ("model-00003-of-00003.safetensors", b"of another version"),
        ("chat_template.jinja", b"of another version"),
        ("notes.txt", b"mine"),
    ];
    installed(&home, &folder, None);
    // A first run that fails leaves a manifest, which proves no old file.
    hub.fault(changed, Fault::Cut(10_000));
    fails(&hub, &home).await;
    for (name, content) in folder {
        assert_eq!(read(&home, name), content, "{name}");
    }
    hub.fault(changed, None);
    let outcome = download(&hub, &home).await;
    let mut expected = model_names(2, &["notes.txt"]);
    let aside = [
        "chat_template.jinja",
        "config.json",
        changed,
        "model-00003-of-00003.safetensors",
    ];
    expected.extend(aside.map(|name| format!("{name}.before-update")));
    expected.sort();
    assert_eq!(names(&home), expected);
    assert_eq!(read(&home, &format!("{changed}.before-update")), old);
    assert_eq!(read(&home, changed), body(40_000, 12));
    let text = note(&outcome).unwrap();
    assert!(text.contains(" and 1 more (41 KB)"), "{text}");
}

#[tokio::test]
async fn an_up_to_date_folder_is_never_rearranged() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-current"));
    put_model(&hub, 2, 1);
    let shards = weights(2);
    let parts = [body(40_000, 1), body(40_000, 2)];
    let folder: [(&str, &[u8]); 7] = [
        ("config.json", b"config.json 1"),
        ("tokenizer.json", b"tokenizer.json 1"),
        ("README.md", b"README.md 1"),
        (&shards[0], &parts[0]),
        (&shards[1], &parts[1]),
        ("model-mine.safetensors", b"mine"),
        ("chat_template.jinja", b"mine"),
    ];
    installed(&home, &folder, None);
    let before = model(&home);
    let outcome = download(&hub, &home).await;
    assert!(already_present(&outcome) && note(&outcome).is_none());
    assert!(hub.take_fetched().is_empty());
    assert_eq!(model(&home), before);

    // With the next version, mlx_lm would load the first of them too. ion
    // knows this folder now, so the second is the user's.
    put_model(&hub, 2, 11);
    let outcome = download(&hub, &home).await;
    let aside = "model-mine.safetensors.before-update";
    assert!(note(&outcome).unwrap().contains(aside));
    assert_eq!(
        names(&home),
        model_names(2, &[aside, "chat_template.jinja"])
    );
}

/// An earlier version of ion left the shards of two versions side by side.
#[tokio::test]
async fn weights_of_another_set_leave_a_folder_that_is_otherwise_current() {
    let whole = "model.safetensors".to_string();
    let stale = |count: usize| weights(count).swap_remove(0);
    // As from a set counted from zero, and one numbered without zeros.
    let [from_zero, short] = ["00000-of-00002", "1-of-2"].map(|n| format!("model-{n}.safetensors"));
    for (single, stale) in [
        (false, stale(3)),
        (true, stale(2)),
        (false, whole),
        (false, from_zero),
        (false, short),
    ] {
        let (hub, home) = (Hub::start().await, Home::new("mlx-mixed"));
        let count = if single { 0 } else { 2 };
        put_model(&hub, count, 1);
        if single {
            put_stored(&hub, "model.safetensors", b"all of it");
        }
        let mixed = Home::new("mlx-mixed-before");
        download(&hub, &mixed).await;
        fs::rename(mixed.target(), home.target()).unwrap();
        fs::remove_file(home.target().join(MANIFEST)).unwrap();
        let stale = stale.as_str();
        let other = "model-mine-00001-of-00009.safetensors";
        let more: [(&str, &[u8]); 4] = [
            (stale, b"old"),
            (other, b"mine"),
            ("model-mine.safetensors", b"mine"),
            ("chat_template.jinja", b"mine"),
        ];
        installed(&home, &more, None);
        let before = model(&home);
        serve_model(&home, Some(&home.target())).await;
        let error = fails(&hub, &home).await.detail();
        assert!(
            error.starts_with("owner/repo is up to date, but its folder holds files that do not belong to it, and the model is in use: "),
            "{error}"
        );
        assert_eq!(model(&home), before);
        serve_model(&home, None).await;

        hub.take_fetched();
        let outcome = download(&hub, &home).await;
        assert!(!already_present(&outcome));
        assert!(hub.take_fetched().is_empty());
        let aside = format!("{stale}.before-update");
        assert!(note(&outcome)
            .unwrap()
            .contains(&format!(": {aside} (1 KB).")));
        let mut expected = before;
        for (name, _) in &mut expected {
            if name == stale {
                *name = aside.clone();
            }
        }
        expected.sort();
        assert_eq!(model(&home), expected);
        assert!(already_present(&download(&hub, &home).await));
    }
}

#[tokio::test]
async fn files_the_repo_dropped_go_when_they_are_ions_own() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-dropped"));
    put_model(&hub, 1, 1);
    let dropped = ["a.json", "b.json", "c.json", "sub/d.json"];
    for name in dropped {
        hub.put(name, name.as_bytes());
    }
    download(&hub, &home).await;
    fs::write(home.target().join("b.json"), b"edited since").unwrap();
    fs::remove_file(home.target().join("c.json")).unwrap();
    for name in dropped {
        hub.remove(name);
    }
    hub.take_fetched();
    let outcome = download(&hub, &home).await;
    assert!(!already_present(&outcome));
    assert!(hub.take_fetched().is_empty());
    let aside = "b.json.before-update";
    assert_eq!(names(&home), model_names(1, &[aside]));
    assert_eq!(read(&home, aside), b"edited since");
    // The user's own file of a name the repo once had.
    fs::write(home.target().join("c.json"), b"mine").unwrap();
    assert!(already_present(&download(&hub, &home).await));
    assert_eq!(read(&home, "c.json"), b"mine");
}

#[tokio::test]
async fn a_model_in_use_is_switched_only_after_its_server_stopped() {
    for loaded in ["", "model-00001-of-00002.safetensors"] {
        let (hub, home) = (Hub::start().await, Home::new("mlx-served"));
        put_model(&hub, 2, 1);
        download(&hub, &home).await;
        let old = model(&home);
        put_model(&hub, 2, 11);
        let file = match loaded {
            "" => home.target(),
            name => home.target().join(name),
        };
        serve_model(&home, Some(&file)).await;
        let error = error_json(fails(&hub, &home).await);
        assert_eq!(error["code"], "conflict");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.starts_with("The new version of owner/repo is downloaded and checked, but the model is in use: "),
            "{message}"
        );
        let now = model(&home);
        assert!(old.iter().all(|file| now.contains(file)), "{loaded}");

        serve_model(&home, None).await;
        hub.take_fetched();
        let sink = RecordingSink::default();
        let result = home.download_mlx(&hub, &sink).await;
        result.unwrap_or_else(|error| failed(&hub, &error));
        assert!(hub.take_fetched().is_empty());
        assert_eq!(hashed(&sink), 0);
        assert_eq!(read(&home, "config.json"), b"config.json 11");
    }
}

#[tokio::test]
async fn a_file_renamed_only_in_case_is_not_lost() {
    for content in ["the same", "a new one"] {
        let (hub, home) = (Hub::start().await, Home::new("mlx-case"));
        put_model(&hub, 1, 1);
        hub.put("Extra/Vocab.json", b"the same");
        download(&hub, &home).await;
        hub.remove("Extra/Vocab.json");
        hub.put("extra/vocab.json", content.as_bytes());
        let outcome = download(&hub, &home).await;
        assert_eq!(note(&outcome), None);
        assert_eq!(read(&home, "extra/vocab.json"), content.as_bytes());
        let mut files = names(&home);
        files.retain(|name| name.to_lowercase().ends_with("vocab.json"));
        assert_eq!(files.len(), 1, "{files:?}");
        let recorded: Vec<_> = manifest(&home).files.into_keys().collect();
        assert_eq!(recorded, model_names(1, &["extra/vocab.json"]));
        assert!(already_present(&download(&hub, &home).await));
    }
}

#[tokio::test]
async fn an_unproven_weight_renamed_only_in_case_is_kept_aside_once() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-case-weight"));
    hub.put("config.json", b"{}");
    put_stored(&hub, "model-a.safetensors", b"new weights");
    let old: [(&str, &[u8]); 2] = [
        ("config.json", b"{}"),
        ("model-A.safetensors", b"old weights!"),
    ];
    installed(&home, &old, None);
    download(&hub, &home).await;
    assert_eq!(read(&home, "model-a.safetensors"), b"new weights");
    let files = names(&home);
    assert_eq!(files.len(), 3, "{files:?}");
    let aside = files.iter().find(|name| name.ends_with(".before-update"));
    assert_eq!(read(&home, aside.unwrap()), b"old weights!");
}

#[tokio::test]
async fn the_whole_folder_counts_as_being_written() {
    struct Watch(PathBuf, Mutex<BTreeSet<bool>>);
    impl EventSink for Watch {
        fn emit(&self, event: IonEvent) {
            if !matches!(event, IonEvent::DownloadFinished(_)) {
                self.1.lock().unwrap().insert(is_downloading(&self.0));
            }
        }
    }
    let (hub, home) = (Hub::start().await, Home::new("mlx-writing"));
    put_model(&hub, 2, 1);
    let sink = Watch(home.target(), Mutex::default());
    home.download_mlx(&hub, &sink).await.unwrap();
    assert_eq!(*sink.1.lock().unwrap(), BTreeSet::from([true]));
    assert!(!is_downloading(&home.target()));
}

#[tokio::test]
async fn an_mlx_file_is_never_written_beyond_its_listed_size() {
    let name = &weights(1)[0];
    for declared in [true, false] {
        let (hub, home) = (Hub::start().await, Home::new("mlx-budget"));
        put_model(&hub, 1, 1);
        download(&hub, &home).await;
        put_stored(&hub, name, &body(30_000, 11));
        let extra = 40_000;
        hub.fault(name, Fault::Oversize { extra, declared });
        let error = fails(&hub, &home).await.detail();
        assert!(error.contains("admitted"), "{error}");
        let part = home.target().join(format!("{name}.part"));
        assert!(fs::metadata(part).map_or(0, |meta| meta.len()) <= 30_000);
        assert_eq!(read(&home, name), body(40_000, 1));
    }
}

#[tokio::test]
async fn an_mlx_download_needs_known_sizes_and_room_before_it_writes() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-room"));
    put_model(&hub, 1, 1);
    let env = Env {
        whole_folder: true,
        available: |_| Ok(DISK_HEADROOM),
        ..home.env(&hub)
    };
    let (sink, cancel) = (RecordingSink::default(), Arc::new(AtomicBool::new(false)));
    let result = do_download(&env, &sink, stub_hub::REPO, None, None, None, &cancel).await;
    let error = result.unwrap_err().detail();
    assert!(error.contains("Not enough disk space"), "{error}");
    hub.put_listed(
        "big.json",
        b"{}",
        serde_json::json!({ "oid": "o", "size": null }),
    );
    let error = fails(&hub, &home).await.detail();
    assert!(
        error.contains("did not report the size of big.json"),
        "{error}"
    );
    assert!(!home.target().exists() && hub.take_fetched().is_empty());
}

/// The rows Home shows for the models folder of `home` on a Mac: the path
/// below the model folder, the state, whether it downloads, and the size.
fn rows(home: &Home) -> Vec<(String, Option<String>, bool, u64)> {
    let entries = mlx_folder::mlx_entries(&home.dir.path().join("models")).unwrap();
    let row = |entry: ModelEntry| {
        assert_eq!(entry.name, "owner__repo");
        let path = Path::new(&entry.path).strip_prefix(home.target()).unwrap();
        let path = path.to_string_lossy().replace('\\', "/");
        let size = entry.size_bytes;
        (path, entry.incomplete, entry.downloading, size)
    };
    entries.into_iter().map(row).collect()
}

fn state(text: &str) -> Option<String> {
    Some(text.into())
}

/// The bytes of the files whose names `wanted` accepts.
fn bytes(home: &Home, wanted: impl Fn(&str) -> bool) -> u64 {
    let files = tree(home).into_iter().filter(|(name, _)| wanted(name));
    files
        .map(|(_, content)| content.unwrap_or_default().len() as u64)
        .sum()
}

/// Cancel an MLX download at its first weight, and return the rows then.
async fn cancelled_at_the_weights(hub: &Hub, home: &Home) -> Vec<(String, Option<String>, bool)> {
    let first = weights(2)[0].clone();
    hub.fault(&first, Fault::Stall(10_000));
    let env = Env {
        whole_folder: true,
        ..home.env(hub)
    };
    let part = format!("{first}.part");
    let mut seen = Vec::new();
    cancel_at(home, &env, None, &part, 10_000, || seen = rows(home)).await;
    hub.fault(&first, None);
    seen.into_iter()
        .map(|(path, text, busy, _)| (path, text, busy))
        .collect()
}

#[tokio::test]
async fn rows_tell_what_can_be_started_from_what_is_unfinished() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-rows"));
    put_model(&hub, 2, 1);
    let seen = cancelled_at_the_weights(&hub, &home).await;
    assert_eq!(seen, [(String::new(), state("still downloading"), true)]);
    let all = bytes(&home, |_| true);
    let cut_off = (String::new(), state("download cut off"), false, all);
    assert_eq!(rows(&home), [cut_off]);

    download(&hub, &home).await;
    let ready = (String::new(), None, false, bytes(&home, |_| true));
    assert_eq!(rows(&home), [ready]);

    put_model(&hub, 2, 11);
    let first = "README.md.part".to_string();
    let text = "update still downloading; the installed version still works";
    let seen = cancelled_at_the_weights(&hub, &home).await;
    assert_eq!(
        seen,
        [
            (String::new(), None, true),
            (first.clone(), state(text), true)
        ]
    );
    let is_part = |name: &str| name.ends_with(".part");
    let text = "update cut off; the installed version still works";
    let update = (first, state(text), false, bytes(&home, is_part));
    let ready = (
        String::new(),
        None,
        false,
        bytes(&home, |name| !is_part(name)),
    );
    assert_eq!(rows(&home), [ready, update]);

    // A delete's staging folder is no model, whatever it holds.
    let staging = home.dir.path().join("models/.ion-llm-delete-1-0");
    fs::create_dir(&staging).unwrap();
    for name in ["config.json", "model.safetensors"] {
        fs::write(staging.join(name), b"x").unwrap();
    }
    assert_eq!(rows(&home).len(), 2);
    fs::remove_dir_all(&staging).unwrap();

    // Of a linked folder only the link can be deleted.
    let elsewhere = home.dir.path().join("elsewhere");
    fs::rename(home.target(), &elsewhere).unwrap();
    let link = home.dir.path().join("models").join("owner__repo");
    delete_plan::tests::link_folder(&elsewhere, &link);
    let linked = rows(&home);
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].1, None);
}

/// Before a download has finished here, no one knows whether the model works.
#[tokio::test]
async fn an_update_of_a_model_ion_never_finished_is_no_promise_that_it_works() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-rows-before"));
    put_model(&hub, 2, 11);
    let old: [(&str, &[u8]); 2] = [("config.json", b"old"), ("model.safetensors", b"old")];
    installed(&home, &old, None);
    let part = "README.md.part".to_string();
    let ready = |busy| (String::new(), None, busy);
    let seen = cancelled_at_the_weights(&hub, &home).await;
    let running = (part.clone(), state("still downloading"), true);
    assert_eq!(seen, [ready(true), running]);
    let now: Vec<_> = rows(&home)
        .into_iter()
        .map(|(p, s, d, _)| (p, s, d))
        .collect();
    assert_eq!(
        now,
        [ready(false), (part, state("download cut off"), false)]
    );
}

/// Links that lead back up would be followed again and again.
#[test]
fn a_folder_of_links_does_not_hold_up_the_list() {
    let dir = test_dirs::TempDir::new("mlx-loop");
    let models = dir.path().join("models");
    for (folder, files) in [
        ("notes", &[][..]),
        ("m", &["config.json", "model.safetensors"]),
    ] {
        let folder = models.join(folder);
        fs::create_dir_all(&folder).unwrap();
        for name in files {
            fs::write(folder.join(name), b"1234").unwrap();
        }
        for link in ["a", "b", "c"] {
            delete_plan::tests::link_folder(&models, &folder.join(link));
        }
    }
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(mlx_folder::mlx_entries(&models)));
    let listed = receive.recv_timeout(Duration::from_secs(10));
    let listed = listed.expect("the list took too long").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!((&*listed[0].name, listed[0].size_bytes), ("m", 8));
}

/// The plan Home would show for the row at `path` below the model folder.
fn plan_row(home: &Home, path: &str) -> IonResult<DeletePlan> {
    let models = home.dir.path().join("models");
    let listed = mlx_folder::mlx_entries(&models).unwrap();
    let at = |entry: &&ModelEntry| Path::new(&entry.path) == home.target().join(path);
    let row = listed.iter().find(at).unwrap();
    delete_plan::plan(&models, &row.path, &listed).map(|planned| planned.plan)
}

fn delete_row(home: &Home, path: &str, include_optional: bool) -> DeletePlan {
    let plan = plan_row(home, path).unwrap();
    let models = home.dir.path().join("models");
    let listed = mlx_folder::mlx_entries(&models).unwrap();
    delete_plan::delete_listed_model(&models, &plan.model, &listed, &plan.id, include_optional)
        .unwrap();
    plan
}

/// The planned paths below the model folder.
fn planned(files: &[PlanFile]) -> Vec<&str> {
    let paths = files
        .iter()
        .map(|file| file.path.strip_prefix("owner__repo/"));
    paths.collect::<Option<_>>().unwrap()
}

#[tokio::test]
async fn deleting_an_unfinished_update_leaves_the_installed_model() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-drop-update"));
    put_model(&hub, 2, 1);
    hub.put("a/vocab.json", b"a 1");
    download(&hub, &home).await;
    fs::write(home.target().join("mine.part"), b"not ion's").unwrap();
    let before = model(&home);
    put_model(&hub, 2, 11);
    hub.put("a/vocab.json", b"a 11");
    hub.put("b/new.json", b"b 11");
    hub.fault(&weights(2)[1], Fault::Cut(10_000));
    fails(&hub, &home).await;

    let writing = Writing::new(&home.target());
    for path in ["", "README.md.part"] {
        let error = plan_row(&home, path).unwrap_err().detail();
        assert!(error.contains("is still downloading"), "{error}");
    }
    drop(writing);
    let plan = delete_row(&home, "README.md.part", false);
    let part = |name: &String| format!("{name}.part");
    let shards: Vec<String> = weights(2).iter().map(part).collect();
    let parts = [
        "README.md.part",
        "a/vocab.json.part",
        "b/new.json.part",
        "config.json.part",
        &shards[0],
        &shards[1],
    ];
    assert_eq!(planned(&plan.remove), parts);
    assert!(plan.optional.is_empty() && plan.keep.is_empty());
    assert_eq!(model(&home), before);
    assert_eq!(rows(&home).len(), 1);
    // The update can still be made.
    hub.fault(&weights(2)[1], None);
    download(&hub, &home).await;
    assert_eq!(read(&home, "a/vocab.json"), b"a 11");
}

#[tokio::test]
async fn deleting_an_unfinished_first_download_leaves_no_folder() {
    for cut in [&weights(2)[0], "a/vocab.json"] {
        let (hub, home) = (Hub::start().await, Home::new("mlx-drop-first"));
        put_model(&hub, 2, 1);
        hub.put("a/vocab.json", b"a 1");
        hub.fault(cut, Fault::Cut(2));
        fails(&hub, &home).await;
        assert!(exists(&home, &format!("{cut}.part")));
        let plan = delete_row(&home, "", false);
        assert!(plan.optional.is_empty() && plan.keep.is_empty(), "{cut}");
        assert!(!home.target().exists(), "{cut}");
    }
}

#[tokio::test]
async fn deleting_a_model_takes_what_ion_can_prove_and_keeps_the_rest() {
    let (hub, home) = (Hub::start().await, Home::new("mlx-delete"));
    put_model(&hub, 2, 1);
    hub.put("a/vocab.json", b"a 1");
    hub.put("a/other.json", b"a 1");
    download(&hub, &home).await;
    let mine: [(&str, &[u8]); 3] = [
        ("config.json", b"my own configuration"),
        ("model.safetensors.before-update", b"old weights"),
        ("a/other.json", b"edited since"),
    ];
    installed(&home, &mine, None);
    let plan = delete_row(&home, "", false);
    let shards = weights(2);
    assert_eq!(
        planned(&plan.remove),
        [
            "README.md",
            "a/vocab.json",
            &shards[0],
            &shards[1],
            "tokenizer.json"
        ]
    );
    assert_eq!(planned(&plan.optional), ["config.json"]);
    assert_eq!(
        planned(&plan.keep),
        ["a/other.json", "model.safetensors.before-update"]
    );
    assert_eq!(plan.keep[1].bytes, Some(11));
    for (name, content) in mine {
        assert_eq!(read(&home, name), content);
    }
    assert_eq!(names(&home).len(), 4);
    assert!(rows(&home).is_empty());
}

/// An update stopped after its old files moved out, one of which is lost:
/// nothing can bring the old version back.
#[tokio::test]
async fn a_model_no_recovery_can_put_back_can_be_deleted_or_downloaded() {
    for readable in [true, false] {
        for delete in [true, false] {
            let what = format!("readable {readable}, delete {delete}");
            let (hub, home) = (Hub::start().await, Home::new("mlx-stuck"));
            put_model(&hub, 2, 1);
            download(&hub, &home).await;
            let (dir, shards) = (home.target(), weights(2));
            fs::write(dir.join("config.json"), b"my own configuration").unwrap();
            let changes = [
                ("config.json", switch::Change::Hold),
                (&*shards[0], switch::Change::Retire),
                ("tokenizer.json", switch::Change::Retire),
                // The undo goes backwards, and stops at this one.
                (&*shards[1], switch::Change::Retire),
            ];
            let journal = switch::Journal::new(&dir, &changes, manifest(&home)).unwrap();
            let journal = match readable {
                true => serde_json::to_vec(&journal).unwrap(),
                false => b"{".to_vec(),
            };
            fs::write(dir.join(".ion-llm-update.json"), journal).unwrap();
            let out = |name: &str| dir.join(format!("{name}.ion-old"));
            for (name, _) in changes {
                fs::rename(dir.join(name), out(name)).unwrap();
            }
            fs::remove_file(out(&shards[1])).unwrap();
            let root = &home.state.data_root;
            switch::settle_all(root, &home.dir.path().join("models"), switch::settle);
            let text = "update interrupted; ion could not undo it yet";
            let size = bytes(&home, |_| true);
            assert_eq!(
                rows(&home),
                [(String::new(), state(text), false, size)],
                "{what}"
            );
            mlx_folder::refuse_incomplete(&dir).unwrap_err();

            if delete {
                let plan = delete_row(&home, "", false);
                let optional = match readable {
                    true => vec!["config.json.ion-old"],
                    false => vec!["config.json.ion-old", "tokenizer.json.ion-old"],
                };
                assert_eq!(planned(&plan.optional), optional, "{what}");
                assert!(plan.keep.is_empty(), "{what}");
                assert_eq!(names(&home), optional, "{what}");
                assert!(rows(&home).is_empty(), "{what}");
            } else {
                download(&hub, &home).await;
                assert_eq!(rows(&home).len(), 1, "{what}");
                assert_eq!(rows(&home)[0].1, None, "{what}");
                let kept = "config.json.before-update";
                assert_eq!(read(&home, kept), b"my own configuration", "{what}");
            }
        }
    }
}

#[test]
fn a_model_folder_starts_only_when_it_is_whole() {
    let dir = test_dirs::TempDir::new("mlx-gate");
    let model = dir.path().join("owner__repo");
    let check = |path: &Path| mlx_folder::refuse_incomplete(path);
    // The engine names what is not there, and a file is not judged here.
    check(&model).unwrap();
    fs::create_dir(&model).unwrap();
    let refusal = "owner__repo is not complete, so it cannot be started. Download it again, or delete it under Your models on Home.";
    for (there, lacks) in [
        ("model.safetensors", "config.json"),
        ("config.json", "model.safetensors"),
    ] {
        fs::write(model.join(there), b"{}").unwrap();
        assert_eq!(check(&model).unwrap_err().detail(), refusal, "no {lacks}");
        fs::remove_file(model.join(there)).unwrap();
    }
    fs::write(model.join("config.json"), b"{}").unwrap();
    fs::write(model.join("model.safetensors"), b"w").unwrap();
    check(&model).unwrap();
    assert!(is_mlx_model_dir(&model));
    fs::write(model.join(".ion-llm-update.json"), b"{}").unwrap();
    assert_eq!(check(&model).unwrap_err().detail(), refusal);
    assert!(!is_mlx_model_dir(&model));
    check(&model.join("model.safetensors")).unwrap();
}
