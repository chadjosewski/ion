//! What deleting a model removes, decided file by file. Discovery lists
//! models; the plan here says which files around one may go. Home's preview
//! and the delete compute it the same way, and the delete applies it only
//! while its `id` still matches the one the user reviewed.

use serde::Serialize;
use sha1::{Digest, Sha1};
use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{
    is_downloading, is_ion_repo_dir, is_projector, is_weight, missing_model_or_io, model_file_name,
    resolve_inside, split_shard, with_suffix, Manifest, ModelEntry, CLEANUP_DEPTH, MANIFEST,
    MANIFEST_TMP, METADATA_MAX_BYTES, PRE_MANIFEST_METADATA,
};
use crate::error::is_file_in_use;
use crate::{IonError, IonResult};

/// What a delete of one model removes, offers and keeps. Paths are relative
/// to the models folder, '/'-separated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeletePlan {
    /// The model path the plan is for, as listed.
    pub model: String,
    /// Deleted: the weights (every shard of a split set) with their partial downloads, and metadata ion
    /// fetched whose content is proven unchanged.
    pub remove: Vec<PlanFile>,
    /// Metadata that came with the model but cannot be proven unchanged: kept unless the user ticks
    /// "Also remove". Empty when nothing qualifies.
    pub optional: Vec<PlanFile>,
    /// Everything else in the model's folder that stays (unknown files, edited files, other models' files).
    pub keep: Vec<PlanFile>,
    /// Changes whenever a listed path, size or modification time changes.
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanFile {
    pub path: String,
    pub bytes: u64,
}

/// The staging folders deletes create (`.ion-llm-delete-<pid>-<n>`).
const STAGING_PREFIX: &str = ".ion-llm-delete-";

/// A staging folder a delete creates, by name. Discovery and the plan never
/// look inside one; a folder left by a crash is kept as it is.
pub(crate) fn is_delete_staging(name: &str) -> bool {
    name.starts_with(STAGING_PREFIX)
}

/// What an MLX model folder may hold at its top level besides weights, by
/// exact name: offered with the delete, never removed without the user's tick
/// (no MLX download writes a manifest yet).
const MLX_METADATA: [&str; 17] = [
    "config.json",
    "generation_config.json",
    "model.safetensors.index.json",
    "tokenizer.json",
    "tokenizer_config.json",
    "tokenizer.model",
    "special_tokens_map.json",
    "added_tokens.json",
    "vocab.json",
    "merges.txt",
    "chat_template.json",
    "chat_template.jinja",
    "preprocessor_config.json",
    "processor_config.json",
    "README.md",
    "LICENSE",
    ".gitattributes",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Remove,
    Optional,
    Keep,
}

/// One listed path with what the plan's id covers.
struct Entry {
    section: Section,
    path: PathBuf,
    shown: String,
    bytes: u64,
    modified: u128,
}

/// What happens after the files are gone.
#[derive(Debug)]
enum After {
    /// A GGUF outside an ion download folder: nothing more.
    Nothing,
    /// A GGUF in the ion download folder `repo`: the folders the delete
    /// emptied go, and the manifest and the folder go once nothing else is
    /// left there, unless something in it could not be read (`tidy` false).
    Repo { repo: PathBuf, tidy: bool },
    /// An MLX folder: it goes once it is empty.
    Folder(PathBuf),
    /// A symlinked MLX folder: only the link goes.
    Link(PathBuf),
}

/// A plan with the paths it acts on.
pub(crate) struct Planned {
    pub plan: DeletePlan,
    remove: Vec<PathBuf>,
    optional: Vec<PathBuf>,
    /// The folder the staging folder is created in.
    staging_parent: PathBuf,
    after: After,
}

/// The plan for deleting `path`, which must be exactly one of the `listed`
/// models found under `models_dir`. A model a download is writing to is
/// refused.
pub(crate) fn plan(models_dir: &Path, path: &str, listed: &[ModelEntry]) -> IonResult<Planned> {
    if !listed.iter().any(|m| m.path == path) {
        return Err(IonError::not_found(format!(
            "{path} is not a model in the models folder. Refresh the model list and try again."
        )));
    }
    let (base, target) = resolve_inside(models_dir, Path::new(path))?;
    let meta = fs::symlink_metadata(&target).map_err(|e| missing_model_or_io(&target, e))?;
    let mut entries = Vec::new();
    let mut add = |section: Section, path: &Path, meta: Option<&fs::Metadata>| {
        entries.push(entry(&base, section, path, meta));
    };

    let (staging_parent, after) = if meta.is_symlink() && target.is_dir() {
        // A symlinked MLX folder loses only the link.
        add(Section::Remove, &target, Some(&meta));
        (base.clone(), After::Link(target.clone()))
    } else if meta.is_dir() {
        plan_folder(&target, &mut add)?;
        (target.clone(), After::Folder(target.clone()))
    } else {
        let files = model_files(&target)?;
        if let Some(busy) = files.iter().find(|f| is_downloading(f)) {
            return Err(IonError::conflict(format!(
                "{} is still downloading. Let the download finish, then delete the model.",
                busy.display()
            )));
        }
        for file in &files {
            add(
                Section::Remove,
                file,
                fs::symlink_metadata(file).ok().as_ref(),
            );
        }
        let parent = target.parent().unwrap_or(&base).to_path_buf();
        let after = match download_dir(&base, &target) {
            Some(repo) => {
                let tidy = plan_download_dir(&repo, &files, &mut add);
                After::Repo { repo, tidy }
            }
            None => After::Nothing,
        };
        (parent, after)
    };

    entries.sort_by(|a, b| (a.section, &a.shown).cmp(&(b.section, &b.shown)));
    let id = plan_id(path, &entries);
    let (mut remove, mut optional) = (Vec::new(), Vec::new());
    let mut plan = DeletePlan {
        model: path.to_string(),
        remove: Vec::new(),
        optional: Vec::new(),
        keep: Vec::new(),
        id,
    };
    for e in entries {
        let file = PlanFile {
            path: e.shown,
            bytes: e.bytes,
        };
        match e.section {
            Section::Remove => {
                remove.push(e.path);
                plan.remove.push(file);
            }
            Section::Optional => {
                optional.push(e.path);
                plan.optional.push(file);
            }
            Section::Keep => plan.keep.push(file),
        }
    }
    Ok(Planned {
        plan,
        remove,
        optional,
        staging_parent,
        after,
    })
}

/// Delete `path` as the plan the user reviewed (`plan_id`) says: refused when
/// the plan computed now differs. `include_optional` removes the offered
/// metadata too.
pub(crate) fn delete_listed_model(
    models_dir: &Path,
    path: &str,
    listed: &[ModelEntry],
    plan_id: &str,
    include_optional: bool,
) -> IonResult<()> {
    let planned = plan(models_dir, path, listed)?;
    if planned.plan.id != plan_id {
        return Err(IonError::conflict(
            "The model's files changed since you reviewed them. Review the delete again.".into(),
        ));
    }
    apply(&planned, include_optional, |from, to| fs::rename(from, to))
}

