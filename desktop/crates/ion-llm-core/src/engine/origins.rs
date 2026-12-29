//! Which other web pages may read an engine's answers. An engine sends no
//! limit of its own: llama-server's `--cors-origins` and mlx_lm.server's
//! `--allowed-origins` both default to `*`, any page. ion passes the option
//! with the server's own address, unless the user set it.
//!
//! The own address is an exact value both engines and every build read the
//! same way. llama-server's special value `localhost` is not: b12110 answers
//! any page on this computer, on any port, and b12311 and later none but its
//! own. Nor is `null`, which browsers send for sandboxed pages and files.
//! llama-server's own chat page needs no permission, being the same origin.

// Each platform launches one of the two engines.
#![cfg_attr(not(test), allow(dead_code))]

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::launch::{as_read, ArgGroup};
use super::option_grammar::OptionGrammar;
use crate::launch_policy::Provenance;

/// An engine's option for the pages it answers, and the warnings for the log
/// when ion could not limit them.
pub(crate) struct OriginsOption {
    pub(crate) name: &'static str,
    /// The engine has no such option.
    lacking: &'static str,
    /// ion could not find out whether it has.
    unknown: &'static str,
}

pub(crate) const LLAMA: OriginsOption = OriginsOption {
    name: "--cors-origins",
    lacking: "warning: this llama-server has no --cors-origins option (b10010 and later have it), so ion does not limit which web pages may read its answers. Requests still need the API key.",
    unknown: "warning: ion could not read this llama-server's options, so it does not limit which web pages may read its answers. Requests still need the API key.",
};

pub(crate) const MLX: OriginsOption = OriginsOption {
    name: "--allowed-origins",
    lacking: "warning: this mlx-lm has no --allowed-origins option (0.31.2 and later have it), so any web page open on this Mac may be able to read the server's answers. Update mlx-lm to prevent that.",
    unknown: "warning: ion could not find out whether this mlx-lm has the --allowed-origins option, so any web page open on this Mac may be able to read the server's answers. Run Doctor to check the Python environment.",
};

/// The variable llama-server also reads its option from.
const LLAMA_VARIABLE: &str = "LLAMA_ARG_CORS_ORIGINS";

/// What the launch record says about ion's own value.
const OWN_NOTE: &str = "other web pages cannot read the answers";

/// Whether `option` is either engine's option for the pages it answers.
pub(crate) fn is_option(option: &str) -> bool {
    let option = as_read(option);
    [LLAMA.name, MLX.name].contains(&option.as_str())
}

/// Whether ion added `group` to limit the pages, not the user or an
/// extension.
pub(crate) fn is_ions<W: AsRef<str>>(provenance: Provenance, words: &[W]) -> bool {
    provenance == Provenance::Ion && words.first().is_some_and(|word| is_option(word.as_ref()))
}

/// Limits the launch in `groups`, which leaves the pages unset, to the
/// server's own page on `port`: a group before the Extra arguments. `takes` is
/// whether the engine has `option`, None when ion could not find out. Without
/// it nothing is added, since an engine refuses to start with an option it
/// does not know, and the warning for the log is returned.
pub(crate) fn limit(
    groups: &mut Vec<ArgGroup>,
    option: &OriginsOption,
    takes: Option<bool>,
    port: u16,
) -> Option<&'static str> {
    match takes {
        Some(true) => {}
        Some(false) => return Some(option.lacking),
        None => return Some(option.unknown),
    }
    let at = groups
        .iter()
        .position(|group| {
            matches!(
                group.provenance,
                Provenance::ExtraArgsSettings | Provenance::ExtraArgsLaunch
            )
        })
        .unwrap_or(groups.len());
    groups.insert(
        at,
        ArgGroup {
            provenance: Provenance::Ion,
            words: vec![option.name.into(), format!("http://127.0.0.1:{port}")],
            shown: None,
            note: Some(OWN_NOTE.into()),
        },
    );
    None
}

/// Whether `words` set `option`, also as `option=value`. `arity` gives how
/// many values an option takes, so a value that spells the option is none.
fn sets(words: &[String], option: &OriginsOption, arity: impl Fn(&str) -> Option<u8>) -> bool {
    let mut index = 0;
    while let Some(word) = words.get(index) {
        let (name, inline) = word
            .split_once('=')
            .map_or((word.as_str(), false), |(name, _)| (name, true));
        if as_read(name) == option.name {
            return true;
        }
        index += 1;
        if !inline {
            index += usize::from(arity(name).unwrap_or(0));
        }
    }
    false
}

/// Whether MLX's Extra arguments set the pages.
pub(crate) fn mlx_sets(words: &[String]) -> bool {
    sets(words, &MLX, super::mlx_options::arity)
}

/// Whether llama-server gets the pages from its arguments, read with its
/// option `grammar` when there is one, or from the `inherited` variables.
pub(crate) fn llama_sets(
    words: &[String],
    grammar: Option<&OptionGrammar>,
    inherited: &[(String, String)],
) -> bool {
    // Windows variable names ignore case.
    let named = |name: &str| {
        name == LLAMA_VARIABLE || (cfg!(windows) && name.eq_ignore_ascii_case(LLAMA_VARIABLE))
    };
    inherited.iter().any(|(name, _)| named(name))
        || sets(words, &LLAMA, |word| {
            grammar?.lookup(word).map(|spec| spec.arity)
        })
}

