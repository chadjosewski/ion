//! Replacing a model's files with a downloaded version. The new files wait
//! beside the old ones as `<name>.part`. When more than one name changes, the
//! switch is a series of renames under a journal, so a crash at any point
//! leaves either the old version or the new one:
//!
//! 1. The journal is written. Until step 4 recovery puts everything back.
//! 2. The old files move out, the key file first: to `<name>.ion-old`, or to
//!    `<name>.before-update` when ion cannot prove it wrote them.
//! 3. The new files move in, the key file last. No engine runs the model
//!    without its key file, so no mix of versions can be started.
//! 4. The journal is renamed to DONE: the new version counts.
//! 5. The manifest is saved, and DONE is renamed to CLEAN. Until then no other
//!    manifest is saved in the folder.
//! 6. The `.ion-old` files and CLEAN are deleted. A failure here blocks
//!    nothing: it is tried again later.
//!
//! Recovery reads only which names exist, so it can itself be cut off and
//! run again. Whatever ion cannot explain is renamed, never deleted.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::delete_plan::{collect_leftovers, move_checked, sync_dir, Walk};
use super::model_files::{is_part_of, model_id};
use super::{local_path_for, part_key, part_of, with_suffix, Loaded, Manifest, Stamp};
use super::{CLEANUP_DEPTH, MANIFEST, MANIFEST_TMP};
use crate::error::is_file_in_use;
use crate::logging::{self, Component};
use crate::paths::store_lock::{lock_store, Store};
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

/// The switch in progress: recovery puts the old version back.
const JOURNAL: &str = ".ion-llm-update.json";
const JOURNAL_TMP: &str = ".ion-llm-update.json.tmp";
/// The same record once the new version is in place, its manifest not saved
/// yet: recovery saves it.
const DONE: &str = ".ion-llm-update-done.json";
/// The same record once the manifest is saved: only old files are left to
/// delete.
const CLEAN: &str = ".ion-llm-update-clean.json";
/// An old file moved out during a switch.
pub(super) const OLD: &str = ".ion-old";
/// A file ion could not prove it wrote, moved out of the way for good.
const KEPT: &str = ".before-update";

/// The names of ion's own records in a model folder.
pub(super) fn is_own_file(name: &OsStr) -> bool {
    [MANIFEST, MANIFEST_TMP, JOURNAL, JOURNAL_TMP, DONE, CLEAN]
        .iter()
        .any(|own| name == *own)
}

/// A switch, by paths relative to the model folder, in the order they move.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Journal {
    version: u32,
    take_out: Vec<Move>,
    put_in: Vec<Move>,
    /// The manifest to save once the new version is in place.
    manifest: Manifest,
    /// The one it replaces, for an undo after that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<Manifest>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Move {
    from: String,
    to: String,
}

/// What a switch does with one name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Change {
    /// The `.part` moves to a free name.
    New,
    /// It replaces a file ion wrote, which is then deleted.
    Replace,
    /// It replaces something ion cannot prove it wrote, which is kept.
    SetAside,
    /// The key file stays the same; it only leaves during the switch.
    Hold,
    /// The new version has no such file: one ion wrote is deleted.
    Retire,
    /// The new version has no such file, and ion cannot prove it wrote it.
    RetireAside,
}

