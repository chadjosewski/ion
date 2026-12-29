//! Which other web pages may read an engine's answers. An engine sends no
//! limit of its own: llama-server's `--cors-origins` and mlx_lm.server's
//! `--allowed-origins` both default to `*`, any page. ion passes the option
//! with the addresses Settings names, or with the server's own address when
//! it names none, unless the user set the option.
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
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
    lacking: "warning: this mlx-lm has no --allowed-origins option (0.31.2 and later have it), so any web page open on this Mac may be able to read the server's answers. To prevent that, install the mlx-lm and mlx versions the install guide names.",
    unknown: "warning: ion could not find out whether this mlx-lm has the --allowed-origins option, so any web page open on this Mac may be able to read the server's answers. Run Doctor to check the Python environment.",
};

/// The warning for a settings file whose addresses ion cannot use, as after
/// an edit by hand. The server still starts, with no other page allowed.
pub(crate) const UNREADABLE: &str = "warning: ion cannot use the allowed web pages in the settings file, so no other web page may read the server's answers. Correct them in Settings.";

/// The warning for several addresses, from the llama-server build, None when
/// unknown. b12110 sends the whole list as the one origin it allows, which
/// browsers refuse; b12963 is the first to pick the page's own.
pub(crate) fn several_warning(build: Option<u32>) -> Option<&'static str> {
    build.is_none_or(|build| build < 12963).then_some("warning: Settings allows several web pages, and a llama-server before b12963 then lets none of them read its answers. Allow one there, or use a newer llama-server.")
}

/// The warning when `TOOLS` are on and Settings names pages, which are then
/// not passed on.
#[cfg(not(target_os = "macos"))]
pub(crate) const TOOLS_WARNING: &str = "warning: llama-server's tools, MCP servers or MCP proxy are on, so ion does not pass on the allowed web pages in Settings, and no other web page may read the server's answers. To allow one all the same, give --cors-origins in Extra arguments.";

/// llama-server options with one meaning for ion: their names, and the
/// variables they are also read from.
pub(crate) struct LlamaOptions {
    pub(super) names: &'static [&'static str],
    pub(super) variables: &'static [&'static str],
}

/// The option for the pages it answers.
pub(crate) const PAGES: LlamaOptions = LlamaOptions {
    names: &[LLAMA.name],
    variables: &["LLAMA_ARG_CORS_ORIGINS"],
};

/// The options with which llama-server allows only pages of this computer
/// unless `PAGES` are given (b13111; b12110 not yet for the MCP proxy).
pub(crate) const TOOLS: LlamaOptions = LlamaOptions {
    names: &[
        "--tools",
        "-ag",
        "--agent",
        "--mcp-servers-config",
        "--mcp-servers-json",
        "--ui-mcp-proxy",
        "--webui-mcp-proxy",
    ],
    variables: &[
        "LLAMA_ARG_TOOLS",
        "LLAMA_ARG_AGENT",
        "LLAMA_ARG_MCP_SERVERS_CONFIG",
        "LLAMA_ARG_MCP_SERVERS_JSON",
        "LLAMA_ARG_UI_MCP_PROXY",
    ],
};

/// What the launch record says about ion's own value.
const OWN_NOTE: &str = "other web pages cannot read the answers";
/// What it says about the addresses in Settings.
const NAMED_NOTE: &str = "only these web pages can read the answers";
/// What it says about several addresses that come with `several_warning`,
/// also when the build is unknown.
const SEVERAL_NOTE: &str =
    "a llama-server before b12963 lets none of several web pages read the answers";

/// What Settings says about several addresses while they are typed, before
/// the build that will get them is known.
pub(crate) const SEVERAL_HINT: &str = "Before llama-server b12963, several addresses all fail.";

/// The most addresses Settings takes, and the most characters in one.
const MAX_PAGES: usize = 16;
const MAX_ADDRESS: usize = 300;

