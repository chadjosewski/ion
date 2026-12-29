//! Every write of a switch and of its recovery is made to fail once, and the
//! folder must hold exactly one version afterwards.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::*;
use crate::commands::models::test_dirs::TempDir;
use crate::commands::models::{delete_plan_sync, part_key, Loaded, Stamp};
use crate::paths::root_tests::temp_root;
use crate::paths::store_lock::tests::{finish_child, spawn_child, wait_for};

type Files = BTreeMap<String, String>;

/// When the downloaded files were written, in seconds.
const NEW_TIME: u64 = 1_700_000_000;

/// Write `content`, a downloaded file's with the time ion recorded.
fn write_as(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    if content.starts_with("the new") {
        let file = fs::File::options().write(true).open(path).unwrap();
        let time = std::time::UNIX_EPOCH + Duration::from_secs(NEW_TIME);
        file.set_modified(time).unwrap();
    }
}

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
        for name in users {
            before.insert(name.to_string(), format!("mine {name}"));
        }
        let (mut on_disk, mut manifest) = (Manifest::default(), Manifest::default());
        for name in old {
            before.insert(name.to_string(), format!("old {name}"));
            for records in [&mut on_disk, &mut manifest] {
                records.files.insert(name.to_string(), "old".into());
            }
        }
        for (from, to) in put_in {
            let Some(path) = part_of(from) else { continue };
            assert_eq!(path, *to);
            let content = format!("the new {to}");
            let stamp = Stamp {
                size: content.len() as u64,
                modified_ns: NEW_TIME * 1_000_000_000,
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
            before: Some(on_disk),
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
            write_as(&path, content);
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
    /// Only this write fails, on a file an app has open.
    InUseAt(usize),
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
            Fail::InUseAt(at) if call == at => return Err(io::ErrorKind::ResourceBusy.into()),
            Fail::ExitAt(_) | Fail::InUseAt(_) => false,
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
        if matches!(self.fail, Fail::InUse(name) if path.ends_with(name)) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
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
            write_as(&dir.join(name), content);
        }
    }
}

/// The writes after the rename that commits a switch that can still fail it: a
/// sync, the manifest and a sync, the rename to CLEAN and a sync.
const RECORDED: usize = 5;

/// A whole recovery, its cleanup included.
fn recover(disk: &mut dyn Disk, dir: &Path) -> Result<(), Trouble> {
    replay(disk, dir)?;
    clean_up(disk, dir)
}

fn crash_matrix(fixture: Fixture) {
    let (temp, root) = temp_root("switch-crash");
    let dir = temp.path().join("owner__model");
    let (calls, commit) = writes(&fixture, &dir);
    let mut seen = BTreeSet::new();
    for k in 0..calls {
        fixture.write(&dir);
        let result = run(&mut Faulty::new(Fail::CrashAt(k)), &dir, &fixture.journal);
        // Once recorded, the download is done whatever cleanup is left.
        assert_eq!(result.is_ok(), k > commit + RECORDED, "crash at {k}");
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
        crash_again(
            &fixture,
            &dir,
            &crashed,
            &expected,
            &format!("crash at {k}"),
        );
    }

    // Stopped before the manifest is saved, or at the rename to CLEAN, and
    // then one of the new files is lost: the old version comes back, its
    // records too.
    let saved = commit + RECORDED - 1;
    for k in [commit + 1, saved] {
        fixture.write(&dir);
        run(&mut Faulty::new(Fail::CrashAt(k)), &dir, &fixture.journal).unwrap_err();
        let stopped = files(&dir);
        for put in &fixture.journal.put_in {
            if fixture.journal.is_held(put) {
                continue;
            }
            let (mut crashed, mut expected) = (stopped.clone(), fixture.before.clone());
            crashed.remove(&put.to).unwrap();
            expected.remove(&put.from).unwrap();
            let what = format!("crash at {k}, {} lost", put.to);
            restore(&dir, &crashed);
            settle(&root, &dir).unwrap();
            assert_eq!(files(&dir), expected, "{what}");
            if k == saved {
                crash_again(&fixture, &dir, &crashed, &expected, &what);
            }
        }
    }
}

