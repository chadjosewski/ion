//! Which picture files (multimodal projectors) may belong to which listed
//! model. Repositories keep one beside its model or a folder above or below
//! it, often in several precisions and sometimes for several models. ion only
//! offers what it finds: a server gets a picture file when its setup names one.

use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::delete_plan::is_delete_staging;
use super::{is_ion_repo_dir, is_projector, model_file_name, split_shard, LocalModel, ModelEntry};
use crate::model_context::picture::{self, Facts, Gguf};

/// The picture files that may belong to a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PictureFiles {
    /// The likeliest first. Empty when there is none. A file whose width is
    /// known to be another than the model's is left out.
    pub files: Vec<PictureFile>,
    /// The path of the one ion would choose. None when nothing says that one
    /// of `files` belongs to this model.
    pub guess: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PictureFile {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    /// Both headers were read and the widths are the same. False means that
    /// ion cannot tell, not that the file does not fit.
    pub fits: bool,
}

/// How a picture file's name relates to a model's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Name {
    /// It names something else.
    Other,
    /// It names no model, as `mmproj-F16.gguf`.
    None,
    /// One name continues the other.
    Longer,
    Same,
}

struct Projector {
    file: PictureFile,
    path: PathBuf,
    name: Named,
    width: Option<u64>,
}

struct Candidate<'a> {
    projector: &'a Projector,
    fits: bool,
    name: Name,
    /// Whether nothing speaks against choosing it.
    likely: bool,
}

/// The picture files for each of `models`, in their order: None for an entry
/// that is no complete GGUF model.
pub(super) fn find(dir: &Path, models: &[ModelEntry]) -> Vec<Option<PictureFiles>> {
    with_candidates(dir, models, |candidates| PictureFiles {
        guess: candidates
            .first()
            .filter(|best| best.likely)
            .map(|best| best.projector.file.path.clone()),
        files: candidates
            .iter()
            .map(|candidate| PictureFile {
                fits: candidate.fits,
                ..candidate.projector.file.clone()
            })
            .collect(),
    })
}

/// The names of the listed models that may need the file at `path`, when it is
/// a picture file: those its name fits, or, when it fits none, every model it
/// is offered to.
pub(super) fn needed_by(dir: &Path, path: &Path, models: &[ModelEntry]) -> Vec<String> {
    if projector_facts(path).is_none() {
        return Vec::new();
    }
    let offered: Vec<Option<Name>> = with_candidates(dir, models, |candidates| {
        candidates
            .iter()
            .find(|candidate| candidate.projector.path == path)
            .map(|candidate| candidate.name)
    })
    .into_iter()
    .map(Option::flatten)
    .collect();
    let named = offered.iter().flatten().any(|name| *name > Name::Other);
    models
        .iter()
        .zip(offered)
        .filter(|(_, name)| name.is_some_and(|name| !named || name > Name::Other))
        .map(|(model, _)| model.name.clone())
        .collect()
}

/// The picture files that may belong to one of the listed models at `models`,
/// an incomplete one too, whichever ion would choose. In `dir`, as discovery
/// names them.
pub(super) fn wanted<'a>(dir: &Path, models: impl Iterator<Item = &'a Path>) -> BTreeSet<PathBuf> {
    // An incomplete model gets a picture file once it is whole.
    let whole = |path: &Path| {
        let (name, partial) = model_file_name(path.file_name()?.to_str()?);
        if partial && is_partial_projector(name) {
            return None;
        }
        Some(ModelEntry::ready(LocalModel {
            name: String::new(),
            path: path.with_file_name(name).to_string_lossy().into_owned(),
            size_bytes: 0,
        }))
    };
    let models: Vec<ModelEntry> = models.filter_map(whole).collect();
    let found = with_candidates(dir, &models, |candidates| {
        let paths = candidates.iter().map(|found| found.projector.path.clone());
        paths.collect::<Vec<_>>()
    });
    found.into_iter().flatten().flatten().collect()
}

