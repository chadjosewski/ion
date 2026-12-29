//! Which files on disk are one model, and which model files a server loads:
//! the one rule for discovery, the delete plan, `model_usage` and the delete
//! refusal.

use std::fs;
use std::path::{Path, PathBuf};

use super::delete_plan::is_folder_weight;
use super::{is_partial_projector, model_file_name, split_shard};
use crate::engine::launch::{as_read, EnvChange, Resolved};

/// The model a file is part of. Files with one id are one model, and a
/// delete of it removes them together.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ModelId {
    /// A split GGUF set: its folder, base name and shard count.
    Split {
        folder: PathBuf,
        base: String,
        total: u32,
    },
    /// Any other model: its file or folder.
    Single(PathBuf),
}

/// The model `path` is part of, by its name alone. A partial download
/// (`<name>.gguf.part`) is part of the model it becomes, except a vision
/// projector's, which is listed, and deleted, on its own.
pub(crate) fn model_id(path: &Path) -> ModelId {
    let single = || ModelId::Single(path.to_path_buf());
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return single();
    };
    let (model, partial) = model_file_name(name);
    let gguf = model.to_ascii_lowercase().ends_with(".gguf");
    if partial && (is_partial_projector(model) || !gguf) {
        return single();
    }
    match split_shard(model) {
        Some(shard) => ModelId::Split {
            folder: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            base: shard.base.to_string(),
            total: shard.total,
        },
        None => ModelId::Single(path.with_file_name(model)),
    }
}

/// `path` as named, links to its folder followed, and the file it leads to.
fn places(path: &Path) -> [PathBuf; 2] {
    let named = match (path.parent().map(fs::canonicalize), path.file_name()) {
        (Some(Ok(folder)), Some(name)) => folder.join(name),
        _ => path.to_path_buf(),
    };
    let target = fs::canonicalize(path).unwrap_or_else(|_| named.clone());
    [named, target]
}

/// Whether two paths name one model: they have one `model_id`, or the files
/// they lead to do.
fn same_model(a: &Path, b: &Path) -> bool {
    let b = places(b).map(|path| model_id(&path));
    places(a).iter().any(|path| b.contains(&model_id(path)))
}

/// Whether deleting the model folder `target` removes `file`, one of its
/// top-level weights. A link to a folder loses only the link, so none of the
/// folder's files is in its way.
fn goes_with_folder(file: &Path, target: &Path) -> bool {
    if !fs::symlink_metadata(target).is_ok_and(|meta| meta.is_dir()) {
        return false;
    }
    let Ok(folder) = fs::canonicalize(target) else {
        return false;
    };
    let places = match file.file_name() {
        Some(name) if !file.is_absolute() => vec![folder.join(name)],
        _ => places(file).to_vec(),
    };
    places.iter().any(|path| {
        path.parent() == Some(&folder)
            && fs::symlink_metadata(path).is_ok_and(|meta| is_folder_weight(path, &meta))
    })
}

/// Whether deleting the model at `target` takes `file`, from `loaded_files`
/// or a preset: it is part of that model, or a weight in that model folder. A
/// relative `file` is one whose folder is not known: it counts for every
/// model, and every model folder, that has a file of its name. Upper and lower
/// case are one, except in a folder on a disk that tells them apart.
pub(crate) fn is_part_of(file: &Path, target: &Path) -> bool {
    if goes_with_folder(file, target) {
        return true;
    }
    if file.is_absolute() {
        return same_model(file, target);
    }
    let name = |path: &Path| {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        Some(model_id(Path::new(&name)))
    };
    name(file).is_some_and(|id| name(target) == Some(id))
}

/// How an option takes its files.
#[derive(Clone, Copy, PartialEq)]
enum Takes {
    /// One file; the last one given counts.
    One,
    /// Files separated by commas; each one given counts.
    List,
    /// A list of `file:scale`.
    Scaled,
}