/// Remove what `planned` lists (and what it offers, with `include_optional`),
/// then the folders that leaves empty.
fn apply(
    planned: &Planned,
    include_optional: bool,
    rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> IonResult<()> {
    if let After::Link(link) = &planned.after {
        // remove_dir_all removes a symlink itself, never what it points to.
        return fs::remove_dir_all(link).map_err(|e| {
            if is_file_in_use(&e) {
                IonError::conflict(format!(
                    "{} is in use. Close the app using it before deleting the model.",
                    link.display()
                ))
            } else {
                missing_model_or_io(link, e)
            }
        });
    }
    let mut files = planned.remove.clone();
    if include_optional {
        files.extend(planned.optional.iter().cloned());
    }
    remove_all_or_nothing(&files, &planned.staging_parent, rename)?;
    match &planned.after {
        After::Repo { repo, tidy } => tidy_download_dir(repo, &files, *tidy),
        After::Folder(dir) => {
            // Succeeds only when the folder is empty.
            let _ = fs::remove_dir(dir);
        }
        After::Nothing | After::Link(_) => {}
    }
    Ok(())
}

fn entry(base: &Path, section: Section, path: &Path, meta: Option<&fs::Metadata>) -> Entry {
    let shown = repo_path(base, path).unwrap_or_else(|| path.to_string_lossy().into_owned());
    let bytes = meta.filter(|m| !m.is_dir()).map_or(0, |m| m.len());
    let modified = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Entry {
        section,
        path: path.to_path_buf(),
        shown,
        bytes,
        modified,
    }
}

/// A SHA-1 over the model and every listed path with its list, size and
/// modification time, in hex.
fn plan_id(model: &str, entries: &[Entry]) -> String {
    let mut hash = Sha1::new();
    hash.update(model.as_bytes());
    for e in entries {
        hash.update([0, e.section as u8]);
        hash.update(e.shown.as_bytes());
        hash.update([0]);
        hash.update(e.bytes.to_le_bytes());
        hash.update(e.modified.to_le_bytes());
    }
    hex(&hash.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The git blob id of the file at `path`: the SHA-1 of `blob <len>\0` and its
/// content, which is the oid Hugging Face lists for a file not stored in LFS.
fn git_blob_id(path: &Path) -> Option<String> {
    let content = fs::read(path).ok()?;
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", content.len()).as_bytes());
    hash.update(&content);
    Some(hex(&hash.finalize()))
}

/// An MLX model folder: its top-level weights and their partial downloads go,
/// the metadata in MLX_METADATA (at most METADATA_MAX_BYTES) is offered, and
/// everything else, every subfolder's content included, stays.
fn plan_folder(
    dir: &Path,
    add: &mut impl FnMut(Section, &Path, Option<&fs::Metadata>),
) -> IonResult<()> {
    for entry in fs::read_dir(dir).map_err(|e| missing_model_or_io(dir, e))? {
        let entry = entry.map_err(|e| IonError::io(dir, e))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| IonError::io(&path, e))?;
        let name = entry.file_name();
        let name = name.to_str();
        if meta.is_dir() && name.is_some_and(is_delete_staging) {
            add(Section::Keep, &path, Some(&meta));
        } else if meta.is_dir() {
            let mut walk = Walk::default();
            collect_leftovers(&path, CLEANUP_DEPTH, &mut walk);
            for (path, meta) in &walk.found {
                add(Section::Keep, path, meta.as_ref());
            }
        } else if name.is_some_and(is_weight) && (meta.is_file() || meta.is_symlink()) {
            if is_downloading(&path) {
                return Err(IonError::conflict(format!(
                    "{} is still downloading. Let the download finish, then delete the model.",
                    path.display()
                )));
            }
            add(Section::Remove, &path, Some(&meta));
        } else if meta.is_file()
            && meta.len() <= METADATA_MAX_BYTES
            && name.is_some_and(|n| MLX_METADATA.contains(&n))
        {
            add(Section::Optional, &path, Some(&meta));
        } else {
            add(Section::Keep, &path, Some(&meta));
        }
    }
    Ok(())
}

/// The ion download folder (`owner__name` directly under the models dir)
/// `target` sits in, if any.
fn download_dir(base: &Path, target: &Path) -> Option<PathBuf> {
    let rel = target.strip_prefix(base).ok()?;
    let Some(Component::Normal(top)) = rel.components().next() else {
        return None;
    };
    let repo = base.join(top);
    (repo != target
        && top.to_str().is_some_and(is_ion_repo_dir)
        && fs::symlink_metadata(&repo).is_ok_and(|m| m.is_dir()))
    .then_some(repo)
}

/// List everything in the ion download folder `repo` besides the model's own
/// `files` and the manifest: metadata `Leftovers` allows is removed or
/// offered, the rest stays. While another model's weight or partial
/// download, or a file being downloaded, is there, all of it stays. Returns
/// false, keeping all of it, when anything there cannot be read.
fn plan_download_dir(
    repo: &Path,
    files: &[PathBuf],
    add: &mut impl FnMut(Section, &Path, Option<&fs::Metadata>),
) -> bool {
    let own: BTreeSet<&PathBuf> = files.iter().collect();
    let rule = Leftovers::for_folder(repo);
    let mut walk = Walk::default();
    collect_leftovers(repo, CLEANUP_DEPTH, &mut walk);
    let mut others = false;
    let mut candidates = Vec::new();
    for (path, meta) in &walk.found {
        if own.contains(path) {
            continue;
        }
        let Some(meta) = meta else {
            add(Section::Keep, path, None);
            continue;
        };
        let manifest = path.parent() == Some(repo)
            && path
                .file_name()
                .is_some_and(|n| n == MANIFEST || n == MANIFEST_TMP);
        if meta.is_file() && manifest {
            continue;
        }
        let weight = repo_path(repo, path).is_none_or(|rel| is_weight(&rel));
        if weight || is_downloading(path) {
            others = true;
            add(Section::Keep, path, Some(meta));
            continue;
        }
        match rule.section(repo, path, meta) {
            Section::Keep => add(Section::Keep, path, Some(meta)),
            section => candidates.push((section, path, meta)),
        }
    }
    let tidy = walk.complete;
    for (section, path, meta) in candidates {
        let section = if tidy && !others {
            section
        } else {
            Section::Keep
        };
        add(section, path, Some(meta));
    }
    tidy
}

/// The files of the GGUF model at `target` (its file or its `.part`): the
/// file and its partial download, or every shard of its split set in the
/// same folder (same base name and shard count), finished or partial, in
/// shard order. A vision projector's partial download is listed on its own
/// and is only itself: a finished projector beside it is no model entry and
/// stays. Only files that exist are named.
fn model_files(target: &Path) -> IonResult<Vec<PathBuf>> {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name().and_then(|n| n.to_str()))
    else {
        return Ok(vec![target.to_path_buf()]);
    };
    let (model, partial) = model_file_name(name);
    if partial && is_projector(model) {
        return Ok(vec![target.to_path_buf()]);
    }
    let Some(shard) = split_shard(model) else {
        let file = dir.join(model);
        let part = with_suffix(&file, ".part");
        let mut files = Vec::new();
        for path in [file, part] {
            match fs::symlink_metadata(&path) {
                Ok(_) => files.push(path),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(IonError::io(&path, e)),
            }
        }
        return Ok(files);
    };
    let mut shards = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| IonError::io(dir, e))? {
        let entry = entry.map_err(|e| IonError::io(dir, e))?;
        let name = entry.file_name();
        let Some((other, partial)) = name.to_str().map(model_file_name) else {
            continue;
        };
        let index = split_shard(other)
            .filter(|s| s.base == shard.base && s.total == shard.total)
            .map(|s| s.index);
        if let Some(index) = index {
            let path = entry.path();
            if !entry
                .file_type()
                .map_err(|e| IonError::io(&path, e))?
                .is_dir()
            {
                shards.push((index, partial, path));
            }
        }
    }
    shards.sort();
    Ok(shards.into_iter().map(|(_, _, path)| path).collect())
}

/// A new staging folder in `parent`: `fs::create_dir` fails when the name
/// exists, so the folder is this delete's alone.
fn create_staging(parent: &Path) -> io::Result<PathBuf> {
    let pid = std::process::id();
    for n in 0..1000u32 {
        let dir = parent.join(format!("{STAGING_PREFIX}{pid}-{n}"));
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every staging folder name is taken",
    ))
}

