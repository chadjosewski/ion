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
    is_downloading, is_ion_repo_dir, is_weight, missing_model_or_io,
    mlx_folder::{is_gguf_part, recorded_parts},
    model_file_name,
    model_files::model_id,
    picture_files, resolve_inside, split_shard,
    switch::{
        drop_records, is_own_file, is_unsettled, moved_out_files, name_before, stranded_files, OLD,
    },
    verify::git_blob_id,
    verify::hex,
    Loaded, Manifest, ModelEntry, ModelUsage, Stamp, CLEANUP_DEPTH, METADATA_MAX_BYTES,
    PRE_MANIFEST_METADATA,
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
    /// The picture files offered with the last model of an ion download folder. Absent when there is
    /// none to offer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<PicturePlan>,
    /// Everything else in the model's folder that stays (unknown files, edited files, other models' files):
    /// the first KEEP_LISTED by path.
    pub keep: Vec<PlanFile>,
    /// How many entries stay, the ones not in `keep` included, and the size of those whose size is known.
    pub keep_count: usize,
    pub keep_bytes: u64,
    /// How many of them are folders, and how many cannot be read: `keep_bytes` covers neither.
    pub keep_folders: usize,
    pub keep_unreadable: usize,
    /// Changes whenever a path in any list (the ones `keep` leaves out included), its size or modification
    /// time, or an offered file's content changes.
    pub id: String,
    /// What uses the model, and the review token over `id` and that usage, which the delete takes back.
    /// The `delete_plan` command fills both in; the file plan alone leaves them empty.
    pub usage: ModelUsage,
    pub review: String,
}

/// Picture files (multimodal projectors) that no staying model may need, which the manifest names
/// and whose size and time are those it recorded (`Stamp::holds`, which lets the time differ by
/// less than two seconds): kept unless the user ticks their own box. Their
/// content is not read again. They are not in `optional`: they are large, and a tick for a README
/// must not take them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PicturePlan {
    pub files: Vec<PlanFile>,
    /// Metadata ion fetched whose content is proven unchanged: it stays while the picture files do,
    /// and goes with them.
    pub along: Vec<PlanFile>,
    /// What uses the picture files, apart from what uses the model. While a server does, they cannot
    /// be deleted. The `delete_plan` command fills it in, as `DeletePlan::usage`.
    pub usage: ModelUsage,
}

/// What a delete removes besides the plan's `remove`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Also {
    /// The offered metadata.
    pub optional: bool,
    /// The offered picture files, and what goes along.
    pub picture: bool,
}

/// How many kept files a plan names; the rest are counted.
const KEEP_LISTED: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanFile {
    pub path: String,
    /// None when it is not known: a folder, or an entry that cannot be read.
    pub bytes: Option<u64>,
    pub kind: PlanKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanKind {
    File,
    /// A folder listed as a whole (a staging folder, one too deep to walk or
    /// one that cannot be read), or a link to a folder.
    Folder,
    /// Its metadata cannot be read.
    Unreadable,
}

/// The staging folders deletes create (`.ion-llm-delete-<pid>-<n>`).
const STAGING_PREFIX: &str = ".ion-llm-delete-";

/// A staging folder a delete creates, by name. Discovery and the plan never
/// look inside one; a folder left by a crash is kept as it is.
pub(crate) fn is_delete_staging(name: &str) -> bool {
    name.starts_with(STAGING_PREFIX)
}

/// What an MLX model folder may hold at its top level besides weights, by
/// exact name: offered with the delete, and removed without the user's tick
/// only when the manifest proves it unchanged.
pub(super) const MLX_METADATA: [&str; 17] = [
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
    Picture,
    /// Goes with the picture files.
    Along,
    Keep,
}

/// One listed path with what the plan's id covers.
struct Entry {
    section: Section,
    path: PathBuf,
    shown: String,
    bytes: Option<u64>,
    kind: PlanKind,
    modified: u128,
    /// An offered file's git blob id.
    content: Option<String>,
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
    /// An MLX folder: it goes once nothing but ion's own records is left.
    Folder(PathBuf),
    /// A symlinked MLX folder: only the link goes.
    Link(PathBuf),
}

/// A plan with the paths it acts on.
pub(crate) struct Planned {
    pub plan: DeletePlan,
    /// The offered picture files as discovery would name them.
    pub pictures: Vec<PathBuf>,
    remove: Vec<PathBuf>,
    optional: Vec<PathBuf>,
    /// The offered picture files and what goes along.
    with_picture: Vec<PathBuf>,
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
    } else if let Some(folder) = updated_folder(&base, &target) {
        // Only the new files go; the installed model is another row.
        if is_downloading(&folder) {
            return Err(still_downloading(&folder));
        }
        for (part, _) in recorded_parts(&folder) {
            let meta = fs::symlink_metadata(&part).ok();
            add(Section::Remove, &part, meta.as_ref());
        }
        let after = After::Repo {
            repo: folder.clone(),
            tidy: false,
        };
        (folder, after)
    } else {
        let mut files = model_files(&target)?;
        let repo = download_dir(&base, &target);
        if let Some(repo) = &repo {
            files.extend(stranded_files(repo, &target));
        }
        if let Some(busy) = files.iter().find(|f| is_downloading(f)) {
            return Err(still_downloading(busy));
        }
        for file in &files {
            add(
                Section::Remove,
                file,
                fs::symlink_metadata(file).ok().as_ref(),
            );
        }
        let parent = target.parent().unwrap_or(&base).to_path_buf();
        let after = match repo {
            Some(repo) => {
                let free = |pictures: &[&PathBuf]| {
                    free_pictures(models_dir, &base, listed, &files, pictures)
                };
                let tidy = plan_download_dir(&repo, &target, &files, free, &mut add);
                After::Repo { repo, tidy }
            }
            None => After::Nothing,
        };
        (parent, after)
    };

    // An offered file is bound to its content; one that cannot be read as a
    // small regular file stays.
    for e in &mut entries {
        if e.section == Section::Optional {
            e.content = git_blob_id(&e.path);
            if e.content.is_none() {
                e.section = Section::Keep;
            }
        }
    }
    entries.sort_by(|a, b| (a.section, &a.shown).cmp(&(b.section, &b.shown)));
    let id = plan_id(path, &entries);
    let (mut remove, mut optional) = (Vec::new(), Vec::new());
    let (mut pictures, mut with_picture) = (Vec::new(), Vec::new());
    let mut picture = PicturePlan {
        files: Vec::new(),
        along: Vec::new(),
        usage: ModelUsage::default(),
    };
    let mut plan = DeletePlan {
        model: path.to_string(),
        remove: Vec::new(),
        optional: Vec::new(),
        picture: None,
        keep: Vec::new(),
        keep_count: 0,
        keep_bytes: 0,
        keep_folders: 0,
        keep_unreadable: 0,
        id,
        usage: ModelUsage::default(),
        review: String::new(),
    };
    for e in entries {
        let file = PlanFile {
            path: e.shown,
            bytes: e.bytes,
            kind: e.kind,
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
            Section::Picture => {
                pictures.extend(as_discovered(models_dir, &base, &e.path));
                with_picture.push(e.path);
                picture.files.push(file);
            }
            Section::Along => {
                with_picture.push(e.path);
                picture.along.push(file);
            }
            Section::Keep => {
                plan.keep_count += 1;
                plan.keep_bytes += file.bytes.unwrap_or(0);
                match file.kind {
                    PlanKind::File => {}
                    PlanKind::Folder => plan.keep_folders += 1,
                    PlanKind::Unreadable => plan.keep_unreadable += 1,
                }
                if plan.keep.len() < KEEP_LISTED {
                    plan.keep.push(file);
                }
            }
        }
    }
    plan.picture = (!picture.files.is_empty()).then_some(picture);
    Ok(Planned {
        plan,
        pictures,
        remove,
        optional,
        with_picture,
        staging_parent,
        after,
    })
}

