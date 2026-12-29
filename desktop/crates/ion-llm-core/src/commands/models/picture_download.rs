//! The picture file (multimodal projector) a download may fetch with a model.
//! A call that asks gets the repository's picture files to choose from, and
//! nothing is downloaded; the next call says which one, or none. Fetching it
//! changes no setup.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::Path;

use super::download_plan::{plan_id, planned_files, PlannedFile};
use super::hf_api::HfTreeEntry;
use super::picture_files::{is_named_picture_file, rank, stated_precision, Ranked};
use super::verify::{file_step, FileStep};
use super::{split_shard, Manifest};
use crate::{IonError, IonResult};

/// What a `download_model` call for one quant says about the picture files of
/// the repository. A call without it leaves them out.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "choice", rename_all = "snake_case")]
pub enum PictureChoice {
    /// Report them, if there are any, before anything is downloaded.
    Ask,
    /// The user reviewed the offer with this `plan_id` and took the file at
    /// `path`, or none.
    Reviewed {
        path: Option<String>,
        /// Fetch only the picture file; the installed model stays as it is.
        #[serde(default)]
        only: bool,
        plan_id: String,
    },
}

/// The picture files of the repository's current version, for the user to
/// choose one or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PictureOffer {
    /// The likeliest first. Empty only when a reviewed file is gone since.
    pub files: Vec<OfferedPicture>,
    /// The path of the one ion would take. None when nothing says that one of
    /// them belongs to the model.
    pub chosen: Option<String>,
    /// What the model itself still needs.
    pub model_bytes: u64,
    /// All weights of the model are in the folder, in this or another version.
    pub installed: bool,
    /// Binds the destination, the commit and every file offered. The next
    /// call sends it back.
    pub plan_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OfferedPicture {
    /// Its path in the repository.
    pub path: String,
    pub size_bytes: u64,
    /// What is still to be fetched of it.
    pub bytes_left: u64,
    /// The precision its name states.
    pub precision: Option<String>,
    pub state: PictureState,
}

/// What is in the model's folder under a picture file's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureState {
    /// Nothing, or a partial download.
    New,
    /// A file of its size, which counts once its content was checked.
    InPlace,
    /// An older version ion downloaded; this one replaces it.
    Older,
    /// A file ion did not download. It is never replaced.
    Taken,
}

/// Takes the picture files out of what a quant selects and gives all of the
/// repository's. A split one is left out: no engine loads it. None when the
/// quant selects no model: a picture file alone is none.
pub(super) fn take_out<'a>(
    tree: &'a [HfTreeEntry],
    selected: &mut Vec<&'a HfTreeEntry>,
) -> Option<Vec<&'a HfTreeEntry>> {
    let name = |entry: &HfTreeEntry| {
        let path = &entry.path;
        path.rsplit('/').next().unwrap_or(path).to_string()
    };
    let is_picture = |entry: &HfTreeEntry| is_named_picture_file(&name(entry));
    let is_gguf = |entry: &HfTreeEntry| entry.path.to_ascii_lowercase().ends_with(".gguf");
    if !selected.iter().any(|e| is_gguf(e) && !is_picture(e)) {
        return None;
    }
    selected.retain(|entry| !is_picture(entry));
    let pictures = tree
        .iter()
        .filter(|entry| entry.entry_type == "file" && is_picture(entry))
        .filter(|entry| entry.size.is_some_and(|size| size > 0))
        .filter(|entry| split_shard(&name(entry)).is_none_or(|shard| shard.total == 1))
        .collect();
    Some(pictures)
}

/// What to say when `take_out` finds no model.
pub(super) fn no_model_message(repo_id: &str, quant: &str) -> String {
    format!(
        "Only picture files match {quant} in {repo_id}, and a picture file alone is no \
         model. Choose a quant of the model, or clear the quant filter to download every file."
    )
}

/// The picture files a download can offer, as they would be fetched.
pub(super) struct Pictures<'a> {
    files: Vec<PlannedFile<'a>>,
    ranked: Vec<Ranked<'a>>,
}