/// Crash the recovery of `crashed` at each of its changes: the next one still
/// ends at `expected`.
fn crash_again(fixture: &Fixture, dir: &Path, crashed: &Files, expected: &Files, what: &str) {
    restore(dir, crashed);
    let mut recovery = Faulty::new(Fail::Never);
    recover(&mut recovery, dir).unwrap();
    for j in (0..recovery.calls).filter(|j| !recovery.syncs.contains(j)) {
        restore(dir, crashed);
        recover(&mut Faulty::new(Fail::CrashAt(j)), dir).unwrap_err();
        // A set with a lost file starts nowhere until the recovery moves it.
        if fixture.model(&files(dir)) != fixture.model(crashed) {
            fixture.assert_no_mix(dir, &format!("{what}, then {j}"));
        }
        recover(&mut Faulty::new(Fail::Never), dir).unwrap();
        assert_eq!(files(dir), *expected, "{what}, then {j}");
    }
}

#[test]
fn a_crash_while_a_whole_folder_switches_leaves_one_version() {
    crash_matrix(whole_folder());
}

/// The journal of that fixture is the one a download makes.
#[test]
fn a_file_the_new_version_lacks_only_moves_out() {
    let (temp, _) = temp_root("switch-retire");
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    fixture.write(&dir);
    let changes = [
        ("config.json", Change::Replace),
        ("extra/vocab.json", Change::New),
        ("chat_template.jinja", Change::New),
        ("model-00001-of-00003.safetensors", Change::Replace),
        ("model-00002-of-00003.safetensors", Change::RetireAside),
        ("model-00003-of-00003.safetensors", Change::Retire),
    ];
    let before = fixture.journal.before.clone().unwrap();
    let journal = Journal::new(&dir, &changes, before).unwrap();
    assert_eq!(journal.take_out, fixture.journal.take_out);
    assert_eq!(journal.put_in, fixture.journal.put_in);
    run(&mut RealDisk, &dir, &journal).unwrap();
    let mut now = files(&dir);
    let manifest: Manifest = serde_json::from_str(&now.remove(MANIFEST).unwrap()).unwrap();
    let mut expected = fixture.after();
    expected.remove(MANIFEST);
    assert_eq!(now, expected);
    let recorded: Vec<&str> = manifest.files.keys().map(String::as_str).collect();
    let installed = [
        "README.md",
        "chat_template.jinja",
        "config.json",
        "extra/vocab.json",
        "model-00001-of-00003.safetensors",
    ];
    assert_eq!(recorded, installed);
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
            } else if k <= commit + RECORDED {
                // Installed, and no newer manifest may be saved before this one.
                let error = result.unwrap_err().detail();
                assert!(
                    error.starts_with("The new version of owner/model is installed, but ion could not finish its records: "),
                    "write {k}: {error}"
                );
                fixture.assert_no_mix(&dir, &format!("write {k}"));
                settle(&root, &dir).unwrap();
                assert_eq!(files(&dir), fixture.after(), "write {k}");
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

#[test]
fn a_record_in_use_leaves_the_old_version_in_place() {
    let (temp, _root) = temp_root("switch-record-in-use");
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    let (_, commit) = writes(&fixture, &dir);
    fixture.write(&dir);
    let mut disk = Faulty::new(Fail::InUseAt(commit));
    let error = run(&mut disk, &dir, &fixture.journal).unwrap_err();
    assert_eq!(
        error.detail(),
        ".ion-llm-update.json is in use by another app. Your current model is unchanged and the new files are kept. Close that app, then start the download again."
    );
    assert_eq!(files(&dir), fixture.before);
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
    });
    let error = settle(&root, &dir).unwrap_err().detail();
    assert!(error.contains("Download the model again"), "{error}");
    // The new file is not taken for the lost one.
    let now = files(&dir);
    assert!(!now.contains_key(lost));
    assert_eq!(now[&format!("{lost}.part")], format!("the new {lost}"));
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
        .unwrap_err();
        let lost = dir.join("chat_template.jinja");
        let mut expected = fixture.before.clone();
        expected.remove("chat_template.jinja.part");
        if truncated {
            // It may as well be the user's edit.
            fs::write(&lost, "the").unwrap();
            let kept = "chat_template.jinja.before-update";
            expected.insert(kept.into(), "the".into());
        } else {
            fs::remove_file(&lost).unwrap();
        }
        settle(&root, &dir).unwrap();
        assert_eq!(files(&dir), expected);
    }
}