fn with_candidates<T>(
    dir: &Path,
    models: &[ModelEntry],
    answer: impl Fn(&[Candidate]) -> T,
) -> Vec<Option<T>> {
    // A projector whose name does not say so is listed as a model.
    let ready: Vec<Option<&Path>> = models
        .iter()
        .map(|model| {
            let path = Path::new(&model.path);
            let projector = || {
                (model.context_length.is_none() || says_projector(path))
                    && projector_facts(path).is_some()
            };
            (model.incomplete.is_none() && is_gguf(path) && !projector()).then_some(path)
        })
        .collect();
    let mut folders: BTreeMap<PathBuf, Vec<Projector>> = BTreeMap::new();
    // By the folder a model is in: many models may share a large one.
    let mut around: BTreeMap<&Path, Vec<PathBuf>> = BTreeMap::new();
    for own in ready.iter().flatten().filter_map(|path| path.parent()) {
        if around.contains_key(own) {
            continue;
        }
        let near = folders_around(dir, own);
        for folder in &near {
            if !folders.contains_key(folder) {
                folders.insert(folder.clone(), projectors_in(folder, &ready));
            }
        }
        around.insert(own, near);
    }
    let near: Vec<&[PathBuf]> = ready
        .iter()
        .map(|path| {
            let own = path.and_then(Path::parent);
            own.map_or(&[][..], |own| &around[own])
        })
        .collect();
    let names: Vec<Option<Named>> = ready
        .iter()
        .map(|path| Some(Named::of(path.as_ref()?.file_name()?.to_str()?)))
        .collect();
    // The models folder holds every repository, so there, and between it and
    // a repository, only a name ties a picture file to a model.
    let by_name = |model: &Path, folder: &Path| {
        let own = model.parent();
        own != Some(folder) && (own == Some(dir) || folder == dir)
    };
    let widths: Vec<Option<u64>> = ready
        .iter()
        .zip(&near)
        .map(|(path, near)| {
            let any = near.iter().any(|folder| !folders[folder].is_empty());
            path.filter(|_| any).and_then(width)
        })
        .collect();

    ready
        .iter()
        .enumerate()
        .map(|(at, path)| {
            let (path, name) = (path.as_ref()?, names[at].as_ref()?);
            let mut found = Vec::new();
            for (step, folder) in near[at].iter().enumerate() {
                let by_name_only = by_name(path, folder);
                let shared = folder == dir;
                for projector in &folders[folder] {
                    let fits = match (projector.width, widths[at]) {
                        (Some(gives), Some(takes)) if gives != takes => continue,
                        (gives, takes) => gives.is_some() && takes.is_some(),
                    };
                    let relation = projector.name.relation(name);
                    let others = || {
                        names
                            .iter()
                            .enumerate()
                            .filter(|(other, _)| *other != at)
                            .filter_map(|(other, name)| Some((other, name.as_ref()?)))
                    };
                    let of_another = || {
                        others().any(|(other, other_name)| {
                            near[other].contains(folder)
                                && projector.name.relation(other_name) == Name::Same
                        })
                    };
                    let offered = match relation {
                        Name::Same | Name::Longer => true,
                        _ if by_name_only => false,
                        Name::None => true,
                        Name::Other => !shared || (fits && !of_another()),
                    };
                    if !offered {
                        continue;
                    }
                    // A file that names no model is this one's when no other
                    // model near it could be meant.
                    let alone = || {
                        others().all(|(other, other_name)| {
                            other_name.model == name.model
                                || !near[other].contains(folder)
                                || ready[other].is_some_and(|path| by_name(path, folder))
                                || matches!((projector.width, widths[other]), (Some(a), Some(b)) if a != b)
                        })
                    };
                    let likely = match relation {
                        Name::Same => true,
                        Name::Longer => !of_another(),
                        Name::None => (fits || !shared) && alone(),
                        Name::Other => false,
                    };
                    let order = (
                        Reverse(relation),
                        step,
                        projector.name.bits.abs_diff(name.bits),
                        projector.name.brain,
                        projector.path.clone(),
                    );
                    found.push((
                        order,
                        Candidate {
                            projector,
                            fits,
                            name: relation,
                            likely,
                        },
                    ));
                }
            }
            found.sort_by(|a, b| a.0.cmp(&b.0));
            let found: Vec<Candidate> = found.into_iter().map(|(_, found)| found).collect();
            Some(answer(&found))
        })
        .collect()
}

/// The folders the picture file of a model in `own` may be in, the nearest
/// first: `own`, the one above within the models folder, and those directly
/// below. A folder ion downloads a repository into holds nothing else, so
/// there also every folder above `own` and those directly below them.
fn folders_around(dir: &Path, own: &Path) -> Vec<PathBuf> {
    let repo = own
        .strip_prefix(dir)
        .ok()
        .and_then(|below| below.components().next())
        .filter(|first| first.as_os_str().to_str().is_some_and(is_ion_repo_dir))
        .map(|first| dir.join(first));
    let within: Vec<&Path> = own
        .ancestors()
        .skip(1)
        .take_while(|above| repo.as_ref().is_some_and(|repo| above.starts_with(repo)))
        .collect();
    let mut folders = vec![own.to_path_buf()];
    if own != dir {
        folders.extend(
            own.parent()
                .filter(|above| above.starts_with(dir))
                .map(Path::to_path_buf),
        );
    }
    folders.extend(within.iter().skip(1).map(|above| above.to_path_buf()));
    for folder in std::iter::once(own).chain(within) {
        for below in folders_below(folder) {
            if !folders.contains(&below) {
                folders.push(below);
            }
        }
    }
    folders
}