impl<'a> Pictures<'a> {
    /// Those of `entries` that ion will find for the model whose files are
    /// `model`, in the order `rank` gives.
    pub(super) fn of(
        entries: &[&'a HfTreeEntry],
        tree: &[HfTreeEntry],
        model: &[PlannedFile],
        target: &Path,
        repo_id: &str,
    ) -> IonResult<Self> {
        let is_model = |path: &&str| {
            let name = path.rsplit('/').next().unwrap_or(path);
            path.to_ascii_lowercase().ends_with(".gguf") && !is_named_picture_file(name)
        };
        let taken: Vec<&str> = model.iter().map(|f| f.repo_path).filter(is_model).collect();
        let all = tree.iter().map(|entry| entry.path.as_str());
        let all: Vec<&str> = all.filter(is_model).collect();
        let paths: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        let mut files = planned_files(entries, target, repo_id)?;
        let mut ranked = rank(&taken, &all, &paths);
        ranked.retain(|ranked| files.iter().any(|file| file.repo_path == ranked.path));
        let place = |file: &PlannedFile| ranked.iter().position(|r| r.path == file.repo_path);
        files.retain(|file| place(file).is_some());
        files.sort_by_key(|file| place(file));
        Ok(Self { files, ranked })
    }

    /// The offer, for a model whose `files` still need `model_bytes`.
    pub(super) fn offer(
        &self,
        repo_id: &str,
        target: &Path,
        commit: &str,
        model: &[PlannedFile],
        model_bytes: u64,
        manifest: &Manifest,
    ) -> PictureOffer {
        let files: Vec<OfferedPicture> = self
            .files
            .iter()
            .map(|file| {
                let step = file_step(file, manifest);
                let size = file.size.unwrap_or(0);
                OfferedPicture {
                    path: file.repo_path.into(),
                    size_bytes: size,
                    bytes_left: match step {
                        FileStep::Fetch => size,
                        FileStep::Resume(have) => size.saturating_sub(have),
                        _ => 0,
                    },
                    precision: stated_precision(file.repo_path),
                    state: state(file, step, manifest),
                }
            })
            .collect();
        // What is there already, or partly, needs the least; then the likeliest.
        let pick = |fits: &dyn Fn(&OfferedPicture, &Ranked) -> bool| {
            let mut both = files.iter().zip(&self.ranked);
            both.find(|(file, ranked)| fits(file, ranked))
        };
        let chosen = pick(&|file, ranked| ranked.named && file.state == PictureState::InPlace)
            .or_else(|| {
                pick(&|file, ranked| {
                    ranked.named
                        && file.state != PictureState::Taken
                        && file.bytes_left < file.size_bytes
                })
            })
            .or_else(|| pick(&|file, ranked| ranked.likely && file.state != PictureState::Taken));
        let is_gguf = |f: &&PlannedFile| f.repo_path.to_ascii_lowercase().ends_with(".gguf");
        let mut weights = model.iter().filter(is_gguf);
        PictureOffer {
            chosen: chosen.map(|(file, _)| file.path.clone()),
            model_bytes,
            installed: weights.all(|file| file.local.is_file()),
            plan_id: plan_id(repo_id, target, commit, model.iter().chain(&self.files)),
            files,
        }
    }

    /// What `choice` takes from `offer`: `Ok` with the picture file, if any,
    /// and whether it is all that is fetched. `Err` when the offer has to be
    /// shown, with whether it is another than the one reviewed.
    pub(super) fn decide(
        mut self,
        choice: &PictureChoice,
        offer: &PictureOffer,
    ) -> Result<(Option<PlannedFile<'a>>, bool), bool> {
        let (path, only) = match choice {
            PictureChoice::Ask if self.files.is_empty() => return Ok((None, false)),
            PictureChoice::Ask => return Err(false),
            // Nothing was chosen, and there is nothing left to choose.
            PictureChoice::Reviewed { path: None, .. } if self.files.is_empty() => {
                return Ok((None, false))
            }
            PictureChoice::Reviewed { plan_id, only, .. }
                if *plan_id != offer.plan_id || (*only && !offer.installed) =>
            {
                return Err(true)
            }
            PictureChoice::Reviewed { path, only, .. } => (path, *only),
        };
        let Some(path) = path else {
            // Only the picture file, but none: that asks for nothing.
            return if only { Err(true) } else { Ok((None, false)) };
        };
        let Some(at) = self.files.iter().position(|file| file.repo_path == path) else {
            return Err(true);
        };
        Ok((Some(self.files.swap_remove(at)), only))
    }
}

/// What is in the folder under the name of `file`.
fn state(file: &PlannedFile, step: FileStep, manifest: &Manifest) -> PictureState {
    let nothing = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
    if matches!(step, FileStep::Done | FileStep::Check) {
        PictureState::InPlace
    } else if fs::symlink_metadata(&file.local).is_err_and(|e| nothing(&e)) {
        PictureState::New
    } else if manifest.files.contains_key(file.repo_path) {
        PictureState::Older
    } else {
        PictureState::Taken
    }
}

/// The refusal to put `file` in place of another file of its name.
pub(super) fn taken(file: &PlannedFile) -> IonError {
    IonError::conflict(format!(
        "{} in the model's folder is not the file Hugging Face lists, and ion cannot tell that it downloaded it, so ion left it as it is. Rename or move it, then start the download again.",
        file.repo_path
    ))
}

/// How the model is when a download ended at its picture file.
pub(super) fn model_state(only: bool) -> &'static str {
    match only {
        true => "Your model is unchanged.",
        false => "The model is ready to use.",
    }
}

/// What is missing when the picture file `file` was not fetched. Its name comes
/// last: a long one may be cut.
pub(super) fn missing(file: &PlannedFile) -> String {
    let name = file.repo_path;
    match fs::symlink_metadata(&file.local) {
        Ok(_) => format!("Not updated, the older one stays: its picture file {name}."),
        Err(_) => format!("Missing: its picture file {name}."),
    }
}
