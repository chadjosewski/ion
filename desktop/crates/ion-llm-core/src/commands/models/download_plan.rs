//! What a download fetches, worked out without the network or the disk: which
//! files, where they go, what the user reviews and how many bytes are missing.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::hf_api::HfTreeEntry;
use super::verify::{self, FileStep};
use super::{is_imatrix, is_projector, is_small_metadata, local_path_for, split_shard, switch};
use crate::{IonError, IonResult};

/// A whole-repo download as the user reviewed it: the commit `main` pointed
/// at, the files and bytes it fetches, and `plan_id`, a hash that binds the
/// destination and every file's identity. The confirming call sends it back
/// unchanged, and the download goes ahead only while it still matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WholeRepoPlan {
    pub total_files: usize,
    pub total_bytes: u64,
    pub revision: String,
    pub plan_id: String,
}

/// The plan a call confirms: the reviewed `plan`, only with `confirm_all`
/// set. `confirm_all` alone confirms nothing.
pub(super) fn confirmed_plan(
    confirm_all: Option<bool>,
    plan: Option<&WholeRepoPlan>,
) -> Option<&WholeRepoPlan> {
    plan.filter(|_| confirm_all == Some(true))
}

/// A SHA-1, in hex, over the repo, the folder it lands in, the commit and,
/// in path order, every file it fetches with its local path, size, oid and
/// listed hash.
pub(super) fn whole_repo_plan_id(
    repo_id: &str,
    target: &Path,
    commit: &str,
    files: &[PlannedFile],
) -> String {
    plan_id(repo_id, target, commit, files.iter())
}

/// `whole_repo_plan_id` of `files`, which may come from several lists.
pub(super) fn plan_id<'f, 'a: 'f>(
    repo_id: &str,
    target: &Path,
    commit: &str,
    files: impl Iterator<Item = &'f PlannedFile<'a>>,
) -> String {
    use sha1::{Digest as _, Sha1};
    let mut hash = Sha1::new();
    let text = |hash: &mut Sha1, text: &str| {
        hash.update(text.as_bytes());
        hash.update([0]);
    };
    text(&mut hash, repo_id);
    text(&mut hash, &target.to_string_lossy());
    text(&mut hash, commit);
    let mut sorted: Vec<&PlannedFile> = files.collect();
    sorted.sort_by(|a, b| a.repo_path.cmp(b.repo_path));
    for file in sorted {
        text(&mut hash, file.repo_path);
        text(&mut hash, &file.local.to_string_lossy());
        match file.size {
            Some(size) => {
                hash.update([1]);
                hash.update(size.to_le_bytes());
            }
            None => hash.update([0]),
        }
        text(&mut hash, file.oid.unwrap_or_default());
        match &file.digest {
            Some(verify::Digest::Sha256(sha)) => {
                hash.update([1]);
                text(&mut hash, sha);
            }
            Some(verify::Digest::GitBlob(blob)) => {
                hash.update([2]);
                text(&mut hash, blob);
            }
            None => hash.update([0]),
        }
    }
    verify::hex(&hash.finalize())
}

/// One part of a repo id as Hugging Face allows it: 1-96 ASCII letters,
/// digits, '-', '_' or '.', starting and ending with a letter, digit or '_'.
pub(super) fn is_hf_name_part(part: &str) -> bool {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let bytes = part.as_bytes();
    match (bytes.first(), bytes.last()) {
        (Some(&first), Some(&last)) => {
            bytes.len() <= 96
                && word(first)
                && word(last)
                && bytes.iter().all(|&b| word(b) || b == b'-' || b == b'.')
        }
        _ => false,
    }
}

/// Accept only `owner/name` repo ids that follow Hugging Face's rules (as
/// huggingface_hub's validate_repo_id checks them): no '--' or '..', no
/// '.git' suffix. This keeps a repo id from naming any path outside its
/// `owner__name` folder, e.g. through '..' or a Windows backslash.
pub(crate) fn validate_repo_id(repo_id: &str) -> IonResult<()> {
    let valid = repo_id
        .split_once('/')
        .is_some_and(|(owner, name)| is_hf_name_part(owner) && is_hf_name_part(name))
        && !repo_id.contains("--")
        && !repo_id.contains("..")
        && !repo_id.ends_with(".git");
    if valid {
        Ok(())
    } else {
        Err(IonError::validation(format!(
            "Invalid repo id {repo_id:?}. Use owner/name with letters, digits, '-', '_' and '.' \
             (each part starting and ending with a letter or digit, no '..')."
        )))
    }
}

