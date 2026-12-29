//! A checked download: every file comes from one commit and waits as
//! `<name>.part` until its content is known. Files that must change together
//! (a split set, an MLX model) are installed together, once all of them are
//! there.

use futures_util::StreamExt;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::delete_plan::{move_checked, sync_dir, tidy_download_dir};
use super::download_plan::{units, PlannedFile};
use super::hf_api::{open_from, HfTreeEntry};
use super::switch::{self, in_use_or_io, Change, Journal, RealDisk};
use super::transfer::{cancellable_network, check_cancel, write_download_stream};
use super::verify::{file_step, is_users_edit, part_step, Digest, FileStep, Hasher};
use super::{
    is_weight, local_path_for, mlx_folder, model_users, part_key, part_of, picture_download,
    split_shard, with_suffix, Env, Loaded, Manifest, Progress, Stamp, Writing,
};
use crate::error::ErrorCode;
use crate::paths::store_lock::{lock_store, Store};
use crate::{IonError, IonResult};

/// How often a running transfer or check is reported.
const REPORT: Duration = Duration::from_millis(250);
/// A switch to a downloaded version waits this many path waits (30 s) for
/// earlier model or path work before it reports busy.
const SWITCH_WAIT_FACTOR: u32 = 6;

/// A download into `target` and the manifest of what it holds.
pub(super) struct CheckedDownload<'a> {
    pub env: &'a Env<'a>,
    pub client: reqwest::Client,
    pub repo_id: &'a str,
    pub commit: String,
    pub target: &'a Path,
    pub manifest: Manifest,
    pub cancel: &'a Arc<AtomicBool>,
    /// Files in place whose content is not what the manifest records.
    pub foreign: BTreeSet<String>,
    /// The picture file among the files: it never takes the place of a file
    /// ion cannot prove it wrote.
    pub picture: Option<String>,
}