/// The options that take a local weight file, each with the environment
/// variables llama-server also reads it from, an older build's name first:
/// llama-server's, with `--model-vocoder` of older builds, then those only
/// `mlx_lm.server` has.
const FILE_OPTIONS: [(&[&str], Takes, &[&str]); 11] = [
    (&["-m", "--model"], Takes::One, &["LLAMA_ARG_MODEL"]),
    (
        &["--spec-draft-model", "-md", "--model-draft"],
        Takes::One,
        &["LLAMA_ARG_MODEL_DRAFT", "LLAMA_ARG_SPEC_DRAFT_MODEL"],
    ),
    (&["-mm", "--mmproj"], Takes::One, &["LLAMA_ARG_MMPROJ"]),
    (&["-mv", "--model-vocoder"], Takes::One, &[]),
    (&["--ple", "--shard"], Takes::List, &["LLAMA_ARG_SHARD"]),
    (&["--lora"], Takes::List, &[]),
    (&["--lora-scaled"], Takes::Scaled, &[]),
    (&["--control-vector"], Takes::List, &[]),
    (&["--control-vector-scaled"], Takes::Scaled, &[]),
    (&["--draft-model"], Takes::One, &[]),
    (&["--adapter-path"], Takes::One, &[]),
];

/// The local model files a server's command line loads, each as an absolute
/// path when `cwd`, the server's working folder, is known.
pub(crate) fn loaded_files(cmd: &[String], cwd: Option<&Path>) -> Vec<PathBuf> {
    located(named_files(cmd), cwd)
}

/// The files a command line names, each with the index of its option.
fn named_files(cmd: &[String]) -> Vec<(usize, String)> {
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut words = cmd.iter();
    while let Some(word) = words.next() {
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word.as_str(), None),
        };
        let name = as_read(name);
        // A model name may look like an option: `--alias -m` names no file.
        if matches!(name.as_str(), "-a" | "--alias") {
            if inline.is_none() {
                words.next();
            }
            continue;
        }
        let Some(option) = FILE_OPTIONS
            .iter()
            .position(|(names, ..)| names.contains(&name.as_str()))
        else {
            continue;
        };
        let Some(value) = inline.or_else(|| words.next().map(String::as_str)) else {
            break;
        };
        // Python's `-m mlx_lm.server` and `-m mlx_lm server` name a module.
        if name == "-m" && matches!(value, "mlx_lm.server" | "mlx_lm") {
            continue;
        }
        let takes = FILE_OPTIONS[option].1;
        if takes == Takes::One {
            found.retain(|(other, _)| *other != option);
            found.push((option, value.to_string()));
            continue;
        }
        // Double quotes keep a comma in a name, as llama.cpp reads a list.
        let mut quoted = false;
        for item in value.split(|c| {
            quoted ^= c == '"';
            c == ',' && !quoted
        }) {
            // Only a number after the last colon is a scale: `C:\a.gguf` has none.
            let file = match item.rsplit_once(':') {
                Some((file, scale))
                    if takes == Takes::Scaled && scale.trim().parse::<f32>().is_ok() =>
                {
                    file
                }
                _ => item,
            };
            found.push((option, file.replace('"', "")));
        }
    }
    found
}

fn located(files: Vec<(usize, String)>, cwd: Option<&Path>) -> Vec<PathBuf> {
    files
        .into_iter()
        .filter(|(_, file)| !file.is_empty())
        .map(|(_, file)| match cwd {
            Some(cwd) => cwd.join(file),
            None => file.into(),
        })
        .collect()
}

/// The local model files the launch ion resolved as `resolved`, with the
/// final arguments `args`, loads. llama-server also takes some options from
/// its environment, read before its arguments, so an argument replaces a
/// single file named there and adds to a list. MLX reads none, and
/// `Resolved::inherited` holds none for it.
pub(crate) fn launched_files(
    resolved: &Resolved,
    args: Vec<String>,
    cwd: Option<&Path>,
) -> Vec<PathBuf> {
    let value = |var: &str| {
        let changed = resolved.env.iter().rev().find_map(|change| match change {
            EnvChange::Set(name, value) if name == var => Some(Some(value)),
            EnvChange::Remove(name) if name == var => Some(None),
            _ => None,
        });
        let inherited = || resolved.inherited.iter().find(|(name, _)| name == var);
        changed.unwrap_or_else(|| inherited().map(|(_, value)| value))
    };
    let args = named_files(&args);
    let mut found = Vec::new();
    for (option, (names, takes, vars)) in FILE_OPTIONS.into_iter().enumerate() {
        if takes == Takes::One && args.iter().any(|(named, _)| *named == option) {
            continue;
        }
        // Builds differ in the variable they read: each one's files count.
        for value in vars.iter().filter_map(|var| value(var)) {
            found.extend(named_files(&[names[0].to_string(), value.clone()]));
        }
    }
    found.extend(args);
    located(found, cwd)
}