pub(super) fn target_dir_for(models_dir: &Path, repo_id: &str) -> IonResult<PathBuf> {
    validate_repo_id(repo_id)?;
    Ok(models_dir.join(repo_id.replace('/', "__")))
}

/// True if `quant` appears in `path` as a whole token (case-insensitive), so
/// "Q4_K" does not match "Q4_K_M" and "Q4_0" does not match "IQ4_0". A plain
/// tag skips Unsloth Dynamic files: "Q4_K_M" leaves "UD-Q4_K_M" alone, which
/// only "UD-Q4_K_M" selects.
pub(super) fn matches_quant(path: &str, quant: &str) -> bool {
    let hay = path.to_ascii_lowercase();
    let needle = quant.to_ascii_lowercase();
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    hay.match_indices(&needle).any(|(i, _)| {
        let before = &hay[..i];
        let before_ok = before.chars().next_back().is_none_or(|c| !is_word(c));
        let after_ok = hay[i + needle.len()..]
            .chars()
            .next()
            .is_none_or(|c| !is_word(c));
        before_ok && after_ok && !ends_with_ud_prefix(before)
    })
}

/// True if lowercase text ends in an Unsloth Dynamic "ud-" token.
pub(super) fn ends_with_ud_prefix(before: &str) -> bool {
    before
        .strip_suffix("ud-")
        .is_some_and(|rest| !rest.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// Whether a quant-filtered download fetches this repo file: a .gguf tagged
/// with the quant (vision projectors excluded), or small metadata other than
/// imatrix data.
pub(super) fn wanted_with_quant(path: &str, size: Option<u64>, quant: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    if lower.ends_with(".gguf") {
        !is_projector(file) && matches_quant(path, quant)
    } else {
        is_small_metadata(&lower, size.unwrap_or(0)) && !is_imatrix(file)
    }
}

/// The repo files a download fetches: all of them, or with `quant` only the
/// matching weights and their small metadata.
pub(super) fn select_files<'a>(
    tree: &'a [HfTreeEntry],
    quant: Option<&str>,
) -> Vec<&'a HfTreeEntry> {
    tree.iter()
        .filter(|e| e.entry_type == "file")
        .filter(|e| match quant {
            None => true,
            Some(q) => wanted_with_quant(&e.path, e.size, q),
        })
        .collect()
}

/// Whether the files selected for a quant hold a .gguf, not only the metadata
/// that goes with one.
pub(super) fn quant_selects_gguf(selected: &[&HfTreeEntry]) -> bool {
    selected
        .iter()
        .any(|f| f.path.to_ascii_lowercase().ends_with(".gguf"))
}

/// "No .gguf files matching Q4_K_XL in …", pointing at the Unsloth Dynamic
/// tag when only "UD-Q4_K_XL" files carry it.
pub(super) fn no_match_message(tree: &[HfTreeEntry], repo_id: &str, quant: &str) -> String {
    let msg = format!("No .gguf files matching {quant} in {repo_id}");
    if !quant.to_ascii_lowercase().starts_with("ud-") {
        let ud = format!("UD-{quant}");
        let has_ud = tree.iter().any(|e| {
            e.entry_type == "file"
                && e.path.to_ascii_lowercase().ends_with(".gguf")
                && matches_quant(&e.path, &ud)
        });
        if has_ud {
            return format!("{msg}. Unsloth Dynamic files need the prefix: try {ud}");
        }
    }
    format!("{msg}. Check the available quants on the Hugging Face model page.")
}

/// One file of a download: its path in the repo, where it goes, and its size
/// and oid from the repo tree.
pub(super) struct PlannedFile<'a> {
    pub(super) repo_path: &'a str,
    pub(super) local: PathBuf,
    pub(super) size: Option<u64>,
    pub(super) oid: Option<&'a str>,
    /// The hash the repo lists for its content.
    pub(super) digest: Option<verify::Digest>,
}