impl CheckedDownload<'_> {
    pub(super) fn plan(&self, files: &[PlannedFile]) -> Vec<FileStep> {
        let step = |file| file_step(file, &self.manifest);
        files.iter().map(step).collect()
    }

    /// Delete the `.part`s ion recorded that no download of this repo can
    /// continue. One beside a file that may be kept waits for `finish`.
    pub(super) fn drop_unusable_parts(
        &mut self,
        tree: &[HfTreeEntry],
        files: &[PlannedFile],
        steps: &[FileStep],
    ) -> IonResult<()> {
        let unusable = |(key, oid): &(&String, &String)| {
            let Some(path) = part_of(key) else {
                return false;
            };
            match files.iter().position(|file| file.repo_path == path) {
                Some(i) => steps[i] == FileStep::Fetch,
                // Another selection's: it can go on while the repo has it.
                None => !tree.iter().any(|entry| {
                    entry.path == **key || (entry.path == path && entry.oid.as_ref() == Some(oid))
                }),
            }
        };
        let recorded = self.manifest.files.iter();
        let keys: Vec<String> = recorded.filter(unusable).map(|(k, _)| k.clone()).collect();
        for key in &keys {
            self.discard(key)?;
        }
        if keys.is_empty() {
            return Ok(());
        }
        self.manifest.save(self.target)
    }

    /// Delete the recorded file `key` and forget it; the caller saves.
    fn discard(&mut self, key: &str) -> IonResult<()> {
        if let Some(path) = local_path_for(self.target, key) {
            match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(IonError::io(&path, e))
                }
                _ => {}
            }
        }
        self.manifest.forget(key);
        Ok(())
    }

    /// Where the repo changed only the case of a name, a disk that ignores
    /// case has the new name already: its record goes over to that.
    pub(super) fn adopt_new_case(&mut self, files: &[PlannedFile]) -> IonResult<()> {
        let recorded: Vec<String> = self.manifest.files.keys().cloned().collect();
        for old in recorded {
            let Some(file) = self.renamed_in_case(&old, files)? else {
                continue;
            };
            let new = file.repo_path;
            if let Some(oid) = self.manifest.files.remove(&old) {
                self.manifest.files.entry(new.into()).or_insert(oid);
            }
            if let Some(stamp) = self.manifest.checked.remove(&old) {
                self.manifest.checked.entry(new.into()).or_insert(stamp);
            }
        }
        Ok(())
    }

    /// The file of the new version that the file at `old` is, under a name
    /// that differs only in case.
    fn renamed_in_case<'f>(
        &self,
        old: &str,
        files: &'f [PlannedFile<'f>],
    ) -> IonResult<Option<&'f PlannedFile<'f>>> {
        let lower = old.to_lowercase();
        let same = |file: &&PlannedFile| file.repo_path.to_lowercase() == lower;
        let Some(file) = files.iter().find(same) else {
            return Ok(None);
        };
        let one_file = file.repo_path != old
            && fs::symlink_metadata(&file.local).is_ok()
            && !is_spelled(self.target, file.repo_path)?;
        Ok(one_file.then_some(file))
    }

    /// Record that `key` holds the content of `oid` as it looks now.
    fn credit(&mut self, key: String, oid: Option<&str>, stamp: Stamp) -> IonResult<()> {
        let oid = oid.unwrap_or_default().to_string();
        self.manifest.files.insert(key.clone(), oid);
        self.manifest.checked.insert(key, stamp);
        self.manifest.save(self.target)
    }

    /// Hash every file in place that only its content can tell. Returns
    /// whether one of them must be fetched after all.
    pub(super) async fn check_files(
        &mut self,
        files: &[PlannedFile<'_>],
        steps: &mut [FileStep],
        progress: &Progress<'_>,
    ) -> IonResult<bool> {
        let mut failed = false;
        for (i, (file, step)) in files.iter().zip(steps).enumerate() {
            let (FileStep::Check, Some(digest)) = (*step, &file.digest) else {
                continue;
            };
            let (content, stamp) = self
                .hash_whole(&file.local, file.repo_path, i, progress)
                .await?;
            if content.matches(digest) {
                self.credit(file.repo_path.into(), file.oid, stamp)?;
                *step = FileStep::Done;
                continue;
            }
            self.judge(file.repo_path, &content, stamp)?;
            if is_users_edit(file, &self.manifest) {
                *step = FileStep::Edited;
            } else {
                *step = part_step(file, &self.manifest);
                failed = true;
            }
        }
        Ok(failed)
    }

    /// Keep what `content`, the old file's, says about who wrote it.
    fn judge(
        &mut self,
        path: &str,
        content: &super::verify::Content,
        stamp: Stamp,
    ) -> IonResult<bool> {
        let ours = match self.manifest.files.get(path) {
            Some(recorded) => content.is(recorded),
            None => false,
        };
        if ours {
            self.manifest.checked.insert(path.into(), stamp);
            self.manifest.save(self.target)?;
        } else {
            self.foreign.insert(path.into());
        }
        Ok(ours)
    }

    /// How the file `file` replaces has to go: an old file goes for good only
    /// when its content is what ion recorded.
    async fn change_for(
        &mut self,
        file: &PlannedFile<'_>,
        index: usize,
        progress: &Progress<'_>,
    ) -> IonResult<Change> {
        match fs::symlink_metadata(&file.local) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Change::New),
            Err(e) => return Err(IonError::io(&file.local, e)),
            Ok(_) => {}
        }
        let ours = self.is_ours(file.repo_path, &file.local, index, progress);
        Ok(if ours.await? {
            Change::Replace
        } else {
            Change::SetAside
        })
    }

    fn is_picture(&self, file: &PlannedFile<'_>) -> bool {
        self.picture.as_deref() == Some(file.repo_path)
    }

    /// Whether `check_files` found a file in the picture file's place that
    /// ion cannot prove it wrote.
    pub(super) fn picture_is_taken(&self) -> bool {
        let picture = self.picture.as_ref();
        picture.is_some_and(|path| self.foreign.contains(path))
    }

    /// Fetch and install the picture file, unless a file of its name is there
    /// that ion cannot prove it wrote: found out before anything is fetched.
    pub(super) async fn update_picture(
        &mut self,
        index: usize,
        files: &[PlannedFile<'_>],
        steps: &[FileStep],
        progress: &mut Progress<'_>,
    ) -> IonResult<()> {
        let file = &files[index];
        if steps[index] != FileStep::Done
            && self.change_for(file, index, progress).await? == Change::SetAside
        {
            return Err(picture_download::taken(file));
        }
        let updated = self.update(&[index], files, steps, progress).await;
        updated.map_err(|e| e.led_by(&picture_download::missing(file)))?;
        Ok(())
    }

    /// Whether the file at `local` holds what ion recorded for `path`.
    async fn is_ours(
        &mut self,
        path: &str,
        local: &Path,
        index: usize,
        progress: &Progress<'_>,
    ) -> IonResult<bool> {
        let Some(now) = Stamp::at(local) else {
            return Ok(false);
        };
        let known = self.manifest.checked.get(path);
        if known.is_some_and(|stamp| stamp.holds(&now)) {
            return Ok(true);
        }
        if self.foreign.contains(path) || !self.manifest.files.contains_key(path) {
            return Ok(false);
        }
        let (content, stamp) = self.hash_whole(local, path, index, progress).await?;
        self.judge(path, &content, stamp)
    }

    /// The files in an MLX folder that have no place in the new version: what
    /// ion recorded and the repo no longer has, shards of another set that an
    /// earlier version of ion left, and, when anything changes (`changes`),
    /// files of others that mlx_lm would use with the new weights. Everything
    /// else stays.
    async fn retired(
        &mut self,
        files: &[PlannedFile<'_>],
        changes: bool,
        progress: &Progress<'_>,
    ) -> IonResult<Vec<(String, Change)>> {
        let listed: BTreeSet<&str> = files.iter().map(|file| file.repo_path).collect();
        let gone = |key: &&String| part_of(key).is_none() && !listed.contains(key.as_str());
        let recorded: Vec<String> = self.manifest.files.keys().filter(gone).cloned().collect();
        let mut retired = Vec::new();
        for path in recorded {
            let local = local_path_for(self.target, &path);
            let Some(local) = local.filter(|local| is_file_or_link(local)) else {
                // Deleted since. A file of that name is somebody else's.
                self.manifest.forget(&path);
                continue;
            };
            let ours = self.is_ours(&path, &local, files.len() - 1, progress);
            let change = if ours.await? {
                Change::Retire
            } else {
                Change::RetireAside
            };
            retired.push((path, change));
        }
        let changes = changes || !retired.is_empty();
        let unreadable = |e| IonError::io(self.target, e);
        for entry in fs::read_dir(self.target).map_err(unreadable)? {
            let entry = entry.map_err(unreadable)?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            // Until a download has finished here, no record says whose the
            // small files are.
            let in_the_way = match changes {
                true => {
                    mlx_folder::is_loaded(name)
                        || (self.manifest.commit.is_none() && mlx_folder::describes_model(name))
                }
                false => mlx_folder::is_of_another_set(name, files),
            };
            if in_the_way
                && !listed.contains(name)
                && !self.manifest.files.contains_key(name)
                && is_file_or_link(&entry.path())
                && self.renamed_in_case(name, files)?.is_none()
            {
                retired.push((name.into(), Change::RetireAside));
            }
        }
        Ok(retired)
    }

    /// Fetch what `unit` still lacks, then install it. The first file of a
    /// unit is the one no engine starts the model without. Returns whether
    /// files went that the new version does not have.
    pub(super) async fn update(
        &mut self,
        unit: &[usize],
        files: &[PlannedFile<'_>],
        steps: &[FileStep],
        progress: &mut Progress<'_>,
    ) -> IonResult<bool> {
        let in_place = |i: &usize| matches!(steps[*i], FileStep::Done | FileStep::Edited);
        let (kept, staged): (Vec<usize>, Vec<usize>) = unit.iter().partition(|i| in_place(i));
        for &i in &kept {
            self.recheck(&files[i], steps[i])?;
            let size = files[i].size.unwrap_or(0);
            progress.overall_done += size;
            progress.emit(files[i].repo_path, i + 1, size, size);
        }
        // All parts of a set count as downloading until it is installed.
        let mut writing = Vec::new();
        for &i in &staged {
            if let Some(parent) = files[i].local.parent() {
                fs::create_dir_all(parent).map_err(|e| IonError::io(parent, e))?;
            }
            writing.push(Writing::new(&with_suffix(&files[i].local, ".part")));
        }
        for &i in &staged {
            check_cancel(self.cancel)?;
            self.stage(&files[i], steps[i], i, progress).await?;
        }
        for &i in &staged {
            // Some network folders settle a file's time only later.
            let key = part_key(files[i].repo_path);
            if !self.manifest.holds(self.target, &key) {
                if files[i].digest.is_none() {
                    return Err(changed(&key));
                }
                let part = with_suffix(&files[i].local, ".part");
                let name = files[i].repo_path;
                let (content, stamp) = self.hash_whole(&part, name, i, progress).await?;
                self.accept(&files[i], &content, stamp)?;
            }
        }

        let mut changes = Vec::new();
        for &i in &staged {
            let change = self.change_for(&files[i], i, progress).await?;
            if change == Change::SetAside && self.is_picture(&files[i]) {
                return Err(picture_download::taken(&files[i]));
            }
            changes.push((files[i].repo_path, change));
        }
        let mut retired = Vec::new();
        if self.env.whole_folder {
            retired = self.retired(files, !changes.is_empty(), progress).await?;
        }
        changes.extend(retired.iter().map(|(path, change)| (&path[..], *change)));
        // What must still be as ion saw it at the moment of the switch.
        let mut watched: Vec<String> = Vec::new();
        for &i in kept.iter().filter(|&&i| steps[i] == FileStep::Done) {
            watched.push(files[i].repo_path.into());
        }
        for (path, change) in &changes {
            if !matches!(change, Change::Retire | Change::RetireAside) {
                watched.push(part_key(path));
            }
            if matches!(change, Change::Replace | Change::Retire) {
                watched.push(path.to_string());
            }
        }
        match changes[..] {
            [] => return Ok(false),
            [(path, change @ (Change::New | Change::Replace))] => {
                self.replace(path, change, &watched)?;
                return Ok(false);
            }
            _ => {}
        }
        let key = files[unit[0]].repo_path;
        if in_place(&unit[0]) {
            changes.insert(0, (key, Change::Hold));
        }
        self.switch(key, &changes, watched).await?;
        let gone: Vec<PathBuf> = retired.iter().map(|(p, _)| self.target.join(p)).collect();
        tidy_download_dir(self.target, &gone, false);
        Ok(!gone.is_empty())
    }

    /// One rename, which needs no journal: it happens or it does not.
    fn replace(&mut self, path: &str, change: Change, watched: &[String]) -> IonResult<()> {
        for key in watched {
            self.assert_unchanged(key)?;
        }
        let local = self.target.join(path);
        let part = with_suffix(&local, ".part");
        let moved = if change == Change::New {
            move_checked(&part, &local)
        } else {
            fs::rename(&part, &local).map_err(|e| why_not_replaced(&local, e))
        };
        moved.map_err(|e| in_use_or_io(&local, e))?;
        if let Some(folder) = local.parent() {
            sync_dir(folder).map_err(|e| IonError::io(folder, e))?;
        }
        self.manifest.installed(path);
        self.manifest.save(self.target)
    }

    /// Install `changes` together, unless the model that starts with `key` is
    /// in use.
    async fn switch(
        &mut self,
        key: &str,
        changes: &[(&str, Change)],
        watched: Vec<String>,
    ) -> IonResult<()> {
        let journal = Journal::new(self.target, changes, self.manifest.clone())?;
        let state = self.env.state;
        // A switch waits longer than a command: its files are downloaded and
        // checked already, and busy means starting the download again.
        let wait = state.path_wait * SWITCH_WAIT_FACTOR;
        let admission = cancellable_network(self.cancel, state.admit_paths_within(wait)).await?;
        let ion = super::ManagedModels::of(&*state.server.lock().await);
        let root = state.data_root.clone();
        let deadline = admission.deadline();
        let cancel = Arc::clone(self.cancel);
        let dir = self.target.to_path_buf();
        let repo_id = self.repo_id.to_string();
        let whole_folder = self.env.whole_folder;
        let only_leaves = |(_, change): &(&str, Change)| {
            matches!(change, Change::Hold | Change::Retire | Change::RetireAside)
        };
        let is_current = changes.iter().all(only_leaves);
        let key = self.target.join(key);
        let before = self.manifest.clone();
        let journal = tokio::task::spawn_blocking(move || {
            let _admission = admission;
            let _storage = crate::paths::storage_by(deadline)?;
            let _lock = lock_store(&root, Store::Models)?;
            let model = match whole_folder {
                // Of a link to the folder, only the link itself would count.
                true => fs::canonicalize(&dir).map_err(|e| IonError::io(&dir, e))?,
                false => key,
            };
            let uses = model_users(&model, &ion);
            if !uses.is_empty() {
                let uses = uses.join(", ");
                return Err(IonError::conflict(if is_current {
                    format!("{repo_id} is up to date, but its folder holds files that do not belong to it, and the model is in use: {uses}. Nothing was changed. Stop the server, then start the download again to move them out of the way.")
                } else {
                    format!("The new version of {repo_id} is downloaded and checked, but the model is in use: {uses}. Your current model is unchanged. Stop the server, then start the download again to switch to it.")
                }));
            }
            for key in &watched {
                before.assert_unchanged(&dir, key)?;
            }
            check_cancel(&cancel)?;
            switch::run(&mut RealDisk, &dir, &journal)?;
            Ok(journal)
        })
        .await
        .map_err(|_| {
            IonError::internal(
                "Installing the downloaded files stopped. Restart ion and start the download again.".into(),
            )
        })??;
        self.manifest = journal.into_manifest();
        Ok(())
    }

    /// Bring `<file>.part` to the file's whole, checked content.
    async fn stage(
        &mut self,
        file: &PlannedFile<'_>,
        step: FileStep,
        index: usize,
        progress: &mut Progress<'_>,
    ) -> IonResult<()> {
        let part = with_suffix(&file.local, ".part");
        let key = part_key(file.repo_path);
        let size = file.size.unwrap_or(0);
        let hasher = match step {
            FileStep::Done | FileStep::Edited | FileStep::Check => return Ok(()),
            FileStep::Staged => {
                progress.overall_done += size;
                progress.emit(file.repo_path, index + 1, size, size);
                return Ok(());
            }
            FileStep::CheckPart => {
                let name = file.repo_path;
                let (content, stamp) = self.hash_whole(&part, name, index, progress).await?;
                self.accept(file, &content, stamp)?;
                progress.overall_done += size;
                progress.emit(file.repo_path, index + 1, size, size);
                return Ok(());
            }
            FileStep::Resume(have) => {
                let name = file.repo_path;
                let hasher = self.hash(&part, have, name, index, progress).await?;
                if hasher.size() != have {
                    return Err(changed(&key));
                }
                hasher
            }
            FileStep::Fetch => {
                // Empty the .part before recording what it will hold.
                if fs::symlink_metadata(&part).is_ok() {
                    fs::remove_file(&part).map_err(|e| IonError::io(&part, e))?;
                }
                self.manifest.checked.remove(&key);
                let oid = file.oid.unwrap_or_default().to_string();
                self.manifest.files.insert(key.clone(), oid);
                self.manifest.save(self.target)?;
                Hasher::new()
            }
        };
        let hasher = self
            .stream_into(&part, file, hasher, index, progress)
            .await?;
        let got = hasher.size();
        if got != size {
            self.stamp_part(&key, &part)?;
            return Err(IonError::upstream(format!(
                "{} came out at {got} bytes but Hugging Face lists {size}. Start the download again to resume it.",
                file.repo_path
            ), true));
        }
        let stamp = Stamp::at(&part).ok_or_else(|| changed(&key))?;
        self.accept(file, &hasher.finish(), stamp)
    }

    /// Record `<file>.part` as complete, or discard it when its content is
    /// not what the repo lists.
    fn accept(
        &mut self,
        file: &PlannedFile<'_>,
        content: &super::verify::Content,
        stamp: Stamp,
    ) -> IonResult<()> {
        let key = part_key(file.repo_path);
        match &file.digest {
            Some(digest) if !content.matches(digest) => {
                self.discard(&key)?;
                self.manifest.save(self.target)?;
                Err(mismatch(file.repo_path, digest, content.like(digest)))
            }
            _ => self.credit(key, file.oid, stamp),
        }
    }

    /// Say that `<file>.part` stopped at bytes ion received and synced.
    fn stamp_part(&mut self, key: &str, part: &Path) -> IonResult<()> {
        if let Some(stamp) = Stamp::at(part) {
            self.manifest.checked.insert(key.into(), stamp);
            self.manifest.save(self.target)?;
        }
        Ok(())
    }

    /// Stream the rest of `file` into `part`, whose content `hasher` has read.
    /// Returns the hasher after the last byte.
    async fn stream_into(
        &mut self,
        part: &Path,
        file: &PlannedFile<'_>,
        mut hasher: Hasher,
        index: usize,
        progress: &mut Progress<'_>,
    ) -> IonResult<Hasher> {
        let url = format!(
            "{}/{}/resolve/{}/{}",
            self.env.hub, self.repo_id, self.commit, file.repo_path
        );
        let token = self.env.token.as_deref();
        let have = hasher.size();
        let (resp, from) = cancellable_network(
            self.cancel,
            open_from(&self.client, &url, token, have, file.repo_path),
        )
        .await?;
        if from != have {
            hasher = Hasher::new();
        }
        let size = file.size.unwrap_or(0);
        let left = size.saturating_sub(from);
        if resp.content_length().is_some_and(|length| length != left) {
            return Err(IonError::upstream(format!(
                "The response size of {} differs from its admitted size. Retry the download to refresh repository metadata.",
                file.repo_path
            ), true));
        }
        let mut out = if from > 0 {
            tokio::fs::OpenOptions::new().append(true).open(part).await
        } else {
            tokio::fs::File::create(part).await
        }
        .map_err(|e| IonError::io(part, e))?;
        progress.overall_done += from;
        let mut received = from;
        let mut last_emit = Instant::now();
        let mut stream = resp.bytes_stream().inspect(|chunk| {
            if let Ok(chunk) = chunk {
                received += chunk.len() as u64;
            }
        });
        let advanced = |bytes: &[u8]| {
            hasher.update(bytes);
            progress.overall_done += bytes.len() as u64;
            if last_emit.elapsed() > REPORT {
                progress.emit(file.repo_path, index + 1, hasher.size(), size);
                last_emit = Instant::now();
            }
        };
        let result = write_download_stream(
            &mut stream,
            &mut out,
            part,
            self.cancel,
            Some(left),
            advanced,
        )
        .await;
        drop((stream, out));
        // Final per-file emit
        progress.emit(file.repo_path, index + 1, hasher.size(), size);
        if let Err(error) = result {
            // What was written stays in the .part for the next run to resume,
            // vouched for only when the transfer merely stopped. A complete one
            // is compared with its digest before anything counts on it.
            let stopped = match &error {
                IonError::Cancelled => true,
                IonError::Failure(failure) => failure.code == ErrorCode::Upstream,
            };
            let complete = hasher.size() >= size && file.digest.is_some();
            if stopped && received <= size && !complete {
                self.stamp_part(&part_key(file.repo_path), part)?;
            }
            return Err(error);
        }
        Ok(hasher)
    }

    /// Hash all of `path`, and say how the file looked throughout.
    async fn hash_whole(
        &self,
        path: &Path,
        name: &str,
        index: usize,
        progress: &Progress<'_>,
    ) -> IonResult<(super::verify::Content, Stamp)> {
        let gone = || changed(name);
        let before = Stamp::at(path).ok_or_else(gone)?;
        let hasher = self.hash(path, u64::MAX, name, index, progress).await?;
        match Stamp::at(path) {
            Some(stamp) if stamp == before && hasher.size() == stamp.size => {
                Ok((hasher.finish(), stamp))
            }
            _ => Err(gone()),
        }
    }

    /// Hash the first `limit` bytes of `path`, reported as a check of `name`.
    async fn hash(
        &self,
        path: &Path,
        limit: u64,
        name: &str,
        index: usize,
        progress: &Progress<'_>,
    ) -> IonResult<Hasher> {
        let total = Stamp::at(path).map_or(0, |stamp| stamp.size.min(limit));
        let done = Arc::new(AtomicU64::new(0));
        let report = |done: u64| {
            let percent = done.min(total) * 100 / total.max(1);
            let what = format!("checking {name} ({percent}%)");
            progress.emit(&what, index + 1, done, total);
        };
        report(0);
        let (path, cancel, counted) = (
            path.to_path_buf(),
            Arc::clone(self.cancel),
            Arc::clone(&done),
        );
        let mut work = tokio::task::spawn_blocking(move || {
            let mut hasher = Hasher::new();
            hasher.read(&path, limit, &cancel, |read| {
                counted.fetch_add(read, Ordering::Relaxed);
            })?;
            Ok(hasher)
        });
        loop {
            tokio::select! {
                result = &mut work => return result.map_err(|_| IonError::internal(
                    "Checking the downloaded files stopped. Restart ion and start the download again.".into(),
                ))?,
                _ = tokio::time::sleep(REPORT) => report(done.load(Ordering::Relaxed)),
            }
        }
    }

    fn assert_unchanged(&self, key: &str) -> IonResult<()> {
        self.manifest.assert_unchanged(self.target, key)
    }

    /// `file`, which this download leaves in place, is still there and still
    /// what ion checked.
    fn recheck(&self, file: &PlannedFile<'_>, step: FileStep) -> IonResult<()> {
        match step {
            FileStep::Edited if Stamp::at(&file.local).is_some() => Ok(()),
            FileStep::Edited => Err(changed(file.repo_path)),
            _ => self.assert_unchanged(file.repo_path),
        }
    }

    /// Every file is in place: check once more that none changed meanwhile,
    /// then drop the leftover `.part`s and name the commit.
    pub(super) fn finish(
        &mut self,
        files: &[PlannedFile<'_>],
        steps: &[FileStep],
    ) -> IonResult<()> {
        for (file, &step) in files.iter().zip(steps) {
            self.recheck(file, step)?;
        }
        for file in files {
            let key = part_key(file.repo_path);
            if self.manifest.files.contains_key(&key) {
                self.discard(&key)?;
            }
        }
        self.manifest.commit = Some(self.commit.clone());
        match Manifest::load(self.target)? {
            Loaded::Found(saved) if saved == self.manifest => Ok(()),
            _ => self.manifest.save(self.target),
        }
    }
}

impl Manifest {
    fn holds(&self, dir: &Path, key: &str) -> bool {
        let now = local_path_for(dir, key).and_then(|path| Stamp::at(&path));
        match (self.checked.get(key), now) {
            (Some(stamp), Some(now)) => stamp.holds(&now),
            _ => false,
        }
    }

    fn assert_unchanged(&self, dir: &Path, key: &str) -> IonResult<()> {
        if self.holds(dir, key) {
            return Ok(());
        }
        Err(changed(key))
    }

    pub(super) fn forget(&mut self, key: &str) {
        self.files.remove(key);
        self.checked.remove(key);
    }

    /// `<path>.part` is now `path`.
    pub(super) fn installed(&mut self, path: &str) {
        let key = part_key(path);
        if let Some(oid) = self.files.remove(&key) {
            self.files.insert(path.into(), oid);
        }
        if let Some(stamp) = self.checked.remove(&key) {
            self.checked.insert(path.into(), stamp);
        }
    }
}

/// Something other than a folder is at `path`; a link to one counts.
fn is_file_or_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_dir())
}

/// Whether the folders list `path` below `dir` in exactly this spelling.
fn is_spelled(dir: &Path, path: &str) -> IonResult<bool> {
    let mut folder = dir.to_path_buf();
    for part in path.split('/') {
        let entries = fs::read_dir(&folder).map_err(|e| IonError::io(&folder, e))?;
        if !entries.flatten().any(|entry| entry.file_name() == *part) {
            return Ok(false);
        }
        folder.push(part);
    }
    Ok(true)
}

/// Leave out the split sets the repo lists only in part: installing one would
/// put shards of two versions together, or a set no engine can load. Returns
/// what the finished message says about them. An error when no weight is left,
/// and for a whole repo.
pub(super) fn leave_out_incomplete_sets(
    repo_id: &str,
    files: &mut Vec<PlannedFile>,
    whole_repo: bool,
) -> IonResult<Vec<String>> {
    let mut left_out = BTreeSet::new();
    let mut notes = Vec::new();
    let mut refusal = None;
    for unit in units(files) {
        let named = |i: &usize| {
            let name = files[*i].local.file_name()?.to_str()?;
            Some((name, split_shard(name)?))
        };
        let shards: Vec<_> = unit.iter().filter_map(named).collect();
        let Some(&(name, first)) = shards.first() else {
            continue;
        };
        let total = first.total;
        let listed = |index: &u32| shards.iter().any(|(_, shard)| shard.index == *index);
        let Some(missing) = (1..=total).find(|index| !listed(index)) else {
            continue;
        };
        notes.push(format!(
            "{name} is part of an incomplete set on Hugging Face, so ion did not download it."
        ));
        left_out.extend(unit.iter().map(|&i| files[i].repo_path));
        if refusal.is_some() {
            continue;
        }
        // The listed name with the missing number in place of its own.
        let (base, rest) = name.split_at(first.base.len() + 1);
        let digits = rest.find('-').unwrap_or_default();
        let missing_name = format!("{base}{missing:0digits$}{}", &rest[digits..]);
        let installed = unit.iter().any(|&i| files[i].local.is_file());
        let mut message = format!(
            "{repo_id} is missing {missing_name} (weight file {missing} of {total}) on Hugging Face."
        );
        if installed {
            message.push_str(" Your installed model is unchanged.");
        }
        message.push_str(" Try again later");
        message.push_str(if whole_repo {
            ", or enter a quant to download a complete set."
        } else {
            "."
        });
        refusal = Some(message);
    }
    let kept = |file: &PlannedFile| !left_out.contains(file.repo_path);
    let any_weight = files.iter().any(|f| kept(f) && is_weight(f.repo_path));
    match refusal {
        Some(message) if whole_repo || !any_weight => Err(IonError::upstream(message, true)),
        _ => {
            files.retain(kept);
            Ok(notes)
        }
    }
}

/// On a disk that ignores case, names that differ only in case are one file:
/// of two such small files the first is downloaded, and two weights are
/// refused. `folder` is where the files go, or the nearest folder there is.
pub(super) fn keep_names_apart(
    repo_id: &str,
    folder: &Path,
    files: &mut Vec<PlannedFile>,
) -> IonResult<()> {
    let mut first = BTreeMap::new();
    let mut again = BTreeMap::new();
    for file in files.iter() {
        let name = file.repo_path;
        let one = *first.entry(name.to_lowercase()).or_insert(name);
        if one != name {
            again.insert(name, one);
        }
    }
    if again.is_empty() || !ignores_case(folder)? {
        return Ok(());
    }
    if let Some((name, one)) = again.iter().find(|(name, _)| is_weight(name)) {
        return Err(IonError::validation(format!(
            "{repo_id} lists {one} and {name}, whose names differ only in upper and lower case. This disk cannot hold both. Choose a models folder on a disk that tells them apart, or another repository."
        )));
    }
    files.retain(|file| !again.contains_key(file.repo_path));
    Ok(())
}

/// Whether names in `folder` that differ only in case are one file. Found out
/// with an empty file that is gone again afterwards.
pub(super) fn ignores_case(folder: &Path) -> IonResult<bool> {
    let probe = folder.join(format!(".ion-case-{}", std::process::id()));
    fs::File::create(&probe).map_err(|e| IonError::io(&probe, e))?;
    let other = folder.join(format!(".ION-CASE-{}", std::process::id()));
    let one_file = fs::symlink_metadata(other).is_ok();
    fs::remove_file(&probe).map_err(|e| IonError::io(&probe, e))?;
    Ok(one_file)
}

/// What the finished message says about files ion kept aside in `dir`.
pub(super) fn kept_note(dir: &Path) -> Option<String> {
    let kept = switch::kept_files(dir);
    if kept.is_empty() {
        return None;
    }
    let name = |(path, _): &(PathBuf, u64)| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        name.to_string_lossy().into_owned()
    };
    let mut names = kept.iter().take(3).map(name).collect::<Vec<_>>().join(", ");
    if kept.len() > 3 {
        names += &format!(" and {} more", kept.len() - 3);
    }
    let bytes = kept.iter().map(|(_, size)| size).sum::<u64>() as f64;
    let size = match bytes {
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB", b / 1e6),
        b => format!("{:.0} KB", (b / 1e3).ceil()),
    };
    Some(format!(
        "ion kept files it could not confirm as its own download: {names} ({size}). They are in the model folder. The new version does not use them: copy any changes you need into the new files, or delete them."
    ))
}

/// Windows refuses to replace an open file with the error for one the user
/// may not change; asking to delete it names the reason.
fn why_not_replaced(path: &Path, e: io::Error) -> io::Error {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let delete = windows_sys::Win32::Storage::FileSystem::DELETE;
        let asked = fs::OpenOptions::new().access_mode(delete).open(path);
        asked.err().unwrap_or(e)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        e
    }
}

fn changed(name: &str) -> IonError {
    IonError::conflict(format!(
        "{name} changed after ion checked it. Start the download again."
    ))
}

fn mismatch(name: &str, digest: &Digest, actual: &str) -> IonError {
    let details = [("expected", digest.expected()), ("actual", actual)];
    IonError::upstream(
        format!(
            "{name} does not match what Hugging Face lists, so ion discarded it. Start the download again."
        ),
        true,
    )
    .with_details(details.map(|(key, hash)| (key.into(), hash.into())).into_iter().collect())
}

#[cfg(test)]
mod tests;