/// Apply `planned`, which the caller computed and compared with the user's
/// review in the same locked scope. `also` says which offered files go too.
pub(crate) fn apply_reviewed(planned: &Planned, also: Also) -> IonResult<()> {
    apply(planned, also, move_no_replace)
}

/// Delete `path` as the plan the user reviewed (`plan_id`) says: refused
/// with a typed files change when the plan computed now differs.
/// `include_optional` removes the offered metadata too.
#[cfg(test)]
pub(crate) fn delete_listed_model(
    models_dir: &Path,
    path: &str,
    listed: &[ModelEntry],
    plan_id: &str,
    include_optional: bool,
) -> IonResult<()> {
    let planned = plan(models_dir, path, listed)?;
    if planned.plan.id != plan_id {
        return Err(IonError::review_changed(&[
            crate::error::ReviewChange::Files,
        ]));
    }
    let also = Also {
        optional: include_optional,
        picture: false,
    };
    apply_reviewed(&planned, also)
}

/// Remove what `planned` lists (and what it offers, as `also` says), then the
/// folders that leaves empty.
fn apply(
    planned: &Planned,
    also: Also,
    move_file: impl FnMut(&Path, &Path) -> io::Result<()>,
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
    if also.optional {
        files.extend(planned.optional.iter().cloned());
    }
    if also.picture {
        files.extend(planned.with_picture.iter().cloned());
    }
    remove_all_or_nothing(&files, &planned.staging_parent, move_file)?;
    match &planned.after {
        After::Repo { repo, tidy } => tidy_download_dir(repo, &files, *tidy),
        After::Folder(dir) => {
            drop_records(dir);
            tidy_download_dir(dir, &files, true);
        }
        After::Nothing | After::Link(_) => {}
    }
    Ok(())
}

fn still_downloading(path: &Path) -> IonError {
    IonError::conflict(format!(
        "{} is still downloading. Let the download finish, then delete the model.",
        path.display()
    ))
}

/// The MLX model folder that `target`, a `.part` ion recorded in it, is an
/// unfinished update of.
fn updated_folder(base: &Path, target: &Path) -> Option<PathBuf> {
    let folder = download_dir(base, target).filter(|_| !is_gguf_part(target))?;
    let mut parts = recorded_parts(&folder).into_iter();
    parts.any(|(part, _)| part == target).then_some(folder)
}

fn entry(base: &Path, section: Section, path: &Path, meta: Option<&fs::Metadata>) -> Entry {
    let shown = repo_path(base, path).unwrap_or_else(|| path.to_string_lossy().into_owned());
    let kind = match meta {
        None => PlanKind::Unreadable,
        Some(m) if m.is_dir() || links_to_folder(path, m.file_type()) => PlanKind::Folder,
        Some(_) => PlanKind::File,
    };
    let bytes = meta
        .filter(|_| kind == PlanKind::File)
        .map(fs::Metadata::len);
    let modified = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Entry {
        section,
        path: path.to_path_buf(),
        shown,
        bytes,
        kind,
        modified,
        content: None,
    }
}

/// `path`, whose own type (links not followed) is `kind`, is a link to a
/// folder: on Windows a directory symlink or a junction, which no file
/// removal takes, even when its target is gone.
fn links_to_folder(path: &Path, kind: fs::FileType) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        let _ = path;
        kind.is_symlink_dir()
    }
    #[cfg(not(windows))]
    {
        kind.is_symlink() && path.is_dir()
    }
}

/// A SHA-1 over the model and every listed path with its list, kind, size
/// and modification time, and an offered file's content id, in hex.
fn plan_id(model: &str, entries: &[Entry]) -> String {
    let mut hash = Sha1::new();
    hash.update(model.as_bytes());
    for e in entries {
        hash.update([0, e.section as u8]);
        hash.update(e.shown.as_bytes());
        hash.update([0]);
        hash.update([e.kind as u8]);
        hash.update(e.bytes.unwrap_or(0).to_le_bytes());
        hash.update(e.modified.to_le_bytes());
        hash.update(e.content.as_deref().unwrap_or_default().as_bytes());
    }
    hex(&hash.finalize())
}

/// Whether the delete of an MLX model folder removes the entry `path` at its
/// top level, whose own metadata (links not followed) is `meta`: a weight, a
/// partial download of one, or one an update moved out.
pub(super) fn is_folder_weight(path: &Path, meta: &fs::Metadata) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| is_weight(name.strip_suffix(OLD).unwrap_or(name)))
        && (meta.is_file() || meta.is_symlink())
        && !links_to_folder(path, meta.file_type())
}

/// An MLX model folder: its top-level weights go, and at any depth the partial
/// downloads and moved-out files ion recorded and the metadata it can prove it
/// fetched. The other metadata in MLX_METADATA (at most METADATA_MAX_BYTES) is
/// offered, and everything else stays. ion's own records are not listed.
fn plan_folder(
    dir: &Path,
    add: &mut impl FnMut(Section, &Path, Option<&fs::Metadata>),
) -> IonResult<()> {
    if is_downloading(dir) {
        return Err(still_downloading(dir));
    }
    let mut recorded: BTreeSet<PathBuf> = moved_out_files(dir).into_iter().collect();
    recorded.extend(recorded_parts(dir).into_iter().map(|(part, _)| part));
    let rule = match Leftovers::for_folder(dir) {
        listed @ Leftovers::Listed(_) => listed,
        _ => Leftovers::Nothing,
    };
    let is_ions = |path: &Path, meta: &fs::Metadata| {
        recorded.contains(path) || rule.section(dir, path, meta) == Section::Remove
    };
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
                let section = match meta {
                    Some(meta) if is_ions(path, meta) => Section::Remove,
                    _ => Section::Keep,
                };
                add(section, path, meta.as_ref());
            }
        } else if meta.is_file() && is_own_file(&entry.file_name()) {
            continue;
        } else if is_folder_weight(&path, &meta) || is_ions(&path, &meta) {
            add(Section::Remove, &path, Some(&meta));
        } else if meta.is_file()
            && meta.len() <= METADATA_MAX_BYTES
            && name.is_some_and(|n| MLX_METADATA.contains(&n.strip_suffix(OLD).unwrap_or(n)))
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

/// List everything in the ion download folder `repo` besides the `files` of
/// the model at `target` and ion's own records: metadata `Leftovers` allows is
/// removed or offered, the rest stays. While another model's weight or partial
/// download, or a file being downloaded, is there, all of it stays. Without
/// one, the picture files ion fetched are offered, those of them that `free`
/// returns; metadata that would go stays while they do, and goes with them.
/// A model an update set aside, and a staging folder a delete left behind,
/// stop that offer and nothing else: the first may be taken back, and ion does
/// not look into the second.
/// Returns false, keeping all of it, when anything there cannot be read.
fn plan_download_dir(
    repo: &Path,
    target: &Path,
    files: &[PathBuf],
    free: impl FnOnce(&[&PathBuf]) -> Vec<PathBuf>,
    add: &mut impl FnMut(Section, &Path, Option<&fs::Metadata>),
) -> bool {
    let own: BTreeSet<&PathBuf> = files.iter().collect();
    let rule = Leftovers::for_folder(repo);
    let mut walk = Walk::default();
    collect_leftovers(repo, CLEANUP_DEPTH, &mut walk);
    // Whether a file of another model stays, and any weight at all.
    let (mut models, mut others) = (false, false);
    let mut pictures = Vec::new();
    let mut candidates = Vec::new();
    for (path, meta) in &walk.found {
        if own.contains(path) {
            continue;
        }
        let Some(meta) = meta else {
            add(Section::Keep, path, None);
            continue;
        };
        let own = path.parent() == Some(repo) && path.file_name().is_some_and(is_own_file);
        if meta.is_file() && own {
            continue;
        }
        let downloading = is_downloading(path);
        let weight = repo_path(repo, path).is_none_or(|rel| is_weight(&rel));
        if !downloading && rule.is_fetched_picture(repo, path, meta) {
            pictures.push((path, meta));
            continue;
        }
        if weight || downloading {
            others = true;
            models |= downloading || !meta.is_file() || !is_unlisted_projector(path);
            add(Section::Keep, path, Some(meta));
            continue;
        }
        models |= is_set_aside_model(path) || (meta.is_dir() && is_staging(path));
        match rule.section(repo, path, meta) {
            Section::Keep => add(Section::Keep, path, Some(meta)),
            section => candidates.push((section, path, meta)),
        }
    }
    let tidy = walk.complete;
    let last = tidy && !models && !is_projector_entry(target) && !is_unsettled(repo);
    let mut offered = Vec::new();
    if last && !pictures.is_empty() {
        offered = free(&pictures.iter().map(|(path, _)| *path).collect::<Vec<_>>());
    }
    for (path, meta) in pictures {
        let section = if offered.contains(path) {
            Section::Picture
        } else {
            others = true;
            Section::Keep
        };
        add(section, path, Some(meta));
    }
    for (section, path, meta) in candidates {
        let section = match section {
            _ if !tidy || others => Section::Keep,
            _ if offered.is_empty() => section,
            _ => Section::Along,
        };
        add(section, path, Some(meta));
    }
    tidy
}