/// The addresses in Settings' `allowed_web_pages`, separated by spaces or
/// commas, each as a browser names it in `Origin`: lower case, and without
/// the scheme's own port. Or why one cannot be used, as a sentence for the
/// field, which names the address by its place and not by its text.
pub(crate) fn addresses(text: &str) -> Result<Vec<String>, String> {
    let mut pages = Vec::new();
    let words = text.split(|c: char| c.is_whitespace() || c == ',');
    for (index, word) in words.filter(|word| !word.is_empty()).enumerate() {
        if index == MAX_PAGES {
            return Err(format!("There are more than {MAX_PAGES} addresses."));
        }
        let page = address(word).map_err(|why| format!("Address {} {why}", index + 1))?;
        if !pages.contains(&page) {
            pages.push(page);
        }
    }
    Ok(pages)
}

fn address(word: &str) -> Result<String, String> {
    if word.len() > MAX_ADDRESS {
        return Err(format!("is longer than {MAX_ADDRESS} characters."));
    }
    if word.contains('*') {
        return Err("has a *. Name each page's own address.".into());
    }
    let scheme = word.split_once("://").map(|(scheme, _)| scheme);
    let Some(scheme) =
        scheme.filter(|s| ["http", "https"].iter().any(|k| s.eq_ignore_ascii_case(k)))
    else {
        return Err("does not start with http:// or https://.".into());
    };
    if word[scheme.len() + 3..].contains(['/', '\\', '?', '#', '@']) {
        return Err(
            "has more than a scheme, a host and a port. Leave out the rest, also a / at the end."
                .into(),
        );
    }
    reqwest::Url::parse(word)
        .ok()
        .filter(|url| url.port() != Some(0))
        .map(|url| url.origin().ascii_serialization())
        .ok_or_else(|| "has no valid host or port.".into())
}

/// Whether `option` is either engine's option for the pages it answers.
pub(crate) fn is_option(option: &str) -> bool {
    let option = as_read(option);
    [LLAMA.name, MLX.name].contains(&option.as_str())
}

/// Whether `limit` added the group of `words`, not the user's Extra arguments.
pub(crate) fn is_limit<W: AsRef<str>>(provenance: Provenance, words: &[W]) -> bool {
    matches!(provenance, Provenance::Ion | Provenance::Settings)
        && words.first().is_some_and(|word| is_option(word.as_ref()))
}

/// Limits the launch in `groups`, which leaves the pages unset, to those
/// Settings names (`named`), else to the server's own page on `port`: a group
/// before the Extra arguments. The own page needs no naming beside others,
/// and a llama-server before b12963 takes one address only: `several` gives
/// the warning when more than one goes to an engine that may be one. `takes`
/// is whether the engine has `option`, None when ion could not find out.
/// Without it nothing is added, since an engine refuses to start with an
/// option it does not know, and the warning for the log is returned.
pub(crate) fn limit(
    groups: &mut Vec<ArgGroup>,
    option: &OriginsOption,
    takes: Option<bool>,
    port: u16,
    named: Option<&str>,
    several: impl FnOnce() -> Option<&'static str>,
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
    let named = addresses(named.unwrap_or_default());
    let warning = match &named {
        Ok(pages) if pages.len() > 1 => several(),
        Ok(_) => None,
        Err(_) => Some(UNREADABLE),
    };
    let (provenance, pages, note) = match named {
        Ok(pages) if !pages.is_empty() => {
            let note = warning.map_or(NAMED_NOTE, |_| SEVERAL_NOTE);
            (Provenance::Settings, pages.join(","), note)
        }
        _ => (
            Provenance::Ion,
            format!("http://127.0.0.1:{port}"),
            OWN_NOTE,
        ),
    };
    groups.insert(
        at,
        ArgGroup {
            provenance,
            words: vec![option.name.into(), pages],
            shown: None,
            note: Some(note.into()),
        },
    );
    warning
}