impl Journal {
    /// The switch that makes `changes`, the key file's first, in `dir`.
    pub(super) fn new(dir: &Path, changes: &[(&str, Change)], before: Manifest) -> IonResult<Self> {
        let mut manifest = before.clone();
        let (mut take_out, mut put_in) = (Vec::new(), Vec::new());
        for &(path, change) in changes {
            let retires = matches!(change, Change::Retire | Change::RetireAside);
            if retires {
                manifest.forget(path);
            } else if change != Change::Hold {
                manifest.installed(path);
            }
            let old = match change {
                Change::New => None,
                Change::Replace | Change::Hold | Change::Retire => Some(format!("{path}{OLD}")),
                Change::SetAside | Change::RetireAside => {
                    Some(format!("{path}{}", free_kept_suffix(&dir.join(path))?))
                }
            };
            let new = match (change, &old) {
                (Change::Hold, Some(old)) => old.clone(),
                _ => part_key(path),
            };
            if let Some(to) = old {
                let from = path.to_string();
                take_out.push(Move { from, to });
            }
            if retires {
                continue;
            }
            // The key file's comes last.
            let to = path.to_string();
            put_in.insert(0, Move { from: new, to });
        }
        Ok(Self {
            version: 1,
            take_out,
            put_in,
            manifest,
            before: Some(before),
        })
    }

    pub(super) fn into_manifest(self) -> Manifest {
        self.manifest
    }

    fn load(dir: &Path, name: &str) -> Result<Self, Trouble> {
        let path = dir.join(name);
        let bytes = fs::read(&path).map_err(|e| Trouble::Failed(IonError::io(&path, e)))?;
        let journal: Self = serde_json::from_slice(&bytes)
            .map_err(|e| Trouble::Damaged(format!("{} is unreadable ({e})", path.display())))?;
        let safe = |m: &Move| {
            local_path_for(dir, &m.from).is_some() && local_path_for(dir, &m.to).is_some()
        };
        if journal.version != 1 || !journal.take_out.iter().chain(&journal.put_in).all(safe) {
            return Err(Trouble::Damaged(format!(
                "{} is not a record this version of ion can use",
                path.display()
            )));
        }
        Ok(journal)
    }

    /// `put` returns a file the switch only held back: it is moved out so the
    /// model cannot start in between, and moved in again unchanged.
    fn is_held(&self, put: &Move) -> bool {
        self.take_out.iter().any(|out| out.to == put.from)
    }

    /// The names of the old files that go once the new version is in place.
    fn old_names(&self) -> impl Iterator<Item = &str> {
        let names = self.take_out.iter().map(|out| out.to.as_str());
        names.filter(|to| to.ends_with(OLD) && !self.put_in.iter().any(|put| put.from == *to))
    }

    fn touched(&self, dir: &Path) -> BTreeSet<PathBuf> {
        self.take_out
            .iter()
            .chain(&self.put_in)
            .filter_map(|m| dir.join(&m.to).parent().map(Path::to_path_buf))
            .collect()
    }
}

/// Why a recovery stopped.
#[derive(Debug)]
pub(super) enum Trouble {
    /// The record, or the files it names, are not as a switch leaves them.
    /// Only a new download can repair the model.
    Damaged(String),
    /// A file operation failed; the same recovery may work later.
    Failed(IonError),
    /// As Failed, with the new version in place but not yet recorded.
    Unrecorded(IonError),
}

impl From<IonError> for Trouble {
    fn from(error: IonError) -> Self {
        Self::Failed(error)
    }
}

/// Every write of a switch and its recovery, so tests can fail each of them.
pub(super) trait Disk {
    /// `path` holds exactly `bytes`, or what it held before.
    fn write_synced(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    /// Never replaces a file at `to`.
    fn move_to(&mut self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove(&mut self, path: &Path) -> io::Result<()>;
    fn sync_dir(&mut self, dir: &Path) -> io::Result<()>;
}

pub(super) struct RealDisk;

impl Disk for RealDisk {
    fn write_synced(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        use io::Write;
        let temporary = with_suffix(path, ".tmp");
        let mut file = fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    }

    fn move_to(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        move_checked(from, to)
    }

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        fs::remove_file(path)
    }

    fn sync_dir(&mut self, dir: &Path) -> io::Result<()> {
        sync_dir(dir)
    }
}

/// Something is at `path`, a broken link included.
fn exists(path: &Path) -> IonResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(IonError::io(path, e)),
    }
}