/// Remove every file in `files` or none of them. They are first moved into a
/// new staging folder in `parent`, as `0`, `1`, …, which needs the same folder
/// permissions as removing them; as the folder is new, no move replaces a
/// file. If a move fails, the files already staged go back where their
/// original path is still free, and any that cannot are reported for manual
/// recovery.
fn remove_all_or_nothing(
    files: &[PathBuf],
    parent: &Path,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> IonResult<()> {
    if files.is_empty() {
        return Ok(());
    }
    let staging = create_staging(parent).map_err(|e| {
        if is_file_in_use(&e) {
            IonError::conflict(format!(
                "{} is in use. Nothing was deleted. Close the app using it and retry.",
                parent.display()
            ))
        } else {
            IonError::internal(format!(
                "Could not prepare the delete in {}: {e}. Nothing was deleted. Check the folder and retry.",
                parent.display()
            ))
        }
    })?;
    // One race remains: another process could write a file into the new
    // staging folder between its creation and a move, and the move would
    // replace that file.
    let mut staged: Vec<(&PathBuf, PathBuf)> = Vec::new();
    for (n, file) in files.iter().enumerate() {
        let tmp = staging.join(n.to_string());
        if let Err(e) = rename(file, &tmp) {
            let mut stuck = Vec::new();
            for (orig, tmp) in staged.iter().rev() {
                let free = matches!(fs::symlink_metadata(orig), Err(e) if e.kind() == io::ErrorKind::NotFound);
                let back = if free {
                    rename(tmp, orig).err().map(|e| e.to_string())
                } else {
                    Some("its original path is taken".to_string())
                };
                if let Some(why) = back {
                    stuck.push(format!("{} to {} ({why})", tmp.display(), orig.display()));
                }
            }
            if !stuck.is_empty() {
                return Err(IonError::internal(format!(
                    "Could not delete {}: {e}. Restore these staged files before deleting the model again: {}.",
                    file.display(), stuck.join(", ")
                )));
            }
            let _ = fs::remove_dir(&staging);
            return Err(if is_file_in_use(&e) {
                IonError::conflict(format!(
                    "{} is in use. Nothing was deleted. Close the app using it and retry.",
                    file.display()
                ))
            } else if e.kind() == io::ErrorKind::NotFound {
                missing_model_or_io(file, e)
            } else {
                IonError::internal(format!(
                    "Could not delete {}: {e}. Nothing was deleted. Check the folder and retry.",
                    file.display()
                ))
            });
        }
        staged.push((file, tmp));
    }

    let mut failed = Vec::new();
    for (orig, tmp) in &staged {
        if let Err(e) = fs::remove_file(tmp) {
            failed.push(format!("{} (was {}: {e})", tmp.display(), orig.display()));
        }
    }
    if !failed.is_empty() {
        return Err(IonError::internal(format!(
            "Deleted {} of {} files, but could not remove {}. Check access and remove the remaining files.",
            files.len() - failed.len(),
            files.len(),
            failed.join(", ")
        )));
    }
    let _ = fs::remove_dir(&staging);
    Ok(())
}

/// What an ion download folder's metadata becomes when its model goes.
#[derive(Debug)]
enum Leftovers {
    /// The files its manifest lists, by exact repo path, weights and their
    /// `.part`s excepted: removed when their content is what ion fetched.
    Listed(Manifest),
    /// No manifest (a download from before them): the files named exactly
    /// as in PRE_MANIFEST_METADATA, offered.
    PreManifest,
    /// The manifest cannot be read: nothing.
    Nothing,
}

impl Leftovers {
    fn for_folder(repo_dir: &Path) -> Self {
        match Manifest::load(repo_dir) {
            Ok(Some(manifest)) => Leftovers::Listed(manifest),
            Ok(None) => Leftovers::PreManifest,
            Err(_) => Leftovers::Nothing,
        }
    }

    /// Where the file at `path` in `repo_dir` goes: removed when its git blob
    /// id is the one the manifest recorded, offered when it has a name ion
    /// fetched before manifests, kept otherwise. Never a weight, nor a file
    /// over METADATA_MAX_BYTES.
    fn section(&self, repo_dir: &Path, path: &Path, meta: &fs::Metadata) -> Section {
        let Some(rel) = repo_path(repo_dir, path) else {
            return Section::Keep;
        };
        if !meta.is_file() || is_weight(&rel) || meta.len() > METADATA_MAX_BYTES {
            return Section::Keep;
        }
        match self {
            Leftovers::Listed(manifest) => match manifest.files.get(&rel) {
                Some(oid) if git_blob_id(path).as_ref() == Some(oid) => Section::Remove,
                _ => Section::Keep,
            },
            Leftovers::PreManifest if PRE_MANIFEST_METADATA.contains(&rel.as_str()) => {
                Section::Optional
            }
            _ => Section::Keep,
        }
    }
}

/// `path` below `repo_dir` as a repo path ("Q4_K_M/x.gguf").
fn repo_path(repo_dir: &Path, path: &Path) -> Option<String> {
    let parts = path
        .strip_prefix(repo_dir)
        .ok()?
        .components()
        .map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(parts.join("/"))
}

/// After a GGUF delete in the ion download folder `repo`: the folders the
/// `removed` files sat in go when they are empty, deepest first, never
/// recursively. Then, when `tidy` and nothing but the manifest is left, the
/// manifest goes, and the folder.
fn tidy_download_dir(repo: &Path, removed: &[PathBuf], tidy: bool) {
    let mut dirs = BTreeSet::new();
    for file in removed {
        let mut dir = file.parent();
        while let Some(d) = dir.filter(|d| *d != repo && d.starts_with(repo)) {
            dirs.insert(d.to_path_buf());
            dir = d.parent();
        }
    }
    let mut dirs: Vec<PathBuf> = dirs.into_iter().collect();
    dirs.sort_by_key(|d| Reverse(d.components().count()));
    for dir in &dirs {
        // Succeeds only when the folder is empty.
        let _ = fs::remove_dir(dir);
    }
    if !tidy {
        return;
    }
    let Ok(entries) = fs::read_dir(repo) else {
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return;
        };
        let name = entry.file_name();
        let own = name == MANIFEST || name == MANIFEST_TMP;
        if !own || !entry.file_type().is_ok_and(|t| t.is_file()) {
            return;
        }
    }
    for own in [MANIFEST_TMP, MANIFEST] {
        match fs::remove_file(repo.join(own)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return,
            _ => {}
        }
    }
    let _ = fs::remove_dir(repo);
}

/// What a walk below a folder found.
struct Walk {
    /// Files, links and other entries with their metadata (None when it
    /// cannot be read), and the folders that are not walked: too deep, unreadable
    /// or a staging folder.
    found: Vec<(PathBuf, Option<fs::Metadata>)>,
    /// False when something could not be read or lay too deep.
    complete: bool,
}

impl Default for Walk {
    fn default() -> Self {
        Self {
            found: Vec::new(),
            complete: true,
        }
    }
}