/// The folders directly in `folder`, by name.
fn folders_below(folder: &Path) -> Vec<PathBuf> {
    // Only a link needs a look at what it leads to. A look at every file
    // takes long in a large folder.
    let is_folder = |entry: &fs::DirEntry| {
        entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()))
    };
    let below = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut below: Vec<PathBuf> = below
        .filter(|entry| !entry.file_name().to_str().is_some_and(is_delete_staging))
        .filter(is_folder)
        .map(|entry| entry.path())
        .collect();
    below.sort();
    below
}

/// Whether a file of this name is taken for a picture file before its header
/// can be read.
pub(super) fn is_named_picture_file(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.ends_with(".gguf") && lower.contains("mmproj")
}

/// Whether the partial download of the file `file_name` is a projector's, by
/// its name alone: it need not hold a whole header yet. A split one keeps its
/// place in its set.
pub(crate) fn is_partial_projector(file_name: &str) -> bool {
    is_projector(file_name)
        || (is_named_picture_file(file_name)
            && split_shard(file_name).is_none_or(|shard| shard.total == 1))
}

/// Whether the finished file at `path`, called `file_name`, is a projector and
/// so no model of its own. Where `mmproj` stands further in, a model may be
/// called so too, and the header decides.
pub(crate) fn is_whole_projector(path: &Path, file_name: &str) -> bool {
    is_projector(file_name) || (is_partial_projector(file_name) && projector_facts(path).is_some())
}

/// A picture file of a repository, as `rank` puts them in order.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Ranked<'a> {
    pub(super) path: &'a str,
    /// Its name ties it to the model.
    pub(super) named: bool,
    /// Nothing speaks against choosing it.
    pub(super) likely: bool,
}

/// `find` for files that are not downloaded yet, all by their paths in one
/// repository: those of `pictures` it would find for the model files `taken`
/// once they are in the repository's folder, the likeliest first. `models`
/// are all model files of the repository. Only names and folders can tell.
pub(super) fn rank<'a>(taken: &[&str], models: &[&str], pictures: &[&'a str]) -> Vec<Ranked<'a>> {
    let mut ranked: Vec<_> = pictures
        .iter()
        .filter_map(|&path| {
            let picture = Named::of(file_name(path));
            let of_taken = |&model: &&str| {
                let step = steps(model, path)?;
                let name = Named::of(file_name(model));
                let relation = picture.relation(&name);
                let mut others = models
                    .iter()
                    .filter(|&&other| other != model && steps(other, path).is_some())
                    .map(|other| Named::of(file_name(other)));
                let likely = match relation {
                    Name::Same => true,
                    Name::Longer => !others.any(|other| picture.relation(&other) == Name::Same),
                    Name::None => others.all(|other| other.model == name.model),
                    Name::Other => false,
                };
                let order = (
                    Reverse(relation),
                    step,
                    picture.bits.abs_diff(name.bits),
                    picture.brain,
                );
                Some((order, relation, likely))
            };
            let best = taken.iter().filter_map(of_taken);
            let (order, relation, likely) = best.min_by(|a, b| a.0.cmp(&b.0))?;
            let ranked = Ranked {
                path,
                named: relation > Name::Other,
                likely,
            };
            Some(((order, path), ranked))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    ranked.into_iter().map(|(_, ranked)| ranked).collect()
}

/// How far `folders_around` looks from the model at `model` to come to the
/// folder of `picture`, both paths in one repository. None when it does not.
fn steps(model: &str, picture: &str) -> Option<usize> {
    let folders = |path: &str| -> Vec<String> {
        let mut parts: Vec<String> = path.split('/').map(str::to_string).collect();
        parts.pop();
        parts
    };
    let (own, at) = (folders(model), folders(picture));
    if own.starts_with(&at) {
        return Some(own.len() - at.len());
    }
    let (_, above) = at.split_last()?;
    let up = || own.len() - above.len();
    own.starts_with(above).then(|| own.len() + 1 + up())
}

/// The file name in a repository path.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The precision a file name states, as it is usually written: `Q8_0`.
pub(super) fn stated_precision(path: &str) -> Option<String> {
    Named::of(file_name(path)).stated
}

fn is_gguf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"))
}

fn says_projector(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().contains("mmproj"))
}

/// The header of the file at `path`, when it is a whole projector.
fn projector_facts(path: &Path) -> Option<Facts> {
    match picture::read(path) {
        Ok(Gguf::Read(facts)) if facts.pictures || facts.sound => Some(facts),
        _ => None,
    }
}

/// Whether the header of the file at `path` says that it is a projector.
pub(super) fn is_projector_file(path: &Path) -> bool {
    projector_facts(path).is_some()
}

/// Whether the file at `path` is a picture file the engine could load: the
/// only ones pairing finds. Without its kind the engine loads none.
pub(super) fn is_picture_file(path: &Path) -> bool {
    picture_facts(path).is_some()
}