/// Whether Settings names a page, usable or not.
#[cfg(not(target_os = "macos"))]
pub(crate) fn names_pages(named: Option<&str>) -> bool {
    !addresses(named.unwrap_or_default()).is_ok_and(|pages| pages.is_empty())
}

/// Whether `words` set an option of `names`, also as `option=value`. `arity`
/// gives how many values an option takes, so a value that spells one is none.
fn sets(words: &[String], names: &[&str], arity: impl Fn(&str) -> Option<u8>) -> bool {
    let mut index = 0;
    while let Some(word) = words.get(index) {
        let (name, inline) = word
            .split_once('=')
            .map_or((word.as_str(), false), |(name, _)| (name, true));
        if names.contains(&as_read(name).as_str()) {
            return true;
        }
        index += 1;
        if !inline {
            index += usize::from(arity(name).unwrap_or(0));
        }
    }
    false
}

/// Whether llama-server's arguments `words`, read with its option `grammar`
/// when there is one, set an option of `names`.
pub(crate) fn llama_sets(
    words: &[String],
    names: &[&str],
    grammar: Option<&OptionGrammar>,
) -> bool {
    sets(words, names, |word| {
        grammar?.lookup(word).map(|spec| spec.arity)
    })
}

/// Whether MLX's Extra arguments set the pages.
pub(crate) fn mlx_sets(words: &[String]) -> bool {
    sets(words, &[MLX.name], super::mlx_options::arity)
}

impl LlamaOptions {
    /// Whether llama-server gets one of these options from its arguments, read
    /// with its option `grammar` when there is one, or from the `inherited`
    /// variables.
    pub(crate) fn given(
        &self,
        words: &[String],
        grammar: Option<&OptionGrammar>,
        inherited: &[(String, String)],
    ) -> bool {
        // Windows variable names ignore case.
        let named = |name: &str| {
            self.variables.iter().any(|variable| {
                name == *variable || (cfg!(windows) && name.eq_ignore_ascii_case(variable))
            })
        };
        inherited.iter().any(|(name, _)| named(name)) || llama_sets(words, self.names, grammar)
    }

    /// Whether one of the llama.cpp config files that are there (`true`) sets
    /// one of these options, which the command line would override.
    pub(crate) fn in_config(&self, files: &[(PathBuf, bool)]) -> bool {
        files
            .iter()
            .filter(|(_, present)| *present)
            .any(|(path, _)| read_bounded(path).is_some_and(|text| self.in_ini(&text)))
    }