/// Whether the listed file at `target` is a picture file or the partial
/// download of one, and no model: its delete is about that file alone.
fn is_projector_entry(target: &Path) -> bool {
    match model_file_name(name_of(target)) {
        (name, true) => picture_files::is_partial_projector(name),
        (_, false) => picture_files::is_projector_file(target),
    }
}

/// The name of the file at `path`, "" when it is not Unicode.
fn name_of(path: &Path) -> &str {
    let name = path.file_name().and_then(|name| name.to_str());
    name.unwrap_or_default()
}

fn is_staging(path: &Path) -> bool {
    is_delete_staging(name_of(path))
}

/// Whether an update moved the file at `path` out of the way, and it was a
/// weight of a model, not of a projector.
fn is_set_aside_model(path: &Path) -> bool {
    let name = name_before(name_of(path));
    name.is_some_and(|name| is_weight(name) && !is_projector_called(path, name))
}

/// Whether discovery takes the weight file at `path` for a projector, or for
/// the partial download of one, by the rules it uses.
fn is_unlisted_projector(path: &Path) -> bool {
    is_projector_called(path, name_of(path))
}

/// `is_unlisted_projector` for the file at `path` if its name were `name`.
fn is_projector_called(path: &Path, name: &str) -> bool {
    match model_file_name(name) {
        (name, true) => picture_files::is_partial_projector(name),
        (name, false) => picture_files::is_whole_projector(path, name),
    }
}

/// `path`, below the canonical models folder `base`, as discovery in
/// `models_dir` names it.
fn as_discovered(models_dir: &Path, base: &Path, path: &Path) -> Option<PathBuf> {
    let below = path.strip_prefix(base).ok()?;
    Some(models_dir.join(below))
}

/// Those of `pictures` that no other of the `listed` models may need than the
/// one whose files are `files`. Both are below `base`, the canonical
/// `models_dir`.
fn free_pictures(
    models_dir: &Path,
    base: &Path,
    listed: &[ModelEntry],
    files: &[PathBuf],
    pictures: &[&PathBuf],
) -> Vec<PathBuf> {
    let discovered = |path: &Path| as_discovered(models_dir, base, path);
    let going: BTreeSet<PathBuf> = files.iter().filter_map(|f| discovered(f)).collect();
    let staying = listed.iter().map(|model| Path::new(&model.path));
    let wanted = picture_files::wanted(models_dir, staying.filter(|path| !going.contains(*path)));
    let free = |path: &&&PathBuf| discovered(path).is_some_and(|path| !wanted.contains(&path));
    pictures
        .iter()
        .filter(free)
        .map(|path| path.to_path_buf())
        .collect()
}

/// The files of the GGUF model at `target` (its file or its `.part`): the
/// file and its partial download, or every shard of its split set in the
/// same folder, finished or partial, in shard order (`model_id`). A vision projector's partial download is listed on its own
/// and is only itself: a finished projector beside it is no model entry and
/// stays. Only files that exist are named.
fn model_files(target: &Path) -> IonResult<Vec<PathBuf>> {
    let files = model_files_found(target)?;
    // The listed file is always among them; a plan without it (a file or a
    // split set renamed in another case since the list was read) would
    // delete nothing and report success.
    if !files.iter().any(|f| f == target) {
        return Err(IonError::not_found(format!(
            "{} is not a model in the models folder. Refresh the model list and try again.",
            target.display()
        )));
    }
    Ok(files)
}

/// The files `model_files` names, before its check that `target` is one.
fn model_files_found(target: &Path) -> IonResult<Vec<PathBuf>> {
    let Some(dir) = target.parent() else {
        return Ok(vec![target.to_path_buf()]);
    };
    // The folder's own names, matched exactly: on a disk that ignores case,
    // a probe for `x.gguf.part` would also find `X.GGUF.PART`, which the
    // plan lists, and keeps, under its own name.
    let model = model_id(target);
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| IonError::io(dir, e))? {
        let entry = entry.map_err(|e| IonError::io(dir, e))?;
        let path = entry.path();
        if model_id(&path) != model {
            continue;
        }
        // A folder of that name, or a link to one, is no file of the
        // model: it stays.
        let kind = entry.file_type().map_err(|e| IonError::io(&path, e))?;
        if !kind.is_dir() && !links_to_folder(&path, kind) {
            let name = entry.file_name();
            let (name, partial) = model_file_name(name.to_str().unwrap_or_default());
            let index = split_shard(name).map(|shard| shard.index);
            files.push((index, partial, path));
        }
    }
    files.sort();
    Ok(files.into_iter().map(|(_, _, path)| path).collect())
}

/// Move `from` to `to` in the same folder tree, never replacing a file: when
/// `to` exists the move fails with `AlreadyExists` and nothing moves. The file
/// never has both names. Where the filesystem offers no such rename, a file
/// created at `to` in the last instant is replaced.
#[cfg(unix)]
pub(super) fn move_checked(from: &Path, to: &Path) -> io::Result<()> {
    match rename_no_replace(from, to) {
        Err(e) if unsupported(&e) => rename_if_free(from, to),
        done => done,
    }
}

/// Make the renames in `dir` survive a power loss, where the filesystem can.
#[cfg(unix)]
pub(super) fn sync_dir(dir: &Path) -> io::Result<()> {
    match fs::File::open(dir)?.sync_all() {
        Err(e) if unsupported(&e) => Ok(()),
        done => done,
    }
}

/// Windows has no folder sync; `move_checked` writes each rename through.
#[cfg(windows)]
pub(super) fn sync_dir(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    move_checked(from, to)
}