fn picture_facts(path: &Path) -> Option<Facts> {
    projector_facts(path).filter(|facts| facts.pictures && facts.kind.is_some())
}

fn width(model: &Path) -> Option<u64> {
    match picture::read(model) {
        Ok(Gguf::Read(facts)) => facts.width,
        _ => None,
    }
}

/// The picture files in `folder` that the engine could load. The `models`
/// need no second look.
fn projectors_in(folder: &Path, models: &[Option<&Path>]) -> Vec<Projector> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let path = entry.path();
            if !is_gguf(&path) || models.contains(&Some(path.as_path())) {
                return None;
            }
            let facts = picture_facts(&path)?;
            let name = path.file_name()?.to_str()?.to_string();
            Some(Projector {
                name: Named::of(&name),
                file: PictureFile {
                    name,
                    path: path.to_string_lossy().into_owned(),
                    size_bytes: fs::metadata(&path).ok()?.len(),
                    fits: false,
                },
                width: facts.width,
                path,
            })
        })
        .collect()
}

/// What a file name says: the model, and the precision at its end.
#[derive(Debug, PartialEq, Eq)]
struct Named {
    model: String,
    bits: u32,
    /// Stored as bf16, which fewer graphics cards compute with than f16.
    brain: bool,
    /// The precision in capitals, when the name states one.
    stated: Option<String>,
}

impl Named {
    fn of(file_name: &str) -> Self {
        let lower = file_name.to_ascii_lowercase();
        let mut rest = match split_shard(&lower) {
            Some(shard) => shard.base,
            None => lower.strip_suffix(".gguf").unwrap_or(&lower),
        };
        const BETWEEN: [char; 4] = ['-', '.', '_', ' '];
        if let Some(after) = rest.strip_prefix("mmproj") {
            if after.is_empty() || after.starts_with(BETWEEN) {
                rest = after.trim_start_matches(BETWEEN);
            }
        }
        // Halfway for a name that does not say.
        let (mut bits, mut brain) = (8, false);
        let mut stated = None;
        loop {
            // "q4_k_m" is one word, and so is the "f16" of "model_f16".
            let word = [&BETWEEN[..2], &BETWEEN[..]]
                .into_iter()
                .find_map(|between| {
                    let at = rest.rfind(between).map_or(0, |at| at + 1);
                    let word = &rest[at..];
                    let precision = precision(word);
                    (precision.is_some() || matches!(word, "mmproj" | "ud" | "i1" | "vision"))
                        .then_some((at, word, precision))
                });
            let Some((at, word, precision)) = word else {
                break;
            };
            if let Some(found) = precision.filter(|_| stated.is_none()) {
                (bits, brain) = (found, word.starts_with("bf"));
                stated = Some(word.to_ascii_uppercase());
            }
            rest = rest[..at].trim_end_matches(BETWEEN);
        }
        Self {
            model: if rest == "model" { "" } else { rest }.to_string(),
            bits,
            brain,
            stated,
        }
    }

    /// How this picture file's name relates to the model file named `model`.
    fn relation(&self, model: &Named) -> Name {
        let continues = |long: &str, short: &str| {
            !short.is_empty()
                && long
                    .strip_prefix(short)
                    .is_some_and(|rest| rest.starts_with(['-', '.', '_', ' ']))
        };
        if self.model.is_empty() {
            Name::None
        } else if self.model == model.model {
            Name::Same
        } else if continues(&self.model, &model.model) || continues(&model.model, &self.model) {
            Name::Longer
        } else {
            Name::Other
        }
    }
}

