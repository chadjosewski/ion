//! An MLX model is a folder: a `config.json` and `.safetensors` weights at its
//! top level. mlx_lm loads every weight it finds there by name, so the folder
//! changes only as a whole, and it is no model without its `config.json`.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::delete_plan::MLX_METADATA;
use super::{
    is_delete_staging, is_downloading, is_mlx_model_dir, local_path_for, part_of, switch, Loaded,
    LocalModel, Manifest, ModelEntry, PlannedFile, Stamp, MAX_SHARDS,
};
use crate::{IonError, IonResult};

/// The file no MLX model starts without. It leaves first and comes last.
const KEY: &str = "config.json";

fn is_safetensors(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".safetensors")
}

/// mlx_lm loads the file `name` at a model's top level as weights.
pub(super) fn is_loaded(name: &str) -> bool {
    (name.starts_with("model") || name.starts_with("weight")) && name.ends_with(".safetensors")
}

/// The file `name` at a model's top level may say how its weights are used.
pub(super) fn describes_model(name: &str) -> bool {
    MLX_METADATA.contains(&name) || name == "hf_quant_config.json"
}

/// All of `files` by their places, the key file first: they change together.
pub(super) fn unit(files: &[PlannedFile]) -> Vec<usize> {
    let mut unit: Vec<usize> = (0..files.len()).collect();
    unit.sort_by_key(|&i| files[i].repo_path != KEY);
    unit
}

/// `<base>-<number>-of-<count>.safetensors`, the numbers as written.
fn shard(name: &str) -> Option<(&str, &str, &str)> {
    let (rest, count) = name.strip_suffix(".safetensors")?.rsplit_once("-of-")?;
    let (base, number) = rest.rsplit_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(number) && digits(count)).then_some((base, number, count))
}

/// The names in `files` at the model's top level.
fn top<'a>(files: &'a [PlannedFile<'a>]) -> impl Iterator<Item = &'a str> {
    let paths = files.iter().map(|file| file.repo_path);
    paths.filter(|path| !path.contains('/'))
}

/// Refuse a repo whose `files` are no whole MLX model. A gap in the numbers of
/// the weights mlx_lm loads is returned: it is the refusal unless the repo's
/// index says otherwise (`judge_gap`). The index is no
/// reason to refuse by itself: those of several popular repos list files they
/// lack.
pub(super) fn check_repo(
    repo_id: &str,
    target: &Path,
    files: &[PlannedFile],
) -> IonResult<Option<IonError>> {
    let missing = if !top(files).any(|name| name == KEY) {
        Some("config.json")
    } else if !top(files).any(is_safetensors) {
        Some(".safetensors file")
    } else {
        None
    };
    if let Some(missing) = missing {
        return Err(IonError::validation(format!(
            "{repo_id} is not an MLX model ion can run: it has no {missing} at its top level."
        )));
    }

    let mut first = BTreeMap::new();
    for name in files.iter().map(|file| file.repo_path) {
        if let Some(one) = first.insert(name.to_lowercase(), name) {
            return Err(IonError::validation(format!(
                "{repo_id} lists {one} and {name}, whose names differ only in upper and lower case. ion cannot keep both in an MLX model. Choose another repository."
            )));
        }
    }

    let mut sets: BTreeMap<_, (BTreeSet<u32>, usize)> = BTreeMap::new();
    let loaded = top(files).filter(|name| is_loaded(name));
    for (base, number, count) in loaded.filter_map(shard) {
        if let Ok(n) = number.parse() {
            let (numbers, _) = sets
                .entry((base, count))
                .or_insert((BTreeSet::new(), number.len()));
            numbers.insert(n);
        }
    }
    for ((base, count), (numbers, digits)) in sets {
        let Some(total) = count
            .parse()
            .ok()
            .filter(|&total: &u32| total <= MAX_SHARDS)
        else {
            continue;
        };
        // Some repos count from zero.
        let first = u32::from(!numbers.contains(&0));
        let Some(gap) = (first..first + total).find(|n| !numbers.contains(n)) else {
            continue;
        };
        let place = gap + 1 - first;
        let unchanged = if is_mlx_model_dir(target) {
            " Your installed model is unchanged."
        } else {
            ""
        };
        return Ok(Some(IonError::upstream(format!(
            "{repo_id} is missing {base}-{gap:0digits$}-of-{count}.safetensors (weight file {place} of {total}) on Hugging Face.{unchanged} Try again later."
        ), true)));
    }
    Ok(None)
}

/// The file that says which weight file holds which part of a model.
pub(super) const INDEX: &str = "model.safetensors.index.json";

#[derive(Deserialize)]
struct WeightIndex {
    #[serde(default)]
    weight_map: BTreeMap<String, String>,
}

/// What the repo's `index` makes of `gap`, a refusal from `check_repo`. None,
/// so the repo is accepted, when it names every weight in `files` that mlx_lm
/// loads, and no other. While a repo is uploaded again its index can name one
/// whole set beside half of another, and mlx_lm would load both.
pub(super) fn judge_gap(
    gap: IonError,
    repo_id: &str,
    index: &[u8],
    files: &[PlannedFile],
) -> serde_json::Result<Option<IonError>> {
    let index: WeightIndex = serde_json::from_slice(index)?;
    let named: BTreeSet<&str> = index.weight_map.values().map(String::as_str).collect();
    let loaded: BTreeSet<&str> = top(files).filter(|name| is_loaded(name)).collect();
    if named == loaded {
        return Ok(None);
    }
    let listed = |name: &&str| files.iter().any(|file| file.repo_path == *name);
    let not_loaded = named.difference(&loaded).next();
    Ok(Some(match not_loaded {
        Some(name) if named.is_superset(&loaded) && named.iter().all(listed) => {
            IonError::validation(format!(
                "{repo_id} keeps part of its weights in {name}, which MLX does not load. Choose another version of the model."
            ))
        }
        _ => gap,
    }))
}

/// The base name of the weight file `name`, and how many files its set has if
/// it is a numbered one.
fn set_of(name: &str) -> Option<(&str, Option<&str>)> {
    match shard(name) {
        Some((base, _, count)) => Some((base, Some(count.trim_start_matches('0')))),
        None => Some((name.strip_suffix(".safetensors")?, None)),
    }
}

/// mlx_lm would load the weight `name`, which the repo does not list, as part
/// of the model in `files`: it has the same base name as one of them, in a set
/// of another size.
pub(super) fn is_of_another_set(name: &str, files: &[PlannedFile]) -> bool {
    let Some((base, count)) = set_of(name).filter(|_| is_loaded(name)) else {
        return false;
    };
    top(files)
        .filter_map(set_of)
        .any(|(b, c)| b == base && c != count)
}

/// The partial downloads in `dir` that ion recorded, with their sizes. Any
/// other `.part` is somebody else's.
pub(super) fn recorded_parts(dir: &Path) -> Vec<(PathBuf, u64)> {
    match Manifest::load(dir) {
        Ok(Loaded::Found(manifest)) => parts_of(&manifest, dir),
        _ => Vec::new(),
    }
}

fn parts_of(manifest: &Manifest, dir: &Path) -> Vec<(PathBuf, u64)> {
    let on_disk = |key: &String| {
        part_of(key)?;
        let path = local_path_for(dir, key)?;
        let size = Stamp::at(&path)?.size;
        Some((path, size))
    };
    manifest.files.keys().filter_map(on_disk).collect()
}

/// `part` is the partial download of a GGUF, which is a model of its own.
pub(super) fn is_gguf_part(part: &Path) -> bool {
    let name = part.file_name().unwrap_or_default().to_string_lossy();
    name.to_ascii_lowercase().ends_with(".gguf.part")
}

/// The bytes in the folder `path`. A link to a file counts with the file; one
/// to a folder is not followed, as it may lead back here.
fn dir_size(path: &Path) -> u64 {
    let mut total: u64 = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = fs::metadata(&p) {
                if meta.is_file() {
                    total += meta.len();
                } else if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    total += dir_size(&p);
                }
            }
        }
    }
    total
}