/// As on Unix, and the rename is on the disk when this returns.
#[cfg(windows)]
pub(super) fn move_checked(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
    // Verbatim, as std passes long paths: otherwise 260 characters are too many.
    let wide = |path: &Path| -> io::Result<Vec<u16>> {
        let path = std::path::absolute(path)?;
        let path: Vec<u16> = path.as_os_str().encode_wide().collect();
        let start = |prefix: &str| path.starts_with(&prefix.encode_utf16().collect::<Vec<_>>());
        let (prefix, rest) = if start(r"\\?\") || start(r"\\.\") {
            ("", &path[..])
        } else if start(r"\\") {
            (r"\\?\UNC\", &path[2..])
        } else {
            (r"\\?\", &path[..])
        };
        Ok(prefix
            .encode_utf16()
            .chain(rest.iter().copied())
            .chain(Some(0))
            .collect())
    };
    let (from, to) = (wide(from)?, wide(to)?);
    // Without MOVEFILE_REPLACE_EXISTING, an existing `to` fails the move.
    // SAFETY: both are NUL-terminated wide strings that outlive the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `move_checked` without its race where the filesystem has hard links, at the
/// price that a failed move may leave both names (`move_by_link`).
#[cfg(unix)]
fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    match rename_no_replace(from, to) {
        Err(e) if unsupported(&e) => move_by_link(from, to),
        done => done,
    }
}

/// `rename` with the kernel's no-replace flag.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    // SAFETY: both are NUL-terminated paths that outlive the call.
    let done = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if done != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// `rename` with the kernel's no-replace flag.
#[cfg(target_os = "macos")]
fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (c_path(from)?, c_path(to)?);
    // SAFETY: both are NUL-terminated paths that outlive the call.
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Other Unix systems: no no-replace rename here; the link fallback moves.
#[cfg(all(
    unix,
    not(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos"))
))]
fn rename_no_replace(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(any(all(target_os = "linux", target_env = "gnu"), target_os = "macos"))]
fn c_path(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))
}

/// The filesystem, kernel or C library does not offer the call or its flag.
#[cfg(unix)]
fn unsupported(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::Unsupported
        || e.raw_os_error().is_some_and(|code| {
            [libc::EINVAL, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS].contains(&code)
        })
}

/// A move without a no-replace rename: a hard link at `to`, which fails when
/// `to` exists, then `from` goes (or is gone already). If `from` cannot go,
/// both names stay and the error says so (`second_names`): which one to
/// remove depends on the move's direction. Where the filesystem has no hard
/// links either, the move checks `to` and renames.
#[cfg(any(unix, test))]
fn move_by_link(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Ok(()) => match fs::remove_file(from) {
            // Something else removed the old name: the file is at `to` alone.
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done.map_err(second_names),
        },
        Err(e) if links_unsupported(&e) => rename_if_free(from, to),
        Err(e) => Err(e),
    }
}

/// One race remains: a file created at `to` between the check and the rename
/// is replaced.
#[cfg(any(unix, test))]
fn rename_if_free(from: &Path, to: &Path) -> io::Result<()> {
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(e) => Err(e),
    }
}

/// A move that made `to` but could not remove `from`: both names of the
/// file existed then, and the caller decides which one goes, after checking
/// that the other is still there. Only the link
/// fallback, which Windows never takes, makes one.
#[derive(Debug)]
struct SecondName(io::Error);

impl std::fmt::Display for SecondName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for SecondName {}

/// `e`, the reason `from` could not be removed, as a SecondName.
#[cfg(any(unix, test))]
fn second_names(e: io::Error) -> io::Error {
    io::Error::other(SecondName(e))
}

/// The reason inside a SecondName error, or the error itself when it is
/// another.
fn as_second_names(e: io::Error) -> Result<io::Error, io::Error> {
    if !e.get_ref().is_some_and(|inner| inner.is::<SecondName>()) {
        return Err(e);
    }
    match e.into_inner().map(|inner| inner.downcast::<SecondName>()) {
        Some(Ok(second)) => Ok(second.0),
        _ => unreachable!("checked to be a SecondName"),
    }
}

/// The filesystem has no hard links. EPERM counts too, as FAT and some
/// network filesystems answer `link()` with it; on Linux with
/// `fs.protected_hardlinks`, linking another user's file also gives EPERM, and
/// the move then takes the checked rename, which matters only where the
/// no-replace rename is unsupported as well.
#[cfg(any(unix, test))]
fn links_unsupported(e: &io::Error) -> bool {
    #[cfg(unix)]
    let codes = [libc::EPERM, libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS];
    // ERROR_INVALID_FUNCTION and ERROR_NOT_SUPPORTED.
    #[cfg(windows)]
    let codes = [1, 50];
    e.kind() == io::ErrorKind::Unsupported
        || e.raw_os_error().is_some_and(|code| codes.contains(&code))
}