    /// llama-server applies a config.ini's lines before the first section and
    /// those of `[default]` and `[*]`, each named by option or by variable. A
    /// negated name (`no-agent = false`) can switch the option on there.
    fn in_ini(&self, text: &str) -> bool {
        let sets = |key: &str| {
            let key = key.strip_prefix("no-").unwrap_or(key);
            let key = &key.replacen("LLAMA_ARG_NO_", "LLAMA_ARG_", 1)[..];
            let is = |name: &&str| name.trim_start_matches('-') == key;
            self.variables.contains(&key) || self.names.iter().any(is)
        };
        let mut applies = true;
        for line in text.lines() {
            let line = line.trim();
            if let Some(section) = line.strip_prefix('[') {
                let name = section.split(']').next().unwrap_or_default().trim();
                applies = matches!(name, "default" | "*");
            } else if let Some((key, _)) = line.split_once('=') {
                if applies && sets(key.trim()) {
                    return true;
                }
            }
        }
        false
    }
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

/// The last answer of an mlx-lm's `--help` (`listed_for_a_while`): for which
/// Python, and when it came.
pub(crate) type Listed = Mutex<Option<(PathBuf, Option<bool>, Instant)>>;

/// How long such an answer is used again.
const LISTED_LIFETIME: Duration = Duration::from_secs(30);

/// What the `--help` of `python`'s mlx-lm says: as this launch has already
/// read it (`known`), as it was in `last` for `LISTED_LIFETIME`, also when it
/// failed, or as `read` gives it. It imports MLX, and Home checks a launch
/// after every change. It is kept no longer, since where `mlx_takes` has to
/// ask it no single file tells that the mlx-lm changed.
pub(crate) fn listed_for_a_while(
    last: &Listed,
    python: &Path,
    known: Option<bool>,
    now: impl Fn() -> Instant,
    read: impl FnOnce() -> Option<bool>,
) -> Option<bool> {
    let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
    if let (None, Some((of, answer, at))) = (known, last.as_ref()) {
        if of == python && now().saturating_duration_since(*at) < LISTED_LIFETIME {
            return *answer;
        }
    }
    let answer = known.or_else(read);
    *last = Some((python.to_owned(), answer, now()));
    answer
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

    fn one_page() -> Option<&'static str> {
        panic!("the build was read although it does not matter")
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
            assert_eq!(
                limit(&mut groups, option, Some(true), 9001, None, one_page),
                None
            );
            assert_eq!(groups.len(), 4);
            assert_eq!(groups[1].provenance, Provenance::Ion);
            assert_eq!(groups[1].words, [name, "http://127.0.0.1:9001"]);
            assert_eq!(
                groups[1].note.as_deref(),
                Some("other web pages cannot read the answers")
            );
            assert!(is_limit(groups[1].provenance, &groups[1].words));
            // Without Extra arguments it goes last.
            let mut groups = vec![group(Provenance::Ion, &["--port", "9001"])];
            limit(&mut groups, option, Some(true), 9001, None, one_page);
            assert_eq!(groups[1].words[0], name);
        }
    }

    #[test]
    fn named_pages_take_the_place_of_the_servers_own_and_the_record_names_settings() {
        let limited = |option: &OriginsOption, named: &str| {
            let mut groups = vec![group(Provenance::Ion, &["--port", "9001"])];
            let warning = limit(&mut groups, option, Some(true), 9001, Some(named), || None);
            let added = groups.pop().unwrap();
            assert!(is_limit(added.provenance, &added.words));
            (added.provenance, added.words[1].clone(), warning)
        };
        let own = "http://127.0.0.1:9001".to_string();
        for option in [&LLAMA, &MLX] {
            assert_eq!(
                limited(option, "http://localhost:3000"),
                (Provenance::Settings, "http://localhost:3000".into(), None)
            );
            assert_eq!(
                limited(option, "http://localhost:3000, https://chat.example"),
                (
                    Provenance::Settings,
                    "http://localhost:3000,https://chat.example".into(),
                    None
                )
            );
            assert_eq!(limited(option, " "), (Provenance::Ion, own.clone(), None));
            // Not usable: the server starts, and no other page is allowed.
            for bad in ["*", "http://localhost:3000 nonsense"] {
                assert_eq!(
                    limited(option, bad),
                    (Provenance::Ion, own.clone(), Some(UNREADABLE))
                );
            }
        }
        // The record does not claim that pages can read what this build lets
        // none of several read.
        let note = |named: &str, warning: Option<&'static str>| {
            let mut groups = Vec::new();
            let several = || warning;
            let told = limit(&mut groups, &LLAMA, Some(true), 9001, Some(named), several);
            (groups.remove(0).note.unwrap(), told)
        };
        let two = "http://a http://b";
        let can = "only these web pages can read the answers".to_string();
        assert_eq!(note(two, None), (can.clone(), None));
        assert_eq!(note("http://a http://A", Some("w")), (can, None));
        let (none, told) = note(two, Some("w"));
        assert!(none.contains("before b12963 lets none"), "{none}");
        assert_eq!(told, Some("w"));
        for (build, warns) in [
            (None, true),
            (Some(12110), true),
            (Some(12962), true),
            (Some(12963), false),
        ] {
            assert_eq!(several_warning(build).is_some(), warns, "{build:?}");
        }
    }

    #[test]
    fn addresses_are_read_as_a_browser_names_them() {
        for (text, pages) in [
            ("", &[][..]),
            (" ,\n", &[]),
            ("http://localhost:3000", &["http://localhost:3000"]),
            (
                "HTTP://LocalHost:3000,https://chat.example\thttp://[::1]:8000",
                &[
                    "http://localhost:3000",
                    "https://chat.example",
                    "http://[::1]:8000",
                ],
            ),
            // A browser leaves out the scheme's own port.
            (
                "http://a.example:80 https://a.example:443 https://a.example:80",
                &[
                    "http://a.example",
                    "https://a.example",
                    "https://a.example:80",
                ],
            ),
            (
                "http://a.example http://A.example:80",
                &["http://a.example"],
            ),
            (
                "https://b\u{fc}cher.example",
                &["https://xn--bcher-kva.example"],
            ),
        ] {
            assert_eq!(addresses(text).unwrap(), pages, "{text}");
        }
    }

    #[test]
    fn an_address_that_is_not_a_plain_origin_is_refused_without_repeating_it() {
        for (text, why) in [
            ("*", "Address 1 has a *."),
            ("http://a.example https://*.example", "Address 2 has a *."),
            ("localhost:3000", "Address 1 does not start with"),
            ("localhost", "Address 1 does not start with"),
            ("null", "Address 1 does not start with"),
            ("file://x", "Address 1 does not start with"),
            ("http://localhost:3000/", "Address 1 has more than"),
            ("http://localhost:3000/chat", "Address 1 has more than"),
            ("http://localhost\\chat", "Address 1 has more than"),
            ("http://a.example?q=1", "Address 1 has more than"),
            ("http://a.example#top", "Address 1 has more than"),
            ("http://user:secret@a.example", "Address 1 has more than"),
            ("http://", "Address 1 has no valid host"),
            ("http://a.example:0", "Address 1 has no valid host"),
            ("http://a.example:65536", "Address 1 has no valid host"),
            ("http://a.example:port", "Address 1 has no valid host"),
        ] {
            let error = addresses(text).unwrap_err();
            assert!(error.starts_with(why), "{text}: {error}");
            assert!(!error.contains("secret"));
        }
        let many = |count: usize| {
            let pages: Vec<String> = (0..count).map(|n| format!("http://h{n}")).collect();
            addresses(&pages.join(" "))
        };
        assert_eq!(many(MAX_PAGES).unwrap().len(), MAX_PAGES);
        assert!(many(MAX_PAGES + 1).is_err());
        let long = |length: usize| format!("http://{}", "a.".repeat(length / 2));
        assert!(addresses(&long(MAX_ADDRESS))
            .unwrap_err()
            .contains("longer"));
    }

    #[test]
    fn an_engine_without_the_option_starts_as_before_with_a_warning() {
        for option in [&LLAMA, &MLX] {
            for takes in [Some(false), None] {
                let before = vec![group(Provenance::Ion, &["--port", "9001"])];
                let mut groups = before.clone();
                let pages = Some("http://a http://b");
                let warning = limit(&mut groups, option, takes, 9001, pages, one_page);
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
        let set = |values: &[&str]| PAGES.given(&words(values), Some(&grammar), &[]);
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
            &["--tools", "all"],
        ] {
            assert!(!set(values), "{values:?}");
        }
        // Without an option list each word may be the option.
        assert!(PAGES.given(&words(&["--cors-origins", "*"]), None, &[]));
        let variable = |name: &str| [(name.to_string(), String::new())];
        assert!(PAGES.given(&[], Some(&grammar), &variable("LLAMA_ARG_CORS_ORIGINS")));
        assert_eq!(
            PAGES.given(&[], Some(&grammar), &variable("llama_arg_cors_origins")),
            cfg!(windows)
        );
        assert!(!PAGES.given(&[], Some(&grammar), &variable("LLAMA_ARG_CORS_HEADERS")));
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
            assert!(PAGES.in_ini(text), "{text}");
        }
        for text in [
            "",
            "# cors-origins = *",
            "tools = all",
            "[some-model]\ncors-origins = *",
            "cors-headers = *",
        ] {
            assert!(!PAGES.in_ini(text), "{text}");
        }
        let dir = TempDir::new("origins-ini");
        let file = dir.path().join("config.ini");
        let there = |there| [(file.clone(), there)];
        assert!(!PAGES.in_config(&there(true)));
        std::fs::write(&file, "cors-origins = *").unwrap();
        assert!(PAGES.in_config(&there(true)));
        assert!(!PAGES.in_config(&there(false)));
    }

    #[test]
    fn the_options_that_limit_llama_server_to_this_computer_are_found_in_every_form() {
        let grammar = master();
        let on = |values: &[&str]| TOOLS.given(&words(values), Some(&grammar), &[]);
        for values in [
            &["--tools", "all"][..],
            &["--jinja", "-ag"],
            &["--agent"],
            &["--mcp-servers-config", "servers.json"],
            &["--mcp_servers_json", "{}"],
            &["--ui-mcp-proxy"],
            &["--webui-mcp-proxy"],
        ] {
            assert!(on(values), "{values:?}");
        }
        for values in [
            &[][..],
            &["--alias", "--tools"],
            &["--no-agent"],
            &["--no-ui-mcp-proxy", "--tools-runtime", "docker:x"],
        ] {
            assert!(!on(values), "{values:?}");
        }
        // Every variable is one the grammar gives for one of the options.
        for variable in TOOLS.variables {
            let inherited = [(variable.to_string(), "1".to_string())];
            assert!(TOOLS.given(&[], None, &inherited));
            assert!(!PAGES.given(&[], None, &inherited));
            assert!(TOOLS.in_ini(&format!("{variable} = 1")));
            let read_by = |name: &&str| {
                let spec = grammar.lookup(name).unwrap();
                spec.env.as_deref() == Some(*variable)
            };
            assert!(TOOLS.names.iter().any(read_by), "{variable}");
        }
        for text in [
            "tools = all",
            "ag = 1",
            "[*]\nmcp-servers-json = {}",
            "no-agent = false",
            "LLAMA_ARG_NO_UI_MCP_PROXY = 1",
        ] {
            assert!(TOOLS.in_ini(text) && !PAGES.in_ini(text), "{text}");
        }
        assert!(!TOOLS.in_ini("tools-runtime = docker:x"));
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
    fn an_answer_of_mlx_help_is_used_again_for_a_while_and_for_the_same_python() {
        use std::cell::Cell;
        let (last, clock, reads) = (Listed::default(), Cell::new(Instant::now()), Cell::new(0));
        let ask = |python: &str, answer: Option<bool>| {
            listed_for_a_while(
                &last,
                Path::new(python),
                None,
                || clock.get(),
                || {
                    reads.set(reads.get() + 1);
                    // It counts from the answer on, and reading takes a while.
                    clock.set(clock.get() + Duration::from_secs(10));
                    answer
                },
            )
        };
        let later = |seconds| clock.set(clock.get() + Duration::from_secs(seconds));
        // Also a failed one.
        for answer in [Some(true), None] {
            reads.set(0);
            assert_eq!(ask("a/python", answer), answer);
            later(29);
            assert_eq!(ask("a/python", Some(false)), answer);
            assert_eq!(reads.get(), 1);
            later(1);
            assert_eq!(ask("a/python", Some(false)), Some(false));
            assert_eq!(ask("b/python", Some(true)), Some(true));
            assert_eq!(reads.get(), 3);
        }
        // What the launch has read itself is newer, and is used from then on.
        let known = |known| {
            let read = || panic!("--help ran a second time for one launch");
            listed_for_a_while(&last, Path::new("b/python"), known, || clock.get(), read)
        };
        assert_eq!(known(Some(false)), Some(false));
        assert_eq!(known(None), Some(false));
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