/// A move of the recovery.
fn move_file(disk: &mut dyn Disk, from: &Path, to: &Path) -> IonResult<()> {
    disk.move_to(from, to).map_err(|e| in_use(from, e, "."))
}

fn sync(disk: &mut dyn Disk, dir: &Path) -> IonResult<()> {
    disk.sync_dir(dir).map_err(|e| IonError::io(dir, e))
}

fn remove_if_there(disk: &mut dyn Disk, path: &Path) -> IonResult<()> {
    if !exists(path)? {
        return Ok(());
    }
    disk.remove(path).map_err(|e| IonError::io(path, e))
}

/// The error for a file a download could not move into or out of place, for
/// when the old version is in place.
pub(super) fn in_use_or_io(path: &Path, e: io::Error) -> IonError {
    in_use(path, e, ". Your current model is unchanged and the new files are kept. Close that app, then start the download again.")
}

fn in_use(path: &Path, e: io::Error, rest: &str) -> IonError {
    if !is_file_in_use(&e) {
        return IonError::io(path, e);
    }
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    IonError::conflict(format!("{name} is in use by another app{rest}"))
}

/// `.before-update`, `.before-update-2`, …: the first that is free for `path`.
fn free_kept_suffix(path: &Path) -> IonResult<String> {
    let mut suffix = KEPT.to_string();
    let mut n = 1;
    while exists(&with_suffix(path, &suffix))? {
        n += 1;
        suffix = format!("{KEPT}-{n}");
    }
    Ok(suffix)
}

fn free_kept_name(path: &Path) -> IonResult<PathBuf> {
    Ok(with_suffix(path, &free_kept_suffix(path)?))
}

/// Carry out `journal` in `dir`. The caller holds the storage mutex and
/// `models.lock`. An error leaves the old version in place, or says that it
/// could not be put back yet.
pub(super) fn run(disk: &mut dyn Disk, dir: &Path, journal: &Journal) -> IonResult<()> {
    replay(disk, dir).map_err(|trouble| unsettled(dir, &trouble))?;
    // The old files of an earlier switch have names this one may need.
    clean_up(disk, dir).map_err(|trouble| match trouble {
        Trouble::Damaged(reason) => {
            IonError::conflict(format!("{reason}. Start the download again."))
        }
        Trouble::Failed(error) | Trouble::Unrecorded(error) => error,
    })?;
    let taken = |path: &Path| {
        IonError::conflict(format!(
            "{} changed while ion was preparing the update. Start the download again.",
            path.display()
        ))
    };
    // Recovery tells the files apart by name, so every name must start out
    // as the journal says.
    for m in &journal.take_out {
        for (path, there) in [(dir.join(&m.from), true), (dir.join(&m.to), false)] {
            if exists(&path)? != there {
                return Err(taken(&path));
            }
        }
    }
    for m in &journal.put_in {
        let (from, to) = (dir.join(&m.from), dir.join(&m.to));
        if !journal.is_held(m) && !exists(&from)? {
            return Err(taken(&from));
        }
        if !journal.take_out.iter().any(|out| out.from == m.to) && exists(&to)? {
            return Err(taken(&to));
        }
    }

    if let Err(error) = install(disk, dir, journal) {
        let undone = uncommit(disk, dir).and_then(|()| undo(disk, dir, journal));
        return Err(match undone {
            Ok(()) => error,
            Err(trouble) => unsettled(dir, &trouble),
        });
    }
    record(disk, dir, journal).map_err(|error| unsettled(dir, &Trouble::Unrecorded(error)))?;
    clean_up_or_log(disk, dir);
    Ok(())
}