/// The bits of a precision as file names write it: `q4_k_m`, `iq3_xs`,
/// `f16`, `bf16`, `int4`.
fn precision(word: &str) -> Option<u32> {
    let digits = word.find(|c: char| c.is_ascii_digit())?;
    let (kind, rest) = word.split_at(digits);
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let known = matches!(kind, "q" | "iq" | "tq" | "f" | "bf" | "fp" | "int" | "mxfp");
    let whole = rest[end..].is_empty() || rest[end..].starts_with('_');
    (known && whole).then(|| rest[..end].parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::super::test_dirs::TempDir;
    use super::super::LocalModel;
    use super::*;
    use crate::model_context::picture::fixtures::{gguf, model, projector, Value};

    /// A models folder with `files`, each a path and what it is: "m8" is a
    /// model of width 8, "p8" its projector, anything else is written as it
    /// is. Every file that is no projector is listed, as discovery does.
    struct Folder {
        dir: TempDir,
        listed: Vec<ModelEntry>,
    }

    impl Folder {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = TempDir::new("picture-files");
            let mut listed = Vec::new();
            for (at, what) in files {
                let path = dir.path().join(at);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                let width = what[1..].parse();
                let bytes = match (&what[..1], width) {
                    ("m", Ok(width)) => model(width),
                    ("p", Ok(width)) => projector(width.into()),
                    _ => what.as_bytes().to_vec(),
                };
                fs::write(&path, bytes).unwrap();
                let name = path.file_name().unwrap().to_str().unwrap();
                if !is_whole_projector(&path, name) {
                    listed.push(ModelEntry::ready(LocalModel {
                        name: name.trim_end_matches(".gguf").into(),
                        path: path.to_string_lossy().into_owned(),
                        size_bytes: 1,
                    }));
                }
            }
            Self { dir, listed }
        }

        /// The names found for the first listed model, "=" before one whose
        /// width is known to fit, and the name of the guess.
        fn first(&self) -> (Vec<String>, Option<String>) {
            self.found(0)
        }

        fn found(&self, model: usize) -> (Vec<String>, Option<String>) {
            let found = find(self.dir.path(), &self.listed).remove(model).unwrap();
            let guess = found.guess.map(|guess| {
                let file = found.files.iter().find(|file| file.path == guess);
                file.expect("the guess is one of the files").name.clone()
            });
            let names = found.files.iter().map(|file| {
                assert_eq!(fs::metadata(&file.path).unwrap().len(), file.size_bytes);
                format!("{}{}", if file.fits { "=" } else { "" }, file.name)
            });
            (names.collect(), guess)
        }
    }

    fn some(name: &str) -> Option<String> {
        Some(name.into())
    }

    /// The layouts published repositories use.
    #[test]
    fn a_picture_file_is_found_beside_its_model_and_one_folder_up_or_down() {
        for (model, picture) in [
            // ggml-org, bartowski, unsloth, moondream, LLaVA.
            (
                "r/SmolVLM-256M-Instruct-Q8_0.gguf",
                "r/mmproj-SmolVLM-256M-Instruct-Q8_0.gguf",
            ),
            (
                "r/google_gemma-3-4b-it-Q4_K_M.gguf",
                "r/mmproj-google_gemma-3-4b-it-f16.gguf",
            ),
            ("r/gemma-3-4b-it-UD-Q4_K_XL.gguf", "r/mmproj-BF16.gguf"),
            (
                "r/moondream2-text-model-f16.gguf",
                "r/mmproj-moondream2-f16.gguf",
            ),
            ("r/ggml-model-q4_k.gguf", "r/mmproj-model-f16.gguf"),
            (
                "r/moondream2-text-model-f16.gguf",
                "r/moondream2-mmproj-f16.gguf",
            ),
            // A split quant in a folder of its own, the projector above.
            (
                "r/UD-Q4_K_XL/Big-UD-Q4_K_XL-00001-of-00002.gguf",
                "r/mmproj-F16.gguf",
            ),
            ("r/Big-Q4_K_M.gguf", "r/mmproj/mmproj-F16.gguf"),
            // Below an owner's folder.
            ("o/r/Q8/Big-Q8_0.gguf", "o/r/mmproj-Big-f16.gguf"),
        ] {
            let folder = Folder::new(&[(model, "m8"), (picture, "p8")]);
            let name = picture.rsplit('/').next().unwrap();
            assert_eq!(
                folder.first(),
                (vec![format!("={name}")], some(name)),
                "{model}"
            );
        }
        // Two folders away is another repository's, and none is none.
        for files in [
            &[("a/b/c/x-Q8_0.gguf", "m8"), ("a/mmproj-x-f16.gguf", "p8")][..],
            &[("a/x-Q8_0.gguf", "m8"), ("a/b/c/mmproj-x-f16.gguf", "p8")],
            &[("a/x-Q8_0.gguf", "m8")],
        ] {
            assert_eq!(Folder::new(files).first(), (vec![], None));
        }
    }

    #[test]
    fn a_picture_file_is_found_in_a_linked_folder_below() {
        let folder = Folder::new(&[("r/a-Q4_K_M.gguf", "m8"), ("r/a-Q8_0.gguf", "m8")]);
        let elsewhere = TempDir::new("picture-files-linked");
        fs::write(elsewhere.path().join("mmproj-F16.gguf"), projector(8)).unwrap();
        let link = folder.dir.path().join("r").join("mmproj");
        super::super::delete_plan::tests::link_folder(elsewhere.path(), &link);
        for model in [0, 1] {
            let found = (vec!["=mmproj-F16.gguf".into()], some("mmproj-F16.gguf"));
            assert_eq!(folder.found(model), found);
        }
    }

    #[test]
    fn several_precisions_are_all_offered_the_closest_to_the_models_first() {
        let pictures = [
            ("r/mmproj-BF16.gguf", "p8"),
            ("r/mmproj-F16.gguf", "p8"),
            ("r/mmproj-F32.gguf", "p8"),
            ("r/mmproj-Q8_0.gguf", "p8"),
        ];
        let order = |model: &str| {
            let mut files = vec![(model, "m8")];
            files.extend(pictures);
            Folder::new(&files).first().0
        };
        assert_eq!(
            order("r/x-Q4_K_M.gguf"),
            [
                "=mmproj-Q8_0.gguf",
                "=mmproj-F16.gguf",
                "=mmproj-BF16.gguf",
                "=mmproj-F32.gguf"
            ]
        );
        assert_eq!(
            order("r/x-f16.gguf")[..2],
            ["=mmproj-F16.gguf", "=mmproj-BF16.gguf"]
        );
    }

    #[test]
    fn a_name_decides_between_several_models_in_one_folder() {
        let folder = Folder::new(&[
            ("r/a-2b-Q4_K_M.gguf", "m8"),
            ("r/b-2b-Q4_K_M.gguf", "m8"),
            ("r/mmproj-a-2b-f16.gguf", "p8"),
            ("r/mmproj-b-2b-f16.gguf", "p8"),
        ]);
        // The other's file could be used too, so it is shown after its own.
        for (model, own, other) in [(0, "a", "b"), (1, "b", "a")] {
            let name = |model| format!("mmproj-{model}-2b-f16.gguf");
            let files = vec![format!("={}", name(own)), format!("={}", name(other))];
            assert_eq!(folder.found(model), (files, Some(name(own))));
        }
        // Without a name in the file, only a width can say whose it is.
        let shared = |other| {
            Folder::new(&[
                ("r/a-Q4_K_M.gguf", "m8"),
                ("r/b-Q4_K_M.gguf", other),
                ("r/mmproj-F16.gguf", "p8"),
            ])
        };
        let file = || vec!["=mmproj-F16.gguf".to_string()];
        assert_eq!(shared("m8").first(), (file(), None));
        assert_eq!(shared("m16").first(), (file(), some("mmproj-F16.gguf")));
        assert_eq!(shared("m16").found(1), (vec![], None));
        // Two precisions of one model are one model.
        let quants = Folder::new(&[
            ("r/a-Q4_K_M.gguf", "m8"),
            ("r/a-Q8_0.gguf", "m8"),
            ("r/mmproj-F16.gguf", "p8"),
        ]);
        assert_eq!(quants.first(), (file(), some("mmproj-F16.gguf")));
        // A name that goes on is another model's when that one is there.
        let longer = |second| {
            Folder::new(&[
                ("r/a-Q4_K_M.gguf", "m8"),
                (second, "m8"),
                ("r/mmproj-a-chat-f16.gguf", "p8"),
            ])
        };
        let files = vec!["=mmproj-a-chat-f16.gguf".to_string()];
        let guess = some("mmproj-a-chat-f16.gguf");
        assert_eq!(longer("r/b-Q8_0.gguf").first(), (files.clone(), guess));
        assert_eq!(longer("r/a-chat-Q8_0.gguf").first(), (files, None));
        // A file named for something else is offered, never chosen.
        let other = Folder::new(&[("r/a-Q4_K_M.gguf", "m8"), ("r/mmproj-z-f16.gguf", "p8")]);
        assert_eq!(other.first(), (vec!["=mmproj-z-f16.gguf".into()], None));
    }

    #[test]
    fn beside_other_repositories_only_a_name_ties_a_picture_file_to_a_model() {
        // In the models folder itself, and between it and a repository.
        let root = Folder::new(&[
            ("a-Q4_K_M.gguf", "m8"),
            ("mmproj-a-f16.gguf", "p8"),
            ("r/mmproj-F16.gguf", "p8"),
            ("r/mmproj-z-f16.gguf", "p8"),
            ("r/b-Q4_K_M.gguf", "m8"),
        ]);
        let own = "mmproj-a-f16.gguf";
        assert_eq!(root.first(), (vec![format!("={own}")], some(own)));
        assert_eq!(root.found(1).1, some("mmproj-F16.gguf"));
        assert!(!root.found(1).0.contains(&format!("={own}")));
        // One without a name, in the models folder, is offered to the models
        // there, and chosen only when it is known to fit.
        let loose = |model| {
            Folder::new(&[
                ("a-Q4_K_M.gguf", model),
                ("mmproj-F16.gguf", "p8"),
                ("r/b-Q4_K_M.gguf", "m8"),
            ])
        };
        let name = "mmproj-F16.gguf";
        assert_eq!(loose("m8").first(), (vec![format!("={name}")], some(name)));
        assert_eq!(loose("?").first(), (vec![name.into()], None));
        assert_eq!(loose("m8").found(1), (vec![], None));
    }

    #[test]
    fn only_a_whole_projector_that_may_fit_is_found() {
        let folder = Folder::new(&[
            ("r/a-Q4_K_M.gguf", "m8"),
            ("r/mmproj-a-f16.gguf", "p16"),
            ("r/mmproj-model.gguf", "m8"),
            ("r/mmproj-text.gguf", "not a model"),
            ("r/mmproj-cut.gguf", "p8"),
            ("r/mmproj-part.gguf.part", "p8"),
            // What a delete that was cut off left behind.
            ("r/.ion-llm-delete-1-0/mmproj-a-f16.gguf", "p8"),
        ]);
        // The engine loads no projector that does not say its kind.
        let kindless = gguf(
            &[("clip.has_vision_encoder", Value::On)],
            &[("mm.input_projection.weight", &[8, 2])],
        );
        fs::write(folder.dir.path().join("r/mmproj-kindless.gguf"), kindless).unwrap();
        let cut = folder.dir.path().join("r/mmproj-cut.gguf");
        let bytes = fs::read(&cut).unwrap();
        fs::write(&cut, &bytes[..bytes.len() - 1]).unwrap();
        assert_eq!(folder.first(), (vec![], None));
        // A header that does not give a width leaves the question open.
        let unclear = Folder::new(&[("r/a-Q4_K_M.gguf", "?"), ("r/mmproj-a-f16.gguf", "p8")]);
        assert_eq!(
            unclear.first(),
            (vec!["mmproj-a-f16.gguf".into()], some("mmproj-a-f16.gguf"))
        );
    }

    /// Discovery lists a projector whose name does not say so as a model: it
    /// gets no picture files, and its own model finds it.
    #[test]
    fn a_projector_listed_as_a_model_is_its_models_picture_file() {
        let folder = Folder::new(&[
            ("r/moondream2-text-model-f16.gguf", "m8"),
            ("r/moondream2-vision-f16.gguf", "p8"),
        ]);
        let name = "moondream2-vision-f16.gguf";
        assert_eq!(folder.first(), (vec![format!("={name}")], some(name)));
        assert_eq!(find(folder.dir.path(), &folder.listed)[1], None);
        let mut incomplete = folder.listed;
        incomplete[0].incomplete = Some("missing shard 2 of 3".into());
        assert_eq!(find(folder.dir.path(), &incomplete), [None, None]);
    }

    #[test]
    fn a_picture_file_is_needed_by_each_model_it_may_belong_to() {
        let folder = Folder::new(&[
            ("r/a-Q4_K_M.gguf", "m8"),
            ("r/a-Q8_0.gguf", "m8"),
            ("r/b-Q8_0.gguf", "m8"),
            ("r/c-Q8_0.gguf", "m16"),
            ("r/a-mmproj-f16.gguf", "p8"),
            ("r/projector.mmproj.gguf", "p8"),
            ("s/a-Q4_K_M.gguf", "m8"),
            ("t/d-Q8_0.gguf", "?"),
            ("t/z-mmproj-f16.gguf", "p8"),
        ]);
        let needed = |at: &str| {
            needed_by(
                folder.dir.path(),
                &folder.dir.path().join(at),
                &folder.listed,
            )
        };
        assert_eq!(needed("r/a-mmproj-f16.gguf"), ["a-Q4_K_M", "a-Q8_0"]);
        // Its name fits no model, so it may be that of each it is offered to:
        // the width leaves out c, and s is another repository.
        let any = ["a-Q4_K_M", "a-Q8_0", "b-Q8_0"];
        assert_eq!(needed("r/projector.mmproj.gguf"), any);
        // Also where ion cannot tell whether the two fit.
        assert_eq!(needed("t/z-mmproj-f16.gguf"), ["d-Q8_0"]);
        // A model is nobody's picture file.
        assert!(needed("r/a-Q8_0.gguf").is_empty());
        assert!(needed("r/gone.gguf").is_empty());
    }

    #[test]
    fn a_file_name_gives_the_model_and_its_precision() {
        for (name, model, bits, brain) in [
            (
                "SmolVLM-256M-Instruct-Q8_0.gguf",
                "smolvlm-256m-instruct",
                8,
                false,
            ),
            (
                "mmproj-SmolVLM-256M-Instruct-f16.gguf",
                "smolvlm-256m-instruct",
                16,
                false,
            ),
            ("mmproj-BF16.gguf", "", 16, true),
            ("mmproj.gguf", "", 8, false),
            ("mmproj-model-f32.gguf", "", 32, false),
            ("gemma-3-4b-it-UD-IQ2_M.gguf", "gemma-3-4b-it", 2, false),
            ("Big-Q4_K_M-00001-of-00003.gguf", "big", 4, false),
            (
                "Qwen2.5-VL-7B-Instruct.Q4_K_M.gguf",
                "qwen2.5-vl-7b-instruct",
                4,
                false,
            ),
            (
                "Qwen2.5-VL-7B-Instruct.mmproj-fp16.gguf",
                "qwen2.5-vl-7b-instruct",
                16,
                false,
            ),
            ("mmproj_model_f16.gguf", "", 16, false),
            ("mmprojector.gguf", "mmprojector", 8, false),
        ] {
            let named = Named::of(name);
            assert_eq!(
                (named.model.as_str(), named.bits, named.brain),
                (model, bits, brain),
                "{name}"
            );
        }
    }

    /// `rank` promises before a download what `find` says after it: the same
    /// files in the same order, and the same guess.
    #[test]
    fn a_repositorys_paths_rank_as_the_downloaded_files_are_found() {
        for (first, rest, pictures) in [
            // The nearest precision, then f16 before bf16.
            (
                "M-Q4_K_M.gguf",
                &["M-Q8_0.gguf"][..],
                &["mmproj-F32.gguf", "mmproj-BF16.gguf", "mmproj-F16.gguf"][..],
            ),
            // The model's own name before none, and none before another's.
            (
                "Small-Q8_0.gguf",
                &["Large-Q8_0.gguf"],
                &[
                    "mmproj-Large-f16.gguf",
                    "mmproj-f16.gguf",
                    "mmproj-Small-f16.gguf",
                ],
            ),
            // A file without a model's name, and two models it could be for.
            (
                "Small-Q8_0.gguf",
                &["Large-Q8_0.gguf"],
                &["mmproj-f16.gguf"],
            ),
            // Only a file of the other model.
            (
                "Small-Q8_0.gguf",
                &["Large-Q8_0.gguf"],
                &["mmproj-Large-f16.gguf"],
            ),
            // A longer name, alone and beside the model it is for.
            ("M-Q4_K_M.gguf", &[], &["mmproj-M-Instruct-f16.gguf"]),
            (
                "M-Q4_K_M.gguf",
                &["M-Instruct-Q4_K_M.gguf"],
                &["mmproj-M-Instruct-f16.gguf"],
            ),
            // The nearer folder first; every folder of the repository.
            (
                "a/b/M-Q4_K_M.gguf",
                &["M-Q8_0.gguf"],
                &[
                    "mmproj-F16.gguf",
                    "a/mmproj-F16.gguf",
                    "a/b/mmproj-F16.gguf",
                ],
            ),
            (
                "a/b/M-Q4_K_M.gguf",
                &[],
                &[
                    "vision/mmproj-F16.gguf",
                    "a/v/mmproj-F16.gguf",
                    "a/b/c/mmproj-F16.gguf",
                ],
            ),
            (
                "M-Q4_K_M.gguf",
                &[],
                &["a/mmproj-F16.gguf", "mmproj-F16.gguf"],
            ),
            // Out of reach of both.
            ("a/M-Q4_K_M.gguf", &[], &["vision/old/mmproj-F16.gguf"]),
        ] {
            let models: Vec<&str> = [first].into_iter().chain(rest.iter().copied()).collect();
            let ranked = rank(&[first], &models, pictures);
            let at = |path: &str| format!("owner__repo/{path}");
            let files: Vec<(String, &str)> = models
                .iter()
                .map(|path| (at(path), "m8"))
                .chain(pictures.iter().map(|path| (at(path), "p8")))
                .collect();
            let files: Vec<(&str, &str)> =
                files.iter().map(|(at, what)| (&at[..], *what)).collect();
            let folder = Folder::new(&files);
            let found = find(folder.dir.path(), &folder.listed).remove(0).unwrap();
            let place = |path: &str| folder.dir.path().join(at(path));
            let promised: Vec<PathBuf> = ranked.iter().map(|ranked| place(ranked.path)).collect();
            let there: Vec<PathBuf> = found.files.iter().map(|f| (&f.path).into()).collect();
            assert_eq!(promised, there, "{first} {pictures:?}");
            let guess = ranked.first().filter(|best| best.likely);
            assert_eq!(
                guess.map(|best| place(best.path)),
                found.guess.map(PathBuf::from),
                "{first} {pictures:?}"
            );
        }
    }

    /// Only a folder of ion's downloads holds one repository; in any other,
    /// a picture file further away may be for anything.
    #[test]
    fn a_picture_file_further_away_is_found_only_in_a_downloaded_repository() {
        for (repo, found) in [("owner__repo", true), ("my-models", false)] {
            let model = format!("{repo}/a/b/M-Q4_K_M.gguf");
            for picture in ["mmproj-F16.gguf", "vision/mmproj-F16.gguf"] {
                let picture = format!("{repo}/{picture}");
                let folder = Folder::new(&[(&model, "m8"), (&picture, "p8")]);
                let guess = found.then(|| "mmproj-F16.gguf".to_string());
                assert_eq!(folder.first().1, guess, "{picture}");
            }
        }
    }
}
