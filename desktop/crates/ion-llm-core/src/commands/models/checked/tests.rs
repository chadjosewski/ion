//! What a download fetches together, and what it leaves out, from the listing
//! alone. The whole downloads are in `download_tests`.

use super::*;
use crate::commands::models::test_dirs::TempDir;

/// `paths` as a repo lists them, going into `target`.
fn listed<'a>(target: &Path, paths: &[&'a str]) -> Vec<PlannedFile<'a>> {
    let file = |path: &&'a str| PlannedFile {
        repo_path: path,
        local: local_path_for(target, path).unwrap(),
        size: Some(1),
        oid: None,
        digest: None,
    };
    paths.iter().map(file).collect()
}

/// `paths` going into a folder that is not there.
fn planned<'a>(paths: &[&'a str]) -> Vec<PlannedFile<'a>> {
    listed(Path::new("no such folder"), paths)
}

fn paths<'a>(files: &[PlannedFile<'a>]) -> Vec<&'a str> {
    files.iter().map(|file| file.repo_path).collect()
}

#[test]
fn the_shards_of_a_set_change_together_lowest_first() {
    let files = planned(&[
        "a/Big-00003-of-00003.gguf",
        "README.md",
        "b/Big-00002-of-00003.gguf",
        "a/Big-00001-of-00003.gguf",
        "Single.gguf",
        "b/Big-00001-of-00003.gguf",
        "a/Big-00002-of-00003.gguf",
        "b/Big-00003-of-00003.gguf",
        "a/Big-00001-of-00002.gguf",
        "a/Other-00001-of-00003.gguf",
    ]);
    // A set is one folder, one name and one count, where its first file is.
    let expected: [&[usize]; 6] = [&[3, 6, 0], &[1], &[5, 2, 7], &[4], &[8], &[9]];
    assert_eq!(units(&files), expected);
    assert!(units(&[]).is_empty());
}

#[test]
fn a_quant_keeps_its_complete_sets_and_names_the_others() {
    let whole = [
        "Big-Q4_K_M-00002-of-00002.gguf",
        "README.md",
        "Big-Q4_K_M-00001-of-00002.gguf",
    ];
    let mut files = planned(&whole);
    let notes = leave_out_incomplete_sets("owner/repo", &mut files, false).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(paths(&files), whole);

    let mut files = planned(&[
        "Big-Q4_K_M-00003-of-00003.gguf",
        "Big-Q4_K_M-00001-of-00002.gguf",
        "README.md",
        "Big-Q4_K_M-00002-of-00003.gguf",
        "Big-Q4_K_M-00002-of-00002.gguf",
        "Old-Q4_K_M-00001-of-00002.gguf",
    ]);
    let notes = leave_out_incomplete_sets("owner/repo", &mut files, false).unwrap();
    // Each set by its lowest shard there is.
    let note = |name: &str| {
        format!("{name} is part of an incomplete set on Hugging Face, so ion did not download it.")
    };
    assert_eq!(
        notes,
        [
            note("Big-Q4_K_M-00002-of-00003.gguf"),
            note("Old-Q4_K_M-00001-of-00002.gguf")
        ]
    );
    assert_eq!(
        paths(&files),
        [
            "Big-Q4_K_M-00001-of-00002.gguf",
            "README.md",
            "Big-Q4_K_M-00002-of-00002.gguf"
        ]
    );
}

#[test]
fn a_whole_repo_with_an_incomplete_set_is_refused() {
    let listing = [
        "Big-00001-of-00003.gguf",
        "Big-00003-of-00003.gguf",
        "Single.gguf",
    ];
    let mut files = planned(&listing);
    let error = leave_out_incomplete_sets("owner/repo", &mut files, true).unwrap_err();
    assert_eq!(
        error.detail(),
        "owner/repo is missing Big-00002-of-00003.gguf (weight file 2 of 3) on Hugging Face. Try again later, or enter a quant to download a complete set."
    );
    assert_eq!(paths(&files), listing);

    let mut files = planned(&["Single.gguf", "Big-00001-of-00001.gguf"]);
    let notes = leave_out_incomplete_sets("owner/repo", &mut files, true).unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(files.len(), 2);
}

/// Metadata alone is no model. The missing file is named as the others are,
/// with as many digits.
#[test]
fn a_quant_with_nothing_but_incomplete_sets_is_refused() {
    for (there, missing) in [
        (
            ["Big-00001-of-00003.gguf", "Big-00003-of-00003.gguf"],
            "Big-00002-of-00003.gguf (weight file 2 of 3)",
        ),
        (
            ["Big-00011-of-00012.gguf", "Big-00012-of-00012.gguf"],
            "Big-00001-of-00012.gguf (weight file 1 of 12)",
        ),
        (
            ["Big-1-of-3.gguf", "Big-2-of-3.gguf"],
            "Big-3-of-3.gguf (weight file 3 of 3)",
        ),
        // Of two sets, the first is named.
        (
            ["Big-01-of-02.gguf", "Old-02-of-02.gguf"],
            "Big-02-of-02.gguf (weight file 2 of 2)",
        ),
    ] {
        let mut files = planned(&["README.md", there[0], there[1]]);
        let error = leave_out_incomplete_sets("owner/repo", &mut files, false).unwrap_err();
        assert_eq!(
            error.detail(),
            format!("owner/repo is missing {missing} on Hugging Face. Try again later.")
        );
    }
}

/// Which half runs is up to the disk of the temporary folder: the first on
/// Windows and, as a rule, macOS, the second on Linux.
#[test]
fn names_that_differ_only_in_case_are_kept_apart_where_the_disk_does_not() {
    let dir = TempDir::new("names-apart");
    let one_file = ignores_case(dir.path()).unwrap();
    if cfg!(windows) {
        assert!(one_file);
    }
    if cfg!(target_os = "linux") {
        assert!(!one_file);
    }

    let small = ["README.md", "M.gguf", "readme.md", "Readme.md", "other.md"];
    let mut files = listed(dir.path(), &small);
    keep_names_apart("owner/repo", dir.path(), &mut files).unwrap();
    if one_file {
        assert_eq!(paths(&files), ["README.md", "M.gguf", "other.md"]);
    } else {
        assert_eq!(paths(&files), small);
    }

    let weights = ["README.md", "Model.gguf", "readme.md", "model.GGUF"];
    let mut files = listed(dir.path(), &weights);
    let result = keep_names_apart("owner/repo", dir.path(), &mut files);
    if one_file {
        assert_eq!(
            result.unwrap_err().detail(),
            "owner/repo lists Model.gguf and model.GGUF, whose names differ only in upper and lower case. This disk cannot hold both. Choose a models folder on a disk that tells them apart, or another repository."
        );
    } else {
        result.unwrap();
    }
    assert_eq!(paths(&files), weights);
    // The probe left nothing behind.
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// The disk is asked only when two names differ in nothing but case.
#[test]
fn names_that_differ_need_no_look_at_the_disk() {
    let dir = TempDir::new("names-differ");
    let missing = dir.path().join("missing");
    let mut files = listed(&missing, &["README.md", "a/README.md", "M.gguf"]);
    keep_names_apart("owner/repo", &missing, &mut files).unwrap();
    assert_eq!(files.len(), 3);

    let mut files = listed(&missing, &["README.md", "readme.md"]);
    keep_names_apart("owner/repo", &missing, &mut files).unwrap_err();
}