/// Steps 1 to 4: up to the rename that makes the new version count.
fn install(disk: &mut dyn Disk, dir: &Path, journal: &Journal) -> IonResult<()> {
    let path = dir.join(JOURNAL);
    let json = serde_json::to_vec_pretty(journal)
        .map_err(|_| IonError::internal("Cannot encode the update record.".into()))?;
    disk.write_synced(&path, &json)
        .map_err(|e| IonError::io(&path, e))?;
    sync(disk, dir)?;
    for moves in [&journal.take_out, &journal.put_in] {
        for m in moves {
            let from = dir.join(&m.from);
            disk.move_to(&from, &dir.join(&m.to))
                .map_err(|e| in_use_or_io(&from, e))?;
        }
        for folder in journal.touched(dir) {
            sync(disk, &folder)?;
        }
    }
    disk.move_to(&path, &dir.join(DONE))
        .map_err(|e| in_use_or_io(&path, e))?;
    sync(disk, dir)
}

/// DONE becomes the journal again, before anything is put back.
fn uncommit(disk: &mut dyn Disk, dir: &Path) -> Result<(), Trouble> {
    let done = dir.join(DONE);
    if exists(&done)? {
        remove_if_there(disk, &dir.join(JOURNAL))?;
        move_file(disk, &done, &dir.join(JOURNAL))?;
        sync(disk, dir)?;
    }
    Ok(())
}

/// Put the old version back, and the new files into their `.part`s. The key
/// file goes out first and comes back last here too.
fn undo(disk: &mut dyn Disk, dir: &Path, journal: &Journal) -> Result<(), Trouble> {
    // Saved already when a new file was lost only after that. The records of
    // the old files and the `.part`s come back before the files do.
    if let Some(before) = &journal.before {
        if matches!(Manifest::load(dir)?, Loaded::Found(saved) if saved == journal.manifest) {
            before.save_on(disk, dir)?;
        }
    }
    // The file at the name `put` fills is the one ion checked.
    let is_new = |put: &Move| {
        let checked = journal.manifest.checked.get(&put.to);
        let now = Stamp::at(&dir.join(&put.to));
        checked
            .zip(now)
            .is_some_and(|(stamp, now)| stamp.holds(&now))
    };
    // The old file is still at the name `put` would fill.
    let not_taken_out = |put: &Move| -> IonResult<bool> {
        match journal.take_out.iter().find(|out| out.from == put.to) {
            Some(out) => Ok(!exists(&dir.join(&out.to))? && !is_new(put)),
            None => Ok(false),
        }
    };
    let is_in = |put: &Move| -> IonResult<bool> {
        Ok(!exists(&dir.join(&put.from))?
            && exists(&dir.join(&put.to))?
            && (journal.is_held(put) || !not_taken_out(put)?))
    };
    for put in journal.put_in.iter().rev() {
        if !is_in(put)? {
            continue;
        }
        if journal.is_held(put) {
            // Held back only while something else is still to be put back.
            let mut mixed = false;
            for other in &journal.put_in {
                mixed |= other != put && is_in(other)?;
            }
            for out in &journal.take_out {
                mixed |= out.to != put.from && exists(&dir.join(&out.to))?;
            }
            if !mixed {
                continue;
            }
        }
        let name = dir.join(&put.to);
        let to = if journal.is_held(put) || is_new(put) {
            dir.join(&put.from)
        } else {
            // Cut short, or changed by somebody since the crash.
            free_kept_name(&name)?
        };
        move_file(disk, &name, &to)?;
    }
    for out in journal.take_out.iter().rev() {
        let (name, moved) = (dir.join(&out.from), dir.join(&out.to));
        match (exists(&name)?, exists(&moved)?) {
            (true, false) => {}
            (false, true) => move_file(disk, &moved, &name)?,
            (true, true) => {
                // Put there by somebody else since the crash.
                move_file(disk, &name, &free_kept_name(&name)?)?;
                move_file(disk, &moved, &name)?;
            }
            (false, false) => {
                return Err(Trouble::Damaged(format!("{} is missing", name.display())))
            }
        }
    }
    for folder in journal.touched(dir) {
        sync(disk, &folder)?;
    }
    remove_if_there(disk, &dir.join(JOURNAL))?;
    Ok(sync(disk, dir)?)
}

