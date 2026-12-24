//! Whether a repo's listing is a whole MLX model. The whole downloads are in
//! `mlx_download_tests`.

use super::*;
use crate::commands::models::test_dirs::TempDir;

fn planned<'a>(paths: &[&'a str]) -> Vec<PlannedFile<'a>> {
    let file = |path: &&'a str| PlannedFile {
        repo_path: path,
        local: Path::new("no such folder").join(path),
        size: Some(1),
        oid: None,
        digest: None,
    };
    paths.iter().map(file).collect()
}

/// `check_repo` of a repo that lists `paths` and is not installed.
fn checked(paths: &[&str]) -> IonResult<Option<IonError>> {
    check_repo("owner/repo", Path::new("no such folder"), &planned(paths))
}

/// The gap `check_repo` finds in `config.json` and `weights`.
fn gap(weights: &[&str]) -> Option<String> {
    let paths = [&["config.json"], weights].concat();
    checked(&paths).unwrap().map(|gap| gap.detail())
}

#[test]
fn a_repo_needs_its_config_and_weights_at_the_top_level() {
    for (paths, missing) in [
        (
            &["model.safetensors", "original/config.json"][..],
            "config.json",
        ),
        (
            &["config.json", "original/model.safetensors", "model.gguf"][..],
            ".safetensors file",
        ),
        (&[][..], "config.json"),
    ] {
        assert_eq!(
            checked(paths).unwrap_err().detail(),
            format!(
                "owner/repo is not an MLX model ion can run: it has no {missing} at its top level."
            )
        );
    }
    assert!(checked(&["config.json", "Any.SafeTensors"])
        .unwrap()
        .is_none());
}