/// The new version is not whole while a file it dropped is still there.
#[test]
fn a_committed_switch_whose_dropped_file_came_back_goes_back() {
    let (temp, root) = temp_root("switch-came-back");
    let dir = temp.path().join("owner__model");
    let fixture = whole_folder();
    let (_, commit) = writes(&fixture, &dir);
    for m in &fixture.journal.take_out[2..] {
        fixture.write(&dir);
        let mut disk = Faulty::new(Fail::CrashAt(commit + 2));
        run(&mut disk, &dir, &fixture.journal).unwrap_err();
        fs::rename(dir.join(&m.to), dir.join(&m.from)).unwrap();
        settle(&root, &dir).unwrap();
        assert_eq!(files(&dir), fixture.before, "{}", m.from);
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
    .unwrap_err();
    fs::copy(dir.join(DONE), dir.join(JOURNAL)).unwrap();
    settle(&root, &dir).unwrap();
    assert_eq!(files(&dir), fixture.after());
}

const CLEAN_NAME: &str = ".ion-llm-update-clean.json";

/// Switch `fixture` in `dir`, but leave `old` behind, one that cannot be
/// deleted: a folder that is not empty has its name.
fn switch_stuck(fixture: &Fixture, dir: &Path, old: &str) -> PathBuf {
    let (_, commit) = writes(fixture, dir);
    fixture.write(dir);
    let crash = Fail::CrashAt(commit + RECORDED + 1);
    run(&mut Faulty::new(crash), dir, &fixture.journal).unwrap();
    let old = dir.join(old);
    fs::remove_file(&old).unwrap();
    fs::create_dir(&old).unwrap();
    fs::write(old.join("held"), "").unwrap();
    old
}

fn stuck(tag: &str) -> (TempDir, DataRoot, PathBuf, PathBuf) {
    let (temp, root) = temp_root(tag);
    let dir = temp.path().join("owner__model");
    let old = "model-00001-of-00003.safetensors.ion-old";
    let old = switch_stuck(&whole_folder(), &dir, old);
    (temp, root, dir, old)
}

#[test]
fn old_files_that_cannot_go_block_nothing_and_touch_no_newer_manifest() {
    let (_temp, root, dir, old) = stuck("switch-stuck");
    let newer = Manifest {
        commit: Some("newer".into()),
        ..whole_folder().journal.manifest
    };
    newer.save(&dir).unwrap();
    settle(&root, &dir).unwrap();
    let before = files(&dir);
    settle_model(&root, &dir).unwrap();
    settle_for_download(&root, &dir).unwrap();
    let now = files(&dir);
    assert_eq!(now, before);
    assert_eq!(now["config.json"], "the new config.json");
    assert!(now.contains_key(CLEAN_NAME) && is_own_file(CLEAN_NAME.as_ref()));
    fs::remove_file(old.join("held")).unwrap();
    fs::remove_dir(&old).unwrap();
    fs::write(&old, "old").unwrap();
    settle(&root, &dir).unwrap();
    assert!(!old.exists() && !dir.join(CLEAN_NAME).exists());
    assert_eq!(Manifest::load(&dir).unwrap(), Loaded::Found(newer));
}

#[test]
fn a_new_switch_waits_until_the_old_files_of_the_last_one_are_gone() {
    let (temp, _root) = temp_root("switch-again");
    let dir = temp.path().join("owner__model");
    let fixture = held_key();
    let (_, commit) = writes(&fixture, &dir);
    fixture.write(&dir);
    let crash = Fail::CrashAt(commit + RECORDED + 1);
    run(&mut Faulty::new(crash), &dir, &fixture.journal).unwrap();
    write_as(&dir.join("model.safetensors.part"), "the new newer");
    let before = files(&dir);
    let mut disk = Faulty::new(Fail::InUse("model.safetensors.ion-old"));
    let error = run(&mut disk, &dir, &fixture.journal).unwrap_err();
    assert_eq!(
        error.detail(),
        "model.safetensors.ion-old is in use by another app. Your current model is unchanged and the new files are kept. Close that app, then start the download again."
    );
    assert_eq!(files(&dir), before);
    run(&mut RealDisk, &dir, &fixture.journal).unwrap();
    let now = files(&dir);
    assert_eq!(now["model.safetensors"], "the new newer");
    assert_eq!(now["config.json"], "old config.json");
    assert_eq!(now.len(), 4);
}

/// A file system that lost a rename shows one record under two names.
#[test]
fn a_record_that_came_back_under_its_earlier_name_is_not_used_again() {
    for name in [JOURNAL, DONE] {
        let (_temp, root, dir, _) = stuck("switch-back");
        let newer = Manifest::default();
        newer.save(&dir).unwrap();
        fs::copy(dir.join(CLEAN_NAME), dir.join(name)).unwrap();
        settle(&root, &dir).unwrap();
        let now = files(&dir);
        assert_eq!(now["config.json"], "the new config.json");
        assert!(!now.contains_key(name));
        assert_eq!(Manifest::load(&dir).unwrap(), Loaded::Found(newer));
    }
}

#[test]
fn a_recovery_never_says_the_model_is_unchanged() {
    let (_temp, _root, dir) = crashed("switch-text", |_| {});
    let mut disk = Faulty::new(Fail::InUse("config.json.ion-old"));
    let trouble = replay(&mut disk, &dir).unwrap_err();
    assert_eq!(
        unsettled(&dir, &trouble).detail(),
        "The update of owner/model stopped partway and could not be undone yet: config.json.ion-old is in use by another app. ion tries again when you refresh Your models."
    );
}

const OLD_KEY: &str = "Q4/M-Q4-00001-of-00003.gguf.ion-old";

/// Only a failure to record it says that the new version is installed.
#[test]
fn a_recovery_says_installed_only_when_all_new_files_are_there() {
    for lost in [false, true] {
        let (temp, _root) = temp_root("switch-installed");
        let dir = temp.path().join("owner__model");
        let fixture = whole_folder();
        let (_, commit) = writes(&fixture, &dir);
        fixture.write(&dir);
        let mut disk = Faulty::new(Fail::CrashAt(commit + 1));
        run(&mut disk, &dir, &fixture.journal).unwrap_err();
        if lost {
            fs::remove_file(dir.join("config.json")).unwrap();
        }
        let trouble = replay(&mut Faulty::new(Fail::CrashAt(0)), &dir).unwrap_err();
        let text = unsettled(&dir, &trouble).detail();
        assert_eq!(text.contains("is installed"), !lost, "{text}");
        assert_eq!(text.contains("could not be undone yet"), lost, "{text}");
    }
}

/// `split_set` stopped with both changed shards out, the key as `key`, and
/// the other one gone.
fn broken_set(dir: &Path, key: &str) {
    let mut fixture = split_set();
    fixture.journal.take_out[0].to = key.into();
    fixture.write(dir);
    run(&mut Faulty::new(Fail::CrashAt(4)), dir, &fixture.journal).unwrap_err();
    fs::remove_file(dir.join("Q4/M-Q4-00003-of-00003.gguf.before-update")).unwrap();
}

/// Two records of two switches: each is used for its own files only.
#[test]
fn an_older_cleanup_record_does_not_stop_a_recovery() {
    let (temp, root) = temp_root("switch-older");
    let dir = temp.path().join("owner__model");
    let committed = whole_folder();
    let (_, commit) = writes(&committed, &dir);
    committed.write(&dir);
    let mut disk = Faulty::new(Fail::CrashAt(commit + 1));
    run(&mut disk, &dir, &committed.journal).unwrap_err();
    let older = Journal {
        take_out: Vec::new(),
        ..held_key().journal
    };
    fs::write(dir.join(CLEAN_NAME), serde_json::to_vec(&older).unwrap()).unwrap();
    settle(&root, &dir).unwrap();
    assert_eq!(files(&dir), committed.after());
}

/// A start's recovery of its model's folder begins only before the start's
/// deadline: past it the start is refused and the folder stays as it was,
/// for the next start or delete to recover.
#[test]
fn a_start_recovers_its_model_only_before_its_deadline() {
    let (temp, root) = temp_root("switch-deadline");
    let dir = temp.path().join("models/owner__model");
    let fixture = split_set();
    let (_, commit) = writes(&fixture, &dir);
    fixture.write(&dir);
    run(
        &mut Faulty::new(Fail::CrashAt(commit)),
        &dir,
        &fixture.journal,
    )
    .unwrap_err();
    let cut_off = files(&dir);
    let model = dir.join("Q4").join("M-Q4-00001-of-00003.gguf");
    settle_model_by(&root, &model, Instant::now()).unwrap_err();
    assert_eq!(files(&dir), cut_off, "no recovery began after the deadline");
    settle_model_by(&root, &model, Instant::now() + Duration::from_secs(600)).unwrap();
    assert_eq!(files(&dir), fixture.before);
}

#[test]
fn a_broken_record_stops_only_the_model_it_names() {
    let (temp, root) = temp_root("switch-other");
    let dir = temp.path().join("owner__model");
    broken_set(&dir, OLD_KEY);
    settle_model(&root, &dir.join("M-Q8.gguf")).unwrap();
    for shard in 1..=3 {
        let shard = format!("Q4/M-Q4-0000{shard}-of-00003.gguf");
        settle_model(&root, &dir.join(shard)).unwrap_err();
    }
    settle_model(&root, &dir).unwrap_err();
    fs::write(dir.join(JOURNAL), "{").unwrap();
    settle_model(&root, &dir.join("M-Q8.gguf")).unwrap();
}

/// A storage deadline no test reaches.
fn unhurried() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(600)
}