/// Complete a switch whose new version is in place.
fn finish(disk: &mut dyn Disk, dir: &Path, journal: &Journal) -> Result<(), Trouble> {
    // A file system that lost a rename has the record but not the files.
    let in_place = |put: &Move| {
        let size = fs::metadata(dir.join(&put.to))
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len());
        let expected = part_of(&put.from).and_then(|_| journal.manifest.checked.get(&put.to));
        size.is_some() && expected.is_none_or(|stamp| size == Some(stamp.size))
    };
    // A file the new version does not have is still there, or is again.
    let mut left = false;
    for out in &journal.take_out {
        let dropped = !journal.put_in.iter().any(|put| put.to == out.from);
        left |= dropped && exists(&dir.join(&out.from))?;
    }
    if left || !journal.put_in.iter().all(in_place) {
        uncommit(disk, dir)?;
        return undo(disk, dir, journal);
    }
    record(disk, dir, journal).map_err(Trouble::Unrecorded)
}

/// Step 5: DONE becomes CLEAN once its manifest is saved.
fn record(disk: &mut dyn Disk, dir: &Path, journal: &Journal) -> IonResult<()> {
    journal.manifest.save_on(disk, dir)?;
    remove_if_there(disk, &dir.join(JOURNAL))?;
    remove_if_there(disk, &dir.join(CLEAN))?;
    move_file(disk, &dir.join(DONE), &dir.join(CLEAN))?;
    sync(disk, dir)
}

/// Step 6: delete the old files ion wrote, then the record.
fn clean_up(disk: &mut dyn Disk, dir: &Path) -> Result<(), Trouble> {
    let clean = dir.join(CLEAN);
    if !exists(&clean)? {
        return Ok(());
    }
    for old in Journal::load(dir, CLEAN)?.old_names() {
        let old = dir.join(old);
        if exists(&old)? {
            disk.remove(&old).map_err(|e| in_use_or_io(&old, e))?;
        }
    }
    remove_if_there(disk, &clean)?;
    Ok(sync(disk, dir)?)
}

fn clean_up_or_log(disk: &mut dyn Disk, dir: &Path) {
    if clean_up(disk, dir).is_err() {
        logging::event(
            tracing::Level::WARN,
            Component::Models,
            "A model was updated, but its old files could not be removed yet.",
            None,
        );
    }
}

/// Complete or take back what a crashed switch left in `dir`, up to CLEAN.
fn replay(disk: &mut dyn Disk, dir: &Path) -> Result<(), Trouble> {
    // The same record under an earlier name too: a file system lost a rename,
    // and a newer manifest may be saved since.
    if let Ok(clean) = fs::read(dir.join(CLEAN)) {
        for name in [JOURNAL, DONE] {
            if fs::read(dir.join(name)).is_ok_and(|record| record == clean) {
                remove_if_there(disk, &dir.join(name))?;
            }
        }
    }
    if exists(&dir.join(DONE))? {
        finish(disk, dir, &Journal::load(dir, DONE)?)
    } else if exists(&dir.join(JOURNAL))? {
        undo(disk, dir, &Journal::load(dir, JOURNAL)?)
    } else {
        Ok(())
    }
}

/// One of the records `names` is in `dir`.
fn has_record(dir: &Path, names: &[&str]) -> bool {
    let there = |name: &&str| fs::symlink_metadata(dir.join(name)).is_ok();
    names.iter().any(there)
}

/// A switch in `dir` was cut off before its manifest was saved, and no
/// recovery has succeeded yet.
pub(super) fn is_unsettled(dir: &Path) -> bool {
    has_record(dir, &[JOURNAL, DONE])
}

/// The switch in `dir` was cut off before the new version counted, and the
/// old one is not back yet.
pub(super) fn is_half_done(dir: &Path) -> bool {
    has_record(dir, &[JOURNAL])
}