/// Whatever the disk: the folder may move to another one.
#[test]
fn names_that_differ_only_in_case_are_no_mlx_model() {
    let paths = [
        "config.json",
        "model.safetensors",
        "sub/Notes.md",
        "sub/notes.md",
    ];
    assert_eq!(
        checked(&paths).unwrap_err().detail(),
        "owner/repo lists sub/Notes.md and sub/notes.md, whose names differ only in upper and lower case. ion cannot keep both in an MLX model. Choose another repository."
    );
    assert!(
        checked(&["config.json", "model.safetensors", "sub/config.json"])
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_gap_in_the_numbers_of_the_weights_is_named() {
    let missing = |what: &str| {
        Some(format!(
            "owner/repo is missing {what} on Hugging Face. Try again later."
        ))
    };
    // Counted from one, and from zero.
    let one = [
        "model-00001-of-00003.safetensors",
        "model-00002-of-00003.safetensors",
        "model-00003-of-00003.safetensors",
    ];
    let zero = [
        "model-00000-of-00003.safetensors",
        "model-00001-of-00003.safetensors",
        "model-00002-of-00003.safetensors",
    ];
    assert_eq!(gap(&one), None);
    assert_eq!(gap(&zero), None);
    assert_eq!(
        gap(&[one[0], one[2]]),
        missing("model-00002-of-00003.safetensors (weight file 2 of 3)")
    );
    assert_eq!(
        gap(&one[..2]),
        missing("model-00003-of-00003.safetensors (weight file 3 of 3)")
    );
    assert_eq!(
        gap(&[zero[0], zero[2]]),
        missing("model-00001-of-00003.safetensors (weight file 2 of 3)")
    );
    // Without a file 0 the numbers count from one.
    assert_eq!(
        gap(&one[1..]),
        missing("model-00001-of-00003.safetensors (weight file 1 of 3)")
    );
    // The numbers are written as the others are.
    assert_eq!(
        gap(&["weights-1-of-2.safetensors"]),
        missing("weights-2-of-2.safetensors (weight file 2 of 2)")
    );
}

#[test]
fn only_the_weights_mlx_loads_can_have_a_gap() {
    assert_eq!(
        gap(&[
            "model.safetensors",
            "consolidated-00001-of-00002.safetensors",
            "extra/model-00001-of-00002.safetensors",
            "model-one-of-two.safetensors",
        ]),
        None
    );
    // Too large a count is no count of weight files.
    assert_eq!(gap(&["model-000001-of-100000.safetensors"]), None);
    assert_eq!(
        gap(&["model-00001-of-99999.safetensors"]).as_deref(),
        Some("owner/repo is missing model-00002-of-99999.safetensors (weight file 2 of 99999) on Hugging Face. Try again later.")
    );
}

#[test]
fn a_gap_says_that_the_installed_model_is_unchanged() {
    let dir = TempDir::new("mlx-gap");
    let files = planned(&["config.json", "model-00001-of-00002.safetensors"]);
    let gap = || {
        let gap = check_repo("owner/repo", dir.path(), &files).unwrap();
        gap.unwrap().detail()
    };
    let missing = "owner/repo is missing model-00002-of-00002.safetensors (weight file 2 of 2) on Hugging Face.";
    assert_eq!(gap(), format!("{missing} Try again later."));
    fs::write(dir.path().join("config.json"), b"{}").unwrap();
    fs::write(dir.path().join("model.safetensors"), b"w").unwrap();
    assert_eq!(
        gap(),
        format!("{missing} Your installed model is unchanged. Try again later.")
    );
}

/// What `judge_gap` says to a gap in a repo that lists `paths` and whose index
/// names `named`: the refusal, if one is left.
fn judged(paths: &[&str], named: &[&str]) -> Option<String> {
    let map: BTreeMap<_, _> = named.iter().enumerate().collect();
    let index = serde_json::json!({ "metadata": {}, "weight_map": map }).to_string();
    let gap = IonError::upstream("the gap".into(), true);
    let judged = judge_gap(gap, "owner/repo", index.as_bytes(), &planned(paths));
    judged.unwrap().map(|refusal| refusal.detail())
}

#[test]
fn an_index_settles_a_gap_only_when_it_names_exactly_the_weights() {
    let (one, two) = ("model-1-of-3.safetensors", "model-2-of-3.safetensors");
    let extra = "extra.safetensors";
    let gap = Some("the gap".to_string());
    let paths = ["config.json", one, two, extra, "sub/model.safetensors"];
    assert_eq!(judged(&paths, &[two, one, one]), None);
    // It names every weight, and a listed file that MLX does not load.
    for more in [extra, "sub/model.safetensors"] {
        assert_eq!(
            judged(&paths, &[one, two, more]),
            Some(format!("owner/repo keeps part of its weights in {more}, which MLX does not load. Choose another version of the model."))
        );
    }
    // It names a file the repo does not list, or not every weight.
    assert_eq!(judged(&paths, &[one, two, "gone.safetensors"]), gap);
    assert_eq!(judged(&paths, &[one, two, extra, "gone.safetensors"]), gap);
    assert_eq!(judged(&paths, &[one]), gap);
    assert_eq!(judged(&paths, &[one, extra]), gap);
    assert_eq!(judged(&paths, &[]), gap);
}

#[test]
fn an_index_that_is_none_settles_nothing() {
    let files = planned(&["config.json", "model-1-of-3.safetensors"]);
    let judged = |index: &[u8]| {
        let gap = IonError::upstream("the gap".into(), true);
        judge_gap(gap, "owner/repo", index, &files)
    };
    for index in [&b"<html>"[..], b"", b"[1]", br#"{"weight_map": ["x"]}"#] {
        assert!(
            judged(index).is_err(),
            "{:?}",
            String::from_utf8_lossy(index)
        );
    }
    // An index without a map names no weight.
    let refusal = judged(b"{}").unwrap().unwrap();
    assert_eq!(refusal.detail(), "the gap");
}

#[test]
fn a_model_changes_as_one_with_its_config_first() {
    let files = planned(&[
        "README.md",
        "sub/config.json",
        "model.safetensors",
        "config.json",
        "a.txt",
    ]);
    assert_eq!(unit(&files), [3, 0, 1, 2, 4]);
    assert_eq!(unit(&files[..3]), [0, 1, 2]);
}
