//! Every write of a switch and of its recovery is made to fail once, and the
//! folder must hold exactly one version afterwards.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::*;
use crate::commands::models::test_dirs::TempDir;
use crate::commands::models::{delete_plan_sync, part_key, Stamp};
use crate::paths::root_tests::temp_root;
use crate::paths::store_lock::tests::{finish_child, spawn_child, wait_for};

type Files = BTreeMap<String, String>;

/// A model folder ready to switch.
struct Fixture {
    before: Files,
    journal: Journal,
    /// The file no engine starts the model without.
    key: &'static str,
}

fn moves(list: &[(&str, &str)]) -> Vec<Move> {
    let owned = |(from, to): &(&str, &str)| Move {
        from: from.to_string(),
        to: to.to_string(),
    };
    list.iter().map(owned).collect()
}

impl Fixture {
    fn new(
        old: &[&str],
        users: &[&str],
        take_out: &[(&str, &str)],
        put_in: &[(&str, &str)],
        key: &'static str,
    ) -> Self {
        let mut before = Files::new();
        for name in old {
            before.insert(name.to_string(), format!("old {name}"));
        }
        for name in users {
            before.insert(name.to_string(), format!("mine {name}"));
        }
        let (mut on_disk, mut manifest) = (Manifest::default(), Manifest::default());
        for (from, to) in put_in {
            let Some(path) = part_of(from) else { continue };
            assert_eq!(path, *to);
            let content = format!("the new {to}");
            let stamp = Stamp {
                size: content.len() as u64,
                modified_ns: 0,
            };
            before.insert(from.to_string(), content);
            on_disk.files.insert(part_key(to), "new".into());
            on_disk.checked.insert(part_key(to), stamp);
            manifest.files.insert(to.to_string(), "new".into());
            manifest.checked.insert(to.to_string(), stamp);
        }
        before.insert(
            MANIFEST.into(),
            serde_json::to_string_pretty(&on_disk).unwrap(),
        );
        let journal = Journal {
            version: 1,
            take_out: moves(take_out),
            put_in: moves(put_in),
            manifest,
        };
        Self {
            before,
            journal,
            key,
        }
    }

    /// The folder after a complete switch.
    fn after(&self) -> Files {
        let mut files = self.before.clone();
        let mut out = Files::new();
        for m in &self.journal.take_out {
            out.insert(m.to.clone(), files.remove(&m.from).unwrap());
        }
        for m in &self.journal.put_in {
            let content = files.remove(&m.from).or_else(|| out.remove(&m.from));
            files.insert(m.to.clone(), content.unwrap());
        }
        files.extend(out.into_iter().filter(|(name, _)| name.contains(KEPT)));
        files.insert(
            MANIFEST.into(),
            serde_json::to_string_pretty(&self.journal.manifest).unwrap(),
        );
        files
    }