fn interrupted(dir: &Path) -> bool {
    has_record(dir, &[JOURNAL, DONE, CLEAN])
}

/// Recover the model folder `dir` after a crash. Without a record this only
/// looks for one. Old files that cannot go yet are no error.
pub(super) fn settle(root: &DataRoot, dir: &Path) -> IonResult<()> {
    if !interrupted(dir) {
        return Ok(());
    }
    let _storage = crate::paths::storage_mutex()
        .lock()
        .map_err(|_| IonError::internal("path storage lock is poisoned; restart ion".into()))?;
    settle_locked(root, dir)
}

/// `settle` for a caller that holds the storage mutex.
pub(super) fn settle_locked(root: &DataRoot, dir: &Path) -> IonResult<()> {
    settle_locked_before(root, dir, None)
}

/// `settle_locked` that begins no recovery at or after `deadline`.
fn settle_locked_before(
    root: &DataRoot,
    dir: &Path,
    deadline: Option<std::time::Instant>,
) -> IonResult<()> {
    if !interrupted(dir) {
        return Ok(());
    }
    let recovered = lock_store(root, Store::Models).and_then(|_lock| {
        crate::engine::launch::before_deadline(deadline)?;
        let disk = &mut RealDisk;
        replay(disk, dir).map_err(|trouble| unsettled(dir, &trouble))?;
        clean_up_or_log(disk, dir);
        Ok(())
    });
    if is_unsettled(dir) {
        recovered
    } else {
        Ok(())
    }
}

/// `settle` or `settle_locked` for every model folder directly in
/// `models_dir`. One that cannot be recovered is left for the next time.
pub(super) fn settle_all(
    root: &DataRoot,
    models_dir: &Path,
    settle: fn(&DataRoot, &Path) -> IonResult<()>,
) {
    for entry in fs::read_dir(models_dir).into_iter().flatten().flatten() {
        let _ = settle(root, &entry.path());
    }
}

/// The folders whose record may be about `model`: itself, or one it is in.
fn folders(model: &Path) -> impl Iterator<Item = &Path> {
    model.ancestors().take(1 + CLEANUP_DEPTH as usize)
}

/// `settle` for the folder of the model an engine is about to start. An error
/// when that model is the one that could not be recovered; another model in
/// the folder does not stop it. A record that cannot be read names none: the
/// engine's own check then finds the missing file.
pub(crate) fn settle_model(root: &DataRoot, model: &Path) -> IonResult<()> {
    for dir in folders(model) {
        if let Err(error) = settle(root, dir) {
            stops_model(dir, model, error)?;
        }
    }
    Ok(())
}

/// `settle_model` for a start's preparation, which holds the path admission
/// lock: the storage mutex is waited for until `deadline` at most (then the
/// start reports busy), and no recovery begins at or after `deadline`.
pub(crate) fn settle_model_by(
    root: &DataRoot,
    model: &Path,
    deadline: std::time::Instant,
) -> IonResult<()> {
    for dir in folders(model) {
        if !interrupted(dir) {
            continue;
        }
        let _storage = crate::paths::storage_by(deadline)?;
        crate::engine::launch::before_deadline(Some(deadline))?;
        if let Err(error) = settle_locked_before(root, dir, Some(deadline)) {
            stops_model(dir, model, error)?;
        }
    }
    Ok(())
}

/// `error`, from recovering `dir`, when the record there is about `model`;
/// another model's failed recovery does not stop it. A record that cannot be
/// read names none: the engine's own check then finds the missing file.
fn stops_model(dir: &Path, model: &Path, error: IonError) -> IonResult<()> {
    let record = Journal::load(dir, DONE).or_else(|_| Journal::load(dir, JOURNAL));
    let named = |m: &Move| is_part_of(&dir.join(&m.from), model);
    if record.is_ok_and(|journal| {
        dir == model || journal.take_out.iter().chain(&journal.put_in).any(named)
    }) {
        return Err(error);
    }
    Ok(())
}

