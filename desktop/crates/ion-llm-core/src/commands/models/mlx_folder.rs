//! An MLX model is a folder: a `config.json` and `.safetensors` weights at its
//! top level. mlx_lm loads every weight it finds there by name, so the folder
//! changes only as a whole, and it is no model without its `config.json`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::delete_plan::MLX_METADATA;
use super::{is_mlx_model_dir, switch, PlannedFile, MAX_SHARDS};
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

/// Refuse a repo whose `files` are no whole MLX model. Only names count: the
/// index file of several popular repos lists weights they do not have.
pub(super) fn check_repo(repo_id: &str, target: &Path, files: &[PlannedFile]) -> IonResult<()> {
    let top = || {
        let paths = files.iter().map(|file| file.repo_path);
        paths.filter(|path| !path.contains('/'))
    };
    let missing = if !top().any(|name| name == KEY) {
        Some("config.json")
    } else if !top().any(is_safetensors) {
        Some(".safetensors file")
    } else {
        None
    };
    if let Some(missing) = missing {
        return Err(IonError::validation(format!(
            "{repo_id} is not an MLX model ion can run: it has no {missing} at its top level."
        )));
    }

    let mut sets: BTreeMap<_, (BTreeSet<u32>, usize)> = BTreeMap::new();
    for (base, number, count) in top().filter_map(shard) {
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
        return Err(IonError::upstream(format!(
            "{repo_id} is missing {base}-{gap:0digits$}-of-{count}.safetensors (weight file {place} of {total}) on Hugging Face.{unchanged} Try again later."
        ), true));
    }

    let mut first = BTreeMap::new();
    for name in files.iter().map(|file| file.repo_path) {
        if let Some(one) = first.insert(name.to_lowercase(), name) {
            return Err(IonError::validation(format!(
                "{repo_id} lists {one} and {name}, whose names differ only in upper and lower case. ion cannot keep both in an MLX model. Choose another repository."
            )));
        }
    }
    Ok(())
}

/// Refuse to start the model folder `model` while an update of it is cut off,
/// and one without its `config.json`, as an unfinished download is.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only MLX's launch uses it
pub(crate) fn refuse_incomplete(model: &Path) -> IonResult<()> {
    if !model.is_dir() || (!switch::is_half_done(model) && model.join(KEY).is_file()) {
        return Ok(());
    }
    let name = model.file_name().unwrap_or(model.as_os_str());
    Err(IonError::validation(format!(
        "{} is not complete, so it cannot be started. Download it again, or delete it under Your models on Home.",
        name.to_string_lossy()
    )))
}
