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
//! 4. The journal is renamed to DONE. From here recovery only cleans up.
//! 5. The manifest is saved, the `.ion-old` files and DONE are deleted.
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
use super::{local_path_for, part_key, part_of, with_suffix, Loaded, Manifest};
use super::{CLEANUP_DEPTH, MANIFEST, MANIFEST_TMP};
use crate::error::is_file_in_use;
use crate::logging::{self, Component};
use crate::paths::store_lock::{lock_store, Store};
use crate::paths::DataRoot;
use crate::{IonError, IonResult};

/// The switch in progress: recovery puts the old version back.
const JOURNAL: &str = ".ion-llm-update.json";
const JOURNAL_TMP: &str = ".ion-llm-update.json.tmp";
/// The same record once the new version is in place: recovery cleans up.
const DONE: &str = ".ion-llm-update-done.json";
/// An old file moved out during a switch.
const OLD: &str = ".ion-old";
/// A file ion could not prove it wrote, moved out of the way for good.
const KEPT: &str = ".before-update";

/// The names of ion's own records in a model folder.
pub(super) fn is_own_file(name: &OsStr) -> bool {
    [MANIFEST, MANIFEST_TMP, JOURNAL, JOURNAL_TMP, DONE]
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
}

impl Journal {
    /// The switch that makes `changes`, the key file's first, in `dir`.
    pub(super) fn new(
        dir: &Path,
        changes: &[(&str, Change)],
        manifest: Manifest,
    ) -> IonResult<Self> {
        let (mut take_out, mut put_in) = (Vec::new(), Vec::new());
        for &(path, change) in changes {
            let old = match change {
                Change::New => None,
                Change::Replace | Change::Hold => Some(format!("{path}{OLD}")),
                Change::SetAside => Some(format!("{path}{}", free_kept_suffix(&dir.join(path))?)),
            };
            let new = match (change, &old) {
                (Change::Hold, Some(old)) => old.clone(),
                _ => part_key(path),
            };
            if let Some(to) = old {
                let from = path.to_string();
                take_out.push(Move { from, to });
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

fn move_file(disk: &mut dyn Disk, from: &Path, to: &Path) -> IonResult<()> {
    disk.move_to(from, to).map_err(|e| in_use_or_io(from, e))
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

/// The error for a file a download could not move into or out of place.
pub(super) fn in_use_or_io(path: &Path, e: io::Error) -> IonError {
    if !is_file_in_use(&e) {
        return IonError::io(path, e);
    }
    IonError::conflict(format!(
        "{} is in use by another app. Your current model is unchanged and the new files are kept. Close that app, then start the download again.",
        path.file_name().unwrap_or(path.as_os_str()).to_string_lossy()
    ))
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
    // A cleanup that failed earlier must not be mistaken for this switch's.
    replay(disk, dir).map_err(|trouble| unsettled(dir, &trouble))?;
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
    // The new version is in place; what is left the next settle repeats.
    let finished = journal
        .manifest
        .save_on(disk, dir)
        .and_then(|()| clean_up(disk, dir, journal));
    if finished.is_err() {
        logging::event(
            tracing::Level::WARN,
            Component::Models,
            "A model was updated, but its old files could not be removed yet.",
            None,
        );
    }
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
            move_file(disk, &dir.join(&m.from), &dir.join(&m.to))?;
        }
        for folder in journal.touched(dir) {
            sync(disk, &folder)?;
        }
    }
    move_file(disk, &path, &dir.join(DONE))?;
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
    // The old file is still at the name `put` would fill.
    let not_taken_out = |put: &Move| -> IonResult<bool> {
        match journal.take_out.iter().find(|out| out.from == put.to) {
            Some(out) => Ok(!exists(&dir.join(&out.to))?),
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
        move_file(disk, &dir.join(&put.to), &dir.join(&put.from))?;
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
    if !matches!(Manifest::load(dir)?, Loaded::Found(saved) if saved == journal.manifest) {
        // A file system that lost a rename has the record but not the files.
        let in_place = |put: &Move| {
            let size = fs::metadata(dir.join(&put.to))
                .ok()
                .filter(|meta| meta.is_file())
                .map(|meta| meta.len());
            let expected = part_of(&put.from).and_then(|_| journal.manifest.checked.get(&put.to));
            size.is_some() && expected.is_none_or(|stamp| size == Some(stamp.size))
        };
        if !journal.put_in.iter().all(in_place) {
            uncommit(disk, dir)?;
            return undo(disk, dir, journal);
        }
        journal.manifest.save_on(disk, dir)?;
    }
    Ok(clean_up(disk, dir, journal)?)
}

/// Delete the old files ion wrote, then the record.
fn clean_up(disk: &mut dyn Disk, dir: &Path, journal: &Journal) -> IonResult<()> {
    for out in &journal.take_out {
        let held = journal.put_in.iter().any(|put| put.from == out.to);
        if !held && out.to.ends_with(OLD) {
            remove_if_there(disk, &dir.join(&out.to))?;
        }
    }
    remove_if_there(disk, &dir.join(JOURNAL))?;
    remove_if_there(disk, &dir.join(DONE))?;
    sync(disk, dir)
}

/// Complete or take back what a crashed switch left in `dir`.
fn replay(disk: &mut dyn Disk, dir: &Path) -> Result<(), Trouble> {
    if exists(&dir.join(DONE))? {
        finish(disk, dir, &Journal::load(dir, DONE)?)
    } else if exists(&dir.join(JOURNAL))? {
        undo(disk, dir, &Journal::load(dir, JOURNAL)?)
    } else {
        Ok(())
    }
}

fn interrupted(dir: &Path) -> bool {
    [JOURNAL, DONE]
        .iter()
        .any(|name| fs::symlink_metadata(dir.join(name)).is_ok())
}

/// Recover the model folder `dir` after a crash. Without a record this only
/// looks for one.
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
    if !interrupted(dir) {
        return Ok(());
    }
    let _lock = lock_store(root, Store::Models)?;
    replay(&mut RealDisk, dir).map_err(|trouble| unsettled(dir, &trouble))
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

/// `settle` for the folder of the model an engine is about to start: `model`
/// itself, or one it is a file in.
pub(crate) fn settle_model(root: &DataRoot, model: &Path) -> IonResult<()> {
    for dir in model.ancestors().take(1 + CLEANUP_DEPTH as usize) {
        settle(root, dir)?;
    }
    Ok(())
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
    let _lock = lock_store(root, Store::Models)?;
    let disk = &mut RealDisk;
    match replay(disk, dir) {
        Ok(()) => {}
        Err(Trouble::Damaged(_)) => logging::event(
            tracing::Level::WARN,
            Component::Models,
            "The record of an interrupted model update is damaged. Its old files are kept.",
            None,
        ),
        Err(trouble) => return Err(unsettled(dir, &trouble)),
    }
    for (old, _) in old_files(dir) {
        let name = old.file_name().unwrap_or_default().to_string_lossy();
        let original = old.with_file_name(name.strip_suffix(OLD).unwrap_or(&name));
        move_file(disk, &old, &free_kept_name(&original)?)?;
    }
    remove_if_there(disk, &dir.join(JOURNAL))?;
    remove_if_there(disk, &dir.join(DONE))?;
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
    files_named(dir, |name| {
        name.rsplit_once(KEPT).is_some_and(|(_, n)| {
            let number = n.strip_prefix('-').and_then(|n| n.parse::<u32>().ok());
            n.is_empty() || number.is_some()
        })
    })
}

fn unsettled(dir: &Path, trouble: &Trouble) -> IonError {
    let repo = dir.file_name().unwrap_or_default().to_string_lossy();
    let repo = repo.replacen("__", "/", 1);
    match trouble {
        Trouble::Damaged(reason) => IonError::internal(format!(
            "The update of {repo} stopped partway and cannot be undone: {reason}. Download the model again, or delete it under Your models on Home."
        )),
        Trouble::Failed(error) => {
            let reason = error.detail();
            let message = format!(
                "The update of {repo} stopped partway and could not be undone yet: {}. ion tries again when you refresh Your models.",
                reason.trim_end_matches('.')
            );
            match error {
                IonError::Failure(failure) if failure.retryable => IonError::conflict(message),
                _ => IonError::internal(message),
            }
        }
    }
}

#[cfg(test)]
mod tests;