/// The most ion reads of a config.ini or of mlx-lm's server source.
const READ_LIMIT: u64 = 4 * 1024 * 1024;

fn read_bounded(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(READ_LIMIT)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whether the llama.cpp config.ini at `path` sets the pages, which the
/// command line would override.
pub(crate) fn config_file_sets(path: &Path) -> bool {
    read_bounded(path).is_some_and(|text| ini_sets(&text))
}

/// llama-server applies a config.ini's lines before the first section and
/// those of `[default]` and `[*]`, each named by option or by variable.
fn ini_sets(text: &str) -> bool {
    let mut applies = true;
    for line in text.lines() {
        let line = line.trim();
        if let Some(section) = line.strip_prefix('[') {
            let name = section.split(']').next().unwrap_or_default().trim();
            applies = matches!(name, "default" | "*");
        } else if let Some((key, _)) = line.split_once('=') {
            let key = key.trim();
            if applies && (key == LLAMA_VARIABLE || Some(key) == LLAMA.name.strip_prefix("--")) {
                return true;
            }
        }
    }
    false
}

/// mlx-lm's server module in the environment of `python`, unless several
/// Python versions hold one, or none does, as in an editable install.
pub(crate) fn mlx_server_module(python: &Path) -> Option<PathBuf> {
    let lib = python.parent()?.parent()?.join("lib");
    let mut modules = std::fs::read_dir(lib).ok()?.flatten().filter_map(|entry| {
        let module = entry.path().join("site-packages/mlx_lm/server.py");
        module.is_file().then_some(module)
    });
    let module = modules.next()?;
    modules.next().is_none().then_some(module)
}

/// Whether the mlx-lm of `python` has `--allowed-origins`, from its server's
/// source: `--help` would first import MLX, which takes seconds at sign-in.
/// `listed` (`--help`) answers where the source is not in the usual place or
/// does not define the server's options. None when `pythonpath`
/// (`PYTHONPATH`, which the engine also gets) names another mlx-lm: neither
/// is then the one that starts.
pub(crate) fn mlx_takes(
    python: &Path,
    pythonpath: Option<&OsStr>,
    listed: impl FnOnce() -> Option<bool>,
) -> Option<bool> {
    let shadowed = |path| std::env::split_paths(path).any(|dir| dir.join("mlx_lm").exists());
    if pythonpath.is_some_and(shadowed) {
        return None;
    }
    let source = mlx_server_module(python).and_then(|module| read_bounded(&module));
    let defines = |option: &str| {
        let literal = format!("\"{option}\"");
        source.as_ref().is_some_and(|text| text.contains(&literal))
    };
    if defines(MLX.name) {
        Some(true)
    } else if defines("--port") {
        Some(false)
    } else {
        listed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::models::test_dirs::TempDir;

    fn words(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn group(provenance: Provenance, values: &[&str]) -> ArgGroup {
        ArgGroup {
            provenance,
            words: words(values),
            shown: None,
            note: None,
        }
    }

    fn master() -> OptionGrammar {
        OptionGrammar::from_help(include_str!("fixtures/llama-server-help-master.txt")).unwrap()
    }

    #[test]
    fn a_launch_answers_only_the_servers_own_page_and_the_record_names_ion() {
        for (option, name) in [(&LLAMA, "--cors-origins"), (&MLX, "--allowed-origins")] {
            let mut groups = vec![
                group(Provenance::Ion, &["--port", "9001"]),
                group(Provenance::ExtraArgsSettings, &["--temp", "1"]),
                group(Provenance::ExtraArgsLaunch, &["--top-k", "1"]),
            ];
            assert_eq!(limit(&mut groups, option, Some(true), 9001), None);
            assert_eq!(groups.len(), 4);
            assert_eq!(groups[1].provenance, Provenance::Ion);
            assert_eq!(groups[1].words, [name, "http://127.0.0.1:9001"]);
            assert_eq!(
                groups[1].note.as_deref(),
                Some("other web pages cannot read the answers")
            );
            assert!(is_ions(groups[1].provenance, &groups[1].words));
            // Without Extra arguments it goes last.
            let mut groups = vec![group(Provenance::Ion, &["--port", "9001"])];
            limit(&mut groups, option, Some(true), 9001);
            assert_eq!(groups[1].words[0], name);
        }
    }

    #[test]
    fn an_engine_without_the_option_starts_as_before_with_a_warning() {
        for option in [&LLAMA, &MLX] {
            for takes in [Some(false), None] {
                let before = vec![group(Provenance::Ion, &["--port", "9001"])];
                let mut groups = before.clone();
                let warning = limit(&mut groups, option, takes, 9001);
                assert_eq!(groups, before);
                let expected = match takes {
                    Some(_) => option.lacking,
                    None => option.unknown,
                };
                assert_eq!(warning, Some(expected));
            }
        }
    }

    #[test]
    fn the_users_own_llama_choice_is_found_in_every_form_but_not_in_a_value() {
        let grammar = master();
        let set = |values: &[&str]| llama_sets(&words(values), Some(&grammar), &[]);
        for values in [
            &["--cors-origins", "*"][..],
            &["--cors_origins", "http://localhost:3000"],
            &["--cors-origins=http://localhost:3000"],
            &["--alias", "x", "--jinja", "--cors-origins", "*"],
        ] {
            assert!(set(values), "{values:?}");
        }
        for values in [
            &[][..],
            &["--alias", "--cors-origins"],
            &["--cors-headers", "*", "--no-cors-credentials"],
            // Tools narrow the pages to `localhost`, never further than ion does.
            &["--tools", "all"],
        ] {
            assert!(!set(values), "{values:?}");
        }
        // Without an option list each word may be the option.
        assert!(llama_sets(&words(&["--cors-origins", "*"]), None, &[]));
        let variable = |name: &str| [(name.to_string(), String::new())];
        assert!(llama_sets(
            &[],
            Some(&grammar),
            &variable("LLAMA_ARG_CORS_ORIGINS")
        ));
        assert_eq!(
            llama_sets(&[], Some(&grammar), &variable("llama_arg_cors_origins")),
            cfg!(windows)
        );
        assert!(!llama_sets(
            &[],
            Some(&grammar),
            &variable("LLAMA_ARG_CORS_HEADERS")
        ));
    }

    #[test]
    fn the_users_own_mlx_choice_is_found_with_a_space_or_an_equals_sign() {
        assert!(mlx_sets(&words(&["--allowed-origins", "*"])));
        assert!(mlx_sets(&words(&[
            "--temp",
            "0.5",
            "--allowed-origins=http://localhost:3000"
        ])));
        assert!(!mlx_sets(&words(&["--chat-template", "--allowed-origins"])));
        assert!(!mlx_sets(&words(&["--pipeline", "--temp", "0.5"])));
    }

    #[test]
    fn a_config_ini_counts_where_llama_server_applies_it() {
        for text in [
            "cors-origins = *",
            "; note\n[default]\r\ncors-origins=http://localhost:3000\r\n",
            "[*]\nLLAMA_ARG_CORS_ORIGINS = *",
        ] {
            assert!(ini_sets(text), "{text}");
        }
        for text in [
            "",
            "# cors-origins = *",
            "tools = all",
            "[some-model]\ncors-origins = *",
            "cors-headers = *",
        ] {
            assert!(!ini_sets(text), "{text}");
        }
        let dir = TempDir::new("origins-ini");
        let file = dir.path().join("config.ini");
        assert!(!config_file_sets(&file));
        std::fs::write(&file, "cors-origins = *").unwrap();
        assert!(config_file_sets(&file));
    }

    #[test]
    fn mlx_support_comes_from_the_installed_source_and_else_from_the_probe() {
        let dir = TempDir::new("origins-mlx");
        let python = dir.path().join("bin").join("python");
        let place = |version: &str, source: &str| {
            let package = dir
                .path()
                .join("lib")
                .join(version)
                .join("site-packages")
                .join("mlx_lm");
            std::fs::create_dir_all(&package).unwrap();
            std::fs::write(package.join("server.py"), source).unwrap();
        };
        let unread = || panic!("the probe ran although the source is there");
        let old = "parser.add_argument(\"--port\") # no --allowed-origins yet";
        let new = "parser.add_argument(\"--port\"); parser.add_argument(\"--allowed-origins\")";
        // No source where pip puts it, or one that defines no options: the
        // probe answers, or cannot.
        for source in [None, Some("from .app import main")] {
            if let Some(source) = source {
                place("python3.12", source);
            }
            for answer in [Some(true), Some(false), None] {
                assert_eq!(mlx_takes(&python, None, || answer), answer);
            }
        }
        place("python3.12", old);
        assert_eq!(mlx_takes(&python, None, unread), Some(false));
        place("python3.12", new);
        assert_eq!(mlx_takes(&python, None, unread), Some(true));
        // Another mlx-lm on PYTHONPATH starts instead of this one.
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("mlx_lm")).unwrap();
        let path = std::env::join_paths([dir.path(), &elsewhere]).unwrap();
        assert_eq!(mlx_takes(&python, Some(&path), unread), None);
        let plain = dir.path().as_os_str();
        assert_eq!(mlx_takes(&python, Some(plain), unread), Some(true));
        // Two Python versions: only the probe knows which one runs.
        place("python3.13", old);
        assert_eq!(mlx_takes(&python, None, || Some(false)), Some(false));
    }

    #[test]
    fn mlx_help_lists_the_option_only_as_a_definition() {
        use crate::engine::advanced::Catalog;
        let lists = |help: &str| Catalog::mlx(help).lists_allowed_origins;
        assert!(lists("options:\n  --allowed-origins ALLOWED_ORIGINS\n                        Allowed origins (default: *)\n"));
        assert!(!lists(
            "usage: mlx_lm server [--allowed-origins X]\n  --temp TEMP\n"
        ));
    }
}
