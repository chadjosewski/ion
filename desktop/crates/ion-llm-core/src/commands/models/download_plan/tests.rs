//! The steps of a plan, from a listing alone. Quant selection is tested in
//! `models`, and whole downloads in `download_tests`.

use super::*;

const REPO: &str = "owner/repo";

fn entry(path: &str, size: Option<u64>) -> HfTreeEntry {
    HfTreeEntry {
        entry_type: "file".into(),
        path: path.into(),
        size,
        oid: Some(format!("oid of {path}")),
        lfs: None,
        xet_hash: None,
    }
}

fn sized(sizes: &[Option<u64>]) -> Vec<PlannedFile<'static>> {
    let file = |&size: &Option<u64>| PlannedFile {
        repo_path: "Model.gguf",
        local: PathBuf::from("Model.gguf"),
        size,
        oid: None,
        digest: None,
    };
    sizes.iter().map(file).collect()
}

#[test]
fn metadata_alone_is_no_match_for_a_quant() {
    let readme = entry("README.md", Some(1));
    let named_like_one = entry("Model.gguf.md", Some(1));
    let weight = entry("sub/Model-Q4_K_M.GGUF", Some(1));
    assert!(!quant_selects_gguf(&[]));
    assert!(!quant_selects_gguf(&[&readme, &named_like_one]));
    assert!(quant_selects_gguf(&[&readme, &weight]));
}

#[test]
fn a_planned_file_keeps_what_the_repo_lists_and_goes_below_the_target() {
    let target = Path::new("models").join("owner__repo");
    let own = entry(".ion-llm-download.json", Some(2));
    let nested = entry("sub/Model.gguf", None);
    let readme = entry("README.md", Some(5));
    let files = planned_files(&[&own, &nested, &readme], &target, REPO).unwrap();

    let planned: Vec<_> = files
        .iter()
        .map(|f| (f.repo_path, f.local.clone(), f.size, f.oid))
        .collect();
    assert_eq!(
        planned,
        [
            (
                "sub/Model.gguf",
                target.join("sub").join("Model.gguf"),
                None,
                Some("oid of sub/Model.gguf")
            ),
            (
                "README.md",
                target.join("README.md"),
                Some(5),
                Some("oid of README.md")
            ),
        ]
    );
    // Only a small file's oid is the hash of its content.
    assert_eq!(files[0].digest, None);
    let blob = verify::Digest::GitBlob("oid of README.md".into());
    assert_eq!(files[1].digest, Some(blob));
}

#[test]
fn one_path_that_leaves_the_target_refuses_the_whole_plan() {
    let good = entry("Model.gguf", Some(1));
    for path in ["../evil.gguf", "/evil.gguf", ""] {
        let evil = entry(path, Some(1));
        let refused = planned_files(&[&good, &evil], Path::new("target"), REPO);
        assert_eq!(
            refused.err().expect(path).detail(),
            "Hugging Face lists an unsafe file path in owner/repo. Choose another repository."
        );
    }
}

#[test]
fn the_total_counts_every_listed_size_and_never_wraps() {
    assert_eq!(overall_total(&[]).unwrap(), 0);
    assert_eq!(overall_total(&sized(&[Some(2), None, Some(3)])).unwrap(), 5);
    let largest = sized(&[Some(u64::MAX - 1), Some(1)]);
    assert_eq!(overall_total(&largest).unwrap(), u64::MAX);
    let error = overall_total(&sized(&[Some(u64::MAX), Some(1)])).unwrap_err();
    assert_eq!(
        error.detail(),
        "The repository's total download size is too large to verify. Choose a smaller download."
    );
}

#[test]
fn only_the_plan_as_it_is_now_needs_no_review() {
    let target = Path::new("models").join("owner__repo");
    let files = sized(&[Some(2), Some(3)]);
    let decide = |commit: &str, total: u64, confirm: Option<&WholeRepoPlan>| {
        review_decision(REPO, &target, commit, &files, total, confirm)
    };

    let now = decide("commit", 5, None).expect("nothing is confirmed");
    let plan_id = whole_repo_plan_id(REPO, &target, "commit", &files);
    let expected = WholeRepoPlan {
        total_files: 2,
        total_bytes: 5,
        revision: "commit".into(),
        plan_id,
    };
    assert_eq!(now, expected);
    assert_eq!(decide("commit", 5, Some(&now)), None);

    // Any difference shows the current plan again, not the one sent.
    let others = [
        WholeRepoPlan {
            total_files: 3,
            ..now.clone()
        },
        WholeRepoPlan {
            total_bytes: 6,
            ..now.clone()
        },
        WholeRepoPlan {
            revision: "other".into(),
            ..now.clone()
        },
        WholeRepoPlan {
            plan_id: "other".into(),
            ..now.clone()
        },
    ];
    for other in &others {
        assert_eq!(decide("commit", 5, Some(other)).as_ref(), Some(&now));
    }
    let moved = decide("moved", 5, Some(&now)).expect("main moved");
    assert_eq!(moved.revision, "moved");
    assert_ne!(moved.plan_id, now.plan_id);
}