/// The old files of the model at `target` that a switch in `repo` moved out
/// and no recovery could put back. They go with the model.
pub(super) fn stranded_files(repo: &Path, target: &Path) -> Vec<PathBuf> {
    if !is_unsettled(repo) {
        return Vec::new();
    }
    let of_model = |(old, _): (PathBuf, u64)| {
        let name = old.file_name()?.to_str()?.strip_suffix(OLD)?;
        (model_id(&old.with_file_name(name)) == model_id(target)).then_some(old)
    };
    old_files(repo).into_iter().filter_map(of_model).collect()
}

/// The old files in `dir` that ion wrote and a switch moved out. They go when
/// the whole folder's model does.
pub(super) fn moved_out_files(dir: &Path) -> Vec<PathBuf> {
    let records = [JOURNAL, DONE, CLEAN].map(|name| Journal::load(dir, name).ok());
    let names = records.iter().flatten().flat_map(Journal::old_names);
    let paths = names.map(|name| dir.join(name));
    paths
        .filter(|path| matches!(exists(path), Ok(true)))
        .collect()
}

/// After a delete of the model that is the folder `dir`: no recovery can
/// bring it back.
pub(super) fn drop_records(dir: &Path) {
    for name in [JOURNAL, DONE, CLEAN] {
        let _ = remove_if_there(&mut RealDisk, &dir.join(name));
    }
}

/// After a delete of `model`: a record that could not be used goes with the
/// last of the files it is about.
pub(super) fn forget_deleted(root: &DataRoot, model: &Path) {
    for dir in folders(model).filter(|dir| is_unsettled(dir)) {
        let Ok(_lock) = lock_store(root, Store::Models) else {
            return;
        };
        for name in [DONE, JOURNAL] {
            let gone = match Journal::load(dir, name) {
                Ok(journal) => {
                    let moves = journal.take_out.iter().chain(&journal.put_in);
                    let mut names = moves.flat_map(|m| [&m.from, &m.to]);
                    // A file kept aside stays, with or without a record.
                    let kept = |name: &str| {
                        let moved = journal.take_out.iter().any(|out| out.to == name);
                        moved && !name.ends_with(OLD)
                    };
                    names.all(|name| kept(name) || matches!(exists(&dir.join(name)), Ok(false)))
                }
                Err(Trouble::Damaged(_)) => old_files(dir).is_empty(),
                Err(_) => false,
            };
            if gone {
                let _ = remove_if_there(&mut RealDisk, &dir.join(name));
            }
        }
    }
}

/// `settle` before a new download into `dir`. A record that cannot be used no
/// longer blocks the folder: the old files it moved out are kept under
/// `.before-update` names, and the download starts afresh.
pub(super) fn settle_for_download(root: &DataRoot, dir: &Path) -> IonResult<()> {
    if !interrupted(dir) && old_files(dir).is_empty() {
        return Ok(());
    }
    let _storage = crate::paths::storage_mutex()
        .lock()
        .map_err(|_| IonError::internal("path storage lock is poisoned; restart ion".into()))?;
    let _lock = match lock_store(root, Store::Models) {
        Ok(lock) => lock,
        Err(error) if is_unsettled(dir) => return Err(error),
        Err(_) => return Ok(()),
    };
    let disk = &mut RealDisk;
    let clean = match replay(disk, dir) {
        Ok(()) => {
            clean_up_or_log(disk, dir);
            Journal::load(dir, CLEAN).ok()
        }
        Err(Trouble::Damaged(_)) => {
            logging::event(
                tracing::Level::WARN,
                Component::Models,
                "The record of an interrupted model update is damaged. Its old files are kept.",
                None,
            );
            // An older cleanup may name old files of the damaged update.
            None
        }
        Err(trouble) => return Err(unsettled(dir, &trouble)),
    };
    let waiting = |old: &Path| {
        let names = clean.iter().flat_map(|journal| journal.old_names());
        names.into_iter().any(|name| dir.join(name) == old)
    };
    for (old, _) in old_files(dir) {
        if waiting(&old) {
            continue;
        }
        let name = old.file_name().unwrap_or_default().to_string_lossy();
        let original = old.with_file_name(name.strip_suffix(OLD).unwrap_or(&name));
        let moved = free_kept_name(&original).and_then(|kept| move_file(disk, &old, &kept));
        match moved {
            Err(error) if is_unsettled(dir) => return Err(unsettled(dir, &Trouble::Failed(error))),
            // Only a later switch may need the name, and it checks.
            Err(_) => return Ok(()),
            Ok(()) => {}
        }
    }
    remove_if_there(disk, &dir.join(JOURNAL))?;
    remove_if_there(disk, &dir.join(DONE))?;
    if clean.is_none() {
        let _ = remove_if_there(disk, &dir.join(CLEAN));
    }
    sync(disk, dir)
}