#[cfg(test)]
mod tests {
    use super::super::test_dirs::{write_file, TempDir};
    use super::*;
    use crate::engine::launch::{inherited_env, test_resolved};
    use crate::engine::option_grammar::{definition, OptionGrammar};

    /// The files a command line names, as given.
    fn named(cmd: &[&str]) -> Vec<String> {
        let cmd: Vec<String> = cmd.iter().map(|word| word.to_string()).collect();
        loaded_files(&cmd, None)
            .iter()
            .map(|file| file.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn every_option_that_takes_a_weight_file_is_read_in_each_form() {
        for option in [
            "--model",
            "-m",
            "--spec-draft-model",
            "-md",
            "--model-draft",
            "--mmproj",
            "-mm",
            "--shard",
            "--ple",
            "--lora",
            "--lora-scaled",
            "--control-vector",
            "--control-vector-scaled",
            "--model-vocoder",
            "-mv",
            "--draft-model",
            "--adapter-path",
        ] {
            assert_eq!(
                named(&["llama-server", option, "/m/a.gguf", "--port", "80"]),
                ["/m/a.gguf"],
                "{option}"
            );
            assert_eq!(
                named(&["llama-server", &format!("{option}=/m/a=b.gguf")]),
                ["/m/a=b.gguf"],
                "{option}="
            );
            assert_eq!(named(&["llama-server", option]), [""; 0], "{option} alone");
        }
        // llama.cpp reads `_` as `-` in a long option.
        assert_eq!(named(&["llama-server", "--model_draft", "d"]), ["d"]);
        assert_eq!(
            named(&["llama-server", "-m", "a.gguf", "-md", "d.gguf"]),
            ["a.gguf", "d.gguf"]
        );
    }

    /// Reads the options of the engine's own `--help` whose value is a file,
    /// so a new name for one, or a new one, is looked at.
    #[test]
    fn every_file_option_of_the_engines_help_is_known() {
        let help = include_str!("../../engine/fixtures/llama-server-help-master.txt");
        let no_weights = [
            "--log-file",
            "--grammar-file",
            "--json-schema-file",
            "--hf-file",
            "--lookup-cache-static",
            "--lookup-cache-dynamic",
            "--api-key-file",
            "--ssl-key-file",
            "--ssl-cert-file",
            "--chat-template-file",
            "--tts-lang",
            "--mcp-servers-config",
        ];
        let mut read = 0;
        for line in help.lines() {
            let Some((names, hint)) = definition(line) else {
                continue;
            };
            let hint = hint.trim_start();
            if !(hint.starts_with("FNAME") || hint.starts_with("FILE")) {
                continue;
            }
            if names.iter().any(|name| no_weights.contains(name)) {
                continue;
            }
            read += 1;
            for name in names {
                assert_eq!(
                    named(&["llama-server", name, "x.gguf"]),
                    ["x.gguf"],
                    "{name}"
                );
            }
        }
        assert_eq!(read, 8);
    }

    /// The files a launch with `args` loads when ion's own environment holds
    /// `vars` and the launch makes `changes` to it.
    fn launched(vars: &[(&str, &str)], changes: Vec<EnvChange>, args: &[&str]) -> Vec<String> {
        let mut resolved = test_resolved();
        resolved.inherited = vars
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect();
        resolved.env = changes;
        let args = args.iter().map(|word| word.to_string()).collect();
        launched_files(&resolved, args, None)
            .iter()
            .map(|file| file.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn a_launch_loads_the_files_its_environment_names_unless_an_argument_replaces_them() {
        let draft = ("LLAMA_ARG_SPEC_DRAFT_MODEL", "env.gguf");
        assert_eq!(
            launched(&[draft], vec![], &["--model", "a.gguf"]),
            ["env.gguf", "a.gguf"]
        );
        assert_eq!(
            launched(&[draft], vec![], &["--model", "a.gguf", "-md", "arg.gguf"]),
            ["a.gguf", "arg.gguf"]
        );
        // Builds such as b8702 read the draft from another name.
        let old = ("LLAMA_ARG_MODEL_DRAFT", "old.gguf");
        assert_eq!(launched(&[old], vec![], &[]), ["old.gguf"]);
        assert_eq!(launched(&[old], vec![], &["-md", "arg.gguf"]), ["arg.gguf"]);
        // Which of the two a build reads is not known here: both count, and
        // an empty one hides nothing. An argument replaces both.
        assert_eq!(
            launched(&[draft, old], vec![], &[]),
            ["old.gguf", "env.gguf"]
        );
        assert_eq!(launched(&[(draft.0, ""), old], vec![], &[]), ["old.gguf"]);
        assert_eq!(
            launched(&[draft, old], vec![], &["-md", "arg.gguf"]),
            ["arg.gguf"]
        );
        // A list adds up.
        assert_eq!(
            launched(&[("LLAMA_ARG_SHARD", "a,b")], vec![], &["--shard", "c"]),
            ["a", "b", "c"]
        );
        // The engine's own environment counts: what ion sets or removes.
        let (name, set) = (draft.0.to_string(), "set.gguf".to_string());
        assert_eq!(
            launched(&[draft], vec![EnvChange::Set(name.clone(), set)], &[]),
            ["set.gguf"]
        );
        assert_eq!(
            launched(&[draft], vec![EnvChange::Remove(name)], &[]),
            [""; 0]
        );
        // MLX reads none of these variables.
        assert!(inherited_env("mlx", [(draft.0.into(), draft.1.into())]).is_empty());
    }

    #[test]
    fn every_variable_the_engines_help_gives_a_file_option_is_read() {
        let help = include_str!("../../engine/fixtures/llama-server-help-master.txt");
        let grammar = OptionGrammar::from_help(help).unwrap();
        let mut read = Vec::new();
        for (names, ..) in FILE_OPTIONS {
            let env = names
                .iter()
                .find_map(|name| grammar.lookup(name)?.env.clone());
            if let Some(env) = env {
                assert_eq!(
                    launched(&[(&env, "x.gguf")], vec![], &[]),
                    ["x.gguf"],
                    "{env}"
                );
                read.push(env);
            }
        }
        assert_eq!(
            read,
            [
                "LLAMA_ARG_MODEL",
                "LLAMA_ARG_SPEC_DRAFT_MODEL",
                "LLAMA_ARG_MMPROJ",
                "LLAMA_ARG_SHARD"
            ]
        );
    }

    #[test]
    fn a_folder_is_in_use_through_the_weights_its_delete_removes() {
        let root = TempDir::new("folder-weights");
        let folder = root.path().join("m");
        for file in [
            "config.json",
            "gemma.gguf",
            "sub/gemma.gguf",
            "sub/deep.gguf",
        ] {
            write_file(&folder.join(file), 1);
        }
        write_file(&root.path().join("gemma.gguf"), 1);
        assert!(is_part_of(&folder.join("gemma.gguf"), &folder));
        assert!(is_part_of(&folder.join("sub/../gemma.gguf"), &folder));
        assert!(!is_part_of(&folder.join("sub/gemma.gguf"), &folder));
        assert!(!is_part_of(&folder.join("config.json"), &folder));
        assert!(!is_part_of(&folder.join("gone.gguf"), &folder));
        assert!(!is_part_of(&root.path().join("gemma.gguf"), &folder));
        // The server's folder is not known: the name decides, as for a file.
        assert!(is_part_of(Path::new("x/gemma.gguf"), &folder));
        assert!(!is_part_of(Path::new("deep.gguf"), &folder));
    }

    /// Deleting a link to a model folder removes only the link, so a weight
    /// loaded from the folder is not in the way; the folder itself, loaded as
    /// a model, still is.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_not_in_use_through_the_folders_weights() {
        let root = TempDir::new("folder-link");
        let (folder, link) = (root.path().join("real"), root.path().join("link"));
        write_file(&folder.join("gemma.gguf"), 1);
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        for file in [folder.join("gemma.gguf"), link.join("gemma.gguf")] {
            assert!(!is_part_of(&file, &link));
            assert!(is_part_of(&file, &folder));
        }
        assert!(!is_part_of(Path::new("gemma.gguf"), &link));
        assert!(is_part_of(&folder, &link));
        // A link in the folder goes with it; the file it points to does not.
        let outside = root.path().join("outside.gguf");
        write_file(&outside, 1);
        std::os::unix::fs::symlink(&outside, folder.join("in.gguf")).unwrap();
        assert!(is_part_of(&folder.join("in.gguf"), &folder));
        assert!(!is_part_of(&outside, &folder));
    }

    #[test]
    fn a_model_name_that_looks_like_an_option_hides_no_file_and_adds_none() {
        for option in ["--alias", "-a"] {
            for name in [
                "-m",
                "--model",
                "--model=other.gguf",
                "-md",
                "--alias",
                "other.gguf",
            ] {
                let cmd = [
                    "llama-server",
                    "--model",
                    "a.gguf",
                    option,
                    name,
                    "--port",
                    "80",
                ];
                assert_eq!(named(&cmd), ["a.gguf"], "{option} {name}");
                assert_eq!(launched(&[], vec![], &cmd), ["a.gguf"], "{option} {name}");
            }
        }
        assert_eq!(
            named(&["llama-server", "--alias", "-m", "-md", "d.gguf"]),
            ["d.gguf"]
        );
        assert_eq!(named(&["llama-server", "--alias"]), [""; 0]);
    }

    #[test]
    fn near_names_and_python_modules_are_no_model_file() {
        assert_eq!(
            named(&[
                "llama-server",
                "-mg",
                "0",
                "--models-dir",
                "/m",
                "--model-url",
                "http://localhost/a.gguf",
                "-mu",
                "http://localhost/a.gguf",
                "-mmu",
                "http://localhost/a.gguf",
                "--mmproj-url",
                "http://localhost/a.gguf",
                "--no-mmproj",
                "--spec-draft-hf",
                "org/repo",
                "--lora-init-without-apply",
                "--control-vector-layer-range",
                "1",
                "2",
            ]),
            [""; 0]
        );
        for module in [&["-m", "mlx_lm.server"][..], &["-m", "mlx_lm", "server"]] {
            let cmd = |rest: &[&str]| named(&[&["python"], module, rest].concat());
            assert_eq!(cmd(&[]), [""; 0]);
            assert_eq!(cmd(&["--model", "/m/dir"]), ["/m/dir"]);
            assert_eq!(cmd(&["--model=/m/dir"]), ["/m/dir"]);
            assert_eq!(
                cmd(&[
                    "--model",
                    "/m/dir",
                    "--draft-model=/m/draft",
                    "--adapter-path",
                    "/m/adapter"
                ]),
                ["/m/dir", "/m/draft", "/m/adapter"]
            );
        }
        assert_eq!(named(&["llama-server", "--port", "8080"]), [""; 0]);
    }

    #[test]
    fn lists_name_each_file_and_a_repeated_single_option_the_last() {
        assert_eq!(
            named(&[
                "llama-server",
                "--shard",
                "a.gguf,b.gguf",
                "--ple",
                "c.gguf",
                "--lora",
                "\"d,e.gguf\",f.gguf",
                "--lora",
                "g.gguf",
            ]),
            ["a.gguf", "b.gguf", "c.gguf", "d,e.gguf", "f.gguf", "g.gguf"]
        );
        // As llama.cpp and argparse read it; a comma there is part of the name.
        assert_eq!(
            named(&[
                "llama-server",
                "-md",
                "old.gguf",
                "--model",
                "a,b.gguf",
                "--model-draft",
                "new.gguf",
            ]),
            ["a,b.gguf", "new.gguf"]
        );
    }

    #[test]
    fn a_scale_is_cut_and_a_drive_colon_kept() {
        for (value, files) in [
            (r"C:\m\a.gguf:0.5", &[r"C:\m\a.gguf"][..]),
            (r"C:\m\a.gguf", &[r"C:\m\a.gguf"]),
            (
                r"C:\m\a.gguf:-1,D:\b.gguf:1e-2,/m/c:d.gguf:2",
                &[r"C:\m\a.gguf", r"D:\b.gguf", "/m/c:d.gguf"],
            ),
        ] {
            for option in ["--lora-scaled", "--control-vector-scaled"] {
                assert_eq!(named(&["llama-server", option, value]), files, "{value}");
            }
        }
        // Without a scale in its format, a colon belongs to the name.
        assert_eq!(named(&["llama-server", "--lora", "a:1"]), ["a:1"]);
        // Older builds take the scale as a word of its own.
        assert_eq!(
            named(&[
                "llama-server",
                "--lora-scaled",
                r"C:\a.gguf",
                "0.5",
                "-m",
                "b"
            ]),
            [r"C:\a.gguf", "b"]
        );
    }

    #[test]
    fn a_relative_path_is_read_from_the_servers_folder_or_matched_by_name() {
        let root = TempDir::new("relative");
        let (dir, other) = (root.path().join("models"), root.path().join("other"));
        for name in ["d.gguf", "S-00001-of-00002.gguf", "S-00002-of-00002.gguf"] {
            write_file(&dir.join(name), 1);
            write_file(&other.join(name), 1);
        }
        let cmd = ["llama-server", "-md", "d.gguf"].map(String::from);
        let [file] = &loaded_files(&cmd, Some(&dir))[..] else {
            panic!("one file");
        };
        assert!(is_part_of(file, &dir.join("d.gguf")));
        assert!(!is_part_of(file, &other.join("d.gguf")));
        let up = ["llama-server", "-md", "../models/d.gguf"].map(String::from);
        assert!(is_part_of(
            &loaded_files(&up, Some(&other))[0],
            &dir.join("d.gguf")
        ));

        // The folder is not known: a file of the same name may be the one.
        let unknown = &loaded_files(&cmd, None)[0];
        assert!(is_part_of(unknown, &dir.join("d.gguf")));
        assert!(is_part_of(unknown, &other.join("d.gguf")));
        assert!(!is_part_of(unknown, &dir.join("S-00001-of-00002.gguf")));
        let shard = Path::new("x/S-00001-of-00002.gguf");
        assert!(is_part_of(shard, &dir.join("S-00002-of-00002.gguf")));
        assert!(!is_part_of(shard, &dir.join("S-00001-of-00003.gguf")));
    }

    #[test]
    fn shards_of_one_split_set_are_one_model() {
        let root = TempDir::new("same-model");
        let dir = root.path();
        let one = dir.join("M-00001-of-00002.gguf");
        let two = dir.join("M-00002-of-00002.gguf");
        assert!(same_model(&one, &one));
        assert!(same_model(&one, &two));
        assert!(!same_model(&one, &dir.join("N-00001-of-00002.gguf")));
        assert!(!same_model(&one, &dir.join("other/M-00002-of-00002.gguf")));
        assert!(!same_model(&dir.join("a.gguf"), &dir.join("b.gguf")));
    }

    #[test]
    fn a_shard_count_tells_sets_apart_and_a_partial_file_belongs_to_its_model() {
        let root = TempDir::new("model-id");
        let dir = root.path();
        let file = |name: &str| {
            let path = dir.join(name);
            write_file(&path, 1);
            path
        };
        let one = file("M-00001-of-00002.gguf");
        assert!(!same_model(&one, &file("M-00001-of-00003.gguf")));
        assert!(same_model(&one, &file("M-00002-of-00002.gguf.part")));
        assert!(!same_model(&one, &file("M-00002-of-00003.gguf.part")));
        let single = file("a.gguf");
        assert!(same_model(&single, &file("a.gguf.part")));
        assert!(!same_model(&single, &file("b.gguf.part")));
        // Also when the server's file is no longer there.
        assert!(same_model(&dir.join("gone.gguf"), &file("gone.gguf.part")));
        // A projector's partial download is listed, and deleted, on its own.
        assert!(!same_model(
            &file("mmproj-a.gguf"),
            &file("mmproj-a.gguf.part")
        ));
        assert!(!same_model(
            &file("a.mmproj-f16.gguf"),
            &file("a.mmproj-f16.gguf.part")
        ));
    }

    /// A model cache links shard names to files named by content.
    #[cfg(unix)]
    #[test]
    fn linked_shards_are_one_model_by_their_own_names_and_by_their_targets() {
        let root = TempDir::new("linked-shards");
        let dir = root.path();
        for n in 1..=2 {
            write_file(&dir.join(format!("blobs/{n}")), 1);
            let link = dir.join(format!("M-0000{n}-of-00002.gguf"));
            std::os::unix::fs::symlink(dir.join(format!("blobs/{n}")), link).unwrap();
        }
        let one = dir.join("M-00001-of-00002.gguf");
        assert!(same_model(&one, &dir.join("M-00002-of-00002.gguf")));
        assert!(same_model(&one, &dir.join("blobs/1")));
        assert!(!same_model(&one, &dir.join("blobs/2")));
    }
}
