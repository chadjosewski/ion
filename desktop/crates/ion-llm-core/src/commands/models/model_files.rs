//! Which files on disk are one model, and which model files a server loads:
//! the one rule for discovery, the delete plan, `model_usage` and the delete
//! refusal.

use std::fs;
use std::path::{Path, PathBuf};

use super::{is_projector, model_file_name, split_shard};
use crate::engine::launch::as_read;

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
    if partial && (is_projector(model) || !gguf) {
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

/// Whether two paths name one model: they have one `model_id`, links to
/// their folders followed, or the files they link to do.
fn same_model(a: &Path, b: &Path) -> bool {
    let ids = |path: &Path| {
        let named = match (path.parent().map(fs::canonicalize), path.file_name()) {
            (Some(Ok(folder)), Some(name)) => folder.join(name),
            _ => path.to_path_buf(),
        };
        let target = fs::canonicalize(path).unwrap_or_else(|_| named.clone());
        [model_id(&named), model_id(&target)]
    };
    let b = ids(b);
    ids(a).iter().any(|id| b.contains(id))
}

/// Whether `file`, from `loaded_files` or a preset, is part of the model at
/// `target`. A relative `file` is one whose folder is not known: it counts as
/// part of any model of its name, in any case.
pub(crate) fn is_part_of(file: &Path, target: &Path) -> bool {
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

/// The options that take a local weight file: llama-server's, with
/// `--model-vocoder` of older builds, then those only `mlx_lm.server` has.
const FILE_OPTIONS: [(&[&str], Takes); 11] = [
    (&["-m", "--model"], Takes::One),
    (&["--spec-draft-model", "-md", "--model-draft"], Takes::One),
    (&["-mm", "--mmproj"], Takes::One),
    (&["-mv", "--model-vocoder"], Takes::One),
    (&["--ple", "--shard"], Takes::List),
    (&["--lora"], Takes::List),
    (&["--lora-scaled"], Takes::Scaled),
    (&["--control-vector"], Takes::List),
    (&["--control-vector-scaled"], Takes::Scaled),
    (&["--draft-model"], Takes::One),
    (&["--adapter-path"], Takes::One),
];

/// The local model files a server's command line loads, each as an absolute
/// path when `cwd`, the server's working folder, is known.
pub(crate) fn loaded_files(cmd: &[String], cwd: Option<&Path>) -> Vec<PathBuf> {
    // Each file with the index of its option.
    let mut found: Vec<(usize, String)> = Vec::new();
    let mut words = cmd.iter();
    while let Some(word) = words.next() {
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word.as_str(), None),
        };
        let name = as_read(name);
        let Some(option) = FILE_OPTIONS
            .iter()
            .position(|(names, _)| names.contains(&name.as_str()))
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
        .into_iter()
        .filter(|(_, file)| !file.is_empty())
        .map(|(_, file)| match cwd {
            Some(cwd) => cwd.join(file),
            None => file.into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::test_dirs::{write_file, TempDir};
    use super::*;
    use crate::engine::option_grammar::definition;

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