/// Every MLX model in `models_dir`: the folders that can be started, the
/// unfinished downloads, and beside an installed model an unfinished update
/// of it, whose path is its first `.part`. A delete's staging folder is none.
/// Home knows an "update interrupted" row by these words.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only MLX discovery uses it
pub(crate) fn mlx_entries(models_dir: &Path) -> IonResult<Vec<ModelEntry>> {
    let unreadable = |error| IonError::io(models_dir, error);
    let mut out = Vec::new();
    for entry in fs::read_dir(models_dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let dir = entry.path();
        let name = entry.file_name();
        let name = name.to_str().unwrap_or("unknown");
        if !dir.is_dir() || is_delete_staging(name) {
            continue;
        }
        let downloading = is_downloading(&dir);
        let row = |path: &Path, size_bytes: u64, incomplete: Option<&str>| ModelEntry {
            incomplete: incomplete.map(str::to_string),
            downloading,
            ..ModelEntry::ready(LocalModel {
                name: name.to_string(),
                path: path.to_string_lossy().into_owned(),
                size_bytes,
            })
        };
        let manifest = match Manifest::load(&dir) {
            Ok(Loaded::Found(manifest)) => manifest,
            _ => Manifest::default(),
        };
        let mut parts = parts_of(&manifest, &dir);
        parts.retain(|(part, _)| !is_gguf_part(part));
        if is_mlx_model_dir(&dir) {
            let part_bytes = parts.iter().map(|(_, size)| size).sum();
            let size = dir_size(&dir).saturating_sub(part_bytes);
            out.push(row(&dir, size, None));
            // Nothing inside a linked folder can be deleted.
            let linked = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            if let Some((first, _)) = parts.first().filter(|_| !linked) {
                // Only a finished download shows that the version works.
                let state = match (downloading, manifest.commit.is_some()) {
                    (true, true) => "update still downloading; the installed version still works",
                    (false, true) => "update cut off; the installed version still works",
                    (true, false) => "still downloading",
                    (false, false) => "download cut off",
                };
                out.push(row(first, part_bytes, Some(state)));
            }
            continue;
        }
        let half_done = switch::is_half_done(&dir);
        let state = match (downloading, half_done) {
            (true, _) => "still downloading",
            (false, true) => "update interrupted; ion could not undo it yet",
            (false, false) => "download cut off",
        };
        if half_done || !parts.is_empty() {
            out.push(row(&dir, dir_size(&dir), Some(state)));
        }
    }
    Ok(out)
}

/// Refuse to start the model folder `model` while an update of it is cut off,
/// and one without a `config.json` or a weight, as an unfinished download is.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only MLX's launch uses it
pub(crate) fn refuse_incomplete(model: &Path) -> IonResult<()> {
    if !model.is_dir() || is_mlx_model_dir(model) {
        return Ok(());
    }
    let name = model.file_name().unwrap_or(model.as_os_str());
    Err(IonError::validation(format!(
        "{} is not complete, so it cannot be started. Download it again, or delete it under Your models on Home.",
        name.to_string_lossy()
    )))
}