/// Where each selected file goes in `target`. A path that could leave the
/// folder is an error.
pub(super) fn planned_files<'a>(
    selected: &[&'a HfTreeEntry],
    target: &Path,
    repo_id: &str,
) -> IonResult<Vec<PlannedFile<'a>>> {
    let mut files = Vec::with_capacity(selected.len());
    for entry in selected {
        // ion's own file names in the folder; no model repo has them.
        if switch::is_own_file(entry.path.as_ref()) {
            continue;
        }
        let local = local_path_for(target, &entry.path).ok_or_else(|| {
            IonError::upstream(format!("Hugging Face lists an unsafe file path in {repo_id}. Choose another repository."), false)
        })?;
        files.push(PlannedFile {
            repo_path: &entry.path,
            local,
            size: entry.size,
            oid: entry.oid.as_deref(),
            digest: verify::Digest::of(entry),
        });
    }
    Ok(files)
}

/// The bytes of all `files`, those already in place included. A size the repo
/// does not list counts as 0.
pub(super) fn overall_total(files: &[PlannedFile]) -> IonResult<u64> {
    files.iter().try_fold(0u64, |total, file| {
        total.checked_add(file.size.unwrap_or(0)).ok_or_else(|| {
            IonError::upstream("The repository's total download size is too large to verify. Choose a smaller download.".into(), false)
        })
    })
}

/// The whole-repo plan the user has yet to review, or None when `confirm` is
/// that plan and the download may go ahead.
pub(super) fn review_decision(
    repo_id: &str,
    target: &Path,
    commit: &str,
    files: &[PlannedFile],
    total_bytes: u64,
    confirm: Option<&WholeRepoPlan>,
) -> Option<WholeRepoPlan> {
    let now = WholeRepoPlan {
        total_files: files.len(),
        total_bytes,
        plan_id: whole_repo_plan_id(repo_id, target, commit, files),
        revision: commit.to_string(),
    };
    (confirm != Some(&now)).then_some(now)
}

/// No files need fetching or publishing.
pub(super) fn all_files_present(steps: &[FileStep]) -> IonResult<bool> {
    if steps.is_empty() {
        return Err(IonError::not_found("The repository lists no downloadable files. Check the repository ID and try another model.".into()));
    }
    let in_place = |step: &FileStep| matches!(step, FileStep::Done | FileStep::Edited);
    Ok(steps.iter().all(in_place))
}

/// Payload bytes still to write for either engine. Unknown sizes cannot
/// masquerade as no work; refuse them before any target or file is created.
pub(super) fn bytes_still_needed(files: &[PlannedFile], steps: &[FileStep]) -> IonResult<u64> {
    if files.len() != steps.len() {
        return Err(IonError::internal(
            "The download plan is incomplete. Retry the download.".into(),
        ));
    }
    files.iter().zip(steps).try_fold(0u64, |total, (file, step)| {
        let needed = match step {
            FileStep::Done
            | FileStep::Edited
            | FileStep::Check
            | FileStep::Staged
            | FileStep::CheckPart => 0,
            FileStep::Resume(_) | FileStep::Fetch => {
                let size = file.size.ok_or_else(|| IonError::upstream(format!(
                    "Hugging Face did not report the size of {}. Cannot verify disk space; retry after the repository provides file sizes.",
                    file.repo_path
                ), false))?;
                let have = match step { FileStep::Resume(have) => *have, _ => 0 };
                size.checked_sub(have).ok_or_else(|| IonError::internal(
                    "The partial download exceeds its planned size. Retry the download.".into()
                ))?
            }
        };
        total.checked_add(needed).ok_or_else(|| IonError::upstream(
            "The repository's remaining download size is too large to verify. Choose a smaller download.".into(), false,
        ))
    })
}

/// The files that change together, by their places in `files`: the shards of a
/// split set, lowest first, or one file alone.
pub(super) fn units(files: &[PlannedFile]) -> Vec<Vec<usize>> {
    let mut units: Vec<Vec<(u32, usize)>> = Vec::new();
    let mut sets = BTreeMap::new();
    for (i, file) in files.iter().enumerate() {
        let name = file.local.file_name().and_then(|name| name.to_str());
        let Some(shard) = name.and_then(split_shard) else {
            units.push(vec![(0, i)]);
            continue;
        };
        let set: (Option<&Path>, _, _) = (file.local.parent(), shard.base, shard.total);
        let unit = *sets.entry(set).or_insert_with(|| {
            units.push(Vec::new());
            units.len() - 1
        });
        units[unit].push((shard.index, i));
    }
    let places = |mut unit: Vec<(u32, usize)>| {
        unit.sort();
        unit.into_iter().map(|(_, i)| i).collect()
    };
    units.into_iter().map(places).collect()
}

#[cfg(test)]
mod tests;