/// Files in `dir`, links not followed, whose name `wanted` accepts, with
/// their sizes.
fn files_named(dir: &Path, wanted: impl Fn(&str) -> bool) -> Vec<(PathBuf, u64)> {
    let mut walk = Walk::default();
    collect_leftovers(dir, CLEANUP_DEPTH, &mut walk);
    let mut found: Vec<_> = walk
        .found
        .into_iter()
        .filter(|(path, _)| {
            path.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(&wanted)
        })
        .filter_map(|(path, meta)| meta.filter(|m| !m.is_dir()).map(|m| (path, m.len())))
        .collect();
    found.sort();
    found
}

fn old_files(dir: &Path) -> Vec<(PathBuf, u64)> {
    files_named(dir, |name| name.ends_with(OLD))
}

/// Every file ion kept aside in `dir`, with its size.
pub(super) fn kept_files(dir: &Path) -> Vec<(PathBuf, u64)> {
    files_named(dir, |name| kept_name(name).is_some())
}

/// The name a file had before ion kept it aside as `name`, if it did.
fn kept_name(name: &str) -> Option<&str> {
    let (before, n) = name.rsplit_once(KEPT)?;
    let number = n.strip_prefix('-').and_then(|n| n.parse::<u32>().ok());
    (n.is_empty() || number.is_some()).then_some(before)
}

/// The name a file had before a switch moved it out as `name`, to be deleted
/// or kept aside, if one did.
pub(super) fn name_before(name: &str) -> Option<&str> {
    name.strip_suffix(OLD).or_else(|| kept_name(name))
}

/// `error` said as `message`; trying again helps when it did before.
fn retry_later(error: &IonError, message: String) -> IonError {
    match error {
        IonError::Failure(failure) if failure.retryable => IonError::conflict(message),
        _ => IonError::internal(message),
    }
}

fn unsettled(dir: &Path, trouble: &Trouble) -> IonError {
    let repo = dir.file_name().unwrap_or_default().to_string_lossy();
    let repo = repo.replacen("__", "/", 1);
    match trouble {
        Trouble::Damaged(reason) => IonError::internal(format!(
            "The update of {repo} stopped partway and cannot be undone: {reason}. Download the model again, or delete it under Your models on Home."
        )),
        Trouble::Unrecorded(error) => {
            let reason = error.detail();
            let message = format!(
                "The new version of {repo} is installed, but ion could not finish its records: {}. ion tries again when you refresh Your models.",
                reason.trim_end_matches('.')
            );
            retry_later(error, message)
        }
        Trouble::Failed(error) => {
            let reason = error.detail();
            let message = format!(
                "The update of {repo} stopped partway and could not be undone yet: {}. ion tries again when you refresh Your models.",
                reason.trim_end_matches('.')
            );
            retry_later(error, message)
        }
    }
}

#[cfg(test)]
mod tests;