/// Delete the row of the model `name` is part of, as the user does.
#[cfg(not(target_os = "macos"))]
fn delete_listed(root: &DataRoot, name: &str) {
    use crate::commands::models::{
        delete_model_sync, hold_download_registry, list_models_sync, ManagedModels,
    };
    // A delete is refused while a test's download is registered.
    let _registry = hold_download_registry();
    let listed = list_models_sync(root).unwrap();
    let row = listed.iter().find(|m| m.model.path.contains(name));
    let path = &row.unwrap().model.path;
    // The delete reads what uses the model, the configured presets included.
    let presets = root.config_dir().unwrap().join("presets.json");
    fs::write(presets, r#"{"default_id":null,"presets":[]}"#).unwrap();
    let ion = ManagedModels::default();
    let plan = delete_plan_sync(root, path, &ion, unhurried()).unwrap();
    delete_model_sync(
        root,
        path,
        &ion,
        &plan.id,
        Some(&plan.review),
        Default::default(),
        unhurried(),
    )
    .unwrap();
}

/// macOS lists MLX folders only.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_model_can_be_deleted_while_an_old_file_of_it_cannot_go() {
    let (temp, root) = temp_root("switch-delete-stuck");
    let dir = temp.path().join("models/owner__model");
    configure(&temp, &root);
    let old = "Q4/M-Q4-00001-of-00003.gguf.ion-old";
    let old = switch_stuck(&split_set(), &dir, old);
    delete_listed(&root, "M-Q4");
    let kept = "Q4/M-Q4-00003-of-00003.gguf.before-update";
    let now = files(&dir);
    assert!(now.contains_key(CLEAN_NAME) && now.contains_key(kept));
    assert!(!now.keys().any(|name| name.ends_with("of-00003.gguf")));
    fs::remove_file(old.join("held")).unwrap();
    fs::remove_dir(&old).unwrap();
    fs::write(&old, "old").unwrap();
    settle(&root, &dir).unwrap();
    let now = files(&dir);
    let names: Vec<_> = now.keys().map(String::as_str).collect();
    assert_eq!(names, [MANIFEST, "M-Q8.gguf", kept]);
}