/// Walk `dir` at most `depth` folders down, never following a symlink.
fn collect_leftovers(dir: &Path, depth: u32, walk: &mut Walk) {
    let Ok(entries) = fs::read_dir(dir) else {
        walk.complete = false;
        walk.found.push((dir.to_path_buf(), None));
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            walk.complete = false;
            continue;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            walk.complete = false;
            walk.found.push((path, None));
            continue;
        };
        // A staging folder is listed as it is, never walked.
        let staging = entry.file_name().to_str().is_some_and(is_delete_staging);
        if meta.is_dir() && !staging && depth > 0 {
            collect_leftovers(&path, depth - 1, walk);
        } else {
            walk.complete &= !meta.is_dir() || staging;
            walk.found.push((path, Some(meta)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::{write_file, TempDir};
    use crate::commands::models::{is_mlx_model_dir, LocalModel};

    /// A manifest listing `paths` in `repo` with the git blob id of what each
    /// holds now, as a download records it.
    fn fetched(repo: &Path, paths: &[&str]) -> Manifest {
        Manifest {
            files: paths
                .iter()
                .map(|p| (p.to_string(), git_blob_id(&repo.join(p)).unwrap()))
                .collect(),
        }
    }

    /// The model at `path` as discovery lists it, on every platform.
    fn one(path: &Path) -> (String, Vec<ModelEntry>) {
        let path = path.to_string_lossy().into_owned();
        let entry = ModelEntry::ready(LocalModel {
            name: "m".into(),
            path: path.clone(),
            size_bytes: 1,
        });
        (path, vec![entry])
    }

    fn reviewed(models: &Path, path: &Path) -> DeletePlan {
        let (path, listed) = one(path);
        plan(models, &path, &listed).unwrap().plan
    }

    /// Review the plan for `path`, then delete with its id.
    fn delete_one(models: &Path, path: &Path, include_optional: bool) -> IonResult<DeletePlan> {
        let (path, listed) = one(path);
        let reviewed = plan(models, &path, &listed)?.plan;
        delete_listed_model(models, &path, &listed, &reviewed.id, include_optional)?;
        Ok(reviewed)
    }

    fn names(files: &[PlanFile]) -> Vec<&str> {
        files.iter().map(|f| f.path.as_str()).collect()
    }

    /// The staging folders in `dir`.
    fn staging_dirs(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(is_delete_staging))
            .map(|e| e.path())
            .collect()
    }

    /// Pinned to `git hash-object` on the same bytes.
    #[test]
    fn git_blob_ids_are_what_git_computes() {
        let dir = TempDir::new("blob");
        let file = dir.path().join("f");
        for (content, id) in [
            (&b""[..], "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"),
            (b"hello\n", "ce013625030ba8dba906f756967f9e9ca394464a"),
            (b"MIT\n", "a22a2da24d1ceeef3d0c2f1f4f68923f55b8d4cc"),
        ] {
            fs::write(&file, content).unwrap();
            assert_eq!(git_blob_id(&file).as_deref(), Some(id));
        }
    }

    /// A folder with a config.json and the user's notes is no MLX model. A
    /// model folder loses its weights, offers its metadata and keeps the
    /// rest, and stays while anything is left in it.
    #[test]
    fn an_mlx_folder_keeps_what_is_not_the_model() {
        let dir = TempDir::new("mlx-notes");
        let models = dir.path().join("models");
        let project = models.join("notes-project");
        fs::create_dir_all(project.join("notes")).unwrap();
        fs::write(project.join("config.json"), b"{}").unwrap();
        fs::write(project.join("notes/working.md"), b"my notes").unwrap();
        assert!(!is_mlx_model_dir(&project));
        // A partial download is no finished weight either.
        write_file(&project.join("model.safetensors.part"), 4);
        assert!(!is_mlx_model_dir(&project));

        let model = models.join("Qwen3-4B-4bit");
        fs::create_dir_all(model.join("notes")).unwrap();
        fs::write(model.join("config.json"), b"{}").unwrap();
        write_file(&model.join("model.safetensors"), 8);
        fs::write(model.join("notes/working.md"), b"my notes").unwrap();
        assert!(is_mlx_model_dir(&model));
        #[cfg(target_os = "macos")]
        {
            use crate::engine::{ActiveEngine, InferenceEngine};
            let found = ActiveEngine::discover_models(&models).unwrap();
            let found: Vec<&str> = found.iter().map(|m| m.name.as_str()).collect();
            assert_eq!(found, ["Qwen3-4B-4bit"]);
        }

        let plan = reviewed(&models, &model);
        assert_eq!(names(&plan.remove), ["Qwen3-4B-4bit/model.safetensors"]);
        assert_eq!(names(&plan.optional), ["Qwen3-4B-4bit/config.json"]);
        assert_eq!(names(&plan.keep), ["Qwen3-4B-4bit/notes/working.md"]);
        delete_one(&models, &model, false).unwrap();
        assert!(!model.join("model.safetensors").exists());
        assert!(model.join("config.json").exists());
        assert_eq!(
            fs::read(model.join("notes/working.md")).unwrap(),
            b"my notes"
        );
        assert!(staging_dirs(&model).is_empty());
    }

    #[test]
    fn an_mlx_folder_goes_once_empty() {
        let dir = TempDir::new("mlx-empty");
        let models = dir.path().join("models");
        let model = models.join("m");
        fs::create_dir_all(&model).unwrap();
        fs::write(model.join("config.json"), b"{}").unwrap();
        fs::write(model.join("tokenizer.json"), b"{}").unwrap();
        write_file(&model.join("model-00001-of-00002.safetensors"), 8);
        write_file(&model.join("model-00002-of-00002.safetensors.part"), 4);
        let plan = delete_one(&models, &model, true).unwrap();
        assert_eq!(names(&plan.remove).len(), 2);
        assert_eq!(names(&plan.optional), ["m/config.json", "m/tokenizer.json"]);
        assert!(!model.exists());
        assert!(models.exists());
    }

    #[test]
    fn an_edited_readme_stays_and_unchanged_metadata_goes() {
        let dir = TempDir::new("edited");
        let models = dir.path().join("models");
        let repo = models.join("o__r");
        write_file(&repo.join("x.gguf"), 8);
        fs::write(repo.join("README.md"), b"# Model card\n").unwrap();
        fs::write(repo.join("LICENSE"), b"MIT\n").unwrap();
        let mut manifest = fetched(&repo, &["README.md", "LICENSE"]);
        manifest
            .files
            .insert("x.gguf".into(), "lfs-pointer-oid".into());
        manifest.save(&repo).unwrap();
        fs::write(repo.join("README.md"), b"# Model card\nMy settings.\n").unwrap();

        let plan = reviewed(&models, &repo.join("x.gguf"));
        assert_eq!(names(&plan.remove), ["o__r/LICENSE", "o__r/x.gguf"]);
        assert!(plan.optional.is_empty());
        assert_eq!(names(&plan.keep), ["o__r/README.md"]);
        delete_one(&models, &repo.join("x.gguf"), true).unwrap();
        assert_eq!(
            fs::read(repo.join("README.md")).unwrap(),
            b"# Model card\nMy settings.\n"
        );
        assert!(!repo.join("LICENSE").exists());
        assert!(!repo.join("x.gguf").exists());
        assert!(
            repo.join(MANIFEST).exists(),
            "the folder stays, with its manifest"
        );
    }

    #[test]
    fn metadata_from_before_manifests_goes_only_when_ticked() {
        let dir = TempDir::new("premanifest");
        let models = dir.path().join("models");
        let repo = models.join("o__r");
        write_file(&repo.join("x.gguf"), 8);
        fs::write(repo.join("README.md"), b"# Model card\n").unwrap();
        let plan = delete_one(&models, &repo.join("x.gguf"), false).unwrap();
        assert_eq!(names(&plan.remove), ["o__r/x.gguf"]);
        assert_eq!(names(&plan.optional), ["o__r/README.md"]);
        assert!(plan.keep.is_empty());
        assert_eq!(fs::read(repo.join("README.md")).unwrap(), b"# Model card\n");

        write_file(&repo.join("x.gguf"), 8);
        delete_one(&models, &repo.join("x.gguf"), true).unwrap();
        assert!(!repo.exists());
        assert!(models.exists());
    }

    #[test]
    fn a_file_with_an_old_staging_name_survives() {
        let dir = TempDir::new("oldstaging");
        let models = dir.path().join("models");
        write_file(&models.join("x.gguf"), 8);
        fs::write(models.join("x.gguf.ion-llm-delete"), b"keep me").unwrap();
        delete_one(&models, &models.join("x.gguf"), true).unwrap();
        assert!(!models.join("x.gguf").exists());
        assert_eq!(
            fs::read(models.join("x.gguf.ion-llm-delete")).unwrap(),
            b"keep me"
        );
        assert!(staging_dirs(&models).is_empty());

        // In an ion download folder it is an unknown file, kept.
        let repo = models.join("o__r");
        write_file(&repo.join("x.gguf"), 8);
        fs::write(repo.join("x.gguf.ion-llm-delete"), b"keep me").unwrap();
        let plan = delete_one(&models, &repo.join("x.gguf"), true).unwrap();
        assert_eq!(names(&plan.keep), ["o__r/x.gguf.ion-llm-delete"]);
        assert_eq!(
            fs::read(repo.join("x.gguf.ion-llm-delete")).unwrap(),
            b"keep me"
        );
    }

    #[test]
    fn a_failed_second_move_puts_every_file_back() {
        let dir = TempDir::new("secondmove");
        let (a, b) = (dir.path().join("a.gguf"), dir.path().join("b.gguf"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let error = remove_all_or_nothing(&[a.clone(), b.clone()], dir.path(), |from, to| {
            if from == b {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fixture denied",
                ));
            }
            fs::rename(from, to)
        })
        .unwrap_err();
        assert!(
            error.detail().contains("Nothing was deleted"),
            "{}",
            error.detail()
        );
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(staging_dirs(dir.path()).is_empty());
    }

    #[test]
    fn a_staged_file_never_replaces_one_that_took_its_place() {
        let dir = TempDir::new("taken");
        let (a, b) = (dir.path().join("a.gguf"), dir.path().join("b.gguf"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let error = remove_all_or_nothing(&[a.clone(), b.clone()], dir.path(), |from, to| {
            if from == b {
                fs::write(&a, b"new").unwrap();
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fixture denied",
                ));
            }
            fs::rename(from, to)
        })
        .unwrap_err();
        let message = error.detail();
        assert!(message.contains("Restore these staged files"), "{message}");
        assert!(message.contains("original path is taken"), "{message}");
        assert_eq!(fs::read(&a).unwrap(), b"new");
        let staging = staging_dirs(dir.path());
        assert_eq!(staging.len(), 1);
        assert_eq!(fs::read(staging[0].join("0")).unwrap(), b"a");
    }

    #[test]
    fn fr10_incomplete_model_deletion_rollback_requires_recovery() {
        let dir = TempDir::new("delete-incomplete-rollback");
        let first = dir.path().join("first.gguf");
        let busy = dir.path().join("busy.gguf");
        write_file(&first, 1);
        write_file(&busy, 1);
        let error =
            remove_all_or_nothing(&[first.clone(), busy.clone()], dir.path(), |from, to| {
                if from == busy {
                    return Err(io::Error::new(
                        io::ErrorKind::ResourceBusy,
                        "fixture sharing violation",
                    ));
                }
                // The move back out of the staging folder.
                if from.parent() != Some(dir.path()) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "fixture rollback access denied",
                    ));
                }
                fs::rename(from, to)
            })
            .unwrap_err();

        let staging = staging_dirs(dir.path());
        assert_eq!(staging.len(), 1);
        let staged = staging[0].join("0");
        assert!(staged.is_file());
        assert!(!first.exists());
        assert!(busy.is_file());
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "internal", "{payload}");
        assert_eq!(payload["error"]["retryable"], false, "{payload}");
        let message = error.detail();
        assert!(message.contains(&*staged.to_string_lossy()), "{message}");
        assert!(message.contains("fixture sharing violation"), "{message}");
    }

    #[test]
    fn a_plan_that_changed_since_review_deletes_nothing() {
        let dir = TempDir::new("changed");
        let models = dir.path().join("models");
        let repo = models.join("o__r");
        write_file(&repo.join("x.gguf"), 8);
        fs::write(repo.join("README.md"), b"# Model card\n").unwrap();
        let (path, listed) = one(&repo.join("x.gguf"));
        let before = plan(&models, &path, &listed).unwrap().plan;
        fs::write(repo.join("notes.txt"), b"added").unwrap();
        let error = delete_listed_model(&models, &path, &listed, &before.id, true).unwrap_err();
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "conflict", "{payload}");
        assert_eq!(
            error.detail(),
            "The model's files changed since you reviewed them. Review the delete again."
        );
        assert!(repo.join("x.gguf").exists());
        assert_eq!(fs::read(repo.join("README.md")).unwrap(), b"# Model card\n");
        assert!(repo.join("notes.txt").exists());
        assert!(staging_dirs(&repo).is_empty());

        // A changed size changes it too; an unchanged folder keeps it.
        let now = plan(&models, &path, &listed).unwrap().plan;
        assert_ne!(now.id, before.id);
        assert_eq!(plan(&models, &path, &listed).unwrap().plan.id, now.id);
        fs::write(repo.join("README.md"), b"# Model card, edited\n").unwrap();
        assert_ne!(plan(&models, &path, &listed).unwrap().plan.id, now.id);
    }

    /// `plan_download_dir` on everything in `repo` besides `files`: the repo
    /// paths it removes, offers and keeps, and whether it may tidy.
    fn sorted(repo: &Path, files: &[PathBuf]) -> (Vec<String>, Vec<String>, Vec<String>, bool) {
        let (mut remove, mut optional, mut keep) = (Vec::new(), Vec::new(), Vec::new());
        let tidy = plan_download_dir(
            repo,
            files,
            &mut |section: Section, path: &Path, _: Option<&fs::Metadata>| {
                let rel = repo_path(repo, path).unwrap();
                match section {
                    Section::Remove => remove.push(rel),
                    Section::Optional => optional.push(rel),
                    Section::Keep => keep.push(rel),
                }
            },
        );
        remove.sort();
        optional.sort();
        keep.sort();
        (remove, optional, keep, tidy)
    }

    #[test]
    fn leftover_rules_for_tidying() {
        let dir = TempDir::new("leftovers");
        let repo = dir.path().join("o__r");
        write_file(&repo.join("README.md"), 100);
        write_file(&repo.join("Q4_K_M/params"), 10);
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let none: &[&str] = &[];
        // Without a manifest only top-level names are offered: Q4_K_M/params stays.
        assert_eq!(
            sorted(&repo, &[]),
            (s(none), s(&["README.md"]), s(&["Q4_K_M/params"]), true)
        );
        // An unreadable manifest keeps it all.
        fs::write(repo.join(MANIFEST), "{").unwrap();
        assert_eq!(
            sorted(&repo, &[]),
            (s(none), s(none), s(&["Q4_K_M/params", "README.md"]), true)
        );
        // With a manifest, the files it lists with the content ion fetched go.
        fetched(&repo, &["README.md", "Q4_K_M/params"])
            .save(&repo)
            .unwrap();
        let both = (s(&["Q4_K_M/params", "README.md"]), s(none), s(none), true);
        assert_eq!(sorted(&repo, &[]), both);
        fetched(&repo, &["README.md"]).save(&repo).unwrap();
        assert_eq!(
            sorted(&repo, &[]),
            (s(&["README.md"]), s(none), s(&["Q4_K_M/params"]), true)
        );
        // Another model's partial download keeps it all, weights never go.
        write_file(&repo.join("x.gguf.part"), 1);
        let mut with_weight = fetched(&repo, &["README.md", "Q4_K_M/params", "x.gguf.part"]);
        with_weight.save(&repo).unwrap();
        assert_eq!(
            sorted(&repo, &[]),
            (
                s(none),
                s(none),
                s(&["Q4_K_M/params", "README.md", "x.gguf.part"]),
                true
            )
        );
        // The model's own files are the caller's.
        assert_eq!(sorted(&repo, &[repo.join("x.gguf.part")]), both);
        fs::remove_file(repo.join("x.gguf.part")).unwrap();
        with_weight.files.remove("x.gguf.part");
        with_weight.save(&repo).unwrap();
        // ion's own manifest files are never listed.
        write_file(&repo.join(MANIFEST_TMP), 2);
        assert_eq!(sorted(&repo, &[]), both);
        // Too deep counts as "keep", even for a file the manifest lists.
        write_file(&repo.join("a/b/c/d/e/f.md"), 1);
        fetched(&repo, &["README.md", "Q4_K_M/params", "a/b/c/d/e/f.md"])
            .save(&repo)
            .unwrap();
        assert_eq!(
            sorted(&repo, &[]),
            (
                s(none),
                s(none),
                s(&["Q4_K_M/params", "README.md", "a/b/c/d/e"]),
                false
            )
        );
    }

    #[test]
    fn a_folder_from_before_manifests_offers_exact_names_only() {
        let dir = TempDir::new("premanifest-names");
        let repo = dir.path().join("o__r");
        let section = |path: &Path| {
            let meta = fs::symlink_metadata(path).unwrap();
            Leftovers::PreManifest.section(&repo, path, &meta)
        };
        for name in PRE_MANIFEST_METADATA {
            let path = repo.join(name);
            write_file(&path, 100);
            assert_eq!(section(&path), Section::Optional, "{name}");
            fs::remove_file(&path).unwrap();
        }
        for name in [
            "README-notes.txt",
            "README.md.bak",
            "readme.md",
            "README",
            "LICENSE.mine",
            "LICENSE.txt",
            "LICENSES",
            "Qwen2.5-Coder-14B-Instruct.imatrix",
            "imatrix_unsloth.dat",
            "configs.json",
            "README.md.part",
            "Q4_K_M/README.md",
            "my-notes.txt",
            "tokenizer.json",
        ] {
            let path = repo.join(name);
            write_file(&path, 100);
            assert_eq!(section(&path), Section::Keep, "{name}");
            fs::remove_file(&path).unwrap();
        }
        let big = repo.join("README.md");
        fs::File::create(&big)
            .unwrap()
            .set_len(METADATA_MAX_BYTES + 1)
            .unwrap();
        assert_eq!(section(&big), Section::Keep);
        // Outside the folder nothing is a leftover of it.
        let outside = dir.path().join("README.md");
        write_file(&outside, 1);
        assert_eq!(section(&outside), Section::Keep);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_mlx_folder_loses_only_its_link() {
        let dir = TempDir::new("mlxlink");
        let models = dir.path().join("models");
        let real = dir.path().join("elsewhere/m");
        write_file(&real.join("model.safetensors"), 4);
        fs::write(real.join("config.json"), b"{}").unwrap();
        fs::create_dir_all(&models).unwrap();
        std::os::unix::fs::symlink(&real, models.join("m")).unwrap();
        let plan = delete_one(&models, &models.join("m"), true).unwrap();
        assert_eq!(names(&plan.remove), ["m"]);
        assert!(plan.optional.is_empty() && plan.keep.is_empty());
        assert!(fs::symlink_metadata(models.join("m")).is_err());
        assert!(real.join("model.safetensors").exists());
        assert!(real.join("config.json").exists());
    }

    /// GGUF deletes run discovery for real, so they need the llama.cpp engine.
    #[cfg(not(target_os = "macos"))]
    mod gguf_delete {
        use super::*;
        use crate::commands::models::Writing;
        use crate::engine::{ActiveEngine, InferenceEngine};

        /// A manifest listing `paths` with oids no file here has (an LFS
        /// file's, or another version's).
        fn listing(paths: &[&str]) -> Manifest {
            Manifest {
                files: paths
                    .iter()
                    .map(|p| (p.to_string(), format!("oid-of-{p}")))
                    .collect(),
            }
        }

        /// The path string discovery listed for `path` (paths built here may
        /// use other separators on Windows), and the list.
        fn as_listed(models: &Path, path: &Path) -> IonResult<(String, Vec<ModelEntry>)> {
            let listed = ActiveEngine::discover_all(models)?;
            let as_listed = listed
                .iter()
                .find(|m| Path::new(&m.path) == path)
                .map_or_else(|| path.to_string_lossy().into_owned(), |m| m.path.clone());
            Ok((as_listed, listed))
        }

        /// Delete as Home's model list does: review the plan, then delete with
        /// its id, the offered metadata too with `include_optional`.
        fn delete_with(
            models: &Path,
            path: &Path,
            include_optional: bool,
        ) -> IonResult<DeletePlan> {
            let (path, listed) = as_listed(models, path)?;
            let reviewed = plan(models, &path, &listed)?.plan;
            delete_listed_model(models, &path, &listed, &reviewed.id, include_optional)?;
            Ok(reviewed)
        }

        fn delete(models: &Path, path: &Path) -> IonResult<()> {
            delete_with(models, path, false).map(|_| ())
        }

        #[test]
        fn deleting_a_gguf_keeps_other_files_in_a_foreign_folder() {
            let dir = TempDir::new("foreign");
            let models = dir.path().join("models");
            let flux = models.join("flux");
            write_file(&flux.join("flux1-dev-Q8_0.gguf"), 4);
            write_file(&flux.join("ae.safetensors"), 4);
            write_file(&flux.join("notes.txt"), 4);
            delete(&models, &flux.join("flux1-dev-Q8_0.gguf")).unwrap();
            assert!(!flux.join("flux1-dev-Q8_0.gguf").exists());
            assert!(flux.join("ae.safetensors").exists());
            assert!(flux.join("notes.txt").exists());
        }

        #[test]
        fn ion_folder_goes_once_only_metadata_is_left() {
            let dir = TempDir::new("tidy");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__Qwen3-30B-A3B-GGUF");
            for name in PRE_MANIFEST_METADATA {
                write_file(&repo.join(name), 10);
            }
            write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
            write_file(&repo.join("Qwen3-30B-A3B-Q8_0.gguf"), 8);
            // An imatrix file is no metadata name ion knows: it keeps the folder.
            write_file(&repo.join("Qwen3-30B-A3B.imatrix"), 10);
            delete(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
            delete(&models, &repo.join("Qwen3-30B-A3B-Q8_0.gguf")).unwrap();
            assert!(repo.join("Qwen3-30B-A3B.imatrix").exists());
            assert!(repo.join("README.md").exists());

            fs::remove_file(repo.join("Qwen3-30B-A3B.imatrix")).unwrap();
            // Without a manifest the metadata is only offered: unticked, it stays.
            write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
            delete(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
            assert!(repo.join("README.md").exists());
            write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
            let reviewed =
                delete_with(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), true).unwrap();
            assert_eq!(reviewed.optional.len(), PRE_MANIFEST_METADATA.len());
            assert!(!repo.exists());
            assert!(models.exists());
        }

        /// Names that only start like Hugging Face metadata are the user's,
        /// with a manifest and without one.
        #[test]
        fn files_named_like_metadata_survive_the_tidy() {
            for manifest in [false, true] {
                let dir = TempDir::new("lookalike");
                let models = dir.path().join("models");
                let repo = models.join("unsloth__Qwen3-30B-A3B-GGUF");
                write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 8);
                write_file(&repo.join("README.md"), 10);
                write_file(&repo.join("LICENSE"), 10);
                write_file(&repo.join("README-notes.txt"), 10);
                write_file(&repo.join("LICENSE.mine"), 10);
                if manifest {
                    listing(&["Qwen3-30B-A3B-Q4_K_M.gguf", "README.md", "LICENSE"])
                        .save(&repo)
                        .unwrap();
                }
                delete(&models, &repo.join("Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
                assert!(!repo.join("Qwen3-30B-A3B-Q4_K_M.gguf").exists());
                for f in ["README-notes.txt", "LICENSE.mine", "README.md", "LICENSE"] {
                    assert!(repo.join(f).exists(), "{f}, manifest: {manifest}");
                }
            }
        }

        #[test]
        fn ion_folder_stays_while_it_holds_other_data() {
            let dir = TempDir::new("keep");
            let models = dir.path().join("models");
            let repo = models.join("bartowski__Llama-3.3-70B-Instruct-GGUF");
            write_file(&repo.join("README.md"), 10);
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf"), 8);
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf"), 8);
            let big = repo.join("tokenizer.json");
            fs::File::create(&big)
                .unwrap()
                .set_len(METADATA_MAX_BYTES + 1)
                .unwrap();
            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf")).unwrap();
            assert!(repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf").exists());
            assert!(repo.join("README.md").exists());

            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf")).unwrap();
            assert!(big.exists(), "a large leftover keeps the folder");
            assert!(repo.join("README.md").exists());
        }

        #[test]
        fn split_delete_removes_exactly_its_own_shards() {
            let dir = TempDir::new("split");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__Qwen3-235B-A22B-GGUF");
            let quant = repo.join("Q4_K_M");
            for i in 1..=3 {
                write_file(
                    &quant.join(format!("Qwen3-235B-Q4_K_M-0000{i}-of-00003.gguf")),
                    4,
                );
            }
            // Same base with another shard count, and another set beside it.
            write_file(&quant.join("Qwen3-235B-Q4_K_M-00001-of-00002.gguf"), 4);
            write_file(&quant.join("Other-00001-of-00001.gguf"), 4);
            write_file(&repo.join("README.md"), 10);

            delete(
                &models,
                &quant.join("Qwen3-235B-Q4_K_M-00001-of-00003.gguf"),
            )
            .unwrap();
            let mut left: Vec<String> = fs::read_dir(&quant)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            left.sort();
            assert_eq!(
                left,
                [
                    "Other-00001-of-00001.gguf",
                    "Qwen3-235B-Q4_K_M-00001-of-00002.gguf"
                ]
            );
            assert!(repo.join("README.md").exists());
        }

        #[test]
        fn nested_split_delete_tidies_the_quant_folder_and_repo() {
            let dir = TempDir::new("nested");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__GLM-4.5-Air-GGUF");
            let quant = repo.join("Q4_K_M");
            write_file(&quant.join("GLM-4.5-Air-Q4_K_M-00001-of-00002.gguf"), 4);
            write_file(&quant.join("GLM-4.5-Air-Q4_K_M-00002-of-00002.gguf"), 4);
            write_file(&repo.join("README.md"), 10);
            write_file(&repo.join(".gitattributes"), 10);
            delete_with(
                &models,
                &quant.join("GLM-4.5-Air-Q4_K_M-00001-of-00002.gguf"),
                true,
            )
            .unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn emptied_quant_folder_goes_even_when_the_repo_stays() {
            let dir = TempDir::new("quantdir");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__GLM-4.5-Air-GGUF");
            write_file(
                &repo.join("Q4_K_M/GLM-4.5-Air-Q4_K_M-00001-of-00001.gguf"),
                4,
            );
            write_file(&repo.join("Q8_0/GLM-4.5-Air-Q8_0-00001-of-00001.gguf"), 4);
            delete(
                &models,
                &repo.join("Q4_K_M/GLM-4.5-Air-Q4_K_M-00001-of-00001.gguf"),
            )
            .unwrap();
            assert!(!repo.join("Q4_K_M").exists());
            assert!(repo
                .join("Q8_0/GLM-4.5-Air-Q8_0-00001-of-00001.gguf")
                .exists());
        }

        #[test]
        fn incomplete_sets_are_listed_and_deletable() {
            let dir = TempDir::new("incomplete");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00002-of-00003.gguf"), 4);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                listed[0].incomplete.as_deref(),
                Some("missing shards 1, 3 of 3")
            );
            delete(&models, &repo.join("M-00002-of-00003.gguf")).unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn a_shard_that_cannot_be_deleted_rolls_the_others_back() {
            let dir = TempDir::new("rollback");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00001-of-00002.gguf"), 4);
            write_file(&repo.join("M-00002-of-00002.gguf"), 4);
            // An older version's staging name is in no delete's way, and stays.
            write_file(&repo.join("M-00002-of-00002.gguf.ion-llm-delete/keep"), 1);
            let (path, listed) = as_listed(&models, &repo.join("M-00001-of-00002.gguf")).unwrap();
            let planned = plan(&models, &path, &listed).unwrap();
            let second = repo.join("M-00002-of-00002.gguf");
            let err = apply(&planned, false, |from, to| {
                if from.file_name() == second.file_name() {
                    return Err(io::Error::new(io::ErrorKind::ResourceBusy, "fixture busy"));
                }
                fs::rename(from, to)
            })
            .unwrap_err()
            .to_string();
            assert!(err.contains("M-00002-of-00002.gguf"), "{err}");
            assert!(err.contains("Nothing was deleted"), "{err}");
            assert!(repo.join("M-00001-of-00002.gguf").exists());
            assert!(second.exists());
            assert!(staging_dirs(&repo).is_empty());
            assert!(repo
                .join("M-00002-of-00002.gguf.ion-llm-delete/keep")
                .exists());
        }

        /// The verifier's case: an ion folder from before manifests, with the
        /// user's own files in it.
        #[test]
        fn an_ion_folder_with_the_users_files_keeps_them_all() {
            let dir = TempDir::new("userfiles");
            let models = dir.path().join("models");
            let repo = models.join("bartowski__Llama-3.3-70B-Instruct-GGUF");
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf"), 8);
            write_file(&repo.join("README.md"), 10);
            let user = [
                "my-notes.txt",
                "my-chat-template.jinja",
                "photos/cat.png",
                "adapter.onnx",
            ];
            for f in user {
                write_file(&repo.join(f), 100);
            }
            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q4_K_M.gguf")).unwrap();
            for f in user.iter().chain(&["README.md"]) {
                assert!(repo.join(f).exists(), "{f}");
            }

            // Its manifest does not list them either.
            write_file(&repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf"), 8);
            listing(&["README.md", "Llama-3.3-70B-Instruct-Q8_0.gguf"])
                .save(&repo)
                .unwrap();
            delete(&models, &repo.join("Llama-3.3-70B-Instruct-Q8_0.gguf")).unwrap();
            for f in user.iter().chain(&["README.md", MANIFEST]) {
                assert!(repo.join(f).exists(), "{f}");
            }
        }

        #[test]
        fn a_manifest_lets_the_folder_go_with_exactly_its_files() {
            let dir = TempDir::new("listed");
            let models = dir.path().join("models");
            let repo = models.join("unsloth__Qwen3-30B-A3B-GGUF");
            let files = [
                "Q4_K_M/Qwen3-30B-A3B-Q4_K_M.gguf",
                "README.md",
                "chat_template.jinja",
                "params",
            ];
            for f in files {
                write_file(&repo.join(f), 8);
            }
            fetched(&repo, &files).save(&repo).unwrap();
            delete(&models, &repo.join("Q4_K_M/Qwen3-30B-A3B-Q4_K_M.gguf")).unwrap();
            assert!(!repo.exists());
            assert!(models.exists());
        }

        #[test]
        fn an_unreadable_manifest_keeps_the_folder() {
            let dir = TempDir::new("badmanifest");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("m.gguf"), 4);
            write_file(&repo.join("README.md"), 4);
            fs::write(repo.join(MANIFEST), "{").unwrap();
            delete(&models, &repo.join("m.gguf")).unwrap();
            assert!(repo.join("README.md").exists());
        }

        /// The verifier's second case: an incomplete split set whose missing
        /// shard is a partial download.
        #[test]
        fn deleting_a_split_set_takes_its_partial_shards_along() {
            let dir = TempDir::new("partshards");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00001-of-00002.gguf"), 4);
            write_file(&repo.join("M-00002-of-00002.gguf.part"), 2);
            write_file(&repo.join("README.md"), 4);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                listed[0].incomplete.as_deref(),
                Some("missing shard 2 of 2")
            );
            assert_eq!(listed[0].size_bytes, 6);
            delete_with(&models, &repo.join("M-00001-of-00002.gguf"), true).unwrap();
            assert!(!repo.exists());

            // Another set's partial download is not this set's.
            write_file(&repo.join("M-00001-of-00002.gguf"), 4);
            write_file(&repo.join("M-00002-of-00003.gguf.part"), 2);
            delete(&models, &repo.join("M-00001-of-00002.gguf")).unwrap();
            assert!(repo.join("M-00002-of-00003.gguf.part").exists());
        }

        #[test]
        fn a_set_of_partial_shards_only_is_listed_and_deletable() {
            let dir = TempDir::new("allparts");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-00001-of-00002.gguf.part"), 3);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(
                listed[0].incomplete.as_deref(),
                Some("missing shards 1-2 of 2")
            );
            assert!(listed[0].path.ends_with("M-00001-of-00002.gguf.part"));
            delete(&models, Path::new(&listed[0].path)).unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn a_cut_off_download_is_listed_and_deletable() {
            let dir = TempDir::new("cutoff");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("X-Q4_K_M.gguf.part"), 4);
            write_file(&repo.join("README.md"), 4);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            let entry = &listed[0];
            assert_eq!(
                (
                    entry.name.as_str(),
                    entry.incomplete.as_deref(),
                    entry.downloading
                ),
                ("X-Q4_K_M", Some("download cut off"), false)
            );
            delete_with(&models, Path::new(&entry.path), true).unwrap();
            assert!(!repo.exists());

            // Beside its finished file it is not a model of its own, and goes
            // with that file.
            write_file(&repo.join("Y.gguf"), 4);
            write_file(&repo.join("Y.gguf.part"), 2);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].incomplete, None);
            delete(&models, &repo.join("Y.gguf")).unwrap();
            assert!(!repo.exists());
        }

        #[test]
        fn a_projectors_partial_download_is_listed_and_deleted_alone() {
            let dir = TempDir::new("projector");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("M-Q4_K_M.gguf"), 8);
            write_file(&repo.join("mmproj-M-f16.gguf"), 4);
            write_file(&repo.join("mmproj-M-f16.gguf.part"), 2);
            let f32_part = repo.join("mmproj-M-f32.gguf.part");
            write_file(&f32_part, 3);
            let writing = Writing::new(&f32_part);

            let mut incomplete: Vec<(String, u64, Option<String>, bool)> =
                ActiveEngine::discover_all(&models)
                    .unwrap()
                    .into_iter()
                    .filter(|m| m.incomplete.is_some())
                    .map(|m| {
                        (
                            m.model.name,
                            m.model.size_bytes,
                            m.incomplete,
                            m.downloading,
                        )
                    })
                    .collect();
            incomplete.sort();
            assert_eq!(
                incomplete,
                [
                    (
                        "mmproj-M-f16".into(),
                        2,
                        Some("vision projector, download cut off".into()),
                        false
                    ),
                    (
                        "mmproj-M-f32".into(),
                        3,
                        Some("vision projector, still downloading".into()),
                        true
                    ),
                ]
            );

            // Its finished projector is no model entry, so it stays.
            delete(&models, &repo.join("mmproj-M-f16.gguf.part")).unwrap();
            assert!(!repo.join("mmproj-M-f16.gguf.part").exists());
            assert!(repo.join("mmproj-M-f16.gguf").exists());
            assert!(delete(&models, &repo.join("mmproj-M-f16.gguf")).is_err());

            // One a download is writing is refused, as for any model.
            let err = delete(&models, &f32_part).unwrap_err().to_string();
            assert!(err.contains("still downloading"), "{err}");
            drop(writing);
            delete(&models, &f32_part).unwrap();
            assert!(!f32_part.exists());
            assert!(repo.join("M-Q4_K_M.gguf").exists());
        }

        #[test]
        fn a_file_being_downloaded_is_shown_and_not_deleted() {
            let dir = TempDir::new("inflight");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            let part = repo.join("Z.gguf.part");
            write_file(&part, 4);
            let writing = Writing::new(&part);
            let listed = ActiveEngine::discover_all(&models).unwrap();
            assert_eq!(
                (listed[0].incomplete.as_deref(), listed[0].downloading),
                (Some("still downloading"), true)
            );
            let err = delete(&models, &part).unwrap_err().to_string();
            assert!(err.contains("still downloading"), "{err}");
            assert!(part.exists());
            drop(writing);
            assert!(!ActiveEngine::discover_all(&models).unwrap()[0].downloading);
            delete(&models, &part).unwrap();
            assert!(!part.exists());
        }

        #[test]
        fn a_staging_folder_left_by_a_crash_is_kept_and_never_listed() {
            let dir = TempDir::new("crash");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("x.gguf"), 8);
            write_file(&repo.join(".ion-llm-delete-7-0/0"), 4);
            write_file(&models.join(".ion-llm-delete-7-1/y.gguf"), 4);
            assert_eq!(ActiveEngine::discover_all(&models).unwrap().len(), 1);
            let reviewed = delete_with(&models, &repo.join("x.gguf"), true).unwrap();
            assert_eq!(names(&reviewed.keep), ["o__r/.ion-llm-delete-7-0"]);
            assert!(repo.join(".ion-llm-delete-7-0/0").exists());
            assert!(models.join(".ion-llm-delete-7-1/y.gguf").exists());
        }

        #[test]
        fn unknown_paths_are_refused() {
            let dir = TempDir::new("unlisted");
            let models = dir.path().join("models");
            write_file(&models.join("o__r/m.gguf"), 4);
            write_file(&models.join("o__r/README.md"), 4);
            assert!(delete(&models, &models.join("o__r/README.md")).is_err());
            assert!(delete(&models, &models.join("o__r")).is_err());
            assert!(delete(&models, &models).is_err());
            assert!(models.join("o__r/README.md").exists());
        }

        #[cfg(unix)]
        mod unix {
            use super::*;
            use std::os::unix::fs::{symlink, PermissionsExt};

            fn running_as_root() -> bool {
                extern "C" {
                    fn geteuid() -> u32;
                }
                unsafe { geteuid() == 0 }
            }

            fn chmod(path: &Path, mode: u32) {
                fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
            }

            #[test]
            fn deletes_work_through_a_symlinked_models_dir() {
                let dir = TempDir::new("symlinked");
                let data = dir.path().join("data/Linux-AMD/models");
                let repo = data.join("unsloth__Qwen3-30B-A3B-GGUF");
                write_file(&repo.join("Qwen3-30B-A3B-Q4_K_M.gguf"), 4);
                write_file(&repo.join("README.md"), 4);
                write_file(&dir.path().join("data/Linux-AMD/secret.gguf"), 4);
                let home = dir.path().join("home");
                fs::create_dir_all(&home).unwrap();
                let models = home.join("models");
                symlink(&data, &models).unwrap();

                // `..` resolves after the link: models/.. is data/Linux-AMD, outside.
                let escape = models.join("../secret.gguf");
                assert!(resolve_inside(&models, &escape).is_err());

                let linked = models.join("unsloth__Qwen3-30B-A3B-GGUF/Qwen3-30B-A3B-Q4_K_M.gguf");
                delete_with(&models, &linked, true).unwrap();
                assert!(!repo.exists());
                assert!(data.exists());
                assert!(dir.path().join("data/Linux-AMD/secret.gguf").exists());
            }

            #[test]
            fn a_symlinked_model_loses_only_its_link() {
                let dir = TempDir::new("linkfile");
                let models = dir.path().join("models");
                let real = dir.path().join("elsewhere/real.gguf");
                write_file(&real, 4);
                fs::create_dir_all(&models).unwrap();
                symlink(&real, models.join("link.gguf")).unwrap();
                delete(&models, &models.join("link.gguf")).unwrap();
                assert!(fs::symlink_metadata(models.join("link.gguf")).is_err());
                assert!(real.exists());
            }

            #[test]
            fn an_unreadable_subfolder_keeps_the_ion_folder() {
                if running_as_root() {
                    return;
                }
                let dir = TempDir::new("unreadable");
                let models = dir.path().join("models");
                let repo = models.join("o__r");
                write_file(&repo.join("m.gguf"), 4);
                write_file(&repo.join("locked/x.md"), 4);
                chmod(&repo.join("locked"), 0o000);
                let result = delete(&models, &repo.join("m.gguf"));
                chmod(&repo.join("locked"), 0o755);
                result.unwrap();
                assert!(repo.join("locked/x.md").exists());
            }

            #[test]
            fn a_failed_split_delete_deletes_nothing() {
                if running_as_root() {
                    return;
                }
                let dir = TempDir::new("readonly");
                let models = dir.path().join("models");
                let repo = models.join("o__r");
                write_file(&repo.join("M-00001-of-00002.gguf"), 4);
                write_file(&repo.join("M-00002-of-00002.gguf"), 4);
                chmod(&repo, 0o555);
                let result = delete(&models, &repo.join("M-00001-of-00002.gguf"));
                chmod(&repo, 0o755);
                let err = result.unwrap_err().to_string();
                assert!(err.contains("Nothing was deleted"), "{err}");
                assert!(repo.join("M-00001-of-00002.gguf").exists());
                assert!(repo.join("M-00002-of-00002.gguf").exists());
            }
        }
    }
}