/// A new staging folder in `parent`:`fs::create_dir` fails when the name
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
/// permissions as removing them. `move_file` never replaces a file, in
/// either direction: if a move fails, the files already staged go back
/// where their original path is still free, and any that cannot (a file
/// took its place) stay staged and are reported for manual recovery.
fn remove_all_or_nothing(
    files: &[PathBuf],
    parent: &Path,
    mut move_file: impl FnMut(&Path, &Path) -> io::Result<()>,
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
    let mut staged: Vec<(&PathBuf, PathBuf)> = Vec::new();
    for (n, file) in files.iter().enumerate() {
        let tmp = staging.join(n.to_string());
        if let Err(e) = move_file(file, &tmp) {
            // Staged names that are second names of files in place, and the
            // pairs of names of which that cannot be told.
            let (mut second, mut unsure) = (Vec::new(), Vec::new());
            let both = |tmp: &Path, orig: &Path, why: &io::Error| {
                format!("{} and {} ({why})", tmp.display(), orig.display())
            };
            let e = match as_second_names(e) {
                Ok(e) => {
                    match fs::symlink_metadata(file) {
                        // The file is still in place: its staged name goes.
                        Ok(_) => match fs::remove_file(&tmp) {
                            Err(left) if left.kind() != io::ErrorKind::NotFound => second
                                .push(format!("{} (of {}: {left})", tmp.display(), file.display())),
                            _ => {}
                        },
                        // Its own name went after all: the staged one is the
                        // only one left, and goes back with the others.
                        Err(gone) if gone.kind() == io::ErrorKind::NotFound => {
                            staged.push((file, tmp));
                        }
                        Err(why) => unsure.push(both(&tmp, file, &why)),
                    }
                    e
                }
                Err(e) => e,
            };
            let mut stuck = Vec::new();
            for (orig, tmp) in staged.iter().rev() {
                match move_file(tmp, orig).map_err(as_second_names) {
                    Ok(()) => {}
                    // The original name is back; the staged one stays as a
                    // second name, never the restored one.
                    Err(Ok(e)) => match fs::symlink_metadata(orig) {
                        Ok(_) => {
                            second.push(format!("{} (of {}: {e})", tmp.display(), orig.display()))
                        }
                        Err(gone) if gone.kind() == io::ErrorKind::NotFound => {
                            stuck.push(format!("{} to {} ({e})", tmp.display(), orig.display()))
                        }
                        Err(why) => unsure.push(both(tmp, orig, &why)),
                    },
                    Err(Err(e)) => {
                        let why = if e.kind() == io::ErrorKind::AlreadyExists {
                            "its original path is taken".to_string()
                        } else {
                            e.to_string()
                        };
                        stuck.push(format!("{} to {} ({why})", tmp.display(), orig.display()));
                    }
                }
            }
            if !stuck.is_empty() || !second.is_empty() || !unsure.is_empty() {
                let mut message = format!("Could not delete {}: {e}.", file.display());
                if !stuck.is_empty() {
                    message += &format!(
                        " Restore these staged files before deleting the model again: {}.",
                        stuck.join(", ")
                    );
                }
                if !second.is_empty() {
                    message += &format!(
                        " These names in {} are second names of files that are in place; remove them before deleting the model again: {}.",
                        staging.display(),
                        second.join(", ")
                    );
                }
                if !unsure.is_empty() {
                    message += &format!(
                        " Each of these pairs may be two names of one file, or only one of them may be left. Make sure the file is at its original path before removing anything in {}: {}.",
                        staging.display(),
                        unsure.join(", ")
                    );
                }
                return Err(IonError::internal(message));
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
            Ok(Loaded::Found(manifest)) => Leftovers::Listed(manifest),
            Ok(Loaded::Missing) => Leftovers::PreManifest,
            Ok(Loaded::Damaged(_)) | Err(_) => Leftovers::Nothing,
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

    /// Whether the file at `path` in `repo_dir` is a picture file that
    /// discovery does not list, that pairing can find for a model, and that
    /// the manifest names with the size and time it has now, as `Stamp::holds`
    /// compares them. Its content is not read; a record without size and time
    /// proves nothing.
    fn is_fetched_picture(&self, repo_dir: &Path, path: &Path, meta: &fs::Metadata) -> bool {
        let Leftovers::Listed(manifest) = self else {
            return false;
        };
        let (Some(rel), Some(name)) = (
            repo_path(repo_dir, path),
            path.file_name().and_then(|name| name.to_str()),
        ) else {
            return false;
        };
        let stamp = manifest.checked.get(&rel);
        meta.is_file()
            && manifest.files.contains_key(&rel)
            && stamp.is_some_and(|stamp| stamp.holds(&Stamp::new(meta)))
            && split_shard(name).is_none_or(|shard| shard.total == 1)
            && picture_files::is_partial_projector(name)
            && picture_files::is_picture_file(path)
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

/// After a delete in the download or model folder `repo`: the folders the
/// `removed` files sat in go when they are empty, deepest first, never
/// recursively. Then, when `tidy` and nothing but ion's own records is left,
/// they go, and the folder.
pub(super) fn tidy_download_dir(repo: &Path, removed: &[PathBuf], tidy: bool) {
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
    let mut records = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return;
        };
        if !is_own_file(&entry.file_name()) || !entry.file_type().is_ok_and(|t| t.is_file()) {
            return;
        }
        records.push(entry.path());
    }
    for own in records {
        match fs::remove_file(own) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return,
            _ => {}
        }
    }
    let _ = fs::remove_dir(repo);
}

/// What a walk below a folder found.
pub(super) struct Walk {
    /// Files, links and other entries with their metadata (None when it
    /// cannot be read), and the folders that are not walked: too deep, unreadable
    /// or a staging folder.
    pub found: Vec<(PathBuf, Option<fs::Metadata>)>,
    /// False when something could not be read or lay too deep.
    pub complete: bool,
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
pub(super) fn collect_leftovers(dir: &Path, depth: u32, walk: &mut Walk) {
    let Ok(entries) = fs::read_dir(dir) else {
        walk.complete = false;
        walk.found
            .push((dir.to_path_buf(), fs::symlink_metadata(dir).ok()));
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
pub(super) mod tests {
    use super::*;
    use crate::commands::models::test_dirs::{write_file, TempDir};
    use crate::commands::models::{is_mlx_model_dir, LocalModel, MANIFEST, MANIFEST_TMP};

    /// A manifest listing `paths` in `repo` with the git blob id of what each
    /// holds now, as a download records it.
    fn fetched(repo: &Path, paths: &[&str]) -> Manifest {
        Manifest {
            files: paths
                .iter()
                .map(|p| (p.to_string(), git_blob_id(&repo.join(p)).unwrap()))
                .collect(),
            ..Manifest::default()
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

    /// `plan` after checking that no file is in two of its lists, compared
    /// without case where the disk ignores case.
    fn checked(plan: DeletePlan) -> DeletePlan {
        let none = Vec::new();
        let picture = plan.picture.as_ref();
        let (pictures, along) = picture.map_or((&none, &none), |p| (&p.files, &p.along));
        let all = [&plan.remove, &plan.optional, pictures, along, &plan.keep];
        let key = |p: &str| {
            if cfg!(any(windows, target_os = "macos")) {
                p.to_lowercase()
            } else {
                p.to_string()
            }
        };
        let mut seen = BTreeSet::new();
        for file in all.into_iter().flatten() {
            assert!(
                seen.insert(key(&file.path)),
                "{} is listed twice: {plan:?}",
                file.path
            );
        }
        plan
    }

    fn reviewed(models: &Path, path: &Path) -> DeletePlan {
        let (path, listed) = one(path);
        checked(plan(models, &path, &listed).unwrap().plan)
    }

    /// Review the plan for `path`, then delete with its id.
    fn delete_one(models: &Path, path: &Path, include_optional: bool) -> IonResult<DeletePlan> {
        let (path, listed) = one(path);
        let reviewed = checked(plan(models, &path, &listed)?.plan);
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

    /// A link to a folder at `link`: a junction on Windows, which needs
    /// no elevation, a symlink elsewhere.
    pub(in crate::commands::models) fn link_folder(target: &Path, link: &Path) {
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// A link to a folder is no weight, whatever its name: it stays, with
    /// what it points to, and the model beside it still goes.
    #[test]
    fn an_mlx_folder_keeps_a_link_to_a_folder_named_like_a_weight() {
        let dir = TempDir::new("mlx-dirlink");
        let models = dir.path().join("models");
        let target = dir.path().join("elsewhere");
        write_file(&target.join("mine.txt"), 4);
        let model = models.join("m");
        write_file(&model.join("config.json"), 2);
        write_file(&model.join("model.safetensors"), 8);
        let link = model.join("extra.safetensors");
        link_folder(&target, &link);
        let plan = delete_one(&models, &model, false).unwrap();
        assert_eq!(names(&plan.remove), ["m/model.safetensors"]);
        assert_eq!(names(&plan.keep), ["m/extra.safetensors"]);
        assert_eq!(plan.keep[0].kind, PlanKind::Folder);
        assert!(!model.join("model.safetensors").exists());
        assert!(link.join("mine.txt").exists());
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
    fn a_failed_second_move_still_puts_every_file_back() {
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
            move_no_replace(from, to)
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
            move_no_replace(from, to)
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

    /// A file that appears at a staged file's original path after every
    /// check the delete makes, just before the move back, keeps its place;
    /// the staged file stays staged and is reported.
    #[test]
    fn a_rollback_never_replaces_a_file_that_reappeared() {
        let dir = TempDir::new("reappeared");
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
            if to == a {
                fs::write(to, b"new").unwrap();
            }
            move_no_replace(from, to)
        })
        .unwrap_err();
        let message = error.detail();
        assert!(message.contains("Restore these staged files"), "{message}");
        assert!(message.contains("original path is taken"), "{message}");
        assert_eq!(fs::read(&a).unwrap(), b"new");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        let staging = staging_dirs(dir.path());
        assert_eq!(staging.len(), 1);
        assert_eq!(fs::read(staging[0].join("0")).unwrap(), b"a");
    }

    /// A move that linked the staged name but could not remove the file's
    /// own, where the staged name then cannot be removed either: the
    /// delete names it and never says it left nothing behind. The staged
    /// name is a folder here, which no file removal takes, so the failure
    /// is the same on every system.
    #[test]
    fn a_staged_second_name_that_stays_is_reported() {
        let dir = TempDir::new("linkedfwd");
        let (a, b) = (dir.path().join("a.gguf"), dir.path().join("b.gguf"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let error = remove_all_or_nothing(&[a.clone(), b.clone()], dir.path(), |from, to| {
            if from == b {
                write_file(&to.join("held"), 1);
                return Err(second_names(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fixture denied",
                )));
            }
            move_no_replace(from, to)
        })
        .unwrap_err();
        let message = error.detail();
        let staging = staging_dirs(dir.path());
        assert_eq!(staging.len(), 1);
        assert!(!message.contains("Nothing was deleted"), "{message}");
        assert!(message.contains("fixture denied"), "{message}");
        assert!(
            message.contains(&*staging[0].join("1").to_string_lossy()),
            "{message}"
        );
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(!staging[0].join("0").exists());
    }

    /// A move back that restored the original name but could not remove the
    /// staged one: the original stays, and the staged name is reported as a
    /// second name, not as a file to restore.
    #[test]
    fn a_restored_file_keeps_its_name_when_the_staged_one_stays() {
        let dir = TempDir::new("linkedback");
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
            if to == a {
                fs::hard_link(from, to).unwrap();
                return Err(second_names(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fixture staged name stays",
                )));
            }
            move_no_replace(from, to)
        })
        .unwrap_err();
        let message = error.detail();
        let staging = staging_dirs(dir.path());
        assert_eq!(staging.len(), 1);
        assert!(!message.contains("Restore these staged files"), "{message}");
        assert!(!message.contains("Nothing was deleted"), "{message}");
        assert!(
            message.contains(&*staging[0].join("0").to_string_lossy()),
            "{message}"
        );
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(staging[0].join("0")).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
    }

    /// Two files and a move whose fallback reports both names of `b`, as
    /// `after` leaves them.
    fn delete_with_both_names(
        dir: &Path,
        after: impl Fn(&Path, &Path),
    ) -> (PathBuf, PathBuf, String) {
        let (a, b) = (dir.join("a.gguf"), dir.join("b.gguf"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let error = remove_all_or_nothing(&[a.clone(), b.clone()], dir, |from, to| {
            if from == b {
                fs::hard_link(from, to).unwrap();
                after(from, to);
                return Err(second_names(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fixture denied",
                )));
            }
            move_no_replace(from, to)
        })
        .unwrap_err();
        (a, b, error.detail().to_string())
    }

    /// The staged name goes while the file is in place, and nothing is left.
    #[test]
    fn a_staged_second_name_is_removed_while_the_file_is_in_place() {
        let dir = TempDir::new("bothnames");
        let (a, b, message) = delete_with_both_names(dir.path(), |_, _| {});
        assert!(message.contains("Nothing was deleted"), "{message}");
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(staging_dirs(dir.path()).is_empty());
    }

    /// The move reports both names, but the file's own is gone: the staged
    /// one is the last copy and goes back.
    #[test]
    fn the_last_copy_of_a_file_goes_back_to_its_path() {
        let dir = TempDir::new("lastcopy");
        let (a, b, message) =
            delete_with_both_names(dir.path(), |from, _| fs::remove_file(from).unwrap());
        assert!(message.contains("Nothing was deleted"), "{message}");
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert!(staging_dirs(dir.path()).is_empty());
    }

    /// The same on the way back: a staged name whose original is not there
    /// is a file to restore, never a second name to remove.
    #[test]
    fn a_staged_last_copy_is_never_called_a_second_name() {
        let dir = TempDir::new("lastcopyback");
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
            if to == a {
                return Err(second_names(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "fixture denied",
                )));
            }
            move_no_replace(from, to)
        })
        .unwrap_err();
        let message = error.detail();
        assert!(message.contains("Restore these staged files"), "{message}");
        assert!(!message.contains("second names"), "{message}");
        let staging = staging_dirs(dir.path());
        assert_eq!(fs::read(staging[0].join("0")).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
    }

    /// When the original's state cannot be read (a path with a NUL here,
    /// which no system reads), nothing is removed and both paths are named.
    #[test]
    fn an_original_that_cannot_be_checked_keeps_the_staged_name() {
        let dir = TempDir::new("unsure");
        let odd = dir.path().join("b\0.gguf");
        let error = remove_all_or_nothing(std::slice::from_ref(&odd), dir.path(), |_, to| {
            fs::write(to, b"b").unwrap();
            Err(second_names(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "fixture denied",
            )))
        })
        .unwrap_err();
        let message = error.detail();
        let staged = staging_dirs(dir.path())[0].join("0");
        assert_eq!(fs::read(&staged).unwrap(), b"b");
        assert!(message.contains(&*staged.to_string_lossy()), "{message}");
        assert!(message.contains(&*odd.to_string_lossy()), "{message}");
        assert!(!message.contains("Nothing was deleted"), "{message}");
        assert!(!message.contains("second names"), "{message}");
    }

    /// A staged file that cannot be removed: the counts, both its paths and
    /// the staging folder that holds it. It is a folder here, as above.
    #[test]
    fn a_staged_file_that_cannot_be_removed_is_counted_and_named() {
        let dir = TempDir::new("partly");
        let (a, b) = (dir.path().join("a.gguf"), dir.path().join("b.gguf"));
        fs::write(&a, b"a").unwrap();
        write_file(&b.join("held"), 1);
        let error = remove_all_or_nothing(&[a.clone(), b.clone()], dir.path(), move_no_replace)
            .unwrap_err();
        let message = error.detail();
        assert!(
            message.contains("Deleted 1 of 2 files, but could not remove"),
            "{message}"
        );
        let staging = staging_dirs(dir.path());
        assert_eq!(staging.len(), 1);
        let left = staging[0].join("1");
        assert!(message.contains(&*left.to_string_lossy()), "{message}");
        assert!(message.contains(&*b.to_string_lossy()), "{message}");
        assert!(left.join("held").exists());
        assert!(!a.exists());
    }

    /// A removed file replaced by another of the same size since the review
    /// stays: its modification time gives it away.
    #[test]
    fn a_same_size_replacement_of_a_removed_file_survives() {
        let dir = TempDir::new("replaced");
        let models = dir.path().join("models");
        let file = models.join("x.gguf");
        write_file(&file, 4);
        let (path, listed) = one(&file);
        let before = checked(plan(&models, &path, &listed).unwrap().plan);
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        fs::write(&file, b"mine").unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified + std::time::Duration::from_secs(5))
            .unwrap();
        let error = delete_listed_model(&models, &path, &listed, &before.id, true).unwrap_err();
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "conflict", "{payload}");
        assert_eq!(fs::read(&file).unwrap(), b"mine");
    }

    /// A folder too deep to walk is a folder of no known size, not an empty
    /// file.
    #[test]
    fn a_kept_folder_has_no_size() {
        let dir = TempDir::new("deep");
        let models = dir.path().join("models");
        let model = models.join("m");
        write_file(&model.join("model.safetensors"), 8);
        write_file(&model.join("notes.txt"), 5);
        let mut deep = model.join("d");
        for _ in 0..=CLEANUP_DEPTH {
            deep = deep.join("d");
        }
        write_file(&deep.join("x.txt"), 5);
        let plan = reviewed(&models, &model);
        let folder: Vec<_> = plan
            .keep
            .iter()
            .filter(|f| f.kind == PlanKind::Folder)
            .collect();
        assert_eq!(folder.len(), 1, "{plan:?}");
        assert_eq!(folder[0].bytes, None);
        assert_eq!(
            (plan.keep_count, plan.keep_folders, plan.keep_bytes),
            (2, 1, 5)
        );
        assert_eq!(
            serde_json::to_value(folder[0]).unwrap()["kind"],
            serde_json::json!("folder")
        );
    }

    /// Every move refuses a taken path and keeps both files.
    #[test]
    fn a_move_never_replaces_a_file() {
        let dir = TempDir::new("noreplace");
        let (from, to) = (dir.path().join("from"), dir.path().join("to"));
        let moves: [fn(&Path, &Path) -> io::Result<()>; 4] =
            [move_no_replace, move_by_link, move_checked, rename_if_free];
        for move_file in moves {
            fs::write(&from, b"from").unwrap();
            fs::write(&to, b"to").unwrap();
            let error = move_file(&from, &to).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{error}");
            assert_eq!(fs::read(&from).unwrap(), b"from");
            assert_eq!(fs::read(&to).unwrap(), b"to");

            fs::remove_file(&to).unwrap();
            move_file(&from, &to).unwrap();
            assert!(!from.exists());
            assert_eq!(fs::read(&to).unwrap(), b"from");
            fs::remove_file(&to).unwrap();
        }
    }

    /// Windows takes 260 characters or more only in a verbatim path.
    #[test]
    fn a_long_path_moves_too() {
        let dir = TempDir::new("long-move");
        let deep = (0..6).fold(dir.path().to_path_buf(), |at, _| at.join("d".repeat(50)));
        fs::create_dir_all(&deep).unwrap();
        let (from, to) = (deep.join("from.part"), deep.join("to"));
        assert!(to.as_os_str().len() > 260);
        fs::write(&from, b"from").unwrap();
        move_checked(&from, &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"from");
        fs::write(&from, b"again").unwrap();
        let error = move_no_replace(&from, &to).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{error}");
    }

    /// On a disk that ignores case, a partial download named in another case
    /// is a file of its own: kept, and never also deleted as the model's.
    #[test]
    fn a_partial_download_named_in_another_case_is_listed_once() {
        let dir = TempDir::new("case");
        let models = dir.path().join("models");
        let repo = models.join("o__r");
        write_file(&repo.join("x.gguf"), 8);
        write_file(&repo.join("X.GGUF.PART"), 4);
        let plan = reviewed(&models, &repo.join("x.gguf"));
        assert_eq!(names(&plan.remove), ["o__r/x.gguf"]);
        assert_eq!(names(&plan.keep), ["o__r/X.GGUF.PART"]);
        delete_one(&models, &repo.join("x.gguf"), true).unwrap();
        assert!(repo.join("X.GGUF.PART").exists());
    }

    /// An offered file edited in place, at the same size and with its
    /// modification time put back, still refuses the reviewed delete.
    #[test]
    fn an_offered_file_edited_in_place_refuses_the_delete() {
        let dir = TempDir::new("sameSize");
        let models = dir.path().join("models");
        let model = models.join("m");
        fs::create_dir_all(&model).unwrap();
        let config = model.join("config.json");
        fs::write(&config, b"{\"a\":1}").unwrap();
        write_file(&model.join("model.safetensors"), 8);
        let (path, listed) = one(&model);
        let before = checked(plan(&models, &path, &listed).unwrap().plan);
        assert_eq!(names(&before.optional), ["m/config.json"]);

        let modified = fs::metadata(&config).unwrap().modified().unwrap();
        fs::write(&config, b"{\"b\":2}").unwrap();
        fs::File::options()
            .write(true)
            .open(&config)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let meta = fs::metadata(&config).unwrap();
        assert_eq!((meta.len(), meta.modified().unwrap()), (7, modified));

        let error = delete_listed_model(&models, &path, &listed, &before.id, true).unwrap_err();
        assert_eq!(
            serde_json::to_value(&error).unwrap()["error"]["details"],
            serde_json::json!({"kind": "review_changed", "changed": ["files"]})
        );
        assert!(model.join("model.safetensors").exists());
        assert_eq!(fs::read(&config).unwrap(), b"{\"b\":2}");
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
                move_no_replace(from, to)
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
        let before = checked(plan(&models, &path, &listed).unwrap().plan);
        fs::write(repo.join("notes.txt"), b"added").unwrap();
        let error = delete_listed_model(&models, &path, &listed, &before.id, true).unwrap_err();
        let payload = serde_json::to_value(&error).unwrap();
        assert_eq!(payload["error"]["code"], "conflict", "{payload}");
        assert_eq!(
            serde_json::to_value(&error).unwrap()["error"]["details"],
            serde_json::json!({"kind": "review_changed", "changed": ["files"]})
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

    /// A plan names the first 50 kept files and counts them all; its id
    /// covers the ones it leaves out.
    #[test]
    fn a_plan_names_fifty_kept_files_and_counts_the_rest() {
        let dir = TempDir::new("manykept");
        let models = dir.path().join("models");
        let repo = models.join("o__r");
        write_file(&repo.join("x.gguf"), 8);
        for n in 0..60 {
            write_file(&repo.join(format!("notes/{n:02}.txt")), 2);
        }
        let plan = reviewed(&models, &repo.join("x.gguf"));
        assert_eq!(plan.keep.len(), 50);
        assert_eq!(plan.keep[0].path, "o__r/notes/00.txt");
        assert_eq!(plan.keep[49].path, "o__r/notes/49.txt");
        assert_eq!((plan.keep_count, plan.keep_bytes), (60, 120));

        write_file(&repo.join("notes/55.txt"), 3);
        let now = reviewed(&models, &repo.join("x.gguf"));
        assert_eq!(now.keep, plan.keep);
        assert_ne!(now.id, plan.id);
    }

    /// `plan_download_dir` on everything in `repo` besides `files`: the repo
    /// paths it removes, offers and keeps, and whether it may tidy.
    fn sorted(repo: &Path, files: &[PathBuf]) -> (Vec<String>, Vec<String>, Vec<String>, bool) {
        let (mut remove, mut optional, mut keep) = (Vec::new(), Vec::new(), Vec::new());
        let tidy = plan_download_dir(
            repo,
            &files.first().cloned().unwrap_or_default(),
            files,
            |_| Vec::new(),
            &mut |section: Section, path: &Path, _: Option<&fs::Metadata>| {
                let rel = repo_path(repo, path).unwrap();
                match section {
                    Section::Remove => remove.push(rel),
                    Section::Optional => optional.push(rel),
                    Section::Keep => keep.push(rel),
                    Section::Picture | Section::Along => panic!("{rel} is offered"),
                }
            },
        );
        remove.sort();
        optional.sort();
        keep.sort();
        let files = |paths: &[String]| {
            paths
                .iter()
                .map(|p| PlanFile {
                    path: p.clone(),
                    bytes: Some(0),
                    kind: PlanKind::File,
                })
                .collect()
        };
        checked(DeletePlan {
            model: String::new(),
            remove: files(&remove),
            optional: files(&optional),
            picture: None,
            keep: files(&keep),
            keep_count: keep.len(),
            keep_bytes: 0,
            keep_folders: 0,
            keep_unreadable: 0,
            id: String::new(),
            usage: ModelUsage::default(),
            review: String::new(),
        });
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
                ..Manifest::default()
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
            let reviewed = checked(plan(models, &path, &listed)?.plan);
            delete_listed_model(models, &path, &listed, &reviewed.id, include_optional)?;
            Ok(reviewed)
        }

        fn delete(models: &Path, path: &Path) -> IonResult<()> {
            delete_with(models, path, false).map(|_| ())
        }

        #[test]
        #[cfg(windows)]
        fn a_split_set_named_in_another_case_plans_nothing_and_is_refused() {
            // The disk ignores case, so the listed name still opens, but no
            // shard carries that base name: the plan would delete nothing.
            let dir = TempDir::new("case-split");
            let repo = dir.path().join("o__r");
            fs::create_dir_all(&repo).unwrap();
            for i in 1..=2 {
                fs::write(repo.join(format!("m-0000{i}-of-00002.gguf")), b"shard").unwrap();
            }
            let listed = repo.join("M-00001-of-00002.gguf");
            assert!(listed.exists());
            let error = model_files(&listed).unwrap_err();
            let payload = serde_json::to_value(&error).unwrap();
            assert_eq!(payload["error"]["code"], "not_found", "{payload}");
            for i in 1..=2 {
                assert_eq!(
                    fs::read(repo.join(format!("m-0000{i}-of-00002.gguf"))).unwrap(),
                    b"shard"
                );
            }
        }

        /// A folder named like the model's partial download is no file of
        /// the model: it and what it holds stay, listed as kept.
        #[test]
        fn a_folder_named_like_a_partial_download_stays() {
            let dir = TempDir::new("partdir");
            let models = dir.path().join("models");
            let repo = models.join("o__r");
            write_file(&repo.join("x.gguf"), 8);
            fs::create_dir_all(repo.join("x.gguf.part")).unwrap();
            fs::write(repo.join("x.gguf.part/notes.txt"), b"mine").unwrap();
            let plan = delete_with(&models, &repo.join("x.gguf"), true).unwrap();
            assert_eq!(names(&plan.remove), ["o__r/x.gguf"]);
            assert_eq!(names(&plan.keep), ["o__r/x.gguf.part/notes.txt"]);
            assert!(!repo.join("x.gguf").exists());
            assert_eq!(
                fs::read(repo.join("x.gguf.part/notes.txt")).unwrap(),
                b"mine"
            );
            assert!(staging_dirs(&repo).is_empty());
        }

        /// Links to folders named like a partial download or a shard are
        /// kept, as folders, with what they point to.
        #[test]
        fn links_to_folders_named_like_the_model_stay() {
            let dir = TempDir::new("dirlinks");
            let models = dir.path().join("models");
            let target = dir.path().join("elsewhere");
            write_file(&target.join("mine.txt"), 4);
            for (n, (model, link)) in [
                ("x.gguf", "x.gguf.part"),
                ("m-00001-of-00002.gguf", "m-00002-of-00002.gguf"),
            ]
            .into_iter()
            .enumerate()
            {
                let repo = models.join(format!("o__r{n}"));
                write_file(&repo.join(model), 8);
                link_folder(&target, &repo.join(link));
                let plan = delete_with(&models, &repo.join(model), true).unwrap();
                assert_eq!(names(&plan.remove), [format!("o__r{n}/{model}")]);
                assert_eq!(names(&plan.keep), [format!("o__r{n}/{link}")]);
                assert_eq!(plan.keep[0].kind, PlanKind::Folder);
                assert!(!repo.join(model).exists());
                assert!(repo.join(link).join("mine.txt").exists());
                assert!(staging_dirs(&repo).is_empty());
            }
        }

        /// A model and a partial download named in another case: deleting
        /// either removes exactly that file. On a disk that ignores case,
        /// discovery lists the partial only once the model is gone.
        #[test]
        fn models_named_in_another_case_delete_alone() {
            let dir = TempDir::new("case-listed");
            let models = dir.path().join("models");
            for (n, first) in ["x.gguf", "X.GGUF.part"].into_iter().enumerate() {
                let repo = models.join(format!("o__r{n}"));
                fs::create_dir_all(&repo).unwrap();
                fs::write(repo.join("x.gguf"), b"model").unwrap();
                fs::write(repo.join("X.GGUF.part"), b"partial").unwrap();
                let (other, content) = if first == "x.gguf" {
                    ("X.GGUF.part", &b"partial"[..])
                } else {
                    ("x.gguf", &b"model"[..])
                };
                if first == "X.GGUF.part" && repo.join("X.GGUF").exists() {
                    let error = delete_with(&models, &repo.join(first), true).unwrap_err();
                    let payload = serde_json::to_value(&error).unwrap();
                    assert_eq!(payload["error"]["code"], "not_found", "{payload}");
                    assert_eq!(fs::read(repo.join(first)).unwrap(), b"partial");
                    assert_eq!(fs::read(repo.join(other)).unwrap(), content);
                    continue;
                }
                let plan = delete_with(&models, &repo.join(first), true).unwrap();
                assert_eq!(names(&plan.remove), [format!("o__r{n}/{first}")]);
                let left: Vec<_> = fs::read_dir(&repo)
                    .unwrap()
                    .map(|e| e.unwrap().file_name())
                    .collect();
                assert_eq!(left, [other]);
                assert_eq!(fs::read(repo.join(other)).unwrap(), content);
                delete_with(&models, &repo.join(other), true).unwrap();
                assert!(!repo.exists());
            }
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
            let err = apply(&planned, Also::default(), |from, to| {
                if from.file_name() == second.file_name() {
                    return Err(io::Error::new(io::ErrorKind::ResourceBusy, "fixture busy"));
                }
                move_no_replace(from, to)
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

        /// A download folder with `quants` models, their picture file and a
        /// readme, all recorded with size and time.
        fn with_picture(models: &Path, quants: &[&str]) -> (PathBuf, &'static str) {
            use crate::model_context::picture::fixtures::{model, projector};
            let repo = models.join("ggml-org__SmolVLM-GGUF");
            let picture = "mmproj-SmolVLM-f16.gguf";
            fs::create_dir_all(&repo).unwrap();
            fs::write(repo.join(picture), projector(8)).unwrap();
            fs::write(repo.join("README.md"), "about").unwrap();
            for quant in quants {
                fs::write(repo.join(quant), model(8)).unwrap();
            }
            let names = [quants, &[picture, "README.md"]].concat();
            let mut manifest = fetched(&repo, &names);
            for name in names {
                let stamp = Stamp::at(&repo.join(name)).unwrap();
                manifest.checked.insert(name.into(), stamp);
            }
            manifest.save(&repo).unwrap();
            (repo, picture)
        }

        /// The picture file belongs to every quant in the folder: the delete of
        /// one keeps it and says so, the delete of the last offers it, and it
        /// stays when the offer is not taken.
        #[test]
        fn a_picture_file_stays_when_a_model_beside_it_is_deleted() {
            let dir = TempDir::new("picture-stays");
            let models = dir.path().join("models");
            let quants = ["SmolVLM-Q4_K_M.gguf", "SmolVLM-Q8_0.gguf"];
            let (repo, picture) = with_picture(&models, &quants);
            let at = |name: &str| format!("ggml-org__SmolVLM-GGUF/{name}");
            for (quant, last) in quants.into_iter().zip([false, true]) {
                let plan = delete_with(&models, &repo.join(quant), true).unwrap();
                assert_eq!(names(&plan.remove), [at(quant)]);
                assert!(plan.optional.is_empty());
                assert_eq!(names(&plan.keep).contains(&at(picture).as_str()), !last);
                let offered = plan.picture.map(|p| p.files);
                assert_eq!(offered.is_some(), last);
                assert!(!repo.join(quant).exists());
                assert!(repo.join(picture).exists() && repo.join("README.md").exists());
            }
        }

        /// The picture file is staged with the model's files: when it cannot
        /// go, they come back.
        #[test]
        fn a_picture_file_that_cannot_go_keeps_the_model() {
            let dir = TempDir::new("picture-rollback");
            let models = dir.path().join("models");
            let quant = "SmolVLM-Q4_K_M.gguf";
            let (repo, picture) = with_picture(&models, &[quant]);
            let (path, listed) = as_listed(&models, &repo.join(quant)).unwrap();
            let planned = plan(&models, &path, &listed).unwrap();
            let also = Also {
                optional: false,
                picture: true,
            };
            let error = apply(&planned, also, |from, to| {
                if from.ends_with(picture) {
                    return Err(io::Error::other("held"));
                }
                move_no_replace(from, to)
            })
            .unwrap_err();
            assert!(error.detail().contains("Nothing was deleted"), "{error:?}");
            for name in [quant, picture, "README.md", MANIFEST] {
                assert!(repo.join(name).exists(), "{name}");
            }
            assert_eq!(fs::read_dir(&repo).unwrap().count(), 4);
            apply_reviewed(&planned, also).unwrap();
            assert!(!repo.exists());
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
            // A folder with no known size, which is not walked for one.
            assert_eq!(reviewed.keep[0].kind, PlanKind::Folder);
            assert_eq!(reviewed.keep[0].bytes, None);
            assert_eq!(
                (
                    reviewed.keep_count,
                    reviewed.keep_folders,
                    reviewed.keep_bytes
                ),
                (1, 1, 0)
            );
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

            /// Linking works, but the old name's folder is read-only: both
            /// names stay, and the error says so.
            #[test]
            fn a_link_move_that_cannot_remove_the_old_name_keeps_both() {
                if running_as_root() {
                    return;
                }
                let dir = TempDir::new("linkonly");
                let from = dir.path().join("locked/x.gguf");
                let to = dir.path().join("x.gguf");
                write_file(&from, 4);
                chmod(&dir.path().join("locked"), 0o555);
                let result = move_by_link(&from, &to);
                chmod(&dir.path().join("locked"), 0o755);
                let reason = as_second_names(result.unwrap_err()).unwrap();
                assert_eq!(reason.kind(), io::ErrorKind::PermissionDenied);
                assert!(from.exists());
                assert!(to.exists());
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