/// macOS lists MLX folders only.
#[cfg(not(target_os = "macos"))]
#[test]
fn deleting_a_model_that_cannot_be_recovered_takes_its_record_along() {
    const KEPT_KEY: &str = "Q4/M-Q4-00001-of-00003.gguf.before-update";
    for (key, unreadable) in [(OLD_KEY, false), (OLD_KEY, true), (KEPT_KEY, false)] {
        let (temp, root) = temp_root("switch-delete-broken");
        let dir = temp.path().join("models/owner__model");
        configure(&temp, &root);
        broken_set(&dir, key);
        if unreadable {
            fs::write(dir.join(JOURNAL), "{").unwrap();
        }
        if key == KEPT_KEY {
            // Another model does not take the record along.
            delete_listed(&root, "M-Q8");
            assert!(files(&dir).contains_key(JOURNAL));
        }
        delete_listed(&root, "M-Q4");
        let now = files(&dir);
        let names: Vec<_> = now.keys().map(String::as_str).collect();
        let left = if key == KEPT_KEY { key } else { "M-Q8.gguf" };
        assert_eq!(names, [MANIFEST, left], "{key}, unreadable {unreadable}");
    }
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

/// The older record names old files that now belong to the damaged update.
#[test]
fn an_older_cleanup_record_deletes_nothing_of_a_damaged_update() {
    let (_temp, root, dir) = crashed("switch-damaged-older", |dir| {
        fs::copy(dir.join(JOURNAL), dir.join(CLEAN_NAME)).unwrap();
        fs::write(dir.join(JOURNAL), "{").unwrap();
    });
    settle_for_download(&root, &dir).unwrap();
    let now = files(&dir);
    assert_kept_aside(&now);
    assert!(!now.contains_key(CLEAN_NAME));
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

/// Make `models` below `temp` the models folder.
fn configure(temp: &TempDir, root: &DataRoot) {
    let config = root.config_dir().unwrap();
    fs::create_dir_all(&config).unwrap();
    let at = |name: &str| config.join(name);
    let paths = serde_json::json!({
        "models_dir": temp.path().join("models"),
        "venv_path": null, "llama_server_path": null,
        "presets_path": at("presets.json"), "settings_path": at("settings.json"),
    });
    fs::write(at("paths.json"), paths.to_string()).unwrap();
}

/// The delete holds the storage mutex already, so its recovery must not take
/// it again.
#[test]
fn a_delete_plan_recovers_the_folder_first() {
    let (temp, root) = temp_root("switch-delete");
    let dir = temp.path().join("models/owner__model");
    configure(&temp, &root);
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
    let ion = crate::commands::models::ManagedModels::default();
    let _ = delete_plan_sync(&root, &model.to_string_lossy(), &ion, unhurried());
    assert_eq!(files(&dir), fixture.before);
}