    fn write(&self, dir: &Path) {
        let _ = fs::remove_dir_all(dir);
        for (name, content) in &self.before {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    /// `files` without what is not part of the installed model.
    fn model(&self, files: &Files) -> Files {
        let journal = &self.journal;
        let names: Vec<&String> = (journal.take_out.iter().map(|m| &m.from))
            .chain(journal.put_in.iter().map(|m| &m.to))
            .collect();
        let mut model = files.clone();
        model.retain(|name, _| names.contains(&name));
        model
    }

    /// While the key file is at its name, the model is one whole version.
    fn assert_no_mix(&self, dir: &Path, what: &str) {
        let now = files(dir);
        for (name, content) in self.before.iter().filter(|(_, c)| c.starts_with("mine")) {
            assert_eq!(now.get(name), Some(content), "{what}");
        }
        if now.contains_key(self.key) {
            let now = self.model(&now);
            assert!(
                now == self.model(&self.before) || now == self.model(&self.after()),
                "{what}: a mixed model can start: {now:?}"
            );
        }
    }
}

/// A model with changed, unchanged, new and removed files, one of them not
/// proven to be ion's.
fn whole_folder() -> Fixture {
    Fixture::new(
        &[
            "config.json",
            "model-00001-of-00003.safetensors",
            "model-00002-of-00003.safetensors",
            "model-00003-of-00003.safetensors",
            "README.md",
        ],
        &["notes.txt", "adapters/adapters.safetensors"],
        &[
            ("config.json", "config.json.ion-old"),
            (
                "model-00001-of-00003.safetensors",
                "model-00001-of-00003.safetensors.ion-old",
            ),
            (
                "model-00002-of-00003.safetensors",
                "model-00002-of-00003.safetensors.before-update",
            ),
            (
                "model-00003-of-00003.safetensors",
                "model-00003-of-00003.safetensors.ion-old",
            ),
        ],
        &[
            (
                "model-00001-of-00003.safetensors.part",
                "model-00001-of-00003.safetensors",
            ),
            ("chat_template.jinja.part", "chat_template.jinja"),
            ("extra/vocab.json.part", "extra/vocab.json"),
            ("config.json.part", "config.json"),
        ],
        "config.json",
    )
}

/// New weights under an unchanged key file.
fn held_key() -> Fixture {
    Fixture::new(
        &["config.json", "model.safetensors"],
        &["notes.txt"],
        &[
            ("config.json", "config.json.ion-old"),
            ("model.safetensors", "model.safetensors.ion-old"),
        ],
        &[
            ("model.safetensors.part", "model.safetensors"),
            ("config.json.ion-old", "config.json"),
        ],
        "config.json",
    )
}

fn first_download() -> Fixture {
    Fixture::new(
        &[],
        &["notes.txt"],
        &[],
        &[
            ("model.safetensors.part", "model.safetensors"),
            ("tokenizer.json.part", "tokenizer.json"),
            ("config.json.part", "config.json"),
        ],
        "config.json",
    )
}

/// Two of three shards change, beside another quant.
fn split_set() -> Fixture {
    Fixture::new(
        &[
            "Q4/M-Q4-00001-of-00003.gguf",
            "Q4/M-Q4-00002-of-00003.gguf",
            "Q4/M-Q4-00003-of-00003.gguf",
        ],
        &["M-Q8.gguf"],
        &[
            (
                "Q4/M-Q4-00001-of-00003.gguf",
                "Q4/M-Q4-00001-of-00003.gguf.ion-old",
            ),
            (
                "Q4/M-Q4-00003-of-00003.gguf",
                "Q4/M-Q4-00003-of-00003.gguf.before-update",
            ),
        ],
        &[
            (
                "Q4/M-Q4-00003-of-00003.gguf.part",
                "Q4/M-Q4-00003-of-00003.gguf",
            ),
            (
                "Q4/M-Q4-00001-of-00003.gguf.part",
                "Q4/M-Q4-00001-of-00003.gguf",
            ),
        ],
        "Q4/M-Q4-00001-of-00003.gguf",
    )
}

/// The files below `dir`, but not a half-written record: nothing reads it.
fn files(dir: &Path) -> Files {
    let mut walk = Walk::default();
    collect_leftovers(dir, CLEANUP_DEPTH, &mut walk);
    assert!(walk.complete);
    let name = |path: &Path| {
        let rel = path.strip_prefix(dir).unwrap().to_str().unwrap();
        rel.replace('\\', "/")
    };
    walk.found
        .iter()
        .map(|(path, _)| (name(path), fs::read_to_string(path).unwrap()))
        .filter(|(name, _)| name != JOURNAL_TMP && name != MANIFEST_TMP)
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Fail {
    Never,
    /// The computer stops at this write: it and every later one fail.
    CrashAt(usize),
    /// Only this write fails.
    Once(usize),
    /// The process ends at this write.
    ExitAt(usize),
    /// This file cannot be moved, as when an app has it open.
    InUse(&'static str),
}

/// A disk that skips the syncs, so the matrix stays fast, and fails on
/// request.
struct Faulty {
    fail: Fail,
    calls: usize,
    commit: Option<usize>,
    syncs: Vec<usize>,
}

impl Faulty {
    fn new(fail: Fail) -> Self {
        Self {
            fail,
            calls: 0,
            commit: None,
            syncs: Vec::new(),
        }
    }

    fn call(&mut self) -> io::Result<()> {
        let call = self.calls;
        self.calls += 1;
        let fails = match self.fail {
            Fail::Never | Fail::InUse(_) => false,
            Fail::CrashAt(at) => call >= at,
            Fail::Once(at) => call == at,
            Fail::ExitAt(at) if call == at => std::process::exit(CHILD_EXIT),
            Fail::ExitAt(_) => false,
        };
        if fails {
            return Err(io::Error::other("injected"));
        }
        Ok(())
    }
}

impl Disk for Faulty {
    fn write_synced(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let temporary = with_suffix(path, ".tmp");
        fs::write(&temporary, &bytes[..bytes.len() / 2])?;
        self.call()?;
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, path)
    }

    fn move_to(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        if to.ends_with(DONE) {
            self.commit = Some(self.calls);
        }
        self.call()?;
        if matches!(self.fail, Fail::InUse(name) if from.ends_with(name)) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        assert!(fs::symlink_metadata(to).is_err(), "{} exists", to.display());
        fs::rename(from, to)
    }

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.call()?;
        fs::remove_file(path)
    }

    fn sync_dir(&mut self, _: &Path) -> io::Result<()> {
        self.syncs.push(self.calls);
        self.call()
    }
}

/// How many writes the switch of `fixture` makes, and which one commits it.
fn writes(fixture: &Fixture, dir: &Path) -> (usize, usize) {
    fixture.write(dir);
    let mut disk = Faulty::new(Fail::Never);
    run(&mut disk, dir, &fixture.journal).unwrap();
    assert_eq!(files(dir), fixture.after());
    (disk.calls, disk.commit.unwrap())
}

/// Make `dir` hold `wanted` again, touching only what differs.
fn restore(dir: &Path, wanted: &Files) {
    let now = files(dir);
    for name in now.keys().filter(|name| !wanted.contains_key(*name)) {
        fs::remove_file(dir.join(name)).unwrap();
    }
    for (name, content) in wanted {
        if now.get(name) != Some(content) {
            fs::write(dir.join(name), content).unwrap();
        }
    }
}

fn crash_matrix(fixture: Fixture) {
    let (temp, root) = temp_root("switch-crash");
    let dir = temp.path().join("owner__model");
    let (calls, commit) = writes(&fixture, &dir);
    let mut seen = BTreeSet::new();
    for k in 0..calls {
        fixture.write(&dir);
        let result = run(&mut Faulty::new(Fail::CrashAt(k)), &dir, &fixture.journal);
        // Once committed, the download is done whatever cleanup is left.
        assert_eq!(result.is_ok(), k > commit + 1, "crash at {k}");
        fixture.assert_no_mix(&dir, &format!("crash at {k}"));
        let crashed = files(&dir);
        let expected = if k <= commit {
            fixture.before.clone()
        } else {
            fixture.after()
        };
        settle(&root, &dir).unwrap();
        assert_eq!(files(&dir), expected, "crash at {k}");

        // A second crash, at every change the recovery makes. A failed sync
        // leaves the folder as the crash before it did.
        if !seen.insert(crashed.clone()) {
            continue;
        }
        restore(&dir, &crashed);
        let mut recovery = Faulty::new(Fail::Never);
        replay(&mut recovery, &dir).unwrap();
        for j in (0..recovery.calls).filter(|j| !recovery.syncs.contains(j)) {
            restore(&dir, &crashed);
            replay(&mut Faulty::new(Fail::CrashAt(j)), &dir).unwrap_err();
            fixture.assert_no_mix(&dir, &format!("crash at {k}, then {j}"));
            replay(&mut Faulty::new(Fail::Never), &dir).unwrap();
            assert_eq!(files(&dir), expected, "crash at {k}, then {j}");
        }
    }
}

#[test]
fn a_crash_while_a_whole_folder_switches_leaves_one_version() {
    crash_matrix(whole_folder());
}

#[test]
fn a_crash_under_a_held_key_file_leaves_one_version() {
    crash_matrix(held_key());
}

#[test]
fn a_crash_in_a_first_download_leaves_no_half_model() {
    crash_matrix(first_download());
}

#[test]
fn a_crash_while_a_split_set_switches_leaves_one_version() {
    crash_matrix(split_set());
}

#[test]
fn a_failed_write_puts_the_old_version_back_at_once() {
    for fixture in [whole_folder(), held_key(), first_download(), split_set()] {
        let (temp, root) = temp_root("switch-once");
        let dir = temp.path().join("owner__model");
        let (calls, commit) = writes(&fixture, &dir);
        for k in 0..calls {
            fixture.write(&dir);
            let result = run(&mut Faulty::new(Fail::Once(k)), &dir, &fixture.journal);
            if k <= commit + 1 {
                let error = result.unwrap_err().detail();
                assert!(error.contains("injected"), "{error}");
                assert!(!error.contains("partway"), "{error}");
                assert_eq!(files(&dir), fixture.before, "write {k}");
            } else {
                result.unwrap();
                fixture.assert_no_mix(&dir, &format!("write {k}"));
                settle(&root, &dir).unwrap();
                assert_eq!(files(&dir), fixture.after(), "write {k}");
            }
        }
    }
}

/// `whole_folder` in a folder where the switch crashed right after its first
/// move into place, with `edit` made since.
fn crashed(tag: &str, edit: impl Fn(&Path)) -> (TempDir, DataRoot, PathBuf) {
    let (temp, root) = temp_root(tag);
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    fixture.write(&dir);
    let first_in = 2 + fixture.journal.take_out.len() + 2;
    run(
        &mut Faulty::new(Fail::CrashAt(first_in + 1)),
        &dir,
        &fixture.journal,
    )
    .unwrap_err();
    let now = files(&dir);
    assert_eq!(
        now["model-00001-of-00003.safetensors"],
        "the new model-00001-of-00003.safetensors"
    );
    assert!(now.contains_key("chat_template.jinja.part"));
    assert!(!now.contains_key("config.json"));
    edit(&dir);
    (temp, root, dir)
}

#[test]
fn a_file_put_in_the_way_after_a_crash_is_kept_aside() {
    let (_temp, root, dir) = crashed("switch-both", |dir| {
        fs::write(dir.join("config.json"), "a stranger's").unwrap();
    });
    settle(&root, &dir).unwrap();
    let mut expected = whole_folder().before;
    expected.insert("config.json.before-update".into(), "a stranger's".into());
    assert_eq!(files(&dir), expected);
}

#[test]
fn a_deleted_part_does_not_block_the_old_version() {
    let (_temp, root, dir) = crashed("switch-part", |dir| {
        fs::remove_file(dir.join("config.json.part")).unwrap();
        fs::remove_file(dir.join("chat_template.jinja.part")).unwrap();
    });
    settle(&root, &dir).unwrap();
    let mut expected = whole_folder().before;
    expected.remove("config.json.part");
    expected.remove("chat_template.jinja.part");
    assert_eq!(files(&dir), expected);
}

/// The `.part` is gone, but the old file had not moved yet: it must not be
/// taken for the new one.
#[test]
fn a_deleted_part_leaves_an_old_file_that_had_not_moved() {
    let (temp, root) = temp_root("switch-part-early");
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    fixture.write(&dir);
    // The record, its sync and the key file: then the crash.
    let mut disk = Faulty::new(Fail::CrashAt(3));
    run(&mut disk, &dir, &fixture.journal).unwrap_err();
    let part = "model-00001-of-00003.safetensors.part";
    fs::remove_file(dir.join(part)).unwrap();
    settle(&root, &dir).unwrap();
    let mut expected = fixture.before;
    expected.remove(part);
    assert_eq!(files(&dir), expected);
}

#[test]
fn a_key_file_in_use_leaves_the_old_version_in_place() {
    for fixture in [whole_folder(), held_key()] {
        let (temp, _root) = temp_root("switch-in-use");
        let dir = temp.path().join("owner__model");
        fixture.write(&dir);
        let mut disk = Faulty::new(Fail::InUse("config.json"));
        let error = run(&mut disk, &dir, &fixture.journal).unwrap_err();
        assert_eq!(
            error.detail(),
            "config.json is in use by another app. Your current model is unchanged and the new files are kept. Close that app, then start the download again."
        );
        assert_eq!(files(&dir), fixture.before);
    }
}

/// The old files of a switch that cannot be recovered, kept.
fn assert_kept_aside(now: &Files) {
    assert_eq!(now["config.json.before-update"], "old config.json");
    let shard = "model-00003-of-00003.safetensors";
    assert_eq!(
        now[&format!("{shard}.before-update")],
        format!("old {shard}")
    );
    assert!(!now.keys().any(|name| name.ends_with(OLD)));
    assert!(!now.contains_key(JOURNAL) && !now.contains_key(DONE));
}

#[test]
fn a_lost_old_file_stops_the_recovery_and_deletes_nothing() {
    let lost = "model-00001-of-00003.safetensors";
    let (_temp, root, dir) = crashed("switch-lost", |dir| {
        fs::remove_file(dir.join(format!("{lost}.ion-old"))).unwrap();
        fs::remove_file(dir.join(lost)).unwrap();
    });
    let error = settle(&root, &dir).unwrap_err().detail();
    assert!(error.contains("Download the model again"), "{error}");
    let now = files(&dir);
    assert!(now.contains_key(JOURNAL) && !now.contains_key("config.json"));

    settle_for_download(&root, &dir).unwrap();
    let now = files(&dir);
    assert_eq!(now["config.json.before-update"], "old config.json");
    assert!(!now.contains_key("config.json") && !now.contains_key(JOURNAL));
}

#[test]
fn a_committed_switch_that_lost_a_new_file_goes_back() {
    let (temp, root) = temp_root("switch-lost-new");
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    let (_, commit) = writes(&fixture, &dir);
    for truncated in [false, true] {
        fixture.write(&dir);
        run(
            &mut Faulty::new(Fail::CrashAt(commit + 2)),
            &dir,
            &fixture.journal,
        )
        .unwrap();
        let lost = dir.join("chat_template.jinja");
        let mut expected = fixture.before.clone();
        if truncated {
            fs::write(&lost, "the").unwrap();
            expected.insert("chat_template.jinja.part".into(), "the".into());
        } else {
            fs::remove_file(&lost).unwrap();
            expected.remove("chat_template.jinja.part");
        }
        settle(&root, &dir).unwrap();
        assert_eq!(files(&dir), expected);
    }
}

#[test]
fn both_records_together_mean_the_new_version_is_in_place() {
    let (temp, root) = temp_root("switch-both-records");
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    let (_, commit) = writes(&fixture, &dir);
    fixture.write(&dir);
    run(
        &mut Faulty::new(Fail::CrashAt(commit + 2)),
        &dir,
        &fixture.journal,
    )
    .unwrap();
    fs::copy(dir.join(DONE), dir.join(JOURNAL)).unwrap();
    settle(&root, &dir).unwrap();
    assert_eq!(files(&dir), fixture.after());
}

#[test]
fn a_damaged_record_changes_nothing_until_the_next_download() {
    for damage in ["{\"version\": 1", "{}", "outside"] {
        let (_temp, root, dir) = crashed("switch-truncated", |dir| {
            let path = dir.join(JOURNAL);
            let text = match damage {
                "outside" => {
                    let text = fs::read_to_string(&path).unwrap();
                    text.replace("config.json.ion-old", "../config.json")
                }
                text => text.to_string(),
            };
            fs::write(path, text).unwrap();
        });
        let before = files(&dir);
        settle(&root, &dir).unwrap_err();
        assert_eq!(files(&dir), before);
        settle_for_download(&root, &dir).unwrap();
        assert_kept_aside(&files(&dir));
    }
}

#[test]
fn a_moved_out_file_without_a_record_is_kept_aside() {
    let (temp, root) = temp_root("switch-orphan");
    let dir = temp.path().join("owner__model");
    fs::create_dir_all(dir.join("Q4")).unwrap();
    fs::write(dir.join("Q4/x.gguf.ion-old"), "old").unwrap();
    fs::write(dir.join("Q4/x.gguf.before-update"), "older").unwrap();
    settle(&root, &dir).unwrap();
    assert!(dir.join("Q4/x.gguf.ion-old").exists());
    settle_for_download(&root, &dir).unwrap();
    let expected = [
        ("Q4/x.gguf.before-update", "older"),
        ("Q4/x.gguf.before-update-2", "old"),
    ];
    let expected = expected.map(|(name, text)| (name.to_string(), text.to_string()));
    assert_eq!(files(&dir), Files::from(expected));
}

#[test]
fn a_switch_whose_names_are_taken_moves_nothing() {
    let (temp, _root) = temp_root("switch-taken");
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    for name in ["config.json.ion-old", "chat_template.jinja"] {
        fixture.write(&dir);
        fs::write(dir.join(name), "mine").unwrap();
        let before = files(&dir);
        run(&mut RealDisk, &dir, &fixture.journal).unwrap_err();
        assert_eq!(files(&dir), before);
    }
}

#[test]
fn a_folder_without_a_record_is_not_written_to() {
    let (temp, root) = temp_root("switch-idle");
    let dir = temp.path().join("owner__model");
    first_download().write(&dir);
    settle(&root, &dir).unwrap();
    settle_for_download(&root, &dir).unwrap();
    assert!(!root.config_dir().unwrap().join("models.lock").exists());
}

const CHILD_EXIT: i32 = 86;
const CHILD_DIR: &str = "ION_SWITCH_TEST_DIR";
const CHILD_STEP: &str = "ION_SWITCH_TEST_STEP";

/// The other process of the two tests below: it ends in the middle of a
/// switch, or holds `models.lock` for a moment when it gets no step.
#[test]
fn switching_child() {
    let Some(dir) = std::env::var_os(CHILD_DIR).map(PathBuf::from) else {
        return;
    };
    let root = crate::paths::root_tests::fixed(&dir);
    let _lock = lock_store(&root, Store::Models).unwrap();
    let Some(step) = std::env::var(CHILD_STEP).ok() else {
        fs::write(dir.join("holding"), "").unwrap();
        std::thread::sleep(Duration::from_millis(400));
        return;
    };
    let mut disk = Faulty::new(Fail::ExitAt(step.parse().unwrap()));
    let _ = run(&mut disk, &dir.join("owner__model"), &split_set().journal);
}

const CHILD: &str = "commands::models::switch::tests::switching_child";

#[test]
fn a_process_that_dies_mid_switch_is_recovered_by_the_next() {
    let (temp, root) = temp_root("switch-process");
    let dir = temp.path().join("owner__model");
    let fixture = split_set();
    let (_, commit) = writes(&fixture, &dir);
    for (step, expected) in [
        (3, &fixture.before),
        (commit, &fixture.before),
        (commit + 1, &fixture.after()),
    ] {
        fixture.write(&dir);
        let step = step.to_string();
        let env = [
            (CHILD_DIR, temp.path().as_os_str()),
            (CHILD_STEP, OsStr::new(&step)),
        ];
        let (status, _) = finish_child(spawn_child(CHILD, &env), CHILD, Duration::from_secs(30));
        assert_eq!(status.code(), Some(CHILD_EXIT));
        assert_ne!(&files(&dir), expected);
        settle(&root, &dir).unwrap();
        assert_eq!(&files(&dir), expected);
    }
}

#[test]
fn a_recovery_waits_for_another_processs_switch() {
    let (temp, root, dir) = crashed("switch-wait", |_| {});
    let child = spawn_child(CHILD, &[(CHILD_DIR, temp.path().as_os_str())]);
    wait_for(&temp.path().join("holding"));
    let started = Instant::now();
    settle(&root, &dir).unwrap();
    assert!(started.elapsed() > Duration::from_millis(100));
    assert_eq!(files(&dir), whole_folder().before);
    finish_child(child, CHILD, Duration::from_secs(30));
}

/// The delete holds the storage mutex already, so its recovery must not take
/// it again.
#[test]
fn a_delete_plan_recovers_the_folder_first() {
    let (temp, root) = temp_root("switch-delete");
    let models = temp.path().join("models");
    let dir = models.join("owner__model");
    let config = root.config_dir().unwrap();
    fs::create_dir_all(&config).unwrap();
    let at = |name: &str| config.join(name);
    let paths = serde_json::json!({
        "models_dir": models, "venv_path": null, "llama_server_path": null,
        "presets_path": at("presets.json"), "settings_path": at("settings.json"),
    });
    fs::write(at("paths.json"), paths.to_string()).unwrap();
    let fixture = split_set();
    let (_, commit) = writes(&fixture, &dir);
    fixture.write(&dir);
    run(
        &mut Faulty::new(Fail::CrashAt(commit)),
        &dir,
        &fixture.journal,
    )
    .unwrap_err();
    let model = dir.join("Q4").join("M-Q4-00001-of-00003.gguf");
    // Refused on macOS, which lists MLX folders only; recovered all the same.
    let _ = delete_plan_sync(&root, &model.to_string_lossy());
    assert_eq!(files(&dir), fixture.before);
}
